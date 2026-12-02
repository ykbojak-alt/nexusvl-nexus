//! Background tasks other than downloads: convert, subtitles, trim, concat, running presets on local files, Share to Agent.
//! The progress bar in the app (the “Transcoding N%” in the library inspector panel) comes from the events sent here.

use crate::model::Event;
use crate::queue::Core;
use anyhow::{anyhow, Result};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use tokio_util::sync::CancellationToken;

/// The error text returned when a task is cancelled, from which the extension shows “Cancelled” rather than “Not ready”.
pub const CANCELLED: &str = "CANCELLED";

/// An output file being written. When dropped before `keep()` (the whole future is dropped on cancel, or an error returns midway) the file is deleted, leaving no half-finished file.
/// `cancel_task` only drops the running future (child processes are kill_on_drop), so steps that write files to their final location attach one of these (ffmpeg's Job::run).
#[derive(Debug)]
pub struct Partial(Option<std::path::PathBuf>);

/// Output files being written, not yet `keep()`ed and not dropped. When NexusVL exits directly (⌘Q, or the command line getting SIGTERM) the future isn't dropped and
/// `Partial` gets no chance to delete: before exiting, `tools::kill_all` ends ffmpeg and then `discard_partials` deletes them (a half-transcoded .mov won't play).
static PARTIALS: Mutex<std::collections::BTreeSet<std::path::PathBuf>> = Mutex::new(std::collections::BTreeSet::new());

impl Partial {
    pub fn new(p: impl Into<std::path::PathBuf>) -> Partial {
        let p = p.into();
        PARTIALS.lock().unwrap().insert(p.clone());
        Partial(Some(p))
    }

    /// Written fully, keep it
    pub fn keep(mut self) {
        if let Some(p) = self.0.take() {
            PARTIALS.lock().unwrap().remove(&p);
        }
    }
}

impl Drop for Partial {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            PARTIALS.lock().unwrap().remove(&p);
            if std::fs::remove_file(&p).is_ok() {
                tracing::info!("Deleted a half-finished file: {}", p.display());
            }
        }
    }
}

/// The process is about to exit: delete all half-written output files (ending the ffmpeg processes writing them first, see `tools::kill_all`)
pub fn discard_partials() {
    let all: Vec<std::path::PathBuf> = std::mem::take(&mut *PARTIALS.lock().unwrap()).into_iter().collect();
    for p in all {
        if std::fs::remove_file(&p).is_ok() {
            tracing::info!("Deleted a half-finished file on exit: {}", p.display());
        }
    }
}

/// Scratch files or folders created under `<data dir>/work/` (site subtitles, audio for speech recognition, SRTs for burning in, preset intermediate results).
/// Deleted on leaving scope whether it finished, errored, or the task was cancelled (the future dropped).
/// To avoid deleting the wrong thing, only ones whose names start with these prefixes are deleted (see `SCRATCH`); downloaded resume files aren't among them.
#[derive(Debug)]
pub struct Scratch(std::path::PathBuf);

/// The name prefixes of scratch files. Add new kinds of scratch file here, and `sweep_scratch` recognizes them too
pub const SCRATCH: [&str; 5] = ["subs-", "share-subs-", "whisper-", "burn-", "preset-"];

fn is_scratch(p: &std::path::Path) -> bool {
    p.file_name().and_then(|n| n.to_str()).is_some_and(|n| SCRATCH.iter().any(|s| n.starts_with(s)))
}

impl Scratch {
    pub fn new(p: impl Into<std::path::PathBuf>) -> Scratch {
        Scratch(p.into())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let p = &self.0;
        if !is_scratch(p) {
            return;
        }
        let r = if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
        if r.is_ok() {
            tracing::debug!("Deleted a scratch file: {}", p.display());
        }
    }
}

/// Scratch files that couldn't be deleted last time (when `Scratch` didn't get a chance under a forced quit or power loss):
/// deletes ones in `work/` over a day old whose names start with these `SCRATCH` prefixes. Called before a task that will create scratch files
pub fn sweep_scratch(work: &std::path::Path) {
    let Ok(rd) = std::fs::read_dir(work) else { return };
    let day = std::time::Duration::from_secs(24 * 3600);
    for e in rd.flatten() {
        let p = e.path();
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > day);
        if old && is_scratch(&p) {
            let _ = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
        }
    }
}

#[derive(Debug, Default)]
pub struct Tasks {
    next: AtomicU64,
    /// Recent task status; the browser extension has no event channel and polls this to see the “Send to AI” progress
    recent: Mutex<std::collections::VecDeque<TaskStatus>>,
    /// Cancel switches for tasks still running
    cancels: Mutex<HashMap<u64, CancellationToken>>,
    /// The browser extension's last hello (the desktop app's “Browser extension” page shows the connection status)
    ext: Mutex<Option<ExtSeen>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExtSeen {
    /// Millisecond timestamp
    pub at: i64,
    pub version: Option<String>,
    pub browser: Option<String>,
}

/// The extension says hello once a minute; seen within two minutes counts as connected.
pub const EXT_ALIVE_MS: i64 = 120_000;

#[derive(Debug, Clone, Serialize)]
pub struct ExtStatus {
    pub connected: bool,
    #[serde(rename = "lastSeen")]
    pub last_seen: Option<i64>,
    pub version: Option<String>,
    pub browser: Option<String>,
}

impl Tasks {
    fn record(&self, s: &TaskStatus) {
        let mut r = self.recent.lock().unwrap();
        if let Some(x) = r.iter_mut().find(|x| x.id == s.id) {
            *x = s.clone();
        } else {
            r.push_back(s.clone());
            while r.len() > 50 {
                r.pop_front();
            }
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct TaskStatus {
    pub id: u64,
    /// convert / subtitle / trim / concat / burn / preset / share
    pub kind: String,
    pub title: String,
    #[serde(rename = "assetId", skip_serializing_if = "Option::is_none")]
    pub asset_id: Option<i64>,
    pub pct: f64,
    /// run / ok / err / cancel
    pub st: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub err: Option<String>,
    /// What it's doing now, for the app to show directly: “Downloading the recognition model · 312 / 484 MB”
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Estimated seconds left, empty when unknown
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eta: Option<u64>,
    /// Which web page this task is for (the extension's subs task that downloads subtitles by URL has it): the Downloads list row shows the site icon
    #[serde(skip_serializing_if = "Option::is_none")]
    pub src: Option<String>,
}

#[derive(Clone)]
pub struct Reporter {
    core: Core,
    status: std::sync::Arc<std::sync::Mutex<TaskStatus>>,
    last: std::sync::Arc<std::sync::Mutex<std::time::Instant>>,
    cancel: CancellationToken,
}

impl Reporter {
    /// The user clicked cancel. The task itself is aborted in `run_task_as`; this is for steps that need to wrap up themselves.
    pub fn token(&self) -> CancellationToken {
        self.cancel.clone()
    }

    pub fn pct(&self, p: f64) {
        self.update(p, None);
    }

    /// Record which web page this task is for (sends a progress event at once so the app shows it immediately)
    pub fn source(&self, url: &str) {
        let s = {
            let mut s = self.status.lock().unwrap();
            s.src = Some(url.to_string());
            s.clone()
        };
        self.core.tasks.record(&s);
        self.core.emit(Event::Task { task: s });
    }

    /// Progress with a note: note is one sentence for people, eta is the estimated seconds left.
    pub fn progress(&self, p: f64, note: impl Into<String>, eta: Option<u64>) {
        self.update(p, Some((note.into(), eta)));
    }

    fn update(&self, p: f64, note: Option<(String, Option<u64>)>) {
        let mut last = self.last.lock().unwrap();
        // When the note changes (“Downloading subtitles…” → “Translating subtitles…”) report it at once, not rate-limited with progress, so the app doesn't stay on the previous line
        let new_note = note.as_ref().is_some_and(|(n, _)| self.status.lock().unwrap().note.as_deref() != Some(n.as_str()));
        if last.elapsed().as_millis() < 150 && p < 1.0 && !new_note {
            return;
        }
        *last = std::time::Instant::now();
        let s = {
            let mut s = self.status.lock().unwrap();
            s.pct = (p * 100.0).clamp(0.0, 100.0);
            if let Some((n, eta)) = note {
                s.note = Some(n);
                s.eta = eta;
            }
            s.clone()
        };
        self.core.tasks.record(&s);
        self.core.emit(Event::Task { task: s });
    }
}

impl Core {
    /// Run a background task, sending progress events meanwhile, and return the result.
    pub async fn run_task<F, Fut>(&self, kind: &str, title: String, asset_id: Option<i64>, f: F) -> Result<serde_json::Value>
    where
        F: FnOnce(Reporter) -> Fut,
        Fut: std::future::Future<Output = Result<serde_json::Value>>,
    {
        let id = self.new_task_id();
        self.run_task_as(id, kind, title, asset_id, f).await
    }

    pub fn new_task_id(&self) -> u64 {
        self.tasks.next.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn task(&self, id: u64) -> Option<TaskStatus> {
        self.tasks.recent.lock().unwrap().iter().find(|t| t.id == id).cloned()
    }

    /// Cancel a task still running. Returns false for one already finished.
    pub fn cancel_task(&self, id: u64) -> bool {
        match self.tasks.cancels.lock().unwrap().get(&id) {
            Some(t) => {
                t.cancel();
                true
            }
            None => false,
        }
    }

    /// The extension said hello (the hello passed on by the host).
    pub fn note_extension(&self, version: Option<String>, browser: Option<String>) {
        *self.tasks.ext.lock().unwrap() = Some(ExtSeen { at: crate::util::now_ms(), version, browser });
    }

    pub fn extension_status(&self) -> ExtStatus {
        let seen = self.tasks.ext.lock().unwrap().clone();
        let now = crate::util::now_ms();
        match seen {
            Some(s) => ExtStatus { connected: now - s.at <= EXT_ALIVE_MS, last_seen: Some(s.at), version: s.version, browser: s.browser },
            None => ExtStatus { connected: false, last_seen: None, version: None, browser: None },
        }
    }

    /// Like run_task, but the caller gets the id first (the interface must return the id to the extension before running in the background).
    pub async fn run_task_as<F, Fut>(&self, id: u64, kind: &str, title: String, asset_id: Option<i64>, f: F) -> Result<serde_json::Value>
    where
        F: FnOnce(Reporter) -> Fut,
        Fut: std::future::Future<Output = Result<serde_json::Value>>,
    {
        let st = TaskStatus { id, kind: kind.into(), title, asset_id, pct: 0.0, st: "run", result: None, err: None, note: None, eta: None, src: None };
        self.tasks.record(&st);
        self.emit(Event::Task { task: st.clone() });
        let cancel = CancellationToken::new();
        self.tasks.cancels.lock().unwrap().insert(id, cancel.clone());
        let rep = Reporter {
            core: self.clone(),
            status: std::sync::Arc::new(std::sync::Mutex::new(st)),
            last: std::sync::Arc::new(std::sync::Mutex::new(std::time::Instant::now())),
            cancel: cancel.clone(),
        };
        // On cancel the running future is dropped directly: child processes are all kill_on_drop, and steps needing extra wrap-up attach their own drop guard (writing files uses Partial)
        let r = tokio::select! {
            r = f(rep.clone()) => r,
            _ = cancel.cancelled() => Err(anyhow!(CANCELLED)),
        };
        self.tasks.cancels.lock().unwrap().remove(&id);
        let mut s = rep.status.lock().unwrap().clone();
        match &r {
            Ok(v) => {
                s.st = "ok";
                s.pct = 100.0;
                s.result = Some(v.clone());
            }
            Err(_) if cancel.is_cancelled() => {
                s.st = "cancel";
                s.err = Some(CANCELLED.into());
            }
            Err(e) => {
                s.st = "err";
                s.err = Some(e.to_string());
            }
        }
        self.tasks.record(&s);
        self.emit(Event::Task { task: s });
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Options, Paths};
    use std::time::Duration;

    async fn core(dir: &std::path::Path) -> Core {
        Core::open(Options { paths: Paths::portable(dir), sidecar_dir: None, restore: false }).await.unwrap()
    }

    #[tokio::test]
    async fn cancel_running_task() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path()).await;
        let id = core.new_task_id();
        let c2 = core.clone();
        let run = tokio::spawn(async move {
            c2.run_task_as(id, "share", "t".into(), None, |rep| async move {
                rep.pct(0.3);
                tokio::time::sleep(Duration::from_secs(30)).await;
                Ok(serde_json::json!({}))
            })
            .await
        });
        while core.task(id).is_none() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert!(core.cancel_task(id));
        let r = tokio::time::timeout(Duration::from_secs(2), run).await.expect("cancel is prompt").unwrap();
        assert_eq!(r.unwrap_err().to_string(), CANCELLED);
        let t = core.task(id).unwrap();
        assert_eq!((t.st, t.err.as_deref()), ("cancel", Some(CANCELLED)));
        // A finished task can't be cancelled
        assert!(!core.cancel_task(id));
        assert!(!core.cancel_task(9999));
    }

    /// A fake ffmpeg: writes a little to the output (the last argument), then `then` (wait keeps waiting / ok exits normally / fail exits with an error)
    fn fake_ffmpeg(dir: &std::path::Path, then: &str) -> crate::tools::Toolbox {
        let (sh, ps) = match then {
            "wait" => ("exec sleep 30", "Start-Sleep -Seconds 30"),
            "ok" => ("exit 0", "exit 0"),
            _ => ("exit 1", "exit 1"),
        };
        let exe = crate::tools::testkit::fake(
            dir,
            &format!("ffmpeg-{then}"),
            &format!("for a; do out=\"$a\"; done\nprintf 'half' > \"$out\"\n{sh}"),
            &format!("[IO.File]::WriteAllText($args[-1], 'half')\n{ps}"),
        );
        let s = crate::Settings { ffmpeg_path: exe.display().to_string(), ..Default::default() };
        crate::tools::Toolbox::from_settings(&s, None, None)
    }

    /// Cancel a convert that's writing a file: the half-written file is deleted; a normally finished one is kept; one where ffmpeg errored is deleted as before
    #[tokio::test]
    async fn cancel_removes_partial_output() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path()).await;
        let job = |tools: crate::tools::Toolbox, out: std::path::PathBuf| {
            let c2 = core.clone();
            let id = core.new_task_id();
            let run = tokio::spawn(async move {
                c2.run_task_as(id, "convert", "Sintel → MP4".into(), Some(1), |rep| async move {
                    crate::ffmpeg::Job { tools: &tools, duration: Some(60.0), extra: vec![] }.run(&[], &[], &out, |p| rep.pct(p)).await?;
                    Ok(serde_json::json!({}))
                })
                .await
            });
            (id, run)
        };
        // Cancelled halfway through
        let out = dir.path().join("Sintel (converted).mp4");
        let (id, run) = job(fake_ffmpeg(dir.path(), "wait"), out.clone());
        let t0 = std::time::Instant::now();
        while !out.exists() {
            assert!(t0.elapsed() < Duration::from_secs(10), "the fake ffmpeg didn't start writing");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(core.cancel_task(id));
        let r = tokio::time::timeout(Duration::from_secs(2), run).await.expect("cancel is prompt").unwrap();
        assert_eq!(r.unwrap_err().to_string(), CANCELLED);
        assert_eq!(core.task(id).unwrap().st, "cancel");
        assert!(!out.exists(), "nothing half-finished is left after a cancel");
        // Finished normally: kept
        let done = dir.path().join("Sintel (converted 2).mp4");
        let (_, run) = job(fake_ffmpeg(dir.path(), "ok"), done.clone());
        run.await.unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(&done).unwrap(), "half");
        // ffmpeg itself errors: deleted too (this was already the case)
        let bad = dir.path().join("Sintel (converted 3).mp4");
        let (_, run) = job(fake_ffmpeg(dir.path(), "fail"), bad.clone());
        assert!(run.await.unwrap().is_err());
        assert!(!bad.exists());
    }

    #[tokio::test]
    async fn finished_task_is_not_cancelled() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path()).await;
        let v = core.run_task("convert", "x".into(), None, |_| async { Ok(serde_json::json!({"a": 1})) }).await.unwrap();
        assert_eq!(v["a"], 1);
        let t = core.task(1).unwrap();
        assert_eq!(t.st, "ok");
        assert!(!core.cancel_task(1));
    }

    #[tokio::test]
    async fn extension_seen() {
        let dir = tempfile::tempdir().unwrap();
        let core = core(dir.path()).await;
        let s = core.extension_status();
        assert!(!s.connected && s.last_seen.is_none());
        core.note_extension(Some("0.2.0".into()), Some("chrome".into()));
        let s = core.extension_status();
        assert!(s.connected);
        assert_eq!(s.version.as_deref(), Some("0.2.0"));
        // No hello for too long counts as disconnected
        core.tasks.ext.lock().unwrap().as_mut().unwrap().at -= EXT_ALIVE_MS + 1;
        assert!(!core.extension_status().connected);
    }
}

#[cfg(test)]
mod scratch_tests {
    use super::*;

    /// In all three cases — finishing normally, erroring midway, the future dropped (cancel) — scratch files and folders are deleted; ones with the wrong name aren't
    #[tokio::test]
    async fn scratch_is_removed_however_it_ends() {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("work");
        std::fs::create_dir_all(&work).unwrap();
        // Finishes normally: the folder is deleted together with its contents
        {
            let d = work.join("whisper-1");
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("audio.wav"), b"x").unwrap();
            let _g = Scratch::new(&d);
        }
        assert!(!work.join("whisper-1").exists());
        // Errors midway and returns: the file is deleted too
        let f = work.join("burn-2.srt");
        let r: Result<()> = (|| {
            std::fs::write(&f, b"1")?;
            let _g = Scratch::new(&f);
            anyhow::bail!("something went wrong")
        })();
        assert!(r.is_err() && !f.exists());
        // Task cancelled: the future is dropped while parked on await
        let d = work.join("subs-9-3");
        let d2 = d.clone();
        let fut = async move {
            std::fs::create_dir_all(&d2).unwrap();
            let _g = Scratch::new(&d2);
            std::future::pending::<()>().await;
        };
        let h = tokio::spawn(fut);
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(d.exists());
        h.abort();
        let _ = h.await;
        assert!(!d.exists(), "the scratch folder is still there after a cancel");
        // Names that aren't scratch files: not deleted (so a mistake can't delete something else)
        let keep = work.join("abc.info.json");
        std::fs::write(&keep, b"{}").unwrap();
        drop(Scratch::new(&keep));
        assert!(keep.exists());
    }

    /// Only ones over a day old with matching names are cleared; new ones and downloaded resume files are untouched
    #[test]
    fn sweep_only_old_scratch() {
        let dir = tempfile::tempdir().unwrap();
        let w = dir.path();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 24 * 3600);
        // fs::set_times works on directories too (File::set_modified doesn't on Windows)
        let age = |p: &std::path::Path| std::fs::set_times(p, std::fs::FileTimes::new().set_modified(old)).unwrap();
        std::fs::create_dir_all(w.join("preset-1")).unwrap();
        age(&w.join("preset-1"));
        std::fs::write(w.join("burn-1.srt"), b"1").unwrap();
        age(&w.join("burn-1.srt"));
        std::fs::create_dir_all(w.join("whisper-2")).unwrap(); // new: possibly in use
        std::fs::write(w.join("k1.mp4.part"), b"1").unwrap(); // downloaded resume file: untouched no matter how old
        age(&w.join("k1.mp4.part"));
        sweep_scratch(w);
        assert!(!w.join("preset-1").exists() && !w.join("burn-1.srt").exists());
        assert!(w.join("whisper-2").exists() && w.join("k1.mp4.part").exists());
    }
}
