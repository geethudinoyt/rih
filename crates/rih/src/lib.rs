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
    #[cfg(feature = "cosmic-text")]
    pub use rih_text::CosmicTextShaper;
    pub use rih_text::{
        FontId, FontMetrics, FontSlant, FontWeight, GlyphId, GlyphRaster, GlyphRun,
        PositionedGlyph, TextAlignment, TextConstraints, TextDirection, TextError, TextLayout,
        TextLine, TextShaper, TextStyle, TextWrap, ValidatedTextShaper,
    };
    pub use rih_widgets::{
        Button, Container, CustomCanvas, FrameOutput, Text, TextField, UiApp, Widget,
    };
}

#[cfg(all(test, feature = "cosmic-text"))]
mod text_pipeline_tests {
    use super::prelude::{CosmicTextShaper, Text, TextConstraints, TextShaper, TextStyle, Widget};
    use rih_core::{Rect, Size};
    use rih_render::{DisplayList, DrawCommand};
    use rih_widgets::{Container, TextField, UiApp};

    #[test]
    fn cosmic_shaped_layout_reaches_the_text_display_list() {
        let shaper = CosmicTextShaper::new();
        let content = "A café";
        let layout = shaper
            .shape(content, &TextStyle::default(), TextConstraints::default())
            .unwrap();
        let widget = Text::new("sample", content).with_layout(layout);
        let mut display_list = DisplayList::new();

        widget.paint(Rect::new(0.0, 0.0, 120.0, 24.0), &mut display_list);

        assert!(matches!(
            display_list.commands().first(),
            Some(DrawCommand::DrawTextLayout { .. })
        ));
    }

    #[test]
    fn cosmic_shaper_drives_text_field_rendering_and_semantics() {
        let root = Container::new("root").with_child(
            TextField::new("field", "office café").with_shaper(CosmicTextShaper::new()),
        );
        let mut app = UiApp::new(root);
        let frame = app.render_frame(Size::new(300.0, 60.0));

        assert!(frame
            .display_list
            .commands()
            .iter()
            .any(|command| matches!(command, DrawCommand::DrawTextLayout { .. })));
        assert_eq!(
            frame.semantic_root.children[0].value.as_deref(),
            Some("office café")
        );
    }
}
