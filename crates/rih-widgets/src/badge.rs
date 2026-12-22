//! Badge primitive: a small pill label for counts and states.

use rih_core::{Event, Point, Rect};
use rih_layout::{AlignItems, LayoutStyle};
use rih_render::{BorderRadius, Brush, DisplayList, DrawCommand, SemanticNode, SemanticRole};

use crate::label::{label_width, push_label};
use crate::theme::Tokens;
use crate::Widget;

const FONT: f32 = 11.0;
const PAD_X: f32 = 7.0;

/// A compact, non-interactive label pill.
pub struct Badge {
    pub id: String,
    pub label: String,
    pub style: LayoutStyle,
    pub tokens: Tokens,
    /// Pill background; defaults to the accent color.
    pub background: Option<Brush>,
    pub text_color: Option<rih_core::Color>,
}

impl Badge {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            style: LayoutStyle {
                height: Some(20.0),
                align_items: AlignItems::Center,
                ..LayoutStyle::default()
            },
            tokens: Tokens::dark(),
            background: None,
            text_color: None,
        }
    }

    pub fn with_tokens(mut self, tokens: Tokens) -> Self {
        self.tokens = tokens;
        self
    }

    pub fn with_background(mut self, brush: impl Into<Brush>) -> Self {
        self.background = Some(brush.into());
        self
    }

    pub fn with_text_color(mut self, color: rih_core::Color) -> Self {
        self.text_color = Some(color);
        self
    }
}

impl Widget for Badge {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        let mut style = self.style;
        if style.width.is_none() {
            style.width = Some(label_width(&self.label, FONT) + PAD_X * 2.0);
        }
        style
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        list.push(DrawCommand::FillRect {
            rect: bounds,
            brush: self
                .background
                .clone()
                .unwrap_or(Brush::Solid(self.tokens.accent)),
            radius: BorderRadius::all(bounds.size.height * 0.5),
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        let text_y = bounds.origin.y + (bounds.size.height - FONT * 1.4).max(0.0) * 0.5;
        push_label(
            list,
            Point::new(bounds.origin.x + PAD_X, text_y),
            &self.label,
            FONT,
            self.text_color.unwrap_or(self.tokens.on_accent),
        );
    }

    fn on_event(&mut self, _event: &Event, _bounds: Rect) -> bool {
        false
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new(&self.id, SemanticRole::Text, bounds);
        node.label = Some(self.label.clone());
        node
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paints_a_pill_and_a_label_and_sizes_to_its_text() {
        let badge = Badge::new("count", "12 new");
        let mut list = DisplayList::new();
        badge.paint(Rect::new(0.0, 0.0, 60.0, 20.0), &mut list);
        assert!(matches!(
            list.commands().first(),
            Some(DrawCommand::FillRect { radius, .. }) if radius.top_left == 10.0
        ));
        assert_eq!(list.commands().len(), 2);

        let width = badge.layout_style().width.unwrap();
        assert!(width > PAD_X * 2.0);

        let node = badge.semantic(Rect::ZERO, Vec::new());
        assert_eq!(node.label.as_deref(), Some("12 new"));
    }
}
