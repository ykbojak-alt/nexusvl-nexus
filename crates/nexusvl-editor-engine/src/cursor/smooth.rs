//! Cursor resampler/smoother (E2-T3, spec §4 E2-T3/§6).
//!
//! Produces one [`CursorFrame`] per output frame at the export fps. Modes:
//! `"off"` (nearest/step), `"linear"` (lerp between bracketing samples),
//! `"spring"` (default — damped harmonic toward the linear target).
//! Interpolation never crosses a segment-cut gap (`is_cut_gap`): after a cut
//! the cursor steps to the new position instead of sweeping (E2 §5.3).
//! All math is fixed-dt → deterministic; NaN/Inf inputs are rejected.

use crate::cursor::{is_cut_gap, CursorSampleRt};
use crate::document::CursorSmoothing;
use crate::cursor::CursorShape;

/// One output-frame cursor state (positions stay in content-normalized 0..1;
/// the render boundary maps them through [`crate::layout::CanvasLayoutTransform`]).
#[derive(Debug, Clone, Copy)]
pub struct CursorFrame {
    pub t_ms: f64,
    pub x: f64,
    pub y: f64,
    pub shape: CursorShape,
    pub visible: bool,
}

/// Output frame count for `out_ms` at `fps` (matches what ffmpeg will emit
/// within ±1 frame; callers tolerate the tail).
pub fn frame_count(out_ms: i64, fps: u32) -> usize {
    ((out_ms.max(0) as f64) * fps as f64 / 1000.0).ceil() as usize
}

/// Resample `samples` (output timeline, sorted) to `n` frames at `fps`.
/// Returns empty vec when there are no samples.
pub fn smooth(samples: &[CursorSampleRt], fps: u32, out_ms: i64, cfg: &CursorSmoothing) -> Vec<CursorFrame> {
    if samples.is_empty() || fps == 0 {
        return Vec::new();
    }
    let n = frame_count(out_ms, fps);
    let dt_ms = 1000.0 / fps as f64;
    let mode = cfg.mode.as_str();

    // Spring state (per axis): position + velocity, seeded at first sample.
    let mut sx = samples[0].x;
    let mut sy = samples[0].y;
    let mut vx = 0.0f64;
    let mut vy = 0.0f64;
    let first_t = samples[0].t_ms;
    let max_dt_s = (cfg.max_dt_ms.max(1.0) / 1000.0).min(0.25);

    let mut frames = Vec::with_capacity(n);
    for i in 0..n {
        let t = i as f64 * dt_ms;
        // Once the cursor has appeared it stays visible, holding the last
        // sample position — a real cursor doesn't vanish at track end.
        let visible = t >= first_t - 1e-6;
        let (tx, ty, shape) = sample_at(samples, t, mode, dt_ms);
        match mode {
            "spring" => {
                // Semi-implicit Euler toward the (linear/step) target.
                // stiffness/damping are per-second² units; dt clamped by
                // maxDtMs so sparse input can't explode the integrator.
                let dt = (dt_ms / 1000.0).min(max_dt_s);
                let k = cfg.stiffness.max(0.0);
                let c = cfg.damping.max(0.0);
                let ax = k * (tx - sx) - c * vx;
                let ay = k * (ty - sy) - c * vy;
                vx += ax * dt;
                vy += ay * dt;
                sx += vx * dt;
                sy += vy * dt;
                if !sx.is_finite() {
                    sx = tx;
                    vx = 0.0;
                }
                if !sy.is_finite() {
                    sy = ty;
                    vy = 0.0;
                }
                frames.push(CursorFrame {
                    t_ms: t,
                    x: sx.clamp(0.0, 1.0),
                    y: sy.clamp(0.0, 1.0),
                    shape,
                    visible,
                });
            }
            _ => frames.push(CursorFrame {
                t_ms: t,
                x: tx.clamp(0.0, 1.0),
                y: ty.clamp(0.0, 1.0),
                shape,
                visible,
            }),
        }
    }
    frames
}

/// Position target at output time `t` for `off`/`linear` modes (and the
/// spring's target). Handles edges, cut gaps and shape selection.
fn sample_at(samples: &[CursorSampleRt], t: f64, mode: &str, _dt_ms: f64) -> (f64, f64, CursorShape) {
    // First sample with t_ms > t → `next`; the one before it → `prev`.
    let next_idx = samples.partition_point(|s| s.t_ms <= t);
    let has_prev = next_idx > 0;
    let has_next = next_idx < samples.len();
    let (prev, next) = (
        has_prev.then(|| &samples[next_idx - 1]),
        has_next.then(|| &samples[next_idx]),
    );
    match (prev, next) {
        (None, Some(n)) => (n.x, n.y, n.shape),       // before first → snap to it
        (Some(p), None) => (p.x, p.y, p.shape),       // after last → hold
        (Some(p), Some(n)) => {
            // "off" = no smoothing → hold the latest sample (step).
            if mode == "off" {
                return (p.x, p.y, p.shape);
            }
            // Exact hit on `next`.
            if (n.t_ms - t).abs() < 1e-6 {
                return (n.x, n.y, n.shape);
            }
            if is_cut_gap(p.src_ms, n.src_ms) {
                // Removed segment between them: step, never sweep.
                return if t - p.t_ms <= n.t_ms - t { (p.x, p.y, p.shape) } else { (n.x, n.y, n.shape) };
            }
            let u = ((t - p.t_ms) / (n.t_ms - p.t_ms).max(1e-6)).clamp(0.0, 1.0);
            (
                p.x + (n.x - p.x) * u,
                p.y + (n.y - p.y) * u,
                if u < 0.5 { p.shape } else { n.shape },
            )
        }
        (None, None) => (0.5, 0.5, CursorShape::Default),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cursor::{CursorKind, CursorShape};
    use crate::document::CursorSmoothing;

    fn s(t: f64, x: f64, src: f64) -> CursorSampleRt {
        CursorSampleRt { t_ms: t, src_ms: src, x, y: 0.5, kind: CursorKind::Move, shape: CursorShape::Default }
    }

    fn cfg(mode: &str) -> CursorSmoothing {
        CursorSmoothing { mode: mode.into(), ..Default::default() }
    }

    #[test]
    fn deterministic_and_finite() {
        let samples = vec![s(0.0, 0.0, 0.0), s(500.0, 1.0, 500.0), s(1000.0, 0.2, 1000.0)];
        for mode in ["off", "linear", "spring"] {
            let a = smooth(&samples, 30, 1000, &cfg(mode));
            let b = smooth(&samples, 30, 1000, &cfg(mode));
            assert_eq!(a.len(), b.len());
            for (fa, fb) in a.iter().zip(b.iter()) {
                assert_eq!((fa.x, fa.y), (fb.x, fb.y), "{mode} must be deterministic");
                assert!(fa.x.is_finite() && fa.y.is_finite());
            }
        }
    }

    #[test]
    fn off_mode_steps_linear_interpolates() {
        let samples = vec![s(0.0, 0.0, 0.0), s(100.0, 1.0, 100.0)];
        let off = smooth(&samples, 20, 200, &cfg("off"));
        // 20 fps → frames at 0,50,100,150,200ms. t=100 hits sample 2 exactly.
        assert!(off.iter().all(|f| f.x == 0.0 || f.x == 1.0), "off must not lerp");
        assert_eq!(off[2].x, 1.0, "at sample time the new position wins");
        let lin = smooth(&samples, 20, 200, &cfg("linear"));
        let mid = lin.iter().find(|f| (f.t_ms - 50.0).abs() < 1e-6).unwrap();
        assert!((mid.x - 0.5).abs() < 1e-6, "linear midpoint x={}", mid.x);
    }

    #[test]
    fn spring_converges_without_overshoot_runaway() {
        let samples = vec![s(0.0, 0.0, 0.0), s(1000.0, 1.0, 1000.0)];
        let frames = smooth(&samples, 30, 2000, &cfg("spring"));
        let last = frames.last().unwrap();
        assert!((last.x - 1.0).abs() < 0.05, "spring should settle near target, x={}", last.x);
        assert!(frames.iter().all(|f| (-0.01..=1.01).contains(&f.x)), "no NaN/runaway");
    }

    #[test]
    fn cut_gap_never_sweeps() {
        // Two clusters 5s apart in src but adjacent in out-time (a cut).
        let samples = vec![
            s(0.0, 0.0, 0.0), s(100.0, 0.0, 100.0),
            s(116.0, 1.0, 5100.0), s(216.0, 1.0, 5200.0),
        ];
        let lin = smooth(&samples, 60, 300, &cfg("linear"));
        // Frame at ~108ms sits between clusters: must be 0.0 or 1.0, never ~0.5.
        let mid = lin.iter().find(|f| (f.t_ms - 108.0).abs() < 9.0).unwrap();
        assert!(mid.x < 0.1 || mid.x > 0.9, "swept across cut: x={}", mid.x);
    }

    #[test]
    fn invisible_before_first_and_after_last_window() {
        let samples = vec![s(100.0, 0.3, 100.0), s(200.0, 0.7, 200.0)];
        let frames = smooth(&samples, 30, 400, &cfg("linear"));
        assert!(!frames[0].visible, "before first sample");
        assert!(frames.iter().any(|f| f.visible));
        // Holds last position after the last sample.
        let last = frames.last().unwrap();
        assert!(last.visible && (last.x - 0.7).abs() < 1e-6);
    }

    #[test]
    fn empty_input_returns_empty() {
        assert!(smooth(&[], 30, 1000, &cfg("spring")).is_empty());
        assert!(smooth(&[s(0.0, 0.5, 0.0)], 0, 1000, &cfg("spring")).is_empty());
    }
}
