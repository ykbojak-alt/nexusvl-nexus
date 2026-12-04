//! [`PreviewSurface`] — presentation boundary (E4 §6.F, accept §6, D5).
//!
//! The engine never owns the platform window: the desktop/Tauri crate
//! creates the `wgpu::Surface` from the native handle (raw-window-handle
//! 0.6, already in the lock via tao/wry) and hands it to
//! [`WgpuSurface::attach`]. This crate adds **no** windowing deps.
//!
//! - [`BitmapSurface`] — debug/compat RGBA buffer. Explicitly labeled
//!   `BitmapFallback`; it is NEVER the parity truth path (accept §6).
//! - [`WgpuSurface`] — native GPU present, feature `preview` (= `wgpu`).
//!   Reuses the same wgpu major as E3-B (`wgpu 30`) — no second stack.

use crate::compositor::FrameTarget;
use crate::error::{EngineError, Result};

/// Which pixel path presents frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfaceKind {
    /// wgpu surface → native window (primary path).
    NativeGpu,
    /// CPU RGBA buffer — debug/compat only, never parity truth.
    BitmapFallback,
}

/// Presentation surface contract (accept §6).
/// `Send` so sessions can live in the desktop's managed command state.
pub trait PreviewSurface: Send {
    /// Resize the drawable (window resize / DPI change).
    fn resize(&mut self, width: u32, height: u32) -> Result<()>;
    /// Present one canvas-size RGBA8 frame.
    fn present(&mut self, frame: &FrameTarget) -> Result<()>;
    fn kind(&self) -> SurfaceKind;
    fn size(&self) -> (u32, u32);
    /// Human label for warnings/reports ("low perf/fallback" etc.).
    fn label(&self) -> &'static str;
    /// Latest presented frame as owned RGBA8 — `None` when the surface
    /// can't hand back pixels (native/GPU surfaces). BitmapSurface only.
    fn latest_rgba(&self) -> Option<(u32, u32, Vec<u8>)> {
        None
    }
    /// Number of frames presented so far — snapshot change detection.
    /// `0` for surfaces that don't count (they can't serve snapshots anyway).
    fn presents(&self) -> u64 {
        0
    }
}

/// Debug/compat surface: keeps the latest RGBA frame in memory.
/// A host can pull it via [`latest`](Self::latest) for a webview/image
/// bridge — explicitly the fallback path, not the truth path.
#[derive(Debug)]
pub struct BitmapSurface {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    pub presents: u64,
}

impl BitmapSurface {
    pub fn new(width: u32, height: u32) -> Self {
        BitmapSurface {
            width: width.max(1),
            height: height.max(1),
            rgba: vec![0; width.max(1) as usize * height.max(1) as usize * 4],
            presents: 0,
        }
    }

    /// Latest presented frame (for tests / bitmap bridge).
    pub fn latest(&self) -> (u32, u32, &[u8]) {
        (self.width, self.height, &self.rgba)
    }
}

impl PreviewSurface for BitmapSurface {
    fn latest_rgba(&self) -> Option<(u32, u32, Vec<u8>)> {
        Some((self.width, self.height, self.rgba.clone()))
    }
    fn presents(&self) -> u64 {
        self.presents
    }
    fn resize(&mut self, width: u32, height: u32) -> Result<()> {
        self.width = width.max(1);
        self.height = height.max(1);
        self.rgba = vec![0; self.width as usize * self.height as usize * 4];
        Ok(())
    }

    fn present(&mut self, frame: &FrameTarget) -> Result<()> {
        if frame.width == 0 || frame.height == 0 {
            return Err(EngineError::Export("bitmap surface: empty frame".into()));
        }
        self.width = frame.width;
        self.height = frame.height;
        self.rgba = frame.rgba.clone();
        self.presents += 1;
        Ok(())
    }

    fn kind(&self) -> SurfaceKind {
        SurfaceKind::BitmapFallback
    }

    fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn label(&self) -> &'static str {
        "bitmap fallback (low perf — not parity truth)"
    }
}

/// Native wgpu present surface (feature `preview`). Constructed by the
/// desktop crate from a window handle; the engine only sees
/// `wgpu::Surface<'static>` + shared device/queue.
#[cfg(feature = "preview")]
pub struct WgpuSurface {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    frame_tex: Option<(wgpu::Texture, wgpu::TextureView)>,
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    width: u32,
    height: u32,
}

#[cfg(feature = "preview")]
impl WgpuSurface {
    /// Attach a caller-created surface. `adapter` is used only to pick a
    /// compatible format; device/queue are shared with the session's GPU
    /// work where possible (desktop owns them).
    pub fn attach(
        surface: wgpu::Surface<'static>,
        adapter: &wgpu::Adapter,
        device: wgpu::Device,
        queue: wgpu::Queue,
        width: u32,
        height: u32,
    ) -> Result<Self> {
        let caps = surface.get_capabilities(adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .or_else(|| caps.formats.first().copied())
            .ok_or_else(|| EngineError::Export("wgpu surface: no compatible format".into()))?;
        let alpha = caps
            .alpha_modes
            .first()
            .copied()
            .unwrap_or(wgpu::CompositeAlphaMode::Auto);
        let mut config = surface
            .get_default_config(adapter, width.max(1), height.max(1))
            .unwrap_or(wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format,
                width: width.max(1),
                height: height.max(1),
                present_mode: wgpu::PresentMode::Fifo,
                desired_maximum_frame_latency: 2,
                alpha_mode: alpha,
                color_space: wgpu::SurfaceColorSpace::Auto,
                view_formats: vec![],
            });
        config.format = format;
        surface.configure(&device, &config);

        // Blit pipeline: fullscreen triangle sampling the frame texture.
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("preview-blit"),
            source: wgpu::ShaderSource::Wgsl(BLIT_SHADER.into()),
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("preview-blit-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("preview-blit-pl"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("preview-blit"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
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
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("preview-blit-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        Ok(WgpuSurface {
            surface,
            device,
            queue,
            config,
            frame_tex: None,
            pipeline,
            bind_group_layout,
            sampler,
            width: width.max(1),
            height: height.max(1),
        })
    }

    fn ensure_frame_tex(&mut self, w: u32, h: u32) {
        let need = match &self.frame_tex {
            Some((t, _)) => t.width() != w || t.height() != h,
            None => true,
        };
        if need {
            let tex = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("preview-frame"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            self.frame_tex = Some((tex, view));
        }
    }
}

#[cfg(feature = "preview")]
const BLIT_SHADER: &str = r#"
@group(0) @binding(0) var tex: texture_2d<f32>;
@group(0) @binding(1) var samp: sampler;
struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};
@vertex
fn vs(@builtin(vertex_index) i: u32) -> VsOut {
    var o: VsOut;
    let p = array<vec2<f32>, 3>(vec2(-1.0, -3.0), vec2(3.0, 1.0), vec2(-1.0, 1.0));
    o.pos = vec4(p[i], 0.0, 1.0);
    o.uv = vec2((p[i].x + 1.0) * 0.5, 1.0 - (p[i].y + 1.0) * 0.5);
    return o;
}
@fragment
fn fs(v: VsOut) -> @location(0) vec4<f32> {
    return textureSample(tex, samp, v.uv);
}
"#;

#[cfg(feature = "preview")]
impl PreviewSurface for WgpuSurface {
    fn resize(&mut self, width: u32, height: u32) -> Result<()> {
        self.width = width.max(1);
        self.height = height.max(1);
        self.config.width = self.width;
        self.config.height = self.height;
        self.surface.configure(&self.device, &self.config);
        self.ensure_frame_tex(self.width, self.height);
        Ok(())
    }

    fn present(&mut self, frame: &FrameTarget) -> Result<()> {
        if frame.width == 0 || frame.height == 0 || frame.rgba.is_empty() {
            return Err(EngineError::Export("wgpu surface: empty frame".into()));
        }
        // Frame texture matches the FRAME size (canvas), not the window —
        // the blit scales to the surface via viewport-independent UVs.
        self.ensure_frame_tex(frame.width, frame.height);
        let (ftex, fview) = self.frame_tex.as_ref().unwrap();
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: ftex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &frame.rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(frame.width * 4),
                rows_per_image: Some(frame.height),
            },
            wgpu::Extent3d {
                width: frame.width,
                height: frame.height,
                depth_or_array_layers: 1,
            },
        );
        let out = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t)
            | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            // Skip this frame — occluded/minimized or transient; the
            // compositor will present the next one.
            wgpu::CurrentSurfaceTexture::Timeout
            | wgpu::CurrentSurfaceTexture::Occluded => return Ok(()),
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.device, &self.config);
                return Ok(());
            }
            other => {
                return Err(EngineError::Export(format!(
                    "wgpu surface texture: {other:?}"
                )))
            }
        };
        let view = out.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("preview-blit-bg"),
            layout: &self.bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(fview) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("preview-present"),
        });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("preview-blit-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.0, g: 0.0, b: 0.0, a: 1.0 }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([enc.finish()]);
        self.queue.present(out);
        Ok(())
    }

    fn kind(&self) -> SurfaceKind {
        SurfaceKind::NativeGpu
    }

    fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn label(&self) -> &'static str {
        "native wgpu surface"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitmap_surface_stores_latest_frame() {
        let mut s = BitmapSurface::new(4, 4);
        let f = FrameTarget { width: 2, height: 2, rgba: vec![9u8; 16] };
        s.present(&f).unwrap();
        let (w, h, px) = s.latest();
        assert_eq!((w, h), (2, 2));
        assert_eq!(px.len(), 16);
        assert_eq!(s.kind(), SurfaceKind::BitmapFallback);
        assert_eq!(s.presents, 1);
    }

    #[test]
    fn bitmap_resize_clears() {
        let mut s = BitmapSurface::new(4, 4);
        s.resize(8, 8).unwrap();
        let (_, _, px) = s.latest();
        assert_eq!(px.len(), 8 * 8 * 4);
        assert!(px.iter().all(|&b| b == 0));
    }
}
