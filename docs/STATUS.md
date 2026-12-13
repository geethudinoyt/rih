# RIH — session state

> The only file a new session reads first. Keep it ≤40 lines.
> One fact per line, only facts with a commit, a run or a command behind them.

**Updated:** 2026-12-13 · **Branch:** `main` · **HEAD:** `732960e` · **Tree:** clean

## Where we are

- **M0 done** except two human-only steps: rotate the push token, protect `main`.
- GitHub is the only source of truth. `main` now carries the 149 commits that were
  stranded on `feat/rih-text-validated-shaper`.
- CI green on `b40c0e2`: check-and-test, both browser smokes, native-desktop-smoke,
  desktop matrix ×2 (run `49017653380`).
- Local gate green on Windows / rustc 1.100.1: `fmt`, `clippy -D warnings`,
  `test --workspace`, wasm check.

## Baseline (measured 2026-12-13)

- 9 crates · 36 `.rs` files · **19,183 lines** · 153 unit tests + 25 wasm tests.
- `rih-render` 5,760 (30%) · `rih-web` 3,506 · `rih-widgets` 3,232 ·
  `rih-text` 1,731 · `rih-desktop` 1,225 · `rih` 1,222 · `rih-layout` 1,197 ·
  `rih-studio` 949 · `rih-core` **361** (thinnest; everything depends on it).
- 5 benchmark suites · 5 CI jobs · 8 docs.

## Next item

- **M1**: delete stale branches (`fix/rih-text-clippy`), add dependency caching to
  CI, and record which browser regression was observed live vs. only compiled.
- Verify with: a green CI run on `main` and `git rev-list --count main..origin/main` → 0

## Budget

- Sandbox: `CARGO_TARGET_DIR=/tmp/rih-target` — never inside the repo.
  `.gitignore` hides `target/` from git, but the chat quota still counts it.
- Keep the workspace under **8,000 files / 60 MB**.

## Blocked

- Push-token rotation and `main` branch protection: GitHub UI, human action.
