# NexusVL Editor Implementation — Master Index

Technical index for the NexusVL editor/export epic (E0–E5).  
For product/priority view see [ROADMAP-EDITOR.md](./ROADMAP-EDITOR.md). This document is the implementation/status index: phases, contracts, specs, impl specs, acceptance checklists, reviews, and open nit tracker.

**Last updated:** 2026-12-02  
**Master baseline:** `c5f7329` (`editor E3-A: annotations/captions data path + E0 review nits (N1/N2/F1/D7)`)  
**Scope:** NexusVL recorder/editor export engine in `crates/nexusvl-editor-engine` + desktop/Tauri integration points. Export truth is engine/ffmpeg (or GPU compositor when enabled), not webview preview.

## 1. Phase status

| Phase | Scope | Status | Master / artifact | Key commits | Primary spec | Impl spec | Accept checklist | Review |
|---|---|---:|---|---|---|---|---|---|
| E0 | Contract/schema, R4 compat, timeline, ffmpeg filter export scaffold, CanvasLayoutTransform, C1-C5 | **Done (ACCEPT WITH NITS)** | `ff4b7d9` | `ff4b7d9` | [ARCH-wrece0spec.md](./ARCH-wrece0spec.md) | - | [ARCH-wede0accept.md](./ARCH-wede0accept.md) | [CODEX-wede0review.md](../../../reports/CODEX-wede0review.md) |
| E1 | Headless export: trim/concat, screen fit/pad, ASS annotations burn, camera PiP, audio policy, CLI/export report | **Done (ACCEPT)** | `519d38a` | `519d38a` | [ARCH-wreceditor.md](./ARCH-wreceditor.md), E0/E1 sections | - | [ARCH-wede1accept.md](../../../reports/ARCH-wede1accept.md) | [CODEX-wede1e5review.md](../../../reports/CODEX-wede1e5review.md) |
| E2 | Cursor smoothing/pulses/sprites + auto/manual zoom, cursor overlay, zoompan, segment remap | **Done (ACCEPT WITH NITS)** | `10f4e6d` | `10f4e6d` | [ARCH-wrece2spec.md](./ARCH-wrece2spec.md) | - | [ARCH-wede2accept.md](../../../reports/ARCH-wede2accept.md) | [CODEX-wede2review.md](../../../reports/CODEX-wede2review.md) |
| E3-A | Annotations loader/layout, captions SRT/ASS import/normalize/remap/ASS write, subtitles burn, report captions, CLI captions import, N1/N2/F1/D7 fixes | **Done (ACCEPT WITH NITS, E3-A scope only)** | `c5f7329` | `c5f7329` | [ARCH-wrece3spec.md](./ARCH-wrece3spec.md) | [ARCH-wede3implspec.md](../../../reports/ARCH-wede3implspec.md), [ARCH-wede3bdelta.md](../../../reports/ARCH-wede3bdelta.md) | [ARCH-wede3accept.md](../../../reports/ARCH-wede3accept.md) | [ARCH-wede3aaccept.md](../../../reports/ARCH-wede3aaccept.md) (ARCH self-check; CODEX review pending) |
| E3-B | wgpu offscreen compositor, glyphon text, shape rendering, GPU export integration, fallback/parity tests | **In progress / planned** | not landed as full E3-B | - | [ARCH-wrece3spec.md](./ARCH-wrece3spec.md) | [ARCH-wede3implspec.md](../../../reports/ARCH-wede3implspec.md) PR-E3B/C/D + [ARCH-wede3bdelta.md](../../../reports/ARCH-wede3bdelta.md) | [ARCH-wede3accept.md](../../../reports/ARCH-wede3accept.md) | pending |
| E5-core | Export presets, encoder probe, export job lifecycle/cancel/retry, metadata/thumbnail, C4 report shape | **Done (ACCEPT WITH NITS, core scope)** | `30d4dd4` | `30d4dd4` | [ARCH-wrece5spec.md](./ARCH-wrece5spec.md) | - | [ARCH-wede5accept.md](../../../reports/ARCH-wede5accept.md) | [ARCH-wede5coreaccept.md](../../../reports/ARCH-wede5coreaccept.md), [CODEX-wede1e5review.md](../../../reports/CODEX-wede1e5review.md) |
| E5-layout | C3 layoutTemplate precedence, camera layout hint/slot, social aspect/safe layouts, preset->real layout wiring | **Planned (last epic feature phase)** | not landed | - | [ARCH-wrece5spec.md](./ARCH-wrece5spec.md) §layout/social, [ARCH-wrece0spec.md](./ARCH-wrece0spec.md) C3/HIGH-3 | [ARCH-wede5layoutspec.md](../../../reports/ARCH-wede5layoutspec.md) | [ARCH-wede5accept.md](../../../reports/ARCH-wede5accept.md) | pending |
| E4 | Live preview parity: PreviewSession/PlaybackClock/DecodeScheduler/FrameCache/PreviewSurface, Tauri native wgpu surface, bitmap fallback debug-only | **Planned** | not landed | - | [ARCH-wrece4spec.md](./ARCH-wrece4spec.md) | [ARCH-wede4implspec.md](../../../reports/ARCH-wede4implspec.md) | [ARCH-wede4accept.md](../../../reports/ARCH-wede4accept.md) | pending |

## 2. Recommended execution order

From [ARCH-wefinalconsistency.md](../../../reports/ARCH-wefinalconsistency.md), adjusted for E3-A/N1/N2/F1/D7 landing:

| Order | Work | Gate | Rationale |
|---:|---|---|---|
| 1 | **E3-B** (GPU compositor) | N1 fixed in c5f7329; E2 stable | Completes E3; provides GpuCompositor for E4 parity. |
| 2 | **E5-layout/social** | E5-core done; E3 export integration stable; preserve N1 rev semantics | Closes D1/D2/C3; touches export/scene/layout heavily. |
| 3 | **E4 live preview parity** | E3 compositor landed; E5-layout stable; N1 stable rev | Highest integration risk; needs stable pixel/layout/compositor contracts. |

Parallelism: E3-B data-independent subwork can proceed carefully; avoid parallel edits in `export.rs`, `scene.rs`, `layout.rs`, `document.rs` during E3-P4/E5-layout. E4 engine-side clock/cache/config can prototype behind traits, but Gpu<->Gpu parity acceptance waits for E3+layout stability.

## 3. Contract invariants (must preserve)

| Contract | Source | Notes |
|---|---|---|
| C1 `render.mode` canonical | E0.10/E3 | `render.mode > legacy burnMode`; mismatch warning. E3-A applied to captions/annotations. |
| C2 legacy+canon keys | E0.10 | Canon wins. D7 fixed in c5f7329 for export preset/speed keys via `ExportSettingsWire` custom Deserialize with `legacy_conflicts`. |
| C3 `layoutTemplate` precedence | E0.10/E5 | Template owns camera slot; `camera.layout` hint only when slot null; explicit ignored `camera.layout` warns. **Not implemented in pixels yet** (D1). |
| C4 ExportReport canonical | E0.7/E3/E5 | Single report with renderer/encoder/layout/annotations/captions/metadata/thumbnail/fallbacks/warnings/command. |
| C5 `document_rev` | E0.6 | SHA-256 of pixel-affecting effective inputs; excludes encode-only/preview-only. N1 fixed in c5f7329: preset writeback stable. |
| HIGH-1 parity | E0.7/E3/E4 | GpuCompositor is reference; FfmpegFilter Approximate; Gpu preview compared to Gpu export, not to ffmpeg filter. |
| HIGH-2 trait contracts | E0.8/E3/E4 | `TimelineResolver`, `Compositor`, `AssetContext` shared; no duplicate scene/time-map logic. |
| HIGH-3 CanvasLayoutTransform | E0.9/E2/E3/E5 | Annotations screen-content, captions output-canvas, cursor samples captureRect. Layout changes content_rect. |
| E0.10 rule 3 | E0.10 | Legacy/canonical duplicate keys: canon wins, conflict recorded/warned (no hard duplicate-field error). |

## 4. Specs / impl specs / checklists / reviews

### Canonical specs (repo docs)

- [ARCH-wreceditor.md](./ARCH-wreceditor.md) — editor epic overview / E1-E5 framing.
- [ARCH-wrece0spec.md](./ARCH-wrece0spec.md) — E0 contracts, C1-C5, HIGH-1..3.
- [ARCH-wrece2spec.md](./ARCH-wrece2spec.md) — E2 cursor+zoom.
- [ARCH-wrece3spec.md](./ARCH-wrece3spec.md) — E3 annotations/captions GPU compositor.
- [ARCH-wrece4spec.md](./ARCH-wrece4spec.md) — E4 live preview parity.
- [ARCH-wrece5spec.md](./ARCH-wrece5spec.md) — E5 export presets/job/polish/layout.

### Implementation specs (reports)

- [ARCH-wede3implspec.md](../../../reports/ARCH-wede3implspec.md) — E3 DEVIN impl spec (PR-E3A-D).
- [ARCH-wede3bdelta.md](../../../reports/ARCH-wede3bdelta.md) — E3-B delta after E3-A accept (feature matrix, HIGH-3 gate, N1 guard, no double-burn, evidence).
- [ARCH-wede4implspec.md](../../../reports/ARCH-wede4implspec.md) — E4 DEVIN impl spec (N1 P0, preview session/cache/surface).
- [ARCH-wede5layoutspec.md](../../../reports/ARCH-wede5layoutspec.md) — E5-layout/social DEVIN impl spec (C3, aspects, safe margins, preset wiring).

### Acceptance checklists

- [ARCH-wede0accept.md](./ARCH-wede0accept.md) / [report copy](../../../reports/ARCH-wede0accept.md)
- [ARCH-wede1accept.md](../../../reports/ARCH-wede1accept.md)
- [ARCH-wede2accept.md](../../../reports/ARCH-wede2accept.md)
- [ARCH-wede3accept.md](../../../reports/ARCH-wede3accept.md)
- [ARCH-wede4accept.md](../../../reports/ARCH-wede4accept.md)
- [ARCH-wede5accept.md](../../../reports/ARCH-wede5accept.md)
- [ARCH-wede5coreaccept.md](../../../reports/ARCH-wede5coreaccept.md) — E5-core subset self-check.

### Reviews / audits

- [CODEX-wede0review.md](../../../reports/CODEX-wede0review.md) — E0 review (N1-N9).
- [CODEX-wede1e5review.md](../../../reports/CODEX-wede1e5review.md) — E1+E5-core review (F1, D3-D8 status).
- [CODEX-wede2review.md](../../../reports/CODEX-wede2review.md) — E2 review (crop coord MED, F1/D7 still live at review baseline).
- [ARCH-wede3aaccept.md](../../../reports/ARCH-wede3aaccept.md) — E3-A read-only self-check.
- [ARCH-wefinalconsistency.md](../../../reports/ARCH-wefinalconsistency.md) — cross-epic consistency audit.

## 5. Unified nit / issue tracker

Status legend: **OPEN** not fixed; **PARTIAL** mitigated/limited; **CLOSED/FIXED** resolved (with evidence); **BLOCKER** blocks dependent phase acceptance.

| ID | Source | Sev | Phase/Area | What | Blocker? | Status | Notes |
|---|---|---:|---|---|---:|---|---|
| N1 | CODEX E0 | MED | E0/E4 rev | `document_rev` unstable under preset writeback. | Was blocker for E4 cache | **FIXED in c5f7329** (E3-A) | `RenderDocument::revision()` hashes effective resolved layout/canvas/fps; export reports same rev; unit+e2e regressions added. Keep guard for E5-layout/E4. |
| N2 | CODEX E0 | MED | annotations loader | Export raw `AnnotationDocument` parse vs validate legacy `from_legacy`; divergent behavior. | No | **FIXED in c5f7329** | Shared `annotations::load` used by contract+export. |
| N3 | CODEX E0 | LOW | E5-layout/C3 | `layoutTemplate -> camera` documented, not wired in pixels. | Full E5 | OPEN | E5-layout scope (D1). |
| N4 | CODEX E0 | LOW | E2/E3/E5 layout | `CanvasLayoutTransform` exists but ffmpeg export not fully routed through it in all paths. | No for E0/E1 | PARTIAL | E2 base path ok; crop/HIGH-3 completeness remains. Verify in E3-B/E5-layout. |
| N5 | CODEX E0 | LOW | process | E0 commit touched recorder cursor/pipeline outside editor-engine boundary. | No | CLOSED (process nit) | Avoid in future. |
| N6 | CODEX E0 | LOW | tests | e2e `#[ignore]` + early return can mask missing ffmpeg. | No | OPEN | Prefer explicit panic/skip reason under ignored run. |
| N7 | CODEX E0 | LOW | docs | `document.rs` comment said FNV-1a/64; impl is SHA-256. | No | OPEN | Fix comment. |
| N8 | CODEX E0 | LOW | cargo features | `headless` feature declared but not cfg-gated. | No | OPEN | Gate or document. |
| N9 | CODEX E0 | LOW | handoff/docs | DEVIN E0 report inaccuracies. | No | OPEN | Update handoff/report language. |
| F1 | CODEX E1/E5 | MED | E5-core job | Sticky cancel token: retry after cancel stayed Cancelled. | Job retry UX | **FIXED in c5f7329** | `ExportJob::retry()` installs fresh cancel token; unit+e2e regressions added. |
| D1 | ARCH E5-core | HIGH (full E5) | E5-layout | C3 layoutTemplate precedence not implemented. | Full E5 acceptance | OPEN | E5-layout main scope. |
| D2 | ARCH E5-core | HIGH (full E5) | E5-layout | Social aspect/safe layouts not applied; preset layout not wired to actual scene/export. | Full E5 acceptance | OPEN | E5-layout main scope. |
| D3 | ARCH/CODEX E5 | MED | E5 report | ExportReport missing `jobId`; layout.template default naming `screen-fit` vs spec `screen-center`; `RenderReport` alias present. | No | OPEN/PARTIAL | Keep compatible while aligning. |
| D4 | ARCH/CODEX E5 | MED | E5 job/progress | 500ms/N-frame progress cadence not explicitly enforced. | No | PARTIAL | ffmpeg throttles de-facto. |
| D5 | ARCH/CODEX E5 | MED | E5 encoder retry | Pinned known-good encoder not implemented; re-probes. | No | PARTIAL (accepted CORE) | Document behavior. |
| D6 | ARCH/CODEX E5 | LOW | E5 job failure | Failure gives job.error string, not structured ExportReport/stage/stderrTail. | No | OPEN | UX/CLI parity. |
| D7 | ARCH/CODEX E5 | LOW/MED | C2 aliases | Legacy+canon export keys could hard-error on duplicate field; not canon-wins+warning. | Contract clarity | **FIXED in c5f7329** | `ExportSettingsWire` custom Deserialize, canon wins, `legacy_conflicts` recorded; tests added. Monitor other C2/C1 pairs. |
| D8 | ARCH/CODEX E5 | LOW | thumbnail | `THUMB_TIMEOUT` dead_code/unused; no timeout. | No | OPEN | Implement or remove. |
| E2-CROP | CODEX E2 | MED | E2 cursor/layout | `cursor_norm_to_canvas` ignores `screen.crop` / capture-vs-crop mapping; cursor can render when outside cropped visible area. | No for default no-crop path; **YES before crop-aware editor correctness** | OPEN | CODEX reproduced at 3065bcb: RGB diff 154px when cursor should be outside crop. Fix in follow-up with regression test. |
| E2-PAD | CODEX E2 | LOW | E2 zoom | `padding_px` validated/sanitized but not applied in bounds/follow. | No | OPEN | Apply or mark reserved. |

## 6. Active implementation notes

- **E3-B spec delta active:** use [ARCH-wede3bdelta.md](../../../reports/ARCH-wede3bdelta.md) alongside E3 impl spec. Key deltas: no `captions-import` cargo feature; reuse E3-A data path; HIGH-3 layout parity gate; N1 rev-stability guard; no double-burn; evidence matrix.
- **E5-layout before E4:** layout/template/aspect semantics must stabilize before preview parity acceptance.
- **Dirty worktree warning:** `D:\nexus\captae-nexus` has unrelated dirty/untracked changes; do not revert or stage them with editor-epic work.
- **Report delivery contract:** for Nexus farm tasks, reports go to `D:\nexus\reports\` + `D:\Temp\reports\`, same SHA-256, then `nx send t1` + `nx keys t1 enter`.

## 7. Quick reference paths

```text
docs/recorder/EDITOR-IMPLEMENTATION.md      # this file
docs/recorder/ROADMAP-EDITOR.md             # product-facing roadmap
docs/recorder/ARCH-wrece{0,2,3,4,5}spec.md  # canonical phase specs
reports/ARCH-wede{0..5}accept.md            # acceptance checklists
reports/ARCH-wede3implspec.md               # E3 impl spec
reports/ARCH-wede3bdelta.md                 # E3-B delta
reports/ARCH-wede4implspec.md               # E4 impl spec
reports/ARCH-wede5layoutspec.md             # E5-layout impl spec
reports/CODEX-wede{0,1e5,2}review.md        # CODEX reviews
reports/ARCH-wefinalconsistency.md          # final cross-epic consistency
```