# Native screen recorder — epic roadmap (post-0.5.0)

Status: **in implementation** (2026-12-01). Owner decision: **own recorder
module inside NexusVL, native platform backends, full Capptivo parity** —
the Capptivo sidecar model is replaced, not extended.

## Implementation status (master @ a64cb9b)

| R | Status |
|---|---|
| R0 contract | ✅ `ebaf4ac` — CaptureBackend trait, types, MockBackend, contract doc |
| R1 Windows | ✅ `bbc26a0`+`9d62255`+`5f334e9`+`801d8aa` — WGC+cpal loopback/mic→ffmpeg frag-MP4, desktop wiring, encoder probe (libx264 default, hw auto-pick); A/V sync proven 3–23ms; CODEX review fixes (ffmpeg kill, A/V rebase, StopGuard) verified PASS; **real-WGC smoke 3/3 on roy1** |
| R1 macOS/Linux | 📐 designs done (`ARCH-wrecmac.md`, `ARCH-wreclinux.md`), impl pending (needs Mac/Linux hardware) |
| R2 region/mic/permissions | ✅ crop `693c19d`, AreaPicker real `d803818`, mic via cpal; permission model impl `ba1de0c`+`8d9f2b3` (snapshot schemaVersion=1, request/open-settings/relaunch commands, structured start errors); permission UI in flight (SPARK); manual picker+mic test pending |
| R3 camera/cursor | ✅ cursor 60Hz→cursor.json `41d591a`; camera normalize+ingest `37484f0`; camera UI `07db737` (getUserMedia PiP, camera flag) |
| R4 project/annotations | ✅ project store v1+atomic `4b6f9ad`, desktop wire `aa65a49`, project index `6956ecf`, timed annotations→ASS burn `fc77d39`; R4 review fixes in flight (DEVIN); editor UI pending (post-flip, E0/E1 spec `ARCH-wrece0spec.md`) |
| Flip gate | ✅ **FLIPPED @`0bc0ec2`** — `recorder_enabled` default `cfg!(windows)`, `native-recorder` default feature; manual picker+mic verified (3 real recordings), permission UI wired; sidecar stays fallback; gate doc §7 updated |

Source of truth for decomposition: `docs/recorder/FORGE-wrecdecomp.md`.
Capptivo reference source: v1.0.4 MIT (`SECHAK-AG/capptivo`) — porting/adapting
code is license-compatible; requires attribution in `THIRD_PARTY_NOTICES.md`
and per-file headers where code is derived.

## Goal

Replace the Capptivo sidecar with a native recorder: per-OS capture backends,
system audio + mic, hardware/ffmpeg encoding, region picker, camera track,
cursor/zoom effects, live annotations, project format and editor — all inside
`crates/nexusvl-recorder` + Record UI, mock-first (`?mock&rec`).

## Milestones (from FORGE decomp)

| R | Scope | Size | Key risk |
|---|---|---|---|
| R0 | Contract: `CaptureSource`/`RecorderConfig` types, `CaptureBackend` trait, `schemaVersion`, `MockBackend`, `docs/release/RECORDER-NATIVE-CONTRACT.md` | S | over-versioning |
| R1 | Screen + system audio → mp4: `backend/windows.rs` (WGC), `backend/macos.rs` (SCK), `backend/linux.rs` (xdg-desktop-portal/PipeWire); audio WASAPI/AVFoundation/Pulse; encoder hw/ffmpeg; session state machine | XL | 3 platform backends |
| R2 | Region picker + mic: area overlay, `cpal` mic, device enum/warm-up | M | overlay freeze on Windows, BT mic quirks |
| R3 | Camera + zoom + cursor FX: cursor 60Hz → cursor.json, camera track; MVP = raw + cursor + post-FX, live-FX → 0.6+ | XL | TS effects engine ~18 modules too big — MVP scope cut |
| R4 | Timeline + live annotations + project format (`schemaVersion=1`, atomic store) + editor parity (pen/highlighter/eraser/shape/arrow, ASS overlay) | L | editor UI volume |

Order: R0 → R1 (macOS-first, others stubbed) → R2 → R3(MVP) → R4.
Each milestone starts on the mock backend; real backends land per-platform.

## Parallel work already in flight

- ARCH W-REC-ARCH: module map, crate/Tauri compat, per-platform feasibility, encoder strategy, effort estimate.
- CODEX W-REC-FEAS: Windows spikes (`windows-capture`, `cpal`) + ffmpeg pipeline integration audit.
- SPARK W-REC-UX: UX spec for full Capptivo parity in our design system.
- DEVIN: W-REC-TESTS done (`29a92ba`); queue → W-REC-BATCH (scope E) → W-REC-R0 skeleton.

## Spike results (2026-12-01, Windows host)

- `windows-capture 2.0.1` (WGC): compiles + API verified — `docs/recorder/CODEX-wrecfeas.md`
- `cpal 0.17.3`: mic devices enumerated + capture works — same report
- System audio loopback: **works via cpal `build_input_stream` on default OUTPUT device** (Capptivo uses the same trick); 12s PoC captured real mix — `docs/recorder/CODEX-wrecaudio.md`
- ffmpeg audit: our pipeline is libx264-only, no hw encoders; system ffmpeg has nvenc/qsv/amf — encoder strategy TBD (ARCH report)
- Remaining R1 risks: A/V sync (shared epoch), WGC DPI/multi-monitor, no hw encode yet, Linux/Wayland matrix, macOS SCK/scap pin
- R1 design (draft): `docs/recorder/ARCH-wrecr1design.md` — Tauri-free CaptureBackend trait, Idle→Preparing→Recording→Finalizing state machine, shared-epoch A/V sync, libx264+fragmented-MP4 encoder now, hw-encode probe interface later

## Design docs (all delivered 2026-12-01)

- R1 recorder-core: `docs/recorder/ARCH-wrecr1design.md` — CaptureBackend trait, state machine, shared-epoch A/V sync, libx264+frag-MP4
- R2 region/mic/permissions: `docs/recorder/ARCH-wrecr2design.md`
- R3 camera/cursor/FX MVP: `docs/recorder/ARCH-wrecr3design.md`
- R4 timeline/project/editor MVP (ASS-overlay, no wgpu): `docs/recorder/ARCH-wrecr4design.md`
- Acceptance matrix: pending `FORGE-wrecaccept.md` (will land in `docs/recorder/`)

## Effort estimate (ARCH)

MVP recorder-core 3–5 weeks; 3-platform parity 6–10 weeks; editor/export engine = separate XL epic (wgpu/glyphon). Recommendation: split into **recorder-core** (capture+encode+save) and **editor/export** tracks; editor is a second product, not part of recorder MVP.

## Dependencies / constraints

- Platform matrix matches 0.5.0 release targets: Windows x64, macOS aarch64, Linux x86_64.
- Capture crates (MIT/Apache): `windows-capture`, `scap`, `screencapturekit-sys`, `ashpd`, `pipewire`, `cpal` — verify versions compile against our Tauri/Rust stack (CODEX spike).
- macOS Screen Recording TCC permission flow required (missing today) — part of R1/R2.
- `recorder_enabled` runtime setting: now defaults to `true` on Windows (flip `0bc0ec2`); per-user opt-out in Settings. macOS/Linux stay `false` until their backends land. Sidecar remains the fallback where native capture is unavailable.
- License: Capptivo MIT — attribution required wherever code is ported.

## Relation to 0.5.0

Independent epic; likely lands as 0.6.0+. Does not block platforms/signing work.
