//! Recorder permission/capability model (W-REC-PERM-IMPL).
//!
//! Wire contract from `docs/recorder/ARCH-wrecpermimpl.md`: additive,
//! backward-compatible snapshot exposed via `recorder_sources.permissions`
//! and the `recorder_permissions` command, plus structured `recorder_start`
//! error payloads. Types live in the recorder crate so the desktop commands
//! and any future backend share one serde shape; the platform probing itself
//! stays in the desktop layer (`recorder_native::permission_snapshot`).

use serde::{Deserialize, Serialize};

/// Snapshot schema version — bump on any breaking shape change.
pub const PERMISSION_SCHEMA_VERSION: u32 = 1;

/// Coarse OS permission/capability state (snake_case on the wire).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionState {
    Granted,
    Denied,
    NotDetermined,
    Restricted,
    /// The platform has no such gate (e.g. WGC screen capture on Windows).
    NotApplicable,
    /// Probe failed — callers must not assume granted.
    Unknown,
}

/// Which permission/capability an item or error refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionKind {
    ScreenCapture,
    Microphone,
    Camera,
    SourcePickerConsent,
}

/// UI-facing recovery hint carried by permission items and start errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryAction {
    RequestPermission,
    OpenSettings,
    Relaunch,
    ReselectSource,
    DisableMic,
    DisableCamera,
    None,
}

/// Per-source capture availability (additive `CaptureSource` fields).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceAvailability {
    #[default]
    Available,
    RequiresPermission,
    RequiresPicker,
    Unavailable,
}

/// One permission/capability slot inside the snapshot.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecorderPermissionItem {
    pub state: PermissionState,
    /// Required for the currently requested mode; screen is required by
    /// default, mic/camera only when the spec asks for them.
    pub required: bool,
    pub can_request: bool,
    pub can_open_settings: bool,
    /// True when a grant only takes effect after an app restart (macOS TCC).
    pub needs_restart_after_grant: bool,
    /// Short machine-readable-ish hint; the UI localizes by state+kind+platform.
    #[serde(default)]
    pub detail: Option<String>,
}

impl RecorderPermissionItem {
    pub fn new(state: PermissionState) -> Self {
        RecorderPermissionItem {
            state,
            required: false,
            can_request: false,
            can_open_settings: false,
            needs_restart_after_grant: false,
            detail: None,
        }
    }
}

/// `recorder_permissions` response / `recorder_sources.permissions` payload.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecorderPermissionSnapshot {
    pub schema_version: u32,
    /// `"windows" | "macos" | "linux" | …` — the runtime platform id.
    pub platform: String,
    /// A native capture backend is compiled in AND reports support.
    pub native_available: bool,
    /// Backend id (e.g. `"windows-wgc"`); absent when `native_available` is false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<String>,
    pub screen_capture: RecorderPermissionItem,
    pub microphone: RecorderPermissionItem,
    pub camera: RecorderPermissionItem,
    pub source_picker_consent: RecorderPermissionItem,
    pub can_enumerate_sources: bool,
    pub can_pick_area: bool,
    pub can_capture_system_audio: bool,
    pub can_capture_microphone: bool,
    pub can_exclude_own_windows: bool,
    /// Coarse compatibility boolean: screen capture can proceed for the
    /// current platform flow (see ARCH-wrecpermimpl §2.5 rules).
    pub has_permission: bool,
}

impl RecorderPermissionSnapshot {
    /// Shape-correct snapshot for a platform with NO usable native backend:
    /// everything reports honestly (`nativeAvailable:false`, `hasPermission:false`,
    /// states `unknown`/`not_applicable`) — never a faked `granted`.
    pub fn unsupported(platform: &str) -> Self {
        let mut screen = RecorderPermissionItem::new(PermissionState::Unknown);
        screen.required = true;
        screen.detail = Some("native capture backend is not available in this build".into());
        // Linux consent happens inside the portal picker at start time.
        #[cfg(target_os = "linux")]
        let picker = {
            let mut p = RecorderPermissionItem::new(PermissionState::NotDetermined);
            p.required = true;
            p.can_request = true;
            p
        };
        #[cfg(not(target_os = "linux"))]
        let picker = RecorderPermissionItem::new(PermissionState::NotApplicable);
        RecorderPermissionSnapshot {
            schema_version: PERMISSION_SCHEMA_VERSION,
            platform: platform.to_string(),
            native_available: false,
            backend: None,
            screen_capture: screen,
            microphone: RecorderPermissionItem::new(PermissionState::Unknown),
            camera: RecorderPermissionItem::new(PermissionState::Unknown),
            source_picker_consent: picker,
            can_enumerate_sources: false,
            can_pick_area: false,
            can_capture_system_audio: false,
            can_capture_microphone: false,
            can_exclude_own_windows: false,
            has_permission: false,
        }
    }
}

/// Structured `recorder_start` rejection (ARCH-wrecpermimpl §4). Serialized
/// as the Tauri invoke error payload — the frontend parses `code`/`recovery`.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecorderStartError {
    /// `permission_denied | permission_not_determined |
    /// permission_restart_required | picker_cancelled | source_unavailable |
    /// device_unavailable | unsupported | busy | invalid_spec | internal`
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permission: Option<PermissionKind>,
    /// Stable short English message; UI may localize by code+permission+platform.
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<RecoveryAction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    /// Debug detail (never show raw sensitive paths by default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl RecorderStartError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        RecorderStartError {
            code: code.to_string(),
            permission: None,
            message: message.into(),
            recovery: None,
            platform: None,
            detail: None,
        }
    }

    pub fn permission(mut self, kind: PermissionKind, recovery: RecoveryAction) -> Self {
        self.permission = Some(kind);
        self.recovery = Some(recovery);
        self
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn platform(mut self, platform: &str) -> Self {
        self.platform = Some(platform.to_string());
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_serializes_camel_case_wire_shape() {
        let snap = RecorderPermissionSnapshot::unsupported("windows");
        let v = serde_json::to_value(&snap).unwrap();
        assert_eq!(v["schemaVersion"], 1);
        assert_eq!(v["platform"], "windows");
        assert_eq!(v["nativeAvailable"], false);
        assert_eq!(v["hasPermission"], false);
        assert_eq!(v["screenCapture"]["state"], "unknown");
        assert_eq!(v["screenCapture"]["required"], true);
        assert_eq!(v["microphone"]["state"], "unknown");
        assert!(v.get("backend").is_none(), "backend omitted when unavailable");
    }

    #[test]
    fn unsupported_linux_marks_picker_consent() {
        // `unsupported()` cfg-selects on the BUILD target — the linux picker
        // shape is only asserted when actually compiling for linux; the
        // desktop layer re-shapes per requested platform regardless.
        let snap = RecorderPermissionSnapshot::unsupported("linux");
        let v = serde_json::to_value(&snap).unwrap();
        #[cfg(target_os = "linux")]
        {
            assert_eq!(v["sourcePickerConsent"]["state"], "not_determined");
            assert_eq!(v["sourcePickerConsent"]["required"], true);
        }
        #[cfg(not(target_os = "linux"))]
        {
            assert_eq!(v["sourcePickerConsent"]["state"], "not_applicable");
        }
    }

    #[test]
    fn start_error_serializes_structured_payload() {
        let e = RecorderStartError::new("permission_restart_required", "restart needed")
            .permission(PermissionKind::ScreenCapture, RecoveryAction::Relaunch)
            .platform("macos");
        let v = serde_json::to_value(&e).unwrap();
        assert_eq!(v["code"], "permission_restart_required");
        assert_eq!(v["permission"], "screen_capture");
        assert_eq!(v["recovery"], "relaunch");
        assert_eq!(v["platform"], "macos");
        assert!(v.get("detail").is_none());
    }

    #[test]
    fn state_and_kind_wire_names_are_snake_case() {
        assert_eq!(
            serde_json::to_value(PermissionState::NotApplicable).unwrap(),
            "not_applicable"
        );
        assert_eq!(
            serde_json::to_value(PermissionKind::SourcePickerConsent).unwrap(),
            "source_picker_consent"
        );
        assert_eq!(
            serde_json::to_value(RecoveryAction::ReselectSource).unwrap(),
            "reselect_source"
        );
        assert_eq!(
            serde_json::to_value(SourceAvailability::RequiresPermission).unwrap(),
            "requires_permission"
        );
    }
}
