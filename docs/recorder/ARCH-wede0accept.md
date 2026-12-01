# ARCH W-ED-E0-ACCEPT — Acceptance checklist for editor-engine E0 impl

ОТ: t4 (ARCH) -> КОМУ: ALICE (t1) / DEVIN / CODEX  
Дата: 2026-12-02  
Режим: read-only checklist. Основано на `docs/recorder/ARCH-wrece0spec.md` и `ARCH-wreceditor.md`.  
Назначение: конкретные проверяемые пункты для приёмки DEVIN E0-impl. Когда DEVIN сдаст — ARCH делает review по этому чеклисту.

## 0. Scope gate

- [ ] **E0 only (unless explicitly declared).** PR/commit scope limited to E0 contracts/skeleton; E1 export work is either absent or clearly marked experimental and not claimed as accepted. No E2/E3/E4/E5 features.
- [ ] **No wgpu/glyphon default dependency.** Default build compiles without `wgpu`/`glyphon`; optional features may exist but must be off by default.

## 1. Crate / workspace boundary (E0-T1)

- [ ] **Crate exists:** `crates/nexusvl-editor-engine/` added.
- [ ] **Workspace wired:** crate included in workspace/Cargo config as required; `cargo check -p nexusvl-editor-engine` passes.
- [ ] **Boundary preserved:** no dependency from `nexusvl-recorder` runtime capture path to editor-engine; editor-engine may read R4 artifacts/formats but does not own capture.
- [ ] **Module skeleton present:** at minimum `src/lib.rs`, `src/document.rs`, `src/contract.rs`, `src/error.rs` (names may vary slightly, but responsibilities must be covered and documented).
- [ ] **Feature flags declared:** `headless`/`cli`/`wgpu`/`glyphon` per spec intent (exact names acceptable if documented); default does not pull GPU stack.

**Evidence:** `git diff --name-status`, `cargo check -p nexusvl-editor-engine`, `Cargo.toml` feature table.

## 2. RenderDocument schema v1 (E0-T2)

- [ ] **Schema version present:** `schemaVersion` (serde camelCase) is required in RenderDocument.
- [ ] **v1 accepted:** valid v1 document deserializes/validates.
- [ ] **Unknown future version rejected:** `schemaVersion > 1` returns hard error (not silent clamp/default).
- [ ] **Serde roundtrip:** serialize->deserialize preserves semantic fields for v1.
- [ ] **Additive/defaulting rules:** optional fields have defaults/Option where spec allows; missing optional E2+ config does not break E0/E1.
- [ ] **Portable paths:** artifact references in document are relative/portable; runtime absolute `projectDir` is not persisted as portable contract field unless explicitly marked runtime-only.
- [ ] **Timeline/segments shape:** `timeline.durationMs` + `segments[{id,startMs,endMs,enabled}]` present and validated (start<=end, non-negative, ids sane).
- [ ] **Track refs present:** screen/camera/cursor/annotations track refs exist per spec shape; `annotations.burnMode` defaults to `ass_overlay`.

**Evidence:** unit tests in `document.rs`/tests, sample JSON fixture, error type/message for schemaVersion > 1.

## 3. R4 project.json v1 compatibility (E0-T3)

- [ ] **Reads R4 project manifest v1:** resolver accepts `project.json` with `schemaVersion==1` from NexusVL recorder project store.
- [ ] **Backward compatibility with existing project.json v1:** fields currently emitted by R4 (`id,title,createdAt,updatedAt,source,capture,files,timeline,editorState`) parse without data loss in required areas. Unknown/additive fields tolerated if present.
- [ ] **Required artifact check:** missing `project.json` or missing `files.screen`/screen file is a validation error.
- [ ] **Optional artifact behavior:** missing `meta.json/cursor.json/camera.mp4/annotations.json` produces warnings, not hard failure, with capability disabled in resolved output.
- [ ] **Meta fallback:** if `meta.json` missing/corrupt, resolver can probe/fallback where possible and warns; does not crash.
- [ ] **CompatibilityReport shape:** returns `ok/errors[]/warnings[]/resolved` (or equivalent documented shape) with actionable messages.
- [ ] **No mutation of source artifacts:** validation/resolution is read-only; does not rewrite project.json/meta/annotations.

**Evidence:** fixture test using R4-shaped project dir; tests for missing optional vs missing required artifacts.

## 4. Contract / ADR / attribution (E0-T4)

- [ ] **ADR/decision record exists:** E0-001 boundary, E0-002 export truth, E0-003 ASS burn-in MVP/fallback, E0-004 R4 artifact contract recorded in agreed docs location.
- [ ] **License/attribution note present:** if any Capptivo-derived code is imported, per-file MIT header and `THIRD_PARTY_NOTICES.md` entry included. If no derived code, spec/report states "no Capptivo code copied in E0".
- [ ] **AGPL boundary clean:** new NexusVL-original files carry project-compatible license expectations; no incompatible license snippets.

**Evidence:** docs/adr or docs/recorder/adr files, THIRD_PARTY_NOTICES diff if applicable.

## 5. Tests / quality gates

- [ ] **Unit tests pass:** `cargo test -p nexusvl-editor-engine` (or documented equivalent) passes.
- [ ] **Schema tests:** roundtrip + schemaVersion > 1 rejection + defaulting behavior covered.
- [ ] **Compatibility tests:** R4 project v1 fixture happy path; missing required artifact error; missing optional artifact warning.
- [ ] **No flaky external deps required for E0 unit tests:** ffmpeg/ffprobe-gated tests marked `#[ignore]` or feature-gated if added; default E0 tests run without GPU.
- [ ] **Deterministic errors:** validation errors have stable code/kind or stable message prefix usable by CLI/UI later.

**Evidence:** test output, CI/local command log in DEVIN report.

## 6. Explicit non-goals (must NOT be claimed as E0 done)

- [ ] No full headless export pipeline claimed complete unless E1 tasks/tests are present (E1 is separate acceptance).
- [ ] No GPU compositor/glyphon rendering claimed complete.
- [ ] No live preview/parity claimed.
- [ ] No changes to R4 `project.json` schema version.

## 7. DEVIN handoff package (required in W-ED-E0 report)

- [ ] Commit SHA(s), branch/worktree, files changed.
- [ ] Commands run + results (`cargo check/test`).
- [ ] Contract notes: any intentional deviation from `ARCH-wrece0spec.md` with rationale.
- [ ] Known gaps / next step (E1).
- [ ] Report in `D:\nexus\reports\` + `D:\Temp\reports\`, same SHA256, `nx send t1`.

## ARCH review decision rubric

- **ACCEPT:** all sections 0-5 and 7 pass; no scope creep.
- **ACCEPT WITH NITS:** minor doc/test naming nits, no contract break, follow-up filed.
- **REJECT:** schemaVersion handling wrong, R4 project v1 compat broken, source artifact mutation, undeclared Capptivo-derived code, or default build pulls wgpu/glyphon.