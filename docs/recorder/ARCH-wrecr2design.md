# ARCH W-REC-R2-DESIGN — Region picker, mic, permissions, NEXUS shell fit (read-only)

ОТ: t4 (ARCH) -> КОМУ: ALICE (t1)  
Дата: 2026-12-01  
Режим: read-only. Код не изменялся. Опирается на R1 (`ARCH-wrecr1design.md`) и Capptivo reference `D:\Temp\capptivo-recon @2ad85b0`.

## 0. Scope

R2 покрывает:
1. **Region picker overlay** — выбор области экрана для partial capture.
2. **Mic (cpal devices/warm-up)** — нативное перечисление микрофонов, стабильные IDs, warm/cool перед записью.
3. **TCC/permission UX для Win+macOS** — проверка/запрос/настройки/поведение после grant.
4. **Интеграция в NEXUS shell** — как это встраивается в NexusVL desktop (Tauri v2 + React).

Вне R2: camera bubble, annotations editor, captions, full editor/wgpu export, Linux portal parity details (упоминаем только точки совместимости).

## 1. Region picker overlay

### 1.1 Reference (Capptivo)

- `src-tauri/src/area_picker.rs`: полноэкранный прозрачный overlay webview на virtual desktop (`area.html`), `AreaPickState.pending: Mutex<Option<mpsc::Sender<Option<CaptureAreaSelection>>>>`.
- Flow: `pick_capture_area()` скрывает recorder popover, открывает/переиспользует overlay window, ждёт result через oneshot-like mpsc; `complete_area_pick(x,y,w,h)` конвертирует coords в display-local crop через virtual desktop + `resolve_selection`; `cancel_area_pick()` скрывает и отправляет None.
- Post-pick guide: отдельный маленький click-through border window (`area-frame`) с outset, не fullscreen dim (Windows freeze issue). `FRAME_EPOCH` защищает от stale deferred show.
- Crop: `CaptureCrop { x,y,width,height }` в display-local logical points; `CaptureAreaSelection { source_id: "display:{id}", crop }`.

### 1.2 Proposed NexusVL design

#### Data types

```rust
pub struct CaptureCrop {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64, // display-local logical points
}

pub struct CaptureAreaSelection {
    pub source_id: String, // "display:{id}"
    pub crop: CaptureCrop,
}
```

`RecorderConfig` gets `crop: Option<CaptureCrop>` (R1 already assumed; R2 makes it user-selectable).

#### Commands (desktop Tauri adapter)

```rust
pick_capture_area() -> Result<CaptureAreaSelection, RecorderError>
complete_area_pick(x: f64, y: f64, width: f64, height: f64) -> Result<(), RecorderError>
cancel_area_pick() -> ()
show_area_frame_guide(selection: CaptureAreaSelection) -> Result<(), RecorderError>
hide_area_frame_guide() -> ()
```

Core logic for geometry/crop normalization lives in recorder-core or desktop adapter module with no UI framework assumptions except window handle injection; platform-specific window creation stays in desktop shell.

#### Overlay window behavior

- Single reusable webview window label `recorder-area-picker` (or equivalent). Transparent, frameless, always-on-top, no shadow, skip taskbar, `accept_first_mouse`, virtual-desktop bounds.
- On open: emit `area-picker://reset` before show to avoid stale rect flash.
- User drags rectangle in webview; frontend sends physical/logical coords (be explicit in contract) to `complete_area_pick`; Esc/cancel calls `cancel_area_pick`.
- On complete/cancel: hide picker, restore recorder UI focus.

#### Coordinate contract

- Picker UI reports coords relative to overlay's virtual-desktop top-left in CSS/logical pixels.
- Rust converts to global desktop coords, resolves owning display, produces display-local crop in same space backend expects (scap/WGC source rect space). Clamp to display bounds; reject tiny/invalid rect (< min size, e.g. 16x16).
- DPI: use window scale factor / monitor effective DPI per platform. Windows is per-monitor-DPI-aware in NexusVL desktop; conversion must be explicit.

#### Frame guide

- After selection, show small click-through border window sized to crop + outset; no dimmed full-screen capture. Needed especially on Windows where fullscreen dim webviews freeze.
- `hide_area_frame_guide` on stop/cancel/source change. Epoch guard prevents stale async show.

#### Platform notes

- **Windows:** WGC can crop via source rect; overlay must not be captured in final video (exclude overlay HWND where supported). Click-through guide uses Win32 window styles.
- **macOS:** crop in display-local points; overlay excluded via window level/sharing type as needed. SCK/SCStream filter excludes own windows.
- **Linux:** portal capture may not allow arbitrary app overlay exclusion in the same way; R2 can gate region picker by capability `can_pick_area`/`can_exclude_overlays`.

## 2. Mic (cpal devices/warm-up)

### 2.1 Reference (Capptivo)

- `mic_devices.rs`: native enumeration, no WebView `getUserMedia` for listing (avoids tearing down camera bubble on macOS). `MicrophoneDevice { device_id, label }`. On macOS/Windows device_id is cpal `DeviceId` string; Linux uses Pulse source name as id.
- `mic_warm.rs`: `warm_microphone(device_id,label)`, `cool_microphone()`; macOS/Windows open cpal input and discard samples to pay Bluetooth open latency before Record; Linux Pulse warm is no-op.
- `commands/recording.rs`: `list_microphones`, `warm_microphone`, `cool_microphone`.

### 2.2 Proposed NexusVL design

#### Types

```rust
pub struct MicrophoneDevice {
    pub device_id: String, // stable id for config/reopen
    pub label: String,
}

pub struct MicSelection {
    pub device_id: Option<String>,
    pub label: Option<String>, // fallback match hint
}
```

`RecorderConfig` adds `capture_microphone: bool`, `microphone_device_id: Option<String>`, `microphone_label: Option<String>`.

#### Enumeration

- Use `cpal` on Windows/macOS for device list and capture; Linux can use Pulse source names for capture with cpal/label fallback as Capptivo does. Pin `cpal >= 0.17` (Capptivo note: 0.16 segfaults on macOS 26+ CoreAudio HAL enumeration).
- Sort by lowercase label; filter obviously unusable devices only if necessary. Never return empty ids/labels.
- Do not use WebView `getUserMedia` for recorder mic enumeration/selection; WebView mic permission is separate from native recorder capture.

#### Warm-up

```rust
pub fn warm_microphone(device_id: Option<&str>, label: Option<&str>) -> Result<(), RecorderError>;
pub fn cool_microphone();
```

- **macOS/Windows:** open selected cpal input stream, discard samples, keep handle in process-wide slot until cool/start. Warm miss is soft-fail; cold open on Record still possible.
- **Linux:** no-op or lightweight Pulse source probe; avoid holding device unnecessarily.
- Warm on mic selection/toggle-on; cool on toggle-off, recorder window close, or after recording start hands off to active capture.

#### Capture integration

- `CaptureHandle.mic_audio: Option<Receiver<RawAudio>>` from R1.
- Capture backend/encoder lock mic format after first non-empty chunk; pad silence to epoch timeline like system audio.
- Mute flag: discard PCM before write but keep timeline padding (prevents desync on unmute).

#### UX

- Recorder bar: mic toggle, device dropdown, level meter (R2.1 optional). Device list refreshed on menu open; handle unplugged device gracefully (fallback default + warning).

## 3. TCC / Permission UX (Win+macOS)

### 3.1 Reference (Capptivo)

- `permissions.rs`: `PermissionState { Granted,Denied,NotDetermined,Unknown }`, `PermissionStatus { screen_recording,microphone,camera,can_record }`. `screen_recording_settings_url()` returns macOS deep link `x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture`; None on Windows/Linux.
- `capabilities.rs`: `needs_restart_after_permission` true on macOS, false on Windows. Linux no screen grant but portal dialog is permission flow.
- `commands/recording.rs`: `check_permissions`, `request_screen_permission`, `open_screen_recording_settings`, `platform_capabilities`, `relaunch`.

### 3.2 Proposed NexusVL permission model

```rust
pub enum PermissionState { Granted, Denied, NotDetermined, Restricted, Unknown }

pub struct RecorderPermissions {
    pub screen_recording: PermissionState,
    pub microphone: PermissionState,
    pub camera: PermissionState, // R3 camera bubble
    pub can_record_screen: bool,
    pub needs_restart_after_screen_grant: bool,
}
```

#### macOS (TCC)

- **Screen recording:** required for screen/window capture. Query via capture backend/TCC-aware probe. `request_screen_permission()` triggers OS prompt or registers app; grant may require app restart to take effect. UI must show explicit "Open System Settings" and "Relaunch NexusVL" actions.
- **Microphone:** native mic capture uses OS mic permission. Query/request before warm/start; if denied, show settings deep link `Privacy_Microphone`.
- **Camera:** only when camera bubble enabled (R3).
- **UX rule:** never start capture silently when permission is Denied/NotDetermined; preflight before countdown.

#### Windows

- **Screen recording:** no OS screen-recording TCC gate; `screen_recording=Granted`/not applicable in effect. `can_enumerate_sources/can_pick_area` depend on WGC support.
- **Microphone:** Windows privacy settings can block mic. Check device access; if capture open fails with access denied, surface actionable message and open `ms-settings:privacy-microphone`.
- **Camera:** Windows privacy settings; R3.
- **Restart:** not needed after permission grant.

#### Commands

```rust
recorder_check_permissions() -> RecorderPermissions
recorder_request_screen_permission() -> RecorderPermissions
recorder_request_microphone_permission() -> RecorderPermissions
recorder_open_screen_recording_settings() -> Result<(), RecorderError>
recorder_open_microphone_settings() -> Result<(), RecorderError>
recorder_platform_capabilities() -> RecorderCapabilities
recorder_relaunch() -> ()
```

`RecorderCapabilities` includes `can_enumerate_sources`, `can_pick_area`, `can_track_cursor`, `can_capture_system_audio`, `can_capture_microphone`, `can_exclude_overlays`, `needs_restart_after_permission`, `os`.

## 4. Fit into NEXUS shell

### 4.1 Current NexusVL shape

- Desktop Tauri v2 app with `src-tauri/src/*_cmds.rs` commands, `main.rs` manages state/command registration.
- Existing `recorder_cmds.rs` and `RecorderSlot` are sidecar-bridge oriented (Capptivo launch/import/start/stop over JSON sidecar protocol). Keep as legacy/fallback.
- Settings already contain recorder-related fields (e.g. `recorder_enabled`, import dir in main scan). Native recorder should extend settings, not fork them.

### 4.2 Proposed integration

#### Rust (desktop)

```text
apps/desktop/src-tauri/src/
  recorder_cmds.rs          # keep; split or add native subcommands
  recorder_native_cmds.rs   # or sectioned module: pick area, mic, permissions, native start/stop
  recorder_state.rs         # RecorderSlot/AppState integration for native controller
```

Register commands in `main.rs` behind feature flag / setting. `AppState` holds `Arc<RecorderController>` or managed slot with `Mutex<Option<NativeRecorderSession>>`.

#### Frontend (React)

```text
apps/desktop/src/
  features/recorder/
    api.ts                  # tauri invoke wrappers
    store.ts                # Zustand state, event subscription
    components/
      RecorderBar.tsx
      SourcePicker.tsx
      AreaPickerOverlay.tsx  # route/window or dedicated webview
      MicSelect.tsx
      PermissionGate.tsx
    hooks/useRecorderCapabilities.ts
```

Use NexusVL design system (Tailwind/shadcn/lucide) — no Capptivo branding/UI copy. Recorder bar can live as dock/panel or dedicated route depending on existing NexusVL UX; avoid invasive shell rewrite in R2.

#### Windows/webviews

- Main NexusVL window stays primary.
- Area picker may be separate Tauri webview window (transparent overlay) for reliable fullscreen/always-on-top behavior. Reuse pattern only if NexusVL shell already allows multi-webview; NexusVL has `unstable` tauri feature already.
- Frame guide: tiny border window/webview, click-through.

#### Settings

Add recorder settings block:
- backend: `sidecar|native` (migration)
- quality/fps
- default audio source
- save/import destination behavior
- permission status shortcuts

### 4.3 Feature flags / rollout

- `native-recorder` cargo feature in desktop crate, off by default initially.
- Runtime setting `recorder_native_enabled` gates UI exposure.
- Keep sidecar import/launch path for fallback until native parity is acceptable.

## 5. Risks / open decisions

1. **Multi-webview overlay in NexusVL:** confirm stable on Win/macOS with current tauri unstable usage. Fallback: native OS overlay window or full-screen in main window (riskier on Windows).
2. **Mic permission model split:** WebView getUserMedia vs native cpal capture can confuse users. UI copy must be explicit.
3. **Linux scope:** R2 targets Win+macOS per request; Linux region picker/mic needs portal/Pulse specifics and capability gating.
4. **Area picker exclusion:** recorded output must not include picker/guide/border windows. Needs per-platform window exclusion tests.
5. **Warm mic lifetime:** process-wide warm stream can hold device; ensure cool on all exit paths.
6. **Existing `recorder_cmds.rs` evolution:** extend carefully to avoid breaking sidecar flow and library import scan.

## Bottom line

- **Region picker:** reusable transparent overlay webview + display-local crop conversion + click-through frame guide; commands `pick/complete/cancel/show/hide guide`.
- **Mic:** native cpal enumeration (>=0.17), stable device ids, warm/cool for macOS/Windows, Pulse-aware behavior for Linux later; no WebView getUserMedia for recorder device selection.
- **Permissions Win+macOS:** explicit permission/capability model; macOS TCC needs settings deep link + possible relaunch; Windows has no screen-recording gate but has mic privacy/settings failure path.
- **NEXUS shell fit:** extend existing `recorder_cmds.rs`/RecorderSlot with native controller behind feature+setting; add recorder feature UI in NexusVL design system; reuse multi-webview only where proven; keep sidecar fallback during migration.