# L1 Text audit

**Scope:** `crates/rih-text` at base `43239df` (about 1,731 Rust source lines in `src/lib.rs` and optional `src/cosmic.rs`), plus read-only tracing of the browser UTF offset boundary in `crates/rih-web/src/input.rs`. The text crate is experimental `0.1.0`; this is an implementation audit, not a freeze or a guarantee that all backends behave identically. One validation gap was fixed on this branch; no toolchain/build verification is available in this sandbox.

## Public API inventory

The crate root is the public surface. The default feature set is empty; `cosmic-text` enables and re-exports `CosmicTextShaper` (`Cargo.toml`; `lib.rs:13-16`). The crate depends on `rih-core`; Cosmic Text is optional.

| API | Public surface |
|---|---|
| `FontId`, `GlyphId` | Opaque-value wrappers with public numeric payloads (`lib.rs:20-24`). |
| `FontWeight` | Conventional constants, checked `new(u16)`, and `value()` (`lib.rs:28-53`). |
| `FontSlant`, `TextDirection`, `CaretAffinity`, `TextAlignment`, `TextWrap` | Requests/selection enums (`lib.rs:59-103`). `TextDirection::Auto` is the default; the Cosmic adapter rejects explicit LTR/RTL requests. |
| `TextStyle` | Public font-family fallback list, size, weight/slant, letter spacing, line height, direction, alignment, and wrap settings; `validate()` checks numeric inputs (`lib.rs:106-160`). |
| `TextConstraints` | Optional maximum width/height and `validate()` (`lib.rs:163-188`). |
| `FontMetrics`, `PositionedGlyph`, `GlyphRaster`, `GlyphRun`, `TextLine` | Public layout data structures; glyph clusters and run/line source ranges are UTF-8 byte offsets (`lib.rs:192-243`). |
| `TextLayout` | Public size, metrics, lines; `validate_for(source)`, single/bulk caret APIs (with and without affinity), and single/multi-rect selection APIs (`lib.rs:246-688`). |
| `TextShaper` | Backend trait: `shape(source, style, constraints) -> Result<TextLayout, TextError>` (`lib.rs:691-699`). |
| `ValidatedTextShaper<S>` | Wrapper with `new`, `inner`, `into_inner`; validates inputs before delegation and layout output afterwards (`lib.rs:707-740`). |
| `TextError` | `InvalidStyle`, `InvalidConstraints`, `InvalidLayout`, `UnsupportedDirection`, `BackendUnavailable` (`lib.rs:742-750`). |
| `CosmicTextShaper` (feature only) | `new`/`Default`, host-font-backed shaper guarded by a mutex; stable `FontId`s for one instance (`cosmic.rs:29-48`). |

Because layout fields are public and mutable, callers can bypass validation after shaping. `ValidatedTextShaper` does not catch backend panics and does not make a retained `TextLayout` immutable or revalidate it on later direct field access.

## Current contract and invariants

- All text positions/ranges in this crate are **UTF-8 byte offsets**. A valid source range is ordered, in bounds, and at Rust `str` character boundaries (`lib.rs:816-821`). Caret/selection methods reject invalid ranges/offsets rather than rounding them (`lib.rs:346-370`, `500-599`, `661-672`).
- `validate_for` checks non-negative finite layout dimensions and metrics; ordered non-overlapping line ranges; run ranges inside their line; glyph clusters inside their run and at UTF-8 character boundaries; finite glyph positions/advances/raster offsets; and checked raster pixel-count multiplication (`lib.rs:254-339`). It intentionally does **not** require complete source coverage, contiguous lines/runs, glyph order, or grapheme boundaries.
- A cluster is a backend shaping unit, not guaranteed to equal an extended grapheme cluster. Caret lookup can return `None` where no exact cluster edge exists (notably inside ligatures); selection rects include whole shaped clusters (`lib.rs:341-360`, `580-585`). Affinity distinguishes logical sides at wrapped-line and bidi-run boundaries.
- `TextWrap::Grapheme` is a requested backend policy, not a crate-level guarantee about Unicode grapheme segmentation. The optional Cosmic adapter maps it to Cosmic Text `Wrap::Glyph` (`cosmic.rs:164-168`); the widget text field separately uses extended graphemes for editing/navigation, outside this audit.
- `ValidatedTextShaper` checks style/constraints, calls the backend once, propagates its `TextError`, then validates the returned layout against the same source (`lib.rs:725-737`). It neither catches panics nor checks semantic shaping correctness, grapheme-safe carets, coverage of all input, or consistency between reported metrics and actual glyph positions.
- The Cosmic adapter currently supports auto direction only, applies first requested family as Cosmic family, builds byte offsets by adding Cosmic glyph ranges to source paragraph starts, and validates the completed layout (`cosmic.rs:119-271`). It uses a mutex; lock poisoning maps to `BackendUnavailable` (`cosmic.rs:170-173`).
- `rih-text` contains no UTF-16 conversion API. The browser adapter explicitly translates UTF-8 byte offsets to/from DOM UTF-16 code units and rejects surrogate-interior positions (`rih-web/src/input.rs:165-220`); its existing test covers a supplementary-plane character and a combining sequence (`input.rs:1115-1130`). Keep those conversions at the platform boundary; do not pass DOM code-unit offsets directly into these layout APIs.

## Offset and grapheme risk review

1. **UTF-8/UTF-16 seam (medium):** This crate consistently documents and validates UTF-8 byte indexing, including Cosmic's `glyph.start/end` conversion (`lib.rs:200-243`, `cosmic.rs:195-203`). The actual UTF-16 conversion is outside the crate in the web adapter (`input.rs:197-219`) and has a focused round-trip/rejection test. Remaining gap: no audit-level end-to-end test proving browser selection offsets survive input snapshot, text-field editing, shaping, and setting selection back to DOM for CRLF and multiple supplementary characters.
2. **Character versus grapheme boundaries (high):** `valid_source_range` and layout validation enforce only `str::is_char_boundary` (`lib.rs:302-308`, `830-835`). Thus offsets between a base and combining mark, or between emoji components joined into one extended grapheme, are accepted by layout APIs. This is an intentional lower-level byte/character contract today, but UI callers must derive grapheme-safe stops themselves; the text crate offers no checked grapheme navigation/conversion and does not verify backend cluster boundaries are grapheme boundaries. Existing grapheme editing guarantees are in `rih-widgets/src/text_field.rs`, not enforced here.
3. **Cluster/range semantics (medium):** Validation permits gaps, empty runs/lines, and incomplete source coverage; it only checks order and containment. Caret logic infers a cluster's covered interval from the next cluster key or the run end (`lib.rs:444-460`, `563-578`, `750-805` before the geometry guard additions). A malformed but structurally valid backend can therefore omit text or produce misleading caret/selection coverage without an error. Do not strengthen coverage rules without accounting for whitespace, explicit paragraph breaks, and zero-glyph source spans.
4. **Cosmic line-offset assumptions (medium):** `source_line_starts` counts bytes while recognizing LF, CRLF, and CR (`cosmic.rs:274-295`); layout conversion adds the selected paragraph start to Cosmic's glyph start/end and uses checked addition (`cosmic.rs:187-203`). Tests cover ASCII newline-start arithmetic and a multilingual wrapped paragraph (`cosmic.rs:374-395`), but not multibyte text before/after CRLF, empty paragraphs, trailing line breaks, or hard breaks adjacent to wrapping. Add integration coverage before treating all newline/backend index conventions as proven.
5. **Bidi and wrapping (lower):** Existing tests cover mixed Latin/Hebrew affinity and selection plus wrapped paragraph layouts (`cosmic.rs:331-391`); core tests cover handcrafted bidi and wrapped edges (`lib.rs:1078-1204`). Broader scripts, multi-run fallback-font boundaries, zero-width marks, and line-break affinity remain untested.

## Panic and overflow audit

### Explicit and reachable panic paths

- No production `panic!`, `unwrap`, or `expect` appears in `rih-text`. Production vector iteration/indexing is guarded; `source_line_starts` indexes only while `index < bytes.len()` and probes CRLF with `.get()` (`cosmic.rs:274-295`). The cluster-extents map is indexed only by a key collected from that map (`lib.rs:617-628`).
- The test-only `MustNotBeCalled` shaper intentionally panics if validation fails to reject invalid input (`lib.rs:1284-1294`); this is a test assertion, not a production panic path.
- A custom `TextShaper` can panic; `ValidatedTextShaper` deliberately propagates unwinding rather than catching it (`lib.rs:725-737`). Cosmic Text/font raster internals and allocation failure can also panic/abort outside this crate's error conversion. A poisoned Cosmic mutex is handled as `BackendUnavailable`.
- The prior validator accepted individually finite but arithmetically unsafe glyph endpoints and metric sums. Caret/selection geometry adds these values. This branch now rejects non-finite glyph `origin + advance`, `ascent + descent`, and `baseline - ascent` (`lib.rs:264-289`, `310-318`); regression `layout_validation_rejects_overflowing_derived_geometry` covers glyph endpoint and metric-sum overflow (`lib.rs:912-933`).

### Remaining numeric/overflow concerns

- Cosmic glyph byte offsets and font IDs use `checked_add`; raster dimensions use checked multiplication and byte length equality (`cosmic.rs:50-64`, `93-97`, `195-203`). Raster dimension casts are from `u32` to `usize`; on supported Rust targets this is widening or same-width. `source_line_starts` vector growth and all source-length accounting remain bounded by addressable input size, though allocation exhaustion is not recoverable.
- Finite glyph endpoints do not guarantee every later extent operation stays finite: `x_max - x_min`, merged selection-rectangle widths, or distances between far-apart glyphs can overflow for adversarial finite backend coordinates (`lib.rs:626-646`). Similar externally supplied line advance/size relationships are not cross-validated. Public methods generally filter non-finite caret x, but should return geometry-safe results or reject such layouts consistently.
- Cosmic layout metrics and size are checked by `validate_for`, so non-finite `max_width`/height derived from backend runs are rejected at final validation (`cosmic.rs:243-270`). Ordinary `f32` rounding/precision loss at very large magnitudes remains possible even without overflow.
- No UTF-16 integer overflow is reachable in the web conversion for current `u32` offsets: addition is checked and conversion from UTF-8 count is fallible (`rih-web/src/input.rs:197-219`).

## Missing tests / verification gaps

Existing core tests cover numeric style/constraint rejection, UTF-8 boundary rejection, malformed raster data, validated-shaper input/output validation, bidi/wrap affinity, ligature fallback, and font weight bounds (`lib.rs:874-1355`). Optional Cosmic tests cover valid UTF-8 clusters, caret/selection, mixed direction, wrapping, newline starts, and unsupported explicit direction (`cosmic.rs:302-409`). The web offset helper has a supplementary character + combining-mark case.

High-value missing tests:

- End-to-end UTF-16 DOM selection ↔ UTF-8 byte selection round-trips through textarea events, widgets, and shape/layout for supplementary characters, combining sequences, CRLF, and reversed anchor/focus.
- A text-crate policy test for combining marks, variation selectors, regional indicator pairs, and ZWJ emoji: explicitly document accepted character-boundary interior carets versus grapheme-safe UI stops; exercise selection inclusion semantics.
- Cosmic actual shaping offsets with multibyte characters on both sides of LF/CRLF/CR, empty and trailing paragraphs, and wrapping adjacent to explicit breaks.
- Malicious backend layouts with omitted/gapped coverage, non-monotonic glyph clusters, duplicate clusters, cross-run overlap, finite-but-overflowing extents, and inconsistent line metrics. Make the expected accepted/rejected contract explicit.
- Panic policy test/documentation for backend panics and optional Cosmic dependency version/feature CI.

Build/tests were **not run**: `cargo` is unavailable in the sandbox and installing a toolchain is out of scope. No claim of compile or runtime validation is made.

## Risk-ordered gap list

1. **High — Grapheme safety is outside this crate's validation contract.** Character boundaries are valid but may split user-perceived characters; document and test the handoff to widgets/platforms, or add an explicit grapheme-aware API without changing byte-offset primitives.
2. **High — Backend output validation is structural, not semantic/total.** Source coverage, line/run contiguity, cluster monotonicity, and safe aggregate extents are not guaranteed; malformed backend output can yield missing text or non-finite selection rectangles. Define minimum shaper postconditions and close aggregate arithmetic holes.
3. **Medium — UTF-16 bridge is separate and only unit-tested.** Conversion helpers are sound-looking and reject surrogate interior offsets, but the platform-to-widget-to-layout round trip lacks an integration test; ensure all DOM offsets are translated exactly once.
4. **Medium — Cosmic byte/paragraph mapping has limited integration coverage.** Checked offset addition and final validation protect against many invalid ranges, but assumptions about backend paragraph indices, CRLF normalization, and empty paragraphs should be exercised with real Cosmic shaping.
5. **Medium — Panic behavior is not isolated.** `ValidatedTextShaper` propagates backend panics, and dependency-internal panics are not caught; callers needing fault containment must provide it above the trait boundary.
6. **Lower — Backend parity and compatibility policy are unspecified.** Optional Cosmic is off by default, explicit direction is unsupported there, and fallback/native implementations can vary. The crate is alpha and has no stability/feature support matrix.

## Audit fix

- Hardened `TextLayout::validate_for` against overflow in derived glyph endpoints, combined font-metric height, and line top. Regression: `layout_validation_rejects_overflowing_derived_geometry`.
- No other crate or feature behavior was changed. This is a narrow numeric-validation correction, not a grapheme-policy change or a layer freeze.
