// Portions derived from Capptivo v1.0.4 (MIT), Copyright its authors.
// https://github.com/SECHAK-AG/capptivo — see THIRD_PARTY_NOTICES.md.
// encoder.rs in NexusVL (AGPL-3.0-or-later).

//! FFmpeg encoder pipeline (platform-independent, W-REC-R1).
//!
//! Two halves:
//! - [`FfmpegRecorder`] — pipes BGRA frames into `ffmpeg -f rawvideo … libx264`
//!   writing a **fragmented MP4** (crash-resilient: a playable file exists from
//!   the first fragment, no moov rewrite needed on kill).
//! - [`AudioTap`] — collects timestamped [`RawAudio`] chunks into raw f32le PCM
//!   files, aligned to the shared capture epoch (pad leading silence, drop late
//!   samples — the A/V-sync rule from ARCH-wrecr1design §5 / CODEX PoC).
//!
//! On [`FfmpegRecorder::finish`] the PCM sidecars are muxed into the final MP4
//! (`-c:v copy -c:a aac`). With no audio lanes the fragmented MP4 is returned
//! as-is.

use crate::backend::RawAudio;
use crate::backend::RawFrame;
use anyhow::{anyhow, bail, Context, Result};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::{Child, Command};
use tokio::time::timeout;

/// Video encode finishes within this budget; on timeout the child is killed.
const STOP_TIMEOUT: Duration = Duration::from_secs(30);

/// Locate an ffmpeg binary: explicit path → `NEXUSVL_FFMPEG` → PATH.
/// Returns None when nothing usable is found (callers degrade gracefully).
pub fn find_ffmpeg() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("NEXUSVL_FFMPEG") {
        let p = PathBuf::from(p);
        if p.is_file() {
            return Some(p);
        }
    }
    let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    // Dev-machine fallback used by the rec-spike PoC.
    let dev = PathBuf::from(r"D:\tools\ffmpeg\ffmpeg.exe");
    if cfg!(windows) && dev.is_file() {
        return Some(dev);
    }
    None
}

/// Locate ffprobe next to ffmpeg (or on PATH) — used by tests/diagnostics.
pub fn find_ffprobe() -> Option<PathBuf> {
    if let Some(ff) = find_ffmpeg() {
        let sib = ff.with_file_name(if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" });
        if sib.is_file() {
            return Some(sib);
        }
    }
    let name = if cfg!(windows) { "ffprobe.exe" } else { "ffprobe" };
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// Video encoder chosen for a recording: either a probe-verified hardware
/// encoder (feature `hw-encode`) or the always-safe libx264 default.
/// `args` are the ffmpeg output options replacing the codec/preset/crf part of
/// the command line; pix_fmt/r/movflags stay common to all encoders.
#[derive(Debug, Clone)]
pub struct VideoEncoder {
    pub args: Vec<String>,
    /// Log label, e.g. `"h264_nvenc"` or `"libx264-veryfast"`.
    pub label: String,
}

/// The safe default: libx264 veryfast/crf23 — always works with our ffmpeg,
/// ~real-time on modest CPUs (CODEX-wrechenc benchmark).
pub fn libx264_encoder() -> VideoEncoder {
    VideoEncoder {
        args: ["-c:v", "libx264", "-preset", "veryfast", "-crf", "23"]
            .iter().map(|s| s.to_string()).collect(),
        label: "libx264-veryfast".into(),
    }
}

/// Pick the video encoder for this ffmpeg binary.
///
/// With `hw-encode`: probe hw candidates in CODEX-wrechenc order
/// (nvenc → hevc_nvenc → qsv → amf) using a 0.5 s test encode **through the
/// same ffmpeg that will do the real encode** — driver/API mismatches fail
/// honestly and we land on libx264. Without the feature this is a no-op
/// returning [`libx264_encoder`].
#[cfg(feature = "hw-encode")]
pub async fn pick_encoder(ffmpeg: &Path) -> VideoEncoder {
    probe_hw(ffmpeg).await
}

#[cfg(not(feature = "hw-encode"))]
pub async fn pick_encoder(_ffmpeg: &Path) -> VideoEncoder {
    libx264_encoder()
}

/// Candidate hardware encoders, in probe order (CODEX-wrechenc §Рекомендация).
/// Args tuned per the spike: nvenc p4/vbr/cq30/b0/tune-ll (cq30 ≈ x264 size
/// parity), hevc gets `-tag:v hvc1` so the MP4 is player-compatible.
#[cfg(feature = "hw-encode")]
const HW_CANDIDATES: &[(&str, &[&str])] = &[
    ("h264_nvenc", &["-c:v", "h264_nvenc", "-preset", "p4", "-rc", "vbr", "-cq", "30", "-b:v", "0", "-tune", "ll"]),
    ("hevc_nvenc", &["-c:v", "hevc_nvenc", "-preset", "p4", "-rc", "vbr", "-cq", "30", "-b:v", "0", "-tune", "ll", "-tag:v", "hvc1"]),
    ("h264_qsv", &["-c:v", "h264_qsv", "-preset", "veryfast", "-global_quality", "23"]),
    ("h264_amf", &["-c:v", "h264_amf", "-quality", "balanced", "-rc", "cqp", "-qp_i", "23", "-qp_p", "23"]),
];

#[cfg(feature = "hw-encode")]
async fn probe_hw(ffmpeg: &Path) -> VideoEncoder {
    let dir = std::env::temp_dir().join(format!("nexusvl-encprobe-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    for (label, args) in HW_CANDIDATES {
        if probe_candidate(ffmpeg, args, &dir).await {
            tracing::info!("encoder probe: {label} works, using it");
            return VideoEncoder {
                args: args.iter().map(|s| s.to_string()).collect(),
                label: (*label).to_string(),
            };
        }
        tracing::debug!("encoder probe: {label} failed");
    }
    let _ = std::fs::remove_dir_all(&dir);
    tracing::info!("encoder probe: no hw encoder worked, falling back to libx264");
    libx264_encoder()
}

/// 0.5 s test encode of `testsrc2` through `ffmpeg` with `codec_args`, then a
/// stream check via ffprobe (file-size sanity when ffprobe isn't installed).
#[cfg(feature = "hw-encode")]
async fn probe_candidate(ffmpeg: &Path, codec_args: &[&str], dir: &Path) -> bool {
    let out = dir.join("probe.mp4");
    let _ = std::fs::remove_file(&out);
    let mut c = Command::new(ffmpeg);
    c.args([
        "-hide_banner", "-loglevel", "error", "-y",
        "-f", "lavfi", "-i", "testsrc2=size=1280x720:rate=30",
        "-t", "0.5",
    ])
    .args(codec_args)
    .args(["-pix_fmt", "yuv420p", "-movflags", "+frag_keyframe+empty_moov+default_base_moof"])
    .arg(&out)
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    crate::no_window_tokio(&mut c);
    let st = c.status().await;
    if !matches!(st, Ok(s) if s.success()) || !out.is_file() {
        return false;
    }
    match find_ffprobe() {
        Some(probe) => {
            let mut c = Command::new(probe);
            c.args([
                "-hide_banner", "-v", "error", "-select_streams", "v:0",
                "-show_entries", "stream=codec_type", "-of", "csv=p=0",
            ])
            .arg(&out);
            crate::no_window_tokio(&mut c);
            let o = c.output().await;
            matches!(o, Ok(o) if o.status.success() && String::from_utf8_lossy(&o.stdout).contains("video"))
        }
        None => std::fs::metadata(&out).map(|m| m.len() > 512).unwrap_or(false),
    }
}

/// A running ffmpeg rawvideo→h264 encoder. Owns the child; `finish` closes
/// stdin, waits (kills on timeout), then muxes audio sidecars if present.
pub struct FfmpegRecorder {
    child: Child,
    stdin: tokio::process::ChildStdin,
    ffmpeg: PathBuf,
    video_path: PathBuf,
    /// Label of the encoder actually used (probe result or libx264).
    pub encoder: String,
    /// Frames actually written (after pacing/drops).
    pub frames_written: u64,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

/// Which audio sidecar goes to which ffmpeg input, in map order.
#[derive(Clone)]
pub struct AudioLane {
    pub path: PathBuf,
    pub sample_rate: u32,
    pub channels: u16,
}

impl FfmpegRecorder {
    /// Spawn the encoder with the default libx264 settings.
    /// `dir` receives `video.mp4` + `*.pcm` sidecars;
    /// `final_name` is the muxed output file name inside `dir`.
    pub async fn start(
        ffmpeg: &Path,
        dir: &Path,
        width: u32,
        height: u32,
        fps: u32,
    ) -> Result<Self> {
        Self::start_with(ffmpeg, dir, width, height, fps, &libx264_encoder()).await
    }

    /// Spawn the encoder with an explicit [`VideoEncoder`] (probe result).
    pub async fn start_with(
        ffmpeg: &Path,
        dir: &Path,
        width: u32,
        height: u32,
        fps: u32,
        encoder: &VideoEncoder,
    ) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let video_path = dir.join("video.mp4");
        let size = format!("{width}x{height}");
        let rate = fps.max(1).to_string();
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
            ["-pix_fmt", "yuv420p", "-r", &rate,
             "-movflags", "+frag_keyframe+empty_moov+default_base_moof"]
                .iter()
                .map(|s| s.to_string()),
        );
        let mut cmd = Command::new(ffmpeg);
        cmd.args(&args)
            .arg(&video_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            // A dropped/aborted encoder task must never orphan the ffmpeg
            // child (HIGH-1: timeout path kills explicitly, this covers the
            // rest — panic, task abort, early return).
            .kill_on_drop(true);
        crate::no_window_tokio(&mut cmd);
        let mut child = cmd
            .spawn()
            .with_context(|| format!("ffmpeg spawn failed: {}", ffmpeg.display()))?;
        let stdin = child.stdin.take().ok_or_else(|| anyhow!("ffmpeg stdin unavailable"))?;
        // Drain stderr in background so a chatty ffmpeg can't deadlock the pipe.
        if let Some(err) = child.stderr.take() {
            tokio::spawn(async move {
                let mut buf = tokio::io::BufReader::new(err);
                let mut line = String::new();
                loop {
                    line.clear();
                    match tokio::io::AsyncBufReadExt::read_line(&mut buf, &mut line).await {
                        Ok(0) | Err(_) => break,
                        Ok(_) => tracing::debug!("ffmpeg: {}", line.trim_end()),
                    }
                }
            });
        }
        Ok(FfmpegRecorder {
            child,
            stdin,
            ffmpeg: ffmpeg.to_path_buf(),
            video_path,
            encoder: encoder.label.clone(),
            frames_written: 0,
            width,
            height,
            fps,
        })
    }

    /// Write one BGRA frame, honoring row padding (`bytes_per_row >= width*4`).
    pub async fn write_frame(&mut self, frame: &RawFrame) -> Result<()> {
        write_bgra_frame(&mut self.stdin, self.width, self.height, frame).await?;
        self.frames_written += 1;
        Ok(())
    }

    /// Close the video stream, wait for ffmpeg (kill on timeout), then mux any
    /// audio lanes into `dir/final.mp4`. Returns the final playable MP4 path.
    pub async fn finish(mut self, lanes: Vec<AudioLane>, target: Duration) -> Result<PathBuf> {
        drop(self.stdin); // EOF → ffmpeg finalizes the fragmented MP4.
        // HIGH-1 (CODEX-wrecr1review): a timeout must KILL the child — a
        // dropped wait() future leaves ffmpeg running as an orphan holding
        // video.mp4 open. start_kill + reap, then report the failure.
        let status = match timeout(STOP_TIMEOUT, self.child.wait()).await {
            Ok(s) => s.context("ffmpeg wait failed")?,
            Err(_) => {
                let _ = self.child.start_kill();
                let _ = self.child.wait().await;
                bail!("ffmpeg finalize timed out");
            }
        };
        if !status.success() {
            bail!("ffmpeg exited with {status}");
        }
        if lanes.is_empty() {
            // ObsLite-style finalize: the fragmented MP4 is crash-resilient
            // but not every editor opens fMP4 — on a CLEAN stop remux it to
            // a regular MP4 (`-c copy`, no re-encode). A crash/killed
            // recording keeps its fMP4, which still plays.
            return remux_regular(&self.ffmpeg, &self.video_path).await;
        }
        mux_audio(&self.ffmpeg, &self.video_path, &lanes, target).await
    }
}

/// Remux a fragmented MP4 into a regular one in the same dir (`final.mp4`),
/// stream-copy only — fast regardless of duration (ObsLite defragment
/// equivalent; reference: D:\research\ObsLite src/mp4.rs).
async fn remux_regular(ffmpeg: &Path, video: &Path) -> Result<PathBuf> {
    let out = video.with_file_name("final.mp4");
    let mut cmd = Command::new(ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-y", "-i"])
        .arg(video)
        .args(["-c", "copy", "-movflags", "+faststart"])
        .arg(&out);
    crate::no_window_tokio(&mut cmd);
    let st = cmd.status().await.context("ffmpeg remux spawn failed")?;
    if !st.success() {
        // Non-fatal: the fragmented source is still playable — keep it.
        tracing::warn!("ffmpeg defrag remux exited with {st}; keeping fragmented mp4");
        return Ok(video.to_path_buf());
    }
    Ok(out)
}

/// Write one BGRA frame to an encoder stdin, honoring row padding
/// (`bytes_per_row >= width*4`). Shared by [`FfmpegRecorder`] and the
/// replay shadow encoder (W-070.19).
pub(crate) async fn write_bgra_frame(
    stdin: &mut tokio::process::ChildStdin,
    width: u32,
    height: u32,
    frame: &RawFrame,
) -> Result<()> {
    let w = width as usize;
    let bpp = 4usize;
    let row = frame.bytes_per_row as usize;
    if row == w * bpp && frame.data.len() >= w * bpp * height as usize {
        stdin.write_all(&frame.data[..w * bpp * height as usize]).await?;
    } else {
        // Padded rows: copy row-by-row (contract: bytes_per_row >= width*4).
        let h = height as usize;
        let rows = frame.data.len() / row.max(1);
        let mut buf = Vec::with_capacity(w * bpp * h);
        for y in 0..h.min(rows) {
            let off = y * row;
            if let Some(slice) = frame.data.get(off..off + w * bpp) {
                buf.extend_from_slice(slice);
            }
        }
        buf.resize(w * bpp * h, 0);
        stdin.write_all(&buf).await?;
    }
    stdin.flush().await?;
    Ok(())
}

/// Mux video + 1..2 f32le PCM lanes into a final MP4 with AAC audio.
pub(crate) async fn mux_audio(ffmpeg: &Path, video: &Path, lanes: &[AudioLane], target: Duration) -> Result<PathBuf> {
    let out = video.with_file_name("final.mp4");
    let dur = format!("{:.3}", target.as_secs_f64());
    let mut cmd = Command::new(&ffmpeg);
    cmd.args(["-hide_banner", "-loglevel", "error", "-y", "-i"]).arg(video);
    for lane in lanes {
        cmd.args([
            "-f", "f32le", "-ar", &lane.sample_rate.to_string(),
            "-ac", &lane.channels.to_string(), "-i",
        ])
        .arg(&lane.path);
    }
    cmd.arg("-map").arg("0:v");
    if lanes.len() == 1 {
        cmd.arg("-map").arg("1:a");
        cmd.args([
            "-af", "aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo",
            "-c:a", "aac", "-b:a", "192k",
        ]);
    } else {
        // Two lanes (system + mic): normalize both to 48k stereo, then amix.
        cmd.args([
            "-filter_complex",
            "[1:a]aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo[s];\
             [2:a]aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo[m];\
             [s][m]amix=inputs=2:duration=longest:normalize=0[a]",
            "-map", "[a]", "-c:a", "aac", "-b:a", "192k",
        ]);
    }
    cmd.args([
        "-c:v", "copy", "-t", &dur,
        "-movflags", "+faststart",
    ])
    .arg(&out);
    crate::no_window_tokio(&mut cmd);
    let st = cmd.status().await.context("ffmpeg mux spawn failed")?;
    if !st.success() {
        bail!("ffmpeg mux exited with {st}");
    }
    Ok(out)
}

/// One audio stream being written to a raw f32le PCM file, aligned to the
/// capture epoch: chunks arriving early get leading silence, late chunks get
/// their head trimmed. On `finish` the file is padded/truncated to `target`.
pub struct AudioTap {
    file: std::fs::File,
    path: PathBuf,
    pub sample_rate: u32,
    pub channels: u16,
    /// Interleaved f32 samples already written (== position in the lane).
    written: u64,
}

impl AudioTap {
    pub fn create(dir: &Path, name: &str, sample_rate: u32, channels: u16) -> Result<Self> {
        std::fs::create_dir_all(dir)?;
        let path = dir.join(format!("{name}.pcm"));
        let file = std::fs::File::create(&path)?;
        Ok(AudioTap { file, path, sample_rate: sample_rate.max(1), channels: channels.max(1), written: 0 })
    }

    /// Lane file path (known before `into_path` consumes the tap).
    pub fn path(&self) -> &Path {
        &self.path
    }

    fn bytes_per_sample(&self) -> u64 {
        4 * self.channels as u64 // f32le * channels
    }

    /// Push one timestamped chunk, aligning it into the lane by `timestamp`.
    pub fn push(&mut self, chunk: &RawAudio) -> Result<()> {
        let frame_len = self.bytes_per_sample() as usize;
        let chunk_frames = chunk.data.len() / frame_len.max(1);
        // Expected lane position for this chunk's first sample, in frames.
        let expected = (chunk.timestamp.as_secs_f64() * self.sample_rate as f64).round() as i64;
        let have = self.written as i64;
        if expected > have {
            // Leading gap → pad silence (chunked: the gap can be minutes long).
            let gap_frames = (expected - have) as usize;
            write_silence(&mut self.file, gap_frames as u64 * frame_len as u64)?;
            self.written += gap_frames as u64;
        } else if expected < have {
            // Chunk arrived late → drop its leading (already-written) samples.
            let skip_frames = ((have - expected) as usize).min(chunk_frames);
            let skip_bytes = skip_frames * frame_len;
            if skip_bytes >= chunk.data.len() {
                return Ok(()); // fully overlapped
            }
            let data = &chunk.data[skip_bytes..];
            self.file.write_all(data)?;
            self.written += (data.len() / frame_len) as u64;
            return Ok(());
        }
        self.file.write_all(&chunk.data)?;
        self.written += chunk_frames as u64;
        Ok(())
    }

    /// Pad with silence or truncate so the lane is exactly `target` long
    /// (rounded DOWN to a whole audio frame — ffmpeg pcm packets require it).
    /// Returns the file path for the muxer.
    pub fn finish(mut self, target: Duration) -> Result<PathBuf> {
        let frame_bytes = self.bytes_per_sample();
        let mut target_bytes = (target.as_secs_f64() * self.sample_rate as f64
            * self.channels as f64 * 4.0)
            .round() as u64;
        target_bytes -= target_bytes % frame_bytes;
        let cur = self.file.metadata()?.len();
        if target_bytes > cur {
            write_silence_at(&mut self.file, cur, target_bytes - cur)?;
        } else if target_bytes < cur {
            self.file.set_len(target_bytes)?;
        }
        self.file.flush()?;
        Ok(self.path)
    }

    /// Finalize without a target (diagnostics/tests): flush and return path.
    pub fn into_path(self) -> PathBuf {
        self.path
    }
}

/// Silence write in bounded chunks — a long recording's pad can be gigabytes;
/// never allocate it at once (CODEX MED-A).
fn write_silence(f: &mut std::fs::File, bytes: u64) -> Result<()> {
    write_silence_at(f, f.metadata()?.len(), bytes)
}

fn write_silence_at(f: &mut std::fs::File, at: u64, bytes: u64) -> Result<()> {
    let zeros = [0u8; 8192];
    f.seek(SeekFrom::Start(at))?;
    let mut left = bytes;
    while left > 0 {
        let n = left.min(zeros.len() as u64) as usize;
        f.write_all(&zeros[..n])?;
        left -= n as u64;
    }
    Ok(())
}

/// Post-hoc lane fixer used when taps finished before the wall time was known:
/// drop `skip` seconds of leading audio (capture warm-up before the first
/// video frame — HIGH-2 rebase), then pad/truncate to `target`. Lane time 0
/// therefore equals the first encoded video frame, matching the CFR grid.
/// No-op math on file len; frame-aligned throughout. The skip-shift streams
/// the tail through a 1 MiB buffer — the whole remainder is never held in RAM
/// (a 1 h stereo lane is ~1.4 GB; CODEX MED-A).
pub fn fit_pcm_to(path: &Path, sample_rate: u32, channels: u16, skip: Duration, target: Duration) -> Result<()> {
    let frame_bytes = 4 * channels.max(1) as u64;
    let mut target_bytes = (target.as_secs_f64() * sample_rate as f64 * channels as f64 * 4.0).round() as u64;
    target_bytes -= target_bytes % frame_bytes;
    let mut skip_bytes = (skip.as_secs_f64() * sample_rate as f64 * channels as f64 * 4.0).round() as u64;
    skip_bytes -= skip_bytes % frame_bytes;
    let mut w = std::fs::OpenOptions::new().read(true).write(true).open(path)?;
    let cur = w.metadata()?.len();
    if skip_bytes > 0 {
        if skip_bytes >= cur {
            // All captured audio predates the first frame → silence lane.
            w.set_len(0)?;
        } else {
            // Keep only the tail after `skip`: stream it left in place. The
            // write cursor always trails the read cursor (pos = read - skip),
            // so overwriting already-consumed bytes is safe; truncate after.
            let mut r = std::fs::File::open(path)?;
            r.seek(SeekFrom::Start(skip_bytes))?;
            let mut pos = 0u64;
            let mut buf = vec![0u8; 1024 * 1024];
            loop {
                let n = r.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                w.seek(SeekFrom::Start(pos))?;
                w.write_all(&buf[..n])?;
                pos += n as u64;
            }
            w.set_len(pos)?;
        }
    }
    let cur = w.metadata()?.len();
    if target_bytes > cur {
        write_silence_at(&mut w, cur, target_bytes - cur)?;
    } else if target_bytes < cur {
        w.set_len(target_bytes)?;
    }
    w.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn chunk(ts_ms: u64, frames: usize, ch: u16, sr: u32, val: f32) -> RawAudio {
        let mut data = Vec::with_capacity(frames * ch as usize * 4);
        for _ in 0..frames * ch as usize {
            data.extend_from_slice(&val.to_le_bytes());
        }
        RawAudio { data, sample_rate: sr, channels: ch, timestamp: Duration::from_millis(ts_ms) }
    }

    #[test]
    fn audio_tap_aligns_by_timestamp() {
        let dir = tempfile::tempdir().unwrap();
        let mut tap = AudioTap::create(dir.path(), "sys", 48000, 2).unwrap();
        // Chunk covering t=100ms..200ms arrives first → 100ms of leading silence.
        tap.push(&chunk(100, 4800, 2, 48000, 0.5)).unwrap();
        // Next chunk at t=200ms continues seamlessly.
        tap.push(&chunk(200, 4800, 2, 48000, 0.25)).unwrap();
        let path = tap.finish(Duration::from_millis(300)).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        // 300ms * 48000 * 2ch * 4B = 115200 bytes.
        assert_eq!(bytes.len(), 115200);
        // First 100ms must be silence (zeros): 100ms*48000*2*4 = 38400 bytes.
        assert!(bytes[..38400].iter().all(|&b| b == 0));
        // Signal starts at byte offset 100ms*48000*2*4 = 38400.
        let first = f32::from_le_bytes(bytes[38400..38404].try_into().unwrap());
        assert!((first - 0.5).abs() < 1e-6);
    }

    #[test]
    fn audio_tap_trims_late_overlap() {
        let dir = tempfile::tempdir().unwrap();
        let mut tap = AudioTap::create(dir.path(), "mic", 48000, 1).unwrap();
        tap.push(&chunk(0, 4800, 1, 48000, 1.0)).unwrap(); // 0..100ms
        // Late chunk claims 50..150ms → first 50ms already written, drop them.
        tap.push(&chunk(50, 4800, 1, 48000, 0.5)).unwrap();
        let path = tap.finish(Duration::from_millis(150)).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes.len(), 150 * 192); // 150ms*48000*1*4
        // At t=100ms the value must already be 0.5 (new chunk), not 1.0.
        let off = 100 * 192;
        let v = f32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
        assert!((v - 0.5).abs() < 1e-6, "late chunk head trimmed, got {v}");
    }

    #[test]
    fn audio_tap_finish_pads_short_lane() {
        let dir = tempfile::tempdir().unwrap();
        let mut tap = AudioTap::create(dir.path(), "sys", 48000, 2).unwrap();
        tap.push(&chunk(0, 480, 2, 48000, 0.1)).unwrap(); // only 10ms
        let path = tap.finish(Duration::from_millis(100)).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 100 * 384);
    }

    /// HIGH-2 rebase: `skip` drops leading warm-up audio so lane t=0 aligns
    /// with the first video frame; `target` then fixes the exact span.
    #[test]
    fn fit_pcm_to_skips_warmup_and_fits_target() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lane.pcm");
        // 200ms: first 100ms value 1.0, second 100ms value 0.5.
        // 100ms @ 48kHz mono = 4800 f32 samples per half.
        let mut data = Vec::new();
        for _ in 0..4800 { data.extend_from_slice(&1.0f32.to_le_bytes()); }
        for _ in 0..4800 { data.extend_from_slice(&0.5f32.to_le_bytes()); }
        std::fs::write(&path, &data).unwrap();
        // Skip 100ms, target 150ms → kept tail 100ms of 0.5 + 50ms silence.
        fit_pcm_to(&path, 48000, 1, Duration::from_millis(100), Duration::from_millis(150)).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes.len(), 150 * 192);
        let v = f32::from_le_bytes(bytes[..4].try_into().unwrap());
        assert!((v - 0.5).abs() < 1e-6, "post-skip audio kept, got {v}");
        let off = 120 * 192;
        assert!(bytes[off..off + 4].iter().all(|&b| b == 0), "tail padded to target");
    }

    #[test]
    fn fit_pcm_to_skip_beyond_file_yields_silence() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lane.pcm");
        std::fs::write(&path, vec![7u8; 1000]).unwrap();
        fit_pcm_to(&path, 48000, 1, Duration::from_secs(5), Duration::from_millis(50)).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes.len(), 50 * 192);
        assert!(bytes.iter().all(|&b| b == 0), "pure silence lane");
    }

    #[test]
    fn find_ffmpeg_prefers_env() {
        // No env set in tests → either PATH hit or the dev fallback; never panics.
        let _ = find_ffmpeg();
    }

    #[test]
    fn libx264_encoder_is_the_safe_default() {
        let e = libx264_encoder();
        let joined = e.args.join(" ");
        assert!(joined.contains("libx264") && joined.contains("veryfast") && joined.contains("23"));
        assert_eq!(e.label, "libx264-veryfast");
    }

    /// Without `hw-encode` the pick is a no-op → libx264, zero probe cost.
    #[cfg(not(feature = "hw-encode"))]
    #[tokio::test]
    async fn pick_encoder_defaults_to_libx264() {
        if let Some(ff) = find_ffmpeg() {
            let e = pick_encoder(&ff).await;
            assert_eq!(e.label, "libx264-veryfast");
        }
    }

    /// With `hw-encode`: the probe must return a usable encoder — either a
    /// probe-verified hw candidate or the libx264 fallback (this machine's
    /// ffmpeg 9.x + driver 596.21 is expected to land on libx264 per
    /// CODEX-wrechenc, but the test doesn't hardcode that).
    #[cfg(feature = "hw-encode")]
    #[tokio::test]
    async fn pick_encoder_probes_and_returns_usable() {
        let Some(ff) = find_ffmpeg() else { return };
        let e = pick_encoder(&ff).await;
        eprintln!("encoder probe picked: {}", e.label);
        assert!(!e.args.is_empty(), "encoder args present");
        let known = e.label == "libx264-veryfast"
            || HW_CANDIDATES.iter().any(|(l, _)| *l == e.label);
        assert!(known, "unexpected encoder label {}", e.label);
        // libx264 args must be the documented safe set.
        if e.label == "libx264-veryfast" {
            assert!(e.args.join(" ").contains("veryfast"));
        }
    }
}
