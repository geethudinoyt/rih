# Performance baseline

One measured number per claim, with the machine and command behind it.
The software rasterizer is single-threaded CPU work; the GPU is irrelevant here.

## Mixed dashboard (the CI-gated case)

- **Measured:** 5.553 ms/frame over 120 frames (2026-12-22).
- **Checked-in baseline:** 8.992 ms/frame; the 20% regression limit is 10.790.
- **Verdict:** PASS - this machine is faster than the baseline machine, not slower.
- **Machine:** Windows 11, Intel Core i9-13980HX, 32 GB RAM, Rust 1.100.1
  (`x86_64-pc-windows-msvc`), release profile.
- **Command:**

  ```
  cargo bench -p rih-render --bench renderer_primitives -- 120 mixed_dashboard
  python tools/check_mixed_dashboard.py --log <utf8 log> --baseline crates/rih-render/benches/mixed_dashboard_baseline_ms.txt
  ```

  On Windows, write the log as UTF-8 (`Out-File -Encoding utf8`); the checker
  reads UTF-8 and PowerShell's default redirect is UTF-16.

## Mixed dashboard at 1080p (informational, not gated)

- **Measured:** 141.6-144.3 ms/frame over 20-30 frames (2026-12-22), same machine.
- **Command:** `cargo bench -p rih-render --bench renderer_primitives -- 30 mixed_dashboard_1080p`
- **Meaning:** the same dashboard content scaled onto a 1920x1080 surface runs at
  roughly 7 fps. The software rasterizer is not a 60 fps 1080p renderer; the wgpu
  backend (plan D6) is the path to that, and this number is the bar it must beat.

### Where the time goes (probes)

| Case | ms/frame | What it isolates |
| --- | ---: | --- |
| `solid_1080p` | 2.2 | one opaque full-screen solid rectangle: the floor for any frame |
| `mixed_dashboard_unscaled_1080p` | 5.5 | the dashboard's own work, at its natural size |
| `mixed_dashboard_1080p` | 141.6 | the same content covering all 2.07M pixels |

Covering the full surface with this content costs about 70 ns per covered pixel.
That is the per-pixel software cost (gradients, SDF shapes, shadows, translucent
layer compositing), not fixed overhead: a denser or sparser 1080p layout scales
with the covered area. The 320x240 gate number must not be read as a 1080p claim.

## Against the contractual budgets (`docs/TARGETS.md`)

| Budget | Target | Measured here | Verdict |
| --- | ---: | ---: | --- |
| 720p dashboard frame time | ≤ 8 ms | no 720p case yet | not measured |
| 1080p dashboard frame time | ≤ 12 ms | 141.6 ms for dense content | over budget by ~12x on the software path |

The software rasterizer misses the 1080p budget; [`TARGETS.md`](TARGETS.md)
requires the wgpu fast path for exactly this, and it is not built yet. The
320x240 case stays well inside its budget on this machine.

## Dense 1080p scene through the GPU backend (2026-12-22)

- **GPU (wgpu backend, `rih-gpu`): 7.31 ms/frame** - inside the 12 ms budget.
- **Software rasterizer, same scene: 191.58 ms/frame** - 16x over budget.
- **Command:** `cargo test -p rih-gpu dense_1080p_frame_time --release -- --ignored --nocapture`
- **Scene:** synthetic and deliberately broad (24 gradient cards with 2 px borders
  and 24 px shadows, a full-screen 70 %-opacity layer of 12 overlapping rounded
  rects, 8 glyph coverage masks, a self-intersecting path fill, and a 64x64 image
  scaled to 400x400).
- **Caveats:** measured on this laptop (RTX 4060, i9-13980HX); the floor-device
  budget in `TARGETS.md` is not proven by it. The GPU number includes submission
  and a device wait per frame, but not swapchain presentation.

## The real mixed dashboard at 1080p on the GPU (2026-12-23)

- **GPU: about 8.3 ms/frame (repeated runs: 8.08-8.53 ms) - inside the 12 ms budget**
  after caching pipelines, shader modules and bind-group layouts in the
  `GpuContext` (they were rebuilt every frame). Before caching it measured 17.93 ms.
  An earlier single run reported 7.69 ms; the repeated figure above supersedes it.
- Draw-call batching by shared scissor was implemented and measured: it changed
  nothing (8.1-8.5 ms both ways), so it was reverted. The frame is fill-bound on
  the GPU, not draw-call-bound.
- The same scene through the software rasterizer is 141.6 ms.
- **Command:** `cargo test -p rih-gpu mixed_dashboard_1080p_gpu_frame_time --release -- --ignored --nocapture`
- The scene is shared (`rih_render::benchmark::mixed_dashboard_scaled`), so
  the bench and this probe measure the very same display list.
- The GPU number is a **lower bound** for this scene: its bitmap `DrawText`
  commands are skipped by the GPU backend.
- Attribution after caching: one tiny rect on the same surface costs 1.4-1.8 ms
  (setup floor); shadows add ~1.2 ms; translucent layer targets add ~3 ms.
- Measured on this laptop (RTX 4060, i9-13980HX); the floor-device budget in
  `TARGETS.md` is not proven by it.

## Web first paint (wasm web_demo, Chrome)

- **Measured:** first-contentful-paint 72 ms on the first cold tab, then 32 ms,
  24 ms and 28 ms across three further runs (2026-12-27).
- **Machine/browser:** Windows 11 laptop, Chrome 159 headless (`--headless=new`)
  driven over CDP, page served from `python -m http.server` on localhost.
- **Page:** `docs/web-demo/index.html` with `pkg/web_demo.js` +
  `pkg/web_demo_bg.wasm` generated by `wasm-bindgen --target web` from the
  release `web_demo` example.
- **Payload:** `web_demo_bg.wasm` 285,024 bytes raw / 96,728 bytes gzip;
  `web_demo.js` 27,355 bytes. (The earlier 1.20 MB raw / 292 KB gzip figure was
  the cargo-built wasm before `wasm-bindgen` post-processing.)
- **Budget:** `docs/BACKLOG.md` asks for wasm < 2 MB gz and first paint < 1 s.
  Both hold on this machine with a wide margin; localhost does not include
  real network latency, so this is a lower bound.
- **Repro:** build the example, run `wasm-bindgen ... --out-dir docs/web-demo/pkg
  --out-name web_demo`, serve `docs/web-demo`, open
  `http://127.0.0.1:8123/` and read `performance.getEntriesByType('paint')`
  plus `performance.getEntriesByType('navigation')` via CDP.

## Known gaps

- The CI-gated benchmark case renders a 320x240 dashboard; the 1080p cases are
  recorded here but have no checked-in baseline or threshold yet.
- Playing-audio CPU (POC item 8) is measured only at idle so far:
  0.000 % of one core for the running window app.
