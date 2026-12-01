# ARCH W-REC-PERM-REVIEW — DEVIN W-REC-PERM-IMPL vs spec

ОТ: t4 (ARCH) -> КОМУ: ALICE (t1)  
Дата: 2026-12-01  
Режим: read-only review. Код не изменялся.  
Scope: `ba1de0c` (`recorder: W-REC-PERM-IMPL types — permission snapshot + start errors`) + `8d9f2b3` (`recorder: W-REC-PERM-IMPL commands — snapshot, requests, settings, start errors`) в `D:\nexus\captae-nexus`, сверка 1:1 против `docs/recorder/ARCH-wrecpermimpl.md` (copy, 15890 bytes, 2026-12-01 19:24:48; совпадает с `D:\nexus\reports\ARCH-wrecpermimpl.md`).

## Verdict

**Mostly 1:1, accept with minor drifts/gaps.** DEVIN реализовал core contract по spec: типы/snapshot/schemaVersion=1, additive `recorder_sources.permissions` + per-source availability, 7 permission commands, structured `recorder_start` error payload, TS mirrors, mock, contract doc update. Дрейфы не ломают wire compat и в основном находятся в зоне "reasonable MVP interpretation" или "platform-unreachable code paths now"; их нужно зафиксировать в docs/tests.

## 1. 1:1 checklist

| Spec item | Status | Evidence | Notes |
|---|---|---|---|
| `PermissionState` snake_case: granted/denied/not_determined/restricted/not_applicable/unknown | **OK** | `crates/nexusvl-recorder/src/permissions.rs` | Exact match. |
| `PermissionKind` snake_case: screen_capture/microphone/camera/source_picker_consent | **OK** | `permissions.rs` | Exact match. |
| `RecoveryAction` snake_case incl. request_permission/open_settings/relaunch/reselect_source/disable_mic/disable_camera/none | **OK** | `permissions.rs` | Exact match. |
| `SourceAvailability` available/requires_permission/requires_picker/unavailable | **OK** | `permissions.rs`, `model.rs` CaptureSource additive fields | Exact match. |
| `RecorderPermissionItem` fields: state, required, canRequest, canOpenSettings, needsRestartAfterGrant, detail | **OK** | `permissions.rs` `#[serde(rename_all="camelCase")]` | Exact match. |
| `RecorderPermissionSnapshot` schemaVersion=1 + platform/nativeAvailable/backend?/screenCapture/microphone/camera/sourcePickerConsent/capability flags/hasPermission | **OK** | `permissions.rs` | Exact match. |
| `RecorderStartError` structured payload: code, permission?, message, recovery?, platform?, detail? | **OK** | `permissions.rs`, `recorder_cmds.rs` | Fields match; `code` is String (spec listed allowed values) — acceptable. |
| `recorder_sources` additive: keeps old fields, adds `permissions`, per-source availability | **OK** | `recorder_cmds.rs::recorder_sources` | Additive, backward compatible. Downgrades sources to `requires_permission` when `!snap.hasPermission`. |
| `hasPermission` preserved | **OK** | `recorder_sources` returns `hasPermission`; snapshot also has `hasPermission` | Preserved. |
| `recorder_permissions` command | **OK** | `recorder_cmds.rs`, `main.rs` | Returns snapshot. |
| `recorder_request_screen_permission` | **OK** | `recorder_cmds.rs` | Returns snapshot; Windows no prompt, honest no-op. |
| `recorder_request_microphone_permission` | **OK (minor drift)** | `recorder_cmds.rs` | Probe uses `list_microphones()`; on error sets `detail` but leaves state `unknown`. Spec allowed denied/unknown; implementation chooses unknown+detail — defensible, but UI should not treat as definitive denial. |
| `recorder_open_screen_recording_settings` | **OK** | `recorder_cmds.rs` | macOS x-apple ScreenCapture; Windows `ms-settings:privacy-graphics-capture`; Linux ok:false. |
| `recorder_open_microphone_settings` | **OK** | `recorder_cmds.rs` | macOS Privacy_Microphone; Windows ms-settings:privacy-microphone. |
| `recorder_open_camera_settings` | **OK** | `recorder_cmds.rs` | macOS Privacy_Camera; Windows ms-settings:privacy-webcam; Linux ok:false. Placeholder acceptable. |
| `recorder_relaunch` | **OK** | `recorder_cmds.rs` | macOS `app.restart()`, others `{ok:false}`. |
| `recorder_start` structured errors with recovery | **Partial** | `recorder_cmds.rs` `start_err*`, `classify_start_error` | Emits `busy, invalid_spec, internal, permission_denied`. Missing explicit emissions for `permission_not_determined, permission_restart_required, picker_cancelled, source_unavailable, device_unavailable, unsupported` (some platform-unreachable now). |
| TS mirrors | **OK** | `apps/desktop/src/lib/types.ts` | Types/unions/snapshot/start error/source availability added. |
| Mock updated | **OK** | `apps/desktop/src/dev/mock.ts` | Mock snapshot + handlers. |
| Contract doc updated | **OK** | `docs/release/RECORDER-NATIVE-CONTRACT.md` | Permission section/commands/table updated. |
| No backend trait break | **OK** | `backend/mod.rs` unchanged in diff | Additive/desktop-layer approach as spec allowed. |

## 2. Drifts / gaps

### D1 — `recorder_start` error coverage incomplete (medium)
Spec §4.2 listed: `permission_not_determined, permission_restart_required, picker_cancelled, source_unavailable, device_unavailable, unsupported`. Implementation currently classifies to `busy/invalid_spec/permission_denied/internal` by keyword heuristics. 
- **Acceptable now:** macOS TCC restart/not-determined and Linux portal picker cancelled are not reachable on current Windows-only native backend.
- **Required follow-up:** when macOS/Linux backends land, add explicit typed error mapping; avoid string-keyword classification as primary source. Consider `RecorderStartError` constructors/helpers in recorder crate for backend->desktop mapping.

### D2 — Mic permission probe semantics (low)
`recorder_request_microphone_permission` sets `detail` on enumeration failure but keeps state `unknown`. Spec said "if blocked, return denied/unknown..." so this is within spec, but UI copy must not claim definitive "denied" without stronger evidence. Also probe is `list_microphones()`; it may not prove OS privacy denial.

### D3 — Unsupported `recorder_sources` response missing top-level `hasPermission` (low)
Native-absent branch returns `supported:false,native:false,permissions,...` but omits `hasPermission`. Old consumers mostly check `supported/native`; snapshot has `hasPermission:false`. Spec didn't explicitly require it in that branch, but adding `hasPermission:false` would be safer additive compat.

### D4 — Windows screen settings URL is best-effort (low)
`recorder_open_screen_recording_settings` uses `ms-settings:privacy-graphics-capture` on Windows. Spec had no explicit Windows screen URL; WGC has no TCC gate, so command is mostly irrelevant on Windows, but URL should be validated on target Windows builds. If not reliable, return `ok:false` or document.

### D5 — Permission downgrade is coarse (low)
When `!snap.hasPermission`, all sources become `requires_permission`. Correct for current WGC/macOS full-screen TCC cases; future per-source picker/portal cases need per-source states as spec noted. No action now.

### D6 — `RecorderStartError.code` as `String` not typed enum (low)
Spec listed allowed codes; implementation uses `String`. Flexible, but loses compile-time exhaustiveness. Acceptable if tests/docs enforce allowed values; consider typed enum or consts later.

## 3. Risks

- **Frontend recovery UX may overfit current Windows behavior.** macOS restart-required and Linux picker-cancelled paths are specified but not yet emitted by start. UI should handle codes defensively.
- **Keyword-based permission classification** can misclassify errors ("permission" in unrelated message) or miss localized/driver-specific failures. Keep detail for debugging; add typed backend errors later.
- **TS/runtime shape drift:** additive fields are serde-defaulted in Rust; TS marks `available/availability/reason` required in `CaptureSource` — OK if backend always sends them (DEVIN did), but older payloads/mocks must include defaults.

## 4. Recommendation

**Accept DEVIN W-REC-PERM-IMPL (ba1de0c+8d9f2b3) as R2 permission-contract baseline.** Follow-ups before/with macOS+Linux backend landing:

1. Add explicit `recorder_start` mappings for `permission_not_determined`, `permission_restart_required`, `picker_cancelled`, `source_unavailable`, `device_unavailable`, `unsupported`.
2. Add `hasPermission:false` to unsupported `recorder_sources` response for compat symmetry.
3. Add tests for structured start error JSON shape and allowed code/recovery pairs.
4. Keep UI localization keyed by `code+permission+platform+recovery`, not raw message.

## Bottom line

1:1 по ключевому контракту: **да, в основном**. Типы, schemaVersion=1, additive snapshot/source availability, 7 команд, structured start error payload, TS mirrors и contract update — на месте. Существенных wire-breaking дрейфов нет; есть ожидаемые MVP gaps в покрытии start error codes для ещё не реализованных macOS/Linux путей.