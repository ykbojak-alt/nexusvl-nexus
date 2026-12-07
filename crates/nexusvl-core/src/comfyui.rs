//! ComfyUI episode runner (W-071) — Rust port of `D:\tools\Runner\vi\runner.py`.
//!
//! Generates every FL2VA clip of one episode through a local ComfyUI
//! (`MiniMaxH3ImageToVideo` FL2VA + VedaSparseAttention + turbo-LoRA),
//! `variants` seeds per neighbouring frame pair, output
//! `<out>/<first>-<last>_v<k>.mp4`.
//!
//! Contract (fixed for SPARK — do not change shapes):
//! - commands live in `apps/desktop/src-tauri/src/comfyui_cmds.rs`;
//! - progress events go out as `nexusvl://comfy` payloads built from
//!   [`ComfyEvent`] (serde `type`-tagged: `run` / `clip`);
//! - `clip_seconds` is a parameter, but only `5.0` hits the compiled Veda
//!   kernel shape on the reference machine — other values are logged as a
//!   warning (a different length is a new Triton kernel → `ptxas
//!   0xC0000142` there).
//!
//! Deliberate deviations from runner.py, all documented:
//! - `stage()` copied PNGs into ComfyUI's `input/` dir; we upload via
//!   `POST /upload/image` instead (no shared filesystem assumption).
//! - runner.py polled `/queue` + `/history` only; we additionally attach a
//!   `/ws?clientId=` listener for live `progress` events. Completion stays
//!   history-poll authoritative (runner.py semantics), WS only enriches.
//! - `wait_for_empty_queue` (default true) preserves "manual runs keep
//!   priority" — the queue is re-checked before EVERY submit, like the
//!   original's inner `while True`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::mpsc;

pub const DEFAULT_BASE_URL: &str = "http://127.0.0.1:8188";
pub const DEFAULT_CLIP_SECONDS: f64 = 5.0;
pub const DEFAULT_VARIANTS: i64 = 3;
pub const DEFAULT_SEED_MAX: i64 = 2_147_483_647;
const MIN_CLIP_BYTES: u64 = 100_000;
const DEFAULT_ATTEMPTS: u32 = 3;
const RETRY_WAIT: Duration = Duration::from_secs(90);
const SUBMIT_RETRY_WAIT: Duration = Duration::from_secs(30);
const QUEUE_EMPTY_POLL: Duration = Duration::from_secs(5);
const HISTORY_POLL: Duration = Duration::from_secs(20);
const CANCEL_TICK: Duration = Duration::from_millis(500);
/// Per-request HTTP cap — a wedged ComfyUI must not hang a call forever
/// (the per-clip deadline bounds the clip as a whole on top of this).
const HTTP_TIMEOUT: Duration = Duration::from_secs(300);
/// Consecutive `/history` transport failures before the clip is failed
/// (and thus eligible for the bounded attempts retry). ~10 s at the
/// error-recheck cadence — covers model reloads, not dead servers.
const HISTORY_ERR_MAX: u32 = 10;
const HISTORY_ERR_RETRY: Duration = Duration::from_secs(1);

// ------------------------------------------------------------------ events

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Running,
    Done,
    Cancelled,
    Error,
    /// Only ever produced when READING `_run/last-run.json`: a run left
    /// `running` on disk means the process died mid-run (F-N9). Never
    /// emitted as a live event.
    Crashed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipStatus {
    Queued,
    Uploading,
    Running,
    Retrying,
    Done,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipProgress {
    pub value: i64,
    pub max: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node: Option<String>,
}

/// One `nexusvl://comfy` event payload (`#[serde(tag = "type")]`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ComfyEvent {
    Run {
        run_id: String,
        status: RunStatus,
        done: i64,
        total: i64,
        /// Transient runner note (e.g. "waiting for ComfyUI queue to
        /// drain"). Additive — older consumers ignore it.
        #[serde(skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        /// Clips that ended in `error` so far (F-N6) — makes "done 40/118,
        /// 3 failed" legible instead of a bare `done` that hides failures.
        #[serde(skip_serializing_if = "Option::is_none")]
        failed: Option<i64>,
        /// Last few unique clip error lines (F-N6), newest last.
        #[serde(skip_serializing_if = "Option::is_none")]
        errors: Option<Vec<String>>,
    },
    Clip {
        run_id: String,
        first: String,
        last: String,
        variant: i64,
        status: ClipStatus,
        #[serde(skip_serializing_if = "Option::is_none")]
        progress: Option<ClipProgress>,
        #[serde(skip_serializing_if = "Option::is_none")]
        attempt: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        seed: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
}

// ------------------------------------------------------------------ client

/// Thin async client over the ComfyUI HTTP API (`base` has no trailing `/`).
#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: String,
}

impl Client {
    pub fn new(base: &str) -> Self {
        Client {
            http: reqwest::Client::builder()
                .timeout(HTTP_TIMEOUT)
                .build()
                .unwrap_or_else(|_| reqwest::Client::new()),
            base: base.trim_end_matches('/').to_string(),
        }
    }

    pub fn base_url(&self) -> &str {
        &self.base
    }

    /// `GET /system_stats` — connectivity + version probe.
    pub async fn system_stats(&self) -> Result<Value> {
        self.http
            .get(format!("{}/system_stats", self.base))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await
            .context("system_stats json")
    }

    /// `GET /queue` → `{queue_running: [[..prompt_id..]..], queue_pending: [...]}`.
    pub async fn queue(&self) -> Result<Value> {
        self.http
            .get(format!("{}/queue", self.base))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await
            .context("queue json")
    }

    /// `POST /upload/image` (multipart `image` + `type=input`,
    /// `overwrite=true`) — replaces runner.py's `stage()` copy into the
    /// ComfyUI input dir. Returns the name to feed `LoadImage` (with
    /// `subfolder/` prefix when the server reports one).
    pub async fn upload_image(&self, path: &Path) -> Result<String> {
        let bytes = tokio::fs::read(path)
            .await
            .with_context(|| format!("read {}", path.display()))?;
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "frame.png".into());
        let part = reqwest::multipart::Part::bytes(bytes)
            .file_name(file_name)
            .mime_str("image/png")
            .context("multipart mime")?;
        let form = reqwest::multipart::Form::new()
            .part("image", part)
            .text("type", "input")
            .text("overwrite", "true");
        let v: Value = self
            .http
            .post(format!("{}/upload/image", self.base))
            .multipart(form)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await
            .context("upload/image json")?;
        let name = v
            .get("name")
            .and_then(Value::as_str)
            .context("upload/image response has no name")?
            .to_string();
        Ok(match v.get("subfolder").and_then(Value::as_str) {
            Some(sub) if !sub.is_empty() => format!("{sub}/{name}"),
            _ => name,
        })
    }

    /// `POST /prompt {prompt, client_id}` → `prompt_id`. Non-200 surfaces
    /// the response body (ComfyUI's node-error detail) in the error.
    pub async fn submit(&self, workflow: &Value, client_id: &str) -> Result<String> {
        let resp = self
            .http
            .post(format!("{}/prompt", self.base))
            .json(&json!({ "prompt": workflow, "client_id": client_id }))
            .send()
            .await?;
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            bail!("submit HTTP {status}: {}", truncate(&body, 400));
        }
        let v: Value = serde_json::from_str(&body).context("prompt response json")?;
        v.get("prompt_id")
            .and_then(Value::as_str)
            .map(str::to_string)
            .context("prompt response has no prompt_id")
    }

    /// `GET /history/{prompt_id}` → `{pid: {status, outputs, …}}`.
    pub async fn history(&self, prompt_id: &str) -> Result<Value> {
        self.http
            .get(format!("{}/history/{prompt_id}", self.base))
            .send()
            .await?
            .error_for_status()?
            .json()
            .await
            .context("history json")
    }

    /// `GET /view?filename=&subfolder=&type=` → raw bytes (output media).
    pub async fn view(&self, filename: &str, subfolder: &str, kind: &str) -> Result<Vec<u8>> {
        self.http
            .get(format!("{}/view", self.base))
            .query(&[
                ("filename", filename),
                ("subfolder", subfolder),
                ("type", kind),
            ])
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await
            .map(|b| b.to_vec())
            .context("view bytes")
    }

    /// `POST /interrupt` — stop the running prompt.
    pub async fn interrupt(&self) -> Result<()> {
        self.http
            .post(format!("{}/interrupt", self.base))
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }

    /// `DELETE /queue` — drop pending prompts.
    pub async fn clear_queue(&self) -> Result<()> {
        self.http
            .delete(format!("{}/queue", self.base))
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }

    /// `POST /queue {"delete":[ids]}` — remove OUR pending prompts by id
    /// without touching anything else in the queue (ComfyUI queue API).
    pub async fn delete_queue_prompts(&self, ids: &[String]) -> Result<()> {
        self.http
            .post(format!("{}/queue", self.base))
            .json(&json!({ "delete": ids }))
            .send()
            .await?
            .error_for_status()?;
        Ok(())
    }

    /// `ws(s)://…/ws?clientId=…` for the progress stream; `None` when the
    /// base URL can't map to a ws scheme (progress is optional anyway).
    pub fn ws_url(&self, client_id: &str) -> Option<String> {
        let url = if let Some(rest) = self.base.strip_prefix("http://") {
            format!("ws://{rest}")
        } else if let Some(rest) = self.base.strip_prefix("https://") {
            format!("wss://{rest}")
        } else {
            return None;
        };
        Some(format!("{url}/ws?clientId={client_id}"))
    }
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        s.chars().take(n).collect::<String>() + "…"
    }
}

/// Base-URL sanity for the commands: http(s) only, and NO userinfo —
/// reqwest errors embed the URL, so `user:pass@host` would leak into
/// clip/run error strings and events. Errors never echo the URL back.
pub fn validate_base_url(base: &str) -> Result<()> {
    let b = base.trim();
    if !(b.starts_with("http://") || b.starts_with("https://")) {
        bail!("comfyui url must start with http:// or https://");
    }
    if b.contains('@') {
        bail!("comfyui url must not contain credentials (user@host)");
    }
    Ok(())
}

/// `comfyui_status` payload — never hard-fails: unreachable ComfyUI is
/// `{ok:false, error}` so the UI can show an honest state.
pub async fn status(client: &Client) -> Value {
    let stats = client.system_stats().await;
    let queue = client.queue().await;
    match (stats, queue) {
        (Ok(s), Ok(q)) => {
            let version = s
                .pointer("/system/comfyui_version")
                .and_then(Value::as_str)
                .map(str::to_string);
            // /system_stats.devices[] → compact {name,type,vram_total,
            // vram_free} for the UI's free-VRAM display (optional field).
            let gpu_info = s.get("devices").and_then(Value::as_array).map(|devs| {
                Value::Array(
                    devs.iter()
                        .filter_map(|d| {
                            let name = d.get("name").and_then(Value::as_str)?;
                            let mut o = json!({ "name": name });
                            for k in ["type", "vram_total", "vram_free"] {
                                if let Some(v) = d.get(k) {
                                    o[k] = v.clone();
                                }
                            }
                            Some(o)
                        })
                        .collect(),
                )
            });
            let mut v = json!({
                "ok": true,
                "url": client.base_url(),
                "version": version,
                "queue_running": q.get("queue_running").and_then(Value::as_array).map_or(0, |a| a.len() as i64),
                "queue_pending": q.get("queue_pending").and_then(Value::as_array).map_or(0, |a| a.len() as i64),
            });
            if let Some(g) = gpu_info {
                v["gpu_info"] = g;
            }
            v
        }
        (Err(e), _) | (_, Err(e)) => json!({
            "ok": false,
            "url": client.base_url(),
            "error": format!("{e:#}"),
        }),
    }
}

// ------------------------------------------------------------------ scan

/// One neighbouring frame pair from the episode dir.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FramePair {
    pub first: String,
    pub last: String,
    pub has_prompt: bool,
}

/// `comfyui_scan` payload.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeScan {
    pub frames: i64,
    pub pairs: Vec<FramePair>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prompts_file: Option<String>,
    pub out_dir: String,
    pub done: i64,
    pub todo: i64,
}

fn is_frame_png(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() > 4
        && bytes[..bytes.len() - 4].iter().all(|b| b.is_ascii_digit())
        && name.ends_with(".png")
}

fn frame_stem(name: &str) -> i64 {
    name.trim_end_matches(".png").parse().unwrap_or(i64::MAX)
}

/// Sorted `\d+.png` files of `dir` (numeric order, like runner.py's
/// `key=int(x[:-4])`).
fn frame_files(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| is_frame_png(n))
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|n| frame_stem(n));
    v
}

/// Consecutive pairs `(fs[i], fs[i+1])` — runner.py `frames()`.
pub fn frame_pairs(files: &[String]) -> Vec<(String, String)> {
    files
        .windows(2)
        .map(|w| (w[0].clone(), w[1].clone()))
        .collect()
}

/// The number of a frame file (``"007.png"` → 7). A name that is not a
/// number reads as `i64::MAX` — such a frame sorts last.
fn frame_number(name: &str) -> i64 {
    frame_stem(name)
}

/// Whether the pair starts at or after `start_frame`: the run begins at
/// that frame, the pairs before it are skipped. A pair whose first frame
/// is exactly `start_frame` IS part of the run.
fn pair_at_or_after(pair: &(String, String), start_frame: i64) -> bool {
    if start_frame <= 0 {
        return true;
    }
    frame_number(&pair.0) >= start_frame
}

/// The pairs a run starting at `start_frame` renders — the whole list
/// when the start frame is 0.
pub fn pairs_from_frame(pairs: &[(String, String)], start_frame: i64) -> Vec<(String, String)> {
    pairs
        .iter()
        .filter(|p| pair_at_or_after(p, start_frame))
        .cloned()
        .collect()
}

/// The first frame number of a clip output name (``"001-002_v1.mp4"` → 1).
fn clip_first_frame(name: &str) -> Option<i64> {
    let rest = name.strip_suffix(".mp4")?;
    let (first, _) = rest.split_once('-')?;
    first.parse().ok()
}

/// Output file name for a clip: `<first>-<last>_v<k>.mp4` with `.png`
/// stripped from both stems (runner.py `first[:-4]`).
pub fn clip_dst_name(first: &str, last: &str, variant: i64) -> String {
    fn stem<'a>(n: &'a str) -> &'a str {
        n.trim_end_matches(".png")
    }
    format!("{}-{}_v{}.mp4", stem(first), stem(last), variant)
}

/// `^[0-9]+-[0-9]+_v[0-9]+\.mp4$` — the exact shape `clip_dst_name`
/// emits (frames are `\d+.png`, so stems are always digits). Anything
/// else in the out dir (timecode mp4s, stray renders) is not a clip.
fn is_clip_dst_name(name: &str) -> bool {
    fn digits(s: &str) -> bool {
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
    }
    let Some(rest) = name.strip_suffix(".mp4") else {
        return false;
    };
    let Some((a, bc)) = rest.split_once('-') else {
        return false;
    };
    let Some((b, v)) = bc.split_once("_v") else {
        return false;
    };
    digits(a) && digits(b) && digits(v)
}

/// `<out>/_meta/<dst-stem>.json` path (runner.py `meta_path`).
pub fn meta_path(out_dir: &Path, dst_name: &str) -> PathBuf {
    out_dir
        .join("_meta")
        .join(dst_name.trim_end_matches(".mp4").to_string() + ".json")
}

/// Read a previously written seed for this exact clip (`_meta` reuse).
pub fn meta_seed(out_dir: &Path, dst_name: &str) -> Option<i64> {
    let text = std::fs::read_to_string(meta_path(out_dir, dst_name)).ok()?;
    serde_json::from_str::<Value>(&text)
        .ok()?
        .get("seed")?
        .as_i64()
}

/// Write the `_meta` sidecar BEFORE submit (runner.py order): seed is
/// reused on retry/resume so a rerun doesn't reshuffle completed seeds.
pub fn write_meta(
    out_dir: &Path,
    dst_name: &str,
    first: &str,
    last: &str,
    variant: i64,
    seed: i64,
    seconds: f64,
    prompt_file: &str,
) -> Result<()> {
    let path = meta_path(out_dir, dst_name);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let v = json!({
        "first": first,
        "last": last,
        "variant": variant,
        "seed": seed,
        "seconds": seconds,
        "prompt_file": prompt_file,
    });
    std::fs::write(&path, serde_json::to_string_pretty(&v)?)?;
    Ok(())
}

// ------------------------------------------------------- last-run.json (F-N9)

/// On-disk run snapshot written to `<out>/_run/last-run.json` so an app
/// restart can still say "last run: 41/118, 3 errors, crashed" (F-N9).
/// Field names/shapes match the SPARK `LastRun` type exactly:
/// `started_at`/`updated_at` are epoch-millisecond numbers (UTC), `errors`
/// is ALWAYS an array (empty when none), `status` is a plain string.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LastRun {
    pub run_id: String,
    pub started_at: i64,
    pub updated_at: i64,
    pub status: String,
    pub done: i64,
    pub total: i64,
    pub failed: i64,
    #[serde(default)]
    pub errors: Vec<String>,
}

/// `<out>/_run/last-run.json`.
pub fn last_run_path(out_dir: &Path) -> PathBuf {
    out_dir.join("_run").join("last-run.json")
}

/// Write the snapshot atomically (temp + rename, like the mp4 publish) so
/// a crash mid-write never leaves a half JSON the reader chokes on.
/// Best-effort: persistence must never abort a run.
pub fn write_last_run(out_dir: &Path, run: &LastRun) {
    let path = last_run_path(out_dir);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let Ok(text) = serde_json::to_string_pretty(run) else {
        return;
    };
    let tmp = path.with_extension("json.tmp");
    if std::fs::write(&tmp, text).is_ok() {
        // Windows rename over an existing file needs the target gone first.
        let _ = std::fs::remove_file(&path);
        if std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

/// Read `<out>/_run/last-run.json` for the UI banner. Never fails on a
/// missing/corrupt file — a leftover `running` status is reported as
/// `crashed` (the process died mid-run; nothing is actually executing).
pub fn read_last_run(out_dir: &Path) -> Option<LastRun> {
    let text = std::fs::read_to_string(last_run_path(out_dir)).ok()?;
    let mut run: LastRun = serde_json::from_str(&text).ok()?;
    if run.status == "running" {
        run.status = "crashed".into();
    }
    Some(run)
}

/// Running tally kept inside `run_episode` and flushed to disk on start,
/// after every clip, and on the final state change.
struct RunRecord {
    run_id: String,
    started_at: i64,
    done: i64,
    total: i64,
    failed: i64,
    errors: Vec<String>,
}

/// `MAX_ERROR_LINES` newest unique error lines are retained for the
/// snapshot/event summary (F-N6) — enough to see the cause class, not a
/// wall of 118 identical lines.
const MAX_ERROR_LINES: usize = 3;

impl RunRecord {
    fn note_error(&mut self, err: &str) {
        self.failed += 1;
        let line = err.lines().next().unwrap_or(err).trim().to_string();
        // Unique set, newest last: drop an earlier duplicate, cap the tail.
        if let Some(pos) = self.errors.iter().position(|e| e == &line) {
            self.errors.remove(pos);
        }
        self.errors.push(line);
        if self.errors.len() > MAX_ERROR_LINES {
            let drop = self.errors.len() - MAX_ERROR_LINES;
            self.errors.drain(0..drop);
        }
    }

    fn snapshot(&self, status: RunStatus) -> LastRun {
        LastRun {
            run_id: self.run_id.clone(),
            started_at: self.started_at,
            updated_at: crate::util::now_ms(),
            status: status_name(status).to_string(),
            done: self.done,
            total: self.total,
            failed: self.failed,
            errors: self.errors.clone(),
        }
    }

    fn write(&self, out_dir: &Path, status: RunStatus) {
        write_last_run(out_dir, &self.snapshot(status));
    }
}

/// `RunStatus` → the snake_case wire string (matches serde).
fn status_name(s: RunStatus) -> &'static str {
    match s {
        RunStatus::Running => "running",
        RunStatus::Done => "done",
        RunStatus::Cancelled => "cancelled",
        RunStatus::Error => "error",
        RunStatus::Crashed => "crashed",
    }
}

/// Per-clip disk budget for the free-space precheck: a 5 s 9:16 clip is
/// ~1–3 MB, but .part + final + slack makes 4 MB a safe planning figure.
const BYTES_PER_CLIP: u64 = 4 * 1024 * 1024;

/// Free bytes available on the volume holding `dir` (creating it first so
/// the probe measures the real target). `None` when it can't be measured —
/// callers must treat that as "unknown, don't block the run".
#[cfg(windows)]
pub fn free_space(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(
            lp_directory_name: *const u16,
            lp_free_bytes_available: *mut u64,
            lp_total_number_of_bytes: *mut u64,
            lp_total_number_of_free_bytes: *mut u64,
        ) -> i32;
    }
    let _ = std::fs::create_dir_all(dir);
    let mut wide: Vec<u16> = dir.as_os_str().encode_wide().collect();
    wide.push(0);
    let mut free: u64 = 0;
    let ok = unsafe {
        GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut())
    };
    (ok != 0).then_some(free)
}

/// Unix: `statvfs(dir).f_bavail * f_frsize`. `None` if the call fails.
#[cfg(unix)]
pub fn free_space(dir: &Path) -> Option<u64> {
    use std::os::unix::ffi::OsStrExt;
    #[repr(C)]
    struct StatVfs {
        f_bsize: u64,
        f_frsize: u64,
        f_blocks: u64,
        f_bfree: u64,
        f_bavail: u64,
        f_files: u64,
        f_ffree: u64,
        f_favail: u64,
        f_fsid: u64,
        f_flag: u64,
        f_namemax: u64,
        f_spare: [u64; 6],
    }
    extern "C" {
        fn statvfs(path: *const std::os::raw::c_char, buf: *mut StatVfs) -> i32;
    }
    let _ = std::fs::create_dir_all(dir);
    let cpath = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    let mut st: StatVfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { statvfs(cpath.as_ptr(), &mut st) };
    (rc == 0).then(|| st.f_bavail.saturating_mul(st.f_frsize))
}

/// Free-space precheck against `clips × BYTES_PER_CLIP`. `Ok(())` when
/// there's room (or the volume size is unknowable); `Err(message)` when
/// the run must not start (F-N7).
fn check_free_space(out_dir: &Path, clips: i64) -> Result<()> {
    let Some(free) = free_space(out_dir) else {
        return Ok(()); // can't measure — don't block on a guess
    };
    let need = (clips.max(0) as u64).saturating_mul(BYTES_PER_CLIP);
    if free < need {
        bail!(
            "not enough disk space in {}: need ~{} MB for {} clips, {} MB free",
            out_dir.display(),
            need / 1_000_000,
            clips,
            free / 1_000_000
        );
    }
    Ok(())
}

/// `parse_md` port: `{(first,last): (prompt, seconds)}` in document order.
/// `clip_seconds` fills the "Picture 2 aligns with X.XX seconds" line and
/// the per-pair duration (runner.py hardcoded the module constant).
pub fn parse_md(text: &str, clip_seconds: f64) -> HashMap<(String, String), (String, f64)> {
    let block_re = Regex::new(r"(?m)^### ").unwrap();
    let head_re = Regex::new(
        r"\A\d+\.\s+frames\s+\d+\s*→\s*\d+\s*·\s*`([^`]+)`\s*→\s*`([^`]+)`",
    )
    .unwrap();
    let mut out = HashMap::new();
    for block in block_re.split(text) {
        let Some(caps) = head_re.captures(block) else {
            continue;
        };
        let (a, c) = (caps[1].to_string(), caps[2].to_string());
        let body = &block[caps.get(0).unwrap().end()..];
        let pm = field_until(body, "integrated_multimodal_description:", "overall_soundscape:");
        let sm = field_until(body, "overall_soundscape:", "non_diegetic_music:");
        let nm = field_until_end(body, "non_diegetic_music:");
        let prompt = [
            format!(
                "How the reference pictures align with the target video — Picture 1 aligns with 0.00 seconds; \
                 Picture 2 aligns with {clip_seconds:.2} seconds."
            ),
            format!("integrated_multimodal_description: {}", pm.unwrap_or_default()),
            format!("overall_soundscape: {}", sm.unwrap_or_default()),
            format!(
                "non_diegetic_music: {}",
                nm.unwrap_or_else(|| "N/A.".into())
            ),
        ]
        .join("\n\n");
        out.insert((a, c), (prompt, clip_seconds));
    }
    out
}

/// Text of `label`'s value up to the next `next_label` at a line start
/// (whitespace-only between the newline and the label), mirroring the
/// python `.+?(?=\n\s*next:)` lookahead which Rust regex lacks.
fn field_until(body: &str, label: &str, next_label: &str) -> Option<String> {
    let start = line_label(body, label, 0)? + label.len();
    let end = line_label(body, next_label, start)
        .and_then(|pos| body[..pos].rfind('\n'))
        .unwrap_or(body.len());
    Some(body[start..end].trim().to_string())
}

/// Value of `label` up to end-of-block or an indented `###` heading
/// (python lookahead `\n\s*###|\Z`).
fn field_until_end(body: &str, label: &str) -> Option<String> {
    let start = line_label(body, label, 0)? + label.len();
    let mut end = body.len();
    let mut off = start;
    for line in body[start..].split_inclusive('\n') {
        if line.trim_start().starts_with("###") {
            end = off;
            break;
        }
        off += line.len();
    }
    Some(body[start..end].trim().to_string())
}

/// Byte offset of `label` occurring at a line start (only whitespace
/// between the preceding `\n` and the label), searching from `from`.
fn line_label(body: &str, label: &str, from: usize) -> Option<usize> {
    let mut pos = from;
    while let Some(rel) = body[pos..].find(label) {
        let at = pos + rel;
        let line_start = body[..at].rfind('\n').map_or(0, |i| i + 1);
        if body[line_start..at].trim().is_empty() {
            return Some(at);
        }
        pos = at + label.len();
    }
    None
}

/// Locate the prompts markdown: runner.py's default
/// `H3_prompts_<episode-name>.md`, falling back to the first
/// `H3_prompts_*.md` in the dir (sorted — deterministic).
pub fn find_prompts_md(episode_dir: &Path) -> Option<PathBuf> {
    let name = episode_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let exact = episode_dir.join(format!("H3_prompts_{name}.md"));
    if exact.is_file() {
        return Some(exact);
    }
    let mut candidates: Vec<PathBuf> = std::fs::read_dir(episode_dir)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("H3_prompts_") && n.ends_with(".md"))
        })
        .collect();
    candidates.sort();
    candidates.into_iter().next()
}

/// `comfyui_scan`: frames + prompt coverage + done/todo counts.
/// `done` = existing clip outputs (`<d+>-<d+>_v<d+>.mp4`, the exact
/// `clip_dst_name` shape) larger than 100 KB — stray mp4s in the out
/// dir (e.g. timecode files `0.00-0.05.mp4`) must not inflate it;
/// `todo` = `pairs_with_prompt × variants − done` (floored at 0) — the
/// scan has no variants arg, callers pass the default for the estimate.
pub fn scan_episode(
    episode_dir: &Path,
    out_dir: Option<&Path>,
    variants: i64,
    start_frame: i64,
) -> Result<EpisodeScan> {
    let out_dir = out_dir
        .map(Path::to_path_buf)
        .unwrap_or_else(|| episode_dir.join("VIDEO_NEW"));
    let files = frame_files(episode_dir);
    // The run starts at `start_frame`: the pairs before it are skipped —
    // they are not part of this run, so they are not in the list either.
    let pairs = pairs_from_frame(&frame_pairs(&files), start_frame);
    let frames = files.len() as i64;

    let md = find_prompts_md(episode_dir);
    let prompts: HashMap<(String, String), (String, f64)> = md
        .as_ref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|t| parse_md(&t, DEFAULT_CLIP_SECONDS))
        .unwrap_or_default();

    let mut done = 0i64;
    if out_dir.is_dir() {
        for e in std::fs::read_dir(&out_dir)?.filter_map(|e| e.ok()) {
            let name = e.file_name().to_string_lossy().into_owned();
            if is_clip_dst_name(&name)
                && e.metadata().map(|m| m.len() > MIN_CLIP_BYTES).unwrap_or(false)
                // A clip from before the start frame belongs to an earlier
                // run — it must not shrink this run's todo.
                && clip_first_frame(&name).map(|f| f >= start_frame).unwrap_or(true)
            {
                done += 1;
            }
        }
    }
    let with_prompt = pairs.iter().filter(|p| prompts.contains_key(p)).count() as i64;
    let todo = (with_prompt * variants.max(1) - done).max(0);

    Ok(EpisodeScan {
        frames,
        pairs: pairs
            .into_iter()
            .map(|(first, last)| FramePair {
                has_prompt: prompts.contains_key(&(first.clone(), last.clone())),
                first,
                last,
            })
            .collect(),
        prompts_file: md.map(|p| p.to_string_lossy().into_owned()),
        out_dir: out_dir.to_string_lossy().into_owned(),
        done,
        todo,
    })
}

// ------------------------------------------------------------- workflow

/// ResolutionSelector `aspect_ratio` label for the contract's `aspect`
/// codes. runner.py hardcoded the 9:16 label; 16:9 maps to the matching
/// built-in label of the same node.
pub fn aspect_label(code: &str) -> Result<&'static str> {
    match code {
        "9:16" => Ok("9:16 (Portrait Widescreen)"),
        "16:9" => Ok("16:9 (Widescreen)"),
        other => bail!("unknown aspect '{other}' (expected 9:16 or 16:9)"),
    }
}

/// Output frame count for `seconds` at 24 fps — the ComfyMathExpression
/// `max(5, round(a*24)) + (5 - (max(5,round(a*24)) % 17)) % 17` evaluated
/// in Rust (python `round` = ties-to-even → `round_ties_even`).
pub fn clip_frames(seconds: f64) -> i64 {
    let base = (seconds * 24.0).round_ties_even().max(5.0) as i64;
    base + (5 - base.rem_euclid(17)).rem_euclid(17)
}

fn n(class_type: &str, inputs: Value) -> Value {
    json!({ "class_type": class_type, "inputs": inputs })
}

/// `build()` port — node ids and wiring are verbatim runner.py.
/// `first`/`last` are the UPLOADED image names (from `/upload/image`),
/// `prefix` the SaveVideo `filename_prefix`, `turbo` drives switch 140:139
/// (LoRA+8 steps vs base+20).
pub fn build_workflow(
    prompt: &str,
    first: &str,
    last: &str,
    seconds: f64,
    seed: i64,
    prefix: &str,
    aspect_ratio: &str,
    turbo: bool,
) -> Value {
    let nodes: Vec<(&str, Value)> = vec![
        ("115", n("ResolutionSelector", json!({
            "aspect_ratio": aspect_ratio, "megapixels": 0.4, "multiple": 32,
        }))),
        ("143", n("LoadImage", json!({ "image": first, "upload": "image" }))),
        ("144", n("LoadImage", json!({ "image": last, "upload": "image" }))),
        ("92", n("SaveVideo", json!({
            "filename_prefix": prefix, "format": "auto", "codec": "auto",
            "video": ["140:130", 0],
        }))),
        ("140:119", n("VAELoader", json!({
            "vae_name": "minimax_h3_video_vae_int8_convrot.safetensors",
        }))),
        ("140:120", n("VAELoader", json!({
            "vae_name": "minimax_h3_audio_vae_fp32.safetensors",
        }))),
        ("140:123", n("KSamplerSelect", json!({ "sampler_name": "res_multistep" }))),
        ("140:127", n("UNETLoader", json!({
            "unet_name": "minimax_h3_fl2va_pruned_w6a8.safetensors",
            "weight_dtype": "default",
        }))),
        ("140:128", n("CLIPLoader", json!({
            "clip_name": "qwen3vl_32b_minimax_h3_nvfp4_awq.safetensors",
            "type": "minimax", "device": "default",
        }))),
        ("140:129", n("RandomNoise", json!({ "noise_seed": seed }))),
        ("140:133", n("PrimitiveFloat", json!({ "value": seconds }))),
        ("140:137", n("PrimitiveInt", json!({ "value": 20 }))),
        ("140:138", n("PrimitiveInt", json!({ "value": 8 }))),
        ("140:139", n("PrimitiveBoolean", json!({ "value": turbo }))),
        ("140:132", n("ComfyMathExpression", json!({
            "expression": "max(5, round(a * 24)) + (5 - (max(5, round(a * 24)) % 17)) % 17",
            "values.a": ["140:133", 0],
        }))),
        ("140:134", n("LoraLoaderModelOnly", json!({
            "model": ["140:127", 0],
            "lora_name": "minimax_h3_fl2v_turbo_8step_v1.0_comfyui_bf16.safetensors",
            "strength_model": 1.0,
        }))),
        ("140:135", n("ComfySwitchNode", json!({
            "on_false": ["140:127", 0], "on_true": ["140:134", 0],
            "switch": ["140:139", 0],
        }))),
        ("140:136", n("ComfySwitchNode", json!({
            "on_false": ["140:137", 0], "on_true": ["140:138", 0],
            "switch": ["140:139", 0],
        }))),
        ("140:141", n("VedaSparseAttention", json!({
            "model": ["140:135", 0],
            "predictor": "minimax_h3_t2va_veda_8nfe_600step_preview_fp8.safetensors",
            "generated_sparsity": "32", "reference_sparsity": "32",
            "full_attention_layers": "", "full_attention_steps": "", "verbose": false,
        }))),
        ("140:124", n("BasicScheduler", json!({
            "scheduler": "simple", "steps": ["140:136", 0], "denoise": 1.0,
            "model": ["140:135", 0],
        }))),
        ("140:131", n("MiniMaxH3ImageToVideo", json!({
            "clip": ["140:128", 0], "vae": ["140:119", 0],
            "first_frame": ["143", 0], "last_frame": ["144", 0],
            "prompt": prompt,
            "width": ["115", 0], "height": ["115", 1], "length": ["140:132", 1],
        }))),
        ("140:126", n("BasicGuider", json!({
            "model": ["140:141", 0], "conditioning": ["140:131", 0],
        }))),
        ("140:125", n("SamplerCustomAdvanced", json!({
            "noise": ["140:129", 0], "guider": ["140:126", 0],
            "sampler": ["140:123", 0], "sigmas": ["140:124", 0],
            "latent_image": ["140:131", 1],
        }))),
        ("140:122", n("VAEDecode", json!({
            "samples": ["140:125", 0], "vae": ["140:119", 0],
        }))),
        ("140:121", n("VAEDecodeAudio", json!({
            "samples": ["140:125", 0], "vae": ["140:120", 0],
        }))),
        ("140:130", n("CreateVideo", json!({
            "fps": 24.0, "images": ["140:122", 0], "audio": ["140:121", 0],
            "bit_depth": 8, "color_space": "sRGB",
            "chroma_subsampling": "auto", "codec": "none",
        }))),
    ];
    Value::Object(nodes.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

// ------------------------------------------------------------------ runner

/// `comfyui_start` arguments (camelCase on the wire).
#[derive(Debug, Clone)]
pub struct RunSpec {
    pub episode_dir: PathBuf,
    pub out_dir: Option<PathBuf>,
    pub variants: i64,
    pub clip_seconds: f64,
    pub turbo: bool,
    pub aspect: String,
    pub seed_max: i64,
    /// The frame number the run starts at: the pairs whose first frame
    /// is EARLIER are skipped (0 = from the beginning — the whole
    /// episode). Set from the UI per run; it is not persisted.
    pub start_frame: i64,
    /// Poll `/queue` before every submit and wait for it to drain —
    /// preserves "manual ComfyUI runs keep priority" (runner.py inner loop).
    pub wait_for_empty_queue: bool,
    /// Max seconds to wait for an empty queue per clip; 0 = unlimited
    /// (runner.py semantics). On expiry the clip fails and the run moves
    /// on to the next one.
    pub wait_max_seconds: i64,
    /// Max seconds per clip across ALL attempts (submit + poll +
    /// download); 0 = unlimited. A hung clip can no longer stall a
    /// multi-hour run — the clip errors and the run continues.
    pub clip_timeout_seconds: i64,
    /// Shared slot the runner keeps updated with the in-flight
    /// `prompt_id`, so the cancel path can delete/interrupt OUR prompt
    /// only — a manual ComfyUI run queued meanwhile must survive.
    pub active_prompt: Option<ActivePromptSlot>,
}

/// `Arc<Mutex<Option<prompt_id>>>` — written by `run_episode` after each
/// successful submit, cleared when the clip resolves. Read by the cancel
/// path (`cancel_in_flight`).
pub type ActivePromptSlot = Arc<std::sync::Mutex<Option<String>>>;

/// Final tally of a run (also emitted as the last `run` event).
#[derive(Debug, Clone)]
pub struct RunOutput {
    pub done: i64,
    pub total: i64,
    pub error: Option<String>,
}

struct Todo {
    first: String,
    last: String,
    variant: i64,
    seed: i64,
    dst_name: String,
}

fn clip_event(
    run_id: &str,
    t: &Todo,
    status: ClipStatus,
    progress: Option<ClipProgress>,
    attempt: Option<i64>,
    error: Option<String>,
) -> ComfyEvent {
    ComfyEvent::Clip {
        run_id: run_id.into(),
        first: t.first.clone(),
        last: t.last.clone(),
        variant: t.variant,
        status,
        progress,
        attempt,
        seed: Some(t.seed),
        error,
    }
}

fn run_event(run_id: &str, status: RunStatus, done: i64, total: i64) -> ComfyEvent {
    run_event_full(run_id, status, done, total, None, None, None)
}

fn run_event_note(
    run_id: &str,
    status: RunStatus,
    done: i64,
    total: i64,
    note: Option<String>,
) -> ComfyEvent {
    run_event_full(run_id, status, done, total, note, None, None)
}

/// Run event with the full F-N6 summary. `failed`/`errors` are attached
/// only when there is something to report (additive, optional fields).
fn run_event_full(
    run_id: &str,
    status: RunStatus,
    done: i64,
    total: i64,
    note: Option<String>,
    failed: Option<i64>,
    errors: Option<Vec<String>>,
) -> ComfyEvent {
    ComfyEvent::Run { run_id: run_id.into(), status, done, total, note, failed, errors }
}

/// Cancellable sleep — `true` when the run was cancelled.
async fn sleep_cancellable(d: Duration, cancel: &AtomicBool) -> bool {
    let mut left = d;
    while left > Duration::ZERO {
        if cancel.load(Ordering::Relaxed) {
            return true;
        }
        let step = left.min(CANCEL_TICK);
        tokio::time::sleep(step).await;
        left -= step;
    }
    cancel.load(Ordering::Relaxed)
}

/// Cancel ONLY our in-flight prompt: delete it from the queue by id and
/// interrupt only when it is the executing one — a manual ComfyUI run
/// the user queued meanwhile must survive our cancel. No-op when no
/// prompt is in flight (between clips there is nothing of ours remote).
pub async fn cancel_in_flight(client: &Client, slot: Option<&ActivePromptSlot>) {
    let pid = slot.and_then(|s| s.lock().ok().and_then(|g| g.clone()));
    let Some(pid) = pid else { return };
    let _ = client.delete_queue_prompts(std::slice::from_ref(&pid)).await;
    let executing = client
        .queue()
        .await
        .ok()
        .and_then(|q| {
            q.get("queue_running").and_then(Value::as_array).map(|a| {
                a.iter()
                    .any(|e| e.get(1).and_then(Value::as_str) == Some(pid.as_str()))
            })
        })
        .unwrap_or(false);
    if executing {
        let _ = client.interrupt().await;
    }
}

/// Queue entries look like `[number, prompt_id, prompt, extra, outputs]`;
/// `queue_running`/`queue_pending` are arrays of those.
fn queue_has_prompt(q: &Value, prompt_id: &str) -> bool {
    ["queue_running", "queue_pending"].iter().any(|key| {
        q.get(*key)
            .and_then(Value::as_array)
            .is_some_and(|a| a.iter().any(|e| e.get(1).and_then(Value::as_str) == Some(prompt_id)))
    })
}

fn queue_busy(q: &Value) -> bool {
    ["queue_running", "queue_pending"].iter().any(|key| {
        q.get(*key).and_then(Value::as_array).is_some_and(|a| !a.is_empty())
    })
}

/// Extract `(filename, subfolder)` of produced videos from a history
/// record's `outputs` — any node output list carrying a video file
/// (runner.py scanned the OUTPUT dir for .mp4/.webm/.mov).
fn history_output_files(rec: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if let Some(outputs) = rec.get("outputs").and_then(Value::as_object) {
        for node in outputs.values() {
            if let Some(map) = node.as_object() {
                for v in map.values() {
                    if let Some(list) = v.as_array() {
                        for item in list {
                            if let Some(f) = item.get("filename").and_then(Value::as_str) {
                                if f.ends_with(".mp4") || f.ends_with(".webm") || f.ends_with(".mov") {
                                    out.push((
                                        f.to_string(),
                                        item.get("subfolder")
                                            .and_then(Value::as_str)
                                            .unwrap_or("")
                                            .to_string(),
                                    ));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

/// `execution_error` detail from a history record's status messages
/// (runner.py `m[0]=="execution_error"` → node_type + exception_message).
/// F-N6: keep `node_type` AND up to 400 chars incl. traceback, but lead
/// with the FIRST line of the exception (the class + message an operator
/// reads first — "torch.OutOfMemoryError: CUDA out of memory…"). The tail
/// (sizes, the OOM node) still rides along for context.
fn history_error(rec: &Value) -> String {
    if let Some(messages) = rec.pointer("/status/messages").and_then(Value::as_array) {
        for m in messages {
            if m.get(0).and_then(Value::as_str) == Some("execution_error") {
                let d = &m[1];
                let node = d.get("node_type").and_then(Value::as_str).unwrap_or("?");
                let msg = d.get("exception_message").and_then(Value::as_str).unwrap_or("");
                let first = msg.trim().lines().next().unwrap_or("").trim();
                let body = truncate(msg.trim(), 400);
                return if body == first {
                    format!("{node}: {first}")
                } else {
                    format!("{node}: {first} — {body}")
                };
            }
        }
    }
    rec.pointer("/status/status_str")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string()
}

/// One history-poll verdict for the in-flight prompt.
enum ClipOutcome {
    /// Still running / not visible yet (HTTP worked).
    Running,
    /// `/history` itself failed (transport/5xx) — counted separately so
    /// consecutive failures can fail the clip instead of polling forever.
    PollError,
    /// Downloaded and written to `dst`.
    Done,
    /// Terminal failure description (retryable by the attempts loop).
    Failed(String),
    /// Non-retryable failure (e.g. disk write failed): retrying can only
    /// repeat it and re-download bytes pointlessly (F-N7). Aborts the clip
    /// immediately, no further attempts.
    Fatal(String),
}

/// Classified clip failure carried out of the poll loop: `Retry` feeds the
/// bounded attempts; `Fatal` ends this clip on the spot (F-N7).
enum ClipFail {
    Retry(String),
    Fatal(String),
}

/// `GET /history/{pid}` evaluation — runner.py's inner poll body:
/// success → find video output → `/view` → write dst; error status →
/// `execution_error` detail; absent record + absent from queue →
/// "lost from queue" (with a grace re-check, history lags the queue).
async fn check_history(
    client: &Client,
    pid: &str,
    t: &Todo,
    out_dir: &Path,
) -> ClipOutcome {
    let h = match client.history(pid).await {
        Ok(h) => h,
        Err(e) => {
            tracing::debug!("comfyui history poll: {e:#}");
            return ClipOutcome::PollError;
        }
    };
    let Some(rec) = h.get(pid) else {
        // Not in history yet — detect "lost from queue" like runner.py,
        // with a short grace period (history can lag the queue).
        if let Ok(q) = client.queue().await {
            if !queue_has_prompt(&q, pid) {
                tokio::time::sleep(Duration::from_secs(2)).await;
                if let Ok(h2) = client.history(pid).await {
                    if h2.get(pid).is_none() {
                        // F-N5: distinguish "my prompt vanished" from "the
                        // whole server died" — one cheap probe before the
                        // 3×90 s retry dance. An unreachable server is the
                        // real cause; say so instead of "lost from queue".
                        if client.system_stats().await.is_err() {
                            return ClipOutcome::Failed(
                                "ComfyUI unreachable — is the server running?".into(),
                            );
                        }
                        return ClipOutcome::Failed("lost from queue".into());
                    }
                }
            }
        }
        return ClipOutcome::Running;
    };
    let status_str = rec
        .pointer("/status/status_str")
        .and_then(Value::as_str)
        .unwrap_or("");
    if status_str != "success" {
        return ClipOutcome::Failed(format!("ERROR {}", history_error(rec)));
    }
    let files = history_output_files(rec);
    let Some((fname, sub)) = files.last() else {
        return ClipOutcome::Failed("no output file".into());
    };
    let bytes = match client.view(fname, sub, "output").await {
        Ok(b) => b,
        Err(e) => return ClipOutcome::Failed(format!("download {fname}: {e:#}")),
    };
    // Atomic publish: `.part` never matches `is_clip_dst_name`, so a
    // crash mid-download can't leave a >100 KB partial that a later
    // scan would count as done forever. Rename over any stale ≤100 KB
    // dst (the skip-check only guarantees no COMPLETE clip exists).
    let dst = out_dir.join(&t.dst_name);
    let part = out_dir.join(format!("{}.part", t.dst_name));
    if let Err(e) = tokio::fs::write(&part, &bytes).await {
        // F-N7: a disk that refused the write won't accept it 90 s later;
        // retrying only re-downloads the same mp4 into the same full disk.
        tracing::warn!("comfyui clip write failed ({}): {e}", part.display());
        let _ = tokio::fs::remove_file(&part).await;
        return ClipOutcome::Fatal("disk write failed — check free space".into());
    }
    if dst.exists() {
        let _ = tokio::fs::remove_file(&dst).await;
    }
    match tokio::fs::rename(&part, &dst).await {
        Ok(()) => ClipOutcome::Done,
        Err(e) => {
            // Same reasoning: a rename failure is disk/permission state,
            // not a transient remote hiccup — don't re-download.
            let _ = tokio::fs::remove_file(&part).await;
            tracing::warn!("comfyui clip rename failed ({}): {e}", dst.display());
            ClipOutcome::Fatal("disk write failed — check free space".into())
        }
    }
}

/// WS progress listener: connects once, forwards `progress` /
/// `executing` / `execution_error` / `executed` payloads (the runner
/// filters by `prompt_id`). Failure → `None`, polling still carries
/// completion (progress events are contract-optional).
async fn ws_progress(client: Client, client_id: &str) -> Option<mpsc::UnboundedReceiver<Value>> {
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::Message;

    let url = client.ws_url(client_id)?;
    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.ok()?;
    let (tx, rx) = mpsc::unbounded_channel::<Value>();
    tokio::spawn(async move {
        while let Some(Ok(msg)) = ws.next().await {
            let Message::Text(text) = msg else { continue };
            let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
            let keep = matches!(
                v.get("type").and_then(Value::as_str),
                Some("progress" | "executing" | "execution_error" | "executed")
            );
            if keep && tx.send(v).is_err() {
                break;
            }
        }
    });
    Some(rx)
}

/// Next WS payload, or pending forever when the listener is absent.
async fn ws_next(rx: &mut Option<mpsc::UnboundedReceiver<Value>>) -> Option<Value> {
    match rx {
        Some(r) => r.recv().await,
        None => std::future::pending().await,
    }
}

/// Run the whole episode: scan → todo → per-clip upload/submit/poll →
/// download → `dst`. Sequential submits, `wait_for_empty_queue` honored
/// before each one. `events` receives every contract event; `cancel`
/// stops between steps and interrupts the remote prompt.
pub async fn run_episode(
    client: &Client,
    spec: &RunSpec,
    run_id: &str,
    events: mpsc::UnboundedSender<ComfyEvent>,
    cancel: Arc<AtomicBool>,
) -> RunOutput {
    let ep = spec.episode_dir.clone();
    let out_dir = spec.out_dir.clone().unwrap_or_else(|| ep.join("VIDEO_NEW"));
    let _ = std::fs::create_dir_all(&out_dir);

    if spec.clip_seconds != DEFAULT_CLIP_SECONDS {
        tracing::warn!(
            seconds = spec.clip_seconds,
            "comfyui clip_seconds != {DEFAULT_CLIP_SECONDS} — non-default length is a new Triton kernel shape (ptxas 0xC0000142 risk)"
        );
    }

    // F-N9: the on-disk run record is created before the scan so even a
    // scan failure leaves "what happened" behind for the restart banner.
    let mut record = RunRecord {
        run_id: run_id.to_string(),
        started_at: crate::util::now_ms(),
        done: 0,
        total: 0,
        failed: 0,
        errors: Vec::new(),
    };

    // --- scan + todo (runner.py main(), minus start/end filters) --------
    let scan = match scan_episode(&ep, Some(&out_dir), spec.variants, spec.start_frame) {
        Ok(s) => s,
        Err(e) => {
            let _ = events.send(run_event(run_id, RunStatus::Error, 0, 0));
            record.write(&out_dir, RunStatus::Error);
            return RunOutput { done: 0, total: 0, error: Some(format!("{e:#}")) };
        }
    };
    let md_path = find_prompts_md(&ep);
    let prompt_file = md_path
        .as_ref()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let prompts: HashMap<(String, String), (String, f64)> = md_path
        .as_ref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|t| parse_md(&t, spec.clip_seconds))
        .unwrap_or_default();

    use rand::Rng;
    let mut todo: Vec<Todo> = Vec::new();
    for pair in &scan.pairs {
        // The run starts at `start_frame` — the pairs before it are not
        // rendered, even if the scan still lists them.
        if spec.start_frame > 0 && frame_number(&pair.first) < spec.start_frame {
            continue;
        }
        if !prompts.contains_key(&(pair.first.clone(), pair.last.clone())) {
            continue;
        }
        for k in 1..=spec.variants {
            let dst_name = clip_dst_name(&pair.first, &pair.last, k);
            let dst = out_dir.join(&dst_name);
            if dst.is_file()
                && std::fs::metadata(&dst).map(|m| m.len() > MIN_CLIP_BYTES).unwrap_or(false)
            {
                continue;
            }
            // rand::rng() per call: ThreadRng is !Send and must not be
            // held across an .await in this future.
            let seed = meta_seed(&out_dir, &dst_name)
                .unwrap_or_else(|| rand::rng().random_range(0..=spec.seed_max.max(0)));
            todo.push(Todo {
                first: pair.first.clone(),
                last: pair.last.clone(),
                variant: k,
                seed,
                dst_name,
            });
        }
    }
    let total = todo.len() as i64;
    record.total = total;
    // F-N7 pre-check: refuse to start a run that can't possibly fit the
    // clips on disk (variants×pairs×~4 MB) — better than filling it up.
    if let Err(e) = check_free_space(&out_dir, total) {
        let _ = events.send(run_event(run_id, RunStatus::Error, 0, total));
        record.note_error(&format!("{e:#}"));
        record.write(&out_dir, RunStatus::Error);
        return RunOutput { done: 0, total, error: Some(format!("{e:#}")) };
    }
    let _ = events.send(run_event(run_id, RunStatus::Running, 0, total));
    record.write(&out_dir, RunStatus::Running);
    if total == 0 {
        let _ = events.send(run_event(run_id, RunStatus::Done, 0, 0));
        record.write(&out_dir, RunStatus::Done);
        return RunOutput { done: 0, total: 0, error: None };
    }

    let aspect = match aspect_label(&spec.aspect) {
        Ok(a) => a.to_string(),
        Err(e) => {
            let _ = events.send(run_event(run_id, RunStatus::Error, 0, total));
            record.write(&out_dir, RunStatus::Error);
            return RunOutput { done: 0, total, error: Some(format!("{e:#}")) };
        }
    };
    let client_id = format!("nexusvl-{}", std::process::id());
    let mut ws_rx = ws_progress(client.clone(), &client_id).await;
    if ws_rx.is_none() {
        tracing::warn!("comfyui ws unavailable — progress events disabled, polling still authoritative");
    }

    let mut done = 0i64;
    let mut uploaded: HashMap<String, String> = HashMap::new();

    'clips: for t in &todo {
        if cancel.load(Ordering::Relaxed) {
            break 'clips;
        }
        // Per-clip deadline covers upload + queue wait + all attempts —
        // one hung clip must not stall a multi-hour run.
        let clip_start = std::time::Instant::now();
        let clip_deadline = (spec.clip_timeout_seconds > 0).then(|| {
            clip_start + Duration::from_secs(spec.clip_timeout_seconds.max(0) as u64)
        });
        let clip_expired = || {
            clip_deadline.is_some_and(|d| std::time::Instant::now() >= d)
        };
        let _ = events.send(clip_event(run_id, t, ClipStatus::Queued, None, None, None));
        let Some((prompt, seconds)) =
            prompts.get(&(t.first.clone(), t.last.clone())).cloned()
        else {
            continue;
        };

        // --- upload both frames (cached per filename) --------------------
        let _ = events.send(clip_event(run_id, t, ClipStatus::Uploading, None, None, None));
        let mut names = Vec::with_capacity(2);
        let mut upload_err = None;
        for frame in [&t.first, &t.last] {
            if let Some(name) = uploaded.get(frame) {
                names.push(name.clone());
                continue;
            }
            match client.upload_image(&ep.join(frame)).await {
                Ok(name) => {
                    uploaded.insert(frame.clone(), name.clone());
                    names.push(name);
                }
                Err(e) => {
                    upload_err = Some(format!("upload {frame}: {e:#}"));
                    break;
                }
            }
        }
        if let Some(err) = upload_err {
            let _ = events.send(clip_event(run_id, t, ClipStatus::Error, None, None, Some(err.clone())));
            record.note_error(&err);
            record.done = done;
            record.write(&out_dir, RunStatus::Running);
            continue;
        }

        // --- _meta sidecar BEFORE submit (runner.py order) ---------------
        if let Err(e) = write_meta(
            &out_dir, &t.dst_name, &t.first, &t.last, t.variant, t.seed, seconds,
            &prompt_file,
        ) {
            tracing::warn!("comfyui meta write failed: {e:#}");
        }

        // --- let manual runs keep priority -------------------------------
        if spec.wait_for_empty_queue {
            let wait_start = std::time::Instant::now();
            let mut noted = false;
            let mut timed_out = false;
            let mut deadline_hit = false;
            loop {
                if cancel.load(Ordering::Relaxed) {
                    break 'clips;
                }
                match client.queue().await {
                    Ok(q) if !queue_busy(&q) => break,
                    Ok(_) => {
                        if !noted {
                            noted = true;
                            let _ = events.send(run_event_note(
                                run_id,
                                RunStatus::Running,
                                done,
                                total,
                                Some("waiting for ComfyUI queue to drain".into()),
                            ));
                        }
                    }
                    Err(e) => {
                        tracing::warn!("comfyui queue poll failed: {e:#}");
                        break; // don't wedge the run on a flaky probe
                    }
                }
                if spec.wait_max_seconds > 0
                    && wait_start.elapsed() >= Duration::from_secs(spec.wait_max_seconds.max(0) as u64)
                {
                    timed_out = true;
                    break;
                }
                // The clip budget covers queue wait too — otherwise a
                // permanently busy queue hangs the clip past timeout.
                if clip_expired() {
                    deadline_hit = true;
                    break;
                }
                if sleep_cancellable(QUEUE_EMPTY_POLL, &cancel).await {
                    break 'clips;
                }
            }
            if deadline_hit {
                let msg = format!("clip timed out after {}s", spec.clip_timeout_seconds);
                let _ = events.send(clip_event(
                    run_id, t, ClipStatus::Error, None, None, Some(msg.clone()),
                ));
                record.note_error(&msg);
                record.done = done;
                record.write(&out_dir, RunStatus::Running);
                continue 'clips;
            }
            if timed_out {
                let msg = format!(
                    "timed out waiting {}s for ComfyUI queue to drain",
                    spec.wait_max_seconds
                );
                let _ = events.send(clip_event(
                    run_id, t, ClipStatus::Error, None, None, Some(msg.clone()),
                ));
                record.note_error(&msg);
                record.done = done;
                record.write(&out_dir, RunStatus::Running);
                continue 'clips; // next clip — the run itself continues
            }
        }

        // --- attempts -----------------------------------------------------
        let prefix = format!(
            "video/NexusVL_{}_{}_v{}",
            t.first.trim_end_matches(".png"),
            t.last.trim_end_matches(".png"),
            t.variant
        );
        let workflow = build_workflow(
            &prompt, &names[0], &names[1], seconds, t.seed, &prefix, &aspect, spec.turbo,
        );
        for attempt in 1..=DEFAULT_ATTEMPTS {
            if cancel.load(Ordering::Relaxed) {
                break 'clips;
            }
            if attempt > 1 {
                let _ = events.send(clip_event(
                    run_id, t, ClipStatus::Retrying, None, Some(attempt as i64), None,
                ));
                // Never sleep past the clip deadline.
                let wait = clip_deadline.map_or(RETRY_WAIT, |d| {
                    RETRY_WAIT.min(d.saturating_duration_since(std::time::Instant::now()))
                });
                if sleep_cancellable(wait, &cancel).await {
                    break 'clips;
                }
            }
            if clip_expired() {
                let msg = format!("clip timed out after {}s", spec.clip_timeout_seconds);
                let _ = events.send(clip_event(
                    run_id, t, ClipStatus::Error, None, None, Some(msg.clone()),
                ));
                record.note_error(&msg);
                record.done = done;
                record.write(&out_dir, RunStatus::Running);
                break; // deadline spent — next clip
            }
            let pid = match client.submit(&workflow, &client_id).await {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!("comfyui submit failed attempt {attempt}: {e:#}");
                    let last = attempt == DEFAULT_ATTEMPTS;
                    let msg = format!("submit failed: {e:#}");
                    let _ = events.send(clip_event(
                        run_id, t,
                        if last { ClipStatus::Error } else { ClipStatus::Retrying },
                        None, Some(attempt as i64), Some(msg.clone()),
                    ));
                    if last {
                        record.note_error(&msg);
                        record.done = done;
                        record.write(&out_dir, RunStatus::Running);
                        break; // gave up on this clip — next pair
                    }
                    if sleep_cancellable(SUBMIT_RETRY_WAIT, &cancel).await {
                        break 'clips;
                    }
                    continue;
                }
            };
            // Track the in-flight prompt so cancel can target OUR id.
            if let Some(slot) = &spec.active_prompt {
                if let Ok(mut g) = slot.lock() {
                    *g = Some(pid.clone());
                }
            }
            let _ = events.send(clip_event(
                run_id, t, ClipStatus::Running, None, Some(attempt as i64), None,
            ));

            // Wait for this prompt: history poll is authoritative
            // (runner.py cadence); WS events only enrich progress and can
            // trigger an early history check on executed/execution_error.
            let mut poll = tokio::time::interval(HISTORY_POLL);
            poll.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let mut check_now = true; // first look immediately after submit
            let mut hist_errs = 0u32;
            let clip_result: Result<(), ClipFail> = loop {
                if check_now {
                    check_now = false;
                    match check_history(client, &pid, t, &out_dir).await {
                        ClipOutcome::Done => break Ok(()),
                        ClipOutcome::Failed(e) => break Err(ClipFail::Retry(e)),
                        ClipOutcome::Fatal(e) => break Err(ClipFail::Fatal(e)),
                        ClipOutcome::Running => hist_errs = 0,
                        ClipOutcome::PollError => {
                            hist_errs += 1;
                            if hist_errs >= HISTORY_ERR_MAX {
                                break Err(ClipFail::Retry(format!(
                                    "history endpoint unreachable ({hist_errs} consecutive poll errors)"
                                )));
                            }
                            // Fast recheck — a dead endpoint should fail
                            // the clip in seconds, not at the next 20 s tick.
                            if sleep_cancellable(HISTORY_ERR_RETRY, &cancel).await {
                                break 'clips;
                            }
                            check_now = true;
                        }
                    }
                }
                tokio::select! {
                    _ = poll.tick() => check_now = true,
                    ev = ws_next(&mut ws_rx) => {
                        match ev {
                            // WS channel closed (drop/error): disable it
                            // and force an immediate authoritative history
                            // recheck — a dead channel must not spin the
                            // select loop nor delay completion.
                            None => {
                                ws_rx = None;
                                check_now = true;
                            }
                            Some(v) => {
                                let data = v.get("data").cloned().unwrap_or(Value::Null);
                                let pid_match =
                                    data.get("prompt_id").and_then(Value::as_str) == Some(pid.as_str());
                                match v.get("type").and_then(Value::as_str) {
                                    Some("progress") if pid_match => {
                                        let _ = events.send(clip_event(
                                            run_id, t, ClipStatus::Running,
                                            Some(ClipProgress {
                                                value: data.get("value").and_then(Value::as_i64).unwrap_or(0),
                                                max: data.get("max").and_then(Value::as_i64).unwrap_or(0),
                                                node: data.get("node").and_then(Value::as_str).map(str::to_string),
                                            }),
                                            Some(attempt as i64), None,
                                        ));
                                    }
                                    Some("executed") | Some("execution_error") if pid_match => {
                                        check_now = true;
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    _ = async {
                        match clip_deadline {
                            Some(d) => tokio::time::sleep_until(
                                tokio::time::Instant::from_std(d),
                            )
                            .await,
                            None => std::future::pending::<()>().await,
                        }
                    } => break Err(ClipFail::Retry(format!(
                        "clip timed out after {}s", spec.clip_timeout_seconds
                    ))),
                    _ = tokio::time::sleep(CANCEL_TICK) => {
                        if cancel.load(Ordering::Relaxed) {
                            break 'clips;
                        }
                    }
                }
            };
            match clip_result {
                Ok(()) => {
                    done += 1;
                    record.done = done;
                    let _ = events.send(run_event(run_id, RunStatus::Running, done, total));
                    record.write(&out_dir, RunStatus::Running);
                    let _ = events.send(clip_event(
                        run_id, t, ClipStatus::Done, None, Some(attempt as i64), None,
                    ));
                    break;
                }
                Err(fail) => {
                    let (msg, fatal) = match fail {
                        ClipFail::Fatal(e) => (e, true),
                        ClipFail::Retry(e) => (e, false),
                    };
                    if msg.contains("0xC0000142") {
                        tracing::warn!("ptxas 0xC0000142 (commit limit) — retry after settle");
                    }
                    // Deadline spent or non-retryable (disk write) → terminal.
                    let last = fatal || attempt == DEFAULT_ATTEMPTS || clip_expired();
                    let _ = events.send(clip_event(
                        run_id, t,
                        if last { ClipStatus::Error } else { ClipStatus::Retrying },
                        None, Some(attempt as i64), Some(msg.clone()),
                    ));
                    if last {
                        record.note_error(&msg);
                        record.done = done;
                        record.write(&out_dir, RunStatus::Running);
                        break; // gave up on this clip — next pair
                    }
                }
            }
        }
        // Clip resolved (done / gave up / deadline) — clear the
        // in-flight marker so a later cancel can't touch a stale id.
        // `break 'clips` paths skip this on purpose: the prompt may
        // still be live and the post-loop cancel needs its id.
        if let Some(slot) = &spec.active_prompt {
            if let Ok(mut g) = slot.lock() {
                *g = None;
            }
        }
    }

    if cancel.load(Ordering::Relaxed) {
        // Scoped cancel: delete/interrupt ONLY our prompt id — manual
        // ComfyUI runs queued meanwhile are left alone.
        cancel_in_flight(client, spec.active_prompt.as_ref()).await;
        record.done = done;
        let _ = events.send(final_run_event(&record, RunStatus::Cancelled, done, total));
        record.write(&out_dir, RunStatus::Cancelled);
        return RunOutput { done, total, error: None };
    }
    record.done = done;
    let _ = events.send(final_run_event(&record, RunStatus::Done, done, total));
    record.write(&out_dir, RunStatus::Done);
    RunOutput { done, total, error: None }
}

/// Final run event carrying the F-N6 summary (`failed` + recent `errors`)
/// only when something actually failed — a clean run stays a bare
/// `run{done,total}` (additive, invisible to older consumers).
fn final_run_event(record: &RunRecord, status: RunStatus, done: i64, total: i64) -> ComfyEvent {
    if record.failed > 0 {
        run_event_full(
            &record.run_id,
            status,
            done,
            total,
            None,
            Some(record.failed),
            Some(record.errors.clone()),
        )
    } else {
        run_event(&record.run_id, status, done, total)
    }
}

#[cfg(test)]
mod tests;
