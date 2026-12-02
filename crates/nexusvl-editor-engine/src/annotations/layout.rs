//! Annotation layout + kind-support matrix (E3 §E3-B/D).
//!
//! Coordinates: `ProjectAnnotation.{x,y,w,h}` are normalized 0..=1 in
//! **screen-content space** (the space inside the fitted screen rect —
//! same space cursor positions use). [`rect_to_canvas`] maps them through
//! [`CanvasLayoutTransform::content_norm_to_canvas`] to canvas px for the
//! GPU path; the ASS path keeps normalized coords (libass `\\pos` is
//! computed by the recorder's `annotations_to_ass` in canvas px already).

use crate::layout::{CanvasLayoutTransform, RectF};
use nexusvl_recorder::project::ProjectAnnotationKind;

/// Kinds the ASS-overlay (E1) path can express. `highlight`/`arrow` have no
/// ASS primitive — the recorder degrades them to box draws and the export
/// counts them as skipped via `unrenderable_count` (never silent).
pub fn kind_supported_by_ass(kind: ProjectAnnotationKind) -> bool {
    matches!(kind, ProjectAnnotationKind::Text | ProjectAnnotationKind::Box)
}

/// All E3 spec kinds (§E3-B: `text, box, highlight, arrow`).
pub fn is_known_kind(kind: ProjectAnnotationKind) -> bool {
    matches!(
        kind,
        ProjectAnnotationKind::Text
            | ProjectAnnotationKind::Box
            | ProjectAnnotationKind::Highlight
            | ProjectAnnotationKind::Arrow
    )
}

/// Normalized content-space rect → canvas-px rect (top-left + size).
/// Corners are mapped independently so letterboxing/pillarboxing is
/// honored; degenerate rects clamp to ≥0 size.
pub fn rect_to_canvas(a: &nexusvl_recorder::project::ProjectAnnotation, t: &CanvasLayoutTransform) -> RectF {
    let (x0, y0) = t.content_norm_to_canvas(a.x, a.y);
    let (x1, y1) = t.content_norm_to_canvas(a.x + a.w, a.y + a.h);
    RectF {
        x: x0.min(x1),
        y: y0.min(y1),
        w: (x1 - x0).abs(),
        h: (y1 - y0).abs(),
    }
}

/// Center point in canvas px (arrow anchor / text anchor fallback).
pub fn center_to_canvas(a: &nexusvl_recorder::project::ProjectAnnotation, t: &CanvasLayoutTransform) -> (f64, f64) {
    t.content_norm_to_canvas(a.x + a.w / 2.0, a.y + a.h / 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexusvl_recorder::project::ProjectAnnotation;

    #[test]
    fn ass_support_matrix() {
        assert!(kind_supported_by_ass(ProjectAnnotationKind::Text));
        assert!(kind_supported_by_ass(ProjectAnnotationKind::Box));
        assert!(!kind_supported_by_ass(ProjectAnnotationKind::Highlight));
        assert!(!kind_supported_by_ass(ProjectAnnotationKind::Arrow));
    }

    #[test]
    fn rect_maps_through_letterbox() {
        // Canvas 100x100, content 50x50 centered → content norm (0,0)..(1,1)
        // maps to canvas (25,25)..(75,75).
        let t = CanvasLayoutTransform {
            capture_rect: RectF { x: 0.0, y: 0.0, w: 50.0, h: 50.0 },
            source_size: (50, 50),
            content_rect: RectF { x: 25.0, y: 25.0, w: 50.0, h: 50.0 },
            scale: 1.0,
        };
        let a = ProjectAnnotation { x: 0.0, y: 0.0, w: 1.0, h: 1.0, ..Default::default() };
        let r = rect_to_canvas(&a, &t);
        assert!((r.x - 25.0).abs() < 1e-6 && (r.y - 25.0).abs() < 1e-6);
        assert!((r.w - 50.0).abs() < 1e-6 && (r.h - 50.0).abs() < 1e-6);
    }
}
