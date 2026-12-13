//! Music player preview, rendered entirely by RIH.
//!
//! Every pixel is produced by `rih-render`'s software rasterizer from a
//! `DisplayList`, and every string is shaped and rasterized by `rih-text`
//! through cosmic-text. No image file, no HTML, no foreign renderer.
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

    let mut painter = Painter::new();
    scene(&mut painter);
    let report = painter.report();
    let list = std::mem::take(&mut painter.list);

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
    drop(rasterizer);
    println!("painter: {report}");
}

struct Painter {
    list: DisplayList,
    shaper: Option<CosmicTextShaper>,
    shaped: usize,
    failed: usize,
}

impl Painter {
    fn new() -> Self {
        let shaper = Some(CosmicTextShaper::new());
        Self {
            list: DisplayList::new(),
            shaper,
            shaped: 0,
            failed: 0,
        }
    }

    fn report(&self) -> String {
        match self
            .shaper
            .as_ref()
            .and_then(|s| s.glyph_cache_stats().ok())
        {
            Some(stats) => format!(
                "shaped {} runs, {} failed, glyph cache hits={} misses={} evictions={} bytes={}",
                self.shaped, self.failed, stats.hits, stats.misses, stats.evictions, stats.bytes
            ),
            None => format!(
                "shaped {} runs, {} failed, no shaper",
                self.shaped, self.failed
            ),
        }
    }

    fn layout(&mut self, value: &str, size: f32) -> Option<TextLayout> {
        let style = TextStyle {
            font_size: size,
            ..TextStyle::default()
        };
        let shaper = self.shaper.as_mut()?;
        match shaper.shape(value, &style, TextConstraints::default()) {
            Ok(layout) => {
                self.shaped += 1;
                Some(layout)
            }
            Err(_) => {
                self.failed += 1;
                None
            }
        }
    }

    fn width(&mut self, value: &str, size: f32) -> f32 {
        match self.layout(value, size) {
            Some(layout) => layout.size.width,
            None => value.chars().count() as f32 * 0.6 * size,
        }
    }

    fn text(&mut self, x: f32, y: f32, value: &str, size: f32, color: u32) {
        let color = Color::from_hex(color);
        if let Some(layout) = self.layout(value, size) {
            self.list.push(DrawCommand::DrawTextLayout {
                origin: Point::new(x, y),
                text: value.to_string(),
                layout,
                color,
                fallback_font_size: size,
            });
        } else {
            self.list.push(DrawCommand::DrawText {
                origin: Point::new(x, y),
                text: value.to_string(),
                color,
                font_size: size,
            });
        }
    }

    fn text_right(&mut self, right: f32, y: f32, value: &str, size: f32, color: u32) {
        let x = right - self.width(value, size);
        self.text(x, y, value, size, color);
    }

    fn text_center(&mut self, center: f32, y: f32, value: &str, size: f32, color: u32) {
        let x = center - self.width(value, size) * 0.5;
        self.text(x, y, value, size, color);
    }

    fn rect(&mut self, rect: Rect, brush: Brush, radius: f32, shadows: Vec<BoxShadow>) {
        self.list.push(DrawCommand::FillRect {
            rect,
            brush,
            radius: BorderRadius::all(radius),
            border: None,
            shadows,
            backdrop: None,
        });
    }

    fn circle(&mut self, cx: f32, cy: f32, radius: f32, brush: Brush) {
        self.rect(
            Rect::new(cx - radius, cy - radius, radius * 2.0, radius * 2.0),
            brush,
            radius,
            Vec::new(),
        );
    }
}

fn scene(p: &mut Painter) {
    p.rect(
        Rect::new(0.0, 0.0, W as f32, H as f32),
        vertical(0x0D1120, 0x05070C),
        0.0,
        Vec::new(),
    );
    p.rect(
        Rect::new(300.0, 40.0, 620.0, 420.0),
        radial(0x2A1E5C, 0x0A0D16),
        24.0,
        Vec::new(),
    );

    p.rect(
        Rect::new(0.0, 0.0, 300.0, H as f32),
        solid(SURFACE_1),
        0.0,
        Vec::new(),
    );
    p.rect(
        Rect::new(20.0, 24.0, 260.0, 40.0),
        solid(SURFACE_2),
        12.0,
        Vec::new(),
    );
    p.text(36.0, 36.0, "Search a song or artist", 14.0, MUTED);
    p.text(20.0, 84.0, "RESULTS", 11.0, MUTED);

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
            p.rect(
                Rect::new(14.0, y, 272.0, 56.0),
                solid(0x1F2440),
                12.0,
                Vec::new(),
            );
            p.rect(
                Rect::new(14.0, y + 12.0, 3.0, 32.0),
                solid(ACCENT),
                2.0,
                Vec::new(),
            );
        }
        p.rect(
            Rect::new(28.0, y + 8.0, 40.0, 40.0),
            diagonal(
                if selected { 0x8B6BFF } else { 0x2A3145 },
                if selected { 0x3B2E7A } else { 0x1B2030 },
            ),
            8.0,
            Vec::new(),
        );
        p.text(80.0, y + 12.0, title, 14.0, TEXT);
        p.text(80.0, y + 32.0, artist, 11.0, MUTED);
        p.text_right(278.0, y + 20.0, length, 11.0, MUTED);
    }

    let art = Rect::new(360.0, 60.0, 300.0, 300.0);
    p.rect(
        art,
        diagonal(0x8B6BFF, 0x22D3EE),
        20.0,
        vec![BoxShadow {
            offset_x: 0.0,
            offset_y: 18.0,
            blur_radius: 46.0,
            spread: -6.0,
            color: rgba(0x000000, 0.55),
        }],
    );
    p.circle(510.0, 210.0, 80.0, solid_color(rgba(0x0B0E16, 0.55)));
    p.circle(510.0, 210.0, 32.0, diagonal(0xF2F4F8, 0xB9C0D4));
    p.circle(510.0, 210.0, 6.0, solid(0x0B0E16));

    p.text(360.0, 392.0, "Midnight Drive", 28.0, TEXT);
    p.text(360.0, 432.0, "Neon Harbor  -  Afterglow EP", 13.0, MUTED);

    let bar = Rect::new(360.0, 478.0, 540.0, 6.0);
    p.rect(bar, solid(0x232838), 3.0, Vec::new());
    p.rect(
        Rect::new(360.0, 478.0, 540.0 * 0.38, 6.0),
        horizontal(ACCENT, 0x22D3EE),
        3.0,
        Vec::new(),
    );
    p.rect(
        Rect::new(360.0 + 540.0 * 0.38 - 7.0, 473.0, 14.0, 16.0),
        solid(TEXT),
        7.0,
        Vec::new(),
    );
    p.text(360.0, 496.0, "1:24", 11.0, MUTED);
    p.text_right(900.0, 496.0, "3:41", 11.0, MUTED);

    p.circle(470.0, 548.0, 20.0, solid(0x1B2030));
    p.text_center(470.0, 540.0, "<", 13.0, TEXT);
    p.rect(
        Rect::new(494.0, 528.0, 92.0, 40.0),
        horizontal(ACCENT, 0x9D7BFF),
        20.0,
        Vec::new(),
    );
    p.text_center(540.0, 540.0, "Play", 14.0, 0xF7F5FF);
    p.circle(610.0, 548.0, 20.0, solid(0x1B2030));
    p.text_center(610.0, 540.0, ">", 13.0, TEXT);

    p.text(690.0, 540.0, "Vol", 11.0, MUTED);
    p.rect(
        Rect::new(726.0, 546.0, 174.0, 5.0),
        solid(0x232838),
        2.5,
        Vec::new(),
    );
    p.rect(
        Rect::new(726.0, 546.0, 174.0 * 0.62, 5.0),
        solid(0x5F6B85),
        2.5,
        Vec::new(),
    );

    p.rect(
        Rect::new(0.0, H as f32 - 26.0, W as f32, 26.0),
        solid(0x070A11),
        0.0,
        Vec::new(),
    );
    p.text(
        16.0,
        H as f32 - 21.0,
        "rih-render software rasterizer  |  search via yt-dlp subprocess  |  0 foreign runtimes in-process",
        11.0,
        0x556074,
    );
}

fn solid(value: u32) -> Brush {
    Brush::Solid(Color::from_hex(value))
}

fn solid_color(color: Color) -> Brush {
    Brush::Solid(color)
}

fn rgba(value: u32, alpha: f32) -> Color {
    let mut color = Color::from_hex(value);
    color.a = alpha;
    color
}

fn vertical(from: u32, to: u32) -> Brush {
    Brush::LinearGradient(LinearGradient {
        start: Point::new(0.0, 0.0),
        end: Point::new(0.0, 1.0),
        stops: vec![
            GradientStop::new(0.0, Color::from_hex(from)),
            GradientStop::new(1.0, Color::from_hex(to)),
        ],
    })
}

fn horizontal(from: u32, to: u32) -> Brush {
    Brush::LinearGradient(LinearGradient {
        start: Point::new(0.0, 0.0),
        end: Point::new(1.0, 0.0),
        stops: vec![
            GradientStop::new(0.0, Color::from_hex(from)),
            GradientStop::new(1.0, Color::from_hex(to)),
        ],
    })
}

fn diagonal(from: u32, to: u32) -> Brush {
    Brush::LinearGradient(LinearGradient {
        start: Point::new(0.0, 0.0),
        end: Point::new(1.0, 1.0),
        stops: vec![
            GradientStop::new(0.0, Color::from_hex(from)),
            GradientStop::new(1.0, Color::from_hex(to)),
        ],
    })
}

fn radial(from: u32, to: u32) -> Brush {
    Brush::RadialGradient(RadialGradient {
        center: Point::new(0.5, 0.45),
        radius: 0.75,
        stops: vec![
            GradientStop::new(0.0, Color::from_hex(from)),
            GradientStop::new(1.0, Color::from_hex(to)),
        ],
    })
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
