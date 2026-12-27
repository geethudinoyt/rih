//! RGBA color representation and utilities.

/// An RGBA color with components in `[0.0, 1.0]`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const TRANSPARENT: Self = Self::rgba(0.0, 0.0, 0.0, 0.0);
    pub const BLACK: Self = Self::rgb(0.0, 0.0, 0.0);
    pub const WHITE: Self = Self::rgb(1.0, 1.0, 1.0);

    pub const fn rgb(r: f32, g: f32, b: f32) -> Self {
        Self { r, g, b, a: 1.0 }
    }

    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    /// Creates a color from an `0xRRGGBB` hex integer.
    /// Creates a color from a 24-bit `0xRRGGBB` value.
    ///
    /// ```
    /// use rih_core::Color;
    ///
    /// let color = Color::from_hex(0x12_34_56);
    /// assert_eq!(color.to_rgba8(), [0x12, 0x34, 0x56, 255]);
    /// ```
    pub fn from_hex(hex: u32) -> Self {
        let r = ((hex >> 16) & 0xFF) as f32 / 255.0;
        let g = ((hex >> 8) & 0xFF) as f32 / 255.0;
        let b = (hex & 0xFF) as f32 / 255.0;
        Self::rgb(r, g, b)
    }

    /// Linearly interpolates between `self` and `other` by `t` in `[0.0, 1.0]`.
    pub fn lerp(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        let inverse_t = 1.0 - t;
        Self {
            r: self.r * inverse_t + other.r * t,
            g: self.g * inverse_t + other.g * t,
            b: self.b * inverse_t + other.b * t,
            a: self.a * inverse_t + other.a * t,
        }
    }

    /// Converts to 8-bit `[r, g, b, a]` bytes for software/GPU buffers.
    pub fn to_rgba8(self) -> [u8; 4] {
        [
            (self.r.clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.g.clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.b.clamp(0.0, 1.0) * 255.0).round() as u8,
            (self.a.clamp(0.0, 1.0) * 255.0).round() as u8,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_and_rgba8_roundtrip() {
        let c = Color::from_hex(0x3366FF);
        assert_eq!(c.to_rgba8(), [0x33, 0x66, 0xFF, 0xFF]);
    }

    #[test]
    fn lerp_between_finite_extremes_does_not_overflow_the_difference() {
        let max = f32::MAX;
        let start = Color::rgba(-max, max, -max, max);
        let end = Color::rgba(max, -max, max, -max);

        assert_eq!(start.lerp(end, 0.5), Color::rgba(0.0, 0.0, 0.0, 0.0));
        assert_eq!(start.lerp(end, 0.0), start);
        assert_eq!(start.lerp(end, 1.0), end);
        assert_eq!(start.lerp(end, -1.0), start);
        assert_eq!(start.lerp(end, 2.0), end);
    }
}
