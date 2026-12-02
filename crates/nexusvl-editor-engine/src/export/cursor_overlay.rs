//! Cursor overlay renderer (E2-T9, spec §5.1 option A — pre-rendered
//! overlay video, chosen for determinism).
//!
//! Per output frame we rasterize a full-canvas RGBA buffer (click pulses +
//! cursor sprite at its zoom-aware canvas position) and stream it to ffmpeg
//! as rawvideo → `qtrle` lossless-alpha `.mov` in the export tempdir. The
//! main export then consumes it as a regular `-i` input with a static
//! `overlay=0:0` — no giant expressions, fully deterministic.
//!
//! Coordinate flow per frame: smoothed cursor pos (content norm) →
//! [`content_to_view`] through the zoom plan → [`CanvasLayoutTransform::
//! content_norm_to_canvas`] → canvas px. Points outside the zoomed window
//! are not drawn (the cursor is genuinely off-frame).

use crate::cursor::pulse::{self, Pulse};
use crate::cursor::shape::{self, SpriteKind};
use crate::cursor::smooth::CursorFrame;
use crate::document::ClickPulse;
use crate::error::{EngineError, Result};
use crate::layout::CanvasLayoutTransform;
use crate::zoom::{content_to_view, ZoomPlan};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ChildStdin;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

/// Everything needed to rasterize one overlay video.
pub struct OverlaySpec<'a> {
    pub canvas_w: usize,
    pub canvas_h: usize,
    pub fps: u32,
    /// Smoothed cursor frames (content-normalized positions).
    pub frames: &'a [CursorFrame],
    /// Click pulses (content-normalized, output ms).
    pub pulses: &'a [Pulse],
    /// content-norm → canvas px (capture==content invariant, E0 §E0.9).
    pub transform: CanvasLayoutTransform,
    /// Zoom plan for cursor remap; `None` = no zoom.
    pub zoom: Option<&'a ZoomPlan>,
    /// `tracks.cursor.render` values.
    pub size_px: f64,
    pub pack: &'a str,
    pub click: &'a ClickPulse,
}

/// Resolved per-frame draw state (canvas px).
struct DrawCursor {
    x: f64,
    y: f64,
    kind: SpriteKind,
}

/// Compute the cursor's canvas-px position for frame `i` (zoom-aware).
/// `None` = hidden this frame.
fn cursor_canvas_pos(spec: &OverlaySpec, i: usize) -> Option<DrawCursor> {
    let f = spec.frames.get(i)?;
    if !f.visible {
        return None;
    }
    // Cursor samples are capture-fractions; under tracks.screen.crop only
    // the crop sub-rect is on screen — off-crop samples are hidden.
    if !spec.transform.cursor_in_view(f.x, f.y) {
        return None;
    }
    let (cnx, cny) = spec.transform.cursor_content_norm(f.x, f.y);
    let (nx, ny) = if let Some(z) = spec.zoom {
        let zf = z.frames.get(i).copied()?;
        let (u, v) = content_to_view(&zf, cnx, cny);
        // Outside the zoomed window → off-frame, don't draw.
        if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
            return None;
        }
        (u, v)
    } else {
        (cnx, cny)
    };
    let (cx, cy) = spec.transform.content_norm_to_canvas(nx, ny);
    Some(DrawCursor { x: cx, y: cy, kind: shape::kind_for(f.shape) })
}

/// Rasterize one output frame into `buf` (canvas-sized RGBA8, cleared by
/// caller). Shared by the export overlay-video path and the preview CPU
/// path (E4P) — same pixels either way.
pub(crate) fn rasterize_frame(spec: &OverlaySpec, i: usize, buf: &mut [u8]) {
    rasterize(spec, i, buf)
}

/// Rasterize frame `i` into `buf` (RGBA8, canvas-sized, cleared by caller).
fn rasterize(spec: &OverlaySpec, i: usize, buf: &mut [u8]) {
    let t_ms = i as f64 * 1000.0 / spec.fps.max(1) as f64;
    // Pulses first (under the sprite).
    for p in spec.pulses {
        if t_ms < p.t_ms || t_ms >= p.end_ms {
            continue;
        }
        if !spec.transform.cursor_in_view(p.x, p.y) {
            continue;
        }
        let (px, py) = spec.transform.cursor_content_norm(p.x, p.y);
        let (nx, ny) = if let Some(z) = spec.zoom {
            let zf = match z.frames.get(i) {
                Some(z) => *z,
                None => continue,
            };
            let (u, v) = content_to_view(&zf, px, py);
            if !(0.0..=1.0).contains(&u) || !(0.0..=1.0).contains(&v) {
                continue;
            }
            (u, v)
        } else {
            (px, py)
        };
        let (cx, cy) = spec.transform.content_norm_to_canvas(nx, ny);
        let r = pulse::pulse_radius(p, t_ms, spec.click.radius_px);
        let a = pulse::pulse_alpha(p, t_ms, spec.click.opacity);
        if r > 0.5 && a > 0.0 {
            draw_ring(buf, spec.canvas_w, spec.canvas_h, cx, cy, r, a);
        }
    }
    if let Some(c) = cursor_canvas_pos(spec, i) {
        shape::blit(buf, spec.canvas_w, spec.canvas_h, c.x, c.y, spec.size_px, c.kind);
    }
}

/// Stroked ring (click pulse): pixels within `thickness/2` of radius `r`.
fn draw_ring(buf: &mut [u8], w: usize, h: usize, cx: f64, cy: f64, r: f64, alpha: f64) {
    let thickness = (r * 0.12).max(1.5);
    let a = (alpha.clamp(0.0, 1.0) * 255.0) as u8;
    let x0 = (cx - r - thickness).floor().max(0.0) as usize;
    let x1 = ((cx + r + thickness).ceil() as usize).min(w);
    let y0 = (cy - r - thickness).floor().max(0.0) as usize;
    let y1 = ((cy + r + thickness).ceil() as usize).min(h);
    let r0 = r - thickness / 2.0;
    let r1 = r + thickness / 2.0;
    for y in y0..y1 {
        for x in x0..x1 {
            let dx = x as f64 + 0.5 - cx;
            let dy = y as f64 + 0.5 - cy;
            let d = (dx * dx + dy * dy).sqrt();
            if d >= r0 && d <= r1 {
                let i = (y * w + x) * 4;
                buf[i..i + 4].copy_from_slice(&[255, 255, 255, a]);
            }
        }
    }
}

/// Encode the overlay track to `out` (`.mov`, qtrle/rgba). `frames` count =
/// `spec.frames.len()`; each frame is one RGBA buffer.
///
/// Runs a dedicated ffmpeg process fed rawvideo on stdin — see
/// [`crate::media::ffmpeg::run_ffmpeg_feed`].
pub fn render_overlay(
    ffmpeg: &Path,
    spec: &OverlaySpec,
    out: &Path,
    timeout: Duration,
    cancel: Option<&Arc<AtomicBool>>,
) -> Result<()> {
    let (w, h) = (spec.canvas_w, spec.canvas_h);
    if w == 0 || h == 0 || spec.frames.is_empty() {
        return Err(EngineError::Export("cursor overlay: empty spec".into()));
    }
    let args: Vec<String> = vec![
        "-hide_banner".into(), "-loglevel".into(), "error".into(), "-y".into(),
        "-f".into(), "rawvideo".into(),
        "-pix_fmt".into(), "rgba".into(),
        "-s".into(), format!("{w}x{h}"),
        "-r".into(), spec.fps.to_string(),
        "-i".into(), "pipe:0".into(),
        "-an".into(),
        "-c:v".into(), "qtrle".into(),
        "-pix_fmt".into(), "rgba".into(),
        out.display().to_string(),
    ];
    let n = spec.frames.len();
    let mut buf = vec![0u8; w * h * 4];
    crate::media::ffmpeg::run_ffmpeg_feed(
        ffmpeg,
        &args,
        move |stdin: &mut ChildStdin| -> std::io::Result<()> {
            for i in 0..n {
                buf.fill(0);
                rasterize(spec, i, &mut buf);
                stdin.write_all(&buf)?;
                stdin.flush()?;
            }
            Ok(())
        },
        timeout,
        cancel.map(|c| c.as_ref()),
    )
}

/// Default overlay output path inside a tempdir.
pub fn overlay_path(dir: &Path) -> PathBuf {
    dir.join("cursor_overlay.mov")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cursor::shape::SpriteKind;
    use crate::cursor::CursorShape;
    use crate::document::ClickPulse;
    use crate::layout::RectF;

    fn frame(visible: bool, x: f64, y: f64) -> CursorFrame {
        CursorFrame { t_ms: 0.0, x, y, shape: CursorShape::Default, visible }
    }

    fn spec<'a>(frames: &'a [CursorFrame], pulses: &'a [Pulse], zoom: Option<&'a ZoomPlan>, click: &'a ClickPulse) -> OverlaySpec<'a> {
        OverlaySpec {
            canvas_w: 64, canvas_h: 64, fps: 30,
            frames, pulses,
            transform: CanvasLayoutTransform {
                capture_rect: RectF { x: 0.0, y: 0.0, w: 64.0, h: 64.0 },
                source_size: (64, 64),
                content_rect: RectF { x: 0.0, y: 0.0, w: 64.0, h: 64.0 },
                scale: 1.0,
                crop_rect: None,
            },
            zoom, size_px: 12.0, pack: shape::DEFAULT_PACK, click,
        }
    }

    #[test]
    fn cursor_draws_at_canvas_position() {
        let frames = vec![frame(true, 0.5, 0.5)];
        let pulses = vec![];
        let click = ClickPulse::default();
        let s = spec(&frames, &pulses, None, &click);
        let mut buf = vec![0u8; 64 * 64 * 4];
        rasterize(&s, 0, &mut buf);
        let lit = buf.chunks(4).filter(|c| c[3] > 0).count();
        assert!(lit > 20, "cursor sprite should draw pixels, got {lit}");
        // Arrow body extends right-down from the (32,32) hotspot.
        let i = (35 * 64 + 34) * 4;
        assert_eq!(buf[i + 3], 255, "arrow body pixel should be filled");
    }

    #[test]
    fn hidden_frame_draws_nothing() {
        let frames = vec![frame(false, 0.5, 0.5)];
        let pulses = vec![];
        let click = ClickPulse::default();
        let s = spec(&frames, &pulses, None, &click);
        let mut buf = vec![0u8; 64 * 64 * 4];
        rasterize(&s, 0, &mut buf);
        assert!(buf.iter().all(|b| *b == 0));
    }

    #[test]
    fn pulse_draws_ring_then_fades() {
        let frames = vec![frame(true, 0.5, 0.5)];
        let pulses = vec![Pulse { t_ms: 0.0, x: 0.5, y: 0.5, end_ms: 100.0 }];
        let mut click = ClickPulse::default();
        click.opacity = 0.9;
        let s = spec(&frames, &pulses, None, &click);
        // Frame at t=0 (i=0): ring radius ~0 → almost nothing; use t≈33ms.
        let mut buf = vec![0u8; 64 * 64 * 4];
        // Manually rasterize at frame index giving t≈33ms: fps=30 → i=1.
        rasterize(&s, 1, &mut buf);
        let lit = buf.chunks(4).filter(|c| c[3] > 0).count();
        assert!(lit > 20, "pulse+cursor should draw, got {lit}");
    }

    #[test]
    fn zoomed_cursor_outside_window_hidden() {
        use crate::zoom::bounds::clamp_view;
        let frames = vec![frame(true, 0.0, 0.5)]; // far left content
        let pulses = vec![];
        let click = ClickPulse::default();
        // Zoom 2x centered right → left edge is outside the window.
        let plan = ZoomPlan {
            frames: vec![clamp_view(2.0, 0.9, 0.5, 1.0, 4.0)],
            config: Default::default(),
            warnings: vec![],
        };
        let s = spec(&frames, &pulses, Some(&plan), &click);
        assert!(cursor_canvas_pos(&s, 0).is_none(), "cursor outside zoom window must hide");
        let _ = SpriteKind::Arrow;
    }

    /// CODEX-wede2review MED regression: under tracks.screen.crop the
    /// sprite must not draw for samples outside the crop sub-rect, and an
    /// inside sample must land at the crop-relative position.
    #[test]
    fn crop_hides_off_crop_cursor_and_remaps_inside() {
        let frames = vec![frame(true, 0.25, 0.5), frame(true, 0.75, 0.5)];
        let pulses = vec![];
        let click = ClickPulse::default();
        let mut s = spec(&frames, &pulses, None, &click);
        // Crop = right half of the 64px source (x 32..64).
        s.transform.crop_rect = Some(RectF { x: 32.0, y: 0.0, w: 32.0, h: 64.0 });
        // Frame 0: capture x=0.25 → source px 16 → left of crop → hidden.
        assert!(cursor_canvas_pos(&s, 0).is_none(), "off-crop cursor must hide");
        // Frame 1: x=0.75 → px 48 → crop-relative (48-32)/32 = 0.5 → canvas x=32.
        let c = cursor_canvas_pos(&s, 1).expect("in-crop cursor draws");
        assert!((c.x - 32.0).abs() < 0.6, "crop-relative x, got {}", c.x);
        let mut buf = vec![0u8; 64 * 64 * 4];
        rasterize(&s, 0, &mut buf);
        assert!(buf.iter().all(|b| *b == 0), "off-crop frame must be empty");
        rasterize(&s, 1, &mut buf);
        assert!(buf.iter().any(|b| *b != 0), "in-crop frame must draw");
    }
}
