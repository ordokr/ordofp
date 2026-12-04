//! Bounded traversal under a real executor: wake-ups come from timers rather
//! than a busy-polling harness, and the traversal future must be `Send` so a
//! multi-threaded runtime can move it.

#![cfg(feature = "tokio")]

use core::num::NonZeroUsize;
use core::sync::atomic::{AtomicUsize, Ordering};
use core::time::Duration;
use std::sync::Arc;
use std::time::Instant;

use ordofp_core::async_core::bounded::{
    ErrorCumIndice, completion_order_bounded, traverse_bounded, try_traverse_bounded,
};

const fn limit(n: usize) -> NonZeroUsize {
    match NonZeroUsize::new(n) {
        Some(n) => n,
        None => panic!("nonzero"),
    }
}

const fn assert_send<T: Send>(value: T) -> T {
    value
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn timers_overlap_up_to_the_limit_and_the_traversal_is_send() {
    let live = Arc::new(AtomicUsize::new(0));
    let max_live = Arc::new(AtomicUsize::new(0));
    let started = Instant::now();

    let (live_in, max_in) = (Arc::clone(&live), Arc::clone(&max_live));
    let traversal = traverse_bounded(0..8_u64, limit(4), move |i| {
        let live = Arc::clone(&live_in);
        let max_live = Arc::clone(&max_in);
        async move {
            let now = live.fetch_add(1, Ordering::SeqCst) + 1;
            max_live.fetch_max(now, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(60)).await;
            live.fetch_sub(1, Ordering::SeqCst);
            i * 2
        }
    });
    // Spawning requires `Send + 'static`; the bounded traversal satisfies it
    // because its inputs, callback and futures do.
    let out = tokio::spawn(assert_send(traversal)).await.unwrap();

    assert_eq!(out, [0, 2, 4, 6, 8, 10, 12, 14]);
    assert_eq!(max_live.load(Ordering::SeqCst), 4);
    // Two waves of 60 ms when overlapped; eight sequential sleeps take 480 ms.
    let elapsed = started.elapsed();
    assert!(elapsed < Duration::from_millis(400), "took {elapsed:?}");
}

#[tokio::test]
async fn completion_order_follows_timer_deadlines() {
    use futures_core::Stream;

    let mut stream = completion_order_bounded([90_u64, 10, 50], limit(3), |ms| async move {
        tokio::time::sleep(Duration::from_millis(ms)).await;
        ms
    });
    let mut seen = Vec::new();
    while let Some(item) =
        core::future::poll_fn(|cx| core::pin::Pin::new(&mut stream).poll_next(cx)).await
    {
        seen.push(item);
    }
    assert_eq!(seen, [(1, 10), (2, 50), (0, 90)]);
}

#[tokio::test]
async fn fail_fast_returns_before_slow_work_finishes() {
    let started = Instant::now();
    let result = try_traverse_bounded(0..4_u32, limit(4), |i| async move {
        if i == 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
            Err("rejected")
        } else {
            tokio::time::sleep(Duration::from_secs(30)).await;
            Ok(i)
        }
    })
    .await;
    assert_eq!(
        result,
        Err(ErrorCumIndice {
            index: 2,
            error: "rejected"
        })
    );
    assert!(started.elapsed() < Duration::from_secs(5));
}
