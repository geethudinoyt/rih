# RIH - Rust Interface Harness

![A dashboard rendered with the RIH software rasterizer](docs/hero.png)

RIH is an early-stage Rust GUI framework prototype. This repository contains
Rust crates for core types and events, layout, software rendering, widgets,
desktop and WebAssembly adapters, a design-tree prototype, and developer CLI
commands. The project is not production-ready; the [support matrix](docs/SUPPORT_MATRIX.md)
records current verification coverage and known gaps.

## Try the repository

With Rust and Cargo installed, inspect the CLI commands with:

```sh
cargo run -p rih-cli -- --help
```

To run the desktop example, use a host with a supported windowing environment:

```sh
cargo run -p rih-desktop --example basic
```

## What is in the workspace

| Crate | Current contents |
| --- | --- |
| `rih` | Umbrella SDK and prelude re-exports |
| `rih-core` | Geometry, color, reactive signals, and input events |
| `rih-text` | Backend-neutral text contracts and an optional Cosmic Text adapter |
| `rih-layout` | Arena-backed Flexbox-style layout engine |
| `rih-render` | Display list and pure-Rust software rasterizer |
| `rih-widgets` | Widget tree/runtime, focus and scrolling, and 20 primitives (buttons, text, text fields, checkbox, switch, slider, progress, badge, divider, avatar, spinner, card, list item, tabs, chip, link, image, canvas) on a shared token set |
| `rih-studio` | Editable design-tree prototype and flat-JSON persistence |
| `rih-web` | WebAssembly software-rendering and browser input adapters |
| `rih-desktop` | Winit event loop and Softbuffer software presentation adapter |
| `rih-cli` | Project scaffolding and run/watch commands |
| `rih-android` | Android NativeActivity prototype (ANativeWindow software presentation, touch, Back; emulator-verified) |
| `rih-ios` | iOS backend scaffold (not implemented) |

These are descriptions of repository code, not guarantees of API stability or
complete support on any operating system or browser. The WebAssembly and Studio
crates are prototypes, and the desktop adapter has only the verification listed
in the support matrix.

## Development and verification

The [GitHub Actions page](https://github.com/geethudinoyt/rih/actions) lists the
repository's workflow runs. The CI workflow is configured for formatting,
Clippy, tests, selected optional text-backend checks, desktop smoke/build jobs,
browser tests, and CLI scaffolding checks. A configured check does not establish
that a specific commit passed; use the Actions page to inspect its run.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for setup, the quality gate and commit conventions.

## Project notes

- [Production-readiness progress page](docs/project-status.html) (GitHub Pages source: `docs/index.html`)
- [Progress update instructions](docs/PROGRESS_INSTRUCTIONS.md)
- [Status](docs/STATUS.md)
- [Backlog](docs/BACKLOG.md)
- [Platform and performance targets](docs/TARGETS.md)
- [Developer experience](docs/DX.md)
- [Flutter comparison](docs/COMPARISON.md)
- [Interop direction](docs/INTEROP.md)
- [Architecture](docs/ARCHITECTURE.md)
- [Production-readiness gates](docs/PRODUCTION_READINESS.md)

## What this is not

RIH is not a production-ready cross-platform toolkit, a GPU renderer, or a
replacement for Flutter today. It does not provide native Android or iOS
backends, complete OS accessibility bridges, an interactive Studio editor, or a
production-ready Web embedding path. Prototypes and CI smoke tests do not prove
those capabilities.
