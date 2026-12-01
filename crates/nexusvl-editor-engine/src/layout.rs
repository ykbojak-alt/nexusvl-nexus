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
// CanvasLayoutTransform (CODEX-wedreview HIGH-3)
// ---------------------------------------------------------------------------

/// Maps normalized source-content coordinates (0..1 across the fitted
/// screen image) to canvas pixels — the single coordinate bridge every
/// overlay uses:
///
/// - **cursor samples** are authored in *source capture* space; after
///   screen crop/transform they become normalized content coords, then
///   pass through this transform to land on the canvas;
/// - **annotations/captions** are authored in *canvas* space (post-layout)
///   per E3 — [`CanvasLayoutTransform::from_canvas`] inverts when needed;
/// - **zoom (E2)** pans/zooms inside the screen rect — keyframe centers
///   are normalized content coords.
///
/// `screen_rect` is the fitted image rect inside the canvas (letterboxed).
/// E5 `layoutTemplate`/`export.resolution`/`aspect` will construct this
/// with a different rect — the transform API stays the same.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CanvasLayoutTransform {
    pub canvas_w: f64,
    pub canvas_h: f64,
    /// Fitted screen-image rect on canvas: (x, y, w, h) in px.
    pub screen_x: f64,
    pub screen_y: f64,
    pub screen_w: f64,
    pub screen_h: f64,
    /// Source content pixel size the rect was fitted from.
    pub src_w: f64,
    pub src_h: f64,
}

impl CanvasLayoutTransform {
    /// Fit `src_w × src_h` into the canvas preserving aspect (letterbox).
    /// Degenerate inputs collapse to a 1×1 rect rather than dividing by 0.
    pub fn fit(canvas_w: u32, canvas_h: u32, src_w: u32, src_h: u32) -> Self {
        let (cw, ch) = (canvas_w.max(1) as f64, canvas_h.max(1) as f64);
        let (sw, sh) = (src_w.max(1) as f64, src_h.max(1) as f64);
        let scale = (cw / sw).min(ch / sh);
        let w = sw * scale;
        let h = sh * scale;
        CanvasLayoutTransform {
            canvas_w: cw,
            canvas_h: ch,
            screen_x: (cw - w) / 2.0,
            screen_y: (ch - h) / 2.0,
            screen_w: w,
            screen_h: h,
            src_w: sw,
            src_h: sh,
        }
    }

    /// Explicit rect constructor (E5 layout templates, custom placements).
    pub fn with_screen_rect(
        canvas_w: u32,
        canvas_h: u32,
        screen_x: f64,
        screen_y: f64,
        screen_w: f64,
        screen_h: f64,
        src_w: u32,
        src_h: u32,
    ) -> Self {
        CanvasLayoutTransform {
            canvas_w: canvas_w.max(1) as f64,
            canvas_h: canvas_h.max(1) as f64,
            screen_x,
            screen_y,
            screen_w: screen_w.max(0.0),
            screen_h: screen_h.max(0.0),
            src_w: src_w.max(1) as f64,
            src_h: src_h.max(1) as f64,
        }
    }

    /// Normalized content coords (0..1 of the fitted image) → canvas px.
    /// Values outside 0..1 extrapolate (crop bleed) — callers clamp.
    pub fn to_canvas(&self, nx: f64, ny: f64) -> (f64, f64) {
        (self.screen_x + nx * self.screen_w, self.screen_y + ny * self.screen_h)
    }

    /// Canvas px → normalized content coords; `None` outside the screen rect
    /// (annotation hit-testing etc.).
    pub fn from_canvas(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        if x < self.screen_x || y < self.screen_y || x > self.screen_x + self.screen_w || y > self.screen_y + self.screen_h {
            return None;
        }
        Some(((x - self.screen_x) / self.screen_w.max(f64::EPSILON), (y - self.screen_y) / self.screen_h.max(f64::EPSILON)))
    }

    /// Source content px → canvas px (skips the normalized step).
    pub fn src_to_canvas(&self, sx: f64, sy: f64) -> (f64, f64) {
        self.to_canvas(sx / self.src_w, sy / self.src_h)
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
}
