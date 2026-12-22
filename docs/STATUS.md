# RIH — session state

> The only file a new session reads first. Keep it ≤50 lines.
> One fact per line, only facts with a commit, a run or a command behind them.

**Updated:** 2026-12-22 · **Branch:** `main` · **HEAD:** `7aa171d` · **Tree:** clean

## Where we are

- **L0–L5 audited and merged.** Each has a contract doc in `docs/layers/`.
- **CLI works:** `rih new` scaffolds a project that compiles; `rih run` launches it;
  `rih run --watch` restarts on save. Orphans fixed via Windows Job Object.
- **Async wake path** merged: `WakeHandle` + `run_with_wake`, no runtime dependency.
- **Engine gate closed** (the three primitives `docs/PLAN.md` named): frame tick
  runner (`abd5533`), `DrawImage` (`8e455d0`), `Scrollable` (`8373c4f`).
- Music app: scrollable results, album art decoded from the yt-dlp thumbnail with
  ffmpeg, click and arrow-key seek (`7def22e` and after).

## Verified on Windows (not just claimed)

- Full gate green: fmt, clippy `-D warnings`, 208 workspace tests, wasm check,
  desktop smoke (`native_runtime_smoke` exits 0).
- `cargo check -p rih-web --target wasm32-unknown-unknown --example web_demo` passes.
- `ytdlp_app --headless` renders 7 real search results into `docs/ytdlp-app.png`.

## Known red / stale

- GitHub Actions has failed on every push since at least 2026-12-13: all jobs
  fail in 3-8 s with zero steps run and no runner assigned (account-level
  quota/billing/runner issue, not code - run `51063717615`). Local gate is green.
- `cargo test -p rih --example hero` fails on this machine: committed `docs/hero.png`
  is stale against the current rasterizer/system fonts. Pre-existing, not from
  today's work.
- Browser smoke tests need ChromeDriver and wasm-bindgen-cli; not run here.
- Seek is implemented but not yet heard on real audio.

## Next four turns (order matters)

- A11 Tokens + motion: spacing/type/colour/radius/elevation; hover/press; springs
  and easings; 150–250 ms transitions.
- A12 20 primitives on top of tokens; each < 200 lines, public API only.
- A13 Template upgrade: two screens, a form, a list, real type.
- Music app: prefetch the next track, cancel button that reaps yt-dlp.

## Budget

- Sandbox: `CARGO_TARGET_DIR=/tmp/rih-target` — never inside the repo.
- Keep the workspace under **8,000 files / 60 MB**.

## Blocked

- Multi-language UI bindings: **rejected** — see `docs/POSITIONING.md`.
- `wgpu` backend and mobile shells: after desktop alpha.
