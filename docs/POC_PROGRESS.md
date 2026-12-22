# POC progress

Updated by hand, one line per merged commit that proves something.
A checkbox is ticked only when the app does it, not when the engine compiles.

**Overall:** `[##########--------------] 45%`

| # | Requirement | State | Proof |
|---|---|---|---|
| 1 | `cargo run -p rih-music` opens a window | **done** | window + native runtime smoke exit 0 |
| 2 | Search shows results in < 3 s without blocking | **done** | worker thread + `WakeHandle`; results render in `docs/ytdlp-app.png` |
| 3 | Play starts audio; progress bar advances | **done** | d176773 mp3 playback via ffmpeg; positions advance |
| 4 | Seek by click and by arrow key | **mechanism verified, not heard** | click/drag/arrows queue a seek; `--seek-test` shows the remaining duration drops by the target (rodio 0.19 cannot seek in place, so the source is rebuilt and skipped) |
| 5 | Cancel leaves no `yt-dlp` process | **done** | `--cancel-test`: real download canceled; `tasklist` shows 0 leftover yt-dlp/ffmpeg |
| 6 | Album art clips correctly inside a rounded rect | **done** | real yt-dlp thumbnail decoded by ffmpeg, drawn by `DrawImage` inside a rounded clip (verified 2026-12-22) |
| 7 | Keyboard-only operation, semantic names everywhere | partial | tab focus, list arrow-selection + Enter, focus-follows-content, seek arrows; no full keyboard pass recorded |
| 8 | Idle CPU < 2 % playing, < 1 % paused | partial | idle window measured 0.000 % of one core (2026-12-22); playing not measured |
| 9 | Committed headless snapshot of now-playing | **done** | `docs/ytdlp-app.png` from `ytdlp_app --headless`: art, list, player |
| 10 | This file lists every step with its commit | in progress | - |

## Engine prerequisites

| Requirement | State | Proof |
|---|---|---|
| Real typography (A10a) | **done** | 53c3586 system shaper default; 39 runs shaped; cache 187 hits / 193 misses |
| Design tokens + motion (A11) | **done** | `Tokens` theme; `Easing`/`Spring`; `Widget::on_tick` + `UiApp::tick`; tick loop idles when settled |
| `DrawImage` display-list command | **done** | 8e455d0 `Arc<Image>` blit, bilinear, rounded clip, layers, 9 tests |
| `rih::process` (spawn/stream/cancel) | not started | app drives `yt-dlp` itself |
| Frame tick / animation clock | **done** | abd5533 periodic frame tick runner |
| Scrolling list | **done** | 8373c4f `Scrollable`: clip, offset-aware paint/hit-test/focus/IME/semantics, wheel, keys, scrollbar drag |
| Audio output crate | **done** | d176773 rodio playback in the example |

## Already done (proof above)

- L0-L5 layer audits with contract docs; 11 real bugs fixed with regression tests.
- `rih new`, `rih run`, `rih run --watch`, `rih doctor`, `rih render --snapshot`.
- `WakeHandle` async path; orphan-proof process containment (verified on Windows).
- Deterministic PNG snapshots (two runs byte-identical, 480x320).
- Music app: search, download, play, progress, scrollable list, album art, seek.
- Prefetch: the next result downloads while the current plays; the cache only
  holds complete files, so a prefetched track plays instantly (`--cache-test`).
- CI: cache on all jobs, `rih new` end-to-end on Linux and Windows, benchmark gate.
