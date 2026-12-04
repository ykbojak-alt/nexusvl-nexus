//! OS-wide record hotkey (W-070.19).
//!
//! The accelerator lives in `Settings.recorder_hotkey` ("" = off) and is a
//! tauri-plugin-global-shortcut string ("Ctrl+Shift+F9"). `apply` re-registers
//! it; called once at startup and from `set_settings` whenever the key is
//! patched. Pressing the combo toggles recording through the same
//! `start_inner`/`stop_inner` paths the Record page uses, so both engines
//! (native WGC and the sidecar fallback) and all busy gates behave identically.
//!
//! The hotkey starts with the Record page defaults (full screen + microphone,
//! 30 fps) — it is the "oh no, I forgot to hit record" path, not a second
//! configuration surface.

use serde_json::json;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use crate::recorder_cmds::{RecorderSlot, start_inner, stop_inner};
use crate::recorder_native::NativeSlot;
use crate::App;
use nexusvl_recorder::{RecorderStatus, RecordingSpec};

/// (Re)register the configured accelerator. Safe to call repeatedly: all
/// registrations are ours (`unregister_all`), so a settings change just swaps
/// the combo. An empty or unparsable value leaves nothing registered.
pub fn apply(app: &AppHandle) {
    let accel = app.state::<App>().core.settings().recorder_hotkey.trim().to_string();
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    if accel.is_empty() {
        return;
    }
    let shortcut = match accel.parse::<Shortcut>() {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!("Ignoring invalid global hotkey '{accel}': {e}");
            return;
        }
    };
    if let Err(e) = gs.on_shortcut(shortcut, |app, _sc, ev| {
        // Key-repeat floods would queue toggle storms; act on press only.
        if ev.state == ShortcutState::Pressed {
            let app = app.clone();
            tauri::async_runtime::spawn(async move { toggle(&app).await });
        }
    }) {
        tracing::warn!("Couldn't register global hotkey '{accel}': {e}");
        let _ = app.emit("nexusvl://recorder-hotkey", json!({ "ok": false, "error": format!("hotkey '{accel}' is taken by another app") }));
    }
}

/// Whether either engine is mid-recording (or a start is in flight — the
/// start gate is held for the whole `pipeline.start`, so try_lock failing
/// means "busy", same as `recorder_status` reporting it).
fn recording_now(app: &AppHandle) -> bool {
    let slot = app.state::<RecorderSlot>();
    if slot.start_gate.try_lock().is_err() {
        return true;
    }
    if let Ok(g) = app.state::<NativeSlot>().session.try_lock() {
        if g.is_some() {
            return true;
        }
    }
    if let Ok(g) = slot.rec.try_lock() {
        if let Some(r) = g.as_ref() {
            return matches!(r.status(), RecorderStatus::Recording { .. });
        }
    }
    false
}

async fn toggle(app: &AppHandle) {
    let (slot, nslot) = (app.state::<RecorderSlot>(), app.state::<NativeSlot>());
    let payload = if recording_now(app) {
        match stop_inner(app, slot.inner(), nslot.inner()).await {
            Ok(mut v) => {
                v["action"] = json!("stop");
                v["ok"] = json!(true);
                v
            }
            Err(e) => json!({ "ok": false, "error": e }),
        }
    } else {
        // Mirrors the Record page's DEFAULT_CAPTURE essentials: primary
        // display, microphone on, 30 fps, balanced quality (backend default).
        let spec = RecordingSpec { audio: true, fps: 30, ..Default::default() };
        match start_inner(app, slot.inner(), nslot.inner(), Some(spec)).await {
            Ok(()) => json!({ "ok": true, "action": "start" }),
            Err(e) => json!({ "ok": false, "error": e }),
        }
    };
    // The Record page listens and refreshes/notifies; nothing else needs it.
    let _ = app.emit("nexusvl://recorder-hotkey", payload);
}

