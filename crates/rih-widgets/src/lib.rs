//! Standard widget library for RIH.

use rih_core::{Color, Point, Rect};
use rih_render::{Border, BorderRadius, BoxShadow, Brush, DisplayList, DrawCommand};

/// Base trait implemented by all RIH widgets.
pub trait Widget {
    fn paint(&self, bounds: Rect, list: &mut DisplayList);
}

/// A modern, web-grade button widget supporting gradients, shadows, borders, and rounded corners.
#[derive(Debug, Clone)]
pub struct Button {
    pub label: String,
    pub background: Brush,
    pub text_color: Color,
    pub radius: BorderRadius,
    pub border: Option<Border>,
    pub shadows: Vec<BoxShadow>,
}

impl Button {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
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
        }
    }
}

impl Widget for Button {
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
            origin: Point::new(bounds.origin.x + 14.0, bounds.origin.y + 10.0),
            text: self.label.clone(),
            color: self.text_color,
            font_size: 14.0,
        });
    }
}
