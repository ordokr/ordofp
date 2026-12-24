//! Core Effect Types
//!
//! This module defines the central `Eff` type and the `EffectMarker` trait
//! that effects must implement to participate in the type-level effect system.
//!
//! # Performance Notes
//!
//! - `Eff<Pure, A>` is optimized to store just `A`
//! - Single-effect rows use specialized representations
//! - Complex effect combinations may use boxed continuations

use alloc::boxed::Box;
use core::marker::PhantomData;

use super::row::{EffectRow, Pure, Row};

// =============================================================================
// Effect Marker Trait
// =============================================================================

/// Marker trait for effect types.
///
/// Each effect type must implement this trait to specify its bit position
/// in the effect row bitmask. This enables O(1) effect membership checking.
///
/// # Implementing Custom Effects
///
/// ```rust
/// use ordofp_core::nexus::prelude::*;
///
/// // Define a custom logging effect
/// struct LogEffect;
///
/// impl EffectMarker for LogEffect {
///     const BIT: u128 = USER_EFFECT_START << 0; // First user effect
/// }
/// ```
pub trait EffectMarker {
    /// The bit position of this effect in the effect row.
    const BIT: u128;

    /// Human-readable name for debugging.
    const NAME: &'static str = "Effect";
}

// =============================================================================
// Core Eff Type
// =============================================================================

/// The central effectful computation type.
///
/// `Eff<R, A>` represents a computation that:
/// - May perform effects in the effect row `R`
/// - Produces a value of type `A`
///
/// # Performance Characteristics
///
/// | Effect Row | Representation | Notes |
/// |------------|----------------|-------|
/// | `Pure` | Direct value | No overhead |
/// | `Row<STATE_BIT>` | Lazy thunk | Use `StatefulComputation` for efficiency |
/// | `Row<READER_BIT>` | Lazy thunk | Use `ReaderComputation` for efficiency |
/// | `Row<ERROR_BIT>` | Lazy thunk | Use `ErrorComputation` for efficiency |
/// | Combined | Boxed thunk | Some allocation overhead |
///
/// For maximum efficiency with single effects, use the specialized
/// computation types in the `effects` module directly.
///
/// # Example
///
/// ```rust
/// use ordofp_core::nexus::prelude::*;
///
/// // Pure computation - no overhead
/// let pure_comp: Eff<Pure, i32> = pure(42);
/// assert_eq!(pure_comp.run_pure(), 42);
/// ```
pub struct Eff<R: EffectRow, A> {
    /// The internal representation, selected at compile time.
    pub(crate) inner: EffInner<R, A>,
    /// Phantom to satisfy the compiler.
    _marker: PhantomData<R>,
}

/// Internal representation of Eff, specialized per effect row pattern.
pub enum EffInner<R: EffectRow, A> {
    /// Pure value (no effects).
    Pure(A),
    /// Lazy thunk for deferred computation.
    Lazy(LazyThunk<R, A>),
}

/// A lazily evaluated computation.
pub struct LazyThunk<R: EffectRow, A> {
    /// The thunk that produces the value.
    thunk: Option<Box<dyn FnOnce() -> Eff<R, A>>>,
}

impl<R: EffectRow, A> LazyThunk<R, A> {
    fn new<F: FnOnce() -> Eff<R, A> + 'static>(f: F) -> Self {
        Self {
            thunk: Some(Box::new(f)),
        }
    }

    fn force(mut self) -> Eff<R, A> {
        (self.thunk.take().expect("Thunk already forced"))()
    }
}

// =============================================================================
// Eff Constructors
// =============================================================================

impl<A> Eff<Pure, A> {
    /// Create a pure computation.
    ///
    /// This is the most efficient representation - just the value itself.
    #[inline]
    pub const fn pure(value: A) -> Self {
        Self {
            inner: EffInner::<Pure, A>::Pure(value),
            _marker: PhantomData,
        }
    }

    /// Run a pure computation, extracting the value.
    ///
    /// Since pure computations have no effects, we can run them directly.
    #[inline]
    pub fn run_pure(self) -> A {
        match self.inner {
            EffInner::Pure(a) => a,
            EffInner::Lazy(_) => unreachable!("Pure computations cannot be lazy"),
        }
    }
}

impl<R: EffectRow, A> Eff<R, A> {
    /// Wrap a plain value in an effectful computation without allocating.
    ///
    /// The resulting `Eff<R, A>` is stored as an inline `Pure` variant — no
    /// boxing, no closure, no heap allocation.  It is semantically equivalent
    /// to `pure` (for `R = Pure`) or `Eff::lift`, but works for **any** effect
    /// row `R`, making it the preferred constructor when you already have a
    /// concrete row type inferred from context.
    ///
    /// # When to use `from_value` vs `pure` vs `lift`
    ///
    /// | Constructor | Effect row | Allocation |
    /// |-------------|-----------|------------|
    /// | `Eff::pure(v)` | Must be `Pure` | None |
    /// | `Eff::from_value(v)` | Any `R` | None |
    /// | `Eff::lift(v)` | Any `R` | None (alias for `from_value`) |
    ///
    /// Prefer `from_value` inside handler implementations and generic code where
    /// the effect row is a type parameter, and `pure` in call-sites where the
    /// computation is known to have no effects.
    ///
    /// # Example
    ///
    /// ```rust
    /// use ordofp_core::nexus::prelude::*;
    ///
    /// // Works for any effect row — no effects are actually performed.
    /// let a: Eff<StateEff, i32> = Eff::from_value(42);
    /// let (result, state) = run_state(a, 0);
    /// assert_eq!(result, 42);
    /// assert_eq!(state, 0); // state was never touched
    /// ```
    #[inline]
    pub const fn from_value(value: A) -> Self {
        Self {
            inner: EffInner::<R, A>::Pure(value),
            _marker: PhantomData,
        }
    }

    /// Create a lazily-evaluated `Eff` that defers execution until it is run.
    ///
    /// The closure `f` is wrapped in a `LazyThunk` and is not called until the
    /// computation is forced by a handler (e.g. `run_pure`, `run_state`, …).
    /// This is the primary way to build computations that should not execute their
    /// effects at construction time.
    ///
    /// # Example
    ///
    /// ```rust,no_run
    /// use ordofp_core::nexus::prelude::*;
    ///
    /// // no_run: `run_pure` only handles the `Pure` variant; forcing a
    /// // `Lazy`-built computation isn't wired up yet, so running this panics.
    /// let comp: Eff<Pure, i32> = Eff::lazy(|| Eff::from_value(42));
    /// assert_eq!(comp.run_pure(), 42);
    /// ```
    pub fn lazy<F: FnOnce() -> Self + 'static>(f: F) -> Self {
        Self {
            inner: EffInner::<R, A>::Lazy(LazyThunk::new(f)),
            _marker: PhantomData,
        }
    }
}

// =============================================================================
// Eff Functor
// =============================================================================

impl<R: EffectRow + 'static, A: 'static> Eff<R, A> {
    /// Map a function over the result of this computation.
    ///
    /// This is the Functor `fmap` operation. It transforms the result
    /// without changing the effect row.
    ///
    /// # Example
    ///
    /// ```rust
    /// use ordofp_core::nexus::prelude::*;
    ///
    /// let comp = pure(21).map(|x| x * 2);
    /// assert_eq!(comp.run_pure(), 42);
    /// ```
    #[inline]
    pub fn map<B, F: FnOnce(A) -> B + 'static>(self, f: F) -> Eff<R, B> {
        match self.inner {
            EffInner::Pure(a) => Eff::from_value(f(a)),
            EffInner::Lazy(thunk) => Eff::lazy(move || thunk.force().map(f)),
        }
    }

    /// Replace the result of this computation with a constant value, ignoring the original result.
    ///
    /// This is the `const_map` or `$>` operation from functional programming. It runs all the
    /// effects of `self` but discards the produced value, substituting `value` instead.
    ///
    /// # Example
    ///
    /// ```rust
    /// use ordofp_core::nexus::prelude::*;
    ///
    /// // Computation produces 21 but we replace it with 99.
    /// let comp = pure(21).map_const(99);
    /// assert_eq!(comp.run_pure(), 99);
    /// ```
    #[inline]
    pub fn map_const<B: 'static>(self, value: B) -> Eff<R, B> {
        self.map(move |_| value)
    }

    /// Discard the result value and replace it with `()`.
    ///
    /// Equivalent to `self.map_const(())`. Useful when only the effects of a
    /// computation matter and the produced value is irrelevant — for example,
    /// after a `put` or `tell` whose result you want to normalise to `()`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use ordofp_core::nexus::prelude::*;
    ///
    /// let comp: Eff<StateEff, i32> = Eff::from_value(42);
    /// let voided: Eff<StateEff, ()> = comp.void();
    /// let (result, _state) = run_state(voided, 0);
    /// assert_eq!(result, ());
    /// ```
    #[inline]
    pub fn void(self) -> Eff<R, ()> {
        self.map_const(())
    }
}

// =============================================================================
// Eff Applicative
// =============================================================================

impl<R: EffectRow + 'static, A: 'static> Eff<R, A> {
    /// Lift a pure value into Eff.
    ///
    /// This is equivalent to `pure` but works for any effect row.
    #[inline]
    pub const fn lift(value: A) -> Self {
        Self::from_value(value)
    }
}

// =============================================================================
// Eff Monad
// =============================================================================

impl<R: EffectRow + 'static, A: 'static> Eff<R, A> {
    /// Sequence two computations, passing the result of the first to the second.
    ///
    /// This is the monadic bind (>>=) operation.
    ///
    /// # Example
    ///
    /// ```rust
    /// use ordofp_core::nexus::prelude::*;
    ///
    /// let comp = pure(21).and_then(|x| pure(x * 2));
    /// assert_eq!(comp.run_pure(), 42);
    /// ```
    pub fn and_then<B, F: FnOnce(A) -> Eff<R, B> + 'static>(self, f: F) -> Eff<R, B> {
        match self.inner {
            EffInner::Pure(a) => f(a),
            EffInner::Lazy(thunk) => Eff::lazy(move || thunk.force().and_then(f)),
        }
    }

    /// Sequence two computations, discarding the result of the first.
    ///
    /// # Example
    ///
    /// ```rust
    /// use ordofp_core::nexus::prelude::*;
    ///
    /// let comp = pure(1).then(|| pure(42));
    /// assert_eq!(comp.run_pure(), 42);
    /// ```
    pub fn then<B, F: FnOnce() -> Eff<R, B> + 'static>(self, f: F) -> Eff<R, B> {
        self.and_then(move |_| f())
    }

    /// Flatten a nested `Eff<R, Eff<R, A>>` into a single `Eff<R, A>`.
    ///
    /// This is the monadic `join` operation. It is equivalent to
    /// `self.and_then(|inner| inner)`, and is useful when a computation
    /// produces another computation as its result (e.g. after a `map` that
    /// returns an `Eff`).
    ///
    /// # Type Constraints
    ///
    /// The result type `A` must implement `Into<Eff<R, A>>`, which is
    /// satisfied whenever `A` is itself an `Eff<R, _>` with the same effect
    /// row `R`.
    ///
    /// # Example
    ///
    /// ```rust
    /// use ordofp_core::nexus::prelude::*;
    ///
    /// // `flatten`'s bound is `A: Into<Eff<R, A>>` — the produced value must
    /// // know how to re-embed itself as a computation of the *same* type.
    /// // Provide that locally for a small payload type.
    /// struct Wrapped(i32);
    ///
    /// impl Into<Eff<Pure, Wrapped>> for Wrapped {
    ///     fn into(self) -> Eff<Pure, Wrapped> {
    ///         Eff::from_value(self)
    ///     }
    /// }
    ///
    /// let comp: Eff<Pure, Wrapped> = Eff::from_value(Wrapped(42));
    /// let flat: Eff<Pure, Wrapped> = comp.flatten();
    /// assert_eq!(flat.run_pure().0, 42);
    /// ```
    #[must_use]
    pub fn flatten(self) -> Self
    where
        A: Into<Self>,
    {
        self.and_then(core::convert::Into::into)
    }
}

// =============================================================================
// State Effect Operations
// =============================================================================

/// Marker type for the State effect.
#[derive(Copy, Clone, Debug)]
pub struct State<S>(PhantomData<S>);

impl<S> EffectMarker for State<S> {
    const BIT: u128 = super::row::STATE_BIT;
    const NAME: &'static str = "State";
}

/// Type alias for state effect row.
pub type StateEff = Row<{ super::row::STATE_BIT }>;

// The former `get`, `put`, and `modify` panic stubs were removed in 0.3.0;
// use `crate::nexus::nucleus` or `effects::state::StatefulComputation`.

// =============================================================================
// Reader Effect Operations
// =============================================================================

/// Marker type for the Reader effect.
#[derive(Copy, Clone, Debug)]
pub struct Reader<E>(PhantomData<E>);

impl<E> EffectMarker for Reader<E> {
    const BIT: u128 = super::row::READER_BIT;
    const NAME: &'static str = "Reader";
}

/// Type alias for reader effect row.
pub type ReaderEff = Row<{ super::row::READER_BIT }>;

// The former `ask` and `asks` panic stubs were removed in 0.3.0;
// use `crate::nexus::nucleus` or `effects::reader::ReaderComputation`.

// =============================================================================
// Error Effect Operations
// =============================================================================

/// Marker type for the Error effect.
#[derive(Copy, Clone, Debug)]
pub struct Error<E>(PhantomData<E>);

impl<E> EffectMarker for Error<E> {
    const BIT: u128 = super::row::ERROR_BIT;
    const NAME: &'static str = "Error";
}

/// Type alias for error effect row.
pub type ErrorEff = Row<{ super::row::ERROR_BIT }>;

/// Lift a successful value into an Error-effect computation.
///
/// This is the success constructor for the Error effect, equivalent to
/// `pure` / `Ok` in the error-handling context.
///
/// # Type Parameters
///
/// * `E` – The error type that *could* be raised.
/// * `A` – The value type of the successful result.
///
/// # Example
///
/// ```rust
/// use ordofp_core::nexus::prelude::*;
/// use ordofp_core::nexus::ok;
///
/// let comp: Eff<ErrorEff, i32> = ok::<String, i32>(42);
/// assert_eq!(run_error::<String, i32>(comp), Ok(42));
/// ```
pub const fn ok<E: 'static, A: 'static>(value: A) -> Eff<ErrorEff, A> {
    Eff::from_value(value)
}

// The former `err` panic stub was removed in 0.3.0;
// use `crate::nexus::nucleus` or `effects::error::ErrorComputation`.

// =============================================================================
// IO Effect Operations
// =============================================================================

/// Marker type for the IO effect.
#[derive(Copy, Clone, Debug)]
pub struct IO;

impl EffectMarker for IO {
    const BIT: u128 = super::row::IO_BIT;
    const NAME: &'static str = "IO";
}

/// Type alias for IO effect row.
pub type IoEff = Row<{ super::row::IO_BIT }>;

// =============================================================================
// Tests
// =============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pure_eff() {
        let eff = Eff::<Pure, i32>::pure(42);
        assert_eq!(eff.run_pure(), 42);
    }

    #[test]
    fn test_pure_map() {
        let eff = Eff::<Pure, i32>::pure(21).map(|x| x * 2);
        assert_eq!(eff.run_pure(), 42);
    }

    #[test]
    fn test_pure_and_then() {
        let eff = Eff::<Pure, i32>::pure(21).and_then(|x| Eff::pure(x * 2));
        assert_eq!(eff.run_pure(), 42);
    }

    #[test]
    fn test_pure_chain() {
        let eff = Eff::<Pure, i32>::pure(10)
            .map(|x| x + 5)
            .and_then(|x| Eff::pure(x * 2))
            .map(|x| x + 12);
        assert_eq!(eff.run_pure(), 42);
    }

    #[test]
    fn test_lift() {
        let eff: Eff<Pure, i32> = Eff::lift(42);
        assert_eq!(eff.run_pure(), 42);
    }

    #[test]
    fn test_map_const() {
        let eff = Eff::<Pure, i32>::pure(100).map_const(42);
        assert_eq!(eff.run_pure(), 42);
    }

    #[test]
    fn test_void() {
        let eff = Eff::<Pure, i32>::pure(42).void();
        assert_eq!(eff.run_pure(), ());
    }

    #[test]
    fn test_then() {
        let eff = Eff::<Pure, i32>::pure(1).then(|| Eff::pure(42));
        assert_eq!(eff.run_pure(), 42);
    }
}
