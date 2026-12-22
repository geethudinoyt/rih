//! Card primitive: a raised surface that groups content.

use rih_core::{Event, Rect};
use rih_layout::{Edges, FlexDirection, LayoutStyle};
use rih_render::{Brush, DisplayList, DrawCommand, SemanticNode, SemanticRole};

use crate::theme::Tokens;
use crate::Widget;

/// A padded, rounded surface with an optional elevation shadow.
pub struct Card {
    pub id: String,
    pub style: LayoutStyle,
    pub tokens: Tokens,
    pub children: Vec<Box<dyn Widget>>,
    pub elevated: bool,
    accessible_label: Option<String>,
}

impl Card {
    pub fn new(id: impl Into<String>) -> Self {
        let tokens = Tokens::dark();
        Self {
            id: id.into(),
            style: LayoutStyle {
                direction: FlexDirection::Column,
                padding: Edges::all(tokens.space_l),
                gap: tokens.space_s,
                auto_size: true,
                ..LayoutStyle::default()
            },
            tokens,
            children: Vec::new(),
            elevated: true,
            accessible_label: None,
        }
    }

    pub fn with_tokens(mut self, tokens: Tokens) -> Self {
        self.tokens = tokens;
        self
    }

    pub fn with_style(mut self, style: LayoutStyle) -> Self {
        self.style = style;
        self
    }

    pub fn with_child(mut self, child: impl Widget + 'static) -> Self {
        self.children.push(Box::new(child));
        self
    }

    pub fn flat(mut self) -> Self {
        self.elevated = false;
        self
    }

    pub fn with_accessible_label(mut self, label: impl Into<String>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }
}

impl Widget for Card {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        self.style
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        list.push(DrawCommand::FillRect {
            rect: bounds,
            brush: Brush::Solid(self.tokens.surface),
            radius: self.tokens.radius_l,
            border: None,
            shadows: if self.elevated {
                vec![self.tokens.elevation_low()]
            } else {
                Vec::new()
            },
            backdrop: None,
        });
    }

    fn on_event(&mut self, _event: &Event, _bounds: Rect) -> bool {
        false
    }

    fn semantic(&self, bounds: Rect, children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new(&self.id, SemanticRole::Container, bounds);
        node.label.clone_from(&self.accessible_label);
        node.children = children;
        node
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Text;

    #[test]
    fn paints_one_surface_with_elevation_and_groups_children() {
        let card = Card::new("panel")
            .with_child(Text::new("title", "Hello"))
            .with_accessible_label("Summary");
        let mut list = DisplayList::new();
        card.paint(Rect::new(0.0, 0.0, 200.0, 120.0), &mut list);
        match list.commands() {
            [DrawCommand::FillRect { shadows, .. }] => assert_eq!(shadows.len(), 1),
            other => panic!("expected one surface, got {other:?}"),
        }
        assert_eq!(card.children().len(), 1);

        let mut child_list = DisplayList::new();
        card.children()[0].paint(Rect::ZERO, &mut child_list);
        let child_node = card.children()[0].semantic(Rect::ZERO, Vec::new());
        let node = card.semantic(Rect::ZERO, vec![child_node]);
        assert_eq!(node.label.as_deref(), Some("Summary"));
        assert_eq!(node.children.len(), 1);
    }

    #[test]
    fn flat_card_has_no_shadow() {
        let mut list = DisplayList::new();
        Card::new("panel")
            .flat()
            .paint(Rect::new(0.0, 0.0, 10.0, 10.0), &mut list);
        match list.commands() {
            [DrawCommand::FillRect { shadows, .. }] => assert!(shadows.is_empty()),
            other => panic!("expected one surface, got {other:?}"),
        }
    }
}
