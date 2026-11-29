# NexusVL - private fork of Captae 0.3.0 for NEXUS

**FROM: A.L.I.C.E. (t1) -> TO: owner**
Date: 2026-11-29. Fork: `D:\nexus\captae-nexus`, base commit `f7dd6ac` + this.

## What this is

Private fork of [sol1560/Captae](https://github.com/sol1560/Captae) (AGPL-3.0, v0.3.0, HEAD `aa60a59`) - local media manager: video/audio download (yt-dlp + aria2 + HLS + direct links), SQLite library, conversion/trim/subtitles, transcripts via faster-whisper, MCP server for AI assistants, browser extension, CLI.

The project is **private, for owner use**: AGPL compatibility/upstream compatibility is not required. It can diverge, remove, or rename as needed.

## Renames (from original)

| Before (Captae) | After (NexusVL) |
|---|---|
| `Captae` (display) | `NexusVL` |
| `captae` (crates, binary) | `nexusvl` |
| `captae-core` / `captae-cli` / `captae-mobile` / `captae-remote` | `nexusvl-core` / `-cli` / `-mobile` / `-remote` |
| `app.captae.desktop` (Tauri identifier) | `app.nexusvl.desktop` |
| `app.Captae.Captae` (macOS data dir) | `app.NexusVL.NexusVL` |
| `app.captae.bridge` (native messaging host) | `app.nexusvl.bridge` |
| `captae-desktop-ui` (npm) | `nexusvl-ui` |
| `sol1560/Captae` (remote) | `ykbojak-alt/captae-nexus` (upstream) |

Inside `crates/`, directories were renamed `captae-*` -> `nexusvl-*`. Across code (361 files), `Captae`/`captae` was replaced with `NexusVL`/`nexusvl`.

## What did NOT change

- **Logic** - not a single line. Fork = clean rename + documentation.
- **LICENSE** (AGPL-3.0-or-later), `THIRD_PARTY_NOTICES.md`, `licenses/` - kept as-is.
- **CI/CD** - kept as-is (mentions of `captae` in `.github/` replaced with `nexusvl`).

## Project map (by facts)

```
nexusvl-core   44 files / 31,412 lines   <- core (pure Rust, no Tauri)
nexusvl-cli      2 files /    752 lines   <- binary `nexusvl` (MCP --stdio, native-host, CLI)
nexusvl-mobile  17 files /  5,247 lines   <- UniFFI (Swift/Kotlin)
nexusvl-remote  11 files /  3,000 lines   <- LAN remote (axum+rustls, SPAKE2, Bonjour)
apps/desktop/src-tauri  18 files / 5,904  <- Tauri 2, ~75 invoke commands
```

Core modules (short):
- `queue.rs` - queue/scheduler
- `engine/*` - yt-dlp/aria2/hls/direct/media
- `library/*` - SQLite library
- `pipeline.rs`, `subtitle.rs`, `speech.rs` - processing
- `mcp.rs` - MCP server
- `i18n.rs` - localization

This fork keeps the original technical structure; NexusVL-specific product/docs changes should be tracked in NexusVL docs.