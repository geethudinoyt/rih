//! Backend-neutral text styling, shaping, and layout contracts for RIH.
//!
//! This crate intentionally provides no font parser, shaper, or rasterizer. Platform adapters can
//! implement [`TextShaper`] using native text APIs, while optional pure-Rust implementations can
//! provide the same contract without becoming a default runtime dependency. The software renderer's
//! deterministic bitmap text remains available as a fallback.

use std::collections::BTreeMap;
use std::ops::Range;

use rih_core::{Point, Rect, Size};

#[cfg(feature = "cosmic-text")]
mod cosmic;
#[cfg(feature = "cosmic-text")]
pub use cosmic::CosmicTextShaper;

/// Stable identifier for a font resolved by a backend or font collection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FontId(pub u64);

/// Backend-specific glyph index within a resolved font.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GlyphId(pub u32);

/// Requested font weight on the common CSS/OpenType 100–900 scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FontWeight(u16);

impl FontWeight {
    pub const THIN: Self = Self(100);
    pub const EXTRA_LIGHT: Self = Self(200);
    pub const LIGHT: Self = Self(300);
    pub const NORMAL: Self = Self(400);
    pub const MEDIUM: Self = Self(500);
    pub const SEMI_BOLD: Self = Self(600);
    pub const BOLD: Self = Self(700);
    pub const EXTRA_BOLD: Self = Self(800);
    pub const BLACK: Self = Self(900);

    /// Creates a weight for any integer value in the conventional 100–900 range.
    pub fn new(value: u16) -> Option<Self> {
        (100..=900).contains(&value).then_some(Self(value))
    }

    pub const fn value(self) -> u16 {
        self.0
    }
}

impl Default for FontWeight {
    fn default() -> Self {
        Self::NORMAL
    }
}

/// Requested font slant. The backend may synthesize a slant if the family lacks a face.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum FontSlant {
    #[default]
    Upright,
    Italic,
    Oblique,
}

/// Paragraph or run direction requested by the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TextDirection {
    #[default]
    Auto,
    LeftToRight,
    RightToLeft,
}

/// Selects which side of a logical caret boundary supplies its visual position.
///
/// `Upstream` attaches to text before the byte boundary; `Downstream` attaches to text after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum CaretAffinity {
    Upstream,
    #[default]
    Downstream,
}

/// Horizontal alignment within the available line width.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TextAlignment {
    #[default]
    Start,
    Center,
    End,
    Justify,
}

/// Line-breaking policy requested from the shaping/layout backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TextWrap {
    NoWrap,
    #[default]
    Word,
    Grapheme,
}

/// Backend-neutral text styling request.
#[derive(Debug, Clone, PartialEq)]
pub struct TextStyle {
    /// Ordered family fallback list. Empty asks the backend for its platform default.
    pub font_families: Vec<String>,
    /// Font size in logical pixels.
    pub font_size: f32,
    pub weight: FontWeight,
    pub slant: FontSlant,
    /// Additional spacing between shaped glyph advances, in logical pixels.
    pub letter_spacing: f32,
    /// Requested baseline-to-baseline distance; `None` delegates line spacing to the backend.
    pub line_height: Option<f32>,
    pub direction: TextDirection,
    pub alignment: TextAlignment,
    pub wrap: TextWrap,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            font_families: Vec::new(),
            font_size: 16.0,
            weight: FontWeight::NORMAL,
            slant: FontSlant::Upright,
            letter_spacing: 0.0,
            line_height: None,
            direction: TextDirection::Auto,
            alignment: TextAlignment::Start,
            wrap: TextWrap::Word,
        }
    }
}

impl TextStyle {
    /// Checks numeric inputs before they cross a platform backend boundary.
    pub fn validate(&self) -> Result<(), TextError> {
        if !self.font_size.is_finite() || self.font_size <= 0.0 {
            return Err(TextError::InvalidStyle(
                "font_size must be finite and positive",
            ));
        }
        if !self.letter_spacing.is_finite() {
            return Err(TextError::InvalidStyle("letter_spacing must be finite"));
        }
        if self
            .line_height
            .is_some_and(|height| !height.is_finite() || height <= 0.0)
        {
            return Err(TextError::InvalidStyle(
                "line_height must be finite and positive when set",
            ));
        }
        Ok(())
    }
}

/// Maximum layout dimensions. `None` means unbounded on that axis.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct TextConstraints {
    pub max_width: Option<f32>,
    pub max_height: Option<f32>,
}

impl TextConstraints {
    pub fn validate(self) -> Result<(), TextError> {
        if self
            .max_width
            .is_some_and(|width| !width.is_finite() || width < 0.0)
        {
            return Err(TextError::InvalidConstraints(
                "max_width must be finite and non-negative when set",
            ));
        }
        if self
            .max_height
            .is_some_and(|height| !height.is_finite() || height < 0.0)
        {
            return Err(TextError::InvalidConstraints(
                "max_height must be finite and non-negative when set",
            ));
        }
        Ok(())
    }
}

/// Font metrics in logical pixels. Ascent, descent, and line gap are non-negative magnitudes.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FontMetrics {
    pub ascent: f32,
    pub descent: f32,
    pub line_gap: f32,
}

/// One glyph after shaping. `cluster` is a UTF-8 byte offset in the original string.
#[derive(Debug, Clone, PartialEq)]
pub struct PositionedGlyph {
    pub id: GlyphId,
    pub cluster: usize,
    /// Glyph origin relative to its line baseline, in logical pixels.
    pub origin: Point,
    /// Shaped advance vector, in logical pixels.
    pub advance: Point,
    /// Optional backend-produced coverage bitmap; `None` leaves raster selection to the renderer.
    pub raster: Option<GlyphRaster>,
}

/// Glyph-local coverage bitmap used by the software renderer.
#[derive(Debug, Clone, PartialEq)]
pub struct GlyphRaster {
    pub width: u32,
    pub height: u32,
    /// Offset from the glyph origin in logical pixels.
    pub offset: Point,
    /// Row-major 8-bit coverage values, one per pixel.
    pub coverage: Vec<u8>,
}

/// A contiguous shaped run using one resolved font and direction.
#[derive(Debug, Clone, PartialEq)]
pub struct GlyphRun {
    pub font: FontId,
    pub direction: TextDirection,
    /// UTF-8 byte range in the source string covered by this run.
    pub source_range: Range<usize>,
    pub glyphs: Vec<PositionedGlyph>,
}

/// A laid-out line. Glyph origins in its runs are relative to `baseline`.
#[derive(Debug, Clone, PartialEq)]
pub struct TextLine {
    /// UTF-8 byte range represented by this line, including any consumed line break.
    pub source_range: Range<usize>,
    /// Baseline offset from the top of the layout, in logical pixels.
    pub baseline: f32,
    /// Advance width after alignment and spacing, in logical pixels.
    pub advance: f32,
    pub runs: Vec<GlyphRun>,
}

/// Shaped text ready for a rendering backend, including intrinsic size and line metrics.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TextLayout {
    pub size: Size,
    pub metrics: FontMetrics,
    pub lines: Vec<TextLine>,
}

impl TextLayout {
    /// Validates ranges and numeric output before a backend layout is cached or rendered.
    pub fn validate_for(&self, source: &str) -> Result<(), TextError> {
        if !self.size.width.is_finite()
            || !self.size.height.is_finite()
            || self.size.width < 0.0
            || self.size.height < 0.0
        {
            return Err(TextError::InvalidLayout(
                "layout size must be finite and non-negative",
            ));
        }
        if !valid_metrics(self.metrics) || !(self.metrics.ascent + self.metrics.descent).is_finite()
        {
            return Err(TextError::InvalidLayout(
                "font metrics must be finite, non-negative, and safe for derived geometry",
            ));
        }

        let mut previous_line_end = 0;
        for line in &self.lines {
            if !valid_source_range(source, &line.source_range)
                || line.source_range.start < previous_line_end
            {
                return Err(TextError::InvalidLayout(
                    "line source ranges must be valid, ordered UTF-8 ranges",
                ));
            }
            if !line.baseline.is_finite()
                || !line.advance.is_finite()
                || line.advance < 0.0
                || !(line.baseline - self.metrics.ascent).is_finite()
            {
                return Err(TextError::InvalidLayout(
                    "line geometry must be finite; advance must be non-negative",
                ));
            }
            previous_line_end = line.source_range.end;

            for run in &line.runs {
                if !valid_source_range(source, &run.source_range)
                    || run.source_range.start < line.source_range.start
                    || run.source_range.end > line.source_range.end
                {
                    return Err(TextError::InvalidLayout(
                        "glyph runs must have valid UTF-8 ranges inside their line",
                    ));
                }
                for glyph in &run.glyphs {
                    if glyph.cluster < run.source_range.start
                        || glyph.cluster >= run.source_range.end
                        || !source.is_char_boundary(glyph.cluster)
                    {
                        return Err(TextError::InvalidLayout(
                            "glyph clusters must point to UTF-8 boundaries inside their run",
                        ));
                    }
                    if !point_is_finite(glyph.origin)
                        || !point_is_finite(glyph.advance)
                        || !(glyph.origin.x + glyph.advance.x).is_finite()
                        || !(glyph.origin.y + glyph.advance.y).is_finite()
                    {
                        return Err(TextError::InvalidLayout(
                            "glyph origins, advances, and derived endpoints must be finite",
                        ));
                    }
                    if let Some(raster) = &glyph.raster {
                        let Some(expected_pixels) =
                            (raster.width as usize).checked_mul(raster.height as usize)
                        else {
                            return Err(TextError::InvalidLayout(
                                "glyph raster dimensions overflow addressable memory",
                            ));
                        };
                        if !point_is_finite(raster.offset)
                            || raster.coverage.len() != expected_pixels
                        {
                            return Err(TextError::InvalidLayout(
                                concat!(
                                    "glyph raster must have finite offsets and one coverage ",
                                    "value per pixel"
                                ),
                            ));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Returns a caret point for a UTF-8 byte boundary using positioned glyph clusters.
    ///
    /// The returned point is relative to this layout, with `y` on the line baseline. If the
    /// backend did not expose a usable cluster edge (for example, inside a ligature), this returns
    /// `Ok(None)` so callers can use a fallback caret strategy.
    pub fn caret_position_for(
        &self,
        source: &str,
        byte_index: usize,
    ) -> Result<Option<Point>, TextError> {
        self.validate_for(source)?;
        self.caret_position_validated(source, byte_index)
    }

    /// Returns a caret point using an explicit logical affinity at a boundary.
    ///
    /// Unlike [`Self::caret_position_for`], which chooses one deterministic edge, this method
    /// distinguishes the position attached to preceding (`Upstream`) and following (`Downstream`)
    /// text. It returns `None` if the requested side has no exact shaped cluster edge, such as an
    /// interior byte boundary of a ligature. At a line wrap the two affinities may lie on different
    /// lines; at a bidi run boundary they may occupy distinct x positions.
    pub fn caret_position_for_with_affinity(
        &self,
        source: &str,
        byte_index: usize,
        affinity: CaretAffinity,
    ) -> Result<Option<Point>, TextError> {
        self.validate_for(source)?;
        self.caret_position_with_affinity_validated(source, byte_index, affinity)
    }

    /// Computes multiple affinity-aware caret points after validating the layout once.
    pub fn caret_positions_for_with_affinity(
        &self,
        source: &str,
        byte_indices: &[usize],
        affinity: CaretAffinity,
    ) -> Result<Vec<Option<Point>>, TextError> {
        self.validate_for(source)?;
        let line_edges = self
            .lines
            .iter()
            .map(|line| {
                let runs = line
                    .runs
                    .iter()
                    .map(|run| {
                        let mut clusters = BTreeMap::<usize, (f32, f32)>::new();
                        for glyph in &run.glyphs {
                            let end = glyph.origin.x + glyph.advance.x;
                            let extent = clusters
                                .entry(glyph.cluster)
                                .or_insert((f32::INFINITY, f32::NEG_INFINITY));
                            extent.0 = extent.0.min(glyph.origin.x.min(end));
                            extent.1 = extent.1.max(glyph.origin.x.max(end));
                        }
                        let edges = clusters
                            .into_iter()
                            .map(|(cluster, (left, right))| {
                                let (leading, trailing) = match run.direction {
                                    TextDirection::RightToLeft => (right, left),
                                    _ => (left, right),
                                };
                                (cluster, (leading, trailing))
                            })
                            .collect::<BTreeMap<_, _>>();
                        (run, edges)
                    })
                    .collect::<Vec<_>>();
                (line, runs)
            })
            .collect::<Vec<_>>();

        byte_indices
            .iter()
            .map(|&byte_index| {
                if byte_index > source.len() || !source.is_char_boundary(byte_index) {
                    return Err(TextError::InvalidLayout(
                        "caret byte index must be a UTF-8 boundary inside the source",
                    ));
                }
                let line = match affinity {
                    CaretAffinity::Downstream => line_edges.iter().find(|(line, _)| {
                        byte_index >= line.source_range.start && byte_index < line.source_range.end
                    }),
                    CaretAffinity::Upstream => line_edges.iter().find(|(line, _)| {
                        byte_index > line.source_range.start && byte_index <= line.source_range.end
                    }),
                };
                let Some((line, runs)) = line else {
                    return Ok(None);
                };
                let run = runs.iter().find(|(run, _)| match affinity {
                    CaretAffinity::Downstream => {
                        byte_index >= run.source_range.start && byte_index < run.source_range.end
                    }
                    CaretAffinity::Upstream => {
                        byte_index > run.source_range.start && byte_index <= run.source_range.end
                    }
                });
                let Some((run, clusters)) = run else {
                    return Ok(None);
                };
                let x = match affinity {
                    CaretAffinity::Downstream => {
                        clusters.get(&byte_index).map(|(leading, _)| *leading)
                    }
                    CaretAffinity::Upstream => {
                        let previous = clusters.range(..byte_index).next_back();
                        previous.and_then(|(&cluster, &(_, trailing))| {
                            let next_cluster = clusters
                                .range((
                                    std::ops::Bound::Excluded(cluster),
                                    std::ops::Bound::Unbounded,
                                ))
                                .next()
                                .map(|(&index, _)| index)
                                .unwrap_or(run.source_range.end);
                            (next_cluster == byte_index).then_some(trailing)
                        })
                    }
                };
                Ok(x.filter(|x| x.is_finite())
                    .map(|x| Point::new(x, line.baseline)))
            })
            .collect()
    }

    fn caret_position_with_affinity_validated(
        &self,
        source: &str,
        byte_index: usize,
        affinity: CaretAffinity,
    ) -> Result<Option<Point>, TextError> {
        if byte_index > source.len() || !source.is_char_boundary(byte_index) {
            return Err(TextError::InvalidLayout(
                "caret byte index must be a UTF-8 boundary inside the source",
            ));
        }
        let line = match affinity {
            CaretAffinity::Downstream => self.lines.iter().find(|line| {
                byte_index >= line.source_range.start && byte_index < line.source_range.end
            }),
            CaretAffinity::Upstream => self.lines.iter().find(|line| {
                byte_index > line.source_range.start && byte_index <= line.source_range.end
            }),
        };
        let Some(line) = line else {
            return Ok(None);
        };
        let x = match affinity {
            CaretAffinity::Downstream => downstream_cluster_edge(line, byte_index),
            CaretAffinity::Upstream => upstream_cluster_edge(line, byte_index),
        };
        Ok(x.filter(|x| x.is_finite())
            .map(|x| Point::new(x, line.baseline)))
    }

    /// Computes multiple caret points after validating the layout once.
    pub fn caret_positions_for(
        &self,
        source: &str,
        byte_indices: &[usize],
    ) -> Result<Vec<Option<Point>>, TextError> {
        self.validate_for(source)?;
        byte_indices
            .iter()
            .map(|&byte_index| self.caret_position_validated(source, byte_index))
            .collect()
    }

    fn caret_position_validated(
        &self,
        source: &str,
        byte_index: usize,
    ) -> Result<Option<Point>, TextError> {
        if byte_index > source.len() || !source.is_char_boundary(byte_index) {
            return Err(TextError::InvalidLayout(
                "caret byte index must be a UTF-8 boundary inside the source",
            ));
        }

        let Some(line) = self
            .lines
            .iter()
            .find(|line| {
                byte_index >= line.source_range.start && byte_index < line.source_range.end
            })
            .or_else(|| {
                self.lines
                    .iter()
                    .rev()
                    .find(|line| byte_index == line.source_range.end)
            })
        else {
            return Ok(None);
        };

        let matching = line
            .runs
            .iter()
            .flat_map(|run| {
                run.glyphs
                    .iter()
                    .filter(move |glyph| glyph.cluster == byte_index)
                    .map(move |glyph| (run.direction, glyph))
            })
            .collect::<Vec<_>>();
        let x = if let Some((direction, _)) = matching.first() {
            if matching.iter().any(|(candidate, _)| candidate != direction) {
                None
            } else {
                let edges = matching.iter().map(|(direction, glyph)| match direction {
                    TextDirection::RightToLeft => glyph.origin.x + glyph.advance.x,
                    _ => glyph.origin.x,
                });
                Some(if *direction == TextDirection::RightToLeft {
                    edges.fold(f32::NEG_INFINITY, f32::max)
                } else {
                    edges.fold(f32::INFINITY, f32::min)
                })
            }
        } else if byte_index == line.source_range.end {
            line.runs
                .iter()
                .flat_map(|run| run.glyphs.iter().map(move |glyph| (run.direction, glyph)))
                .max_by_key(|(_, glyph)| glyph.cluster)
                .map(|(direction, glyph)| match direction {
                    TextDirection::RightToLeft => glyph.origin.x,
                    _ => glyph.origin.x + glyph.advance.x,
                })
                .or_else(|| (line.source_range.is_empty()).then_some(0.0))
        } else {
            None
        };
        Ok(x.filter(|x| x.is_finite())
            .map(|x| Point::new(x, line.baseline)))
    }

    /// Returns visual selection rectangles for a logical UTF-8 range.
    ///
    /// A mixed-direction or multi-line selection may produce multiple rectangles. Selected glyph
    /// clusters are included as whole visual units, so ligatures remain selectable even when a
    /// backend does not expose an internal caret edge. Empty and glyph-less ranges return an empty
    /// vector.
    pub fn selection_rects_for(
        &self,
        source: &str,
        range: Range<usize>,
    ) -> Result<Vec<Rect>, TextError> {
        self.validate_for(source)?;
        if !valid_source_range(source, &range) {
            return Err(TextError::InvalidLayout(
                "selection range must be an ordered UTF-8 range inside the source",
            ));
        }
        if range.is_empty() {
            return Ok(Vec::new());
        }
        let mut rectangles = Vec::new();
        for line in &self.lines {
            if range.start >= line.source_range.end || range.end <= line.source_range.start {
                continue;
            }
            let top = line.baseline - self.metrics.ascent;
            let height = self.metrics.ascent + self.metrics.descent;
            for run in &line.runs {
                let mut cluster_extents = BTreeMap::<usize, (f32, f32)>::new();
                for glyph in &run.glyphs {
                    let end = glyph.origin.x + glyph.advance.x;
                    let extent = cluster_extents
                        .entry(glyph.cluster)
                        .or_insert((f32::INFINITY, f32::NEG_INFINITY));
                    extent.0 = extent.0.min(glyph.origin.x.min(end));
                    extent.1 = extent.1.max(glyph.origin.x.max(end));
                }
                let clusters = cluster_extents.keys().copied().collect::<Vec<_>>();
                for (index, &cluster_start) in clusters.iter().enumerate() {
                    let cluster_end = clusters
                        .get(index + 1)
                        .copied()
                        .unwrap_or(run.source_range.end);
                    if cluster_start >= range.end || cluster_end <= range.start {
                        continue;
                    }
                    let (x_min, x_max) = cluster_extents[&cluster_start];
                    if x_min.is_finite() && x_max.is_finite() && x_max > x_min {
                        rectangles.push(Rect::new(x_min, top, x_max - x_min, height));
                    }
                }
            }
        }
        rectangles.sort_by(|left, right| {
            left.origin
                .y
                .total_cmp(&right.origin.y)
                .then_with(|| left.origin.x.total_cmp(&right.origin.x))
        });
        let mut merged: Vec<Rect> = Vec::with_capacity(rectangles.len());
        for rect in rectangles {
            if let Some(previous) = merged.last_mut() {
                let previous_right = previous.origin.x + previous.size.width;
                if (previous.origin.y - rect.origin.y).abs() <= f32::EPSILON
                    && (previous.size.height - rect.size.height).abs() <= f32::EPSILON
                    && rect.origin.x <= previous_right + f32::EPSILON
                {
                    previous.size.width = previous
                        .size
                        .width
                        .max(rect.origin.x + rect.size.width - previous.origin.x);
                    continue;
                }
            }
            merged.push(rect);
        }
        Ok(merged)
    }

    /// Returns a single-line selection rectangle from shaped cluster caret edges.
    /// Multi-line selections or ranges without exact backend cluster edges return `Ok(None)`.
    pub fn selection_rect_for(
        &self,
        source: &str,
        range: Range<usize>,
    ) -> Result<Option<Rect>, TextError> {
        self.validate_for(source)?;
        if !valid_source_range(source, &range) {
            return Err(TextError::InvalidLayout(
                "selection range must be an ordered UTF-8 range inside the source",
            ));
        }
        let Some(start) = self.caret_position_validated(source, range.start)? else {
            return Ok(None);
        };
        let Some(end) = self.caret_position_validated(source, range.end)? else {
            return Ok(None);
        };
        if (start.y - end.y).abs() > f32::EPSILON {
            return Ok(None);
        }
        Ok(Some(Rect::new(
            start.x.min(end.x),
            start.y - self.metrics.ascent,
            (end.x - start.x).abs(),
            self.metrics.ascent + self.metrics.descent,
        )))
    }
}

/// Interface implemented by native or optional pure-Rust shaping/layout providers.
pub trait TextShaper {
    /// Shapes and lays out `source` under the requested style and constraints.
    fn shape(
        &self,
        source: &str,
        style: &TextStyle,
        constraints: TextConstraints,
    ) -> Result<TextLayout, TextError>;
}

/// Decorates a [`TextShaper`] with input and output contract validation.
///
/// Use this at backend boundaries when the provider is external or otherwise not fully trusted.
/// Valid inputs are passed to the wrapped shaper; its result is checked against the original
/// source before it is returned to layout or rendering code.
#[derive(Debug, Clone)]
pub struct ValidatedTextShaper<S> {
    inner: S,
}

impl<S> ValidatedTextShaper<S> {
    pub const fn new(inner: S) -> Self {
        Self { inner }
    }

    pub const fn inner(&self) -> &S {
        &self.inner
    }

    pub fn into_inner(self) -> S {
        self.inner
    }
}

impl<S: TextShaper> TextShaper for ValidatedTextShaper<S> {
    fn shape(
        &self,
        source: &str,
        style: &TextStyle,
        constraints: TextConstraints,
    ) -> Result<TextLayout, TextError> {
        style.validate()?;
        constraints.validate()?;
        let layout = self.inner.shape(source, style, constraints)?;
        layout.validate_for(source)?;
        Ok(layout)
    }
}

/// Input or backend-produced text-layout error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextError {
    InvalidStyle(&'static str),
    InvalidConstraints(&'static str),
    InvalidLayout(&'static str),
    UnsupportedDirection,
    BackendUnavailable,
}

fn downstream_cluster_edge(line: &TextLine, byte_index: usize) -> Option<f32> {
    let run = line
        .runs
        .iter()
        .find(|run| byte_index >= run.source_range.start && byte_index < run.source_range.end)?;
    let glyphs = run
        .glyphs
        .iter()
        .filter(|glyph| glyph.cluster == byte_index)
        .collect::<Vec<_>>();
    if glyphs.is_empty() {
        return None;
    }
    match run.direction {
        TextDirection::RightToLeft => glyphs
            .iter()
            .map(|glyph| glyph.origin.x + glyph.advance.x)
            .reduce(f32::max),
        _ => glyphs.iter().map(|glyph| glyph.origin.x).reduce(f32::min),
    }
}

fn upstream_cluster_edge(line: &TextLine, byte_index: usize) -> Option<f32> {
    let run = line
        .runs
        .iter()
        .find(|run| byte_index > run.source_range.start && byte_index <= run.source_range.end)?;
    let previous_cluster = run
        .glyphs
        .iter()
        .map(|glyph| glyph.cluster)
        .filter(|&cluster| cluster < byte_index)
        .max()?;
    let next_cluster = run
        .glyphs
        .iter()
        .map(|glyph| glyph.cluster)
        .filter(|&cluster| cluster > previous_cluster)
        .min()
        .unwrap_or(run.source_range.end);
    if next_cluster != byte_index {
        return None;
    }
    let glyphs = run
        .glyphs
        .iter()
        .filter(|glyph| glyph.cluster == previous_cluster)
        .collect::<Vec<_>>();
    match run.direction {
        TextDirection::RightToLeft => glyphs.iter().map(|glyph| glyph.origin.x).reduce(f32::min),
        _ => glyphs
            .iter()
            .map(|glyph| glyph.origin.x + glyph.advance.x)
            .reduce(f32::max),
    }
}

fn valid_metrics(metrics: FontMetrics) -> bool {
    metrics.ascent.is_finite()
        && metrics.descent.is_finite()
        && metrics.line_gap.is_finite()
        && metrics.ascent >= 0.0
        && metrics.descent >= 0.0
        && metrics.line_gap >= 0.0
}

fn valid_source_range(source: &str, range: &Range<usize>) -> bool {
    range.start <= range.end
        && range.end <= source.len()
        && source.is_char_boundary(range.start)
        && source.is_char_boundary(range.end)
}

fn point_is_finite(point: Point) -> bool {
    point.x.is_finite() && point.y.is_finite()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct IdentityShaper;

    impl TextShaper for IdentityShaper {
        fn shape(
            &self,
            source: &str,
            _style: &TextStyle,
            _constraints: TextConstraints,
        ) -> Result<TextLayout, TextError> {
            let glyphs = source
                .char_indices()
                .map(|(cluster, character)| PositionedGlyph {
                    id: GlyphId(u32::from(character)),
                    cluster,
                    origin: Point::new(cluster as f32, 0.0),
                    advance: Point::new(1.0, 0.0),
                    raster: None,
                })
                .collect();
            let line = TextLine {
                source_range: 0..source.len(),
                baseline: 1.0,
                advance: source.chars().count() as f32,
                runs: vec![GlyphRun {
                    font: FontId(1),
                    direction: TextDirection::LeftToRight,
                    source_range: 0..source.len(),
                    glyphs,
                }],
            };
            Ok(TextLayout {
                size: Size::new(line.advance, 2.0),
                metrics: FontMetrics {
                    ascent: 1.0,
                    descent: 1.0,
                    line_gap: 0.0,
                },
                lines: vec![line],
            })
        }
    }

    #[test]
    fn style_and_constraints_reject_invalid_numeric_values() {
        assert!(TextStyle::default().validate().is_ok());
        assert!(TextConstraints::default().validate().is_ok());
        assert!(TextConstraints {
            max_width: Some(0.0),
            max_height: None,
        }
        .validate()
        .is_ok());

        let infinite_size = TextStyle {
            font_size: f32::INFINITY,
            ..Default::default()
        };
        assert!(matches!(
            infinite_size.validate(),
            Err(TextError::InvalidStyle(_))
        ));
        let zero_line_height = TextStyle {
            font_size: 16.0,
            line_height: Some(0.0),
            ..Default::default()
        };
        assert!(matches!(
            zero_line_height.validate(),
            Err(TextError::InvalidStyle(_))
        ));
        assert!(matches!(
            TextConstraints {
                max_width: Some(f32::NAN),
                max_height: None,
            }
            .validate(),
            Err(TextError::InvalidConstraints(_))
        ));
    }

    #[test]
    fn layout_validation_rejects_overflowing_derived_geometry() {
        let shaper = IdentityShaper;
        let mut layout = shaper
            .shape("x", &TextStyle::default(), TextConstraints::default())
            .unwrap();
        layout.lines[0].runs[0].glyphs[0].origin.x = f32::MAX;
        layout.lines[0].runs[0].glyphs[0].advance.x = f32::MAX;
        assert!(matches!(
            layout.validate_for("x"),
            Err(TextError::InvalidLayout(_))
        ));

        let mut layout = shaper
            .shape("x", &TextStyle::default(), TextConstraints::default())
            .unwrap();
        layout.metrics.ascent = f32::MAX;
        layout.metrics.descent = f32::MAX;
        assert!(matches!(
            layout.validate_for("x"),
            Err(TextError::InvalidLayout(_))
        ));
    }

    #[test]
    fn shaper_contract_preserves_utf8_cluster_boundaries() {
        let source = "Aé";
        let style = TextStyle::default();
        let layout = IdentityShaper
            .shape(source, &style, TextConstraints::default())
            .unwrap();
        assert_eq!(layout.lines.len(), 1);
        assert_eq!(layout.lines[0].runs[0].glyphs.len(), 2);
        assert!(layout.validate_for(source).is_ok());

        let mut invalid = layout;
        invalid.lines[0].runs[0].glyphs[1].cluster = 2;
        assert!(matches!(
            invalid.validate_for(source),
            Err(TextError::InvalidLayout(_))
        ));
    }

    #[test]
    fn shaped_caret_and_selection_use_cluster_edges_and_preserve_direction() {
        let glyph = |cluster, x, advance| PositionedGlyph {
            id: GlyphId(1),
            cluster,
            origin: Point::new(x, 0.0),
            advance: Point::new(advance, 0.0),
            raster: None,
        };
        let layout = TextLayout {
            size: Size::new(12.0, 10.0),
            metrics: FontMetrics {
                ascent: 6.0,
                descent: 2.0,
                line_gap: 2.0,
            },
            lines: vec![TextLine {
                source_range: 0..2,
                baseline: 8.0,
                advance: 12.0,
                runs: vec![GlyphRun {
                    font: FontId(1),
                    direction: TextDirection::LeftToRight,
                    source_range: 0..2,
                    glyphs: vec![glyph(0, 0.0, 5.0), glyph(1, 5.0, 7.0)],
                }],
            }],
        };
        assert_eq!(
            layout.caret_position_for("ab", 0).unwrap(),
            Some(Point::new(0.0, 8.0))
        );
        assert_eq!(
            layout.caret_position_for("ab", 1).unwrap(),
            Some(Point::new(5.0, 8.0))
        );
        assert_eq!(
            layout.caret_position_for("ab", 2).unwrap(),
            Some(Point::new(12.0, 8.0))
        );
        assert_eq!(
            layout.selection_rect_for("ab", 0..2).unwrap(),
            Some(Rect::new(0.0, 2.0, 12.0, 8.0))
        );

        let mut rtl = layout.clone();
        rtl.lines[0].runs[0].direction = TextDirection::RightToLeft;
        rtl.lines[0].runs[0].source_range = 0..4;
        rtl.lines[0].source_range = 0..4;
        rtl.lines[0].runs[0].glyphs = vec![glyph(0, 5.0, 5.0), glyph(2, 0.0, 5.0)];
        rtl.lines[0].advance = 10.0;
        rtl.size.width = 10.0;
        assert_eq!(
            rtl.caret_position_for("אב", 0).unwrap(),
            Some(Point::new(10.0, 8.0))
        );
        assert_eq!(
            rtl.caret_position_for("אב", "אב".len()).unwrap(),
            Some(Point::new(0.0, 8.0))
        );
        assert_eq!(
            rtl.selection_rect_for("אב", 0.."אב".len()).unwrap(),
            Some(Rect::new(0.0, 2.0, 10.0, 8.0))
        );
    }

    #[test]
    fn shaped_selection_returns_disjoint_visual_ranges_for_bidi_runs() {
        let source = "aאb";
        let layout = TextLayout {
            size: Size::new(15.0, 12.0),
            metrics: FontMetrics {
                ascent: 8.0,
                descent: 4.0,
                line_gap: 0.0,
            },
            lines: vec![TextLine {
                source_range: 0..source.len(),
                baseline: 9.0,
                advance: 15.0,
                runs: vec![
                    GlyphRun {
                        font: FontId(1),
                        direction: TextDirection::LeftToRight,
                        source_range: 0..1,
                        glyphs: vec![PositionedGlyph {
                            id: GlyphId(1),
                            cluster: 0,
                            origin: Point::new(0.0, 0.0),
                            advance: Point::new(5.0, 0.0),
                            raster: None,
                        }],
                    },
                    GlyphRun {
                        font: FontId(2),
                        direction: TextDirection::RightToLeft,
                        source_range: 1..3,
                        glyphs: vec![PositionedGlyph {
                            id: GlyphId(2),
                            cluster: 1,
                            origin: Point::new(10.0, 0.0),
                            advance: Point::new(5.0, 0.0),
                            raster: None,
                        }],
                    },
                    GlyphRun {
                        font: FontId(1),
                        direction: TextDirection::LeftToRight,
                        source_range: 3..4,
                        glyphs: vec![PositionedGlyph {
                            id: GlyphId(3),
                            cluster: 3,
                            origin: Point::new(5.0, 0.0),
                            advance: Point::new(5.0, 0.0),
                            raster: None,
                        }],
                    },
                ],
            }],
        };
        assert_eq!(
            layout.selection_rects_for(source, 0..3).unwrap(),
            vec![
                Rect::new(0.0, 1.0, 5.0, 12.0),
                Rect::new(10.0, 1.0, 5.0, 12.0)
            ]
        );
        assert!(layout.selection_rects_for(source, 1..1).unwrap().is_empty());
    }

    #[test]
    fn caret_affinity_distinguishes_mixed_direction_run_edges() {
        let source = "aא";
        let layout = TextLayout {
            size: Size::new(10.0, 12.0),
            metrics: FontMetrics {
                ascent: 8.0,
                descent: 4.0,
                line_gap: 0.0,
            },
            lines: vec![TextLine {
                source_range: 0..source.len(),
                baseline: 9.0,
                advance: 10.0,
                runs: vec![
                    GlyphRun {
                        font: FontId(1),
                        direction: TextDirection::LeftToRight,
                        source_range: 0..1,
                        glyphs: vec![PositionedGlyph {
                            id: GlyphId(1),
                            cluster: 0,
                            origin: Point::new(0.0, 0.0),
                            advance: Point::new(5.0, 0.0),
                            raster: None,
                        }],
                    },
                    GlyphRun {
                        font: FontId(2),
                        direction: TextDirection::RightToLeft,
                        source_range: 1..source.len(),
                        glyphs: vec![PositionedGlyph {
                            id: GlyphId(2),
                            cluster: 1,
                            origin: Point::new(5.0, 0.0),
                            advance: Point::new(5.0, 0.0),
                            raster: None,
                        }],
                    },
                ],
            }],
        };
        assert_eq!(
            layout
                .caret_position_for_with_affinity(source, 1, CaretAffinity::Upstream)
                .unwrap(),
            Some(Point::new(5.0, 9.0))
        );
        assert_eq!(
            layout
                .caret_position_for_with_affinity(source, 1, CaretAffinity::Downstream)
                .unwrap(),
            Some(Point::new(10.0, 9.0))
        );
        assert_eq!(
            layout
                .caret_position_for_with_affinity(source, 0, CaretAffinity::Upstream)
                .unwrap(),
            None
        );
        assert!(matches!(
            layout.caret_position_for_with_affinity(source, 2, CaretAffinity::Downstream),
            Err(TextError::InvalidLayout(_))
        ));
    }

    #[test]
    fn caret_affinity_tracks_both_sides_of_wrapped_line_boundaries() {
        let layout = TextLayout {
            size: Size::new(7.0, 24.0),
            metrics: FontMetrics {
                ascent: 8.0,
                descent: 4.0,
                line_gap: 0.0,
            },
            lines: vec![
                TextLine {
                    source_range: 0..1,
                    baseline: 9.0,
                    advance: 5.0,
                    runs: vec![GlyphRun {
                        font: FontId(1),
                        direction: TextDirection::LeftToRight,
                        source_range: 0..1,
                        glyphs: vec![PositionedGlyph {
                            id: GlyphId(1),
                            cluster: 0,
                            origin: Point::ZERO,
                            advance: Point::new(5.0, 0.0),
                            raster: None,
                        }],
                    }],
                },
                TextLine {
                    source_range: 1..2,
                    baseline: 21.0,
                    advance: 7.0,
                    runs: vec![GlyphRun {
                        font: FontId(1),
                        direction: TextDirection::LeftToRight,
                        source_range: 1..2,
                        glyphs: vec![PositionedGlyph {
                            id: GlyphId(2),
                            cluster: 1,
                            origin: Point::ZERO,
                            advance: Point::new(7.0, 0.0),
                            raster: None,
                        }],
                    }],
                },
            ],
        };
        assert_eq!(
            layout
                .caret_position_for_with_affinity("ab", 1, CaretAffinity::Upstream)
                .unwrap(),
            Some(Point::new(5.0, 9.0))
        );
        assert_eq!(
            layout
                .caret_position_for_with_affinity("ab", 1, CaretAffinity::Downstream)
                .unwrap(),
            Some(Point::new(0.0, 21.0))
        );
    }

    #[test]
    fn shaped_caret_falls_back_when_layout_has_no_exact_ligature_edge() {
        let layout = TextLayout {
            size: Size::new(8.0, 10.0),
            metrics: FontMetrics {
                ascent: 7.0,
                descent: 3.0,
                line_gap: 0.0,
            },
            lines: vec![TextLine {
                source_range: 0..2,
                baseline: 8.0,
                advance: 8.0,
                runs: vec![GlyphRun {
                    font: FontId(1),
                    direction: TextDirection::LeftToRight,
                    source_range: 0..2,
                    glyphs: vec![PositionedGlyph {
                        id: GlyphId(2),
                        cluster: 0,
                        origin: Point::ZERO,
                        advance: Point::new(8.0, 0.0),
                        raster: None,
                    }],
                }],
            }],
        };
        assert_eq!(layout.caret_position_for("fi", 1).unwrap(), None);
        assert_eq!(
            layout
                .caret_position_for_with_affinity("fi", 1, CaretAffinity::Upstream)
                .unwrap(),
            None
        );
        assert_eq!(
            layout
                .caret_position_for_with_affinity("fi", 1, CaretAffinity::Downstream)
                .unwrap(),
            None
        );
        assert_eq!(
            layout
                .caret_position_for_with_affinity("fi", 2, CaretAffinity::Upstream)
                .unwrap(),
            Some(Point::new(8.0, 8.0))
        );
        assert!(matches!(
            layout.caret_position_for("é", 1),
            Err(TextError::InvalidLayout(_))
        ));
    }

    struct InvalidLayoutShaper;

    impl TextShaper for InvalidLayoutShaper {
        fn shape(
            &self,
            _source: &str,
            _style: &TextStyle,
            _constraints: TextConstraints,
        ) -> Result<TextLayout, TextError> {
            Ok(TextLayout {
                size: Size::new(1.0, 1.0),
                metrics: FontMetrics::default(),
                lines: vec![TextLine {
                    source_range: 0..2,
                    baseline: 1.0,
                    advance: 1.0,
                    runs: Vec::new(),
                }],
            })
        }
    }

    struct MustNotBeCalled;

    impl TextShaper for MustNotBeCalled {
        fn shape(
            &self,
            _source: &str,
            _style: &TextStyle,
            _constraints: TextConstraints,
        ) -> Result<TextLayout, TextError> {
            panic!("invalid input must be rejected before calling the backend");
        }
    }

    #[test]
    fn text_layout_rejects_malformed_glyph_raster_data() {
        let shaper = IdentityShaper;
        let mut layout = shaper
            .shape("x", &TextStyle::default(), TextConstraints::default())
            .unwrap();
        layout.lines[0].runs[0].glyphs[0].raster = Some(GlyphRaster {
            width: 1,
            height: 1,
            offset: Point::ZERO,
            coverage: Vec::new(),
        });

        assert!(matches!(
            layout.validate_for("x"),
            Err(TextError::InvalidLayout(_))
        ));
    }

    #[test]
    fn validated_shaper_rejects_invalid_backend_layouts() {
        let shaper = ValidatedTextShaper::new(InvalidLayoutShaper);
        assert!(matches!(
            shaper.shape("x", &TextStyle::default(), TextConstraints::default()),
            Err(TextError::InvalidLayout(_))
        ));
    }

    #[test]
    fn validated_shaper_rejects_invalid_inputs_before_backend_call() {
        let shaper = ValidatedTextShaper::new(MustNotBeCalled);
        let bad_style = TextStyle {
            font_size: f32::NAN,
            ..Default::default()
        };
        assert!(matches!(
            shaper.shape("x", &bad_style, TextConstraints::default()),
            Err(TextError::InvalidStyle(_))
        ));
        assert!(matches!(
            shaper.shape(
                "x",
                &TextStyle::default(),
                TextConstraints {
                    max_width: Some(f32::INFINITY),
                    max_height: None,
                }
            ),
            Err(TextError::InvalidConstraints(_))
        ));
    }

    #[test]
    fn font_weight_stays_in_the_standard_range() {
        assert_eq!(FontWeight::new(700).unwrap().value(), 700);
        assert!(FontWeight::new(0).is_none());
        assert!(FontWeight::new(901).is_none());
    }
}
