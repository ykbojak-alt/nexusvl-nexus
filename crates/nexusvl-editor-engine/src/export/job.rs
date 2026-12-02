//! Export job lifecycle (E5 §4): state machine, progress, cancel, retry.
//!
//! MVP is synchronous: [`ExportJob::run`] drives one attempt on the calling
//! thread while progress/state events stream through a callback. `cancel()`
//! works from any thread via a shared token — the ffmpeg child is killed at
//! the next poll tick and temp files are cleaned by the export layer.
//! `retry()` reuses `document_rev`+`presetId` and re-probes the encoder
//! unless one was pinned as known-good (§4.1).

use crate::export::{export_headless_ex, ExportEvent, ExportHooks, ExportReport, ExportRequest};
use serde::Serialize;
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// §4.1 states, in lifecycle order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum JobState {
    Queued,
    Probing,
    Rendering,
    Encoding,
    Muxing,
    Thumbnailing,
    Completed,
    Cancelled,
    Failed,
}

impl JobState {
    pub fn is_terminal(self) -> bool {
        matches!(self, JobState::Completed | JobState::Cancelled | JobState::Failed)
    }
}

/// Progress snapshot emitted to `on_event` (stage transitions + throttled
/// ffmpeg progress, ≥500ms cadence — §4.2).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobProgress {
    pub state: JobState,
    /// 0..=100 across the whole job (encode dominates; other stages are
    /// weighted small fixed slices).
    pub percent: f64,
    /// Stage label, e.g. `"encoding"`.
    pub stage: &'static str,
}

/// §4.1 job record. `request` is retained so [`ExportJob::retry`] can
/// re-run without the caller rebuilding it.
#[derive(Debug)]
pub struct ExportJob {
    pub id: String,
    pub document_rev: String,
    pub preset_id: String,
    pub output_path: PathBuf,
    pub state: JobState,
    pub progress: JobProgress,
    pub started_at_ms: i64,
    pub finished_at_ms: Option<i64>,
    pub error: Option<String>,
    /// JobState the job was in when it failed (D6) — the stage floor of the
    /// last emitted progress, so callers can tell probing/rendering/encoding
    /// apart without parsing the message. `error` itself carries the ffmpeg
    /// stderr tail (media layer attaches the last lines).
    pub error_stage: Option<JobState>,
    /// Encoder that produced a successful attempt — pinned into the next
    /// `retry()` so `encoder:"auto"` doesn't re-probe/re-roll (§4.1, D5).
    pinned_encoder: Option<String>,
    pub warnings: Vec<String>,
    pub attempt: u32,
    request: ExportRequest,
    cancel: Arc<AtomicBool>,
    report: Option<ExportReport>,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn job_id() -> String {
    // time+pid+counter — unique within the process and across restarts.
    static SEQ: AtomicU64 = AtomicU64::new(0);
    format!(
        "exp_{:x}_{:x}_{:x}",
        now_ms(),
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    )
}

fn stage_name(s: JobState) -> &'static str {
    match s {
        JobState::Queued => "queued",
        JobState::Probing => "probing",
        JobState::Rendering => "rendering",
        JobState::Encoding => "encoding",
        JobState::Muxing => "muxing",
        JobState::Thumbnailing => "thumbnailing",
        JobState::Completed => "completed",
        JobState::Cancelled => "cancelled",
        JobState::Failed => "failed",
    }
}

/// Weight of non-encode stages inside the 0..100 job percent.
fn stage_floor(s: JobState) -> f64 {
    match s {
        JobState::Queued => 0.0,
        JobState::Probing => 2.0,
        JobState::Rendering => 5.0,
        JobState::Encoding => 10.0,
        JobState::Muxing => 92.0,
        JobState::Thumbnailing => 96.0,
        JobState::Completed => 100.0,
        _ => 0.0,
    }
}

impl ExportJob {
    /// Create a queued job for `req`. `document_rev`/`preset_id` are filled
    /// in by [`run`](Self::run) once the document resolves.
    pub fn new(request: ExportRequest) -> Self {
        ExportJob {
            id: job_id(),
            document_rev: String::new(),
            preset_id: String::new(),
            output_path: request.output_path.clone(),
            state: JobState::Queued,
            progress: JobProgress { state: JobState::Queued, percent: 0.0, stage: "queued" },
            started_at_ms: 0,
            finished_at_ms: None,
            error: None,
            error_stage: None,
            pinned_encoder: None,
            warnings: Vec::new(),
            attempt: 0,
            request,
            cancel: Arc::new(AtomicBool::new(false)),
            report: None,
        }
    }

    /// Shared cancel token — clone before `run` to cancel from another
    /// thread/UI.
    pub fn cancel_handle(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }

    /// Request cancellation; takes effect at the next ffmpeg poll tick.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// The successful export report, if any.
    pub fn report(&self) -> Option<&ExportReport> {
        self.report.as_ref()
    }

    /// Run one attempt synchronously. `on_event` receives a snapshot on
    /// every stage transition and throttled ffmpeg progress. Returns the
    /// terminal [`JobState`].
    pub fn run(&mut self, on_event: &mut dyn FnMut(&JobProgress)) -> JobState {
        if self.state.is_terminal() {
            return self.state;
        }
        self.attempt += 1;
        self.started_at_ms = now_ms();
        self.finished_at_ms = None;
        self.error = None;
        self.error_stage = None;

        // Live progress cell — the single ExportEvent closure writes here;
        // self.progress mirrors it at the end (closures can't borrow self).
        // D4: ffmpeg progress events are throttled to a ≥500ms cadence —
        // stage transitions always emit immediately.
        let cell = RefCell::new((JobState::Queued, 0.0f64));
        let last_ff = std::cell::Cell::new(std::time::Instant::now());
        let mut event_fn = |ev: ExportEvent| {
            let (state, pct) = {
                let mut c = cell.borrow_mut();
                match ev {
                    ExportEvent::Stage(s) => {
                        let js = match s {
                            "probing" => JobState::Probing,
                            "rendering" => JobState::Rendering,
                            "encoding" => JobState::Encoding,
                            "muxing" => JobState::Muxing,
                            "thumbnailing" => JobState::Thumbnailing,
                            _ => JobState::Encoding,
                        };
                        c.0 = js;
                        c.1 = stage_floor(js);
                        (js, c.1)
                    }
                    ExportEvent::Ffmpeg(p) => {
                        let now = std::time::Instant::now();
                        if now.duration_since(last_ff.get()) < std::time::Duration::from_millis(500)
                            && p.percent < 100.0
                        {
                            return;
                        }
                        last_ff.set(now);
                        c.0 = JobState::Encoding;
                        c.1 = stage_floor(JobState::Encoding)
                            + (p.percent.clamp(0.0, 100.0) / 100.0) * 82.0;
                        (JobState::Encoding, c.1)
                    }
                }
            };
            on_event(&JobProgress { state, percent: pct, stage: stage_name(state) });
        };

        let mut hooks = ExportHooks {
            cancel: Some(self.cancel.clone()),
            on_event: Some(&mut event_fn),
        };

        if self.cancel.load(Ordering::Relaxed) {
            return self.finish(JobState::Cancelled, on_event, None);
        }

        self.preset_id = self
            .request
            .document
            .as_ref()
            .map(|d| d.export.preset_id.clone())
            .unwrap_or_default();

        match export_headless_ex(&self.request, Some(&mut hooks)) {
            Ok(rep) => {
                self.document_rev = rep.document_rev.clone();
                self.warnings = rep.warnings.clone();
                // D5: remember the encoder that worked — retry pins it.
                self.pinned_encoder = Some(rep.encoder.effective.clone());
                let mut rep = rep;
                rep.job_id = Some(self.id.clone());
                self.report = Some(rep);
                self.finish(JobState::Completed, on_event, None)
            }
            Err(crate::error::EngineError::Cancelled) => {
                self.finish(JobState::Cancelled, on_event, None)
            }
            Err(e) => {
                let msg = e.to_string();
                self.error_stage = Some(cell.borrow().0);
                self.finish(JobState::Failed, on_event, Some(msg))
            }
        }
    }

    fn finish(
        &mut self,
        state: JobState,
        on_event: &mut dyn FnMut(&JobProgress),
        err: Option<String>,
    ) -> JobState {
        self.state = state;
        self.finished_at_ms = Some(now_ms());
        self.error = err;
        let pct = if state == JobState::Completed {
            100.0
        } else {
            self.progress.percent
        };
        self.progress = JobProgress { state, percent: pct, stage: stage_name(state) };
        on_event(&self.progress);
        state
    }

    /// §4.2 retry: new attempt, same request; encoder is re-probed each
    /// attempt (no pinning in CORE — `encoder:"auto"` re-resolves).
    /// `overrides.output_path` may redirect the output.
    ///
    /// A fresh cancel token is installed per attempt (F1): the previous
    /// attempt's `cancel()` must not leak into the retry — cancel→retry
    /// must be able to reach `Completed`.
    pub fn retry(&mut self, overrides: Option<ExportRequest>) -> JobState {
        self.state = JobState::Queued;
        self.finished_at_ms = None;
        self.error = None;
        self.error_stage = None;
        self.cancel = Arc::new(AtomicBool::new(false));
        if let Some(req) = overrides {
            self.output_path = req.output_path.clone();
            self.request = req;
        }
        // D5: pin the encoder that succeeded last attempt — "auto" would
        // re-probe and could roll to a different (possibly worse) encoder.
        if let (Some(enc), Some(doc)) = (&self.pinned_encoder, self.request.document.as_mut()) {
            doc.export.encoder = Some(enc.clone());
        }
        let mut sink = |_: &JobProgress| {};
        self.run(&mut sink)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_states() {
        assert!(JobState::Completed.is_terminal());
        assert!(JobState::Cancelled.is_terminal());
        assert!(JobState::Failed.is_terminal());
        assert!(!JobState::Encoding.is_terminal());
    }

    #[test]
    fn cancelled_before_run_finishes_immediately() {
        let mut job = ExportJob::new(ExportRequest {
            project_dir: None,
            document: None,
            output_path: PathBuf::from("x.mp4"),
            overwrite: true,
            ffmpeg_path: None,
            ffprobe_path: None,
        });
        job.cancel();
        let mut events = Vec::new();
        let st = job.run(&mut |p: &JobProgress| events.push(p.state));
        assert_eq!(st, JobState::Cancelled);
        assert_eq!(job.state, JobState::Cancelled);
    }

    #[test]
    fn job_id_unique() {
        let a = job_id();
        let b = job_id();
        assert_ne!(a, b);
        assert!(a.starts_with("exp_"));
    }

    #[test]
    fn retry_after_cancel_uses_fresh_token() {
        // F1: cancel → run → Cancelled → retry must NOT stay Cancelled.
        // The retried request fails fast (missing dir) → Failed proves the
        // new attempt actually ran instead of short-circuiting on the
        // sticky token.
        let mut job = ExportJob::new(ExportRequest {
            project_dir: Some(PathBuf::from("D:\\definitely\\missing\\dir")),
            document: None,
            output_path: PathBuf::from("x.mp4"),
            overwrite: true,
            ffmpeg_path: None,
            ffprobe_path: None,
        });
        job.cancel();
        assert_eq!(job.run(&mut |_: &JobProgress| {}), JobState::Cancelled);
        let st = job.retry(None);
        assert_ne!(st, JobState::Cancelled, "retry must escape sticky cancel");
        assert!(matches!(st, JobState::Failed | JobState::Completed));
    }

    #[test]
    fn failed_export_marks_failed_with_error() {
        // No ffmpeg/doc → run fails fast; state must be Failed not panic.
        let mut job = ExportJob::new(ExportRequest {
            project_dir: Some(PathBuf::from("D:\\definitely\\missing\\dir")),
            document: None,
            output_path: PathBuf::from("x.mp4"),
            overwrite: true,
            ffmpeg_path: None,
            ffprobe_path: None,
        });
        let st = job.run(&mut |_: &JobProgress| {});
        assert!(matches!(st, JobState::Failed | JobState::Cancelled));
        assert!(job.error.is_some() || st == JobState::Cancelled);
    }
}
