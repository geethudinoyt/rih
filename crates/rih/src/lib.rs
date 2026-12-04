//! RIH — Rust Interface Harness
//!
//! Umbrella crate re-exporting core primitives, layout, rendering, and widgets.

pub use rih_core as core;
pub use rih_layout as layout;
pub use rih_render as render;
pub use rih_widgets as widgets;

pub mod prelude {
    pub use rih_core::{
        Color, Event, KeyEvent, Modifiers, Point, PointerButton, PointerEvent, PointerKind, Rect,
        Signal, Size,
    };
    pub use rih_layout::{
        AlignItems, Edges, FlexDirection, JustifyContent, LayoutStyle, LayoutTree, NodeId,
    };
    pub use rih_render::{DisplayList, DrawCommand};
    pub use rih_widgets::{Button, Widget};
}
