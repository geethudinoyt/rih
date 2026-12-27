# WebAssembly backend integration

`rih-web` is an early browser backend for software-rendered RIH frames. It uploads a CPU-rendered RGBA framebuffer to a Canvas 2D context and translates selected browser events into `rih_core::Event`. It does **not** own an application loop, layout tree, widget tree, or textarea/widget synchronization. An optional `AccessibilityDomBridge` mirrors a validated semantic tree into native HTML controls, but the embedding app owns styling, action routing, and full text-selection/IME synchronization.

## Run the minimal demo

The browser demo creates a canvas, paints a software-rendered card, watches layout changes, wires canvas input, and logs RIH events to the browser console. A native DOM mirror below the canvas exposes a color-toggle button and text input; the button updates the rendered card, and input edits are logged. The controls are intentionally placed in normal document flow rather than positioned over the canvas. `CustomCanvas::with_accessible_label` can name meaningful custom-drawn content (such as a chart), and `with_accessible_description` can add a textual explanation; `Container` offers the same builders for meaningful structural groups. Omit these for decorative content or when equivalent semantic child nodes already describe it. From the repository root:

```sh
rustup target add wasm32-unknown-unknown
cargo build -p rih-web --example web_demo --target wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.130 --locked
wasm-bindgen target/wasm32-unknown-unknown/debug/examples/web_demo.wasm \
  --target web --out-dir docs/web-demo/pkg --out-name web_demo
python3 -m http.server --directory docs/web-demo 8000
```

Then open `http://localhost:8000`. The generated `pkg/` directory is ignored by Git. The wasm-bindgen CLI version must match the workspace's locked wasm-bindgen version.

## Canvas setup and frame presentation

1. Create an `HTMLCanvasElement` and give it an explicit CSS size. Set `tabindex="0"` if it should receive keyboard events. Keep its CSS size independent of its intrinsic `width` and `height`; changing the intrinsic size clears the browser canvas and can otherwise create a layout feedback loop.
2. Create a 2D context and a `WebSurface`.
3. Call `WebSurface::resize_for_canvas(&canvas, window.device_pixel_ratio())` when the CSS box or DPR changes. This sets the intrinsic backing dimensions to CSS size × DPR. `CanvasResizeObserver` can notify your application about `ResizeObserver` and window-resize measurements; the application still calls `resize_for_canvas` itself.
4. Use `surface.logical_size()` for layout and `CanvasInputListeners::attach` so pointer coordinates use the same logical dimensions. After each successful resize, update the listeners with `set_logical_size`.
5. Build a complete display list in logical CSS-pixel coordinates, call `surface.submit(&display_list)`, then `surface.present(&context, &canvas)`.

`CanvasInputListeners` owns pointer, wheel, keyboard, and focus handlers and removes them when dropped. It attempts pointer capture on pointer-down and releases it on pointer-up/cancel. The application still decides where translated events go (for example, into its widget tree), manages focus, and handles frame scheduling. By default these listeners preserve browser defaults. Use `CanvasInputListeners::attach_with_options` with `prevent_default_on_wheel: true` when the canvas owns scrolling; the adapter installs non-passive listeners so cancelable wheel events can be canceled. Pointer coordinates are transformed from the current canvas client rect, so CSS scaling is accounted for.

A minimal lifecycle looks like this (error handling and application dispatch are omitted):

```rust,ignore
let mut surface = rih_web::WebSurface::new();
let dpr = web_sys::window().unwrap().device_pixel_ratio();
surface.resize_for_canvas(&canvas, dpr)?;
let logical_size = surface.logical_size();

let listeners = rih_web::input::CanvasInputListeners::attach(
    &canvas,
    logical_size,
    move |event| {
        // Forward the RIH event to the application's input/update path.
        handle_event(event);
    },
)?;

// On CSS resize or DPR change:
surface.resize_for_canvas(&canvas, web_sys::window().unwrap().device_pixel_ratio())?;
listeners.set_logical_size(surface.logical_size());

// For each frame:
surface.submit(&display_list);
surface.present(&context, &canvas)?;
```

The canvas must have a stable CSS box, for example:

```css
.rih-canvas {
  display: block;
  width: 800px;
  height: 600px;
}
```

An application normally uses responsive CSS instead of fixed dimensions. `CanvasResizeObserver::attach` emits initial and changed `(css_width, css_height, device_pixel_ratio)` values; use that callback to update `WebSurface` and the input listener's logical size. It also listens to `window.resize`, coalesces duplicate measurements, and exposes `refresh()` for a `matchMedia` resolution-change handler. It does not resize the surface or canvas automatically; the application owns that state transition.

## Accessible DOM mirror (prototype)

`rih_web::accessibility::AccessibilityDomBridge` can synchronize a `SemanticNode` tree into a dedicated mount element. It emits native `<button>` and `<input type="text">` controls, structural containers, text spans, and named image nodes. Unnamed containers remain generic HTML rather than being announced as unlabeled ARIA groups. Before changing the DOM it calls `validate_accessible_tree`, which rejects unnamed regions, controls, and images, and requires button click/focus plus text-input focus/value actions. A node marked focused must also advertise the focus action. Text, text-input, and image nodes are treated as atomic leaves; accessible-tree validation rejects children under those roles and interactive descendants inside buttons, avoiding invalid nested controls. Focus callbacks are attached to the non-bubbling element-level event so focusing a child does not also report its focusable ancestors. Stable IDs, roles, and action capabilities reuse existing elements across syncs; each node exposes RIH logical bounds through `data-rih-x`, `data-rih-y`, `data-rih-width`, and `data-rih-height` attributes for host styling. Optional semantic descriptions from canvases, containers, buttons, and text fields are reconciled to `aria-description` and removed when cleared. Dropping the bridge removes its generated controls and event handlers.

The action callback reports `(widget_id, action, optional_value)`; nested DOM actions raised synchronously by a callback are queued until it returns. A host can route `Click` and `Focus` through `UiApp::perform_action`, and `SetValue` through `UiApp::set_value`. Example:

```rust,ignore
let app = Rc::new(RefCell::new(app));
let action_app = Rc::clone(&app);
let mut bridge = AccessibilityDomBridge::attach(&a11y_mount, move |id, action, value| {
    let mut app = action_app.borrow_mut();
    match action {
        SemanticAction::SetValue => {
            if let Some(value) = value { app.set_value(&id, &value); }
        }
        _ => { app.perform_action(&id, action); }
    }
});
bridge.sync(&semantic_root)?;
```

Use a dedicated mount element and keep its DOM order/bounds styled consistently with the canvas. The bridge is an initial DOM representation, not a complete accessibility guarantee: it does not yet synchronize text selection/caret or IME state with widgets, automatically position controls over canvas geometry, or hide duplicate canvas semantics. Screen-reader and keyboard-only acceptance must be performed before relying on it.

### Manual browser accessibility acceptance (not yet completed)

Run this checklist against the actual embedding application, not just the standalone DOM bridge test. Record browser/OS versions and results; a passing browser-smoke job does not substitute for assistive-technology acceptance.

- Starting at the address bar, Tab and Shift+Tab traverse controls in the intended visual order, with a visible focus indicator and no keyboard trap.
- Enter and Space activate each button exactly once; text inputs accept typing, deletion, selection, paste, and emoji without losing the caret after a frame update.
- Focus moves from the canvas/widget state into the DOM mirror and back without being stolen by an unfocused semantic snapshot; removed controls disappear from both tab order and accessibility tree.
- A screen reader announces each control's name, role, current value, focus state, and optional description correctly; custom chart descriptions are useful and not duplicated, stale, or misleading. Decorative/canvas-only content is not exposed as an unlabeled control.
- At 200% zoom and in high-contrast/forced-colors mode, controls remain visible, ordered, operable, and associated with the correct canvas content.
- Repeat with at least NVDA + Firefox and NVDA + Chrome on Windows, and VoiceOver + Safari on macOS before making a browser support claim. Other OS/browser combinations remain unverified until run.

Record failures and fix them before describing the bridge as supported; this checklist is a project acceptance aid, not a conformance certification.

For automated evidence on the standalone wasm demo, [`WEB_A11Y_AUDIT.md`](WEB_A11Y_AUDIT.md) records a Chrome DevTools Protocol pass over the accessibility tree and initial Tab order (`tools/web-a11y-audit.mjs`), synthetic keyboard-operation checks (`tools/web-keyboard-check.mjs`: Enter/Space activation, typing, Backspace, Shift+Tab) and an axe-core 4.10.2 rule scan (`tools/web-axe-audit.mjs`: 0 violations, 32 passes). These do not complete the manual checklist above or replace screen-reader acceptance.

## Text input and IME

Use a focused `<textarea>` (it may be visually hidden if the product's interaction model permits that) with `TextInputListeners` to receive committed `TextInput` and IME `ImePreedit` events. `attach_detailed` additionally reports full post-edit value/input-type snapshots—including deletion events where `InputEvent.data` is null—and UTF-8 selection changes, including caret-only moves while the textarea is active. Keep this textarea as the browser's actual text-input target; the canvas listener does not automatically mirror key events from a separately focused textarea.

The embedding application must coordinate textarea focus with the active text widget and route emitted text/composition events to the widget runtime. `sync_textarea_state` writes value, focus, and anchor/focus selection using UTF-8 byte offsets while converting to the UTF-16 offsets required by the DOM; `textarea_selection` performs the reverse conversion. The host still has to connect those helpers to the active widget's state and edits. `TextField::with_accessible_label` supplies an explicit accessible name in RIH's semantic node; a placeholder alone is not treated as a label. `TextField::with_accessible_description` can provide additional help text, and buttons can likewise carry an optional description separate from their visible label. `AccessibilityDomBridge` can expose semantic controls separately, but it does not automatically apply labels or synchronize selection/IME between its inputs, the textarea, and the widget. The adapter does not provide caret geometry to the browser, position the OS IME candidate window, or implement a complete keyboard/accessibility strategy. Verify composition and focus behavior in each supported browser/OS combination before relying on it.

## Current boundaries

- Software rendering and Canvas 2D presentation; no GPU backend or worker/offscreen-canvas integration.
- A canvas `ResizeObserver` plus window-resize notifier is available, including a manual `refresh` for DPR media-query changes; the app must still resize the surface and schedule frames.
- Pointer, wheel, keyboard, focus, text, and composition event adapters; the host app owns event dispatch and browser default-action policy.
- The optional semantic DOM bridge creates native controls, but styling/layout alignment, full selection/IME synchronization, duplicate-canvas handling, keyboard-only integration, and screen-reader acceptance remain open.
- Browser smoke tests are configured in CI. A green browser-job result is required for runtime evidence; wasm compilation alone only proves that the adapter builds.

See [`PRODUCTION_READINESS.md`](PRODUCTION_READINESS.md) for the project-wide support status and remaining acceptance criteria.
