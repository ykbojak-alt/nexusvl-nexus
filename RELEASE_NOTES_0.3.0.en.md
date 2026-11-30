## What's New in 0.3.0

### W27 — Cleanup and Theme
- **Dark theme**: support for light and dark color schemes via `data-theme="light"/"dark"` on `<html>`. `$theme` variables in `theme.css` and `settings-phone.css`. Users can explicitly select a theme or leave empty to follow the system.
- **CJK removal**: Chinese comments removed from 30 files — 729 lines in total, 445 of them in 17 desktop UI files — `.css`, `.ts`, `.tsx`, `.html` (except `i18n/locales`, where Chinese translations are kept as localization data).
- **i18n (EN/RU)**: desktop UI is complete in English and Russian (1520/1520 each). The Rust core and browser-extension catalogs also ship de/es/fr/ja/ko (814 and 339 keys respectively). Added key strings for themes, platforms, and generation settings.

### W28 — New Generation Features
- **Generate tab**: added Generate tab to the NexusVL UI for accessing WanGP functionality via MCP.
- **wangp_generate command**: support for direct HTTP-MCP `tools/call wangp_generate` call without preliminary `initialize`. Parameters: `model_type`, `prompt`, `resolution`, `video_length`, `num_inference_steps`, `seed`.
- **t2v 1.3B model**: generation via streamable-HTTP on port 7870 (recommended path for NexusVL). stdio transport hangs on 8 GB VRAM.
- **Generation parameters**: `480x272` / `9 frames` / `4 steps` — 8.7 s; `480x480` / `17 frames` / `8 steps` — 66.3 s; `t2v` (14B) — 504.3 s on 8 GB (generates but slow).

### Changed
- Interface: dark theme default, settings panels refactored.
- Generation: added programmatic path via `tools/call wangp_generate` (JSON-RPC over HTTP).
- Infrastructure: `.github/workflows/release-winlinux.yml` (Windows/Linux), `.github/workflows/release-macos.yml` (unsigned macOS .dmg), `.github/release/latest.json.template` (auto-update template).

### Removed
- Chinese comments: 729 lines across 30 files (UI, extension, build configs).
- Platforms outside the supported list (Bilibili, Douyin, TikTok, Facebook, Xiaohongshu) removed from the site-recognition modules — direct links still download through yt-dlp.
- Demo links under the URL field (Big Buck Bunny, Sintel, M3U8 test stream).

### Known Limitations
- **macOS `.dmg` build**: impossible locally on Windows machine. Requires access to macOS container or GitHub Actions self-hosted runner. Will be available in subsequent releases.
- **Unsigned installer**: Windows `.exe` and macOS `.dmg` without code signing or Apple notarization. Users may get system warning on first run about unsigned app.
- **t2v 14B model on 8 GB VRAM**: generation possible but slow (504.3 s vs 8.7 s for 1.3B). Use `t2v_1.3B` for interactive work.
- **Windows SmartScreen**: may block execution of unsigned exe on first run. User needs to manually allow running in system settings.
