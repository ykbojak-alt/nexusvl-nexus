# NexusVL 0.4.0 — Roadmap: screen recording (Capptivo sidecar)

Status: in development on branch `recorder-0.4.0` (worktree), not merged to `master`.
Integration model: **capptivo v1.0.4 (MIT, SECHAK-AG/capptivo) as external sidecar** — launch + import;
JSON-lines sidecar protocol in `nexusvl-recorder` is ready for any recorder CLI.

## Milestones

| M | Scope | Status |
|---|---|---|
| M1 | Capptivo sidecar launch/import, `nexusvl-recorder` crate, `screen_recordings` table, Record page, feature flag `recorder_enabled` (default OFF) | Done (87f9f4d) |
| M2 | Annotations editor: text/box annotations, `.annotations.json`, ffmpeg `drawtext`/`drawbox` burn-in export | Done (87f9f4d) |
| M3 | Whisper subtitles: transcription of recordings, SRT/VTT into library, burned-subtitle export | In progress (DEVIN) |
| M4 | Recordings library: previews, filters, batch ops, auto-import of new Capptivo files | Planned |
| M5 | Polish: full i18n (en/ru + de/es/fr/ja/ko), release notes, strict checks | Planned |

## Key decisions

- Capptivo has no non-interactive CLI (spike result) → MVP = `recorder_launch` + `recorder_import`/`recorder_pick`;
  protocol stub supports future CLI sidecar without caller changes.
- `recorder_enabled` defaults to **false** — recorder is invisible in default builds.
- License: capptivo is MIT — compatible with AGPL-3.0; add MIT notice to `THIRD_PARTY_NOTICES.md` before release.

## Privacy / egress (must resolve before 0.4.0 release)

Capptivo sidecar carries its own network egress (see `reports/ARCH-capptivo-privacy.md`):
GitHub updater check, Google Fonts, HuggingFace whisper model download.
Egress analysis (`reports/ARCH-capptivo-egress.md`): capptivo has NO disable flags/env —
clean options are per-process network blocking or a fork/patch. Decision for 0.4.0:
capptivo stays a user-installed sidecar; NexusVL discloses its independent network
behavior in recording settings/onboarding (see THIRD_PARTY_NOTICES draft) and does
not bundle/proxy its traffic. Fork-level hardening is post-0.4.0.

## Known gaps

- Vector annotations (pen/arrows) not supported — ffmpeg drawtext/drawbox only cover text/box (M3+ may add ASS overlay).
- Annotations stored per-file JSON, no DB index/search yet (M4).
- macOS permissions flow (Screen Recording TCC) needs onboarding disclosure.
