# Complete apps, not UI shells

A framework is not judged by its renderer. It is judged by whether a **complete
app** — login, network, database, images, notifications, updates — can be built
with it and runs well on a cheap phone.

This file is the checklist for that. If a row has no answer, the framework is
incomplete, regardless of how green CI is.

---

## The test app

Pick one and build it for real. Until it exists, every claim is a guess.

**Target: a chat client** (Discord-shaped, no voice). It exercises almost
everything a real app needs, and nothing in it is a demo feature:

| Screen / feature | Needs |
|---|---|
| Sign in | HTTPS, OAuth browser flow, secure token storage, deep link callback |
| Guild / channel list | SQLite cache, virtualised list |
| Message list (10k messages) | Virtualised list with recycling, image thumbnails, text shaping |
| Send message | WebSocket, optimistic UI, retry queue |
| Presence, typing | WebSocket push → UI update from a background thread |
| Upload attachment | multipart HTTP, file picker, image decode + resize |
| Notifications | OS toast, tray badge, click → focus window |
| Settings | forms, persistence, theme switch (light/dark/system) |
| Updates | signed download, restart |
| Multi-window | second window sharing state |

Voice/video is explicitly out: that is WebRTC, we borrow it later or never.

---

## Who provides what

The rule: **we integrate, we do not reimplement** anything that already has a
strong crate. We *do* own everything the developer touches.

| Capability | Provided by | RIH's job |
|---|---|---|
| Window, input, DPI | `winit` | translate to RIH events; own lifecycle |
| GPU | `wgpu` (later) | display-list backend |
| Text shaping | `cosmic-text` | contracts, validation, caching |
| Screen readers | `accesskit` | semantic tree → bridge |
| **Async runtime** | `tokio` in apps; none in core | **wake path from task → UI** |
| HTTP / WebSocket | `reqwest`, `tokio-tungstenite` | run on RIH's async handle |
| JSON / serialisation | `serde` | nothing |
| Database | `rusqlite`, `sled` | nothing |
| Images | `image`, `resvg` | decode → texture/bitmap in the display list |
| Audio | `cpal`, `rodio` | nothing |
| TLS | `rustls` | nothing |
| File dialogs | OS (`rfd` or native) | one API across three OSes |
| Notifications / tray | OS | one API, graceful degradation on web |
| Clipboard, drag & drop | OS | already in `rih-widgets` |
| Deep links / single instance | OS | registration + delivery to the app |
| Auto-update | ours (signed manifest) | `rih dist --update` |
| Crash reporting | `tracing` + our hook | one hook, pluggable backend |
| Web | wasm-bindgen + canvas | same display list |
| Mobile shell | ~200 lines Kotlin / Swift | JNI / C ABI, surface + input |

Everything in the right column is work we cannot buy. Everything in the middle
column is work we must not redo.

---

## The gap that blocks complete apps today

`rih-desktop` runs a **synchronous** `winit` event loop. Background work can only
reach the UI by sending a user event through `EventLoopProxy`
(`crates/rih-desktop/src/lib.rs:22,61,453`). That is a workable foundation — it
is exactly the wake mechanism a network task needs — but there is no defined
contract for it, and no way for an app to await anything inside a frame.

A calculator needs none of this. A chat client needs all of it.

**Decision required before L4 grows:**

| Option | What it means | Cost | Verdict |
|---|---|---|---|
| A | `rih::spawn` on a thread pool; results arrive as UI events | small | default, zero deps |
| B | `tokio` inside the core; `LocalSet` on the event loop | medium | couples core to an async runtime |
| C | App owns the runtime; RIH exposes a `WakeHandle` | small | **recommended** |

C keeps L0–L3 dependency-free (the rule in `docs/LAYERS.md`) while letting any
app choose tokio, smol, or std threads. The API is one type:

```rust
/// Obtained from the app. `Send + Sync + Clone`. Calling it schedules a UI tick.
pub struct WakeHandle(/* ... */);
impl WakeHandle {
    pub fn wake(&self) -> Result<(), WakeError>;
}
```

Then `rih::spawn(async move { let data = fetch().await; ui.send(Msg::Loaded(data)); })`
works with whatever runtime the app already uses.

---

## The five decisions that cannot be deferred

Verification can wait for a finished product. **Architecture cannot**, because
these five are unretrofittable once 150k lines sit on top of them.

| # | Decision | Why it cannot wait | Status |
|---|---|---|---|
| 1 | Logical vs physical pixels everywhere | Layout, hit testing, text metrics and images all encode a choice. Changing it later touches every crate. | **done** — `scale_factor` threaded through `rih-desktop` |
| 2 | Async wake path (§ above) | Every app-level feature depends on it. Retrofitting means rewriting the event loop and every widget that starts work. | **open** — decide before L4 |
| 3 | Display list is backend-agnostic | Mobile cannot present a software framebuffer; if the list leaks rasterizer assumptions, there is no mobile. | **in progress** — A4 (`docs/layers/L3_RENDER.md`) |
| 4 | Semantic tree completeness (roles, values, actions, focus) | The OS bridge is replaceable; the tree is not. Widgets written without semantics must be rewritten to add it. | **partly** — nodes exist, coverage unproven |
| 5 | Declarative authoring layer | 20 widgets written retained-only cannot be given a declarative API later without a second widget set. | **open** — `docs/COMPARISON.md` §8 |

Everything else — NVDA passes, real phones, store review, driver bugs — can be
verified at the end, exactly as you said. These five cannot.

---

## What "done" means

The framework is done when the test app:

1. builds with `rih new chat && cd chat && rih run` on a clean machine,
2. scrolls 10,000 messages at 60 fps on the floor device in `docs/TARGETS.md`,
3. survives a network drop, a sleep/wake, and a theme change without a restart,
4. is fully usable with a screen reader and a keyboard only,
5. ships as an installer on three desktops and a signed APK,
6. and the whole thing is under 15 MB.

Not one of those is a renderer feature. All of them are the product.

---

## 150k lines — what it does and does not buy

150k lines is the right order of magnitude for a framework core: it is more than
a widget library and far less than an engine that contains its own renderer, VM,
text stack, widget catalogue and five embedders.

But lines do not compete. **These do:**

- a complete app that runs at 60 fps on a ₹15,000 phone,
- a developer who ships in a week,
- boring platform services that just work,
- errors that tell you what to do,
- and a binary small enough that nobody notices it.

The fastest way to lose is to build 150k lines of beautiful engine that cannot
host a chat client. The fastest way to win is to build the chat client *with* the
engine, in public, from month three.
