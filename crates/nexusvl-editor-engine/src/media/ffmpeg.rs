//! ffprobe/ffmpeg resolution and stream probing (E1-T1).
//!
//! Binary lookup delegates to `nexusvl-recorder`'s `find_ffmpeg`/
//! `find_ffprobe` (env override `NEXUSVL_FFMPEG`, PATH, dev fallback) so
//! engine and recorder share one resolution story; explicit request paths
//! still win.

use crate::error::{EngineError, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// ffmpeg/ffprobe pair resolved for one export run.
#[derive(Debug, Clone)]
pub struct Tools {
    pub ffmpeg: PathBuf,
    pub ffprobe: Option<PathBuf>,
}

impl Tools {
    /// `ffmpeg_path`/`ffprobe_path` request overrides first, then the shared
    /// recorder lookup. ffprobe is optional — exports degrade to
    /// existence-only checks when it's absent.
    pub fn resolve(ffmpeg_path: Option<&Path>, ffprobe_path: Option<&Path>) -> Result<Tools> {
        let ffmpeg = match ffmpeg_path {
            Some(p) if p.is_file() => p.to_path_buf(),
            Some(p) => return Err(EngineError::Media(format!("ffmpeg not found: {}", p.display()))),
            None => nexusvl_recorder::find_ffmpeg()
                .ok_or_else(|| EngineError::Media("ffmpeg not found (set NEXUSVL_FFMPEG or PATH)".into()))?,
        };
        let ffprobe = ffprobe_path
            .map(Path::to_path_buf)
            .filter(|p| p.is_file())
            .or_else(|| nexusvl_recorder::encoder::find_ffprobe());
        Ok(Tools { ffmpeg, ffprobe })
    }
}

/// What we need to know about a media file for layout/timeline decisions.
#[derive(Debug, Clone, Default)]
pub struct MediaInfo {
    pub duration_ms: i64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub has_video: bool,
    pub has_audio: bool,
}

#[derive(Deserialize)]
struct FfprobeOut {
    #[serde(default)]
    streams: Vec<Stream>,
    #[serde(default)]
    format: Option<Format>,
}

#[derive(Deserialize)]
struct Stream {
    #[serde(rename = "codec_type")]
    codec_type: String,
    #[serde(default)]
    width: Option<u32>,
    #[serde(default)]
    height: Option<u32>,
    #[serde(default, rename = "avg_frame_rate")]
    avg_frame_rate: Option<String>,
}

#[derive(Deserialize)]
struct Format {
    #[serde(default)]
    duration: Option<String>,
}

/// Probe `path` with ffprobe. Errors when the file can't be probed at all;
/// a successful probe of a non-media file yields `has_video=false`.
pub fn probe(ffprobe: &Path, path: &Path) -> Result<MediaInfo> {
    let mut cmd = Command::new(ffprobe);
    cmd.args([
        "-v", "error",
        "-print_format", "json",
        "-show_format",
        "-show_streams",
        &path.display().to_string(),
    ]);
    crate::no_window(&mut cmd);
    let out = cmd
        .output()
        .map_err(|e| EngineError::Media(format!("ffprobe spawn failed: {e}")))?;
    if !out.status.success() {
        return Err(EngineError::Media(format!(
            "ffprobe {} failed: {}",
            path.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    let parsed: FfprobeOut = serde_json::from_slice(&out.stdout)
        .map_err(|e| EngineError::Media(format!("ffprobe json parse: {e}")))?;
    let mut info = MediaInfo::default();
    for s in &parsed.streams {
        match s.codec_type.as_str() {
            "video" if !info.has_video => {
                info.has_video = true;
                info.width = s.width.unwrap_or(0);
                info.height = s.height.unwrap_or(0);
                info.fps = parse_rate(s.avg_frame_rate.as_deref());
            }
            "audio" => info.has_audio = true,
            _ => {}
        }
    }
    if let Some(f) = parsed.format.and_then(|f| f.duration) {
        info.duration_ms = (f.parse::<f64>().unwrap_or(0.0) * 1000.0) as i64;
    }
    Ok(info)
}

fn parse_rate(s: Option<&str>) -> f64 {
    let Some(s) = s else { return 0.0 };
    let mut it = s.split('/');
    let num: f64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0.0);
    let den: f64 = it.next().and_then(|v| v.parse().ok()).unwrap_or(1.0);
    if den == 0.0 { 0.0 } else { num / den }
}

/// Run ffmpeg with `args` (already argv-complete), bounded by `timeout`.
/// Returns (status-success, stderr tail) — callers turn failure into
/// [`EngineError::Export`] with the tail attached.
pub fn run_ffmpeg(ffmpeg: &Path, args: &[String], timeout: Duration) -> Result<()> {
    let mut cmd = Command::new(ffmpeg);
    crate::no_window(&mut cmd);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| EngineError::Export(format!("ffmpeg spawn: {e}")))?;
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(st)) => {
                let mut stderr = String::new();
                if let Some(mut e) = child.stderr.take() {
                    use std::io::Read;
                    let _ = e.read_to_string(&mut stderr);
                }
                if std::env::var_os("NEXUSVL_DEBUG_FFMPEG_STDERR").is_some() {
                    eprintln!("=== ffmpeg stderr ===\n{stderr}\n=== argv ===\n{}", args.join(" "));
                }
                if st.success() {
                    return Ok(());
                }
                let tail: String = stderr.lines().rev().take(8).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n");
                return Err(EngineError::Export(format!(
                    "ffmpeg exited {st}: {}",
                    if tail.is_empty() { stderr.trim().to_string() } else { tail }
                )));
            }
            Ok(None) => {
                if std::time::Instant::now() > deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(EngineError::Export(format!(
                        "ffmpeg timed out after {}s",
                        timeout.as_secs()
                    )));
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(e) => return Err(EngineError::Export(format!("ffmpeg wait: {e}"))),
        }
    }
}

/// Run ffmpeg with a piped stdin feeder (E2 cursor overlay: rawvideo frames
/// → qtrle intermediate). `feed` runs on a writer thread and pushes bytes
/// until it returns or the pipe breaks; the main loop enforces `timeout`
/// and `cancel` exactly like [`run_ffmpeg_progress`].
pub fn run_ffmpeg_feed(
    ffmpeg: &Path,
    args: &[String],
    mut feed: impl FnMut(&mut std::process::ChildStdin) -> std::io::Result<()> + Send,
    timeout: Duration,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<()> {
    use std::io::BufReader;
    use std::sync::atomic::Ordering;
    use std::sync::{Arc, Mutex};

    let mut cmd = Command::new(ffmpeg);
    crate::no_window(&mut cmd);
    cmd.args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| EngineError::Export(format!("ffmpeg spawn: {e}")))?;

    let stderr_tail = Arc::new(Mutex::new(String::new()));
    if let Some(stderr) = child.stderr.take() {
        let tail = stderr_tail.clone();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stderr);
            let mut line = String::new();
            loop {
                line.clear();
                match std::io::BufRead::read_line(&mut reader, &mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let mut g = tail.lock().unwrap_or_else(|e| e.into_inner());
                        g.push_str(&line);
                        if g.len() > 64 * 1024 {
                            let cut = g.len() - 64 * 1024;
                            g.drain(..cut);
                        }
                    }
                }
            }
        });
    }

    // Writer thread (scoped — `feed` may borrow caller data like the
    // raster spec): owns stdin, feeds frames until done/EPIPE.
    let mut stdin = child.stdin.take().expect("stdin piped");
    let deadline = std::time::Instant::now() + timeout;

    std::thread::scope(|scope| {
        let writer = scope.spawn(move || feed(&mut stdin));

        let status = loop {
            if let Some(c) = cancel {
                if c.load(Ordering::Relaxed) {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = writer.join();
                    return Err(EngineError::Cancelled);
                }
            }
            match child.try_wait() {
                Ok(Some(st)) => break st,
                Ok(None) => {
                    if std::time::Instant::now() > deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        let _ = writer.join();
                        return Err(EngineError::Export(format!(
                            "ffmpeg timed out after {}s",
                            timeout.as_secs()
                        )));
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(e) => {
                    let _ = writer.join();
                    return Err(EngineError::Export(format!("ffmpeg wait: {e}")));
                }
            }
        };
        let feed_res = writer
            .join()
            .map_err(|_| EngineError::Export("ffmpeg feed thread panicked".into()))?;
        let tail = stderr_tail.lock().map(|t| t.clone()).unwrap_or_default();
        let trimmed: String = tail
            .lines()
            .rev()
            .take(8)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join("\n");
        if !status.success() {
            return Err(EngineError::Export(format!(
                "ffmpeg exited {status}: {}",
                if trimmed.is_empty() { tail.trim().to_string() } else { trimmed }
            )));
        }
        feed_res.map_err(|e| EngineError::Export(format!("stdin feed: {e}")))
    })
}

/// Progress callback payload for [`run_ffmpeg_progress`].
#[derive(Debug, Clone, Copy)]
pub struct FfmpegProgress {
    /// Output position in microseconds (ffmpeg `-progress` clock).
    pub out_time_us: i64,
    /// 0..=100, clamped; `f64::NAN`-free by construction.
    pub percent: f64,
}

/// Run ffmpeg with `-progress pipe:1` already in `args`, reporting
/// `out_time` progress and honoring `cancel` (E5 §4.2).
///
/// stdout carries the progress stream, stderr is drained on a thread into
/// a bounded tail (prevents the pipe-buffer deadlock `run_ffmpeg` has on
/// very chatty encodes). `total_ms` = expected output duration for percent.
pub fn run_ffmpeg_progress(
    ffmpeg: &Path,
    args: &[String],
    timeout: Duration,
    total_ms: i64,
    cancel: Option<&std::sync::atomic::AtomicBool>,
    on_progress: &mut dyn FnMut(FfmpegProgress),
) -> Result<()> {
    use std::io::{BufRead, BufReader};
    use std::sync::atomic::{AtomicI64, Ordering};
    use std::sync::{Arc, Mutex};

    let mut cmd = Command::new(ffmpeg);
    crate::no_window(&mut cmd);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| EngineError::Export(format!("ffmpeg spawn: {e}")))?;

    let out_us = Arc::new(AtomicI64::new(0));
    let stderr_tail = Arc::new(Mutex::new(String::new()));

    // stdout drain: parse `out_time_ms=`/`out_time_us=` progress blocks.
    if let Some(stdout) = child.stdout.take() {
        let us = out_us.clone();
        std::thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines().map_while(|l| l.ok()) {
                // ffmpeg emits `out_time_ms` (actually µs) and `out_time_us`;
                // both are microseconds — take whichever is present.
                let val = line
                    .strip_prefix("out_time_ms=")
                    .or_else(|| line.strip_prefix("out_time_us="))
                    .and_then(|v| v.trim().parse::<i64>().ok());
                if let Some(v) = val {
                    us.store(v, Ordering::Relaxed);
                }
            }
        });
    }
    // stderr drain: keep only the tail (bounded memory on long encodes).
    if let Some(stderr) = child.stderr.take() {
        let tail = stderr_tail.clone();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stderr);
            let mut line = String::new();
            loop {
                line.clear();
                match std::io::BufRead::read_line(&mut reader, &mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let mut g = tail.lock().unwrap_or_else(|e| e.into_inner());
                        g.push_str(&line);
                        if g.len() > 64 * 1024 {
                            let cut = g.len() - 64 * 1024;
                            g.drain(..cut);
                        }
                    }
                }
            }
        });
    }

    let deadline = std::time::Instant::now() + timeout;
    let mut last_emit = std::time::Instant::now() - Duration::from_secs(1);
    let mut last_pct = -1.0f64;
    loop {
        match child.try_wait() {
            Ok(Some(st)) => {
                if let Some(c) = cancel {
                    if c.load(Ordering::Relaxed) {
                        return Err(EngineError::Cancelled);
                    }
                }
                let tail = stderr_tail.lock().map(|t| t.clone()).unwrap_or_default();
                let trimmed: String = tail
                    .lines()
                    .rev()
                    .take(8)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect::<Vec<_>>()
                    .join("\n");
                if st.success() {
                    if std::env::var_os("NEXUSVL_DEBUG_FFMPEG_STDERR").is_some() {
                        eprintln!("=== ffmpeg argv ===\n{}", args.join(" "));
                    }
                    on_progress(FfmpegProgress { out_time_us: out_us.load(Ordering::Relaxed), percent: 100.0 });
                    return Ok(());
                }
                return Err(EngineError::Export(format!(
                    "ffmpeg exited {st}: {}",
                    if trimmed.is_empty() { tail.trim().to_string() } else { trimmed }
                )));
            }
            Ok(None) => {
                if let Some(c) = cancel {
                    if c.load(Ordering::Relaxed) {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(EngineError::Cancelled);
                    }
                }
                if std::time::Instant::now() > deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(EngineError::Export(format!(
                        "ffmpeg timed out after {}s",
                        timeout.as_secs()
                    )));
                }
                // Emit throttled progress (≥500ms between callbacks, §4.2).
                let us = out_us.load(Ordering::Relaxed);
                let pct = ((us as f64 / 1_000_000.0) / (total_ms.max(1) as f64 / 1000.0) * 100.0)
                    .clamp(0.0, 100.0);
                if last_emit.elapsed() >= Duration::from_millis(500) && pct != last_pct {
                    last_emit = std::time::Instant::now();
                    last_pct = pct;
                    on_progress(FfmpegProgress { out_time_us: us, percent: pct });
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(EngineError::Export(format!("ffmpeg wait: {e}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_rate_handles_ffprobe_formats() {
        assert_eq!(parse_rate(Some("30/1")), 30.0);
        assert_eq!(parse_rate(Some("30000/1001")), 30000.0 / 1001.0);
        assert_eq!(parse_rate(Some("0/0")), 0.0);
        assert_eq!(parse_rate(None), 0.0);
    }

    #[test]
    fn tools_resolve_requires_ffmpeg() {
        // Without ffmpeg on PATH this errors; on dev machines it resolves.
        // Either way it must not panic.
        let _ = Tools::resolve(None, None);
    }
}
