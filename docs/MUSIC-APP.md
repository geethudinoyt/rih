# RIH Music - status

A desktop music app built only with RIH, driving the Python tool `yt-dlp` as a
subprocess. Release binary is single-file with no runtime.

```
cargo build --release -p rih --example ytdlp_app
# target\release\examples\ytdlp_app.exe
```

## UI

- Sidebar navigation with four screens: **Home** (now playing + up next),
  **Search**, **Library** and **Queue**.
  Screens rebuild through `Dynamic`; lists rebuild on their own revision so the
  search field keeps its text while results arrive.
- Player bar: album art, title and time, click/drag seek bar, previous/pause/next,
  volume slider.
- Styling comes from `Tokens`; layout uses auto sizing, percentages and scrolling.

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
`music-queue.png`, and `ytdlp-app.png`.

## Verified working (Windows, 2026-12-22)

- Search through yt-dlp, results rendered with real system typography.
- Background threads for search/download/audio; results arrive through `WakeHandle`.
- Album art decoded from the yt-dlp thumbnail with ffmpeg and drawn by `DrawImage`.
- Cancel kills the whole `yt-dlp`/`ffmpeg` tree (0 processes left).
- Cache only holds complete files; a prefetched track plays from cache instantly.
- Seek rebuilds the source and skips; the remaining duration moves by the target.
- Multi-screen shell renders all four screens; region-probe tests keep them distinct.

## Known broken / unverified

| Item | State | Cause |
|---|---|---|
| Seek heard on real audio | unverified | needs a listener; mechanism is tested |
| Playing CPU | unmeasured | idle window measures 0.000 % of one core |
| Persistent library | not implemented | the queue is in-memory only |
| HTTP 403 on retry | intermittent | YouTube rate-limits rapid repeated downloads from one IP |

## Rules this app follows

- Python never enters the process; `yt-dlp` is Tier 3 in `docs/HOST.md`.
- The frame loop never blocks on a subprocess or on audio.
- Every string goes through `rih-text`; every pixel through `rih-render`.
- No dependency is added to any L0-L4 crate; `rodio` is an app-level dev
  dependency of the example only.
