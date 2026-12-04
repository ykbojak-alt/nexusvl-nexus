//! Scene-cut detection for timeline markers (W-070.20).
//!
//! [`scene_cuts`] runs ffmpeg's `select='gt(scene,T)'` + `showinfo` over the
//! whole file and collects the `pts_time` of every frame whose scene score
//! exceeds `threshold` (0..1, typical 0.3–0.5). The decode is real-time-ish
//! (no encode) but still O(duration) — bounded by [`DECODE_TIMEOUT`].
//!
//! Output is source-media timestamps (ms); callers map them onto the
//! timeline themselves (a clip may start mid-file).

use crate::error::{EngineError, Result};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Upper bound for a full decode pass — scenes are best-effort UI data.
const DECODE_TIMEOUT: Duration = Duration::from_secs(300);
/// Cuts closer than this to the file start are dropped (fade-ins score high).
const MIN_START_MS: i64 = 500;

/// Timestamps (ms, source media) where the scene score exceeds `threshold`.
/// `ffmpeg` is the resolved binary. Empty vec = no detectable cuts.
pub fn scene_cuts(ffmpeg: &Path, path: &Path, threshold: f64) -> Result<Vec<i64>> {
    let t = threshold.clamp(0.05, 0.99);
    let filter = format!("select='gt(scene,{t})',showinfo");
    let mut cmd = Command::new(ffmpeg);
    crate::no_window(&mut cmd);
    cmd.args(["-v", "info", "-i"])
        .arg(path)
        .args(["-an", "-vf", &filter, "-f", "null", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| EngineError::Media(format!("ffmpeg spawn failed: {e}")))?;
    let deadline = Instant::now() + DECODE_TIMEOUT;

    // showinfo writes one `pts_time:12.345` line per selected frame on stderr.
    let mut stderr = String::new();
    {
        let mut er = child.stderr.take().expect("piped stderr");
        let mut buf = vec![0u8; 1 << 16];
        loop {
            if Instant::now() > deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(EngineError::Media(format!(
                    "scene detection timed out after {}s",
                    DECODE_TIMEOUT.as_secs()
                )));
            }
            match er.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => stderr.push_str(&String::from_utf8_lossy(&buf[..n])),
                Err(e) => return Err(EngineError::Media(format!("scene detect read failed: {e}"))),
            }
        }
    }
    let status = child.wait().map_err(|e| EngineError::Media(format!("ffmpeg wait: {e}")))?;
    if !status.success() {
        let tail: Vec<&str> = stderr.lines().rev().take(4).collect();
        return Err(EngineError::Media(format!(
            "scene detection failed: {}",
            tail.into_iter().rev().collect::<Vec<_>>().join(" | ")
        )));
    }

    let mut cuts: Vec<i64> = Vec::new();
    for line in stderr.lines() {
        // showinfo: `... pts_time:12.345 ...` (also `pts:12345` variants).
        let Some((_, rest)) = line.split_once("pts_time:") else { continue };
        let num: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        if let Ok(sec) = num.parse::<f64>() {
            let ms = (sec * 1000.0).round() as i64;
            if ms >= MIN_START_MS {
                cuts.push(ms);
            }
        }
    }
    cuts.sort_unstable();
    cuts.dedup();
    Ok(cuts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pts_time_lines() {
        let log = "[Parsed_showinfo_1 @ 000] n:  42 pts:  123456 pts_time:12.345\n\
                   [Parsed_showinfo_1 @ 000] n:  43 pts:  223456 pts_time:22.345\n";
        let mut got = Vec::new();
        for line in log.lines() {
            if let Some((_, rest)) = line.split_once("pts_time:") {
                let num: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
                got.push((num.parse::<f64>().unwrap() * 1000.0).round() as i64);
            }
        }
        assert_eq!(got, vec![12345, 22345]);
    }
}
