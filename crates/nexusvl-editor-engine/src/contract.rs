//! R4 artifact compatibility contract (ARCH-wrece0spec §E0.3).
//!
//! [`load_project`] resolves a project dir into absolute artifact paths;
//! [`validate_project`] produces a [`CompatibilityReport`] (errors vs
//! warnings — missing *optional* artifacts warn and disable their track,
//! missing *required* ones fail). Artifact *parsing* reuses the recorder
//! crate's public serde types: the engine consumes artifact files, never
//! recorder runtime internals (ADR-E0-004).

use crate::document::{CameraLayout, RenderDocument, RenderMode, RenderSource, RenderTimeline,
                      Segment, TrackLayer, TrackSet, Canvas, ExportSettings, PreviewConfig};
use crate::error::{EngineError, Result};
use nexusvl_recorder::project::{AnnotationDocument, Project, ProjectMeta, PROJECT_SCHEMA_VERSION};
use nexusvl_recorder::encoder::find_ffprobe;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// A resolved R4 project: manifest + absolute artifact paths that exist.
#[derive(Debug)]
pub struct ResolvedProject {
    pub dir: PathBuf,
    pub project: Project,
    pub meta: Option<ProjectMeta>,
    pub screen: PathBuf,
    pub camera: Option<PathBuf>,
    pub cursor: Option<PathBuf>,
    pub annotations_path: Option<PathBuf>,
    pub annotations_doc: Option<AnnotationDocument>,
    /// v2 (0.7.0): user media layers from `layers.json` — empty when the
    /// artifact is absent or unparsable (warn surfaced by validate_project).
    pub layers: Vec<TrackLayer>,
    /// Named styles for text clips (`tracks.textClipStyles`), also from
    /// `layers.json` — empty when absent.
    pub text_clip_styles: std::collections::BTreeMap<String, crate::captions::CaptionStyle>,
    /// Timeline markers → chapters (`tracks.markers`), also from
    /// `layers.json` — empty when absent.
    pub markers: Vec<crate::document::TrackMarker>,
    /// Parse error text when `layers.json` existed but failed to parse.
    pub layers_error: Option<String>,
    /// W-073-P2a: every sequence in `layers.json` (v2 schema). Empty for
    /// legacy single-sequence documents — `layers`/`markers` then hold
    /// the only sequence's contents.
    pub sequences: Vec<crate::document::Sequence>,
    /// Index into `sequences` of the active sequence (clamped).
    pub active_sequence: usize,
}

/// Validation outcome per spec: `ok` + machine-readable errors/warnings +
/// the resolved project when usable.
#[derive(Debug)]
pub struct CompatibilityReport {
    pub ok: bool,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
    pub resolved: Option<ResolvedProject>,
}

/// Resolve a project dir. Hard-fails only when `project.json` is missing or
/// unparsable or `schemaVersion != 1` — artifact presence is the validator's
/// job so callers get the full report instead of a first-error abort.
pub fn load_project(dir: &Path) -> Result<ResolvedProject> {
    let manifest_path = dir.join("project.json");
    let raw = std::fs::read_to_string(&manifest_path).map_err(|e| {
        EngineError::Artifact(format!("cannot read {}: {e}", manifest_path.display()))
    })?;
    let project: Project = serde_json::from_str(&raw)
        .map_err(|e| EngineError::Artifact(format!("invalid project.json: {e}")))?;
    if project.schema_version != PROJECT_SCHEMA_VERSION {
        return Err(EngineError::Artifact(format!(
            "unsupported project schemaVersion {} (expected {})",
            project.schema_version, PROJECT_SCHEMA_VERSION
        )));
    }
    let screen_name = project
        .files
        .screen
        .clone()
        .ok_or_else(|| EngineError::Artifact("project.json has no files.screen".into()))?;
    let resolve = |name: &Option<String>| -> Option<PathBuf> {
        name.as_ref().map(|n| dir.join(n)).filter(|p| p.is_file())
    };
    let layers_json = load_layers_json(&dir);
    Ok(ResolvedProject {
        dir: dir.to_path_buf(),
        screen: dir.join(screen_name),
        camera: resolve(&project.files.camera),
        cursor: resolve(&project.files.cursor),
        annotations_path: resolve(&project.files.annotations),
        annotations_doc: None, // loaded lazily by the exporter
        layers: layers_json.layers,
        text_clip_styles: layers_json.text_clip_styles,
        markers: layers_json.markers,
        layers_error: layers_json.error,
        sequences: layers_json.sequences,
        active_sequence: layers_json.active_sequence,
        project,
        meta: None,
    })
}

/// `layers.json` artifact (v2 multi-track): `{"version":1,"layers":[…]}`
/// with [`TrackLayer`] wire shape; W-073-P2a adds `sequences[]` +
/// `activeSequence` (v2 file schema — top-level `layers`/`markers` are
/// the active sequence's working copy). Missing file → empty; parse
/// failure → empty + error string for the compatibility report (never a
/// hard fail — a corrupt layers file must not block opening the project).
#[derive(Default)]
struct LayersJson {
    /// Active sequence's lanes (render input).
    layers: Vec<TrackLayer>,
    text_clip_styles: std::collections::BTreeMap<String, crate::captions::CaptionStyle>,
    /// Active sequence's markers.
    markers: Vec<crate::document::TrackMarker>,
    /// All sequences (empty for legacy single-sequence docs).
    sequences: Vec<crate::document::Sequence>,
    /// Clamped active sequence index.
    active_sequence: usize,
    /// Parse error text when the file existed but failed to parse.
    error: Option<String>,
}

fn load_layers_json(dir: &Path) -> LayersJson {
    let path = dir.join("layers.json");
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return LayersJson::default();
    };
    #[derive(Default, serde::Deserialize)]
    #[serde(rename_all = "camelCase", default)]
    struct LayersDoc {
        #[allow(dead_code)]
        version: u32,
        layers: Vec<TrackLayer>,
        /// Named styles for `LayerKind::Text` clips (W-070 text clips).
        text_clip_styles: std::collections::BTreeMap<String, crate::captions::CaptionStyle>,
        /// Timeline markers → chapters (W-070 markers).
        markers: Vec<crate::document::TrackMarker>,
        /// W-073-P2a v2: full sequence list + active index. Absent →
        /// legacy single-sequence document (top-level layers/markers).
        sequences: Vec<crate::document::Sequence>,
        active_sequence: usize,
    }
    match serde_json::from_str::<LayersDoc>(&raw) {
        Ok(d) => {
            // Sequences canonical when present; top-level layers/markers
            // are the active sequence's mirror (v2 file invariant).
            if d.sequences.is_empty() {
                LayersJson {
                    layers: d.layers,
                    text_clip_styles: d.text_clip_styles,
                    markers: d.markers,
                    sequences: Vec::new(),
                    active_sequence: 0,
                    error: None,
                }
            } else {
                let active = d.active_sequence.min(d.sequences.len() - 1);
                let seq = &d.sequences[active];
                LayersJson {
                    layers: seq.layers.clone(),
                    text_clip_styles: d.text_clip_styles,
                    markers: seq.markers.clone(),
                    sequences: d.sequences,
                    active_sequence: active,
                    error: None,
                }
            }
        }
        Err(e) => LayersJson {
            error: Some(format!("layers.json unparsable: {e}")),
            ..LayersJson::default()
        },
    }
}

/// Full compatibility check: resolve + artifact table from spec §E0.3.
pub fn validate_project(dir: &Path) -> CompatibilityReport {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut resolved = match load_project(dir) {
        Ok(r) => Some(r),
        Err(e) => {
            errors.push(e.to_string());
            None
        }
    };
    let Some(r) = resolved.as_mut() else {
        return CompatibilityReport { ok: false, errors, warnings, resolved: None };
    };

    // screen.mp4 — required, must have a video stream (ffprobe when available).
    if !r.screen.is_file() {
        errors.push(format!("screen file missing: {}", r.screen.display()));
    } else if let Some(ffprobe) = find_ffprobe() {
        match crate::media::ffmpeg::probe(&ffprobe, &r.screen) {
            Ok(info) if !info.has_video => {
                errors.push(format!("screen has no video stream: {}", r.screen.display()));
            }
            Ok(_) => {}
            Err(e) => warnings.push(format!("ffprobe screen failed (existence only): {e}")),
        }
    } else {
        warnings.push("ffprobe not found — screen stream not verified".into());
    }

    // meta.json — recommended; missing → probe fallback warning.
    let meta_name = r.project.files.meta.clone().unwrap_or_else(|| "meta.json".into());
    let meta_path = r.dir.join(&meta_name);
    if meta_path.is_file() {
        match std::fs::read_to_string(&meta_path)
            .map_err(|e| e.to_string())
            .and_then(|s| serde_json::from_str::<ProjectMeta>(&s).map_err(|e| e.to_string()))
        {
            Ok(m) => r.meta = Some(m),
            Err(e) => warnings.push(format!("meta.json unreadable, probe fallback: {e}")),
        }
    } else {
        warnings.push("meta.json missing — dimensions/duration fall back to ffprobe".into());
    }

    // cursor.json — optional; missing disables cursor FX (E2 anyway).
    if r.project.files.cursor.is_some() && r.cursor.is_none() {
        warnings.push("cursor.json referenced but missing — cursor FX disabled".into());
    }
    if let Some(p) = &r.cursor {
        match check_json_version(p, "cursor.json") {
            Ok(v) if v != 1 => warnings.push(format!("cursor.json version {v} != 1")),
            Err(e) => warnings.push(format!("cursor.json unreadable: {e}")),
            _ => {}
        }
    }

    // camera.mp4 — optional; referenced-but-missing warns.
    if r.project.files.camera.is_some() && r.camera.is_none() {
        warnings.push("camera track referenced but camera.mp4 missing — camera disabled".into());
    }

    // annotations.json — optional; referenced-but-missing warns; version check.
    // MED-4/N2: ONE shared parse path (`crate::annotations::load`) — the same
    //   function export uses, so validate and export can never diverge:
    //   object with "version" → normalized timed doc (v1; >1 hard error);
    //   top-level array → LEGACY per-video pixel-space list → from_legacy.
    if let Some(p) = &r.annotations_path {
        let parsed = crate::annotations::load(
            p,
            r.project.capture.width.max(1),
            r.project.capture.height.max(1),
        );
        match parsed {
            Ok(pa) => {
                if pa.was_legacy {
                    warnings.push(
                        "annotations.json is a legacy pixel-space array — converted via from_legacy"
                            .into(),
                    );
                }
                if pa.doc.version > 1 {
                    errors.push(format!(
                        "annotations.json version {} > 1 — hard error",
                        pa.doc.version
                    ));
                } else if pa.doc.version != 1 {
                    warnings.push(format!("annotations.json version {} != 1", pa.doc.version));
                }
                r.annotations_doc = Some(pa.doc);
            }
            Err(e) if e.contains("version") => errors.push(e),
            Err(e) => warnings.push(format!("annotations.json unreadable: {e}")),
        }
    } else if r.project.files.annotations.is_some() {
        warnings.push("annotations referenced but file missing — annotations disabled".into());
    }

    // v2 layers.json: surface parse failure as a warning (project still opens).
    if let Some(e) = &r.layers_error {
        warnings.push(format!("{e} — media layers disabled"));
    }
    // W-073-P2a: multi-sequence docs render the ACTIVE sequence only —
    // export/preview have no sequence switcher yet (Phase B+).
    if r.sequences.len() > 1 {
        warnings.push(format!(
            "layers.json has {} sequences — export/preview render the active sequence ({}) only",
            r.sequences.len(),
            r.active_sequence + 1
        ));
    }

    CompatibilityReport { ok: errors.is_empty(), errors, warnings, resolved }
}

fn check_json_version(path: &Path, what: &str) -> std::result::Result<u32, String> {
    let v: Value = serde_json::from_str(
        &std::fs::read_to_string(path).map_err(|e| format!("{what}: {e}"))?,
    )
    .map_err(|e| format!("{what}: {e}"))?;
    Ok(v.get("version").and_then(Value::as_u64).unwrap_or(0) as u32)
}

/// Validate an explicit [`RenderDocument`] against a project dir: schema
/// checks plus artifact presence for every file the document references.
pub fn validate_document(dir: &Path, doc: &RenderDocument) -> CompatibilityReport {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    if let Err(e) = doc.validate() {
        errors.push(e);
    }
    let base = doc.source.project_dir.as_deref().map(PathBuf::from).unwrap_or_else(|| dir.to_path_buf());
    let check = |name: &str, what: &str, required: bool, errors: &mut Vec<String>, warnings: &mut Vec<String>| {
        let p = base.join(name);
        if p.is_file() {
            true
        } else if required {
            errors.push(format!("{what} missing: {}", p.display()));
            false
        } else {
            warnings.push(format!("{what} referenced but missing: {}", p.display()));
            false
        }
    };
    check(&doc.source.screen, "screen", true, &mut errors, &mut warnings);
    if let Some(c) = &doc.source.camera {
        check(c, "camera", false, &mut errors, &mut warnings);
    }
    // cursor.json is referenced via source.cursor even when the track is
    // disabled (missing file ⇒ build_render_document leaves it off) —
    // mirror the camera check so the gap surfaces as a warning, not silence.
    if let Some(c) = &doc.source.cursor {
        check(c, "cursor", false, &mut errors, &mut warnings);
    }
    if doc.tracks.camera.enabled && doc.tracks.camera.file.is_none() {
        warnings.push("camera track enabled but no file".into());
    }
    // C1: warn only when the *effective* mode is gpu_compositor AND its
    // fallback can't produce pixels in E1 (ass_overlay fallback is fine —
    // export_headless records a FallbackEntry instead).
    if doc.tracks.annotations.enabled
        && doc.tracks.annotations.effective_mode() == RenderMode::GpuCompositor
        && doc.tracks.annotations.effective_fallback() != RenderMode::AssOverlay
    {
        warnings.push(
            "annotations render.mode gpu_compositor without ass_overlay fallback — E3 required, export will fail"
                .into(),
        );
    }
    // E3: same C1 contract for captions.
    if doc.tracks.captions.enabled
        && doc.tracks.captions.effective_mode() == RenderMode::GpuCompositor
        && doc.tracks.captions.effective_fallback() != RenderMode::AssOverlay
    {
        warnings.push(
            "captions render.mode gpu_compositor without ass_overlay fallback — export will fail"
                .into(),
        );
    }
    // E3-B: surface GPU feature/runtime availability for gpu_compositor
    // requests (accept §8 — validate reports fallback decisions).
    let gpu_requested = (doc.tracks.annotations.enabled
        && doc.tracks.annotations.effective_mode() == RenderMode::GpuCompositor)
        || (doc.tracks.captions.enabled
            && doc.tracks.captions.effective_mode() == RenderMode::GpuCompositor);
    if gpu_requested {
        if !crate::export::gpu_overlay::compiled() {
            warnings.push(
                "render.mode gpu_compositor requested but wgpu/glyphon features not compiled — export falls back to ass_overlay".into(),
            );
        } else if !crate::export::gpu_overlay::available() {
            warnings.push(
                "render.mode gpu_compositor requested but no usable GPU adapter — export falls back to ass_overlay".into(),
            );
        }
    }
    if doc.tracks.captions.enabled {
        match doc.tracks.captions.file.as_ref() {
            Some(n) if base.join(n).is_file() => {}
            Some(n) => warnings.push(format!("captions enabled but file missing: {n}")),
            None => warnings.push("captions track enabled but no file configured".into()),
        }
    }
    // v2 layers: per-clip file presence + speed support warnings.
    for layer in &doc.tracks.layers {
        if !layer.enabled {
            continue;
        }
        for clip in &layer.clips {
            // Untyped lanes (W-073-P2a): text clip = inline payload on
            // any lane, or any clip on a `kind:"text"` lane.
            let is_text_clip = clip.text.is_some()
                || layer.render_kind() == crate::document::LayerKind::Text;
            // Text clips carry no media file (payload on `clip.text`);
            // an (ignored) file name still gets the safety check.
            if !is_text_clip || !clip.source.file.is_empty() {
                if !crate::document::is_safe_project_rel(&clip.source.file) {
                    warnings.push(format!(
                        "layer '{}' clip '{}': unsafe source.file '{}' — clip skipped",
                        layer.id, clip.id, clip.source.file
                    ));
                    continue;
                }
                let p = base.join(&clip.source.file);
                if !is_text_clip && !p.is_file() {
                    warnings.push(format!(
                        "layer '{}' clip '{}': media file missing: {}",
                        layer.id, clip.id, clip.source.file
                    ));
                }
            }
            if is_text_clip
                && clip
                    .text
                    .as_ref()
                    .map(|t| t.text.trim().is_empty())
                    .unwrap_or(true)
            {
                warnings.push(format!(
                    "layer '{}' clip '{}': text layer clip has no text payload — skipped",
                    layer.id, clip.id
                ));
            }
            // speed != 1.0 renders via setpts/atempo — no warning needed.
            if clip.out_end_ms() > doc.timeline.duration_ms {
                warnings.push(format!(
                    "layer '{}' clip '{}': ends at {}ms beyond timeline duration {}ms — clamped at export",
                    layer.id, clip.id, clip.out_end_ms(), doc.timeline.duration_ms
                ));
            }
            // E5 transitions: non-positive durations are ignored at
            // resolve; oversized ones clamp to the clip's output span.
            let span_ms = clip.out_end_ms() - clip.timeline_start_ms;
            for (edge, tr) in [
                ("transitionIn", clip.transition_in),
                ("transitionOut", clip.transition_out),
            ]
            .into_iter()
            .filter_map(|(e, t)| t.map(|tr| (e, tr)))
            {
                if tr.duration_ms <= 0 {
                    warnings.push(format!(
                        "layer '{}' clip '{}': {edge} duration {}ms <= 0 — ignored",
                        layer.id, clip.id, tr.duration_ms
                    ));
                } else if tr.duration_ms > span_ms {
                    warnings.push(format!(
                        "layer '{}' clip '{}': {edge} duration {}ms exceeds clip span {span_ms}ms — clamped",
                        layer.id, clip.id, tr.duration_ms
                    ));
                }
                // Spatial kinds on an audio-only clip degrade to the
                // gain ramps — the slide/wipe/zoom has no audio meaning.
                if layer.render_kind() == crate::document::LayerKind::Audio
                    && !matches!(
                        tr.kind,
                        crate::document::TransitionKind::Crossfade
                            | crate::document::TransitionKind::Dip
                            | crate::document::TransitionKind::Dissolve
                    )
                {
                    warnings.push(format!(
                        "layer '{}' clip '{}': {edge} kind '{}' on audio clip — only the gain ramp applies",
                        layer.id,
                        clip.id,
                        serde_json::to_value(tr.kind)
                            .ok()
                            .and_then(|v| v.as_str().map(str::to_owned))
                            .unwrap_or_else(|| "?".into())
                    ));
                }
            }
        }
    }
    // Text clips: warn on ignored fields (transitions/speed/transform on
    // text layers, text payload on media layers) — same list preview
    // emits, resolved through the shared clip seam.
    {
        let (plans, _) = crate::timeline::clips::apply_layer_caps(
            &crate::timeline::resolve_clips(doc),
        );
        warnings.extend(crate::textclips::clip_warnings(doc, &plans));
    }
    // D7: legacy/canonical export key conflicts (canon won at parse).
    warnings.extend(doc.export.legacy_conflicts.iter().cloned());
    if doc.tracks.cursor.enabled {
        // E2: cursor FX is live — validate file presence + render config.
        let name = doc.tracks.cursor.file.as_ref().or(doc.source.cursor.as_ref());
        match name {
            Some(n) if base.join(n).is_file() => {}
            Some(n) => warnings.push(format!("cursor enabled but file missing: {n}")),
            None => warnings.push("cursor track enabled but no file configured".into()),
        }
        if let Some(r) = &doc.tracks.cursor.render {
            if !r.visible {
                warnings.push("cursor render.visible=false — overlay disabled".into());
            }
        }
    }
    if doc.tracks.zoom.enabled {
        // E2: zoom config ranges are clamped at solve time — surface them.
        let (_, zw) = crate::zoom::keyframes::sanitize(&doc.tracks.zoom);
        warnings.extend(zw);
    }
    // E5L: aspect/layoutTemplate/safeMarginPct validation + C3 preview.
    if let Some(a) = doc.export.aspect.as_deref() {
        if matches!(
            crate::export::layout_templates::parse_aspect(a),
            crate::export::layout_templates::AspectParse::Unknown
        ) {
            warnings.push(format!(
                "export.aspect '{a}' not recognized (16:9|9:16|1:1|4:5|source) — ignored"
            ));
        }
    }
    // Effective template = preset-resolved (same merge export uses).
    let eff_tpl = crate::export::presets::resolve(&doc.export)
        .ok()
        .and_then(|e| e.layout_template)
        .or_else(|| doc.export.layout_template.clone());
    let tpl_owns_slot = eff_tpl
        .as_deref()
        .and_then(crate::export::layout_templates::LayoutTemplate::parse)
        .map(|t| t.owns_camera_slot())
        .unwrap_or(false);
    if let Some(t) = eff_tpl.as_deref() {
        if crate::export::layout_templates::LayoutTemplate::parse(t).is_none() {
            warnings.push(format!(
                "export.layoutTemplate '{t}' unknown — export falls back to screen-center"
            ));
        }
    }
    if tpl_owns_slot && doc.tracks.camera.layout_explicit {
        warnings.push(format!(
            "camera.layout will be ignored by layoutTemplate '{}' (C3)",
            eff_tpl.as_deref().unwrap_or("?")
        ));
    }
    if let Some(w) = crate::export::layout_templates::clamp_safe_margin(
        doc.export.safe_margin_pct,
    )
    .1
    {
        warnings.push(w);
    }
    CompatibilityReport { ok: errors.is_empty(), errors, warnings, resolved: None }
}

/// Build the default [`RenderDocument`] for a resolved project (E1.4:
/// `document --project <dir>`).
pub fn build_render_document(r: &ResolvedProject) -> RenderDocument {
    let p = &r.project;
    let meta = r.meta.as_ref();
    let (w, h, fps) = match meta {
        Some(m) if m.width > 0 => (m.width, m.height, m.fps.max(1)),
        _ => (p.capture.width, p.capture.height, p.capture.fps.max(1)),
    };
    RenderDocument {
        schema_version: crate::document::RENDER_SCHEMA_VERSION,
        project_id: Some(p.id.clone()),
        source: RenderSource {
            project_dir: Some(r.dir.display().to_string()),
            screen: p.files.screen.clone().unwrap_or_else(|| "screen.mp4".into()),
            camera: p.files.camera.clone(),
            cursor: p.files.cursor.clone(),
            annotations: p.files.annotations.clone(),
            meta: Some("meta.json".into()),
            captions: None,
        },
        canvas: Canvas { width: w, height: h, fps, background: "#000000".into() },
        timeline: RenderTimeline {
            duration_ms: p.timeline.duration_ms,
            segments: p
                .timeline
                .segments
                .iter()
                .map(|s| Segment {
                    id: s.id.clone(),
                    start_ms: s.start_ms,
                    end_ms: s.end_ms,
                    enabled: s.enabled,
                })
                .collect(),
        },
        tracks: TrackSet {
            screen: Default::default(),
            camera: crate::document::CameraTrack {
                enabled: r.camera.is_some(),
                file: p.files.camera.clone(),
                offset_ms: meta.and_then(|m| m.camera_offset_ms).unwrap_or(0),
                layout: CameraLayout::BottomRight,
                layout_explicit: false,
                transform: None,
            },
            cursor: crate::document::CursorTrackRef {
                enabled: r.cursor.is_some(), // E2: cursor.json present → overlay on
                file: p.files.cursor.clone(),
                render: None,
            },
            annotations: crate::document::AnnotationTrack {
                enabled: r.annotations_path.is_some(),
                file: p.files.annotations.clone(),
                burn_mode: None,
                render: None,
            },
            // E2/E3 tracks: off by default; documents opt in explicitly.
            zoom: crate::document::ZoomTrack::default(),
            captions: crate::document::CaptionTrack::default(),
            // v2: user media layers persisted in layers.json (0.7.0).
            layers: r.layers.clone(),
            text_clip_styles: r.text_clip_styles.clone(),
            markers: r.markers.clone(),
            // W-073-P2a: full sequence list + active index ride along
            // for round-trip fidelity; render reads `layers` = active.
            sequences: r.sequences.clone(),
            active_sequence: r.active_sequence,
        },
        export: ExportSettings::default(),
        preview: PreviewConfig::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexusvl_recorder::project::{ProjectCapture, ProjectFiles, ProjectSource, Timeline as ProjTimeline, TimelineSegment};

    fn manifest_json(dir: &Path, files: ProjectFiles) {
        let p = Project {
            schema_version: 1,
            id: "rec_t".into(),
            title: "t".into(),
            created_at: "2026-01-01T00:00:00Z".into(),
            updated_at: "2026-01-01T00:00:00Z".into(),
            source: ProjectSource { kind: "display".into(), source_id: None, source_title: None, crop: None },
            capture: ProjectCapture {
                fps: 30, width: 640, height: 360, scale_factor: 1.0,
                captured_system_audio: true, captured_microphone: false,
                captured_camera: false, tracks_cursor: false,
            },
            files,
            timeline: ProjTimeline {
                duration_ms: 2000,
                segments: vec![TimelineSegment { id: "s1".into(), start_ms: 0, end_ms: 2000, enabled: true }],
            },
            editor_state: Default::default(),
        };
        std::fs::write(dir.join("project.json"), serde_json::to_string(&p).unwrap()).unwrap();
    }

    #[test]
    fn missing_screen_file_is_error_not_panic() {
        let dir = tempfile::tempdir().unwrap();
        manifest_json(dir.path(), ProjectFiles { screen: Some("screen.mp4".into()), ..Default::default() });
        let rep = validate_project(dir.path());
        assert!(!rep.ok);
        assert!(rep.errors.iter().any(|e| e.contains("screen file missing")), "{:?}", rep.errors);
        assert!(rep.warnings.iter().any(|w| w.contains("meta.json")), "{:?}", rep.warnings);
    }

    #[test]
    fn referenced_but_missing_optionals_warn() {
        let dir = tempfile::tempdir().unwrap();
        manifest_json(dir.path(), ProjectFiles {
            screen: Some("screen.mp4".into()),
            camera: Some("camera.mp4".into()),
            annotations: Some("annotations.json".into()),
            ..Default::default()
        });
        // screen.mp4 exists but isn't a real video — without ffprobe we can't
        // verify; on machines WITH ffprobe this becomes a stream error, so
        // only assert the warning paths that don't depend on probing.
        std::fs::write(dir.path().join("screen.mp4"), b"not a video").unwrap();
        let rep = validate_project(dir.path());
        assert!(rep.warnings.iter().any(|w| w.contains("camera track referenced")), "{:?}", rep.warnings);
        assert!(rep.warnings.iter().any(|w| w.contains("annotations referenced")), "{:?}", rep.warnings);
    }

    #[test]
    fn bad_schema_version_fails_load() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("project.json"), r#"{"schemaVersion":99}"#).unwrap();
        // Unparsable as Project → artifact error either way.
        assert!(load_project(dir.path()).is_err());
    }

    #[test]
    fn build_document_maps_manifest_fields() {
        let dir = tempfile::tempdir().unwrap();
        manifest_json(dir.path(), ProjectFiles {
            screen: Some("screen.mp4".into()),
            camera: Some("camera.mp4".into()),
            ..Default::default()
        });
        std::fs::write(dir.path().join("screen.mp4"), b"x").unwrap();
        std::fs::write(dir.path().join("camera.mp4"), b"x").unwrap();
        let r = load_project(dir.path()).unwrap();
        let doc = build_render_document(&r);
        assert_eq!(doc.canvas.width, 640);
        assert_eq!(doc.canvas.fps, 30);
        assert_eq!(doc.timeline.duration_ms, 2000);
        assert!(doc.tracks.camera.enabled);
        assert_eq!(doc.tracks.camera.layout, CameraLayout::BottomRight);
        assert!(!doc.tracks.annotations.enabled);
        // Round-trip through JSON keeps it valid.
        doc.validate().unwrap();
    }

    #[test]
    fn layers_json_flows_into_render_document() {
        let dir = tempfile::tempdir().unwrap();
        manifest_json(dir.path(), ProjectFiles {
            screen: Some("screen.mp4".into()),
            ..Default::default()
        });
        std::fs::write(dir.path().join("screen.mp4"), b"x").unwrap();
        // v2 layers artifact (same wire shape recorder_project_layers_save writes).
        std::fs::write(dir.path().join("layers.json"), r##"{
            "version": 1,
            "layers": [{
                "id": "L1", "kind": "video", "name": "B-roll", "enabled": true,
                "clips": [{"id": "c1", "source": {"file": "media/broll.mp4"},
                           "srcInMs": 0, "srcOutMs": 4000, "timelineStartMs": 1000}]
            }]
        }"##).unwrap();
        let r = load_project(dir.path()).unwrap();
        assert_eq!(r.layers.len(), 1);
        let doc = build_render_document(&r);
        assert_eq!(doc.tracks.layers.len(), 1);
        assert_eq!(doc.tracks.layers[0].clips[0].source.file, "media/broll.mp4");
        doc.validate().unwrap();
        // Clip file is fingerprinted → renaming it changes document_rev.
        let mut doc2 = build_render_document(&r);
        doc2.tracks.layers[0].clips[0].source.file = "media/other.mp4".into();
        assert_ne!(doc.revision(), doc2.revision());
    }

    #[test]
    fn markers_json_flows_into_render_document() {
        let dir = tempfile::tempdir().unwrap();
        manifest_json(dir.path(), ProjectFiles {
            screen: Some("screen.mp4".into()),
            ..Default::default()
        });
        std::fs::write(dir.path().join("screen.mp4"), b"x").unwrap();
        std::fs::write(dir.path().join("layers.json"), r##"{
            "version": 1, "layers": [],
            "markers": [{"id": "m1", "atMs": 500, "name": "Intro"}]
        }"##).unwrap();
        let r = load_project(dir.path()).unwrap();
        assert_eq!(r.markers.len(), 1);
        let doc = build_render_document(&r);
        assert_eq!(doc.tracks.markers[0].name, "Intro");
        doc.validate().unwrap();
        // Chapters change the output file → markers DO bump document_rev.
        let mut doc2 = build_render_document(&r);
        doc2.tracks.markers.clear();
        assert_ne!(doc.revision(), doc2.revision());
    }

    #[test]
    fn corrupt_layers_json_warns_not_fails() {
        let dir = tempfile::tempdir().unwrap();
        manifest_json(dir.path(), ProjectFiles {
            screen: Some("screen.mp4".into()),
            ..Default::default()
        });
        std::fs::write(dir.path().join("screen.mp4"), b"x").unwrap();
        std::fs::write(dir.path().join("layers.json"), b"{not json").unwrap();
        let rep = validate_project(dir.path());
        assert!(rep.warnings.iter().any(|w| w.contains("layers.json")), "{:?}", rep.warnings);
        // Project still resolves; layers come back empty.
        let r = rep.resolved.unwrap();
        assert!(r.layers.is_empty());
        assert!(r.layers_error.is_some());
    }

    // ---- W-070-MIGRATION-MATRIX: layers.json version/compat fixtures ----

    fn proj_with_layers(dir: &Path, layers_json: &str) -> crate::document::RenderDocument {
        manifest_json(dir, ProjectFiles {
            screen: Some("screen.mp4".into()),
            ..Default::default()
        });
        std::fs::write(dir.join("screen.mp4"), b"x").unwrap();
        std::fs::write(dir.join("layers.json"), layers_json).unwrap();
        let r = load_project(dir).unwrap();
        build_render_document(&r)
    }

    #[test]
    fn layers_json_legacy_v1_loads_with_defaults() {
        // Pre-v2 shape: layers array only — no `version`, no aux keys,
        // clips carry only the fields that existed at v1 time.
        let dir = tempfile::tempdir().unwrap();
        let doc = proj_with_layers(dir.path(), r##"{
            "layers": [{
                "id": "L1", "kind": "video",
                "clips": [{"id": "c1", "source": {"file": "broll.mp4"},
                           "srcInMs": 0, "srcOutMs": 4000, "timelineStartMs": 500}]
            }]
        }"##);
        assert_eq!(doc.tracks.layers.len(), 1);
        let c = &doc.tracks.layers[0].clips[0];
        assert_eq!(c.speed, 1.0);
        assert!(!c.muted);
        assert_eq!(c.fade_in_ms, 0);
        assert!(c.transition_in.is_none() && c.transition_out.is_none());
        assert!(c.text.is_none());
        assert!(doc.tracks.text_clip_styles.is_empty());
        assert!(doc.tracks.markers.is_empty());
        doc.validate().unwrap();
    }

    #[test]
    fn layers_json_missing_optional_fields_default() {
        // Sparse clip: only required-ish fields present.
        let dir = tempfile::tempdir().unwrap();
        let doc = proj_with_layers(dir.path(), r##"{
            "version": 1,
            "layers": [{"id": "L1", "clips": [
                {"id": "c1", "source": {"file": "vo.wav"}, "srcOutMs": 2000}
            ]}]
        }"##);
        let l = &doc.tracks.layers[0];
        assert!(l.enabled, "enabled defaults true");
        assert_eq!(l.opacity, 1.0);
        let c = &l.clips[0];
        assert_eq!(c.src_in_ms, 0);
        assert_eq!(c.timeline_start_ms, 0);
        assert_eq!(c.speed, 1.0);
        doc.validate().unwrap();
    }

    #[test]
    fn layers_json_unknown_fields_forward_compat() {
        // Unknown keys at every level must be ignored, not fatal —
        // newer writers may add fields older readers haven't seen.
        let dir = tempfile::tempdir().unwrap();
        let doc = proj_with_layers(dir.path(), r##"{
            "version": 2,
            "futureTopLevel": {"anything": true},
            "layers": [{
                "id": "L1", "kind": "video", "futureLayerProp": 42,
                "clips": [{
                    "id": "c1", "source": {"file": "broll.mp4", "futureSrc": 1},
                    "srcInMs": 0, "srcOutMs": 1000, "timelineStartMs": 0,
                    "futureClipProp": "x"
                }]
            }],
            "markers": [{"id": "m1", "atMs": 100, "name": "ch1", "futureMarker": {}}]
        }"##);
        assert_eq!(doc.tracks.layers.len(), 1);
        assert_eq!(doc.tracks.markers.len(), 1);
        assert_eq!(doc.tracks.markers[0].name, "ch1");
        doc.validate().unwrap();
    }

    #[test]
    fn layers_json_aux_keys_preserved_and_rev_sensitive() {
        // textClipStyles + markers both flow into the render document
        // and both are pixel/output-affecting → they bump document_rev.
        let dir = tempfile::tempdir().unwrap();
        let doc = proj_with_layers(dir.path(), r##"{
            "version": 1, "layers": [],
            "textClipStyles": {"default": {"fontSizePx": 48, "color": "#FFD400"}},
            "markers": [{"id": "m1", "atMs": 250, "name": "Intro"}]
        }"##);
        assert_eq!(doc.tracks.markers.len(), 1);
        let style = &doc.tracks.text_clip_styles["default"];
        assert_eq!(style.font_size_px, 48);
        assert_eq!(style.color, "#FFD400");
        // Aux-only diff → different rev (markers→chapters, styles→text px).
        let dir2 = tempfile::tempdir().unwrap();
        let doc2 = proj_with_layers(dir2.path(), r##"{
            "version": 1, "layers": [],
            "textClipStyles": {"default": {"fontSizePx": 96, "color": "#FFD400"}},
            "markers": [{"id": "m1", "atMs": 250, "name": "Intro"}]
        }"##);
        assert_ne!(doc.revision(), doc2.revision(),
            "textClipStyles change rendered text → must bump rev");
        let mut doc3 = doc.clone();
        doc3.tracks.markers.clear();
        assert_ne!(doc.revision(), doc3.revision(),
            "markers→MP4 chapters → must bump rev");
    }
}
