//! `Consilium` (English: `Plan`): inspectable programs built from selective
//! functors. **Preview** behind the `plan` feature.
//!
//! > *"Consilium est rationis ordinatio ad finem."* — Counsel is reason
//! > ordering things toward an end. (after Aquinas, ST I-II q.14)
//!
//! A plan describes its operations as **data** and has two interpreters:
//!
//! 1. [`Consilium::analyze`] lists every operation the plan *could* perform,
//!    which of them are certain and which are conditional, and which earlier
//!    operations decide whether a conditional one runs. It takes `&self` and
//!    has no handlers, so it cannot perform an operation.
//! 2. [`Consilium::run`] (or [`run_traced`](Consilium::run_traced)) consumes
//!    the plan and performs only the operations on the branches actually
//!    selected, using caller-supplied handlers.
//!
//! The expressive power sits between applicative and monadic composition
//! (Mokhov, Lukyanov, Marlow and Dimino, *Selective Applicative Functors*,
//! ICFP 2019): [`zip`](Consilium::zip) runs independent plans, and
//! [`select`](Consilium::select), [`branch`](Consilium::branch) and
//! [`if_then_else`](Consilium::if_then_else) choose between *declared*
//! alternatives at run time. There is deliberately no `flat_map`: a plan whose
//! next operation is computed from an earlier result would no longer be
//! completely inspectable.
//!
//! # Example: load configuration if it exists
//!
//! ```rust
//! use ordofp_core::plan::{Consilium, Necessitas, Petitio, Responsor};
//!
//! struct Exists(&'static str);
//! struct Read(&'static str);
//! impl Petitio for Exists {
//!     type Responsum = bool;
//!     fn genus(&self) -> &'static str { "file.exists" }
//!     fn descriptio(&self) -> String { self.0.into() }
//! }
//! impl Petitio for Read {
//!     type Responsum = String;
//!     fn genus(&self) -> &'static str { "file.read" }
//!     fn descriptio(&self) -> String { self.0.into() }
//! }
//!
//! /// An in-memory file system: the test interpreter.
//! struct Memory(Option<String>);
//! impl Responsor<Exists> for Memory {
//!     fn respond(&mut self, _: Exists) -> bool { self.0.is_some() }
//! }
//! impl Responsor<Read> for Memory {
//!     fn respond(&mut self, _: Read) -> String { self.0.clone().unwrap_or_default() }
//! }
//!
//! fn config<'a>() -> Consilium<'a, Memory, String> {
//!     Consilium::perform(Exists("app.toml")).if_then_else(
//!         Consilium::perform(Read("app.toml")),
//!         Consilium::pure(String::from("defaults")),
//!     )
//! }
//!
//! // Analysis: the read is possible but conditional on the existence check.
//! let analysis = config().analyze();
//! assert_eq!(analysis.occurrences.len(), 2);
//! assert_eq!(analysis.occurrences[0].necessity, Necessitas::Certa);
//! assert_eq!(analysis.occurrences[1].necessity, Necessitas::Contingens);
//! assert_eq!(analysis.occurrences[1].depends_on, [0]);
//!
//! // Execution: the unselected read never runs.
//! let (value, trace) = config().run_traced(&mut Memory(None));
//! assert_eq!(value, "defaults");
//! assert_eq!(trace.len(), 1);
//! assert_eq!(config().run(&mut Memory(Some("x = 1".into()))), "x = 1");
//! ```
//!
//! # What analysis does and does not claim
//!
//! - **Complete by construction.** Every operation is a first-order request
//!   value fixed when the plan is built, so analysis sees all of them. A
//!   request cannot depend on an earlier response; only the branch choice
//!   can.
//! - **Conditional means possible.** An operation under a selective branch is
//!   reported as [`Necessitas::Contingens`], never as certain.
//! - **Closures stay opaque.** Functions given to `map`, `select` and friends
//!   are pure transformations by contract; analysis neither inspects nor
//!   runs them, and it cannot detect a closure that performs side effects.
//! - **Metadata, not a sandbox.** Analysis describes declared operations. It
//!   is not a security boundary.
//!
//! # Preview status
//!
//! The interpreter is synchronous and its execution closures are boxed
//! (`Box<dyn FnOnce>`, neither `Send` nor `Sync`). The selective laws are
//! checked in this module's tests by comparing results *and* operation traces.

use alloc::boxed::Box;
use alloc::collections::BTreeSet;
use alloc::string::String;
use alloc::vec::Vec;

use crate::datatypes::Aut;

/// A first-order operation request. English alias: `Request`.
///
/// The request value is fixed when the plan is built; its
/// [`genus`](Self::genus) and [`descriptio`](Self::descriptio) are recorded
/// for analysis at that point.
pub trait Petitio {
    /// The response a handler produces for this request.
    type Responsum;

    /// A stable operation kind, such as `"file.read"`.
    fn genus(&self) -> &'static str;

    /// A human-readable rendering of the request's arguments.
    fn descriptio(&self) -> String {
        String::new()
    }
}

/// Answers requests of type `R` during execution. English alias:
/// `RequestHandler`.
///
/// One handler type usually implements this for every request in a plan's
/// vocabulary: an in-memory implementation for tests and a real one for the
/// application run the same plan.
pub trait Responsor<R: Petitio> {
    /// Perform the request.
    fn respond(&mut self, request: R) -> R::Responsum;
}

/// One declared operation: its kind and rendered arguments. English alias:
/// `OperationInfo`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct OperatioDescripta {
    /// The operation kind ([`Petitio::genus`]).
    pub genus: &'static str,
    /// The rendered arguments ([`Petitio::descriptio`]).
    pub descriptio: String,
}

/// The static shape of a plan: what analysis reads. English alias:
/// `PlanShape`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Forma {
    /// No operation.
    Purum,
    /// A single operation.
    Operatio(OperatioDescripta),
    /// Independent parts that all run, left to right.
    Seriatim(Vec<Self>),
    /// `select`: `conditio` always runs; `tractatio` runs only when the
    /// condition yields `Aut::Sinister`.
    Electio {
        /// The deciding part.
        conditio: Box<Self>,
        /// The part that runs only on `Sinister`.
        tractatio: Box<Self>,
    },
    /// `branch`: `conditio` always runs, then exactly one of the two arms.
    Ramus {
        /// The deciding part.
        conditio: Box<Self>,
        /// Runs on `Aut::Sinister`.
        sinister: Box<Self>,
        /// Runs on `Aut::Dexter`.
        dexter: Box<Self>,
    },
}

impl Forma {
    fn seriatim(left: Self, right: Self) -> Self {
        match (left, right) {
            (Self::Purum, other) | (other, Self::Purum) => other,
            (Self::Seriatim(mut l), Self::Seriatim(r)) => {
                l.extend(r);
                Self::Seriatim(l)
            }
            (Self::Seriatim(mut l), r) => {
                l.push(r);
                Self::Seriatim(l)
            }
            (l, Self::Seriatim(mut r)) => {
                r.insert(0, l);
                Self::Seriatim(r)
            }
            (l, r) => Self::Seriatim(alloc::vec![l, r]),
        }
    }
}

/// Whether an operation runs on every execution. English alias: `Necessity`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Necessitas {
    /// Runs on every execution.
    Certa,
    /// Runs only on some branch choices.
    Contingens,
}

/// One possible operation found by analysis. English alias: `Occurrence`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occursus {
    /// The declared operation.
    pub operation: OperatioDescripta,
    /// Certain or conditional.
    pub necessity: Necessitas,
    /// Indices (into [`Analysis::occurrences`]) of the operations whose
    /// responses decide whether this one runs. Empty for certain operations.
    pub depends_on: Vec<usize>,
}

/// The result of [`Consilium::analyze`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Analysis {
    /// Every possible operation, in declaration order.
    pub occurrences: Vec<Occursus>,
}

impl Analysis {
    /// Operations that run on every execution.
    pub fn certain(&self) -> impl Iterator<Item = &OperatioDescripta> {
        self.occurrences
            .iter()
            .filter(|o| o.necessity == Necessitas::Certa)
            .map(|o| &o.operation)
    }

    /// Operations that run only on some branch choices.
    pub fn conditional(&self) -> impl Iterator<Item = &OperatioDescripta> {
        self.occurrences
            .iter()
            .filter(|o| o.necessity == Necessitas::Contingens)
            .map(|o| &o.operation)
    }

    /// The distinct operation kinds the plan may perform.
    #[must_use]
    pub fn genera(&self) -> BTreeSet<&'static str> {
        self.occurrences.iter().map(|o| o.operation.genus).collect()
    }

    fn walk(&mut self, forma: &Forma, conditional: bool, guards: &[usize]) {
        match forma {
            Forma::Purum => {}
            Forma::Operatio(info) => self.occurrences.push(Occursus {
                operation: info.clone(),
                necessity: if conditional {
                    Necessitas::Contingens
                } else {
                    Necessitas::Certa
                },
                depends_on: guards.to_vec(),
            }),
            Forma::Seriatim(parts) => {
                for part in parts {
                    self.walk(part, conditional, guards);
                }
            }
            Forma::Electio {
                conditio,
                tractatio,
            } => {
                let inner = self.walk_condition(conditio, conditional, guards);
                self.walk(tractatio, true, &inner);
            }
            Forma::Ramus {
                conditio,
                sinister,
                dexter,
            } => {
                let inner = self.walk_condition(conditio, conditional, guards);
                self.walk(sinister, true, &inner);
                self.walk(dexter, true, &inner);
            }
        }
    }

    /// Walk a deciding part; return the guards for what it decides: the
    /// enclosing guards plus every operation inside the condition.
    fn walk_condition(
        &mut self,
        conditio: &Forma,
        conditional: bool,
        guards: &[usize],
    ) -> Vec<usize> {
        let first = self.occurrences.len();
        self.walk(conditio, conditional, guards);
        let mut inner = guards.to_vec();
        inner.extend(first..self.occurrences.len());
        inner
    }
}

type Executio<'a, H, A> = Box<dyn FnOnce(&mut H, &mut Vec<OperatioDescripta>) -> A + 'a>;

/// An inspectable plan producing `A` with handlers `H`. English alias: `Plan`.
///
/// See the [module documentation](self).
#[must_use = "a plan does nothing until it is run"]
pub struct Consilium<'a, H, A> {
    forma: Forma,
    exec: Executio<'a, H, A>,
}

impl<H, A> core::fmt::Debug for Consilium<'_, H, A> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Consilium")
            .field("forma", &self.forma)
            .finish_non_exhaustive()
    }
}

impl<'a, H: 'a, A: 'a> Consilium<'a, H, A> {
    /// A plan that performs nothing and yields `value`.
    pub fn pure(value: A) -> Self {
        Self {
            forma: Forma::Purum,
            exec: Box::new(move |_, _| value),
        }
    }

    /// A plan that performs one request.
    pub fn perform<R>(request: R) -> Self
    where
        R: Petitio<Responsum = A> + 'a,
        H: Responsor<R>,
    {
        let info = OperatioDescripta {
            genus: request.genus(),
            descriptio: request.descriptio(),
        };
        let traced = info.clone();
        Self {
            forma: Forma::Operatio(info),
            exec: Box::new(move |handlers, trace| {
                trace.push(traced);
                handlers.respond(request)
            }),
        }
    }

    /// Transform the result with a pure function. The shape is unchanged.
    pub fn map<B: 'a, F>(self, f: F) -> Consilium<'a, H, B>
    where
        F: FnOnce(A) -> B + 'a,
    {
        let exec = self.exec;
        Consilium {
            forma: self.forma,
            exec: Box::new(move |h, t| f(exec(h, t))),
        }
    }

    /// Run `self` then `other` (both always run) and pair their results.
    pub fn zip<B: 'a>(self, other: Consilium<'a, H, B>) -> Consilium<'a, H, (A, B)> {
        let (left, right) = (self.exec, other.exec);
        Consilium {
            forma: Forma::seriatim(self.forma, other.forma),
            exec: Box::new(move |h, t| {
                let a = left(h, t);
                (a, right(h, t))
            }),
        }
    }

    /// Run `self` then `other` (both always run) and combine their results.
    pub fn map2<B: 'a, C: 'a, F>(self, other: Consilium<'a, H, B>, f: F) -> Consilium<'a, H, C>
    where
        F: FnOnce(A, B) -> C + 'a,
    {
        self.zip(other).map(move |(a, b)| f(a, b))
    }

    /// Run `self` then `other` (both always run) and keep `other`'s result.
    pub fn then<B: 'a>(self, other: Consilium<'a, H, B>) -> Consilium<'a, H, B> {
        self.zip(other).map(|(_, b)| b)
    }

    /// Run every plan, left to right, and collect the results in order.
    pub fn all<I>(plans: I) -> Consilium<'a, H, Vec<A>>
    where
        I: IntoIterator<Item = Self>,
    {
        plans
            .into_iter()
            .fold(Consilium::pure(Vec::new()), |acc, plan| {
                acc.map2(plan, |mut values, value| {
                    values.push(value);
                    values
                })
            })
    }

    /// The static shape that analysis reads.
    #[must_use]
    pub const fn forma(&self) -> &Forma {
        &self.forma
    }

    /// List every possible operation without performing any.
    #[must_use]
    pub fn analyze(&self) -> Analysis {
        let mut analysis = Analysis::default();
        analysis.walk(&self.forma, false, &[]);
        analysis
    }

    /// Perform the plan with `handlers`, running only the selected branches.
    pub fn run(self, handlers: &mut H) -> A {
        (self.exec)(handlers, &mut Vec::new())
    }

    /// Like [`run`](Self::run), also returning the operations performed, in
    /// the order they ran.
    pub fn run_traced(self, handlers: &mut H) -> (A, Vec<OperatioDescripta>) {
        let mut trace = Vec::new();
        let value = (self.exec)(handlers, &mut trace);
        (value, trace)
    }
}

impl<'a, H: 'a, A: 'a, B: 'a> Consilium<'a, H, Aut<A, B>> {
    /// The selective operator. Run `self`; on `Sinister(a)` run `handler`
    /// and apply its function to `a`; on `Dexter(b)` yield `b` and **skip**
    /// `handler` entirely.
    pub fn select<F>(self, handler: Consilium<'a, H, F>) -> Consilium<'a, H, B>
    where
        F: FnOnce(A) -> B + 'a,
    {
        let (condition, otherwise) = (self.exec, handler.exec);
        Consilium {
            forma: Forma::Electio {
                conditio: Box::new(self.forma),
                tractatio: Box::new(handler.forma),
            },
            exec: Box::new(move |h, t| match condition(h, t) {
                Aut::Sinister(a) => otherwise(h, t)(a),
                Aut::Dexter(b) => b,
            }),
        }
    }

    /// Run `self`, then exactly one arm: `left` on `Sinister`, `right` on
    /// `Dexter`. Observably equal to the paper's definition through
    /// [`select`](Self::select), but analysed as one two-armed branch.
    pub fn branch<C: 'a, F, G>(
        self,
        left: Consilium<'a, H, F>,
        right: Consilium<'a, H, G>,
    ) -> Consilium<'a, H, C>
    where
        F: FnOnce(A) -> C + 'a,
        G: FnOnce(B) -> C + 'a,
    {
        let (condition, on_left, on_right) = (self.exec, left.exec, right.exec);
        Consilium {
            forma: Forma::Ramus {
                conditio: Box::new(self.forma),
                sinister: Box::new(left.forma),
                dexter: Box::new(right.forma),
            },
            exec: Box::new(move |h, t| match condition(h, t) {
                Aut::Sinister(a) => on_left(h, t)(a),
                Aut::Dexter(b) => on_right(h, t)(b),
            }),
        }
    }
}

impl<'a, H: 'a> Consilium<'a, H, bool> {
    /// Run `self`, then `then` if it yielded `true`, otherwise `otherwise`.
    pub fn if_then_else<A: 'a>(
        self,
        then: Consilium<'a, H, A>,
        otherwise: Consilium<'a, H, A>,
    ) -> Consilium<'a, H, A> {
        self.map(|c| {
            if c {
                Aut::Sinister(())
            } else {
                Aut::Dexter(())
            }
        })
        .branch(then.map(|a| move |()| a), otherwise.map(|a| move |()| a))
    }

    /// Run `action` only if `self` yielded `true`.
    pub fn when(self, action: Consilium<'a, H, ()>) -> Consilium<'a, H, ()> {
        self.map(|c| {
            if c {
                Aut::Sinister(())
            } else {
                Aut::Dexter(())
            }
        })
        .select(action.map(|()| |()| ()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;
    use alloc::vec;

    // A small vocabulary: a keyed read and a numbered effect.
    struct Get(&'static str);
    struct Emit(u32);

    impl Petitio for Get {
        type Responsum = i64;
        fn genus(&self) -> &'static str {
            "get"
        }
        fn descriptio(&self) -> String {
            self.0.to_string()
        }
    }
    impl Petitio for Emit {
        type Responsum = u32;
        fn genus(&self) -> &'static str {
            "emit"
        }
        fn descriptio(&self) -> String {
            self.0.to_string()
        }
    }

    /// Records every request it answers.
    #[derive(Default)]
    struct World {
        values: alloc::collections::BTreeMap<&'static str, i64>,
        performed: Vec<String>,
    }
    impl Responsor<Get> for World {
        fn respond(&mut self, request: Get) -> i64 {
            self.performed.push(alloc::format!("get {}", request.0));
            self.values.get(request.0).copied().unwrap_or(0)
        }
    }
    impl Responsor<Emit> for World {
        fn respond(&mut self, request: Emit) -> u32 {
            self.performed.push(alloc::format!("emit {}", request.0));
            request.0
        }
    }

    type P<A> = Consilium<'static, World, A>;

    fn get(key: &'static str) -> P<i64> {
        Consilium::perform(Get(key))
    }
    fn emit(n: u32) -> P<u32> {
        Consilium::perform(Emit(n))
    }

    fn world(pairs: &[(&'static str, i64)]) -> World {
        World {
            values: pairs.iter().copied().collect(),
            performed: Vec::new(),
        }
    }

    fn op(genus: &'static str, d: &str) -> OperatioDescripta {
        OperatioDescripta {
            genus,
            descriptio: d.to_string(),
        }
    }

    /// Observation used by the law tests: result and trace together.
    fn observe<A>(plan: P<A>, w: &[(&'static str, i64)]) -> (A, Vec<OperatioDescripta>) {
        plan.run_traced(&mut world(w))
    }

    fn sign(key: &'static str) -> P<Aut<i64, i64>> {
        get(key).map(|v| {
            if v < 0 {
                Aut::Sinister(v)
            } else {
                Aut::Dexter(v)
            }
        })
    }

    // --------------------------------------------------------------
    // Analysis never performs; execution skips unselected branches.
    // --------------------------------------------------------------

    #[test]
    fn analysis_performs_nothing_and_reports_conditionals_as_possible() {
        let plan = get("kind")
            .map(|k| k == 1)
            .if_then_else(get("vat").then(emit(1)), emit(2))
            .then(emit(3).map(|_| ()));
        let analysis = plan.analyze();
        let summary: Vec<(&str, Necessitas, Vec<usize>)> = analysis
            .occurrences
            .iter()
            .map(|o| (o.operation.genus, o.necessity, o.depends_on.clone()))
            .collect();
        assert_eq!(
            summary,
            [
                ("get", Necessitas::Certa, vec![]),
                ("get", Necessitas::Contingens, vec![0]),
                ("emit", Necessitas::Contingens, vec![0]),
                ("emit", Necessitas::Contingens, vec![0]),
                ("emit", Necessitas::Certa, vec![]),
            ]
        );
        assert_eq!(analysis.certain().count(), 2);
        assert_eq!(analysis.conditional().count(), 3);
        assert_eq!(
            analysis.genera().into_iter().collect::<Vec<_>>(),
            ["emit", "get"]
        );

        // Analysing had no handler to call; executing now performs only the
        // selected arm.
        let mut w = world(&[("kind", 2)]);
        let ((), trace) = plan.run_traced(&mut w);
        assert_eq!(w.performed, ["get kind", "emit 2", "emit 3"]);
        assert_eq!(trace, [op("get", "kind"), op("emit", "2"), op("emit", "3")]);
    }

    #[test]
    fn every_executed_operation_was_declared_and_every_certain_one_ran() {
        for kind in [0, 1] {
            let build = || {
                get("kind")
                    .map(|k| k == 1)
                    .if_then_else(get("a").map2(get("b"), |a, b| a + b), get("c"))
            };
            let analysis = build().analyze();
            let (_, trace) = build().run_traced(&mut world(&[("kind", kind)]));
            let possible: Vec<_> = analysis.occurrences.iter().map(|o| &o.operation).collect();
            assert!(trace.iter().all(|t| possible.contains(&t)));
            assert!(analysis.certain().all(|c| trace.contains(c)));
        }
    }

    #[test]
    fn select_skips_the_handler_on_dexter() {
        let plan = sign("x").select(emit(9).map(|n| move |v: i64| v - i64::from(n)));
        let (value, trace) = observe(plan, &[("x", 5)]);
        assert_eq!(value, 5);
        assert_eq!(trace, [op("get", "x")]);

        let plan = sign("x").select(emit(9).map(|n| move |v: i64| v - i64::from(n)));
        let (value, trace) = observe(plan, &[("x", -5)]);
        assert_eq!(value, -14);
        assert_eq!(trace, [op("get", "x"), op("emit", "9")]);
    }

    #[test]
    fn when_and_all() {
        let plan = Consilium::all(vec![get("a"), get("b")])
            .map(|vs| vs.iter().sum::<i64>() > 3)
            .when(emit(1).map(|_| ()));
        assert_eq!(plan.analyze().occurrences.len(), 3);
        let ((), trace) = observe(plan, &[("a", 2), ("b", 2)]);
        assert_eq!(trace.len(), 3);
    }

    // --------------------------------------------------------------
    // Selective laws (Mokhov et al. 2019), compared on result + trace.
    // --------------------------------------------------------------

    const WORLDS: [&[(&str, i64)]; 4] = [
        &[],
        &[("x", -1), ("y", 4)],
        &[("x", 7), ("y", -2)],
        &[("x", -3), ("y", -8), ("z", 1)],
    ];

    #[test]
    fn law_identity() {
        // x <*? pure id  =  either id id <$> x
        for w in WORLDS {
            let lhs = sign("x").select(Consilium::pure(|v: i64| v));
            let rhs = sign("x").map(|e| match e {
                Aut::Sinister(v) | Aut::Dexter(v) => v,
            });
            assert_eq!(observe(lhs, w), observe(rhs, w));
        }
    }

    #[test]
    fn law_distributivity() {
        // pure x <*? (y *> z)  =  (pure x <*? y) *> (pure x <*? z)
        for w in WORLDS {
            for x in [Aut::Sinister(2_i64), Aut::Dexter(3_i64)] {
                let y = || emit(1).map(|n| move |v: i64| v + i64::from(n));
                let z = || get("y").map(|k| move |v: i64| v * k);
                let lhs = Consilium::pure(x).select(y().then(z()));
                let rhs = Consilium::pure(x)
                    .select(y())
                    .then(Consilium::pure(x).select(z()));
                assert_eq!(observe(lhs, w), observe(rhs, w));
            }
        }
    }

    #[test]
    fn law_associativity() {
        // x <*? (y <*? z)  =  (f <$> x) <*? (g <$> y) <*? (h <$> z)
        //   where f = fmap Right
        //         g y = \a -> bimap (,a) ($a) y
        //         h z = uncurry z
        type Inner = Aut<i64, Box<dyn FnOnce(i64) -> i64>>;
        for w in WORLDS {
            // x : Either a c, y : Either b (a -> c), z : b -> a -> c
            let x = || sign("x");
            let y = || {
                get("y").map(|k| -> Inner {
                    if k < 0 {
                        Aut::Sinister(k)
                    } else {
                        Aut::Dexter(Box::new(move |a: i64| a + k))
                    }
                })
            };
            let z = || {
                get("z").map(|m| {
                    move |b: i64| -> Box<dyn FnOnce(i64) -> i64> {
                        Box::new(move |a: i64| a * 100 + b * 10 + m)
                    }
                })
            };

            let lhs = x().select(y().select(z()));

            let fx = x().map(|e| match e {
                Aut::Sinister(a) => Aut::Sinister(a),
                Aut::Dexter(c) => Aut::Dexter(Aut::Dexter(c)),
            });
            let gy = y().map(|e: Inner| {
                move |a: i64| match e {
                    Aut::Sinister(b) => Aut::Sinister((b, a)),
                    Aut::Dexter(f) => Aut::Dexter(f(a)),
                }
            });
            let hz = z().map(|f| move |(b, a): (i64, i64)| f(b)(a));
            let rhs = fx.select(gy.map(|g| move |a| g(a))).select(hz);

            assert_eq!(observe(lhs, w), observe(rhs, w));
        }
    }

    #[test]
    fn branch_agrees_with_its_select_definition() {
        // branch x l r = (fmap (fmap Left) x <*? fmap (fmap Right) l) <*? r
        for w in WORLDS {
            let l = || emit(1).map(|n| move |a: i64| a - i64::from(n));
            let r = || get("y").map(|k| move |b: i64| b + k);
            let direct = sign("x").branch(l(), r());
            let via_select = sign("x")
                .map(|e| match e {
                    Aut::Sinister(a) => Aut::Sinister(a),
                    Aut::Dexter(b) => Aut::Dexter(Aut::Sinister(b)),
                })
                .select(l().map(|f| move |a| Aut::Dexter(f(a))))
                .select(r());
            assert_eq!(observe(direct, w), observe(via_select, w));
        }
    }

    #[test]
    fn applicative_identity_and_composition() {
        for w in WORLDS {
            assert_eq!(observe(get("x").map(|v| v), w), observe(get("x"), w));
            let f = |v: i64| v * 2;
            let g = |v: i64| v + 1;
            assert_eq!(
                observe(get("x").map(f).map(g), w),
                observe(get("x").map(move |v| g(f(v))), w)
            );
            // Independent parts run left to right exactly once each.
            let (_, trace) = observe(get("x").zip(get("y")).zip(emit(4)), w);
            assert_eq!(trace, [op("get", "x"), op("get", "y"), op("emit", "4")]);
        }
    }

    #[test]
    fn shape_flattens_independent_parts_and_omits_pure_ones() {
        let plan = Consilium::pure(1).zip(get("a")).zip(get("b").zip(get("c")));
        match plan.forma() {
            Forma::Seriatim(parts) => assert_eq!(parts.len(), 3),
            other => panic!("unexpected shape {other:?}"),
        }
    }
}
