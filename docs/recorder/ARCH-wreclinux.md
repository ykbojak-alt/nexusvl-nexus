# ARCH W-REC-LINUX-DESIGN — Linux backend for R1 (read-only)

ОТ: t4 (ARCH) -> КОМУ: ALICE (t1)  
Дата: 2026-12-01  
Режим: read-only. Код не изменялся. Основано на Capptivo recon `D:\Temp\capptivo-recon @2ad85b0` (`src-tauri/src/recorder/backend/portal_backend.rs`, `pulse_audio.rs`; macOS `system_audio.rs` is SCK companion — Linux system audio is Pulse/PipeWire-pulse in `pulse_audio.rs`) и NexusVL R1 design.

## 1. Goal

Конкретный Linux R1 backend, реализующий тот же `CaptureBackend` trait, что и Windows/macOS. Linux отличается моделью источников: portal dialog выбирает source, а не приложение перечисляет окна/экраны произвольно. Backend должен быть Wayland-first, с X11 работоспособностью через тот же portal path, и с явной capability matrix.

## 2. R1 trait mapping

| R1 method | Linux behavior |
|---|---|
| `is_supported()` | Session bus / XDG_RUNTIME_DIR present; PipeWire+portal runtime available. Final capability may fail at start. |
| `has_permission()` | Returns true (no TCC). Portal dialog itself is permission/consent flow. |
| `request_permission()` | No-op/true; real consent happens at `start()` portal selection. |
| `list_sources()` | Returns virtual source like `portal:auto` / "Screen or window (system picker)". No real enumeration/thumbnails. |
| `list_devices()` | Optional/empty for R1. |
| `start()` | Negotiate xdg-desktop-portal ScreenCast, get PipeWire node+fd, run PipeWire loop, produce `CaptureHandle`. |
| `sources_changed()` | None/poll; source loss detected by stream end/interruption. |

Orthogonality: trait unchanged. Linux-specific behavior exposed via capabilities (`can_enumerate_sources=false`, `can_pick_area` limited, `has_global_shortcut` Wayland-dependent).

## 3. Module layout

```text
crates/nexusvl-recorder/src/native/backend/linux/
  mod.rs              # LinuxCaptureBackend routing
  portal_backend.rs   # ashpd ScreenCast + PipeWire
  pulse_audio.rs      # Pulse monitor (system) + Pulse mic source
  cursor.rs           # X11 probe; Wayland metadata feed integration
  restore_token.rs    # persist/restore screencast token (can be in portal_backend)
```

Cargo features:

```toml
portal-capture = [
  "native",
  "dep:ashpd",
  "dep:pipewire",
  "dep:tokio",
  "dep:libpulse-binding",
  "dep:libpulse-simple-binding",
  "dep:cpal",
  "dep:x11rb",
]
```

## 4. Portal + PipeWire capture

Reference: `portal_backend.rs`.

### 4.1 Negotiation (ashpd, async)

- Create private current-thread tokio runtime for async portal calls.
- `Screencast::new()`, `create_session()`.
- `select_sources()` with `SourceType::Monitor | SourceType::Window`, `PersistMode::ExplicitlyRevoked`, restore token if available.
- `start()` shows portal dialog on first use or when token invalid. User cancel -> `RecorderError::Cancelled/Other` with clear message.
- Store `restore_token` from response for next session.
- `open_pipe_wire_remote()` returns fd; stream gives PipeWire `node_id` and optional position.

### 4.2 PipeWire main loop (blocking thread)

- Dedicated thread `portal-capture`.
- Build `pipewire::main_loop`, context, connect fd.
- Create stream `capptivo-screen`/`nexusvl-screen` with Video/Capture/Screen properties.
- `pipewire::channel` for quit signal (Send-safe into loop). On quit, `mainloop.quit()`.
- Rendezvous `SessionMeta` reports negotiated width/height/position/tracks_cursor or failure before returning `CaptureHandle`.

### 4.3 Frame conversion

- PipeWire buffers carry SPA video format; negotiate raw/BGRx/BGRA where possible. Convert to R1 `RawFrame { BGRA, bytes_per_row, timestamp }`.
- Timestamp: Capptivo notes PipeWire buffers stamped at dequeue time (no exposed pts in that API path) — few ms delivery-latency error, better than first-frame rebase. For NexusVL, document this; if pts available from buffer metadata, prefer it.
- On format/size change mid-stream: R1 MVP can treat as interruption/error or renegotiate if safe. Prefer stable-size contract; if changed, stop with clear interruption event.

### 4.4 Stop/lifecycle

- `CaptureHandle.stop` sends quit message to PipeWire channel.
- Drop clears portal cursor feed and stops audio taps.
- Join/detach carefully: never block UI finalize indefinitely.

## 5. Wayland/X11 matrix

| Environment | Capture | Cursor | System audio | Mic | Notes |
|---|---:|---:|---:|---:|---|
| Wayland + PipeWire + xdg-desktop-portal | Yes (primary) | Metadata when available, else Embedded/no follow-zoom | Pulse monitor via pipewire-pulse | Pulse/cpal | Preferred path |
| X11 + portal/PipeWire | Yes | X11 probe (`x11rb`) can own cursor track; portal Hidden | Pulse monitor | Pulse/cpal | Simpler cursor; still portal source selection |
| X11 without portal (legacy) | Not R1 target | possible via XShm/X11 | Pulse | Pulse | Out of scope for R1 unless explicitly added |
| No session bus / no PipeWire | No | no | maybe Pulse only | maybe | `is_supported/start` fails with actionable error |

Capability flags should be runtime-derived: `is_wayland()`, portal available cursor modes, audio device availability.

## 6. Cursor handling

Capptivo: X11 -> `CursorMode::Hidden` and X11 probe owns track. Wayland -> `Metadata` when portal advertises it, else `Embedded` (cursor painted in; no reliable follow-zoom track).

R1/R3 mapping:
- `tracks_cursor=true` when X11 probe or Wayland metadata active.
- Wayland Embedded: cursor visible in video, but `cursor.json` may be empty/unavailable; set notice/capability.
- Metadata cursor coords are stream-local; add stream origin `(x,y)` for global normalization.
- Cursor feed published into shared sampler/feed, normalized by `capture_rect`.

## 7. Fractional scaling

- PipeWire/portal may report stream size in physical pixels or logical depending compositor; capture rect/position must be normalized carefully.
- On fractional scaling (125%, 150%), avoid rounding drift in crop/cursor normalization. Use f64 for rect math, round only at pixel boundaries.
- Cursor normalization uses capture_rect in same coordinate space as reported stream/position. Add metadata tests with fractional scales.
- If compositor scales stream, record actual encoded width/height and scale_factor in meta; cursor.json must reference same capture_rect.

## 8. Restore tokens

- `select_sources(..., restore_token, PersistMode::ExplicitlyRevoked)`.
- Store token securely in app data (per-user, not in project). Key by app id + source kind if needed.
- If token invalid/revoked, portal prompts again; clear stale token on explicit failure.
- Never log token value.

## 9. TCC-analogue: portal permissions / consent

Linux has no macOS TCC, but portal is explicit consent gate:
- First `start()` shows system picker/dialog; user can deny/cancel.
- Cancellation must return clean error, no partial recording.
- Some portals remember grants; restore token is not a bypass of security model, only a UX hint.
- Sandbox/Flatpak future: portal path is compatible; direct device access is not.

## 10. Audio

### System audio

`pulse_audio.rs` PulseMonitorTap:
- Record default sink monitor `@DEFAULT_MONITOR@`.
- Works on PipeWire via `pipewire-pulse` and plain PulseAudio.
- Fixed f32le, 48kHz, stereo; Pulse server resamples. Bounded queue `AUDIO_CHANNEL_CAP`.
- Timestamp `epoch.elapsed()` at read; acceptable for R1, but document drift/latency caveat. Prefer Pulse latency API improvement later.

### Microphone

`PulseMicTap`:
- Default source `@DEFAULT_SOURCE@` or selected named source.
- Same format/channels/rate normalization as R1.
- Device selection by name/label; cpal may be used for enumeration where convenient, but Pulse source name is capture key.

## 11. R1 integration notes

- `CaptureHandle` same shape as Windows/macOS: BGRA frames, optional system_audio/mic, dropped_frames, epoch, stop.
- `tracks_cursor` may be false on Wayland Embedded; UI shows capability warning, not fatal error.
- `list_sources` returns portal picker pseudo-source; frontend should use capability `can_enumerate_sources=false` to show "Choose screen/window..." flow.
- Area picker (`can_pick_area`) may be limited/disabled on portal-only flows depending on compositor support.

## 12. Risks / validation

- Portal implementations vary (GNOME, KDE, wlroots, Hyprland). Test matrix required.
- PipeWire buffer format negotiation (BGRx/RGBx/NV12) needs robust conversion.
- Wayland cursor metadata not universally available.
- Restore token behavior differs across portals.
- Pulse monitor may capture silence if default sink monitor unavailable or permissions/session oddities.
- Fractional scaling + multi-monitor positioning can break cursor normalization.

## Bottom line

- Linux R1 backend uses xdg-desktop-portal ScreenCast + PipeWire, with Pulse/PipeWire-pulse for system audio and Pulse mic.
- Trait remains unchanged; Linux returns a picker pseudo-source and uses portal dialog as consent flow.
- Wayland/X11 matrix must be capability-driven: cursor metadata/X11 probe/fallback, fractional scaling normalization, restore token persistence.
- Main risk is compositor/portal variability; ship with explicit capability flags, clear errors, and matrix QA.