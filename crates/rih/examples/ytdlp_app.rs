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
use std::process::{Child, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rih::prelude::*;
use rih_desktop::{run_with_wake, DesktopOptions, WakeHandle};

type Shared = Rc<RefCell<Model>>;

/// Messages from worker threads back to the UI thread, delivered through the wake handle.
enum Msg {
    Rows(Vec<Row>),
    Art(Arc<Image>),
    Started,
    Failed(String),
}

/// Cross-thread handle that can kill an in-flight `yt-dlp` process tree.
#[derive(Clone, Default)]
struct CancelToken {
    shared: Arc<CancelShared>,
}

#[derive(Default)]
struct CancelShared {
    pid: Mutex<Option<u32>>,
    canceled: AtomicBool,
}

impl CancelToken {
    /// Registers a running child; kills it immediately if cancel came first.
    fn attach(&self, pid: u32) {
        if let Ok(mut slot) = self.shared.pid.lock() {
            *slot = Some(pid);
        }
        if self.is_canceled() {
            kill_process_tree(pid);
        }
    }

    fn clear(&self) {
        if let Ok(mut slot) = self.shared.pid.lock() {
            *slot = None;
        }
    }

    /// Marks the token canceled and kills the attached process tree, if any.
    fn cancel(&self) {
        self.shared.canceled.store(true, Ordering::SeqCst);
        let pid = self.shared.pid.lock().ok().and_then(|slot| *slot);
        if let Some(pid) = pid {
            kill_process_tree(pid);
        }
    }

    fn is_canceled(&self) -> bool {
        self.shared.canceled.load(Ordering::SeqCst)
    }

    /// Rearms the token for the next download.
    fn reset(&self) {
        self.shared.canceled.store(false, Ordering::SeqCst);
    }
}

/// Kills `pid` and its descendants: `yt-dlp` spawns `ffmpeg`, and killing only the
/// parent would leave the child running.
fn kill_process_tree(pid: u32) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("kill")
            .args(["-9", &pid.to_string()])
            .status();
    }
}

#[derive(Clone)]
struct Row {
    title: String,
    url: String,
}

#[derive(Default)]
struct Model {
    query: String,
    status: String,
    rows: Vec<Row>,
    playback: Option<Arc<Playback>>,
    art: Option<Arc<Image>>,
    cancel: CancelToken,
    /// Cancels the in-flight next-track prefetch.
    prefetch: CancelToken,
}

struct Playback {
    title: String,
    position_ms: AtomicU64,
    duration_ms: AtomicU64,
    paused: AtomicBool,
    stop: AtomicBool,
    /// Pending seek target in milliseconds; `u64::MAX` means none.
    seek_request_ms: AtomicU64,
}

impl Playback {
    fn new(title: String) -> Arc<Self> {
        Arc::new(Self {
            title,
            position_ms: AtomicU64::new(0),
            duration_ms: AtomicU64::new(0),
            paused: AtomicBool::new(false),
            stop: AtomicBool::new(false),
            seek_request_ms: AtomicU64::new(u64::MAX),
        })
    }

    /// Queues a seek; the audio thread applies it on its next tick.
    fn request_seek(&self, position_ms: u64) {
        self.seek_request_ms.store(position_ms, Ordering::Relaxed);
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
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();

    if let Some(index) = args.iter().position(|arg| arg == "--search") {
        let query = args.get(index + 1).cloned().unwrap_or_default();
        match search(&query) {
            Ok(rows) => {
                println!("{} results for {query:?}", rows.len());
                for row in rows {
                    println!("  {}\n    {}", row.title, row.url);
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

    if args.iter().any(|arg| arg == "--cancel-test") {
        return cancel_test();
    }

    if args.iter().any(|arg| arg == "--cache-test") {
        return cache_test();
    }

    if args.iter().any(|arg| arg == "--seek-test") {
        return seek_test();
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
            let mut state = model.borrow_mut();
            state.playback = Some(playback);
            // `--art <video-url>` decodes a real thumbnail; otherwise preview a
            // synthetic cover, since a snapshot cannot fetch anything.
            let art = args
                .iter()
                .position(|arg| arg == "--art")
                .and_then(|i| args.get(i + 1))
                .and_then(|url| match thumbnail_image(url, 128) {
                    Ok(art) => Some(art),
                    Err(error) => {
                        eprintln!("art failed: {error}");
                        None
                    }
                });
            state.art = Some(art.unwrap_or_else(|| sample_art(128)));
        }
        let framebuffer = render_app(&model);
        let png = encode_png(framebuffer.width, framebuffer.height, &framebuffer.pixels);
        std::fs::write(&path, png)?;
        println!("wrote {path}");
        return Ok(());
    }

    run_window()
}

/// Fixed app state for offline snapshots and render tests: no network, no clock.
#[cfg(test)]
fn demo_model() -> Shared {
    let rows = [
        (
            "Midnight Drive",
            "https://www.youtube.com/watch?v=aaaaaaaaaaa",
        ),
        (
            "Paper Planes",
            "https://www.youtube.com/watch?v=bbbbbbbbbbb",
        ),
        ("Slow Motion", "https://www.youtube.com/watch?v=ccccccccccc"),
        ("Golden Hour", "https://www.youtube.com/watch?v=ddddddddddd"),
        (
            "Static Bloom",
            "https://www.youtube.com/watch?v=eeeeeeeeeee",
        ),
        (
            "Undercurrent",
            "https://www.youtube.com/watch?v=fffffffffff",
        ),
    ];
    let mut model = Model {
        status: format!("{} results for lofi hip hop", rows.len()),
        rows: rows
            .iter()
            .map(|(title, url)| Row {
                title: title.to_string(),
                url: url.to_string(),
            })
            .collect(),
        ..Model::default()
    };
    let playback = Playback::new("Midnight Drive - Neon Harbor".to_string());
    playback.duration_ms.store(221_000, Ordering::Relaxed);
    playback.position_ms.store(84_000, Ordering::Relaxed);
    model.playback = Some(playback);
    model.art = Some(sample_art(128));
    Rc::new(RefCell::new(model))
}

/// Renders the app UI into a framebuffer without a window.
fn render_app(model: &Shared) -> Framebuffer {
    let mut app = UiApp::new(build(Rc::clone(model), || {}, |_, _| {}));
    let size = Size::new(760.0, 580.0);
    let frame = app.render_frame(size);
    let mut framebuffer = Framebuffer::new(size.width as u32, size.height as u32);
    framebuffer.clear(Color::from_hex(0x0B0F19));
    Rasterizer::new().rasterize(&frame.display_list, &mut framebuffer);
    framebuffer
}

/// Starts a real download, cancels it, and checks that no media process survived.
///
///     cargo run -p rih --example ytdlp_app -- --cancel-test
fn cancel_test() -> Result<(), Box<dyn std::error::Error>> {
    let rows = search("nujabes")?;
    let first = rows.into_iter().next().ok_or("no results")?;
    println!("downloading: {}", first.title);

    // A cached file would make the download return instantly.
    let id = first.url.rsplit('=').next().unwrap_or_default().to_string();
    remove_cached(&audio_cache_dir(), &id);
    remove_cached(&audio_cache_dir().join("staging"), &id);

    let before = media_processes();
    let cancel = CancelToken::default();
    let worker = {
        let cancel = cancel.clone();
        let url = first.url.clone();
        thread::spawn(move || download_url(&url, &cancel))
    };
    thread::sleep(Duration::from_millis(900));
    println!("canceling ...");
    cancel.cancel();
    let result = worker.join().map_err(|_| "download thread panicked")?;
    println!("download result: {result:?}");

    // Give the OS a moment to reap the killed tree before asking.
    thread::sleep(Duration::from_millis(500));
    let after = media_processes();
    let leaked: Vec<&String> = after.iter().filter(|line| !before.contains(line)).collect();
    println!("leftover yt-dlp/ffmpeg processes: {}", leaked.len());
    for line in &leaked {
        println!("  {line}");
    }
    if !leaked.is_empty() {
        return Err("processes survived cancel".into());
    }
    if result.is_ok() {
        println!("note: the download finished before the cancel landed");
    }
    println!("cancel left no process behind");
    Ok(())
}

/// Downloads one track twice and checks the second call is served from the cache,
/// which is what makes prefetching the next track worthwhile.
///
///     cargo run -p rih --example ytdlp_app -- --cache-test
fn cache_test() -> Result<(), Box<dyn std::error::Error>> {
    let rows = search("nujabes")?;
    let first = rows.into_iter().next().ok_or("no results")?;
    let id = first.url.rsplit('=').next().unwrap_or_default().to_string();
    remove_cached(&audio_cache_dir(), &id);
    remove_cached(&audio_cache_dir().join("staging"), &id);

    let cancel = CancelToken::default();
    let started = Instant::now();
    let first_path = download_url(&first.url, &cancel)?;
    let downloaded = started.elapsed();
    let started = Instant::now();
    let second_path = download_url(&first.url, &cancel)?;
    let cached = started.elapsed();
    println!(
        "downloaded in {:.1}s, second call {:.1} ms",
        downloaded.as_secs_f32(),
        cached.as_secs_f32() * 1000.0
    );
    if first_path != second_path {
        return Err("cache returned a different file".into());
    }
    if cached > Duration::from_millis(100) {
        return Err(format!("second call took {cached:?}; prefetch would not help").into());
    }
    println!("cache hit is instant; prefetching the next track is useful");
    Ok(())
}

/// Lines describing running yt-dlp/ffmpeg processes (name and id where available).
fn media_processes() -> Vec<String> {
    #[cfg(windows)]
    {
        let output = std::process::Command::new("tasklist")
            .args(["/FO", "CSV", "/NH"])
            .output();
        match output {
            Ok(output) => String::from_utf8_lossy(&output.stdout)
                .lines()
                .filter(|line| line.contains("yt-dlp") || line.contains("ffmpeg"))
                .map(str::to_owned)
                .collect(),
            Err(_) => Vec::new(),
        }
    }
    #[cfg(not(windows))]
    {
        let output = std::process::Command::new("ps")
            .args(["-A", "-o", "pid=,comm="])
            .output();
        match output {
            Ok(output) => String::from_utf8_lossy(&output.stdout)
                .lines()
                .filter(|line| line.contains("yt-dlp") || line.contains("ffmpeg"))
                .map(str::to_owned)
                .collect(),
            Err(_) => Vec::new(),
        }
    }
}

/// Checks the seek mechanism without audio output: rodio 0.19 cannot seek the
/// symphonia decoder in place, so the app rebuilds the source and skips samples.
/// The remaining duration must drop by the requested amount.
///
///     cargo run -p rih --example ytdlp_app -- --seek-test
fn seek_test() -> Result<(), Box<dyn std::error::Error>> {
    let rows = search("nujabes")?;
    let first = rows.into_iter().next().ok_or("no results")?;
    let path = download_url(&first.url, &CancelToken::default())?;
    let open =
        || -> Result<rodio::Decoder<BufReader<std::fs::File>>, Box<dyn std::error::Error>> {
            Ok(rodio::Decoder::new(BufReader::new(std::fs::File::open(
                &path,
            )?))?)
        };

    let full = rodio::Source::total_duration(&open()?).ok_or("no duration reported")?;
    let target = Duration::from_secs(5);
    let remaining = rodio::Source::total_duration(&rodio::Source::skip_duration(open()?, target))
        .ok_or("no remaining duration reported")?;
    let moved = full.saturating_sub(remaining);
    println!(
        "duration {:.1}s, after skipping to 5 s: {:.1}s",
        full.as_secs_f32(),
        remaining.as_secs_f32()
    );
    if moved.abs_diff(target) > Duration::from_millis(250) {
        return Err(format!("skip moved {moved:?}, expected {target:?}").into());
    }
    println!("seek target honored within 250 ms");
    Ok(())
}

fn run_window() -> Result<(), Box<dyn std::error::Error>> {
    let model: Shared = Rc::new(RefCell::new(Model {
        status: "loading lofi hip hop ...".into(),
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

    let play_model = Rc::clone(&model);
    let play_wake = Arc::clone(&wake);
    let play_sender = sender.clone();
    let play_row = move |title: String, url: String| {
        play_model.borrow_mut().status = format!("downloading {title}");
        let playback = Playback::new(title);
        play_model.borrow_mut().playback = Some(Arc::clone(&playback));
        let cancel = play_model.borrow().cancel.clone();
        cancel.reset();

        // Prefetch the next result so playing it is instant; a new selection cancels it.
        let next = {
            let model = play_model.borrow();
            model
                .rows
                .iter()
                .position(|row| row.url == url)
                .and_then(|index| model.rows.get(index + 1))
                .cloned()
        };
        if let Some(next) = next {
            let prefetch = CancelToken::default();
            let previous =
                std::mem::replace(&mut play_model.borrow_mut().prefetch, prefetch.clone());
            previous.cancel();
            thread::spawn(move || {
                let _ = download_url(&next.url, &prefetch);
            });
        }

        let sender = play_sender.clone();
        let wake = Arc::clone(&play_wake);
        thread::spawn(move || {
            match download_url(&url, &cancel) {
                Ok(path) => {
                    // Album art is best-effort: a missing thumbnail must not stop playback.
                    if let Ok(art) = thumbnail_image(&url, 128) {
                        let _ = sender.send(Msg::Art(art));
                        if let Some(handle) = wake.lock().ok().and_then(|guard| guard.clone()) {
                            let _ = handle.wake();
                        }
                    }
                    let _ = sender.send(Msg::Started);
                    if let Some(handle) = wake.lock().ok().and_then(|guard| guard.clone()) {
                        let _ = handle.wake();
                        play_file(path, playback, Some(handle));
                    }
                }
                Err(error) => {
                    let message = if cancel.is_canceled() {
                        "canceled".to_string()
                    } else {
                        error
                    };
                    let _ = sender.send(Msg::Failed(message));
                    if let Some(handle) = wake.lock().ok().and_then(|guard| guard.clone()) {
                        let _ = handle.wake();
                    }
                }
            }
        });
    };

    let root = build(Rc::clone(&model), on_search, play_row);

    let wake_slot = Arc::clone(&wake);
    let wake_model = Rc::clone(&model);
    let boot_sender = sender.clone();
    let boot_wake = Arc::clone(&wake);
    let mut last_tick = Instant::now();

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
                match search("lofi hip hop") {
                    Ok(rows) => {
                        let _ = sender.send(Msg::Rows(rows));
                    }
                    Err(error) => {
                        let _ = sender.send(Msg::Failed(error));
                    }
                }
                if let Some(handle) = wake.lock().ok().and_then(|guard| guard.clone()) {
                    let _ = handle.wake();
                }
            });
        },
        move |app: &mut UiApp| {
            // Progress repaints arrive here; the audio thread wakes us every 100 ms.
            // Feeding the elapsed time in lets hover/press transitions animate too.
            let now = Instant::now();
            app.tick(now.saturating_duration_since(last_tick));
            last_tick = now;
            let mut model = wake_model.borrow_mut();
            while let Ok(message) = receiver.try_recv() {
                match message {
                    Msg::Rows(rows) => {
                        model.status = format!("{} results", rows.len());
                        model.rows = rows;
                    }
                    Msg::Art(art) => model.art = Some(art),
                    Msg::Started => {}
                    Msg::Failed(error) => model.status = format!("failed: {error}"),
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

fn spawn_search(query: String, sender: Sender<Msg>, wake: Arc<Mutex<Option<WakeHandle>>>) {
    thread::spawn(move || {
        let message = match search(&query) {
            Ok(rows) => Msg::Rows(rows),
            Err(error) => Msg::Failed(error),
        };
        let _ = sender.send(message);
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
    let cancel_model = Rc::clone(&model);
    Container::new("root")
        .with_background(Color::from_hex(0x0B0F19))
        .with_style(LayoutStyle {
            direction: FlexDirection::Column,
            align_items: AlignItems::Stretch,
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
        .with_child(
            Scrollable::new("results")
                .with_scrollbar_width(6.0)
                .with_radius(BorderRadius::all(8.0))
                .with_accessible_label("Search results")
                .with_child(Rows::new(model.clone(), on_play)),
        )
        .with_child(Player {
            model: Rc::clone(&model),
            focused: false,
            drag: None,
        })
        .with_child(Button::new("pause", "Play / Pause").on_click(move || {
            if let Some(playback) = pause_model.borrow().playback.clone() {
                let paused = playback.paused.load(Ordering::Relaxed);
                playback.paused.store(!paused, Ordering::Relaxed);
            }
        }))
        .with_child(Button::new("cancel", "Cancel").on_click(move || {
            let model = cancel_model.borrow();
            model.cancel.cancel();
            model.prefetch.cancel();
        }))
}

struct Rows {
    model: Shared,
    on_play: RefCell<Box<dyn FnMut(String, String)>>,
    shaper: RefCell<Option<CosmicTextShaper>>,
    cache: RefCell<HashMap<String, TextLayout>>,
    selected: usize,
    focused: bool,
}

impl Rows {
    fn new(model: Shared, on_play: impl FnMut(String, String) + 'static) -> Self {
        Self {
            model,
            on_play: RefCell::new(Box::new(on_play)),
            shaper: RefCell::new(Some(CosmicTextShaper::new())),
            cache: RefCell::new(HashMap::new()),
            selected: 0,
            focused: false,
        }
    }

    /// Row rectangle inside `bounds`, matching what [`Self::paint`] draws.
    fn row_rect(bounds: Rect, index: usize) -> Rect {
        Rect::new(
            bounds.origin.x,
            bounds.origin.y + 2.0 + index as f32 * 30.0,
            bounds.size.width,
            30.0,
        )
    }

    fn selected_index(&self) -> usize {
        let count = self.model.borrow().rows.len();
        if count == 0 {
            0
        } else {
            self.selected.min(count - 1)
        }
    }

    fn play(&mut self, index: usize) {
        let row = self.model.borrow().rows.get(index).cloned();
        if let Some(row) = row {
            (self.on_play.borrow_mut())(row.title, row.url);
        }
    }

    /// Moves the selection; returns false at the ends so the enclosing scrollable
    /// can take over the arrow key.
    fn move_selection(&mut self, delta: isize) -> bool {
        let count = self.model.borrow().rows.len();
        if count == 0 {
            return false;
        }
        let next = (self.selected as isize + delta).clamp(0, count as isize - 1) as usize;
        if next == self.selected {
            return false;
        }
        self.selected = next;
        true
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
        let rows = self.model.borrow().rows.len();
        LayoutStyle {
            height: Some(rows.max(1) as f32 * 30.0 + 12.0),
            ..LayoutStyle::default()
        }
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        let model = self.model.borrow();
        let selected = self.selected_index();
        let mut y = bounds.origin.y + 6.0;
        for (index, row) in model.rows.iter().enumerate() {
            let is_selected = index == selected;
            list.push(DrawCommand::FillRect {
                rect: Rect::new(bounds.origin.x, y - 4.0, bounds.size.width, 30.0),
                brush: Brush::Solid(Color::from_hex(if is_selected {
                    if self.focused {
                        0x2A3350
                    } else {
                        0x1F2440
                    }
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
            if is_selected {
                list.push(DrawCommand::FillRect {
                    rect: Rect::new(bounds.origin.x, y + 4.0, 3.0, 18.0),
                    brush: Brush::Solid(Color::from_hex(0x7C5CFF)),
                    radius: BorderRadius::all(2.0),
                    border: None,
                    shadows: Vec::new(),
                    backdrop: None,
                });
            }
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
        match event {
            Event::PointerDown(pointer)
                if pointer.button == Some(rih_core::PointerButton::Primary) =>
            {
                if let Some(index) = self.row_at(bounds, pointer.position) {
                    self.selected = index;
                    self.play(index);
                    return true;
                }
                false
            }
            Event::Key(key) if self.focused && key.pressed => match key.key.as_str() {
                "ArrowDown" => self.move_selection(1),
                "ArrowUp" => self.move_selection(-1),
                "Enter" | "Space" | " " => {
                    let selected = self.selected_index();
                    self.play(selected);
                    true
                }
                _ => false,
            },
            _ => false,
        }
    }

    fn is_focusable(&self) -> bool {
        true
    }

    fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
    }

    fn reveal_bounds(&self, bounds: Rect) -> Option<Rect> {
        if self.model.borrow().rows.is_empty() {
            return None;
        }
        Some(Self::row_rect(bounds, self.selected_index()))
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
    focused: bool,
    drag: Option<u64>,
}

fn progress_track(bounds: Rect) -> Rect {
    // Matches the geometry painted in `Player::paint`: right of the 76 px art.
    Rect::new(
        bounds.origin.x + 88.0,
        bounds.origin.y + 44.0,
        (bounds.size.width - 96.0).max(1.0),
        6.0,
    )
}

fn seek_by(playback: &Playback, seconds: f32) -> bool {
    let target = (playback.position() + seconds).clamp(0.0, playback.duration());
    playback.request_seek((target * 1000.0) as u64);
    true
}

impl Widget for Player {
    fn id(&self) -> &str {
        "player"
    }

    fn layout_style(&self) -> LayoutStyle {
        LayoutStyle {
            height: Some(86.0),
            width: Some(680.0),
            ..LayoutStyle::default()
        }
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        let model = self.model.borrow();
        let art = Rect::new(bounds.origin.x, bounds.origin.y + 4.0, 76.0, 76.0);
        match &model.art {
            Some(image) => list.push(DrawCommand::DrawImage {
                rect: art,
                image: Arc::clone(image),
                radius: BorderRadius::all(12.0),
                opacity: 1.0,
            }),
            None => list.push(DrawCommand::FillRect {
                rect: art,
                brush: Brush::LinearGradient(LinearGradient {
                    start: Point::new(0.0, 0.0),
                    end: Point::new(1.0, 1.0),
                    stops: vec![
                        GradientStop::new(0.0, Color::from_hex(0x2A3145)),
                        GradientStop::new(1.0, Color::from_hex(0x141A28)),
                    ],
                }),
                radius: BorderRadius::all(12.0),
                border: None,
                shadows: Vec::new(),
                backdrop: None,
            }),
        }

        let track = progress_track(bounds);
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
        list.push(DrawCommand::DrawText {
            origin: Point::new(art.max_x() + 12.0, bounds.origin.y + 16.0),
            text: playback.title.clone(),
            color: Color::from_hex(0xDCE3F0),
            font_size: 14.0,
        });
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
        let track = progress_track(bounds);
        let seek_to = |model: &Shared, x: f32| -> bool {
            let model = model.borrow();
            let Some(playback) = &model.playback else {
                return false;
            };
            let fraction = ((x - track.origin.x) / track.size.width).clamp(0.0, 1.0);
            playback.request_seek((fraction * playback.duration() * 1000.0) as u64);
            true
        };
        match event {
            Event::PointerDown(pointer)
                if pointer.button == Some(rih_core::PointerButton::Primary) =>
            {
                let hit = Rect::new(
                    track.origin.x,
                    track.origin.y - 10.0,
                    track.size.width,
                    track.size.height + 20.0,
                );
                if !hit.contains(pointer.position) {
                    return false;
                }
                self.drag = Some(pointer.id);
                seek_to(&self.model, pointer.position.x)
            }
            Event::PointerMove(pointer) if self.drag == Some(pointer.id) => {
                seek_to(&self.model, pointer.position.x)
            }
            Event::PointerUp(pointer) if self.drag == Some(pointer.id) => {
                self.drag = None;
                true
            }
            Event::PointerCancel(pointer) if self.drag == Some(pointer.id) => {
                self.drag = None;
                true
            }
            Event::Key(key) if self.focused && key.pressed => {
                let model = self.model.borrow();
                let Some(playback) = &model.playback else {
                    return false;
                };
                match key.key.as_str() {
                    "ArrowLeft" => seek_by(playback, -5.0),
                    "ArrowRight" => seek_by(playback, 5.0),
                    _ => false,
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
        let mut node = SemanticNode::new("player", SemanticRole::Container, bounds);
        node.label = Some("Now playing".to_string());
        node.focused = self.focused;
        node.actions.push(SemanticAction::Focus);
        node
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
    let open = |path: &PathBuf| -> Option<rodio::Decoder<BufReader<std::fs::File>>> {
        let file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(error) => {
                eprintln!("cannot open audio file: {error}");
                return None;
            }
        };
        match rodio::Decoder::new(BufReader::new(file)) {
            Ok(source) => Some(source),
            Err(error) => {
                eprintln!("cannot decode audio: {error}");
                None
            }
        }
    };
    let mut sink = match rodio::Sink::try_new(&handle) {
        Ok(sink) => sink,
        Err(error) => {
            eprintln!("audio sink unavailable: {error}");
            return;
        }
    };
    let Some(source) = open(&path) else {
        return;
    };
    if let Some(total) = rodio::Source::total_duration(&source) {
        playback
            .duration_ms
            .store(total.as_millis() as u64, Ordering::Relaxed);
    }
    sink.append(source);
    // rodio 0.19's symphonia decoder cannot seek in place, so a seek rebuilds the
    // source and skips decoded samples. `base` tracks everything already skipped.
    let mut base = Duration::ZERO;
    loop {
        if playback.stop.load(Ordering::Relaxed) {
            sink.stop();
            break;
        }
        let requested = playback.seek_request_ms.swap(u64::MAX, Ordering::Relaxed);
        if requested != u64::MAX {
            let target = Duration::from_millis(requested);
            if sink.try_seek(target).is_err() {
                sink.stop();
                let Some(source) = open(&path) else {
                    break;
                };
                sink = match rodio::Sink::try_new(&handle) {
                    Ok(sink) => sink,
                    Err(error) => {
                        eprintln!("audio sink unavailable: {error}");
                        break;
                    }
                };
                base = target;
                sink.append(rodio::Source::skip_duration(source, target));
            }
        }
        let paused = playback.paused.load(Ordering::Relaxed);
        if paused {
            sink.pause();
        } else {
            sink.play();
        }
        playback.position_ms.store(
            (base + sink.get_pos()).as_millis() as u64,
            Ordering::Relaxed,
        );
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
    download_url(&row.url, &CancelToken::default())
}

/// Directory holding only complete downloads; prefetched tracks live here too.
fn audio_cache_dir() -> PathBuf {
    std::env::temp_dir().join("rih-music-cache").join("v2")
}

/// Every file in `dir` named `{id}.<ext>`.
fn files_for(dir: &std::path::Path, id: &str) -> Vec<PathBuf> {
    let prefix = format!("{id}.");
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| {
                    path.file_name()
                        .is_some_and(|name| name.to_string_lossy().starts_with(&prefix))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn remove_cached(dir: &std::path::Path, id: &str) {
    for path in files_for(dir, id) {
        let _ = std::fs::remove_file(path);
    }
}

/// Plays from the cache when possible; otherwise downloads into a staging
/// directory and moves the finished file into the cache, so the cache only
/// ever holds complete audio a prefetch can safely hand to playback.
fn download_url(url: &str, cancel: &CancelToken) -> Result<PathBuf, String> {
    let cache = audio_cache_dir();
    let staging = cache.join("staging");
    std::fs::create_dir_all(&staging).map_err(|error| format!("cache dir: {error}"))?;
    let id = url.rsplit('=').next().unwrap_or_default().to_string();
    if let Some(path) = files_for(&cache, &id).into_iter().next() {
        return Ok(path);
    }
    // A killed download leaves a partial file that makes the next attempt fail
    // with HTTP 416, so clear leftovers before starting.
    remove_cached(&staging, &id);

    let program = yt_dlp_path()?;
    let child: Child = std::process::Command::new(program)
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
        .arg("duration < 3600 & !is_live")
        .arg("--max-filesize")
        .arg("100M")
        .args(ffmpeg_location())
        .arg("--no-warnings")
        .arg("-o")
        .arg(staging.join("%(id)s.%(ext)s"))
        .arg(url)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot run yt-dlp: {error}"))?;
    cancel.attach(child.id());
    let status = child
        .wait_with_output()
        .map_err(|error| format!("cannot wait for yt-dlp: {error}"))?;
    cancel.clear();
    if cancel.is_canceled() {
        remove_cached(&staging, &id);
        return Err("canceled".into());
    }
    if !status.status.success() {
        remove_cached(&staging, &id);
        let text = String::from_utf8_lossy(&status.stderr);
        return Err(text.lines().last().unwrap_or("download failed").to_string());
    }
    let produced = files_for(&staging, &id)
        .into_iter()
        .max_by_key(|path| {
            std::fs::metadata(path)
                .and_then(|metadata| metadata.modified())
                .ok()
        })
        .ok_or_else(|| "skipped: the video is live or longer than an hour".to_string())?;
    let name = produced
        .file_name()
        .ok_or_else(|| "downloaded file has no name".to_string())?
        .to_owned();
    let final_path = cache.join(name);
    match std::fs::rename(&produced, &final_path) {
        Ok(()) => Ok(final_path),
        // A concurrent download of the same track may have won the race.
        Err(_) => files_for(&cache, &id)
            .into_iter()
            .next()
            .ok_or_else(|| "could not move downloaded audio into the cache".to_string()),
    }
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
        });
    }
    Ok(rows)
}

/// yt-dlp needs ffmpeg on PATH to extract audio. Locate it and pass it explicitly,
/// so the app works even when the shell that started it has a stale PATH.
fn ffmpeg_location() -> Vec<String> {
    match ffmpeg_program().as_deref().and_then(|path| path.parent()) {
        Some(dir) if !dir.as_os_str().is_empty() => {
            vec!["--ffmpeg-location".to_string(), dir.display().to_string()]
        }
        _ => Vec::new(),
    }
}

/// Finds an ffmpeg executable: PATH first, then a WinGet install (versioned folder).
fn ffmpeg_program() -> Option<PathBuf> {
    if std::process::Command::new("ffmpeg")
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok()
    {
        return Some(PathBuf::from("ffmpeg"));
    }
    let local = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let packages = PathBuf::from(local)
        .join("Microsoft")
        .join("WinGet")
        .join("Packages");
    let mut found: Option<PathBuf> = None;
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
    found
}

/// Downloads the thumbnail for `url` and converts it to a square RGBA image with ffmpeg.
fn thumbnail_image(url: &str, size: u32) -> Result<Arc<Image>, String> {
    let program = yt_dlp_path()?;
    let cache = std::env::temp_dir().join("rih-music-cache");
    std::fs::create_dir_all(&cache).map_err(|error| format!("cache dir: {error}"))?;
    let id = url.rsplit('=').next().unwrap_or_default().to_string();
    let is_thumb = |name: &str| {
        name.starts_with(&format!("{id}.")) && !name.ends_with(".mp3") && !name.ends_with(".part")
    };

    let cached = std::fs::read_dir(&cache).ok().and_then(|entries| {
        entries.flatten().map(|entry| entry.path()).find(|path| {
            path.file_name()
                .is_some_and(|name| is_thumb(&name.to_string_lossy()))
        })
    });
    let thumb = match cached {
        Some(path) => path,
        None => {
            let status = std::process::Command::new(program)
                .arg("--skip-download")
                .arg("--write-thumbnail")
                .arg("--no-playlist")
                .args(ffmpeg_location())
                .arg("-o")
                .arg(cache.join("%(id)s.%(ext)s"))
                .arg(url)
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .output()
                .map_err(|error| format!("cannot run yt-dlp: {error}"))?;
            if !status.status.success() {
                let text = String::from_utf8_lossy(&status.stderr);
                return Err(text
                    .lines()
                    .last()
                    .unwrap_or("thumbnail download failed")
                    .to_string());
            }
            std::fs::read_dir(&cache)
                .map_err(|error| format!("cache dir: {error}"))?
                .flatten()
                .map(|entry| entry.path())
                .find(|path| {
                    path.file_name()
                        .is_some_and(|name| is_thumb(&name.to_string_lossy()))
                })
                .ok_or_else(|| "yt-dlp wrote no thumbnail".to_string())?
        }
    };

    let ffmpeg =
        ffmpeg_program().ok_or("ffmpeg not found; install it with: winget install Gyan.FFmpeg")?;
    let filter =
        format!("scale={size}:{size}:force_original_aspect_ratio=increase,crop={size}:{size}");
    let output = std::process::Command::new(ffmpeg)
        .args(["-v", "error", "-y", "-i"])
        .arg(&thumb)
        .args([
            "-vf",
            &filter,
            "-frames:v",
            "1",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "pipe:1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| format!("cannot run ffmpeg: {error}"))?;
    if !output.status.success() {
        let text = String::from_utf8_lossy(&output.stderr);
        return Err(text.lines().last().unwrap_or("ffmpeg failed").to_string());
    }
    Image::from_rgba(size, size, output.stdout)
        .map(Arc::new)
        .ok_or_else(|| "thumbnail decode produced unexpected bytes".to_string())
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

/// Synthetic album cover for headless previews, which cannot fetch a thumbnail.
fn sample_art(size: u32) -> Arc<Image> {
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    let last = (size - 1).max(1) as f32;
    for y in 0..size {
        for x in 0..size {
            let fx = x as f32 / last;
            let fy = y as f32 / last;
            let dx = fx - 0.5;
            let dy = fy - 0.5;
            let distance = (dx * dx + dy * dy).sqrt();
            let ring = ((distance * 14.0).sin() * 0.5 + 0.5) * (1.0 - distance * 1.6).max(0.0);
            let red = 0.22 + ring * 0.62 + fy * 0.12;
            let green = 0.12 + fx * 0.32 + ring * 0.24;
            let blue = 0.55 - fy * 0.22 + ring * 0.4;
            pixels.extend_from_slice(&[
                (red.clamp(0.0, 1.0) * 255.0) as u8,
                (green.clamp(0.0, 1.0) * 255.0) as u8,
                (blue.clamp(0.0, 1.0) * 255.0) as u8,
                255,
            ]);
        }
    }
    Arc::new(Image::from_rgba(size, size, pixels).expect("sample art is well formed"))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(framebuffer: &Framebuffer, x: u32, y: u32) -> [u8; 4] {
        framebuffer.pixel(x, y)
    }

    #[test]
    fn demo_snapshot_paints_every_region() {
        let framebuffer = render_app(&demo_model());
        let background = Color::from_hex(0x0B0F19).to_rgba8();

        // Search field and Search button.
        assert_ne!(pixel(&framebuffer, 30, 60), background, "search field");
        assert_ne!(pixel(&framebuffer, 30, 110), background, "search button");
        // First results row inside the scrollable viewport.
        assert_ne!(pixel(&framebuffer, 200, 190), background, "results row");
        // Album art sits left of the player text.
        assert_ne!(pixel(&framebuffer, 50, 420), background, "album art");
        // The progress fill differs from the empty track to its right.
        let fill = pixel(&framebuffer, 150, 422);
        let track = pixel(&framebuffer, 650, 422);
        assert_ne!(fill, track, "progress fill");
        assert_ne!(track, background, "progress track");
    }
}
