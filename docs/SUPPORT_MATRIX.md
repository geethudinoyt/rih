# Support and verification matrix

This matrix records **what is actually exercised**, claim by claim, not a guarantee of
production support. RIH is an early-stage toolkit (`0.1.0-alpha.1`): public APIs, platform
behavior, and rendering are not yet covered by a stability policy. No row below should be
advertised as production-supported solely because a CI job passes. Per-crate stability
levels (all crates are `experimental` or `internal`; none is `stable`) and the
semver/deprecation promise are in [`VERSIONING.md`](VERSIONING.md).

## Claims

| Claim | Evidence | Limitations |
| --- | --- | --- |
| Linux desktop window runtime | CI `native-desktop-smoke` on `ubuntu-latest` under Xvfb: startup/shutdown, keyboard, pointer, clipboard, focus loss, resize and software presentation at 100% and 150% X11 scale | No physical display, live multi-monitor DPI transition, compositor diversity, or screen-reader acceptance |
| macOS desktop build and runtime | CI `desktop-cross-platform-build (macos-latest)`: backend and examples compile; native window resize/presentation smoke exits 0 | Native keyboard, pointer, clipboard, IME, accessibility and minimum OS version are not accepted or published |
| Windows desktop build and runtime | CI `desktop-cross-platform-build (windows-latest)`: backend and examples compile; native window resize/presentation smoke exits 0. Local Windows 11 UI Automation check (`tools/windows-uia-smoke.ps1`): AccessKit exposes Edit `Message` + Button `Click or press Enter` through UIA, `InvokePattern` runs the button handler, `ValuePattern.SetValue` runs the TextField `on_change` | Only resize/presentation and the UIA API check are automated; no NVDA/Narrator speech pass, dead-key/IME/DPI manual matrix still open |
| Web backend in Chrome | CI `web-browser-smoke`: `wasm32-unknown-unknown`; Canvas 2D, input, resize, textarea/IME and semantic DOM bridge tests in headless Chrome | Browser/OS screen-reader and keyboard-only acceptance, accessibility layout alignment, widget text-selection/IME sync, and real embedding-app validation remain open |
| Web backend in Firefox | CI `web-firefox-smoke`: the same browser suite in headless Firefox via GeckoDriver | Same as Chrome |
| Shaped text and glyph rendering | CI `check-and-test`: Cosmic Text backend clippy + tests; widget integration tests; GPU parity tests compare glyph output against the software rasterizer | Bitmap `DrawText` is the fallback when shaping fails; platform font availability varies |
| GPU backend parity | `rih-gpu` tests render each command class on a real adapter and compare pixel-by-pixel with the software rasterizer; every display-list command now has a GPU path | CI machines without an adapter skip the comparison; presented-frame performance is tracked separately by the benchmark gate |
| Renderer performance budget | CI `renderer-benchmark`: mixed dashboard benchmark fails on > 20% regression against `crates/rih-render/benches/mixed_dashboard_baseline_ms.txt` | One machine class; other GPUs and HiDPI surfaces are unmeasured |
| CLI project scaffolding | CI `cli-new-e2e` on Ubuntu and Windows: `rih new demo` then `cargo check` in the generated project | `rih run`, `--watch` and orphan cleanup are verified manually on Windows only (`docs/CLI.md`) |
| Music app example (`ytdlp_app`) | 40 tests; six screens render headless; seek, cache and cancel self-tests pass on real downloads (Windows) | Playback heard on real audio is unverified; playing CPU is unmeasured |
| Studio design tree and persistence | Unit tests for the editor model, schema v3 persistence with v1→v2→v3 migrations and fixtures, 100k-depth stack safety, an interactive editor GUI with a runtime-display-list live preview (`studio_editor`), Export to compilable Rust, golden-file-tested codegen, and a document-driven three-screen form app (`form_app` example, 3 interaction tests + headless PNGs) | Style/bindings/assets are not persisted; the form runtime maps a small fixed set of node kinds |
| Android (prototype) | `rih-android` builds an APK via cargo-apk + NDK 29 and runs on the API 34 x86_64 emulator: `ANativeWindow` RGBA_8888 software presentation, touch pointer events into `UiApp` (multi-pointer mapping), Back key exits, content-rect insets, soft-keyboard IME + `KeyCharacterMap` text input and IME caret on `TextField`, Backspace/DEL editing; `crates/rih-android/sample` Gradle 8.14/AGP 8.7 app packages the cdylib via `cargo ndk` and runs on the emulator; Java shim (`RihActivity` + `RihNodeProvider`) exposes the semantic tree as virtual accessibility nodes and applies `ACTION_CLICK`/`ACTION_FOCUS`/`ACTION_SET_TEXT`/scroll via `UiApp` (`uiautomator dump` + `AccessibilityBridgeTest` on the emulator) | No arm64 device/emulator run, no real TalkBack speech walkthrough (AOSP emulator has no TalkBack), no real-device acceptance; the `cargo apk` prototype APK has no Java shim and no accessibility provider; not a support claim |
| iOS | `rih-ios` scaffold crate only | No macOS/Xcode/iOS backend; no support claim |

## API and release policy status

- Crates currently use version `0.1.0-alpha.1`; this is not a promise of semver stability.
  See [`VERSIONING.md`](VERSIONING.md) for the policy.
- No minimum OS/browser versions or supported architectures have been published.
- Feature flags and system dependencies are documented incompletely; release packaging
  and an issue/support policy are still needed.
- Before any production-support claim, publish target-specific minimum versions,
  architectures, window systems, limitations, and the acceptance evidence for each.

See [`PRODUCTION_READINESS.md`](PRODUCTION_READINESS.md) for the detailed acceptance gates
and known unverified behavior.
