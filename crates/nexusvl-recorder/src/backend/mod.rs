// Portions derived from Capptivo v1.0.4 (MIT), Copyright its authors.
// https://github.com/SECHAK-AG/capptivo — see THIRD_PARTY_NOTICES.md.
// backend/mod.rs in NexusVL (AGPL-3.0-or-later).

//! Native capture backend seam (W-REC-R0).
//!
//! Ported contract from Capptivo v1.0.4 (`src-tauri/src/recorder/backend/mod.rs`,
//! MIT — see docs/release/RECORDER-NATIVE-CONTRACT.md). One [`CaptureBackend`]
//! per platform produces raw frames/audio over channels; [`CaptureHandle`] owns
//! the live capture and stops it on drop.
//!
//! R0 ships the contract + [`crate::mock::MockBackend`] only — no platform
//! backends yet (R1 Windows, then macOS/Linux). All consumers must go through
//! this trait so swapping in real backends touches no callers.

use crate::model::{CaptureConfig, CaptureDevice, CaptureSource, MicrophoneDevice, Rect};
use anyhow::Result;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Encoder quality preset (from Capptivo `RecorderConfig::quality`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityPreset {
    /// ~8 Mbps video / 192 kbps audio — default balance.
    #[default]
    Balanced,
    /// ~20 Mbps video / 256 kbps audio.
    High,
}

impl QualityPreset {
    pub fn target_bitrate(self) -> u64 {
        match self {
            QualityPreset::Balanced => 8_000_000,
            QualityPreset::High => 20_000_000,
        }
    }
}

/// One raw video frame, BGRA8, tightly meaningful rows may be padded.
#[derive(Debug)]
pub struct RawFrame {
    pub width: u32,
    pub height: u32,
    /// Bytes per row (>= width * 4).
    pub bytes_per_row: u32,
    pub data: Vec<u8>,
    /// Monotonic timestamp since capture start (not wall clock).
    pub timestamp: Duration,
}

/// One raw audio chunk: interleaved **f32 little-endian** PCM.
/// `timestamp` is the capture instant of the chunk's first sample, as a
/// `Duration` since `CaptureHandle::epoch` (may be ~0 for early chunks).
#[derive(Debug)]
pub struct RawAudio {
    pub data: Vec<u8>,
    pub sample_rate: u32,
    pub channels: u16,
    pub timestamp: Duration,
}

/// Windows native backend (WGC screen capture + cpal loopback/mic).
/// Compiled only on Windows with the `wgc-capture` feature.
#[cfg(all(windows, feature = "wgc-capture"))]
pub mod windows;

/// Linux native backend (W-L1): xdg-desktop-portal ScreenCast → PipeWire →
/// GStreamer, video only. Compiled only on Linux with `linux-portal`.
#[cfg(all(target_os = "linux", feature = "linux-portal"))]
pub mod linux;

/// Live capture session. Dropping it (or calling [`CaptureHandle::stop`]) stops
/// the backend producer; channels close once buffered data drains.
pub struct CaptureHandle {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub frames: mpsc::Receiver<RawFrame>,
    pub audio: Option<mpsc::Receiver<RawAudio>>,
    pub mic: Option<mpsc::Receiver<RawAudio>>,
    /// Frames dropped because the consumer fell behind (bounded channel).
    pub dropped: Arc<AtomicU64>,
    /// Human-readable backend note (e.g. "cursor drawn by post-FX").
    pub notice: Option<String>,
    /// Instant the capture epoch started; `RawFrame::timestamp` is relative to it.
    pub epoch: Instant,
    /// Global rect (physical screen px) of the recorded OUTPUT region —
    /// crop-aware. Cursor-track normalization space (ARCH-wrecr3design §2.2);
    /// `None` when the backend can't express it (e.g. mock).
    pub capture_rect: Option<Rect>,
    /// DPI scale of the captured display (1.0 for windows/unknown).
    pub capture_scale: f64,
    stop: Option<Box<dyn FnOnce() + Send>>,
}

impl CaptureHandle {
    pub fn new(
        width: u32,
        height: u32,
        fps: u32,
        frames: mpsc::Receiver<RawFrame>,
        dropped: Arc<AtomicU64>,
        stop: Box<dyn FnOnce() + Send>,
    ) -> Self {
        CaptureHandle {
            width,
            height,
            fps,
            frames,
            audio: None,
            mic: None,
            dropped,
            notice: None,
            epoch: Instant::now(),
            capture_rect: None,
            capture_scale: 1.0,
            stop: Some(stop),
        }
    }

    /// Idempotent stop; also runs on Drop.
    pub fn stop(&mut self) {
        if let Some(stop) = self.stop.take() {
            stop();
        }
    }

    pub fn dropped_frames(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

impl Drop for CaptureHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Owned parts of a [`CaptureHandle`], for pipelines that move the channels
/// into pump tasks while keeping the stop closure + epoch for teardown.
pub struct CaptureParts {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub frames: mpsc::Receiver<RawFrame>,
    pub audio: Option<mpsc::Receiver<RawAudio>>,
    pub mic: Option<mpsc::Receiver<RawAudio>>,
    pub dropped: Arc<AtomicU64>,
    pub notice: Option<String>,
    pub epoch: Instant,
    pub capture_rect: Option<Rect>,
    pub capture_scale: f64,
    /// Idempotent backend teardown (same as `CaptureHandle::stop`).
    pub stop: Option<Box<dyn FnOnce() + Send>>,
}

impl CaptureHandle {
    /// Decompose into owned parts (consumes the handle without stopping —
    /// the caller MUST invoke `parts.stop` or drop the receivers to end the
    /// capture; see [`CaptureParts`]).
    pub fn into_parts(mut self) -> CaptureParts {
        CaptureParts {
            width: self.width,
            height: self.height,
            fps: self.fps,
            frames: std::mem::replace(&mut self.frames, mpsc::channel(1).1),
            audio: self.audio.take(),
            mic: self.mic.take(),
            dropped: self.dropped.clone(),
            notice: self.notice.take(),
            epoch: self.epoch,
            capture_rect: self.capture_rect,
            capture_scale: self.capture_scale,
            stop: self.stop.take(),
        }
    }
}

/// A platform capture backend. Implementations must be `Send + Sync` and cheap
/// to construct; `start` may block briefly while the OS grants the capture.
pub trait CaptureBackend: Send + Sync {
    /// Stable backend id (`"windows-wgc"`, `"macos-sck"`, `"mock"`).
    fn name(&self) -> &'static str;

    /// Can this backend run on the current OS/hardware at all?
    fn is_supported(&self) -> bool;

    /// OS screen-recording permission already granted?
    fn has_permission(&self) -> bool;

    /// Prompt the user for screen-recording permission (may open OS settings).
    fn request_permission(&self) -> Result<()>;

    /// Enumerate capturable sources (displays, windows). Thumbnails are
    /// expensive — pass `include_thumbnails=false` for pickers.
    fn list_sources(&self, include_thumbnails: bool) -> Result<Vec<CaptureSource>>;

    /// Video input devices (cameras). Default: none.
    fn list_devices(&self) -> Result<Vec<CaptureDevice>> {
        Ok(Vec::new())
    }

    /// Audio input devices (microphones). Default: none.
    fn list_microphones(&self) -> Result<Vec<MicrophoneDevice>> {
        Ok(Vec::new())
    }

    /// Begin capture. Returns a handle whose channels stream raw frames/audio.
    /// Implementations must honor `config.crop`/`source_id` and degrade
    /// gracefully (e.g. `notice`) rather than fail on unsupported options.
    fn start(&self, config: &CaptureConfig) -> Result<CaptureHandle>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::MockBackend;
    use crate::model::CaptureConfig;

    /// The R0 contract, exercised end-to-end on the mock backend: enumerate
    /// sources → start → frames stream → stop closes the channel.
    #[tokio::test]
    async fn mock_backend_fulfills_capture_contract() {
        let backend = MockBackend::default();
        assert!(backend.is_supported());
        assert!(backend.has_permission());

        let sources = backend.list_sources(false).unwrap();
        assert_eq!(sources.len(), 2);
        assert!(sources.iter().any(|s| s.is_primary));
        assert!(!sources[0].thumbnail.is_some(), "no thumbnails unless requested");

        let config = CaptureConfig {
            source_id: "display:0".into(),
            fps: 30,
            microphone: true,
            mic_device_id: Some("mic:0".into()),
            ..Default::default()
        };
        let mut handle = backend.start(&config).unwrap();
        assert_eq!((handle.width, handle.height), (320, 180));
        assert!(handle.mic.is_some(), "mic requested → mic channel");
        assert!(handle.audio.is_none(), "no system audio requested");

        let f = tokio::time::timeout(Duration::from_secs(2), handle.frames.recv())
            .await
            .expect("frame within 2s")
            .expect("channel open");
        assert_eq!(f.width, 320);
        assert_eq!(f.bytes_per_row, 320 * 4);
        assert_eq!(f.data.len() as u32, f.bytes_per_row * f.height);

        handle.stop();
        // Producer exits; channel drains then closes.
        let mut closed = false;
        for _ in 0..100 {
            match tokio::time::timeout(Duration::from_millis(50), handle.frames.recv()).await {
                Ok(Some(_)) => continue,
                _ => {
                    closed = true;
                    break;
                }
            }
        }
        assert!(closed, "frames channel closes after stop");
    }

    #[tokio::test]
    async fn mock_backend_system_audio_routes_to_audio_channel() {
        let backend = MockBackend::default();
        let config = CaptureConfig { system_audio: true, ..Default::default() };
        let mut handle = backend.start(&config).unwrap();
        assert!(handle.audio.is_some());
        assert!(handle.mic.is_none());
        handle.stop();
    }

    #[test]
    fn capture_config_defaults() {
        let cfg = CaptureConfig::default();
        assert!(cfg.source_id.is_empty());
        assert!(cfg.crop.is_none());
        assert!(cfg.show_cursor);
        assert!(!cfg.system_audio);
    }
}
