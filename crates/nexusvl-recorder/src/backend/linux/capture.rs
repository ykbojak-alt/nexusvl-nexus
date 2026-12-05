// Portions derived from ObsLite (MIT), Copyright its authors.
// https://github.com/25Dark25/ObsLite — see THIRD_PARTY_NOTICES.md.
// backend/linux/capture.rs in NexusVL (AGPL-3.0-or-later).

//! Linux portal capture backend (W-L1): xdg-desktop-portal ScreenCast →
//! PipeWire fd → GStreamer `pipewiresrc` → `appsink` → [`RawFrame`]s.
//!
//! Ported from ObsLite `src/linux/{portal,capture}.rs` (MIT), adapted to the
//! [`CaptureBackend`] contract: BGRA frames on a bounded channel, epoch-
//! relative timestamps, crop applied as row slices, graceful degradation via
//! `notice` instead of failure.
//!
//! Video (portal ScreenCast) + audio (pulsesrc system/mic, W-L2).
//! Camera: `list_devices` reports portal presence (W-L3 safe subset);
//! the capture lane itself needs a v2 ingest path (our camera input is
//! file-based) — backlog, see `camera.rs`.

use super::{audio, camera, portal};
use crate::backend::{CaptureBackend, CaptureHandle, RawAudio, RawFrame};
use crate::model::{CaptureConfig, CaptureSource, CaptureSourceKind, MicrophoneDevice, CaptureDevice, Rect};
use crate::permissions::SourceAvailability;
use anyhow::{anyhow, bail, Result};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use gstreamer_video as gst_video;
use std::os::fd::AsRawFd;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Frame channel bound: ~8 frames ≈ 260 ms at 30 fps (same as WGC).
const FRAME_CHANNEL_CAP: usize = 8;

/// How long a granted portal stream may take to deliver its first frame
/// before `start` gives up (a broken PipeWire, not a slow user — the portal
/// picker itself is unbounded and happens before this window).
const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(30);

/// Linux portal capture backend. Stateless — safe to share; each `start`
/// spawns its own portal session + GStreamer pipeline on a worker thread.
#[derive(Debug, Default)]
pub struct LinuxBackend;

impl LinuxBackend {
    pub fn new() -> Self {
        LinuxBackend
    }
}

impl CaptureBackend for LinuxBackend {
    fn name(&self) -> &'static str {
        "linux-portal"
    }

    fn is_supported(&self) -> bool {
        gst::init().is_ok() && gst::ElementFactory::find("pipewiresrc").is_some()
    }

    fn has_permission(&self) -> bool {
        // The portal picker IS the consent and is always available; there is
        // no standing OS screen-recording grant to check (W-L1).
        true
    }

    fn request_permission(&self) -> Result<()> {
        // Nothing to request ahead of time — consent happens inside the
        // portal dialog at `start`.
        Ok(())
    }

    fn list_sources(&self, _include_thumbnails: bool) -> Result<Vec<CaptureSource>> {
        // The portal lets the user choose the screen or window at record
        // time, so pre-consent enumeration is impossible by design — one
        // synthetic source whose availability tells the UI a picker will
        // appear (permissions.rs already models `RequiresPicker` for Linux).
        Ok(vec![CaptureSource {
            id: "portal:0".into(),
            kind: CaptureSourceKind::Display,
            title: "Screen or window".into(),
            width: 0,
            height: 0,
            is_primary: true,
            thumbnail: None,
            available: true,
            availability: SourceAvailability::RequiresPicker,
            reason: Some(
                "the portal picker chooses the screen or window when recording starts".into(),
            ),
        }])
    }

    fn list_devices(&self) -> Result<Vec<CaptureDevice>> {
        // W-L3 safe subset: presence-only via the Camera portal's read-only
        // IsPresent (never prompts). One default-camera entry mirrors the
        // pre-consent contract ObsLite uses; real node enumeration arrives
        // with the capture lane (backlog — see camera.rs).
        Ok(if camera::present() {
            vec![CaptureDevice {
                device_id: String::new(),
                label: "Camera".into(),
            }]
        } else {
            Vec::new()
        })
    }

    fn list_microphones(&self) -> Result<Vec<MicrophoneDevice>> {
        audio::list_microphones()
    }

    fn start(&self, config: &CaptureConfig) -> Result<CaptureHandle> {
        gst::init().map_err(|e| anyhow!("gstreamer init: {e}"))?;
        if gst::ElementFactory::find("pipewiresrc").is_none() {
            bail!("pipewiresrc element not found — install the PipeWire GStreamer plugin (e.g. gstreamer1.0-pipewire)");
        }
        let epoch = Instant::now();
        let (tx, rx) = mpsc::channel::<RawFrame>(FRAME_CHANNEL_CAP);
        let dropped = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let asking = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<Ready, String>>();

        let fps = if config.fps > 0 { config.fps } else { 30 };
        let crop = config.crop;
        let show_cursor = config.show_cursor;

        // Audio lanes (W-L2): independent of the portal — they start now and
        // simply buffer/drop until the picker is answered. A lane that fails
        // to spawn degrades to a notice, never fails the recording.
        let mut audio = None;
        let mut mic = None;
        let mut audio_guards = Vec::new();
        let mut notes = vec!["Linux portal capture (xdg-desktop-portal + PipeWire)".to_string()];
        if config.system_audio {
            match audio::start_system(epoch) {
                Ok((rx, guard)) => {
                    audio = Some(rx);
                    audio_guards.push(guard);
                }
                Err(e) => notes.push(format!("system audio unavailable: {e}")),
            }
        }
        if config.microphone {
            match audio::start_mic(epoch, config.mic_device_id.as_deref()) {
                Ok((rx, guard)) => {
                    mic = Some(rx);
                    audio_guards.push(guard);
                }
                Err(e) => notes.push(format!("microphone unavailable: {e}")),
            }
        }
        let notice = Some(notes.join("; "));

        let thread = {
            let (tx, dropped, stop, asking) =
                (tx.clone(), dropped.clone(), stop.clone(), asking.clone());
            thread::Builder::new()
                .name("portal-capture".into())
                .spawn(move || {
                    run(Worker {
                        tx,
                        dropped,
                        epoch,
                        stop,
                        asking,
                        ready: ready_tx,
                        crop,
                        show_cursor,
                        fps,
                    });
                })
                .map_err(|e| anyhow!("capture thread spawn: {e}"))?
        };

        // Phase 1: the portal picker. Unbounded — the user may take their
        // time; this runs on the blocking pool via the pipeline's
        // spawn_blocking wrapper, never on an async worker.
        match ready_rx.recv() {
            Ok(Ok(Ready::Portal)) => {}
            Ok(Ok(Ready::Size(w, h))) => {
                return Ok(build_handle(
                    w, h, fps, rx, dropped, epoch, stop, asking, thread,
                    audio, mic, audio_guards, notice,
                ));
            }
            Ok(Err(e)) => {
                shutdown(&stop, &asking, thread);
                bail!("{e}");
            }
            Err(_) => {
                shutdown(&stop, &asking, thread);
                bail!("capture thread ended before the portal granted the stream");
            }
        }

        // Phase 2: first frame → real output dimensions (crop-aware).
        let (width, height) = match ready_rx.recv_timeout(FIRST_FRAME_TIMEOUT) {
            Ok(Ok(Ready::Size(w, h))) => (w, h),
            Ok(Ok(Ready::Portal)) => unreachable!("duplicate portal grant"),
            Ok(Err(e)) => {
                shutdown(&stop, &asking, thread);
                bail!("{e}");
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                shutdown(&stop, &asking, thread);
                bail!("portal stream produced no frames");
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                shutdown(&stop, &asking, thread);
                bail!("capture thread ended before the first frame");
            }
        };

        Ok(build_handle(
            width, height, fps, rx, dropped, epoch, stop, asking, thread,
            audio, mic, audio_guards, notice,
        ))
    }
}

fn build_handle(
    width: u32,
    height: u32,
    fps: u32,
    rx: mpsc::Receiver<RawFrame>,
    dropped: Arc<AtomicU64>,
    epoch: Instant,
    stop: Arc<AtomicBool>,
    asking: Arc<AtomicBool>,
    thread: JoinHandle<()>,
    audio: Option<mpsc::Receiver<RawAudio>>,
    mic: Option<mpsc::Receiver<RawAudio>>,
    audio_guards: Vec<audio::AudioGuard>,
    notice: Option<String>,
) -> CaptureHandle {
    let mut handle = CaptureHandle::new(
        width,
        height,
        fps,
        rx,
        dropped,
        Box::new(move || {
            stop.store(true, Ordering::SeqCst);
            // Joining while the worker sits in the portal picker would block
            // the caller for as long as the user thinks — skip the join then;
            // the thread exits on its own once the portal answers (ObsLite
            // `halt` semantics).
            if !asking.load(Ordering::SeqCst) {
                let _ = thread.join();
            }
            // Audio lane guards stop their gst threads on drop.
            drop(audio_guards);
        }) as Box<dyn FnOnce() + Send>,
    );
    handle.epoch = epoch;
    handle.audio = audio;
    handle.mic = mic;
    handle.notice = notice;
    handle
}

/// Error-path teardown before the handle exists: flag stop and join unless
/// the worker is inside the portal dialog.
fn shutdown(stop: &Arc<AtomicBool>, asking: &Arc<AtomicBool>, thread: JoinHandle<()>) {
    stop.store(true, Ordering::SeqCst);
    if !asking.load(Ordering::SeqCst) {
        let _ = thread.join();
    }
}

/// Startup messages from the worker to `start`.
enum Ready {
    /// The portal granted the stream (fd+node in hand, pipeline not yet up).
    Portal,
    /// First valid frame arrived; carries the OUTPUT size after crop.
    Size(u32, u32),
}

struct Worker {
    tx: mpsc::Sender<RawFrame>,
    dropped: Arc<AtomicU64>,
    epoch: Instant,
    stop: Arc<AtomicBool>,
    asking: Arc<AtomicBool>,
    ready: std::sync::mpsc::Sender<Result<Ready, String>>,
    crop: Option<Rect>,
    show_cursor: bool,
    fps: u32,
}

fn run(worker: Worker) {
    let handler = Arc::new(Mutex::new(Handler::new(
        worker.tx.clone(),
        worker.dropped.clone(),
        worker.epoch,
        &worker.ready,
        worker.crop,
    )));

    // Portal phase — may block on the user's picker answer.
    worker.asking.store(true, Ordering::SeqCst);
    if worker.stop.load(Ordering::SeqCst) {
        return;
    }
    let cast = match portal::start(worker.show_cursor) {
        Ok(c) => c,
        Err(e) => {
            let _ = worker.ready.send(Err(e));
            return;
        }
    };
    worker.asking.store(false, Ordering::SeqCst);
    if worker.stop.load(Ordering::Acquire) {
        return; // `cast` drops → portal session closed
    }
    let _ = worker.ready.send(Ok(Ready::Portal));

    // Stream phase: BGRx/BGRA/RGBx/RGBA passthrough first (zero-copy into our
    // copy anyway), `videoconvert`→BGRA fallback for desktops that offer none.
    let frames_before = handler.lock().unwrap().frames_seen;
    let result = match stream_as(&cast, &handler, &worker.stop, worker.fps, Frames::AsIs) {
        Err(e)
            if !worker.stop.load(Ordering::Acquire)
                && handler.lock().unwrap().frames_seen == frames_before =>
        {
            stream_as(&cast, &handler, &worker.stop, worker.fps, Frames::Converted)
                .map_err(|e2| format!("{e}; converted fallback also failed: {e2}"))
        }
        other => other,
    };
    if let Err(e) = result {
        let mut h = handler.lock().unwrap();
        if !h.size_sent {
            h.size_sent = true;
            let _ = worker.ready.send(Err(e));
        }
    }
}

/// How PipeWire hands frames over.
#[derive(Clone, Copy)]
enum Frames {
    /// In memory, in a format used as it is.
    AsIs,
    /// In memory, converted to BGRA.
    Converted,
}

/// Shared per-frame state, also touched by the appsink callback.
struct Handler {
    tx: mpsc::Sender<RawFrame>,
    dropped: Arc<AtomicU64>,
    epoch: Instant,
    ready: std::sync::mpsc::Sender<Result<Ready, String>>,
    /// Config crop in source coords; resolved to frame px on first frame.
    crop_pending: Option<Rect>,
    /// Resolved pixel crop `(x, y, w, h)`; `None` = full frame.
    crop_px: Option<(u32, u32, u32, u32)>,
    /// Whether the output size was already reported to `start`.
    size_sent: bool,
    frames_seen: u64,
}

impl Handler {
    fn new(
        tx: mpsc::Sender<RawFrame>,
        dropped: Arc<AtomicU64>,
        epoch: Instant,
        ready: &std::sync::mpsc::Sender<Result<Ready, String>>,
        crop: Option<Rect>,
    ) -> Self {
        Handler {
            tx,
            dropped,
            epoch,
            ready: ready.clone(),
            crop_pending: crop,
            crop_px: None,
            size_sent: false,
            frames_seen: 0,
        }
    }

    fn on_frame(&mut self, sample: &gst::Sample) -> Result<(), String> {
        let (Some(buffer), Some(size)) = (sample.buffer(), frame_size(sample)) else {
            return Ok(());
        };
        // PipeWire before 1.4 hands on empty buffers, flagged corrupted (GNOME
        // sends them when only the pointer moved): they hold no picture, and
        // reading one past its end panicked in ObsLite — skip them.
        if buffer.flags().contains(gst::BufferFlags::CORRUPTED) {
            return Ok(());
        }
        let Some((offset, stride)) = rows(&buffer, size) else {
            return Ok(());
        };
        let red_first = is_red_first(sample);

        // First valid frame resolves the crop and reports the output size.
        if !self.size_sent {
            let (w, h) = size;
            let crop_px = match self.crop_pending {
                Some(c) => crop_to_pixels(&c, w, h, 1.0)?,
                None => None,
            };
            let (ow, oh) = crop_px.map(|(_, _, cw, ch)| (cw, ch)).unwrap_or(size);
            self.crop_px = crop_px;
            self.size_sent = true;
            let _ = self.ready.send(Ok(Ready::Size(ow, oh)));
        }

        let map = buffer.map_readable().map_err(|e| e.to_string())?;
        let data = map.as_slice();
        let (w, h) = size;
        let (ox, oy, cw, ch) = self.crop_px.unwrap_or((0, 0, w, h));
        let mut out = Vec::with_capacity(cw as usize * ch as usize * 4);
        for y in 0..ch as usize {
            let src = offset + (oy as usize + y) * stride + ox as usize * 4;
            let end = src + cw as usize * 4;
            if end > data.len() {
                break;
            }
            out.extend_from_slice(&data[src..end]);
        }
        out.resize(cw as usize * ch as usize * 4, 0);
        if red_first {
            // RGBx/RGBA → BGRA: swap the R and B bytes of every pixel.
            for px in out.chunks_exact_mut(4) {
                px.swap(0, 2);
            }
        }
        self.frames_seen += 1;
        let f = RawFrame {
            width: cw,
            height: ch,
            bytes_per_row: cw * 4,
            data: out,
            timestamp: self.epoch.elapsed(),
        };
        // Bounded channel: drop newest on overflow, count it — never block
        // the streaming thread (same rule as WGC).
        match self.tx.try_send(f) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(_))
            | Err(mpsc::error::TrySendError::Closed(_)) => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
            }
        }
        Ok(())
    }
}

/// Whether the desktop sent red first (RGBx or RGBA) rather than blue
/// (BGRx or BGRA).
fn is_red_first(sample: &gst::Sample) -> bool {
    let format = sample
        .caps()
        .and_then(|c| c.structure(0))
        .and_then(|s| s.get::<&str>("format").ok());
    format.is_some_and(|f| f.starts_with("RGB"))
}

fn frame_size(sample: &gst::Sample) -> Option<(u32, u32)> {
    let s = sample.caps()?.structure(0)?;
    Some((
        s.get::<i32>("width").ok()? as u32,
        s.get::<i32>("height").ok()? as u32,
    ))
}

/// Where a picture of `size` has its rows in `buffer`: (offset of the first
/// row, bytes to the next). The desktop says so with the buffer (`VideoMeta`):
/// rows may be padded, or start further in. Without that they fill it evenly.
/// `None` if they are not all in it. (Ported from ObsLite `rows`.)
fn rows(buffer: &gst::BufferRef, (width, height): (u32, u32)) -> Option<(usize, usize)> {
    let (offset, stride) = match buffer.meta::<gst_video::VideoMeta>() {
        Some(meta) => (
            usize::try_from(*meta.offset().first()?).ok()?,
            usize::try_from(*meta.stride().first()?).ok()?,
        ),
        None => (0, buffer.size() / height.max(1) as usize),
    };
    let row = width as usize * 4;
    let end = offset
        .checked_add(stride.checked_mul((height as usize).checked_sub(1)?)?)?
        .checked_add(row)?;
    (stride >= row && end <= buffer.size()).then_some((offset, stride))
}

/// Convert a source-coordinate crop rect into an integer pixel rect inside the
/// `src_w × src_h` frame (portal streams arrive at scale 1.0), clamped to the
/// source bounds. `None` when the crop covers the whole frame. Same math as
/// the WGC backend's `crop_to_pixels`.
fn crop_to_pixels(
    crop: &Rect,
    src_w: u32,
    src_h: u32,
    scale: f64,
) -> Result<Option<(u32, u32, u32, u32)>, String> {
    if !(crop.w.is_finite() && crop.h.is_finite() && crop.w > 0.0 && crop.h > 0.0) {
        return Err("invalid capture crop".into());
    }
    let x = (crop.x * scale).round();
    let y = (crop.y * scale).round();
    let w = (crop.w * scale).round().max(1.0);
    let h = (crop.h * scale).round().max(1.0);
    if x + w <= 0.0 || x >= src_w as f64 || y + h <= 0.0 || y >= src_h as f64 {
        return Err("capture crop is fully outside the source".into());
    }
    let x0 = x.floor().max(0.0);
    let y0 = y.floor().max(0.0);
    let x1 = (x + w).ceil().min(src_w as f64);
    let y1 = (y + h).ceil().min(src_h as f64);
    if x1 <= x0 || y1 <= y0 {
        return Err("capture crop is empty after clamping".into());
    }
    let r = (x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32);
    if r == (0, 0, src_w, src_h) {
        return Ok(None);
    }
    Ok(Some(r))
}

/// Runs the pipeline for one portal session until asked to stop or the stream
/// ends. (Ported from ObsLite `stream_as` + `watch`.)
fn stream_as(
    cast: &portal::Cast,
    handler: &Arc<Mutex<Handler>>,
    stop: &AtomicBool,
    fps: u32,
    how: Frames,
) -> Result<(), String> {
    // A desktop may send frames at the display's refresh rate even for a
    // still picture: no more than the session uses are copied.
    let (before, after) = match how {
        Frames::AsIs => (
            "! video/x-raw,format=(string){BGRx,BGRA,RGBx,RGBA} ".to_owned(),
            String::new(),
        ),
        Frames::Converted => (
            String::new(),
            "! videoconvert ! video/x-raw,format=BGRA ".to_owned(),
        ),
    };
    let pipeline = gst::parse::launch(&format!(
        "pipewiresrc fd={fd} path={node} do-timestamp=true keepalive-time=1000 {before}! videorate max-rate={fps} \
         {after}! appsink name=sink max-buffers=2 drop=true sync=false",
        fd = cast.fd.as_raw_fd(),
        node = cast.node,
        fps = fps.max(1),
    ))
    .map_err(|e| e.to_string())?
    .downcast::<gst::Pipeline>()
    .map_err(|_| "not a pipeline".to_owned())?;
    let sink = pipeline
        .by_name("sink")
        .and_then(|e| e.downcast::<gst_app::AppSink>().ok())
        .ok_or("no sink")?;
    let frames = handler.clone();
    sink.set_callbacks(
        gst_app::AppSinkCallbacks::builder()
            .new_sample(move |sink| {
                let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                let mut handler = frames.lock().unwrap();
                match handler.on_frame(&sample) {
                    Ok(()) => Ok(gst::FlowSuccess::Ok),
                    Err(_) => Err(gst::FlowError::Error),
                }
            })
            .build(),
    );
    let result = watch(&pipeline, stop);
    let _ = pipeline.set_state(gst::State::Null);
    result
}

/// Plays a capture pipeline until asked to stop or the stream ends.
fn watch(pipeline: &gst::Pipeline, stop: &AtomicBool) -> Result<(), String> {
    play(pipeline)?;
    let bus = pipeline.bus().ok_or("no bus")?;
    while !stop.load(Ordering::Acquire) {
        let Some(message) = bus.timed_pop_filtered(
            gst::ClockTime::from_mseconds(100),
            &[gst::MessageType::Eos, gst::MessageType::Error],
        ) else {
            continue;
        };
        if let gst::MessageView::Error(e) = message.view() {
            return Err(e.error().to_string());
        }
        // End of stream: the window was closed, sharing was stopped from the
        // desktop, or the portal went away.
        break;
    }
    Ok(())
}

/// `set_state(Playing)` plus an immediate bus-error check — a pipeline that
/// fails keeps taking buffers without complaint, so this is how the failure
/// is noticed. (Ported from ObsLite `encoder::play`/`posted_error`.)
fn play(pipeline: &gst::Pipeline) -> Result<(), String> {
    if pipeline.set_state(gst::State::Playing).is_ok() {
        return Ok(());
    }
    let message = posted_error(pipeline);
    let _ = pipeline.set_state(gst::State::Null);
    Err(message.unwrap_or_else(|| "failed to start pipeline".to_owned()))
}

fn posted_error(pipeline: &gst::Pipeline) -> Option<String> {
    let message = pipeline.bus()?.pop_filtered(&[gst::MessageType::Error])?;
    match message.view() {
        gst::MessageView::Error(e) => Some(e.error().to_string()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// W-L1 contract shape: one synthetic picker source, honest permission
    /// model, empty audio/device lists (W-L2/W-L3). `is_supported` is called
    /// but not asserted — it honestly reflects the host's GStreamer plugins.
    #[test]
    fn linux_backend_contract_shape() {
        let b = LinuxBackend::new();
        assert_eq!(b.name(), "linux-portal");
        let _ = b.is_supported();
        assert!(b.has_permission(), "portal picker is always available");
        assert!(b.request_permission().is_ok());

        let sources = b.list_sources(false).unwrap();
        assert_eq!(sources.len(), 1);
        assert_eq!(sources[0].id, "portal:0");
        assert_eq!(sources[0].availability, SourceAvailability::RequiresPicker);
        assert!(sources[0].available);
        assert!(sources[0].reason.is_some());

        // Camera presence needs a live portal — call it but don't assert
        // (headless CI has none → empty; a dev box may report one).
        let _ = b.list_devices();
        // Mic enumeration needs a live PulseAudio/PipeWire server — call it
        // but don't assert emptiness (a dev box may have real devices).
        let _ = b.list_microphones();
    }

    /// Crop math mirrors the WGC backend: scale, clamp, full-frame passthrough.
    #[test]
    fn crop_to_pixels_scales_clamps_and_rejects() {
        let r = |x: f64, y: f64, w: f64, h: f64| Rect { x, y, w, h };
        assert_eq!(
            crop_to_pixels(&r(100.0, 50.0, 200.0, 100.0), 1920, 1080, 1.0).unwrap(),
            Some((100, 50, 200, 100))
        );
        assert_eq!(
            crop_to_pixels(&r(1800.0, 1000.0, 500.0, 500.0), 1920, 1080, 1.0).unwrap(),
            Some((1800, 1000, 120, 80))
        );
        assert_eq!(
            crop_to_pixels(&r(0.0, 0.0, 1920.0, 1080.0), 1920, 1080, 1.0).unwrap(),
            None
        );
        assert!(crop_to_pixels(&r(0.0, 0.0, 0.0, 100.0), 1920, 1080, 1.0).is_err());
        assert!(crop_to_pixels(&r(5000.0, 5000.0, 100.0, 100.0), 1920, 1080, 1.0).is_err());
    }
}
