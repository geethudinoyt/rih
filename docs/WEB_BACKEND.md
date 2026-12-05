# WebAssembly backend integration

`rih-web` is an early browser backend for software-rendered RIH frames. It uploads a CPU-rendered RGBA framebuffer to a Canvas 2D context and translates selected browser events into `rih_core::Event`. It does **not** own an application loop, layout tree, widget tree, DOM accessibility tree, or textarea/widget synchronization.

## Run the minimal demo

The browser demo creates a canvas, paints a software-rendered card, watches layout changes, wires canvas input, and logs RIH events to the browser console. From the repository root:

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

## Text input and IME

Use a focused `<textarea>` (it may be visually hidden if the product's interaction model permits that) with `TextInputListeners` to receive committed `TextInput` and IME `ImePreedit` events. `attach_detailed` additionally reports full post-edit value/input-type snapshots—including deletion events where `InputEvent.data` is null—and selection changes. Keep this textarea as the browser's actual text-input target; the canvas listener does not automatically mirror key events from a separately focused textarea.

The embedding application must coordinate textarea focus with the active text widget and route emitted text/composition events to the widget runtime. `sync_textarea_state` writes value, focus, and anchor/focus selection using UTF-8 byte offsets while converting to the UTF-16 offsets required by the DOM; `textarea_selection` performs the reverse conversion. The host still has to connect those helpers to the active widget's state and edits. `TextField::with_accessible_label` supplies an explicit accessible name in RIH's semantic node; a placeholder alone is not treated as a label. `rih-web` does not yet expose that semantic tree as DOM controls or automatically apply the label to the textarea. The adapter does not provide caret geometry to the browser, position the OS IME candidate window, or implement a complete keyboard/accessibility strategy. Verify composition and focus behavior in each supported browser/OS combination before relying on it.

## Current boundaries

- Software rendering and Canvas 2D presentation; no GPU backend or worker/offscreen-canvas integration.
- A canvas `ResizeObserver` plus window-resize notifier is available, including a manual `refresh` for DPR media-query changes; the app must still resize the surface and schedule frames.
- Pointer, wheel, keyboard, focus, text, and composition event adapters; the host app owns event dispatch and browser default-action policy.
- No browser accessibility bridge or screen-reader acceptance evidence. A RIH semantic tree is not itself DOM accessibility support.
- Browser smoke tests are configured in CI. A green browser-job result is required for runtime evidence; wasm compilation alone only proves that the adapter builds.

See [`PRODUCTION_READINESS.md`](PRODUCTION_READINESS.md) for the project-wide support status and remaining acceptance criteria.
