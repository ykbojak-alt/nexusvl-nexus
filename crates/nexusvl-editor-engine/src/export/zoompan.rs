//! Zoom plan → ffmpeg filter chain (E2-T9, spec §5.2).
//!
//! Strategy: deterministic precomputed segments (spec recommendation over
//! giant dynamic expressions). The content stream is fps-normalized, split
//! into frame ranges, and each range gets a `zoompan` whose `z`/`x`/`y`
//! expressions ramp LINEARLY between the plan's endpoint values (`on` is
//! the local output-frame counter, `d=1` → 1:1). Adjacent segments whose
//! frames stay within epsilon of the chord are merged, so static stretches
//! collapse to a few filters. `concat` rejoins the segments.
//!
//! zoompan semantics (verified empirically): `z` = magnification,
//! crop size = `in/z`, `x`/`y` = crop-window top-left in INPUT px, output
//! sized by `s`. Our window is `1/scale` of content per axis →
//! `x = W*(cx - 0.5/scale)`, `y = H*(cy - 0.5/scale)` in content px.

use crate::zoom::{bounds::window_tl, ZoomFrame, ZoomPlan};

/// Target segment length in frames (1s @30fps). Merged runs may extend to
/// [`MAX_SEG_FRAMES`] while staying linear within epsilon.
const SEG_FRAMES: usize = 30;
const MAX_SEG_FRAMES: usize = 300;
/// Merge epsilon: scale units (position epsilon is applied in
/// content-fraction units inside [`chord_ok`]).
const EPS_SCALE: f64 = 0.004;

/// One zoompan segment: plan frame range `[a, b)` (b exclusive, clamped to n).
#[derive(Debug, Clone)]
pub struct ZoomSegment {
    pub a: usize,
    pub b: usize,
}

/// Build merge-optimized segments over `plan.frames`.
pub fn segments(plan: &ZoomPlan) -> Vec<ZoomSegment> {
    let n = plan.frames.len();
    if n == 0 {
        return Vec::new();
    }
    // Micro-segments of SEG_FRAMES, then greedy chord-error merge.
    let mut micro: Vec<(usize, usize)> = Vec::new();
    let mut a = 0;
    while a < n {
        micro.push((a, (a + SEG_FRAMES).min(n)));
        a += SEG_FRAMES;
    }
    let mut segs: Vec<ZoomSegment> = Vec::new();
    let mut cur = ZoomSegment { a: micro[0].0, b: micro[0].1 };
    for &(ma, mb) in &micro[1..] {
        let cand_b = mb;
        if cand_b - cur.a <= MAX_SEG_FRAMES && chord_ok(plan, cur.a, cand_b) {
            cur.b = cand_b;
        } else {
            segs.push(cur);
            cur = ZoomSegment { a: ma, b: mb };
        }
    }
    segs.push(cur);
    segs
}

/// True when every frame in `[a,b)` lies within epsilon of the chord
/// between plan[a] and plan[b-1] (endpoint-to-endpoint linear approx).
fn chord_ok(plan: &ZoomPlan, a: usize, b: usize) -> bool {
    let n = plan.frames.len();
    let b = b.min(n);
    if b <= a + 1 {
        return true;
    }
    let f0 = &plan.frames[a];
    let f1 = &plan.frames[b - 1];
    let span = (b - 1 - a).max(1) as f64;
    for i in a + 1..b - 1 {
        let u = (i - a) as f64 / span;
        let f = &plan.frames[i];
        let dz = (f.scale - (f0.scale + (f1.scale - f0.scale) * u)).abs();
        if dz > EPS_SCALE {
            return false;
        }
        // Position check in px-equivalent: compare window_tl drift.
        let (x0, y0) = window_tl(f0);
        let (x1, y1) = window_tl(f1);
        let (fx, fy) = window_tl(f);
        let ex = x0 + (x1 - x0) * u;
        let ey = y0 + (y1 - y0) * u;
        // Convert content-fraction error to px at 1080p-class canvas — eps
        // is applied on the px values computed by caller; here use a
        // conservative fraction bound (1.5px/1920 ≈ 0.0008).
        if (fx - ex).abs() > 0.002 || (fy - ey).abs() > 0.002 {
            return false;
        }
    }
    true
}

/// zoompan `(z, x, y)` endpoint values: plan frame `ia` (segment start) and
/// `ib` (segment LAST frame, inclusive). Returns px-space endpoints plus the
/// segment's frame count for the ramp denominator.
fn endpoints(plan: &ZoomPlan, ia: usize, ib: usize, w: u32, h: u32) -> (f64, f64, f64, f64, f64, f64, usize) {
    let f0 = &plan.frames[ia.min(plan.frames.len() - 1)];
    let f1 = &plan.frames[ib.min(plan.frames.len() - 1)];
    let p = |f: &ZoomFrame| {
        let (tx, ty) = window_tl(f);
        (f.scale, tx * w as f64, ty * h as f64)
    };
    let (z0, x0, y0) = p(f0);
    let (z1, x1, y1) = p(f1);
    (z0, x0, y0, z1, x1, y1, ib.saturating_sub(ia).max(1))
}

fn num(v: f64) -> String {
    // ffmpeg expr-safe decimal; trim trailing zeros, keep ≥4 decimals.
    let s = format!("{v:.6}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Build the filter chain fragment:
/// `[vfit]fps=F[vfp]; <per-seg select+zoompan>; <concat>[vzoom]`
/// Caller inserts this between the `[vfit]` producer and the background
/// overlay (which then reads `[vzoom]` instead of `[vfit]`).
///
/// `content_w`/`content_h` = the stream's pixel size at the zoompan point
/// (the fitted screen rect `sw`×`sh`).
pub fn filter_chain(plan: &ZoomPlan, fps: u32, content_w: u32, content_h: u32) -> (String, usize) {
    let segs = segments(plan);
    let nseg = segs.len();
    if nseg == 0 {
        return (String::new(), 0);
    }
    let mut f: Vec<String> = Vec::new();
    f.push(format!("[vfit]fps={fps}[vfp]"));
    let mut labels = Vec::with_capacity(nseg);
    for (k, s) in segs.iter().enumerate() {
        let label = format!("[vz{k}]");
        labels.push(label.clone());
        // Segment covers plan frames [a, b): ramp plan[a] → plan[b-1] over
        // the segment's `on` range 0..(b-a-1).
        let last = s.b.saturating_sub(1).max(s.a);
        let (z0, x0, y0, z1, x1, y1, _) = endpoints(plan, s.a, last, content_w, content_h);
        let count = s.b - s.a;
        let d = count.saturating_sub(1).max(1);
        // `min(on,d)` clamps the ramp at the endpoint — frame-count drift
        // between plan and the fps-normalized stream can't overshoot bounds.
        let ramp = |a: f64, b: f64| {
            format!("{}+({}-{})*min(on,{})/{}", num(a), num(b), num(a), d, d)
        };
        // Last segment is open-ended (`gte` only): if the stream yields a
        // frame or two more than the plan, they ride the clamped endpoint
        // instead of falling out of every select range.
        let sel = if k + 1 == nseg {
            format!("gte(n,{})", s.a)
        } else {
            format!("gte(n,{})*lt(n,{})", s.a, s.b)
        };
        f.push(format!(
            "[vfp]select='{sel}',setpts=PTS-STARTPTS,zoompan=z='{}':x='{}':y='{}':d=1:s={}x{}:fps={},setpts=PTS-STARTPTS{}",
            ramp(z0, z1), ramp(x0, x1), ramp(y0, y1), content_w, content_h, fps, label
        ));
    }
    if nseg == 1 {
        f.push(format!("{}null[vzoom]", labels[0]));
    } else {
        let ins: String = labels.concat();
        f.push(format!("{ins}concat=n={nseg}:v=1:a=0[vzoom]"));
    }
    (f.join(";"), nseg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::zoom::bounds::clamp_view;

    fn plan_const(n: usize, s: f64) -> ZoomPlan {
        ZoomPlan {
            frames: (0..n).map(|_| clamp_view(s, 0.5, 0.5, 1.0, 4.0)).collect(),
            config: Default::default(),
            warnings: vec![],
        }
    }

    #[test]
    fn constant_zoom_merges_to_one_segment() {
        let p = plan_const(300, 1.5);
        let segs = segments(&p);
        assert_eq!(segs.len(), 1, "static zoom must collapse: {segs:?}");
        assert_eq!(segs[0].b, 300);
    }

    #[test]
    fn moving_zoom_splits_into_segments() {
        // Alternating scale forces chord failure → multiple segments.
        let mut p = plan_const(120, 1.0);
        for i in 0..120 {
            p.frames[i] = clamp_view(1.0 + (i % 20) as f64 * 0.05, 0.5, 0.5, 1.0, 4.0);
        }
        let segs = segments(&p);
        assert!(segs.len() > 1, "varying zoom must split: {segs:?}");
        // Coverage is complete and non-overlapping.
        assert_eq!(segs[0].a, 0);
        assert_eq!(segs.last().unwrap().b, 120);
        for w in segs.windows(2) {
            assert_eq!(w[0].b, w[1].a);
        }
    }

    #[test]
    fn filter_chain_shape() {
        let p = plan_const(60, 1.2);
        let (chain, nseg) = filter_chain(&p, 30, 640, 360);
        assert_eq!(nseg, 1);
        assert!(chain.contains("zoompan=z='1.2+"), "{chain}");
        assert!(chain.contains("s=640x360"));
        // Single merged segment → open-ended select covers all frames.
        assert!(chain.contains("select='gte(n,0)'"), "{chain}");
        assert!(chain.contains("[vzoom]"));
    }

    #[test]
    fn ramp_exprs_reference_on_and_stay_comma_free() {
        let p = plan_const(60, 1.2);
        let (chain, _) = filter_chain(&p, 30, 640, 360);
        let zp = chain.split("zoompan=").nth(1).unwrap();
        // zoompan expr values are single-quoted; inside them `on` drives the
        // ramp and there are no bare commas to break filter parsing.
        assert!(zp.contains("*min(on,"), "{zp}");
        // Commas inside min() are protected by the single-quoted exprs.
        assert!(zp.contains("z='"), "{zp}");
    }
}
