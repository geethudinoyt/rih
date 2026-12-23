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
- Music app: multi-screen shell (Home/Search/Library/Queue), scrollable results,
  album art decoded from the yt-dlp thumbnail with ffmpeg, click and arrow-key seek,
  cancelable downloads, prefetch (`7def22e`, later commits).

## Verified on Windows (not just claimed)

- Full gate green: fmt, clippy `-D warnings`, 252 workspace tests, wasm check,
  desktop smoke (`native_runtime_smoke` exits 0).
- `cargo check -p rih-web --target wasm32-unknown-unknown --example web_demo` passes.
- 23 wasm browser tests pass in headless Chrome (ChromeDriver 159, wasm-bindgen-cli 0.2.130).
- `ytdlp_app --headless` renders real search results into `docs/ytdlp-app.png`.
- Renderer baseline gate passes on this machine: 5.553 ms/frame vs 8.992 baseline
  (`docs/PERFORMANCE_BASELINE.md`).
- `rih-cli` MSI builds with cargo-wix + WiX 3.14; extracted `rih.exe` runs
  (`docs/PACKAGING.md`).

## Known red / stale

- The repository is public and Actions now runs. Run `51275168780`: 8 of 9 jobs
  pass (including the Linux X11 input smoke, the macOS runtime smoke, both
  browser suites and the benchmark gate). Only `check-and-test` fails, and only
  because the Ubuntu runner lacks ALSA dev headers for the audio example
  (`alsa-sys` build script): adding `sudo apt-get install -y libasound2-dev` to
  that job's workflow (or granting `workflow` scope) fixes it.
- Screen-reader acceptance, manual macOS/Linux runtime checks and multi-monitor
  DPI changes have not been run; they need hardware or people beyond this machine.
- Seek is implemented and its skip mechanism is verified, but it was not heard
  on real audio, and playing CPU is unmeasured.

## Next four turns (order matters)

- Grow `rih-gpu` toward the fast path the budgets need: text glyphs, gradients,
  translucent layers, then a wgpu desktop presenter.
- Manual screen-reader acceptance for the AccessKit bridge (NVDA on Windows).
- Verify seek on real audio; measure playing CPU.
- Studio: geometry editing on a schema-v2 design node.

## Budget

- Sandbox: `CARGO_TARGET_DIR=/tmp/rih-target` — never inside the repo.
- Keep the workspace under **8,000 files / 60 MB**.

## Blocked

- Multi-language UI bindings: **rejected** — see `docs/POSITIONING.md`.
- `wgpu` backend and mobile shells: after desktop alpha.
