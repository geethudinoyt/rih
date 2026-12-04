# WebAssembly backend integration

`rih-web` is an early browser backend for software-rendered RIH frames. It uploads a CPU-rendered RGBA framebuffer to a Canvas 2D context and translates selected browser events into `rih_core::Event`. It does **not** own an application loop, layout tree, widget tree, DOM accessibility tree, or textarea/widget synchronization.

## Canvas setup and frame presentation

1. Create an `HTMLCanvasElement` and give it an explicit CSS size. Set `tabindex="0"` if it should receive keyboard events. Keep its CSS size independent of its intrinsic `width` and `height`; changing the intrinsic size clears the browser canvas and can otherwise create a layout feedback loop.
2. Create a 2D context and a `WebSurface`.
3. Call `WebSurface::resize_for_canvas(&canvas, window.device_pixel_ratio())` after the CSS box changes and whenever the device-pixel ratio changes. This sets the intrinsic backing dimensions to CSS size × DPR. It does not install a `ResizeObserver` or watch DPR changes for you.
4. Use `surface.logical_size()` for layout and `CanvasInputListeners::attach` so pointer coordinates use the same logical dimensions. After each successful resize, update the listeners with `set_logical_size`.
5. Build a complete display list in logical CSS-pixel coordinates, call `surface.submit(&display_list)`, then `surface.present(&context, &canvas)`.

`CanvasInputListeners` owns pointer, wheel, keyboard, and focus handlers and removes them when dropped. It attempts pointer capture on pointer-down and releases it on pointer-up/cancel. The application still decides where translated events go (for example, into its widget tree), manages focus, and handles frame scheduling. These listeners do not call `prevent_default`; if the app must suppress a browser default such as page scrolling, it needs a separate appropriate DOM listener (and should verify passive-listener behavior). Pointer coordinates are transformed from the current canvas client rect, so CSS scaling is accounted for.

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

An application normally uses responsive CSS instead of fixed dimensions and observes its layout/DPR changes to call the resize sequence.

## Text input and IME

Use a focused `<textarea>` (it may be visually hidden if the product's interaction model permits that) with `TextInputListeners` to receive committed `TextInput` and IME `ImePreedit` events. Keep this textarea as the browser's actual text-input target; the canvas listener does not automatically mirror key events from a separately focused textarea.

The embedding application must coordinate textarea focus with the active text widget and synchronize the textarea's value, selection, and caret after edits. It must also route emitted text/composition events to the widget runtime. The adapter does not provide caret geometry to the browser, position the OS IME candidate window, or implement a complete keyboard/accessibility strategy. Verify composition and focus behavior in each supported browser/OS combination before relying on it.

## Current boundaries

- Software rendering and Canvas 2D presentation; no GPU backend or worker/offscreen-canvas integration.
- Explicit resize calls; no automatic `ResizeObserver`, DPR-change watcher, or animation scheduler.
- Pointer, wheel, keyboard, focus, text, and composition event adapters; the host app owns event dispatch and browser default-action policy.
- No browser accessibility bridge or screen-reader acceptance evidence. A RIH semantic tree is not itself DOM accessibility support.
- Browser smoke tests are configured in CI. A green browser-job result is required for runtime evidence; wasm compilation alone only proves that the adapter builds.

See [`PRODUCTION_READINESS.md`](PRODUCTION_READINESS.md) for the project-wide support status and remaining acceptance criteria.
