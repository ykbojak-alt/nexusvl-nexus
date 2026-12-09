//! Screen-recording commands (experimental `recorderEnabled` feature).
//!
//! `recorder_start`/`stop` drive the in-process native pipeline when a capture
//! backend is compiled in (WGC on Windows); otherwise they fall back to the
//! JSON-lines sidecar protocol for recorders that support it (and the mock
//! backend in tests). The Capptivo GUI flow (launch/pick/import) was removed —
//! disk files reach the library via `library_import_file` instead.

use nexusvl_core::recorder::{self, ScreenRecording};
use nexusvl_core::tr;
use nexusvl_core::Core;
use nexusvl_recorder::annotations::{self, Annotation};
use nexusvl_recorder::{NativePipeline, Recorder, RecorderStatus, RecordingSpec, SCHEMA_VERSION};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{Manager, State};

use crate::recorder_native::NativeSlot;
use crate::{e, App, R};
use nexusvl_editor_engine::{
    contract::{build_render_document, load_project},
    export::ExportRequest,
    export::presets::find as find_preset,
};

/// The live recorder session (sidecar process), created lazily on the first `start`.
/// tokio::Mutex (not std): the guard must stay Send across the `.await` in start/stop.
pub struct RecorderSlot {
    pub(crate) rec: tokio::sync::Mutex<Option<Recorder>>,
    /// Held for the whole `recorder_start` (busy-check → session install is
    /// not atomic otherwise — a second start could pass both slot checks while
    /// the first is still inside `pipeline.start`, W-REC desktop review HIGH-1).
    /// Serializes starts across BOTH engines (sidecar + native).
    pub(crate) start_gate: tokio::sync::Mutex<()>,
}

impl Default for RecorderSlot {
    fn default() -> Self {
        RecorderSlot { rec: tokio::sync::Mutex::new(None), start_gate: tokio::sync::Mutex::new(()) }
    }
}

fn settings_bin(app: &App) -> String {
    app.core.settings().recorder_bin
}

fn enabled(app: &App) -> R<()> {
    if app.core.settings().recorder_enabled {
        Ok(())
    } else {
        Err(tr!("Screen recording is turned off in Settings"))
    }
}

/// `{"enabled":bool,"bin":path|null,"native":bool,"status":{...},"whisper":{...}}`
/// for the Record page. `native` = a compiled-in capture backend is available;
/// `status.state` is `"recording"` whichever engine (native or sidecar) is live.
///
/// When a native backend exists `recorder_start` always uses it, so the
/// sidecar binary's absence must not surface as `unavailable` — that state
/// only means "no Capptivo sidecar", which is irrelevant on native builds.
#[tauri::command]
pub async fn recorder_status(app: State<'_, App>, slot: State<'_, RecorderSlot>, nslot: State<'_, NativeSlot>) -> R<Value> {
    let s = app.core.settings();
    let rec = Recorder::from_setting(&s.recorder_bin);
    // A start in progress holds `start_gate` for the whole pipeline.start —
    // report it as recording so the UI doesn't offer a second start and
    // status doesn't lie "idle" mid-launch (W-REC desktop review MED-Z).
    let starting = slot.start_gate.try_lock().is_err();
    // A live native session reports the same wire shape as the sidecar's
    // RecorderStatus::Recording (tagged enum → {"state":"recording",...}).
    let native_at = if starting {
        None
    } else {
        nslot
            .session
            .try_lock()
            .ok()
            .and_then(|g| g.as_ref().map(|sess| (sess.started_at(), sess.replay_available())))
    };
    let native = crate::recorder_native::backend().is_some();
    let mut status = if starting {
        json!({"state": "recording"})
    } else {
        match native_at {
            Some((at, _)) => json!({"state": "recording", "started_at": at}),
            None => match slot.rec.try_lock() {
                Ok(g) => g.as_ref().map(|r| serde_json::to_value(r.status()).unwrap_or(Value::Null)),
                Err(_) => None,
            }
            .unwrap_or_else(|| serde_json::to_value(rec.status()).unwrap_or(Value::Null)),
        }
    };
    if native && status.get("state").and_then(Value::as_str) == Some("unavailable") {
        status = json!({"state": "idle"});
    }
    // M3: speech-to-text readiness — faster-whisper component + the configured model.
    let whisper = json!({
        "available": nexusvl_core::subtitle::whisper_available(&app.core.toolbox()).await,
        "model": s.whisper_model,
        "modelReady": app.core.whisper_model_ready(&s.whisper_model),
    });
    Ok(json!({
        "enabled": s.recorder_enabled,
        "native": native,
        "status": status,
        "whisper": whisper,
        // W-070.19: live native session has a healthy replay buffer → the
        // UI may offer "Save replay". False for sidecar/mock/idle.
        "replayAvailable": native_at.map(|(_, r)| r).unwrap_or(false),
    }))
}

/// Structured-error helpers for `recorder_start` (ARCH-wrecpermimpl §4):
/// the invoke rejection is a JSON object the UI can map to a recovery CTA.
fn start_err(code: &str, message: impl Into<String>) -> Value {
    serde_json::to_value(
        nexusvl_recorder::RecorderStartError::new(code, message)
            .platform(crate::recorder_native::platform_name()),
    )
    .unwrap_or(Value::Null)
}

fn start_err_busy() -> Value {
    start_err("busy", "A recording is already in progress")
}

fn start_err_invalid(message: impl Into<String>) -> Value {
    start_err("invalid_spec", message)
}

/// Map a native-pipeline start failure onto the §4.2 table. Permission-ish
/// failures get `permission_denied` + `open_settings` recovery; the blamed
/// kind follows the spec (mic requested → microphone, else screen capture).
/// Everything else stays `internal` with the anyhow chain as `detail`.
fn classify_start_error(spec: &RecordingSpec, err: &anyhow::Error) -> Value {
    let msg = err.to_string();
    let low = format!("{err:#}").to_lowercase();
    if low.contains("already recording") {
        return start_err_busy();
    }
    let perm_hit = ["permission", "denied", "privacy", "access is denied", "not allowed"]
        .iter()
        .any(|k| low.contains(k));
    if perm_hit {
        let kind = if spec.audio {
            nexusvl_recorder::PermissionKind::Microphone
        } else {
            nexusvl_recorder::PermissionKind::ScreenCapture
        };
        let e = nexusvl_recorder::RecorderStartError::new(
            "permission_denied",
            "Capture is blocked by OS privacy settings",
        )
        .permission(kind, nexusvl_recorder::RecoveryAction::OpenSettings)
        .platform(crate::recorder_native::platform_name())
        .detail(format!("{err:#}"));
        return serde_json::to_value(e).unwrap_or(Value::Null);
    }
    serde_json::to_value(
        nexusvl_recorder::RecorderStartError::new("internal", msg)
            .platform(crate::recorder_native::platform_name())
            .detail(format!("{err:#}")),
    )
    .unwrap_or(Value::Null)
}

/// Start recording. `spec` may be omitted (backend defaults).
///
/// Engine selection (W-REC-R1-WIRE): when a native backend is compiled in and
/// supported (`native-recorder` feature → WGC on Windows), the in-process
/// pipeline records straight to MP4 — no sidecar process. Otherwise the call
/// falls through to the JSON-lines sidecar (Capptivo/future recorders/mock),
/// exactly as before. The two engines never record at once.
///
/// Errors are the structured [`RecorderStartError`] wire shape
/// (ARCH-wrecpermimpl §4): `{code, permission?, message, recovery?, platform?, detail?}`.
#[tauri::command]
pub async fn recorder_start(handle: tauri::AppHandle, slot: State<'_, RecorderSlot>, nslot: State<'_, NativeSlot>, spec: Option<RecordingSpec>) -> Result<(), Value> {
    start_inner(&handle, slot.inner(), nslot.inner(), spec).await
}

/// Start path shared by `recorder_start` and the OS-wide hotkey (W-070.19):
/// same busy gates, same spec validation, both engines.
pub(crate) async fn start_inner(handle: &tauri::AppHandle, slot: &RecorderSlot, nslot: &NativeSlot, spec: Option<RecordingSpec>) -> Result<(), Value> {
    let app_state = handle.state::<App>();
    let app = app_state.inner();
    if let Err(m) = enabled(app) {
        return Err(start_err("internal", m));
    }
    // One start at a time across both engines: the busy checks below and the
    // session install are not atomic, and `pipeline.start` is slow (WGC probe +
    // ffmpeg spawn). Holding this gate makes a concurrent second call observe
    // the finished first session and fail busy instead of double-recording.
    let _start_gate = slot.start_gate.lock().await;
    let spec = spec.unwrap_or_default();
    if let Some(backend) = crate::recorder_native::backend() {
        // A live recording — either engine — must not coexist with a new one.
        {
            let g = slot.rec.lock().await;
            if let Some(r) = g.as_ref() {
                if matches!(r.status(), RecorderStatus::Recording { .. }) {
                    return Err(start_err_busy());
                }
            }
        }
        {
            let g = nslot.session.lock().await;
            if g.is_some() {
                return Err(start_err_busy());
            }
        }
        if let Err(m) = validate_spec(&spec) {
            return Err(start_err_invalid(m));
        }
        // ffmpeg comes from the core toolbox so user overrides/bundled builds apply.
        let ffmpeg = match app.core.toolbox().path(nexusvl_core::tools::Tool::Ffmpeg) {
            Ok(p) => p,
            Err(err) => {
                return Err(serde_json::to_value(
                    nexusvl_recorder::RecorderStartError::new("internal", "ffmpeg is not available")
                        .platform(crate::recorder_native::platform_name())
                        .detail(err.to_string()),
                ).unwrap_or(Value::Null));
            }
        };
        let out_dir = app.core.paths.movies.join("Recordings");
        if let Err(err) = std::fs::create_dir_all(&out_dir) {
            return Err(start_err("internal", format!("cannot create recordings dir: {err}")));
        }
        // R4: native recordings materialize as projects/<id>/screen.mp4 with
        // manifest+meta; sidecar/imported files keep the flat layout.
        let pipeline = NativePipeline::new(backend, ffmpeg).with_project_store(&out_dir);
        let session = match pipeline.start(&spec, &out_dir).await {
            Ok(s) => s,
            Err(err) => return Err(classify_start_error(&spec, &err)),
        };
        *nslot.session.lock().await = Some(session);
        return Ok(());
    }
    let mut g = slot.rec.lock().await;
    if g.is_none() {
        *g = Some(Recorder::from_setting(&settings_bin(app)));
    }
    let rec = g.as_mut().unwrap();
    match rec.start(spec).await {
        Ok(()) => Ok(()),
        Err(err) => {
            let msg = err.to_string();
            if msg.contains("already recording") {
                Err(start_err_busy())
            } else {
                Err(start_err("internal", msg))
            }
        }
    }
}

/// Stop the recording (native session or sidecar — whichever is live) and
/// import the produced file into the library.
/// Best-effort import: the recording row is kept even when probing fails (e.g. a mock file).
#[tauri::command]
pub async fn recorder_stop(handle: tauri::AppHandle, slot: State<'_, RecorderSlot>, nslot: State<'_, NativeSlot>) -> R<Value> {
    stop_inner(&handle, slot.inner(), nslot.inner()).await
}

/// Stop path shared by `recorder_stop` and the OS-wide hotkey (W-070.19).
pub(crate) async fn stop_inner(handle: &tauri::AppHandle, slot: &RecorderSlot, nslot: &NativeSlot) -> R<Value> {
    let app_state = handle.state::<App>();
    let app = app_state.inner();
    // No `enabled()` gate: stopping a live session is cleanup and must work
    // even if the user turned the feature off mid-recording (W-REC review
    // MED-Z — otherwise the capture keeps running with no way to stop it).
    {
        let mut g = nslot.session.lock().await;
        if let Some(session) = g.take() {
            drop(g);
            let recording = session.stop().await.map_err(e)?;
            let (asset_id, import_error) = import_recording(app, &recording.path, &recording.id).await;
            return Ok(json!({
                "recording": recording,
                "assetId": asset_id,
                "importError": import_error,
            }));
        }
    }
    let recording = {
        let mut g = slot.rec.lock().await;
        let Some(rec) = g.as_mut() else {
            return Err(tr!("Nothing is recording"));
        };
        rec.stop().await.map_err(e)?
    };
    let (asset_id, import_error) = import_recording(app, &recording.path, &recording.id).await;
    Ok(json!({
        "recording": recording,
        "assetId": asset_id,
        "importError": import_error,
    }))
}

/// Latest preview frame while a native recording runs (W-070.9): the video
/// pump keeps a ~320px BGRA snapshot; we hand it to the UI as base64 for an
/// <img>/canvas. `None` when nothing is recording or no frame yet.
#[tauri::command]
pub fn recorder_preview_frame(nslot: State<'_, NativeSlot>) -> R<Option<Value>> {
    use base64::Engine;
    let g = nslot.session.try_lock().map_err(|_| tr!("Recorder is busy"))?;
    let Some(frame) = g.as_ref().and_then(|s| s.preview_frame()) else {
        return Ok(None);
    };
    if frame.bgra.is_empty() {
        return Ok(None);
    }
    Ok(Some(json!({
        "width": frame.width,
        "height": frame.height,
        "timestampMs": frame.timestamp_ms,
        "bgra": base64::engine::general_purpose::STANDARD.encode(&frame.bgra),
    })))
}

/// W-070.19 "Save replay": concat the rolling replay segments into a normal
/// project + library entry WITHOUT stopping the recording. `includeAudio`
/// mixes the live PCM lanes (system + mic) into the same window; `false`
/// keeps video only. Errors when the buffer is disabled or the shadow
/// encoder died.
#[tauri::command]
pub async fn recorder_replay_save(
    app: State<'_, App>,
    nslot: State<'_, NativeSlot>,
    include_audio: bool,
) -> R<Value> {
    // Clone the save context out and drop the session lock BEFORE the
    // ffmpeg concat — `&NativeSession` can't be held across `.await`
    // (not Sync) and a long concat shouldn't block recorder_stop anyway.
    let ctx = {
        let g = nslot.session.lock().await;
        let Some(session) = g.as_ref() else {
            return Err(tr!("Nothing is recording"));
        };
        session
            .replay_save_ctx()
            .ok_or_else(|| tr!("Replay buffer is not available"))?
    };
    let saved = ctx.save(include_audio).await.map_err(e)?;
    let (asset_id, import_error) = import_recording(&app, &saved.screen_path, &saved.project_id).await;
    Ok(json!({
        "projectId": saved.project_id,
        "dir": saved.dir,
        "assetId": asset_id,
        "importError": import_error,
        "durationMs": saved.duration_ms,
    }))
}

/// "Import recording…": pick a video file from disk and import it into the
/// library + recordings list. Generic file import — not Capptivo-specific —
/// and deliberately NOT gated by `recorder_enabled` (the Record page owns
/// the feature flag; importing your own files shouldn't depend on it).
/// Returns the new asset id, `null` when the picker is cancelled.
#[tauri::command]
pub async fn recorder_import_file(app: State<'_, App>, handle: tauri::AppHandle) -> R<Option<i64>> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    handle
        .dialog()
        .file()
        .set_title(tr!("Import recording…"))
        .add_filter(
            tr!("Video§file type in the video file picker"),
            &["mp4", "m4v", "mov", "webm", "mkv", "avi", "wmv", "flv"],
        )
        .pick_file(move |f| {
            let _ = tx.send(f);
        });
    let Some(f) = rx.await.map_err(e)? else { return Ok(None) };
    let path = f.into_path().map_err(e)?;
    if !path.is_file() {
        return Err(tr!("The file is no longer there: {path}", path = path.display()));
    }
    let probe = nexusvl_core::ffmpeg::probe(&app.core.toolbox(), &path).await.map_err(e)?;
    if probe.kind != "video" {
        return Err(tr!("Only video files can be imported as recordings"));
    }
    import_and_remember(&app.core, &path).await.map_err(e).map(Some)
}

/// Shared tail of `recorder_import_file`: probe + library insert + recording
/// row. Returns the new asset id.
async fn import_and_remember(core: &Core, p: &std::path::Path) -> anyhow::Result<i64> {
    let title = project_title(p).or_else(|| p.file_stem().map(|s| s.to_string_lossy().to_string()));
    let id = core.import_file(p, None, title.clone()).await?;
    // Fill in the recording row with whatever the probe found (duration/size come from the asset).
    if let Ok(Some(a)) = core.lib.get(id) {
        let (has_camera, thumbnail) = project_derived(p);
        let _ = recorder::remember_recording(
            &core.lib,
            &ScreenRecording {
                id: 0,
                path: p.to_path_buf(),
                asset_id: Some(id),
                title: title.unwrap_or_else(|| a.title.clone()),
                started_at: nexusvl_core::util::now_ms(),
                duration_ms: (a.duration.unwrap_or(0.0) * 1000.0) as i64,
                bytes: a.bytes as i64,
                has_subtitles: recorder::has_subtitles(p),
                has_camera,
                thumbnail,
                project_id: None,
            },
        );
    }
    Ok(id)
}

/// Recent recordings (newest first) for the Record page.
#[tauri::command]
pub async fn recorder_list(app: State<'_, App>) -> R<Vec<ScreenRecording>> {
    enabled(&app)?;
    let core = app.core.clone();
    // Per-row project_index does manifest/meta fs reads (≤50 rows) — off
    // the main thread like every other fs-touching command (W-070.21).
    tauri::async_runtime::spawn_blocking(move || {
        recorder::list_recordings(&core.lib, 50).map_err(e)
    })
    .await
    .map_err(|err| err.to_string())?
}

/// Read `project.json` for the editor shell (W-ED). Read-only; available even
/// when `recorder_enabled` is off — projects are library data, not capture.
#[tauri::command]
pub fn recorder_project_get(app: State<'_, App>, project_id: String) -> R<Value> {
    read_project_json(&app, &project_id, "project.json")
}

/// Read `meta.json` (capture stats) for the editor shell.
#[tauri::command]
pub fn recorder_project_meta_get(app: State<'_, App>, project_id: String) -> R<Value> {
    read_project_json(&app, &project_id, "meta.json")
}

/// Return the library asset id linked to this project's `screen.mp4`, if any.
#[tauri::command]
pub fn recorder_project_asset_id(app: State<'_, App>, project_id: String) -> R<Option<i64>> {
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
    let dir = store.project_dir(&project_id).map_err(e)?;
    let screen = dir.join("screen.mp4");
    recorder::asset_id_for_path(&app.core.lib, &screen).map_err(e)
}

/// Create an editor project from a library media asset (W-070.9): the file is
/// hardlinked into `projects/<id>/screen.mp4` (copy fallback across volumes)
/// so the project owns its media without touching the library's path.
/// `wrap_file` writes a minimal manifest; we then patch timeline duration,
/// capture stats and meta from an ffprobe pass so the editor opens with a
/// real ruler instead of zeros. Returns `{projectId, dir}`.
#[tauri::command]
pub async fn editor_project_from_asset(app: State<'_, App>, asset_id: i64) -> R<Value> {
    let asset = app
        .core
        .lib
        .get(asset_id)
        .map_err(e)?
        .ok_or_else(|| tr!("Item not found"))?;
    if !matches!(asset.kind.as_str(), "video" | "audio") {
        return Err(tr!("Only video and audio items can be opened in the editor"));
    }
    let src = asset.path.clone();
    if !src.is_file() {
        return Err(tr!("The file is no longer there: {path}", path = src.display()));
    }
    let probe = nexusvl_core::ffmpeg::probe(&app.core.toolbox(), &src).await.map_err(e)?;
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
    let fin = store.wrap_file(&src, Some(asset.title.clone())).map_err(e)?;
    let id = fin.project.id.clone();

    let dur_ms = (probe.duration.or(asset.duration).unwrap_or(0.0) * 1000.0).round() as i64;
    let w = probe.width.or(asset.width).unwrap_or(0);
    let h = probe.height.or(asset.height).unwrap_or(0);
    let fps = probe.fps.map(|f| f.round().max(1.0) as u32).unwrap_or(0);
    store
        .update_project(&id, |p| {
            p.source.kind = "library".into();
            p.source.source_id = Some(format!("asset:{asset_id}"));
            p.source.source_title = Some(asset.title.clone());
            p.capture.fps = fps;
            p.capture.width = w;
            p.capture.height = h;
            if dur_ms > 0 {
                p.timeline.duration_ms = dur_ms;
                if p.timeline.segments.is_empty() {
                    p.timeline.segments.push(nexusvl_recorder::project::TimelineSegment {
                        id: "seg1".into(),
                        start_ms: 0,
                        end_ms: dur_ms,
                        enabled: true,
                    });
                }
            }
        })
        .map_err(e)?;
    let mut meta = store.load_meta(&id).map_err(e)?;
    meta.duration_seconds = dur_ms as f64 / 1000.0;
    meta.width = w;
    meta.height = h;
    meta.fps = fps;
    store.save_meta(&id, &meta).map_err(e)?;
    Ok(json!({"projectId": id, "dir": fin.dir.display().to_string()}))
}

/// Read annotations.json for a recording project (returns normalized annotations).
#[tauri::command]
pub async fn recorder_project_annotations_get(app: State<'_, App>, project_id: String) -> R<Value> {
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
    let doc = store.load_annotations(&project_id).map_err(e)?;
    let items: Vec<serde_json::Value> = doc
        .items
        .iter()
        .map(|a| {
            serde_json::json!({
                "id": a.id,
                "kind": match a.kind {
                    nexusvl_recorder::project::ProjectAnnotationKind::Text => "text",
                    nexusvl_recorder::project::ProjectAnnotationKind::Box => "box",
                    _ => "box",
                },
                "start_ms": a.start_ms,
                "end_ms": a.end_ms,
                "x": a.x,
                "y": a.y,
                "w": a.w,
                "h": a.h,
                "text": a.text,
                "color": a.color,
                "opacity": a.opacity,
                "stroke_px": a.stroke_px,
                "font_size_px": a.font_size_px,
                "filled": a.filled,
            })
        })
        .collect();
    Ok(json!({"items": items, "version": doc.version, "project_id": project_id}))
}

/// Save annotations.json for a recording project.
#[tauri::command]
pub async fn recorder_project_annotations_save(
    app: State<'_, App>,
    project_id: String,
    items: Vec<serde_json::Value>,
) -> R<PathBuf> {
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
    // Build normalized AnnotationDocument from the incoming items
    let doc_items: Vec<nexusvl_recorder::project::ProjectAnnotation> = items
        .iter()
        .filter_map(|v| {
            let kind = v.get("kind")?.as_str()?;
            let project_kind = match kind {
                "text" => nexusvl_recorder::project::ProjectAnnotationKind::Text,
                "box" => nexusvl_recorder::project::ProjectAnnotationKind::Box,
                _ => nexusvl_recorder::project::ProjectAnnotationKind::Box,
            };
            Some(nexusvl_recorder::project::ProjectAnnotation {
                id: v.get("id")?.as_str()?.to_string(),
                kind: project_kind,
                start_ms: v.get("start_ms")?.as_i64().unwrap_or(0),
                end_ms: v.get("end_ms")?.as_i64(),
                text: v.get("text")?.as_str()?.to_string(),
                x: v.get("x")?.as_f64().unwrap_or(0.0),
                y: v.get("y")?.as_f64().unwrap_or(0.0),
                w: v.get("w")?.as_f64().unwrap_or(0.0),
                h: v.get("h")?.as_f64().unwrap_or(0.0),
                color: v.get("color")?.as_str().unwrap_or("#FFD400").to_string(),
                opacity: v.get("opacity")?.as_f64().unwrap_or(1.0),
                stroke_px: v.get("stroke_px")?.as_u64().unwrap_or(0) as u32,
                font_size_px: v.get("font_size_px")?.as_u64().unwrap_or(0) as u32,
                filled: v.get("filled")?.as_bool().unwrap_or(false),
            })
        })
        .collect();
    let doc = nexusvl_recorder::project::AnnotationDocument { version: 1, items: doc_items };
    let ann_path = store.save_annotations(&project_id, &doc).map_err(e)?;
    Ok(ann_path)
}

// ---------------------------------------------------------------------------
// v2 media layers (0.7.0 multi-track): layers.json artifact + media imports
// ---------------------------------------------------------------------------

/// Read `layers.json` for a recording project. Returns the raw document
/// (`{"version":1,"layers":[…]}`) or `{"version":1,"layers":[]}` when absent.
#[tauri::command]
pub fn recorder_project_layers_get(app: State<'_, App>, project_id: String) -> R<Value> {
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
    match store.load_layers(&project_id).map_err(e)? {
        Some(v) => Ok(v),
        None => Ok(json!({"version": 1, "layers": []})),
    }
}

/// Save `layers.json` for a recording project. The payload is validated
/// against the engine's `TrackLayer` schema before writing — a malformed
/// document never reaches disk (the engine would only warn-and-disable on
/// load anyway, but rejecting early keeps the UI honest).
#[tauri::command]
/// Structural validation of a layers array — the same gate `layers_save`
/// applies, factored out so template apply can enforce it too. Serde enforces
/// the wire shape; the loop mirrors RenderDocument::validate's clip rules so a
/// bad clip fails at save/apply time, not at export.
fn validate_layers_value(layers: &[Value]) -> Result<(), String> {
    let typed: Vec<nexusvl_editor_engine::TrackLayer> =
        serde_json::from_value(Value::Array(layers.to_vec()))
            .map_err(|e| tr!("Invalid layers document: {e}", e = e.to_string()))?;
    for layer in &typed {
        if layer.id.is_empty() {
            return Err(tr!("Layer is missing an id"));
        }
        let text_lane =
            layer.render_kind() == nexusvl_editor_engine::LayerKind::Text;
        for clip in &layer.clips {
            if clip.id.is_empty() {
                return Err(tr!("Clip is missing an id"));
            }
            // Untyped lanes (W-073-P2a): a clip is a text clip when it
            // carries an inline payload (any lane) or sits on a
            // `kind:"text"` lane — payload instead of a file.
            let is_text_clip = text_lane || clip.text.is_some();
            if is_text_clip {
                if clip
                    .text
                    .as_ref()
                    .map(|t| t.text.trim().is_empty())
                    .unwrap_or(true)
                {
                    return Err(tr!("Text clip is missing its text"));
                }
            } else if clip.source.file.is_empty() {
                return Err(tr!("Clip is missing an id or media file"));
            }
            if !clip.source.file.is_empty()
                && !nexusvl_editor_engine::is_safe_project_rel(&clip.source.file)
            {
                return Err(tr!("Clip media file must be a path inside the project"));
            }
            if clip.src_in_ms < 0 {
                return Err(tr!("Clip start must not be negative"));
            }
            if clip.src_out_ms <= clip.src_in_ms {
                return Err(tr!("Clip end must be after its start"));
            }
            if clip.speed <= 0.0 {
                return Err(tr!("Clip speed must be positive"));
            }
        }
    }
    Ok(())
}

/// Validate a whole layers doc (v2 sequences each + the top-level mirror) —
/// used by template apply, which replaces the entire document.
fn validate_layers_doc(doc: &Value) -> Result<(), String> {
    if let Some(seqs) = doc.get("sequences").and_then(Value::as_array) {
        for seq in seqs {
            let layers = seq
                .get("layers")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            validate_layers_value(&layers)?;
        }
    }
    let top = doc
        .get("layers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    validate_layers_value(&top)
}

pub fn recorder_project_layers_save(
    app: State<'_, App>,
    project_id: String,
    layers: Vec<serde_json::Value>,
    markers: Option<Vec<serde_json::Value>>,
    text_clip_styles: Option<serde_json::Value>,
) -> R<()> {
    // Structural validation via the engine type — shared with template apply.
    validate_layers_value(&layers)?;
    // Timeline markers → chapters: same wire validation as clips.
    if let Some(markers) = &markers {
        let typed: Vec<nexusvl_editor_engine::TrackMarker> =
            serde_json::from_value(Value::Array(markers.clone()))
                .map_err(|e| tr!("Invalid markers document: {e}", e = e.to_string()))?;
        for m in &typed {
            if m.id.is_empty() {
                return Err(tr!("Marker is missing an id"));
            }
            if m.at_ms < 0 {
                return Err(tr!("Marker position must not be negative"));
            }
        }
    }
    // textClipStyles: name → CaptionStyle. Validated against the engine
    // type so a malformed style never reaches disk; capped to keep the
    // document bounded.
    if let Some(v) = &text_clip_styles {
        let styles: std::collections::BTreeMap<String, nexusvl_editor_engine::captions::CaptionStyle> =
            serde_json::from_value(v.clone())
                .map_err(|e| tr!("Invalid text clip styles: {e}", e = e.to_string()))?;
        if styles.len() > 64 {
            return Err(tr!("Too many text clip styles (max 64)"));
        }
    }
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
    // Serialized read-modify-write: aux keys (textClipStyles/markers) are
    // preserved from the FRESH doc under the shared lock, so a concurrent
    // writer can't be clobbered by a stale snapshot.
    store
        .update_layers(&project_id, |doc| {
            let mut out = json!({"version": 1, "layers": layers});
            // W-073-P2a: layers_save edits the ACTIVE sequence — preserve
            // the multi-sequence document so other sequences and the
            // active index survive; save_layers syncs `layers`/`markers`
            // into sequences[activeSequence].
            if let Some(v) = doc.get("sequences") {
                out["sequences"] = v.clone();
            }
            if let Some(v) = doc.get("activeSequence") {
                out["activeSequence"] = v.clone();
            }
            if text_clip_styles.is_none() {
                if let Some(v) = doc.get("textClipStyles") {
                    out["textClipStyles"] = v.clone();
                }
            }
            if markers.is_none() {
                if let Some(v) = doc.get("markers") {
                    out["markers"] = v.clone();
                }
            }
            if let Some(markers) = markers {
                out["markers"] = Value::Array(markers);
            }
            if let Some(v) = text_clip_styles {
                out["textClipStyles"] = v;
            }
            *doc = out;
            Ok(())
        })
        .map_err(e)
}

// ---------- Sequences (W-073-P2e, Concat timeline tabs) ----------
//
// layers.json v2 keeps `sequences[]` canonical with `layers`/`markers`
// mirroring the ACTIVE one (layers_doc.rs). These commands mutate the
// sequence list itself; `layers_save` keeps editing whichever sequence
// is active.

fn seq_list(doc: &Value) -> Vec<Value> {
    doc.get("sequences")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn seq_active(doc: &Value) -> usize {
    doc.get("activeSequence")
        .and_then(Value::as_u64)
        .map(|a| a as usize)
        .unwrap_or(0)
}

/// Point the top-level mirror at `sequences[i]` so the next
/// `prepare_for_save` writes it back consistently (mirror ↔ canonical).
fn mirror_sequence(doc: &mut Value, i: usize) {
    if let Some(seq) = seq_list(doc).get(i) {
        doc["layers"] = seq.get("layers").cloned().unwrap_or_else(|| json!([]));
        doc["markers"] = seq.get("markers").cloned().unwrap_or_else(|| json!([]));
    }
    doc["activeSequence"] = json!(i);
}

fn fresh_seq_id(doc: &Value) -> String {
    let taken: std::collections::HashSet<String> = seq_list(doc)
        .iter()
        .filter_map(|s| s.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    for n in 1.. {
        let id = format!("seq_{n}");
        if !taken.contains(&id) {
            return id;
        }
    }
    unreachable!()
}

fn seq_name_taken(doc: &Value, name: &str) -> bool {
    seq_list(doc)
        .iter()
        .any(|s| s.get("name").and_then(Value::as_str) == Some(name))
}

/// Switch the active sequence; the top-level `layers`/`markers` mirror
/// follows so `layers_get`/`layers_save` keep working unchanged.
#[tauri::command]
pub fn recorder_project_sequence_select(
    app: State<'_, App>,
    project_id: String,
    index: usize,
) -> R<()> {
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
    store
        .update_layers(&project_id, |doc| {
            let n = seq_list(doc).len();
            if index >= n {
                return Err(format!("sequence index {index} out of range ({n})"));
            }
            mirror_sequence(doc, index);
            Ok(())
        })
        .map_err(e)
}

/// Append a new empty sequence and make it active.
#[tauri::command]
pub fn recorder_project_sequence_add(app: State<'_, App>, project_id: String) -> R<usize> {
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
    store
        .update_layers(&project_id, |doc| {
            let mut seqs = seq_list(doc);
            let n = seqs.len() + 1;
            let mut name = format!("Sequence {n}");
            let mut k = 2;
            while seq_name_taken(doc, &name) {
                name = format!("Sequence {n} ({k})");
                k += 1;
            }
            seqs.push(json!({
                "id": fresh_seq_id(doc),
                "name": name,
                "layers": [],
                "markers": [],
            }));
            let idx = seqs.len() - 1;
            doc["sequences"] = Value::Array(seqs);
            mirror_sequence(doc, idx);
            Ok(idx)
        })
        .map_err(e)
}

/// Deep-copy a sequence (new id, "name copy"), append, activate.
#[tauri::command]
pub fn recorder_project_sequence_duplicate(
    app: State<'_, App>,
    project_id: String,
    index: usize,
) -> R<usize> {
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
    store
        .update_layers(&project_id, |doc| {
            let mut seqs = seq_list(doc);
            let src = seqs
                .get(index)
                .cloned()
                .ok_or_else(|| format!("sequence index {index} out of range"))?;
            let mut copy = src.clone();
            copy["id"] = json!(fresh_seq_id(doc));
            let base = src
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("Sequence")
                .to_string();
            let mut name = format!("{base} copy");
            let mut k = 2;
            while seq_name_taken(doc, &name) {
                name = format!("{base} copy {k}");
                k += 1;
            }
            copy["name"] = json!(name);
            seqs.push(copy);
            let idx = seqs.len() - 1;
            doc["sequences"] = Value::Array(seqs);
            mirror_sequence(doc, idx);
            Ok(idx)
        })
        .map_err(e)
}

/// Remove a sequence (never the last one); the neighbour becomes active.
#[tauri::command]
pub fn recorder_project_sequence_delete(
    app: State<'_, App>,
    project_id: String,
    index: usize,
) -> R<()> {
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
    store
        .update_layers(&project_id, |doc| {
            let mut seqs = seq_list(doc);
            if seqs.len() <= 1 {
                return Err("cannot delete the last sequence".to_string());
            }
            if index >= seqs.len() {
                return Err(format!("sequence index {index} out of range"));
            }
            seqs.remove(index);
            doc["sequences"] = Value::Array(seqs);
            let was_active = seq_active(doc);
            let next_active = if was_active == index {
                index.min(seq_list(doc).len() - 1)
            } else if was_active > index {
                was_active - 1
            } else {
                was_active
            };
            mirror_sequence(doc, next_active);
            Ok(())
        })
        .map_err(e)
}

/// Rename a sequence.
#[tauri::command]
pub fn recorder_project_sequence_rename(
    app: State<'_, App>,
    project_id: String,
    index: usize,
    name: String,
) -> R<()> {
    let name = name.trim().to_string();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(tr!("Sequence name must be 1–80 characters"));
    }
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
    store
        .update_layers(&project_id, |doc| {
            let mut seqs = seq_list(doc);
            let seq = seqs
                .get_mut(index)
                .ok_or_else(|| format!("sequence index {index} out of range"))?;
            seq["name"] = json!(name);
            doc["sequences"] = Value::Array(seqs);
            Ok(())
        })
        .map_err(e)
}

// ---------- Project templates (W-073-P7c, Concat media-bin Templates tab) ----------
//
// A template is a snapshot of `layers.json` plus hardlinked copies of every
// media file its clips reference, stored under `<Recordings>/_templates/`.
// Applying writes the doc into the target project and links the media back
// at the same project-relative paths, so clips keep working.

fn templates_root(recordings_root: &Path) -> PathBuf {
    recordings_root.join("_templates")
}

fn tpl_dir(root: &Path, id: &str) -> PathBuf {
    root.join(id)
}

fn tpl_meta(dir: &Path) -> PathBuf {
    dir.join("template.json")
}

fn tpl_layers(dir: &Path) -> PathBuf {
    dir.join("layers.json")
}

fn tpl_media(dir: &Path) -> PathBuf {
    dir.join("media")
}

/// Every distinct `source.file` referenced by clips in a layers doc —
/// walks `sequences[]` (v2 canonical) and the top-level `layers` mirror.
fn doc_media_files(doc: &Value, out: &mut std::collections::BTreeSet<String>) {
    let mut collect = |layers: &Value| {
        if let Some(arr) = layers.as_array() {
            for layer in arr {
                if let Some(clips) = layer.get("clips").and_then(Value::as_array) {
                    for clip in clips {
                        if let Some(f) = clip
                            .get("source")
                            .and_then(|s| s.get("file"))
                            .and_then(Value::as_str)
                        {
                            if !f.is_empty() {
                                out.insert(f.to_string());
                            }
                        }
                    }
                }
            }
        }
    };
    if let Some(seqs) = doc.get("sequences").and_then(Value::as_array) {
        for seq in seqs {
            collect(seq.get("layers").unwrap_or(&Value::Null));
        }
    }
    collect(doc.get("layers").unwrap_or(&Value::Null));
}

fn doc_clip_count(doc: &Value) -> usize {
    let mut n = 0usize;
    let mut count = |layers: &Value| {
        if let Some(arr) = layers.as_array() {
            for layer in arr {
                n += layer
                    .get("clips")
                    .and_then(Value::as_array)
                    .map(|c| c.len())
                    .unwrap_or(0);
            }
        }
    };
    if let Some(seqs) = doc.get("sequences").and_then(Value::as_array) {
        for seq in seqs {
            count(seq.get("layers").unwrap_or(&Value::Null));
        }
    } else {
        count(doc.get("layers").unwrap_or(&Value::Null));
    }
    n
}

/// Link (hardlink, copy fallback) `src` → `dst`, creating parents.
fn link_media(src: &Path, dst: &Path) -> std::io::Result<()> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if dst.exists() {
        return Ok(());
    }
    std::fs::hard_link(src, dst).or_else(|_| std::fs::copy(src, dst).map(|_| ()))
}

fn tpl_id_ok(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// List saved project templates, newest first.
#[tauri::command]
pub fn recorder_project_templates_list(app: State<'_, App>) -> R<Vec<Value>> {
    let recordings_root = app.core.paths.movies.join("Recordings");
    let root = templates_root(&recordings_root);
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&root) {
        for entry in rd.flatten() {
            let meta_path = tpl_meta(&entry.path());
            if let Ok(text) = std::fs::read_to_string(&meta_path) {
                if let Ok(v) = serde_json::from_str::<Value>(&text) {
                    out.push(json!({
                        "id": v.get("id").cloned().unwrap_or(Value::Null),
                        "name": v.get("name").cloned().unwrap_or(Value::Null),
                        "createdMs": v.get("createdMs").cloned().unwrap_or(Value::Null),
                        "clipCount": v.get("clipCount").cloned().unwrap_or(Value::Null),
                        "mediaFiles": v.get("mediaFiles").cloned().unwrap_or(Value::Null),
                    }));
                }
            }
        }
    }
    out.sort_by(|a, b| {
        let am = a.get("createdMs").and_then(Value::as_i64).unwrap_or(0);
        let bm = b.get("createdMs").and_then(Value::as_i64).unwrap_or(0);
        bm.cmp(&am)
    });
    Ok(out)
}

/// Save the project's current layers doc + referenced media as a template.
#[tauri::command]
pub fn recorder_project_template_save(
    app: State<'_, App>,
    project_id: String,
    name: String,
) -> R<Value> {
    let name = name.trim().to_string();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(tr!("Template name must be 1–80 characters"));
    }
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
    let doc = store
        .load_layers(&project_id)
        .map_err(e)?
        .ok_or_else(|| tr!("The project has no timeline yet"))?;
    let project_dir = store.project_dir(&project_id).map_err(e)?;

    let mut files = std::collections::BTreeSet::new();
    doc_media_files(&doc, &mut files);

    let root = templates_root(&recordings_root);
    std::fs::create_dir_all(&root)
        .map_err(|err| tr!("Cannot create templates folder: {err}", err = err.to_string()))?;
    let id = format!("tpl_{}", std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0));
    let dir = tpl_dir(&root, &id);
    std::fs::create_dir_all(&dir)
        .map_err(|err| tr!("Cannot create template: {err}", err = err.to_string()))?;

    // Snapshot the doc verbatim (v2 sequences shape included).
    let bytes = serde_json::to_vec_pretty(&doc)
        .map_err(|err| tr!("Cannot serialize template: {err}", err = err.to_string()))?;
    std::fs::write(tpl_layers(&dir), &bytes)
        .map_err(|err| tr!("Cannot write template: {err}", err = err.to_string()))?;

    // Hardlink each referenced media file into the template's media mirror.
    let mut linked = 0usize;
    let mut missing = 0usize;
    for rel in &files {
        if !nexusvl_editor_engine::document::is_safe_project_rel(rel) {
            missing += 1;
            continue;
        }
        let src = project_dir.join(rel);
        let dst = tpl_media(&dir).join(rel);
        if src.is_file() && link_media(&src, &dst).is_ok() {
            linked += 1;
        } else {
            missing += 1;
        }
    }

    let meta = json!({
        "id": id,
        "name": name,
        "createdMs": std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0),
        "clipCount": doc_clip_count(&doc),
        "mediaFiles": files.len(),
        "sourceProject": project_id,
    });
    let meta_bytes = serde_json::to_vec_pretty(&meta)
        .map_err(|err| tr!("Cannot serialize template: {err}", err = err.to_string()))?;
    std::fs::write(tpl_meta(&dir), &meta_bytes)
        .map_err(|err| tr!("Cannot write template: {err}", err = err.to_string()))?;

    Ok(json!({
        "id": meta["id"],
        "name": meta["name"],
        "clipCount": meta["clipCount"],
        "mediaFiles": meta["mediaFiles"],
        "linked": linked,
        "missing": missing,
    }))
}

/// Apply a template to a project: replaces its layers doc and links the
/// template's media snapshot into the project at the same rel paths.
#[tauri::command]
pub fn recorder_project_template_apply(
    app: State<'_, App>,
    project_id: String,
    template_id: String,
) -> R<Value> {
    if !tpl_id_ok(&template_id) {
        return Err(tr!("Unknown template"));
    }
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
    let dir = tpl_dir(&templates_root(&recordings_root), &template_id);
    let doc: Value = serde_json::from_slice(
        &std::fs::read(tpl_layers(&dir))
            .map_err(|_| tr!("Unknown template"))?,
    )
    .map_err(|err| tr!("Template is not valid: {err}", err = err.to_string()))?;

    // Same structural gate as layers_save: a corrupted or hand-edited
    // template.json must not reach layers.json. Validate BEFORE touching the
    // project so a bad template leaves the timeline untouched.
    validate_layers_doc(&doc)?;

    let project_dir = store.project_dir(&project_id).map_err(e)?;
    let mut files = std::collections::BTreeSet::new();
    doc_media_files(&doc, &mut files);
    let mut linked = 0usize;
    let mut missing: Vec<String> = Vec::new();
    for rel in &files {
        if !nexusvl_editor_engine::document::is_safe_project_rel(rel) {
            missing.push(rel.clone());
            continue;
        }
        let dst = project_dir.join(rel);
        if dst.is_file() {
            linked += 1;
            continue;
        }
        let src = tpl_media(&dir).join(rel);
        if src.is_file() && link_media(&src, &dst).is_ok() {
            linked += 1;
        } else {
            missing.push(rel.clone());
        }
    }

    // Replace the document under the shared manifest_write lock (same
    // serialization every other layers writer uses), so a concurrent save
    // can't interleave with the replacement.
    let replace = doc.clone();
    store
        .update_layers(&project_id, |current| {
            *current = replace.clone();
            Ok(())
        })
        .map_err(e)?;
    Ok(json!({
        "applied": true,
        "clips": doc_clip_count(&doc),
        "mediaLinked": linked,
        "mediaMissing": missing,
    }))
}

/// Delete a saved template (layers doc + media mirror).
#[tauri::command]
pub fn recorder_project_template_delete(
    app: State<'_, App>,
    template_id: String,
) -> R<()> {
    if !tpl_id_ok(&template_id) {
        return Err(tr!("Unknown template"));
    }
    let recordings_root = app.core.paths.movies.join("Recordings");
    let dir = tpl_dir(&templates_root(&recordings_root), &template_id);
    if dir.is_dir() {
        std::fs::remove_dir_all(&dir)
            .map_err(|err| tr!("Cannot delete template: {err}", err = err.to_string()))?;
    }
    Ok(())
}

// ---------- SRT captions (W-073-P5a) ----------

/// Pick a `.srt` subtitle file — returns the absolute path or None.
#[tauri::command]
pub async fn recorder_project_srt_pick(
    handle: tauri::AppHandle,
) -> R<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    handle
        .dialog()
        .file()
        .set_title(tr!("Import SRT"))
        .add_filter(tr!("Subtitles"), &["srt"])
        .pick_file(move |f| {
            let _ = tx.send(f);
        });
    let Some(file) = rx.await.map_err(e)? else { return Ok(None) };
    Ok(file.into_path().ok().map(|p| p.display().to_string()))
}

/// Parse one SubRip timestamp `HH:MM:SS,mmm` (`,` or `.` ms separator).
fn srt_ts_ms(ts: &str) -> Option<i64> {
    let ts = ts.trim();
    let (hms, ms) = ts.split_once(|c| c == ',' || c == '.')?;
    let mut it = hms.split(':');
    let h: i64 = it.next()?.parse().ok()?;
    let m: i64 = it.next()?.parse().ok()?;
    let s: i64 = it.next()?.parse().ok()?;
    if it.next().is_some() {
        return None;
    }
    let frac = format!("{ms:0<3}"); // "5" → "500", "50" → "500"? no: pad-right to 3
    let ms_val: i64 = frac[..3].parse().ok()?;
    Some(((h * 60 + m) * 60 + s) * 1000 + ms_val)
}

/// Strip the small markup SubRip files carry (<i>,<b>,<u>,<font …>,
/// closing tags) and the common entities; `\h`/`\N` → space/newline.
fn srt_clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '<' => {
                // Skip until '>' — tags never nest meaningfully here.
                for c2 in chars.by_ref() {
                    if c2 == '>' {
                        break;
                    }
                }
            }
            '&' => {
                let mut ent = String::new();
                for c2 in chars.by_ref() {
                    if c2 == ';' || ent.len() > 8 {
                        break;
                    }
                    ent.push(c2);
                }
                out.push_str(match ent.as_str() {
                    "amp" => "&",
                    "lt" => "<",
                    "gt" => ">",
                    "nbsp" => " ",
                    "quot" => "\"",
                    "apos" | "#39" => "'",
                    _ => "",
                });
            }
            '\\' if chars.peek() == Some(&'N') => {
                chars.next();
                out.push('\n');
            }
            '\\' if chars.peek() == Some(&'h') => {
                chars.next();
                out.push(' ');
            }
            _ => out.push(c),
        }
    }
    out.trim().to_string()
}

/// Parse SubRip text → cues `[{startMs,endMs,text}]`. Tolerant: skips
/// blank blocks, missing indexes, NOTE blocks and malformed time lines.
fn parse_srt(content: &str) -> Vec<Value> {
    let mut cues = Vec::new();
    for block in content.replace("\r\n", "\n").replace('\r', "\n").split("\n\n") {
        let lines: Vec<&str> = block.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        if lines.is_empty()
            || lines[0]
                .get(..4)
                .map(|s| s.eq_ignore_ascii_case("note"))
                .unwrap_or(false)
        {
            continue;
        }
        // Find the time line — normally index-then-times, but be liberal.
        let ti = lines.iter().position(|l| l.contains("-->"));
        let Some(ti) = ti else { continue };
        let parts: Vec<&str> = lines[ti].splitn(2, "-->").collect();
        if parts.len() != 2 {
            continue;
        }
        let (Some(start), Some(end)) = (srt_ts_ms(parts[0]), srt_ts_ms(parts[1])) else {
            continue;
        };
        let text = srt_clean(&lines[ti + 1..].join("\n"));
        if text.is_empty() || end <= start {
            continue;
        }
        cues.push(json!({ "startMs": start, "endMs": end, "text": text }));
    }
    cues
}

/// Read + parse an `.srt` file into cues for the editor to turn into
/// text clips. Read happens here (no fs plugin in the webview).
#[tauri::command]
pub async fn recorder_project_srt_read(path: String) -> R<Vec<Value>> {
    let p = PathBuf::from(&path);
    if !p.is_file() {
        return Err(tr!("The file is no longer there: {path}", path = p.display()));
    }
    let raw = tokio::fs::read(&p).await.map_err(e)?;
    // UTF-8 with optional BOM; lossy fallback for latin-1-ish files.
    let text = String::from_utf8_lossy(&raw);
    let text = text.trim_start_matches('\u{feff}');
    Ok(parse_srt(text))
}

/// Save SRT text via a save dialog; returns the written path or None.
#[tauri::command]
pub async fn recorder_project_srt_save(
    handle: tauri::AppHandle,
    suggested_name: String,
    content: String,
) -> R<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    handle
        .dialog()
        .file()
        .set_title(tr!("Export SRT"))
        .set_file_name(if suggested_name.trim().is_empty() {
            "captions.srt".to_string()
        } else {
            suggested_name
        })
        .add_filter(tr!("Subtitles"), &["srt"])
        .save_file(move |f| {
            let _ = tx.send(f);
        });
    let Some(file) = rx.await.map_err(e)? else { return Ok(None) };
    let Some(path) = file.into_path().ok() else { return Ok(None) };
    tokio::fs::write(&path, content.as_bytes()).await.map_err(e)?;
    Ok(Some(path.display().to_string()))
}

const MEDIA_EXTS: &[&str] = &[
    "mp4", "m4v", "mov", "webm", "mkv", "avi", "mp3", "wav", "aac", "m4a", "flac", "ogg",
    "png", "jpg", "jpeg", "webp", "gif",
];

/// Broad media kind from a file extension — used to keep relinked media
/// compatible with the layer kind that references it.
fn media_kind_of(path: &std::path::Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "mp4" | "m4v" | "mov" | "webm" | "mkv" | "avi" => Some("video"),
        "mp3" | "wav" | "aac" | "m4a" | "flac" | "ogg" => Some("audio"),
        "png" | "jpg" | "jpeg" | "webp" | "gif" => Some("image"),
        _ => None,
    }
}

/// Link-or-copy a media file into `<project_dir>/media/` with a deduped
/// sanitized name; returns the project-relative `"media/<name>"` path.
/// Same-volume → hardlink (instant, no data movement); otherwise copy.
async fn import_media_into_project(dir: &std::path::Path, src: &PathBuf) -> R<String> {
    let ok_ext = src
        .extension()
        .and_then(|x| x.to_str())
        .map(|x| MEDIA_EXTS.contains(&x.to_ascii_lowercase().as_str()))
        .unwrap_or(false);
    if !ok_ext || !src.is_file() {
        return Err(tr!("Media source must be a video, audio or image file: {path}", path = src.display()));
    }
    let media_dir = dir.join("media");
    std::fs::create_dir_all(&media_dir).map_err(e)?;

    // Sanitize the file name (keep stem + ext, strip unsafe chars).
    let orig = src
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "media".into());
    let safe: String = orig
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' })
        .collect();
    let mut candidate = media_dir.join(&safe);
    if candidate.exists() {
        // Dedupe: "<stem>-2.<ext>", "<stem>-3.<ext>", …
        let stem = src.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "media".into());
        let ext = src.extension().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
        for n in 2..1000u32 {
            let name = if ext.is_empty() { format!("{stem}-{n}") } else { format!("{stem}-{n}.{ext}") };
            let p = media_dir.join(name);
            if !p.exists() {
                candidate = p;
                break;
            }
        }
    }
    // Same-volume hardlink first: instant, moves no data, and matches the
    // owner's "library = reference to the file" model — the project clip
    // shares the library inode instead of duplicating gigabytes (a full
    // copy of a large video used to stall the whole app, W-070.15).
    // Cross-volume / no-hardlink filesystems fall back to a real copy.
    // Hardlinking also avoids hydrating cloud placeholders (OneDrive
    // on-demand) — no data is read unless the render path needs it.
    if std::fs::hard_link(&src, &candidate).is_err() {
        tokio::fs::copy(&src, &candidate).await.map_err(e)?;
    }
    let rel = format!("media/{}", candidate.file_name().unwrap().to_string_lossy());
    Ok(rel)
}

/// Import a user-picked media file into a recording project for use as a
/// layer clip source. Links (hardlink, copy fallback) into
/// `<project_dir>/media/` with a deduped name and returns the
/// project-relative path (`"media/<name>"`).
#[tauri::command]
pub async fn recorder_project_media_import(
    app: State<'_, App>,
    project_id: String,
    path: String,
) -> R<String> {
    let src = PathBuf::from(&path);
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
    let dir = store.project_dir(&project_id).map_err(e)?;
    import_media_into_project(&dir, &src).await
}

/// Probe a project-relative media file (`media/<name>`) already inside the
/// project — used by the editor inspector to learn source dimensions for
/// crop defaults without a picker round-trip.
#[tauri::command]
pub async fn recorder_project_media_probe(
    app: State<'_, App>,
    project_id: String,
    rel_path: String,
) -> R<Value> {
    if !nexusvl_editor_engine::is_safe_project_rel(&rel_path) {
        return Err(tr!("Media file must be a path inside the project"));
    }
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
    let dir = store.project_dir(&project_id).map_err(e)?;
    let p = dir.join(&rel_path);
    if !p.is_file() {
        return Err(tr!("The file is no longer there: {path}", path = p.display()));
    }
    let info = nexusvl_core::ffmpeg::probe(&app.core.toolbox(), &p)
        .await
        .map_err(e)?;
    Ok(json!({
        "kind": info.kind,
        "durationMs": info.duration.map(|d| (d * 1000.0).round() as i64).unwrap_or(0),
        "width": info.width,
        "height": info.height,
    }))
}

/// Relink: replace every clip whose `source.file` equals `old_file` with a
/// freshly imported copy of the user-picked `path`. Used when imported
/// media moved/was deleted — the clip keeps its timing, only the source
/// path changes. Kind compatibility is enforced per layer (a video layer
/// can't take an audio file, etc.).
#[tauri::command]
pub async fn recorder_project_media_relink(
    app: State<'_, App>,
    project_id: String,
    old_file: String,
    path: String,
) -> R<Value> {
    if !nexusvl_editor_engine::is_safe_project_rel(&old_file) {
        return Err(tr!("Clip media file must be a path inside the project"));
    }
    let src = PathBuf::from(&path);
    let new_kind = media_kind_of(&src)
        .ok_or_else(|| tr!("Media source must be a video, audio or image file: {path}", path = path))?;
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
    let dir = store.project_dir(&project_id).map_err(e)?;

    let mut doc = store
        .load_layers(&project_id)
        .map_err(e)?
        .unwrap_or_else(|| json!({"version": 1, "layers": []}));
    let layers = doc
        .get_mut("layers")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| tr!("Invalid layers document"))?;

    // First pass: every referencing layer must accept the new kind.
    let mut relinked = 0usize;
    for layer in layers.iter() {
        let kind = layer.get("kind").and_then(Value::as_str).unwrap_or("");
        let wants_visual = !matches!(kind, "audio" | "text"); // W-073-P2a: unknown kinds render as general media (visual)
        let compatible = if wants_visual {
            matches!(new_kind, "video" | "image")
        } else {
            new_kind == "audio"
        };
        let hits = layer
            .get("clips")
            .and_then(Value::as_array)
            .map(|cs| {
                cs.iter()
                    .filter(|c| c.pointer("/source/file").and_then(Value::as_str) == Some(old_file.as_str()))
                    .count()
            })
            .unwrap_or(0);
        if hits > 0 && !compatible {
            return Err(tr!("Media kind doesn't match the track"));
        }
        relinked += hits;
    }
    if relinked == 0 {
        return Err(tr!("No clips use this media file"));
    }

    let rel = import_media_into_project(&dir, &src).await?;
    // Serialized read-modify-write on the FRESH doc: the pre-check above
    // may be stale, so kind-compat and the hit count are re-verified under
    // the shared lock before rewriting source paths.
    let relinked = store
        .update_layers(&project_id, |doc| {
            let layers = doc
                .get_mut("layers")
                .and_then(Value::as_array_mut)
                .ok_or_else(|| tr!("Invalid layers document"))?;
            let mut count = 0usize;
            for layer in layers.iter_mut() {
                let kind = layer.get("kind").and_then(Value::as_str).unwrap_or("");
                let wants_visual = !matches!(kind, "audio" | "text"); // W-073-P2a: unknown kinds render as general media (visual)
                let compatible = if wants_visual {
                    matches!(new_kind, "video" | "image")
                } else {
                    new_kind == "audio"
                };
                let hits = layer
                    .get("clips")
                    .and_then(Value::as_array)
                    .map(|cs| {
                        cs.iter()
                            .filter(|c| c.pointer("/source/file").and_then(Value::as_str) == Some(old_file.as_str()))
                            .count()
                    })
                    .unwrap_or(0);
                if hits > 0 && !compatible {
                    return Err(tr!("Media kind doesn't match the track"));
                }
                count += hits;
                if hits == 0 {
                    continue;
                }
                if let Some(cs) = layer.get_mut("clips").and_then(Value::as_array_mut) {
                    for clip in cs.iter_mut() {
                        if clip.pointer("/source/file").and_then(Value::as_str) == Some(old_file.as_str()) {
                            if let Some(f) = clip.pointer_mut("/source/file") {
                                *f = Value::String(rel.clone());
                            }
                        }
                    }
                }
            }
            if count == 0 {
                return Err(tr!("No clips use this media file"));
            }
            Ok(count)
        })
        .map_err(e)?;
    Ok(json!({ "relinked": relinked, "file": rel }))
}

/// Detach the audio track of a video clip into its own audio clip.
///
/// `ffmpeg -map 0:a:0` extracts the FIRST audio stream (AAC `.m4a`) into
/// `<project_dir>/media/` — when a file carries several audio tracks only
/// the first is kept (documented limitation; a multi-track picker is a UI
/// concern). The new audio clip copies the video clip's `srcInMs`/`srcOutMs`/
/// `timelineStartMs`/`speed`, so it stays sample-synced even for trimmed or
/// retimed clips. It lands on the first `kind:"audio"` layer, or a new
/// `"Detached audio"` layer is appended when none exists. The video clip is
/// NOT muted — callers that want "audio only on the new track" set
/// `muted` themselves via `layers_save`.
#[tauri::command]
pub async fn recorder_project_detach_audio(
    app: State<'_, App>,
    project_id: String,
    clip_id: String,
) -> R<Value> {
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
    let dir = store.project_dir(&project_id).map_err(e)?;

    let mut doc = store
        .load_layers(&project_id)
        .map_err(e)?
        .unwrap_or_else(|| json!({"version": 1, "layers": []}));
    if doc.get("layers").and_then(Value::as_array).is_none() {
        doc["layers"] = json!([]);
    }

    // Locate the clip and snapshot the fields the audio clip inherits.
    let mut found: Option<(String, i64, i64, i64, f64)> = None;
    for layer in doc["layers"].as_array().cloned().unwrap_or_default() {
        let kind = layer.get("kind").and_then(Value::as_str).unwrap_or("video");
        for clip in layer.get("clips").and_then(Value::as_array).cloned().unwrap_or_default() {
            if clip.get("id").and_then(Value::as_str) != Some(clip_id.as_str()) {
                continue;
            }
            if kind == "audio" {
                return Err(tr!("This clip is already an audio clip"));
            }
            let file = clip
                .pointer("/source/file")
                .and_then(Value::as_str)
                .ok_or_else(|| tr!("Clip has no media source"))?
                .to_string();
            if !nexusvl_editor_engine::is_safe_project_rel(&file) {
                return Err(tr!("Clip media file must be a path inside the project"));
            }
            let num = |k: &str, d: i64| clip.get(k).and_then(Value::as_i64).unwrap_or(d);
            let speed = clip.get("speed").and_then(Value::as_f64).unwrap_or(1.0);
            found = Some((
                file,
                num("srcInMs", 0),
                num("srcOutMs", 0),
                num("timelineStartMs", 0),
                if speed > 0.0 { speed } else { 1.0 },
            ));
            break;
        }
        if found.is_some() {
            break;
        }
    }
    let (file, src_in, src_out, tl_start, speed) =
        found.ok_or_else(|| tr!("Clip not found in this project"))?;
    if src_out <= src_in {
        return Err(tr!("Clip has no duration to detach"));
    }

    let src = dir.join(&file);
    if !src.is_file() {
        return Err(tr!("The media file is missing: {path}", path = src.display()));
    }
    let tools = app.core.toolbox();
    let probe = nexusvl_core::ffmpeg::probe(&tools, &src).await.map_err(e)?;
    if !probe.has_audio {
        return Err(tr!("This video has no audio track"));
    }

    // Extract to media/<stem>-audio.m4a with the same dedupe scheme as
    // import_media_into_project.
    let stem = src
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "audio".into());
    let media_dir = dir.join("media");
    std::fs::create_dir_all(&media_dir).map_err(e)?;
    let mut out = media_dir.join(format!("{stem}-audio.m4a"));
    for n in 2..1000u32 {
        if !out.exists() {
            break;
        }
        out = media_dir.join(format!("{stem}-audio-{n}.m4a"));
    }
    let mut cmd = tools.command(nexusvl_core::tools::Tool::Ffmpeg).map_err(e)?;
    cmd.args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(&src)
        .args(["-map", "0:a:0", "-vn", "-c:a", "aac", "-b:a", "192k"])
        .arg(&out);
    nexusvl_core::tools::run_ok(cmd).await.map_err(e)?;
    let rel = format!("media/{}", out.file_name().unwrap().to_string_lossy());

    // Append the audio clip to the first audio layer, or create one —
    // serialized read-modify-write on the FRESH doc under the shared lock
    // (a concurrent layers_save/narrate can't be clobbered).
    let clip_id_new = format!("detached-{}", nexusvl_core::util::now_ms());
    let layer_id = store
        .update_layers(&project_id, |doc| {
            let layers = doc["layers"].as_array_mut().unwrap();
            // Clip linkage (Concat): the detached audio clip and its source
            // video clip share `link` = the video clip's id, so selection
            // and multi-clip ops treat them as one.
            for layer in layers.iter_mut() {
                if let Some(clips) = layer.get_mut("clips").and_then(Value::as_array_mut) {
                    for c in clips.iter_mut() {
                        if c.get("id").and_then(Value::as_str) == Some(clip_id.as_str()) {
                            c["link"] = json!(clip_id);
                        }
                    }
                }
            }
            let audio_layer = layers
                .iter_mut()
                .find(|l| l.get("kind").and_then(Value::as_str) == Some("audio"));
            let mut layer_id;
            let clip_json = json!({
                "id": clip_id_new.clone(),
                "source": { "kind": "project", "file": rel.clone() },
                "srcInMs": src_in,
                "srcOutMs": src_out,
                "timelineStartMs": tl_start,
                "speed": speed,
                "link": clip_id,
            });
            match audio_layer {
                Some(l) => {
                    layer_id = l
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("audio")
                        .to_string();
                    if l.get("clips").and_then(Value::as_array).is_none() {
                        l["clips"] = json!([]);
                    }
                    l["clips"].as_array_mut().unwrap().push(clip_json);
                }
                None => {
                    layer_id = "audio".to_string();
                    let mut layer = json!({
                        "id": "audio",
                        "kind": "audio",
                        "name": "Detached audio",
                        "enabled": true,
                        "locked": false,
                        "opacity": 1.0,
                        "blend": "normal",
                        "clips": [clip_json],
                    });
                    if layers.iter().any(|l| l.get("id").and_then(Value::as_str) == Some("audio")) {
                        layer["id"] = json!("audio-2");
                        layer_id = "audio-2".into();
                    }
                    layers.push(layer);
                }
            }
            Ok(layer_id)
        })
        .map_err(e)?;
    Ok(json!({ "file": rel, "clipId": clip_id_new, "layerId": layer_id }))
}

// ---------- Silence detection & cut (W-070.20) ----------

/// Detect silent spans in a project media file (default `screen.mp4`)
/// or a bare path via ffmpeg `silencedetect`. Results are cached in
/// `<project_dir>/silences.json` keyed by file+mtime+params — repeat
/// calls are free until the file or settings change. ffmpeg runs on the
/// blocking pool (W-070.15 rule).
#[tauri::command]
pub async fn recorder_project_silences(
    app: State<'_, App>,
    project_id: Option<String>,
    path: Option<String>,
    file: Option<String>,
    noise_db: Option<f64>,
    min_dur_ms: Option<u64>,
) -> R<Value> {
    let noise_db = noise_db.unwrap_or(-35.0);
    let min_dur_ms = min_dur_ms.unwrap_or(500).max(50);
    if !(noise_db > -120.0 && noise_db < 0.0) {
        return Err(e("noiseDb must be between -120 and 0"));
    }

    // Resolve target: bare path wins; else project + optional media file.
    // Project calls also load the timeline so detected source-ms ranges can
    // be remapped onto the current (possibly already cut) output timeline —
    // F-3: without this a second detect returns ranges in the wrong timebase.
    let (media, cache_path, kept, out_dur_ms, seg_key) = if let Some(p) = path.filter(|s| !s.is_empty()) {
        let media = PathBuf::from(&p);
        if !media.is_file() {
            return Err(e(tr!("Media file missing: {path}", path = p)));
        }
        (media, None, None, 0i64, String::new())
    } else {
        let pid = project_id
            .filter(|s| !s.is_empty())
            .ok_or_else(|| e(tr!("Pass projectId or path")))?;
        let recordings_root = app.core.paths.movies.join("Recordings");
        let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
        let dir = store.project_dir(&pid).map_err(e)?;
        let project = store.load(&pid).map_err(e)?;
        let duration_ms = project.timeline.duration_ms;
        let kept = nexusvl_recorder::silence::segments_kept(&project.timeline.segments, duration_ms);
        let out_dur = nexusvl_recorder::silence::output_duration(&kept);
        let seg_key = serde_json::to_string(&project.timeline.segments).unwrap_or_default();
        let rel = file.unwrap_or_else(|| "screen.mp4".into());
        let media = project_media_path(&dir, &rel).map_err(e)?;
        if !media.is_file() {
            return Err(e(format!("media file missing: {rel}")));
        }
        (media, Some(dir.join("silences.json")), Some(kept), out_dur, seg_key)
    };

    let mtime = std::fs::metadata(&media)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);

    // Cache hit (project calls only).
    if let Some(cp) = &cache_path {
        if let Ok(raw) = std::fs::read(cp) {
            if let Ok(cache) = serde_json::from_slice::<Value>(&raw) {
                let key = media
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                if let Some(entry) = cache
                    .get("files")
                    .and_then(|f| f.get(&key))
                    .filter(|en| {
                        en.get("mtime").and_then(Value::as_u64) == Some(mtime)
                            && en.get("noiseDb").and_then(Value::as_f64).map(|v| (v - noise_db).abs() < 0.01).unwrap_or(false)
                            && en.get("minDurMs").and_then(Value::as_u64) == Some(min_dur_ms)
                            // F-3: a cut rewrites timeline.segments — the
                            // cached ranges are only valid for that
                            // generation of the timeline.
                            && en.get("segKey").and_then(Value::as_str) == Some(seg_key.as_str())
                    })
                {
                    return Ok(json!({
                        "ranges": entry.get("ranges").cloned().unwrap_or(json!([])),
                        "cached": true,
                    }));
                }
            }
        }
    }

    // Media duration for closing a trailing open silence + response meta.
    let probe = nexusvl_core::ffmpeg::probe(&app.core.toolbox(), &media)
        .await
        .map_err(e)?;
    let duration_ms = (probe.duration.unwrap_or(0.0) * 1000.0).round() as i64;
    if duration_ms <= 0 {
        return Err(e(tr!("Cannot read media duration")));
    }

    let ffmpeg = app.core.toolbox().path(nexusvl_core::tools::Tool::Ffmpeg).map_err(e)?;
    let dur_s = duration_ms as f64 / 1000.0;
    let d_s = min_dur_ms as f64 / 1000.0;
    let noise = format!("{noise_db}");
    let media_key = media
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let media_det = media.clone();
    let ranges = tauri::async_runtime::spawn_blocking(move || -> Result<Vec<Value>, String> {
        detect_silences(&ffmpeg, &media_det, &noise, d_s, dur_s).map_err(e)
    })
    .await
    .map_err(|err| err.to_string())??;

    // F-3: project calls return ranges on the CURRENT output timeline —
    // silences inside already-cut regions drop out, partial overlaps clamp
    // and shift. Bare-path calls stay in media time.
    let (ranges, duration_ms_out) = if let Some(k) = &kept {
        let mapped: Vec<Value> = ranges
            .iter()
            .filter_map(|r| {
                let s = r.get("startMs").and_then(Value::as_i64)?;
                let e = r.get("endMs").and_then(Value::as_i64)?;
                nexusvl_recorder::silence::range_to_output(k, s, e).map(|o| {
                    json!({
                        "startMs": o.start_ms,
                        "endMs": o.end_ms,
                        "durationMs": o.end_ms - o.start_ms,
                    })
                })
            })
            .collect();
        (mapped, out_dur_ms)
    } else {
        (ranges, duration_ms)
    };

    // Merge-write cache (project calls only; unique tmp per F-2).
    if let Some(cp) = cache_path {
        let key = media_key;
        let mut cache: Value = std::fs::read(&cp)
            .ok()
            .and_then(|r| serde_json::from_slice(&r).ok())
            .unwrap_or_else(|| json!({"version": 1, "files": {}}));
        if cache.get("files").is_none() {
            cache["files"] = json!({});
        }
        cache["files"][&key] = json!({
            "mtime": mtime,
            "noiseDb": noise_db,
            "minDurMs": min_dur_ms,
            "segKey": seg_key,
            "ranges": ranges,
        });
        if let Ok(bytes) = serde_json::to_vec_pretty(&cache) {
            static SEQ: AtomicU64 = AtomicU64::new(0);
            let tmp = cp.with_extension(format!("tmp-{}-{}", std::process::id(), SEQ.fetch_add(1, Ordering::Relaxed)));
            if std::fs::write(&tmp, &bytes).is_ok() {
                let _ = std::fs::rename(&tmp, cp);
            }
        }
    }

    Ok(json!({ "ranges": ranges, "cached": false, "durationMs": duration_ms_out }))
}

/// Parse `silencedetect` stderr into `{startMs,endMs,durationMs}` items.
/// An open `silence_start` (file ends silent) closes at `duration_s`.
fn detect_silences(ffmpeg: &Path, media: &Path, noise_db: &str, d_s: f64, duration_s: f64) -> Result<Vec<Value>, String> {
    let mut cmd = std::process::Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-nostats", "-i"])
        .arg(media)
        .args(["-map", "0:a:0?", "-af"])
        .arg(format!("silencedetect=noise={noise_db}dB:d={d_s}"))
        .args(["-f", "null", "-"])
        .stderr(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null());
    nexusvl_core::tools::no_window_std(&mut cmd);
    let out = cmd.output()
        .map_err(|e| format!("ffmpeg spawn failed: {e}"))?;
    if !out.status.success() {
        // No audio stream is the common failure — surface it readably.
        let err = String::from_utf8_lossy(&out.stderr);
        if err.contains("matches no streams") || err.contains("Stream map") {
            return Err(tr!("The file has no audio track to analyze"));
        }
        return Err(format!("silencedetect failed: {}", err.lines().last().unwrap_or("unknown").trim()));
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let mut ranges = Vec::new();
    let mut open_start: Option<f64> = None;
    for line in stderr.lines() {
        if let Some(s) = line.split("silence_start:").nth(1) {
            open_start = s.split_whitespace().next().and_then(|v| v.parse::<f64>().ok());
        } else if let Some(s) = line.split("silence_end:").nth(1) {
            let end = s.split('|').next().and_then(|v| v.split_whitespace().next()).and_then(|v| v.parse::<f64>().ok());
            if let (Some(st), Some(en)) = (open_start.take(), end) {
                if en > st {
                    ranges.push(json!({
                        "startMs": (st * 1000.0).round() as i64,
                        "endMs": (en * 1000.0).round() as i64,
                        "durationMs": ((en - st) * 1000.0).round() as i64,
                    }));
                }
            }
        }
    }
    if let Some(st) = open_start {
        if duration_s > st {
            ranges.push(json!({
                "startMs": (st * 1000.0).round() as i64,
                "endMs": (duration_s * 1000.0).round() as i64,
                "durationMs": ((duration_s - st) * 1000.0).round() as i64,
            }));
        }
    }
    Ok(ranges)
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SilenceCutRange {
    pub start_ms: i64,
    pub end_ms: i64,
}

/// Cut silence ranges out of a project: rewrite `project.json`
/// `timeline.segments` to the kept ranges (the engine's native
/// keep-range mechanism — export/preview/annotations all honor it) and
/// ripple every layers.json clip onto the compressed timeline via
/// `nexusvl_recorder::silence`. Both writes serialize on the shared
/// `manifest_write` lock (F-D1 pattern). Non-destructive to media files.
#[tauri::command]
pub async fn recorder_project_cut_silences(
    app: State<'_, App>,
    project_id: String,
    ranges: Vec<SilenceCutRange>,
) -> R<Value> {
    if ranges.is_empty() {
        return Err(e(tr!("No ranges to cut")));
    }
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
    let project = store.load(&project_id).map_err(e)?;
    let duration_ms = project.timeline.duration_ms;
    if duration_ms <= 0 {
        return Err(e(tr!("Project has no timeline duration")));
    }
    // F-3: ranges arrive on the CURRENT output timeline (what the editor
    // shows). Map them back to source ms, union with already-removed
    // regions, and ripple clips in output space — repeated detect→cut
    // cycles stay correct instead of restoring earlier cuts.
    let kept_src = nexusvl_recorder::silence::segments_kept(&project.timeline.segments, duration_ms);
    let out_dur = nexusvl_recorder::silence::output_duration(&kept_src);
    if out_dur <= 0 {
        return Err(e(tr!("Project has no timeline duration")));
    }
    let cuts_out = nexusvl_recorder::silence::merge_cut_ranges(
        &ranges
            .iter()
            .map(|r| nexusvl_recorder::silence::CutRange { start_ms: r.start_ms, end_ms: r.end_ms })
            .collect::<Vec<_>>(),
        out_dur,
        33, // ~1 frame @30fps: adjacent silences read as one cut
    );
    if cuts_out.is_empty() {
        return Err(e(tr!("Cut ranges are outside the recording")));
    }
    let kept_out = nexusvl_recorder::silence::kept_ranges(&cuts_out, out_dur);
    if kept_out.is_empty() {
        return Err(e(tr!("Cut would remove the whole recording")));
    }
    // Output cuts → source cuts (an output range can span several kept
    // pieces), merged, then subtracted from the current kept list.
    let mut new_cuts_src: Vec<nexusvl_recorder::silence::CutRange> = cuts_out
        .iter()
        .flat_map(|c| nexusvl_recorder::silence::output_to_source(&kept_src, c.start_ms, c.end_ms))
        .collect();
    new_cuts_src = nexusvl_recorder::silence::merge_cut_ranges(&new_cuts_src, duration_ms, 0);
    let new_kept_src = nexusvl_recorder::silence::kept_minus(&kept_src, &new_cuts_src);
    if new_kept_src.is_empty() {
        return Err(e(tr!("Cut would remove the whole recording")));
    }
    let removed_ms = nexusvl_recorder::silence::output_duration(&cuts_out);
    let out_ms = nexusvl_recorder::silence::output_duration(&kept_out);

    // 1) Segments: the new kept ranges become enabled segments seg_1..seg_N
    //    (source ms — the engine's media-keep contract).
    let segments: Vec<nexusvl_recorder::project::TimelineSegment> = new_kept_src
        .iter()
        .enumerate()
        .map(|(i, k)| nexusvl_recorder::project::TimelineSegment {
            id: format!("seg_{}", i + 1),
            start_ms: k.start_ms,
            end_ms: k.end_ms,
            enabled: true,
        })
        .collect();
    store
        .update_project(&project_id, |p| {
            p.timeline.segments = segments.clone();
        })
        .map_err(e)?;

    // 2) Clips: ripple every layer in CURRENT output ms — clip times are
    //    already compressed from previous cuts, and kept_out is the same
    //    space, so repeat cuts compose correctly.
    let (dropped, split) = store
        .update_layers(&project_id, |doc| {
            nexusvl_recorder::silence::apply_cuts_to_layers(doc, &kept_out)
                .map_err(|err| err.to_string())
        })
        .map_err(|err| err.to_string())?;

    Ok(json!({
        "removedMs": removed_ms,
        "keptMs": out_ms,
        "segments": new_kept_src.len(),
        "clipsDropped": dropped,
        "clipsSplit": split,
    }))
}

/// Narration track (0.7.0): synthesize each `captions.json` cue with the
/// configured TTS provider (Fish Audio) and place the results as clips on
/// a dedicated audio layer (`"narration"`) in `layers.json`, timed to the
/// cue start. Re-running replaces that layer's clips — other layers and
/// media files are untouched. Runs as a tracked task.
#[tauri::command]
pub async fn recorder_project_narrate(app: State<'_, App>, project_id: String) -> R<Value> {
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
    let dir = store.project_dir(&project_id).map_err(e)?;
    let captions_path = dir.join("captions.json");
    let raw = tokio::fs::read_to_string(&captions_path)
        .await
        .map_err(|_| tr!("No captions found — transcribe the project first"))?;
    let manifest: Value = serde_json::from_str(&raw).map_err(e)?;
    let cues: Vec<nexusvl_core::subtitle::Cue> = manifest
        .get("cues")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(e)?
        .unwrap_or_default();
    if cues.is_empty() {
        return Err(tr!("The transcript has no speech cues"));
    }
    let media_dir = dir.join("media");
    std::fs::create_dir_all(&media_dir).map_err(e)?;
    let core = app.core.clone();
    let c2 = core.clone();
    let dir2 = dir.clone();
    let title = tr!("Generating narration…");
    let out = core
        .run_task("narrate-project", title, None, |rep| async move {
            let s = c2.settings();
            let http = c2.http();
            let media = dir2.join("media");
            std::fs::create_dir_all(&media)?;
            let mut clips = Vec::new();
            let mut warnings: Vec<String> = Vec::new();
            let total = cues.len().min(300) as f64;
            for (i, cue) in cues.iter().enumerate() {
                if i >= 300 {
                    warnings.push(tr!("Narration stopped at 300 cues"));
                    break;
                }
                let speech = match nexusvl_core::tts::synthesize(&http, &s, &cue.text).await {
                    Ok(sp) => sp,
                    Err(err) => {
                        warnings.push(format!(
                            "cue {}: {err}",
                            cue.text.chars().take(40).collect::<String>()
                        ));
                        continue;
                    }
                };
                let ext = if speech.content_type.contains("wav") {
                    "wav"
                } else if speech.content_type.contains("ogg") {
                    "ogg"
                } else {
                    "mp3"
                };
                let mut n = 1u32;
                let path = loop {
                    let p = media.join(format!("narration_{n}.{ext}"));
                    if !p.exists() {
                        break p;
                    }
                    n += 1;
                };
                tokio::fs::write(&path, &speech.bytes).await?;
                let dur_ms = nexusvl_core::ffmpeg::probe(&c2.toolbox(), &path)
                    .await
                    .ok()
                    .and_then(|p| p.duration)
                    .map(|d| (d * 1000.0).round() as i64)
                    .unwrap_or_else(|| ((cue.end - cue.start).max(0.1) * 1000.0) as i64);
                let rel = format!("media/{}", path.file_name().unwrap().to_string_lossy());
                clips.push(json!({
                    "id": format!("nar-{n}"),
                    "source": {"kind": "project", "file": rel},
                    "srcInMs": 0,
                    "srcOutMs": dur_ms.max(1),
                    "timelineStartMs": (cue.start.max(0.0) * 1000.0).round() as i64,
                    "speed": 1.0,
                    "muted": false,
                }));
                rep.pct((i + 1) as f64 / total.max(1.0));
            }
            Ok(json!({"clips": clips, "warnings": warnings}))
        })
        .await
        .map_err(e)?;

    // Upsert the dedicated narration layer(s) into layers.json. A long
    // transcript can exceed MAX_CLIPS_PER_LAYER, so clips are chunked
    // across "narration", "narration-2", … — re-running replaces all of
    // them (other layers untouched).
    let clips = out
        .get("clips")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    // Serialized read-modify-write under the shared layers lock.
    let clip_count = store
        .update_layers(&project_id, |doc| {
            let arr = doc["layers"]
                .as_array_mut()
                .ok_or_else(|| tr!("layers.json: layers is not an array"))?;
            arr.retain(|l| {
                let id = l.get("id").and_then(Value::as_str).unwrap_or("");
                id != "narration" && !id.strip_prefix("narration-").map(|s| s.chars().all(|c| c.is_ascii_digit())).unwrap_or(false)
            });
            const MAX_CLIPS: usize = nexusvl_editor_engine::timeline::clips::MAX_CLIPS_PER_LAYER;
            let mut clip_count = 0usize;
            for (chunk_idx, chunk) in clips.chunks(MAX_CLIPS).enumerate() {
                let id = if chunk_idx == 0 {
                    "narration".to_string()
                } else {
                    format!("narration-{}", chunk_idx + 1)
                };
                clip_count += chunk.len();
                arr.push(json!({
                    "id": id,
                    "kind": "audio",
                    "name": tr!("Narration"),
                    "enabled": true,
                    "locked": false,
                    "opacity": 1.0,
                    "blend": "normal",
                    "clips": chunk,
                }));
            }
            // Same wire validation as recorder_project_layers_save.
            let _typed: Vec<nexusvl_editor_engine::TrackLayer> =
                serde_json::from_value(Value::Array(arr.clone())).map_err(|e2| e2.to_string())?;
            Ok(clip_count)
        })
        .map_err(e)?;
    let warnings = out
        .get("warnings")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    Ok(json!({ "clips": clip_count, "warnings": warnings }))
}

/// Transcribe `screen.mp4` of a recording project with the local
/// speech-recognition component (faster-whisper). Writes `captions.json` + SRT
/// next to the video inside `<project_dir>/` and stores the plain text in the
/// linked library asset's `transcript` field. Runs as a tracked task.
/// `lang`: optional language code ("" / None = auto).
#[tauri::command]
pub async fn recorder_project_transcribe(
    app: State<'_, App>,
    project_id: String,
    lang: Option<String>,
) -> R<Value> {
    enabled(&app)?;
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
    let dir = store.project_dir(&project_id).map_err(e)?;
    let screen = dir.join("screen.mp4");
    if !screen.is_file() {
        return Err(tr!("The recording video is missing: {path}", path = screen.display()));
    }
    let model = app.core.settings().whisper_model;
    let lang = lang.map(|l| l.trim().to_string()).filter(|l| !l.is_empty());
    let core = app.core.clone();
    let c2 = core.clone();
    let lang2 = lang.clone();
    let model2 = model.clone();
    let p2 = screen.clone();
    let dir2 = dir.clone();
    let title = tr!("Transcribing project…");
    let out = core
        .run_task("transcribe-project", title, None, |rep| async move {
            let (cues, language) = nexusvl_core::subtitle::whisper(&c2, &p2, lang2.as_deref(), &model2, |x| rep.pct(x)).await?;
            if cues.is_empty() {
                anyhow::bail!(tr!("Speech recognition found no speech in this recording"));
            }
            // Write captions.json (machine-readable) next to screen.mp4.
            let (srt, _) = nexusvl_core::subtitle::render(&cues, "srt")?;
            let srt_path = dir2.join("captions.srt");
            tokio::fs::write(&srt_path, srt).await?;
            // Also emit a JSON manifest with the cues.
            let captions_path = dir2.join("captions.json");
            let manifest = serde_json::json!({
                "version": 1,
                "language": language,
                "source": "faster-whisper",
                "model": model,
                "cues": cues,
                "created_at": nexusvl_core::util::now_ms(),
            });
            tokio::fs::write(&captions_path, serde_json::to_string_pretty(&manifest).unwrap_or_default()).await?;
            // Store plain transcript in the linked library asset.
            if let Some(id) = recorder::asset_id_for_path(&c2.lib, &screen).map_err(|x| anyhow::anyhow!(x.to_string()))? {
                c2.lib.set_transcript(id, &nexusvl_core::subtitle::to_txt(&cues))?;
                c2.emit_library();
            }
            Ok(json!({
                "captions": captions_path.display().to_string(),
                "srt": srt_path.display().to_string(),
                "lang": language,
                "cues": cues.len(),
            }))
        })
        .await
        .map_err(e)?;
    Ok(out)
}

/// Read the project's `captions.json` (written by `recorder_project_transcribe`)
/// as editor cues `[{startMs,endMs,text}]`; `None` when the project was never
/// transcribed or the manifest is unreadable.
#[tauri::command]
pub async fn recorder_project_captions_get(
    app: State<'_, App>,
    project_id: String,
) -> R<Option<Vec<Value>>> {
    enabled(&app)?;
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
    let dir = store.project_dir(&project_id).map_err(e)?;
    let path = dir.join("captions.json");
    if !path.is_file() {
        return Ok(None);
    }
    let raw = tokio::fs::read(&path).await.map_err(e)?;
    let v: Value = serde_json::from_slice(&raw).map_err(e)?;
    let cues = v
        .get("cues")
        .and_then(|c| c.as_array())
        .cloned()
        .unwrap_or_default();
    let out: Vec<Value> = cues
        .iter()
        .filter_map(|c| {
            let start = c.get("start")?.as_f64()?;
            let end = c.get("end")?.as_f64()?;
            let text = c.get("text")?.as_str()?.to_string();
            if text.trim().is_empty() || end <= start {
                return None;
            }
            Some(json!({
                "startMs": (start * 1000.0).round() as i64,
                "endMs": (end * 1000.0).round() as i64,
                "text": text,
            }))
        })
        .collect();
    Ok(Some(out))
}

/// Export preset catalog for the editor's preset dropdown — the engine's
/// built-in list is the single source of truth (12 presets incl. 4:5 and
/// layout-ladder variants); the UI must not hardcode a subset.
#[tauri::command]
pub fn editor_export_presets() -> R<Value> {
    let list: Vec<Value> = nexusvl_editor_engine::export::presets::catalog()
        .iter()
        .map(|p| {
            let mut parts: Vec<String> = Vec::new();
            if let Some(r) = p.resolution() {
                parts.push(format!("{}×{}", r.w, r.h));
            }
            if let Some(f) = p.fps() {
                parts.push(format!("@ {f} fps"));
            }
            if let Some(a) = p.aspect() {
                parts.push(a);
            }
            parts.push(p.quality.clone());
            json!({
                "id": p.id,
                "label": p.label,
                "description": parts.join(" · "),
            })
        })
        .collect();
    Ok(Value::Array(list))
}

/// Export a recording project through the editor engine
/// (nexusvl-editor-engine, E0/E1): RenderDocument → ffmpeg MP4 (+ report).
/// `preset_id` selects from the engine's built-in catalog (`export::presets::catalog`). Progress flows through the existing task
/// channel via the engine's ExportHooks. Output: `<movies>/Recordings/
/// exports/<project_id>/<preset>.mp4`.
#[tauri::command]
pub async fn editor_export(
    app: State<'_, App>,
    project_id: String,
    preset_id: String,
    include_annotations: bool,
    // E4X export-UX: optional quality overrides (draft|balanced|high|archive),
    // explicit crf/bitrate. `None` = preset/catalog defaults.
    quality: Option<String>,
    crf: Option<u32>,
    bitrate_kbps: Option<u32>,
    // E4X: user-chosen save location (absolute path from the save dialog).
    // Extension is forced to the preset container; parent dirs are created.
    output_path: Option<String>,
    // `false` surfaces the engine's "output exists" error so the UI can ask
    // before overwriting; `None`/`true` keeps the legacy overwrite behavior.
    overwrite: Option<bool>,
    // W-073 P6: Concat-parity export controls. All optional — `None` keeps
    // preset/catalog defaults. Explicit values win over the preset in
    // `presets::resolve` (document export.* > preset > engine default).
    container: Option<String>,
    video_codec: Option<String>,
    fps: Option<f64>,
    resolution: Option<nexusvl_editor_engine::document::ExportResolution>,
    aspect: Option<String>,
    // W-076: color range/space + pixel format (10-bit / alpha codecs).
    color_range: Option<String>,
    colorspace: Option<String>,
    pixel_format: Option<String>,
) -> R<Value> {
    enabled(&app)?;
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
    let dir = store.project_dir(&project_id).map_err(e)?;
    let screen = dir.join("screen.mp4");
    if !screen.is_file() {
        return Err(tr!("The recording video is missing: {path}", path = screen.display()));
    }
    let preset = find_preset(&preset_id).ok_or_else(|| tr!("Unknown export preset"))?;
    let out_path = match output_path.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) => {
            let mut path = std::path::PathBuf::from(p);
            // The preset owns the container — a mismatched/missing
            // extension would produce a mislabeled file.
            path.set_extension(preset.container.as_str());
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|err| tr!("Cannot create export folder: {err}", err = err.to_string()))?;
            }
            path
        }
        None => {
            let out_dir = dir
                .parent()
                .map(|p| p.join("exports"))
                .map(|p| p.join(&project_id))
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| dir.clone());
            out_dir.join(format!("{}.{}", preset.id, preset.container))
        }
    };
    // Build document and conditionally disable annotations
    let resolved = load_project(&dir).map_err(|e| e.to_string())?;
    let mut doc = build_render_document(&resolved);
    // The preset dropdown must actually drive the export: preset_id is
    // the canonical field presets::resolve merges under explicit export.*
    // overrides (E5). Previously it only named the output file — every
    // export rendered with the default mp4-h264 preset.
    doc.export.preset_id = preset.id.clone();
    if let Some(q) = quality {
        let q = q.trim().to_lowercase();
        if !matches!(q.as_str(), "draft" | "balanced" | "high" | "archive") {
            return Err(tr!("Unknown export quality: {q}", q = q));
        }
        doc.export.quality = Some(q);
    }
    doc.export.crf = crf;
    doc.export.bitrate_kbps = bitrate_kbps;
    // W-073 P6 explicit overrides — validated, then written onto doc.export
    // so presets::resolve merges them over the preset values.
    if let Some(c) = container.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let c = c.to_lowercase();
        // Engine E5-CORE export supports mp4/mov only (export.rs container gate).
        if !matches!(c.as_str(), "mp4" | "mov") {
            return Err(format!("unsupported export container: {c}"));
        }
        doc.export.container = Some(c);
    }
    if let Some(c) = video_codec.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let c = c.to_lowercase();
        // Software encoders the engine can actually invoke (encoder_probe).
        if !matches!(c.as_str(), "h264" | "hevc" | "h265" | "vp9" | "av1") {
            return Err(format!("unsupported export video codec: {c}"));
        }
        doc.export.video_codec = Some(if c == "h265" { "hevc".into() } else { c });
    }
    if let Some(f) = fps {
        // Concat parity: allow 11 exact rates incl NTSC fractional (23.976/29.97/59.94).
        let allowed = [23.976023976023978_f64, 24.0, 25.0, 29.97002997002997, 30.0, 48.0, 50.0, 59.94005994005994, 60.0, 120.0, 240.0];
        let is_known = allowed.iter().any(|r| (r - f).abs() < 0.001_f64);
        let is_plain = f.is_finite() && f > 0.0 && f <= 240.0;
        if !is_known && !is_plain {
            return Err(format!("unsupported export fps: {f}"));
        }
        doc.export.fps = Some(f);
    }
    if let Some(r) = resolution {
        if r.w == 0 || r.h == 0 || r.w % 2 != 0 || r.h % 2 != 0 || r.w > 7680 || r.h > 4320 {
            return Err(format!("unsupported export resolution: {}x{}", r.w, r.h));
        }
        doc.export.resolution = Some(r);
    }
    if let Some(a) = aspect.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let a = a.to_string();
        if !matches!(a.as_str(), "16:9" | "9:16" | "1:1" | "4:5" | "source") {
            return Err(format!("unsupported export aspect: {a}"));
        }
        doc.export.aspect = Some(a);
    }
    if let Some(cr) = color_range.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let cr = cr.to_lowercase();
        if !matches!(cr.as_str(), "limited" | "full" | "tv" | "pc" | "mpeg" | "jpeg") {
            return Err(format!("unsupported export color range: {cr}"));
        }
        let canon = match cr.as_str() { "tv" | "mpeg" => "limited", "pc" | "jpeg" => "full", x => x }.to_string();
        doc.export.color_range = Some(canon);
    }
    if let Some(cs) = colorspace.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let cs = cs.to_lowercase();
        if !matches!(cs.as_str(), "bt709" | "bt2020nc" | "bt2020ncl" | "bt601" | "smpte170m" | "bt470bg") {
            return Err(format!("unsupported export colorspace: {cs}"));
        }
        doc.export.colorspace = Some(cs);
    }
    if let Some(pf) = pixel_format.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let pf = pf.to_lowercase();
        // Phase 2 depth/alpha: 8-bit, 10-bit, alpha-capable formats.
        if !matches!(pf.as_str(), "yuv420p" | "yuv420p10le" | "yuv422p10le" | "yuv444p10le" | "yuva420p" | "yuva444p10le" | "yuva444p12le") {
            return Err(format!("unsupported export pixel format: {pf}"));
        }
        doc.export.pixel_format = Some(pf);
    }
    if !include_annotations {
        doc.tracks.annotations.enabled = false;
        doc.source.annotations = None;
    }
    let req = ExportRequest {
        project_dir: Some(dir.clone()),
        document: Some(doc),
        output_path: out_path.clone(),
        overwrite: overwrite.unwrap_or(true),
        ffmpeg_path: None,
        ffprobe_path: None,
    };
    let core = app.core.clone();
    let title = tr!("Exporting project…");
    let out = core
        .run_task("export-project", title, None, |rep| async move {
            // Build hooks that forward engine progress to the task reporter
            let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let mut hooks = nexusvl_editor_engine::export::ExportHooks {
                cancel: Some(cancel.clone()),
                on_event: Some(&mut |ev: nexusvl_editor_engine::export::ExportEvent| {
                    match ev {
                        nexusvl_editor_engine::export::ExportEvent::Stage(s) => {
                            // Stage transitions: map to rough percent
                            let pct = match s {
                                "probing" => 5.0,
                                "rendering" => 10.0,
                                "encoding" => 20.0,
                                "muxing" => 95.0,
                                "thumbnailing" => 98.0,
                                _ => 0.0,
                            };
                            rep.pct(pct / 100.0);
                        }
                        nexusvl_editor_engine::export::ExportEvent::Ffmpeg(p) => {
                            // ffmpeg progress during encoding (0-100 within encoding stage)
                            // Engine's job.rs weights: encoding starts at 10%, goes to 92%
                            // So map 0-100 ffmpeg pct to 10-92 job pct
                            let pct = 10.0 + (p.percent.clamp(0.0, 100.0) / 100.0) * 82.0;
                            rep.pct(pct / 100.0);
                        }
                    }
                }),
            };
            let rep = nexusvl_editor_engine::export_headless_ex(&req, Some(&mut hooks))
                .map_err(|e| anyhow::anyhow!(e.to_string()))?;
            Ok(serde_json::to_value(&rep).map_err(|e| anyhow::anyhow!(e.to_string()))?)
        })
        .await
        .map_err(e)?;
    Ok(out)
}

fn read_project_json(app: &App, project_id: &str, name: &str) -> R<Value> {
    let root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&root);
    let dir = store.project_dir(project_id).map_err(e)?;
    let path = dir.join(name);
    let bytes = std::fs::read(&path)
        .map_err(|err| tr!("Cannot read {name}: {err}", name = name, err = err))?;
    serde_json::from_slice(&bytes)
        .map_err(|err| tr!("Invalid {name}: {err}", name = name, err = err))
}

/// Media picker for a montage-layer clip (W-070 CLIP-ADD): choose a video,
/// image or audio file, then probe it so the UI knows which lane kind it is
/// and how long it is. Returns `null` when the user cancels.
#[tauri::command]
pub async fn recorder_project_media_pick(
    app: State<'_, App>,
    handle: tauri::AppHandle,
) -> R<Option<Value>> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    handle
        .dialog()
        .file()
        .set_title(tr!("Choose media"))
        .add_filter(
            tr!("Media§file type in the media file picker"),
            &[
                "mp4", "m4v", "mov", "webm", "mkv", "avi", "mp3", "wav", "aac", "m4a", "flac",
                "ogg", "png", "jpg", "jpeg", "webp", "gif",
            ],
        )
        .pick_file(move |f| {
            let _ = tx.send(f);
        });
    let Some(file) = rx.await.map_err(e)? else { return Ok(None) };
    let Some(path) = file.into_path().ok() else { return Ok(None) };
    let info = nexusvl_core::ffmpeg::probe(&app.core.toolbox(), &path)
        .await
        .map_err(e)?;
    let duration_ms = info.duration.map(|d| (d * 1000.0).round() as i64).unwrap_or(0);
    Ok(Some(json!({
        "path": path.display().to_string(),
        "kind": info.kind,
        "durationMs": duration_ms,
        "width": info.width,
        "height": info.height,
    })))
}

/// Probe a media file the UI already has a path for (W-070.18: OS drag-drop).
/// Same shape as `recorder_project_media_pick` minus the dialog — so a file
/// dropped onto the timeline can be imported as a clip without a picker.
#[tauri::command]
pub async fn recorder_probe_media(
    app: State<'_, App>,
    path: String,
) -> R<Value> {
    let p = PathBuf::from(&path);
    if !p.is_file() {
        return Err(tr!("The file is no longer there: {path}", path = p.display()));
    }
    let info = nexusvl_core::ffmpeg::probe(&app.core.toolbox(), &p)
        .await
        .map_err(e)?;
    let duration_ms = info.duration.map(|d| (d * 1000.0).round() as i64).unwrap_or(0);
    Ok(json!({
        "path": p.display().to_string(),
        "kind": info.kind,
        "durationMs": duration_ms,
        "width": info.width,
        "height": info.height,
    }))
}

// ---------- Annotations (M2) ----------


fn video_path(path: &str) -> R<PathBuf> {
    let p = PathBuf::from(path);
    if !p.is_file() {
        return Err(tr!("The file is no longer there: {path}", path = p.display()));
    }
    Ok(p)
}

/// The annotation list stored next to the video (`<name>.annotations.json`).
#[tauri::command]
pub async fn recorder_annotations_list(app: State<'_, App>, path: String) -> R<Vec<Annotation>> {
    enabled(&app)?;
    let p = video_path(&path)?;
    annotations::load(&p).await.map_err(e)
}

/// Replace the whole list (the UI edits locally, then writes back once).
/// Empty ids get a fresh one; the list comes back sorted by start time.
#[tauri::command]
pub async fn recorder_annotations_write(app: State<'_, App>, path: String, anns: Vec<Annotation>) -> R<Vec<Annotation>> {
    enabled(&app)?;
    let p = video_path(&path)?;
    let mut anns = anns;
    for a in &mut anns {
        if a.id.trim().is_empty() {
            a.id = annotations::new_id();
        }
        a.start_ms = a.start_ms.max(0);
    }
    anns.sort_by_key(|a| a.start_ms);
    annotations::save(&p, &anns).await.map_err(e)?;
    Ok(anns)
}

/// Copy the annotations JSON to a user-picked location (share/backup).
#[tauri::command]
pub async fn recorder_annotations_export(app: State<'_, App>, handle: tauri::AppHandle, path: String) -> R<Option<String>> {
    enabled(&app)?;
    let p = video_path(&path)?;
    let anns = annotations::load(&p).await.map_err(e)?;
    if anns.is_empty() {
        return Err(tr!("No annotations yet"));
    }
    let src = annotations::file_path(&p);
    let suggested = src.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "annotations.json".into());
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    handle
        .dialog()
        .file()
        .set_title(tr!("Export annotations"))
        .set_file_name(suggested)
        .add_filter(tr!("Annotations§file type in the annotations file picker"), &["json"])
        .save_file(move |f| {
            let _ = tx.send(f);
        });
    let Some(f) = rx.await.map_err(e)? else { return Ok(None) };
    let dst = f.into_path().map_err(e)?;
    tokio::fs::copy(&src, &dst).await.map_err(e)?;
    Ok(Some(dst.display().to_string()))
}

/// Import an annotations JSON picked by the user; replaces the video's list.
#[tauri::command]
pub async fn recorder_annotations_import(app: State<'_, App>, handle: tauri::AppHandle, path: String) -> R<Vec<Annotation>> {
    enabled(&app)?;
    let p = video_path(&path)?;
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    handle
        .dialog()
        .file()
        .set_title(tr!("Choose an annotations file"))
        .add_filter(tr!("Annotations§file type in the annotations file picker"), &["json"])
        .pick_file(move |f| {
            let _ = tx.send(f);
        });
    let Some(f) = rx.await.map_err(e)? else { return Ok(Vec::new()) };
    let src = f.into_path().map_err(e)?;
    let mut anns = annotations::parse_file(&src).await.map_err(e)?;
    for a in &mut anns {
        if a.id.trim().is_empty() {
            a.id = annotations::new_id();
        }
        a.start_ms = a.start_ms.max(0);
    }
    anns.sort_by_key(|a| a.start_ms);
    annotations::save(&p, &anns).await.map_err(e)?;
    Ok(anns)
}

/// Re-encode the video with its annotations burned in (drawtext/drawbox), then import
/// the result into the library. Runs as a tracked task so progress shows in Downloads.
#[tauri::command]
pub async fn recorder_export_annotated(app: State<'_, App>, path: String) -> R<Value> {
    enabled(&app)?;
    let p = video_path(&path)?;
    let Some(out) = export_annotated_one(&app.core, &p).await.map_err(e)? else {
        return Err(tr!("No annotations to burn in"));
    };
    let nid = app.core.import_file(&out, None, None).await.map_err(e)?;
    Ok(json!({"path": out, "assetId": nid}))
}

/// One file through the annotation burn. `Ok(None)` = the video has no annotations
/// (the single-item command reports that as an error; batch counts it as skipped).
async fn export_annotated_one(core: &Core, p: &std::path::Path) -> anyhow::Result<Option<PathBuf>> {
    let anns = annotations::load(p).await?;
    let vf = nexusvl_recorder::annotation_filter_chain(&anns);
    if vf.is_empty() {
        return Ok(None);
    }
    let c2 = core.clone();
    let p2 = p.to_path_buf();
    let out = core
        .run_task("annotate", tr!("Video with annotations"), None, |rep| async move {
            let tools = c2.toolbox();
            let o = nexusvl_core::ffmpeg::burn_filters(&tools, &p2, &vf, |x| rep.pct(x)).await?;
            Ok(json!(o))
        })
        .await?;
    Ok(Some(serde_json::from_value(out)?))
}

/// R4 (ARCH-wrecr4design §4.2, FORGE cut): burn annotations via ASS/libass.
/// Project recordings (`projects/<id>/screen.mp4` + `annotations.json`) use
/// the normalized timed doc; everything else falls back to the legacy
/// pixel-space list converted through the same doc. The `.ass` is written as
/// `annotations.ass` inside the project dir (canonical artifact name) or a
/// temp file for flat videos.
#[tauri::command]
pub async fn recorder_export_annotations(app: State<'_, App>, path: String) -> R<Value> {
    enabled(&app)?;
    let p = video_path(&path)?;
    let Some((out, skipped)) = export_annotations_one(&app.core, &p).await.map_err(e)? else {
        return Err(tr!("No annotations to burn in"));
    };
    let nid = app.core.import_file(&out, None, None).await.map_err(e)?;
    Ok(json!({"path": out, "assetId": nid, "skippedAnnotations": skipped}))
}

/// Resolve video pixel size + duration for ASS PlayRes/timing: project
/// manifest/meta first (no probe needed), ffprobe as the universal fallback.
async fn ass_geometry(core: &Core, p: &std::path::Path) -> (u32, u32, i64) {
    let dir = p.parent();
    let mut w = 0u32;
    let mut h = 0u32;
    let mut dur_ms = 0i64;
    if let Some(d) = dir {
        // project.json → capture.{width,height} + timeline.durationMs
        if let Ok(v) = std::fs::read(d.join("project.json"))
            .map(|b| serde_json::from_slice::<serde_json::Value>(&b))
        {
            if let Ok(v) = v {
                w = v.pointer("/capture/width").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                h = v.pointer("/capture/height").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
                dur_ms = v.pointer("/timeline/durationMs").and_then(|x| x.as_i64()).unwrap_or(0);
            }
        }
        // meta.json → width/height/durationSeconds
        if w == 0 || h == 0 || dur_ms == 0 {
            if let Ok(v) = std::fs::read(d.join("meta.json"))
                .map(|b| serde_json::from_slice::<serde_json::Value>(&b))
            {
                if let Ok(v) = v {
                    if w == 0 { w = v.get("width").and_then(|x| x.as_u64()).unwrap_or(0) as u32; }
                    if h == 0 { h = v.get("height").and_then(|x| x.as_u64()).unwrap_or(0) as u32; }
                    if dur_ms == 0 {
                        dur_ms = (v.get("durationSeconds").and_then(|x| x.as_f64()).unwrap_or(0.0) * 1000.0) as i64;
                    }
                }
            }
        }
    }
    if w == 0 || h == 0 || dur_ms == 0 {
        if let Ok(probe) = nexusvl_core::ffmpeg::probe(&core.toolbox(), p).await {
            if w == 0 { w = probe.width.unwrap_or(0); }
            if h == 0 { h = probe.height.unwrap_or(0); }
            if dur_ms == 0 { dur_ms = (probe.duration.unwrap_or(0.0) * 1000.0) as i64; }
        }
    }
    (w, h, dur_ms)
}

/// One file through the ASS annotation burn. `Ok(None)` = nothing drawable.
/// The `usize` is the count of doc items the ASS export can't render
/// (highlight/arrow) — surfaced to the caller as `skippedAnnotations`
/// (CODEX R4 MED-5).
async fn export_annotations_one(core: &Core, p: &std::path::Path) -> anyhow::Result<Option<(PathBuf, usize)>> {
    use nexusvl_recorder::project::{AnnotationDocument, ProjectAnnotationKind};

    let dir = p.parent().map(|d| d.to_path_buf());
    // Project annotations.json (normalized doc) wins; the legacy per-video
    // list is the fallback, converted to the same doc shape.
    let mut doc: Option<AnnotationDocument> = None;
    let mut project_mode = false;
    if let Some(d) = &dir {
        let ap = d.join("annotations.json");
        if ap.is_file() {
            match std::fs::read(&ap).map(|b| serde_json::from_slice::<AnnotationDocument>(&b)) {
                Ok(Ok(d2)) if !d2.items.is_empty() => {
                    doc = Some(d2);
                    project_mode = true;
                }
                Ok(Ok(_)) => {} // empty project doc → try legacy below
                Ok(Err(err)) => tracing::warn!("annotations.json parse failed: {err}"),
                Err(err) => tracing::warn!("annotations.json read failed: {err}"),
            }
        }
    }
    let (w, h, dur_ms) = ass_geometry(core, p).await;
    // Zero geometry → PlayRes 2x2 / 1ms timings would silently burn garbage
    // (CODEX R4 MED-4). Error instead of emitting a broken ASS.
    if w == 0 || h == 0 || dur_ms <= 0 {
        anyhow::bail!("cannot determine video geometry for annotation burn");
    }
    if doc.is_none() {
        let legacy = annotations::load(p).await?;
        if legacy.is_empty() {
            return Ok(None);
        }
        doc = Some(AnnotationDocument::from_legacy(&legacy, w.max(2), h.max(2)));
    }
    let doc = doc.unwrap();
    let skipped = nexusvl_recorder::unrenderable_count(&doc);
    if skipped > 0 {
        tracing::warn!("annotation export skips {skipped} unsupported item(s) (highlight/arrow)");
    }
    if !doc.items.iter().any(|i| matches!(i.kind, ProjectAnnotationKind::Text | ProjectAnnotationKind::Box)) {
        anyhow::bail!("annotations contain only unsupported kinds (highlight/arrow)");
    }
    let ass = nexusvl_recorder::annotations_to_ass(&doc, w.max(2), h.max(2), dur_ms.max(1));
    // ASS artifact: canonical name inside project dirs, temp file elsewhere.
    let ass_path = if project_mode {
        dir.unwrap().join("annotations.ass")
    } else {
        let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "annotations".into());
        std::env::temp_dir().join(format!("nexusvl-{stem}-{}.ass", nexusvl_core::util::now_ms()))
    };
    std::fs::write(&ass_path, ass)?;

    let c2 = core.clone();
    let p2 = p.to_path_buf();
    let a2 = ass_path.clone();
    let out = core
        .run_task("annotate", tr!("Video with annotations"), None, |rep| async move {
            let tools = c2.toolbox();
            let o = nexusvl_core::ffmpeg::burn_subtitles(&tools, &p2, &a2, |x| rep.pct(x)).await?;
            Ok(json!(o))
        })
        .await?;
    if !project_mode {
        let _ = std::fs::remove_file(&ass_path);
    }
    let out_path: PathBuf = serde_json::from_value(out)?;
    Ok(Some((out_path, skipped)))
}

/// W-REC-R3-CAMERA (ARCH-wrecr3design §1.4): ingest a camera artifact into a
/// recording project — normalize to canonical faststart H.264 `camera.mp4`,
/// then index it in `project.json` (`files.camera`, `capturedCamera`) and
/// stamp `meta.json` (`cameraOffsetMs`, `cameraFile`, `cameraOriginalFile`,
/// `cameraNormalized`).
///
/// `path` locates the project: a project dir, its `project.json`, or any file
/// inside it (e.g. `screen.mp4`). `project_id` selects a project under the
/// recordings root directly and takes precedence over `path`. `source` is an
/// optional explicit camera file (webm/mp4/…); without it the standard
/// `camera.*` candidates inside the project dir are scanned. Idempotent: a
/// healthy `camera.mp4` already in place is a no-op.
#[tauri::command]
pub async fn recorder_camera_ingest(
    app: State<'_, App>,
    path: String,
    camera_offset_ms: Option<i64>,
    source: Option<String>,
    project_id: Option<String>,
) -> R<Value> {
    enabled(&app)?;
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);

    // Resolve (store, id, dir): explicit id wins; otherwise `path` must point
    // into a `<root>/projects/<id>/` dir. The id always goes through
    // `ProjectStore::project_dir` (validate_id) so traversal ids are rejected.
    let (store, id, dir) = if let Some(id) = project_id {
        let dir = store.project_dir(&id).map_err(e)?;
        (store, id, dir)
    } else {
        let p = PathBuf::from(&path);
        let dir = if p.is_dir() {
            p
        } else {
            p.parent().map(|d| d.to_path_buf()).unwrap_or_default()
        };
        if !dir.join("project.json").is_file() {
            return Err(tr!("Not a recording project: {path}", path = path));
        }
        // <root>/projects/<id>
        let id = dir
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let root = dir
            .parent()
            .filter(|p| p.file_name().map(|n| n == "projects").unwrap_or(false))
            .and_then(|p| p.parent())
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| recordings_root.clone());
        let store = nexusvl_recorder::project::ProjectStore::new(root);
        // Re-derive dir from the validated id — never trust the raw path.
        let dir = store.project_dir(&id).map_err(e)?;
        (store, id, dir)
    };
    if !dir.is_dir() {
        return Err(tr!("Recording project not found: {path}", path = path));
    }
    // Containment: the resolved project dir must live under its store root
    // `<root>/projects/<id>` — canon-check blocks symlink/`..` escapes.
    {
        let canon_dir = dir.canonicalize().unwrap_or_else(|_| dir.clone());
        let canon_root = dir
            .parent()
            .and_then(|p| p.parent())
            .map(|p| p.canonicalize().unwrap_or_else(|_| p.to_path_buf()))
            .unwrap_or_else(|| dir.clone());
        if !canon_dir.starts_with(&canon_root) {
            return Err(tr!("Recording project is outside the recordings root: {path}", path = path));
        }
    }

    // `source` is an arbitrary user-picked camera file: require an existing
    // file with a video extension so the command can't be aimed at arbitrary
    // paths on disk (W-REC desktop review HIGH-2).
    const CAMERA_EXTS: &[&str] = &["mp4", "m4v", "mov", "webm", "mkv", "avi"];
    let src = match &source {
        Some(s) => {
            let p = PathBuf::from(s);
            let ok_ext = p.extension().and_then(|x| x.to_str()).map(|x| CAMERA_EXTS.contains(&x.to_ascii_lowercase().as_str())).unwrap_or(false);
            if !ok_ext || !p.is_file() {
                return Err(tr!("Camera source must be a video file: {path}", path = s));
            }
            Some(p)
        }
        None => None,
    };
    let tools = nexusvl_recorder::camera::CameraTools {
        ffmpeg: app.core.toolbox().path(nexusvl_core::tools::Tool::Ffmpeg).map_err(e)?,
        ffprobe: app.core.toolbox().path(nexusvl_core::tools::Tool::Ffprobe).ok(),
    };
    let ing = nexusvl_recorder::camera::ingest_camera(
        &tools,
        &dir,
        src.as_deref(),
        camera_offset_ms,
    )
    .await
    .map_err(e)?;

    let file_name = ing
        .camera_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "camera.mp4".into());
    store
        .attach_camera(
            &id,
            &file_name,
            Some(&ing.source_name),
            true,
            ing.offset_ms,
        )
        .map_err(e)?;

    Ok(json!({
        "projectId": id,
        "camera": ing.camera_path,
        "source": ing.source_name,
        "transcoded": ing.transcoded,
        "cameraOffsetMs": ing.offset_ms,
    }))
}

/// Batch variant of `recorder_export_annotated`: burn annotations into each listed
/// recording, sequential (each file is its own tracked task, like convert-many).
/// Recordings without annotations are counted as `skipped`, per-file failures as
/// `errors` — one bad file doesn't stop the rest. Returns
/// `{exported, skipped, errors:[{path,error}]}`.
#[tauri::command]
pub async fn recorder_export_annotated_many(app: State<'_, App>, paths: Vec<String>) -> R<Value> {
    enabled(&app)?;
    batch_export(&app.core, paths, BatchKind::Annotated).await
}

#[derive(Clone, Copy)]
enum BatchKind {
    Subtitled,
    Annotated,
}

/// Shared loop for the `*_many` export commands: validate each path is a real
/// recording file, run the matching per-file export (returns `Ok(None)` for
/// "nothing to do"), import each produced file into the library, collect
/// per-file outcomes. One bad file doesn't stop the rest.
async fn batch_export(core: &Core, paths: Vec<String>, kind: BatchKind) -> R<Value> {
    let mut exported = 0usize;
    let mut skipped = 0usize;
    let mut errors = Vec::new();
    for s in paths {
        let p = PathBuf::from(&s);
        let bad = if !p.is_file() {
            Some(tr!("The file is no longer there: {path}", path = p.display()))
        } else if !recorder::is_recording_path(&core.lib, &p).unwrap_or(false) {
            Some(tr!("Not a screen recording: {path}", path = p.display()))
        } else {
            None
        };
        if let Some(msg) = bad {
            errors.push(json!({"path": s, "error": msg}));
            continue;
        }
        let one = match kind {
            BatchKind::Subtitled => export_subtitled_one(core, &p).await,
            BatchKind::Annotated => export_annotated_one(core, &p).await,
        };
        match one {
            Ok(Some(out)) => match core.import_file(&out, None, None).await {
                Ok(_) => exported += 1,
                Err(err) => errors.push(json!({"path": s, "error": err.to_string()})),
            },
            Ok(None) => skipped += 1,
            Err(err) => errors.push(json!({"path": s, "error": err.to_string()})),
        }
    }
    Ok(json!({"exported": exported, "skipped": skipped, "errors": errors}))
}

/// Title from a sibling `project.json` manifest (R4 project layout), if any.
fn project_title(path: &std::path::Path) -> Option<String> {
    let manifest = path.parent()?.join("project.json");
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(manifest).ok()?).ok()?;
    v.get("title")?.as_str().map(str::to_string).filter(|s| !s.is_empty())
}

/// Derived project flags for a `ScreenRecording` row being written:
/// `(has_camera, thumbnail)` from the sibling project manifest, `(false, None)`
/// for flat recordings. `list_recordings` recomputes these at read time anyway
/// — this just keeps the in-memory value honest for immediate consumers.
fn project_derived(path: &std::path::Path) -> (bool, Option<PathBuf>) {
    recorder::project_index(path)
        .map(|i| (i.has_camera, i.thumbnail))
        .unwrap_or((false, None))
}

/// Shared tail of `recorder_stop` and a future auto-import: probe + library insert + row.
/// Returns (asset_id, error_text) — never fails hard so the recording isn't lost.
async fn import_recording(app: &App, path: &std::path::Path, rec_id: &str) -> (Option<i64>, Option<String>) {
    if !path.is_file() {
        return (None, Some(tr!("The file is no longer there: {path}", path = path.display())));
    }
    // R4 project layout names the video `screen.mp4` — prefer the manifest's
    // human title ("Recording 2026-12-01 12:00") over the generic stem.
    let title = project_title(path).or_else(|| path.file_stem().map(|s| s.to_string_lossy().to_string()));
    match app.core.import_file(path, None, title.clone()).await {
        Ok(id) => {
            if let Ok(Some(a)) = app.core.lib.get(id) {
                let (has_camera, thumbnail) = project_derived(path);
                let _ = recorder::remember_recording(
                    &app.core.lib,
                    &ScreenRecording {
                        id: 0,
                        path: path.to_path_buf(),
                        asset_id: Some(id),
                        title: title.unwrap_or_else(|| a.title.clone()),
                        started_at: nexusvl_core::util::now_ms(),
                        duration_ms: (a.duration.unwrap_or(0.0) * 1000.0) as i64,
                        bytes: a.bytes as i64,
                        has_subtitles: recorder::has_subtitles(path),
                        has_camera,
                        thumbnail,
                        project_id: None,
                    },
                );
            }
            (Some(id), None)
        }
        Err(err) => {
            // Keep the row anyway (asset_id NULL) so the file shows up on the Record page.
            let (has_camera, thumbnail) = project_derived(path);
            let _ = recorder::remember_recording(
                &app.core.lib,
                &ScreenRecording {
                    id: 0,
                    path: path.to_path_buf(),
                    asset_id: None,
                    title: title.unwrap_or_else(|| rec_id.to_string()),
                    started_at: nexusvl_core::util::now_ms(),
                    duration_ms: 0,
                    bytes: std::fs::metadata(path).map(|m| m.len() as i64).unwrap_or(0),
                    has_subtitles: recorder::has_subtitles(path),
                    has_camera,
                    thumbnail,
                    project_id: None,
                },
            );
            (None, Some(err.to_string()))
        }
    }
}

// ---------- Subtitles (M3) ----------

/// Transcribe a recording with the local speech-recognition component
/// (faster-whisper — the same pipeline the library's subtitle flow uses; the model
/// downloads on first use). Writes `<name>.srt` and `<name>.vtt` next to the video
/// and stores the plain text in the library item's `transcript` field, which is
/// already part of full-text search (`assets_fts`). Runs as a tracked task so
/// progress shows in Downloads. `lang`: optional language code ("" / None = auto).
#[tauri::command]
pub async fn recorder_transcribe(app: State<'_, App>, path: String, lang: Option<String>) -> R<Value> {
    enabled(&app)?;
    let p = video_path(&path)?;
    let asset_id = recorder::asset_id_for_path(&app.core.lib, &p).map_err(e)?;
    let model = app.core.settings().whisper_model;
    let lang = lang.map(|l| l.trim().to_string()).filter(|l| !l.is_empty());
    let core = app.core.clone();
    let c2 = core.clone();
    let p2 = p.clone();
    let lang2 = lang.clone();
    let model2 = model.clone();
    let title = tr!("Transcribing recording…");
    let out = core
        .run_task("transcribe", title, None, |rep| async move {
            let (cues, language) = nexusvl_core::subtitle::whisper(&c2, &p2, lang2.as_deref(), &model2, |x| rep.pct(x)).await?;
            if cues.is_empty() {
                anyhow::bail!(tr!("Speech recognition found no speech in this recording"));
            }
            // Both common formats next to the video; unique_path keeps a re-run from clobbering.
            let (srt, _) = nexusvl_core::subtitle::render(&cues, "srt")?;
            let srt_path = nexusvl_core::util::unique_path(nexusvl_core::recorder::subtitle_paths(&p2).0);
            tokio::fs::write(&srt_path, srt).await?;
            let vtt_path = nexusvl_core::util::unique_path(nexusvl_core::recorder::subtitle_paths(&p2).1);
            tokio::fs::write(&vtt_path, nexusvl_core::subtitle::to_vtt(&cues)).await?;
            if let Some(id) = asset_id {
                c2.lib.set_transcript(id, &nexusvl_core::subtitle::to_txt(&cues))?;
                c2.emit_library();
            }
            Ok(json!({
                "srt": srt_path, "vtt": vtt_path, "lang": language,
                "cues": cues.len(), "assetId": asset_id,
            }))
        })
        .await
        .map_err(e)?;
    Ok(out)
}

/// Burn the recording's subtitles into the video (SRT preferred, VTT fallback) and
/// import the result into the library — same tracked-task flow as the annotation
/// export. Errors clearly when transcription hasn't run yet.
#[tauri::command]
pub async fn recorder_export_subtitled(app: State<'_, App>, path: String) -> R<Value> {
    enabled(&app)?;
    let p = video_path(&path)?;
    let Some(out) = export_subtitled_one(&app.core, &p).await.map_err(e)? else {
        return Err(tr!("No subtitles next to the video — run Transcribe first"));
    };
    let nid = app.core.import_file(&out, None, None).await.map_err(e)?;
    Ok(json!({"path": out, "assetId": nid}))
}

/// One file through the subtitle burn. `Ok(None)` = no `.srt`/`.vtt` next to the
/// video (single command reports that as an error; batch counts it as skipped).
async fn export_subtitled_one(core: &Core, p: &std::path::Path) -> anyhow::Result<Option<PathBuf>> {
    let (srt, vtt) = recorder::subtitle_paths(p);
    let subs = if srt.is_file() {
        srt
    } else if vtt.is_file() {
        vtt
    } else {
        return Ok(None);
    };
    let c2 = core.clone();
    let p2 = p.to_path_buf();
    let out = core
        .run_task("burn-subs", tr!("Video with subtitles"), None, |rep| async move {
            let tools = c2.toolbox();
            let o = nexusvl_core::ffmpeg::burn_subtitles(&tools, &p2, &subs, |x| rep.pct(x)).await?;
            Ok(json!(o))
        })
        .await?;
    Ok(Some(serde_json::from_value(out)?))
}

/// Batch variant of `recorder_export_subtitled`: burn subtitles into each listed
/// recording, sequential per-file tracked tasks. Recordings without subtitles are
/// `skipped`, failures are `errors`. Returns `{exported, skipped, errors}`.
#[tauri::command]
pub async fn recorder_export_subtitled_many(app: State<'_, App>, paths: Vec<String>) -> R<Value> {
    enabled(&app)?;
    batch_export(&app.core, paths, BatchKind::Subtitled).await
}

// ---------- Batch delete (W-REC-BATCH) ----------

/// Remove recordings from the library in bulk. `trash_files` picks the semantics:
/// - true  → move the video (and its `.srt`/`.vtt`/`.annotations.json` sidecars) to
///   the system Trash, remove the linked library asset, delete the recording row.
/// - false → remove only the library asset and detach the recording row
///   (`asset_id = NULL`): the file stays on disk and the row keeps the import scan
///   from re-importing it — same state as a recording whose import failed.
/// Per-file failures are collected, not fatal. Returns `{removed, errors}`.
#[tauri::command]
pub async fn recorder_delete_many(app: State<'_, App>, paths: Vec<String>, trash_files: bool) -> R<Value> {
    enabled(&app)?;
    let mut removed = 0usize;
    let mut errors = Vec::new();
    for s in paths {
        let p = PathBuf::from(&s);
        let res = delete_one(&app, &p, trash_files).await;
        match res {
            Ok(()) => removed += 1,
            Err(msg) => errors.push(json!({"path": s, "error": msg})),
        }
    }
    if removed > 0 {
        app.core.emit_library();
    }
    Ok(json!({"removed": removed, "errors": errors}))
}

async fn delete_one(app: &App, p: &std::path::Path, trash_files: bool) -> Result<(), String> {
    if !p.is_file() {
        return Err(tr!("The file is no longer there: {path}", path = p.display()));
    }
    if !recorder::is_recording_path(&app.core.lib, p).map_err(e)? {
        return Err(tr!("Not a screen recording: {path}", path = p.display()));
    }
    let asset_id = recorder::asset_id_for_path(&app.core.lib, p).map_err(e)?;
    if trash_files {
        // Video first, then the small sidecars next to it.
        let mut victims = vec![p.to_path_buf()];
        let (srt, vtt) = recorder::subtitle_paths(p);
        victims.extend([srt, vtt, annotations::file_path(p)]);
        tokio::task::spawn_blocking(move || -> Result<(), String> {
            for v in victims.iter().filter(|v| v.is_file()) {
                crate::library_cmds::move_to_trash(v).map_err(crate::library_cmds::trash_error)?;
            }
            Ok(())
        })
        .await
        .map_err(e)??;
    }
    if let Some(id) = asset_id {
        if let Ok(Some(a)) = app.core.lib.get(id) {
            crate::library_cmds::drop_thumb(app, &a);
            app.core.lib.remove(id).map_err(e)?;
        }
    }
    if trash_files {
        recorder::forget_recording(&app.core.lib, p).map_err(e)?;
    } else {
        recorder::unlink_recording(&app.core.lib, p).map_err(e)?;
    }
    Ok(())
}

// ---- W-REC-R0/R1: native capture contract ------------------------------------
//
// `recorder_sources`/`recorder_config` expose the capture contract. With the
// `native-recorder` feature on a supported platform they return live backend
// data (WGC displays/windows, cpal mics); otherwise the R0 stub shape
// (`supported:false`, empty lists) — callers must treat that as "native
// capture unavailable", not an error. Both are gated by `recorder_enabled`.

/// Spec sanity checks shared by `recorder_config` (pure validation) and the
/// native branch of `recorder_start` (the sidecar path stays unvalidated, as
/// before — the sidecar owns its own spec handling).
fn validate_spec(spec: &RecordingSpec) -> R<()> {
    if spec.schema_version > SCHEMA_VERSION {
        return Err(e(format!(
            "unsupported recording spec schema v{} (max v{})",
            spec.schema_version,
            SCHEMA_VERSION
        )));
    }
    if let Some(c) = spec.area {
        if c.w <= 0.0 || c.h <= 0.0 || !c.w.is_finite() || !c.h.is_finite() {
            return Err(e("invalid capture area"));
        }
    }
    if spec.fps > 240 {
        return Err(e("fps above 240 is not supported"));
    }
    if spec.replay_buffer_seconds > 3600 {
        return Err(e("replay buffer above 1 hour is not supported"));
    }
    Ok(())
}

/// `{supported, native, backend?, permissions?, sources, devices, microphones, hasPermission?}`
/// for the source picker. `permissions` is the additive W-REC-PERM-IMPL
/// snapshot; old consumers ignoring it are unaffected.
#[tauri::command]
pub async fn recorder_sources(app: State<'_, App>) -> R<Value> {
    enabled(&app)?;
    // WGC source + audio-device enumeration blocks for tens of ms — run
    // it on the blocking pool, never the main thread (W-070.21).
    let backend = crate::recorder_native::backend();
    tauri::async_runtime::spawn_blocking(move || {
    if let Some(backend) = backend {
        let snap = crate::recorder_native::permission_snapshot();
        let mut sources = backend.list_sources(false).unwrap_or_default();
        // Source-level availability mirrors the snapshot: when screen capture
        // can't proceed every source is gated the same way (per-source picker
        // states arrive with the Linux portal backend).
        if !snap.has_permission {
            for s in &mut sources {
                s.available = false;
                s.availability = nexusvl_recorder::SourceAvailability::RequiresPermission;
                s.reason = Some("screen capture permission required".into());
            }
        }
        return Ok(json!({
            "supported": true,
            "native": true,
            "backend": backend.name(),
            "hasPermission": backend.has_permission(),
            "permissions": snap,
            "sources": sources,
            "devices": backend.list_devices().unwrap_or_default(),
            "microphones": backend.list_microphones().unwrap_or_default(),
        }));
    }
    Ok(json!({
        "supported": false,
        "native": false,
        "hasPermission": false,
        "permissions": crate::recorder_native::permission_snapshot(),
        "sources": [],
        "devices": [],
        "microphones": [],
    }))
    })
    .await
    .map_err(|err| err.to_string())?
}

// ---------- Permissions (W-REC-PERM-IMPL, ARCH-wrecpermimpl §3) ----------

fn perm_value(snap: nexusvl_recorder::RecorderPermissionSnapshot) -> Value {
    serde_json::to_value(snap).unwrap_or(Value::Null)
}

/// Preflight snapshot for the recorder panel — same payload as
/// `recorder_sources.permissions`, callable on its own.
#[tauri::command]
pub fn recorder_permissions(app: State<'_, App>) -> R<Value> {
    enabled(&app)?;
    Ok(perm_value(crate::recorder_native::permission_snapshot()))
}

/// Request screen-capture permission. Windows/WGC has no OS prompt — returns
/// the unchanged snapshot. macOS (when the SCK backend lands) will trigger
/// the TCC prompt here; Linux consent lives in the portal picker at start.
#[tauri::command]
pub fn recorder_request_screen_permission(app: State<'_, App>) -> R<Value> {
    enabled(&app)?;
    Ok(perm_value(crate::recorder_native::permission_snapshot()))
}

/// Request/probe microphone access. Where a backend exists we do a cheap
/// enumeration probe; a failure is reported as `unknown` + `detail` (an
/// enumeration error is not proof of a privacy denial — the honest state).
#[tauri::command]
pub async fn recorder_request_microphone_permission(app: State<'_, App>) -> R<Value> {
    enabled(&app)?;
    // list_microphones enumerates audio devices — blocking pool (W-070.21).
    tauri::async_runtime::spawn_blocking(|| {
        let mut snap = crate::recorder_native::permission_snapshot();
        if let Some(b) = crate::recorder_native::backend() {
            if let Err(err) = b.list_microphones() {
                snap.microphone.detail = Some(format!("microphone probe failed: {err}"));
            }
        }
        Ok::<_, String>(perm_value(snap))
    })
    .await
    .map_err(|err| err.to_string())?
}

/// Open the OS privacy/settings page for a permission kind. Returns
/// `{ok:false}` where the platform has no deep link (Linux DE-dependent).
fn open_privacy_settings(url: Option<&str>) -> Value {
    let ok = url
        .map(|u| tauri_plugin_opener::open_url(u, None::<&str>).is_ok())
        .unwrap_or(false);
    json!({ "ok": ok })
}

#[tauri::command]
pub fn recorder_open_screen_recording_settings(app: State<'_, App>) -> R<Value> {
    enabled(&app)?;
    let url = if cfg!(target_os = "macos") {
        Some("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture")
    } else if cfg!(target_os = "windows") {
        Some("ms-settings:privacy-graphics-capture")
    } else {
        None
    };
    Ok(open_privacy_settings(url))
}

#[tauri::command]
pub fn recorder_open_microphone_settings(app: State<'_, App>) -> R<Value> {
    enabled(&app)?;
    let url = if cfg!(target_os = "macos") {
        Some("x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone")
    } else if cfg!(target_os = "windows") {
        Some("ms-settings:privacy-microphone")
    } else {
        None
    };
    Ok(open_privacy_settings(url))
}

/// Camera privacy page — R3 placeholder per spec §3.5 (may report unsupported).
#[tauri::command]
pub fn recorder_open_camera_settings(app: State<'_, App>) -> R<Value> {
    enabled(&app)?;
    let url = if cfg!(target_os = "macos") {
        Some("x-apple.systempreferences:com.apple.preference.security?Privacy_Camera")
    } else if cfg!(target_os = "windows") {
        Some("ms-settings:privacy-webcam")
    } else {
        None
    };
    Ok(open_privacy_settings(url))
}

/// Relaunch the app — required on macOS for screen/mic TCC grants to take
/// effect. Other platforms report `{ok:false}` (no restart needed there).
#[tauri::command]
pub fn recorder_relaunch(app: tauri::AppHandle) -> R<Value> {
    #[cfg(target_os = "macos")]
    {
        app.restart();
        return Ok(json!({ "ok": true }));
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        Ok(json!({ "ok": false }))
    }
}

/// Validate a [`RecordingSpec`] against the native capture contract and return
/// the resolved `CaptureConfig`. Pure validation — no capture is started.
#[tauri::command]
pub fn recorder_config(app: State<'_, App>, spec: Option<RecordingSpec>) -> R<Value> {
    enabled(&app)?;
    let spec = spec.unwrap_or_default();
    validate_spec(&spec)?;
    let cfg = spec.capture_config();
    Ok(json!({
        "ok": true,
        "schemaVersion": spec.schema_version,
        "native": crate::recorder_native::backend().is_some(),
        "config": serde_json::to_value(&cfg).unwrap_or(Value::Null),
    }))
}

// ---------------------------------------------------------------------------
// E5 media helpers: waveform peaks + filmstrip thumbnails (timeline UI).
// Both are cached/derived artifacts next to `layers.json` in the project
// dir; ffmpeg comes from the core toolbox like every other media command.
// ---------------------------------------------------------------------------

/// Resolve `file` (project-relative, e.g. `"media/broll.mp4"`) inside the
/// project dir, rejecting traversal/absolute paths.
fn project_media_path(dir: &std::path::Path, file: &str) -> Result<PathBuf, String> {
    let rel = PathBuf::from(file);
    let bad = rel.is_absolute()
        || rel
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir | std::path::Component::RootDir | std::path::Component::Prefix(_)));
    if bad || file.is_empty() {
        return Err(format!("invalid media path: {file}"));
    }
    Ok(dir.join(rel))
}

/// Waveform peaks for one project media file. Cached in
/// `<project_dir>/waveform.json` keyed by the project-relative path —
/// repeat calls are free until the file changes (mtime invalidates).
#[tauri::command]
pub async fn recorder_project_waveform(
    app: State<'_, App>,
    project_id: String,
    file: String,
) -> R<Value> {
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
    let dir = store.project_dir(&project_id).map_err(e)?;
    let media = project_media_path(&dir, &file).map_err(e)?;
    if !media.is_file() {
        return Err(e(format!("media file missing: {file}")));
    }
    let cache_path = dir.join("waveform.json");
    let mtime = std::fs::metadata(&media)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);

    // Cache hit: same file + unchanged mtime.
    if let Ok(raw) = std::fs::read(&cache_path) {
        if let Ok(cache) = serde_json::from_slice::<Value>(&raw) {
            if let Some(entry) = cache
                .get("files")
                .and_then(|f| f.get(&file))
                .filter(|e| e.get("mtime").and_then(Value::as_u64) == Some(mtime))
            {
                return Ok(json!({ "peaks": entry.get("peaks").cloned().unwrap_or(Value::Null), "cached": true }));
            }
        }
    }

    let ffmpeg = app.core.toolbox().path(nexusvl_core::tools::Tool::Ffmpeg).map_err(e)?;
    // peaks() spawns ffmpeg synchronously — off the async worker AND off
    // the main thread (sync commands run there; W-070.15 freeze).
    tauri::async_runtime::spawn_blocking(move || -> Result<Value, String> {
        let wp = nexusvl_editor_engine::media::waveform::peaks(&ffmpeg, &media, &file).map_err(e)?;
        let peaks_val = serde_json::to_value(&wp.peaks).unwrap_or(Value::Null);

        // Merge into waveform.json (read-modify-write; best-effort — a
        // corrupt cache is replaced, never fatal).
        let mut cache: Value = std::fs::read(&cache_path)
            .ok()
            .and_then(|r| serde_json::from_slice(&r).ok())
            .unwrap_or_else(|| json!({"version": 1, "files": {}}));
        if cache.get("files").is_none() {
            cache["files"] = json!({});
        }
        cache["files"][&file] = json!({
            "mtime": mtime,
            "blockMs": wp.block_ms,
            "peaks": peaks_val,
        });
        if let Ok(bytes) = serde_json::to_vec_pretty(&cache) {
            // Unique tmp name per call — a fixed `waveform.json.tmp`
            // raced between parallel cache writes (F-2).
            static CACHE_SEQ: AtomicU64 = AtomicU64::new(0);
            let seq = CACHE_SEQ.fetch_add(1, Ordering::Relaxed);
            let tmp = cache_path.with_extension(format!(
                "tmp-{}-{}",
                std::process::id(),
                seq
            ));
            if std::fs::write(&tmp, &bytes).is_ok() {
                let _ = std::fs::rename(&tmp, &cache_path);
            }
        }
        Ok(json!({ "peaks": peaks_val, "cached": false }))
    })
    .await
    .map_err(|err| err.to_string())?
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilmstripItem {
    pub file: String,
    pub src_in_ms: i64,
    pub src_out_ms: i64,
    #[serde(default)]
    pub count: Option<usize>,
}

/// Filmstrip thumbnails for timeline clips: `count` evenly spaced JPEG
/// frames (base64) per `{file, srcInMs, srcOutMs}` item, rendered on
/// demand — nothing is cached (clips change often; thumbs are cheap).
#[tauri::command]
pub async fn recorder_project_filmstrip(
    app: State<'_, App>,
    project_id: String,
    items: Vec<FilmstripItem>,
) -> R<Value> {
    use base64::Engine;
    const MAX_ITEMS: usize = 16;
    if items.len() > MAX_ITEMS {
        return Err(e(format!("too many filmstrip items (max {MAX_ITEMS})")));
    }
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
    let dir = store.project_dir(&project_id).map_err(e)?;
    let ffmpeg = app.core.toolbox().path(nexusvl_core::tools::Tool::Ffmpeg).map_err(e)?;
    // Unique tmp dir per call — a shared per-project dir let parallel
    // filmstrip requests delete each other's in-flight thumbnails (F-1).
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = std::env::temp_dir().join(format!(
        "nexusvl-filmstrip-{}-{}-{}",
        project_id,
        std::process::id(),
        seq
    ));
    let _ = std::fs::remove_dir_all(&tmp);

    // thumbnails() spawns ffmpeg synchronously per item — the whole batch
    // runs on the blocking pool, never on an async worker or the main
    // thread (sync commands run there; W-070.15 freeze).
    tauri::async_runtime::spawn_blocking(move || {
        let mut out = Vec::with_capacity(items.len());
        for (i, item) in items.iter().enumerate() {
            let entry = (|| -> std::result::Result<Value, String> {
                let media = project_media_path(&dir, &item.file)?;
                if !media.is_file() {
                    return Err(format!("media file missing: {}", item.file));
                }
                let out_dir = tmp.join(format!("{i}"));
                let files = nexusvl_editor_engine::media::filmstrip::thumbnails(
                    &ffmpeg,
                    &media,
                    item.src_in_ms,
                    item.src_out_ms,
                    item.count.unwrap_or(8),
                    160,
                    &out_dir,
                )
                .map_err(|err| err.to_string())?;
                let mut thumbs = Vec::with_capacity(files.len());
                for p in files {
                    let bytes = std::fs::read(&p).map_err(|e| e.to_string())?;
                    thumbs.push(base64::engine::general_purpose::STANDARD.encode(&bytes));
                }
                Ok(json!({ "file": item.file, "thumbs": thumbs }))
            })();
            match entry {
                Ok(v) => out.push(v),
                Err(msg) => out.push(json!({ "file": item.file, "error": msg })),
            }
        }
        let _ = std::fs::remove_dir_all(&tmp);
        Ok::<_, String>(json!({ "items": out }))
    })
    .await
    .map_err(|err| err.to_string())?
}

/// Scene-cut detection → timeline markers (W-070.20). Runs ffmpeg's scene
/// score over `file`, then appends `Scene N` markers to `layers.json` for
/// every cut not already within 500 ms of an existing marker (re-runs are
/// idempotent). Returns the cut list and how many markers were added.
/// `threshold` is the ffmpeg scene score 0..1 (default 0.4; lower = more cuts).
#[tauri::command]
pub async fn recorder_project_scene_markers(
    app: State<'_, App>,
    project_id: String,
    file: String,
    threshold: Option<f64>,
) -> R<Value> {
    let recordings_root = app.core.paths.movies.join("Recordings");
    let store = nexusvl_recorder::project::ProjectStore::new(&recordings_root);
    let dir = store.project_dir(&project_id).map_err(e)?;
    let media = project_media_path(&dir, &file).map_err(e)?;
    if !media.is_file() {
        return Err(e(format!("media file missing: {file}")));
    }
    let ffmpeg = app.core.toolbox().path(nexusvl_core::tools::Tool::Ffmpeg).map_err(e)?;
    let t = threshold.unwrap_or(0.4);
    // Full decode pass — off both the async worker and the main thread.
    let cuts = tauri::async_runtime::spawn_blocking(move || {
        nexusvl_editor_engine::media::scenes::scene_cuts(&ffmpeg, &media, t).map_err(e)
    })
    .await
    .map_err(|err| err.to_string())??;

    /// Marker JSON shape on the wire: {id, atMs, name} (camelCase).
    const DEDUP_MS: i64 = 500;
    let added = store
        .update_layers(&project_id, |doc| {
            let mut markers = doc
                .get("markers")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut taken: Vec<i64> = markers
                .iter()
                .filter_map(|m| m.get("atMs").and_then(Value::as_i64))
                .collect();
            let mut n = 0u32;
            for &ms in &cuts {
                if taken.iter().any(|&t| (t - ms).abs() < DEDUP_MS) {
                    continue;
                }
                taken.push(ms);
                n += 1;
                markers.push(json!({
                    "id": format!("mk_scene_{ms}"),
                    "atMs": ms,
                    // Marker names are document data (chapter titles), not UI
                    // strings — kept technical like the "Detached audio" layer.
                    "name": format!("Scene {n}"),
                }));
            }
            markers.sort_by_key(|m| m.get("atMs").and_then(Value::as_i64).unwrap_or(0));
            doc["markers"] = Value::Array(markers);
            Ok::<u32, String>(n)
        })
        .map_err(e)?;
    Ok(json!({ "cuts": cuts, "added": added, "threshold": t }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexusvl_core::{Options, Paths};

    /// Unique temp dir per test (no tempfile dep in this crate).
    fn tmpdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nexusvl-recscan-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    async fn test_core(root: &std::path::Path) -> Core {
        Core::open(Options { paths: Paths::portable(&root.join("home")), sidecar_dir: None, restore: false })
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn delete_detaches_row_and_asset_without_trashing() {
        let root = tmpdir("del");
        let core = test_core(&root).await;
        let app = crate::App { core: core.clone() };
        let dir = root.join("rec");
        std::fs::create_dir_all(&dir).unwrap();
        let vid = dir.join("clip.mp4");
        std::fs::write(&vid, b"fake video").unwrap();
        let asset_id = core
            .lib
            .add(&nexusvl_core::library::NewAsset {
                kind: "video".into(),
                title: "clip".into(),
                path: vid.clone(),
                ..Default::default()
            })
            .unwrap();
        recorder::remember_recording(
            &core.lib,
            &ScreenRecording {
                id: 0,
                path: vid.clone(),
                asset_id: Some(asset_id),
                title: "clip".into(),
                started_at: 1,
                duration_ms: 0,
                bytes: 4,
                has_subtitles: false,
                has_camera: false,
                thumbnail: None,
                project_id: None,
            },
        )
        .unwrap();

        // A file with no screen_recordings row is refused.
        let other = dir.join("other.mp4");
        std::fs::write(&other, b"x").unwrap();
        assert!(delete_one(&app, &other, false).await.is_err());

        // Remove-from-library (trash_files = false): asset gone, row kept but
        // detached so the import scan won't resurrect it, file untouched.
        delete_one(&app, &vid, false).await.unwrap();
        assert!(vid.is_file(), "the file stays on disk");
        assert!(recorder::is_recording_path(&core.lib, &vid).unwrap(), "row kept as a dedup marker");
        assert!(recorder::asset_id_for_path(&core.lib, &vid).unwrap().is_none(), "asset link cleared");
        assert!(core.lib.get(asset_id).unwrap().is_none(), "asset removed from the library");
    }

    /// W-REC-PERM-IMPL §4.2: start failures map onto structured codes.
    #[test]
    fn classify_start_error_maps_codes() {
        let spec = RecordingSpec::default();
        // Permission-ish failure + mic requested → microphone/open_settings.
        let e = anyhow::anyhow!("cpal default input open failed: access denied");
        let v = classify_start_error(&RecordingSpec { audio: true, ..Default::default() }, &e);
        assert_eq!(v["code"], "permission_denied");
        assert_eq!(v["permission"], "microphone");
        assert_eq!(v["recovery"], "open_settings");
        assert_eq!(v["platform"], crate::recorder_native::platform_name());
        // Same failure without mic → blamed on screen capture.
        let v = classify_start_error(&spec, &e);
        assert_eq!(v["permission"], "screen_capture");
        // Generic failure → internal with the chain as detail.
        let e = anyhow::anyhow!("ffmpeg spawn failed").context("encoder start");
        let v = classify_start_error(&spec, &e);
        assert_eq!(v["code"], "internal");
        assert!(v["detail"].as_str().unwrap().contains("encoder start"));
        // Double-start wording → busy.
        let v = classify_start_error(&spec, &anyhow::anyhow!("already recording"));
        assert_eq!(v["code"], "busy");
    }

    #[test]
    fn project_title_reads_sibling_manifest() {
        let dir = tmpdir("ptitle");
        let proj = dir.join("projects").join("rec_1");
        std::fs::create_dir_all(&proj).unwrap();
        let screen = proj.join("screen.mp4");
        std::fs::write(&screen, b"x").unwrap();
        // No manifest → None → caller falls back to file stem.
        assert!(project_title(&screen).is_none());
        std::fs::write(proj.join("project.json"), br#"{"schemaVersion":1,"title":"Recording 2026-12-01 12:00"}"#).unwrap();
        assert_eq!(project_title(&screen).as_deref(), Some("Recording 2026-12-01 12:00"));
        // Corrupt manifest → None, never an error.
        std::fs::write(proj.join("project.json"), b"{").unwrap();
        assert!(project_title(&screen).is_none());
    }

    #[test]
    fn srt_ts_parses_comma_and_dot_millis() {
        assert_eq!(srt_ts_ms("00:00:01,500"), Some(1500));
        assert_eq!(srt_ts_ms("01:02:03.250"), Some(3_723_250));
        assert_eq!(srt_ts_ms("0:00:00,005"), Some(5));
        assert_eq!(srt_ts_ms("bad"), None);
        assert_eq!(srt_ts_ms("00:00:01"), None);
    }

    #[test]
    fn parse_srt_reads_cues_and_skips_junk() {
        let srt = "1\n00:00:01,000 --> 00:00:02,500\nHello <i>world</i>\n\n\
                   NOTE a comment block\n\n\
                   2\n00:00:03,000 --> 00:00:04,000\nSecond &amp; line\\Nnext\n\n\
                   3\nnot-a-time --> nope\n\n\
                   4\n00:00:05,000 --> 00:00:05,000\nzero-length\n";
        let cues = parse_srt(srt);
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0]["startMs"], 1000);
        assert_eq!(cues[0]["endMs"], 2500);
        assert_eq!(cues[0]["text"], "Hello world");
        assert_eq!(cues[1]["text"], "Second & line\nnext");
    }
}
