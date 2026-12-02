//! Cursor track: `cursor.json` v1 load → output-timeline remap → smoothing
//! → per-frame positions for the overlay renderer (E2-T1..T3).
//!
//! Coordinate spaces (E0 §E0.9): samples are normalized 0..=1 inside
//! `captureRect` (== screen-content space when the capture covers the whole
//! `screen.mp4` frame — the R3/R4 invariant). [`crate::layout::
//! CanvasLayoutTransform`] maps content norm → canvas px at render time.

pub mod loader;
pub mod pulse;
pub mod shape;
pub mod smooth;

use crate::timeline::{map_time, SegmentPlan};

/// Sample kind on the wire (`move`/`down`/`up`, snake_case per R3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CursorKind {
    #[default]
    Move,
    Down,
    Up,
}

impl CursorKind {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "move" => Some(Self::Move),
            "down" => Some(Self::Down),
            "up" => Some(Self::Up),
            _ => None,
        }
    }
}

/// Best-effort OS cursor shape (R3 `CursorShape` wire names, snake_case).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CursorShape {
    #[default]
    Default,
    Pointer,
    Text,
    Grab,
    Grabbing,
    Crosshair,
    ResizeEw,
    ResizeNs,
    ResizeNesw,
    ResizeNwse,
    NotAllowed,
    Alias,
    Copy,
    ContextMenu,
}

impl CursorShape {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "default" => Self::Default,
            "pointer" => Self::Pointer,
            "text" => Self::Text,
            "grab" => Self::Grab,
            "grabbing" => Self::Grabbing,
            "crosshair" => Self::Crosshair,
            "resize_ew" => Self::ResizeEw,
            "resize_ns" => Self::ResizeNs,
            "resize_nesw" => Self::ResizeNesw,
            "resize_nwse" => Self::ResizeNwse,
            "not_allowed" => Self::NotAllowed,
            "alias" => Self::Alias,
            "copy" => Self::Copy,
            "context_menu" => Self::ContextMenu,
            _ => return None,
        })
    }
}

/// One cursor observation on the OUTPUT timeline (post segment remap).
/// `t_ms` is output ms; `src_ms` keeps the source-timeline time so smoothing
/// can detect segment-cut discontinuities (E2 §5.3).
#[derive(Debug, Clone, Copy)]
pub struct CursorSampleRt {
    pub t_ms: f64,
    pub src_ms: f64,
    /// Normalized 0..=1 inside the capture rect (clamped at load).
    pub x: f64,
    pub y: f64,
    pub kind: CursorKind,
    pub shape: CursorShape,
}

/// Loaded + remapped cursor track ready for smoothing.
#[derive(Debug, Clone)]
pub struct CursorTrackRt {
    /// Recorded area in physical px (kept for diagnostics/zoom aspect notes).
    pub capture_rect: crate::layout::RectF,
    pub scale_factor: f64,
    /// Output-timeline samples, sorted by `t_ms`; `kind` survives for pulses.
    pub samples: Vec<CursorSampleRt>,
}

/// Source-timeline ms gap above which interpolation is treated as a cut
/// discontinuity (cursor.json samples are ~16 ms apart at 60 Hz; a cut
/// creates a src-time jump with almost no out-time gap).
const CUT_GAP_MS: f64 = 100.0;

/// True when `a`→`b` crosses a removed segment (large source-time jump).
pub fn is_cut_gap(a_src_ms: f64, b_src_ms: f64) -> bool {
    (b_src_ms - a_src_ms).abs() > CUT_GAP_MS
}

impl CursorTrackRt {
    /// Remap a loaded track's source-timeline samples onto the output
    /// timeline defined by `plans` (E2-T2). Samples inside disabled gaps map
    /// to `None` and drop out; order is preserved.
    pub fn remap(
        samples: Vec<CursorSampleRt>,
        capture_rect: crate::layout::RectF,
        scale_factor: f64,
        plans: &[SegmentPlan],
    ) -> Self {
        let mut out: Vec<CursorSampleRt> = samples
            .into_iter()
            .filter_map(|mut s| {
                map_time(plans, s.src_ms.round() as i64).map(|o| {
                    s.t_ms = o as f64;
                    s
                })
            })
            .collect();
        out.sort_by(|a, b| a.t_ms.partial_cmp(&b.t_ms).unwrap_or(std::cmp::Ordering::Equal));
        CursorTrackRt { capture_rect, scale_factor, samples: out }
    }

    /// Samples that carry click intent (`down`/`up`) — `move`-only tracks
    /// produce none (E2-T5 contract).
    pub fn click_samples(&self) -> impl Iterator<Item = &CursorSampleRt> {
        self.samples.iter().filter(|s| s.kind != CursorKind::Move)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::resolve_segments;
    use crate::document::Segment;

    fn sample(t_ms: f64, x: f64) -> CursorSampleRt {
        CursorSampleRt {
            t_ms: t_ms, src_ms: t_ms, x, y: 0.5,
            kind: CursorKind::Move, shape: CursorShape::Default,
        }
    }

    fn plans() -> Vec<SegmentPlan> {
        resolve_segments(
            &[
                Segment { id: "a".into(), start_ms: 0, end_ms: 2_000, enabled: true },
                Segment { id: "b".into(), start_ms: 4_000, end_ms: 6_000, enabled: true },
            ],
            8_000,
        )
    }

    #[test]
    fn remap_moves_second_segment_down() {
        let rt = CursorTrackRt::remap(
            vec![sample(1_000.0, 0.1), sample(5_000.0, 0.9)],
            crate::layout::RectF { x: 0.0, y: 0.0, w: 1.0, h: 1.0 },
            1.0,
            &plans(),
        );
        assert_eq!(rt.samples.len(), 2);
        assert_eq!(rt.samples[0].t_ms, 1_000.0);
        // src 5000 → out 2000 (seg b starts at out 2000, src 4000).
        assert_eq!(rt.samples[1].t_ms, 3_000.0);
        assert_eq!(rt.samples[1].src_ms, 5_000.0, "src time preserved for gap detect");
    }

    #[test]
    fn remap_drops_samples_in_disabled_gaps() {
        let rt = CursorTrackRt::remap(
            vec![sample(3_000.0, 0.5), sample(5_000.0, 0.6)],
            crate::layout::RectF { x: 0.0, y: 0.0, w: 1.0, h: 1.0 },
            1.0,
            &plans(),
        );
        assert_eq!(rt.samples.len(), 1, "src 3000 is inside disabled gap 2000..4000");
        assert_eq!(rt.samples[0].src_ms, 5_000.0);
    }

    #[test]
    fn cut_gap_detection() {
        assert!(is_cut_gap(1_000.0, 5_000.0));
        assert!(!is_cut_gap(1_000.0, 1_016.0));
    }
}
