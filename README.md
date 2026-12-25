<div align="center">

```text
╔═══╤═══════════════════════════════════════════════════════════════════════╤═══╗
║ ╭─┴─◈──  λ · S C H O L A S T I C   F U N C T I O N A L   R U S T · λ  ──◈─┴─╮ ║
╟─┤ ░▒▓█▓▒░═══════════════════════════════════════════════════════════░▒▓█▓▒░ ├─╢
║ ║                                                                           ║ ║
║ ║         ██████╗  ██████╗  ██████╗   ██████╗     ███████╗ ██████╗          ║ ║
║ ║        ██╔═══██╗ ██╔══██╗ ██╔══██╗ ██╔═══██╗    ██╔════╝ ██╔══██╗         ║ ║
║ ║        ██║   ██║ ██████╔╝ ██║  ██║ ██║   ██║    █████╗   ██████╔╝         ║ ║
║ ║        ██║   ██║ ██╔══██╗ ██║  ██║ ██║   ██║    ██╔══╝   ██╔═══╝          ║ ║
║ ║        ╚██████╔╝ ██║  ██║ ██████╔╝ ╚██████╔╝    ██║      ██║              ║ ║
║ ║         ╚═════╝  ╚═╝  ╚═╝ ╚═════╝   ╚═════╝     ╚═╝      ╚═╝              ║ ║
║ ║                                                                           ║ ║
║ ║    ─────────◈  ∀ A, B.  F<A> ──→ F<B>  ·  Stable Rust GATs  ◈─────────    ║ ║
║ ║                                                                           ║ ║
╟─┤ ░▒▓█▓▒░═══════════════════════════════════════════════════════════░▒▓█▓▒░ ├─╢
║ ╰─┬───  Probatum · Aspectus · Coniunctio · OrdMap · Nexus · Consilium  ───┬─╯ ║
╚═══╧═══════════════════════════════════════════════════════════════════════╧═══╝
```

**Typed, composable functional programming for stable Rust.**

[![crates.io](https://img.shields.io/crates/v/ordofp.svg)](https://crates.io/crates/ordofp)
[![docs.rs](https://img.shields.io/docsrs/ordofp)](https://docs.rs/ordofp)
[![CI](https://github.com/ordokr/ordofp/actions/workflows/ci.yml/badge.svg)](https://github.com/ordokr/ordofp/actions/workflows/ci.yml)
[![License: Apache-2.0](https://img.shields.io/badge/License-Apache--2.0-blue.svg)](LICENSE)
[![Rust: 1.97+](https://img.shields.io/badge/rust-1.97%2B-blue.svg)](https://www.rust-lang.org)
[![Default deps: 0 runtime](https://img.shields.io/badge/runtime%20deps-0%20default-brightgreen.svg)](docs/FEATURE_FLAGS.md)

[Quick Start](#quick-start) · [Why OrdoFP?](#why-ordofp) · [Toolkit](#what-you-get) · [Examples](#see-it-in-action) · [Feature Flags](#feature-flags) · [Docs](#documentation)

</div>

---

OrdoFP brings the classic functional toolkit (**type classes, optics, accumulating validation, HLists, persistent collections, and explicit effects**) into **one coherent crate** built on Generic Associated Types (GATs) for **stable Rust**. No nightly required, and **zero runtime dependencies** in the default build.

## Why OrdoFP?

Rust has a powerful type system, but it lacks higher-kinded types—so functional building blocks usually end up scattered across dozens of small, incompatible crates. OrdoFP gives you one cohesive set of parts that keep their guarantees when you combine them.

| Without OrdoFP | With OrdoFP | Benefit |
| :--- | :--- | :--- |
| Validation stops at the **first** error (`Result`) | `Validated` / `Probatum` accumulates **every** error, guaranteed non-empty (`NonEmptyErrors<E>`) | Show users all invalid fields in one pass |
| Deeply nested struct updates are verbose and error-prone | `AspectusTotalis` (`TotalLens`) composes to **any depth** with fallible modifiers | Failed updates leave the original source untouched |
| Cloning persistent trees wastes memory in tight loops | `Seq`, `OrdMap`, and `OrdSet` use `Arc::make_mut` on consuming updates (`insert_owned`, `remove_owned`) | **Zero element clones** when unshared; immutable snapshots when shared |
| Unhandled effects & panics leak through ad-hoc callbacks | `nexus::nucleus` tracks effects in an `HList` row with one-shot continuations | Missing handlers & double resumes are **compile errors** |
| "Parallel" async loops either blow up memory or serialize | `async_core::bounded` polls up to a `NonZeroUsize` limit inside **one task** | Predictable concurrency without spawning per item |
| Async cleanup gets skipped on errors or cancellation | `async_core::scope` owns acquisition and awaits **every** release in reverse order | Cleanup errors are preserved alongside the original result |

## How the pieces fit together

```mermaid
flowchart LR
    A["Raw Input"] --> B["Validated / Probatum<br/>(collect every error)"]
    B --> C["Checked Domain Type<br/>(TryFrom invariants)"]
    C --> D["Composed Optics<br/>(AspectusTotalis::then)"]
    D --> E["Persistent State<br/>(Seq · OrdMap · OrdSet)"]
    E --> F["Explicit Effects & Async<br/>(nucleus · plan · scope · bounded)"]
```

Every stage keeps its guarantees independently—and composes cleanly with the next. See the full end-to-end walkthrough in [examples/batch_importer.rs](examples/batch_importer.rs).

## What you get

Every Latin name from Scholastic philosophy has a matching standard English alias in the [Vernacular API](core/src/vernacular/mod.rs) and a full mapping in the [Glossarium](docs/glossary.md).

| Area | Latin / English API | What it gives you | Default build? |
| :--- | :--- | :--- | :---: |
| **Type Classes** | `Functor`, `Applicatio`, `Monad`, `Compositio`, `Unitas` | Lawful GAT-based abstractions over `Option`, `Result`, `Vec`, and more | Yes |
| **Validation** | `Probatum` / `Validated` | Accumulating validation with `NonEmptyErrors<E>` (rejects empty `Invalid` even via `serde`) | Yes |
| **Data Structures** | `Coniunctio` (`HList`), `Disiunctio`, `NonEmpty`, `Zipper` | Typed heterogeneous lists, arbitrary sum types, non-empty lists, and cursors | Yes |
| **Persistent Collections** | `Seq`, `OrdMap`, `OrdSet`, `Stack`, `Queue`, `Deque` | Structural sharing with O(log n) edits and in-place reuse when uniquely owned | Yes |
| **Optics** | `Aspectus` (`Lens`), `AspectusTotalis`, `Divisio` (`Prism`), `Aequivalentia` (`Iso`), `Iteratio` (`Traversal`) | Arbitrary-depth composable optics with fallible updates and profunctor encoding | Yes |
| **Generic Programming** | `Universalis` / `NominataUniversalis` | Automatic derive-based conversion between structs and `HList`s | Yes |
| **Law Checking** | `ordofp_laws` (companion crate) | Property-based QuickCheck suites across 15 families of algebraic laws | Dev/test |
| **Async & Resources** | `async_core::{bounded, scope}`, `Flumen`, `Fibra` | Bounded in-task concurrency, owned async cleanup scopes, streams, and structured concurrency | `async` |
| **Parallelism** | `ParFlumen`, `rayon`, `gpu-wgpu` | Data-parallel pipelines with optional CPU/GPU backends | `par` |
| **Effects & Plans** | `nexus::nucleus`, `plan` (`Consilium`) | One-shot effect kernel over `HList` rows; inspectable selective plans (`analyze()` before `run()`) | `nexus` / `plan` |

## Quick start

Add OrdoFP to your `Cargo.toml`:

```toml
[dependencies]
ordofp = "0.3"
```

```rust
use ordofp::hlist;
use ordofp::monoid::combine_all;
use ordofp::prelude::*;

fn main() {
    // Monadic chaining
    let result = Some(10)
        .flat_map(|x| if x > 5 { Some(x * 2) } else { None })
        .map(|x| x + 1);
    assert_eq!(result, Some(21));

    // Monoidal combination
    let values = vec![Some(1), Some(3)];
    assert_eq!(combine_all(&values), Some(4));

    // Heterogeneous list (HList)
    let h = hlist![1, "hello", true];
    let (head, _tail) = h.pop();
    assert_eq!(head, 1);
}
```

Turn on opt-in subsystems only when you need them:

```toml
[dependencies]
ordofp = { version = "0.3", features = ["derives", "linear", "async", "par", "rayon"] }
```

## See it in action

### 1. Collect every error at once (`Validated`)

Instead of failing on the first bad field, `Validated::map3` accumulates every failure into a guaranteed non-empty list:

```rust
use ordofp::vernacular::Validated;

fn parse_port(s: &str) -> Validated<&'static str, u16> {
    s.parse().map_or_else(|_| Validated::invalid("bad port"), Validated::valid)
}

fn parse_host(s: &str) -> Validated<&'static str, &str> {
    if s.is_empty() { Validated::invalid("empty host") } else { Validated::valid(s) }
}

let cfg = parse_host("").map2(parse_port("nope"), |host, port| (host, port));
// Validated::Invalid(["empty host", "bad port"]) — every error preserved!
```

### 2. Run the runnable examples

```bash
# End-to-end batch importer: Validated + TryFrom + AspectusTotalis + OrdMap/OrdSet
cargo run --example batch_importer --features Probatum

# Inspectable selective plan: analyze() without running, then run under real or in-memory handlers
cargo run --example plan_account --features plan

# One-shot effect kernel over HList rows with file-backed and in-memory handlers
cargo run --example nexus_kv --features nexus
```

Explore the rest of the examples in [`examples/`](examples/), starting with [00_getting_started.rs](examples/00_getting_started.rs).

## Feature flags

The default features are **`std`**, **`derives`**, **`proc-macros`**, and **`Probatum`**. All other features are opt-in and additive:

| Feature | What it enables | Adds runtime deps? |
| :--- | :--- | :---: |
| *(default)* | `std`, `derives`, `proc-macros`, `Probatum` | No (proc-macros only) |
| `serde` | Serialization/deserialization (rejects empty `Invalid`) | `serde` |
| `Probatum-smallvec` | Inline `[E; 4]` storage for validation errors | `smallvec` |
| `async` / `tokio` / `smol` | `Flumen`, `Fibra`, `bounded`, `scope`, runtime adapters | `futures-core` (+ runtime) |
| `linear` | Affine / single-use resource wrappers | No |
| `par` / `rayon` / `gpu-wgpu` | Bulk data-parallel pipelines (scalar, CPU, GPU) | Optional (`rayon` / `wgpu`) |
| `nexus` | One-shot `HList`-row effect kernel (`nexus::nucleus`) *(experimental)* | No |
| `plan` | Inspectable selective plans (`Consilium`) *(preview)* | No |
| `nightly` | Optional branch hints & `portable_simd` kernels (same semantics) | No |

See [docs/FEATURE_FLAGS.md](docs/FEATURE_FLAGS.md) for the complete matrix and dependency graph.

## Component maturity

OrdoFP is at **v0.3.0** (stable Rust **1.97+**, edition 2024). Usual 0.x semver caveats apply; check [CHANGELOG.md](CHANGELOG.md) before upgrading.

| Component | Status | Notes |
| :--- | :---: | :--- |
| `HList`, `Disiunctio` | Mature | Full test coverage & derives |
| Type Classes | Mature | Verified by `ordofp_laws` |
| PFDS Collections | Mature | `Seq`, `OrdMap`, `OrdSet` reuse unique nodes via `Arc::make_mut` |
| Optics | Mature | Arbitrary-depth `AspectusTotalis` composition |
| `Validated` / `Probatum` | Mature | Guaranteed `NonEmptyErrors<E>` since `0.2.0` |
| Async / Fibers | Mature | Prefer `async_core::{bounded, scope}` over older helpers |
| Linear Types | Mature | Affine discipline |
| `ParFlumen` (Parallel) | Mature | Scalar, `rayon`, and `gpu-wgpu` backends |
| `nexus::nucleus` | Experimental | Executable one-shot kernel (`nexus::effect` panic stubs removed in `0.3.0`) |
| `plan` (`Consilium`) | Preview | Non-executing `analyze()` + handler-driven executor |
| `ordofp_bayes` | Specialized | Single-step SMC and single-site trace MCMC ([docs/bayes.md](docs/bayes.md)) |

> [!NOTE]
> Two older opt-in APIs have known limits and direct replacements:
> - `traverse_async_par` runs sequentially → use **`async_core::bounded`** for bounded in-task concurrency.
> - `ResAsync` does not invoke its release callback → use **`async_core::scope`** for owned scopes that await every release.
>
> See [maturity boundaries](docs/FEATURE_FLAGS.md#async-and-nexus-maturity-boundaries) for details.

## Documentation

| Guide | What you'll find |
| :--- | :--- |
| [Developer Guide](docs/guide.md) | Main user manual and step-by-step tutorial |
| [Canonical Reference](docs/reference.md) | Complete API reference, cheatsheets, and tables |
| [Vernacular API](core/src/vernacular/mod.rs) | Standard English aliases for every Scholastic type and trait |
| [Glossarium](docs/glossary.md) | Latin ↔ English naming map |
| [Async Guide](docs/async.md) | Streams, fibers, bounded concurrency, and scopes |
| [Bayes Guide](docs/bayes.md) | Probabilistic programming notes |
| [Feature Flags](docs/FEATURE_FLAGS.md) | Full feature matrix and dependency boundaries |
| [Core Axioms](docs/axioms.md) | Design principles from audits and refactors |
| [Lineage & Version Notes](docs/migration.md) | `frunk` lineage, `2.x → 0.1.0` reset, and `0.3.0` replacement paths |

Full index of all docs (including `UNSAFE_NOTES.md` and design records): [docs/README.md](docs/README.md).

## The name

*Ordo* is Latin for *order*—the right arrangement of parts. **FP** stands for **functional programming**. The library brings to Rust the discipline that Haskell pioneered and that PureScript, Scala, OCaml, and Koka refined: programs built from typed functions that obey laws, where each piece has its proper place.

> *"Ordo est parium dispariumque rerum sua cuique loca tribuens dispositio."*
>
> *Order is the disposition assigning to each thing its proper place.* — St. Augustine

## Contributing

Contributions are welcome! See [CONTRIBUTING.md](CONTRIBUTING.md) and our [Code of Conduct](CODE_OF_CONDUCT.md).

Verification is automated and deterministic. The merge bar, both locally and in GitHub Actions CI, is one command:

```bash
cargo run -p xtask -- all
```

It runs formatting checks, strict Clippy (`-D warnings`), the all-features test suite, rustdoc, a stable MSRV check, `cargo-deny`, a `wasm32` build, and the 13-configuration feature matrix.

## License

OrdoFP is licensed under the [Apache License 2.0](LICENSE). Adapted third-party code is listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Support the work

If OrdoFP saves you time or helps you build more reliable Rust software, consider [sponsoring my work](https://github.com/sponsors/ordokr). Your support funds maintenance, reliability improvements, documentation, and practical examples.

— Tim V
