//! `editor_preview_*` commands — E4D1 Tauri binding for engine
//! [`PreviewSession`] (ARCH-we4dspec §4).
//!
//! E4D1+E4D2 scope: session registry + full transport (open/play/pause/
//! seek/scrub/step/frame/state/stats/tick/resize/close), event drain to
//! `editor://preview/*`, the playback pump thread, and the native wgpu
//! surface path behind the desktop `preview` cargo feature (OFF by
//! default — no default-build regression). Without the feature,
//! `mode: "auto"/"native"` degrades to bitmap with an explicit warning;
//! the bitmap surface is debug-only and never parity truth.
//!
//! All session work is synchronous inside the command (Tauri runs
//! commands off the UI thread); the ffmpeg-feed decode is already
//! blocking inside the engine. No layout/timeline/overlay logic is
//! duplicated here — document resolution reuses the exact
//! `load_project`/`build_render_document` path `editor_export` uses.

use nexusvl_editor_engine::contract::build_render_document;
use nexusvl_editor_engine::document::{Canvas, RenderDocument};
use nexusvl_editor_engine::export::presets::find as find_preset;
use nexusvl_editor_engine::load_project;
use nexusvl_editor_engine::media::ffmpeg::Tools;
use nexusvl_editor_engine::preview::clock::{ClockState, PlaybackEvent};
use nexusvl_editor_engine::preview::session::{PreviewEvent, PreviewOpenRequest, PreviewSession};
use nexusvl_editor_engine::preview::surface::{BitmapSurface, PreviewSurface};
use nexusvl_recorder::project::ProjectStore;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager, State};

use crate::{e, App, R};
use nexusvl_core::tr;

/// Debounce window for `time_updated` events (spec §4.4).
const TIME_EVENT_DEBOUNCE: Duration = Duration::from_millis(100);
/// Debounce window for `frame` events — presented frames arrive at canvas
/// fps; the frontend only needs a recent sample, not every frame (nit 5).
const FRAME_EVENT_DEBOUNCE: Duration = Duration::from_millis(100);

struct PreviewEntry {
    session: PreviewSession,
    last_time_emit: Instant,
    frame_gate: FrameGate,
    /// W-070.18 snapshot gate: presents count of the last payload sent.
    /// `u64::MAX` sentinel = never sent (first call always sends).
    snap_presents: u64,
    /// Cached downscaled snapshot keyed by presents count — rebuilt only
    /// when a new frame was presented.
    snap_cache: Option<(u64, u32, u32, Vec<u8>)>,
}

/// Debounces `editor://preview/frame` events: at most one payload per
/// [`FRAME_EVENT_DEBOUNCE`], keeping only the latest inside the window.
/// [`FrameGate::flush`] emits the pending payload when playback stops so
/// pause/seek never loses the last presented frame.
struct FrameGate {
    last_emit: Instant,
    pending: Option<Value>,
}

impl FrameGate {
    fn new() -> Self {
        Self {
            last_emit: Instant::now(),
            pending: None,
        }
    }

    /// Feed a presented-frame payload; `Some` = emit now, `None` = held.
    fn push(&mut self, payload: Value) -> Option<Value> {
        if self.last_emit.elapsed() >= FRAME_EVENT_DEBOUNCE {
            self.last_emit = Instant::now();
            self.pending = None;
            Some(payload)
        } else {
            self.pending = Some(payload);
            None
        }
    }

    /// Take the held payload (caller emits it when appropriate).
    fn flush(&mut self) -> Option<Value> {
        self.pending
            .take()
            .inspect(|_| self.last_emit = Instant::now())
    }
}

/// One live preview session. The session mutex is per-slot so the playback
/// pump's decode tick only blocks commands for THIS session — other
/// previews and `state`/`stats` calls stay responsive (nit 1).
struct PreviewSlot {
    project_id: String,
    /// Generation of the playback pump thread — bumped on every `play`
    /// so a stale pump exits instead of double-ticking.
    pump_gen: AtomicU64,
    /// Set on close/replace — the pump exits on its next iteration.
    closed: AtomicBool,
    entry: Mutex<PreviewEntry>,
}

/// Managed state: opaque session ids → live sessions. One active
/// preview per project — opening again closes the previous session
/// (documented choice per spec §4.2).
#[derive(Default)]
pub struct PreviewRegistry {
    /// `Arc` so the playback pump thread can reach its own slot.
    sessions: Arc<Mutex<HashMap<String, Arc<PreviewSlot>>>>,
    next_id: AtomicU64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CanvasArg {
    pub w: u32,
    pub h: u32,
    #[serde(default = "default_fps")]
    pub fps: u32,
}

fn default_fps() -> u32 {
    30
}

// ---------------------------------------------------------------- helpers

fn state_payload(session: &PreviewSession, session_id: &str) -> Value {
    let snap = session.state();
    // Fold `hasAudio` into the snapshot object — the frontend only keeps
    // `res.state`, so a top-level field would be invisible to it.
    let mut state = serde_json::to_value(&snap).unwrap_or_else(|_| json!({}));
    state["hasAudio"] = json!(session.has_audio());
    json!({
        "sessionId": session_id,
        "state": state,
        "stats": session.stats(),
        "cacheStats": session.cache_stats(),
        "degradeLevel": snap.degrade_level,
        "warnings": session.warnings(),
        "surfaceKind": snap.surface_kind,
        "overlaysDegraded": snap.overlays_degraded,
        "documentRev": session.document_rev(),
        "hasAudio": session.has_audio(),
    })
}

/// Drain engine events → namespaced Tauri events (spec §4.4).
/// `time_updated` is debounced to ~100ms per session.
fn emit_events(app: &tauri::AppHandle, session_id: &str, entry: &mut PreviewEntry) {
    for ev in entry.session.drain_events() {
        match ev {
            PreviewEvent::Clock(PlaybackEvent::StateChanged { to, .. }) => {
                let _ = app.emit(
                    "editor://preview/state",
                    json!({ "sessionId": session_id, "kind": "state_changed", "state": to }),
                );
            }
            PreviewEvent::Clock(PlaybackEvent::TimeUpdated { out_ms }) => {
                if entry.last_time_emit.elapsed() >= TIME_EVENT_DEBOUNCE {
                    entry.last_time_emit = Instant::now();
                    let _ = app.emit(
                        "editor://preview/state",
                        json!({
                            "sessionId": session_id,
                            "kind": "time_updated",
                            "positionMs": out_ms,
                        }),
                    );
                }
            }
            PreviewEvent::Clock(PlaybackEvent::GenerationAdvanced { .. }) => {}
            PreviewEvent::FramePresented {
                out_ms,
                frame_index,
                quality,
                latency_ms,
                from_cache,
            } => {
                let payload = json!({
                    "sessionId": session_id,
                    "outMs": out_ms,
                    "frameIndex": frame_index,
                    "quality": quality,
                    "latencyMs": latency_ms,
                    "fromCache": from_cache,
                });
                if let Some(p) = entry.frame_gate.push(payload) {
                    let _ = app.emit("editor://preview/frame", p);
                }
            }
            PreviewEvent::Warning(msg) => {
                let _ = app.emit(
                    "editor://preview/warning",
                    json!({ "sessionId": session_id, "message": msg }),
                );
            }
            PreviewEvent::Error(msg) => {
                let _ = app.emit(
                    "editor://preview/error",
                    json!({ "sessionId": session_id, "message": msg }),
                );
            }
            PreviewEvent::Degraded { level } => {
                let _ = app.emit(
                    "editor://preview/warning",
                    json!({ "sessionId": session_id, "kind": "degraded", "level": level }),
                );
            }
        }
    }
    // Flush a debounced frame when playback stops — the last presented
    // frame is the one the UI actually shows.
    if entry.session.state().state != ClockState::Playing {
        if let Some(payload) = entry.frame_gate.flush() {
            let _ = app.emit("editor://preview/frame", payload);
        }
    }
}

/// Insert a session slot, evicting+closing any previous session of the
/// same project (one active preview per project, spec §4.2).
fn upsert_slot(reg: &PreviewRegistry, session_id: &str, slot: Arc<PreviewSlot>) -> R<()> {
    let mut map = reg
        .sessions
        .lock()
        .map_err(|_| "preview registry poisoned".to_string())?;
    let project_id = slot.project_id.clone();
    let stale: Vec<(String, Arc<PreviewSlot>)> = map
        .iter()
        .filter(|(k, s)| k.as_str() != session_id && s.project_id == project_id)
        .map(|(k, s)| (k.clone(), s.clone()))
        .collect();
    for (k, old) in stale {
        map.remove(&k);
        old.closed.store(true, Ordering::SeqCst);
        if let Ok(mut e) = old.entry.lock() {
            e.session.close();
        }
    }
    map.insert(session_id.to_string(), slot);
    Ok(())
}

fn slot_for(reg: &PreviewRegistry, session_id: &str) -> R<Arc<PreviewSlot>> {
    let map = reg
        .sessions
        .lock()
        .map_err(|_| "preview registry poisoned".to_string())?;
    map.get(session_id)
        .cloned()
        .ok_or_else(|| format!("unknown preview session: {session_id}"))
}

/// Like [`with_session`] but hands out the whole entry — snapshot caching
/// state lives next to the session (W-070.18).
fn with_entry<R2>(
    reg: &PreviewRegistry,
    session_id: &str,
    f: impl FnOnce(&mut PreviewEntry) -> R2,
) -> R<R2> {
    let slot = slot_for(reg, session_id)?;
    let mut entry = slot
        .entry
        .lock()
        .map_err(|_| "preview session poisoned".to_string())?;
    Ok(f(&mut entry))
}

fn with_session<R2>(
    reg: &PreviewRegistry,
    session_id: &str,
    f: impl FnOnce(&mut PreviewSession) -> R2,
) -> R<R2> {
    let slot = slot_for(reg, session_id)?;
    let mut entry = slot
        .entry
        .lock()
        .map_err(|_| "preview session poisoned".to_string())?;
    Ok(f(&mut entry.session))
}

/// Run `f` on a session, then drain+emit its events.
fn with_session_emit(
    app: &tauri::AppHandle,
    reg: &PreviewRegistry,
    session_id: &str,
    f: impl FnOnce(&mut PreviewSession) -> R<()>,
) -> R<()> {
    let slot = slot_for(reg, session_id)?;
    let mut entry = slot
        .entry
        .lock()
        .map_err(|_| "preview session poisoned".to_string())?;
    f(&mut entry.session)?;
    emit_events(app, session_id, &mut entry);
    Ok(())
}

// ------------------------------------------------------------------ open

/// Probe the screen once for annotation pixel-space + caption duration
/// fallbacks. Session re-probes internally; this is the same ffprobe the
/// export path would use — cheap, once per open.
fn probe_screen(tools: &Tools, doc: &RenderDocument, dir: &std::path::Path) -> (u32, u32, i64) {
    let screen = dir.join(&doc.source.screen);
    if let Some(fp) = tools.ffprobe.as_deref() {
        if let Ok(info) = nexusvl_editor_engine::media::ffmpeg::probe(fp, &screen) {
            let w = if info.width > 0 {
                info.width
            } else {
                doc.canvas.width
            };
            let h = if info.height > 0 {
                info.height
            } else {
                doc.canvas.height
            };
            let d = if info.duration_ms > 0 {
                info.duration_ms
            } else {
                doc.timeline.duration_ms
            };
            return (w, h, d);
        }
    }
    (
        doc.canvas.width,
        doc.canvas.height,
        doc.timeline.duration_ms,
    )
}

/// Shared annotation+caption loading for preview open and still export —
/// identical resolution rules (N2): annotations via the shared loader at
/// probed source pixel dims, captions via the track's file (default
/// `captions.json`) with format hint + probed duration fallback.
/// Unreadable/absent overlays degrade to warnings, never errors.
#[allow(clippy::too_many_arguments)]
fn load_overlay_docs(
    dir: &std::path::Path,
    doc: &RenderDocument,
    px_w: u32,
    px_h: u32,
    src_duration: i64,
    want_annotations: bool,
    want_captions: bool,
    warnings: &mut Vec<String>,
) -> (
    Option<nexusvl_recorder::project::AnnotationDocument>,
    Option<nexusvl_editor_engine::captions::CaptionDocument>,
) {
    // Annotations — same shared loader as validate/export (N2).
    let mut annotations = None;
    if want_annotations && doc.tracks.annotations.enabled {
        let name = doc
            .tracks
            .annotations
            .file
            .clone()
            .or_else(|| doc.source.annotations.clone());
        if let Some(name) = name {
            let p = dir.join(&name);
            if p.is_file() {
                match nexusvl_editor_engine::annotations::load(&p, px_w.max(1), px_h.max(1)) {
                    Ok(pa) => {
                        if pa.was_legacy {
                            warnings.push(
                                "annotations.json is a legacy pixel-space array — converted via from_legacy".into(),
                            );
                        }
                        annotations = Some(pa.doc);
                    }
                    Err(err) => warnings.push(format!("annotations unreadable, skipped: {err}")),
                }
            } else {
                warnings.push(format!("annotations file missing: {}", p.display()));
            }
        }
    }

    // Captions — captions.json in the project dir or the track's file.
    let mut captions = None;
    if want_captions {
        let name = doc
            .tracks
            .captions
            .file
            .clone()
            .unwrap_or_else(|| "captions.json".into());
        let p = dir.join(&name);
        if p.is_file() {
            match std::fs::read_to_string(&p) {
                Ok(text) => {
                    let hint = doc.tracks.captions.format.as_deref().unwrap_or("auto");
                    match nexusvl_editor_engine::captions::parse(&text, hint, src_duration) {
                        Ok(outcome) => {
                            warnings
                                .extend(outcome.warnings.iter().map(|w| format!("captions: {w}")));
                            captions = Some(outcome.doc);
                        }
                        Err(err) => warnings.push(format!("captions parse failed, skipped: {err}")),
                    }
                }
                Err(err) => warnings.push(format!("captions read failed: {err}")),
            }
        }
    }
    (annotations, captions)
}

#[tauri::command]
// async: window creation for the native surface must not run in a sync
// command handler (WebView2 deadlock, tauri WindowBuilder docs).
#[allow(clippy::unused_async)]
pub async fn editor_preview_open(
    app: tauri::AppHandle,
    reg: State<'_, PreviewRegistry>,
    project_id: String,
    preset_id: Option<String>,
    canvas: Option<CanvasArg>,
    include_annotations: Option<bool>,
    include_captions: Option<bool>,
    // Spec §4.3 names — `include_*` kept as accepted aliases.
    annotations: Option<bool>,
    captions: Option<bool>,
    mode: Option<String>,
) -> R<Value> {
    let recordings_root = app.state::<App>().core.paths.movies.join("Recordings");
    let store = ProjectStore::new(&recordings_root);
    let dir = store.project_dir(&project_id).map_err(e)?;

    let resolved = load_project(&dir).map_err(|err| err.to_string())?;
    let mut doc: RenderDocument = build_render_document(&resolved);

    if let Some(pid) = preset_id.as_deref() {
        if find_preset(pid).is_none() {
            return Err(format!("unknown export preset: {pid}"));
        }
        doc.export.preset_id = pid.to_string();
    }
    if let Some(c) = canvas {
        doc.canvas = Canvas {
            width: c.w,
            height: c.h,
            fps: c.fps.max(1),
            background: doc.canvas.background.clone(),
        };
    }

    // Same tools resolution the session will do — needed up-front for the
    // annotation legacy-pixel dims and caption duration hint.
    let tools = Tools::resolve(None, None).map_err(|err| err.to_string())?;
    let (px_w, px_h, src_duration) = probe_screen(&tools, &doc, &dir);

    let mut warnings: Vec<String> = Vec::new();
    let want_annotations = annotations.or(include_annotations).unwrap_or(true);
    let want_captions = captions.or(include_captions).unwrap_or(true);
    let (annotations, captions) = load_overlay_docs(
        &dir,
        &doc,
        px_w,
        px_h,
        src_duration,
        want_annotations,
        want_captions,
        &mut warnings,
    );

    // Surface: bitmap fallback by default; `mode: "native"` (or auto with
    // the `preview` feature) attaches a real wgpu surface to a dedicated
    // plain window. Any native failure degrades honestly to bitmap.
    let mode_arg = mode.as_deref().unwrap_or("auto");
    let mut warnings_native: Vec<String> = Vec::new();
    let mut surface: Box<dyn PreviewSurface> =
        Box::new(BitmapSurface::new(doc.canvas.width, doc.canvas.height));
    let mut surface_mode = "bitmap".to_string();
    if mode_arg != "bitmap" {
        match try_native_surface(&app, doc.canvas.width, doc.canvas.height) {
            Ok(native) => {
                surface = native;
                surface_mode = "native".into();
            }
            Err(reason) => {
                // Explicit capability-skip (spec gate): every failed native
                // attempt — auto or forced — surfaces a warning; the bitmap
                // fallback itself is debug-only, never parity truth.
                warnings_native.push(format!(
                    "native preview surface unavailable: {reason} — bitmap fallback"
                ));
            }
        }
    }
    warnings.extend(warnings_native);

    let session_id = format!("preview-{}", reg.next_id.fetch_add(1, Ordering::Relaxed));

    let req = PreviewOpenRequest {
        project_dir: dir,
        document: doc,
        ffmpeg_path: None,
        ffprobe_path: None,
        annotations,
        captions,
        surface: Some(surface),
    };
    let session = PreviewSession::open(req).map_err(|err| err.to_string())?;
    warnings.extend(session.warnings().iter().cloned());

    // One active preview per project: close predecessors.
    let slot = Arc::new(PreviewSlot {
        project_id: project_id.clone(),
        pump_gen: AtomicU64::new(0),
        closed: AtomicBool::new(false),
        entry: Mutex::new(PreviewEntry {
            session,
            last_time_emit: Instant::now(),
            frame_gate: FrameGate::new(),
            snap_presents: u64::MAX,
            snap_cache: None,
        }),
    });
    upsert_slot(reg.inner(), &session_id, slot)?;

    let snap = with_session(reg.inner(), &session_id, |s| s.state()).map_err(e)?;
    let _ = emit_events_into(&app, reg.inner(), &session_id);
    Ok(json!({
        "sessionId": session_id,
        "state": snap,
        "documentRev": snap.document_rev,
        "canvas": snap.canvas,
        "warnings": warnings,
        "mode": surface_mode,
    }))
}

/// Core still-frame render shared by the base64 and save commands. Opens a
/// one-shot session (no surface) and renders one composited frame at `at_ms`
/// (output-timeline ms), clamped to the session duration. Returns the PNG bytes
/// plus the metadata the callers surface. Blocking — call inside spawn_blocking.
fn render_frame_png(
    dir: std::path::PathBuf,
    at_ms: i64,
) -> Result<(Vec<u8>, u32, u32, i64, i64, Vec<String>), String> {
    let resolved = load_project(&dir).map_err(|err| err.to_string())?;
    let doc: RenderDocument = build_render_document(&resolved);
    let tools = Tools::resolve(None, None).map_err(|err| err.to_string())?;
    let (px_w, px_h, src_duration) = probe_screen(&tools, &doc, &dir);
    let mut warnings: Vec<String> = Vec::new();
    let (annotations, captions) = load_overlay_docs(
        &dir,
        &doc,
        px_w,
        px_h,
        src_duration,
        true,
        true,
        &mut warnings,
    );

    let mut session = PreviewSession::open(PreviewOpenRequest {
        project_dir: dir,
        document: doc,
        ffmpeg_path: None,
        ffprobe_path: None,
        annotations,
        captions,
        surface: None,
    })
    .map_err(|err| format!("preview session open failed: {err}"))?;
    warnings.extend(session.warnings().iter().cloned());
    let duration_ms = session.state().duration_ms;
    let at = at_ms.max(0).min(duration_ms.max(0));
    let frame = session
        .render_at(at)
        .map_err(|err| format!("frame render failed: {err}"))?;
    let png = encode_png_rgba(frame.width, frame.height, &frame.rgba)?;
    Ok((png, frame.width, frame.height, at, duration_ms, warnings))
}

/// W-070.25 still export: render the composited timeline frame at `at_ms`
/// (output-timeline ms — same space as the preview playhead) at full
/// project canvas resolution and return it as a PNG (base64).
///
/// One-shot session on purpose: a live preview session may run a
/// downscaled canvas (the `canvas` arg) and is owned by the transport
/// registry — a still must not depend on preview state, so this opens
/// its own session without a surface and calls `render_at` once. Same
/// document + overlay resolution as `editor_preview_open`; pixels are
/// the Rust `SceneCompositor` output — the parity reference (E4 §1).
#[tauri::command]
pub async fn editor_export_frame(
    app: tauri::AppHandle,
    project_id: String,
    at_ms: i64,
) -> R<Value> {
    use base64::Engine;
    let recordings_root = app.state::<App>().core.paths.movies.join("Recordings");
    let store = ProjectStore::new(&recordings_root);
    let dir = store.project_dir(&project_id).map_err(e)?;

    tauri::async_runtime::spawn_blocking(move || -> Result<Value, String> {
        let (png, w, h, at, duration_ms, warnings) = render_frame_png(dir, at_ms)?;
        Ok(json!({
            "pngBase64": base64::engine::general_purpose::STANDARD.encode(&png),
            "width": w,
            "height": h,
            "atMs": at,
            "durationMs": duration_ms,
            "warnings": warnings,
        }))
    })
    .await
    .map_err(|err| format!("still export task failed: {err}"))?
}

/// W-070.25 still export → save: render the same frame and write it to a
/// user-picked PNG via a native save dialog (mirrors `recorder_annotations_export`).
/// Returns the saved absolute path, or `null` when the dialog was cancelled.
/// The user chooses the destination, so nothing is written outside it.
#[tauri::command]
pub async fn editor_export_frame_save(
    app: tauri::AppHandle,
    project_id: String,
    at_ms: i64,
) -> R<Option<String>> {
    let recordings_root = app.state::<App>().core.paths.movies.join("Recordings");
    let store = ProjectStore::new(&recordings_root);
    let dir = store.project_dir(&project_id).map_err(e)?;

    let (png, _w, _h, at, _duration_ms, _warnings) =
        tauri::async_runtime::spawn_blocking(move || render_frame_png(dir, at_ms))
            .await
            .map_err(|err| format!("still export task failed: {err}"))?
            .map_err(e)?;

    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title(tr!("Export frame"))
        .set_file_name(format!("frame-{at}.png"))
        .add_filter(tr!("PNG image§file type in the save picker"), &["png"])
        .save_file(move |f| {
            let _ = tx.send(f);
        });
    let Some(f) = rx.await.map_err(e)? else {
        return Ok(None);
    };
    let dst = f.into_path().map_err(e)?;
    tokio::fs::write(&dst, &png).await.map_err(e)?;
    Ok(Some(dst.display().to_string()))
}

/// RGBA8 → PNG bytes (truecolor+alpha, 8-bit). Pure encode — no ffmpeg
/// roundtrip for a single frame.
fn encode_png_rgba(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let expected = width as usize * height as usize * 4;
    if rgba.len() != expected {
        return Err(format!(
            "rgba buffer {} bytes != {width}x{height}x4",
            rgba.len()
        ));
    }
    let mut buf = Vec::new();
    let mut encoder = png::Encoder::new(&mut buf, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|err| err.to_string())?;
    writer
        .write_image_data(rgba)
        .map_err(|err| err.to_string())?;
    drop(writer);
    Ok(buf)
}

/// Drain events for a session right after open (open may emit warnings).
fn emit_events_into(app: &tauri::AppHandle, reg: &PreviewRegistry, session_id: &str) -> R<()> {
    let slot = slot_for(reg, session_id)?;
    let mut entry = slot
        .entry
        .lock()
        .map_err(|_| "preview session poisoned".to_string())?;
    emit_events(app, session_id, &mut entry);
    Ok(())
}

// ------------------------------------------------- native surface (E4D2)

/// Label of the dedicated preview window — a plain `tauri::Window`
/// (WindowBuilder, NO webview) so the wgpu surface is actually visible.
#[cfg(feature = "preview")]
const PREVIEW_WINDOW: &str = "nexus-preview";

/// Build a native wgpu present surface on the dedicated preview window.
/// `tauri::Window` implements `HasWindowHandle`+`HasDisplayHandle`, so the
/// surface target needs no raw-window-handle dep of our own and shares
/// the engine's wgpu 30 types (one stack, D-E4-5).
#[cfg(feature = "preview")]
fn try_native_surface(
    app: &tauri::AppHandle,
    width: u32,
    height: u32,
) -> Result<Box<dyn PreviewSurface>, String> {
    use nexusvl_editor_engine::preview::surface::WgpuSurface;

    let window = match app.get_window(PREVIEW_WINDOW) {
        Some(w) => w,
        None => tauri::window::WindowBuilder::new(app, PREVIEW_WINDOW)
            .title("NexusVL Preview")
            .inner_size(f64::from(width.max(2)), f64::from(height.max(2)))
            .build()
            .map_err(|err| format!("preview window: {err}"))?,
    };
    let _ = window.show();

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    // Surface first: the adapter request can then require compatibility
    // with this exact surface (wgpu 30 API).
    let surface = instance
        .create_surface(window)
        .map_err(|err| format!("wgpu surface: {err}"))?;
    let request = |low_power: bool, fallback: bool| wgpu::RequestAdapterOptions {
        power_preference: if low_power {
            wgpu::PowerPreference::LowPower
        } else {
            wgpu::PowerPreference::HighPerformance
        },
        force_fallback_adapter: fallback,
        compatible_surface: Some(&surface),
        apply_limit_buckets: false,
    };
    let adapter = pollster::block_on(instance.request_adapter(&request(false, false)))
        .or_else(|_| pollster::block_on(instance.request_adapter(&request(true, true))))
        .map_err(|err| format!("wgpu adapter: {err}"))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("nexusvl-preview"),
        required_features: wgpu::Features::empty(),
        required_limits: wgpu::Limits::default(),
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
        memory_hints: wgpu::MemoryHints::Performance,
        trace: wgpu::Trace::Off,
    }))
    .map_err(|err| format!("wgpu device: {err}"))?;
    WgpuSurface::attach(surface, &adapter, device, queue, width, height)
        .map(|s| Box::new(s) as Box<dyn PreviewSurface>)
        .map_err(|err| err.to_string())
}

/// Without the `preview` feature there is no native path — callers get an
/// honest error and keep the bitmap fallback.
#[cfg(not(feature = "preview"))]
fn try_native_surface(
    _app: &tauri::AppHandle,
    _width: u32,
    _height: u32,
) -> Result<Box<dyn PreviewSurface>, String> {
    Err("native preview requires the desktop `preview` cargo feature".into())
}

// --------------------------------------------------------- frame pump

/// Per-session playback pump (spec §5.3): ticks the session at canvas
/// cadence while `Playing`, drains events to the frontend, and exits on
/// pause/seek-away/close or when a newer pump generation replaces it.
/// Command-driven `editor_preview_tick` remains for manual/scrub use.
fn pump_loop(app: tauri::AppHandle, slot: Arc<PreviewSlot>, session_id: String, gen: u64) {
    loop {
        // The registry map is NOT held here — only this session's slot
        // mutex, so a decode tick never blocks other sessions' commands.
        if slot.closed.load(Ordering::SeqCst) || slot.pump_gen.load(Ordering::SeqCst) != gen {
            return;
        }
        let frame = {
            let mut entry = match slot.entry.lock() {
                Ok(e) => e,
                Err(_) => return,
            };
            let snap = entry.session.state();
            if snap.state != ClockState::Playing {
                return;
            }
            let dt_ms = (1000 / snap.canvas.2.max(1)) as i64;
            let t0 = Instant::now();
            if let Err(err) = entry.session.tick(dt_ms) {
                let _ = app.emit(
                    "editor://preview/error",
                    json!({ "sessionId": session_id, "message": err.to_string() }),
                );
                return;
            }
            emit_events(&app, &session_id, &mut entry);
            let target = Duration::from_millis(dt_ms.max(1) as u64);
            target.saturating_sub(t0.elapsed())
        };
        if !frame.is_zero() {
            std::thread::sleep(frame);
        }
    }
}

/// Spawn (or replace) the pump for a session. Called after `play`.
fn spawn_pump(app: &tauri::AppHandle, reg: &PreviewRegistry, session_id: &str) {
    let Ok(slot) = slot_for(reg, session_id) else {
        return;
    };
    let gen = slot.pump_gen.fetch_add(1, Ordering::SeqCst) + 1;
    let app2 = app.clone();
    let sid = session_id.to_string();
    std::thread::spawn(move || pump_loop(app2, slot, sid, gen));
}

// ------------------------------------------------------------- transport

#[tauri::command]
pub fn editor_preview_play(
    app: tauri::AppHandle,
    reg: State<'_, PreviewRegistry>,
    session_id: String,
    rate: Option<f64>,
) -> R<Value> {
    with_session_emit(&app, reg.inner(), &session_id, |s| {
        s.play(rate.unwrap_or(1.0)).map_err(|err| err.to_string())
    })?;
    spawn_pump(&app, reg.inner(), &session_id);
    with_session(reg.inner(), &session_id, |s| state_payload(s, &session_id)).map_err(e)
}

#[tauri::command]
pub fn editor_preview_pause(
    app: tauri::AppHandle,
    reg: State<'_, PreviewRegistry>,
    session_id: String,
) -> R<Value> {
    with_session_emit(&app, reg.inner(), &session_id, |s| {
        s.pause();
        Ok(())
    })?;
    with_session(reg.inner(), &session_id, |s| state_payload(s, &session_id)).map_err(e)
}

// Decode+compose inside present_current is synchronous — these commands
// must not run on the main thread (sync Tauri commands do; W-070.15
// freeze). Each is async and the session call runs on the blocking pool.
async fn blocking_session<R2>(
    app: &tauri::AppHandle,
    session_id: &str,
    f: impl FnOnce(&tauri::AppHandle, &PreviewRegistry, &str) -> R<R2> + Send + 'static,
) -> R<R2>
where
    R2: Send + 'static,
{
    let app = app.clone();
    let sid = session_id.to_string();
    tauri::async_runtime::spawn_blocking(move || {
        let reg = app.state::<PreviewRegistry>();
        f(&app, reg.inner(), &sid)
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn editor_preview_seek(
    app: tauri::AppHandle,
    reg: State<'_, PreviewRegistry>,
    session_id: String,
    out_ms: i64,
) -> R<Value> {
    let _ = reg;
    blocking_session(&app, &session_id, move |app, reg, sid| {
        with_session_emit(app, reg, sid, |s| {
            s.seek(out_ms);
            s.present_current().map_err(|err| err.to_string())
        })?;
        with_session(reg, sid, |s| state_payload(s, sid)).map_err(e)
    })
    .await
}

#[tauri::command]
pub async fn editor_preview_scrub(
    app: tauri::AppHandle,
    reg: State<'_, PreviewRegistry>,
    session_id: String,
    out_ms: i64,
) -> R<Value> {
    let _ = reg;
    blocking_session(&app, &session_id, move |app, reg, sid| {
        with_session_emit(app, reg, sid, |s| {
            s.scrub(out_ms);
            s.present_current().map_err(|err| err.to_string())
        })?;
        with_session(reg, sid, |s| state_payload(s, sid)).map_err(e)
    })
    .await
}

#[tauri::command]
pub async fn editor_preview_step(
    app: tauri::AppHandle,
    reg: State<'_, PreviewRegistry>,
    session_id: String,
    delta_frames: i64,
) -> R<Value> {
    let _ = reg;
    blocking_session(&app, &session_id, move |app, reg, sid| {
        with_session_emit(app, reg, sid, |s| {
            s.step(delta_frames).map_err(|err| err.to_string())?;
            s.present_current().map_err(|err| err.to_string())
        })?;
        with_session(reg, sid, |s| state_payload(s, sid)).map_err(e)
    })
    .await
}

#[tauri::command]
pub async fn editor_preview_frame(
    app: tauri::AppHandle,
    reg: State<'_, PreviewRegistry>,
    session_id: String,
    out_ms: Option<i64>,
) -> R<Value> {
    let _ = reg;
    blocking_session(&app, &session_id, move |app, reg, sid| {
        with_session_emit(app, reg, sid, |s| {
            if let Some(ms) = out_ms {
                s.scrub(ms);
            }
            s.present_current().map_err(|err| err.to_string())
        })?;
        with_session(reg, sid, |s| {
            json!({
                "state": state_payload(s, sid),
                "presented": true,
            })
        })
        .map_err(e)
    })
    .await
}

#[tauri::command]
pub fn editor_preview_state(reg: State<'_, PreviewRegistry>, session_id: String) -> R<Value> {
    with_session(reg.inner(), &session_id, |s| state_payload(s, &session_id)).map_err(e)
}

/// E4P audio bus: mixed PCM for the frame containing `out_ms`.
/// Returns interleaved stereo i16 @48kHz (engine emits f32 — quantized
/// here to halve IPC; Web Audio dequantizes on the frontend). The host
/// schedules each chunk at the doc-fps cadence — see Editor.tsx.
#[tauri::command]
pub async fn editor_preview_audio(
    app: tauri::AppHandle,
    reg: State<'_, PreviewRegistry>,
    session_id: String,
    out_ms: i64,
) -> R<Value> {
    let _ = reg;
    blocking_session(&app, &session_id, move |_app, reg, sid| {
        with_session(reg, sid, |s| {
            let w = s.audio_frame(out_ms).map_err(|err| err.to_string())?;
            let pcm: Vec<i16> = w
                .samples
                .iter()
                .map(|&x| (x.clamp(-1.0, 1.0) * 32767.0) as i16)
                .collect();
            Ok(json!({
                "sampleRate": w.sample_rate,
                "frames": w.frames(),
                "clipped": w.clipped_samples,
                "hasAudio": s.has_audio(),
                "pcm": pcm,
            }))
        })
        .map_err(e)?
    })
    .await
}

/// Snapshot downscale cap — 1080p/4K canvases would otherwise ship
/// 8–33 MB of RGBA per call (~100–550 MB/s base64 at 12 fps, W-070.18 F-1).
const SNAP_MAX_W: u32 = 640;

/// Box-filter downscale of an RGBA8 buffer to at most `max_w` wide.
/// Returns `(w, h, pixels)`; `src` is returned unchanged (copied) when
/// already narrow enough.
fn downscale_rgba(sw: u32, sh: u32, src: &[u8], max_w: u32) -> (u32, u32, Vec<u8>) {
    if sw <= max_w || sw == 0 || sh == 0 {
        return (sw, sh, src.to_vec());
    }
    let dw = max_w.max(1);
    let dh = ((sh as f64 * dw as f64 / sw as f64).round() as u32).max(1);
    let mut out = vec![0u8; dw as usize * dh as usize * 4];
    for y in 0..dh {
        let sy0 = y as u64 * sh as u64 / dh as u64;
        let sy1 = ((y + 1) as u64 * sh as u64 / dh as u64)
            .max(sy0 + 1)
            .min(sh as u64);
        for x in 0..dw {
            let sx0 = x as u64 * sw as u64 / dw as u64;
            let sx1 = ((x + 1) as u64 * sw as u64 / dw as u64)
                .max(sx0 + 1)
                .min(sw as u64);
            let (mut r, mut g, mut b, mut a, mut n) = (0u64, 0u64, 0u64, 0u64, 0u64);
            for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    let i = ((sy * sw as u64 + sx) * 4) as usize;
                    r += src[i] as u64;
                    g += src[i + 1] as u64;
                    b += src[i + 2] as u64;
                    a += src[i + 3] as u64;
                    n += 1;
                }
            }
            let o = ((y as u64 * dw as u64 + x as u64) * 4) as usize;
            out[o] = (r / n) as u8;
            out[o + 1] = (g / n) as u8;
            out[o + 2] = (b / n) as u8;
            out[o + 3] = (a / n) as u8;
        }
    }
    (dw, dh, out)
}

/// Snapshot the last presented preview frame as base64 RGBA8, downscaled
/// to [`SNAP_MAX_W`]. Only works for bitmap-backed sessions — native/GPU
/// surfaces can't hand back pixels, so they get an honest error instead
/// of a black frame. Change-gated: while paused and no new frame was
/// presented since the last payload, returns `{"unchanged": true}` with
/// no pixel data (W-070.18 F-1).
#[tauri::command]
pub async fn editor_preview_snapshot(
    app: tauri::AppHandle,
    reg: State<'_, PreviewRegistry>,
    session_id: String,
) -> R<Value> {
    use base64::Engine;
    let _ = reg;
    blocking_session(&app, &session_id, move |_app, reg, sid| {
        with_entry(reg, sid, |entry| {
            let s = &mut entry.session;
            let playing = s.state().state == ClockState::Playing;
            // Gate BEFORE snapshot_rgba: it clones the full canvas (8-33 MB),
            // so an unchanged paused frame must not pay for it (W-070.18 F-9).
            let presents = s.surface_presents();
            if presents == entry.snap_presents && !playing {
                return Ok(json!({ "unchanged": true }));
            }
            let Some((w, h, rgba)) = s.snapshot_rgba() else {
                return Err("native preview has no readable frame".to_string());
            };
            entry.snap_presents = presents;
            let (w, h, small) = match &entry.snap_cache {
                Some((p, cw, ch, buf)) if *p == presents => (*cw, *ch, buf.clone()),
                _ => {
                    let d = downscale_rgba(w, h, &rgba, SNAP_MAX_W);
                    entry.snap_cache = Some((presents, d.0, d.1, d.2.clone()));
                    d
                }
            };
            Ok(json!({
                "width": w,
                "height": h,
                "rgba": base64::engine::general_purpose::STANDARD.encode(&small),
            }))
        })
        .map_err(e)?
    })
    .await
}

#[tauri::command]
pub fn editor_preview_stats(reg: State<'_, PreviewRegistry>, session_id: String) -> R<Value> {
    with_session(reg.inner(), &session_id, |s| {
        let snap = s.state();
        json!({
            "stats": s.stats(),
            "cacheStats": s.cache_stats(),
            "degradeLevel": snap.degrade_level,
            "warnings": s.warnings(),
            "documentRev": s.document_rev(),
        })
    })
    .map_err(e)
}

#[tauri::command]
pub async fn editor_preview_tick(
    app: tauri::AppHandle,
    reg: State<'_, PreviewRegistry>,
    session_id: String,
    dt_ms: i64,
) -> R<Value> {
    let _ = reg;
    blocking_session(&app, &session_id, move |app, reg, sid| {
        with_session_emit(app, reg, sid, |s| {
            s.tick(dt_ms).map_err(|err| err.to_string())
        })?;
        with_session(reg, sid, |s| state_payload(s, sid)).map_err(e)
    })
    .await
}

#[tauri::command]
pub fn editor_preview_resize(
    app: tauri::AppHandle,
    reg: State<'_, PreviewRegistry>,
    session_id: String,
    width: u32,
    height: u32,
    dpi: Option<f64>,
) -> R<Value> {
    // Frontend sends logical (CSS) px — the wgpu surface needs physical px.
    let scale = dpi.filter(|d| d.is_finite() && *d > 0.0).unwrap_or(1.0);
    let w = ((width as f64) * scale).round().max(1.0) as u32;
    let h = ((height as f64) * scale).round().max(1.0) as u32;
    with_session_emit(&app, reg.inner(), &session_id, |s| {
        s.resize_surface(w, h).map_err(|err| err.to_string())
    })?;
    Ok(json!({ "ok": true }))
}

#[tauri::command]
pub fn editor_preview_close(
    app: tauri::AppHandle,
    reg: State<'_, PreviewRegistry>,
    session_id: String,
) -> R<Value> {
    let slot = {
        let mut map = reg
            .sessions
            .lock()
            .map_err(|_| "preview registry poisoned".to_string())?;
        map.remove(&session_id)
    };
    if let Some(slot) = slot {
        slot.closed.store(true, Ordering::SeqCst);
        let mut entry = slot
            .entry
            .lock()
            .map_err(|_| "preview session poisoned".to_string())?;
        entry.session.close();
        emit_events(&app, &session_id, &mut entry);
    }
    let empty = reg.sessions.lock().map(|m| m.is_empty()).unwrap_or(false);
    // Last preview gone → close the dedicated native window too.
    if empty {
        if let Some(w) = app.get_window("nexus-preview") {
            let _ = w.destroy();
        }
    }
    Ok(json!({ "ok": true }))
}

#[cfg(test)]
mod tests {
    //! Registry/transport unit tests (CODEX-we4dreview nit 3). Command
    //! handlers themselves need a real `AppHandle<Wry>` — covered
    //! indirectly through `with_session`/`upsert_slot`/`FrameGate`, the
    //! same code paths the commands call.

    use super::*;
    use nexusvl_editor_engine::document::{
        Canvas, ExportSettings, RenderDocument, RenderSource, RenderTimeline, Segment, TrackSet,
    };
    use nexusvl_editor_engine::error::Result as EngineResult;
    use nexusvl_editor_engine::preview::{DecodedRaw, FrameDecoder};
    use std::path::PathBuf;

    struct MockDecoder {
        w: u32,
        h: u32,
        shade: u8,
    }

    impl FrameDecoder for MockDecoder {
        fn decode(&mut self, src_ms: i64) -> EngineResult<DecodedRaw> {
            Ok(DecodedRaw {
                rgba: vec![self.shade; (self.w * self.h * 4) as usize],
                width: self.w,
                height: self.h,
                pts_ms: src_ms,
            })
        }
    }

    fn doc() -> RenderDocument {
        RenderDocument {
            schema_version: 1,
            project_id: None,
            source: RenderSource {
                screen: "screen.mp4".into(),
                ..Default::default()
            },
            canvas: Canvas {
                width: 64,
                height: 48,
                fps: 10,
                background: "#102030".into(),
            },
            timeline: RenderTimeline {
                duration_ms: 1000,
                segments: vec![Segment {
                    id: "s1".into(),
                    start_ms: 0,
                    end_ms: 1000,
                    enabled: true,
                }],
            },
            tracks: TrackSet::default(),
            export: ExportSettings::default(),
            preview: Default::default(),
        }
    }

    fn session() -> PreviewSession {
        PreviewSession::open_with_decoders(
            doc(),
            PathBuf::from("."),
            Box::new(MockDecoder {
                w: 16,
                h: 16,
                shade: 200,
            }),
            None,
            (16, 16),
            None,
            1000,
            None,
            None,
            Vec::new(),
            Some(Box::new(BitmapSurface::new(64, 48))),
        )
        .unwrap()
    }

    fn slot(project_id: &str) -> Arc<PreviewSlot> {
        Arc::new(PreviewSlot {
            project_id: project_id.into(),
            pump_gen: AtomicU64::new(0),
            closed: AtomicBool::new(false),
            entry: Mutex::new(PreviewEntry {
                session: session(),
                last_time_emit: Instant::now(),
                frame_gate: FrameGate::new(),
                snap_presents: u64::MAX,
                snap_cache: None,
            }),
        })
    }

    #[test]
    fn upsert_evicts_only_same_project() {
        let reg = PreviewRegistry::default();
        let s1 = slot("p1");
        let s2 = slot("p2");
        upsert_slot(&reg, "s1", s1.clone()).unwrap();
        upsert_slot(&reg, "s2", s2.clone()).unwrap();

        // A second preview for p1 evicts s1; p2's session is untouched.
        upsert_slot(&reg, "s3", slot("p1")).unwrap();
        assert!(slot_for(&reg, "s1").is_err());
        assert!(s1.closed.load(Ordering::SeqCst));
        assert_eq!(
            s1.entry.lock().unwrap().session.state().state,
            ClockState::Idle,
            "evicted session must be closed"
        );
        assert!(slot_for(&reg, "s2").is_ok());
        assert!(!s2.closed.load(Ordering::SeqCst));
        assert!(slot_for(&reg, "s3").is_ok());
        assert_eq!(reg.sessions.lock().unwrap().len(), 2);
    }

    #[test]
    fn transport_lifecycle_through_registry() {
        let reg = PreviewRegistry::default();
        upsert_slot(&reg, "s1", slot("p1")).unwrap();

        with_session(&reg, "s1", |s| s.play(1.0).unwrap()).unwrap();
        assert_eq!(
            with_session(&reg, "s1", |s| s.state().state).unwrap(),
            ClockState::Playing
        );
        with_session(&reg, "s1", |s| s.tick(100).unwrap()).unwrap();
        assert!(with_session(&reg, "s1", |s| s.state().position_ms).unwrap() > 0);

        with_session(&reg, "s1", |s| {
            s.pause();
            s.seek(500);
            s.present_current().map_err(|err| err.to_string())
        })
        .unwrap()
        .unwrap();
        // The auto-finish fix (b87e20b): seek must not park the clock.
        assert_ne!(
            with_session(&reg, "s1", |s| s.state().state).unwrap(),
            ClockState::Seeking
        );

        let payload = with_session(&reg, "s1", |s| state_payload(s, "s1")).unwrap();
        assert_eq!(payload["sessionId"], "s1");
        assert!(payload["documentRev"]
            .as_str()
            .is_some_and(|r| !r.is_empty()));

        with_session(&reg, "s1", |s| s.close()).unwrap();
        assert_eq!(
            with_session(&reg, "s1", |s| s.state().state).unwrap(),
            ClockState::Idle
        );
        assert!(with_session(&reg, "nope", |_| ()).is_err());
    }

    #[test]
    fn frame_gate_debounces_and_flushes_latest() {
        let mut g = FrameGate::new();
        let p = |n: u32| json!({ "frameIndex": n });

        // First push inside the window is held, not emitted.
        assert!(g.push(p(1)).is_none());
        assert!(g.push(p(2)).is_none(), "second push overwrites pending");
        assert_eq!(
            g.flush().unwrap()["frameIndex"],
            2,
            "flush keeps the latest"
        );
        assert!(g.flush().is_none(), "flush is one-shot");

        // Outside the window the next push emits immediately.
        g.last_emit = Instant::now() - FRAME_EVENT_DEBOUNCE - Duration::from_millis(1);
        assert_eq!(g.push(p(3)).unwrap()["frameIndex"], 3);
        assert!(g.push(p(4)).is_none());
    }

    #[test]
    fn canvas_arg_deserializes_camel_case() {
        let c: CanvasArg = serde_json::from_str(r#"{"w":640,"h":360,"fps":60}"#).unwrap();
        assert_eq!((c.w, c.h, c.fps), (640, 360, 60));
        let c: CanvasArg = serde_json::from_str(r#"{"w":1,"h":1}"#).unwrap();
        assert_eq!(c.fps, 30, "fps defaults");
    }

    #[test]
    fn encode_png_rgba_produces_valid_png() {
        // 2x2 RGBA — encoder must emit the PNG signature + IHDR dims.
        let rgba = vec![
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ];
        let png = encode_png_rgba(2, 2, &rgba).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n", "PNG signature");
        // IHDR width/height big-endian at fixed offsets after signature+len+type.
        assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 2);
        assert_eq!(u32::from_be_bytes(png[20..24].try_into().unwrap()), 2);
        assert!(png.windows(4).any(|w| w == b"IDAT"), "has image data");
        assert!(png.windows(4).any(|w| w == b"IEND"), "has end chunk");
    }
}
