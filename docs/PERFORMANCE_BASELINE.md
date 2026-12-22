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

- **Measured:** 144.337 ms/frame over 30 frames (2026-12-22), same machine.
- **Command:** `cargo bench -p rih-render --bench renderer_primitives -- 30 mixed_dashboard_1080p`
- **Meaning:** the same dashboard content scaled onto a 1920x1080 surface runs at
  roughly 7 fps. The software rasterizer is not a 60 fps 1080p renderer; the wgpu
  backend (plan D6) is the path to that, and this number is the bar it must beat.
- The 320x240 gate number above must not be read as a 1080p claim: filling
  13.5x the pixels, with full-viewport opacity layers, costs far more per frame.

## Known gaps

- The CI-gated benchmark case renders a 320x240 dashboard; the 1080p case is
  recorded here but has no checked-in baseline or threshold yet.
- Playing-audio CPU (POC item 8) is measured only at idle so far:
  0.000 % of one core for the running window app.
