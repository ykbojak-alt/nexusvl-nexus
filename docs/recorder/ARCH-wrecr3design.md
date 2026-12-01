# ARCH W-REC-R3-DESIGN — Camera, cursor capture, zoom/cursor FX MVP scope (read-only)

ОТ: t4 (ARCH) -> КОМУ: ALICE (t1)  
Дата: 2026-12-01  
Режим: read-only. Код не изменялся. Опирается на R1 (`ARCH-wrecr1design.md`), R2 (`ARCH-wrecr2design.md`) и Capptivo reference `D:\Temp\capptivo-recon @2ad85b0`.

## 0. Scope

R3 design покрывает:
1. **Camera track**: `getUserMedia` vs native AVFoundation/AVCaptureDevice (и Win/Linux аналоги).
2. **Cursor 60Hz capture -> cursor.json**: как делает Capptivo, и как адаптировать в NexusVL.
3. **Zoom/cursor FX MVP scope**: `raw + cursor + post-fx`, без live-FX TS engine (live-FX = 0.6+).
4. **Как ложится на recorder-core R1**.

Вне R3: full editor timeline UI, live preview compositing FX, captions, webcam background removal, multi-camera director.

## 1. Camera track

### 1.1 Capptivo reference

- Camera UI — отдельный WebView bubble (`src/windows/camera/*`).
- Preview/capture uses browser `navigator.mediaDevices.getUserMedia(...)` + `MediaRecorder`.
- `cameraCapture.ts`: arm during countdown (`getUserMedia` + inactive `MediaRecorder`), start after native screen capture is live; stamp `markCameraStarted` so offset = `camStart - screenEpoch`; chunks written via IPC `writeCameraChunk`; flush emits `camera://capture-flushed`.
- `flushCamera.ts` waits for final chunk flush before stop completes; avoids truncated tail.
- Output is typically WebM/VP9 (or mp4 depending on MediaRecorder support). `project/camera_track.rs` normalizes camera to faststart H.264 MP4 (`camera.webm` -> `camera.mp4`) because WebM live mux has no duration/cues and WKWebView/WebM decode path caused preview/editor issues; export used WebCodecs so bug was preview-only but dangerous.
- Mic in recorder WebView is avoided via native cpal (`micCapture.ts` note: getUserMedia audio session in recorder WebView can tear down camera bubble AVFoundation session on macOS).

### 1.2 getUserMedia vs native

| Option | Pros | Cons | Recommendation |
|---|---|---|---|
| **WebView getUserMedia + MediaRecorder** | Fastest cross-platform UI; reuses browser device picker/preview; low native code | MediaRecorder container/codec variability (WebM/VP9/MP4), live mux lacks duration/cues, chunk flush timing, WebView media session quirks, harder A/V sync guarantees, permission split (WebView vs native), extra transcode/normalize step | Acceptable for **R3 prototype/MVP** if isolated in camera bubble and normalized post-record |
| **Native AVFoundation/AVCaptureDevice (macOS)** | Precise timestamps/device control, consistent format, better integration with native pipeline, no WebM normalize | macOS-only code; more permission/UI work; camera preview window/composition needed | Best macOS long-term path |
| **Native Windows MF/Media Foundation** | Native timestamps/device control | Significant impl complexity; color space/format conversion | Phase after macOS or after MVP |
| **Native Linux V4L2/PipeWire camera** | Native control | Fragmented device behavior; preview/compositing work | Later phase |

### 1.3 Proposed NexusVL R3 decision

- **R3 MVP:** allow `getUserMedia` camera bubble path as pragmatic parity path, but treat camera file as *raw camera artifact* that is normalized before editor/import use.
- **R3.1/R4:** introduce native camera capture backend interface (`CameraCaptureBackend`) with macOS AVFoundation first, same epoch contract as screen/audio.
- **Do not** depend on WebView MediaRecorder for final canonical artifact.

### 1.4 Camera artifact contract (R1-compatible)

```text
recording/
  screen.mp4          # R1
  system.pcm/mic.pcm  # temp, muxed into screen/audio outputs
  cursor.json         # R3
  camera.raw.webm     # or camera.mp4 if MediaRecorder gives mp4
  camera.mp4          # normalized canonical camera track
  meta.json           # includes camera_offset_ms, has_camera, camera_source
```

`meta.json` fields:
- `camera_offset_ms`: ms from encoded screen timeline t=0 to camera first sample. Capptivo sets via `markCameraStarted` near `rec.start()`; R3 should stamp on shared epoch.
- `camera_file`: canonical normalized file.
- `camera_original_file`: optional.
- `camera_normalized`: bool.

Normalization (Capptivo pattern): if usable `camera.mp4` exists use it; else transcode `camera.webm` to faststart H.264 MP4 with ffmpeg, keep original. `is_usable` guards against empty MediaRecorder stub.

## 2. Cursor 60Hz capture -> cursor.json

### 2.1 Capptivo reference

`src-tauri/src/cursor/mod.rs`:
- Samples global cursor at ~60Hz during recording.
- `CursorSample { t, x, y, kind, shape }`, `t` seconds since record-start `t0` shared with video frame timestamps.
- Position normalized to captured source rect (`CaptureRect {x,y,width,height}` global points), resolution-independent.
- `kind`: `move/down/up`; v1 movement only, click events would need Input Monitoring event tap. Shape is ground truth from AppKit/system cursor when available.
- `CursorTrack { capture_rect, scale_factor, samples }` persisted as `cursor.json`.
- `CursorTracker::start(rect, scale_factor, t0)` spawns sampler; `stop()` joins and returns track. `disabled()` returns empty tracker for iOS device capture where Mac cursor is meaningless.
- Uses Core Graphics position polling on macOS (no TCC). Platform probes per OS; missing platform => empty/no samples.

### 2.2 Proposed NexusVL R3 design

#### Data model

```rust
pub struct CaptureRect { pub x: f64, pub y: f64, pub width: f64, pub height: f64 }
pub enum CursorKind { Move, Down, Up }
pub enum CursorShape { Default, Pointer, Text, Grab, Grabbing, Crosshair, ResizeEw, ResizeNs, ResizeNesw, ResizeNwse, NotAllowed, Alias, Copy, ContextMenu }

pub struct CursorSample {
    pub t: f64,              // seconds since CaptureHandle::epoch / recording t0
    pub x: f64,              // normalized 0..1 in capture rect
    pub y: f64,
    pub kind: CursorKind,
    #[serde(default, skip_serializing_if = "is_default")]
    pub shape: CursorShape,
}

pub struct CursorTrack {
    pub version: u32,        // add explicit version for NexusVL
    pub capture_rect: CaptureRect,
    pub scale_factor: f64,
    pub samples: Vec<CursorSample>,
}
```

#### Sampling

- Fixed cadence target 60Hz (`SAMPLE_HZ=60.0`), sleep/pacing loop on dedicated thread.
- Normalize using `CaptureHandle.capture_rect` and `scale_factor`. For out-of-bounds cursor, clamp or mark sample; keep behavior deterministic.
- Use same epoch as video/audio (`CaptureHandle::epoch`).
- Disabled when `tracks_cursor == false` (device capture, unsupported platform, user disabled cursor track).

#### Platform probes

| OS | Position/click/shape | Permission |
|---|---|---|
| macOS | Core Graphics position polling; AppKit cursor shape; click via event tap optional later | Position polling no TCC; click event tap needs Input Monitoring |
| Windows | `GetCursorPos` + `GetCursorInfo` + cursor handle shape mapping | No special TCC-like screen permission, but UIPI/secure desktop edge cases |
| Linux X11 | XCB/XQueryPointer | X11 only |
| Linux Wayland | portal metadata cursor / embedded cursor fallback; limited global pointer | compositor-dependent; capability-gated |

R3 MVP: movement + shape where cheap; clicks optional if event tap/Input Monitoring already granted, else degrade gracefully.

#### Artifact

Write `cursor.json` atomically at finalize (`*.tmp` then rename). Include in recording meta. If capture interrupted, write partial track with `truncated: true` in meta.

## 3. Zoom/cursor FX MVP scope

### 3.1 Capptivo reference

Capptivo has editor/engine timeline and layout logic: `engine/src/timeline/{zoom,cursor,segments,...}.rs`, `layout.rs`, `scene.rs`, GPU compositor. Exports are rendered through engine, not by replaying live DOM effects. Cursor replay uses captured samples; zoom/follow can be derived from cursor motion.

### 3.2 NexusVL R3 MVP scope

**In scope (data capture + post-fx ready):**
- Record raw `screen.mp4` (R1).
- Record `cursor.json` (60Hz normalized samples).
- Record camera track and `camera_offset_ms` if enabled.
- Persist enough meta for deterministic post-processing: capture rect, scale factor, fps, frame size, encoder, dropped frames, epoch offsets.
- Define post-fx input contract: editor/export consumes `screen.mp4 + cursor.json + meta.json (+ camera.mp4)`.

**Out of scope for R3 (defer to 0.6+):**
- Live-FX TS engine during recording/preview (real-time zoom/pan/cursor smoothing in webview canvas).
- Real-time GPU composition in recorder window.
- Complex auto-zoom heuristics with ML/attention models.
- Full Capptivo editor parity.

**Post-fx MVP (later, but design now):**
- Zoom follow: smooth center on cursor with deadzone and max speed.
- Click pulse/ring: from Down/Up samples or inferred events.
- Cursor highlight/smoothing: render system-like cursor sprite from shape.
- Background/padding/shadow: engine/compositor track, not recorder.

This keeps recorder reliable: capture first, effects later.

## 4. How it layers on recorder-core R1

### 4.1 R1 contracts reused

- `CaptureHandle.epoch` — shared clock for screen frames, audio, cursor, camera offset.
- `CaptureHandle.capture_rect/scale_factor/tracks_cursor` — cursor normalization.
- `RecorderController` finalize path — write artifacts atomically.
- `RecordingArtifact/meta` — extend, do not replace.

### 4.2 R3 additions

```text
RecorderController
  ├── screen capture (R1)
  ├── system/mic audio (R1/R2)
  ├── cursor tracker (R3)  -> cursor.json
  ├── camera recorder (R3)  -> camera.raw + normalized camera.mp4
  └── finalize              -> screen.mp4 + meta.json + cursor.json + camera.mp4
```

`start()` after capture handle is live:
- start cursor tracker with `capture.epoch`, `capture.capture_rect`, `capture.scale_factor`, unless disabled.
- arm camera recorder in UI/native layer; on first camera sample/chunk, record `camera_offset_ms` relative to epoch/encoded t0.

`stop()`:
- stop capture;
- stop cursor tracker and get `CursorTrack`;
- flush camera recorder (timeout-guarded; Capptivo waits for flush event, but should not hang forever);
- finalize video/audio mux;
- normalize camera;
- write `cursor.json`, `meta.json`, artifact record.

### 4.3 Failure modes

- Cursor tracker fails: warn, produce recording without cursor.json.
- Camera flush/normalize fails: warn, keep screen recording; attach raw camera if usable.
- Camera offset missing: null; editor can fallback to 0 with warning.
- Partial recording/interruption: write truncated meta and whatever artifacts are valid.

## 5. Open decisions

1. **Camera MVP implementation:** getUserMedia bubble first (fast) or native AVFoundation/MediaFoundation first (clean). Recommendation: getUserMedia for R3 MVP, native macOS camera backend R4.
2. **Click capture:** movement-only R3 or add Input Monitoring event tap on macOS/Win hooks. Recommendation: movement+shape R3, clicks R3.1 with explicit permission.
3. **Artifact layout:** flat files in recording dir vs project subdir. Recommendation: recording dir with stable filenames.
4. **Cursor format versioning:** include `version` from day 1.
5. **Zoom FX owner:** engine crate (Capptivo-like wgpu) vs lighter ffmpeg/filter export path. Recommendation: define data contract now; implementation in 0.6+ post-fx track.

## Bottom line

- **Camera:** R3 MVP can use WebView `getUserMedia`+`MediaRecorder` in isolated bubble, but canonical output must be normalized MP4 with `camera_offset_ms`. Native AVFoundation/MediaFoundation is the long-term clean path.
- **Cursor:** 60Hz fixed-cadence sampler, normalized to capture rect, same epoch as video/audio, atomic `cursor.json`. Movement+shape first; clicks gated by permission/platform hooks.
- **Zoom/cursor FX MVP:** capture raw+cursor+meta only; no live-FX TS engine. Post-fx consumes artifacts later (0.6+).
- **R1 layering:** add cursor tracker and camera recorder as parallel producers around existing controller lifecycle; finalize writes all artifacts atomically and degrades gracefully per-artifact.