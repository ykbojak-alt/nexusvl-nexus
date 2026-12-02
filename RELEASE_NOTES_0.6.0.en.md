# NexusVL 0.6.0 — release notes (draft)

> **Version number is TBD at release:** 0.5.1 or 0.6.0 (this text uses "0.6.0" as the
> working name). Draft assembled from `master` after the `v0.5.0` tag (`8191fff`); none
> of the items below are in 0.5.0.

> **Unsigned alpha (if it stays unsigned):** until code signing / `latest.json` are wired
> into CI (0.5.0-B/C), the build ships unsigned — SmartScreen (Windows) / Gatekeeper
> (macOS). If the owner's secrets land before release, this block is rewritten for a
> signed build.

## What's new in 0.6.0 (everything below are commits in `master` after `v0.5.0`)

### The native recorder is now on by default on Windows (flip)
In 0.5.0 the native backend was in the build but **off** (`recorder_enabled = false`).
The flip inverts that: on Windows the recorder is **on by default**, and the
`native-recorder` feature is in the default build features.

- `recorder_enabled = cfg!(windows)` — `true` on Windows; stays `false` on macOS/Linux
  (no backend there yet).
- `default = ["native-recorder"]` — the feature is now built by default.
- Turn it off per-user in **Settings → Screen recording** (a saved value overrides the
  default).

### Text to speech (TTS) via Fish Audio
Read text aloud through the cloud provider **Fish Audio** with your own key (no NexusVL
subscription).

- **Settings → Text-to-speech**: provider `Off / Fish Audio`, **Voice ID** (Fish
  `reference_id`, optional), **Key** field.
- The key lives in `secrets.json` (owner-only, permissions 600), **not** in
  `settings.json`; the UI shows only the tail `…last4`. **Clear** erases it.
- **Test** synthesizes a short phrase and plays it (`tts_test` → `api.fish.audio/v1/tts`,
  Bearer, mp3 128 kbps, normalize). Errors are an HTTP status plus a short reason; the
  key never appears in logs.

### Project transcription / AI subtitles (Transcribe)
Any recording project can be transcribed locally (the same faster-whisper engine; audio
is never uploaded).

- A **Transcribe project** button on the **project editor page** (`#/editor/:projectId`).
- Writes next to `screen.mp4`: **`captions.json`** (cues, version 1: language/model/
  `created_at`) and **`captions.srt`** (the same text in SRT); the plain text is stored in
  the linked Library item's `transcript` field → searchable with subtitles.
- No speech → a clear error, nothing is written; the run is a tracked task.

### Editor shell + project export
- Page `#/editor/:projectId`: video preview, timeline segments, annotations panel,
  cursor-overlay toggle, Transcribe button.
- **Export project** — export the project through the editor engine right from the page
  (pick a preset → headless ffmpeg MP4 + a result report).

### Editor/export engine (editor-engine, E0–E2 + E5-core)
New crate `nexusvl-editor-engine` — a separate epic that does not touch the recorder core:

- **E0** — contract: `RenderDocument` schema v1 + resolver + ADRs (crate boundary,
  export-truth, artifact-contract).
- **E1** — headless export: `project.json + screen.mp4 + … → MP4` via ffmpeg; trim/cut
  segments; camera layout; background/padding; ASS annotation burn-in; atomic export (no
  partial files).
- **E2** — cursor+zoom without wgpu: `cursor.json` v1 loader, smoothing/resample, cursor
  sprite, click-pulse, zoom-follow/keyframes with deadzone; `cursor_overlay.rs` +
  `zoompan.rs`.
- **E5-core** — presets: preset catalog, hardware-encoder probe (hw → sw fallback),
  export-job lifecycle (progress/cancel/retry), metadata + thumbnail, a C4 export report.
- **Licenses:** the E3 GPU path (wgpu/glyphon) is **not** yet a dependency (see the note
  in `licenses/README.md`); regenerate `licenses/` when E3+ adds them.

### Precise / multi-range cut (backend)
- `cut_ranges` — cut several ranges in one ffmpeg pass; the `task_cut_ranges` command
  (multi-range cut → a new asset). "No ranges to keep" / "Cut of {title}" strings are
  localized in 7 languages.

### Auto silence-trim (backend, no UI yet)
- Silence detection + keep-range computation (`core: silence detection + keep-range`), and
  the **`library_silence_scan`** command (silence spans + keep-ranges). Ready at the
  backend level; **no UI button yet** — lands in later waves.

### i18n
- UI strings extended: editor (13 keys ×5 locales), `cut_ranges` (×6 Rust-dictionary
  locales), TTS/transcribe strings. UI in 7 languages (en/ru/de/es/fr/ja/ko).

---

### Changed
- Recorder: default flip (Windows) — native capture is now the default path.
- Architecture: `nexusvl-editor-engine` — a separate crate (E0→E2, E5-core) with the
  RenderDocument contract and headless export.

---

### Known limitations
1. **Native capture backend is Windows-only.** macOS (ScreenCaptureKit) and Linux
   (xdg-desktop-portal) are designed but not shipped; `recorder_enabled` stays `false`
   there.
2. **Signing / auto-update** — if not wired before release (0.5.0-B/C), the build is
   unsigned and in-app auto-update is not live (needs a signed `latest.json`).
3. **Editor:** E3 (GPU annotations/captions via wgpu+glyphon) and E4 (live preview) are
   not in this release; export annotations go through the ASS fallback. E5 layout/social
   (9:16/1:1/4:5 aspects) is pending.
4. **Vector annotations** (pen/arrows) are not supported — text/box only.
5. **TTS** — the only synthesis entry point right now is the **Test** button (phrase
   preview).
6. **Silence-trim** and **multi-range cut** — backend ready; UI buttons come in later
   waves (may appear by release).
7. **Player-trim UI** — in progress (SPARK); if it lands by release, lines are added here.
