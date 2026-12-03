//! `AspectusTotalis` (English: `TotalLens`): one contract for a total lens and
//! every composition of total lenses.
//!
//! [`Aspectus`] and [`ComposedAspectus`] carry the same `get`/`set`/`modify`
//! and fallible-modifier surface as inherent methods, but the composed type is
//! a dead end: it cannot be composed again. This trait is the shared contract,
//! so the fallible modifiers and further composition survive at **any** depth:
//!
//! ```rust
//! use ordofp_core::optics::{AspectusTotalis, aspectus};
//!
//! #[derive(Clone, Debug, PartialEq)]
//! struct Window { start: i64, end: i64 }
//! #[derive(Clone, Debug, PartialEq)]
//! struct Batch { window: Window }
//! #[derive(Clone, Debug, PartialEq)]
//! struct Import { batch: Batch, name: String }
//!
//! let batch = aspectus(|i: &Import| i.batch.clone(), |i: &Import, batch| Import { batch, ..i.clone() });
//! let window = aspectus(|b: &Batch| b.window.clone(), |_: &Batch, window| Batch { window });
//! let start = aspectus(|w: &Window| w.start, |w: &Window, start| Window { start, ..w.clone() });
//!
//! // Three levels deep, built by value; `&lens` also composes without cloning.
//! let import_start = batch.then(window).then(start);
//!
//! let src = Import { batch: Batch { window: Window { start: 1, end: 9 } }, name: "q4".into() };
//! assert_eq!(import_start.get(&src), 1);
//!
//! // A failed update runs no setter and leaves the source untouched.
//! let rejected = import_start.modify_result(&src, |s| if s > 5 { Ok(s) } else { Err("too early") });
//! assert_eq!(rejected, Err("too early"));
//! assert_eq!(import_start.modify(&src, |s| s + 4).batch.window.start, 5);
//! ```
//!
//! # Scope
//!
//! The trait describes **total** lenses: exactly one focus that always exists.
//! Prisms, affine traversals and traversals have different cardinalities and
//! different laws, so they are deliberately not implementors. A lens setter
//! stays a generic setter: it cannot enforce a cross-field domain invariant.
//! Edit a plain DTO and publish domain values through
//! `Probatum::try_construct` (see `docs/design/checked-reconstruction-alpha3.md`).
//!
//! # Laws
//!
//! Every implementor is expected to satisfy `GetSet`, `SetGet` and `SetSet`
//! (see the module docs of [`crate::optics`]). Composition preserves them when
//! both operands satisfy them; the tests below check the laws, and that failed
//! fallible updates preserve the source, at depths one through four.
//!
//! # Cost
//!
//! A composed `get` or `set` reads the intermediate focus by value, exactly as
//! [`ComposedAspectus`] does. For read-heavy nested access prefer
//! [`crate::optics::AspectusRef`], which borrows instead.

use core::marker::PhantomData;

use super::lens::{Aspectus, ComposedAspectus};

/// A total lens: exactly one focus `A` inside every `S`.
///
/// Implemented by [`Aspectus`], [`ComposedAspectus`], [`AspectusCompositus`]
/// (any depth), and by shared references to any implementor, so a lens can be
/// composed by reference without cloning its closures.
///
/// Only [`get`](Self::get) and [`set`](Self::set) are required; the modifiers
/// have law-abiding defaults that run the setter only after the callback has
/// produced a replacement.
pub trait AspectusTotalis<S, A> {
    /// Read the focus.
    fn get(&self, source: &S) -> A;

    /// Replace the focus, returning a new structure; `source` is not changed.
    fn set(&self, source: &S, value: A) -> S;

    /// Replace the focus with `f(focus)`.
    #[inline]
    fn modify<F>(&self, source: &S, f: F) -> S
    where
        F: FnOnce(A) -> A,
    {
        self.set(source, f(self.get(source)))
    }

    /// Replace the focus when `f` returns `Some`; on `None` no setter runs.
    #[inline]
    fn modify_option<F>(&self, source: &S, f: F) -> Option<S>
    where
        F: FnOnce(A) -> Option<A>,
    {
        f(self.get(source)).map(|value| self.set(source, value))
    }

    /// Replace the focus when `f` succeeds; on failure no setter runs.
    ///
    /// # Errors
    /// Returns the callback's error unchanged.
    #[inline]
    fn modify_result<E, F>(&self, source: &S, f: F) -> Result<S, E>
    where
        F: FnOnce(A) -> Result<A, E>,
    {
        f(self.get(source)).map(|value| self.set(source, value))
    }

    /// Validate a replacement of the focus; invalid results keep their errors,
    /// in order, and run no setter.
    #[cfg(feature = "Probatum")]
    #[inline]
    fn modify_validated<E, F>(&self, source: &S, f: F) -> crate::validated::Probatum<E, S>
    where
        F: FnOnce(A) -> crate::validated::Probatum<E, A>,
    {
        f(self.get(source)).map(|value| self.set(source, value))
    }

    /// Compose with a lens into the focus. The result is again an
    /// `AspectusTotalis`, so composition and the fallible modifiers remain
    /// available at every depth.
    ///
    /// Pass `&inner` to keep using `inner` afterwards without cloning it.
    #[inline]
    fn then<B, I>(self, inner: I) -> AspectusCompositus<Self, I, A>
    where
        Self: Sized,
        I: AspectusTotalis<A, B>,
    {
        AspectusCompositus {
            outer: self,
            inner,
            _focus: PhantomData,
        }
    }
}

/// The composition of two total lenses, focusing through an intermediate `A`.
///
/// Built by [`AspectusTotalis::then`]. Implements [`AspectusTotalis`] itself,
/// so it composes again. Updates run through the outer lens's own modifier, so
/// each level reads its focus once however the chain is nested, and a failing
/// callback runs no setter at any level.
pub struct AspectusCompositus<O, I, A> {
    outer: O,
    inner: I,
    // `fn() -> A`: the intermediate is a type-level marker only, so it does
    // not affect auto traits or variance of the stored lenses.
    _focus: PhantomData<fn() -> A>,
}

impl<O: Clone, I: Clone, A> Clone for AspectusCompositus<O, I, A> {
    fn clone(&self) -> Self {
        Self {
            outer: self.outer.clone(),
            inner: self.inner.clone(),
            _focus: PhantomData,
        }
    }
}

impl<O, I, A> AspectusCompositus<O, I, A> {
    /// The outer lens (`S -> A`).
    #[inline]
    pub const fn outer(&self) -> &O {
        &self.outer
    }

    /// The inner lens (`A -> B`).
    #[inline]
    pub const fn inner(&self) -> &I {
        &self.inner
    }

    /// Split back into the outer and inner lens.
    #[inline]
    pub fn into_parts(self) -> (O, I) {
        (self.outer, self.inner)
    }
}

impl<S, A, B, O, I> AspectusTotalis<S, B> for AspectusCompositus<O, I, A>
where
    O: AspectusTotalis<S, A>,
    I: AspectusTotalis<A, B>,
{
    #[inline]
    fn get(&self, source: &S) -> B {
        self.inner.get(&self.outer.get(source))
    }

    // Every update is routed through the outer lens's own modifier rather than
    // `outer.get` followed by `outer.set`: a nested composite would otherwise
    // re-read its whole path inside `set`, so left-nested chains paid one
    // extra read per level. Each level now reads its focus exactly once.
    #[inline]
    fn set(&self, source: &S, value: B) -> S {
        self.outer.modify(source, |a| self.inner.set(&a, value))
    }

    #[inline]
    fn modify<F>(&self, source: &S, f: F) -> S
    where
        F: FnOnce(B) -> B,
    {
        self.outer.modify(source, |a| self.inner.modify(&a, f))
    }

    #[inline]
    fn modify_option<F>(&self, source: &S, f: F) -> Option<S>
    where
        F: FnOnce(B) -> Option<B>,
    {
        self.outer
            .modify_option(source, |a| self.inner.modify_option(&a, f))
    }

    #[inline]
    fn modify_result<E, F>(&self, source: &S, f: F) -> Result<S, E>
    where
        F: FnOnce(B) -> Result<B, E>,
    {
        self.outer
            .modify_result(source, |a| self.inner.modify_result(&a, f))
    }

    #[cfg(feature = "Probatum")]
    #[inline]
    fn modify_validated<E, F>(&self, source: &S, f: F) -> crate::validated::Probatum<E, S>
    where
        F: FnOnce(B) -> crate::validated::Probatum<E, B>,
    {
        self.outer
            .modify_validated(source, |a| self.inner.modify_validated(&a, f))
    }
}

impl<S, A, L> AspectusTotalis<S, A> for &L
where
    L: AspectusTotalis<S, A> + ?Sized,
{
    #[inline]
    fn get(&self, source: &S) -> A {
        (**self).get(source)
    }

    #[inline]
    fn set(&self, source: &S, value: A) -> S {
        (**self).set(source, value)
    }

    #[inline]
    fn modify<F>(&self, source: &S, f: F) -> S
    where
        F: FnOnce(A) -> A,
    {
        (**self).modify(source, f)
    }

    #[inline]
    fn modify_option<F>(&self, source: &S, f: F) -> Option<S>
    where
        F: FnOnce(A) -> Option<A>,
    {
        (**self).modify_option(source, f)
    }

    #[inline]
    fn modify_result<E, F>(&self, source: &S, f: F) -> Result<S, E>
    where
        F: FnOnce(A) -> Result<A, E>,
    {
        (**self).modify_result(source, f)
    }

    #[cfg(feature = "Probatum")]
    #[inline]
    fn modify_validated<E, F>(&self, source: &S, f: F) -> crate::validated::Probatum<E, S>
    where
        F: FnOnce(A) -> crate::validated::Probatum<E, A>,
    {
        (**self).modify_validated(source, f)
    }
}

impl<S, A, GetFn, SetFn> AspectusTotalis<S, A> for Aspectus<S, A, GetFn, SetFn>
where
    GetFn: Fn(&S) -> A,
    SetFn: Fn(&S, A) -> S,
{
    #[inline]
    fn get(&self, source: &S) -> A {
        Self::get(self, source)
    }

    #[inline]
    fn set(&self, source: &S, value: A) -> S {
        Self::set(self, source, value)
    }
}

impl<S, A, B, GetFn1, SetFn1, GetFn2, SetFn2> AspectusTotalis<S, B>
    for ComposedAspectus<S, A, B, GetFn1, SetFn1, GetFn2, SetFn2>
where
    GetFn1: Fn(&S) -> A,
    SetFn1: Fn(&S, A) -> S,
    GetFn2: Fn(&A) -> B,
    SetFn2: Fn(&A, B) -> A,
{
    #[inline]
    fn get(&self, source: &S) -> B {
        Self::get(self, source)
    }

    #[inline]
    fn set(&self, source: &S, value: B) -> S {
        Self::set(self, source, value)
    }

    #[inline]
    fn modify<F>(&self, source: &S, f: F) -> S
    where
        F: FnOnce(B) -> B,
    {
        Self::modify(self, source, f)
    }

    #[inline]
    fn modify_option<F>(&self, source: &S, f: F) -> Option<S>
    where
        F: FnOnce(B) -> Option<B>,
    {
        Self::modify_option(self, source, f)
    }

    #[inline]
    fn modify_result<E, F>(&self, source: &S, f: F) -> Result<S, E>
    where
        F: FnOnce(B) -> Result<B, E>,
    {
        Self::modify_result(self, source, f)
    }

    #[cfg(feature = "Probatum")]
    #[inline]
    fn modify_validated<E, F>(&self, source: &S, f: F) -> crate::validated::Probatum<E, S>
    where
        F: FnOnce(B) -> crate::validated::Probatum<E, B>,
    {
        Self::modify_validated(self, source, f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::optics::aspectus;
    use core::cell::Cell;

    extern crate alloc;
    use alloc::string::{String, ToString};

    #[derive(Clone, Debug, PartialEq)]
    struct D {
        leaf: i64,
        tag: String,
    }
    #[derive(Clone, Debug, PartialEq)]
    struct C {
        d: D,
        c_side: u8,
    }
    #[derive(Clone, Debug, PartialEq)]
    struct B {
        c: C,
        b_side: bool,
    }
    #[derive(Clone, Debug, PartialEq)]
    struct A {
        b: B,
        a_side: String,
    }

    fn sample(leaf: i64) -> A {
        A {
            b: B {
                c: C {
                    d: D {
                        leaf,
                        tag: "t".to_string(),
                    },
                    c_side: 7,
                },
                b_side: true,
            },
            a_side: "root".to_string(),
        }
    }

    macro_rules! lenses {
        () => {{
            let ab = aspectus(|a: &A| a.b.clone(), |a: &A, b| A { b, ..a.clone() });
            let bc = aspectus(|b: &B| b.c.clone(), |b: &B, c| B { c, ..b.clone() });
            let cd = aspectus(|c: &C| c.d.clone(), |c: &C, d| C { d, ..c.clone() });
            let leaf = aspectus(|d: &D| d.leaf, |d: &D, leaf| D { leaf, ..d.clone() });
            (ab, bc, cd, leaf)
        }};
    }

    /// `GetSet`, `SetGet` and `SetSet` for one lens over a set of samples.
    fn check_laws<S, X, L>(lens: &L, sources: &[S], values: &[X])
    where
        S: Clone + PartialEq + core::fmt::Debug,
        X: Clone + PartialEq + core::fmt::Debug,
        L: AspectusTotalis<S, X>,
    {
        for s in sources {
            assert_eq!(&lens.set(s, lens.get(s)), s, "GetSet");
            for x in values {
                assert_eq!(&lens.get(&lens.set(s, x.clone())), x, "SetGet");
                for y in values {
                    assert_eq!(
                        lens.set(&lens.set(s, x.clone()), y.clone()),
                        lens.set(s, y.clone()),
                        "SetSet"
                    );
                }
            }
        }
    }

    #[test]
    fn laws_hold_at_depths_one_to_four() {
        let (ab, bc, cd, leaf) = lenses!();
        let sources = [sample(-3), sample(0), sample(41)];
        let leaves = [i64::MIN, -1, 0, 9, i64::MAX];

        let depth1 = &leaf;
        let depth2 = (&cd).then(&leaf);
        let depth3 = (&bc).then(&cd).then(&leaf);
        let depth4 = (&ab).then(&bc).then(&cd).then(&leaf);

        let ds: alloc::vec::Vec<D> = sources.iter().map(|a| a.b.c.d.clone()).collect();
        let cs: alloc::vec::Vec<C> = sources.iter().map(|a| a.b.c.clone()).collect();
        let bs: alloc::vec::Vec<B> = sources.iter().map(|a| a.b.clone()).collect();
        check_laws(&depth1, &ds, &leaves);
        check_laws(&depth2, &cs, &leaves);
        check_laws(&depth3, &bs, &leaves);
        check_laws(&depth4, &sources, &leaves);

        // Associativity of composition: both groupings observe the same lens.
        let left = (&ab).then(&bc).then((&cd).then(&leaf));
        for s in &sources {
            for v in leaves {
                assert_eq!(left.set(s, v), depth4.set(s, v));
                assert_eq!(left.get(s), depth4.get(s));
            }
        }
    }

    #[test]
    fn composed_aspectus_composes_further_and_keeps_its_laws() {
        let (ab, bc, cd, leaf) = lenses!();
        // The pre-existing two-level type is now an entry point, not a dead end.
        let a_to_c = ab.compose(&bc);
        let deep = a_to_c.then(cd).then(leaf);
        let sources = [sample(1), sample(2)];
        check_laws(&deep, &sources, &[5, 6]);
        assert_eq!(deep.get(&sample(12)), 12);
    }

    #[test]
    fn fallible_updates_preserve_the_source_at_depth_four() {
        let (ab, bc, cd, leaf) = lenses!();
        let deep = ab.then(bc).then(cd).then(leaf);
        let src = sample(10);
        let before = src.clone();

        assert_eq!(deep.modify_option(&src, |_| None), None);
        assert_eq!(deep.modify_result(&src, |_| Err::<i64, _>("no")), Err("no"));
        assert_eq!(src, before);

        let updated = deep.modify_option(&src, |x| x.checked_mul(3)).unwrap();
        assert_eq!(updated.b.c.d.leaf, 30);
        // Unrelated structure at every level is preserved.
        assert_eq!(updated.a_side, "root");
        assert!(updated.b.b_side);
        assert_eq!(updated.b.c.c_side, 7);
        assert_eq!(updated.b.c.d.tag, "t");
        assert_eq!(deep.modify(&src, |x| x - 1).b.c.d.leaf, 9);
    }

    #[test]
    fn failed_callback_runs_no_setter_at_any_level() {
        let sets = Cell::new(0_u32);
        let ab = aspectus(
            |a: &A| a.b.clone(),
            |a: &A, b| {
                sets.set(sets.get() + 1);
                A { b, ..a.clone() }
            },
        );
        let bc = aspectus(
            |b: &B| b.c.clone(),
            |b: &B, c| {
                sets.set(sets.get() + 1);
                B { c, ..b.clone() }
            },
        );
        let cd = aspectus(
            |c: &C| c.d.leaf,
            |c: &C, leaf| {
                sets.set(sets.get() + 1);
                C {
                    d: D {
                        leaf,
                        ..c.d.clone()
                    },
                    ..c.clone()
                }
            },
        );
        let deep = (&ab).then(&bc).then(&cd);
        let src = sample(4);

        assert!(deep.modify_result(&src, |_| Err::<i64, ()>(())).is_err());
        assert!(deep.modify_option(&src, |_| None).is_none());
        assert_eq!(sets.get(), 0, "a failed update must not run any setter");

        let _ = deep.modify_result(&src, |x| Ok::<_, ()>(x + 1)).unwrap();
        assert_eq!(sets.get(), 3, "a successful update runs each setter once");
    }

    #[test]
    fn each_level_is_read_once_per_update_however_the_chain_is_nested() {
        type Case<'a> = (&'a str, &'a dyn Fn(&A) -> A);

        let outer_gets = Cell::new(0_u32);
        let ab = aspectus(
            |a: &A| {
                outer_gets.set(outer_gets.get() + 1);
                a.b.clone()
            },
            |a: &A, b| A { b, ..a.clone() },
        );
        let (_, bc, cd, leaf) = lenses!();
        let left = (&ab).then(&bc).then(&cd).then(&leaf);
        let right = (&ab).then((&bc).then((&cd).then(&leaf)));
        let cases: [Case<'_>; 6] = [
            ("left set", &|s| left.set(s, 2)),
            ("left modify", &|s| left.modify(s, |x| x + 1)),
            ("left modify_option", &|s| {
                left.modify_option(s, Some).unwrap()
            }),
            ("left modify_result", &|s| {
                left.modify_result(s, Ok::<_, ()>).unwrap()
            }),
            ("right set", &|s| right.set(s, 2)),
            ("right modify_result", &|s| {
                right.modify_result(s, Ok::<_, ()>).unwrap()
            }),
        ];
        for (name, run) in cases {
            outer_gets.set(0);
            let _ = run(&sample(1));
            assert_eq!(outer_gets.get(), 1, "{name}");
        }
    }

    #[cfg(feature = "Probatum")]
    #[test]
    fn validated_update_through_three_levels_keeps_errors_and_source() {
        use crate::validated::Probatum;

        let (_, bc, cd, leaf) = lenses!();
        let deep = bc.then(cd).then(leaf);
        let src = sample(3).b;

        let ok: Probatum<&str, B> = deep.modify_validated(&src, |x| Probatum::Valid(x * 2));
        assert_eq!(ok.into_result().ok().map(|b| b.c.d.leaf), Some(6));

        let bad: Probatum<&str, B> = deep.modify_validated(&src, |_| {
            Probatum::invalid_many(["first", "second"]).unwrap()
        });
        let errors: alloc::vec::Vec<&str> = bad.into_result().unwrap_err().into_iter().collect();
        assert_eq!(errors, ["first", "second"]);
        assert_eq!(src, sample(3).b);
    }
}
