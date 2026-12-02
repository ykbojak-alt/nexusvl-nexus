//! Built-in export preset catalog + resolution (E5 §2, CORE scope).
//!
//! The catalog is data-driven: [`CATALOG_JSON`] is embedded at compile time
//! (single source of truth, ships inside the binary — no runtime file IO).
//! Explicit `export.*` fields on the document always win over preset
//! defaults; the resolved values are what the report/encoder sees.

use crate::document::{ExportResolution, ExportSettings};
use serde::{Deserialize, Serialize};

/// Embedded preset catalog (§2.2 MVP set).
const CATALOG_JSON: &str = include_str!("presets.json");

/// `resolution`/`fps`/`aspect` accept either a concrete value or the
/// literal `"source"` (= keep the document/source value).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
enum SourceOr<T> {
    Source(String),
    Value(T),
}

impl<T: Copy> SourceOr<T> {
    fn resolve(self) -> Option<T> {
        match self {
            SourceOr::Source(s) if s == "source" => None,
            SourceOr::Source(_) => None, // unknown marker → treat as source
            SourceOr::Value(v) => Some(v),
        }
    }
}

/// One preset row (§2.1). Field names mirror `export.*` on the wire.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportPreset {
    pub id: String,
    pub label: String,
    pub container: String,
    pub video_codec: String,
    pub audio_codec: String,
    /// `"draft" | "balanced" | "high" | "archive"`.
    pub quality: String,
    resolution: Option<SourceOr<ExportResolution>>,
    fps: Option<SourceOr<u32>>,
    /// `"16:9" | "9:16" | "1:1" | "4:5" | "source"`.
    pub aspect: Option<String>,
    pub layout_template: Option<String>,
    /// `"auto" | "hw_prefer" | "sw_only"`.
    pub encoder_policy: Option<String>,
}

impl ExportPreset {
    /// Concrete resolution, `None` for `"source"`/unset.
    pub fn resolution(&self) -> Option<ExportResolution> {
        self.resolution.clone().and_then(SourceOr::resolve)
    }

    pub fn fps(&self) -> Option<u32> {
        self.fps.clone().and_then(SourceOr::resolve)
    }

    /// `"source"` aspect → `None`.
    pub fn aspect(&self) -> Option<String> {
        self.aspect.as_deref().and_then(|a| (a != "source").then(|| a.to_string()))
    }
}

/// The full built-in catalog, parsed once per call (tiny — 6 rows).
pub fn catalog() -> Vec<ExportPreset> {
    serde_json::from_str(CATALOG_JSON).expect("built-in preset catalog is valid JSON")
}

/// Look up a preset by id; `None` when unknown.
pub fn find(id: &str) -> Option<ExportPreset> {
    catalog().into_iter().find(|p| p.id == id)
}

/// Effective export settings after preset + explicit-field merge.
///
/// Precedence: explicit document `export.*` value > preset value > engine
/// default. `preset_id` records which preset (if any) was applied.
#[derive(Debug, Clone, serde::Serialize)]
pub struct EffectiveExport {
    pub preset_id: String,
    pub preset_label: Option<String>,
    pub container: String,
    pub video_codec: String,
    pub audio_codec: String,
    pub audio_policy: String,
    pub encoder_preset: String,
    pub quality: String,
    pub crf: Option<u32>,
    pub bitrate_kbps: Option<u32>,
    /// Effective output canvas; `None` = document canvas.
    pub resolution: Option<ExportResolution>,
    pub fps: Option<u32>,
    pub aspect: Option<String>,
    pub layout_template: Option<String>,
    /// `auto|hw_prefer|sw_only` encoder policy.
    pub encoder_policy: String,
    pub hw_accel: Option<String>,
    pub metadata: Option<crate::document::ExportMetadata>,
    pub thumbnail: Option<crate::document::ExportThumbnail>,
}

/// Merge `doc.export` over `preset` (when `preset_id` resolves).
/// Unknown preset id → `Err` listing valid ids (structured, not panic).
pub fn resolve(doc_export: &ExportSettings) -> Result<EffectiveExport, String> {
    // `"mp4-h264"` is the E0/E1 engine-default preset id — it names the
    // arg profile, not a catalog preset, so it resolves to "no preset".
    let preset = if doc_export.preset_id.is_empty() || doc_export.preset_id == "mp4-h264" {
        None
    } else {
        match find(&doc_export.preset_id) {
            Some(p) => Some(p),
            None => {
                let ids: Vec<String> = catalog().into_iter().map(|p| p.id).collect();
                return Err(format!(
                    "unknown export presetId '{}' (available: {})",
                    doc_export.preset_id,
                    ids.join(", ")
                ));
            }
        }
    };

    let pick = |explicit: &Option<String>, preset_v: Option<String>, default: &str| -> String {
        explicit.clone().filter(|s| !s.is_empty()).or(preset_v).unwrap_or_else(|| default.into())
    };

    let quality = pick(&doc_export.quality, preset.as_ref().map(|p| p.quality.clone()), "balanced");

    Ok(EffectiveExport {
        preset_id: doc_export.preset_id.clone(),
        preset_label: preset.as_ref().map(|p| p.label.clone()),
        container: pick(&doc_export.container, preset.as_ref().map(|p| p.container.clone()), "mp4"),
        video_codec: pick(&doc_export.video_codec, preset.as_ref().map(|p| p.video_codec.clone()), "h264"),
        audio_codec: pick(&doc_export.audio_codec, preset.as_ref().map(|p| p.audio_codec.clone()), "aac"),
        audio_policy: if doc_export.audio_policy.is_empty() {
            preset.as_ref().map(|_| "copy_if_aac_else_aac".to_string()).unwrap_or_default()
        } else {
            doc_export.audio_policy.clone()
        },
        encoder_preset: if doc_export.encoder_preset.is_empty() {
            "veryfast".into()
        } else {
            doc_export.encoder_preset.clone()
        },
        quality,
        crf: doc_export.crf,
        bitrate_kbps: doc_export.bitrate_kbps,
        resolution: doc_export.resolution.or_else(|| preset.as_ref().and_then(|p| p.resolution())),
        fps: doc_export.fps.or_else(|| preset.as_ref().and_then(|p| p.fps())),
        aspect: doc_export.aspect.clone().or_else(|| preset.as_ref().and_then(|p| p.aspect())),
        layout_template: doc_export
            .layout_template
            .clone()
            .or_else(|| preset.as_ref().and_then(|p| p.layout_template.clone())),
        encoder_policy: doc_export
            .encoder
            .clone()
            .filter(|s| !s.is_empty())
            .or_else(|| preset.as_ref().and_then(|p| p.encoder_policy.clone()))
            .unwrap_or_else(|| "auto".into()),
        hw_accel: doc_export.hw_accel.clone(),
        metadata: doc_export.metadata.clone(),
        thumbnail: doc_export.thumbnail.clone(),
    })
}

/// §3.3 quality → default CRF when the document didn't pin one.
/// `archive` = very low CRF / high bitrate (h264 is not lossless — the
/// report marks it via `quality`, callers may warn).
pub fn default_crf(quality: &str) -> u32 {
    match quality {
        "draft" => 23,
        "high" => 18,
        "archive" => 10,
        _ => 20, // balanced + unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_has_mvp_plus_social_layout_presets() {
        let c = catalog();
        assert_eq!(c.len(), 12);
        for id in [
            "mp4-1080p30-balanced",
            "mp4-1080p60-high",
            "mp4-720p30-draft",
            "mp4-vertical-1080x1920",
            "mp4-square-1080",
            "mp4-4x5-720x900-draft",
            "mp4-4x5-1080x1350",
            "mp4-4x5-1080x1350-topcam",
            "mp4-vertical-1080x1920-topcam",
            "mp4-vertical-1080x1920-pip",
            "mp4-square-1080-pip",
            "source-match-archive",
        ] {
            assert!(find(id).is_some(), "missing preset {id}");
        }
    }

    #[test]
    fn social_layout_presets_carry_template_and_aspect() {
        // W-ED-PRESETS-CATALOG: 4:5 canvas + ladder templates must be
        // reachable via preset ids, not only --aspect/--layout flags.
        let p45 = find("mp4-4x5-1080x1350").unwrap();
        let r = p45.resolution().unwrap();
        assert_eq!((r.w, r.h), (1080, 1350));
        assert_eq!(p45.aspect().as_deref(), Some("4:5"));
        assert_eq!(p45.layout_template.as_deref(), Some("screen-center"));

        // Draft-tier 4:5 at the smaller social resolution.
        let d45 = find("mp4-4x5-720x900-draft").unwrap();
        let dr = d45.resolution().unwrap();
        assert_eq!((dr.w, dr.h), (720, 900));
        assert_eq!(d45.aspect().as_deref(), Some("4:5"));
        assert_eq!(d45.quality, "draft");

        for (id, template) in [
            ("mp4-4x5-1080x1350-topcam", "screen-top-camera-bottom"),
            ("mp4-vertical-1080x1920-topcam", "screen-top-camera-bottom"),
            ("mp4-vertical-1080x1920-pip", "camera-pip"),
            ("mp4-square-1080-pip", "camera-pip"),
        ] {
            let p = find(id).unwrap();
            assert_eq!(p.layout_template.as_deref(), Some(template), "{id}");
            // Every ladder preset must also pin a concrete social aspect.
            assert!(p.aspect().is_some(), "{id} aspect");
        }
    }

    #[test]
    fn source_markers_resolve_to_none() {
        let p = find("source-match-archive").unwrap();
        assert!(p.resolution().is_none());
        assert!(p.fps().is_none());
        assert!(p.aspect().is_none());
        let v = find("mp4-1080p30-balanced").unwrap();
        assert_eq!(v.resolution().unwrap().w, 1920);
        assert_eq!(v.fps(), Some(30));
        assert_eq!(v.aspect().as_deref(), Some("16:9"));
    }

    #[test]
    fn explicit_fields_override_preset() {
        let mut e = ExportSettings {
            preset_id: "mp4-720p30-draft".into(),
            crf: Some(15),
            resolution: Some(ExportResolution { w: 640, h: 360 }),
            ..Default::default()
        };
        let r = resolve(&e).unwrap();
        assert_eq!(r.container, "mp4");
        assert_eq!(r.quality, "draft"); // from preset
        assert_eq!(r.crf, Some(15)); // explicit wins over quality default
        assert_eq!(r.resolution.unwrap().w, 640); // explicit wins
        assert_eq!(r.fps, Some(30)); // from preset

        // Empty preset id → engine defaults.
        e.preset_id = String::new();
        let r2 = resolve(&e).unwrap();
        assert_eq!(r2.container, "mp4");
        assert_eq!(r2.quality, "balanced");
        assert!(r2.resolution.is_some()); // explicit still applies

        // Unknown preset → structured error.
        e.preset_id = "nope".into();
        assert!(resolve(&e).unwrap_err().contains("nope"));
    }

    #[test]
    fn quality_crf_mapping() {
        assert_eq!(default_crf("draft"), 23);
        assert_eq!(default_crf("balanced"), 20);
        assert_eq!(default_crf("high"), 18);
        assert_eq!(default_crf("archive"), 10);
        assert_eq!(default_crf("bogus"), 20);
    }
}
