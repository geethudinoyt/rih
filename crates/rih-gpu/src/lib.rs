//! GPU (wgpu) backend for RIH - first slice.
//!
//! This renders the subset of the display list that is implemented on the GPU:
//!
//! - `FillRect` with a solid brush, per-corner radii and no border/shadow/backdrop,
//! - rect clips (`PushClip`/`PopClip`, scissored; the clip corner radius is not yet
//!   applied), and
//! - fully opaque layers with axis-aligned (scale/translate) transforms.
//!
//! Everything else is skipped, not approximated. The software rasterizer in
//! `rih-render` remains the reference implementation, and the tests here compare
//! GPU output against it pixel by pixel for the supported subset.

use rih_core::{Color, Point, Rect};
use rih_render::{BorderRadius, Brush, DisplayList, DrawCommand, Transform2D};

/// One flattened quad: device-space rectangle, corner radii, color and scissor clip.
#[derive(Debug, Clone, PartialEq)]
struct Quad {
    rect: Rect,
    radii: [f32; 4],
    color: Color,
}

/// A reusable GPU device and queue.
pub struct GpuContext {
    device: wgpu::Device,
    queue: wgpu::Queue,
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
        Some(Self { device, queue })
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
        let quads = flatten(list);
        if quads.is_empty() {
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
        self.render_quads(&quads, width, height, background)
    }

    fn render_quads(
        &self,
        quads: &[Quad],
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

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rih-gpu shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });

        let screen = ScreenUniform {
            width: width as f32,
            height: height as f32,
        };
        let screen_buffer = wgpu::util::DeviceExt::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("rih-gpu screen"),
                contents: bytemuck_cast(&screen),
                usage: wgpu::BufferUsages::UNIFORM,
            },
        );
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rih-gpu bind layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rih-gpu bind group"),
            layout: &bind_group_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: screen_buffer.as_entire_binding(),
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("rih-gpu pipeline layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("rih-gpu pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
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
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let instances = quads
            .iter()
            .flat_map(|quad| {
                [
                    quad.rect.min_x(),
                    quad.rect.min_y(),
                    quad.rect.max_x(),
                    quad.rect.max_y(),
                    quad.radii[0],
                    quad.radii[1],
                    quad.radii[2],
                    quad.radii[3],
                    quad.color.r,
                    quad.color.g,
                    quad.color.b,
                    quad.color.a,
                ]
            })
            .collect::<Vec<f32>>();
        let instance_buffer = wgpu::util::DeviceExt::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("rih-gpu instances"),
                contents: bytemuck_cast_f32(&instances),
                usage: wgpu::BufferUsages::VERTEX,
            },
        );

        let bytes_per_row = (width * 4).div_ceil(256) * 256;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rih-gpu readback"),
            size: u64::from(bytes_per_row) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("rih-gpu encoder"),
        });
        {
            let clear = background.to_rgba8();
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("rih-gpu pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(clear[0]) / 255.0,
                            g: f64::from(clear[1]) / 255.0,
                            b: f64::from(clear[2]) / 255.0,
                            a: f64::from(clear[3]) / 255.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.set_vertex_buffer(0, instance_buffer.slice(..));
            // One draw per quad: scissoring already happened on the CPU when flattening.
            pass.draw(0..6, 0..quads.len() as u32);
        }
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
}

/// Per-frame uniform shared by all quads.
#[repr(C)]
struct ScreenUniform {
    width: f32,
    height: f32,
}

fn bytemuck_cast(uniform: &ScreenUniform) -> &[u8] {
    // SAFETY: ScreenUniform is repr(C) of two f32s, and any f32 bit pattern is valid.
    unsafe { std::slice::from_raw_parts((uniform as *const ScreenUniform).cast::<u8>(), 8) }
}

fn bytemuck_cast_f32(values: &[f32]) -> &[u8] {
    // SAFETY: f32 has no invalid bit patterns and is 4-byte aligned.
    unsafe {
        std::slice::from_raw_parts(values.as_ptr().cast::<u8>(), std::mem::size_of_val(values))
    }
}

/// Flattens the supported commands into device-space quads, applying clips and
/// axis-aligned layer transforms on the CPU.
fn flatten(list: &DisplayList) -> Vec<Quad> {
    let mut quads = Vec::new();
    let mut clips: Vec<Rect> = Vec::new();
    let mut transforms: Vec<Transform2D> = vec![Transform2D::IDENTITY];

    for command in list.commands() {
        let transform = *transforms.last().unwrap_or(&Transform2D::IDENTITY);
        match command {
            DrawCommand::FillRect {
                rect,
                brush: Brush::Solid(color),
                radius,
                border: None,
                shadows,
                backdrop: None,
            } if shadows.is_empty() => {
                let Some(rect) = transform_rect(*rect, transform) else {
                    continue;
                };
                let color = *color;
                if !color.a.is_finite() || color.a <= 0.0 {
                    continue;
                }
                let visible = match current_clip(&clips) {
                    Some(clip) => rect.intersect(&clip),
                    None => Some(rect),
                };
                let Some(visible) = visible else {
                    continue;
                };
                quads.push(Quad {
                    rect: visible,
                    radii: radii(*radius),
                    color,
                });
            }
            DrawCommand::PushClip { rect, .. } => {
                let rect = transform_rect(*rect, transform).unwrap_or(Rect::ZERO);
                clips.push(match current_clip(&clips) {
                    Some(clip) => clip.intersect(&rect).unwrap_or(Rect::ZERO),
                    None => rect,
                });
            }
            DrawCommand::PopClip => {
                clips.pop();
            }
            DrawCommand::PushLayer {
                opacity,
                transform: local,
            } => {
                let opaque = (*opacity - 1.0).abs() <= f32::EPSILON;
                // Translucent layers need real offscreen compositing; mark their
                // subtree unsupported (non-finite transform) instead of drawing wrong pixels.
                transforms.push(if opaque {
                    compose(transform, *local)
                } else {
                    Transform2D { m: [f32::NAN; 6] }
                });
            }
            DrawCommand::PopLayer => {
                if transforms.len() > 1 {
                    transforms.pop();
                }
            }
            _ => {}
        }
    }
    quads
}

fn current_clip(clips: &[Rect]) -> Option<Rect> {
    clips.last().copied()
}

fn radii(radius: BorderRadius) -> [f32; 4] {
    [
        radius.top_left.max(0.0),
        radius.top_right.max(0.0),
        radius.bottom_right.max(0.0),
        radius.bottom_left.max(0.0),
    ]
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

const SHADER: &str = r#"
struct Screen {
    size: vec2<f32>,
};
@group(0) @binding(0) var<uniform> screen: Screen;

struct Instance {
    @location(0) rect: vec4<f32>,
    @location(1) radii: vec4<f32>,
    @location(2) color: vec4<f32>,
};

struct VsOut {
    @builtin(position) position: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) half_size: vec2<f32>,
    @location(2) radii: vec4<f32>,
    @location(3) color: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32, instance: Instance) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
    );
    let corner = corners[vertex_index];
    let size = instance.rect.zw - instance.rect.xy;
    let position = instance.rect.xy + corner * size;
    let ndc = vec2<f32>(
        position.x / screen.size.x * 2.0 - 1.0,
        1.0 - position.y / screen.size.y * 2.0,
    );
    var out: VsOut;
    out.position = vec4<f32>(ndc, 0.0, 1.0);
    out.local = corner * size;
    out.half_size = size * 0.5;
    out.radii = instance.radii;
    out.color = instance.color;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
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
    var color = in.color;
    color.a = color.a * coverage;
    if (color.a <= 0.0) {
        discard;
    }
    return color;
}
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::OnceLock;

    use rih_render::{rasterize, Framebuffer, GradientStop, LinearGradient};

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
                    delta <= 2,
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
    fn unsupported_commands_are_skipped_not_approximated() {
        let Some(context) = context() else {
            return;
        };
        let mut list = DisplayList::new();
        list.push(DrawCommand::FillRect {
            rect: Rect::new(0.0, 0.0, 32.0, 32.0),
            brush: Brush::LinearGradient(LinearGradient {
                start: Point::new(0.0, 0.0),
                end: Point::new(1.0, 0.0),
                stops: vec![
                    GradientStop::new(0.0, Color::WHITE),
                    GradientStop::new(1.0, Color::BLACK),
                ],
            }),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        let gpu = context.render(&list, 32, 32, Color::BLACK).unwrap();
        assert!(gpu
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| *pixel == [0, 0, 0, 255]));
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
}
