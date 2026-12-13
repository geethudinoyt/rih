# Flutter vs RIH — an honest comparison

Written 2026-12-13 against `main` @ `0e09edd`. Numbers marked **~** are
estimates; numbers without a tilde are measured in this repository.

The point of this document is not marketing. It is to know exactly what we are
behind on, what we can structurally beat, and what we must never copy.

---

## 1. What each one actually is

**Flutter** is a UI toolkit shipped as four layers:

```
your Dart code
  └─ framework (Dart)      widgets, Material/Cupertino, state, gestures
      └─ dart:ui (Dart/C++)  canvas, text, semantics — the boundary API
          └─ engine (C++)    Skia or Impeller renderer, Dart VM, text, I/O
              └─ embedder    Android/iOS/Windows/macOS/Linux/web host
```

Two runtimes ship with every app: the **Dart VM** (or AOT-compiled Dart) and the
**engine**. The framework is Dart; the renderer is C++; the boundary between
them is a hand-written binding layer.

**RIH** is one language the whole way down:

```
your Rust code
  └─ widgets (Rust)        runtime, focus, input, primitives
      └─ display list      a flat, serialisable list of draw commands
          └─ renderer       software rasterizer today, wgpu later
              └─ platform   winit window + OS event translation
```

No VM, no interpreter, no GC, no bridge between two languages. The display list
is the only contract between "what the app wants" and "what the screen gets",
which is why the same list can be rasterized by the CPU, by a GPU, or dumped to
a PNG by a test.

---

## 2. What happens when the app runs

| | Flutter (release) | RIH (today) |
|---|---|---|
| Entry | Dart `main()` → engine boots → Dart isolate | Rust `main()` → window → event loop |
| Per frame | framework rebuilds widgets → element tree diff → render objects → layer tree → Skia/Impeller draws | app updates state → widgets paint into a `DisplayList` → rasterizer fills a framebuffer |
| Allocation per frame | layer tree, paint objects, some garbage | display list reuse; steady-state zero is the target, not yet proven |
| Text | engine text stack (SkParagraph, ICU, HarfBuzz, Skia) | `rih-text` contracts + optional `cosmic-text` |
| Input | embedder → engine → framework gesture arena | platform → `rih-core` events → widget tree hit test |
| Display | GPU (Metal/Vulkan/GL) | CPU rasterizer → `softbuffer`; GPU behind a flag later |

The important structural difference: **Flutter diffs, RIH paints directly.**
Flutter's cost model is "how much of the tree changed this frame". RIH's cost
model is "how many pixels changed" — which is why damage rectangles and cropped
layers matter so much in `docs/TARGETS.md`.

---

## 3. Hot reload — how Flutter really does it

This is Flutter's most-loved feature and it is worth understanding precisely,
because it explains why it cannot be copied into Rust by wanting it hard enough.

1. In **debug mode** the Dart code is not AOT-compiled. It runs on the **Dart
   VM** in JIT mode.
2. When you save a file, the `flutter` tool sends the changed source to the VM
   over the **VM service** (a websocket).
3. The **incremental kernel compiler** compiles only the changed libraries into
   a *kernel delta*.
4. The VM **reloads** those libraries, replacing class and function code in the
   live heap.
5. The framework then calls `build()` again on the existing element tree.
   **State objects are ordinary heap objects and are untouched**, so your
   counters, scroll positions and text field contents survive.
6. If you changed a class *shape* (fields added/removed, hierarchy changed), the
   reload can fail — then it falls back to **hot restart**: process state is
   discarded but the app restarts in ~1 s instead of a full rebuild.

The key enabler is #1: **a managed runtime with replaceable code objects.** Rust
has no VM, no runtime type information, and statically monomorphised generics.
To get state-preserving reload in Rust you must either:

- **dynamically link** a `cdylib` per rebuild and swap it at runtime — ABI-stable
  boundary required, allocations must outlive the old library, panics and
  thread-locals complicate everything; or
- **embed a scripting layer** (Lua/WASM/Rhai) for app code — which loses Rust's
  type safety, the main reason to choose Rust; or
- **rebuild and relaunch** the process, ~0.5 s, state lost.

That is why `docs/DX.md` promises `rih run --watch` (relaunch) in v0.1 and
`--hot` (state preserved) only later. Promising state-preserving reload in v1
would be a lie, and the attempt would cost months.

---

## 4. Feature comparison

Status is honest as of `0e09edd`.

| Capability | Flutter | RIH today | RIH target |
|---|---|---|---|
| Languages | Dart | Rust | Rust |
| Windows / Linux / macOS | stable | Windows works (winit + softbuffer); macOS/Linux compile, less tested | v0.1 |
| Android / iOS | mature | **absent** | after desktop |
| Web | CanvasKit wasm | software raster + canvas input prototype | v0.3 |
| Renderer | Skia → Impeller | pure-Rust software rasterizer, 5,760 lines | + wgpu backend |
| Declarative rebuild model | yes (widget → element → render object) | no — retained mutable widget tree | decision pending (see §8) |
| Layout | RenderFlex, constraints, intrinsics | arena flexbox, 1,197 lines | full conformance |
| Text shaping | HarfBuzz + ICU + SkParagraph | contracts + optional `cosmic-text` | bundled default |
| Widgets | ~200 Material + Cupertino | 5 primitives (Container, Button, Text, TextField, CustomCanvas) | ~20 + theming |
| Theming | ThemeData | not yet | design tokens |
| Custom paint | `CustomPainter` | `CustomCanvas` + vector paths | parity |
| Accessibility | Semantics tree → UIA / NSAccessibility / AT-SPI / Android / iOS | semantic tree exists, **no OS bridge** | accesskit |
| Hot reload | state-preserving, ~200 ms | none | `--watch` ~500 ms |
| DevTools | inspector, perf, memory, network | none | `rih inspect` |
| Scaffolding | `flutter create` | none | `rih new` |
| Package ecosystem | ~50k pub packages | crates.io (shared with all Rust) | unchanged |
| Golden image tests | first-class | `cargo run -p rih --example hero` writes PNG | snapshot tests |
| Headless render | screenshot tests only | `rih render --snapshot` planned | v0.1 |
| Binary size, hello world | ~5–7 MB release APK; ~20 MB desktop | not yet measured | ≤ 8 MB desktop |
| Memory, form app | ~80–150 MB | not yet measured | ≤ 80 MB |

Two lines deserve emphasis:

- **Accessibility is the single largest gap.** Flutter's bridge is years of work
  across five OS accessibility APIs. This is why `accesskit` is the plan: it is
  the only realistic way to get UIA + NSAccessibility + AT-SPI without a decade.
- **Ecosystem is not a gap.** Rust's crates.io is larger than pub.dev and covers
  the same boring needs (JSON, images, HTTP, crypto) with no runtime penalty.

---

## 5. Where Flutter is genuinely ahead (do not pretend otherwise)

1. **Ten years and ~50 engineers.** Flutter started as Sky in 2014, shipped 1.0
   in December 2018. RIH is 19,183 lines and one agent loop.
2. **Five platforms in production**, each with real device testing, store
   submission, and platform quirks handled.
3. **Accessibility that actually works** with NVDA, VoiceOver, TalkBack, Orca.
4. **Tooling**: create, run, hot reload, DevTools, inspector, widget tests,
   integration tests, golden tests, CI recipes.
5. **A widget catalogue** that makes an app look finished before you write CSS.
6. **A labour market.** Hiring for Flutter is easy; hiring for an unknown
   framework is not.
7. **Texture and GPU maturity** — Impeller solved shader-compilation jank.

Today RIH is roughly **1–2 % of Flutter's engineering mass**. That is expected:
Flutter's engine alone is millions of lines. The comparison only becomes
interesting at the level of *structure*, which is §6.

---

## 6. Where RIH can be structurally better

These are not features we will "add later". They are consequences of the design,
and they are the only reason to start a new framework at all.

1. **No second runtime.** Flutter ships a Dart VM/AOT runtime plus a C++ engine.
   RIH ships one native binary. That is the difference between ~6 MB and ~1 MB
   for the same screen, and between "a GC pause exists" and "it cannot".
2. **No GC pauses, no jank from allocation spikes.** Deterministic frames are
   possible in Rust in a way they are not in Dart. This is the pitch to anyone
   shipping to a ₹15,000 phone.
3. **The display list is a public, serialisable contract.** Flutter's layer tree
   is internal. In RIH the same list drives the screen, the PNG snapshot, the
   test golden, and eventually the Studio preview. One representation, no drift.
4. **Headless by construction.** `rih render --snapshot out.png` on a machine
   with no display is trivial here and awkward in Flutter. That is *the* feature
   that lets an agent see its own work.
5. **One API for humans and agents.** `rih schema` emitting JSON of every widget
   and prop has no Flutter equivalent; an agent can query instead of guessing.
6. **Rust's safety story.** A UI framework's worst bugs are lifetime and aliasing
   bugs. Rust removes that class. A C++ engine cannot make that claim.
7. **Small surface, high ceiling.** 20 primitives that compose beat 200 widgets
   that must each be learned — if composition is genuinely good. That is the bet.

The honest risk: **1, 2, 4 and 7 are only true if the engine is actually good.**
A slower renderer with no GC is still slower. Structure buys the opportunity, not
the win.

---

## 7. Scorecard, today

| Dimension | Flutter | RIH | Gap |
|---|---|---|---|
| Desktop usable | 9/10 | 4/10 | ~1 year |
| Mobile usable | 9/10 | 0/10 | ~1–2 years |
| Web usable | 7/10 | 2/10 | ~1 year |
| Renderer quality | 9/10 | 7/10 (software only) | wgpu + typography |
| Accessibility | 9/10 | 1/10 | the real blocker |
| Tooling / DX | 9/10 | 1/10 | `rih new`, `--watch`, doctor |
| Ecosystem | 8/10 | 8/10 (crates.io) | none |
| Binary size / memory | 5/10 | untested; structurally better | prove it |
| Agent-friendliness | 5/10 | potential 9/10 | `schema` + `snapshot` |

"Production ready" for RIH means, concretely, the acceptance test already written
in `docs/TARGETS.md`: **port a real three-screen Flutter app, run both on a 2019
₹15,000 phone, and be no slower, no larger and no jankier.** Until that number
exists, none of the rest counts.

---

## 8. The one open architectural decision

RIH's widget layer is currently **retained and mutable**: a `Box<dyn Widget>`
tree where each widget owns its state and paints itself
(`crates/rih-widgets/src/lib.rs:27`).

Flutter is **declarative**: immutable widgets are rebuilt from state each frame,
and the framework diffs them into a retained element tree.

| | Retained (RIH today) | Declarative (Flutter) |
|---|---|---|
| Mental model | "mutate the thing" | "describe the result" |
| Cost per frame | only what you repaint | rebuild + diff, then repaint |
| State bugs | easy to desync UI from state | hard — UI is a function of state |
| Agent-friendliness | needs precise mutation knowledge | one pattern to learn, easy to verify |
| Testability | needs a live tree to inspect | build a tree from state, assert on it |

**Recommendation:** keep the retained tree as the *engine* layer (it is what the
renderer and input need), and add a thin declarative layer at the widget-author
level — the same split Flutter has between render objects and widgets. That keeps
the fast path and gives developers and agents the model they already know.

This is L4's first decision and it should be recorded in
`docs/layers/L4_WIDGETS.md` before any more widgets are written.

---

## 9. What we will not copy

- **Material and Cupertino inside the core.** They are kits, built on the
  framework, versioned separately. Shipping them in the engine is how frameworks
  become 3 MB of widgets nobody uses.
- **A VM or scripting language for app code.** Rust is the product.
- **A DOM/HTML renderer path.** One renderer, one display list, two backends.
- **State-preserving hot reload in v1.** `--watch` first; `--hot` only with a
  proven mechanism.
