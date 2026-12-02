//! `editor_preview_*` commands — E4D1 Tauri binding for engine
//! [`PreviewSession`] (ARCH-we4dspec §4).
//!
//! E4D1 scope: session registry + full transport (open/play/pause/seek/
//! scrub/step/frame/state/stats/resize/close) with the **bitmap fallback
//! surface** — no native window attach yet (E4D2). `mode: "native"` is
//! accepted but degrades to bitmap with an explicit warning until the
//! wgpu surface path lands; the warning is surfaced via
//! `editor://preview/warning` and the open response.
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
use nexusvl_editor_engine::preview::clock::PlaybackEvent;
use nexusvl_editor_engine::preview::session::{
    PreviewEvent, PreviewOpenRequest, PreviewSession,
};
use nexusvl_editor_engine::preview::surface::BitmapSurface;
use nexusvl_recorder::project::ProjectStore;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager, State};

use crate::{e, App, R};

/// Debounce window for `time_updated` events (spec §4.4).
const TIME_EVENT_DEBOUNCE: Duration = Duration::from_millis(100);

struct PreviewEntry {
    session: PreviewSession,
    project_id: String,
    last_time_emit: Instant,
}

/// Managed state: opaque session ids → live sessions. One active
/// preview per project — opening again closes the previous session
/// (documented choice per spec §4.2).
#[derive(Default)]
pub struct PreviewRegistry {
    sessions: Mutex<HashMap<String, PreviewEntry>>,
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
    json!({
        "sessionId": session_id,
        "state": snap,
        "stats": session.stats(),
        "cacheStats": session.cache_stats(),
        "degradeLevel": snap.degrade_level,
        "warnings": session.warnings(),
        "surfaceKind": snap.surface_kind,
        "overlaysDegraded": snap.overlays_degraded,
        "documentRev": session.document_rev(),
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
                let _ = app.emit(
                    "editor://preview/frame",
                    json!({
                        "sessionId": session_id,
                        "outMs": out_ms,
                        "frameIndex": frame_index,
                        "quality": quality,
                        "latencyMs": latency_ms,
                        "fromCache": from_cache,
                    }),
                );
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
}

fn with_session<R2>(
    reg: &PreviewRegistry,
    session_id: &str,
    f: impl FnOnce(&mut PreviewSession) -> R2,
) -> R<R2> {
    let mut map = reg.sessions.lock().map_err(|_| "preview registry poisoned".to_string())?;
    let entry = map
        .get_mut(session_id)
        .ok_or_else(|| format!("unknown preview session: {session_id}"))?;
    Ok(f(&mut entry.session))
}

/// Run `f` on a session, then drain+emit its events.
fn with_session_emit(
    app: &tauri::AppHandle,
    reg: &PreviewRegistry,
    session_id: &str,
    f: impl FnOnce(&mut PreviewSession) -> R<()>,
) -> R<()> {
    let mut map = reg.sessions.lock().map_err(|_| "preview registry poisoned".to_string())?;
    let entry = map
        .get_mut(session_id)
        .ok_or_else(|| format!("unknown preview session: {session_id}"))?;
    f(&mut entry.session)?;
    emit_events(app, session_id, entry);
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
            let w = if info.width > 0 { info.width } else { doc.canvas.width };
            let h = if info.height > 0 { info.height } else { doc.canvas.height };
            let d = if info.duration_ms > 0 { info.duration_ms } else { doc.timeline.duration_ms };
            return (w, h, d);
        }
    }
    (doc.canvas.width, doc.canvas.height, doc.timeline.duration_ms)
}

#[tauri::command]
pub fn editor_preview_open(
    app: tauri::AppHandle,
    reg: State<'_, PreviewRegistry>,
    project_id: String,
    preset_id: Option<String>,
    canvas: Option<CanvasArg>,
    include_annotations: Option<bool>,
    include_captions: Option<bool>,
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
        doc.canvas = Canvas { width: c.w, height: c.h, fps: c.fps.max(1), background: doc.canvas.background.clone() };
    }

    // Same tools resolution the session will do — needed up-front for the
    // annotation legacy-pixel dims and caption duration hint.
    let tools = Tools::resolve(None, None).map_err(|err| err.to_string())?;
    let (px_w, px_h, src_duration) = probe_screen(&tools, &doc, &dir);

    let mut warnings: Vec<String> = Vec::new();

    // Annotations — same shared loader as validate/export (N2).
    let mut annotations = None;
    if include_annotations.unwrap_or(true) && doc.tracks.annotations.enabled {
        let name = doc.tracks.annotations.file.clone().or_else(|| doc.source.annotations.clone());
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
    if include_captions.unwrap_or(true) {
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
                            warnings.extend(outcome.warnings.iter().map(|w| format!("captions: {w}")));
                            captions = Some(outcome.doc);
                        }
                        Err(err) => warnings.push(format!("captions parse failed, skipped: {err}")),
                    }
                }
                Err(err) => warnings.push(format!("captions read failed: {err}")),
            }
        }
    }

    // E4D1: bitmap fallback only — native wgpu attach is E4D2. An
    // explicit `mode: "native"` request degrades honestly.
    let surface_mode = "bitmap".to_string();
    if mode.as_deref() == Some("native") {
        warnings.push(
            "native preview surface attach is not wired yet (E4D2) — bitmap fallback active"
                .into(),
        );
    }

    let session_id = format!(
        "preview-{}",
        reg.next_id.fetch_add(1, Ordering::Relaxed)
    );

    let surface = BitmapSurface::new(doc.canvas.width, doc.canvas.height);
    let req = PreviewOpenRequest {
        project_dir: dir,
        document: doc,
        ffmpeg_path: None,
        ffprobe_path: None,
        annotations,
        captions,
        surface: Some(Box::new(surface)),
    };
    let session = PreviewSession::open(req).map_err(|err| err.to_string())?;
    warnings.extend(session.warnings().iter().cloned());

    // One active preview per project: close predecessors.
    {
        let mut map = reg.sessions.lock().map_err(|_| "preview registry poisoned".to_string())?;
        let stale: Vec<String> = map
            .iter()
            .filter(|(_, e)| e.project_id == project_id)
            .map(|(k, _)| k.clone())
            .collect();
        for k in stale {
            if let Some(mut old) = map.remove(&k) {
                old.session.close();
            }
        }
        map.insert(
            session_id.clone(),
            PreviewEntry {
                session,
                project_id,
                last_time_emit: Instant::now(),
            },
        );
    }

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

/// Drain events for a session right after open (open may emit warnings).
fn emit_events_into(app: &tauri::AppHandle, reg: &PreviewRegistry, session_id: &str) -> R<()> {
    let mut map = reg.sessions.lock().map_err(|_| "preview registry poisoned".to_string())?;
    if let Some(entry) = map.get_mut(session_id) {
        emit_events(app, session_id, entry);
    }
    Ok(())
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

#[tauri::command]
pub fn editor_preview_seek(
    app: tauri::AppHandle,
    reg: State<'_, PreviewRegistry>,
    session_id: String,
    out_ms: i64,
) -> R<Value> {
    with_session_emit(&app, reg.inner(), &session_id, |s| {
        s.seek(out_ms);
        s.present_current().map_err(|err| err.to_string())
    })?;
    with_session(reg.inner(), &session_id, |s| state_payload(s, &session_id)).map_err(e)
}

#[tauri::command]
pub fn editor_preview_scrub(
    app: tauri::AppHandle,
    reg: State<'_, PreviewRegistry>,
    session_id: String,
    out_ms: i64,
) -> R<Value> {
    with_session_emit(&app, reg.inner(), &session_id, |s| {
        s.scrub(out_ms);
        s.present_current().map_err(|err| err.to_string())
    })?;
    with_session(reg.inner(), &session_id, |s| state_payload(s, &session_id)).map_err(e)
}

#[tauri::command]
pub fn editor_preview_step(
    app: tauri::AppHandle,
    reg: State<'_, PreviewRegistry>,
    session_id: String,
    delta_frames: i64,
) -> R<Value> {
    with_session_emit(&app, reg.inner(), &session_id, |s| {
        s.step(delta_frames).map_err(|err| err.to_string())?;
        s.present_current().map_err(|err| err.to_string())
    })?;
    with_session(reg.inner(), &session_id, |s| state_payload(s, &session_id)).map_err(e)
}

#[tauri::command]
pub fn editor_preview_frame(
    app: tauri::AppHandle,
    reg: State<'_, PreviewRegistry>,
    session_id: String,
    out_ms: Option<i64>,
) -> R<Value> {
    with_session_emit(&app, reg.inner(), &session_id, |s| {
        if let Some(ms) = out_ms {
            s.scrub(ms);
        }
        s.present_current().map_err(|err| err.to_string())
    })?;
    with_session(reg.inner(), &session_id, |s| {
        json!({
            "state": state_payload(s, &session_id),
            "presented": true,
        })
    })
    .map_err(e)
}

#[tauri::command]
pub fn editor_preview_state(
    reg: State<'_, PreviewRegistry>,
    session_id: String,
) -> R<Value> {
    with_session(reg.inner(), &session_id, |s| state_payload(s, &session_id)).map_err(e)
}

#[tauri::command]
pub fn editor_preview_stats(
    reg: State<'_, PreviewRegistry>,
    session_id: String,
) -> R<Value> {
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
pub fn editor_preview_tick(
    app: tauri::AppHandle,
    reg: State<'_, PreviewRegistry>,
    session_id: String,
    dt_ms: i64,
) -> R<Value> {
    with_session_emit(&app, reg.inner(), &session_id, |s| {
        s.tick(dt_ms).map_err(|err| err.to_string())
    })?;
    with_session(reg.inner(), &session_id, |s| state_payload(s, &session_id)).map_err(e)
}

#[tauri::command]
pub fn editor_preview_resize(
    app: tauri::AppHandle,
    reg: State<'_, PreviewRegistry>,
    session_id: String,
    width: u32,
    height: u32,
    _dpi: Option<f64>,
) -> R<Value> {
    with_session_emit(&app, reg.inner(), &session_id, |s| {
        s.resize_surface(width, height).map_err(|err| err.to_string())
    })?;
    Ok(json!({ "ok": true }))
}

#[tauri::command]
pub fn editor_preview_close(
    app: tauri::AppHandle,
    reg: State<'_, PreviewRegistry>,
    session_id: String,
) -> R<Value> {
    let mut map = reg.sessions.lock().map_err(|_| "preview registry poisoned".to_string())?;
    if let Some(mut entry) = map.remove(&session_id) {
        entry.session.close();
        emit_events(&app, &session_id, &mut entry);
    }
    Ok(json!({ "ok": true }))
}
