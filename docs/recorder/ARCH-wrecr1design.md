# ARCH W-REC-R1-DESIGN — NexusVL recorder-core R1 (read-only design)

ОТ: t4 (ARCH) -> КОМУ: ALICE (t1)  
Дата: 2026-12-01  
Режим: read-only. Код не изменялся. Дизайн основан на Capptivo recon `D:\Temp\capptivo-recon @2ad85b0` (reference impl) и текущем NexusVL `crates/nexusvl-recorder` (sidecar bridge).

## 1. Цели R1

R1 = **native recorder-core** в NexusVL: захват экрана/окна, encode в MP4, базовый A/V sync, Tauri-free core + thin desktop command adapter. Не R1: полноценный editor/wgpu engine, captions, camera overlay, annotations, cloud/export polish.

**Принципы:**
- Tauri-free recorder core; UI/commands инжектят callbacks/state.
- Platform capture изолирован за trait (`CaptureBackend`).
- Test pattern backend обязателен с первого PR (CI без display/TCC).
- Crash-resilient output (fragmented MP4).
- FFmpeg как sidecar (совместимо с NexusVL bundle).

## 2. Модуль layout в `crates/nexusvl-recorder`

Текущее состояние: `annotations.rs, lib.rs, mock.rs, model.rs, sidecar.rs` — sidecar bridge к внешнему Capptivo.

Предлагаемый R1 layout (эволюция, не разрушение sidecar path):

```text
crates/nexusvl-recorder/
  Cargo.toml                  # features: native, scap-capture, wgc-capture, portal-capture, mock
  src/
    lib.rs                    # public API: Recorder, RecorderController, types, backend traits
    model.rs                  # wire/IPC types (keep existing sidecar types) + native recording types
    error.rs                  # RecorderError/AppError boundary for core
    sidecar.rs                # existing external recorder bridge (keep/fallback)
    mock.rs                   # existing mock sidecar; may extend for native mock
    annotations.rs            # existing
    native/
      mod.rs                  # feature-gated native recorder entry
      controller.rs           # RecorderController state machine
      types.rs                # CaptureSource/Device/Config/State/Event/Stats/Crop
      encoder/
        mod.rs
        ffmpeg.rs             # FFmpegEncoder: BGRA stdin -> fragmented MP4, PCM sidecars, mux
        hw_probe.rs           # encoder probe/cache/size-aware demotion
      backend/
        mod.rs                # CaptureBackend trait, CaptureHandle, RawFrame/RawAudio, pool
        test_pattern.rs       # synthetic backend for CI
        router.rs             # platform routing (optional)
        macos/
          mod.rs
          scap_backend.rs
          sck_window.rs
          system_audio.rs
          cpal_mic.rs
        windows/
          mod.rs
          wgc_backend.rs
          wasapi_audio.rs
          cpal_mic.rs
        linux/
          mod.rs
          portal_backend.rs
          pulse_audio.rs
      sync/
        mod.rs                # epoch/PTS helpers, silence padding, A/V alignment
      cursor/                 # R2+, but epoch contract defined now
        mod.rs
```

**Cargo feature sketch:**

```toml
[features]
default = []
native = ["dep:crossbeam-channel", "dep:parking_lot"]
scap-capture = ["native", "dep:scap", "dep:screencapturekit-sys", "dep:cpal", ...]
wgc-capture  = ["native", "dep:windows-capture", "dep:windows", "dep:cpal", ...]
portal-capture = ["native", "dep:ashpd", "dep:pipewire", "dep:libpulse-binding", "dep:libpulse-simple-binding", "dep:cpal", ...]
mock = []
```

NexusVL desktop will depend on `nexusvl-recorder` with platform-appropriate native features; existing sidecar bridge remains available for fallback/migration.

## 3. CaptureBackend trait (R1 proposed signatures)

Reference: Capptivo `recorder/backend/mod.rs`. Capptivo has `start` returning `CaptureHandle` with embedded stop closure; no `sources_changed` in trait. For NexusVL R1, keep trait minimal, add optional change notification.

### 3.1 Core data types

```rust
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::time::{Duration, Instant};
use crossbeam_channel::Receiver;

pub struct RawFrame {
    pub width: u32,
    pub height: u32,
    pub bytes_per_row: u32,      // may be padded; encoder must honor stride
    pub data: Vec<u8>,           // BGRA8888, height * bytes_per_row
    pub timestamp: Duration,     // measured from CaptureHandle::epoch
}

pub struct RawAudio {
    pub data: Vec<u8>,           // interleaved f32 LE PCM
    pub sample_rate: u32,
    pub channels: u16,
    pub timestamp: Duration,     // same epoch as RawFrame::timestamp
}

pub struct CaptureHandle {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub frames: Receiver<RawFrame>,
    pub system_audio: Option<Receiver<RawAudio>>,
    pub mic_audio: Option<Receiver<RawAudio>>,
    pub dropped_frames: Arc<AtomicU64>,
    pub epoch: Instant,          // shared clock contract for frame/audio/cursor
    pub capture_rect: CaptureRect, // global points for cursor normalization (R2)
    pub scale_factor: f64,
    pub tracks_cursor: bool,
    pub notice: Option<String>,  // non-fatal notice (e.g. scaled capture)
    stop: Option<Box<dyn FnOnce() + Send>>,
}

impl CaptureHandle {
    pub fn stop(&mut self) { if let Some(stop) = self.stop.take() { stop(); } }
}
impl Drop for CaptureHandle { fn drop(&mut self) { self.stop(); } }
```

### 3.2 Trait

```rust
pub trait CaptureBackend: Send + Sync {
    /// Backend can run on current OS/runtime (feature compiled, APIs available).
    fn is_supported(&self) -> bool;

    /// Screen-recording permission granted (macOS TCC; Windows/Linux usually true).
    fn has_permission(&self) -> bool;

    /// Request permission; returns current state. macOS may require app restart.
    fn request_permission(&self) -> bool;

    /// Enumerate capturable sources for picker.
    /// `include_thumbnails=false` skips expensive screenshot/preview capture.
    fn list_sources(&self, include_thumbnails: bool) -> Result<Vec<CaptureSource>, RecorderError>;

    /// Enumerate iOS/USB devices (optional; default empty).
    fn list_devices(&self) -> Result<Vec<CaptureDevice>, RecorderError> {
        Ok(Vec::new())
    }

    /// Start capture. Returns live handle immediately; producer runs on background thread(s).
    fn start(&self, config: &RecorderConfig) -> Result<CaptureHandle, RecorderError>;

    /// Optional: subscribe to source changes (display/window added/removed).
    /// Default: no-op; UI polls `list_sources`.
    fn sources_changed(&self) -> Option<Receiver<SourcesChangedEvent>> {
        None
    }
}

pub enum SourcesChangedEvent {
    SourcesChanged,
    SourceLost { source_id: String },
}
```

**Design notes:**
- `stop` is on `CaptureHandle`, not trait: backend owns producer thread lifetime; handle makes idempotent stop ergonomic and Drop-safe.
- `sources_changed` is optional in R1 (polling acceptable first). Capptivo has no trait method; interruption is observed by frame/audio channel close. R1 can detect `SourceLost` when producer exits unexpectedly and emit `RecorderEvent::Interrupted`.
- Channel bounds: `CAPTURE_CHANNEL_CAP = 8` (~260ms at 30fps) and `AUDIO_CHANNEL_CAP = 1024` (Capptivo uses 1024; covers multi-second encode stalls given WASAPI ~3ms packets). Drop oldest/count dropped frames, never unbounded memory growth.

## 4. Session state machine

Reference: Capptivo `RecorderState` and `RecorderController`.

### 4.1 States

```rust
pub enum RecorderState {
    Idle,
    Preparing { source_id: String },      // optional: permission/window prepare
    Countdown { remaining: u32 },          // UI-driven; controller may stay Idle/Preparing until start
    Recording { started_at_ms: i64 },
    Paused { elapsed_ms: i64 },            // R1: can defer; R1.1 if needed
    Finalizing,
    Error { message: String, fatal: bool },
}
```

**R1 simplification:** `Paused` can be deferred unless already cheap. Capptivo supports pause flag; MVP can ship record/stop only. `Countdown` can be UI-only while backend is Idle, or explicit state — pick one and keep consistent.

### 4.2 Transitions

```text
Idle -> Preparing -> Recording -> Finalizing -> Idle
Idle -> Recording -> Finalizing -> Idle           (direct start)
Recording -> Error{fatal=false} -> Finalizing/Idle (salvage partial)
Recording -> Error{fatal=true} -> Idle
any active -> Idle on cancel/fatal cleanup
```

**Invariants:**
- Only one active recording session.
- `start()` fails with `Busy` if active.
- `stop()` is idempotent; second stop returns current/finalized artifact or no-op.
- Finalizing always runs: close stdin, wait ffmpeg with timeout, mux PCM sidecars, emit artifact/failed event.
- `Drop`/panic safety: stop flag set, ffmpeg child killed/reaped, temp PCM cleaned best-effort.

### 4.3 Events

```rust
pub enum RecorderEvent {
    StateChanged { state: RecorderState },
    Elapsed { seconds: f64 },
    Level { mic_db: f32, system_db: f32 }, // optional R1.1
    Warning { code: String, message: String }, // non-fatal: scaled, hw fallback, dropped frames
    Interrupted { reason: String, frames_encoded: u64 },
    Error { message: String, fatal: bool },
    Completed { artifact: RecordingArtifact },
}
```

Capptivo emits events via injected `EmitFn = Arc<dyn Fn(RecorderEvent)+Send+Sync>` — keep this pattern so core is Tauri-free.

## 5. A/V sync strategy (shared epoch + cpal loopback trick)

### 5.1 Shared epoch contract

- `CaptureHandle::epoch: Instant` is the single capture clock.
- Every `RawFrame.timestamp` and `RawAudio.timestamp` is `Duration` since `epoch`.
- Cursor sampler (R2) uses the same epoch.
- **Do not** rebase to first encoded frame. Rebasing causes cursor/audio lead by warm-up gap (Capptivo comment: classic bug).

### 5.2 Video pacing

- Encoder receives frames in capture order. For VFR-ish sources, encoder may duplicate last frame or use frame PTS strategy; R1 can start CFR by target fps and drop/dup to maintain timeline, or write actual PTS if ffmpeg path supports it. Capptivo writes rawvideo frames sequentially at configured framerate and relies on capture pacing/dup logic in controller.
- Bounded frame channel + dropped counter. Report dropped frames in stats/warning.

### 5.3 Audio alignment

- Audio packets carry capture timestamps on the same epoch.
- On write, if `timeline_secs * rate * channels * 4 > pcm_bytes_written`, pad silence (`pad_system_to`/`pad_mic_to` pattern from Capptivo). This fixes late-arriving first audio packet / gaps.
- Lock sample rate/channels after first non-empty PCM chunk; warn on later changes, resample only if explicitly added (R1: warn+best effort or reject change).
- System audio and mic are separate PCM sidecars during capture (`system.pcm`, `mic.pcm`, f32le). On finish: remux/mux as AAC into final MP4 (`-c:a aac -b:a 192k` or similar), mix mic+system when both present (ffmpeg amix/filter_complex) or map as separate tracks if desired later.

### 5.4 cpal loopback trick (Windows/WASAPI, applicable pattern)

Capptivo uses WASAPI loopback for system audio and cpal for mic. For cpal loopback on output devices (where supported), the "trick" is to open an input stream on a loopback/output endpoint and timestamp samples against the shared epoch at callback arrival, then compensate by known device latency where API exposes it. R1 practical rule:

- **macOS:** SCK companion stream gives system audio timestamps; convert to epoch.
- **Windows:** WASAPI loopback provides audio buffer QPC/timestamps; normalize to `CaptureHandle::epoch`.
- **Linux:** Pulse monitor timestamps/latency; normalize to epoch.
- **Mic:** cpal input callbacks timestamped at arrival; measure callback-to-epoch offset once and keep monotonic.

R1 should not over-promise sample-accurate sync; target <1 frame drift at 30fps, log drift metrics.

## 6. Encoder strategy (libx264 now vs hw later, как у Capptivo)

### 6.1 R1 default

- **Default:** `libx264` software encoder, `-preset veryfast` (or `ultrafast` for oversized fallback), `yuv420p`, fragmented MP4.
- Reason: deterministic availability in NexusVL-bundled ffmpeg, no GPU driver surprises, easiest cross-platform CI.
- Bitrate: Capptivo-like scale by pixel count and quality preset.

```text
Balanced: 4_000_000 * pixels / 2_073_600, clamp 2_000_000..40_000_000
High:     8_000_000 * pixels / 2_073_600, clamp 2_000_000..40_000_000
```

### 6.2 HW later (R1.1/R2, same shape as Capptivo)

Keep `EncoderChoice`/probe interface from day 1:

```rust
pub struct EncoderChoice {
    pub name: &'static str,            // h264_videotoolbox, h264_nvenc, ...
    pub pre_input_args: &'static [&'static str],
    pub pix_fmt: Option<&'static str>,
    pub upload_filter: Option<&'static str>, // VAAPI hwupload
    pub tuning_args: &'static [&'static str],
}
```

- Probe with 2-frame smoke encode to null muxer, ~100ms, cache per process.
- `pick_for(ffmpeg, width, height)` re-probes for actual frame size. Capptivo guard: `HW_ENCODER_EDGE=4096`; demote to software if hw encoder refuses large frames.
- Candidate order (later): macOS VT, Windows NVENC/QSV/AMF, Linux VAAPI/NVENC, then libx264. Exclude `h264_mf` unless proven useful.
- Config flag: `recorder.encoder = auto|software|h264_nvenc|...` for debug/rollout.

### 6.3 FFmpeg command shape (R1)

```text
ffmpeg -hide_banner -loglevel error -y
  -f rawvideo -pixel_format bgra -video_size WxH -framerate FPS -i pipe:0
  -c:v libx264 -preset veryfast -b:v <bps> -pix_fmt yuv420p
  -r FPS -movflags +frag_keyframe+empty_moov+default_base_moof
  screen.mp4
```

Finish: close stdin, wait with timeout (30s), kill on timeout, then mux PCM sidecars:

```text
ffmpeg -y -i screen.mp4 -f f32le -ar 48000 -ac 2 -i system.pcm
  -filter_complex [1:a]... -map 0:v -map [a] -c:v copy -c:a aac -b:a 192k
  -shortest -movflags +faststart out.mp4
```

(Exact filter graph depends on single/dual audio; follow Capptivo's proven sidecar mux pattern.)

## 7. NexusVL integration notes

- **Existing `nexusvl-recorder` sidecar bridge:** keep as fallback. Add native backend behind feature flag and `recorder.backend = sidecar|native` setting later.
- **Desktop commands:** adapt Capptivo command shape to NexusVL `apps/desktop/src-tauri/src/commands/*` and state. Do not copy app shell.
- **Permissions:** macOS TCC screen recording/mic/camera prompts need NexusVL UX. Windows needs no screen permission gate but mic/camera do.
- **Output path:** R1 can write MP4 into NexusVL-managed recordings dir and import into library via existing `import_file`/library flow.
- **Licensing:** any code copied/adapted from Capptivo MIT must preserve attribution and be reflected in THIRD_PARTY_NOTICES.

## 8. R1 acceptance criteria (design target)

- `cargo test -p nexusvl-recorder --features native` passes with test pattern backend, no display/TCC.
- 60s synthetic recording produces playable fragmented MP4, valid duration, no ffmpeg deadlock.
- Dropped-frame counter and warning surfaced when encoder stalls.
- Stop/finalize timeout kills ffmpeg child; no orphan process.
- A/V sync: synthetic tone/click fixture within 1 frame at 30fps (R1 target), drift metric logged.
- No `tauri` dependency in recorder core.

## 9. Open decisions (need ALICE/owner)

1. **Crate boundary:** extend `nexusvl-recorder` with `native` feature (recommended) vs new `nexusvl-capture` crate.
2. **Pause support in R1:** include or defer. Capptivo supports pause flags; adds timeline complexity.
3. **Output format:** plain MP4 file only vs Capptivo-like project dir (`screen.mp4`, `cursor.json`, `meta.json`). For NexusVL library import, plain MP4 is enough for R1.
4. **First platform:** Windows WGC, macOS SCK, or Linux portal. Recommendation: Windows first if primary dev/QA target; macOS if owner machine is Mac.
5. **Audio in R1:** screen-only first or system audio+mic in R1. Recommendation: screen-only R1a, add audio R1b.