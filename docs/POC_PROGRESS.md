# POC progress

Updated by hand, one line per merged commit that proves something.
A checkbox is ticked only when the app does it, not when the engine compiles.

**Overall:** `[###-----------------------] 15%`

| # | Requirement | State | Proof |
|---|---|---|---|
| 1 | `cargo run -p rih-music` opens a window | not started | - |
| 2 | Search shows results in < 3 s without blocking | not started | - |
| 3 | Play starts audio; progress bar advances | not started | - |
| 4 | Seek by click and by arrow key | not started | - |
| 5 | Cancel leaves no `yt-dlp` process | not started | - |
| 6 | Album art clips correctly inside a rounded rect | not started | - |
| 7 | Keyboard-only operation, semantic names everywhere | not started | - |
| 8 | Idle CPU < 2 % playing, < 1 % paused | not started | - |
| 9 | Committed headless snapshot of now-playing | **preview done** | ca92743 docs/music-preview.png, 54 commands |
| 10 | This file lists every step with its commit | in progress | - |

## Engine prerequisites

| Requirement | State | Proof |
|---|---|---|
| Real typography (A10a) | **done** | 53c3586 system shaper default; 39 runs shaped; cache 187 hits / 193 misses |
| Design tokens + motion (A11) | not started | - |
| `DrawImage` display-list command | not started | - |
| `rih::process` (spawn/stream/cancel) | not started | - |
| Frame tick / animation clock | not started | - |
| Scrolling list | not started | - |
| Audio output crate | not started | - |

## Already done today (55 commits)

- L0-L5 layer audits with contract docs; 11 real bugs fixed with regression tests.
- `rih new`, `rih run`, `rih run --watch`, `rih doctor`, `rih render --snapshot`.
- `WakeHandle` async path; orphan-proof process containment (verified on Windows).
- Deterministic PNG snapshots (two runs byte-identical, 480x320).
- CI: cache on all jobs, `rih new` end-to-end on Linux and Windows, benchmark gate.
