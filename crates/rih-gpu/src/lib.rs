//! GPU (wgpu) backend for RIH.
//!
//! This renders the display list on the GPU:
//!
//! - `FillRect` with solid or two-stop gradient brushes, per-corner radii,
//!   inward borders, soft box shadows and backdrop blur,
//! - positioned glyph masks from `DrawTextLayout`, packed into a per-frame glyph
//!   atlas, plus the bitmap `DrawText` fallback as solid 5x7 pixel quads,
//! - `DrawImage` with rounded-corner masking and opacity,
//! - even-odd path fills (`FillPath`) through a stencil-then-cover pass,
//! - clips (`PushClip`/`PopClip`): rects are scissored, and the innermost clip's
//!   corner radius is applied as an SDF mask in the fragment shaders,
//! - layers with axis-aligned (scale/translate) transforms; translucent layers are
//!   rendered into offscreen targets and composited as a group, matching the
//!   software rasterizer's group-opacity semantics.
//!
//! Every command in the display list has a GPU path; malformed commands
//! (non-finite geometry, empty paint) are skipped, not approximated. The
//! software rasterizer in `rih-render` remains the reference implementation,
//! and the tests here compare GPU output against it pixel by pixel.

use rih_core::{Color, Point, Rect};
use rih_render::{BorderRadius, Brush, DisplayList, DrawCommand, Transform2D};

/// One flattened quad: device-space rectangle, corner radii and paint.
#[derive(Debug, Clone, PartialEq)]
struct Quad {
    /// The fill rectangle after transforms, before clipping: gradient coordinates
    /// are normalized by this rectangle, exactly as the software rasterizer does.
    rect: Rect,
    radii: [f32; 4],
    brush: QuadBrush,
    /// Stroke drawn inward from the edge, as (width, color).
    border: Option<(f32, Color)>,
    /// Current clip rectangle, applied as a scissor.
    scissor: Option<Rect>,
}

/// Paint for one quad. Gradients reference a range in the frame's stop buffer.
#[derive(Debug, Clone, PartialEq)]
enum QuadBrush {
    Solid(Color),
    Gradient {
        /// `1` for linear, `2` for radial.
        kind: f32,
        /// Linear: start/end points in rect-normalized space. Radial: center + radius.
        geometry: [f32; 4],
        /// First stop index in the frame's stop buffer, and how many stops.
        stop_start: u32,
        stop_count: u32,
    },
    /// Soft shadow: the quad is the paint bounds; `shape` is the shadow rectangle
    /// the SDF is evaluated against, and `sigma` sets the falloff.
    Shadow {
        color: Color,
        shape: Rect,
        sigma: f32,
    },
}

/// One flattened path fill: fan triangles plus the bounding box to cover.
#[derive(Debug, Clone, PartialEq)]
struct PathQuad {
    /// Bounding rectangle of the transformed contours.
    bounds: Rect,
    brush: QuadBrush,
    scissor: Option<Rect>,
    /// Triangles in device space, as a flat list of three points each.
    triangles: Vec<[Point; 3]>,
}

/// A masked copy of the blurred backdrop under a panel.
#[derive(Debug, Clone, PartialEq)]
struct BackdropQuad {
    rect: Rect,
    radii: [f32; 4],
    /// Blur sigma in device pixels (already scaled).
    sigma: f32,
    scissor: Option<Rect>,
}

/// One stroked path segment: a capsule from `from` to `to`.
#[derive(Debug, Clone, PartialEq)]
struct StrokeSegment {
    from: Point,
    to: Point,
    half_width: f32,
    color: Color,
    scissor: Option<Rect>,
}

/// Flattened drawing plan: quads, text, images, paths, strokes and translucent layer groups.
/// A rounded clip region applied in the fragment shaders (rect clips use the scissor).
#[derive(Debug, Clone, Copy, PartialEq)]
struct ClipMask {
    rect: Rect,
    radii: [f32; 4],
}

#[derive(Debug, Clone, PartialEq)]
enum Plan {
    /// Begins a clip scope; only the innermost scope's rounded mask is applied.
    PushClipMask(ClipMask),
    PopClipMask,
    Quad(Quad),
    Text(Vec<GlyphQuad>),
    Image(ImageQuad),
    Path(PathQuad),
    Stroke(Vec<StrokeSegment>),
    Backdrop(BackdropQuad),
    Layer {
        opacity: f32,
        /// Conservative device-space bounds; `None` when the layer painted nothing.
        bounds: Option<Rect>,
        children: Vec<Plan>,
    },
}

/// One drawn image, stretched into its rectangle.
#[derive(Debug, Clone, PartialEq)]
struct ImageQuad {
    rect: Rect,
    radii: [f32; 4],
    opacity: f32,
    image: std::sync::Arc<rih_render::Image>,
    scissor: Option<Rect>,
}

/// One positioned glyph coverage mask, ready for the atlas.
#[derive(Debug, Clone, PartialEq)]
struct GlyphQuad {
    rect: Rect,
    color: Color,
    raster: rih_text::GlyphRaster,
}

/// A reusable GPU device and queue.
pub struct GpuContext {
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// Pipelines are expensive to build and identical every frame, so they are
    /// created once and reused for the life of the context.
    pipeline_cache: std::sync::Mutex<std::collections::HashMap<String, wgpu::RenderPipeline>>,
    shader_cache: std::sync::Mutex<std::collections::HashMap<String, wgpu::ShaderModule>>,
    layout_cache: std::sync::Mutex<std::collections::HashMap<String, wgpu::BindGroupLayout>>,
}

impl GpuContext {
    /// Opens the default adapter and device, or returns `None` when no adapter exists
    /// (headless CI machines without a GPU fall back to the software rasterizer).
    pub fn new() -> Option<Self> {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::default(),
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .ok()?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
        Some(Self {
            device,
            queue,
            pipeline_cache: Default::default(),
            shader_cache: Default::default(),
            layout_cache: Default::default(),
        })
    }

    /// Renders `list` into an RGBA8 image of `width` x `height`, or returns `None`
    /// for a zero or oversized surface. The target is cleared to `background`.
    pub fn render(
        &self,
        list: &DisplayList,
        width: u32,
        height: u32,
        background: Color,
    ) -> Option<Vec<u8>> {
        if width == 0 || height == 0 {
            return None;
        }
        let (plan, stops) = flatten(list);
        let mut quads = Vec::new();
        collect_quads(&plan, &mut quads);
        let mut glyphs = Vec::new();
        collect_glyphs(&plan, &mut glyphs);
        let mut images = Vec::new();
        collect_images(&plan, &mut images);
        let mut strokes = Vec::new();
        collect_strokes(&plan, &mut strokes);
        if plan.is_empty() {
            return Some(
                background
                    .to_rgba8()
                    .iter()
                    .copied()
                    .cycle()
                    .take(width as usize * height as usize * 4)
                    .collect(),
            );
        }
        self.render_plan(
            &plan, &stops, &quads, &glyphs, &images, &strokes, width, height, background,
        )
    }

    /// Wraps an existing device and queue, for a surface-based presenter.
    pub fn from_parts(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        Self {
            device,
            queue,
            pipeline_cache: Default::default(),
            shader_cache: Default::default(),
            layout_cache: Default::default(),
        }
    }

    /// Creates a pipeline the first time a label is seen and reuses it afterwards.
    fn cached_pipeline(
        &self,
        label: &str,
        descriptor: wgpu::RenderPipelineDescriptor<'_>,
    ) -> wgpu::RenderPipeline {
        let mut cache = self
            .pipeline_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(pipeline) = cache.get(label) {
            return pipeline.clone();
        }
        let pipeline = self.device.create_render_pipeline(&descriptor);
        cache.insert(label.to_string(), pipeline.clone());
        pipeline
    }

    /// Compiles a shader module once per label and reuses it afterwards.
    fn cached_shader(
        &self,
        label: &str,
        descriptor: wgpu::ShaderModuleDescriptor<'_>,
    ) -> wgpu::ShaderModule {
        let mut cache = self
            .shader_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(shader) = cache.get(label) {
            return shader.clone();
        }
        let shader = self.device.create_shader_module(descriptor);
        cache.insert(label.to_string(), shader.clone());
        shader
    }

    /// Creates a bind group layout once per label and reuses it afterwards.
    fn cached_layout(
        &self,
        label: &str,
        descriptor: wgpu::BindGroupLayoutDescriptor<'_>,
    ) -> wgpu::BindGroupLayout {
        let mut cache = self
            .layout_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(layout) = cache.get(label) {
            return layout.clone();
        }
        let layout = self.device.create_bind_group_layout(&descriptor);
        cache.insert(label.to_string(), layout.clone());
        layout
    }

    /// Renders `list` into an externally owned view (for example a swapchain
    /// texture) without reading pixels back. Returns `None` for a zero-sized target.
    pub fn render_to_view(
        &self,
        list: &DisplayList,
        view: &wgpu::TextureView,
        width: u32,
        height: u32,
        background: Color,
    ) -> Option<()> {
        if width == 0 || height == 0 {
            return None;
        }
        let (plan, stops) = flatten(list);
        let mut quads = Vec::new();
        collect_quads(&plan, &mut quads);
        let mut glyphs = Vec::new();
        collect_glyphs(&plan, &mut glyphs);
        let mut images = Vec::new();
        collect_images(&plan, &mut images);
        let mut strokes = Vec::new();
        collect_strokes(&plan, &mut strokes);
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("rih-gpu presenter encoder"),
            });
        self.encode_plan(
            &mut encoder,
            view,
            None,
            &plan,
            &stops,
            &quads,
            &glyphs,
            &images,
            &strokes,
            width,
            height,
            background,
        );
        self.queue.submit([encoder.finish()]);
        Some(())
    }

    /// Encodes the drawing plan into `view`, clearing it to `background` first.
    #[allow(clippy::too_many_arguments)]
    fn encode_plan(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        target_texture: Option<&wgpu::Texture>,
        plan: &[Plan],
        stops: &[(Color, f32)],
        quads: &[&Quad],
        glyphs: &[&GlyphQuad],
        images: &[&ImageQuad],
        strokes: &[&StrokeSegment],
        width: u32,
        height: u32,
        background: Color,
    ) {
        let resources = self.create_resources(quads, glyphs, images, strokes, stops);
        let mut cursors = Cursors {
            quad: 0,
            text: 0,
            image: 0,
            stroke: 0,
        };
        let mut masks: Vec<ClipMask> = Vec::new();
        let stencil = self.stencil_view(width, height);
        let clear = background.to_rgba8();
        let clear = wgpu::Color {
            r: f64::from(clear[0]) / 255.0,
            g: f64::from(clear[1]) / 255.0,
            b: f64::from(clear[2]) / 255.0,
            a: f64::from(clear[3]) / 255.0,
        };
        if plan.is_empty() {
            // Nothing to draw: one empty pass still clears the target.
            drop(begin_pass(encoder, view, &stencil, Some(clear), false));
        } else {
            self.render_plans(
                encoder,
                view,
                target_texture,
                &stencil,
                (width, height),
                Point::ZERO,
                Some(clear),
                plan,
                &mut cursors,
                &mut masks,
                &resources,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn render_plan(
        &self,
        plan: &[Plan],
        stops: &[(Color, f32)],
        quads: &[&Quad],
        glyphs: &[&GlyphQuad],
        images: &[&ImageQuad],
        strokes: &[&StrokeSegment],
        width: u32,
        height: u32,
        background: Color,
    ) -> Option<Vec<u8>> {
        let device = &self.device;
        let queue = &self.queue;

        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rih-gpu target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("rih-gpu encoder"),
        });
        self.encode_plan(
            &mut encoder,
            &view,
            Some(&target),
            plan,
            stops,
            quads,
            glyphs,
            images,
            strokes,
            width,
            height,
            background,
        );

        let bytes_per_row = (width * 4).div_ceil(256) * 256;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rih-gpu readback"),
            size: u64::from(bytes_per_row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bytes_per_row),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);

        let slice = readback.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        receiver.recv().ok()?.ok()?;

        let mapped = slice.get_mapped_range().ok()?;
        let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
        for row in 0..height as usize {
            let start = row * bytes_per_row as usize;
            pixels.extend_from_slice(&mapped[start..start + width as usize * 4]);
        }
        drop(mapped);
        readback.unmap();
        Some(pixels)
    }

    /// Walks the plan in paint order, drawing quad runs and recursively compositing
    /// translucent layers.
    #[allow(clippy::too_many_arguments)]
    fn render_plans(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        target_texture: Option<&wgpu::Texture>,
        stencil: &wgpu::TextureView,
        target_size: (u32, u32),
        origin: Point,
        clear: Option<wgpu::Color>,
        plan: &[Plan],
        cursors: &mut Cursors,
        masks: &mut Vec<ClipMask>,
        resources: &FrameResources,
    ) {
        let mut index = 0;
        let mut clear = clear;
        while index < plan.len() {
            match &plan[index] {
                Plan::Quad(_) => {
                    let screen = self.screen_buffer(target_size, origin, active_mask(masks));
                    let bind = quad_bind_group(
                        &self.device,
                        &resources.quad_bind_layout,
                        &screen,
                        &resources.stop_buffer,
                    );
                    let mut pass = begin_pass(encoder, target, stencil, clear.take(), false);
                    pass.set_pipeline(&resources.quad_pipeline);
                    pass.set_bind_group(0, &bind, &[]);
                    pass.set_vertex_buffer(0, resources.quad_instances.slice(..));
                    while index < plan.len() {
                        let Plan::Quad(quad) = &plan[index] else {
                            break;
                        };
                        if let Some(clip) = quad.scissor {
                            match scissor_pixels(clip, origin, target_size) {
                                Some((x, y, w, h)) => pass.set_scissor_rect(x, y, w, h),
                                None => {
                                    index += 1;
                                    cursors.quad += 1;
                                    continue;
                                }
                            }
                        }
                        pass.draw(0..6, cursors.quad..cursors.quad + 1);
                        cursors.quad += 1;
                        index += 1;
                    }
                }
                Plan::Text(group) => {
                    index += 1;
                    let screen = self.screen_buffer(target_size, origin, active_mask(masks));
                    let bind = composite_bind_group(
                        &self.device,
                        &resources.composite_bind_layout,
                        &screen,
                        &resources.atlas_view,
                        &resources.sampler,
                    );
                    let mut pass = begin_pass(encoder, target, stencil, clear.take(), false);
                    pass.set_pipeline(&resources.text_pipeline);
                    pass.set_bind_group(0, &bind, &[]);
                    pass.set_vertex_buffer(0, resources.text_instances.slice(..));
                    pass.draw(0..6, cursors.text..cursors.text + group.len() as u32);
                    cursors.text += group.len() as u32;
                }
                Plan::Image(image) => {
                    index += 1;
                    let Some(view) = resources.image_views.get(cursors.image as usize) else {
                        cursors.image += 1;
                        continue;
                    };
                    let screen = self.screen_buffer(target_size, origin, active_mask(masks));
                    let bind = composite_bind_group(
                        &self.device,
                        &resources.composite_bind_layout,
                        &screen,
                        view,
                        &resources.sampler,
                    );
                    let mut pass = begin_pass(encoder, target, stencil, clear.take(), false);
                    if let Some(clip) = image.scissor {
                        match scissor_pixels(clip, origin, target_size) {
                            Some((x, y, w, h)) => pass.set_scissor_rect(x, y, w, h),
                            None => {
                                cursors.image += 1;
                                continue;
                            }
                        }
                    }
                    pass.set_pipeline(&resources.image_pipeline);
                    pass.set_bind_group(0, &bind, &[]);
                    pass.set_vertex_buffer(0, resources.image_instances.slice(..));
                    pass.draw(0..6, cursors.image..cursors.image + 1);
                    cursors.image += 1;
                }
                Plan::Path(path) => {
                    index += 1;
                    let scissor = match path.scissor {
                        Some(clip) => match scissor_pixels(clip, origin, target_size) {
                            Some(scissor) => Some(scissor),
                            None => continue,
                        },
                        None => None,
                    };
                    let vertex_data: Vec<f32> = path
                        .triangles
                        .iter()
                        .flat_map(|triangle| {
                            triangle
                                .iter()
                                .flat_map(|point| [point.x, point.y])
                                .collect::<Vec<f32>>()
                        })
                        .collect();
                    let vertex_count = (vertex_data.len() / 2) as u32;
                    if vertex_count == 0 {
                        continue;
                    }
                    let vertex_buffer = wgpu::util::DeviceExt::create_buffer_init(
                        &self.device,
                        &wgpu::util::BufferInitDescriptor {
                            label: Some("rih-gpu path vertices"),
                            contents: cast_f32_slice(&vertex_data),
                            usage: wgpu::BufferUsages::VERTEX,
                        },
                    );
                    let screen = self.screen_buffer(target_size, origin, active_mask(masks));
                    let bind = quad_bind_group(
                        &self.device,
                        &resources.quad_bind_layout,
                        &screen,
                        &resources.stop_buffer,
                    );

                    // 1. Mark the interior in the stencil buffer (even-odd invert).
                    {
                        let mut pass = begin_pass(encoder, target, stencil, clear.take(), true);
                        pass.set_pipeline(&resources.path_stencil_pipeline);
                        pass.set_bind_group(0, &bind, &[]);
                        pass.set_vertex_buffer(0, vertex_buffer.slice(..));
                        if let Some((x, y, w, h)) = scissor {
                            pass.set_scissor_rect(x, y, w, h);
                        }
                        pass.draw(0..vertex_count, 0..1);
                    }

                    // 2. Cover the bounds with the brush wherever the stencil is set.
                    let cover = Quad {
                        rect: path.bounds,
                        radii: [0.0; 4],
                        brush: path.brush.clone(),
                        border: None,
                        scissor: None,
                    };
                    let cover_data = quad_instance_data(&cover);
                    let cover_buffer = wgpu::util::DeviceExt::create_buffer_init(
                        &self.device,
                        &wgpu::util::BufferInitDescriptor {
                            label: Some("rih-gpu path cover"),
                            contents: cast_f32_slice(&cover_data),
                            usage: wgpu::BufferUsages::VERTEX,
                        },
                    );
                    let mut pass = begin_pass(encoder, target, stencil, None, false);
                    pass.set_pipeline(&resources.path_cover_pipeline);
                    pass.set_bind_group(0, &bind, &[]);
                    pass.set_vertex_buffer(0, cover_buffer.slice(..));
                    if let Some((x, y, w, h)) = scissor {
                        pass.set_scissor_rect(x, y, w, h);
                    }
                    pass.draw(0..6, 0..1);
                }
                Plan::Backdrop(backdrop) => {
                    index += 1;
                    let Some(target_texture) = target_texture else {
                        // The external-view path cannot copy its target back.
                        continue;
                    };
                    let size = (target_size.0.max(1), target_size.1.max(1));
                    // 1. Copy the target so it can be sampled.
                    let copy = self.device.create_texture(&wgpu::TextureDescriptor {
                        label: Some("rih-gpu backdrop copy"),
                        size: wgpu::Extent3d {
                            width: size.0,
                            height: size.1,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                        texture_binding_view_dimension: None,
                    });
                    encoder.copy_texture_to_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: target_texture,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        wgpu::TexelCopyTextureInfo {
                            texture: &copy,
                            mip_level: 0,
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        wgpu::Extent3d {
                            width: size.0,
                            height: size.1,
                            depth_or_array_layers: 1,
                        },
                    );
                    let copy_view = copy.create_view(&wgpu::TextureViewDescriptor::default());

                    // 2. Two box-blur passes, matching the software approximation.
                    let radius = (backdrop.sigma * 1.732_050_8).ceil().min(128.0);
                    let horizontal = self.blur(
                        encoder,
                        &copy_view,
                        size,
                        (1.0, 0.0),
                        radius.min(size.0.saturating_sub(1) as f32),
                        stencil,
                        resources,
                    );
                    let vertical = self.blur(
                        encoder,
                        &horizontal,
                        size,
                        (0.0, 1.0),
                        radius.min(size.1.saturating_sub(1) as f32),
                        stencil,
                        resources,
                    );

                    // 3. Paint the blurred backdrop through the rounded-rect mask.
                    let panel = Quad {
                        rect: backdrop.rect,
                        radii: backdrop.radii,
                        brush: QuadBrush::Solid(Color::WHITE),
                        border: None,
                        scissor: None,
                    };
                    let data = quad_instance_data(&panel);
                    let buffer = wgpu::util::DeviceExt::create_buffer_init(
                        &self.device,
                        &wgpu::util::BufferInitDescriptor {
                            label: Some("rih-gpu backdrop panel"),
                            contents: cast_f32_slice(&data),
                            usage: wgpu::BufferUsages::VERTEX,
                        },
                    );
                    let screen = self.screen_buffer(target_size, origin, active_mask(masks));
                    let bind = composite_bind_group(
                        &self.device,
                        &resources.composite_bind_layout,
                        &screen,
                        &vertical,
                        &resources.sampler,
                    );
                    let mut pass = begin_pass(encoder, target, stencil, clear.take(), false);
                    if let Some(clip) = backdrop.scissor {
                        if let Some((x, y, w, h)) = scissor_pixels(clip, origin, target_size) {
                            pass.set_scissor_rect(x, y, w, h);
                        }
                    }
                    pass.set_pipeline(&resources.backdrop_pipeline);
                    pass.set_bind_group(0, &bind, &[]);
                    pass.set_vertex_buffer(0, buffer.slice(..));
                    pass.draw(0..6, 0..1);
                }
                Plan::Stroke(group) => {
                    index += 1;
                    let screen = self.screen_buffer(target_size, origin, active_mask(masks));
                    let bind = quad_bind_group(
                        &self.device,
                        &resources.quad_bind_layout,
                        &screen,
                        &resources.stop_buffer,
                    );
                    let mut pass = begin_pass(encoder, target, stencil, clear.take(), false);
                    if let Some((x, y, w, h)) = group
                        .first()
                        .and_then(|segment| segment.scissor)
                        .and_then(|clip| scissor_pixels(clip, origin, target_size))
                    {
                        pass.set_scissor_rect(x, y, w, h);
                    }
                    pass.set_pipeline(&resources.stroke_pipeline);
                    pass.set_bind_group(0, &bind, &[]);
                    pass.set_vertex_buffer(0, resources.stroke_instances.slice(..));
                    pass.draw(0..6, cursors.stroke..cursors.stroke + group.len() as u32);
                    cursors.stroke += group.len() as u32;
                }
                Plan::PushClipMask(mask) => {
                    masks.push(*mask);
                    index += 1;
                }
                Plan::PopClipMask => {
                    masks.pop();
                    index += 1;
                }
                Plan::Layer {
                    opacity,
                    bounds,
                    children,
                } => {
                    index += 1;
                    let Some(bounds) = bounds else {
                        continue;
                    };
                    // Snap to whole pixels so the offscreen target and the
                    // composite quad line up exactly.
                    let snapped = Rect::new(
                        bounds.min_x().floor(),
                        bounds.min_y().floor(),
                        bounds.size.width.ceil().max(1.0),
                        bounds.size.height.ceil().max(1.0),
                    );
                    let layer_width = snapped.size.width as u32;
                    let layer_height = snapped.size.height as u32;
                    if layer_width == 0 || layer_height == 0 {
                        continue;
                    }
                    let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                        label: Some("rih-gpu layer"),
                        size: wgpu::Extent3d {
                            width: layer_width,
                            height: layer_height,
                            depth_or_array_layers: 1,
                        },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::TEXTURE_BINDING
                            | wgpu::TextureUsages::COPY_SRC,
                        view_formats: &[],
                        texture_binding_view_dimension: None,
                    });
                    let layer_view = texture.create_view(&wgpu::TextureViewDescriptor::default());
                    let layer_stencil = self.stencil_view(layer_width, layer_height);
                    self.render_plans(
                        encoder,
                        &layer_view,
                        Some(&texture),
                        &layer_stencil,
                        (layer_width, layer_height),
                        snapped.origin,
                        Some(wgpu::Color::TRANSPARENT),
                        children,
                        cursors,
                        masks,
                        resources,
                    );

                    // The layer content was already masked while rendering, so the
                    // composite itself is not masked again.
                    let screen = self.screen_buffer(target_size, origin, None);
                    let bind = composite_bind_group(
                        &self.device,
                        &resources.composite_bind_layout,
                        &screen,
                        &layer_view,
                        &resources.sampler,
                    );
                    let composite_instance = [
                        snapped.min_x(),
                        snapped.min_y(),
                        snapped.max_x(),
                        snapped.max_y(),
                        *opacity,
                        0.0,
                        0.0,
                        0.0,
                    ];
                    let composite_buffer = wgpu::util::DeviceExt::create_buffer_init(
                        &self.device,
                        &wgpu::util::BufferInitDescriptor {
                            label: Some("rih-gpu composite"),
                            contents: cast_f32_slice(&composite_instance),
                            usage: wgpu::BufferUsages::VERTEX,
                        },
                    );
                    let mut pass = begin_pass(encoder, target, stencil, clear.take(), false);
                    pass.set_pipeline(&resources.composite_pipeline);
                    pass.set_bind_group(0, &bind, &[]);
                    pass.set_vertex_buffer(0, composite_buffer.slice(..));
                    pass.draw(0..6, 0..1);
                }
            }
        }
    }

    /// Builds the pipelines, layouts, glyph atlas and instance buffers for one frame.
    fn create_resources(
        &self,
        quads: &[&Quad],
        glyphs: &[&GlyphQuad],
        images: &[&ImageQuad],
        strokes: &[&StrokeSegment],
        stops: &[(Color, f32)],
    ) -> FrameResources {
        let device = &self.device;

        let quad_shader = self.cached_shader(
            "quad_shader",
            wgpu::ShaderModuleDescriptor {
                label: Some("rih-gpu quad shader"),
                source: wgpu::ShaderSource::Wgsl(QUAD_SHADER.into()),
            },
        );
        let composite_shader = self.cached_shader(
            "composite_shader",
            wgpu::ShaderModuleDescriptor {
                label: Some("rih-gpu composite shader"),
                source: wgpu::ShaderSource::Wgsl(COMPOSITE_SHADER.into()),
            },
        );

        let quad_bind_layout = self.cached_layout(
            "quad_bind_layout",
            wgpu::BindGroupLayoutDescriptor {
                label: Some("rih-gpu quad bind layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            },
        );
        let composite_bind_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("rih-gpu composite bind layout"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            });

        let quad_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("rih-gpu quad pipeline layout"),
            bind_group_layouts: &[Some(&quad_bind_layout)],
            immediate_size: 0,
        });
        let composite_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("rih-gpu composite pipeline layout"),
            bind_group_layouts: &[Some(&composite_bind_layout)],
            immediate_size: 0,
        });

        let quad_pipeline = self.cached_pipeline(
            "quad_pipeline",
            wgpu::RenderPipelineDescriptor {
                label: Some("rih-gpu quad pipeline"),
                layout: Some(&quad_layout),
                vertex: wgpu::VertexState {
                    module: &quad_shader,
                    entry_point: Some("vs_quad"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: (28 * 4) as wgpu::BufferAddress,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![
                            0 => Float32x4, 1 => Float32x4, 2 => Float32x4,
                            3 => Float32x4, 4 => Float32x4, 5 => Float32x4,
                            6 => Float32x4
                        ],
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &quad_shader,
                    entry_point: Some("fs_quad"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(stencil_state(false, false, wgpu::StencilOperation::Keep)),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            },
        );
        let composite_pipeline = self.cached_pipeline(
            "composite_pipeline",
            wgpu::RenderPipelineDescriptor {
                label: Some("rih-gpu composite pipeline"),
                layout: Some(&composite_layout),
                vertex: wgpu::VertexState {
                    module: &composite_shader,
                    entry_point: Some("vs_composite"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: (8 * 4) as wgpu::BufferAddress,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4],
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &composite_shader,
                    entry_point: Some("fs_composite"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        // The layer texture holds premultiplied color, so composite
                        // with premultiplied source-over.
                        blend: Some(wgpu::BlendState {
                            color: wgpu::BlendComponent {
                                src_factor: wgpu::BlendFactor::One,
                                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                                operation: wgpu::BlendOperation::Add,
                            },
                            alpha: wgpu::BlendComponent {
                                src_factor: wgpu::BlendFactor::One,
                                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                                operation: wgpu::BlendOperation::Add,
                            },
                        }),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(stencil_state(false, false, wgpu::StencilOperation::Keep)),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            },
        );

        let quad_data = quads
            .iter()
            .flat_map(|quad| quad_instance_data(quad))
            .collect::<Vec<f32>>();
        let quad_instances = wgpu::util::DeviceExt::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("rih-gpu instances"),
                contents: cast_f32_slice(&quad_data),
                usage: wgpu::BufferUsages::VERTEX,
            },
        );

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("rih-gpu sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..wgpu::SamplerDescriptor::default()
        });

        // Glyph atlas: one shelf-packed R8 texture per frame (caching is future work).
        const ATLAS_SIZE: u32 = 2048;
        let text_shader = self.cached_shader(
            "text_shader",
            wgpu::ShaderModuleDescriptor {
                label: Some("rih-gpu text shader"),
                source: wgpu::ShaderSource::Wgsl(TEXT_SHADER.into()),
            },
        );
        let atlas = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rih-gpu glyph atlas"),
            size: wgpu::Extent3d {
                width: ATLAS_SIZE,
                height: ATLAS_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let atlas_view = atlas.create_view(&wgpu::TextureViewDescriptor::default());
        let mut pen_x = 0_u32;
        let mut pen_y = 0_u32;
        let mut shelf = 0_u32;
        let mut text_data: Vec<f32> = Vec::with_capacity(glyphs.len() * 12);
        for glyph in glyphs {
            let width = glyph.raster.width;
            let height = glyph.raster.height;
            let has_pixels = width > 0
                && height > 0
                && glyph.raster.coverage.len() >= (width as usize) * (height as usize);
            let mut uv = [0.0_f32; 4];
            let mut color = glyph.color;
            if has_pixels {
                if pen_x + width > ATLAS_SIZE {
                    pen_x = 0;
                    pen_y += shelf + 1;
                    shelf = 0;
                }
                if pen_y + height <= ATLAS_SIZE {
                    self.queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: &atlas,
                            mip_level: 0,
                            origin: wgpu::Origin3d {
                                x: pen_x,
                                y: pen_y,
                                z: 0,
                            },
                            aspect: wgpu::TextureAspect::All,
                        },
                        &glyph.raster.coverage,
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(width),
                            rows_per_image: Some(height),
                        },
                        wgpu::Extent3d {
                            width,
                            height,
                            depth_or_array_layers: 1,
                        },
                    );
                    uv = [
                        pen_x as f32 / ATLAS_SIZE as f32,
                        pen_y as f32 / ATLAS_SIZE as f32,
                        (pen_x + width) as f32 / ATLAS_SIZE as f32,
                        (pen_y + height) as f32 / ATLAS_SIZE as f32,
                    ];
                    pen_x += width + 1;
                    shelf = shelf.max(height);
                } else {
                    // Atlas full: keep the instance so cursors stay aligned, but draw nothing.
                    color.a = 0.0;
                }
            } else {
                color.a = 0.0;
            }
            text_data.extend_from_slice(&[
                glyph.rect.min_x(),
                glyph.rect.min_y(),
                glyph.rect.max_x(),
                glyph.rect.max_y(),
                uv[0],
                uv[1],
                uv[2],
                uv[3],
                color.r,
                color.g,
                color.b,
                color.a,
            ]);
        }
        let text_instances = wgpu::util::DeviceExt::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("rih-gpu text instances"),
                contents: if text_data.is_empty() {
                    &[0_u8; 4]
                } else {
                    cast_f32_slice(&text_data)
                },
                usage: wgpu::BufferUsages::VERTEX,
            },
        );
        let text_pipeline = self.cached_pipeline(
            "text_pipeline",
            wgpu::RenderPipelineDescriptor {
                label: Some("rih-gpu text pipeline"),
                layout: Some(&composite_layout),
                vertex: wgpu::VertexState {
                    module: &text_shader,
                    entry_point: Some("vs_text"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: (12 * 4) as wgpu::BufferAddress,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![
                            0 => Float32x4, 1 => Float32x4, 2 => Float32x4
                        ],
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &text_shader,
                    entry_point: Some("fs_text"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(stencil_state(false, false, wgpu::StencilOperation::Keep)),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            },
        );

        // Images: one texture per drawn image (deduplication is future work).
        let image_shader = self.cached_shader(
            "image_shader",
            wgpu::ShaderModuleDescriptor {
                label: Some("rih-gpu image shader"),
                source: wgpu::ShaderSource::Wgsl(IMAGE_SHADER.into()),
            },
        );
        let image_pipeline = self.cached_pipeline(
            "image_pipeline",
            wgpu::RenderPipelineDescriptor {
                label: Some("rih-gpu image pipeline"),
                layout: Some(&composite_layout),
                vertex: wgpu::VertexState {
                    module: &image_shader,
                    entry_point: Some("vs_image"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: (12 * 4) as wgpu::BufferAddress,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![
                            0 => Float32x4, 1 => Float32x4, 2 => Float32x4
                        ],
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &image_shader,
                    entry_point: Some("fs_image"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(stencil_state(false, false, wgpu::StencilOperation::Keep)),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            },
        );
        let mut image_views = Vec::with_capacity(images.len());
        let mut image_data: Vec<f32> = Vec::with_capacity(images.len() * 12);
        for image in images {
            let width = image.image.width();
            let height = image.image.height();
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("rih-gpu image"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                image.image.pixels(),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
            image_views.push(texture.create_view(&wgpu::TextureViewDescriptor::default()));
            image_data.extend_from_slice(&[
                image.rect.min_x(),
                image.rect.min_y(),
                image.rect.max_x(),
                image.rect.max_y(),
                image.radii[0],
                image.radii[1],
                image.radii[2],
                image.radii[3],
                image.opacity,
                0.0,
                0.0,
                0.0,
            ]);
        }
        let image_instances = wgpu::util::DeviceExt::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("rih-gpu image instances"),
                contents: if image_data.is_empty() {
                    &[0_u8; 4]
                } else {
                    cast_f32_slice(&image_data)
                },
                usage: wgpu::BufferUsages::VERTEX,
            },
        );

        // Paths: mark the interior in the stencil, then cover it with the brush.
        let path_shader = self.cached_shader(
            "path_shader",
            wgpu::ShaderModuleDescriptor {
                label: Some("rih-gpu path shader"),
                source: wgpu::ShaderSource::Wgsl(PATH_SHADER.into()),
            },
        );
        let path_stencil_pipeline = self.cached_pipeline(
            "path_stencil_pipeline",
            wgpu::RenderPipelineDescriptor {
                label: Some("rih-gpu path stencil"),
                layout: Some(&quad_layout),
                vertex: wgpu::VertexState {
                    module: &path_shader,
                    entry_point: Some("vs_path"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: 8,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x2],
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &path_shader,
                    entry_point: Some("fs_path"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: None,
                        // The color is never written; only the stencil changes.
                        write_mask: wgpu::ColorWrites::empty(),
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(stencil_state(false, true, wgpu::StencilOperation::Invert)),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            },
        );
        let path_cover_pipeline = self.cached_pipeline(
            "path_cover_pipeline",
            wgpu::RenderPipelineDescriptor {
                label: Some("rih-gpu path cover"),
                layout: Some(&quad_layout),
                vertex: wgpu::VertexState {
                    module: &quad_shader,
                    entry_point: Some("vs_quad"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: (28 * 4) as wgpu::BufferAddress,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![
                            0 => Float32x4, 1 => Float32x4, 2 => Float32x4,
                            3 => Float32x4, 4 => Float32x4, 5 => Float32x4,
                            6 => Float32x4
                        ],
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &quad_shader,
                    entry_point: Some("fs_quad"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(stencil_state(true, false, wgpu::StencilOperation::Keep)),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            },
        );

        // Backdrop blur: copy, separable box blur, then a masked panel.
        let blur_shader = self.cached_shader(
            "blur_shader",
            wgpu::ShaderModuleDescriptor {
                label: Some("rih-gpu blur shader"),
                source: wgpu::ShaderSource::Wgsl(BLUR_SHADER.into()),
            },
        );
        let blur_pipeline = self.cached_pipeline(
            "blur_pipeline",
            wgpu::RenderPipelineDescriptor {
                label: Some("rih-gpu blur pipeline"),
                layout: Some(&composite_layout),
                vertex: wgpu::VertexState {
                    module: &blur_shader,
                    entry_point: Some("vs_blur"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &blur_shader,
                    entry_point: Some("fs_blur"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(stencil_state(false, false, wgpu::StencilOperation::Keep)),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            },
        );
        let backdrop_shader = self.cached_shader(
            "backdrop_shader",
            wgpu::ShaderModuleDescriptor {
                label: Some("rih-gpu backdrop shader"),
                source: wgpu::ShaderSource::Wgsl(BACKDROP_SHADER.into()),
            },
        );
        let backdrop_pipeline = self.cached_pipeline(
            "backdrop_pipeline",
            wgpu::RenderPipelineDescriptor {
                label: Some("rih-gpu backdrop pipeline"),
                layout: Some(&composite_layout),
                vertex: wgpu::VertexState {
                    module: &backdrop_shader,
                    entry_point: Some("vs_backdrop"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: (28 * 4) as wgpu::BufferAddress,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![
                            0 => Float32x4, 1 => Float32x4, 2 => Float32x4,
                            3 => Float32x4, 4 => Float32x4, 5 => Float32x4,
                            6 => Float32x4
                        ],
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &backdrop_shader,
                    entry_point: Some("fs_backdrop"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(stencil_state(false, false, wgpu::StencilOperation::Keep)),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            },
        );

        // Strokes: one capsule instance per path segment.
        let stroke_shader = self.cached_shader(
            "stroke_shader",
            wgpu::ShaderModuleDescriptor {
                label: Some("rih-gpu stroke shader"),
                source: wgpu::ShaderSource::Wgsl(STROKE_SHADER.into()),
            },
        );
        let stroke_pipeline = self.cached_pipeline(
            "stroke_pipeline",
            wgpu::RenderPipelineDescriptor {
                label: Some("rih-gpu stroke pipeline"),
                layout: Some(&quad_layout),
                vertex: wgpu::VertexState {
                    module: &stroke_shader,
                    entry_point: Some("vs_stroke"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: (12 * 4) as wgpu::BufferAddress,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![
                            0 => Float32x4, 1 => Float32x4, 2 => Float32x4
                        ],
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &stroke_shader,
                    entry_point: Some("fs_stroke"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(stencil_state(false, false, wgpu::StencilOperation::Keep)),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            },
        );
        let stroke_data = strokes
            .iter()
            .flat_map(|segment| {
                [
                    segment.from.x,
                    segment.from.y,
                    segment.to.x,
                    segment.to.y,
                    segment.half_width,
                    0.0,
                    0.0,
                    0.0,
                    segment.color.r,
                    segment.color.g,
                    segment.color.b,
                    segment.color.a,
                ]
            })
            .collect::<Vec<f32>>();
        let stroke_instances = wgpu::util::DeviceExt::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("rih-gpu strokes"),
                contents: if stroke_data.is_empty() {
                    &[0_u8; 4]
                } else {
                    cast_f32_slice(&stroke_data)
                },
                usage: wgpu::BufferUsages::VERTEX,
            },
        );

        let stop_values: Vec<f32> = stops
            .iter()
            .flat_map(|(color, offset)| {
                [color.r, color.g, color.b, color.a, *offset, 0.0, 0.0, 0.0]
            })
            .collect();
        let stop_buffer = wgpu::util::DeviceExt::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("rih-gpu gradient stops"),
                contents: if stop_values.is_empty() {
                    &[0_u8; 32]
                } else {
                    cast_f32_slice(&stop_values)
                },
                usage: wgpu::BufferUsages::STORAGE,
            },
        );
        FrameResources {
            quad_pipeline,
            composite_pipeline,
            text_pipeline,
            image_pipeline,
            path_stencil_pipeline,
            path_cover_pipeline,
            blur_pipeline,
            backdrop_pipeline,
            stroke_pipeline,
            stroke_instances,
            quad_bind_layout,
            composite_bind_layout,
            quad_instances,
            stop_buffer,
            text_instances,
            image_instances,
            image_views,
            atlas_view,
            sampler,
        }
    }

    fn screen_buffer(
        &self,
        size: (u32, u32),
        origin: Point,
        mask: Option<ClipMask>,
    ) -> wgpu::Buffer {
        let (clip_rect, clip_radii, enabled) = match mask {
            Some(mask) => (
                [
                    mask.rect.min_x() - origin.x,
                    mask.rect.min_y() - origin.y,
                    mask.rect.size.width,
                    mask.rect.size.height,
                ],
                mask.radii,
                1.0,
            ),
            None => ([0.0; 4], [0.0; 4], 0.0),
        };
        let data = [
            size.0 as f32,
            size.1 as f32,
            origin.x,
            origin.y,
            clip_rect[0],
            clip_rect[1],
            clip_rect[2],
            clip_rect[3],
            clip_radii[0],
            clip_radii[1],
            clip_radii[2],
            clip_radii[3],
            enabled,
            0.0,
            0.0,
            0.0,
        ];
        wgpu::util::DeviceExt::create_buffer_init(
            &self.device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("rih-gpu screen"),
                contents: cast_f32_slice(&data),
                usage: wgpu::BufferUsages::UNIFORM,
            },
        )
    }

    /// One separable box-blur pass from `source` into a fresh texture, returned as a view.
    #[allow(clippy::too_many_arguments)]
    fn blur(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::TextureView,
        size: (u32, u32),
        direction: (f32, f32),
        radius: f32,
        stencil: &wgpu::TextureView,
        resources: &FrameResources,
    ) -> wgpu::TextureView {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rih-gpu blur"),
            size: wgpu::Extent3d {
                width: size.0.max(1),
                height: size.1.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let params = [
            direction.0,
            direction.1,
            radius,
            0.0,
            size.0 as f32,
            size.1 as f32,
        ];
        let params_buffer = wgpu::util::DeviceExt::create_buffer_init(
            &self.device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("rih-gpu blur params"),
                contents: cast_f32_slice(&params),
                usage: wgpu::BufferUsages::UNIFORM,
            },
        );
        let bind = composite_bind_group(
            &self.device,
            &resources.composite_bind_layout,
            &params_buffer,
            source,
            &resources.sampler,
        );
        let mut pass = begin_pass(
            encoder,
            &view,
            stencil,
            Some(wgpu::Color::TRANSPARENT),
            false,
        );
        pass.set_pipeline(&resources.blur_pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.draw(0..6, 0..1);
        drop(pass);
        view
    }

    /// A stencil attachment matching a render target.
    fn stencil_view(&self, width: u32, height: u32) -> wgpu::TextureView {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("rih-gpu stencil"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Stencil8,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        texture.create_view(&wgpu::TextureViewDescriptor::default())
    }
}

/// Stencil state shared by every pipeline. Inert (`Always`, masks 0) unless the
/// pipeline reads the stencil (path cover) or writes it (path marking).
fn stencil_state(
    read: bool,
    write: bool,
    operation: wgpu::StencilOperation,
) -> wgpu::DepthStencilState {
    let face = wgpu::StencilFaceState {
        compare: if read {
            wgpu::CompareFunction::NotEqual
        } else {
            wgpu::CompareFunction::Always
        },
        fail_op: wgpu::StencilOperation::Keep,
        depth_fail_op: wgpu::StencilOperation::Keep,
        pass_op: operation,
    };
    wgpu::DepthStencilState {
        format: wgpu::TextureFormat::Stencil8,
        depth_write_enabled: Some(false),
        depth_compare: Some(wgpu::CompareFunction::Always),
        stencil: wgpu::StencilState {
            front: face,
            back: face,
            read_mask: if read { 0xFF } else { 0 },
            write_mask: if write { 0xFF } else { 0 },
        },
        bias: wgpu::DepthBiasState::default(),
    }
}

/// Draw cursors into the shared instance buffers, advanced in paint order.
struct Cursors {
    quad: u32,
    text: u32,
    image: u32,
    stroke: u32,
}

/// Per-frame GPU resources shared by every pass.
struct FrameResources {
    quad_pipeline: wgpu::RenderPipeline,
    composite_pipeline: wgpu::RenderPipeline,
    text_pipeline: wgpu::RenderPipeline,
    image_pipeline: wgpu::RenderPipeline,
    path_stencil_pipeline: wgpu::RenderPipeline,
    path_cover_pipeline: wgpu::RenderPipeline,
    blur_pipeline: wgpu::RenderPipeline,
    backdrop_pipeline: wgpu::RenderPipeline,
    stroke_pipeline: wgpu::RenderPipeline,
    stroke_instances: wgpu::Buffer,
    quad_bind_layout: wgpu::BindGroupLayout,
    composite_bind_layout: wgpu::BindGroupLayout,
    quad_instances: wgpu::Buffer,
    stop_buffer: wgpu::Buffer,
    text_instances: wgpu::Buffer,
    image_instances: wgpu::Buffer,
    image_views: Vec<wgpu::TextureView>,
    atlas_view: wgpu::TextureView,
    sampler: wgpu::Sampler,
}

fn begin_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    view: &'a wgpu::TextureView,
    stencil: &'a wgpu::TextureView,
    clear: Option<wgpu::Color>,
    stencil_clear: bool,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("rih-gpu pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            ops: wgpu::Operations {
                load: match clear {
                    Some(color) => wgpu::LoadOp::Clear(color),
                    None => wgpu::LoadOp::Load,
                },
                store: wgpu::StoreOp::Store,
            },
            depth_slice: None,
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: stencil,
            depth_ops: None,
            stencil_ops: Some(wgpu::Operations {
                load: if stencil_clear {
                    wgpu::LoadOp::Clear(0)
                } else {
                    wgpu::LoadOp::Load
                },
                store: wgpu::StoreOp::Store,
            }),
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

fn quad_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    screen: &wgpu::Buffer,
    stops: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("rih-gpu quad bind"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: screen.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: stops.as_entire_binding(),
            },
        ],
    })
}

fn composite_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    screen: &wgpu::Buffer,
    texture: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("rih-gpu composite bind"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: screen.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(texture),
            },
        ],
    })
}

fn cast_f32_slice(values: &[f32]) -> &[u8] {
    // SAFETY: f32 has no invalid bit patterns and is 4-byte aligned.
    unsafe {
        std::slice::from_raw_parts(values.as_ptr().cast::<u8>(), std::mem::size_of_val(values))
    }
}

/// Flattens the supported commands into a plan: quads in paint order, with
/// translucent layers kept as groups so they composite with group opacity.
fn flatten(list: &DisplayList) -> (Vec<Plan>, Vec<(Color, f32)>) {
    struct Frame {
        opacity: f32,
        clip: Option<Rect>,
        plans: Vec<Plan>,
    }

    /// Pops one frame, folding it into its parent: translucent frames become a
    /// composited group, opaque frames merge their children directly.
    fn pop(frames: &mut Vec<Frame>) {
        let frame = frames.pop().expect("root frame is never popped");
        let plans = if frame.opacity < 1.0 {
            let bounds = plan_bounds(&frame.plans).map(|bounds| match frame.clip {
                Some(clip) => bounds.intersect(&clip).unwrap_or(Rect::ZERO),
                None => bounds,
            });
            match bounds {
                Some(bounds) if bounds.size.width > 0.0 && bounds.size.height > 0.0 => {
                    vec![Plan::Layer {
                        opacity: frame.opacity,
                        bounds: Some(bounds),
                        children: frame.plans,
                    }]
                }
                _ => Vec::new(),
            }
        } else {
            frame.plans
        };
        frames
            .last_mut()
            .expect("caller ensures a parent frame")
            .plans
            .extend(plans);
    }

    let mut stops: Vec<(Color, f32)> = Vec::new();
    let mut frames = vec![Frame {
        opacity: 1.0,
        clip: None,
        plans: Vec::new(),
    }];
    let mut clips: Vec<Rect> = Vec::new();
    let mut transforms: Vec<Transform2D> = vec![Transform2D::IDENTITY];

    for command in list.commands() {
        let transform = *transforms.last().unwrap_or(&Transform2D::IDENTITY);
        match command {
            DrawCommand::FillRect {
                rect,
                brush,
                radius,
                border,
                shadows,
                backdrop,
            } => {
                let scissor = current_clip(&clips);
                let Some(device_rect) = transform_rect(*rect, transform) else {
                    continue;
                };
                let scale = transform.m[0].min(transform.m[3]);
                // Shadows paint behind the fill, like the software rasterizer.
                for shadow in shadows {
                    let local = Rect::new(
                        rect.origin.x + shadow.offset_x - shadow.spread,
                        rect.origin.y + shadow.offset_y - shadow.spread,
                        rect.size.width + shadow.spread * 2.0,
                        rect.size.height + shadow.spread * 2.0,
                    );
                    let Some(shape) = transform_rect(local, transform) else {
                        continue;
                    };
                    let sigma = (shadow.blur_radius * 0.5 * scale).max(0.0);
                    let outset = sigma * 3.0 + 0.5;
                    let paint = Rect::new(
                        shape.origin.x - outset,
                        shape.origin.y - outset,
                        shape.size.width + outset * 2.0,
                        shape.size.height + outset * 2.0,
                    );
                    if let Some(clip) = scissor {
                        if paint.intersect(&clip).is_none() {
                            continue;
                        }
                    }
                    frames
                        .last_mut()
                        .expect("root frame is always present")
                        .plans
                        .push(Plan::Quad(Quad {
                            rect: paint,
                            radii: [
                                (radius.top_left + shadow.spread).max(0.0),
                                (radius.top_right + shadow.spread).max(0.0),
                                (radius.bottom_right + shadow.spread).max(0.0),
                                (radius.bottom_left + shadow.spread).max(0.0),
                            ],
                            brush: QuadBrush::Shadow {
                                color: shadow.color,
                                shape,
                                sigma,
                            },
                            border: None,
                            scissor,
                        }));
                }

                // Backdrop blur reads the content painted so far, before the fill.
                if let Some(filter) = backdrop {
                    if filter.blur_radius.is_finite() && filter.blur_radius > 0.0 {
                        let sigma = filter.blur_radius * 0.5 * scale;
                        let visible = match scissor {
                            Some(clip) => device_rect.intersect(&clip),
                            None => Some(device_rect),
                        };
                        if sigma.is_finite() && sigma > 0.0 && visible.is_some() {
                            frames
                                .last_mut()
                                .expect("root frame is always present")
                                .plans
                                .push(Plan::Backdrop(BackdropQuad {
                                    rect: device_rect,
                                    radii: radii(*radius),
                                    sigma,
                                    scissor,
                                }));
                        }
                    }
                }

                let Some(brush) = quad_brush(brush, &mut stops) else {
                    continue;
                };
                let visible = match scissor {
                    Some(clip) => device_rect.intersect(&clip),
                    None => Some(device_rect),
                };
                if visible.is_none() {
                    continue;
                }
                frames
                    .last_mut()
                    .expect("root frame is always present")
                    .plans
                    .push(Plan::Quad(Quad {
                        rect: device_rect,
                        radii: radii(*radius),
                        brush,
                        border: border.map(|border| (border.width, border.color)),
                        scissor,
                    }));
            }
            DrawCommand::DrawTextLayout {
                origin,
                layout,
                color,
                ..
            } => {
                let mut glyphs = Vec::new();
                for line in &layout.lines {
                    for run in &line.runs {
                        for glyph in &run.glyphs {
                            let Some(raster) = &glyph.raster else {
                                continue;
                            };
                            let rect = Rect::new(
                                origin.x + glyph.origin.x + raster.offset.x,
                                origin.y + line.baseline + glyph.origin.y + raster.offset.y,
                                raster.width as f32,
                                raster.height as f32,
                            );
                            let Some(rect) = transform_rect(rect, transform) else {
                                continue;
                            };
                            if let Some(clip) = current_clip(&clips) {
                                if rect.intersect(&clip).is_none() {
                                    continue;
                                }
                            }
                            glyphs.push(GlyphQuad {
                                rect,
                                color: *color,
                                raster: raster.clone(),
                            });
                        }
                    }
                }
                if !glyphs.is_empty() {
                    frames
                        .last_mut()
                        .expect("root frame is always present")
                        .plans
                        .push(Plan::Text(glyphs));
                }
            }
            DrawCommand::DrawText {
                origin,
                text,
                color,
                font_size,
            } => {
                // The bitmap fallback is drawn as solid pixel quads with the same
                // 5x7 geometry the software rasterizer uses, so the two stay equal.
                let font_size = *font_size;
                if !origin.x.is_finite()
                    || !origin.y.is_finite()
                    || !font_size.is_finite()
                    || font_size <= 0.0
                {
                    continue;
                }
                let scissor = current_clip(&clips);
                let scale = font_size / 7.0;
                let advance = 6.0 * scale;
                let line_height = 9.0 * scale;
                let mut pen_x = origin.x;
                let mut pen_y = origin.y;
                for character in text.chars() {
                    match character {
                        '\n' => {
                            pen_x = origin.x;
                            pen_y += line_height;
                            if let Some(clip) = scissor {
                                if pen_y >= clip.max_y() + font_size {
                                    break;
                                }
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
                    for (row, bits) in rih_render::raster::glyph_rows(character)
                        .into_iter()
                        .enumerate()
                    {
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
                            let Some(rect) = transform_rect(rect, transform) else {
                                continue;
                            };
                            if let Some(clip) = scissor {
                                if rect.intersect(&clip).is_none() {
                                    continue;
                                }
                            }
                            frames
                                .last_mut()
                                .expect("root frame is always present")
                                .plans
                                .push(Plan::Quad(Quad {
                                    rect,
                                    radii: [0.0; 4],
                                    brush: QuadBrush::Solid(*color),
                                    border: None,
                                    scissor,
                                }));
                        }
                    }
                    pen_x += advance;
                }
            }
            DrawCommand::FillPath { path, brush } => {
                let Some(brush) = quad_brush(brush, &mut stops) else {
                    continue;
                };
                let mut triangles: Vec<[Point; 3]> = Vec::new();
                let mut bounds: Option<Rect> = None;
                for contour in rih_render::flattened_contours(path) {
                    let mut points: Vec<Point> = Vec::with_capacity(contour.len());
                    for point in &contour {
                        if let Some(point) = transform_point(transform, *point) {
                            points.push(point);
                        }
                    }
                    if points.len() < 3 {
                        continue;
                    }
                    for point in &points {
                        let rect = Rect::new(point.x, point.y, 0.0, 0.0);
                        bounds = Some(match bounds {
                            Some(current) => union_rects(current, rect),
                            None => rect,
                        });
                    }
                    // Fan triangulation; the stencil's even-odd invert handles
                    // concave and self-intersecting contours.
                    for index in 1..points.len() - 1 {
                        triangles.push([points[0], points[index], points[index + 1]]);
                    }
                }
                let Some(bounds) = bounds else {
                    continue;
                };
                let scissor = current_clip(&clips);
                let visible = match scissor {
                    Some(clip) => bounds.intersect(&clip),
                    None => Some(bounds),
                };
                if visible.is_none() || triangles.is_empty() {
                    continue;
                }
                frames
                    .last_mut()
                    .expect("root frame is always present")
                    .plans
                    .push(Plan::Path(PathQuad {
                        bounds,
                        brush,
                        scissor,
                        triangles,
                    }));
            }
            DrawCommand::StrokePath { path, color, width } => {
                if !width.is_finite() || *width <= 0.0 || !color.a.is_finite() || color.a <= 0.0 {
                    continue;
                }
                let scale = transform.m[0].min(transform.m[3]).max(0.0);
                let half_width = width * 0.5 * scale;
                if half_width <= 0.0 {
                    continue;
                }
                let scissor = current_clip(&clips);
                let mut segments = Vec::new();
                for contour in rih_render::flattened_contours_with_closure(path) {
                    let points: Vec<Point> = contour
                        .points
                        .iter()
                        .filter_map(|point| transform_point(transform, *point))
                        .collect();
                    if points.len() < 2 {
                        continue;
                    }
                    let mut push = |from: Point, to: Point| {
                        if let Some(clip) = scissor {
                            let bounds = Rect::new(
                                from.x.min(to.x) - half_width - 1.0,
                                from.y.min(to.y) - half_width - 1.0,
                                (from.x - to.x).abs() + (half_width + 1.0) * 2.0,
                                (from.y - to.y).abs() + (half_width + 1.0) * 2.0,
                            );
                            if bounds.intersect(&clip).is_none() {
                                return;
                            }
                        }
                        segments.push(StrokeSegment {
                            from,
                            to,
                            half_width,
                            color: *color,
                            scissor,
                        });
                    };
                    for pair in points.windows(2) {
                        push(pair[0], pair[1]);
                    }
                    if contour.closed {
                        push(points[points.len() - 1], points[0]);
                    }
                }
                if !segments.is_empty() {
                    frames
                        .last_mut()
                        .expect("root frame is always present")
                        .plans
                        .push(Plan::Stroke(segments));
                }
            }
            DrawCommand::PushClip { rect, radius } => {
                let rect = transform_rect(*rect, transform).unwrap_or(Rect::ZERO);
                clips.push(match current_clip(&clips) {
                    Some(clip) => clip.intersect(&rect).unwrap_or(Rect::ZERO),
                    None => rect,
                });
                let scale = transform.m[0].min(transform.m[3]).max(0.0);
                frames
                    .last_mut()
                    .expect("root frame is always present")
                    .plans
                    .push(Plan::PushClipMask(ClipMask {
                        rect,
                        radii: [
                            radius.top_left.max(0.0) * scale,
                            radius.top_right.max(0.0) * scale,
                            radius.bottom_right.max(0.0) * scale,
                            radius.bottom_left.max(0.0) * scale,
                        ],
                    }));
            }
            DrawCommand::DrawImage {
                rect,
                image,
                radius,
                opacity,
            } => {
                let Some(rect) = transform_rect(*rect, transform) else {
                    continue;
                };
                if !opacity.is_finite() || *opacity <= 0.0 {
                    continue;
                }
                let scissor = current_clip(&clips);
                let visible = match scissor {
                    Some(clip) => rect.intersect(&clip),
                    None => Some(rect),
                };
                if visible.is_none() {
                    continue;
                }
                frames
                    .last_mut()
                    .expect("root frame is always present")
                    .plans
                    .push(Plan::Image(ImageQuad {
                        rect,
                        radii: radii(*radius),
                        opacity: opacity.clamp(0.0, 1.0),
                        image: std::sync::Arc::clone(image),
                        scissor,
                    }));
            }
            DrawCommand::PopClip => {
                clips.pop();
                frames
                    .last_mut()
                    .expect("root frame is always present")
                    .plans
                    .push(Plan::PopClipMask);
            }
            DrawCommand::PushLayer {
                opacity,
                transform: local,
            } => {
                transforms.push(compose(transform, *local));
                let opacity = if opacity.is_finite() {
                    opacity.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                frames.push(Frame {
                    opacity,
                    clip: current_clip(&clips),
                    plans: Vec::new(),
                });
            }
            DrawCommand::PopLayer => {
                if transforms.len() > 1 {
                    transforms.pop();
                }
                pop(&mut frames);
            }
        }
    }

    // Unclosed layers composite while unwinding, like the software rasterizer.
    while frames.len() > 1 {
        pop(&mut frames);
    }
    (frames.pop().expect("root frame").plans, stops)
}

fn union_rects(a: Rect, b: Rect) -> Rect {
    Rect::new(
        a.min_x().min(b.min_x()),
        a.min_y().min(b.min_y()),
        a.max_x().max(b.max_x()) - a.min_x().min(b.min_x()),
        a.max_y().max(b.max_y()) - a.min_y().min(b.min_y()),
    )
}

fn plan_bounds(plans: &[Plan]) -> Option<Rect> {
    let mut bounds: Option<Rect> = None;
    let mut include = |rect: Rect| {
        bounds = Some(match bounds {
            Some(current) => union_rects(current, rect),
            None => rect,
        });
    };
    for plan in plans {
        match plan {
            Plan::Quad(quad) => include(quad.rect),
            Plan::Text(glyphs) => {
                for glyph in glyphs {
                    include(glyph.rect);
                }
            }
            Plan::Image(image) => include(image.rect),
            Plan::Path(path) => include(path.bounds),
            Plan::Backdrop(backdrop) => include(backdrop.rect),
            Plan::Stroke(segments) => {
                for segment in segments {
                    include(Rect::new(
                        segment.from.x.min(segment.to.x) - segment.half_width,
                        segment.from.y.min(segment.to.y) - segment.half_width,
                        (segment.from.x - segment.to.x).abs() + segment.half_width * 2.0,
                        (segment.from.y - segment.to.y).abs() + segment.half_width * 2.0,
                    ));
                }
            }
            Plan::Layer { bounds, .. } => {
                if let Some(rect) = bounds {
                    include(*rect);
                }
            }
            Plan::PushClipMask(_) | Plan::PopClipMask => {}
        }
    }
    bounds
}

fn collect_quads<'a>(plans: &'a [Plan], quads: &mut Vec<&'a Quad>) {
    for plan in plans {
        match plan {
            Plan::Quad(quad) => quads.push(quad),
            Plan::PushClipMask(_) | Plan::PopClipMask => {}
            Plan::Text(_)
            | Plan::Image(_)
            | Plan::Path(_)
            | Plan::Backdrop(_)
            | Plan::Stroke(_) => {}
            Plan::Layer { children, .. } => collect_quads(children, quads),
        }
    }
}

fn collect_glyphs<'a>(plans: &'a [Plan], glyphs: &mut Vec<&'a GlyphQuad>) {
    for plan in plans {
        match plan {
            Plan::Quad(_)
            | Plan::Image(_)
            | Plan::Path(_)
            | Plan::Backdrop(_)
            | Plan::Stroke(_)
            | Plan::PushClipMask(_)
            | Plan::PopClipMask => {}
            Plan::Text(group) => glyphs.extend(group.iter()),
            Plan::Layer { children, .. } => collect_glyphs(children, glyphs),
        }
    }
}

fn collect_images<'a>(plans: &'a [Plan], images: &mut Vec<&'a ImageQuad>) {
    for plan in plans {
        match plan {
            Plan::Quad(_)
            | Plan::Text(_)
            | Plan::Path(_)
            | Plan::Backdrop(_)
            | Plan::Stroke(_)
            | Plan::PushClipMask(_)
            | Plan::PopClipMask => {}
            Plan::Image(image) => images.push(image),
            Plan::Layer { children, .. } => collect_images(children, images),
        }
    }
}

fn collect_strokes<'a>(plans: &'a [Plan], segments: &mut Vec<&'a StrokeSegment>) {
    for plan in plans {
        match plan {
            Plan::Stroke(group) => segments.extend(group.iter()),
            Plan::Layer { children, .. } => collect_strokes(children, segments),
            _ => {}
        }
    }
}

fn scissor_pixels(clip: Rect, origin: Point, size: (u32, u32)) -> Option<(u32, u32, u32, u32)> {
    if !clip.origin.x.is_finite()
        || !clip.origin.y.is_finite()
        || !clip.size.width.is_finite()
        || !clip.size.height.is_finite()
    {
        return None;
    }
    let x0 = (clip.min_x() - origin.x).floor().max(0.0) as u32;
    let y0 = (clip.min_y() - origin.y).floor().max(0.0) as u32;
    let x1 = ((clip.max_x() - origin.x).ceil().max(0.0) as u32).min(size.0);
    let y1 = ((clip.max_y() - origin.y).ceil().max(0.0) as u32).min(size.1);
    (x0 < x1 && y0 < y1).then_some((x0, y0, x1 - x0, y1 - y0))
}

fn current_clip(clips: &[Rect]) -> Option<Rect> {
    clips.last().copied()
}

/// The innermost clip's rounded mask, when it actually has rounding.
fn active_mask(masks: &[ClipMask]) -> Option<ClipMask> {
    masks
        .last()
        .copied()
        .filter(|mask| mask.radii.iter().any(|radius| *radius > 0.0))
}

/// Maps a brush onto the GPU subset: solid colors and gradients.
/// Gradient stops are appended to `stops` and referenced by index.
fn quad_brush(brush: &Brush, stops: &mut Vec<(Color, f32)>) -> Option<QuadBrush> {
    match brush {
        Brush::Solid(color) => {
            (color.a.is_finite() && color.a > 0.0).then_some(QuadBrush::Solid(*color))
        }
        Brush::LinearGradient(gradient) => {
            let (stop_start, stop_count) = push_stops(stops, &gradient.stops)?;
            Some(QuadBrush::Gradient {
                kind: 1.0,
                geometry: [
                    gradient.start.x,
                    gradient.start.y,
                    gradient.end.x,
                    gradient.end.y,
                ],
                stop_start,
                stop_count,
            })
        }
        Brush::RadialGradient(gradient) => {
            let (stop_start, stop_count) = push_stops(stops, &gradient.stops)?;
            Some(QuadBrush::Gradient {
                kind: 2.0,
                geometry: [gradient.center.x, gradient.center.y, gradient.radius, 0.0],
                stop_start,
                stop_count,
            })
        }
    }
}

/// Appends a gradient's stops and returns their (start, count) range.
/// Empty gradients and ones with more stops than the shader supports are skipped.
fn push_stops(
    stops: &mut Vec<(Color, f32)>,
    source: &[rih_render::GradientStop],
) -> Option<(u32, u32)> {
    const MAX_STOPS: usize = 32;
    if source.is_empty() || source.len() > MAX_STOPS {
        return None;
    }
    let start = u32::try_from(stops.len()).ok()?;
    stops.extend(source.iter().map(|stop| (stop.color, stop.offset)));
    Some((start, source.len() as u32))
}

fn radii(radius: BorderRadius) -> [f32; 4] {
    [
        radius.top_left.max(0.0),
        radius.top_right.max(0.0),
        radius.bottom_right.max(0.0),
        radius.bottom_left.max(0.0),
    ]
}

/// Applies an affine transform to a point; `None` for non-finite results.
fn transform_point(transform: Transform2D, point: Point) -> Option<Point> {
    let [a, b, c, d, tx, ty] = transform.m;
    if !transform.m.iter().all(|value| value.is_finite()) {
        return None;
    }
    let transformed = Point::new(
        a * point.x + c * point.y + tx,
        b * point.x + d * point.y + ty,
    );
    (transformed.x.is_finite() && transformed.y.is_finite()).then_some(transformed)
}

/// Applies an axis-aligned affine transform to a rectangle; `None` for rotation,
/// shear or non-finite transforms, which this slice does not implement.
fn transform_rect(rect: Rect, transform: Transform2D) -> Option<Rect> {
    let [a, b, c, d, tx, ty] = transform.m;
    if !transform.m.iter().all(|value| value.is_finite())
        || b.abs() > f32::EPSILON
        || c.abs() > f32::EPSILON
        || a <= 0.0
        || d <= 0.0
    {
        return None;
    }
    let origin = Point::new(rect.origin.x * a + tx, rect.origin.y * d + ty);
    Some(Rect::new(
        origin.x,
        origin.y,
        rect.size.width * a,
        rect.size.height * d,
    ))
}

fn compose(parent: Transform2D, local: Transform2D) -> Transform2D {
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

const QUAD_SHADER: &str = r#"
struct Screen {
    size: vec2<f32>,
    origin: vec2<f32>,
    clip_rect: vec4<f32>,
    clip_radii: vec4<f32>,
    clip_flags: vec4<f32>,
};fn clip_coverage(position: vec2<f32>) -> f32 {
    if (screen.clip_flags.x < 0.5) {
        return 1.0;
    }
    let half_size = screen.clip_rect.zw * 0.5;
    let p = position - (screen.clip_rect.xy + half_size);
    var radius = screen.clip_radii.x;
    if (p.x > 0.0 && p.y > 0.0) {
        radius = screen.clip_radii.z;
    } else if (p.x < 0.0 && p.y > 0.0) {
        radius = screen.clip_radii.w;
    } else if (p.x > 0.0 && p.y < 0.0) {
        radius = screen.clip_radii.y;
    }
    let d = abs(p) - half_size + vec2<f32>(radius);
    let distance = min(max(d.x, d.y), 0.0) + length(max(d, vec2<f32>(0.0))) - radius;
    return clamp(0.5 - distance, 0.0, 1.0);
}

@group(0) @binding(0) var<uniform> screen: Screen;

fn corner(index: u32) -> vec2<f32> {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    return corners[index];
}

struct Stop {
    color: vec4<f32>,
    offset: f32,
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
};
@group(0) @binding(3) var<storage, read> stops: array<Stop>;

/// Interpolates the gradient stops `[start, start + count)` at `t`, clamping at
/// the ends exactly like the software rasterizer.
fn sample_stops(t: f32, start: u32, count: u32) -> vec4<f32> {
    if (count == 0u) {
        return vec4<f32>(0.0);
    }
    if (count == 1u || t <= stops[start].offset) {
        return stops[start].color;
    }
    var color = stops[start].color;
    for (var index = 1u; index < count; index = index + 1u) {
        let stop = stops[start + index];
        if (t <= stop.offset) {
            let previous = stops[start + index - 1u];
            let span = max(stop.offset - previous.offset, 1e-6);
            return mix(previous.color, stop.color, (t - previous.offset) / span);
        }
        color = stop.color;
    }
    return color;
}

fn to_ndc(position: vec2<f32>) -> vec4<f32> {
    let local = position - screen.origin;
    return vec4<f32>(
        local.x / screen.size.x * 2.0 - 1.0,
        1.0 - local.y / screen.size.y * 2.0,
        0.0,
        1.0,
    );
}

struct QuadInstance {
    @location(0) rect: vec4<f32>,
    @location(1) radii: vec4<f32>,
    @location(2) color_a: vec4<f32>,
    @location(3) color_b: vec4<f32>,
    @location(4) geometry: vec4<f32>,
    @location(5) params: vec4<f32>,
    @location(6) border_color: vec4<f32>,
};

struct QuadOut {
    @builtin(position) position: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) half_size: vec2<f32>,
    @location(3) radii: vec4<f32>,
    @location(4) color_a: vec4<f32>,
    @location(5) color_b: vec4<f32>,
    @location(6) geometry: vec4<f32>,
    @location(7) params: vec4<f32>,
    @location(8) border_color: vec4<f32>,
};

@vertex
fn vs_quad(@builtin(vertex_index) vertex_index: u32, instance: QuadInstance) -> QuadOut {
    let corner = corner(vertex_index);
    let size = instance.rect.zw - instance.rect.xy;
    let position = instance.rect.xy + corner * size;
    var out: QuadOut;
    out.position = to_ndc(position);
    out.local = corner * size;
    out.uv = corner;
    out.half_size = size * 0.5;
    out.radii = instance.radii;
    out.color_a = instance.color_a;
    out.color_b = instance.color_b;
    out.geometry = instance.geometry;
    out.params = instance.params;
    out.border_color = instance.border_color;
    return out;
}

@fragment
fn fs_quad(in: QuadOut) -> @location(0) vec4<f32> {
    let kind = in.params.x;
    // Shadows evaluate the SDF against their own shape rect, not the paint bounds.
    var p = in.local - in.half_size;
    var half_size = in.half_size;
    if (kind > 2.5) {
        let shape_min = in.geometry.xy;
        let shape_max = in.geometry.zw;
        p = in.local - (shape_min + shape_max) * 0.5;
        half_size = (shape_max - shape_min) * 0.5;
    }

    var radius = in.radii.x;
    if (p.x > 0.0 && p.y > 0.0) {
        radius = in.radii.z;
    } else if (p.x < 0.0 && p.y > 0.0) {
        radius = in.radii.w;
    } else if (p.x > 0.0 && p.y < 0.0) {
        radius = in.radii.y;
    }
    let d = abs(p) - half_size + vec2<f32>(radius);
    let distance = min(max(d.x, d.y), 0.0) + length(max(d, vec2<f32>(0.0))) - radius;

    if (kind > 2.5) {
        // Exponential falloff outside the shadow shape, matching the software SDF.
        let sigma = in.params.y;
        var falloff = 1.0;
        if (distance > 0.0 && sigma > 0.0) {
            falloff = exp(-0.5 * (distance / sigma) * (distance / sigma));
        }
        let shadow = in.color_a;
        let alpha = shadow.a * falloff * clip_coverage(in.position.xy);
        if (alpha <= 0.0) {
            discard;
        }
        return vec4<f32>(shadow.rgb, alpha);
    }

    let coverage = clamp(0.5 - distance, 0.0, 1.0);
    var color = in.color_a;
    if (kind > 0.5) {
        var t = 0.0;
        if (kind < 1.5) {
            let start = in.geometry.xy;
            let direction = in.geometry.zw - start;
            let length_squared = dot(direction, direction);
            if (length_squared > 0.0) {
                t = clamp(dot(in.uv - start, direction) / length_squared, 0.0, 1.0);
            }
        } else {
            let center = in.geometry.xy;
            let gradient_radius = in.geometry.z;
            if (gradient_radius > 0.0) {
                t = clamp(length(in.uv - center) / gradient_radius, 0.0, 1.0);
            }
        }
        color = sample_stops(t, u32(in.params.y), u32(in.params.z));
    }

    // Border: an inward stroke of `width`, composited over the fill exactly like
    // the software rasterizer (inner shape inset by the width, its own AA).
    let border_width = in.params.w;
    if (border_width > 0.0) {
        let inner_half = half_size - vec2<f32>(border_width);
        var border_coverage = coverage;
        if (inner_half.x > 0.0 && inner_half.y > 0.0) {
            let inner_radius = max(radius - border_width, 0.0);
            let inner_d = abs(p) - inner_half + vec2<f32>(inner_radius);
            let inner_distance = min(max(inner_d.x, inner_d.y), 0.0)
                + length(max(inner_d, vec2<f32>(0.0)))
                - inner_radius;
            border_coverage = coverage * clamp(inner_distance + 0.5, 0.0, 1.0);
        }
        let stroke = in.border_color;
        let stroke_alpha = stroke.a * border_coverage;
        let fill_alpha = color.a * coverage;
        let out_alpha = stroke_alpha + fill_alpha * (1.0 - stroke_alpha);
        if (out_alpha <= 0.0) {
            discard;
        }
        let out_rgb = (stroke.rgb * stroke_alpha
            + color.rgb * fill_alpha * (1.0 - stroke_alpha)) / out_alpha;
        return vec4<f32>(out_rgb, out_alpha * clip_coverage(in.position.xy));
    }

    color.a = color.a * coverage * clip_coverage(in.position.xy);
    if (color.a <= 0.0) {
        discard;
    }
    return color;
}
"#;

const TEXT_SHADER: &str = r#"
struct Screen {
    size: vec2<f32>,
    origin: vec2<f32>,
    clip_rect: vec4<f32>,
    clip_radii: vec4<f32>,
    clip_flags: vec4<f32>,
};fn clip_coverage(position: vec2<f32>) -> f32 {
    if (screen.clip_flags.x < 0.5) {
        return 1.0;
    }
    let half_size = screen.clip_rect.zw * 0.5;
    let p = position - (screen.clip_rect.xy + half_size);
    var radius = screen.clip_radii.x;
    if (p.x > 0.0 && p.y > 0.0) {
        radius = screen.clip_radii.z;
    } else if (p.x < 0.0 && p.y > 0.0) {
        radius = screen.clip_radii.w;
    } else if (p.x > 0.0 && p.y < 0.0) {
        radius = screen.clip_radii.y;
    }
    let d = abs(p) - half_size + vec2<f32>(radius);
    let distance = min(max(d.x, d.y), 0.0) + length(max(d, vec2<f32>(0.0))) - radius;
    return clamp(0.5 - distance, 0.0, 1.0);
}

@group(0) @binding(0) var<uniform> screen: Screen;
@group(0) @binding(1) var text_sampler: sampler;
@group(0) @binding(2) var text_atlas: texture_2d<f32>;

fn corner(index: u32) -> vec2<f32> {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    return corners[index];
}

struct TextInstance {
    @location(0) rect: vec4<f32>,
    @location(1) uv: vec4<f32>,
    @location(2) color: vec4<f32>,
};

struct TextOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_text(@builtin(vertex_index) vertex_index: u32, instance: TextInstance) -> TextOut {
    let c = corner(vertex_index);
    let position = instance.rect.xy + c * (instance.rect.zw - instance.rect.xy);
    let local = position - screen.origin;
    var out: TextOut;
    out.position = vec4<f32>(
        local.x / screen.size.x * 2.0 - 1.0,
        1.0 - local.y / screen.size.y * 2.0,
        0.0,
        1.0,
    );
    out.uv = mix(instance.uv.xy, instance.uv.zw, c);
    out.color = instance.color;
    return out;
}

@fragment
fn fs_text(in: TextOut) -> @location(0) vec4<f32> {
    let coverage = textureSample(text_atlas, text_sampler, in.uv).r;
    var color = in.color;
    color.a = color.a * coverage * clip_coverage(in.position.xy);
    if (color.a <= 0.0) {
        discard;
    }
    return color;
}
"#;

const PATH_SHADER: &str = r#"
struct Screen {
    size: vec2<f32>,
    origin: vec2<f32>,
    clip_rect: vec4<f32>,
    clip_radii: vec4<f32>,
    clip_flags: vec4<f32>,
};fn clip_coverage(position: vec2<f32>) -> f32 {
    if (screen.clip_flags.x < 0.5) {
        return 1.0;
    }
    let half_size = screen.clip_rect.zw * 0.5;
    let p = position - (screen.clip_rect.xy + half_size);
    var radius = screen.clip_radii.x;
    if (p.x > 0.0 && p.y > 0.0) {
        radius = screen.clip_radii.z;
    } else if (p.x < 0.0 && p.y > 0.0) {
        radius = screen.clip_radii.w;
    } else if (p.x > 0.0 && p.y < 0.0) {
        radius = screen.clip_radii.y;
    }
    let d = abs(p) - half_size + vec2<f32>(radius);
    let distance = min(max(d.x, d.y), 0.0) + length(max(d, vec2<f32>(0.0))) - radius;
    return clamp(0.5 - distance, 0.0, 1.0);
}

@group(0) @binding(0) var<uniform> screen: Screen;

@vertex
fn vs_path(@location(0) position: vec2<f32>) -> @builtin(position) vec4<f32> {
    let local = position - screen.origin;
    return vec4<f32>(
        local.x / screen.size.x * 2.0 - 1.0,
        1.0 - local.y / screen.size.y * 2.0,
        0.0,
        1.0,
    );
}

@fragment
fn fs_path() -> @location(0) vec4<f32> {
    // The color target is write-masked off; only the stencil operation matters.
    return vec4<f32>(0.0, 0.0, 0.0, 0.0);
}
"#;

const STROKE_SHADER: &str = r#"
struct Screen {
    size: vec2<f32>,
    origin: vec2<f32>,
    clip_rect: vec4<f32>,
    clip_radii: vec4<f32>,
    clip_flags: vec4<f32>,
};fn clip_coverage(position: vec2<f32>) -> f32 {
    if (screen.clip_flags.x < 0.5) {
        return 1.0;
    }
    let half_size = screen.clip_rect.zw * 0.5;
    let p = position - (screen.clip_rect.xy + half_size);
    var radius = screen.clip_radii.x;
    if (p.x > 0.0 && p.y > 0.0) {
        radius = screen.clip_radii.z;
    } else if (p.x < 0.0 && p.y > 0.0) {
        radius = screen.clip_radii.w;
    } else if (p.x > 0.0 && p.y < 0.0) {
        radius = screen.clip_radii.y;
    }
    let d = abs(p) - half_size + vec2<f32>(radius);
    let distance = min(max(d.x, d.y), 0.0) + length(max(d, vec2<f32>(0.0))) - radius;
    return clamp(0.5 - distance, 0.0, 1.0);
}

@group(0) @binding(0) var<uniform> screen: Screen;

fn corner(index: u32) -> vec2<f32> {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    return corners[index];
}

struct StrokeInstance {
    @location(0) segment: vec4<f32>,
    @location(1) params: vec4<f32>,
    @location(2) color: vec4<f32>,
};

struct StrokeOut {
    @builtin(position) position: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) segment: vec4<f32>,
    @location(2) half_width: f32,
    @location(3) color: vec4<f32>,
};

@vertex
fn vs_stroke(@builtin(vertex_index) vertex_index: u32, instance: StrokeInstance) -> StrokeOut {
    let start = instance.segment.xy;
    let to = instance.segment.zw;
    let half_width = instance.params.x;
    let padding = half_width + 1.0;
    let min_corner = min(start, to) - vec2<f32>(padding);
    let max_corner = max(start, to) + vec2<f32>(padding);
    let c = corner(vertex_index);
    let position = min_corner + c * (max_corner - min_corner);
    let local_position = position - screen.origin;
    var out: StrokeOut;
    out.position = vec4<f32>(
        local_position.x / screen.size.x * 2.0 - 1.0,
        1.0 - local_position.y / screen.size.y * 2.0,
        0.0,
        1.0,
    );
    out.local = position;
    out.segment = instance.segment;
    out.half_width = half_width;
    out.color = instance.color;
    return out;
}

@fragment
fn fs_stroke(in: StrokeOut) -> @location(0) vec4<f32> {
    // Distance to the segment gives round caps and joins for free.
    let start = in.segment.xy;
    let to = in.segment.zw;
    let direction = to - start;
    let length_squared = dot(direction, direction);
    var t = 0.0;
    if (length_squared > 0.0) {
        t = clamp(dot(in.local - start, direction) / length_squared, 0.0, 1.0);
    }
    let closest = start + direction * t;
    let distance = length(in.local - closest);
    let coverage = clamp(in.half_width + 0.5 - distance, 0.0, 1.0);
    var color = in.color;
    color.a = color.a * coverage * clip_coverage(in.position.xy);
    if (color.a <= 0.0) {
        discard;
    }
    return color;
}
"#;

const BLUR_SHADER: &str = r#"struct BlurParams {
    direction: vec2<f32>,
    radius: f32,
    _pad: f32,
    size: vec2<f32>,
};
@group(0) @binding(0) var<uniform> params: BlurParams;
@group(0) @binding(1) var blur_sampler: sampler;
@group(0) @binding(2) var blur_source: texture_2d<f32>;

struct BlurOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_blur(@builtin(vertex_index) vertex_index: u32) -> BlurOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, 1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(1.0, -1.0),
    );
    let c = corners[vertex_index];
    var out: BlurOut;
    out.position = vec4<f32>(c, 0.0, 1.0);
    out.uv = vec2<f32>((c.x + 1.0) * 0.5, (1.0 - c.y) * 0.5);
    return out;
}

@fragment
fn fs_blur(in: BlurOut) -> @location(0) vec4<f32> {
    // Box average along one axis with edge clamping, like the software blur.
    let pixel = floor(in.uv * params.size);
    let radius = i32(params.radius);
    var sum = vec4<f32>(0.0);
    var count = 0.0;
    for (var offset = -radius; offset <= radius; offset = offset + 1) {
        var sample_pixel = pixel + vec2<f32>(0.5);
        if (params.direction.x > 0.5) {
            sample_pixel.x = clamp(pixel.x + f32(offset), 0.0, params.size.x - 1.0) + 0.5;
        } else {
            sample_pixel.y = clamp(pixel.y + f32(offset), 0.0, params.size.y - 1.0) + 0.5;
        }
        sum += textureSample(blur_source, blur_sampler, sample_pixel / params.size);
        count += 1.0;
    }
    return sum / count;
}
"#;

const BACKDROP_SHADER: &str = r#"
struct Screen {
    size: vec2<f32>,
    origin: vec2<f32>,
    clip_rect: vec4<f32>,
    clip_radii: vec4<f32>,
    clip_flags: vec4<f32>,
};fn clip_coverage(position: vec2<f32>) -> f32 {
    if (screen.clip_flags.x < 0.5) {
        return 1.0;
    }
    let half_size = screen.clip_rect.zw * 0.5;
    let p = position - (screen.clip_rect.xy + half_size);
    var radius = screen.clip_radii.x;
    if (p.x > 0.0 && p.y > 0.0) {
        radius = screen.clip_radii.z;
    } else if (p.x < 0.0 && p.y > 0.0) {
        radius = screen.clip_radii.w;
    } else if (p.x > 0.0 && p.y < 0.0) {
        radius = screen.clip_radii.y;
    }
    let d = abs(p) - half_size + vec2<f32>(radius);
    let distance = min(max(d.x, d.y), 0.0) + length(max(d, vec2<f32>(0.0))) - radius;
    return clamp(0.5 - distance, 0.0, 1.0);
}

@group(0) @binding(0) var<uniform> screen: Screen;
@group(0) @binding(1) var backdrop_sampler: sampler;
@group(0) @binding(2) var backdrop_texture: texture_2d<f32>;

fn corner(index: u32) -> vec2<f32> {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    return corners[index];
}

struct Instance {
    @location(0) rect: vec4<f32>,
    @location(1) radii: vec4<f32>,
    @location(2) color_a: vec4<f32>,
    @location(3) color_b: vec4<f32>,
    @location(4) geometry: vec4<f32>,
    @location(5) params: vec4<f32>,
    @location(6) border_color: vec4<f32>,
};

struct Out {
    @builtin(position) position: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) half_size: vec2<f32>,
    @location(2) radii: vec4<f32>,
    @location(3) rect_origin: vec2<f32>,
};

@vertex
fn vs_backdrop(@builtin(vertex_index) vertex_index: u32, instance: Instance) -> Out {
    let c = corner(vertex_index);
    let size = instance.rect.zw - instance.rect.xy;
    let position = instance.rect.xy + c * size;
    let local_position = position - screen.origin;
    var out: Out;
    out.position = vec4<f32>(
        local_position.x / screen.size.x * 2.0 - 1.0,
        1.0 - local_position.y / screen.size.y * 2.0,
        0.0,
        1.0,
    );
    out.local = c * size;
    out.half_size = size * 0.5;
    out.radii = instance.radii;
    out.rect_origin = instance.rect.xy;
    return out;
}

@fragment
fn fs_backdrop(in: Out) -> @location(0) vec4<f32> {
    let p = in.local - in.half_size;
    var radius = in.radii.x;
    if (p.x > 0.0 && p.y > 0.0) {
        radius = in.radii.z;
    } else if (p.x < 0.0 && p.y > 0.0) {
        radius = in.radii.w;
    } else if (p.x > 0.0 && p.y < 0.0) {
        radius = in.radii.y;
    }
    let d = abs(p) - in.half_size + vec2<f32>(radius);
    let distance = min(max(d.x, d.y), 0.0) + length(max(d, vec2<f32>(0.0))) - radius;
    let coverage = clamp(0.5 - distance, 0.0, 1.0);

    let absolute = in.rect_origin + in.local;
    let uv = (absolute - screen.origin) / screen.size;
    let blurred = textureSample(backdrop_texture, backdrop_sampler, uv);
    let alpha = blurred.a * coverage * clip_coverage(in.position.xy);
    if (alpha <= 0.0) {
        discard;
    }
    return vec4<f32>(blurred.rgb, alpha);
}
"#;

const IMAGE_SHADER: &str = r#"struct Screen {
    size: vec2<f32>,
    origin: vec2<f32>,
    clip_rect: vec4<f32>,
    clip_radii: vec4<f32>,
    clip_flags: vec4<f32>,
};fn clip_coverage(position: vec2<f32>) -> f32 {
    if (screen.clip_flags.x < 0.5) {
        return 1.0;
    }
    let half_size = screen.clip_rect.zw * 0.5;
    let p = position - (screen.clip_rect.xy + half_size);
    var radius = screen.clip_radii.x;
    if (p.x > 0.0 && p.y > 0.0) {
        radius = screen.clip_radii.z;
    } else if (p.x < 0.0 && p.y > 0.0) {
        radius = screen.clip_radii.w;
    } else if (p.x > 0.0 && p.y < 0.0) {
        radius = screen.clip_radii.y;
    }
    let d = abs(p) - half_size + vec2<f32>(radius);
    let distance = min(max(d.x, d.y), 0.0) + length(max(d, vec2<f32>(0.0))) - radius;
    return clamp(0.5 - distance, 0.0, 1.0);
}

@group(0) @binding(0) var<uniform> screen: Screen;
@group(0) @binding(1) var image_sampler: sampler;
@group(0) @binding(2) var image_texture: texture_2d<f32>;

fn corner(index: u32) -> vec2<f32> {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    return corners[index];
}

struct ImageInstance {
    @location(0) rect: vec4<f32>,
    @location(1) radii: vec4<f32>,
    @location(2) opacity: vec4<f32>,
};

struct ImageOut {
    @builtin(position) position: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) half_size: vec2<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) radii: vec4<f32>,
    @location(4) opacity: f32,
};

@vertex
fn vs_image(@builtin(vertex_index) vertex_index: u32, instance: ImageInstance) -> ImageOut {
    let c = corner(vertex_index);
    let size = instance.rect.zw - instance.rect.xy;
    let position = instance.rect.xy + c * size;
    let local_position = position - screen.origin;
    var out: ImageOut;
    out.position = vec4<f32>(
        local_position.x / screen.size.x * 2.0 - 1.0,
        1.0 - local_position.y / screen.size.y * 2.0,
        0.0,
        1.0,
    );
    out.local = c * size;
    out.half_size = size * 0.5;
    out.uv = c;
    out.radii = instance.radii;
    out.opacity = instance.opacity.x;
    return out;
}

@fragment
fn fs_image(in: ImageOut) -> @location(0) vec4<f32> {
    let p = in.local - in.half_size;
    var radius = in.radii.x;
    if (p.x > 0.0 && p.y > 0.0) {
        radius = in.radii.z;
    } else if (p.x < 0.0 && p.y > 0.0) {
        radius = in.radii.w;
    } else if (p.x > 0.0 && p.y < 0.0) {
        radius = in.radii.y;
    }
    let d = abs(p) - in.half_size + vec2<f32>(radius);
    let distance = min(max(d.x, d.y), 0.0) + length(max(d, vec2<f32>(0.0))) - radius;
    let coverage = clamp(0.5 - distance, 0.0, 1.0);
    var color = textureSample(image_texture, image_sampler, in.uv);
    color.a = color.a * coverage * in.opacity * clip_coverage(in.position.xy);
    if (color.a <= 0.0) {
        discard;
    }
    return color;
}
"#;

const COMPOSITE_SHADER: &str = r#"
struct Screen {
    size: vec2<f32>,
    origin: vec2<f32>,
    clip_rect: vec4<f32>,
    clip_radii: vec4<f32>,
    clip_flags: vec4<f32>,
};fn clip_coverage(position: vec2<f32>) -> f32 {
    if (screen.clip_flags.x < 0.5) {
        return 1.0;
    }
    let half_size = screen.clip_rect.zw * 0.5;
    let p = position - (screen.clip_rect.xy + half_size);
    var radius = screen.clip_radii.x;
    if (p.x > 0.0 && p.y > 0.0) {
        radius = screen.clip_radii.z;
    } else if (p.x < 0.0 && p.y > 0.0) {
        radius = screen.clip_radii.w;
    } else if (p.x > 0.0 && p.y < 0.0) {
        radius = screen.clip_radii.y;
    }
    let d = abs(p) - half_size + vec2<f32>(radius);
    let distance = min(max(d.x, d.y), 0.0) + length(max(d, vec2<f32>(0.0))) - radius;
    return clamp(0.5 - distance, 0.0, 1.0);
}

@group(0) @binding(0) var<uniform> screen: Screen;
@group(0) @binding(1) var composite_sampler: sampler;
@group(0) @binding(2) var composite_texture: texture_2d<f32>;

fn corner(index: u32) -> vec2<f32> {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    return corners[index];
}

struct CompositeInstance {
    @location(0) rect: vec4<f32>,
    @location(1) opacity: vec4<f32>,
};

struct CompositeOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) opacity: f32,
};

@vertex
fn vs_composite(@builtin(vertex_index) vertex_index: u32, instance: CompositeInstance) -> CompositeOut {
    let c = corner(vertex_index);
    let position = instance.rect.xy + c * (instance.rect.zw - instance.rect.xy);
    let local = position - screen.origin;
    var out: CompositeOut;
    out.position = vec4<f32>(
        local.x / screen.size.x * 2.0 - 1.0,
        1.0 - local.y / screen.size.y * 2.0,
        0.0,
        1.0,
    );
    out.uv = c;
    out.opacity = instance.opacity.x;
    return out;
}

@fragment
fn fs_composite(in: CompositeOut) -> @location(0) vec4<f32> {
    // The layer texture holds premultiplied color; scale it by group opacity.
    let sampled = textureSample(composite_texture, composite_sampler, in.uv);
    return sampled * in.opacity;
}
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::OnceLock;

    use rih_render::{rasterize, Framebuffer, GradientStop, LinearGradient, RadialGradient};
    use rih_text::TextLayout;

    fn context() -> Option<&'static GpuContext> {
        static CONTEXT: OnceLock<Option<GpuContext>> = OnceLock::new();
        CONTEXT.get_or_init(GpuContext::new).as_ref()
    }

    fn software(list: &DisplayList, width: u32, height: u32) -> Framebuffer {
        let mut framebuffer = Framebuffer::new(width, height);
        framebuffer.clear(Color::BLACK);
        rasterize(list, &mut framebuffer);
        framebuffer
    }

    /// Renders through both backends and requires near-identical pixels.
    fn compare(list: &DisplayList, width: u32, height: u32) {
        compare_with_tolerance(list, width, height, 2);
    }

    fn compare_with_tolerance(list: &DisplayList, width: u32, height: u32, tolerance: u8) {
        let Some(context) = context() else {
            eprintln!("no GPU adapter; skipping");
            return;
        };
        let gpu = context
            .render(list, width, height, Color::BLACK)
            .expect("valid surface size");
        let software = software(list, width, height);
        for (index, (gpu_pixel, soft_pixel)) in
            gpu.chunks(4).zip(software.pixels.chunks(4)).enumerate()
        {
            for channel in 0..4 {
                let delta = gpu_pixel[channel].abs_diff(soft_pixel[channel]);
                assert!(
                    delta <= tolerance,
                    "pixel {index} channel {channel}: gpu {gpu_pixel:?} vs software {soft_pixel:?}"
                );
            }
        }
    }

    fn solid(rect: Rect, color: u32) -> DrawCommand {
        DrawCommand::FillRect {
            rect,
            brush: Brush::Solid(Color::from_hex(color)),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        }
    }

    #[test]
    fn solid_rect_matches_the_software_rasterizer() {
        let mut list = DisplayList::new();
        list.push(solid(Rect::new(10.0, 8.0, 30.0, 20.0), 0xFF3355));
        list.push(solid(Rect::new(25.0, 18.0, 30.0, 20.0), 0x33FF88));
        compare(&list, 64, 48);
    }

    #[test]
    fn rounded_rect_matches_the_software_rasterizer() {
        let mut list = DisplayList::new();
        list.push(DrawCommand::FillRect {
            rect: Rect::new(6.0, 6.0, 40.0, 30.0),
            brush: Brush::Solid(Color::from_hex(0x88AAFF)),
            radius: BorderRadius::all(10.0),
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        compare(&list, 64, 48);
    }

    #[test]
    fn clip_and_transform_match_the_software_rasterizer() {
        let mut list = DisplayList::new();
        list.push(DrawCommand::PushLayer {
            opacity: 1.0,
            transform: Transform2D::scale(2.0, 2.0),
        });
        list.push(DrawCommand::PushClip {
            rect: Rect::new(5.0, 5.0, 20.0, 15.0),
            radius: BorderRadius::ZERO,
        });
        list.push(solid(Rect::new(0.0, 0.0, 40.0, 40.0), 0xFFAA00));
        list.push(DrawCommand::PopClip);
        list.push(DrawCommand::PopLayer);
        compare(&list, 64, 48);
    }

    #[test]
    fn half_transparent_fill_matches_with_a_looser_tolerance() {
        let Some(context) = context() else {
            return;
        };
        let mut list = DisplayList::new();
        list.push(DrawCommand::FillRect {
            rect: Rect::new(8.0, 8.0, 32.0, 24.0),
            brush: Brush::Solid(Color::rgba(0.9, 0.4, 0.2, 0.5)),
            radius: BorderRadius::all(6.0),
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        let gpu = context.render(&list, 64, 48, Color::BLACK).unwrap();
        let software = software(&list, 64, 48);
        for (index, (gpu_pixel, soft_pixel)) in
            gpu.chunks(4).zip(software.pixels.chunks(4)).enumerate()
        {
            for channel in 0..3 {
                let delta = gpu_pixel[channel].abs_diff(soft_pixel[channel]);
                assert!(
                    delta <= 3,
                    "pixel {index} channel {channel}: gpu {gpu_pixel:?} vs software {soft_pixel:?}"
                );
            }
        }
    }

    #[test]
    fn gradients_match_the_software_rasterizer() {
        let mut list = DisplayList::new();
        list.push(DrawCommand::FillRect {
            rect: Rect::new(4.0, 4.0, 40.0, 24.0),
            brush: Brush::LinearGradient(LinearGradient {
                start: Point::new(0.0, 0.0),
                end: Point::new(0.0, 1.0),
                stops: vec![
                    GradientStop::new(0.0, Color::from_hex(0x1122FF)),
                    GradientStop::new(1.0, Color::from_hex(0xFFAA00)),
                ],
            }),
            radius: BorderRadius::all(6.0),
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        list.push(DrawCommand::FillRect {
            rect: Rect::new(20.0, 20.0, 36.0, 20.0),
            brush: Brush::RadialGradient(RadialGradient {
                center: Point::new(0.5, 0.5),
                radius: 0.6,
                stops: vec![
                    GradientStop::new(0.0, Color::from_hex(0x00FF88)),
                    GradientStop::new(1.0, Color::from_hex(0x220044)),
                ],
            }),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        // Gradient interpolation order and analytic edge coverage differ slightly
        // between backends, so allow a few units on top of the solid-fill tolerance.
        compare_with_tolerance(&list, 64, 48, 4);
    }

    #[test]
    fn clipped_gradient_keeps_its_full_rect_coordinates() {
        let mut list = DisplayList::new();
        list.push(DrawCommand::PushClip {
            rect: Rect::new(8.0, 8.0, 20.0, 16.0),
            radius: BorderRadius::ZERO,
        });
        list.push(DrawCommand::FillRect {
            rect: Rect::new(4.0, 4.0, 40.0, 24.0),
            brush: Brush::LinearGradient(LinearGradient {
                start: Point::new(0.0, 0.0),
                end: Point::new(0.0, 1.0),
                stops: vec![
                    GradientStop::new(0.0, Color::from_hex(0xFF0000)),
                    GradientStop::new(1.0, Color::from_hex(0x0000FF)),
                ],
            }),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        list.push(DrawCommand::PopClip);
        compare_with_tolerance(&list, 64, 48, 4);
    }

    #[test]
    fn multi_stop_gradients_match_the_software_rasterizer() {
        let mut list = DisplayList::new();
        list.push(DrawCommand::FillRect {
            rect: Rect::new(4.0, 4.0, 48.0, 30.0),
            brush: Brush::LinearGradient(LinearGradient {
                start: Point::new(0.0, 0.0),
                end: Point::new(0.0, 1.0),
                stops: vec![
                    GradientStop::new(0.0, Color::from_hex(0xFF0000)),
                    GradientStop::new(0.3, Color::from_hex(0x00FF00)),
                    GradientStop::new(0.6, Color::from_hex(0x0000FF)),
                    GradientStop::new(1.0, Color::from_hex(0xFFFF00)),
                ],
            }),
            radius: BorderRadius::all(6.0),
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        list.push(DrawCommand::FillRect {
            rect: Rect::new(20.0, 20.0, 36.0, 24.0),
            brush: Brush::RadialGradient(RadialGradient {
                center: Point::new(0.5, 0.5),
                radius: 0.7,
                stops: vec![
                    GradientStop::new(0.0, Color::from_hex(0xFFFFFF)),
                    GradientStop::new(0.5, Color::from_hex(0x00AAFF)),
                    GradientStop::new(1.0, Color::from_hex(0x220044)),
                ],
            }),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        compare_with_tolerance(&list, 64, 48, 4);
    }

    #[test]
    fn bitmap_text_matches_the_software_rasterizer() {
        let mut list = DisplayList::new();
        list.push(DrawCommand::DrawText {
            origin: Point::new(3.0, 2.0),
            text: "Hello, RIH!\nbit 5x7\tTab".to_string(),
            color: Color::from_hex(0x33CCFF),
            font_size: 14.0,
        });
        // A clip must cut bitmap text exactly like the software path does.
        list.push(DrawCommand::PushClip {
            rect: Rect::new(0.0, 42.0, 42.0, 8.0),
            radius: BorderRadius::ZERO,
        });
        list.push(DrawCommand::DrawText {
            origin: Point::new(0.0, 38.0),
            text: "clipped".to_string(),
            color: Color::from_hex(0xFFAA00),
            font_size: 7.0,
        });
        list.push(DrawCommand::PopClip);
        compare_with_tolerance(&list, 80, 56, 1);
    }

    #[test]
    fn borders_match_the_software_rasterizer() {
        let mut list = DisplayList::new();
        list.push(DrawCommand::FillRect {
            rect: Rect::new(8.0, 8.0, 40.0, 30.0),
            brush: Brush::Solid(Color::from_hex(0x2244AA)),
            radius: BorderRadius::all(8.0),
            border: Some(rih_render::Border {
                width: 4.0,
                color: Color::from_hex(0xFFCC00),
            }),
            shadows: Vec::new(),
            backdrop: None,
        });
        compare_with_tolerance(&list, 64, 48, 4);
    }

    #[test]
    fn box_shadows_match_the_software_rasterizer() {
        let mut list = DisplayList::new();
        list.push(DrawCommand::FillRect {
            rect: Rect::new(12.0, 10.0, 24.0, 18.0),
            brush: Brush::Solid(Color::from_hex(0x66DD88)),
            radius: BorderRadius::all(5.0),
            border: None,
            shadows: vec![rih_render::BoxShadow {
                offset_x: 2.0,
                offset_y: 4.0,
                blur_radius: 8.0,
                spread: 0.0,
                color: Color::rgba(0.0, 0.0, 0.0, 0.6),
            }],
            backdrop: None,
        });
        compare_with_tolerance(&list, 64, 48, 6);
    }

    #[test]
    fn images_match_the_software_rasterizer() {
        let checker = {
            let mut pixels = Vec::new();
            for y in 0..8 {
                for x in 0..8 {
                    let value = if (x / 2 + y / 2) % 2 == 0 { 255 } else { 40 };
                    pixels.extend_from_slice(&[value, 100, 255 - value, 255]);
                }
            }
            rih_render::Image::from_rgba(8, 8, pixels).unwrap()
        };
        let mut list = DisplayList::new();
        list.push(DrawCommand::DrawImage {
            rect: Rect::new(6.0, 5.0, 32.0, 24.0),
            image: std::sync::Arc::new(checker),
            radius: BorderRadius::all(6.0),
            opacity: 1.0,
        });
        compare_with_tolerance(&list, 64, 48, 3);
    }

    /// Compares both backends strictly on interior pixels. Path fills currently
    /// have hard edges (no MSAA), so pixels near a software anti-aliasing ramp are
    /// excluded and the total edge difference is bounded separately.
    fn compare_interior(list: &DisplayList, width: u32, height: u32, tolerance: u8) {
        let Some(context) = context() else {
            eprintln!("no GPU adapter; skipping");
            return;
        };
        let gpu = context
            .render(list, width, height, Color::BLACK)
            .expect("valid surface size");
        let software = software(list, width, height);
        let difference = |x: u32, y: u32| {
            let index = ((y * width + x) * 4) as usize;
            let gpu_pixel = &gpu[index..index + 4];
            let soft_pixel = software.pixel(x, y);
            (0..4)
                .map(|channel| gpu_pixel[channel].abs_diff(soft_pixel[channel]))
                .max()
                .unwrap_or(0)
        };

        let mut edge_differences = 0_u32;
        for y in 0..height {
            for x in 0..width {
                let soft_pixel = software.pixel(x, y);
                let near_edge = (-2_i32..=2).any(|dy| {
                    (-2_i32..=2).any(|dx| {
                        let nx = x as i32 + dx;
                        let ny = y as i32 + dy;
                        nx >= 0
                            && ny >= 0
                            && (nx as u32) < width
                            && (ny as u32) < height
                            && software.pixel(nx as u32, ny as u32) != soft_pixel
                    })
                });
                let delta = difference(x, y);
                if near_edge {
                    if delta > tolerance {
                        edge_differences += 1;
                    }
                    continue;
                }
                let index = ((y * width + x) * 4) as usize;
                assert!(
                    delta <= tolerance,
                    "interior pixel ({x},{y}): gpu {:?} vs software {:?}",
                    &gpu[index..index + 4],
                    soft_pixel
                );
            }
        }
        // Edge pixels may differ (hard edge vs AA ramp), but not wholesale.
        let budget = width * height / 10;
        assert!(
            edge_differences <= budget,
            "{edge_differences} edge pixels differ (budget {budget})"
        );
    }

    #[test]
    fn path_fills_match_the_software_rasterizer() {
        let mut list = DisplayList::new();
        // A simple triangle.
        let mut builder = rih_render::PathBuilder::new();
        builder
            .move_to(6.0, 6.0)
            .line_to(40.0, 10.0)
            .line_to(20.0, 34.0)
            .close();
        list.push(DrawCommand::FillPath {
            path: builder.build(),
            brush: Brush::Solid(Color::from_hex(0xFF6644)),
        });
        // A self-intersecting star: even-odd leaves the middle hollow.
        let mut builder = rih_render::PathBuilder::new();
        builder
            .move_to(20.0, 20.0)
            .line_to(44.0, 28.0)
            .line_to(24.0, 40.0)
            .line_to(36.0, 12.0)
            .line_to(12.0, 30.0)
            .close();
        list.push(DrawCommand::FillPath {
            path: builder.build(),
            brush: Brush::Solid(Color::from_hex(0x44AAFF)),
        });
        compare_interior(&list, 64, 48, 3);
    }

    /// One glyph mask: a filled circle of coverage, 24x24.
    fn circle_glyph() -> TextLayout {
        use rih_text::{
            FontId, FontMetrics, GlyphId, GlyphRaster, GlyphRun, PositionedGlyph, TextDirection,
            TextLine,
        };
        let size = 24u32;
        let mut coverage = Vec::with_capacity((size * size) as usize);
        for y in 0..size {
            for x in 0..size {
                let dx = x as f32 - size as f32 * 0.5;
                let dy = y as f32 - size as f32 * 0.5;
                coverage.push(if (dx * dx + dy * dy).sqrt() < size as f32 * 0.45 {
                    255
                } else {
                    0
                });
            }
        }
        TextLayout {
            size: rih_core::Size::new(size as f32, size as f32),
            metrics: FontMetrics {
                ascent: size as f32,
                descent: 0.0,
                line_gap: 0.0,
            },
            lines: vec![TextLine {
                source_range: 0..1,
                baseline: size as f32,
                advance: size as f32,
                runs: vec![GlyphRun {
                    font: FontId(0),
                    direction: TextDirection::LeftToRight,
                    source_range: 0..1,
                    glyphs: vec![PositionedGlyph {
                        id: GlyphId(1),
                        cluster: 0,
                        origin: Point::new(0.0, 0.0),
                        advance: Point::new(size as f32, 0.0),
                        raster: Some(GlyphRaster {
                            width: size,
                            height: size,
                            offset: Point::new(0.0, 0.0),
                            coverage,
                        }),
                    }],
                }],
            }],
        }
    }

    /// A dense 1080p scene touching every supported primitive.
    fn dense_scene() -> DisplayList {
        let mut list = DisplayList::new();
        // 24 gradient cards, each with a border and a soft shadow.
        for row in 0..4 {
            for column in 0..6 {
                list.push(DrawCommand::FillRect {
                    rect: Rect::new(
                        20.0 + column as f32 * 320.0,
                        20.0 + row as f32 * 260.0,
                        300.0,
                        240.0,
                    ),
                    brush: Brush::LinearGradient(LinearGradient {
                        start: Point::new(0.0, 0.0),
                        end: Point::new(1.0, 1.0),
                        stops: vec![
                            GradientStop::new(0.0, Color::from_hex(0x223366)),
                            GradientStop::new(1.0, Color::from_hex(0x66AAFF)),
                        ],
                    }),
                    radius: BorderRadius::all(16.0),
                    border: Some(rih_render::Border {
                        width: 2.0,
                        color: Color::from_hex(0xFFFFFF),
                    }),
                    shadows: vec![rih_render::BoxShadow {
                        offset_x: 0.0,
                        offset_y: 8.0,
                        blur_radius: 24.0,
                        spread: 0.0,
                        color: Color::rgba(0.0, 0.0, 0.0, 0.5),
                    }],
                    backdrop: None,
                });
            }
        }
        // A full-screen translucent layer of overlapping rounded rects.
        list.push(DrawCommand::PushLayer {
            opacity: 0.7,
            transform: Transform2D::IDENTITY,
        });
        for index in 0..12 {
            list.push(DrawCommand::FillRect {
                rect: Rect::new(60.0 + index as f32 * 140.0, 120.0, 240.0, 500.0),
                brush: Brush::Solid(Color::rgba(0.2, 0.6, 0.9, 0.6)),
                radius: BorderRadius::all(24.0),
                border: None,
                shadows: Vec::new(),
                backdrop: None,
            });
        }
        list.push(DrawCommand::PopLayer);
        // Text, a path and an image.
        for index in 0..8 {
            list.push(DrawCommand::DrawTextLayout {
                origin: Point::new(40.0 + index as f32 * 90.0, 620.0),
                text: "x".to_string(),
                layout: circle_glyph(),
                color: Color::WHITE,
                fallback_font_size: 12.0,
            });
        }
        let mut builder = rih_render::PathBuilder::new();
        builder
            .move_to(700.0, 620.0)
            .line_to(1100.0, 660.0)
            .line_to(760.0, 900.0)
            .line_to(980.0, 560.0)
            .line_to(560.0, 820.0)
            .close();
        list.push(DrawCommand::FillPath {
            path: builder.build(),
            brush: Brush::Solid(Color::from_hex(0xFF8844)),
        });
        list.push(DrawCommand::DrawImage {
            rect: Rect::new(1200.0, 560.0, 400.0, 400.0),
            image: std::sync::Arc::new(
                rih_render::Image::solid(64, 64, Color::from_hex(0x33DD88)).expect("solid image"),
            ),
            radius: BorderRadius::all(32.0),
            opacity: 0.9,
        });
        list
    }

    /// Times `list` on the GPU at the given size, waiting for each frame to finish.
    fn time_gpu(
        context: &GpuContext,
        list: &DisplayList,
        width: u32,
        height: u32,
    ) -> std::time::Duration {
        let target = context.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("timing target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let wait = || {
            let _ = context.device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            });
        };
        for _ in 0..3 {
            let _ = context.render_to_view(list, &view, width, height, Color::BLACK);
            wait();
        }
        let frames = 10;
        let start = std::time::Instant::now();
        for _ in 0..frames {
            let _ = context.render_to_view(list, &view, width, height, Color::BLACK);
            wait();
        }
        start.elapsed() / frames
    }

    #[test]
    #[ignore = "timing probe; run with --release --ignored --nocapture"]
    fn dense_1080p_frame_time() {
        let Some(context) = context() else {
            return;
        };
        let list = dense_scene();
        let frames = 10;
        let gpu = time_gpu(context, &list, 1920, 1080);

        // Software reference on the same scene.
        let mut software = Framebuffer::new(1920, 1080);
        for _ in 0..2 {
            software.clear(Color::BLACK);
            rasterize(&list, &mut software);
        }
        let start = std::time::Instant::now();
        for _ in 0..frames {
            software.clear(Color::BLACK);
            rasterize(&list, &mut software);
        }
        let cpu = start.elapsed() / frames;

        println!("dense 1080p: gpu {gpu:?}, software {cpu:?}");
        println!(
            "budget is 12 ms; gpu under budget: {}",
            gpu.as_secs_f64() < 0.012
        );
    }

    /// Copies `list`, optionally stripping shadows and making layers opaque, to
    /// attribute frame time to a feature.
    fn strip(list: &DisplayList, opaque_layers: bool, remove_shadows: bool) -> DisplayList {
        let mut out = DisplayList::new();
        for command in list.commands() {
            match command {
                DrawCommand::FillRect {
                    rect,
                    brush,
                    radius,
                    border,
                    shadows,
                    backdrop,
                } => out.push(DrawCommand::FillRect {
                    rect: *rect,
                    brush: brush.clone(),
                    radius: *radius,
                    border: *border,
                    shadows: if remove_shadows {
                        Vec::new()
                    } else {
                        shadows.clone()
                    },
                    backdrop: *backdrop,
                }),
                DrawCommand::PushLayer { opacity, transform } => out.push(DrawCommand::PushLayer {
                    opacity: if opaque_layers { 1.0 } else { *opacity },
                    transform: *transform,
                }),
                other => out.push(other.clone()),
            }
        }
        out
    }

    #[test]
    #[ignore = "timing probe; run with --release --ignored --nocapture"]
    fn mixed_dashboard_1080p_gpu_frame_time() {
        let Some(context) = context() else {
            return;
        };
        // The real bench scene, scaled onto 1080p exactly like the software baseline.
        // Its bitmap DrawText commands are skipped by the GPU backend (documented),
        // so the GPU number is a lower bound for this scene.
        let list = rih_render::benchmark::mixed_dashboard_scaled(1920, 1080);
        let gpu = time_gpu(context, &list, 1920, 1080);
        println!("mixed dashboard 1080p (GPU): {gpu:?}");

        // Where does the time go? Time stripped-down variants of the same scene.
        let without_shadows = strip(&list, false, true);
        println!(
            "  without shadows: {:?}",
            time_gpu(context, &without_shadows, 1920, 1080)
        );
        let opaque_layers = strip(&list, true, false);
        println!(
            "  opaque layers:   {:?}",
            time_gpu(context, &opaque_layers, 1920, 1080)
        );
        // Setup floor: one small rectangle on the same surface.
        let mut tiny = DisplayList::new();
        tiny.push(DrawCommand::FillRect {
            rect: Rect::new(10.0, 10.0, 40.0, 40.0),
            brush: Brush::Solid(Color::WHITE),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        println!(
            "  one small rect:  {:?}",
            time_gpu(context, &tiny, 1920, 1080)
        );

        println!(
            "budget is 12 ms; gpu under budget: {}",
            gpu.as_secs_f64() < 0.012
        );
    }

    #[test]
    fn backdrop_blur_matches_the_software_rasterizer() {
        let mut list = DisplayList::new();
        // Colourful background to blur.
        list.push(DrawCommand::FillRect {
            rect: Rect::new(0.0, 0.0, 64.0, 48.0),
            brush: Brush::LinearGradient(LinearGradient {
                start: Point::new(0.0, 0.0),
                end: Point::new(1.0, 1.0),
                stops: vec![
                    GradientStop::new(0.0, Color::from_hex(0xFF3355)),
                    GradientStop::new(1.0, Color::from_hex(0x2255FF)),
                ],
            }),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        // A frosted-glass panel: blurred backdrop plus a translucent fill.
        list.push(DrawCommand::FillRect {
            rect: Rect::new(12.0, 10.0, 40.0, 28.0),
            brush: Brush::Solid(Color::rgba(1.0, 1.0, 1.0, 0.15)),
            radius: BorderRadius::all(8.0),
            border: None,
            shadows: Vec::new(),
            backdrop: Some(rih_render::BackdropFilter { blur_radius: 6.0 }),
        });
        // Box-blur averaging is float on the GPU and integer-rounded in software.
        compare_with_tolerance(&list, 64, 48, 10);
    }

    #[test]
    fn strokes_match_the_software_rasterizer() {
        let mut list = DisplayList::new();
        // An open polyline: round caps and joins, no closing segment.
        let mut builder = rih_render::PathBuilder::new();
        builder
            .move_to(8.0, 8.0)
            .line_to(40.0, 12.0)
            .line_to(20.0, 36.0);
        list.push(DrawCommand::StrokePath {
            path: builder.build(),
            color: Color::from_hex(0xFF8844),
            width: 4.0,
        });
        // A closed contour: the closing segment is drawn too.
        let mut builder = rih_render::PathBuilder::new();
        builder
            .move_to(8.0, 40.0)
            .line_to(40.0, 40.0)
            .line_to(40.0, 20.0)
            .close();
        list.push(DrawCommand::StrokePath {
            path: builder.build(),
            color: Color::from_hex(0x44AAFF),
            width: 3.0,
        });
        // Segment AA edges double-blend where capsules overlap at joins; the
        // interior (where a union pass would be exact) must still match.
        compare_interior(&list, 64, 48, 3);
    }

    #[test]
    fn rounded_clips_mask_like_the_software_rasterizer() {
        let mut list = DisplayList::new();
        list.push(DrawCommand::PushClip {
            rect: Rect::new(8.0, 6.0, 40.0, 30.0),
            radius: BorderRadius::all(12.0),
        });
        list.push(solid(Rect::new(0.0, 0.0, 64.0, 48.0), 0x66AAFF));
        list.push(DrawCommand::PopClip);
        // Nothing outside the rounded clip survives.
        compare_with_tolerance(&list, 64, 48, 2);
    }

    #[test]
    fn rounded_clips_mask_text_and_images_too() {
        let image = std::sync::Arc::new(
            rih_render::Image::solid(32, 32, Color::from_hex(0xFFCC44)).expect("solid image"),
        );
        let mut list = DisplayList::new();
        list.push(DrawCommand::PushClip {
            rect: Rect::new(6.0, 6.0, 36.0, 36.0),
            radius: BorderRadius::all(16.0),
        });
        list.push(DrawCommand::DrawImage {
            rect: Rect::new(0.0, 0.0, 48.0, 48.0),
            image,
            radius: BorderRadius::ZERO,
            opacity: 1.0,
        });
        list.push(DrawCommand::PopClip);
        compare_with_tolerance(&list, 48, 48, 3);
    }

    #[test]
    fn zero_sized_surfaces_are_rejected() {
        let Some(context) = context() else {
            return;
        };
        assert!(context
            .render(&DisplayList::new(), 0, 10, Color::BLACK)
            .is_none());
        assert!(context
            .render(&DisplayList::new(), 10, 0, Color::BLACK)
            .is_none());
    }

    #[test]
    fn translucent_layers_composite_as_a_group() {
        // Group opacity blends the finished group once; per-quad alpha would
        // double-blend the overlap and fail this comparison.
        let mut list = DisplayList::new();
        list.push(DrawCommand::PushLayer {
            opacity: 0.5,
            transform: Transform2D::IDENTITY,
        });
        list.push(solid(Rect::new(4.0, 4.0, 24.0, 24.0), 0xFF0000));
        list.push(solid(Rect::new(16.0, 16.0, 24.0, 24.0), 0x00FF00));
        list.push(DrawCommand::PopLayer);
        compare_with_tolerance(&list, 40, 40, 4);
    }

    #[test]
    fn nested_translucent_layers_match_the_software_rasterizer() {
        let mut list = DisplayList::new();
        list.push(DrawCommand::PushLayer {
            opacity: 0.6,
            transform: Transform2D::IDENTITY,
        });
        list.push(solid(Rect::new(2.0, 2.0, 20.0, 20.0), 0x3366FF));
        list.push(DrawCommand::PushLayer {
            opacity: 0.5,
            transform: Transform2D::translate(6.0, 6.0),
        });
        list.push(solid(Rect::new(0.0, 0.0, 20.0, 20.0), 0xFFAA00));
        list.push(DrawCommand::PopLayer);
        list.push(DrawCommand::PopLayer);
        compare_with_tolerance(&list, 40, 40, 6);
    }

    #[test]
    fn fully_transparent_layers_draw_nothing() {
        let Some(context) = context() else {
            return;
        };
        let mut list = DisplayList::new();
        list.push(DrawCommand::PushLayer {
            opacity: 0.0,
            transform: Transform2D::IDENTITY,
        });
        list.push(solid(Rect::new(4.0, 4.0, 24.0, 24.0), 0xFFFFFF));
        list.push(DrawCommand::PopLayer);
        let gpu = context.render(&list, 32, 32, Color::BLACK).unwrap();
        assert!(gpu
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| *pixel == [0, 0, 0, 255]));
    }
}

#[cfg(test)]
mod text_tests {
    use super::*;
    use std::sync::OnceLock;

    use rih_render::{rasterize, Framebuffer};
    use rih_text::{
        FontId, FontMetrics, GlyphId, GlyphRaster, GlyphRun, PositionedGlyph, TextDirection,
        TextLayout, TextLine,
    };

    fn context() -> Option<&'static GpuContext> {
        static CONTEXT: OnceLock<Option<GpuContext>> = OnceLock::new();
        CONTEXT.get_or_init(GpuContext::new).as_ref()
    }

    /// One glyph with a 4x4 solid coverage square.
    fn glyph_layout() -> TextLayout {
        TextLayout {
            size: rih_core::Size::new(6.0, 10.0),
            metrics: FontMetrics {
                ascent: 8.0,
                descent: 2.0,
                line_gap: 0.0,
            },
            lines: vec![TextLine {
                source_range: 0..1,
                baseline: 8.0,
                advance: 6.0,
                runs: vec![GlyphRun {
                    font: FontId(0),
                    direction: TextDirection::LeftToRight,
                    source_range: 0..1,
                    glyphs: vec![PositionedGlyph {
                        id: GlyphId(1),
                        cluster: 0,
                        origin: Point::new(1.0, 0.0),
                        advance: Point::new(4.0, 0.0),
                        raster: Some(GlyphRaster {
                            width: 4,
                            height: 4,
                            offset: Point::new(0.0, -4.0),
                            coverage: vec![255; 16],
                        }),
                    }],
                }],
            }],
        }
    }

    #[test]
    fn glyph_masks_match_the_software_rasterizer() {
        let Some(context) = context() else {
            eprintln!("no GPU adapter; skipping");
            return;
        };
        let mut list = DisplayList::new();
        list.push(DrawCommand::DrawTextLayout {
            origin: Point::new(4.0, 4.0),
            text: "x".to_string(),
            layout: glyph_layout(),
            color: Color::from_hex(0x44CCFF),
            fallback_font_size: 12.0,
        });

        let gpu = context.render(&list, 32, 24, Color::BLACK).unwrap();
        let mut software = Framebuffer::new(32, 24);
        software.clear(Color::BLACK);
        rasterize(&list, &mut software);

        // The glyph square must be painted where the software renderer puts it.
        let painted = software
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|pixel| **pixel != [0, 0, 0, 255])
            .count();
        assert_eq!(painted, 16, "4x4 glyph mask");
        for (index, (gpu_pixel, soft_pixel)) in gpu
            .as_chunks::<4>()
            .0
            .iter()
            .zip(software.pixels.as_chunks::<4>().0)
            .enumerate()
        {
            for channel in 0..4 {
                let delta = gpu_pixel[channel].abs_diff(soft_pixel[channel]);
                assert!(
                    delta <= 2,
                    "pixel {index} channel {channel}: gpu {gpu_pixel:?} vs software {soft_pixel:?}"
                );
            }
        }
    }

    #[test]
    fn text_inside_a_translucent_layer_composites_like_software() {
        let Some(context) = context() else {
            return;
        };
        let mut list = DisplayList::new();
        list.push(DrawCommand::PushLayer {
            opacity: 0.5,
            transform: Transform2D::IDENTITY,
        });
        list.push(DrawCommand::DrawTextLayout {
            origin: Point::new(4.0, 4.0),
            text: "x".to_string(),
            layout: glyph_layout(),
            color: Color::WHITE,
            fallback_font_size: 12.0,
        });
        list.push(DrawCommand::PopLayer);

        let gpu = context.render(&list, 32, 24, Color::BLACK).unwrap();
        let mut software = Framebuffer::new(32, 24);
        software.clear(Color::BLACK);
        rasterize(&list, &mut software);
        for (index, (gpu_pixel, soft_pixel)) in gpu
            .as_chunks::<4>()
            .0
            .iter()
            .zip(software.pixels.as_chunks::<4>().0)
            .enumerate()
        {
            for channel in 0..4 {
                let delta = gpu_pixel[channel].abs_diff(soft_pixel[channel]);
                assert!(
                    delta <= 4,
                    "pixel {index} channel {channel}: gpu {gpu_pixel:?} vs software {soft_pixel:?}"
                );
            }
        }
    }
}

/// Packs a quad into the instance layout the quad pipeline expects.
fn quad_instance_data(quad: &Quad) -> [f32; 28] {
    let (color_a, color_b, geometry, params) = match quad.brush {
        QuadBrush::Solid(color) => (color, color, [0.0; 4], [0.0, 0.0, 0.0, 0.0]),
        QuadBrush::Gradient {
            kind,
            geometry,
            stop_start,
            stop_count,
        } => (
            Color::WHITE,
            Color::WHITE,
            geometry,
            [kind, stop_start as f32, stop_count as f32, 0.0],
        ),
        QuadBrush::Shadow {
            color,
            shape,
            sigma,
        } => (
            color,
            color,
            [shape.min_x(), shape.min_y(), shape.max_x(), shape.max_y()],
            [3.0, sigma, 0.0, 0.0],
        ),
    };
    let (border_width, border_color) = quad.border.unwrap_or((0.0, Color::TRANSPARENT));
    [
        quad.rect.min_x(),
        quad.rect.min_y(),
        quad.rect.max_x(),
        quad.rect.max_y(),
        quad.radii[0],
        quad.radii[1],
        quad.radii[2],
        quad.radii[3],
        color_a.r,
        color_a.g,
        color_a.b,
        color_a.a,
        color_b.r,
        color_b.g,
        color_b.b,
        color_b.a,
        geometry[0],
        geometry[1],
        geometry[2],
        geometry[3],
        params[0],
        params[1],
        params[2],
        border_width,
        border_color.r,
        border_color.g,
        border_color.b,
        border_color.a,
    ]
}
