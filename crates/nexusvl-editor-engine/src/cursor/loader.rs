//! `cursor.json` v1 loader/validator (E2-T1, spec §1.1/§6).
//!
//! Wire format (R3 artifact, written by `nexusvl-recorder::cursor`):
//! `{version, captureRect{x,y,w,h}, scaleFactor, samples[{t,x,y,kind,shape?,button?}]}`.
//! `t` is seconds since capture epoch; `x`/`y` normalized 0..=1 inside
//! `captureRect` and are clamped on load. `version != 1` is a hard error;
//! missing file is the caller's warning path (returns `Err` here).

use crate::cursor::{CursorKind, CursorShape, CursorSampleRt};
use crate::error::{EngineError, Result};
use crate::layout::RectF;
use serde::Deserialize;
use std::path::Path;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CursorFile {
    version: u32,
    capture_rect: WireRect,
    #[serde(default = "one")]
    scale_factor: f64,
    #[serde(default)]
    samples: Vec<WireSample>,
}

#[derive(Debug, Deserialize)]
struct WireRect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireSample {
    t: f64,
    x: f64,
    y: f64,
    kind: String,
    #[serde(default)]
    shape: Option<String>,
}

fn one() -> f64 {
    1.0
}

/// Loaded cursor.json content (source timeline, ms).
#[derive(Debug)]
pub struct LoadedCursor {
    pub capture_rect: RectF,
    pub scale_factor: f64,
    /// Sorted by source time; `x`/`y` clamped to 0..=1; non-finite dropped.
    pub samples: Vec<CursorSampleRt>,
    /// Non-fatal issues (unknown kinds/shapes skipped, etc.).
    pub warnings: Vec<String>,
}

/// Parse + validate cursor.json bytes. `path` is only for error messages.
pub fn parse(bytes: &[u8], path: &Path) -> Result<LoadedCursor> {
    let f: CursorFile = serde_json::from_slice(bytes).map_err(|e| {
        EngineError::Artifact(format!("cursor.json parse ({}): {e}", path.display()))
    })?;
    if f.version != 1 {
        return Err(EngineError::Artifact(format!(
            "cursor.json version {} unsupported (expected 1)",
            f.version
        )));
    }
    let mut warnings = Vec::new();
    let mut samples = Vec::with_capacity(f.samples.len());
    let mut skipped_kind = 0u32;
    let mut skipped_shape = 0u32;
    for (i, s) in f.samples.iter().enumerate() {
        if !s.t.is_finite() || s.t < 0.0 {
            warnings.push(format!("cursor sample {i}: bad t={} skipped", s.t));
            continue;
        }
        let kind = match CursorKind::parse(&s.kind) {
            Some(k) => k,
            None => {
                skipped_kind += 1;
                continue;
            }
        };
        let shape = match s.shape.as_deref() {
            None | Some("") => CursorShape::Default,
            Some(name) => match CursorShape::parse(name) {
                Some(sh) => sh,
                None => {
                    skipped_shape += 1;
                    CursorShape::Default
                }
            },
        };
        samples.push(CursorSampleRt {
            t_ms: s.t * 1000.0,
            src_ms: s.t * 1000.0,
            x: s.x.clamp(0.0, 1.0),
            y: s.y.clamp(0.0, 1.0),
            kind,
            shape,
        });
    }
    if skipped_kind > 0 {
        warnings.push(format!("{skipped_kind} cursor sample(s) skipped (unknown kind)"));
    }
    if skipped_shape > 0 {
        warnings.push(format!("{skipped_shape} cursor sample(s) had unknown shape — default used"));
    }
    if !f.capture_rect.w.is_finite() || f.capture_rect.w <= 0.0
        || !f.capture_rect.h.is_finite() || f.capture_rect.h <= 0.0
    {
        return Err(EngineError::Artifact("cursor.json captureRect has non-positive size".into()));
    }
    samples.sort_by(|a, b| a.src_ms.partial_cmp(&b.src_ms).unwrap_or(std::cmp::Ordering::Equal));
    Ok(LoadedCursor {
        capture_rect: RectF {
            x: f.capture_rect.x,
            y: f.capture_rect.y,
            w: f.capture_rect.w,
            h: f.capture_rect.h,
        },
        scale_factor: if f.scale_factor.is_finite() && f.scale_factor > 0.0 { f.scale_factor } else { 1.0 },
        samples,
        warnings,
    })
}

/// Load from disk (missing file → `Err`, caller warns and continues).
pub fn load(path: &Path) -> Result<LoadedCursor> {
    let bytes = std::fs::read(path)
        .map_err(|e| EngineError::Artifact(format!("cursor.json read ({}): {e}", path.display())))?;
    parse(&bytes, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    const V1: &str = r#"{
        "version": 1,
        "captureRect": {"x":0,"y":0,"w":1920,"h":1080},
        "scaleFactor": 1.0,
        "samples": [
            {"t":0.0,"x":0.5,"y":0.5,"kind":"move"},
            {"t":0.5,"x":1.7,"y":-0.2,"kind":"down","shape":"pointer"},
            {"t":1.0,"x":0.1,"y":0.9,"kind":"up","shape":"bogus"}
        ]
    }"#;

    #[test]
    fn loads_v1_clamps_and_defaults() {
        let l = parse(V1.as_bytes(), Path::new("cursor.json")).unwrap();
        assert_eq!(l.samples.len(), 3);
        assert_eq!(l.samples[1].x, 1.0, "x clamped");
        assert_eq!(l.samples[1].y, 0.0, "y clamped");
        assert_eq!(l.samples[1].kind, CursorKind::Down);
        assert_eq!(l.samples[1].shape, CursorShape::Pointer);
        assert_eq!(l.samples[2].shape, CursorShape::Default, "unknown shape → default + warning");
        assert!(l.warnings.iter().any(|w| w.contains("unknown shape")));
        assert_eq!(l.samples[0].t_ms, 0.0);
        assert_eq!(l.samples[2].src_ms, 1000.0);
    }

    #[test]
    fn rejects_v2() {
        let bad = V1.replace("\"version\": 1", "\"version\": 2");
        let e = parse(bad.as_bytes(), Path::new("c.json")).unwrap_err();
        assert!(e.to_string().contains("version 2"), "{e}");
    }

    #[test]
    fn rejects_bad_json_and_missing_version() {
        assert!(parse(b"{}", Path::new("c.json")).is_err());
        assert!(parse(b"not json", Path::new("c.json")).is_err());
    }

    #[test]
    fn unsorted_samples_get_sorted() {
        let j = r#"{"version":1,"captureRect":{"x":0,"y":0,"w":100,"h":100},
            "samples":[{"t":2.0,"x":0.1,"y":0.1,"kind":"move"},{"t":1.0,"x":0.2,"y":0.2,"kind":"move"}]}"#;
        let l = parse(j.as_bytes(), Path::new("c.json")).unwrap();
        assert!(l.samples[0].src_ms < l.samples[1].src_ms);
    }

    #[test]
    fn empty_samples_ok() {
        let j = r#"{"version":1,"captureRect":{"x":0,"y":0,"w":100,"h":100},"samples":[]}"#;
        let l = parse(j.as_bytes(), Path::new("c.json")).unwrap();
        assert!(l.samples.is_empty());
    }
}
