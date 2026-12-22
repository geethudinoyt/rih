//! Avatar primitive: a circular initials chip.

use rih_core::{Event, Point, Rect};
use rih_layout::LayoutStyle;
use rih_render::{BorderRadius, Brush, DisplayList, DrawCommand, SemanticNode, SemanticRole};

use crate::label::{label_width, push_label};
use crate::theme::Tokens;
use crate::Widget;

const FONT: f32 = 12.0;

/// A circular avatar showing up to two initials of a name.
pub struct Avatar {
    pub id: String,
    pub name: String,
    pub size: f32,
    pub style: LayoutStyle,
    pub tokens: Tokens,
    pub background: Option<Brush>,
}

impl Avatar {
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        let size = 32.0;
        Self {
            id: id.into(),
            name: name.into(),
            size,
            style: LayoutStyle {
                width: Some(size),
                height: Some(size),
                ..LayoutStyle::default()
            },
            tokens: Tokens::dark(),
            background: None,
        }
    }

    pub fn with_size(mut self, size: f32) -> Self {
        if size.is_finite() && size > 0.0 {
            self.size = size;
            self.style.width = Some(size);
            self.style.height = Some(size);
        }
        self
    }

    pub fn with_tokens(mut self, tokens: Tokens) -> Self {
        self.tokens = tokens;
        self
    }

    pub fn with_background(mut self, brush: impl Into<Brush>) -> Self {
        self.background = Some(brush.into());
        self
    }

    /// First character of up to two words, uppercased.
    fn initials(&self) -> String {
        self.name
            .split_whitespace()
            .filter_map(|word| word.chars().next())
            .take(2)
            .collect::<String>()
            .to_uppercase()
    }
}

impl Widget for Avatar {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        self.style
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        list.push(DrawCommand::FillRect {
            rect: bounds,
            brush: self
                .background
                .clone()
                .unwrap_or(Brush::Solid(self.tokens.surface_raised)),
            radius: BorderRadius::all(bounds.size.width.min(bounds.size.height) * 0.5),
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        let initials = self.initials();
        if initials.is_empty() {
            return;
        }
        let width = label_width(&initials, FONT);
        push_label(
            list,
            Point::new(
                bounds.origin.x + (bounds.size.width - width) * 0.5,
                bounds.origin.y + (bounds.size.height - FONT * 1.4) * 0.5,
            ),
            &initials,
            FONT,
            self.tokens.text,
        );
    }

    fn on_event(&mut self, _event: &Event, _bounds: Rect) -> bool {
        false
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new(&self.id, SemanticRole::Image, bounds);
        node.label = Some(self.name.clone());
        node
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_come_from_the_first_two_words() {
        assert_eq!(Avatar::new("a", "Ruthvik Reddy").initials(), "RR");
        assert_eq!(Avatar::new("a", "rih").initials(), "R");
        assert_eq!(Avatar::new("a", "  ").initials(), "");
    }

    #[test]
    fn paints_a_circle_and_names_itself_for_assistive_tech() {
        let avatar = Avatar::new("me", "Ruthvik").with_size(48.0);
        assert_eq!(avatar.layout_style().width, Some(48.0));
        let mut list = DisplayList::new();
        avatar.paint(Rect::new(0.0, 0.0, 48.0, 48.0), &mut list);
        assert!(matches!(
            list.commands().first(),
            Some(DrawCommand::FillRect { radius, .. }) if radius.top_left == 24.0
        ));
        assert_eq!(list.commands().len(), 2);
        assert_eq!(
            avatar.semantic(Rect::ZERO, Vec::new()).label.as_deref(),
            Some("Ruthvik")
        );
    }

    #[test]
    fn empty_name_paints_no_text() {
        let mut list = DisplayList::new();
        Avatar::new("empty", "").paint(Rect::new(0.0, 0.0, 32.0, 32.0), &mut list);
        assert_eq!(list.commands().len(), 1);
    }

    #[test]
    fn background_can_be_overridden() {
        let avatar = Avatar::new("me", "R").with_background(rih_core::Color::WHITE);
        assert_eq!(
            avatar.background,
            Some(Brush::Solid(rih_core::Color::WHITE))
        );
    }
}
