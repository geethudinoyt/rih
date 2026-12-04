# Production-readiness plan

This document distinguishes **project goals**, **implemented prototypes**, and **release acceptance criteria**. A feature or target listed as a goal is not thereby supported or production-ready.

## Project intent and current status

The repository's stated direction is a Rust UI framework for desktop (Windows, macOS, Linux), WebAssembly, and mobile (Android and iOS), with a visual designer. The intended breadth is ambitious; a release must explicitly name the platforms it supports rather than implying that every goal is already available.

| Area | Current repository state | Production status |
| --- | --- | --- |
| Core, layout, software renderer, widget runtime | Foundational prototypes with unit tests and pixel-level renderer tests | Not yet proven as a stable public toolkit |
| Showcase visual regression | `hero` example renders the committed dashboard image; a test decodes the checked-in PNG and compares every RGB pixel against a fresh render | Pixel comparison passes locally and on CI (run `47365482135`) |
| Native desktop | Initial Winit event loop and Softbuffer software-presentation adapter | Linux/Xvfb keyboard, clipboard, pointer, focus-loss, resize, and presentation smoke passes at 100% and 150% X11 scale; real per-monitor transitions, other compositors/OSes, and accessibility still need coverage |
| Text shaping and editing | Backend-neutral contract, validation, optional Cosmic Text provider, grapheme-safe editing, underlined IME preedit, shaped TextField geometry, caret affinity at bidi/wrap boundaries, visual selection segments, focused-caret publication to Winit, bounded local undo/redo, and clipboard support | Complex bidi/ligature edge cases, cross-platform native input behavior, and end-to-end OS IME candidate behavior remain incomplete |
| Accessibility | Internal semantic tree and a small set of operable semantic actions | No platform accessibility bridges or screen-reader acceptance tests |
| WebAssembly | `rih-web` stub | Not implemented |
| Android and iOS | No native mobile backend | Not implemented |
| Studio | Schema/designer prototype | Interactive editor and live preview are not implemented |

The current desktop adapter is not evidence of support for every desktop operating system or compositor. This development environment has no display server, so the native window cannot be smoke-tested locally. The basic Linux/Xvfb test passed on CI, verifying window creation, one framebuffer presentation, and clean shutdown on Ubuntu. The expanded smoke test uses `xdotool` to focus the native window, press Tab, and type a character into `TextField`; it then requests a real X11 resize and checks the presented dimensions/pixels and `Event::Resized` delivery. The initial resize/event smoke on commit `5c5581c` failed because its exit condition could finish presentation before the target resize event reached the widget tree. The test now waits for both the requested-size framebuffer and matching dispatched resize event; the corrected keyboard/resize version passed both CI jobs on run `47367508339` (commit `56c4a75`). The current smoke test additionally exercises a real pointer click on a `Button`; the expanded keyboard/pointer/resize test passed both CI jobs on run `47367995864` (commit `b8bb155`). The test also moves X11 focus to the root window and verifies that `Event::FocusChanged(false)` reaches the widget tree. The combined keyboard, pointer, focus-loss, resize, and presentation test passed both CI jobs on run `47368556623` (commit `2a7e28a`). It opts into X11's `with_any_thread(true)` extension only for this isolated Xvfb test; production event-loop behavior remains unchanged. CI installs `libxkbcommon-x11-0`, `xdotool`, and `x11-utils` alongside Xvfb. Other desktop OSes and compositors, broader pointer behavior, DPI behavior, and accessibility remain unverified.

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

- **2026-12-04 — Native desktop smoke-test gate:** Added an ignored Linux-only smoke test that creates a Winit window, checks that Softbuffer presented a framebuffer, and exits cleanly. The first CI attempt exposed Winit's main-thread requirement in Rust's test harness; the test-only X11 `with_any_thread(true)` setting fixed that without changing production defaults. The next attempt exposed a missing `libxkbcommon-x11.so`; CI now installs `libxkbcommon-x11-0`. The complete `native-desktop-smoke` job then passed on run `47362949189` (commit `7ddf465`). This verifies only one Linux/X11 virtual-display path, not real input, DPI, accessibility, other OSes, or compositors. Local execution remains unavailable because this environment has no display server.
- **2026-12-04 — Showcase visual regression:** Added an example test that decodes `docs/hero.png` and compares all RGB pixels with a fresh RIH rasterizer render. The test passes locally and on CI run `47365482135` (commit `5637d13`), using `cargo test -p rih --example hero`.
- **2026-12-04 — Native keyboard and resize event coverage:** Expanded the Xvfb smoke test to focus the native window, traverse to `TextField` with Tab, type a character through X11/`xdotool`, request a 480×300 resize, and verify the typed value, delivered `Event::Resized`, Softbuffer/framebuffer dimensions, and rendered background pixel. The initial resize/event smoke on commit `5c5581c` exposed a test-ordering issue: a frame at the requested dimensions could be presented before the matching resize event had been dispatched. Shutdown now waits for both the frame and matching resize event; the corrected keyboard/resize version passed both CI jobs on run `47367508339` (commit `56c4a75`).
- **2026-12-04 — Native pointer coverage:** The Xvfb test clicks the native `Button` through `xdotool` and asserts its callback, alongside keyboard text entry and resize/presentation checks. Formatting, clippy, workspace tests, and desktop non-display tests pass locally; both CI jobs passed on run `47367995864` (commit `b8bb155`). The workflow installs `xdotool` for these event-level tests.
- **2026-12-04 — Native focus-loss coverage:** Extended the Xvfb smoke test to move X11 input focus from the RIH window to the root window and assert `Event::FocusChanged(false)` reaches the widget tree. CI installs `x11-utils` to identify the root window. Formatting, clippy, workspace tests, and both CI jobs passed; run `47368556623` (commit `2a7e28a`) includes the end-to-end focus-loss check.
- **2026-12-04 — Grapheme-safe single-line editing:** `TextField` now moves, backspaces, deletes, scrolls, and places pointer selections by extended grapheme cluster using `unicode-segmentation`. Regression tests cover combining marks, family/skin-tone emoji sequences, navigation, and deletion. Formatting, warning-free clippy, and all workspace tests pass locally; both CI jobs passed on run `47369114429` (commit `5bcb390`).
- **2026-12-04 — IME preedit rendering:** Added `Event::ImePreedit`; the desktop backend forwards Winit preedit/cancel events, while `TextField` keeps preedit separate from committed value, renders it inline with an underline, replaces an active selection on commit, and clears it on cancellation, Escape, or focus loss. Widget tests cover the provisional display and commit/cancel semantics. Local fmt, clippy, workspace tests, optional Cosmic Text checks, and the hero regression pass; both CI jobs passed on run `47370675925` (commit `586aaaa`).
- **2026-12-04 — Shaped caret geometry foundation:** Added `TextLayout::caret_position_for` and `selection_rect_for` to derive single-line geometry from glyph-cluster edges. They validate source/layout contracts and return `None` when exact geometry is unavailable (such as an internal ligature boundary), allowing callers to fall back. Tests cover LTR, RTL, invalid UTF-8 offsets, ligature fallback, and the Cosmic Text provider. Workspace formatting, warning-free clippy, tests, optional Cosmic Text checks, and the hero regression pass locally; both CI jobs passed on run `47371477038` (commit `dac2c08`). At that milestone, these helpers were not yet wired into `TextField`; the following increment adds optional widget integration.
- **2026-12-04 — Optional shaped TextField integration:** `TextField::with_shaper` and `with_shared_shaper` now opt into shaped glyph rendering, cluster-based caret/selection rectangles, shaped pointer hit-testing, and width-aware scrolling; invalid styles/layouts retain the deterministic bitmap fallback. The umbrella prelude now exports `TextField`. Fake variable-advance tests and an end-to-end Cosmic Text widget test cover the integration. Formatting, warning-free clippy, workspace tests, optional Cosmic Text checks, and the hero regression pass locally; both CI jobs passed on run `47374124519` (commit `1337442`). The Xvfb desktop path is unaffected.
- **2026-12-04 — IME candidate-area bridge:** Added a focused-widget IME cursor-area query through `UiApp`, computed from the `TextField` caret (including shaped geometry), and wired the desktop backend to publish the logical caret rectangle through Winit while enabling IME only for a focused text field in a focused window. Widget tests verify caret visibility and movement; formatting, warning-free clippy, workspace tests, optional Cosmic Text checks, and hero regression pass locally. OS-level candidate-window behavior remains unverified across platforms. CI run `47374909012` passed both `check-and-test` and `native-desktop-smoke` on the change.
- **2026-12-04 — Bounded undo/redo:** Added local undo/redo history for committed text edits, including selection and grapheme-boundary restoration; Ctrl/Cmd+Z, Ctrl/Cmd+Y, and Ctrl/Cmd+Shift+Z are handled. History is capped at 100 snapshots, and programmatic `set_value` intentionally starts a fresh history. Tests cover Unicode edits, selection replacement, redo, and programmatic reset. Formatting, warning-free Clippy, workspace tests, optional Cosmic Text checks, and the hero regression pass locally; CI verification is pending.
- **2026-12-04 — Clipboard editing:** Added a backend-neutral clipboard provider to `UiApp`, selection copy/cut/paste hooks for widgets, TextField keyboard routing, and an arboard system provider for the desktop backend (X11/Wayland and native OS support as provided by arboard). Clipboard failures leave text intact; failed clipboard writes do not cut. Widget tests cover Unicode copy/cut, line-break filtering on paste, undo/redo after paste, and failed writes. The Xvfb smoke now exercises Ctrl+A/C/X/V end to end. Formatting, warning-free Clippy, workspace tests, optional Cosmic Text checks, and the hero regression pass locally; both CI jobs passed on run `47376216277` (commit `71ce4e9`).
- **2026-12-04 — Shaped caret affinity and visual selection:** Added explicit upstream/downstream caret positions to the text-layout contract, including affinity-aware batch lookup. `TextField` now preserves affinity through shaped pointer hit-testing, visual left/right movement, caret rendering, IME cursor-area geometry, and undo snapshots. Shaped selection highlighting now emits separate visual rectangles for discontinuous bidi runs and includes whole ligature clusters when internal edges are unavailable. Synthetic tests cover mixed LTR/RTL boundaries, wrapped-line affinity, visual selection gaps, pointer placement, arrow movement, and ligature fallback. Optional Cosmic Text tests check mixed Latin/Hebrew affinity positions and selection geometry; an end-to-end `TextField` test verifies pointer landing and visual ArrowLeft movement at an affinity-distinct boundary. Formatting, warning-free Clippy, workspace tests, optional Cosmic Text checks, and hero regression pass locally; both CI jobs passed on run `47378458006` (commit `fc68ca2`).
- **2026-12-04 — DPI coordinate conversion:** Centralized physical-to-logical pointer and viewport conversions and added deterministic coverage at 100%, 125%, 150%, and 200% scale factors. Zero-sized surfaces are rejected, while invalid or extreme scale factors fall back safely. These are conversion-unit tests, not proof of live per-monitor DPI-change behavior.
- **2026-12-04 — High-DPI native smoke coverage:** Extended the Xvfb desktop smoke to use physical-pixel resize targets while checking logical resize delivery and rendered framebuffer dimensions. CI now runs the same keyboard/pointer/clipboard/focus/resize smoke at both 100% and 150% X11 scaling, adjusting native pointer coordinates accordingly. Local unit/workspace checks pass; both 100% and 150% Xvfb smoke paths passed on CI run `47381653927` (commit `04a622b`).
- **2026-12-04 — Desktop cross-platform compile matrix:** Added `cargo check -p rih-desktop --all-targets` on current macOS and Windows runners to catch platform-specific compilation issues in the backend and example. The initial Windows check passed on run `47382088095`; after gating Linux-only Xvfb helpers, both hosted macOS and Windows checks passed on run `47386051655`. A local `aarch64-apple-darwin` all-target check also passes. These are compile checks only, not evidence of runtime support.
- **2026-12-04 — Native focus regain:** Extended the Xvfb input driver to move focus from the app to the root window and then return to the app; the smoke probe requires a regain event after focus loss. Formatting, warning-free Clippy, and local workspace/feature tests pass, and the updated smoke passed CI at both 100% and 150% X11 scale on commit `8a454f5`; later CI run `47386051655` also passed the updated suite.
- **2026-12-04 — DPI event ordering and viewport stability:** `ScaleFactorChanged` can arrive while Winit still reports the previous physical window size. The desktop runner now avoids publishing a resize from that stale size and relies on the corresponding `Resized` event, converting its physical dimensions with the active scale factor. A deterministic test checks that 800×600 at 1.0 and 1200×900 at 1.5 both deliver an 800×600 logical viewport. Full local workspace/feature checks, warning-free Clippy, hero regression, and the macOS all-target cross-check pass; all CI jobs also passed on run `47388326670` (commit `45fa5d4`). This is not yet a live monitor-transition runtime test.
- **Next:** Add or arrange runtime DPI transition coverage on actual supported window systems, then broaden native pointer/focus validation on each OS before claiming support. Native clipboard and IME behavior still need manual validation on actual supported desktops; do not mark desktop or text editing production-ready until acceptance criteria pass.
