# Web demo automated accessibility audit

Audit date: 2026-12-28 (rerun after the canvas label fix, tool run timestamp `2026-12-27T20:30:50.991Z` UTC). This is **automated evidence only** for the standalone wasm `web_demo` page (`docs/web-demo/index.html`). It does not claim screen-reader or keyboard-only acceptance; see [Not covered](#not-covered-manual-acceptance-remains-open).

## Environment

| Item | Value |
| --- | --- |
| OS | Windows 11 Home Single Language, 10.0.26300 build 26300 |
| Browser | Google Chrome `159.0.8154.113`, `--headless=new`, over Chrome DevTools Protocol 1.3 on `127.0.0.1:9344` |
| User agent | `HeadlessChrome/159.0.0.0` (Windows NT 10.0; Win64; x64) |
| Driver | Node.js `v26.15.0` (`tools/web-a11y-audit.mjs`, global `fetch` + `WebSocket`, no dependencies) |
| Page | `http://127.0.0.1:8137/` served by `python -m http.server 8137 --bind 127.0.0.1 --directory docs/web-demo` |
| wasm | Bindings generated with `wasm-bindgen 0.2.130` (`--target web`) from the existing release artifact `D:/games/rih-target/wasm32-unknown-unknown/release/examples/web_demo.wasm` into `docs/web-demo/pkg` (gitignored; not committed) |
| Timing | 1500 ms settle after `Page.loadEventFired`; no additional wait was needed (demo controls present immediately) |

## What the audit does

`tools/web-a11y-audit.mjs` connects to an already running headless Chrome (it starts neither Chrome nor the server), opens a fresh page target, enables `Page`, `Runtime` and `Accessibility`, and:

1. Navigates to `WEB_DEMO_URL` (default `http://127.0.0.1:8137/`), waits for the load event plus 1.5 s, and confirms `#rih-root canvas` and the `#rih-a11y` button/input exist.
2. Calls `Accessibility.getFullAXTree` and summarises total/ignored/non-ignored nodes, role counts, and role, name, focusable and focused flags for `button`, `textbox`, `link`, `canvas` and `img` roles.
3. Sends up to 8 Tab presses with `Input.dispatchKeyEvent` (`rawKeyDown` + `keyUp`, key/code `Tab`, key code 9). After each press it evaluates `document.activeElement` (tag, id, `aria-label`, text content, role, type, semantic id, `:focus-visible`, computed outline) and re-reads the AX tree's focused node(s).
4. Reads the canvas element's attributes and accessible-name sources, and compares them with its AX node.
5. Prints a JSON summary to stdout. Exit code `0` means all hard checks passed, `1` means a hard check failed, `2` means the audit could not run (server/CDP/navigation error).

Hard checks: accessible names on the AX button and textbox, Tab reachability of both controls, and focus actually moving during Tab traversal. The canvas check and the computed focus-indicator check are reported but are not hard failures.

Reproduce (Chrome and server must already be running; stop them afterwards):

```sh
D:\games\rih-dev\.cargo\bin\wasm-bindgen.exe D:/games/rih-target/wasm32-unknown-unknown/release/examples/web_demo.wasm --target web --out-dir docs/web-demo/pkg --out-name web_demo
python -m http.server 8137 --bind 127.0.0.1 --directory docs/web-demo
"C:\Program Files\Google\Chrome\Application\chrome.exe" --headless=new --remote-debugging-port=9344 --user-data-dir=<temp-dir> --no-first-run --no-default-browser-check --disable-extensions about:blank
CDP_PORT=9344 WEB_DEMO_URL=http://127.0.0.1:8137/ node tools/web-a11y-audit.mjs
```

## Results (actual run)

Summary: **exit code 0, all 5 hard checks passed and both informational checks passed, `failedHardChecks: []`**. The first run of this audit found the focusable canvas had no accessible name; that was fixed by adding `aria-label="RIH web demo canvas"` to the canvas in `crates/rih-web/examples/web_demo.rs` and rerunning (results below are from the rerun).

### Accessibility tree

- Total AX nodes: **27**; ignored: **2**; non-ignored: **25**.
- Non-ignored role counts: `RootWebArea` 1, `main` 1, `heading` 2, `paragraph` 2, `generic` 4, `region` 1, `StaticText` 4, `InlineTextBox` 7, `Canvas` 1, `button` 1, `textbox` 1.

Non-ignored nodes with role `button`, `textbox`, `link`, `canvas` or `img` (initial state, before Tab traversal):

| AX role | Accessible name | Focusable | Focused (initial) |
| --- | --- | --- | --- |
| `Canvas` | `RIH web demo canvas` | yes | no |
| `button` | `Change the card accent color` | yes | no |
| `textbox` | `Demo text entry` | yes | no |

No `link` or `img` nodes were present. The button and text input are `<button type="button">` and `<input type="text">` emitted into `#rih-a11y` by the wasm DOM bridge; both have empty DOM `textContent` and receive their accessible names from `aria-label` (`data-rih-semantic-id` values `accent-toggle` and `demo-text`).

### Keyboard Tab traversal (8 presses, focus initially on `body`)

Each Tab press changed `document.activeElement`; steps 5-8 repeated the cycle below.

| Tab step | Active element | id | `aria-label` | `textContent` | AX focused node(s) besides `RootWebArea` | Computed `:focus-visible` outline |
| --- | --- | --- | --- | --- | --- | --- |
| 1 | `canvas` (`#rih-root canvas`, `tabindex=0`) | none | `RIH web demo canvas` | *(empty)* | `Canvas` `RIH web demo canvas` | `solid 2px rgb(147, 197, 253)`, offset `0px` |
| 2 | `button` (`data-rih-semantic-id=accent-toggle`) | none | `Change the card accent color` | *(empty)* | `button` `Change the card accent color` | `solid 2px rgb(147, 197, 253)`, offset `2px` |
| 3 | `input` (`type=text`, `data-rih-semantic-id=demo-text`) | none | `Demo text entry` | *(empty)* | `textbox` `Demo text entry` | `solid 2px rgb(147, 197, 253)`, offset `2px` |
| 4 | `body` (document root) | none | none | body text | none | none |
| 5-7 | `canvas`, `button`, `input` (same as steps 1-3) | none | same as above | *(empty)* | same as steps 1-3 | same as steps 1-3 |
| 8 | `body` (document root; `document.hasFocus()` was `false` here) | none | none | body text | none | none |

- Focus order among page controls: **canvas → button → text input**; 3 distinct non-document focus stops over 8 Tab presses.
- `buttonReachableByTab: true` (steps 2 and 6); `textInputReachableByTab: true` (steps 3 and 7); `focusMoved: true`.
- After the text input (steps 3 and 7), the next Tab leaves page content: `activeElement` falls back to `body`, and the following Tab re-enters at the canvas. No focus trap among the three controls was observed in headless Chrome; a real browser would hand that Tab press to browser UI.
- The AX tree's `focused` flag tracked focus in lockstep with `document.activeElement` at every step (`RootWebArea` is also reported focused alongside the focused control; at steps 4 and 8 only `RootWebArea` was focused while the active element was `body`).

### Canvas accessible name / aria attributes (informational check: PASS)

- AX node: role `Canvas`, name `RIH web demo canvas`, focusable `true`.
- DOM: `<canvas class="rih-canvas" tabindex="0" aria-label="RIH web demo canvas" width="695" height="480">` (bounding box x 24, y 167.875, 695x480). The accessible name comes from `aria-label`; there is no fallback text or `title`.
- Result: `canvas-has-accessible-name-or-aria: true` (non-hard check). The first run of this audit recorded the canvas as an unnamed focusable `Canvas` node; `crates/rih-web/examples/web_demo.rs` now sets `aria-label` on the canvas and the rerun shows the name in the AX tree. The named button and textbox still come from the separate native DOM mirror below the canvas.
- Note: the demo's own text content inside the canvas (title, "Change accent" card) is still only pixels; an `aria-label` names the canvas but does not expose that inner content as text.

### Checks

| Check | Hard? | Result | Detail |
| --- | --- | --- | --- |
| `button-has-accessible-name` | yes | **PASS** | 1 button node, name `Change the card accent color` |
| `textbox-has-accessible-name` | yes | **PASS** | 1 textbox node, name `Demo text entry` |
| `button-reachable-by-tab` | yes | **PASS** | reached at Tab steps 2, 6 |
| `text-input-reachable-by-tab` | yes | **PASS** | reached at Tab steps 3, 7 |
| `focus-moves-with-tab` | yes | **PASS** | 3 distinct non-document focus stops over 8 Tab presses |
| `focus-indicator-observed` | no | PASS | computed `:focus-visible` 2 px solid outline on canvas, button and input; not a visual review |
| `canvas-has-accessible-name-or-aria` | no | **PASS** | focusable `Canvas` AX node named `RIH web demo canvas` via `aria-label` (added after the first run flagged it unnamed) |

### Harness sanity checks (not product results)

- A throwaway temp page with an unnamed `<button>` and `<input type="text">` (plus a canvas, matching the readiness markers) made the script exit `1` with `failedHardChecks: ["button-has-accessible-name", "textbox-has-accessible-name"]`.
- With no Chrome listening on the configured port, the script exited `2` with a "Cannot reach Chrome DevTools" error.

## Keyboard operation checks (`tools/web-keyboard-check.mjs`)

Run against the same demo after the tree audit (Chrome 159 headless over CDP, localhost; run timestamp `2026-12-27T22:41:09.286Z` UTC): **exit 0, 8/8 hard checks pass, `failedHardChecks: []`**.

| Check | Result | Detail |
| --- | --- | --- |
| `tab-reaches-button` | PASS | after 2 Tabs: `<button>` aria-label `Change the card accent color` (`accent-toggle`) |
| `enter-activates-button` | PASS | Enter on the focused button toggled the accent: canvas data-URL hash changed |
| `space-activates-button` | PASS | Space toggled it back to the original frame |
| `tab-reaches-text-input` | PASS | next Tab: `<input>` aria-label `Demo text entry` (`demo-text`) |
| `typing-updates-text-input` | PASS | `Input.insertText("hello")` → `input.value == "hello"` |
| `backspace-edits-text-input` | PASS | Backspace → `input.value == "hell"` |
| `bridge-receives-set-value` | PASS | console log `RIH text input demo-text: hello` observed |
| `shift-tab-moves-back-to-button` | PASS | Shift+Tab from the input returns focus to the button |

These are synthetic keyboard events sent over CDP to a headless browser — not a human walkthrough.

## Rule-based WCAG scan (`tools/web-axe-audit.mjs`)

axe-core 4.10.2 injected into the same page (run timestamp `2026-12-27T22:41:39.083Z` UTC): **exit 0 — 0 violations, 0 incomplete, 32 passes**.

This is an automated rule-based scan of the standalone demo only. It does not cover canvas pixels, manual screen-reader use, or an embedding application.

## Not covered (manual acceptance remains open)

**Not covered: manual keyboard-only walkthrough and screen-reader (NVDA/Narrator/VoiceOver) passes remain open.** Specifically, this audit does not cover:

- Any real screen reader (NVDA, Windows Narrator, JAWS, VoiceOver, TalkBack, Orca): announcements, reading order, role/value/description speech, browse/cursor modes, and live updates were not exercised or listened to. The AX tree flags above are not screen-reader acceptance.
- A human keyboard-only walkthrough: the Enter/Space activation, typing, Backspace and Shift+Tab results above come from synthetic CDP events; text selection, caret movement, paste, emoji input, focus after dynamic updates, and human judgment of focus visibility or contrast were not exercised.
- 200% zoom, Windows high-contrast/forced-colors mode, reduced-motion, touch/mobile viewports, and page reflow.
- Browsers other than Chrome 159 headless on Windows 11 (Edge, Firefox, Safari) and any embedding application other than the standalone `web_demo`.
- Rule-based engines other than axe-core 4.10.2, and the software-rendered canvas pixels themselves.
- `PRODUCTION_READINESS.md` support status and the manual checklist in `WEB_BACKEND.md` are unchanged by this automated pass.
