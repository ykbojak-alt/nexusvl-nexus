//! NexusVL screen-recorder bridge.
//!
//! Capptivo (MIT, https://github.com/SECHAK-AG/capptivo) is an external Tauri app, not a
//! library: v1.0.4 has release binaries but no non-interactive CLI and no stdin/stdout IPC —
//! launching it just opens its recorder GUI. So today the useful surface is:
//!
//! - [`Recorder::launch`] — start the Capptivo app (path from `recorder_bin`, else PATH);
//! - [`Recorder::start`] / [`Recorder::stop`] — drive a sidecar that *does* speak the
//!   line-delimited JSON protocol in [`model`] (future Capptivo CLI mode, other recorders,
//!   or the `mock` feature in tests);
//! - the finished file is imported into the NexusVL library by the caller (nexusvl-core
//!   `recorder` module + `Core::import_file`).

pub mod annotations;
pub mod ass;
pub mod backend;
pub mod camera;
pub mod cursor;
pub mod encoder;
pub mod layers_doc;
pub mod model;
pub mod permissions;
pub mod pipeline;
pub mod project;
pub mod replay;
pub mod silence;
pub mod session;
pub mod sidecar;
#[cfg(any(test, feature = "mock"))]
pub mod mock;

pub use annotations::{filter_chain as annotation_filter_chain, Annotation, AnnotationKind};
pub use ass::{annotations_to_ass, unrenderable_count};
pub use backend::{CaptureBackend, CaptureHandle, CaptureParts, QualityPreset, RawAudio, RawFrame};
pub use camera::{find_camera_source, ingest_camera, probe as probe_camera, CameraIngest, CameraProbe, CameraTools};
pub use encoder::{find_ffmpeg, AudioLane, AudioTap, FfmpegRecorder, VideoEncoder};
pub use encoder::{libx264_encoder, pick_encoder};
pub use pipeline::{NativePipeline, NativeSession, DEFAULT_FPS};
pub use model::{
    CaptureConfig, CaptureDevice, CaptureSource, CaptureSourceKind, MicrophoneDevice,
    RecorderCommand, RecorderEvent, Recording, RecordingSpec, Rect, SCHEMA_VERSION,
};
pub use permissions::{
    PermissionKind, PermissionState, RecorderPermissionItem, RecorderPermissionSnapshot,
    RecorderStartError, RecoveryAction, SourceAvailability, PERMISSION_SCHEMA_VERSION,
};
pub use session::{CaptureSession, SessionPhase, SessionStats};
use anyhow::Result;
use sidecar::Sidecar;
use std::path::{Path, PathBuf};

/// Windows: spawn children without a console window. The app is a GUI
/// subsystem binary, so every console-subsystem child (ffmpeg/ffprobe/…)
/// would otherwise flash a terminal window at record start. No-op elsewhere.
#[cfg(windows)]
pub(crate) fn no_window(c: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
}
#[cfg(not(windows))]
pub(crate) fn no_window(_: &mut std::process::Command) {}

#[cfg(windows)]
pub(crate) fn no_window_tokio(c: &mut tokio::process::Command) {
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
}
#[cfg(not(windows))]
pub(crate) fn no_window_tokio(_: &mut tokio::process::Command) {}

/// Names tried on PATH when `recorder_bin` is empty: the Capptivo release binary.
const DEFAULT_BINS: &[&str] = &["capptivo", "capptivo.exe"];

/// What `status` reports to the UI.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum RecorderStatus {
    Idle,
    Recording { started_at: i64 },
    /// No usable recorder binary found (not installed / `recorder_bin` unset and not on PATH).
    Unavailable { reason: String },
}

enum Backend {
    Sidecar(Sidecar),
    #[cfg(any(test, feature = "mock"))]
    Mock(mock::MockSidecar),
}

/// A recorder session: knows which binary to launch and holds the live sidecar (if any).
pub struct Recorder {
    /// Configured binary: a path, a PATH name, or "" for the default lookup.
    bin: String,
    backend: Option<Backend>,
    started_at: Option<i64>,
}

impl Recorder {
    pub fn new(bin: impl Into<String>) -> Self {
        Recorder { bin: bin.into(), backend: None, started_at: None }
    }

    /// Build from the `NEXUSVL_RECORDER_BIN` env override when set (tests, local dev),
    /// else from the configured `recorder_bin` setting.
    pub fn from_setting(recorder_bin: &str) -> Self {
        let bin = std::env::var("NEXUSVL_RECORDER_BIN").unwrap_or_else(|_| recorder_bin.to_string());
        Recorder::new(bin)
    }

    /// Test/dev constructor: the mock sidecar, no process. `dir` receives the fake file.
    #[cfg(any(test, feature = "mock"))]
    pub fn mock(dir: PathBuf) -> Self {
        let mut r = Recorder::new("mock");
        r.backend = Some(Backend::Mock(mock::MockSidecar::new(dir)));
        r
    }

    /// Resolve the binary to run: an explicit existing path wins; otherwise the configured
    /// name (or the default `capptivo`) is looked up on PATH.
    pub fn bin_path(&self) -> Option<PathBuf> {
        let configured = self.bin.trim();
        if !configured.is_empty() {
            let p = PathBuf::from(configured);
            if p.is_file() {
                return Some(p);
            }
            // A bare name (no separators) may still be a PATH lookup.
            if !configured.contains(['/', '\\']) {
                if let Some(p) = find_on_path(configured) {
                    return Some(p);
                }
            }
            return None;
        }
        DEFAULT_BINS.iter().find_map(|n| find_on_path(n))
    }

    /// Open the recorder app itself (Capptivo's GUI). Detached: NexusVL doesn't wait on it
    /// and doesn't kill it on exit — the user records and saves inside Capptivo, then
    /// imports the file back (`recorder_import`).
    pub fn launch(&self) -> Result<PathBuf> {
        let bin = self.bin_path().ok_or_else(|| anyhow::anyhow!("recorder: binary not found (set recorder_bin or install Capptivo)"))?;
        let mut c = std::process::Command::new(&bin);
        c.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        no_window(&mut c);
        c.spawn().map_err(|e| anyhow::anyhow!("recorder: couldn't launch {}: {e}", bin.display()))?;
        // The Child is dropped on purpose: the GUI app keeps running independently.
        Ok(bin)
    }

    /// Ensure a live sidecar is connected (spawn on first use).
    async fn backend(&mut self) -> Result<&mut Backend> {
        if self.backend.is_none() {
            let bin = self.bin_path().ok_or_else(|| anyhow::anyhow!("recorder: binary not found (set recorder_bin or install Capptivo)"))?;
            self.backend = Some(Backend::Sidecar(Sidecar::spawn(&bin).await?));
        }
        Ok(self.backend.as_mut().expect("backend just set"))
    }

    /// Start a recording. Returns once the sidecar confirms `Started`.
    pub async fn start(&mut self, spec: RecordingSpec) -> Result<()> {
        if self.started_at.is_some() {
            return Err(anyhow::anyhow!("recorder: already recording"));
        }
        let ev = match self.backend().await? {
            Backend::Sidecar(s) => s.roundtrip(&RecorderCommand::Start { spec }).await?,
            #[cfg(any(test, feature = "mock"))]
            Backend::Mock(m) => m.roundtrip(&RecorderCommand::Start { spec }).await?,
        };
        match ev {
            RecorderEvent::Started { at } => {
                self.started_at = Some(at);
                Ok(())
            }
            RecorderEvent::Failed { message } => Err(anyhow::anyhow!("recorder: {message}")),
            _ => Err(anyhow::anyhow!("recorder: unexpected reply to start")),
        }
    }

    /// Stop the recording; resolves to the produced file's metadata.
    pub async fn stop(&mut self) -> Result<Recording> {
        if self.started_at.is_none() {
            return Err(anyhow::anyhow!("recorder: nothing is recording"));
        }
        let ev = match self.backend().await? {
            Backend::Sidecar(s) => s.roundtrip(&RecorderCommand::Stop).await?,
            #[cfg(any(test, feature = "mock"))]
            Backend::Mock(m) => m.roundtrip(&RecorderCommand::Stop).await?,
        };
        self.started_at = None;
        match ev {
            RecorderEvent::Stopped { recording } => Ok(recording),
            RecorderEvent::Failed { message } => Err(anyhow::anyhow!("recorder: {message}")),
            _ => Err(anyhow::anyhow!("recorder: unexpected reply to stop")),
        }
    }

    /// Cheap status for the UI: recording state tracked locally, plus whether a binary
    /// exists at all (so the page can show "install Capptivo" instead of a dead button).
    pub fn status(&self) -> RecorderStatus {
        if let Some(at) = self.started_at {
            return RecorderStatus::Recording { started_at: at };
        }
        // The mock backend needs no binary: report Idle instead of Unavailable.
        #[cfg(any(test, feature = "mock"))]
        if matches!(self.backend, Some(Backend::Mock(_))) {
            return RecorderStatus::Idle;
        }
        match self.bin_path() {
            Some(_) => RecorderStatus::Idle,
            None => RecorderStatus::Unavailable {
                reason: if self.bin.trim().is_empty() {
                    "capptivo".into()
                } else {
                    self.bin.clone()
                },
            },
        }
    }
}

/// Minimal PATH lookup (no `which` crate): `<dir>/<name>` must be a file; on Windows also
/// try `<name>.exe` when the name has no extension.
fn find_on_path(name: &str) -> Option<PathBuf> {
    let dirs = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).unwrap_or_default();
    let win_exe = cfg!(windows) && Path::new(name).extension().is_none();
    for dir in dirs {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
        if win_exe {
            let p = dir.join(format!("{name}.exe"));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn mock_records_and_stops() {
        let dir = tempfile::tempdir().unwrap();
        let mut r = Recorder::mock(dir.path().to_path_buf());
        assert!(matches!(r.status(), RecorderStatus::Idle));

        r.start(RecordingSpec { audio: true, fps: 30, ..Default::default() }).await.unwrap();
        assert!(matches!(r.status(), RecorderStatus::Recording { .. }));
        assert!(r.start(RecordingSpec::default()).await.is_err(), "double start rejected");

        let rec = r.stop().await.unwrap();
        assert!(rec.path.is_file() && rec.bytes > 0);
        assert!(matches!(r.status(), RecorderStatus::Idle));
        assert!(r.stop().await.is_err(), "stop with nothing recording rejected");
    }

    #[test]
    fn bin_lookup_prefers_explicit_path() {
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("capptivo");
        std::fs::write(&fake, b"x").unwrap();
        let r = Recorder::new(fake.to_string_lossy().to_string());
        assert_eq!(r.bin_path().as_deref(), Some(fake.as_path()));
        // Missing explicit path -> None, no PATH fallback for non-bare names.
        let r = Recorder::new(dir.path().join("nope").to_string_lossy().to_string());
        assert!(r.bin_path().is_none());
        assert!(matches!(r.status(), RecorderStatus::Unavailable { .. }));
    }
}
