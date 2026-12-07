//! RenderDocument schema v1 (ARCH-wrece0spec §E0.2/E1.3, extended per
//! CODEX-wedreview C1–C5 / HIGH-1..3 / MED-1).
//!
//! Serde-stable, camelCase JSON. `schemaVersion` is required; supported
//! range is [`MIN_SUPPORTED_SCHEMA_VERSION`]..=[`RENDER_SCHEMA_VERSION`]
//! (v1 read-shim + current v2). All artifact file references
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
//! - **`document_rev`:** [`RenderDocument::revision`] — SHA-256 over the
//!   canonical JSON of every render-affecting input (source file names,
//!   canvas, timeline, tracks, export, preview; excluding `projectId` and
//!   runtime `source.projectDir`). E4 cache keys and E5 job comparison
//!   must use this exact function (C5).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use crate::captions::CaptionStyle;
use crate::keyframes::KeyframeTrack;
use crate::time::{ms_to_ticks, Tick};

/// Current RenderDocument schema version.
///
/// v2 (0.7.0 multi-track): adds `tracks.layers[]` — user media lanes with
/// timed clips. v1 documents remain valid input: they deserialize with
/// `layers = []` and render bit-identical. [`RenderDocument::validate`]
/// accepts `1..=RENDER_SCHEMA_VERSION`; writers emit the current version.
pub const RENDER_SCHEMA_VERSION: u32 = 2;
/// Oldest schema version still accepted on input.
pub const MIN_SUPPORTED_SCHEMA_VERSION: u32 = 1;

/// Per-clip text payload cap (chars) — bounds ASS/GPU text layout work.
pub const MAX_TEXT_CLIP_CHARS: usize = 4_000;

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
    /// v2 (0.7.0): user media layers, ordered bottom → top. The LAST
    /// enabled visible layer wins overlaps (owner rule: upper track has
    /// priority). Empty = v1 behavior, bit-identical output.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<TrackLayer>,
    /// Named styles for [`LayerKind::Text`] clips (`clip.text.style`
    /// lookups, `"default"` fallback). Reuses the caption
    /// [`CaptionStyle`] shape — both render paths (ASS subtitles,
    /// glyphon overlay) already honor it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub text_clip_styles: BTreeMap<String, CaptionStyle>,
    /// Timeline markers → MP4/MOV chapters on export (`layers.json`
    /// `"markers"`). Persisted with the rest of the track document.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<TrackMarker>,
    /// W-073-P2a multi-sequence groundwork (Concat `sequences` table):
    /// every sequence in the project. Empty = legacy single-sequence
    /// document — `layers`/`markers` then ARE sequence 0.
    ///
    /// Invariant (enforced by [`TrackSet::migrate_sequences`]): when
    /// `sequences` is non-empty it is canonical and `layers`/`markers`
    /// mirror `sequences[active_sequence]` — the render contract reads
    /// only the active sequence, unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sequences: Vec<Sequence>,
    /// Index into `sequences` of the active (working/rendered)
    /// sequence. Clamped into range by [`TrackSet::migrate_sequences`].
    #[serde(default)]
    pub active_sequence: usize,
}

/// W-073-P2a: one sequence — a named stack of lanes with its own
/// markers (Concat `sequences` table: name, frame, markers[]). The
/// render-facing fields stay flat on [`TrackSet`]; this type carries
/// the multi-sequence project structure for round-trip fidelity.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sequence {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub layers: Vec<TrackLayer>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<TrackMarker>,
}

impl TrackSet {
    /// W-073-P2a sequence migration — call after deserializing a
    /// document (or before serializing one that may predate sequences).
    ///
    /// - `sequences` empty → synthesize sequence 0 (`"Sequence 1"`)
    ///   from the flat `layers`/`markers` (the v1 → v2 migration).
    /// - `active_sequence` out of range → clamped to the last index.
    /// - `layers`/`markers` are then re-synced FROM
    ///   `sequences[active_sequence]` — when `sequences` is present it
    ///   is canonical (see the field docs).
    ///
    /// Idempotent. Legacy documents (no `sequences` key) round-trip to
    /// the same render output: sequence 0 IS the old flat document.
    pub fn migrate_sequences(&mut self) {
        if self.sequences.is_empty() {
            self.sequences.push(Sequence {
                id: "seq_1".into(),
                name: "Sequence 1".into(),
                layers: self.layers.clone(),
                markers: self.markers.clone(),
            });
        }
        if self.active_sequence >= self.sequences.len() {
            self.active_sequence = self.sequences.len() - 1;
        }
        let active = &self.sequences[self.active_sequence];
        self.layers = active.layers.clone();
        self.markers = active.markers.clone();
    }

    /// Write the working `layers`/`markers` back into the active
    /// sequence — the save-side half of the mirror invariant. Call
    /// after editing `tracks.layers`/`tracks.markers` and before
    /// switching sequences or serializing a multi-sequence document.
    /// No-op when `sequences` is empty (legacy doc — nothing to sync).
    pub fn commit_active_sequence(&mut self) {
        if let Some(seq) = self.sequences.get_mut(self.active_sequence) {
            seq.layers = self.layers.clone();
            seq.markers = self.markers.clone();
        }
    }

    /// Switch the active sequence: commits the current working fields
    /// into the old active sequence, then loads the new sequence's
    /// `layers`/`markers` into the working fields. No-op when
    /// `sequences` is empty or `index` is out of range.
    pub fn select_sequence(&mut self, index: usize) {
        if self.sequences.is_empty() || index >= self.sequences.len() {
            return;
        }
        self.commit_active_sequence();
        self.active_sequence = index;
        let active = &self.sequences[index];
        self.layers = active.layers.clone();
        self.markers = active.markers.clone();
    }
}

/// A named point on the output timeline; exports as a chapter.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackMarker {
    pub id: String,
    /// Position on the output timeline (ms).
    pub at_ms: i64,
    /// Chapter title.
    pub name: String,
}

// ---------------------------------------------------------------------------
// v2 additions — user media layers (multi-track montage, 0.7.0)
// ---------------------------------------------------------------------------

/// What a [`TrackClip`] source points at. `"project"` = file inside the
/// project dir (AssetContext rules: relative, no `..`, no absolute).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipSourceKind {
    #[default]
    Project,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipSource {
    #[serde(default)]
    pub kind: ClipSourceKind,
    /// Project-relative artifact name (e.g. `"broll.mp4"`, `"vo.wav"`).
    pub file: String,
}

/// Media kind of a [`TrackLayer`] — drives which clip fields are
/// meaningful and which render path the clip takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerKind {
    #[default]
    Video,
    /// Still image — loops for the clip duration.
    Image,
    /// Audio-only clip (no pixels; mixed into the output audio bus).
    Audio,
    /// Timed text clip layer — clips carry an inline [`TextClip`] payload
    /// and render through the caption/overlay path (ASS subtitles on
    /// export, glyphon overlay on preview), ABOVE all media layers
    /// (v1: layer z-order among text clips is not honored — items draw
    /// in timeline order, like captions).
    Text,
}

/// Transition applied at a clip seam (E5, additive v2 field).
///
/// Semantics (output-timeline ms, clamped to the clip's span at resolve):
/// - `transitionIn`: alpha/gain ramp over the clip's FIRST `durationMs`.
/// - `transitionOut` + [`TransitionKind::Crossfade`]: the clip stays
///   visible `durationMs` PAST its nominal end (frozen/extended tail)
///   while fading out — overlapping the next clip's fade-in on the same
///   layer = true crossfade. Works even at layer end (fades to whatever
///   is beneath).
/// - `transitionOut` + [`TransitionKind::Dip`]: fade-out INSIDE the
///   clip's last `durationMs`; the incoming clip then fades in alone —
///   a dip through the layers below. No visibility extension.
///
/// Spatial kinds (W-070 transition catalog): `Slide*`/`Wipe`/`Zoom*`
/// animate the clip's canvas rect during the same windows — `transitionIn`
/// over the clip's first `durationMs`, `transitionOut` across the extended
/// tail `[out_end, out_end + durationMs)` (all non-`Dip` kinds extend
/// `vis_end_ms`, same as `Crossfade`). `Dissolve` is a semantic alias of
/// `Crossfade` (a dissolve IS a crossfade; kept distinct so the schema
/// can grow curve variants without a migration). On audio clips every
/// kind degrades to the gain ramps — spatial kinds have no audio meaning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransitionKind {
    #[default]
    Crossfade,
    Dip,
    /// Crossfade alias (film-term naming; identical ramps today).
    Dissolve,
    /// Content moves left: enters from the right edge / exits left.
    SlideLeft,
    /// Content moves right: enters from the left edge / exits right.
    SlideRight,
    /// Content moves up: enters from below / exits upward.
    SlideUp,
    /// Content moves down: enters from above / exits downward.
    SlideDown,
    /// Rectangular reveal sweeping left → right on both edges.
    Wipe,
    /// Scale grows through the transition (0.5→1 in, 1→1.5 out) + fade.
    ZoomIn,
    /// Scale shrinks through the transition (1.5→1 in, 1→0.5 out) + fade.
    ZoomOut,
}

/// Inline text payload for [`LayerKind::Text`] layer clips. The clip's
/// `srcInMs`/`srcOutMs` span is the on-screen duration (`speed` must be
/// 1.0); `source.file` is unused.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextClip {
    /// Clip text; `\n` produces line breaks.
    pub text: String,
    /// Style name into `tracks.textClipStyles`; absent → `"default"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    /// ASS alignment 1–9 (numpad: 1=bottom-left … 9=top-right);
    /// absent → 5 (middle-center at the anchor point).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<u8>,
    /// Anchor point x/y in canvas px; absent → canvas center.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<i64>,
}

/// One edge transition: kind + duration in output-timeline ms.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipTransition {
    #[serde(default)]
    pub kind: TransitionKind,
    /// Fade duration (ms); `<= 0` is ignored, `> clip span` clamps.
    #[serde(default)]
    pub duration_ms: i64,
}

/// One applied effect package on a clip (W-073-P4 catalogue — Concat
/// `AppliedFilter`): the clip stores only the package id, its numeric
/// params and an on/off flag. Compound params use dotted keys
/// ("transform.x"); unknown package ids are skipped at render, so a
/// document written by a newer build still loads here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppliedEffect {
    /// Package id, e.g. `"concat.adjust"`.
    pub id: String,
    /// Param values by key; absent = package default.
    #[serde(default)]
    pub params: BTreeMap<String, f64>,
    /// Whether the package is applied (disabled entries stay in the chain).
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

/// One timed item on a media lane. Timing is absolute on the OUTPUT
/// timeline: the clip is visible/audible over
/// `[timelineStartMs, timelineStartMs + (srcOutMs - srcInMs) / speed)`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackClip {
    pub id: String,
    pub source: ClipSource,
    /// Source in-point (ms into the media file).
    #[serde(default)]
    pub src_in_ms: i64,
    /// Source out-point (ms); must be > `src_in_ms`.
    pub src_out_ms: i64,
    /// Placement on the output timeline (ms).
    #[serde(default)]
    pub timeline_start_ms: i64,
    /// Playback speed multiplier. `!= 1.0` is supported: video retimestamps
    /// via `setpts`, audio via chained `atempo`; extreme ratios may judder
    /// (no minterpolate) — documented limitation, not an error.
    #[serde(default = "one_f64")]
    pub speed: f64,
    /// Video/image placement: pixel rect on canvas. `None` = fit into
    /// canvas like the screen track.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<Transform>,
    /// Pixel-space crop inside the source frame; `None` = full frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<CropRect>,
    /// Audio level: linear multiplier (`1.0` = unity). `muted` wins over
    /// `volume`; `gain_db` is the dB alternative (`volume` applies when
    /// both absent semantics resolve at mix time — see export spec).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gain_db: Option<f64>,
    #[serde(default)]
    pub muted: bool,
    /// Linear fade-in/out ramps in ms (audio clips).
    #[serde(default)]
    pub fade_in_ms: i64,
    #[serde(default)]
    pub fade_out_ms: i64,
    /// Edge transitions at clip seams (E5). Video/image → alpha ramp;
    /// audio → gain ramp. `None` = hard cut. Additive v2 field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition_in: Option<ClipTransition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition_out: Option<ClipTransition>,
    /// Per-clip opacity multiplier for video/image/text clips
    /// (0.0–1.0); combined with the layer's `opacity` at resolve time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f64>,
    /// Inline text payload — required on [`LayerKind::Text`] layers,
    /// ignored elsewhere (v1: media clips never carry text).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<TextClip>,
    /// Mirror the picture left↔right (Concat `picture.flip_h`).
    /// Rendered via ffmpeg `hflip` on visual clips.
    #[serde(default)]
    pub flip_h: bool,
    /// Mirror the picture top↔bottom (Concat `picture.flip_v`).
    /// Rendered via ffmpeg `vflip` on visual clips.
    #[serde(default)]
    pub flip_v: bool,
    /// Per-clip blend mode — overrides the lane's [`TrackLayer::blend`]
    /// when set (Concat `picture.blend` lives on the item; our lane field
    /// predates it, so the clip value wins, else the lane default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend: Option<BlendMode>,
    /// Keyframe tracks on the clip's content axis (W-073-P3 doc model —
    /// Concat `Animated<T>` per field, flattened to `{param, keys[]}`).
    /// `at` ticks are absolute source-media time inside
    /// `[src_in_ms, src_out_ms]`; see [`crate::keyframes`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keyframes: Vec<KeyframeTrack>,
    /// Applied effect packages on this clip (W-073-P4 catalogue). Order is
    /// the application order (first = bottom of the chain).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<AppliedEffect>,
}

fn one_f64() -> f64 {
    1.0
}

impl TrackClip {
    /// Clip end on the output timeline (ms), speed-adjusted.
    pub fn out_end_ms(&self) -> i64 {
        let dur = ((self.src_out_ms.saturating_sub(self.src_in_ms) as f64)
            / self.speed.max(f64::EPSILON)) as i64;
        self.timeline_start_ms + dur.max(0)
    }

    /// Content-axis tick range `[src_in, src_out]` — the domain clip
    /// keyframes live on (absolute source-media ticks).
    pub fn content_tick_range(&self) -> (Tick, Tick) {
        (ms_to_ticks(self.src_in_ms), ms_to_ticks(self.src_out_ms))
    }

    /// Source-media ms for an output-timeline ms, speed-linear and
    /// clamped to `[src_in_ms, src_out_ms]` (crossfade tails clamp at
    /// the nominal out-point — keys don't extend into tails).
    pub fn src_ms_at_out_ms(&self, out_ms: i64) -> i64 {
        let rel = (out_ms - self.timeline_start_ms).max(0) as f64 * self.speed;
        (self.src_in_ms as f64 + rel)
            .round()
            .clamp(self.src_in_ms as f64, self.src_out_ms as f64) as i64
    }

    /// Sample a keyframed param at output-timeline `out_ms`: maps to
    /// source time (speed-linear), then evaluates the param's
    /// [`KeyframeTrack`]. `None` when the param has no keys.
    pub fn key_value_at_ms(&self, param: &str, out_ms: i64) -> Option<f64> {
        let src_ms = self.src_ms_at_out_ms(out_ms);
        crate::keyframes::sample_param(&self.keyframes, param, ms_to_ticks(src_ms))
    }
}

impl LayerKind {
    /// Whether clips of this kind contribute pixels (video/image).
    pub fn is_visual(&self) -> bool {
        matches!(self, LayerKind::Video | LayerKind::Image)
    }
}

/// Free-form lane kind label (W-073-P2a untyped lanes — Concat lanes carry
/// no kind; the label is kept for UI grouping and render hints).
///
/// The wire value is ANY string: the four known values keep their render
/// semantics via [`LaneKind::render_kind`]; unknown/custom kinds are
/// preserved verbatim (Concat `Unknown` tolerance — forward compat) and
/// resolve to [`LayerKind::Video`], a general media lane, until
/// clip-level content kinds land.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LaneKind(String);

impl LaneKind {
    pub const VIDEO: &'static str = "video";
    pub const IMAGE: &'static str = "image";
    pub const AUDIO: &'static str = "audio";
    pub const TEXT: &'static str = "text";

    pub fn new(kind: impl Into<String>) -> Self {
        Self(kind.into())
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    /// Whether the label is one of the four render-known kinds.
    pub fn is_known(&self) -> bool {
        matches!(self.0.as_str(), Self::VIDEO | Self::IMAGE | Self::AUDIO | Self::TEXT)
    }
    /// Render dispatch kind: known values map 1:1; unknown/custom kinds
    /// resolve to [`LayerKind::Video`] (general media lane).
    pub fn render_kind(&self) -> LayerKind {
        match self.0.as_str() {
            Self::IMAGE => LayerKind::Image,
            Self::AUDIO => LayerKind::Audio,
            Self::TEXT => LayerKind::Text,
            _ => LayerKind::Video,
        }
    }
}

impl Default for LaneKind {
    fn default() -> Self {
        Self::new(Self::VIDEO)
    }
}

impl From<LayerKind> for LaneKind {
    fn from(k: LayerKind) -> Self {
        Self::new(match k {
            LayerKind::Video => Self::VIDEO,
            LayerKind::Image => Self::IMAGE,
            LayerKind::Audio => Self::AUDIO,
            LayerKind::Text => Self::TEXT,
        })
    }
}

impl From<&str> for LaneKind {
    fn from(s: &str) -> Self {
        Self::new(s)
    }
}

impl From<String> for LaneKind {
    fn from(s: String) -> Self {
        Self::new(s)
    }
}

impl std::fmt::Display for LaneKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Lane row-height hint for the timeline UI (Concat lane `size`):
/// `auto|small|medium|large`. Render-irrelevant — UI state only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LaneSize {
    #[default]
    Auto,
    Small,
    Medium,
    Large,
}

/// A z-ordered media lane. Array order in [`TrackSet::layers`] is the
/// render order bottom → top; the LAST enabled visible layer has the
/// highest visual priority (owner rule).
///
/// Untyped lanes (W-073-P2a): `kind` is a free-form label — see
/// [`LaneKind`]. Per-lane switches mirror Concat's lane flags:
/// `enabled` = eye/visibility (hides the lane from render entirely),
/// `muted` = speaker (silences the lane's audio), `locked` = edit lock,
/// `size` = row-height hint.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackLayer {
    pub id: String,
    #[serde(default)]
    pub kind: LaneKind,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Locked layers can't be edited in the UI (render unaffected).
    #[serde(default)]
    pub locked: bool,
    /// Lane-level audio mute: silences every clip's audio on this lane
    /// (clip-level `muted` still applies per clip).
    #[serde(default)]
    pub muted: bool,
    /// Lane row-height hint (auto|small|medium|large); UI-only.
    #[serde(default)]
    pub size: LaneSize,
    /// Layer-wide opacity multiplier for video/image clips (0.0–1.0).
    #[serde(default = "one")]
    pub opacity: f64,
    /// Lane-wide blend mode for visual clips (W-073-P3): `"normal"`
    /// default; a clip's own [`TrackClip::blend`] overrides it.
    /// Rendered via the ffmpeg `blend` filter region-composite on
    /// static-geometry clips; animated clips fall back to normal + warn.
    #[serde(default)]
    pub blend: BlendMode,
    #[serde(default)]
    pub clips: Vec<TrackClip>,
}

/// How a picture's colour meets what is beneath it — Concat `Blend`
/// (`model/item.rs`): Normal/Multiply/Screen/Add/Lighten/Darken plus
/// `Unknown` for forward-compat (unknown wire strings parse to
/// `Unknown` and serialize back as `"unknown"`).
///
/// Wire values are lowercase names (`"normal"`, `"multiply"`, …).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlendMode {
    /// Source-over (today's only rendered mode before P3).
    #[default]
    Normal,
    /// Multiplied.
    Multiply,
    /// Screened.
    Screen,
    /// Added.
    Add,
    /// The lighter of the two.
    Lighten,
    /// The darker of the two.
    Darken,
    /// A blend this build does not know — renders normal.
    #[serde(other)]
    Unknown,
}

impl BlendMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            BlendMode::Normal => "normal",
            BlendMode::Multiply => "multiply",
            BlendMode::Screen => "screen",
            BlendMode::Add => "add",
            BlendMode::Lighten => "lighten",
            BlendMode::Darken => "darken",
            BlendMode::Unknown => "unknown",
        }
    }
    /// ffmpeg `blend` filter mode name; `None` for normal/unknown
    /// (normal needs no blend stage; unknown renders normal).
    pub fn ffmpeg_mode(&self) -> Option<&'static str> {
        match self {
            BlendMode::Multiply => Some("multiply"),
            BlendMode::Screen => Some("screen"),
            BlendMode::Add => Some("addition"),
            BlendMode::Lighten => Some("lighten"),
            BlendMode::Darken => Some("darken"),
            _ => None,
        }
    }
    /// Whether this mode composites like `normal` (no blend stage).
    pub fn is_normal(&self) -> bool {
        matches!(self, BlendMode::Normal | BlendMode::Unknown)
    }
}

impl std::fmt::Display for BlendMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl From<&str> for BlendMode {
    fn from(s: &str) -> Self {
        match s {
            "multiply" => BlendMode::Multiply,
            "screen" => BlendMode::Screen,
            "add" | "addition" => BlendMode::Add,
            "lighten" => BlendMode::Lighten,
            "darken" => BlendMode::Darken,
            "normal" => BlendMode::Normal,
            _ => BlendMode::Unknown,
        }
    }
}

impl From<String> for BlendMode {
    fn from(s: String) -> Self {
        Self::from(s.as_str())
    }
}

/// True when `file` is a safe project-relative media path: relative only,
/// no `..`/root/prefix components, no backslashes (a `\` is a separator on
/// Windows but a literal char elsewhere — rejecting it keeps one document
/// safe on every platform). Every render path joins `file` onto the
/// project dir, so unsafe values must never reach the filesystem.
pub fn is_safe_project_rel(file: &str) -> bool {
    if file.is_empty() || file.contains('\\') {
        return false;
    }
    // `X:` drive prefix is absolute on Windows but a plain name elsewhere —
    // reject it everywhere so one document is safe on every platform.
    let b = file.as_bytes();
    if b.len() >= 2 && b[1] == b':' {
        return false;
    }
    let p = std::path::Path::new(file);
    !p.is_absolute()
        && p.components()
            .all(|c| matches!(c, std::path::Component::Normal(_) | std::path::Component::CurDir))
}

impl TrackLayer {
    /// Render dispatch kind for the lane's media clips — known `kind`
    /// labels map 1:1, unknown/custom kinds resolve to
    /// [`LayerKind::Video`] (general media lane).
    pub fn render_kind(&self) -> LayerKind {
        self.kind.render_kind()
    }

    /// Whether this layer contributes pixels (video/image kind).
    pub fn is_visual(&self) -> bool {
        self.render_kind().is_visual()
    }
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

#[derive(Debug, Clone, Default)]
pub struct CameraTrack {
    pub enabled: bool,
    pub file: Option<String>,
    /// Sync offset of the camera track vs the screen timeline, milliseconds.
    pub offset_ms: i64,
    pub layout: CameraLayout,
    /// `true` when `layout` was explicitly present in the document — the
    /// C3 rule warns when a layoutTemplate-owned camera slot overrides it.
    /// Not serialized; reconstructed at parse time.
    pub layout_explicit: bool,
    pub transform: Option<Transform>,
}

/// Wire shape for [`CameraTrack`]: `layout` is `Option` so parse can tell
/// "explicitly set" (C3 warning) apart from the `BottomRight` default.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct CameraTrackWire {
    enabled: bool,
    file: Option<String>,
    offset_ms: i64,
    layout: Option<CameraLayout>,
    transform: Option<Transform>,
}

impl<'de> Deserialize<'de> for CameraTrack {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let w = CameraTrackWire::deserialize(d)?;
        Ok(CameraTrack {
            enabled: w.enabled,
            file: w.file,
            offset_ms: w.offset_ms,
            layout: w.layout.unwrap_or_default(),
            layout_explicit: w.layout.is_some(),
            transform: w.transform,
        })
    }
}

/// Serialize emits `layout` only when it carries information: explicit
/// (`layout_explicit`) or non-default. Otherwise the field is omitted —
/// absent parses back as `layout_explicit=false`, keeping the C3
/// explicit-detection stable across JSON round-trips (E5L-N2). A
/// Rust-side `layout` change without the flag still serializes (the
/// value is real), and reparsing marks it explicit — acceptable: the
/// track *was* customized.
impl Serialize for CameraTrack {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = s.serialize_struct("CameraTrack", 5)?;
        st.serialize_field("enabled", &self.enabled)?;
        if let Some(f) = &self.file {
            st.serialize_field("file", f)?;
        }
        st.serialize_field("offsetMs", &self.offset_ms)?;
        if self.layout_explicit || self.layout != CameraLayout::default() {
            st.serialize_field("layout", &self.layout)?;
        }
        if let Some(t) = &self.transform {
            st.serialize_field("transform", t)?;
        }
        st.end()
    }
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
    /// Legacy E0/E1 field — wire-compat ONLY: deserializes `burnMode`,
    /// never serialized by new docs, and [`AnnotationTrack::effective_mode`]
    /// gives `render.mode` precedence (C1). `Some` only when the document
    /// actually carried the field — used for the mismatch warning.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub burn_mode: Option<BurnMode>,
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
            Some(BurnMode::GpuCompositor) => RenderMode::GpuCompositor,
            _ => RenderMode::AssOverlay,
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

    /// Effective fallback when `mode` can't be honored — parity with
    /// [`AnnotationTrack::effective_fallback`] (E3 §E3-A).
    pub fn effective_fallback(&self) -> RenderMode {
        self.render
            .as_ref()
            .and_then(|r| r.fallback)
            .unwrap_or(RenderMode::AssOverlay)
    }
}

// ---------------------------------------------------------------------------
// E5 additions — export preset surface + E4 preview config
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportSettings {
    /// Canonical preset id (`presetId` on the wire). Legacy E0 `preset`
    /// deserializes into this field when `presetId` is absent (E0 §E0.10
    /// rule 3 — canon wins, conflict recorded in [`Self::legacy_conflicts`]).
    pub preset_id: String,
    /// ffmpeg `-preset` for libx264/libx265 (`ultrafast..veryslow`).
    /// Legacy E0 `speed` maps here when `encoderPreset` is absent.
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
    /// Legacy/canonical key conflicts seen at parse time (E0 §E0.10
    /// rule 3): canon won, legacy value dropped. Callers surface these as
    /// warnings — never serialized.
    #[serde(skip)]
    pub legacy_conflicts: Vec<String>,
}

/// Wire shape for [`ExportSettings`]: legacy (`preset`, `speed`) and
/// canonical (`presetId`, `encoderPreset`) keys are DISTINCT fields so a
/// document carrying both does not trip serde's duplicate-field error —
/// the merge below applies canon-wins (D7 / E0 §E0.10 rule 3).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExportSettingsWire {
    preset_id: Option<String>,
    preset: Option<String>,
    encoder_preset: Option<String>,
    speed: Option<String>,
    audio_codec: Option<String>,
    audio_policy: Option<String>,
    audio: Option<String>,
    crf: Option<u32>,
    container: Option<String>,
    video_codec: Option<String>,
    quality: Option<String>,
    bitrate_kbps: Option<u32>,
    fps: Option<u32>,
    resolution: Option<ExportResolution>,
    aspect: Option<String>,
    layout_template: Option<String>,
    safe_margin_pct: Option<f64>,
    hw_accel: Option<String>,
    encoder: Option<String>,
    metadata: Option<ExportMetadata>,
    thumbnail: Option<ExportThumbnail>,
}

impl<'de> Deserialize<'de> for ExportSettings {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let w = ExportSettingsWire::deserialize(d)?;
        let dflt = ExportSettings::default();
        let mut legacy_conflicts = Vec::new();

        // Canon-wins merge for the two duplicated key pairs.
        let preset_id = match (w.preset_id, w.preset) {
            (Some(c), Some(l)) if c != l => {
                legacy_conflicts.push(format!(
                    "export: presetId '{c}' overrides legacy preset '{l}'"
                ));
                c
            }
            (Some(c), _) => c,
            (None, Some(l)) => l,
            (None, None) => dflt.preset_id,
        };
        let encoder_preset = match (w.encoder_preset, w.speed) {
            (Some(c), Some(l)) if c != l => {
                legacy_conflicts.push(format!(
                    "export: encoderPreset '{c}' overrides legacy speed '{l}'"
                ));
                c
            }
            (Some(c), _) => c,
            (None, Some(l)) => l,
            (None, None) => dflt.encoder_preset,
        };

        Ok(ExportSettings {
            preset_id,
            encoder_preset,
            audio_codec: w.audio_codec,
            audio_policy: w.audio_policy.unwrap_or(dflt.audio_policy),
            audio: w.audio,
            crf: w.crf,
            container: w.container,
            video_codec: w.video_codec,
            quality: w.quality,
            bitrate_kbps: w.bitrate_kbps,
            fps: w.fps,
            resolution: w.resolution,
            aspect: w.aspect,
            layout_template: w.layout_template,
            safe_margin_pct: w.safe_margin_pct.unwrap_or(dflt.safe_margin_pct),
            hw_accel: w.hw_accel,
            encoder: w.encoder,
            metadata: w.metadata,
            thumbnail: w.thumbnail,
            legacy_conflicts,
        })
    }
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
            legacy_conflicts: Vec::new(),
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
    /// Hard validation: schema version must be supported (v1 read-shim +
    /// current v2). Content checks (files exist, streams probe) live in
    /// [`crate::contract`].
    pub fn validate(&self) -> Result<(), String> {
        if !(MIN_SUPPORTED_SCHEMA_VERSION..=RENDER_SCHEMA_VERSION).contains(&self.schema_version) {
            return Err(format!(
                "unsupported render document schemaVersion {} (expected {}..={})",
                self.schema_version, MIN_SUPPORTED_SCHEMA_VERSION, RENDER_SCHEMA_VERSION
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
        // Every project-relative media path must stay inside the project
        // dir — render paths join these names onto it unchecked.
        let rel_files = [
            Some(self.source.screen.as_str()),
            self.source.camera.as_deref(),
            self.source.cursor.as_deref(),
            self.source.annotations.as_deref(),
            self.source.captions.as_deref(),
            self.source.meta.as_deref(),
            self.tracks.camera.file.as_deref(),
            self.tracks.cursor.file.as_deref(),
            self.tracks.annotations.file.as_deref(),
            self.tracks.captions.file.as_deref(),
        ];
        for f in rel_files.into_iter().flatten() {
            if !is_safe_project_rel(f) {
                return Err(format!("unsafe project-relative path: {f}"));
            }
        }
        // v2 layers: structural checks only — file existence/probe is the
        // contract validator's job (same split as the fixed tracks).
        for layer in &self.tracks.layers {
            if layer.id.is_empty() {
                return Err("tracks.layers[] entry missing id".into());
            }
            for clip in &layer.clips {
                if clip.id.is_empty() {
                    return Err(format!("layer '{}' clip missing id", layer.id));
                }
                // Untyped lanes (W-073-P2a): a clip renders as text when
                // it carries an inline text payload OR sits on a
                // `kind:"text"` lane — the payload is the content kind.
                let is_text_clip =
                    clip.text.is_some() || layer.render_kind() == LayerKind::Text;
                if is_text_clip {
                    match &clip.text {
                        Some(t) if !t.text.trim().is_empty()
                            && t.text.chars().count() <= MAX_TEXT_CLIP_CHARS => {}
                        _ => {
                            return Err(format!(
                                "layer '{}' clip '{}': text layer clips require a non-empty text payload (<= {MAX_TEXT_CLIP_CHARS} chars)",
                                layer.id, clip.id
                            ))
                        }
                    }
                }
                // Media file is required for non-text clips; text clips
                // may carry an (ignored) file name — still path-check it.
                if clip.text.is_none() && clip.source.file.is_empty() {
                    return Err(format!("layer '{}' clip '{}' missing source.file", layer.id, clip.id));
                }
                if !clip.source.file.is_empty() && !is_safe_project_rel(&clip.source.file) {
                    return Err(format!(
                        "layer '{}' clip '{}': source.file must be a safe project-relative path",
                        layer.id, clip.id
                    ));
                }
                if clip.src_in_ms < 0 {
                    return Err(format!(
                        "layer '{}' clip '{}': srcInMs must be >= 0",
                        layer.id, clip.id
                    ));
                }
                if clip.src_out_ms <= clip.src_in_ms {
                    return Err(format!(
                        "layer '{}' clip '{}': srcOutMs must be > srcInMs",
                        layer.id, clip.id
                    ));
                }
                if clip.timeline_start_ms < 0 {
                    return Err(format!(
                        "layer '{}' clip '{}': timelineStartMs must be >= 0",
                        layer.id, clip.id
                    ));
                }
                if clip.speed <= 0.0 {
                    return Err(format!(
                        "layer '{}' clip '{}': speed must be > 0",
                        layer.id, clip.id
                    ));
                }
                // Keyframes (W-073-P3): structural rules only — params
                // are free-form (unknown preserved for forward-compat),
                // but keys must be ordered, unique, finite, inside the
                // clip's content span, with valid easings.
                let (k0, k1) = clip.content_tick_range();
                let mut seen_params = std::collections::HashSet::new();
                for tr in &clip.keyframes {
                    if tr.param.trim().is_empty() {
                        return Err(format!(
                            "layer '{}' clip '{}': keyframe track missing param",
                            layer.id, clip.id
                        ));
                    }
                    if !seen_params.insert(tr.param.as_str()) {
                        return Err(format!(
                            "layer '{}' clip '{}': duplicate keyframe param '{}'",
                            layer.id, clip.id, tr.param
                        ));
                    }
                    let mut prev_at: Option<Tick> = None;
                    for k in &tr.keys {
                        if !k.value.is_finite() {
                            return Err(format!(
                                "layer '{}' clip '{}': keyframe '{}' value must be finite",
                                layer.id, clip.id, tr.param
                            ));
                        }
                        if k.at < k0 || k.at > k1 {
                            return Err(format!(
                                "layer '{}' clip '{}': keyframe '{}' at tick {} outside content range {}..={}",
                                layer.id, clip.id, tr.param, k.at, k0, k1
                            ));
                        }
                        if let Some(p) = prev_at {
                            if k.at <= p {
                                return Err(format!(
                                    "layer '{}' clip '{}': keyframe '{}' keys must be strictly increasing",
                                    layer.id, clip.id, tr.param
                                ));
                            }
                        }
                        prev_at = Some(k.at);
                        if !k.easing.points_ok() {
                            return Err(format!(
                                "layer '{}' clip '{}': keyframe '{}' easing control points must be within 0..=1",
                                layer.id, clip.id, tr.param
                            ));
                        }
                    }
                }
            }
        }
        // Timeline markers → chapters: bounds-checked; empty names are
        // skipped at export, never fatal.
        for m in &self.tracks.markers {
            if m.id.is_empty() {
                return Err("markers[] entry missing id".into());
            }
            if m.at_ms < 0 || m.at_ms > self.timeline.duration_ms.max(0) {
                return Err(format!(
                    "marker '{}': atMs must be within [0, {}]",
                    m.id, self.timeline.duration_ms.max(0)
                ));
            }
        }
        Ok(())
    }

    /// `document_rev` (C5/E0 §E0.6): SHA-256 hex of canonical JSON of
    /// **pixel-affecting inputs only** — `schemaVersion`, EFFECTIVE
    /// `canvas`, `timeline`, all `tracks.*`, EFFECTIVE
    /// `export.{layoutTemplate,safeMarginPct,resolution,aspect}` and
    /// `sourceFingerprints` (per referenced media file
    /// `{name,size,mtimeMs}`).
    ///
    /// "Effective" = after E5 preset resolution (`export.presetId` merged
    /// under explicit `export.*` fields). Hashing the resolved values —
    /// not the raw document fields — keeps the rev **stable across the
    /// export preset writeback**: `doc.revision()` on the input document
    /// equals `report.document_rev` (CODEX E0-review N1), while two
    /// presets that produce different canvases still get different revs.
    /// Preset resolution failure (unknown id) falls back to raw fields —
    /// the export itself errors on that path anyway.
    ///
    /// Explicitly EXCLUDED: all other `export.*` encode params
    /// (presetId/quality/crf/bitrateKbps/encoderPreset/encoder/hwAccel/
    /// metadata/thumbnail/audio*), `preview.*`, `projectId`,
    /// `source.projectDir`. Changing crf or a preview hint does NOT bump
    /// the rev; changing the effective layout or a track does.
    /// (`export.fps`/`export.resolution` DO bump the rev — they override
    /// `canvas.*` during preset resolution, i.e. they are pixel-affecting.)
    ///
    /// E4 cache keys and E5 job identity MUST call this; do not
    /// reimplement. Canonicalization: serde struct order + `json!` object
    /// order (insertion order preserved by `preserve_order` feature).
    pub fn revision(&self) -> String {
        use sha2::Digest;
        let eff = crate::export::presets::resolve(&self.export).ok();
        let eff_fps = eff.as_ref().and_then(|e| e.fps);
        // Effective canvas = aspect+resolution resolved exactly like export
        // (E5L-C). The aspect-only rule is idempotent, so re-deriving on the
        // export-mutated canvas yields the same dims — N1 stays stable.
        let (eff_asp, eff_res) = match &eff {
            Some(e) => (e.aspect.clone(), e.resolution),
            None => (self.export.aspect.clone(), self.export.resolution),
        };
        let dims = crate::export::layout_templates::resolve_canvas(
            eff_asp.as_deref(),
            eff_res,
            self.canvas.width,
            self.canvas.height,
        );
        let eff_layout = eff.as_ref().map(|e| {
            serde_json::json!({
                "layoutTemplate": e.layout_template,
                "safeMarginPct": self.export.safe_margin_pct,
                "resolution": e.resolution,
                "aspect": e.aspect,
            })
        });
        let r = serde_json::json!({
            "schemaVersion": self.schema_version,
            "canvas": {
                "width": dims.w,
                "height": dims.h,
                "fps": eff_fps.unwrap_or(self.canvas.fps),
                "background": self.canvas.background,
            },
            "timeline": self.timeline,
            "tracks": self.tracks,
            "exportLayout": eff_layout.unwrap_or_else(|| serde_json::json!({
                "layoutTemplate": self.export.layout_template,
                "safeMarginPct": self.export.safe_margin_pct,
                "resolution": self.export.resolution,
                "aspect": self.export.aspect,
            })),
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
        // v2: every clip's media file is a render input — fingerprint it.
        for layer in &self.tracks.layers {
            for clip in &layer.clips {
                names.push(clip.source.file.as_str());
            }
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
            schema_version: RENDER_SCHEMA_VERSION,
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
    fn camera_layout_explicit_detected() {
        // Explicit layout → layout_explicit=true (C3 warning input).
        let with: CameraTrack = serde_json::from_str(r#"{"enabled":true,"layout":"top_left"}"#).unwrap();
        assert_eq!(with.layout, CameraLayout::TopLeft);
        assert!(with.layout_explicit);
        // Absent layout → default BottomRight, explicit=false.
        let without: CameraTrack = serde_json::from_str(r#"{"enabled":true}"#).unwrap();
        assert_eq!(without.layout, CameraLayout::BottomRight);
        assert!(!without.layout_explicit);
        // Round-trip never serializes the flag.
        let json = serde_json::to_string(&with).unwrap();
        assert!(!json.contains("layoutExplicit") && !json.contains("layout_explicit"));
        let back: CameraTrack = serde_json::from_str(&json).unwrap();
        assert!(back.layout_explicit);
    }

    #[test]
    fn camera_layout_explicit_roundtrip_stable() {
        // E5L-N2: serialize must not fabricate explicitness. A default,
        // non-explicit track omits `layout` → reparse stays false.
        let plain = CameraTrack::default();
        let json = serde_json::to_string(&plain).unwrap();
        assert!(!json.contains("\"layout\""), "default layout omitted: {json}");
        let back: CameraTrack = serde_json::from_str(&json).unwrap();
        assert!(!back.layout_explicit);
        assert_eq!(back.layout, CameraLayout::BottomRight);

        // Explicit BottomRight survives the round-trip as explicit.
        let mut expl = CameraTrack::default();
        expl.layout_explicit = true;
        let json = serde_json::to_string(&expl).unwrap();
        assert!(json.contains("\"layout\":\"bottom_right\""), "{json}");
        let back: CameraTrack = serde_json::from_str(&json).unwrap();
        assert!(back.layout_explicit);

        // Non-default layout set Rust-side (flag false) still serializes
        // the value; reparse marks it explicit (documented behavior).
        let mut custom = CameraTrack::default();
        custom.layout = CameraLayout::TopLeft;
        let json = serde_json::to_string(&custom).unwrap();
        assert!(json.contains("\"layout\":\"top_left\""), "{json}");
        let back: CameraTrack = serde_json::from_str(&json).unwrap();
        assert_eq!(back.layout, CameraLayout::TopLeft);
        assert!(back.layout_explicit);
    }

    #[test]
    fn roundtrip_json() {
        let doc = sample();
        let json = serde_json::to_string_pretty(&doc).unwrap();
        assert!(json.contains(&format!("\"schemaVersion\": {RENDER_SCHEMA_VERSION}")));
        assert!(json.contains("\"screen.mp4\""));
        // projectDir + default preview are runtime-only — not persisted.
        assert!(!json.contains("projectDir"));
        assert!(!json.contains("\"preview\""));
        let back: RenderDocument = serde_json::from_str(&json).unwrap();
        assert_eq!(back.schema_version, RENDER_SCHEMA_VERSION);
        assert_eq!(back.canvas.width, 1920);
        assert_eq!(back.tracks.screen.transform.w, -1);
        assert_eq!(back.tracks.camera.layout, CameraLayout::BottomRight);
        assert_eq!(back.tracks.annotations.burn_mode, None);
        assert_eq!(back.tracks.annotations.effective_mode(), RenderMode::AssOverlay);
    }

    #[test]
    fn schema_version_bounds_enforced() {
        // v1 read-shim + current v2 accepted; anything outside rejected.
        let mut doc = sample();
        doc.schema_version = 1;
        assert!(doc.validate().is_ok(), "v1 docs remain valid input");
        doc.schema_version = RENDER_SCHEMA_VERSION;
        assert!(doc.validate().is_ok());
        doc.schema_version = RENDER_SCHEMA_VERSION + 1;
        assert!(doc.validate().unwrap_err().contains("schemaVersion"));
        doc.schema_version = 0;
        assert!(doc.validate().is_err());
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
        t.burn_mode = Some(BurnMode::AssOverlay);
        assert_eq!(t.effective_mode(), RenderMode::AssOverlay);
        t.render = Some(TrackRender { mode: RenderMode::GpuCompositor, ..Default::default() });
        assert_eq!(t.effective_mode(), RenderMode::GpuCompositor);
        t.burn_mode = Some(BurnMode::GpuCompositor); // legacy field disagrees — render still wins
        assert_eq!(t.effective_mode(), RenderMode::GpuCompositor);
    }

    #[test]
    fn legacy_and_canon_export_keys_canon_wins_with_warning() {
        // D7: preset+presetId / speed+encoderPreset must NOT hard-error —
        // canon wins, conflict recorded for the warning channel.
        let j = r##"{
            "schemaVersion": 1,
            "source": {"screen": "screen.mp4"},
            "canvas": {"width": 640, "height": 360, "fps": 30, "background": "#000"},
            "timeline": {"durationMs": 1000, "segments": []},
            "export": {"preset": "mp4-720p30-draft", "presetId": "mp4-1080p30-balanced",
                       "speed": "slow", "encoderPreset": "fast"}
        }"##;
        let doc: RenderDocument = serde_json::from_str(j).unwrap();
        assert_eq!(doc.export.preset_id, "mp4-1080p30-balanced");
        assert_eq!(doc.export.encoder_preset, "fast");
        assert_eq!(doc.export.legacy_conflicts.len(), 2, "{:?}", doc.export.legacy_conflicts);
        // Legacy-only documents still work.
        let j2 = r##"{"schemaVersion":1,"source":{"screen":"s.mp4"},"canvas":{"width":1,"height":1,"fps":30,"background":"#000"},"timeline":{"durationMs":1,"segments":[]},"export":{"preset":"mp4-720p30-draft","speed":"slow"}}"##;
        let d2: RenderDocument = serde_json::from_str(j2).unwrap();
        assert_eq!(d2.export.preset_id, "mp4-720p30-draft");
        assert_eq!(d2.export.encoder_preset, "slow");
        assert!(d2.export.legacy_conflicts.is_empty());
        // Re-serialization emits canon names only.
        let back = serde_json::to_string(&doc.export).unwrap();
        assert!(back.contains("presetId"), "{back}");
        assert!(back.contains("encoderPreset"), "{back}");
        assert!(!back.contains("\"preset\""), "{back}");
        assert!(!back.contains("\"speed\""), "{back}");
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
        // audio do not change pixels on the canvas grid.
        let mut f = sample();
        f.export.crf = Some(18);
        f.export.encoder_preset = "medium".into();
        assert_eq!(a.revision(), f.revision(), "encode params must not bump rev");
        // export.fps/resolution override canvas.* at preset resolution —
        // pixel-affecting, so they DO bump rev (N1: hashed as effective).
        let mut f2 = sample();
        f2.export.fps = Some(60);
        assert_ne!(a.revision(), f2.revision(), "export.fps changes output timing");
        // ...but layout-affecting export fields DO.
        let mut g = sample();
        g.export.layout_template = Some("screen-center".into());
        assert_ne!(a.revision(), g.revision());
    }

    #[test]
    fn document_rev_stable_across_preset_writeback() {
        // CODEX E0-review N1: rev(input) must equal rev(doc after the
        // export preset writeback) — E4 cache keys and E5 job equality
        // key off the same rev the report carries.
        let mut doc = sample();
        doc.export.preset_id = "mp4-720p30-draft".into();
        let rev_in = doc.revision();
        // Simulate export.rs writeback verbatim.
        let eff = crate::export::presets::resolve(&doc.export).unwrap();
        if let Some(r) = eff.resolution {
            doc.canvas.width = r.w;
            doc.canvas.height = r.h;
        }
        if let Some(f) = eff.fps {
            doc.canvas.fps = f;
        }
        doc.export.resolution = eff.resolution;
        doc.export.aspect = eff.aspect.clone();
        doc.export.layout_template = eff.layout_template.clone();
        assert_eq!(rev_in, doc.revision(), "preset writeback must not change rev");
        // A preset with a different effective layout → different rev.
        let mut doc2 = sample();
        doc2.export.preset_id = "mp4-vertical-1080x1920".into();
        assert_ne!(rev_in, doc2.revision());
        // Same effective canvas via explicit fields → same rev as preset.
        let mut doc3 = sample();
        doc3.export.preset_id = "mp4-720p30-draft".into();
        doc3.export.resolution = Some(ExportResolution { w: 1280, h: 720 });
        doc3.export.fps = Some(30);
        assert_eq!(rev_in, doc3.revision(), "explicit == preset effective → same rev");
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

    // ------------------------------------------------------------------
    // v2 multi-track layers
    // ------------------------------------------------------------------

    fn layer_json() -> &'static str {
        r##"{
            "schemaVersion": 2,
            "source": {"screen": "screen.mp4"},
            "canvas": {"width": 640, "height": 360, "fps": 30, "background": "#000"},
            "timeline": {"durationMs": 20000, "segments": []},
            "tracks": {"layers": [
                {"id": "L1", "kind": "video", "name": "B-roll", "enabled": true,
                 "opacity": 0.8, "clips": [
                    {"id": "c1", "source": {"kind": "project", "file": "broll.mp4"},
                     "srcInMs": 1000, "srcOutMs": 6000, "timelineStartMs": 2000,
                     "transform": {"x": 10, "y": 10, "w": 200, "h": 100}}
                 ]},
                {"id": "L2", "kind": "audio", "name": "Voiceover",
                 "clips": [
                    {"id": "a1", "source": {"file": "vo.wav"},
                     "srcInMs": 0, "srcOutMs": 8000, "timelineStartMs": 500,
                     "gainDb": -3.0, "fadeInMs": 200, "fadeOutMs": 200}
                 ]}
            ]}
        }"##
    }

    #[test]
    fn v2_layers_parse_and_defaults() {
        let doc: RenderDocument = serde_json::from_str(layer_json()).unwrap();
        assert_eq!(doc.tracks.layers.len(), 2);
        let v = &doc.tracks.layers[0];
        assert_eq!(v.kind.as_str(), "video");
        assert_eq!(v.kind.render_kind(), LayerKind::Video);
        assert!(v.enabled && !v.locked);
        assert_eq!(v.opacity, 0.8);
        assert_eq!(v.blend, BlendMode::Normal);
        let c = &v.clips[0];
        assert_eq!(c.source.file, "broll.mp4");
        assert_eq!(c.src_in_ms, 1000);
        assert_eq!(c.timeline_start_ms, 2000);
        assert_eq!(c.speed, 1.0);
        assert_eq!(c.out_end_ms(), 7000, "2s + (6000-1000)/1.0");
        let a = &doc.tracks.layers[1];
        assert_eq!(a.kind.as_str(), "audio");
        assert_eq!(a.kind.render_kind(), LayerKind::Audio);
        assert!(!a.is_visual());
        assert_eq!(a.clips[0].gain_db, Some(-3.0));
        assert_eq!(a.clips[0].fade_in_ms, 200);
        doc.validate().unwrap();
    }

    #[test]
    fn v1_doc_has_empty_layers() {
        let doc: RenderDocument = serde_json::from_str(narrow_v1()).unwrap();
        assert!(doc.tracks.layers.is_empty());
        // And serializes without the field at all.
        let back = serde_json::to_string(&doc).unwrap();
        assert!(!back.contains("\"layers\""), "{back}");
    }

    fn narrow_v1() -> &'static str {
        r##"{
            "schemaVersion": 1,
            "source": {"screen": "screen.mp4"},
            "canvas": {"width": 640, "height": 360, "fps": 30, "background": "#000"},
            "timeline": {"durationMs": 1000, "segments": []}
        }"##
    }

    #[test]
    fn v2_layer_validation_errors() {
        let mut doc: RenderDocument = serde_json::from_str(layer_json()).unwrap();
        doc.tracks.layers[0].clips[0].src_out_ms = 500; // <= src_in
        assert!(doc.validate().unwrap_err().contains("srcOutMs"));

        let mut doc: RenderDocument = serde_json::from_str(layer_json()).unwrap();
        doc.tracks.layers[0].id = String::new();
        assert!(doc.validate().unwrap_err().contains("missing id"));

        let mut doc: RenderDocument = serde_json::from_str(layer_json()).unwrap();
        doc.tracks.layers[0].clips[0].speed = 0.0;
        assert!(doc.validate().unwrap_err().contains("speed"));

        let mut doc: RenderDocument = serde_json::from_str(layer_json()).unwrap();
        doc.tracks.layers[0].clips[0].timeline_start_ms = -1;
        assert!(doc.validate().unwrap_err().contains("timelineStartMs"));
    }

    #[test]
    fn v2_layers_enter_revision_and_fingerprints() {
        let a: RenderDocument = serde_json::from_str(narrow_v1()).unwrap();
        let b: RenderDocument = serde_json::from_str(layer_json()).unwrap();
        // Layer order + clip fields are render-affecting → rev differs.
        assert_ne!(a.revision(), b.revision());
        // Reordering layers changes z-order → different rev.
        let mut c = b.clone();
        c.tracks.layers.swap(0, 1);
        assert_ne!(b.revision(), c.revision());
        // Clip media file is fingerprinted: renaming changes rev even if
        // the file doesn't exist (fingerprint falls back to nulls but the
        // NAME is hashed).
        let mut d: RenderDocument = serde_json::from_str(layer_json()).unwrap();
        d.tracks.layers[0].clips[0].source.file = "other.mp4".into();
        assert_ne!(b.revision(), d.revision());
        // Audio-only fields still bump rev (single rev covers A/V).
        let mut e: RenderDocument = serde_json::from_str(layer_json()).unwrap();
        e.tracks.layers[1].clips[0].gain_db = Some(-6.0);
        assert_ne!(b.revision(), e.revision());
    }

    #[test]
    fn unsafe_project_paths_rejected() {
        assert!(is_safe_project_rel("media/a.mp4"));
        assert!(is_safe_project_rel("./media/a.mp4"));
        for bad in [
            "../evil.mp4",
            "media/../../etc/passwd",
            "/abs/path.mp4",
            "C:/Windows/x.mp4",
            "C:\\Windows\\x.mp4",
            "media\\win.mp4",
            "",
        ] {
            assert!(!is_safe_project_rel(bad), "should reject {bad:?}");
        }
        let mut doc: RenderDocument = serde_json::from_str(layer_json()).unwrap();
        doc.tracks.layers[0].clips[0].source.file = "../evil.mp4".into();
        assert!(doc.validate().unwrap_err().contains("safe project-relative"));
        let mut doc: RenderDocument = serde_json::from_str(layer_json()).unwrap();
        doc.source.screen = "sub/dir/screen.mp4".into();
        doc.validate().unwrap(); // nested relative dirs stay legal
        doc.source.screen = "../screen.mp4".into();
        assert!(doc.validate().unwrap_err().contains("unsafe project-relative"));
    }

    // ---- W-073-P2a: multi-sequence migration -------------------------

    fn tracks_with_two_layers() -> TrackSet {
        let mut t = TrackSet::default();
        t.layers = vec![
            TrackLayer {
                id: "v".into(), kind: LaneKind::VIDEO.into(), name: "V".into(),
                enabled: true, locked: false, muted: false, size: Default::default(),
                opacity: 1.0, blend: "normal".into(), clips: vec![],
            },
            TrackLayer {
                id: "a".into(), kind: LaneKind::AUDIO.into(), name: "A".into(),
                enabled: true, locked: false, muted: false, size: Default::default(),
                opacity: 1.0, blend: "normal".into(), clips: vec![],
            },
        ];
        t.markers = vec![TrackMarker { id: "m".into(), at_ms: 100, name: "ch".into() }];
        t
    }

    #[test]
    fn migrate_sequences_wraps_legacy_doc() {
        // Legacy doc: no `sequences` key → sequence 0 IS the flat doc.
        let mut t = tracks_with_two_layers();
        t.migrate_sequences();
        assert_eq!(t.sequences.len(), 1);
        assert_eq!(t.active_sequence, 0);
        let s = &t.sequences[0];
        assert_eq!(s.id, "seq_1");
        assert_eq!(s.name, "Sequence 1");
        assert_eq!(s.layers.len(), 2);
        assert_eq!(s.markers.len(), 1);
        // Mirror invariant: working fields == active sequence content.
        assert_eq!(t.layers.len(), 2);
        assert_eq!(t.markers.len(), 1);
        // Idempotent.
        t.migrate_sequences();
        assert_eq!(t.sequences.len(), 1);
    }

    #[test]
    fn migrate_sequences_clamps_active_index() {
        let mut t = tracks_with_two_layers();
        t.sequences = vec![
            Sequence { id: "s1".into(), name: "One".into(), layers: vec![], markers: vec![] },
            Sequence { id: "s2".into(), name: "Two".into(), layers: vec![], markers: vec![] },
        ];
        t.active_sequence = 9; // out of range
        t.migrate_sequences();
        assert_eq!(t.active_sequence, 1);
        // Mirror refreshed from the clamped active sequence (empty here).
        assert!(t.layers.is_empty());
        assert!(t.markers.is_empty());
    }

    #[test]
    fn select_sequence_commits_and_switches() {
        let mut t = tracks_with_two_layers();
        t.migrate_sequences();
        // Add a second sequence with different content.
        t.sequences.push(Sequence {
            id: "seq_2".into(), name: "Seq 2".into(),
            layers: vec![TrackLayer {
                id: "x".into(), kind: "custom-kind".into(), name: "X".into(),
                enabled: true, locked: false, muted: false, size: Default::default(),
                opacity: 1.0, blend: "normal".into(), clips: vec![],
            }],
            markers: vec![],
        });
        // Dirty the working fields, then switch — they must commit into seq 0.
        t.layers[0].name = "Edited".into();
        t.select_sequence(1);
        assert_eq!(t.active_sequence, 1);
        assert_eq!(t.layers.len(), 1);
        assert_eq!(t.layers[0].kind.as_str(), "custom-kind");
        // Switch back: seq 0 kept the edit.
        t.select_sequence(0);
        assert_eq!(t.layers[0].name, "Edited");
        assert_eq!(t.layers.len(), 2);
    }

    #[test]
    fn untyped_lane_kind_roundtrip() {
        // Free-form kind survives serde verbatim; render_kind maps it.
        let json = r##"{"id":"l","kind":"captions","name":"C","clips":[]}"##;
        let l: TrackLayer = serde_json::from_str(json).unwrap();
        assert_eq!(l.kind.as_str(), "captions");
        assert!(!l.kind.is_known());
        assert_eq!(l.kind.render_kind(), LayerKind::Video);
        assert!(l.is_visual());
        let back = serde_json::to_string(&l).unwrap();
        assert!(back.contains("\"captions\""), "{back}");
        // Missing kind → default video; missing muted/size → defaults.
        let l2: TrackLayer = serde_json::from_str(r##"{"id":"l2","clips":[]}"##).unwrap();
        assert_eq!(l2.kind.as_str(), "video");
        assert!(!l2.muted);
        assert_eq!(l2.size, LaneSize::Auto);
    }

    #[test]
    fn lane_muted_and_size_fields() {
        let mut t = tracks_with_two_layers();
        t.layers[1].muted = true;
        t.layers[0].size = LaneSize::Large;
        let json = serde_json::to_string(&t).unwrap();
        assert!(json.contains("\"muted\":true"), "{json}");
        assert!(json.contains("\"size\":\"large\""), "{json}");
        let back: TrackSet = serde_json::from_str(&json).unwrap();
        assert!(back.layers[1].muted);
        assert_eq!(back.layers[0].size, LaneSize::Large);
    }

    // ---- W-073-P3: flips, blend modes, clip keyframes ------------------

    #[test]
    fn p3_clip_fields_parse_and_sample() {
        let json = r##"{
            "schemaVersion": 2,
            "source": {"screen": "screen.mp4"},
            "canvas": {"width": 640, "height": 360, "fps": 30, "background": "#000"},
            "timeline": {"durationMs": 10000, "segments": []},
            "tracks": {"layers": [
                {"id": "L", "kind": "video", "blend": "multiply", "clips": [
                    {"id": "c", "source": {"file": "v.mp4"},
                     "srcInMs": 1000, "srcOutMs": 5000, "timelineStartMs": 0,
                     "flipH": true, "blend": "screen",
                     "keyframes": [
                        {"param": "opacity", "keys": [
                            {"at": 705600000, "value": 0.0, "easing": {"type": "linear"}},
                            {"at": 2822400000, "value": 1.0,
                             "easing": {"type": "bezier", "x1": 0.0, "y1": 0.0, "x2": 1.0, "y2": 1.0}}
                        ]}
                     ]}
                ]}
            ]}
        }"##;
        let doc: RenderDocument = serde_json::from_str(json).unwrap();
        let layer = &doc.tracks.layers[0];
        assert_eq!(layer.blend, BlendMode::Multiply);
        let c = &layer.clips[0];
        assert!(c.flip_h && !c.flip_v);
        assert_eq!(c.blend, Some(BlendMode::Screen));
        assert_eq!(c.keyframes.len(), 1);
        // Content ticks: srcIn=1000ms → 705600000, srcOut=5000ms → 3528000000.
        let (k0, k1) = c.content_tick_range();
        assert_eq!(k0, 705_600_000);
        assert_eq!(k1, 3_528_000_000);
        // Keys sit at content ticks 705.6M (=src 1000ms) and 2822.4M
        // (=src 4000ms). Output→src is speed-linear: out 0→src1000,
        // out 3000→src4000.
        assert_eq!(c.key_value_at_ms("opacity", 0), Some(0.0));
        assert_eq!(c.key_value_at_ms("opacity", 3_000), Some(1.0));
        // Midpoint output 1500ms → src 2500ms → halfway → ~0.5.
        let mid = c.key_value_at_ms("opacity", 1_500).unwrap();
        assert!((mid - 0.5).abs() < 0.05, "mid={mid}");
        assert!(c.key_value_at_ms("missing", 0).is_none());
        doc.validate().unwrap();
        // Blend wire names round-trip; unknown → Unknown.
        assert_eq!(BlendMode::from("darken"), BlendMode::Darken);
        assert_eq!(BlendMode::from("bogus"), BlendMode::Unknown);
        let u: BlendMode = serde_json::from_str("\"bogus\"").unwrap();
        assert_eq!(u, BlendMode::Unknown);
        assert_eq!(serde_json::to_string(&BlendMode::Screen).unwrap(), "\"screen\"");
    }

    #[test]
    fn p3_validate_rejects_bad_keyframes() {
        let base = |keys_json: &str| {
            format!(
                r##"{{"schemaVersion":2,"source":{{"screen":"s.mp4"}},
                "canvas":{{"width":64,"height":48,"fps":10,"background":"#000"}},
                "timeline":{{"durationMs":10000,"segments":[]}},
                "tracks":{{"layers":[{{"id":"L","kind":"video","clips":[{{
                    "id":"c","source":{{"file":"v.mp4"}},"srcInMs":1000,"srcOutMs":5000,
                    "timelineStartMs":0,"keyframes":[{{"param":"opacity","keys":[{keys_json}]}}]}}]}}]}}}}"##
            )
        };
        // Valid baseline.
        let ok = base(r#"{"at":705600000,"value":0.0},{"at":2822400000,"value":1.0}"#);
        let doc: RenderDocument = serde_json::from_str(&ok).unwrap();
        doc.validate().unwrap();
        // Out-of-order keys.
        let bad = base(r#"{"at":2822400000,"value":1.0},{"at":705600000,"value":0.0}"#);
        let doc: RenderDocument = serde_json::from_str(&bad).unwrap();
        assert!(doc.validate().unwrap_err().contains("increasing"));
        // Key outside the content span (srcIn=1000ms=705600000).
        let bad = base(r#"{"at":100,"value":0.0},{"at":705600000,"value":1.0}"#);
        let doc: RenderDocument = serde_json::from_str(&bad).unwrap();
        assert!(doc.validate().unwrap_err().contains("outside content range"));
        // Non-finite value (JSON can't express NaN — set it directly).
        let mut doc: RenderDocument = serde_json::from_str(&ok).unwrap();
        doc.tracks.layers[0].clips[0].keyframes[0].keys[0].value = f64::NAN;
        assert!(doc.validate().unwrap_err().contains("finite"));
        // Easing control point out of range.
        let bad = base(r#"{"at":705600000,"value":0.0,"easing":{"type":"bezier","x1":-0.5,"y1":0,"x2":1,"y2":1}}"#);
        let doc: RenderDocument = serde_json::from_str(&bad).unwrap();
        assert!(doc.validate().unwrap_err().contains("0..=1"));
        // Duplicate param tracks.
        let mut doc: RenderDocument = serde_json::from_str(&ok).unwrap();
        doc.tracks.layers[0].clips[0].keyframes.push(KeyframeTrack {
            param: "opacity".into(),
            keys: vec![],
        });
        assert!(doc.validate().unwrap_err().contains("duplicate keyframe param"));
        // Empty param.
        doc.tracks.layers[0].clips[0].keyframes.clear();
        doc.tracks.layers[0].clips[0].keyframes.push(KeyframeTrack {
            param: "  ".into(),
            keys: vec![],
        });
        assert!(doc.validate().unwrap_err().contains("missing param"));
    }

    #[test]
    fn applied_effect_defaults_and_roundtrip() {
        // W-073-P4: a bare package id is valid — params fall back to the
        // package defaults and the entry is enabled unless said otherwise.
        let e: AppliedEffect = serde_json::from_str(r#"{"id":"concat.adjust"}"#).unwrap();
        assert_eq!(e.id, "concat.adjust");
        assert!(e.params.is_empty());
        assert!(e.enabled);
        // Explicit false survives the round-trip.
        let off: AppliedEffect =
            serde_json::from_str(r#"{"id":"concat.blur","params":{"radius":4},"enabled":false}"#).unwrap();
        assert!(!off.enabled);
        assert_eq!(off.params.get("radius"), Some(&4.0));
        let json = serde_json::to_string(&off).unwrap();
        assert!(json.contains(r#""enabled":false"#));
        assert!(json.contains(r#""radius":4"#));
        let back: AppliedEffect = serde_json::from_str(&json).unwrap();
        assert_eq!(back, off);
    }

    #[test]
    fn clip_effects_roundtrip_and_empty_is_omitted() {
        // A clip without effects must not grow an "effects" key — old
        // documents stay byte-identical on save.
        let mut doc = sample();
        let clip_json = r#"{"id":"c1","source":{"kind":"project","file":""},"srcInMs":0,"srcOutMs":1000,"timelineStartMs":0,"speed":1.0}"#;
        let clip: TrackClip = serde_json::from_str(clip_json).unwrap();
        assert!(clip.effects.is_empty());
        let doc_json = serde_json::to_string(&doc).unwrap();
        assert!(!doc_json.contains(r#""effects""#));

        doc.tracks.layers.push(TrackLayer {
            id: "L1".into(),
            kind: LayerKind::Video.into(),
            name: "v".into(),
            enabled: true,
            locked: false,
            opacity: 1.0,
            blend: "normal".into(),
            muted: false,
            size: Default::default(),
            clips: vec![TrackClip {
                effects: vec![AppliedEffect {
                    id: "concat.adjust".into(),
                    params: BTreeMap::from([("transform.x".to_string(), 12.0)]),
                    enabled: true,
                }],
                ..clip
            }],
        });
        let doc_json = serde_json::to_string(&doc).unwrap();
        assert!(doc_json.contains(r#""effects""#));
        assert!(doc_json.contains("concat.adjust"));
        let back: RenderDocument = serde_json::from_str(&doc_json).unwrap();
        assert_eq!(back.tracks.layers[0].clips[0].effects.len(), 1);
        assert_eq!(
            back.tracks.layers[0].clips[0].effects[0].params.get("transform.x"),
            Some(&12.0)
        );
    }
}
