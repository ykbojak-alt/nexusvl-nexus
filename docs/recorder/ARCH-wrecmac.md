# ARCH W-REC-MAC-DESIGN — macOS backend for R1 (read-only)

ОТ: t4 (ARCH) -> КОМУ: ALICE (t1)  
Дата: 2026-12-01  
Режим: read-only. Код не изменялся. Основано на Capptivo recon `D:\Temp\capptivo-recon @2ad85b0` (`src-tauri/src/recorder/backend/{scap_backend,sck_window,system_audio,avf_device}.rs`, `cpal_mic.rs`, permissions/capabilities wiring) и NexusVL R1 design.

## 1. Goal

Конкретный macOS R1 backend, реализующий `CaptureBackend` trait из R1 без изменения trait contract, используемого Windows backend. macOS backend выдаёт `CaptureHandle` с теми же гарантиями: shared epoch, bounded BGRA frame channel, optional audio receivers, dropped counter, idempotent stop.

## 2. R1 trait mapping (orthogonal to Windows)

R1 trait остается platform-neutral:

```rust
fn is_supported(&self) -> bool;
fn has_permission(&self) -> bool;
fn request_permission(&self) -> bool;
fn list_sources(&self, include_thumbnails: bool) -> Result<Vec<CaptureSource>, RecorderError>;
fn list_devices(&self) -> Result<Vec<CaptureDevice>, RecorderError>;
fn start(&self, config: &RecorderConfig) -> Result<CaptureHandle, RecorderError>;
fn sources_changed(&self) -> Option<Receiver<SourcesChangedEvent>>;
```

| R1 method | Windows impl | macOS impl |
|---|---|---|
| `is_supported` | WGC `GraphicsCaptureApi::is_supported()` | `scap::is_supported()` / SCK availability; feature-gated |
| `has_permission` | true (no screen TCC) | ScreenCaptureKit/TCC screen recording status |
| `request_permission` | true/no-op | trigger TCC prompt/registration; may require relaunch |
| `list_sources` | Win32/window+monitor enumeration | `scap`/SCK shareable content; display + window, thumbnails optional |
| `list_devices` | empty/default | AVF iOS devices when enabled (`device:` prefix) |
| `start` | WGC + WASAPI + cpal mic | display: scap; window: sck_window; audio: system_audio companion + cpal mic |
| `sources_changed` | optional poll/watch | optional poll/watch; R1 can poll |

Orthogonality rule: no macOS-specific fields in trait; macOS specifics live in backend module and `CaptureHandle.notice/metadata`.

## 3. Module layout

```text
crates/nexusvl-recorder/src/native/backend/macos/
  mod.rs              # MacCaptureBackend, routing, feature gates
  scap_backend.rs     # display capture via scap 0.0.8
  sck_window.rs       # window capture via DesktopIndependentWindow (SCK sys)
  system_audio.rs     # companion SCStream for system audio
  avf_device.rs       # optional iOS device capture (CoreMediaIO+AVFoundation)
  cpal_mic.rs         # Core Audio mic capture via cpal 0.17 (shared with Windows impl shape)
  picker_sources.rs   # display/window enumeration helpers
  source_preview.rs   # optional thumbnails via SCScreenshotManager
  window_prepare.rs   # raise/unminimize selected window before countdown
```

Cargo features:

```toml
native-macos = ["native", "scap-capture"]
scap-capture = ["dep:scap", "dep:screencapturekit-sys", "dep:objc", "dep:objc_id", "dep:block", "dep:core-graphics", "dep:cpal"]
avf-device-capture = ["scap-capture"] # optional
```

Pin: `scap = "=0.0.8"` as Capptivo does. Rationale: capptivo isolates scap behind trait and avoids known window-lookup crash path; upgrades are separate risk.

## 4. Display capture: scap 0.0.8

Reference: `scap_backend.rs`.

### 4.1 Why scap only for displays

Capptivo comment: `scap::Target::Window` looks up windows through `NSApp windowWithWindowNumber`, which is null for other apps and aborts process. Therefore:
- `display:*` -> scap backend.
- `window:*` -> native SCK window backend (`sck_window.rs`).

### 4.2 CaptureHandle producer

- `scap::Capturer` is not `Send`; build and drive entirely inside producer thread.
- `start()` hands source_id/config into thread, receives rendezvous with resolved output size/fps before returning `CaptureHandle`.
- Frame callback copies BGRA into `RawFrame` with `timestamp = now_since_epoch` on shared epoch.
- Bounded frame channel, `try_send`; on Full increment `dropped`.
- Honor stride/padding; preserve `bytes_per_row`.

### 4.3 Size / encoder edge

Use R1 `HW_ENCODER_EDGE=4096` rule. If native capture exceeds hardware edge, prefer GPU-side scaling in capture config if scap/SCK allows; else set `notice` and let encoder `pick_for` demote to software fallback (Capptivo pattern). Notice surfaces as non-fatal warning.

## 5. Window capture: SCK `DesktopIndependentWindow`

Reference: `sck_window.rs`.

### 5.1 Rationale

Avoid scap window path crash and get precise window capture. `DesktopIndependentWindow`/SCK window filter gives direct window stream.

### 5.2 First-frame contract

- Encoder dimensions come from **first complete CVPixelBuffer**, not precomputed guess. This keeps `CaptureHandle.width/height` aligned with actual FFmpeg input, avoiding letterbox/black bars.
- `ReadyGate` sends `CaptureReady = Ok(([w,h], epoch, epoch_host_ns))` on first complete frame, or Err on setup failure/timeout.
- `FIRST_FRAME_TIMEOUT = 10s`.

### 5.3 Frame copy

- Ignore non-screen output type and incomplete statuses except Complete/Started.
- `copy_bgra_frame(&pixel, &sample, epoch_host_ns, epoch)` normalizes pixel buffer to BGRA `RawFrame`.
- `try_send` to bounded channel; dropped counter on full.

### 5.4 Stop

`stop: Arc<AtomicBool>` checked by producer; SCK stream stopped and joined on handle stop/drop. Idempotent.

## 6. System audio: companion SCStream

Reference: `system_audio.rs`.

### 6.1 Why companion stream

scap 0.0.8 has no `captures_audio`. Capptivo uses a tiny companion SCStream via `screencapturekit-sys`. High-level `CMSampleBuffer::new` null-derefs on audio buffers (no sample-attachments array), so sys callback uses raw `CMSampleBufferRef` and pulls PCM directly.

### 6.2 Design

```rust
pub struct SystemAudioTap {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
    pub system_rx: Receiver<RawAudio>,
}

impl SystemAudioTap {
    pub fn start(source_id: &str, epoch_host_ns: u64) -> Result<Self, RecorderError>;
    pub fn stop(&mut self);
}
```

- Runs on dedicated thread `sck-companion-audio`.
- Output type audio (`OUTPUT_TYPE_AUDIO = 1`); ignore screen.
- Convert PCM to interleaved f32 LE at 48kHz/stereo target when possible; or pass actual format and let encoder lock/convert (Capptivo locks format after first non-empty chunk).
- `epoch_host_ns` must match video stream's capture epoch host clock so audio PTS and frame PTS share timeline. `pcm_from_ref(&sample, epoch_host_ns)` computes `RawAudio.timestamp`.
- `forward_audio` pushes to bounded `AUDIO_CHANNEL_CAP`; on full, drop/count warning (never block capture callback).
- Panics caught around CoreMedia extraction (`catch_unwind`) — never abort app.

### 6.3 Dual-session caveat

Dual SCStream (video scap + audio companion) ceiling is 2x SCK sessions. Acceptable for R1; future upgrade can fold audio into video stream when using newer capture stack.

## 7. Microphone: cpal 0.17

- Reuse R1/R2 mic design: cpal 0.17 on macOS, stable device id, warm/cool, `mic_audio: Option<Receiver<RawAudio>>`.
- Do not use WebView getUserMedia for recorder mic selection/capture.
- cpal 0.17 required (0.16 CoreAudio segfault on macOS 26+ per Capptivo note).

## 8. Optional iOS device capture: AVF/CoreMediaIO

Reference: `avf_device.rs`.

- Not SCK. Connected iOS device exposed as CoreMediaIO external capture device after `kCMIOHardwarePropertyAllowScreenCaptureDevices` opt-in.
- `device:*` ids routed to AvfDeviceBackend/router.
- Dimensions learned from first frame; no crop/cursor; device orientation changes mid-recording unsupported in R1.
- Audio is device muxed audio; `capture_system_audio` maps to AVCaptureAudioDataOutput in this mode.
- `tracks_cursor=false` (Mac cursor meaningless on phone screen).
- R1 recommendation: feature-gate `avf-device-capture`, off by default until core screen capture is stable.

## 9. TCC / permission flow (Screen Recording + Mic)

### 9.1 Screen Recording

- `has_permission()`: query screen capture permission state. For scap/SCK this is TCC Screen Recording.
- `request_permission()`: trigger OS registration/prompt. macOS may not flip to granted until app restart.
- `recorder_check_permissions` returns `screen_recording: Granted|Denied|NotDetermined`.
- `can_record` false when not granted.
- UI: preflight before countdown; if denied/not determined show explanation + "Open System Settings" (`x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture`) + "Relaunch NexusVL" when restart required.
- `needs_restart_after_permission = true` on macOS.

### 9.2 Microphone

- Native cpal mic requires macOS microphone TCC.
- Request on mic toggle-on or before recording start. Denied -> open `Privacy_Microphone` settings.
- Do not confuse with WebView microphone permission.

### 9.3 Camera (R3, noted here)

- Camera bubble getUserMedia/native camera needs camera TCC. Separate prompt/settings link.

## 10. Integration details

- **Window exclusion:** own recorder overlay/HUD/camera windows should be excluded from screen capture where SCK allows (`SCContentFilter` excludes windows/apps). Capptivo has `can_exclude_overlays=true` on macOS.
- **Window prepare:** `window_prepare.rs` raises/unminimizes selected window during countdown.
- **Source thumbnails:** SCScreenshotManager for picker previews; expensive, only when `include_thumbnails=true`.
- **Threading:** all Objective-C/SCK objects owned inside producer thread; communicate via channels/atomics.
- **Errors:** permission denied -> `RecorderError::PermissionDenied`; unsupported -> `Unsupported`; invalid source -> `InvalidSource`.

## 11. Risks / validation

- `scap 0.0.8` pin is old but isolated; validate on macOS 14/15/26 targets.
- Dual SCK session overhead; monitor CPU/memory.
- First-frame timeout can hit on locked/minimized windows or permission edge cases.
- System audio PTS drift: log drift metric, pad silence by timeline.
- TCC restart requirement: UX must be explicit.
- AVF device capture adds CoreMediaIO complexity; keep feature-gated.

## Bottom line

- macOS R1 backend fits `CaptureBackend` unchanged: same handle/epoch/channel/stop contract as Windows.
- Display capture uses `scap = "=0.0.8"`; window capture uses native SCK `DesktopIndependentWindow` with first-frame size contract.
- System audio uses sys-level companion SCStream with `epoch_host_ns`-aligned timestamps; mic uses cpal 0.17.
- iOS device capture is optional AVF/CoreMediaIO feature-gated path.
- TCC UX must handle Screen Recording + Mic explicitly, including macOS restart-after-grant.