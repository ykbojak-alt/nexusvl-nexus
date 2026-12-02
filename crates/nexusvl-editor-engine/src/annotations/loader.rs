//! `annotations.json` reader shared by contract validation and export
//! (CODEX E0-review N2 — ONE parse path, no divergent behavior).
//!
//! Two on-disk forms (MED-4):
//! - object with `"version"` → normalized timed document (v1; `>1` hard error);
//! - top-level array → LEGACY per-video pixel-space list → converted via
//!   [`AnnotationDocument::from_legacy`] (`was_legacy = true`, caller warns).
//!
//! `pixel_w`/`pixel_h` are the SOURCE pixel dimensions the legacy coords are
//! expressed in (capture size / probed source size — NOT the output canvas,
//! which may differ under presets).

use nexusvl_recorder::project::AnnotationDocument;
use serde_json::Value;

/// Parse outcome: the document plus whether the legacy array form was seen.
#[derive(Debug)]
pub struct ParsedAnnotations {
    pub doc: AnnotationDocument,
    pub was_legacy: bool,
}

/// Parse annotation JSON text. Errors are human-readable strings; callers
/// route them to errors-vs-warnings (a `"version"` substring marks the
/// hard-error class, matching the historical contract behavior).
pub fn parse(text: &str, pixel_w: u32, pixel_h: u32) -> Result<ParsedAnnotations, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if v.is_array() {
        let legacy: Vec<nexusvl_recorder::Annotation> =
            serde_json::from_value(v).map_err(|e| e.to_string())?;
        return Ok(ParsedAnnotations {
            doc: AnnotationDocument::from_legacy(&legacy, pixel_w, pixel_h),
            was_legacy: true,
        });
    }
    let doc: AnnotationDocument = serde_json::from_value(v).map_err(|e| e.to_string())?;
    if doc.version > 1 {
        return Err(format!("annotations.json version {} > 1 — hard error", doc.version));
    }
    Ok(ParsedAnnotations { doc, was_legacy: false })
}

/// Load + parse from disk (missing/unreadable → `Err`).
pub fn load(path: &std::path::Path, pixel_w: u32, pixel_h: u32) -> Result<ParsedAnnotations, String> {
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    parse(&text, pixel_w, pixel_h)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v1_object_parses() {
        let j = r#"{"version":1,"items":[{"id":"a","kind":"text","startMs":0,"endMs":1000,"x":0.1,"y":0.1,"w":0.2,"h":0.05,"text":"hi"}]}"#;
        let p = parse(j, 1920, 1080).unwrap();
        assert!(!p.was_legacy);
        assert_eq!(p.doc.items.len(), 1);
    }

    #[test]
    fn legacy_array_converts() {
        // Legacy Annotation wire: pixel coords, plain array.
        let j = r##"[{"id":"a","kind":"text","startMs":0,"endMs":500,"x":960,"y":540,"w":100,"h":40,"text":"hi","color":"#FFD400","size":36,"filled":false}]"##;
        let p = parse(j, 1920, 1080).unwrap();
        assert!(p.was_legacy);
        assert_eq!(p.doc.items.len(), 1);
        // 960/1920 = 0.5 normalized.
        assert!((p.doc.items[0].x - 0.5).abs() < 1e-9);
    }

    #[test]
    fn version_over_one_hard_errors() {
        let j = r#"{"version":2,"items":[]}"#;
        let e = parse(j, 100, 100).unwrap_err();
        assert!(e.contains("version"), "{e}");
    }

    #[test]
    fn garbage_errors() {
        assert!(parse("not json", 100, 100).is_err());
        // "{}" deserializes (serde defaults) → version 0; the *caller*
        // warns on version != 1, parse itself succeeds.
        let p = parse("{}", 100, 100).unwrap();
        assert_eq!(p.doc.version, 0);
    }
}
