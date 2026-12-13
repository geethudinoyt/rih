//! Platform-agnostic 2D scene graph, web-grade styling, custom vector paths,
//! and AI-native semantic tree for RIH backends (Desktop GPU, Mobile, Web/WASM).

pub mod path;
pub mod raster;
pub mod semantic;
pub mod style;

pub use path::{Path, PathBuilder, PathVerb};
pub use raster::{rasterize, Framebuffer, FramebufferError, Rasterizer};
pub use semantic::{SemanticAction, SemanticNode, SemanticRole, SemanticValidationError};
pub use style::{
    BackdropFilter, Border, BorderRadius, BoxShadow, Brush, GradientStop, LinearGradient,
    RadialGradient, Transform2D,
};

use std::sync::Arc;

use rih_core::{Color, Point, Rect};
use rih_text::TextLayout;

/// Shared tightly packed RGBA8 pixels for an image draw command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageRef {
    /// Image width in pixels.
    pub width: u32,
    /// Image height in pixels.
    pub height: u32,
    /// Row-major RGBA8 pixel bytes; malformed lengths are ignored by the rasterizer.
    pub rgba8: Arc<Vec<u8>>,
}

impl ImageRef {
    /// Creates a shared image from owned row-major RGBA8 pixel bytes.
    pub fn new_rgba8(width: u32, height: u32, rgba8: Vec<u8>) -> Self {
        Self {
            width,
            height,
            rgba8: Arc::new(rgba8),
        }
    }
}

/// A single 2D drawing command.
#[derive(Debug, Clone, PartialEq)]
pub enum DrawCommand {
    FillRect {
        rect: Rect,
        brush: Brush,
        radius: BorderRadius,
        border: Option<Border>,
        shadows: Vec<BoxShadow>,
        backdrop: Option<BackdropFilter>,
    },
    FillPath {
        path: Path,
        brush: Brush,
    },
    StrokePath {
        path: Path,
        color: Color,
        width: f32,
    },
    /// Draws a shared RGBA8 image into a rounded destination rectangle.
    DrawImage {
        /// Destination rectangle in logical pixels.
        rect: Rect,
        /// Rounded clipping radius applied to the image bounds.
        radius: BorderRadius,
        /// Shared source image; malformed pixel buffers are ignored.
        image: ImageRef,
    },
    DrawText {
        origin: Point,
        text: String,
        color: Color,
        font_size: f32,
    },
    /// Text plus a backend-neutral shaped layout. Software rendering uses `text` as a
    /// deterministic glyph fallback while honoring the layout's line ranges and metrics.
    DrawTextLayout {
        origin: Point,
        text: String,
        layout: TextLayout,
        color: Color,
        fallback_font_size: f32,
    },
    PushClip {
        rect: Rect,
        radius: BorderRadius,
    },
    PopClip,
    PushLayer {
        opacity: f32,
        transform: Transform2D,
    },
    PopLayer,
}

/// Ordered list of 2D draw commands emitted during a paint pass.
#[derive(Debug, Clone, Default)]
pub struct DisplayList {
    commands: Vec<DrawCommand>,
}

impl DisplayList {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, command: DrawCommand) {
        self.commands.push(command);
    }

    pub fn commands(&self) -> &[DrawCommand] {
        &self.commands
    }

    pub fn clear(&mut self) {
        self.commands.clear();
    }
}
