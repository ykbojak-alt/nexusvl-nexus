//! Poster/thumbnail extraction (E5 §5.2).
//!
//! Single-frame grab from the *finished* output — no re-render. Default
//! target is `<output-stem>.jpg` next to the export; `thumbnail.path`
//! overrides. `atMs` is on the output timeline; out-of-range clamps to the
//! last decodable frame via `-sseof` fallback is NOT attempted — ffmpeg
//! simply yields no frame and we report failure (caller warns).

use crate::error::{EngineError, Result};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// Where the poster lands for `output` + optional configured path.
pub fn default_path(output: &Path) -> PathBuf {
    output.with_extension("jpg")
}

/// Bounded wait for the thumbnail ffmpeg — a corrupt output could hang a
/// plain `wait()`; kill the child past the deadline (D8).
const THUMB_TIMEOUT: Duration = Duration::from_secs(60);

/// Extract one frame at `at_ms` (output timeline) from `input` into
/// `dest`. Format is inferred from the extension (jpg/png/webp).
pub fn extract(ffmpeg: &Path, input: &Path, at_ms: i64, dest: &Path) -> Result<()> {
    let at = format!("{:.3}", at_ms.max(0) as f64 / 1000.0);
    let is_jpg = dest.extension().and_then(|e| e.to_str()) == Some("jpg");
    let mut argv: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(), "error".into(),
        "-ss".into(), at,
        "-i".into(), input.display().to_string(),
        "-frames:v".into(), "1".into(),
        "-y".into(),
    ];
    if is_jpg {
        argv.extend(["-c:v".into(), "mjpeg".into()]);
    }
    argv.push(dest.display().to_string());
    let mut cmd = Command::new(ffmpeg);
    cmd.args(&argv)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped());
    crate::no_window(&mut cmd);
    let mut child = cmd
        .spawn()
        .map_err(|e| EngineError::Media(format!("thumbnail spawn: {e}")))?;
    let deadline = std::time::Instant::now() + THUMB_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(EngineError::Media(format!(
                        "thumbnail extract timed out after {}s",
                        THUMB_TIMEOUT.as_secs()
                    )));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(EngineError::Media(format!("thumbnail wait: {e}"))),
        }
    };
    let stderr = child
        .stderr
        .take()
        .map(|mut e| {
            use std::io::Read;
            let mut s = String::new();
            let _ = e.read_to_string(&mut s);
            s
        })
        .unwrap_or_default();
    if !status.success() || !dest.is_file() {
        return Err(EngineError::Media(format!(
            "thumbnail extract failed: {}",
            stderr.trim()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_path_replaces_extension() {
        assert_eq!(
            default_path(Path::new("/tmp/out.mp4")),
            PathBuf::from("/tmp/out.jpg")
        );
        assert_eq!(
            default_path(Path::new("clip")),
            PathBuf::from("clip.jpg")
        );
    }
}
