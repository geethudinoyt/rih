# Interop — host any language, speak only Rust

This file resolves the "multi-language" question permanently.

The confusion it removes:

| Question | Answer |
|---|---|
| Can I write a RIH app in Python? | No. App code is Rust. |
| Can my RIH app **use** Python, C, Go, Node, anything? | **Yes — that is a first-class feature.** |
| Do we ship language bindings? | No. Community may, outside the repo, after 1.0. |
| Do we ship interop? | **Yes, and it is part of the product.** |

The distinction is the whole point: **RIH hosts any language; it does not speak
any language.** Docker is written in Go and used from Python, Java, C# and shell
scripts — because you *invoke* it, you do not *link* it. Same model here.

---

## Why this is better than bindings

A binding puts foreign code **inside** your process. Interop keeps it **beside**
your process. For a UI framework that difference is decisive:

| | Bindings (PySide, PyQt) | Interop (sidecar / FFI) |
|---|---|---|
| Frame loop | shares a process with the GIL / runtime | untouched, stays at 60 fps |
| Crash in the other language | takes your UI down | isolated, you show an error |
| Version conflicts | one dependency set for everything | each tool brings its own |
| Build pipeline | bindings must exist for your platform | ships as a binary |
| Effort for us | N bindings × every API | one process/FFI story |
| `yt-dlp`, `ffmpeg`, Playwright, a model server | awkward | trivial |

A 4-second `yt-dlp` run must never cost a frame. In-process it does. As a
subprocess it cannot.

---

## The four mechanisms, and when each is correct

### 1. Subprocess — the default, and it covers 90 %

Any tool that is a binary or a CLI: `yt-dlp`, `ffmpeg`, `git`, `rg`, `pandoc`,
a Go tool, a Node tool, a Rust tool, a Python script.

```rust
let mut child = rih::process::Command::new("yt-dlp")
    .arg("-f").arg("best")
    .arg(url)
    .stdout(Stdio::piped())
    .spawn()?;

// progress lines arrive on the UI thread; the frame loop never blocks
for line in child.lines() {
    ui.update(|s| s.progress = parse(line));
}
```

Requirements this places on the framework — currently **none of it exists**:

- `rih::process`: spawn, pipe, read lines with backpressure, cancel, exit status.
- Delivery to the UI through the **`WakeHandle`** from `docs/APPS.md` (A5).
- `rih dist`: bundle sidecar binaries next to the app, per platform.
- Path resolution: dev (`target/`) vs installed (`Program Files`, `.app`, AppImage).
- Cancellation that kills the whole process tree (a cancelled download must not
  leave `ffmpeg` running).

### 2. FFI — for libraries, not tools

When the thing is a **library** with a C ABI: SQLite, libpng, a vendor SDK, a
model runtime's C API.

Rust does this natively: `extern "C"` + `bindgen`. Nothing to build. One rule:
FFI calls that can take longer than ~1 ms go on a worker thread and report back
through `WakeHandle`, never inline in a paint.

### 3. Embedded interpreter — rare, opt-in

PyO3 (Python in-process) or a JS engine. Correct only when the foreign code must
share memory with the UI at frame rate — e.g. a Python-implemented custom paint
callback. Everywhere else it is a mistake: the GIL, the object model, the crash
domain.

Policy: **example in the repo, never a dependency of a core crate.** Users who
need it add `pyo3` to their own `Cargo.toml`.

### 4. WASM plugins — for third-party extensions

Later. A guest module in a sandbox for user-installed extensions (themes,
widgets, Studio plugins). Gives the community an extension path that cannot
crash the host or link C. Not v1.

---

## The acceptance test that proves it

**The yt-dlp test.** A single-screen RIH app that:

1. takes a URL,
2. runs `yt-dlp` as a subprocess,
3. shows live progress from parsed stdout,
4. can cancel mid-download with no orphan process,
5. stays above 55 fps while a 4-second download runs,
6. ships with `rih dist` including the sidecar.

If that works, the interop story is proven and nobody ever has to ask "can RIH
use a Python library" again. It is also, not incidentally, a demo people
understand in five seconds.

---

## What we state publicly

> **RIH apps are Rust. They can use any tool, library or service from any
> language — as a subprocess, over FFI, or as a WASM plugin — without that
> language entering your app's process.**

That sentence is true, verifiable, and beats both competitors on their own terms:

- **vs Electron**: Electron puts your UI and your logic in one JS process with a
  browser attached. A crashing native module kills the window. RIH isolates.
- **vs Qt**: Qt's answer is bindings (PySide), which imports the GIL and the
  Python object model into the GUI process. RIH keeps them apart.
- **vs Flutter**: calling native or Python code means platform channels or FFI
  with no async story. RIH has one wake path for every language.

---

## What this does *not* mean

- It does not mean we ship Python/C#/Go bindings. Rejected in
  `docs/POSITIONING.md`, for reasons that still hold.
- It does not mean core crates take dependencies on other runtimes. L0–L3 stay
  dependency-free.
- It does not mean app logic can be written in Python. It cannot: the app is
  Rust, and the Rust part is what makes it fast, small and safe.
