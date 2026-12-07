//! ComfyUI episode runner commands (W-071) — the Tauri surface for
//! `nexusvl_core::comfyui`, a Rust port of `D:\tools\Runner\vi\runner.py`.
//!
//! Contract (fixed for SPARK — do not change command names, arg or event
//! shapes):
//! - `comfyui_status()` → `{ok, version?, queue_running, queue_pending, error?}`
//! - `comfyui_scan(episode_dir, out_dir?, variants?, start_frame?)` →
//!   `{frames, pairs, prompts_file?, out_dir, done, todo}` — `start_frame`
//!   is the frame the run starts at (0 = the whole episode).
//! - `comfyui_start(args)` → `{run_id}`; one active run at a time
//! - `comfyui_cancel(run_id)` → `{}` — interrupt + clear queue
//! - `comfyui_last_run(out_dir)` → `{ok, run|null}` — the persisted record
//!   of the previous run (`<out_dir>/_run/last-run.json`, F-N9)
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
    start_frame: Option<i64>,
) -> R<Value> {
    let ep = PathBuf::from(&episode_dir);
    let out = out_dir.map(PathBuf::from);
    let variants = variants.unwrap_or(comfyui::DEFAULT_VARIANTS);
    let start_frame = start_frame.unwrap_or(0).max(0);
    tauri::async_runtime::spawn_blocking(move || {
        comfyui::scan_episode(&ep, out.as_deref(), variants, start_frame)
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
    /// The frame number the run starts at: the pairs whose first frame is
    /// earlier are skipped (absent/0 = from the beginning).
    pub start_frame: Option<i64>,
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
        start_frame: args.start_frame.unwrap_or(0).max(0),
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

// ---------------------------------------------------------------------------
// F-N9 — persisted run state: read side
// ---------------------------------------------------------------------------

/// Integer field reader: accepts a JSON number (or a numeric string).
fn json_i64(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f.round() as i64)),
        Value::String(s) => s.trim().parse::<f64>().ok().map(|f| f.round() as i64),
        _ => None,
    }
}

/// Timestamp field reader → epoch milliseconds. The record is written with
/// epoch-millis numbers; an ISO-8601 string is accepted too and converted,
/// because the UI feeds the value straight into `shortAgo(ms)` — a string
/// would render as "—" instead of "3 min ago".
fn json_ms(v: Option<&Value>) -> i64 {
    match v {
        Some(Value::Number(n)) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f.round() as i64))
            .unwrap_or(0),
        Some(Value::String(s)) => {
            let t = s.trim();
            if let Ok(f) = t.parse::<f64>() {
                return f.round() as i64;
            }
            iso_to_ms(t).unwrap_or(0)
        }
        _ => 0,
    }
}

/// Days since 1970-01-01 for a civil (proleptic Gregorian) date.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400; // [0, 399]
    let mp = (m + 9) % 12; // March = 0
    let doy = (153 * mp + 2) / 5 + d - 1; // [0, 365]
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy; // [0, 146096]
    era * 146097 + doe - 719468
}

/// RFC 3339 / ISO-8601 timestamp → epoch milliseconds (no chrono/time dep).
/// Accepts "YYYY-MM-DDTHH:MM:SS[.fff][Z|±HH:MM]".
fn iso_to_ms(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    if b[10] != b'T' && b[10] != b' ' {
        return None;
    }
    let num = |a: usize, z: usize| -> Option<i64> { s.get(a..z)?.parse::<i64>().ok() };
    let (y, mo, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (h, mi, se) = (num(11, 13)?, num(14, 16)?, num(17, 19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    let mut idx = 19;
    let mut frac_ms = 0i64;
    if b.get(idx) == Some(&b'.') {
        idx += 1;
        let start = idx;
        while idx < b.len() && b[idx].is_ascii_digit() {
            idx += 1;
        }
        let digits = s.get(start..idx)?;
        if digits.is_empty() {
            return None;
        }
        let mut v = 0i64;
        for (i, ch) in digits.chars().enumerate() {
            if i < 3 {
                v = v * 10 + (ch as i64 - '0' as i64);
            }
        }
        frac_ms = v * 10i64.pow(3 - digits.len().min(3) as u32);
    }
    let mut offset_min = 0i64;
    match b.get(idx) {
        None => {}
        Some(b'Z') | Some(b'z') => idx += 1,
        Some(c @ (b'+' | b'-')) => {
            let sign = if *c == b'-' { -1 } else { 1 };
            let oh = num(idx + 1, idx + 3)?;
            let om = num(idx + 4, idx + 6)?;
            offset_min = sign * (oh * 60 + om);
            idx += 6;
        }
        Some(_) => return None,
    }
    if idx != b.len() {
        return None;
    }
    let secs = days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + se - offset_min * 60;
    Some(secs * 1000 + frac_ms)
}

/// Normalize a persisted run record into the exact shape the UI expects
/// (`LastRun` in `apps/desktop/src/lib/types.ts`):
/// `{run_id, started_at, updated_at, status, done, total, failed, errors}`.
/// Missing/odd fields degrade to neutral values — the banner must render
/// even for a half-written record.
fn normalize_last_run(v: &Value) -> Option<Value> {
    let obj = v.as_object()?;
    let run_id = obj
        .get("run_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut status = obj
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if status.is_empty() {
        status = "unknown".to_string();
    }
    let started_at = json_ms(obj.get("started_at"));
    let updated_at = json_ms(obj.get("updated_at"));
    let done = json_i64(obj.get("done")).unwrap_or(0);
    let total = json_i64(obj.get("total")).unwrap_or(0);
    let failed = json_i64(obj.get("failed")).unwrap_or(0);
    let errors: Vec<String> = obj
        .get("errors")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    Some(json!({
        "run_id": run_id,
        "started_at": started_at,
        "updated_at": updated_at,
        "status": status,
        "done": done,
        "total": total,
        "failed": failed,
        "errors": errors,
    }))
}

/// Read + normalize `<out_dir>/_run/last-run.json`. A missing, unreadable
/// or corrupt file is NOT an error: the banner is simply hidden.
fn load_last_run_value(out_dir: &str) -> Value {
    let dir = PathBuf::from(out_dir);
    // Authoritative: the core reader owns the record format and maps a
    // leftover `running` (process died mid-run) to `crashed`.
    if let Some(run) = comfyui::read_last_run(&dir) {
        if let Ok(v) = serde_json::to_value(&run) {
            return json!({ "ok": true, "run": v });
        }
    }
    // Tolerant fallback: a record the strict reader rejects (missing field,
    // ISO timestamp, null errors) still renders in the banner instead of
    // making it vanish.
    let path = comfyui::last_run_path(&dir);
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return json!({ "ok": false, "run": Value::Null });
    };
    let Ok(v) = serde_json::from_str::<Value>(&raw) else {
        return json!({ "ok": false, "run": Value::Null });
    };
    match normalize_last_run(&v) {
        Some(run) => json!({ "ok": true, "run": run }),
        None => json!({ "ok": false, "run": Value::Null }),
    }
}

/// `comfyui_last_run(out_dir)` → `{ok, run|null}` — the previous run's
/// persisted record (F-N9). Read-only; the UI shows it as a banner after a
/// scan and hides it silently when there is no record (or when the binary
/// predates the command).
#[tauri::command]
pub async fn comfyui_last_run(out_dir: String) -> R<Value> {
    tauri::async_runtime::spawn_blocking(move || load_last_run_value(&out_dir))
        .await
        .map_err(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_record_is_passed_through() {
        let v = serde_json::json!({
            "run_id": "run-42-0",
            "started_at": 1_700_000_000_000i64,
            "updated_at": 1_700_000_060_000i64,
            "status": "done",
            "done": 41,
            "total": 118,
            "failed": 3,
            "errors": ["CUDA out of memory", "disk write failed"],
        });
        let n = normalize_last_run(&v).expect("normalizes");
        assert_eq!(n["run_id"], "run-42-0");
        assert_eq!(n["started_at"], 1_700_000_000_000i64);
        assert_eq!(n["updated_at"], 1_700_000_060_000i64);
        assert_eq!(n["status"], "done");
        assert_eq!(n["done"], 41);
        assert_eq!(n["total"], 118);
        assert_eq!(n["failed"], 3);
        assert_eq!(n["errors"].as_array().map(|a| a.len()), Some(2));
    }

    #[test]
    fn iso_timestamp_is_converted_to_millis() {
        // 2026-12-05T21:00:00Z
        let v = serde_json::json!({
            "run_id": "r",
            "started_at": "2026-12-05T21:00:00Z",
            "updated_at": "2026-12-05T21:03:00Z",
        });
        let n = normalize_last_run(&v).expect("normalizes");
        let started = n["started_at"].as_i64().expect("number");
        let updated = n["updated_at"].as_i64().expect("number");
        assert!(started > 1_700_000_000_000, "ms epoch, got {started}");
        assert_eq!(updated - started, 180_000);
    }

    #[test]
    fn missing_and_broken_fields_degrade() {
        let n = normalize_last_run(&serde_json::json!({})).expect("normalizes");
        assert_eq!(n["run_id"], "");
        assert_eq!(n["status"], "unknown");
        assert_eq!(n["done"], 0);
        assert_eq!(n["total"], 0);
        assert_eq!(n["failed"], 0);
        assert!(n["errors"].as_array().expect("array").is_empty());
        assert_eq!(n["updated_at"], 0);
    }

    #[test]
    fn missing_file_is_not_an_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let out = load_last_run_value(dir.path().to_str().expect("utf8"));
        assert_eq!(out["ok"], false);
        assert!(out["run"].is_null());
    }

    #[test]
    fn corrupt_file_is_not_an_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let run_dir = dir.path().join("_run");
        std::fs::create_dir_all(&run_dir).expect("mkdir");
        std::fs::write(run_dir.join("last-run.json"), "{not json").expect("write");
        let out = load_last_run_value(dir.path().to_str().expect("utf8"));
        assert_eq!(out["ok"], false);
        assert!(out["run"].is_null());
    }

    #[test]
    fn record_on_disk_is_read_and_normalized() {
        let dir = tempfile::tempdir().expect("tempdir");
        let run_dir = dir.path().join("_run");
        std::fs::create_dir_all(&run_dir).expect("mkdir");
        std::fs::write(
            run_dir.join("last-run.json"),
            r#"{"run_id":"run-7","started_at":1700000000000,"updated_at":1700000060000,
                "status":"running","done":5,"total":118,"failed":1,"errors":["boom"]}"#,
        )
        .expect("write");
        let out = load_last_run_value(dir.path().to_str().expect("utf8"));
        assert_eq!(out["ok"], true);
        assert_eq!(out["run"]["run_id"], "run-7");
        assert_eq!(out["run"]["updated_at"], 1_700_000_060_000i64);
        assert_eq!(out["run"]["failed"], 1);
        assert_eq!(out["run"]["errors"][0], "boom");
        // A record left in `running` means the process died mid-run.
        assert_eq!(out["run"]["status"], "crashed");
    }
}
