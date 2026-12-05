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

/// Per-run shared state: cancel flag + the runner's in-flight
/// `prompt_id` slot (lets cancel target OUR prompt only). `Arc` inside
/// so a clone can move into the 'static runner task.
#[derive(Default)]
pub struct ComfyRun {
    cancel: Arc<AtomicBool>,
    prompt_slot: comfyui::ActivePromptSlot,
}

/// Active runs: run_id → state. The entry is removed when the runner
/// task finishes, so "already running" = key present.
#[derive(Clone, Default)]
pub struct ComfyRuns {
    map: Arc<Mutex<HashMap<String, Arc<ComfyRun>>>>,
}

impl ComfyRuns {
    fn insert(&self, run_id: &str, run: Arc<ComfyRun>) -> bool {
        self.map
            .lock()
            .map(|mut m| m.insert(run_id.to_string(), run).is_none())
            .unwrap_or(false)
    }

    /// Flag the run for cancel and hand back its state so the caller
    /// can read the in-flight prompt_id for a scoped remote cancel.
    fn cancel(&self, run_id: &str) -> Option<Arc<ComfyRun>> {
        let run = self
            .map
            .lock()
            .ok()
            .and_then(|m| m.get(run_id).cloned())?;
        run.cancel.store(true, Ordering::Relaxed);
        Some(run)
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
    let base = resolve_base(&st, base_url.as_deref());
    // Invalid URL → honest ok:false; the error never echoes the URL
    // (it may contain credentials — validate_base_url rejects those).
    if let Err(e) = comfyui::validate_base_url(&base) {
        return Ok(json!({ "ok": false, "error": format!("{e:#}") }));
    }
    let client = Client::new(&base);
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
    /// Max seconds per clip across all attempts; 0/absent = 7200 s
    /// (generous — one hung clip can't stall an overnight run).
    pub clip_timeout_seconds: Option<i64>,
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
        clip_timeout_seconds: args.clip_timeout_seconds.unwrap_or(7200).max(0),
        active_prompt: None, // set below once the run state exists
    };
    // Validate aspect up front so a typo fails the command, not the run.
    comfyui::aspect_label(&spec.aspect).map_err(e)?;

    let base = resolve_base(&st, args.base_url.as_deref());
    comfyui::validate_base_url(&base).map_err(e)?;

    let runs = app.state::<ComfyRuns>().inner().clone();
    let run_id = format!(
        "run-{}-{}",
        nexusvl_core::util::now_ms(),
        RUN_SEQ.fetch_add(1, Ordering::Relaxed)
    );
    let run = Arc::new(ComfyRun::default());
    // Share the prompt_id slot between runner and cancel path.
    let mut spec = spec;
    spec.active_prompt = Some(run.prompt_slot.clone());
    if !runs.insert(&run_id, run.clone()) {
        return Err("a comfyui run is already active".into());
    }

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
        let cancel = run.cancel.clone();
        let out = comfyui::run_episode(&client, &spec, &rid, tx, cancel).await;
        if let Some(err) = out.error {
            tracing::warn!("comfyui run {rid} finished with error: {err}");
        }
        runs.remove(&rid);
    });

    Ok(json!({ "run_id": run_id }))
}

/// Cancel a run: flag the runner (it notices within ~500 ms and does a
/// scoped remote cancel itself) AND fire a scoped remote cancel now so
/// a long submit-gap doesn't leave our prompt queued. The remote side
/// deletes/interrupts ONLY our prompt_id — manual ComfyUI runs the user
/// queued meanwhile are untouched. Unknown id → error.
#[tauri::command]
pub async fn comfyui_cancel(app: AppHandle, st: State<'_, App>, run_id: String, base_url: Option<String>) -> R<Value> {
    let runs = app.state::<ComfyRuns>().inner().clone();
    let Some(run) = runs.cancel(&run_id) else {
        return Err(format!("no active comfyui run '{run_id}'"));
    };
    let base = resolve_base(&st, base_url.as_deref());
    if comfyui::validate_base_url(&base).is_err() {
        return Ok(json!({})); // runner will still stop locally
    }
    let client = Client::new(&base);
    comfyui::cancel_in_flight(&client, Some(&run.prompt_slot)).await;
    Ok(json!({}))
}
