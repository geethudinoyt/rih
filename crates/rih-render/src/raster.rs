//! Zero-dependency pure-Rust 2D software rasterizer for RIH.
//!
//! Renders a [`DisplayList`] directly into an RGBA8 [`Framebuffer`], enabling
//! deterministic rendering and headless visual tests. Text uses a compact built-in
//! bitmap fallback; platform backends can provide shaped text using native facilities.

use rih_core::{Color, Point, Rect};
use rih_text::{PositionedGlyph, TextLayout};

use crate::{
    BackdropFilter, BorderRadius, BoxShadow, Brush, DisplayList, DrawCommand, Image,
    LinearGradient, Path, PathVerb, Transform2D,
};

const CURVE_FLATNESS: f32 = 0.25;
const MAX_CURVE_DEPTH: u8 = 10;
const MAX_BACKDROP_BLUR_RADIUS_PIXELS: usize = 128;
const MAX_RETAINED_LAYER_BUFFERS: usize = 16;
const MAX_RETAINED_LAYER_BYTES: usize = 32 * 1024 * 1024;
const PATH_AA_SAMPLES: [f32; 4] = [0.125, 0.375, 0.625, 0.875];

/// Framebuffer construction errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FramebufferError {
    SizeOverflow,
    AllocationFailed,
}

impl std::fmt::Display for FramebufferError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SizeOverflow => {
                formatter.write_str("framebuffer dimensions exceed addressable memory")
            }
            Self::AllocationFailed => formatter.write_str("framebuffer memory allocation failed"),
        }
    }
}

impl std::error::Error for FramebufferError {}

/// An RGBA8 pixel buffer (`width * height * 4` bytes).
#[derive(Debug, Clone)]
pub struct Framebuffer {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Framebuffer {
    /// Creates a framebuffer, panicking if dimensions overflow or allocation fails.
    /// Use [`Self::try_new`] when dimensions may be untrusted or allocation failure is recoverable.
    pub fn new(width: u32, height: u32) -> Self {
        Self::try_new(width, height).expect("framebuffer dimensions or allocation are invalid")
    }

    /// Fallible framebuffer allocation with checked pixel-buffer sizing.
    ///
    /// ```
    /// use rih_render::Framebuffer;
    ///
    /// let framebuffer = Framebuffer::try_new(4, 3).unwrap();
    /// assert_eq!(framebuffer.width, 4);
    /// assert_eq!(framebuffer.height, 3);
    /// assert_eq!(framebuffer.pixels.len(), 4 * 3 * 4);
    /// assert!(Framebuffer::try_new(u32::MAX, u32::MAX).is_err());
    /// ```
    pub fn try_new(width: u32, height: u32) -> Result<Self, FramebufferError> {
        let len = usize::try_from(width)
            .ok()
            .and_then(|width| {
                usize::try_from(height)
                    .ok()
                    .and_then(|height| width.checked_mul(height))
            })
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or(FramebufferError::SizeOverflow)?;
        let mut pixels = Vec::new();
        pixels
            .try_reserve_exact(len)
            .map_err(|_| FramebufferError::AllocationFailed)?;
        pixels.resize(len, 0);
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    pub fn clear(&mut self, color: Color) {
        let rgba = color.to_rgba8();
        let (pixels, remainder) = self.pixels.as_chunks_mut::<4>();
        for pixel in pixels {
            *pixel = rgba;
        }
        for (index, byte) in remainder.iter_mut().enumerate() {
            *byte = rgba[index];
        }
    }

    /// Returns the RGBA8 value at `(x, y)`, or `None` for out-of-range/malformed storage.
    pub fn try_pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        let index = self.pixel_index(x, y)?;
        let pixel = self.pixels.get(index..index.checked_add(4)?)?;
        Some([pixel[0], pixel[1], pixel[2], pixel[3]])
    }

    /// Returns the RGBA8 value at `(x, y)`. Panics if the coordinate is invalid.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        self.try_pixel(x, y)
            .expect("framebuffer pixel coordinate is invalid")
    }

    /// Alpha-blends `src` over the existing pixel at `(x, y)`. Invalid coordinates are ignored.
    pub fn blend_pixel(&mut self, x: u32, y: u32, src: Color) {
        if !src.a.is_finite() || src.a <= 0.0 {
            return;
        }
        let Some(index) = self.pixel_index(x, y) else {
            return;
        };
        blend_pixel_at(&mut self.pixels, index, src);
    }

    fn pixel_index(&self, x: u32, y: u32) -> Option<usize> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let width = usize::try_from(self.width).ok()?;
        let row = usize::try_from(y).ok()?.checked_mul(width)?;
        let index = row.checked_add(usize::try_from(x).ok()?)?.checked_mul(4)?;
        index
            .checked_add(4)
            .filter(|end| *end <= self.pixels.len())
            .map(|_| index)
    }
}

#[inline]
fn blend_pixel_at(pixels: &mut [u8], idx: usize, src: Color) {
    if !src.a.is_finite() || src.a <= 0.0 {
        return;
    }
    let sa = src.a.clamp(0.0, 1.0);
    let inv_sa = 1.0 - sa;

    let dr = pixels[idx] as f32 / 255.0;
    let dg = pixels[idx + 1] as f32 / 255.0;
    let db = pixels[idx + 2] as f32 / 255.0;
    if pixels[idx + 3] == u8::MAX {
        pixels[idx] = finite_channel(src.r * sa + dr * inv_sa);
        pixels[idx + 1] = finite_channel(src.g * sa + dg * inv_sa);
        pixels[idx + 2] = finite_channel(src.b * sa + db * inv_sa);
        return;
    }
    let da = pixels[idx + 3] as f32 / 255.0;

    let out_a = sa + da * inv_sa;
    if out_a <= 0.0 {
        return;
    }

    let out_r = (src.r * sa + dr * da * inv_sa) / out_a;
    let out_g = (src.g * sa + dg * da * inv_sa) / out_a;
    let out_b = (src.b * sa + db * da * inv_sa) / out_a;

    pixels[idx] = finite_channel(out_r);
    pixels[idx + 1] = finite_channel(out_g);
    pixels[idx + 2] = finite_channel(out_b);
    pixels[idx + 3] = (out_a.clamp(0.0, 1.0) * 255.0).round() as u8;
}

struct RasterTarget<'a> {
    framebuffer: &'a mut Framebuffer,
    origin_x: u32,
    origin_y: u32,
    width: u32,
    height: u32,
}

impl<'a> RasterTarget<'a> {
    fn full(framebuffer: &'a mut Framebuffer) -> Self {
        Self {
            width: framebuffer.width,
            height: framebuffer.height,
            framebuffer,
            origin_x: 0,
            origin_y: 0,
        }
    }

    fn cropped(
        framebuffer: &'a mut Framebuffer,
        region: PixelBounds,
        viewport_width: u32,
        viewport_height: u32,
    ) -> Self {
        Self {
            framebuffer,
            origin_x: region.x0,
            origin_y: region.y0,
            width: viewport_width,
            height: viewport_height,
        }
    }

    fn storage_bounds(&self) -> Rect {
        Rect::new(
            self.origin_x as f32,
            self.origin_y as f32,
            self.framebuffer.width as f32,
            self.framebuffer.height as f32,
        )
    }

    fn contains(&self, x: u32, y: u32) -> bool {
        x >= self.origin_x
            && y >= self.origin_y
            && x < self.origin_x.saturating_add(self.framebuffer.width)
            && y < self.origin_y.saturating_add(self.framebuffer.height)
            && x < self.width
            && y < self.height
    }

    fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        if self.contains(x, y) {
            self.framebuffer.pixel(x - self.origin_x, y - self.origin_y)
        } else {
            [0; 4]
        }
    }

    fn blend_pixel(&mut self, x: u32, y: u32, color: Color) {
        if self.contains(x, y) {
            self.framebuffer
                .blend_pixel(x - self.origin_x, y - self.origin_y, color);
        }
    }

    fn set_pixel(&mut self, x: u32, y: u32, pixel: [u8; 4]) {
        if !self.contains(x, y) {
            return;
        }
        let local_x = (x - self.origin_x) as usize;
        let local_y = (y - self.origin_y) as usize;
        let index = (local_y * self.framebuffer.width as usize + local_x) * 4;
        self.framebuffer.pixels[index..index + 4].copy_from_slice(&pixel);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct PixelBounds {
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
}

impl PixelBounds {
    fn full(width: u32, height: u32) -> Self {
        Self {
            x0: 0,
            y0: 0,
            x1: width,
            y1: height,
        }
    }

    fn width(self) -> u32 {
        self.x1 - self.x0
    }

    fn height(self) -> u32 {
        self.y1 - self.y0
    }

    fn union(self, other: Self) -> Self {
        Self {
            x0: self.x0.min(other.x0),
            y0: self.y0.min(other.y0),
            x1: self.x1.max(other.x1),
            y1: self.y1.max(other.y1),
        }
    }
}

fn finite_channel(value: f32) -> u8 {
    if value.is_finite() {
        (value.clamp(0.0, 1.0) * 255.0).round() as u8
    } else {
        0
    }
}

/// Flattens a path into polylines in logical units (one `Vec<Point>` per contour).
///
/// Open contours are implicitly closed when filling, so callers that only fill
/// can treat every returned contour as closed.
pub fn flattened_contours(path: &Path) -> Vec<Vec<Point>> {
    flatten_path(path)
        .into_iter()
        .map(|contour| contour.points)
        .collect()
}

/// A flattened path contour in logical units.
#[derive(Debug, Clone, PartialEq)]
pub struct FlatContour {
    pub points: Vec<Point>,
    /// Whether the source path explicitly closed this contour.
    pub closed: bool,
}

/// Flattens a path into contours that remember whether they were closed, which
/// stroking needs (a closed contour strokes its closing segment; an open one does not).
pub fn flattened_contours_with_closure(path: &Path) -> Vec<FlatContour> {
    flatten_path(path)
        .into_iter()
        .map(|contour| FlatContour {
            points: contour.points,
            closed: contour.closed,
        })
        .collect()
}

/// Rasterizes all currently supported commands in `list` into `fb` using one-shot scratch.
///
/// Use [`Rasterizer`] when repeatedly rendering frames so layer and filter scratch can be reused.
/// Fills, vector paths, strokes, the built-in text fallback, shadows, backdrop filters, and layers
/// (group opacity and affine transforms) are rendered.
/// Backdrop blur uses a separable box-kernel approximation capped at 128 pixels.
/// Opacity layers lazily use cropped surfaces sized from conservative device-space bounds.
pub fn rasterize(list: &DisplayList, fb: &mut Framebuffer) {
    let mut scratch = RasterScratch::default();
    rasterize_with_scratch(list, fb, &mut scratch);
}

fn rasterize_with_scratch(list: &DisplayList, fb: &mut Framebuffer, scratch: &mut RasterScratch) {
    let Some(expected_len) = usize::try_from(fb.width)
        .ok()
        .and_then(|width| {
            usize::try_from(fb.height)
                .ok()
                .and_then(|height| width.checked_mul(height))
        })
        .and_then(|pixels| pixels.checked_mul(4))
    else {
        return;
    };
    if fb.pixels.len() != expected_len || fb.width == 0 || fb.height == 0 {
        return;
    }
    let layer_regions = analyze_layer_regions(list, fb.width, fb.height);
    rasterize_with_regions(list, fb, scratch, &layer_regions);
}

fn rasterize_with_regions(
    list: &DisplayList,
    fb: &mut Framebuffer,
    scratch: &mut RasterScratch,
    layer_regions: &[Option<PixelBounds>],
) {
    let full_clip = Rect::new(0.0, 0.0, fb.width as f32, fb.height as f32);
    let mut clip_stack = vec![ClipState::new(full_clip)];
    let mut transform_stack = vec![Transform2D::IDENTITY];
    let mut layers = Vec::<LayerBuffer>::new();
    let mut next_layer_region = 0;

    for cmd in list.commands() {
        let active_clip = clip_stack.last().expect("root clip is always present");
        let transform = *transform_stack.last().unwrap_or(&Transform2D::IDENTITY);
        match cmd {
            DrawCommand::FillRect {
                rect,
                brush,
                radius,
                border,
                shadows,
                backdrop,
            } => {
                if should_skip_layer_paint(&layers) {
                    continue;
                }
                let mut target = active_target(&mut layers, fb, scratch);
                for shadow in shadows {
                    draw_box_shadow(&mut target, *rect, *radius, *shadow, transform, active_clip);
                }
                if let Some(filter) = backdrop {
                    apply_backdrop_blur(
                        &mut target,
                        *rect,
                        *radius,
                        *filter,
                        transform,
                        active_clip,
                        scratch,
                    );
                }
                fill_rounded_rect_transformed(
                    &mut target,
                    *rect,
                    brush,
                    *radius,
                    transform,
                    active_clip,
                );
                if let Some(border) = border {
                    stroke_rounded_rect_border_transformed(
                        &mut target,
                        *rect,
                        *radius,
                        border.width,
                        border.color,
                        transform,
                        active_clip,
                    );
                }
            }
            DrawCommand::FillPath { path, brush } => {
                if should_skip_layer_paint(&layers) {
                    continue;
                }
                let mut target = active_target(&mut layers, fb, scratch);
                fill_path(&mut target, path, brush, transform, active_clip);
            }
            DrawCommand::StrokePath { path, color, width } => {
                if should_skip_layer_paint(&layers) {
                    continue;
                }
                let mut target = active_target(&mut layers, fb, scratch);
                stroke_path(&mut target, path, *color, *width, transform, active_clip);
            }
            DrawCommand::DrawText {
                origin,
                text,
                color,
                font_size,
            } => {
                if should_skip_layer_paint(&layers) {
                    continue;
                }
                let mut target = active_target(&mut layers, fb, scratch);
                draw_text(
                    &mut target,
                    *origin,
                    text,
                    *color,
                    *font_size,
                    transform,
                    active_clip,
                );
            }
            DrawCommand::DrawTextLayout {
                origin,
                text,
                layout,
                color,
                fallback_font_size,
            } => {
                if should_skip_layer_paint(&layers) {
                    continue;
                }
                let mut target = active_target(&mut layers, fb, scratch);
                draw_text_layout(
                    &mut target,
                    ShapedTextPaint {
                        origin: *origin,
                        source: text,
                        layout,
                        color: *color,
                        fallback_font_size: *fallback_font_size,
                    },
                    transform,
                    active_clip,
                );
            }
            DrawCommand::PushClip { rect, radius } => {
                let next = active_clip.push(*rect, *radius, transform);
                clip_stack.push(next);
            }
            DrawCommand::PopClip => {
                if clip_stack.len() > 1 {
                    clip_stack.pop();
                }
            }
            DrawCommand::DrawImage {
                rect,
                image,
                radius,
                opacity,
            } => {
                if should_skip_layer_paint(&layers) {
                    continue;
                }
                let mut target = active_target(&mut layers, fb, scratch);
                draw_image(
                    &mut target,
                    *rect,
                    image,
                    *radius,
                    *opacity,
                    transform,
                    active_clip,
                );
            }
            DrawCommand::PushLayer { opacity, transform } => {
                let parent = *transform_stack.last().unwrap_or(&Transform2D::IDENTITY);
                transform_stack.push(compose_transform(parent, *transform));
                let opacity = if opacity.is_finite() {
                    opacity.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let region = layer_regions.get(next_layer_region).copied().flatten();
                next_layer_region += 1;
                layers.push(LayerBuffer {
                    framebuffer: None,
                    region,
                    opacity,
                });
            }
            DrawCommand::PopLayer => {
                if let Some(layer) = layers.pop() {
                    if transform_stack.len() > 1 {
                        transform_stack.pop();
                    }
                    if let Some(source) = layer.framebuffer {
                        let region = layer
                            .region
                            .unwrap_or_else(|| PixelBounds::full(fb.width, fb.height));
                        let mut target = active_target(&mut layers, fb, scratch);
                        composite_layer(&source, region, &mut target, layer.opacity);
                        scratch.recycle_layer_buffer(source);
                    }
                }
            }
        }
    }

    while let Some(layer) = layers.pop() {
        if transform_stack.len() > 1 {
            transform_stack.pop();
        }
        if let Some(source) = layer.framebuffer {
            let region = layer
                .region
                .unwrap_or_else(|| PixelBounds::full(fb.width, fb.height));
            let mut target = active_target(&mut layers, fb, scratch);
            composite_layer(&source, region, &mut target, layer.opacity);
            scratch.recycle_layer_buffer(source);
        }
    }
}

struct LayerBuffer {
    framebuffer: Option<Framebuffer>,
    region: Option<PixelBounds>,
    opacity: f32,
}

#[derive(Default)]
struct RasterScratch {
    horizontal_blur: Vec<[u8; 4]>,
    blurred: Vec<[u8; 4]>,
    recycled_layers: Vec<Framebuffer>,
}

impl RasterScratch {
    fn acquire_layer_buffer(&mut self, width: u32, height: u32) -> Framebuffer {
        if let Some(index) = self
            .recycled_layers
            .iter()
            .rposition(|buffer| buffer.width == width && buffer.height == height)
        {
            let mut buffer = self.recycled_layers.swap_remove(index);
            buffer.pixels.fill(0);
            buffer
        } else {
            Framebuffer::new(width, height)
        }
    }

    fn recycle_layer_buffer(&mut self, buffer: Framebuffer) {
        let buffer_bytes = buffer.pixels.len();
        if buffer_bytes > MAX_RETAINED_LAYER_BYTES {
            return;
        }

        let mut retained_bytes = self
            .recycled_layers
            .iter()
            .map(|cached| cached.pixels.len())
            .sum::<usize>();
        while !self.recycled_layers.is_empty()
            && (self.recycled_layers.len() >= MAX_RETAINED_LAYER_BUFFERS
                || retained_bytes.saturating_add(buffer_bytes) > MAX_RETAINED_LAYER_BYTES)
        {
            retained_bytes -= self.recycled_layers.swap_remove(0).pixels.len();
        }
        self.recycled_layers.push(buffer);
    }
}

/// A reusable software rasterizer that retains layer and filter scratch between renders.
///
/// At most 16 opacity-layer surfaces and 32 MiB of layer-buffer data are retained.
/// Call [`clear_cache`](Self::clear_cache) to release cached buffers, or drop the rasterizer.
#[derive(Default)]
pub struct Rasterizer {
    scratch: RasterScratch,
}

impl Rasterizer {
    /// Creates a rasterizer with an empty scratch-buffer cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// Rasterizes into `fb` without clearing it, reusing compatible scratch from earlier calls.
    pub fn rasterize(&mut self, list: &DisplayList, fb: &mut Framebuffer) {
        rasterize_with_scratch(list, fb, &mut self.scratch);
    }

    /// Drops cached layer surfaces and filter buffers to release retained capacity.
    pub fn clear_cache(&mut self) {
        self.scratch = RasterScratch::default();
    }
}

fn prepare_blur_buffer(buffer: &mut Vec<[u8; 4]>, length: usize) -> bool {
    if length > buffer.len() && buffer.try_reserve_exact(length - buffer.len()).is_err() {
        return false;
    }
    buffer.resize(length, [0; 4]);
    true
}

#[derive(Clone, Copy)]
struct ClipRegion {
    rect: Rect,
    radius: BorderRadius,
    inverse: Transform2D,
    scale: f32,
}

#[derive(Clone)]
struct ClipState {
    bounds: Rect,
    regions: Vec<ClipRegion>,
}

impl ClipState {
    fn new(bounds: Rect) -> Self {
        Self {
            bounds,
            regions: Vec::new(),
        }
    }

    fn push(&self, rect: Rect, radius: BorderRadius, transform: Transform2D) -> Self {
        let (Some(inverse), Some(scale), Some(device_bounds)) = (
            inverse_transform(transform),
            transform_scale(transform),
            transform_rect_bounds(rect, transform),
        ) else {
            return Self {
                bounds: Rect::ZERO,
                regions: self.regions.clone(),
            };
        };
        let bounds = self.bounds.intersect(&device_bounds).unwrap_or(Rect::ZERO);
        let mut regions = self.regions.clone();
        regions.push(ClipRegion {
            rect,
            radius,
            inverse,
            scale,
        });
        Self { bounds, regions }
    }

    fn coverage(&self, point: Point) -> f32 {
        let mut coverage = 1.0;
        for region in &self.regions {
            let local = transform_point(region.inverse, point);
            let half_w = region.rect.size.width * 0.5;
            let half_h = region.rect.size.height * 0.5;
            let center_x = region.rect.origin.x + half_w;
            let center_y = region.rect.origin.y + half_h;
            let distance = rounded_rect_sdf(
                local.x - center_x,
                local.y - center_y,
                half_w,
                half_h,
                region.radius,
            ) * region.scale;
            coverage *= (0.5 - distance).clamp(0.0, 1.0);
            if coverage <= 0.0 {
                return 0.0;
            }
        }
        coverage
    }

    fn contains(&self, point: Point) -> bool {
        self.regions.iter().all(|region| {
            let local = transform_point(region.inverse, point);
            let half_w = region.rect.size.width * 0.5;
            let half_h = region.rect.size.height * 0.5;
            let center_x = region.rect.origin.x + half_w;
            let center_y = region.rect.origin.y + half_h;
            rounded_rect_sdf(
                local.x - center_x,
                local.y - center_y,
                half_w,
                half_h,
                region.radius,
            ) <= 0.0
        })
    }
}

fn analyze_layer_regions(
    list: &DisplayList,
    viewport_width: u32,
    viewport_height: u32,
) -> Vec<Option<PixelBounds>> {
    let mut layer_count = 0;
    let mut needs_cropped_surfaces = false;
    for command in list.commands() {
        if let DrawCommand::PushLayer { opacity, .. } = command {
            layer_count += 1;
            let opacity = if opacity.is_finite() {
                opacity.clamp(0.0, 1.0)
            } else {
                0.0
            };
            needs_cropped_surfaces |= (0.0..1.0).contains(&opacity);
        }
    }
    if layer_count == 0 {
        return Vec::new();
    }
    if !needs_cropped_surfaces {
        return vec![None; layer_count];
    }

    let viewport = Rect::new(0.0, 0.0, viewport_width as f32, viewport_height as f32);
    let mut clip_stack = vec![ClipState::new(viewport)];
    let mut transform_stack = vec![Transform2D::IDENTITY];
    let mut layer_stack = Vec::<(usize, f32)>::new();
    let mut regions = Vec::<Option<PixelBounds>>::new();

    for command in list.commands() {
        let active_clip = clip_stack.last().expect("root clip is always present");
        let transform = *transform_stack.last().unwrap_or(&Transform2D::IDENTITY);
        match command {
            DrawCommand::FillRect { .. }
            | DrawCommand::FillPath { .. }
            | DrawCommand::StrokePath { .. }
            | DrawCommand::DrawText { .. }
            | DrawCommand::DrawTextLayout { .. }
            | DrawCommand::DrawImage { .. } => {
                if layer_stack.is_empty() || layer_stack.iter().any(|(_, opacity)| *opacity <= 0.0)
                {
                    continue;
                }
                if let Some(bounds) =
                    command_layer_bounds(command, transform, active_clip, viewport)
                {
                    for (index, _) in &layer_stack {
                        regions[*index] =
                            Some(regions[*index].map_or(bounds, |current| current.union(bounds)));
                    }
                }
            }
            DrawCommand::PushClip { rect, radius } => {
                clip_stack.push(active_clip.push(*rect, *radius, transform));
            }
            DrawCommand::PopClip => {
                if clip_stack.len() > 1 {
                    clip_stack.pop();
                }
            }
            DrawCommand::PushLayer { opacity, transform } => {
                let parent = *transform_stack.last().unwrap_or(&Transform2D::IDENTITY);
                transform_stack.push(compose_transform(parent, *transform));
                let opacity = if opacity.is_finite() {
                    opacity.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let index = regions.len();
                regions.push(None);
                layer_stack.push((index, opacity));
            }
            DrawCommand::PopLayer => {
                if layer_stack.pop().is_some() && transform_stack.len() > 1 {
                    transform_stack.pop();
                }
            }
        }
    }

    regions
}

fn command_layer_bounds(
    command: &DrawCommand,
    transform: Transform2D,
    clip: &ClipState,
    viewport: Rect,
) -> Option<PixelBounds> {
    let mut result = None;
    let mut include = |bounds: Option<PixelBounds>| {
        if let Some(bounds) = bounds {
            result = Some(result.map_or(bounds, |current: PixelBounds| current.union(bounds)));
        }
    };

    match command {
        DrawCommand::FillRect {
            rect,
            shadows,
            backdrop,
            ..
        } => {
            include(
                transform_rect_bounds(*rect, transform)
                    .and_then(|bounds| pixel_bounds_for_rect(bounds, clip.bounds, viewport)),
            );
            for shadow in shadows {
                include(
                    box_shadow_geometry(*rect, *shadow, transform).and_then(|geometry| {
                        pixel_bounds_for_rect(geometry.bounds, clip.bounds, viewport)
                    }),
                );
            }
            if let Some(filter) = backdrop {
                include(backdrop_source_pixel_bounds(
                    *rect, *filter, transform, clip, viewport,
                ));
            }
        }
        DrawCommand::FillPath { path, .. } => {
            include(
                transformed_path_bounds(path, transform)
                    .and_then(|bounds| pixel_bounds_for_rect(bounds, clip.bounds, viewport)),
            );
        }
        DrawCommand::StrokePath { path, width, .. } => {
            if width.is_finite() && *width > 0.0 {
                if let (Some(scale), Some(bounds)) = (
                    transform_scale(transform),
                    transformed_path_bounds(path, transform),
                ) {
                    let screen_width = *width * scale;
                    let outset = screen_width * 0.5 + 0.5;
                    if screen_width.is_finite() && screen_width > 0.0 && outset.is_finite() {
                        include(expand_rect(bounds, outset).and_then(|bounds| {
                            pixel_bounds_for_rect(bounds, clip.bounds, viewport)
                        }));
                    }
                }
            }
        }
        DrawCommand::DrawText {
            origin,
            text,
            font_size,
            ..
        } => {
            include(
                text_local_bounds(*origin, text, *font_size, clip.bounds)
                    .and_then(|bounds| transform_rect_bounds(bounds, transform))
                    .and_then(|bounds| pixel_bounds_for_rect(bounds, clip.bounds, viewport)),
            );
        }
        DrawCommand::DrawTextLayout {
            origin,
            text,
            layout,
            fallback_font_size,
            ..
        } => {
            let layout_bounds = if layout.validate_for(text).is_ok()
                && (!layout.lines.is_empty() || text.is_empty())
            {
                Some(Rect::new(
                    origin.x,
                    origin.y,
                    layout.size.width,
                    layout.size.height,
                ))
            } else {
                None
            };
            let fallback_bounds =
                text_local_bounds(*origin, text, *fallback_font_size, clip.bounds);
            let bounds = match (layout_bounds, fallback_bounds) {
                (Some(layout), Some(fallback)) => Some(union_rect(layout, fallback)),
                (Some(layout), None) => Some(layout),
                (None, fallback) => fallback,
            };
            include(
                bounds
                    .and_then(|bounds| transform_rect_bounds(bounds, transform))
                    .and_then(|bounds| pixel_bounds_for_rect(bounds, clip.bounds, viewport)),
            );
        }
        DrawCommand::DrawImage { rect, .. } => {
            include(
                transform_rect_bounds(*rect, transform)
                    .and_then(|bounds| pixel_bounds_for_rect(bounds, clip.bounds, viewport)),
            );
        }
        DrawCommand::PushClip { .. }
        | DrawCommand::PopClip
        | DrawCommand::PushLayer { .. }
        | DrawCommand::PopLayer => {}
    }

    result
}

fn pixel_bounds_for_rect(bounds: Rect, clip: Rect, viewport: Rect) -> Option<PixelBounds> {
    if !rect_is_finite(bounds) || !rect_is_finite(clip) || !rect_is_finite(viewport) {
        return None;
    }
    let visible = bounds.intersect(&clip)?.intersect(&viewport)?;
    let x0 = visible.min_x().floor().max(viewport.min_x()).max(0.0) as u32;
    let y0 = visible.min_y().floor().max(viewport.min_y()).max(0.0) as u32;
    let x1 = visible.max_x().ceil().min(viewport.max_x()) as u32;
    let y1 = visible.max_y().ceil().min(viewport.max_y()) as u32;
    (x0 < x1 && y0 < y1).then_some(PixelBounds { x0, y0, x1, y1 })
}

fn expand_rect(bounds: Rect, outset: f32) -> Option<Rect> {
    if !rect_is_finite(bounds) || !outset.is_finite() || outset < 0.0 {
        return None;
    }
    let expanded = Rect::new(
        bounds.origin.x - outset,
        bounds.origin.y - outset,
        bounds.size.width + outset * 2.0,
        bounds.size.height + outset * 2.0,
    );
    rect_is_finite(expanded).then_some(expanded)
}

fn text_local_bounds(origin: Point, text: &str, font_size: f32, clip_bounds: Rect) -> Option<Rect> {
    if !point_is_finite(origin) || !font_size.is_finite() || font_size <= 0.0 {
        return None;
    }
    let scale = font_size / 7.0;
    let advance = 6.0 * scale;
    let line_height = 9.0 * scale;
    let mut pen_x = origin.x;
    let mut pen_y = origin.y;
    let mut bounds = None;

    for character in text.chars() {
        match character {
            '\n' => {
                pen_x = origin.x;
                pen_y += line_height;
                if pen_y >= clip_bounds.max_y() + font_size {
                    break;
                }
                continue;
            }
            '\r' => continue,
            '\t' => {
                pen_x += advance * 4.0;
                continue;
            }
            _ => {}
        }
        if !pen_x.is_finite() || !pen_y.is_finite() {
            break;
        }
        let glyph_bounds = Rect::new(pen_x, pen_y, 5.0 * scale, 7.0 * scale);
        if !rect_is_finite(glyph_bounds) {
            break;
        }
        if glyph_bounds.size.width > 0.0 && glyph_bounds.size.height > 0.0 {
            bounds = Some(bounds.map_or(glyph_bounds, |current: Rect| {
                union_rect(current, glyph_bounds)
            }));
        }
        pen_x += advance;
    }
    bounds
}

fn union_rect(first: Rect, second: Rect) -> Rect {
    let min_x = first.min_x().min(second.min_x());
    let min_y = first.min_y().min(second.min_y());
    let max_x = first.max_x().max(second.max_x());
    let max_y = first.max_y().max(second.max_y());
    Rect::new(min_x, min_y, max_x - min_x, max_y - min_y)
}

fn transformed_path_bounds(path: &Path, transform: Transform2D) -> Option<Rect> {
    let local_contours = flatten_path(path);
    let transformed = transform_contours(&local_contours, transform)?;
    contours_bounds(&transformed)
}

struct BoxShadowGeometry {
    rect: Rect,
    scale: f32,
    sigma: f32,
    bounds: Rect,
}

fn box_shadow_geometry(
    rect: Rect,
    shadow: BoxShadow,
    transform: Transform2D,
) -> Option<BoxShadowGeometry> {
    if !shadow.offset_x.is_finite()
        || !shadow.offset_y.is_finite()
        || !shadow.blur_radius.is_finite()
        || !shadow.spread.is_finite()
        || shadow.blur_radius < 0.0
    {
        return None;
    }
    let scale = transform_scale(transform)?;
    let shadow_rect = Rect::new(
        rect.origin.x + shadow.offset_x - shadow.spread,
        rect.origin.y + shadow.offset_y - shadow.spread,
        rect.size.width + shadow.spread * 2.0,
        rect.size.height + shadow.spread * 2.0,
    );
    let sigma = shadow.blur_radius * 0.5 * scale;
    let outset = sigma * 3.0 + 0.5;
    let device_bounds = transform_rect_bounds(shadow_rect, transform)?;
    let bounds = expand_rect(device_bounds, outset)?;
    (sigma.is_finite() && outset.is_finite()).then_some(BoxShadowGeometry {
        rect: shadow_rect,
        scale,
        sigma,
        bounds,
    })
}

fn backdrop_source_pixel_bounds(
    rect: Rect,
    filter: BackdropFilter,
    transform: Transform2D,
    clip: &ClipState,
    viewport: Rect,
) -> Option<PixelBounds> {
    if !filter.blur_radius.is_finite() || filter.blur_radius <= 0.0 {
        return None;
    }
    let scale = transform_scale(transform)?;
    let device_bounds = transform_rect_bounds(rect, transform)?;
    let visible_bounds = device_bounds
        .intersect(&clip.bounds)?
        .intersect(&viewport)?;
    let sigma = filter.blur_radius * 0.5 * scale;
    if !sigma.is_finite() || sigma <= 0.0 {
        return None;
    }
    let max_radius = (viewport.size.width as u32)
        .max(viewport.size.height as u32)
        .min(MAX_BACKDROP_BLUR_RADIUS_PIXELS as u32) as f32;
    let blur_radius = (sigma * 1.732_050_8).ceil().min(max_radius) as u32;
    if blur_radius == 0 {
        return None;
    }
    let source_bounds = expand_rect(visible_bounds, blur_radius as f32)?;
    pixel_bounds_for_rect(source_bounds, viewport, viewport)
}

fn should_skip_layer_paint(layers: &[LayerBuffer]) -> bool {
    layers
        .iter()
        .any(|layer| layer.opacity <= 0.0 || (layer.opacity < 1.0 && layer.region.is_none()))
}

fn active_target<'a>(
    layers: &'a mut [LayerBuffer],
    root: &'a mut Framebuffer,
    scratch: &mut RasterScratch,
) -> RasterTarget<'a> {
    let width = root.width;
    let height = root.height;
    let full_region = PixelBounds::full(width, height);
    for layer in layers.iter_mut().rev() {
        let region = layer
            .region
            .filter(|region| region.width() > 0 && region.height() > 0)
            .unwrap_or(full_region);
        if layer.framebuffer.is_none() && layer.opacity < 1.0 {
            layer.framebuffer = Some(scratch.acquire_layer_buffer(region.width(), region.height()));
        }
        if let Some(framebuffer) = layer.framebuffer.as_mut() {
            return RasterTarget::cropped(framebuffer, region, width, height);
        }
    }
    RasterTarget::full(root)
}

fn composite_layer(
    source: &Framebuffer,
    source_region: PixelBounds,
    target: &mut RasterTarget,
    opacity: f32,
) {
    if opacity <= 0.0
        || source.width != source_region.width()
        || source.height != source_region.height()
    {
        return;
    }

    let x0 = source_region.x0.max(target.origin_x);
    let y0 = source_region.y0.max(target.origin_y);
    let x1 = source_region
        .x1
        .min(target.origin_x.saturating_add(target.framebuffer.width))
        .min(target.width);
    let y1 = source_region
        .y1
        .min(target.origin_y.saturating_add(target.framebuffer.height))
        .min(target.height);
    if x0 >= x1 || y0 >= y1 {
        return;
    }

    let source_width = source.width as usize;
    let target_width = target.framebuffer.width as usize;
    let copy_width = (x1 - x0) as usize;
    let source_x = (x0 - source_region.x0) as usize;
    let target_x = (x0 - target.origin_x) as usize;
    for y in y0..y1 {
        let source_y = (y - source_region.y0) as usize;
        let target_y = (y - target.origin_y) as usize;
        let source_row = (source_y * source_width + source_x) * 4;
        let target_row = (target_y * target_width + target_x) * 4;
        for column in 0..copy_width {
            let source_index = source_row + column * 4;
            let alpha = source.pixels[source_index + 3];
            if alpha == 0 {
                continue;
            }
            let color = Color::rgba(
                source.pixels[source_index] as f32 / 255.0,
                source.pixels[source_index + 1] as f32 / 255.0,
                source.pixels[source_index + 2] as f32 / 255.0,
                alpha as f32 / 255.0 * opacity,
            );
            blend_pixel_at(
                &mut target.framebuffer.pixels,
                target_row + column * 4,
                color,
            );
        }
    }
}

fn compose_transform(parent: Transform2D, local: Transform2D) -> Transform2D {
    let [pa, pb, pc, pd, ptx, pty] = parent.m;
    let [la, lb, lc, ld, ltx, lty] = local.m;
    Transform2D {
        m: [
            pa * la + pc * lb,
            pb * la + pd * lb,
            pa * lc + pc * ld,
            pb * lc + pd * ld,
            pa * ltx + pc * lty + ptx,
            pb * ltx + pd * lty + pty,
        ],
    }
}

fn transform_point(transform: Transform2D, point: Point) -> Point {
    let [a, b, c, d, tx, ty] = transform.m;
    Point::new(
        a * point.x + c * point.y + tx,
        b * point.x + d * point.y + ty,
    )
}

fn inverse_transform(transform: Transform2D) -> Option<Transform2D> {
    let [a, b, c, d, tx, ty] = transform.m;
    let determinant = a * d - b * c;
    if !determinant.is_finite() || determinant.abs() <= f32::EPSILON {
        return None;
    }
    let inverse_det = 1.0 / determinant;
    let inverse = Transform2D {
        m: [
            d * inverse_det,
            -b * inverse_det,
            -c * inverse_det,
            a * inverse_det,
            (c * ty - d * tx) * inverse_det,
            (b * tx - a * ty) * inverse_det,
        ],
    };
    inverse
        .m
        .iter()
        .all(|value| value.is_finite())
        .then_some(inverse)
}

fn transform_scale(transform: Transform2D) -> Option<f32> {
    let [a, b, c, d, _, _] = transform.m;
    if !transform.m.iter().all(|value| value.is_finite()) {
        return None;
    }
    let trace = a * a + b * b + c * c + d * d;
    let determinant = a * d - b * c;
    let discriminant = (trace * trace - 4.0 * determinant * determinant)
        .max(0.0)
        .sqrt();
    let scale = ((trace - discriminant) * 0.5).max(0.0).sqrt();
    (scale.is_finite() && scale > f32::EPSILON).then_some(scale)
}

fn transform_rect_bounds(rect: Rect, transform: Transform2D) -> Option<Rect> {
    if !rect_is_finite(rect) || rect.size.width <= 0.0 || rect.size.height <= 0.0 {
        return None;
    }
    let corners = [
        rect.origin,
        Point::new(rect.max_x(), rect.min_y()),
        Point::new(rect.max_x(), rect.max_y()),
        Point::new(rect.min_x(), rect.max_y()),
    ];
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for corner in corners {
        let point = transform_point(transform, corner);
        if !point_is_finite(point) {
            return None;
        }
        min_x = min_x.min(point.x);
        min_y = min_y.min(point.y);
        max_x = max_x.max(point.x);
        max_y = max_y.max(point.y);
    }
    Some(Rect::new(min_x, min_y, max_x - min_x, max_y - min_y))
}

fn pixel_range(fb: &RasterTarget<'_>, bounds: Rect, clip: Rect) -> Option<(u32, u32, u32, u32)> {
    pixel_range_in_bounds(bounds, clip, fb.storage_bounds())
}

fn pixel_range_in_viewport(
    fb: &RasterTarget<'_>,
    bounds: Rect,
    clip: Rect,
) -> Option<(u32, u32, u32, u32)> {
    pixel_range_in_bounds(
        bounds,
        clip,
        Rect::new(0.0, 0.0, fb.width as f32, fb.height as f32),
    )
}

fn pixel_range_in_bounds(bounds: Rect, clip: Rect, limit: Rect) -> Option<(u32, u32, u32, u32)> {
    if !rect_is_finite(bounds)
        || bounds.size.width <= 0.0
        || bounds.size.height <= 0.0
        || !rect_is_finite(clip)
        || !rect_is_finite(limit)
    {
        return None;
    }

    let visible = bounds.intersect(&clip)?.intersect(&limit)?;
    let x0 = visible.min_x().floor().max(limit.min_x()).max(0.0) as u32;
    let y0 = visible.min_y().floor().max(limit.min_y()).max(0.0) as u32;
    let x1 = visible.max_x().ceil().min(limit.max_x()) as u32;
    let y1 = visible.max_y().ceil().min(limit.max_y()) as u32;
    (x0 < x1 && y0 < y1).then_some((x0, y0, x1, y1))
}

fn rect_is_finite(rect: Rect) -> bool {
    rect.origin.x.is_finite()
        && rect.origin.y.is_finite()
        && rect.size.width.is_finite()
        && rect.size.height.is_finite()
}

fn fill_rounded_rect_transformed(
    fb: &mut RasterTarget<'_>,
    rect: Rect,
    brush: &Brush,
    radius: BorderRadius,
    transform: Transform2D,
    clip: &ClipState,
) {
    let (Some(inverse), Some(scale), Some(bounds)) = (
        inverse_transform(transform),
        transform_scale(transform),
        transform_rect_bounds(rect, transform),
    ) else {
        return;
    };
    let Some((x0, y0, x1, y1)) = pixel_range(fb, bounds, clip.bounds) else {
        return;
    };

    let half_w = rect.size.width * 0.5;
    let half_h = rect.size.height * 0.5;
    let center_x = rect.origin.x + half_w;
    let center_y = rect.origin.y + half_h;
    for y in y0..y1 {
        for x in x0..x1 {
            let device_point = Point::new(x as f32 + 0.5, y as f32 + 0.5);
            let local_point = transform_point(inverse, device_point);
            let distance = rounded_rect_sdf(
                local_point.x - center_x,
                local_point.y - center_y,
                half_w,
                half_h,
                radius,
            ) * scale;
            let coverage = (0.5 - distance).clamp(0.0, 1.0) * clip.coverage(device_point);
            if coverage > 0.0 {
                let mut color = sample_brush(brush, rect, local_point);
                color.a *= coverage;
                fb.blend_pixel(x, y, color);
            }
        }
    }
}
fn draw_image(
    fb: &mut RasterTarget<'_>,
    rect: Rect,
    image: &Image,
    radius: BorderRadius,
    opacity: f32,
    transform: Transform2D,
    clip: &ClipState,
) {
    if !opacity.is_finite()
        || opacity <= 0.0
        || rect.size.width <= 0.0
        || rect.size.height <= 0.0
        || image.width() == 0
        || image.height() == 0
    {
        return;
    }
    let opacity = opacity.clamp(0.0, 1.0);
    let (Some(inverse), Some(scale), Some(bounds)) = (
        inverse_transform(transform),
        transform_scale(transform),
        transform_rect_bounds(rect, transform),
    ) else {
        return;
    };
    let Some((x0, y0, x1, y1)) = pixel_range(fb, bounds, clip.bounds) else {
        return;
    };

    let half_w = rect.size.width * 0.5;
    let half_h = rect.size.height * 0.5;
    let center_x = rect.origin.x + half_w;
    let center_y = rect.origin.y + half_h;
    for y in y0..y1 {
        for x in x0..x1 {
            let device_point = Point::new(x as f32 + 0.5, y as f32 + 0.5);
            let local_point = transform_point(inverse, device_point);
            let u = (local_point.x - rect.origin.x) / rect.size.width;
            let v = (local_point.y - rect.origin.y) / rect.size.height;
            if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
                continue;
            }
            let distance = rounded_rect_sdf(
                local_point.x - center_x,
                local_point.y - center_y,
                half_w,
                half_h,
                radius,
            ) * scale;
            let coverage = (0.5 - distance).clamp(0.0, 1.0) * clip.coverage(device_point);
            if coverage <= 0.0 {
                continue;
            }
            let mut color = image.sample_bilinear(u, v);
            color.a *= coverage * opacity;
            fb.blend_pixel(x, y, color);
        }
    }
}

fn draw_box_shadow(
    fb: &mut RasterTarget<'_>,
    rect: Rect,
    radius: BorderRadius,
    shadow: BoxShadow,
    transform: Transform2D,
    clip: &ClipState,
) {
    let Some(inverse) = inverse_transform(transform) else {
        return;
    };
    let Some(geometry) = box_shadow_geometry(rect, shadow, transform) else {
        return;
    };
    let BoxShadowGeometry {
        rect: shadow_rect,
        scale,
        sigma,
        bounds,
    } = geometry;
    let spread = shadow.spread;
    let shadow_radius = BorderRadius {
        top_left: (radius.top_left + spread).max(0.0),
        top_right: (radius.top_right + spread).max(0.0),
        bottom_right: (radius.bottom_right + spread).max(0.0),
        bottom_left: (radius.bottom_left + spread).max(0.0),
    };
    let Some((x0, y0, x1, y1)) = pixel_range(fb, bounds, clip.bounds) else {
        return;
    };

    let half_w = shadow_rect.size.width * 0.5;
    let half_h = shadow_rect.size.height * 0.5;
    let center_x = shadow_rect.origin.x + half_w;
    let center_y = shadow_rect.origin.y + half_h;
    for y in y0..y1 {
        for x in x0..x1 {
            let device_point = Point::new(x as f32 + 0.5, y as f32 + 0.5);
            let local_point = transform_point(inverse, device_point);
            let distance = rounded_rect_sdf(
                local_point.x - center_x,
                local_point.y - center_y,
                half_w,
                half_h,
                shadow_radius,
            ) * scale;
            let coverage = if sigma <= f32::EPSILON {
                (0.5 - distance).clamp(0.0, 1.0)
            } else if distance <= 0.0 {
                1.0
            } else {
                (-0.5 * (distance / sigma).powi(2)).exp()
            } * clip.coverage(device_point);
            if coverage > 0.0 {
                let mut color = shadow.color;
                color.a *= coverage;
                fb.blend_pixel(x, y, color);
            }
        }
    }
}
fn apply_backdrop_blur(
    fb: &mut RasterTarget<'_>,
    rect: Rect,
    radius: BorderRadius,
    filter: BackdropFilter,
    transform: Transform2D,
    clip: &ClipState,
    scratch: &mut RasterScratch,
) {
    if !filter.blur_radius.is_finite() || filter.blur_radius <= 0.0 {
        return;
    }
    let (Some(inverse), Some(scale), Some(device_bounds)) = (
        inverse_transform(transform),
        transform_scale(transform),
        transform_rect_bounds(rect, transform),
    ) else {
        return;
    };
    let sigma = filter.blur_radius * 0.5 * scale;
    if !sigma.is_finite() || sigma <= 0.0 {
        return;
    }
    let max_radius = fb
        .width
        .max(fb.height)
        .min(MAX_BACKDROP_BLUR_RADIUS_PIXELS as u32) as f32;
    let blur_radius = (sigma * 1.732_050_8).ceil().min(max_radius) as usize;
    if blur_radius == 0 {
        return;
    }

    let viewport_bounds = Rect::new(0.0, 0.0, fb.width as f32, fb.height as f32);
    let Some(output_bounds) = device_bounds
        .intersect(&clip.bounds)
        .and_then(|bounds| bounds.intersect(&viewport_bounds))
    else {
        return;
    };
    let Some(input_bounds) = expand_rect(output_bounds, blur_radius as f32) else {
        return;
    };
    let Some((source_x0, source_y0, source_x1, source_y1)) =
        pixel_range_in_viewport(fb, input_bounds, viewport_bounds)
    else {
        return;
    };
    let Some((target_x0, target_y0, target_x1, target_y1)) =
        pixel_range(fb, device_bounds, clip.bounds)
    else {
        return;
    };

    let width = (source_x1 - source_x0) as usize;
    let height = (source_y1 - source_y0) as usize;
    let Some(pixel_count) = width.checked_mul(height) else {
        return;
    };
    let horizontal_radius = blur_radius.min(width.saturating_sub(1));
    let vertical_radius = blur_radius.min(height.saturating_sub(1));
    if !prepare_blur_buffer(&mut scratch.horizontal_blur, pixel_count)
        || !prepare_blur_buffer(&mut scratch.blurred, pixel_count)
    {
        return;
    }
    let RasterScratch {
        horizontal_blur,
        blurred,
        ..
    } = scratch;
    let horizontal = &mut horizontal_blur[..pixel_count];
    let blurred = &mut blurred[..pixel_count];
    horizontal_box_blur_framebuffer(
        fb,
        source_x0,
        source_y0,
        width,
        height,
        horizontal_radius,
        horizontal,
    );
    vertical_box_blur(horizontal, width, height, vertical_radius, blurred);

    let half_w = rect.size.width * 0.5;
    let half_h = rect.size.height * 0.5;
    let center_x = rect.origin.x + half_w;
    let center_y = rect.origin.y + half_h;
    for y in target_y0..target_y1 {
        for x in target_x0..target_x1 {
            let device_point = Point::new(x as f32 + 0.5, y as f32 + 0.5);
            let local_point = transform_point(inverse, device_point);
            let distance = rounded_rect_sdf(
                local_point.x - center_x,
                local_point.y - center_y,
                half_w,
                half_h,
                radius,
            ) * scale;
            let coverage = (0.5 - distance).clamp(0.0, 1.0) * clip.coverage(device_point);
            if coverage <= 0.0 {
                continue;
            }

            let sample_index = (y - source_y0) as usize * width + (x - source_x0) as usize;
            let original = fb.pixel(x, y);
            let original_alpha = original[3] as f32 / 255.0;
            let before = [
                original[0] as f32 / 255.0 * original_alpha,
                original[1] as f32 / 255.0 * original_alpha,
                original[2] as f32 / 255.0 * original_alpha,
                original_alpha,
            ];
            let after = blurred[sample_index].map(|channel| channel as f32 / 255.0);
            let mixed = [
                before[0] + (after[0] - before[0]) * coverage,
                before[1] + (after[1] - before[1]) * coverage,
                before[2] + (after[2] - before[2]) * coverage,
                before[3] + (after[3] - before[3]) * coverage,
            ];
            let alpha = mixed[3].clamp(0.0, 1.0);
            if alpha <= f32::EPSILON {
                fb.set_pixel(x, y, [0; 4]);
            } else {
                fb.set_pixel(
                    x,
                    y,
                    [
                        finite_channel(mixed[0] / alpha),
                        finite_channel(mixed[1] / alpha),
                        finite_channel(mixed[2] / alpha),
                        finite_channel(alpha),
                    ],
                );
            }
        }
    }
}

fn horizontal_box_blur_framebuffer(
    fb: &RasterTarget<'_>,
    origin_x: u32,
    origin_y: u32,
    width: usize,
    height: usize,
    radius: usize,
    output: &mut [[u8; 4]],
) {
    let radius = radius.min(width.saturating_sub(1));
    let radius_signed = radius as isize;
    let window_size = (radius * 2 + 1) as u32;
    for y in 0..height {
        let mut sum = [0_u32; 4];
        for offset in -radius_signed..=radius_signed {
            let sample_x = offset.clamp(0, width as isize - 1) as usize;
            let pixel =
                premultiply_rgba8(fb.pixel(origin_x + sample_x as u32, origin_y + y as u32));
            add_rgba8(&mut sum, pixel);
        }
        for x in 0..width {
            output[y * width + x] = average_rgba8(sum, window_size);
            if x + 1 < width {
                let leaving = (x as isize - radius_signed).clamp(0, width as isize - 1) as usize;
                let entering = (x + radius + 1).min(width - 1);
                let leaving_pixel =
                    premultiply_rgba8(fb.pixel(origin_x + leaving as u32, origin_y + y as u32));
                let entering_pixel =
                    premultiply_rgba8(fb.pixel(origin_x + entering as u32, origin_y + y as u32));
                subtract_rgba8(&mut sum, leaving_pixel);
                add_rgba8(&mut sum, entering_pixel);
            }
        }
    }
}

fn vertical_box_blur(
    input: &[[u8; 4]],
    width: usize,
    height: usize,
    radius: usize,
    output: &mut [[u8; 4]],
) {
    let radius = radius.min(height.saturating_sub(1));
    let radius_signed = radius as isize;
    let window_size = (radius * 2 + 1) as u32;
    for x in 0..width {
        let mut sum = [0_u32; 4];
        for offset in -radius_signed..=radius_signed {
            let sample_y = offset.clamp(0, height as isize - 1) as usize;
            add_rgba8(&mut sum, input[sample_y * width + x]);
        }
        for y in 0..height {
            output[y * width + x] = average_rgba8(sum, window_size);
            if y + 1 < height {
                let leaving = (y as isize - radius_signed).clamp(0, height as isize - 1) as usize;
                let entering = (y + radius + 1).min(height - 1);
                subtract_rgba8(&mut sum, input[leaving * width + x]);
                add_rgba8(&mut sum, input[entering * width + x]);
            }
        }
    }
}

fn premultiply_rgba8(pixel: [u8; 4]) -> [u8; 4] {
    if pixel[3] == u8::MAX {
        return pixel;
    }
    let alpha = pixel[3] as f32 / 255.0;
    [
        (pixel[0] as f32 * alpha).round() as u8,
        (pixel[1] as f32 * alpha).round() as u8,
        (pixel[2] as f32 * alpha).round() as u8,
        pixel[3],
    ]
}

fn add_rgba8(sum: &mut [u32; 4], pixel: [u8; 4]) {
    sum[0] += pixel[0] as u32;
    sum[1] += pixel[1] as u32;
    sum[2] += pixel[2] as u32;
    sum[3] += pixel[3] as u32;
}

fn subtract_rgba8(sum: &mut [u32; 4], pixel: [u8; 4]) {
    sum[0] -= pixel[0] as u32;
    sum[1] -= pixel[1] as u32;
    sum[2] -= pixel[2] as u32;
    sum[3] -= pixel[3] as u32;
}

fn average_rgba8(sum: [u32; 4], window_size: u32) -> [u8; 4] {
    [
        ((sum[0] + window_size / 2) / window_size) as u8,
        ((sum[1] + window_size / 2) / window_size) as u8,
        ((sum[2] + window_size / 2) / window_size) as u8,
        ((sum[3] + window_size / 2) / window_size) as u8,
    ]
}
fn stroke_rounded_rect_border_transformed(
    fb: &mut RasterTarget<'_>,
    rect: Rect,
    radius: BorderRadius,
    width: f32,
    color: Color,
    transform: Transform2D,
    clip: &ClipState,
) {
    if !width.is_finite() || width <= 0.0 {
        return;
    }
    let (Some(inverse), Some(scale), Some(bounds)) = (
        inverse_transform(transform),
        transform_scale(transform),
        transform_rect_bounds(rect, transform),
    ) else {
        return;
    };
    let Some((x0, y0, x1, y1)) = pixel_range(fb, bounds, clip.bounds) else {
        return;
    };

    let half_w = rect.size.width * 0.5;
    let half_h = rect.size.height * 0.5;
    let center_x = rect.origin.x + half_w;
    let center_y = rect.origin.y + half_h;
    let inner_half_w = half_w - width;
    let inner_half_h = half_h - width;
    let inner_radius = BorderRadius {
        top_left: (radius.top_left - width).max(0.0),
        top_right: (radius.top_right - width).max(0.0),
        bottom_right: (radius.bottom_right - width).max(0.0),
        bottom_left: (radius.bottom_left - width).max(0.0),
    };

    for y in y0..y1 {
        for x in x0..x1 {
            let device_point = Point::new(x as f32 + 0.5, y as f32 + 0.5);
            let local_point = transform_point(inverse, device_point);
            let local_x = local_point.x - center_x;
            let local_y = local_point.y - center_y;
            let outer_distance = rounded_rect_sdf(local_x, local_y, half_w, half_h, radius) * scale;
            let outer_coverage = (0.5 - outer_distance).clamp(0.0, 1.0);
            if outer_coverage <= 0.0 {
                continue;
            }

            let coverage = if inner_half_w <= 0.0 || inner_half_h <= 0.0 {
                outer_coverage
            } else {
                let inner_distance =
                    rounded_rect_sdf(local_x, local_y, inner_half_w, inner_half_h, inner_radius)
                        * scale;
                outer_coverage * (inner_distance + 0.5).clamp(0.0, 1.0)
            } * clip.coverage(device_point);
            let mut src = color;
            src.a *= coverage;
            fb.blend_pixel(x, y, src);
        }
    }
}
fn rounded_rect_sdf(px: f32, py: f32, half_w: f32, half_h: f32, radius: BorderRadius) -> f32 {
    let r = if px >= 0.0 {
        if py >= 0.0 {
            radius.bottom_right
        } else {
            radius.top_right
        }
    } else if py >= 0.0 {
        radius.bottom_left
    } else {
        radius.top_left
    };
    let r = r.min(half_w).min(half_h).max(0.0);
    let qx = px.abs() - half_w + r;
    let qy = py.abs() - half_h + r;
    let outside = qx.max(0.0).hypot(qy.max(0.0));
    let inside = qx.max(qy).min(0.0);
    outside + inside - r
}

fn fill_path(
    fb: &mut RasterTarget<'_>,
    path: &Path,
    brush: &Brush,
    transform: Transform2D,
    clip: &ClipState,
) {
    let local_contours = flatten_path(path);
    let Some(local_bounds) = contours_bounds(&local_contours) else {
        return;
    };
    let Some(inverse) = inverse_transform(transform) else {
        return;
    };
    let Some(contours) = transform_contours(&local_contours, transform) else {
        return;
    };
    let Some(bounds) = contours_bounds(&contours) else {
        return;
    };
    let Some((x0, y0, x1, y1)) = pixel_range(fb, bounds, clip.bounds) else {
        return;
    };
    // Sweep each subpixel scanline once; this preserves even-odd coverage without
    // rewalking every contour for every sample point.
    let row_width = (x1 - x0) as usize;
    let pixel_bounds = PixelBounds { x0, y0, x1, y1 };
    let clip_is_empty = clip.regions.is_empty();
    let mut edge_count = 0_usize;
    for contour in &contours {
        if contour.points.len() >= 3 {
            let Some(total) = edge_count.checked_add(contour.points.len()) else {
                fill_path_point_sampled(
                    fb,
                    &contours,
                    brush,
                    local_bounds,
                    inverse,
                    pixel_bounds,
                    clip,
                );
                return;
            };
            edge_count = total;
        }
    }

    let mut covered = Vec::<u8>::new();
    let mut intersections = Vec::<f32>::new();
    if covered.try_reserve_exact(row_width).is_err()
        || intersections.try_reserve_exact(edge_count).is_err()
    {
        fill_path_point_sampled(
            fb,
            &contours,
            brush,
            local_bounds,
            inverse,
            pixel_bounds,
            clip,
        );
        return;
    }
    covered.resize(row_width, 0);

    let sample_count = (PATH_AA_SAMPLES.len() * PATH_AA_SAMPLES.len()) as f32;
    for y in y0..y1 {
        covered.fill(0);
        for sy in PATH_AA_SAMPLES {
            let sample_y = y as f32 + sy;
            scanline_intersections(sample_y, &contours, &mut intersections);
            intersections.sort_unstable_by(f32::total_cmp);
            let mut first_right = 0;
            for x in x0..x1 {
                for sx in PATH_AA_SAMPLES {
                    let sample_x = x as f32 + sx;
                    while first_right < intersections.len()
                        && intersections[first_right] <= sample_x
                    {
                        first_right += 1;
                    }
                    if (intersections.len() - first_right).is_multiple_of(2) {
                        continue;
                    }
                    if !clip_is_empty && !clip.contains(Point::new(sample_x, sample_y)) {
                        continue;
                    }
                    covered[(x - x0) as usize] += 1;
                }
            }
        }

        for x in x0..x1 {
            let pixel_coverage = covered[(x - x0) as usize];
            if pixel_coverage == 0 {
                continue;
            }
            let center = Point::new(x as f32 + 0.5, y as f32 + 0.5);
            let local_center = transform_point(inverse, center);
            let mut color = sample_brush(brush, local_bounds, local_center);
            color.a *= pixel_coverage as f32 / sample_count;
            fb.blend_pixel(x, y, color);
        }
    }
}

fn scanline_intersections(y: f32, contours: &[Contour], intersections: &mut Vec<f32>) {
    intersections.clear();
    for contour in contours {
        let points = &contour.points;
        if points.len() < 3 {
            continue;
        }
        for index in 0..points.len() {
            let a = points[index];
            let b = points[(index + 1) % points.len()];
            if (a.y > y) != (b.y > y) {
                let intersection_x = a.x + (y - a.y) * (b.x - a.x) / (b.y - a.y);
                if !intersection_x.is_nan() {
                    intersections.push(intersection_x);
                }
            }
        }
    }
}

fn fill_path_point_sampled(
    fb: &mut RasterTarget<'_>,
    contours: &[Contour],
    brush: &Brush,
    local_bounds: Rect,
    inverse: Transform2D,
    bounds: PixelBounds,
    clip: &ClipState,
) {
    let PixelBounds { x0, y0, x1, y1 } = bounds;
    let sample_count = (PATH_AA_SAMPLES.len() * PATH_AA_SAMPLES.len()) as f32;
    for y in y0..y1 {
        for x in x0..x1 {
            let mut covered = 0_u32;
            for sy in PATH_AA_SAMPLES {
                for sx in PATH_AA_SAMPLES {
                    let point = Point::new(x as f32 + sx, y as f32 + sy);
                    if point_in_path(point, contours) && clip.contains(point) {
                        covered += 1;
                    }
                }
            }
            if covered == 0 {
                continue;
            }
            let center = Point::new(x as f32 + 0.5, y as f32 + 0.5);
            let local_center = transform_point(inverse, center);
            let mut color = sample_brush(brush, local_bounds, local_center);
            color.a *= covered as f32 / sample_count;
            fb.blend_pixel(x, y, color);
        }
    }
}
fn stroke_path(
    fb: &mut RasterTarget<'_>,
    path: &Path,
    color: Color,
    width: f32,
    transform: Transform2D,
    clip: &ClipState,
) {
    if !width.is_finite() || width <= 0.0 {
        return;
    }
    let Some(scale) = transform_scale(transform) else {
        return;
    };
    let local_contours = flatten_path(path);
    let Some(contours) = transform_contours(&local_contours, transform) else {
        return;
    };
    let Some(path_bounds) = contours_bounds(&contours) else {
        return;
    };
    let screen_width = width * scale;
    if !screen_width.is_finite() || screen_width <= 0.0 {
        return;
    }
    let outset = screen_width * 0.5 + 0.5;
    let bounds = Rect::new(
        path_bounds.origin.x - outset,
        path_bounds.origin.y - outset,
        path_bounds.size.width + outset * 2.0,
        path_bounds.size.height + outset * 2.0,
    );
    let Some((x0, y0, x1, y1)) = pixel_range(fb, bounds, clip.bounds) else {
        return;
    };

    let half_width = screen_width * 0.5;
    let max_distance = half_width + 0.5;
    let search_radius = stroke_search_radius(&contours, fb.width, fb.height, max_distance);
    let Some(segments) = build_stroke_segments(&contours, search_radius) else {
        stroke_path_point_sampled(fb, &contours, color, screen_width, clip);
        return;
    };
    let mut row_segments = Vec::<StrokeSegment>::new();
    if row_segments.try_reserve_exact(segments.len()).is_err() {
        stroke_path_point_sampled(fb, &contours, color, screen_width, clip);
        return;
    }

    // Keep the original distance calculation, but visit only segments whose expanded
    // bounds could reach this row and pixel.
    for y in y0..y1 {
        let sample_y = y as f32 + 0.5;
        row_segments.clear();
        row_segments.extend(
            segments
                .iter()
                .filter(|segment| sample_y >= segment.min_y && sample_y <= segment.max_y)
                .copied(),
        );

        for x in x0..x1 {
            let point = Point::new(x as f32 + 0.5, sample_y);
            let distance = min_distance_to_segments(point, &row_segments);
            let stroke_coverage = (max_distance - distance).clamp(0.0, 1.0);
            if stroke_coverage <= 0.0 {
                continue;
            }
            let coverage = stroke_coverage * clip.coverage(point);
            if coverage > 0.0 {
                let mut src = color;
                src.a *= coverage;
                fb.blend_pixel(x, y, src);
            }
        }
    }
}

#[derive(Clone, Copy)]
struct StrokeSegment {
    start: Point,
    end: Point,
    min_x: f32,
    max_x: f32,
    min_y: f32,
    max_y: f32,
}

impl StrokeSegment {
    fn new(start: Point, end: Point, search_radius: f32) -> Self {
        Self {
            start,
            end,
            min_x: start.x.min(end.x) - search_radius,
            max_x: start.x.max(end.x) + search_radius,
            min_y: start.y.min(end.y) - search_radius,
            max_y: start.y.max(end.y) + search_radius,
        }
    }
}

fn stroke_search_radius(
    contours: &[Contour],
    viewport_width: u32,
    viewport_height: u32,
    max_distance: f32,
) -> f32 {
    let mut magnitude = max_distance
        .max(viewport_width as f32)
        .max(viewport_height as f32);
    for point in contours.iter().flat_map(|contour| contour.points.iter()) {
        magnitude = magnitude.max(point.x.abs()).max(point.y.abs());
    }
    // Keep broad-phase rejection conservative in the face of f32 projection error.
    max_distance + magnitude * f32::EPSILON * 8.0
}

fn build_stroke_segments(contours: &[Contour], search_radius: f32) -> Option<Vec<StrokeSegment>> {
    let mut segment_count = 0_usize;
    for contour in contours {
        segment_count = segment_count.checked_add(contour.points.len().saturating_sub(1))?;
        if contour.closed && contour.points.len() > 1 {
            segment_count = segment_count.checked_add(1)?;
        }
    }

    let mut segments = Vec::<StrokeSegment>::new();
    segments.try_reserve_exact(segment_count).ok()?;
    for contour in contours {
        for pair in contour.points.windows(2) {
            segments.push(StrokeSegment::new(pair[0], pair[1], search_radius));
        }
        if contour.closed && contour.points.len() > 1 {
            segments.push(StrokeSegment::new(
                *contour.points.last().unwrap_or(&contour.points[0]),
                contour.points[0],
                search_radius,
            ));
        }
    }
    Some(segments)
}

fn min_distance_to_segments(point: Point, segments: &[StrokeSegment]) -> f32 {
    let mut min_distance = f32::INFINITY;
    for segment in segments {
        if point.x < segment.min_x
            || point.x > segment.max_x
            || point.y < segment.min_y
            || point.y > segment.max_y
        {
            continue;
        }
        min_distance = min_distance.min(point_segment_distance(point, segment.start, segment.end));
        if min_distance == 0.0 {
            break;
        }
    }
    min_distance
}

fn stroke_path_point_sampled(
    fb: &mut RasterTarget<'_>,
    contours: &[Contour],
    color: Color,
    screen_width: f32,
    clip: &ClipState,
) {
    let Some(path_bounds) = contours_bounds(contours) else {
        return;
    };
    let outset = screen_width * 0.5 + 0.5;
    let bounds = Rect::new(
        path_bounds.origin.x - outset,
        path_bounds.origin.y - outset,
        path_bounds.size.width + outset * 2.0,
        path_bounds.size.height + outset * 2.0,
    );
    let Some((x0, y0, x1, y1)) = pixel_range(fb, bounds, clip.bounds) else {
        return;
    };

    let half_width = screen_width * 0.5;
    for y in y0..y1 {
        for x in x0..x1 {
            let point = Point::new(x as f32 + 0.5, y as f32 + 0.5);
            let distance = min_distance_to_path(point, contours);
            let coverage = (half_width + 0.5 - distance).clamp(0.0, 1.0) * clip.coverage(point);
            if coverage > 0.0 {
                let mut src = color;
                src.a *= coverage;
                fb.blend_pixel(x, y, src);
            }
        }
    }
}
#[derive(Debug, Default)]
struct Contour {
    points: Vec<Point>,
    closed: bool,
}

fn flatten_path(path: &Path) -> Vec<Contour> {
    let mut contours = Vec::<Contour>::new();
    let mut active = None::<usize>;
    let mut current = None::<Point>;

    for verb in path.verbs() {
        match *verb {
            PathVerb::MoveTo(point) if point_is_finite(point) => {
                contours.push(Contour {
                    points: vec![point],
                    closed: false,
                });
                active = Some(contours.len() - 1);
                current = Some(point);
            }
            PathVerb::MoveTo(_) => {
                active = None;
                current = None;
            }
            PathVerb::LineTo(to) => {
                if let (Some(index), Some(_)) = (active, current) {
                    if point_is_finite(to) {
                        push_distinct(&mut contours[index].points, to);
                        current = Some(to);
                    } else {
                        active = None;
                        current = None;
                    }
                }
            }
            PathVerb::QuadTo { control, to } => {
                if let (Some(index), Some(from)) = (active, current) {
                    if point_is_finite(control) && point_is_finite(to) {
                        flatten_quad(from, control, to, 0, &mut contours[index].points);
                        current = Some(to);
                    } else {
                        active = None;
                        current = None;
                    }
                }
            }
            PathVerb::CubicTo { c1, c2, to } => {
                if let (Some(index), Some(from)) = (active, current) {
                    if point_is_finite(c1) && point_is_finite(c2) && point_is_finite(to) {
                        flatten_cubic(from, c1, c2, to, 0, &mut contours[index].points);
                        current = Some(to);
                    } else {
                        active = None;
                        current = None;
                    }
                }
            }
            PathVerb::Arc {
                center,
                radius,
                start_angle,
                sweep_angle,
            } => {
                if !point_is_finite(center)
                    || !radius.is_finite()
                    || radius < 0.0
                    || !start_angle.is_finite()
                    || !sweep_angle.is_finite()
                {
                    active = None;
                    current = None;
                    continue;
                }
                let start = arc_point(center, radius, start_angle);
                let Some(start) = start.filter(|p| point_is_finite(*p)) else {
                    active = None;
                    current = None;
                    continue;
                };
                if active.is_none() {
                    contours.push(Contour {
                        points: vec![start],
                        closed: false,
                    });
                    active = Some(contours.len() - 1);
                } else if let Some(index) = active {
                    push_distinct(&mut contours[index].points, start);
                }
                let index = active.expect("arc starts a contour");
                let approximate_length = radius * sweep_angle.abs();
                let steps = ((approximate_length / 3.0).ceil() as usize).clamp(8, 2048);
                for step in 1..=steps {
                    let angle = start_angle + sweep_angle * (step as f32 / steps as f32);
                    if let Some(point) = arc_point(center, radius, angle) {
                        if point_is_finite(point) {
                            push_distinct(&mut contours[index].points, point);
                            current = Some(point);
                        }
                    }
                }
            }
            PathVerb::Close => {
                if let Some(index) = active {
                    if !contours[index].points.is_empty() {
                        contours[index].closed = true;
                        current = contours[index].points.first().copied();
                    }
                }
            }
        }
    }

    contours.retain(|contour| contour.points.len() >= 2);
    contours
}

fn transform_contours(contours: &[Contour], transform: Transform2D) -> Option<Vec<Contour>> {
    let mut transformed = Vec::with_capacity(contours.len());
    for contour in contours {
        let mut points = Vec::with_capacity(contour.points.len());
        for point in &contour.points {
            let point = transform_point(transform, *point);
            if !point_is_finite(point) {
                return None;
            }
            points.push(point);
        }
        transformed.push(Contour {
            points,
            closed: contour.closed,
        });
    }
    Some(transformed)
}

fn arc_point(center: Point, radius: f32, angle: f32) -> Option<Point> {
    let point = Point::new(
        center.x + radius * angle.cos(),
        center.y + radius * angle.sin(),
    );
    point_is_finite(point).then_some(point)
}

fn push_distinct(points: &mut Vec<Point>, point: Point) {
    if points.last().is_none_or(|last| {
        let dx = last.x - point.x;
        let dy = last.y - point.y;
        dx * dx + dy * dy > 1.0e-12
    }) {
        points.push(point);
    }
}

fn flatten_quad(from: Point, control: Point, to: Point, depth: u8, out: &mut Vec<Point>) {
    if depth >= MAX_CURVE_DEPTH || point_segment_distance(control, from, to) <= CURVE_FLATNESS {
        push_distinct(out, to);
        return;
    }
    let p01 = midpoint(from, control);
    let p12 = midpoint(control, to);
    let p012 = midpoint(p01, p12);
    flatten_quad(from, p01, p012, depth + 1, out);
    flatten_quad(p012, p12, to, depth + 1, out);
}

fn flatten_cubic(from: Point, c1: Point, c2: Point, to: Point, depth: u8, out: &mut Vec<Point>) {
    let flatness = point_segment_distance(c1, from, to).max(point_segment_distance(c2, from, to));
    if depth >= MAX_CURVE_DEPTH || flatness <= CURVE_FLATNESS {
        push_distinct(out, to);
        return;
    }
    let p01 = midpoint(from, c1);
    let p12 = midpoint(c1, c2);
    let p23 = midpoint(c2, to);
    let p012 = midpoint(p01, p12);
    let p123 = midpoint(p12, p23);
    let p0123 = midpoint(p012, p123);
    flatten_cubic(from, p01, p012, p0123, depth + 1, out);
    flatten_cubic(p0123, p123, p23, to, depth + 1, out);
}

fn midpoint(a: Point, b: Point) -> Point {
    Point::new((a.x + b.x) * 0.5, (a.y + b.y) * 0.5)
}

fn point_is_finite(point: Point) -> bool {
    point.x.is_finite() && point.y.is_finite()
}

fn contours_bounds(contours: &[Contour]) -> Option<Rect> {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut found = false;

    for point in contours.iter().flat_map(|contour| contour.points.iter()) {
        if point_is_finite(*point) {
            min_x = min_x.min(point.x);
            min_y = min_y.min(point.y);
            max_x = max_x.max(point.x);
            max_y = max_y.max(point.y);
            found = true;
        }
    }
    found.then(|| Rect::new(min_x, min_y, max_x - min_x, max_y - min_y))
}

/// Even-odd filling rule. Open contours are implicitly closed for filling.
fn point_in_path(point: Point, contours: &[Contour]) -> bool {
    let mut inside = false;
    for contour in contours {
        let points = &contour.points;
        if points.len() < 3 {
            continue;
        }
        let edges = points
            .iter()
            .copied()
            .zip(points.iter().copied().cycle().skip(1))
            .take(points.len());
        for (a, b) in edges {
            if (a.y > point.y) != (b.y > point.y) {
                let intersection_x = a.x + (point.y - a.y) * (b.x - a.x) / (b.y - a.y);
                if point.x < intersection_x {
                    inside = !inside;
                }
            }
        }
    }
    inside
}

fn min_distance_to_path(point: Point, contours: &[Contour]) -> f32 {
    let mut min_distance = f32::INFINITY;
    for contour in contours {
        for pair in contour.points.windows(2) {
            min_distance = min_distance.min(point_segment_distance(point, pair[0], pair[1]));
        }
        if contour.closed && contour.points.len() > 1 {
            min_distance = min_distance.min(point_segment_distance(
                point,
                *contour.points.last().unwrap_or(&contour.points[0]),
                contour.points[0],
            ));
        }
    }
    min_distance
}

fn point_segment_distance(point: Point, a: Point, b: Point) -> f32 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let length_squared = dx * dx + dy * dy;
    if length_squared <= f32::EPSILON {
        return (point.x - a.x).hypot(point.y - a.y);
    }
    let projection =
        (((point.x - a.x) * dx + (point.y - a.y) * dy) / length_squared).clamp(0.0, 1.0);
    let closest_x = a.x + projection * dx;
    let closest_y = a.y + projection * dy;
    (point.x - closest_x).hypot(point.y - closest_y)
}

fn draw_text(
    fb: &mut RasterTarget<'_>,
    origin: Point,
    text: &str,
    color: Color,
    font_size: f32,
    transform: Transform2D,
    clip: &ClipState,
) {
    if !point_is_finite(origin) || !font_size.is_finite() || font_size <= 0.0 {
        return;
    }
    let scale = font_size / 7.0;
    let advance = 6.0 * scale;
    let line_height = 9.0 * scale;
    let mut pen_x = origin.x;
    let mut pen_y = origin.y;
    let brush = Brush::Solid(color);

    for character in text.chars() {
        match character {
            '\n' => {
                pen_x = origin.x;
                pen_y += line_height;
                if pen_y >= clip.bounds.max_y() + font_size {
                    break;
                }
                continue;
            }
            '\r' => continue,
            '\t' => {
                pen_x += advance * 4.0;
                continue;
            }
            _ => {}
        }
        if !pen_x.is_finite() || !pen_y.is_finite() {
            break;
        }

        let rows = glyph_rows(character);
        for (row, bits) in rows.into_iter().enumerate() {
            for column in 0..5 {
                if bits & (1 << (4 - column)) == 0 {
                    continue;
                }
                let rect = Rect::new(
                    pen_x + column as f32 * scale,
                    pen_y + row as f32 * scale,
                    scale,
                    scale,
                );
                fill_rounded_rect_transformed(
                    fb,
                    rect,
                    &brush,
                    BorderRadius::ZERO,
                    transform,
                    clip,
                );
            }
        }
        pen_x += advance;
    }
}

/// Renders a shaped layout using the deterministic 5×7 source-text fallback.
///
/// This consumes the provider's logical line ranges and baselines, but intentionally does not
/// pretend the fallback bitmap font can render arbitrary backend glyph IDs. A renderer with a
/// font backend can consume the positioned glyph runs directly from the same display-list command.
struct ShapedTextPaint<'a> {
    origin: Point,
    source: &'a str,
    layout: &'a TextLayout,
    color: Color,
    fallback_font_size: f32,
}

fn draw_text_layout(
    fb: &mut RasterTarget<'_>,
    paint: ShapedTextPaint<'_>,
    transform: Transform2D,
    clip: &ClipState,
) {
    if paint.layout.validate_for(paint.source).is_err()
        || (paint.layout.lines.is_empty() && !paint.source.is_empty())
    {
        draw_text(
            fb,
            paint.origin,
            paint.source,
            paint.color,
            paint.fallback_font_size,
            transform,
            clip,
        );
        return;
    }

    let glyph_count: usize = paint
        .layout
        .lines
        .iter()
        .flat_map(|line| &line.runs)
        .map(|run| run.glyphs.len())
        .sum();
    if glyph_count > 0
        && paint
            .layout
            .lines
            .iter()
            .flat_map(|line| &line.runs)
            .flat_map(|run| &run.glyphs)
            .all(|glyph| glyph.raster.is_some())
    {
        draw_positioned_glyph_rasters(fb, paint.origin, paint.layout, paint.color, transform, clip);
        return;
    }

    for line in &paint.layout.lines {
        let Some(line_source) = paint.source.get(line.source_range.clone()) else {
            draw_text(
                fb,
                paint.origin,
                paint.source,
                paint.color,
                paint.fallback_font_size,
                transform,
                clip,
            );
            return;
        };
        let line_text = line_source.trim_end_matches(['\r', '\n']);
        let top = paint.origin.y + line.baseline - paint.layout.metrics.ascent;
        draw_text(
            fb,
            Point::new(paint.origin.x, top),
            line_text,
            paint.color,
            paint.fallback_font_size,
            transform,
            clip,
        );
    }
}

fn draw_positioned_glyph_rasters(
    fb: &mut RasterTarget<'_>,
    origin: Point,
    layout: &TextLayout,
    color: Color,
    transform: Transform2D,
    clip: &ClipState,
) {
    for line in &layout.lines {
        for run in &line.runs {
            for glyph in &run.glyphs {
                if let Some(raster) = &glyph.raster {
                    draw_glyph_raster(
                        fb,
                        origin,
                        line.baseline,
                        glyph,
                        raster.width,
                        raster.height,
                        raster.offset,
                        &raster.coverage,
                        color,
                        transform,
                        clip,
                    );
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_glyph_raster(
    fb: &mut RasterTarget<'_>,
    origin: Point,
    baseline: f32,
    glyph: &PositionedGlyph,
    width: u32,
    height: u32,
    raster_offset: Point,
    coverage: &[u8],
    color: Color,
    transform: Transform2D,
    clip: &ClipState,
) {
    let raster_origin = Point::new(
        origin.x + glyph.origin.x + raster_offset.x,
        origin.y + baseline + glyph.origin.y + raster_offset.y,
    );
    if !point_is_finite(raster_origin) {
        return;
    }
    for y in 0..height {
        for x in 0..width {
            let value = coverage[(y as usize) * width as usize + x as usize];
            if value == 0 {
                continue;
            }
            let pixel_color =
                Color::rgba(color.r, color.g, color.b, color.a * (value as f32 / 255.0));
            let pixel = Rect::new(
                raster_origin.x + x as f32,
                raster_origin.y + y as f32,
                1.0,
                1.0,
            );
            fill_rounded_rect_transformed(
                fb,
                pixel,
                &Brush::Solid(pixel_color),
                BorderRadius::ZERO,
                transform,
                clip,
            );
        }
    }
}

/// Compact 5x7 fallback font. Lowercase Latin letters use their uppercase glyph;
/// unsupported characters map to a question mark. Bits are ordered left-to-right.
///
/// Public so alternate backends (for example `rih-gpu`) can reproduce the
/// software rasterizer's bitmap-text fallback exactly.
pub fn glyph_rows(character: char) -> [u8; 7] {
    match character.to_ascii_uppercase() {
        'A' => [
            0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'B' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110,
        ],
        'C' => [
            0b01111, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b01111,
        ],
        'D' => [
            0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110,
        ],
        'E' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ],
        'F' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'G' => [
            0b01111, 0b10000, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110,
        ],
        'H' => [
            0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001,
        ],
        'I' => [
            0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        'J' => [
            0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100,
        ],
        'K' => [
            0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001,
        ],
        'L' => [
            0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111,
        ],
        'M' => [
            0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001,
        ],
        'N' => [
            0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001,
        ],
        'O' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'P' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000,
        ],
        'Q' => [
            0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101,
        ],
        'R' => [
            0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001,
        ],
        'S' => [
            0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        'T' => [
            0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'U' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        'V' => [
            0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100,
        ],
        'W' => [
            0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b10101, 0b01010,
        ],
        'X' => [
            0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b01010, 0b10001,
        ],
        'Y' => [
            0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        'Z' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111,
        ],
        '0' => [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111,
        ],
        '3' => [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b10000, 0b11110, 0b00001, 0b00001, 0b11110,
        ],
        '6' => [
            0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110,
        ],
        ' ' => [0; 7],
        '!' => [
            0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100,
        ],
        '"' => [
            0b01010, 0b01010, 0b01010, 0b00000, 0b00000, 0b00000, 0b00000,
        ],
        '#' => [
            0b01010, 0b01010, 0b11111, 0b01010, 0b11111, 0b01010, 0b01010,
        ],
        '$' => [
            0b00100, 0b01111, 0b10100, 0b01110, 0b00101, 0b11110, 0b00100,
        ],
        '%' => [
            0b11001, 0b11010, 0b00100, 0b01000, 0b10110, 0b00110, 0b00000,
        ],
        '&' => [
            0b01100, 0b10010, 0b10100, 0b01000, 0b10101, 0b10010, 0b01101,
        ],
        '\'' => [
            0b00100, 0b00100, 0b00010, 0b00000, 0b00000, 0b00000, 0b00000,
        ],
        '(' => [
            0b00010, 0b00100, 0b01000, 0b01000, 0b01000, 0b00100, 0b00010,
        ],
        ')' => [
            0b01000, 0b00100, 0b00010, 0b00010, 0b00010, 0b00100, 0b01000,
        ],
        '*' => [
            0b00000, 0b10101, 0b01110, 0b11111, 0b01110, 0b10101, 0b00000,
        ],
        '+' => [
            0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000,
        ],
        ',' => [
            0b00000, 0b00000, 0b00000, 0b00000, 0b00100, 0b00100, 0b01000,
        ],
        '-' => [
            0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000,
        ],
        '.' => [
            0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00100, 0b00100,
        ],
        '/' => [
            0b00001, 0b00010, 0b00010, 0b00100, 0b01000, 0b01000, 0b10000,
        ],
        ':' => [
            0b00000, 0b00100, 0b00100, 0b00000, 0b00100, 0b00100, 0b00000,
        ],
        ';' => [
            0b00000, 0b00100, 0b00100, 0b00000, 0b00100, 0b00100, 0b01000,
        ],
        '<' => [
            0b00010, 0b00100, 0b01000, 0b10000, 0b01000, 0b00100, 0b00010,
        ],
        '=' => [
            0b00000, 0b11111, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000,
        ],
        '>' => [
            0b01000, 0b00100, 0b00010, 0b00001, 0b00010, 0b00100, 0b01000,
        ],
        '?' => [
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b00000, 0b00100,
        ],
        '@' => [
            0b01110, 0b10001, 0b10111, 0b10101, 0b10111, 0b10000, 0b01110,
        ],
        '[' => [
            0b01110, 0b01000, 0b01000, 0b01000, 0b01000, 0b01000, 0b01110,
        ],
        '\\' => [
            0b10000, 0b01000, 0b01000, 0b00100, 0b00010, 0b00010, 0b00001,
        ],
        ']' => [
            0b01110, 0b00010, 0b00010, 0b00010, 0b00010, 0b00010, 0b01110,
        ],
        '^' => [
            0b00100, 0b01010, 0b10001, 0b00000, 0b00000, 0b00000, 0b00000,
        ],
        '_' => [
            0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b11111,
        ],
        '`' => [
            0b01000, 0b00100, 0b00010, 0b00000, 0b00000, 0b00000, 0b00000,
        ],
        '{' => [
            0b00010, 0b00100, 0b00100, 0b01000, 0b00100, 0b00100, 0b00010,
        ],
        '|' => [
            0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100,
        ],
        '}' => [
            0b01000, 0b00100, 0b00100, 0b00010, 0b00100, 0b00100, 0b01000,
        ],
        '~' => [
            0b00000, 0b00000, 0b01001, 0b10110, 0b00000, 0b00000, 0b00000,
        ],
        _ => [
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b00000, 0b00100,
        ],
    }
}

fn sample_brush(brush: &Brush, rect: Rect, pt: Point) -> Color {
    match brush {
        Brush::Solid(color) => *color,
        Brush::LinearGradient(gradient) => sample_linear_gradient(gradient, rect, pt),
        Brush::RadialGradient(gradient) => {
            if gradient.stops.is_empty() {
                return Color::TRANSPARENT;
            }
            let nx = if rect.size.width > 0.0 {
                (pt.x - rect.origin.x) / rect.size.width
            } else {
                0.0
            };
            let ny = if rect.size.height > 0.0 {
                (pt.y - rect.origin.y) / rect.size.height
            } else {
                0.0
            };
            let dist = (nx - gradient.center.x).hypot(ny - gradient.center.y);
            let t = if gradient.radius > 0.0 {
                (dist / gradient.radius).clamp(0.0, 1.0)
            } else {
                0.0
            };
            sample_stops(&gradient.stops, t)
        }
    }
}

fn sample_linear_gradient(gradient: &LinearGradient, rect: Rect, pt: Point) -> Color {
    if gradient.stops.is_empty() {
        return Color::TRANSPARENT;
    }
    let nx = if rect.size.width > 0.0 {
        (pt.x - rect.origin.x) / rect.size.width
    } else {
        0.0
    };
    let ny = if rect.size.height > 0.0 {
        (pt.y - rect.origin.y) / rect.size.height
    } else {
        0.0
    };
    let dx = gradient.end.x - gradient.start.x;
    let dy = gradient.end.y - gradient.start.y;
    let len_sq = dx * dx + dy * dy;
    let t = if len_sq > 0.0 {
        (((nx - gradient.start.x) * dx + (ny - gradient.start.y) * dy) / len_sq).clamp(0.0, 1.0)
    } else {
        0.0
    };
    sample_stops(&gradient.stops, t)
}

fn sample_stops(stops: &[crate::GradientStop], t: f32) -> Color {
    if stops.is_empty() {
        return Color::TRANSPARENT;
    }
    if stops.len() == 1 || t <= stops[0].offset {
        return stops[0].color;
    }
    for pair in stops.windows(2) {
        let start = pair[0];
        let end = pair[1];
        if t <= end.offset {
            let span = (end.offset - start.offset).max(f32::EPSILON);
            let local_t = (t - start.offset) / span;
            return start.color.lerp(end.color, local_t);
        }
    }
    stops
        .last()
        .map(|stop| stop.color)
        .unwrap_or(Color::TRANSPARENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GradientStop, PathBuilder};
    use rih_text::{
        FontId, FontMetrics, GlyphId, GlyphRaster, GlyphRun, PositionedGlyph, TextDirection,
        TextLine,
    };

    fn blend_pixel_reference(pixels: &mut [u8], idx: usize, src: Color) {
        if !src.a.is_finite() || src.a <= 0.0 {
            return;
        }
        let sa = src.a.clamp(0.0, 1.0);
        let inv_sa = 1.0 - sa;
        let dr = pixels[idx] as f32 / 255.0;
        let dg = pixels[idx + 1] as f32 / 255.0;
        let db = pixels[idx + 2] as f32 / 255.0;
        let da = pixels[idx + 3] as f32 / 255.0;
        let out_a = sa + da * inv_sa;
        if out_a <= 0.0 {
            return;
        }
        pixels[idx] = finite_channel((src.r * sa + dr * da * inv_sa) / out_a);
        pixels[idx + 1] = finite_channel((src.g * sa + dg * da * inv_sa) / out_a);
        pixels[idx + 2] = finite_channel((src.b * sa + db * da * inv_sa) / out_a);
        pixels[idx + 3] = (out_a.clamp(0.0, 1.0) * 255.0).round() as u8;
    }

    fn rasterize_with_full_layer_surfaces(list: &DisplayList, fb: &mut Framebuffer) {
        let layer_count = list
            .commands()
            .iter()
            .filter(|command| matches!(command, DrawCommand::PushLayer { .. }))
            .count();
        let regions = vec![Some(PixelBounds::full(fb.width, fb.height)); layer_count];
        let mut scratch = RasterScratch::default();
        rasterize_with_regions(list, fb, &mut scratch, &regions);
    }

    fn determinism_scene() -> DisplayList {
        let mut list = DisplayList::new();
        list.push(DrawCommand::FillRect {
            rect: Rect::new(0.0, 0.0, 64.0, 48.0),
            brush: Brush::LinearGradient(crate::LinearGradient {
                start: Point::new(0.0, 0.0),
                end: Point::new(1.0, 1.0),
                stops: vec![
                    GradientStop::new(0.0, Color::from_hex(0x10182A)),
                    GradientStop::new(1.0, Color::from_hex(0x176B78)),
                ],
            }),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        list.push(DrawCommand::FillRect {
            rect: Rect::new(10.0, 8.0, 44.0, 32.0),
            brush: Brush::Solid(Color::from_hex(0x202A3C)),
            radius: BorderRadius::all(5.0),
            border: None,
            shadows: vec![BoxShadow {
                offset_x: 1.0,
                offset_y: 2.0,
                blur_radius: 4.0,
                spread: 0.5,
                color: Color::rgba(0.0, 0.0, 0.0, 0.55),
            }],
            backdrop: None,
        });
        list.push(DrawCommand::PushClip {
            rect: Rect::new(5.0, 5.0, 54.0, 38.0),
            radius: BorderRadius::all(9.0),
        });
        list.push(DrawCommand::PushClip {
            rect: Rect::new(13.0, 11.0, 37.0, 25.0),
            radius: BorderRadius::all(4.0),
        });
        list.push(DrawCommand::FillRect {
            rect: Rect::new(2.0, 16.0, 60.0, 5.0),
            brush: Brush::LinearGradient(crate::LinearGradient {
                start: Point::new(0.0, 0.0),
                end: Point::new(1.0, 0.0),
                stops: vec![
                    GradientStop::new(0.0, Color::from_hex(0x2563EB)),
                    GradientStop::new(1.0, Color::from_hex(0xA855F7)),
                ],
            }),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        list.push(DrawCommand::PopClip);
        list.push(DrawCommand::PopClip);
        list.push(DrawCommand::FillRect {
            rect: Rect::new(25.0, 12.0, 22.0, 20.0),
            brush: Brush::Solid(Color::rgba(1.0, 1.0, 1.0, 0.12)),
            radius: BorderRadius::all(4.0),
            border: None,
            shadows: Vec::new(),
            backdrop: Some(BackdropFilter { blur_radius: 3.5 }),
        });
        list.push(DrawCommand::PushLayer {
            opacity: 0.75,
            transform: Transform2D::translate(1.0, 0.0),
        });
        list.push(DrawCommand::DrawText {
            origin: Point::new(8.0, 30.0),
            text: "RIH 42".to_string(),
            color: Color::WHITE,
            font_size: 7.0,
        });
        list.push(DrawCommand::PopLayer);
        list
    }

    fn render_determinism_scene(list: &DisplayList) -> Vec<u8> {
        let mut framebuffer = Framebuffer::new(64, 48);
        framebuffer.clear(Color::from_hex(0x080C14));
        rasterize(list, &mut framebuffer);
        framebuffer.pixels
    }

    #[test]
    fn mixed_scene_is_byte_identical_with_fresh_and_reused_rasterizers() {
        let scene = determinism_scene();
        let expected = render_determinism_scene(&scene);

        for _ in 0..4 {
            assert_eq!(render_determinism_scene(&scene), expected);
        }

        let mut rasterizer = Rasterizer::new();
        let mut framebuffer = Framebuffer::new(64, 48);
        for _ in 0..6 {
            framebuffer.clear(Color::from_hex(0x080C14));
            rasterizer.rasterize(&scene, &mut framebuffer);
            assert_eq!(framebuffer.pixels, expected);
        }
    }

    #[test]
    fn framebuffer_pixel_access_is_checked_for_bounds_and_storage_length() {
        let framebuffer = Framebuffer::new(1, 1);
        assert_eq!(framebuffer.try_pixel(0, 0), Some([0, 0, 0, 0]));
        assert_eq!(framebuffer.try_pixel(1, 0), None);

        let mut malformed = Framebuffer {
            width: 1,
            height: 1,
            pixels: vec![9, 8],
        };
        assert_eq!(malformed.try_pixel(0, 0), None);
        malformed.blend_pixel(0, 0, Color::WHITE);
        malformed.clear(Color::from_hex(0x123456));
        assert_eq!(malformed.pixels, [0x12, 0x34]);
    }

    #[test]
    fn rasterizer_ignores_malformed_public_framebuffer_storage() {
        let mut framebuffer = Framebuffer {
            width: 4,
            height: 4,
            pixels: vec![17, 29],
        };
        let before = framebuffer.pixels.clone();
        let mut list = DisplayList::new();
        list.push(DrawCommand::FillRect {
            rect: Rect::new(0.0, 0.0, 4.0, 4.0),
            brush: Brush::Solid(Color::WHITE),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: Some(BackdropFilter { blur_radius: 2.0 }),
        });

        rasterize(&list, &mut framebuffer);

        assert_eq!(framebuffer.pixels, before);
    }

    #[test]
    fn framebuffer_try_new_rejects_dimension_overflow_without_allocating() {
        assert_eq!(
            Framebuffer::try_new(u32::MAX, u32::MAX).unwrap_err(),
            FramebufferError::SizeOverflow
        );
    }

    #[test]
    fn framebuffer_try_new_accepts_zero_sized_surfaces() {
        let framebuffer = Framebuffer::try_new(0, 8).unwrap();
        assert_eq!((framebuffer.width, framebuffer.height), (0, 8));
        assert!(framebuffer.pixels.is_empty());
    }

    #[test]
    fn rasterizes_solid_and_clipped_rect() {
        let mut fb = Framebuffer::new(20, 20);
        fb.clear(Color::BLACK);

        let mut list = DisplayList::new();
        list.push(DrawCommand::PushClip {
            rect: Rect::new(0.0, 0.0, 10.0, 20.0),
            radius: BorderRadius::ZERO,
        });
        list.push(DrawCommand::FillRect {
            rect: Rect::new(0.0, 0.0, 20.0, 20.0),
            brush: Brush::Solid(Color::WHITE),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        list.push(DrawCommand::PopClip);

        rasterize(&list, &mut fb);

        assert_eq!(fb.pixel(5, 5), [255, 255, 255, 255]);
        assert_eq!(fb.pixel(15, 5), [0, 0, 0, 255]);
    }

    #[test]
    fn rgba8_premultiplication_matches_the_general_formula() {
        for alpha in 0..=u8::MAX {
            let pixel = [37, 129, 255, alpha];
            let factor = alpha as f32 / 255.0;
            let expected = [
                (pixel[0] as f32 * factor).round() as u8,
                (pixel[1] as f32 * factor).round() as u8,
                (pixel[2] as f32 * factor).round() as u8,
                alpha,
            ];
            assert_eq!(premultiply_rgba8(pixel), expected, "alpha {alpha}");
        }
    }

    #[test]
    fn backdrop_blur_blends_pixels_across_a_color_boundary() {
        let mut fb = Framebuffer::new(20, 10);
        fb.clear(Color::BLACK);

        let mut background = DisplayList::new();
        background.push(DrawCommand::FillRect {
            rect: Rect::new(0.0, 0.0, 10.0, 10.0),
            brush: Brush::Solid(Color::from_hex(0xFF0000)),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        background.push(DrawCommand::FillRect {
            rect: Rect::new(10.0, 0.0, 10.0, 10.0),
            brush: Brush::Solid(Color::from_hex(0x0000FF)),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        rasterize(&background, &mut fb);

        let mut glass = DisplayList::new();
        glass.push(DrawCommand::FillRect {
            rect: Rect::new(8.0, 0.0, 4.0, 10.0),
            brush: Brush::Solid(Color::TRANSPARENT),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: Some(BackdropFilter { blur_radius: 4.0 }),
        });
        rasterize(&glass, &mut fb);

        let blurred = fb.pixel(9, 5);
        assert!(blurred[0] < 255, "red should blend with neighboring blue");
        assert!(blurred[2] > 0, "blue should bleed into the blurred region");
    }

    #[test]
    fn backdrop_blur_matches_small_rgba8_golden() {
        let mut fb = Framebuffer::new(6, 1);
        let mut background = DisplayList::new();
        background.push(DrawCommand::FillRect {
            rect: Rect::new(0.0, 0.0, 3.0, 1.0),
            brush: Brush::Solid(Color::from_hex(0xFF0000)),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        background.push(DrawCommand::FillRect {
            rect: Rect::new(3.0, 0.0, 3.0, 1.0),
            brush: Brush::Solid(Color::from_hex(0x0000FF)),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        rasterize(&background, &mut fb);

        let mut glass = DisplayList::new();
        glass.push(DrawCommand::FillRect {
            rect: Rect::new(0.0, 0.0, 6.0, 1.0),
            brush: Brush::Solid(Color::TRANSPARENT),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: Some(BackdropFilter { blur_radius: 2.0 }),
        });
        rasterize(&glass, &mut fb);

        assert_eq!(
            (0..6).map(|x| fb.pixel(x, 0)).collect::<Vec<_>>(),
            vec![
                [255, 0, 0, 255],
                [204, 0, 51, 255],
                [153, 0, 102, 255],
                [102, 0, 153, 255],
                [51, 0, 204, 255],
                [0, 0, 255, 255],
            ]
        );
    }

    #[test]
    fn reuses_filter_scratch_across_blurs_of_different_sizes() {
        let mut initial = Framebuffer::new(24, 8);
        initial.clear(Color::from_hex(0x202020));
        for x in 0..24 {
            let color = if x < 12 {
                Color::from_hex(0xE11D48)
            } else {
                Color::from_hex(0x2563EB)
            };
            for y in 0..8 {
                initial.blend_pixel(x, y, color);
            }
        }

        let mut combined = DisplayList::new();
        combined.push(DrawCommand::FillRect {
            rect: Rect::new(4.0, 0.0, 16.0, 8.0),
            brush: Brush::Solid(Color::TRANSPARENT),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: Some(BackdropFilter { blur_radius: 4.0 }),
        });
        combined.push(DrawCommand::FillRect {
            rect: Rect::new(10.0, 2.0, 4.0, 4.0),
            brush: Brush::Solid(Color::TRANSPARENT),
            radius: BorderRadius::all(1.0),
            border: None,
            shadows: Vec::new(),
            backdrop: Some(BackdropFilter { blur_radius: 1.5 }),
        });

        let mut rendered_together = initial.clone();
        rasterize(&combined, &mut rendered_together);

        let mut rendered_separately = initial;
        for command in combined.commands() {
            let mut one_filter = DisplayList::new();
            one_filter.push(command.clone());
            rasterize(&one_filter, &mut rendered_separately);
        }
        assert_eq!(rendered_together.pixels, rendered_separately.pixels);
    }

    #[test]
    fn rasterizer_reuses_scratch_across_frames_and_can_clear_it() {
        let make_scene = |layer_x, filter_width, blur_radius| {
            let mut list = DisplayList::new();
            list.push(DrawCommand::FillRect {
                rect: Rect::new(0.0, 0.0, 16.0, 24.0),
                brush: Brush::Solid(Color::from_hex(0xE11D48)),
                radius: BorderRadius::ZERO,
                border: None,
                shadows: Vec::new(),
                backdrop: None,
            });
            list.push(DrawCommand::FillRect {
                rect: Rect::new(16.0, 0.0, 16.0, 24.0),
                brush: Brush::Solid(Color::from_hex(0x2563EB)),
                radius: BorderRadius::ZERO,
                border: None,
                shadows: Vec::new(),
                backdrop: None,
            });
            list.push(DrawCommand::FillRect {
                rect: Rect::new(10.0, 4.0, filter_width, 16.0),
                brush: Brush::Solid(Color::TRANSPARENT),
                radius: BorderRadius::ZERO,
                border: None,
                shadows: Vec::new(),
                backdrop: Some(BackdropFilter { blur_radius }),
            });
            list.push(DrawCommand::PushLayer {
                opacity: 0.5,
                transform: Transform2D::IDENTITY,
            });
            list.push(DrawCommand::FillRect {
                rect: Rect::new(layer_x, 10.0, 4.0, 4.0),
                brush: Brush::Solid(Color::from_hex(0x22C55E)),
                radius: BorderRadius::ZERO,
                border: None,
                shadows: Vec::new(),
                backdrop: None,
            });
            list.push(DrawCommand::PopLayer);
            list
        };
        let first_scene = make_scene(2.0, 16.0, 4.0);
        let second_scene = make_scene(26.0, 8.0, 2.0);
        let mut rasterizer = Rasterizer::new();
        let mut actual = Framebuffer::new(32, 24);
        actual.clear(Color::BLACK);
        rasterizer.rasterize(&first_scene, &mut actual);

        assert_eq!(rasterizer.scratch.recycled_layers.len(), 1);
        assert!(!rasterizer.scratch.horizontal_blur.is_empty());
        assert!(!rasterizer.scratch.blurred.is_empty());
        let layer_pixels = rasterizer.scratch.recycled_layers[0].pixels.as_ptr();
        let horizontal_blur = rasterizer.scratch.horizontal_blur.as_ptr();
        let blurred = rasterizer.scratch.blurred.as_ptr();

        actual.clear(Color::BLACK);
        rasterizer.rasterize(&second_scene, &mut actual);
        assert_eq!(rasterizer.scratch.recycled_layers.len(), 1);
        assert_eq!(
            rasterizer.scratch.recycled_layers[0].pixels.as_ptr(),
            layer_pixels
        );
        assert_eq!(rasterizer.scratch.horizontal_blur.as_ptr(), horizontal_blur);
        assert_eq!(rasterizer.scratch.blurred.as_ptr(), blurred);

        let mut expected = Framebuffer::new(32, 24);
        expected.clear(Color::BLACK);
        rasterize(&second_scene, &mut expected);
        assert_eq!(actual.pixels, expected.pixels);

        rasterizer.clear_cache();
        assert!(rasterizer.scratch.recycled_layers.is_empty());
        assert_eq!(rasterizer.scratch.horizontal_blur.capacity(), 0);
        assert_eq!(rasterizer.scratch.blurred.capacity(), 0);
    }

    #[test]
    fn layer_scratch_cache_obeys_its_buffer_count_limit() {
        let mut scratch = RasterScratch::default();
        for width in 1..=(MAX_RETAINED_LAYER_BUFFERS as u32 + 2) {
            scratch.recycle_layer_buffer(Framebuffer::new(width, 1));
        }
        assert_eq!(scratch.recycled_layers.len(), MAX_RETAINED_LAYER_BUFFERS);
        let retained_bytes = scratch
            .recycled_layers
            .iter()
            .map(|buffer| buffer.pixels.len())
            .sum::<usize>();
        assert!(retained_bytes <= MAX_RETAINED_LAYER_BYTES);
    }

    #[test]
    fn layer_scratch_cache_obeys_its_byte_limit() {
        let mut scratch = RasterScratch::default();
        let buffer_width = 2_u32 * 1024 * 1024;
        for _ in 0..5 {
            scratch.recycle_layer_buffer(Framebuffer::new(buffer_width, 1));
        }
        assert_eq!(scratch.recycled_layers.len(), 4);
        let retained_bytes = scratch
            .recycled_layers
            .iter()
            .map(|buffer| buffer.pixels.len())
            .sum::<usize>();
        assert_eq!(retained_bytes, MAX_RETAINED_LAYER_BYTES);
    }

    #[test]
    fn opacity_layers_lazily_allocate_and_reuse_cleared_buffers() {
        let mut fb = Framebuffer::new(12, 5);
        fb.clear(Color::BLACK);
        let mut scratch = RasterScratch::default();

        let mut empty = DisplayList::new();
        empty.push(DrawCommand::PushLayer {
            opacity: 0.5,
            transform: Transform2D::IDENTITY,
        });
        empty.push(DrawCommand::PopLayer);
        empty.push(DrawCommand::PushLayer {
            opacity: 0.0,
            transform: Transform2D::IDENTITY,
        });
        empty.push(DrawCommand::FillRect {
            rect: Rect::new(0.0, 0.0, 12.0, 5.0),
            brush: Brush::Solid(Color::from_hex(0x00FF00)),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: Some(BackdropFilter { blur_radius: 8.0 }),
        });
        empty.push(DrawCommand::PopLayer);
        empty.push(DrawCommand::PushLayer {
            opacity: 0.5,
            transform: Transform2D::IDENTITY,
        });
        empty.push(DrawCommand::FillRect {
            rect: Rect::new(-20.0, -20.0, 4.0, 4.0),
            brush: Brush::Solid(Color::from_hex(0xFF0000)),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        empty.push(DrawCommand::PopLayer);
        rasterize_with_scratch(&empty, &mut fb, &mut scratch);
        assert!(scratch.recycled_layers.is_empty());
        assert_eq!(fb.pixel(0, 0), Color::BLACK.to_rgba8());

        let mut list = DisplayList::new();
        list.push(DrawCommand::PushLayer {
            opacity: 0.5,
            transform: Transform2D::IDENTITY,
        });
        list.push(DrawCommand::FillRect {
            rect: Rect::new(1.0, 1.0, 2.0, 2.0),
            brush: Brush::Solid(Color::from_hex(0xFF0000)),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        list.push(DrawCommand::PopLayer);
        list.push(DrawCommand::PushLayer {
            opacity: 0.5,
            transform: Transform2D::IDENTITY,
        });
        list.push(DrawCommand::FillRect {
            rect: Rect::new(6.0, 1.0, 2.0, 2.0),
            brush: Brush::Solid(Color::from_hex(0x0000FF)),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        list.push(DrawCommand::PopLayer);
        list.push(DrawCommand::PushLayer {
            opacity: 0.0,
            transform: Transform2D::IDENTITY,
        });
        list.push(DrawCommand::FillRect {
            rect: Rect::new(0.0, 0.0, 12.0, 5.0),
            brush: Brush::Solid(Color::from_hex(0x00FF00)),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: Some(BackdropFilter { blur_radius: 8.0 }),
        });
        list.push(DrawCommand::PopLayer);
        rasterize_with_scratch(&list, &mut fb, &mut scratch);

        assert_eq!(scratch.recycled_layers.len(), 1);
        assert_eq!(fb.pixel(1, 1), [128, 0, 0, 255]);
        assert_eq!(fb.pixel(6, 1), [0, 0, 128, 255]);
        assert_eq!(fb.pixel(0, 0), Color::BLACK.to_rgba8());
    }

    #[test]
    fn rounded_clip_masks_its_corners() {
        let mut fb = Framebuffer::new(20, 20);
        fb.clear(Color::BLACK);

        let mut list = DisplayList::new();
        list.push(DrawCommand::PushClip {
            rect: Rect::new(4.0, 4.0, 12.0, 12.0),
            radius: BorderRadius::all(6.0),
        });
        list.push(DrawCommand::FillRect {
            rect: Rect::new(0.0, 0.0, 20.0, 20.0),
            brush: Brush::Solid(Color::WHITE),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        list.push(DrawCommand::PopClip);
        rasterize(&list, &mut fb);

        assert_eq!(fb.pixel(4, 4), Color::BLACK.to_rgba8());
        assert_eq!(fb.pixel(10, 10), Color::WHITE.to_rgba8());
    }

    #[test]
    fn rasterizes_linear_gradient() {
        let mut fb = Framebuffer::new(10, 2);
        fb.clear(Color::BLACK);

        let mut list = DisplayList::new();
        list.push(DrawCommand::FillRect {
            rect: Rect::new(0.0, 0.0, 10.0, 2.0),
            brush: Brush::LinearGradient(LinearGradient {
                start: Point::new(0.0, 0.0),
                end: Point::new(1.0, 0.0),
                stops: vec![
                    GradientStop::new(0.0, Color::BLACK),
                    GradientStop::new(1.0, Color::WHITE),
                ],
            }),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });

        rasterize(&list, &mut fb);

        let left = fb.pixel(0, 0)[0];
        let mid = fb.pixel(5, 0)[0];
        let right = fb.pixel(9, 0)[0];
        assert!(left < mid && mid < right);
    }

    #[test]
    fn rasterizes_radial_gradient_rgba8_golden() {
        let mut fb = Framebuffer::new(5, 5);
        let mut list = DisplayList::new();
        list.push(DrawCommand::FillRect {
            rect: Rect::new(0.0, 0.0, 5.0, 5.0),
            brush: Brush::RadialGradient(crate::RadialGradient {
                center: Point::new(0.5, 0.5),
                radius: 0.5,
                stops: vec![
                    GradientStop::new(0.0, Color::BLACK),
                    GradientStop::new(1.0, Color::WHITE),
                ],
            }),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        rasterize(&list, &mut fb);

        let expected = [
            [255, 228, 204, 228, 255],
            [228, 144, 102, 144, 228],
            [204, 102, 0, 102, 204],
            [228, 144, 102, 144, 228],
            [255, 228, 204, 228, 255],
        ];
        for (y, row) in expected.iter().enumerate() {
            for (x, intensity) in row.iter().enumerate() {
                assert_eq!(
                    fb.pixel(x as u32, y as u32),
                    [*intensity, *intensity, *intensity, 255],
                    "radial gradient pixel ({x}, {y})"
                );
            }
        }
    }

    #[test]
    fn non_finite_and_degenerate_commands_do_not_paint_or_panic() {
        let mut fb = Framebuffer::new(8, 8);
        fb.clear(Color::BLACK);
        let mut list = DisplayList::new();
        for rect in [
            Rect::new(1.0, 1.0, 0.0, 4.0),
            Rect::new(1.0, 1.0, 4.0, -1.0),
            Rect::new(f32::NAN, 1.0, 4.0, 4.0),
            Rect::new(1.0, 1.0, f32::INFINITY, 4.0),
        ] {
            list.push(DrawCommand::FillRect {
                rect,
                brush: Brush::Solid(Color::WHITE),
                radius: BorderRadius::ZERO,
                border: None,
                shadows: Vec::new(),
                backdrop: None,
            });
        }
        list.push(DrawCommand::PushClip {
            rect: Rect::new(1.0, f32::NAN, 4.0, 4.0),
            radius: BorderRadius::all(2.0),
        });
        list.push(DrawCommand::FillRect {
            rect: Rect::new(0.0, 0.0, 8.0, 8.0),
            brush: Brush::Solid(Color::WHITE),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        list.push(DrawCommand::PopClip);
        list.push(DrawCommand::FillRect {
            rect: Rect::new(1.0, 1.0, 6.0, 6.0),
            brush: Brush::Solid(Color::TRANSPARENT),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: vec![BoxShadow {
                offset_x: 0.0,
                offset_y: 0.0,
                blur_radius: f32::NAN,
                spread: 0.0,
                color: Color::WHITE,
            }],
            backdrop: Some(BackdropFilter {
                blur_radius: f32::INFINITY,
            }),
        });
        list.push(DrawCommand::PushLayer {
            opacity: 0.5,
            transform: Transform2D::scale(0.0, 0.0),
        });
        list.push(DrawCommand::FillRect {
            rect: Rect::new(1.0, 1.0, 6.0, 6.0),
            brush: Brush::Solid(Color::WHITE),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        list.push(DrawCommand::PopLayer);

        rasterize(&list, &mut fb);
        let (pixels, remainder) = fb.pixels.as_chunks::<4>();
        assert!(remainder.is_empty());
        assert!(pixels.iter().all(|pixel| *pixel == [0, 0, 0, 255]));

        let mut empty = Framebuffer::new(0, 8);
        rasterize(&list, &mut empty);
        assert!(empty.pixels.is_empty());
    }

    #[test]
    fn fills_and_strokes_vector_paths() {
        let mut fb = Framebuffer::new(24, 24);
        fb.clear(Color::BLACK);

        let mut triangle = PathBuilder::new();
        triangle
            .move_to(2.0, 2.0)
            .line_to(22.0, 2.0)
            .line_to(12.0, 22.0)
            .close();
        let triangle = triangle.build();

        let mut fill = DisplayList::new();
        fill.push(DrawCommand::FillPath {
            path: triangle.clone(),
            brush: Brush::Solid(Color::from_hex(0xE11D48)),
        });
        rasterize(&fill, &mut fb);
        assert_eq!(fb.pixel(12, 8), Color::from_hex(0xE11D48).to_rgba8());
        assert_eq!(fb.pixel(1, 20), Color::BLACK.to_rgba8());

        let mut stroke = DisplayList::new();
        stroke.push(DrawCommand::StrokePath {
            path: triangle,
            color: Color::WHITE,
            width: 2.0,
        });
        rasterize(&stroke, &mut fb);
        assert_eq!(fb.pixel(12, 2), Color::WHITE.to_rgba8());
    }

    #[test]
    fn stroke_segment_culling_matches_point_sampled_reference() {
        let mut builder = PathBuilder::new();
        builder
            .move_to(4.25, 8.5)
            .cubic_to(12.0, 0.0, 20.0, 18.0, 29.0, 6.0)
            .quad_to(38.0, 14.0, 30.0, 24.0)
            .line_to(5.0, 27.0)
            .close()
            .move_to(33.0, 7.0)
            .arc(42.0, 15.0, 9.0, -1.2, 4.5)
            .line_to(35.0, 22.0);
        let path = builder.build();
        let clip = ClipState::new(Rect::new(0.0, 0.0, 56.0, 48.0)).push(
            Rect::new(2.3, 3.1, 49.2, 42.0),
            BorderRadius {
                top_left: 3.0,
                top_right: 5.0,
                bottom_right: 2.0,
                bottom_left: 4.0,
            },
            Transform2D::IDENTITY,
        );
        let cases = [
            (0.75, Transform2D::IDENTITY),
            (2.5, Transform2D::translate(0.35, 0.6)),
            (
                4.0,
                Transform2D {
                    m: [0.95, 0.15, -0.1, 1.05, 1.25, -0.4],
                },
            ),
        ];
        let color = Color::rgba(0.9, 0.2, 0.6, 0.75);
        let local_contours = flatten_path(&path);

        for (width, transform) in cases {
            let contours = transform_contours(&local_contours, transform).unwrap();
            let screen_width = width * transform_scale(transform).unwrap();
            let mut actual = Framebuffer::new(56, 48);
            let mut expected = Framebuffer::new(56, 48);
            actual.clear(Color::rgba(0.08, 0.12, 0.18, 0.7));
            expected.clear(Color::rgba(0.08, 0.12, 0.18, 0.7));
            stroke_path(
                &mut RasterTarget::full(&mut actual),
                &path,
                color,
                width,
                transform,
                &clip,
            );
            stroke_path_point_sampled(
                &mut RasterTarget::full(&mut expected),
                &contours,
                color,
                screen_width,
                &clip,
            );
            assert_eq!(
                actual.pixels, expected.pixels,
                "stroke mismatch at width {width}"
            );
        }
    }

    #[test]
    fn scanline_fill_matches_point_sampled_reference() {
        let mut builder = PathBuilder::new();
        builder
            .move_to(1.5, 2.25)
            .cubic_to(8.0, -1.0, 18.0, 3.0, 23.5, 5.0)
            .line_to(21.0, 18.5)
            .quad_to(11.0, 15.0, 2.0, 19.0)
            .close()
            .move_to(7.0, 6.0)
            .line_to(16.0, 6.5)
            .line_to(13.5, 12.0)
            .line_to(7.0, 11.0)
            .close()
            .move_to(24.0, 2.0)
            .line_to(27.0, 10.0)
            .line_to(23.5, 16.5);
        let path = builder.build();
        let brush = Brush::LinearGradient(LinearGradient {
            start: Point::new(0.0, 0.0),
            end: Point::new(1.0, 1.0),
            stops: vec![
                GradientStop::new(0.0, Color::rgba(0.95, 0.1, 0.2, 0.85)),
                GradientStop::new(1.0, Color::rgba(0.1, 0.3, 0.95, 0.65)),
            ],
        });
        let transform = Transform2D::translate(0.35, 0.6);
        let local_contours = flatten_path(&path);
        let local_bounds = contours_bounds(&local_contours).unwrap();
        let contours = transform_contours(&local_contours, transform).unwrap();
        let bounds = contours_bounds(&contours).unwrap();
        let inverse = inverse_transform(transform).unwrap();
        let clip = ClipState::new(Rect::new(0.0, 0.0, 30.0, 22.0)).push(
            Rect::new(2.2, 1.7, 24.0, 18.0),
            BorderRadius {
                top_left: 2.5,
                top_right: 4.0,
                bottom_right: 3.0,
                bottom_left: 1.5,
            },
            Transform2D::IDENTITY,
        );

        let mut actual = Framebuffer::new(30, 22);
        let mut expected = Framebuffer::new(30, 22);
        actual.clear(Color::rgba(0.08, 0.12, 0.18, 0.7));
        expected.clear(Color::rgba(0.08, 0.12, 0.18, 0.7));
        fill_path(
            &mut RasterTarget::full(&mut actual),
            &path,
            &brush,
            transform,
            &clip,
        );
        {
            let mut target = RasterTarget::full(&mut expected);
            let (x0, y0, x1, y1) = pixel_range(&target, bounds, clip.bounds).unwrap();
            fill_path_point_sampled(
                &mut target,
                &contours,
                &brush,
                local_bounds,
                inverse,
                PixelBounds { x0, y0, x1, y1 },
                &clip,
            );
        }
        assert_eq!(actual.pixels, expected.pixels);
    }

    #[test]
    fn scanline_crossings_match_even_odd_point_queries() {
        let mut builder = PathBuilder::new();
        builder
            .move_to(1.0, 1.0)
            .line_to(14.0, 2.0)
            .line_to(12.0, 14.0)
            .line_to(2.0, 12.0)
            .close()
            .move_to(5.0, 4.0)
            .line_to(10.0, 4.0)
            .line_to(10.0, 9.0)
            .line_to(5.0, 9.0)
            .close()
            .move_to(17.0, 1.0)
            .quad_to(22.0, 8.0, 17.0, 15.0)
            .line_to(15.0, 8.0);
        let contours = flatten_path(&builder.build());
        let mut intersections = Vec::new();

        for row in 0..16 {
            for sy in PATH_AA_SAMPLES {
                let y = row as f32 + sy;
                scanline_intersections(y, &contours, &mut intersections);
                intersections.sort_unstable_by(f32::total_cmp);
                for column in 0..24 {
                    for sx in PATH_AA_SAMPLES {
                        let x = column as f32 + sx;
                        let left_count = intersections.partition_point(|crossing| *crossing <= x);
                        let scanline_inside = !(intersections.len() - left_count).is_multiple_of(2);
                        assert_eq!(
                            scanline_inside,
                            point_in_path(Point::new(x, y), &contours),
                            "even-odd fill mismatch at ({x}, {y})"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn opaque_destination_blend_matches_general_formula() {
        let opacities = [0.0, 0.33, 0.78, 1.0];
        for source_alpha_byte in 0..=u8::MAX {
            let source_color = Color::rgba(
                (source_alpha_byte.wrapping_mul(11)) as f32 / 255.0,
                (source_alpha_byte.wrapping_mul(17)) as f32 / 255.0,
                (source_alpha_byte.wrapping_mul(31)) as f32 / 255.0,
                0.0,
            );
            for opacity in opacities {
                let mut src = source_color;
                src.a = source_alpha_byte as f32 / 255.0 * opacity;
                let destination = [
                    source_alpha_byte,
                    u8::MAX - source_alpha_byte,
                    source_alpha_byte.wrapping_mul(37),
                    u8::MAX,
                ];
                let mut actual = destination;
                let mut expected = destination;
                blend_pixel_at(&mut actual, 0, src);
                blend_pixel_reference(&mut expected, 0, src);
                assert_eq!(
                    actual, expected,
                    "source alpha {src:?}, group opacity {opacity}"
                );
            }
        }

        for alpha in [0.000_001, 0.1, 0.5, 0.999, 1.1, f32::NAN, f32::INFINITY] {
            let src = Color::rgba(0.3, 0.7, 0.2, alpha);
            let mut actual = [12, 137, 244, u8::MAX];
            let mut expected = actual;
            blend_pixel_at(&mut actual, 0, src);
            blend_pixel_reference(&mut expected, 0, src);
            assert_eq!(actual, expected, "source alpha {alpha}");
        }
    }

    #[test]
    fn row_composite_matches_pixelwise_reference_for_cropped_targets() {
        let mut source = Framebuffer::new(4, 3);
        let alphas = [0, 1, 32, 64, 96, 128, 160, 192, 224, 255, 127, 31];
        let (pixels, _) = source.pixels.as_chunks_mut::<4>();
        for (index, pixel) in pixels.iter_mut().enumerate() {
            pixel[0] = (index * 37 + 17) as u8;
            pixel[1] = (index * 53 + 29) as u8;
            pixel[2] = (index * 71 + 43) as u8;
            pixel[3] = alphas[index];
        }

        let source_region = PixelBounds {
            x0: 2,
            y0: 1,
            x1: 6,
            y1: 4,
        };
        let target_region = PixelBounds {
            x0: 4,
            y0: 2,
            x1: 7,
            y1: 5,
        };
        let mut actual = Framebuffer::new(8, 6);
        for y in 0..actual.height {
            for x in 0..actual.width {
                actual.blend_pixel(
                    x,
                    y,
                    Color::rgba(
                        x as f32 / 10.0,
                        y as f32 / 8.0,
                        (x + y) as f32 / 14.0,
                        0.35 + (x + y) as f32 / 40.0,
                    ),
                );
            }
        }
        let mut expected = actual.clone();
        let mut target = RasterTarget::cropped(&mut actual, target_region, 8, 6);
        composite_layer(&source, source_region, &mut target, 0.63);

        let (source_pixels, _) = source.pixels.as_chunks::<4>();
        let mut reference_target = RasterTarget::cropped(&mut expected, target_region, 8, 6);
        for (index, pixel) in source_pixels.iter().enumerate() {
            if pixel[3] == 0 {
                continue;
            }
            let x = index as u32 % source.width + source_region.x0;
            let y = index as u32 / source.width + source_region.y0;
            let color = Color::rgba(
                pixel[0] as f32 / 255.0,
                pixel[1] as f32 / 255.0,
                pixel[2] as f32 / 255.0,
                pixel[3] as f32 / 255.0 * 0.63,
            );
            reference_target.blend_pixel(x, y, color);
        }
        assert_eq!(actual.pixels, expected.pixels);
    }

    #[test]
    fn layers_apply_group_opacity_and_affine_transforms() {
        let mut fb = Framebuffer::new(32, 24);
        fb.clear(Color::BLACK);

        let mut list = DisplayList::new();
        list.push(DrawCommand::PushLayer {
            opacity: 0.5,
            transform: Transform2D::translate(5.0, 4.0),
        });
        for _ in 0..2 {
            list.push(DrawCommand::FillRect {
                rect: Rect::new(1.0, 1.0, 8.0, 8.0),
                brush: Brush::Solid(Color::from_hex(0xFF0000)),
                radius: BorderRadius::ZERO,
                border: None,
                shadows: Vec::new(),
                backdrop: None,
            });
        }
        list.push(DrawCommand::PopLayer);
        rasterize(&list, &mut fb);

        // The two opaque commands were composited together first, then opacity was applied once.
        assert_eq!(fb.pixel(6, 5), [128, 0, 0, 255]);
        assert_eq!(fb.pixel(1, 1), Color::BLACK.to_rgba8());
    }

    #[test]
    fn cropped_layers_match_full_viewport_reference() {
        let mut path = PathBuilder::new();
        path.move_to(4.0, 4.0)
            .line_to(11.0, 4.0)
            .line_to(7.0, 10.0)
            .close();
        let path = path.build();

        let mut list = DisplayList::new();
        list.push(DrawCommand::PushClip {
            rect: Rect::new(6.0, 5.0, 18.0, 16.0),
            radius: BorderRadius::all(4.0),
        });
        list.push(DrawCommand::PushLayer {
            opacity: 0.6,
            transform: Transform2D::translate(3.0, 2.0),
        });
        list.push(DrawCommand::FillRect {
            rect: Rect::new(2.0, 2.0, 8.0, 6.0),
            brush: Brush::Solid(Color::from_hex(0xE11D48)),
            radius: BorderRadius::all(2.0),
            border: Some(crate::Border {
                width: 1.0,
                color: Color::WHITE,
            }),
            shadows: vec![BoxShadow {
                offset_x: 1.0,
                offset_y: 1.0,
                blur_radius: 2.0,
                spread: 1.0,
                color: Color::from_hex(0x000000),
            }],
            backdrop: None,
        });
        list.push(DrawCommand::PushLayer {
            opacity: 0.7,
            transform: Transform2D {
                m: [1.25, 0.15, 0.1, 1.1, 0.0, 0.0],
            },
        });
        list.push(DrawCommand::FillRect {
            rect: Rect::new(4.0, 4.0, 7.0, 5.0),
            brush: Brush::Solid(Color::from_hex(0x16A34A)),
            radius: BorderRadius::all(1.5),
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        list.push(DrawCommand::FillRect {
            rect: Rect::new(6.0, 4.0, 6.0, 5.0),
            brush: Brush::Solid(Color::TRANSPARENT),
            radius: BorderRadius::all(1.0),
            border: None,
            shadows: Vec::new(),
            backdrop: Some(BackdropFilter { blur_radius: 3.0 }),
        });
        list.push(DrawCommand::FillPath {
            path: path.clone(),
            brush: Brush::Solid(Color::from_hex(0xFACC15)),
        });
        list.push(DrawCommand::StrokePath {
            path,
            color: Color::WHITE,
            width: 1.5,
        });
        list.push(DrawCommand::DrawText {
            origin: Point::new(12.0, 5.0),
            text: "Hi\nA".to_string(),
            color: Color::WHITE,
            font_size: 5.0,
        });
        list.push(DrawCommand::PopLayer);
        list.push(DrawCommand::PopClip);
        list.push(DrawCommand::FillRect {
            rect: Rect::new(28.0, 2.0, 8.0, 7.0),
            brush: Brush::Solid(Color::from_hex(0x2563EB)),
            radius: BorderRadius::all(2.0),
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        list.push(DrawCommand::PopLayer);
        list.push(DrawCommand::PushLayer {
            opacity: 0.5,
            transform: Transform2D::translate(-2.0, 0.0),
        });
        list.push(DrawCommand::FillRect {
            rect: Rect::new(0.0, 26.0, 7.0, 8.0),
            brush: Brush::Solid(Color::from_hex(0xF97316)),
            radius: BorderRadius::all(2.0),
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        list.push(DrawCommand::FillRect {
            rect: Rect::new(0.0, 26.0, 7.0, 8.0),
            brush: Brush::Solid(Color::TRANSPARENT),
            radius: BorderRadius::all(2.0),
            border: None,
            shadows: Vec::new(),
            backdrop: Some(BackdropFilter { blur_radius: 2.0 }),
        });
        list.push(DrawCommand::PopLayer);

        let layer_regions = analyze_layer_regions(&list, 48, 36);
        assert_eq!(layer_regions.len(), 3);
        assert!(layer_regions.iter().all(Option::is_some));
        assert!(layer_regions
            .iter()
            .flatten()
            .all(|region| { region.width() < 48 && region.height() < 36 }));

        let mut cropped = Framebuffer::new(48, 36);
        cropped.clear(Color::from_hex(0x202020));
        let mut full_viewport = cropped.clone();
        let mut scratch = RasterScratch::default();
        rasterize_with_scratch(&list, &mut cropped, &mut scratch);
        rasterize_with_full_layer_surfaces(&list, &mut full_viewport);
        assert_eq!(cropped.pixels, full_viewport.pixels);
        assert!(!scratch.recycled_layers.is_empty());
        assert!(scratch
            .recycled_layers
            .iter()
            .all(|buffer| buffer.width < 48 && buffer.height < 36));
        let cropped_bytes = scratch
            .recycled_layers
            .iter()
            .map(|buffer| buffer.pixels.len())
            .sum::<usize>();
        let full_surface_bytes = 3 * 48 * 36 * 4;
        assert!(cropped_bytes < full_surface_bytes);
    }

    #[test]
    fn nested_transformed_rounded_clips_with_effects_match_full_surfaces() {
        let mut list = DisplayList::new();
        list.push(DrawCommand::PushLayer {
            opacity: 0.7,
            transform: Transform2D::translate(2.0, 1.0),
        });
        list.push(DrawCommand::PushClip {
            rect: Rect::new(1.0, 1.0, 20.0, 18.0),
            radius: BorderRadius {
                top_left: 4.0,
                top_right: 3.0,
                bottom_right: 5.0,
                bottom_left: 2.0,
            },
        });
        list.push(DrawCommand::PushLayer {
            opacity: 0.5,
            transform: Transform2D::translate(3.0, 2.0),
        });
        list.push(DrawCommand::PushClip {
            rect: Rect::new(1.0, 1.0, 12.0, 10.0),
            radius: BorderRadius::all(3.0),
        });
        list.push(DrawCommand::FillRect {
            rect: Rect::new(2.0, 2.0, 8.0, 6.0),
            brush: Brush::Solid(Color::from_hex(0xF97316)),
            radius: BorderRadius::all(1.5),
            border: Some(crate::Border {
                width: 0.5,
                color: Color::WHITE,
            }),
            shadows: vec![BoxShadow {
                offset_x: 1.0,
                offset_y: 1.0,
                blur_radius: 2.0,
                spread: 1.0,
                color: Color::from_hex(0x22C55E),
            }],
            backdrop: Some(BackdropFilter { blur_radius: 3.0 }),
        });
        list.push(DrawCommand::PopClip);
        list.push(DrawCommand::PopLayer);
        list.push(DrawCommand::PopClip);
        list.push(DrawCommand::PopLayer);

        let mut cropped = Framebuffer::new(32, 24);
        cropped.clear(Color::BLACK);
        let mut full_surfaces = cropped.clone();
        let mut scratch = RasterScratch::default();
        rasterize_with_scratch(&list, &mut cropped, &mut scratch);
        rasterize_with_full_layer_surfaces(&list, &mut full_surfaces);
        assert_eq!(cropped.pixels, full_surfaces.pixels);
        assert_eq!(cropped.pixel(0, 0), Color::BLACK.to_rgba8());
        assert!(cropped.pixel(10, 8)[0] > 0);
        assert!(
            cropped.pixel(6, 9)[1] > 0,
            "clipped shadow should remain visible"
        );
    }

    #[test]
    fn nested_layer_transforms_compose_for_paths_and_text() {
        let mut fb = Framebuffer::new(32, 24);
        fb.clear(Color::BLACK);

        let mut path = PathBuilder::new();
        path.move_to(1.0, 1.0)
            .line_to(4.0, 1.0)
            .line_to(1.0, 4.0)
            .close();

        let mut list = DisplayList::new();
        list.push(DrawCommand::PushLayer {
            opacity: 1.0,
            transform: Transform2D::translate(5.0, 4.0),
        });
        list.push(DrawCommand::PushLayer {
            opacity: 1.0,
            transform: Transform2D::scale(2.0, 2.0),
        });
        list.push(DrawCommand::FillPath {
            path: path.build(),
            brush: Brush::Solid(Color::from_hex(0x00FF00)),
        });
        list.push(DrawCommand::DrawText {
            origin: Point::new(1.0, 1.0),
            text: "I".to_string(),
            color: Color::WHITE,
            font_size: 7.0,
        });
        list.push(DrawCommand::PopLayer);
        list.push(DrawCommand::PopLayer);
        rasterize(&list, &mut fb);

        assert_eq!(fb.pixel(8, 6), Color::from_hex(0x00FF00).to_rgba8());
        assert_eq!(fb.pixel(10, 6), Color::WHITE.to_rgba8());
        assert_eq!(fb.pixel(1, 1), Color::BLACK.to_rgba8());
    }

    #[test]
    fn rasterizes_soft_box_shadow() {
        let mut fb = Framebuffer::new(20, 20);
        fb.clear(Color::BLACK);

        let mut list = DisplayList::new();
        list.push(DrawCommand::FillRect {
            rect: Rect::new(8.0, 8.0, 4.0, 4.0),
            brush: Brush::Solid(Color::TRANSPARENT),
            radius: BorderRadius::all(1.0),
            border: None,
            shadows: vec![BoxShadow {
                offset_x: 0.0,
                offset_y: 0.0,
                blur_radius: 4.0,
                spread: 0.0,
                color: Color::from_hex(0xFF0000),
            }],
            backdrop: None,
        });
        rasterize(&list, &mut fb);

        assert_eq!(
            fb.pixel(7, 9),
            [247, 0, 0, 255],
            "soft shadow should retain its RGBA8 coverage"
        );
        assert_eq!(fb.pixel(0, 0), Color::BLACK.to_rgba8());
    }

    #[test]
    fn rounded_border_follows_corner_radius() {
        let mut fb = Framebuffer::new(16, 16);
        fb.clear(Color::BLACK);

        let mut list = DisplayList::new();
        list.push(DrawCommand::FillRect {
            rect: Rect::new(2.0, 2.0, 12.0, 12.0),
            brush: Brush::Solid(Color::from_hex(0x0000FF)),
            radius: BorderRadius::all(4.0),
            border: Some(crate::Border {
                width: 2.0,
                color: Color::from_hex(0x00FF00),
            }),
            shadows: Vec::new(),
            backdrop: None,
        });
        rasterize(&list, &mut fb);

        assert_eq!(fb.pixel(2, 7), Color::from_hex(0x00FF00).to_rgba8());
        assert_eq!(fb.pixel(7, 7), Color::from_hex(0x0000FF).to_rgba8());
        assert_eq!(fb.pixel(2, 2), Color::BLACK.to_rgba8());
    }

    #[test]
    fn flattens_quadratic_cubic_and_arc_segments() {
        let mut builder = PathBuilder::new();
        builder
            .move_to(2.0, 20.0)
            .quad_to(10.0, 0.0, 18.0, 20.0)
            .cubic_to(20.0, 12.0, 22.0, 12.0, 24.0, 20.0)
            .arc(16.0, 20.0, 8.0, 0.0, core::f32::consts::PI);
        let path = builder.build();
        let contours = flatten_path(&path);
        assert!(contours[0].points.len() > 10);
        assert!(contours_bounds(&contours).is_some());
    }

    #[test]
    fn shaped_text_uses_layout_lines_with_deterministic_fallback_pixels() {
        let source = "A\nB";
        let layout = TextLayout {
            size: rih_core::Size::new(6.0, 18.0),
            metrics: FontMetrics {
                ascent: 7.0,
                descent: 2.0,
                line_gap: 0.0,
            },
            lines: vec![
                TextLine {
                    source_range: 0..2,
                    baseline: 7.0,
                    advance: 6.0,
                    runs: Vec::new(),
                },
                TextLine {
                    source_range: 2..3,
                    baseline: 16.0,
                    advance: 6.0,
                    runs: Vec::new(),
                },
            ],
        };

        let mut shaped_fb = Framebuffer::new(24, 24);
        let mut fallback_fb = Framebuffer::new(24, 24);
        let mut shaped_list = DisplayList::new();
        shaped_list.push(DrawCommand::DrawTextLayout {
            origin: Point::new(2.0, 3.0),
            text: source.to_string(),
            layout,
            color: Color::WHITE,
            fallback_font_size: 7.0,
        });
        let mut fallback_list = DisplayList::new();
        fallback_list.push(DrawCommand::DrawText {
            origin: Point::new(2.0, 3.0),
            text: source.to_string(),
            color: Color::WHITE,
            font_size: 7.0,
        });

        rasterize(&shaped_list, &mut shaped_fb);
        rasterize(&fallback_list, &mut fallback_fb);

        assert_eq!(shaped_fb.pixels, fallback_fb.pixels);
    }

    #[test]
    fn shaped_text_rasterizes_positioned_glyph_coverage_masks() {
        let source = "x";
        let layout = TextLayout {
            size: rih_core::Size::new(2.0, 5.0),
            metrics: FontMetrics {
                ascent: 4.0,
                descent: 1.0,
                line_gap: 0.0,
            },
            lines: vec![TextLine {
                source_range: 0..1,
                baseline: 4.0,
                advance: 2.0,
                runs: vec![GlyphRun {
                    font: FontId(1),
                    direction: TextDirection::LeftToRight,
                    source_range: 0..1,
                    glyphs: vec![PositionedGlyph {
                        id: GlyphId(1),
                        cluster: 0,
                        origin: Point::ZERO,
                        advance: Point::new(2.0, 0.0),
                        raster: Some(GlyphRaster {
                            width: 2,
                            height: 1,
                            offset: Point::new(0.0, 0.0),
                            coverage: vec![255, 128],
                        }),
                    }],
                }],
            }],
        };
        let mut fb = Framebuffer::new(8, 8);
        let mut list = DisplayList::new();
        list.push(DrawCommand::DrawTextLayout {
            origin: Point::new(2.0, 1.0),
            text: source.to_string(),
            layout,
            color: Color::from_hex(0xFF0000),
            fallback_font_size: 7.0,
        });

        rasterize(&list, &mut fb);

        assert_eq!(fb.pixel(2, 5), [255, 0, 0, 255]);
        assert_eq!(fb.pixel(3, 5), [255, 0, 0, 128]);
        assert_eq!(fb.pixel(4, 5), [0, 0, 0, 0]);
    }

    #[test]
    fn malformed_shaped_text_falls_back_to_legacy_draw_text() {
        let source = "A";
        let malformed_layout = TextLayout {
            size: rih_core::Size::new(5.0, 7.0),
            metrics: FontMetrics {
                ascent: 7.0,
                descent: 0.0,
                line_gap: 0.0,
            },
            lines: vec![TextLine {
                source_range: 0..2,
                baseline: 7.0,
                advance: 5.0,
                runs: Vec::new(),
            }],
        };

        let mut shaped_fb = Framebuffer::new(12, 12);
        let mut fallback_fb = Framebuffer::new(12, 12);
        let mut shaped_list = DisplayList::new();
        shaped_list.push(DrawCommand::DrawTextLayout {
            origin: Point::new(1.0, 1.0),
            text: source.to_string(),
            layout: malformed_layout,
            color: Color::WHITE,
            fallback_font_size: 7.0,
        });
        let mut fallback_list = DisplayList::new();
        fallback_list.push(DrawCommand::DrawText {
            origin: Point::new(1.0, 1.0),
            text: source.to_string(),
            color: Color::WHITE,
            font_size: 7.0,
        });

        rasterize(&shaped_list, &mut shaped_fb);
        rasterize(&fallback_list, &mut fallback_fb);

        assert_eq!(shaped_fb.pixels, fallback_fb.pixels);
    }

    #[test]
    fn renders_bitmap_text_and_respects_clip() {
        let mut fb = Framebuffer::new(20, 12);
        fb.clear(Color::BLACK);

        let mut list = DisplayList::new();
        list.push(DrawCommand::PushClip {
            rect: Rect::new(0.0, 0.0, 5.0, 12.0),
            radius: BorderRadius::ZERO,
        });
        list.push(DrawCommand::DrawText {
            origin: Point::new(1.0, 1.0),
            text: "A".to_string(),
            color: Color::WHITE,
            font_size: 7.0,
        });
        list.push(DrawCommand::PopClip);

        rasterize(&list, &mut fb);

        assert_eq!(fb.pixel(3, 1), Color::WHITE.to_rgba8());
        assert_eq!(fb.pixel(1, 1), Color::BLACK.to_rgba8());
        assert_eq!(fb.pixel(5, 1), Color::BLACK.to_rgba8());
    }

    #[test]
    fn image_copies_exact_texels_at_matching_size() {
        let red = [255, 0, 0, 255];
        let green = [0, 255, 0, 255];
        let blue = [0, 0, 255, 255];
        let white = [255, 255, 255, 255];
        let image = Image::from_rgba(
            2,
            2,
            [red, green, blue, white].into_iter().flatten().collect(),
        )
        .unwrap();

        let mut fb = Framebuffer::new(4, 4);
        fb.clear(Color::BLACK);
        let mut list = DisplayList::new();
        list.push(DrawCommand::DrawImage {
            rect: Rect::new(1.0, 1.0, 2.0, 2.0),
            image: std::sync::Arc::new(image),
            radius: BorderRadius::ZERO,
            opacity: 1.0,
        });

        rasterize(&list, &mut fb);

        assert_eq!(fb.pixel(1, 1), red);
        assert_eq!(fb.pixel(2, 1), green);
        assert_eq!(fb.pixel(1, 2), blue);
        assert_eq!(fb.pixel(2, 2), white);
        assert_eq!(fb.pixel(0, 1), Color::BLACK.to_rgba8());
        assert_eq!(fb.pixel(3, 3), Color::BLACK.to_rgba8());
    }

    #[test]
    fn image_scales_bilinearly_across_the_rect() {
        let image = Image::from_rgba(2, 1, vec![0, 0, 0, 255, 255, 255, 255, 255]).unwrap();
        let mut fb = Framebuffer::new(4, 1);
        fb.clear(Color::BLACK);
        let mut list = DisplayList::new();
        list.push(DrawCommand::DrawImage {
            rect: Rect::new(0.0, 0.0, 4.0, 1.0),
            image: std::sync::Arc::new(image),
            radius: BorderRadius::ZERO,
            opacity: 1.0,
        });

        rasterize(&list, &mut fb);

        let row: Vec<u8> = (0..4).map(|x| fb.pixel(x, 0)[0]).collect();
        assert_eq!(row[0], 0);
        assert_eq!(row[3], 255);
        assert!(row.windows(2).all(|pair| pair[0] <= pair[1]), "{row:?}");
        assert!(row[1] > 0 && row[1] < 255, "{row:?}");
    }

    #[test]
    fn image_honors_rounded_corners_clip_and_opacity() {
        let image = Image::solid(8, 8, Color::WHITE).unwrap();
        let mut fb = Framebuffer::new(8, 8);
        fb.clear(Color::BLACK);
        let mut list = DisplayList::new();
        list.push(DrawCommand::PushClip {
            rect: Rect::new(0.0, 0.0, 6.0, 8.0),
            radius: BorderRadius::ZERO,
        });
        list.push(DrawCommand::DrawImage {
            rect: Rect::new(0.0, 0.0, 8.0, 8.0),
            image: std::sync::Arc::new(image),
            radius: BorderRadius::all(4.0),
            opacity: 0.5,
        });
        list.push(DrawCommand::PopClip);

        rasterize(&list, &mut fb);

        // Corner is cut by the radius, the right edge by the clip.
        assert_eq!(fb.pixel(0, 0), Color::BLACK.to_rgba8());
        assert_eq!(fb.pixel(7, 4), Color::BLACK.to_rgba8());
        // Interior blends white at half opacity over black.
        let interior = fb.pixel(2, 4);
        assert!(interior[0] >= 127 && interior[0] <= 128, "{interior:?}");
    }

    #[test]
    fn image_respects_layer_transform() {
        let image = Image::solid(1, 1, Color::WHITE).unwrap();
        let mut fb = Framebuffer::new(4, 4);
        fb.clear(Color::BLACK);
        let mut list = DisplayList::new();
        list.push(DrawCommand::PushLayer {
            opacity: 1.0,
            transform: Transform2D::scale(2.0, 2.0),
        });
        list.push(DrawCommand::DrawImage {
            rect: Rect::new(0.0, 0.0, 1.0, 1.0),
            image: std::sync::Arc::new(image),
            radius: BorderRadius::ZERO,
            opacity: 1.0,
        });
        list.push(DrawCommand::PopLayer);

        rasterize(&list, &mut fb);

        assert_eq!(fb.pixel(0, 0), Color::WHITE.to_rgba8());
        assert_eq!(fb.pixel(1, 1), Color::WHITE.to_rgba8());
        assert_eq!(fb.pixel(2, 2), Color::BLACK.to_rgba8());
    }

    #[test]
    fn non_finite_image_commands_do_not_paint_or_panic() {
        let image = Image::solid(2, 2, Color::WHITE).unwrap();
        let mut fb = Framebuffer::new(4, 4);
        fb.clear(Color::BLACK);
        let mut list = DisplayList::new();
        for (rect, opacity) in [
            (Rect::new(f32::NAN, 0.0, 2.0, 2.0), 1.0),
            (Rect::new(0.0, 0.0, 2.0, 2.0), f32::NAN),
            (Rect::new(0.0, 0.0, 2.0, 2.0), 0.0),
            (Rect::new(0.0, 0.0, 0.0, 2.0), 1.0),
        ] {
            list.push(DrawCommand::DrawImage {
                rect,
                image: std::sync::Arc::new(image.clone()),
                radius: BorderRadius::all(f32::NAN),
                opacity,
            });
        }

        rasterize(&list, &mut fb);

        assert!(fb
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| *pixel == [0, 0, 0, 255]));
    }

    #[test]
    fn framebuffer_rejects_invalid_and_overflowing_sizes() {
        assert_eq!(Framebuffer::try_new(0, 10).unwrap().pixels.len(), 0);
        // The maximum u32 dimensions overflow the byte count on this platform.
        assert!(matches!(
            Framebuffer::try_new(u32::MAX, u32::MAX),
            Err(FramebufferError::SizeOverflow)
        ));
        // A zero dimension is accepted but allocates no pixels.
        let zero = Framebuffer::try_new(0, 0).unwrap();
        assert_eq!(zero.width, 0);
        assert_eq!(zero.height, 0);
        assert!(zero.pixels.is_empty());
    }
}
