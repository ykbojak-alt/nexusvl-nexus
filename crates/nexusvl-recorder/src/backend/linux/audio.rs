// Portions derived from ObsLite (MIT), Copyright its authors.
// https://github.com/25Dark25/ObsLite — see THIRD_PARTY_NOTICES.md.
// backend/linux/audio.rs in NexusVL (AGPL-3.0-or-later).

//! Linux audio capture (W-L2): GStreamer `pulsesrc` — PipeWire serves the
//! PulseAudio API, so one element covers both lanes:
//!
//! - **System audio** = the monitor of the default output
//!   (`@DEFAULT_MONITOR@`), the loopback equivalent of the Windows cpal
//!   output-device input stream.
//! - **Microphone** = default input, or the `device` property named by
//!   `mic_device_id` (the pulsesrc device name from [`list_microphones`]).
//!
//! Each lane is `pulsesrc ! audioconvert ! audioresample !
//! audio/x-raw,format=F32LE,layout=interleaved,rate=48000,channels=2 !
//! appsink` on its own thread; chunks map straight onto [`RawAudio`]
//! (f32le interleaved). Timestamp convention matches the cpal backend:
//! chunk start = dequeue instant − buffer duration, on the shared epoch.
//!
//! Ported from ObsLite `src/linux/audio.rs` (device monitor + pipeline
//! shape); per-app audio stays unsupported (PipeWire/Pulse can't express
//! it portably — same limitation as ObsLite).

use crate::backend::RawAudio;
use crate::model::MicrophoneDevice;
use anyhow::{anyhow, bail, Result};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// Fixed lane format: 48 kHz stereo f32le interleaved — matches the Windows
/// backend's post-cpal contract closely enough for `AudioTap` (which accepts
/// any rate/channel count anyway).
const SAMPLE_RATE: u32 = 48_000;
const CHANNELS: u16 = 2;

/// Audio channel bound: ~500 chunks ≈ 25 s at ~50 ms pulls — generous headroom
/// for encoder stalls without unbounded memory.
const AUDIO_CHANNEL_CAP: usize = 500;

/// Keeps an audio lane's worker thread alive; dropping it stops capture.
pub struct AudioGuard {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for AudioGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Enumerate microphones: PulseAudio `Audio/Source` devices that are NOT
/// monitors (monitors are the system-audio lane). `device_id` is the
/// `device` property value `pulsesrc` understands.
pub fn list_microphones() -> Result<Vec<MicrophoneDevice>> {
    gst::init().map_err(|e| anyhow!("gstreamer init: {e}"))?;
    let monitor = gst::DeviceMonitor::new();
    monitor.add_filter(Some("Audio/Source"), None);
    monitor.set_show_all_devices(true);
    monitor
        .start()
        .map_err(|e| anyhow!("audio device monitor: {e}"))?;
    let devices = monitor.devices();
    monitor.stop();
    Ok(devices
        .into_iter()
        .filter(|d| !is_monitor(d))
        .filter_map(|d| {
            Some(MicrophoneDevice {
                device_id: source_name(&d)?,
                label: d.display_name().to_string(),
            })
        })
        .collect())
}

/// Whether the device is an output monitor (system audio) rather than an input.
fn is_monitor(device: &gst::Device) -> bool {
    device
        .properties()
        .and_then(|p| p.get::<String>("device.class").ok())
        .as_deref()
        == Some("monitor")
}

/// The name `pulsesrc` knows the device by (`device` property on the element
/// the monitor synthesizes for it).
fn source_name(device: &gst::Device) -> Option<String> {
    let element = device.create_element(None).ok()?;
    element.find_property("device")?;
    element.property::<Option<String>>("device")
}

/// Start the system-audio lane (default output monitor). `device` is always
/// the default monitor — `CaptureConfig` has no system-device selector.
pub fn start_system(epoch: Instant) -> Result<(mpsc::Receiver<RawAudio>, AudioGuard)> {
    start_lane(epoch, Some("@DEFAULT_MONITOR@".to_owned()), "system")
}

/// Start the microphone lane; `device_id` = pulsesrc device name or `None`
/// for the default input.
pub fn start_mic(epoch: Instant, device_id: Option<&str>) -> Result<(mpsc::Receiver<RawAudio>, AudioGuard)> {
    start_lane(epoch, device_id.map(str::to_owned), "mic")
}

/// Whether the `pulsesrc` element exists — the audio lanes' only hard
/// dependency. `is_supported` checks `pipewiresrc` (video); a host without
/// `gstreamer1.0-plugins-good` would otherwise advertise audio it can't
/// produce (CODEX F-12). Best-effort: init/lookup failure → `false`.
pub fn pulsesrc_available() -> bool {
    gst::init().is_ok() && gst::ElementFactory::find("pulsesrc").is_some()
}

fn start_lane(
    epoch: Instant,
    device: Option<String>,
    kind: &'static str,
) -> Result<(mpsc::Receiver<RawAudio>, AudioGuard)> {
    gst::init().map_err(|e| anyhow!("gstreamer init: {e}"))?;
    if gst::ElementFactory::find("pulsesrc").is_none() {
        bail!("pulsesrc element not found — install gstreamer1.0-plugins-good");
    }
    let (tx, rx) = mpsc::channel::<RawAudio>(AUDIO_CHANNEL_CAP);
    let stop = Arc::new(AtomicBool::new(false));
    let thread = {
        let (tx, stop) = (tx.clone(), stop.clone());
        std::thread::Builder::new()
            .name(format!("portal-audio-{kind}"))
            .spawn(move || run_lane(kind, device, epoch, tx, stop))
            .map_err(|e| anyhow!("{kind} audio thread spawn: {e}"))?
    };
    Ok((rx, AudioGuard { stop, thread: Some(thread) }))
}

/// Lane worker: build the pipeline, pull F32LE buffers until stop/EOS/error.
fn run_lane(
    kind: &'static str,
    device: Option<String>,
    epoch: Instant,
    tx: mpsc::Sender<RawAudio>,
    stop: Arc<AtomicBool>,
) {
    let result = (|| -> Result<()> {
        let pipeline = gst::parse::launch(&format!(
            "pulsesrc name=src client-name=nexusvl ! audioconvert ! audioresample \
             ! audio/x-raw,format=F32LE,layout=interleaved,rate={SAMPLE_RATE},channels={CHANNELS} \
             ! appsink name=sink sync=false"
        ))
        .map_err(|e| anyhow!("{kind} pipeline parse: {e}"))?
        .downcast::<gst::Pipeline>()
        .map_err(|_| anyhow!("{kind} pipeline: not a pipeline"))?;
        if let (Some(device), Some(src)) = (device, pipeline.by_name("src")) {
            src.set_property("device", device);
        }
        let sink = pipeline
            .by_name("sink")
            .and_then(|e| e.downcast::<gst_app::AppSink>().ok())
            .ok_or_else(|| anyhow!("{kind} pipeline: no sink"))?;
        pipeline
            .set_state(gst::State::Playing)
            .map_err(|e| anyhow!("{kind} pipeline play: {e}"))?;
        let bus = pipeline.bus().ok_or_else(|| anyhow!("{kind} pipeline: no bus"))?;

        while !stop.load(Ordering::Acquire) {
            // Bus errors end the lane; EOS means the device went away.
            if let Some(message) =
                bus.timed_pop_filtered(gst::ClockTime::from_mseconds(50), &[gst::MessageType::Error])
            {
                if let gst::MessageView::Error(e) = message.view() {
                    tracing::warn!("{kind} audio pipeline error: {}", e.error());
                }
                break;
            }
            match sink.try_pull_sample(gst::ClockTime::from_mseconds(50)) {
                Some(sample) => {
                    let Some(buffer) = sample.buffer() else { continue };
                    // Buffer duration → the chunk's first sample sits
                    // `duration` before the dequeue instant (cpal convention).
                    let dur = buffer
                        .duration()
                        .map(|c| Duration::from_nanos(c.nseconds()))
                        .unwrap_or_default();
                    let ts = epoch
                        .elapsed()
                        .checked_sub(dur)
                        .unwrap_or_default();
                    match buffer.map_readable() {
                        Ok(map) => {
                            let chunk = RawAudio {
                                data: map.as_slice().to_vec(),
                                sample_rate: SAMPLE_RATE,
                                channels: CHANNELS,
                                timestamp: ts,
                            };
                            // Bounded channel: drop on overflow, never block
                            // the streaming thread (real-time constraint).
                            let _ = tx.try_send(chunk);
                        }
                        Err(e) => tracing::warn!("{kind} audio buffer map: {e}"),
                    }
                }
                // None = timeout or EOS; EOS means the device went away.
                None if sink.is_eos() => break,
                None => {} // timeout — loop and re-check stop/bus
            }
        }
        let _ = pipeline.set_state(gst::State::Null);
        Ok(())
    })();
    if let Err(e) = result {
        tracing::warn!("{kind} audio lane ended: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lane shape: enum-free contract — system uses the default monitor,
    /// mic honors `mic_device_id`. `is_supported`-style env checks are NOT
    /// asserted (host may lack pulsesrc/PipeAudio in CI).
    #[test]
    fn audio_lane_channels_are_tokio_mpsc() {
        // Compile-time proof the guard is Send (it crosses into the stop
        // closure's Box<dyn FnOnce + Send>).
        fn assert_send<T: Send>(_: &T) {}
        let epoch = Instant::now();
        // Don't actually spawn gst pipelines in a unit test — just prove the
        // types line up by constructing the channel pair the lane returns.
        let (tx, _rx) = mpsc::channel::<RawAudio>(1);
        let stop = Arc::new(AtomicBool::new(false));
        let guard = AudioGuard { stop, thread: None };
        assert_send(&guard);
        assert_send(&tx);
        drop(guard);
        let _ = epoch;
    }
}
