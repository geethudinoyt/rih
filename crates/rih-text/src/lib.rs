//! Backend-neutral text styling, shaping, and layout contracts for RIH.
//!
//! This crate intentionally provides no font parser, shaper, or rasterizer. Platform adapters can
//! implement [`TextShaper`] using native text APIs, while optional pure-Rust implementations can
//! provide the same contract without becoming a default runtime dependency. The software renderer's
//! deterministic bitmap text remains available as a fallback.

use std::ops::Range;

use rih_core::{Point, Size};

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
        if !valid_metrics(self.metrics) {
            return Err(TextError::InvalidLayout(
                "font metrics must be finite and non-negative",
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
            if !line.baseline.is_finite() || !line.advance.is_finite() || line.advance < 0.0 {
                return Err(TextError::InvalidLayout(
                    "line baseline and advance must be finite; advance must be non-negative",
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
                    if !point_is_finite(glyph.origin) || !point_is_finite(glyph.advance) {
                        return Err(TextError::InvalidLayout(
                            "glyph origins and advances must be finite",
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
                                "glyph raster must have finite offsets and one coverage value per pixel",
                            ));
                        }
                    }
                }
            }
        }
        Ok(())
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
