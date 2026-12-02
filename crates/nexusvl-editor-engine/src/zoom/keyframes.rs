//! Zoom keyframes + config sanitizing (E2-T7, spec §2 validation ranges).
//!
//! Merge semantics (documented — spec leaves the exact merge to impl):
//! - `mode == "manual"` or keyframes present → keyframes define the camera
//!   inside their span; `auto_follow` fills only the head (before the first
//!   keyframe). `manual` holds the first keyframe before its start.
//! - After the last keyframe the camera HOLDS the last keyframe value in
//!   both modes (a trailing keyframe is an end-state, not a suggestion).
//! - Between consecutive keyframes the camera eases from kf[i] to kf[i+1]
//!   over `kf[i+1].ease_ms` (smoothstep; `ease_ms == 0` → linear), then
//!   holds kf[i+1] until the next transition.

use crate::document::{ZoomKeyframe, ZoomTrack};
use crate::zoom::bounds::{clamp_view, ZoomFrame};

/// Sanitize a [`ZoomTrack`] in place-of-clone: clamps every field into the
/// spec §2 ranges and returns human-readable warnings for what changed.
pub fn sanitize(cfg: &ZoomTrack) -> (ZoomTrack, Vec<String>) {
    let mut c = cfg.clone();
    let mut w = Vec::new();
    let clamp_warn = |v: &mut f64, lo: f64, hi: f64, name: &str, w: &mut Vec<String>| {
        if !v.is_finite() || *v < lo || *v > hi {
            let old = *v;
            *v = if v.is_finite() { v.clamp(lo, hi) } else { lo };
            w.push(format!("zoom.{name} {old} out of range — clamped to {lo}..{hi}"));
        }
    };
    clamp_warn(&mut c.deadzone.x, 0.0, 0.45, "deadzone.x", &mut w);
    clamp_warn(&mut c.deadzone.y, 0.0, 0.45, "deadzone.y", &mut w);
    clamp_warn(&mut c.max_scale, 1.0, 4.0, "maxScale", &mut w);
    clamp_warn(&mut c.min_scale, 1.0, c.max_scale, "minScale", &mut w);
    if !c.min_scale.is_finite() {
        c.min_scale = 1.0;
    }
    if c.min_scale > c.max_scale {
        c.min_scale = c.max_scale;
        w.push("zoom.minScale > maxScale — minScale clamped to maxScale".into());
    }
    if c.ease_ms > 2000 {
        w.push(format!("zoom.easeMs {} > 2000 — clamped", c.ease_ms));
        c.ease_ms = 2000;
    }
    if !c.speed_limit.pan_per_sec.is_finite() || c.speed_limit.pan_per_sec < 0.0 {
        w.push("zoom.speedLimit.panPerSec invalid — set to 0".into());
        c.speed_limit.pan_per_sec = 0.0;
    }
    if !c.speed_limit.zoom_per_sec.is_finite() || c.speed_limit.zoom_per_sec < 0.0 {
        w.push("zoom.speedLimit.zoomPerSec invalid — set to 0".into());
        c.speed_limit.zoom_per_sec = 0.0;
    }
    if !c.padding_px.is_finite() || c.padding_px < 0.0 {
        c.padding_px = 0.0;
    }
    if c.mode != "auto_follow" && c.mode != "manual" {
        w.push(format!("zoom.mode '{}' unknown — using auto_follow", c.mode));
        c.mode = "auto_follow".into();
    }
    // Keyframes: sort by time, drop non-finite, clamp scale into range.
    let mut kfs: Vec<ZoomKeyframe> = c
        .keyframes
        .iter()
        .filter(|k| k.scale.is_finite() && k.center_x.is_finite() && k.center_y.is_finite())
        .cloned()
        .collect();
    kfs.sort_by_key(|k| k.t_ms);
    kfs.dedup_by_key(|k| k.t_ms);
    c.keyframes = kfs;
    (c, w)
}

fn smoothstep(u: f64) -> f64 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}

/// Interpolated keyframe value at `t_ms` (assumes t inside [kf span]).
fn kf_at(kfs: &[ZoomKeyframe], t_ms: f64, min_s: f64, max_s: f64) -> ZoomFrame {
    if kfs.is_empty() {
        return clamp_view(min_s, 0.5, 0.5, min_s, max_s);
    }
    if t_ms <= kfs[0].t_ms as f64 {
        let k = &kfs[0];
        return clamp_view(k.scale, k.center_x, k.center_y, min_s, max_s);
    }
    let last = kfs.len() - 1;
    if t_ms >= kfs[last].t_ms as f64 {
        let k = &kfs[last];
        return clamp_view(k.scale, k.center_x, k.center_y, min_s, max_s);
    }
    // Find segment i where kfs[i].t <= t < kfs[i+1].t.
    let i = kfs.partition_point(|k| (k.t_ms as f64) <= t_ms) - 1;
    let (a, b) = (&kfs[i], &kfs[i + 1]);
    // All timing in ms: span = interval, ease = destination keyframe's
    // ease_ms clamped to the interval (guarantees arrival, no jump).
    let span_ms = (b.t_ms - a.t_ms).max(1) as f64;
    let ease_ms = (b.ease_ms as f64).min(span_ms);
    let u = if ease_ms > 0.0 {
        smoothstep(((t_ms - a.t_ms as f64) / ease_ms).min(1.0))
    } else {
        ((t_ms - a.t_ms as f64) / span_ms).clamp(0.0, 1.0)
    };
    let lerp = |x: f64, y: f64| x + (y - x) * u;
    clamp_view(
        lerp(a.scale, b.scale),
        lerp(a.center_x, b.center_x),
        lerp(a.center_y, b.center_y),
        min_s,
        max_s,
    )
}

/// Keyframe-only plan (manual mode / kfs span). `n` frames at `fps`.
pub fn manual_plan(kfs: &[ZoomKeyframe], cfg: &ZoomTrack, n: usize, fps: u32) -> Vec<ZoomFrame> {
    let fps = fps.max(1) as f64;
    (0..n)
        .map(|i| kf_at(kfs, i as f64 * 1000.0 / fps, cfg.min_scale, cfg.max_scale))
        .collect()
}

/// Merge auto-follow output with manual keyframes per the module-doc
/// semantics. `auto` must already have `n` frames.
pub fn merge(auto: Vec<ZoomFrame>, kfs: &[ZoomKeyframe], cfg: &ZoomTrack, n: usize, fps: u32) -> Vec<ZoomFrame> {
    if kfs.is_empty() {
        return auto;
    }
    let fps = fps.max(1) as f64;
    let first_t = kfs[0].t_ms as f64;
    let manual_head = cfg.mode == "manual";
    (0..n)
        .map(|i| {
            let t = i as f64 * 1000.0 / fps;
            if t < first_t {
                if manual_head {
                    kf_at(kfs, t, cfg.min_scale, cfg.max_scale) // holds first kf
                } else {
                    auto.get(i).copied().unwrap_or_else(|| clamp_view(cfg.min_scale, 0.5, 0.5, cfg.min_scale, cfg.max_scale))
                }
            } else {
                kf_at(kfs, t, cfg.min_scale, cfg.max_scale)
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Deadzone, SpeedLimit, ZoomKeyframe};

    fn cfg() -> ZoomTrack {
        ZoomTrack {
            enabled: true,
            mode: "auto_follow".into(),
            max_scale: 2.0,
            min_scale: 1.0,
            deadzone: Deadzone { x: 0.1, y: 0.1 },
            speed_limit: SpeedLimit { pan_per_sec: 1.0, zoom_per_sec: 1.0 },
            ease_ms: 0,
            padding_px: 0.0,
            keyframes: vec![],
        }
    }

    fn kf(t: i64, s: f64, x: f64, ease: u32) -> ZoomKeyframe {
        ZoomKeyframe { t_ms: t, scale: s, center_x: x, center_y: 0.5, ease_ms: ease }
    }

    #[test]
    fn sanitize_clamps_ranges() {
        let mut c = cfg();
        c.deadzone.x = 0.9;
        c.max_scale = 9.0;
        c.min_scale = 0.5;
        c.ease_ms = 9999;
        c.speed_limit.pan_per_sec = -1.0;
        c.mode = "bogus".into();
        let (s, w) = sanitize(&c);
        assert_eq!(s.deadzone.x, 0.45);
        assert_eq!(s.max_scale, 4.0);
        assert_eq!(s.min_scale, 1.0);
        assert_eq!(s.ease_ms, 2000);
        assert_eq!(s.speed_limit.pan_per_sec, 0.0);
        assert_eq!(s.mode, "auto_follow");
        assert!(w.len() >= 5, "warnings: {w:?}");
    }

    #[test]
    fn manual_plan_holds_ends_and_eases_middle() {
        let mut c = cfg();
        c.mode = "manual".into();
        c.keyframes = vec![kf(1000, 1.5, 0.3, 0), kf(3000, 2.0, 0.7, 0)];
        let plan = manual_plan(&c.keyframes, &c, 100, 30); // 30fps, ~3.3s
        assert_eq!(plan[0].scale, 1.5, "holds first kf before span");
        // Mid-transition (t≈2000ms → frame ~60): halfway between kfs.
        let mid = plan[60];
        assert!(mid.scale > 1.5 && mid.scale < 2.0);
        assert!(mid.cx > 0.3 && mid.cx < 0.7);
        let last = plan.last().unwrap();
        assert_eq!((last.scale, last.cx), (2.0, 0.7), "holds last kf");
    }

    #[test]
    fn ease_ms_smoothstep_reaches_target_before_next_kf() {
        let mut c = cfg();
        c.keyframes = vec![kf(0, 1.0, 0.5, 0), kf(1000, 2.0, 0.5, 500)];
        // At t=600ms (>ease 500ms) value must equal kf1 exactly.
        let f = kf_at(&c.keyframes, 600.0, 1.0, 4.0);
        assert_eq!(f.scale, 2.0);
        // At t=250ms (half of ease) smoothstep(0.5)=0.5 → scale 1.5.
        let f2 = kf_at(&c.keyframes, 250.0, 1.0, 4.0);
        assert!((f2.scale - 1.5).abs() < 1e-6, "smoothstep midpoint {}", f2.scale);
    }

    #[test]
    fn merge_auto_follow_head_keyframes_span() {
        let mut c = cfg();
        c.keyframes = vec![kf(1000, 2.0, 0.8, 0), kf(3000, 1.0, 0.5, 0)];
        let n = 120; // 4s @30fps
        let auto: Vec<ZoomFrame> = (0..n).map(|_| clamp_view(1.0, 0.5, 0.5, 1.0, 2.0)).collect();
        let merged = merge(auto, &c.keyframes, &c, n, 30);
        // Head (t<1000ms → frames <30): auto value (scale 1.0, center .5).
        assert_eq!(merged[0].scale, 1.0);
        // Inside span (frame 60 → t=2000): interp between kfs.
        assert!(merged[60].scale > 1.0 && merged[60].scale < 2.0);
        // After last kf (t>3000 → frame ≥90): holds last kf.
        assert_eq!(merged[100].scale, 1.0);
        assert!((merged[100].cx - 0.5).abs() < 1e-9);
    }

    #[test]
    fn merge_manual_holds_first_before_span() {
        let mut c = cfg();
        c.mode = "manual".into();
        c.keyframes = vec![kf(1000, 1.8, 0.3, 0), kf(3000, 1.0, 0.5, 0)];
        let n = 120;
        let auto = vec![clamp_view(1.4, 0.9, 0.9, 1.0, 2.0); n];
        let merged = merge(auto, &c.keyframes, &c, n, 30);
        // Before first kf manual → holds FIRST kf value (scale 1.8 @0.3),
        // NOT the auto value.
        assert_eq!(merged[0].scale, 1.8);
        assert!((merged[0].cx - 0.3).abs() < 1e-9);
    }

    #[test]
    fn empty_keyframes_passthrough() {
        let c = cfg();
        let auto = vec![clamp_view(1.5, 0.5, 0.5, 1.0, 2.0); 10];
        assert_eq!(merge(auto.clone(), &[], &c, 10, 30), auto);
    }
}