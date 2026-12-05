# NexusVL Handoff

> Status: NexusVL, a fork of Captae 0.3.0 (AGPL-3.0-or-later).
> This handoff records project state, decisions, and working rules. Read together with `docs/DESIGN.md`, `docs/design/README.md`, `docs/MOTION.md`, and `docs/I18N.md`.

## Current state

- NexusVL is a local media download/management desktop app (Tauri 2 + Rust core + React UI) with CLI, MCP server, browser extension, and mobile/remote crates.
- Core capabilities: download via yt-dlp/aria2/HLS/direct, library (SQLite), convert/trim/subtitles/speech-to-text, browser extension integration, AI assistant/MCP tools.
- Generate page (W28): local video generation via WanGP bridge — `wangp_generate` tool/MCP command, prompt + model + resolution + duration + steps parameters.
- Dark theme (W27): light/dark system via `data-theme="light"/"dark"` on `<html>`, theme switcher in Settings.
- Fork identity: `NexusVL`/`nexusvl`, Tauri id `app.nexusvl.desktop`, data dirs and native host IDs renamed from Captae.
- Localization model: **English source strings + `ru` and `en` dictionaries only**. Chinese locales are removed from product scope; docs/UI should not contain CJK.
- CJK cleanup: removed from 30 desktop UI files (729 lines); only en/ru product locales remain.
- Screenshots recaptured 2026-11-30 (dark theme, settled motion): `downloads.png`, `generate.png`, `library.jpg`, `settings.png`, `agent.png`, `extension.png`, `popup.png`, `empty.png`, `onboarding.jpg`.

## Recent rounds (historical summary)

### Third round (2026-11-23 - 11-24)
- UI v2 light-glass redesign, motion spec alignment, affectUI/Sonner/Hugeicons integration.
- Download flow improvements, clipboard hint, onboarding, settings/AI assistant/extension pages.
- Extension toolbar panel and web widgets aligned with design/motion rules.

### i18n (2026-11-24 evening)
- i18n infrastructure added (`t()/tr!()/tr()`), locale dictionaries, checks/export/import scripts.
- Product model later changed to English source + ru/en only; remove Chinese locales/docs strings.

### Windows / Linux (2026-11-24 - 11-25)
- Cross-platform packaging/build scripts and platform-specific fixes.
- Windows/Linux checks: Rust compile checks, Ubuntu Docker tests, real VM/manual checks for window/installer/extension host.

### Save webpage, site replay, AI rebuild (2026-11-28, branch `page-capture`)
- Save webpage as self-contained .html into library.
- Site replay records requests and replays locally.
- Optional AI rebuild with magpie into editable HTML/CSS project (when installed).

### Native download buttons, post mapping, subtitles (2026-11-28, branch `native-buttons`)
- Site-native download buttons in action bars/feeds for supported sites.
- Post-to-video mapping and subtitle download improvements.

### Native download button pre-release fixes (2026-11-28, branch `fix-native-buttons`)
- Stability/UX fixes before release.

### Library categories (2026-11-28, branch `library-categories`)
- AI-assisted categorization/organization, category rename/merge, auto-file new downloads.

### W27 — Cleanup and theme (2026-11-30)
- Dark theme: light/dark/system via `data-theme` on `<html>`, theme switcher in Settings.
- CJK removal: Chinese comments cleaned from 30 files (729 lines, 445 in 17 desktop UI files).
- i18n: UI complete en/ru (1520/1520); Rust (814/814) and extension (339/339) also complete for de/es/fr/ja/ko.

### W28 - Generation (2026-11-30)
- Generate tab in the UI for local WanGP video generation via MCP.
- `wangp_generate` command: direct HTTP-MCP `tools/call wangp_generate` without prior `initialize`.
- t2v 1.3B recommended path via streamable-HTTP on port 7870; stdio transport hangs on 8 GB VRAM.
- Platform cleanup: Bilibili/Douyin/TikTok/Facebook/Xiaohongshu removed from site-recognition modules (direct links still work through yt-dlp).

### W-071 - ComfyUI episode runner (replaces WanGP)
- WanGP bridge removed (`wangp_generate` agent/MCP path, `engine/wan.rs`, WanGP settings/commands/UI refs). Old settings remain loadable (`serde(default)`).
- ComfyUI runner added in `nexusvl-core::comfyui`: async ComfyUI client (`system_stats/queue/upload-image/prompt/ws/history/view/interrupt`), Runner/VI workflow port (MiniMax H3 FL2V + Veda + turbo-LoRA switches), `.md` prompt assembly, sequential queue-gated submits, retry handling.
- Tauri contract: `comfyui_status/scan/start/cancel` + `nexusvl://comfy` run/clip events; base URL from `settings.comfyuiUrl` (empty -> `http://127.0.0.1:8188`).
- THIRD_PARTY_NOTICES updated with ComfyUI note (no ComfyUI code/models bundled; user-run local server).

#### W-071 night test (operator checklist, no rebuild)
- Source checklist: `D:\nexus\reports\CODEX-w071-testplan.md` (CODEX, verified against 1x01 dataset). Dataset: `F:\CONTENT\DAvinci\Vi\1x01` (119 frame PNGs `001..119`, 118 pairs, `H3_prompts_1x01.md`, `VIDEO_NEW/` with existing clips/_meta).
- **Prereq/order:** ComfyUI running at `http://127.0.0.1:8188` is recommended, but **not required before app start** (client polls; status returns `ok:false` with error when unreachable). Start ComfyUI: `cd D:\ComfyUI_windows_portable` then `python_embeded\python.exe -s ComfyUI\main.py --windows-standalone-build --enable-manager`.
- **Settings:** `Settings -> ComfyUI server` = `http://127.0.0.1:8188` (empty = same default).
- **Steps:** (1) `comfyui_status` -> expect `ok:true`, url/version/queue/gpu_info. (2) `comfyui_scan` episodeDir=`F:\CONTENT\DAvinci\Vi\1x01` -> expect frames 119, pairs 118, promptsFile `H3_prompts_1x01.md`, outDir `...\VIDEO_NEW`, done 5 / todo 113 on that dataset (after clip-name fix), all pairs `hasPrompt:true`. (3) `comfyui_start` variants=1, clipSeconds=5, turbo=true, aspect `9:16` -> expect `run_id`; second start while active should error. (4) Watch `nexusvl://comfy` events: run running, clip queued/uploading/running/done, optional progress only when WS connected. (5) Verify new `VIDEO_NEW\NNN-NNN_v1.mp4` (>100 KB) + `_meta\NNN-NNN_v1.json` (first/last/variant/seed/seconds/prompt_file). (6) Re-scan: done increases, todo decreases.
- **Stop/cancel:** Cancel in UI (`comfyui_cancel`) sets flag, interrupts queue, emits cancelled run event; existing mp4/_meta are kept.
- **State/resume:** (superseded by W-072) live run progress was in-memory before W-072; W-072 persists last-run state to `<out_dir>/_run/last-run.json` (`comfyui_last_run` / UI banner after restart, F-N9). Generated mp4/_meta still persist on disk and resume skips already-done clips.
- **Watch for:** launch.log (`comfyui ... failed/poll failed/ws unavailable/meta write failed`), ComfyUI console for `ptxas 0xC0000142` / OOM; non-5s clip length may trigger Triton kernel rebuild risk.

### W-072 - ComfyUI run persistence + operator checklist

- **Last-run contract:** runner persists `<out_dir>/_run/last-run.json` (atomic write) with `{ run_id, started_at, updated_at, status, done, total, failed, errors }`. `started_at`/`updated_at` are **epoch milliseconds UTC numbers** (not ISO strings); frontend reads them as numbers (`shortAgo`).
  - `status`: run lifecycle (`running` / `done` / `cancelled` / `error` / `crashed` as reported by runner).
  - Written at run start and on each run-state update (progress/completion/failure/cancel); `updated_at` advances on writes. `failed` counts clips that ended in error; `errors` keeps recent unique error strings.
  - Tauri command: `comfyui_last_run(out_dir)` -> `{ ok, run | null }` (reads persisted record; `run=null` when none).
- **Run events (`nexusvl://comfy`, `type:"run"`):** carry `run_id/status/done/total` plus additive fields `note?`, `failed?`, `errors?`.
  - `note`: transient operator hint (e.g. waiting for ComfyUI queue to drain / queue wait timeout context); not fatal by itself.
  - `failed`/`errors`: accumulated clip-failure count and recent unique messages for the active run. Consumed by Generate UI (SPARK) for progress/banner/error display; older consumers may ignore additive fields.
- **Seed contract (F-N10):** `_meta/<pair>_v<k>.json` is written **before submit** and stores the selected `seed` (plus first/last/variant/seconds/prompt_file). If an mp4 exists but its `_meta` is missing, the seed is **unknown** (do not guess). Resume skips clips whose output mp4 is already present/ready (>100 KB, matching `NNN-NNN_vK.mp4` name); existing mp4/_meta are not overwritten by resume.

#### Night-run operator checklist (W-072, no rebuild)
- **Pre-flight:** run `scripts/comfy-preflight.ps1` (checks ComfyUI reachability/disk/basic readiness). ComfyUI at `http://127.0.0.1:8188` is recommended but not required before app start (client polls; status returns `ok:false` when unreachable).
- **Scan:** `comfyui_scan` episodeDir=`F:\CONTENT\DAvinci\Vi\1x01` -> expect 119 frames / 118 pairs / promptsFile `H3_prompts_1x01.md` / outDir `...\VIDEO_NEW` / **done 5 / todo 113** (reference dataset).
- **Start:** `comfyui_start` with `variants=1`, `clipSeconds=5`, `turbo=true`, `aspect="9:16"` (seedMax default unless needed). Confirm run_id returned; second active start errors.
- **Observe:** `nexusvl://comfy` run+clip events (queued/uploading/running/retrying/done/error, optional progress when WS connected); note/failed/errors may appear on run events.
- **After app restart:** last-run banner reads `comfyui_last_run(out_dir)` / `_run/last-run.json` and shows status + done/total/failed/errors.
- **Verify outputs:** new `VIDEO_NEW\NNN-NNN_vK.mp4` (>100 KB) + matching `_meta\NNN-NNN_vK.json` (seed present because meta is written before submit). Re-scan: done increases, todo decreases.
- **Green run criteria:** scan/start succeed, clips advance to done, mp4+_meta pairs appear, final run status done with expected done/total and no unexplained failures.
- **Failure signs / actions:** ComfyUI unreachable (status ok:false) -> start/fix ComfyUI; queue wait note persists -> inspect ComfyUI queue (`waitMaxSeconds` bounds wait); `ptxas 0xC0000142` or OOM in ComfyUI console/logs -> reduce load/clip settings and retry; disk full/write errors -> free disk, then resume (ready mp4/_meta preserved).

## Directory map

- `crates/nexusvl-core/` - core logic (no Tauri): queue, engine, library, pipeline, subtitles, speech, MCP, i18n.
- `crates/nexusvl-cli/` - `nexusvl` binary: CLI, `mcp --stdio`, native host.
- `crates/nexusvl-mobile/` - mobile UniFFI core.
- `crates/nexusvl-remote/` - LAN remote (axum+rustls, SPAKE2, Bonjour).
- `apps/desktop/` - React UI (`src/`) and Tauri shell (`src-tauri/`).
- `extension/` - browser extension (MV3), content scripts, popup, native host bridge.
- `docs/` - design, motion, i18n, licensing, platform notes.
- `scripts/` - build/release/license/i18n scripts.

## Build and run

- Desktop dev: build with separate identifier and test `CAPTAE_HOME`; do not attach to production NexusVL data.
- UI checks: `npx tsc --noEmit -p .`, demo build as needed.
- Extension popup: `npm run build:popup` in `apps/desktop` after popup changes; commit `extension/popup/`.
- Rust checks: cargo check/test as appropriate; Windows target check and Ubuntu Docker tests per AGENTS rules.
- i18n: `python3 scripts/i18n.py check` after user-facing text changes; `--strict` before release.

## Packaging

- macOS: `scripts/build-release.sh` (signing/notarization requirements apply for release).
- Windows: `scripts/build-release-windows.ps1`.
- Linux: `scripts/build-release-linux.sh` (Ubuntu 22.04 build env).
- Bundled sidecars: yt-dlp, ffmpeg/ffprobe, aria2, deno; licenses in `licenses/` and `THIRD_PARTY_NOTICES.md`.

## Test status (historical snapshot)

- macOS/Apple Silicon had primary manual coverage; Windows/Linux require real VM validation for window/installer/extension host behavior.
- Automated checks vary by area: Rust tests, UI typecheck/build, extension node tests, i18n checks.

## Known gaps / follow-ups

- Cross-platform parity needs real-machine verification (Windows/Linux).
- Live/DRM/site-specific edge cases depend on upstream yt-dlp/site behavior.
- Mobile/remote flows have separate maturity track; check `work/mobile/*`.
- Large CJK cleanup in legacy docs was performed; review for translation nuance where needed.

## Decisions waiting / policy

- Do not copy GPL/AGPL code into repo.
- External PRs require CLA before merge.
- No `.bak` files; preserve unrelated dirty worktree changes.
- User-facing docs/product strings: English/Russian only, no CJK.

## Recorder/editor (W-070.12 snapshot + W-070.18-26 updates)

- Native recorder is the only supported capture source (Windows WGC pipeline). Capptivo sidecar removed from product; legacy sidecar JSON-lines fallback code remains only for compatibility when no native backend is available.
- `recorderEnabled` / `recorderBin` / `recorderImportDir` remain legacy config fields for compatibility (not Capptivo sidecar setup).
- `editor_project_from_asset(asset_id)`: Library -> Editor flow; wraps source into `projects/<id>/screen.mp4` via `ProjectStore::wrap_file` (hardlink/copy), writes project/meta, returns `{projectId, assetId}`.
- `recorder_import_file()`: generic Record-page file import (picker) into library + recordings row; intentionally not gated by `recorder_enabled`.
- `recorder_preview_frame()`: live native-recording preview frame (`{width,height,timestampMs,bgra}` base64 BGRA) for canvas/UI.
- `recorder_project_detach_audio(project_id, clip_id)`: implemented (registered). Extracts clip audio via ffmpeg to `media/<stem>-audio.m4a`, validates safe project-relative media, rejects audio/no-audio/missing/invalid clip, appends audio clip to `layers.json`, returns detach result.
- `recorder_probe_media(path)` (W-070.18): probes existing local media file for OS drag-drop timeline import (no picker).

### W-070.18 (landed)
- Engine preview is single playhead source while open (timeline mirrors `posMs` ~60ms; seek -> `editor_preview_scrub`; raw `<video>` does not drive playhead while session live). Transport: Space/Left/Right/J/K/L (J = backward frame step; rate clamped >=0.1). Timecode `HH:MM:SS:FF`, auto-scroll follow.
- Editing ergonomics: clip context menu (Split/Duplicate/Detach audio/Nudge/Relink/Delete), Ctrl+D duplicate, Alt+Left/Right nudge (Shift=1s), track reorder by lane-label drag, OS file drag-drop -> `recorder_probe_media` -> clip, `?` cheatsheet. F-2: Library "Open in editor"/empty-editor picker gated to video|audio.
- `editor_preview_snapshot` downscale (`SNAP_MAX_W=640`) + presents/change gate (`{unchanged:true}` when paused/no new present); bitmap-backed sessions only.

### W-070.19 (landed)
- Global record hotkey: `Settings.recorderHotkey` (tauri-plugin-global-shortcut, `hotkey.rs`) toggles via same start/stop path as Record page; `nexusvl://recorder-hotkey` event; Record page hotkey capture row.
- Replay buffer backend: shadow segmented ffmpeg encoder, rolling fMP4 segments, `recorder_replay_save{includeAudio}`, `replayBufferSeconds` 0-3600, `recorder_status.replayAvailable`. Save replay UI + replay-buffer setting landed (W-070.19b). Runtime E2E on live WGC session still manual.
- Editor marquee multi-select + minimap + CODEX F1-F8 fixes.

### W-070.20 (landed)
- Scene-cut detection: `recorder_project_scene_markers` (ffmpeg scene-detect, blocking worker, 300s cap) appends deduped `Scene N` markers (500ms, idempotent); "Detect scenes" UI persists dirty layers before invoke, reloads markers. Markers export as MP4/MOV chapters.
- Silence detect/cut: `recorder_project_silences` + `recorder_project_cut_silences` (`silence.rs`) + Detect & cut silences UI; cut rewrites segments and ripples clip timing (metadata/non-destructive).

### W-070.21-26 (landed)
- W-070.21: heavy sync commands moved off main thread (`async + spawn_blocking`; recorder_sources/request_microphone_permission/recorder_list/categorize_estimate + sweep), ripple trim/move, vim-style hjkl shuttle.
- W-070.22: Alt+edge rate stretch; CODEX F-3/F-4/F-8 fixes.
- W-070.23: marker drag, ruler double-click, chapter/marker row menu.
- W-070.24: reverse shuttle (negative preview rate) + roll edit (Ctrl+drag shared cut) + CODEX F-16/17/18.
- W-070.25: export current frame as PNG (`editor_export_frame`).
- W-070.26: chapter navigation + Home/End seek.

### Linux recorder backend (PLANNED / partial in-flight, not shipped)
- Spike: `D:\research\nexusvl-linux-backend.md` (W-070.22, ashpd+gst 0.25, PipeWire/GStreamer, MVP ~500-700 LOC, W-L1..W-L4).
- Landed on master: W-L1 portal capture backend video (`c931f7d`), W-L2 pulsesrc audio lanes (`1334c5b`). W-L3 camera/polish and W-L4 GPU/DMABuf not landed.
- Not shipped / not claimed: Linux capture support, parity, or Docker/manual runtime verification complete.

## Public release (2026-11-26 decision)

- Project is open source, AGPL-3.0-or-later now, roadmap to MIT at 5k stars and Unlicense at 10k stars.
- Fully free, donations only.

## In-app update (from 0.3.0)

- Tauri updater for desktop app; signing key handled only on maintainer machine.
- yt-dlp has separate update mechanism (official releases, signature/SHA256 verification).
- Test update flows against local test update service; never point test builds to production update URL.

## License and business model

- See `docs/LICENSING.md`. NexusVL code AGPL-3.0-or-later; bundled third-party tools keep their own licenses.
- Subprocess use of yt-dlp/ffmpeg/aria2 does not make NexusVL a GPL derivative, but bundled distribution must satisfy their license notices/source offers.
