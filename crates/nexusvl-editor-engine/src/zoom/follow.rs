//! `auto_follow` zoom solver (E2-T6, spec §2/§4/§5.2).
//!
//! Policy (documented interpretation of the spec's field set — ARCH may
//! refine): while the cursor is visible the camera target is `max_scale`;
//! when the cursor is absent/hidden it relaxes to `min_scale`. The cursor
//! may roam inside `deadzone` (fraction of the *visible window*) without
//! panning; exiting it recenters just enough to bring the cursor back to
//! the deadzone edge. `speedLimit` caps pan (content-width/sec) and zoom
//! (scale/sec); `easeMs` is an exponential approach time constant.
//! Everything runs on a fixed `dt = 1/fps` → deterministic.

use crate::document::ZoomTrack;
use crate::zoom::bounds::{clamp_view, ZoomFrame};

/// Solve per-frame zoom for `n` output frames. `cursor` is the per-frame
/// smoothed cursor position in content-normalized coords (`None` = hidden).
pub fn solve_auto(
    cursor: &[Option<(f64, f64)>],
    cfg: &ZoomTrack,
    fps: u32,
    n: usize,
) -> Vec<ZoomFrame> {
    let fps = fps.max(1) as f64;
    let dt = 1.0 / fps;
    let dz_x = cfg.deadzone.x.clamp(0.0, 0.45);
    let dz_y = cfg.deadzone.y.clamp(0.0, 0.45);
    let pan_max = cfg.speed_limit.pan_per_sec.max(0.0) * dt;
    let zoom_max = cfg.speed_limit.zoom_per_sec.max(0.0) * dt;
    // easeMs → exponential time constant (seconds); 0 = instant.
    let tau = (cfg.ease_ms as f64 / 1000.0).max(1e-3);
    let alpha = 1.0 - (-dt / tau).exp();

    let mut s = cfg.min_scale.max(1.0);
    let mut cx = 0.5f64;
    let mut cy = 0.5f64;
    let mut out = Vec::with_capacity(n);

    for i in 0..n {
        let pos = cursor.get(i).copied().flatten();
        let (tx, ty, ts) = match pos {
            Some((px, py)) if px.is_finite() && py.is_finite() => {
                // Deadzone in view fractions: cursor may roam ±dz around the
                // window center before the camera pans.
                let ox = (px - cx) * s;
                let oy = (py - cy) * s;
                let mut tx = cx;
                let mut ty = cy;
                if ox > dz_x {
                    tx = px - dz_x / s;
                } else if ox < -dz_x {
                    tx = px + dz_x / s;
                }
                if oy > dz_y {
                    ty = py - dz_y / s;
                } else if oy < -dz_y {
                    ty = py + dz_y / s;
                }
                (tx, ty, cfg.max_scale)
            }
            _ => (cx, cy, cfg.min_scale),
        };
        // Speed limits on the *step*, then exponential ease toward it.
        let dx = (tx - cx).clamp(-pan_max, pan_max) * alpha;
        let dy = (ty - cy).clamp(-pan_max, pan_max) * alpha;
        let ds = (ts - s).clamp(-zoom_max, zoom_max) * alpha;
        cx += dx;
        cy += dy;
        s += ds;
        out.push(clamp_view(s, cx, cy, cfg.min_scale, cfg.max_scale));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Deadzone, SpeedLimit};

    fn cfg() -> ZoomTrack {
        ZoomTrack {
            enabled: true,
            mode: "auto_follow".into(),
            max_scale: 2.0,
            min_scale: 1.0,
            deadzone: Deadzone { x: 0.1, y: 0.1 },
            speed_limit: SpeedLimit { pan_per_sec: 2.0, zoom_per_sec: 4.0 },
            ease_ms: 0,
            padding_px: 0.0,
            keyframes: vec![],
        }
    }

    #[test]
    fn static_when_no_cursor() {
        let plan = solve_auto(&[], &cfg(), 30, 60);
        assert!(plan.iter().all(|f| f.scale == 1.0 && f.cx == 0.5 && f.cy == 0.5));
    }

    #[test]
    fn deadzone_suppresses_micro_jitter() {
        let mut c = cfg();
        c.ease_ms = 0;
        // Cursor jitters ±0.01 around center — inside deadzone (0.1 view frac
        // at s≈1 → ±0.05 content units… use bigger jitter margin: dz 0.1 →
        // window frac; at s=1 ox=(px-cx)*1 → ±0.01 < 0.1 → no pan).
        let cursor: Vec<Option<(f64, f64)>> = (0..90)
            .map(|i| Some((0.5 + if i % 2 == 0 { 0.01 } else { -0.01 }, 0.5)))
            .collect();
        let plan = solve_auto(&cursor, &c, 30, 90);
        assert!(plan.iter().all(|f| (f.cx - 0.5).abs() < 1e-9), "deadzone must hold center");
    }

    #[test]
    fn cursor_exit_deadzone_pans_but_respects_speed() {
        let mut c = cfg();
        c.ease_ms = 0;
        c.speed_limit.pan_per_sec = 0.5; // content units/sec → 0.0167/frame @30fps
        // Cursor parked far right from the start.
        let cursor = vec![Some((0.9, 0.5)); 90];
        let plan = solve_auto(&cursor, &c, 30, 90);
        // First frame may jump a little; subsequent deltas bounded by speed.
        for w in plan.windows(2) {
            assert!((w[1].cx - w[0].cx).abs() <= 0.5 / 30.0 + 1e-9, "pan speed exceeded");
        }
        // Eventually the camera arrives near the cursor (window clamped).
        let last = plan.last().unwrap();
        assert!(last.cx > 0.6, "camera should follow cursor right, cx={}", last.cx);
        assert!(last.scale > 1.0, "zoom should engage while cursor visible");
    }

    #[test]
    fn zoom_relaxes_to_min_when_cursor_hidden() {
        let mut c = cfg();
        c.ease_ms = 0;
        // Visible for 30 frames then hidden.
        let mut cursor = vec![Some((0.5, 0.5)); 45];
        cursor.extend(std::iter::repeat(None).take(45));
        let plan = solve_auto(&cursor, &c, 30, 90);
        assert!(plan[40].scale > 1.0, "zoomed while visible");
        assert_eq!(plan.last().unwrap().scale, 1.0, "relaxed to min after cursor gone");
    }

    #[test]
    fn bounds_never_violated() {
        let c = cfg();
        // Cursor pinned at extreme corner.
        let cursor = vec![Some((0.0, 1.0)); 120];
        let plan = solve_auto(&cursor, &c, 30, 120);
        for f in &plan {
            let half = 0.5 / f.scale;
            assert!(f.cx >= half - 1e-9 && f.cx <= 1.0 - half + 1e-9);
            assert!(f.cy >= half - 1e-9 && f.cy <= 1.0 - half + 1e-9);
            assert!((1.0..=2.0).contains(&f.scale));
        }
    }

    #[test]
    fn deterministic() {
        let cursor: Vec<Option<(f64, f64)>> = (0..60).map(|i| Some((0.3 + i as f64 * 0.005, 0.5))).collect();
        let c = cfg();
        assert_eq!(solve_auto(&cursor, &c, 30, 60), solve_auto(&cursor, &c, 30, 60));
    }
}
