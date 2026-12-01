# Recorder native-capture contract

Status: **schema v1 active; R0-R4 native recorder-core implemented on Windows behind feature gates, macOS/Linux native backends still pending.** This document is the seam every native capture implementation (Windows WGC now, macOS ScreenCaptureKit/scap and Linux portal/PipeWire later) must satisfy. It is ported/adapted from Capptivo v1.0.4 (`src-tauri/src/recorder/`, MIT) — see `THIRD_PARTY_NOTICES.md` and per-file attribution headers where code is derived.

Everything is gated by the `recorderEnabled` setting at runtime; native build support is additionally gated by desktop feature `native-recorder` / recorder crate features (`wgc-capture`, `hw-encode`, etc.). Commands must return structured unsupported/not-available responses when native capture is unavailable.

## Layers

```text
UI (Record.tsx / recorder feature)    apps/desktop/src/lib/types.ts (TS mirrors)
   │ invoke recorder_*
   ▼
Tauri commands                        apps/desktop/src-tauri/src/recorder_cmds.rs
   │                                   + recorder_native.rs slot/backend wiring
   ├─ sidecar path (legacy/fallback)   RecorderSlot + nexusvl_recorder::Recorder/Sidecar
   │                                   line-delimited JSON stdin/stdout external recorder
   └─ native path (R1+)                NativeSlot + nexusvl_recorder::NativePipeline
                                       │
                                       ▼
                                  CaptureBackend trait
                                  crates/nexusvl-recorder/src/backend/mod.rs
                                       │ start() -> CaptureHandle
                                       ▼
                                  NativeSession / pipeline pumps
                                  crates/nexusvl-recorder/src/pipeline.rs
                                  (video CFR pacer + audio taps + cursor tracker
                                   + ffmpeg encode/mux + project finalize)

Optional/aux:
  CaptureSession                      crates/nexusvl-recorder/src/session.rs
  (Tauri-free state machine; simpler lifecycle, not the desktop native pipeline owner)
  ProjectStore                         crates/nexusvl-recorder/src/project.rs
  (schemaVersion=1 project manifest/meta/annotations + atomic store)
```

The pre-existing **sidecar** path stays for external recorder binaries/fallback. The native path is in-process via `CaptureBackend` + `NativePipeline`. They must not record simultaneously.

## Types (wire format = camelCase JSON unless noted)

### RecordingSpec

`crates/nexusvl-recorder/src/model.rs`. `#[serde(default)]`, additive fields only inside schema v1.

- `schemaVersion: u32 = 1`
- Legacy: `display?: string`, `area?: Rect`, `audio: bool`, `faceCam: bool`, `fps: u32`
- R0+ native: `sourceId?: string`, `systemAudio: bool`, `micDeviceId?: string`, `cursorFx: bool`, `zoomFx: bool`, `quality?: "balanced"|"high"`

Resolution rules: `sourceId` beats `display`; `area` is crop rect; `microphone` lane mirrors spec `audio`; `micDeviceId` only meaningful when mic/audio capture enabled.

### CaptureConfig

Resolved request passed to `CaptureBackend::start` (`RecordingSpec::capture_config()` / backend config shape):

- `sourceId: string` (empty = backend default)
- `crop?: Rect`
- `fps: u32`
- `showCursor: bool` (backend may ignore and set notice)
- `systemAudio: bool`
- `microphone: bool`
- `micDeviceId?: string`
- `quality?: QualityPreset`

### Source/device types

- `CaptureSource { id, kind, title, width, height, isPrimary, thumbnail?, available, availability, reason? }`
  - `available/availability/reason` — W-REC-PERM-IMPL additive fields; `availability ∈ available | requires_permission | requires_picker | unavailable` (serde defaults keep old payloads parseable).
- `CaptureSourceKind = display | window | device`
- `CaptureDevice { deviceId, label }`
- `MicrophoneDevice { deviceId, label }`

### Permissions (W-REC-PERM-IMPL, ARCH-wrecpermimpl)

- `PermissionState = granted | denied | not_determined | restricted | not_applicable | unknown` (snake_case).
- `RecorderPermissionItem { state, required, canRequest, canOpenSettings, needsRestartAfterGrant, detail? }`.
- `RecorderPermissionSnapshot { schemaVersion:1, platform, nativeAvailable, backend?, screenCapture, microphone, camera, sourcePickerConsent, canEnumerateSources, canPickArea, canCaptureSystemAudio, canCaptureMicrophone, canExcludeOwnWindows, hasPermission }` — returned by `recorder_permissions` and embedded as `permissions` in `recorder_sources`. `hasPermission=false` ⇒ sources are downgraded to `availability:"requires_permission"`.
- `RecorderStartError { code, permission?, message, recovery?, platform?, detail? }` — structured `recorder_start` rejection; `code ∈ permission_denied | permission_not_determined | permission_restart_required | picker_cancelled | source_unavailable | device_unavailable | unsupported | busy | invalid_spec | internal`, `recovery ∈ request_permission | open_settings | relaunch | reselect_source | disable_mic | disable_camera | none`.

ID formats currently used by Windows WGC: `display:<index>`, `window:<index>`. Indices are session-stable enough for R1; persistent IDs are a future refinement. Contract consumers must not assume global permanence across sessions/reboots.

### Raw frame/audio

- `RawFrame { width, height, bytesPerRow, data: Vec<u8>, timestamp: Duration }`
  - `data` is BGRA8 top-down, `bytesPerRow >= width*4` (padding allowed).
  - `timestamp` is monotonic `Duration` since `CaptureHandle.epoch`.
- `RawAudio { data: Vec<u8>, sampleRate: u32, channels: u16, timestamp: Duration }`
  - `data` is interleaved **f32 LE PCM**.
  - `timestamp` is on the same epoch as frames.

### QualityPreset

`balanced` = 8 Mbps target, `high` = 20 Mbps target (`QualityPreset::target_bitrate()`), used where encoder strategy applies.

## CaptureBackend contract

Actual trait (`crates/nexusvl-recorder/src/backend/mod.rs`):

```rust
pub trait CaptureBackend: Send + Sync {
    fn name(&self) -> &'static str;
    fn is_supported(&self) -> bool;
    fn has_permission(&self) -> bool;
    fn request_permission(&self) -> Result<()>;
    fn list_sources(&self, include_thumbnails: bool) -> Result<Vec<CaptureSource>>;
    fn list_devices(&self) -> Result<Vec<CaptureDevice>> { Ok(vec![]) }
    fn list_microphones(&self) -> Result<Vec<MicrophoneDevice>> { Ok(vec![]) }
    fn start(&self, config: &CaptureConfig) -> Result<CaptureHandle>;
}
```

Backend obligations:

- `start` returns a `CaptureHandle` whose frame/audio channels are bounded; on overflow the producer increments dropped counter and drops data — **never block** capture/audio real-time callbacks.
- `stop` is idempotent and runs on `Drop`; after stop channels drain/close.
- Unsupported options degrade gracefully: ignore + set `handle.notice` (e.g. cursor compositing deferred) rather than hard error where possible.
- Timestamps are monotonic `Duration` relative to `handle.epoch` — no wall clock, no PTS assumptions.
- Frames are BGRA8 top-down; `bytesPerRow >= width*4`.

## CaptureHandle / CaptureParts (actual)

```rust
pub struct CaptureHandle {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub frames: mpsc::Receiver<RawFrame>,
    pub audio: Option<mpsc::Receiver<RawAudio>>, // system audio
    pub mic: Option<mpsc::Receiver<RawAudio>>,   // microphone
    pub dropped: Arc<AtomicU64>,
    pub notice: Option<String>,
    pub epoch: Instant,
    pub capture_rect: Option<Rect>, // global/output rect for cursor normalization
    pub capture_scale: f64,         // DPI scale factor for cursor normalization
    stop: Option<Box<dyn FnOnce() + Send>>,
}

impl CaptureHandle {
    pub fn stop(&mut self);
    pub fn into_parts(self) -> CaptureParts;
}
```

`CaptureParts` is the ownership-split form used by pipeline pumps: `frames,audio,mic,dropped,epoch,capture_rect,capture_scale,width,height,fps,notice,stop`.

Notes:
- Field names are **actual code names**; older design text used `system_audio/mic_audio/dropped_frames/scale_factor/tracks_cursor`. Docs/TS/native bindings must follow actual names or provide explicit mapping.
- `capture_rect=None` / `capture_scale=1.0` means backend cannot express geometry; cursor track becomes empty/graceful. `capture_rect` is always GLOBAL PHYSICAL pixels; `capture_scale` is the source DPI scale (monitor or window effective DPI / 96).

## Session / pipeline

### CaptureSession (Tauri-free helper)

`crates/nexusvl-recorder/src/session.rs`:

- `SessionPhase = Idle | Prepare | Recording { started_at } | Finalizing | Failed { message }`
- Owns one backend and at most one handle. Not the same object as desktop native pipeline session.

### NativePipeline / NativeSession (desktop native path)

`crates/nexusvl-recorder/src/pipeline.rs`:

- `NativePipeline::new(backend, ffmpeg).with_project_store(root)`
- `start(spec, dir) -> NativeSession`
- `NativeSession::stop() -> Recording`

Pipeline behavior (R1-R4):
- Backend start -> `CaptureHandle::into_parts()`.
- Video pump: epoch-anchored CFR pacer (latest frame per tick, duplicate on gaps) -> ffmpeg rawvideo stdin.
- Audio pumps: timestamped chunks -> epoch-aligned PCM sidecars; final fit to wall clock.
- Cursor tracker (R3, when `cursorFx` and geometry available): 60Hz sampler -> `cursor.json` atomic write.
- Mux/finalize: video+audio AAC mux when lanes exist; fragmented MP4 crash-resilient path.
- Project finalize (R4, when project store configured): move artifacts into `projects/<id>/`, write manifest/meta, return canonical `screen.mp4` path. On project finalize failure, keep flat recording and warn.

## Encoder / mux (R1, hw probe)

`crates/nexusvl-recorder/src/encoder.rs`:

- `find_ffmpeg()` / `find_ffprobe()`: `NEXUSVL_FFMPEG` env -> PATH -> dev fallback.
- `FfmpegRecorder`: BGRA pipe -> fragmented MP4 (`+frag_keyframe+empty_moov+default_base_moof`), 30s finalize timeout with kill.
- Default encoder: `libx264 veryfast crf23 yuv420p`.
- `pick_encoder(ffmpeg)` with `hw-encode`: probe `h264_nvenc -> hevc_nvenc -> h264_qsv -> h264_amf`, verify by real short encode; fallback libx264. Without `hw-encode`, zero-cost libx264 default.
- `AudioTap`: f32le PCM sidecars aligned to epoch (pad leading silence / trim overlap). `fit_pcm_to` pads/truncates to target duration.

## Windows backend (R1/R2/R3 implemented)

`backend/windows/*`, feature `wgc-capture`, Windows-only.

- `wgc.rs`: `WgcBackend`, `windows-capture` 2.x free-threaded WGC. Sources `display:<i>`, `window:<i>`. BGRA frames via `try_send`; dropped counter on overflow.
- Crop/R2: `CaptureConfig.crop/RecordingSpec.area` honored. Display crop in display-local logical points scaled by effective DPI / 96; window crop in window-local logical (DIP) points scaled by `GetDpiForWindow` / 96. Full-frame crop = passthrough; fully-outside crop is an error, partially-outside clamps to the visible part. `CaptureHandle.width/height` report cropped size in frame pixels.
- Audio: cpal loopback (input stream on default OUTPUT device) and cpal mic (default INPUT). F32/I16/U16 -> f32le. Per-chunk timestamps `now - duration` on shared epoch.
- Cursor/R3: `backend/windows/cursor.rs` samples `GetCursorPos`/`GetCursorInfo` on dedicated thread; stock cursor shape mapping. Click events are **not** captured in MVP.

## Cursor track (R3)

`crates/nexusvl-recorder/src/cursor.rs`:

- `CURSOR_TRACK_VERSION = 1`
- `CursorKind = Move | Down | Up` (MVP emits movement/shape samples; click events deferred R3.1)
- `CursorShape = Default | Pointer | Text | Grab | Grabbing | Crosshair | ResizeEw | ResizeNs | ResizeNesw | ResizeNwse | NotAllowed | Alias | Copy | ContextMenu`
- `CursorSample { t: f64, x: f64, y: f64, kind: CursorKind, shape?: CursorShape }`
- `CursorTrack { version, captureRect, scaleFactor, samples }`
- `write_track` is atomic (`.tmp` then rename). Track write failure warns and must not fail recording.

## Project format and store (R4)

`crates/nexusvl-recorder/src/project.rs`. Canonical layout:

```text
<recordings_root>/projects/<id>/
  project.json        # manifest, schemaVersion=1
  meta.json           # volatile capture/encode stats
  screen.mp4
  camera.mp4          # optional
  cursor.json         # optional
  annotations.json    # optional
  thumbnail.jpg       # optional
```

`ProjectStore` actual API:

```rust
pub fn project_dir(&self, id: &str) -> Result<PathBuf>;
pub fn create(&self, title: Option<String>) -> Result<(String, PathBuf)>;
pub fn load(&self, id: &str) -> Result<Project>;
pub fn update_project(&self, id: &str, mutate: impl FnOnce(&mut Project)) -> Result<Project>;
pub fn save_editor_state(&self, id: &str, state: EditorState) -> Result<()>;
pub fn save_annotations(&self, id: &str, doc: &AnnotationDocument) -> Result<PathBuf>;
pub fn load_annotations(&self, id: &str) -> Result<AnnotationDocument>;
pub fn save_meta(&self, id: &str, meta: &ProjectMeta) -> Result<()>;
pub fn load_meta(&self, id: &str) -> Result<ProjectMeta>;
pub fn attach_camera(&self, id: &str, camera_file: &str, original_file: Option<&str>, normalized: bool, offset_ms: Option<i64>) -> Result<()>;
pub fn wrap_file(&self, video: &Path, title: Option<String>) -> Result<FinalizedProject>;
pub fn finalize_native(&self, input: &NativeFinalize<'_>) -> Result<FinalizedProject>;
```

Store rules:
- Atomic JSON writes: `<name>.tmp.<pid>` -> fsync -> rename -> dir fsync best-effort.
- `project.json` read-modify-write serialized by `manifest_write` lock.
- `update_project` is the mutation chokepoint; finalize must preserve user-edited fields.
- IDs validated `[A-Za-z0-9_-]`; joins via `project_dir`.
- `files` entries are relative names inside project dir, never absolute paths.

### ProjectMeta (actual)

```rust
pub struct ProjectMeta {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub duration_seconds: f64,
    pub frames_encoded: u64,
    pub frames_dropped: u64,
    pub scale_factor: f64,
    pub camera_offset_ms: Option<i64>,
    pub camera_file: Option<String>,          // additive
    pub camera_original_file: Option<String>, // additive
    pub camera_normalized: bool,              // additive
    pub audio: Option<MetaAudio>,
    pub encoder: Option<MetaEncoder>,
}
```

**TS mirror marker:** `apps/desktop/src/lib/types.ts` (and any frontend schema mirror) must add/confirm `cameraFile?: string | null`, `cameraOriginalFile?: string | null`, `cameraNormalized: boolean` in project meta types, plus any project manifest/editorState/annotation/cursor response shapes introduced by R3/R4. Do not silently drop unknown additive fields.

### Annotations

- `AnnotationDocument { version, items: Vec<ProjectAnnotation> }`.
- `ProjectAnnotation` coords are normalized 0..1; kinds `text|box|highlight|arrow`.
- MVP ASS burn-in renders `text` and `box`; `highlight/arrow` are stored but skipped by ASS export (caller should warn/degrade).
- Legacy pixel annotation conversion supported via `AnnotationDocument::{from_legacy,to_legacy}`.

## Camera ingest (R3)

`crates/nexusvl-recorder/src/camera.rs`:

- `ingest_camera(tools, dir, source, offset_ms) -> CameraIngest`
- Canonical artifact: `camera.mp4` (faststart H.264/AAC MP4).
- Idempotent if usable canonical `camera.mp4` exists.
- Usable guard rejects empty MediaRecorder stubs (<4KiB, no video, ~0 duration).
- Transcodes webm/mov/mkv/etc via ffmpeg; already-canonical H.264/MP4 can be placed without re-encode. Source file never modified/deleted.

Desktop command: `recorder_camera_ingest(path, camera_offset_ms?, source?, project_id?) -> { projectId, camera, source, transcoded, cameraOffsetMs }`.

## Commands (Tauri, real status)

All gated by `recorderEnabled`; native commands additionally depend on compiled backend availability.

| Command | Status | Actual behavior / notes |
|---|---|---|
| `recorder_sources` | R1+ implemented | Returns live backend data when native backend exists: supported/native/backend/hasPermission/permissions/sources/devices/microphones. Otherwise returns unsupported/stub shape (still carries `permissions`). |
| `recorder_permissions` | W-REC-PERM-IMPL | `RecorderPermissionSnapshot` preflight (schemaVersion 1). |
| `recorder_request_screen_permission` / `recorder_request_microphone_permission` | W-REC-PERM-IMPL | Return the snapshot; mic variant runs a cheap enumeration probe (failure → `unknown`+`detail`, never a faked grant). Windows has no OS screen prompt → unchanged snapshot. |
| `recorder_open_screen_recording_settings` / `recorder_open_microphone_settings` / `recorder_open_camera_settings` | W-REC-PERM-IMPL | `{ok}` — opens the OS privacy page (macOS `x-apple.systempreferences:…Privacy_*`, Windows `ms-settings:privacy-*`); `{ok:false}` where no deep link exists (Linux). |
| `recorder_relaunch` | W-REC-PERM-IMPL | `{ok}` — restarts the app on macOS (TCC grants need it); `{ok:false}` elsewhere. |
| `recorder_config` | R0+ implemented | Validates `RecordingSpec` (schema <= v1, finite positive crop, fps <= 240) and returns resolved config; `native` flag indicates backend availability. No capture started. |
| `recorder_status` | R1+ implemented | Reports recording state for native or sidecar engine, plus native availability flag. |
| `recorder_start` | R1+ implemented | Prefers native pipeline when available; falls back to sidecar flow. Enforces no simultaneous engines. |
| `recorder_stop` | R1+ implemented | Stops whichever engine is live, imports through common import path. Native stop cleans work dir on failure. |
| `recorder_launch/pick/import/import_scan/list/delete_many` | Legacy/utility, implemented | Sidecar launch, file pick/import/scan/list/delete flows. |
| `recorder_annotations_list/write/export/import` | Implemented | Per-video annotation sidecar/list/write/export/import paths. |
| `recorder_export_annotated` | Implemented | Legacy drawtext/drawbox burn-in path. |
| `recorder_export_annotations` | R4 implemented | ASS burn-in for project annotations (`annotations.json` -> `.ass` -> ffmpeg subtitles). Fallbacks for non-project sidecars as implemented. |
| `recorder_camera_ingest` | R3/R4 implemented | Normalizes/attaches camera track to project; updates project/meta. |
| `recorder_transcribe/export_subtitled/...` | Implemented where present | Subtitle/transcription/export utilities; not recorder-core capture contract. |

### Not implemented as commands (design-only, do not document as available)

R2 design proposed but not present as implemented contract in audited range: `pick_capture_area`, `complete_area_pick`, `cancel_area_pick`, `show_area_frame_guide`, `hide_area_frame_guide`, mic warm/cool. Backend crop/config support exists; UI/command surface must be documented only when landed. (Permission check/request/open-settings/relaunch landed in W-REC-PERM-IMPL — see the commands table.)

## Versioning rules

- `SCHEMA_VERSION = 1` for `RecordingSpec`. Bump only on breaking changes; additive fields must be `Option`/`#[serde(default)]`.
- Peers reject `schemaVersion > SCHEMA_VERSION`.
- Project manifest: `PROJECT_SCHEMA_VERSION = 1`. >1 must be hard error; 0/absent migrates/defaults to v1 where supported.
- TS mirrors in `apps/desktop/src/lib/types.ts` must stay in lockstep for wire-facing fields, including additive R3/R4 project/camera/cursor/annotation fields.

## Out of scope / deferred

- macOS SCK/scap native backend and Linux portal/PipeWire backend: design exists, implementation pending.
- Live-FX TS engine, full wgpu compositor/editor parity: separate epic.
- Cursor click events (event tap/Input Monitoring): R3.1.
- Native camera capture backend (AVFoundation/MediaFoundation): later; ingest/normalize contract exists now.
- R2 area-picker command surface (`pick_capture_area` etc.): design-only until implemented. Permission snapshot/request/settings/relaunch commands ARE implemented (W-REC-PERM-IMPL).