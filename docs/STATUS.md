# RIH — session state

> The only file a new session reads first. Keep it ≤50 lines.
> One fact per line, only facts with a commit, a run or a command behind them.

**Updated:** 2026-12-13 · **Branch:** `main` · **HEAD:** `764a75f` · **Tree:** clean

## Where we are

- **L0–L5 audited and merged.** Each has a contract doc in `docs/layers/`.
- **CLI works:** `rih new` scaffolds a project that compiles; `rih run` launches it;
  `rih run --watch` restarts on save. Orphans fixed via Windows Job Object.
- **Async wake path** merged: `WakeHandle` + `run_with_wake`, no runtime dependency.
- Unattended queue (U1–U8) runs via the arena autopilot; reviewed turns are separate.

## Verified on Windows (not just claimed)

- `rih new demo --dir X` → `X/demo`, and the project passes `cargo check`.
- `rih run --path X/demo` → `demo.exe` starts.
- Hard-kill `rih.exe` → `demo after hard kill: 0`. No orphan.
- Full gate green on every merge: fmt, clippy `-D warnings`, tests, wasm check.

## Next four turns (order matters)

- **A10 Typography**: system font, glyph rasterize, glyph cache, `cosmic-text` on.
  Acceptance: starter app in real sans at 3 sizes; no pixelation; typing a char
  damages only its line box, not the window; glyph atlas growth never forces a
  full repaint.
- **A11 Tokens + motion**: spacing/type/colour/radius/elevation; hover/press;
  springs + easings; 150–250 ms transitions.
- **A12 20 primitives** on top of tokens; each < 200 lines, public API only.
- **A13 Template upgrade**: two screens, a form, a list, real type.

Prerequisite: **U4 `rih render --snapshot`** must land first — A10 is verified by
headless pixels, not by eyeballing a window.

## Budget

- Sandbox: `CARGO_TARGET_DIR=/tmp/rih-target` — never inside the repo.
- Keep the workspace under **8,000 files / 60 MB**.

## Blocked

- Multi-language UI bindings: **rejected** — see `docs/POSITIONING.md`.
- `wgpu` backend and mobile shells: after desktop alpha.
