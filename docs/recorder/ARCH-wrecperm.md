# ARCH W-REC-PERM-DESIGN — Native recorder permissions/access model (read-only)

ОТ: t4 (ARCH) -> КОМУ: ALICE (t1)  
Дата: 2026-12-01  
Режим: read-only design. Код не изменялся.  
Назначение: закрыть R2 flip-blocker #3 (permissions model) до реализации. Опирается на `ARCH-wrecr2design.md` §3, `ARCH-wrecmac.md` §9, `ARCH-wreclinux.md` §9, `RECORDER-NATIVE-CONTRACT.md` (as-is/sync draft), и текущий код `ebaf4ac..37484f0`.

## 1. Problem / why this is a flip blocker

Native recorder нельзя безопасно flip-нуть без явной модели разрешений: UX должен предсказуемо объяснять, почему запись недоступна, что запросить, где открыть настройки, и что делать после отказа/restart. Сейчас код имеет только минимальный сигнал:

- `CaptureBackend::has_permission() -> bool` / `request_permission() -> Result<()>` (`crates/nexusvl-recorder/src/backend/mod.rs`).
- `WgcBackend::has_permission() = true`, `request_permission() = Ok(())` (`backend/windows/wgc.rs`) — корректно для screen capture на Windows, но недостаточно для mic/privacy/picker consent.
- `recorder_sources` возвращает `hasPermission: backend.has_permission()` при наличии native backend (`apps/desktop/src-tauri/src/recorder_cmds.rs`).

Этого недостаточно: permission state не различает screen vs mic vs camera; нет состояния Denied/NotDetermined/Restricted; нет recovery UX; нет Linux portal consent semantics; нет macOS restart-after-grant contract.

## 2. Design goals

1. **Единая модель** для Win/macOS/Linux, с platform-specific semantics.
2. **Не ломать текущий контракт**: `recorder_sources.hasPermission` остаётся (screen capture coarse signal), но дополняется структурой.
3. **Preflight before capture**: пользователь видит блокер до countdown/start.
4. **Actionable recovery**: каждый denied/not-determined state имеет конкретное действие (request, open settings, relaunch, re-pick source).
5. **No silent failure**: `recorder_start` не должен падать непрозрачно при permission denial.

## 3. Proposed permission model

### 3.1 States

```ts
type PermissionState =
  | 'granted'
  | 'denied'
  | 'not_determined'
  | 'restricted'      // OS policy/MDM/parental/sandbox restriction
  | 'not_applicable'  // platform has no such gate
  | 'unknown';        // probe failed / cannot determine
```

### 3.2 Capability/permission snapshot

```ts
interface RecorderPermissionSnapshot {
  schemaVersion: 1;
  platform: 'windows' | 'macos' | 'linux' | 'other';
  nativeAvailable: boolean;
  backend?: string;

  screenCapture: {
    state: PermissionState;
    required: boolean;
    canRequest: boolean;          // can app trigger prompt/API?
    canOpenSettings: boolean;
    needsRestartAfterGrant: boolean;
    detail?: string;
  };

  microphone: {
    state: PermissionState;
    required: boolean;            // true only when mic requested/enabled
    canRequest: boolean;
    canOpenSettings: boolean;
    detail?: string;
  };

  camera: {                       // R3 camera track; not required for screen-only
    state: PermissionState;
    required: boolean;
    canRequest: boolean;
    canOpenSettings: boolean;
    detail?: string;
  };

  sourcePickerConsent: {          // Linux portal / any picker-mediated consent
    state: PermissionState;       // granted after successful pick, not_determined before, denied on cancel
    required: boolean;
    canRequest: boolean;          // opening picker is the request
    detail?: string;
  };

  canEnumerateSources: boolean;
  canPickArea: boolean;
  canCaptureSystemAudio: boolean;
  canCaptureMicrophone: boolean;
  canExcludeOwnWindows: boolean;

  // coarse compatibility field (existing)
  hasPermission: boolean;         // == screenCapture allows start for current platform flow
}
```

`hasPermission` keeps backward compatibility for existing UI; new UI should use the structured snapshot.

### 3.3 Per-source availability

`recorder_sources` should expose per-source availability where relevant:

```ts
interface CaptureSource {
  id: string;
  kind: 'display' | 'window' | 'device';
  title: string;
  width: number;
  height: number;
  isPrimary: boolean;
  thumbnail?: string | null;
  available?: boolean;            // default true
  availability?: 'available' | 'requires_permission' | 'requires_picker' | 'unavailable';
  reason?: string;
}
```

Windows/macOS current backends can keep `available=true`. Linux portal backend may return a virtual source like `portal:auto` with `availability='requires_picker'`.

## 4. Platform matrix

| Concern | Windows (current native) | macOS (planned native) | Linux (planned native) |
|---|---|---|---|
| Screen capture gate | No TCC-style screen recording permission. WGC availability/desktop session matters. | TCC Screen Recording required (`Privacy_ScreenCapture`). | No TCC; xdg-desktop-portal screencast dialog is consent gate. |
| `screenCapture.state` | `not_applicable` or `granted` when WGC supported in interactive session; `unknown` on probe failure. | `granted/denied/not_determined/restricted/unknown` from TCC probe. | `not_applicable` for OS TCC; actual consent represented by `sourcePickerConsent`. |
| Screen capture request | None; ensure supported/session. | Trigger TCC registration/prompt via capture API; may still show not granted until restart. | Request = open portal picker during `start` or explicit preflight picker. |
| Restart after grant | No. | **Yes, often required** (`needsRestartAfterGrant=true`). | No. |
| Mic | Windows microphone privacy settings can block. Native cpal device open may fail/access denied. | macOS microphone TCC. Separate from screen recording. | Pulse/PipeWire source access; usually no TCC, but device/session can be unavailable/denied by sandbox. |
| System audio | WASAPI loopback via cpal; no separate TCC, but device availability matters. | SCK companion/system audio tied to screen capture flow; no separate mic TCC, but capture permission required. | PipeWire/Pulse monitor; portal capture gives stream, audio capture via monitor/source. |
| Camera | R3+; Windows camera privacy settings / WebView getUserMedia permission split. | Camera TCC for camera track. | Portal/camera device permissions vary. |
| User-facing blocker text | "Screen recording unavailable in this session" / "Microphone access blocked in Windows Privacy Settings". | "NexusVL needs Screen Recording permission" + Open Settings + Relaunch. | "Choose a screen/window to share" / "Screen sharing cancelled". |

## 5. UX flow

### 5.1 Recorder open / preflight

On recorder panel open or before enabling Record:

1. Call `recorder_permissions()` (new) or extended `recorder_sources()`.
2. Compute blockers from requested mode:
   - screen-only: screen capture + picker consent if needed.
   - +mic: microphone state required.
   - +camera: camera state required.
3. Show inline status badges, not modal spam.

### 5.2 `recorder_sources` UX

- Keep existing `hasPermission` boolean for backward compatibility.
- Add `permissions` snapshot and per-source `availability/reason`.
- Windows: sources listed normally; `hasPermission=true` when WGC supported. If mic privacy blocked, mic picker shows warning but screen sources remain available.
- macOS: if screen TCC not granted, return `sources: []` or sources with `availability='requires_permission'` depending backend probe capability; include actionable permission snapshot. Do not fake source thumbnails.
- Linux portal: return virtual picker source when enumeration is impossible: `{id:"portal:auto", kind:"display", title:"Choose screen or window…", availability:"requires_picker"}`. Real portal choice happens at start.

### 5.3 Start flow

Before `recorder_start`:

- **Windows:** no screen TCC prompt. Validate WGC support/session. If mic enabled, probe/open mic early enough to surface privacy denial; if denied, offer "Record without microphone" or "Open microphone settings".
- **macOS:** if screen not granted, block start with CTA: `Request permission` / `Open Screen Recording settings` / `Relaunch NexusVL` (if restart needed). If mic requested and denied, allow screen-only fallback after explicit user choice.
- **Linux:** starting with portal source opens system picker dialog. Cancel is not an error crash; return structured cancellation (`cancelled=true` or specific error code) so UI returns to idle.

`recorder_start` must return structured errors:

```ts
type RecorderStartError = {
  code:
    | 'permission_denied'
    | 'permission_not_determined'
    | 'permission_restart_required'
    | 'picker_cancelled'
    | 'source_unavailable'
    | 'device_unavailable'
    | 'unsupported'
    | 'busy'
    | 'internal';
  permission?: 'screenCapture' | 'microphone' | 'camera' | 'sourcePickerConsent';
  message: string;
  recovery?: 'request_permission' | 'open_settings' | 'relaunch' | 'reselect_source' | 'disable_mic' | 'none';
}
```

### 5.4 Denial / recovery UX

| Case | UI | Recovery |
|---|---|---|
| macOS Screen Recording denied | Blocking banner in recorder panel | Open Settings; after grant show "Restart NexusVL to finish enabling screen recording" |
| macOS Screen Recording not determined | Preflight CTA | Request permission; then recheck; if still not determined/granted, show settings+restart hint |
| macOS mic denied | Non-blocking if screen-only possible | Open Mic Settings, or disable mic and continue |
| Windows mic denied | Non-blocking for screen-only | Open `ms-settings:privacy-microphone`, or disable mic |
| Linux picker cancelled | No error toast spam | Return to idle; keep previous selection |
| Linux portal unavailable | Blocking | Show "Screen capture requires xdg-desktop-portal + PipeWire screencast support" |
| Source disappeared/unavailable | Inline warning | Refresh sources / reselect |

## 6. Proposed API additions (design-only until implemented)

> **Status:** proposed. Per drift audit, these commands are not currently implemented. Do not document as available in contract until landed.

```rust
recorder_permissions() -> RecorderPermissionSnapshot
recorder_request_screen_permission() -> RecorderPermissionSnapshot
recorder_request_microphone_permission() -> RecorderPermissionSnapshot
recorder_open_screen_recording_settings() -> Result<(), String>
recorder_open_microphone_settings() -> Result<(), String>
recorder_open_camera_settings() -> Result<(), String> // R3
recorder_relaunch() -> Result<(), String> // macOS restart-after-grant
```

`recorder_sources()` should be extended additively:

```json
{
  "supported": true,
  "native": true,
  "backend": "windows-wgc",
  "hasPermission": true,
  "permissions": { "...RecorderPermissionSnapshot..." },
  "sources": [ { "...", "available": true, "availability": "available" } ],
  "devices": [],
  "microphones": []
}
```

## 7. Implementation notes / mapping to current code

- Keep `CaptureBackend::has_permission()` / `request_permission()` for coarse screen-capture gate; add richer desktop-side probe because mic/camera/privacy are not fully expressible by the current backend trait.
- `WgcBackend`: screen `not_applicable/granted` depending on support; `request_permission` no-op. Mic permission should be probed by attempting device open or checking OS privacy API where feasible; do not block screen recording.
- macOS backend (future): implement TCC probes; `request_permission` may trigger prompt but snapshot must expose `needsRestartAfterGrant`.
- Linux backend (future): `has_permission` can remain true for TCC-less screen capture, but `sourcePickerConsent` drives UX.
- Add structured error codes in `recorder_start`/pipeline errors (`RecorderError` variants or error payload mapping) so frontend can render recovery actions deterministically.

## 8. Acceptance criteria (R2 flip blocker)

- [ ] `recorder_sources`/`recorder_permissions` exposes structured screen/mic/camera/picker state.
- [ ] Existing `hasPermission` preserved.
- [ ] macOS UX handles not-determined/denied/restart-after-grant.
- [ ] Windows UX distinguishes screen supported vs mic privacy blocked.
- [ ] Linux UX handles portal picker consent/cancel/unavailable without crashy errors.
- [ ] `recorder_start` returns actionable structured permission errors.
- [ ] No permission path causes silent recording failure.

## Bottom line

R2 permission blocker закрывается не добавлением ad-hoc checks, а введением **структурного permission snapshot** поверх существующего `hasPermission`. Windows: screen TCC нет, mic — privacy settings/recovery. macOS: Screen Recording + Mic TCC, restart-after-grant обязателен в UX. Linux: portal picker — consent flow, cancel/unavailable должны быть нормальными состояниями. Кодовые команды для этого пока design-only; текущий contract нужно расширять additively, не ломая `recorder_sources.hasPermission`.