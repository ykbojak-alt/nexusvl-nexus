//! Procedural cursor sprites for `system-default-v1` (E2-T4, spec §3/§9).
//!
//! The headless path has no GPU/text stack, so sprites are original
//! geometric glyphs rasterized in software — license-clean by construction
//! (no third-party assets, nothing to attribute). Unknown `shapeSprites`
//! pack ids fall back to this pack with a warning (resolved once per
//! export, not per frame).
//!
//! Coordinates: `blit` takes the cursor hotspot in canvas px; glyphs are
//! drawn so the hotspot sits at the tip/center conventionally.

use crate::cursor::CursorShape;

/// Glyph chosen for a cursor shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpriteKind {
    Arrow,
    IBeam,
    Crosshair,
    ResizeH,
    ResizeV,
    ResizeD1, // \ direction
    ResizeD2, // / direction
}

/// The only pack bundled with the engine. Anything else warns + falls back.
pub const DEFAULT_PACK: &str = "system-default-v1";

/// Resolve `pack` → effective pack id + optional warning.
pub fn resolve_pack(pack: &str) -> (String, Option<String>) {
    if pack == DEFAULT_PACK || pack.is_empty() {
        (DEFAULT_PACK.to_string(), None)
    } else {
        (
            DEFAULT_PACK.to_string(),
            Some(format!(
                "cursor sprite pack '{pack}' not bundled — using '{DEFAULT_PACK}'"
            )),
        )
    }
}

/// Map an OS cursor shape to a glyph. Shapes without a distinct glyph share
/// the arrow (still deterministic — shape identity is preserved upstream).
pub fn kind_for(shape: CursorShape) -> SpriteKind {
    match shape {
        CursorShape::Text => SpriteKind::IBeam,
        CursorShape::Crosshair => SpriteKind::Crosshair,
        CursorShape::ResizeEw => SpriteKind::ResizeH,
        CursorShape::ResizeNs => SpriteKind::ResizeV,
        CursorShape::ResizeNesw => SpriteKind::ResizeD1,
        CursorShape::ResizeNwse => SpriteKind::ResizeD2,
        _ => SpriteKind::Arrow,
    }
}

// ---------------------------------------------------------------------------
// Rasterizer — tiny even-odd polygon filler over RGBA8 buffers.
// ---------------------------------------------------------------------------

const OUTLINE: [u8; 4] = [17, 24, 39, 255]; // slate-900
const FILL: [u8; 4] = [255, 255, 255, 255];

fn px(buf: &mut [u8], w: usize, h: usize, x: i64, y: i64, c: [u8; 4]) {
    if x < 0 || y < 0 || x >= w as i64 || y >= h as i64 {
        return;
    }
    let i = ((y as usize) * w + x as usize) * 4;
    buf[i..i + 4].copy_from_slice(&c);
}

/// Even-odd point-in-polygon test.
fn inside(pts: &[(f64, f64)], x: f64, y: f64) -> bool {
    let mut c = false;
    let n = pts.len();
    for i in 0..n {
        let (x1, y1) = pts[i];
        let (x2, y2) = pts[(i + 1) % n];
        if (y1 > y) != (y2 > y) && x < (x2 - x1) * (y - y1) / (y2 - y1) + x1 {
            c = !c;
        }
    }
    c
}

fn fill_poly(buf: &mut [u8], w: usize, h: usize, pts: &[(f64, f64)], color: [u8; 4], scale: f64, ox: f64, oy: f64) {
    if pts.is_empty() {
        return;
    }
    let min_x = pts.iter().map(|p| p.0).fold(f64::INFINITY, f64::min) * scale - 2.0;
    let max_x = pts.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max) * scale + 2.0;
    let min_y = pts.iter().map(|p| p.1).fold(f64::INFINITY, f64::min) * scale - 2.0;
    let max_y = pts.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max) * scale + 2.0;
    let (x0, x1) = ((ox + min_x).floor() as i64, (ox + max_x).ceil() as i64);
    let (y0, y1) = ((oy + min_y).floor() as i64, (oy + max_y).ceil() as i64);
    for y in y0..=y1 {
        for x in x0..=x1 {
            let lx = (x as f64 - ox) / scale;
            let ly = (y as f64 - oy) / scale;
            if inside(pts, lx, ly) {
                px(buf, w, h, x, y, color);
            }
        }
    }
}

/// Draw `kind` with `size_px` = glyph height, hotspot at (`hx`,`hy`) canvas px.
/// Outline pass renders the glyph ~8% larger in dark, fill pass on top.
pub fn blit(buf: &mut [u8], w: usize, h: usize, hx: f64, hy: f64, size_px: f64, kind: SpriteKind) {
    let s = size_px.max(4.0);
    // Glyphs are authored in a unit box ~1.0 wide × 1.0 tall, hotspot at
    // (0,0) for arrows (tip) or center for symmetric glyphs.
    let (pts, hw, hh) = glyph_points(kind, s);
    let (ox, oy) = match kind {
        SpriteKind::Arrow => (hx, hy),                    // tip at hotspot
        _ => (hx - hw / 2.0, hy - hh / 2.0),              // centered
    };
    // Outline: same glyph scaled 1.12 about the glyph center.
    let cx = ox + hw / 2.0;
    let cy = oy + hh / 2.0;
    let big: Vec<(f64, f64)> = pts
        .iter()
        .map(|(x, y)| (cx + (x - cx) * 1.12, cy + (y - cy) * 1.12))
        .collect();
    fill_poly(buf, w, h, &big, OUTLINE, 1.0, 0.0, 0.0);
    fill_poly(buf, w, h, &pts, FILL, 1.0, ox, oy);
}

/// Glyph polygon points in absolute px (already sized by `s`). Returns
/// (points, width, height) for centering.
fn glyph_points(kind: SpriteKind, s: f64) -> (Vec<(f64, f64)>, f64, f64) {
    // Arrow: classic pointer, tip at (0,0), body extends +x/+y. Height ≈ s,
    // width ≈ 0.78s.
    let arrow = vec![
        (0.00, 0.00), (0.00, 0.84), (0.20, 0.63), (0.34, 0.95),
        (0.53, 0.87), (0.39, 0.58), (0.74, 0.58),
    ];
    let map = |pts: &[(f64, f64)]| -> Vec<(f64, f64)> {
        // Unit coords (0..1) → px; arrow authored in unit box already.
        pts.iter().map(|(x, y)| (x * s * 0.78, y * s)).collect()
    };
    match kind {
        SpriteKind::Arrow => {
            let p = map(&arrow);
            let w = 0.74 * s * 0.78;
            (p, w, s)
        }
        SpriteKind::IBeam => {
            // Vertical bar with top/bottom serifs, centered.
            let bw = 0.14 * s;
            let sw = 0.42 * s;
            let p = vec![
                (-sw / 2.0, -s / 2.0), (sw / 2.0, -s / 2.0), (sw / 2.0, -s / 2.0 + bw),
                (bw / 2.0, -s / 2.0 + bw), (bw / 2.0, s / 2.0 - bw),
                (sw / 2.0, s / 2.0 - bw), (sw / 2.0, s / 2.0), (-sw / 2.0, s / 2.0),
                (-sw / 2.0, s / 2.0 - bw), (-bw / 2.0, s / 2.0 - bw),
                (-bw / 2.0, -s / 2.0 + bw), (-sw / 2.0, -s / 2.0 + bw),
            ];
            (p, sw, s)
        }
        SpriteKind::Crosshair => {
            // Plus sign, arm width 0.16s, total extent s.
            let a = 0.16 * s;
            let h = s / 2.0;
            let p = vec![
                (-a / 2.0, -h), (a / 2.0, -h), (a / 2.0, -a / 2.0),
                (h, -a / 2.0), (h, a / 2.0), (a / 2.0, a / 2.0),
                (a / 2.0, h), (-a / 2.0, h), (-a / 2.0, a / 2.0),
                (-h, a / 2.0), (-h, -a / 2.0), (-a / 2.0, -a / 2.0),
            ];
            (p, s, s)
        }
        SpriteKind::ResizeH | SpriteKind::ResizeV | SpriteKind::ResizeD1 | SpriteKind::ResizeD2 => {
            resize_arrow(kind, s)
        }
    }
}

/// Double-headed arrow rasterized as polygon list in px (centered origin).
fn resize_arrow(kind: SpriteKind, s: f64) -> (Vec<(f64, f64)>, f64, f64) {
    let (ux, uy) = match kind {
        SpriteKind::ResizeH => (1.0f64, 0.0f64),
        SpriteKind::ResizeV => (0.0, 1.0),
        SpriteKind::ResizeD1 => (0.7071, 0.7071),
        _ => (0.7071, -0.7071),
    };
    let px_ = -uy;
    let py_ = ux;
    let half = s * 0.48;
    let shaft = s * 0.10;
    let wing = s * 0.24;
    let mut pts: Vec<(f64, f64)> = Vec::new();
    let pt = |a: f64, b: f64| (a * ux + b * px_, a * uy + b * py_);
    // Shaft corners.
    for (a, b) in [(-half, -shaft / 2.0), (half, -shaft / 2.0), (half, shaft / 2.0), (-half, shaft / 2.0)] {
        pts.push(pt(a, b));
    }
    // Arrowheads.
    for sign in [-1.0f64, 1.0] {
        let base = sign * (half - wing * 0.35);
        let tip = sign * (half + wing * 0.45);
        pts.push(pt(base, wing * 0.55));
        pts.push(pt(tip, 0.0));
        pts.push(pt(base, -wing * 0.55));
    }
    (pts, s, s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_fallback_warns() {
        let (p, w) = resolve_pack("bogus-pack");
        assert_eq!(p, DEFAULT_PACK);
        assert!(w.is_some());
        let (p2, w2) = resolve_pack(DEFAULT_PACK);
        assert_eq!(p2, DEFAULT_PACK);
        assert!(w2.is_none());
    }

    #[test]
    fn shape_mapping() {
        assert_eq!(kind_for(CursorShape::Text), SpriteKind::IBeam);
        assert_eq!(kind_for(CursorShape::ResizeEw), SpriteKind::ResizeH);
        assert_eq!(kind_for(CursorShape::Pointer), SpriteKind::Arrow);
        assert_eq!(kind_for(CursorShape::NotAllowed), SpriteKind::Arrow);
    }

    #[test]
    fn blit_draws_inside_canvas() {
        let (w, h) = (64usize, 64usize);
        let mut buf = vec![0u8; w * h * 4];
        blit(&mut buf, w, h, 10.0, 10.0, 24.0, SpriteKind::Arrow);
        let lit = buf.chunks(4).filter(|c| c[3] > 0).count();
        assert!(lit > 50 && lit < 2000, "arrow should cover a small region, got {lit}");
        // Hotspot tip pixel area is covered.
        let i = (10 * w + 10) * 4;
        assert_eq!(buf[i + 3], 255);
    }

    #[test]
    fn blit_clips_offscreen_without_panic() {
        let (w, h) = (32usize, 32usize);
        let mut buf = vec![0u8; w * h * 4];
        blit(&mut buf, w, h, -50.0, -50.0, 24.0, SpriteKind::Crosshair);
        blit(&mut buf, w, h, 10.0, 10.0, 24.0, SpriteKind::ResizeD1);
    }
}
