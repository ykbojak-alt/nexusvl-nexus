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
    let out = Command::new(ffprobe)
        .args([
            "-v", "error",
            "-print_format", "json",
            "-show_format",
            "-show_streams",
            &path.display().to_string(),
        ])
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
