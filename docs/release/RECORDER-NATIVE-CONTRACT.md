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
  `crop`, `fps`, `showCursor`, `systemAudio`, `microphone`, `micDeviceId`,
  `quality`. Resolution rules: `sourceId` beats `display`; `area` becomes
  `crop`; `microphone` mirrors spec `audio`; `micDeviceId` is dropped unless
  `audio` is true.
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

## R1 additions (W-REC-R1-WIN)

- `encoder.rs` — `FfmpegRecorder`: BGRA pipe → `libx264` **fragmented MP4**
  (`+frag_keyframe+empty_moov+default_base_moof`, crash-resilient), 30 s
  finalize timeout with kill. `AudioTap`: timestamped f32le chunks aligned to
  the epoch (pad leading silence / trim overlap), lanes fit to wall-clock via
  `fit_pcm_to`. `find_ffmpeg()`/`find_ffprobe()`: env `NEXUSVL_FFMPEG` → PATH
  → dev fallback.
- `pipeline.rs` — `NativePipeline`/`NativeSession`: backend.start →
  `CaptureHandle::into_parts()` → video pump (epoch-anchored CFR pacer: latest
  frame per tick, dup on gaps — equivalent to PoC `setpts` retime, done
  pre-encode) + per-lane audio pumps → `stop()` joins pumps, fits PCM lanes to
  `epoch.elapsed()` wall time, muxes (`-c:v copy -c:a aac`, amix for 2 lanes,
  `aresample=48000` stereo) → `Recording`.
- `backend/windows/` (feature `wgc-capture`, Windows-only):
  - `wgc.rs` — `WgcBackend`: `windows-capture` 2.x `start_free_threaded`,
    `Monitor`/`Window` sources (`display:<i>`/`window:<i>`), BGRA8 unpadded
    frames, `try_send` + dropped counter (never blocks capture thread),
    `CaptureControl::stop()` teardown.
  - `audio.rs` — cpal loopback (input stream on default OUTPUT device = WASAPI
    loopback) + mic (default INPUT), F32/I16/U16 → f32le, per-chunk
    `t_start = now - duration` on the shared epoch, `try_send` (real-time
    callback must not block).
- `CaptureHandle::into_parts()`/`CaptureParts` — splits channels from the stop
  closure + epoch for pump-task ownership.
- `CaptureConfig.microphone` added (mirrors spec `audio`); `RawAudio.data` is
  interleaved **f32le**.
- A/V sync: shared `epoch`, chunk timestamps, lanes padded/trimmed to wall
  clock — the CODEX-wrecsync pattern (3–23 ms drift in PoC).

## Desktop wiring (W-REC-R1-WIRE)

- `nexusvl-desktop` feature `native-recorder` → `nexusvl-recorder/wgc-capture`
  (Windows/MSVC only). Runtime gate stays `settings.recorderEnabled` — the
  feature is the compile-time half of the double gate.
- `recorder_sources` returns live backend data (`supported:true, native:true,
  backend, hasPermission, sources/devices/microphones`) when a backend exists;
  otherwise the R0 stub (`supported:false`, empty lists). `recorder_config`
  adds a `native` flag; validation rules unchanged.
- `recorder_start` prefers the native pipeline when `recorder_native::backend()`
  returns `Some` — spec → `NativePipeline` → MP4 under
  `<Movies>/NexusVL/Recordings/` (ffmpeg resolved via the core toolbox, so
  user overrides/bundled builds apply). With no backend it falls through to
  the sidecar flow unchanged. The engines never record simultaneously.
- `recorder_stop` finishes whichever session is live (native first, then
  sidecar) and imports through the same `import_recording` path;
  `recorder_status` reports `state:"recording"` for either engine and a
  top-level `native` availability flag.
- `NativeSession::stop` removes the `.rec-*` encoder work dir on failure.

## Encoder probe (W-REC-HWPROBE, feature `hw-encode`)

- `encoder::pick_encoder(ffmpeg)` runs **before** capture starts (a probe must
  not drop frames): with `hw-encode` it test-encodes 0.5 s of `testsrc2`
  through the **same ffmpeg binary** that will encode, in CODEX-wrechenc
  order `h264_nvenc → hevc_nvenc → h264_qsv → h264_amf`, verifies exit code +
  ffprobe video stream, first success wins; all fail → `libx264 veryfast crf23`
  (the safe default, unchanged args). Without the feature it returns libx264
  with zero probe cost.
- nvenc args per the spike: `-preset p4 -rc vbr -cq 30 -b:v 0 -tune ll`
  (cq30 ≈ x264 size parity); hevc adds `-tag:v hvc1` for MP4 compatibility.
- `FfmpegRecorder::start_with` accepts a probed `VideoEncoder`; `start` keeps
  the libx264 default. `FfmpegRecorder.encoder` records the label used.
- Desktop `native-recorder` enables `nexusvl-recorder/hw-encode` — probe is
  part of the wired native stack; ~0.4 s worst-case when all hw candidates
  fail fast (this machine: ffmpeg 9.x + driver 596.21 → libx264, as CODEX
  predicted).

## Region crop (W-REC-R2-WIN-BACKEND)

- `CaptureConfig.crop` / `RecordingSpec.area` is now honored by `WgcBackend`
  (WGC has no native sub-rect → frames are sliced on the capture thread before
  entering the channel; encoder sees crop-sized frames).
- Crop space: **display sources** — display-local LOGICAL (DIP) points,
  scaled by `GetDpiForMonitor` effective DPI / 96 (windows-sys, optional dep
  under `wgc-capture`); **window sources** — window-local PHYSICAL pixels
  (scale 1.0). Clamped to source bounds; full-frame crop = passthrough;
  degenerate/outside-empty rects are errors.
- `CaptureHandle.width/height` report the CROPPED size, so the pipeline needs
  no changes. `handle.notice` no longer reports crop as deferred.
- Region-picker UI itself is SPARK/frontend scope — the backend contract is
  `spec.area` (already on the wire since R0).

## Cursor track (W-REC-R3-CURSOR)

- `RecordingSpec.cursorFx = true` starts a parallel 60 Hz cursor sampler
  (`crate::cursor::CursorTracker`) on the shared capture epoch — same clock
  as video frames/audio. Movement + shape only; click events are
  permission-gated (R3.1).
- `CaptureHandle.capture_rect` / `capture_scale` (new fields, `None`/1.0 for
  backends that can't express geometry) carry the GLOBAL rect of the recorded
  OUTPUT region in physical px — crop-aware, so samples normalize to what is
  visible in the video. Windows impl: `GetCursorPos` + `GetCursorInfo` with
  stock-cursor shape mapping (`backend/windows/cursor.rs`); other platforms
  yield an empty track (graceful per ARCH §4.3).
- On `stop()` the track is written atomically (`cursor.json.tmp` → rename) as
  `cursor.json` next to `final.mp4`: `{version, captureRect, scaleFactor,
  samples:[{t,x,y,kind,shape?}]}` — `t` in seconds since epoch, `x`/`y`
  normalized 0..=1 (out-of-bounds clamps). Write failure warns, never fails
  the recording.
- Note: `cursorFx` currently produces the TRACK artifact only — compositing
  the cursor into the video remains post-FX scope (0.6+).

## Recording projects (W-REC-R4-PROJECT)

- `crate::project::ProjectStore` — canonical artifact index + atomic JSON
  store (ARCH-wrecr4design §1–§2, Capptivo `project/store.rs` pattern).
  Layout: `<recordings_root>/projects/<id>/` → `project.json` (manifest,
  `schemaVersion=1`), `meta.json` (volatile stats), `screen.mp4`, optional
  `camera.mp4` / `cursor.json` / `annotations.json`. `files` entries are
  relative names, never absolute paths.
- Atomic writes everywhere: `<name>.tmp.<pid>` → fsync → rename → dir fsync
  (best effort). `project.json` load→mutate→write is serialized by a shared
  `manifest_write` lock; `update_project` preserves user-edited fields
  (title/editorState/timeline) — `finalize_native` merges into an existing
  manifest instead of overwriting.
- Project ids are validated `[A-Za-z0-9_-]` (no traversal); all joins go
  through `project_dir`.
- `NativePipeline::with_project_store(recordings_root)` opts the native
  pipeline into project output: `stop()` moves `final.mp4`→`screen.mp4`,
  `cursor.json` alongside, writes `meta.json` + `project.json` (source,
  capture, one-segment timeline, default editor state), and
  `Recording.path` points at `screen.mp4`. Failure warns and keeps the flat
  `.rec-*` layout; the encoder work dir is cleaned on success.
- `ProjectStore::wrap_file(video)` — lazy wrapper for already-imported flat
  recordings (hardlink→copy fallback, minimal manifest+meta). No migration
  of existing library items.
- `annotations.json` document (`{version, items[]}`) uses normalized 0..1
  coords per ARCH §1.4; `AnnotationDocument::{from_legacy,to_legacy}`
  converts to/from the pixel-space `annotations.rs` list for the existing
  drawtext/drawbox export path. highlight/arrow kinds stored but degrade to
  box on legacy export.
- Migration seam: `schemaVersion` absent/0 → v1 defaults (serde); >1 → hard
  error. Editor UI remains separate scope.

## Timed annotations → ASS burn-in (W-REC-R4-ANNOT)

- `nexusvl_recorder::annotations_to_ass(&AnnotationDocument, w, h, duration_ms)`
  renders the normalized timed document to an ASS script (`Script Info`,
  `PlayResX/Y`, `[Events]` with `Dialogue:` lines). `Text` items become
  positioned `\pos`+`\fs`+`\c&HBBGGRR&\alpha` events; `Box` items become
  `\p1` drawing rectangles (outline, or filled when `filled`). Other kinds are
  skipped; times clamp to `[0, duration]`, coords clamp into the frame.
  Legacy pixel-space annotation lists convert via
  `AnnotationDocument::from_legacy`.
- `recorder_export_annotations(path)` (Tauri cmd): for a project recording
  (video inside `Recordings/projects/<id>/`) reads `annotations.json`,
  resolves geometry from sibling `project.json`/`meta.json` (ffprobe
  fallback), writes `annotations.ass` into the project dir and burns it via
  `core.ffmpeg::burn_subtitles` (libass `subtitles=` filter; verified present
  in the bundled ffmpeg). Output is `…(subtitled).mp4` next to `screen.mp4`
  (burn_subtitles' standard suffix) and re-imported to the library like
  `recorder_export_annotated`.
  For non-project recordings the command reads the per-video
  `<stem>.annotations.json` sidecar and burns via a temp `.ass` file.
- `recorder_export_annotated` (legacy drawtext/drawbox filter chain) stays
  for the existing annotations UI; the ASS path is additive and does not
  remove it.

## Camera track ingest/normalize (W-REC-R3-CAMERA-BACKEND)

- `nexusvl_recorder::camera::ingest_camera(&CameraTools, dir, source,
  offset_ms)` implements the ARCH-wrecr3design §1.4 contract: the canonical
  artifact is always `camera.mp4` — faststart H.264 + AAC in MP4. Raw
  captures (`camera.webm`, `camera.raw.webm`, `camera.mov`, …) are
  transcoded with libx264 veryfast/crf23 → yuv420p; already-canonical
  H.264/MP4 sources are placed without re-encode. The source file is never
  modified. `probe()` (ffprobe JSON) + `usable()` guard reject empty
  MediaRecorder stubs (no video stream / ~0 duration / <4 KiB); re-ingest
  of a healthy `camera.mp4` is a no-op (`transcoded: false`).
- `ProjectStore::attach_camera(id, file, original, normalized, offset_ms)`
  indexes the track: `project.json` gets `files.camera` +
  `capture.capturedCamera`, `meta.json` gets `cameraOffsetMs`,
  `cameraFile`, `cameraOriginalFile`, `cameraNormalized` (new optional
  fields, schema stays v1).
- `recorder_camera_ingest(path, camera_offset_ms?, source?, project_id?)`
  (Tauri cmd): `path` locates the project (project dir / `project.json` /
  any file inside it, e.g. `screen.mp4`); `project_id` selects
  `<recordings>/projects/<id>` directly and wins over `path`. `source` is an
  explicit camera file; without it the standard `camera.*` candidates in
  the project dir are scanned. ffmpeg/ffprobe come from the core toolbox
  (user overrides/bundled honored). Returns
  `{projectId, camera, source, transcoded, cameraOffsetMs}`.

## Out of scope for R0 (per FORGE-wrecdecomp)

Platform backends (R1 Windows first), encoder/muxing (ffmpeg pipeline reuse),
cursor/zoom FX (R3), camera PiP, mobile `device:` sources, thumbnails.
