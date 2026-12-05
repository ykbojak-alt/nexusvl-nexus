# NexusVL Design

> NexusVL is a local-first media download and management tool for macOS, Windows, and Linux.
> This document describes architecture, major flows, and platform rules. Read with `HANDOFF.md`, `docs/design/README.md`, `docs/MOTION.md`, and `docs/I18N.md`.

## 1. Directory map

- `crates/nexusvl-core/` - pure Rust core, no Tauri dependency.
  - `queue.rs` - download queue/scheduler/state machine.
  - `engine/` - yt-dlp, aria2, hls, direct, media, douyin/webpage helpers.
  - `library/` - SQLite library, metadata, assets, categories.
  - `pipeline.rs`, `subtitle.rs`, `speech.rs` - post-processing/transcription.
  - `mcp.rs` - MCP server.
  - `i18n.rs` - localization.
  - `clipboard.rs`, `tools.rs`, `errors.rs`, `net.rs`, etc.
- `crates/nexusvl-cli/` - `nexusvl` binary (CLI, `mcp --stdio`, native host).
- `crates/nexusvl-mobile/` - UniFFI bindings for mobile apps.
- `crates/nexusvl-remote/` - LAN remote control (server/client, SPAKE2 pairing, TLS pinning).
- `apps/desktop/src-tauri/` - Tauri 2 desktop shell, commands, windows, login, updates.
- `apps/desktop/src/` - React UI.
- `extension/` - browser extension (MV3), content scripts, popup, native messaging host bridge.
- `docs/`, `scripts/`, `licenses/` - docs, build/release tooling, third-party notices.

## 2. Technology choices

- **Tauri 2 + Rust** for desktop shell: small bundle, native OS integration, Rust core reuse.
- **React + TypeScript** for UI; affectUI free components, Sonner, Hugeicons, Motion where needed.
- **SQLite** for library/metadata.
- **yt-dlp** for web video extraction/download; **ffmpeg/ffprobe** for media processing/probing; **aria2** for multi-connection/direct downloads; **deno** for yt-dlp JS challenge runtime where needed.
- **MCP stdio** for AI assistants. NexusVL exposes tools; AI clients call them locally.
- **Subprocess boundary** for GPL/third-party tools: NexusVL invokes them by CLI and parses output; no linking.

## 3. Processes and communication

- Desktop app runs UI (WebView) + Rust backend. UI calls Tauri `invoke` commands.
- Core download/processing work runs in Rust async tasks; state is persisted and emitted as events.
- CLI and desktop share core. `nexusvl mcp --stdio` runs MCP server over stdio.
- Browser extension communicates with local NexusVL through native messaging host (`nexusvl native-host` / bridge). Extension detects media, sends tasks, shows progress.
- Remote mobile control uses nexusvl-remote protocol (WebSocket/HTTP over TLS, cert pinning, SPAKE2 pairing).

## 4. Download

### 4.1 Flow

1. User pastes link / clicks extension button / AI calls MCP / CLI requests download.
2. NexusVL normalizes input (URL/direct/HLS/site page) and probes metadata/variants.
3. User/auto-select chooses quality/format/subtitles/audio options.
4. Engine selects strategy:
   - yt-dlp for supported sites/web extraction.
   - HLS/m3u8 engine for streams.
   - aria2/direct for direct file URLs.
   - Douyin special handling may use hidden webview/page reader where needed.
5. Progress/events streamed to UI; files written to temp/output paths.
6. Post-processing: merge/remux, subtitles, metadata, thumbnail.
7. Verify/import into library; mark done/failed with structured error.

### 4.2 Error codes (`errors.rs`)

Errors are structured and user-actionable. UI should branch on `code/reason/brief`, not displayed text.
Typical categories:
- needs sign-in / needs verification / CAPTCHA
- geo restriction / unavailable / removed
- DRM protected / unsupported
- network blocked / timeout / DNS / TLS
- disk full / permission / path invalid
- tool missing / tool failed / parse failed
- live stream state (not started/ended) / recording errors

Each error includes what happened and next step where possible. AI-facing `next` guidance is English-only.

### 4.3 Bundled tools and updates

- Bundled sidecars: yt-dlp, ffmpeg, ffprobe, aria2, deno (platform-specific packaging).
- Versions and licenses recorded in `THIRD_PARTY_NOTICES.md` and `licenses/`.
- yt-dlp auto-update: check official releases, verify official signature and SHA256 before replacing. Updated copy stored in data dir, not overwriting bundled original.
- App update is separate (Tauri updater).

### 4.4 Proxy (`net.rs`)

- Respects user proxy settings/system proxy as configured.
- Proxy applies to network requests and tool invocations where supported.
- Errors distinguish proxy connection/auth failures from target site failures.

### 4.5 Pre-import verification and sample clip

- Before importing, verify output integrity/expected media properties.
- For risky/partial cases, allow sample/preview checks where appropriate.
- Avoid importing corrupt partial files as completed library items.

### 4.6 Live streams

- Live links are detected as live/radio stream; default action is not normal "download completed" but record-from-now.
- Recording can be stopped and saved; cancel discards recorded data after confirmation.
- If app exits mid-recording, next startup attempts to finalize/salvage recorded part and notifies user.
- AI-initiated live recording has bounded default max duration (configurable by explicit arg, capped).
- CLI supports `--record-live [--max-minutes N]`; Ctrl-C once stops and saves, twice exits.

### 4.7 Process tree termination, cancel, partial output

- Cancel/stop must terminate tool process trees, not only parent process.
- Windows/Linux/macOS process-group handling is platform-specific; ensure ffmpeg/yt-dlp/aria2 children do not leak.
- Partial outputs are either cleaned up, or preserved explicitly as recoverable recording fragments with clear location/retention.

### 4.8 Douyin and hidden webview reader

- Some Douyin cases require reading in a hidden/controlled web context (`douyin.rs`, `webpage.rs`, desktop `page_reader.rs`).
- Use least invasive approach; keep sign-in/session behavior consistent with NexusVL policies.
- Failures should map to clear error codes (login required, verification, unsupported, parse changed).

## 5. Sign-in and verification

- NexusVL does not directly read browser passwords/cookies from user browser profiles by default.
- Built-in sign-in window allows user to sign in to sites; cookies/session stored in NexusVL data dir and used for downloads.
- Per-site and all-site sign-in clearing available in Settings.

### 5.1 Sign-in window (`apps/desktop/src-tauri/src/login.rs`)

- Separate system window with NexusVL toolbar (lock/host/message + Cancel/Done).
- Middle content is actual site login page in webview.
- Bottom note explains scope/privacy.
- Toolbar is not glass (site is another native webview surface).
- Capture/usage of sign-in state is limited to download needs; no exposure to AI tool callers.

## 6. Library, subtitles, send to AI

- Library stores downloaded/imported items, metadata, tags, categories, transcripts/subtitles references.
- Search covers title, tags, subtitle/transcript text.
- Tools: convert, trim, combine, subtitle generate/burn-in, audio track change, show in file manager.
- Speech-to-text uses local faster-whisper; audio not uploaded.
- Send to AI packages transcript + key frames to clipboard for paste into AI chat.

### 6.1 Categories and "Organize with AI" (`categorize.rs`, `llm.rs`)

- User can configure own model provider/key (DeepSeek, OpenAI, local Ollama, etc.).
- Organization sends minimal metadata: title, description, source; may attach cover/subtitle start when content unclear (limited length).
- Generated categories can be renamed/merged; new downloads can be auto-filed.
- AI results are suggestions/actions with user-visible records; no silent destructive reorganization.

### 6.2 Text-to-speech via Fish Audio (`tts.rs`)

- Provider selectable in **Settings → Text-to-speech**: `""` = off, `"fish"` = Fish Audio API. Voice: local faster-whisper for speech-to-text is separate (above); text-to-speech is opt-in via a cloud provider using your own key.
- Settings fields (`config.rs`): `ttsProvider` (`""`/`"fish"`), `ttsVoice` (optional Fish Audio `reference_id`), `ttsApiKey`, `ttsKeyHint`.
- The API key lives in **`secrets.json`** (owner-only, 600) next to `settings.json`, never in `settings.json`; an older version that wrote it into `settings.json` is migrated on open. The UI only ever sees `ttsKeyHint` (a `…last4` tail); `ttsApiKey` is `#[serde(skip_serializing)]` and `ttsKeyHint` is `#[serde(skip_deserializing)]`.
- Synthesis (`tts.rs`): `POST https://api.fish.audio/v1/tts`, Bearer key, JSON `{ text, format: "mp3", mp3_bitrate: 128, normalize: true }`, plus `reference_id` when a voice is set; 120 s timeout. Returns encoded audio bytes (`audio/mpeg`); the key is never logged and errors are user-facing (HTTP status + short reason).
- `tts_test` command (`category_cmds.rs`): the **Test** button synthesizes a short sample and returns it base64-encoded so the UI can play it; it errors if no provider is selected. In 0.5.0 the only synthesis entry point is this Test button (playback preview); other read-aloud flows are future work.

## 7. AI assistant (MCP)

- MCP server exposes tools for download, probe, convert, subtitles, trim, combine, library search/organize, presets, send-to-AI, etc.
- User can disable AI access globally or per tool. Advanced mode gates dangerous/custom args (yt-dlp/aria2/ffmpeg raw args).
- AI callers do not get raw sign-in cookies; downloads use NexusVL's own sign-in state as normal.
- Tool calls are logged in "What AI did recently".
- Claude Desktop/Cursor one-click config writes are shown to user before applying. Claude Code gets CLI command. Other MCP clients get stdio command.

## 8. Browser extension (`extension/`)

- MV3 extension detects media on supported sites, injects download UI, shows progress, and communicates with local NexusVL native host.
- Supported experiences include video/audio/image detection, quality menu, subtitle download where available, toolbar panel listing page media.
- Native buttons are placed into site action bars where feasible (YouTube, X, Xiaohongshu, Bilibili, TikTok, Douyin, Instagram, Facebook), with per-post mapping in feeds.
- Extension web widgets run in Shadow DOM, pure CSS motion, no React injected into pages.
- Native host registration/bridge is platform-specific; desktop app manages host manifest/install.
- Privacy: extension only communicates with local NexusVL when enabled/connected; no remote telemetry required for core function.

## 9. Desktop UI (`apps/desktop/src/`)

- UI follows `docs/design/README.md` (light glass, neutral near-white, single accent, no serif, real images, original logo).
- Motion follows `docs/MOTION.md`.
- Main areas: Downloads, Library, AI assistant, Browser extension, Settings, Onboarding.
- Components use affectUI free components where possible; custom parts in `parts/`.
- Clipboard hint asks before downloading copied links when NexusVL is opened shortly after copy.
- Details pane, menus/dialogs/toasts follow motion/frequency rules.
- Windows/Linux custom window chrome handled in Tauri shell; macOS uses native conventions where appropriate.

### 9.1 Clipboard hint (`crates/nexusvl-core/src/clipboard.rs`, `apps/desktop/src-tauri/src/clip_ask.rs`)

- Detects copied URL candidates; prompt appears in NexusVL UI, not OS popup at copy time.
- "Copied within 1 minute + open NexusVL" triggers prompt once.
- User can dismiss/ignore; no repeated nagging for same link.

## 10. Motion

- See `docs/MOTION.md`. Default CSS, Motion only when needed. Respect reduced motion and reduced transparency.
- Animate transform/opacity; avoid animating backdrop-filter. No infinite decorative loops in persistent UI.

## 11. Testing and debugging

- Dev desktop must use separate Tauri identifier and test `CAPTAE_HOME`; set `autoUpdate: false` in test data.
- Do not touch system clipboard during tests unless explicitly intended; use `CAPTAE_TEST_NO_CLIPBOARD=1` for send-to-AI tests.
- After UI changes: `npx tsc --noEmit -p .` and demo build.
- After extension popup changes: `npm run build:popup`.
- After extension site module/subtitle code changes: `node --test scripts/test-extension.mjs` and `node --check` on JS files.
- After user-facing text changes: `python3 scripts/i18n.py check`; before release `--strict`.
- Rust/platform checks: Windows target cargo check, Ubuntu 22.04 Docker cargo test; real VM for window/installer/native host.

## 12. Packaging

- macOS: `scripts/build-release.sh`, app bundle, notarization/signing as release flow.
- Windows: `scripts/build-release-windows.ps1`, NSIS/MSI as configured.
- Linux: `scripts/build-release-linux.sh` on Ubuntu 22.04, .deb and AppImage.
- `scripts/check-bundle.sh` verifies bundled contents.
- `scripts/gen-licenses.py` regenerates license inventories when dependencies change.
- Keep local paths out of release artifacts.

## 13. i18n

- English source strings in code; `ru` and `en` dictionaries. No Chinese locale/product strings.
- UI: `t()/tx()/N_()/tAny()`; Rust: `tr!()/tr_key!/i18n::dynamic`; extension JS: `tr()/N_()/tAny()`.
- Follow `docs/I18N.md` rules: literal keys, placeholders `{name}`, plural `n`, no sentence concatenation, protocol values fixed, stored values translated on display.
- English-only surfaces: installer text, AI-facing MCP instructions/tool descriptions/error `next`, `skills/nexusvl/SKILL.md`, packaging shortDescription.

## 14. Windows and Linux

### 14.1 Paths
- Use platform-appropriate data/config/cache dirs; respect `CAPTAE_HOME` override for tests/dev isolation.

### 14.2 Processes
- Process tree kill must cover children on Windows/Linux; handle Ctrl-C/cancel gracefully.

### 14.3 Native host
- Native messaging manifests/registration differ per browser/platform; install/update/remove carefully.

### 14.4 Network and updates
- Proxy/cert/TLS behavior must work across platforms; update endpoints/platform artifacts separated.

### 14.5 Sign-in window
- Webview behavior differs by platform; validate cookie/storage isolation and window controls.

### 14.6 Desktop shell/UI
- Custom titlebar/buttons on Windows/Linux; accessibility and keyboard behavior must remain correct.

### 14.7 Packaging
- Platform-specific bundling of sidecars, licenses, icons, manifests.

### 14.8 Testing
- Real Windows/Linux VM required for installer, updater, native host, window chrome, file manager integration.

## 15. App updates (`apps/desktop/src-tauri/src/app_update.rs`)

### 15.1 Approach
- Tauri updater with signed update artifacts. Signing private key kept only on maintainer machine, never in CI.
- Update metadata/artifacts published per release; app checks configured endpoint.

### 15.2 When to check/download/install
- Check periodically and/or on startup per settings. Respect `autoUpdate` setting; test builds disable auto-update.
- Download in background when allowed; install on restart/user confirmation as designed.
- Never let test builds use production update URL.

### 15.3 UI
- Settings show update status; user gets clear install/restart action.

### 15.4 Extension/native host follow-up
- App updates may require native host/manifest refresh; handle compatibly.

### 15.5 yt-dlp update
- yt-dlp updates independently via official signed/SHA256-verified releases.

### 15.6 Release
- Build, sign, notarize/sign platform artifacts, publish checksums/metadata, verify updater endpoints.

### 15.7 Testing
- Test against local update server; verify signature, rollback/safe failure, no data loss, `CAPTAE_HOME` isolation.

## 16. Native screen recorder (`crates/nexusvl-recorder`)

The recorder is a native, in-process capture backend on Windows: WGC video
(`windows-capture`) + cpal system-audio/mic, FFmpeg `libx264 veryfast` (HW-encode
probe nvenc→hevc→qsv→amf as opt-in), A/V sync on a shared capture `epoch`, cursor
track, area picker, camera track (webview `getUserMedia` PiP in the MVP), and
ASS-overlay annotation burn-in.

- **W-070.12 product direction:** native recorder is the only supported capture
  source. The Capptivo sidecar is removed from product packaging/docs. Legacy
  sidecar JSON-lines fallback code remains in `recorder_cmds` only for
  compatibility when no native backend is available; it is not the supported
  capture path.
- **Feature gate:** `native-recorder` is a **default feature** of `nexusvl-desktop`
  (the crate gate `wgc-capture`/`hw-encode` is `cfg(windows)`-only; a no-op on
  macOS/Linux where `recorder_native::backend()` returns `None`).
- **Config (legacy fields):** `recorder_enabled` defaults to **`true` on Windows**
  (`cfg!(windows)`), macOS/Linux stay `false` until native backends land.
  `recorderEnabled` / `recorderBin` / `recorderImportDir` remain in config/types for
  compatibility but are legacy recorder settings (do not document as Capptivo
  sidecar setup). Prefer native recorder status/commands and import flows.
- **Platforms:** Windows (WGC) implemented. macOS (ScreenCaptureKit/scap) and Linux
  (xdg-desktop-portal + PipeWire) designed, **not shipped**.
- **Limitations & testing:** see `docs/RECORDER-LIMITATIONS.md`; WGC needs an
  interactive desktop session, so the real test is manual on Windows (not CI).

### 16.1 Recorder/editor project flows (W-070.9+)

- **`editor_project_from_asset(asset_id)`** - Library -> Editor. Loads a video/audio
  asset, probes it, wraps the source file into a recorder project via
  `ProjectStore::wrap_file` (hardlink/copy into `projects/<id>/screen.mp4`), writes
  `project.json`/`meta.json`, sets source metadata (`kind=library`,
  `source_id=asset:<id>`, title/duration/size). Returns `{ projectId, assetId }`.
- **`recorder_import_file()`** - generic "Import recording..." file picker on the
  Record page. Accepts video files, imports into library and remembers a recording
  row. Not Capptivo-specific and intentionally **not** gated by
  `recorder_enabled`.
- **`recorder_preview_frame()`** - live native-recording preview snapshot.
  Returns `null` when idle/no frame, else `{ width, height, timestampMs, bgra }`
  where `bgra` is base64-encoded BGRA bytes for UI canvas/image rendering.
- **`recorder_project_detach_audio(project_id, clip_id)`** - implemented command.
  Contract: resolves clip from project `layers.json`, rejects audio clips / missing
  media / unsafe project path / clips with no duration / sources without audio,
  extracts audio with ffmpeg to `media/<stem>-audio.m4a` (deduped name), then
  appends an audio clip into `layers.json` (same timeline span, speed, src in/out;
  gain/mute defaults) and saves atomically. Returns
  `{ ok, projectId, clipId, audioFile, layerId, ... }`.
- **`recorder_probe_media(path)`** (W-070.18, additive): probes an existing local
  media file (no picker) for OS drag-drop timeline import. Returns
  `{ path, kind, durationMs, width, height }`; rejects missing files.

### 16.2 Editor preview bridge and ergonomics (W-070.18)

- **Preview bridge (single playhead source):** when an engine preview session is open,
  timeline playhead mirrors engine `posMs` on ~60ms sync; seek routes through
  `editor_preview_scrub` (not `video.currentTime`). While the engine session is live,
  the raw `<video>` path does not drive playhead. During play, `PreviewPanel` polls
  `editor_preview_state` (~100ms).
- **Transport:** global editor keys Space play/pause, Left/Right frame step, J/K/L
  shuttle (L 1x/2x/4x, K pause, J backward frame step; preview clock clamps rate to
  `>=0.1`, so J is step-back, not true reverse playback). PreviewPanel no longer owns
  a conflicting keydown handler.
- **Timeline ergonomics:** ruler timecode `HH:MM:SS:FF` (project/meta fps), auto-scroll
  follows playhead during playback when zoomed in, clip context menu (Split/Duplicate/
  Detach audio/Nudge/Relink/Delete), `Ctrl+D` duplicate, `Alt+Left/Right` nudge
  (±100ms, Shift ±1s, clamped >=0), track reorder by lane-label drag, OS file drag-drop
  (native) probes via `recorder_probe_media` and imports clip, `?` opens cheatsheet.
- **F-2 guard:** Library "Open in editor" and empty-editor Library picker are gated to
  `video|audio` (backend `editor_project_from_asset` rejects images).
- **Preview snapshot (6d4cb4b):** `editor_preview_snapshot` (bitmap-backed sessions only)
  downscales RGBA to `SNAP_MAX_W=640` (box filter), caches by surface presents count,
  and returns `{unchanged:true}` when paused/no new present; first call always sends.
  Native/GPU surfaces return explicit error (no black-frame fallback).

### 16.3 Recorder/editor additions (W-070.19-W-070.26, shipped code)

- **Global record hotkey (W-070.19):** `Settings.recorderHotkey` accelerator string (`""` = off),
  registered via `tauri-plugin-global-shortcut` (`hotkey.rs`); toggles recording through the same
  start/stop paths as Record page. Record page has hotkey capture row; `nexusvl://recorder-hotkey`
  event refreshes/notifies on background toggles. Default hotkey-start spec mirrors default capture.
- **Replay buffer (W-070.19):** shadow segmented ffmpeg encoder writes rolling fMP4 segments in
  per-recording work dir; main encode path unchanged (replay failure disables buffer only).
  `recorder_replay_save { includeAudio }` concats kept segments and optionally muxes aligned PCM
  sidecars, then wraps/imports as a normal project (`{ projectId, dir, assetId, importError, durationMs }`).
  Config: `replayBufferSeconds` 0-3600 (0 off), injected at start; `recorder_status.replayAvailable`.
  Record page Save replay UI + replay-buffer setting landed (W-070.19b). Runtime E2E verification on
  live WGC session remains manual.
- **Timeline multi-select/minimap (W-070.19):** marquee selection, Shift extend/toggle, Ctrl+A,
  Delete selected (single undo step), Shift+Delete ripple-delete path; minimap when zoomed.
- **Scene-cut markers (W-070.20):** `recorder_project_scene_markers` runs ffmpeg scene-detect
  (`select=gt(scene,T),showinfo`, 300s cap) in blocking worker, appends deduped `Scene N` markers
  (500ms dedup, idempotent) to `layers.json`; Editor "Detect scenes" persists dirty layers first,
  invokes command, reloads markers. Markers export as MP4/MOV chapters.
- **Silence detect/cut (W-070.20/20b):** `recorder_project_silences` (ffmpeg silencedetect, cached
  `silences.json`) and `recorder_project_cut_silences` (merge/cut ranges, rewrite segments, ripple
  clip timing across layers) landed with UI; cut is metadata/non-destructive (segments + remapped clips).
- **Sync-command sweep (W-070.21):** heavy commands moved off main thread via `async + spawn_blocking`
  (`recorder_sources`, `recorder_request_microphone_permission`, `recorder_list`, `categorize_estimate`;
  plus W-070.21 sweep for heavy sync commands). Cheap commands remain sync by audit.
- **Editing ergonomics (W-070.21-26):** vim-style hjkl shuttle + frame step/pause/shuttle semantics;
  ripple trim/move; Alt+edge rate stretch; reverse shuttle (negative preview rate, L returns to +1x);
  marker drag/ruler double-click/row menu; roll edit (Ctrl+drag shared cut, CODEX F-16/17/18 fixes);
  export current frame as PNG (`editor_export_frame` / UI); chapter navigation + Home/End seek.

### 16.4 Linux recorder backend (PLANNED / partial in-flight, not shipped)

- **Status:** not shipped. No Linux native recorder backend is claimed production-ready.
- **Spike:** `D:\research\nexusvl-linux-backend.md` (W-070.22, DEVIN) defines ashpd+GStreamer/PipeWire
  direction (`pipewiresrc -> videorate -> appsink` BGRA frames into existing `NativePipeline`; pulsesrc
  48kHz stereo f32 audio), MVP ~500-700 LOC, split W-L1..W-L4.
- **Landed code (in-progress):** W-L1 portal capture backend video (`c931f7d`) and W-L2 pulsesrc audio
  lanes (`1334c5b`) are present on master; W-L3 camera/polish and W-L4 GPU/DMABuf are not landed.
- **Gates before claiming support:** Linux desktop-session/manual runtime verification, Docker/CI compile
  evidence recorded, packaging/runtime deps (gstreamer/pipewire/portal) decided/documented, and parity
  limits documented in `docs/RECORDER-LIMITATIONS.md`/DESIGN.
- **Do not claim:** Linux capture shipped, Windows parity, or Docker/manual verification complete.

## 17. Local video generation (W-071, ComfyUI episode runner)

- **Current path:** local ComfyUI episode runner (replaces removed WanGP bridge).
  Core client lives in `nexusvl-core::comfyui` (async ComfyUI HTTP/WS client:
  `system_stats/queue/upload-image/prompt/ws/history/view/interrupt`), with a
  Runner/VI workflow port (MiniMax H3 FL2V + Veda + turbo-LoRA switches), `.md`
  prompt assembly, sequential queue-gated submits, and retry handling.
- **Tauri contract:** `comfyui_status/scan/start/cancel` commands + `nexusvl://comfy`
  run/clip events. Base URL comes from `settings.comfyuiUrl` (empty -> `http://127.0.0.1:8188`).
- **Privacy/runtime:** no cloud generation path; ComfyUI server is user-run local
  software (default localhost). No ComfyUI code/models are bundled.
- **Migration note:** WanGP (`wangp_generate`, `engine/wan.rs`, WanGP settings/commands/UI)
  removed in W-071; old settings remain loadable via `serde(default)`.
