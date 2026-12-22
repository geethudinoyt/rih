//! Divider primitive: a hairline separating groups of content.

use rih_core::{Event, Rect};
use rih_layout::LayoutStyle;
use rih_render::{BorderRadius, Brush, DisplayList, DrawCommand, SemanticNode, SemanticRole};

use crate::theme::Tokens;
use crate::Widget;

/// A horizontal (default) or vertical rule.
pub struct Divider {
    pub id: String,
    pub style: LayoutStyle,
    pub tokens: Tokens,
    pub vertical: bool,
}

impl Divider {
    /// A full-width horizontal rule one logical pixel tall.
    pub fn horizontal(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            style: LayoutStyle {
                height: Some(1.0),
                ..LayoutStyle::default()
            },
            tokens: Tokens::dark(),
            vertical: false,
        }
    }

    /// A full-height vertical rule one logical pixel wide.
    pub fn vertical(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            style: LayoutStyle {
                width: Some(1.0),
                ..LayoutStyle::default()
            },
            tokens: Tokens::dark(),
            vertical: true,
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
}

impl Widget for Divider {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        self.style
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        list.push(DrawCommand::FillRect {
            rect: bounds,
            brush: Brush::Solid(self.tokens.border),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
    }

    fn on_event(&mut self, _event: &Event, _bounds: Rect) -> bool {
        false
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        SemanticNode::new(&self.id, SemanticRole::Container, bounds)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paints_the_border_colour_across_its_bounds() {
        let tokens = Tokens::dark();
        let divider = Divider::horizontal("rule").with_tokens(tokens);
        let mut list = DisplayList::new();
        divider.paint(Rect::new(0.0, 4.0, 100.0, 1.0), &mut list);
        match list.commands() {
            [DrawCommand::FillRect { rect, brush, .. }] => {
                assert_eq!(rect.size.height, 1.0);
                assert_eq!(*brush, Brush::Solid(tokens.border));
            }
            other => panic!("expected one rule, got {other:?}"),
        }
        assert_eq!(divider.layout_style().height, Some(1.0));
    }

    #[test]
    fn vertical_variant_is_one_pixel_wide() {
        let divider = Divider::vertical("rule");
        assert_eq!(divider.layout_style().width, Some(1.0));
        assert!(divider.vertical);
    }
}
