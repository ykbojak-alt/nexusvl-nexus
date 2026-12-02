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

/// Rewrite `doc` coords from screen-content-normalized space into
/// **canvas-normalized** space (0..1 of the output canvas) via `t`.
///
/// The recorder's `annotations_to_ass` interprets `x/y/w/h` as fractions of
/// the PlayRes (canvas) — feeding it content-space coords directly draws
/// annotations across the whole canvas instead of inside the fitted screen
/// rect (letterbox/pillarbox shift, CODEX-wede3areview HIGH). Mapping to
/// canvas-normalized first makes `\pos`/drawing coords land exactly on the
/// drawn content. `font_size_px`/`stroke_px` are canvas-px semantics already
/// (same convention as the GPU path) — untouched.
pub fn to_canvas_space(
    doc: &nexusvl_recorder::project::AnnotationDocument,
    t: &CanvasLayoutTransform,
    canvas_w: u32,
    canvas_h: u32,
) -> nexusvl_recorder::project::AnnotationDocument {
    let (cw, ch) = (canvas_w.max(1) as f64, canvas_h.max(1) as f64);
    let items = doc
        .items
        .iter()
        .map(|a| {
            let (x0, y0) = t.content_norm_to_canvas(a.x, a.y);
            let (x1, y1) = t.content_norm_to_canvas(a.x + a.w, a.y + a.h);
            let mut b = a.clone();
            b.x = x0.min(x1) / cw;
            b.y = y0.min(y1) / ch;
            b.w = (x1 - x0).abs() / cw;
            b.h = (y1 - y0).abs() / ch;
            b
        })
        .collect();
    nexusvl_recorder::project::AnnotationDocument { version: doc.version, items }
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
            crop_rect: None,
        };
        let a = ProjectAnnotation { x: 0.0, y: 0.0, w: 1.0, h: 1.0, ..Default::default() };
        let r = rect_to_canvas(&a, &t);
        assert!((r.x - 25.0).abs() < 1e-6 && (r.y - 25.0).abs() < 1e-6);
        assert!((r.w - 50.0).abs() < 1e-6 && (r.h - 50.0).abs() < 1e-6);
    }

    #[test]
    fn to_canvas_space_maps_content_norm_to_canvas_norm() {
        // Canvas 100x100, content 50x50 centered at (25,25) — the E3-A HIGH
        // letterbox case: content (0,0)..(1,1) must become canvas
        // (0.25,0.25)..(0.75,0.75), NOT stay 0..1.
        let t = CanvasLayoutTransform {
            capture_rect: RectF { x: 0.0, y: 0.0, w: 50.0, h: 50.0 },
            source_size: (50, 50),
            content_rect: RectF { x: 25.0, y: 25.0, w: 50.0, h: 50.0 },
            scale: 1.0,
            crop_rect: None,
        };
        let a = ProjectAnnotation { x: 0.0, y: 0.0, w: 1.0, h: 1.0, ..Default::default() };
        let doc = nexusvl_recorder::project::AnnotationDocument { version: 1, items: vec![a] };
        let out = to_canvas_space(&doc, &t, 100, 100);
        let b = &out.items[0];
        assert!((b.x - 0.25).abs() < 1e-6 && (b.y - 0.25).abs() < 1e-6);
        assert!((b.w - 0.5).abs() < 1e-6 && (b.h - 0.5).abs() < 1e-6);
        // Identity transform → unchanged.
        let id = CanvasLayoutTransform {
            capture_rect: RectF { x: 0.0, y: 0.0, w: 100.0, h: 100.0 },
            source_size: (100, 100),
            content_rect: RectF { x: 0.0, y: 0.0, w: 100.0, h: 100.0 },
            scale: 1.0,
            crop_rect: None,
        };
        let same = to_canvas_space(&doc, &id, 100, 100);
        assert_eq!(same.items[0].x, 0.0);
        assert!((same.items[0].w - 1.0).abs() < 1e-6);
    }
}
