# RIH CLI

The `rih` binary is the developer-facing command shipped by `rih-cli`.

## Commands

- `rih --help` prints the command summary; `rih --version` prints the CLI version.
- `rih new <name> [--dir <parent>]` scaffolds a starter desktop app under `<parent>/<name>`;
  by default the parent is the current working directory.
- `rih run [--release] [--path <dir>]` runs `cargo run` directly in the selected project,
  inheriting stdin, stdout, and stderr. The default project directory is the current directory.
- `rih run --watch [--release] [--path <dir>]` polls `Cargo.toml` and files under `src/`
  every 300 milliseconds. When a fingerprint changes, it stops the previous cargo process
  and starts a fresh `cargo run`.
- `rih doctor` reports Cargo/rustc versions, installed rustup targets, linker availability, and
  whether `wasm32-unknown-unknown` is installed. It prints exact fix commands and installs nothing.
- `--path` is a project root containing `Cargo.toml`; it is not a parent directory.
- Watch mode is a process restart loop, not hot reload: it does not preserve application state,
  update a running UI in place, or offer an independent `--hot` mode.
- The child never outlives `rih` during shutdown or watch restarts: Ctrl-C cleans up and exits 0;
  Windows Job Object kill-on-close also covers an unexpected parent exit.

## Deliberately not included yet

There is no `build`, `check`, `add`, formatter, installer, package manager, registry
resolver, project migration, or source-level hot-reload command. `rih new` templates are fixed
and embedded in the CLI; generated projects depend on the local RIH workspace crates. Watch mode
only observes the root manifest and source tree; changes elsewhere do not trigger a restart.
