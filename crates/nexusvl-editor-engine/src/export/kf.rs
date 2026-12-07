//! Keyframe tracks → ffmpeg expressions (W-073-P3-EXPORT-KF).
//!
//! The doc model (`crate::keyframes`) stores keyframes on the clip's
//! CONTENT axis: `at` is absolute SOURCE-MEDIA time inside
//! `[src_in_ms, src_out_ms]`. The filter graph works in seconds, so
//! every animated param needs an explicit content-time expression:
//!
//! - video: `content = (T - t0) * speed + src_in` — `T` is the geq
//!   frame clock (output timeline, same clock as the overlay `t`);
//! - audio: `content = t * speed + src_in` — `t` is the stream clock
//!   after `asetpts=PTS-STARTPTS` (clip-local seconds).
//!
//! Rendered params (W-073-P3): `opacity` (video alpha), `volume` and
//! `gainDb` (audio gain). Every other keyframed param is reported by
//! the caller so the export warns instead of silently rendering the
//! static value.
//!
//! Easing: `linear` is exact. A bézier is approximated by a piecewise
//! linear curve with `EASING_SAMPLES` segments — ffmpeg expressions
//! have no bézier primitive.

use crate::keyframes::{Easing, KeyframeTrack};
use crate::time::ticks_to_seconds;

/// Linear samples used to approximate a non-linear easing.
const EASING_SAMPLES: usize = 8;

/// Keyframe params the export renders as an animation.
pub const RENDERED_PARAMS: &[&str] = &["opacity", "volume", "gainDb"];

/// Whether the export renders keyframes for `param`.
pub fn is_renderable(param: &str) -> bool {
    RENDERED_PARAMS.contains(&param)
}

/// Content-time expression (seconds) for a VIDEO chain.
///
/// `t_var` is the filter clock variable (`T` for geq), `t0_s` the
/// clip's output-timeline start, `speed` the playback rate and
/// `src_in_s` the source in-point in seconds.
pub fn video_content_time(t_var: &str, t0_s: f64, speed: f64, src_in_s: f64) -> String {
    format!("(({t_var}-{t0_s:.6})*{speed:.6}+{src_in_s:.6})")
}

/// Content-time expression (seconds) for an AUDIO chain (the stream
/// clock restarts at 0 after `asetpts=PTS-STARTPTS`).
pub fn audio_content_time(t_var: &str, speed: f64, src_in_s: f64) -> String {
    format!("({t_var}*{speed:.6}+{src_in_s:.6})")
}

/// ffmpeg expression for the track's value at content time `t_expr`.
///
/// `None` when the track has no keys — the caller then falls back to
/// the static field value.
pub fn value_expr(track: &KeyframeTrack, t_expr: &str) -> Option<String> {
    let keys: Vec<(f64, f64, &Easing)> = track
        .keys
        .iter()
        .map(|k| (ticks_to_seconds(k.at), k.value, &k.easing))
        .collect();
    if keys.is_empty() {
        return None;
    }
    if keys.len() == 1 {
        return Some(num(keys[0].1));
    }
    // Segments are evaluated from the last key backwards, each one
    // guarded by `if(lt(t, next_key_time), ...)`.
    let mut expr = num(keys[keys.len() - 1].1);
    for i in (0..keys.len() - 1).rev() {
        let (t0, v0, _) = keys[i];
        let (t1, v1, ease) = keys[i + 1];
        let seg = segment_expr(t0, v0, t1, v1, ease, t_expr);
        expr = format!("if(lt({t_expr},{:.6}),{seg},{expr})", t1);
    }
    Some(expr)
}

/// Expression for one key→key segment.
fn segment_expr(t0: f64, v0: f64, t1: f64, v1: f64, ease: &Easing, t_expr: &str) -> String {
    if matches!(ease, Easing::Linear) {
        let span = (t1 - t0).max(1e-9);
        return format!(
            "({}+({}-{})*min(max(({}-{})/{:.6},0),1))",
            num(v0),
            num(v1),
            num(v0),
            t_expr,
            num(t0),
            span
        );
    }
    // Non-linear easing: sample the eased progress and emit a piecewise
    // linear curve (ffmpeg expressions have no bézier primitive).
    let n = EASING_SAMPLES;
    let mut expr = String::new();
    for j in (0..n).rev() {
        let u0 = j as f64 / n as f64;
        let u1 = (j + 1) as f64 / n as f64;
        let sj0 = t0 + (t1 - t0) * u0;
        let sj1 = t0 + (t1 - t0) * u1;
        let vj0 = v0 + (v1 - v0) * ease.eval(u0);
        let vj1 = v0 + (v1 - v0) * ease.eval(u1);
        let piece = if j + 1 == n {
            num(vj1)
        } else {
            let d = (sj1 - sj0).max(1e-9);
            format!(
                "({}+({}-{})*min(max(({}-{})/{:.6},0),1))",
                num(vj0),
                num(vj1),
                num(vj0),
                t_expr,
                num(sj0),
                d
            )
        };
        if j + 1 == n {
            expr = piece;
        } else {
            expr = format!("if(lt({t_expr},{:.6}),{piece},{expr})", sj1);
        }
    }
    expr
}

/// Fixed-point number for ffmpeg expressions — no exponent notation
/// (ffmpeg expression syntax has none).
fn num(v: f64) -> String {
    if !v.is_finite() {
        return "0".to_string();
    }
    format!("{:.6}", v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keyframes::ClipKey;
    use crate::time::ms_to_ticks;

    fn track(param: &str, keys: &[(i64, f64)]) -> KeyframeTrack {
        KeyframeTrack {
            param: param.into(),
            keys: keys
                .iter()
                .map(|(at_ms, value)| ClipKey {
                    at: ms_to_ticks(*at_ms),
                    value: *value,
                    easing: Easing::LINEAR,
                })
                .collect(),
        }
    }

    #[test]
    fn single_key_is_constant() {
        let tr = track("opacity", &[(1_000, 0.5)]);
        let e = value_expr(&tr, "T").unwrap();
        assert!(!e.contains("if("), "{e}");
        assert!((eval(&e, 0.0) - 0.5).abs() < 1e-6);
    }

    #[test]
    fn empty_track_has_no_expression() {
        let tr = track("opacity", &[]);
        assert!(value_expr(&tr, "T").is_none());
    }

    #[test]
    fn linear_segment_interpolates_and_holds() {
        let tr = track("opacity", &[(1_000, 0.0), (3_000, 1.0)]);
        let e = value_expr(&tr, "T").unwrap();
        // The expression works in SECONDS (ticks → seconds).
        // Before the first key → first value.
        assert!((eval(&e, 0.0) - 0.0).abs() < 1e-4);
        // After the last key → last value.
        assert!((eval(&e, 9.0) - 1.0).abs() < 1e-4);
        // Midpoint (2.0 s of the 1.0 s → 3.0 s segment) → 0.5.
        assert!((eval(&e, 2.0) - 0.5).abs() < 1e-4, "{e}");
        // Quarter → 0.25.
        assert!((eval(&e, 1.5) - 0.25).abs() < 1e-4, "{e}");
    }

    #[test]
    fn bezier_is_approximated_and_monotonic() {
        let mut tr = track("opacity", &[(0, 0.0), (1_000, 1.0)]);
        tr.keys[1].easing = Easing::Bezier { x1: 0.42, y1: 0.0, x2: 0.58, y2: 1.0 };
        let e = value_expr(&tr, "T").unwrap();
        let mid = eval(&e, 0.5);
        assert!((mid - 0.5).abs() < 0.05, "mid={mid} expr={e}");
        // Ease-in-out stays monotonic across the segment.
        let mut last = -1.0;
        for i in 0..=10 {
            let v = eval(&e, i as f64 * 0.1);
            assert!(v >= last - 1e-6, "not monotonic at {i}: {v} < {last}");
            last = v;
        }
    }

    #[test]
    fn content_time_expressions() {
        // Video: output clock → source-media seconds.
        let v = video_content_time("T", 2.0, 1.0, 5.0);
        assert_eq!(v, "((T-2.000000)*1.000000+5.000000)");
        // Audio: stream clock → source-media seconds.
        let a = audio_content_time("t", 2.0, 1.0);
        assert_eq!(a, "(t*2.000000+1.000000)");
    }

    #[test]
    fn renderable_params() {
        assert!(is_renderable("opacity"));
        assert!(is_renderable("volume"));
        assert!(is_renderable("gainDb"));
        assert!(!is_renderable("transform.x"));
        assert!(!is_renderable("speed"));
    }

    // --- tiny evaluator for the ffmpeg expression subset -------------
    // Only the operators this module emits are supported: numbers,
    // + - * /, if(lt(a,b),c,d), min(a,b), max(a,b), parentheses.

    /// Evaluate `expr` with the clock variable `t` bound to `t_val`.
    fn eval(expr: &str, t_val: f64) -> f64 {
        let s = expr.replace('T', &format!("{t_val}"));
        let mut p = Parser { s: s.as_bytes(), i: 0 };
        let v = p.expr();
        assert_eq!(p.i, p.s.len(), "trailing input in {expr}");
        v
    }

    struct Parser<'a> {
        s: &'a [u8],
        i: usize,
    }

    impl<'a> Parser<'a> {
        fn ws(&mut self) {
            while self.i < self.s.len() && (self.s[self.i] as char).is_whitespace() {
                self.i += 1;
            }
        }

        fn eat(&mut self, lit: &str) -> bool {
            self.ws();
            if self.s[self.i..].starts_with(lit.as_bytes()) {
                self.i += lit.len();
                true
            } else {
                false
            }
        }

        fn expr(&mut self) -> f64 {
            let mut v = self.term();
            loop {
                self.ws();
                if self.i < self.s.len() && self.s[self.i] == b'+' {
                    self.i += 1;
                    v += self.term();
                } else if self.i < self.s.len() && self.s[self.i] == b'-' {
                    self.i += 1;
                    v -= self.term();
                } else {
                    return v;
                }
            }
        }

        fn term(&mut self) -> f64 {
            let mut v = self.factor();
            loop {
                self.ws();
                if self.i < self.s.len() && self.s[self.i] == b'*' {
                    self.i += 1;
                    v *= self.factor();
                } else if self.i < self.s.len() && self.s[self.i] == b'/' {
                    self.i += 1;
                    v /= self.factor();
                } else {
                    return v;
                }
            }
        }

        fn factor(&mut self) -> f64 {
            self.ws();
            if self.eat("if(lt(") {
                let a = self.expr();
                assert!(self.eat(","), "expected , in lt");
                let b = self.expr();
                assert!(self.eat(")"), "expected ) closing lt");
                assert!(self.eat(","), "expected , after lt");
                let c = self.expr();
                assert!(self.eat(","), "expected , in if");
                let d = self.expr();
                assert!(self.eat(")"), "expected ) in if");
                return if a < b { c } else { d };
            }
            if self.eat("min(") {
                let a = self.expr();
                assert!(self.eat(","), "expected , in min");
                let b = self.expr();
                assert!(self.eat(")"), "expected ) in min");
                return a.min(b);
            }
            if self.eat("max(") {
                let a = self.expr();
                assert!(self.eat(","), "expected , in max");
                let b = self.expr();
                assert!(self.eat(")"), "expected ) in max");
                return a.max(b);
            }
            if self.eat("(") {
                let v = self.expr();
                assert!(self.eat(")"), "expected )");
                return v;
            }
            // number
            let start = self.i;
            if self.i < self.s.len() && (self.s[self.i] == b'-' || self.s[self.i] == b'+') {
                self.i += 1;
            }
            while self.i < self.s.len()
                && ((self.s[self.i] as char).is_ascii_digit() || self.s[self.i] == b'.')
            {
                self.i += 1;
            }
            let text = std::str::from_utf8(&self.s[start..self.i]).unwrap();
            text.parse::<f64>().expect("number")
        }
    }
}
