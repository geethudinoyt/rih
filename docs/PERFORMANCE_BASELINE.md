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

## Known gaps

- The benchmark case renders a 320x240 dashboard. A 1080p dashboard baseline
  (backlog M2 2g) is still open; numbers here do not claim 1080p frame time.
- Playing-audio CPU (POC item 8) is measured only at idle so far:
  0.000 % of one core for the running window app.
