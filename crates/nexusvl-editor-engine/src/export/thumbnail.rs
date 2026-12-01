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
    let out = Command::new(ffmpeg)
        .args(&argv)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .output()
        .map_err(|e| EngineError::Media(format!("thumbnail spawn: {e}")))?;
    if !out.status.success() || !dest.is_file() {
        return Err(EngineError::Media(format!(
            "thumbnail extract failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        )));
    }
    Ok(())
}

/// Run extraction bounded — ffmpeg shouldn't hang on a local file, but a
/// corrupt output could; kill past the deadline via wait-timeout loop is
/// overkill for `-frames:v 1`, a plain spawn+wait is acceptable. Kept as a
/// named constant for future hardening.
#[allow(dead_code)]
const THUMB_TIMEOUT: Duration = Duration::from_secs(60);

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
