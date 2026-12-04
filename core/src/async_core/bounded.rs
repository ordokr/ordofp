//! Bounded concurrent traversal inside one task.
//!
//! > *"Festina lente."* — Make haste slowly. (Augustus, per Suetonius)
//!
//! [`TraversableAsync`](super::TraversableAsync) awaits one element at a time.
//! The operations here keep **at most `limit` futures in flight** and poll them
//! concurrently from the task that awaits the traversal. Nothing is spawned,
//! no runtime is required, and the futures need not be `Send` or `'static`:
//! they may borrow locals, and the traversal is `Send` exactly when its inputs,
//! callback and futures are.
//!
//! | Operation | Failure behavior | Ordering and cancellation |
//! | --- | --- | --- |
//! | [`traverse_bounded`] | none (infallible outputs) | Outputs in input order |
//! | [`validate_bounded`] | Evaluates every input and accumulates every error | Values and errors in input order |
//! | [`try_traverse_bounded`] | Stops admitting work at the first *observed* failure | Which failure is observed first may depend on scheduling; it carries its input index; remaining in-flight futures are dropped |
//! | [`completion_order_bounded`] | none; the caller decides | Yields `(input index, output)` as each future completes |
//!
//! # Contracts
//!
//! - The limit is a [`NonZeroUsize`]; a zero limit cannot be expressed.
//! - Inputs are admitted lazily, in input order, as earlier futures finish:
//!   the callback runs for input `i` only once fewer than `limit` futures are
//!   live, so an iterator can be unbounded when the consumer stops early.
//! - Fail-fast is **not** "lowest failing index": reporting the lowest index
//!   deterministically would mean waiting for every earlier unresolved input,
//!   which is a different policy. Use [`validate_bounded`] when you need every
//!   error in a deterministic order.
//! - Dropping a future stops polling it; it does not undo an external action
//!   the future already issued.
//!
//! # Cost
//!
//! Each admitted future is boxed and pinned once. Every wake-up polls each
//! live future (at most `limit`), so a wake costs `O(limit)` polls; this is the
//! simple strategy `join_all` uses for small sets and suits the modest limits
//! that bounded remote checks use. No `unsafe` is involved.
//!
//! # Example
//!
//! ```rust
//! # use core::future::Future;
//! # use core::task::{Context, Poll, Waker};
//! # fn block_on<F: Future>(fut: F) -> F::Output {
//! #     let mut fut = Box::pin(fut);
//! #     let mut cx = Context::from_waker(Waker::noop());
//! #     loop {
//! #         if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
//! #             return out;
//! #         }
//! #     }
//! # }
//! use core::num::NonZeroUsize;
//! use ordofp_core::async_core::bounded::{try_traverse_bounded, traverse_bounded};
//!
//! let limit = NonZeroUsize::new(4).unwrap();
//! let lengths = block_on(traverse_bounded(["a", "bb", "ccc"], limit, |s| async move { s.len() }));
//! assert_eq!(lengths, [1, 2, 3]);
//!
//! let parsed = block_on(try_traverse_bounded(["1", "x", "3"], limit, |s| async move {
//!     s.parse::<i32>()
//! }));
//! assert_eq!(parsed.unwrap_err().index, 1);
//! ```

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::future::{Future, poll_fn};
use core::iter::Enumerate;
use core::num::NonZeroUsize;
use core::pin::Pin;
use core::task::{Context, Poll};

use futures_core::Stream;

/// An error together with the input index that produced it.
///
/// Returned by [`try_traverse_bounded`]. English alias: `IndexedError`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ErrorCumIndice<E> {
    /// Position of the failing input in the traversed sequence.
    pub index: usize,
    /// The callback's error, unchanged.
    pub error: E,
}

impl<E: core::fmt::Display> core::fmt::Display for ErrorCumIndice<E> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "input {}: {}", self.index, self.error)
    }
}

impl<E: core::error::Error + 'static> core::error::Error for ErrorCumIndice<E> {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        Some(&self.error)
    }
}

/// Stream of `(input index, output)` pairs in completion order, with at most
/// `limit` futures in flight. Built by [`completion_order_bounded`].
///
/// Dropping the stream drops every in-flight future and admits no more input.
#[must_use = "streams do nothing unless polled"]
pub struct CompletioLimitata<It, F, Fut> {
    inputs: Enumerate<It>,
    exhausted: bool,
    f: F,
    in_flight: Vec<(usize, Pin<Box<Fut>>)>,
    limit: NonZeroUsize,
}

// The stream never pins its fields in place: every future is boxed and pinned
// on its own, and the iterator and callback are only used through `&mut`. So
// moving the stream after a poll is sound whatever `It`, `F` and `Fut` are.
impl<It, F, Fut> Unpin for CompletioLimitata<It, F, Fut> {}

impl<It, F, Fut> CompletioLimitata<It, F, Fut> {
    /// Number of futures currently live (admitted and not yet completed).
    /// Never exceeds the limit.
    #[must_use]
    pub const fn in_flight(&self) -> usize {
        self.in_flight.len()
    }
}

impl<It, F, Fut> Stream for CompletioLimitata<It, F, Fut>
where
    It: Iterator,
    F: FnMut(It::Item) -> Fut,
    Fut: Future,
{
    type Item = (usize, Fut::Output);

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();

        while !this.exhausted && this.in_flight.len() < this.limit.get() {
            match this.inputs.next() {
                Some((index, item)) => this.in_flight.push((index, Box::pin((this.f)(item)))),
                None => this.exhausted = true,
            }
        }

        // Poll every live future: each one that stays pending registers the
        // current waker, so any of them can wake this task.
        let mut slot = 0;
        while slot < this.in_flight.len() {
            if let Poll::Ready(output) = this.in_flight[slot].1.as_mut().poll(cx) {
                let (index, _done) = this.in_flight.swap_remove(slot);
                return Poll::Ready(Some((index, output)));
            }
            slot += 1;
        }

        if this.in_flight.is_empty() {
            Poll::Ready(None)
        } else {
            Poll::Pending
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        if self.exhausted {
            return (self.in_flight.len(), Some(self.in_flight.len()));
        }
        let (low, high) = self.inputs.size_hint();
        let live = self.in_flight.len();
        (
            low.saturating_add(live),
            high.and_then(|h| h.checked_add(live)),
        )
    }
}

/// Run `f` over `inputs` with at most `limit` futures in flight, yielding
/// `(input index, output)` as each future completes.
///
/// Completion order is the deliberate choice here; every item carries the
/// index of the input it came from. The other operations in this module are
/// built on this stream.
pub fn completion_order_bounded<I, F, Fut>(
    inputs: I,
    limit: NonZeroUsize,
    f: F,
) -> CompletioLimitata<I::IntoIter, F, Fut>
where
    I: IntoIterator,
    F: FnMut(I::Item) -> Fut,
    Fut: Future,
{
    CompletioLimitata {
        inputs: inputs.into_iter().enumerate(),
        exhausted: false,
        f,
        in_flight: Vec::new(),
        limit,
    }
}

async fn next_completed<It, F, Fut>(
    stream: &mut CompletioLimitata<It, F, Fut>,
) -> Option<(usize, Fut::Output)>
where
    It: Iterator,
    F: FnMut(It::Item) -> Fut,
    Fut: Future,
{
    poll_fn(|cx| Pin::new(&mut *stream).poll_next(cx)).await
}

/// Place `value` at `index`, growing the slot vector as inputs are admitted.
fn store<T>(slots: &mut Vec<Option<T>>, index: usize, value: T) {
    if slots.len() <= index {
        slots.resize_with(index + 1, || None);
    }
    slots[index] = Some(value);
}

/// Collect filled slots in input order. Every admitted input completes before
/// the stream ends, so no slot is empty when this runs.
fn in_input_order<T>(slots: Vec<Option<T>>) -> Vec<T> {
    let len = slots.len();
    let out: Vec<T> = slots.into_iter().flatten().collect();
    debug_assert_eq!(out.len(), len, "every admitted input completes");
    out
}

/// Run `f` over `inputs` with at most `limit` futures in flight and return the
/// outputs in input order.
pub async fn traverse_bounded<I, F, Fut>(inputs: I, limit: NonZeroUsize, f: F) -> Vec<Fut::Output>
where
    I: IntoIterator,
    F: FnMut(I::Item) -> Fut,
    Fut: Future,
{
    let mut stream = completion_order_bounded(inputs, limit, f);
    let mut slots = Vec::new();
    while let Some((index, output)) = next_completed(&mut stream).await {
        store(&mut slots, index, output);
    }
    in_input_order(slots)
}

/// Run a fallible `f` over `inputs` with at most `limit` futures in flight;
/// stop at the first failure observed.
///
/// On success the values are in input order. On failure no further input is
/// admitted, every other in-flight future is dropped, and the error is
/// returned with its input index. When several inputs fail, which one is
/// observed first can depend on scheduling.
///
/// # Errors
/// Returns the first observed failure as an [`ErrorCumIndice`].
pub async fn try_traverse_bounded<I, F, Fut, A, E>(
    inputs: I,
    limit: NonZeroUsize,
    f: F,
) -> Result<Vec<A>, ErrorCumIndice<E>>
where
    I: IntoIterator,
    F: FnMut(I::Item) -> Fut,
    Fut: Future<Output = Result<A, E>>,
{
    let mut stream = completion_order_bounded(inputs, limit, f);
    let mut slots = Vec::new();
    while let Some((index, output)) = next_completed(&mut stream).await {
        match output {
            Ok(value) => store(&mut slots, index, value),
            // Returning drops `stream`, and with it every in-flight future.
            Err(error) => return Err(ErrorCumIndice { index, error }),
        }
    }
    Ok(in_input_order(slots))
}

/// Run a fallible `f` over **every** input with at most `limit` futures in
/// flight and accumulate the outcome.
///
/// Returns `Valid` with every value in input order, or `Invalid` with every
/// error in input order (not completion order), whatever order the futures
/// finish in. To keep the failing position, attach it inside `f`, for example
/// with [`Locatus::at_index`](crate::validated::Locatus::at_index).
#[cfg(feature = "Probatum")]
pub async fn validate_bounded<I, F, Fut, A, E>(
    inputs: I,
    limit: NonZeroUsize,
    f: F,
) -> crate::validated::Probatum<E, Vec<A>>
where
    I: IntoIterator,
    F: FnMut(I::Item) -> Fut,
    Fut: Future<Output = Result<A, E>>,
{
    let outcomes = traverse_bounded(inputs, limit, f).await;
    let mut values = Vec::with_capacity(outcomes.len());
    let mut errors = Vec::new();
    for outcome in outcomes {
        match outcome {
            Ok(value) => values.push(value),
            Err(error) => errors.push(error),
        }
    }
    // `invalid_many` rejects an empty error list, which is exactly the case in
    // which every input succeeded.
    crate::validated::Probatum::invalid_many(errors)
        .unwrap_or(crate::validated::Probatum::Valid(values))
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::rc::Rc;
    use alloc::vec;
    use core::cell::{Cell, RefCell};
    use core::task::Waker;

    fn block_on<F: Future>(fut: F) -> F::Output {
        let mut fut = Box::pin(fut);
        let mut cx = Context::from_waker(Waker::noop());
        loop {
            if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
                return out;
            }
        }
    }

    fn limit(n: usize) -> NonZeroUsize {
        NonZeroUsize::new(n).unwrap()
    }

    /// Shared probe: live futures, the maximum ever live, callback calls,
    /// and drops of futures that never completed.
    #[derive(Default)]
    struct Probe {
        live: Cell<usize>,
        max_live: Cell<usize>,
        started: Cell<usize>,
        cancelled: Cell<usize>,
        completed: RefCell<Vec<usize>>,
    }

    /// Completes with `value` after being polled `polls` times, waking itself
    /// each time it stays pending.
    struct Delayed<T> {
        polls: usize,
        value: Option<T>,
        id: usize,
        probe: Rc<Probe>,
    }

    impl<T> Delayed<T> {
        fn new(probe: &Rc<Probe>, id: usize, polls: usize, value: T) -> Self {
            probe.started.set(probe.started.get() + 1);
            probe.live.set(probe.live.get() + 1);
            probe
                .max_live
                .set(probe.max_live.get().max(probe.live.get()));
            Self {
                polls,
                value: Some(value),
                id,
                probe: Rc::clone(probe),
            }
        }
    }

    impl<T> Unpin for Delayed<T> {}

    impl<T> Future for Delayed<T> {
        type Output = T;
        fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
            if self.polls == 0 {
                self.probe.live.set(self.probe.live.get() - 1);
                self.probe.completed.borrow_mut().push(self.id);
                Poll::Ready(self.value.take().unwrap())
            } else {
                self.polls -= 1;
                cx.waker().wake_by_ref();
                Poll::Pending
            }
        }
    }

    impl<T> Drop for Delayed<T> {
        fn drop(&mut self) {
            if self.value.is_some() {
                self.probe.live.set(self.probe.live.get() - 1);
                self.probe.cancelled.set(self.probe.cancelled.get() + 1);
            }
        }
    }

    #[test]
    fn in_flight_never_exceeds_the_limit() {
        for n in [1, 2, 3, 7, 64] {
            let probe = Rc::new(Probe::default());
            let delays: Vec<usize> = (0..40).map(|i| (i * 7) % 5).collect();
            let out = block_on(traverse_bounded(
                delays.iter().copied().enumerate(),
                limit(n),
                |(i, d)| Delayed::new(&probe, i, d, i * 10),
            ));
            assert_eq!(out, (0..40).map(|i| i * 10).collect::<Vec<_>>());
            assert!(
                probe.max_live.get() <= n,
                "limit {n}: {}",
                probe.max_live.get()
            );
            assert_eq!(
                probe.max_live.get(),
                n.min(40),
                "the limit is actually used"
            );
            assert_eq!(probe.live.get(), 0);
        }
    }

    #[test]
    fn completion_order_carries_provenance() {
        let probe = Rc::new(Probe::default());
        // Later inputs finish first.
        let stream =
            completion_order_bounded([5_usize, 3, 1], limit(3), |d| Delayed::new(&probe, d, d, d));
        let order = block_on(async move {
            let mut stream = stream;
            let mut seen = vec![];
            while let Some(item) = next_completed(&mut stream).await {
                seen.push(item);
            }
            seen
        });
        assert_eq!(order, [(2, 1), (1, 3), (0, 5)]);
    }

    #[test]
    fn traverse_bounded_restores_input_order() {
        let probe = Rc::new(Probe::default());
        let out = block_on(traverse_bounded([9_usize, 0, 4, 1], limit(4), |d| {
            Delayed::new(&probe, d, d, d)
        }));
        assert_eq!(out, [9, 0, 4, 1]);
        assert_eq!(*probe.completed.borrow(), [0, 1, 4, 9]);
    }

    #[test]
    fn try_traverse_stops_admitting_and_drops_in_flight_work() {
        let probe = Rc::new(Probe::default());
        // Input 1 fails immediately; everything else is slow.
        let result = block_on(try_traverse_bounded(0..1000_usize, limit(3), |i| {
            let outcome = if i == 1 { Err("bad") } else { Ok(i) };
            Delayed::new(&probe, i, if i == 1 { 0 } else { 50 }, outcome)
        }));
        assert_eq!(
            result,
            Err(ErrorCumIndice {
                index: 1,
                error: "bad"
            })
        );
        assert_eq!(probe.started.get(), 3, "no input admitted past the failure");
        assert_eq!(
            probe.cancelled.get(),
            2,
            "the other in-flight futures are dropped"
        );
        assert_eq!(probe.live.get(), 0);
    }

    #[test]
    fn try_traverse_success_is_in_input_order() {
        let probe = Rc::new(Probe::default());
        let ok: Result<Vec<usize>, ErrorCumIndice<()>> =
            block_on(try_traverse_bounded([4_usize, 2, 0], limit(2), |d| {
                Delayed::new(&probe, d, d, Ok(d))
            }));
        assert_eq!(ok.unwrap(), [4, 2, 0]);
    }

    #[test]
    fn fail_fast_reports_the_first_observed_failure_not_the_lowest_index() {
        let probe = Rc::new(Probe::default());
        // Input 0 fails slowly, input 2 fails at once: the observed failure is 2.
        let result = block_on(try_traverse_bounded([0_usize, 1, 2], limit(3), |i| {
            let polls = if i == 0 { 10 } else { 0 };
            let outcome = if i == 1 { Ok(i) } else { Err(i) };
            Delayed::new(&probe, i, polls, outcome)
        }));
        assert_eq!(result.unwrap_err().index, 2);
    }

    #[test]
    fn empty_input_completes_immediately() {
        let out: Vec<u8> = block_on(traverse_bounded(
            Vec::<u8>::new(),
            limit(1),
            |x| async move { x },
        ));
        assert!(out.is_empty());
    }

    #[test]
    fn futures_may_borrow_locals_and_need_not_be_send() {
        let shared = Rc::new(Cell::new(0));
        let local = vec![1, 2, 3];
        let out = block_on(traverse_bounded(&local, limit(2), |x| {
            let shared = Rc::clone(&shared);
            async move {
                shared.set(shared.get() + *x);
                *x * 2
            }
        }));
        assert_eq!(out, [2, 4, 6]);
        assert_eq!(shared.get(), 6);
    }

    #[test]
    fn early_drop_of_the_stream_bounds_an_infinite_input() {
        let probe = Rc::new(Probe::default());
        let mut stream =
            completion_order_bounded(0_usize.., limit(4), |i| Delayed::new(&probe, i, 1, i));
        let first_two = block_on(async {
            let a = next_completed(&mut stream).await;
            let b = next_completed(&mut stream).await;
            (a, b)
        });
        assert!(first_two.0.is_some() && first_two.1.is_some());
        assert!(stream.in_flight() <= 4);
        drop(stream);
        assert_eq!(probe.live.get(), 0);
        assert!(probe.started.get() <= 6);
    }

    #[cfg(feature = "Probatum")]
    #[test]
    fn validate_bounded_accumulates_every_error_in_input_order() {
        use crate::validated::Probatum;

        let probe = Rc::new(Probe::default());
        // Later inputs complete first, so completion order is reversed.
        let inputs = [
            (0_usize, true),
            (1, false),
            (2, true),
            (3, false),
            (4, false),
        ];
        let result = block_on(validate_bounded(inputs, limit(5), |(i, ok)| {
            let outcome = if ok { Ok(i) } else { Err(i) };
            Delayed::new(&probe, i, 10 - i, outcome)
        }));
        assert_eq!(probe.started.get(), 5, "every input is evaluated");
        let errors: Vec<usize> = result.into_result().unwrap_err().into_iter().collect();
        assert_eq!(errors, [1, 3, 4]);

        let all_ok: Probatum<(), Vec<u8>> = block_on(validate_bounded(
            [1_u8, 2],
            limit(1),
            |x| async move { Ok(x) },
        ));
        assert_eq!(all_ok, Probatum::Valid(vec![1, 2]));
    }

    #[cfg(feature = "Probatum")]
    #[test]
    fn validate_bounded_with_located_errors() {
        use crate::validated::Locatus;

        let result = block_on(validate_bounded(
            ["7", "x", "9", "y"].into_iter().enumerate(),
            limit(2),
            |(i, s)| async move {
                s.parse::<u8>()
                    .map_err(|_| Locatus::index(i, s).at_field("rows"))
            },
        ));
        let errors: Vec<_> = result.into_result().unwrap_err().into_iter().collect();
        assert_eq!(errors.len(), 2);
        assert_eq!(*errors[0].error(), "x");
        assert_eq!(*errors[1].error(), "y");
        assert_eq!(
            errors[1].path(),
            [
                crate::validated::SegmentumViae::Field("rows".into()),
                crate::validated::SegmentumViae::Index(3)
            ]
        );
    }
}
