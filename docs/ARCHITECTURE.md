# RIH Architecture Blueprint

## Core Philosophy

1. **Zero-Dependency, First-Principles Engineering**
   RIH builds its own reactive engine, layout engine, 2D renderer, styling system, widget library, and visual designer in pure Rust (`std`-only wherever possible). External bindings are used *only* at the thin OS/hardware boundary (Win32, Cocoa, Wayland/X11, Android NDK, iOS UIKit, Web Canvas/WebGPU).
2. **Web-Grade Visual Polish + Custom Drawing Freedom**
   Modern web interfaces look great because of rich visual primitives. RIH bakes linear/radial gradients, layered shadows, per-corner radii, backdrop blur, transforms, and a first-class **Vector Path / Custom Canvas API** into `rih-render` so developers never feel boxed in by "boring" stock widgets.
3. **AI-Native UI Protocol**
   Every widget emits a structured **Semantic Node** (role, label, state, bounds, callable actions), making RIH screens natively readable, testable, and operable by AI coding agents and in-app assistants.
4. **Total Engineering Freedom (Zero Lock-In)**
   Use drag-and-drop in `rih-studio`, write declarative Rust, or drop straight down to custom layout math and raw `DisplayList` draw commands on any widget—all in the same application.
5. **Cross-Platform by Default**
   - **Desktop (Windows, macOS, Linux):** Native windowing + GPU renderer
   - **Mobile (Android, iOS):** Touch/gesture pipeline, mobile IME, safe-area insets
   - **Web (WASM):** HTML5 Canvas / WebGPU backend via `rih-web`

## Current Implementation Status (Prototype)

The workspace currently provides an initial core/event/signal layer, an arena-backed Flexbox-style layout tree, a `DisplayList`, style and semantic primitives, an early widget runtime with Tab focus traversal, keyboard activation, topmost-first pointer targeting, and operable semantic Click/Focus actions, plus a deterministic pure-Rust software rasterizer. The software backend supports rounded rectangle fills, solid/linear/radial brushes, soft box shadows, antialiased per-corner rounded borders and transformed rounded clip stacks, even-odd vector path fills, round-ended/joined path strokes, flattened quadratic/cubic curves and circular arcs, nested layer group opacity and affine transforms, a compact 5×7 fallback font, and backdrop filters using a separable box-blur approximation capped at 128 raster pixels. Non-unit-opacity layers use lazily allocated, cropped RGBA surfaces sized to conservative transformed paint/effect bounds, including backdrop-blur sampling halos; buffers are recycled across compatible surfaces during a render call. A layer whose content spans the viewport can still require full-size storage. Backdrop-filter scratch buffers are reused between filter passes. Transformed rounded clips are evaluated in local coordinates, with axis-aligned bounds used only for culling. Backdrop filters sample the active render target, so a filter inside an isolated opacity layer does not yet sample its parent surface. The blur pass skips floating-point premultiplication for fully opaque source pixels; its fast path is checked against the general formula across all 256 alpha values.

Antialiased even-odd path fills preserve the renderer's 4×4 subpixel sampling and clip tests, but compute sorted edge crossings once per subpixel scanline and sweep across pixels instead of rewalking every path edge for every sample. Strokes build conservative, expanded segment bounds, select possible contributors per raster row, and retain the exact point-to-segment distance calculation for those candidates. Layer compositing processes the intersecting row spans directly; opaque destination blending uses a separately parity-tested fast path. Path indexing falls back to its point-sampled implementation if temporary storage cannot be reserved. The public `Rasterizer` context retains compatible layer surfaces and filter scratch across frames; its layer pool is capped at 16 buffers/32 MiB, and `clear_cache` releases cached capacity. The free `rasterize` entry point remains stateless for compatibility. Run dependency-free optimized comparisons with the `path_fill`, `path_stroke`, `rect_layers`, `rasterizer_reuse`, and `renderer_primitives` benches (optionally pass a frame count after `--`). The reuse bench instruments allocation calls and requested bytes per frame; its timing includes that instrumentation, so use the other benches for timing comparisons. The primitives bench covers gradients, nested rounded clips, shadow/no-shadow card pairs, fallback text, backdrop-filter radius/extent sweeps, and a mixed dashboard workload after warming a reusable `Rasterizer`.

This is a working engine prototype suitable for experiments and early application development, **not a production-ready GUI toolkit**. The workspace has a reactive/event core, defensive Flexbox-style layout, a software 2D renderer, a widget runtime with button and single-line text editing, an optional Cosmic Text shaping backend, and a semantic-tree model with explicit `TextField::with_accessible_label` naming and `SemanticNode::validate_accessible_tree` checks so unnamed controls/images and visual-placeholder-as-label mistakes can be caught. Text editing includes grapheme-aware navigation/deletion, selection, undo/redo, clipboard hooks, IME preedit/commit handling, and shaped caret/selection support; OS-level candidate-window and native clipboard/IME behavior still require real-device acceptance. The Winit/Softbuffer desktop backend has CI smoke coverage for keyboard, pointer, clipboard, focus, resize, and presentation on Linux/Xvfb; macOS and Windows compile/runtime smoke jobs exist, but they do not establish full OS-version support or live multi-monitor DPI behavior. `rih-web` now has a Canvas 2D software surface, browser input/resize and textarea adapters, a demo, and Chrome browser smoke coverage. Expanded Chrome and Firefox browser suites, including widget-to-DOM description propagation, pass in CI run `47564115660`; layout alignment, selection/IME integration, and screen-reader/keyboard-only acceptance remain open. Android/iOS backends are absent. `rih-studio` provides an editable design tree and a [version-1 flat-JSON persistence prototype](STUDIO_SCHEMA.md), but no interactive editor, migrations, or stable cross-release schema policy. The built-in 5×7 font remains a deterministic fallback, not a system typography replacement. CI and local tests make the engine usable for prototyping; they do not establish production support, stable APIs, complete accessibility, or performance/memory guarantees.

## Text Shaping Boundary

`rih-text` is the default-dependency-light home for text style, constraints, font/glyph identifiers, positioned glyph runs, line metrics, and the `TextShaper` contract. Shapers return glyph cluster offsets as UTF-8 byte positions and logical-pixel advances; `TextLayout::validate_for` checks ranges and finite geometry before a layout is consumed. `ValidatedTextShaper` wraps any provider to validate both requests and returned layouts at the boundary. The optional `cosmic-text` feature provides system-font shaping, fallback, bidi runs, line layout, and Swash grayscale glyph masks; it is not enabled by default. Callers can attach a validated layout with `Text::with_layout`; the widget emits `DrawTextLayout`, retaining the original source alongside glyph runs. The software renderer paints positioned glyph masks when every glyph in the layout has a valid mask. If a mask is unavailable (for example, for unsupported color glyph content), it preserves deterministic output by drawing source characters with the built-in 5×7 fallback. Invalid or unsupported layouts fall back to the existing `DrawText` command.

## Accessibility Bridge

`rih-desktop` publishes the semantic tree to platform assistive technology through
[AccessKit](https://accesskit.dev) (`accesskit_winit`). The bridge maps each
`SemanticNode` onto an AccessKit node - role, name, description, value, bounds,
actions - under a synthetic window node, and routes screen-reader action requests
back into `UiApp` (`Click`, `Focus`, `SetValue`, `Scroll`). The tree is republished on
every presented frame with the focused node, so focus and value changes reach the
bridge without extra plumbing; mapping runs only while a client is active.

The rejected alternative was a hand-rolled bridge: writing and maintaining separate
UIA, NSAccessibility and AT-SPI implementations by ourselves. That is three
platform protocols to own, each needing manual screen-reader acceptance, and none of
them is testable in this repository. AccessKit already provides all three behind one
Rust API and is the de facto standard for non-web toolkits.

## Frame Pipeline

```text
User / Agent Input (Mouse / Touch / Keyboard / Agent Action)
        │
        ▼
  Platform Shell (Desktop / Mobile / Web)
        │
        ▼
  Event Dispatch & Hit Testing (rih-core + rih-layout)
        │
        ▼
  Fine-Grained Reactive Update (Signals in rih-core)
        │
        ▼
  Arena Flexbox Layout Pass (rih-layout → Computed Rects)
        │
        ▼
  Paint Pass (rih-widgets → DisplayList + SemanticTree in rih-render)
        │
        ▼
  GPU / Software / Canvas Backend Renders Frame
```
