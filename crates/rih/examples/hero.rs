//! RIH showcase scene: a dashboard drawn entirely by the pure-Rust software
//! rasterizer, written out as a PNG with a dependency-free encoder.
//!
//! ```text
//! cargo run -p rih --example hero                    # writes target/hero.png
//! cargo run -p rih --example hero -- docs/hero.png   # regenerate the committed image
//! ```
//!
//! Everything here goes through the public API: `DisplayList`, `DrawCommand`,
//! gradient brushes, soft shadows, rounded clips, vector paths for the chart
//! and ring, and a backdrop blur behind the glass card.
//!
//! The PNG encoder below is deliberately dependency-free, which means stored
//! (uncompressed) deflate blocks and a ~3 MiB file at this size. Re-encode with
//! any image tool before committing a screenshot; the checked-in hero is.

use std::f32::consts::{PI, TAU};
use std::fs;
use std::time::Instant;

use rih::prelude::*;

const W: u32 = 1280;
const H: u32 = 800;
const SIDEBAR: f32 = 248.0;

// ---------------------------------------------------------------- palette ---

fn hex(value: u32) -> Color {
    Color::from_hex(value)
}

fn alpha(value: u32, a: f32) -> Color {
    let mut color = Color::from_hex(value);
    color.a = a;
    color
}

fn white(a: f32) -> Color {
    Color::rgba(1.0, 1.0, 1.0, a)
}

fn ink(a: f32) -> Color {
    Color::rgba(0.02, 0.03, 0.06, a)
}

const BLUE: u32 = 0x3B82F6;
const LIGHT_BLUE: u32 = 0x60A5FA;
const VIOLET: u32 = 0x8B5CF6;
const TEAL: u32 = 0x14B8A6;
const AMBER: u32 = 0xF59E0B;
const ROSE: u32 = 0xF43F5E;

// ------------------------------------------------------------- primitives ---

/// Width of a run of fallback-font text, matching `draw_text`'s advance.
fn text_width(text: &str, size: f32) -> f32 {
    text.chars().count() as f32 * (6.0 / 7.0) * size
}

fn push_text(list: &mut DisplayList, x: f32, y: f32, text: &str, size: f32, color: Color) {
    list.push(DrawCommand::DrawText {
        origin: Point::new(x, y),
        text: text.to_string(),
        color,
        font_size: size,
    });
}

fn push_text_right(
    list: &mut DisplayList,
    right: f32,
    y: f32,
    text: &str,
    size: f32,
    color: Color,
) {
    push_text(list, right - text_width(text, size), y, text, size, color);
}

fn push_text_centered(
    list: &mut DisplayList,
    center: f32,
    y: f32,
    text: &str,
    size: f32,
    color: Color,
) {
    push_text(
        list,
        center - text_width(text, size) * 0.5,
        y,
        text,
        size,
        color,
    );
}

#[allow(clippy::too_many_arguments)]
fn push_rect(
    list: &mut DisplayList,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    brush: Brush,
    radius: f32,
    border: Option<Border>,
    shadows: Vec<BoxShadow>,
    backdrop: Option<BackdropFilter>,
) {
    list.push(DrawCommand::FillRect {
        rect: Rect::new(x, y, w, h),
        brush,
        radius: BorderRadius::all(radius),
        border,
        shadows,
        backdrop,
    });
}

fn solid(color: Color) -> Brush {
    Brush::Solid(color)
}

fn linear(from: Color, to: Color) -> Brush {
    Brush::LinearGradient(LinearGradient {
        start: Point::new(0.0, 0.0),
        end: Point::new(1.0, 1.0),
        stops: vec![GradientStop::new(0.0, from), GradientStop::new(1.0, to)],
    })
}

fn linear_vertical(from: Color, to: Color) -> Brush {
    Brush::LinearGradient(LinearGradient {
        start: Point::new(0.0, 0.0),
        end: Point::new(0.0, 1.0),
        stops: vec![GradientStop::new(0.0, from), GradientStop::new(1.0, to)],
    })
}

fn glow(value: u32, strength: f32) -> Brush {
    Brush::RadialGradient(RadialGradient {
        center: Point::new(0.5, 0.5),
        radius: 0.5,
        stops: vec![
            GradientStop::new(0.0, alpha(value, strength)),
            GradientStop::new(1.0, alpha(value, 0.0)),
        ],
    })
}

fn soft_shadow(depth: f32) -> Vec<BoxShadow> {
    vec![BoxShadow {
        offset_x: 0.0,
        offset_y: depth * 0.6,
        blur_radius: depth * 2.0,
        spread: 0.0,
        color: ink(0.45),
    }]
}

/// Rounded panel: fill, hairline border, soft shadow, and a top highlight.
fn push_card(list: &mut DisplayList, x: f32, y: f32, w: f32, h: f32, fill: Color, radius: f32) {
    push_rect(
        list,
        x,
        y,
        w,
        h,
        solid(fill),
        radius,
        Some(Border {
            width: 1.0,
            color: white(0.07),
        }),
        soft_shadow(14.0),
        None,
    );
    push_rect(
        list,
        x + 1.0,
        y + 1.0,
        w - 2.0,
        1.0,
        solid(white(0.05)),
        0.0,
        None,
        Vec::new(),
        None,
    );
}

fn circle_path(cx: f32, cy: f32, radius: f32, segments: usize) -> Path {
    let mut builder = PathBuilder::new();
    for index in 0..=segments {
        let angle = TAU * index as f32 / segments as f32;
        let (x, y) = (cx + radius * angle.cos(), cy + radius * angle.sin());
        if index == 0 {
            builder.move_to(x, y);
        } else {
            builder.line_to(x, y);
        }
    }
    builder.close();
    builder.build()
}

fn arc_path(cx: f32, cy: f32, radius: f32, start: f32, sweep: f32) -> Path {
    let steps = ((sweep.abs() / TAU) * 96.0).round().max(4.0) as usize;
    let mut builder = PathBuilder::new();
    for index in 0..=steps {
        let angle = start + sweep * index as f32 / steps as f32;
        let (x, y) = (cx + radius * angle.cos(), cy + radius * angle.sin());
        if index == 0 {
            builder.move_to(x, y);
        } else {
            builder.line_to(x, y);
        }
    }
    builder.build()
}

// ------------------------------------------------------------------ scene ---

fn build_scene(list: &mut DisplayList) {
    // Background wash.
    push_rect(
        list,
        0.0,
        0.0,
        W as f32,
        H as f32,
        Brush::LinearGradient(LinearGradient {
            start: Point::new(0.0, 0.0),
            end: Point::new(1.0, 1.0),
            stops: vec![
                GradientStop::new(0.0, hex(0x03050A)),
                GradientStop::new(0.55, hex(0x060A14)),
                GradientStop::new(1.0, hex(0x090F1C)),
            ],
        }),
        0.0,
        None,
        Vec::new(),
        None,
    );

    // Ambient colour the glass card will blur later.
    push_rect(
        list,
        240.0,
        -180.0,
        900.0,
        720.0,
        glow(BLUE, 0.34),
        0.0,
        None,
        Vec::new(),
        None,
    );
    push_rect(
        list,
        780.0,
        60.0,
        700.0,
        620.0,
        glow(VIOLET, 0.30),
        0.0,
        None,
        Vec::new(),
        None,
    );
    push_rect(
        list,
        -180.0,
        380.0,
        760.0,
        640.0,
        glow(TEAL, 0.16),
        0.0,
        None,
        Vec::new(),
        None,
    );

    // ---------------------------------------------------------- sidebar ---
    push_rect(
        list,
        0.0,
        0.0,
        SIDEBAR,
        H as f32,
        solid(hex(0x050810)),
        0.0,
        None,
        Vec::new(),
        None,
    );
    push_rect(
        list,
        SIDEBAR - 1.0,
        0.0,
        1.0,
        H as f32,
        solid(white(0.06)),
        0.0,
        None,
        Vec::new(),
        None,
    );

    // Logo mark.
    push_rect(
        list,
        24.0,
        22.0,
        44.0,
        44.0,
        Brush::RadialGradient(RadialGradient {
            center: Point::new(0.3, 0.25),
            radius: 0.85,
            stops: vec![
                GradientStop::new(0.0, hex(LIGHT_BLUE)),
                GradientStop::new(1.0, hex(0x6D28D9)),
            ],
        }),
        13.0,
        None,
        vec![BoxShadow {
            offset_x: 0.0,
            offset_y: 8.0,
            blur_radius: 26.0,
            spread: 0.0,
            color: alpha(VIOLET, 0.55),
        }],
        None,
    );
    push_text(list, 35.0, 32.0, "R", 24.0, white(0.98));

    push_text(list, 82.0, 26.0, "RIH", 19.0, white(0.95));
    push_text(list, 82.0, 50.0, "INTERFACE HARNESS", 8.0, white(0.35));

    // Navigation.
    push_text(list, 24.0, 104.0, "WORKSPACE", 8.0, white(0.28));
    let nav = [
        ("OVERVIEW", true, BLUE),
        ("PROJECTS", false, VIOLET),
        ("RENDERER", false, TEAL),
        ("COMPONENTS", false, AMBER),
        ("LAYOUT", false, ROSE),
        ("SETTINGS", false, 0x64748B),
    ];
    for (index, (label, active, accent)) in nav.iter().enumerate() {
        let y = 122.0 + index as f32 * 46.0;
        if *active {
            push_rect(
                list,
                16.0,
                y,
                216.0,
                38.0,
                solid(white(0.06)),
                11.0,
                Some(Border {
                    width: 1.0,
                    color: white(0.09),
                }),
                Vec::new(),
                None,
            );
            push_rect(
                list,
                16.0,
                y + 10.0,
                3.0,
                18.0,
                solid(hex(*accent)),
                1.5,
                None,
                Vec::new(),
                None,
            );
        }
        push_rect(
            list,
            34.0,
            y + 15.0,
            8.0,
            8.0,
            solid(alpha(*accent, if *active { 1.0 } else { 0.45 })),
            3.0,
            None,
            Vec::new(),
            None,
        );
        push_text(
            list,
            54.0,
            y + 13.0,
            label,
            11.0,
            white(if *active { 0.92 } else { 0.42 }),
        );
    }

    // Sidebar footer card.
    push_card(list, 16.0, 648.0, 216.0, 112.0, hex(0x0A1222), 14.0);
    push_text(list, 32.0, 666.0, "BUILD", 8.0, white(0.32));
    push_text(list, 32.0, 682.0, "0 DEPENDENCIES", 13.0, white(0.9));
    push_text(list, 32.0, 704.0, "34 TESTS PASSING", 9.0, hex(0x34D399));
    push_rect(
        list,
        32.0,
        722.0,
        168.0,
        4.0,
        solid(white(0.08)),
        2.0,
        None,
        Vec::new(),
        None,
    );
    push_rect(
        list,
        32.0,
        722.0,
        168.0,
        4.0,
        linear(hex(TEAL), hex(BLUE)),
        2.0,
        None,
        Vec::new(),
        None,
    );
    push_text(list, 32.0, 734.0, "SOFTWARE RASTER", 8.0, white(0.3));

    // ----------------------------------------------------------- header ---
    push_text(list, SIDEBAR + 24.0, 38.0, "OVERVIEW", 22.0, white(0.96));
    push_text(
        list,
        SIDEBAR + 26.0,
        70.0,
        "PAINTED IN PURE RUST, NO GPU, NO CRATES",
        9.0,
        white(0.42),
    );

    push_rect(
        list,
        900.0,
        34.0,
        250.0,
        38.0,
        solid(white(0.05)),
        19.0,
        Some(Border {
            width: 1.0,
            color: white(0.08),
        }),
        Vec::new(),
        None,
    );
    push_text(list, 924.0, 48.0, "SEARCH", 10.0, white(0.32));
    push_text_right(list, 1126.0, 46.0, "CTRL K", 8.0, white(0.22));

    push_rect(
        list,
        1162.0,
        33.0,
        42.0,
        42.0,
        linear(hex(AMBER), hex(ROSE)),
        21.0,
        Some(Border {
            width: 2.0,
            color: white(0.14),
        }),
        Vec::new(),
        None,
    );
    push_text_centered(list, 1183.0, 46.0, "RU", 11.0, white(0.98));

    // ------------------------------------------------------ stat cards ---
    let stats = [
        (
            "FRAME TIME",
            "10.2 MS",
            "-18.6% VS PREV",
            BLUE,
            LIGHT_BLUE,
            0.62,
        ),
        ("TESTS", "34", "+6 GOLDEN", VIOLET, 0xA78BFA, 0.74),
        ("DEPENDENCIES", "0", "NO CRATES", TEAL, 0x2DD4BF, 0.48),
    ];
    for (index, (label, value, delta, accent, accent_light, level)) in stats.iter().enumerate() {
        let x = SIDEBAR + 24.0 + index as f32 * 330.0;
        let y = 108.0;
        push_card(list, x, y, 300.0, 124.0, hex(0x141D31), 16.0);
        push_rect(
            list,
            x + 20.0,
            y + 20.0,
            40.0,
            40.0,
            linear(hex(*accent), hex(*accent_light)),
            12.0,
            None,
            vec![BoxShadow {
                offset_x: 0.0,
                offset_y: 6.0,
                blur_radius: 18.0,
                spread: 0.0,
                color: alpha(*accent, 0.5),
            }],
            None,
        );
        push_text(list, x + 72.0, y + 20.0, label, 9.0, white(0.4));
        push_text(list, x + 72.0, y + 34.0, value, 21.0, white(0.96));
        push_text(list, x + 72.0, y + 66.0, delta, 8.0, hex(0x34D399));

        // Mini bar sparkline.
        for bar in 0..8 {
            let height = 6.0 + ((bar * 7 + index * 3) % 17) as f32;
            let bar_x = x + 186.0 + bar as f32 * 13.0;
            let bar_y = y + 96.0 - height;
            push_rect(
                list,
                bar_x,
                bar_y,
                7.0,
                height,
                solid(alpha(*accent, 0.18 + 0.06 * bar as f32)),
                2.0,
                None,
                Vec::new(),
                None,
            );
        }
        push_rect(
            list,
            x + 20.0,
            y + 96.0,
            260.0,
            3.0,
            solid(white(0.07)),
            1.5,
            None,
            Vec::new(),
            None,
        );
        push_rect(
            list,
            x + 20.0,
            y + 96.0,
            260.0 * *level,
            3.0,
            solid(alpha(*accent, 0.95)),
            1.5,
            None,
            Vec::new(),
            None,
        );
    }

    // ------------------------------------------------------ chart card ---
    push_card(
        list,
        SIDEBAR + 24.0,
        252.0,
        630.0,
        300.0,
        hex(0x141D31),
        18.0,
    );
    push_text(
        list,
        SIDEBAR + 44.0,
        272.0,
        "RENDER TIME",
        12.0,
        white(0.92),
    );
    push_text(
        list,
        SIDEBAR + 44.0,
        290.0,
        "LAST 14 FRAMES, MILLISECONDS",
        8.0,
        white(0.38),
    );

    for (index, (dot, label)) in [(BLUE, "CPU"), (VIOLET, "SHADOW"), (TEAL, "BLUR")]
        .iter()
        .enumerate()
    {
        let x = SIDEBAR + 380.0 + index as f32 * 84.0;
        push_rect(
            list,
            x,
            278.0,
            7.0,
            7.0,
            solid(hex(*dot)),
            3.0,
            None,
            Vec::new(),
            None,
        );
        push_text(list, x + 12.0, 277.0, label, 9.0, white(0.45));
    }

    let chart_x = SIDEBAR + 64.0;
    let chart_w = 546.0;
    let top = 356.0;
    let baseline = 528.0;
    let data = [
        6.4, 7.1, 6.8, 8.2, 7.6, 9.0, 8.4, 10.1, 9.6, 11.2, 10.4, 9.1, 8.3, 7.4,
    ];

    for grid in 0..4 {
        let y = top + (baseline - top) * grid as f32 / 3.0;
        push_rect(
            list,
            chart_x,
            y,
            chart_w,
            1.0,
            solid(white(0.05)),
            0.0,
            None,
            Vec::new(),
            None,
        );
        let label = format!("{}", 12 - grid * 4);
        push_text(list, chart_x - 22.0, y - 4.0, &label, 8.0, white(0.25));
    }

    let points: Vec<(f32, f32)> = data
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let x = chart_x + chart_w * index as f32 / (data.len() - 1) as f32;
            let y = baseline - (value / 12.0) * (baseline - top);
            (x, y)
        })
        .collect();

    // Smooth area under the curve.
    let mut area = PathBuilder::new();
    area.move_to(chart_x, baseline);
    area.line_to(points[0].0, points[0].1);
    for window in points.windows(2) {
        let (px, py) = window[0];
        let (cx, cy) = window[1];
        area.quad_to(px, py, (px + cx) * 0.5, (py + cy) * 0.5);
    }
    area.line_to(points[points.len() - 1].0, points[points.len() - 1].1);
    area.line_to(chart_x + chart_w, baseline);
    area.close();
    list.push(DrawCommand::FillPath {
        path: area.build(),
        brush: linear_vertical(alpha(BLUE, 0.42), alpha(BLUE, 0.02)),
    });

    // The line itself.
    let mut line = PathBuilder::new();
    line.move_to(points[0].0, points[0].1);
    for window in points.windows(2) {
        let (px, py) = window[0];
        let (cx, cy) = window[1];
        line.quad_to(px, py, (px + cx) * 0.5, (py + cy) * 0.5);
    }
    line.line_to(points[points.len() - 1].0, points[points.len() - 1].1);
    list.push(DrawCommand::StrokePath {
        path: line.build(),
        color: hex(LIGHT_BLUE),
        width: 3.0,
    });

    // Marker on the peak with a halo.
    let peak = points[9];
    list.push(DrawCommand::FillPath {
        path: circle_path(peak.0, peak.1, 11.0, 32),
        brush: solid(alpha(LIGHT_BLUE, 0.18)),
    });
    list.push(DrawCommand::FillPath {
        path: circle_path(peak.0, peak.1, 5.0, 32),
        brush: solid(white(0.95)),
    });
    push_rect(
        list,
        peak.0 - 26.0,
        peak.1 - 34.0,
        52.0,
        20.0,
        solid(hex(0x1D4ED8)),
        6.0,
        None,
        soft_shadow(6.0),
        None,
    );
    push_text_centered(list, peak.0, peak.1 - 29.0, "11.2", 9.0, white(0.98));

    // ------------------------------------------------------ glass card ---
    let glass_x = SIDEBAR + 24.0 + 654.0;
    push_rect(
        list,
        glass_x,
        252.0,
        332.0,
        300.0,
        solid(white(0.07)),
        18.0,
        Some(Border {
            width: 1.0,
            color: white(0.18),
        }),
        soft_shadow(16.0),
        Some(BackdropFilter { blur_radius: 22.0 }),
    );
    push_text(list, glass_x + 22.0, 272.0, "STYLE ENGINE", 9.0, white(0.5));
    push_text(
        list,
        glass_x + 22.0,
        288.0,
        "GLASS + BLUR",
        14.0,
        white(0.95),
    );

    let ring_cx = glass_x + 90.0;
    let ring_cy = 400.0;
    let segments = [
        (0.43_f32, BLUE),
        (0.27, VIOLET),
        (0.18, TEAL),
        (0.12, AMBER),
    ];
    let mut start = -PI / 2.0;
    for (fraction, color) in segments {
        let sweep = fraction * TAU - 0.09;
        list.push(DrawCommand::StrokePath {
            path: arc_path(ring_cx, ring_cy, 54.0, start + 0.045, sweep),
            color: hex(color),
            width: 13.0,
        });
        start += fraction * TAU;
    }
    push_text_centered(list, ring_cx, ring_cy - 10.0, "43%", 19.0, white(0.96));
    push_text_centered(list, ring_cx, ring_cy + 12.0, "FILL", 8.0, white(0.35));

    let legend = [
        ("SOLID", "43%", BLUE),
        ("GRADIENT", "27%", VIOLET),
        ("SHADOW", "18%", TEAL),
        ("BLUR", "12%", AMBER),
    ];
    for (index, (label, value, color)) in legend.iter().enumerate() {
        let y = 344.0 + index as f32 * 26.0;
        push_rect(
            list,
            glass_x + 182.0,
            y + 3.0,
            7.0,
            7.0,
            solid(hex(*color)),
            3.0,
            None,
            Vec::new(),
            None,
        );
        push_text(list, glass_x + 196.0, y, label, 9.0, white(0.55));
        push_text_right(list, glass_x + 310.0, y, value, 9.0, white(0.85));
    }
    push_text(
        list,
        glass_x + 182.0,
        470.0,
        "BACKDROP SAMPLES THE",
        7.0,
        white(0.3),
    );
    push_text(
        list,
        glass_x + 182.0,
        482.0,
        "ACTIVE RENDER TARGET",
        7.0,
        white(0.3),
    );

    // ---------------------------------------------------- commits card ---
    push_card(
        list,
        SIDEBAR + 24.0,
        574.0,
        986.0,
        176.0,
        hex(0x141D31),
        18.0,
    );
    push_text(
        list,
        SIDEBAR + 44.0,
        592.0,
        "RECENT COMMITS",
        11.0,
        white(0.9),
    );
    push_rect(
        list,
        SIDEBAR + 174.0,
        590.0,
        30.0,
        16.0,
        solid(alpha(BLUE, 0.18)),
        8.0,
        None,
        Vec::new(),
        None,
    );
    push_text_centered(list, SIDEBAR + 189.0, 593.0, "27", 8.0, hex(LIGHT_BLUE));
    push_text_right(list, SIDEBAR + 966.0, 592.0, "MAIN", 8.0, white(0.3));

    let commits = [
        (
            "39AF674",
            "BENCH: ISOLATE SHADOW AND BLUR COSTS",
            "RENDER",
            BLUE,
        ),
        (
            "8CAC6CF",
            "PERF: REUSE RASTER SCRATCH ACROSS FRAMES",
            "PERF",
            TEAL,
        ),
        (
            "FAD68FA",
            "PERF: SCANLINE-RASTERIZE FILLED PATHS",
            "PERF",
            TEAL,
        ),
        (
            "2F9AF80",
            "FEAT: ANTIALIASED TRANSFORMED ROUNDED CLIPS",
            "FEAT",
            VIOLET,
        ),
    ];
    for (index, (sha, message, kind, color)) in commits.iter().enumerate() {
        let y = 614.0 + index as f32 * 24.0;
        push_rect(
            list,
            SIDEBAR + 44.0,
            y + 4.0,
            7.0,
            7.0,
            solid(hex(*color)),
            3.0,
            None,
            Vec::new(),
            None,
        );
        push_text(list, SIDEBAR + 62.0, y, sha, 9.0, white(0.7));
        push_text(list, SIDEBAR + 132.0, y, message, 9.0, white(0.42));
        push_text_right(list, SIDEBAR + 900.0, y, kind, 8.0, alpha(*color, 0.9));
    }

    // ----------------------------------------------------------- footer ---
    push_text(
        list,
        24.0,
        776.0,
        "RIH - RUST INTERFACE HARNESS",
        8.0,
        white(0.26),
    );
    push_text_right(
        list,
        W as f32 - 24.0,
        776.0,
        "SOFTWARE RASTERIZED · 1280 X 800",
        8.0,
        white(0.22),
    );
}

// ------------------------------------------------------------------- PNG ---

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in bytes {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

fn push_chunk(out: &mut Vec<u8>, kind: &[u8; 4], payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    let mut signed = Vec::with_capacity(4 + payload.len());
    signed.extend_from_slice(kind);
    signed.extend_from_slice(payload);
    out.extend_from_slice(&signed);
    out.extend_from_slice(&crc32(&signed).to_be_bytes());
}

/// Encodes an RGBA8 buffer as a PNG using stored (uncompressed) deflate blocks,
/// so the example stays free of third-party crates.
fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((width as usize * 3 + 1) * height as usize);
    for y in 0..height as usize {
        raw.push(0); // filter: none
        for x in 0..width as usize {
            let index = (y * width as usize + x) * 4;
            raw.extend_from_slice(&rgba[index..index + 3]);
        }
    }

    let mut zlib = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65535).peekable();
    while let Some(block) = blocks.next() {
        let last = blocks.peek().is_none();
        zlib.push(u8::from(last));
        zlib.extend_from_slice(&(block.len() as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    zlib.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]);
    push_chunk(&mut out, b"IHDR", &header);
    push_chunk(&mut out, b"IDAT", &zlib);
    push_chunk(&mut out, b"IEND", &[]);
    out
}

fn main() {
    let target = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "target/hero.png".to_string());

    let mut list = DisplayList::new();
    build_scene(&mut list);

    let mut framebuffer = Framebuffer::new(W, H);
    framebuffer.clear(hex(0x060910));

    let start = Instant::now();
    let mut rasterizer = Rasterizer::new();
    rasterizer.rasterize(&list, &mut framebuffer);
    let elapsed = start.elapsed();

    let png = encode_png(framebuffer.width, framebuffer.height, &framebuffer.pixels);
    if let Some(parent) = std::path::Path::new(&target).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }

    match fs::write(&target, &png) {
        Ok(()) => println!(
            "wrote {target} ({} commands, {:.1} ms render, {:.1} KiB)",
            list.commands().len(),
            elapsed.as_secs_f64() * 1000.0,
            png.len() as f64 / 1024.0
        ),
        Err(error) => {
            eprintln!("could not write {target}: {error}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    const COMMITTED_HERO_PNG: &[u8] = include_bytes!("../../../docs/hero.png");

    #[test]
    fn committed_hero_image_matches_the_current_rih_rasterizer() {
        let mut display_list = DisplayList::new();
        build_scene(&mut display_list);

        let mut framebuffer = Framebuffer::new(W, H);
        framebuffer.clear(hex(0x060910));
        Rasterizer::new().rasterize(&display_list, &mut framebuffer);

        let decoder = png::Decoder::new(Cursor::new(COMMITTED_HERO_PNG));
        let mut reader = decoder.read_info().expect("committed hero should be a PNG");
        let mut decoded = vec![
            0;
            reader
                .output_buffer_size()
                .expect("hero PNG buffer size should fit in memory")
        ];
        let info = reader
            .next_frame(&mut decoded)
            .expect("committed hero PNG frame should decode");

        assert_eq!((info.width, info.height), (W, H));
        assert_eq!(info.color_type, png::ColorType::Rgb);
        assert_eq!(info.bit_depth, png::BitDepth::Eight);

        let mut rendered_rgb = Vec::with_capacity((W * H * 3) as usize);
        for rgba in framebuffer.pixels.chunks_exact(4) {
            rendered_rgb.extend_from_slice(&rgba[..3]);
        }
        let committed = &decoded[..info.buffer_size()];
        let mut max_delta = 0u8;
        let mut differing = 0u64;
        for (a, b) in committed.iter().zip(&rendered_rgb) {
            let delta = a.abs_diff(*b);
            max_delta = max_delta.max(delta);
            if delta != 0 {
                differing += 1;
            }
        }
        // Transforms, SDF coverage and blending are f32 math, so last-bit differences
        // vary with CPU and compiler (measured: 4 channels of 3,072,000 off by 1 on
        // x86_64 Windows). Demand near-identity, not byte identity, so the golden is
        // portable while any real scene change still fails.
        const MAX_CHANNEL_DELTA: u8 = 2;
        const MAX_DIFFERING_CHANNELS: u64 = 1_000;
        assert!(
            max_delta <= MAX_CHANNEL_DELTA && differing <= MAX_DIFFERING_CHANNELS,
            "docs/hero.png no longer matches the rasterizer (max channel delta {}, {} differing channels); if the change is intended, regenerate with `cargo run -p rih --example hero -- docs/hero.png`",
            max_delta,
            differing
        );
    }
}
