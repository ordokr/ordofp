//! `nucleus`: the executable one-shot effect kernel.
//!
//! > *"Agere sequitur esse."* — Action follows being.
//!
//! A [`Programma`] (English `Program`) over a row `R` of effects is either a
//! finished value or one **request** carrying exactly one continuation. A
//! handler interprets one effect of the row and returns a program over the
//! **remaining** row; [`Programma::run`] exists only for the empty row. So:
//!
//! - **Handling removes the requirement.** Handling `Status<Count, i32>` turns
//!   `Programma<HList![Status<Count, i32>, ..Rest], A>` into
//!   `Programma<Rest, (A, i32)>`.
//! - **A missing handler does not compile**: `run` is not defined while any
//!   effect remains in the row.
//! - **Resumption is one-shot.** A continuation is a by-value
//!   [`Resumptio`]; calling it consumes it, so resuming twice does not
//!   compile. Every operation carries at most one continuation, and
//!   [`Effectus::map_k`] receives an `FnOnce`, so no handler can duplicate
//!   one. A handler may *drop* a continuation (an error does), never clone it.
//! - **Resource identity comes from tags, not Rust types.** Every built-in
//!   effect takes a tag type `T`, so `Status<Left, i32>` and
//!   `Status<Right, i32>` are distinct requirements handled separately. Using
//!   the same effect type twice in one row makes the handler's position
//!   ambiguous, which is a compile error rather than a silent choice.
//! - **Ordering is observable.** Handling `Erratum` inside `Status` keeps the
//!   state reached before the error; handling it outside discards that state.
//!   The tests check both.
//!
//! ```rust
//! use ordofp_core::HList;
//! use ordofp_core::nexus::nucleus::{Erratum, Programma, Scriptor, Status};
//!
//! struct Count;
//! struct Log;
//! struct Fail;
//! type Row = HList![Status<Count, u32>, Scriptor<Log, String>, Erratum<Fail, String>];
//!
//! fn step<'a>(limit: u32) -> Programma<'a, Row, u32> {
//!     Status::<Count, u32>::gets(|n: &u32| *n).and_then(move |n| {
//!         if n >= limit {
//!             Erratum::<Fail, String>::raise(format!("limit {limit} reached"))
//!         } else {
//!             Status::<Count, u32>::put(n + 1)
//!                 .then(Scriptor::<Log, String>::tell(format!("step {n}")))
//!                 .map(move |()| n + 1)
//!         }
//!     })
//! }
//!
//! // Handle each effect; the row shrinks until `run` becomes available.
//! let program = step(5).then(step(5));
//! let ((outcome, log), count) = Status::<Count, u32>::handle(
//!     Scriptor::<Log, String>::handle(Erratum::<Fail, String>::handle(program)),
//!     0,
//! )
//! .run();
//! assert_eq!(outcome, Ok(2));
//! assert_eq!(log, ["step 0", "step 1"]);
//! assert_eq!(count, 2);
//! ```
//!
//! # Storage and limits
//!
//! This is a **reference interpreter**. Each request boxes its continuation
//! (`Box<dyn FnOnce>`), so programs are neither `Send` nor `Sync`; borrowing
//! follows the program lifetime `'a`. Handled requests are interpreted in a
//! loop, so a long *right-nested* program (each step built inside the previous
//! continuation) runs in constant stack. A long *left-nested* chain of
//! `and_then` calls built eagerly unwinds recursively when resumed, so build
//! long loops right-nested. An optimized transport has not been selected.
//!
//! A row describes requests made through this API. It cannot prove that a
//! Rust closure inside a program performs no other side effect.

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::convert::Infallible;
use core::marker::PhantomData;

use crate::datatypes::Aut;
use crate::hlist::{Coniunctio, Nihil};

// =============================================================================
// Continuations
// =============================================================================

/// A one-shot continuation expecting a response `X` and producing `K`.
/// English alias: `Resume`.
///
/// It can only be called by value, so it can be resumed at most once:
///
/// ```compile_fail,E0382
/// use ordofp_core::nexus::nucleus::Resumptio;
///
/// let k: Resumptio<'_, u8, u8> = Resumptio::new(|x| x + 1);
/// let _ = k.resume(1);
/// let _ = k.resume(2); // error[E0382]: use of moved value: `k`
/// ```
#[must_use = "a continuation that is never resumed abandons the rest of the program"]
pub struct Resumptio<'a, X, K> {
    continuation: Box<dyn FnOnce(X) -> K + 'a>,
}

impl<'a, X, K> Resumptio<'a, X, K> {
    /// Wrap a continuation.
    pub fn new(f: impl FnOnce(X) -> K + 'a) -> Self {
        Self {
            continuation: Box::new(f),
        }
    }

    /// Resume with `response`, consuming the continuation.
    pub fn resume(self, response: X) -> K {
        (self.continuation)(response)
    }

    /// Post-compose the continuation with `f`.
    pub fn map<L: 'a>(self, f: Box<dyn FnOnce(K) -> L + 'a>) -> Resumptio<'a, X, L>
    where
        X: 'a,
        K: 'a,
    {
        Resumptio::new(move |x| f(self.resume(x)))
    }
}

/// A one-shot continuation that borrows its response for the duration of
/// the call (used for state inspection and environment reads, so neither
/// needs `Clone`). English alias: `BorrowedResume`.
pub type ResumptioMutua<'a, X, K> = Box<dyn FnOnce(&X) -> K + 'a>;

// =============================================================================
// Effects and rows
// =============================================================================

/// An effect: a family of operations, each carrying at most one
/// continuation that ends in `K`. English alias: `KernelEffect`.
pub trait Effectus<'a> {
    /// The operations, with their continuations ending in `K`.
    type Op<K: 'a>: 'a;

    /// Post-compose every continuation in `op` with `f`. An operation holds at
    /// most one continuation, so `f` runs at most once.
    fn map_k<K: 'a, L: 'a>(op: Self::Op<K>, f: Box<dyn FnOnce(K) -> L + 'a>) -> Self::Op<L>;
}

/// A row of effects: an `HList` of [`Effectus`] types ending in [`Nihil`].
/// English alias: `KernelRow`.
pub trait Series<'a> {
    /// The coproduct of the row's operations, ending in `K`.
    type Summa<K: 'a>: 'a;

    /// Post-compose the continuation of whichever operation `sum` holds.
    fn map_summa<K: 'a, L: 'a>(
        sum: Self::Summa<K>,
        f: Box<dyn FnOnce(K) -> L + 'a>,
    ) -> Self::Summa<L>;
}

/// The empty row has no operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NullaOperatio {}

impl<'a> Series<'a> for Nihil {
    type Summa<K: 'a> = NullaOperatio;

    fn map_summa<K: 'a, L: 'a>(
        sum: NullaOperatio,
        _: Box<dyn FnOnce(K) -> L + 'a>,
    ) -> NullaOperatio {
        match sum {}
    }
}

impl<'a, E: Effectus<'a>, Rest: Series<'a>> Series<'a> for Coniunctio<E, Rest> {
    type Summa<K: 'a> = Aut<E::Op<K>, Rest::Summa<K>>;

    fn map_summa<K: 'a, L: 'a>(
        sum: Self::Summa<K>,
        f: Box<dyn FnOnce(K) -> L + 'a>,
    ) -> Self::Summa<L> {
        match sum {
            Aut::Sinister(op) => Aut::Sinister(E::map_k(op, f)),
            Aut::Dexter(rest) => Aut::Dexter(Rest::map_summa(rest, f)),
        }
    }
}

/// Index: the effect is at the head of the row. English alias: `Here`.
#[derive(Debug, Clone, Copy)]
pub struct Hic;

/// Index: the effect is in the tail of the row. English alias: `There`.
pub struct Illic<I>(PhantomData<I>);

/// `E` occurs in this row at index `I`. English alias: `Member`.
///
/// `I` is inferred; if `E` occurs twice the inference is ambiguous and the
/// program does not compile.
pub trait Membrum<'a, E: Effectus<'a>, I>: Series<'a> {
    /// The row with `E` removed.
    type Reliquum: Series<'a>;

    /// Embed an operation of `E` in the row's coproduct.
    fn inject<K: 'a>(op: E::Op<K>) -> Self::Summa<K>;

    /// Take an operation of `E` out of the coproduct, or return the rest.
    ///
    /// # Errors
    /// Returns the operation re-embedded in the remaining row when it does not
    /// belong to `E`.
    fn pluck<K: 'a>(
        sum: Self::Summa<K>,
    ) -> Result<E::Op<K>, <Self::Reliquum as Series<'a>>::Summa<K>>;
}

impl<'a, E: Effectus<'a>, Rest: Series<'a>> Membrum<'a, E, Hic> for Coniunctio<E, Rest> {
    type Reliquum = Rest;

    fn inject<K: 'a>(op: E::Op<K>) -> Self::Summa<K> {
        Aut::Sinister(op)
    }

    fn pluck<K: 'a>(sum: Self::Summa<K>) -> Result<E::Op<K>, Rest::Summa<K>> {
        match sum {
            Aut::Sinister(op) => Ok(op),
            Aut::Dexter(rest) => Err(rest),
        }
    }
}

impl<'a, E, F, Rest, I> Membrum<'a, E, Illic<I>> for Coniunctio<F, Rest>
where
    E: Effectus<'a>,
    F: Effectus<'a>,
    Rest: Membrum<'a, E, I>,
{
    type Reliquum = Coniunctio<F, Rest::Reliquum>;

    fn inject<K: 'a>(op: E::Op<K>) -> Self::Summa<K> {
        Aut::Dexter(Rest::inject(op))
    }

    fn pluck<K: 'a>(
        sum: Self::Summa<K>,
    ) -> Result<E::Op<K>, <Self::Reliquum as Series<'a>>::Summa<K>> {
        match sum {
            Aut::Sinister(other) => Err(Aut::Sinister(other)),
            Aut::Dexter(rest) => Rest::pluck(rest).map_err(Aut::Dexter),
        }
    }
}

// =============================================================================
// Programs
// =============================================================================

/// A program over the effect row `R` producing `A`. English alias: `Program`.
#[must_use = "a program does nothing until it is handled and run"]
pub enum Programma<'a, R: Series<'a> + 'a, A: 'a> {
    /// A finished value.
    Factum(A),
    /// A request with its one continuation.
    Petitio(Box<R::Summa<Self>>),
}

impl<'a, R: Series<'a> + 'a, A: 'a> Programma<'a, R, A> {
    /// A finished program.
    pub const fn pure(value: A) -> Self {
        Self::Factum(value)
    }

    /// Perform one operation of effect `E` whose response is the program's
    /// value. `make` receives the identity continuation and builds the
    /// operation around it.
    pub fn perform<E, I>(make: impl FnOnce(Resumptio<'a, A, Self>) -> E::Op<Self>) -> Self
    where
        E: Effectus<'a>,
        R: Membrum<'a, E, I>,
    {
        Self::Petitio(Box::new(R::inject(make(Resumptio::new(Self::Factum)))))
    }

    /// Sequence: run `self`, then the program `f` builds from its value.
    pub fn and_then<B: 'a, F>(self, f: F) -> Programma<'a, R, B>
    where
        F: FnOnce(A) -> Programma<'a, R, B> + 'a,
    {
        match self {
            Self::Factum(a) => f(a),
            Self::Petitio(sum) => Programma::Petitio(Box::new(R::map_summa(
                *sum,
                Box::new(move |next: Self| next.and_then(f)),
            ))),
        }
    }

    /// Transform the result.
    pub fn map<B: 'a, F>(self, f: F) -> Programma<'a, R, B>
    where
        F: FnOnce(A) -> B + 'a,
    {
        self.and_then(move |a| Programma::Factum(f(a)))
    }

    /// Run `self`, then `next`, keeping `next`'s result.
    pub fn then<B: 'a>(self, next: Programma<'a, R, B>) -> Programma<'a, R, B> {
        self.and_then(move |_| next)
    }

    /// Interpret effect `H::Effectus` with `handler`, removing it from the row.
    ///
    /// Requests for the handled effect are answered in a loop; requests for
    /// other effects are forwarded with the handler moved into their
    /// continuation, so handler state threads through the whole program.
    pub fn handle_with<H, I>(self, handler: H) -> Programma<'a, R::Reliquum, H::Exitus<A>>
    where
        H: Tractator<'a> + 'a,
        R: Membrum<'a, H::Effectus, I>,
    {
        let mut handler = handler;
        let mut program = self;
        loop {
            match program {
                Self::Factum(value) => return Programma::Factum(handler.finish(value)),
                Self::Petitio(sum) => match R::pluck(*sum) {
                    Ok(op) => match handler.respond(op) {
                        Progressus::Perge(next) => program = next,
                        Progressus::Desine(reason) => {
                            return Programma::Factum(handler.abort(reason));
                        }
                    },
                    Err(other) => {
                        return Programma::Petitio(Box::new(R::Reliquum::map_summa(
                            other,
                            Box::new(move |next: Self| next.handle_with(handler)),
                        )));
                    }
                },
            }
        }
    }
}

impl<'a, A: 'a> Programma<'a, Nihil, A> {
    /// Run a program whose every effect has been handled.
    ///
    /// Not available while any effect remains in the row:
    ///
    /// ```compile_fail,E0599
    /// use ordofp_core::HList;
    /// use ordofp_core::nexus::nucleus::{Programma, Status};
    ///
    /// struct Count;
    /// let program: Programma<'_, HList![Status<Count, u8>], u8> = Status::<Count, u8>::gets(|n: &u8| *n);
    /// let _ = program.run(); // error[E0599]: the state effect was never handled
    /// ```
    #[allow(
        clippy::uninhabited_references,
        reason = "the empty row's operation type is uninhabited, so this arm is uncallable; the empty match fails closed at compile time if that ever changes"
    )]
    pub fn run(self) -> A {
        match self {
            Self::Factum(value) => value,
            Self::Petitio(sum) => match *sum {},
        }
    }
}

// =============================================================================
// Handlers
// =============================================================================

/// What a handler does after answering a request. English alias: `HandlerStep`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progressus<K, X> {
    /// Continue with this program.
    Perge(K),
    /// Stop the program with this reason; its continuation is dropped.
    Desine(X),
}

/// Interprets one effect. English alias: `KernelHandler`.
///
/// `respond` is generic in `K`, the rest of the program: the only way to
/// produce a `K` is to resume the operation's continuation (once), and the
/// only alternative is to stop with [`Progressus::Desine`].
pub trait Tractator<'a> {
    /// The effect this handler interprets.
    type Effectus: Effectus<'a>;
    /// The result of a handled program producing `A`.
    type Exitus<A: 'a>: 'a;
    /// Why the handler stops a program early ([`Infallible`] if it never
    /// does).
    type Causa;

    /// Answer one request.
    fn respond<K: 'a>(
        &mut self,
        op: <Self::Effectus as Effectus<'a>>::Op<K>,
    ) -> Progressus<K, Self::Causa>;

    /// The program finished with `value`.
    fn finish<A: 'a>(self, value: A) -> Self::Exitus<A>;

    /// The handler stopped the program.
    fn abort<A: 'a>(self, reason: Self::Causa) -> Self::Exitus<A>;
}

// =============================================================================
// Built-in effects: State, Reader, Writer, Error
// =============================================================================

/// Mutable state `S`, identified by the tag `T`. English alias: `TaggedState`.
pub struct Status<T, S>(PhantomData<fn() -> (T, S)>);

/// Operations of [`Status`].
pub enum StatusOp<'a, S, K> {
    /// Read the state by reference and continue.
    Inspect(ResumptioMutua<'a, S, K>),
    /// Replace the state with `f(state)`, moving it, and continue.
    Modify(Box<dyn FnOnce(S) -> S + 'a>, Resumptio<'a, (), K>),
}

impl<'a, T: 'a, S: 'a> Effectus<'a> for Status<T, S> {
    type Op<K: 'a> = StatusOp<'a, S, K>;

    fn map_k<K: 'a, L: 'a>(op: Self::Op<K>, f: Box<dyn FnOnce(K) -> L + 'a>) -> Self::Op<L> {
        match op {
            StatusOp::Inspect(k) => StatusOp::Inspect(Box::new(move |s: &S| f(k(s)))),
            StatusOp::Modify(g, k) => StatusOp::Modify(g, k.map(f)),
        }
    }
}

impl<'a, T: 'a, S: 'a> Status<T, S> {
    /// Read a projection of the state; the state needs no `Clone`.
    pub fn gets<R, I, X: 'a>(f: impl FnOnce(&S) -> X + 'a) -> Programma<'a, R, X>
    where
        R: Membrum<'a, Self, I> + 'a,
    {
        Programma::Petitio(Box::new(R::inject(StatusOp::Inspect(Box::new(
            move |s: &S| Programma::Factum(f(s)),
        )))))
    }

    /// Read a copy of the state.
    pub fn get<R, I>() -> Programma<'a, R, S>
    where
        R: Membrum<'a, Self, I> + 'a,
        S: Clone,
    {
        Self::gets(S::clone)
    }

    /// Replace the state with `f(state)`; the old state is moved into `f`.
    pub fn modify<R, I>(f: impl FnOnce(S) -> S + 'a) -> Programma<'a, R, ()>
    where
        R: Membrum<'a, Self, I> + 'a,
    {
        Programma::perform::<Self, I>(|k| StatusOp::Modify(Box::new(f), k))
    }

    /// Replace the state.
    pub fn put<R, I>(state: S) -> Programma<'a, R, ()>
    where
        R: Membrum<'a, Self, I> + 'a,
    {
        Self::modify(move |_| state)
    }

    /// Handle this state effect starting from `initial`; the result pairs the
    /// program's value with the final state.
    pub fn handle<R, I, A: 'a>(
        program: Programma<'a, R, A>,
        initial: S,
    ) -> Programma<'a, R::Reliquum, (A, S)>
    where
        R: Membrum<'a, Self, I> + 'a,
    {
        program.handle_with(TractatorStatus::<T, S> {
            state: Some(initial),
            _tag: PhantomData,
        })
    }
}

/// The [`Status`] handler: holds the state between requests.
pub struct TractatorStatus<T, S> {
    // `Option` only so `Modify` can move the state into its function.
    state: Option<S>,
    _tag: PhantomData<fn() -> T>,
}

impl<T, S> TractatorStatus<T, S> {
    const fn state(&self) -> &S {
        self.state
            .as_ref()
            .expect("state is restored after every modification")
    }
}

impl<'a, T: 'a, S: 'a> Tractator<'a> for TractatorStatus<T, S> {
    type Effectus = Status<T, S>;
    type Exitus<A: 'a> = (A, S);
    type Causa = Infallible;

    fn respond<K: 'a>(&mut self, op: StatusOp<'a, S, K>) -> Progressus<K, Infallible> {
        match op {
            StatusOp::Inspect(k) => Progressus::Perge(k(self.state())),
            StatusOp::Modify(f, k) => {
                let old = self
                    .state
                    .take()
                    .expect("state is restored after every modification");
                self.state = Some(f(old));
                Progressus::Perge(k.resume(()))
            }
        }
    }

    fn finish<A: 'a>(self, value: A) -> (A, S) {
        let state = self
            .state
            .expect("state is restored after every modification");
        (value, state)
    }

    fn abort<A: 'a>(self, reason: Infallible) -> (A, S) {
        match reason {}
    }
}

/// A read-only environment `E`, identified by the tag `T`. English alias:
/// `TaggedReader`.
pub struct Lector<T, E>(PhantomData<fn() -> (T, E)>);

/// Operations of [`Lector`].
pub enum LectorOp<'a, E, K> {
    /// Read the environment by reference and continue.
    Asks(ResumptioMutua<'a, E, K>),
}

impl<'a, T: 'a, E: 'a> Effectus<'a> for Lector<T, E> {
    type Op<K: 'a> = LectorOp<'a, E, K>;

    fn map_k<K: 'a, L: 'a>(op: Self::Op<K>, f: Box<dyn FnOnce(K) -> L + 'a>) -> Self::Op<L> {
        match op {
            LectorOp::Asks(k) => LectorOp::Asks(Box::new(move |e: &E| f(k(e)))),
        }
    }
}

impl<'a, T: 'a, E: 'a> Lector<T, E> {
    /// Read a projection of the environment; it needs no `Clone`.
    pub fn asks<R, I, X: 'a>(f: impl FnOnce(&E) -> X + 'a) -> Programma<'a, R, X>
    where
        R: Membrum<'a, Self, I> + 'a,
    {
        Programma::Petitio(Box::new(R::inject(LectorOp::Asks(Box::new(
            move |e: &E| Programma::Factum(f(e)),
        )))))
    }

    /// Handle this environment effect with `environment`.
    pub fn handle<R, I, A: 'a>(
        program: Programma<'a, R, A>,
        environment: E,
    ) -> Programma<'a, R::Reliquum, A>
    where
        R: Membrum<'a, Self, I> + 'a,
    {
        program.handle_with(TractatorLector::<T, E> {
            environment,
            _tag: PhantomData,
        })
    }
}

/// The [`Lector`] handler.
pub struct TractatorLector<T, E> {
    environment: E,
    _tag: PhantomData<fn() -> T>,
}

impl<'a, T: 'a, E: 'a> Tractator<'a> for TractatorLector<T, E> {
    type Effectus = Lector<T, E>;
    type Exitus<A: 'a> = A;
    type Causa = Infallible;

    fn respond<K: 'a>(&mut self, op: LectorOp<'a, E, K>) -> Progressus<K, Infallible> {
        match op {
            LectorOp::Asks(k) => Progressus::Perge(k(&self.environment)),
        }
    }

    fn finish<A: 'a>(self, value: A) -> A {
        value
    }

    fn abort<A: 'a>(self, reason: Infallible) -> A {
        match reason {}
    }
}

/// An append-only log of `W`, identified by the tag `T`. English alias:
/// `TaggedWriter`.
pub struct Scriptor<T, W>(PhantomData<fn() -> (T, W)>);

/// Operations of [`Scriptor`].
pub enum ScriptorOp<'a, W, K> {
    /// Append an entry and continue.
    Tell(W, Resumptio<'a, (), K>),
}

impl<'a, T: 'a, W: 'a> Effectus<'a> for Scriptor<T, W> {
    type Op<K: 'a> = ScriptorOp<'a, W, K>;

    fn map_k<K: 'a, L: 'a>(op: Self::Op<K>, f: Box<dyn FnOnce(K) -> L + 'a>) -> Self::Op<L> {
        match op {
            ScriptorOp::Tell(w, k) => ScriptorOp::Tell(w, k.map(f)),
        }
    }
}

impl<'a, T: 'a, W: 'a> Scriptor<T, W> {
    /// Append `entry` to the log.
    pub fn tell<R, I>(entry: W) -> Programma<'a, R, ()>
    where
        R: Membrum<'a, Self, I> + 'a,
    {
        Programma::perform::<Self, I>(|k| ScriptorOp::Tell(entry, k))
    }

    /// Handle this log, collecting its entries in order.
    pub fn handle<R, I, A: 'a>(
        program: Programma<'a, R, A>,
    ) -> Programma<'a, R::Reliquum, (A, Vec<W>)>
    where
        R: Membrum<'a, Self, I> + 'a,
    {
        program.handle_with(TractatorScriptor::<T, W> {
            entries: Vec::new(),
            _tag: PhantomData,
        })
    }
}

/// The [`Scriptor`] handler.
pub struct TractatorScriptor<T, W> {
    entries: Vec<W>,
    _tag: PhantomData<fn() -> T>,
}

impl<'a, T: 'a, W: 'a> Tractator<'a> for TractatorScriptor<T, W> {
    type Effectus = Scriptor<T, W>;
    type Exitus<A: 'a> = (A, Vec<W>);
    type Causa = Infallible;

    fn respond<K: 'a>(&mut self, op: ScriptorOp<'a, W, K>) -> Progressus<K, Infallible> {
        match op {
            ScriptorOp::Tell(entry, k) => {
                self.entries.push(entry);
                Progressus::Perge(k.resume(()))
            }
        }
    }

    fn finish<A: 'a>(self, value: A) -> (A, Vec<W>) {
        (value, self.entries)
    }

    fn abort<A: 'a>(self, reason: Infallible) -> (A, Vec<W>) {
        match reason {}
    }
}

/// Failure with `E`, identified by the tag `T`. English alias: `TaggedError`.
pub struct Erratum<T, E>(PhantomData<fn() -> (T, E)>);

/// Operations of [`Erratum`].
pub enum ErratumOp<E, K> {
    /// Stop with an error. There is no continuation to resume.
    Raise(E, PhantomData<fn() -> K>),
}

impl<'a, T: 'a, E: 'a> Effectus<'a> for Erratum<T, E> {
    type Op<K: 'a> = ErratumOp<E, K>;

    fn map_k<K: 'a, L: 'a>(op: Self::Op<K>, _: Box<dyn FnOnce(K) -> L + 'a>) -> Self::Op<L> {
        match op {
            ErratumOp::Raise(e, _) => ErratumOp::Raise(e, PhantomData),
        }
    }
}

impl<'a, T: 'a, E: 'a> Erratum<T, E> {
    /// Fail with `error`.
    pub fn raise<R, I, A: 'a>(error: E) -> Programma<'a, R, A>
    where
        R: Membrum<'a, Self, I> + 'a,
    {
        Programma::Petitio(Box::new(R::inject(ErratumOp::Raise(error, PhantomData))))
    }

    /// Handle failures: `Ok` when the program finishes, `Err` at the first
    /// raised error (the rest of the program is dropped, never resumed).
    pub fn handle<R, I, A: 'a>(
        program: Programma<'a, R, A>,
    ) -> Programma<'a, R::Reliquum, Result<A, E>>
    where
        R: Membrum<'a, Self, I> + 'a,
    {
        program.handle_with(TractatorErratum::<T, E>(PhantomData))
    }
}

/// The [`Erratum`] handler.
pub struct TractatorErratum<T, E>(PhantomData<fn() -> (T, E)>);

impl<'a, T: 'a, E: 'a> Tractator<'a> for TractatorErratum<T, E> {
    type Effectus = Erratum<T, E>;
    type Exitus<A: 'a> = Result<A, E>;
    type Causa = E;

    fn respond<K: 'a>(&mut self, op: ErratumOp<E, K>) -> Progressus<K, E> {
        match op {
            ErratumOp::Raise(error, _) => Progressus::Desine(error),
        }
    }

    fn finish<A: 'a>(self, value: A) -> Result<A, E> {
        Ok(value)
    }

    fn abort<A: 'a>(self, reason: E) -> Result<A, E> {
        Err(reason)
    }
}

#[cfg(test)]
mod tests;
