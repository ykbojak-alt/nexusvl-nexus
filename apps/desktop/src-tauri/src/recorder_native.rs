//! Native in-process capture wiring for the desktop app (W-REC-R1-WIRE).
//!
//! The recorder crate ships a platform-independent pipeline
//! ([`nexusvl_recorder::NativePipeline`]) plus, behind its `wgc-capture`
//! feature, a Windows backend (WGC video + cpal loopback/mic). This module is
//! the desktop-side seam:
//!
//! - [`NativeSlot`] — Tauri-managed state holding at most one live
//!   [`NativeSession`], the native counterpart of `RecorderSlot` (sidecar).
//! - [`backend`] — returns the compiled-in platform backend, or `None` when
//!   the `native-recorder` cargo feature is off / the OS has no backend.
//!   Callers treat `None` as "use the sidecar flow" — the runtime
//!   `recorderEnabled` setting remains the second gate on top.
//!
//! Feature chain: `nexusvl-desktop/native-recorder` →
//! `nexusvl-recorder/wgc-capture` → `windows-capture` + `cpal` (Windows only).

use nexusvl_recorder::{CaptureBackend, NativeSession};
use std::sync::Arc;

/// At most one native recording at a time (same rule as the sidecar slot).
pub struct NativeSlot {
    pub session: tokio::sync::Mutex<Option<NativeSession>>,
}

impl Default for NativeSlot {
    fn default() -> Self {
        NativeSlot { session: tokio::sync::Mutex::new(None) }
    }
}

/// The native capture backend for this build+platform, or `None` when native
/// capture isn't compiled in / isn't supported — callers fall back to the
/// sidecar flow. Cheap to call; constructs a fresh stateless backend each time
/// (pipeline start is what actually allocates OS capture resources).
pub fn backend() -> Option<Arc<dyn CaptureBackend>> {
    backend_inner()
}

#[cfg(all(feature = "native-recorder", windows))]
fn backend_inner() -> Option<Arc<dyn CaptureBackend>> {
    let b: Arc<dyn CaptureBackend> = Arc::new(nexusvl_recorder::backend::windows::WgcBackend::new());
    b.is_supported().then_some(b)
}

/// Linux portal backend (W-L1): xdg-desktop-portal ScreenCast → PipeWire →
/// GStreamer. `is_supported` checks gstreamer init + the pipewiresrc element,
/// so a host without the PipeWire plugin honestly reports no backend.
#[cfg(all(feature = "native-recorder", target_os = "linux"))]
fn backend_inner() -> Option<Arc<dyn CaptureBackend>> {
    let b: Arc<dyn CaptureBackend> = Arc::new(nexusvl_recorder::backend::linux::LinuxBackend::new());
    b.is_supported().then_some(b)
}

#[cfg(not(all(feature = "native-recorder", any(windows, target_os = "linux"))))]
fn backend_inner() -> Option<Arc<dyn CaptureBackend>> {
    None
}

/// pulsesrc presence for the Linux permission snapshot (CODEX F-12) — the
/// audio lanes' real dependency; `is_supported` only proves `pipewiresrc`.
/// Only exists with `native-recorder` on Linux; false elsewhere (the
/// `platform == "linux"` branch below is unreachable off-Linux anyway).
#[cfg(all(feature = "native-recorder", target_os = "linux"))]
fn linux_audio_available() -> bool {
    nexusvl_recorder::backend::linux::pulsesrc_available()
}
#[cfg(not(all(feature = "native-recorder", target_os = "linux")))]
fn linux_audio_available() -> bool {
    false
}

/// Runtime platform id used in permission snapshots/errors (matches the
/// `platform` field of ARCH-wrecpermimpl §2.5).
pub fn platform_name() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "linux") {
        "linux"
    } else {
        "unknown"
    }
}

/// Build the [`RecorderPermissionSnapshot`] for the current build+platform.
///
/// Windows + WGC backend (the only shipped native backend today): screen
/// capture has no OS TCC gate → `not_applicable`; mic/camera report `unknown`
/// with `canOpenSettings` (Windows privacy pages exist and a blocked device
/// open is the only honest signal we have without a live probe). macOS/Linux
/// have no compiled backend yet → `native_available:false` snapshots with
/// shape-correct items (ARCH-wrecpermimpl §8: never fake `granted`).
pub fn permission_snapshot() -> nexusvl_recorder::RecorderPermissionSnapshot {
    permission_snapshot_inner(backend())
}

fn permission_snapshot_inner(
    backend: Option<Arc<dyn CaptureBackend>>,
) -> nexusvl_recorder::RecorderPermissionSnapshot {
    use nexusvl_recorder::{PermissionState, RecorderPermissionItem, RecorderPermissionSnapshot};
    let platform = platform_name();

    let Some(b) = backend else {
        return platform_fallback_snapshot(platform);
    };

    // --- Linux portal backend (W-L1): consent lives in the portal picker ---
    if platform == "linux" {
        let mut screen = RecorderPermissionItem::new(PermissionState::NotApplicable);
        screen.required = true;
        screen.detail = Some(
            "Consent is handled by the xdg-desktop-portal picker at record time.".into(),
        );
        let mut picker = RecorderPermissionItem::new(PermissionState::NotDetermined);
        picker.required = true;
        picker.can_request = true;
        // W-L2: pulsesrc covers system (default monitor) + mic lanes; a
        // missing element degrades per-lane to a notice, never fails start.
        // F-12: the snapshot reports the element's real presence instead of
        // promising audio the host can't produce.
        let audio_ok = linux_audio_available();
        let mut mic = RecorderPermissionItem::new(PermissionState::Unknown);
        mic.detail = Some(if audio_ok {
            "Enumerated via PulseAudio/PipeWire device monitor.".into()
        } else {
            "pulsesrc element missing — install gstreamer1.0-plugins-good.".into()
        });
        let camera = RecorderPermissionItem::new(PermissionState::NotApplicable);
        let can_enum = b.list_sources(false).is_ok();
        return RecorderPermissionSnapshot {
            schema_version: nexusvl_recorder::PERMISSION_SCHEMA_VERSION,
            platform: platform.to_string(),
            native_available: true,
            backend: Some(b.name().to_string()),
            screen_capture: screen,
            microphone: mic,
            camera,
            source_picker_consent: picker,
            can_enumerate_sources: can_enum,
            can_pick_area: true, // portal stream + backend row-slice crop
            can_capture_system_audio: audio_ok, // pulsesrc @DEFAULT_MONITOR@
            can_capture_microphone: audio_ok,   // pulsesrc default/device
            can_exclude_own_windows: false,
            has_permission: b.has_permission(),
        };
    }

    // --- Windows WGC (only backend that can reach this branch today) -------
    let mut screen = RecorderPermissionItem::new(PermissionState::NotApplicable);
    screen.required = true;
    screen.detail = Some(
        "WGC screen capture has no OS screen-recording TCC gate.".into(),
    );
    let mut mic = RecorderPermissionItem::new(PermissionState::Unknown);
    mic.can_open_settings = true;
    let mut camera = RecorderPermissionItem::new(PermissionState::Unknown);
    camera.can_open_settings = true;
    let picker = RecorderPermissionItem::new(PermissionState::NotApplicable);

    // Capability probes are best-effort: a failed enumeration lowers the
    // matching capability flag, never the whole snapshot.
    let can_enum = b.list_sources(false).is_ok();
    let has_perm = b.has_permission();
    RecorderPermissionSnapshot {
        schema_version: nexusvl_recorder::PERMISSION_SCHEMA_VERSION,
        platform: platform.to_string(),
        native_available: true,
        backend: Some(b.name().to_string()),
        screen_capture: screen,
        microphone: mic,
        camera,
        source_picker_consent: picker,
        can_enumerate_sources: can_enum,
        can_pick_area: true,          // WGC crop (R2) — display-local rects
        can_capture_system_audio: true, // cpal WASAPI loopback
        can_capture_microphone: true,   // cpal mic
        can_exclude_own_windows: false,
        has_permission: has_perm,
    }
}

/// Snapshot for builds/platforms without a usable native backend: honest
/// `unknown`/`not_applicable` states per platform conventions, all
/// capabilities false, `hasPermission:false`. macOS keeps TCC-shaped flags
/// (`canRequest`/`needsRestartAfterGrant`) so the UI contract is already
/// correct when a backend lands.
fn platform_fallback_snapshot(platform: &str) -> nexusvl_recorder::RecorderPermissionSnapshot {
    use nexusvl_recorder::PermissionState;
    let mut snap = nexusvl_recorder::RecorderPermissionSnapshot::unsupported(platform);
    match platform {
        "macos" => {
            // TCC facts about the platform even before the SCK backend lands:
            // prompts exist, grants need a relaunch to take effect.
            snap.screen_capture.state = PermissionState::NotDetermined;
            snap.screen_capture.can_request = true;
            snap.screen_capture.can_open_settings = true;
            snap.screen_capture.needs_restart_after_grant = true;
            snap.screen_capture.detail = None;
            snap.microphone.state = PermissionState::NotDetermined;
            snap.microphone.can_request = true;
            snap.microphone.can_open_settings = true;
            snap.camera.state = PermissionState::NotDetermined;
            snap.camera.can_request = true;
            snap.camera.can_open_settings = true;
            snap.can_pick_area = true;          // SCK region capture (planned)
            snap.can_capture_system_audio = true;
            snap.can_capture_microphone = true;
            snap.can_exclude_own_windows = true; // SCK window exclusion (planned)
        }
        "linux" => {
            // Portal picker consent is the only gate; no TCC.
            snap.screen_capture.state = PermissionState::NotApplicable;
            snap.screen_capture.detail =
                Some("Consent is handled by xdg-desktop-portal picker.".into());
            snap.source_picker_consent.state = PermissionState::NotDetermined;
            snap.source_picker_consent.required = true;
            snap.source_picker_consent.can_request = true;
        }
        _ => {}
    }
    snap
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without the `native-recorder` feature (and on non-Windows even with it)
    /// there is no backend — the fallback contract the commands rely on.
    #[test]
    fn backend_absent_without_feature_or_platform() {
        #[cfg(not(all(feature = "native-recorder", any(windows, target_os = "linux"))))]
        assert!(backend().is_none());
        // With the feature on Windows the backend exists and reports support;
        // that case is covered by the recorder crate's own WGC smoke test.
    }

    /// W-REC-PERM-IMPL: snapshot shape per build configuration.
    #[test]
    fn permission_snapshot_is_shape_correct() {
        let snap = permission_snapshot();
        let v = serde_json::to_value(&snap).unwrap();
        assert_eq!(v["schemaVersion"], 1);
        assert_eq!(v["platform"], platform_name());
        // All four slots + capability flags always present.
        for k in ["screenCapture", "microphone", "camera", "sourcePickerConsent"] {
            assert!(v.get(k).is_some(), "missing {k}");
            for f in ["state", "required", "canRequest", "canOpenSettings", "needsRestartAfterGrant"] {
                assert!(v[k].get(f).is_some(), "{k}.{f} missing");
            }
        }
        for k in ["canEnumerateSources", "canPickArea", "canCaptureSystemAudio",
                  "canCaptureMicrophone", "canExcludeOwnWindows", "hasPermission"] {
            assert!(v.get(k).is_some(), "missing {k}");
        }

        #[cfg(all(feature = "native-recorder", windows))]
        {
            // Live WGC backend: screen has no TCC gate, snapshot grants.
            assert_eq!(v["nativeAvailable"], true);
            assert_eq!(v["screenCapture"]["state"], "not_applicable");
            assert_eq!(v["hasPermission"], true);
            assert_eq!(v["backend"], "windows-wgc");
        }
        #[cfg(all(feature = "native-recorder", target_os = "linux"))]
        {
            // Live portal backend: picker consent model, video-only for now.
            assert_eq!(v["nativeAvailable"], true);
            assert_eq!(v["backend"], "linux-portal");
            assert_eq!(v["screenCapture"]["state"], "not_applicable");
            assert_eq!(v["sourcePickerConsent"]["state"], "not_determined");
            // F-12: audio flags mirror real pulsesrc presence, not a promise.
            let audio_ok = nexusvl_recorder::backend::linux::pulsesrc_available();
            assert_eq!(v["canCaptureSystemAudio"], audio_ok);
            assert_eq!(v["canCaptureMicrophone"], audio_ok);
        }
        #[cfg(not(all(feature = "native-recorder", any(windows, target_os = "linux"))))]
        {
            // No backend: honest unsupported snapshot, never a faked grant.
            assert_eq!(v["nativeAvailable"], false);
            assert_eq!(v["hasPermission"], false);
            assert!(v.get("backend").is_none());
        }
    }

    /// Fallback path is exercised directly so the macOS/Linux shapes are
    /// testable on any host (they're cfg-selected by `platform` string).
    #[test]
    fn fallback_snapshot_platform_shapes() {
        let win = platform_fallback_snapshot("windows");
        assert!(!win.native_available && !win.has_permission);
        assert_eq!(win.screen_capture.state, nexusvl_recorder::PermissionState::Unknown);

        let mac = platform_fallback_snapshot("macos");
        assert_eq!(mac.screen_capture.state, nexusvl_recorder::PermissionState::NotDetermined);
        assert!(mac.screen_capture.can_request && mac.screen_capture.needs_restart_after_grant);
        assert!(mac.can_exclude_own_windows);

        let lnx = platform_fallback_snapshot("linux");
        assert_eq!(lnx.screen_capture.state, nexusvl_recorder::PermissionState::NotApplicable);
        assert_eq!(lnx.source_picker_consent.state, nexusvl_recorder::PermissionState::NotDetermined);
        assert!(lnx.source_picker_consent.required && lnx.source_picker_consent.can_request);
    }
}
