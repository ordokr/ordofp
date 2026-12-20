//! # Optics Laws
//!
//! Property-based laws for [`Aspectus`] (lens) and [`Divisio`] (prism).
//!
//! A lens for the wrong field can satisfy every lens law. Pair these checks
//! with independent expectations for the focus and the entire updated value.
//! See [AnTT Eats Lean, chapter 8](https://firstpair.org/read/antt-eats-lean/).
//!
//! ## Lens laws
//!
//! - **`GetPut`**: `set(s, get(s)) == s` — writing back what you read changes nothing.
//! - **`PutGet`**: `get(set(s, a)) == a` — you read what you wrote.
//! - **`PutPut`**: `set(set(s, a1), a2) == set(s, a2)` — the last write wins.
//!
//! ## Prism laws
//!
//! - **`PreviewReview`**: `preview(review(a)) == Some(a)` — a built variant matches itself.
//! - **`ReviewPreview`**: if `preview(s) == Some(a)` then `review(a) == s` — a match
//!   loses no information beyond the variant tag.
//!
//! ## Usage
//!
//! ```
//! use ordofp_laws::optics_laws::{lens_get_put, lens_put_get, lens_put_put};
//! use quickcheck::quickcheck;
//!
//! fn first_field(x: i32, y: i32, a: i32, b: i32) -> bool {
//!     let lens = ordofp::optics::aspectus(
//!         |p: &(i32, i32)| p.0,
//!         |p: &(i32, i32), v: i32| (v, p.1),
//!     );
//!     let pair = (x, y);
//!     lens.get(&pair) == x && lens.set(&pair, a) == (a, y)
//!         && lens_get_put(&lens, &pair)
//!         && lens_put_get(&lens, &pair, &a)
//!         && lens_put_put(&lens, &pair, a, b)
//! }
//! quickcheck(first_field as fn(i32, i32, i32, i32) -> bool);
//! ```

use ordofp::optics::{Aspectus, Divisio};

/// **`GetPut` law**: writing back the value you just read is a no-op.
///
/// ```text
/// set(s, get(s)) == s
/// ```
pub fn lens_get_put<S, A, GetFn, SetFn>(lens: &Aspectus<S, A, GetFn, SetFn>, s: &S) -> bool
where
    S: PartialEq,
    GetFn: Fn(&S) -> A,
    SetFn: Fn(&S, A) -> S,
{
    lens.set(s, lens.get(s)) == *s
}

/// **`PutGet` law**: you read exactly what you wrote.
///
/// ```text
/// get(set(s, a)) == a
/// ```
pub fn lens_put_get<S, A, GetFn, SetFn>(lens: &Aspectus<S, A, GetFn, SetFn>, s: &S, a: &A) -> bool
where
    A: Clone + PartialEq,
    GetFn: Fn(&S) -> A,
    SetFn: Fn(&S, A) -> S,
{
    lens.get(&lens.set(s, a.clone())) == *a
}

/// **`PutPut` law**: the second write completely overwrites the first.
///
/// ```text
/// set(set(s, a1), a2) == set(s, a2)
/// ```
pub fn lens_put_put<S, A, GetFn, SetFn>(
    lens: &Aspectus<S, A, GetFn, SetFn>,
    s: &S,
    a1: A,
    a2: A,
) -> bool
where
    S: PartialEq,
    A: Clone,
    GetFn: Fn(&S) -> A,
    SetFn: Fn(&S, A) -> S,
{
    lens.set(&lens.set(s, a1), a2.clone()) == lens.set(s, a2)
}

/// **`PreviewReview` law**: a freshly built variant matches itself.
///
/// ```text
/// preview(review(a)) == Some(a)
/// ```
pub fn prism_preview_review<S, A, PreviewFn, ReviewFn>(
    prism: &Divisio<S, A, PreviewFn, ReviewFn>,
    a: A,
) -> bool
where
    A: Clone + PartialEq,
    PreviewFn: Fn(&S) -> Option<A>,
    ReviewFn: Fn(A) -> S,
{
    prism.preview(&prism.review(a.clone())) == Some(a)
}

/// **`ReviewPreview` law**: matching then rebuilding reproduces the source.
///
/// Holds vacuously when the prism does not match `s`.
///
/// ```text
/// preview(s) == Some(a)  ==>  review(a) == s
/// ```
pub fn prism_review_preview<S, A, PreviewFn, ReviewFn>(
    prism: &Divisio<S, A, PreviewFn, ReviewFn>,
    s: &S,
) -> bool
where
    S: PartialEq,
    PreviewFn: Fn(&S) -> Option<A>,
    ReviewFn: Fn(A) -> S,
{
    prism.preview(s).is_none_or(|a| prism.review(a) == *s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ordofp::optics::{aspectus, divisio};
    use quickcheck::quickcheck;

    #[derive(Clone, Debug, PartialEq)]
    struct Point {
        x: i32,
        y: i32,
    }

    fn x_lens() -> Aspectus<Point, i32, impl Fn(&Point) -> i32, impl Fn(&Point, i32) -> Point> {
        aspectus(|p: &Point| p.x, |p: &Point, x: i32| Point { x, y: p.y })
    }

    #[derive(Clone, Debug, PartialEq)]
    enum Shape {
        Circle(i64),
        Rectangle(i64, i64),
    }

    fn circle_prism() -> Divisio<Shape, i64, impl Fn(&Shape) -> Option<i64>, impl Fn(i64) -> Shape>
    {
        divisio(
            |s: &Shape| match s {
                Shape::Circle(r) => Some(*r),
                Shape::Rectangle(..) => None,
            },
            Shape::Circle,
        )
    }

    quickcheck! {
        fn point_x_lens_targets_x(x: i32, y: i32, a: i32) -> bool {
            let point = Point { x, y };
            let lens = x_lens();
            lens.get(&point) == x && lens.set(&point, a) == (Point { x: a, y })
        }

        fn point_x_lens_get_put(x: i32, y: i32) -> bool {
            lens_get_put(&x_lens(), &Point { x, y })
        }

        fn point_x_lens_put_get(x: i32, y: i32, a: i32) -> bool {
            lens_put_get(&x_lens(), &Point { x, y }, &a)
        }

        fn point_x_lens_put_put(x: i32, y: i32, a1: i32, a2: i32) -> bool {
            lens_put_put(&x_lens(), &Point { x, y }, a1, a2)
        }

        fn circle_prism_targets_circle(r: i64, width: i64, height: i64) -> bool {
            let prism = circle_prism();
            prism.review(r) == Shape::Circle(r)
                && prism.preview(&Shape::Circle(r)) == Some(r)
                && prism.preview(&Shape::Rectangle(width, height)).is_none()
        }

        fn circle_prism_preview_review(r: i64) -> bool {
            prism_preview_review(&circle_prism(), r)
        }

        fn circle_prism_review_preview(circle: bool, a: i64, b: i64) -> bool {
            let shape = if circle { Shape::Circle(a) } else { Shape::Rectangle(a, b) };
            prism_review_preview(&circle_prism(), &shape)
        }
    }

    #[test]
    fn lawful_y_lens_fails_the_x_contract() {
        let lens = aspectus(|p: &Point| p.y, |p: &Point, y: i32| Point { x: p.x, y });
        let point = Point { x: 1, y: 2 };
        assert!(lens_get_put(&lens, &point));
        assert!(lens_put_get(&lens, &point, &3));
        assert!(lens_put_put(&lens, &point, 3, 4));
        assert_ne!(lens.get(&point), point.x);
        assert_ne!(lens.set(&point, 3), Point { x: 3, y: 2 });
    }

    /// An unlawful lens (setter ignores the value) must be caught by `PutGet` —
    /// the laws are only worth shipping if they can actually fail.
    #[test]
    fn unlawful_lens_fails_put_get() {
        let broken = aspectus(|p: &Point| p.x, |p: &Point, _x: i32| p.clone());
        assert!(!lens_put_get(&broken, &Point { x: 1, y: 2 }, &42));
    }
}
