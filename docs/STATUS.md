# RIH — session state

> The only file a new session reads first. Keep it ≤50 lines.
> One fact per line, only facts with a commit, a run or a command behind them.

**Updated:** 2026-12-27 · **CI:** green (run 52140700967, 9/9) · **Branch:** main

## Where we are

- **L0–L5 audited and merged.** Each has a contract doc in `docs/layers/`.
- **CLI works:** `rih new` scaffolds a project that compiles; `rih run` launches it;
  `rih run --watch` restarts on save. Orphans fixed via Windows Job Object.
- **Async wake path** merged: `WakeHandle` + `run_with_wake`, no runtime dependency.
- **GPU backend covers the whole display list**: quads (solid, gradients, shadows,
  borders, backdrop blur), glyphs, images, paths, strokes, clips, layers, and now
  the bitmap `DrawText` fallback as 5x7 pixel quads (`6514ff0`). Parity tests
  compare it against the software rasterizer pixel by pixel.
- **Design tree stack safety done** (backlog M2a): iterative Debug/Clone/Eq/Drop,
  100k-depth regression test.
- Music app: see `docs/MUSIC-APP.md`. All six screens render; 40 app tests.
- **Studio geometry editing** in the editor model (`103501f`): `set_bounds`,
  `resize`, `translate`, validated and undoable; 25 studio tests.
- **Studio editor GUI** (`81f1728`): `studio_editor` example with design tree,
  artboard (select + drag), inspector steppers and keyboard nudges; 8 headless
  render/interaction tests.
- **Packaging:** `cargo xtask dist` (`4ca2d02`) builds the release CLI and the
  Windows MSI; the MSI extracts and `rih.exe --version` prints `rih 0.1.0-alpha.1`.

## Installed CLI end-to-end (2026-12-28)

- `rih-cli 0.1.0-alpha.1` on crates.io could be installed but `rih new` failed
  outside the repository ("the RIH workspace crates are missing beside this
  CLI"). Fixed in `rih-cli 0.1.0-alpha.2`: an installed CLI scaffolds registry
  versions (`rih = "0.1.0-alpha.1"`, `rih-desktop = "0.1.0-alpha.1"`), while a
  checkout still scaffolds relative path dependencies.
- Verified from crates.io: `cargo install rih-cli --version 0.1.0-alpha.2` →
  `rih --version` prints `rih 0.1.0-alpha.2`; `rih new demoapp` writes
  `Cargo.toml` with the registry versions; `cargo check` inside `demoapp`
  compiles the published `rih` + `rih-desktop` crates (33.5 s).

## Android Gradle sample (2026-12-28)

- `crates/rih-android/sample`: Gradle 8.14.3 wrapper + AGP 8.7.3 app module that
  packages `librih_android.so` built by `cargo ndk -t x86_64` (JDK 21, NDK 29).
  `gradlew assembleDebug` → BUILD SUCCESSFUL, `app-debug.apk` ≈ 1.2 MB with the
  Java accessibility shim (`dev.rih.android.RihActivity` + `RihNodeProvider`).
  Installed on API 34 x86_64 emulator: renders (`present 1080x1920
  R8G8B8A8_UNORM`) and touch works (`TAPS: 1` after tapping TAP ME).
- **Accessibility bridge emulator-verified (2026-12-27 UTC):** `uiautomator
  dump` shows the RIH semantic nodes (Button `Tap me`, EditText `Name`, texts
  `Taps: 0`, `Hello, stranger!`). `AccessibilityBridgeTest` via `UiAutomation`:
  `ACTION_CLICK` → `Taps: 1`, `ACTION_SET_TEXT("Ada")` → field `Ada` + echo
  `Hello, Ada!`, `ACTION_FOCUS` → focused; `OK (1 test)`, 10/10 reruns after
  fixing a real UI-rebuild bug (field no longer resets to empty on inset
  rebuild). Real TalkBack speech walkthrough remains open (AOSP emulator has no
  TalkBack); `docs/ANDROID_BACKEND.md`.
  arm64 device/emulator run is still open (needs arm64 hardware/emulator).

## Windows UI Automation check (2026-12-27 UTC)

- `tools/windows-uia-smoke.ps1` against `cargo build -p rih-desktop --example
  basic`: UIA tree exposes `Edit` `Message` and `Button` `Click or press Enter`
  with bounds; `InvokePattern.Invoke()` → stdout `RIH desktop button activated`;
  `ValuePattern.SetValue("Ada")` → stdout `message: Ada`; exit 0.
- Fixed `basic` example: it panicked on first frame (`semantic control has no
  accessible name: message`); now `.with_accessible_label("Message")`.
- Automated API evidence only; manual NVDA/Narrator/VoiceOver/Orca passes and
  macOS/Linux platform AT delivery remain open (`docs/NATIVE_INPUT_CHECKLIST.md`).

## GitHub Release v0.1.0-alpha.1 (2026-12-27)

- Tag `v0.1.0-alpha.1` pushed; workflow run `52162340713` built and released:
  Windows MSI (516,096 B), Linux AppImage (1,382,904 B), macOS dmg (647,230 B)
  + app zip (307,145 B) — all unsigned. Release:
  https://github.com/geethudinoyt/rih/releases/tag/v0.1.0-alpha.1
- The release workflow also runs `windows-msi` on main path changes
  (`cargo-wix` + WiX 3.14 + `cargo xtask dist`), verified green in run
  `52161600486`.
- 10 crates at `0.1.0-alpha.1` are on crates.io (see below). Windows code
  signing and Apple notarization remain open (need certificates).

## Studio three-screen form app

- `crates/rih/examples/form_app.rs` runs a three-screen form whose screens,
  labels, fields, checkboxes and buttons come from a Studio schema-v3 document
  (`crates/rih/examples/form_app.studio.json`). The runtime maps Studio kinds
  (`Title`, `TextField`, `Checkbox`, `Button`) to RIH widgets, navigates
  Next/Back, keeps typed/checkbox state and shows a confirmation computed from
  it. 3 interaction tests pass; `--headless out-dir` writes 4 PNGs. See
  `docs/FORM_APP.md`.

## Published on crates.io (2026-12-27)

- 11 crates live on crates.io at `0.1.0-alpha.1`: `rih-core`, `rih-layout`,
  `rih-text`, `rih-render`, `rih-widgets`, `rih-studio`, `rih-gpu`, `rih-web`,
  `rih-desktop`, `rih` (umbrella) and `rih-cli` (`cargo install rih-cli` works;
  templates renamed `*.tmpl` so they are packaged). docs.rs built the four core
  crates and `rih`. `rih-android`/`rih-ios` stay unpublished (prototype/scaffold).
- Workspace path deps carry `version = "0.1.0-alpha.1"` (`6c2d145`).

## Android prototype (emulator-verified)

- `rih-android` builds an APK via `cargo apk build -p rih-android` (cargo-apk
  0.10, NDK 29, x86_64-linux-android) and runs on the API 34 emulator:
  `android_main` renders a RIH `UiApp` through the software rasterizer into
  `ANativeWindow` (RGBA_8888), touch taps increment the counter (screenshot
  shows `TAPS: 3`), Back logs `back pressed, closing` and exits the loop.
  Content-rect inset keeps the UI below the status bar. Text input: focusing a
  `TextField` shows the soft keyboard, Gboard taps + `adb shell input text`
  commit text (field `RiOio`, echo `HELLO, RIOIO!`), `KEYCODE_DEL` deletes,
  blurring hides the keyboard. Gradle sample and accessibility bridge are
  verified separately (above); real-device acceptance is still open, and the
  `cargo apk` prototype APK packages no Java so it exposes no accessibility
  provider.

## Verified on Windows (not just claimed)

- Full gate green: fmt, clippy `-D warnings`, workspace tests.
- Music preview PNG regenerates byte-identical (`music_preview` example).
- Music app self-tests on real downloads: seek (280 s track, ±250 ms), cache
  hit 0.2 ms, cancel leaves 0 processes.
- Renderer baseline gate passes on this machine (`docs/PERFORMANCE_BASELINE.md`).
- wasm `web_demo`: 1.26 MB raw, 292 KiB gzip - inside the 2 MB budget; first
  paint is still unmeasured.

## Known red / stale

- **CI green: run `52140700967` — all 9 jobs pass** (`check-and-test`,
  `desktop-cross-platform-build` macOS + Windows, `cli-new-e2e` Ubuntu + Windows,
  `web-browser-smoke`, `web-firefox-smoke`, `native-desktop-smoke`,
  `renderer-benchmark`). The `workflow` scope was granted, `libasound2-dev` is
  installed in `check-and-test`, and the unix clippy/constant-assertion issues in
  `rih-cli`, `rih-android`, `rih-ios` are fixed.
- Branch protection on `main`: required checks `check-and-test` and
  `native-desktop-smoke`; force-pushes and deletions blocked.
- Browser regressions: no live-browser regression was named in this session; the
  web suite was executed in real headless Chrome (26/26 passing, including IME
  composition and DOM-bounds alignment). Firefox CI coverage exists in workflow
  config but was not rerun locally (no local Firefox/driver installed).
- Screen-reader acceptance, manual macOS/Linux runtime checks and multi-monitor
  DPI changes need hardware or people beyond this machine.
- Playback heard on real audio is unverified; playing CPU is unmeasured.

## Next four turns (order matters)

- Push `ci/alsa-headers` once the workflow scope is granted; confirm 9/9 green.
- Music app UI polish (user feedback: "UI is unfinished") - needs specifics per screen.
- Studio: live preview from the runtime display list landed (`studio_editor` `render_preview`/`--preview`); basic Rust codegen landed (`DesignNode::to_rust`, `Editor::to_rust`).
- Packaging: sign the MSI or add MSIX; macOS `.app`/`.dmg` and Linux AppImage
  installers remain (backlog 2f).

## Budget

- Sandbox: `CARGO_TARGET_DIR=/tmp/rih-target` — never inside the repo.
- Keep the workspace under **8,000 files / 60 MB**.

## Blocked

- Multi-language UI bindings: **rejected** — see `docs/POSITIONING.md`.
- Mobile shells (Android/iOS): after desktop alpha.
