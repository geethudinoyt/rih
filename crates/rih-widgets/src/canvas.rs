//! CustomCanvas widget — gives developers full freedom to draw arbitrary vector paths & shapes.

use rih_core::{Event, Rect};
use rih_layout::LayoutStyle;
use rih_render::{DisplayList, SemanticNode, SemanticRole};

use crate::Widget;

type DrawFn = Box<dyn Fn(Rect, &mut DisplayList)>;

/// A freeform canvas widget for custom drawing, charts, icons, and bespoke UI components.
pub struct CustomCanvas {
    pub id: String,
    pub style: LayoutStyle,
    draw_fn: DrawFn,
}

impl CustomCanvas {
    pub fn new(
        id: impl Into<String>,
        style: LayoutStyle,
        draw_fn: impl Fn(Rect, &mut DisplayList) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            style,
            draw_fn: Box::new(draw_fn),
        }
    }
}

impl Widget for CustomCanvas {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        self.style
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        (self.draw_fn)(bounds, list);
    }

    fn on_event(&mut self, _event: &Event, _bounds: Rect) -> bool {
        false
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        SemanticNode::new(&self.id, SemanticRole::Canvas, bounds)
    }
}
