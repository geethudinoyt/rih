//! Web-grade Flexbox container widget supporting gradients, shadows, borders, blur, and children.

use rih_core::{Event, Rect};
use rih_layout::LayoutStyle;
use rih_render::{
    BackdropFilter, Border, BorderRadius, BoxShadow, Brush, DisplayList, DrawCommand, SemanticNode,
    SemanticRole,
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
    accessible_label: Option<String>,
    accessible_description: Option<String>,
}

impl Container {
    /// A flexbox container; children are laid out by its [`LayoutStyle`].
    ///
    /// ```
    /// use rih_widgets::{Container, Text};
    ///
    /// let card = Container::new("card").with_child(Text::new("title", "Hello"));
    /// ```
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
            accessible_label: None,
            accessible_description: None,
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

    /// Uses the token surface as the background unless one is already set.
    pub fn with_tokens(mut self, tokens: crate::Tokens) -> Self {
        self.background
            .get_or_insert(rih_render::Brush::Solid(tokens.surface));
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

    /// Gives this structural group an accessible name for assistive technology.
    pub fn with_accessible_label(mut self, label: impl Into<String>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Adds explanatory text that supplements, rather than replaces, the group name.
    pub fn with_accessible_description(mut self, description: impl Into<String>) -> Self {
        self.accessible_description = Some(description.into());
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
        node.label.clone_from(&self.accessible_label);
        node.description.clone_from(&self.accessible_description);
        node.children = children;
        node
    }
}
