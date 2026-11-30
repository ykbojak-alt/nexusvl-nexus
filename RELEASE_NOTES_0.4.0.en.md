## What's new in 0.4.0

### Screen recording (Capptivo sidecar) — M1–M4
- **Screen recording via Capptivo**: integration of the external Capptivo recorder (v1.0.4, MIT) as a sidecar app: "Open Capptivo" → record → "Import recording" adds the file to the Library.
  - `recorder_launch` / `recorder_start` / `recorder_stop` — JSON-lines sidecar protocol (ready for CLI recorders), `recorder_pick` / `recorder_import` — file import.
  - **Settings → Screen recording**: `recorderEnabled` toggle, Capptivo binary path, auto-import folder, Capptivo network-activity disclosure.
  - **Feature flag**: `recorder_enabled` (default **false**) — hidden until explicitly enabled.

- **Annotations editor**: text and rectangles over recordings.
  - Stored as `<name>.annotations.json` next to the video; JSON export/import; shortcuts **Ctrl/Cmd+Shift+R** (record), **Delete** (remove annotation).
  - **Export video with annotations** — ffmpeg `drawtext`/`drawbox`, result lands in Library as "(annotated)".

- **Whisper subtitles (M3)**: transcription of recordings via the built-in faster-whisper pipeline.
  - `.srt` + `.vtt` next to the video, `assets.transcript` → full-text search.
  - `recorder_export_subtitled` — burns subtitles into MP4. Graceful degradation when whisper is not configured.

- **Recordings library (M4)**: screen recordings appear in Library → **Recordings** filter (`#/library?kind=recording` deep-link), previews/metadata, `recorder_import_scan` — auto-import of new files from the configured folder on launch and on demand.

### Architecture
- New crate `crates/nexusvl-recorder` (sidecar protocol, mock backend for `?mock&rec`).
- `nexusvl-core`: `recorder.rs`, `screen_recordings` table in SQLite, `burn_filters()` in ffmpeg.
- 12+ Tauri `recorder_*` commands, `Record.tsx` page, Sidebar entry behind the flag.
- i18n: recorder strings localized — Rust strings in all 7 languages (en/ru/de/es/fr/ja/ko), UI strings in en/ru (other locales fall back to English).

### Licenses
- Capptivo (MIT) added to `THIRD_PARTY_NOTICES.md` — user-installed, not bundled.

---

### Changed
- `config.rs`: `recorder_enabled`, `recorder_bin`, `recorder_import_dir`.
- `library.rs`: `screen_recordings` + `library_query kind=recording`, `Asset.isRecording`.
- CI: 6 failures fixed (i18n plural lookup for En, Windows-only tests, e2e fixtures) — CI is green.

---

### Known limitations
1. **Capptivo is a GUI sidecar**: recording happens inside Capptivo; the JSON-lines protocol awaits a CLI recorder. Auto-import is folder-based (`recorder_import_dir`), not live-watch.
2. **Privacy**: Capptivo is an independent app with its own network activity (updater/fonts/whisper model); NexusVL does not proxy it and discloses this in settings. Fork-level hardening is post-0.4.0.
3. **drawtext requires fontconfig/fonts** in ffmpeg — on exotic builds burn may fail (error surfaces in Downloads).
4. **Annotations are per-file JSON**, no DB index/search.
5. **Feature flag is off by default** — enable in Settings → Screen recording.
6. **Vector annotations** (pen/arrows) are not supported — text/box only.
