# L0 Core audit

**Scope:** `crates/rih-core` at `4a19ffc` (361 Rust source lines across `lib.rs`, `color.rs`, `geometry.rs`, `reactive.rs`, and `event.rs`). This audit does not inspect or change higher-layer implementation. The crate is an internal/experimental `0.1.0` foundation, not a frozen compatibility contract.

## Public API inventory

The crate has no external dependencies and re-exports its primitives from the crate root; the four modules are also public.

| API | Public surface |
|---|---|
| `color::Color` / `Color` | Public `r/g/b/a: f32` fields; `TRANSPARENT`, `BLACK`, `WHITE`; `rgb`, `rgba`, `from_hex`, `lerp`, `to_rgba8`. |
| `geometry::Point` / `Point` | Public `x/y: f32`; `ZERO`, `new`, `offset`. |
| `geometry::Size` / `Size` | Public `width/height: f32`; `ZERO`, `new`. |
| `geometry::Rect` / `Rect` | Public `origin: Point`, `size: Size`; `ZERO`, `new`, `min_x`, `min_y`, `max_x`, `max_y`, `contains`, `intersect`. |
| `reactive::Signal<T>` / `Signal<T>` | `new`, shared `Clone`, `Debug` for `T: Debug`, `subscribe`, `set`, `update`, `with`, and `get` for `T: Clone`. The inner storage/listeners are private. |
| `event` / root event re-exports | `PointerKind::{Mouse,Touch,Pen}`, `PointerButton::{Primary,Secondary,Middle}`, `Modifiers`, `PointerEvent`, `KeyEvent`, and `Event::{PointerDown,PointerMove,PointerUp,PointerCancel,PointerLeave,Scroll,Key,TextInput,ImePreedit,Resized,FocusChanged,CloseRequested}`. All payload fields are public. |

## What callers can rely on today

- Geometry uses `f32` logical-pixel coordinates. Constructors and public fields do not validate finiteness, sign, range, or units beyond that convention.
- `Rect::contains` includes all four edges. A shared edge can therefore be contained by both neighboring rectangles. Zero-area rectangles can contain their one coincident point; `intersect` requires strictly positive overlap on both axes, so edge-only and zero-area overlaps return `None`.
- `Color` is described as normalized RGBA, but public fields and `rgb`/`rgba` accept any `f32`. `from_hex` reads the low 24 bits as `0xRRGGBB`; `to_rgba8` clamps components to `[0,1]` and rounds to the nearest byte. `lerp` clamps finite `t` to `[0,1]`.
- Cloned `Signal`s share one `Rc<RefCell<_>>`. Updates are synchronous and notify every callback in subscription order; callbacks are not de-duplicated by value. `get` clones `T`; `with` borrows it; `update` mutates it before notification. There is no unsubscribe, disposal token, thread safety, or callback error channel. `Signal` is intentionally local/single-threaded (`!Send`/`!Sync`).
- Event structs/enums are transport values, not validated events. Empty keys/text, arbitrary IDs, non-finite positions/deltas/sizes, and inconsistent device/button combinations can be constructed by callers.

These are observed implementation behaviors, not yet a semver-stable promise. Public fields mean downstream code can bypass any convention in the prose.

## Panic and overflow audit

### Panic paths reachable through public API

1. **Reentrant signal access from `Signal::update` / `Signal::with` closures:** `update` holds a mutable `RefCell` borrow while invoking its closure; `with` holds a shared borrow while invoking its closure. Calling a conflicting operation (for example `get` or `set`) or formatting the same signal inside either closure can panic on a `RefCell` borrow. `update` cannot roll back partial mutation if its closure panics; unwinding releases the borrow but skips notification.
2. **Subscriber callback panics:** `set`/`update` call subscribers synchronously. A callback panic propagates to the updater, stops remaining callbacks, and does not provide isolation or an error result.
3. **Subscriber reentrancy (fixed on this branch):** the old notifier called listeners while holding a shared borrow of the listener list; a callback that called `set`, `update`, or `subscribe` on the same signal triggered a `RefCell` borrow panic. Listener handles are now `Rc` and notification iterates a cloned callback snapshot, with a regression test for subscribing and setting from a callback. Reentrant updates still nest notifications; an unbounded callback/update feedback cycle can exhaust the stack or run forever.
4. User-provided `T::clone`, `Debug`, callback, or update closures can themselves panic; the crate neither catches nor converts those panics.

There are no explicit `unwrap`, `expect`, array indices, or integer arithmetic overflow panics in the audited L0 code. `from_hex` uses bounded shifts/masks. `f32::clamp` in `Color` uses fixed valid bounds; NaN comparisons leave NaN unchanged rather than panicking.

### Floating-point overflow / invalid values

- Before this branch's fix, `Color::lerp` computed `(other - self) * t`; opposite finite extreme components (for example `-f32::MAX` to `f32::MAX`) overflowed the difference to infinity and produced incorrect infinite midpoints. It now computes a weighted sum, covered by a finite-extremes regression. This addresses finite interpolation extremes; non-finite component inputs and NaN `t` are still not normalized.
- `Point::offset`, `Rect::max_x/max_y`, and the endpoint/extent arithmetic in `Rect::intersect` use ordinary `f32` addition/subtraction. Large finite values can produce infinities; NaN/infinity inputs can make results non-finite or surprising. There is no checked/saturating geometry API or validity predicate in L0.
- `to_rgba8` applies float clamping before casts; Rust's float-to-integer cast saturates, and NaN converts to zero. This prevents cast overflow but does not make the original `Color` valid.
- Integer/pointer IDs are opaque values; L0 does not increment them or compute with them, so there is no ID overflow path here.

## Property-test gaps

There is no property-testing dependency or fuzz target. Current tests are three narrow unit cases (color hex/byte conversion, rectangle hit/intersection, signal notification) plus two regressions added by this audit. Missing high-value properties:

- Geometry: for finite normalized positive rectangles, intersection is contained in both inputs, has positive dimensions, is symmetric up to representation, and never returns non-finite output; translation and boundary/adjacency laws; explicit behavior for NaN, infinities, negative sizes, zero sizes, and arithmetic extremes.
- Color: `to_rgba8` always yields bytes; `from_hex` maps all low-24-bit values exactly; finite in-range interpolation endpoints and convex bounds; behavior for NaN/infinite channels and NaN `t`; error-free interpolation near numeric extremes.
- Signal: callback order, clone-sharing, subscription during notification, reentrant updates, nested-notification ordering, callback panic behavior, and mutation/borrow reentrancy. In particular, the current reentrant test proves the former panic is gone but does not establish a complete event-loop/feedback policy.
- Events: value equality/clone preservation and boundary-value cases; there are no core-specific event tests. Since events are inert data carriers, end-to-end translation belongs to platform-layer tests too.

A deterministic table/loop test can cover bounded invariants without adding a dependency; property/fuzz infrastructure remains a layer-freeze gate.

## Risk-ordered gap list

1. **High — Signal reentrancy contract is incomplete.** Callback list mutation/update no longer causes the notifier's `RefCell` panic, but `update` closures still run under a mutable borrow, callbacks can panic through callers, and reentrant notifications recurse. Specify and test ordering, panic, and feedback-loop semantics; consider a serialized notification queue and/or explicit fallible update API.
2. **High — Geometry accepts invalid and overflowing coordinates.** Public `f32` fields permit NaN/infinity/negative sizes; basic operations can emit infinities or ambiguous hit/intersection results. Define a checked geometry contract or provide fallible constructors/operations and property tests before consumers treat L0 geometry as validated.
3. **Medium — Color's normalized-channel invariant is unenforced.** Public fields/constructors allow out-of-range and non-finite values. Decide whether to preserve permissive floats, add checked constructors, or document sanitization for every operation.
4. **Medium — Public API documentation and compatibility gates are incomplete.** Several public methods/constants lack item-level docs; `#![deny(missing_docs)]`, a per-layer stability declaration, alpha-versioning policy, and a compatibility contract are absent.
5. **Medium — Signal lifetime/thread contract.** There is no unsubscribe/drop handle, listener retention can form `Rc` cycles, and the type is not thread-safe. Decide whether that is acceptable for a core API and expose lifecycle controls if needed.
6. **Lower — Verification breadth.** No property/fuzz target exists for untrusted numeric inputs; no benchmark/regression budget is attached to L0. Build and CI verification for this commit are pending; no toolchain is installed in this sandbox.

## Audit fixes in this branch

- Changed subscriber storage to `Rc<dyn Fn()>` and invokes a cloned callback snapshot without holding a `RefCell` borrow. Regression: a callback subscribes another listener and updates the same signal without panic.
- Reworked color interpolation to a weighted sum so subtraction of opposite finite extremes cannot overflow first. Regression covers both extreme signs, endpoints, and clamped `t`.

These are two scoped fixes, not a layer freeze. No other crate is modified.
