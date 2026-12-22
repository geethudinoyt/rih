//! Immutable RGBA8 image data shared by draw commands.
//!
//! Images own their pixels, so a [`DisplayList`](crate::DisplayList) is fully
//! self-describing: any backend can rasterize it without a separate texture upload
//! step or resource registry. Share one image across commands and frames with
//! `Arc` to avoid copying the pixel buffer.

use rih_core::Color;

/// An immutable, row-major RGBA8 image.
///
/// Construct with [`Image::from_rgba`] or [`Image::solid`]; both reject empty
/// dimensions and pixel buffers whose length does not exactly match
/// `width * height * 4`.
#[derive(Clone, PartialEq, Eq)]
pub struct Image {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl std::fmt::Debug for Image {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Image")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bytes", &self.pixels.len())
            .finish()
    }
}

impl Image {
    /// Wraps a row-major RGBA8 pixel buffer as an image.
    ///
    /// Returns `None` when a dimension is zero, the buffer length overflows
    /// `usize`, or `pixels.len() != width * height * 4`.
    pub fn from_rgba(width: u32, height: u32, pixels: Vec<u8>) -> Option<Self> {
        let expected = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        (width > 0 && height > 0 && pixels.len() == expected).then_some(Self {
            width,
            height,
            pixels,
        })
    }

    /// Creates an image filled with one color.
    ///
    /// Returns `None` when the size overflows addressable memory or allocation fails.
    pub fn solid(width: u32, height: u32, color: Color) -> Option<Self> {
        let len = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        let rgba = color.to_rgba8();
        let mut pixels = Vec::new();
        pixels.try_reserve_exact(len).ok()?;
        pixels.resize(len, 0);
        for pixel in pixels.as_chunks_mut::<4>().0 {
            *pixel = rgba;
        }
        Self::from_rgba(width, height, pixels)
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    /// The raw row-major RGBA8 bytes.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Returns the RGBA8 value at `(x, y)`, or `None` when out of range.
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let index = (y as usize * self.width as usize + x as usize) * 4;
        self.pixels
            .get(index..index + 4)
            .map(|pixel| [pixel[0], pixel[1], pixel[2], pixel[3]])
    }

    /// Bilinear sample at normalized coordinates `(u, v)` in `[0, 1]`, interpolating
    /// in premultiplied-alpha space and returning a straight-alpha color.
    pub(crate) fn sample_bilinear(&self, u: f32, v: f32) -> Color {
        let max_x = (self.width - 1) as f32;
        let max_y = (self.height - 1) as f32;
        let x = (u * self.width as f32 - 0.5).clamp(0.0, max_x);
        let y = (v * self.height as f32 - 0.5).clamp(0.0, max_y);
        let x0 = x.floor();
        let y0 = y.floor();
        let x1 = (x0 as u32 + 1).min(self.width - 1);
        let y1 = (y0 as u32 + 1).min(self.height - 1);
        let (x0, y0) = (x0 as u32, y0 as u32);
        let tx = x - x0 as f32;
        let ty = y - y0 as f32;

        let mut premultiplied = [0.0_f32; 4];
        for ((px, py), weight) in [
            ((x0, y0), (1.0 - tx) * (1.0 - ty)),
            ((x1, y0), tx * (1.0 - ty)),
            ((x0, y1), (1.0 - tx) * ty),
            ((x1, y1), tx * ty),
        ] {
            let index = (py as usize * self.width as usize + px as usize) * 4;
            let alpha = self.pixels[index + 3] as f32 / 255.0;
            premultiplied[0] += self.pixels[index] as f32 / 255.0 * alpha * weight;
            premultiplied[1] += self.pixels[index + 1] as f32 / 255.0 * alpha * weight;
            premultiplied[2] += self.pixels[index + 2] as f32 / 255.0 * alpha * weight;
            premultiplied[3] += alpha * weight;
        }

        let alpha = premultiplied[3].clamp(0.0, 1.0);
        if alpha <= f32::EPSILON {
            return Color::TRANSPARENT;
        }
        Color::rgba(
            (premultiplied[0] / alpha).clamp(0.0, 1.0),
            (premultiplied[1] / alpha).clamp(0.0, 1.0),
            (premultiplied[2] / alpha).clamp(0.0, 1.0),
            alpha,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_or_mismatched_buffers() {
        assert!(Image::from_rgba(0, 1, vec![]).is_none());
        assert!(Image::from_rgba(1, 0, vec![]).is_none());
        assert!(Image::from_rgba(1, 1, vec![0, 0, 0]).is_none());
        assert!(Image::from_rgba(1, 1, vec![0, 0, 0, 0]).is_some());
    }

    #[test]
    fn solid_fills_every_pixel_and_pixel_lookup_is_bounds_checked() {
        let image = Image::solid(2, 3, Color::from_hex(0x3366FF)).unwrap();
        assert_eq!(image.width(), 2);
        assert_eq!(image.height(), 3);
        assert_eq!(image.pixels().len(), 2 * 3 * 4);
        assert_eq!(image.pixel(1, 2), Some([0x33, 0x66, 0xFF, 0xFF]));
        assert_eq!(image.pixel(2, 0), None);
    }

    #[test]
    fn bilinear_sampling_interpolates_between_texels() {
        let image = Image::from_rgba(2, 1, vec![0, 0, 0, 255, 255, 255, 255, 255]).unwrap();
        assert_eq!(image.sample_bilinear(0.0, 0.0), Color::BLACK);
        assert_eq!(image.sample_bilinear(1.0, 0.0), Color::WHITE);
        let middle = image.sample_bilinear(0.5, 0.0);
        assert!((middle.r - 0.5).abs() < 0.01);
        assert_eq!(middle.a, 1.0);
    }

    #[test]
    fn bilinear_sampling_of_transparent_texels_stays_transparent() {
        let image = Image::from_rgba(1, 1, vec![255, 0, 0, 0]).unwrap();
        assert_eq!(image.sample_bilinear(0.5, 0.5), Color::TRANSPARENT);
    }
}
