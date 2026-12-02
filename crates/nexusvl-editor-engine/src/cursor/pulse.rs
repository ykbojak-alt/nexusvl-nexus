//! Click pulse events (E2-T5, spec §1.1/§4): `down` samples become expanding
//! rings; `up`/`move`-only tracks produce none. Pulses live on the OUTPUT
//! timeline and are clipped at the end of the segment they started in
//! (E2 §5.3 — deterministic, no cross-cut bleed).

use crate::cursor::{CursorKind, CursorSampleRt};
use crate::document::ClickPulse;
use crate::timeline::SegmentPlan;

/// One click pulse: start time (output ms), position in content-normalized
/// coords, and the segment end it is clipped to.
#[derive(Debug, Clone, Copy)]
pub struct Pulse {
    pub t_ms: f64,
    pub x: f64,
    pub y: f64,
    /// Output-ms end (min of `t+duration` and segment end).
    pub end_ms: f64,
}

/// Build pulses from remapped samples. `duration_ms` from
/// [`ClickPulse`]; disabled config or missing `down` samples → empty vec.
pub fn collect(samples: &[CursorSampleRt], plans: &[SegmentPlan], cfg: &ClickPulse) -> Vec<Pulse> {
    if !cfg.enabled || !cfg.duration_ms.is_finite() || cfg.duration_ms <= 0.0 {
        return Vec::new();
    }
    samples
        .iter()
        .filter(|s| s.kind == CursorKind::Down)
        .map(|s| {
            // Clip at the end of the output segment containing this pulse —
            // a click near a cut must not bleed ring pixels across the join.
            let seg_end = plans
                .iter()
                .find(|p| s.t_ms >= p.out_start_ms as f64 && s.t_ms < p.out_end_ms as f64)
                .map(|p| p.out_end_ms as f64)
                .unwrap_or(f64::INFINITY);
            Pulse {
                t_ms: s.t_ms,
                x: s.x,
                y: s.y,
                end_ms: (s.t_ms + cfg.duration_ms).min(seg_end),
            }
        })
        .filter(|p| p.end_ms > p.t_ms)
        .collect()
}

/// Ring alpha at `t` for a pulse (0..=opacity, linear fade-out).
pub fn pulse_alpha(p: &Pulse, t_ms: f64, opacity: f64) -> f64 {
    let span = (p.end_ms - p.t_ms).max(1e-6);
    let u = ((t_ms - p.t_ms) / span).clamp(0.0, 1.0);
    opacity * (1.0 - u)
}

/// Ring radius at `t`: ease-out expansion 0 → `radius_px`.
pub fn pulse_radius(p: &Pulse, t_ms: f64, radius_px: f64) -> f64 {
    let span = (p.end_ms - p.t_ms).max(1e-6);
    let u = ((t_ms - p.t_ms) / span).clamp(0.0, 1.0);
    radius_px * (1.0 - (1.0 - u) * (1.0 - u))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cursor::{CursorKind, CursorShape};
    use crate::timeline::resolve_segments;
    use crate::document::Segment;

    fn sample(t: f64, kind: CursorKind) -> CursorSampleRt {
        CursorSampleRt { t_ms: t, src_ms: t, x: 0.5, y: 0.5, kind, shape: CursorShape::Default }
    }

    fn cfg() -> ClickPulse {
        ClickPulse { enabled: true, radius_px: 24.0, duration_ms: 280.0, opacity: 0.35 }
    }

    #[test]
    fn down_samples_become_pulses_move_only_gives_none() {
        let plans = resolve_segments(&[Segment { id: "a".into(), start_ms: 0, end_ms: 5000, enabled: true }], 5000);
        let move_only = vec![sample(100.0, CursorKind::Move), sample(200.0, CursorKind::Move)];
        assert!(collect(&move_only, &plans, &cfg()).is_empty());
        let mixed = vec![sample(100.0, CursorKind::Down), sample(150.0, CursorKind::Up), sample(200.0, CursorKind::Move)];
        let pulses = collect(&mixed, &plans, &cfg());
        assert_eq!(pulses.len(), 1);
        assert_eq!(pulses[0].t_ms, 100.0);
        assert!((pulses[0].end_ms - 380.0).abs() < 1e-6);
    }

    #[test]
    fn pulse_clips_at_segment_end() {
        // Click at out 1900ms, segment ends 2000ms → pulse clipped to 100ms.
        let plans = resolve_segments(
            &[
                Segment { id: "a".into(), start_ms: 0, end_ms: 2000, enabled: true },
                Segment { id: "b".into(), start_ms: 4000, end_ms: 6000, enabled: true },
            ],
            6000,
        );
        let samples = vec![sample(1900.0, CursorKind::Down)];
        let pulses = collect(&samples, &plans, &cfg());
        assert_eq!(pulses.len(), 1);
        assert_eq!(pulses[0].end_ms, 2000.0, "clipped at segment boundary");
    }

    #[test]
    fn disabled_or_zero_duration_gives_none() {
        let plans = resolve_segments(&[Segment { id: "a".into(), start_ms: 0, end_ms: 1000, enabled: true }], 1000);
        let samples = vec![sample(100.0, CursorKind::Down)];
        let mut c = cfg();
        c.enabled = false;
        assert!(collect(&samples, &plans, &c).is_empty());
        c.enabled = true;
        c.duration_ms = 0.0;
        assert!(collect(&samples, &plans, &c).is_empty());
    }

    #[test]
    fn radius_and_alpha_curves() {
        let p = Pulse { t_ms: 0.0, x: 0.5, y: 0.5, end_ms: 100.0 };
        assert_eq!(pulse_radius(&p, 0.0, 10.0), 0.0);
        assert!((pulse_radius(&p, 100.0, 10.0) - 10.0).abs() < 1e-6);
        assert_eq!(pulse_alpha(&p, 0.0, 0.5), 0.5);
        assert_eq!(pulse_alpha(&p, 100.0, 0.5), 0.0);
        let mid = pulse_radius(&p, 50.0, 10.0);
        assert!(mid > 5.0 && mid < 10.0, "ease-out mid radius {mid}");
    }
}
