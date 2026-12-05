//! WebAssembly (WASM) target backend for RIH.
//!
//! This crate provides a software-rendered [`WebSurface`] for Canvas 2D presentation, pure browser
//! event conversion helpers, and wasm-only owned listeners/resize observers for canvas input and
//! textarea text/IME events. It includes DOM/UTF-8 selection conversion helpers. The embedding
//! application owns layout, frame scheduling, event dispatch, applying resize changes to the
//! surface and widget-to-textarea state routing; the app chooses browser default-action policy.
//! The optional wasm-only `accessibility::AccessibilityDomBridge` mirrors validated semantic
//! trees into native DOM controls; the host must route its action callbacks and style the mount,
//! and screen-reader acceptance is still required. See the repository's `docs/WEB_BACKEND.md`
//! integration guide and [`input`] for available adapters.

use std::{error::Error, fmt};

use rih_core::Color;
use rih_render::{
    DisplayList, DrawCommand, Framebuffer, FramebufferError, Rasterizer, Transform2D,
};

pub mod accessibility;
pub mod input;

/// Error while sizing a browser canvas-backed surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebSurfaceError {
    InvalidCanvasSize,
    Framebuffer(FramebufferError),
}

impl fmt::Display for WebSurfaceError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidCanvasSize => {
                formatter.write_str("canvas CSS size or device scale is invalid")
            }
            Self::Framebuffer(error) => error.fmt(formatter),
        }
    }
}

impl Error for WebSurfaceError {}

impl From<FramebufferError> for WebSurfaceError {
    fn from(error: FramebufferError) -> Self {
        Self::Framebuffer(error)
    }
}

/// A reusable software surface that can upload frames to an HTML canvas on WebAssembly.
pub struct WebSurface {
    /// Number of submitted frames. Saturates rather than wrapping.
    pub frame_count: u64,
    framebuffer: Framebuffer,
    rasterizer: Rasterizer,
    logical_size: (f64, f64),
    scale_factor: f32,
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
            logical_size: (0.0, 0.0),
            scale_factor: 1.0,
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
        self.logical_size = (f64::from(width), f64::from(height));
        self.scale_factor = 1.0;
        Ok(())
    }

    /// Resizes from logical CSS-pixel dimensions while allocating a device-pixel backing surface.
    /// Display-list coordinates stay in logical units and are scaled during rasterization.
    pub fn resize_scaled(
        &mut self,
        logical_width: f64,
        logical_height: f64,
        scale_factor: f64,
    ) -> Result<(), WebSurfaceError> {
        if !scale_factor.is_finite() || scale_factor <= 0.0 || scale_factor > f64::from(f32::MAX) {
            return Err(WebSurfaceError::InvalidCanvasSize);
        }
        let (width, height) = input::canvas_pixel_size(logical_width, logical_height, scale_factor)
            .ok_or(WebSurfaceError::InvalidCanvasSize)?;
        let framebuffer = Framebuffer::try_new(width, height)?;
        self.framebuffer = framebuffer;
        self.logical_size = (logical_width, logical_height);
        self.scale_factor = scale_factor as f32;
        Ok(())
    }

    /// Returns logical CSS-pixel dimensions used for layout and input coordinates.
    pub fn logical_size(&self) -> (f64, f64) {
        self.logical_size
    }

    /// Clears to transparent and rasterizes a complete display list into the backing surface.
    pub fn submit(&mut self, list: &DisplayList) {
        self.framebuffer.clear(Color::TRANSPARENT);
        if self.scale_factor == 1.0 {
            self.rasterizer.rasterize(list, &mut self.framebuffer);
        } else {
            let mut scaled = DisplayList::new();
            scaled.push(DrawCommand::PushLayer {
                opacity: 1.0,
                transform: Transform2D::scale(self.scale_factor, self.scale_factor),
            });
            for command in list.commands() {
                scaled.push(command.clone());
            }
            scaled.push(DrawCommand::PopLayer);
            self.rasterizer.rasterize(&scaled, &mut self.framebuffer);
        }
        self.frame_count = self.frame_count.saturating_add(1);
    }

    /// Returns the last submitted framebuffer for inspection or host upload.
    pub fn framebuffer(&self) -> &Framebuffer {
        &self.framebuffer
    }

    /// Returns the last submitted RGBA8 bytes in row-major order.
    pub fn pixels(&self) -> &[u8] {
        &self.framebuffer.pixels
    }

    /// Sizes the backing framebuffer and canvas from its CSS box and device-pixel ratio.
    ///
    /// This does not install a resize observer; call it after layout changes and when the browser's
    /// device-pixel ratio changes. Keep the canvas CSS box explicitly constrained so changing its
    /// intrinsic pixel size cannot feed back into the CSS size. A failed allocation preserves the
    /// previous surface.
    #[cfg(target_arch = "wasm32")]
    pub fn resize_for_canvas(
        &mut self,
        canvas: &web_sys::HtmlCanvasElement,
        device_pixel_ratio: f64,
    ) -> Result<(), WebSurfaceError> {
        let rect = canvas.get_bounding_client_rect();
        self.resize_scaled(rect.width(), rect.height(), device_pixel_ratio)?;
        if canvas.width() != self.framebuffer.width {
            canvas.set_width(self.framebuffer.width);
        }
        if canvas.height() != self.framebuffer.height {
            canvas.set_height(self.framebuffer.height);
        }
        Ok(())
    }

    /// Uploads the current RGBA framebuffer to an HTML canvas at its intrinsic pixel size.
    ///
    /// The canvas is resized when needed. Browser APIs may reject allocation or upload; errors are
    /// returned to the caller. This method is only available on `wasm32`.
    #[cfg(target_arch = "wasm32")]
    pub fn present(
        &self,
        context: &web_sys::CanvasRenderingContext2d,
        canvas: &web_sys::HtmlCanvasElement,
    ) -> Result<(), wasm_bindgen::JsValue> {
        use wasm_bindgen::Clamped;
        use web_sys::ImageData;

        if canvas.width() != self.framebuffer.width {
            canvas.set_width(self.framebuffer.width);
        }
        if canvas.height() != self.framebuffer.height {
            canvas.set_height(self.framebuffer.height);
        }
        // The Canvas 2D ImageData constructor rejects zero-sized images; the resized canvas is
        // already empty, so there is nothing to upload in this case.
        if self.framebuffer.width == 0 || self.framebuffer.height == 0 {
            return Ok(());
        }

        let image = ImageData::new_with_u8_clamped_array_and_sh(
            Clamped(self.framebuffer.pixels.as_slice()),
            self.framebuffer.width,
            self.framebuffer.height,
        )?;
        context.put_image_data(&image, 0.0, 0.0)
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
    fn scaled_resize_keeps_logical_input_size_and_rasterizes_at_device_density() {
        let mut surface = WebSurface::new();
        surface.resize_scaled(8.0, 6.0, 2.0).unwrap();
        assert_eq!(surface.logical_size(), (8.0, 6.0));
        assert_eq!(
            (surface.framebuffer().width, surface.framebuffer().height),
            (16, 12)
        );

        let mut list = DisplayList::new();
        list.push(DrawCommand::FillRect {
            rect: Rect::new(1.0, 1.0, 2.0, 2.0),
            brush: Brush::Solid(Color::WHITE),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        surface.submit(&list);
        assert_eq!(surface.framebuffer().pixel(3, 3), Color::WHITE.to_rgba8());
        assert_eq!(surface.framebuffer().pixel(1, 1), [0; 4]);
    }

    #[test]
    fn invalid_scaled_resize_preserves_the_previous_surface() {
        let mut surface = WebSurface::with_size(2, 2).unwrap();
        let before = surface.framebuffer().clone();
        assert_eq!(
            surface.resize_scaled(8.0, 6.0, f64::NAN),
            Err(WebSurfaceError::InvalidCanvasSize)
        );
        assert_eq!(surface.framebuffer().width, before.width);
        assert_eq!(surface.framebuffer().height, before.height);
        assert_eq!(surface.logical_size(), (2.0, 2.0));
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
