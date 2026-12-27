# RIH backlog — from prototype to a defensible release

Canonical task list. Order is intentional; do not skip forward. Tick an item
only when its acceptance line is true **and** recorded in `docs/STATUS.md`.

Legend: `[ ]` open · `[~]` in progress · `[x]` done · `[!]` blocked (say why)

---

## M0 — GitHub is the only copy (1 turn)

Goal: a fresh sandbox or a reinstalled laptop can clone and know exactly what to
do next, from docs only.

- [x] `.gitignore` covers `target/`, `.env*`, `.github_token`, keys.
- [x] `docs/STATUS.md` exists, ≤40 lines, measured.
- [x] `docs/BACKLOG.md` exists (this file).
- [x] `tools/agent-kit/` — bootstrap, gate, prompts, sandbox rules.
- [x] Fast-forward `main` to `b40c0e2` (149 commits). Done: `732960e`.
- [x] README: replace run-hash evidence with the Actions URL.
- [ ] Rotate the push token: fine-grained, this repo only, contents write, 30 days.
      Record the **expiry date** in `docs/STATUS.md`, never the token.
- [ ] Protect `main`: require the CI workflow, no force-push.

**Acceptance:** `git clone` in an empty directory + reading two files is enough to
start the next task with no chat history.

---

## M1 — Close the open loop (1–2 turns)

- [x] Confirm `b40c0e2` CI is green (done: run `49017653380`).
- [ ] Merge or close PR #3; delete `feat/rih-text-validated-shaper` and
      `fix/rih-text-clippy`.
- [x] Add `Swatinem/rust-cache` to every job; drop artifact uploads > 5 MB.
- [x] Record, in `docs/STATUS.md`, which browser regression has actually been
      observed in a live browser vs. only compiled.

**Acceptance:** `main` is green, no branch more than one commit ahead, no doc
claims a run that is not linked.

---

## M2 — Desktop alpha (the real product)

Target: a release binary that opens, lays out, types, tabs, reads with a screen
reader, and survives a monitor change — on Windows, macOS and Linux.

### 2a. Stack safety
- [x] Iterative `Debug` for `DesignNode` (clone/eq already are).
- [x] Iterative `Drop` if the tree is deep-owned.
- [x] Regression at 100,000 depth for build/clone/eq/debug/drop.

### 2b. Accessibility (the gate that actually blocks "production")
- [x] Decide the bridge: `accesskit` (recommended) or hand-rolled; record the
      rejected alternative in `docs/ARCHITECTURE.md`.
- [x] Publish the semantic tree: Windows UIA, macOS NSAccessibility, Linux AT-SPI
      (through `accesskit_winit`; tree mapping unit-tested).
- [~] Platform delivery automated check: Windows UI Automation verified end to end
      (`tools/windows-uia-smoke.ps1`: Edit `Message` + Button `Click or press Enter`
      exposed; InvokePattern and ValuePattern reach `UiApp`); also fixed the `basic`
      example panicking because its TextField had no accessible label. macOS
      NSAccessibility and Linux AT-SPI delivery are not yet checked outside unit tests.
- [x] Focus and live value changes propagate to the bridge: the tree republishes
      every frame with the focused node, and screen-reader actions route back into
      `UiApp` (Click, Focus, SetValue, Scroll).
- [ ] Manual acceptance per OS: NVDA, VoiceOver, Orca. Evidence recorded.

### 2c. Native input acceptance
- [x] Per-OS checklist documented in `docs/NATIVE_INPUT_CHECKLIST.md`: modifiers, dead keys,
      clipboard, pointer capture/cancel, focus loss/regain, IME candidate window.

### 2d. DPI
- [x] Handle `ScaleFactorChanged` end to end; re-rasterize at the new scale
      (scale updates, redraw, display list scaled to physical pixels; unit tests
      cover scale conversion and invalid factors).
- [ ] Real second monitor at 100% ↔ 150% ↔ 200%.

### 2e. Contract
- [x] `docs/SUPPORT_MATRIX.md`: one row per claim, with limitations.
- [x] Mark every crate `stable` / `experimental` / `internal`.
- [x] Deprecation + semver policy, one page (`docs/VERSIONING.md`).
- [x] `0.1.0-alpha` versions, not `0.1.0` (workspace is `0.1.0-alpha.1`).

### 2f. Packaging
- [ ] Windows MSI/MSIX · macOS `.app`+dmg · Linux AppImage/Flatpak.
      Windows MSI for the `rih` CLI is verified (`docs/PACKAGING.md`); MSIX, signing,
      and the macOS/Linux artifacts are open.
- [x] One command: `cargo xtask dist` (Windows builds the MSI; other OSes build
      the release binary and report that installers are not configured).

### 2g. Performance budgets
- [x] `docs/PERFORMANCE_BASELINE.md`: 1080p dashboard, release build, stated machine.
- [x] CI fails on > 20% benchmark regression (`tools/check_mixed_dashboard.py`).

**Acceptance:** `cargo xtask dist` produces installers on three OSes; the example
app opens, types, tabs, is readable by the platform screen reader; DPI change
does not corrupt the frame; all 8 desktop gates ticked with evidence links.

---

## M3 — Web (prototype → usable)

- [x] DOM mirror boxes match rasterized boxes within 1 px at 100/125/150% zoom (browser test `accessibility_dom_mirror_matches_semantic_bounds_at_common_scales`).
- [ ] Two-way focus/selection sync in a real browser.
- [ ] IME: composition → preedit → commit, Chrome and Firefox.
- [x] A real embedding example (todo app or form builder), not `web_demo`.
- [ ] Budgets: wasm < 2 MB gz, first paint < 1 s.
- [ ] Keyboard-only + screen-reader pass on the example, recorded.

---

## M4 — Studio (the "Flutter" story)

- [x] Editor model: selection, insert/remove/move/rename, bounded undo/redo
      (`rih_studio::Editor`, 7 tests).
- [x] Geometry editing in the editor model: set/resize/translate bounds, validated
      and undoable (`Editor`, 25 tests).
- [x] Interactive editor GUI on top of the editor model (`cargo run -p rih
      --example studio_editor`): design tree, artboard with selection/drag, inspector
      with steppers, keyboard nudges; 8 headless render/interaction tests.
- [x] Live preview from the same display list as the runtime (`studio_editor` `render_preview` builds a widget tree from the design document and renders it through `UiApp`, with headless `--preview`).
- [x] Codegen: design tree → Rust, golden-file tested (`crates/rih-studio/tests/codegen_golden.rs`).
- [x] Schema migrations v1 → v2 with a fixture (`crates/rih-studio/tests/fixtures/design-v1.json`).
- [x] 500-node document save/load < 100 ms (measured in `persistence` tests).

**Acceptance:** build a three-screen form app in Studio, run it, never open a `.rs`.

---

## M5 — Mobile (do not start before M2 ships)

- [x] Decision doc: softbuffer cannot present on Android/iOS. Choose (wgpu) and
      write down the cost (`docs/MOBILE_DECISION.md`).
- [~] Android: `ndk` + `ANativeWindow`, touch, back button, IME text/caret (verified on API 34 x86_64 emulator: `cargo apk` and the Gradle sample; arm64 device run still open).
- [ ] iOS: `UIWindow` + `CAMetalLayer`, touch, safe areas, Xcode sample.
- [~] TalkBack bridge: semantic-tree JSON snapshot + Java `AccessibilityNodeProvider` (`RihActivity`/`RihNodeProvider`) apply Click/Focus/SetText/Scroll back in `UiApp`; verified on the emulator via `uiautomator dump` and `AccessibilityBridgeTest` (`UiAutomation`, OK 1 test, 10/10 reruns). Real TalkBack speech walkthrough, focus order and live regions still open.
- [ ] VoiceOver bridge (iOS).
- [x] Honest effort note: 6-12 months, not a sprint (`docs/MOBILE_DECISION.md`).

---

## M6 — Release

- [ ] Publish `rih-core`, `rih-layout`, `rih-render`, `rih-text` as `0.1.0-alpha.1`.
- [x] CONTRIBUTING and issue templates (CONTRIBUTING.md, .github/ISSUE_TEMPLATE/).
- [ ] docs.rs clean · example gallery.
- [x] README "what this is not" section.

**Acceptance:** a stranger clones and runs `cargo run -p rih-desktop --example basic`
on a clean machine, first try.
