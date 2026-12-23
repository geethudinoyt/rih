//! Widget gallery: every RIH primitive in one frame, rendered by the software rasterizer.
//!
//!     cargo run -p rih --example gallery -- docs/gallery.png

use std::fs;
use std::sync::Arc;

use rih::prelude::*;

const W: u32 = 1100;
const H: u32 = 940;

fn main() {
    let target = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "target/gallery.png".to_string());

    let mut app = UiApp::new(scene());
    let size = Size::new(W as f32, H as f32);
    let frame = app.render_frame(size);

    let mut framebuffer = Framebuffer::new(W, H);
    framebuffer.clear(Color::from_hex(0x0B0F19));
    let mut rasterizer = Rasterizer::new();
    rasterizer.rasterize(&frame.display_list, &mut framebuffer);

    let png = encode_png(framebuffer.width, framebuffer.height, &framebuffer.pixels);
    if let Some(parent) = std::path::Path::new(&target).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = fs::create_dir_all(parent);
        }
    }
    match fs::write(&target, &png) {
        Ok(()) => println!(
            "wrote {target} ({} commands, {} KiB)",
            frame.display_list.commands().len(),
            png.len() / 1024
        ),
        Err(error) => eprintln!("could not write {target}: {error}"),
    }
}

fn section(id: &str, title: &str, tokens: Tokens) -> Card {
    Card::new(id)
        .with_tokens(tokens)
        .with_style(LayoutStyle {
            direction: FlexDirection::Column,
            align_items: AlignItems::Stretch,
            padding: Edges::all(tokens.space_l),
            gap: tokens.space_m,
            auto_size: true,
            ..LayoutStyle::default()
        })
        .with_child(
            Text::new(format!("{id}-title"), title)
                .with_size(tokens.text_caption)
                .with_color(tokens.text_muted),
        )
}

fn row(id: &str, tokens: Tokens) -> Container {
    Container::new(id).with_style(LayoutStyle {
        direction: FlexDirection::Row,
        align_items: AlignItems::Center,
        gap: tokens.space_m,
        auto_size: true,
        ..LayoutStyle::default()
    })
}

fn scene() -> Container {
    let tokens = Tokens::dark();

    let controls = section("controls", "CONTROLS", tokens)
        .with_child(
            row("controls-row", tokens)
                .with_child(Button::new("button", "Button").with_tokens(tokens))
                .with_child(
                    Checkbox::new("checkbox", "Checkbox")
                        .with_tokens(tokens)
                        .checked(true),
                )
                .with_child(Switch::new("switch").with_tokens(tokens).checked(true))
                .with_child(Chip::new("chip", "Chip").with_tokens(tokens).selected(true))
                .with_child(Badge::new("badge", "New").with_tokens(tokens))
                .with_child(Avatar::new("avatar", "Ruthvik Reddy").with_tokens(tokens))
                .with_child(Link::new("link", "Link").with_tokens(tokens)),
        )
        .with_child(Slider::new("slider", 0.65).with_tokens(tokens))
        .with_child(ProgressBar::new("progress", 0.4).with_tokens(tokens))
        .with_child(
            Tabs::new("tabs", ["Search", "Queue", "Settings"])
                .with_tokens(tokens)
                .selected(1),
        );

    let content = section("content", "CONTENT", tokens)
        .with_child(
            ListItem::new("item-1", "Midnight Drive")
                .with_tokens(tokens)
                .with_subtitle("Neon Harbor")
                .with_trailing("3:41"),
        )
        .with_child(
            ListItem::new("item-2", "Paper Planes")
                .with_tokens(tokens)
                .with_subtitle("Kel & The Static")
                .with_trailing("4:02"),
        )
        .with_child(Divider::horizontal("divider").with_tokens(tokens))
        .with_child(
            Text::new(
                "paragraph",
                "This paragraph wraps at its explicit width: the layout engine measures the shaped height and the rasterizer draws it line by line.",
            )
            .with_wrap()
            .with_color(tokens.text_muted)
            .with_style(LayoutStyle {
                width: Some(520.0),
                ..LayoutStyle::default()
            }),
        )
        .with_child(
            TextField::multiline(
                "notes",
                "Multi-line text fields wrap at their width, scroll to the caret\nand edit line by line.",
            )
            .with_accessible_label("Notes")
            .with_shaper(CosmicTextShaper::new())
            .with_style(LayoutStyle {
                width: Some(420.0),
                height: Some(72.0),
                ..LayoutStyle::default()
            }),
        )
        .with_child(
            row("content-row", tokens)
                .with_child(
                    TextField::new("field", "Text field").with_accessible_label("Text field"),
                )
                .with_child(Spinner::new("spinner").with_tokens(tokens))
                .with_child(
                    ImageView::new("art", Arc::new(sample_art(56)))
                        .with_radius(BorderRadius::all(12.0))
                        .with_accessible_label("Album art"),
                ),
        )
        .with_child(
            row("overlay-row", tokens)
                .with_child(
                    Text::new("overlay-caption", "Absolute overlay:").with_color(tokens.text_muted),
                )
                .with_child(
                    Container::new("overlay-host")
                        .with_style(LayoutStyle {
                            width: Some(220.0),
                            height: Some(56.0),
                            padding: Edges::all(8.0),
                            ..LayoutStyle::default()
                        })
                        .with_background(tokens.surface)
                        .with_radius(tokens.radius_s)
                        .with_child(
                            Text::new("overlay-text", "Content under the overlay")
                                .with_color(tokens.text_muted),
                        )
                        .with_child(
                            Container::new("overlay")
                                .with_style(LayoutStyle {
                                    absolute: true,
                                    margin: Edges::all(6.0),
                                    ..LayoutStyle::default()
                                })
                                .with_background(Color {
                                    a: 0.35,
                                    ..tokens.accent
                                })
                                .with_radius(tokens.radius_s),
                        ),
                ),
        );

    let scrolling = section("scrolling", "SCROLLABLE + CANVAS", tokens).with_child(
        Container::new("panes")
            .with_style(LayoutStyle {
                direction: FlexDirection::Row,
                gap: tokens.space_l,
                height: Some(160.0),
                ..LayoutStyle::default()
            })
            .with_child(
                Scrollable::new("scroll")
                    .with_scrollbar_width(6.0)
                    .with_style(LayoutStyle {
                        width: Some(360.0),
                        height: Some(160.0),
                        flex_grow: 0.0,
                        direction: FlexDirection::Column,
                        align_items: AlignItems::Stretch,
                        ..LayoutStyle::default()
                    })
                    .with_child(
                        Container::new("scroll-content")
                            .with_style(LayoutStyle {
                                direction: FlexDirection::Column,
                                height: Some(520.0),
                                gap: tokens.space_s,
                                ..LayoutStyle::default()
                            })
                            .with_child(
                                Text::new("scroll-0", "Row 0 - clipped list")
                                    .with_color(tokens.text),
                            )
                            .with_child(Text::new("scroll-1", "Row 1").with_color(tokens.text))
                            .with_child(Text::new("scroll-2", "Row 2").with_color(tokens.text))
                            .with_child(Text::new("scroll-3", "Row 3").with_color(tokens.text))
                            .with_child(Text::new("scroll-4", "Row 4").with_color(tokens.text))
                            .with_child(Text::new("scroll-5", "Row 5").with_color(tokens.text)),
                    ),
            )
            .with_child(
                CustomCanvas::new(
                    "chart",
                    LayoutStyle {
                        width: Some(320.0),
                        height: Some(160.0),
                        ..LayoutStyle::default()
                    },
                    |bounds, list| {
                        let bars = [0.35_f32, 0.6, 0.45, 0.8, 0.55, 0.95, 0.7];
                        let gap = 8.0;
                        let bar_width = (bounds.size.width - gap * (bars.len() as f32 - 1.0))
                            / bars.len() as f32;
                        for (index, value) in bars.iter().enumerate() {
                            let height = bounds.size.height * value;
                            list.push(DrawCommand::FillRect {
                                rect: Rect::new(
                                    bounds.origin.x + index as f32 * (bar_width + gap),
                                    bounds.max_y() - height,
                                    bar_width,
                                    height,
                                ),
                                brush: Brush::Solid(Color::from_hex(0x22D3EE)),
                                radius: BorderRadius::all(4.0),
                                border: None,
                                shadows: Vec::new(),
                                backdrop: None,
                            });
                        }
                    },
                )
                .with_accessible_label("Weekly listens chart"),
            ),
    );

    Container::new("root")
        .with_background(tokens.background)
        .with_style(LayoutStyle {
            direction: FlexDirection::Column,
            align_items: AlignItems::Stretch,
            padding: Edges::all(tokens.space_xl),
            gap: tokens.space_l,
            ..LayoutStyle::default()
        })
        .with_child(
            Text::new("title", "RIH widgets")
                .with_size(tokens.text_display)
                .with_color(tokens.text),
        )
        .with_child(controls)
        .with_child(content)
        .with_child(scrolling)
        .with_child(
            Text::new(
                "footer",
                "Every pixel rasterized by rih-render; every string shaped by rih-text.",
            )
            .with_size(tokens.text_caption)
            .with_color(tokens.text_muted),
        )
}

/// Procedural cover so the gallery needs no image assets.
fn sample_art(size: u32) -> Image {
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    let last = (size - 1).max(1) as f32;
    for y in 0..size {
        for x in 0..size {
            let fx = x as f32 / last;
            let fy = y as f32 / last;
            let ring = ((fx * 9.0 + fy * 5.0).sin() * 0.5 + 0.5) * 0.5;
            pixels.extend_from_slice(&[
                ((0.35 + ring + fy * 0.2).min(1.0) * 255.0) as u8,
                ((0.10 + fx * 0.45).min(1.0) * 255.0) as u8,
                ((0.55 - fy * 0.25 + ring).clamp(0.0, 1.0) * 255.0) as u8,
                255,
            ]);
        }
    }
    Image::from_rgba(size, size, pixels).expect("sample art is well formed")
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
