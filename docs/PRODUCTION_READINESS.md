# Production-readiness plan

This document distinguishes **project goals**, **implemented prototypes**, and **release acceptance criteria**. A feature or target listed as a goal is not thereby supported or production-ready.

## Project intent and current status

The repository's stated direction is a Rust UI framework for desktop (Windows, macOS, Linux), WebAssembly, and mobile (Android and iOS), with a visual designer. The intended breadth is ambitious; a release must explicitly name the platforms it supports rather than implying that every goal is already available.

| Area | Current repository state | Production status |
| --- | --- | --- |
| Core, layout, software renderer, widget runtime | Foundational prototypes with unit tests and pixel-level renderer tests | Not yet proven as a stable public toolkit |
| Native desktop | Initial Winit event loop and Softbuffer software-presentation adapter | Helper tests plus a Linux/Xvfb native-window smoke job; initial test-thread issue is fixed, and the next run exposed a missing `libxkbcommon-x11` runtime package that is now added to CI; rerun is pending, and a supported-OS matrix is still needed |
| Text shaping | Backend-neutral contract, validation, optional Cosmic Text provider, and rasterized glyph masks | Text editing, IME composition UI, and shaped caret/selection integration are incomplete |
| Accessibility | Internal semantic tree and a small set of operable semantic actions | No platform accessibility bridges or screen-reader acceptance tests |
| WebAssembly | `rih-web` stub | Not implemented |
| Android and iOS | No native mobile backend | Not implemented |
| Studio | Schema/designer prototype | Interactive editor and live preview are not implemented |

The current desktop adapter is not evidence of support for every desktop operating system or compositor. This development environment has no display server, so the native window has not been smoke-tested locally. CI contains a Linux/Xvfb smoke test that creates a Winit window, renders and presents a framebuffer through Softbuffer, and shuts the event loop down. The first run failed before window creation because Rust's test harness runs the test on a worker thread while Winit requires the Linux event loop on the main thread by default. The test now opts into X11's `with_any_thread(true)` extension only for this isolated Xvfb test; production event-loop behavior remains unchanged. The next run reached event-loop initialization but failed because `libxkbcommon-x11.so` was missing; CI now installs `libxkbcommon-x11-0` with Xvfb. The smoke gate remains unverified until this rerun passes. Other desktop OSes and compositors remain unverified.

## Release acceptance criteria

A platform should not be advertised as production-supported until its applicable criteria below are met and recorded in CI or release documentation.

### 1. Explicit scope and stable APIs

- Publish a support matrix naming OS versions, window systems, architectures, and limitations for each supported backend.
- State which crates and APIs are stable, experimental, or internal; define compatibility and deprecation policy before a stable release.
- Document feature flags, optional dependencies, system requirements, and a minimal working application for every supported backend.
- Keep aspirations separate from supported-release claims. In particular, Web, mobile, and Studio remain roadmap items until their acceptance criteria are met.

### 2. Platform behavior and integration tests

- Build and run backend integration tests on every claimed platform. Exercise startup/shutdown, close requests, resize, DPI changes, focus loss/regain, pointer capture/cancel, keyboard modifiers, text input, and IME commits.
- Add automated native smoke tests where runners permit; where they do not, document the manual test and the unverified behavior instead of treating compilation as proof.
- Verify framebuffer dimensions, presentation, and coordinate conversions on real displays at multiple scale factors.
- Test failure paths such as surface creation/acquisition failures and zero-sized or rapidly resized surfaces.

### 3. Text and input correctness

- Complete single-line and multiline editing behavior as applicable: selection, deletion, navigation, clipboard, undo/redo, and well-defined keyboard shortcuts.
- Use grapheme-aware editing and shaped-text hit testing/caret placement; test combining marks, emoji sequences, right-to-left text, and mixed scripts.
- Provide visible and correctly positioned IME preedit/composition UI, commit/cancel behavior, and native IME cursor-area integration.
- Test pointer and keyboard interactions, focus transitions, and cancellation across the supported backends.

### 4. Accessibility

- Preserve and validate semantic role, name, value, state, bounds, and actions for interactive controls.
- Implement and test native accessibility bridges for each supported desktop/mobile OS and the applicable browser accessibility path.
- Verify keyboard-only operation and screen-reader workflows with automated checks where possible and documented manual acceptance tests.
- Do not describe the internal semantic tree alone as platform accessibility support.

### 5. Layout, widgets, and rendering

- Define and test layout behavior for intrinsic sizing, constraints, overflow, clipping, scrolling, resizing, and invalid numeric input.
- Expand common controls only with interaction, semantics, and regression tests; document intentionally unsupported patterns.
- Keep deterministic pixel tests for renderer primitives and representative complete interfaces. Add visual-regression review for supported backends where rendering can differ.
- Benchmark release builds on representative hardware and establish application-specific frame-time and memory budgets. A GPU backend is optional if the software backend meets those budgets; performance requirements should drive that decision.
- Document renderer limitations. For example, the current fallback font is for deterministic demos/tests, and backdrop blur inside an isolated opacity layer does not yet sample the parent surface.

### 6. CI, packaging, and support

- Run formatting, warning-free linting, unit/integration tests, and dependency-feature tests in CI; add the cross-platform jobs required by the published support matrix.
- Make examples compile and run in CI where possible; retain reproducible commands for generating and checking visual assets.
- Document installation, troubleshooting, known limitations, security/dependency policy, and how users report issues.
- Before a stable release, verify licenses/notices, crate metadata, versioning, and published-package contents.

## Recommended sequence (proposal, not a settled release promise)

1. **Desktop alpha:** finish the initial text-input and accessibility interfaces, add deterministic visual checks, and establish native smoke coverage on one desktop OS before broadening the matrix.
2. **Desktop release candidate:** validate each OS/window-system combination that will be claimed, add platform accessibility, set performance budgets, and define API compatibility guarantees.
3. **Additional platform releases:** implement and validate WebAssembly and Android/iOS as separate milestones; do not count a stub or a successful compile as a supported backend.
4. **Studio:** deliver an interactive editor only after the runtime/widget API it edits has a documented stability boundary.

This sequence is a recommendation for reducing risk, not a change to the repository's longer-term desktop, Web, mobile, and Studio goals. The exact first-release platform scope and compatibility promise remain decisions to make before calling any release production-ready.

## Progress log

- **2026-12-04 — Native desktop smoke-test gate:** Added an ignored Linux-only smoke test that starts a Winit window, verifies a framebuffer was rendered and presented through Softbuffer, and exits cleanly. Added a dedicated GitHub Actions job to run it under Xvfb. The first CI run failed before window creation because the Rust test harness runs tests off the main thread; the test-only X11 `with_any_thread(true)` setup addresses that constraint without changing production defaults. The second run reached Winit initialization but failed to load `libxkbcommon-x11.so`; CI now installs the `libxkbcommon-x11-0` runtime package. The next CI rerun is pending, so the native smoke gate is still **implemented, not yet verified**. Local execution is unavailable because this environment has no display server. The test does not claim input, DPI, accessibility, other operating systems, or compositor coverage.
- **Next:** Verify the Xvfb run with the X11 keyboard runtime installed; fix any remaining environment/runtime failures, then extend native tests to resize/focus/input and add a separately tracked OS matrix. Do not mark desktop production-supported until the documented support matrix has passed.
