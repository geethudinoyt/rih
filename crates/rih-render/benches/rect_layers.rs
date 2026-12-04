use std::hint::black_box;
use std::time::Instant;

use rih_core::{Color, Rect};
use rih_render::{
    rasterize, BorderRadius, Brush, DisplayList, DrawCommand, Framebuffer, Transform2D,
};

const RECT: Rect = Rect::new(20.0, 20.0, 120.0, 80.0);
const DRAW_COLOR: Color = Color::rgb(0.145, 0.388, 0.922);
const BACKGROUND: Color = Color::rgb(0.063, 0.094, 0.125);

fn main() {
    let frames = std::env::args()
        .nth(1)
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|frames| *frames > 0)
        .unwrap_or(60);
    let one_rect = make_list(1, LayerMode::Direct);
    let four_direct_rects = make_list(4, LayerMode::Direct);
    let four_opaque_layers = make_list(4, LayerMode::Opacity(1.0));
    let one_translucent_layer = make_list(1, LayerMode::Opacity(0.78));
    let four_translucent_layers = make_list(4, LayerMode::Opacity(0.78));

    run("one_rect", &one_rect, frames);
    run("four_direct_rects", &four_direct_rects, frames);
    run("four_opaque_layers", &four_opaque_layers, frames);
    run("one_translucent_layer", &one_translucent_layer, frames);
    run("four_translucent_layers", &four_translucent_layers, frames);
}

#[derive(Clone, Copy)]
enum LayerMode {
    Direct,
    Opacity(f32),
}

fn make_list(count: usize, layer_mode: LayerMode) -> DisplayList {
    let mut list = DisplayList::new();
    for index in 0..count {
        let dx = index as f32 * 2.0;
        let dy = index as f32 * 1.5;
        if let LayerMode::Opacity(opacity) = layer_mode {
            list.push(DrawCommand::PushLayer {
                opacity,
                transform: Transform2D::translate(dx, dy),
            });
        }
        let rect = match layer_mode {
            LayerMode::Direct => Rect::new(
                RECT.origin.x + dx,
                RECT.origin.y + dy,
                RECT.size.width,
                RECT.size.height,
            ),
            LayerMode::Opacity(_) => RECT,
        };
        list.push(DrawCommand::FillRect {
            rect,
            brush: Brush::Solid(DRAW_COLOR),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        if matches!(layer_mode, LayerMode::Opacity(_)) {
            list.push(DrawCommand::PopLayer);
        }
    }
    list
}

fn run(label: &str, list: &DisplayList, frames: usize) {
    let mut framebuffer = Framebuffer::new(320, 240);
    for _ in 0..5 {
        framebuffer.clear(BACKGROUND);
        rasterize(list, &mut framebuffer);
        black_box(&framebuffer.pixels);
    }

    let start = Instant::now();
    for _ in 0..frames {
        framebuffer.clear(BACKGROUND);
        rasterize(list, &mut framebuffer);
        black_box(&framebuffer.pixels);
    }
    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
    println!(
        "{label}: frames={frames} total_ms={elapsed_ms:.3} ms_per_frame={:.3}",
        elapsed_ms / frames as f64
    );
}
