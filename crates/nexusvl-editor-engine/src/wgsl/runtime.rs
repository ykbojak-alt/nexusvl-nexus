//! wgpu runtime for Concat WGSL effect packages (batch 2).
//!
//! Narrow frame pass: RGBA8 in -> RGBA8 out. No full-scene compositor.
//! Contract/layout mirrors Concat `concat-render/src/gpu.rs` (v0.2.13):
//! - group 0: source texture_2d + sampler
//! - group 1: uniform Frame (32B) + uniform Params
//! - group 2: LUT texture_3d (Rgba16Float, identity 2x2x2) + sampler
//! - group 3: reveal texture_2d (R8Unorm, identity 1x1 white) + sampler

use crate::effects::{EffectCatalogue, EffectPackage};
use crate::error::{EngineError, Result};
use crate::wgsl::compile::WgslShader;
use std::collections::BTreeMap;
use std::sync::mpsc;

const TEX_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const FRAME_BYTES: u64 = 32;
const MIN_PARAMS_BYTES: u64 = 16;

pub struct WgslEffectRuntime {
    device: wgpu::Device,
    queue: wgpu::Queue,
    group0_layout: wgpu::BindGroupLayout,
    group1_layout: wgpu::BindGroupLayout,
    _group2_layout: wgpu::BindGroupLayout,
    _group3_layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    sampler: wgpu::Sampler,
    lut_group: wgpu::BindGroup,
    reveal_group: wgpu::BindGroup,
    _lut_texture: wgpu::Texture,
    _reveal_texture: wgpu::Texture,
}

pub struct CompiledWgslPass {
    shader: WgslShader,
    pipeline: wgpu::RenderPipeline,
    frame_buf: wgpu::Buffer,
    params_buf: wgpu::Buffer,
    group1: wgpu::BindGroup,
    params_size: u64,
    /// The package's own defaults (key -> value from `effect.toml`). Used as
    /// the base when a frame supplies no value and no explicit default.
    defaults: BTreeMap<String, f64>,
}

pub struct WgslFrameInput<'a> {
    pub rgba: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub time: f32,
    pub intensity: f32,
    pub clip_time: f32,
    pub values: &'a BTreeMap<String, f64>,
    pub defaults: &'a BTreeMap<String, f64>,
}

impl WgslEffectRuntime {
    pub fn new() -> Result<Self> {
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
            label: Some("nexusvl-wgsl-runtime"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
        }))
        .map_err(|e| EngineError::Export(format!("wgpu device: {e}")))?;

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("wgsl-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let group0_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("wgsl-g0-source"),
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

        let uniform_entry = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let group1_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("wgsl-g1-uniforms"),
            entries: &[uniform_entry(0), uniform_entry(1)],
        });

        let group2_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("wgsl-g2-lut"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D3,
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

        let group3_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("wgsl-g3-reveal"),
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
            label: Some("wgsl-effect-pipeline-layout"),
            bind_group_layouts: &[Some(&group0_layout), Some(&group1_layout), Some(&group2_layout), Some(&group3_layout)],
            immediate_size: 0,
        });

        let (lut_texture, lut_group) = create_identity_lut(&device, &queue, &group2_layout, &sampler)?;
        let (reveal_texture, reveal_group) = create_identity_reveal(&device, &queue, &group3_layout, &sampler);

        Ok(Self {
            device,
            queue,
            group0_layout,
            group1_layout,
            _group2_layout: group2_layout,
            _group3_layout: group3_layout,
            pipeline_layout,
            sampler,
            lut_group,
            reveal_group,
            _lut_texture: lut_texture,
            _reveal_texture: reveal_texture,
        })
    }

    pub fn compile_package(&self, package: &EffectPackage) -> Result<CompiledWgslPass> {
        let shader = WgslShader::compile(package).map_err(EngineError::Export)?;
        let defaults: BTreeMap<String, f64> = package
            .params
            .iter()
            .map(|param| (param.key.clone(), param.default))
            .collect();
        let module = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(&shader.package),
            source: wgpu::ShaderSource::Wgsl(shader.source.clone().into()),
        });
        let pipeline = self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(&shader.package),
            layout: Some(&self.pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: TEX_FORMAT,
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

        let frame_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wgsl-frame"),
            size: FRAME_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let params_size = (shader.span.max(MIN_PARAMS_BYTES as usize) as u64).max(MIN_PARAMS_BYTES);
        let params_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wgsl-params"),
            size: params_size,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group1 = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("wgsl-g1"),
            layout: &self.group1_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: frame_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: params_buf.as_entire_binding() },
            ],
        });
        Ok(CompiledWgslPass { shader, pipeline, frame_buf, params_buf, group1, params_size, defaults })
    }

    pub fn render_rgba(&self, pass: &CompiledWgslPass, input: WgslFrameInput<'_>) -> Result<Vec<u8>> {
        let (w, h) = (input.width, input.height);
        if w == 0 || h == 0 {
            return Err(EngineError::Export("wgsl render: zero-size frame".into()));
        }
        let expected = (w as usize) * (h as usize) * 4;
        if input.rgba.len() != expected {
            return Err(EngineError::Export(format!(
                "wgsl render: rgba len {} != expected {} ({}x{})",
                input.rgba.len(), expected, w, h
            )));
        }

        let frame_block: [f32; 8] = [w as f32, h as f32, input.time, input.intensity, input.clip_time, 0.0, 0.0, 0.0];
        let frame_bytes: Vec<u8> = frame_block.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.queue.write_buffer(&pass.frame_buf, 0, &frame_bytes);

        let mut params = if input.defaults.is_empty() {
            pass.shader.params_bytes(input.values, &pass.defaults)
        } else {
            let mut merged = pass.defaults.clone();
            merged.extend(input.defaults.iter().map(|(k, v)| (k.clone(), *v)));
            pass.shader.params_bytes(input.values, &merged)
        };
        params.resize(pass.params_size as usize, 0);
        self.queue.write_buffer(&pass.params_buf, 0, &params);

        let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
        let source = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("wgsl-source"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TEX_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &source, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            input.rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
            size,
        );
        let source_view = source.create_view(&wgpu::TextureViewDescriptor::default());
        let group0 = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("wgsl-g0"),
            layout: &self.group0_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&source_view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        });

        let target = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("wgsl-target"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TEX_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let target_view = target.create_view(&wgpu::TextureViewDescriptor::default());

        let bytes_per_row = align(w * 4, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wgsl-readback"),
            size: bytes_per_row as u64 * h as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("wgsl-encoder") });
        {
            let mut rp = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("wgsl-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rp.set_pipeline(&pass.pipeline);
            rp.set_bind_group(0, &group0, &[]);
            rp.set_bind_group(1, &pass.group1, &[]);
            rp.set_bind_group(2, &self.lut_group, &[]);
            rp.set_bind_group(3, &self.reveal_group, &[]);
            rp.draw(0..3, 0..1);
        }
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo { texture: &target, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            wgpu::TexelCopyBufferInfo { buffer: &readback, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bytes_per_row), rows_per_image: Some(h) } },
            size,
        );
        self.queue.submit([encoder.finish()]);

        let slice = readback.slice(..);
        let (tx, rx) = mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| { let _ = tx.send(r); });
        let _ = self.device.poll(wgpu::PollType::wait_indefinitely());
        rx.recv().map_err(|e| EngineError::Export(format!("wgpu map recv: {e}")))?
            .map_err(|e| EngineError::Export(format!("wgpu map: {e}")))?;
        let mapped = slice.get_mapped_range().map_err(|e| EngineError::Export(format!("wgpu map range: {e}")))?;
        let mut out = vec![0u8; expected];
        let row_bytes = (w * 4) as usize;
        for y in 0..h as usize {
            let src = y * bytes_per_row as usize;
            let dst = y * row_bytes;
            out[dst..dst + row_bytes].copy_from_slice(&mapped[src..src + row_bytes]);
        }
        drop(mapped);
        readback.unmap();
        Ok(out)
    }
}

pub fn find_package(id: &str) -> Option<EffectPackage> {
    EffectCatalogue::builtin().get(id).cloned()
}

fn align(v: u32, a: u32) -> u32 { ((v + a - 1) / a) * a }

fn create_identity_lut(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
) -> Result<(wgpu::Texture, wgpu::BindGroup)> {
    let n = 2u32; // Lut::identity(2)
    let mut rgba_f16: Vec<u8> = Vec::with_capacity((n * n * n * 4 * 2) as usize);
    for z in 0..n {
        for y in 0..n {
            for x in 0..n {
                let r = x as f32 / (n - 1) as f32;
                let g = y as f32 / (n - 1) as f32;
                let b = z as f32 / (n - 1) as f32;
                for c in [r, g, b, 1.0f32] {
                    rgba_f16.extend_from_slice(&f32_to_f16_bits(c).to_le_bytes());
                }
            }
        }
    }
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("wgsl-identity-lut"),
        size: wgpu::Extent3d { width: n, height: n, depth_or_array_layers: n },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D3,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        &rgba_f16,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(n * 8), rows_per_image: Some(n) },
        wgpu::Extent3d { width: n, height: n, depth_or_array_layers: n },
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("wgsl-g2"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
        ],
    });
    Ok((texture, group))
}

fn create_identity_reveal(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
) -> (wgpu::Texture, wgpu::BindGroup) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("wgsl-identity-reveal"),
        size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        &[255u8],
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(1), rows_per_image: Some(1) },
        wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("wgsl-g3"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(sampler) },
        ],
    });
    (texture, group)
}

fn f32_to_f16_bits(val: f32) -> u16 {
    let x = val.to_bits();
    let sign = ((x >> 31) & 1) as u16;
    let exp = ((x >> 23) & 0xff) as i32;
    let mant = x & 0x7f_ffff;
    if exp == 0xff {
        return (sign << 15) | 0x7c00 | u16::from(mant != 0) * 0x200;
    }
    let unbiased = exp - 127;
    if unbiased > 15 {
        return (sign << 15) | 0x7c00;
    }
    if unbiased < -14 {
        if unbiased < -24 {
            return sign << 15;
        }
        let m = mant | 0x80_0000;
        let shift = (-14 - unbiased) as u32 + 13;
        let mut hm = (m >> shift) as u16;
        let rem = m & ((1u32 << shift) - 1);
        let half = 1u32 << (shift - 1);
        if rem > half || (rem == half && (hm & 1) == 1) {
            hm += 1;
        }
        return (sign << 15) | hm;
    }
    let h_exp = (unbiased + 15) as u16;
    let mut hm = (mant >> 13) as u16;
    let rem = mant & 0x1fff;
    if rem > 0x1000 || (rem == 0x1000 && (hm & 1) == 1) {
        hm += 1;
        if hm == 0x400 {
            return (sign << 15) | (((h_exp + 1) & 0x1f) << 10);
        }
    }
    (sign << 15) | (h_exp << 10) | hm
}
