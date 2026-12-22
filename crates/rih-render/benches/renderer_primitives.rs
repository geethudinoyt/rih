use std::hint::black_box;
use std::time::Instant;

use rih_core::{Color, Point, Rect};
use rih_render::{
    BackdropFilter, Border, BorderRadius, BoxShadow, Brush, DisplayList, DrawCommand, Framebuffer,
    GradientStop, LinearGradient, RadialGradient, Rasterizer,
};

use rih_render::benchmark::{mixed_dashboard, mixed_dashboard_scaled, BACKGROUND};

fn main() {
    // Cargo appends `--bench` to harness-free benchmark binaries; ignore flags.
    let args = std::env::args()
        .skip(1)
        .filter(|arg| !arg.starts_with('-'))
        .collect::<Vec<_>>();
    if args.len() > 2 {
        eprintln!("usage: renderer_primitives [frames] [case]");
        std::process::exit(2);
    }
    let frames = args
        .first()
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|frames| *frames > 0)
        .unwrap_or(120);
    let selected_case = args.get(1).map(String::as_str);
    let cases = [
        (
            "linear_gradient_tiles",
            make_gradient_tiles(false),
            320,
            240,
        ),
        ("radial_gradient_tiles", make_gradient_tiles(true), 320, 240),
        ("nested_rounded_clips", make_nested_clip_scene(), 320, 240),
        ("solid_card_baseline", make_shadow_scene(false), 320, 240),
        ("soft_shadow_cards", make_shadow_scene(true), 320, 240),
        ("fallback_text", make_text_scene(), 320, 240),
        ("backdrop_background", make_backdrop_background(), 320, 240),
        (
            "backdrop_one_panel_r4",
            make_backdrop_scene(4.0, 1),
            320,
            240,
        ),
        (
            "backdrop_one_panel_r14",
            make_backdrop_scene(14.0, 1),
            320,
            240,
        ),
        (
            "backdrop_one_panel_r32",
            make_backdrop_scene(32.0, 1),
            320,
            240,
        ),
        (
            "backdrop_two_panels_r14",
            make_backdrop_scene(14.0, 2),
            320,
            240,
        ),
        ("mixed_dashboard", mixed_dashboard(), 320, 240),
        (
            "mixed_dashboard_1080p",
            mixed_dashboard_scaled(1920, 1080),
            1920,
            1080,
        ),
        ("solid_1080p", make_solid_fullscreen(), 1920, 1080),
        (
            "mixed_dashboard_unscaled_1080p",
            mixed_dashboard(),
            1920,
            1080,
        ),
    ];

    if let Some(selected_case) = selected_case {
        match cases
            .iter()
            .find(|(label, _, _, _)| *label == selected_case)
        {
            Some((label, scene, width, height)) => run(label, scene, frames, *width, *height),
            None => {
                eprintln!("unknown benchmark case `{selected_case}`");
                std::process::exit(2);
            }
        }
    } else {
        for (label, scene, width, height) in &cases {
            run(label, scene, frames, *width, *height);
        }
    }
}

fn make_gradient_tiles(radial: bool) -> DisplayList {
    let mut list = DisplayList::new();
    for row in 0..3 {
        for column in 0..4 {
            let rect = Rect::new(
                8.0 + column as f32 * 76.0,
                8.0 + row as f32 * 76.0,
                68.0,
                68.0,
            );
            let brush = if radial {
                Brush::RadialGradient(RadialGradient {
                    center: Point::new(0.5, 0.45),
                    radius: 0.78,
                    stops: vec![
                        GradientStop::new(0.0, Color::from_hex(0xFDE68A)),
                        GradientStop::new(1.0, Color::from_hex(0x7C3AED)),
                    ],
                })
            } else {
                Brush::LinearGradient(LinearGradient {
                    start: Point::new(0.0, 0.0),
                    end: Point::new(1.0, 1.0),
                    stops: vec![
                        GradientStop::new(0.0, Color::from_hex(0x14B8A6)),
                        GradientStop::new(0.5, Color::from_hex(0x2563EB)),
                        GradientStop::new(1.0, Color::from_hex(0xA855F7)),
                    ],
                })
            };
            list.push(DrawCommand::FillRect {
                rect,
                brush,
                radius: BorderRadius::all(14.0),
                border: None,
                shadows: Vec::new(),
                backdrop: None,
            });
        }
    }
    list
}

fn make_nested_clip_scene() -> DisplayList {
    let mut list = DisplayList::new();
    let clips = [
        (Rect::new(4.0, 4.0, 312.0, 232.0), BorderRadius::all(34.0)),
        (Rect::new(18.0, 12.0, 284.0, 216.0), BorderRadius::all(26.0)),
        (Rect::new(34.0, 22.0, 252.0, 196.0), BorderRadius::all(18.0)),
        (Rect::new(52.0, 34.0, 216.0, 172.0), BorderRadius::all(12.0)),
    ];
    for (rect, radius) in clips {
        list.push(DrawCommand::PushClip { rect, radius });
    }
    list.push(DrawCommand::FillRect {
        rect: Rect::new(0.0, 0.0, 320.0, 240.0),
        brush: Brush::LinearGradient(LinearGradient {
            start: Point::new(0.0, 0.0),
            end: Point::new(1.0, 1.0),
            stops: vec![
                GradientStop::new(0.0, Color::from_hex(0xF97316)),
                GradientStop::new(1.0, Color::from_hex(0x7C3AED)),
            ],
        }),
        radius: BorderRadius::ZERO,
        border: None,
        shadows: Vec::new(),
        backdrop: None,
    });
    for _ in clips {
        list.push(DrawCommand::PopClip);
    }
    list
}

fn make_shadow_scene(with_shadow: bool) -> DisplayList {
    let mut list = DisplayList::new();
    for row in 0..2 {
        for column in 0..4 {
            let rect = Rect::new(
                14.0 + column as f32 * 76.0,
                28.0 + row as f32 * 100.0,
                58.0,
                64.0,
            );
            list.push(DrawCommand::FillRect {
                rect,
                brush: Brush::Solid(Color::from_hex(0x1E293B)),
                radius: BorderRadius::all(12.0),
                border: Some(Border {
                    width: 1.0,
                    color: Color::from_hex(0x475569),
                }),
                shadows: if with_shadow {
                    vec![BoxShadow {
                        offset_x: 1.0,
                        offset_y: 4.0,
                        blur_radius: 12.0,
                        spread: 1.0,
                        color: Color::rgba(0.0, 0.0, 0.0, 0.55),
                    }]
                } else {
                    Vec::new()
                },
                backdrop: None,
            });
        }
    }
    list
}

fn make_text_scene() -> DisplayList {
    let mut list = DisplayList::new();
    for row in 0..10 {
        for column in 0..4 {
            let origin = Point::new(8.0 + column as f32 * 78.0, 10.0 + row as f32 * 22.0);
            list.push(DrawCommand::DrawText {
                origin,
                text: format!("Rih UI {row}-{column}"),
                color: Color::from_hex(0xE2E8F0),
                font_size: if row % 2 == 0 { 10.0 } else { 13.0 },
            });
        }
    }
    list
}

fn make_backdrop_background() -> DisplayList {
    let mut list = DisplayList::new();
    list.push(DrawCommand::FillRect {
        rect: Rect::new(0.0, 0.0, 160.0, 240.0),
        brush: Brush::Solid(Color::from_hex(0xE11D48)),
        radius: BorderRadius::ZERO,
        border: None,
        shadows: Vec::new(),
        backdrop: None,
    });
    list.push(DrawCommand::FillRect {
        rect: Rect::new(160.0, 0.0, 160.0, 240.0),
        brush: Brush::Solid(Color::from_hex(0x2563EB)),
        radius: BorderRadius::ZERO,
        border: None,
        shadows: Vec::new(),
        backdrop: None,
    });
    list
}

fn make_backdrop_scene(blur_radius: f32, panel_count: usize) -> DisplayList {
    let mut list = make_backdrop_background();
    let panel_rects = if panel_count == 1 {
        vec![Rect::new(112.0, 28.0, 96.0, 184.0)]
    } else {
        vec![
            Rect::new(64.0, 28.0, 96.0, 184.0),
            Rect::new(160.0, 28.0, 96.0, 184.0),
        ]
    };
    for rect in panel_rects {
        list.push(DrawCommand::FillRect {
            rect,
            brush: Brush::Solid(Color::rgba(1.0, 1.0, 1.0, 0.08)),
            radius: BorderRadius::all(22.0),
            border: Some(Border {
                width: 1.0,
                color: Color::rgba(1.0, 1.0, 1.0, 0.35),
            }),
            shadows: Vec::new(),
            backdrop: Some(BackdropFilter { blur_radius }),
        });
    }
    list
}

fn run(label: &str, list: &DisplayList, frames: usize, width: u32, height: u32) {
    let mut framebuffer = Framebuffer::new(width, height);
    let mut rasterizer = Rasterizer::new();
    for _ in 0..8 {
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
    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
    println!(
        "{label}: frames={frames} total_ms={elapsed_ms:.3} ms_per_frame={:.3}",
        elapsed_ms / frames as f64
    );
}

/// One opaque full-screen solid rectangle: the floor cost of any frame at this size.
fn make_solid_fullscreen() -> DisplayList {
    let mut list = DisplayList::new();
    list.push(DrawCommand::FillRect {
        rect: Rect::new(0.0, 0.0, 320.0, 240.0),
        brush: Brush::Solid(Color::rgb(0.2, 0.4, 0.6)),
        radius: BorderRadius::ZERO,
        border: None,
        shadows: Vec::new(),
        backdrop: None,
    });
    list
}

/// Wraps `scene` in a layer that scales its 320x240 design onto another surface size,
}
use std::hint::black_box;
use std::time::Instant;

use rih_core::{Color, Point, Rect};
use rih_render::{
    BackdropFilter, Border, BorderRadius, BoxShadow, Brush, DisplayList, DrawCommand, Framebuffer,
    GradientStop, LinearGradient, RadialGradient, Rasterizer,
};

use rih_render::benchmark::{mixed_dashboard, mixed_dashboard_scaled, BACKGROUND};

fn main() {
    // Cargo appends `--bench` to harness-free benchmark binaries; ignore flags.
    let args = std::env::args()
        .skip(1)
        .filter(|arg| !arg.starts_with('-'))
        .collect::<Vec<_>>();
    if args.len() > 2 {
        eprintln!("usage: renderer_primitives [frames] [case]");
        std::process::exit(2);
    }
    let frames = args
        .first()
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|frames| *frames > 0)
        .unwrap_or(120);
    let selected_case = args.get(1).map(String::as_str);
    let cases = [
        (
            "linear_gradient_tiles",
            make_gradient_tiles(false),
            320,
            240,
        ),
        ("radial_gradient_tiles", make_gradient_tiles(true), 320, 240),
        ("nested_rounded_clips", make_nested_clip_scene(), 320, 240),
        ("solid_card_baseline", make_shadow_scene(false), 320, 240),
        ("soft_shadow_cards", make_shadow_scene(true), 320, 240),
        ("fallback_text", make_text_scene(), 320, 240),
        ("backdrop_background", make_backdrop_background(), 320, 240),
        (
            "backdrop_one_panel_r4",
            make_backdrop_scene(4.0, 1),
            320,
            240,
        ),
        (
            "backdrop_one_panel_r14",
            make_backdrop_scene(14.0, 1),
            320,
            240,
        ),
        (
            "backdrop_one_panel_r32",
            make_backdrop_scene(32.0, 1),
            320,
            240,
        ),
        (
            "backdrop_two_panels_r14",
            make_backdrop_scene(14.0, 2),
            320,
            240,
        ),
        ("mixed_dashboard", mixed_dashboard(), 320, 240),
        (
            "mixed_dashboard_1080p",
            mixed_dashboard_scaled(1920, 1080),
            1920,
            1080,
        ),
        ("solid_1080p", make_solid_fullscreen(), 1920, 1080),
        (
            "mixed_dashboard_unscaled_1080p",
            mixed_dashboard(),
            1920,
            1080,
        ),
    ];

    if let Some(selected_case) = selected_case {
        match cases
            .iter()
            .find(|(label, _, _, _)| *label == selected_case)
        {
            Some((label, scene, width, height)) => run(label, scene, frames, *width, *height),
            None => {
                eprintln!("unknown benchmark case `{selected_case}`");
                std::process::exit(2);
            }
        }
    } else {
        for (label, scene, width, height) in &cases {
            run(label, scene, frames, *width, *height);
        }
    }
}

fn make_gradient_tiles(radial: bool) -> DisplayList {
    let mut list = DisplayList::new();
    for row in 0..3 {
        for column in 0..4 {
            let rect = Rect::new(
                8.0 + column as f32 * 76.0,
                8.0 + row as f32 * 76.0,
                68.0,
                68.0,
            );
            let brush = if radial {
                Brush::RadialGradient(RadialGradient {
                    center: Point::new(0.5, 0.45),
                    radius: 0.78,
                    stops: vec![
                        GradientStop::new(0.0, Color::from_hex(0xFDE68A)),
                        GradientStop::new(1.0, Color::from_hex(0x7C3AED)),
                    ],
                })
            } else {
                Brush::LinearGradient(LinearGradient {
                    start: Point::new(0.0, 0.0),
                    end: Point::new(1.0, 1.0),
                    stops: vec![
                        GradientStop::new(0.0, Color::from_hex(0x14B8A6)),
                        GradientStop::new(0.5, Color::from_hex(0x2563EB)),
                        GradientStop::new(1.0, Color::from_hex(0xA855F7)),
                    ],
                })
            };
            list.push(DrawCommand::FillRect {
                rect,
                brush,
                radius: BorderRadius::all(14.0),
                border: None,
                shadows: Vec::new(),
                backdrop: None,
            });
        }
    }
    list
}

fn make_nested_clip_scene() -> DisplayList {
    let mut list = DisplayList::new();
    let clips = [
        (Rect::new(4.0, 4.0, 312.0, 232.0), BorderRadius::all(34.0)),
        (Rect::new(18.0, 12.0, 284.0, 216.0), BorderRadius::all(26.0)),
        (Rect::new(34.0, 22.0, 252.0, 196.0), BorderRadius::all(18.0)),
        (Rect::new(52.0, 34.0, 216.0, 172.0), BorderRadius::all(12.0)),
    ];
    for (rect, radius) in clips {
        list.push(DrawCommand::PushClip { rect, radius });
    }
    list.push(DrawCommand::FillRect {
        rect: Rect::new(0.0, 0.0, 320.0, 240.0),
        brush: Brush::LinearGradient(LinearGradient {
            start: Point::new(0.0, 0.0),
            end: Point::new(1.0, 1.0),
            stops: vec![
                GradientStop::new(0.0, Color::from_hex(0xF97316)),
                GradientStop::new(1.0, Color::from_hex(0x7C3AED)),
            ],
        }),
        radius: BorderRadius::ZERO,
        border: None,
        shadows: Vec::new(),
        backdrop: None,
    });
    for _ in clips {
        list.push(DrawCommand::PopClip);
    }
    list
}

fn make_shadow_scene(with_shadow: bool) -> DisplayList {
    let mut list = DisplayList::new();
    for row in 0..2 {
        for column in 0..4 {
            let rect = Rect::new(
                14.0 + column as f32 * 76.0,
                28.0 + row as f32 * 100.0,
                58.0,
                64.0,
            );
            list.push(DrawCommand::FillRect {
                rect,
                brush: Brush::Solid(Color::from_hex(0x1E293B)),
                radius: BorderRadius::all(12.0),
                border: Some(Border {
                    width: 1.0,
                    color: Color::from_hex(0x475569),
                }),
                shadows: if with_shadow {
                    vec![BoxShadow {
                        offset_x: 1.0,
                        offset_y: 4.0,
                        blur_radius: 12.0,
                        spread: 1.0,
                        color: Color::rgba(0.0, 0.0, 0.0, 0.55),
                    }]
                } else {
                    Vec::new()
                },
                backdrop: None,
            });
        }
    }
    list
}

fn make_text_scene() -> DisplayList {
    let mut list = DisplayList::new();
    for row in 0..10 {
        for column in 0..4 {
            let origin = Point::new(8.0 + column as f32 * 78.0, 10.0 + row as f32 * 22.0);
            list.push(DrawCommand::DrawText {
                origin,
                text: format!("Rih UI {row}-{column}"),
                color: Color::from_hex(0xE2E8F0),
                font_size: if row % 2 == 0 { 10.0 } else { 13.0 },
            });
        }
    }
    list
}

fn make_backdrop_background() -> DisplayList {
    let mut list = DisplayList::new();
    list.push(DrawCommand::FillRect {
        rect: Rect::new(0.0, 0.0, 160.0, 240.0),
        brush: Brush::Solid(Color::from_hex(0xE11D48)),
        radius: BorderRadius::ZERO,
        border: None,
        shadows: Vec::new(),
        backdrop: None,
    });
    list.push(DrawCommand::FillRect {
        rect: Rect::new(160.0, 0.0, 160.0, 240.0),
        brush: Brush::Solid(Color::from_hex(0x2563EB)),
        radius: BorderRadius::ZERO,
        border: None,
        shadows: Vec::new(),
        backdrop: None,
    });
    list
}

fn make_backdrop_scene(blur_radius: f32, panel_count: usize) -> DisplayList {
    let mut list = make_backdrop_background();
    let panel_rects = if panel_count == 1 {
        vec![Rect::new(112.0, 28.0, 96.0, 184.0)]
    } else {
        vec![
            Rect::new(64.0, 28.0, 96.0, 184.0),
            Rect::new(160.0, 28.0, 96.0, 184.0),
        ]
    };
    for rect in panel_rects {
        list.push(DrawCommand::FillRect {
            rect,
            brush: Brush::Solid(Color::rgba(1.0, 1.0, 1.0, 0.08)),
            radius: BorderRadius::all(22.0),
            border: Some(Border {
                width: 1.0,
                color: Color::rgba(1.0, 1.0, 1.0, 0.35),
            }),
            shadows: Vec::new(),
            backdrop: Some(BackdropFilter { blur_radius }),
        });
    }
    list
}

fn run(label: &str, list: &DisplayList, frames: usize, width: u32, height: u32) {
    let mut framebuffer = Framebuffer::new(width, height);
    let mut rasterizer = Rasterizer::new();
    for _ in 0..8 {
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
    let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
    println!(
        "{label}: frames={frames} total_ms={elapsed_ms:.3} ms_per_frame={:.3}",
        elapsed_ms / frames as f64
    );
}

/// One opaque full-screen solid rectangle: the floor cost of any frame at this size.
fn make_solid_fullscreen() -> DisplayList {
    let mut list = DisplayList::new();
    list.push(DrawCommand::FillRect {
        rect: Rect::new(0.0, 0.0, 320.0, 240.0),
        brush: Brush::Solid(Color::rgb(0.2, 0.4, 0.6)),
        radius: BorderRadius::ZERO,
        border: None,
        shadows: Vec::new(),
        backdrop: None,
    });
    list
}

/// Wraps `scene` in a layer that scales its 320x240 design onto another surface size,
/// so a 1080p run measures the same content with real 1080p fill cost.
fn scaled_to(scene: DisplayList, width: u32, height: u32) -> DisplayList {
    let mut list = DisplayList::new();
    list.push(DrawCommand::PushLayer {
        opacity: 1.0,
        transform: rih_render::Transform2D::scale(width as f32 / 320.0, height as f32 / 240.0),
    });
    for command in scene.commands() {
        list.push(command.clone());
    }
    list.push(DrawCommand::PopLayer);
    list
}
