//! WGC (Windows.Graphics.Capture) video backend — windows-capture 2.x.
//!
//! Ported from the proven CODEX PoC (`rec-sync-reference/main.rs`):
//! `GraphicsCaptureApiHandler` on a `Monitor`/`Window`, `Frame::buffer()` →
//! `as_nopadding_buffer()` (unpadded BGRA) → bounded channel as `RawFrame`
//! timestamped against the capture epoch.
//!
//! Uses `start_free_threaded` (the capture thread runs its own message loop —
//! `start()` would block the caller). The returned `CaptureControl` is owned by
//! the handle's stop closure; `stop()` posts WM_QUIT and joins the thread.
//!
//! Source ids: `"display:<index>"` (Monitor::enumerate order) and
//! `"window:<index>"` (Window::enumerate order). Indices are session-stable
//! enough for R1; a persistent HWND-based id is a later refinement.

use crate::backend::{CaptureBackend, CaptureHandle, RawFrame};
use crate::model::{CaptureConfig, CaptureDevice, CaptureSource, CaptureSourceKind, MicrophoneDevice};
use anyhow::{anyhow, bail, Result};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::mpsc;
use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::monitor::Monitor;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
    GraphicsCaptureItemType, MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
};
use windows_capture::window::Window;

/// Frame channel bound: ~8 frames ≈ 260 ms at 30 fps (ARCH §3.2).
const FRAME_CHANNEL_CAP: usize = 8;

/// WGC capture backend. Stateless — safe to share; each `start` spawns its
/// own capture session.
#[derive(Debug, Default)]
pub struct WgcBackend;

impl WgcBackend {
    pub fn new() -> Self {
        WgcBackend
    }
}

impl CaptureBackend for WgcBackend {
    fn name(&self) -> &'static str {
        "windows-wgc"
    }

    fn is_supported(&self) -> bool {
        true // compiled only on Windows with the feature
    }

    fn has_permission(&self) -> bool {
        true // Windows has no screen-recording permission gate
    }

    fn request_permission(&self) -> Result<()> {
        Ok(())
    }

    fn list_sources(&self, _include_thumbnails: bool) -> Result<Vec<CaptureSource>> {
        let mut out = Vec::new();
        for (i, m) in Monitor::enumerate()
            .map_err(|e| anyhow!("monitor enumerate: {e}"))?
            .into_iter()
            .enumerate()
        {
            out.push(CaptureSource {
                id: format!("display:{i}"),
                kind: CaptureSourceKind::Display,
                title: m.name().unwrap_or_else(|_| format!("Display {i}")),
                width: m.width().unwrap_or(0),
                height: m.height().unwrap_or(0),
                is_primary: i == 0,
                thumbnail: None, // thumbnails are expensive; R1 leaves them empty
            });
        }
        for (i, w) in Window::enumerate()
            .map_err(|e| anyhow!("window enumerate: {e}"))?
            .into_iter()
            .enumerate()
        {
            let title = w.title().unwrap_or_else(|_| format!("Window {i}"));
            if title.trim().is_empty() {
                continue; // untitled shell windows make useless sources
            }
            out.push(CaptureSource {
                id: format!("window:{i}"),
                kind: CaptureSourceKind::Window,
                title,
                width: w.width().unwrap_or(0).max(0) as u32,
                height: w.height().unwrap_or(0).max(0) as u32,
                is_primary: false,
                thumbnail: None,
            });
        }
        Ok(out)
    }

    fn list_devices(&self) -> Result<Vec<CaptureDevice>> {
        Ok(Vec::new()) // camera PiP is R3+
    }

    fn list_microphones(&self) -> Result<Vec<MicrophoneDevice>> {
        crate::backend::windows::audio::list_microphones()
    }

    fn start(&self, config: &CaptureConfig) -> Result<CaptureHandle> {
        let epoch = Instant::now();
        let (tx, rx) = mpsc::channel::<RawFrame>(FRAME_CHANNEL_CAP);
        let dropped = Arc::new(AtomicU64::new(0));

        let item = resolve_source(&config.source_id)?;
        let (width, height) = item_size(&item)?;

        // cpal audio: loopback (system) + mic, timestamped vs the same epoch.
        let mut audio = None;
        let mut mic = None;
        let mut audio_guards = Vec::new();
        if config.system_audio {
            let (arx, guard) = crate::backend::windows::audio::start_loopback(epoch)?;
            audio = Some(arx);
            audio_guards.push(guard);
        }
        if config.microphone {
            let (mrx, guard) = crate::backend::windows::audio::start_mic(epoch)?;
            mic = Some(mrx);
            audio_guards.push(guard);
        }

        let flags = CaptureFlags { tx, dropped: dropped.clone(), epoch, width, height };
        let control = match item {
            CaptureItem::Monitor(m) => start_wgc(m, flags)?,
            CaptureItem::Window(w) => start_wgc(w, flags)?,
        };

        let mut handle = CaptureHandle::new(
            width,
            height,
            if config.fps > 0 { config.fps } else { 30 },
            rx,
            dropped,
            {
                Box::new(move || {
                    // cpal streams die with the closure; WGC thread is joined.
                    let _ = control.stop();
                    drop(audio_guards);
                }) as Box<dyn FnOnce() + Send>
            },
        );
        handle.audio = audio;
        handle.mic = mic;
        handle.epoch = epoch;
        if config.crop.is_some() {
            handle.notice = Some("crop is applied by the encoder stage (R1.1)".into());
        }
        Ok(handle)
    }
}

enum CaptureItem {
    Monitor(Monitor),
    Window(Window),
}

fn item_size(item: &CaptureItem) -> Result<(u32, u32)> {
    match item {
        CaptureItem::Monitor(m) => Ok((m.width()?, m.height()?)),
        CaptureItem::Window(w) => {
            let r = w.rect()?;
            Ok(((r.right - r.left).max(0) as u32, (r.bottom - r.top).max(0) as u32))
        }
    }
}

/// Map `"display:<i>"` / `"window:<i>"` / `""` (primary display) to an item.
fn resolve_source(source_id: &str) -> Result<CaptureItem> {
    let id = source_id.trim();
    if id.is_empty() || id == "display:0" {
        return Ok(CaptureItem::Monitor(Monitor::primary().map_err(|e| anyhow!("primary monitor: {e}"))?));
    }
    if let Some(rest) = id.strip_prefix("display:") {
        let i: usize = rest.parse().map_err(|_| anyhow!("bad display id '{id}'"))?;
        return Ok(CaptureItem::Monitor(Monitor::from_index(i).map_err(|e| anyhow!("display {i}: {e}"))?));
    }
    if let Some(rest) = id.strip_prefix("window:") {
        let i: usize = rest.parse().map_err(|_| anyhow!("bad window id '{id}'"))?;
        let w = Window::enumerate()
            .map_err(|e| anyhow!("window enumerate: {e}"))?
            .into_iter()
            .nth(i)
            .ok_or_else(|| anyhow!("window index {i} out of range"))?;
        return Ok(CaptureItem::Window(w));
    }
    // Unknown scheme → try a window title match, then fail.
    if let Ok(w) = Window::from_name(id) {
        return Ok(CaptureItem::Window(w));
    }
    bail!("unsupported capture source '{id}'")
}

/// Flags shared with the WGC handler (runs on the capture thread).
struct CaptureFlags {
    tx: mpsc::Sender<RawFrame>,
    dropped: Arc<AtomicU64>,
    epoch: Instant,
    width: u32,
    height: u32,
}

struct WgcHandler {
    flags: CaptureFlags,
}

impl GraphicsCaptureApiHandler for WgcHandler {
    type Flags = CaptureFlags;
    type Error = anyhow::Error;

    fn new(ctx: Context<Self::Flags>) -> Result<Self, Self::Error> {
        Ok(WgcHandler { flags: ctx.flags })
    }

    fn on_frame_arrived(&mut self, frame: &mut Frame, _control: InternalCaptureControl) -> Result<(), Self::Error> {
        let mut buf = Vec::new();
        let fb = frame.buffer()?;
        let raw = fb.as_nopadding_buffer(&mut buf);
        let f = RawFrame {
            width: self.flags.width,
            height: self.flags.height,
            bytes_per_row: self.flags.width * 4,
            data: raw.to_vec(),
            timestamp: self.flags.epoch.elapsed(),
        };
        // Bounded channel: drop newest on overflow, count it — never block
        // the capture thread (ARCH §3.2).
        match self.flags.tx.try_send(f) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(_)) | Err(mpsc::error::TrySendError::Closed(_)) => {
                self.flags.dropped.fetch_add(1, Ordering::Relaxed);
            }
        }
        Ok(())
    }

    fn on_closed(&mut self) -> Result<(), Self::Error> {
        Ok(())
    }
}

/// Start WGC on its own thread; returns the control handle for teardown.
/// `CaptureControl` is `Send` (owns a JoinHandle + Arc state).
fn start_wgc<T>(item: T, flags: CaptureFlags) -> Result<windows_capture::capture::CaptureControl<WgcHandler, anyhow::Error>>
where
    T: TryInto<GraphicsCaptureItemType> + Send + 'static,
    T::Error: std::fmt::Display,
{
    let settings = Settings::new(
        item,
        CursorCaptureSettings::WithoutCursor, // cursor compositing is R3
        DrawBorderSettings::WithoutBorder,
        SecondaryWindowSettings::Default,
        MinimumUpdateIntervalSettings::Default,
        DirtyRegionSettings::Default,
        ColorFormat::Bgra8,
        flags,
    );
    WgcHandler::start_free_threaded(settings).map_err(|e| anyhow!("wgc start: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::encoder::find_ffmpeg;
    use crate::model::RecordingSpec;
    use crate::pipeline::NativePipeline;
    use std::sync::Arc;
    use std::time::Duration;

    /// Real WGC smoke: 800 ms of the primary display through the full
    /// pipeline → MP4. Ignored by default (needs a display + session 1);
    /// run with `cargo test -p nexusvl-recorder --features wgc-capture
    /// -- --ignored wgc_smoke`.
    #[tokio::test]
    #[ignore]
    async fn wgc_smoke_records_mp4() {
        let ffmpeg = find_ffmpeg().expect("ffmpeg required for smoke test");
        let dir = tempfile::tempdir().unwrap();
        let backend = Arc::new(WgcBackend::new());
        let sources = backend.list_sources(false).unwrap();
        assert!(!sources.is_empty(), "at least one display");
        let pipeline = NativePipeline::new(backend, ffmpeg);
        let session = pipeline
            .start(&RecordingSpec { fps: 30, ..Default::default() }, dir.path())
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(800)).await;
        let rec = session.stop().await.unwrap();
        assert!(rec.path.is_file() && rec.bytes > 1_000);
        eprintln!("wgc smoke: {} bytes → {}", rec.bytes, rec.path.display());
    }
}
