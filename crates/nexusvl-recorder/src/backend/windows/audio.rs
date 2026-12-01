// Portions derived from Capptivo v1.0.4 (MIT), Copyright its authors.
// https://github.com/SECHAK-AG/capptivo — see THIRD_PARTY_NOTICES.md.
// backend/windows/audio.rs in NexusVL (AGPL-3.0-or-later).

//! cpal audio capture for Windows (W-REC-R1): system loopback + microphone.
//!
//! Ported from CODEX `wasapi_audio.rs` trick / `rec-sync-reference/main.rs`:
//! - **System audio** = `build_input_stream` on the default OUTPUT device —
//!   cpal/WASAPI opens it in loopback mode and delivers the desktop mix.
//! - **Microphone** = `build_input_stream` on the default INPUT device.
//!
//! Every chunk is converted to interleaved f32le and stamped with
//! `t_start = now - chunk_duration` on the shared capture epoch (the
//! timestamp contract from ARCH-wrecr1design §5 / CODEX-wrecsync).

use crate::backend::RawAudio;
use crate::model::MicrophoneDevice;
use anyhow::{anyhow, bail, Result};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

/// Audio channel bound: ~1024 chunks covers multi-second encode stalls
/// (WASAPI packets are ~3-10 ms) — ARCH §3.2.
const AUDIO_CHANNEL_CAP: usize = 1024;

/// Keeps a cpal stream alive; dropping it stops capture.
pub struct AudioGuard {
    _stream: cpal::Stream,
}

/// Enumerate microphones (default input device first).
pub fn list_microphones() -> Result<Vec<MicrophoneDevice>> {
    use cpal::traits::HostTrait;
    let host = cpal::default_host();
    let mut out = Vec::new();
    for (i, d) in host.input_devices().map_err(|e| anyhow!("input devices: {e}"))?.enumerate() {
        out.push(MicrophoneDevice {
            device_id: format!("mic:{i}"),
            label: d.description().map(|d| d.name().to_string()).unwrap_or_else(|_| format!("Mic {i}")),
        });
    }
    Ok(out)
}

/// System-audio loopback: input stream on the default OUTPUT device.
pub fn start_loopback(epoch: Instant) -> Result<(mpsc::Receiver<RawAudio>, AudioGuard)> {
    let host = cpal::default_host();
    let device = host.default_output_device().ok_or_else(|| anyhow!("no output device for loopback"))?;
    open_stream(device, true, epoch, "system")
}

/// Microphone: input stream on the default INPUT device.
/// (`mic_device_id` selection lands with the R2 device picker; R1 uses default.)
pub fn start_mic(epoch: Instant) -> Result<(mpsc::Receiver<RawAudio>, AudioGuard)> {
    let host = cpal::default_host();
    let device = host.default_input_device().ok_or_else(|| anyhow!("no input device for mic"))?;
    open_stream(device, false, epoch, "mic")
}

fn open_stream(
    device: cpal::Device,
    loopback: bool,
    epoch: Instant,
    kind: &'static str,
) -> Result<(mpsc::Receiver<RawAudio>, AudioGuard)> {
    let config = if loopback {
        device.default_output_config().map_err(|e| anyhow!("{kind} output config: {e}"))?
    } else {
        device.default_input_config().map_err(|e| anyhow!("{kind} input config: {e}"))?
    };
    let stream_config: cpal::StreamConfig = config.clone().into();
    let (sample_rate, channels) = (stream_config.sample_rate, stream_config.channels);
    let channels_usize = channels.max(1) as usize;
    let (tx, rx) = mpsc::channel::<RawAudio>(AUDIO_CHANNEL_CAP);

    // Each chunk's first sample covers (now - duration) .. now on the epoch.
    let push = {
        let tx = tx.clone();
        let epoch = epoch;
        move |samples: Vec<f32>| {
            if samples.is_empty() {
                return;
            }
            let frames = samples.len() / channels_usize;
            let t_end = Instant::now();
            let t_start = t_end
                .checked_sub(Duration::from_secs_f64(frames as f64 / sample_rate as f64))
                .unwrap_or(epoch);
            // Timestamp as Duration since the shared epoch (saturating at 0).
            let ts = t_start.saturating_duration_since(epoch);
            let mut data = Vec::with_capacity(samples.len() * 4);
            for s in &samples {
                data.extend_from_slice(&s.to_le_bytes());
            }
            let chunk = RawAudio { data, sample_rate, channels, timestamp: ts };
            // Bounded channel: drop on overflow rather than stall the audio
            // callback (real-time constraint — cpal docs forbid blocking).
            let _ = tx.try_send(chunk);
        }
    };

    let err_fn = move |e: cpal::StreamError| {
        tracing::warn!("{kind} audio stream error: {e}");
    };

    let stream = match config.sample_format() {
        cpal::SampleFormat::F32 => {
            let p = push.clone();
            device.build_input_stream(
                &stream_config,
                move |data: &[f32], _: &cpal::InputCallbackInfo| p(data.to_vec()),
                err_fn,
                None,
            )
        }
        cpal::SampleFormat::I16 => {
            let p = push.clone();
            device.build_input_stream(
                &stream_config,
                move |data: &[i16], _: &cpal::InputCallbackInfo| {
                    p(data.iter().map(|&x| x as f32 / 32768.0).collect())
                },
                err_fn,
                None,
            )
        }
        cpal::SampleFormat::U16 => {
            let p = push.clone();
            device.build_input_stream(
                &stream_config,
                move |data: &[u16], _: &cpal::InputCallbackInfo| {
                    p(data.iter().map(|&x| (x as f32 - 32768.0) / 32768.0).collect())
                },
                err_fn,
                None,
            )
        }
        other => bail!("{kind}: unsupported sample format {other:?}"),
    }
    .map_err(|e| anyhow!("{kind} build_input_stream: {e}"))?;

    stream.play().map_err(|e| anyhow!("{kind} stream play: {e}"))?;
    Ok((rx, AudioGuard { _stream: stream }))
}

