# Renderer performance observations

This is a **local diagnostic baseline**, not a performance promise or release budget. It records a repeatable command and current hotspot ordering so future changes can be compared on the same machine. Do not compare these numbers directly with CI or other hardware.

## Sampled baseline

- Date: 2026-12-04
- Build: optimized `cargo bench` profile; benchmark warms 8 frames, then samples 30 frames per case
- Environment: sandboxed x86_64, 2 reported vCPUs, Intel Xeon Processor @ 2.60 GHz
- Statistic: median `ms_per_frame` over three separate benchmark invocations; rounded to 3 decimals

| Case | Median ms/frame |
| --- | ---: |
| Solid card baseline | 2.056 |
| Soft-shadow cards | 5.621 |
| Linear gradient tiles | 2.540 |
| Radial gradient tiles | 3.116 |
| Nested rounded clips | 3.259 |
| Fallback text | 1.466 |
| Backdrop background | 3.395 |
| One backdrop panel, radius 4 | 5.709 |
| One backdrop panel, radius 14 | 5.969 |
| One backdrop panel, radius 32 | 6.052 |
| Two backdrop panels, radius 14 | 8.600 |
| Mixed dashboard | 8.992 |

These numbers suggest where profiling effort may be worthwhile (soft shadows, multiple backdrop panels, and the mixed dashboard), but the short run and shared VM are too noisy to define frame-time or memory budgets.

## Reproduce

```sh
cargo bench -p rih-render --bench renderer_primitives -- 30
```

Run at least three samples on an otherwise idle, identified machine before comparing a change. Record CPU, OS, Rust version, renderer commit, sample count, and median/spread. A supported-platform performance budget still needs representative hardware, retained-memory measurements, and a stable benchmark runner.

## Allocation-request observations

Three runs of the allocation-instrumented `rasterizer_reuse` benchmark (60 frames per case) produced the same per-frame request counts and bytes each time. The table gives the median timing, but timing from this benchmark is **not directly comparable** to the primitives benchmark because global allocation counting adds overhead.

| Case | Median ms/frame (instrumented) | Allocation calls/frame | Requested bytes/frame |
| --- | ---: | ---: | ---: |
| One-shot layered rasterization | 2.386 | 12 | 78,096 |
| Reused rasterizer, layered scene | 2.374 | 9 | 688 |
| One-shot backdrop filter | 0.662 | 4 | 40,672 |
| Reused rasterizer, backdrop filter | 0.671 | 2 | 64 |

This reports successful allocation/reallocation request volume during rendering, **not** peak or retained heap, process RSS, framebuffer memory, cache capacity, or GPU memory. It suggests reuse materially reduces repeated temporary allocation requests in these two scenes; it is not a whole-application memory budget.

Reproduce with:

```sh
cargo bench -p rih-render --bench rasterizer_reuse -- 60
```
