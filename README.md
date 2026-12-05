# RIH — Rust Interface Harness

![A dashboard rendered entirely by the RIH software rasterizer](docs/hero.png)

*Every pixel above — the gradients, soft shadows, area chart, ring gauge and the backdrop blur behind the glass card — was painted by `rih-render`'s pure-Rust software rasterizer. No GPU, no image crates, no font files. Regenerate it with `cargo run -p rih --example hero -- docs/hero.png`.*

**RIH** is an early-stage Rust GUI framework project aiming to support Desktop (Windows, macOS, Linux), Mobile (Android, iOS), and WebAssembly, with a visual designer (`rih-studio`) planned as part of the framework. The repository contains foundational core, layout, software-rendering, widget-runtime prototypes, and an initial native desktop window backend; it is **not yet a production GUI framework**. GPU rendering, mobile backends, and several platform services remain unimplemented; the WebAssembly backend is an early software-rendered prototype.

## Project goals

- Build a Rust-first UI framework with no third-party runtime dependencies in its core.
- Offer reactive state, cross-platform input primitives, layout, widgets, and an inspectable semantic UI tree.
- Support polished styling and a custom vector Canvas API.
- Provide a visual form designer with Rust/schema synchronization.
- Keep platform-specific code at narrow OS, hardware, or browser boundaries.

## Workspace

| Crate | Current role |
| --- | --- |
| `rih` | Umbrella SDK and prelude re-exports |
| `rih-core` | Geometry, color, reactive signals, and unified input events |
| `rih-text` | Backend-neutral text contracts and validating adapter; optional Cosmic Text shaping behind `cosmic-text` feature |
| `rih-layout` | Arena-backed Flexbox-style layout engine |
| `rih-render` | Display list, style primitives, vector paths, semantic nodes, and pure-Rust software rasterizer |
| `rih-widgets` | Initial widget tree/runtime with Container, Button, Text, editable TextField, and CustomCanvas |
| `rih-studio` | Editable design-tree prototype with versioned flat-JSON persistence ([schema notes](docs/STUDIO_SCHEMA.md)); interactive editor, preview, and stable schema policy are not implemented yet |
| `rih-web` | WASM software-rendered canvas surface, device-pixel-ratio sizing, canvas input listeners, and textarea text/IME adapters; embedding integration and browser accessibility are incomplete |
| `rih-desktop` | Winit desktop event loop and Softbuffer software presentation adapter |

## Current renderer support

The software rasterizer currently draws rounded rectangles, solid/linear/radial fills, soft box shadows, rounded borders, per-corner rounded clipping, vector path fills/strokes (including flattened quadratic/cubic curves and circular arcs), nested layer group opacity and affine transforms, backdrop filters, a deterministic built-in 5×7 text fallback, and optional grayscale glyph-mask rendering for complete positioned-glyph runs. The widget runtime supports Tab/Shift-Tab focus traversal, Enter/Space button activation, visible focus rings, focused semantic state, semantic Click/Focus action dispatch, pointer focus, and topmost-first pointer targeting. Non-unit-opacity layers use lazily allocated, cropped RGBA surfaces sized to conservative transformed paint/effect bounds, including blur sampling halos; surfaces are recycled during a render call, and layers spanning the viewport may still need full-size storage. The reusable `Rasterizer` retains compatible layer surfaces and filter scratch across frames; the free `rasterize` function retains scratch only within one call. Transformed rounded clips are evaluated in local coordinates with axis-aligned bounds used only for culling. Backdrop blur is a separable box-filter approximation capped at 128 raster pixels and samples the active render target; inside an isolated opacity layer it does not yet blur the parent surface. The fallback maps lowercase Latin letters to uppercase glyphs and unsupported characters to `?`; it is intended for demos/tests, not production typography.

Path fills retain the 4×4 antialiasing pattern and even-odd semantics while using sorted scanline edge crossings to avoid repeating full edge walks for every pixel sample. Path strokes conservatively cull distant segments per row and still evaluate exact point-to-segment distances for candidates. Layer compositing walks overlapping rows without per-pixel coordinate division, and opaque destination pixels use a parity-tested fast blend path. Use the reusable `rih_render::Rasterizer` in frame loops to retain filter scratch and up to 16 opacity-layer buffers (32 MiB total) across calls; call `clear_cache` to release them. The free `rasterize` function remains a one-shot convenience API. Path indexing falls back to the point-sampled implementation if its temporary storage cannot be reserved. Compare direct and opacity-layer cases with the dependency-free release benchmarks: `cargo bench -p rih-render --bench path_fill`, `cargo bench -p rih-render --bench path_stroke`, `cargo bench -p rih-render --bench rect_layers`, `cargo bench -p rih-render --bench rasterizer_reuse`, and `cargo bench -p rih-render --bench renderer_primitives`. The reuse bench reports allocation calls and requested bytes per frame; its global allocator instrumentation affects timings, so use the other benches for timing comparisons. The primitives bench times gradient tiles, nested rounded clips, shadow/no-shadow card pairs, fallback text, backdrop-filter radius/extent sweeps against an unfiltered baseline, and a mixed dashboard scene after warming a reusable `Rasterizer`.

For a frame loop, keep one rasterizer and clear the framebuffer yourself before each render:

```rust
let mut rasterizer = rih_render::Rasterizer::new();
let mut framebuffer = rih_render::Framebuffer::new(800, 600);
loop {
    framebuffer.clear(rih_core::Color::BLACK);
    rasterizer.rasterize(&display_list, &mut framebuffer);
    // Present framebuffer.pixels through the chosen platform backend.
}
```

Not implemented yet: GPU acceleration, native OS accessibility bridges and manual assistive-technology acceptance (the Web DOM mirror is still a prototype), advanced window management (menus/multiple windows), and the interactive Studio. Text editing already includes grapheme-aware navigation/deletion, clipboard shortcuts, undo/redo, IME preedit/commit handling, and shaping-aware caret/selection geometry in the widget/runtime layers; native OS IME candidate positioning and end-to-end browser text-control synchronization still need platform integration and acceptance testing. These remaining items are not implied by the internal semantic tree or input adapters.

## Native desktop preview

The `rih-desktop` crate provides a Winit window/event loop and presents RIH's software-rendered framebuffer with Softbuffer. It translates pointer, touch, wheel, keyboard, modifiers, focus, resize, and IME events into `rih-core::Event`; UI coordinates are DPI-independent, with the display list scaled at presentation. The `TextField` supports grapheme-aware editing, selection, clipboard shortcuts, undo/redo, IME preedit, and semantic value updates. Try the runnable example with `cargo run -p rih-desktop --example basic`. CI includes an Xvfb keyboard/pointer/clipboard/focus/resize/presentation smoke at static 100% and 150% scale, plus native resize/presentation smoke runs on macOS and Windows. This does not establish full native IME or accessibility support.

## WebAssembly backend

`rih-web` can rasterize a display list into a reusable framebuffer, present it through Canvas 2D, and expose owned adapters for canvas pointer/wheel/keyboard/focus events, resize/DPR notifications, and textarea text/IME events. It includes UTF-8/UTF-16 selection conversion and textarea focus/value/selection sync helpers. The embedding app must provide layout and frame scheduling, apply observed resize changes to the surface, forward core events, and connect textarea state to the active text field. A minimal browser demo can be built from `crates/rih-web/examples/web_demo.rs`. This is an integration prototype, not a production browser backend. See the [WebAssembly integration guide](docs/WEB_BACKEND.md) for build/run commands, lifecycle, and limitations.

## Development checks

GitHub Actions runs:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo clippy -p rih-text --all-targets --features cosmic-text -- -D warnings
cargo test -p rih-text --features cosmic-text
cargo test -p rih --features cosmic-text
cargo check -p rih-web --target wasm32-unknown-unknown
cargo clippy -p rih-web --target wasm32-unknown-unknown --all-targets -- -D warnings
```

CI additionally checks the committed hero image, builds and runs native resize/presentation smokes on macOS and Windows, exercises Linux desktop input/presentation under Xvfb at static 100% and 150% scale, and runs the `rih-web` wasm-bindgen browser suite in headless Chrome and Firefox; both browser jobs passed in run `47564115660`. This is evidence for the exercised cases, not full backend or accessibility acceptance. Browser testing requires the wasm32 target, `wasm-bindgen-test-runner`, Chrome/Firefox, and their drivers; the workflow installs these. The local sandbox may not have a browser, so local compilation alone is not browser-runtime evidence.

## Roadmap

- [x] Workspace foundation and GitHub Actions CI
- [x] Core geometry, colors, reactive signals, unified input events, and initial Flexbox tree
- [x] Initial DisplayList, style primitives, semantic nodes, software rasterizer, and widget runtime
- [x] Reuse backdrop-filter scratch and bounded opacity-layer buffers across frames; add deterministic pixel goldens
- [x] Bound opacity-layer surfaces to conservative transformed paint/effect bounds
- [x] Add radial-gradient, transformed-clip/effect, and invalid-input coverage; measure cross-frame scratch allocations
- [x] Add representative renderer benchmark scenes for gradients, nested clips, shadows, fallback text, backdrop filters, and a mixed dashboard
- [x] Fast-path premultiplication of fully opaque backdrop-filter samples with exact parity tests
- [ ] Further optimize the measured soft-shadow and mixed-dashboard hotspots
- [x] Add zero-dependency text style/layout types and a backend-neutral `TextShaper` contract; keep the deterministic fallback
- [x] Thread caller-supplied shaped layouts through `Text` and the display list while preserving bitmap fallback
- [x] Add an opt-in Cosmic Text shaper for system-font shaping and layout
- [x] Rasterize and render positioned glyph masks; keep the deterministic bitmap font as fallback
- [x] Add the initial Winit/Softbuffer desktop window, software presentation, and core input adapter
- [x] Add initial Tab/Shift-Tab focus traversal, keyboard button activation, and operable semantic Click/Focus actions
- [ ] Expand widget coverage, implement native OS accessibility bridges, complete Web DOM mirror acceptance, and validate native/browser text input (including IME and focus/value/selection synchronization)
- [ ] Add native screen-reader acceptance and broaden automated visual/backend regression coverage
- [ ] Interactive `rih-studio` with live preview and code/schema synchronization
- [x] Initial Web/WASM software canvas and DOM input/IME adapters; headless browser smoke tests are in CI
- [ ] Complete Web embedding/accessibility integration and validate browser runtime behavior before claiming support
- [ ] Android/iOS platform backends

See [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) for the design blueprint and implementation boundaries. See [`docs/PRODUCTION_READINESS.md`](docs/PRODUCTION_READINESS.md) for release acceptance criteria, [`docs/SUPPORT_MATRIX.md`](docs/SUPPORT_MATRIX.md) for the current CI verification matrix, and [`docs/PERFORMANCE_BASELINE.md`](docs/PERFORMANCE_BASELINE.md) for a local, non-normative renderer baseline.
