//! Owned resource scopes with an explicit async lifecycle.
//!
//! > *"Possessio est rei detentio."* — Possession is the holding of a thing.
//!
//! A scope **acquires** resources, **retains ownership** of them, **lends**
//! them to the use computation as `&mut`, then **awaits every release** in
//! reverse acquisition order. [`ResAsync`](super::res::ResAsync) cannot do
//! this, because its use callback consumes the resource; this module is the
//! replacement design.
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
//! use ordofp_core::async_core::scope::{Possidere, possessio, scoped};
//!
//! let log = std::cell::RefCell::new(Vec::new());
//! let db = possessio(
//!     async || Ok::<_, String>(String::from("db")),
//!     async |db: String| { log.borrow_mut().push(format!("close {db}")); Ok(()) },
//! );
//! let cache = possessio(
//!     async || Ok(vec![0_u8; 4]),
//!     async |_: Vec<u8>| { log.borrow_mut().push("drop cache".into()); Ok(()) },
//! );
//!
//! let outcome = block_on(scoped(db.zip(cache), async |(db, cache)| {
//!     cache.push(1); // borrowed mutably across awaits, never cloned
//!     Ok(db.len() + cache.len())
//! }));
//!
//! assert_eq!(outcome.result, Ok(7));
//! assert!(outcome.cleanup.is_empty());
//! assert_eq!(*log.borrow(), ["drop cache", "close db"]); // reverse order
//! ```
//!
//! # Lifecycle contract
//!
//! | Event | What happens |
//! | --- | --- |
//! | Successful use | Every release is awaited, in reverse acquisition order, before the outcome is returned |
//! | Use returns an error | The error is kept as [`DefectusPossessionis::Usus`] and every resource is released |
//! | A later acquisition fails | Earlier acquisitions are released in reverse order; the use never runs; the error is kept as [`DefectusPossessionis::Acquisitio`] |
//! | A release fails | The remaining releases still run; release errors are collected in [`ExitusPossessionis::cleanup`], in release order, **beside** the original outcome, never in place of it |
//! | Cooperative cancellation ([`scoped_cancellable`]) | The use future is dropped at its next poll, the still-running owner drains every resource, and the result is [`DefectusPossessionis::Abrogata`] |
//! | The owner future itself is dropped | Synchronous destructors of the resources run; async releases are **not** run, because Rust has no async destructor |
//! | Executor shutdown or process abort | No async finalization guarantee |
//!
//! A panic inside an acquisition, the use, or a release propagates and skips
//! the async releases that had not started; synchronous destructors still run.
//!
//! # Ownership and storage
//!
//! Descriptions are plain generic values: nothing is boxed and nothing is
//! type-erased, so a scope is `Send` exactly when its resources, closures and
//! futures are, and a local (`!Send`, borrowing) scope needs no `'static`
//! bound. The use computation is an [`AsyncFnOnce`] taking `&mut Res`, so it
//! can hold the borrow across `.await` points (async closures are stable since
//! Rust 1.85; this crate's MSRV is 1.97).
//!
//! # Spawning
//!
//! `tokio::spawn(scoped(resources, use_fn))` compiles when the concrete
//! closures and their futures are `Send`. Stable Rust cannot state "the
//! futures of this trait are `Send`" on an opaque type, so a description
//! returned as `-> impl Possidere<..>` hides that fact and cannot be spawned.
//! Either build sendable descriptions where the scope is spawned (a small
//! macro works), or cross an explicit boxing boundary with
//! [`possessio_boxed`]: its [`PossessioErasa`] is a named `Send` type a helper
//! function can return, at the cost of two boxed closures and one boxed future
//! per acquisition and release. Local scopes are unaffected.

use alloc::vec::Vec;
use core::future::{Future, poll_fn};
use core::marker::PhantomData;
use core::pin::pin;
use core::task::Poll;

use super::fibra::TesseraAbrogationis;

/// Why a scope did not produce a value. English alias: `ScopeFailure`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DefectusPossessionis<E> {
    /// Acquiring a resource failed; the use never ran.
    Acquisitio(E),
    /// The use computation returned this error.
    Usus(E),
    /// Cancellation was requested before or during the use.
    Abrogata,
}

/// The outcome of a scope: the original result and, beside it, every release
/// error. English alias: `ScopeOutcome`.
///
/// Release errors never replace the original outcome. A scope whose use
/// succeeded can still report cleanup errors, so check
/// [`is_clean`](Self::is_clean) when a release failure matters.
#[derive(Debug, Clone, PartialEq, Eq)]
#[must_use = "the outcome carries both the use result and any release errors"]
pub struct ExitusPossessionis<B, E> {
    /// The use computation's value, or why there is none.
    pub result: Result<B, DefectusPossessionis<E>>,
    /// Release errors, in the order the releases ran (reverse acquisition).
    pub cleanup: Vec<E>,
}

impl<B, E> ExitusPossessionis<B, E> {
    /// `true` when the use succeeded and every release succeeded.
    #[must_use]
    pub const fn is_clean(&self) -> bool {
        self.result.is_ok() && self.cleanup.is_empty()
    }

    /// Split into the original result and the release errors.
    pub fn into_parts(self) -> (Result<B, DefectusPossessionis<E>>, Vec<E>) {
        (self.result, self.cleanup)
    }
}

/// A failed acquisition, after everything it had already acquired was
/// released. English alias: `AcquisitionFailure`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefectusAcquisitionis<E> {
    /// The acquisition error.
    pub error: E,
    /// Errors from releasing the resources acquired before the failure.
    pub cleanup: Vec<E>,
}

/// The result of [`Possidere::acquire`]: the resource with its releaser, or
/// the failure after partial acquisitions were released.
pub type AcquisitioEventus<P> = Result<
    (<P as Possidere>::Res, <P as Possidere>::Releaser),
    DefectusAcquisitionis<<P as Possidere>::Error>,
>;

/// Something that releases an acquired `A`. English alias: `Releasable`.
pub trait Dimittere<A> {
    /// The release error type.
    type Error;

    /// Release `resource`, running every member release of a composite even
    /// when one fails, and return the errors in the order they occurred.
    fn release(self, resource: A) -> impl Future<Output = Vec<Self::Error>>;
}

/// A resource description: how to acquire a resource and how to release it.
/// English alias: `Acquirable`.
///
/// Build one with [`possessio`]; compose descriptions with
/// [`zip`](Self::zip); run one with [`scoped`] or [`scoped_cancellable`].
pub trait Possidere: Sized {
    /// The acquired resource.
    type Res;
    /// The error type shared by acquisition and release.
    type Error;
    /// The value that releases [`Self::Res`].
    type Releaser: Dimittere<Self::Res, Error = Self::Error>;

    /// Acquire the resource. On failure, everything this description had
    /// already acquired has been released, and those release errors travel
    /// with the acquisition error.
    fn acquire(self) -> impl Future<Output = AcquisitioEventus<Self>>;

    /// Acquire `self`, then `other`; release in the reverse order. If `other`
    /// fails to acquire, `self` is released before the failure is reported.
    fn zip<Q>(self, other: Q) -> PossessioPar<Self, Q>
    where
        Q: Possidere<Error = Self::Error>,
    {
        PossessioPar {
            first: self,
            second: other,
        }
    }
}

/// A single resource built from an acquire and a release step.
/// English alias: `ScopedResource`.
#[must_use = "a resource description does nothing until it is run in a scope"]
pub struct Possessio<Acq, Rel, A, E> {
    acquire: Acq,
    release: Rel,
    _types: PhantomData<fn() -> (A, E)>,
}

/// Describe a resource. `acquire` and `release` are async callables: async
/// closures, or ordinary closures returning futures.
pub const fn possessio<Acq, Rel, A, E>(acquire: Acq, release: Rel) -> Possessio<Acq, Rel, A, E>
where
    Acq: AsyncFnOnce() -> Result<A, E>,
    Rel: AsyncFnOnce(A) -> Result<(), E>,
{
    Possessio {
        acquire,
        release,
        _types: PhantomData,
    }
}

/// English alias for [`possessio`].
pub const fn scoped_resource<Acq, Rel, A, E>(
    acquire: Acq,
    release: Rel,
) -> Possessio<Acq, Rel, A, E>
where
    Acq: AsyncFnOnce() -> Result<A, E>,
    Rel: AsyncFnOnce(A) -> Result<(), E>,
{
    possessio(acquire, release)
}

type FuturumErasum<'a, T> = core::pin::Pin<alloc::boxed::Box<dyn Future<Output = T> + Send + 'a>>;

/// A sendable resource description behind an explicit boxing boundary.
/// Built by [`possessio_boxed`]. English alias: `BoxedResource`.
///
/// Unlike an opaque `impl Possidere`, this is a named type whose futures are
/// known to be `Send`, so a helper function can return it and the scope can
/// still be spawned.
#[must_use = "a resource description does nothing until it is run in a scope"]
pub struct PossessioErasa<'a, A, E> {
    acquire: alloc::boxed::Box<dyn FnOnce() -> FuturumErasum<'a, Result<A, E>> + Send + 'a>,
    release: alloc::boxed::Box<dyn FnOnce(A) -> FuturumErasum<'a, Result<(), E>> + Send + 'a>,
}

/// Describe a sendable resource behind an explicit boxing boundary; see
/// [`PossessioErasa`]. English alias: [`boxed_resource`].
pub fn possessio_boxed<'a, A, E, Acq, AcqFut, Rel, RelFut>(
    acquire: Acq,
    release: Rel,
) -> PossessioErasa<'a, A, E>
where
    Acq: FnOnce() -> AcqFut + Send + 'a,
    AcqFut: Future<Output = Result<A, E>> + Send + 'a,
    Rel: FnOnce(A) -> RelFut + Send + 'a,
    RelFut: Future<Output = Result<(), E>> + Send + 'a,
{
    PossessioErasa {
        acquire: alloc::boxed::Box::new(move || {
            alloc::boxed::Box::pin(acquire()) as FuturumErasum<'a, _>
        }),
        release: alloc::boxed::Box::new(move |a| {
            alloc::boxed::Box::pin(release(a)) as FuturumErasum<'a, _>
        }),
    }
}

/// English alias for [`possessio_boxed`].
pub fn boxed_resource<'a, A, E, Acq, AcqFut, Rel, RelFut>(
    acquire: Acq,
    release: Rel,
) -> PossessioErasa<'a, A, E>
where
    Acq: FnOnce() -> AcqFut + Send + 'a,
    AcqFut: Future<Output = Result<A, E>> + Send + 'a,
    Rel: FnOnce(A) -> RelFut + Send + 'a,
    RelFut: Future<Output = Result<(), E>> + Send + 'a,
{
    possessio_boxed(acquire, release)
}

/// The release step of a [`PossessioErasa`].
pub struct DimissioErasa<'a, A, E> {
    release: alloc::boxed::Box<dyn FnOnce(A) -> FuturumErasum<'a, Result<(), E>> + Send + 'a>,
}

impl<A, E> Dimittere<A> for DimissioErasa<'_, A, E> {
    type Error = E;

    async fn release(self, resource: A) -> Vec<E> {
        match (self.release)(resource).await {
            Ok(()) => Vec::new(),
            Err(error) => alloc::vec![error],
        }
    }
}

impl<'a, A, E> Possidere for PossessioErasa<'a, A, E> {
    type Res = A;
    type Error = E;
    type Releaser = DimissioErasa<'a, A, E>;

    async fn acquire(self) -> Result<(A, DimissioErasa<'a, A, E>), DefectusAcquisitionis<E>> {
        match (self.acquire)().await {
            Ok(resource) => Ok((
                resource,
                DimissioErasa {
                    release: self.release,
                },
            )),
            Err(error) => Err(DefectusAcquisitionis {
                error,
                cleanup: Vec::new(),
            }),
        }
    }
}

/// The release step of a [`Possessio`].
pub struct Dimissio<Rel, E> {
    release: Rel,
    _error: PhantomData<fn() -> E>,
}

impl<A, Rel, E> Dimittere<A> for Dimissio<Rel, E>
where
    Rel: AsyncFnOnce(A) -> Result<(), E>,
{
    type Error = E;

    async fn release(self, resource: A) -> Vec<E> {
        match (self.release)(resource).await {
            Ok(()) => Vec::new(),
            Err(error) => alloc::vec![error],
        }
    }
}

impl<Acq, Rel, A, E> Possidere for Possessio<Acq, Rel, A, E>
where
    Acq: AsyncFnOnce() -> Result<A, E>,
    Rel: AsyncFnOnce(A) -> Result<(), E>,
{
    type Res = A;
    type Error = E;
    type Releaser = Dimissio<Rel, E>;

    async fn acquire(self) -> Result<(A, Dimissio<Rel, E>), DefectusAcquisitionis<E>> {
        let Self {
            acquire, release, ..
        } = self;
        match acquire().await {
            Ok(resource) => Ok((
                resource,
                Dimissio {
                    release,
                    _error: PhantomData,
                },
            )),
            Err(error) => Err(DefectusAcquisitionis {
                error,
                cleanup: Vec::new(),
            }),
        }
    }
}

/// Two resource descriptions acquired in order. Built by
/// [`Possidere::zip`]. English alias: `ResourcePair`.
#[must_use = "a resource description does nothing until it is run in a scope"]
pub struct PossessioPar<P, Q> {
    first: P,
    second: Q,
}

/// Releases a [`PossessioPar`]: the second resource first, then the first.
pub struct DimissioPar<RP, RQ> {
    first: RP,
    second: RQ,
}

impl<A, B, RP, RQ, E> Dimittere<(A, B)> for DimissioPar<RP, RQ>
where
    RP: Dimittere<A, Error = E>,
    RQ: Dimittere<B, Error = E>,
{
    type Error = E;

    async fn release(self, (a, b): (A, B)) -> Vec<E> {
        let mut errors = self.second.release(b).await;
        errors.extend(self.first.release(a).await);
        errors
    }
}

impl<P, Q> Possidere for PossessioPar<P, Q>
where
    P: Possidere,
    Q: Possidere<Error = P::Error>,
{
    type Res = (P::Res, Q::Res);
    type Error = P::Error;
    type Releaser = DimissioPar<P::Releaser, Q::Releaser>;

    async fn acquire(self) -> Result<(Self::Res, Self::Releaser), DefectusAcquisitionis<P::Error>> {
        let (a, release_a) = self.first.acquire().await?;
        match self.second.acquire().await {
            Ok((b, release_b)) => Ok((
                (a, b),
                DimissioPar {
                    first: release_a,
                    second: release_b,
                },
            )),
            Err(mut failure) => {
                failure.cleanup.extend(release_a.release(a).await);
                Err(failure)
            }
        }
    }
}

/// Acquire `resource`, lend it to `use_fn`, then await every release.
///
/// See the [module documentation](self) for the full lifecycle contract.
pub async fn scoped<P, F, B>(resource: P, use_fn: F) -> ExitusPossessionis<B, P::Error>
where
    P: Possidere,
    F: AsyncFnOnce(&mut P::Res) -> Result<B, P::Error>,
{
    let (mut held, releaser) = match resource.acquire().await {
        Ok(acquired) => acquired,
        Err(DefectusAcquisitionis { error, cleanup }) => {
            return ExitusPossessionis {
                result: Err(DefectusPossessionis::Acquisitio(error)),
                cleanup,
            };
        }
    };
    let result = use_fn(&mut held).await.map_err(DefectusPossessionis::Usus);
    let cleanup = releaser.release(held).await;
    ExitusPossessionis { result, cleanup }
}

/// Like [`scoped`], but the use stops when `token` is cancelled.
///
/// Cancellation is cooperative and observed at poll points: before
/// acquisition (nothing is acquired), and on every poll of the use. When it
/// is observed during the use, the use future is dropped and this owner, which
/// keeps running, awaits every release. An acquisition or release in progress
/// is not interrupted.
///
/// The token holds one waker: give each scope its own token rather than
/// sharing one with another waiter.
pub async fn scoped_cancellable<P, F, B>(
    resource: P,
    token: &TesseraAbrogationis,
    use_fn: F,
) -> ExitusPossessionis<B, P::Error>
where
    P: Possidere,
    F: AsyncFnOnce(&mut P::Res) -> Result<B, P::Error>,
{
    if token.est_abrogata() {
        return ExitusPossessionis {
            result: Err(DefectusPossessionis::Abrogata),
            cleanup: Vec::new(),
        };
    }
    let (mut held, releaser) = match resource.acquire().await {
        Ok(acquired) => acquired,
        Err(DefectusAcquisitionis { error, cleanup }) => {
            return ExitusPossessionis {
                result: Err(DefectusPossessionis::Acquisitio(error)),
                cleanup,
            };
        }
    };
    let result = {
        let mut using = pin!(use_fn(&mut held));
        poll_fn(|cx| {
            // Register before checking, so a cancel landing between the check
            // and the inner poll still wakes this task.
            token.registrare(cx);
            if token.est_abrogata() {
                return Poll::Ready(Err(DefectusPossessionis::Abrogata));
            }
            using
                .as_mut()
                .poll(cx)
                .map(|r| r.map_err(DefectusPossessionis::Usus))
        })
        .await
        // `using` is dropped here, which ends the borrow of `held`.
    };
    let cleanup = releaser.release(held).await;
    ExitusPossessionis { result, cleanup }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::boxed::Box;
    use alloc::rc::Rc;
    use alloc::string::{String, ToString};
    use alloc::vec;
    use core::cell::RefCell;
    use core::pin::Pin;
    use core::task::{Context, Waker};

    fn block_on<F: Future>(fut: F) -> F::Output {
        let mut fut = Box::pin(fut);
        let mut cx = Context::from_waker(Waker::noop());
        loop {
            if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
                return out;
            }
        }
    }

    /// Pending `n` times (waking itself), then ready.
    struct Yield(u32);
    impl Future for Yield {
        type Output = ();
        fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
            if self.0 == 0 {
                Poll::Ready(())
            } else {
                self.0 -= 1;
                cx.waker().wake_by_ref();
                Poll::Pending
            }
        }
    }

    type Log = Rc<RefCell<Vec<String>>>;

    /// A logged resource named `name`; `fail_acquire` / `fail_release` inject
    /// errors. Releases yield before finishing, so an unawaited release would
    /// never log.
    fn logged(
        log: &Log,
        name: &'static str,
        fail_acquire: bool,
        fail_release: bool,
    ) -> impl Possidere<Res = String, Error = String> {
        let (acq_log, rel_log) = (Rc::clone(log), Rc::clone(log));
        possessio(
            async move || {
                acq_log.borrow_mut().push(alloc::format!("acquire {name}"));
                if fail_acquire {
                    Err(alloc::format!("acquire {name} failed"))
                } else {
                    Ok(name.to_string())
                }
            },
            async move |held: String| {
                Yield(2).await;
                rel_log.borrow_mut().push(alloc::format!("release {held}"));
                if fail_release {
                    Err(alloc::format!("release {held} failed"))
                } else {
                    Ok(())
                }
            },
        )
    }

    fn entries(log: &Log) -> Vec<String> {
        log.borrow().clone()
    }

    #[test]
    fn success_awaits_every_release_in_reverse_order() {
        let log = Log::default();
        let resources = logged(&log, "a", false, false)
            .zip(logged(&log, "b", false, false))
            .zip(logged(&log, "c", false, false));
        let use_log = Rc::clone(&log);
        let outcome = block_on(scoped(resources, async |((a, b), c)| {
            Yield(3).await;
            use_log.borrow_mut().push(alloc::format!("use {a}{b}{c}"));
            Ok(a.len() + b.len() + c.len())
        }));
        assert_eq!(outcome.result, Ok(3));
        assert!(outcome.is_clean());
        assert_eq!(
            entries(&log),
            [
                "acquire a",
                "acquire b",
                "acquire c",
                "use abc",
                "release c",
                "release b",
                "release a"
            ]
        );
    }

    #[test]
    fn use_error_is_kept_and_every_resource_is_released() {
        let log = Log::default();
        let resources = logged(&log, "a", false, false).zip(logged(&log, "b", false, false));
        let outcome: ExitusPossessionis<(), String> =
            block_on(scoped(resources, async |_| Err("use failed".to_string())));
        assert_eq!(
            outcome.result,
            Err(DefectusPossessionis::Usus("use failed".into()))
        );
        assert!(outcome.cleanup.is_empty());
        assert_eq!(
            entries(&log)[2..],
            ["release b".to_string(), "release a".to_string()]
        );
    }

    #[test]
    fn later_acquisition_failure_releases_earlier_ones_and_skips_the_use() {
        let log = Log::default();
        let resources = logged(&log, "a", false, false)
            .zip(logged(&log, "b", false, false))
            .zip(logged(&log, "c", true, false));
        let used = RefCell::new(false);
        let outcome = block_on(scoped(resources, async |_| {
            *used.borrow_mut() = true;
            Ok(())
        }));
        assert!(!*used.borrow());
        assert_eq!(
            outcome.result,
            Err(DefectusPossessionis::Acquisitio("acquire c failed".into()))
        );
        assert_eq!(
            entries(&log),
            [
                "acquire a",
                "acquire b",
                "acquire c",
                "release b",
                "release a"
            ]
        );
    }

    #[test]
    fn release_errors_sit_beside_the_original_failure() {
        let log = Log::default();
        let resources = logged(&log, "a", false, true)
            .zip(logged(&log, "b", false, true))
            .zip(logged(&log, "c", false, false));
        let outcome: ExitusPossessionis<(), String> =
            block_on(scoped(resources, async |_| Err("use failed".to_string())));
        // The use error is not replaced by a release error...
        assert_eq!(
            outcome.result,
            Err(DefectusPossessionis::Usus("use failed".into()))
        );
        // ...every release still ran, and their errors are kept in order.
        assert_eq!(outcome.cleanup, ["release b failed", "release a failed"]);
        assert_eq!(
            entries(&log)[3..],
            [
                "release c".to_string(),
                "release b".to_string(),
                "release a".to_string()
            ]
        );
    }

    #[test]
    fn release_errors_during_failed_acquisition_are_kept() {
        let log = Log::default();
        let resources = logged(&log, "a", false, true).zip(logged(&log, "b", true, false));
        let outcome = block_on(scoped(resources, async |_| Ok(())));
        assert_eq!(
            outcome.result,
            Err(DefectusPossessionis::Acquisitio("acquire b failed".into()))
        );
        assert_eq!(outcome.cleanup, ["release a failed"]);
    }

    #[test]
    fn successful_use_with_failed_release_is_not_clean() {
        let log = Log::default();
        let outcome = block_on(scoped(logged(&log, "a", false, true), async |_| Ok(5)));
        assert_eq!(outcome.result, Ok(5));
        assert!(!outcome.is_clean());
        let (result, cleanup) = outcome.into_parts();
        assert_eq!((result, cleanup), (Ok(5), vec!["release a failed".into()]));
    }

    #[test]
    fn cancellation_during_use_drops_the_use_and_drains_resources() {
        let log = Log::default();
        let token = TesseraAbrogationis::default();
        let resources = logged(&log, "a", false, false).zip(logged(&log, "b", false, false));
        let polls = RefCell::new(0_u32);
        let outcome: ExitusPossessionis<(), String> =
            block_on(scoped_cancellable(resources, &token, async |_| {
                loop {
                    *polls.borrow_mut() += 1;
                    if *polls.borrow() == 3 {
                        token.abrogare();
                    }
                    Yield(1).await;
                }
            }));
        assert_eq!(outcome.result, Err(DefectusPossessionis::Abrogata));
        assert_eq!(*polls.borrow(), 3, "the use stops at its next poll");
        assert_eq!(
            entries(&log)[2..],
            ["release b".to_string(), "release a".to_string()]
        );
    }

    #[test]
    fn cancellation_before_start_acquires_nothing() {
        let log = Log::default();
        let token = TesseraAbrogationis::default();
        token.abrogare();
        let outcome = block_on(scoped_cancellable(
            logged(&log, "a", false, false),
            &token,
            async |_| Ok(()),
        ));
        assert_eq!(outcome.result, Err(DefectusPossessionis::Abrogata));
        assert!(entries(&log).is_empty());
    }

    #[test]
    fn dropping_the_owner_runs_sync_destructors_but_not_async_releases() {
        struct Tracked(Rc<RefCell<Vec<&'static str>>>);
        impl Drop for Tracked {
            fn drop(&mut self) {
                self.0.borrow_mut().push("sync drop");
            }
        }
        let events = Rc::new(RefCell::new(Vec::new()));
        let (acq, rel) = (Rc::clone(&events), Rc::clone(&events));
        let resource = possessio(
            async move || Ok::<_, ()>(Tracked(acq)),
            async move |_t: Tracked| {
                rel.borrow_mut().push("async release");
                Ok(())
            },
        );
        let mut owner = Box::pin(scoped(resource, async |_| {
            core::future::pending::<()>().await;
            Ok(())
        }));
        let mut cx = Context::from_waker(Waker::noop());
        assert!(owner.as_mut().poll(&mut cx).is_pending());
        drop(owner);
        assert_eq!(*events.borrow(), ["sync drop"]);
    }

    #[test]
    fn non_clone_local_resources_are_borrowed_mutably_across_awaits() {
        // Neither Clone nor Send: a local scope needs neither.
        struct Ledger {
            entries: Vec<u32>,
            _local: Rc<()>,
        }
        let resource = possessio(
            async || {
                Ok::<_, ()>(Ledger {
                    entries: vec![],
                    _local: Rc::new(()),
                })
            },
            async |ledger: Ledger| {
                assert_eq!(ledger.entries, [1, 2]);
                Ok(())
            },
        );
        let outcome = block_on(scoped(resource, async |ledger| {
            ledger.entries.push(1);
            Yield(2).await;
            ledger.entries.push(2);
            Ok(ledger.entries.len())
        }));
        assert_eq!(outcome.result, Ok(2));
        assert!(outcome.is_clean());
    }
}
