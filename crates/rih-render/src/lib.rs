//! Platform-agnostic 2D scene graph, web-grade styling, custom vector paths,
//! and AI-native semantic tree for RIH backends (Desktop GPU, Mobile, Web/WASM).

pub mod benchmark;
pub mod image;
pub mod path;
pub mod raster;
pub mod semantic;
pub mod style;

pub use image::Image;
pub use path::{Path, PathBuilder, PathVerb};
pub use raster::{
    flattened_contours, flattened_contours_with_closure, rasterize, FlatContour, Framebuffer,
    FramebufferError, Rasterizer,
};
pub use semantic::{SemanticAction, SemanticNode, SemanticRole, SemanticValidationError};
pub use style::{
    BackdropFilter, Border, BorderRadius, BoxShadow, Brush, GradientStop, LinearGradient,
    RadialGradient, Transform2D,
};

use std::sync::Arc;

use rih_core::{Color, Point, Rect};
use rih_text::TextLayout;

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
    /// Blits an RGBA8 image into `rect`, cropping it to `radius` corners and blending at
    /// `opacity`. The image is stretched to fill the rectangle. Share the image across
    /// frames and commands with [`Arc`].
    DrawImage {
        rect: Rect,
        image: Arc<Image>,
        radius: BorderRadius,
        opacity: f32,
    },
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
