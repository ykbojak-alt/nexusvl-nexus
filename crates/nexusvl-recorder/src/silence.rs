//! Silence-cut helpers (W-070.20): merge detected silence ranges into
//! timeline keep-segments and ripple every layers.json clip onto the
//! compressed output timeline.
//!
//! Time space: clip `timelineStartMs`/segment `start_ms`/`end_ms` are all
//! in the project's source-timeline ms. For every project the app
//! produces the segment list is a single `[0, duration]` range, so
//! source ms == output ms and the math below is exact. Projects that
//! already carry custom multi-segment timelines are still handled
//! consistently (clips are treated as source-timeline positions — the
//! same assumption the rest of the recorder-side tooling makes).
//!
//! Audio-following: there is no special-casing. EVERY clip on EVERY
//! layer is intersected with the kept segments and re-emitted per
//! overlap, so audio lanes land exactly where the video does — a cut
//! removes the same wall-clock span from all tracks at once.

use anyhow::Result;
use serde_json::Value;

/// One silence/cut range in source-timeline ms (inclusive start,
/// exclusive end — half-open like the segment model).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CutRange {
    pub start_ms: i64,
    pub end_ms: i64,
}

impl CutRange {
    pub fn len(&self) -> i64 {
        (self.end_ms - self.start_ms).max(0)
    }
}

/// Normalize caller-supplied ranges: clamp to `[0, duration_ms]`, drop
/// empties, sort, merge overlaps AND gaps smaller than `merge_gap_ms`
/// (adjacent silences read as one cut; ~1 frame at 30fps).
pub fn merge_cut_ranges(ranges: &[CutRange], duration_ms: i64, merge_gap_ms: i64) -> Vec<CutRange> {
    let mut v: Vec<CutRange> = ranges
        .iter()
        .map(|r| CutRange {
            start_ms: r.start_ms.clamp(0, duration_ms.max(0)),
            end_ms: r.end_ms.clamp(0, duration_ms.max(0)),
        })
        .filter(|r| r.end_ms > r.start_ms)
        .collect();
    v.sort_by_key(|r| r.start_ms);
    let mut out: Vec<CutRange> = Vec::with_capacity(v.len());
    for r in v {
        match out.last_mut() {
            Some(last) if r.start_ms <= last.end_ms + merge_gap_ms => {
                last.end_ms = last.end_ms.max(r.end_ms);
            }
            _ => out.push(r),
        }
    }
    out
}

/// Complement of `cuts` inside `[0, duration_ms]` — the kept ranges.
pub fn kept_ranges(cuts: &[CutRange], duration_ms: i64) -> Vec<CutRange> {
    let mut kept = Vec::new();
    let mut cursor = 0i64;
    for c in cuts {
        if c.start_ms > cursor {
            kept.push(CutRange { start_ms: cursor, end_ms: c.start_ms.min(duration_ms) });
        }
        cursor = cursor.max(c.end_ms);
    }
    if cursor < duration_ms {
        kept.push(CutRange { start_ms: cursor, end_ms: duration_ms });
    }
    kept
}

/// Map a source-timeline ms to its position on the compressed output
/// timeline (sum of kept lengths before it). `None` inside a cut.
pub fn out_pos(kept: &[CutRange], src_ms: i64) -> Option<i64> {
    let mut out = 0i64;
    for k in kept {
        if src_ms < k.start_ms {
            return None;
        }
        if src_ms <= k.end_ms {
            return Some(out + (src_ms - k.start_ms));
        }
        out += k.len();
    }
    None
}

/// Total output duration after cuts.
pub fn output_duration(kept: &[CutRange]) -> i64 {
    kept.iter().map(CutRange::len).sum()
}

/// Enabled `timeline.segments` → kept ranges (source ms). Empty segment
/// list means the untouched single-range timeline.
pub fn segments_kept(
    segments: &[crate::project::TimelineSegment],
    duration_ms: i64,
) -> Vec<CutRange> {
    let mut kept: Vec<CutRange> = segments
        .iter()
        .filter(|s| s.enabled)
        .map(|s| CutRange { start_ms: s.start_ms, end_ms: s.end_ms })
        .filter(|r| r.end_ms > r.start_ms)
        .collect();
    kept.sort_by_key(|r| r.start_ms);
    if kept.is_empty() {
        kept.push(CutRange { start_ms: 0, end_ms: duration_ms.max(0) });
    }
    kept
}

/// Map a source-timeline range onto the compressed output timeline,
/// intersecting it with `kept` first. Returns the merged output-ms range,
/// or `None` when the range lies entirely inside removed regions.
pub fn range_to_output(kept: &[CutRange], s: i64, e: i64) -> Option<CutRange> {
    let mut res: Option<CutRange> = None;
    for k in kept {
        let os = s.max(k.start_ms);
        let oe = e.min(k.end_ms);
        if oe <= os {
            continue;
        }
        // os/oe are inside (or at the end edge of) this kept piece → Some.
        let a = out_pos(kept, os)?;
        let b = out_pos(kept, oe)?;
        res = Some(match res {
            None => CutRange { start_ms: a, end_ms: b },
            Some(r) => CutRange { start_ms: r.start_ms.min(a), end_ms: r.end_ms.max(b) },
        });
    }
    res
}

/// Inverse of [`range_to_output`]: map an output-timeline range back to the
/// source-timeline intervals it covers (one per kept piece it spans).
pub fn output_to_source(kept: &[CutRange], out_s: i64, out_e: i64) -> Vec<CutRange> {
    let mut src = Vec::new();
    let mut out_cursor = 0i64;
    for k in kept {
        let k_out_end = out_cursor + k.len();
        let os = out_s.max(out_cursor);
        let oe = out_e.min(k_out_end);
        if oe > os {
            src.push(CutRange {
                start_ms: k.start_ms + (os - out_cursor),
                end_ms: k.start_ms + (oe - out_cursor),
            });
        }
        out_cursor = k_out_end;
    }
    src
}

/// Subtract source-ms `cuts` (sorted, merged) from each kept piece —
/// the kept list after additional regions are removed.
pub fn kept_minus(kept: &[CutRange], cuts: &[CutRange]) -> Vec<CutRange> {
    let mut out = Vec::new();
    for k in kept {
        let mut cursor = k.start_ms;
        for c in cuts {
            if c.end_ms <= k.start_ms || c.start_ms >= k.end_ms {
                continue;
            }
            if c.start_ms > cursor {
                out.push(CutRange { start_ms: cursor, end_ms: c.start_ms.min(k.end_ms) });
            }
            cursor = cursor.max(c.end_ms.min(k.end_ms));
            if cursor >= k.end_ms {
                break;
            }
        }
        if cursor < k.end_ms {
            out.push(CutRange { start_ms: cursor, end_ms: k.end_ms });
        }
    }
    out
}

fn num(v: Option<&Value>) -> Option<f64> {
    v.and_then(Value::as_f64)
}

/// Ripple-remap every clip in a `layers.json` document onto the kept
/// ranges. Mutates `doc` in place; returns (clips_dropped, clips_split)
/// counts for reporting. Invalid clips (non-positive span/speed) are
/// left untouched — the engine's validator already owns that contract.
pub fn apply_cuts_to_layers(doc: &mut Value, kept: &[CutRange]) -> Result<(usize, usize)> {
    let layers = doc
        .get_mut("layers")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| anyhow::anyhow!("layers.json: layers is not an array"))?;
    let mut dropped = 0usize;
    let mut split = 0usize;
    for layer in layers.iter_mut() {
        let Some(clips) = layer.get_mut("clips").and_then(Value::as_array_mut) else {
            continue;
        };
        let old = std::mem::take(clips);
        let mut new_clips: Vec<Value> = Vec::with_capacity(old.len());
        for clip in old {
            remap_clip(clip, kept, &mut new_clips, &mut dropped, &mut split)?;
        }
        *clips = new_clips;
    }
    Ok((dropped, split))
}

/// Re-emit one clip as 0..n pieces covering its overlap with `kept`.
fn remap_clip(
    clip: Value,
    kept: &[CutRange],
    out: &mut Vec<Value>,
    dropped: &mut usize,
    split: &mut usize,
) -> Result<()> {
    let get = |k: &str| clip.get(k).cloned();
    let (Some(src_in), Some(src_out), Some(tl_start)) = (
        num(get("srcInMs").as_ref()).map(|f| f.round() as i64),
        num(get("srcOutMs").as_ref()).map(|f| f.round() as i64),
        num(get("timelineStartMs").as_ref()).map(|f| f.round() as i64),
    ) else {
        // Not a timed media clip (or malformed) — keep verbatim.
        out.push(clip);
        return Ok(());
    };
    let speed = num(get("speed").as_ref()).unwrap_or(1.0);
    if src_out <= src_in || speed <= 0.0 {
        out.push(clip);
        return Ok(());
    }
    let clip_end = tl_start + ((src_out - src_in) as f64 / speed).round() as i64;

    // Overlaps with kept ranges, in kept order.
    let mut pieces: Vec<(i64, i64)> = Vec::new(); // (overlap_start, overlap_end) in old ms
    for k in kept {
        let s = tl_start.max(k.start_ms);
        let e = clip_end.min(k.end_ms);
        if e > s {
            pieces.push((s, e));
        }
    }
    if pieces.is_empty() {
        *dropped += 1;
        return Ok(());
    }
    let base_id = get("id")
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| "clip".into());
    let has_in = clip.get("transitionIn").map(|v| !v.is_null()).unwrap_or(false);
    let has_out = clip.get("transitionOut").map(|v| !v.is_null()).unwrap_or(false);

    for (pi, (os, oe)) in pieces.iter().enumerate() {
        let Some(new_start) = out_pos(kept, *os) else { continue };
        // src time at overlap edges: src(t) = src_in + (t - tl_start)*speed
        let src_at = |t: i64| src_in + ((t - tl_start) as f64 * speed).round() as i64;
        let new_src_in = src_at(*os);
        let new_src_out = src_at(*oe);
        let mut c = clip.clone();
        c["id"] = Value::String(if pi == 0 && pieces.len() == 1 {
            base_id.clone()
        } else {
            format!("{base_id}~{}", pi + 1)
        });
        c["timelineStartMs"] = json_i64(new_start);
        c["srcInMs"] = json_f64(new_src_in as f64);
        c["srcOutMs"] = json_f64(new_src_out as f64);
        // Transitions belong to the clip's outer edges only.
        if pi > 0 || pieces.len() > 1 {
            if !has_in || pi > 0 {
                c.as_object_mut().map(|o| o.remove("transitionIn"));
            }
            if !has_out || pi + 1 < pieces.len() {
                c.as_object_mut().map(|o| o.remove("transitionOut"));
            }
        }
        out.push(c);
    }
    if pieces.len() > 1 {
        *split += 1;
    }
    Ok(())
}

fn json_i64(v: i64) -> Value {
    Value::from(v)
}
fn json_f64(v: f64) -> Value {
    serde_json::Number::from_f64(v).map(Value::Number).unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn r(s: i64, e: i64) -> CutRange {
        CutRange { start_ms: s, end_ms: e }
    }

    #[test]
    fn merge_sorts_clamps_and_bridges_small_gaps() {
        let cuts = merge_cut_ranges(
            &[r(5000, 6000), r(0, 100), r(6050, 7000), r(9000, 9500)],
            10_000,
            100,
        );
        // 0-100, 5000-7000 (gap 50 < 100 merged), 9000-9500
        assert_eq!(cuts, vec![r(0, 100), r(5000, 7000), r(9000, 9500)]);
    }

    #[test]
    fn kept_is_complement() {
        let cuts = vec![r(2000, 4000)];
        let kept = kept_ranges(&cuts, 10_000);
        assert_eq!(kept, vec![r(0, 2000), r(4000, 10_000)]);
        assert_eq!(output_duration(&kept), 8000);
        assert_eq!(out_pos(&kept, 1000), Some(1000));
        assert_eq!(out_pos(&kept, 5000), Some(3000));
        assert_eq!(out_pos(&kept, 3000), None);
    }

    #[test]
    fn clip_after_cut_shifts_left() {
        let kept = kept_ranges(&[r(2000, 4000)], 10_000);
        let mut doc = serde_json::json!({
            "version": 1,
            "layers": [{
                "id": "l1", "kind": "video", "clips": [
                    {"id": "a", "source": {"kind": "project", "file": "screen.mp4"},
                     "srcInMs": 0, "srcOutMs": 2000, "timelineStartMs": 5000, "speed": 1.0}
                ]
            }]
        });
        let (d, s) = apply_cuts_to_layers(&mut doc, &kept).unwrap();
        assert_eq!((d, s), (0, 0));
        let c = &doc["layers"][0]["clips"][0];
        // old [5000,7000) → new [3000,5000)
        assert_eq!(c["timelineStartMs"], json!(3000));
        assert_eq!(c["srcInMs"], json!(0.0));
        assert_eq!(c["srcOutMs"], json!(2000.0));
    }

    #[test]
    fn clip_spanning_cut_splits_and_drops_middle() {
        let kept = kept_ranges(&[r(2000, 4000)], 10_000);
        let mut doc = serde_json::json!({
            "version": 1,
            "layers": [{
                "id": "l1", "kind": "video", "clips": [
                    {"id": "a", "transitionIn": {"kind": "fade", "durationMs": 100},
                     "transitionOut": {"kind": "fade", "durationMs": 100},
                     "source": {"kind": "project", "file": "x.mp4"},
                     "srcInMs": 0, "srcOutMs": 6000, "timelineStartMs": 0, "speed": 1.0}
                ]
            }]
        });
        let (d, s) = apply_cuts_to_layers(&mut doc, &kept).unwrap();
        assert_eq!((d, s), (0, 1));
        let clips = doc["layers"][0]["clips"].as_array().unwrap();
        assert_eq!(clips.len(), 2);
        // piece1: old [0,2000) → out [0,2000), src [0,2000)
        assert_eq!(clips[0]["id"], json!("a~1"));
        assert_eq!(clips[0]["timelineStartMs"], json!(0));
        assert_eq!(clips[0]["srcOutMs"], json!(2000.0));
        assert!(clips[0].get("transitionIn").is_some());
        assert!(clips[0].get("transitionOut").is_none());
        // piece2: old [4000,6000) → out [2000,4000), src [4000,6000)
        assert_eq!(clips[1]["id"], json!("a~2"));
        assert_eq!(clips[1]["timelineStartMs"], json!(2000));
        assert_eq!(clips[1]["srcInMs"], json!(4000.0));
        assert_eq!(clips[1]["srcOutMs"], json!(6000.0));
        assert!(clips[1].get("transitionIn").is_none());
        assert!(clips[1].get("transitionOut").is_some());
    }

    #[test]
    fn clip_inside_cut_drops() {
        let kept = kept_ranges(&[r(1000, 9000)], 10_000);
        let mut doc = serde_json::json!({
            "version": 1,
            "layers": [{"id": "l1", "kind": "audio", "clips": [
                {"id": "a", "source": {"kind": "project", "file": "mic.m4a"},
                 "srcInMs": 0, "srcOutMs": 1000, "timelineStartMs": 2000, "speed": 1.0},
                {"id": "b", "source": {"kind": "project", "file": "mic.m4a"},
                 "srcInMs": 0, "srcOutMs": 500, "timelineStartMs": 9500, "speed": 1.0}
            ]}]
        });
        let (d, _) = apply_cuts_to_layers(&mut doc, &kept).unwrap();
        assert_eq!(d, 1);
        let clips = doc["layers"][0]["clips"].as_array().unwrap();
        assert_eq!(clips.len(), 1);
        assert_eq!(clips[0]["id"], json!("b"));
        // old [9500,10000) → out [1500,2000) (8000ms cut before it)
        assert_eq!(clips[0]["timelineStartMs"], json!(1500));
    }

    #[test]
    fn segments_kept_defaults_and_filters_disabled() {
        use crate::project::TimelineSegment;
        let seg = |s: i64, e: i64, en: bool| TimelineSegment {
            id: "x".into(), start_ms: s, end_ms: e, enabled: en,
        };
        // Empty → full range.
        assert_eq!(segments_kept(&[], 10_000), vec![r(0, 10_000)]);
        // Disabled segments are removed regions.
        assert_eq!(
            segments_kept(&[seg(0, 2000, true), seg(2000, 4000, false), seg(4000, 10_000, true)], 10_000),
            vec![r(0, 2000), r(4000, 10_000)]
        );
    }

    #[test]
    fn range_to_output_maps_and_drops() {
        // kept = [0,2000) + [4000,10000) → output 8000ms
        let kept = vec![r(0, 2000), r(4000, 10_000)];
        // Silence fully inside a cut → gone.
        assert_eq!(range_to_output(&kept, 2500, 3500), None);
        // Silence fully inside kept → identity-ish shift after the cut.
        assert_eq!(range_to_output(&kept, 5000, 6000), Some(r(3000, 4000)));
        // Spanning the cut: [1500,4500) → output [1500,2500).
        assert_eq!(range_to_output(&kept, 1500, 4500), Some(r(1500, 2500)));
        // Partial overlap at kept edge.
        assert_eq!(range_to_output(&kept, 1000, 2500), Some(r(1000, 2000)));
    }

    #[test]
    fn output_to_source_inverts() {
        let kept = vec![r(0, 2000), r(4000, 10_000)];
        // Output [1500,2500) covers end of piece1 + start of piece2 →
        // two source intervals.
        let src = output_to_source(&kept, 1500, 2500);
        assert_eq!(src, vec![r(1500, 2000), r(4000, 4500)]);
        // Round-trip: output range → source → output is identity.
        for (os, oe) in [(0, 8000), (100, 7900), (1999, 2001)] {
            let back: Vec<_> = output_to_source(&kept, os, oe)
                .iter()
                .filter_map(|c| range_to_output(&kept, c.start_ms, c.end_ms))
                .collect();
            let merged = merge_cut_ranges(
                &back.iter().map(|c| CutRange{start_ms:c.start_ms,end_ms:c.end_ms}).collect::<Vec<_>>(),
                8000, 0,
            );
            assert_eq!(merged, vec![r(os, oe)], "round-trip {os}..{oe}");
        }
    }

    #[test]
    fn kept_minus_subtracts_cuts() {
        let kept = vec![r(0, 2000), r(4000, 10_000)];
        // Cut the middle of piece2 in source ms.
        assert_eq!(
            kept_minus(&kept, &[r(5000, 6000)]),
            vec![r(0, 2000), r(4000, 5000), r(6000, 10_000)]
        );
        // Cut spanning the removed gap is a no-op for kept.
        assert_eq!(kept_minus(&kept, &[r(2000, 4000)]), kept);
    }

    #[test]
    fn speed_scales_src_mapping() {
        let kept = kept_ranges(&[r(1000, 2000)], 10_000);
        let mut doc = serde_json::json!({
            "version": 1,
            "layers": [{"id": "l1", "kind": "video", "clips": [
                {"id": "a", "source": {"kind": "project", "file": "x.mp4"},
                 "srcInMs": 100, "srcOutMs": 2100, "timelineStartMs": 500, "speed": 2.0}
            ]}]
        });
        // out span = 2000/2 = 1000 → old range [500,1500); cut [1000,2000)
        // overlaps kept [0,1000) on [500,1000) and [2000,10000)∩[500,1500)=[2000? no—
        // clip_end=1500 <2000 → only overlap [500,1000).
        apply_cuts_to_layers(&mut doc, &kept).unwrap();
        let c = &doc["layers"][0]["clips"][0];
        assert_eq!(c["timelineStartMs"], json!(500));
        // src at t=500 → 100 + 0*2 = 100; at t=1000 → 100+500*2=1100
        assert_eq!(c["srcInMs"], json!(100.0));
        assert_eq!(c["srcOutMs"], json!(1100.0));
    }
}
