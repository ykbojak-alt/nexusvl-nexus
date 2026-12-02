//! Scene description — the composed frame graph the exporter renders (E1).
//!
//! Kept deliberately thin: the headless exporter translates this into an
//! ffmpeg `filter_complex` graph. Later phases (E2 cursor/zoom, E3 GPU
//! annotations) extend the scene model without touching document/contract.

use crate::document::{CameraLayout, RenderDocument};
use crate::timeline::SegmentPlan;

/// What ends up on the canvas, bottom to top.
#[derive(Debug, Clone)]
pub struct Scene {
    pub canvas_w: u32,
    pub canvas_h: u32,
    pub fps: u32,
    pub background: String,
    /// Screen transform: output rect in canvas px (after fit/pad).
    pub screen_rect: (i64, i64, i64, i64),
    pub segments: Vec<SegmentPlan>,
    pub camera: Option<CameraPlacement>,
    pub burn_ass: Option<String>, // path to generated .ass, when annotations enabled
    /// Second ASS burn for the captions track (E3) — applied after
    /// `burn_ass` so captions sit above annotations.
    pub captions_ass: Option<String>,
}

/// Camera PiP placement resolved to concrete canvas coords.
#[derive(Debug, Clone)]
pub struct CameraPlacement {
    pub layout: CameraLayout,
    /// Overlay top-left in canvas px.
    pub x: i64,
    pub y: i64,
    /// Scaled camera size in px.
    pub w: u32,
    pub h: u32,
    /// Sync offset applied to camera timestamps (ms, doc convention).
    pub offset_ms: i64,
}

impl Scene {
    /// Fit the probed screen size into the canvas preserving aspect
    /// (letterbox/pillarbox onto `background`). Returns the screen's drawn
    /// rect; when canvas == screen size this is the full canvas.
    pub fn fit_screen(&self, src_w: u32, src_h: u32) -> (i64, i64, i64, i64) {
        if src_w == 0 || src_h == 0 {
            return (0, 0, self.canvas_w as i64, self.canvas_h as i64);
        }
        let scale = (self.canvas_w as f64 / src_w as f64)
            .min(self.canvas_h as f64 / src_h as f64);
        let w = ((src_w as f64 * scale).round() as i64).max(2);
        let h = ((src_h as f64 * scale).round() as i64).max(2);
        ((self.canvas_w as i64 - w) / 2, (self.canvas_h as i64 - h) / 2, w, h)
    }
}

/// Build the scene skeleton from a document + resolved segment plans.
/// `screen_size`/`camera_size` come from ffprobe; pass `None` camera size to
/// skip placement (camera disabled).
pub fn build_scene(
    doc: &RenderDocument,
    segments: Vec<SegmentPlan>,
    screen_size: (u32, u32),
    camera_size: Option<(u32, u32)>,
    burn_ass: Option<String>,
    captions_ass: Option<String>,
) -> Scene {
    let canvas_w = doc.canvas.width;
    let canvas_h = doc.canvas.height;
    let screen_rect = {
        let s = Scene {
            canvas_w, canvas_h, fps: doc.canvas.fps,
            background: doc.canvas.background.clone(),
            screen_rect: (0, 0, 0, 0), segments: vec![], camera: None, burn_ass: None,
            captions_ass: None,
        };
        s.fit_screen(screen_size.0, screen_size.1)
    };
    let camera = if doc.tracks.camera.enabled {
        camera_size.map(|(cw, ch)| {
            let target_w = crate::layout::pip_width(canvas_w);
            let target_h = if cw > 0 { (target_w as f64 * ch as f64 / cw as f64).round() as u32 } else { target_w };
            let (x, y) = crate::layout::overlay_origin(doc.tracks.camera.layout, canvas_w, canvas_h, target_w, target_h);
            CameraPlacement {
                layout: doc.tracks.camera.layout,
                x, y, w: target_w, h: target_h.max(2),
                offset_ms: doc.tracks.camera.offset_ms,
            }
        })
    } else {
        None
    };
    Scene {
        canvas_w, canvas_h, fps: doc.canvas.fps,
        background: doc.canvas.background.clone(),
        screen_rect, segments, camera, burn_ass, captions_ass,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_screen_letterboxes() {
        let s = Scene {
            canvas_w: 1920, canvas_h: 1080, fps: 30, background: "#000".into(),
            screen_rect: (0, 0, 0, 0), segments: vec![], camera: None, burn_ass: None,
            captions_ass: None,
        };
        // 1280x720 into 1920x1080 → exact fit.
        assert_eq!(s.fit_screen(1280, 720), (0, 0, 1920, 1080));
        // 4:3 into 16:9 → pillarboxed with side bars.
        let (x, _y, w, _h) = s.fit_screen(1440, 1080);
        assert_eq!(w, 1440);
        assert_eq!(x, 240);
    }
}
