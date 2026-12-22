//! Shared single-line label painting and measurement for primitive widgets.

use rih_core::{Color, Point};
use rih_render::{DisplayList, DrawCommand};

#[cfg(feature = "cosmic-text")]
use rih_text::{CosmicTextShaper, TextConstraints, TextShaper, TextStyle};
#[cfg(feature = "cosmic-text")]
use std::sync::OnceLock;

#[cfg(feature = "cosmic-text")]
fn shape(content: &str, font_size: f32) -> Option<rih_text::TextLayout> {
    static SYSTEM_SHAPER: OnceLock<CosmicTextShaper> = OnceLock::new();
    let shaper = SYSTEM_SHAPER.get_or_init(CosmicTextShaper::new);
    let style = TextStyle {
        font_size,
        ..TextStyle::default()
    };
    shaper
        .shape(content, &style, TextConstraints::default())
        .ok()
}

/// Pushes shaped text when the system shaper is available, else the bitmap fallback.
pub(crate) fn push_label(
    list: &mut DisplayList,
    origin: Point,
    content: &str,
    font_size: f32,
    color: Color,
) {
    #[cfg(feature = "cosmic-text")]
    if let Some(layout) = shape(content, font_size) {
        list.push(DrawCommand::DrawTextLayout {
            origin,
            text: content.to_string(),
            layout,
            color,
            fallback_font_size: font_size,
        });
        return;
    }
    list.push(DrawCommand::DrawText {
        origin,
        text: content.to_string(),
        color,
        font_size,
    });
}

/// Natural single-line width, falling back to an average glyph advance.
pub(crate) fn label_width(content: &str, font_size: f32) -> f32 {
    #[cfg(feature = "cosmic-text")]
    if let Some(layout) = shape(content, font_size) {
        return layout.size.width;
    }
    content.chars().count() as f32 * 0.6 * font_size
}
