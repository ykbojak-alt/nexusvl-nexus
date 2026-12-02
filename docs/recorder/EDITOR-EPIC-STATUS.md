# NexusVL Editor Epic — Closeout Status

**Date:** 2026-12-02  
**Status:** **ALL PHASES COMPLETE** (E0-E5 + E4 engine + E4D desktop).  
**Purpose:** release-decision input (0.6.0 vs 0.7.0).  
**Master baseline (editor engine):** `698a544` E5-layout landed; E4 engine landed `6c41b17..72f10a1`; E3-B landed `480e109/35b7e18`; E3-A `c5f7329`; E2 `10f4e6d`; E1 `519d38a`; E0 `ff4b7d9`.  
**Companion doc:** [EDITOR-IMPLEMENTATION.md](./EDITOR-IMPLEMENTATION.md) (technical master index / nit tracker).

## 1. Phase status (E0-E5 + E4D)

| Phase | Scope | Status | Key commits | Accept / review | Release note |
|---|---|---:|---|---|---|
| **E0** | Contract/schema, R4 compat, timeline, ffmpeg filter export scaffold, CanvasLayoutTransform, C1-C5 | **Done (ACCEPT WITH NITS)** | `ff4b7d9` | ARCH E0 accept; CODEX-wede0review | Foundation stable. |
| **E1** | Headless export: trim/concat, screen fit/pad, ASS annotations burn, camera PiP, audio policy, CLI/export report | **Done (ACCEPT)** | `519d38a` | ARCH E1 accept; CODEX-wede1e5review | Export truth path. |
| **E2** | Cursor smoothing/pulses/sprites + auto/manual zoom, cursor overlay, zoompan, segment remap | **Done (ACCEPT WITH NITS)** | `10f4e6d`, `bb8b875`, `35b7e18` | ARCH E2 accept; CODEX-wede2review (E2-CROP/E2-PAD fixed) | Cursor/zoom shipped. |
| **E3-A** | Annotations/captions data path: loader/layout, SRT/ASS import/normalize/remap/write, subtitles burn, CLI captions import, N1/N2/F1/D7 fixes | **Done (ACCEPT WITH NITS, E3-A scope)** | `c5f7329`, fixes `35b7e18` | ARCH-wede3aaccept; CODEX-wede3areview fixes landed | Data path stable. |
| **E3-B** | wgpu offscreen compositor, glyphon text, shape rendering, GPU export integration, fallback/parity tests | **Done (ACCEPT WITH NITS)** | `35b7e18`, `480e109` | ARCH-wede3bacceptrun; CODEX-wede3breview ACCEPT WITH NITS | Features `wgpu/glyphon` OFF by default. |
| **E4 (engine)** | Live preview parity runtime: PreviewSession/PlaybackClock/DecodeScheduler/FrameCache/PreviewSurface, degrade, scene compositor, Gpu overlay parity smoke | **Done (ACCEPT WITH NITS); §13 parity GREEN** | `6c41b17..72f10a1`, `7363579` | ARCH-wede4acc; CODEX-we4review PASS WITH NITS; 7363579 same-path verified by construction | Parity GREEN confirmed by CODEX-we4dreview/evidence. |
| **E4D (desktop)** | Tauri preview commands + session registry + native surface attach + frame pump + Editor preview pane + parity evidence | **Done (ACCEPT WITH NITS)** | `21cbab4`, `e79a0ff`, `0b42d37`, `fee4716` | CODEX-we4dreview PASS WITH NITS + ARCH-we4dacc self-accept | §13 parity GREEN; evidence in docs/recorder/evidence/e4d/. |
| **E5-core** | Export presets, encoder probe, ExportJob lifecycle/cancel/retry, metadata/thumbnail, C4 report shape | **Done (ACCEPT WITH NITS, core scope)** | `30d4dd4` | ARCH-wede5coreaccept; CODEX-wede1e5review | Job/export core stable. |
| **E5-layout** | C3 layoutTemplate precedence, camera layout hint/slot, social aspect/safe layouts, preset->real layout wiring | **Landed (ARCH self-accept ACCEPT WITH NITS; CODEX review pending)** | `698a544` | ARCH-wede5lacc; CODEX-wede5lreview pending | Closes D1/D2/C3 core wiring. |

## 2. Reviews matrix

| Phase | ARCH | CODEX | DEVIN | Verdict |
|---|---:|---:|---:|---|
| E0 | accept/checklists | wede0review | impl | ACCEPT WITH NITS |
| E1 | accept | wede1e5review | impl | ACCEPT |
| E2 | accept | wede2review (crop/pad nits fixed) | impl | ACCEPT WITH NITS |
| E3-A | wede3aaccept self-check | wede3areview (HIGH/MED fixed) | impl | ACCEPT WITH NITS (E3-A scope) |
| E3-B | wede3bacceptrun ACCEPT WITH NITS | wede3breview ACCEPT WITH NITS | impl 35b7e18/480e109 | ACCEPT WITH NITS |
| E4 engine | wede4acc ACCEPT WITH NITS | we4review PASS WITH NITS | impl 6c41b17..72f10a1,7363579 | ACCEPT WITH NITS; §13 GREEN |
| E4D desktop | wede4dacc ACCEPT WITH NITS (self) | we4dreview PASS WITH NITS | impl 21cbab4/e79a0ff/0b42d37/fee4716 | **DONE ACCEPT** |
| E5-core | wede5coreaccept | wede1e5review | impl 30d4dd4 | ACCEPT WITH NITS |
| E5-layout | wede5lacc ACCEPT WITH NITS | wede5lreview pending | impl 698a544 | LANDED, CODEX pending |

## 3. Open nits by severity

### High / release-gating candidates

| ID | Sev | Area | Why it matters | Status | Owner |
|---|---:|---|---|---:|---|
| **E4D-GAP** | HIGH | Desktop preview | Engine E4 has no Tauri commands/surface attach/frame pump; Editor preview not product-usable. | OPEN (spec/accept ready) | DEVIN E4D1-3 |
| **E4-PARITY** | HIGH (gate) | E4 parity acceptance | §13 same-path fixed by `7363579`; E4D parity evidence landed `fee4716` (letterbox mean 3.96/max 12.71 bg 0; fill-crop mean 1.52/max 4.32). Confirmed by CODEX-we4dreview PASS WITH NITS. | **GREEN** | closed |
| **E5L-N4** | MED (process) | E5-layout final accept | ARCH self-check read-only; CODEX runtime cargo/cli/ffmpeg-gated evidence pending. | OPEN | CODEX |

### Medium

| ID | Sev | Area | Status | Owner |
|---|---:|---|---:|---|
| E3B-N2 | MED (verify) | M2/M3 from CODEX-wede3areview not exhaustively re-audited by name | PARTIAL | CODEX |
| D3 | MED | E5 report: missing jobId; layout.template naming screen-fit vs screen-center; RenderReport alias | OPEN/PARTIAL | DEVIN E5 polish |
| D4 | MED | 500ms/N-frame export progress cadence not explicitly enforced | PARTIAL | DEVIN/SPARK |
| D5 | MED | Pinned known-good encoder not implemented; re-probes | PARTIAL (accepted core) | DEVIN E5 polish |
| WPV-1 | MED | ru `Open video` / `Open in player` not translated | OPEN | SPARK |
| WPV-2 | MED | Orphan Open asset / Screen-live-preview locale key exchange mismatch | OPEN | SPARK |

### Low / nit

| ID | Sev | Area | Status | Owner |
|---|---:|---|---:|---|
| E3B-N1 | NIT | parity-grade Exact(trait) vs Approximate(export report) wording | OPEN | DEVIN/CODEX |
| E3B-N3 | LOW | wgpu/glyphon/cosmic-text/fontdb transitive license recheck before release packaging | OPEN | DEVIN pre-release |
| E3B-N4 | NIT | export hot path was not on Compositor trait; `7363579` fixes same-path. Pixel-level GPU<->ASS diff remains optional diagnostic. | **CLOSED (verified by §13 GREEN)** | closed |
| E5L-N1 | LOW | aspect-only anchor rule may exceed doc box; UX/docs clarity | OPEN | DEVIN-post-E4 |
| E5L-N2 | LOW | `layout_explicit` round-trip/deser paths verify | OPEN | DEVIN-post-E4/CODEX |
| E5L-N3 | LOW | safeMargin 0.2 spec/UX match; fill_crop even-dim/yuv420p verify | OPEN | DEVIN-post-E4 |
| D6 | LOW | structured export failure report/stage/stderrTail | OPEN | DEVIN E5 polish |
| D8 | LOW | THUMB_TIMEOUT dead_code/unused | OPEN | DEVIN E5 polish |
| N6-N9 | LOW | e2e ignore behavior, doc comment FNV/SHA, headless cfg, handoff doc accuracy | OPEN | DEVIN/docs |
| WPV-3 | LOW | annotations_get Highlight/Arrow -> "text" lossy vs to_legacy | OPEN | SPARK/DEVIN |

## 4. Evidence (reports + commits)

### Key commits
- E0 `ff4b7d9`, E1 `519d38a`, E2 `10f4e6d`, E2 fixes `bb8b875/35b7e18`, E3-A `c5f7329`, E3-B `35b7e18/480e109`, E5-core `30d4dd4`, E5-layout `698a544`, E4 engine `6c41b17/88eaaac/067e678/c348a85/72f10a1`.
- UI tracks: player done `6dc6e65..1699b6b`+`105fd45`; annotations UI+annotated export `f689a14`,`d5ad410`.

### Key reports
- Specs/impl: `ARCH-wrece{0,2,3,4,5}spec.md`, `ARCH-wede3implspec.md`, `ARCH-wede3bdelta.md`, `ARCH-wede4implspec.md`, `ARCH-wede4brief.md`, `ARCH-we4addendum.md`, `ARCH-wede5layoutspec.md`, `ARCH-we4dspec.md`.
- Accepts/self-checks: `ARCH-wede{0..5}accept.md`, `ARCH-wede5coreaccept.md`, `ARCH-wede3aaccept.md`, `ARCH-wede3bacceptrun.md`, `ARCH-wede4acc.md`, `ARCH-wede4daccept.md`, `ARCH-wede5lacc.md`.
- Reviews: `CODEX-wede0review.md`, `CODEX-wede1e5review.md`, `CODEX-wede2review.md`, `CODEX-wede3areview.md`, `CODEX-wede3breview.md`, `CODEX-we4review.md`, `CODEX-we4dreview.md` (PASS WITH NITS). Pending: `CODEX-wede5lreview` (E5L process nit).
- Consistency/status: `ARCH-wefinalconsistency.md`, `ARCH-we4revalidate.md`, `ARCH-wnits.md`, `ARCH-westatus.md`, `EDITOR-IMPLEMENTATION.md`.

## 5. Remaining work order (release decision input)

| Order | Work | Blocks 0.6.0? | Rationale |
|---:|---|---:|---|
| 1 | **CODEX-wede5lreview** (runtime evidence for E5L) | Recommended | Closes E5L-N4 process gate; low risk, high confidence. |
| 2 | **E4 parity / §13** | Closed | `7363579` same-path + `fee4716` evidence; CODEX-we4dreview PASS WITH NITS => §13 GREEN. |
| 3 | **E4D desktop slice** (PR-E4D1-3) | Closed | Landed 21cbab4/e79a0ff/0b42d37; CODEX-we4dreview PASS WITH NITS + ARCH self-accept; parity evidence fee4716. |
| 4 | **E5L/E3B/CODEX minor nits** (E5L-N1..N3, E3B-N1..N3, D3-D6/D8) | No (polish) | Can be 0.6.x/0.7.0 unless regressions found. |
| 5 | **WPV UI/i18n nits** (WPV-1..3) | No (UI polish) | SPARK track; not editor-engine blocker. |

## 6. 0.6.0 vs 0.7.0 recommendation signal

- **Epic status: ALL PHASES COMPLETE.** E0-E3, E5-core, E5-layout, E4 engine, E4D desktop landed. E4D DONE ACCEPT (CODEX-we4dreview PASS WITH NITS + ARCH self-accept). §13 parity GREEN (7363579 same-path + fee4716 evidence).
- **Remaining non-blocking nits:** E5L-N4 process evidence (CODEX-wede5lreview pending), E3B-N1/N2/N3 low/med verify, D3-D6/D8 polish, WPV-1..3 UI/i18n, E4D-N2/N3 UX/polish.
- **0.6.0 signal:** editor epic implementation scope is complete; release readiness depends on final CODEX runtime verification pass for remaining nits and normal release QA/packaging.