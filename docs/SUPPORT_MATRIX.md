# Support and verification matrix

This matrix records **what CI currently exercises**, not a guarantee of production support. RIH is an early-stage toolkit (`0.1.0-alpha.1`); public APIs, platform behavior, and rendering are not yet covered by a stability policy. No target below should be advertised as production-supported solely because a CI job passes. Per-crate stability levels and the semver/deprecation promise are in [`VERSIONING.md`](VERSIONING.md).

| Target / environment | Current automated evidence | Known gaps |
| --- | --- | --- |
| Linux desktop | `ubuntu-latest`; Xvfb runtime smoke for window startup/shutdown, keyboard, pointer, clipboard, focus loss, resize, and software presentation at static 100% and 150% X11 scale | No physical display, live multi-monitor DPI transition, compositor diversity, or accessibility acceptance |
| macOS desktop | `macos-latest`; native window resize/presentation smoke and backend/example compilation | Native keyboard, pointer, clipboard, IME, accessibility, and OS-version minimums are not accepted or published |
| Windows desktop | `windows-latest`; native window resize/presentation smoke and backend/example compilation | Native keyboard, pointer, clipboard, IME, accessibility, and OS-version minimums are not accepted or published |
| WebAssembly | `wasm32-unknown-unknown`; Canvas 2D, input, resize, textarea/IME, and semantic DOM bridge browser tests in headless Chrome and Firefox; both browser jobs passed on CI run `47564115660` | Browser/OS screen-reader and keyboard-only acceptance, accessibility layout alignment, widget text-selection/IME synchronization, and real embedding-app validation remain open |
| Android / iOS | No native backend | Not implemented; no target support claim |
| RIH Studio | In-memory design tree/editing operations and versioned flat-JSON persistence | No interactive editor, preview, migration tooling, or stable cross-release schema policy |

## API and release policy status

- Crates currently use version `0.1.0-alpha.1`; this is not a promise of semver stability. See [`VERSIONING.md`](VERSIONING.md) for the policy.
- No minimum OS/browser versions or supported architectures have been published.
- Feature flags and system dependencies are documented incompletely; release packaging and an issue/support policy are still needed.
- Before any production-support claim, publish target-specific minimum versions, architectures, window systems, limitations, and the acceptance evidence for each.

See [`PRODUCTION_READINESS.md`](PRODUCTION_READINESS.md) for the detailed acceptance gates and known unverified behavior.
