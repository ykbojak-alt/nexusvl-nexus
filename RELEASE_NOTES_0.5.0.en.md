# NexusVL 0.5.0 — release notes (draft)

> **Unsigned alpha build.** 0.5.0 ships **unsigned and not notarized**: Windows
> installers trigger a SmartScreen warning on first launch, macOS DMGs trigger a
> Gatekeeper warning. Code signing (Windows Authenticode + macOS Developer ID +
> notarization) is **scoped for a later release** — certificate/secrets are not
> yet wired into CI. Download only from the official GitHub Releases page.

## What's new in 0.5.0

### Native in-process screen recorder (replaces the Capptivo sidecar)
The recorder no longer shells out to an external Capptivo app. 0.5.0 ships a
**native, in-process capture backend** on Windows — no separate recorder to
install, no sidecar protocol in the hot path. Recording, encoding and finalize
all happen inside NexusVL.

- **Native Windows capture (WGC)** — Windows.Graphics.Capture frames via the
  `windows-capture` crate, in `crates/nexusvl-recorder/src/backend/windows/`.
- **System-audio + microphone** via `cpal` (loopback system mix + mic), per-chunk
  time-stamped; A/V sync kept on a shared capture epoch with `setpts` retime for
  variable-fps WGC.
- **Hardware encoder probe** — at start, probe `nvenc → hevc_nvenc → qsv → amf`
  (test-encode + `ffprobe`), fall back to `libx264 veryfast`. Feature-gated
  (`hw-encode`).
- **Cursor track** — 60 Hz cursor sampler → `cursor.json` (for later cursor
  rendering).
- **Area / region capture** — rubber-band area picker with DIP conversion and
  real `recorder_sources` integration.
- **Camera track** — a PiP camera preview in the recording view (`getUserMedia`),
  camera flag in the capture spec, camera track normalized and ingested into the
  project (`camera.rs`).
- **Timed annotations → ASS overlay** — annotations burned in via an ASS overlay
  (`ass.rs`) rather than only `drawtext`; robust path escaping.

> Platform note: the native capture backend is **Windows (WGC)** for this alpha.
> macOS (ScreenCaptureKit) and Linux (xdg-desktop-portal) backends are designed
> but not shipped in 0.5.0; on those platforms the recorder reports
> `native_available: false` and stays hidden.

### Permissions UI + structured start errors
- New **Permissions panel** (`pages/record/PermissionPanel.tsx`): shows each
  permission kind (screen capture, microphone, camera, source-picker consent) with
  its state (granted / denied / not determined / restricted / not applicable /
  unknown).
- **Structured start errors** — `RecorderStartError { code, permission, message,
  recovery, platform, detail }`; the UI maps `code → localized message + recovery
  action` (Request permission / Open settings / Relaunch / Reselect source).
  Never renders the raw backend message as-is.
- Permission snapshot + 7 commands (`recorder_permissions`,
  `recorder_request_*`, `recorder_open_*_settings`, `recorder_relaunch`).

### Library: batch operations over recordings
- Multi-select batch bar now covers recordings: **export subtitled** (burn
  `.srt`/`.vtt`), **burn annotations**, and **delete** — to system Trash (video +
  sidecars, row removed) or remove-from-library (row kept, `asset_id` NULL so the
  import scan doesn't resurrect it).

### i18n — 5 more languages for recorder UI
- Recorder UI strings extended from en/ru to **de/es/fr/ja/ko** (`+30 permission
  keys` + `+12 live permission-panel keys` + camera-ingest validation strings).
  Recorder UI is now localized across **7 languages** (en/ru/de/es/fr/ja/ko).
- CLDR plural forms (few/many) fixed for ru live-stream plural.

### Release infrastructure fixes
- New **CI release workflows** for Windows/Linux (`release-winlinux.yml`) and
  macOS (`release-macos.yml`).
- **Linux packaging rename** `captae → nexusvl` (`nexusvl.desktop`,
  `app.nexusvl.desktop.metainfo.xml`) — deb bundling in CI was failing on the
  stale Captae-branded desktop entry. `check-bundle-linux.sh` now matches
  `NexusVL.desktop` / `nexusvl-desktop`.
- Version bumped to `0.5.0` (Cargo workspace, desktop `package.json`,
  `tauri.conf.json`).
- Recorder deps added to `licenses/` regen (`wgc-capture`/`cpal`).

### Changed
- Recorder backend architecture: `CaptureBackend` seam (R0) → native Windows
  backend (R1) → cursor/camera/annotations/project-format layers (R2–R4).
- Native builds no longer report the sidecar as `unavailable`.

---

## Known limitations
1. **Native backend is Windows-only** in 0.5.0. macOS/Linux capture backends are
   designed but not shipped — recorder stays hidden there.
2. **Feature flag off by default** — `recorder_enabled` is still `false`; enable
   in **Settings → Screen recording**. 0.5.0 does **not** flip the default.
3. **Unsigned build** — SmartScreen (Windows) / Gatekeeper (macOS) warnings on
   first launch; signing is a later release.
4. **Auto-update not live** — 0.4.0 shipped without `latest.json`; this release
   still needs signed `latest.json` (roadmap item B) to enable in-app updates.
5. **Vector annotations** (pen/arrows) are not supported — text/box only; moved
   to a later version.
