//! Per-clip keyframe doc model (W-073-P3-ENGINE) — port of Concat
//! `concat-doc/model/animated.rs` (`D:\research\concat-spec\11-doc-model.md`).
//!
//! One [`KeyframeTrack`] per animatable parameter on a [`TrackClip`]:
//! a dotted `param` path plus ordered [`ClipKey`]s on the clip's CONTENT
//! axis (absolute source-media ticks — trimming/moving the clip leaves
//! keys in its picture, same rule as Concat items).
//!
//! This wave ships the document model + sampling only; the P3 UI
//! (diamonds/dopesheet) and animated-render consumers come later.

use crate::time::Tick;
use serde::{Deserialize, Serialize};

/// How a key is approached from the key before it — Concat `Ease`.
///
/// Wire shape is internally tagged: `{"type":"linear"}`,
/// `{"type":"bezier","x1":..,"y1":..,"x2":..,"y2":..}` or
/// `{"type":"unknown","raw":"…"}` (forward-compat — unknown easings are
/// preserved verbatim, Concat `Unknown(Raw)` tolerance).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Easing {
    /// Straight line — sugar for `bezier(0,0,1,1)`.
    Linear,
    /// Cubic Bézier from (0,0) to (1,1) through two control points, as
    /// CSS timing functions: `x` = time across, `y` = progress up.
    /// Every coordinate is 0..=1 and `x1`/`x2` keep time monotonic.
    Bezier { x1: f64, y1: f64, x2: f64, y2: f64 },
    /// An easing this build does not know — raw text preserved.
    Unknown { raw: String },
}

impl Default for Easing {
    fn default() -> Self {
        Easing::Linear
    }
}

impl Easing {
    /// Straight line.
    pub const LINEAR: Easing = Easing::Linear;

    /// Evaluate progress `t` (0..=1, clamped) → eased progress.
    /// `Unknown` falls back to linear (documented degradation).
    pub fn eval(&self, t: f64) -> f64 {
        match self {
            Easing::Linear => t.clamp(0.0, 1.0),
            Easing::Bezier { x1, y1, x2, y2 } => {
                cubic_bezier(*x1, *y1, *x2, *y2, t.clamp(0.0, 1.0))
            }
            Easing::Unknown { .. } => t.clamp(0.0, 1.0),
        }
    }

    /// Whether the control points satisfy the document rules
    /// (all four coordinates within 0..=1; `x` additionally bounded so
    /// time can't run backwards — the 0..=1 range already guarantees it).
    pub fn points_ok(&self) -> bool {
        match self {
            Easing::Linear => true,
            Easing::Bezier { x1, y1, x2, y2 } => [*x1, *y1, *x2, *y2]
                .iter()
                .all(|v| v.is_finite() && (0.0..=1.0).contains(v)),
            Easing::Unknown { .. } => true,
        }
    }
}

/// One key: value at one content tick, and how it is reached from the
/// key before (Concat `Key`; the first key's easing is kept, not read).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipKey {
    /// Position on the clip's CONTENT axis — ticks of absolute
    /// source-media time (see [`crate::document::TrackClip::keyframes`]).
    pub at: Tick,
    /// The keyed value. Always `f64`; bool params key as 0.0/1.0.
    pub value: f64,
    /// Approach easing from the previous key.
    #[serde(default)]
    pub easing: Easing,
}

/// A per-param keyframe track on a clip (Concat `Animated<T>` flattened:
/// the static field on [`crate::document::TrackClip`] is the fallback
/// "value without keys" — clearing a track's keys returns the param to
/// its constant, same as Concat).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyframeTrack {
    /// Dotted param path, e.g. `"opacity"`, `"volume"`, `"gainDb"`,
    /// `"speed"`, `"transform.x"`, `"crop.left"`, `"fadeInMs"`,
    /// `"flipH"`, `"flipV"`. Unknown params are preserved verbatim
    /// (forward-compat — a newer build's param survives our round-trip).
    pub param: String,
    /// Keys ordered by `at`, strictly increasing, unique ticks
    /// (enforced by [`crate::document::RenderDocument::validate`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<ClipKey>,
}

impl KeyframeTrack {
    /// Value at content tick `at`: holds the first key's value before
    /// the first key and the last key's after the last; between keys it
    /// lerps `prev → next` through `next.easing`.
    /// `None` when the track has no keys.
    pub fn sample(&self, at: Tick) -> Option<f64> {
        let keys = &self.keys;
        if keys.is_empty() {
            return None;
        }
        if at <= keys[0].at {
            return Some(keys[0].value);
        }
        let last = keys.len() - 1;
        if at >= keys[last].at {
            return Some(keys[last].value);
        }
        // Binary search: first key with at > target is the segment end.
        let hi = keys.partition_point(|k| k.at <= at);
        let (a, b) = (&keys[hi - 1], &keys[hi]);
        let span = (b.at - a.at) as f64;
        if span <= 0.0 {
            return Some(b.value);
        }
        let t = ((at - a.at) as f64 / span).clamp(0.0, 1.0);
        let e = b.easing.eval(t);
        Some(a.value + (b.value - a.value) * e)
    }
}

/// Sample `param` across a clip's keyframe tracks.
pub fn sample_param(tracks: &[KeyframeTrack], param: &str, at: Tick) -> Option<f64> {
    tracks.iter().find(|t| t.param == param)?.sample(at)
}

/// Cubic-bézier evaluation: solve `x(u) = t` for `u` (Newton with
/// bisection fallback), then return `y(u)`. Control points are clamped
/// to 0..=1 by [`Easing::points_ok`]; non-finite input yields `t`.
fn cubic_bezier(x1: f64, y1: f64, x2: f64, y2: f64, t: f64) -> f64 {
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    // Polynomial coefficients for B(t) = 3(1-t)²t·c1 + 3(1-t)t²·c2 + t³.
    let cx = 3.0 * x1;
    let bx = 3.0 * (x2 - x1) - cx;
    let ax = 1.0 - cx - bx;
    let cy = 3.0 * y1;
    let by = 3.0 * (y2 - y1) - cy;
    let ay = 1.0 - cy - by;
    let x = |u: f64| ((ax * u + bx) * u + cx) * u;
    let y = |u: f64| ((ay * u + by) * u + cy) * u;
    let dx = |u: f64| (3.0 * ax * u + 2.0 * bx) * u + cx;

    // Newton–Raphson from t, ~8 iterations; fall back to bisection when
    // the slope flattens (e.g. ease-in-out cusps).
    let mut u = t;
    for _ in 0..8 {
        let err = x(u) - t;
        if err.abs() < 1e-6 {
            return y(u).clamp(0.0, 1.0);
        }
        let d = dx(u);
        if d.abs() < 1e-6 {
            break;
        }
        u -= err / d;
    }
    // Bisection on [0,1] — x(u) is monotonic for x1,x2 ∈ [0,1].
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    for _ in 0..32 {
        let mid = (lo + hi) / 2.0;
        if x(mid) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    y((lo + hi) / 2.0).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::{ms_to_ticks, TICKS_PER_MS};

    fn key(at_ms: i64, value: f64) -> ClipKey {
        ClipKey { at: ms_to_ticks(at_ms), value, easing: Easing::LINEAR }
    }

    #[test]
    fn easing_linear_and_endpoints() {
        assert_eq!(Easing::LINEAR.eval(0.25), 0.25);
        assert_eq!(Easing::LINEAR.eval(-1.0), 0.0);
        assert_eq!(Easing::LINEAR.eval(2.0), 1.0);
        // Any bezier still hits the endpoints.
        let ease_in = Easing::Bezier { x1: 0.42, y1: 0.0, x2: 1.0, y2: 1.0 };
        assert!((ease_in.eval(0.0) - 0.0).abs() < 1e-6);
        assert!((ease_in.eval(1.0) - 1.0).abs() < 1e-6);
        // ease-in (slow start): mid-progress is BELOW linear.
        assert!(ease_in.eval(0.5) < 0.5);
        // ease-out (fast start): mid-progress is ABOVE linear.
        let ease_out = Easing::Bezier { x1: 0.0, y1: 0.0, x2: 0.58, y2: 1.0 };
        assert!(ease_out.eval(0.5) > 0.5);
        // ease-in-out symmetric: eval(0.5) ≈ 0.5.
        let io = Easing::Bezier { x1: 0.42, y1: 0.0, x2: 0.58, y2: 1.0 };
        assert!((io.eval(0.5) - 0.5).abs() < 0.02);
    }

    #[test]
    fn easing_unknown_falls_back_to_linear() {
        let u = Easing::Unknown { raw: "spring(0.5)".into() };
        assert_eq!(u.eval(0.3), 0.3);
        assert!(u.points_ok());
    }

    #[test]
    fn points_ok_rejects_out_of_range() {
        assert!(!Easing::Bezier { x1: -0.1, y1: 0.0, x2: 1.0, y2: 1.0 }.points_ok());
        assert!(!Easing::Bezier { x1: 0.0, y1: 0.0, x2: 1.0, y2: 1.5 }.points_ok());
        assert!(Easing::Bezier { x1: 0.0, y1: 0.0, x2: 1.0, y2: 1.0 }.points_ok());
    }

    #[test]
    fn sample_holds_edges_and_interpolates() {
        let tr = KeyframeTrack {
            param: "opacity".into(),
            keys: vec![
                ClipKey { at: ms_to_ticks(1_000), value: 0.0, easing: Easing::LINEAR },
                ClipKey {
                    at: ms_to_ticks(3_000),
                    value: 1.0,
                    easing: Easing::Bezier { x1: 0.0, y1: 0.0, x2: 1.0, y2: 1.0 },
                },
            ],
        };
        assert_eq!(tr.sample(ms_to_ticks(500)), Some(0.0)); // before → first
        assert_eq!(tr.sample(ms_to_ticks(5_000)), Some(1.0)); // after → last
        // Midpoint of a linear-equivalent bezier ≈ 0.5.
        let mid = tr.sample(ms_to_ticks(2_000)).unwrap();
        assert!((mid - 0.5).abs() < 0.05, "mid={mid}");
        // Quarter point ≈ 0.25.
        let q = tr.sample(ms_to_ticks(1_500)).unwrap();
        assert!((q - 0.25).abs() < 0.08, "q={q}");
        assert!(KeyframeTrack { param: "x".into(), keys: vec![] }.sample(0).is_none());
    }

    #[test]
    fn sample_param_finds_track() {
        let tracks = vec![
            KeyframeTrack { param: "opacity".into(), keys: vec![key(0, 0.5)] },
            KeyframeTrack { param: "volume".into(), keys: vec![key(0, 2.0)] },
        ];
        assert_eq!(sample_param(&tracks, "volume", 0), Some(2.0));
        assert_eq!(sample_param(&tracks, "missing", 0), None);
        let _ = TICKS_PER_MS; // silence unused-import lint if cfg changes
    }

    #[test]
    fn serde_round_trip() {
        let tr = KeyframeTrack {
            param: "transform.x".into(),
            keys: vec![
                ClipKey { at: 705_600_000, value: 12.5, easing: Easing::LINEAR },
                ClipKey {
                    at: 1_411_200_000,
                    value: -3.0,
                    easing: Easing::Bezier { x1: 0.25, y1: 0.1, x2: 0.25, y2: 1.0 },
                },
                ClipKey { at: 2_116_800_000, value: 0.0, easing: Easing::Unknown { raw: "back".into() } },
            ],
        };
        let j = serde_json::to_string(&tr).unwrap();
        let back: KeyframeTrack = serde_json::from_str(&j).unwrap();
        assert_eq!(tr, back);
        // Wire shape spot-checks.
        assert!(j.contains("\"param\":\"transform.x\""));
        assert!(j.contains("\"type\":\"bezier\""));
        assert!(j.contains("\"type\":\"unknown\""));
        assert!(j.contains("\"raw\":\"back\""));
        // Defaults: missing easing → linear; missing keys → empty.
        let min: KeyframeTrack =
            serde_json::from_str(r#"{"param":"opacity","keys":[{"at":1,"value":0.5}]}"#).unwrap();
        assert_eq!(min.keys[0].easing, Easing::Linear);
    }
}
