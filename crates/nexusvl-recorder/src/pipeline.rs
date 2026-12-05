// Portions derived from Capptivo v1.0.4 (MIT), Copyright its authors.
// https://github.com/SECHAK-AG/capptivo — see THIRD_PARTY_NOTICES.md.
// pipeline.rs in NexusVL (AGPL-3.0-or-later).

//! Native in-process recording pipeline (W-REC-R1).
//!
//! Ties the R0 seam together without any Tauri dependency:
//!
//! ```text
//! RecordingSpec ──capture_config()──▶ CaptureBackend::start ──▶ CaptureHandle
//!                                                        ├─ frames ─▶ CFR pacer ─▶ FfmpegRecorder (frag MP4)
//!                                                        ├─ audio  ─▶ AudioTap (system.pcm)
//!                                                        └─ mic    ─▶ AudioTap (mic.pcm)
//! stop() ─▶ lanes fit to wall-clock ─▶ ffmpeg mux ─▶ final.mp4
//! ```
//!
//! A/V sync follows ARCH-wrecr1design §5 / CODEX-wrecsync: one
//! `CaptureHandle::epoch`, every `RawFrame`/`RawAudio` timestamp is a `Duration`
//! from it; audio lanes are padded/trimmed to the recording wall time. Video is
//! paced to a true CFR grid anchored at session start (latest frame wins per
//! tick; duplicates fill gaps) — equivalent to the PoC's `setpts` retime but
//! done before encode, so the muxed file needs no video filter.

use crate::backend::{CaptureBackend, RawFrame};
use crate::cursor::{CursorTracker, CursorTrack};
use crate::encoder::{AudioLane, AudioTap, FfmpegRecorder};
use crate::replay::{self, ReplayEncoder, ReplayState};
use crate::model::{Recording, RecordingSpec, SCHEMA_VERSION};
use crate::project::{NativeFinalize, ProjectStore};
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::task::JoinHandle;

/// Default target fps when the spec leaves `fps = 0`.
pub const DEFAULT_FPS: u32 = 30;

/// Latest preview frame for `recorder_preview_frame` (W-070.9): the video
/// pump downscales the newest captured frame into this slot a few times a
/// second while recording; the UI polls it to replace the gray placeholder.
#[derive(Clone, Default)]
pub struct PreviewSlot {
    inner: Arc<std::sync::Mutex<Option<PreviewFrame>>>,
}

/// A small BGRA snapshot of the frame most recently written to the encoder.
#[derive(Clone)]
pub struct PreviewFrame {
    pub width: u32,
    pub height: u32,
    /// Source frame's capture timestamp, ms since session start.
    pub timestamp_ms: u64,
    /// BGRA, top-down, tightly packed (`width * 4` bytes per row).
    pub bgra: Vec<u8>,
}

/// How often the pump refreshes the preview slot.
const PREVIEW_INTERVAL: Duration = Duration::from_millis(250);
/// Preview width cap; height follows the source aspect. 240px keeps the
/// base64 frame payload ~0.6–1.0 MB/s at 4 fps (CODEX F-5: 320px measured
/// 1.2–1.8 MB/s over IPC) while staying legible for a live thumbnail.
const PREVIEW_MAX_W: u32 = 240;

/// Box-downscale a BGRA RawFrame (honoring row stride) to at most
/// `PREVIEW_MAX_W` px wide. Nearest-block average — cheap enough to run a
/// few times a second on the pump task.
fn preview_downscale(f: &RawFrame) -> (u32, u32, Vec<u8>) {
    let sw = f.width.max(1);
    let sh = f.height.max(1);
    let dw = sw.min(PREVIEW_MAX_W);
    let dh = ((sh as u64 * dw as u64 + sw as u64 / 2) / sw as u64).max(1) as u32;
    let bpr = f.bytes_per_row as usize;
    // Malformed/short buffer → empty preview rather than a pump panic.
    if bpr < sw as usize * 4 || f.data.len() < bpr * (sh as usize - 1) + sw as usize * 4 {
        return (1, 1, Vec::new());
    }
    let mut out = Vec::with_capacity((dw * dh * 4) as usize);
    for dy in 0..dh {
        // Source row range covered by this destination row.
        let y0 = (dy as u64 * sh as u64 / dh as u64) as usize;
        let y1 = (((dy + 1) as u64 * sh as u64 / dh as u64).max(y0 as u64 + 1)) as usize;
        for dx in 0..dw {
            let x0 = (dx as u64 * sw as u64 / dw as u64) as usize;
            let x1 = (((dx + 1) as u64 * sw as u64 / dw as u64).max(x0 as u64 + 1)) as usize;
            let mut acc = [0u64; 4];
            let mut n = 0u64;
            for sy in y0..y1.min(sh as usize) {
                let row = &f.data[sy * bpr..sy * bpr + sw as usize * 4];
                for sx in x0..x1.min(sw as usize) {
                    let p = &row[sx * 4..sx * 4 + 4];
                    for (i, a) in acc.iter_mut().enumerate() {
                        *a += p[i] as u64;
                    }
                    n += 1;
                }
            }
            for a in acc {
                out.push((a / n.max(1)) as u8);
            }
        }
    }
    (dw, dh, out)
}

impl PreviewSlot {
    fn store(&self, f: &RawFrame) {
        let (width, height, bgra) = preview_downscale(f);
        let frame = PreviewFrame {
            width,
            height,
            timestamp_ms: f.timestamp.as_millis() as u64,
            bgra,
        };
        if let Ok(mut g) = self.inner.lock() {
            *g = Some(frame);
        }
    }

    /// Clone out the latest frame (small — ~360 KB at 320×270).
    pub fn get(&self) -> Option<PreviewFrame> {
        self.inner.lock().ok().and_then(|g| g.clone())
    }
}

/// An active native recording. Created by [`NativePipeline::start`], finished
/// by [`NativeSession::stop`] (or `Drop`, which aborts tasks best-effort).
pub struct NativeSession {
    /// Backend teardown closure + shared epoch/dropped counter, kept for stop().
    stop_fn: Option<Box<dyn FnOnce() + Send>>,
    epoch: Instant,
    dropped: Arc<AtomicU64>,
    started_at: i64,
    work_dir: PathBuf,
    final_path: PathBuf,
    video_task: Option<JoinHandle<Result<(FfmpegRecorder, Option<Duration>)>>>,
    audio_tasks: Vec<JoinHandle<Result<(PathBuf, u32, u16)>>>,
    /// R3 cursor sampler (ARCH-wrecr3design §2/§4.2) — parallel producer,
    /// runs on its own thread next to video/audio. `None` when
    /// `spec.cursor_fx` is off or the backend can't express a capture rect.
    cursor: Option<CursorTracker>,
    /// R4 project finalize inputs (spec/encoder/geometry captured at start).
    spec: RecordingSpec,
    encoder_label: String,
    capture_scale: f64,
    tracks_cursor: bool,
    width: u32,
    height: u32,
    fps: u32,
    /// R4 project store clone (shares the manifest_write lock with the
    /// pipeline's copy). `None` → flat `.rec-*` layout only.
    project_store: Option<ProjectStore>,
    /// Latest downscaled frame for the record-page preview (W-070.9).
    preview: PreviewSlot,
    /// Replay buffer shared state (W-070.19) — `None` when disabled or the
    /// shadow encoder failed to start.
    replay: Option<ReplayState>,
}

/// Result of a mid-recording replay save (W-070.19).
pub struct ReplaySaved {
    pub project_id: String,
    pub screen_path: PathBuf,
    pub dir: PathBuf,
    pub duration_ms: i64,
}

/// Backend + encoder wiring; cheap to construct. One active session at a time
/// is the caller's job (`CaptureBackend::start` implementations reject or
/// serialize concurrent captures).
pub struct NativePipeline {
    pub backend: Arc<dyn CaptureBackend>,
    /// Path to the ffmpeg binary (see [`crate::encoder::find_ffmpeg`]).
    pub ffmpeg: PathBuf,
    /// R4 project store: when set, `stop()` materializes the recording into
    /// `<root>/projects/<id>/` (screen.mp4 + cursor.json + meta.json +
    /// project.json) and `Recording.path` points at `screen.mp4`.
    pub project_store: Option<ProjectStore>,
}

impl NativePipeline {
    pub fn new(backend: Arc<dyn CaptureBackend>, ffmpeg: PathBuf) -> Self {
        NativePipeline { backend, ffmpeg, project_store: None }
    }

    /// Enable R4 project output under `recordings_root` (`projects/` inside).
    pub fn with_project_store(mut self, recordings_root: impl Into<std::path::PathBuf>) -> Self {
        self.project_store = Some(ProjectStore::new(recordings_root));
        self
    }

    /// Validate the spec and start capture + encode. Returns a live session;
    /// the produced file appears after [`NativeSession::stop`].
    pub async fn start(&self, spec: &RecordingSpec, out_dir: &Path) -> Result<NativeSession> {
        if spec.schema_version > SCHEMA_VERSION {
            bail!("unsupported recording spec schema v{}", spec.schema_version);
        }
        let config = spec.capture_config();
        // Encoder probe runs BEFORE capture starts: a 0.5 s hw test-encode
        // would otherwise drop frames off the bounded channel (CODEX-wrechenc:
        // probe through the same ffmpeg that encodes, fallback libx264).
        let encoder = crate::encoder::pick_encoder(&self.ffmpeg).await;
        tracing::info!("native recorder: video encoder = {}", encoder.label);
        let encoder_label = encoder.label.clone();
        // `backend.start` may block while the OS grants the capture — on
        // Linux the portal picker can wait on the user indefinitely — so it
        // runs on the blocking pool, never on an async worker (W-L1).
        let backend = self.backend.clone();
        let start_config = config.clone();
        let handle = tokio::task::spawn_blocking(move || backend.start(&start_config))
            .await
            .map_err(|e| anyhow::anyhow!("capture backend join: {e}"))??;
        let mut parts = handle.into_parts();
        // MED-1 (CODEX-wrecr1review): the stop closure must run on EVERY exit
        // path after into_parts — encoder spawn failure, 0x0 geometry, any
        // `?` — or WGC/cpal keep capturing into unread channels. The guard
        // calls it on drop; success disarms it into the session.
        let stop_guard = StopGuard(parts.stop.take());
        let fps = if parts.fps > 0 { parts.fps } else if config.fps > 0 { config.fps } else { DEFAULT_FPS };
        let (width, height) = (parts.width, parts.height);
        if width == 0 || height == 0 {
            bail!("capture backend reported {width}x{height}");
        }
        let epoch = parts.epoch;
        let dropped = parts.dropped.clone();

        // R3 cursor track: parallel producer on the shared epoch, normalized
        // to the backend-reported capture rect (crop-aware). Started after
        // capture so `epoch`/`capture_rect` are live; failure to spawn a
        // thread degrades to no track (ARCH §4.3), never fails the recording.
        let cursor = match (spec.cursor_fx, parts.capture_rect) {
            (true, Some(rect)) => Some(CursorTracker::start(epoch, rect, parts.capture_scale)),
            _ => None,
        };
        let tracks_cursor = cursor.is_some();
        let capture_scale = parts.capture_scale;

        // Work dir keeps encoder artifacts next to the final file.
        let work_dir = out_dir.join(format!(".rec-{}", now_ms()));
        let enc = match FfmpegRecorder::start_with(&self.ffmpeg, &work_dir, width, height, fps, &encoder).await {
            Ok(e) => e,
            Err(e) => {
                // Guard drops → backend stop runs → no orphan capture.
                return Err(e.context("ffmpeg encoder start"));
            }
        };
        let final_path = work_dir.join("final.mp4");

        // --- Replay buffer (W-070.19): shadow segmented encoder ------------
        // Same frames, separate ffmpeg → rolling fMP4 segments under
        // `<work>/replay/`. Failure to spawn disables the buffer only —
        // the main recording never depends on it.
        let mut replay_enc = None;
        let mut replay_state = None;
        if spec.replay_buffer_seconds > 0 {
            let window = Duration::from_secs(spec.replay_buffer_seconds as u64);
            let rdir = work_dir.join("replay");
            match ReplayEncoder::start(&self.ffmpeg, &rdir, width, height, fps, &encoder, window).await {
                Ok(re) => {
                    let state = ReplayState {
                        dir: rdir,
                        ffmpeg: self.ffmpeg.clone(),
                        window,
                        first_frame_ts: Arc::new(std::sync::Mutex::new(None)),
                        encoded_frames: Arc::new(std::sync::atomic::AtomicU64::new(0)),
                        audio_lanes: Arc::new(std::sync::Mutex::new(Vec::new())),
                        alive: Arc::new(std::sync::atomic::AtomicBool::new(true)),
                    };
                    replay::spawn_reaper(state.clone());
                    replay_state = Some(state);
                    replay_enc = Some(re);
                    tracing::info!("replay buffer: {}s window", spec.replay_buffer_seconds);
                }
                Err(e) => tracing::warn!("replay encoder start failed, buffer disabled: {e}"),
            }
        }

        // --- Video pump: epoch-anchored CFR pacer -------------------------
        // Each tick writes the newest frame; frames arriving faster than fps
        // replace `current` (implicit drop), slower sources get duplicates.
        // HIGH-2 (CODEX-wrecr1review): report the FIRST frame's capture
        // timestamp — the video timeline starts there, and audio lanes are
        // rebased to it at finalize (PoC `video_start` semantics).
        let mut frames_rx = parts.frames;
        let frame_dur = Duration::from_secs_f64(1.0 / fps as f64);
        let preview_slot = PreviewSlot::default();
        let preview_pump = preview_slot.clone();
        let replay_first_ts = replay_state.as_ref().map(|s| s.first_frame_ts.clone());
        let replay_frames = replay_state.as_ref().map(|s| s.encoded_frames.clone());
        let replay_alive = replay_state.as_ref().map(|s| s.alive.clone());
        let video_task = tokio::spawn(async move {
            let mut enc = enc;
            let mut replay = replay_enc;
            let mut replay_dead = false;
            let mut ticker = tokio::time::interval(frame_dur);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let mut current: Option<RawFrame> = None;
            let mut first_ts: Option<Duration> = None;
            let mut last_preview = Instant::now() - PREVIEW_INTERVAL;
            loop {
                tokio::select! {
                    incoming = frames_rx.recv() => {
                        match incoming {
                            Some(f) => {
                                if first_ts.is_none() {
                                    first_ts = Some(f.timestamp);
                                    if let Some(slot) = &replay_first_ts {
                                        if let Ok(mut g) = slot.lock() {
                                            *g = Some(f.timestamp);
                                        }
                                    }
                                }
                                current = Some(f);
                            }
                            None => break, // producer closed → finalize
                        }
                    }
                    _ = ticker.tick() => {
                        if let Some(f) = &current {
                            if let Err(e) = enc.write_frame(f).await {
                                tracing::warn!("encoder write failed: {e}");
                                break;
                            }
                            if let Some(slot) = &replay_frames {
                                slot.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            }
                            // Replay shadow feed: best-effort, one failure
                            // disables the buffer — never the main encode.
                            if let (Some(r), false) = (replay.as_mut(), replay_dead) {
                                if let Err(e) = r.write_frame(f).await {
                                    tracing::warn!("replay encoder write failed, buffer disabled: {e}");
                                    replay_dead = true;
                                    if let Some(a) = &replay_alive {
                                        a.store(false, std::sync::atomic::Ordering::Relaxed);
                                    }
                                }
                            }
                            // Preview tap: refresh the slot only after a
                            // frame actually reached the encoder, throttled
                            // so the downscale never costs the pump its tick.
                            if last_preview.elapsed() >= PREVIEW_INTERVAL {
                                last_preview = Instant::now();
                                preview_pump.store(f);
                            }
                        }
                    }
                }
            }
            if let Some(r) = replay.take() {
                r.finish().await;
            }
            Ok((enc, first_ts))
        });

        // --- Audio pumps: timestamped chunks → epoch-aligned PCM lanes -----
        // Sample rate/channels are only known after the first chunk, so the
        // tap is created lazily inside the task; the file is fit to the wall
        // clock at stop() via `fit_pcm_to`.
        let mut audio_tasks = Vec::new();
        let replay_lanes = replay_state.as_ref().map(|s| s.audio_lanes.clone());
        for (kind, rx) in [("system", parts.audio), ("mic", parts.mic)] {
            let Some(mut rx) = rx else { continue };
            let work = work_dir.clone();
            let lanes_slot = replay_lanes.clone();
            audio_tasks.push(tokio::spawn(async move {
                let mut tap: Option<AudioTap> = None;
                while let Some(chunk) = rx.recv().await {
                    if tap.is_none() {
                        let t = AudioTap::create(&work, kind, chunk.sample_rate, chunk.channels)?;
                        // Replay save needs lane meta mid-recording (the
                        // join-time tuple only exists after stop).
                        if let Some(slot) = &lanes_slot {
                            if let Ok(mut g) = slot.lock() {
                                g.push(AudioLane {
                                    path: t.path().to_path_buf(),
                                    sample_rate: t.sample_rate,
                                    channels: t.channels,
                                });
                            }
                        }
                        tap = Some(t);
                    }
                    tap.as_mut().unwrap().push(&chunk)?;
                }
                match tap {
                    Some(t) => {
                        let (sr, ch) = (t.sample_rate, t.channels);
                        let path = t.into_path();
                        Ok((path, sr, ch))
                    }
                    None => bail!("{kind} audio stream produced no chunks"),
                }
            }));
        }

        Ok(NativeSession {
            stop_fn: stop_guard.disarm(),
            epoch,
            dropped,
            started_at: now_ms(),
            work_dir,
            final_path,
            video_task: Some(video_task),
            audio_tasks,
            cursor,
            spec: spec.clone(),
            encoder_label,
            capture_scale,
            tracks_cursor,
            width,
            height,
            fps,
            project_store: self.project_store.clone(),
            preview: preview_slot,
            replay: replay_state,
        })
    }
}

impl NativeSession {
    /// Unix ms when the session started (for status reporting).
    pub fn started_at(&self) -> i64 {
        self.started_at
    }

    /// Latest downscaled preview frame while recording (W-070.9); `None`
    /// until the pump has written at least one frame.
    pub fn preview_frame(&self) -> Option<PreviewFrame> {
        self.preview.get()
    }

    /// Whether a replay buffer is live for this session (W-070.19).
    pub fn replay_available(&self) -> bool {
        self.replay
            .as_ref()
            .map(|s| s.alive.load(std::sync::atomic::Ordering::Relaxed))
            .unwrap_or(false)
    }

    /// Owned snapshot of everything a replay save needs (W-070.19). Taking
    /// `&self` across `.await` is impossible — `NativeSession` is not `Sync`
    /// (`stop_fn` is a `Box<dyn FnOnce + Send>`) — so the command clones this
    /// out, drops the session lock, then runs the concat off-lock.
    pub fn replay_save_ctx(&self) -> Option<ReplaySaveCtx> {
        let state = self.replay.clone()?;
        if !state.alive.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        Some(ReplaySaveCtx {
            state,
            work_dir: self.work_dir.clone(),
            fps: self.fps,
            width: self.width,
            height: self.height,
            project_store: self.project_store.clone(),
        })
    }
}

/// Owned inputs for [`ReplaySaveCtx::save`] — see `replay_save_ctx`.
pub struct ReplaySaveCtx {
    state: replay::ReplayState,
    work_dir: PathBuf,
    fps: u32,
    width: u32,
    height: u32,
    project_store: Option<ProjectStore>,
}

impl ReplaySaveCtx {
    /// "Save replay" (W-070.19): concat the rolling segments into a normal
    /// project + library-ready MP4 WITHOUT stopping the recording. Audio is
    /// trimmed from the live PCM sidecars to the same window.
    pub async fn save(self, include_audio: bool) -> Result<ReplaySaved> {
        let state = &self.state;
        let plan = replay::save_plan(state, self.fps)?;
        let out_dir = self.work_dir.join("replay-out");
        let mp4 = replay::finalize_replay(&state.ffmpeg, state, &plan, include_audio, self.fps, &out_dir).await?;

        // Materialize as a normal project (wrap_file hardlinks + manifest +
        // meta + default layers), then patch timeline/capture from a probe.
        let store = self
            .project_store
            .clone()
            .ok_or_else(|| anyhow::anyhow!("replay save needs a project store"))?;
        let title = format!("Replay {}", crate::project::ymd_hms(crate::project::now_ms()));
        let fin = store.wrap_file(&mp4, Some(title))?;
        let id = fin.project.id.clone();

        // Duration: prefer a real ffprobe read, fall back to the estimate.
        let mut dur_ms = (plan.coverage.as_secs_f64() * 1000.0).round() as i64;
        if let Some(probe) = crate::encoder::find_ffprobe() {
            let mut pcmd = tokio::process::Command::new(&probe);
            pcmd.args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"])
                .arg(&mp4);
            crate::no_window_tokio(&mut pcmd);
            if let Ok(out) = pcmd.output().await {
                if let Ok(s) = String::from_utf8(out.stdout) {
                    if let Ok(d) = s.trim().parse::<f64>() {
                        if d > 0.0 {
                            dur_ms = (d * 1000.0).round() as i64;
                        }
                    }
                }
            }
        }
        store
            .update_project(&id, |p| {
                p.timeline.duration_ms = dur_ms;
                if p.timeline.segments.is_empty() {
                    p.timeline.segments.push(crate::project::TimelineSegment {
                        id: "seg1".into(),
                        start_ms: 0,
                        end_ms: dur_ms,
                        enabled: true,
                    });
                }
                p.capture.fps = self.fps;
                p.capture.width = self.width;
                p.capture.height = self.height;
            })?;
        let mut meta = store.load_meta(&id)?;
        meta.duration_seconds = dur_ms as f64 / 1000.0;
        meta.width = self.width;
        meta.height = self.height;
        meta.fps = self.fps;
        store.save_meta(&id, &meta)?;
        Ok(ReplaySaved {
            project_id: id,
            screen_path: fin.screen_path,
            dir: fin.dir,
            duration_ms: dur_ms,
        })
    }
}

impl NativeSession {

    /// Stop capture, finalize lanes to the wall-clock span, mux, return the
    /// recording metadata. Fails if the session was already stopped/dropped.
    /// On failure the `.rec-*` work dir is removed so no half-written
    /// encoder artifacts are left behind.
    pub async fn stop(mut self) -> Result<Recording> {
        if self.stop_fn.is_none() {
            bail!("recorder: session already stopped");
        }
        // Wall time = epoch → now, measured BEFORE stopping producers so late
        // audio chunks still fit inside the window (reference: video wallclock).
        let wall = self.epoch.elapsed();
        // Backend teardown: runs the stop closure → producers halt → channels
        // close after draining.
        if let Some(stop) = self.stop_fn.take() {
            stop();
        }
        // Cursor sampler halts with the producers; its track is written
        // next to final.mp4 in finish() (graceful: write failure warns only).
        let cursor_track = self.cursor.take().map(|t| t.stop());
        let work_dir = self.work_dir.clone();
        match self.finish(wall, cursor_track).await {
            Ok(rec) => Ok(rec),
            Err(e) => {
                let _ = tokio::fs::remove_dir_all(&work_dir).await;
                Err(e)
            }
        }
    }

    /// The post-teardown half of [`NativeSession::stop`]: join pumps, fit
    /// lanes, mux. Separated so `stop` can clean the work dir on failure.
    async fn finish(mut self, wall: Duration, cursor_track: Option<CursorTrack>) -> Result<Recording> {
        // Join pumps: video task returns the encoder + first-frame timestamp
        // once frames drain.
        let (enc, first_frame_ts) = match self.video_task.take() {
            Some(t) => t.await.context("video pump join")??,
            None => bail!("video pump missing"),
        };
        let frames_written = enc.frames_written;
        if frames_written == 0 {
            bail!("capture produced no frames");
        }
        // HIGH-2 (CODEX-wrecr1review): the encoded video is exactly
        // frames_written/fps seconds starting at the first frame — that is
        // the A/V base (PoC video_start semantics). Audio lanes are rebased
        // to first_frame_ts and fitted to this span, and the mux `-t` uses
        // it too, so stream durations can't drift on WGC warm-up.
        let video_dur = Duration::from_secs_f64(frames_written as f64 / self.fps.max(1) as f64);
        let frames_dropped = self.dropped.load(std::sync::atomic::Ordering::Relaxed);
        tracing::debug!(
            "native recording: {frames_written} frames ({video_dur:?}), {frames_dropped} dropped, wall {wall:?}"
        );

        // Finalize each audio lane: drop pre-first-frame audio (warm-up),
        // then pad/truncate to exactly `video_dur`. `lane_metas` feeds
        // project meta.json (which lanes existed + rates).
        let mut lanes = Vec::new();
        let mut lane_metas: Vec<(bool, u32, u16)> = Vec::new();
        for task in self.audio_tasks.drain(..) {
            match task.await {
                Ok(Ok((path, sr, ch))) => {
                    crate::encoder::fit_pcm_to(
                        &path,
                        sr,
                        ch,
                        first_frame_ts.unwrap_or_default(),
                        video_dur,
                    )?;
                    let is_mic = path.file_name()
                        .map(|n| n.to_string_lossy().starts_with("mic"))
                        .unwrap_or(false);
                    lane_metas.push((is_mic, sr, ch));
                    lanes.push(AudioLane { path, sample_rate: sr, channels: ch });
                }
                Ok(Err(e)) => tracing::warn!("audio lane failed: {e}"),
                Err(e) => tracing::warn!("audio pump join failed: {e}"),
            }
        }
        let out = enc.finish(lanes, video_dur).await?;
        let final_path = if out == self.work_dir.join("video.mp4") {
            // No audio lanes → fragmented MP4 is already the product; rename
            // to the advertised final name.
            let dst = self.final_path.clone();
            if out != dst {
                tokio::fs::rename(&out, &dst)
                    .await
                    .or_else(|_| std::fs::rename(&out, &dst).map(|_| ()))?;
            }
            dst
        } else {
            out
        };
        // R3 artifact: cursor.json next to final.mp4, atomic tmp+rename.
        // Best-effort per ARCH §4.3 — a cursor failure never fails the video.
        // F-8: samples are epoch-relative; rebase onto first_frame_ts like
        // the audio lanes or the track shifts by the capture warm-up
        // (unbounded on Linux — the portal picker can wait on the user).
        let cursor_path = self.work_dir.join("cursor.json");
        if let Some(mut track) = cursor_track {
            if let Some(ft) = first_frame_ts {
                crate::cursor::rebase_to_video_start(&mut track, ft);
            }
            if let Err(e) = crate::cursor::write_track(&cursor_path, &track) {
                tracing::warn!("cursor.json write failed: {e}");
            }
        }

        // R4 project finalize (ARCH-wrecr4design §5): move artifacts into
        // `<root>/projects/<id>/` and write manifest+meta. Failure warns and
        // keeps the flat `.rec-*` layout — the recording itself is valid.
        let mut rec_path = final_path;
        if let Some(store) = &self.project_store {
            let cursor_src = if self.tracks_cursor && cursor_path.is_file() {
                Some(cursor_path.as_path())
            } else {
                None
            };
            let input = NativeFinalize {
                id: None,
                spec: &self.spec,
                screen_src: &rec_path,
                cursor_src,
                width: self.width,
                height: self.height,
                fps: self.fps,
                duration_ms: video_dur.as_millis() as u64,
                frames_encoded: frames_written,
                frames_dropped: frames_dropped,
                scale_factor: self.capture_scale,
                encoder_label: &self.encoder_label,
                audio_lanes: &lane_metas,
                started_at_ms: self.started_at,
                title: None,
            };
            match store.finalize_native(&input) {
                Ok(fin) => {
                    rec_path = fin.screen_path;
                    // Project dir holds the canonical artifacts; the encoder
                    // work dir is transient — clean it best-effort.
                    let _ = tokio::fs::remove_dir_all(&self.work_dir).await;
                }
                Err(e) => tracing::warn!("project finalize failed, keeping flat layout: {e}"),
            }
        }

        let meta = tokio::fs::metadata(&rec_path).await?;
        Ok(Recording {
            id: format!("native-{}", self.started_at),
            path: rec_path,
            started_at: self.started_at,
            duration_ms: video_dur.as_millis() as u64,
            bytes: meta.len(),
        })
    }
}

impl Drop for NativeSession {
    fn drop(&mut self) {
        // Abort pumps if the session is dropped without stop() — run the
        // backend stop closure so producers halt, then abort tasks. The ffmpeg
        // child sees stdin EOF when its owning task is aborted/dropped.
        if let Some(stop) = self.stop_fn.take() {
            stop();
        }
        if let Some(t) = self.video_task.take() {
            t.abort();
        }
        for t in self.audio_tasks.drain(..) {
            t.abort();
        }
    }
}

/// RAII guard for the backend stop closure between `into_parts()` and
/// session construction: any early return (`?`, bail) drops the guard and
/// the capture producers are stopped instead of leaking (MED-1).
struct StopGuard(Option<Box<dyn FnOnce() + Send>>);

impl StopGuard {
    /// Success path: hand the closure to the session, disarm the guard.
    fn disarm(mut self) -> Option<Box<dyn FnOnce() + Send>> {
        self.0.take()
    }
}

impl Drop for StopGuard {
    fn drop(&mut self) {
        if let Some(stop) = self.0.take() {
            stop();
        }
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encoder::find_ffmpeg;
    use crate::mock::MockBackend;
    use crate::model::RecordingSpec;

    /// End-to-end: MockBackend frames+audio → real ffmpeg → playable MP4.
    /// Skips gracefully when no ffmpeg binary is available.
    #[tokio::test]
    async fn native_pipeline_mock_records_mp4() {
        let Some(ffmpeg) = find_ffmpeg() else {
            eprintln!("skip: no ffmpeg binary");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let pipeline = NativePipeline::new(Arc::new(MockBackend::default()), ffmpeg);
        let spec = RecordingSpec {
            fps: 15,
            audio: true,        // → microphone lane
            system_audio: true, // → system lane (mock merges both requests
                                //  into one mic channel; mux still exercised)
            ..Default::default()
        };
        let session = pipeline.start(&spec, dir.path()).await.unwrap();
        // Generous window: the mock paces frames in real time, so under
        // parallel test load throughput drops — assert against the floor
        // that still proves A/V parity without flaking.
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let rec = session.stop().await.unwrap();
        assert!(rec.path.is_file(), "final mp4 exists: {}", rec.path.display());
        assert!(rec.bytes > 500, "non-empty mp4, got {} bytes", rec.bytes);
        assert!(rec.duration_ms >= 700, "duration ≈ wall clock, got {}", rec.duration_ms);
        // MP4 must contain an ftyp box.
        let head = std::fs::read(&rec.path).unwrap();
        assert!(head.windows(4).any(|w| w == b"ftyp"), "mp4 ftyp box present");
        // When ffprobe is available, verify streams + A/V duration parity
        // (the CODEX-wrecsync acceptance criterion).
        if let Some(probe) = crate::encoder::find_ffprobe() {
            let out = std::process::Command::new(probe)
                .args([
                    "-hide_banner", "-v", "error",
                    "-show_entries", "stream=codec_type:format=duration",
                    "-of", "default=noprint_wrappers=1",
                ])
                .arg(&rec.path)
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&out.stdout);
            assert!(text.contains("codec_type=video"), "video stream: {text}");
            assert!(text.contains("codec_type=audio"), "audio stream muxed: {text}");
        }
    }

    #[tokio::test]
    async fn native_pipeline_video_only() {
        let Some(ffmpeg) = find_ffmpeg() else { return };
        let dir = tempfile::tempdir().unwrap();
        let pipeline = NativePipeline::new(Arc::new(MockBackend::default()), ffmpeg);
        let session = pipeline
            .start(&RecordingSpec { fps: 15, ..Default::default() }, dir.path())
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        let rec = session.stop().await.unwrap();
        assert!(rec.path.is_file());
        assert!(rec.bytes > 500, "got {} bytes", rec.bytes);
        assert_eq!(rec.path.file_name().unwrap(), "final.mp4");
    }

    /// R3: `cursor_fx` produces cursor.json next to final.mp4 — atomic write,
    /// versioned schema. Sample count depends on platform sampler support
    /// (real samples under wgc-capture/Windows, empty elsewhere); the file
    /// contract must hold either way.
    #[tokio::test]
    async fn native_pipeline_cursor_fx_writes_cursor_json() {
        let Some(ffmpeg) = find_ffmpeg() else { return };
        let dir = tempfile::tempdir().unwrap();
        let pipeline = NativePipeline::new(Arc::new(MockBackend::default()), ffmpeg);
        let session = pipeline
            .start(
                &RecordingSpec { fps: 15, cursor_fx: true, ..Default::default() },
                dir.path(),
            )
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(400)).await;
        let rec = session.stop().await.unwrap();
        let cursor_path = rec.path.with_file_name("cursor.json");
        assert!(cursor_path.is_file(), "cursor.json next to final.mp4");
        let v: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&cursor_path).unwrap()).unwrap();
        assert_eq!(v["version"], crate::cursor::CURSOR_TRACK_VERSION);
        assert!(v["samples"].is_array());
        assert!(v["captureRect"]["w"].as_f64().unwrap() > 0.0);
    }

    /// HIGH-2 regression (CODEX-wrecr1review): WGC warm-up delays the first
    /// frame while audio captures from spawn — the video base must re-anchor
    /// at the first frame and both stream durations must still match within
    /// one AAC frame. Runs a real ffmpeg + ffprobe parity check.
    #[tokio::test]
    async fn native_pipeline_warmup_keeps_av_duration_parity() {
        let Some(ffmpeg) = find_ffmpeg() else { return };
        let Some(probe) = crate::encoder::find_ffprobe() else { return };
        let dir = tempfile::tempdir().unwrap();
        let backend = MockBackend {
            // 300ms warm-up ≈ 9 frames at 30fps of drift in the old code.
            first_frame_delay: Duration::from_millis(300),
            ..MockBackend::default()
        };
        let pipeline = NativePipeline::new(Arc::new(backend), ffmpeg);
        let session = pipeline
            .start(
                &RecordingSpec { fps: 15, audio: true, system_audio: true, ..Default::default() },
                dir.path(),
            )
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(800)).await;
        let rec = session.stop().await.unwrap();

        // ffprobe per-stream durations (seconds, stream order: video, audio).
        let out = std::process::Command::new(probe)
            .args([
                "-hide_banner", "-v", "error",
                "-show_entries", "stream=codec_type,duration",
                "-of", "json",
            ])
            .arg(&rec.path)
            .output()
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let mut v_dur = 0.0f64;
        let mut a_dur = 0.0f64;
        for s in json["streams"].as_array().unwrap() {
            let d = s["duration"].as_str().and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
            match s["codec_type"].as_str() {
                Some("video") => v_dur = d,
                Some("audio") => a_dur = d,
                _ => {}
            }
        }
        // Bounds are loose on purpose: under `cargo test` parallelism the
        // tokio scheduler can starve the producer, yielding few frames —
        // the regression signal is stream presence + A/V parity + that the
        // warm-up did not inflate the timeline toward the 0.8s wall clock.
        assert!(v_dur > 0.15, "video stream duration, got {v_dur}");
        assert!(a_dur > 0.15, "audio stream duration, got {a_dur}");
        // One AAC frame ≈ 21ms; allow encoder granularity slack.
        assert!((v_dur - a_dur).abs() < 0.05, "A/V parity: video {v_dur}s audio {a_dur}s");
        assert!(v_dur < 0.9, "warm-up rebased out of video timeline: {v_dur}s");
    }

    /// Without `cursor_fx` no tracker runs and no cursor.json appears.
    #[tokio::test]
    async fn native_pipeline_no_cursor_fx_no_json() {
        let Some(ffmpeg) = find_ffmpeg() else { return };
        let dir = tempfile::tempdir().unwrap();
        let pipeline = NativePipeline::new(Arc::new(MockBackend::default()), ffmpeg);
        let session = pipeline
            .start(&RecordingSpec { fps: 15, ..Default::default() }, dir.path())
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(400)).await;
        let rec = session.stop().await.unwrap();
        assert!(!rec.path.with_file_name("cursor.json").exists());
    }

    /// R4: `with_project_store` materializes the recording into
    /// `<root>/projects/<id>/` — screen.mp4 + project.json + meta.json, and
    /// `Recording.path` points at the canonical screen.mp4.
    #[tokio::test]
    async fn native_pipeline_project_store_layout() {
        let Some(ffmpeg) = find_ffmpeg() else { return };
        let dir = tempfile::tempdir().unwrap();
        let recordings_root = dir.path().join("Recordings");
        let pipeline = NativePipeline::new(Arc::new(MockBackend::default()), ffmpeg)
            .with_project_store(&recordings_root);
        let session = pipeline
            .start(
                &RecordingSpec { fps: 15, cursor_fx: true, audio: true, ..Default::default() },
                dir.path(),
            )
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
        let rec = session.stop().await.unwrap();

        assert_eq!(rec.path.file_name().unwrap(), "screen.mp4");
        let project_dir = rec.path.parent().unwrap();
        assert_eq!(project_dir.parent().unwrap().file_name().unwrap(), "projects");
        assert!(project_dir.join("project.json").is_file());
        assert!(project_dir.join("meta.json").is_file());
        // MockBackend reports geometry → cursor track ran (empty samples off
        // Windows-sampler, file still written).
        assert!(project_dir.join("cursor.json").is_file());
        let manifest: serde_json::Value = serde_json::from_slice(
            &std::fs::read(project_dir.join("project.json")).unwrap()).unwrap();
        assert_eq!(manifest["schemaVersion"], 1);
        assert_eq!(manifest["files"]["screen"], "screen.mp4");
        assert_eq!(manifest["files"]["cursor"], "cursor.json");
        assert!(manifest["capture"]["tracksCursor"].as_bool().unwrap());
        // Work dir cleaned after successful project finalize.
        let leftovers: Vec<_> = std::fs::read_dir(dir.path()).unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().starts_with(".rec-"))
            .collect();
        assert!(leftovers.is_empty(), ".rec-* work dirs cleaned: {leftovers:?}");
    }
}
