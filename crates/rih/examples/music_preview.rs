//! Music player preview, rendered entirely by RIH.
//!
//! Every pixel below is produced by `rih-render`'s software rasterizer from a
//! `DisplayList` — the same command stream the real app will emit. There is no
//! image file, no HTML, no foreign renderer involved.
//!
//!     cargo run -p rih --example music_preview -- docs/music-preview.png

use std::fs;

use rih::prelude::*;

const W: u32 = 960;
const H: u32 = 620;

const SURFACE_0: u32 = 0x0A0D16;
const SURFACE_1: u32 = 0x11151F;
const SURFACE_2: u32 = 0x181D29;
const ACCENT: u32 = 0x7C5CFF;
const TEXT: u32 = 0xF2F4F8;
const MUTED: u32 = 0x8A93A6;

fn main() {
    let target = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "target/music-preview.png".to_string());

    let list = scene();

    let mut framebuffer = Framebuffer::new(W, H);
    framebuffer.clear(Color::from_hex(SURFACE_0));
    let mut rasterizer = Rasterizer::new();
    rasterizer.rasterize(&list, &mut framebuffer);

    let png = encode_png(framebuffer.width, framebuffer.height, &framebuffer.pixels);
    if let Some(parent) = std::path::Path::new(&target).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    match fs::write(&target, &png) {
        Ok(()) => println!(
            "wrote {target} ({} commands, {} KiB)",
            list.commands().len(),
            png.len() / 1024
        ),
        Err(error) => eprintln!("could not write {target}: {error}"),
    }
}

fn scene() -> DisplayList {
    let mut list = DisplayList::new();

    // Window background: a soft vertical wash, then a coloured bloom behind art.
    rect(
        &mut list,
        Rect::new(0.0, 0.0, W as f32, H as f32),
        vertical(Color::from_hex(0x0D1120), Color::from_hex(0x05070C)),
        0.0,
        Vec::new(),
    );
    rect(
        &mut list,
        Rect::new(300.0, 40.0, 620.0, 420.0),
        radial(Color::from_hex(0x2A1E5C), Color::from_hex(0x0A0D16)),
        24.0,
        Vec::new(),
    );

    // Left rail: search field, result rows.
    rect(
        &mut list,
        Rect::new(0.0, 0.0, 300.0, H as f32),
        solid(Color::from_hex(SURFACE_1)),
        0.0,
        Vec::new(),
    );
    rect(
        &mut list,
        Rect::new(20.0, 24.0, 260.0, 40.0),
        solid(Color::from_hex(SURFACE_2)),
        12.0,
        Vec::new(),
    );
    text(
        &mut list,
        36.0,
        38.0,
        "Search a song or artist",
        13.0,
        Color::from_hex(MUTED),
    );
    text(
        &mut list,
        20.0,
        84.0,
        "RESULTS",
        11.0,
        Color::from_hex(MUTED),
    );

    let rows = [
        ("Midnight Drive", "Neon Harbor", "3:41"),
        ("Paper Planes", "Kel & The Static", "4:02"),
        ("Slow Motion", "Aria Vale", "3:18"),
        ("Golden Hour", "Sunfield", "2:57"),
        ("Static Bloom", "Neon Harbor", "5:12"),
        ("Undercurrent", "Yuki Mori", "4:44"),
    ];
    for (index, (title, artist, length)) in rows.iter().enumerate() {
        let y = 104.0 + index as f32 * 64.0;
        let selected = index == 0;
        if selected {
            rect(
                &mut list,
                Rect::new(14.0, y, 272.0, 56.0),
                solid(Color::from_hex(0x1F2440)),
                12.0,
                Vec::new(),
            );
            rect(
                &mut list,
                Rect::new(14.0, y + 12.0, 3.0, 32.0),
                solid(Color::from_hex(ACCENT)),
                2.0,
                Vec::new(),
            );
        }
        // thumbnail
        rect(
            &mut list,
            Rect::new(28.0, y + 8.0, 40.0, 40.0),
            diagonal(
                Color::from_hex(if selected { 0x8B6BFF } else { 0x2A3145 }),
                Color::from_hex(if selected { 0x3B2E7A } else { 0x1B2030 }),
            ),
            8.0,
            Vec::new(),
        );
        text(
            &mut list,
            80.0,
            y + 14.0,
            title,
            12.0,
            Color::from_hex(TEXT),
        );
        text(
            &mut list,
            80.0,
            y + 32.0,
            artist,
            11.0,
            Color::from_hex(MUTED),
        );
        text_right(
            &mut list,
            280.0,
            y + 22.0,
            length,
            11.0,
            Color::from_hex(MUTED),
        );
    }

    // Now playing: album art as a gradient with a vinyl disc, big drop shadow.
    let art = Rect::new(360.0, 60.0, 300.0, 300.0);
    rect(
        &mut list,
        art,
        diagonal(Color::from_hex(0x8B6BFF), Color::from_hex(0x22D3EE)),
        20.0,
        vec![BoxShadow {
            offset_x: 0.0,
            offset_y: 18.0,
            blur_radius: 46.0,
            spread: -6.0,
            color: rgba(0x000000, 0.55),
        }],
    );
    // vinyl
    rect(
        &mut list,
        Rect::new(430.0, 130.0, 160.0, 160.0),
        solid(rgba(0x0B0E16, 0.55)),
        80.0,
        Vec::new(),
    );
    rect(
        &mut list,
        Rect::new(478.0, 178.0, 64.0, 64.0),
        diagonal(Color::from_hex(0xF2F4F8), Color::from_hex(0xB9C0D4)),
        32.0,
        Vec::new(),
    );
    rect(
        &mut list,
        Rect::new(504.0, 204.0, 12.0, 12.0),
        solid(Color::from_hex(0x0B0E16)),
        6.0,
        Vec::new(),
    );

    text(
        &mut list,
        360.0,
        396.0,
        "Midnight Drive",
        26.0,
        Color::from_hex(TEXT),
    );
    text(
        &mut list,
        360.0,
        432.0,
        "Neon Harbor  -  Afterglow EP",
        13.0,
        Color::from_hex(MUTED),
    );

    // Progress: track, played portion, knob.
    let bar = Rect::new(360.0, 478.0, 540.0, 6.0);
    rect(
        &mut list,
        bar,
        solid(Color::from_hex(0x232838)),
        3.0,
        Vec::new(),
    );
    rect(
        &mut list,
        Rect::new(360.0, 478.0, 540.0 * 0.38, 6.0),
        horizontal(Color::from_hex(ACCENT), Color::from_hex(0x22D3EE)),
        3.0,
        Vec::new(),
    );
    rect(
        &mut list,
        Rect::new(360.0 + 540.0 * 0.38 - 7.0, 473.0, 14.0, 16.0),
        solid(Color::from_hex(TEXT)),
        7.0,
        Vec::new(),
    );
    text(
        &mut list,
        360.0,
        496.0,
        "1:24",
        11.0,
        Color::from_hex(MUTED),
    );
    text_right(
        &mut list,
        900.0,
        496.0,
        "3:41",
        11.0,
        Color::from_hex(MUTED),
    );

    // Transport: prev, play, next. Play is a pill with the accent gradient.
    circle(
        &mut list,
        470.0,
        548.0,
        20.0,
        solid(Color::from_hex(0x1B2030)),
    );
    text_centered(&mut list, 470.0, 542.0, "<<", 13.0, Color::from_hex(TEXT));
    rect(
        &mut list,
        Rect::new(494.0, 528.0, 92.0, 40.0),
        horizontal(Color::from_hex(ACCENT), Color::from_hex(0x9D7BFF)),
        20.0,
        Vec::new(),
    );
    text_centered(
        &mut list,
        540.0,
        542.0,
        "PLAY",
        13.0,
        Color::from_hex(0xF7F5FF),
    );
    circle(
        &mut list,
        610.0,
        548.0,
        20.0,
        solid(Color::from_hex(0x1B2030)),
    );
    text_centered(&mut list, 610.0, 542.0, ">>", 13.0, Color::from_hex(TEXT));

    // Volume, right of transport.
    text(&mut list, 690.0, 542.0, "VOL", 11.0, Color::from_hex(MUTED));
    rect(
        &mut list,
        Rect::new(726.0, 546.0, 174.0, 5.0),
        solid(Color::from_hex(0x232838)),
        2.5,
        Vec::new(),
    );
    rect(
        &mut list,
        Rect::new(726.0, 546.0, 174.0 * 0.62, 5.0),
        solid(Color::from_hex(0x5F6B85)),
        2.5,
        Vec::new(),
    );

    // Footer status line: the interop proof, stated where it belongs.
    rect(
        &mut list,
        Rect::new(0.0, H as f32 - 26.0, W as f32, 26.0),
        solid(Color::from_hex(0x070A11)),
        0.0,
        Vec::new(),
    );
    text(
        &mut list,
        16.0,
        H as f32 - 19.0,
        "rendered by rih-render  |  search via yt-dlp subprocess  |  0 foreign runtimes in-process",
        10.0,
        Color::from_hex(0x556074),
    );

    list
}

fn rgba(value: u32, alpha: f32) -> Color {
    let mut color = Color::from_hex(value);
    color.a = alpha;
    color
}

fn solid(color: Color) -> Brush {
    Brush::Solid(color)
}

fn vertical(from: Color, to: Color) -> Brush {
    Brush::LinearGradient(LinearGradient {
        start: Point::new(0.0, 0.0),
        end: Point::new(0.0, 1.0),
        stops: vec![GradientStop::new(0.0, from), GradientStop::new(1.0, to)],
    })
}

fn horizontal(from: Color, to: Color) -> Brush {
    Brush::LinearGradient(LinearGradient {
        start: Point::new(0.0, 0.0),
        end: Point::new(1.0, 0.0),
        stops: vec![GradientStop::new(0.0, from), GradientStop::new(1.0, to)],
    })
}

fn diagonal(from: Color, to: Color) -> Brush {
    Brush::LinearGradient(LinearGradient {
        start: Point::new(0.0, 0.0),
        end: Point::new(1.0, 1.0),
        stops: vec![GradientStop::new(0.0, from), GradientStop::new(1.0, to)],
    })
}

fn radial(from: Color, to: Color) -> Brush {
    Brush::RadialGradient(RadialGradient {
        center: Point::new(0.5, 0.45),
        radius: 0.75,
        stops: vec![GradientStop::new(0.0, from), GradientStop::new(1.0, to)],
    })
}

fn rect(list: &mut DisplayList, rect: Rect, brush: Brush, radius: f32, shadows: Vec<BoxShadow>) {
    list.push(DrawCommand::FillRect {
        rect,
        brush,
        radius: BorderRadius::all(radius),
        border: None,
        shadows,
        backdrop: None,
    });
}

fn circle(list: &mut DisplayList, center_x: f32, center_y: f32, radius: f32, brush: Brush) {
    list.push(DrawCommand::FillRect {
        rect: Rect::new(
            center_x - radius,
            center_y - radius,
            radius * 2.0,
            radius * 2.0,
        ),
        brush,
        radius: BorderRadius::all(radius),
        border: None,
        shadows: Vec::new(),
        backdrop: None,
    });
}

fn text(list: &mut DisplayList, x: f32, y: f32, value: &str, size: f32, color: Color) {
    list.push(DrawCommand::DrawText {
        origin: Point::new(x, y),
        text: value.to_string(),
        color,
        font_size: size,
    });
}

fn text_width(value: &str, size: f32) -> f32 {
    value.chars().count() as f32 * (6.0 / 7.0) * size
}

fn text_right(list: &mut DisplayList, right: f32, y: f32, value: &str, size: f32, color: Color) {
    text(list, right - text_width(value, size), y, value, size, color);
}

fn text_centered(
    list: &mut DisplayList,
    center: f32,
    y: f32,
    value: &str,
    size: f32,
    color: Color,
) {
    text(
        list,
        center - text_width(value, size) * 0.5,
        y,
        value,
        size,
        color,
    );
}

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

fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((width as usize * 3 + 1) * height as usize);
    for y in 0..height as usize {
        raw.push(0);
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
