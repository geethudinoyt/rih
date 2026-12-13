//! RIH music player: search YouTube with `yt-dlp`, play the audio, watch it move.
//!
//!     cargo run -p rih --example ytdlp_app                     # window
//!     cargo run -p rih --example ytdlp_app -- --search "lofi"  # print results
//!     cargo run -p rih --example ytdlp_app -- --play "lofi" 6  # 6 s of audio
//!     cargo run -p rih --example ytdlp_app -- --headless out.png
//!
//! Python never enters this process: yt-dlp runs as a subprocess, results cross
//! back through `WakeHandle`, and audio is decoded by rodio on its own thread.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::BufReader;
use std::path::PathBuf;
use std::process::Stdio;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rih::prelude::*;
use rih_desktop::{run_with_wake, DesktopOptions, WakeHandle};

type Shared = Rc<RefCell<Model>>;

#[derive(Clone)]
struct Row {
    title: String,
    url: String,
    thumbnail_url: Option<String>,
}

#[derive(Default)]
struct Model {
    query: String,
    status: String,
    rows: Vec<Row>,
    selected_index: Option<usize>,
    playback: Option<Arc<Playback>>,
    artwork_url: Option<String>,
    artwork: Option<rih::render::ImageRef>,
}

struct Playback {
    title: String,
    position_ms: AtomicU64,
    duration_ms: AtomicU64,
    paused: AtomicBool,
    pending_seek_ms: AtomicU64,
    stop: AtomicBool,
}

impl Playback {
    fn new(title: String) -> Arc<Self> {
        Arc::new(Self {
            title,
            position_ms: AtomicU64::new(0),
            duration_ms: AtomicU64::new(0),
            paused: AtomicBool::new(false),
            pending_seek_ms: AtomicU64::new(u64::MAX),
            stop: AtomicBool::new(false),
        })
    }

    fn position(&self) -> f32 {
        self.position_ms.load(Ordering::Relaxed) as f32 / 1000.0
    }

    fn duration(&self) -> f32 {
        self.duration_ms.load(Ordering::Relaxed) as f32 / 1000.0
    }

    fn progress(&self) -> f32 {
        let total = self.duration();
        if total <= 0.0 {
            return 0.0;
        }
        (self.position() / total).clamp(0.0, 1.0)
    }

    fn seek(&self, fraction: f32) {
        let duration_ms = self.duration_ms.load(Ordering::Relaxed);
        if duration_ms == 0 || !fraction.is_finite() {
            return;
        }
        let target_ms = (fraction.clamp(0.0, 1.0) * duration_ms as f32) as u64;
        self.pending_seek_ms.store(target_ms, Ordering::Relaxed);
    }

    fn seek_by_seconds(&self, delta: f32) {
        let duration_ms = self.duration_ms.load(Ordering::Relaxed);
        if duration_ms == 0 {
            return;
        }
        let target = (self.position_ms.load(Ordering::Relaxed) as f32 / 1000.0 + delta)
            .clamp(0.0, duration_ms as f32 / 1000.0);
        self.seek(target / (duration_ms as f32 / 1000.0));
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();

    if let Some(index) = args.iter().position(|arg| arg == "--search") {
        let query = args.get(index + 1).cloned().unwrap_or_default();
        match search(&query) {
            Ok(rows) => {
                println!("{} results for {query:?}", rows.len());
                for row in rows {
                    println!("  {}", row.title);
                }
            }
            Err(error) => eprintln!("search failed: {error}"),
        }
        return Ok(());
    }

    if let Some(index) = args.iter().position(|arg| arg == "--play") {
        let query = args
            .get(index + 1)
            .cloned()
            .unwrap_or_else(|| "lofi".into());
        let seconds: u64 = args
            .get(index + 2)
            .and_then(|value| value.parse().ok())
            .unwrap_or(6);
        let rows = search(&query)?;
        let first = rows.into_iter().next().ok_or("no results")?;
        println!("downloading: {}", first.title);
        let path = download(&first)?;
        println!("playing {} for {seconds}s", path.display());
        let playback = Playback::new(first.title.clone());
        let handle = {
            let playback = Arc::clone(&playback);
            thread::spawn(move || play_file(path, playback, None))
        };
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(seconds) {
            thread::sleep(Duration::from_millis(500));
            println!(
                "  position {:.1}s / {:.1}s  progress {:.0}%",
                playback.position(),
                playback.duration(),
                playback.progress() * 100.0
            );
        }
        playback.stop.store(true, Ordering::Relaxed);
        let _ = handle.join();
        println!("stopped cleanly");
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
        // A sample position so the static preview shows the player bar.
        {
            let playback = Playback::new("Nujabes - Feather".to_string());
            playback.duration_ms.store(175_000, Ordering::Relaxed);
            playback.position_ms.store(68_000, Ordering::Relaxed);
            model.borrow_mut().playback = Some(playback);
        }
        let mut app = UiApp::new(build(Rc::clone(&model), || {}, |_, _| {}));
        let size = Size::new(760.0, 580.0);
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
        status: "loading lofi hip hop ...".into(),
        ..Model::default()
    }));
    let (sender, receiver) = mpsc::channel();
    let (art_sender, art_receiver) = mpsc::channel();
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

    let play_model = Rc::clone(&model);
    let play_wake = Arc::clone(&wake);
    let play_sender = sender.clone();
    let play_art_sender = art_sender.clone();
    let play_row = move |title: String, url: String| {
        play_model.borrow_mut().status = format!("downloading {title}");
        let (next_url, thumbnail_url) = {
            let model = play_model.borrow();
            let current = model.rows.iter().position(|row| row.url == url);
            let next = current
                .and_then(|index| model.rows.get(index + 1))
                .map(|row| row.url.clone());
            let thumbnail = current
                .and_then(|index| model.rows.get(index))
                .and_then(|row| row.thumbnail_url.clone());
            (next, thumbnail)
        };
        {
            let mut model = play_model.borrow_mut();
            model.artwork_url = Some(url.clone());
            model.artwork = None;
        }
        if let Some(thumbnail_url) = thumbnail_url {
            let sender = play_art_sender.clone();
            let wake = Arc::clone(&play_wake);
            let track_url = url.clone();
            thread::spawn(move || {
                let artwork = fetch_thumbnail(&thumbnail_url);
                let _ = sender.send((track_url, artwork));
                if let Some(handle) = wake.lock().ok().and_then(|guard| guard.clone()) {
                    let _ = handle.wake();
                }
            });
        }
        let playback = Playback::new(title);
        play_model.borrow_mut().playback = Some(Arc::clone(&playback));
        let sender = play_sender.clone();
        let wake = Arc::clone(&play_wake);
        thread::spawn(move || {
            let result = download_url(&url);
            match result {
                Ok(path) => {
                    let _ = sender.send(Ok(Vec::new()));
                    if let Some(next_url) = next_url {
                        thread::spawn(move || {
                            if let Err(error) = download_url(&next_url) {
                                eprintln!("next-track prefetch failed: {error}");
                            }
                        });
                    }
                    if let Some(handle) = wake.lock().ok().and_then(|guard| guard.clone()) {
                        let _ = handle.wake();
                        play_file(path, playback, Some(handle));
                    }
                }
                Err(error) => {
                    let _ = sender.send(Err(error));
                }
            }
        });
    };

    let root = build(Rc::clone(&model), on_search, play_row);

    let wake_slot = Arc::clone(&wake);
    let wake_model = Rc::clone(&model);
    let boot_sender = sender.clone();
    let boot_wake = Arc::clone(&wake);

    run_with_wake(
        UiApp::new(root),
        DesktopOptions {
            title: "RIH Music".to_string(),
            width: 760,
            height: 580,
        },
        move |handle| {
            if let Ok(mut slot) = wake_slot.lock() {
                *slot = Some(handle.clone());
            }
            let sender = boot_sender.clone();
            let wake = Arc::clone(&boot_wake);
            thread::spawn(move || {
                let _ = sender.send(search("lofi hip hop"));
                if let Some(handle) = wake.lock().ok().and_then(|guard| guard.clone()) {
                    let _ = handle.wake();
                }
            });
        },
        move |_app| {
            // Progress repaints arrive here; the audio thread wakes us every 100 ms.
            let mut model = wake_model.borrow_mut();
            while let Ok(result) = receiver.try_recv() {
                match result {
                    Ok(rows) => {
                        if !rows.is_empty() {
                            model.status = format!("{} results", rows.len());
                            model.rows = rows;
                        }
                    }
                    Err(error) => model.status = format!("failed: {error}"),
                }
            }
            while let Ok((track_url, artwork)) = art_receiver.try_recv() {
                if model.artwork_url.as_deref() == Some(track_url.as_str()) {
                    model.artwork = artwork;
                }
            }
            if let Some(playback) = &model.playback {
                let paused = playback.paused.load(Ordering::Relaxed);
                model.status = format!(
                    "{}  {:.1}s / {:.1}s  {}",
                    playback.title,
                    playback.position(),
                    playback.duration(),
                    if paused { "paused" } else { "playing" }
                );
            }
        },
    )?;
    Ok(())
}

fn spawn_search(
    query: String,
    sender: Sender<Result<Vec<Row>, String>>,
    wake: Arc<Mutex<Option<WakeHandle>>>,
) {
    thread::spawn(move || {
        let _ = sender.send(search(&query));
        if let Some(handle) = wake.lock().ok().and_then(|guard| guard.clone()) {
            let _ = handle.wake();
        }
    });
}

fn build(
    model: Shared,
    on_search: impl FnMut() + 'static,
    on_play: impl FnMut(String, String) + 'static,
) -> Container {
    let change_model = Rc::clone(&model);
    let pause_model = Rc::clone(&model);
    Container::new("root")
        .with_background(Color::from_hex(0x0B0F19))
        .with_style(LayoutStyle {
            direction: FlexDirection::Column,
            padding: Edges::all(18.0),
            gap: 10.0,
            ..LayoutStyle::default()
        })
        .with_child(Text::new("title", "RIH Music").with_size(22.0))
        .with_child(
            TextField::new("query", "")
                .with_placeholder("search songs")
                .with_accessible_label("Search query")
                .on_change(move |value| {
                    change_model.borrow_mut().query = value.to_string();
                }),
        )
        .with_child(Button::new("search", "Search").on_click(on_search))
        .with_child(Status {
            model: Rc::clone(&model),
        })
        .with_child(Rows::new(model.clone(), on_play))
        .with_child(Player {
            model: Rc::clone(&model),
        })
        .with_child(Button::new("pause", "Play / Pause").on_click(move || {
            if let Some(playback) = pause_model.borrow().playback.clone() {
                let paused = playback.paused.load(Ordering::Relaxed);
                playback.paused.store(!paused, Ordering::Relaxed);
            }
        }))
}

struct Rows {
    model: Shared,
    on_play: RefCell<Box<dyn FnMut(String, String)>>,
    shaper: RefCell<Option<CosmicTextShaper>>,
    cache: RefCell<HashMap<String, TextLayout>>,
    focused: bool,
}

impl Rows {
    fn new(model: Shared, on_play: impl FnMut(String, String) + 'static) -> Self {
        Self {
            model,
            on_play: RefCell::new(Box::new(on_play)),
            shaper: RefCell::new(Some(CosmicTextShaper::new())),
            cache: RefCell::new(HashMap::new()),
            focused: false,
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

    fn row_at(&self, bounds: Rect, point: Point) -> Option<usize> {
        if !bounds.contains(point) {
            return None;
        }
        let index = ((point.y - bounds.origin.y - 6.0) / 30.0).floor();
        if index < 0.0 {
            return None;
        }
        let index = index as usize;
        (index < self.model.borrow().rows.len()).then_some(index)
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
            list.push(DrawCommand::FillRect {
                rect: Rect::new(bounds.origin.x, y - 4.0, bounds.size.width, 30.0),
                brush: Brush::Solid(Color::from_hex(if model.selected_index == Some(index) {
                    0x29324A
                } else if index % 2 == 0 {
                    0x141A28
                } else {
                    0x101523
                })),
                radius: BorderRadius::all(6.0),
                border: None,
                shadows: Vec::new(),
                backdrop: None,
            });
            match self.layout_for(&row.title, 15.0) {
                Some(layout) => list.push(DrawCommand::DrawTextLayout {
                    origin: Point::new(bounds.origin.x + 10.0, y),
                    text: row.title.clone(),
                    layout,
                    color: Color::from_hex(0xDCE3F0),
                    fallback_font_size: 15.0,
                }),
                None => list.push(DrawCommand::DrawText {
                    origin: Point::new(bounds.origin.x + 10.0, y),
                    text: row.title.clone(),
                    color: Color::from_hex(0xDCE3F0),
                    font_size: 15.0,
                }),
            }
            y += 30.0;
        }
        if model.rows.is_empty() {
            list.push(DrawCommand::DrawText {
                origin: Point::new(bounds.origin.x + 10.0, y + 4.0),
                text: model.status.clone(),
                color: Color::from_hex(0x6B7488),
                font_size: 14.0,
            });
        }
    }

    fn on_event(&mut self, event: &Event, bounds: Rect) -> bool {
        if let Event::PointerDown(pointer) = event {
            if pointer.button == Some(PointerButton::Primary) {
                if let Some(index) = self.row_at(bounds, pointer.position) {
                    let row = {
                        let mut model = self.model.borrow_mut();
                        model.selected_index = Some(index);
                        model.rows[index].clone()
                    };
                    (self.on_play.borrow_mut())(row.title, row.url);
                    return true;
                }
            }
        }
        let Event::Key(key) = event else {
            return false;
        };
        if !self.focused || !key.pressed || key.repeat {
            return false;
        }
        match key.key.as_str() {
            "Space" => {
                if let Some(playback) = self.model.borrow().playback.clone() {
                    let paused = playback.paused.load(Ordering::Relaxed);
                    playback.paused.store(!paused, Ordering::Relaxed);
                    true
                } else {
                    false
                }
            }
            "ArrowLeft" | "ArrowRight" => {
                if let Some(playback) = self.model.borrow().playback.clone() {
                    let delta = if key.key == "ArrowLeft" { -5.0 } else { 5.0 };
                    playback.seek_by_seconds(delta);
                    true
                } else {
                    false
                }
            }
            "Enter" => {
                let row = {
                    let model = self.model.borrow();
                    model
                        .selected_index
                        .and_then(|index| model.rows.get(index).cloned())
                        .or_else(|| model.rows.first().cloned())
                };
                if let Some(row) = row {
                    (self.on_play.borrow_mut())(row.title, row.url);
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    fn is_focusable(&self) -> bool {
        true
    }

    fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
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
            height: Some(20.0),
            width: Some(680.0),
            ..LayoutStyle::default()
        }
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        list.push(DrawCommand::DrawText {
            origin: Point::new(bounds.origin.x, bounds.origin.y + 2.0),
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

struct Player {
    model: Shared,
}

impl Widget for Player {
    fn id(&self) -> &str {
        "player"
    }

    fn layout_style(&self) -> LayoutStyle {
        LayoutStyle {
            height: Some(34.0),
            width: Some(680.0),
            ..LayoutStyle::default()
        }
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        let model = self.model.borrow();
        let artwork = model.artwork.clone();
        let art_width = if let Some(image) = artwork {
            list.push(DrawCommand::DrawImage {
                rect: Rect::new(bounds.origin.x, bounds.origin.y, 34.0, 34.0),
                radius: BorderRadius::all(6.0),
                image,
            });
            42.0
        } else {
            0.0
        };
        let track = Rect::new(
            bounds.origin.x + art_width,
            bounds.origin.y + 12.0,
            (bounds.size.width - art_width).max(0.0),
            6.0,
        );
        list.push(DrawCommand::FillRect {
            rect: track,
            brush: Brush::Solid(Color::from_hex(0x232838)),
            radius: BorderRadius::all(3.0),
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        let Some(playback) = &model.playback else {
            return;
        };
        let progress = playback.progress();
        if progress > 0.0 {
            list.push(DrawCommand::FillRect {
                rect: Rect::new(
                    track.origin.x,
                    track.origin.y,
                    track.size.width * progress,
                    track.size.height,
                ),
                brush: Brush::LinearGradient(LinearGradient {
                    start: Point::new(0.0, 0.0),
                    end: Point::new(1.0, 0.0),
                    stops: vec![
                        GradientStop::new(0.0, Color::from_hex(0x7C5CFF)),
                        GradientStop::new(1.0, Color::from_hex(0x22D3EE)),
                    ],
                }),
                radius: BorderRadius::all(3.0),
                border: None,
                shadows: Vec::new(),
                backdrop: None,
            });
        }
        let mut knob = Color::from_hex(0xF2F4F8);
        knob.a = 1.0;
        list.push(DrawCommand::FillRect {
            rect: Rect::new(
                track.origin.x + track.size.width * progress - 6.0,
                track.origin.y - 3.0,
                12.0,
                12.0,
            ),
            brush: Brush::Solid(knob),
            radius: BorderRadius::all(6.0),
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
    }

    fn on_event(&mut self, event: &Event, bounds: Rect) -> bool {
        let Event::PointerDown(pointer) = event else {
            return false;
        };
        if pointer.button != Some(PointerButton::Primary) {
            return false;
        }
        let art_width = if self.model.borrow().artwork.is_some() {
            42.0
        } else {
            0.0
        };
        let track = Rect::new(
            bounds.origin.x + art_width,
            bounds.origin.y + 12.0,
            (bounds.size.width - art_width).max(0.0),
            6.0,
        );
        if track.size.width <= 0.0 || !track.contains(pointer.position) {
            return false;
        }
        let fraction = ((pointer.position.x - track.origin.x) / track.size.width).clamp(0.0, 1.0);
        let playback = self.model.borrow().playback.clone();
        if let Some(playback) = playback {
            playback.seek(fraction);
            true
        } else {
            false
        }
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        SemanticNode::new("player", SemanticRole::Container, bounds)
    }
}

fn play_file(path: PathBuf, playback: Arc<Playback>, wake: Option<WakeHandle>) {
    let (_stream, handle) = match rodio::OutputStream::try_default() {
        Ok(pair) => pair,
        Err(error) => {
            eprintln!("audio output unavailable: {error}");
            return;
        }
    };
    let sink = match rodio::Sink::try_new(&handle) {
        Ok(sink) => sink,
        Err(error) => {
            eprintln!("audio sink unavailable: {error}");
            return;
        }
    };
    let file = match std::fs::File::open(&path) {
        Ok(file) => file,
        Err(error) => {
            eprintln!("cannot open audio file: {error}");
            return;
        }
    };
    let source = match rodio::Decoder::new(BufReader::new(file)) {
        Ok(source) => source,
        Err(error) => {
            eprintln!("cannot decode audio: {error}");
            return;
        }
    };
    if let Some(total) = rodio::Source::total_duration(&source) {
        playback
            .duration_ms
            .store(total.as_millis() as u64, Ordering::Relaxed);
    }
    sink.append(source);
    loop {
        if playback.stop.load(Ordering::Relaxed) {
            sink.stop();
            break;
        }
        let seek_ms = playback.pending_seek_ms.swap(u64::MAX, Ordering::Relaxed);
        if seek_ms != u64::MAX {
            let _ = sink.try_seek(Duration::from_millis(seek_ms));
        }
        let paused = playback.paused.load(Ordering::Relaxed);
        if paused {
            sink.pause();
        } else {
            sink.play();
        }
        playback
            .position_ms
            .store(sink.get_pos().as_millis() as u64, Ordering::Relaxed);
        if sink.empty() && !paused {
            break;
        }
        thread::sleep(Duration::from_millis(100));
        if let Some(handle) = &wake {
            let _ = handle.wake();
        }
    }
}

fn download(row: &Row) -> Result<PathBuf, String> {
    download_url(&row.url)
}

fn download_url(url: &str) -> Result<PathBuf, String> {
    let id = url
        .rsplit("v=")
        .next()
        .unwrap_or_default()
        .split('&')
        .next()
        .unwrap_or_default();
    let cache = std::env::temp_dir().join("rih-music-cache");
    std::fs::create_dir_all(&cache).map_err(|error| format!("cache dir: {error}"))?;
    let cached_mp3 = cache.join(format!("{id}.mp3"));
    if std::fs::metadata(&cached_mp3)
        .map(|metadata| metadata.is_file() && metadata.len() > 0)
        .unwrap_or(false)
    {
        return Ok(cached_mp3);
    }
    let program = yt_dlp_path()?;
    let output = cache.join("%(id)s.%(ext)s");
    // A previous interrupted download leaves a partial file that makes the next
    // attempt fail with HTTP 416, so clear anything for this video first.
    if let Ok(entries) = std::fs::read_dir(&cache) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with(id) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    let status = std::process::Command::new(program)
        .arg("-f")
        .arg("bestaudio/best")
        .arg("-x")
        .arg("--audio-format")
        .arg("mp3")
        .arg("--audio-quality")
        .arg("5")
        .arg("--no-playlist")
        .arg("--no-part")
        .arg("--no-mtime")
        .arg("--match-filter")
        .arg("duration < 900 & !is_live")
        .arg("--max-filesize")
        .arg("60M")
        .args(ffmpeg_location())
        .arg("--no-warnings")
        .arg("-o")
        .arg(output)
        .arg(url)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| format!("cannot run yt-dlp: {error}"))?;
    if !status.status.success() {
        let text = String::from_utf8_lossy(&status.stderr);
        return Err(text.lines().last().unwrap_or("download failed").to_string());
    }
    let mut found: Option<(std::time::SystemTime, PathBuf)> = None;
    if let Ok(entries) = std::fs::read_dir(&cache) {
        for entry in entries.flatten() {
            let path = entry.path();
            if let Ok(metadata) = entry.metadata() {
                if let Ok(modified) = metadata.modified() {
                    if found.as_ref().map(|(t, _)| modified > *t).unwrap_or(true) {
                        found = Some((modified, path));
                    }
                }
            }
        }
    }
    found
        .map(|(_, path)| path)
        .ok_or_else(|| "no audio file produced".into())
}

fn search(query: &str) -> Result<Vec<Row>, String> {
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
        let Some(title) = field(line, "title") else {
            continue;
        };
        let Some(id) = field(line, "id") else {
            continue;
        };
        if line.contains("\"is_live\": true") {
            continue;
        }
        rows.push(Row {
            title,
            url: format!("https://www.youtube.com/watch?v={id}"),
            thumbnail_url: thumbnail_url(line),
        });
    }
    Ok(rows)
}

/// yt-dlp needs ffmpeg on PATH to extract audio. Locate it and pass it explicitly,
/// so the app works even when the shell that started it has a stale PATH.
fn ffmpeg_location() -> Vec<String> {
    if std::process::Command::new("ffmpeg")
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok()
    {
        return Vec::new();
    }
    // WinGet installs ffmpeg into a versioned folder, so scan for it.
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let packages = std::path::PathBuf::from(local)
        .join("Microsoft")
        .join("WinGet")
        .join("Packages");
    let mut found: Option<std::path::PathBuf> = None;
    if let Ok(entries) = std::fs::read_dir(&packages) {
        for entry in entries.flatten() {
            if !entry
                .file_name()
                .to_string_lossy()
                .starts_with("Gyan.FFmpeg")
            {
                continue;
            }
            if let Ok(children) = std::fs::read_dir(entry.path()) {
                for child in children.flatten() {
                    let candidate = child.path().join("bin").join("ffmpeg.exe");
                    if candidate.is_file() {
                        found = Some(candidate);
                    }
                }
            }
        }
    }
    match found.and_then(|path| path.parent().map(|dir| dir.display().to_string())) {
        Some(dir) => vec!["--ffmpeg-location".to_string(), dir],
        None => Vec::new(),
    }
}
fn yt_dlp_path() -> Result<String, String> {
    let candidates = [
        "yt-dlp".to_string(),
        format!(
            concat!(
                "{}\\Microsoft\\WinGet\\Packages\\yt-dlp.yt-dlp_",
                "Microsoft.Winget.Source_8wekyb3d8bbwe\\yt-dlp.exe"
            ),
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

fn thumbnail_url(line: &str) -> Option<String> {
    if let Some(url) = field(line, "thumbnail").filter(|url| !url.is_empty()) {
        return Some(url);
    }
    let start = line.find("\"thumbnails\":")?;
    let thumbnails = &line[start..];
    let end = thumbnails.find(']')?;
    let mut remaining = &thumbnails[..end];
    let mut selected = None;
    while let Some(index) = remaining.find("\"url\":") {
        let candidate = &remaining[index..];
        selected = field(candidate, "url").or(selected);
        remaining = &remaining[index + 6..];
    }
    selected
}

fn fetch_thumbnail(url: &str) -> Option<rih::render::ImageRef> {
    let response = std::process::Command::new("curl")
        .args([
            "--location",
            "--fail",
            "--silent",
            "--show-error",
            "--max-time",
            "20",
            "--max-filesize",
            "12582912",
            url,
        ])
        .output()
        .ok()?;
    if !response.status.success() {
        return None;
    }
    let rgba = image::load_from_memory(&response.stdout).ok()?.to_rgba8();
    let (width, height) = rgba.dimensions();
    if width == 0 || height == 0 {
        return None;
    }
    Some(rih::render::ImageRef::new_rgba8(width, height, rgba.into_raw()))
}

/// yt-dlp prints `"title": "value"`, so the colon may be followed by spaces.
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
