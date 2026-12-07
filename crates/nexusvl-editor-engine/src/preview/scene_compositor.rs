//! [`SceneCompositor`] — preview scene composer (E4 §6.E adapter layer).
//!
//! Composites one output frame from decoded inputs, in canvas space:
//!
//! 1. canvas background color;
//! 2. screen base frame into `screen_rect` — contain-fit (letterbox) or
//!    cover+crop when the E5 [`LayoutPlan`] says `fill_crop`;
//! 3. camera PiP into the resolved [`CameraPlacement`] rect;
//! 4. overlay layer (annotations + captions) via the E3-B
//!    [`crate::gpu::GpuOverlayCompositor`] — the same `frame_prims` +
//!    `CanvasLayoutTransform` contract family export uses (HIGH-2/HIGH-3).
//!
//! When `wgpu`+`glyphon` are not compiled the overlay layer is skipped
//! with a recorded warning — never silent (parity-protect: overlays are
//! not disabled for performance, only for missing capability).

use crate::compositor::FrameTarget;
use crate::document::{BlendMode, CropRect};
use crate::error::Result;
use crate::gpu::shapes::parse_color;
use crate::layout::CanvasLayoutTransform;
use crate::scene::CameraPlacement;
use nexusvl_recorder::project::AnnotationDocument;

/// Everything the compositor needs that doesn't change per frame.
pub struct SceneSpec {
    pub canvas_w: u32,
    pub canvas_h: u32,
    /// Canvas background `#RRGGBB`.
    pub background: String,
    /// Effective screen rect in canvas px (plan + explicit transform
    /// override already applied by the session — same as export).
    pub screen_rect: (i64, i64, i64, i64),
    /// `screen-fill-crop` → cover+crop instead of contain.
    pub fill_crop: bool,
    /// Resolved camera placement (C3) — `None` when camera disabled.
    pub camera: Option<CameraPlacement>,
    /// content-norm → canvas transform for annotation prims.
    pub annotation_transform: CanvasLayoutTransform,
    /// Remapped (output-timeline) annotation doc.
    pub annotations: Option<AnnotationDocument>,
    /// Remapped caption doc.
    pub captions: Option<crate::captions::CaptionDocument>,
}

/// CPU scene composer + optional GPU overlay layer.
pub struct SceneCompositor {
    spec: SceneSpec,
    /// Scratch buffer for the zoom path (fitted screen frame before the
    /// windowed blit). `RefCell` keeps `render` `&self`.
    zoom_scratch: std::cell::RefCell<Vec<u8>>,
    /// `Some` only under `wgpu`+`glyphon` AND adapter available.
    #[cfg(all(feature = "wgpu", feature = "glyphon"))]
    gpu_overlay: Option<crate::gpu::GpuOverlayCompositor>,
    /// Set once when overlays are skipped for missing capability.
    pub overlays_degraded: bool,
}

/// One decoded input frame (from [`crate::preview::DecodedRaw`]).
pub struct LayerFrame<'a> {
    pub rgba: &'a [u8],
    pub width: u32,
    pub height: u32,
}

/// Canvas placement for one active media-layer clip (v2 tracks.layers).
/// Resolved once per session from the clip's `transform`/`crop` and the
/// layer's `opacity`; the per-frame path only swaps in decoded pixels.
#[derive(Debug, Clone, Copy, Default)]
pub struct ClipDraw {
    /// Pixel rect on canvas. Full-canvas contain when the clip has no
    /// explicit transform (same fit rule as the screen track).
    pub rect: (i64, i64, i64, i64),
    /// Pixel-space crop inside the source frame; `None` = full frame.
    pub crop: Option<CropRect>,
    /// Layer opacity multiplier (0.0–1.0) applied at blend time.
    pub opacity: f64,
    /// Optional canvas-space scissor rect (wipe transitions): pixels
    /// outside are not drawn. `None` = unclipped.
    pub reveal: Option<(i64, i64, i64, i64)>,
    /// Mirror the picture left↔right (W-073-P3 preview parity with the
    /// export's `hflip`).
    pub flip_h: bool,
    /// Mirror the picture top↔bottom (export's `vflip`).
    pub flip_v: bool,
    /// How the picture meets what is beneath it (W-073-P3 preview parity
    /// with the export's `blend` filter). `Normal`/`Unknown` = plain
    /// source-over.
    pub blend: BlendMode,
}

/// Per-draw picture options shared by the blit paths.
#[derive(Debug, Clone, Copy, Default)]
pub struct DrawOpts {
    pub flip_h: bool,
    pub flip_v: bool,
    pub blend: BlendMode,
}

impl DrawOpts {
    fn from_draw(d: &ClipDraw) -> DrawOpts {
        DrawOpts { flip_h: d.flip_h, flip_v: d.flip_v, blend: d.blend }
    }
}

impl SceneCompositor {
    /// Build the compositor. GPU overlay is attempted only when the
    /// feature pair is compiled; failure → CPU-only + `overlays_degraded`.
    pub fn new(spec: SceneSpec) -> Result<Self> {
        #[cfg(all(feature = "wgpu", feature = "glyphon"))]
        let gpu_overlay = Self::try_gpu_overlay(&spec);
        let has_overlay_content = spec
            .annotations
            .as_ref()
            .map(|d| !d.items.is_empty())
            .unwrap_or(false)
            || spec.captions.as_ref().map(|d| !d.items.is_empty()).unwrap_or(false);
        #[cfg(all(feature = "wgpu", feature = "glyphon"))]
        let degraded = gpu_overlay.is_none() && has_overlay_content;
        #[cfg(not(all(feature = "wgpu", feature = "glyphon")))]
        let degraded = has_overlay_content;
        Ok(SceneCompositor {
            spec,
            zoom_scratch: std::cell::RefCell::new(Vec::new()),
            #[cfg(all(feature = "wgpu", feature = "glyphon"))]
            gpu_overlay,
            overlays_degraded: degraded,
        })
    }

    #[cfg(all(feature = "wgpu", feature = "glyphon"))]
    fn try_gpu_overlay(spec: &SceneSpec) -> Option<crate::gpu::GpuOverlayCompositor> {
        use crate::gpu::GpuOverlaySpec;
        let has_content = spec.annotations.as_ref().map(|d| !d.items.is_empty()).unwrap_or(false)
            || spec.captions.as_ref().map(|d| !d.items.is_empty()).unwrap_or(false);
        if !has_content {
            return None; // nothing to overlay — skip GPU context entirely
        }
        let s = GpuOverlaySpec {
            canvas_w: spec.canvas_w,
            canvas_h: spec.canvas_h,
            annotations: spec.annotations.clone(),
            annotation_transform: spec.annotation_transform,
            captions: spec.captions.clone(),
        };
        crate::gpu::GpuOverlayCompositor::new(s).ok()
    }

    /// Render one output frame. `base`/`cam` are `None` for gaps/disabled
    /// tracks — background fills those areas. `layers` are the active
    /// media-layer clips at this output time, already in z-order
    /// (bottom → top); each entry pairs decoded pixels with its
    /// [`ClipDraw`] placement. `zoom` is the solved zoom window for this
    /// frame (`scale > 1` crops the fitted screen content, matching the
    /// export zoompan window semantics); `cursor` is a canvas-sized RGBA
    /// overlay rasterized by the caller (cursor sprite + click pulses),
    /// blended between camera and the annotation/caption overlay — the
    /// export z-order slot.
    pub fn render(
        &self,
        base: Option<LayerFrame<'_>>,
        cam: Option<LayerFrame<'_>>,
        layers: &[(LayerFrame<'_>, ClipDraw)],
        zoom: Option<crate::zoom::ZoomFrame>,
        cursor: Option<&[u8]>,
        out_ms: i64,
        target: &mut FrameTarget,
    ) -> Result<()> {
        #[cfg(not(all(feature = "wgpu", feature = "glyphon")))]
        let _ = out_ms;
        let (cw, ch) = (self.spec.canvas_w as usize, self.spec.canvas_h as usize);
        if target.width != self.spec.canvas_w || target.height != self.spec.canvas_h {
            target.width = self.spec.canvas_w;
            target.height = self.spec.canvas_h;
            target.rgba = vec![0u8; cw * ch * 4];
        }
        // 1. background
        let bg = parse_color(&self.spec.background, 1.0);
        for px in target.rgba.chunks_exact_mut(4) {
            px[0] = (bg.r * 255.0) as u8;
            px[1] = (bg.g * 255.0) as u8;
            px[2] = (bg.b * 255.0) as u8;
            px[3] = 255;
        }
        // 2. screen base — zoom-aware: a magnified frame first fits into
        //    a screen_rect-sized buffer (the export `[vfit]` stage), then
        //    the zoom window is blitted back into `screen_rect`.
        match (base, zoom) {
            (Some(b), Some(zf)) if zf.scale > 1.001 => {
                let (_, _, sw, sh) = self.spec.screen_rect;
                let (sw, sh) = (sw.max(1) as usize, sh.max(1) as usize);
                {
                    let mut scratch = self.zoom_scratch.borrow_mut();
                    scratch.clear();
                    scratch.resize(sw * sh * 4, 0);
                    self.blit_scaled_buf(
                        &mut scratch, sw, sh,
                        b.rgba, b.width, b.height,
                        (0, 0, sw as i64, sh as i64),
                        self.spec.fill_crop,
                        None,
                        1.0,
                        None,
                        DrawOpts::default(),
                    );
                }
                let scratch = self.zoom_scratch.borrow();
                let (tx, ty) = crate::zoom::bounds::window_tl(&zf);
                let crop = CropRect {
                    x: (tx * sw as f64) as i64,
                    y: (ty * sh as f64) as i64,
                    w: (sw as f64 / zf.scale) as i64,
                    h: (sh as f64 / zf.scale) as i64,
                };
                self.blit_scaled(
                    &mut target.rgba, cw, ch,
                    &scratch, sw as u32, sh as u32,
                    self.spec.screen_rect,
                    false,
                    Some(crop),
                    1.0,
                    None,
                    DrawOpts::default(),
                );
            }
            (Some(b), _) => {
                self.blit_scaled_buf(
                    &mut target.rgba, cw, ch,
                    b.rgba, b.width, b.height,
                    self.spec.screen_rect,
                    self.spec.fill_crop,
                    None,
                    1.0,
                    None,
                    DrawOpts::default(),
                );
            }
            (None, _) => {}
        }
        // 3. media layers bottom → top (v2 clips; owner priority rule —
        //    later entries paint over earlier ones).
        for (lf, draw) in layers {
            self.blit_scaled(
                &mut target.rgba, cw, ch,
                lf.rgba, lf.width, lf.height,
                draw.rect,
                false,
                draw.crop,
                draw.opacity,
                draw.reveal,
                DrawOpts::from_draw(draw),
            );
        }
        // 4. camera PiP
        if let (Some(c), Some(place)) = (cam, &self.spec.camera) {
            self.blit_scaled(
                &mut target.rgba, cw, ch,
                c.rgba, c.width, c.height,
                (place.x, place.y, place.w as i64, place.h as i64),
                false,
                None,
                1.0,
                None,
                DrawOpts::default(),
            );
        }
        // 5. cursor overlay (rasterized by caller; export z-order slot:
        //    above camera, below annotations/captions).
        if let Some(buf) = cursor {
            if buf.len() == target.rgba.len() {
                blend_over(&mut target.rgba, buf);
            }
        }
        // 4. overlay layer (GPU when available)
        #[cfg(all(feature = "wgpu", feature = "glyphon"))]
        if let Some(gpu) = &self.gpu_overlay {
            use crate::compositor::Compositor;
            use std::time::Duration;
            let mut ov = FrameTarget::new(self.spec.canvas_w, self.spec.canvas_h);
            gpu.render_frame(None, Duration::from_millis(out_ms.max(0) as u64), &mut ov)?;
            blend_over(&mut target.rgba, &ov.rgba);
        }
        Ok(())
    }

    /// Canvas-sized blit — `dst_w`/`dst_h` are the destination buffer's
    /// pixel dims (canvas for normal calls, `screen_rect` for the zoom
    /// `[vfit]` scratch). `dst_clip` optionally scissors the draw to a
    /// canvas-space rect (wipe transitions).
    #[allow(clippy::too_many_arguments)]
    fn blit_scaled(
        &self,
        dst: &mut [u8],
        dst_w: usize,
        dst_h: usize,
        src: &[u8],
        src_w: u32,
        src_h: u32,
        rect: (i64, i64, i64, i64),
        fill_crop: bool,
        src_crop: Option<CropRect>,
        opacity: f64,
        dst_clip: Option<(i64, i64, i64, i64)>,
        opts: DrawOpts,
    ) {
        self.blit_scaled_buf(
            dst, dst_w, dst_h, src, src_w, src_h, rect, fill_crop, src_crop, opacity, dst_clip,
            opts,
        );
    }

    /// Scaled blit of `src` (src_w×src_h RGBA) into canvas rect
    /// `(x,y,w,h)` of a `dst_w`×`dst_h` RGBA buffer. `fill_crop` → cover
    /// the rect cropping source edges; otherwise contain-fit centered
    /// inside the rect. `src_crop` selects a pixel window inside the
    /// source frame (clamped to bounds) that is treated as the image to
    /// fit; `opacity` (0–1) alpha-blends over whatever is already in
    /// `dst`; `dst_clip` (canvas px) restricts which destination pixels
    /// are written.
    #[allow(clippy::too_many_arguments)]
    fn blit_scaled_buf(
        &self,
        dst: &mut [u8],
        dst_w: usize,
        dst_h: usize,
        src: &[u8],
        src_w: u32,
        src_h: u32,
        rect: (i64, i64, i64, i64),
        fill_crop: bool,
        src_crop: Option<CropRect>,
        opacity: f64,
        dst_clip: Option<(i64, i64, i64, i64)>,
        opts: DrawOpts,
    ) {
        let (cw, ch) = (dst_w, dst_h);
        if src_w == 0 || src_h == 0 || rect.2 <= 0 || rect.3 <= 0 {
            return;
        }
        // Effective source window: full frame, or `src_crop` clamped into
        // the frame (degenerate crops fall back to the full frame).
        let (mut ex, mut ey, mut ew, mut eh) = (0i64, 0i64, src_w as i64, src_h as i64);
        if let Some(c) = src_crop {
            if c.w > 0 && c.h > 0 {
                let x0 = c.x.clamp(0, src_w as i64 - 1);
                let y0 = c.y.clamp(0, src_h as i64 - 1);
                let x1 = (c.x + c.w).clamp(x0 + 1, src_w as i64);
                let y1 = (c.y + c.h).clamp(y0 + 1, src_h as i64);
                ex = x0;
                ey = y0;
                ew = x1 - x0;
                eh = y1 - y0;
            }
        }
        if ew <= 0 || eh <= 0 {
            return;
        }
        // Destination rect clipped to canvas.
        let dx0 = rect.0.max(0) as usize;
        let dy0 = rect.1.max(0) as usize;
        let dx1 = (rect.0 + rect.2).min(cw as i64).max(0) as usize;
        let dy1 = (rect.1 + rect.3).min(ch as i64).max(0) as usize;
        if dx1 <= dx0 || dy1 <= dy0 {
            return;
        }
        let op = opacity.clamp(0.0, 1.0);
        // Optional scissor (wipe reveal windows): canvas-space bounds
        // every written pixel must stay inside.
        let (cx0, cy0, cx1, cy1) = match dst_clip {
            Some((x, y, w, h)) => (
                x.max(0) as usize,
                y.max(0) as usize,
                (x + w).min(cw as i64).max(0) as usize,
                (y + h).min(ch as i64).max(0) as usize,
            ),
            None => (0, 0, cw, ch),
        };
        // Contain path: fitted box centered in the rect; letterbox bars
        // keep the background. Computed and returned early.
        if !fill_crop {
            let scale = (rect.2 as f64 / ew as f64).min(rect.3 as f64 / eh as f64);
            let dw = ew as f64 * scale;
            let dh = eh as f64 * scale;
            let ox = rect.0 as f64 + (rect.2 as f64 - dw) / 2.0;
            let oy = rect.1 as f64 + (rect.3 as f64 - dh) / 2.0;
            let fdx0 = ox.round().max(cx0 as f64) as usize;
            let fdy0 = oy.round().max(cy0 as f64) as usize;
            let fdx1 = (ox + dw).round().min(cx1 as f64).max(0.0) as usize;
            let fdy1 = (oy + dh).round().min(cy1 as f64).max(0.0) as usize;
            if fdx1 <= fdx0 || fdy1 <= fdy0 {
                return;
            }
            for dy in fdy0..fdy1 {
                for dx in fdx0..fdx1 {
                    // dst px → src px through the fitted box (virtual
                    // coords inside the crop window, then + offset).
                    let mut su = ex as usize
                        + (((dx as f64 - ox) / dw) * ew as f64)
                            .round()
                            .clamp(0.0, (ew - 1) as f64) as usize;
                    let mut sv = ey as usize
                        + (((dy as f64 - oy) / dh) * eh as f64)
                            .round()
                            .clamp(0.0, (eh - 1) as f64) as usize;
                    // W-073-P3 parity: mirror inside the effective source
                    // window (export flips the cropped, scaled frame).
                    if opts.flip_h {
                        su = (ex + ew - 1).max(0) as usize - (su - ex as usize);
                    }
                    if opts.flip_v {
                        sv = (ey + eh - 1).max(0) as usize - (sv - ey as usize);
                    }
                    let si = (sv * src_w as usize + su) * 4;
                    let di = (dy * cw + dx) * 4;
                    put_px(dst, di, src, si, op, opts.blend);
                }
            }
            return;
        }

        // Cover path (`screen-fill-crop`): the visible source window is a
        // centered crop of the effective window matching the destination
        // rect's aspect.
        let ra = rect.2 as f64 / rect.3.max(1) as f64;
        let sa = ew as f64 / eh.max(1) as f64;
        let (vw, vh) = if sa > ra {
            (eh as f64 * ra, eh as f64)
        } else {
            (ew as f64, ew as f64 / ra)
        };
        let map_sx = (ew as f64 - vw) / 2.0;
        let map_sy = (eh as f64 - vh) / 2.0;
        let map_sw = vw;
        let map_sh = vh;

        // Cover path: dst rect px → visible source window px. The
        // normalization domain stays the canvas-clipped rect; the
        // optional scissor only restricts which pixels get written.
        let (lx0, ly0) = (dx0.max(cx0), dy0.max(cy0));
        let (lx1, ly1) = (dx1.min(cx1), dy1.min(cy1));
        if lx1 <= lx0 || ly1 <= ly0 {
            return;
        }
        for dy in ly0..ly1 {
            for dx in lx0..lx1 {
                let u = ex as f64
                    + map_sx
                    + (dx - dx0) as f64 / (dx1 - dx0).max(1) as f64 * map_sw;
                let v = ey as f64
                    + map_sy
                    + (dy - dy0) as f64 / (dy1 - dy0).max(1) as f64 * map_sh;
                let mut su = (u as i64).clamp(ex, ex + ew - 1) as usize;
                let mut sv = (v as i64).clamp(ey, ey + eh - 1) as usize;
                if opts.flip_h {
                    su = (ex + ew - 1).max(0) as usize - (su - ex as usize);
                }
                if opts.flip_v {
                    sv = (ey + eh - 1).max(0) as usize - (sv - ey as usize);
                }
                let si = (sv * src_w as usize + su) * 4;
                let di = (dy * cw + dx) * 4;
                put_px(dst, di, src, si, op, opts.blend);
            }
        }
    }
}

/// Write one source pixel into `dst` at byte offset `di`, alpha-blending
/// by `opacity` (1.0 = straight copy, the common path).
///
/// W-073-P3: `blend` decides how the picture meets what is beneath it
/// (parity with the export's `blend` filter). The modes we render are
/// symmetric, so top/bottom order does not matter.
#[inline]
fn put_px(dst: &mut [u8], di: usize, src: &[u8], si: usize, opacity: f64, blend: BlendMode) {
    if opacity >= 0.999 && blend.is_normal() {
        dst[di..di + 4].copy_from_slice(&src[si..si + 4]);
        return;
    }
    for c in 0..3 {
        let s = src[si + c] as f64;
        let d = dst[di + c] as f64;
        let b = blend_channel(blend, s, d);
        dst[di + c] = (b * opacity + d * (1.0 - opacity)).round() as u8;
    }
    dst[di + 3] = 255;
}

/// One channel of a blend mode: `s` = source (the clip), `d` = the
/// destination (what is beneath). Matches the ffmpeg `blend` filter
/// modes used by the export.
#[inline]
fn blend_channel(mode: BlendMode, s: f64, d: f64) -> f64 {
    match mode {
        BlendMode::Multiply => s * d / 255.0,
        BlendMode::Screen => 255.0 - (255.0 - s) * (255.0 - d) / 255.0,
        BlendMode::Add => (s + d).min(255.0),
        BlendMode::Lighten => s.max(d),
        BlendMode::Darken => s.min(d),
        // Normal / Unknown → plain source-over.
        _ => s,
    }
}

/// Source-over alpha blend of `src` (RGBA, straight alpha) onto `dst`.
/// Only the GPU-overlay path blends today; kept for a future CPU overlay
/// fallback so it is not dead code under default features.
#[cfg_attr(not(all(feature = "wgpu", feature = "glyphon")), allow(dead_code))]
fn blend_over(dst: &mut [u8], src: &[u8]) {
    for (d, s) in dst.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
        let a = s[3] as u32;
        if a == 0 {
            continue;
        }
        if a == 255 {
            d.copy_from_slice(s);
            continue;
        }
        let inv = 255 - a;
        for c in 0..3 {
            d[c] = ((s[c] as u32 * a + d[c] as u32 * inv + 127) / 255) as u8;
        }
        d[3] = 255;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{CanvasLayoutTransform, RectF};

    fn spec() -> SceneSpec {
        SceneSpec {
            canvas_w: 4,
            canvas_h: 4,
            background: "#000000".into(),
            screen_rect: (0, 0, 4, 4),
            fill_crop: false,
            camera: None,
            annotation_transform: CanvasLayoutTransform {
                capture_rect: RectF { x: 0.0, y: 0.0, w: 4.0, h: 4.0 },
                source_size: (4, 4),
                content_rect: RectF { x: 0.0, y: 0.0, w: 4.0, h: 4.0 },
                scale: 1.0,
                crop_rect: None,
            },
            annotations: None,
            captions: None,
        }
    }

    #[test]
    fn background_fills_without_inputs() {
        let c = SceneCompositor::new(spec()).unwrap();
        let mut t = FrameTarget::new(4, 4);
        c.render(None, None, &[], None, None, 0, &mut t).unwrap();
        // "#000000" bg → rgb 0 with alpha 255.
        assert!(
            t.rgba.chunks_exact(4).all(|p| p[..3] == [0, 0, 0] && p[3] == 255),
            "black bg"
        );
    }

    #[test]
    fn base_frame_blits_into_screen_rect() {
        let mut s = spec();
        s.screen_rect = (1, 1, 2, 2); // center 2x2 of 4x4
        let c = SceneCompositor::new(s).unwrap();
        // 2x2 red frame.
        let red = vec![255u8, 0, 0, 255].repeat(4);
        let mut t = FrameTarget::new(4, 4);
        c.render(Some(LayerFrame { rgba: &red, width: 2, height: 2 }), None, &[], None, None, 0, &mut t).unwrap();
        // center pixels red
        let i = (1 * 4 + 1) * 4;
        assert_eq!(&t.rgba[i..i + 4], &[255, 0, 0, 255]);
        // corner stays bg
        assert_eq!(&t.rgba[0..4], &[0, 0, 0, 255]);
    }

    /// Parity gate (E4 accept §13 / D-E4-6): the preview overlay layer
    /// must be pixel-identical to the export overlay layer for the same
    /// document_rev + output time. Both paths run the SAME
    /// `GpuOverlayCompositor` (HIGH-2 trait in the hot path) over the
    /// same `GpuOverlaySpec` inputs — this test proves it end-to-end on
    /// a real adapter: SceneCompositor output == manual blend of canvas
    /// background + export-side `render_frame` overlay.
    #[cfg(all(feature = "wgpu", feature = "glyphon"))]
    #[test]
    fn preview_overlay_matches_export_compositor_pixels() {
        use crate::captions::model::CaptionItem;
        use crate::compositor::{Compositor, FrameTarget as FT};
        use nexusvl_recorder::project::{AnnotationDocument, ProjectAnnotation, ProjectAnnotationKind};

        let ann_doc = AnnotationDocument {
            version: 1,
            items: vec![ProjectAnnotation {
                id: "a1".into(),
                kind: ProjectAnnotationKind::Box,
                start_ms: 0,
                end_ms: Some(1000),
                x: 0.0,
                y: 0.0,
                w: 0.5,
                h: 0.5,
                text: String::new(),
                color: "#FF0000".into(),
                opacity: 1.0,
                stroke_px: 2,
                font_size_px: 20,
                filled: true,
            }],
        };
        let cap_doc = crate::captions::CaptionDocument {
            version: 1,
            items: vec![CaptionItem {
                id: "c1".into(), start_ms: 0, end_ms: Some(1000),
                text: "PARITY".into(), style: None,
            ..Default::default()
            }],
            styles: Default::default(),
        };
        let transform = CanvasLayoutTransform {
            capture_rect: RectF { x: 0.0, y: 0.0, w: 100.0, h: 100.0 },
            source_size: (100, 100),
            content_rect: RectF { x: 50.0, y: 0.0, w: 100.0, h: 100.0 },
            scale: 1.0,
            crop_rect: None,
        };
        let mut s = spec();
        s.canvas_w = 200;
        s.canvas_h = 100;
        s.background = "#000000".into();
        s.screen_rect = (0, 0, 200, 100);
        s.annotation_transform = transform;
        s.annotations = Some(ann_doc.clone());
        s.captions = Some(cap_doc.clone());

        let comp = match SceneCompositor::new(s) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("SKIP parity smoke: {e}");
                return;
            }
        };
        if comp.overlays_degraded {
            eprintln!("SKIP parity smoke: no GPU adapter / features");
            return;
        }
        let mut preview_frame = FrameTarget::new(200, 100);
        comp.render(None, None, &[], None, None, 500, &mut preview_frame).unwrap();

        // Export side: identical spec → identical overlay pixels.
        let export_comp = crate::gpu::GpuOverlayCompositor::new(crate::gpu::GpuOverlaySpec {
            canvas_w: 200,
            canvas_h: 100,
            annotations: Some(ann_doc),
            annotation_transform: transform,
            captions: Some(cap_doc),
        })
        .expect("export compositor");
        let mut overlay = FT::new(200, 100);
        export_comp
            .render_frame(None, std::time::Duration::from_millis(500), &mut overlay)
            .expect("export render_frame");

        // Expected: preview == blend_over(black bg, overlay).
        let mut expected = preview_frame.rgba.clone();
        // Recompute manually: bg is opaque black → out = overlay_rgb*a/255.
        for (px, ov) in expected.chunks_exact_mut(4).zip(overlay.rgba.chunks_exact(4)) {
            let a = ov[3] as u32;
            for c in 0..3 {
                px[c] = ((ov[c] as u32 * a + 127) / 255) as u8;
            }
            px[3] = 255;
        }
        assert_eq!(
            preview_frame.rgba, expected,
            "preview overlay layer must equal export overlay layer (parity gate)"
        );
    }

    #[test]
    fn media_layers_composite_bottom_to_top() {
        // Owner priority rule: later layer entries paint over earlier.
        let c = SceneCompositor::new(spec()).unwrap();
        let red = vec![255u8, 0, 0, 255].repeat(4);
        let blue = vec![0u8, 0, 255, 255].repeat(4);
        let draw = |x, y| ClipDraw { rect: (x, y, 2, 2), crop: None, opacity: 1.0, reveal: None, ..Default::default() };
        let layers = [
            (LayerFrame { rgba: &red, width: 2, height: 2 }, draw(0, 0)),
            (LayerFrame { rgba: &blue, width: 2, height: 2 }, draw(1, 1)),
        ];
        let mut t = FrameTarget::new(4, 4);
        c.render(None, None, &layers, None, None, 0, &mut t).unwrap();
        let px = |x: usize, y: usize| {
            let i = (y * 4 + x) * 4;
            t.rgba[i..i + 4].to_vec()
        };
        assert_eq!(px(0, 0), vec![255, 0, 0, 255], "bottom layer");
        assert_eq!(px(1, 1), vec![0, 0, 255, 255], "top layer wins overlap");
        assert_eq!(px(0, 1), vec![255, 0, 0, 255], "bottom still visible");
        assert_eq!(px(3, 3), vec![0, 0, 0, 255], "outside layers = bg");
    }

    #[test]
    fn layer_opacity_and_crop_apply() {
        let c = SceneCompositor::new(spec()).unwrap();
        // 4x1 source: black | red | green | blue. Crop x=1,w=2 → red+green.
        let src = vec![
            0, 0, 0, 255, 255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255,
        ];
        let draw = ClipDraw {
            rect: (0, 0, 2, 1),
            crop: Some(CropRect { x: 1, y: 0, w: 2, h: 1 }),
            opacity: 0.5,
            reveal: None,
            ..Default::default()
        };
        let layers = [(LayerFrame { rgba: &src, width: 4, height: 1 }, draw)];
        let mut t = FrameTarget::new(4, 4);
        c.render(None, None, &layers, None, None, 0, &mut t).unwrap();
        // dst (0,0) = red@50% over black ≈ (128,0,0); (1,0) = green@50%.
        let i0 = 0;
        let i1 = 4;
        assert_eq!(t.rgba[i0], 128, "red channel blended");
        assert_eq!(t.rgba[i0 + 1], 0);
        assert_eq!(t.rgba[i1 + 1], 128, "green channel blended");
        assert_eq!(t.rgba[i1], 0, "no red leak from crop offset");
    }

    #[test]
    fn reveal_scissor_clips_layer_draw() {
        // Wipe transitions: ClipDraw.reveal restricts written pixels to
        // a canvas-space sub-rect — the mirror of export's geq mask.
        let c = SceneCompositor::new(spec()).unwrap();
        let red = vec![255u8, 0, 0, 255].repeat(16);
        let draw = ClipDraw {
            rect: (0, 0, 4, 4),
            crop: None,
            opacity: 1.0,
            // Only the left half of the 4x4 rect may draw.
            reveal: Some((0, 0, 2, 4)),
            ..Default::default()
        };
        let layers = [(LayerFrame { rgba: &red, width: 4, height: 4 }, draw)];
        let mut t = FrameTarget::new(4, 4);
        c.render(None, None, &layers, None, None, 0, &mut t).unwrap();
        let px = |x: usize, y: usize| {
            let i = (y * 4 + x) * 4;
            t.rgba[i..i + 4].to_vec()
        };
        assert_eq!(px(0, 0), vec![255, 0, 0, 255], "inside reveal draws");
        assert_eq!(px(1, 3), vec![255, 0, 0, 255], "inside reveal draws");
        assert_eq!(px(2, 0), vec![0, 0, 0, 255], "outside reveal stays bg");
        assert_eq!(px(3, 3), vec![0, 0, 0, 255], "outside reveal stays bg");
    }

    #[test]
    fn zoom_window_crops_screen_content() {
        // Position-encoded 4x4 source: r=x*60, g=y*60. Zoom 2x at center
        // shows only the center 2x2 window → canvas(0,0) gets src(1,1).
        let mut src = Vec::with_capacity(4 * 4 * 4);
        for y in 0..4u8 {
            for x in 0..4u8 {
                src.extend_from_slice(&[x * 60, y * 60, 128, 255]);
            }
        }
        let c = SceneCompositor::new(spec()).unwrap();
        let zf = crate::zoom::bounds::clamp_view(2.0, 0.5, 0.5, 1.0, 4.0);
        let mut t = FrameTarget::new(4, 4);
        c.render(
            Some(LayerFrame { rgba: &src, width: 4, height: 4 }),
            None,
            &[],
            Some(zf),
            None,
            0,
            &mut t,
        )
        .unwrap();
        // dst(0,0) ← vfit px (1,1) → src(1,1) = r60 g60.
        assert_eq!(&t.rgba[0..3], &[60, 60, 128], "zoomed corner shows center window");
        // dst(3,3) ← vfit px (2,2) → src(2,2) = r120 g120.
        let i = (3 * 4 + 3) * 4;
        assert_eq!(&t.rgba[i..i + 3], &[120, 120, 128]);
    }

    #[test]
    fn letterbox_keeps_bg_bars() {
        // 2x1 source into 4x4 canvas → pillarbox bars left/right.
        let mut s = spec();
        s.screen_rect = (0, 0, 4, 4);
        let c = SceneCompositor::new(s).unwrap();
        let green = vec![0u8, 255, 0, 255].repeat(2);
        let mut t = FrameTarget::new(4, 4);
        c.render(Some(LayerFrame { rgba: &green, width: 2, height: 1 }), None, &[], None, None, 0, &mut t).unwrap();
        // fitted: scale=min(4/2,4/1)=2 → 4x2 centered vertically → rows 1-2 all green
        let mid = (2 * 4 + 0) * 4;
        assert_eq!(&t.rgba[mid..mid + 4], &[0, 255, 0, 255]);
        let top = 0;
        assert_eq!(&t.rgba[top..top + 4], &[0, 0, 0, 255], "top bar stays bg");
    }

    // -- W-073-P3 preview parity: flips + blend ------------------------

    #[test]
    fn flip_h_mirrors_the_drawn_picture() {
        // Parity with the export's hflip: the source window is mirrored
        // inside the crop window.
        let c = SceneCompositor::new(spec()).unwrap();
        // 4x1: red | green | blue | white.
        let src = vec![
            255u8, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ];
        let draw = ClipDraw {
            rect: (0, 0, 4, 1),
            crop: None,
            opacity: 1.0,
            reveal: None,
            flip_h: true,
            flip_v: false,
            blend: BlendMode::Normal,
        };
        let layers = [(LayerFrame { rgba: &src, width: 4, height: 1 }, draw)];
        let mut t = FrameTarget::new(4, 4);
        c.render(None, None, &layers, None, None, 0, &mut t).unwrap();
        let px = |x: usize| [t.rgba[x * 4], t.rgba[x * 4 + 1], t.rgba[x * 4 + 2]];
        assert_eq!(px(0), [255, 255, 255], "mirrored first pixel");
        assert_eq!(px(1), [0, 0, 255]);
        assert_eq!(px(2), [0, 255, 0]);
        assert_eq!(px(3), [255, 0, 0]);
    }

    #[test]
    fn flip_v_mirrors_the_drawn_picture() {
        let c = SceneCompositor::new(spec()).unwrap();
        // 1x2: red on top, blue below.
        let src = vec![255u8, 0, 0, 255, 0, 0, 255, 255];
        let draw = ClipDraw {
            rect: (0, 0, 1, 2),
            crop: None,
            opacity: 1.0,
            reveal: None,
            flip_h: false,
            flip_v: true,
            blend: BlendMode::Normal,
        };
        let layers = [(LayerFrame { rgba: &src, width: 1, height: 2 }, draw)];
        let mut t = FrameTarget::new(4, 4);
        c.render(None, None, &layers, None, None, 0, &mut t).unwrap();
        // Row 0 is the canvas row 0; the 1x2 source is fitted to (0,0,1,2).
        assert_eq!(&t.rgba[0..4], &[0, 0, 255, 255], "top row is the flipped blue");
        // Canvas row 1 starts at 4 px * 4 bytes.
        assert_eq!(&t.rgba[16..20], &[255, 0, 0, 255], "second row is red");
    }

    #[test]
    fn blend_modes_composite_against_the_base() {
        // Parity with the export's blend filter: the picture meets what
        // is beneath it per channel, then alpha-composites over it.
        let c = SceneCompositor::new(spec()).unwrap();
        let base = vec![128u8, 128, 128, 255].repeat(16);
        let src = vec![128u8, 128, 128, 255].repeat(16);
        let mut t = FrameTarget::new(4, 4);
        // Multiply: 128 * 128 / 255 = 64.25 → 64.
        let draw = ClipDraw {
            rect: (0, 0, 4, 4),
            crop: None,
            opacity: 1.0,
            reveal: None,
            flip_h: false,
            flip_v: false,
            blend: BlendMode::Multiply,
        };
        let layers = [(LayerFrame { rgba: &src, width: 4, height: 4 }, draw)];
        c.render(
            Some(LayerFrame { rgba: &base, width: 4, height: 4 }),
            None,
            &layers,
            None,
            None,
            0,
            &mut t,
        )
        .unwrap();
        assert_eq!(t.rgba[0], 64, "multiply");
        // Screen: 255 - (127 * 127) / 255 = 191.75 → 192.
        let mut t2 = FrameTarget::new(4, 4);
        let draw2 = ClipDraw { blend: BlendMode::Screen, ..draw };
        let layers2 = [(LayerFrame { rgba: &src, width: 4, height: 4 }, draw2)];
        c.render(
            Some(LayerFrame { rgba: &base, width: 4, height: 4 }),
            None,
            &layers2,
            None,
            None,
            0,
            &mut t2,
        )
        .unwrap();
        assert_eq!(t2.rgba[0], 192, "screen");
        // Darken / lighten of equal values = the value itself.
        let mut t3 = FrameTarget::new(4, 4);
        let draw3 = ClipDraw { blend: BlendMode::Darken, ..draw };
        let layers3 = [(LayerFrame { rgba: &src, width: 4, height: 4 }, draw3)];
        c.render(
            Some(LayerFrame { rgba: &base, width: 4, height: 4 }),
            None,
            &layers3,
            None,
            None,
            0,
            &mut t3,
        )
        .unwrap();
        assert_eq!(t3.rgba[0], 128, "darken");
    }
}
