//! Text display widget.

use rih_core::{Color, Event, Point, Rect};
use rih_layout::LayoutStyle;
use rih_render::{DisplayList, DrawCommand, SemanticNode, SemanticRole};

use crate::Widget;

/// A simple text label widget.
#[derive(Debug, Clone)]
pub struct Text {
    pub id: String,
    pub content: String,
    pub color: Color,
    pub font_size: f32,
    pub style: LayoutStyle,
}

impl Text {
    pub fn new(id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            content: content.into(),
            color: Color::WHITE,
            font_size: 16.0,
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
}

impl Widget for Text {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        self.style
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        list.push(DrawCommand::DrawText {
            origin: Point::new(bounds.origin.x, bounds.origin.y),
            text: self.content.clone(),
            color: self.color,
            font_size: self.font_size,
        });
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
