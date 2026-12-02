# NexusVL 0.7.0 Montage — Wave Retrospective

**Date:** 2026-12-03  
**Range:** `5120121..HEAD` (baseline `5120121` included in scope narrative)  
**Spec baseline:** `docs/recorder/TRACKS-070-SPEC.md` (+ §9 addendum)  
**Author:** ARCH (t4)

## 1. Commit inventory by theme

| Theme | Commits (5120121..HEAD) | Status |
|---|---|---:|
| **Schema / model** | `5120121` RenderDocument schema v2 `tracks.layers[]` multi-track model | LANDED |
| **Resolver / timing** | `82e8df7` ClipResolver v2 layers→clips output-timeline mapping; `e3288d5` render speed!=1.0 layer clips (setpts/atempo); `bf035dd` update e2e for speed render; `51f59f6` shared layer caps for preview/export parity | LANDED |
| **Export** | `2775e9c` preset dropdown drives export preset_id; `6da2952` MP4 export quality selector (E4X UI slice); `ad8e1d5` render v2 media layers in ffmpeg export (E2) | LANDED (partial E4X) |
| **Preview** | `61982a3` preview composites v2 media layers (E4P); `1f9a691` update preview_session calls for layer_decoders param; `7f8ae89` preview cursor+zoom parity with export (E4P) | LANDED |
| **Audio** | `5a6e706` editor-engine preview audio bus (E4P); `5655bcb` desktop preview audio playback (E4P-AUDIO-UI) | LANDED |
| **Transitions** | `2e75821` clip transitions, waveform peaks, filmstrip (E5) — engine transitionIn/Out crossfade|dip, vis_end_ms, alpha parity preview/export | LANDED (engine) |
| **Waveform / filmstrip** | `2e75821` waveform.json peaks cache + filmstrip thumbnails commands | LANDED |
| **Narration** | `8f38590` desktop narration track — captions cues -> TTS -> audio layer clips | LANDED (command) |
| **UI / tracks** | `131ec21` layers.json persistence + media import + Tauri commands; `71db86f` layers.json → render document contract tests; `01b4a94` multi-track Tracks panel UI (W-070 E4 frontend); `6830f38` translate 16 preview strings — tAny→t en/ru; `f932df7` add clip to track from picked media file; `4d83aae` track quick-wins — split, undo/redo, delete, drag snap (W-070-QUICKWINS) | LANDED |
| **i18n** | `6830f38` preview strings tAny→t en/ru; `d6e3e99` translate 0.7.0 editor keys into de/es/fr/ja/ko (37 keys each); `0820a1e` rebuild extension popup i18n bundles after 0.7.0 locale updates | LANDED |
| **Sec hardening** | `a2f8a4d` sanitize project-relative media paths in render pipeline (W-070-SEC) | LANDED |
| **GPU / CI S0** | `fd34fc1` CI compile-check editor-engine preview/wgpu/glyphon features; `3710652` E3-B S0 GPU opt-in verification — GO for S1 | LANDED (S0 evidence) |
| **Docs/spec** | `fcf7a6f` consolidate 0.7.0 multi-track spec; `ce0280b` add TRACKS-070-SPEC E5/media/narration addendum | LANDED |

## 2. DoD cross-check (TRACKS-070-SPEC.md)

### 2.1 Phase status

| Spec phase | DoD status | Evidence / notes |
|---|---:|---|
| **E0 Contract freeze & migration matrix** | PARTIAL | v2 schema landed (5120121), v1/v2 examples and layers.json wire format documented; formal migration matrix/accept checklist still needs consolidation pass. |
| **E1 Timeline/ClipResolver integration** | MOSTLY LANDED | 82e8df7 ClipResolver; speed!=1.0 render e3288d5/bf035dd; shared layer caps 51f59f6. Remaining: explicit overlap/cap docs, full rev-matrix artifact. |
| **E2 Multi-video compositing (export)** | MOSTLY LANDED | ad8e1d5 ffmpeg export v2 media layers. Remaining: named parity artifact set for N-layer cases, perf budget smoke, unsupported-layer warning audit. |
| **E3 Audio mix** | PARTIAL | Preview audio bus 5a6e706 + desktop playback 5655bcb; narration 8f38590 produces audio clips. Full export amix/gain/mute/solo/fades/A-V sync fixture matrix not fully evidenced here. |
| **E4 Multi-track UI & commands** | MOSTLY LANDED | layers.json persistence/import/commands 131ec21, contract tests 71db86f, Tracks panel 01b4a94, clip add f932df7, quickwins 4d83aae. Remaining: full command smoke matrix, a11y/i18n polish, inspector depth, backend/UI edge cases. |
| **E4P Preview parity: cursor/zoom/layers** | MOSTLY LANDED | v2 layers preview 61982a3, cursor+zoom parity 7f8ae89, audio bus/playback 5a6e706/5655bcb. Remaining: formal parity artifacts for cursor/zoom/layers/audio, degrade badge semantics, capability-skip report. |
| **E4X Export UX (MP4 + quality)** | PARTIAL | quality selector UI 6da2952, preset mapping fix 2775e9c. Remaining: save-path flow confirmation, validate_document unknown quality/container/codec, i18n completeness audit, export report echo fields. |
| **E5 GPU default-on matrix** | NOT STARTED (S0 only) | fd34fc1 CI compile-check, 3710652 S0 GO-for-S1. Default-on/runtime matrix/fallback UX remain. |
| **E6 Platform/backend expansion** | NOT STARTED | No macOS/Linux recorder backend parity commits in this range. |
| **E7 RC hardening & release** | NOT STARTED | No release/tag/signing E2E in this range. |

### 2.2 §9 addendum cross-check

| §9 item | Spec status | Retro assessment |
|---|---:|---|
| E5 clip transitions engine | LANDED | `2e75821` confirms fields/alpha/export/preview path. UI still planned. |
| Waveform + filmstrip | LANDED | `2e75821` confirms peaks cache + thumbnails commands. |
| Narration track command | LANDED | `8f38590` confirms captions->TTS->audio layer clips. UI button planned. |
| Quickwins split/undo/redo/delete/snap | IN-FLIGHT in §9 | `4d83aae` now landed in git; needs final accept/review before marking DONE. |
| Transitions UI | PLANNED | no dedicated UI commit seen. |
| Narration UI button | PLANNED | command exists, UI flow not evidenced. |
| Text clips eval | PLANNED | no decision doc/impl. |
| E3-B enable | OWNER-GATED | S0 evidence only. |
| Rebuild/signing gate | OWNER-GATED | no owner secrets/signing E2E evidence. |

## 3. Landed / in-flight / gaps / owner-gated

### Landed
- Schema v2 layers model, ClipResolver, speed!=1.0 render, shared caps, v2 export/preview layers, cursor+zoom preview parity, preview audio bus+desktop playback, transitions engine alpha parity, waveform/filmstrip, narration command, Tracks panel/persistence/import/clip add/quickwins, i18n updates, sec path sanitization, CI GPU compile-check, E3-B S0 verification.

### In-flight / needs final accept
- Quickwins `4d83aae` (landed code, final review/accept pending).
- E4P formal parity artifact package (cursor/zoom/layers/audio/crossfade cases).
- E4X remaining gaps: save-path confirmation, validate_document quality/container/codec, export report echo, i18n/a11y audit.

### Gaps
- Transitions UI; narration UI button/flow; text clips eval decision.
- E3 audio export mix DoD evidence (amix/gain/mute/solo/fades/A-V sync fixtures).
- E4 command registration smoke matrix + a11y pass + inspector completeness.
- E5-E7: GPU default-on matrix, platform backend expansion, RC hardening/signing E2E.
- Formal v1->v2 migration matrix / accept checklist artifact.

### Owner-gated
- **E3-B enable S1-S3:** owner approval + license/notices regen + cargo tree verify + CI/runtime capability matrix + real-window smoke + parity/perf before default-on.
- **Rebuild/signing gate:** signed `latest.json`/updater E2E key reuse, macOS notarization, Windows Authenticode, CI 3-platform green, release checklist; unsigned alpha only by explicit owner decision.

## 4. Recommended next actions

1. Close E4P/E4X evidence gaps with self-producing parity artifacts and command smoke matrix.
2. Run accept/review pass for `4d83aae` quickwins and update §9 status from in-flight to landed/accepted if green.
3. Decide transitions UI + narration UI button as next 0.7.x UI slice; text clips eval as separate spec decision.
4. Prepare owner decision packet for E3-B S1 and signing/rebuild gates.
