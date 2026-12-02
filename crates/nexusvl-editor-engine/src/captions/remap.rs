//! CaptionDocument → output timeline (E3 §E3-D): items overlapping kept
//! segments are clipped/split per segment, gap-only items drop — same
//! contract as [`crate::export::annotations::remap_document`], single
//! `TimelineResolver` (`map_time`) source, no duplicate time-map logic.

use super::model::CaptionDocument;
use crate::timeline::{map_time, SegmentPlan};

/// Remap source-timeline caption times onto the output timeline.
/// Returns the remapped doc + count of source items that produced zero
/// output events (fully inside disabled gaps).
pub fn remap(doc: &CaptionDocument, plans: &[SegmentPlan], src_duration_ms: i64) -> (CaptionDocument, usize) {
    let mut items = Vec::new();
    let mut dropped_items = 0usize;
    for c in &doc.items {
        let src_end = c.end_ms.unwrap_or(src_duration_ms);
        let mut emitted = 0usize;
        for p in plans {
            let ov_start = c.start_ms.max(p.src_start_ms);
            let ov_end = src_end.min(p.src_end_ms);
            if ov_end <= ov_start {
                continue;
            }
            let out_start = map_time(plans, ov_start).unwrap_or(p.out_start_ms);
            let out_end = if ov_end >= p.src_end_ms {
                p.out_end_ms
            } else {
                map_time(plans, ov_end).unwrap_or(out_start)
            };
            if out_end <= out_start {
                continue;
            }
            let mut b = c.clone();
            b.start_ms = out_start;
            b.end_ms = Some(out_end);
            items.push(b);
            emitted += 1;
        }
        if emitted == 0 {
            dropped_items += 1;
        }
    }
    items.sort_by_key(|i| (i.start_ms, i.end_ms.unwrap_or(i64::MAX), i.id.clone()));
    (
        CaptionDocument { version: doc.version, items, styles: doc.styles.clone() },
        dropped_items,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Segment;
    use crate::timeline::resolve_segments;

    fn doc() -> CaptionDocument {
        CaptionDocument {
            version: 1,
            items: vec![
                // fully inside kept seg a
                crate::captions::CaptionItem { id: "a".into(), start_ms: 500, end_ms: Some(900), text: "a".into(), style: None, ..Default::default() },
                // crosses the disabled gap → split/clipped
                crate::captions::CaptionItem { id: "b".into(), start_ms: 1_500, end_ms: Some(2_500), text: "b".into(), style: None, ..Default::default() },
                // fully inside disabled gap → dropped
                crate::captions::CaptionItem { id: "c".into(), start_ms: 2_500, end_ms: Some(3_500), text: "c".into(), style: None, ..Default::default() },
            ],
            styles: Default::default(),
        }
    }

    #[test]
    fn clips_across_segment_cuts() {
        // Keep [0,2s] + [4,6s]; drop [2,4s]. Output = 4s.
        let plans = resolve_segments(
            &[
                Segment { id: "a".into(), start_ms: 0, end_ms: 2_000, enabled: true },
                Segment { id: "b".into(), start_ms: 2_000, end_ms: 4_000, enabled: false },
                Segment { id: "c".into(), start_ms: 4_000, end_ms: 6_000, enabled: true },
            ],
            8_000,
        );
        let (out, dropped) = remap(&doc(), &plans, 8_000);
        assert_eq!(dropped, 1, "gap-only item dropped");
        // item a stays 500..900.
        let a = out.items.iter().find(|i| i.id == "a").unwrap();
        assert_eq!((a.start_ms, a.end_ms), (500, Some(900)));
        // item b (1500..2500 src): kept part = 1500..2000 → out 1500..2000;
        // part 4000..2500 doesn't exist — src_end 2500 < seg c start → only one piece.
        let b: Vec<_> = out.items.iter().filter(|i| i.id == "b").collect();
        assert_eq!(b.len(), 1);
        assert_eq!((b[0].start_ms, b[0].end_ms), (1_500, Some(2_000)));
    }

    #[test]
    fn item_spanning_cut_splits() {
        // Keep [0,2s]+[4,6s]; caption 1s..5s spans the gap → two pieces.
        let plans = resolve_segments(
            &[
                Segment { id: "a".into(), start_ms: 0, end_ms: 2_000, enabled: true },
                Segment { id: "b".into(), start_ms: 2_000, end_ms: 4_000, enabled: false },
                Segment { id: "c".into(), start_ms: 4_000, end_ms: 6_000, enabled: true },
            ],
            8_000,
        );
        let d = CaptionDocument {
            version: 1,
            items: vec![crate::captions::CaptionItem {
                id: "x".into(), start_ms: 1_000, end_ms: Some(5_000), text: "x".into(), style: None,
            ..Default::default()
            }],
            styles: Default::default(),
        };
        let (out, dropped) = remap(&d, &plans, 8_000);
        assert_eq!(dropped, 0);
        assert_eq!(out.items.len(), 2, "one piece per kept segment");
        // piece1: src 1000..2000 → out 1000..2000; piece2: src 4000..5000 → out 2000..3000.
        assert_eq!((out.items[0].start_ms, out.items[0].end_ms), (1_000, Some(2_000)));
        assert_eq!((out.items[1].start_ms, out.items[1].end_ms), (2_000, Some(3_000)));
    }
}
