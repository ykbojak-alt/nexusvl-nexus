//! Fake recorder sidecar for tests: same command/event surface as `Sidecar`, no process.
//!
//! `start` queues Started + a few Progress events; `stop` writes a small dummy file into
//! the mock directory and queues Stopped with its metadata — enough to exercise the whole
//! Recorder/commands/library pipeline without a real Capptivo install.

use crate::backend::{CaptureBackend, CaptureHandle, RawAudio, RawFrame};
use crate::model::{
    CaptureConfig, CaptureDevice, CaptureSource, CaptureSourceKind, MicrophoneDevice,
    RecorderCommand, RecorderEvent, Recording, RecordingSpec, Rect,
};
use anyhow::{anyhow, Result};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

pub struct MockSidecar {
    /// Where the fake recording file is written.
    dir: PathBuf,
    events: VecDeque<RecorderEvent>,
    recording: bool,
    spec_seen: Option<RecordingSpec>,
}

impl MockSidecar {
    pub fn new(dir: PathBuf) -> Self {
        MockSidecar { dir, events: VecDeque::new(), recording: false, spec_seen: None }
    }

    pub fn spec_seen(&self) -> Option<&RecordingSpec> {
        self.spec_seen.as_ref()
    }

    async fn handle(&mut self, cmd: &RecorderCommand) -> Result<()> {
        match cmd {
            RecorderCommand::Start { spec } => {
                if self.recording {
                    return Err(anyhow!("recorder(mock): already recording"));
                }
                self.recording = true;
                self.spec_seen = Some(spec.clone());
                let at = now_ms();
                self.events.push_back(RecorderEvent::Started { at });
                for (i, pct) in [10.0, 45.0, 80.0].into_iter().enumerate() {
                    self.events.push_back(RecorderEvent::Progress { pct, note: Some(format!("mock step {}", i + 1)) });
                }
                Ok(())
            }
            RecorderCommand::Stop => {
                if !self.recording {
                    return Err(anyhow!("recorder(mock): nothing is recording"));
                }
                self.recording = false;
                let id = format!("mock-{}", now_ms());
                let path = self.dir.join(format!("{id}.mp4"));
                std::fs::create_dir_all(&self.dir)?;
                // A few hundred KB of plausible-looking bytes; content doesn't matter, only the file existing for import.
                let bytes = vec![0u8; 256 * 1024];
                std::fs::write(&path, &bytes)?;
                self.events.push_back(RecorderEvent::Stopped {
                    recording: Recording {
                        id,
                        path,
                        started_at: now_ms() - 5_000,
                        duration_ms: 5_000,
                        bytes: bytes.len() as u64,
                    },
                });
                Ok(())
            }
        }
    }

    pub async fn next_event(&mut self) -> Result<RecorderEvent> {
        self.events.pop_front().ok_or_else(|| anyhow!("recorder(mock): no pending events"))
    }

    /// Same call shape as `Sidecar::roundtrip`: run the command, return its terminal event.
    pub async fn roundtrip(&mut self, cmd: &RecorderCommand) -> Result<RecorderEvent> {
        self.handle(cmd).await?;
        loop {
            match self.next_event().await? {
                ev @ (RecorderEvent::Started { .. } | RecorderEvent::Stopped { .. } | RecorderEvent::Failed { .. }) => return Ok(ev),
                RecorderEvent::Progress { .. } => continue,
            }
        }
    }
}

// ---------------------------------------------------------------------------
// MockBackend — synthetic CaptureBackend for contract tests and `?mock&rec`.
// Emits a test-pattern frame stream (counter-encoded solid BGRA) at a low fps.
// ---------------------------------------------------------------------------

/// Fake capture backend: two displays, one camera, one mic, synthetic frames.
#[derive(Debug)]
pub struct MockBackend {
    /// Frame size of the synthetic stream.
    pub width: u32,
    pub height: u32,
    /// Stream fps (default 15 — cheap for tests).
    pub fps: u32,
    /// Simulated capture warm-up: sleep this long before the FIRST frame —
    /// reproduces the WGC warm-up that used to drift A/V bases (HIGH-2).
    pub first_frame_delay: Duration,
}

impl MockBackend {
    pub fn new(width: u32, height: u32, fps: u32) -> Self {
        MockBackend { width, height, fps, first_frame_delay: Duration::ZERO }
    }
}

impl Default for MockBackend {
    fn default() -> Self {
        MockBackend { width: 320, height: 180, fps: 15, first_frame_delay: Duration::ZERO }
    }
}

impl CaptureBackend for MockBackend {
    fn name(&self) -> &'static str {
        "mock"
    }

    fn is_supported(&self) -> bool {
        true
    }

    fn has_permission(&self) -> bool {
        true
    }

    fn request_permission(&self) -> Result<()> {
        Ok(())
    }

    fn list_sources(&self, _include_thumbnails: bool) -> Result<Vec<CaptureSource>> {
        Ok(vec![
            CaptureSource {
                id: "display:0".into(),
                kind: CaptureSourceKind::Display,
                title: "Mock Display 1".into(),
                width: self.width,
                height: self.height,
                is_primary: true,
                thumbnail: None,
                available: true,
                availability: crate::permissions::SourceAvailability::Available,
                reason: None,
            },
            CaptureSource {
                id: "display:1".into(),
                kind: CaptureSourceKind::Display,
                title: "Mock Display 2".into(),
                width: self.width * 2,
                height: self.height * 2,
                is_primary: false,
                thumbnail: None,
                available: true,
                availability: crate::permissions::SourceAvailability::Available,
                reason: None,
            },
        ])
    }

    fn list_devices(&self) -> Result<Vec<CaptureDevice>> {
        Ok(vec![CaptureDevice { device_id: "cam:0".into(), label: "Mock Camera".into() }])
    }

    fn list_microphones(&self) -> Result<Vec<MicrophoneDevice>> {
        Ok(vec![MicrophoneDevice { device_id: "mic:0".into(), label: "Mock Mic".into() }])
    }

    fn start(&self, config: &CaptureConfig) -> Result<CaptureHandle> {
        let (tx, rx) = mpsc::channel::<RawFrame>(8);
        let (atx, arx) = mpsc::channel::<RawAudio>(8);
        let stop_flag = Arc::new(AtomicBool::new(false));
        let flag = stop_flag.clone();
        let width = self.width;
        let height = self.height;
        let fps = if config.fps == 0 { self.fps } else { config.fps.min(60) };
        let interval = Duration::from_secs_f64(1.0 / fps.max(1) as f64);
        let frame_bytes = (width * 4) as usize;
        let audio_on = config.microphone || config.system_audio;

        let warmup = self.first_frame_delay;
        tokio::spawn(async move {
            let epoch = std::time::Instant::now();
            let mut n: u64 = 0;
            let mut first = true;
            loop {
                if flag.load(Ordering::Relaxed) {
                    break;
                }
                if first {
                    first = false;
                    if !warmup.is_zero() {
                        tokio::time::sleep(warmup).await;
                    }
                }
                // BGRA test pattern: dark blue field, frame counter in first pixels.
                let mut data = vec![0u8; frame_bytes * height as usize];
                let marker = n.to_le_bytes();
                for px in 0..4.min(width as usize) {
                    let off = px * 4;
                    data[off..off + 4].copy_from_slice(&[
                        marker[(px + n as usize) % 8],
                        0x10,
                        0x80,
                        0xFF,
                    ]);
                }
                let frame = RawFrame {
                    width,
                    height,
                    bytes_per_row: width * 4,
                    data,
                    timestamp: epoch.elapsed(),
                };
                if tx.send(frame).await.is_err() {
                    break; // consumer gone
                }
                if audio_on {
                    // 10ms of silence: 480 frames * 2ch * 4B (f32le).
                    let _ = atx
                        .send(RawAudio {
                            data: vec![0u8; 480 * 2 * 4],
                            sample_rate: 48000,
                            channels: 2,
                            timestamp: epoch.elapsed(),
                        })
                        .await;
                }
                n += 1;
                tokio::time::sleep(interval).await;
            }
        });

        let mut handle = CaptureHandle::new(width, height, fps, rx, Default::default(), {
            let flag = stop_flag.clone();
            Box::new(move || flag.store(true, Ordering::Relaxed))
        });
        // One synthetic audio stream: routed to `mic` when the microphone was
        // requested, else to `audio` (system audio). Real backends emit both.
        if config.microphone {
            handle.mic = Some(arx);
        } else if config.system_audio {
            handle.audio = Some(arx);
        }
        // Synthetic geometry so the R3 cursor-track path is exercisable in
        // tests: origin at (0,0), full frame size.
        handle.capture_rect = Some(Rect { x: 0.0, y: 0.0, w: width as f64, h: height as f64 });
        handle.notice = Some("mock backend: synthetic frames".into());
        Ok(handle)
    }
}
