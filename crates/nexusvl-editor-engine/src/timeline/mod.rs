//! Effective timeline resolution (E1-T2).
//!
//! Maps the document's source-timeline segments onto the output timeline:
//! disabled/empty segments drop out, times clamp to the media duration, and
//! each kept segment gets contiguous `[out_start, out_end)` output times.
//! Annotation/camera remapping builds on [`SegmentPlan::map_src_to_out`].
//!
//! v2 (0.7.0): [`clips`] resolves `tracks.layers[].clips[]` media lanes
//! onto the same output timeline — a separate axis from screen
//! keep-ranges, ordered bottom → top for z compositing.

pub mod clips;

pub use clips::{clips_at, resolve_clips, ClipFx, ClipPlan};

use crate::document::Segment;
use nexusvl_recorder::project::TimelineSegment;

/// One enabled segment with both source and output time ranges (ms).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SegmentPlan {
    pub id: String,
    pub src_start_ms: i64,
    pub src_end_ms: i64,
    pub out_start_ms: i64,
    pub out_end_ms: i64,
}

impl SegmentPlan {
    /// Source ms → output ms when the point lies inside this segment.
    /// `src == src_end_ms` maps to `out_end_ms` (inclusive right edge —
    /// needed so annotation ends land exactly on cut boundaries).
    pub fn map_src_to_out(&self, src_ms: i64) -> Option<i64> {
        if src_ms < self.src_start_ms || src_ms > self.src_end_ms {
            return None;
        }
        Some(self.out_start_ms + (src_ms - self.src_start_ms))
    }
}

/// Resolve document [`Segment`]s into plans. `duration_ms` clamps segment
/// ends to the real media length; segments left empty are skipped.
/// Output duration = `plans.last().out_end_ms` (0 when nothing enabled).
pub fn resolve_segments(segments: &[Segment], duration_ms: i64) -> Vec<SegmentPlan> {
    let mut plans = Vec::new();
    let mut out = 0i64;
    for s in segments {
        if !s.enabled {
            continue;
        }
        let start = s.start_ms.clamp(0, duration_ms.max(0));
        let end = s.end_ms.clamp(start, duration_ms.max(0));
        if end <= start {
            continue;
        }
        let out_end = out + (end - start);
        plans.push(SegmentPlan {
            id: s.id.clone(),
            src_start_ms: start,
            src_end_ms: end,
            out_start_ms: out,
            out_end_ms: out_end,
        });
        out = out_end;
    }
    plans
}

/// Convenience for manifest [`TimelineSegment`]s (same wire fields).
pub fn resolve_manifest_segments(segments: &[TimelineSegment], duration_ms: i64) -> Vec<SegmentPlan> {
    let doc_segments: Vec<Segment> = segments
        .iter()
        .map(|s| Segment { id: s.id.clone(), start_ms: s.start_ms, end_ms: s.end_ms, enabled: s.enabled })
        .collect();
    resolve_segments(&doc_segments, duration_ms)
}

/// Total output duration in ms.
pub fn output_duration(plans: &[SegmentPlan]) -> i64 {
    plans.last().map(|p| p.out_end_ms).unwrap_or(0)
}

/// Map a source-timeline ms to output ms across all plans. Points inside a
/// *disabled* gap map to `None` (callers drop or clamp as appropriate).
pub fn map_time(plans: &[SegmentPlan], src_ms: i64) -> Option<i64> {
    plans.iter().find_map(|p| p.map_src_to_out(src_ms))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(id: &str, s: i64, e: i64, en: bool) -> Segment {
        Segment { id: id.into(), start_ms: s, end_ms: e, enabled: en }
    }

    #[test]
    fn single_full_segment_identity() {
        let plans = resolve_segments(&[seg("a", 0, 10_000, true)], 10_000);
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].map_src_to_out(5_000), Some(5_000));
        assert_eq!(output_duration(&plans), 10_000);
    }

    #[test]
    fn disabled_segments_drop_and_rebase() {
        // Keep 2s..4s and 6s..8s of a 10s source → 4s output, contiguous.
        let plans = resolve_segments(
            &[seg("a", 0, 2_000, false), seg("b", 2_000, 4_000, true), seg("c", 4_000, 6_000, false), seg("d", 6_000, 8_000, true)],
            10_000,
        );
        assert_eq!(plans.len(), 2);
        assert_eq!((plans[0].out_start_ms, plans[0].out_end_ms), (0, 2_000));
        assert_eq!((plans[1].out_start_ms, plans[1].out_end_ms), (2_000, 4_000));
        assert_eq!(output_duration(&plans), 4_000);
        assert_eq!(map_time(&plans, 3_000), Some(1_000));
        assert_eq!(map_time(&plans, 5_000), None, "disabled gap maps nowhere");
        assert_eq!(map_time(&plans, 7_000), Some(3_000));
    }

    #[test]
    fn clamps_to_media_duration_and_skips_empty() {
        let plans = resolve_segments(
            &[seg("a", -500, 20_000, true), seg("b", 5_000, 5_000, true), seg("c", 8_000, 9_000, true)],
            10_000,
        );
        // a clamps to 0..10s (whole file), b is empty, c is inside a's range —
        // overlapping source ranges are kept as authored (E1 doesn't merge).
        assert_eq!(plans.len(), 2);
        assert_eq!(plans[0].src_start_ms, 0);
        assert_eq!(plans[0].src_end_ms, 10_000);
    }

    #[test]
    fn boundary_maps_to_plan_edge() {
        let plans = resolve_segments(&[seg("a", 0, 1_000, true), seg("b", 2_000, 3_000, true)], 5_000);
        assert_eq!(map_time(&plans, 1_000), Some(1_000), "right edge inclusive");
        assert_eq!(map_time(&plans, 2_000), Some(1_000), "next plan left edge");
    }
}
