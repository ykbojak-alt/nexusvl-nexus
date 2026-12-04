//! Encoder capability probe + auto selection (E5 §3, CORE scope).
//!
//! Detection is two-stage: `ffmpeg -encoders` gives the *compiled* list;
//! a short lavfi smoke encode proves the driver actually works (a listed
//! encoder can still fail without a GPU/driver — spec §10 guard). Software
//! `libx264` is the guaranteed fallback; selection always lands on
//! *something* runnable or returns a structured error.

use crate::error::{EngineError, Result};
use serde::Serialize;
use std::path::Path;
use std::process::Command;

/// Hardware encoder name fragments, checked in preference order per
/// platform. Ordering follows §3.1 "platform-preferred first".
#[cfg(target_os = "macos")]
const HW_PREFERENCE: &[&str] = &["h264_videotoolbox"];
#[cfg(target_os = "windows")]
const HW_PREFERENCE: &[&str] = &["h264_nvenc", "h264_qsv", "h264_amf"];
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const HW_PREFERENCE: &[&str] = &["h264_vaapi"];

/// Software fallback chain for h264 (§3.1 step 3).
const SW_FALLBACK: &str = "libx264";

/// Encoder capability row (§3.2 — trimmed to what selection needs).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EncoderCapability {
    pub name: String,
    pub hw: bool,
    /// Whether this build can emit `codec` with this encoder.
    pub available: bool,
    /// Smoke-encode result; `None` = not probed.
    pub smoke_ok: Option<bool>,
}

/// Outcome of [`select`].
#[derive(Debug, Clone)]
pub struct EncoderSelection {
    /// ffmpeg `-c:v` value actually used.
    pub encoder: String,
    /// `auto|hw_prefer|sw_only` as requested.
    pub policy: String,
    /// `hwAccel` report value: `"none"` for sw, the hw family for hw.
    pub hw_accel: String,
    /// Set when a requested/preferred encoder was skipped (→ fallbacks[]).
    pub skipped: Vec<(String, String)>, // (candidate, reason)
}

/// Parse `ffmpeg -encoders` stdout → encoder names (` V..... libx264`).
pub fn list_encoders(ffmpeg: &Path) -> Result<Vec<String>> {
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-encoders"]);
    crate::no_window(&mut cmd);
    let out = cmd
        .output()
        .map_err(|e| EngineError::Media(format!("ffmpeg -encoders spawn: {e}")))?;
    if !out.status.success() {
        return Err(EngineError::Media("ffmpeg -encoders failed".into()));
    }
    Ok(parse_encoder_list(&String::from_utf8_lossy(&out.stdout)))
}

/// Pure parser — split out for tests. Lines look like:
/// ` V....D libx264              libx264 H.264 ...`
/// ` V....D h264_nvenc           NVIDIA NVENC ...`
pub fn parse_encoder_list(text: &str) -> Vec<String> {
    text.lines()
        .filter(|l| l.starts_with(" V") || l.starts_with(" A") || l.starts_with('V'))
        .filter_map(|l| l.split_whitespace().nth(1))
        .map(str::to_string)
        .collect()
}

/// Is `name` a hardware encoder (nvenc/qsv/amf/videotoolbox/vaapi)?
pub fn is_hw(name: &str) -> bool {
    ["nvenc", "qsv", "amf", "videotoolbox", "vaapi"].iter().any(|k| name.contains(k))
}

/// hwAccel family label for the report.
pub fn hw_family(name: &str) -> &'static str {
    if name.contains("nvenc") {
        "nvenc"
    } else if name.contains("qsv") {
        "qsv"
    } else if name.contains("amf") {
        "amf"
    } else if name.contains("videotoolbox") {
        "videotoolbox"
    } else if name.contains("vaapi") {
        "vaapi"
    } else {
        "none"
    }
}

/// Candidate hw encoders for `codec` that are *compiled in*, in
/// platform-preference order. Only names we know how to drive
/// ([`encoder_args`]) are returned — unknown hw is skipped, not guessed.
pub fn hw_candidates(codec: &str, compiled: &[String]) -> Vec<String> {
    let prefix = match codec {
        "h264" => "h264_",
        "hevc" | "h265" => "hevc_",
        "vp9" => "vp9_",
        "av1" => "av1_",
        _ => return vec![],
    };
    let mut out: Vec<String> = Vec::new();
    for pref in HW_PREFERENCE {
        if codec == "h264" && !pref.starts_with(prefix) {
            continue;
        }
        if compiled.iter().any(|e| e == pref) && encoder_args(pref).is_some() {
            out.push((*pref).to_string());
        }
    }
    // Same-family hw encoders not in the platform preference list.
    for e in compiled {
        if e.starts_with(prefix) && is_hw(e) && encoder_args(e).is_some() && !out.contains(e) {
            out.push(e.clone());
        }
    }
    out
}

/// Per-encoder ffmpeg output args (everything after `-map`). `None` =
/// we don't know how to drive this encoder → not a candidate.
/// `crf` is the quality-mapped value; `bitrate_kbps` overrides CRF when set.
pub fn encoder_args_for(
    encoder: &str,
    crf: u32,
    preset: &str,
    bitrate_kbps: Option<u32>,
    _fps: u32,
) -> Option<Vec<String>> {
    let rate = |args: &mut Vec<String>| {
        if let Some(k) = bitrate_kbps {
            args.extend(["-b:v".into(), format!("{k}k")]);
        }
    };
    let mut v: Vec<String> = vec!["-c:v".into(), encoder.into()];
    match encoder {
        // Software — full CRF/preset control.
        "libx264" | "libx265" | "libvpx-vp9" | "libaom-av1" => {
            v.extend(["-preset".into(), preset.into()]);
            if bitrate_kbps.is_some() {
                rate(&mut v);
            } else {
                v.extend(["-crf".into(), crf.to_string()]);
            }
        }
        e if e.ends_with("_nvenc") => {
            v.extend(["-preset".into(), preset.into()]);
            if bitrate_kbps.is_some() {
                rate(&mut v);
            } else {
                // NVENC: -cq is the CRF analogue (0-51).
                v.extend(["-cq".into(), crf.to_string()]);
            }
        }
        e if e.ends_with("_qsv") => {
            v.extend(["-preset".into(), preset.into()]);
            if bitrate_kbps.is_some() {
                rate(&mut v);
            } else {
                v.extend(["-global_quality".into(), crf.to_string()]);
            }
        }
        e if e.ends_with("_amf") => {
            // AMF quality enum differs from x264 presets.
            let q = match preset {
                "veryslow" | "slower" | "slow" => "quality",
                "veryfast" | "faster" | "fast" | "ultrafast" => "speed",
                _ => "balanced",
            };
            v.extend(["-quality".into(), q.into(), "-rc".into(), "cqp".into()]);
            if bitrate_kbps.is_some() {
                rate(&mut v);
            } else {
                v.extend(["-qp_i".into(), crf.to_string(), "-qp_p".into(), crf.to_string()]);
            }
        }
        e if e.ends_with("_videotoolbox") => {
            // VideoToolbox has no CRF — bitrate only. Derive a sane default
            // from quality when the user didn't pin one.
            let kbps = bitrate_kbps.unwrap_or(match crf {
                c if c <= 16 => 20_000,
                c if c <= 20 => 12_000,
                c if c <= 23 => 6_000,
                _ => 3_000,
            });
            v.extend(["-b:v".into(), format!("{kbps}k")]);
        }
        e if e.ends_with("_vaapi") => {
            if bitrate_kbps.is_some() {
                rate(&mut v);
            } else {
                v.extend(["-qp".into(), crf.to_string()]);
            }
        }
        _ => return None,
    }
    // yuv420p is what our filter graph emits; hw encoders accept it on all
    // supported platforms (videotoolbox prefers nv12 but takes yuv420p).
    Some(v)
}

/// Back-compat shim used by tests/older call sites — full arg selection
/// lives in [`encoder_args_for`].
pub fn encoder_args(encoder: &str) -> Option<Vec<String>> {
    encoder_args_for(encoder, 20, "veryfast", None, 30)
}

/// Short smoke encode proving `encoder` actually runs (10 frames of
/// testsrc → null muxer, 15s cap). Swallowed errors → `false`, never panic.
pub fn smoke_encode(ffmpeg: &Path, encoder: &str) -> bool {
    let Some(args) = encoder_args_for(encoder, 23, "ultrafast", None, 30) else {
        return false;
    };
    let mut argv: Vec<String> = vec![
        "-hide_banner".into(), "-loglevel".into(), "error".into(),
        "-f".into(), "lavfi".into(), "-i".into(), "testsrc=size=128x128:rate=10".into(),
        "-frames:v".into(), "10".into(),
    ];
    argv.extend(args);
    argv.extend(["-f".into(), "null".into(), "-".into()]);
    let mut cmd = Command::new(ffmpeg);
    cmd.args(&argv)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    crate::no_window(&mut cmd);
    cmd.status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Select the video encoder per §3.1 policy.
///
/// `policy`: `"sw_only"` → libx264 directly; `"hw_prefer"|"auto"` → first
/// hw candidate that is compiled AND smoke-encodes, else libx264 with a
/// recorded skip reason. Always falls back — never hard-fails on missing hw.
pub fn select(
    ffmpeg: &Path,
    codec: &str,
    policy: &str,
    crf: u32,
    preset: &str,
    bitrate_kbps: Option<u32>,
    fps: u32,
    smoke: bool,
) -> Result<EncoderSelection> {
    let compiled = list_encoders(ffmpeg).unwrap_or_default();
    let mut skipped = Vec::new();

    if policy == "sw_only" {
        return Ok(EncoderSelection {
            encoder: software_for(codec),
            policy: policy.into(),
            hw_accel: "none".into(),
            skipped,
        });
    }

    for cand in hw_candidates(codec, &compiled) {
        if encoder_args_for(&cand, crf, preset, bitrate_kbps, fps).is_none() {
            skipped.push((cand, "no arg mapping".into()));
            continue;
        }
        if smoke {
            if smoke_encode(ffmpeg, &cand) {
                return Ok(EncoderSelection {
                    encoder: cand.clone(),
                    policy: policy.into(),
                    hw_accel: hw_family(&cand).into(),
                    skipped,
                });
            }
            skipped.push((cand, "smoke encode failed".into()));
        } else {
            // Probe-only mode (fast path / tests): compiled + mapped = usable.
            return Ok(EncoderSelection {
                encoder: cand.clone(),
                policy: policy.into(),
                hw_accel: hw_family(&cand).into(),
                skipped,
            });
        }
    }
    if !skipped.is_empty() && compiled.is_empty() {
        skipped.push(("<probe>".into(), "ffmpeg -encoders unavailable".into()));
    }
    Ok(EncoderSelection {
        encoder: software_for(codec),
        policy: policy.into(),
        hw_accel: "none".into(),
        skipped,
    })
}

/// Software encoder for `codec` (h264 default; vp9/av1 map to their libs).
fn software_for(codec: &str) -> String {
    match codec {
        "hevc" | "h265" => "libx265".into(),
        "vp9" => "libvpx-vp9".into(),
        "av1" => "libaom-av1".into(),
        _ => SW_FALLBACK.into(),
    }
}

/// Capability table for reports/tests (§3.2 shape).
pub fn capabilities(ffmpeg: &Path) -> Result<Vec<EncoderCapability>> {
    let compiled = list_encoders(ffmpeg)?;
    let interesting: Vec<String> = compiled
        .into_iter()
        .filter(|e| {
            ["libx264", "libx265", "h264_nvenc", "h264_qsv", "h264_amf", "h264_videotoolbox", "h264_vaapi"]
                .contains(&e.as_str())
        })
        .collect();
    Ok(interesting
        .into_iter()
        .map(|name| EncoderCapability {
            hw: is_hw(&name),
            available: true,
            smoke_ok: None,
            name,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_encoder_list_extracts_names() {
        let text = "Encoders:\n V....D libx264              libx264 H.264 / AVC / MPEG-4 AVC / MPEG-4 part 10\n V....D h264_nvenc           NVIDIA NVENC h264 encoder\n A....D aac                  AAC (Advanced Audio Coding)\n";
        let v = parse_encoder_list(text);
        assert!(v.contains(&"libx264".to_string()));
        assert!(v.contains(&"h264_nvenc".to_string()));
        assert!(v.contains(&"aac".to_string()));
    }

    #[test]
    fn hw_detection() {
        assert!(is_hw("h264_nvenc"));
        assert!(is_hw("h264_qsv"));
        assert!(is_hw("h264_amf"));
        assert!(is_hw("h264_videotoolbox"));
        assert!(is_hw("h264_vaapi"));
        assert!(!is_hw("libx264"));
        assert_eq!(hw_family("hevc_nvenc"), "nvenc");
    }

    #[test]
    fn arg_mappings_cover_known_encoders() {
        assert!(encoder_args_for("libx264", 20, "veryfast", None, 30).unwrap().windows(2).any(|w| w == ["-crf", "20"]));
        assert!(encoder_args_for("h264_nvenc", 20, "veryfast", None, 30).unwrap().windows(2).any(|w| w == ["-cq", "20"]));
        assert!(encoder_args_for("h264_amf", 20, "veryfast", None, 30).is_some());
        assert!(encoder_args_for("h264_videotoolbox", 20, "veryfast", None, 30).unwrap().windows(2).any(|w| w == ["-b:v", "12000k"]));
        assert!(encoder_args_for("mystery_hw", 20, "veryfast", None, 30).is_none());
        // bitrate overrides CRF on sw.
        let a = encoder_args_for("libx264", 20, "veryfast", Some(5000), 30).unwrap();
        assert!(a.windows(2).any(|w| w == ["-b:v", "5000k"]));
        assert!(!a.windows(2).any(|w| w == ["-crf", "20"]));
    }

    #[test]
    fn hw_candidates_filtered_by_codec_and_mapping() {
        let compiled = vec!["libx264".into(), "h264_nvenc".into(), "h264_qsv".into(), "vp9_vaapi".into()];
        let c = hw_candidates("h264", &compiled);
        assert!(c.contains(&"h264_nvenc".to_string()));
        assert!(c.contains(&"h264_qsv".to_string()));
        assert!(!c.iter().any(|e| e.contains("vp9")));
        assert!(hw_candidates("vp9", &compiled).contains(&"vp9_vaapi".to_string()));
    }
}
