//! Web-grade Flexbox container widget supporting gradients, shadows, borders, blur, and children.

use rih_core::{Event, Rect};
use rih_layout::LayoutStyle;
use rih_render::{
    BackdropFilter, Border, BorderRadius, BoxShadow, Brush, DisplayList, DrawCommand,
    SemanticNode, SemanticRole,
};

use crate::Widget;

/// A styled Flexbox container widget.
pub struct Container {
    pub id: String,
    pub style: LayoutStyle,
    pub background: Option<Brush>,
    pub radius: BorderRadius,
    pub border: Option<Border>,
    pub shadows: Vec<BoxShadow>,
    pub backdrop: Option<BackdropFilter>,
    pub children: Vec<Box<dyn Widget>>,
}

impl Container {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            style: LayoutStyle::default(),
            background: None,
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
            children: Vec::new(),
        }
    }

    pub fn with_style(mut self, style: LayoutStyle) -> Self {
        self.style = style;
        self
    }

    pub fn with_background(mut self, brush: impl Into<Brush>) -> Self {
        self.background = Some(brush.into());
        self
    }

    pub fn with_radius(mut self, radius: BorderRadius) -> Self {
        self.radius = radius;
        self
    }

    pub fn with_child(mut self, child: impl Widget + 'static) -> Self {
        self.children.push(Box::new(child));
        self
    }
}

impl Widget for Container {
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
        if let Some(brush) = &self.background {
            list.push(DrawCommand::FillRect {
                rect: bounds,
                brush: brush.clone(),
                radius: self.radius,
                border: self.border,
                shadows: self.shadows.clone(),
                backdrop: self.backdrop,
            });
        }
    }

    fn on_event(&mut self, _event: &Event, _bounds: Rect) -> bool {
        false
    }

    fn semantic(&self, bounds: Rect, children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new(&self.id, SemanticRole::Container, bounds);
        node.children = children;
        node
    }
}
