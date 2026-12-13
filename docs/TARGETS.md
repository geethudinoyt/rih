# Performance and device targets

These are contractual. A release either meets them on the floor device or it is
not a release. Numbers are for a **release** build.

## Floor devices

| Class | Spec | Why this and not lower |
|---|---|---|
| Phone | 4 GB RAM · mid-range SoC from 2019 · Android 8 | ~₹15,000 phones, 5–8 years old. Below this, nobody ships apps. |
| Laptop | 8 GB RAM · 2015–2018 CPU · Windows 10 or Ubuntu 20.04 | The oldest machines still in daily use. |
| Browser | Chrome 100+ / Firefox 100+ on the laptop above | |

Nothing newer is allowed to be required. If the floor device cannot run it, the
feature is not done.

## Budgets (floor device, release build)

| Measure | Target | Hard fail |
|---|---|---|
| Frame time, 720p logical dashboard | ≤ 8 ms | > 16 ms |
| Frame time, 1080p logical | ≤ 12 ms | > 20 ms |
| Cold first frame | ≤ 300 ms | > 600 ms |
| Resident memory, form app | ≤ 80 MB | > 150 MB |
| Desktop binary, example app | ≤ 8 MB | > 15 MB |
| wasm, gzipped | ≤ 2 MB | > 4 MB |
| Text input latency | ≤ 50 ms | > 100 ms |

## Design consequences (decided, not negotiable)

1. **Two renderers, one display list.** Software is the floor-device path and the
   fallback; `wgpu` is the fast path. Both must produce identical pixels for the
   test suite.
2. **No full-viewport layer surfaces.** Layers are cropped to transformed bounds.
   A 1080p full-screen opacity layer is 8 MB; two of those is a memory bug.
3. **Damage rectangles.** Redraw only what changed. A caret blink must not
   re-rasterize the window.
4. **No allocation in the frame loop.** Steady-state frames allocate zero.
5. **Bounded glyph cache.** Text rendering must have a hard memory cap.

## "No compromise vs Flutter" — defined precisely

It means **capability parity**, not widget-count parity on day one:

- Anything Flutter can express, RIH can express — including custom paint,
  transforms, clips, shadows, and text at any weight.
- An app built with 20 primitives + theming is as good as the same app built
  with Flutter's Material library.
- A widget we do not ship can be authored by a user in < 200 lines, using public
  APIs only. This is the real test of the framework.

It does **not** mean re-implementing Material and Cupertino inside the repo.
Those are kits, and they can be built on top of the framework — by us later, or
by anyone.

## The acceptance test that matters

Port one real, non-trivial app (3+ screens, forms, lists, images, custom paint)
from Flutter to RIH. If that port is slower, larger, or jankier than the Flutter
original on the floor device, the framework is not ready — regardless of what the
unit tests say.
