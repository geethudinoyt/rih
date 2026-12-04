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
