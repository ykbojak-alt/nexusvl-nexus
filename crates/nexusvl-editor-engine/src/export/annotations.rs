//! Annotation remap + ASS burn-in for segmented exports (E1-T3).
//!
//! `annotations.json` times live on the *source* timeline. For multi-segment
//! cuts an annotation overlapping several kept segments is split into one
//! event per piece, each with output-timeline times — then the recorder
//! crate's [`annotations_to_ass`] renders the .ass the ffmpeg `subtitles`
//! filter burns in (ADR-E0-003: ASS overlay is the E1 truth path).

use crate::error::Result;
use crate::timeline::{map_time, output_duration, SegmentPlan};
use nexusvl_recorder::project::AnnotationDocument;
use nexusvl_recorder::{annotations_to_ass, unrenderable_count};
use std::path::{Path, PathBuf};

/// Remap `doc` onto the output timeline defined by `plans`.
/// Returns the remapped document plus how many source items produced zero
/// output events (fully inside disabled gaps). Items overlapping a cut are
/// split — the returned doc may contain more items than the source.
pub fn remap_document(doc: &AnnotationDocument, plans: &[SegmentPlan], src_duration_ms: i64) -> (AnnotationDocument, usize) {
    let mut items = Vec::new();
    let mut dropped_items = 0usize;
    for a in &doc.items {
        let src_end = a.end_ms.unwrap_or(src_duration_ms);
        let mut emitted = 0usize;
        for p in plans {
            let ov_start = a.start_ms.max(p.src_start_ms);
            let ov_end = src_end.min(p.src_end_ms);
            if ov_end <= ov_start {
                continue;
            }
            // map() returns None only outside plan bounds — clamped overlap
            // is inside by construction; unwrap_or falls back defensively.
            let out_start = map_time(plans, ov_start).unwrap_or(p.out_start_ms);
            let out_end = if ov_end >= p.src_end_ms {
                p.out_end_ms
            } else {
                map_time(plans, ov_end).unwrap_or(out_start)
            };
            if out_end <= out_start {
                continue;
            }
            let mut b = a.clone();
            b.start_ms = out_start;
            b.end_ms = Some(out_end);
            items.push(b);
            emitted += 1;
        }
        if emitted == 0 {
            dropped_items += 1;
        }
    }
    items.sort_by_key(|i| (i.start_ms, i.end_ms.unwrap_or(i64::MAX)));
    (AnnotationDocument { version: doc.version, items }, dropped_items)
}

/// Write the remapped document as a PlayRes-sized .ass into `dir` and return
/// its path. `unrenderable` reports highlight/arrow items the ASS path skips
/// (caller turns it into an export warning — same degradation contract as
/// the recorder's burn path).
pub fn write_ass(
    doc: &AnnotationDocument,
    plans: &[SegmentPlan],
    src_duration_ms: i64,
    width: u32,
    height: u32,
    dir: &Path,
) -> Result<(PathBuf, AssCounts)> {
    let (remapped, dropped) = remap_document(doc, plans, src_duration_ms);
    let unrenderable = unrenderable_count(&remapped);
    let ass = annotations_to_ass(&remapped, width, height, output_duration(plans).max(1));
    let path = dir.join("annotations.ass");
    std::fs::write(&path, ass)?;
    Ok((
        path,
        AssCounts {
            total: doc.items.len() as u32,
            rendered: remapped.items.len() as u32,
            skipped: (dropped + unrenderable) as u32,
        },
    ))
}

/// Annotation accounting for [`crate::ExportReport::annotations`] (C4).
#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssCounts {
    pub total: u32,
    pub rendered: u32,
    pub skipped: u32,
}

/// Escape an absolute path for ffmpeg's `subtitles` filter — identical to
/// the production burn path (`nexusvl-core/src/ffmpeg.rs::burn_subtitles`):
/// forward slashes, `:`/`'` escaped, whole value single-quoted. A raw
/// Windows `C:\…` path breaks the filter on parse.
pub fn escape_subtitles_path(path: &Path) -> String {
    let p = path.display().to_string().replace('\\', "/").replace(':', "\\:").replace('\'', "\\'");
    format!("'{p}'")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::resolve_segments;
    use nexusvl_recorder::project::ProjectAnnotation;
    use crate::document::Segment;

    fn item(id: &str, s: i64, e: Option<i64>) -> ProjectAnnotation {
        ProjectAnnotation { id: id.into(), start_ms: s, end_ms: e, ..Default::default() }
    }

    fn plans() -> Vec<SegmentPlan> {
        // keep 2..4s and 6..8s of a 10s source
        resolve_segments(
            &[
                Segment { id: "a".into(), start_ms: 0, end_ms: 2_000, enabled: false },
                Segment { id: "b".into(), start_ms: 2_000, end_ms: 4_000, enabled: true },
                Segment { id: "c".into(), start_ms: 4_000, end_ms: 6_000, enabled: false },
                Segment { id: "d".into(), start_ms: 6_000, end_ms: 8_000, enabled: true },
            ],
            10_000,
        )
    }

    #[test]
    fn annotation_inside_one_segment_shifts() {
        let doc = AnnotationDocument { version: 1, items: vec![item("x", 2_500, Some(3_500))] };
        let (out, dropped) = remap_document(&doc, &plans(), 10_000);
        assert_eq!(dropped, 0);
        assert_eq!(out.items.len(), 1);
        assert_eq!((out.items[0].start_ms, out.items[0].end_ms), (500, Some(1_500)));
    }

    #[test]
    fn annotation_spanning_cut_splits_per_segment() {
        // 3s..7s spans kept b (2..4) and d (6..8), gap 4..6 disabled.
        let doc = AnnotationDocument { version: 1, items: vec![item("x", 3_000, Some(7_000))] };
        let (out, _) = remap_document(&doc, &plans(), 10_000);
        assert_eq!(out.items.len(), 2);
        // piece in b: src 3..4 → out 1..2
        assert_eq!((out.items[0].start_ms, out.items[0].end_ms), (1_000, Some(2_000)));
        // piece in d: src 6..7 → out 2..3
        assert_eq!((out.items[1].start_ms, out.items[1].end_ms), (2_000, Some(3_000)));
    }

    #[test]
    fn annotation_fully_in_gap_drops() {
        let doc = AnnotationDocument { version: 1, items: vec![item("x", 4_500, Some(5_500))] };
        let (out, dropped) = remap_document(&doc, &plans(), 10_000);
        assert!(out.items.is_empty());
        assert_eq!(dropped, 1);
    }

    #[test]
    fn open_ended_annotation_uses_source_duration() {
        let doc = AnnotationDocument { version: 1, items: vec![item("x", 7_000, None)] };
        let (out, _) = remap_document(&doc, &plans(), 10_000);
        assert_eq!(out.items.len(), 1);
        // open-ended → src_end = 10s; only src 7..8 survives (plan d),
        // mapping to out 3..4s — the piece runs to the output tail.
        assert_eq!(out.items[0].start_ms, 3_000);
        assert_eq!(out.items[0].end_ms, Some(4_000));
    }

    #[test]
    fn escape_matches_production_burn_path() {
        let p = Path::new(r"C:\tmp\my dir\ann.ass");
        let e = escape_subtitles_path(p);
        assert_eq!(e, "'C\\:/tmp/my dir/ann.ass'");
    }
}
