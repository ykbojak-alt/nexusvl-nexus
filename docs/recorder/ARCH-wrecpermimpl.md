# ARCH W-REC-PERM-IMPL-SPEC — Native recorder permissions implementation spec (for DEVIN)

ОТ: t4 (ARCH) -> КОМУ: ALICE (t1) / DEVIN (impl)  
Дата: 2026-12-01  
Режим: **spec only, no code**. Основано на `ARCH-wrecperm.md`, `ARCH-wrecdrift.md`, `RECORDER-NATIVE-CONTRACT.md` sync draft, и текущем коде `ebaf4ac..37484f0`.

## 0. Goal

Реализовать R2 flip-blocker #3: структурная модель permissions/access для native recorder. Результат — additive API/UX contract: существующий `recorder_sources.hasPermission` сохраняется; добавляется `RecorderPermissionSnapshot`, per-source availability, permission commands, structured `recorder_start` errors.

## 1. Scope / non-goals

### In scope
- Permission/capability snapshot types (Rust + TS mirrors).
- Additive fields in `recorder_sources`.
- New Tauri commands for permission check/request/open-settings/relaunch.
- Structured error payload for `recorder_start` permission/picker failures.
- Windows behavior (screen no TCC; mic privacy recovery).
- macOS/Linux behavior contracts (gated by backend availability; stubs acceptable where backend not landed, but shape must be correct).

### Out of scope
- Implementing macOS SCK/Linux portal capture backends.
- Camera capture implementation (only permission slot in model).
- Changing `CaptureBackend` trait signature incompatibly (additive only if needed).
- R2 area picker UI commands (separate spec).

## 2. Canonical types

### 2.1 PermissionState

String enum, serialized as `snake_case` in Rust serde / snake_case strings in JSON wire (TS union of string literals).

| Value | Meaning |
|---|---|
| `granted` | Permission/capability available. |
| `denied` | User/OS denied. |
| `not_determined` | Not requested yet / unknown to OS prompt state. |
| `restricted` | Blocked by OS policy/MDM/sandbox/parental controls. |
| `not_applicable` | Platform has no such gate. |
| `unknown` | Probe failed; do not assume granted. |

### 2.2 PermissionKind

`screen_capture | microphone | camera | source_picker_consent`

### 2.3 RecoveryAction

`request_permission | open_settings | relaunch | reselect_source | disable_mic | disable_camera | none`

### 2.4 RecorderPermissionItem

```json
{
  "state": "granted",
  "required": true,
  "canRequest": false,
  "canOpenSettings": false,
  "needsRestartAfterGrant": false,
  "detail": null
}
```

Fields:
- `state: PermissionState`
- `required: boolean` — required for the currently requested mode/action; for snapshot default, screen required true, mic/camera required false unless requested.
- `canRequest: boolean`
- `canOpenSettings: boolean`
- `needsRestartAfterGrant: boolean` (screen capture only meaningful on macOS; false elsewhere)
- `detail?: string | null` — short machine-readable-ish human hint, not localized long text; UI localizes by state+kind+platform.

### 2.5 RecorderPermissionSnapshot

```json
{
  "schemaVersion": 1,
  "platform": "windows",
  "nativeAvailable": true,
  "backend": "windows-wgc",
  "screenCapture": { "state": "not_applicable", "required": true, "canRequest": false, "canOpenSettings": false, "needsRestartAfterGrant": false, "detail": null },
  "microphone": { "state": "unknown", "required": false, "canRequest": false, "canOpenSettings": true, "needsRestartAfterGrant": false, "detail": null },
  "camera": { "state": "not_determined", "required": false, "canRequest": false, "canOpenSettings": false, "needsRestartAfterGrant": false, "detail": null },
  "sourcePickerConsent": { "state": "not_applicable", "required": false, "canRequest": false, "canOpenSettings": false, "needsRestartAfterGrant": false, "detail": null },
  "canEnumerateSources": true,
  "canPickArea": true,
  "canCaptureSystemAudio": true,
  "canCaptureMicrophone": true,
  "canExcludeOwnWindows": false,
  "hasPermission": true
}
```

Rules:
- `hasPermission` = coarse compatibility boolean. True when screen capture can proceed for current platform flow (`screenCapture.state` in granted/not_applicable and no mandatory picker block before source list; Linux portal may be true with `sourcePickerConsent.required=true` because consent happens at start).
- `schemaVersion` = 1.

### 2.6 Source availability (additive)

Extend `CaptureSource` wire shape additively:

```json
{
  "id": "display:0",
  "kind": "display",
  "title": "Display 1",
  "width": 1920,
  "height": 1080,
  "isPrimary": true,
  "thumbnail": null,
  "available": true,
  "availability": "available",
  "reason": null
}
```

`availability`: `available | requires_permission | requires_picker | unavailable`.

## 3. Commands / API changes

### 3.1 Extend `recorder_sources` (additive, backward compatible)

Current response when native available:

```json
{
  "supported": true,
  "native": true,
  "backend": "windows-wgc",
  "hasPermission": true,
  "sources": [],
  "devices": [],
  "microphones": []
}
```

New additive response:

```json
{
  "supported": true,
  "native": true,
  "backend": "windows-wgc",
  "hasPermission": true,
  "permissions": { /* RecorderPermissionSnapshot */ },
  "sources": [ /* CaptureSource with additive availability fields */ ],
  "devices": [],
  "microphones": []
}
```

Compatibility: existing consumers reading only `supported/native/backend/hasPermission/sources/devices/microphones` continue to work.

### 3.2 New command: `recorder_permissions`

Request: no args (or optional `{ mode?: { mic?: boolean, camera?: boolean } }` future; MVP no args ok).

Response: `RecorderPermissionSnapshot`.

Use: preflight on recorder panel open, after settings change, after relaunch, after request/open settings.

### 3.3 New command: `recorder_request_screen_permission`

Behavior:
- Windows: returns snapshot; no OS prompt. `screenCapture.state` remains `not_applicable/granted`.
- macOS: triggers TCC registration/prompt; returns snapshot. May still not be granted until relaunch; set `needsRestartAfterGrant` when appropriate.
- Linux: no TCC; returns snapshot; picker consent is handled by start/picker flow.

Response: `RecorderPermissionSnapshot`.

### 3.4 New command: `recorder_request_microphone_permission`

Behavior:
- Windows: attempt lightweight mic probe/open where safe; if blocked, return `denied/unknown` with `canOpenSettings=true`.
- macOS: trigger mic TCC request.
- Linux: probe device availability/access.

Response: `RecorderPermissionSnapshot`.

### 3.5 New commands: settings/relaunch

- `recorder_open_screen_recording_settings() -> { ok: boolean }`
- `recorder_open_microphone_settings() -> { ok: boolean }`
- `recorder_open_camera_settings() -> { ok: boolean }` (optional R3 placeholder, can return unsupported)
- `recorder_relaunch() -> { ok: boolean }` (macOS needed; other platforms may return ok/no-op or unsupported)

Platform targets:
- macOS screen: `x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture`
- macOS mic: `...Privacy_Microphone`
- macOS camera: `...Privacy_Camera`
- Windows mic: `ms-settings:privacy-microphone`
- Windows camera: `ms-settings:privacy-webcam`
- Linux: no-op/unsupported unless desktop environment deep link known; return `ok=false, unsupported`.

## 4. `recorder_start` structured errors

Current: returns string error via `map_err(e)`. Add structured error payload in Tauri command error. The Tauri invoke error should be parseable by frontend.

### 4.1 Error shape

```json
{
  "code": "permission_denied",
  "permission": "microphone",
  "message": "Microphone access is blocked by OS privacy settings.",
  "recovery": "open_settings",
  "platform": "windows",
  "detail": "cpal default input open failed: ...optional..."
}
```

Fields:
- `code`: `permission_denied | permission_not_determined | permission_restart_required | picker_cancelled | source_unavailable | device_unavailable | unsupported | busy | invalid_spec | internal`
- `permission?`: `screen_capture | microphone | camera | source_picker_consent`
- `message`: stable English short message (UI may localize by code+permission+platform).
- `recovery?`: `RecoveryAction`
- `platform?`
- `detail?` (debug; do not show raw sensitive paths by default)

### 4.2 When to emit

| Scenario | code | permission | recovery |
|---|---|---|---|
| macOS screen TCC denied | `permission_denied` | `screen_capture` | `open_settings` |
| macOS screen TCC not determined | `permission_not_determined` | `screen_capture` | `request_permission` |
| macOS screen granted but restart required | `permission_restart_required` | `screen_capture` | `relaunch` |
| Windows/macOS mic privacy denied when mic requested | `permission_denied` | `microphone` | `open_settings` or `disable_mic` depending UX choice; prefer `open_settings` from command, UI offers disable-mic fallback |
| Linux portal picker cancelled | `picker_cancelled` | `source_picker_consent` | `reselect_source` |
| Linux portal unavailable | `unsupported` | `screen_capture` | `none` |
| Selected source disappeared | `source_unavailable` | - | `reselect_source` |
| Native backend missing/unsupported | `unsupported` | - | `none` |
| Already recording | `busy` | - | `none` |

## 5. File / code touch plan

> Branch naming suggestion: `feat/recorder-permissions-r2` (or team convention).

### Rust / desktop
- `apps/desktop/src-tauri/src/recorder_cmds.rs` — extend `recorder_sources`; add permission commands; map `recorder_start` errors to structured payload.
- `apps/desktop/src-tauri/src/recorder_native.rs` — optional helper for backend capability snapshot; keep backend() lookup.
- `apps/desktop/src-tauri/src/main.rs` (or command registration site) — register new Tauri commands.
- `crates/nexusvl-recorder/src/model.rs` or new `crates/nexusvl-recorder/src/permissions.rs` — shared permission types if reused outside desktop; otherwise desktop-local types acceptable, but TS mirror must match.
- `crates/nexusvl-recorder/src/backend/mod.rs` — optional additive trait methods/defaults for richer probes later; **do not break existing trait**. MVP can compute snapshot in desktop layer from existing `has_permission/list_sources/list_microphones`.
- `crates/nexusvl-recorder/src/backend/windows/wgc.rs` — no screen permission change; optional capability hints.

### Frontend / TS
- `apps/desktop/src/lib/types.ts` — add `PermissionState`, `RecorderPermissionItem`, `RecorderPermissionSnapshot`, `RecorderStartError`, source availability additive fields.
- Recorder UI store/api/components (`apps/desktop/src/features/recorder/*` or current recorder UI files) — preflight, badges, CTA buttons, error recovery.

### Docs
- `docs/release/RECORDER-NATIVE-CONTRACT.md` — add additive `permissions` field and new commands after implementation lands.
- `docs/RECORDER-LIMITATIONS.md` — update platform permission caveats.

## 6. JSON examples

### 6.1 Windows native, screen ok, mic unknown

```json
{
  "supported": true,
  "native": true,
  "backend": "windows-wgc",
  "hasPermission": true,
  "permissions": {
    "schemaVersion": 1,
    "platform": "windows",
    "nativeAvailable": true,
    "backend": "windows-wgc",
    "screenCapture": { "state": "not_applicable", "required": true, "canRequest": false, "canOpenSettings": false, "needsRestartAfterGrant": false, "detail": "WGC screen capture has no OS screen-recording TCC gate." },
    "microphone": { "state": "unknown", "required": false, "canRequest": false, "canOpenSettings": true, "needsRestartAfterGrant": false, "detail": null },
    "camera": { "state": "unknown", "required": false, "canRequest": false, "canOpenSettings": true, "needsRestartAfterGrant": false, "detail": null },
    "sourcePickerConsent": { "state": "not_applicable", "required": false, "canRequest": false, "canOpenSettings": false, "needsRestartAfterGrant": false, "detail": null },
    "canEnumerateSources": true,
    "canPickArea": true,
    "canCaptureSystemAudio": true,
    "canCaptureMicrophone": true,
    "canExcludeOwnWindows": false,
    "hasPermission": true
  },
  "sources": [
    { "id": "display:0", "kind": "display", "title": "Display 1", "width": 1920, "height": 1080, "isPrimary": true, "available": true, "availability": "available" }
  ],
  "devices": [],
  "microphones": [ { "deviceId": "mic:0", "label": "Microphone (Realtek)" } ]
}
```

### 6.2 macOS screen not determined

```json
{
  "schemaVersion": 1,
  "platform": "macos",
  "nativeAvailable": true,
  "backend": "macos-sck",
  "screenCapture": { "state": "not_determined", "required": true, "canRequest": true, "canOpenSettings": true, "needsRestartAfterGrant": true, "detail": null },
  "microphone": { "state": "not_determined", "required": false, "canRequest": true, "canOpenSettings": true, "needsRestartAfterGrant": false, "detail": null },
  "camera": { "state": "not_determined", "required": false, "canRequest": true, "canOpenSettings": true, "needsRestartAfterGrant": false, "detail": null },
  "sourcePickerConsent": { "state": "not_applicable", "required": false, "canRequest": false, "canOpenSettings": false, "needsRestartAfterGrant": false, "detail": null },
  "canEnumerateSources": false,
  "canPickArea": true,
  "canCaptureSystemAudio": true,
  "canCaptureMicrophone": true,
  "canExcludeOwnWindows": true,
  "hasPermission": false
}
```

### 6.3 Linux portal picker flow

```json
{
  "schemaVersion": 1,
  "platform": "linux",
  "nativeAvailable": true,
  "backend": "linux-portal",
  "screenCapture": { "state": "not_applicable", "required": true, "canRequest": false, "canOpenSettings": false, "needsRestartAfterGrant": false, "detail": "Consent is handled by xdg-desktop-portal picker." },
  "microphone": { "state": "unknown", "required": false, "canRequest": false, "canOpenSettings": false, "needsRestartAfterGrant": false, "detail": null },
  "camera": { "state": "unknown", "required": false, "canRequest": false, "canOpenSettings": false, "needsRestartAfterGrant": false, "detail": null },
  "sourcePickerConsent": { "state": "not_determined", "required": true, "canRequest": true, "canOpenSettings": false, "needsRestartAfterGrant": false, "detail": null },
  "canEnumerateSources": false,
  "canPickArea": false,
  "canCaptureSystemAudio": true,
  "canCaptureMicrophone": true,
  "canExcludeOwnWindows": false,
  "hasPermission": true
}
```

### 6.4 `recorder_start` error - macOS restart required

```json
{
  "code": "permission_restart_required",
  "permission": "screen_capture",
  "message": "Screen Recording permission was granted, but NexusVL must be restarted before capture can start.",
  "recovery": "relaunch",
  "platform": "macos"
}
```

### 6.5 `recorder_start` error - Linux picker cancelled

```json
{
  "code": "picker_cancelled",
  "permission": "source_picker_consent",
  "message": "Screen sharing was cancelled.",
  "recovery": "reselect_source",
  "platform": "linux"
}
```

## 7. Test / acceptance checklist (spec)

- [ ] `recorder_sources` still returns old fields; new `permissions` present when native available.
- [ ] `hasPermission` unchanged semantics on Windows.
- [ ] `recorder_permissions` returns snapshot with schemaVersion 1.
- [ ] Windows mic privacy denial maps to structured start error or preflight warning with `open_settings`.
- [ ] macOS denied/not_determined/restart-required states produce correct recovery actions.
- [ ] Linux picker cancel returns `picker_cancelled`, not generic internal error.
- [ ] No silent start failure: UI can render action from error code.
- [ ] TS types match Rust serde JSON names.

## 8. Delivery note

This spec is intentionally additive and compatibility-preserving. It resolves R2 flip-blocker #3 by defining the contract DEVIN can implement without guessing names/shapes. Where platform backends are not yet implemented (macOS/Linux), return shape-correct snapshots/capabilities and `unsupported/not_applicable/unknown` as appropriate; do not fake granted permissions.