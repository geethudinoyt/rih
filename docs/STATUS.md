# RIH — session state

> The only file a new session reads first. Keep it ≤40 lines.
> One fact per line, only facts with a commit, a run or a command behind them.

**Updated:** 2026-12-13 · **Branch:** `main` · **HEAD:** `6f9df3d` · **Tree:** clean

## Where we are

- **M0 done.** `main` carries the full history; one branch; PR #3 merged.
- Working bottom-up through `docs/LAYERS.md`. L0–L3 audited and merged.
- **L0** `docs/layers/L0_CORE.md` — signal re-entrancy panic, `lerp` overflow.
- **L1** `docs/layers/L1_TEXT.md` — derived-geometry overflow in validation.
- **L2** `docs/layers/L2_LAYOUT.md` — single-parent invariant, cross-axis
  alignment with margins, end-aligned overflow; property checks added.
- **L3** `docs/layers/L3_RENDER.md` — display-list contract sufficient for a
  wgpu backend; malformed public `Framebuffer` no longer panics.
- **L4 in progress** — widgets audit, async wake API, declarative layer sketch.

## Baseline (measured 2026-12-13)

- 9 crates · 37 `.rs` files · **19,500 lines** · 158 unit tests + 25 wasm tests.
- `rih-render` 5,760 (30%) · `rih-web` 3,506 · `rih-widgets` 3,232 ·
  `rih-text` 1,731 · `rih-desktop` 1,225 · `rih` 1,222 · `rih-layout` 1,197 ·
  `rih-studio` 949 · `rih-core` **361**.

## Decisions recorded

- `docs/TARGETS.md` — device floor, frame/memory budgets, parity definition.
- `docs/DX.md` — `rih new`, `run --watch` v1, `--hot` later, doctor, schema.
- `docs/COMPARISON.md` — Flutter vs RIH, honest scorecard, L4 open decision.
- `docs/APPS.md` — complete-app checklist; async wake path; five unretrofittable
  architecture choices.

## Next item

- **L4** → then L5 platform audit, then 20 primitives + `rih new`.
- Verify with: `docs/layers/L4_WIDGETS.md` exists and the gate is green.

## Budget

- Sandbox: `CARGO_TARGET_DIR=/tmp/rih-target` — never inside the repo.
- Keep the workspace under **8,000 files / 60 MB**.

## Blocked

- Rotating the push token and protecting `main`: GitHub UI, human action.
