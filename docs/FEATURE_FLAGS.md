# Feature Flags Matrix

Canonical matrix of all OrdoFP feature flags, their dependencies, and defaults
(source of truth: `[features]` in the root `Cargo.toml`). All features are
additive — any combination is valid.

| Feature | Description | Pulls in | Default | Maturity |
|---------|-------------|----------|---------|----------|
| `std` | Standard library support | `alloc` | ✅ | Mature |
| `alloc` | Heap allocation support | — | ✅ (via `std`) | Mature |
| `derives` | Custom derives (`Universalis`, `NominataUniversalis`) | — | ✅ | Mature |
| `proc-macros` | Additional proc-macro tooling | — | ✅ | Mature |
| `Probatum` | Validation API surface | — | ✅ | Mature |
| `Probatum-smallvec` | `Probatum` invalid storage via `smallvec` | `Probatum` | ❌ | Mature |
| `nightly` | Unstable-Rust acceleration (branch-prediction hints; `portable_simd` f32 kernels with `par`). Requires a nightly toolchain; identical semantics, better codegen. | — | ❌ | Advanced (opt-in) |
| `serde` | Serde serialization support | `alloc` | ❌ | Mature |
| `async` | Core async traits and `Futurus`; see lifecycle limits below | `std`, `quantitative` | ❌ | Mixed (see below) |
| `tokio` | Tokio runtime integration | `async` | ❌ | Mature |
| `smol` | smol runtime integration (successor to the discontinued async-std) | `async` | ❌ | Mature |
| `async-std` | Back-compat alias for the discontinued async-std runtime (RUSTSEC-2025-0052); selects `smol`. Never gated on directly. | `smol` | ❌ | Compatibility |
| `fusion` | Stream fusion (`FlumenFusus`) | `async` | ❌ | Mature |
| `linear` | Linear types and resource management | `alloc` | ❌ | Mature |
| `par` | ParFlumen data-parallel IR | `alloc` | ❌ | Mature |
| `rayon` | Rayon CPU backend | `par` | ❌ | Mature |
| `gpu-wgpu` | wgpu GPU backend | `par` | ❌ | Advanced (opt-in) |
| `gpu-buffer-pool` | Buffer reuse optimization | `par`, `gpu-wgpu` | ❌ | Advanced (opt-in) |
| `transformers-cps` | CPS (Church-encoded) transformers | `alloc` | ❌ | Mature |
| `nexus` | Executable one-shot effect kernel (`nexus::nucleus`), specialized computations, older generic scaffolding | `alloc` | ❌ | Experimental |
| `plan` | Inspectable selective plans (`Consilium`): a non-executing analyzer and a handler-driven executor | `alloc` | ❌ | Preview |
| `alloc-mimalloc` | Opt-in mimalloc for this repo's own perf-driver binaries (`e2e_workload`); the library never sets a global allocator. | — | ❌ | Maintainer/perf tooling |
| `dependent` | Dependent-type experiments. Off by default; no downstream consumers. | — | ❌ | Experimental |
| `quantitative` | Multiplicity markers. Enabled transitively by `async` (effects subsystem uses it). | — | ❌ | Experimental |
| `rows` | Row-polymorphism experiments. Off by default. | — | ❌ | Experimental |
| `distributed` | Distributed-effect scaffolding. Off by default. | — | ❌ | Experimental |
| `supervision` | Supervision-tree scaffolding. Off by default. | — | ❌ | Experimental |
| `ffi` | FFI wrapper toolkit (`ffi_bedrock`). Off by default; no callers. | — | ❌ | Experimental |

Maturity labels are public guidance:
- **Mature**: production-ready within normal 0.x semver caveats.
- **Mixed**: working APIs alongside the explicit execution and lifecycle limits below.
- **Advanced (opt-in)**: stable APIs with heavier platform/perf constraints.
- **Experimental**: roadmap/research surface, off-by-default.
- **Preview**: a small, tested surface whose API may still change before it is promoted.

## Async and Nexus maturity boundaries

`async` includes working future/stream wrappers, but the feature label is not
an async cleanup guarantee. `TraversableAsyncParallel::traverse_async_par` for
Vec awaits sequentially; `async_core::bounded` provides concurrent traversal
inside one task with an explicit `NonZeroUsize` limit. `ResAsync` stores but
never invokes its release callback; `async_core::scope` is the owned-scope
replacement that awaits every release on success, use failure, partial
acquisition and cooperative cancellation. `bracket_async` releases on ordinary
completion only; dropping or panicking while polling can skip release. Fiber
finalizers can also be skipped by cancellation. Dropping a future does not
execute asynchronous cleanup, scopes included.
See [the async guide](async.md#execution-and-cleanup-limits).

`nexus` remains experimental. `nexus::nucleus` is the executable general
path: programs over an `HList` row of effects, one handler per effect, `run`
only once the row is empty, and one-shot continuations; a missing handler or a
double resumption does not compile. Built-in State, Reader, Writer and Error
effects are identified by tag types, so two states of the same Rust type stay
distinct. It is a boxed reference interpreter: programs are `!Send`,
right-nested loops run in constant stack, eagerly built left-nested `and_then`
chains do not, and no optimized transport has been selected. Specialized
state, reader and error computations are executable; the older generic
operations in `nexus::effect` include panic stubs. Rows track operations made
through the API, and `optim::purity::Assert*` markers do not check their
associated booleans or prove callback purity/termination.
See [the effects guide](guide.md#effects-system).

`plan` is a preview. Its analysis is complete by construction for the
first-order requests a plan declares, reports conditional operations as
possible rather than certain, and never performs an operation. Closures given
to `map` and `select` stay opaque, and analysis is metadata, not a sandbox.

## Recommended Feature Sets

```toml
# Minimal
features = ["alloc"]

# Standard
features = ["std", "alloc", "serde"]

# Async
features = ["std", "alloc", "async", "tokio", "fusion"]

# Parallel computing
features = ["std", "alloc", "par", "rayon", "gpu-wgpu"]

# Full feature set
features = [
    "std", "alloc", "serde",
    "async", "tokio", "fusion",
    "linear",
    "par", "rayon", "gpu-wgpu", "gpu-buffer-pool",
    "transformers-cps", "nexus", "plan",
    "alloc-mimalloc",
    "dependent", "quantitative", "rows", "distributed", "supervision", "ffi",
]
```
