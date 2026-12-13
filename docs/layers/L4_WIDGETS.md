# L4 Widgets audit

**Scope:** `crates/rih-widgets` (widget/runtime implementation and tests) plus the widget-facing desktop event loop in `crates/rih-desktop/src/lib.rs`, at base `6f9df3d`. The widgets crate has five standard widgets and a retained `UiApp`; desktop synchronously translates Winit events and paints software frames. The fixes here address focus transfer after replacing a widget at a retained path, and stale IME-composition state after an empty preedit. Rust tests/builds could not be run because Cargo/rustc are unavailable in this environment. No widget-tree redesign or async/declarative implementation is included.

## Public API inventory

| Public item | Contract / source |
|---|---|
| Module/re-exports | Public modules `button`, `canvas`, `container`, `text`, `text_field`; root re-exports `Button`, `CustomCanvas`, `Container`, `Text`, `TextField` (`crates/rih-widgets/src/lib.rs:3-13`). |
| `Clipboard` | `read_text(&mut self) -> Option<String>`, `write_text(&mut self, &str) -> bool`; provider failure is nonfatal (`src/lib.rs:19-24`). |
| `Widget` | Required `id`, `layout_style`, `paint`, `on_event -> bool`, `semantic`; default hooks for focus, IME area, semantic actions/value, clipboard and children (`src/lib.rs:26-76`). `on_event == true` means handled for routing; it is not returned to the OS. |
| `FrameOutput` | Public `display_list` and `semantic_root` (`src/lib.rs:78-83`). |
| `UiApp` | `new`, clipboard install/replace, `render_frame`, `ime_cursor_area`, `dispatch_event`, `set_value`, `perform_action` (`src/lib.rs:85-327`). It owns a private boxed root, layout tree/maps, positional focus state and optional clipboard (`src/lib.rs:85-94`). |
| `Button` | Public id/label/layout/paint state fields; `new`, `on_click`, `with_accessible_description`; `Widget` event/focus/action/semantic implementation (`src/button.rs:14-74`, `76-210`). |
| `Container` | Public id/style/background/radius/border/shadows/backdrop/children; accessible label/description are private. `new`, `with_style`, `with_background`, `with_radius`, `with_child`, accessible-name builders; `Widget` implementation (`src/container.rs:12-73`, `75-116`). |
| `Text` | Public id/content/color/font_size/shaped layout/style; `new`, `with_color`, `with_size`, `with_layout`; `Widget` implementation (`src/text.rs:10-53`, `55-96`). |
| `TextField` | Public id/value/placeholder/style/colors/focused; cursor, selection, composition, handlers, shaper and cache are private. `new`, placeholder/accessibility/style/shaper/text-style/change builders, `set_value`; `Widget` IME/edit/clipboard/focus/semantic hooks (`src/text_field.rs:33-61`, `63-182`, `627-1005`). Text positions are UTF-8 byte offsets maintained at grapheme boundaries. |
| `CustomCanvas` | Public id/style and private draw callback; `new`, accessible label/description builders; callback paints into a `DisplayList` (`src/canvas.rs:9-50`, `52-75`). |
| `Scrollable` | Single-child viewport with configured content height, clamped offset/`visible_range`, wheel and focused keyboard scrolling; wraps child painting in clip and translation scopes and draws a proportional rounded scrollbar only when needed (`src/scrollable.rs`). |
| Desktop entry points | `DesktopOptions { title,width,height }` and `Default`; opaque `DesktopError` with `Display`/`Error`; blocking `run(UiApp, DesktopOptions)`; feature-gated hidden `run_ci_smoke` (`crates/rih-desktop/src/lib.rs:27-79`, `81-139`). There is no public general user-event/wake API. |

## Event order and consumption

### Platform ingress

The desktop loop is synchronous and handles only events for its one current `WindowId` (`crates/rih-desktop/src/lib.rs:440-487`). It converts each OS event and immediately calls `DesktopRunner::handle_input`, which synchronously calls `UiApp::dispatch_event` and then requests a redraw; the returned handled flag is ignored by desktop/Winit (`src/lib.rs:245-250`, `desktop/src/lib.rs:245-250`). A redraw calls `present_frame`, which lays out, rebuilds, rasterizes and presents (`desktop/src/lib.rs:252-368`).

- Physical pointer positions and pixel-wheel deltas are divided by the active DPI factor; line-wheel deltas are forwarded in Winit line units. Mouse uses pointer id 0 and requires a last cursor position for button events; touches use Winit touch IDs. Mouse buttons other than left/right/middle are discarded (`desktop/src/lib.rs:504-561`, `619-682`).
- Modifier changes update a stored snapshot but are not dispatched as a `rih_core::Event` (`desktop/src/lib.rs:563-565`). Resize dispatches logical `Resized` immediately using the current scale, then asks for redraw; scale-factor change itself only changes scale and requests redraw (`desktop/src/lib.rs:494-503`, `417-424`).

### Widget routing

`UiApp` refuses all events before the first `render_frame` (`crates/rih-widgets/src/lib.rs:235-238`). For ordinary routing, each parent visits children in reverse child/insertion order (reverse paint/sibling order), then may receive the event itself. This is child-first, not capture/bubble phases. A handled child stops siblings and parent for non-broadcast events. `PointerMove`, `PointerLeave`, `FocusChanged`, and `Resized` are broadcast to all children in reverse order; if any child handles one, the parent is skipped. Bounds are supplied to each widget, but routing itself does not filter nodes by bounds (`src/lib.rs:519-567`).

| Event | Exact order / consumption |
|---|---|
| Pointer down/up/cancel | For primary `PointerDown`, `UiApp` first finds focusable widgets whose own layout rect contains the point, searches in reverse focus-target order, and changes focus before dispatch. Then descendants receive the event in reverse sibling order; their own handler checks bounds/pointer ID/button. First handled child stops propagation (`src/lib.rs:254-273`, `504-567`). There is no capture phase or automatic ancestor-clip hit-test. |
| Pointer move/leave | Broadcast to all descendants reverse order, then parent only if no child handled. `Button` updates hover but returns false; `TextField` handles only a matching active drag pointer (`button.rs:115-158`, `text_field.rs:864-887`). |
| Scroll | Ordinary child-first reverse order, stopping at the first true handler; no built-in scroll widget in this crate. |
| Key | Desktop emits `Event::Key` first. Before tree dispatch, `UiApp` tries Ctrl/Meta+C/X/V against the focused clipboard-capable widget; if that route is eligible it returns handled even if clipboard I/O/selection does nothing. Next, unmodified Tab is always consumed; only a nonrepeat press advances focus and Shift reverses it. Other keys go through ordinary child-first routing; widgets gate on their own `focused` state (`widgets/src/lib.rs:184-250`, `button.rs:159-175`, `text_field.rs:430-551`). |
| Text from keyboard | After dispatching `Key`, desktop may emit a separate `TextInput`. It does so only on key press with nonempty Winit text and no Ctrl/Alt/Meta and no active IME composition (`desktop/src/lib.rs:566-586`, `628-635`). Thus Key is observed before the paired TextInput. |
| IME | `Enabled` clears composition and sends empty `ImePreedit`; `Preedit` updates composition-active state and sends preedit; `Commit` clears active state and sends `TextInput`; `Disabled` clears and sends empty preedit (`desktop/src/lib.rs:588-605`). Empty preedit cancels the TextField's visual composition; composition keyboard text is suppressed until it ends (`text_field.rs:888-905`). |
| Focus/close | Window focus changes update desktop focus state; loss clears desktop IME-active state and sends `FocusChanged(false)`, gain sends `FocusChanged(true)`. Focus changes broadcast. Close sends `CloseRequested` then desktop exits regardless of widget handling (`desktop/src/lib.rs:606-613`, `490-493`). |

### Focus and text-input details

`TextField` handles `TextInput`, `ImePreedit` and key editing only while its `focused` flag is true. Preedit replaces the selection visually but does not mutate committed `value`; commit arrives as `TextInput`. On focus loss it clears selection anchor, preedit and drag pointer but retains committed value and cursor. Button focus loss clears pressed/hover state; focus itself is controlled separately by `set_focused` (`text_field.rs:841-920`, `button.rs:152-190`). Desktop updates OS IME permission/candidate rectangle during the next presented frame, using `window_focused && ime_cursor_area.is_some()` (`desktop/src/lib.rs:293-307`).

## Focus model

- Focus is a single `Option<Vec<usize>>` child-index path from the root; it is not a parent/child focus chain. `set_focus_path` walks the whole tree and calls `set_focused(true)` only for the exact path; all other nodes receive false (`crates/rih-widgets/src/lib.rs:324-331`, `426-433`). The current fix also remembers that focused node's `id` and refuses to transfer focus to a different id that later occupies the same path.
- Tab order is depth-first pre-order over `Widget::children()` insertion order, filtering only `is_focusable`; it is not sorted by geometry, z-order or semantic order. Tab and Shift+Tab wrap; no current focus means first/last respectively. Empty target set clears focus (`src/lib.rs:303-321`, `373-418`).
- Nesting is represented by child-index paths. Focusable containers and focusable descendants would both enter the sequence; the stock `Container` is not focusable, `Button` and `TextField` are. Pointer focus picks the last focus target in pre-order whose own rectangle contains the point (`src/lib.rs:254-262`, `391-409`).
- `perform_action(id, Focus)` searches by first matching widget ID and focuses it only if focusable; `set_value`/other semantic actions similarly use first depth-first matching ID (`src/lib.rs:275-301`, `329-371`). IDs are documented as needing uniqueness but the tree does not enforce uniqueness.
- Across ordinary frame rebuilds focus survives if the same id remains at the same path and remains focusable. If that path disappears or changes identity it is cleared; the current implementation does not search/rebase focus by ID when a widget moves to another path. Window focus loss is different: logical widget focus path is preserved, while per-widget transient composition/press/drag state is cleared. Gain therefore restores the same logical focus automatically without a new Tab/pointer action.

## Rebuild model and cache invariant

**Desired invariant:** if widget state, tree structure, viewport and layout inputs are unchanged, a redraw should reuse computed layout and any valid display-list/semantic output; input or state changes should invalidate only affected derived data.

**Actual behavior / violations:** every desktop `RedrawRequested` calls `present_frame`, and every `UiApp::render_frame` discards the old `LayoutTree`, clears/rebuilds preorder node maps/subtree sizes, recomputes the full layout, recollects focus targets, allocates a new `DisplayList`, and repaints/recreates the full semantic tree (`desktop/src/lib.rs:252-254`, `287-316`; `widgets/src/lib.rs:130-173`, `420-471`). `handle_input` requests redraw after every input, even when the event returns false; spontaneous OS redraws also do a full rebuild (`desktop/src/lib.rs:245-250`). There is no dirty bit, retained layout cache, display-list cache, or semantic-tree cache.

Widget object state itself is retained inside `UiApp`: button state/callbacks, text-field value/cursor/undo history, canvas callback, and container children remain. `TextField` separately retains one shaped layout cache keyed by source text; builder changes to shaper/text style clear it, while each paint may reuse the same shaped source (`text_field.rs:58`, `133-153`, `276-303`). The desktop `Rasterizer` retains layer/filter scratch, but the logical list and `scaled_list` are cloned/recreated for each frame (`desktop/src/lib.rs:159-183`, `308-316`). Dynamic content in `CustomCanvas` is re-invoked during every paint (`canvas.rs:61-63`).

## Threading contract and UI-thread boundary

`Widget` and `Clipboard` have no `Send`/`Sync` supertraits; `UiApp` stores `Box<dyn Widget>` and `Box<dyn Clipboard>` with no such bounds (`crates/rih-widgets/src/lib.rs:21-76`, `85-94`). Stock button/canvas callbacks are `Box<dyn FnMut()>` / `Box<dyn Fn(Rect, &mut DisplayList)>`, also without `Send`/`Sync` (`button.rs:12`, `canvas.rs:9`). `TextField` contains `RefCell` and `Arc<dyn TextShaper>` where `TextShaper` itself has no `Send`/`Sync` bounds (`text_field.rs:3-4`, `36-61`; `rih-text/src/lib.rs:690-699`). Core `Signal<T>` uses `Rc<RefCell<_>>` and `Rc<dyn Fn()>`, so it is neither a cross-thread signal nor a wake mechanism (`rih-core/src/reactive.rs:3-16`, `34-78`). Therefore an ordinary `UiApp`/widget tree cannot be moved into or mutated by a background thread under Rust's safe type system.

`run` consumes `UiApp`; `DesktopRunner` owns it and all widget event/render/clipboard callbacks run on the Winit event-loop thread (`crates/rih-desktop/src/lib.rs:61-79`, `159-184`, `440-617`). `EventLoopProxy` can post `DesktopUserEvent` across threads, but that event type is private and the proxy is exposed only inside `ci-smoke` code; there is no app-facing channel/wake API (`src/lib.rs:21-23`, `141-145`, `453-474`). The safe boundary today is: background code may own its own `Send` data/channel; only the event-loop thread may call `UiApp`/widget methods. The `rih-widgets` manifest has no async runtime and its direct dependencies are core/layout/render/text plus unicode segmentation (`crates/rih-widgets/Cargo.toml:1-17`).

## ASYNC WAKE PROPOSAL (API sketch only; not implemented)

Follow `docs/APPS.md`'s option C: keep tokio/smol/std-thread choice in the app and put a tiny proxy wrapper only in the desktop platform crate. The app owns a thread-safe channel for messages; a worker sends data then calls `wake()`. The event loop invokes `on_wake` on the UI thread so it can drain that channel and update UI safely. No runtime, executor, or new L0-L3 dependency is introduced.

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeError {
    EventLoopClosed,
}

#[derive(Clone)]
pub struct WakeHandle { /* opaque EventLoopProxy wrapper */ }

impl WakeHandle {
    pub fn wake(&self) -> Result<(), WakeError>;
}

pub fn run_with_wake(
    app: UiApp,
    options: DesktopOptions,
    on_start: impl FnOnce(WakeHandle) + 'static,
    on_wake: impl FnMut(&mut UiApp) + 'static,
) -> Result<(), DesktopError>;
```

`on_start` runs on the UI thread once the proxy exists and can start an app-owned runtime/thread; `on_wake` runs on the UI thread for each wake and can drain app-owned messages. Worker tasks never receive `&mut UiApp`. The proposal touches exactly `crates/rih-desktop/src/lib.rs`: public `WakeHandle`/`WakeError`, private `DesktopUserEvent` wake variant, `DesktopRunner` callback state, `run`/new `run_with_wake`, and `ApplicationHandler::resumed`/`user_event`. It need not change `rih-core::Event`, `Signal`, `UiApp`, widget APIs, `Cargo.toml`, or any L0-L3 crate. Platform peers can later provide analogous handles without changing the lower-layer contract. Tradeoffs: messages need an app-owned channel and explicit drain policy; wake bursts should coalesce; callbacks must stay short; the synchronous loop still cannot `await` inside a frame; closed-loop errors must be handled.

## RETAINED VS DECLARATIVE (proposal only; no tree redesign)

Keep `Widget`/`UiApp` as the runtime and add an optional `ui!` macro in `rih-widgets` that expands declarative nested syntax into the existing `Container`, `Text`, `TextField` and `Button` constructors plus `with_child` calls. The macro owns no state and adds no parallel widget hierarchy. Existing retained constructors remain available for custom widgets/canvases and stateful controls.

Illustrative proposed application code (the `ui!` syntax below is not implemented):

```rust
let root = ui! {
    column(id: "chat", gap: 12.0, padding: 16.0) {
        text(id: "title", value: "Team chat", size: 22.0);
        row(id: "toolbar", gap: 8.0) {
            text(id: "room", value: "# general", size: 14.0);
            button(id: "refresh", label: "Refresh", on_click: refresh);
        }
        column(id: "messages", gap: 6.0) {
            text(id: "m1", value: "Welcome back", size: 14.0);
            text(id: "m2", value: "The build is ready", size: 14.0);
        }
        text_field(
            id: "draft",
            value: "",
            placeholder: "Message #general",
            accessible_label: "Message",
            on_change: save_draft,
        );
        row(id: "actions", gap: 8.0) {
            button(id: "send", label: "Send", on_click: send_message);
            button(id: "attach", label: "Attach", on_click: pick_file);
        }
    }
};
let mut app = UiApp::new(root);
let first_frame = app.render_frame(viewport);
```

Proposed public surface is one `ui!` macro exported from `rih-widgets/src/lib.rs`, implemented in a new `rih-widgets/src/declarative.rs`; each node lowers directly to the current widget type and returned `Container` tree. It is syntax sugar, not a reactive diff engine: local TextField selection/undo/focus stay retained while the tree instance lives, but conditionally changing children still requires an application rebuild/replacement strategy. A macro gives concise composition and compile-time type checking, but adds DSL diagnostics/grammar complexity and can obscure constructor details; closures still need `'static` captures, and there is no keyed reconciliation, implicit state model, or lifecycle guarantee. Avoid adding a second declarative runtime/tree until real chat-app needs demonstrate it.

## Risk-ranked gaps

1. **High — Full-tree work per redraw has no dirty/caching/virtualization path.** Layout is thrown away, all widget nodes are rebuilt and painted, semantic nodes are recreated, and event routing allocates child-start vectors; a 10k-message chat list cannot be made efficient by the current standard containers alone (`crates/rih-widgets/src/lib.rs:130-173`, `420-471`, `504-567`; `crates/rih-desktop/src/lib.rs:245-250`, `287-338`).
2. **High — No app-facing async wake/message bridge.** Desktop's proxy user event is private and CI-only, while `UiApp`, `Widget`, callbacks and `Signal` are not `Send`/`Sync`; background push updates cannot safely reach the UI today (`crates/rih-desktop/src/lib.rs:21-23`, `141-145`, `453-474`; `crates/rih-widgets/src/lib.rs:21-32`, `85-94`; `crates/rih-core/src/reactive.rs:3-16`).
3. **High — Focus identity depends on path and IDs are not validated unique.** Moving a focused node to another path clears focus; duplicate IDs make action/set-value lookup first-match ambiguous. The added guard prevents slot-based transfer only when the occupant has a different ID (`crates/rih-widgets/src/lib.rs:144-151`, `275-301`, `303-327`, `329-344`).
4. **Medium — Event propagation has no capture phase, bounds pruning or clip-aware hit testing.** Every node receives normal events until handled; pointer-to-focus tests widget rectangles without ancestor clipping; a parent with a handler is skipped if any broadcast child reports handled (`crates/rih-widgets/src/lib.rs:254-273`, `391-418`, `504-567`).
5. **Medium — Focus loss is split between window and logical focus.** `FocusChanged(false)` cancels transient widget state but leaves logical focused path/widget flags set for restoration; custom widgets must understand this distinction. Desktop exits on close regardless of event handling (`crates/rih-widgets/src/text_field.rs:899-920`, `crates/rih-widgets/src/button.rs:152-190`, `crates/rih-desktop/src/lib.rs:490-493`, `606-613`).
6. **Medium — Accessibility validation is weaker than accessibility readiness.** Debug builds call `validate_tree`, not `validate_accessible_tree`; unnamed controls can reach output unless applications validate separately (`crates/rih-widgets/src/lib.rs:161-164`, `446-471`; semantic rules `crates/rih-render/src/semantic.rs:120-230`).
7. **Lower — Widget and callback panics are not contained at the event-loop boundary.** User `paint`, `on_event`, semantic construction, `FnMut` handlers and canvas draw callbacks execute directly; invalid semantic tree also panics in debug (`crates/rih-widgets/src/lib.rs:27-32`, `152-164`, `446-471`; `crates/rih-widgets/src/button.rs:217-221`; `crates/rih-widgets/src/canvas.rs:61-63`).

## Audit fixes

- Focus path restoration now also checks the stored focused widget ID before preserving focus through `render_frame`; a regression replaces the widget at the same child slot and verifies focus is not transferred to the replacement (`crates/rih-widgets/src/lib.rs`, `rebuilding_after_focus_replacement_does_not_transfer_focus_by_slot`).
- Desktop now sets `ime_composing` from every preedit payload, so an empty preedit clears composition; a regression checks that subsequent plain key text is eligible for forwarding (`crates/rih-desktop/src/lib.rs`, `empty_ime_preedit_ends_composition_and_reenables_key_text`).

Cargo/rustc tests are unavailable in this environment; no test pass is claimed. No wgpu, async runtime, declarative macro, or widget-tree redesign was added.
