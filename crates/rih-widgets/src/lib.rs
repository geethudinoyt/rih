//! Standard widget library for RIH.

use rih_core::{Color, Point, Rect};
use rih_render::{DisplayList, DrawCommand};

/// Base trait implemented by all RIH widgets.
pub trait Widget {
    fn paint(&self, bounds: Rect, list: &mut DisplayList);
}

/// A basic button widget.
#[derive(Debug, Clone)]
pub struct Button {
    pub label: String,
    pub background: Color,
    pub text_color: Color,
    pub corner_radius: f32,
}

impl Button {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            background: Color::rgb(0.15, 0.45, 0.95),
            text_color: Color::WHITE,
            corner_radius: 8.0,
        }
    }
}

impl Widget for Button {
    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        list.push(DrawCommand::FillRect {
            rect: bounds,
            color: self.background,
            corner_radius: self.corner_radius,
        });
        list.push(DrawCommand::DrawText {
            origin: Point::new(bounds.origin.x + 12.0, bounds.origin.y + 10.0),
            text: self.label.clone(),
            color: self.text_color,
            font_size: 14.0,
        });
    }
}
