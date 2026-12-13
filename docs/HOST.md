# The universal host — any language, one clean output

This file answers the biggest version of the question: *"can one solution let an
app use code from any language, while the thing users download stays small and
fast on every platform?"*

**Yes — as three rings around one interface.** But the parts that are magic and
the parts that are physics must be separated first.

---

## Physics: toolchain size and output size are unrelated

This is the good news, and it is already true today.

| Toolchain you install | Size | App it produces |
|---|---|---|
| Rust + LLVM + MSVC | ~3–4 GB | 300 KB hello-world, ~8 MB app |
| Flutter SDK | ~2–5 GB | 6 MB APK, 20 MB desktop |
| Node + Electron toolchain | ~1 GB | **150–250 MB** |
| Python + PyInstaller | ~500 MB | 20–80 MB (bundles the interpreter) |

**The output is not the toolchain.** A giant compiler producing a tiny binary is
normal; that is what an optimiser is for. So "our engine may be gigabytes, the
output must be clean" is not a contradiction — it is the design goal, and Rust is
the best language in the world at it because it has no runtime to ship.

What we must do is **hold a budget**, in `docs/TARGETS.md`: ≤ 8 MB desktop,
≤ 2 MB gz wasm, ≤ 80 MB resident. Enforced in CI, not promised in a README.

## Physics: you cannot turn arbitrary code into a small native binary

An arbitrary Python program cannot become 300 KB, because Python needs CPython
(≈ 15 MB minimum, before libraries). An arbitrary JS program needs an engine:
QuickJS ≈ 1 MB, V8 ≈ 30 MB. A .NET library needs CoreCLR.

Anyone who says otherwise is selling PyInstaller. The honest rule:

> **Foreign code keeps its runtime. Our job is to make that runtime optional,
> isolated, and off the frame path — not to delete it.**

That single sentence removes 90 % of the fantasy and leaves a design that works.

---

## The design: three rings, one host interface

```
┌───────────────────────────────────────────────────────────┐
│ RIH app (Rust) — the only code in your process            │
│   logic · widgets · display list · frame loop             │
├───────────────────────────────────────────────────────────┤
│ HOST INTERFACE  (one documented contract, versioned)      │
│   files · http · timers · spawn · log · ui-callbacks      │
├──────────────┬──────────────────┬─────────────────────────┤
│ RING 1       │ RING 2           │ RING 3                  │
│ Native       │ WASM             │ Process                 │
│ C ABI +      │ wasmtime/wasmi   │ std::process            │
│ UniFFI-style │ sandboxed        │ any CLI on earth        │
│ bindings     │ ~0.1–2 MB guest  │ guest runtime optional  │
└──────────────┴──────────────────┴─────────────────────────┘
```

Each ring answers a different need. None of them is a language binding for the
*UI API* — that stays Rust-only (`docs/POSITIONING.md`).

### Ring 1 — native, via C ABI

For code that already compiles: C, C++, Rust, Zig, D, Nim, Swift, Go (`-buildmode=c-shared`),
Kotlin/Native, Haskell.

- `extern "C"` is the universal binary interface.
- Bindings are **generated from an IDL**, not hand-written: the proven tools are
  `wit-bindgen` (WIT), Mozilla's `uniffi`, `cbindgen`, `bindgen`, SWIG.
- Cost: zero at runtime, full speed, no extra megabytes.
- Risk: a segfault in guest code can take the process down, so unsafe guest code
  belongs in Ring 3.

**This is the ring where a "thing that reads the code and tells the machine what
to do" already exists** — it is an interface description plus a code generator.
We adopt it; we do not invent it.

### Ring 2 — WASM: the real universal answer

Almost every language can now compile to WebAssembly: C, C++, Rust, Go (TinyGo),
Zig, Swift, Kotlin, C#, Python (MicroPython / Pyodide), JS (QuickJS).

| Property | Why it matters here |
|---|---|
| One runtime for all languages | `wasmtime`/`wasmi`, ~1–5 MB in your binary |
| Sandboxed by construction | a plugin cannot read your files or crash your window |
| Deterministic size | guest is 10 KB–2 MB, not 200 MB |
| Portable | same module on Windows, Linux, macOS, ARM, wasm |
| Capability-based | guest gets only the host functions you grant it |

Cost, stated honestly: ~1.2–2× slower than native, no threads by default, no
direct OS access (by design), and toolchains vary in quality per language.

**This is the piece that makes "one solution, any language, clean output" true.**
A RIH app ships the app plus one 3 MB runtime; plugins add kilobytes.

### Ring 3 — process: the universal fallback

Any program, any language, no toolchain needed: `yt-dlp`, `ffmpeg`, `git`, ffprobe,
a Go daemon, a Node server, a Python script.

- Isolated: a crash cannot touch the UI.
- Zero integration effort for the app author.
- Cost: the guest runtime must be present on the machine (or bundled, which is
  where megabytes come back), plus IPC.

This is `docs/INTEROP.md`, already accepted.

---

## The one idea in here that nobody else has

**Our display list is a public, serialisable contract** (`docs/layers/L3_RENDER.md`).
That means a guest in any language can *draw into the frame* without touching our
internals:

```
guest (any language)  ──►  DisplayList (bytes)  ──►  host rasterizes
                                                      (software or wgpu)
```

Concretely, a Python or JS or WASM plugin can return a display list, and RIH
renders it with the same renderer, in the same frame, with correct clipping,
layers and text. Not a texture hack. Not a webview. **Foreign code participating
in a native frame.**

Flutter cannot do this (its layer tree is internal). Electron cannot (it *is* the
browser). Qt can do it only within C++. If we build this, it is ours alone.

Rules that keep it safe:

1. Guests **return** display lists; they never mutate the host's list.
2. A guest gets a byte budget and a time budget per frame; exceeding either drops
   its output for that frame and logs, never stalls the UI.
3. No guest can allocate a layer larger than its budget.
4. Guests run off the frame thread; the frame thread only consumes finished lists.

---

## What this costs, and when

| Piece | Effort | When |
|---|---|---|
| Ring 3 (`rih::process`, sidecars in `rih dist`) | 2–3 weeks | v0.2 — needed for real apps anyway |
| Ring 2 host (`wasmtime` behind a feature, WIT interface) | 6–10 weeks | v0.3 |
| Ring 1 binding generation (adopt `wit-bindgen`/`uniffi`) | 2–4 weeks per target language | v0.4+, community-driven |
| Display-list-as-plugin-boundary | 3–4 weeks once Ring 2 exists | v0.4 |
| Language adapters (Python, JS, Go…) | weeks each | never by us — community |

**Not v1.** The core promise — a native, small, fast Rust app — does not depend on
any of it, and building it first would delay the thing that makes anyone care.

But two seams must exist from day one, and they already do:

1. **Display list is backend-agnostic** — done, L3.
2. **One wake path from anywhere to the UI** — `WakeHandle`, A5.

With those two, every ring plugs in later without redesign. Without them, none of
this is possible and no amount of work fixes it.

---

## What we refuse to claim

| Claim | Why not |
|---|---|
| "Any Python app becomes 300 KB" | CPython is 15 MB minimum. False. |
| "One binary, every language, full speed" | WASM costs 1.2–2×. False. |
| "Plugins can't slow the UI" | They can if you let them. Budgets, or it's false. |
| "We generate bindings for 20 languages" | Saturated promise. Adopt generators; let the community own adapters. |
| "It's a platform" | Still a framework (`docs/POSITIONING.md`). |

The version of this that is true:

> **RIH ships one small native app. Any code from any language can be attached to
> it — natively, as a sandboxed WASM plugin, or as a subprocess — without that
> language entering the app's process or the frame loop. Guests may even render
> into the frame by returning a display list.**

That is a complete architecture, it is buildable, and no existing framework has
all four properties at once.
