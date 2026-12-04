//! Waveform peak extraction for timeline UI (E5-WAVEFORM).
//!
//! [`peaks`] decodes a media file to mono 8 kHz f32 PCM via ffmpeg and
//! reduces it to per-block peak amplitudes (0..1). Blocks are fixed at
//! [`BLOCK_MS`] of audio; long files are decimated to ≤ [`MAX_PEAKS`]
//! by max-pooling adjacent blocks, short files keep their natural
//! resolution — the UI gets ~100–400 points regardless of duration.
//!
//! The decode streams stdout (bounded memory — no whole-file PCM in
//! RAM) under a hard timeout; non-audio files yield an error, callers
//! surface it as "no waveform".

use crate::error::{EngineError, Result};
use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Audio block width for peak buckets (ms of decoded audio).
pub const BLOCK_MS: u64 = 250;
/// Hard cap on returned peaks (long files are max-pooled down to this).
pub const MAX_PEAKS: usize = 400;
/// Decode timeout — peaks are best-effort UI data, never block forever.
const DECODE_TIMEOUT: Duration = Duration::from_secs(120);
/// Analysis sample rate — plenty for waveform shape, tiny PCM stream.
const RATE: u32 = 8000;

/// Extracted peaks for one media file.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaveformPeaks {
    pub version: u32,
    /// Project-relative media path this was computed for.
    pub file: String,
    /// Block width each peak covers (ms of source audio).
    pub block_ms: u64,
    /// Peak amplitude per block, normalized 0..1 (max |sample|).
    pub peaks: Vec<f32>,
}

/// Compute waveform peaks for `path` (any media with an audio stream).
/// `ffmpeg` is the resolved binary; `file_label` is stored for cache
/// invalidation/debugging (usually the project-relative path).
pub fn peaks(ffmpeg: &Path, path: &Path, file_label: &str) -> Result<WaveformPeaks> {
    let block_samples = (RATE as u64 * BLOCK_MS / 1000) as usize; // 2000 @8k/250ms
    let mut cmd = Command::new(ffmpeg);
    crate::no_window(&mut cmd);
    cmd.args([
        "-v", "error",
        "-i",
    ])
    .arg(path)
    .args([
        "-vn",
        "-ac", "1",
        "-ar", &RATE.to_string(),
        "-f", "f32le",
        "pipe:1",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    let mut child = cmd
        .spawn()
        .map_err(|e| EngineError::Media(format!("ffmpeg spawn failed: {e}")))?;
    let deadline = Instant::now() + DECODE_TIMEOUT;

    let mut blocks: Vec<f32> = Vec::new();
    let mut cur_max = 0f32;
    let mut cur_n = 0usize;
    let mut buf = vec![0u8; 1 << 16];
    let mut sample_bytes: Vec<u8> = Vec::with_capacity(4);
    let mut decode_err: Option<String> = None;

    {
        let stdout = child.stdout.take().expect("piped stdout");
        let mut reader = stdout;
        // Read in chunks; carry partial f32 samples across reads.
        loop {
            if Instant::now() > deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(EngineError::Media(format!(
                    "waveform decode timed out after {}s",
                    DECODE_TIMEOUT.as_secs()
                )));
            }
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    sample_bytes.extend_from_slice(&buf[..n]);
                    let whole = sample_bytes.len() / 4 * 4;
                    for chunk in sample_bytes[..whole].chunks_exact(4) {
                        let s = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                        let a = s.abs();
                        if a > cur_max {
                            cur_max = a;
                        }
                        cur_n += 1;
                        if cur_n >= block_samples {
                            blocks.push(cur_max.min(1.0));
                            cur_max = 0.0;
                            cur_n = 0;
                        }
                    }
                    sample_bytes.drain(..whole);
                }
                Err(e) => {
                    decode_err = Some(format!("waveform read failed: {e}"));
                    break;
                }
            }
        }
    }
    if cur_n > 0 {
        blocks.push(cur_max.min(1.0));
    }
    let status = child.wait().map_err(|e| EngineError::Media(format!("ffmpeg wait: {e}")))?;
    if let Some(e) = decode_err {
        return Err(EngineError::Media(e));
    }
    if !status.success() {
        let mut stderr = String::new();
        if let Some(mut er) = child.stderr.take() {
            let _ = er.read_to_string(&mut stderr);
        }
        let tail: Vec<&str> = stderr.lines().rev().take(4).collect();
        return Err(EngineError::Media(format!(
            "waveform decode failed: {}",
            tail.into_iter().rev().collect::<Vec<_>>().join(" | ")
        )));
    }
    if blocks.is_empty() {
        return Err(EngineError::Media("no audio stream".into()));
    }
    Ok(WaveformPeaks {
        version: 1,
        file: file_label.to_string(),
        block_ms: BLOCK_MS,
        peaks: decimate(blocks, MAX_PEAKS),
    })
}

/// Max-pool `blocks` down to ≤ `max` entries (keeps peak shape —
/// averaging would flatten transients).
fn decimate(mut blocks: Vec<f32>, max: usize) -> Vec<f32> {
    while blocks.len() > max {
        let mut next = Vec::with_capacity(blocks.len() / 2 + 1);
        let mut it = std::mem::take(&mut blocks).into_iter();
        while let Some(a) = it.next() {
            match it.next() {
                Some(b) => next.push(a.max(b)),
                None => next.push(a),
            }
        }
        blocks = next;
    }
    blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimate_pools_pairs_and_preserves_peaks() {
        let v: Vec<f32> = (0..10).map(|i| i as f32 / 10.0).collect();
        let d = decimate(v.clone(), 5);
        assert_eq!(d.len(), 5);
        assert_eq!(d[0], 0.1f32.max(0.0)); // max(0.0,0.1)
        assert_eq!(d[4], 0.9);
        // odd length keeps the tail element
        let odd = decimate(vec![0.5, 0.2, 0.9], 2);
        assert_eq!(odd, vec![0.5, 0.9]);
        // under cap → unchanged
        assert_eq!(decimate(vec![0.1, 0.2], 10), vec![0.1, 0.2]);
    }
}
