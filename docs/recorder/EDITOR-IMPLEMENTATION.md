# NexusVL Editor Implementation — Master Index

Technical index for the NexusVL editor/export epic (E0–E5).  
For product/priority view see [ROADMAP-EDITOR.md](./ROADMAP-EDITOR.md). This document is the implementation/status index: phases, contracts, specs, impl specs, acceptance checklists, reviews, and open nit tracker.

**Last updated:** 2026-12-02 (W-ED-STATUS-SYNC)  
**Master baseline:** `698a544` (`feat(editor-engine): E5-layout/social — templates, aspects, C3 precedence`, W-ED-E5L-IMPL) — последний editor-engine коммит; `66f5dd8` docs/licenses above it; E3-B `480e109`/`35b7e18`, E3-A `c5f7329` ниже по истории.  
**Scope:** NexusVL recorder/editor export engine in `crates/nexusvl-editor-engine` + desktop/Tauri integration points. Export truth is engine/ffmpeg (or GPU compositor when enabled), not webview preview.

**Параллельные (non-engine) треки UI:** плеер/правка — **завершено** (`6dc6e65..1699b6b` + CODEX-фиксы `105fd45`); annotations UI + annotated export — **завершено** (`f689a14`, `d5ad410`). Не editor-engine, отдельный webview-слой. См. §7.

## 1. Phase status

| Phase | Scope | Status | Master / artifact | Key commits | Primary spec | Impl spec | Accept checklist | Review |
|---|---|---:|---|---|---|---|---|---|
| E0 | Contract/schema, R4 compat, timeline, ffmpeg filter export scaffold, CanvasLayoutTransform, C1-C5 | **Done (ACCEPT WITH NITS)** | `ff4b7d9` | `ff4b7d9` | [ARCH-wrece0spec.md](./ARCH-wrece0spec.md) | - | [ARCH-wede0accept.md](./ARCH-wede0accept.md) | [CODEX-wede0review.md](../../../reports/CODEX-wede0review.md) |
| E1 | Headless export: trim/concat, screen fit/pad, ASS annotations burn, camera PiP, audio policy, CLI/export report | **Done (ACCEPT)** | `519d38a` | `519d38a` | [ARCH-wreceditor.md](./ARCH-wreceditor.md), E0/E1 sections | - | [ARCH-wede1accept.md](../../../reports/ARCH-wede1accept.md) | [CODEX-wede1e5review.md](../../../reports/CODEX-wede1e5review.md) |
| E2 | Cursor smoothing/pulses/sprites + auto/manual zoom, cursor overlay, zoompan, segment remap | **Done (ACCEPT WITH NITS)** | `10f4e6d` | `10f4e6d` | [ARCH-wrece2spec.md](./ARCH-wrece2spec.md) | - | [ARCH-wede2accept.md](../../../reports/ARCH-wede2accept.md) | [CODEX-wede2review.md](../../../reports/CODEX-wede2review.md) |
| E3-A | Annotations loader/layout, captions SRT/ASS import/normalize/remap/ASS write, subtitles burn, report captions, CLI captions import, N1/N2/F1/D7 fixes | **Done (ACCEPT WITH NITS, E3-A scope only)** | `c5f7329` + review fixes in `35b7e18` | `c5f7329` (base), `35b7e18` (CODEX review fixes: HIGH letterbox coords, MED-1 fallback panic, MED-2 ass_color multibyte panic, MED-3 ASS-injection sanitize) | [ARCH-wrece3spec.md](./ARCH-wrece3spec.md) | [ARCH-wede3implspec.md](../../../reports/ARCH-wede3implspec.md), [ARCH-wede3bdelta.md](../../../reports/ARCH-wede3bdelta.md) | [ARCH-wede3accept.md](../../../reports/ARCH-wede3accept.md) | [ARCH-wede3aaccept.md](../../../reports/ARCH-wede3aaccept.md) (ARCH self-check) |
| E3-B | wgpu offscreen compositor, glyphon text, shape rendering, GPU export integration, fallback/parity tests | **Done (ACCEPT WITH NITS)** | `480e109` (cont) / `35b7e18` (base) | `480e109`, `35b7e18` | [ARCH-wrece3spec.md](./ARCH-wrece3spec.md) | [ARCH-wede3implspec.md](../../../reports/ARCH-wede3implspec.md) PR-E3B/C/D + [ARCH-wede3bdelta.md](../../../reports/ARCH-wede3bdelta.md) | [ARCH-wede3accept.md](../../../reports/ARCH-wede3accept.md) | [CODEX-wede3breview.md](../../../reports/CODEX-wede3breview.md) ACCEPT WITH NITS; [ARCH-wede3bacceptrun.md](../../../reports/ARCH-wede3bacceptrun.md) ACCEPT WITH NITS |
| E5-core | Export presets, encoder probe, export job lifecycle/cancel/retry, metadata/thumbnail, C4 report shape | **Done (ACCEPT WITH NITS, core scope)** | `30d4dd4` | `30d4dd4` | [ARCH-wrece5spec.md](./ARCH-wrece5spec.md) | - | [ARCH-wede5accept.md](../../../reports/ARCH-wede5accept.md) | [ARCH-wede5coreaccept.md](../../../reports/ARCH-wede5coreaccept.md), [CODEX-wede1e5review.md](../../../reports/CODEX-wede1e5review.md) |
| E5-layout | C3 layoutTemplate precedence, camera layout hint/slot, social aspect/safe layouts, preset->real layout wiring | **Landed (ARCH self-accept ACCEPT WITH NITS; CODEX review pending)** | `698a544` | `698a544` | [ARCH-wrece5spec.md](./ARCH-wrece5spec.md) §layout/social, [ARCH-wrece0spec.md](./ARCH-wrece0spec.md) C3/HIGH-3 | [ARCH-wede5layoutspec.md](../../../reports/ARCH-wede5layoutspec.md) | [ARCH-wede5laccept.md](../../../reports/ARCH-wede5laccept.md) | [ARCH-wede5lacc.md](../../../reports/ARCH-wede5lacc.md) ARCH self-accept WITH NITS; CODEX-wede5lreview pending |
| E4 | Live preview parity: PreviewSession/PlaybackClock/DecodeScheduler/FrameCache/PreviewSurface, Tauri native wgpu surface, bitmap fallback debug-only | **Engine done (ACCEPT WITH NITS); §13 same-path fixed in 7363579, parity GREEN pending CODEX verify** | `6c41b17..72f10a1`, `7363579` | `6c41b17`,`88eaaac`,`067e678`,`c348a85`,`72f10a1`,`7363579` | [ARCH-wrece4spec.md](./ARCH-wrece4spec.md) | [ARCH-wede4implspec.md](../../../reports/ARCH-wede4implspec.md), [ARCH-wede4brief.md](../../../reports/ARCH-wede4brief.md), [ARCH-we4addendum.md](../../../reports/ARCH-we4addendum.md) | [ARCH-wede4accept.md](../../../reports/ARCH-wede4accept.md) (+§13 delta) | ARCH-wede4acc (engine, parity NOT GREEN at time of check); CODEX-we4review PASS WITH NITS; `7363579` fixes E4-N1 hot path — CODEX verify pending |

## 2. Recommended execution order

From [ARCH-wefinalconsistency.md](../../../reports/ARCH-wefinalconsistency.md), adjusted for E3-A/N1/N2/F1/D7 landing:

| Order | Work | Gate | Rationale |
|---:|---|---|---|
| 1 | **E3-B** (GPU compositor) | **Done (ACCEPT WITH NITS)** | Landed 480e109/35b7e18; CODEX+ARCH accept. Nits tracked (E3B-N1..N4). |
| 2 | **E5-layout/social** | **Landed; ARCH self-accept WITH NITS, CODEX pending** | 698a544 landed; closes D1/D2/C3 core wiring. E5L nits tracked (E5L-N1..N4), none block E4. |
| 3 | **E4 live preview parity** | **Engine done; parity GREEN pending CODEX verify** | E4 engine landed 6c41b17..72f10a1; `7363579` fixes E4-N1 (export overlay via Compositor trait/GpuOverlayCompositor, identity check, parity by construction). §13 same-path requirement satisfied in code; parity acceptance can go GREEN after CODEX verify (W-NITS-REVIEW-1). Desktop binding E4D still pending. |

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

Last consolidated: 2026-12-02 (ARCH W-NITS-CONSOLIDATE; sources: ARCH-wede3bacceptrun, CODEX-wpvverify, CODEX-wede2review, EDITOR-IMPLEMENTATION baseline).

| ID | Source | Sev | Phase/Area | What | Blocker? | Status | Notes / Owner suggestion |
|---|---|---:|---|---|---:|---|---|
| N1 | CODEX E0 | MED | E0/E4 rev | `document_rev` unstable under preset writeback. | Was blocker for E4 cache | **FIXED in c5f7329** (E3-A) | `RenderDocument::revision()` hashes effective resolved layout/canvas/fps; export reports same rev; unit+e2e regressions added. Owner: DEVIN/ARCH keep guard for E5-layout/E4. |
| N2 | CODEX E0 | MED | annotations loader | Export raw `AnnotationDocument` parse vs validate legacy `from_legacy`; divergent behavior. | No | **FIXED in c5f7329** | Shared `annotations::load` used by contract+export. Owner: n/a. |
| N3 | CODEX E0 | LOW | E5-layout/C3 | `layoutTemplate -> camera` documented, not wired in pixels. | Full E5 | **OPEN** | E5-layout scope (D1). Owner: DEVIN W-ED-E5LAYOUT. |
| N4 | CODEX E0 | LOW | E2/E3/E5 layout | `CanvasLayoutTransform` exists but ffmpeg export not fully routed through it in all paths. | No for E0/E1 | **PARTIAL** (improved) | `35b7e18`: annotation ASS path maps content-normalized coords via `to_canvas_space`; cursor sprite/pulse/zoom-follow routed through `crop_rect`/`cursor_content_norm`. E5-layout still to route all paths. Owner: DEVIN E5-layout; CODEX verify parity. |
| N5 | CODEX E0 | LOW | process | E0 commit touched recorder cursor/pipeline outside editor-engine boundary. | No | **CLOSED** (process nit) | Avoid in future. Owner: process. |
| N6 | CODEX E0 | LOW | tests | e2e `#[ignore]` + early return can mask missing ffmpeg. | No | **OPEN** | Prefer explicit panic/skip reason under ignored run. Owner: DEVIN when touching e2e. |
| N7 | CODEX E0 | LOW | docs | `document.rs` comment said FNV-1a/64; impl is SHA-256. | No | **OPEN** | Fix comment. Owner: DEVIN/docs quick fix. |
| N8 | CODEX E0 | LOW | cargo features | `headless` feature declared but not cfg-gated. | No | **OPEN** | Gate or document. Owner: DEVIN. |
| N9 | CODEX E0 | LOW | handoff/docs | DEVIN E0 report inaccuracies. | No | **OPEN** | Update handoff/report language. Owner: DEVIN. |
| E3A-R | CODEX E3-A | HIGH/MED | E3-A | CODEX E3-A review: HIGH (annotation ASS coords in canvas space -> letterbox shift), MED-1 (`fallback=gpu_compositor` `unreachable!()` panic), MED-2 (multibyte panic slicing `ass_color`), MED-3 (ASS field-injection via font/style names). | Full E3-A acceptance | **FIXED in 35b7e18** | HIGH: `to_canvas_space`; MED-1: coerce to `ass_overlay` + `FallbackEntry` + warning; MED-2: ASCII-hex validate on bytes; MED-3: sanitize fontFamily/style for ASS. Owner: CODEX recheck on E3-B pass. |
| F1 | CODEX E1/E5 | MED | E5-core job | Sticky cancel token: retry after cancel stayed Cancelled. | Job retry UX | **FIXED in c5f7329** | `ExportJob::retry()` installs fresh cancel token; unit+e2e regressions added. Owner: n/a. |
| D1 | ARCH E5-core | HIGH (full E5) | E5-layout | C3 layoutTemplate precedence not implemented. | Full E5 acceptance | **OPEN** | E5-layout main scope. Owner: DEVIN W-ED-E5LAYOUT. |
| D2 | ARCH E5-core | HIGH (full E5) | E5-layout | Social aspect/safe layouts not applied; preset layout not wired to actual scene/export. | Full E5 acceptance | **OPEN** | E5-layout main scope. Owner: DEVIN W-ED-E5LAYOUT. |
| D3 | ARCH/CODEX E5 | MED | E5 report | ExportReport missing `jobId`; layout.template default naming `screen-fit` vs spec `screen-center`; `RenderReport` alias present. | No | **OPEN/PARTIAL** | Keep compatible while aligning. Owner: DEVIN E5 follow-up; align with C4 without breaking consumers. |
| D4 | ARCH/CODEX E5 | MED | E5 job/progress | 500ms/N-frame progress cadence not explicitly enforced. | No | **PARTIAL** | ffmpeg throttles de-facto. Owner: DEVIN/SPARK if UX needs deterministic cadence. |
| D5 | ARCH/CODEX E5 | MED | E5 encoder retry | Pinned known-good encoder not implemented; re-probes. | No | **PARTIAL** (accepted CORE) | Document behavior. Owner: DEVIN E5 polish; low risk. |
| D6 | ARCH/CODEX E5 | LOW | E5 job failure | Failure gives job.error string, not structured ExportReport/stage/stderrTail. | No | **OPEN** | UX/CLI parity. Owner: DEVIN E5 polish. |
| D7 | ARCH/CODEX E5 | LOW/MED | C2 aliases | Legacy+canon export keys could hard-error on duplicate field; not canon-wins+warning. | Contract clarity | **FIXED in c5f7329** | `ExportSettingsWire` custom Deserialize, canon wins, `legacy_conflicts` recorded; tests added. Owner: monitor other C2/C1 pairs. |
| D8 | ARCH/CODEX E5 | LOW | thumbnail | `THUMB_TIMEOUT` dead_code/unused; no timeout. | No | **OPEN** | Implement or remove. Owner: DEVIN E5 polish. |
| E2-CROP | CODEX E2 | MED | E2 cursor/layout | `cursor_norm_to_canvas` ignores `screen.crop` / capture-vs-crop mapping; cursor can render when outside cropped visible area. | Was YES before crop-aware correctness | **FIXED in 35b7e18 + bb8b875** | `CanvasLayoutTransform.crop_rect` + `cursor_in_view`/`cursor_content_norm`; sprite, click pulses, and zoom auto-follow hide off-crop samples and remap inside ones into crop space. Regression tests. Owner: CODEX verify in E4 parity smokes. |
| E2-PAD | CODEX E2 | LOW | E2 zoom | `padding_px` validated/sanitized but not applied in bounds/follow. | No | **FIXED in bb8b875** | Solved ZoomFrames re-clamped via `bounds::apply_edge_padding` (normalized edge padding derived from screen_rect px). Regression test. Owner: n/a (closed). |
| E3B-N1 | ARCH E3B accept-run | NIT | E3-B/report | `GpuOverlayCompositor::parity_grade()` returns `Exact` (overlay ref) while export report sets `RendererInfo.parity_grade=Approximate` (conservative). Defensible but wording can confuse consumers. | No | **OPEN** | Document/export-report wording alignment; do not claim GPU-vs-ASS exact parity. Owner: DEVIN small doc/comment fix; CODEX confirm semantics. |
| E3B-N2 | ARCH E3B accept-run | MED (verify) | E3-B/CODEX E3A review | M2/M3 from CODEX-wede3areview not exhaustively re-audited by name in read-only run; M1/H1 markers present. | No (verify before final E3 signoff) | **PARTIAL** | Recheck M2/M3 against CODEX-wede3areview items with code pointers/tests. Owner: CODEX review pass. |
| E3B-N3 | ARCH E3B accept-run | LOW | E3-B licenses/D6 | wgpu/glyphon/cosmic-text/fontdb transitive notice completeness quick recheck advisable before release packaging. | No | **OPEN** | Regenerate/inspect license artifacts when E3 ships in release build. Owner: DEVIN before release packaging. |
| E3B-N4 | CODEX wede3breview | NIT | E3-B/GPU hot path | `GpuOverlayCompositor` (HIGH-2 `Compositor` trait impl) was not used in export hot path (export ran `gpu_overlay::render_overlay`→`frame_prims`→`GpuOverlay`). | No | **FIXED in 7363579, pending CODEX verify** | `7363579` routes export overlay through Compositor trait/GpuOverlayCompositor with identity check (parity by construction). CODEX verify in W-NITS-REVIEW-1 before marking parity GREEN. Pixel-level GPU↔ASS diff still optional diagnostic (E3B-N1 wording). Owner: CODEX verify. |
| WPV-1 | CODEX wpvverify | MED | Player/Editor UI i18n | ru `Open video` / `Open in player` not translated (English shown to ru users). | No | **OPEN** | Add ru translations in webview i18n. Owner: SPARK (UI track). |
| WPV-2 | CODEX wpvverify | MED | Player/Editor UI i18n | Orphan `"Open asset"` (en-only, quoted) / `Screen · live preview` exchange mismatch (ru-only/en-only orphan keys). | No | **OPEN** | Remove orphan `"\"Open asset\""`; align `Open asset` / `Screen · live preview` keys across locales. Owner: SPARK (UI track). |
| WPV-3 | CODEX wpvverify | LOW | Annotations UI/API | `recorder_project_annotations_get` maps Highlight/Arrow to `"text"` (`_=>"text"`), lossy vs canonical `to_legacy` box degradation. | No | **OPEN** | Map Highlight/Arrow to `"box"` for parity with `to_legacy`, or explicitly document "text" degradation in UI contract. Owner: SPARK/DEVIN small fix. |
| E5L-N1 | ARCH wede5lacc | LOW (doc/semantics) | E5-layout canvas/aspect | Aspect-only anchor rule may keep one doc dimension and derive other (can exceed doc box for extreme source aspect). Deterministic/N1-stable, but UX/preset expectation needs explicit doc note; confirm common 16:9 source -> 9:16 behavior. | No (does not block E4) | **OPEN** | 0.6.0 polish/docs. Owner: DEVIN-post-E4; CODEX confirm during wede5lreview. |
| E5L-N2 | ARCH wede5lacc | LOW (verify) | E5-layout C3 parse | `layout_explicit` round-trip/unknown-default behavior across all camera deserialization paths should be verified. | No (does not block E4) | **OPEN** | 0.6.0 polish/verify. Owner: DEVIN-post-E4; CODEX wede5lreview. |
| E5L-N3 | ARCH wede5lacc | LOW (verify) | E5-layout safe margin/fill_crop | Confirm `safeMarginPct` max 0.2 matches spec/UX; verify `fill_crop` even-dim/yuv420p constraints in crop path. | No (does not block E4) | **OPEN** | 0.6.0 polish/verify. Owner: DEVIN-post-E4. |
| E5L-N4 | ARCH wede5lacc | MED (process gate) | E5-layout evidence | ARCH self-check was read-only; runtime cargo/cli/ffmpeg-gated evidence still required for final accept. | No for E4 start (separate gate) | **OPEN** | CODEX wede5lreview to run: `cargo check/test -p nexusvl-editor-engine`, `--features cli`, `--features cli -- --ignored`. Owner: CODEX. |
| E4D-N1 | ARCH we4dacc | MED (evidence) | E4D parity evidence | Desktop E4D slice has no named path pair + pixel-tolerance parity artifact attached; engine §13 same-path fixed (7363579) pending CODEX verify. | No for desktop transport accept; YES for parity GREEN claim | **OPEN** | CODEX-we4dreview should provide/verify artifact or explicit capability-skip. Owner: CODEX/DEVIN. |
| E4D-N2 | ARCH we4dacc | LOW (UX) | E4D preview surface UX | Native preview opens separate OS window (`nexus-preview`); Editor panel is transport-only and bitmap fallback has no in-pane pixels by design. | No | **OPEN** | Document clearly in UI/help; consider embedded preview follow-up post-0.6.0. Owner: SPARK/DEVIN UX. |
| E4D-N3 | ARCH we4dacc | LOW | E4D desktop tests/polish | No desktop automated lifecycle tests shown; `_dpi` ignored in resize; PreviewPanel locale keys deferred (`tAny`). | No | **OPEN** | 0.6.x polish: add command/registry/pump smoke tests, HiDPI resize handling, i18n keys. Owner: DEVIN/SPARK. |

## 6. Active implementation notes

- **E3-B accepted (WITH NITS):** `480e109`/`35b7e18`, features `wgpu`/`glyphon` OFF by default. CODEX-wede3breview + ARCH-wede3bacceptrun accepted. Follow-up nits E3B-N1..N4 in §5 (N1/N4 relevant to E4 parity path).
- **E5-layout landed (`698a544`):** ARCH self-accept WITH NITS (ARCH-wede5lacc); CODEX-wede5lreview pending. E5L nits in §5 (none block E4).
- **E4 engine done (parity GREEN pending CODEX verify):** E4A-D landed 6c41b17..72f10a1; `7363579` fixes E4-N1 (export overlay via Compositor trait/GpuOverlayCompositor, identity check, parity by construction). §13 same-path requirement satisfied in code; parity acceptance can go GREEN after CODEX verify (W-NITS-REVIEW-1). Desktop binding E4D remains pending (spec/accept ready).
- **Dirty worktree warning:** `D:\nexus\captae-nexus` has unrelated dirty/untracked changes; do not revert or stage them with editor-epic work.
- **Report delivery contract:** for Nexus farm tasks, reports go to `D:\nexus\reports\` + `D:\Temp\reports\`, same SHA-256, then `nx send t1` + `nx keys t1 enter`.

## 7. Parallel UI tracks (non-engine, in `master` unless noted)

These are webview/desktop features layered **on** the engine artifacts; they do not change `nexusvl-editor-engine` phase status.

| Track | Status | Commits | Notes |
|---|---|---|---|
| **Player / in-player editing** | ✅ **DONE** | `6dc6e65` (player + trim + silence-cut) → `1699b6b` (8 commits: `f94c87f` per-track audio, `74ea44e` waveform+silence bands, `1699b6b` mute + precise-cut), + CODEX-фиксы `105fd45` (media src fallback, silence keep shape) | Player page `#/player?asset=ID`: playback/speed/volume/fullscreen, trim in/out→new asset, replace audio, audio-only m4a, silence scan→keep-ranges→remove, mute, waveform. Docs: `docs/PLAYER-GUIDE.md`+`.en.md`. |
| **Annotations UI + annotated export** | ✅ **DONE (база + annotated export)** | `f689a14` (W-ED-ANNOTATIONS-UI), `d5ad410` (annotations + annotated-export) | Панель редактирования аннотаций в `Editor.tsx` (save/delete/Start-End) + команды в `recorder_cmds.rs`; annotated export done. Дальнейший polish у SPARK только если появятся UI-ниты. |

## 8. Licenses (E3 GPU stack)

`scripts/gen-licenses.py` regenerated on `35b7e18` (581 crates; wgpu/glyphon **absent** = correct, off-by-default). Copyleft audit of the wgpu+glyphon subtree (163 crates): **no GPL-only / LGPL / MPL**; only `self_cell 1.3.0` = `Apache-2.0 OR GPL-2.0-only` → used under Apache-2.0. Draft attribution rows for `wgpu 30.0.2`/`glyphon 0.12`/`pollster`/`bytemuck` are HTML-commented in `THIRD_PARTY_NOTICES.md` §2; enabling the feature adds ≈+56 crates (all permissive) — regen then un-comment. Rule recorded in `licenses/README.md`: reject GPL/LGPL/AGPL/SSPL-only crates; accept permissive and "permissive OR copyleft" (elect permissive).

## 9. Quick reference paths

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