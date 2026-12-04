use std::hint::black_box;
use std::time::Instant;

use rih_core::Color;
use rih_render::{
    rasterize, DisplayList, DrawCommand, Framebuffer, Path, PathBuilder, Transform2D,
};

fn main() {
    let frames = std::env::args()
        .nth(1)
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|frames| *frames > 0)
        .unwrap_or(60);
    let path = make_path();
    let one_stroke = make_list(&path, 1, false);
    let four_direct_strokes = make_list(&path, 4, false);
    let four_opacity_strokes = make_list(&path, 4, true);

    run("one_stroke", &one_stroke, frames);
    run("four_direct_strokes", &four_direct_strokes, frames);
    run("four_opacity_strokes", &four_opacity_strokes, frames);
}

fn make_list(path: &Path, count: usize, layered: bool) -> DisplayList {
    let mut list = DisplayList::new();
    for index in 0..count {
        if layered {
            list.push(DrawCommand::PushLayer {
                opacity: 0.78,
                transform: Transform2D::translate(index as f32 * 2.0, index as f32 * 1.5),
            });
        }
        list.push(DrawCommand::StrokePath {
            path: path.clone(),
            color: Color::from_hex(0x2563EB),
            width: 2.5,
        });
        if layered {
            list.push(DrawCommand::PopLayer);
        }
    }
    list
}

fn make_path() -> Path {
    let mut builder = PathBuilder::new();
    builder.move_to(20.0, 20.0);
    let mut x = 20.0_f32;
    for index in 0_usize..12 {
        let direction = if index.is_multiple_of(2) { 1.0 } else { -1.0 };
        let next_x = x + 10.0;
        builder.cubic_to(
            x + 3.0,
            20.0 + direction * 16.0,
            x + 7.0,
            20.0 - direction * 14.0,
            next_x,
            20.0,
        );
        x = next_x;
    }
    builder.line_to(140.0, 100.0).line_to(20.0, 100.0).close();
    builder.build()
}

fn run(label: &str, list: &DisplayList, frames: usize) {
    let mut framebuffer = Framebuffer::new(320, 240);
    for _ in 0..5 {
        framebuffer.clear(Color::from_hex(0x101820));
        rasterize(list, &mut framebuffer);
        black_box(&framebuffer.pixels);
    }

    let start = Instant::now();
    for _ in 0..frames {
        framebuffer.clear(Color::from_hex(0x101820));
        rasterize(list, &mut framebuffer);
        black_box(&framebuffer.pixels);
    }
    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
    println!(
        "{label}: frames={frames} total_ms={elapsed_ms:.3} ms_per_frame={:.3}",
        elapsed_ms / frames as f64
    );
}
