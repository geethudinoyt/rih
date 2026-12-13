# RIH CLI

The `rih` binary is the first developer-facing command, shipped by `rih-cli`.

## Available today

- `rih --help` prints the command summary.
- `rih new <name> [--dir <path>]` scaffolds a desktop app; the default path is `./<name>`.
- `--dir` names the exact destination directory, not a parent directory.
- Project names must be ASCII Rust crate identifiers; non-empty destinations are refused.
- The generated manifest uses local path dependencies on this RIH workspace's `rih` and
  `rih-desktop` crates. The workspace source must remain available to build the project.
- `rih new --help` explains the scaffolding command.

## Deliberately not included yet

There is no `build`, `run`, `check`, `add`, `doctor`, formatter, installer, package manager,
registry dependency resolver, or project update/migration command. Templates are fixed and embedded
in the CLI; projects use the current desktop backend and software renderer. No dependency is added
to generated projects beyond the local RIH crates, and the CLI itself has no third-party dependencies.
