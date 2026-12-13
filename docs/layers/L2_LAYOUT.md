# L2 Layout audit

**Scope:** `crates/rih-layout` at base `0e09edd` (1,197 Rust source lines before this audit), including every implementation and unit-test line in `src/lib.rs`, the crate manifest, and the direct `rih-core::Rect`/`Size` contract. The crate is experimental `0.1.0`. This audit describes the implemented subset; it is not a claim of CSS Flexbox conformance. One graph invariant and one cross-axis alignment defect were fixed; deterministic property checks were added. No toolchain/build verification is available in this sandbox.

## Public API inventory

The crate root contains the full API. There are no optional features or new dependencies; `rih-layout` depends only on workspace `rih-core` (`crates/rih-layout/Cargo.toml:1-11`).

| API | Public surface |
|---|---|
| `NodeId(pub usize)` | Copyable/hashable arena handle; public numeric payload (`src/lib.rs:7-9`). Nodes are never removed, so IDs remain stable for the tree's lifetime. |
| `LayoutError` | `InvalidNodeId`, `Cycle`, and now `MultipleParents`; `Display`/`Error` implementations (`src/lib.rs:11-36`). |
| `FlexDirection` | `Row` (default) and `Column` (`src/lib.rs:37-43`). |
| `JustifyContent` | `Start` (default), `Center`, `End`, `SpaceBetween`, `SpaceAround`, `SpaceEvenly` (`src/lib.rs:45-55`). |
| `AlignItems` | `Start` (default), `Center`, `End`, `Stretch` (`src/lib.rs:57-65`). |
| `Edges` | Public top/right/bottom/left `f32`s; `ZERO`, `all`, `symmetric`, `horizontal`, `vertical` (`src/lib.rs:67-104`). Insets are not validated when constructed; style insertion sanitizes them. |
| `LayoutStyle` | Public direction/alignment, optional width/height and max dimensions, min dimensions, grow/shrink factors, padding, margin, and one gap (`src/lib.rs:142-165`). Inserted styles are sanitized (`src/lib.rs:167-220`). `flex_shrink` defaults to zero. |
| `LayoutTree` | `new`, `new_leaf`, panicking/fallible container creation and child insertion, panicking/fallible layout lookup, and panicking/fallible compute (`src/lib.rs:417-532`). The arena, styles, child lists, and computed rectangles are private; there is no style mutation/removal API. |
| `LayoutError` error paths | `try_new_with_children`, `try_add_child`, `try_layout`, and `try_compute` return errors; convenience counterparts panic via `expect` (`src/lib.rs:442-532`). |

Private implementation of numeric sanitization/arithmetic is at `src/lib.rs:106-140`; flex sizing and redistribution at `src/lib.rs:230-413`; graph validation at `src/lib.rs:534-588`; iterative layout at `src/lib.rs:590-714`.

## Flexbox rule table

“Implemented” below means the listed behavior exists in this engine; it does not imply every CSS edge case or writing mode is implemented. “Not implemented” means no API field or code path was found; intent is not inferred unless the source documents it. Physical x/y axes are used.

| Flexbox rule / feature | Status | Exact current behavior and CSS relationship |
|---|---|---|
| Container and item flow | Implemented, simplified | Any node with children lays them in one flex line; leaf nodes simply retain computed bounds (`src/lib.rs:590-607`). There is no `display` property or separate flex-item type. |
| `flex-direction` | Implemented subset | `row` maps to physical x; `column` maps to physical y (`src/lib.rs:37-43`, `606-618`). No `row-reverse`/`column-reverse`; no writing-mode or RTL-dependent axis mapping. |
| Main-axis sizing / basis | Implemented differently | Main-axis basis is explicit width/height if set, otherwise the matching minimum dimension (`src/lib.rs:230-260`, `333-357`). There is no `flex-basis` or `flex` shorthand; this is not CSS `auto`/content-based basis. |
| `flex-grow` | Implemented | Positive sanitized grow factors distribute remaining main-axis space proportionally, iteratively redistributing after max constraints are hit (`src/lib.rs:333-413`). Non-finite/negative factors become zero. |
| `flex-shrink` | Implemented differently | Shrink is opt-in and defaults to **0**, unlike CSS's initial value of 1 (`src/lib.rs:142-165`, `262-331`). When enabled, reduction is weighted by `flex_shrink × base_size`, iteratively honoring min constraints. If all items hit minima or shrink is disabled, content can overflow. |
| Main-axis min/max | Implemented differently in the default | Sizes clamp to nonnegative min/max; when finite max is below min, inserted max is raised to min (`src/lib.rs:167-186`, `205-219`). Min wins, matching the common CSS used-size result. Min dimensions default to zero, unlike CSS flex items' automatic min-content minimum; invalid declarations are sanitized rather than rejected. |
| `justify-content` | Implemented subset | Six variants distribute nonnegative leftover space after grow/shrink (`src/lib.rs:45-55`, `620-639`). On overflow, leftover is zero and items remain at the start of their main-axis sequence; no safe/unsafe alignment keywords or legacy `flex-start`/`flex-end` aliases. |
| `align-items` | Implemented subset | Start, center, end, and stretch on the physical cross axis (`src/lib.rs:57-65`, `650-703`). Center accounts for both cross-axis margins; end alignment preserves negative offsets when an item is larger than the cross size (fixed here). `align-self` and baseline alignment are absent. |
| Default cross alignment | Different from CSS; intent unclear | `AlignItems::Start` is the Rust default (`src/lib.rs:57-65`), while CSS `align-items` initially computes to `stretch`. Callers must request stretch explicitly. This is observable; the source does not call it a compatibility guarantee. |
| `align-content` / multiple lines | Not implemented | There is no wrapping or multi-line cross-axis distribution. Every child is placed in one sequence (`src/lib.rs:610-639`). |
| `flex-wrap` | Not implemented | No wrapping mode; overflow is left to the caller/renderer. |
| `gap` | Implemented differently | One nonnegative uniform gap applies between adjacent children (`src/lib.rs:159-164`, `611`, `646-648`). No distinct `row-gap`/`column-gap`; no gap before the first or after the last item. |
| Padding | Implemented subset | Four physical padding insets are subtracted from container bounds to form a nonnegative inner size; negative/non-finite padding becomes zero (`src/lib.rs:190-195`, `601-608`). Padding is included inside the computed node rectangle (border-box-like); there is no border or configurable CSS `box-sizing` model. |
| Margins | Implemented subset | Four physical margins; finite negatives are preserved, non-finite values become zero. Main-axis margins affect occupied flow; cross-axis margins affect placement/stretch (`src/lib.rs:196-201`, `238-244`, `646-703`). No auto margins, collapsing, logical margins, or CSS percentage margins. |
| `order` / source order | Not implemented | Children remain in `Vec` insertion order (`src/lib.rs:610-618`, `644-711`). |
| Intrinsic / content sizing | Not implemented | There is no measurement callback, text integration, min-content/max-content contribution, or automatic container sizing from children (details below). |
| CSS length resolution | Not implemented | Dimensions are absolute logical `f32` values only; no percentages, `em`, `calc()`, viewport units, or resolution context. |
| Other layout models | Not implemented | No grid (despite the package description mentioning Grid), block/inline formatting, absolute/fixed positioning, aspect ratio, overflow/scroll, borders, visibility/display-none, or replaced-element sizing. |
| Invalid numeric CSS-like values | Different by design of API | Style values are sanitized to finite values instead of parsing/rejecting CSS declarations (`src/lib.rs:140-202`). This is a low-level Rust data API, not a CSS parser. |

## Output invariants and constraints

For a successful `try_compute` using a valid tree and any `Size` input:

- Every computed `Rect.origin.x/y` and `Rect.size.width/height` is finite. Computed widths/heights are nonnegative. Style and viewport sanitization plus f64-backed bounded arithmetic are intended to preserve these component-level properties (`src/lib.rs:106-140`, `167-220`, `522-532`, `590-714`).
- Root position is the sanitized root left/top margin; root size is sanitized viewport width/height unless explicit root width/height is supplied, then min/max clamps are applied (`src/lib.rs:522-532`). A negative finite root margin can produce a negative but finite root position; root margins do not reduce the supplied viewport size.
- Child positions are expressed relative to the parent's content origin plus flow/alignment and margins. Child dimensions are nonnegative. They are **not guaranteed** to fit inside the parent: explicit dimensions, min constraints, negative margins, or default-zero shrink can intentionally produce overflow (`src/lib.rs:601-618`, `650-703`).
- Main-axis child order is preserved. Cross-axis start/stretch honor leading margin, center distributes free cross space around the margin box, end places the margin box at the far edge, and stretch uses available cross size minus both margins before min/max clamps (`src/lib.rs:650-703`).
- No invariant guarantees finite `origin + size` when computed coordinates are at extreme finite magnitudes: origin and size can each be finite while their f32 endpoint overflows. Callers using `Rect::max_x/max_y`, hit testing, or renderer bounds must account for that remaining gap.
- `try_compute` validates the root's reachable IDs and cycles before writing computed bounds. Unreachable nodes retain their previous computed rectangles; `try_layout` does not track whether the last compute included a node (`src/lib.rs:505-588`).
- The tree enforces one parent per node at insertion after this audit. `try_new_with_children` rolls back its just-created node and clears the temporary parent links if an edge fails (`src/lib.rs:448-471`, `483-496`). Reusing a `NodeId` in another container or twice in one container now returns `MultipleParents`.

These are implementation-level properties, not a semver-stable contract. They do not establish pixel-perfect agreement with a browser's layout engine.

## Intrinsic sizing: exact versus approximated

There is **no intrinsic sizing system** in this crate: `LayoutStyle` contains only scalar explicit/min/max dimensions and flex factors; it has no content measure function, children-based auto-size mode, or intrinsic-size cache (`src/lib.rs:142-165`). Text shaping and widget measurement are not called by `LayoutTree`.

| Situation | Current sizing rule | Exactness |
|---|---|---|
| Root width/height is `None` | Use corresponding sanitized viewport dimension, then clamp to min/max (`src/lib.rs:522-532`). | Exact for this rule; not content-intrinsic. |
| Child main-axis dimension is explicit | Use explicit value clamped by min/max as the flex base (`src/lib.rs:230-260`, `333-357`). | Exact scalar rule; no `flex-basis`/content basis. |
| Child main-axis dimension is `None` | Start at matching min dimension (default zero); optional grow can fill leftover space; optional shrink can reduce it only down to min (`src/lib.rs:230-260`, `262-413`). | Deterministic approximation of CSS auto basis; contains no content size. |
| Child cross dimension is explicit | Clamp it by cross-axis min/max (`src/lib.rs:653-703`). | Exact scalar rule. |
| Child cross dimension is `None`, `Stretch` | Use available cross size minus both cross margins, floor at zero, then clamp min/max (`src/lib.rs:653-703`). | Deterministic; not content-intrinsic. |
| Child cross dimension is `None`, other alignment | Use its min dimension, then position per alignment (`src/lib.rs:653-703`). | Deterministic approximation; no natural/content height or width. |
| Percent/auto/min-content/max-content | No resolution path exists. | Unsupported, not approximated. |

Calculations use f32 storage with selected additions/subtractions/multiplications/divisions widened to f64 and clamped back to f32. Thus ordinary results are deterministic within f32 rounding, but not exact real-number arithmetic (`src/lib.rs:118-140`, `262-413`).

## Panic and arithmetic audit

### Panic paths reachable from public API

- `new_with_children`, `add_child`, `layout`, and `compute` are convenience methods that call fallible forms with `expect`; invalid IDs, cycles, and now multiple-parent edges panic (`src/lib.rs:442-445`, `477-480`, `500-503`, `516-519`). Use the `try_*` variants for caller-controlled IDs/graphs.
- `try_new_with_children`, `try_add_child`, `try_layout`, and `try_compute` return `LayoutError` for invalid IDs/cycles/parent reuse. Graph validation uses an explicit stack, not recursive calls (`src/lib.rs:448-496`, `522-588`). Layout itself also uses an explicit pending stack, so deep trees do not recurse (`src/lib.rs:590-714`; 12,000-deep regression at `src/lib.rs:802-817`).
- There are no production `unwrap`, `panic!`, or unchecked user-indexing paths in the inspected code. Private indexing in `layout_node` follows successful reachable-graph validation; ID checks precede vector access (`src/lib.rs:534-588`, `590-714`). Allocation failure for node/stack/child vectors or `HashSet` is not recoverable and can abort/panic according to the allocator/runtime.
- `NodeId` is a public tuple struct so callers can forge any integer. Fallible access catches out-of-range values; convenience accessors panic by design. A failed container construction pops its new node and clears parent links for edges it had attached (`src/lib.rs:448-471`, `751-764`).

### Numeric edge cases

| Input / operation | Current behavior and residual risk |
|---|---|
| NaN or infinite explicit width/height/max | Treated as unspecified. Non-finite min, padding, gap, grow, or shrink becomes zero; non-finite margins become zero (`src/lib.rs:140-202`). |
| Negative width/height/min/max/padding/gap/flex factors | Explicit finite negative dimensions, mins, padding, gap, and factors become zero. Finite max below min is raised to min (`src/lib.rs:167-202`). |
| Negative margin | Preserved, including very large finite negative values; can position children outside parent and can cause overlap (`src/lib.rs:140-146`, `196-201`, `650-703`). |
| Negative / NaN / infinite viewport | Each viewport dimension becomes zero via `finite_nonnegative`; a root min can still force a positive dimension (`src/lib.rs:522-532`). |
| Zero-size parent/content box | Inner width/height floors at zero. Explicit child sizes or min sizes can still exceed it; default shrink zero means main-axis overflow remains. Stretch with zero available space can still resolve to a positive min (`src/lib.rs:601-618`, `653-703`). |
| Unbounded child dimension (`None`) | Not infinity: root falls back to viewport, child main size to min, and cross size to stretch-available or min (`src/lib.rs:230-236`, `653-703`). There is no intrinsic measurement to resolve “auto.” |
| Flex allocation sums/shares | Factors/bases are f32 but totals and shares use f64; repeated min/max cap redistribution uses progress by disabling capped items. If no active shrink capacity remains, overflow is retained; if growth reaches caps, leftover is returned for justification (`src/lib.rs:262-413`). |
| Add/subtract/multiply/divide | Helper arithmetic widens to f64, converts NaN to zero, and clamps infinities/out-of-range results to `[-f32::MAX, f32::MAX]` (`src/lib.rs:118-140`). This prevents arithmetic NaN/Inf in individual computed components but may hide saturation. |
| Divide by zero | Current call sites guard divisors: `SpaceBetween` divides only for count > 1; `SpaceAround` runs only for nonempty children; `SpaceEvenly` divides by count + 1; grow/shrink divide only after positive total weight (`src/lib.rs:361-381`, `620-639`). `layout_div` itself has no zero guard but is private. IEEE division would not panic; `bounded_f32` maps NaN to zero and clamps infinity. |
| Integer/count arithmetic | `count.saturating_sub(1)` protects gap count; `(count + 1)` in `SpaceEvenly` is theoretically unchecked, but a `Vec` with `usize::MAX` children cannot be allocated on supported targets (`src/lib.rs:611`, `636`). Casting huge child counts to f32 also loses integer precision. |
| Extreme finite coordinate + size | Both components may remain finite while `origin + size` overflows in downstream ordinary f32 `Rect` operations. This is an actual remaining numeric boundary, not fixed by bounded component arithmetic (`src/lib.rs:529`, `650-706`; `rih-core/src/geometry.rs:62-68`). |

## Regression and property-test coverage

Existing tests exercise graph errors/rollback, iterative deep traversal, row/column grow and shrink, min/max caps, justify and cross-alignment modes, invalid numeric sanitization, extreme finite flex weights, and prior compatibility behavior (`src/lib.rs:716-1416`). This audit adds:

- `a_layout_node_can_have_only_one_parent`: rejects both a second parent and duplicate insertion under the same parent, and confirms the original layout remains stable (`src/lib.rs:767-799`).
- `cross_axis_center_accounts_for_margins_and_end_can_overflow`: checks asymmetric row/column center margins and negative offset for an oversized end-aligned item (`src/lib.rs:1327-1378`).
- `deterministic_flex_layout_properties_hold_across_modes_and_child_counts`: dependency-free deterministic matrix over row/column, all six justification modes, all four alignments, and zero through five children. It asserts finite origins, finite nonnegative sizes, content-box containment under bounded nonnegative inputs, and non-overlapping main-axis order (`src/lib.rs:1139-1231`).

The existing extreme and invalid-input tests remain example-based (`src/lib.rs:1066-1137`). The added mode matrix is not randomized fuzzing and does not cover all f32 bit patterns. Cargo/tests were **not run**: Cargo is unavailable in this sandbox; no toolchain was installed. `git diff --check` and the requested Rust line-length check are run separately before commit.

## Risk-ordered gap list

1. **High — Rectangle endpoints can overflow despite finite fields.** `bounded_f32` saturates coordinates and sizes separately, but root/child `origin + size` can exceed `f32::MAX`; consumers such as `Rect::max_x/max_y` may then see infinity (`src/lib.rs:118-140`, `529`, `650-706`; `rih-core/src/geometry.rs:62-68`). Decide whether to clamp origins/sizes, return a checked geometry error, or define a bounded-coordinate contract; add endpoint properties before relying on hit testing/render clipping for adversarial magnitudes.
2. **High — No intrinsic/content sizing.** Unspecified child main dimensions start at min (usually zero), and root dimensions default to viewport; text or child content never contributes (`src/lib.rs:230-236`, `333-357`, `522-532`). This makes auto-sized labels/buttons and content-driven containers inaccurate until a measurement contract is added.
3. **Medium — CSS defaults and physical-axis semantics differ.** Shrink defaults to zero and cross alignment defaults to Start rather than CSS initial `stretch`; row is always physical x, with no reverse or writing-mode/RTL behavior (`src/lib.rs:37-65`, `142-165`, `262-331`, `606-618`). Decide which divergences are intentional and document them as part of the framework contract.
4. **Medium — Unsupported Flexbox surface is broad.** No wrap/align-content/align-self/order/flex-basis/auto margins, percentages, baseline, or scroll/overflow behavior; the crate has no Grid despite its manifest description (`src/lib.rs:142-165`, `590-714`; `Cargo.toml:8`). Consumers may incorrectly assume browser parity from the crate/package name.
5. **Medium — Sanitization silently changes caller values.** NaN/infinite/negative style values are rewritten instead of reported; negative margins remain active, reversed max/min resolves to min (`src/lib.rs:140-202`). This is deterministic but can conceal upstream state bugs; expose validation/diagnostic policy if inputs are not trusted.
6. **Lower — Cycle checks can scan a descendant subtree.** For a not-yet-parented child, `try_add_child` walks descendants to detect whether the proposed parent lies below it; the worst case is O(V+E) for one attempted edge (`src/lib.rs:483-496`, `542-555`). The O(1) parent check handles ordinary reparent attempts before traversal.
7. **Lower — CSS/engine parity test breadth is limited.** Current tests cover selected rows/columns and alignment cases but no browser differential suite for margins, min/max, overflow, percentages, or writing modes (`src/lib.rs:716-1416`). Keep any future conformance claims scoped to explicitly tested rules.

## Audit fixes

- Enforced a single-parent tree invariant in `try_add_child`; added `LayoutError::MultipleParents` and a regression for shared/duplicate children.
- Corrected cross-axis centering to account for leading/trailing margins and removed the clamp that prevented oversized end-aligned items from overflowing backward; added row/column/end regressions.
- Added dependency-free deterministic property checks across flex directions, justify/align modes, and child counts. No other crate or dependency was changed. These fixes do not make this engine browser-equivalent or add intrinsic sizing.
