//! Scene description — the composed frame graph the exporter renders (E1).
//!
//! Kept deliberately thin: the headless exporter translates this into an
//! ffmpeg `filter_complex` graph. Later phases (E2 cursor/zoom, E3 GPU
//! annotations) extend the scene model without touching document/contract.

use crate::document::{CameraLayout, RenderDocument};
use crate::export::layout_templates::LayoutPlan;
use crate::timeline::SegmentPlan;

/// What ends up on the canvas, bottom to top.
#[derive(Debug, Clone)]
pub struct Scene {
    pub canvas_w: u32,
    pub canvas_h: u32,
    pub fps: u32,
    pub background: String,
    /// Screen transform: output rect in canvas px (after fit/pad/crop).
    pub screen_rect: (i64, i64, i64, i64),
    /// E5L: `screen-fill-crop` → cover+crop instead of fit+pad.
    pub fill_crop: bool,
    /// E5L: effective layout template id (`screen-center` default).
    pub layout_template: String,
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

/// Fit `cam_w×cam_h` preserving aspect inside box `(bx,by,bw,bh)` canvas px
/// (contain, centered) → `(x,y,w,h)`. Degenerate boxes collapse to ≥2px.
fn fit_camera_in(cam_w: u32, cam_h: u32, bx: f64, by: f64, bw: f64, bh: f64) -> (i64, i64, u32, u32) {
    if cam_w == 0 || cam_h == 0 || bw <= 0.0 || bh <= 0.0 {
        return (bx as i64, by as i64, bw.max(2.0) as u32, bh.max(2.0) as u32);
    }
    let scale = (bw / cam_w as f64).min(bh / cam_h as f64);
    let w = ((cam_w as f64 * scale).round() as u32).max(2);
    let h = ((cam_h as f64 * scale).round() as u32).max(2);
    (
        (bx + (bw - w as f64) / 2.0).round() as i64,
        (by + (bh - h as f64) / 2.0).round() as i64,
        w,
        h,
    )
}

/// Resolve camera placement (C3, E5L):
/// 1. template-owned slot (`screen-top-camera-bottom`, `camera-pip`) —
///    `camera.layout`/`camera.transform` are ignored upstream with a warning;
/// 2. explicit `camera.transform` pixel rect on the hint path;
/// 3. legacy `camera.layout` PiP hint.
pub(crate) fn place_camera(
    doc: &RenderDocument,
    canvas_w: u32,
    canvas_h: u32,
    cam_size: (u32, u32),
    plan: &LayoutPlan,
) -> CameraPlacement {
    let offset_ms = doc.tracks.camera.offset_ms;
    if let Some(slot) = plan.camera_slot {
        let (x, y, w, h) = fit_camera_in(cam_size.0, cam_size.1, slot.x, slot.y, slot.w, slot.h);
        return CameraPlacement {
            layout: doc.tracks.camera.layout,
            x, y, w, h,
            offset_ms,
        };
    }
    if let Some(t) = doc.tracks.camera.transform {
        if t.w > 0 && t.h > 0 {
            let (x, y, w, h) = fit_camera_in(
                cam_size.0, cam_size.1, t.x as f64, t.y as f64, t.w as f64, t.h as f64,
            );
            return CameraPlacement {
                layout: doc.tracks.camera.layout,
                x, y, w, h,
                offset_ms,
            };
        }
    }
    let target_w = crate::layout::pip_width(canvas_w);
    let target_h = if cam_size.0 > 0 {
        (target_w as f64 * cam_size.1 as f64 / cam_size.0 as f64).round() as u32
    } else {
        target_w
    };
    let (x, y) = crate::layout::overlay_origin(doc.tracks.camera.layout, canvas_w, canvas_h, target_w, target_h);
    CameraPlacement {
        layout: doc.tracks.camera.layout,
        x, y, w: target_w, h: target_h.max(2),
        offset_ms,
    }
}

/// Build the scene skeleton from a document + resolved segment plans +
/// E5 layout plan. `screen_size`/`camera_size` come from ffprobe; pass
/// `None` camera size to skip placement (camera disabled). The explicit
/// `tracks.screen.transform` override is applied by the caller after this
/// (it wins over `plan.screen_rect`, same as before E5L).
pub fn build_scene(
    doc: &RenderDocument,
    segments: Vec<SegmentPlan>,
    screen_size: (u32, u32),
    camera_size: Option<(u32, u32)>,
    burn_ass: Option<String>,
    captions_ass: Option<String>,
    plan: &LayoutPlan,
) -> Scene {
    let _ = screen_size; // screen rect comes from the layout plan (fit math lives there)
    let canvas_w = doc.canvas.width;
    let canvas_h = doc.canvas.height;
    let camera = if doc.tracks.camera.enabled {
        camera_size.map(|cs| place_camera(doc, canvas_w, canvas_h, cs, plan))
    } else {
        None
    };
    Scene {
        canvas_w, canvas_h, fps: doc.canvas.fps,
        background: doc.canvas.background.clone(),
        screen_rect: plan.screen_rect,
        fill_crop: plan.fill_crop,
        layout_template: plan.template.clone(),
        segments, camera, burn_ass, captions_ass,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{ExportSettings, RenderTimeline, TrackSet};

    fn test_doc() -> RenderDocument {
        RenderDocument {
            schema_version: 1,
            project_id: None,
            source: Default::default(),
            canvas: crate::document::Canvas { width: 1920, height: 1080, fps: 30, background: "#000".into() },
            timeline: RenderTimeline { duration_ms: 1000, segments: vec![] },
            tracks: TrackSet::default(),
            export: ExportSettings::default(),
            preview: Default::default(),
        }
    }

    fn plan(template: Option<&str>) -> LayoutPlan {
        crate::export::layout_templates::resolve_layout(
            template, 1920, 1080, (1920, 1080), 0.0,
        )
    }

    #[test]
    fn fit_screen_letterboxes() {
        let s = Scene {
            canvas_w: 1920, canvas_h: 1080, fps: 30, background: "#000".into(),
            screen_rect: (0, 0, 0, 0), fill_crop: false, layout_template: "screen-center".into(),
            segments: vec![], camera: None, burn_ass: None,
            captions_ass: None,
        };
        // 1280x720 into 1920x1080 → exact fit.
        assert_eq!(s.fit_screen(1280, 720), (0, 0, 1920, 1080));
        // 4:3 into 16:9 → pillarboxed with side bars.
        let (x, _y, w, _h) = s.fit_screen(1440, 1080);
        assert_eq!(w, 1440);
        assert_eq!(x, 240);
    }

    #[test]
    fn build_scene_center_template_keeps_pip_hint() {
        let mut d = test_doc();
        d.tracks.camera.enabled = true;
        d.tracks.camera.layout = CameraLayout::TopLeft;
        let p = plan(Some("screen-center"));
        let s = build_scene(&d, vec![], (1920, 1080), Some((640, 480)), None, None, &p);
        // Hint path: pip_width=480, cam 640x480 → h=360, top-left corner.
        let c = s.camera.unwrap();
        assert_eq!((c.x, c.y, c.w, c.h), (24, 24, 480, 360));
        assert_eq!(s.layout_template, "screen-center");
    }

    #[test]
    fn build_scene_template_slot_overrides_camera_layout() {
        let mut d = test_doc();
        d.tracks.camera.enabled = true;
        d.tracks.camera.layout = CameraLayout::TopLeft; // ignored under camera-pip
        let p = plan(Some("camera-pip"));
        let s = build_scene(&d, vec![], (1920, 1080), Some((640, 480)), None, None, &p);
        let c = s.camera.unwrap();
        // Slot = pip box bottom-right; cam 4:3 fit inside 16:9 box →
        // width-bound: w=slot.w, h=w*3/4, centered in slot.
        let slot = p.camera_slot.unwrap();
        assert!(c.x >= slot.x as i64 && c.y >= slot.y as i64);
        assert!(c.x + c.w as i64 <= (slot.x + slot.w) as i64 + 1);
        assert!(c.y + c.h as i64 <= (slot.y + slot.h) as i64 + 1);
        // NOT the top-left hint position.
        assert_ne!((c.x, c.y), (24, 24));
    }

    #[test]
    fn build_scene_camera_transform_on_hint_path() {
        let mut d = test_doc();
        d.tracks.camera.enabled = true;
        d.tracks.camera.transform = Some(crate::document::Transform { x: 100, y: 100, w: 400, h: 300 });
        let p = plan(Some("screen-center")); // slot None → transform applies
        let s = build_scene(&d, vec![], (1920, 1080), Some((800, 600)), None, None, &p);
        let c = s.camera.unwrap();
        // 4:3 cam into 400x300 box → exact fit at (100,100).
        assert_eq!((c.x, c.y, c.w, c.h), (100, 100, 400, 300));
    }

    #[test]
    fn build_scene_stack_camera_fits_bottom_band() {
        let mut d = test_doc();
        d.tracks.camera.enabled = true;
        // 16:9 canvas isn't stack-typical but math holds: band = 30% of 1080.
        let p = crate::export::layout_templates::resolve_layout(
            Some("screen-top-camera-bottom"), 1920, 1080, (1920, 1080), 0.0,
        );
        let s = build_scene(&d, vec![], (1920, 1080), Some((640, 480)), None, None, &p);
        let c = s.camera.unwrap();
        let slot = p.camera_slot.unwrap();
        assert!(c.y >= slot.y as i64 && c.y + c.h as i64 <= (slot.y + slot.h) as i64 + 1);
        // Camera 4:3 in a wide band → height-bound.
        assert_eq!(c.h as i64, slot.h as i64);
    }
}
