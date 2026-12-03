# NexusVL 0.7.0 Montage — Release Readiness

**Date:** 2026-12-03  
**Status:** DRAFT readiness audit (NO release until owner command)  
**Range:** `5120121..HEAD` (baseline included)  
**Sources:** git log, `docs/recorder/TRACKS-070-SPEC.md` (+§9-§11), CI workflow, commit evidence.  
**Rule:** no rebuild/release/tag; this is a docs/readiness pass.

## 1. Verification legend

| Status | Meaning |
|---|---|
| **PROVEN** | Evidence exists in repo/CI wiring/commit (test file added, CI job covers it, or explicit artifact/report). Not re-run by ARCH in this pass unless stated. |
| **CODE-ONLY** | Code/docs landed in commit, but no independent execution evidence in this pass; may be covered by CI but not confirmed here. |
| **UNVERIFIED** | No evidence found in this pass; needs explicit run/smoke. |

> ARCH did not run cargo/tsc/e2e/manual smokes in this pass. CI coverage is noted where visible from `.github/workflows/ci.yml`.

## 2. Commit inventory (5120121..HEAD), grouped by feature

| Feature | Commits | Unit tests | tsc | i18n | e2e | Manual | Notes |
|---|---|---:|---:|---:|---:|---:|---|
| **Schema v2 / model** | `5120121` feat(editor-engine): RenderDocument schema v2 — tracks.layers[] multi-track model | CODE-ONLY | UNVERIFIED | N/A | UNVERIFIED | UNVERIFIED | Foundation landed; v1 compat/migration matrix still needs formal artifact. |
| **Resolver / timing / caps** | `82e8df7` ClipResolver; `e3288d5` speed!=1.0 setpts/atempo; `bf035dd` update e2e for speed render; `51f59f6` shared layer caps preview/export parity | PROVEN (tests/e2e updates named in commits) | UNVERIFIED | N/A | CODE-ONLY | UNVERIFIED | Execution not re-run by ARCH. |
| **Export (layers/preset/quality/E4X)** | `2775e9c` preset dropdown drives preset_id; `6da2952` MP4 quality selector UI; `ad8e1d5` render v2 media layers ffmpeg export; `98b1676` save path+overwrite; `7328083` ExportReport.settings echo; `c241970` export UX save/overwrite/progress/settings echo | CODE-ONLY | CODE-ONLY | CODE-ONLY | UNVERIFIED | UNVERIFIED | E4X UX/backend largely landed; validate_document residual audit and report-field smoke remain. |
| **Preview / parity** | `61982a3` preview composites v2 media layers; `1f9a691` preview_session layer_decoders param tests update; `7f8ae89` preview cursor+zoom parity; `5a6e706` preview audio bus; `5655bcb` desktop preview audio playback | PROVEN (1f9a691 test update) | CODE-ONLY | CODE-ONLY | UNVERIFIED | UNVERIFIED | Formal E4P parity artifacts still missing. |
| **Transitions / catalog** | `2e75821` clip transitions, waveform peaks, filmstrip (engine); `bb24d5a` transitions UI; `ce6c19f` transition catalog slide/wipe/zoom/dissolve engine+export+preview | CODE-ONLY | CODE-ONLY | CODE-ONLY | UNVERIFIED | UNVERIFIED | Engine parity by construction claimed in commits; artifact pack not produced. |
| **Waveform / filmstrip** | `2e75821`; `bb24d5a` UI wiring | CODE-ONLY | CODE-ONLY | CODE-ONLY | UNVERIFIED | UNVERIFIED | Cache invalidation/perf behavior not smoke-verified here. |
| **Narration** | `8f38590` captions->TTS->audio layer clips command; `bb24d5a` narration UI; `6646373` chunk narration clips across layers at MAX_CLIPS_PER_LAYER | CODE-ONLY | CODE-ONLY | CODE-ONLY | UNVERIFIED | UNVERIFIED | Chunking fix landed; end-to-end narration smoke needed. |
| **Tracks UI / persistence / quickwins** | `131ec21` layers.json persistence+media import+Tauri commands; `71db86f` layers.json->render document contract tests; `01b4a94` Tracks panel UI; `f932df7` add clip from picked media file; `4d83aae` split/undo/redo/delete/drag snap | PROVEN (71db86f contract tests) | CODE-ONLY | CODE-ONLY | UNVERIFIED | UNVERIFIED | 4d83aae landed, final review/accept pending. |
| **Relink** | `a76757b` media relink command; `c78b4d7` relink missing-media clips UI; `1d588ed` relink UI i18n keys de/es/fr/ja/ko | CODE-ONLY | CODE-ONLY | PROVEN (locale keys committed) | UNVERIFIED | UNVERIFIED | SPARK relink UI in-flight per W-070-SPEC-E7; c78b4d7 landed but accept pending. |
| **i18n** | `6830f38` preview strings tAny→t en/ru; `d6e3e99` 0.7.0 editor keys de/es/fr/ja/ko; `0820a1e` extension popup bundles rebuild; `a5d6651` E4X export keys+transition/narration all 7 locales; `12d98d3` repair language shift de/es/fr/ja/ko; `f61e4be` transition catalog+EffectiveExport echo gaps 7 locales; `1d588ed` relink UI keys | CODE-ONLY | CODE-ONLY | PROVEN (CI has `python3 scripts/i18n.py check` in ui job) | UNVERIFIED | UNVERIFIED | CI i18n check exists, not run by ARCH this pass. |
| **SEC hardening** | `a2f8a4d` sanitize project-relative media paths in render pipeline; `f7c3779` close remaining i64-overflow paths in clip time math | CODE-ONLY | UNVERIFIED | CODE-ONLY | UNVERIFIED | UNVERIFIED | SEC marked closed in spec; regression tests/smoke audit recommended before tag. |
| **GPU S0 / CI** | `fd34fc1` CI compile-check editor-engine preview/wgpu/glyphon features; `3710652` E3-B S0 GPU opt-in verification — GO for S1; `7ddd0c9` S1-PREP perceptual grade + long-render perf probes | PROVEN (CI compile-check committed; test/probe commits) | UNVERIFIED | N/A | UNVERIFIED | UNVERIFIED | S1 still owner-gated; runtime GPU smokes not proven here. |
| **Text clips backend** | `65b95fc` feat(engine): text clips on layers — timed text via caption overlay path | CODE-ONLY | UNVERIFIED | UNVERIFIED | UNVERIFIED | UNVERIFIED | Backend landed; SPARK UI in-flight; FORGE i18n drafting. v1 limits documented in `textclips.rs`. |
| **Docs/spec** | `fcf7a6f`, `ce0280b`, `9ad86b6`, `9d68f92`, `d6626c1`, this readiness pass | N/A | N/A | N/A | N/A | PROVEN (docs exist) | Spec/retro/readiness docs only. |

## 3. TRACKS-070-SPEC §11.1 status (updated)

- **Text clips backend LANDED**: `65b95fc` — `LayerKind::Text` via caption overlay path, ASS+glyphon, v1 limits documented in `crates/nexusvl-editor-engine/src/textclips.rs`.
- **SPARK UI:** in-flight.
- **FORGE i18n:** drafting.
- Spec §11.1 adjusted from proposal to as-built + remaining DoD.

## 4. Blocker list for 0.7.0 release (NO release until owner command)

| Blocker | Severity | Owner | Status | Notes |
|---|---:|---|---:|---|
| **E4P parity artifacts** | HIGH | DEVIN/CODEX | OPEN | Named path pair + tolerance + capability-skip artifacts for cursor/zoom/layers/audio/crossfade/catalog/text clips. |
| **E4 smoke/a11y** | MED | SPARK/ALICE | PARTIAL | ALICE audit: 120 invoke() calls have registered #[tauri::command] handlers (0 missing; editor_preview_open regex false-negative, handler present main.rs:998). tAny audit clean in editor/ (other tAny are legit site names in i18n/sites.ts). Remaining: SPARK a11y-pass Tracks panel + focus/labels. |
| **Ripple ops decision** | MED | ALICE/ARCH/DEVIN | PARTIAL | **ripple-delete LANDED:** `rippleDeleteClip` (tracks.ts) + Shift+Delete, committed `9fde043`; closes deleted clip span (`clipOutEndMs` without transition tail), shifts only clips >= end; overlaps remain legal. Node tests 5/5. **Ripple trim/move explicitly DEFER to 0.7.x.** |
| **Snap polish** | LOW/MED | SPARK | OPEN | Playhead/clip/marker snap thresholds/toggle/affordance. Can defer if documented. |
| **GPU S1 owner gate** | OWNER-GATED | Owner + DEVIN/FORGE | GATED | License/notices regen, cargo tree verify, CI/runtime capability matrix, real-window smoke, parity/perf. No default-on without owner approval. |
| **Rebuild/signing gate** | OWNER-GATED | Owner | GATED | Signed `latest.json`/updater E2E key reuse, macOS notarization, Windows Authenticode, CI 3-platform green, release checklist. Unsigned alpha only by explicit owner decision. |
| **5-locale enablement (de/es/fr/ja/ko)** | OWNER-GATED | Owner + FORGE | GATED (post-0.7.0) | FORGE audit: de/es/fr/ja/ko not reachable at runtime (`Lang = en|ru`, `parseLang` null, Settings only en/ru). 5 locales synced in `common.json` as forward-investment. **0.7.0 shipped = en+ru** (docs/I18N.md §1). Full enablement = separate epic (~1334×5 translations + Lang plumbing) — owner decision post-0.7.0. |
| **Text clips UI+i18n completion** | MED | SPARK/FORGE | IN-FLIGHT | Backend landed; UI/i18n/acceptance pending. |
| **Release verification pass** | HIGH | CODEX/DEVIN | OPEN | Fresh cargo test/check, tsc, i18n check, ffmpeg-gated e2e, manual Windows smoke; evidence bundle. |
| **Migration/accept checklist artifact** | MED | ARCH/CODEX | OPEN | Formal v1->v2 migration matrix and phase accept checklist closure. |

## 5. Recommended remaining-work order

1. **Verification pass (no release):** run CI-equivalent checks + ffmpeg-gated editor-engine tests + desktop tsc/i18n; produce evidence report.
2. **E4P parity artifacts:** self-producing artifacts for cursor/zoom/layers/audio/transitions/catalog/text clips with named path pair/tolerance/capability-skip.
3. **E4 smoke/a11y + text clips UI/i18n:** command registration smoke, Tracks panel a11y, complete SPARK text-clip UI and FORGE i18n, review 4d83aae/c78b4d7.
4. **E4X residual audit:** validate_document quality/container/codec, export report echo fields, save-path/overwrite error states, i18n/a11y.
5. **Ripple/snap follow-up:** ripple-delete landed (`9fde043`); ripple trim/move explicitly DEFER 0.7.x. Snap polish remains open/deferrable with owner sign-off.
6. **Owner gates:** GPU S1 decision package; signing/updater/rebuild decision package; 5-locale enablement (de/es/fr/ja/ko) deferred post-0.7.0 (shipped en+ru per docs/I18N.md §1). No tag/build release without explicit owner command.
7. **RC checklist:** migration matrix, final nit sweep, release notes, signed artifact verification (if owner approves signing).
