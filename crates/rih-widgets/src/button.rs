//! Interactive web-grade Button widget with hover/press states and AI semantic actions.

use rih_core::{Color, Event, Point, Rect};
use rih_layout::LayoutStyle;
use rih_render::{
    Border, BorderRadius, BoxShadow, Brush, DisplayList, DrawCommand, SemanticAction,
    SemanticNode, SemanticRole,
};

use crate::Widget;

type ClickHandler = Box<dyn FnMut()>;

/// An interactive button widget.
pub struct Button {
    pub id: String,
    pub label: String,
    pub style: LayoutStyle,
    pub background: Brush,
    pub text_color: Color,
    pub radius: BorderRadius,
    pub border: Option<Border>,
    pub shadows: Vec<BoxShadow>,
    pub hovered: bool,
    pub pressed: bool,
    on_click: Option<ClickHandler>,
}

impl Button {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            style: LayoutStyle {
                width: Some(120.0),
                height: Some(40.0),
                ..Default::default()
            },
            background: Brush::Solid(Color::from_hex(0x2563EB)),
            text_color: Color::WHITE,
            radius: BorderRadius::all(10.0),
            border: None,
            shadows: vec![BoxShadow {
                offset_x: 0.0,
                offset_y: 4.0,
                blur_radius: 12.0,
                spread: 0.0,
                color: Color::rgba(0.15, 0.39, 0.92, 0.35),
            }],
            hovered: false,
            pressed: false,
            on_click: None,
        }
    }

    pub fn on_click(mut self, handler: impl FnMut() + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl Widget for Button {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        self.style
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        list.push(DrawCommand::FillRect {
            rect: bounds,
            brush: self.background.clone(),
            radius: self.radius,
            border: self.border,
            shadows: self.shadows.clone(),
            backdrop: None,
        });
        list.push(DrawCommand::DrawText {
            origin: Point::new(bounds.origin.x + 14.0, bounds.origin.y + 12.0),
            text: self.label.clone(),
            color: self.text_color,
            font_size: 14.0,
        });
    }

    fn on_event(&mut self, event: &Event, bounds: Rect) -> bool {
        match event {
            Event::PointerMove(pe) => {
                self.hovered = bounds.contains(pe.position);
                false
            }
            Event::PointerDown(pe) if bounds.contains(pe.position) => {
                self.pressed = true;
                true
            }
            Event::PointerUp(pe) => {
                let was_pressed = self.pressed;
                self.pressed = false;
                if was_pressed && bounds.contains(pe.position) {
                    if let Some(cb) = &mut self.on_click {
                        cb();
                    }
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new(&self.id, SemanticRole::Button, bounds);
        node.label = Some(self.label.clone());
        node.actions.push(SemanticAction::Click);
        node
    }
}
