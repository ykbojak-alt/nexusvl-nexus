//! E5 layout templates + social aspect resolution (W-ED-E5L, spec
//! `ARCH-wede5layoutspec.md`).
//!
//! Everything here is pure CPU math — no ffmpeg, no GPU. The export
//! pipeline resolves `export.aspect`/`resolution`/`layoutTemplate`/
//! `safeMarginPct` into a [`LayoutPlan`] (screen rect, camera slot,
//! safe rect) that `scene::build_scene`/`build_argv` consume.
//!
//! C3 contract (E0 §E0.10 / wrece5 §6.3): `layoutTemplate` is the global
//! layout owner. [`LayoutTemplate::owns_camera_slot`] decides whether the
//! template supplies the camera rect (`screen-top-camera-bottom`,
//! `camera-pip`) or yields to the `camera.layout` hint
//! (`screen-center`, `screen-fill-crop`, and the `blur-bg-fill` fallback).
//! `camera.transform` is an explicit pixel override applied only on the
//! hint path — a template-owned slot ignores it (documented in export).

use crate::document::ExportResolution;
use crate::layout::RectF;

/// Built-in template ids (wire strings, `layoutTemplate` field).
pub const TEMPLATE_SCREEN_CENTER: &str = "screen-center";
pub const TEMPLATE_SCREEN_FILL_CROP: &str = "screen-fill-crop";
pub const TEMPLATE_SCREEN_TOP_CAMERA_BOTTOM: &str = "screen-top-camera-bottom";
pub const TEMPLATE_CAMERA_PIP: &str = "camera-pip";
pub const TEMPLATE_BLUR_BG_FILL: &str = "blur-bg-fill";

/// `safeMarginPct` is clamped to this fraction of canvas per edge —
pub const MAX_SAFE_MARGIN: f64 = 0.20;
/// Camera band height for `screen-top-camera-bottom`, fraction of canvas h.
const STACK_CAMERA_BAND: f64 = 0.30;
/// PiP box width for `camera-pip`, fraction of canvas w (E1 PiP convention).
const PIP_WIDTH_RATIO: f64 = 0.25;
/// Assumed camera aspect for the PiP *box* (the camera itself is fitted
/// inside preserving its probed aspect, so any source works).
const PIP_BOX_ASPECT: f64 = 16.0 / 9.0;

/// Parsed `export.aspect` value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AspectParse {
    /// `"source"` or unset — keep document canvas.
    Source,
    /// Concrete `w:h` ratio.
    Ratio(f64, f64),
    /// Unrecognized string — caller warns and falls back to source.
    Unknown,
}

/// Layout template kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutTemplate {
    ScreenCenter,
    ScreenFillCrop,
    ScreenTopCameraBottom,
    CameraPip,
    /// Deferred: falls back to `screen-center` + structured warning (E5L spec
    /// §5 allows clean fallback for MVP).
    BlurBgFill,
}

impl LayoutTemplate {
    pub fn parse(id: &str) -> Option<Self> {
        Some(match id {
            TEMPLATE_SCREEN_CENTER => Self::ScreenCenter,
            TEMPLATE_SCREEN_FILL_CROP => Self::ScreenFillCrop,
            TEMPLATE_SCREEN_TOP_CAMERA_BOTTOM => Self::ScreenTopCameraBottom,
            TEMPLATE_CAMERA_PIP => Self::CameraPip,
            TEMPLATE_BLUR_BG_FILL => Self::BlurBgFill,
            _ => return None,
        })
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::ScreenCenter => TEMPLATE_SCREEN_CENTER,
            Self::ScreenFillCrop => TEMPLATE_SCREEN_FILL_CROP,
            Self::ScreenTopCameraBottom => TEMPLATE_SCREEN_TOP_CAMERA_BOTTOM,
            Self::CameraPip => TEMPLATE_CAMERA_PIP,
            Self::BlurBgFill => TEMPLATE_BLUR_BG_FILL,
        }
    }

    /// C3: `true` when the template owns the camera slot — `camera.layout`
    /// (and `camera.transform`) are then ignored with a warning.
    pub fn owns_camera_slot(self) -> bool {
        matches!(self, Self::ScreenTopCameraBottom | Self::CameraPip)
    }
}

/// Result of [`resolve_canvas`]: final output canvas + reporting.
#[derive(Debug, Clone)]
pub struct CanvasResolution {
    pub w: u32,
    pub h: u32,
    /// Effective aspect label for the report (`"16:9"`, `"9:16"`, … or a
    /// reduced `"w:h"` for non-standard ratios).
    pub aspect: String,
    /// aspect↔resolution mismatch warning (resolution won).
    pub mismatch: bool,
    pub warnings: Vec<String>,
}

/// Resolved layout plan consumed by `build_scene`/`build_argv`.
#[derive(Debug, Clone)]
pub struct LayoutPlan {
    /// Effective template id actually applied (post-fallback).
    pub template: String,
    /// Where the screen content is drawn, canvas px `(x,y,w,h)`.
    pub screen_rect: (i64, i64, i64, i64),
    /// `screen-fill-crop` → scale-to-cover + crop instead of fit + pad.
    pub fill_crop: bool,
    /// Template-owned camera box in canvas px (`None` → `camera.layout`
    /// hint path, C3).
    pub camera_slot: Option<RectF>,
    /// Canvas minus `safeMarginPct` (canvas px) — engine-placed overlays
    /// (camera slot, captions bottom margin) respect it.
    pub safe_rect: RectF,
    /// Safe margin fraction actually applied (post-clamp, 0..=MAX).
    pub safe_margin: f64,
    /// `(requested, effective, reason)` when a template fell back — export
    /// maps this to `FallbackEntry{layer:"layout"}`.
    pub fallback: Option<(String, String, String)>,
    pub warnings: Vec<String>,
}

/// Parse `export.aspect`: `"16:9"|"9:16"|"1:1"|"4:5"|"source"`.
pub fn parse_aspect(s: &str) -> AspectParse {
    if s == "source" {
        return AspectParse::Source;
    }
    let Some((a, b)) = s.split_once(':') else {
        return AspectParse::Unknown;
    };
    match (a.trim().parse::<f64>(), b.trim().parse::<f64>()) {
        (Ok(x), Ok(y)) if x > 0.0 && y > 0.0 => AspectParse::Ratio(x, y),
        _ => AspectParse::Unknown,
    }
}

/// Effective aspect label for a canvas size: known social ratios within
/// 1% tolerance, else a gcd-reduced `"w:h"`.
pub fn aspect_label(w: u32, h: u32) -> String {
    if w == 0 || h == 0 {
        return "source".into();
    }
    let r = w as f64 / h as f64;
    for (label, ar) in [
        ("16:9", 16.0 / 9.0),
        ("9:16", 9.0 / 16.0),
        ("1:1", 1.0),
        ("4:5", 4.0 / 5.0),
    ] {
        if (r - ar).abs() / ar < 0.01 {
            return label.into();
        }
    }
    let g = gcd(w, h);
    format!("{}:{}", w / g, h / g)
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a.max(1)
}

/// Aspect + resolution → final canvas (E5L-C). Deterministic rules:
/// - `aspect` unset/`"source"` → `resolution` or document canvas.
/// - `resolution` set → it wins; an aspect that disagrees (>1%) warns and
///   is reported as the *derived* canvas aspect.
/// - `aspect` alone → anchor rule: portrait aspects keep the doc canvas
///   HEIGHT, landscape/square keep the WIDTH; the other dimension follows
///   the ratio (even-rounded).
///
/// **Anchor-rule semantics (E5L-N1, deliberate):** the rule is NOT
/// "fit inside the doc box". It is idempotent — re-resolving on the
/// already-mutated canvas is a no-op, which is what keeps N1
/// `document_rev` stable (fit-inside would shrink ~1px per pass).
/// Consequence: for extreme aspect mismatches the *derived* dimension
/// can exceed the doc box (upscale), e.g. doc 2000x500 + aspect `1:1`
/// → 2000x2000 (height upscaled 4x, width kept). Common cases stay sane:
/// doc 1920x1080 + `9:16` → 608x1080 (height kept, width derived);
/// doc 1080x1920 + `16:9` → 1080x608. Users wanting a specific output
/// size should set `resolution` (which always wins) rather than rely on
/// aspect-only derivation. Social presets pin both `aspect` and
/// `resolution`, so they are unaffected.
pub fn resolve_canvas(
    aspect: Option<&str>,
    resolution: Option<ExportResolution>,
    doc_w: u32,
    doc_h: u32,
) -> CanvasResolution {
    let mut warnings = Vec::new();
    let mut mismatch = false;
    let doc = (doc_w.max(2), doc_h.max(2));

    let parsed = aspect.map(parse_aspect);
    if let Some(AspectParse::Unknown) = parsed {
        warnings.push(format!(
            "unknown export.aspect '{}' — using source canvas",
            aspect.unwrap_or("")
        ));
    }
    let ratio = match parsed {
        Some(AspectParse::Ratio(x, y)) => Some((x, y)),
        _ => None,
    };

    let (raw_w, raw_h) = match (ratio, resolution) {
        (Some((aw, ah)), Some(r)) => {
            let want = aw / ah;
            let got = r.w.max(1) as f64 / r.h.max(1) as f64;
            if (want - got).abs() / want > 0.01 {
                mismatch = true;
                warnings.push(format!(
                    "export.aspect conflicts with resolution {}x{} — resolution wins",
                    r.w, r.h
                ));
            }
            (r.w.max(2), r.h.max(2))
        }
        (Some((aw, ah)), None) => {
            // Anchor rule (E5L-C): portrait aspects keep the doc canvas
            // HEIGHT, landscape/square keep the WIDTH — the other dimension
            // follows the ratio (even-rounded). Deliberately NOT "fit inside
            // the doc box": that rule is not idempotent (re-deriving on the
            // mutated canvas shrinks again), which breaks N1 rev stability.
            // May exceed the doc box when the doc canvas is more extreme
            // than the target aspect — deterministic, documented.
            let (w, h) = if ah > aw {
                let h = doc.1;
                let w = ((h as f64 * aw / ah).round() as u32).max(2) & !1;
                (w.max(2), h)
            } else {
                let w = doc.0;
                let h = ((w as f64 * ah / aw).round() as u32).max(2) & !1;
                (w, h.max(2))
            };
            (w, h)
        }
        (None, Some(r)) => (r.w.max(2), r.h.max(2)),
        (None, None) => doc,
    };

    // E5L-N3: the output canvas must be even in both dimensions —
    // ffmpeg's scale/crop/pad targets and yuv420p encoding all require
    // it, and `screen-fill-crop` crops to the full canvas rect. Odd
    // inputs (explicit resolution, odd doc canvas) are rounded DOWN to
    // even with a warning rather than failing deep inside the filter
    // graph. Rounding is idempotent → N1 rev stability preserved.
    let mut w = raw_w.max(2);
    let mut h = raw_h.max(2);
    if w % 2 == 1 || h % 2 == 1 {
        warnings.push(format!(
            "canvas {}x{} has odd dimension — rounded down to {}x{} for yuv420p",
            w,
            h,
            w & !1,
            h & !1
        ));
        w &= !1;
        h &= !1;
    }
    CanvasResolution {
        w,
        h,
        aspect: aspect_label(w, h),
        mismatch,
        warnings,
    }
}

/// Clamp `safeMarginPct` (fraction of canvas per edge) to `0..=MAX`.
/// Returns `(applied, warning)`.
pub fn clamp_safe_margin(pct: f64) -> (f64, Option<String>) {
    if !pct.is_finite() || pct < 0.0 {
        return (
            0.0,
            Some(format!("safeMarginPct {pct} invalid — clamped to 0")),
        );
    }
    if pct > MAX_SAFE_MARGIN {
        return (
            MAX_SAFE_MARGIN,
            Some(format!(
                "safeMarginPct {pct} exceeds max {MAX_SAFE_MARGIN} — clamped"
            )),
        );
    }
    (pct, None)
}

/// Canvas minus safe margin (per-edge fraction of each dimension).
pub fn safe_rect(canvas_w: u32, canvas_h: u32, margin: f64) -> RectF {
    let mx = canvas_w as f64 * margin;
    let my = canvas_h as f64 * margin;
    RectF {
        x: mx,
        y: my,
        w: (canvas_w as f64 - 2.0 * mx).max(2.0),
        h: (canvas_h as f64 - 2.0 * my).max(2.0),
    }
}

/// Fit `src_w×src_h` preserving aspect, centered inside `area`
/// `(x,y,w,h)` canvas px → integer screen rect.
fn fit_in(src_w: u32, src_h: u32, area: (f64, f64, f64, f64)) -> (i64, i64, i64, i64) {
    let (ax, ay, aw, ah) = area;
    if src_w == 0 || src_h == 0 || aw <= 0.0 || ah <= 0.0 {
        return (ax as i64, ay as i64, aw.max(2.0) as i64, ah.max(2.0) as i64);
    }
    let scale = (aw / src_w as f64).min(ah / src_h as f64);
    // Even dimensions only: ffmpeg's scale/pad targets and yuv420p both
    // require them — an odd rect makes `pad` reject (scaled frame rounds
    // up to even and exceeds the pad size).
    let w = ((src_w as f64 * scale).round() as i64).max(2) & !1;
    let h = ((src_h as f64 * scale).round() as i64).max(2) & !1;
    (
        (ax + (aw - w as f64) / 2.0).round() as i64,
        (ay + (ah - h as f64) / 2.0).round() as i64,
        w,
        h,
    )
}

/// Resolve the effective layout plan (E5L-B/C/D).
///
/// `template_id`: `export.layoutTemplate` after preset merge (`None` →
/// `screen-center`). `safe_pct`: raw `export.safeMarginPct` (clamped
/// here). `src_size`: probed screen pixels.
///
/// Template fallbacks (`blur-bg-fill` MVP, unknown ids) degrade to
/// `screen-center` with `plan.fallback`/`plan.warnings` — never a panic.
pub fn resolve_layout(
    template_id: Option<&str>,
    canvas_w: u32,
    canvas_h: u32,
    src_size: (u32, u32),
    safe_pct: f64,
) -> LayoutPlan {
    let (cw, ch) = (canvas_w.max(2) as f64, canvas_h.max(2) as f64);
    let (safe_margin, safe_warn) = clamp_safe_margin(safe_pct);
    let mut warnings: Vec<String> = safe_warn.into_iter().collect();
    let safe = safe_rect(canvas_w, canvas_h, safe_margin);

    let requested = template_id.unwrap_or(TEMPLATE_SCREEN_CENTER);
    let mut fallback: Option<(String, String, String)> = None;
    let template = match LayoutTemplate::parse(requested) {
        Some(t) => t,
        None => {
            warnings.push(format!(
                "unknown layoutTemplate '{requested}' — using screen-center"
            ));
            fallback = Some((
                requested.to_string(),
                TEMPLATE_SCREEN_CENTER.to_string(),
                "unknown layoutTemplate".into(),
            ));
            LayoutTemplate::ScreenCenter
        }
    };
    // blur-bg-fill: real blurred-background fill is follow-up scope; MVP
    // falls back to screen-center (fit + solid pad) per spec §5/§8.
    let template = if template == LayoutTemplate::BlurBgFill {
        warnings.push(
            "layoutTemplate 'blur-bg-fill' not implemented — falling back to screen-center"
                .into(),
        );
        fallback = Some((
            TEMPLATE_BLUR_BG_FILL.to_string(),
            TEMPLATE_SCREEN_CENTER.to_string(),
            "blur-bg-fill deferred (MVP fallback)".into(),
        ));
        LayoutTemplate::ScreenCenter
    } else {
        template
    };

    let (screen_rect, fill_crop, camera_slot) = match template {
        LayoutTemplate::ScreenFillCrop => {
            ((0, 0, canvas_w as i64, canvas_h as i64), true, None)
        }
        LayoutTemplate::ScreenTopCameraBottom => {
            let band = (ch * STACK_CAMERA_BAND).round().max(2.0);
            // Screen fits into the top region (full width, above the band),
            // centered — letterbox inside the region, not the whole canvas.
            let screen = fit_in(src_size.0, src_size.1, (0.0, 0.0, cw, ch - band));
            let slot = RectF {
                x: safe.x,
                y: ch - band - safe.y,
                w: safe.w,
                h: band,
            };
            (screen, false, Some(slot))
        }
        LayoutTemplate::CameraPip => {
            let screen = fit_in(src_size.0, src_size.1, (0.0, 0.0, cw, ch));
            let pw = (cw * PIP_WIDTH_RATIO).min(cw - 2.0 * safe.x).max(2.0);
            let ph = (pw / PIP_BOX_ASPECT).min(ch - 2.0 * safe.y).max(2.0);
            let slot = RectF {
                x: (cw - safe.x - pw).max(safe.x),
                y: (ch - safe.y - ph).max(safe.y),
                w: pw,
                h: ph,
            };
            (screen, false, Some(slot))
        }
        // ScreenCenter + BlurBgFill(fallback above) share fit+pad.
        _ => (fit_in(src_size.0, src_size.1, (0.0, 0.0, cw, ch)), false, None),
    };

    LayoutPlan {
        template: template.id().to_string(),
        screen_rect,
        fill_crop,
        camera_slot,
        safe_rect: safe,
        safe_margin,
        fallback,
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_parse_and_slot_ownership() {
        assert_eq!(LayoutTemplate::parse("screen-center"), Some(LayoutTemplate::ScreenCenter));
        assert_eq!(LayoutTemplate::parse("screen-fill-crop"), Some(LayoutTemplate::ScreenFillCrop));
        assert_eq!(
            LayoutTemplate::parse("screen-top-camera-bottom"),
            Some(LayoutTemplate::ScreenTopCameraBottom)
        );
        assert_eq!(LayoutTemplate::parse("camera-pip"), Some(LayoutTemplate::CameraPip));
        assert_eq!(LayoutTemplate::parse("blur-bg-fill"), Some(LayoutTemplate::BlurBgFill));
        assert_eq!(LayoutTemplate::parse("bogus"), None);

        // C3 matrix: only stack + pip own the camera slot.
        assert!(!LayoutTemplate::ScreenCenter.owns_camera_slot());
        assert!(!LayoutTemplate::ScreenFillCrop.owns_camera_slot());
        assert!(LayoutTemplate::ScreenTopCameraBottom.owns_camera_slot());
        assert!(LayoutTemplate::CameraPip.owns_camera_slot());
        assert!(!LayoutTemplate::BlurBgFill.owns_camera_slot()); // falls back anyway
    }

    #[test]
    fn aspect_parse_known_and_unknown() {
        assert_eq!(parse_aspect("16:9"), AspectParse::Ratio(16.0, 9.0));
        assert_eq!(parse_aspect("9:16"), AspectParse::Ratio(9.0, 16.0));
        assert_eq!(parse_aspect("1:1"), AspectParse::Ratio(1.0, 1.0));
        assert_eq!(parse_aspect("4:5"), AspectParse::Ratio(4.0, 5.0));
        assert_eq!(parse_aspect("source"), AspectParse::Source);
        assert_eq!(parse_aspect("bogus"), AspectParse::Unknown);
        assert_eq!(parse_aspect("16"), AspectParse::Unknown);
        assert_eq!(parse_aspect("0:9"), AspectParse::Unknown);
    }

    #[test]
    fn resolve_canvas_aspect_only_anchors_doc_dim() {
        // Portrait aspect keeps doc height: 9:16 into 1920x1080 → 608x1080.
        let r = resolve_canvas(Some("9:16"), None, 1920, 1080);
        assert_eq!((r.w, r.h), (608, 1080));
        assert_eq!(r.aspect, "9:16");
        assert!(!r.mismatch);
        // Square keeps doc WIDTH: 1:1 into 1920x1080 → 1920x1920.
        let r = resolve_canvas(Some("1:1"), None, 1920, 1080);
        assert_eq!((r.w, r.h), (1920, 1920));
        assert_eq!(r.aspect, "1:1");
        // 4:5 into 1920x1080 → 864x1080.
        let r = resolve_canvas(Some("4:5"), None, 1920, 1080);
        assert_eq!((r.w, r.h), (864, 1080));
        // source → doc canvas unchanged.
        let r = resolve_canvas(Some("source"), None, 1920, 1080);
        assert_eq!((r.w, r.h), (1920, 1080));
        assert_eq!(r.aspect, "16:9");
    }

    #[test]
    fn resolve_canvas_aspect_only_is_idempotent() {
        // N1: re-deriving on the already-derived canvas must be a fixed
        // point — export mutates doc.canvas before revision() runs.
        for aspect in ["9:16", "1:1", "4:5", "16:9"] {
            let r1 = resolve_canvas(Some(aspect), None, 1920, 1080);
            let r2 = resolve_canvas(Some(aspect), None, r1.w, r1.h);
            assert_eq!((r1.w, r1.h), (r2.w, r2.h), "aspect {aspect} not idempotent");
        }
    }

    #[test]
    fn resolve_canvas_resolution_wins_with_mismatch_warning() {
        // Matching aspect+resolution → no warning.
        let r = resolve_canvas(
            Some("9:16"),
            Some(ExportResolution { w: 1080, h: 1920 }),
            1920, 1080,
        );
        assert_eq!((r.w, r.h), (1080, 1920));
        assert!(!r.mismatch && r.warnings.is_empty());

        // Conflicting → resolution wins, mismatch flagged, warning emitted.
        let r = resolve_canvas(
            Some("9:16"),
            Some(ExportResolution { w: 1920, h: 1080 }),
            640, 360,
        );
        assert_eq!((r.w, r.h), (1920, 1080));
        assert!(r.mismatch);
        assert!(r.warnings.iter().any(|w| w.contains("resolution wins")));
        assert_eq!(r.aspect, "16:9"); // derived, not requested
    }

    #[test]
    fn resolve_canvas_rounds_odd_dims_to_even() {
        // E5L-N3: odd canvas dims break ffmpeg scale/crop/pad + yuv420p.
        // Explicit odd resolution → rounded down + warning.
        let r = resolve_canvas(
            None,
            Some(ExportResolution { w: 1081, h: 1351 }),
            1920, 1080,
        );
        assert_eq!((r.w, r.h), (1080, 1350));
        assert!(r.warnings.iter().any(|w| w.contains("odd dimension")));
        // Odd doc canvas, no aspect/resolution → still even.
        let r = resolve_canvas(None, None, 1001, 999);
        assert_eq!((r.w, r.h), (1000, 998));
        assert!(r.warnings.iter().any(|w| w.contains("odd dimension")));
        // Idempotent: re-resolve on the rounded canvas → no warning.
        let r2 = resolve_canvas(None, None, r.w, r.h);
        assert_eq!((r2.w, r2.h), (1000, 998));
        assert!(r2.warnings.is_empty());
    }

    #[test]
    fn safe_margin_clamps_with_warning() {
        assert_eq!(clamp_safe_margin(0.1).0, 0.1);
        assert!(clamp_safe_margin(0.1).1.is_none());
        let (v, w) = clamp_safe_margin(0.5);
        assert_eq!(v, MAX_SAFE_MARGIN);
        assert!(w.unwrap().contains("clamped"));
        let (v, w) = clamp_safe_margin(-0.2);
        assert_eq!(v, 0.0);
        assert!(w.is_some());
        let (v, w) = clamp_safe_margin(f64::NAN);
        assert_eq!(v, 0.0);
        assert!(w.is_some());
    }

    #[test]
    fn layout_screen_center_letterboxes() {
        // 4:3 source into 16:9 canvas → pillarbox, camera slot None (hint path).
        let p = resolve_layout(Some("screen-center"), 1920, 1080, (1440, 1080), 0.0);
        assert_eq!(p.template, "screen-center");
        assert_eq!(p.screen_rect, (240, 0, 1440, 1080));
        assert!(!p.fill_crop);
        assert!(p.camera_slot.is_none());
        assert!(p.fallback.is_none());
    }

    #[test]
    fn layout_fill_crop_covers_canvas() {
        let p = resolve_layout(Some("screen-fill-crop"), 1920, 1080, (1440, 1080), 0.0);
        assert_eq!(p.screen_rect, (0, 0, 1920, 1080));
        assert!(p.fill_crop);
        assert!(p.camera_slot.is_none());
    }

    #[test]
    fn layout_stack_owns_bottom_camera_slot() {
        let p = resolve_layout(
            Some("screen-top-camera-bottom"), 1080, 1920, (1080, 1920), 0.0,
        );
        assert!(p.fill_crop == false);
        let slot = p.camera_slot.expect("stack owns camera slot");
        // Band = 30% of 1920 = 576, bottom-aligned, full width (m=0).
        assert!((slot.h - 576.0).abs() < 1.0);
        assert!((slot.y + slot.h - 1920.0).abs() < 1.0);
        assert!((slot.x).abs() < 1.0 && (slot.w - 1080.0).abs() < 1.0);
        // Screen fits into top 1344px region: 9:16 source is height-bound
        // → h=1344, w=756, centered horizontally (x=162).
        let (x, y, w, h) = p.screen_rect;
        assert_eq!((x, y, w, h), (162, 0, 756, 1344));
    }

    #[test]
    fn layout_pip_slot_inside_safe_margin() {
        let p = resolve_layout(Some("camera-pip"), 1920, 1080, (1920, 1080), 0.1);
        let slot = p.camera_slot.expect("pip owns camera slot");
        // pip_w = 25% of 1920 = 480; safe margin 10% → x ≤ 1920-192-480=1248.
        assert!(slot.x + slot.w <= 1920.0 - 192.0 + 1.0);
        assert!(slot.y + slot.h <= 1080.0 - 108.0 + 1.0);
        assert!(slot.x >= 192.0 - 1.0 && slot.y >= 108.0 - 1.0);
        // Screen is the plain center fit.
        assert_eq!(p.screen_rect, (0, 0, 1920, 1080));
    }

    #[test]
    fn layout_safe_margin_shrinks_slot() {
        let p0 = resolve_layout(Some("camera-pip"), 1000, 1000, (1000, 1000), 0.0);
        let p1 = resolve_layout(Some("camera-pip"), 1000, 1000, (1000, 1000), 0.1);
        let s0 = p0.camera_slot.unwrap();
        let s1 = p1.camera_slot.unwrap();
        // Same box size; the safe margin pulls the right/bottom edges in.
        assert!(s1.x + s1.w < s0.x + s0.w, "safe margin must pull PiP left edge in");
        assert!(s1.y + s1.h < s0.y + s0.h, "safe margin must pull PiP bottom edge in");
        assert!((p1.safe_margin - 0.1).abs() < 1e-9);
    }

    #[test]
    fn layout_blur_bg_fill_and_unknown_fall_back_to_center() {
        let p = resolve_layout(Some("blur-bg-fill"), 1920, 1080, (1440, 1080), 0.0);
        assert_eq!(p.template, "screen-center");
        assert_eq!(p.screen_rect, (240, 0, 1440, 1080));
        let (req, eff, _) = p.fallback.clone().unwrap();
        assert_eq!(req, "blur-bg-fill");
        assert_eq!(eff, "screen-center");
        assert!(p.warnings.iter().any(|w| w.contains("blur-bg-fill")));

        let p = resolve_layout(Some("no-such-template"), 640, 360, (640, 360), 0.0);
        assert_eq!(p.template, "screen-center");
        assert_eq!(p.fallback.unwrap().0, "no-such-template");
    }

    #[test]
    fn layout_none_defaults_to_screen_center() {
        let p = resolve_layout(None, 640, 360, (640, 360), 0.0);
        assert_eq!(p.template, "screen-center");
        assert_eq!(p.screen_rect, (0, 0, 640, 360));
        assert!(p.camera_slot.is_none() && p.fallback.is_none());
    }

    #[test]
    fn aspect_label_known_and_reduced() {
        assert_eq!(aspect_label(1920, 1080), "16:9");
        assert_eq!(aspect_label(1080, 1920), "9:16");
        assert_eq!(aspect_label(1080, 1080), "1:1");
        assert_eq!(aspect_label(1080, 1350), "4:5");
        assert_eq!(aspect_label(1000, 700), "10:7");
        assert_eq!(aspect_label(0, 0), "source");
    }
}
