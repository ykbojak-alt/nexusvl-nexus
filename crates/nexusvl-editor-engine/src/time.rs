//! Integer tick timebase (W-073-P2a groundwork — Concat
//! `concat-doc/time.rs` port, see `D:\research\concat-spec\14-time-model.md`).
//!
//! Helpers only: every existing call site still speaks milliseconds.
//! When the timeline core migrates (P2b+), positions/lengths become
//! [`Tick`]/[`TickDur`] integers and these conversions are the boundary.
//!
//! `TICKS_PER_SECOND = 705_600_000` is divisible by every common frame
//! rate (24/25/30/50/60/120), by 1000/1001-slowed rates, and by the
//! common audio sample rates — one frame and one sample are always a
//! whole number of ticks, so cuts land exactly on frame edges and sums
//! never drift (unlike seconds-as-fraction).

/// Ticks per second — Concat's base time unit.
pub const TICKS_PER_SECOND: i64 = 705_600_000;

/// Document-time bound, ~a century either way (Concat `TICK_LIMIT`).
pub const TICK_LIMIT: i64 = 100 * 366 * 86_400 * TICKS_PER_SECOND;

/// Ticks per millisecond — exact: `TICKS_PER_SECOND` is divisible by 1000.
pub const TICKS_PER_MS: i64 = TICKS_PER_SECOND / 1_000;

/// A position on the timeline (Concat `Tick`). Add/subtract only with
/// [`TickDur`] values; two places can't be added.
pub type Tick = i64;

/// A distance/length in ticks (Concat `TickDur`/`TickLen`).
pub type TickDur = i64;

/// Milliseconds → ticks. Exact: every whole ms is `TICKS_PER_MS` ticks.
/// Saturates at `i64::MAX` for absurd inputs (ms values are `i64`-bounded
/// far below overflow anyway: `i64::MAX / TICKS_PER_MS ≈ 1.3e13 ms`).
pub fn ms_to_ticks(ms: i64) -> Tick {
    ms.saturating_mul(TICKS_PER_MS)
}

/// Ticks → milliseconds, rounding toward −inf — Concat's single
/// `rescale` rounding rule, so frame edges never land "near" a tick.
pub fn ticks_to_ms(ticks: Tick) -> i64 {
    // div_euclid by a positive divisor is floor division, including
    // for negative ticks.
    ticks.div_euclid(TICKS_PER_MS)
}

/// Ticks → seconds as f64 — interop with the existing float pipelines
/// (ffmpeg trims, UI math). Lossy by design; prefer [`ticks_to_ms`] when
/// ms precision suffices.
pub fn ticks_to_seconds(ticks: Tick) -> f64 {
    ticks as f64 / TICKS_PER_SECOND as f64
}

/// Seconds → ticks, rounding toward −inf (same rule as [`ticks_to_ms`]).
/// f64 can't represent every tick exactly past ~147 days of timeline —
/// that bound is documented upstream; document times stay far below it.
pub fn seconds_to_ticks(seconds: f64) -> Tick {
    if !seconds.is_finite() {
        return if seconds.is_sign_negative() { i64::MIN } else { i64::MAX };
    }
    (seconds * TICKS_PER_SECOND as f64).floor() as i64
}

/// Frame rate as a rational `num/den` in lowest terms (Concat `Rate`).
/// Sample rates are rates too (`Rate::new(48_000, 1)`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rate {
    pub num: u32,
    pub den: u32,
}

fn gcd_u32(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a.max(1)
}

impl Rate {
    /// Reduced `num/den` rate; `None` when `den == 0` or `num == 0`.
    pub fn new(num: u32, den: u32) -> Option<Rate> {
        if num == 0 || den == 0 {
            return None;
        }
        let g = gcd_u32(num, den);
        Some(Rate { num: num / g, den: den / g })
    }

    /// Map a decimal fps to the exact rational (Concat `from_decimal`
    /// table): the 1001-slowed broadcast rates first, then the
    /// thousandth for everything else.
    pub fn from_fps(fps: f64) -> Option<Rate> {
        if !fps.is_finite() || fps <= 0.0 {
            return None;
        }
        for (d, n, den) in [
            (23.976_f64, 24_000_u32, 1_001_u32),
            (23.98, 24_000, 1_001),
            (29.97, 30_000, 1_001),
            (47.952, 48_000, 1_001),
            (47.95, 48_000, 1_001),
            (59.94, 60_000, 1_001),
            (119.88, 120_000, 1_001),
        ] {
            if (fps - d).abs() < 0.001 {
                return Rate::new(n, den);
            }
        }
        // Thousandth rounding: 29.97 already handled; e.g. 24.5 → 49/2.
        let milli = (fps * 1000.0).round();
        if milli <= 0.0 || milli > u32::MAX as f64 {
            return None;
        }
        Rate::new(milli as u32, 1000)
    }

    /// `frame_start(k) = floor(k · TPS · den / num)` — the frame grid is
    /// a pure function of the rate; nothing is stored. i128 math keeps
    /// the product exact for any in-limit frame index.
    pub fn frame_start_tick(&self, frame: i64) -> Tick {
        let n = frame as i128 * TICKS_PER_SECOND as i128 * self.den as i128;
        n.div_euclid(self.num as i128) as i64
    }

    /// Frame containing `tick`: the last frame whose start ≤ tick
    /// (floor of the inverse grid map).
    pub fn frame_at_tick(&self, tick: Tick) -> i64 {
        let n = tick as i128 * self.num as i128;
        n.div_euclid(TICKS_PER_SECOND as i128 * self.den as i128) as i64
    }

    /// Frame length in ticks when every frame is equal — `Some` only
    /// when `TPS·den` divides evenly by `num`. All named video rates
    /// (incl. 1001-slowed NTSC) are exact; rates like `11/1` are not —
    /// their frames alternate ±1 tick via the pure grid functions.
    pub fn frame_len_ticks(&self) -> Option<TickDur> {
        let n = TICKS_PER_SECOND as i128 * self.den as i128;
        let d = self.num as i128;
        (n % d == 0).then_some((n / d) as i64)
    }
}

// Named rates (Concat `time.rs` consts).
pub const FPS_24: Rate = Rate { num: 24, den: 1 };
pub const FPS_25: Rate = Rate { num: 25, den: 1 };
pub const FPS_30: Rate = Rate { num: 30, den: 1 };
pub const FPS_50: Rate = Rate { num: 50, den: 1 };
pub const FPS_60: Rate = Rate { num: 60, den: 1 };
pub const FPS_120: Rate = Rate { num: 120, den: 1 };
/// 24000/1001 ≈ 23.976 — film/NTSC film rate.
pub const FILM_NTSC: Rate = Rate { num: 24_000, den: 1_001 };
/// 25/1 — PAL.
pub const PAL: Rate = Rate { num: 25, den: 1 };
/// 30000/1001 ≈ 29.97 — NTSC broadcast.
pub const NTSC_30: Rate = Rate { num: 30_000, den: 1_001 };
/// 60000/1001 ≈ 59.94.
pub const NTSC_60: Rate = Rate { num: 60_000, den: 1_001 };
/// 60000/1001 ≈ 59.94 (Concat `FPS_59_94`).
pub const FPS_59_94: Rate = Rate { num: 60_000, den: 1_001 };
/// 120000/1001 ≈ 119.88.
pub const FPS_119_88: Rate = Rate { num: 120_000, den: 1_001 };
/// Audio sample rates are rates too (Concat `Rate::hz`).
pub const HZ_44_100: Rate = Rate { num: 44_100, den: 1 };
pub const HZ_48_000: Rate = Rate { num: 48_000, den: 1 };
pub const HZ_96_000: Rate = Rate { num: 96_000, den: 1 };
pub const HZ_192_000: Rate = Rate { num: 192_000, den: 1 };

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ms_tick_roundtrip_is_exact() {
        for ms in [0i64, 1, 999, 1_000, 16_667, 3_600_000, TICK_LIMIT / TICKS_PER_MS] {
            assert_eq!(ticks_to_ms(ms_to_ticks(ms)), ms, "ms={ms}");
        }
    }

    #[test]
    fn tick_ms_floor_rounding() {
        // 1 tick is ~1.4 ns — far below a ms; sub-ms ticks floor to the
        // containing ms (Concat rescale rule, toward −inf).
        assert_eq!(ticks_to_ms(0), 0);
        assert_eq!(ticks_to_ms(TICKS_PER_MS - 1), 0);
        assert_eq!(ticks_to_ms(TICKS_PER_MS), 1);
        assert_eq!(ticks_to_ms(TICKS_PER_MS + 1), 1);
        // Negative ticks floor toward −inf, not toward zero.
        assert_eq!(ticks_to_ms(-1), -1);
        assert_eq!(ticks_to_ms(-TICKS_PER_MS), -1);
        assert_eq!(ticks_to_ms(-TICKS_PER_MS - 1), -2);
    }

    #[test]
    fn seconds_tick_floor_rounding() {
        assert_eq!(seconds_to_ticks(1.0), TICKS_PER_SECOND);
        assert_eq!(seconds_to_ticks(0.5), TICKS_PER_SECOND / 2);
        assert_eq!(ticks_to_seconds(TICKS_PER_SECOND), 1.0);
        assert!(seconds_to_ticks(f64::NAN) == i64::MAX || seconds_to_ticks(f64::NAN) == i64::MIN);
    }

    #[test]
    fn integer_frame_rates_have_exact_frame_ticks() {
        // The reason 705_600_000 was chosen: whole frames at all these
        // rates (and at 1000/1001-slowed rates, tested below).
        for rate in [FPS_24, FPS_25, FPS_30, FPS_50, FPS_60, FPS_120, PAL] {
            let len = rate.frame_len_ticks().expect("integer rate divides TPS");
            assert_eq!(rate.frame_start_tick(1), len, "rate {rate:?}");
            assert_eq!(rate.frame_start_tick(2), 2 * len);
        }
    }

    #[test]
    fn ntsc_rates_frame_grid() {
        // 30000/1001: 705600000·1001/30000 = 23543520 exactly, so NTSC
        // frames are equal-length in ticks too — only exotic rates
        // (e.g. 11/1) get the alternating ±1-tick grid.
        let r = NTSC_30;
        assert_eq!(r.frame_len_ticks(), Some(23_543_520));
        // First frames: starts must be non-decreasing and ~33.37ms apart.
        let s0 = r.frame_start_tick(0);
        let s1 = r.frame_start_tick(1);
        let s2 = r.frame_start_tick(2);
        assert!(s1 > s0 && s2 > s1);
        let approx_ms = (s2 - s0) as f64 / TICKS_PER_MS as f64;
        assert!((approx_ms - 66.733).abs() < 0.01, "approx_ms={approx_ms}");
        // frame_at_tick inverts the grid.
        assert_eq!(r.frame_at_tick(s1), 1);
        assert_eq!(r.frame_at_tick(s1 + 1), 1);
        assert_eq!(r.frame_at_tick(s2), 2);
    }

    #[test]
    fn film_ntsc_rate() {
        // 24000/1001 ≈ 23.976 — also an exact frame length in ticks.
        let r = FILM_NTSC;
        assert_eq!(r.frame_len_ticks(), Some(29_429_400));
        assert!(r.frame_start_tick(1) > r.frame_start_tick(0));
        assert_eq!(r.frame_at_tick(r.frame_start_tick(10)), 10);
    }

    #[test]
    fn audio_rates_are_integral() {
        for r in [HZ_44_100, HZ_48_000, HZ_96_000, HZ_192_000] {
            assert!(r.frame_len_ticks().is_some(), "rate {r:?}");
        }
    }

    #[test]
    fn rate_from_fps_table() {
        assert_eq!(Rate::from_fps(24.0), Some(Rate::new(24, 1).unwrap()));
        assert_eq!(Rate::from_fps(29.97), Some(Rate::new(30_000, 1_001).unwrap()));
        assert_eq!(Rate::from_fps(23.976), Some(Rate::new(24_000, 1_001).unwrap()));
        assert_eq!(Rate::from_fps(23.98), Rate::from_fps(23.976));
        assert_eq!(Rate::from_fps(59.94), Some(NTSC_60));
        assert_eq!(Rate::from_fps(120.0), Some(Rate::new(120, 1).unwrap()));
        // Thousandth fallback: 24.5 → 49/2.
        assert_eq!(Rate::from_fps(24.5), Rate::new(49, 2));
        assert_eq!(Rate::from_fps(0.0), None);
        assert_eq!(Rate::from_fps(-24.0), None);
        assert_eq!(Rate::from_fps(f64::NAN), None);
    }

    #[test]
    fn rate_reduces_to_lowest_terms() {
        assert_eq!(Rate::new(50, 2), Some(Rate { num: 25, den: 1 }));
        assert_eq!(Rate::new(30_000, 1_001), Some(Rate { num: 30_000, den: 1_001 }));
        assert_eq!(Rate::new(0, 1), None);
        assert_eq!(Rate::new(1, 0), None);
    }

    #[test]
    fn tick_limit_is_century_scale() {
        // ~100 years of ticks — Concat's document bound.
        let years = TICK_LIMIT as f64 / TICKS_PER_SECOND as f64 / (366.0 * 86_400.0);
        assert!((years - 100.0).abs() < 0.01, "years={years}");
        assert!(TICK_LIMIT < i64::MAX);
    }
}
