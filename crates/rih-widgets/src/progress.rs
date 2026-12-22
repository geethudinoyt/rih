//! Progress bar primitive: a track with a proportional fill.

use rih_core::{Event, Rect};
use rih_layout::LayoutStyle;
use rih_render::{BorderRadius, Brush, DisplayList, DrawCommand, SemanticNode, SemanticRole};

use crate::theme::Tokens;
use crate::Widget;

/// A non-interactive horizontal progress indicator.
pub struct ProgressBar {
    pub id: String,
    /// Progress in `[0, 1]`; values outside are clamped when painted.
    pub value: f32,
    pub style: LayoutStyle,
    pub tokens: Tokens,
    pub radius: BorderRadius,
}

impl ProgressBar {
    pub fn new(id: impl Into<String>, value: f32) -> Self {
        Self {
            id: id.into(),
            value,
            style: LayoutStyle {
                height: Some(6.0),
                ..LayoutStyle::default()
            },
            tokens: Tokens::dark(),
            radius: BorderRadius::all(3.0),
        }
    }

    pub fn with_tokens(mut self, tokens: Tokens) -> Self {
        self.tokens = tokens;
        self
    }

    pub fn with_radius(mut self, radius: BorderRadius) -> Self {
        self.radius = radius;
        self
    }

    fn clamped(&self) -> f32 {
        if self.value.is_finite() {
            self.value.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

impl Widget for ProgressBar {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        self.style
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        list.push(DrawCommand::FillRect {
            rect: bounds,
            brush: Brush::Solid(self.tokens.surface_raised),
            radius: self.radius,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        let fraction = self.clamped();
        if fraction > 0.0 {
            list.push(DrawCommand::FillRect {
                rect: Rect::new(
                    bounds.origin.x,
                    bounds.origin.y,
                    bounds.size.width * fraction,
                    bounds.size.height,
                ),
                brush: Brush::Solid(self.tokens.accent),
                radius: self.radius,
                border: None,
                shadows: Vec::new(),
                backdrop: None,
            });
        }
    }

    fn on_event(&mut self, _event: &Event, _bounds: Rect) -> bool {
        false
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new(&self.id, SemanticRole::ProgressBar, bounds);
        node.value = Some(format!("{:.0}%", self.clamped() * 100.0));
        node
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill_width(value: f32) -> f32 {
        let mut list = DisplayList::new();
        ProgressBar::new("progress", value).paint(Rect::new(0.0, 0.0, 100.0, 6.0), &mut list);
        match list.commands() {
            [_] => 0.0,
            [_, DrawCommand::FillRect { rect, .. }] => rect.size.width,
            other => panic!("expected track + fill, got {other:?}"),
        }
    }

    #[test]
    fn fill_is_proportional_and_clamped() {
        assert_eq!(fill_width(0.5), 50.0);
        assert_eq!(fill_width(2.0), 100.0);
        assert_eq!(fill_width(f32::NAN), 0.0);
        // Empty progress paints only the track.
        let mut list = DisplayList::new();
        ProgressBar::new("progress", 0.0).paint(Rect::ZERO, &mut list);
        assert_eq!(list.commands().len(), 1);
    }

    #[test]
    fn semantics_report_the_percentage() {
        let node = ProgressBar::new("progress", 0.42).semantic(Rect::ZERO, Vec::new());
        assert_eq!(node.role, SemanticRole::ProgressBar);
        assert_eq!(node.value.as_deref(), Some("42%"));
    }
}
