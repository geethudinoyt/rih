//! RIH — Rust Interface Harness
//!
//! Umbrella crate re-exporting core primitives, layout, rendering, and widgets.

pub use rih_core as core;
pub use rih_layout as layout;
pub use rih_render as render;
pub use rih_text as text;
pub use rih_widgets as widgets;

pub mod prelude {
    pub use rih_core::{
        Color, Event, KeyEvent, Modifiers, Point, PointerButton, PointerEvent, PointerKind, Rect,
        Signal, Size,
    };
    pub use rih_layout::{
        AlignItems, Edges, FlexDirection, JustifyContent, LayoutStyle, LayoutTree, NodeId,
    };
    pub use rih_render::{
        rasterize, BackdropFilter, Border, BorderRadius, BoxShadow, Brush, DisplayList,
        DrawCommand, Framebuffer, GradientStop, LinearGradient, Path, PathBuilder, RadialGradient,
        Rasterizer, SemanticAction, SemanticNode, SemanticRole, Transform2D,
    };
    pub use rih_text::{
        FontId, FontMetrics, FontSlant, FontWeight, GlyphId, GlyphRun, PositionedGlyph,
        TextAlignment, TextConstraints, TextDirection, TextError, TextLayout, TextLine, TextShaper,
        TextStyle, TextWrap, ValidatedTextShaper,
    };
    pub use rih_widgets::{Button, Container, CustomCanvas, FrameOutput, Text, UiApp, Widget};
}
