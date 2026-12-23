# Contributing to RIH

Thanks for helping. This project is pre-1.0 (`0.1.0-alpha.1`) and the API moves;
see [`docs/VERSIONING.md`](docs/VERSIONING.md) for what that promises.

## Before you start

- Read [`docs/STATUS.md`](docs/STATUS.md) - it is the current state of the
  project, and [`docs/BACKLOG.md`](docs/BACKLOG.md) is the task list.
- For anything large, open an issue first so the design can be agreed.
- Bugs and ideas: use the issue templates.

## Setup

Rust stable (edition 2021) is the only requirement for the core crates. The
desktop backend additionally needs a linker (MSVC on Windows) and a windowing
system; the web crates need the `wasm32-unknown-unknown` target.

```
cargo build
cargo run -p rih-desktop --example basic
cargo run -p rih --example gallery -- docs/gallery.png
```

## The gate

Every change must keep this green before it is committed:

```
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

For changes touching the desktop or GPU paths, also run:

```
cargo run -p rih-desktop --example native_runtime_smoke --features ci-smoke
cargo test -p rih-gpu
```

If you change a committed image (`docs/hero.png`, `docs/gallery.png`, ...),
regenerate it with the documented command in its test and commit it together
with the code. Snapshot tests compare against those files.

## Style

- Match the surrounding code: short functions with doc comments on anything
  non-obvious, tests in a `#[cfg(test)] mod tests` next to the code they cover.
- Public items get doc comments; errors implement `Display` and `Error`.
- No new dependency in an L0-L4 crate without discussing it first
  ([`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) explains the layering).
- Keep comments about *why*, not *what*.

## Commits and pull requests

- One logical change per commit, imperative subject, conventional-ish prefix
  (`feat(render):`, `fix(app):`, `docs:`, `test(widgets):`, `perf(gpu):`).
- Say what you verified in the message when it is not obvious.
- Pull requests: what changed, why, and the gate output. Link the issue.
- Do not merge with a red gate.

## Reporting

- Security issues: report privately via GitHub's security advisory form rather
  than a public issue.
- Include a minimal reproduction, the commit, the OS and `rustc --version`.
