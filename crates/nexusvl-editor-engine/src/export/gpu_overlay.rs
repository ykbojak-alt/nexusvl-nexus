//! GPU overlay track renderer (E3-B): annotations + captions → wgpu/glyphon
//! → RGBA frames → `qtrle` `.mov` intermediate → ffmpeg `overlay` input.
//!
//! Two layers:
//! - [`frame_prims`] — pure CPU mapping of *remapped* annotation/caption
//!   documents to [`GpuPrim`]s at output time `t_ms`. Always compiled,
//!   unit-tested without GPU deps. Coordinate contracts (ARCH delta
//!   D-E3B-3): annotations are normalized 0..1 in **screen-content** space
//!   → [`annotations::layout::rect_to_canvas`] through
//!   [`CanvasLayoutTransform`]; captions live in **output-canvas** space
//!   (`bottomMarginPct`/`maxWidthPct`), same math as `ass_write::to_ass`.
//! - [`render_overlay`] — feature-gated (`wgpu`+`glyphon`) frame loop that
//!   feeds rawvideo RGBA to ffmpeg exactly like `cursor_overlay`.

use crate::error::{EngineError, Result};
use crate::gpu::shapes::{parse_color, GpuPrim, TextAnchor, TextRequest};
use crate::layout::CanvasLayoutTransform;
use nexusvl_recorder::project::{AnnotationDocument, ProjectAnnotation, ProjectAnnotationKind};
use std::path::Path;
use std::time::Duration;

/// Everything needed to build one frame's prims.
pub struct OverlayInput<'a> {
    pub canvas_w: u32,
    pub canvas_h: u32,
    /// Remapped annotation doc (output timeline) — `None` skips the track.
    pub annotations: Option<&'a AnnotationDocument>,
    /// content-norm → canvas px for annotation rects.
    pub annotation_transform: CanvasLayoutTransform,
    /// Remapped caption doc (output timeline).
    pub captions: Option<&'a CaptionDocument>,
}

use crate::captions::CaptionDocument;

fn active(start: i64, end: Option<i64>, t: i64) -> bool {
    start <= t && t < end.unwrap_or(i64::MAX)
}

/// Annotation item → prims in canvas px (called only when active).
fn annotation_prims(a: &ProjectAnnotation, t: &CanvasLayoutTransform, cw: u32, ch: u32) -> Vec<GpuPrim> {
    let r = crate::annotations::layout::rect_to_canvas(a, t);
    let c = parse_color(&a.color, a.opacity);
    match a.kind {
        ProjectAnnotationKind::Text => {
            if a.text.trim().is_empty() {
                return Vec::new();
            }
            let size = if a.font_size_px == 0 { 32 } else { a.font_size_px };
            let max_w = if r.w > 1.0 { r.w } else { cw as f64 - r.x };
            let max_h = if r.h > 1.0 { r.h * 4.0 } else { ch as f64 - r.y };
            vec![GpuPrim::Text(TextRequest {
                x: r.x,
                y: r.y,
                max_w: max_w.max(8.0),
                max_h: max_h.max(size as f64 * 1.3),
                text: a.text.clone(),
                size_px: size as f64,
                c,
                bold: false,
                italic: false,
                font_family: None,
                anchor: TextAnchor::TopLeft,
            })]
        }
        ProjectAnnotationKind::Box => {
            if a.filled {
                // ASS parity: filled box = ~35% opacity fill + edge.
                let mut fill = c;
                fill.a *= 0.35;
                vec![
                    GpuPrim::FilledRect { x: r.x, y: r.y, w: r.w, h: r.h, c: fill },
                    GpuPrim::RectOutline {
                        x: r.x, y: r.y, w: r.w, h: r.h, c,
                        stroke_px: a.stroke_px.max(1) as f64,
                    },
                ]
            } else {
                vec![GpuPrim::RectOutline {
                    x: r.x, y: r.y, w: r.w, h: r.h, c,
                    stroke_px: a.stroke_px.max(1) as f64,
                }]
            }
        }
        ProjectAnnotationKind::Highlight => {
            // Marker semantics: translucent fill (ASS can't express this —
            // GPU path renders it where ASS counts it skipped).
            let mut hc = c;
            hc.a *= 0.4;
            vec![GpuPrim::FilledRect { x: r.x, y: r.y, w: r.w, h: r.h, c: hc }]
        }
        ProjectAnnotationKind::Arrow => {
            // Diagonal of the content-space rect, canvas px.
            vec![GpuPrim::Arrow {
                x0: r.x,
                y0: r.y,
                x1: r.x + r.w,
                y1: r.y + r.h,
                c,
                width_px: a.stroke_px.max(2) as f64,
            }]
        }
    }
}

/// Caption item → text prim in output-canvas space (bottom-center).
/// Items carrying placement fields (text clips) anchor at `x/y` canvas
/// px with ASS `\an` semantics — the GPU mirror of `ass_write`'s
/// `\an`+`\pos` override tags.
fn caption_prims(doc: &CaptionDocument, item: &crate::captions::CaptionItem, cw: u32, ch: u32, t_ms: i64) -> Option<GpuPrim> {
    let style = doc.style_for(item);
    if item.text.trim().is_empty() {
        return None;
    }
    // Same scaling as ass_write::to_ass (1080p reference height).
    let fs = ((style.font_size_px.max(8) as f64) * ch as f64 / 1080.0).round().max(8.0);
    let max_w = (cw as f64 * style.max_width_pct.clamp(10.0, 100.0) / 100.0).max(8.0);
    let placed = item.align.is_some() || item.x.is_some() || item.y.is_some();
    let (x, y, anchor) = if placed {
        (
            item.x.unwrap_or(cw as i64 / 2) as f64,
            item.y.unwrap_or(ch as i64 / 2) as f64,
            TextAnchor::AssAnchor { align: item.align.unwrap_or(5) },
        )
    } else {
        let margin = ch as f64 * style.bottom_margin_pct.clamp(0.0, 50.0) / 100.0;
        (
            (cw as f64 - max_w) / 2.0,
            margin,
            TextAnchor::BottomCenter,
        )
    };
    // Linear fade envelope — the GPU mirror of ass_write's `\fad`.
    let mut alpha = item.opacity.unwrap_or(1.0).clamp(0.0, 1.0);
    let fi = item.fade_in_ms.max(0);
    if fi > 0 {
        alpha *= ((t_ms - item.start_ms) as f64 / fi as f64).clamp(0.0, 1.0);
    }
    let fo = item.fade_out_ms.max(0);
    if fo > 0 {
        if let Some(end) = item.end_ms {
            alpha *= ((end - t_ms) as f64 / fo as f64).clamp(0.0, 1.0);
        }
    }
    Some(GpuPrim::Text(TextRequest {
        x,
        y,
        max_w,
        max_h: ch as f64,
        text: item.text.clone(),
        size_px: fs,
        c: parse_color(&style.color, alpha),
        bold: style.bold,
        italic: style.italic,
        font_family: style.font_family.clone(),
        anchor,
    }))
}

/// Build all prims visible at output time `t_ms` (annotations first —
/// captions draw on top, matching the ASS chain order).
pub fn frame_prims(input: &OverlayInput<'_>, t_ms: i64) -> Vec<GpuPrim> {
    let mut out = Vec::new();
    if let Some(doc) = input.annotations {
        for a in &doc.items {
            if active(a.start_ms, a.end_ms, t_ms) {
                out.extend(annotation_prims(a, &input.annotation_transform, input.canvas_w, input.canvas_h));
            }
        }
    }
    if let Some(doc) = input.captions {
        for item in &doc.items {
            if active(item.start_ms, item.end_ms, t_ms) {
                if let Some(p) = caption_prims(doc, item, input.canvas_w, input.canvas_h, t_ms) {
                    out.push(p);
                }
            }
        }
    }
    out
}

/// Whether the GPU path can run in this build (features compiled).
pub fn compiled() -> bool {
    cfg!(all(feature = "wgpu", feature = "glyphon"))
}

/// Probe adapter availability — only meaningful when compiled. Result is
/// cached per process: adapter presence doesn't change mid-session and
/// validate+export would otherwise probe twice.
pub fn available() -> bool {
    #[cfg(all(feature = "wgpu", feature = "glyphon"))]
    {
        static AVAILABLE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *AVAILABLE.get_or_init(crate::gpu::probe)
    }
    #[cfg(not(all(feature = "wgpu", feature = "glyphon")))]
    {
        false
    }
}

/// Render `frames` overlay frames to `out` (`.mov`, qtrle/rgba) — same
/// intermediate contract as `cursor_overlay::render_overlay`.
#[cfg(all(feature = "wgpu", feature = "glyphon"))]
pub fn render_overlay(
    ffmpeg: &Path,
    input: &OverlayInput<'_>,
    frames: usize,
    fps: u32,
    out: &Path,
    timeout: Duration,
    cancel: Option<&std::sync::Arc<std::sync::atomic::AtomicBool>>,
) -> Result<()> {
    use crate::compositor::Compositor as _;
    use std::io::Write;
    use std::process::ChildStdin;

    let (w, h) = (input.canvas_w as usize, input.canvas_h as usize);
    if w == 0 || h == 0 || frames == 0 {
        return Err(EngineError::Export("gpu overlay: empty spec".into()));
    }
    // E4-N1: the export hot path renders through the SAME HIGH-2
    // `Compositor` trait object the preview session uses
    // (`preview::SceneCompositor` holds a `GpuOverlayCompositor`). The
    // identity check below pins the contract: this path must stay on
    // `GpuCompositor` — if it ever diverges, parity vs preview breaks.
    let spec = crate::gpu::GpuOverlaySpec {
        canvas_w: input.canvas_w,
        canvas_h: input.canvas_h,
        annotations: input.annotations.cloned(),
        annotation_transform: input.annotation_transform,
        captions: input.captions.cloned(),
    };
    let concrete = crate::gpu::GpuOverlayCompositor::new(spec)?;
    if concrete.backend() != crate::compositor::RendererBackend::GpuCompositor {
        return Err(EngineError::Export(
            "gpu overlay: compositor backend identity check failed".into(),
        ));
    }
    if !concrete.text_enabled() {
        return Err(EngineError::Export(
            "gpu overlay: glyphon text stack unavailable".into(),
        ));
    }
    let compositor: Box<dyn crate::compositor::Compositor> = Box::new(concrete);
    let args: Vec<String> = vec![
        "-hide_banner".into(), "-loglevel".into(), "error".into(), "-y".into(),
        "-f".into(), "rawvideo".into(),
        "-pix_fmt".into(), "rgba".into(),
        "-s".into(), format!("{w}x{h}"),
        "-r".into(), fps.max(1).to_string(),
        "-i".into(), "pipe:0".into(),
        "-an".into(),
        "-c:v".into(), "qtrle".into(),
        "-pix_fmt".into(), "rgba".into(),
        out.display().to_string(),
    ];
    let mut compositor_owned = Some(compositor);
    crate::media::ffmpeg::run_ffmpeg_feed(
        ffmpeg,
        &args,
        move |stdin: &mut ChildStdin| -> std::io::Result<()> {
            let compositor = compositor_owned.as_mut().unwrap();
            let mut target = crate::compositor::FrameTarget::new(w as u32, h as u32);
            for i in 0..frames {
                let t_ms = (i as f64 * 1000.0 / fps.max(1) as f64) as i64;
                compositor
                    .render_frame(
                        None,
                        Duration::from_millis(t_ms.max(0) as u64),
                        &mut target,
                    )
                    .map_err(|e| {
                        std::io::Error::new(std::io::ErrorKind::Other, e.to_string())
                    })?;
                stdin.write_all(&target.rgba)?;
                stdin.flush()?;
            }
            Ok(())
        },
        timeout,
        cancel.map(|c| c.as_ref()),
    )
}

/// Non-feature stub — export falls back to ASS with a recorded reason.
#[cfg(not(all(feature = "wgpu", feature = "glyphon")))]
pub fn render_overlay(
    _ffmpeg: &Path,
    _input: &OverlayInput<'_>,
    _frames: usize,
    _fps: u32,
    _out: &Path,
    _timeout: Duration,
    _cancel: Option<&std::sync::Arc<std::sync::atomic::AtomicBool>>,
) -> Result<()> {
    Err(EngineError::Unsupported(
        "gpu overlay requires features wgpu+glyphon (not compiled)".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::captions::model::CaptionItem;
    use crate::layout::RectF;
    use nexusvl_recorder::project::ProjectAnnotation;

    fn transform() -> CanvasLayoutTransform {
        // Canvas 200x100, content 100x100 letterboxed → x offset 50.
        CanvasLayoutTransform {
            capture_rect: RectF { x: 0.0, y: 0.0, w: 100.0, h: 100.0 },
            source_size: (100, 100),
            content_rect: RectF { x: 50.0, y: 0.0, w: 100.0, h: 100.0 },
            scale: 1.0,
            crop_rect: None,
        }
    }

    fn ann(kind: ProjectAnnotationKind) -> ProjectAnnotation {
        ProjectAnnotation {
            id: "a1".into(),
            kind,
            start_ms: 0,
            end_ms: Some(1000),
            x: 0.0,
            y: 0.0,
            w: 0.5,
            h: 0.5,
            text: "hi".into(),
            color: "#FF0000".into(),
            opacity: 1.0,
            stroke_px: 2,
            font_size_px: 20,
            filled: false,
        }
    }

    #[test]
    fn annotation_rect_maps_into_letterboxed_content() {
        // content norm (0,0)..(0.5,0.5) → canvas (50,0)..(100,50).
        let doc = AnnotationDocument { version: 1, items: vec![ann(ProjectAnnotationKind::Box)] };
        let input = OverlayInput {
            canvas_w: 200, canvas_h: 100,
            annotations: Some(&doc),
            annotation_transform: transform(),
            captions: None,
        };
        let prims = frame_prims(&input, 500);
        match &prims[0] {
            GpuPrim::RectOutline { x, y, w, h, .. } => {
                assert!((x - 50.0).abs() < 0.01 && (y - 0.0).abs() < 0.01);
                assert!((w - 50.0).abs() < 0.01 && (h - 50.0).abs() < 0.01);
            }
            other => panic!("expected outline, got {other:?}"),
        }
    }

    #[test]
    fn annotation_inactive_outside_window() {
        let doc = AnnotationDocument { version: 1, items: vec![ann(ProjectAnnotationKind::Box)] };
        let input = OverlayInput {
            canvas_w: 200, canvas_h: 100,
            annotations: Some(&doc),
            annotation_transform: transform(),
            captions: None,
        };
        assert!(frame_prims(&input, 1500).is_empty());
    }

    #[test]
    fn caption_bottom_center_canvas_space() {
        let doc = CaptionDocument {
            version: 1,
            items: vec![CaptionItem {
                id: "c1".into(), start_ms: 0, end_ms: Some(1000),
                text: "hello".into(), style: None,
            ..Default::default()
            }],
            styles: Default::default(),
        };
        let input = OverlayInput {
            canvas_w: 200, canvas_h: 100,
            annotations: None,
            annotation_transform: transform(),
            captions: Some(&doc),
        };
        let prims = frame_prims(&input, 500);
        match &prims[0] {
            GpuPrim::Text(t) => {
                assert_eq!(t.anchor, TextAnchor::BottomCenter);
                // max_w = 90% of 200 = 180; x centers the box: (200-180)/2=10.
                assert!((t.x - 10.0).abs() < 0.01);
                assert!((t.max_w - 180.0).abs() < 0.01);
                // bottom margin 8% of 100 = 8px above bottom.
                assert!((t.y - 8.0).abs() < 0.01);
            }
            other => panic!("expected text, got {other:?}"),
        }
    }

    #[test]
    fn caption_fade_envelope_scales_alpha() {
        let doc = CaptionDocument {
            version: 1,
            items: vec![CaptionItem {
                id: "c1".into(), start_ms: 0, end_ms: Some(1000),
                text: "fade".into(), style: None,
                fade_in_ms: 500, fade_out_ms: 500,
            ..Default::default()
            }],
            styles: Default::default(),
        };
        let input = OverlayInput {
            canvas_w: 200, canvas_h: 100,
            annotations: None,
            annotation_transform: transform(),
            captions: Some(&doc),
        };
        let alpha_at = |t: i64| match &frame_prims(&input, t)[0] {
            GpuPrim::Text(p) => p.c.a,
            other => panic!("expected text, got {other:?}"),
        };
        assert!((alpha_at(250) - 0.5).abs() < 0.01);
        assert!((alpha_at(500) - 1.0).abs() < 0.01);
        assert!((alpha_at(750) - 0.5).abs() < 0.01);
        assert!(alpha_at(0) < 0.01);
    }

    #[test]
    fn highlight_and_arrow_kinds_supported() {
        let mut h = ann(ProjectAnnotationKind::Highlight);
        h.id = "h".into();
        let mut ar = ann(ProjectAnnotationKind::Arrow);
        ar.id = "ar".into();
        let doc = AnnotationDocument { version: 1, items: vec![h, ar] };
        let input = OverlayInput {
            canvas_w: 200, canvas_h: 100,
            annotations: Some(&doc),
            annotation_transform: transform(),
            captions: None,
        };
        let prims = frame_prims(&input, 500);
        assert!(matches!(prims[0], GpuPrim::FilledRect { .. }));
        assert!(matches!(prims[1], GpuPrim::Arrow { .. }));
    }

    /// GPU-gated pixel smoke (ARCH-wede3baccept §9): proves shape + text
    /// prims actually rasterize on a real adapter. Capability-skips with a
    /// printed reason when no GPU/adapter/fonts are available.
    #[cfg(all(feature = "wgpu", feature = "glyphon"))]
    #[test]
    fn gpu_render_produces_annotation_and_caption_pixels() {
        let mut gpu = match crate::gpu::GpuOverlay::new(200, 100) {
            Ok(g) => g,
            Err(e) => {
                eprintln!("SKIP gpu smoke: {e}");
                return;
            }
        };
        if !gpu.text_enabled() {
            eprintln!("SKIP gpu smoke: glyphon text stack unavailable");
            return;
        }
        let mut box_ann = ann(ProjectAnnotationKind::Box);
        box_ann.filled = true;
        let ann_doc = AnnotationDocument { version: 1, items: vec![box_ann] };
        let cap_doc = CaptionDocument {
            version: 1,
            items: vec![CaptionItem {
                id: "c1".into(), start_ms: 0, end_ms: Some(1000),
                text: "GPU".into(), style: None,
            ..Default::default()
            }],
            styles: Default::default(),
        };
        let input = OverlayInput {
            canvas_w: 200, canvas_h: 100,
            annotations: Some(&ann_doc),
            annotation_transform: transform(),
            captions: Some(&cap_doc),
        };
        let prims = frame_prims(&input, 500);
        assert!(!prims.is_empty());
        let rgba = gpu.render(&prims).expect("gpu render");
        assert_eq!(rgba.len(), 200 * 100 * 4);
        // Filled box covers canvas (50,0)..(100,50) → center px gets the
        // ASS-parity 35% fill (alpha ≈ 89).
        let bi = (25 * 200 + 75) * 4;
        assert!(rgba[bi + 3] > 50, "box pixel alpha, got {:?}", &rgba[bi..bi + 4]);
        // Caption text near bottom-center — scan the bottom 20% band for
        // any non-transparent pixel (glyph coverage is font-dependent).
        let band = (80 * 200 * 4)..(100 * 200 * 4);
        let lit = rgba[band].chunks(4).filter(|c| c[3] > 30).count();
        assert!(lit > 0, "caption band should contain glyph pixels");
    }

    /// Same smoke through the [`crate::gpu::GpuOverlayCompositor`] trait —
    /// proves the HIGH-2 Compositor contract end-to-end.
    #[cfg(all(feature = "wgpu", feature = "glyphon"))]
    #[test]
    fn gpu_compositor_trait_renders_frame() {
        use crate::compositor::{Compositor, FrameTarget};
        let box_ann = ann(ProjectAnnotationKind::Box);
        let ann_doc = AnnotationDocument { version: 1, items: vec![box_ann] };
        let spec = crate::gpu::GpuOverlaySpec {
            canvas_w: 200,
            canvas_h: 100,
            annotations: Some(ann_doc),
            annotation_transform: transform(),
            captions: None,
        };
        let comp = match crate::gpu::GpuOverlayCompositor::new(spec) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("SKIP gpu compositor smoke: {e}");
                return;
            }
        };
        assert_eq!(comp.backend(), crate::compositor::RendererBackend::GpuCompositor);
        let mut target = FrameTarget::new(200, 100);
        comp.render_frame(None, std::time::Duration::from_millis(500), &mut target)
            .expect("render_frame");
        let lit = target.rgba.chunks(4).filter(|c| c[3] > 30).count();
        assert!(lit > 100, "compositor frame should contain box pixels, got {lit}");
    }
}
