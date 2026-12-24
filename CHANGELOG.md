# Changelog

All notable changes to OrdoFP are documented in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/), and the project adheres to
[Semantic Versioning](https://semver.org/) with the usual 0.x caveats.

## [Unreleased]

### Added

- GitHub Actions CI workflow that runs `cargo run -p xtask -- all` (format,
  Clippy `-D warnings`, workspace tests, rustdoc, stable cross-check,
  `cargo-deny`, wasm32, and the feature matrix) on pull requests and `main`,
  and tests the workspace on MSRV 1.97 and current stable.

## [0.3.0] - 2026-12-24

### Breaking (0.3.0: ordofp, ordofp_core)

- Removed the six unimplemented panic-stub functions from `nexus::effect`
  (and their re-exports from `nexus`): `get`, `put`, `modify`, `ask`, `asks`,
  and `err`. Each previously called `cold_panic!` unconditionally when forced.
  Use `nexus::nucleus` (executable one-shot effect kernel) or the specialized
  `StatefulComputation`, `ReaderComputation`, and `ErrorComputation` types in
  `nexus::effects`.

### Added

- `optics::AspectusTotalis` (English `TotalLens`): one contract for a total
  lens and every composition of total lenses. `Aspectus`, `ComposedAspectus`
  and shared references implement it; `.then(inner)` returns an
  `AspectusCompositus` (`ComposedTotalLens`) that implements it again, so
  `modify_option` / `modify_result` / `modify_validated` and further
  composition survive at any depth. Composite updates run through the outer
  lens's own modifier, so each level reads its focus once however the chain is
  nested, and a failed callback runs no setter. Tests check `GetSet`, `SetGet`,
  `SetSet` and associativity at depths one to four. Prisms, affine traversals
  and traversals keep their own types and laws.
- `async_core::bounded`: bounded concurrent traversal inside one task, with a
  `NonZeroUsize` limit and no spawning, runtime or `Send + 'static`
  requirement. `traverse_bounded` returns outputs in input order;
  `validate_bounded` evaluates every input and returns every error in input
  order; `try_traverse_bounded` stops admitting input at the first observed
  failure, drops the remaining in-flight futures and returns
  `ErrorCumIndice { index, error }` (`IndexedError`); and
  `completion_order_bounded` is a `Stream` of `(input index, output)` in
  completion order. Inputs are admitted lazily, so an unbounded iterator is
  fine when the consumer stops early. Built on `futures-core` only, with no
  new dependency and no `unsafe`. Each admitted future is boxed once and a
  wake polls every live future (at most `limit`). Tests check the in-flight
  bound, ordering, provenance, cancellation of in-flight work, and real
  tokio timer overlap on a multi-threaded runtime.
- `async_core::scope`: owned resource scopes, the replacement for `ResAsync`,
  whose use callback consumes the resource and so never runs its release.
  `possessio(acquire, release)` (`ScopedResource`) describes a resource;
  `.zip` composes descriptions; `scoped(resources, async |res| ..)` acquires
  in order, lends `&mut` to an `AsyncFnOnce` use, then awaits every release
  in reverse order. A later acquisition failure releases the earlier ones; a
  failing release does not stop the others; and release errors are returned
  in `ExitusPossessionis::cleanup` (`ScopeOutcome`) beside the original
  result, never in place of it. `scoped_cancellable` stops the use on a
  `TesseraAbrogationis` and the still-running owner drains. Descriptions are
  unboxed generic values, so `Send` follows the concrete types and local
  `!Send` scopes need no `'static`. `possessio_boxed` (`BoxedResource`) is
  the explicit erasure boundary for helpers that must return a spawnable
  description, because stable Rust cannot state `Send` futures on an opaque
  `impl Possidere`. Dropping the owner future runs synchronous destructors
  only; Rust has no async destructor, and the module documents this.
- `pfds`: consuming persistent updates now reuse uniquely owned nodes. Every
  recursive edit in `Seq` and `OrdMap` goes through `Arc::make_mut`: a node
  the collection owns alone is edited in place, and a node shared with a
  retained snapshot is path-copied first, so snapshots never change.
  Rotations move unique children instead of cloning them. New consuming
  operations: `Seq::adjust`, `OrdMap::insert_owned`, `OrdMap::remove_owned`
  (which moves the value out) and `OrdMap::adjust`. `OrdMap::remove` of an
  absent key now shares the tree instead of copying a path. Measured element
  clones: 10k `Seq::push_back` on an unshared sequence went from 133,603 to
  0, 5k `pop_front` from 59,291 to 0, and 10k `OrdMap::insert(&self)` from
  267,206 to 247,234. In one paired release-mode run on one machine (both
  orders, 256-byte elements), 200k `push_back` plus 100k `pop_front` took
  131–168 ms against 307–376 ms before. Tests check zero clones when
  unshared, O(log n) clones when shared, and model equivalence with
  snapshots with AVL invariants. `OrdSet` now also routes `insert` and `remove`
  through `Arc::make_mut` / `Arc::unwrap_or_clone` and adds `insert_owned` and
  `remove_owned`; removing an absent element shares the original root `Arc`.
  The other PFDS structures are unchanged.
- `plan` feature (preview): `Consilium` (`Plan`), inspectable programs built
  from selective functors. A plan declares first-order requests (`Petitio`)
  as data. `analyze()` takes `&self`, has no handlers, and lists every
  possible operation, marking each `Certa` or `Contingens` with the
  operations that decide it. `run` / `run_traced` perform only the selected
  branches through caller-supplied `Responsor` handlers, so the same plan
  runs under real and in-memory interpreters. It offers `pure`, `perform`,
  `map`, `zip`, `map2`, `then`, `all`, `select`, `branch`, `if_then_else`
  and `when`, and deliberately no `flat_map`. Tests check the selective
  identity, distributivity and associativity laws, and that `branch` agrees
  with its `select` definition, comparing results and operation traces. The
  `plan_account` example validates business accounts against a file-backed
  registry and an in-memory one.
- `nexus::nucleus` (feature `nexus`): an executable one-shot effect kernel.
  A `Programma` (`Program`) over an `HList` row of effects is a value or one
  request with one continuation. Each handler (`Tractator`, `KernelHandler`)
  removes its effect from the row, and `run` exists only for the empty row,
  so a missing handler does not compile. Continuations (`Resumptio`,
  `Resume`) are consumed when resumed, so resuming twice does not compile.
  Both cases are covered by compile-fail doctests that check the error
  code, and double resumption inside a handler also has a trybuild case.
  Built-in `Status`, `Lector`, `Scriptor` and `Erratum` (State, Reader,
  Writer, Error) take a tag type, so two states of the same Rust type are
  distinct requirements. User-defined effects implement `Effectus`.
  Tests check:
  - state/error ordering in both handler orders against a direct reference
    model (property test);
  - non-`Clone` state and environments, and borrowed captures;
  - that an error drops its continuation without running it;
  - a 200k-step right-nested loop on a 256 KiB stack.
  The `nexus_kv` example runs one transfer program under file-backed and
  in-memory handlers and compares results, traces and stored data. This is a
  boxed reference interpreter: programs are `!Send`, eagerly built
  left-nested `and_then` chains are not stack-safe, and the optimized
  transport comparison is still open. The older generic `nexus::effect`
  operations still contain panic stubs.
- The `plan_account`, `nexus_kv`, and `batch_importer` examples set
  `test = true`, so their tests run in the workspace test step.
- Added `examples/batch_importer.rs`, combining accumulating `Validated`
  field errors, checked `TryFrom` domain reconstruction, composed
  `AspectusTotalis` lens updates, ownership-aware `OrdMap`/`OrdSet` updates
  with an immutable snapshot, and an explicit persistence `Sink` trait.

### Fixed

- Composed resources no longer leak on a panic. `async_core::res::{zip_res,
  zip_all_res}` and `linear::Res::zip` acquired every member inside one closure
  before the cleanup guard existed, so a panicking later acquire dropped the
  earlier members without running their release; a panicking member release
  also skipped the remaining releases. Each member is now guarded the moment it
  is acquired, every release runs, and the panic propagates afterwards.
- `linear::Res::zip` releases in reverse acquisition order, matching
  `zip_res`; it previously released the first resource first.
- `mutare` / `fmap` now document that a panic inside the by-value transform or
  inverse consumes the resource, so its release cannot run.

## [0.2.0] - 2026-11-11

### Breaking (0.2.0: ordofp, ordofp_core, ordofp_laws)

- `Probatum::Invalid` now holds `NonEmptyErrors<E>` (Latin `ErroresNonVacui`), a
  private wrapper over the existing error buffer (Vec, or `[E; 4]` SmallVec under
  `Probatum-smallvec`), so an invalid result always carries at least one error.
- `Probatum::invalid_many` returns `Result<Probatum<E, A>, EmptyErrors>` and
  rejects an empty iterator instead of building `Invalid([])`.
- `Probatum::into_result` returns `Err(NonEmptyErrors<E>)`.
- Deserializing `{"Invalid":[]}` is rejected; nonempty payloads keep the flat
  array wire shape and error order.
- Migration notes: `docs/design/nonempty-validation-migration.md`.


### Added

- Typed located validation diagnostics (`Locatus<E>`/`Located<E>`) with
  owned, field/index-aware paths, consuming prefix helpers, typed payloads,
  and feature-gated serde round-trips. The checked-domain example uses this
  real core type rather than an example-only error wrapper.
- `Probatum::try_construct` finishes independent validation, then runs a
  `TryFrom` domain constructor once, only on `Valid`; earlier errors are kept
  in order. The `checked_optic_update` example edits a plain DTO through a
  composed lens and publishes the domain value only through `TryFrom`.
- Composed lenses now expose `modify_option`, `modify_result` and
  `modify_validated`, with a runnable `composed_validation` example.


- `xtask fuzz-scope` fails when the fuzz targets on disk, the set `fuzz-smoke`
  executes, the `[[bin]]` entries in `fuzz/Cargo.toml`, and the fuzz bullet in
  `SECURITY.md` stop agreeing: a target added and never run, or renamed while the
  smoke list keeps the old name, now fails the gate on the change that introduces
  it. The targets and the surface each one exercises live in a single
  `FUZZ_TARGETS` table instead of an inline array.

### Changed

- Inherent Probatum maps and their lifting aliases accept consuming `FnOnce`
  callbacks. `Seq::map` no longer requires Clone input or output values.
- Deprecated the wrapper-shaped trait sequencing defaults; use the free
  `sequence_option` / `sequence_result` helpers or owned traversal with identity.
- Clarified sequential async traversal, missing ResAsync release, cancellation
  limits, generic Nexus panic stubs and metadata-only assertion markers.
  These limitations remain; no concurrency or effect-kernel redesign is claimed.
- Reconciled policies and axioms with the actual local-only xtask verification.
- Aligned the macro parser dependency with syn 3 used by current derives,
  removing the duplicate-major strict-Clippy baseline failure.


- `xtask gate` runs `fuzz-scope` alongside `miri-scope`. Both are filesystem
  scans costing milliseconds, so they stay per-commit while the runs they guard
  (`miri`, `fuzz-smoke`) stay in the weekly `deep`.
- `miri-scope` derives the modules it scans from `[workspace] members` instead
  of a hand-written list of four directories. The list is what let `laws/src`
  sit unscanned while the guard reported green, and it would have missed the
  next crate the same way: the scan now also covers `macros/src` and the fuzz
  targets, and fails loudly if the member list cannot be read. The single
  whole-crate exemption (`xtask`) is verified on every run to still be
  `publish = false`, so an exemption cannot loosen into a claim about a crate
  that ships.
- `xtask miri` also interprets the `ordofp_laws` async law suites, whose
  hand-rolled `block_on` holds the only two `unsafe` constructs in that crate.
  `miri-scope` could not see them: it scanned neither `laws/src` nor any filter
  reaching it, so the code sat outside the coverage surface the guard claims to
  keep whole. The scan now includes `laws/src` and the new
  `MIRI_LAWS_FILTERS` names both modules, which adds ~7s (35 tests) to the
  weekly `deep`.

### Fixed

- Apply `ap_left` / `ap_right` for Option, Result, Vec and Probatum now observe
  both operands, preserve left-priority Result failures, accumulate validation
  errors left to right, and preserve Vec Cartesian multiplicity and order.
  Public signatures are unchanged. Vec `ap_right` may allocate temporary
  whole-vector clones; the generic fallback remains limited for other instances.
- Typed three zero-length arena test expectations to resolve ambiguous
  comparisons introduced by current serde_json implementations.


- `SECURITY.md` no longer overstates dynamic coverage. It claimed Miri and the
  fuzz smoke both ran "over" the arena, pfds, and async internals; in fact no
  fuzz target reaches an `unsafe`-bearing module — they are oracle checks over
  safe API surface (pfds against `VecDeque`, round-trips, law properties) — and
  `pfds` and the async internals hold no `unsafe` at all. The triage note now
  names the surfaces each check actually covers and points at the two scope
  guards that keep the claim true.
- The published tarball no longer carries `.jules`; `[package] exclude` in the
  root manifest now lists it alongside `docs`, `scripts`, `tests`, `benches`,
  `.cargo`, and `.github`.

## [0.1.3] - 2026-09-15

Patch release of `ordofp_core`, `ordofp` and `ordofp_bayes`. `ordofp_macros` and
`ordofp_laws` are unchanged and stay at 0.1.2.

### Added

- HList sequencing: `HListSequenceOption`, `HListSequenceResult` and
  `HListSequenceValidated` turn an HList of `Option` / `Result` / `Probatum`
  into the effect over an HList, with a `Nihil` base case and a `Coniunctio`
  inductive step.
- Fallible lens modifiers: `Lens::modify_option`, `modify_result` and
  `modify_validated` thread a failing modifier through a lens without
  discarding the effect.
- `Probatum::map` and `Probatum::map_err`, an `IntoValidated` conversion from
  `Result`, an `IteratorValidateExt` iterator extension, and a
  `Validated<E, A>` alias. The facade re-exports all of these.
- `xtask matrix`, which builds the isolated and additive feature sets that
  guard feature orthogonality, and joins `xtask all`.

### Changed

- `xtask miri` now interprets every `unsafe`-bearing module instead of only
  `arena` on default features. The previous scope reached 14 of the crate's 109
  `unsafe` constructs: the test-name filter excluded most modules, the missing
  `--all-features` meant `nexus::effects::region` and `par::*` were never
  compiled (`cargo test -- region --list` returns 0 tests on default features
  and 19 with `--all-features`), and `-p ordofp_core` excluded `ordofp_bayes`
  entirely — whose `inference.rs` holds the densest `unsafe` in the repo.
  Filters are module paths rather than bare module names, which keeps the run
  at 114 interpreted tests instead of 494 for identical coverage.
- New `xtask miri-scope` fails when a file containing `unsafe` sits outside
  every Miri filter, so the gate's scope can no longer drift away from the
  code the way `-- arena` did. It is a filesystem scan costing milliseconds, so
  it runs in `gate` (per-commit) while the interpretation stays in `deep`
  (weekly). Paths whose coverage a name match cannot express — `ordofp_bayes`,
  and the wgpu backend Miri cannot reach at all — are listed explicitly with
  their reason instead of being silently absent.

### Fixed

- `cargo clippy -D warnings` passes from a cold cache again. 42 lint failures had
  accumulated behind incremental-build caching, so `xtask gate` reported green
  without recompiling the affected targets: 11 integration tests lacked the
  crate-level docs `missing_docs` requires, `test_structs` and
  `laws::fixpoint_laws` exposed `pub` items from private modules, and the
  `ffi_bedrock` test module tripped `unreachable_pub` on the `pub` items its
  `#[macro_export]` macros emit for downstream expansion.
- `xtask semver` no longer fails on a false positive. `Continuatio<A, B, M>` is a
  typestate whose `Semel`/`Affinis` impls take `resume(self)` while `Pluries`
  takes `resume(&self)`; cargo-semver-checks 0.50 collapses the three inherent
  impls and reports a receiver change. It fires against a byte-identical
  baseline — reproducible by running it at the 0.1.2 release commit against
  0.1.2 itself — so the lint is allowed in `core/Cargo.toml` with that rationale.
- The full `ordofp_bayes` suite runs under Miri in ~9s instead of exceeding 35
  minutes. Its three heavy statistical tests (100k-draw moment checks, a
  3000-step MCMC chain) are `#[cfg_attr(miri, ignore)]`: they exercise no
  `unsafe`, and shrinking their samples instead would widen estimator noise past
  the tolerances they exist to assert. Native runs are unchanged.
- `Arena::alloc_layout` and `SyncArena::alloc_layout` now use `checked_add` when
  computing the bump-pointer end. The preceding `new_ptr <= end` guard could not
  rule out wrap-around as its `SAFETY` comment claimed — a wrapped sum is small
  enough to pass the guard while pointing outside the chunk. Reachable on 32-bit
  targets; the `SAFETY` comments have been corrected.
- `Simd4f32`/`Simd8f32` `store`, and `Simd8f32::load`, now document that they
  panic on a short slice, matching `Simd4f32::load`. Behaviour is unchanged;
  `store_partial`/`load_partial` remain the non-panicking forms.

### Removed

- The six hand-written `unsafe impl Send`/`Sync` blocks on the internal spin-lock
  guards in `metrics::registry` and `tracing::collector`. Each guard is
  `{ lock: &'a Lock<T>, _marker: PhantomData<T> }`, which auto-derives to exactly
  `T: Send + Sync`; the manual impls only loosened that bound.

## [0.1.2] - 2026-08-28

### Changed

- `Probatum::collect` now unswitches the valid/invalid loops. The all-valid
  path no longer branches on error state per item. The first `Invalid` drops
  the collected values immediately, then a second loop accumulates remaining
  errors. Sequence error-accumulation semantics are unchanged.

## [0.1.1] - 2026-08-11

### Added

- Public maintenance playbook at `docs/maintenance.md` documenting cadence for
  dependency/toolchain drift checks, stability signaling, and release hygiene.
- Maintenance-focused issue template (`.github/ISSUE_TEMPLATE/maintenance.md`)
  for dependency/toolchain/security/release upkeep work.
- `xtask maint` local maintenance sweep command (dependency drift dry-run +
  local gate + semver check).

### Changed

- Documentation index now links the maintenance playbook from `docs/README.md`.
- `CONTRIBUTING.md` now references the maintenance playbook for maintainers.
- Maintenance playbook now explicitly codifies local-only CI via `xtask` (no
  GitHub Actions).
- Parallel effect execution engine (`ordofp_core::nexus::optim::parallel`) now uses a real optional Rayon backend for
  `par_map`, `par_map_with`, `par_traverse`, `par_traverse_with`,
  `par_fold`, `par_chunks`, and `ParallelBuilder::map`; non-`rayon` builds
  keep sequential behavior.
- Feature-flag docs now include public maturity labels (Mature / Advanced
  opt-in / Experimental).
- Toolchain/MSRV wording is now explicit: MSRV is pinned per release and may
  be raised in minor releases.

## [0.1.0] - Initial public release

First release on crates.io. OrdoFP began as a fork of
[frunk](https://github.com/lloydmeta/frunk) (see `THIRD_PARTY_NOTICES.md` for
lineage and attribution) and was developed privately before this release;
`docs/migration.md` explains the internal 2.x → 0.1.0 version reset.

### Workspace

- `ordofp` — facade crate re-exporting the default surface (`std`, `derives`,
  `proc-macros`, `Probatum`).
- `ordofp_core` — the library proper: data structures, type classes, optics,
  effects, async, parallel execution.
- `ordofp_macros` — derive (`Universalis`, `NominataUniversalis`) and
  procedural (`path!`, `path_type!`) macro support.
- `ordofp_laws` — property-based law checking (Functor/Monad/algebraic laws)
  for OrdoFP instances and your own.
- `ordofp_bayes` — standalone probabilistic-programming crate (SMC,
  Metropolis-Hastings, importance sampling).

### Highlights

- **Data structures**: HList (`Coniunctio`), coproducts (`Disiunctio`),
  `NonEmpty`, `Zipper`, persistent collections (`pfds`).
- **Type classes**: GAT-based Functor / Applicatio / Monad / Compositio /
  Unitas hierarchy, Semigroup/Monoid, Traversable.
- **Optics**: lenses, prisms, isos, traversals, affine + indexed optics,
  profunctor encoding, zero-clone `AspectusRef` composition.
- **Generic programming**: `Universalis` / `NominataUniversalis`
  struct↔HList conversion, sculpting, `Transfigurator`.
- **Effects & async**: `Flumen` streams with optional fusion, `Fibra`
  structured concurrency, row-typed effects (`nexus`), CPS monad
  transformers, tokio/smol runtime integrations.
- **Parallelism**: `ParFlumen` with scalar/rayon/wgpu backends (feature
  gated), SIMD helpers.
- **Validation**: `Probatum` accumulating validation with a spill-free inline
  error buffer.

All non-default functionality is feature-gated and additive; see
`docs/FEATURE_FLAGS.md` for the canonical matrix.

Builds on **stable Rust** (MSRV 1.97). The opt-in `nightly` feature enables
unstable-Rust acceleration (branch-prediction hints, `portable_simd`-backed
f32 kernels) with identical semantics.

Dependency posture: the default build has zero runtime dependencies (only
the compile-time proc-macro stack); serde/tokio/smol/rayon/wgpu integrations
are strictly opt-in. `ordofp_bayes` depends only on `rand` (Normal and
Exp(1) sampling are implemented in-crate), and `ordofp_laws` pulls
`quickcheck` without its logging stack.

## Versioning Policy

- **MAJOR**: Breaking API changes
- **MINOR**: New features, MSRV bumps, deprecations
- **PATCH**: Bug fixes, documentation improvements

## Toolchain Policy

OrdoFP builds on stable Rust. The MSRV (`rust-version` in each manifest) is
pinned per release and may be bumped in minor releases to stay near current
stable Rust. The optional `nightly` cargo feature enables unstable-Rust
acceleration (branch-prediction hints, `portable_simd` kernels) with
identical semantics; the pinned nightly in `rust-toolchain.toml` is the
repo's development toolchain, not a user requirement.
