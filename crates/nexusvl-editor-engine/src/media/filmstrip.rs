//! Filmstrip thumbnail extraction for the timeline UI (E5-FILMSTRIP).
//!
//! [`thumbnails`] renders `count` evenly-spaced JPEG frames across
//! `[src_in_ms, src_out_ms)` of a media file into `out_dir` as
//! `t01.jpg…tNN.jpg`. One ffmpeg invocation per clip: input seek to
//! `src_in`, `-t` bounds the range, `fps=count/duration` resamples to
//! the requested count, `scale` caps width. The caller reads the files
//! and cleans up `out_dir`.
//!
//! Limits (documented, never silent): count clamps to `1..=24`, width
//! to `64..=640`; non-seekable/short media yields fewer files — the
//! caller reports what it got.

use crate::error::{EngineError, Result};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const MAX_COUNT: usize = 24;
const MIN_WIDTH: u32 = 64;
const MAX_WIDTH: u32 = 640;
const TIMEOUT: Duration = Duration::from_secs(60);

/// Render `count` thumbnails of `path`'s `[src_in_ms, src_out_ms)`
/// range into `out_dir`. Returns the written file paths in order.
/// `ffmpeg` is the resolved binary.
pub fn thumbnails(
    ffmpeg: &Path,
    path: &Path,
    src_in_ms: i64,
    src_out_ms: i64,
    count: usize,
    width: u32,
    out_dir: &Path,
) -> Result<Vec<PathBuf>> {
    let count = count.clamp(1, MAX_COUNT);
    let width = width.clamp(MIN_WIDTH, MAX_WIDTH);
    let span_ms = src_out_ms.saturating_sub(src_in_ms).max(1);
    let span_s = span_ms as f64 / 1000.0;
    let fps = count as f64 / span_s;
    std::fs::create_dir_all(out_dir)
        .map_err(|e| EngineError::Media(format!("filmstrip dir: {e}")))?;

    let pattern = out_dir.join("t%02d.jpg");
    let args: Vec<String> = vec![
        "-v".into(),
        "error".into(),
        "-ss".into(),
        format!("{:.3}", src_in_ms as f64 / 1000.0),
        "-i".into(),
        path.display().to_string(),
        "-t".into(),
        format!("{span_s:.3}"),
        "-vf".into(),
        format!("fps={fps:.4}:round=up,scale={width}:-2"),
        "-frames:v".into(),
        count.to_string(),
        "-f".into(),
        "image2".into(),
        pattern.display().to_string(),
    ];
    let mut cmd = Command::new(ffmpeg);
    crate::no_window(&mut cmd);
    cmd.args(&args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| EngineError::Media(format!("ffmpeg spawn failed: {e}")))?;
    let deadline = std::time::Instant::now() + TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(st)) => {
                if !st.success() {
                    let mut stderr = String::new();
                    use std::io::Read;
                    if let Some(mut e) = child.stderr.take() {
                        let _ = e.read_to_string(&mut stderr);
                    }
                    let tail: Vec<&str> = stderr.lines().rev().take(4).collect();
                    return Err(EngineError::Media(format!(
                        "filmstrip failed: {}",
                        tail.into_iter().rev().collect::<Vec<_>>().join(" | ")
                    )));
                }
                break;
            }
            Ok(None) => {
                if std::time::Instant::now() > deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(EngineError::Media(format!(
                        "filmstrip timed out after {}s",
                        TIMEOUT.as_secs()
                    )));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(EngineError::Media(format!("ffmpeg wait: {e}"))),
        }
    }

    // Collect produced files in order; tolerate fewer than `count`
    // (very short/odd media) — report what exists.
    let mut out = Vec::new();
    for i in 1..=count {
        let p = out_dir.join(format!("t{i:02}.jpg"));
        if p.is_file() {
            out.push(p);
        }
    }
    if out.is_empty() {
        return Err(EngineError::Media("filmstrip produced no frames".into()));
    }
    Ok(out)
}
