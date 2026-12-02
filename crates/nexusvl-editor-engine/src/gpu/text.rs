//! glyphon text stack for the GPU overlay (E3-B, `glyphon` feature).
//!
//! One [`TextStack`] per [`super::device::GpuOverlay`]: owns the
//! `FontSystem`/atlas/viewport and turns [`TextRequest`]s into glyphon
//! `TextArea`s inside the shared render pass. Buffers are rebuilt per frame
//! (cheap; keeps per-frame state minimal).

use crate::error::{EngineError, Result};
use crate::gpu::shapes::{Color4, TextAnchor, TextRequest};
use glyphon::cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, Style, Weight, Wrap};
use glyphon::{Cache, Color, Resolution, TextArea, TextAtlas, TextBounds, TextRenderer, Viewport};
use wgpu::{Device, MultisampleState, Queue, RenderPass, TextureFormat};

/// Per-request placement computed after shaping.
struct Placed {
    left: f32,
    top: f32,
    color: Color4,
}

pub struct TextStack {
    font_system: FontSystem,
    renderer: TextRenderer,
    atlas: TextAtlas,
    viewport: Viewport,
    // Kept alive for the session — atlas/viewport bind groups reference it.
    _cache: Cache,
    swash: glyphon::cosmic_text::SwashCache,
    width: u32,
    height: u32,
}

impl TextStack {
    pub fn new(device: &Device, queue: &Queue, width: u32, height: u32, format: TextureFormat) -> Option<Self> {
        let font_system = FontSystem::new();
        let cache = Cache::new(device);
        let mut atlas = TextAtlas::new(device, queue, &cache, format);
        let mut viewport = Viewport::new(device, &cache);
        viewport.update(
            queue,
            Resolution {
                width: width.max(1),
                height: height.max(1),
            },
        );
        let renderer = TextRenderer::new(&mut atlas, device, MultisampleState::default(), None);
        Some(TextStack {
            font_system,
            renderer,
            atlas,
            viewport,
            _cache: cache,
            swash: glyphon::cosmic_text::SwashCache::new(),
            width,
            height,
        })
    }

    /// Shape `texts` and stage them for [`Self::render`]. Returns the number
    /// of text areas prepared (0 = nothing to draw).
    pub fn prepare(
        &mut self,
        device: &Device,
        queue: &Queue,
        texts: &[TextRequest],
    ) -> Result<usize> {
        if texts.is_empty() {
            return Ok(0);
        }
        // Pass 1: shape every request into a stable buffer slot.
        let mut buffers: Vec<Buffer> = Vec::with_capacity(texts.len());
        let mut placed: Vec<Placed> = Vec::with_capacity(texts.len());
        for t in texts {
            let size = (t.size_px.max(4.0)) as f32;
            let mut buf = Buffer::new(&mut self.font_system, Metrics::relative(size, 1.25));
            let max_w = (t.max_w.max(8.0)) as f32;
            let max_h = t.max_h.max(size as f64 * 1.3) as f32;
            buf.set_size(Some(max_w), Some(max_h));
            buf.set_wrap(Wrap::WordOrGlyph);
            let mut attrs = match t.font_family.as_deref() {
                Some(f) if !f.is_empty() => Attrs::new().family(Family::Name(f)),
                _ => Attrs::new().family(Family::SansSerif),
            };
            if t.bold {
                attrs = attrs.weight(Weight::BOLD);
            }
            if t.italic {
                attrs = attrs.style(Style::Italic);
            }
            buf.set_text(&t.text, &attrs, Shaping::Advanced, None);
            buf.shape_until_scroll(&mut self.font_system, false);

            let mut h = 0.0f32;
            let mut w = 0.0f32;
            for run in buf.layout_runs() {
                h = h.max(run.line_top + run.line_height);
                w = w.max(run.line_w);
            }
            let (left, top) = match t.anchor {
                TextAnchor::TopLeft => (t.x as f32, t.y as f32),
                TextAnchor::BottomCenter => {
                    let top = (self.height as f32 - t.y as f32 - h).max(0.0);
                    let cx = t.x as f32 + (max_w - w).max(0.0) / 2.0;
                    (cx, top)
                }
                TextAnchor::AssAnchor { align } => {
                    // Numpad alignment: col 0/1/2 = left/center/right,
                    // row 0/1/2 = bottom/middle/top of the bounds.
                    let a = align.clamp(1, 9);
                    let col = ((a - 1) % 3) as f32;
                    let row = ((a - 1) / 3) as f32;
                    let left = t.x as f32 - w * col / 2.0;
                    let top = t.y as f32 - h * (2.0 - row) / 2.0;
                    (left.max(0.0), top.max(0.0))
                }
            };
            placed.push(Placed { left, top, color: t.c });
            buffers.push(buf);
        }
        // Pass 2: buffers are final — TextAreas may borrow them.
        let areas: Vec<TextArea<'_>> = buffers
            .iter()
            .zip(placed.iter())
            .map(|(b, p)| {
                let c = p.color;
                TextArea {
                    buffer: b,
                    left: p.left,
                    top: p.top,
                    scale: 1.0,
                    bounds: TextBounds {
                        left: 0,
                        top: 0,
                        right: self.width as i32,
                        bottom: self.height as i32,
                    },
                    default_color: Color::rgba(
                        (c.r.clamp(0.0, 1.0) * 255.0) as u8,
                        (c.g.clamp(0.0, 1.0) * 255.0) as u8,
                        (c.b.clamp(0.0, 1.0) * 255.0) as u8,
                        (c.a.clamp(0.0, 1.0) * 255.0) as u8,
                    ),
                    custom_glyphs: &[],
                }
            })
            .collect();
        self.renderer
            .prepare(
                device,
                queue,
                &mut self.font_system,
                &mut self.atlas,
                &self.viewport,
                areas,
                &mut self.swash,
            )
            .map_err(|e| EngineError::Export(format!("glyphon prepare: {e}")))?;
        Ok(buffers.len())
    }

    /// Draw prepared glyphs into the active render pass.
    pub fn render(&self, pass: &mut RenderPass<'_>) -> Result<()> {
        self.renderer
            .render(&self.atlas, &self.viewport, pass)
            .map_err(|e| EngineError::Export(format!("glyphon render: {e}")))
    }
}
