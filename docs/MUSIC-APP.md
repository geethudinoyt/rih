# RIH Music - status

A desktop music app built only with RIH, driving the Python tool `yt-dlp` as a
subprocess. Release binary is single-file with no runtime.

```
cargo build --release -p rih --example ytdlp_app
# target\release\examples\ytdlp_app.exe
```

## What it does

- **Five screens** (sidebar): Home, Search, Library, Artists, Queue, plus a
  full-screen Now Playing opened from the album art.
- **Search**: query field with debounced search-as-you-type, result rows with
  artist, duration and add-to-playlist strip; grouping by artist, a ≤ 10 min
  filter, sorting by relevance/artist/duration, and persisted recent searches.
- **Playback**: player bar with album art, title/artist/time, click-and-drag
  seek, previous/pause/next, shuffle, repeat, volume, like, and save-to-playlist.
  Tracks auto-advance through the queue when they finish.
- **Library**: named playlists (create, rename, remove, reorder, per-track
  reorder/removal) and the saved-tracks list with drag-reorder.
- **Artists**: the library grouped by uploader; click a group to play it.
- **Queue**: drag-reorder, Delete to remove, Ctrl+arrow from the keyboard, add to
  a playlist.
- **Persistence** in `%APPDATA%\rih-music`: library, playlists, likes, recent
  searches, volume and the last track.
- Styling from `Tokens`; scrolling, auto sizing and percentages from
  `rih-layout`; presentation through the wgpu presenter with a software fallback.

## Commands

| Command | What it does |
|---|---|
| `ytdlp_app.exe` | The window |
| `ytdlp_app.exe --search "query"` | Prints results with URLs, no window |
| `ytdlp_app.exe --play "query" 6` | Downloads the first result and plays 6 s |
| `ytdlp_app.exe --headless out.png [--query Q] [--art URL] [--demo] [--screen S]` | Renders one screen to a PNG; `--demo` is offline and deterministic |
| `ytdlp_app.exe --cancel-test` | Cancels a real download; fails if any process survives |
| `ytdlp_app.exe --cache-test` | Downloads twice; fails unless the second call is a cache hit |
| `ytdlp_app.exe --seek-test` | Checks the seek/skip mechanism without audio output |

Committed snapshots: `docs/music-home.png`, `music-search.png`, `music-library.png`,
`music-artists.png`, `music-queue.png`, `music-now.png`, and `ytdlp-app.png`.

## Verified working (Windows, 2026-12-23)

- Search through yt-dlp, rendered with real system typography.
- Background threads for search/download/audio; results arrive through `WakeHandle`.
- Album art decoded from the yt-dlp thumbnail with ffmpeg and drawn by `DrawImage`.
- Cancel kills the whole `yt-dlp`/`ffmpeg` tree (0 processes left).
- The cache only holds complete files; a prefetched track plays from cache instantly.
- Seek rebuilds the source and skips; the remaining duration moves by the target.
- 37 app tests: screen rendering, semantic probes, drag/reorder, filters, playlist
  and session persistence round trips.

## Known broken / unverified

| Item | State | Cause |
|---|---|---|
| Playback heard on real audio | **unverified - needs a listener** | the app runs and positions advance, but only a person can judge the sound |
| Playing CPU | unmeasured | idle window measures 0.000 % of one core |
| HTTP 403 on retry | intermittent | YouTube rate-limits rapid repeated downloads from one IP |

## Rules this app follows

- Python never enters the process; `yt-dlp` is Tier 3 in `docs/HOST.md`.
- The frame loop never blocks on a subprocess or on audio.
- Every string goes through `rih-text`; every pixel through `rih-render`.
- No dependency is added to any L0-L4 crate; `rodio` is an app-level dev
  dependency of the example only.
