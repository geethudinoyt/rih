# RIH — session state

> The only file a new session reads first. Keep it ≤40 lines.
> One fact per line, only facts with a commit, a run or a command behind them.

**Updated:** 2026-12-13 · **Branch:** `chore/m0-github-truth` · **Base:** `b40c0e2`

## Where we are

- Milestone **M0** (make GitHub the only copy) — in progress.
- CI on `b40c0e2`: **green, all jobs** — check-and-test, web-browser-smoke,
  web-firefox-smoke, native-desktop-smoke, desktop matrix ×2 (run `49017653380`).
- Local gate, Windows, rustc 1.100.1, 2026-12-13: `fmt`, `clippy -D warnings`,
  `test --workspace`, wasm check — **all PASS**.

## Measured baseline (2026-12-13, this commit)

- 9 crates · 36 `.rs` files · **19,183 lines** · 153 `#[test]` + 25 wasm tests.
- `rih-render` 5,760 lines (30%) · `rih-web` 3,506 · `rih-widgets` 3,232 ·
  `rih-text` 1,731 · `rih-desktop` 1,225 · `rih` 1,222 · `rih-layout` 1,197 ·
  `rih-studio` 949 · `rih-core` **361** (thinnest; everything depends on it).
- `main` was frozen at `9688868` (4 Dec) while the branch ran **149 commits** ahead.

## Not true (fix the claim, not the code)

- README implies `main` reflects the work; it does not until the branch lands.
- README cites run `47564115660` as evidence — links rot, cite the Actions URL.
- `docs/PRODUCTION_READINESS.md` (4/8 desktop gates) is still accurate as of now.

## Next item

- **M0**: land this file + `docs/BACKLOG.md` + `tools/agent-kit/`; fast-forward
  `main` to `b40c0e2`; rotate the push token; protect `main`.
- Verify with: `git rev-list --count main..origin/feat/rih-text-validated-shaper` → `0`

## Budget

- Sandbox workspace: `CARGO_TARGET_DIR=/tmp/rih-target` — never inside the repo.
  (`.gitignore` hides `target/` from git but the chat quota still counts it.)
- Keep the workspace under **8,000 files / 60 MB**.

## Blocked

- Nothing.
