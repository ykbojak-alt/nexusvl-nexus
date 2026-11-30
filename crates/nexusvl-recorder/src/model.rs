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

/// What to record. All fields optional except the toggles — the sidecar picks its
/// own defaults for whatever it supports.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RecordingSpec {
    /// Display name to capture ("Built-in Retina Display"); None = primary display.
    pub display: Option<String>,
    /// Capture only this area; None = full display / window picked by the recorder UI.
    pub area: Option<Rect>,
    /// Record the microphone.
    pub audio: bool,
    /// Overlay the camera as a picture-in-picture track.
    pub face_cam: bool,
    /// Target frame rate; 0 = sidecar default.
    pub fps: u32,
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
}
