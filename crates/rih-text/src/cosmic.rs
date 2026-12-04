//! Optional system-font shaper powered by `cosmic-text`.
//!
//! Enable the `cosmic-text` Cargo feature to use this provider. The adapter returns positioned
//! glyph runs and line metrics; renderers without a glyph rasterizer can still use the source-text
//! fallback carried by `DrawTextLayout`.

use std::collections::HashMap;
use std::sync::Mutex;

use cosmic_text::{
    Align, Attrs, Buffer, Family, FontSystem, Metrics, Shaping, Style, SwashCache, SwashContent,
    Weight, Wrap,
};
use rih_core::{Point, Size};

use crate::{
    FontId, FontMetrics, FontSlant, GlyphId, GlyphRaster, GlyphRun, PositionedGlyph, TextAlignment,
    TextConstraints, TextDirection, TextError, TextLayout, TextLine, TextShaper, TextStyle,
    TextWrap,
};

struct CosmicState {
    font_system: FontSystem,
    swash_cache: SwashCache,
    font_ids: HashMap<cosmic_text::fontdb::ID, FontId>,
    next_font_id: u64,
}

/// Advanced system-font shaping and line layout backed by Cosmic Text.
///
/// A single font database is retained and protected by a mutex so one instance can be shared
/// between threads. `FontId` values are stable for the lifetime of this shaper instance.
pub struct CosmicTextShaper {
    state: Mutex<CosmicState>,
}

impl CosmicTextShaper {
    /// Loads the host's system fonts. Construct once and share the shaper where possible.
    pub fn new() -> Self {
        Self {
            state: Mutex::new(CosmicState {
                font_system: FontSystem::new(),
                swash_cache: SwashCache::new(),
                font_ids: HashMap::new(),
                next_font_id: 1,
            }),
        }
    }

    fn font_id_for(
        state: &mut CosmicState,
        cosmic_id: cosmic_text::fontdb::ID,
    ) -> Result<FontId, TextError> {
        if let Some(id) = state.font_ids.get(&cosmic_id) {
            return Ok(*id);
        }
        let id = FontId(state.next_font_id);
        state.next_font_id = state
            .next_font_id
            .checked_add(1)
            .ok_or(TextError::BackendUnavailable)?;
        state.font_ids.insert(cosmic_id, id);
        Ok(id)
    }

    fn glyph_raster(
        state: &mut CosmicState,
        glyph: &cosmic_text::LayoutGlyph,
        line_y: f32,
    ) -> Option<GlyphRaster> {
        let physical = glyph.physical((0.0, line_y), 1.0);
        let CosmicState {
            font_system,
            swash_cache,
            ..
        } = state;
        let Some(image) = swash_cache
            .get_image(font_system, physical.cache_key)
            .clone()
        else {
            // Space-like glyphs have advances but no ink; represent them as empty masks so they
            // do not force the whole line back to the 5×7 source-text fallback.
            return Some(GlyphRaster {
                width: 0,
                height: 0,
                offset: Point::ZERO,
                coverage: Vec::new(),
            });
        };
        if image.content != SwashContent::Mask {
            return None;
        }
        let expected =
            (image.placement.width as usize).checked_mul(image.placement.height as usize)?;
        if image.data.len() != expected {
            return None;
        }
        Some(GlyphRaster {
            width: image.placement.width,
            height: image.placement.height,
            offset: Point::new(
                physical.x as f32 - (glyph.x + glyph.x_offset) + image.placement.left as f32,
                physical.y as f32
                    - line_y
                    - (glyph.y - glyph.y_offset)
                    - image.placement.top as f32,
            ),
            coverage: image.data,
        })
    }
}

impl Default for CosmicTextShaper {
    fn default() -> Self {
        Self::new()
    }
}

impl TextShaper for CosmicTextShaper {
    fn shape(
        &self,
        source: &str,
        style: &TextStyle,
        constraints: TextConstraints,
    ) -> Result<TextLayout, TextError> {
        style.validate()?;
        constraints.validate()?;
        if style.direction != TextDirection::Auto {
            return Err(TextError::UnsupportedDirection);
        }

        let font_size = style.font_size;
        let line_height = style.line_height.unwrap_or(font_size * 1.2);
        if !line_height.is_finite() || line_height <= 0.0 {
            return Err(TextError::InvalidStyle(
                "resolved line height must be finite and positive",
            ));
        }
        let letter_spacing_em = style.letter_spacing / font_size;
        if !letter_spacing_em.is_finite() {
            return Err(TextError::InvalidStyle(
                "letter spacing relative to font size must be finite",
            ));
        }

        let mut attrs = Attrs::new()
            .weight(Weight(style.weight.value()))
            .style(match style.slant {
                FontSlant::Upright => Style::Normal,
                FontSlant::Italic => Style::Italic,
                FontSlant::Oblique => Style::Oblique,
            })
            .letter_spacing(letter_spacing_em);
        if let Some(family) = style.font_families.first() {
            attrs = attrs.family(Family::Name(family));
        }

        let alignment = match style.alignment {
            TextAlignment::Start => Align::Left,
            TextAlignment::Center => Align::Center,
            TextAlignment::End => Align::End,
            TextAlignment::Justify => Align::Justified,
        };
        let wrap = match style.wrap {
            TextWrap::NoWrap => Wrap::None,
            TextWrap::Word => Wrap::WordOrGlyph,
            TextWrap::Grapheme => Wrap::Glyph,
        };

        let mut state = self
            .state
            .lock()
            .map_err(|_| TextError::BackendUnavailable)?;
        let mut buffer = Buffer::new(&mut state.font_system, Metrics::new(font_size, line_height));
        buffer.set_size(constraints.max_width, constraints.max_height);
        buffer.set_wrap(wrap);
        buffer.set_text(source, &attrs, Shaping::Advanced, Some(alignment));
        buffer.shape_until_scroll(&mut state.font_system, false);

        let line_starts = source_line_starts(source);
        let mut lines = Vec::new();
        let mut max_width: f32 = 0.0;
        let mut height: f32 = 0.0;
        let mut ascent: f32 = 0.0;
        let mut descent: f32 = 0.0;

        for run in buffer.layout_runs() {
            let source_start = *line_starts.get(run.line_i).ok_or(TextError::InvalidLayout(
                "shaper returned an unknown line index",
            ))?;
            let mut line_start = usize::MAX;
            let mut line_end = 0usize;
            let mut glyph_runs: Vec<GlyphRun> = Vec::new();

            for glyph in run.glyphs {
                let cluster = source_start
                    .checked_add(glyph.start)
                    .ok_or(TextError::InvalidLayout("glyph cluster offset overflowed"))?;
                let cluster_end = source_start
                    .checked_add(glyph.end)
                    .ok_or(TextError::InvalidLayout("glyph range offset overflowed"))?;
                line_start = line_start.min(cluster);
                line_end = line_end.max(cluster_end);

                let font = Self::font_id_for(&mut state, glyph.font_id)?;
                let direction = if glyph.level.is_rtl() {
                    TextDirection::RightToLeft
                } else {
                    TextDirection::LeftToRight
                };
                let glyph_source = cluster..cluster_end;
                let positioned = PositionedGlyph {
                    id: GlyphId(u32::from(glyph.glyph_id)),
                    cluster,
                    origin: Point::new(glyph.x + glyph.x_offset, glyph.y - glyph.y_offset),
                    advance: Point::new(glyph.w, 0.0),
                    raster: Self::glyph_raster(&mut state, glyph, run.line_y),
                };

                if let Some(last_run) = glyph_runs
                    .last_mut()
                    .filter(|last| last.font == font && last.direction == direction)
                {
                    last_run.source_range.start =
                        last_run.source_range.start.min(glyph_source.start);
                    last_run.source_range.end = last_run.source_range.end.max(glyph_source.end);
                    last_run.glyphs.push(positioned);
                } else {
                    glyph_runs.push(GlyphRun {
                        font,
                        direction,
                        source_range: glyph_source,
                        glyphs: vec![positioned],
                    });
                }
            }

            let source_range = if line_start == usize::MAX {
                source_start..source_start
            } else {
                line_start..line_end
            };
            max_width = max_width.max(run.line_w);
            height = height.max(run.line_top + run.line_height);
            ascent = ascent.max((run.line_y - run.line_top).max(0.0));
            descent = descent.max((run.line_top + run.line_height - run.line_y).max(0.0));
            lines.push(TextLine {
                source_range,
                baseline: run.line_y,
                advance: run.line_w.max(0.0),
                runs: glyph_runs,
            });
        }

        if lines.is_empty() {
            ascent = font_size * 0.8;
            descent = font_size * 0.2;
        }
        let metrics = FontMetrics {
            ascent,
            descent,
            line_gap: (line_height - ascent - descent).max(0.0),
        };
        let layout = TextLayout {
            size: Size::new(max_width, height),
            metrics,
            lines,
        };
        layout.validate_for(source)?;
        Ok(layout)
    }
}

fn source_line_starts(source: &str) -> Vec<usize> {
    let bytes = source.as_bytes();
    let mut starts = vec![0];
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\r' => {
                index += 1;
                if bytes.get(index) == Some(&b'\n') {
                    index += 1;
                }
                starts.push(index);
            }
            b'\n' => {
                index += 1;
                starts.push(index);
            }
            _ => index += 1,
        }
    }
    starts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CaretAffinity;

    #[test]
    fn cosmic_shaper_returns_valid_utf8_clustered_layout() {
        let shaper = CosmicTextShaper::new();
        let source = "office café";
        let layout = shaper
            .shape(source, &TextStyle::default(), TextConstraints::default())
            .unwrap();

        assert!(layout.validate_for(source).is_ok());
        assert!(!layout.lines.is_empty());
        assert!(!layout.lines[0].runs.is_empty());
        let glyphs: Vec<_> = layout.lines[0]
            .runs
            .iter()
            .flat_map(|run| &run.glyphs)
            .collect();
        assert!(glyphs
            .iter()
            .all(|glyph| source.is_char_boundary(glyph.cluster)));
        assert!(glyphs.iter().all(|glyph| glyph.raster.is_some()));
        let start = layout.caret_position_for(source, 0).unwrap();
        let end = layout.caret_position_for(source, source.len()).unwrap();
        assert!(start.is_some() && end.is_some());
        assert!(layout
            .selection_rect_for(source, 0..source.len())
            .unwrap()
            .is_some());
    }

    #[test]
    fn cosmic_shaper_exposes_caret_affinity_for_mixed_scripts() {
        let shaper = CosmicTextShaper::new();
        let source = "abc אבג xyz";
        let layout = shaper
            .shape(source, &TextStyle::default(), TextConstraints::default())
            .unwrap();
        let boundaries = source
            .char_indices()
            .map(|(index, _)| index)
            .chain(std::iter::once(source.len()))
            .collect::<Vec<_>>();
        let upstream = layout
            .caret_positions_for_with_affinity(source, &boundaries, CaretAffinity::Upstream)
            .unwrap();
        let downstream = layout
            .caret_positions_for_with_affinity(source, &boundaries, CaretAffinity::Downstream)
            .unwrap();
        for positions in [&upstream, &downstream] {
            assert_eq!(positions.len(), boundaries.len());
            assert!(positions
                .iter()
                .flatten()
                .all(|point| point.x.is_finite() && point.y.is_finite()));
        }
        assert!(
            upstream
                .iter()
                .zip(&downstream)
                .any(|(upstream, downstream)| {
                    matches!((upstream, downstream), (Some(upstream), Some(downstream))
                if (upstream.x - downstream.x).abs() > f32::EPSILON
                    || (upstream.y - downstream.y).abs() > f32::EPSILON)
                }),
            "mixed-direction text should expose distinct affinity positions"
        );
        let hebrew_start = source.find("אבג").unwrap();
        assert!(!layout
            .selection_rects_for(source, hebrew_start..hebrew_start + "אבג".len())
            .unwrap()
            .is_empty());
    }

    #[test]
    fn cosmic_shaper_handles_wrapping_and_paragraph_breaks() {
        let shaper = CosmicTextShaper::new();
        let source = "office café\nمرحبا";
        let layout = shaper
            .shape(
                source,
                &TextStyle::default(),
                TextConstraints {
                    max_width: Some(48.0),
                    max_height: None,
                },
            )
            .unwrap();

        assert!(layout.lines.len() >= 2);
        assert!(layout.validate_for(source).is_ok());
    }

    #[test]
    fn source_line_offsets_handle_lf_crlf_and_cr() {
        assert_eq!(source_line_starts("A\nB\r\nC\rD"), vec![0, 2, 5, 7]);
    }

    #[test]
    fn cosmic_shaper_reports_explicit_direction_as_unsupported() {
        let shaper = CosmicTextShaper::new();
        let style = TextStyle {
            direction: TextDirection::RightToLeft,
            ..Default::default()
        };
        assert_eq!(
            shaper.shape("text", &style, TextConstraints::default()),
            Err(TextError::UnsupportedDirection)
        );
    }
}
