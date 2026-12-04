//! Text display widget.

use rih_core::{Color, Event, Point, Rect};
use rih_layout::LayoutStyle;
use rih_render::{DisplayList, DrawCommand, SemanticNode, SemanticRole};
use rih_text::TextLayout;

use crate::Widget;

/// A simple text label widget.
#[derive(Debug, Clone)]
pub struct Text {
    pub id: String,
    pub content: String,
    pub color: Color,
    pub font_size: f32,
    /// Optional shaped layout supplied by a [`rih_text::TextShaper`].
    pub layout: Option<TextLayout>,
    pub style: LayoutStyle,
}

impl Text {
    pub fn new(id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            content: content.into(),
            color: Color::WHITE,
            font_size: 16.0,
            layout: None,
            style: LayoutStyle {
                height: Some(24.0),
                ..Default::default()
            },
        }
    }

    pub fn with_color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    pub fn with_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        self
    }

    /// Attaches a shaped layout. Invalid or stale ranges are ignored at paint time and fall back
    /// to the deterministic text command.
    pub fn with_layout(mut self, layout: TextLayout) -> Self {
        self.layout = Some(layout);
        self
    }
}

impl Widget for Text {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        self.style
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        let origin = Point::new(bounds.origin.x, bounds.origin.y);
        if let Some(layout) = self.layout.as_ref().filter(|layout| {
            layout.validate_for(&self.content).is_ok()
                && (!layout.lines.is_empty() || self.content.is_empty())
        }) {
            list.push(DrawCommand::DrawTextLayout {
                origin,
                text: self.content.clone(),
                layout: layout.clone(),
                color: self.color,
                fallback_font_size: self.font_size,
            });
        } else {
            list.push(DrawCommand::DrawText {
                origin,
                text: self.content.clone(),
                color: self.color,
                font_size: self.font_size,
            });
        }
    }

    fn on_event(&mut self, _event: &Event, _bounds: Rect) -> bool {
        false
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new(&self.id, SemanticRole::Text, bounds);
        node.label = Some(self.content.clone());
        node
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rih_core::Size;
    use rih_text::{FontMetrics, TextLine};

    fn single_line_layout(source_len: usize) -> TextLayout {
        TextLayout {
            size: Size::new(6.0, 9.0),
            metrics: FontMetrics {
                ascent: 7.0,
                descent: 2.0,
                line_gap: 0.0,
            },
            lines: vec![TextLine {
                source_range: 0..source_len,
                baseline: 7.0,
                advance: 6.0,
                runs: Vec::new(),
            }],
        }
    }

    #[test]
    fn text_widget_emits_valid_shaped_layout_command() {
        let widget = Text::new("label", "A").with_layout(single_line_layout(1));
        let mut list = DisplayList::new();

        widget.paint(Rect::new(2.0, 3.0, 20.0, 12.0), &mut list);

        assert!(matches!(
            list.commands().first(),
            Some(DrawCommand::DrawTextLayout { .. })
        ));
    }

    #[test]
    fn text_widget_falls_back_when_shaped_layout_is_invalid() {
        let widget = Text::new("label", "A").with_layout(single_line_layout(2));
        let mut list = DisplayList::new();

        widget.paint(Rect::new(2.0, 3.0, 20.0, 12.0), &mut list);

        assert!(matches!(
            list.commands().first(),
            Some(DrawCommand::DrawText { .. })
        ));
    }

    #[test]
    fn text_widget_falls_back_when_nonempty_text_has_no_layout_lines() {
        let empty_layout = TextLayout::default();
        let widget = Text::new("label", "A").with_layout(empty_layout);
        let mut list = DisplayList::new();

        widget.paint(Rect::new(2.0, 3.0, 20.0, 12.0), &mut list);

        assert!(matches!(
            list.commands().first(),
            Some(DrawCommand::DrawText { .. })
        ));
    }
}
