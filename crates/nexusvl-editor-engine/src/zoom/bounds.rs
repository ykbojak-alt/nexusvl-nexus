//! Zoom view bounds (E2-T6): the visible window is `1/scale` of the content
//! in each axis (uniform scale preserves aspect); its center is clamped so
//! the window never samples outside the content.

/// One solved camera state per output frame (content-normalized coords).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ZoomFrame {
    /// Magnification: 1.0 = whole content visible, >1 zooms in.
    pub scale: f64,
    /// Window center, content-normalized 0..1.
    pub cx: f64,
    pub cy: f64,
}

/// Clamp `(scale, cx, cy)` into the valid view manifold: scale within
/// `[min_scale, max_scale]`, window inside content bounds. Degenerate
/// scales collapse to a centered unit view rather than dividing by zero.
pub fn clamp_view(scale: f64, cx: f64, cy: f64, min_scale: f64, max_scale: f64) -> ZoomFrame {
    let lo = min_scale.max(1.0);
    let hi = max_scale.max(lo);
    let s = if scale.is_finite() { scale.clamp(lo, hi) } else { lo };
    let half = 0.5 / s; // window half-extent in content-normalized units
    let clamp_c = |c: f64| {
        if c.is_finite() { c.clamp(half, 1.0 - half) } else { 0.5 }
    };
    ZoomFrame { scale: s, cx: clamp_c(cx), cy: clamp_c(cy) }
}

/// Crop-window top-left in content-normalized coords (what ffmpeg zoompan
/// needs, before px conversion): `win_tl = c - 0.5/s`.
pub fn window_tl(f: &ZoomFrame) -> (f64, f64) {
    (f.cx - 0.5 / f.scale, f.cy - 0.5 / f.scale)
}

/// Map a content-normalized point through the zoom view → coords in the
/// *drawn* content (0..1 = visible window). Values outside 0..1 mean the
/// point is outside the zoomed frame (cursor hidden/clipped).
pub fn content_to_view(f: &ZoomFrame, nx: f64, ny: f64) -> (f64, f64) {
    let (tx, ty) = window_tl(f);
    ((nx - tx) * f.scale, (ny - ty) * f.scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_scale_pins_center() {
        let f = clamp_view(1.0, 0.1, 0.9, 1.0, 2.0);
        assert_eq!((f.cx, f.cy), (0.5, 0.5), "s=1 → whole content, center fixed");
    }

    #[test]
    fn window_stays_inside_at_max_zoom() {
        let f = clamp_view(4.0, 0.01, 0.99, 1.0, 4.0);
        let half = 0.5 / 4.0;
        assert!((f.cx - half).abs() < 1e-9, "cx at left bound");
        assert!((f.cy - (1.0 - half)).abs() < 1e-9, "cy at bottom bound");
        let f2 = clamp_view(4.0, 0.99, 0.01, 1.0, 4.0);
        assert!((f2.cx - (1.0 - half)).abs() < 1e-9);
        assert!((f2.cy - half).abs() < 1e-9);
    }

    #[test]
    fn scale_clamped_to_range_and_nan_safe() {
        assert_eq!(clamp_view(9.0, 0.5, 0.5, 1.0, 2.0).scale, 2.0);
        assert_eq!(clamp_view(f64::NAN, 0.5, 0.5, 1.0, 2.0).scale, 1.0);
        assert_eq!(clamp_view(1.5, f64::NAN, 0.5, 1.0, 2.0).cx, 0.5);
    }

    #[test]
    fn content_to_view_center_stays_centered() {
        let f = ZoomFrame { scale: 2.0, cx: 0.5, cy: 0.5 };
        let (u, v) = content_to_view(&f, 0.5, 0.5);
        assert!((u - 0.5).abs() < 1e-9 && (v - 0.5).abs() < 1e-9);
        // Corner of content is outside the 2x window.
        let (u2, _) = content_to_view(&f, 0.0, 0.5);
        assert!(u2 < 0.0);
    }
}
