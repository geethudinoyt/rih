//! CustomCanvas widget — gives developers full freedom to draw arbitrary vector paths & shapes.

use rih_core::{Event, Rect};
use rih_layout::LayoutStyle;
use rih_render::{DisplayList, SemanticNode, SemanticRole};

use crate::Widget;

type DrawFn = Box<dyn Fn(Rect, &mut DisplayList)>;

/// A freeform canvas widget for custom drawing, charts, icons, and bespoke UI components.
///
/// Set an accessible label and optional description when the canvas conveys meaningful information
/// that is not otherwise represented by semantic child nodes. The label should be concise; use the
/// description for a fuller explanation. Decorative canvases can remain unlabeled.
pub struct CustomCanvas {
    pub id: String,
    pub style: LayoutStyle,
    draw_fn: DrawFn,
    accessible_label: Option<String>,
    accessible_description: Option<String>,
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
            accessible_label: None,
            accessible_description: None,
        }
    }

    /// Sets an optional accessible name for meaningful canvas content.
    pub fn with_accessible_label(mut self, label: impl Into<String>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Adds explanatory text that supplements, rather than replaces, the accessible label.
    pub fn with_accessible_description(mut self, description: impl Into<String>) -> Self {
        self.accessible_description = Some(description.into());
        self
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
        let mut node = SemanticNode::new(&self.id, SemanticRole::Canvas, bounds);
        node.label.clone_from(&self.accessible_label);
        node.description.clone_from(&self.accessible_description);
        node
    }
}
