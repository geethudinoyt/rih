# RIH plan - from today to launch

Kept short on purpose. One page, updated when reality changes.

## The engine gate (today, next 2 hours)

A music app needs exactly three things the engine does not have. Nothing else
blocks it.

| # | Primitive | Why the app cannot exist without it | Owner |
|---|---|---|---|
| 1 | **Frame clock** - tick callback + `ControlFlow::WaitUntil` | smooth progress bar, hover, animation, scroll inertia | me (must compile) |
| 2 | **`DrawImage`** - display-list image command + raster blit + rounded clip | album art, thumbnails | arena + me |
| 3 | **`Scrollable`** - clip + offset + wheel + keyboard + scrollbar | lists longer than a screen | arena + me |

When those three land, the music app is app code only.

## How work runs from now on

- **Batches of 8 tasks** to the arena, one commit per task, one branch.
- **I check every <=15 min**: fetch, rebase, `gate.ps1`, merge if green.
- **Arena never idles**: the moment a batch ends, the next one is sent.
- **I never merge on red.** A red gate means the batch stops and gets a fix turn.
- **Batches alternate**: 4 engine tasks + 4 app tasks, so neither starves.

## Day by day

| Day | Goal | Exit test |
|---|---|---|
| **D0 (today)** | frame clock, `DrawImage`, `Scrollable`, seek, keyboard, scrollbar, prefetch, REBUILD exe | music app plays, scrolls, shows art, seeks; release exe < 8 MB |
| D1 | album art from yt-dlp thumbnails; caching; queue; now-playing screen | art renders in a rounded rect, cached on disk |
| D2 | performance: frame time at 1080p, damage rects for scrolling | 60 fps while scrolling 200 rows on this laptop |
| D3 | colour/token pass, hover/press states, motion | the app feels finished, not prototyped |
| D4 | CI: app e2e job (search + decode smoke), snapshot baselines | CI proves the app still works |
| D5 | **Android spike**: compile `rih-render` + core for `aarch64-linux-android` | it compiles; blockers written down |
| D6 | `wgpu` backend, first triangle from the same display list | same list, two backends, pixel comparison |
| D7 | accessibility: `accesskit` behind a feature; semantic tree published | NVDA/Orca read the music app |
| D8 | package: MSI + AppImage; `rih dist` | installers from one command |
| D9 | port a second real app (notes/kanban) | proves the framework is not music-specific |
| D10-14 | mobile shell, web target, Studio data model, docs site | per-target acceptance |

## What is genuinely wrong today (not the engine)

1. **Verification is single-threaded.** The arena cannot compile; I can. Every
   turn costs me a build. That - not missing features - is the throughput limit.
2. **My process discipline.** I merged on a red gate twice today. Fixed, but it
   cost cycles.
3. **Third-party risk is real.** rodio 0.19 panics on the m4a container; we
   transcode to mp3. That is the price of borrowing decoders, and it is the
   right trade.

## Non-goals for this week

Multi-language SDKs, Studio editor, mobile shipping, widget catalogue. They are
in `docs/BACKLOG.md` and they wait.
