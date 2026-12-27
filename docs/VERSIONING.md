# API and release policy

How RIH versioning works, which crates can be relied on, and how things get
deprecated. Short on purpose: this is a promise, not a roadmap.

## Versioning

- The workspace ships as one version: currently `0.1.0-alpha.1`.
- Published to crates.io at `0.1.0-alpha.1`: `rih-core`, `rih-layout`,
  `rih-text`, `rih-render` (docs.rs builds all four), `rih-widgets`,
  `rih-studio`, `rih-gpu`, `rih-web`, `rih-desktop`, `rih` (umbrella), and
  `rih-cli` (templates are packaged via `templates/Cargo.toml.tmpl`). Not
  published: `rih-android`, `rih-ios` (prototype / scaffold).
- `rih-cli` has a standalone patch release `0.1.0-alpha.2` (libraries remain
  `0.1.0-alpha.1`): it fixes `rih new` for a CLI installed with
  `cargo install rih-cli` (scaffolds `rih = "0.1.0-alpha.1"` /
  `rih-desktop = "0.1.0-alpha.1"` instead of requiring the repository beside
  the binary).
- While the major version is `0`, anything may change between minor versions
  (standard Cargo semver: `0.x.y` is a breaking series). Pre-release suffixes
  (`-alpha.N`) mark that nothing is stable yet.
- `1.0` is reserved for the first release that satisfies the desktop acceptance
  gates in [`PRODUCTION_READINESS.md`](PRODUCTION_READINESS.md).
- Patch releases (`0.1.0-alpha.1` → `0.1.0-alpha.2`) never break the public API;
  they fix defects, or add things that cannot conflict with existing code
  (new enum variants are *not* counted as non-breaking).

## Crate stability levels

| Crate | Level | What that means |
| --- | --- | --- |
| `rih-core` | experimental | Types and events; expect churn until 1.0. |
| `rih-layout` | experimental | Flexbox subset; the algorithm is settled, the API is not. |
| `rih-render` | experimental | Display list, rasterizer and semantics; command variants may grow. |
| `rih-text` | experimental | Backend-neutral contract; the optional Cosmic Text provider is the reference implementation. |
| `rih-widgets` | experimental | Runtime and primitives; widget constructors and trait hooks may change. |
| `rih` | experimental | Umbrella crate and prelude; it only re-exports the others. |
| `rih-desktop` | experimental | Winit/Softbuffer backend and the AccessKit bridge. |
| `rih-gpu` | experimental | wgpu backend; every display-list command has a GPU path, parity-tested against the software rasterizer. |
| `rih-web` | experimental | WebAssembly/Canvas backend prototype. |
| `rih-cli` | internal | Developer tooling shipped as the `rih` binary; not a library. |
| `rih-studio` | internal | Design-tree model, persistence and editor model; no stable schema promise. |

No crate is `stable` yet. A crate is promoted only when its acceptance gates
are recorded as passing in [`PRODUCTION_READINESS.md`](PRODUCTION_READINESS.md),
and the promotion is noted here.

## Deprecation

- Anything deprecated gets `#[deprecated = "..."]` naming the replacement, stays
  for at least one minor release, and is removed only at a breaking boundary
  (a minor bump while major is `0`, a major bump after `1.0`).
- The docs and changelog entry say what replaces it.

## What counts as a public API

- Anything reachable from a crate root or a `pub mod` and not marked `#[doc(hidden)]`.
- Hidden items (such as the `ci-smoke` desktop helpers) may change at any time.
- Field-level struct updates are breaking; prefer constructors and builders in
  your own code so additive fields do not break you.

## Reporting problems

Open an issue at <https://github.com/geethudinoyt/rih/issues> with a minimal
reproduction, the commit hash, the OS and the Rust version (`rustc --version`).
