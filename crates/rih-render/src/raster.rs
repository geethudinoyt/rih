//! Zero-dependency pure-Rust 2D software rasterizer for RIH.
//!
//! Renders a [`DisplayList`] directly into an RGBA8 [`Framebuffer`], enabling
//! instant cross-platform rendering (Desktop, Mobile, Web/WASM) and deterministic
//! headless visual testing in CI.

use rih_core::{Color, Point, Rect};

use crate::{BorderRadius, Brush, DisplayList, DrawCommand, LinearGradient};

/// An RGBA8 pixel buffer (`width * height * 4` bytes).
#[derive(Debug, Clone)]
pub struct Framebuffer {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Framebuffer {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; (width as usize) * (height as usize) * 4],
        }
    }

    pub fn clear(&mut self, color: Color) {
        let rgba = color.to_rgba8();
        for chunk in self.pixels.chunks_exact_mut(4) {
            chunk.copy_from_slice(&rgba);
        }
    }

    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        [
            self.pixels[idx],
            self.pixels[idx + 1],
            self.pixels[idx + 2],
            self.pixels[idx + 3],
        ]
    }

    /// Alpha-blends `src` over the existing pixel at `(x, y)`.
    pub fn blend_pixel(&mut self, x: u32, y: u32, src: Color) {
        if x >= self.width || y >= self.height || src.a <= 0.0 {
            return;
        }
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        let sa = src.a.clamp(0.0, 1.0);
        let inv_sa = 1.0 - sa;

        let dr = self.pixels[idx] as f32 / 255.0;
        let dg = self.pixels[idx + 1] as f32 / 255.0;
        let db = self.pixels[idx + 2] as f32 / 255.0;
        let da = self.pixels[idx + 3] as f32 / 255.0;

        let out_a = sa + da * inv_sa;
        if out_a <= 0.0 {
            return;
        }

        let out_r = (src.r * sa + dr * da * inv_sa) / out_a;
        let out_g = (src.g * sa + dg * da * inv_sa) / out_a;
        let out_b = (src.b * sa + db * da * inv_sa) / out_a;

        self.pixels[idx] = (out_r.clamp(0.0, 1.0) * 255.0).round() as u8;
        self.pixels[idx + 1] = (out_g.clamp(0.0, 1.0) * 255.0).round() as u8;
        self.pixels[idx + 2] = (out_b.clamp(0.0, 1.0) * 255.0).round() as u8;
        self.pixels[idx + 3] = (out_a.clamp(0.0, 1.0) * 255.0).round() as u8;
    }
}

/// Rasterizes all commands in `list` into `fb`.
pub fn rasterize(list: &DisplayList, fb: &mut Framebuffer) {
    let full_clip = Rect::new(0.0, 0.0, fb.width as f32, fb.height as f32);
    let mut clip_stack = vec![full_clip];

    for cmd in list.commands() {
        let active_clip = *clip_stack.last().unwrap_or(&full_clip);
        match cmd {
            DrawCommand::FillRect {
                rect,
                brush,
                radius,
                border,
                ..
            } => {
                fill_rounded_rect(fb, *rect, brush, *radius, active_clip);
                if let Some(b) = border {
                    stroke_rect_border(fb, *rect, b.width, b.color, active_clip);
                }
            }
            DrawCommand::PushClip { rect, .. } => {
                let next = active_clip.intersect(rect).unwrap_or(Rect::ZERO);
                clip_stack.push(next);
            }
            DrawCommand::PopClip => {
                if clip_stack.len() > 1 {
                    clip_stack.pop();
                }
            }
            DrawCommand::FillPath { .. }
            | DrawCommand::StrokePath { .. }
            | DrawCommand::DrawText { .. }
            | DrawCommand::PushLayer { .. }
            | DrawCommand::PopLayer => {}
        }
    }
}

fn fill_rounded_rect(
    fb: &mut Framebuffer,
    rect: Rect,
    brush: &Brush,
    radius: BorderRadius,
    clip: Rect,
) {
    let Some(visible) = rect.intersect(&clip) else {
        return;
    };

    let x0 = visible.min_x().floor().max(0.0) as u32;
    let y0 = visible.min_y().floor().max(0.0) as u32;
    let x1 = visible.max_x().ceil().min(fb.width as f32) as u32;
    let y1 = visible.max_y().ceil().min(fb.height as f32) as u32;

    let half_w = rect.size.width * 0.5;
    let half_h = rect.size.height * 0.5;
    let cx = rect.origin.x + half_w;
    let cy = rect.origin.y + half_h;

    for y in y0..y1 {
        let py = y as f32 + 0.5;
        for x in x0..x1 {
            let px = x as f32 + 0.5;
            let dist = rounded_rect_sdf(px - cx, py - cy, half_w, half_h, radius);
            if dist >= 0.5 {
                continue;
            }
            let coverage = (0.5 - dist).clamp(0.0, 1.0);
            let mut color = sample_brush(brush, rect, Point::new(px, py));
            color.a *= coverage;
            fb.blend_pixel(x, y, color);
        }
    }
}

fn stroke_rect_border(
    fb: &mut Framebuffer,
    rect: Rect,
    width: f32,
    color: Color,
    clip: Rect,
) {
    if width <= 0.0 {
        return;
    }
    let Some(visible) = rect.intersect(&clip) else {
        return;
    };

    let x0 = visible.min_x().floor().max(0.0) as u32;
    let y0 = visible.min_y().floor().max(0.0) as u32;
    let x1 = visible.max_x().ceil().min(fb.width as f32) as u32;
    let y1 = visible.max_y().ceil().min(fb.height as f32) as u32;

    for y in y0..y1 {
        let py = y as f32 + 0.5;
        for x in x0..x1 {
            let px = x as f32 + 0.5;
            let near_left = px - rect.min_x() < width;
            let near_right = rect.max_x() - px < width;
            let near_top = py - rect.min_y() < width;
            let near_bottom = rect.max_y() - py < width;
            if near_left || near_right || near_top || near_bottom {
                fb.blend_pixel(x, y, color);
            }
        }
    }
}

/// Signed distance function for a box with per-corner border radius.
fn rounded_rect_sdf(px: f32, py: f32, half_w: f32, half_h: f32, radius: BorderRadius) -> f32 {
    let r = if px >= 0.0 {
        if py >= 0.0 {
            radius.bottom_right
        } else {
            radius.top_right
        }
    } else if py >= 0.0 {
        radius.bottom_left
    } else {
        radius.top_left
    };
    let r = r.min(half_w).min(half_h).max(0.0);
    let qx = px.abs() - half_w + r;
    let qy = py.abs() - half_h + r;
    let outside = qx.max(0.0).hypot(qy.max(0.0));
    let inside = qx.max(qy).min(0.0);
    outside + inside - r
}

fn sample_brush(brush: &Brush, rect: Rect, pt: Point) -> Color {
    match brush {
        Brush::Solid(c) => *c,
        Brush::LinearGradient(grad) => sample_linear_gradient(grad, rect, pt),
        Brush::RadialGradient(grad) => {
            if grad.stops.is_empty() {
                return Color::TRANSPARENT;
            }
            let nx = if rect.size.width > 0.0 {
                (pt.x - rect.origin.x) / rect.size.width
            } else {
                0.0
            };
            let ny = if rect.size.height > 0.0 {
                (pt.y - rect.origin.y) / rect.size.height
            } else {
                0.0
            };
            let dist = (nx - grad.center.x).hypot(ny - grad.center.y);
            let t = if grad.radius > 0.0 {
                (dist / grad.radius).clamp(0.0, 1.0)
            } else {
                0.0
            };
            sample_stops(&grad.stops, t)
        }
    }
}

fn sample_linear_gradient(grad: &LinearGradient, rect: Rect, pt: Point) -> Color {
    if grad.stops.is_empty() {
        return Color::TRANSPARENT;
    }
    let nx = if rect.size.width > 0.0 {
        (pt.x - rect.origin.x) / rect.size.width
    } else {
        0.0
    };
    let ny = if rect.size.height > 0.0 {
        (pt.y - rect.origin.y) / rect.size.height
    } else {
        0.0
    };
    let dx = grad.end.x - grad.start.x;
    let dy = grad.end.y - grad.start.y;
    let len_sq = dx * dx + dy * dy;
    let t = if len_sq > 0.0 {
        (((nx - grad.start.x) * dx + (ny - grad.start.y) * dy) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    sample_stops(&grad.stops, t)
}

fn sample_stops(stops: &[crate::GradientStop], t: f32) -> Color {
    if stops.len() == 1 || t <= stops[0].offset {
        return stops[0].color;
    }
    for pair in stops.windows(2) {
        let a = pair[0];
        let b = pair[1];
        if t <= b.offset {
            let span = (b.offset - a.offset).max(f32::EPSILON);
            let local_t = (t - a.offset) / span;
            return a.color.lerp(b.color, local_t);
        }
    }
    stops.last().map(|s| s.color).unwrap_or(Color::TRANSPARENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::GradientStop;

    #[test]
    fn rasterizes_solid_and_clipped_rect() {
        let mut fb = Framebuffer::new(20, 20);
        fb.clear(Color::BLACK);

        let mut list = DisplayList::new();
        list.push(DrawCommand::PushClip {
            rect: Rect::new(0.0, 0.0, 10.0, 20.0),
            radius: BorderRadius::ZERO,
        });
        list.push(DrawCommand::FillRect {
            rect: Rect::new(0.0, 0.0, 20.0, 20.0),
            brush: Brush::Solid(Color::WHITE),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        list.push(DrawCommand::PopClip);

        rasterize(&list, &mut fb);

        assert_eq!(fb.pixel(5, 5), [255, 255, 255, 255]);
        assert_eq!(fb.pixel(15, 5), [0, 0, 0, 255]);
    }

    #[test]
    fn rasterizes_linear_gradient() {
        let mut fb = Framebuffer::new(10, 2);
        fb.clear(Color::BLACK);

        let mut list = DisplayList::new();
        list.push(DrawCommand::FillRect {
            rect: Rect::new(0.0, 0.0, 10.0, 2.0),
            brush: Brush::LinearGradient(LinearGradient {
                start: Point::new(0.0, 0.0),
                end: Point::new(1.0, 0.0),
                stops: vec![
                    GradientStop::new(0.0, Color::BLACK),
                    GradientStop::new(1.0, Color::WHITE),
                ],
            }),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });

        rasterize(&list, &mut fb);

        let left = fb.pixel(0, 0)[0];
        let mid = fb.pixel(5, 0)[0];
        let right = fb.pixel(9, 0)[0];
        assert!(left < mid && mid < right);
    }
}
