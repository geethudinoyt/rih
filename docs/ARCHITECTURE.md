# RIH Architecture Blueprint

## Design Principles

1. **Pure Rust Core, Thin Platform Shells**
   All layout, state, widget logic, and draw-list generation live in platform-independent Rust crates (`rih-core`, `rih-layout`, `rih-render`, `rih-widgets`). Platform backends only provide a surface, input events, and system integrations.
2. **Fine-Grained Reactivity**
   `rih-core` uses lightweight reactive signals so updating a single value only re-layouts and repaints the affected subtree.
3. **Declarative + Visual Two-Way Sync**
   Every widget tree can be represented both in ergonomic Rust code and in a serializable UI schema (`rih-studio`), enabling real-time drag-and-drop editing without locking developers into a proprietary format.
4. **Cross-Platform by Default**
   - **Desktop (Windows, macOS, Linux):** Native windowing + GPU renderer
   - **Mobile (Android, iOS):** Touch/gesture pipeline, mobile IME, safe-area insets
   - **Web (WASM):** HTML5 Canvas / WebGPU backend via `rih-web`

## Data Flow

```text
User Input (Mouse / Touch / Keyboard)
        │
        ▼
  Platform Shell (Desktop / Mobile / Web)
        │
        ▼
  Event Dispatch & Hit Testing (rih-core + rih-layout)
        │
        ▼
  Reactive State Update (Signals in rih-core)
        │
        ▼
  Layout Pass (rih-layout → Rects)
        │
        ▼
  Paint Pass (rih-widgets → DisplayList in rih-render)
        │
        ▼
  GPU / Canvas Backend Renders Frame
```
