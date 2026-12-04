//! WebAssembly (WASM) target backend for RIH.
//!
//! This crate currently provides deterministic software-frame submission and pixel access. It does
//! not yet create a browser canvas, translate DOM input, or expose browser accessibility.

use std::fmt;

use rih_core::Color;
use rih_render::{DisplayList, Framebuffer, FramebufferError, Rasterizer};

/// A reusable software surface whose pixels can be uploaded to a browser canvas by a host layer.
pub struct WebSurface {
    /// Number of submitted frames. Saturates rather than wrapping.
    pub frame_count: u64,
    framebuffer: Framebuffer,
    rasterizer: Rasterizer,
}

impl fmt::Debug for WebSurface {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WebSurface")
            .field("frame_count", &self.frame_count)
            .field("framebuffer", &self.framebuffer)
            .finish_non_exhaustive()
    }
}

impl Default for WebSurface {
    fn default() -> Self {
        Self {
            frame_count: 0,
            framebuffer: Framebuffer::new(0, 0),
            rasterizer: Rasterizer::new(),
        }
    }
}

impl WebSurface {
    /// Creates an empty surface; call [`Self::resize`] before submitting visible frames.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a surface with an initial pixel size.
    pub fn with_size(width: u32, height: u32) -> Result<Self, FramebufferError> {
        let mut surface = Self::new();
        surface.resize(width, height)?;
        Ok(surface)
    }

    /// Resizes the backing surface, preserving the old frame if allocation fails.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), FramebufferError> {
        let framebuffer = Framebuffer::try_new(width, height)?;
        self.framebuffer = framebuffer;
        Ok(())
    }

    /// Clears to transparent and rasterizes a complete display list into the backing surface.
    pub fn submit(&mut self, list: &DisplayList) {
        self.framebuffer.clear(Color::TRANSPARENT);
        self.rasterizer.rasterize(list, &mut self.framebuffer);
        self.frame_count = self.frame_count.saturating_add(1);
    }

    /// Returns the last submitted framebuffer for a host to upload or inspect.
    pub fn framebuffer(&self) -> &Framebuffer {
        &self.framebuffer
    }

    /// Returns the last submitted RGBA8 bytes in row-major order.
    pub fn pixels(&self) -> &[u8] {
        &self.framebuffer.pixels
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rih_core::Rect;
    use rih_render::{BorderRadius, Brush, DrawCommand};

    #[test]
    fn submit_rasterizes_complete_frames_and_resize_resets_pixels() {
        let mut surface = WebSurface::with_size(8, 6).unwrap();
        let mut list = DisplayList::new();
        list.push(DrawCommand::FillRect {
            rect: Rect::new(1.0, 1.0, 4.0, 3.0),
            brush: Brush::Solid(Color::from_hex(0x12_34_56)),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });

        surface.submit(&list);
        assert_eq!(surface.frame_count, 1);
        assert_eq!(
            surface.framebuffer().pixel(2, 2),
            Color::from_hex(0x12_34_56).to_rgba8()
        );
        assert_eq!(surface.pixels().len(), 8 * 6 * 4);

        surface.resize(4, 2).unwrap();
        assert_eq!(
            (surface.framebuffer().width, surface.framebuffer().height),
            (4, 2)
        );
        assert_eq!(surface.framebuffer().pixel(2, 1), [0; 4]);
        surface.submit(&DisplayList::new());
        assert_eq!(surface.frame_count, 2);
        assert_eq!(
            surface.framebuffer().pixel(2, 1),
            Color::TRANSPARENT.to_rgba8()
        );
    }

    #[test]
    fn failed_resize_keeps_the_previous_surface_intact() {
        let mut surface = WebSurface::with_size(2, 2).unwrap();
        let mut list = DisplayList::new();
        list.push(DrawCommand::FillRect {
            rect: Rect::new(0.0, 0.0, 2.0, 2.0),
            brush: Brush::Solid(Color::WHITE),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        surface.submit(&list);
        let before = surface.framebuffer().clone();

        assert_eq!(
            surface.resize(u32::MAX, u32::MAX),
            Err(FramebufferError::SizeOverflow)
        );
        assert_eq!(surface.framebuffer().width, before.width);
        assert_eq!(surface.framebuffer().height, before.height);
        assert_eq!(surface.pixels(), before.pixels);
    }

    #[test]
    fn frame_count_saturates_instead_of_wrapping() {
        let mut surface = WebSurface::with_size(0, 0).unwrap();
        surface.frame_count = u64::MAX;
        surface.submit(&DisplayList::new());
        assert_eq!(surface.frame_count, u64::MAX);
    }
}
