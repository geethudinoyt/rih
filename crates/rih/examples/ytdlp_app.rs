//! A working RIH app: search YouTube through `yt-dlp`.
//!
//! Three modes, one code path for drawing:
//!
//!     cargo run -p rih --example ytdlp_app                  # the window
//!     cargo run -p rih --example ytdlp_app -- --search "lofi hip hop"
//!     cargo run -p rih --example ytdlp_app -- --headless out.png
//!
//! The Python tool runs in its own process. Results cross back through
//! `WakeHandle`, so the frame loop never blocks on it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::process::Stdio;
use std::rc::Rc;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use rih::prelude::*;
use rih_desktop::{run_with_wake, DesktopOptions, WakeHandle};

type Shared = Rc<RefCell<Model>>;

#[derive(Default)]
struct Model {
    query: String,
    status: String,
    rows: Vec<String>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();

    if let Some(index) = args.iter().position(|arg| arg == "--search") {
        let query = args.get(index + 1).cloned().unwrap_or_default();
        match search(&query) {
            Ok(rows) => {
                println!("{} results for {query:?}", rows.len());
                for row in rows {
                    println!("  {row}");
                }
            }
            Err(error) => eprintln!("search failed: {error}"),
        }
        return Ok(());
    }

    if let Some(index) = args.iter().position(|arg| arg == "--headless") {
        let path = args
            .get(index + 1)
            .cloned()
            .unwrap_or_else(|| "target/ytdlp-app.png".to_string());
        let query = args
            .iter()
            .position(|arg| arg == "--query")
            .and_then(|i| args.get(i + 1))
            .cloned()
            .unwrap_or_else(|| "lofi hip hop".to_string());
        let model: Shared = Rc::new(RefCell::new(Model::default()));
        match search(&query) {
            Ok(rows) => {
                let mut state = model.borrow_mut();
                state.status = format!("{} results for {query}", rows.len());
                state.rows = rows;
            }
            Err(error) => model.borrow_mut().status = format!("failed: {error}"),
        }
        let mut app = UiApp::new(build(Rc::clone(&model), || {}));
        let size = Size::new(760.0, 560.0);
        let frame = app.render_frame(size);
        let mut framebuffer = Framebuffer::new(size.width as u32, size.height as u32);
        framebuffer.clear(Color::from_hex(0x0B0F19));
        let mut rasterizer = Rasterizer::new();
        rasterizer.rasterize(&frame.display_list, &mut framebuffer);
        let png = encode_png(framebuffer.width, framebuffer.height, &framebuffer.pixels);
        std::fs::write(&path, png)?;
        println!("wrote {path}");
        return Ok(());
    }

    run_window()
}

fn run_window() -> Result<(), Box<dyn std::error::Error>> {
    let model: Shared = Rc::new(RefCell::new(Model {
        status: "type a query, press Search".into(),
        ..Model::default()
    }));
    let (sender, receiver) = mpsc::channel();
    let wake: Arc<Mutex<Option<WakeHandle>>> = Arc::new(Mutex::new(None));

    let search_model = Rc::clone(&model);
    let search_sender = sender.clone();
    let search_wake = Arc::clone(&wake);
    let on_search = move || {
        let query = search_model.borrow().query.trim().to_string();
        if query.is_empty() {
            search_model.borrow_mut().status = "type something first".into();
            return;
        }
        search_model.borrow_mut().status = format!("searching {query} ...");
        spawn_search(query, search_sender.clone(), Arc::clone(&search_wake));
    };

    let root = build(Rc::clone(&model), on_search);

    let wake_slot = Arc::clone(&wake);
    let wake_model = Rc::clone(&model);
    let boot_sender = sender;
    let boot_model = Rc::clone(&model);

    run_with_wake(
        UiApp::new(root),
        DesktopOptions {
            title: "RIH + yt-dlp".to_string(),
            width: 760,
            height: 560,
        },
        move |handle| {
            if let Ok(mut slot) = wake_slot.lock() {
                *slot = Some(handle.clone());
            }
            boot_model.borrow_mut().status = "loading lofi hip hop ...".into();
            let sender = boot_sender.clone();
            thread::spawn(move || {
                let _ = sender.send(search("lofi hip hop"));
                let _ = handle.wake();
            });
        },
        move |_app| {
            while let Ok(result) = receiver.try_recv() {
                let mut model = wake_model.borrow_mut();
                match result {
                    Ok(rows) => {
                        model.status = format!("{} results", rows.len());
                        model.rows = rows;
                    }
                    Err(error) => {
                        model.status = format!("failed: {error}");
                        model.rows.clear();
                    }
                }
            }
        },
    )?;
    Ok(())
}

fn spawn_search(
    query: String,
    sender: Sender<Result<Vec<String>, String>>,
    wake: Arc<Mutex<Option<WakeHandle>>>,
) {
    thread::spawn(move || {
        let _ = sender.send(search(&query));
        if let Some(handle) = wake.lock().ok().and_then(|guard| guard.clone()) {
            let _ = handle.wake();
        }
    });
}

fn build(model: Shared, on_search: impl FnMut() + 'static) -> Container {
    let change_model = Rc::clone(&model);
    Container::new("root")
        .with_background(Color::from_hex(0x0B0F19))
        .with_style(LayoutStyle {
            direction: FlexDirection::Column,
            padding: Edges::all(18.0),
            gap: 10.0,
            ..LayoutStyle::default()
        })
        .with_child(Text::new("title", "Search YouTube via yt-dlp").with_size(20.0))
        .with_child(
            TextField::new("query", "")
                .with_placeholder("search a song, artist or album")
                .with_accessible_label("Search query")
                .on_change(move |value| {
                    change_model.borrow_mut().query = value.to_string();
                }),
        )
        .with_child(Button::new("search", "Search").on_click(on_search))
        .with_child(Status {
            model: Rc::clone(&model),
        })
        .with_child(Rows::new(model))
}

struct Rows {
    model: Shared,
    shaper: RefCell<Option<CosmicTextShaper>>,
    cache: RefCell<HashMap<String, TextLayout>>,
}

impl Rows {
    fn new(model: Shared) -> Self {
        Self {
            model,
            shaper: RefCell::new(Some(CosmicTextShaper::new())),
            cache: RefCell::new(HashMap::new()),
        }
    }

    fn layout_for(&self, line: &str, size: f32) -> Option<TextLayout> {
        let key = format!("{size}:{line}");
        if let Some(cached) = self.cache.borrow().get(&key) {
            return Some(cached.clone());
        }
        let mut guard = self.shaper.borrow_mut();
        let shaper = guard.as_mut()?;
        let style = TextStyle {
            font_size: size,
            ..TextStyle::default()
        };
        let layout = shaper
            .shape(line, &style, TextConstraints::default())
            .ok()?;
        self.cache.borrow_mut().insert(key, layout.clone());
        Some(layout)
    }
}

impl Widget for Rows {
    fn id(&self) -> &str {
        "rows"
    }

    fn layout_style(&self) -> LayoutStyle {
        LayoutStyle {
            flex_grow: 1.0,
            ..LayoutStyle::default()
        }
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        let model = self.model.borrow();
        let mut y = bounds.origin.y + 6.0;
        for (index, row) in model.rows.iter().take(9).enumerate() {
            if index % 2 == 0 {
                list.push(DrawCommand::FillRect {
                    rect: Rect::new(bounds.origin.x, y - 4.0, bounds.size.width, 30.0),
                    brush: Brush::Solid(Color::from_hex(0x121724)),
                    radius: BorderRadius::all(6.0),
                    border: None,
                    shadows: Vec::new(),
                    backdrop: None,
                });
            }
            match self.layout_for(row, 15.0) {
                Some(layout) => list.push(DrawCommand::DrawTextLayout {
                    origin: Point::new(bounds.origin.x + 10.0, y),
                    text: row.clone(),
                    layout,
                    color: Color::from_hex(0xDCE3F0),
                    fallback_font_size: 15.0,
                }),
                None => list.push(DrawCommand::DrawText {
                    origin: Point::new(bounds.origin.x + 10.0, y),
                    text: row.clone(),
                    color: Color::from_hex(0xDCE3F0),
                    font_size: 15.0,
                }),
            }
            y += 30.0;
        }
    }

    fn on_event(&mut self, _event: &Event, _bounds: Rect) -> bool {
        false
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new("rows", SemanticRole::Container, bounds);
        node.label = Some(self.model.borrow().status.clone());
        node
    }
}

struct Status {
    model: Shared,
}

impl Widget for Status {
    fn id(&self) -> &str {
        "status"
    }

    fn layout_style(&self) -> LayoutStyle {
        LayoutStyle {
            height: Some(22.0),
            width: Some(600.0),
            ..LayoutStyle::default()
        }
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        list.push(DrawCommand::DrawText {
            origin: Point::new(bounds.origin.x, bounds.origin.y + 3.0),
            text: self.model.borrow().status.clone(),
            color: Color::from_hex(0x7C869B),
            font_size: 12.0,
        });
    }

    fn on_event(&mut self, _event: &Event, _bounds: Rect) -> bool {
        false
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        SemanticNode::new("status", SemanticRole::Text, bounds)
    }
}

fn search(query: &str) -> Result<Vec<String>, String> {
    let program = yt_dlp_path()?;
    let output = std::process::Command::new(program)
        .arg(format!("ytsearch8:{query}"))
        .arg("--flat-playlist")
        .arg("--dump-json")
        .arg("--no-warnings")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| format!("cannot run yt-dlp: {error}"))?;

    if !output.status.success() {
        let text = String::from_utf8_lossy(&output.stderr);
        return Err(text.lines().last().unwrap_or("yt-dlp failed").to_string());
    }

    let text = String::from_utf8_lossy(&output.stdout);
    let mut rows = Vec::new();
    for line in text.lines() {
        if let Some(title) = field(line, "title") {
            let seconds = field(line, "duration")
                .and_then(|value| value.parse::<f64>().ok())
                .unwrap_or(0.0) as u64;
            if seconds > 0 {
                rows.push(format!("{title}   {}:{:02}", seconds / 60, seconds % 60));
            } else {
                rows.push(title);
            }
        }
    }
    Ok(rows)
}

fn yt_dlp_path() -> Result<String, String> {
    let candidates = [
        "yt-dlp".to_string(),
        format!(
            "{}\\Microsoft\\WinGet\\Packages\\yt-dlp.yt-dlp_Microsoft.Winget.Source_8wekyb3d8bbwe\\yt-dlp.exe",
            std::env::var("LOCALAPPDATA").unwrap_or_default()
        ),
    ];
    for candidate in candidates {
        if std::process::Command::new(&candidate)
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok()
        {
            return Ok(candidate);
        }
    }
    Err("yt-dlp not found; install it with: winget install yt-dlp.yt-dlp".into())
}

/// Extract one JSON string field. yt-dlp prints `"title": "value"`, so the
/// colon may be followed by spaces.
fn field(line: &str, name: &str) -> Option<String> {
    let key = format!("\"{name}\":");
    let mut start = line.find(&key)? + key.len();
    let bytes = line.as_bytes();
    while start < bytes.len() && (bytes[start] == b' ' || bytes[start] == b'\t') {
        start += 1;
    }
    if start >= bytes.len() || bytes[start] != b'"' {
        return None;
    }
    start += 1;
    let mut out = String::new();
    let mut chars = line[start..].chars();
    while let Some(character) = chars.next() {
        match character {
            '"' => return Some(out),
            '\\' => match chars.next() {
                Some('n') => out.push(' '),
                Some('t') => out.push(' '),
                Some('u') => {
                    for _ in 0..4 {
                        chars.next();
                    }
                }
                Some(other) => out.push(other),
                None => break,
            },
            other => out.push(other),
        }
    }
    None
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
