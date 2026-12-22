//! Shared benchmark scenes.
//!
//! These builders live in the library (hidden from docs) so the software bench in
//! `benches/` and GPU timing probes in other crates measure the very same scene.

use rih_core::{Color, Point, Rect};

use crate::{
    Border, BorderRadius, BoxShadow, Brush, DisplayList, DrawCommand, GradientStop, LinearGradient,
    Transform2D,
};

/// Dark background the benchmark scenes are composed against.
pub const BACKGROUND: Color = Color::rgb(0.035, 0.055, 0.09);

/// A representative dashboard: six translucent cards, each clipped to a rounded
/// rectangle with a gradient fill, a border, a soft shadow and two text lines.
pub fn mixed_dashboard() -> DisplayList {
    let mut list = DisplayList::new();
    for row in 0..2 {
        for column in 0..3 {
            let x = 12.0 + column as f32 * 100.0;
            let y = 14.0 + row as f32 * 108.0;
            list.push(DrawCommand::PushLayer {
                opacity: 0.92,
                transform: Transform2D::IDENTITY,
            });
            list.push(DrawCommand::PushClip {
                rect: Rect::new(x, y, 88.0, 96.0),
                radius: BorderRadius::all(14.0),
            });
            list.push(DrawCommand::FillRect {
                rect: Rect::new(x, y, 88.0, 96.0),
                brush: Brush::LinearGradient(LinearGradient {
                    start: Point::new(0.0, 0.0),
                    end: Point::new(1.0, 1.0),
                    stops: vec![
                        GradientStop::new(0.0, Color::from_hex(0x0F172A)),
                        GradientStop::new(1.0, Color::from_hex(0x334155)),
                    ],
                }),
                radius: BorderRadius::all(14.0),
                border: Some(Border {
                    width: 1.0,
                    color: Color::from_hex(0x64748B),
                }),
                shadows: vec![BoxShadow {
                    offset_x: 0.0,
                    offset_y: 2.0,
                    blur_radius: 8.0,
                    spread: 0.0,
                    color: Color::rgba(0.0, 0.0, 0.0, 0.5),
                }],
                backdrop: None,
            });
            list.push(DrawCommand::DrawText {
                origin: Point::new(x + 8.0, y + 12.0),
                text: format!("Metric {column}"),
                color: Color::from_hex(0xF8FAFC),
                font_size: 11.0,
            });
            list.push(DrawCommand::DrawText {
                origin: Point::new(x + 8.0, y + 42.0),
                text: format!("{:>3}%", 72 + row * 9 + column * 4),
                color: Color::from_hex(0x38BDF8),
                font_size: 20.0,
            });
            list.push(DrawCommand::PopClip);
            list.push(DrawCommand::PopLayer);
        }
    }
    list
}

/// The dashboard content scaled up to fill a `width` x `height` surface.
///
/// The scene is authored for a 320x240 surface; this wraps it in a layer that
/// scales it, so a 1080p run measures real 1080p fill cost.
pub fn mixed_dashboard_scaled(width: u32, height: u32) -> DisplayList {
    let mut list = DisplayList::new();
    list.push(DrawCommand::PushLayer {
        opacity: 1.0,
        transform: Transform2D::scale(width as f32 / 320.0, height as f32 / 240.0),
    });
    for command in mixed_dashboard().commands() {
        list.push(command.clone());
    }
    list.push(DrawCommand::PopLayer);
    list
}
