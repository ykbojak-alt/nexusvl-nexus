# Recorder native-capture contract (W-REC-R0)

Status: **contract frozen at schema v1, no platform backends yet.** This document
is the seam every native capture implementation (R1 Windows WGC, then macOS
ScreenCaptureKit, Linux portal/XDG) must satisfy. It is ported from Capptivo
v1.0.4 (`src-tauri/src/recorder/`, MIT) — see `THIRD_PARTY_NOTICES.md`.

Everything below is gated behind the `recorderEnabled` setting; the commands
additionally return `supported:false` / structured errors until a real backend
ships.

## Layers

```
UI (Record.tsx)                      apps/desktop/src/lib/types.ts   (TS mirrors)
   │ invoke recorder_*
   ▼
Tauri commands                        apps/desktop/src-tauri/src/recorder_cmds.rs
   │                                   recorder_sources / recorder_config (R0 stubs)
   ▼
CaptureBackend trait                  crates/nexusvl-recorder/src/backend/mod.rs
   │   name/is_supported/has_permission/request_permission
   │   list_sources / list_devices / list_microphones / start → CaptureHandle
   ▼
CaptureSession                        crates/nexusvl-recorder/src/session.rs
   │   Idle → Prepare → Recording → Finalizing | Failed   (Tauri-free state machine)
   ▼
RecordingSpec → CaptureConfig         crates/nexusvl-recorder/src/model.rs  (schemaVersion = 1)
```

The pre-existing **sidecar** path (`Sidecar` + `RecorderCommand`/`RecorderEvent`,
line-delimited JSON stdin/stdout) stays for external recorder binaries; the
native path is in-process via `CaptureBackend`. `Recorder` (lib.rs) is unchanged
in R0.

## Types (wire format = camelCase JSON)

- `RecordingSpec` — the public spec. New in R0, all `#[serde(default)]`:
  `schemaVersion` (=1), `sourceId`, `systemAudio`, `micDeviceId`, `cursorFx`,
  `zoomFx`, `quality` (`"balanced"|"high"`). Legacy fields `display`, `area`
  (= crop rect), `audio`, `faceCam`, `fps` remain valid.
- `CaptureConfig` — resolved request passed to `CaptureBackend::start`
  (`RecordingSpec::capture_config()`): `sourceId` (empty = backend default),
  `crop`, `fps`, `showCursor`, `systemAudio`, `micDeviceId`, `quality`.
  Resolution rules: `sourceId` beats `display`; `area` becomes `crop`;
  `micDeviceId` is dropped unless `audio` is true.
- `CaptureSource { id, kind, title, width, height, isPrimary, thumbnail? }`,
  `CaptureSourceKind = display|window|device`. Id format: `"display:<n>"`,
  `"window:<pid>"`, `"device:<udid>"` — stable for the boot session only.
- `CaptureDevice` / `MicrophoneDevice { deviceId, label }`.
- `RawFrame { width, height, bytesPerRow, data (BGRA8), timestamp (Duration
  since epoch) }`, `RawAudio { data (interleaved PCM), sampleRate, channels,
  timestamp }`.
- `QualityPreset::target_bitrate()` — balanced 8 Mbps, high 20 Mbps.

## CaptureBackend contract

```rust
trait CaptureBackend: Send + Sync {
    fn name(&self) -> &'static str;                 // "windows-wgc", "macos-sck", "mock"
    fn is_supported(&self) -> bool;
    fn has_permission(&self) -> bool;
    fn request_permission(&self) -> Result<()>;     // may open OS settings
    fn list_sources(&self, include_thumbnails: bool) -> Result<Vec<CaptureSource>>;
    fn list_devices(&self) -> Result<Vec<CaptureDevice>> { Ok(vec![]) }
    fn list_microphones(&self) -> Result<Vec<MicrophoneDevice>> { Ok(vec![]) }
    fn start(&self, config: &CaptureConfig) -> Result<CaptureHandle>;
}
```

Backend obligations:

- `start` returns a `CaptureHandle` whose `frames` channel is bounded; on
  overflow the producer increments `handle.dropped` and drops the frame —
  never blocks the capture thread.
- `stop` is idempotent and runs on `Drop`; after it, channels drain buffered
  data then close (`recv()` → `None`).
- Unsupported options degrade gracefully: ignore + set `handle.notice`
  (e.g. cursor compositing deferred to ffmpeg post-FX in R3) rather than error.
- Timestamps are monotonic `Duration`s relative to `handle.epoch` — no wall
  clock, no PTS assumptions.
- Frames are BGRA8 top-down; `bytesPerRow >= width*4` (row padding allowed).

`CaptureHandle { width, height, fps, frames, audio?, mic?, dropped, notice?,
epoch, stop() }` — `audio` = system audio, `mic` = microphone; either may be
absent when not requested/available.

## Commands (Tauri, all gated by `recorder_enabled`)

| Command | R0 behavior |
| --- | --- |
| `recorder_sources` | `{supported:false, native:false, sources:[], devices:[], microphones:[]}` until R1; mock/dev mode may return synthetic sources. |
| `recorder_config(spec?)` | Validates a `RecordingSpec` (schema ≤ v1, finite positive crop, fps ≤ 240) and returns `{ok, schemaVersion, config}`. Pure validation — never starts capture. |

## Mock backend

`nexusvl_recorder::mock::MockBackend` (feature `mock` / cfg(test)) implements
the full trait: 2 displays, 1 camera, 1 mic, synthetic BGRA test-pattern frames
at ≤60 fps with an audio channel when requested. Used by contract tests
(`backend::tests`, `session::tests`) and available for `?mock&rec` UI work.

## Versioning rules

- `SCHEMA_VERSION = 1`. Bump only on breaking changes; additive fields must be
  `Option`/`#[serde(default)]`.
- Peers MUST reject `schemaVersion > SCHEMA_VERSION` (see `recorder_config`).
- TS mirrors live in `apps/desktop/src/lib/types.ts` — keep field names
  camelCase in lockstep.

## Out of scope for R0 (per FORGE-wrecdecomp)

Platform backends (R1 Windows first), encoder/muxing (ffmpeg pipeline reuse),
cursor/zoom FX (R3), camera PiP, mobile `device:` sources, thumbnails.
