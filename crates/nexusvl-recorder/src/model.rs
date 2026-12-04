//! Recorder data model: what to capture and what a finished recording looks like.
//!
//! The wire format is line-delimited JSON between NexusVL and the recorder sidecar
//! (see sidecar.rs). Capptivo v1.0.4 ships no non-interactive CLI or stdin/stdout IPC —
//! it is a GUI app — so today `launch` only opens it and `import` pulls the finished
//! file into the library. The spec/event types stay so a future recorder build (or a
//! different sidecar) can drive `start`/`stop` without touching callers.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// A rectangle in screen coordinates (logical pixels, origin top-left).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Wire/schema version of [`RecordingSpec`] and the native capture contract
/// (docs/release/RECORDER-NATIVE-CONTRACT.md). Bump when fields change meaning;
/// new fields must stay `#[serde(default)]` so older peers keep parsing.
pub const SCHEMA_VERSION: u32 = 1;

fn default_schema_version() -> u32 {
    SCHEMA_VERSION
}

/// What to record. All fields optional except the toggles — the sidecar picks its
/// own defaults for whatever it supports.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RecordingSpec {
    /// Display name to capture ("Built-in Retina Display"); None = primary display.
    pub display: Option<String>,
    /// Capture only this area; None = full display / window picked by the recorder UI.
    /// This is the crop rect for the native backend (R2 region picker).
    pub area: Option<Rect>,
    /// Record the microphone.
    pub audio: bool,
    /// Overlay the camera as a picture-in-picture track.
    pub face_cam: bool,
    /// Target frame rate; 0 = sidecar default.
    pub fps: u32,

    // ---- Native-capture contract fields (R0+). All optional; the sidecar-era
    // fields above stay valid. See RECORDER-NATIVE-CONTRACT.md. ----

    /// Contract schema version; peers should reject versions they don't know.
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    /// Capture source id from `recorder_sources` (`"display:1"`, `"window:42"`,
    /// `"device:…"`). Preferred over `display` when both are set.
    pub source_id: Option<String>,
    /// Also capture system audio (R1). Independent of `audio` (microphone).
    pub system_audio: bool,
    /// Microphone device id from `recorder_devices` (R2); None = system default.
    pub mic_device_id: Option<String>,
    /// Draw the OS cursor into the video (R3 cursor track / overlay).
    pub cursor_fx: bool,
    /// Auto-zoom following the cursor (R3; MVP = raw + ffmpeg post).
    pub zoom_fx: bool,
    /// Encoder quality preset; None = backend default (Balanced).
    pub quality: Option<crate::backend::QualityPreset>,
    /// Replay buffer window in seconds (W-070.19): 0 = off. When >0 the
    /// native pipeline runs a shadow segmented encoder keeping the last N
    /// seconds saveable via `recorder_replay_save` without stopping.
    pub replay_buffer_seconds: u32,
}

impl Default for RecordingSpec {
    fn default() -> Self {
        RecordingSpec {
            display: None,
            area: None,
            audio: false,
            face_cam: false,
            fps: 0,
            schema_version: SCHEMA_VERSION,
            source_id: None,
            system_audio: false,
            mic_device_id: None,
            cursor_fx: false,
            zoom_fx: false,
            quality: None,
            replay_buffer_seconds: 0,
        }
    }
}

// ---- Native capture contract types (R0). Mirror of Capptivo `recorder/types.rs`. ----

/// Kind of capturable source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureSourceKind {
    Display,
    Window,
    /// Mobile device screen (iOS/Android companion, future).
    Device,
}

/// One capturable source returned by `recorder_sources`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureSource {
    /// Stable id for this boot session: `"display:1"`, `"window:<pid>"`, `"device:<udid>"`.
    pub id: String,
    pub kind: CaptureSourceKind,
    pub title: String,
    pub width: u32,
    pub height: u32,
    /// Primary display / focused window.
    #[serde(default)]
    pub is_primary: bool,
    /// Optional thumbnail (PNG data URL or path) — only when requested.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<String>,
    /// W-REC-PERM-IMPL additive fields: whether this source can be captured
    /// right now. Backends report `Available`; the `recorder_sources` command
    /// downgrades to `RequiresPermission`/`RequiresPicker`/`Unavailable`.
    #[serde(default = "default_true")]
    pub available: bool,
    #[serde(default)]
    pub availability: crate::permissions::SourceAvailability,
    #[serde(default)]
    pub reason: Option<String>,
}

fn default_true() -> bool {
    true
}

/// A video input device (camera).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureDevice {
    pub device_id: String,
    pub label: String,
}

/// An audio input device (microphone).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MicrophoneDevice {
    pub device_id: String,
    pub label: String,
}

/// Resolved capture request handed to [`crate::backend::CaptureBackend::start`].
/// Built from [`RecordingSpec::capture_config`]; the backend may degrade
/// unsupported options gracefully (see contract doc).
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureConfig {
    /// Source id from `recorder_sources`; empty = backend default (primary display).
    pub source_id: String,
    /// Crop rect in source coordinates; None = full source.
    pub crop: Option<Rect>,
    /// Target fps; 0 = backend default.
    pub fps: u32,
    /// Draw the OS cursor into the video.
    pub show_cursor: bool,
    /// Record system audio.
    pub system_audio: bool,
    /// Record the microphone (device default unless `mic_device_id` names one).
    pub microphone: bool,
    /// Microphone device id; None = backend default / off.
    pub mic_device_id: Option<String>,
    /// Encoder quality; None = backend default (Balanced).
    pub quality: Option<crate::backend::QualityPreset>,
}

impl Default for CaptureConfig {
    fn default() -> Self {
        CaptureConfig {
            source_id: String::new(),
            crop: None,
            fps: 0,
            show_cursor: true,
            system_audio: false,
            microphone: false,
            mic_device_id: None,
            quality: None,
        }
    }
}

impl RecordingSpec {
    /// Resolve this spec into the backend-facing [`CaptureConfig`].
    /// `source_id` wins over `display`; `area` is the crop rect.
    pub fn capture_config(&self) -> CaptureConfig {
        CaptureConfig {
            source_id: self
                .source_id
                .clone()
                .or_else(|| self.display.clone())
                .unwrap_or_default(),
            crop: self.area,
            fps: self.fps,
            // R0: cursor compositing lands in R3; backends should draw it by
            // default. `cursor_fx`/`zoom_fx` stay spec-level until then.
            show_cursor: true,
            system_audio: self.system_audio,
            microphone: self.audio,
            mic_device_id: if self.audio { self.mic_device_id.clone() } else { None },
            quality: self.quality,
        }
    }
}

/// A finished (or in-progress snapshot of a) recording file.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recording {
    /// Sidecar-assigned id (project id, file stem, …). Used for dedup, not shown.
    pub id: String,
    /// Path to the produced media file.
    pub path: PathBuf,
    /// Unix ms when recording started.
    pub started_at: i64,
    pub duration_ms: u64,
    pub bytes: u64,
}

/// Events streamed by the sidecar on stdout, one JSON object per line.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum RecorderEvent {
    Started { at: i64 },
    Progress { pct: f64, note: Option<String> },
    Stopped { recording: Recording },
    Failed { message: String },
}

/// Commands sent to the sidecar on stdin, one JSON object per line.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum RecorderCommand {
    Start { spec: RecordingSpec },
    Stop,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The wire contract with the sidecar: `{"cmd":"start","spec":{…}}` /
    /// `{"cmd":"stop"}`, events tagged `{"event":"…"}`. A drift here breaks IPC silently.
    #[test]
    fn command_wire_format() {
        let start = RecorderCommand::Start {
            spec: RecordingSpec { audio: true, fps: 30, face_cam: true, ..Default::default() },
        };
        let v = serde_json::to_value(&start).unwrap();
        assert_eq!(v["cmd"], "start");
        assert_eq!(v["spec"]["audio"], true);
        assert_eq!(v["spec"]["faceCam"], true, "camelCase on the wire");
        assert_eq!(v["spec"]["fps"], 30);
        assert!(v["spec"].get("display").is_some(), "defaulted fields still serialize");

        let stop = serde_json::to_value(&RecorderCommand::Stop).unwrap();
        assert_eq!(stop, serde_json::json!({"cmd": "stop"}));
    }

    #[test]
    fn event_deserialize_rejects_unknown_and_partial() {
        // An event tag the protocol doesn't know must not silently parse.
        assert!(serde_json::from_value::<RecorderEvent>(serde_json::json!({"event": "paused"})).is_err());
        // A known tag with missing fields is just as invalid.
        assert!(serde_json::from_value::<RecorderEvent>(serde_json::json!({"event": "started"})).is_err());
        // …and the happy path still works.
        let ev: RecorderEvent = serde_json::from_value(serde_json::json!({"event": "started", "at": 42})).unwrap();
        assert!(matches!(ev, RecorderEvent::Started { at: 42 }));
    }

    /// schemaVersion is on the wire; peers sending pre-R0 specs (no new fields)
    /// still parse with defaults — the contract's backward-compat rule.
    #[test]
    fn spec_schema_version_and_legacy_compat() {
        let v = serde_json::to_value(RecordingSpec::default()).unwrap();
        assert_eq!(v["schemaVersion"], SCHEMA_VERSION);
        assert_eq!(v["schemaVersion"], 1);

        // A pre-R0 spec JSON (only the old fields) deserializes fine.
        let legacy: RecordingSpec = serde_json::from_value(serde_json::json!({
            "audio": true, "fps": 30, "faceCam": true
        }))
        .unwrap();
        assert_eq!(legacy.schema_version, SCHEMA_VERSION);
        assert!(legacy.source_id.is_none() && !legacy.system_audio && !legacy.cursor_fx);
        assert!(legacy.quality.is_none());
    }

    /// `capture_config` resolution rules: source_id beats display, area→crop,
    /// audio gates the mic device.
    #[test]
    fn spec_to_capture_config() {
        let spec = RecordingSpec {
            display: Some("Display A".into()),
            source_id: Some("display:1".into()),
            area: Some(Rect { x: 1.0, y: 2.0, w: 3.0, h: 4.0 }),
            audio: true,
            mic_device_id: Some("mic:0".into()),
            system_audio: true,
            fps: 60,
            ..Default::default()
        };
        let cfg = spec.capture_config();
        assert_eq!(cfg.source_id, "display:1");
        assert_eq!(cfg.crop, Some(Rect { x: 1.0, y: 2.0, w: 3.0, h: 4.0 }));
        assert_eq!(cfg.fps, 60);
        assert!(cfg.show_cursor && cfg.system_audio);
        assert_eq!(cfg.mic_device_id.as_deref(), Some("mic:0"));

        // audio=false → mic device is dropped from the resolved config.
        let spec = RecordingSpec { audio: false, mic_device_id: Some("mic:0".into()), ..Default::default() };
        assert!(spec.capture_config().mic_device_id.is_none());

        // display fallback when source_id absent.
        let spec = RecordingSpec { display: Some("Display A".into()), ..Default::default() };
        assert_eq!(spec.capture_config().source_id, "Display A");
    }
}
