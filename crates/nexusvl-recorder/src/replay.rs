//! Replay buffer (W-070.19): a shadow segmented encoder fed the same
//! CFR-paced frames as the main recording. Rolling fMP4 segments live in
//! `<work_dir>/replay/` — complete playable files on disk at all times, so
//! a crash loses at most the in-progress segment and "Save replay"
//! finalizes the tail without touching the main recording.
//!
//! Segment args verified against ffmpeg: `-f segment` +
//! `-segment_format_options movflags=+frag_keyframe+empty_moov+default_base_moof`
//! yields per-segment fragmented MP4; `-g`/`-force_key_frames` pin cuts to
//! `segment_time` (default GOP would drift them to ~8 s).

use crate::backend::RawFrame;
use crate::encoder::{self, AudioLane, VideoEncoder};
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::process::{Child, ChildStdin, Command};
use tokio::time::timeout;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Stop budget for the shadow encoder (same as the main one).
const STOP_TIMEOUT: Duration = Duration::from_secs(15);

/// Rolling segment writer: rawvideo → h264 → `seg_%05d.mp4` fMP4 files.
pub struct ReplayEncoder {
    child: Child,
    stdin: ChildStdin,
    /// Segment directory (`<work>/replay`).
    pub dir: PathBuf,
    pub segment_time: Duration,
    pub frames_written: u64,
    width: u32,
    height: u32,
}

impl ReplayEncoder {
    /// Spawn the shadow encoder. `encoder` is the probe result already used
    /// for the main recording — same codec args keep replay quality parity.
    pub async fn start(
        ffmpeg: &Path,
        dir: &Path,
        width: u32,
        height: u32,
        fps: u32,
        encoder: &VideoEncoder,
        window: Duration,
    ) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let segment_time = segment_time_for(window);
        let seg_f = segment_time.as_secs_f64();
        let gop = ((seg_f * fps.max(1) as f64).round() as u32).max(1);
        let size = format!("{width}x{height}");
        let rate = fps.max(1).to_string();
        let seg_t = format!("{seg_f:.3}");
        let pattern = dir.join("seg_%05d.mp4");
        let mut args: Vec<String> = [
            "-hide_banner", "-loglevel", "error", "-y",
            "-f", "rawvideo", "-pix_fmt", "bgra",
            "-video_size", &size, "-framerate", &rate, "-i", "pipe:0",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        args.extend(encoder.args.iter().cloned());
        args.extend(
            [
                "-pix_fmt".into(), "yuv420p".into(), "-r".into(), rate,
                "-g".into(), gop.to_string(),
                "-force_key_frames".into(),
                format!("expr:gte(t,n_forced*{seg_t})"),
                "-f".into(), "segment".into(),
                "-segment_time".into(), seg_t,
                "-reset_timestamps".into(), "1".into(),
                "-segment_format_options".into(),
                "movflags=+frag_keyframe+empty_moov+default_base_moof".into(),
            ]
        );
        let mut cmd = Command::new(ffmpeg);
        cmd.args(&args).arg(&pattern)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        crate::no_window_tokio(&mut cmd);
        let mut child = cmd
            .spawn()
            .with_context(|| format!("replay ffmpeg spawn failed: {}", ffmpeg.display()))?;
        let stdin = child.stdin.take().ok_or_else(|| anyhow::anyhow!("replay ffmpeg stdin unavailable"))?;
        if let Some(err) = child.stderr.take() {
            tokio::spawn(async move {
                let mut buf = tokio::io::BufReader::new(err);
                let mut line = String::new();
                loop {
                    line.clear();
                    match tokio::io::AsyncBufReadExt::read_line(&mut buf, &mut line).await {
                        Ok(0) | Err(_) => break,
                        Ok(_) => tracing::debug!("replay ffmpeg: {}", line.trim_end()),
                    }
                }
            });
        }
        Ok(ReplayEncoder {
            child, stdin, dir: dir.to_path_buf(),
            segment_time, frames_written: 0, width, height,
        })
    }

    /// Same frame contract as [`encoder::FfmpegRecorder::write_frame`].
    /// Errors are the caller's cue to disable the replay feed — the main
    /// recording must never notice.
    pub async fn write_frame(&mut self, frame: &RawFrame) -> Result<()> {
        encoder::write_bgra_frame(&mut self.stdin, self.width, self.height, frame).await?;
        self.frames_written += 1;
        Ok(())
    }

    /// Completed + in-progress segment files, oldest → newest.
    pub fn segments(&self) -> Vec<PathBuf> {
        list_segments(&self.dir)
    }

    /// EOF the video stream and reap ffmpeg. Best-effort: the segment
    /// files remain usable even if the child misbehaves.
    pub async fn finish(mut self) {
        drop(self.stdin);
        let _ = timeout(STOP_TIMEOUT, self.child.wait()).await;
    }
}

/// Segment granularity: enough cuts for a tight tail, few enough files for
/// a 5-minute window (~30 files max).
fn segment_time_for(window: Duration) -> Duration {
    let w = window.as_secs_f64().max(1.0);
    Duration::from_secs_f64((w / 12.0).clamp(2.0, 10.0))
}

/// State shared between the pipeline (pump/reaper) and `NativeSession`
/// (save-replay command). Cheap to clone.
#[derive(Clone)]
pub struct ReplayState {
    /// `<work_dir>/replay` — segment dir.
    pub dir: PathBuf,
    pub ffmpeg: PathBuf,
    /// Configured buffer window.
    pub window: Duration,
    /// Set once by the video pump: timestamp of the first encoded frame
    /// (lane-time origin for audio window math).
    pub first_frame_ts: std::sync::Arc<std::sync::Mutex<Option<Duration>>>,
    /// Frames actually written to the main encoder (live count).
    pub encoded_frames: std::sync::Arc<std::sync::atomic::AtomicU64>,
    /// Audio lanes discovered so far (filled by audio pumps at tap create).
    pub audio_lanes: std::sync::Arc<std::sync::Mutex<Vec<AudioLane>>>,
    /// Cleared when the shadow encoder dies — save then reports "no buffer".
    pub alive: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// `seg_*.mp4` files in `dir`, oldest → newest.
fn list_segments(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .map(|n| {
                            let n = n.to_string_lossy();
                            n.starts_with("seg_") && n.ends_with(".mp4")
                        })
                        .unwrap_or(false)
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// Spawn the rolling reaper: keeps only the newest segments that fit the
/// window (+1 segment of slack for the in-progress tail).
pub fn spawn_reaper(state: ReplayState) {
    let window = state.window;
    let dir = state.dir.clone();
    let alive = state.alive.clone();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(2));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            if !alive.load(std::sync::atomic::Ordering::Relaxed) {
                return;
            }
            let seg_time = segment_time_for(window);
            let keep = (window.as_secs_f64() / seg_time.as_secs_f64()).ceil() as usize + 2;
            let segs = list_segments(&dir);
            for old in segs.iter().take(segs.len().saturating_sub(keep)) {
                let _ = std::fs::remove_file(old);
            }
        }
    });
}

/// Everything `save_replay` needs, detached from the live session.
pub struct ReplaySavePlan {
    pub segments: Vec<PathBuf>,
    /// Estimated covered duration (segment count × segment_time, clamped
    /// to the encoded span and the window).
    pub coverage: Duration,
    pub window: Duration,
}

/// Pick the segment set for a save: window-clamped tail, in-progress
/// segment included (concat retries without it on failure).
pub fn save_plan(state: &ReplayState, fps: u32) -> Result<ReplaySavePlan> {
    let seg_time = segment_time_for(state.window);
    let all = list_segments(&state.dir);
    if all.is_empty() {
        bail!("replay buffer has no segments yet");
    }
    let span = Duration::from_secs_f64(
        state.encoded_frames.load(std::sync::atomic::Ordering::Relaxed) as f64 / fps.max(1) as f64,
    );
    let window = state.window.min(span);
    let keep = (window.as_secs_f64() / seg_time.as_secs_f64()).ceil() as usize + 2;
    let segs = if all.len() > keep { all[all.len() - keep..].to_vec() } else { all };
    let coverage = (segs.len() as f64 * seg_time.as_secs_f64())
        .min(window.as_secs_f64())
        .max(0.5)
        .min(span.as_secs_f64().max(0.5));
    Ok(ReplaySavePlan {
        segments: segs,
        coverage: Duration::from_secs_f64(coverage),
        window,
    })
}

/// Concat `segments` stream-copy into `out` (regular MP4). `list_path` is a
/// scratch file the caller owns.
async fn concat_segments(ffmpeg: &Path, segments: &[PathBuf], list_path: &Path, out: &Path) -> Result<()> {
    let mut list = String::new();
    for s in segments {
        // concat demuxer wants forward slashes even on Windows.
        list.push_str(&format!("file '{}'\n", s.display().to_string().replace('\\', "/")));
    }
    std::fs::write(list_path, list)?;
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-y",
              "-f", "concat", "-safe", "0", "-i"])
        .arg(list_path)
        .args(["-c", "copy", "-movflags", "+faststart"])
        .arg(out);
    crate::no_window_tokio(&mut cmd);
    let st = cmd.status().await.context("replay concat spawn failed")?;
    if !st.success() || !out.is_file() {
        bail!("replay concat failed ({st})");
    }
    Ok(())
}

/// Best-effort container duration via ffprobe (seconds); `None` on any
/// failure — callers fall back to estimates.
async fn probe_duration(ffprobe: &Path, file: &Path) -> Option<f64> {
    let mut cmd = Command::new(ffprobe);
    cmd.args(["-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0"])
        .arg(file);
    crate::no_window_tokio(&mut cmd);
    let out = cmd.output().await.ok()?;
    let s = String::from_utf8(out.stdout).ok()?;
    s.trim().parse::<f64>().ok().filter(|d| *d > 0.0)
}

/// ffprobe sibling of the ffmpeg binary (same resolution as encoder::find_ffprobe).
fn ffprobe_for(ffmpeg: &Path) -> Option<PathBuf> {
    let sib = ffmpeg.with_file_name(if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" });
    if sib.is_file() { return Some(sib); }
    encoder::find_ffprobe()
}

/// Trim a live PCM lane into `dst` covering `[skip, skip+target)` — the
/// live sidecar is copied first (never trimmed in place: the main
/// recording still needs it whole).
fn trim_lane_copy(src: &Path, dst: &Path, sample_rate: u32, channels: u16, skip: Duration, target: Duration) -> Result<()> {
    if !src.is_file() {
        bail!("audio lane missing: {}", src.display());
    }
    std::fs::copy(src, dst)?;
    encoder::fit_pcm_to(dst, sample_rate, channels, skip, target)
}

/// Full save flow: concat → optional audio mux → returns the playable MP4.
/// `state` carries segments/lanes/timing; `out_dir` receives scratch +
/// the final file (caller wraps it into a project afterwards).
pub async fn finalize_replay(
    ffmpeg: &Path,
    state: &ReplayState,
    plan: &ReplaySavePlan,
    include_audio: bool,
    fps: u32,
    out_dir: &Path,
) -> Result<PathBuf> {
    std::fs::create_dir_all(out_dir)?;
    // F-4: unique scratch per call — two saves in one process (or a stale
    // dir from a crashed run) must not share list.txt/joined.mp4.
    static SCRATCH_SEQ: AtomicU64 = AtomicU64::new(0);
    let scratch = out_dir.join(format!(
        "replay-scratch-{}-{}-{}",
        std::process::id(),
        now_ms(),
        SCRATCH_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&scratch)?;
    let list = scratch.join("list.txt");
    let joined = scratch.join("joined.mp4");

    // Try with the in-progress tail first; a torn last fragment fails the
    // concat demuxer, in which case drop it and retry (≤ segment_time loss).
    let mut segs = plan.segments.clone();
    let mut last_err = None;
    for _ in 0..2 {
        match concat_segments(ffmpeg, &segs, &list, &joined).await {
            Ok(()) => {
                last_err = None;
                break;
            }
            Err(e) => {
                last_err = Some(e);
                if segs.len() > 1 {
                    segs.pop();
                } else {
                    break;
                }
            }
        }
    }
    if let Some(e) = last_err {
        let _ = std::fs::remove_dir_all(&scratch);
        return Err(e.context("replay concat"));
    }

    // Real joined duration beats the segment-count estimate: the tail
    // segment is usually partial, and the audio window must match the
    // actual video span or A/V drifts by up to a segment.
    let joined_dur = match ffprobe_for(ffmpeg) {
        Some(p) => probe_duration(&p, &joined).await,
        None => None,
    };

    if !include_audio {
        // Concat output is already a regular MP4 (+faststart) — move it out.
        let dst = out_dir.join(format!("replay-{}.mp4", now_ms()));
        std::fs::rename(&joined, &dst).or_else(|_| std::fs::copy(&joined, &dst).map(|_| ()))?;
        let _ = std::fs::remove_dir_all(&scratch);
        return Ok(dst);
    }

    // Audio: copy live lanes to scratch, trim to the replay window, mux.
    let lanes_meta = state.audio_lanes.lock().map(|l| l.clone()).unwrap_or_default();
    if lanes_meta.is_empty() {
        // No audio captured — degrade to video-only rather than fail.
        let dst = out_dir.join(format!("replay-{}.mp4", now_ms()));
        std::fs::rename(&joined, &dst).or_else(|_| std::fs::copy(&joined, &dst).map(|_| ()))?;
        let _ = std::fs::remove_dir_all(&scratch);
        return Ok(dst);
    }
    let span = Duration::from_secs_f64(
        state.encoded_frames.load(std::sync::atomic::Ordering::Relaxed) as f64 / fps.max(1) as f64,
    );
    // Actual muxed length when known — fall back to the plan estimate.
    let coverage = joined_dur
        .map(Duration::from_secs_f64)
        .unwrap_or(plan.coverage);
    let start_video = span.saturating_sub(coverage);
    let first_ts = state
        .first_frame_ts
        .lock()
        .ok()
        .and_then(|g| *g)
        .unwrap_or_default();
    let skip = first_ts + start_video;
    let mut lanes = Vec::new();
    for (i, meta) in lanes_meta.iter().enumerate() {
        let dst = scratch.join(format!("lane{i}.pcm"));
        trim_lane_copy(&meta.path, &dst, meta.sample_rate, meta.channels, skip, plan.coverage)
            .with_context(|| format!("trim audio lane {}", meta.path.display()))?;
        lanes.push(AudioLane {
            path: dst,
            sample_rate: meta.sample_rate,
            channels: meta.channels,
        });
    }
    // mux_audio writes <video_dir>/final.mp4 — point `video` at joined.mp4
    // so the product lands in scratch, then move it out.
    let out = encoder::mux_audio(ffmpeg, &joined, &lanes, coverage).await?;
    let dst = out_dir.join(format!("replay-{}.mp4", now_ms()));
    std::fs::rename(&out, &dst).or_else(|_| std::fs::copy(&out, &dst).map(|_| ()))?;
    let _ = std::fs::remove_dir_all(&scratch);
    Ok(dst)
}
