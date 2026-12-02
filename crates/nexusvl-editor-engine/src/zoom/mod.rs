//! Zoom track: solver + keyframes + bounds (E2-T6/T7).
//!
//! [`solve`] is the single entry: sanitize config → auto-follow (or manual)
//! → keyframe merge → per-frame [`ZoomFrame`] plan on the output timeline.

pub mod bounds;
pub mod follow;
pub mod keyframes;

pub use bounds::{clamp_view, content_to_view, window_tl, ZoomFrame};

use crate::document::ZoomTrack;
use crate::cursor::smooth::frame_count;

/// Solved zoom plan: one [`ZoomFrame`] per output frame at `fps`.
#[derive(Debug, Clone)]
pub struct ZoomPlan {
    pub frames: Vec<ZoomFrame>,
    /// Effective (sanitized) config actually used.
    pub config: ZoomTrack,
    pub warnings: Vec<String>,
}

/// Build the zoom plan for an export.
///
/// `cursor` = per-frame smoothed cursor position in content-normalized
/// coords (`None` = hidden) — pass `&[]` when the cursor track is off;
/// auto-follow then produces a static min-scale view (keyframes still win).
pub fn solve(
    cursor: &[Option<(f64, f64)>],
    cfg: &ZoomTrack,
    fps: u32,
    out_ms: i64,
) -> ZoomPlan {
    let (config, mut warnings) = keyframes::sanitize(cfg);
    let n = frame_count(out_ms, fps);
    let plan = if config.mode == "manual" && !config.keyframes.is_empty() {
        // Manual = keyframes only (§2); head holds first kf via merge rules.
        let auto = follow::solve_auto(cursor, &config, fps, n);
        keyframes::merge(auto, &config.keyframes, &config, n, fps)
    } else if config.mode == "manual" {
        warnings.push("zoom.mode 'manual' with no keyframes — static min-scale view".into());
        keyframes::manual_plan(&[], &config, n, fps)
    } else {
        let auto = follow::solve_auto(cursor, &config, fps, n);
        keyframes::merge(auto, &config.keyframes, &config, n, fps)
    };
    if config.enabled && cursor.is_empty() && config.keyframes.is_empty() {
        warnings.push("zoom enabled but no cursor track/keyframes — static min-scale view".into());
    }
    ZoomPlan { frames: plan, config, warnings }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Deadzone, SpeedLimit};

    #[test]
    fn disabled_produces_static_plan() {
        let cfg = ZoomTrack::default(); // enabled=false, all zero
        let plan = solve(&[], &cfg, 30, 1000);
        assert_eq!(plan.frames.len(), 30);
        // Default ZoomTrack has max_scale=0 → sanitize clamps to ≥1.
        assert!(plan.frames.iter().all(|f| f.scale >= 1.0));
    }

    #[test]
    fn auto_follow_with_cursor_zooms() {
        let cfg = ZoomTrack {
            enabled: true,
            mode: "auto_follow".into(),
            max_scale: 2.0,
            min_scale: 1.0,
            deadzone: Deadzone { x: 0.1, y: 0.1 },
            speed_limit: SpeedLimit { pan_per_sec: 2.0, zoom_per_sec: 4.0 },
            ease_ms: 0,
            padding_px: 0.0,
            keyframes: vec![],
        };
        let cursor: Vec<Option<(f64, f64)>> = vec![Some((0.5, 0.5)); 60];
        let plan = solve(&cursor, &cfg, 30, 2000);
        assert!(plan.frames.last().unwrap().scale > 1.5, "should zoom in");
    }
}
