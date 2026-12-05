//! ComfyUI episode runner commands (W-071) — the Tauri surface for
//! `nexusvl_core::comfyui`, a Rust port of `D:\tools\Runner\vi\runner.py`.
//!
//! Contract (fixed for SPARK — do not change command names, arg or event
//! shapes):
//! - `comfyui_status()` → `{ok, version?, queue_running, queue_pending, error?}`
//! - `comfyui_scan(episode_dir, out_dir?, variants?)` → `{frames, pairs,
//!   prompts_file?, out_dir, done, todo}`
//! - `comfyui_start(args)` → `{run_id}`; one active run at a time
//! - `comfyui_cancel(run_id)` → `{}` — interrupt + clear queue
//! - events `nexusvl://comfy` with `{type:'run'|'clip', …}` payloads
//!
//! Base URL: `settings.comfyuiUrl` (empty → `http://127.0.0.1:8188`).
//! Chosen over a per-form field so every caller (agent page, future UI)
//! shares one configured endpoint; `base_url` args on start/status/cancel
//! remain as per-call overrides without breaking the contract.

use super::{e, App, R};
use nexusvl_core::comfyui::{self, Client, ComfyEvent, RunSpec};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};

/// Active runs: run_id → cancel flag. The entry is removed when the
/// runner task finishes, so "already running" = key present. `Arc` inside
/// so a clone can move into the 'static runner task.
#[derive(Clone, Default)]
pub struct ComfyRuns {
    map: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
}

impl ComfyRuns {
    fn insert(&self, run_id: &str, flag: Arc<AtomicBool>) -> bool {
        self.map
            .lock()
            .map(|mut m| m.insert(run_id.to_string(), flag).is_none())
            .unwrap_or(false)
    }

    fn cancel(&self, run_id: &str) -> bool {
        self.map
            .lock()
            .ok()
            .and_then(|m| m.get(run_id).cloned())
            .is_some_and(|f| {
                f.store(true, Ordering::Relaxed);
                true
            })
    }

    fn remove(&self, run_id: &str) {
        if let Ok(mut m) = self.map.lock() {
            m.remove(run_id);
        }
    }
}

fn resolve_base(st: &State<'_, App>, override_url: Option<&str>) -> String {
    if let Some(u) = override_url.map(str::trim).filter(|u| !u.is_empty()) {
        return u.trim_end_matches('/').to_string();
    }
    let configured = st.core.settings().comfyui_url;
    let configured = configured.trim();
    if configured.is_empty() {
        comfyui::DEFAULT_BASE_URL.to_string()
    } else {
        configured.to_string()
    }
    .trim_end_matches('/')
    .to_string()
}

/// `{ok, url, version?, queue_running, queue_pending, error?}` —
/// unreachable ComfyUI reports `ok:false` + `error` + `url`, never a
/// command failure.
#[tauri::command]
pub async fn comfyui_status(st: State<'_, App>, base_url: Option<String>) -> R<Value> {
    let client = Client::new(&resolve_base(&st, base_url.as_deref()));
    Ok(comfyui::status(&client).await)
}

/// Episode scan: `\d+.png` frames → consecutive pairs → prompt coverage
/// from `H3_prompts_*.md` → done/todo vs `out_dir` (default
/// `<episode>/VIDEO_NEW`). Blocking fs walk — spawn_blocking.
#[tauri::command]
pub async fn comfyui_scan(
    episode_dir: String,
    out_dir: Option<String>,
    variants: Option<i64>,
) -> R<Value> {
    let ep = PathBuf::from(&episode_dir);
    let out = out_dir.map(PathBuf::from);
    let variants = variants.unwrap_or(comfyui::DEFAULT_VARIANTS);
    tauri::async_runtime::spawn_blocking(move || {
        comfyui::scan_episode(&ep, out.as_deref(), variants)
            .map(|s| serde_json::to_value(s).unwrap_or(Value::Null))
            .map_err(e)
    })
    .await
    .map_err(e)?
}

/// `comfyui_start` wire args (camelCase).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartArgs {
    pub episode_dir: String,
    pub out_dir: Option<String>,
    pub variants: Option<i64>,
    pub clip_seconds: Option<f64>,
    pub turbo: Option<bool>,
    pub aspect: Option<String>,
    pub seed_max: Option<i64>,
    /// Wait for an empty `/queue` before every submit (runner.py
    /// semantics: manual ComfyUI runs keep priority). Default true.
    pub wait_for_empty_queue: Option<bool>,
    /// Max seconds to wait for an empty queue per clip; 0/absent =
    /// unlimited. On expiry the clip errors and the run continues.
    pub wait_max_seconds: Option<i64>,
    /// Optional per-call override; empty/missing → settings.comfyuiUrl.
    pub base_url: Option<String>,
}

static RUN_SEQ: AtomicU64 = AtomicU64::new(0);

/// Start an episode run. Returns `{run_id}`; a second start while one is
/// active is an error (contract).
#[tauri::command]
pub async fn comfyui_start(app: AppHandle, st: State<'_, App>, args: StartArgs) -> R<Value> {
    let ep = PathBuf::from(&args.episode_dir);
    if !ep.is_dir() {
        return Err(format!("episode dir not found: {}", ep.display()));
    }
    let spec = RunSpec {
        episode_dir: ep,
        out_dir: args.out_dir.map(PathBuf::from),
        variants: args.variants.unwrap_or(comfyui::DEFAULT_VARIANTS).max(1),
        clip_seconds: args.clip_seconds.unwrap_or(comfyui::DEFAULT_CLIP_SECONDS),
        turbo: args.turbo.unwrap_or(true),
        aspect: args.aspect.unwrap_or_else(|| "9:16".into()),
        seed_max: args.seed_max.unwrap_or(comfyui::DEFAULT_SEED_MAX),
        wait_for_empty_queue: args.wait_for_empty_queue.unwrap_or(true),
        wait_max_seconds: args.wait_max_seconds.unwrap_or(0).max(0),
    };
    // Validate aspect up front so a typo fails the command, not the run.
    comfyui::aspect_label(&spec.aspect).map_err(e)?;

    let runs = app.state::<ComfyRuns>().inner().clone();
    let run_id = format!(
        "run-{}-{}",
        nexusvl_core::util::now_ms(),
        RUN_SEQ.fetch_add(1, Ordering::Relaxed)
    );
    let cancel = Arc::new(AtomicBool::new(false));
    if !runs.insert(&run_id, cancel.clone()) {
        return Err("a comfyui run is already active".into());
    }

    let base = resolve_base(&st, args.base_url.as_deref());
    let client = Client::new(&base);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<ComfyEvent>();

    // Forward core events to the webview as `nexusvl://comfy`.
    let emit_app = app.clone();
    tauri::async_runtime::spawn(async move {
        while let Some(ev) = rx.recv().await {
            if let Ok(v) = serde_json::to_value(&ev) {
                let _ = emit_app.emit("nexusvl://comfy", v);
            }
        }
    });

    let rid = run_id.clone();
    tauri::async_runtime::spawn(async move {
        let out = comfyui::run_episode(&client, &spec, &rid, tx, cancel).await;
        if let Some(err) = out.error {
            tracing::warn!("comfyui run {rid} finished with error: {err}");
        }
        runs.remove(&rid);
    });

    Ok(json!({ "run_id": run_id }))
}

/// Cancel a run: flag the runner (it interrupts + clears the queue when it
/// notices, within ~500 ms) AND fire interrupt/clear immediately so a
/// long submit-gap doesn't leave ComfyUI busy. Unknown id → error.
#[tauri::command]
pub async fn comfyui_cancel(app: AppHandle, st: State<'_, App>, run_id: String, base_url: Option<String>) -> R<Value> {
    let runs = app.state::<ComfyRuns>().inner().clone();
    if !runs.cancel(&run_id) {
        return Err(format!("no active comfyui run '{run_id}'"));
    }
    let base = resolve_base(&st, base_url.as_deref());
    let client = Client::new(&base);
    let _ = client.interrupt().await;
    let _ = client.clear_queue().await;
    Ok(json!({}))
}
