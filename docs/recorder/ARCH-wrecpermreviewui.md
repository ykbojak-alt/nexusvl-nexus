# ARCH W-REC-PERMUI-REVIEW — SPARK 40f5724 vs spec

ОТ: t4 (ARCH) -> КОМУ: ALICE (t1)  
Дата: 2026-12-01  
Режим: read-only review. Код не изменялся.  
Scope: `40f5724` (`W-REC-PERM-UI: permissions panel + camera UI fix (faceCam wire sync, PiP srcObject guard)`) в `D:\nexus\captae-nexus`. Сверка с `docs/recorder/ARCH-wrecpermimpl.md` (schema/types/commands/error codes/recovery) и с предыдущим review `ARCH-wrecpermreview.md`.

## Verdict

**Partial accept / needs follow-up wiring.** Camera/PiP fix выглядит корректным и TS `camera -> faceCam` выравнивает wire name с Rust `RecordingSpec.face_cam` (`camelCase`). `PermissionPanel.tsx` создан и покрывает snapshot states/recovery actions на уровне UI-компонента, но **не подключён** в `Record.tsx` (нет импорта/рендера/fetch/actions). Обработка structured `recorder_start` error codes/recovery в UI не добавлена; i18n строки для части ошибок есть, но runtime mapping отсутствует.

## 1. Files changed by 40f5724

| File | Change | Assessment |
|---|---|---|
| `apps/desktop/src/pages/record/PermissionPanel.tsx` | Added | New panel component; not wired into page. |
| `apps/desktop/src/pages/record/RecordingView.tsx` | Modified | `camera -> faceCam`, PiP srcObject guarded by effect. Looks good. |
| `apps/desktop/src/pages/record/CaptureOptions.tsx` | Modified | Switch binds `faceCam`; matches types. |
| `apps/desktop/src/pages/record/types.ts` | Modified | `RecordingSpec/CaptureConfig/DEFAULT_CAPTURE/toSpec` use `faceCam`. Matches Rust serde camelCase. |
| `apps/desktop/src/i18n/locales/en/common.json` | Modified | Added permission/error strings. |
| `apps/desktop/src/i18n/locales/ru/common.json` | Modified | Added permission/error strings. |

Not changed: `apps/desktop/src/pages/Record.tsx`, record store/api layer, no `recorder_permissions` call, no start-error parsing.

## 2. Spec coverage — permission states/recovery/actions

### States
`PermissionPanel` covers all 6 `PermissionState` values with labels, colors, icons: `granted, denied, not_determined, restricted, not_applicable, unknown`. **OK**.

### Recovery/actions
Panel handles snapshot-driven actions:
- `item.canRequest` -> "Request permission" (`request_permission`) **OK**
- `item.canOpenSettings` -> "Open settings" (`open_settings`) **OK**
- `item.needsRestartAfterGrant` -> "Relaunch" (`relaunch`) **OK**
- `recoveryIcon/label` includes `reselect_source` **partial** (icon/label exists, but no button rendered from item state; no `reselect_source` action prop path)

Not covered in panel UI:
- `disable_mic`, `disable_camera`, `none` from `RecoveryAction` union — **gap** (low; can be handled by start-error UI rather than snapshot panel).
- Panel does not take/interpret structured `RecorderStartError.recovery` — it only renders snapshot flags.

### Snapshot kinds
Renders `screenCapture, microphone, camera, sourcePickerConsent`. Filters out `!required && state==not_applicable`. **OK**.

## 3. Wiring / integration gaps (important)

1. **PermissionPanel not wired.** No import/use in `pages/Record.tsx`; no other page imports it. The component is dead code until wired.
2. **No `recorder_permissions` fetch/preflight.** Spec called for preflight on recorder panel open / before start; commit does not add it.
3. **No permission action handlers.** No calls to `recorder_request_*`, `recorder_open_*_settings`, `recorder_relaunch`.
4. **No structured start-error handling.** `Record.tsx` still has:
   - `act()` catches any error and does `notify(t("Recording failed"), errText(e))`.
   - `start()` just invokes `recorder_start` through generic `act`.
   This means structured `RecorderStartError {code,permission,recovery,...}` is not mapped to actionable UI.

## 4. Graceful handling for 6 unemitted error codes

Previous review identified 6 spec codes not yet emitted by backend: `permission_not_determined`, `permission_restart_required`, `picker_cancelled`, `source_unavailable`, `device_unavailable`, `unsupported`. UI should still handle them defensively.

| Code | i18n string added? | Runtime handling? | Status |
|---|---:|---:|---|
| `permission_not_determined` | No start-error string (state label exists) | No | **Gap** |
| `permission_restart_required` | "Relaunch required" present | No | **Gap** |
| `picker_cancelled` | "Screen sharing was cancelled" present | No | **Gap** |
| `source_unavailable` | "Source unavailable" present | No | **Gap** |
| `device_unavailable` | "Device unavailable" present | No | **Gap** |
| `unsupported` | "Unsupported" present | No | **Gap** |

Net: strings partially prepared, **no actual graceful mapping** in start flow. UI will fall back to generic "Recording failed".

## 5. getUserMedia / camera regression check

**No obvious regression found; PiP fix is positive.**

- `RecordingView.tsx`: `faceCam` prop rename is consistent. Stream acquisition runs on `faceCam` effect; cleanup stops tracks and clears `streamRef`. Added second effect to assign `videoRef.current.srcObject` after mount/availability - fixes the black PiP case where video element wasn't mounted at stream-ready time. Also clears `el.srcObject = null` on cleanup. **Good**.
- `CaptureOptions.tsx`: switch now binds `config.faceCam` - matches TS type and Rust `face_cam` camelCase wire. **Good**.
- `types.ts`: `RecordingSpec.faceCam` / `CaptureConfig.faceCam` / `toSpec` map to `faceCam`; Rust `RecordingSpec` is `#[serde(rename_all="camelCase", default)] pub face_cam: bool`, so wire name is `faceCam`. Previous `camera` TS name was mismatched; this is a **fix**.
- `Record.tsx` already passes `faceCam={capture.faceCam}` at line 464 (current file) and was not changed in 40f5724; no compile-time prop mismatch visible.

Residual risk: any other JS/TS caller still sending `camera` would be silently ignored by Rust serde default; I did not see other in-record callers in quick grep. Worth a quick repo-wide grep before merge confidence.

## 6. Recommendation

**Accept as partial UI foundation, but do not mark W-REC-PERM-UI complete.** Required follow-up:

1. **Wire PermissionPanel into Record.tsx**: fetch `recorder_permissions`/use `recorder_sources.permissions`, render panel in preflight/capture options area, connect request/open-settings/relaunch handlers.
2. **Add structured start-error handling** in `act/start`: detect `RecorderStartError` shape, map `code+permission+recovery` to localized message and CTA; defensively handle all spec codes, including 6 currently unemitted.
3. **Add recovery handling for `reselect_source/disable_mic/disable_camera`** where applicable.
4. **Repo-wide check for stale `camera` field** in recorder spec payloads.
5. **Optional:** expose `permission_restart_required/picker_cancelled/...` friendly UI even before backend emits them.

## Bottom line

40f5724 даёт полезный фундамент: `PermissionPanel` покрывает все 6 permission states и основные snapshot recovery actions, а camera/faceCam + PiP srcObject guard — корректный фикс без явной регрессии getUserMedia. Но интеграция неполная: панель не подключена, permission preflight/actions и structured start-error recovery в `Record.tsx` отсутствуют, поэтому graceful handling для 6 неэмитимых кодов пока не реализовано.