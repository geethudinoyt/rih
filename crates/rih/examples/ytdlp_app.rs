//! A working RIH app: search YouTube through `yt-dlp` and show the results.
//!
//! This is the interop thesis in one file. The Python program runs in its own
//! process; its output arrives on the UI thread through `WakeHandle`; the frame
//! loop never blocks. The window is drawn by RIH, the text is shaped by
//! `rih-text`, and nothing from Python enters this process.
//!
//!     cargo run -p rih --example ytdlp_app

use std::cell::RefCell;
use std::collections::HashMap;
use std::process::Stdio;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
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

struct Rows {
    model: Shared,
    shaper: RefCell<Option<CosmicTextShaper>>,
    cache: RefCell<HashMap<String, TextLayout>>,
}

impl Rows {
    fn new(model: Shared) -> Self {
        Self {
            model,
            shaper: RefCell::new(CosmicTextShaper::new().into()),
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
        let mut y = bounds.origin.y + 4.0;
        for row in model.rows.iter().take(9) {
            match self.layout_for(row, 15.0) {
                Some(layout) => list.push(DrawCommand::DrawTextLayout {
                    origin: Point::new(bounds.origin.x, y),
                    text: row.clone(),
                    layout,
                    color: Color::from_hex(0xDCE3F0),
                    fallback_font_size: 15.0,
                }),
                None => list.push(DrawCommand::DrawText {
                    origin: Point::new(bounds.origin.x, y),
                    text: row.clone(),
                    color: Color::from_hex(0xDCE3F0),
                    font_size: 15.0,
                }),
            }
            y += 26.0;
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

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let model: Shared = Rc::new(RefCell::new(Model {
        status: "type a query, press Search".into(),
        ..Model::default()
    }));

    let (sender, receiver): (Sender<Result<Vec<String>, String>>, Receiver<_>) = mpsc::channel();
    let wake: Arc<Mutex<Option<WakeHandle>>> = Arc::new(Mutex::new(None));

    let query_model = Rc::clone(&model);
    let search_model = Rc::clone(&model);
    let search_sender = sender.clone();
    let search_wake = Arc::clone(&wake);

    let root = Container::new("root")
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
                .with_placeholder("Search a song, artist or album")
                .with_accessible_label("Search query")
                .on_change(move |value| {
                    query_model.borrow_mut().query = value.to_string();
                }),
        )
        .with_child(Button::new("search", "Search").on_click(move || {
            let query = search_model.borrow().query.trim().to_string();
            if query.is_empty() {
                search_model.borrow_mut().status = "empty query".into();
                return;
            }
            search_model.borrow_mut().status = format!("searching for {query} ...");
            let sender = search_sender.clone();
            let wake = Arc::clone(&search_wake);
            thread::spawn(move || {
                let result = search(&query);
                let _ = sender.send(result);
                if let Some(handle) = wake.lock().ok().and_then(|guard| guard.clone()) {
                    let _ = handle.wake();
                }
            });
        }))
        .with_child(Status {
            model: Rc::clone(&model),
        })
        .with_child(Rows::new(Rc::clone(&model)));

    let wake_slot = Arc::clone(&wake);
    let wake_model = Rc::clone(&model);

    run_with_wake(
        UiApp::new(root),
        DesktopOptions {
            title: "RIH + yt-dlp".to_string(),
            width: 760,
            height: 560,
        },
        move |handle| {
            if let Ok(mut slot) = wake_slot.lock() {
                *slot = Some(handle);
            }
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

/// Runs the Python tool in its own process and parses the JSON lines it prints.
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
            let duration = field(line, "duration").unwrap_or_default();
            let seconds = duration.parse::<f64>().unwrap_or(0.0) as u64;
            let stamp = format!("{}:{:02}", seconds / 60, seconds % 60);
            rows.push(format!("{title}   {stamp}"));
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

/// Minimal extraction of one JSON string field, so the example needs no serde.
fn field(line: &str, name: &str) -> Option<String> {
    let key = format!("\"{name}\":\"");
    let start = line.find(&key)? + key.len();
    let rest = &line[start..];
    let mut out = String::new();
    let mut chars = rest.chars();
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
