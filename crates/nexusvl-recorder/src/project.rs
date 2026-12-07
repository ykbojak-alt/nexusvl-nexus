// Portions derived from Capptivo v1.0.4 (MIT), Copyright its authors.
// https://github.com/SECHAK-AG/capptivo — see THIRD_PARTY_NOTICES.md.
// project.rs in NexusVL (AGPL-3.0-or-later).

//! Recording project format `schemaVersion=1` + atomic store
//! (W-REC-R4-PROJECT, ARCH-wrecr4design §1–§2).
//!
//! Layout: `<recordings_root>/projects/<id>/` holding `project.json` (user
//! manifest), `meta.json` (volatile capture stats), `screen.mp4`, optional
//! `camera.mp4` / `cursor.json` / `annotations.json`. All JSON writes are
//! atomic (`<name>.tmp.<pid>` → fsync → rename → dir fsync best-effort) and
//! `project.json` read-modify-write is serialized by `manifest_write` —
//! the Capptivo `project/store.rs` pattern.
//!
//! Already-imported flat recordings get a lazy wrapper via
//! [`ProjectStore::wrap_file`] — no migration of existing library items.

use crate::annotations::Annotation;
use crate::model::{RecordingSpec, Rect};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Manifest schema version. Bump only with an explicit migration step.
pub const PROJECT_SCHEMA_VERSION: u32 = 1;
/// Annotation document schema version.
pub const ANNOTATION_DOC_VERSION: u32 = 1;

// ---------------------------------------------------------------------------
// project.json manifest (schemaVersion=1)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub schema_version: u32,
    pub id: String,
    pub title: String,
    /// ISO-8601 UTC, e.g. "2026-12-01T12:00:00Z".
    pub created_at: String,
    pub updated_at: String,
    pub source: ProjectSource,
    pub capture: ProjectCapture,
    pub files: ProjectFiles,
    pub timeline: Timeline,
    #[serde(default)]
    pub editor_state: EditorState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSource {
    /// "display" | "window" | "area" | "device".
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<Rect>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectCapture {
    pub fps: u32,
    pub width: u32,
    pub height: u32,
    pub scale_factor: f64,
    pub captured_system_audio: bool,
    pub captured_microphone: bool,
    pub captured_camera: bool,
    pub tracks_cursor: bool,
}

/// Relative file names inside the project dir — never absolute paths.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectFiles {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub camera: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub annotations: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Timeline {
    pub duration_ms: i64,
    pub segments: Vec<TimelineSegment>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineSegment {
    pub id: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditorState {
    pub version: u32,
    pub playhead_ms: i64,
    pub zoom: f64,
    pub annotations_visible: bool,
}

impl Default for EditorState {
    fn default() -> Self {
        EditorState { version: 1, playhead_ms: 0, zoom: 1.0, annotations_visible: true }
    }
}

// ---------------------------------------------------------------------------
// meta.json — volatile capture/encode stats
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectMeta {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub duration_seconds: f64,
    pub frames_encoded: u64,
    pub frames_dropped: u64,
    pub scale_factor: f64,
    pub camera_offset_ms: Option<i64>,
    /// Canonical camera track file name inside the project dir.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_file: Option<String>,
    /// Source file name the camera track was normalized from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera_original_file: Option<String>,
    /// `true` once `camera.mp4` is a normalized faststart H.264 MP4.
    #[serde(default)]
    pub camera_normalized: bool,
    pub audio: Option<MetaAudio>,
    pub encoder: Option<MetaEncoder>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MetaAudio {
    pub system: bool,
    pub mic: bool,
    pub sample_rate: u32,
    pub channels: u16,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MetaEncoder {
    pub name: String,
    /// Encoder that would be used if the hw probe failed (null for libx264).
    pub hw_fallback: Option<String>,
}

// ---------------------------------------------------------------------------
// annotations.json — ARCH §1.4 document (normalized 0..1 coords)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectAnnotationKind {
    Text,
    Box,
    Highlight,
    Arrow,
}

impl Default for ProjectAnnotationKind {
    fn default() -> Self {
        ProjectAnnotationKind::Text
    }
}

/// One timed annotation in project space: `start_ms`/`end_ms` on the recording
/// timeline, `x/y/w/h` normalized 0..=1 (resolution independent, ARCH §1.4).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectAnnotation {
    pub id: String,
    pub kind: ProjectAnnotationKind,
    pub start_ms: i64,
    /// `None` = until end of video.
    pub end_ms: Option<i64>,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub text: String,
    /// "#RRGGBB".
    pub color: String,
    pub opacity: f64,
    /// Border thickness px (box/outline).
    pub stroke_px: u32,
    /// Font size px (text).
    pub font_size_px: u32,
    pub filled: bool,
}

impl Default for ProjectAnnotation {
    fn default() -> Self {
        ProjectAnnotation {
            id: String::new(),
            kind: ProjectAnnotationKind::Text,
            start_ms: 0,
            end_ms: None,
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
            text: String::new(),
            color: "#FFD400".into(),
            opacity: 1.0,
            stroke_px: 0,
            font_size_px: 0,
            filled: false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AnnotationDocument {
    pub version: u32,
    pub items: Vec<ProjectAnnotation>,
}

impl AnnotationDocument {
    /// Convert the legacy per-video annotation list (pixel coords, plain array)
    /// into the project document (normalized coords).
    pub fn from_legacy(anns: &[Annotation], width: u32, height: u32) -> Self {
        let (w, h) = (width.max(1) as f64, height.max(1) as f64);
        AnnotationDocument {
            version: ANNOTATION_DOC_VERSION,
            items: anns
                .iter()
                .map(|a| ProjectAnnotation {
                    id: a.id.clone(),
                    kind: match a.kind {
                        crate::annotations::AnnotationKind::Text => ProjectAnnotationKind::Text,
                        crate::annotations::AnnotationKind::Box => ProjectAnnotationKind::Box,
                    },
                    start_ms: a.start_ms,
                    end_ms: a.end_ms,
                    x: a.x / w,
                    y: a.y / h,
                    w: a.w / w,
                    h: a.h / h,
                    text: a.text.clone(),
                    color: if a.color.is_empty() { "#FFD400".into() } else { a.color.clone() },
                    opacity: 1.0,
                    stroke_px: a.size.min(20),
                    font_size_px: if a.size == 0 { 36 } else { a.size },
                    filled: a.filled,
                })
                .collect(),
        }
    }

    /// Back to the legacy pixel-space list (for the existing drawtext/drawbox
    /// export path). Unsupported kinds (highlight/arrow) degrade to Box.
    pub fn to_legacy(&self, width: u32, height: u32) -> Vec<Annotation> {
        let (w, h) = (width.max(1) as f64, height.max(1) as f64);
        self.items
            .iter()
            .map(|a| Annotation {
                id: a.id.clone(),
                kind: match a.kind {
                    ProjectAnnotationKind::Text => crate::annotations::AnnotationKind::Text,
                    _ => crate::annotations::AnnotationKind::Box,
                },
                start_ms: a.start_ms,
                end_ms: a.end_ms,
                text: a.text.clone(),
                x: a.x * w,
                y: a.y * h,
                w: a.w * w,
                h: a.h * h,
                size: if a.kind == ProjectAnnotationKind::Text { a.font_size_px } else { a.stroke_px },
                color: a.color.clone(),
                filled: a.filled,
            })
            .collect()
    }
}

// ---------------------------------------------------------------------------
// ProjectStore
// ---------------------------------------------------------------------------

/// Canonical artifact index + atomic JSON store for recording projects.
/// `root` is the recordings root; projects live in `<root>/projects/<id>/`.
#[derive(Clone)]
pub struct ProjectStore {
    root: PathBuf,
    /// Serializes load→mutate→write on project.json (Capptivo manifest_write).
    /// Shared across clones so the pipeline's copy and any caller-held copy
    /// still serialize manifest writes.
    manifest_write: Arc<Mutex<()>>,
}

/// Everything the finalize path needs to materialize a project dir.
pub struct NativeFinalize<'a> {
    /// Explicit project id; `None` → `rec_<started_at_ms>`.
    pub id: Option<String>,
    pub spec: &'a RecordingSpec,
    /// Finished screen file (e.g. `<work>/.rec-*/final.mp4`) — MOVED into the
    /// project dir as `screen.mp4`.
    pub screen_src: &'a Path,
    /// Finished cursor track file (`<work>/.rec-*/cursor.json`), if any —
    /// moved to `cursor.json`.
    pub cursor_src: Option<&'a Path>,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub duration_ms: u64,
    pub frames_encoded: u64,
    pub frames_dropped: u64,
    pub scale_factor: f64,
    /// Encoder log label (e.g. "libx264-veryfast", "h264_nvenc").
    pub encoder_label: &'a str,
    /// `(is_mic, sample_rate, channels)` per muxed audio lane.
    pub audio_lanes: &'a [(bool, u32, u16)],
    /// Session start, unix ms — seeds id/title/timestamps.
    pub started_at_ms: i64,
    pub title: Option<String>,
}

/// Result of [`ProjectStore::finalize_native`]: the manifest plus the absolute
/// path of the canonical screen file inside the project dir.
pub struct FinalizedProject {
    pub project: Project,
    pub dir: PathBuf,
    pub screen_path: PathBuf,
}

impl ProjectStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        ProjectStore { root: root.into(), manifest_write: Arc::new(Mutex::new(())) }
    }

    /// `<root>/projects`.
    pub fn projects_dir(&self) -> PathBuf {
        self.root.join("projects")
    }

    fn validate_id(id: &str) -> Result<()> {
        if id.is_empty()
            || id.len() > 128
            || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            bail!("invalid project id '{id}' (allowed: [A-Za-z0-9_-])");
        }
        Ok(())
    }

    pub fn project_dir(&self, id: &str) -> Result<PathBuf> {
        Self::validate_id(id)?;
        Ok(self.projects_dir().join(id))
    }

    /// Fresh `rec_<ms>` id, suffixed `-2`, `-3`, … while the dir exists —
    /// two wraps/creates inside the same millisecond must not share a dir.
    fn fresh_id(&self) -> String {
        let base = format!("rec_{}", now_ms());
        let mut id = base.clone();
        for n in 2..1000u32 {
            if !self.projects_dir().join(&id).exists() {
                return id;
            }
            id = format!("{base}-{n}");
        }
        format!("{base}-{}", now_ms())
    }

    /// Create a fresh project dir + stub manifest. Returns `(id, dir)`.
    pub fn create(&self, title: Option<String>) -> Result<(String, PathBuf)> {
        let id = self.fresh_id();
        let dir = self.project_dir(&id)?;
        std::fs::create_dir_all(&dir)?;
        let now = iso_utc(now_ms());
        let project = Project {
            schema_version: PROJECT_SCHEMA_VERSION,
            id: id.clone(),
            title: title.unwrap_or_else(|| format!("Recording {}", ymd_hms(now_ms()))),
            created_at: now.clone(),
            updated_at: now,
            source: ProjectSource { kind: "display".into(), source_id: None, source_title: None, crop: None },
            capture: ProjectCapture {
                fps: 0, width: 0, height: 0, scale_factor: 1.0,
                captured_system_audio: false, captured_microphone: false,
                captured_camera: false, tracks_cursor: false,
            },
            files: ProjectFiles::default(),
            timeline: Timeline { duration_ms: 0, segments: Vec::new() },
            editor_state: EditorState::default(),
        };
        write_json(&dir, "project.json", &project)?;
        self.seed_default_layers(&id)?;
        Ok((id, dir))
    }

    /// Load + migrate + deserialize `project.json`.
    pub fn load(&self, id: &str) -> Result<Project> {
        Self::load_manifest(&self.project_dir(id)?)
    }

    /// Deserialize `project.json` inside an explicit dir (merge paths that
    /// aren't `<root>/projects/<id>` — e.g. staging dirs — use this).
    fn load_manifest(dir: &Path) -> Result<Project> {
        let path = dir.join("project.json");
        let raw = std::fs::read(&path)
            .with_context(|| format!("project manifest missing: {}", path.display()))?;
        let mut value: serde_json::Value = serde_json::from_slice(&raw)
            .with_context(|| format!("project manifest is not JSON: {}", path.display()))?;
        migrate_manifest(&mut value)?;
        serde_json::from_value(value).with_context(|| "project manifest failed schema validation".to_string())
    }

    /// Serialized load→mutate→atomic-write on project.json. User-edited fields
    /// survive as long as the mutation doesn't touch them (finalize merges).
    pub fn update_project(
        &self,
        id: &str,
        mutate: impl FnOnce(&mut Project),
    ) -> Result<Project> {
        let _guard = self.manifest_write.lock().unwrap_or_else(|e| e.into_inner());
        let dir = self.project_dir(id)?;
        let mut project = self.load(id)?;
        mutate(&mut project);
        project.updated_at = iso_utc(now_ms());
        write_json(&dir, "project.json", &project)?;
        Ok(project)
    }

    /// Save the editor state through the manifest lock.
    pub fn save_editor_state(&self, id: &str, state: EditorState) -> Result<()> {
        self.update_project(id, |p| p.editor_state = state)?;
        Ok(())
    }

    /// Atomically write `annotations.json`; returns the path.
    pub fn save_annotations(&self, id: &str, doc: &AnnotationDocument) -> Result<PathBuf> {
        let dir = self.project_dir(id)?;
        std::fs::create_dir_all(&dir)?;
        write_json(&dir, "annotations.json", doc)?;
        Ok(dir.join("annotations.json"))
    }

    /// Load `annotations.json`; missing file → empty v1 document.
    pub fn load_annotations(&self, id: &str) -> Result<AnnotationDocument> {
        let path = self.project_dir(id)?.join("annotations.json");
        let Ok(raw) = std::fs::read(&path) else {
            return Ok(AnnotationDocument { version: ANNOTATION_DOC_VERSION, items: Vec::new() });
        };
        let mut doc: AnnotationDocument = serde_json::from_slice(&raw)
            .with_context(|| format!("annotations.json is not valid: {}", path.display()))?;
        if doc.version == 0 {
            doc.version = ANNOTATION_DOC_VERSION;
        }
        Ok(doc)
    }

    /// v2 (0.7.0): `layers.json` — user media layers for the editor.
    /// Stored as opaque JSON here: the typed shape ([`TrackLayer`]) lives
    /// in `nexusvl-editor-engine` which depends on this crate, so the
    /// recorder store keeps the artifact value-level only.
    /// Missing file → `None`; parse failure → error.
    ///
    /// W-073-P2a: the returned doc is always migrated in-memory to the
    /// v2 multi-sequence shape ([`crate::layers_doc::migrate_on_load`]) —
    /// `sequences`/`activeSequence` are canonical, top-level
    /// `layers`/`markers` mirror the active sequence.
    pub fn load_layers(&self, id: &str) -> Result<Option<serde_json::Value>> {
        let path = self.project_dir(id)?.join("layers.json");
        match std::fs::read(&path) {
            Ok(raw) => {
                let mut doc: serde_json::Value = serde_json::from_slice(&raw)
                    .with_context(|| format!("layers.json is not valid: {}", path.display()))?;
                crate::layers_doc::migrate_on_load(&mut doc);
                Ok(Some(doc))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e).with_context(|| format!("cannot read {}", path.display())),
        }
    }

    /// Atomically write `layers.json`. The doc is normalized to the v2
    /// multi-sequence shape first
    /// ([`crate::layers_doc::prepare_for_save`]): legacy flat docs are
    /// wrapped into `sequences[0]` and the top-level `layers`/`markers`
    /// mirror is synced into the active sequence.
    pub fn save_layers(&self, id: &str, doc: &serde_json::Value) -> Result<()> {
        let dir = self.project_dir(id)?;
        std::fs::create_dir_all(&dir)?;
        let mut doc = doc.clone();
        crate::layers_doc::prepare_for_save(&mut doc);
        let bytes = serde_json::to_vec_pretty(&doc)?;
        atomic_write(&dir.join("layers.json"), &bytes)?;
        Ok(())
    }

    /// Serialized read-modify-write on `layers.json`: takes the shared
    /// `manifest_write` lock (same mutex that guards `project.json`,
    /// shared across store clones) so concurrent writers — `layers_save`,
    /// `media_relink`, `narrate`, `detach_audio` — can't lose each other's
    /// updates to last-writer-wins. `f` receives the freshly loaded doc
    /// (`{"version":1,"layers":[]}` when absent, `layers` guaranteed an
    /// array) and must not await; its `Ok` result is saved before the
    /// lock is released.
    pub fn update_layers<T>(
        &self,
        id: &str,
        f: impl FnOnce(&mut serde_json::Value) -> Result<T, String>,
    ) -> Result<T> {
        let _guard = self.manifest_write.lock().unwrap_or_else(|e| e.into_inner());
        let mut doc = self
            .load_layers(id)?
            .unwrap_or_else(crate::layers_doc::empty_doc);
        if doc.get("layers").and_then(serde_json::Value::as_array).is_none() {
            doc["layers"] = serde_json::json!([]);
        }
        let out = f(&mut doc).map_err(anyhow::Error::msg)?;
        self.save_layers(id, &doc)?;
        Ok(out)
    }

    /// Seed `layers.json` with the default editable tracks — an empty
    /// video lane and an empty audio lane — so a fresh project opens with
    /// "1 video + 1 audio track" ready for B-roll/music. Only writes when
    /// `layers.json` is absent: existing projects (user edits, detached
    /// audio, narrate layers) are never touched. Serialized on
    /// `manifest_write` like every other layers writer.
    ///
    /// Deliberately EMPTY clips: the recording itself is the mandatory
    /// base `screen` track (export errors when it is disabled), so a clip
    /// duplicating `screen.mp4` would double-render and — since only
    /// `LayerKind::Audio` clips feed the audio bus while base screen audio
    /// always plays — an audio clip on the same file would double the
    /// sound with no per-project mute channel to prevent it.
    pub fn seed_default_layers(&self, id: &str) -> Result<()> {
        let _guard = self.manifest_write.lock().unwrap_or_else(|e| e.into_inner());
        let dir = self.project_dir(id)?;
        let path = dir.join("layers.json");
        if path.is_file() {
            return Ok(());
        }
        // v2 shape (W-073-P2a): the lanes live in sequences[0] AND in
        // the top-level mirror — save_layers' prepare_for_save keeps
        // both in sync.
        let lane = |id: &str, kind: &str, name: &str| {
            serde_json::json!({
                "id": id, "kind": kind, "name": name,
                "enabled": true, "locked": false, "opacity": 1,
                "blend": "normal", "muted": false, "size": "auto",
                "clips": []
            })
        };
        let video = lane("lyr_video_1", "video", "Video 1");
        let audio = lane("lyr_audio_1", "audio", "Audio 1");
        let doc = serde_json::json!({
            "version": 2,
            "activeSequence": 0,
            "sequences": [{
                "id": "seq_1", "name": "Sequence 1",
                "layers": [video.clone(), audio.clone()],
                "markers": []
            }],
            "layers": [video, audio],
            "markers": []
        });
        let bytes = serde_json::to_vec_pretty(&doc)?;
        atomic_write(&path, &bytes)?;
        Ok(())
    }

    /// Atomically write `meta.json`.
    pub fn save_meta(&self, id: &str, meta: &ProjectMeta) -> Result<()> {
        let dir = self.project_dir(id)?;
        write_json(&dir, "meta.json", meta)?;
        Ok(())
    }

    /// Load `meta.json`; missing/corrupt → default (meta is volatile stats,
    /// never blocks project open).
    pub fn load_meta(&self, id: &str) -> Result<ProjectMeta> {
        let path = self.project_dir(id)?.join("meta.json");
        match std::fs::read(&path) {
            Ok(raw) => serde_json::from_slice(&raw)
                .with_context(|| format!("meta.json is not valid: {}", path.display())),
            Err(_) => Ok(ProjectMeta::default()),
        }
    }

    /// Attach a normalized camera track (W-REC-R3-CAMERA): index `camera.mp4`
    /// in `project.json` (`files.camera` + `capture.capturedCamera`) and
    /// stamp `cameraOffsetMs`/`cameraFile`/`cameraOriginalFile`/
    /// `cameraNormalized` in `meta.json`. `camera_file` is a relative name.
    pub fn attach_camera(
        &self,
        id: &str,
        camera_file: &str,
        original_file: Option<&str>,
        normalized: bool,
        offset_ms: Option<i64>,
    ) -> Result<()> {
        self.update_project(id, |p| {
            p.files.camera = Some(camera_file.to_string());
            p.capture.captured_camera = true;
        })?;
        let mut meta = self.load_meta(id)?;
        meta.camera_file = Some(camera_file.to_string());
        meta.camera_original_file = original_file.map(|s| s.to_string());
        meta.camera_normalized = normalized;
        if let Some(ms) = offset_ms {
            meta.camera_offset_ms = Some(ms);
        }
        self.save_meta(id, &meta)
    }

    /// Lazy wrapper for an already-imported flat recording: creates a project
    /// dir and links (hardlink, copy fallback) the video in as `screen.mp4`,
    /// then writes manifest + minimal meta. No migration of the source file —
    /// the library keeps pointing at its own path.
    pub fn wrap_file(&self, video: &Path, title: Option<String>) -> Result<FinalizedProject> {
        let id = self.fresh_id();
        let dir = self.project_dir(&id)?;
        std::fs::create_dir_all(&dir)?;
        let screen_path = dir.join("screen.mp4");
        if screen_path != video {
            link_or_copy(video, &screen_path)
                .with_context(|| format!("could not place {} into project dir", video.display()))?;
        }
        let bytes = std::fs::metadata(&screen_path).map(|m| m.len()).unwrap_or(0);
        let now = iso_utc(now_ms());
        let stem = video.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let project = Project {
            schema_version: PROJECT_SCHEMA_VERSION,
            id: id.clone(),
            title: title.unwrap_or_else(|| if stem.is_empty() { "Recording".into() } else { stem }),
            created_at: now.clone(),
            updated_at: now,
            source: ProjectSource { kind: "display".into(), source_id: None, source_title: None, crop: None },
            capture: ProjectCapture {
                fps: 0, width: 0, height: 0, scale_factor: 1.0,
                captured_system_audio: false, captured_microphone: false,
                captured_camera: false, tracks_cursor: false,
            },
            files: ProjectFiles { screen: Some("screen.mp4".into()), ..Default::default() },
            timeline: Timeline { duration_ms: 0, segments: Vec::new() },
            editor_state: EditorState::default(),
        };
        write_json(&dir, "project.json", &project)?;
        let _ = bytes; // size recorded in meta below via save_meta
        self.save_meta(&id, &ProjectMeta { duration_seconds: 0.0, ..Default::default() })?;
        self.seed_default_layers(&id)?;
        Ok(FinalizedProject { project, dir, screen_path })
    }

    /// Finalize step of the native pipeline (ARCH §5): move the finished
    /// `final.mp4`/`cursor.json` into a project dir as `screen.mp4` /
    /// `cursor.json`, write `meta.json` + `project.json`.
    ///
    /// Crash safety (CODEX R4 HIGH-3): a FRESH project is built in a hidden
    /// `.incoming` staging dir and renamed into `<id>/` only after every
    /// artifact + manifest is durably written — the dir can never appear
    /// with `screen.mp4` but no `project.json`. An existing manifest takes
    /// the merge path instead: the whole load→move→write runs under
    /// `manifest_write` so `attach_camera`/`update_project` can't interleave.
    pub fn finalize_native(&self, input: &NativeFinalize<'_>) -> Result<FinalizedProject> {
        let id = match &input.id {
            Some(id) => {
                Self::validate_id(id)?;
                id.clone()
            }
            None => {
                let mut id = format!("rec_{}", input.started_at_ms);
                let mut n = 1u32;
                while self.project_dir(&id)?.exists() {
                    id = format!("rec_{}_{}", input.started_at_ms, n);
                    n += 1;
                }
                id
            }
        };
        let dir = self.project_dir(&id)?;
        if dir.join("project.json").is_file() {
            // Merge into a visible project — serialize against other writers.
            let project = {
                let _guard = self.manifest_write.lock().unwrap_or_else(|e| e.into_inner());
                self.finalize_into(&dir, &id, input)?
            };
            // Seed after the manifest lock drops — seed_default_layers
            // takes the same mutex (non-reentrant). Best-effort: a layers
            // hiccup must not fail recording finalize.
            let _ = self.seed_default_layers(&id);
            return Ok(FinalizedProject {
                project,
                screen_path: dir.join("screen.mp4"),
                dir,
            });
        }
        // Fresh project → staging dir → atomic publish by rename.
        let staging = self
            .projects_dir()
            .join(format!(".{id}.incoming-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&staging);
        std::fs::create_dir_all(&staging)
            .with_context(|| format!("create staging dir {}", staging.display()))?;
        match self.finalize_into(&staging, &id, input) {
            Ok(project) => {
                if dir.exists() {
                    // Lost a race (wrap_file/finalize landed meanwhile):
                    // merge into the now-existing dir rather than rename over.
                    // MED-X: staging already HOLDS the moved media — put it
                    // back at the source paths first, or finalize_into would
                    // look for files that no longer exist and staging's
                    // removal would destroy the only copy (data loss).
                    restore_staging_media(&staging, input);
                    let _ = std::fs::remove_dir_all(&staging);
                    let project = {
                        let _guard = self.manifest_write.lock().unwrap_or_else(|e| e.into_inner());
                        self.finalize_into(&dir, &id, input)?
                    };
                    let _ = self.seed_default_layers(&id);
                    return Ok(FinalizedProject {
                        project,
                        screen_path: dir.join("screen.mp4"),
                        dir,
                    });
                }
                std::fs::rename(&staging, &dir).with_context(|| {
                    format!("publish project dir {} → {}", staging.display(), dir.display())
                })?;
                let _ = self.seed_default_layers(&id);
                Ok(FinalizedProject {
                    project,
                    screen_path: dir.join("screen.mp4"),
                    dir,
                })
            }
            Err(e) => {
                // Best-effort restore so a staging failure doesn't eat the
                // finished video/cursor track along with the temp dir.
                restore_staging_media(&staging, input);
                let _ = std::fs::remove_dir_all(&staging);
                Err(e)
            }
        }
    }

    /// Materialize one project dir: move media in, write `meta.json` +
    /// `project.json` (merging into an existing manifest when present).
    /// `dir` must exist or be creatable; caller owns visibility/crash ordering.
    fn finalize_into(&self, dir: &Path, id: &str, input: &NativeFinalize<'_>) -> Result<Project> {
        std::fs::create_dir_all(dir)?;

        let screen_path = dir.join("screen.mp4");
        move_into(input.screen_src, &screen_path)?;

        let mut files = ProjectFiles {
            screen: Some("screen.mp4".into()),
            meta: Some("meta.json".into()),
            ..Default::default()
        };
        if let Some(cursor_src) = input.cursor_src {
            let dst = dir.join("cursor.json");
            move_into(cursor_src, &dst)?;
            files.cursor = Some("cursor.json".into());
        }
        if dir.join("annotations.json").is_file() {
            files.annotations = Some("annotations.json".into());
        }
        if dir.join("camera.mp4").is_file() {
            files.camera = Some("camera.mp4".into());
        }

        let (sys, mic) = audio_flags(input.audio_lanes);
        let meta = ProjectMeta {
            width: input.width,
            height: input.height,
            fps: input.fps,
            duration_seconds: input.duration_ms as f64 / 1000.0,
            frames_encoded: input.frames_encoded,
            frames_dropped: input.frames_dropped,
            scale_factor: input.scale_factor,
            camera_offset_ms: None,
            camera_file: None,
            camera_original_file: None,
            camera_normalized: false,
            audio: if sys || mic {
                Some(MetaAudio {
                    system: sys,
                    mic,
                    sample_rate: input.audio_lanes.first().map(|l| l.1).unwrap_or(0),
                    channels: input.audio_lanes.first().map(|l| l.2).unwrap_or(0),
                })
            } else {
                None
            },
            encoder: Some(MetaEncoder {
                name: input.encoder_label.to_string(),
                hw_fallback: if input.encoder_label.starts_with("libx264") {
                    None
                } else {
                    Some("libx264-veryfast".into())
                },
            }),
        };
        write_json(dir, "meta.json", &meta)?;

        let now = iso_utc(now_ms());
        let kind = source_kind(&input.spec);
        let manifest_path = dir.join("project.json");
        let project = if manifest_path.is_file() {
            // Merge: preserve title/editor_state/user timeline edits. The
            // caller holds `manifest_write` for the whole finalize.
            let mut p = Self::load_manifest(dir)?;
            p.source = ProjectSource {
                kind,
                source_id: input.spec.source_id.clone().or_else(|| input.spec.display.clone()),
                source_title: input.spec.display.clone(),
                crop: input.spec.area,
            };
            p.capture = capture_info(input);
            p.files = files;
            p.timeline = Timeline {
                duration_ms: input.duration_ms as i64,
                segments: if p.timeline.segments.is_empty() {
                    vec![TimelineSegment {
                        id: "seg1".into(),
                        start_ms: 0,
                        end_ms: input.duration_ms as i64,
                        enabled: true,
                    }]
                } else {
                    p.timeline.segments
                },
            };
            p.updated_at = now;
            write_json(dir, "project.json", &p)?;
            p
        } else {
            let project = Project {
                schema_version: PROJECT_SCHEMA_VERSION,
                id: id.to_string(),
                title: input
                    .title
                    .clone()
                    .unwrap_or_else(|| format!("Recording {}", ymd_hms(input.started_at_ms))),
                created_at: iso_utc(input.started_at_ms),
                updated_at: now,
                source: ProjectSource {
                    kind,
                    source_id: input.spec.source_id.clone().or_else(|| input.spec.display.clone()),
                    source_title: input.spec.display.clone(),
                    crop: input.spec.area,
                },
                capture: capture_info(input),
                files,
                timeline: Timeline {
                    duration_ms: input.duration_ms as i64,
                    segments: vec![TimelineSegment {
                        id: "seg1".into(),
                        start_ms: 0,
                        end_ms: input.duration_ms as i64,
                        enabled: true,
                    }],
                },
                editor_state: EditorState::default(),
            };
            write_json(dir, "project.json", &project)?;
            project
        };
        Ok(project)
    }
}

fn capture_info(input: &NativeFinalize<'_>) -> ProjectCapture {
    ProjectCapture {
        fps: input.fps,
        width: input.width,
        height: input.height,
        scale_factor: input.scale_factor,
        captured_system_audio: input.spec.system_audio,
        captured_microphone: input.spec.audio,
        captured_camera: false,
        tracks_cursor: input.cursor_src.is_some(),
    }
}

fn source_kind(spec: &RecordingSpec) -> String {
    let id = spec.source_id.as_deref().unwrap_or("");
    if id.starts_with("window:") {
        "window".into()
    } else if id.starts_with("device:") {
        "device".into()
    } else if spec.area.is_some() {
        "area".into()
    } else {
        "display".into()
    }
}

fn audio_flags(lanes: &[(bool, u32, u16)]) -> (bool, bool) {
    let mut sys = false;
    let mut mic = false;
    for (is_mic, _, _) in lanes {
        if *is_mic { mic = true } else { sys = true }
    }
    (sys, mic)
}

// ---------------------------------------------------------------------------
// Atomic writes + migration seam
// ---------------------------------------------------------------------------

/// Atomic file write: `<name>.tmp.<pid>` in the same dir → write → fsync →
/// rename → dir fsync (best effort; Windows dir fsync is a no-op anyway).
fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
    let tmp = path.with_file_name(format!(".{name}.tmp.{}", std::process::id()));
    {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    if let Some(dir) = path.parent() {
        if let Ok(d) = std::fs::File::open(dir) {
            let _ = d.sync_all();
        }
    }
    Ok(())
}

fn write_json<T: Serialize>(dir: &Path, name: &str, value: &T) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value)?;
    atomic_write(&dir.join(name), &bytes).with_context(|| format!("atomic write {name}"))
}

/// Move media that `finalize_into` already relocated into `staging` back to
/// the `NativeFinalize` source paths, so a retry/merge can find them again.
/// Best-effort: missing pieces are skipped (e.g. cursor track was absent).
fn restore_staging_media(staging: &Path, input: &NativeFinalize<'_>) {
    let _ = move_into(&staging.join("screen.mp4"), input.screen_src);
    if let Some(c) = input.cursor_src {
        let _ = move_into(&staging.join("cursor.json"), c);
    }
}

/// Move `src` to `dst` (rename; copy+remove fallback across volumes).
fn move_into(src: &Path, dst: &Path) -> Result<()> {
    if src == dst {
        return Ok(());
    }
    match std::fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(_) => {
            std::fs::copy(src, dst).with_context(|| format!("copy {} → {}", src.display(), dst.display()))?;
            let _ = std::fs::remove_file(src);
            Ok(())
        }
    }
}

/// Hardlink `src` into the project dir; copy fallback (different volume / FS
/// without hardlinks).
fn link_or_copy(src: &Path, dst: &Path) -> std::io::Result<()> {
    match std::fs::hard_link(src, dst) {
        Ok(()) => Ok(()),
        Err(_) => {
            std::fs::copy(src, dst)?;
            Ok(())
        }
    }
}

/// Migration seam (ARCH §2.4): missing/0 → v1 defaults via serde; >current →
/// hard error; the bumped `schemaVersion` is written back on next save.
fn migrate_manifest(value: &mut serde_json::Value) -> Result<()> {
    let v = value.get("schemaVersion").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
    match v {
        0 => {
            // v0/legacy: sparse manifest — serde defaults fill the rest.
            value["schemaVersion"] = serde_json::json!(PROJECT_SCHEMA_VERSION);
        }
        1 => {}
        n if n > PROJECT_SCHEMA_VERSION => {
            bail!("unsupported project schemaVersion {n} (max {PROJECT_SCHEMA_VERSION})")
        }
        _ => {}
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Time helpers (no chrono dep): unix ms → ISO-8601 UTC + "YYYY-MM-DD HH:MM"
// ---------------------------------------------------------------------------

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Days-from-civil inverse (Howard Hinnant's algorithm).
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn iso_utc(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let (days, sod) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (y, mo, d) = civil_from_days(days);
    format!(
        "{y:04}-{mo:02}-{d:02}T{:02}:{:02}:{:02}Z",
        sod / 3600,
        (sod / 60) % 60,
        sod % 60
    )
}

pub(crate) fn ymd_hms(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let (days, sod) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (y, mo, d) = civil_from_days(days);
    format!("{y:04}-{mo:02}-{d:02} {:02}:{:02}", sod / 3600, (sod / 60) % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> (tempfile::TempDir, ProjectStore) {
        let dir = tempfile::tempdir().unwrap();
        let s = ProjectStore::new(dir.path().to_path_buf());
        (dir, s)
    }

    #[test]
    fn create_load_roundtrip_and_atomic_files() {
        let (_d, s) = store();
        let (id, dir) = s.create(Some("My Rec".into())).unwrap();
        assert!(dir.join("project.json").is_file());
        // No stray tmp files after atomic write.
        let tmp_left = std::fs::read_dir(&dir).unwrap()
            .filter_map(|e| e.ok())
            .any(|e| e.file_name().to_string_lossy().contains(".tmp."));
        assert!(!tmp_left);
        let p = s.load(&id).unwrap();
        assert_eq!(p.schema_version, PROJECT_SCHEMA_VERSION);
        assert_eq!(p.title, "My Rec");
        assert_eq!(p.id, id);
        assert!(p.created_at.ends_with('Z') && p.created_at.contains('T'));
        assert_eq!(p.editor_state.zoom, 1.0);
    }

    #[test]
    fn id_validation_blocks_traversal() {
        let (_d, s) = store();
        for bad in ["../x", "a/b", "a.b", "", "x y", "-"] {
            // "-" is actually valid charset; skip it.
            if bad == "-" { continue; }
            assert!(s.project_dir(bad).is_err(), "id {bad:?} must be rejected");
        }
        assert!(s.project_dir("rec_123-AB").is_ok());
    }

    #[test]
    fn update_project_preserves_user_fields() {
        let (_d, s) = store();
        let (id, _) = s.create(None).unwrap();
        s.update_project(&id, |p| {
            p.title = "User title".into();
            p.editor_state.playhead_ms = 4200;
        }).unwrap();
        // A second mutation touching only source keeps title/playhead.
        let p = s.update_project(&id, |p| p.source.kind = "window".into()).unwrap();
        assert_eq!(p.title, "User title");
        assert_eq!(p.editor_state.playhead_ms, 4200);
        assert_eq!(p.source.kind, "window");
        assert!(p.updated_at >= p.created_at);
    }

    #[test]
    fn attach_camera_indexes_manifest_and_meta() {
        let (_d, s) = store();
        let (id, dir) = s.create(None).unwrap();
        std::fs::write(dir.join("camera.mp4"), b"fake").unwrap();
        s.attach_camera(&id, "camera.mp4", Some("camera.webm"), true, Some(120))
            .unwrap();
        let p = s.load(&id).unwrap();
        assert_eq!(p.files.camera.as_deref(), Some("camera.mp4"));
        assert!(p.capture.captured_camera);
        let meta = s.load_meta(&id).unwrap();
        assert_eq!(meta.camera_offset_ms, Some(120));
        assert_eq!(meta.camera_file.as_deref(), Some("camera.mp4"));
        assert_eq!(meta.camera_original_file.as_deref(), Some("camera.webm"));
        assert!(meta.camera_normalized);
        // attach without offset keeps the previous value.
        s.attach_camera(&id, "camera.mp4", None, true, None).unwrap();
        assert_eq!(s.load_meta(&id).unwrap().camera_offset_ms, Some(120));
    }

    #[test]
    fn annotations_doc_roundtrip_and_legacy_conversion() {
        let (_d, s) = store();
        let (id, _) = s.create(None).unwrap();
        assert!(s.load_annotations(&id).unwrap().items.is_empty());
        let doc = AnnotationDocument {
            version: 1,
            items: vec![ProjectAnnotation {
                id: "a1".into(), kind: ProjectAnnotationKind::Box,
                start_ms: 100, end_ms: Some(900),
                x: 0.1, y: 0.2, w: 0.3, h: 0.1,
                text: String::new(), color: "#FF0000".into(),
                opacity: 0.8, stroke_px: 3, font_size_px: 0, filled: true,
            }],
        };
        s.save_annotations(&id, &doc).unwrap();
        let back = s.load_annotations(&id).unwrap();
        assert_eq!(back.items.len(), 1);
        assert_eq!(back.items[0].color, "#FF0000");

        // Legacy pixel → normalized → legacy roundtrip (1920x1080).
        let legacy = vec![Annotation {
            id: "l1".into(), kind: crate::annotations::AnnotationKind::Text,
            start_ms: 0, end_ms: None, text: "hi".into(),
            x: 960.0, y: 540.0, w: 0.0, h: 0.0,
            size: 48, color: "#00FF00".into(), filled: false,
        }];
        let doc2 = AnnotationDocument::from_legacy(&legacy, 1920, 1080);
        assert!((doc2.items[0].x - 0.5).abs() < 1e-9);
        assert!((doc2.items[0].y - 0.5).abs() < 1e-9);
        assert_eq!(doc2.items[0].font_size_px, 48);
        let back2 = doc2.to_legacy(1920, 1080);
        assert_eq!(back2[0].text, "hi");
        assert!((back2[0].x - 960.0).abs() < 1e-6);
    }

    #[test]
    fn migrate_rejects_future_schema() {
        let mut v = serde_json::json!({"schemaVersion": 99, "id": "x"});
        assert!(migrate_manifest(&mut v).is_err());
        let mut v0 = serde_json::json!({"id": "x", "title": "old"});
        migrate_manifest(&mut v0).unwrap();
        assert_eq!(v0["schemaVersion"], 1);
    }

    #[test]
    fn wrap_file_links_video_and_writes_manifest() {
        let (_d, s) = store();
        let src_dir = tempfile::tempdir().unwrap();
        let video = src_dir.path().join("holiday.mp4");
        std::fs::write(&video, b"fake-mp4-bytes").unwrap();
        let fin = s.wrap_file(&video, None).unwrap();
        assert!(fin.screen_path.is_file());
        assert_eq!(fin.project.files.screen.as_deref(), Some("screen.mp4"));
        assert_eq!(fin.project.title, "holiday");
        // Manifest reloads through the store.
        let loaded = s.load(&fin.project.id).unwrap();
        assert_eq!(loaded.id, fin.project.id);
        // Source file untouched (lazy wrapper, no migration).
        assert!(video.is_file());
    }

    #[test]
    fn finalize_native_builds_full_project() {
        let (_d, s) = store();
        let work = tempfile::tempdir().unwrap();
        let screen = work.path().join("final.mp4");
        std::fs::write(&screen, b"mp4").unwrap();
        let cursor = work.path().join("cursor.json");
        std::fs::write(&cursor, br#"{"version":1,"samples":[]}"#).unwrap();
        let spec = RecordingSpec {
            fps: 30, audio: true, system_audio: true, cursor_fx: true,
            source_id: Some("display:0".into()), ..Default::default()
        };
        let input = NativeFinalize {
            id: None, spec: &spec, screen_src: &screen, cursor_src: Some(&cursor),
            width: 1920, height: 1080, fps: 30, duration_ms: 5000,
            frames_encoded: 150, frames_dropped: 2, scale_factor: 2.0,
            encoder_label: "libx264-veryfast",
            audio_lanes: &[(false, 48000, 2), (true, 48000, 2)],
            started_at_ms: 1_700_000_000_000, title: None,
        };
        let fin = s.finalize_native(&input).unwrap();
        assert!(fin.screen_path.is_file());
        assert!(!screen.exists(), "screen_src moved into project dir");
        assert!(fin.dir.join("cursor.json").is_file());
        assert!(fin.dir.join("meta.json").is_file());
        let p = &fin.project;
        assert_eq!(p.schema_version, 1);
        assert_eq!(p.files.screen.as_deref(), Some("screen.mp4"));
        assert_eq!(p.files.cursor.as_deref(), Some("cursor.json"));
        assert_eq!(p.files.meta.as_deref(), Some("meta.json"));
        assert_eq!(p.capture.width, 1920);
        assert!(p.capture.captured_system_audio && p.capture.captured_microphone);
        assert!(p.capture.tracks_cursor);
        assert_eq!(p.timeline.segments.len(), 1);
        assert_eq!(p.timeline.duration_ms, 5000);
        // meta.json contents
        let meta: ProjectMeta = serde_json::from_slice(
            &std::fs::read(fin.dir.join("meta.json")).unwrap()).unwrap();
        assert_eq!(meta.frames_encoded, 150);
        assert_eq!(meta.frames_dropped, 2);
        let a = meta.audio.unwrap();
        assert!(a.system && a.mic && a.sample_rate == 48000);
        assert_eq!(meta.encoder.unwrap().name, "libx264-veryfast");
        // Reload through store → schema valid.
        let loaded = s.load(&p.id).unwrap();
        assert_eq!(loaded.id, p.id);
    }

    /// CODEX R4-VERIFY MED-X: after `finalize_into` moves media into the
    /// staging dir, a lost publish race must RETURN the files to their
    /// source paths before staging is deleted — otherwise the merge retry
    /// finds nothing and `remove_dir_all` destroys the only copy.
    #[test]
    fn restore_staging_media_returns_moved_files() {
        let tmp = tempfile::tempdir().unwrap();
        let staging = tmp.path().join(".rec_x.incoming-1");
        std::fs::create_dir_all(&staging).unwrap();
        let work = tmp.path().join("work");
        std::fs::create_dir_all(&work).unwrap();
        let screen = work.join("final.mp4");
        let cursor = work.join("cursor.json");
        std::fs::write(&screen, b"mp4-bytes").unwrap();
        std::fs::write(&cursor, b"{}").unwrap();
        // Simulate finalize_into having already moved both into staging.
        std::fs::rename(&screen, staging.join("screen.mp4")).unwrap();
        std::fs::rename(&cursor, staging.join("cursor.json")).unwrap();
        assert!(!screen.exists() && !cursor.exists());

        let spec = RecordingSpec::default();
        let input = NativeFinalize {
            id: None, spec: &spec, screen_src: &screen, cursor_src: Some(&cursor),
            width: 100, height: 100, fps: 30, duration_ms: 1000,
            frames_encoded: 30, frames_dropped: 0, scale_factor: 1.0,
            encoder_label: "libx264-veryfast", audio_lanes: &[],
            started_at_ms: 0, title: None,
        };
        restore_staging_media(&staging, &input);

        assert_eq!(std::fs::read(&screen).unwrap(), b"mp4-bytes");
        assert_eq!(std::fs::read(&cursor).unwrap(), b"{}");
        assert!(!staging.join("screen.mp4").exists());
        assert!(!staging.join("cursor.json").exists());
    }

    #[test]
    fn finalize_native_merges_existing_manifest() {
        let (_d, s) = store();
        let work = tempfile::tempdir().unwrap();
        let screen = work.path().join("final.mp4");
        std::fs::write(&screen, b"mp4").unwrap();
        let spec = RecordingSpec::default();
        // Pre-create the project dir with user edits (simulates editor touching
        // the manifest between stub creation and finalize), then finalize into it.
        let (id, _) = s.create(None).unwrap();
        let input = NativeFinalize {
            id: Some(id.clone()), spec: &spec, screen_src: &screen,
            cursor_src: None, width: 100, height: 100, fps: 30,
            duration_ms: 1000, frames_encoded: 30, frames_dropped: 0,
            scale_factor: 1.0, encoder_label: "h264_nvenc",
            audio_lanes: &[], started_at_ms: 1_700_000_000_000,
            title: Some("User Title".into()),
        };
        s.update_project(&id, |p| { p.title = "Edited".into(); p.editor_state.zoom = 2.0; }).unwrap();
        let fin = s.finalize_native(&input).unwrap();
        assert_eq!(fin.project.title, "Edited", "user title preserved on merge");
        assert_eq!(fin.project.editor_state.zoom, 2.0);
        assert_eq!(fin.project.capture.width, 100, "capture info refreshed");
        assert_eq!(fin.project.files.screen.as_deref(), Some("screen.mp4"));
    }
}
