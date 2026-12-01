// Portions derived from Capptivo v1.0.4 (MIT), Copyright its authors.
// https://github.com/SECHAK-AG/capptivo — see THIRD_PARTY_NOTICES.md.
// camera.rs in NexusVL (AGPL-3.0-or-later).

//! Camera track ingest + normalization (W-REC-R3-CAMERA-BACKEND,
//! ARCH-wrecr3design §1.4).
//!
//! Camera capture arrives as a raw artifact (`camera.webm` from a
//! MediaRecorder-style bubble, `camera.mp4`, …). The canonical artifact is
//! always `camera.mp4`: faststart H.264 + AAC in an MP4 container — the
//! Capptivo `project/camera_track.rs` pattern, because live-muxed WebM has
//! no duration/cues and breaks preview/editor decode paths.
//!
//! [`ingest_camera`] is the whole contract: find (or take) the source,
//! guard against empty MediaRecorder stubs, transcode when needed, leave
//! the original file untouched. Manifest/meta updates live in
//! [`crate::project::ProjectStore::attach_camera`].

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use tokio::process::Command;

/// ffmpeg/ffprobe locations for camera normalization. ffprobe is optional —
/// without it the usability guard falls back to file size and the transcode
/// itself is the real validation.
pub struct CameraTools {
    pub ffmpeg: PathBuf,
    pub ffprobe: Option<PathBuf>,
}

/// What [`ingest_camera`] produced.
#[derive(Debug, Clone)]
pub struct CameraIngest {
    /// Canonical track inside the project/recording dir (`camera.mp4`).
    pub camera_path: PathBuf,
    /// File name of the source that was normalized (kept in place).
    pub source_name: String,
    /// `true` when ffmpeg actually transcoded (vs. source was already
    /// canonical H.264/MP4 and just got placed at `camera.mp4`).
    pub transcoded: bool,
    /// ms from screen timeline t=0 to camera first sample, when known.
    pub offset_ms: Option<i64>,
}

/// Source candidates scanned inside a project dir, in preference order:
/// already-canonical `camera.mp4` first (idempotent re-ingest), then raw
/// captures. Explicit `source` bypasses the scan entirely.
const CAMERA_CANDIDATES: &[&str] = &[
    "camera.mp4",
    "camera.webm",
    "camera.raw.webm",
    "camera.mov",
    "camera.mkv",
    "camera.m4v",
    "camera.avi",
];

/// ffprobe view of a camera candidate.
#[derive(Debug, Clone, Default)]
pub struct CameraProbe {
    pub duration_s: f64,
    pub has_video: bool,
    pub video_codec: Option<String>,
    /// Lowercased format/extension hint, e.g. "mov,mp4,m4a,3gp,3g2,mj2".
    pub container: Option<String>,
    /// `format.tags.major_brand` ("isom", "mp42", "qt  " for QuickTime …).
    pub major_brand: Option<String>,
}

impl CameraProbe {
    /// A real capture has a video stream, nonzero duration and a non-trivial
    /// file — guards against the empty-file stub MediaRecorder emits when
    /// the camera bubble armed but never produced frames (Capptivo
    /// `is_usable` pattern).
    pub fn usable(&self, size: u64) -> bool {
        size >= 4096 && self.has_video && self.duration_s > 0.15
    }

    /// Already in the canonical form: H.264 video in a real MP4 container —
    /// QuickTime-branded `.mov` files share the `mov,mp4,…` format_name but
    /// are NOT canonical (CODEX R4 MED-2). faststart itself is enforced by
    /// the `-c copy -movflags +faststart` remux at placement time.
    pub fn is_canonical_mp4(&self) -> bool {
        self.has_video
            && self.video_codec.as_deref() == Some("h264")
            && self
                .container
                .as_deref()
                .map(|c| c.contains("mp4"))
                .unwrap_or(false)
            && !self
                .major_brand
                .as_deref()
                .map(|b| b.trim().eq_ignore_ascii_case("qt"))
                .unwrap_or(false)
    }
}

/// First existing camera candidate inside `dir`, in [`CAMERA_CANDIDATES`]
/// order. Returns `None` when the dir has no camera artifact at all.
pub fn find_camera_source(dir: &Path) -> Option<PathBuf> {
    CAMERA_CANDIDATES
        .iter()
        .map(|n| dir.join(n))
        .find(|p| p.is_file())
}

/// Probe `path` with ffprobe (`-show_format -show_streams` JSON). `None` when
/// ffprobe is missing or the file can't be parsed — callers treat that as
/// "unknown", not "unusable".
pub async fn probe(tools: &CameraTools, path: &Path) -> Option<CameraProbe> {
    let ffprobe = tools.ffprobe.as_ref()?;
    let out = Command::new(ffprobe)
        .args([
            "-v", "error", "-print_format", "json",
            "-show_format", "-show_streams",
        ])
        .arg(path)
        .output()
        .await
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).ok()?;
    let mut probe = CameraProbe::default();
    probe.duration_s = v
        .pointer("/format/duration")
        .and_then(|d| d.as_str())
        .and_then(|s| s.parse::<f64>().ok())
        .or_else(|| {
            v.pointer("/format/duration")
                .and_then(|d| d.as_f64())
        })
        .unwrap_or(0.0);
    probe.container = v
        .pointer("/format/format_name")
        .and_then(|f| f.as_str())
        .map(|s| s.to_ascii_lowercase());
    probe.major_brand = v
        .pointer("/format/tags/major_brand")
        .and_then(|f| f.as_str())
        .map(|s| s.to_string());
    for s in v.get("streams").and_then(|s| s.as_array()).into_iter().flatten() {
        if s.get("codec_type").and_then(|c| c.as_str()) == Some("video") {
            probe.has_video = true;
            if probe.video_codec.is_none() {
                probe.video_codec = s
                    .get("codec_name")
                    .and_then(|c| c.as_str())
                    .map(|c| c.to_ascii_lowercase());
            }
        }
    }
    Some(probe)
}

/// Normalize `source` (explicit path or auto-detected in `dir`) into
/// `dir/camera.mp4` — canonical faststart H.264/AAC MP4.
///
/// - Idempotent: a usable canonical `camera.mp4` already in place returns
///   immediately (`transcoded: false`).
/// - Already-canonical sources (H.264/MP4) are placed at `camera.mp4`
///   without re-encoding.
/// - Everything else (WebM/VP9, MOV, …) is transcoded with libx264 veryfast
///   crf23 → yuv420p, audio → AAC 128k, `+faststart`. The source file is
///   never modified or deleted.
/// - Unusable sources (empty stub, no video stream, ~0 duration) are
///   rejected before any encode work.
pub async fn ingest_camera(
    tools: &CameraTools,
    dir: &Path,
    source: Option<&Path>,
    offset_ms: Option<i64>,
) -> Result<CameraIngest> {
    std::fs::create_dir_all(dir)?;
    let dst = dir.join("camera.mp4");

    // Idempotent fast path: canonical file already there and healthy. With
    // no ffprobe we can't verify — trust the canonical name only when the
    // file is plausibly a real capture (never claim canonical by extension,
    // CODEX R4 MED-1).
    if tools.ffprobe.is_some() {
        if let Some(p) = probe(tools, &dst).await {
            let size = std::fs::metadata(&dst).map(|m| m.len()).unwrap_or(0);
            if p.usable(size) {
                return Ok(CameraIngest {
                    camera_path: dst,
                    source_name: "camera.mp4".into(),
                    transcoded: false,
                    offset_ms,
                });
            }
        }
    } else if std::fs::metadata(&dst).map(|m| m.len()).unwrap_or(0) >= 4096 {
        return Ok(CameraIngest {
            camera_path: dst,
            source_name: "camera.mp4".into(),
            transcoded: false,
            offset_ms,
        });
    }

    // Resolve the source: explicit path wins, else scan candidates.
    let src = match source {
        Some(s) => {
            let s = s.to_path_buf();
            if !s.is_file() {
                bail!("camera source not found: {}", s.display());
            }
            s
        }
        None => find_camera_source(dir)
            .with_context(|| format!("no camera source found in {}", dir.display()))?,
    };
    if src == dst {
        // dst existed but failed the usable() guard above and is the only
        // candidate — nothing better to ingest.
        bail!("camera source is empty or unusable: {}", src.display());
    }

    let size = std::fs::metadata(&src).map(|m| m.len()).unwrap_or(0);
    let p = probe(tools, &src).await;
    let usable = match &p {
        Some(p) => p.usable(size),
        // No ffprobe: size-only guard, the encode is the real check.
        None => size >= 4096,
    };
    if !usable {
        bail!("camera source is empty or unusable: {}", src.display());
    }

    let source_name = src
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "camera".into());

    // Already canonical (probe-verified H.264/MP4) → place at camera.mp4.
    // Without ffprobe we CANNOT verify codec/container — always transcode;
    // the encode itself is the validation (CODEX R4 MED-1).
    let already_canonical = matches!(&p, Some(p) if p.is_canonical_mp4());
    if already_canonical {
        // Remux `-c copy` into faststart MP4 — guarantees the canonical
        // moov-first layout without re-encoding (CODEX R4 MED-2). On remux
        // failure fall through to the full transcode below.
        if remux_faststart(tools, &src, &dst).await.is_ok() {
            return Ok(CameraIngest {
                camera_path: dst,
                source_name,
                transcoded: false,
                offset_ms,
            });
        }
    }

    // Transcode → tmp file in the same dir → atomic rename to camera.mp4.
    transcode_to(tools, &src, &dst).await?;
    Ok(CameraIngest {
        camera_path: dst,
        source_name,
        transcoded: true,
        offset_ms,
    })
}

/// Stream-copy remux into canonical faststart MP4 (no re-encode). Tmp file
/// in the same dir → rename; an existing `dst` is replaced.
async fn remux_faststart(tools: &CameraTools, src: &Path, dst: &Path) -> Result<()> {
    let tmp = dst.with_file_name(format!(
        "camera.mp4.tmp-{}-remux",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&tmp);
    let status = Command::new(&tools.ffmpeg)
        .args([
            "-hide_banner", "-loglevel", "error", "-y",
            "-i",
        ])
        .arg(src)
        .args([
            "-map", "0", "-c", "copy",
            "-movflags", "+faststart",
            "-f", "mp4",
        ])
        .arg(&tmp)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .output()
        .await
        .with_context(|| format!("ffmpeg spawn failed: {}", tools.ffmpeg.display()))?;
    if !status.status.success() || !tmp.is_file() {
        let _ = std::fs::remove_file(&tmp);
        bail!("camera faststart remux failed");
    }
    let _ = std::fs::remove_file(dst);
    std::fs::rename(&tmp, dst)
        .with_context(|| format!("rename {} → {}", tmp.display(), dst.display()))?;
    Ok(())
}

/// Full transcode → canonical faststart H.264/AAC `camera.mp4`.
async fn transcode_to(tools: &CameraTools, src: &Path, dst: &Path) -> Result<()> {
    let tmp = dst.with_file_name(format!("camera.mp4.tmp-{}", std::process::id()));
    let _ = std::fs::remove_file(&tmp);
    let status = Command::new(&tools.ffmpeg)
        .args([
            "-hide_banner", "-loglevel", "error", "-y",
            "-i",
        ])
        .arg(src)
        .args([
            "-map", "0:v:0", "-map", "0:a?",
            "-c:v", "libx264", "-preset", "veryfast", "-crf", "23",
            "-pix_fmt", "yuv420p",
            "-c:a", "aac", "-b:a", "128k",
            "-movflags", "+faststart",
            // tmp name has no .mp4 extension — pin the muxer explicitly.
            "-f", "mp4",
        ])
        .arg(&tmp)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .output()
        .await
        .with_context(|| format!("ffmpeg spawn failed: {}", tools.ffmpeg.display()))?;
    if !status.status.success() || !tmp.is_file() {
        let _ = std::fs::remove_file(&tmp);
        let err = String::from_utf8_lossy(&status.stderr);
        bail!("camera normalize failed: {}", err.trim().lines().last().unwrap_or("ffmpeg error"));
    }
    let _ = std::fs::remove_file(dst);
    std::fs::rename(&tmp, dst)
        .with_context(|| format!("rename {} → {}", tmp.display(), dst.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usable_requires_video_duration_and_size() {
        let mut p = CameraProbe { duration_s: 1.0, has_video: true, ..Default::default() };
        assert!(p.usable(100_000));
        assert!(!p.usable(100)); // stub-sized file
        p.has_video = false;
        assert!(!p.usable(100_000));
        p.has_video = true;
        p.duration_s = 0.0;
        assert!(!p.usable(100_000));
    }

    #[test]
    fn canonical_mp4_detection() {
        let p = CameraProbe {
            duration_s: 1.0,
            has_video: true,
            video_codec: Some("h264".into()),
            container: Some("mov,mp4,m4a,3gp,3g2,mj2".into()),
            major_brand: Some("isom".into()),
        };
        assert!(p.is_canonical_mp4());
        // A `.mov`-style QT container must NOT be trusted as canonical MP4
        // even though ffprobe reports the same format_name family (CODEX R4).
        let mov_branded = CameraProbe {
            container: Some("mov,mp4,m4a,3gp,3g2,mj2".into()),
            major_brand: Some("qt  ".into()),
            ..p.clone()
        };
        assert!(!mov_branded.is_canonical_mp4());
        // "mp4"-only container names without a qt brand stay canonical.
        let strict_mp4 = CameraProbe {
            container: Some("mp4".into()),
            major_brand: None,
            ..p.clone()
        };
        assert!(strict_mp4.is_canonical_mp4());
        let webm = CameraProbe {
            video_codec: Some("vp9".into()),
            container: Some("matroska,webm".into()),
            major_brand: None,
            ..p.clone()
        };
        assert!(!webm.is_canonical_mp4());
    }

    #[test]
    fn find_source_prefers_mp4_then_webm() {
        let dir = tempfile::tempdir().unwrap();
        assert!(find_camera_source(dir.path()).is_none());
        std::fs::write(dir.path().join("camera.webm"), b"x").unwrap();
        assert_eq!(
            find_camera_source(dir.path()).unwrap(),
            dir.path().join("camera.webm")
        );
        std::fs::write(dir.path().join("camera.mp4"), b"x").unwrap();
        assert_eq!(
            find_camera_source(dir.path()).unwrap(),
            dir.path().join("camera.mp4")
        );
    }

    #[test]
    fn ingest_rejects_missing_source() {
        let dir = tempfile::tempdir().unwrap();
        let tools = CameraTools { ffmpeg: PathBuf::from("ffmpeg"), ffprobe: None };
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let err = rt.block_on(ingest_camera(&tools, dir.path(), None, None)).unwrap_err();
        assert!(err.to_string().contains("no camera source"), "{err}");
    }

    /// End-to-end: lavfi-generated WebM → canonical camera.mp4 (h264,
    /// faststart). Skipped when no ffmpeg/ffprobe on this machine.
    #[tokio::test]
    async fn ingest_transcodes_webm_to_faststart_mp4() {
        let Some(ffmpeg) = crate::encoder::find_ffmpeg() else { return };
        let dir = tempfile::tempdir().unwrap();
        let webm = dir.path().join("camera.webm");
        let st = Command::new(&ffmpeg)
            .args([
                "-hide_banner", "-loglevel", "error", "-y",
                "-f", "lavfi", "-i", "testsrc2=size=320x240:rate=15",
                "-t", "0.6", "-c:v", "libvpx-vp9", "-f", "webm",
            ])
            .arg(&webm)
            .output()
            .await
            .unwrap();
        if !st.status.success() || !webm.is_file() {
            return; // no libvpx in this ffmpeg — skip rather than fail
        }
        let tools = CameraTools {
            ffmpeg,
            ffprobe: crate::encoder::find_ffprobe(),
        };
        let ing = ingest_camera(&tools, dir.path(), None, Some(120)).await.unwrap();
        assert!(ing.transcoded);
        assert_eq!(ing.offset_ms, Some(120));
        assert!(ing.camera_path.is_file());
        assert!(webm.is_file(), "source must be kept");
        // Verify canonical: h264 video stream in mp4 container.
        let p = probe(&tools, &ing.camera_path).await.unwrap();
        assert!(p.is_canonical_mp4(), "{p:?}");
        // Second ingest is a no-op fast path.
        let again = ingest_camera(&tools, dir.path(), None, None).await.unwrap();
        assert!(!again.transcoded);
    }
}
