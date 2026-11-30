# NexusVL 0.4.0 — Roadmap: screen recording (Capptivo sidecar)

Status: **RELEASED 2026-12-01** — tag `0.4.0` @ `af723cf`, Windows x64 installer only
(`NexusVL_0.4.0_x64-setup.exe`). macOS/Linux assets and signed updater deferred to 0.5.0.
Integration model: **capptivo v1.0.4 (MIT, SECHAK-AG/capptivo) as external sidecar** — launch + import;
JSON-lines sidecar protocol in `nexusvl-recorder` is ready for any recorder CLI.

## Milestones

| M | Scope | Status |
|---|---|---|
| M1 | Capptivo sidecar launch/import, `nexusvl-recorder` crate, `screen_recordings` table, Record page, feature flag `recorder_enabled` (default OFF) | Done (87f9f4d) |
| M2 | Annotations editor: text/box annotations, `.annotations.json`, ffmpeg `drawtext`/`drawbox` burn-in export | Done (87f9f4d) |
| M3 | Whisper subtitles: transcription via existing faster-whisper pipeline, `.srt`/`.vtt`, `assets.transcript` FTS, burned-subtitle export | Done (1b83dd8) |
| M4 | Recordings library: `library_query kind=recording`, Recordings filter + `?kind=` deep-link, `recorder_import_scan` auto-import on launch | Done (467c4a7, 93168c6, 1dfd17b, 1ea37e8, 580223b) |
| M5 | Polish: i18n (Rust strings ×7 languages, UI en/ru), Settings → Screen recording section, Capptivo MIT notice in THIRD_PARTY_NOTICES, merge to master | Done (d10c6a0, 99810f4, 5e1be9d, 3a8a242) |

Post-merge fixes: `97ea600` (Recordings segment gated behind `recorderEnabled`),
`82b2cfd` (screenshots), `af723cf` (dead-code cleanup), `fed3b80` (notes wording).

## Key decisions

- Capptivo has no non-interactive CLI (spike result) → MVP = `recorder_launch` + `recorder_import`/`recorder_pick`;
  protocol stub supports future CLI sidecar without caller changes.
- `recorder_enabled` defaults to **false** — recorder is invisible in default builds.
- License: capptivo is MIT — compatible with AGPL-3.0; MIT notice shipped in `THIRD_PARTY_NOTICES.md`.
- M3 reused the existing faster-whisper pipeline instead of capptivo's whisper.cpp —
  model loading/cancel/transcript→FTS already integrated.

## Privacy / egress (resolved for 0.4.0, fork deferred)

Capptivo sidecar carries its own network egress (see `reports/ARCH-capptivo-egress.md`):
GitHub updater check, Google Fonts, HuggingFace whisper model download. No disable
flags/env exist upstream. 0.4.0 decision: capptivo stays a user-installed sidecar;
NexusVL discloses its independent network behavior in Settings → Screen recording
and THIRD_PARTY_NOTICES, and does not bundle/proxy its traffic.
Fork-level hardening scope is scoped in `reports/ARCH-capptivo-fork-scope.md`
(updater removal ~14-16 files, self-host fonts ~7-10 files, configurable whisper ~8-12 files)
— candidate for 0.5.0.

## Known gaps (carried to 0.5.0+)

- Vector annotations (pen/arrows) not supported — ffmpeg drawtext/drawbox only cover text/box.
- Annotations stored per-file JSON, no DB index/search yet.
- macOS Screen Recording TCC permission flow has no onboarding disclosure.
- No macOS/Linux installers shipped; updater `latest.json` unsigned → in-app updates inactive.
