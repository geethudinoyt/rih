# The universal host - any language, one clean output

This file answers the biggest version of the question: *"can one solution let an
app use code from any language, while the thing users download stays small and
fast on every platform?"*

**Yes - as three tiers around one interface.** But the parts that are magic and
the parts that are physics must be separated first.

> **Naming note.** These are *not* CPU protection rings. x86 has privilege rings
> 0-3, where 0 is the kernel and 3 is every user application. Using "ring" here
> caused exactly that confusion, so this document says **tier**.

---

## Physics: toolchain size and output size are unrelated

This is the good news, and it is already true today.

| Toolchain you install | Size | App it produces |
|---|---|---|
| Rust + LLVM + MSVC | ~3-4 GB | 300 KB hello-world, ~8 MB app |
| Flutter SDK | ~2-5 GB | 6 MB APK, 20 MB desktop |
| Node + Electron toolchain | ~1 GB | **150-250 MB** |
| Python + PyInstaller | ~500 MB | 20-80 MB (bundles the interpreter) |

**The output is not the toolchain.** A giant compiler producing a tiny binary is
normal; that is what an optimiser is for. So "our engine may be gigabytes, the
output must be clean" is not a contradiction - it is the design goal, and Rust is
the best language in the world at it because it has no runtime to ship.

What we must do is **hold a budget**, in `docs/TARGETS.md`: <= 8 MB desktop,
<= 2 MB gz wasm, <= 80 MB resident. Enforced in CI, not promised in a README.

## Physics: you cannot turn arbitrary code into a small native binary

An arbitrary Python program cannot become 300 KB, because Python needs CPython
(about 15 MB minimum, before libraries). An arbitrary JS program needs an engine:
QuickJS is about 1 MB, V8 about 30 MB. A .NET library needs CoreCLR.

Anyone who says otherwise is selling PyInstaller. The honest rule:

> **Foreign code keeps its runtime. Our job is to make that runtime optional,
> isolated, and off the frame path - not to delete it.**

That single sentence removes 90 % of the fantasy and leaves a design that works.

---

## The design: three tiers, one host interface

```
+-----------------------------------------------------------+
| RIH app (Rust) - the only code in your process            |
|   logic - widgets - display list - frame loop             |
+-----------------------------------------------------------+
| HOST INTERFACE  (one documented contract, versioned)      |
|   files - http - timers - spawn - log - ui-callbacks      |
+--------------+------------------+-------------------------+
| TIER 1       | TIER 2           | TIER 3                  |
| Native       | WASM             | Process                 |
| C ABI +      | wasmtime/wasmi   | std::process            |
| UniFFI-style | sandboxed        | any CLI on earth        |
| bindings     | ~0.1-2 MB guest  | guest runtime optional  |
+--------------+------------------+-------------------------+
```

Each tier answers a different need. None of them is a language binding for the
*UI API* - that stays Rust-only (`docs/POSITIONING.md`).

### Tier 1 - native, via C ABI

For code that already compiles: C, C++, Rust, Zig, D, Nim, Swift, Go
(`-buildmode=c-shared`), Kotlin/Native, Haskell.

- `extern "C"` is the universal binary interface.
- Bindings are **generated from an IDL**, not hand-written: the proven tools are
  `wit-bindgen` (WIT), Mozilla's `uniffi`, `cbindgen`, `bindgen`, SWIG.
- Cost: zero at runtime, full speed, no extra megabytes.
- Risk: a segfault in guest code can take the process down, so unsafe guest code
  belongs in Tier 3.

**This is the tier where a "thing that reads the code and tells the machine what
to do" already exists** - it is an interface description plus a code generator.
We adopt it; we do not invent it.

### Tier 2 - WASM: the real universal answer

Almost every language can now compile to WebAssembly: C, C++, Rust, Go (TinyGo),
Zig, Swift, Kotlin, C#, Python (MicroPython / Pyodide), JS (QuickJS).

| Property | Why it matters here |
|---|---|
| One runtime for all languages | `wasmtime`/`wasmi`, ~1-5 MB in your binary |
| Sandboxed by construction | a plugin cannot read your files or crash your window |
| Deterministic size | guest is 10 KB-2 MB, not 200 MB |
| Portable | same module on Windows, Linux, macOS, ARM, wasm |
| Capability-based | guest gets only the host functions you grant it |

Cost, stated honestly: ~1.2-2x slower than native, no threads by default, no
direct OS access (by design), and toolchains vary in quality per language.

**This is the piece that makes "one solution, any language, clean output" true.**
A RIH app ships the app plus one 3 MB runtime; plugins add kilobytes.

### Tier 3 - process: the universal fallback

Any program, any language, no toolchain needed: `yt-dlp`, `ffmpeg`, `git`,
`ffprobe`, a Go daemon, a Node server, a Python script.

- Isolated: a crash cannot touch the UI.
- Zero integration effort for the app author.
- Cost: the guest runtime must be present on the machine (or bundled, which is
  where megabytes come back), plus IPC.

This is `docs/INTEROP.md`, already accepted.

---

## The one idea in here that nobody else has

**Our display list is a public, serialisable contract**
(`docs/layers/L3_RENDER.md`). That means a guest in any language can *draw into
the frame* without touching our internals:

```
guest (any language)  -->  DisplayList (bytes)  -->  host rasterizes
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

## Why not take any source file and compile it to the final binary?

> "In the end every language has to become 0s and 1s, so why not convert any file
> into the end product?"

True - and it is exactly where the difficulty starts, because **there is no single
set of 0s and 1s.** Three separate things must match before a binary runs:

| Layer | Differs by | Example |
|---|---|---|
| **Instruction set** | CPU architecture | x86-64 vs ARM64 vs RISC-V. An ARM binary on x86 is not slow, it is impossible. |
| **OS + object format + ABI** | operating system | Windows `PE`/`.exe`, Linux `ELF`, macOS `Mach-O`, Android `ELF` + bionic. Different syscalls, different loader, different calling convention. |
| **Runtime expectation** | language | Rust/C need nothing. Go needs its runtime. Python needs CPython. JS needs an engine. |

So "compile to the binary" is underspecified: *which* binary, for *which* CPU,
under *which* OS, expecting *which* runtime.

### And for interpreted languages there is no machine-code version to extract

This is the part most people miss:

- A **compiled** language (Rust, C, C++, Zig, Swift, Go) turns your *source* into
  machine code. Your program **is** the binary.
- An **interpreted** language (Python, JS, Ruby, PHP) does not. CPython is the
  binary. Your program is **text that the binary reads**. There is nothing to
  extract, because your program was never compiled.

That is why `PyInstaller` is 20-80 MB: it does not convert your Python into
machine code - it **bundles CPython and your source** and unpacks them at start.

### Four blockers to universal conversion

1. **Dynamic semantics resist ahead-of-time compilation.** `eval`, monkey-patching,
   duck typing, C extensions, decorators created at runtime. Tools exist (Nuitka,
   Cython, PyPy) but each restricts the language, needs type annotations, or ships
   a JIT - they do not generalise.
2. **ABI mismatch between compiled languages.** You cannot link a C++ object file
   into Rust unless the ABI matches: name mangling, exception model, allocator
   ownership, struct layout. This is why **the C ABI is the only universal
   contract**, and why every serious interop layer (Python's C API, the JVM's JNI,
   WASM's host functions) is defined in C terms.
3. **Licensing.** Transpiling GPL code into your app makes your app a derivative
   work. yt-dlp is Unlicense, but the general case is not safe.
4. **Correctness ownership.** A transpiled program is *your* bug surface now. The
   original authors cannot fix it.

Conclusion: **you cannot convert arbitrary code. You can only compile what has a
compiler, bundle what has a runtime, or invoke what is a program.** Those are the
three tiers, and each exists because one of these is the best available answer.

### Assignment table - which tier does a given piece of code belong in?

| Code | Tier | Reason |
|---|---|---|
| Rust crate, C library (SQLite, libpng) | **1 native** | compiles, stable C ABI, zero runtime cost |
| C++ library | **1 native**, via `extern "C"` shim | ABI needs a flat boundary |
| Zig / Swift / Go (`c-shared`) | **1 native** | can export C ABI |
| Python **library** | **2 WASM** (or 3) | no native ABI; WASM gives isolation and portability |
| Python **program** (`yt-dlp`) | **3 process** | it is a CLI app with its own dependency set |
| JS library | **2 WASM** (QuickJS) | no native ABI |
| Node **program**, a daemon | **3 process** | it is a server/CLI |
| .NET library | **2 WASM** (CoreCLR-WASM) or 3 | too heavy to link |
| any CLI tool | **3 process** | the original interface is the process |

That is why `yt-dlp` is Tier 3 and not Tier 1: it is a **program**, not a library,
with a Python dependency set, network behaviour, and its own release cadence. You
do not link it - you *run* it, read its stdout, and show progress.

### Why not write assembly directly?

Assembly is just machine code written as text - one line per instruction. So
"why not assembly" means "why not machine code". Three reasons:

1. **It is CPU-specific.** x86 assembly does not run on ARM. You would write the
   app once per architecture, per OS.
2. **It has no types, modules, generics or memory safety.** You would rebuild in
   hand what a compiler does automatically, and get it wrong.
3. **LLVM already beats humans at it.** Optimisation is a solved problem for 99 %
   of code, and it improves every year for free.

Rust reaches machine code through LLVM - and keeps the escape hatch:
`core::arch::asm!` for the rare hot loop, `#[target_feature]` for SIMD. We never
hand-write an app in assembly, and neither does anyone who has shipped a real one.

WASM, by contrast, is **portable** bytecode: not tied to any CPU, compiled by the
host at load time (JIT or ahead-of-time), and sandboxed by construction. It is
slower than native (~1.2-2x) and that is why it is Tier 2 for untrusted plugins
only - **never** for the app itself, which is native machine code.

---

## What this costs, and when

| Piece | Effort | When |
|---|---|---|
| Tier 3 (`rih::process`, sidecars in `rih dist`) | 2-3 weeks | v0.2 - needed for real apps anyway |
| Tier 2 host (`wasmtime` behind a feature, WIT interface) | 6-10 weeks | v0.3 |
| Tier 1 binding generation (adopt `wit-bindgen`/`uniffi`) | 2-4 weeks per target language | v0.4+, community-driven |
| Display-list-as-plugin-boundary | 3-4 weeks once Tier 2 exists | v0.4 |
| Language adapters (Python, JS, Go...) | weeks each | never by us - community |

**Not v1.** The core promise - a native, small, fast Rust app - does not depend on
any of it, and building it first would delay the thing that makes anyone care.

But two seams must exist from day one, and they already do:

1. **Display list is backend-agnostic** - done, L3.
2. **One wake path from anywhere to the UI** - `WakeHandle`, A7.

With those two, every tier plugs in later without redesign. Without them, none of
this is possible and no amount of work fixes it.

---

## What we refuse to claim

| Claim | Why not |
|---|---|
| "Any Python app becomes 300 KB" | CPython is 15 MB minimum. False. |
| "One binary, every language, full speed" | WASM costs 1.2-2x. False. |
| "Plugins can't slow the UI" | They can if you let them. Budgets, or it's false. |
| "We generate bindings for 20 languages" | Saturated promise. Adopt generators; let the community own adapters. |
| "It's a platform" | Still a framework (`docs/POSITIONING.md`). |

The version of this that is true:

> **RIH ships one small native app. Any code from any language can be attached to
> it - natively, as a sandboxed WASM plugin, or as a subprocess - without that
> language entering the app's process or the frame loop. Guests may even render
> into the frame by returning a display list.**

That is a complete architecture, it is buildable, and no existing framework has
all four properties at once.
