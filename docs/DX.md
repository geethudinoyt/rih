# Developer experience — the promises RIH makes

This file is a product contract, not a wishlist. If a command here does not work,
the release is not ready.

## The ten-minute test

A developer with nothing installed should reach a running window in **ten minutes**:

```
1. install Rust                      (rustup, one line)
2. cargo install rih-cli             (~1 min)
3. rih new myapp                     (scaffold + first build)
4. cd myapp && rih run               (window opens)
```

If any step fails for a reason the developer has to Google, that is a bug in RIH,
not in their setup.

## Commands

| Command | Promise | Version |
|---|---|---|
| `rih new <name>` | A runnable app, zero questions, builds first try | v0.1 |
| `rih run` | Build + launch | v0.1 |
| `rih run --watch` | Save a file → app restarts in **≤ 500 ms**, state lost | v0.1 |
| `rih run --hot` | Save a file → **state preserved**, code swapped live | later |
| `rih doctor` | Diagnose the machine: linker, wasm target, drivers. Offers fixes. | v0.1 |
| `rih render --snapshot out.png` | Render a screen headlessly. No display needed. | v0.1 |
| `rih add android` | Add a target to an existing app | v0.2 |
| `rih dist` | Build installers for every target configured | v0.2 |

`--hot` is deliberately late: state-preserving reload in Rust needs dynamic
linking or a patchable IR, and it must not delay the engine freeze. `--watch`
covers most of the value at 5% of the cost.

## Windows toolchains — the honest situation

Turning Rust into a `.exe` needs a **linker**: a program that joins compiled
pieces into one executable. Rust does not ship one for Windows.

- **MSVC linker** — comes with Visual Studio Build Tools, ~4 GB install. Best
  release quality, matches CI, what most Rust projects use.
- **GNU linker** — bundled with Rust's `x86_64-pc-windows-gnu` toolchain, tiny,
  works immediately.

Policy:

1. `rih doctor` detects which one exists and configures Cargo for it.
2. **Dev builds** use whatever is present — usually GNU. No 4 GB download to say hello.
3. **Release builds** prefer MSVC. If only GNU is present, `rih dist` warns and
   says exactly what to install, with the one command to do it.
4. `rih doctor --install-msvc` offers the Build Tools install for anyone who wants
   release parity. Never automatic, never silent.

## Ecosystem policy

RIH apps may use **any crate from crates.io** — `serde`, `image`, `reqwest`,
`tokio`, `rayon`, whatever. A UI framework that forbids the ecosystem is a walled
garden, and developers leave walled gardens.

Rules, in order of strictness:

| Scope | Rule |
|---|---|
| An **app** built with RIH | Anything goes. |
| A **widget** crate | Small utility crates are fine (e.g. `unicode-segmentation`), documented in the crate README. |
| **RIH core layers** (L0–L3) | Zero dependencies beyond `core`/`alloc`, unless recorded in `docs/STATUS.md` with the reason. |
| **RIH overall** | Never depends on another UI toolkit, a JS runtime, or a browser engine. `winit`, `wgpu`, `cosmic-text`, `accesskit` are OS/GPU/Unicode plumbing, used knowingly. |

## Error messages

Every public API error must answer three questions:

1. **What happened** — in the developer's terms, not the type system's.
2. **Why** — the invariant that was violated.
3. **What to do** — a concrete next step, with a docs anchor.

```
error: rih::layout::Error::UnboundedChild
  a child inside Row has no width and its parent has no constraint

  Row distributes free space; a child that can grow forever has no free space
  to take. Give it a width, an Expanded wrapper, or a flexible intrinsic size.

  docs: rih.dev/layout/row#sizing
```

An error that only prints `Debug` output is not finished.

## For agents

Same contract, machine-readable:

- `rih schema` → JSON of every widget, prop, and enum, so an agent queries instead
  of guessing.
- `rih render --snapshot` → pixels, so an agent can verify its own work.
- `rih new` → no decisions required, so an agent cannot get the setup wrong.
- Every error carries a stable code (`rih::layout::Error::UnboundedChild`) so an
  agent can pattern-match the fix instead of parsing prose.

If a human needs docs to succeed, an agent needs the same docs in JSON. One
investment, two audiences.
