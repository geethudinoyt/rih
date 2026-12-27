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
        Color, Easing, Event, KeyEvent, Modifiers, Point, PointerButton, PointerEvent, PointerKind,
        Rect, Signal, Size, Spring,
    };
    pub use rih_layout::{
        AlignItems, Edges, FlexDirection, JustifyContent, LayoutError, LayoutStyle, LayoutTree,
        NodeId,
    };
    pub use rih_render::{
        rasterize, BackdropFilter, Border, BorderRadius, BoxShadow, Brush, DisplayList,
        DrawCommand, Framebuffer, FramebufferError, GradientStop, Image, LinearGradient, Path,
        PathBuilder, PathVerb, RadialGradient, Rasterizer, SemanticAction, SemanticNode,
        SemanticRole, SemanticValidationError, Transform2D,
    };
    pub use rih_text::{
        CaretAffinity, FontId, FontMetrics, FontSlant, FontWeight, GlyphId, GlyphRaster, GlyphRun,
        PositionedGlyph, TextAlignment, TextConstraints, TextDirection, TextError, TextLayout,
        TextLine, TextShaper, TextStyle, TextWrap, ValidatedTextShaper,
    };
    #[cfg(feature = "cosmic-text")]
    pub use rih_text::{CosmicTextShaper, GlyphCacheStats};
    pub use rih_widgets::{
        Avatar, Badge, Button, Card, Checkbox, Chip, Container, CustomCanvas, Divider, Dynamic,
        FrameOutput, ImageView, Link, ListItem, ProgressBar, Scrollable, Slider, Spinner, Switch,
        Tabs, Text, TextField, Tokens, UiApp, Widget,
    };
}

#[cfg(test)]
mod sdk_prelude_tests {
    use crate::prelude::{FramebufferError, LayoutError, NodeId, SemanticValidationError};

    #[test]
    fn sdk_error_types_are_available_from_the_prelude() {
        assert_eq!(
            SemanticValidationError::EmptyId.to_string(),
            "semantic node IDs must not be empty"
        );
        assert_eq!(
            LayoutError::InvalidNodeId(NodeId(8)).to_string(),
            "invalid layout node ID 8"
        );
        assert_eq!(
            FramebufferError::SizeOverflow.to_string(),
            "framebuffer dimensions exceed addressable memory"
        );
    }
}

#[cfg(test)]
mod widget_gallery_tests {
    use super::prelude::*;
    use rih_core::Size;
    use rih_render::{Framebuffer, Rasterizer};

    #[test]
    fn widget_gallery_renders_a_non_empty_frame() {
        let tokens = Tokens::dark();
        let root = Container::new("gallery")
            .with_background(tokens.background)
            .with_style(LayoutStyle {
                direction: FlexDirection::Column,
                align_items: AlignItems::Stretch,
                padding: Edges::all(tokens.space_m),
                gap: tokens.space_s,
                ..LayoutStyle::default()
            })
            .with_child(Text::new("title", "RIH widget gallery").with_size(tokens.text_title))
            .with_child(Button::new("button", "Button").with_tokens(tokens))
            .with_child(Checkbox::new("checkbox", "Checkbox"))
            .with_child(Switch::new("switch"))
            .with_child(ProgressBar::new("progress", 0.5))
            .with_child(Badge::new("badge", "Badge"))
            .with_child(Chip::new("chip", "Chip"))
            .with_child(Card::new("card").with_tokens(tokens))
            .with_child(Divider::horizontal("divider"))
            .with_child(Spinner::new("spinner"))
            .with_child(Avatar::new("avatar", "AB"))
            .with_child(Tabs::new("tabs", ["One", "Two"]))
            .with_child(Scrollable::new("scroll"))
            .with_child(ListItem::new("list-item", "Item"))
            .with_child(Link::new("link", "Link"))
            .with_child(TextField::new("field", "text").with_accessible_label("field"));

        let mut app = UiApp::new(root);
        let frame = app.render_frame(Size::new(640.0, 480.0));
        let mut framebuffer = Framebuffer::new(640, 480);
        framebuffer.clear(tokens.background);
        Rasterizer::new().rasterize(&frame.display_list, &mut framebuffer);

        let non_background = framebuffer
            .pixels
            .chunks(4)
            .filter(|pixel| *pixel != tokens.background.to_rgba8())
            .count();
        assert!(non_background > 1000, "gallery paints widgets");
        assert!(!frame.semantic_root.children.is_empty());
    }
}

#[cfg(all(test, feature = "cosmic-text"))]
mod text_pipeline_tests {
    use std::sync::Arc;

    use super::prelude::{
        CaretAffinity, CosmicTextShaper, Event, KeyEvent, Modifiers, PointerButton, PointerEvent,
        PointerKind, Text, TextConstraints, TextShaper, TextStyle, TextWrap, Widget,
    };
    use rih_core::{Point, Rect, Size};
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
    fn cosmic_shaper_drives_mixed_script_text_field_pointer_affinity() {
        let source = "abc אבג xyz";
        let style = TextStyle {
            font_size: 14.0,
            wrap: TextWrap::NoWrap,
            ..TextStyle::default()
        };
        let shaper = Arc::new(CosmicTextShaper::new());
        let layout = shaper
            .shape(source, &style, TextConstraints::default())
            .unwrap();
        let boundaries = source
            .char_indices()
            .map(|(index, _)| index)
            .chain(std::iter::once(source.len()))
            .collect::<Vec<_>>();
        let upstream = layout
            .caret_positions_for_with_affinity(source, &boundaries, CaretAffinity::Upstream)
            .unwrap();
        let downstream = layout
            .caret_positions_for_with_affinity(source, &boundaries, CaretAffinity::Downstream)
            .unwrap();
        let (index, target) = boundaries
            .iter()
            .copied()
            .zip(upstream.iter().zip(&downstream))
            .find_map(
                |(index, (upstream, downstream))| match (upstream, downstream) {
                    (Some(upstream), Some(downstream))
                        if (upstream.x - downstream.x).abs() > f32::EPSILON
                            || (upstream.y - downstream.y).abs() > f32::EPSILON =>
                    {
                        Some((index, *downstream))
                    }
                    _ => None,
                },
            )
            .expect("mixed-script layout should expose an affinity-distinct boundary");
        assert!(index > 0);

        let field = TextField::new("mixed", source)
            .with_accessible_label("mixed")
            .with_shared_shaper(shaper)
            .with_text_style(style);
        let root = Container::new("root").with_child(field);
        let mut app = UiApp::new(root);
        let frame = app.render_frame(Size::new(400.0, 64.0));
        let bounds = frame.semantic_root.children[0].bounds;
        let scroll_point = layout
            .caret_position_for(source, 0)
            .unwrap()
            .expect("initial text edge should be positioned");
        let pointer = PointerEvent {
            id: 7,
            kind: PointerKind::Mouse,
            position: Point::new(
                bounds.origin.x + 10.0 + target.x - scroll_point.x,
                bounds.origin.y + bounds.size.height * 0.5,
            ),
            button: Some(PointerButton::Primary),
            modifiers: Modifiers::default(),
        };
        assert!(app.dispatch_event(&Event::PointerDown(pointer)));
        let caret = app
            .ime_cursor_area()
            .expect("pointer interaction should focus the shaped TextField");
        let expected_x = bounds.origin.x + 10.0 + target.x - scroll_point.x;
        assert!((caret.origin.x - expected_x).abs() < 1.0);
        assert!(app.dispatch_event(&Event::Key(KeyEvent {
            key: "ArrowLeft".into(),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        })));
        let moved_caret = app.ime_cursor_area().unwrap();
        assert!(moved_caret.origin.x < caret.origin.x);
    }

    #[test]
    fn cosmic_shaper_drives_text_field_rendering_and_semantics() {
        let root = Container::new("root").with_child(
            TextField::new("field", "office café")
                .with_accessible_label("field")
                .with_shaper(CosmicTextShaper::new()),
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
