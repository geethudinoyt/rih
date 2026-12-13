# Layer model — build bottom-up, freeze before climbing

The repository is a stack. Every layer may depend only on the layers **below** it.
A layer is not "done" because it compiles; it is done when it is **frozen**.

```
L6  tools      rih-studio · xtask · docs site · CLI
L5  platform   rih-desktop · rih-web · rih-android · rih-ios
L4  widgets    runtime · focus · input routing · TextField
L3  render     display list · styles · paths · semantic nodes · rasterizer (sw + wgpu)
L2  layout     arena flexbox · constraints · intrinsic sizing
L1  text       style/constraint contracts · validation · optional shaping
L0  core       geometry · color · signals · input events · ids
```

## The rule

No layer may import from a layer above it. `rih-core` never knows about widgets.
`rih-render` never knows about windows. If you need to break this, the design is
wrong, not the rule.

Two consequences worth stating:

- **Platform crates contain no layout or paint logic.** They present a framebuffer
  and translate OS events. That is why a new platform can be added in weeks.
- **The Studio contains no second copy of the engine.** It edits a design tree and
  calls the same display list the app does.

## Definition of done per layer

A layer is frozen when all of these are true and recorded in `docs/STATUS.md`:

| Gate | Meaning |
|---|---|
| API doc | Every public item documented; `#![deny(missing_docs)]` on. |
| Contract doc | One page in `docs/` stating what is guaranteed and what is not. |
| Tests | Unit + property tests for invariants; no test asserts trivia. |
| Panic audit | No `unwrap`/`expect`/index that user input can reach. |
| Bench | A baseline benchmark exists and CI fails on > 20% regression. |
| Fuzz | One fuzz target on the parsing/geometry surface that takes untrusted input. |
| Zero deps | L0–L3 take no dependency except `core`/`alloc` unless written down. |
| Version | `0.1.0-alpha` + the layer declared `stable` / `experimental` / `internal`. |

## Order of work (this is the "bottom-up" instruction)

1. **L0 audit and freeze.** 361 lines today — the smallest crate that everything
   depends on. Signals, event routing and geometry are where silent API mistakes
   cost the most later.
2. **L1 audit and freeze.** Text contracts must be right before layout consumes
   them, because layout encodes text metrics.
3. **L2 freeze.** Flexbox semantics, intrinsic sizing, and the arena lifetime
   story. Layout bugs are the ones users blame the whole framework for.
4. **L3 freeze.** Display list stability comes before widgets, because widgets
   emit display lists. Split the rasterizer cleanly from the display list so a
   `wgpu` backend can be added without touching widgets.
5. **L4 grow.** Only after L0–L3 are frozen do we add widgets. At this point a
   new widget is a small, boring file — which is the whole point.
6. **L5 harden.** Desktop → web → Android → iOS, in that order, each with real
   input, DPI, IME and accessibility acceptance.
7. **L6 build.** Studio becomes possible only when L3 and L4 are stable, because
   it must emit the same display list an app emits.

## What "production" means for the engine

Not "has features". It means: a developer can read the layer contract, trust it,
and build an app that behaves identically on three operating systems. Anything
that breaks that trust — a panic, a silent no-op, a platform-only behaviour — is
a production bug, regardless of severity labels.
