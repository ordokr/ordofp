//! Resource scopes on a real multi-threaded executor: the sendable case
//! (`tokio::spawn` needs `Send + 'static`) and cancellation that arrives from
//! another task and must wake the owner rather than wait for its timer.

#![cfg(feature = "tokio")]

use core::time::Duration;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use ordofp_core::async_core::fibra::TesseraAbrogationis;
use ordofp_core::async_core::scope::{
    DefectusPossessionis, PossessioErasa, Possidere, possessio, possessio_boxed, scoped,
    scoped_cancellable,
};

type Log = Arc<Mutex<Vec<String>>>;

/// Built inline rather than returned from a helper: an opaque
/// `impl Possidere` return type hides whether the acquire and release futures
/// are `Send` (see the "Spawning" section of the `scope` module docs).
macro_rules! connection {
    ($log:expr, $name:expr) => {{
        let (acq, rel): (Log, Log) = (Arc::clone(&$log), Arc::clone(&$log));
        let name: &'static str = $name;
        possessio(
            async move || {
                tokio::time::sleep(Duration::from_millis(5)).await;
                acq.lock().unwrap().push(format!("open {name}"));
                Ok::<_, String>(name.to_string())
            },
            async move |conn: String| {
                // A genuinely asynchronous release: it must be awaited to log.
                tokio::time::sleep(Duration::from_millis(5)).await;
                rel.lock().unwrap().push(format!("close {conn}"));
                Ok(())
            },
        )
    }};
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sendable_scope_can_be_spawned_and_awaits_async_releases() {
    let log = Log::default();
    let resources = connection!(log, "primary").zip(connection!(log, "replica"));
    let use_log = Arc::clone(&log);

    let outcome = tokio::spawn(scoped(resources, async move |(primary, replica)| {
        tokio::time::sleep(Duration::from_millis(5)).await;
        use_log
            .lock()
            .unwrap()
            .push(format!("query {primary}+{replica}"));
        Ok(primary.len() + replica.len())
    }))
    .await
    .unwrap();

    assert_eq!(outcome.result, Ok(14));
    assert!(outcome.is_clean());
    assert_eq!(
        *log.lock().unwrap(),
        [
            "open primary",
            "open replica",
            "query primary+replica",
            "close replica",
            "close primary"
        ]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancellation_from_another_task_wakes_the_owner_which_drains() {
    let log = Log::default();
    let token = Arc::new(TesseraAbrogationis::default());
    let canceller = Arc::clone(&token);
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(30)).await;
        canceller.abrogare();
    });

    let started = Instant::now();
    let outcome: ordofp_core::async_core::scope::ExitusPossessionis<(), String> =
        scoped_cancellable(connection!(log, "db"), &token, async |_| {
            tokio::time::sleep(Duration::from_secs(60)).await;
            Ok(())
        })
        .await;

    assert_eq!(outcome.result, Err(DefectusPossessionis::Abrogata));
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(*log.lock().unwrap(), ["open db", "close db"]);
}

/// The documented helper-function shape: the explicit boxing boundary gives a
/// named `Send` description that a function can return and a scope can spawn.
fn sendable_counter(log: &Log) -> PossessioErasa<'static, u32, String> {
    let (acq, rel) = (Arc::clone(log), Arc::clone(log));
    possessio_boxed(
        move || async move {
            acq.lock().unwrap().push("open counter".to_string());
            Ok(0)
        },
        move |n: u32| async move {
            tokio::time::sleep(Duration::from_millis(1)).await;
            rel.lock().unwrap().push(format!("close counter at {n}"));
            Ok(())
        },
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_helper_returning_a_boxed_description_stays_spawnable() {
    let log = Log::default();
    let resources = sendable_counter(&log).zip(sendable_counter(&log));
    let outcome = tokio::spawn(scoped(resources, async |(n, _): &mut (u32, u32)| {
        *n += 3;
        Ok::<_, String>(*n)
    }))
    .await
    .unwrap();
    assert_eq!(outcome.result, Ok(3));
    assert_eq!(
        *log.lock().unwrap(),
        [
            "open counter",
            "open counter",
            "close counter at 0",
            "close counter at 3"
        ]
    );
}
