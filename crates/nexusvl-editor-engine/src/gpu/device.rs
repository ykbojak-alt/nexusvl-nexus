//! Offscreen wgpu compositor (E3-B): renders [`GpuPrim`] frames to RGBA8.
//!
//! One [`GpuOverlay`] per export session — fixed canvas size, reused across
//! frames. Shape prims go through a trivial passthrough pipeline (positions
//! are normalized to NDC on the CPU at upload); text goes through the
//! glyphon [`TextStack`] when the `glyphon` feature is on. Readback is a
//! padded-row buffer copied to tight RGBA8 for the ffmpeg rawvideo pipe.

use crate::error::{EngineError, Result};
use crate::gpu::shapes::{tessellate, GpuPrim, GpuVert};
use std::sync::mpsc;

const TEX_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

const SHADER: &str = r#"
struct Vin {
    @location(0) pos: vec2<f32>,
    @location(1) col: vec4<f32>,
};
struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) col: vec4<f32>,
};
@vertex
fn vs(v: Vin) -> VOut {
    var o: VOut;
    o.pos = vec4(v.pos, 0.0, 1.0);
    o.col = v.col;
    return o;
}
@fragment
fn fs(v: VOut) -> @location(0) vec4<f32> {
    return v.col;
}
"#;

/// Headless offscreen renderer. `Send` (wgpu handles are); create once per
/// export — adapter/device init is the expensive part.
pub struct GpuOverlay {
    device: wgpu::Device,
    queue: wgpu::Queue,
    width: u32,
    height: u32,
    target: wgpu::Texture,
    view: wgpu::TextureView,
    readback: wgpu::Buffer,
    bytes_per_row: u32,
    pipeline: wgpu::RenderPipeline,
    vbuf: wgpu::Buffer,
    vbuf_size: u64,
    #[cfg(feature = "glyphon")]
    text: Option<super::text::TextStack>,
}

impl GpuOverlay {
    /// Create an offscreen context for `width`×`height` RGBA8 frames.
    /// Errors when no adapter/device is available (caller falls back).
    pub fn new(width: u32, height: u32) -> Result<Self> {
        if width == 0 || height == 0 {
            return Err(EngineError::Export("gpu overlay: zero-size canvas".into()));
        }
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .or_else(|_| {
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                force_fallback_adapter: true,
                compatible_surface: None,
                apply_limit_buckets: false,
            }))
        })
        .map_err(|e| EngineError::Export(format!("wgpu adapter: {e}")))?;

        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("nexusvl-gpu-overlay"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
        }))
        .map_err(|e| EngineError::Export(format!("wgpu device: {e}")))?;

        let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("overlay-target"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TEX_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());

        let bytes_per_row = align(width * 4, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("overlay-readback"),
            size: bytes_per_row as u64 * height as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("overlay-shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("overlay-pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<GpuVert>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x4],
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: TEX_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        // 64 KiB initial vertex buffer — regrown on demand.
        let vbuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("overlay-verts"),
            size: 64 * 1024,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        #[cfg(feature = "glyphon")]
        let text = super::text::TextStack::new(&device, &queue, width, height, TEX_FORMAT);

        Ok(GpuOverlay {
            device,
            queue,
            width,
            height,
            target,
            view,
            readback,
            bytes_per_row,
            pipeline,
            vbuf,
            vbuf_size: 64 * 1024,
            #[cfg(feature = "glyphon")]
            text,
        })
    }

    /// Whether the glyphon text stack is available (feature + init ok).
    pub fn text_enabled(&self) -> bool {
        #[cfg(feature = "glyphon")]
        {
            self.text.is_some()
        }
        #[cfg(not(feature = "glyphon"))]
        {
            false
        }
    }

    /// Rasterize one frame of `prims` (canvas px) → tight RGBA8
    /// (`width*height*4`), transparent where nothing was drawn.
    pub fn render(&mut self, prims: &[GpuPrim]) -> Result<Vec<u8>> {
        let (verts, texts) = tessellate(prims);

        // Upload shape verts, positions normalized to NDC on CPU.
        let vert_count = verts.len();
        if vert_count > 0 {
            let mut ndc = Vec::with_capacity(verts.len());
            for v in &verts {
                ndc.push(GpuVert {
                    pos: [
                        (v.pos[0] / self.width as f32) * 2.0 - 1.0,
                        1.0 - (v.pos[1] / self.height as f32) * 2.0,
                    ],
                    color: v.color,
                });
            }
            let bytes = bytemuck::cast_slice(&ndc);
            if bytes.len() as u64 > self.vbuf_size {
                self.vbuf_size = (bytes.len() as u64).next_power_of_two();
                self.vbuf = self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("overlay-verts"),
                    size: self.vbuf_size,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
            }
            self.queue.write_buffer(&self.vbuf, 0, bytes);
        }

        #[cfg(feature = "glyphon")]
        let text_prepared = match &mut self.text {
            Some(ts) => ts.prepare(&self.device, &self.queue, &texts)?,
            None => 0usize,
        };
        #[cfg(not(feature = "glyphon"))]
        let _ = &texts;

        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("overlay-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.0,
                            g: 0.0,
                            b: 0.0,
                            a: 0.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if vert_count > 0 {
                pass.set_pipeline(&self.pipeline);
                pass.set_vertex_buffer(0, self.vbuf.slice(..));
                pass.draw(0..vert_count as u32, 0..1);
            }
            #[cfg(feature = "glyphon")]
            if text_prepared > 0 {
                if let Some(ts) = &self.text {
                    ts.render(&mut pass)?;
                }
            }
        }
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.target,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.bytes_per_row),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([enc.finish()]);

        // Synchronous readback.
        let (tx, rx) = mpsc::channel();
        self.readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            })
            .map_err(|e| EngineError::Export(format!("gpu poll: {e}")))?;
        rx.recv()
            .map_err(|_| EngineError::Export("gpu map channel dropped".into()))?
            .map_err(|e| EngineError::Export(format!("gpu map: {e}")))?;

        let mapped = self
            .readback
            .slice(..)
            .get_mapped_range()
            .map_err(|e| EngineError::Export(format!("gpu map range: {e}")))?;
        let mut out = Vec::with_capacity(self.width as usize * self.height as usize * 4);
        let stride = self.width as usize * 4;
        // Unpremultiply: ALPHA_BLENDING over a cleared target stores
        // premultiplied RGB (rgb·a) with straight alpha. ffmpeg `overlay`
        // and the preview compositor expect STRAIGHT alpha — without
        // this pass semi-transparent fills/glyph edges composite at
        // ~α² (E4P-PARITY F1: 35% fill rendered as ~12%).
        for row in 0..self.height as usize {
            let s = row * self.bytes_per_row as usize;
            let mut px = mapped[s..s + stride].to_vec();
            for p in px.chunks_exact_mut(4) {
                let a = p[3] as u32;
                if a > 0 && a < 255 {
                    for c in &mut p[..3] {
                        *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
                    }
                }
            }
            out.extend_from_slice(&px);
        }
        drop(mapped);
        self.readback.unmap();
        Ok(out)
    }
}

fn align(v: u32, a: u32) -> u32 {
    v.div_ceil(a) * a
}

/// Probe whether a GPU context can be created (feature-gated callers use
/// this once per export to decide gpu vs ass path).
pub fn probe() -> bool {
    GpuOverlay::new(64, 64).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu::shapes::Color4;

    /// Capability-gated smoke: skipped (reported) when no adapter exists.
    #[test]
    fn filled_rect_produces_pixels() {
        let mut g = match GpuOverlay::new(64, 64) {
            Ok(g) => g,
            Err(e) => {
                eprintln!("SKIP gpu smoke: {e}");
                return;
            }
        };
        let rgba = g
            .render(&[GpuPrim::FilledRect {
                x: 8.0,
                y: 8.0,
                w: 20.0,
                h: 20.0,
                c: Color4::rgba(1.0, 0.0, 0.0, 1.0),
            }])
            .expect("render");
        assert_eq!(rgba.len(), 64 * 64 * 4);
        let i = (20 * 64 + 20) * 4;
        assert!(rgba[i + 3] > 200, "center pixel should be opaque red, got {:?}", &rgba[i..i + 4]);
        let o = (2 * 64 + 2) * 4;
        assert_eq!(rgba[o + 3], 0, "corner should stay transparent");
    }
}
