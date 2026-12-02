//! Camera PiP layout presets (E1-T5 support).
//!
//! Maps [`CameraLayout`] + canvas/camera pixel sizes to an ffmpeg `overlay`
//! x/y expression pair. Camera is scaled to a fixed fraction of canvas width
//! (PiP convention, ~1/4) preserving aspect via `scale=w=-2:h=` computed by
//! the caller — this module only decides the *position* and target width.

use crate::document::CameraLayout;

/// PiP width as a fraction of canvas width.
pub const CAMERA_PIP_WIDTH_RATIO: f64 = 0.25;
/// Margin from canvas edges, px.
pub const CAMERA_MARGIN: i64 = 24;

/// Overlay anchor position (top-left x,y in canvas px) for `layout`.
/// Caller computes camera w/h after scaling; pass them in to get exact coords.
pub fn overlay_origin(layout: CameraLayout, canvas_w: u32, canvas_h: u32, cam_w: u32, cam_h: u32) -> (i64, i64) {
    let (cw, ch) = (canvas_w as i64, canvas_h as i64);
    let (w, h) = (cam_w as i64, cam_h as i64);
    let m = CAMERA_MARGIN;
    match layout {
        CameraLayout::BottomRight => (cw - w - m, ch - h - m),
        CameraLayout::BottomLeft => (m, ch - h - m),
        CameraLayout::TopRight => (cw - w - m, m),
        CameraLayout::TopLeft => (m, m),
    }
}

/// Target PiP width in px for a canvas (height derived from camera aspect).
pub fn pip_width(canvas_w: u32) -> u32 {
    ((canvas_w as f64 * CAMERA_PIP_WIDTH_RATIO).round() as u32).max(2)
}

// ---------------------------------------------------------------------------
// CanvasLayoutTransform (CODEX-wedreview HIGH-3, E0 §E0.9)
// ---------------------------------------------------------------------------

/// Pixel rectangle in f64 (canvas px or physical capture px).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RectF {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// The single coordinate bridge between the three spaces (E0 §E0.9):
///
/// 1. **source (capture) space** — `capture_rect` in physical px; `cursor.json`
///    samples are normalized 0..1 inside it;
/// 2. **screen-content space** — 0..1 across `content_rect`, the rect where
///    the screen image is drawn on the canvas (after template/pad/crop);
/// 3. **output-canvas space** — 0..1 across the whole canvas incl. letterbox.
///
/// Ownership (E0 §E0.9 table): cursor samples → capture space
/// (`cursor_norm_to_canvas`); zoom centers/keyframes + annotations →
/// screen-content space (`content_norm_to_canvas`); captions + camera slot →
/// output-canvas space. Cursor `sizePx`/pulse radius are canvas px.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CanvasLayoutTransform {
    /// Recorded area in physical capture px (what cursor.json is normalized to).
    pub capture_rect: RectF,
    /// `screen.mp4` pixel size the content rect was fitted from.
    pub source_size: (u32, u32),
    /// Where the screen content is drawn on the canvas (canvas px).
    pub content_rect: RectF,
    /// `content_rect.w / visible source width` — px-per-source-px scale.
    pub scale: f64,
    /// Editor crop (`tracks.screen.crop`) in source px — `None` = full
    /// frame. Only affects cursor mapping: samples outside the crop are
    /// off-frame (CODEX-wede2review MED).
    pub crop_rect: Option<RectF>,
}

impl CanvasLayoutTransform {
    /// Fit `src_w × src_h` into the canvas preserving aspect (letterbox);
    /// `capture_rect` defaults to the full source frame. Degenerate inputs
    /// collapse to 1×1 rather than dividing by zero.
    pub fn fit(canvas_w: u32, canvas_h: u32, src_w: u32, src_h: u32) -> Self {
        let (cw, ch) = (canvas_w.max(1) as f64, canvas_h.max(1) as f64);
        let (sw, sh) = (src_w.max(1) as f64, src_h.max(1) as f64);
        let scale = (cw / sw).min(ch / sh);
        let w = sw * scale;
        let h = sh * scale;
        CanvasLayoutTransform {
            capture_rect: RectF { x: 0.0, y: 0.0, w: sw, h: sh },
            source_size: (src_w.max(1), src_h.max(1)),
            content_rect: RectF { x: (cw - w) / 2.0, y: (ch - h) / 2.0, w, h },
            scale,
            crop_rect: None,
        }
    }

    /// Explicit construction (E5 layout templates / custom placements):
    /// caller supplies content_rect + capture_rect (crop-aware).
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        capture_rect: RectF,
        source_size: (u32, u32),
        content_rect: RectF,
    ) -> Self {
        let sw = source_size.0.max(1) as f64;
        CanvasLayoutTransform {
            capture_rect,
            source_size,
            content_rect,
            scale: content_rect.w / sw,
            crop_rect: None,
        }
    }

    /// Attach the editor crop rect (source px) for cursor mapping.
    pub fn with_crop(mut self, crop: Option<RectF>) -> Self {
        self.crop_rect = crop;
        self
    }

    /// cursor.json normalized coords (0..1 inside `capture_rect`) → canvas px.
    /// The captured region maps onto the drawn content — the cursor stays
    /// glued to the picture under letterbox. With `tracks.screen.crop` the
    /// sample is first renormalized into the crop sub-rect (source px);
    /// points outside the crop land outside `content_rect` — callers should
    /// gate on [`Self::cursor_in_view`] (CODEX-wede2review MED).
    pub fn cursor_norm_to_canvas(&self, nx: f64, ny: f64) -> (f64, f64) {
        let (cx, cy) = self.cursor_content_norm(nx, ny);
        self.content_norm_to_canvas(cx, cy)
    }

    /// Cursor sample (capture fraction) → screen-content normalized coords.
    /// Without a crop this is the identity (capture fraction == content
    /// fraction); with `tracks.screen.crop` the sample is renormalized into
    /// the crop sub-rect and may land outside 0..1 — see
    /// [`Self::cursor_in_view`].
    pub fn cursor_content_norm(&self, nx: f64, ny: f64) -> (f64, f64) {
        match self.crop_rect {
            Some(c) if c.w > 0.0 && c.h > 0.0 => {
                let (sw, sh) = (
                    self.source_size.0.max(1) as f64,
                    self.source_size.1.max(1) as f64,
                );
                ((nx * sw - c.x) / c.w, (ny * sh - c.y) / c.h)
            }
            _ => (nx, ny),
        }
    }

    /// True when the cursor sample lands inside the visible (cropped)
    /// content — crop-relative coords within 0..=1. Always true without crop.
    pub fn cursor_in_view(&self, nx: f64, ny: f64) -> bool {
        match self.crop_rect {
            Some(c) if c.w > 0.0 && c.h > 0.0 => {
                let (cx, cy) = self.cursor_content_norm(nx, ny);
                (0.0..=1.0).contains(&cx) && (0.0..=1.0).contains(&cy)
            }
            _ => true,
        }
    }

    /// Screen-content normalized coords (0..1 of `content_rect`) → canvas px.
    /// Values outside 0..1 extrapolate; callers clamp.
    pub fn content_norm_to_canvas(&self, nx: f64, ny: f64) -> (f64, f64) {
        (
            self.content_rect.x + nx * self.content_rect.w,
            self.content_rect.y + ny * self.content_rect.h,
        )
    }

    /// Source-frame px → canvas px (zoom keyframes live in source space).
    pub fn source_px_to_canvas(&self, sx: f64, sy: f64) -> (f64, f64) {
        let (sw, sh) = (self.source_size.0.max(1) as f64, self.source_size.1.max(1) as f64);
        self.content_norm_to_canvas(sx / sw, sy / sh)
    }

    /// Canvas px → screen-content normalized coords; `None` outside
    /// `content_rect` (letterbox/background — hit-testing, UI picking).
    pub fn canvas_to_content_norm(&self, cx: f64, cy: f64) -> Option<(f64, f64)> {
        let r = self.content_rect;
        if cx < r.x || cy < r.y || cx > r.x + r.w || cy > r.y + r.h {
            return None;
        }
        Some((
            (cx - r.x) / r.w.max(f64::EPSILON),
            (cy - r.y) / r.h.max(f64::EPSILON),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_respect_margin() {
        assert_eq!(overlay_origin(CameraLayout::BottomRight, 1920, 1080, 480, 270), (1416, 786));
        assert_eq!(overlay_origin(CameraLayout::BottomLeft, 1920, 1080, 480, 270), (24, 786));
        assert_eq!(overlay_origin(CameraLayout::TopRight, 1920, 1080, 480, 270), (1416, 24));
        assert_eq!(overlay_origin(CameraLayout::TopLeft, 1920, 1080, 480, 270), (24, 24));
    }

    #[test]
    fn pip_width_scales_with_canvas() {
        assert_eq!(pip_width(1920), 480);
        assert_eq!(pip_width(640), 160);
    }

    #[test]
    fn fit_letterboxes_16x9_into_1x1() {
        // 640x360 into 1080x1080 canvas → pillarboxed content 1080x607.5.
        let t = CanvasLayoutTransform::fit(1080, 1080, 640, 360);
        assert!((t.content_rect.w - 1080.0).abs() < 0.01);
        assert!((t.content_rect.h - 607.5).abs() < 0.01);
        assert!((t.content_rect.y - (1080.0 - 607.5) / 2.0).abs() < 0.01);
        assert_eq!(t.scale, 1080.0 / 640.0);
    }

    #[test]
    fn content_norm_maps_to_canvas_px() {
        let t = CanvasLayoutTransform::fit(1920, 1080, 1920, 1080);
        // Full-frame fit: content == canvas.
        assert_eq!(t.content_norm_to_canvas(0.0, 0.0), (0.0, 0.0));
        assert_eq!(t.content_norm_to_canvas(1.0, 1.0), (1920.0, 1080.0));
        assert_eq!(t.content_norm_to_canvas(0.5, 0.5), (960.0, 540.0));
        // cursor and content spaces coincide when capture == source == canvas.
        assert_eq!(t.cursor_norm_to_canvas(0.5, 0.5), (960.0, 540.0));
    }

    #[test]
    fn cursor_stays_on_content_under_letterbox() {
        // 4:3 source in 16:9 canvas → content is horizontally letterboxed.
        let t = CanvasLayoutTransform::fit(1920, 1080, 1440, 1080);
        // content: 1920x1440? no — fit min(1920/1440, 1080/1080)=1.0 → 1440x1080 centered.
        assert!((t.content_rect.w - 1440.0).abs() < 0.01);
        assert!((t.content_rect.x - 240.0).abs() < 0.01);
        // cursor at content center → canvas center-x = 240+720=960.
        assert_eq!(t.cursor_norm_to_canvas(0.5, 0.5), (960.0, 540.0));
        // content corner → x=240 (inside content, not canvas edge).
        assert_eq!(t.content_norm_to_canvas(0.0, 0.0).0, 240.0);
    }

    #[test]
    fn canvas_to_content_norm_roundtrip_and_miss() {
        let t = CanvasLayoutTransform::fit(1920, 1080, 1440, 1080);
        let (nx, ny) = t.canvas_to_content_norm(960.0, 540.0).unwrap();
        assert!((nx - 0.5).abs() < 1e-9 && (ny - 0.5).abs() < 1e-9);
        // Letterbox area (x<240) → None.
        assert!(t.canvas_to_content_norm(100.0, 540.0).is_none());
        // source px → canvas.
        let (cx, cy) = t.source_px_to_canvas(720.0, 540.0);
        assert!((cx - 960.0).abs() < 0.01 && (cy - 540.0).abs() < 0.01);
    }

    #[test]
    fn degenerate_inputs_do_not_panic() {
        let t = CanvasLayoutTransform::fit(0, 0, 0, 0);
        assert!(t.content_rect.w >= 0.0);
        let _ = t.content_norm_to_canvas(0.5, 0.5);
    }

    #[test]
    fn crop_renormalizes_cursor_and_hides_off_crop() {
        // 1000x500 source, editor crop = right half (x 500..1000).
        // Canvas 1000x500, content fills it 1:1.
        let t = CanvasLayoutTransform::fit(1000, 500, 1000, 500)
            .with_crop(Some(RectF { x: 500.0, y: 0.0, w: 500.0, h: 500.0 }));
        // Capture fraction 0.75,0.5 = source px (750,250) → inside crop,
        // crop-relative (0.5,0.5) → canvas center of cropped content.
        assert!(t.cursor_in_view(0.75, 0.5));
        let (cx, cy) = t.cursor_norm_to_canvas(0.75, 0.5);
        // content_norm_to_canvas(0.5,0.5) with full-frame content_rect → center.
        assert!((cx - 500.0).abs() < 0.01 && (cy - 250.0).abs() < 0.01);
        // Crop left edge maps to content x=0 → canvas x=0.
        let (ex, _) = t.cursor_norm_to_canvas(0.5, 0.5);
        assert!(ex.abs() < 0.01, "crop left edge → content 0, got {ex}");
        // Off-crop samples (left half) → hidden.
        assert!(!t.cursor_in_view(0.25, 0.5));
        assert!(!t.cursor_in_view(0.75, -0.1));
        // No crop → identity, always in view.
        let t2 = CanvasLayoutTransform::fit(1000, 500, 1000, 500);
        assert!(t2.cursor_in_view(0.1, 0.9));
        assert_eq!(t2.cursor_content_norm(0.3, 0.4), (0.3, 0.4));
    }
}
