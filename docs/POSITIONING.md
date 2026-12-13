# What RIH is, in one page

Written to end the recurring question "framework, toolkit, or platform?" and
"should we support Python?". Answer below is a decision, not a draft.

---

## The sentence

> **RIH is a Rust app framework. One Rust codebase compiles to native binaries
> on Windows, Linux, macOS, Android, iOS and the web. No VM, no webview, no
> garbage collector, no second language.**

Everything else in this repository exists to make that sentence true.

---

## The category words, and why we do not need one

| Word | What it actually implies | Fit |
|---|---|---|
| Library | You call it | Too small |
| Framework | It calls you; one language, structured UI layer | **Correct** |
| Toolkit | A set of parts you assemble | Flutter calls itself this despite being one language — the word is marketing, not architecture |
| Platform | Language-agnostic, owns compilation + packaging + ecosystem | Wrong. We do not own rustc, LLVM or crates.io |
| SDK | The bundle a developer installs (framework + CLI + docs) | Accurate for the *deliverable* |

**Decision: describe it as a framework. Say "SDK" for the thing you install.**
Do not call it a platform — that word promises an ecosystem we do not have yet.

But do not confuse the *category* with the *ambition*. The ambition is explicit:
**RIH is a Rust competitor to Qt and Electron.** §3 covers what that means and
where we actually win.

---

## 3. Qt and Electron — the market we are entering

Both are the reference points a buyer already knows. Stating the comparison
honestly is more persuasive than inventing a new category.

| | **Qt** | **Electron** | **RIH** |
|---|---|---|---|
| App language | C++ (QML/JS for UI) | JS/TS | **Rust** |
| Rendering | native, own | Chromium | native, own display list |
| Installer size | ~30–60 MB | **~120–250 MB** | target ≤ 8 MB |
| RAM, chat app | ~120 MB | **~300–500 MB** | target ≤ 80 MB |
| Cold start | ~300 ms | **~1.5–3 s** | target ≤ 300 ms |
| Widget set | huge, 30 years | the web | 20 + kits |
| Designer | Qt Designer, Qt Creator | none first-party | `rih-studio` (planned) |
| Bindings | PySide/PyQt, many | n/a (it *is* JS) | none by us; C ABI for shells |
| Licensing | LGPL / commercial | MIT (Chromium-sized) | MIT/Apache-2.0 |
| Ecosystem | Qt modules + C++ | **npm, huge** | crates.io + **interop** |
| Platform quirks handled | 30 years of them | the browser's | **years of work still ahead** |

### The wedge

> Electron apps pay 150 MB and 300 MB of RAM to render a chat window. Qt can do
> it in 15 MB but needs a C++ team and a licensing decision. RIH targets 8 MB in
> Rust, one codebase, no webview, no VM.

That is a position nobody occupies today. It is also testable — which is why
`docs/TARGETS.md` puts numbers on it and `docs/APPS.md` names the reference app.

### Interop *is* our ecosystem strategy

The gap against both competitors is ecosystem. The wrong response is to try to
beat npm and Qt's module catalogue on package count — that is a decade of
catching up.

The right response is `docs/INTEROP.md`: **a RIH app can use any tool, library or
service from any language** — `yt-dlp`, `ffmpeg`, `git`, PyTorch, a Go binary, a
Node tool — as a subprocess, over FFI, or as a WASM plugin.

That single property means:

- We do not need a Python binding, because we can *run* Python tools.
- We do not need a media-decoding module, because `ffmpeg` exists.
- We do not need an ML module, because a model server is a subprocess.
- A developer who needs something we lack is never blocked — which is exactly the
  objection that kills new frameworks.

Qt solved this with bindings (PySide) and Electron with node-gyp. We solve it
with process boundaries that keep the frame loop clean. That is a better answer,
and it is the one thing in this document that is genuinely ours to claim.

---

## The multi-language idea: rejected, and why

This comes up because Slint (Rust/C++/JS/Python) and Qt (C++ core, many
bindings) exist. Both are real. Neither is the model for us.

For RIH, multi-language bindings would break the three things that make it worth
building:

1. **The pitch is one language.** The entire advantage over Flutter is that app
   logic, UI, and engine are the same language with no boundary: no marshalling,
   no platform channels, no two-toolchain debugging. A Python binding reintroduces
   exactly that boundary — a GIL, a second object model, a second package
   ecosystem, and a second way for a bug to exist.
2. **It contradicts the device floor.** `docs/TARGETS.md` says a form app must run
   in 80 MB on a 4 GB 2019 phone. Python app logic cannot meet that. A binding
   that cannot hit the target is a support burden, not a feature.
3. **It multiplies the surface by N.** Every API change, doc page, test, error
   message and bug report exists N times. We are one agent loop and one person.
   This is the fastest known way to dilute a framework until nothing is finished.

There is also a category error in the usual pitch: a "language-agnostic public
API" means the API is defined by a C ABI, and every binding is a projection of
it. That is how Qt became a C++ framework with awkward bindings. We would rather
have one excellent Rust API than four mediocre projections.

---

## What we do keep from that idea

One thing is genuinely required, and we already need it for other reasons:

**A stable C ABI — internally, not as a public feature.**

| Consumer | Why it needs C ABI |
|---|---|
| Android shell (Kotlin + JNI) | no other way to enter an `Activity` |
| iOS shell (Swift) | no other way to enter a `UIApplicationDelegate` |
| Future third-party bindings | community-owned, never in the core |

Rules:

- The C ABI is **internal and unstable** until `1.0`. It is plumbing, not a
  product.
- Third-party bindings (Python, C#, Go, WASM hosts) are **welcome later** and
  live outside this repository. We do not ship them, document them, or support
  them.
- No binding may be a prerequisite for a core feature.

## The system-level claim

The chatbot message mentioned "system-level access" and "an assembly escape
hatch". Both are already true, for free, because the language is Rust:

- raw syscalls: `libc`, `windows-sys`, `nix` crates
- inline assembly: `core::arch::asm!`
- FFI to any C library: `extern "C"` + `bindgen`
- no sandbox, no VM, no permission model in the way

That is not a feature we build. It is a property of the language, and the right
way to state it is one line in the README, not a bullet in a feature list.

What we *do* own is the developer pipeline: `rih new`, `rih run --watch`,
`rih doctor`, `rih render --snapshot`, `rih schema`, `rih dist`. We own the
workflow, not the compiler. Pretending otherwise would be a lie rustc would
expose immediately.

---

## Comparison lines, stated honestly

| | Flutter | Slint | Qt | RIH |
|---|---|---|---|---|
| App language | Dart | Rust/C++/JS/Python | C++ (+bindings) | **Rust** |
| Own renderer | Skia/Impeller | yes | yes | yes (software; wgpu later) |
| VM / GC | Dart VM, GC | none | none | **none** |
| Webview | no | no | optional | **never** |
| Platforms | 6, mature | desktop + MCU | desktop + mobile | desktop first, then mobile/web |
| Widget catalogue | ~200 | small | huge | ~20 + kits |
| Maturity | 10 years | 3 years | 30 years | prototype |

RIH is closest to Slint in architecture and closest to Flutter in ambition. It is
not Qt, and it will not be multi-language.

---

## One-line answers to repeated questions

- **Own language?** No. Rust is the language. A UI macro/DSL later, maybe.
- **Python / JS / C# bindings?** Not by us. Community, later, outside the repo.
- **Own compiler?** No. `cargo` and `rustc` are the pipeline.
- **Own GPU stack?** No. `wgpu`. Own the display list and the software rasterizer.
- **Own text stack?** No. `cosmic-text`. Own the contracts and caching.
- **Own widget catalogue?** No. 20 primitives; Material-class kits are separate
  crates, by us later or by anyone.
- **Assembly escape hatch?** Already there via Rust. Not a feature to build.
- **Is it a platform?** No. Stop saying that.
