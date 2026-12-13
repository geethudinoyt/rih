# RIH — session state

> The only file a new session reads first. Keep it ≤40 lines.
> One fact per line, only facts with a commit, a run or a command behind them.

**Updated:** 2026-12-13 · **Branch:** `main` · **HEAD:** `bd04928` · **Tree:** clean

## Where we are

- **M0 done.** `main` carries the full history; one branch; PR #3 merged.
- Working bottom-up through `docs/LAYERS.md`.
- **L0 frozen** — `docs/layers/L0_CORE.md`; 2 fixes (signal re-entrancy panic,
  `Color::lerp` overflow), each with a regression test.
- **L1 frozen** — `docs/layers/L1_TEXT.md`; 1 fix (derived-geometry overflow in
  `TextLayout::validate_for`) with a regression test.
- **L2 in progress** — `crates/rih-layout` audit, branch `agent/l2-layout-audit`.
- CI green on `b40c0e2` (run `49017653380`); local gate green after every merge.

## Baseline (measured 2026-12-13)

- 9 crates · 37 `.rs` files · **19,400 lines** · 155 unit tests + 25 wasm tests.
- `rih-render` 5,760 (30%) · `rih-web` 3,506 · `rih-widgets` 3,232 ·
  `rih-text` 1,731 · `rih-desktop` 1,225 · `rih` 1,222 · `rih-layout` 1,197 ·
  `rih-studio` 949 · `rih-core` **361**.

## Decisions recorded

- `docs/TARGETS.md` — device floor, frame/memory budgets, parity definition.
- `docs/DX.md` — `rih new`, `run --watch` v1, `--hot` later, doctor, schema.
- `docs/COMPARISON.md` — Flutter vs RIH, honest scorecard, L4 open decision.

## Next item

- **L2** → then L3 (`rih-render`, split display list from rasterizer), L4.
- Verify with: `docs/layers/L2_LAYOUT.md` exists and the gate is green.

## Budget

- Sandbox: `CARGO_TARGET_DIR=/tmp/rih-target` — never inside the repo.
- Keep the workspace under **8,000 files / 60 MB**.

## Blocked

- Rotating the push token and protecting `main`: GitHub UI, human action.
