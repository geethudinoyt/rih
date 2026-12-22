//! Design tokens: one palette, type scale, spacing ladder, radius scale and
//! elevation shared by every widget.
//!
//! Tokens are plain data with no global state - pass a [`Tokens`] to a widget
//! (for example [`Button::with_tokens`](crate::Button::with_tokens)) and the
//! widget styles itself from it. [`Tokens::dark`] is the default.

use rih_core::Color;
use rih_render::{BorderRadius, BoxShadow};

/// A complete design-token set.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tokens {
    // Colour roles.
    pub background: Color,
    pub surface: Color,
    pub surface_raised: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub text: Color,
    pub text_muted: Color,
    pub border: Color,

    // Spacing ladder in logical pixels.
    pub space_xs: f32,
    pub space_s: f32,
    pub space_m: f32,
    pub space_l: f32,
    pub space_xl: f32,

    // Type scale in logical pixels.
    pub text_caption: f32,
    pub text_body: f32,
    pub text_title: f32,
    pub text_display: f32,

    // Radius scale.
    pub radius_s: BorderRadius,
    pub radius_m: BorderRadius,
    pub radius_l: BorderRadius,
    pub radius_pill: BorderRadius,
}

impl Tokens {
    /// The dark theme used by the examples and the music app.
    pub fn dark() -> Self {
        Self {
            background: Color::from_hex(0x0B0F19),
            surface: Color::from_hex(0x11151F),
            surface_raised: Color::from_hex(0x181D29),
            accent: Color::from_hex(0x7C5CFF),
            on_accent: Color::from_hex(0xF7F5FF),
            text: Color::from_hex(0xF2F4F8),
            text_muted: Color::from_hex(0x8A93A6),
            border: Color::from_hex(0x232838),
            space_xs: 4.0,
            space_s: 8.0,
            space_m: 12.0,
            space_l: 16.0,
            space_xl: 24.0,
            text_caption: 11.0,
            text_body: 14.0,
            text_title: 20.0,
            text_display: 28.0,
            radius_s: BorderRadius::all(6.0),
            radius_m: BorderRadius::all(10.0),
            radius_l: BorderRadius::all(16.0),
            radius_pill: BorderRadius::all(999.0),
        }
    }

    /// A light theme with the same scale and roles.
    pub fn light() -> Self {
        Self {
            background: Color::from_hex(0xF7F8FA),
            surface: Color::WHITE,
            surface_raised: Color::from_hex(0xEEF0F4),
            accent: Color::from_hex(0x4F46E5),
            on_accent: Color::WHITE,
            text: Color::from_hex(0x111827),
            text_muted: Color::from_hex(0x6B7280),
            border: Color::from_hex(0xD7DBE3),
            ..Self::dark()
        }
    }

    /// Small resting shadow for cards and raised surfaces.
    pub fn elevation_low(&self) -> BoxShadow {
        BoxShadow {
            offset_x: 0.0,
            offset_y: 2.0,
            blur_radius: 8.0,
            spread: 0.0,
            color: Color::rgba(0.0, 0.0, 0.0, 0.25),
        }
    }

    /// Larger shadow for popovers and the accent control.
    pub fn elevation_high(&self) -> BoxShadow {
        BoxShadow {
            offset_x: 0.0,
            offset_y: 8.0,
            blur_radius: 24.0,
            spread: -4.0,
            color: Color::rgba(0.0, 0.0, 0.0, 0.4),
        }
    }
}

impl Default for Tokens {
    fn default() -> Self {
        Self::dark()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_are_ordered_and_positive() {
        let tokens = Tokens::dark();
        assert!(0.0 < tokens.space_xs);
        assert!(tokens.space_xs < tokens.space_s);
        assert!(tokens.space_s < tokens.space_m);
        assert!(tokens.space_m < tokens.space_l);
        assert!(tokens.space_l < tokens.space_xl);
        assert!(tokens.text_caption < tokens.text_body);
        assert!(tokens.text_body < tokens.text_title);
        assert!(tokens.text_title < tokens.text_display);
    }

    #[test]
    fn dark_and_light_differ_in_colour_but_share_the_scale() {
        let dark = Tokens::dark();
        let light = Tokens::light();
        assert_ne!(dark.background, light.background);
        assert_ne!(dark.text, light.text);
        assert_eq!(dark.space_m, light.space_m);
        assert_eq!(dark.text_body, light.text_body);
        assert_eq!(Tokens::default(), dark);
    }
}
