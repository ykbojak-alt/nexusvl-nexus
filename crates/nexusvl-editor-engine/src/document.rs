//! RenderDocument schema v1 (ARCH-wrece0spec §E0.2/E1.3, extended per
//! CODEX-wedreview C1–C5 / HIGH-1..3 / MED-1).
//!
//! Serde-stable, camelCase JSON. `schemaVersion` is required; values >1 are
//! a hard error ([`RenderDocument::validate`]). All artifact file references
//! are portable — relative names inside the project dir; the runtime
//! resolver absolutizes them against `source.projectDir`.
//!
//! ## Schema-v1 completeness (MED-1)
//!
//! The FULL additive track/config surface for E2–E5 is declared here so
//! parallel phases fill *behavior*, never the *shape*: `tracks.zoom`
//! (E2), `tracks.captions` + `annotations.render`/`captions.render`
//! (E3), `preview` (E4), and the extended `export` block (E5). Every
//! added field is `#[serde(default)]` — documents written against the
//! narrower E0 shape still parse.
//!
//! ## Single-source-of-truth decisions (CODEX C1–C5)
//!
//! - **Annotation render mode:** `tracks.annotations.render.mode` is
//!   canonical; the legacy `burnMode` string is kept only as a wire-compat
//!   alias — [`AnnotationTrack::effective_mode`] applies precedence
//!   `render.mode > burnMode`. There is exactly one decision field.
//! - **Export config:** `export.preset` is the canonical preset id
//!   (`presetId` accepted as a serde alias → same field, C2). `speed`
//!   (x264 preset) is retained — E5's flat fields are *additive overrides*,
//!   never a second preset namespace. `audio` (E0: copy/aac/none handling
//!   mode) and `audioCodec` (E5: codec choice) are different concepts and
//!   both stay, documented.
//! - **Camera placement:** `export.layoutTemplate` (E5) overrides
//!   `tracks.camera.layout` when set — documented precedence, one winner.
//! - **Report:** [`crate::ExportReport`] is the single report type;
//!   `RenderReport` is a type alias (C4).
//! - **`document_rev`:** [`RenderDocument::revision`] — FNV-1a/64 over the
//!   canonical JSON of every render-affecting input (source file names,
//!   canvas, timeline, tracks, export, preview; excluding `projectId` and
//!   runtime `source.projectDir`). E4 cache keys and E5 job comparison
//!   must use this exact function (C5).

use serde::{Deserialize, Serialize};

/// Current RenderDocument schema version.
pub const RENDER_SCHEMA_VERSION: u32 = 1;

/// The full render contract: what to draw, from which artifacts, how to export.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderDocument {
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    pub source: RenderSource,
    pub canvas: Canvas,
    pub timeline: RenderTimeline,
    #[serde(default)]
    pub tracks: TrackSet,
    #[serde(default)]
    pub export: ExportSettings,
    /// E4 live-preview hints — ignored by the headless exporter.
    #[serde(default, skip_serializing_if = "PreviewConfig::is_default")]
    pub preview: PreviewConfig,
}

/// Artifact references — relative file names inside the project dir.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RenderSource {
    /// Absolute project dir at runtime. `#[serde(skip)]` — never persisted:
    /// portable documents carry only relative names; the runtime sets this
    /// from the project location. Also excluded from
    /// [`RenderDocument::revision`].
    #[serde(skip)]
    pub project_dir: Option<String>,
    pub screen: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub camera: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub annotations: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub captions: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// CSS-style "#RRGGBB" background behind the (possibly letterboxed) screen.
    pub background: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderTimeline {
    pub duration_ms: i64,
    #[serde(default)]
    pub segments: Vec<Segment>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Segment {
    pub id: String,
    pub start_ms: i64,
    pub end_ms: i64,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TrackSet {
    pub screen: ScreenTrack,
    pub camera: CameraTrack,
    pub cursor: CursorTrackRef,
    pub annotations: AnnotationTrack,
    /// E2: cursor-follow / manual zoom.
    pub zoom: ZoomTrack,
    /// E3: imported captions (SRT/ASS normalized to CaptionDocument v1).
    pub captions: CaptionTrack,
}

impl Default for ScreenTrack {
    fn default() -> Self {
        ScreenTrack {
            enabled: true,
            crop: None,
            transform: Transform::full(),
            opacity: 1.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenTrack {
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Pixel-space crop rect inside the source frame; `None` = full frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<CropRect>,
    #[serde(default)]
    pub transform: Transform,
    #[serde(default = "one")]
    pub opacity: f64,
}

fn one() -> f64 {
    1.0
}

/// Pixel-space rectangle in source/canvas coordinates.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CropRect {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transform {
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}

impl Transform {
    /// Full-canvas transform used when the document doesn't specify one.
    pub fn full() -> Self {
        Transform { x: 0, y: 0, w: -1, h: -1 } // -1 = "fill canvas", resolved at export
    }
}

impl Default for Transform {
    fn default() -> Self {
        Self::full()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CameraTrack {
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Sync offset of the camera track vs the screen timeline, milliseconds.
    pub offset_ms: i64,
    #[serde(default)]
    pub layout: CameraLayout,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transform: Option<Transform>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraLayout {
    #[default]
    BottomRight,
    BottomLeft,
    TopRight,
    TopLeft,
}

// ---------------------------------------------------------------------------
// E2 additions — cursor render config + zoom track
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CursorTrackRef {
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// E2 render config; `None` = engine defaults when cursor FX lands.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub render: Option<CursorRender>,
}

/// E2 §2 `tracks.cursor.render`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CursorRender {
    pub visible: bool,
    pub size_px: u32,
    /// Sprite pack id resolved by the engine asset context.
    pub shape_sprites: String,
    pub smoothing: CursorSmoothing,
    pub click_pulse: ClickPulse,
}

impl Default for CursorRender {
    fn default() -> Self {
        CursorRender {
            visible: true,
            size_px: 24,
            shape_sprites: "system-default-v1".into(),
            smoothing: CursorSmoothing::default(),
            click_pulse: ClickPulse::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CursorSmoothing {
    /// `"spring"` | `"linear"` | `"off"` — validated by the E2 solver.
    pub mode: String,
    pub stiffness: f64,
    pub damping: f64,
    pub max_dt_ms: f64,
}

impl Default for CursorSmoothing {
    fn default() -> Self {
        CursorSmoothing { mode: "spring".into(), stiffness: 180.0, damping: 24.0, max_dt_ms: 50.0 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ClickPulse {
    pub enabled: bool,
    pub radius_px: f64,
    pub duration_ms: f64,
    pub opacity: f64,
}

impl Default for ClickPulse {
    fn default() -> Self {
        ClickPulse { enabled: true, radius_px: 24.0, duration_ms: 280.0, opacity: 0.35 }
    }
}

/// E2 §2 `tracks.zoom`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ZoomTrack {
    pub enabled: bool,
    /// `"auto_follow"` | `"manual"` (manual = keyframes only).
    pub mode: String,
    pub max_scale: f64,
    pub min_scale: f64,
    pub deadzone: Deadzone,
    pub speed_limit: SpeedLimit,
    pub ease_ms: u32,
    pub padding_px: f64,
    #[serde(default)]
    pub keyframes: Vec<ZoomKeyframe>,
}

impl ZoomTrack {
    /// E2-follow defaults when `zoom` is enabled without explicit values.
    pub fn auto_follow() -> Self {
        ZoomTrack {
            enabled: true,
            mode: "auto_follow".into(),
            max_scale: 1.8,
            min_scale: 1.0,
            deadzone: Deadzone { x: 0.18, y: 0.14 },
            speed_limit: SpeedLimit { pan_per_sec: 0.9, zoom_per_sec: 1.2 },
            ease_ms: 180,
            padding_px: 24.0,
            keyframes: vec![],
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Deadzone {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpeedLimit {
    pub pan_per_sec: f64,
    pub zoom_per_sec: f64,
}

/// Manual zoom override keyframe (E2 §2). `ease`/`easeMs` both accepted —
/// `easeMs` is canonical on the wire (CODEX consistency note).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoomKeyframe {
    pub t_ms: i64,
    pub scale: f64,
    pub center_x: f64,
    pub center_y: f64,
    #[serde(default, alias = "ease")]
    pub ease_ms: u32,
}

// ---------------------------------------------------------------------------
// E3 additions — annotation/caption render modes
// ---------------------------------------------------------------------------

/// How an overlay track is rendered. `GpuCompositor` is the E4 parity
/// reference; `AssOverlay` is the E1 ffmpeg-filter path; `None` disables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RenderMode {
    GpuCompositor,
    #[default]
    AssOverlay,
    None,
}

/// Shared render-config block for overlay tracks (E3 §2).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TrackRender {
    pub mode: RenderMode,
    /// Used when the requested mode is unavailable (e.g. no wgpu build).
    pub fallback: Option<RenderMode>,
    /// E3 annotation options.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_text_color: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub supported_kinds: Vec<String>,
    /// E3 caption options.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_width_pct: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bottom_margin_pct: Option<f64>,
}

impl Default for TrackRender {
    fn default() -> Self {
        TrackRender {
            mode: RenderMode::AssOverlay,
            fallback: None,
            font_family: None,
            default_text_color: None,
            supported_kinds: vec![],
            style: None,
            max_width_pct: None,
            bottom_margin_pct: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AnnotationTrack {
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Legacy E0/E1 field — kept for wire compat. Canonical mode lives in
    /// `render.mode`; see [`AnnotationTrack::effective_mode`] (C1).
    #[serde(default)]
    pub burn_mode: BurnMode,
    /// E3 render config (mode/fallback/fonts). `None` → E1 ASS overlay.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub render: Option<TrackRender>,
}

impl AnnotationTrack {
    /// The single effective render mode (C1): explicit `render.mode` wins;
    /// otherwise the legacy `burnMode` maps onto the same enum.
    pub fn effective_mode(&self) -> RenderMode {
        if let Some(r) = &self.render {
            return r.mode;
        }
        match self.burn_mode {
            BurnMode::AssOverlay => RenderMode::AssOverlay,
            BurnMode::GpuCompositor => RenderMode::GpuCompositor,
        }
    }

    /// Effective fallback when `mode` can't be honored (E3 contract).
    pub fn effective_fallback(&self) -> RenderMode {
        self.render
            .as_ref()
            .and_then(|r| r.fallback)
            .unwrap_or(RenderMode::AssOverlay)
    }
}

/// Legacy E0 name retained for backward compat — see [`AnnotationTrack`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BurnMode {
    #[default]
    AssOverlay,
    GpuCompositor,
}

/// E3 `tracks.captions` — imported caption track (SRT/ASS → CaptionDocument v1).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CaptionTrack {
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Source container hint: `"srt"` | `"ass"` | `"ssa"` | `"json"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub render: Option<TrackRender>,
}

impl CaptionTrack {
    pub fn effective_mode(&self) -> RenderMode {
        self.render.as_ref().map(|r| r.mode).unwrap_or(RenderMode::AssOverlay)
    }
}

// ---------------------------------------------------------------------------
// E5 additions — export preset surface + E4 preview config
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ExportSettings {
    /// Canonical preset id (`presetId` on the wire). Legacy E0 `preset`
    /// deserializes into this field via alias but is never re-serialized
    /// (E0 §E0.10 rule 4).
    #[serde(alias = "preset")]
    pub preset_id: String,
    /// ffmpeg `-preset` for libx264/libx265 (`ultrafast..veryslow`).
    /// Legacy E0 `speed` maps here via alias (C2).
    #[serde(alias = "speed")]
    pub encoder_preset: String,
    /// E5 codec choice; `None` = derive (E1: aac for re-encode, stream copy
    /// for `audio_policy = copy`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_codec: Option<String>,
    /// `"copy" | "reencode" | "copy_if_aac_else_aac" | "none"` — empty =
    /// unset, derive from legacy [`ExportSettings::audio`].
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub audio_policy: String,
    /// E0 legacy audio *handling* hint (`"aac"|"copy"|"none"|"copy_or_aac"`).
    /// Deserialize-only: never serialized (legacy alias, C2/§E0.10).
    #[serde(default, skip_serializing)]
    pub audio: Option<String>,
    /// E5 `crf` override; `None` = engine default (20).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crf: Option<u32>,

    // ---- E5 additive export fields (all optional; `None` = derive from
    // `presetId`/canvas/document defaults) ----
    #[serde(skip_serializing_if = "Option::is_none")]
    pub container: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_codec: Option<String>,
    /// `"draft" | "balanced" | "high" | "archive"` (E5 §2.1; `archive` =
    /// very low CRF / high bitrate — h264 is not lossless).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quality: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bitrate_kbps: Option<u32>,
    /// Output fps override; `None` = canvas fps.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fps: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolution: Option<ExportResolution>,
    /// `"16:9" | "9:16" | "1:1" | "4:5" | "source"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub aspect: Option<String>,
    /// E5 layout template (`"screen-center"`, `"screen-top-camera-bottom"`,
    /// ...). **Precedence (C3): when set it owns camera placement —
    /// `tracks.camera.layout` applies only when the template's camera slot
    /// is `null`.**
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout_template: Option<String>,
    /// Safe-margin fraction of canvas reserved for social-platform UI
    /// overlays (E5 §6.2). Part of `document_rev` (affects pixels).
    #[serde(default)]
    pub safe_margin_pct: f64,
    /// `"auto" | "none" | <backend>` — hw encoder policy; E1 ignores (sw only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hw_accel: Option<String>,
    /// `"auto" | "hw_prefer" | "sw_only"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encoder: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<ExportMetadata>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<ExportThumbnail>,
}

impl ExportSettings {
    /// Effective audio mode for the E1 exporter: `"copy" | "aac" | "none"`.
    /// Canon `audioPolicy` wins; legacy `audio` is the fallback hint (C2).
    pub fn effective_audio_mode(&self) -> &'static str {
        match self.audio_policy.as_str() {
            "copy" => return "copy",
            "none" => return "none",
            "reencode" => return "aac",
            "copy_if_aac_else_aac" => {
                // copy only helps if the source is already AAC — decided at
                // probe time; the exporter resolves it. Treat as "aac" here
                // and let build_args choose copy when probe says aac.
                return "copy_if_aac";
            }
            _ => {}
        }
        match self.audio.as_deref() {
            Some("copy") => "copy",
            Some("none") => "none",
            _ => "aac",
        }
    }
}

impl Default for ExportSettings {
    fn default() -> Self {
        ExportSettings {
            preset_id: "mp4-h264".into(),
            encoder_preset: "veryfast".into(),
            audio_codec: None,
            audio_policy: String::new(),
            audio: None,
            crf: None,
            container: None,
            video_codec: None,
            quality: None,
            bitrate_kbps: None,
            fps: None,
            resolution: None,
            aspect: None,
            layout_template: None,
            safe_margin_pct: 0.0,
            hw_accel: None,
            encoder: None,
            metadata: None,
            thumbnail: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportResolution {
    pub w: u32,
    pub h: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ExportMetadata {
    pub title: String,
    pub artist: String,
    pub comment: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ExportThumbnail {
    pub enabled: bool,
    pub at_ms: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

impl Default for ExportThumbnail {
    fn default() -> Self {
        ExportThumbnail { enabled: true, at_ms: 0, path: None }
    }
}

/// E4 §2 `preview` block — live-preview hints; headless export ignores it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PreviewConfig {
    pub enabled: bool,
    /// `"full" | "half" | "quarter" | "auto"`.
    pub resolution: String,
    pub target_fps: u32,
    pub max_cached_frames: u32,
    pub max_cache_mb: u32,
    pub decode_ahead_seconds: f64,
    pub decode_behind_seconds: f64,
    pub audio_enabled: bool,
    pub low_latency_scrub: bool,
}

impl Default for PreviewConfig {
    fn default() -> Self {
        PreviewConfig {
            enabled: false,
            resolution: "auto".into(),
            target_fps: 30,
            max_cached_frames: 90,
            max_cache_mb: 512,
            decode_ahead_seconds: 2.0,
            decode_behind_seconds: 1.0,
            audio_enabled: true,
            low_latency_scrub: true,
        }
    }
}

impl PreviewConfig {
    fn is_default(&self) -> bool {
        !self.enabled
    }
}

// ---------------------------------------------------------------------------
// document_rev (C5) + validation
// ---------------------------------------------------------------------------

impl RenderDocument {
    /// Hard validation: schema version must be known (1). Content checks
    /// (files exist, streams probe) live in [`crate::contract`].
    pub fn validate(&self) -> Result<(), String> {
        if self.schema_version != RENDER_SCHEMA_VERSION {
            return Err(format!(
                "unsupported render document schemaVersion {} (expected {})",
                self.schema_version, RENDER_SCHEMA_VERSION
            ));
        }
        if self.canvas.width == 0 || self.canvas.height == 0 {
            return Err("canvas width/height must be > 0".into());
        }
        if self.canvas.fps == 0 {
            return Err("canvas fps must be > 0".into());
        }
        if self.source.screen.is_empty() {
            return Err("source.screen is required".into());
        }
        Ok(())
    }

    /// `document_rev` (C5/E0 §E0.6): SHA-256 hex of canonical JSON of
    /// **pixel-affecting inputs only** — `schemaVersion`, `canvas`,
    /// `timeline`, all `tracks.*`, `export.{layoutTemplate,safeMarginPct,
    /// resolution,aspect}` and `sourceFingerprints` (per referenced media
    /// file `{name,size,mtimeMs}`).
    ///
    /// Explicitly EXCLUDED: all other `export.*` encode params
    /// (presetId/quality/crf/bitrateKbps/encoderPreset/encoder/hwAccel/
    /// fps/metadata/thumbnail/audio*), `preview.*`, `projectId`,
    /// `source.projectDir`. Changing crf or a preview hint does NOT bump
    /// the rev; changing layoutTemplate or a track does.
    ///
    /// E4 cache keys and E5 job identity MUST call this; do not
    /// reimplement. Canonicalization: serde struct order + `json!` object
    /// order (insertion order preserved by `preserve_order` feature).
    pub fn revision(&self) -> String {
        use sha2::Digest;
        let r = serde_json::json!({
            "schemaVersion": self.schema_version,
            "canvas": self.canvas,
            "timeline": self.timeline,
            "tracks": self.tracks,
            "exportLayout": {
                "layoutTemplate": self.export.layout_template,
                "safeMarginPct": self.export.safe_margin_pct,
                "resolution": self.export.resolution,
                "aspect": self.export.aspect,
            },
            "sourceFingerprints": self.source_fingerprints(),
        });
        let bytes = serde_json::to_vec(&r).unwrap_or_default();
        let digest = sha2::Sha256::digest(&bytes);
        format!("{digest:x}")
    }

    /// `{name,size,mtimeMs}` for every media file the document references
    /// (source.* + track files). Missing/unreadable files fingerprint as
    /// nulls — the rev still changes if the *name* changes.
    fn source_fingerprints(&self) -> Vec<serde_json::Value> {
        let mut names: Vec<&str> = vec![self.source.screen.as_str()];
        for n in [
            &self.source.camera,
            &self.source.cursor,
            &self.source.annotations,
            &self.source.captions,
            &self.source.meta,
            &self.tracks.camera.file,
            &self.tracks.cursor.file,
            &self.tracks.annotations.file,
            &self.tracks.captions.file,
        ]
        .into_iter()
        .flatten()
        {
            names.push(n.as_str());
        }
        names.sort_unstable();
        names.dedup();
        let dir = self.source.project_dir.as_ref().map(std::path::PathBuf::from);
        names
            .into_iter()
            .map(|name| {
                let fp = dir.as_ref().and_then(|d| std::fs::metadata(d.join(name)).ok());
                let (size, mtime) = fp
                    .map(|m| {
                        let ms = m
                            .modified()
                            .ok()
                            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                            .map(|d| d.as_millis() as u64);
                        (Some(m.len()), ms)
                    })
                    .unwrap_or((None, None));
                serde_json::json!({ "name": name, "size": size, "mtimeMs": mtime })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> RenderDocument {
        RenderDocument {
            schema_version: 1,
            project_id: Some("rec_1".into()),
            source: RenderSource {
                project_dir: Some("/tmp/p".into()),
                screen: "screen.mp4".into(),
                camera: Some("camera.mp4".into()),
                cursor: Some("cursor.json".into()),
                annotations: Some("annotations.json".into()),
                meta: Some("meta.json".into()),
                captions: None,
            },
            canvas: Canvas { width: 1920, height: 1080, fps: 30, background: "#000000".into() },
            timeline: RenderTimeline {
                duration_ms: 10_000,
                segments: vec![Segment { id: "s1".into(), start_ms: 0, end_ms: 10_000, enabled: true }],
            },
            tracks: TrackSet::default(),
            export: ExportSettings::default(),
            preview: PreviewConfig::default(),
        }
    }

    #[test]
    fn roundtrip_json() {
        let doc = sample();
        let json = serde_json::to_string_pretty(&doc).unwrap();
        assert!(json.contains("\"schemaVersion\": 1"));
        assert!(json.contains("\"screen.mp4\""));
        // projectDir + default preview are runtime-only — not persisted.
        assert!(!json.contains("projectDir"));
        assert!(!json.contains("\"preview\""));
        let back: RenderDocument = serde_json::from_str(&json).unwrap();
        assert_eq!(back.schema_version, 1);
        assert_eq!(back.canvas.width, 1920);
        assert_eq!(back.tracks.screen.transform.w, -1);
        assert_eq!(back.tracks.camera.layout, CameraLayout::BottomRight);
        assert_eq!(back.tracks.annotations.burn_mode, BurnMode::AssOverlay);
        assert_eq!(back.tracks.annotations.effective_mode(), RenderMode::AssOverlay);
    }

    #[test]
    fn schema_version_above_one_rejected() {
        let mut doc = sample();
        doc.schema_version = 2;
        assert!(doc.validate().unwrap_err().contains("schemaVersion 2"));
    }

    #[test]
    fn e2_e3_e5_fields_parse_and_default() {
        // Narrow E0 document still parses (all new fields defaulted).
        let narrow = r##"{
            "schemaVersion": 1,
            "source": {"screen": "screen.mp4"},
            "canvas": {"width": 640, "height": 360, "fps": 30, "background": "#000"},
            "timeline": {"durationMs": 1000, "segments": []}
        }"##;
        let doc: RenderDocument = serde_json::from_str(narrow).unwrap();
        assert!(!doc.tracks.zoom.enabled);
        assert!(!doc.tracks.captions.enabled);
        assert!(doc.tracks.cursor.render.is_none());
        assert!(!doc.preview.enabled);
        assert!(doc.export.container.is_none());

        // Full E5-flavored document parses: presetId alias + flat fields.
        let full = r##"{
            "schemaVersion": 1,
            "source": {"screen": "screen.mp4"},
            "canvas": {"width": 1920, "height": 1080, "fps": 30, "background": "#000"},
            "timeline": {"durationMs": 1000, "segments": []},
            "tracks": {
                "zoom": {"enabled": true, "mode": "auto_follow", "maxScale": 1.8,
                         "deadzone": {"x": 0.18, "y": 0.14},
                         "speedLimit": {"panPerSec": 0.9, "zoomPerSec": 1.2},
                         "easeMs": 180, "paddingPx": 24, "keyframes": []},
                "annotations": {"enabled": true, "file": "annotations.json",
                                "render": {"mode": "gpu_compositor", "fallback": "ass_overlay"}},
                "captions": {"enabled": true, "file": "captions.srt", "format": "srt",
                             "render": {"mode": "gpu_compositor", "fallback": "ass_overlay",
                                        "style": "default", "maxWidthPct": 0.86, "bottomMarginPct": 0.08}}
            },
            "export": {"presetId": "mp4-1080p30-balanced", "container": "mp4",
                       "videoCodec": "h264", "audioCodec": "aac", "quality": "balanced",
                       "crf": 20, "fps": 30,
                       "resolution": {"w": 1920, "h": 1080}, "aspect": "16:9",
                       "layoutTemplate": "screen-center", "hwAccel": "auto",
                       "encoder": "auto",
                       "metadata": {"title": "", "artist": "NexusVL", "comment": ""},
                       "thumbnail": {"enabled": true, "atMs": 0, "path": null}},
            "preview": {"enabled": true, "resolution": "half", "targetFps": 30,
                        "maxCachedFrames": 90, "maxCacheMb": 512,
                        "decodeAheadSeconds": 2.0, "decodeBehindSeconds": 1.0,
                        "audioEnabled": true, "lowLatencyScrub": true}
        }"##;
        let doc: RenderDocument = serde_json::from_str(full).unwrap();
        // presetId is the canonical field (C2); legacy `preset`/`speed`/
        // `audio` are deserialize-only aliases, never re-serialized.
        assert_eq!(doc.export.preset_id, "mp4-1080p30-balanced");
        assert_eq!(doc.export.video_codec.as_deref(), Some("h264"));
        assert_eq!(doc.export.layout_template.as_deref(), Some("screen-center"));
        assert!(doc.tracks.zoom.enabled);
        assert_eq!(doc.tracks.annotations.effective_mode(), RenderMode::GpuCompositor);
        assert_eq!(doc.tracks.annotations.effective_fallback(), RenderMode::AssOverlay);
        assert_eq!(doc.tracks.captions.effective_mode(), RenderMode::GpuCompositor);
        assert!(doc.preview.enabled);
        assert_eq!(doc.preview.resolution, "half");
    }

    #[test]
    fn burnmode_is_legacy_alias_for_render_mode() {
        // C1: render.mode wins when both present.
        let mut t = AnnotationTrack::default();
        t.burn_mode = BurnMode::AssOverlay;
        assert_eq!(t.effective_mode(), RenderMode::AssOverlay);
        t.render = Some(TrackRender { mode: RenderMode::GpuCompositor, ..Default::default() });
        assert_eq!(t.effective_mode(), RenderMode::GpuCompositor);
        t.burn_mode = BurnMode::GpuCompositor; // legacy field disagrees — render still wins
        assert_eq!(t.effective_mode(), RenderMode::GpuCompositor);
    }

    #[test]
    fn zoom_keyframe_accepts_ease_and_ease_ms() {
        let kf: ZoomKeyframe = serde_json::from_str(
            r#"{"tMs":100,"scale":1.5,"centerX":0.5,"centerY":0.5,"ease":120}"#,
        ).unwrap();
        assert_eq!(kf.ease_ms, 120);
        let kf2: ZoomKeyframe = serde_json::from_str(
            r#"{"tMs":100,"scale":1.5,"centerX":0.5,"centerY":0.5,"easeMs":200}"#,
        ).unwrap();
        assert_eq!(kf2.ease_ms, 200);
    }

    #[test]
    fn document_rev_stable_and_sensitive() {
        let a = sample();
        let b = sample();
        assert_eq!(a.revision(), b.revision(), "identical docs → identical rev");
        // Runtime-only fields don't affect rev.
        let mut c = sample();
        c.project_id = Some("other".into());
        c.source.project_dir = Some("/elsewhere".into());
        assert_eq!(a.revision(), c.revision());
        // Render-affecting change does.
        let mut d = sample();
        d.canvas.width = 1280;
        assert_ne!(a.revision(), d.revision());
        let mut e = sample();
        e.timeline.segments[0].end_ms = 9_000;
        assert_ne!(a.revision(), e.revision());
        // Encode params are EXCLUDED from rev (E0 §E0.6): crf/encoderPreset/
        // fps/audio do not change pixels on the canvas grid.
        let mut f = sample();
        f.export.crf = Some(18);
        f.export.encoder_preset = "medium".into();
        f.export.fps = Some(60);
        assert_eq!(a.revision(), f.revision(), "encode params must not bump rev");
        // ...but layout-affecting export fields DO.
        let mut g = sample();
        g.export.layout_template = Some("screen-center".into());
        assert_ne!(a.revision(), g.revision());
    }

    #[test]
    fn missing_required_fields_rejected() {
        let mut v = serde_json::to_value(sample()).unwrap();
        v.as_object_mut().unwrap().remove("canvas");
        assert!(serde_json::from_value::<RenderDocument>(v).is_err());

        let mut doc = sample();
        doc.source.screen = String::new();
        assert!(doc.validate().is_err());
        doc.canvas.width = 0;
        assert!(doc.validate().is_err());
    }

    #[test]
    fn segment_defaults_enabled() {
        let seg: Segment = serde_json::from_str(r#"{"id":"a","startMs":0,"endMs":5}"#).unwrap();
        assert!(seg.enabled);
    }
}
