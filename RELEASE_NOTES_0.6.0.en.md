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
Any recording project can be transcribed locally (the same faster-whisper engine; audio is
never uploaded).

- The transcription engine ships: local whisper → next to `screen.mp4` it writes
  **`captions.json`** (cues, version 1: language/model/`created_at`) and **`captions.srt`**
  (the same text in SRT); the plain text is stored in the linked Library item's
  `transcript` field → searchable with subtitles.
- No speech → a clear error, nothing is written; the run is a tracked task.
- A **Transcribe project** button lives on the project editor page (`#/editor/:projectId`);
  see the note on editor-page availability below.

### Project editor page + export
- Page `#/editor/:projectId`: video preview, timeline segments, annotations panel,
  cursor-overlay toggle, Transcribe button.
- **Export project** — export the project through the editor engine right from the page
  (pick a preset → headless ffmpeg MP4 + a report; the **Include annotations** checkbox burns
  the project's annotations in).

> **Note (important):** everything above is **implemented in the engine and UI code**, but the
> `#/editor` page is wired into navigation by a separate fix (SPARK, W-ED-MOUNT). Until that
> fix lands, the editor page is not reachable from the menu; the corresponding buttons
> (Transcribe, Export, annotations panel) become available right after it. The engine, export,
> transcription and annotations all work — only the navigation entry point is missing.

### Editor/export engine (editor-engine, E0–E5)
New crate `nexusvl-editor-engine` — a separate epic that does not touch the recorder core:

- **E0** — contract: `RenderDocument` schema v1 + resolver + ADRs (crate boundary,
  export-truth, artifact-contract).
- **E1** — headless export: `project.json + screen.mp4 + … → MP4` via ffmpeg; trim/cut
  segments; camera layout; background/padding; ASS annotation burn-in; atomic export (no
  partial files).
- **E2** — cursor+zoom without wgpu: `cursor.json` v1 loader, smoothing/resample, cursor
  sprite, click-pulse, zoom-follow/keyframes with deadzone; `cursor_overlay.rs` +
  `zoompan.rs`. Crop-aware cursor positions and `zoom.paddingPx` handled.
- **E3-A** — annotations/captions data path: annotations loader/layout, SRT/ASS import to the
  internal model, normalize/remap, subtitle burn-in, `captions.json`/`captions.srt`.
- **E5-core** — presets: preset catalog (**12**, incl. social **4:5**, vertical 9:16,
  square 1:1 and "ladder"/topcam/pip layouts), hardware-encoder probe (hw → sw fallback),
  export-job lifecycle (progress/cancel/retry), metadata + thumbnail, a C4 export report.
- **E5-layout/social** — layout and aspect presets (9:16 / 1:1 / 4:5, safe margins, C3
  `layoutTemplate` precedence) inside the export engine.
- **E4 (engine-side)** — preview parity on the engine side: `PreviewSession`, playback clock,
  frame cache/LRU, decode scheduler, degrade ladder, CPU scene compositor, wgpu presentation —
  the same `RenderDocument`/compositor as export.
- **Licenses:** the GPU path (wgpu 30 / glyphon 0.12 / pollster / bytemuck) is **declared
  `optional`** in the editor-engine `Cargo.toml`, but the feature is **off** → not in the
  release build (absent from `licenses/rust-crates.md` — correct). The subtree is audited
  permissive (no GPL-only); draft attribution is HTML-commented in `THIRD_PARTY_NOTICES.md`
  §2 and enabled when the feature ships (see `licenses/README.md`). **E3-B GPU is off by
  default**; annotation export uses the ASS path.

### In-place player with editing (player page)
New page **`#/player?asset=ID`** (open from a Library card → **Open in player**, or from the
editor) — playback and quick edits without switching to a separate editor. Every edit
creates a **new asset**; the original is untouched.

- **Playback:** play/pause, ‹5 s / 5 s›, seek slider, mute + volume (0 → mute), speed
  **0.5×–2×**, fullscreen, `MM:SS / MM:SS` timecode.
- **Trim in/out → new asset:** click the ruler = **In**, **Shift**-click = **Out**; the
  **Trim (new asset)** button with `precise` (frame-accurate, re-encode) and `mute`
  options. The original is not overwritten.
- **Replace audio** — swap the audio track with a file (mp3/m4a/wav/flac/ogg/…); a shorter
  file is padded with silence (`apad`).
- **Save audio only** — extract the sound to **`.m4a`** (AAC 256 kbps, no video) as a new
  asset.
- **Automatic silence removal:** auto-scan on open + **Re-scan** + a **pad** field (0–5 s,
  default 0.4; detect −35 dB / 0.5 s); the ruler shows pauses and **keep-ranges**; the
  **Remove silences ({n})** button cuts all pauses in one ffmpeg pass (`task_cut_ranges`).
- **Waveform + silence bands** in the trim timeline; **Remove audio track** and **Precise
  cut** checkboxes; **audio assets** get their own UI (full-width waveform + play, no video
  element); **keyboard shortcuts** (Space, ←/→, ↑/↓ volume, `[`/`]` speed).
- **Coming soon (WIP):** frame snapshot (**Snapshot**) and **A-B loop** — in development, not
  enabled in this build.
- Details in `docs/PLAYER-GUIDE.md` (+ `.en.md`).

### Annotations panel in the editor (annotations UI)
An **Annotations** panel (`AnnotationsPanel`) on the editor page: list the project's
annotations, add/edit (text, Start/End in seconds), save/delete
(`recorder_project_annotations_get/save`), canvas drawing of boxes/text over the preview with
playback sync. Layered over the E3-A annotations data path. *(Available on the editor page —
see the note about mounting `#/editor` above.)*

### Precision / multi-range cut (`cut_ranges`)
- `cut_ranges` — cut several ranges in one ffmpeg pass; the `task_cut_ranges` command
  (multi-range cut → a new asset). "No ranges to keep" / "Cut of {title}" strings are
  localized in 7 languages. **Now with UI** — the player's **Remove silences** button calls
  it over the keep-ranges.

### Auto silence-trim (backend + UI)
- Silence detection + keep-range computation (`core: silence detection + keep-range`), the
  **`library_silence_scan`** command **+ player UI** (scan → keep-ranges → **Remove
  silences** via `task_cut_ranges`). Previously "backend only" — now available in the UI.

### i18n
- UI strings extended: editor (13 keys ×5 locales), `cut_ranges` (×6 Rust-dictionary
  locales), TTS/transcribe strings. UI in 7 languages (en/ru/de/es/fr/ja/ko).

---

### Changed
- Recorder: default flip (Windows) — native capture is now the default path.
- Architecture: `nexusvl-editor-engine` — a separate crate (E0→E5 engine) with the
  RenderDocument contract, headless export, layout/social presets and preview parity.

---

### Known limitations
1. **Native capture backend is Windows-only.** macOS (ScreenCaptureKit) and Linux
   (xdg-desktop-portal) are designed but not shipped; `recorder_enabled` stays `false`
   there.
2. **Signing / auto-update** — if not wired before release (0.5.0-B/C), the build is
   unsigned and in-app auto-update is not live (needs a signed `latest.json`).
3. **Editor GPU (E3-B)** — the wgpu/glyphon path is **off by default**; annotation export
   uses the **ASS fallback** (works). Enabling GPU = a separate step (build size/licenses).
   **E4** — preview parity is implemented on the engine side; a live GPU preview widget in the
   window is the next phase. **E5-layout/social** (9:16/1:1/4:5) is in the engine.
4. **Vector annotations** (pen/arrows) are not supported on export — text/box only
   (ASS fallback); the editor annotations panel is basic.
5. **TTS** — the only synthesis entry point right now is the **Test** button (phrase
   preview).
6. **Silence-trim** and **multi-range cut** — ready on the backend **and in the UI** (the
   player's Remove silences button). Every edit writes a **new file** (temporary double
   disk usage).
7. **Player editing** — MVP-level over ffmpeg (no result preview before saving).
   Snapshot/A-B loop are WIP (not in this build).
8. **Editor page** (`#/editor`) — all functionality is implemented; the navigation entry point
   is added by a separate fix (W-ED-MOUNT); until then Transcribe/Export/annotations panel are
   not reachable from the menu.
