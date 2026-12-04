# RIH — Rust Interface Harness

**RIH** (*Rust Interface Harness*) is a batteries-included, cross-platform native GUI framework written in pure Rust — designed for **Desktop (Windows, macOS, Linux)**, **Mobile (Android, iOS)**, and **Web (WASM)**, complete with a **Visual Form Designer (`rih-studio`)**.

## Vision

Write one clean Rust codebase and ship blazing-fast, memory-safe native applications everywhere:
- **Zero webview bloat** — custom GPU-accelerated 2D rendering pipeline
- **Batteries included** — reactive state, layout engine, theming, standard widgets, dialogs, and accessibility
- **Visual Form Designer (`rih-studio`)** — drag-and-drop UI builder with two-way Rust code/schema sync, built using RIH itself
- **True cross-platform** — Desktop, Mobile, and WebAssembly sharing one unified core

## Workspace Architecture

| Crate | Purpose |
| --- | --- |
| `rih` | Main umbrella SDK crate (re-exports core, layout, render, widgets) |
| `rih-core` | Reactive signals, geometry primitives, events, theme tokens, app lifecycle |
| `rih-layout` | Custom Flexbox & Grid layout engine |
| `rih-render` | Platform-agnostic 2D scene graph & GPU draw command list |
| `rih-widgets` | Standard widget library (Button, Text, Input, Container, Table, Modal, etc.) |
| `rih-studio` | Visual Form Designer & two-way UI schema |
| `rih-web` | WebAssembly (WASM) backend targeting HTML5 Canvas / WebGPU |

## Roadmap

- [x] **Phase 0:** Workspace setup, architecture blueprint, GitHub Actions CI
- [ ] **Phase 1:** `rih-core` (reactive signals, geometry, theme) & `rih-layout` (Flexbox engine + unit tests)
- [ ] **Phase 2:** `rih-render` (2D scene graph, software/GPU renderer) & `rih-widgets` (core widget kit)
- [ ] **Phase 3:** `rih-studio` (Visual Form Designer MVP + live preview)
- [ ] **Phase 4:** `rih-web` (WASM playground & live browser demos)
- [ ] **Phase 5:** Mobile platform backends (Android & iOS touch/IME/safe-area support)
