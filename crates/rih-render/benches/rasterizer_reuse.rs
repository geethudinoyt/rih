use std::hint::black_box;
use std::time::Instant;

use rih_core::{Color, Rect};
use rih_render::{
    rasterize, BackdropFilter, BorderRadius, Brush, DisplayList, DrawCommand, Framebuffer,
    Rasterizer, Transform2D,
};

const BACKGROUND: Color = Color::rgb(0.063, 0.094, 0.125);

fn main() {
    let frames = std::env::args()
        .nth(1)
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|frames| *frames > 0)
        .unwrap_or(60);
    let layer_scene = make_layer_scene();
    let filter_scene = make_filter_scene();

    run_one_shot("one_shot_layers", &layer_scene, frames);
    run_reused("reused_layers", &layer_scene, frames);
    run_one_shot("one_shot_filters", &filter_scene, frames);
    run_reused("reused_filters", &filter_scene, frames);
}

fn make_layer_scene() -> DisplayList {
    let mut list = DisplayList::new();
    for index in 0..4 {
        list.push(DrawCommand::PushLayer {
            opacity: 0.78,
            transform: Transform2D::translate(index as f32 * 2.0, index as f32 * 1.5),
        });
        list.push(DrawCommand::FillRect {
            rect: Rect::new(20.0, 20.0, 120.0, 80.0),
            brush: Brush::Solid(Color::from_hex(0x2563EB)),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        list.push(DrawCommand::PopLayer);
    }
    list
}

fn make_filter_scene() -> DisplayList {
    let mut list = DisplayList::new();
    list.push(DrawCommand::FillRect {
        rect: Rect::new(20.0, 20.0, 60.0, 80.0),
        brush: Brush::Solid(Color::from_hex(0xE11D48)),
        radius: BorderRadius::ZERO,
        border: None,
        shadows: Vec::new(),
        backdrop: None,
    });
    list.push(DrawCommand::FillRect {
        rect: Rect::new(80.0, 20.0, 60.0, 80.0),
        brush: Brush::Solid(Color::from_hex(0x2563EB)),
        radius: BorderRadius::ZERO,
        border: None,
        shadows: Vec::new(),
        backdrop: None,
    });
    list.push(DrawCommand::FillRect {
        rect: Rect::new(60.0, 20.0, 40.0, 80.0),
        brush: Brush::Solid(Color::TRANSPARENT),
        radius: BorderRadius::ZERO,
        border: None,
        shadows: Vec::new(),
        backdrop: Some(BackdropFilter { blur_radius: 8.0 }),
    });
    list
}

fn run_one_shot(label: &str, list: &DisplayList, frames: usize) {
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
    report(label, frames, start.elapsed());
}

fn run_reused(label: &str, list: &DisplayList, frames: usize) {
    let mut rasterizer = Rasterizer::new();
    let mut framebuffer = Framebuffer::new(320, 240);
    for _ in 0..5 {
        framebuffer.clear(BACKGROUND);
        rasterizer.rasterize(list, &mut framebuffer);
        black_box(&framebuffer.pixels);
    }

    let start = Instant::now();
    for _ in 0..frames {
        framebuffer.clear(BACKGROUND);
        rasterizer.rasterize(list, &mut framebuffer);
        black_box(&framebuffer.pixels);
    }
    report(label, frames, start.elapsed());
}

fn report(label: &str, frames: usize, elapsed: std::time::Duration) {
    let elapsed_ms = elapsed.as_secs_f64() * 1000.0;
    println!(
        "{label}: frames={frames} total_ms={elapsed_ms:.3} ms_per_frame={:.3}",
        elapsed_ms / frames as f64
    );
}
