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
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use rih::prelude::*;
use rih_desktop::{run_with_wake_gpu, DesktopOptions, WakeHandle};

type Shared = Rc<RefCell<Model>>;

/// Messages from worker threads back to the UI thread, delivered through the wake handle.
enum Msg {
    Rows(Vec<Row>),
    Art(Arc<Image>),
    /// Decoded row artwork for one track URL (`None` when decoding failed).
    Thumb(String, Option<Arc<Image>>),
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

#[derive(Clone, Debug, PartialEq, Eq, Default)]
struct Row {
    title: String,
    url: String,
    /// Uploader/channel name when yt-dlp reports one.
    artist: String,
    /// Formatted track length, when known.
    duration: String,
    /// Album name from metadata, when yt-dlp reports one.
    album: String,
}

/// A named collection of tracks, persisted with the app.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
struct Playlist {
    name: String,
    rows: Vec<Row>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Screen {
    #[default]
    Home,
    Search,
    Library,
    Artists,
    Queue,
    /// Full-screen player, opened from the album art.
    NowPlaying,
}

impl Screen {
    const ALL: [Screen; 5] = [
        Screen::Home,
        Screen::Search,
        Screen::Library,
        Screen::Artists,
        Screen::Queue,
    ];

    fn label(self) -> &'static str {
        match self {
            Screen::Home => "Home",
            Screen::Search => "Search",
            Screen::Library => "Library",
            Screen::Artists => "Artists",
            Screen::Queue => "Queue",
            Screen::NowPlaying => "Now",
        }
    }

    fn from_name(name: &str) -> Screen {
        match name {
            "home" => Screen::Home,
            "library" => Screen::Library,
            "artists" => Screen::Artists,
            "queue" => Screen::Queue,
            "now" | "now-playing" => Screen::NowPlaying,
            _ => Screen::Search,
        }
    }
}

struct Model {
    screen: Screen,
    query: String,
    /// Text of the new-playlist field.
    playlist_draft: String,
    status: String,
    rows: Vec<Row>,
    queue: Vec<Row>,
    playlists: Vec<Playlist>,
    /// Whether search results are grouped by artist.
    group_results: bool,
    /// Whether search results are limited to tracks of ten minutes or less.
    filter_short: bool,
    /// Ordering applied to results before grouping.
    sort_mode: SortMode,
    /// Recent search queries, newest first.
    recent_queries: Vec<String>,
    /// Playlist that "+" on a search row adds to.
    save_target: Option<usize>,
    /// Favorited tracks, persisted next to the library.
    likes: Vec<Row>,
    /// Playlist whose tracks are shown for editing.
    open_playlist: Option<usize>,
    /// Artist whose tracks are shown on the Artists screen.
    open_artist: Option<String>,
    current: Option<usize>,
    playback: Option<Arc<Playback>>,
    art: Option<Arc<Image>>,
    volume: f32,
    shuffle: bool,
    repeat: bool,
    /// Bumped whenever a screen's content changes structurally.
    revision: u64,
    /// Bumped per keystroke, so stale debounced searches can detect they lost.
    /// Shared with the debounce thread, which cannot hold the model itself.
    search_generation: Arc<std::sync::atomic::AtomicU64>,
    /// Decoded row artwork by track URL.
    art_by_id: HashMap<String, Arc<Image>>,
    /// Thumbnails being decoded right now.
    pending_art: std::collections::HashSet<String>,
    cancel: CancelToken,
    /// Cancels the in-flight next-track prefetch.
    prefetch: CancelToken,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            screen: Screen::default(),
            query: String::new(),
            playlist_draft: String::new(),
            status: String::new(),
            rows: Vec::new(),
            queue: Vec::new(),
            playlists: Vec::new(),
            group_results: false,
            filter_short: false,
            sort_mode: SortMode::default(),
            recent_queries: Vec::new(),
            save_target: None,
            likes: Vec::new(),
            open_playlist: None,
            open_artist: None,
            current: None,
            playback: None,
            art: None,
            volume: 0.8,
            shuffle: false,
            repeat: false,
            revision: 0,
            search_generation: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            art_by_id: HashMap::new(),
            pending_art: std::collections::HashSet::new(),
            cancel: CancelToken::default(),
            prefetch: CancelToken::default(),
        }
    }
}

impl Model {
    /// Rows as the search list shows them: filtered, optionally grouped by artist.
    fn display_rows(&self) -> Vec<Row> {
        let rows: Vec<Row> = self
            .rows
            .iter()
            .filter(|row| {
                !self.filter_short
                    || duration_seconds(&row.duration).is_none_or(|seconds| seconds <= 600)
            })
            .cloned()
            .collect();
        let rows = sorted_rows(&rows, self.sort_mode);
        if self.group_results {
            grouped_rows(&rows)
        } else {
            rows
        }
    }
}

struct Playback {
    title: String,
    position_ms: AtomicU64,
    duration_ms: AtomicU64,
    paused: AtomicBool,
    stop: AtomicBool,
    /// Pending seek target in milliseconds; `u64::MAX` means none.
    seek_request_ms: AtomicU64,
    /// Output volume as `f32` bits, in `[0, 1]`.
    volume: std::sync::atomic::AtomicU32,
    /// Set by the audio thread when the track played to its end.
    finished: AtomicBool,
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
            volume: std::sync::atomic::AtomicU32::new(1.0_f32.to_bits()),
            finished: AtomicBool::new(false),
        })
    }

    fn set_volume(&self, value: f32) {
        if value.is_finite() {
            self.volume
                .store(value.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
        }
    }

    fn volume(&self) -> f32 {
        f32::from_bits(self.volume.load(Ordering::Relaxed))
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
        let model: Shared = if args.iter().any(|arg| arg == "--demo") {
            // Offline, deterministic content for every screen.
            demo_model()
        } else {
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
            drop(state);
            model
        };
        if let Some(name) = args
            .iter()
            .position(|arg| arg == "--screen")
            .and_then(|index| args.get(index + 1))
        {
            model.borrow_mut().screen = Screen::from_name(name);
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
                artist: "Demo artist".to_string(),
                duration: "3:30".to_string(),
                album: String::new(),
            })
            .collect(),
        ..Model::default()
    };
    let playback = Playback::new("Midnight Drive - Neon Harbor".to_string());
    playback.duration_ms.store(221_000, Ordering::Relaxed);
    playback.position_ms.store(84_000, Ordering::Relaxed);
    model.playback = Some(playback);
    model.art = Some(sample_art(128));
    model.queue = model.rows.clone();
    for (index, row) in model.queue.iter_mut().enumerate() {
        row.artist = ["Neon Harbor", "Aria Vale", "Sunfield"][index % 3].to_string();
        row.album = match index % 3 {
            0 => "Afterglow EP".to_string(),
            1 => String::new(),
            _ => "Field Notes".to_string(),
        };
    }
    model.current = Some(0);
    model.playlists = vec![Playlist {
        name: "Chill mix".to_string(),
        rows: model.rows.iter().take(2).cloned().collect(),
    }];
    model.open_playlist = Some(0);
    model.likes = model.rows.iter().take(2).cloned().collect();
    model.open_artist = Some("Neon Harbor".to_string());
    model.recent_queries = vec!["lofi hip hop".to_string(), "nujabes".to_string()];
    Rc::new(RefCell::new(model))
}

/// Renders the app UI into a framebuffer without a window.
fn render_app(model: &Shared) -> Framebuffer {
    render_with_semantics(model).0
}

/// Renders and also returns the semantic tree, for tests that probe by widget ID.
fn render_with_semantics(model: &Shared) -> (Framebuffer, SemanticNode) {
    let mut app = UiApp::new(build(Rc::clone(model), None));
    let size = Size::new(960.0, 640.0);
    let frame = app.render_frame(size);
    let mut framebuffer = Framebuffer::new(size.width as u32, size.height as u32);
    framebuffer.clear(Color::from_hex(0x0B0F19));
    Rasterizer::new().rasterize(&frame.display_list, &mut framebuffer);
    (framebuffer, frame.semantic_root)
}

/// Picks the first search result the downloader will accept: `download_url`
/// skips videos over an hour, and search already drops live streams.
fn first_playable(rows: Vec<Row>) -> Result<Row, Box<dyn std::error::Error>> {
    rows.into_iter()
        .find(|row| duration_seconds(&row.duration).is_none_or(|seconds| seconds < 3600))
        .ok_or_else(|| "no result under an hour".into())
}

/// Starts a real download, cancels it, and checks that no media process survived.
///
///     cargo run -p rih --example ytdlp_app -- --cancel-test
fn cancel_test() -> Result<(), Box<dyn std::error::Error>> {
    let rows = search("nujabes")?;
    let first = first_playable(rows)?;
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
    let first = first_playable(rows)?;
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
    let first = first_playable(rows)?;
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
        queue: load_library(),
        playlists: load_playlists(),
        likes: load_likes(),
        recent_queries: load_recent(),
        ..Model::default()
    }));
    {
        // Restore the last session's volume and track.
        let state = load_state();
        let mut model = model.borrow_mut();
        model.volume = state.volume;
        model.current = state.current.filter(|current| *current < model.queue.len());
    }
    let (sender, receiver) = mpsc::channel();
    let wake: Arc<Mutex<Option<WakeHandle>>> = Arc::new(Mutex::new(None));
    let runtime = Runtime {
        sender: sender.clone(),
        wake: Arc::clone(&wake),
    };

    let root = build(Rc::clone(&model), Some(runtime.clone()));
    let advance_runtime = Some(runtime);

    let wake_slot = Arc::clone(&wake);
    let wake_model = Rc::clone(&model);
    let boot_sender = sender.clone();
    let boot_wake = Arc::clone(&wake);
    let mut last_tick = Instant::now();
    let art_sender = sender.clone();
    let art_wake = Arc::clone(&wake);

    run_with_wake_gpu(
        UiApp::new(root),
        DesktopOptions {
            title: "RIH Music".to_string(),
            width: 960,
            height: 640,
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
            let (advance, art_requests) = {
                let mut model = wake_model.borrow_mut();
                while let Ok(message) = receiver.try_recv() {
                    match message {
                        Msg::Rows(rows) => {
                            model.status = format!("{} results", rows.len());
                            model.rows = rows;
                            model.revision += 1;
                            let query = model.query.clone();
                            remember_query(&mut model, &query);
                        }
                        Msg::Art(art) => {
                            model.art = Some(art);
                            model.revision += 1;
                        }
                        Msg::Thumb(url, image) => {
                            model.pending_art.remove(&url);
                            if let Some(image) = image {
                                model.art_by_id.insert(url, image);
                            }
                        }
                        Msg::Started => {}
                        Msg::Failed(error) => {
                            model.status = format!("failed: {error}");
                            model.revision += 1;
                        }
                    }
                }
                let advance = next_after_finish(&model);
                if let Some(playback) = &model.playback {
                    let paused = playback.paused.load(Ordering::Relaxed);
                    model.status = format!(
                        "{:.0}s / {:.0}s  {}",
                        playback.position(),
                        playback.duration(),
                        if paused { "paused" } else { "playing" }
                    );
                }
                // Decode up to a few cached thumbnails off the UI thread.
                let candidates: Vec<String> = model
                    .rows
                    .iter()
                    .chain(model.queue.iter())
                    .map(|row| row.url.clone())
                    .collect();
                let mut requests = Vec::new();
                for url in candidates {
                    if requests.len() >= 8 {
                        break;
                    }
                    if model.art_by_id.contains_key(&url) || model.pending_art.contains(&url) {
                        continue;
                    }
                    if let Some(path) = cached_thumbnail_file(&url) {
                        model.pending_art.insert(url.clone());
                        requests.push((url, path));
                    }
                }
                (advance, requests)
            };
            for (url, path) in art_requests {
                let sender = art_sender.clone();
                let wake = Arc::clone(&art_wake);
                thread::spawn(move || {
                    let image = decode_thumbnail(&path, 48).ok();
                    let _ = sender.send(Msg::Thumb(url, image));
                    if let Some(handle) = wake.lock().ok().and_then(|guard| guard.clone()) {
                        let _ = handle.wake();
                    }
                });
            }
            if let Some(index) = advance {
                start_play(&wake_model, index, &advance_runtime);
            }
        },
    )?;
    Ok(())
}

/// Handles the UI thread can use to start background work and wake the loop.
#[derive(Clone)]
struct Runtime {
    sender: Sender<Msg>,
    wake: Arc<Mutex<Option<WakeHandle>>>,
}

/// Adds `row` to the queue (deduplicated by URL), persists the library and returns its index.
fn enqueue(model: &Shared, row: &Row) -> usize {
    let mut model = model.borrow_mut();
    if let Some(index) = model.queue.iter().position(|queued| queued.url == row.url) {
        return index;
    }
    model.queue.push(row.clone());
    let index = model.queue.len() - 1;
    save_library(&model.queue);
    index
}

/// Starts playback of the queue entry at `index`, downloading it in the background.
fn start_play(model: &Shared, index: usize, runtime: &Option<Runtime>) {
    let Some(runtime) = runtime else {
        return;
    };
    let (row, playback, cancel) = {
        let mut model = model.borrow_mut();
        let Some(row) = model.queue.get(index).cloned() else {
            return;
        };
        let playback = Playback::new(row.title.clone());
        playback.set_volume(model.volume);
        model.current = Some(index);
        save_session(&model);
        model.status = format!("loading {}", row.title);
        model.playback = Some(Arc::clone(&playback));
        model.revision += 1;
        let cancel = model.cancel.clone();
        cancel.reset();
        (row, playback, cancel)
    };

    // Prefetch the next queue entry so playing it is instant; a new selection cancels it.
    let next = model.borrow().queue.get(index + 1).cloned();
    if let Some(next) = next {
        let prefetch = CancelToken::default();
        let previous = std::mem::replace(&mut model.borrow_mut().prefetch, prefetch.clone());
        previous.cancel();
        thread::spawn(move || {
            let _ = download_url(&next.url, &prefetch);
        });
    }

    let sender = runtime.sender.clone();
    let wake = Arc::clone(&runtime.wake);
    let url = row.url;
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
}

/// Queues a result row and plays it.
fn play_now(model: &Shared, row: &Row, runtime: &Option<Runtime>) {
    let index = enqueue(model, row);
    start_play(model, index, runtime);
}

/// Picks the next queue index given the playback modes. Pure, so it is testable.
fn next_index(current: usize, len: usize, shuffle: bool, repeat: bool, seed: u64) -> Option<usize> {
    if len == 0 {
        return None;
    }
    if repeat {
        return Some(current);
    }
    if shuffle && len > 1 {
        let candidate = (seed % len as u64) as usize;
        return Some(if candidate == current {
            (current + 1) % len
        } else {
            candidate
        });
    }
    (current + 1 < len).then_some(current + 1)
}

/// Where an index points after an entry moves from `from` to `to`.
fn remap_index(index: usize, from: usize, to: usize) -> usize {
    if index == from {
        to
    } else if from < index && to >= index {
        index - 1
    } else if from > index && to <= index {
        index + 1
    } else {
        index
    }
}

/// Moves a queue entry to `to`, keeping `current` on the same track.
/// Returns whether anything moved.
fn move_in_queue(model: &mut Model, from: usize, to: usize) -> bool {
    let len = model.queue.len();
    if from >= len || to >= len || from == to {
        return false;
    }
    let row = model.queue.remove(from);
    model.queue.insert(to, row);
    if let Some(current) = model.current {
        model.current = Some(remap_index(current, from, to));
    }
    model.revision += 1;
    true
}

/// Removes a queue entry. If it was the playing track, playback stops; otherwise
/// `current` keeps pointing at the same song. Returns whether anything was removed.
fn remove_from_queue(model: &mut Model, index: usize) -> bool {
    if index >= model.queue.len() {
        return false;
    }
    model.queue.remove(index);
    if let Some(current) = model.current {
        if current == index {
            if let Some(playback) = &model.playback {
                playback.stop.store(true, Ordering::Relaxed);
            }
            model.playback = None;
            model.current = (!model.queue.is_empty()).then(|| index.min(model.queue.len() - 1));
        } else if current > index {
            model.current = Some(current - 1);
        }
    }
    model.revision += 1;
    true
}

/// Moves a playlist to a new position, keeping the open playlist and save target
/// pointing at the same entries. Returns whether anything moved.
fn move_playlist(model: &mut Model, from: usize, to: usize) -> bool {
    let len = model.playlists.len();
    if from >= len || to >= len || from == to {
        return false;
    }
    let playlist = model.playlists.remove(from);
    model.playlists.insert(to, playlist);
    model.open_playlist = model
        .open_playlist
        .map(|index| remap_index(index, from, to));
    model.save_target = model.save_target.map(|index| remap_index(index, from, to));
    model.revision += 1;
    true
}

/// Returns the next queue index when the current track finished on its own.
fn next_after_finish(model: &Model) -> Option<usize> {
    let playback = model.playback.as_ref()?;
    if !playback.finished.swap(false, Ordering::Relaxed) {
        return None;
    }
    let current = model.current?;
    next_index(
        current,
        model.queue.len(),
        model.shuffle,
        model.repeat,
        model.revision,
    )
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

fn build(model: Shared, runtime: Option<Runtime>) -> Container {
    let tokens = Tokens::dark();

    // The screen shell rebuilds when the selected screen changes; each screen's
    // lists rebuild separately on their own revision, so the search field keeps
    // its text while results arrive.
    let screen_model = Rc::clone(&model);
    let screen_runtime = runtime.clone();
    let content = Dynamic::new("screen", move || {
        let screen = screen_model.borrow().screen;
        (
            screen as u64,
            screen_widget(Rc::clone(&screen_model), screen, screen_runtime.clone()),
        )
    })
    .with_style(LayoutStyle {
        direction: FlexDirection::Column,
        align_items: AlignItems::Stretch,
        height_percent: Some(1.0),
        ..LayoutStyle::default()
    });

    let body = Container::new("body")
        .with_style(LayoutStyle {
            direction: FlexDirection::Row,
            align_items: AlignItems::Stretch,
            gap: tokens.space_m,
            flex_grow: 1.0,
            ..LayoutStyle::default()
        })
        .with_child(Sidebar {
            model: Rc::clone(&model),
        })
        .with_child(
            Container::new("content")
                .with_style(LayoutStyle {
                    direction: FlexDirection::Column,
                    align_items: AlignItems::Stretch,
                    flex_grow: 1.0,
                    ..LayoutStyle::default()
                })
                .with_child(content),
        );

    Container::new("root")
        .with_background(tokens.background)
        .with_style(LayoutStyle {
            direction: FlexDirection::Column,
            align_items: AlignItems::Stretch,
            padding: Edges::all(tokens.space_m),
            gap: tokens.space_s,
            ..LayoutStyle::default()
        })
        .with_child(Hotkeys {
            model: Rc::clone(&model),
        })
        .with_child(
            Container::new("header")
                .with_style(LayoutStyle {
                    direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    gap: tokens.space_m,
                    auto_size: true,
                    ..LayoutStyle::default()
                })
                .with_child(
                    Text::new("title", "RIH Music")
                        .with_size(tokens.text_title)
                        .with_tokens(tokens),
                )
                .with_child(LiveText::new(
                    "status",
                    Rc::clone(&model),
                    |model| model.status.clone(),
                    tokens.text_caption,
                    tokens.text_muted,
                )),
        )
        .with_child(body)
        .with_child(player_bar(model, runtime, tokens))
}

/// The album to group by: real metadata, else a trailing "(Album)" in the title.
fn album_of(row: &Row) -> Option<String> {
    if !row.album.trim().is_empty() {
        return Some(row.album.trim().to_string());
    }
    let title = row.title.trim();
    let open = title.rfind('(')?;
    if !title.ends_with(')') || open == 0 {
        return None;
    }
    let inner = title[open + 1..title.len() - 1].trim();
    (!inner.is_empty()).then(|| inner.to_string())
}

/// Tracks related to the current one: same album when known, else same artist.
/// Returns (queue index, row) pairs, excluding the current track.
fn related_tracks(queue: &[Row], current: usize) -> Vec<(usize, Row)> {
    let Some(now) = queue.get(current) else {
        return Vec::new();
    };
    let album = album_of(now);
    queue
        .iter()
        .enumerate()
        .filter(|(index, row)| {
            *index != current
                && match &album {
                    Some(album) => album_of(row).as_ref() == Some(album),
                    None => !now.artist.is_empty() && row.artist == now.artist,
                }
        })
        .map(|(index, row)| (index, row.clone()))
        .collect()
}

/// Ordering applied to search results before grouping.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum SortMode {
    #[default]
    Relevance,
    Artist,
    Duration,
}

impl SortMode {
    fn next(self) -> Self {
        match self {
            Self::Relevance => Self::Artist,
            Self::Artist => Self::Duration,
            Self::Duration => Self::Relevance,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Relevance => "sort: relevance",
            Self::Artist => "sort: artist",
            Self::Duration => "sort: duration",
        }
    }
}

/// Stable-sorts rows for the chosen mode; unknown durations go last.
fn sorted_rows(rows: &[Row], mode: SortMode) -> Vec<Row> {
    let mut rows = rows.to_vec();
    match mode {
        SortMode::Relevance => {}
        SortMode::Artist => rows.sort_by(|left, right| {
            left.artist
                .to_lowercase()
                .cmp(&right.artist.to_lowercase())
                .then_with(|| left.title.cmp(&right.title))
        }),
        SortMode::Duration => {
            rows.sort_by_key(|row| duration_seconds(&row.duration).unwrap_or(u64::MAX))
        }
    }
    rows
}

fn clock(seconds: f32) -> String {
    let total = seconds.max(0.0) as u64;
    format!("{}:{:02}", total / 60, total % 60)
}

/// Parses `m:ss` or `h:mm:ss` back into seconds.
fn duration_seconds(text: &str) -> Option<u64> {
    let mut total = 0_u64;
    let mut parts = 0;
    for part in text.trim().split(':') {
        let value: u64 = part.parse().ok()?;
        total = total.checked_mul(60)?.checked_add(value)?;
        parts += 1;
    }
    (parts > 0 && parts <= 3).then_some(total)
}

/// Formats a track length as `m:ss` or `h:mm:ss`; invalid lengths become empty.
fn format_duration(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return String::new();
    }
    let total = seconds.round() as u64;
    let (hours, minutes, secs) = (total / 3600, (total % 3600) / 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{minutes}:{secs:02}")
    }
}

/// Sums known track durations and formats them; empty when none are known.
fn total_duration(rows: &[Row]) -> String {
    let total: u64 = rows
        .iter()
        .filter_map(|row| duration_seconds(&row.duration))
        .sum();
    if total == 0 {
        String::new()
    } else {
        format_duration(total as f64)
    }
}

/// Stable-groups rows by artist, sorted by artist with unknown artists last.
fn grouped_rows(rows: &[Row]) -> Vec<Row> {
    let mut groups: Vec<(String, Vec<Row>)> = Vec::new();
    for row in rows {
        let artist = if row.artist.trim().is_empty() {
            String::new()
        } else {
            row.artist.clone()
        };
        match groups.iter_mut().find(|(name, _)| *name == artist) {
            Some((_, tracks)) => tracks.push(row.clone()),
            None => groups.push((artist, vec![row.clone()])),
        }
    }
    groups.sort_by(
        |left, right| match (left.0.is_empty(), right.0.is_empty()) {
            (true, false) => std::cmp::Ordering::Greater,
            (false, true) => std::cmp::Ordering::Less,
            _ => left.0.cmp(&right.0),
        },
    );
    groups.into_iter().flat_map(|(_, tracks)| tracks).collect()
}

fn transport_button(id: &str, label: &str, tokens: Tokens) -> Button {
    let mut button = Button::new(id, label).with_tokens(tokens);
    button.style.width = Some(52.0);
    button.style.height = Some(32.0);
    button
}

fn player_bar(model: Shared, runtime: Option<Runtime>, tokens: Tokens) -> Container {
    let transport = transport_row("bar-", Rc::clone(&model), runtime, tokens);

    let volume_model = Rc::clone(&model);
    let mix_model = Rc::clone(&model);
    let mix = transport_button("mix", "Mix", tokens).on_click(move || {
        let mut model = mix_model.borrow_mut();
        model.shuffle = !model.shuffle;
        model.status = format!("shuffle {}", if model.shuffle { "on" } else { "off" });
    });
    let loop_model = Rc::clone(&model);
    let repeat = transport_button("repeat", "Loop", tokens).on_click(move || {
        let mut model = loop_model.borrow_mut();
        model.repeat = !model.repeat;
        model.status = format!("repeat {}", if model.repeat { "on" } else { "off" });
    });
    let volume_value = model.borrow().volume;
    let mut volume = Slider::new("volume", volume_value)
        .with_tokens(tokens)
        .on_change(move |value| {
            let mut model = volume_model.borrow_mut();
            model.volume = value.clamp(0.0, 1.0);
            save_session(&model);
            if let Some(playback) = &model.playback {
                playback.set_volume(value);
            }
        });
    volume.style.width = Some(110.0);

    let save_model = Rc::clone(&model);
    let save = transport_button("save-track", "Save", tokens).on_click(move || {
        let mut model = save_model.borrow_mut();
        if save_current_to_playlist(&mut model) {
            save_playlists(&model.playlists);
            model.status = "saved to playlist".to_string();
        } else {
            model.status = "nothing new to save".to_string();
        }
    });

    Container::new("player-bar")
        .with_background(tokens.surface)
        .with_style(LayoutStyle {
            direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            gap: tokens.space_s,
            height: Some(84.0),
            padding: Edges::symmetric(tokens.space_m, tokens.space_s),
            ..LayoutStyle::default()
        })
        .with_child(ArtView {
            id: "player-art".to_string(),
            model: Rc::clone(&model),
            size: 56.0,
        })
        .with_child(
            Container::new("track-meta")
                .with_style(LayoutStyle {
                    direction: FlexDirection::Column,
                    width: Some(260.0),
                    gap: 2.0,
                    ..LayoutStyle::default()
                })
                .with_child(LiveText::new(
                    "track-title",
                    Rc::clone(&model),
                    |model| {
                        model
                            .playback
                            .as_ref()
                            .map(|playback| playback.title.clone())
                            .unwrap_or_else(|| "Nothing playing".to_string())
                    },
                    tokens.text_body,
                    tokens.text,
                ))
                .with_child(LiveText::new(
                    "track-time",
                    Rc::clone(&model),
                    |model| {
                        let artist = model
                            .current
                            .and_then(|index| model.queue.get(index))
                            .map(|row| row.artist.clone())
                            .unwrap_or_default();
                        let time = model
                            .playback
                            .as_ref()
                            .map(|playback| {
                                format!(
                                    "{} / {}",
                                    clock(playback.position()),
                                    clock(playback.duration())
                                )
                            })
                            .unwrap_or_default();
                        if artist.is_empty() {
                            time
                        } else {
                            format!("{artist} ┬╖ {time}")
                        }
                    },
                    tokens.text_caption,
                    tokens.text_muted,
                )),
        )
        .with_child(SeekBar {
            id: "seek".to_string(),
            model: Rc::clone(&model),
            drag: None,
            focused: false,
        })
        .with_child(transport)
        .with_child(save)
        .with_child(mix)
        .with_child(repeat)
        .with_child(LikeButton {
            model: Rc::clone(&model),
        })
        .with_child(volume)
}

/// Previous / play-pause / next controls. `prefix` keeps the widget IDs unique
/// when two transport rows are on screen in different places.
fn transport_row(
    prefix: &str,
    model: Shared,
    runtime: Option<Runtime>,
    tokens: Tokens,
) -> Container {
    let toggle_model = Rc::clone(&model);
    let toggle =
        transport_button(&format!("{prefix}toggle"), "Pause", tokens).on_click(move || {
            if let Some(playback) = toggle_model.borrow().playback.clone() {
                let paused = playback.paused.load(Ordering::Relaxed);
                playback.paused.store(!paused, Ordering::Relaxed);
            }
        });

    let previous_model = Rc::clone(&model);
    let previous_runtime = runtime.clone();
    let previous =
        transport_button(&format!("{prefix}previous"), "<", tokens).on_click(move || {
            let target = {
                let model = previous_model.borrow();
                model.current.and_then(|current| current.checked_sub(1))
            };
            if let Some(target) = target {
                start_play(&previous_model, target, &previous_runtime);
            }
        });

    let next_model = Rc::clone(&model);
    let next_runtime = runtime;
    let next = transport_button(&format!("{prefix}next"), ">", tokens).on_click(move || {
        let target = {
            let model = next_model.borrow();
            model
                .current
                .map(|current| current + 1)
                .filter(|next| *next < model.queue.len())
        };
        if let Some(target) = target {
            start_play(&next_model, target, &next_runtime);
        }
    });

    let mut row = Container::new(format!("{prefix}transport")).with_style(LayoutStyle {
        direction: FlexDirection::Row,
        align_items: AlignItems::Center,
        gap: 4.0,
        auto_size: true,
        ..LayoutStyle::default()
    });
    row.children.push(Box::new(previous));
    row.children.push(Box::new(toggle));
    row.children.push(Box::new(next));
    row
}

fn screen_widget(model: Shared, screen: Screen, runtime: Option<Runtime>) -> Box<dyn Widget> {
    match screen {
        Screen::Home => Box::new(home_screen(model)),
        Screen::Search => Box::new(search_screen(model, runtime)),
        Screen::Library => Box::new(library_screen(model, runtime)),
        Screen::Artists => Box::new(artists_screen(model, runtime)),
        Screen::Queue => Box::new(queue_screen(model, runtime)),
        Screen::NowPlaying => Box::new(now_playing_screen(model, runtime)),
    }
}

/// Full-screen player: large art, title, seek and transport.
fn now_playing_screen(model: Shared, runtime: Option<Runtime>) -> Container {
    let tokens = Tokens::dark();
    let album_runtime = runtime.clone();
    let transport = transport_row("now-", Rc::clone(&model), runtime, tokens);
    let back_model = Rc::clone(&model);

    screen_column("now-screen")
        .with_child(
            Container::new("now-header")
                .with_style(LayoutStyle {
                    direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    gap: tokens.space_s,
                    auto_size: true,
                    ..LayoutStyle::default()
                })
                .with_child(
                    Button::new("now-back", "Back")
                        .with_tokens(tokens)
                        .on_click(move || back_model.borrow_mut().screen = Screen::Home),
                )
                .with_child(
                    Text::new("now-heading", "Now playing")
                        .with_size(tokens.text_title)
                        .with_tokens(tokens),
                ),
        )
        .with_child(
            Container::new("now-center")
                .with_style(LayoutStyle {
                    direction: FlexDirection::Column,
                    align_items: AlignItems::Center,
                    justify_content: JustifyContent::Center,
                    gap: tokens.space_m,
                    flex_grow: 1.0,
                    ..LayoutStyle::default()
                })
                .with_child(ArtView {
                    id: "now-art".to_string(),
                    model: Rc::clone(&model),
                    size: 200.0,
                })
                .with_child(LiveText::new(
                    "now-title",
                    Rc::clone(&model),
                    |model| {
                        model
                            .playback
                            .as_ref()
                            .map(|playback| playback.title.clone())
                            .unwrap_or_else(|| "Nothing playing".to_string())
                    },
                    tokens.text_display,
                    tokens.text,
                ))
                .with_child(LiveText::new(
                    "now-status",
                    Rc::clone(&model),
                    |model| model.status.clone(),
                    tokens.text_body,
                    tokens.text_muted,
                ))
                .with_child(
                    Container::new("now-seek-holder")
                        .with_style(LayoutStyle {
                            width: Some(420.0),
                            height: Some(28.0),
                            ..LayoutStyle::default()
                        })
                        .with_child(SeekBar {
                            id: "now-seek".to_string(),
                            model: Rc::clone(&model),
                            drag: None,
                            focused: false,
                        }),
                )
                .with_child(transport)
                .with_child(
                    Container::new("now-album")
                        .with_style(LayoutStyle {
                            direction: FlexDirection::Column,
                            align_items: AlignItems::Stretch,
                            gap: tokens.space_xs,
                            width: Some(420.0),
                            auto_size: true,
                            ..LayoutStyle::default()
                        })
                        .with_child(LiveText::new(
                            "now-album-title",
                            Rc::clone(&model),
                            |model| {
                                let Some(current) = model.current else {
                                    return String::new();
                                };
                                match model.queue.get(current) {
                                    Some(row) => match album_of(row) {
                                        Some(album) => format!("From the album {album}"),
                                        None => format!("More from {}", row.artist),
                                    },
                                    None => String::new(),
                                }
                            },
                            tokens.text_caption,
                            tokens.text_muted,
                        ))
                        .with_child({
                            let album_model = Rc::clone(&model);
                            let album_runtime = album_runtime.clone();
                            revision_list(Rc::clone(&model), "now-related", move |model_ref| {
                                let Some(current) = model_ref.current else {
                                    return Vec::new();
                                };
                                related_tracks(&model_ref.queue, current)
                                    .into_iter()
                                    .map(|(index, row)| {
                                        let click_model = Rc::clone(&album_model);
                                        let click_runtime = album_runtime.clone();
                                        Box::new(
                                            ListItem::new(
                                                format!("now-related-{index}"),
                                                row.title.clone(),
                                            )
                                            .with_subtitle(
                                                album_of(&row)
                                                    .unwrap_or_else(|| row.artist.clone()),
                                            )
                                            .with_tokens(Tokens::dark())
                                            .on_click(
                                                move || {
                                                    start_play(&click_model, index, &click_runtime)
                                                },
                                            ),
                                        ) as Box<dyn Widget>
                                    })
                                    .collect()
                            })
                        }),
                ),
        )
}

fn screen_column(id: &str) -> Container {
    let tokens = Tokens::dark();
    Container::new(id).with_style(LayoutStyle {
        direction: FlexDirection::Column,
        align_items: AlignItems::Stretch,
        gap: tokens.space_m,
        height_percent: Some(1.0),
        ..LayoutStyle::default()
    })
}

/// A `Dynamic` column rebuilt whenever the model revision changes.
fn revision_list(
    model: Shared,
    id: &'static str,
    build_items: impl Fn(&Model) -> Vec<Box<dyn Widget>> + 'static,
) -> Dynamic {
    let list_model = Rc::clone(&model);
    Dynamic::new(id, move || {
        let model = list_model.borrow();
        let revision = model.revision;
        let mut column = Container::new(format!("{id}-column")).with_style(LayoutStyle {
            direction: FlexDirection::Column,
            align_items: AlignItems::Stretch,
            gap: Tokens::dark().space_xs,
            auto_size: true,
            ..LayoutStyle::default()
        });
        column.children = build_items(&model);
        (revision, Box::new(column) as Box<dyn Widget>)
    })
    .with_style(LayoutStyle {
        direction: FlexDirection::Column,
        align_items: AlignItems::Stretch,
        auto_size: true,
        ..LayoutStyle::default()
    })
}

/// Chips selecting the playlist that "+" strips add tracks to. Empty without playlists.
fn playlist_target_row(model: Shared, id: &'static str) -> Dynamic {
    revision_row(Rc::clone(&model), id, move |model_ref| {
        if model_ref.playlists.is_empty() {
            return Vec::new();
        }
        let tokens = Tokens::dark();
        let mut items: Vec<Box<dyn Widget>> = vec![Box::new(
            Text::new("target-hint", "Add to:")
                .with_color(tokens.text_muted)
                .with_size(tokens.text_caption),
        )];
        items.extend(
            model_ref
                .playlists
                .iter()
                .enumerate()
                .map(|(index, playlist)| {
                    let click_model = Rc::clone(&model);
                    Box::new(
                        Chip::new(format!("save-target-{index}"), playlist.name.clone())
                            .with_tokens(Tokens::dark())
                            .selected(model_ref.save_target == Some(index))
                            .on_click(move |_selected| {
                                let mut model = click_model.borrow_mut();
                                model.save_target = Some(index);
                                model.revision += 1;
                            }),
                    ) as Box<dyn Widget>
                }),
        );
        items
    })
}

/// A `Dynamic` row rebuilt whenever the model revision changes.
fn revision_row(
    model: Shared,
    id: &'static str,
    build_items: impl Fn(&Model) -> Vec<Box<dyn Widget>> + 'static,
) -> Dynamic {
    let list_model = Rc::clone(&model);
    Dynamic::new(id, move || {
        let model = list_model.borrow();
        let revision = model.revision;
        let mut row = Container::new(format!("{id}-row")).with_style(LayoutStyle {
            direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            gap: Tokens::dark().space_xs,
            auto_size: true,
            ..LayoutStyle::default()
        });
        row.children = build_items(&model);
        (revision, Box::new(row) as Box<dyn Widget>)
    })
    .with_style(LayoutStyle {
        auto_size: true,
        ..LayoutStyle::default()
    })
}

fn home_screen(model: Shared) -> Container {
    let tokens = Tokens::dark();
    screen_column("home")
        .with_child(
            Text::new("home-title", "Good evening")
                .with_size(tokens.text_display)
                .with_tokens(tokens),
        )
        .with_child(
            Text::new(
                "home-hint",
                "Search for a song, add it to the queue, or open the library.",
            )
            .with_color(tokens.text_muted)
            .with_size(tokens.text_body),
        )
        .with_child(
            Card::new("now-playing")
                .with_tokens(tokens)
                .with_style(LayoutStyle {
                    direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    gap: tokens.space_m,
                    padding: Edges::all(tokens.space_l),
                    auto_size: true,
                    ..LayoutStyle::default()
                })
                .with_child(ArtView {
                    id: "home-art".to_string(),
                    model: Rc::clone(&model),
                    size: 96.0,
                })
                .with_child(
                    Container::new("now-meta")
                        .with_style(LayoutStyle {
                            direction: FlexDirection::Column,
                            gap: 4.0,
                            auto_size: true,
                            ..LayoutStyle::default()
                        })
                        .with_child(LiveText::new(
                            "now-title",
                            Rc::clone(&model),
                            |model| {
                                model
                                    .playback
                                    .as_ref()
                                    .map(|playback| playback.title.clone())
                                    .unwrap_or_else(|| "Nothing playing yet".to_string())
                            },
                            tokens.text_title,
                            tokens.text,
                        ))
                        .with_child(LiveText::new(
                            "now-sub",
                            Rc::clone(&model),
                            |model| model.status.clone(),
                            tokens.text_caption,
                            tokens.text_muted,
                        )),
                ),
        )
        .with_child(
            Text::new("up-next-title", "Up next")
                .with_tokens(tokens)
                .with_size(tokens.text_body),
        )
        .with_child({
            let item_model = Rc::clone(&model);
            revision_list(Rc::clone(&model), "home-list", move |model_ref| {
                model_ref
                    .queue
                    .iter()
                    .skip(model_ref.current.unwrap_or(0))
                    .take(4)
                    .enumerate()
                    .map(|(index, row)| {
                        let item = ListItem::new(format!("home-item-{index}"), row.title.clone())
                            .with_tokens(Tokens::dark());
                        let _ = &item_model;
                        Box::new(item) as Box<dyn Widget>
                    })
                    .collect()
            })
        })
}

fn search_screen(model: Shared, runtime: Option<Runtime>) -> Container {
    let tokens = Tokens::dark();
    let change_model = Rc::clone(&model);
    let change_runtime = runtime.clone();
    let query = model.borrow().query.clone();
    let field = TextField::new("query", query)
        .with_tokens(tokens)
        .with_shaper(CosmicTextShaper::new())
        .with_placeholder("search songs")
        .with_accessible_label("Search query")
        .on_change(move |value| {
            let generation = {
                let mut model = change_model.borrow_mut();
                model.query = value.to_string();
                model.search_generation.fetch_add(1, Ordering::Relaxed) + 1
            };
            let Some(runtime) = &change_runtime else {
                return;
            };
            let query = value.trim().to_string();
            if query.is_empty() {
                return;
            }
            // Debounce: a newer keystroke bumps the generation and wins.
            let counter = Arc::clone(&change_model.borrow().search_generation);
            let runtime = runtime.clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(350));
                if counter.load(Ordering::Relaxed) != generation {
                    return;
                }
                spawn_search(query, runtime.sender.clone(), Arc::clone(&runtime.wake));
            });
        });

    let search_model = Rc::clone(&model);
    let search_runtime = runtime.clone();
    let search = Button::new("search", "Search")
        .with_tokens(tokens)
        .on_click(move || {
            let Some(runtime) = &search_runtime else {
                return;
            };
            let query = search_model.borrow().query.trim().to_string();
            if query.is_empty() {
                search_model.borrow_mut().status = "type something first".into();
                return;
            }
            search_model.borrow_mut().status = format!("searching {query} ...");
            spawn_search(query, runtime.sender.clone(), Arc::clone(&runtime.wake));
        });

    let group_model = Rc::clone(&model);
    let group = Button::new("group", "Group")
        .with_tokens(tokens)
        .on_click(move || {
            let mut model = group_model.borrow_mut();
            model.group_results = !model.group_results;
        });

    let filter_model = Rc::clone(&model);
    let filter = Button::new("short-filter", "Short")
        .with_tokens(tokens)
        .on_click(move || {
            let mut model = filter_model.borrow_mut();
            model.filter_short = !model.filter_short;
        });

    let sort_model = Rc::clone(&model);
    let sort = Button::new("sort", "Sort")
        .with_tokens(tokens)
        .on_click(move || {
            let mut model = sort_model.borrow_mut();
            model.sort_mode = model.sort_mode.next();
            model.status = model.sort_mode.label().to_string();
        });

    let rows_model = Rc::clone(&model);
    let click_model = Rc::clone(&model);
    let rows_runtime = runtime.clone();
    let results = Scrollable::new("results")
        .with_scrollbar_width(6.0)
        .with_radius(BorderRadius::all(8.0))
        .with_accessible_label("Search results")
        .with_child(Rows::new(rows_model, move |title, url| {
            let row = Row {
                title,
                url,
                ..Row::default()
            };
            play_now(&click_model, &row, &rows_runtime);
        }));

    screen_column("search-screen")
        .with_child(
            Container::new("search-row")
                .with_style(LayoutStyle {
                    direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    gap: tokens.space_s,
                    auto_size: true,
                    ..LayoutStyle::default()
                })
                .with_child(field)
                .with_child(search)
                .with_child(group)
                .with_child(filter)
                .with_child(sort),
        )
        .with_child({
            let recent_model = Rc::clone(&model);
            let recent_runtime = runtime.clone();
            revision_row(Rc::clone(&model), "recent-searches", move |model_ref| {
                if model_ref.recent_queries.is_empty() {
                    return Vec::new();
                }
                let tokens = Tokens::dark();
                let mut items: Vec<Box<dyn Widget>> = vec![Box::new(
                    Text::new("recent-hint", "Recent:")
                        .with_color(tokens.text_muted)
                        .with_size(tokens.text_caption),
                )];
                items.extend(
                    model_ref
                        .recent_queries
                        .iter()
                        .enumerate()
                        .map(|(index, query)| {
                            let click_model = Rc::clone(&recent_model);
                            let click_runtime = recent_runtime.clone();
                            let click_query = query.clone();
                            Box::new(
                                Chip::new(format!("recent-{index}"), query.clone())
                                    .with_tokens(Tokens::dark())
                                    .on_click(move |_selected| {
                                        let Some(runtime) = &click_runtime else {
                                            return;
                                        };
                                        click_model.borrow_mut().status =
                                            format!("searching {click_query} ...");
                                        spawn_search(
                                            click_query.clone(),
                                            runtime.sender.clone(),
                                            Arc::clone(&runtime.wake),
                                        );
                                    }),
                            ) as Box<dyn Widget>
                        }),
                );
                items
            })
        })
        .with_child(
            Scrollable::new("search-targets-scroll")
                .with_scrollbar_width(4.0)
                .with_style(LayoutStyle {
                    direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    flex_grow: 0.0,
                    height: Some(34.0),
                    ..LayoutStyle::default()
                })
                .with_child(playlist_target_row(Rc::clone(&model), "search-targets")),
        )
        .with_child(results)
}

fn library_screen(model: Shared, runtime: Option<Runtime>) -> Container {
    let tokens = Tokens::dark();

    let draft_model = Rc::clone(&model);
    let name_field = TextField::new("playlist-name", "")
        .with_tokens(tokens)
        .with_placeholder("new playlist")
        .with_accessible_label("Playlist name")
        .on_change(move |value| draft_model.borrow_mut().playlist_draft = value.to_string());

    let create_model = Rc::clone(&model);
    let create = Button::new("create-playlist", "Create")
        .with_tokens(tokens)
        .on_click(move || {
            let mut model = create_model.borrow_mut();
            let draft = model.playlist_draft.trim().to_string();
            if create_playlist(&mut model, &draft).is_some() {
                save_playlists(&model.playlists);
                model.status = format!("created playlist {draft}");
            } else {
                model.status = "playlist needs a new, non-empty name".to_string();
            }
        });

    let playlist_model = Rc::clone(&model);
    let playlist_runtime = runtime.clone();
    let playlists = revision_list(Rc::clone(&model), "playlist-list", move |model_ref| {
        model_ref
            .playlists
            .iter()
            .enumerate()
            .map(|(index, playlist)| {
                let click_model = Rc::clone(&playlist_model);
                let click_runtime = playlist_runtime.clone();
                let mut item = ListItem::new(format!("playlist-{index}"), playlist.name.clone())
                    .with_subtitle({
                        let total = total_duration(&playlist.rows);
                        if total.is_empty() {
                            format!("{} tracks", playlist.rows.len())
                        } else {
                            format!("{} tracks · {total}", playlist.rows.len())
                        }
                    })
                    .with_trailing(format!("{}", index + 1))
                    .with_tokens(Tokens::dark())
                    .on_click(move || {
                        let mut model = click_model.borrow_mut();
                        model.open_playlist = Some(index);
                        model.revision += 1;
                    });
                item.style.flex_grow = 1.0;
                let _ = &click_runtime;

                let play_model = Rc::clone(&playlist_model);
                let play_runtime = playlist_runtime.clone();
                let play = label_button(
                    format!("playlist-play-{index}"),
                    "Play",
                    44.0,
                    Tokens::dark(),
                )
                .on_click(move || {
                    let Some(rows) = play_model
                        .borrow()
                        .playlists
                        .get(index)
                        .map(|playlist| playlist.rows.clone())
                    else {
                        return;
                    };
                    let mut first = None;
                    for row in rows {
                        let position = enqueue(&play_model, &row);
                        first.get_or_insert(position);
                    }
                    if let Some(first) = first {
                        start_play(&play_model, first, &play_runtime);
                    }
                });

                let tokens = Tokens::dark();
                let rename_model = Rc::clone(&playlist_model);
                let rename =
                    label_button(format!("playlist-rename-{index}"), "Rename", 64.0, tokens)
                        .on_click(move || {
                            let mut model = rename_model.borrow_mut();
                            let name = model.playlist_draft.trim().to_string();
                            if rename_playlist(&mut model, index, &name) {
                                save_playlists(&model.playlists);
                                model.status = format!("renamed playlist to {name}");
                            } else {
                                model.status =
                                    "rename needs a new, non-empty name in the field".to_string();
                            }
                        });
                let remove_model = Rc::clone(&playlist_model);
                let remove = step_button(format!("playlist-remove-{index}"), "x", tokens).on_click(
                    move || {
                        let mut model = remove_model.borrow_mut();
                        if remove_playlist(&mut model, index) {
                            save_playlists(&model.playlists);
                            model.status = "playlist removed".to_string();
                        }
                    },
                );
                let up_model = Rc::clone(&playlist_model);
                let up =
                    step_button(format!("playlist-up-{index}"), "^", tokens).on_click(move || {
                        let mut model = up_model.borrow_mut();
                        if move_playlist(&mut model, index, index.saturating_sub(1)) {
                            save_playlists(&model.playlists);
                        }
                    });
                let down_model = Rc::clone(&playlist_model);
                let down = step_button(format!("playlist-down-{index}"), "v", tokens).on_click(
                    move || {
                        let mut model = down_model.borrow_mut();
                        if move_playlist(&mut model, index, index + 1) {
                            save_playlists(&model.playlists);
                        }
                    },
                );

                let mut wrapper =
                    Container::new(format!("playlist-wrap-{index}")).with_style(LayoutStyle {
                        direction: FlexDirection::Row,
                        align_items: AlignItems::Center,
                        gap: 4.0,
                        auto_size: true,
                        ..LayoutStyle::default()
                    });
                wrapper.children.push(Box::new(item));
                wrapper.children.push(Box::new(play));
                wrapper.children.push(Box::new(rename));
                wrapper.children.push(Box::new(remove));
                wrapper.children.push(Box::new(up));
                wrapper.children.push(Box::new(down));
                Box::new(wrapper) as Box<dyn Widget>
            })
            .collect()
    });

    // The saved tracks are the queue: reuse the draggable list from the Queue
    // screen so reordering works here too.
    let tracks = TrackList::queue(Rc::clone(&model), runtime.clone());

    screen_column("library")
        .with_child(
            Text::new("library-title", "Library")
                .with_size(tokens.text_title)
                .with_tokens(tokens),
        )
        .with_child({
            let liked_model = Rc::clone(&model);
            let liked_runtime = runtime.clone();
            revision_list(Rc::clone(&model), "liked-list", move |model_ref| {
                if model_ref.likes.is_empty() {
                    return Vec::new();
                }
                let click_model = Rc::clone(&liked_model);
                let click_runtime = liked_runtime.clone();
                let count = model_ref.likes.len();
                vec![Box::new(
                    ListItem::new("liked-row", format!("Liked · {count}"))
                        .with_subtitle("Play everything you liked")
                        .with_tokens(Tokens::dark())
                        .on_click(move || {
                            let rows = click_model.borrow().likes.clone();
                            let mut first = None;
                            for row in rows {
                                let position = enqueue(&click_model, &row);
                                first.get_or_insert(position);
                            }
                            if let Some(first) = first {
                                start_play(&click_model, first, &click_runtime);
                            }
                        }),
                ) as Box<dyn Widget>]
            })
        })
        .with_child(
            Container::new("playlist-create-row")
                .with_style(LayoutStyle {
                    direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    gap: tokens.space_s,
                    auto_size: true,
                    ..LayoutStyle::default()
                })
                .with_child(name_field)
                .with_child(create),
        )
        .with_child(
            Scrollable::new("playlist-scroll")
                .with_scrollbar_width(6.0)
                .with_accessible_label("Playlists")
                .with_style(LayoutStyle {
                    auto_size: true,
                    max_height: Some(120.0),
                    flex_grow: 0.0,
                    ..LayoutStyle::default()
                })
                .with_child(playlists),
        )
        .with_child(Divider::horizontal("library-divider").with_tokens(tokens))
        .with_child(LiveText::new(
            "open-playlist",
            Rc::clone(&model),
            |model| {
                model
                    .open_playlist
                    .and_then(|index| model.playlists.get(index))
                    .map(|playlist| {
                        let total = total_duration(&playlist.rows);
                        if total.is_empty() {
                            format!("Tracks in {}", playlist.name)
                        } else {
                            format!("Tracks in {} · {total}", playlist.name)
                        }
                    })
                    .unwrap_or_default()
            },
            tokens.text_caption,
            tokens.text_muted,
        ))
        .with_child(
            Scrollable::new("playlist-tracks-scroll")
                .with_scrollbar_width(6.0)
                .with_accessible_label("Playlist tracks")
                .with_style(LayoutStyle {
                    auto_size: true,
                    max_height: Some(110.0),
                    flex_grow: 0.0,
                    ..LayoutStyle::default()
                })
                .with_child({
                    let detail_model = Rc::clone(&model);
                    let detail_runtime = runtime.clone();
                    revision_list(Rc::clone(&model), "playlist-tracks", move |model_ref| {
                        let Some(open) = model_ref.open_playlist else {
                            return Vec::new();
                        };
                        if model_ref.playlists.get(open).is_none() {
                            return Vec::new();
                        }
                        vec![Box::new(TrackList::playlist(
                            Rc::clone(&detail_model),
                            detail_runtime.clone(),
                            open,
                        )) as Box<dyn Widget>]
                    })
                }),
        )
        .with_child(
            Scrollable::new("library-scroll")
                .with_scrollbar_width(6.0)
                .with_accessible_label("Saved tracks")
                .with_child(tracks),
        )
}

/// One queue row's height.
/// One track row's height.
const TRACK_ROW: f32 = 52.0;

/// Pointer state for a list drag.
#[derive(Clone, Copy)]
struct ListDrag {
    from: usize,
    start_y: f32,
    target: usize,
    moved: bool,
}

/// Which collection a [`TrackList`] shows and edits.
#[derive(Clone, Copy)]
enum TrackSource {
    Queue,
    Playlist(usize),
}

/// A vertical track list: click plays, dragging reorders, Ctrl+arrows reorder the
/// selected row. Playlist lists also show a remove zone on the right of each row.
struct TrackList {
    widget_id: String,
    source: TrackSource,
    model: Shared,
    runtime: Option<Runtime>,
    drag: Option<ListDrag>,
    selected: usize,
    focused: bool,
}

impl TrackList {
    fn queue(model: Shared, runtime: Option<Runtime>) -> Self {
        Self {
            widget_id: "queue-track-list".to_string(),
            source: TrackSource::Queue,
            model,
            runtime,
            drag: None,
            selected: 0,
            focused: false,
        }
    }

    fn playlist(model: Shared, runtime: Option<Runtime>, index: usize) -> Self {
        Self {
            widget_id: format!("playlist-track-list-{index}"),
            source: TrackSource::Playlist(index),
            model,
            runtime,
            drag: None,
            selected: 0,
            focused: false,
        }
    }

    /// A snapshot of the rows shown, so painting and hit testing agree.
    fn rows(&self) -> Vec<Row> {
        let model = self.model.borrow();
        match self.source {
            TrackSource::Queue => model.queue.clone(),
            TrackSource::Playlist(index) => model
                .playlists
                .get(index)
                .map(|playlist| playlist.rows.clone())
                .unwrap_or_default(),
        }
    }

    fn reorder(&self, from: usize, to: usize) -> bool {
        let mut model = self.model.borrow_mut();
        match self.source {
            TrackSource::Queue => {
                let moved = move_in_queue(&mut model, from, to);
                if moved {
                    save_library(&model.queue);
                }
                moved
            }
            TrackSource::Playlist(index) => {
                let moved = move_in_playlist(&mut model, index, from, to);
                if moved {
                    save_playlists(&model.playlists);
                }
                moved
            }
        }
    }

    fn activate(&self, index: usize) {
        match self.source {
            TrackSource::Queue => start_play(&self.model, index, &self.runtime),
            TrackSource::Playlist(_) => {
                let row = self.rows().get(index).cloned();
                if let Some(row) = row {
                    let position = enqueue(&self.model, &row);
                    start_play(&self.model, position, &self.runtime);
                }
            }
        }
    }

    fn remove(&self, index: usize) -> bool {
        let TrackSource::Playlist(playlist) = self.source else {
            return false;
        };
        let mut model = self.model.borrow_mut();
        if remove_from_playlist(&mut model, playlist, index) {
            save_playlists(&model.playlists);
            return true;
        }
        false
    }

    /// The remove (playlist) or add-to-target (queue) zone is the rightmost strip.
    fn in_action_zone(&self, bounds: Rect, point: Point) -> bool {
        point.x >= bounds.max_x() - 30.0 && bounds.contains(point)
    }

    fn add_to_target(&self, index: usize) -> bool {
        let Some(row) = self.rows().get(index).cloned() else {
            return false;
        };
        let mut model = self.model.borrow_mut();
        let Some(target) = model.save_target else {
            model.status = "choose a playlist first".to_string();
            return false;
        };
        let Some(playlist) = model.playlists.get_mut(target) else {
            return false;
        };
        if playlist.rows.iter().any(|existing| existing.url == row.url) {
            model.status = "already in that playlist".to_string();
            return false;
        }
        let name = playlist.name.clone();
        playlist.rows.push(row);
        model.revision += 1;
        model.status = format!("added to {name}");
        save_playlists(&model.playlists);
        true
    }

    fn index_at(&self, bounds: Rect, y: f32) -> Option<usize> {
        if y < bounds.origin.y || y > bounds.max_y() {
            return None;
        }
        let index = ((y - bounds.origin.y) / TRACK_ROW).floor();
        if index < 0.0 {
            return None;
        }
        let index = index as usize;
        (index < self.rows().len()).then_some(index)
    }

    fn selected_index(&self) -> usize {
        let count = self.rows().len();
        if count == 0 {
            0
        } else {
            self.selected.min(count - 1)
        }
    }
}

impl Widget for TrackList {
    fn id(&self) -> &str {
        "track-list"
    }

    fn layout_style(&self) -> LayoutStyle {
        let rows = self.rows().len();
        LayoutStyle {
            height: Some(rows.max(1) as f32 * TRACK_ROW),
            ..LayoutStyle::default()
        }
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        let tokens = Tokens::dark();
        let rows = self.rows();
        let selected = if rows.is_empty() {
            0
        } else {
            self.selected.min(rows.len() - 1)
        };
        let model = self.model.borrow();
        let current = model
            .current
            .filter(|_| matches!(self.source, TrackSource::Queue));
        let arts = &model.art_by_id;
        for (index, row) in rows.iter().enumerate() {
            let rect = Rect::new(
                bounds.origin.x,
                bounds.origin.y + index as f32 * TRACK_ROW,
                bounds.size.width,
                TRACK_ROW - 2.0,
            );
            let is_current = current == Some(index);
            list.push(DrawCommand::FillRect {
                rect,
                brush: Brush::Solid(if is_current {
                    tokens.surface_raised
                } else if index % 2 == 0 {
                    tokens.surface
                } else {
                    tokens.background
                }),
                radius: tokens.radius_s,
                border: None,
                shadows: Vec::new(),
                backdrop: None,
            });
            if self.focused && index == selected {
                list.push(DrawCommand::FillRect {
                    rect,
                    brush: Brush::Solid(Color::TRANSPARENT),
                    radius: tokens.radius_s,
                    border: Some(rih_render::Border {
                        width: 1.0,
                        color: tokens.accent,
                    }),
                    shadows: Vec::new(),
                    backdrop: None,
                });
            }
            // Per-track artwork, when its cached thumbnail has been decoded.
            let mut text_x = rect.origin.x + 12.0;
            if let Some(image) = arts.get(&row.url) {
                list.push(DrawCommand::DrawImage {
                    rect: Rect::new(rect.origin.x + 8.0, rect.origin.y + 6.0, 40.0, 40.0),
                    image: Arc::clone(image),
                    radius: BorderRadius::all(8.0),
                    opacity: 1.0,
                });
                text_x += 48.0;
            }
            push_text(
                list,
                Point::new(text_x, rect.origin.y + 8.0),
                &row.title,
                tokens.text_body,
                tokens.text,
            );
            if !row.artist.is_empty() {
                push_text(
                    list,
                    Point::new(text_x, rect.origin.y + 27.0),
                    &row.artist,
                    tokens.text_caption,
                    tokens.text_muted,
                );
            }
            if matches!(self.source, TrackSource::Playlist(_)) {
                push_text(
                    list,
                    Point::new(rect.max_x() - 24.0, rect.origin.y + 16.0),
                    "x",
                    tokens.text_body,
                    tokens.text_muted,
                );
            } else {
                push_text(
                    list,
                    Point::new(rect.max_x() - 48.0, rect.origin.y + 16.0),
                    &(index + 1).to_string(),
                    tokens.text_caption,
                    tokens.text_muted,
                );
                push_text(
                    list,
                    Point::new(rect.max_x() - 22.0, rect.origin.y + 16.0),
                    "+",
                    tokens.text_body,
                    tokens.text_muted,
                );
            }
        }

        // Insertion indicator while dragging.
        if let Some(drag) = self.drag {
            if drag.moved {
                let y = bounds.origin.y + drag.target as f32 * TRACK_ROW;
                list.push(DrawCommand::FillRect {
                    rect: Rect::new(bounds.origin.x, y, bounds.size.width, 2.0),
                    brush: Brush::Solid(tokens.accent),
                    radius: BorderRadius::ZERO,
                    border: None,
                    shadows: Vec::new(),
                    backdrop: None,
                });
            }
        }
    }

    fn on_event(&mut self, event: &Event, bounds: Rect) -> bool {
        let count = self.rows().len();
        match event {
            Event::PointerDown(pointer)
                if pointer.button == Some(rih_core::PointerButton::Primary) =>
            {
                let Some(index) = self.index_at(bounds, pointer.position.y) else {
                    return false;
                };
                self.drag = Some(ListDrag {
                    from: index,
                    start_y: pointer.position.y,
                    target: index,
                    moved: false,
                });
                true
            }
            Event::PointerMove(pointer) if self.drag.is_some() => {
                let drag = self.drag.as_mut().expect("checked above");
                let delta = pointer.position.y - drag.start_y;
                if delta.abs() > 4.0 {
                    drag.moved = true;
                }
                let shift = (delta / TRACK_ROW).round() as isize;
                drag.target = (drag.from as isize + shift)
                    .clamp(0, count.saturating_sub(1) as isize)
                    as usize;
                true
            }
            Event::PointerUp(pointer) if self.drag.is_some() => {
                let drag = self.drag.take().expect("checked above");
                if drag.moved {
                    if drag.target != drag.from {
                        self.reorder(drag.from, drag.target);
                    }
                } else if self.in_action_zone(bounds, pointer.position) {
                    match self.source {
                        TrackSource::Queue => {
                            self.add_to_target(drag.from);
                        }
                        TrackSource::Playlist(_) => {
                            self.remove(drag.from);
                        }
                    }
                } else {
                    self.selected = drag.from;
                    self.activate(drag.from);
                }
                true
            }
            Event::PointerCancel(_) if self.drag.is_some() => {
                self.drag = None;
                true
            }
            Event::Key(key) if self.focused && key.pressed => match key.key.as_str() {
                "ArrowDown" if key.modifiers.ctrl => {
                    let selected = self.selected_index();
                    if self.reorder(selected, selected + 1) {
                        self.selected = selected + 1;
                    }
                    true
                }
                "ArrowUp" if key.modifiers.ctrl => {
                    let selected = self.selected_index();
                    if self.reorder(selected, selected.saturating_sub(1)) {
                        self.selected = selected.saturating_sub(1);
                    }
                    true
                }
                "ArrowDown" => {
                    self.selected = (self.selected_index() + 1).min(count.saturating_sub(1));
                    true
                }
                "ArrowUp" => {
                    self.selected = self.selected_index().saturating_sub(1);
                    true
                }
                "Enter" => {
                    self.activate(self.selected_index());
                    true
                }
                "Delete" | "Backspace" => {
                    let selected = self.selected_index();
                    match self.source {
                        TrackSource::Queue => {
                            let mut model = self.model.borrow_mut();
                            if remove_from_queue(&mut model, selected) {
                                save_library(&model.queue);
                            }
                            true
                        }
                        TrackSource::Playlist(_) => {
                            self.remove(selected);
                            true
                        }
                    }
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

    fn cursor(&self) -> rih_core::Cursor {
        rih_core::Cursor::Pointer
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        let rows = self.rows().len();
        let mut node = SemanticNode::new(&self.widget_id, SemanticRole::Container, bounds);
        node.label = Some(match self.source {
            TrackSource::Queue => "Queue".to_string(),
            TrackSource::Playlist(_) => "Playlist tracks".to_string(),
        });
        node.value = Some(format!("{rows} tracks"));
        node
    }
}

fn queue_screen(model: Shared, runtime: Option<Runtime>) -> Container {
    let tokens = Tokens::dark();
    screen_column("queue")
        .with_child(
            Text::new("queue-title", "Queue")
                .with_size(tokens.text_title)
                .with_tokens(tokens),
        )
        .with_child(
            Text::new(
                "queue-hint",
                "Click to play · drag to reorder · Delete removes · Ctrl+arrow from the keyboard",
            )
            .with_color(tokens.text_muted)
            .with_size(tokens.text_caption),
        )
        .with_child(
            Scrollable::new("queue-targets-scroll")
                .with_scrollbar_width(4.0)
                .with_style(LayoutStyle {
                    direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    flex_grow: 0.0,
                    height: Some(34.0),
                    ..LayoutStyle::default()
                })
                .with_child(playlist_target_row(Rc::clone(&model), "queue-targets")),
        )
        .with_child(
            Scrollable::new("queue-scroll")
                .with_scrollbar_width(6.0)
                .with_accessible_label("Queue")
                .with_child(TrackList::queue(model, runtime)),
        )
}
/// Groups tracks by artist (unknown ones under "Unknown artist"), sorted by name.
fn grouped_by_artist(rows: &[Row]) -> Vec<(String, Vec<Row>)> {
    let mut groups: Vec<(String, Vec<Row>)> = Vec::new();
    for row in rows {
        let artist = if row.artist.trim().is_empty() {
            "Unknown artist".to_string()
        } else {
            row.artist.clone()
        };
        match groups.iter_mut().find(|(name, _)| *name == artist) {
            Some((_, tracks)) => tracks.push(row.clone()),
            None => groups.push((artist, vec![row.clone()])),
        }
    }
    groups.sort_by(|left, right| left.0.cmp(&right.0));
    groups
}

fn artists_screen(model: Shared, runtime: Option<Runtime>) -> Container {
    let tokens = Tokens::dark();
    let item_model = Rc::clone(&model);
    let list = revision_list(Rc::clone(&model), "artist-list", move |model_ref| {
        grouped_by_artist(&model_ref.queue)
            .into_iter()
            .enumerate()
            .map(|(index, (artist, tracks))| {
                let click_model = Rc::clone(&item_model);
                let count = tracks.len();
                let name = artist.clone();
                Box::new(
                    ListItem::new(format!("artist-{index}"), artist)
                        .with_subtitle(format!(
                            "{count} track{}",
                            if count == 1 { "" } else { "s" }
                        ))
                        .with_trailing(format!("{}", index + 1))
                        .with_tokens(Tokens::dark())
                        .on_click(move || {
                            let mut model = click_model.borrow_mut();
                            model.open_artist = Some(name.clone());
                            model.revision += 1;
                        }),
                ) as Box<dyn Widget>
            })
            .collect()
    });

    let detail_model = Rc::clone(&model);
    let detail_runtime = runtime;
    let detail = revision_list(Rc::clone(&model), "artist-tracks", move |model_ref| {
        let Some(artist) = model_ref.open_artist.clone() else {
            return Vec::new();
        };
        model_ref
            .queue
            .iter()
            .filter(|row| row.artist == artist)
            .enumerate()
            .map(|(index, row)| {
                let click_model = Rc::clone(&detail_model);
                let click_runtime = detail_runtime.clone();
                let play_row = row.clone();
                Box::new(
                    ListItem::new(format!("artist-track-{index}"), row.title.clone())
                        .with_subtitle(if row.album.is_empty() {
                            "Single".to_string()
                        } else {
                            row.album.clone()
                        })
                        .with_trailing(if row.duration.is_empty() {
                            String::new()
                        } else {
                            row.duration.clone()
                        })
                        .with_tokens(Tokens::dark())
                        .on_click(move || play_now(&click_model, &play_row, &click_runtime)),
                ) as Box<dyn Widget>
            })
            .collect()
    });

    screen_column("artists")
        .with_child(
            Text::new("artists-title", "Artists")
                .with_size(tokens.text_title)
                .with_tokens(tokens),
        )
        .with_child(
            Text::new("artists-hint", "Grouped from your library by uploader.")
                .with_color(tokens.text_muted)
                .with_size(tokens.text_caption),
        )
        .with_child(
            Scrollable::new("artists-scroll")
                .with_scrollbar_width(6.0)
                .with_accessible_label("Artists")
                .with_child(list),
        )
        .with_child(LiveText::new(
            "open-artist",
            Rc::clone(&model),
            |model| {
                model
                    .open_artist
                    .as_ref()
                    .map(|artist| format!("Tracks by {artist}"))
                    .unwrap_or_default()
            },
            tokens.text_caption,
            tokens.text_muted,
        ))
        .with_child(
            Scrollable::new("artist-tracks-scroll")
                .with_scrollbar_width(6.0)
                .with_accessible_label("Artist tracks")
                .with_style(LayoutStyle {
                    auto_size: true,
                    max_height: Some(150.0),
                    flex_grow: 0.0,
                    ..LayoutStyle::default()
                })
                .with_child(detail),
        )
}

fn step_button(id: String, label: &str, tokens: Tokens) -> Button {
    let mut button = Button::new(id, label).with_tokens(tokens);
    button.style.width = Some(28.0);
    button.style.height = Some(28.0);
    button
}

fn label_button(id: String, label: &str, width: f32, tokens: Tokens) -> Button {
    let mut button = Button::new(id, label).with_tokens(tokens);
    button.style.width = Some(width);
    button.style.height = Some(28.0);
    button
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
        let count = self.rows().len();
        if count == 0 {
            0
        } else {
            self.selected.min(count - 1)
        }
    }

    fn play(&mut self, index: usize) {
        let row = self.rows().get(index).cloned();
        if let Some(row) = row {
            (self.on_play.borrow_mut())(row.title, row.url);
        }
    }

    /// Moves the selection; returns false at the ends so the enclosing scrollable
    /// can take over the arrow key.
    fn move_selection(&mut self, delta: isize) -> bool {
        let count = self.rows().len();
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

    fn rows(&self) -> Vec<Row> {
        self.model.borrow().display_rows()
    }

    fn add_to_target(&self, index: usize) -> bool {
        let mut model = self.model.borrow_mut();
        let Some(target) = model.save_target else {
            model.status = "choose a playlist first".to_string();
            return false;
        };
        let Some(row) = model.display_rows().get(index).cloned() else {
            return false;
        };
        let Some(playlist) = model.playlists.get_mut(target) else {
            return false;
        };
        if playlist.rows.iter().any(|existing| existing.url == row.url) {
            model.status = "already in that playlist".to_string();
            return false;
        }
        let name = playlist.name.clone();
        playlist.rows.push(row);
        model.revision += 1;
        model.status = format!("added to {name}");
        save_playlists(&model.playlists);
        true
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
        (index < self.rows().len()).then_some(index)
    }
}

impl Widget for Rows {
    fn id(&self) -> &str {
        "rows"
    }

    fn layout_style(&self) -> LayoutStyle {
        let rows = self.rows().len();
        LayoutStyle {
            height: Some(rows.max(1) as f32 * 30.0 + 12.0),
            ..LayoutStyle::default()
        }
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        let rows = self.rows();
        let selected = self.selected_index();
        let mut y = bounds.origin.y + 6.0;
        for (index, row) in rows.iter().enumerate() {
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
            if !row.artist.is_empty() {
                let title_width = self
                    .layout_for(&row.title, 15.0)
                    .map(|layout| layout.size.width)
                    .unwrap_or(0.0);
                let artist_x = bounds.origin.x + 10.0 + title_width + 8.0;
                match self.layout_for(&row.artist, 11.0) {
                    Some(layout) => list.push(DrawCommand::DrawTextLayout {
                        origin: Point::new(artist_x, y + 3.0),
                        text: row.artist.clone(),
                        layout,
                        color: Color::from_hex(0x6B7488),
                        fallback_font_size: 11.0,
                    }),
                    None => list.push(DrawCommand::DrawText {
                        origin: Point::new(artist_x, y + 3.0),
                        text: row.artist.clone(),
                        color: Color::from_hex(0x6B7488),
                        font_size: 11.0,
                    }),
                }
            }
            if !row.duration.is_empty() {
                let width = self
                    .layout_for(&row.duration, 11.0)
                    .map(|layout| layout.size.width)
                    .unwrap_or(0.0);
                let x = bounds.max_x() - width - 34.0;
                match self.layout_for(&row.duration, 11.0) {
                    Some(layout) => list.push(DrawCommand::DrawTextLayout {
                        origin: Point::new(x, y + 3.0),
                        text: row.duration.clone(),
                        layout,
                        color: Color::from_hex(0x6B7488),
                        fallback_font_size: 11.0,
                    }),
                    None => list.push(DrawCommand::DrawText {
                        origin: Point::new(x, y + 3.0),
                        text: row.duration.clone(),
                        color: Color::from_hex(0x6B7488),
                        font_size: 11.0,
                    }),
                }
            }
            y += 30.0;
        }
        if !rows.is_empty() {
            // The add affordance for each row's right strip.
            let mut marker_y = bounds.origin.y + 6.0;
            for _ in &rows {
                push_text(
                    list,
                    Point::new(bounds.max_x() - 22.0, marker_y + 3.0),
                    "+",
                    13.0,
                    Color::from_hex(0x6B7488),
                );
                marker_y += 30.0;
            }
        }
        if rows.is_empty() {
            list.push(DrawCommand::DrawText {
                origin: Point::new(bounds.origin.x + 10.0, y + 4.0),
                text: self.model.borrow().status.clone(),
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
                    // The rightmost strip adds to the target playlist instead of playing.
                    if pointer.position.x >= bounds.max_x() - 30.0 && self.add_to_target(index) {
                        return true;
                    }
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
        if self.rows().is_empty() {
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

/// Invisible zero-size widget that handles global keyboard shortcuts after
/// every other widget declined the key.
struct Hotkeys {
    model: Shared,
}

/// Queues a relative seek for the current playback, clamped to its duration.
fn seek_shortcut(model: &Shared, seconds: f32) -> bool {
    let playback = model.borrow().playback.clone();
    let Some(playback) = playback else {
        return false;
    };
    let target = (playback.position() + seconds).clamp(0.0, playback.duration());
    playback.request_seek((target * 1000.0) as u64);
    true
}

impl Widget for Hotkeys {
    fn id(&self) -> &str {
        "hotkeys"
    }

    fn layout_style(&self) -> LayoutStyle {
        LayoutStyle {
            width: Some(0.0),
            height: Some(0.0),
            ..LayoutStyle::default()
        }
    }

    fn paint(&self, _bounds: Rect, _list: &mut DisplayList) {}

    fn on_event(&mut self, event: &Event, _bounds: Rect) -> bool {
        let Event::Key(key) = event else {
            return false;
        };
        if !key.pressed
            || key.repeat
            || key.modifiers.ctrl
            || key.modifiers.alt
            || key.modifiers.meta
        {
            return false;
        }
        match key.key.as_str() {
            " " | "Space" => {
                let playback = self.model.borrow().playback.clone();
                let Some(playback) = playback else {
                    return false;
                };
                let paused = playback.paused.load(Ordering::Relaxed);
                playback.paused.store(!paused, Ordering::Relaxed);
                true
            }
            "ArrowLeft" => seek_shortcut(&self.model, -5.0),
            "ArrowRight" => seek_shortcut(&self.model, 5.0),
            _ => false,
        }
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        SemanticNode::new("hotkeys", SemanticRole::Container, bounds)
    }
}

/// Navigation rail: one row per screen, highlighting the active one.
struct Sidebar {
    model: Shared,
}

const NAV_ROW: f32 = 42.0;

impl Widget for Sidebar {
    fn id(&self) -> &str {
        "sidebar"
    }

    fn layout_style(&self) -> LayoutStyle {
        LayoutStyle {
            width: Some(170.0),
            direction: FlexDirection::Column,
            ..LayoutStyle::default()
        }
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        let tokens = Tokens::dark();
        let active = self.model.borrow().screen;
        for (index, candidate) in Screen::ALL.iter().enumerate() {
            let rect = Rect::new(
                bounds.origin.x,
                bounds.origin.y + index as f32 * NAV_ROW,
                bounds.size.width,
                NAV_ROW - 4.0,
            );
            let selected = *candidate == active;
            if selected {
                list.push(DrawCommand::FillRect {
                    rect,
                    brush: Brush::Solid(tokens.surface),
                    radius: tokens.radius_m,
                    border: None,
                    shadows: Vec::new(),
                    backdrop: None,
                });
                list.push(DrawCommand::FillRect {
                    rect: Rect::new(
                        rect.origin.x,
                        rect.origin.y + 10.0,
                        3.0,
                        rect.size.height - 20.0,
                    ),
                    brush: Brush::Solid(tokens.accent),
                    radius: BorderRadius::all(2.0),
                    border: None,
                    shadows: Vec::new(),
                    backdrop: None,
                });
            }
            push_text(
                list,
                Point::new(rect.origin.x + 16.0, rect.origin.y + 10.0),
                candidate.label(),
                tokens.text_body,
                if selected {
                    tokens.text
                } else {
                    tokens.text_muted
                },
            );
        }
    }

    fn on_event(&mut self, event: &Event, bounds: Rect) -> bool {
        if let Event::PointerDown(pointer) = event {
            if pointer.button == Some(rih_core::PointerButton::Primary)
                && bounds.contains(pointer.position)
            {
                let index = ((pointer.position.y - bounds.origin.y) / NAV_ROW).floor();
                if index >= 0.0 {
                    if let Some(screen) = Screen::ALL.get(index as usize).copied() {
                        let mut model = self.model.borrow_mut();
                        if model.screen != screen {
                            model.screen = screen;
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    fn cursor(&self) -> rih_core::Cursor {
        rih_core::Cursor::Pointer
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new("sidebar", SemanticRole::Container, bounds);
        node.label = Some("Navigation".to_string());
        node
    }
}

/// Text that reads the model at paint time.
struct LiveText {
    id: String,
    model: Shared,
    text: Box<dyn Fn(&Model) -> String>,
    size: f32,
    color: Color,
}

impl LiveText {
    fn new(
        id: impl Into<String>,
        model: Shared,
        text: impl Fn(&Model) -> String + 'static,
        size: f32,
        color: Color,
    ) -> Self {
        Self {
            id: id.into(),
            model,
            text: Box::new(text),
            size,
            color,
        }
    }
}

impl Widget for LiveText {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        let content = (self.text)(&self.model.borrow());
        LayoutStyle {
            width: Some(shaped_width(&content, self.size).max(1.0)),
            height: Some((self.size * 1.4).max(1.0)),
            ..LayoutStyle::default()
        }
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        let content = (self.text)(&self.model.borrow());
        push_text(list, bounds.origin, &content, self.size, self.color);
    }

    fn on_event(&mut self, _event: &Event, _bounds: Rect) -> bool {
        false
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new(&self.id, SemanticRole::Text, bounds);
        node.label = Some((self.text)(&self.model.borrow()));
        node
    }
}

/// Album art slot that reads the current image from the model.
struct ArtView {
    id: String,
    model: Shared,
    size: f32,
}

impl Widget for ArtView {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        LayoutStyle {
            width: Some(self.size),
            height: Some(self.size),
            ..LayoutStyle::default()
        }
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        let tokens = Tokens::dark();
        let radius = BorderRadius::all(bounds.size.width.min(bounds.size.height) * 0.18);
        match self.model.borrow().art.clone() {
            Some(image) => list.push(DrawCommand::DrawImage {
                rect: bounds,
                image,
                radius,
                opacity: 1.0,
            }),
            None => list.push(DrawCommand::FillRect {
                rect: bounds,
                brush: Brush::LinearGradient(LinearGradient {
                    start: Point::new(0.0, 0.0),
                    end: Point::new(1.0, 1.0),
                    stops: vec![
                        GradientStop::new(0.0, tokens.surface_raised),
                        GradientStop::new(1.0, tokens.surface),
                    ],
                }),
                radius,
                border: None,
                shadows: Vec::new(),
                backdrop: None,
            }),
        }
    }

    fn on_event(&mut self, event: &Event, bounds: Rect) -> bool {
        if let Event::PointerDown(pointer) = event {
            if pointer.button == Some(rih_core::PointerButton::Primary)
                && bounds.contains(pointer.position)
            {
                // Clicking the art opens the full-screen player.
                self.model.borrow_mut().screen = Screen::NowPlaying;
                return true;
            }
        }
        false
    }

    fn cursor(&self) -> rih_core::Cursor {
        rih_core::Cursor::Pointer
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new(&self.id, SemanticRole::Image, bounds);
        node.label = Some("Album art".to_string());
        node
    }
}

/// Progress track with click-and-drag seeking.
struct SeekBar {
    id: String,
    model: Shared,
    drag: Option<u64>,
    focused: bool,
}

fn progress_track(bounds: Rect) -> Rect {
    Rect::new(
        bounds.origin.x,
        bounds.origin.y + bounds.size.height * 0.5 - 3.0,
        bounds.size.width.max(1.0),
        6.0,
    )
}

impl Widget for SeekBar {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        LayoutStyle {
            height: Some(28.0),
            flex_grow: 1.0,
            ..LayoutStyle::default()
        }
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        let tokens = Tokens::dark();
        let track = progress_track(bounds);
        list.push(DrawCommand::FillRect {
            rect: track,
            brush: Brush::Solid(tokens.surface_raised),
            radius: BorderRadius::all(3.0),
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        let playback = self.model.borrow().playback.clone();
        let Some(playback) = playback else {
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
                brush: Brush::Solid(tokens.accent),
                radius: BorderRadius::all(3.0),
                border: None,
                shadows: Vec::new(),
                backdrop: None,
            });
        }
        list.push(DrawCommand::FillRect {
            rect: Rect::new(
                track.origin.x + track.size.width * progress - 6.0,
                track.origin.y - 3.0,
                12.0,
                12.0,
            ),
            brush: Brush::Solid(tokens.text),
            radius: BorderRadius::all(6.0),
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
    }

    fn on_event(&mut self, event: &Event, bounds: Rect) -> bool {
        let track = progress_track(bounds);
        let hit = Rect::new(
            track.origin.x,
            bounds.origin.y,
            track.size.width,
            bounds.size.height,
        );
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
                if pointer.button == Some(rih_core::PointerButton::Primary)
                    && hit.contains(pointer.position) =>
            {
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
                let Some(playback) = self.model.borrow().playback.clone() else {
                    return false;
                };
                let target = match key.key.as_str() {
                    "ArrowLeft" => (playback.position() - 5.0).max(0.0),
                    "ArrowRight" => (playback.position() + 5.0).min(playback.duration()),
                    _ => return false,
                };
                playback.request_seek((target * 1000.0) as u64);
                true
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

    fn cursor(&self) -> rih_core::Cursor {
        rih_core::Cursor::ResizeHorizontal
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new(&self.id, SemanticRole::Container, bounds);
        node.label = Some("Progress".to_string());
        node.value = self
            .model
            .borrow()
            .playback
            .as_ref()
            .map(|playback| format!("{}%", (playback.progress() * 100.0).round()));
        node
    }
}

/// Toggles the like state of the current track.
struct LikeButton {
    model: Shared,
}

impl Widget for LikeButton {
    fn id(&self) -> &str {
        "like"
    }

    fn layout_style(&self) -> LayoutStyle {
        LayoutStyle {
            width: Some(64.0),
            height: Some(32.0),
            ..LayoutStyle::default()
        }
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        let tokens = Tokens::dark();
        let (liked, label) = {
            let model = self.model.borrow();
            let current = model.current.and_then(|index| model.queue.get(index));
            match current {
                Some(row) => (
                    is_liked(&model, &row.url),
                    if is_liked(&model, &row.url) {
                        "Liked"
                    } else {
                        "Like"
                    },
                ),
                None => (false, "Like"),
            }
        };
        list.push(DrawCommand::FillRect {
            rect: bounds,
            brush: Brush::Solid(if liked {
                tokens.accent
            } else {
                tokens.surface_raised
            }),
            radius: tokens.radius_m,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        let width = shaped_width(label, 13.0);
        push_text(
            list,
            Point::new(
                bounds.origin.x + (bounds.size.width - width) * 0.5,
                bounds.origin.y + (bounds.size.height - 13.0 * 1.4) * 0.5,
            ),
            label,
            13.0,
            if liked {
                tokens.on_accent
            } else {
                tokens.text_muted
            },
        );
    }

    fn on_event(&mut self, event: &Event, bounds: Rect) -> bool {
        if let Event::PointerDown(pointer) = event {
            if pointer.button == Some(rih_core::PointerButton::Primary)
                && bounds.contains(pointer.position)
            {
                let row = {
                    let model = self.model.borrow();
                    model
                        .current
                        .and_then(|index| model.queue.get(index))
                        .cloned()
                };
                if let Some(row) = row {
                    let mut model = self.model.borrow_mut();
                    let liked = toggle_like(&mut model, &row);
                    save_likes(&model.likes);
                    model.status =
                        format!("{} {}", if liked { "liked" } else { "unliked" }, row.title);
                    return true;
                }
            }
        }
        false
    }

    fn cursor(&self) -> rih_core::Cursor {
        rih_core::Cursor::Pointer
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        let model = self.model.borrow();
        let liked = model
            .current
            .and_then(|index| model.queue.get(index))
            .map(|row| is_liked(&model, &row.url))
            .unwrap_or(false);
        let mut node = SemanticNode::new("like", SemanticRole::Button, bounds);
        node.label = Some("Like".to_string());
        node.value = Some(if liked { "liked" } else { "not liked" }.to_string());
        node.actions.push(SemanticAction::Click);
        node.actions.push(SemanticAction::Focus);
        node
    }
}

fn shaped_width(content: &str, size: f32) -> f32 {
    shape_text(content, size)
        .map(|layout| layout.size.width)
        .unwrap_or(content.chars().count() as f32 * 0.6 * size)
}

fn shape_text(content: &str, size: f32) -> Option<TextLayout> {
    static SHAPER: OnceLock<CosmicTextShaper> = OnceLock::new();
    let shaper = SHAPER.get_or_init(CosmicTextShaper::new);
    let style = TextStyle {
        font_size: size,
        ..TextStyle::default()
    };
    shaper
        .shape(content, &style, TextConstraints::default())
        .ok()
}

fn push_text(list: &mut DisplayList, origin: Point, content: &str, size: f32, color: Color) {
    match shape_text(content, size) {
        Some(layout) => list.push(DrawCommand::DrawTextLayout {
            origin,
            text: content.to_string(),
            layout,
            color,
            fallback_font_size: size,
        }),
        None => list.push(DrawCommand::DrawText {
            origin,
            text: content.to_string(),
            color,
            font_size: size,
        }),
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
    let mut completed = false;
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
        sink.set_volume(playback.volume());
        playback.position_ms.store(
            (base + sink.get_pos()).as_millis() as u64,
            Ordering::Relaxed,
        );
        if sink.empty() && !paused {
            completed = true;
            break;
        }
        thread::sleep(Duration::from_millis(100));
        if let Some(handle) = &wake {
            let _ = handle.wake();
        }
    }
    if completed {
        playback.finished.store(true, Ordering::Relaxed);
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
        .arg(format!("ytsearch15:{query}"))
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
            artist: field(line, "uploader")
                .or_else(|| field(line, "channel"))
                .unwrap_or_default(),
            duration: number_field(line, "duration")
                .map(format_duration)
                .unwrap_or_default(),
            album: field(line, "album").unwrap_or_default(),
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

fn thumbnail_cache_dir() -> PathBuf {
    std::env::temp_dir().join("rih-music-cache")
}

fn is_thumbnail_name(id: &str, name: &str) -> bool {
    name.starts_with(&format!("{id}.")) && !name.ends_with(".mp3") && !name.ends_with(".part")
}

/// Path of the cached thumbnail for `url`, if one was downloaded before.
fn cached_thumbnail_file(url: &str) -> Option<PathBuf> {
    let id = url.rsplit('=').next().unwrap_or_default();
    std::fs::read_dir(thumbnail_cache_dir())
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .is_some_and(|name| is_thumbnail_name(id, &name.to_string_lossy()))
        })
}

/// Downloads the thumbnail for `url` into the cache and returns its path.
fn download_thumbnail(url: &str) -> Result<PathBuf, String> {
    let program = yt_dlp_path()?;
    let cache = thumbnail_cache_dir();
    std::fs::create_dir_all(&cache).map_err(|error| format!("cache dir: {error}"))?;
    let id = url.rsplit('=').next().unwrap_or_default().to_string();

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
                .is_some_and(|name| is_thumbnail_name(&id, &name.to_string_lossy()))
        })
        .ok_or_else(|| "yt-dlp wrote no thumbnail".to_string())
}

/// Converts a thumbnail file to a square RGBA image with ffmpeg.
fn decode_thumbnail(thumb: &std::path::Path, size: u32) -> Result<Arc<Image>, String> {
    let ffmpeg =
        ffmpeg_program().ok_or("ffmpeg not found; install it with: winget install Gyan.FFmpeg")?;
    let filter =
        format!("scale={size}:{size}:force_original_aspect_ratio=increase,crop={size}:{size}");
    let output = std::process::Command::new(ffmpeg)
        .args(["-v", "error", "-y", "-i"])
        .arg(thumb)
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

/// Downloads (if needed) and decodes the thumbnail for `url`.
fn thumbnail_image(url: &str, size: u32) -> Result<Arc<Image>, String> {
    let thumb = match cached_thumbnail_file(url) {
        Some(path) => path,
        None => download_thumbnail(url)?,
    };
    decode_thumbnail(&thumb, size)
}

/// Persistent library file: one escaped `url<TAB>title` line per track.
fn library_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
        .unwrap_or_else(std::env::temp_dir);
    base.join("rih-music").join("library.tsv")
}

fn escape_field(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('\t', "\\t")
        .replace('\n', "\\n")
}

fn unescape_field(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(character) = chars.next() {
        if character != '\\' {
            out.push(character);
            continue;
        }
        match chars.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('\\') => out.push('\\'),
            Some(other) => out.push(other),
            None => out.push('\\'),
        }
    }
    out
}

fn encode_library(rows: &[Row]) -> String {
    rows.iter()
        .map(|row| {
            format!(
                "{}\t{}\t{}\t{}\t{}\n",
                escape_field(&row.url),
                escape_field(&row.title),
                escape_field(&row.artist),
                escape_field(&row.duration),
                escape_field(&row.album)
            )
        })
        .collect()
}

fn decode_library(text: &str) -> Vec<Row> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(5, '\t');
            let url = unescape_field(parts.next()?);
            let title = unescape_field(parts.next()?);
            if url.is_empty() {
                return None;
            }
            Some(Row {
                url,
                title,
                artist: unescape_field(parts.next().unwrap_or_default()),
                duration: unescape_field(parts.next().unwrap_or_default()),
                album: unescape_field(parts.next().unwrap_or_default()),
            })
        })
        .collect()
}

/// Tests never write a real user library to disk.
fn persistence_allowed() -> bool {
    !cfg!(test)
}

fn save_library(rows: &[Row]) {
    let path = library_path();
    if !persistence_allowed() {
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, encode_library(rows));
}

fn load_library() -> Vec<Row> {
    std::fs::read_to_string(library_path())
        .map(|text| decode_library(&text))
        .unwrap_or_default()
}

fn likes_path() -> PathBuf {
    library_path().with_file_name("likes.tsv")
}

fn recent_path() -> PathBuf {
    library_path().with_file_name("recent.tsv")
}

fn encode_recent(queries: &[String]) -> String {
    queries
        .iter()
        .map(|query| format!("{}\n", escape_field(query)))
        .collect()
}

fn decode_recent(text: &str) -> Vec<String> {
    text.lines()
        .map(unescape_field)
        .filter(|query| !query.trim().is_empty())
        .collect()
}

fn save_recent(queries: &[String]) {
    if !persistence_allowed() {
        return;
    }
    let path = recent_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, encode_recent(queries));
}

fn load_recent() -> Vec<String> {
    std::fs::read_to_string(recent_path())
        .map(|text| decode_recent(&text))
        .unwrap_or_default()
}

/// Records a query at the front of the recent list, deduplicated and capped.
fn remember_query(model: &mut Model, query: &str) {
    let query = query.trim();
    if query.is_empty() {
        return;
    }
    model.recent_queries.retain(|existing| existing != query);
    model.recent_queries.insert(0, query.to_string());
    model.recent_queries.truncate(8);
    save_recent(&model.recent_queries);
    model.revision += 1;
}

fn save_likes(rows: &[Row]) {
    let path = likes_path();
    if !persistence_allowed() {
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, encode_library(rows));
}

fn load_likes() -> Vec<Row> {
    std::fs::read_to_string(likes_path())
        .map(|text| decode_library(&text))
        .unwrap_or_default()
}

/// Adds or removes `row` from the likes; returns whether it is liked afterwards.
fn toggle_like(model: &mut Model, row: &Row) -> bool {
    if let Some(index) = model.likes.iter().position(|liked| liked.url == row.url) {
        model.likes.remove(index);
        false
    } else {
        model.likes.push(row.clone());
        true
    }
}

fn is_liked(model: &Model, url: &str) -> bool {
    model.likes.iter().any(|liked| liked.url == url)
}

/// Playlists live next to the library, one `P<TAB>name` header and `T<TAB>url<TAB>title` lines.
fn playlists_path() -> PathBuf {
    library_path().with_file_name("playlists.tsv")
}

fn encode_playlists(playlists: &[Playlist]) -> String {
    let mut out = String::new();
    for playlist in playlists {
        out.push_str(&format!("P\t{}\n", escape_field(&playlist.name)));
        for row in &playlist.rows {
            out.push_str(&format!(
                "T\t{}\t{}\t{}\t{}\t{}\n",
                escape_field(&row.url),
                escape_field(&row.title),
                escape_field(&row.artist),
                escape_field(&row.duration),
                escape_field(&row.album)
            ));
        }
    }
    out
}

fn decode_playlists(text: &str) -> Vec<Playlist> {
    let mut playlists: Vec<Playlist> = Vec::new();
    for line in text.lines() {
        let mut parts = line.split('\t');
        match parts.next() {
            Some("P") => {
                let name = unescape_field(parts.next().unwrap_or_default());
                if !name.is_empty() {
                    playlists.push(Playlist {
                        name,
                        rows: Vec::new(),
                    });
                }
            }
            Some("T") => {
                let url = unescape_field(parts.next().unwrap_or_default());
                let title = unescape_field(parts.next().unwrap_or_default());
                let artist = unescape_field(parts.next().unwrap_or_default());
                let duration = unescape_field(parts.next().unwrap_or_default());
                let album = unescape_field(parts.next().unwrap_or_default());
                if !url.is_empty() {
                    if let Some(playlist) = playlists.last_mut() {
                        playlist.rows.push(Row {
                            title,
                            url,
                            artist,
                            duration,
                            album,
                        });
                    }
                }
            }
            _ => {}
        }
    }
    playlists
}

fn save_playlists(playlists: &[Playlist]) {
    let path = playlists_path();
    if !persistence_allowed() {
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, encode_playlists(playlists));
}

fn load_playlists() -> Vec<Playlist> {
    std::fs::read_to_string(playlists_path())
        .map(|text| decode_playlists(&text))
        .unwrap_or_default()
}

/// Creates a playlist with a trimmed, unique, non-empty name.
fn create_playlist(model: &mut Model, name: &str) -> Option<usize> {
    let name = name.trim();
    if name.is_empty() || model.playlists.iter().any(|playlist| playlist.name == name) {
        return None;
    }
    model.playlists.push(Playlist {
        name: name.to_string(),
        rows: Vec::new(),
    });
    model.revision += 1;
    Some(model.playlists.len() - 1)
}

/// Renames a playlist to a trimmed, unique, non-empty name.
fn rename_playlist(model: &mut Model, index: usize, name: &str) -> bool {
    let name = name.trim();
    if name.is_empty() || model.playlists.get(index).is_none() {
        return false;
    }
    if model
        .playlists
        .iter()
        .enumerate()
        .any(|(other, playlist)| other != index && playlist.name == name)
        || model.playlists[index].name == name
    {
        return false;
    }
    model.playlists[index].name = name.to_string();
    model.revision += 1;
    true
}

fn remove_playlist(model: &mut Model, index: usize) -> bool {
    if index >= model.playlists.len() {
        return false;
    }
    model.playlists.remove(index);
    if model.open_playlist == Some(index) {
        model.open_playlist = None;
    } else if let Some(open) = model.open_playlist {
        if open > index {
            model.open_playlist = Some(open - 1);
        }
    }
    model.revision += 1;
    true
}

/// Moves a track within a playlist.
fn move_in_playlist(model: &mut Model, playlist: usize, from: usize, to: usize) -> bool {
    let Some(playlist) = model.playlists.get_mut(playlist) else {
        return false;
    };
    if from >= playlist.rows.len() || to >= playlist.rows.len() || from == to {
        return false;
    }
    let row = playlist.rows.remove(from);
    playlist.rows.insert(to, row);
    model.revision += 1;
    true
}

/// Removes one track from a playlist's track list.
fn remove_from_playlist(model: &mut Model, playlist: usize, track: usize) -> bool {
    let Some(playlist) = model.playlists.get_mut(playlist) else {
        return false;
    };
    if track >= playlist.rows.len() {
        return false;
    }
    playlist.rows.remove(track);
    model.revision += 1;
    true
}

/// Adds the currently playing track to the first playlist, creating "Saved" if none
/// exist. Returns whether a track was saved.
/// Adds the currently playing track to the selected target playlist (or the first
/// playlist), creating "Saved" if none exist. Returns whether a track was saved.
fn save_current_to_playlist(model: &mut Model) -> bool {
    let Some(url) = model
        .current
        .and_then(|index| model.queue.get(index))
        .map(|row| row.url.clone())
    else {
        return false;
    };
    let row = model
        .queue
        .iter()
        .find(|row| row.url == url)
        .cloned()
        .expect("current index points into the queue");
    if model.playlists.is_empty() {
        model.playlists.push(Playlist {
            name: "Saved".to_string(),
            rows: Vec::new(),
        });
    }
    let target = model
        .save_target
        .filter(|target| *target < model.playlists.len())
        .unwrap_or(0);
    let playlist = &mut model.playlists[target];
    if playlist.rows.iter().any(|existing| existing.url == row.url) {
        return false;
    }
    playlist.rows.push(row);
    model.revision += 1;
    true
}

/// State that survives restarts: volume and the last playing queue index.
#[derive(Debug, Clone, PartialEq)]
struct SessionState {
    volume: f32,
    current: Option<usize>,
}

impl Default for SessionState {
    fn default() -> Self {
        Self {
            volume: 0.8,
            current: None,
        }
    }
}

fn state_path() -> PathBuf {
    library_path().with_file_name("state.tsv")
}

fn encode_state(state: &SessionState) -> String {
    let volume = if state.volume.is_finite() {
        state.volume.clamp(0.0, 1.0)
    } else {
        0.8
    };
    let mut out = format!("volume\t{volume}\n");
    if let Some(current) = state.current {
        out.push_str(&format!("current\t{current}\n"));
    }
    out
}

fn decode_state(text: &str) -> SessionState {
    let mut state = SessionState::default();
    for line in text.lines() {
        let Some((key, value)) = line.split_once('\t') else {
            continue;
        };
        match key {
            "volume" => {
                if let Ok(volume) = value.parse::<f32>() {
                    if volume.is_finite() {
                        state.volume = volume.clamp(0.0, 1.0);
                    }
                }
            }
            "current" => state.current = value.parse().ok(),
            _ => {}
        }
    }
    state
}

fn save_state(state: &SessionState) {
    if !persistence_allowed() {
        return;
    }
    let path = state_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, encode_state(state));
}

fn load_state() -> SessionState {
    std::fs::read_to_string(state_path())
        .map(|text| decode_state(&text))
        .unwrap_or_default()
}

/// Persists the parts of the model that survive a restart.
fn save_session(model: &Model) {
    save_state(&SessionState {
        volume: model.volume,
        current: model.current,
    });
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

/// Parses a bare JSON number after `"name":`, e.g. `"duration": 221.0`.
fn number_field(line: &str, name: &str) -> Option<f64> {
    let key = format!("\"{name}\":");
    let start = line.find(&key)? + key.len();
    let rest = line[start..].trim_start();
    let end = rest
        .find(|character: char| !character.is_ascii_digit() && character != '.' && character != '-')
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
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

    /// Finds a semantic node's bounds by widget ID, iteratively.
    fn bounds_of(root: &SemanticNode, id: &str) -> Option<Rect> {
        let mut pending = vec![root];
        while let Some(node) = pending.pop() {
            if node.id == id {
                return Some(node.bounds);
            }
            pending.extend(node.children.iter());
        }
        None
    }

    /// Whether any pixel inside `rect` differs from `background`.
    fn painted(framebuffer: &Framebuffer, rect: Rect, background: [u8; 4]) -> bool {
        let x_end = rect.max_x().min(framebuffer.width as f32).max(0.0) as u32;
        let y_end = rect.max_y().min(framebuffer.height as f32).max(0.0) as u32;
        let mut y = rect.origin.y.max(0.0) as u32;
        while y < y_end {
            let mut x = rect.origin.x.max(0.0) as u32;
            while x < x_end {
                if pixel(framebuffer, x, y) != background {
                    return true;
                }
                x += 2;
            }
            y += 2;
        }
        false
    }

    #[test]
    fn demo_snapshot_paints_every_region() {
        let model = demo_model();
        model.borrow_mut().screen = Screen::Search;
        let (framebuffer, semantics) = render_with_semantics(&model);
        let background = Color::from_hex(0x0B0F19).to_rgba8();

        // Widgets are probed through their semantic bounds, so layout changes do
        // not invalidate this test.
        for id in [
            "sidebar",
            "query",
            "search",
            "rows",
            "player-art",
            "seek",
            "volume",
        ] {
            let bounds = bounds_of(&semantics, id).unwrap_or_else(|| panic!("{id} is missing"));
            assert!(
                painted(&framebuffer, bounds, background),
                "{id} painted nothing"
            );
        }

        // The progress fill differs from the empty track to its right.
        let seek = bounds_of(&semantics, "seek").unwrap();
        let fill = pixel(
            &framebuffer,
            (seek.origin.x + seek.size.width * 0.2) as u32,
            (seek.origin.y + seek.size.height * 0.5) as u32,
        );
        let track = pixel(
            &framebuffer,
            (seek.origin.x + seek.size.width * 0.9) as u32,
            (seek.origin.y + seek.size.height * 0.5) as u32,
        );
        assert_ne!(fill, track, "progress fill");
        assert_ne!(track, background, "progress track");
    }

    #[test]
    fn finishing_a_track_advances_to_the_next_queue_entry_once() {
        let model = demo_model();
        let model_ref = model.borrow();
        assert_eq!(next_after_finish(&model_ref), None, "nothing finished yet");
        let playback = model_ref.playback.as_ref().unwrap();
        playback.finished.store(true, Ordering::Relaxed);
        assert_eq!(next_after_finish(&model_ref), Some(1));
        // The flag is consumed: reading again does not advance twice.
        assert_eq!(next_after_finish(&model_ref), None);
        drop(model_ref);

        // At the end of the queue there is nothing to advance to.
        let mut model_ref = model.borrow_mut();
        model_ref.current = Some(model_ref.queue.len() - 1);
        model_ref
            .playback
            .as_ref()
            .unwrap()
            .finished
            .store(true, Ordering::Relaxed);
        assert!(next_after_finish(&model_ref).is_none());
    }

    #[test]
    fn playlists_round_trip_and_reject_bad_names() {
        let playlists = vec![
            Playlist {
                name: "Chill\tmix".to_string(),
                rows: vec![Row {
                    title: "A\nsong".to_string(),
                    url: "u1".to_string(),
                    artist: "The Artist".to_string(),
                    duration: "2:10".to_string(),
                    album: "The EP".to_string(),
                }],
            },
            Playlist {
                name: "Empty".to_string(),
                rows: Vec::new(),
            },
        ];
        assert_eq!(decode_playlists(&encode_playlists(&playlists)), playlists);
        assert!(decode_playlists("").is_empty());
        assert!(
            decode_playlists("T\tonly-a-track").is_empty(),
            "tracks without a playlist header are dropped"
        );

        let model = demo_model();
        let mut model_ref = model.borrow_mut();
        assert!(create_playlist(&mut model_ref, "  ").is_none());
        assert!(
            create_playlist(&mut model_ref, "Chill mix").is_none(),
            "duplicate names are rejected"
        );
        assert_eq!(create_playlist(&mut model_ref, "Focus"), Some(1));
    }

    #[test]
    fn playlists_can_be_renamed_and_removed() {
        let model = demo_model();
        let mut model_ref = model.borrow_mut();
        assert_eq!(model_ref.playlists.len(), 1);

        assert!(!rename_playlist(&mut model_ref, 0, "   "), "empty name");
        assert!(rename_playlist(&mut model_ref, 0, "  Road trip  "));
        assert_eq!(model_ref.playlists[0].name, "Road trip");
        assert!(
            !rename_playlist(&mut model_ref, 0, "Road trip"),
            "unchanged"
        );

        model_ref.playlists.push(Playlist {
            name: "Other".to_string(),
            rows: Vec::new(),
        });
        assert!(!rename_playlist(&mut model_ref, 0, "Other"), "duplicate");
        assert!(!rename_playlist(&mut model_ref, 7, "Nope"), "missing index");

        assert!(remove_playlist(&mut model_ref, 0));
        assert_eq!(model_ref.playlists.len(), 1);
        assert!(!remove_playlist(&mut model_ref, 7));
    }

    #[test]
    fn tracks_can_be_removed_from_a_playlist() {
        let model = demo_model();
        let mut model_ref = model.borrow_mut();
        assert_eq!(model_ref.playlists[0].rows.len(), 2);
        assert!(remove_from_playlist(&mut model_ref, 0, 0));
        assert_eq!(model_ref.playlists[0].rows.len(), 1);
        assert!(!remove_from_playlist(&mut model_ref, 0, 5), "track index");
        assert!(
            !remove_from_playlist(&mut model_ref, 9, 0),
            "playlist index"
        );
    }

    #[test]
    fn tracks_group_by_artist_with_unknowns_between_by_name() {
        let rows = vec![
            Row {
                title: "A".into(),
                url: "u1".into(),
                artist: "Zed".into(),
                ..Row::default()
            },
            Row {
                title: "B".into(),
                url: "u2".into(),
                artist: String::new(),
                ..Row::default()
            },
            Row {
                title: "C".into(),
                url: "u3".into(),
                artist: "Zed".into(),
                ..Row::default()
            },
            Row {
                title: "D".into(),
                url: "u4".into(),
                artist: "Alpha".into(),
                ..Row::default()
            },
        ];
        let groups = grouped_by_artist(&rows);
        let names: Vec<&str> = groups.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["Alpha", "Unknown artist", "Zed"]);
        assert_eq!(groups[2].1.len(), 2);
        assert_eq!(groups[2].1[0].title, "A");
        assert_eq!(grouped_by_artist(&[]).len(), 0);
    }

    #[test]
    fn playlist_tracks_can_be_reordered() {
        let model = demo_model();
        let mut model_ref = model.borrow_mut();
        let first = model_ref.playlists[0].rows[0].title.clone();
        let second = model_ref.playlists[0].rows[1].title.clone();

        assert!(move_in_playlist(&mut model_ref, 0, 0, 1));
        assert_eq!(model_ref.playlists[0].rows[0].title, second);
        assert_eq!(model_ref.playlists[0].rows[1].title, first);

        assert!(!move_in_playlist(&mut model_ref, 0, 0, 5), "track index");
        assert!(!move_in_playlist(&mut model_ref, 9, 0, 1), "playlist index");
        assert!(!move_in_playlist(&mut model_ref, 0, 1, 1), "no-op move");
    }

    #[test]
    fn saving_the_current_track_creates_and_dedupes_the_saved_playlist() {
        let model = demo_model();
        let mut model_ref = model.borrow_mut();
        model_ref.playlists.clear();

        assert!(save_current_to_playlist(&mut model_ref));
        assert_eq!(model_ref.playlists[0].name, "Saved");
        assert_eq!(model_ref.playlists[0].rows.len(), 1);
        assert!(!save_current_to_playlist(&mut model_ref), "already saved");

        // With no current track nothing is saved.
        model_ref.current = None;
        assert!(!save_current_to_playlist(&mut model_ref));
    }

    #[test]
    fn playlists_can_be_reordered_while_tracking_open_and_target() {
        let model = demo_model();
        let mut model_ref = model.borrow_mut();
        model_ref.playlists.push(Playlist {
            name: "Second".to_string(),
            rows: Vec::new(),
        });
        model_ref.playlists.push(Playlist {
            name: "Third".to_string(),
            rows: Vec::new(),
        });
        model_ref.open_playlist = Some(2);
        model_ref.save_target = Some(0);

        assert!(move_playlist(&mut model_ref, 2, 0));
        assert_eq!(model_ref.playlists[0].name, "Third");
        assert_eq!(model_ref.open_playlist, Some(0), "open playlist follows");
        assert_eq!(model_ref.save_target, Some(1), "target follows");

        assert!(!move_playlist(&mut model_ref, 0, 0), "no-op");
        assert!(!move_playlist(&mut model_ref, 0, 9), "out of range");
    }

    #[test]
    fn saving_respects_the_selected_target_playlist() {
        let model = demo_model();
        let mut model_ref = model.borrow_mut();
        model_ref.playlists.push(Playlist {
            name: "Second".to_string(),
            rows: Vec::new(),
        });
        model_ref.save_target = Some(1);

        assert!(save_current_to_playlist(&mut model_ref));
        assert_eq!(model_ref.playlists[1].rows.len(), 1);
        assert!(
            model_ref.playlists[0].rows.len() == 2,
            "first playlist untouched"
        );

        // An out-of-range target falls back to the first playlist.
        model_ref.save_target = Some(9);
        model_ref.current = Some(2);
        assert!(save_current_to_playlist(&mut model_ref));
        assert_eq!(model_ref.playlists[0].rows.len(), 3);
    }

    #[test]
    fn now_playing_screen_renders_big_art_title_seek_and_transport() {
        let model = demo_model();
        model.borrow_mut().screen = Screen::NowPlaying;
        let (framebuffer, semantics) = render_with_semantics(&model);
        let background = Color::from_hex(0x0B0F19).to_rgba8();

        for id in ["now-art", "now-title", "now-seek", "now-transport"] {
            let bounds = bounds_of(&semantics, id).unwrap_or_else(|| panic!("{id} is missing"));
            assert!(
                painted(&framebuffer, bounds, background),
                "{id} painted nothing"
            );
        }
        // The full-screen art is bigger than the player-bar art.
        let big = bounds_of(&semantics, "now-art").unwrap();
        let small = bounds_of(&semantics, "player-art").unwrap();
        assert!(big.size.width > small.size.width);
    }

    #[test]
    fn session_state_round_trips_and_clamps() {
        let state = SessionState {
            volume: 0.35,
            current: Some(4),
        };
        assert_eq!(decode_state(&encode_state(&state)), state);

        // Out-of-range and non-finite volumes clamp; unknown keys are ignored.
        let decoded = decode_state("volume\t7.5\ncurrent\tx\nother\t1\n");
        assert_eq!(decoded.volume, 1.0);
        assert_eq!(decoded.current, None);
        let decoded = decode_state("volume\tNaN\n");
        assert_eq!(decoded.volume, 0.8);
        assert_eq!(decode_state(""), SessionState::default());
    }

    #[test]
    fn removing_queue_entries_tracks_the_current_track() {
        let model = demo_model();
        let mut model_ref = model.borrow_mut();
        let playback = model_ref.playback.clone().unwrap();
        let removed = model_ref.queue[0].title.clone();

        // Removing the playing track stops playback and clamps the index.
        assert!(remove_from_queue(&mut model_ref, 0));
        assert!(playback.stop.load(Ordering::Relaxed));
        assert!(model_ref.playback.is_none());
        assert_eq!(model_ref.current, Some(0));
        assert!(model_ref.queue.iter().all(|row| row.title != removed));

        // Removing before the current track shifts the index down.
        model_ref.current = Some(2);
        assert!(remove_from_queue(&mut model_ref, 0));
        assert_eq!(model_ref.current, Some(1));
        assert!(!remove_from_queue(&mut model_ref, 99));
    }

    #[test]
    fn moving_queue_entries_keeps_the_current_track() {
        let model = demo_model();
        let mut model_ref = model.borrow_mut();
        assert_eq!(model_ref.current, Some(0));
        let first_url = model_ref.queue[0].url.clone();

        // Move the current track down two spots.
        assert!(move_in_queue(&mut model_ref, 0, 2));
        assert_eq!(model_ref.current, Some(2));
        assert_eq!(model_ref.queue[2].url, first_url);

        // Moving an entry from below the current one to the top shifts current down.
        assert!(move_in_queue(&mut model_ref, 3, 0));
        assert_eq!(model_ref.current, Some(3));
        assert_eq!(model_ref.queue[3].url, first_url);

        // Out-of-range and no-op moves are ignored.
        assert!(!move_in_queue(&mut model_ref, 0, 100));
        assert!(!move_in_queue(&mut model_ref, 2, 2));
    }

    #[test]
    fn next_index_honors_shuffle_and_repeat() {
        assert_eq!(next_index(0, 3, false, false, 0), Some(1));
        assert_eq!(next_index(2, 3, false, false, 0), None);
        assert_eq!(next_index(2, 3, false, true, 0), Some(2));
        // Shuffle: the seed picks a track; landing on the current one advances instead.
        assert_eq!(next_index(1, 3, true, false, 3), Some(0));
        assert_eq!(next_index(1, 3, true, false, 5), Some(2));
        assert_eq!(next_index(1, 3, true, false, 4), Some(2));
        assert_eq!(next_index(0, 1, true, false, 0), None);
        assert_eq!(next_index(0, 0, true, true, 0), None);
    }

    #[test]
    fn space_toggles_playback_through_the_hotkey_widget() {
        let model = demo_model();
        let mut hotkeys = Hotkeys {
            model: Rc::clone(&model),
        };
        let paused = || {
            model
                .borrow()
                .playback
                .as_ref()
                .unwrap()
                .paused
                .load(Ordering::Relaxed)
        };
        let before = paused();
        let space = Event::Key(KeyEvent {
            key: " ".into(),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        });
        assert!(hotkeys.on_event(&space, Rect::ZERO));
        assert_ne!(paused(), before);
    }

    #[test]
    fn likes_toggle_and_round_trip_through_the_library_format() {
        let model = demo_model();
        let mut model_ref = model.borrow_mut();
        model_ref.likes.clear();
        let row = model_ref.queue[1].clone();
        assert!(!is_liked(&model_ref, &row.url));
        assert!(toggle_like(&mut model_ref, &row));
        assert!(is_liked(&model_ref, &row.url));
        assert!(!toggle_like(&mut model_ref, &row));
        assert!(!is_liked(&model_ref, &row.url));

        // Likes persist with the same escaped format as the library.
        model_ref.likes.push(row);
        let text = encode_library(&model_ref.likes);
        assert_eq!(decode_library(&text), model_ref.likes);
    }

    #[test]
    fn arrow_keys_request_relative_seeks() {
        let model = demo_model();
        let mut hotkeys = Hotkeys {
            model: Rc::clone(&model),
        };
        let playback = model.borrow().playback.clone().unwrap();
        assert_eq!(playback.seek_request_ms.load(Ordering::Relaxed), u64::MAX);

        let key = |name: &str| {
            Event::Key(KeyEvent {
                key: name.into(),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::default(),
            })
        };
        assert!(hotkeys.on_event(&key("ArrowRight"), Rect::ZERO));
        // Position is 84 s in the demo model; +5 s.
        assert_eq!(playback.seek_request_ms.load(Ordering::Relaxed), 89_000);
        assert!(hotkeys.on_event(&key("ArrowLeft"), Rect::ZERO));
        assert_eq!(playback.seek_request_ms.load(Ordering::Relaxed), 79_000);
    }

    #[test]
    fn space_does_not_toggle_playback_while_typing() {
        let model = demo_model();
        model.borrow_mut().screen = Screen::Search;
        let mut app = UiApp::new(build(Rc::clone(&model), None));
        app.render_frame(Size::new(960.0, 640.0));
        let playback = model.borrow().playback.clone().unwrap();
        let before = playback.paused.load(Ordering::Relaxed);
        let space = Event::Key(KeyEvent {
            key: " ".into(),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        });

        assert!(app.perform_action("query", SemanticAction::Focus));
        app.dispatch_event(&space);
        assert_eq!(
            playback.paused.load(Ordering::Relaxed),
            before,
            "typing a space must not toggle playback"
        );

        // With the text field no longer focused, the hotkey works.
        assert!(app.perform_action("seek", SemanticAction::Focus));
        app.dispatch_event(&space);
        assert_ne!(playback.paused.load(Ordering::Relaxed), before);
    }

    #[test]
    fn album_grouping_prefers_metadata_then_the_title() {
        let from_title = Row {
            title: "Song (Deluxe Edition)".into(),
            ..Row::default()
        };
        assert_eq!(album_of(&from_title), Some("Deluxe Edition".to_string()));
        let from_metadata = Row {
            title: "Song".into(),
            album: "Real Album".into(),
            ..Row::default()
        };
        assert_eq!(album_of(&from_metadata), Some("Real Album".to_string()));
        assert_eq!(
            album_of(&Row {
                title: "Plain".into(),
                ..Row::default()
            }),
            None
        );
        assert_eq!(
            album_of(&Row {
                title: "Broken (".into(),
                ..Row::default()
            }),
            None
        );
        assert_eq!(
            album_of(&Row {
                title: "Empty ()".into(),
                ..Row::default()
            }),
            None
        );
    }

    #[test]
    fn related_tracks_follow_the_album_or_the_artist() {
        let rows = vec![
            Row {
                title: "A".into(),
                url: "1".into(),
                artist: "X".into(),
                album: "One".into(),
                ..Row::default()
            },
            Row {
                title: "B".into(),
                url: "2".into(),
                artist: "Y".into(),
                album: "One".into(),
                ..Row::default()
            },
            Row {
                title: "C".into(),
                url: "3".into(),
                artist: "X".into(),
                ..Row::default()
            },
            Row {
                title: "D".into(),
                url: "4".into(),
                artist: "X".into(),
                ..Row::default()
            },
        ];
        // Same album when the current track has one.
        assert_eq!(
            related_tracks(&rows, 0)
                .iter()
                .map(|(index, _)| *index)
                .collect::<Vec<_>>(),
            vec![1]
        );
        // Otherwise, everything else by the same artist.
        assert_eq!(
            related_tracks(&rows, 2)
                .iter()
                .map(|(index, _)| *index)
                .collect::<Vec<_>>(),
            vec![0, 3]
        );
        assert!(related_tracks(&rows, 99).is_empty());
    }

    #[test]
    fn recent_queries_dedupe_cap_and_round_trip() {
        let model = demo_model();
        let mut model_ref = model.borrow_mut();
        model_ref.recent_queries.clear();

        remember_query(&mut model_ref, "  lofi  ");
        remember_query(&mut model_ref, "jazz");
        remember_query(&mut model_ref, "lofi");
        assert_eq!(
            model_ref.recent_queries,
            vec!["lofi".to_string(), "jazz".to_string()],
            "newest first, deduplicated and trimmed"
        );
        remember_query(&mut model_ref, "   ");
        assert_eq!(
            model_ref.recent_queries.len(),
            2,
            "blank queries are ignored"
        );

        for index in 0..10 {
            remember_query(&mut model_ref, &format!("query {index}"));
        }
        assert_eq!(model_ref.recent_queries.len(), 8);
        assert_eq!(model_ref.recent_queries[0], "query 9");

        let text = encode_recent(&["a\tb".to_string(), "plain".to_string()]);
        assert_eq!(
            decode_recent(&text),
            vec!["a\tb".to_string(), "plain".to_string()]
        );
        assert!(decode_recent("").is_empty());
    }

    #[test]
    fn rows_sort_by_artist_then_title_or_by_duration() {
        let rows = vec![
            Row {
                title: "b".into(),
                artist: "Zed".into(),
                duration: "5:00".into(),
                ..Row::default()
            },
            Row {
                title: "a".into(),
                artist: "zeta".into(),
                duration: "1:00".into(),
                ..Row::default()
            },
            Row {
                title: "c".into(),
                artist: "Alpha".into(),
                duration: String::new(),
                ..Row::default()
            },
        ];

        let by_artist = sorted_rows(&rows, SortMode::Artist);
        let titles: Vec<&str> = by_artist.iter().map(|row| row.title.as_str()).collect();
        assert_eq!(titles, ["c", "b", "a"], "case-insensitive artist order");

        let by_duration = sorted_rows(&rows, SortMode::Duration);
        let titles: Vec<&str> = by_duration.iter().map(|row| row.title.as_str()).collect();
        assert_eq!(titles, ["a", "b", "c"], "unknown duration last");

        assert_eq!(sorted_rows(&rows, SortMode::Relevance), rows);
        assert_eq!(SortMode::Relevance.next(), SortMode::Artist);
        assert_eq!(SortMode::Duration.next(), SortMode::Relevance);
    }

    #[test]
    fn durations_parse_back_from_display_text() {
        assert_eq!(duration_seconds("3:41"), Some(221));
        assert_eq!(duration_seconds("1:02:03"), Some(3723));
        assert_eq!(duration_seconds("0:59"), Some(59));
        assert_eq!(duration_seconds(""), None);
        assert_eq!(duration_seconds("abc"), None);
        assert_eq!(duration_seconds("1:2:3:4"), None);
    }

    #[test]
    fn the_short_filter_hides_long_results_and_keeps_unknowns() {
        let model = demo_model();
        {
            let mut model_ref = model.borrow_mut();
            model_ref.rows[0].duration = "12:00".to_string();
            model_ref.rows[1].duration = "3:00".to_string();
            model_ref.rows[2].duration = String::new();
            model_ref.filter_short = true;
        }
        let rows = model.borrow().display_rows();
        assert!(rows.iter().all(|row| row.duration != "12:00"));
        assert!(rows.iter().any(|row| row.duration == "3:00"));
        assert!(
            rows.iter().any(|row| row.duration.is_empty()),
            "unknown durations stay visible"
        );

        model.borrow_mut().filter_short = false;
        let model_ref = model.borrow();
        assert_eq!(model_ref.display_rows().len(), model_ref.rows.len());
    }

    #[test]
    fn playlist_totals_sum_known_durations() {
        let rows = vec![
            Row {
                duration: "3:00".into(),
                ..Row::default()
            },
            Row {
                duration: "1:30".into(),
                ..Row::default()
            },
            Row {
                duration: String::new(),
                ..Row::default()
            },
        ];
        assert_eq!(total_duration(&rows), "4:30");
        assert_eq!(total_duration(&[]), "");
        assert_eq!(
            total_duration(&[Row {
                duration: "n/a".into(),
                ..Row::default()
            }]),
            ""
        );
    }

    #[test]
    fn durations_format_as_minutes_or_hours() {
        assert_eq!(format_duration(221.0), "3:41");
        assert_eq!(format_duration(59.4), "0:59");
        assert_eq!(format_duration(59.6), "1:00");
        assert_eq!(format_duration(3671.0), "1:01:11");
        assert_eq!(format_duration(-3.0), "");
        assert_eq!(format_duration(f64::NAN), "");
    }

    #[test]
    fn grouping_orders_artists_and_puts_unknowns_last() {
        let rows = vec![
            Row {
                title: "a".into(),
                url: "1".into(),
                artist: "Zed".into(),
                ..Row::default()
            },
            Row {
                title: "b".into(),
                url: "2".into(),
                artist: String::new(),
                ..Row::default()
            },
            Row {
                title: "c".into(),
                url: "3".into(),
                artist: "Zed".into(),
                ..Row::default()
            },
            Row {
                title: "d".into(),
                url: "4".into(),
                artist: "Alpha".into(),
                ..Row::default()
            },
        ];
        let grouped = grouped_rows(&rows);
        let titles: Vec<&str> = grouped.iter().map(|row| row.title.as_str()).collect();
        assert_eq!(titles, ["d", "a", "c", "b"]);
        assert!(grouped_rows(&[]).is_empty());
    }

    #[test]
    fn library_round_trips_tricky_titles() {
        let rows = vec![
            Row {
                title: "Plain".to_string(),
                url: "https://a".to_string(),
                artist: "Artist\tOne".to_string(),
                duration: "3:41".to_string(),
                album: "First".to_string(),
            },
            Row {
                title: "Tab\there\nand newline \\ backslash".to_string(),
                url: "https://b?x=1".to_string(),
                artist: String::new(),
                duration: String::new(),
                album: String::new(),
            },
            Row {
                title: "αñ¿αñ«αñ╕αÑìαññαÑç ≡ƒÄº".to_string(),
                url: "https://c".to_string(),
                duration: "1:02:03".to_string(),
                album: "Second".to_string(),
                artist: "αñòαñ▓αñ╛αñòαñ╛αñ░".to_string(),
            },
        ];
        let text = encode_library(&rows);
        assert_eq!(text.lines().count(), 3);
        assert_eq!(decode_library(&text), rows);
        assert!(decode_library("").is_empty());
        // Malformed lines are skipped rather than panicking.
        assert!(decode_library("no-tab-here\n\tonly-title").is_empty());
    }

    #[test]
    fn a_search_row_adds_to_the_target_playlist_from_the_add_strip() {
        let model = demo_model();
        {
            let mut model_ref = model.borrow_mut();
            model_ref.screen = Screen::Search;
            model_ref.save_target = Some(0);
        }
        let before = model.borrow().playlists[0].rows.len();

        let mut app = UiApp::new(build(Rc::clone(&model), None));
        let frame = app.render_frame(Size::new(960.0, 640.0));
        let rows = bounds_of(&frame.semantic_root, "rows").expect("results list");
        // Row 3 (Golden Hour) is not in the playlist yet; click its add strip.
        let position = Point::new(rows.max_x() - 8.0, rows.origin.y + 6.0 + 30.0 * 3.0 + 15.0);
        assert!(app.dispatch_event(&Event::PointerDown(PointerEvent {
            id: 1,
            kind: PointerKind::Mouse,
            position,
            button: Some(PointerButton::Primary),
            modifiers: Modifiers::default(),
        })));

        let model_ref = model.borrow();
        assert_eq!(model_ref.playlists[0].rows.len(), before + 1);
        assert!(model_ref.playlists[0]
            .rows
            .iter()
            .any(|row| row.title == "Golden Hour"));
    }

    #[test]
    fn rows_with_art_paint_an_image() {
        let model = demo_model();
        {
            let mut model_ref = model.borrow_mut();
            // Isolate row artwork from the player bar's art slot.
            model_ref.art = None;
            model_ref.screen = Screen::Queue;
        }

        let mut app = UiApp::new(build(Rc::clone(&model), None));
        let before = app.render_frame(Size::new(960.0, 640.0));
        assert!(
            !before
                .display_list
                .commands()
                .iter()
                .any(|command| matches!(command, DrawCommand::DrawImage { .. })),
            "no artwork yet"
        );

        let url = model.borrow().queue[0].url.clone();
        model.borrow_mut().art_by_id.insert(url, sample_art(48));
        let after = app.render_frame(Size::new(960.0, 640.0));
        assert!(
            after
                .display_list
                .commands()
                .iter()
                .any(|command| matches!(command, DrawCommand::DrawImage { .. })),
            "decoded artwork is painted in the row"
        );
    }

    #[test]
    fn the_library_lists_likes_and_queues_them() {
        let model = demo_model();
        let liked = Row {
            title: "Only Liked".to_string(),
            url: "https://liked".to_string(),
            ..Row::default()
        };
        {
            let mut model_ref = model.borrow_mut();
            model_ref.likes.push(liked);
            model_ref.screen = Screen::Library;
        }

        let mut app = UiApp::new(build(Rc::clone(&model), None));
        let frame = app.render_frame(Size::new(960.0, 640.0));
        let bounds = bounds_of(&frame.semantic_root, "liked-row").expect("liked row");
        let position = Point::new(bounds.min_x() + 10.0, bounds.min_y() + 10.0);
        let pointer = PointerEvent {
            id: 2,
            kind: PointerKind::Mouse,
            position,
            button: Some(PointerButton::Primary),
            modifiers: Modifiers::default(),
        };
        app.dispatch_event(&Event::PointerDown(pointer));
        app.dispatch_event(&Event::PointerUp(pointer));

        // Clicking the Liked row enqueues the liked tracks.
        assert!(model
            .borrow()
            .queue
            .iter()
            .any(|row| row.title == "Only Liked"));
    }

    #[test]
    fn opening_an_artist_lists_their_tracks() {
        let model = demo_model();
        {
            let mut model_ref = model.borrow_mut();
            model_ref.screen = Screen::Artists;
            model_ref.open_artist = Some("Neon Harbor".to_string());
        }
        let (framebuffer, semantics) = render_with_semantics(&model);
        let background = Color::from_hex(0x0B0F19).to_rgba8();

        // The demo library has two Neon Harbor tracks.
        let first = bounds_of(&semantics, "artist-track-0").expect("first artist track");
        assert!(painted(&framebuffer, first, background));
        assert!(bounds_of(&semantics, "artist-track-1").is_some());
        assert!(bounds_of(&semantics, "artist-track-2").is_none());

        // Clicking an artist row opens it instead of playing it.
        let row = bounds_of(&semantics, "artist-0").expect("first artist");
        let position = Point::new(row.min_x() + 5.0, row.min_y() + 5.0);
        let mut app = UiApp::new(build(Rc::clone(&model), None));
        app.render_frame(Size::new(960.0, 640.0));
        app.dispatch_event(&Event::PointerDown(PointerEvent {
            id: 3,
            kind: PointerKind::Mouse,
            position,
            button: Some(PointerButton::Primary),
            modifiers: Modifiers::default(),
        }));
        // Artists are sorted: Aria Vale is first.
        assert_eq!(model.borrow().open_artist.as_deref(), Some("Aria Vale"));
    }

    #[test]
    fn every_screen_renders_distinct_content() {
        let mut frames = Vec::new();
        for screen in Screen::ALL {
            let model = demo_model();
            model.borrow_mut().screen = screen;
            frames.push(render_app(&model));
        }
        // The content region differs between any two screens.
        let content_differs = |left: &Framebuffer, right: &Framebuffer| {
            (190..940).step_by(5).any(|x| {
                (48..530)
                    .step_by(5)
                    .any(|y| left.pixel(x, y) != right.pixel(x, y))
            })
        };
        for left in 0..frames.len() {
            for right in (left + 1)..frames.len() {
                assert!(
                    content_differs(&frames[left], &frames[right]),
                    "screens {} and {} render the same content",
                    Screen::ALL[left].label(),
                    Screen::ALL[right].label()
                );
            }
        }
    }
}

#[cfg(test)]
mod queue_tests {
    use super::*;
    use rih_core::{Modifiers, PointerButton, PointerKind};

    fn pointer(x: f32, y: f32, button: Option<PointerButton>) -> rih_core::PointerEvent {
        rih_core::PointerEvent {
            id: 7,
            kind: PointerKind::Mouse,
            position: Point::new(x, y),
            button,
            modifiers: Modifiers::default(),
        }
    }

    const BOUNDS: Rect = Rect {
        origin: Point { x: 0.0, y: 0.0 },
        size: rih_core::Size {
            width: 400.0,
            height: 312.0,
        },
    };

    #[test]
    fn dragging_a_queue_row_reorders_it_and_keeps_the_current_track() {
        let model = demo_model();
        let mut list = TrackList::queue(Rc::clone(&model), None);

        // Grab row 1 and drag it two rows down.
        assert!(list.on_event(
            &Event::PointerDown(pointer(20.0, 60.0, Some(PointerButton::Primary))),
            BOUNDS
        ));
        assert!(list.on_event(
            &Event::PointerMove(pointer(20.0, 60.0 + TRACK_ROW * 2.0, None)),
            BOUNDS
        ));
        assert!(list.on_event(
            &Event::PointerUp(pointer(
                20.0,
                60.0 + TRACK_ROW * 2.0,
                Some(PointerButton::Primary)
            )),
            BOUNDS
        ));

        let model_ref = model.borrow();
        assert_eq!(
            model_ref.queue[3].title, "Paper Planes",
            "row 1 moved to index 3"
        );
        // The current track still points at the same song.
        assert_eq!(
            model_ref.queue[model_ref.current.unwrap()].title,
            "Midnight Drive"
        );
    }

    #[test]
    fn a_click_without_movement_does_not_reorder() {
        let model = demo_model();
        let mut list = TrackList::queue(Rc::clone(&model), None);
        let order: Vec<String> = model
            .borrow()
            .queue
            .iter()
            .map(|row| row.title.clone())
            .collect();

        assert!(list.on_event(
            &Event::PointerDown(pointer(20.0, 60.0, Some(PointerButton::Primary))),
            BOUNDS
        ));
        assert!(list.on_event(
            &Event::PointerUp(pointer(20.0, 62.0, Some(PointerButton::Primary))),
            BOUNDS
        ));

        let after: Vec<String> = model
            .borrow()
            .queue
            .iter()
            .map(|row| row.title.clone())
            .collect();
        assert_eq!(order, after);
    }

    #[test]
    fn dragging_a_playlist_track_reorders_it() {
        let model = demo_model();
        let mut list = TrackList::playlist(Rc::clone(&model), None, 0);
        let bounds = Rect::new(0.0, 0.0, 400.0, 104.0);
        let first = model.borrow().playlists[0].rows[0].title.clone();
        let second = model.borrow().playlists[0].rows[1].title.clone();

        assert!(list.on_event(
            &Event::PointerDown(pointer(20.0, 10.0, Some(PointerButton::Primary))),
            bounds
        ));
        assert!(list.on_event(
            &Event::PointerMove(pointer(20.0, 10.0 + TRACK_ROW, None)),
            bounds
        ));
        assert!(list.on_event(
            &Event::PointerUp(pointer(
                20.0,
                10.0 + TRACK_ROW,
                Some(PointerButton::Primary)
            )),
            bounds
        ));

        let model_ref = model.borrow();
        assert_eq!(model_ref.playlists[0].rows[0].title, second);
        assert_eq!(model_ref.playlists[0].rows[1].title, first);
    }

    #[test]
    fn a_queue_row_adds_to_the_target_playlist_from_the_add_strip() {
        let model = demo_model();
        model.borrow_mut().save_target = Some(0);
        let before = model.borrow().playlists[0].rows.len();
        let mut list = TrackList::queue(Rc::clone(&model), None);
        let bounds = Rect::new(0.0, 0.0, 400.0, 312.0);
        let y = TRACK_ROW * 3.0 + 10.0;

        assert!(list.on_event(
            &Event::PointerDown(pointer(390.0, y, Some(PointerButton::Primary))),
            bounds
        ));
        assert!(list.on_event(
            &Event::PointerUp(pointer(390.0, y, Some(PointerButton::Primary))),
            bounds
        ));
        assert_eq!(model.borrow().playlists[0].rows.len(), before + 1);
        assert!(model.borrow().playlists[0]
            .rows
            .iter()
            .any(|row| row.title == "Golden Hour"));
        assert_eq!(model.borrow().status, "added to Chill mix");

        // Without a target the strip explains why nothing happened.
        model.borrow_mut().save_target = None;
        assert!(list.on_event(
            &Event::PointerDown(pointer(390.0, y, Some(PointerButton::Primary))),
            bounds
        ));
        assert!(list.on_event(
            &Event::PointerUp(pointer(390.0, y, Some(PointerButton::Primary))),
            bounds
        ));
        assert_eq!(model.borrow().status, "choose a playlist first");
    }

    #[test]
    fn clicking_the_remove_zone_drops_a_playlist_track() {
        let model = demo_model();
        let mut list = TrackList::playlist(Rc::clone(&model), None, 0);
        let bounds = Rect::new(0.0, 0.0, 400.0, 104.0);
        assert_eq!(model.borrow().playlists[0].rows.len(), 2);

        // A click without movement in the rightmost strip removes the track.
        assert!(list.on_event(
            &Event::PointerDown(pointer(390.0, 10.0, Some(PointerButton::Primary))),
            bounds
        ));
        assert!(list.on_event(
            &Event::PointerUp(pointer(390.0, 10.0, Some(PointerButton::Primary))),
            bounds
        ));
        assert_eq!(model.borrow().playlists[0].rows.len(), 1);
    }

    #[test]
    fn pointer_outside_the_list_starts_no_drag() {
        let model = demo_model();
        let mut list = TrackList::queue(Rc::clone(&model), None);
        assert!(!list.on_event(
            &Event::PointerDown(pointer(20.0, 500.0, Some(PointerButton::Primary))),
            BOUNDS
        ));
    }
}
