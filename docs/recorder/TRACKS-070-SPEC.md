# NexusVL 0.7.0 — Multi-track Montage + GPU Compositor Spec (Consolidated)

**Date:** 2026-12-02  
**Status:** CONSOLIDATED DRAFT (for owner/ARCH review)  
**Owners:** ARCH (spec), DEVIN (engine), CODEX (review/risk), SPARK (UI), ALICE (product/model convergence)  
**Inputs:** `ARCH-w070spec.md`, `DEVIN-w070tracks.md`, `ALICE-w070model.md` (+addenda), `CODEX-w070pre.md`, `SPARK-w070ui.md`, `EDITOR-RETRO.md`, `ROADMAP-0.6.1.md`.

## 0. Executive state

| Item | State | Evidence |
|---|---:|---|
| RenderDocument schema v2 (`tracks.layers[]`) | **LANDED** | `5120121` `feat(editor-engine): RenderDocument schema v2 — tracks.layers[] multi-track model` |
| ClipResolver (v2 layers/clips -> output-timeline mapping) | **LANDED** | `82e8df7` `feat(editor-engine): ClipResolver — v2 layers→clips output-timeline mapping` |
| Export UX quality selector (E4X partial) | **LANDED (UI slice)** | `6da2952` `feat(editor): MP4 export quality selector (E4X export-UX)` |
| CI compile-check for editor-engine preview/wgpu/glyphon features | **LANDED** | `fd34fc1` `ci: compile-check editor-engine preview/wgpu/glyphon features` (closes CODEX R2) |
| E3-B GPU compositor in release default | **OFF by default** | features optional; runbook `docs/Licenses-E3B-ENABLE.md` |
| Multi-track render/export/preview full product | **NOT LANDED** | phases below |

## 1. Decisions (consolidated)

1. **Schema v2, additive migration.** `renderSchemaVersion: 2` is the multi-track contract. v1 remains readable via shim/migration; v1 semantics preserved. Do not silently change v1 meaning.
2. **Layered model, not flat clips.** `tracks.layers[] -> clips[]` (DEVIN/ALICE convergence). Track = z-ordered lane with state; clip = timed media item.
3. **Canonical z-order:** `tracks.layers[]` array order is **bottom -> top in render order**; last enabled visible video/image layer wins overlaps (**upper track has priority**). Fixed semantic slots remain: `background -> screen base -> layers(bottom->top) -> annotations -> captions -> cursor -> camera PiP` (camera topmost media-adjacent; overlays above media). Any future change requires explicit migration/spec bump.
4. **Screen remains dedicated base slot in 0.7.0.** Do not demote screen into "just another layer" yet; it anchors screen_rect/content_transform/zoom/cursor/annotation contracts.
5. **ClipResolver is the v2 timing seam.** Per-clip src<->out mapping; `TimelineResolver`-compatible seam for future composition. `speed != 1.0` schema-allowed but engine must reject/warn structurally until supported (never silent wrong timing).
6. **E4X Export UX is required.** MP4 + quality selection/save-path/i18n/validation; quality selector UI slice already landed (`6da2952`) — remaining gaps tracked in E4X.
7. **E3-B enable is staged, not a flag flip.** License regen + CI matrix + real-window smoke + parity/perf gates before default-on.
8. **Preview parity is product parity.** Export remains truth; preview must match same document_rev/canvas/layout/scene semantics. Cursor/zoom/layer preview gaps are explicit phases, not hidden caveats.

## 2. Data model (schema v2, as landed)

### 2.1 Rust/serde shape (engine contract)

```rust
pub enum ClipSourceKind { Project } // default; "project"
pub struct ClipSource { pub kind: ClipSourceKind, pub file: String } // camelCase json

pub enum LayerKind { Video, Image, Audio } // default Video

pub struct TrackClip {
    pub id: String,
    pub source: ClipSource,           // { kind: "project", file: "broll.mp4" }
    pub src_in_ms: i64,               // default 0
    pub src_out_ms: i64,              // > src_in_ms
    pub timeline_start_ms: i64,       // default 0, output timeline ms
    pub speed: f64,                   // default 1.0; !=1.0 rejected/warned until supported
    // visual clip fields (video/image): transform/crop/opacity as landed
    // audio clip fields: gain_db/muted/fade_in_ms/fade_out_ms as landed/added by schema
}

pub struct TrackLayer {
    pub id: String,
    pub kind: LayerKind,              // default video
    pub name: String,
    pub enabled: bool,                // default true
    pub locked: bool,                 // UI-only edit lock
    pub opacity: f64,                 // 0..1, default 1
    pub blend: String,                // "normal" default
    pub clips: Vec<TrackClip>,
}

pub struct TrackSet {
    pub screen: ScreenTrack,
    pub camera: CameraTrack,
    pub cursor: CursorTrackRef,
    pub annotations: AnnotationTrack,
    pub zoom: ZoomTrack,
    pub captions: CaptionTrack,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<TrackLayer>,     // v2 multi-track
}
```

> Note: field-level details above reflect the landed v2 shape inspected in `crates/nexusvl-editor-engine/src/document.rs` (5120121) plus planned audio fields where already discussed; implementation PRs must keep serde camelCase/snake_case exactly as landed.

### 2.2 v1 JSON example (legacy, still valid)

```json
{
  "renderSchemaVersion": 1,
  "source": { "screen": "screen.mp4", "camera": "camera.mp4" },
  "canvas": { "width": 1920, "height": 1080, "fps": 30, "background": "#000000" },
  "timeline": {
    "durationMs": 12000,
    "segments": [{ "id": "seg1", "startMs": 0, "endMs": 12000, "enabled": true }]
  },
  "tracks": {
    "screen": { "enabled": true, "transform": { "x": 0, "y": 0, "w": -1, "h": -1 }, "opacity": 1.0 },
    "camera": { "enabled": true, "layout": "bottom_right", "offsetMs": 0 },
    "cursor": { "enabled": true },
    "annotations": { "enabled": true, "render": { "mode": "burn" } },
    "zoom": { "enabled": false },
    "captions": { "enabled": false }
  },
  "export": { "quality": "balanced", "container": "mp4", "videoCodec": "h264" }
}
```

### 2.3 v2 JSON example (multi-track)

```json
{
  "renderSchemaVersion": 2,
  "source": { "screen": "screen.mp4", "camera": "camera.mp4", "audio": "mic.wav" },
  "canvas": { "width": 1920, "height": 1080, "fps": 30, "background": "#000000" },
  "timeline": {
    "durationMs": 12000,
    "segments": [{ "id": "seg1", "startMs": 0, "endMs": 12000, "enabled": true }]
  },
  "tracks": {
    "screen": { "enabled": true, "transform": { "x": 0, "y": 0, "w": -1, "h": -1 }, "opacity": 1.0 },
    "camera": { "enabled": true, "layout": "bottom_right", "offsetMs": 0, "layoutExplicit": false },
    "cursor": { "enabled": true },
    "annotations": { "enabled": true, "render": { "mode": "burn" } },
    "zoom": { "enabled": false },
    "captions": { "enabled": false },
    "layers": [
      {
        "id": "trk_video_broll",
        "kind": "video",
        "name": "B-roll",
        "enabled": true,
        "locked": false,
        "opacity": 1.0,
        "blend": "normal",
        "clips": [
          {
            "id": "clip_broll_1",
            "source": { "kind": "project", "file": "broll.mp4" },
            "srcInMs": 500,
            "srcOutMs": 4500,
            "timelineStartMs": 2000,
            "speed": 1.0
          }
        ]
      },
      {
        "id": "trk_audio_vo",
        "kind": "audio",
        "name": "Voiceover",
        "enabled": true,
        "locked": false,
        "opacity": 1.0,
        "blend": "normal",
        "clips": [
          {
            "id": "clip_vo_1",
            "source": { "kind": "project", "file": "voice.wav" },
            "srcInMs": 0,
            "srcOutMs": 8000,
            "timelineStartMs": 1000,
            "speed": 1.0
          }
        ]
      }
    ]
  },
  "export": { "quality": "balanced", "container": "mp4", "videoCodec": "h264" }
}
```

### 2.4 `layers.json` wire format (recorder project artifact)

Recorder store keeps `layers.json` as opaque JSON; engine defines typed shape. Atomic read/write via `ProjectStore::load_layers/save_layers`.

```json
{
  "version": 1,
  "layers": [
    {
      "id": "trk_video_broll",
      "kind": "video",
      "name": "B-roll",
      "enabled": true,
      "locked": false,
      "opacity": 1.0,
      "blend": "normal",
      "clips": [
        {
          "id": "clip_broll_1",
          "source": { "kind": "project", "file": "broll.mp4" },
          "srcInMs": 500,
          "srcOutMs": 4500,
          "timelineStartMs": 2000,
          "speed": 1.0
        }
      ]
    }
  ]
}
```

Rules:
- Missing file => `None` (no layers). Invalid JSON => error.
- `version` is artifact wire version for `layers.json`; independent from `renderSchemaVersion` but must be mapped/validated by engine contract.
- Files referenced by clips must pass AssetContext rules (project-relative, no `..`, no absolute paths).

## 3. Timing, compositing, and resolver

### 3.1 ClipResolver (LANDED 82e8df7)

- Maps v2 layer clips onto output timeline.
- Each clip has source interval `[srcInMs, srcOutMs)` placed at `timelineStartMs` on output.
- Output duration contribution: `(srcOutMs-srcInMs)/speed`; `speed!=1.0` currently not supported for correct timing — engine must warn/reject structurally.
- `TimelineResolver` seam remains the integration point for render/export/preview.

### 3.2 Canonical z-order

- **Video/image:** bottom->top array order; upper layer has priority. Within same area, higher enabled layer paints over lower after transform/crop/opacity/blend(normal).
- **Audio:** no visual z-order; mixed by enabled/mute/solo/gain/fades; deterministic ordering for amix inputs.
- **Fixed semantic tracks:** background -> screen -> layers(bottom->top) -> annotations -> captions -> cursor -> camera. Camera remains topmost media-adjacent PiP unless spec explicitly changes.

### 3.3 Export/preview parity contract

- Export is truth. Preview must not have private layout/compositing math.
- Same inputs: `document_rev`, `output_t_ms`, canvas/layout/quality, asset resolution, capability mode.
- Parity artifact: named path pair, tolerance, capability-skip, diff/metrics output (`NEXUSVL_E4_EVIDENCE_DIR` style).

## 4. Export UX (E4X)

### 4.1 Status

| Slice | Status | Evidence |
|---|---:|---|
| MP4 export quality selector UI | **DONE** | `6da2952` |
| Save-path/output flow confirmation | **PARTIAL/VERIFY** | verify `editor_export` command contract and UI flow |
| `validate_document` unknown quality/container/codec warnings/errors | **TODO** | E4X |
| i18n keys all locales for quality/export labels/errors | **PARTIAL** | verify no `tAny` for shipped strings |
| Export report echoes quality/preset/container/output path | **TODO/VERIFY** | E4X |

### 4.2 E4X DoD

- [ ] User can export MP4 after montage with quality choice: `draft|balanced|high|archive`.
- [ ] Quality selector maps to existing E5 export fields/presets; MP4 shown/locked in 0.7.0 MVP.
- [ ] Save-path picker and overwrite/cancel/error states are clear and test-covered.
- [ ] `validate_document` warns/errors on unknown `export.quality`, unsupported `container/videoCodec` combos.
- [ ] `document_rev` unchanged for encode-only params; resolution/aspect/fps remain rev-affecting. Regression test.
- [ ] All locales have export quality keys; no shipped `tAny`.
- [ ] Tauri command registered + invoke smoke; UI mounted/reachable.
- [ ] Export report includes selected quality/preset/container/output path.

## 5. GPU compositor enablement (E3-B) — owner-gated

### 5.1 Current risk state

- CODEX R2 (GPU stack never compiled in CI) **mitigated by** `fd34fc1` (CI compile-check for preview/wgpu/glyphon features). Keep it green.
- Runtime GPU behavior still depends on adapter/driver/platform; capability-skip and fallback remain mandatory.

### 5.2 Staged enable

| Stage | Target | Gate / DoD | Owner gate |
|---|---|---|---|
| S0 | now | Keep optional/off by default in release; ASS fallback safe. | none |
| S1 | 0.6.1/0.7.0 alpha | Run `docs/Licenses-E3B-ENABLE.md`; regenerate notices; cargo tree check (~+80 crates); CI matrix with feature compile+tests; Windows real-window smoke. | **Owner approval: E3-B enable** |
| S2 | 0.7.0 alpha | Native preview GPU default where capable; bitmap/ASS fallback explicit, no silent degrade. | Owner approval for default-on preview |
| S3 | 0.7.0 RC | Export compositor default-on where capable; parity/perf evidence; fallback on failure with report warning. | Owner approval for default-on export compositor |

### 5.3 Signing/updater gate

- **Owner gate:** signed `latest.json`/updater E2E, key reuse (no rotation), macOS Developer ID+notarization, Windows Authenticode. Unsigned alpha only by explicit owner decision.

## 6. Phases E0..E8 (DoD per EDITOR-RETRO)

Global DoD rules for every phase:
- Spec -> accept checklist -> impl -> independent review -> nits.
- UI phases: mounted/reachable; command registered in Tauri handler + invoke smoke.
- i18n: keys present in all locales; no shipped `tAny`.
- Parity: named path pair, same inputs, tolerance, capability-skip, artifact.
- Every nit: owner + severity + target release.
- Dirty tree: do not revert unrelated files; stage only scoped files.

### E0 — Contract freeze & migration matrix (v1/v2)
**Scope:** finalize v2 contract, v1 shim, layers.json wire version mapping, C1-C5/N1 rules, unknown-field/capability behavior.  
**DoD:** schema doc tests, v1 fixtures pass, v2 round-trip, N1 rev matrix, accept checklist published.

### E1 — Timeline/ClipResolver integration (LANDED base, extend)
**Scope:** build on 82e8df7; clip resolve for video/audio/image, overlap rules, disabled/locked behavior, speed!=1 warning, caps.  
**DoD:** unit tests for trim/split/move/reorder/overlap; deterministic ordering; rev includes effective layers/clips; perf guardrails.

### E2 — Multi-video compositing (export)
**Scope:** ffmpeg filter_complex N video/image layers, input registry (no positional index hacks), deterministic z-order, opacity/transform/crop.  
**DoD:** export e2e fixtures for 2+ layers; named parity path pair; perf budget; capability/unsupported warnings.

### E3 — Audio mix
**Scope:** audio clips mix: gain/mute/solo/fades, adelay/atrim/asetpts/aformat/amix normalize=0, alimiter.  
**DoD:** A/V sync tests; mute/solo/gain/fade fixtures; peak/clip warnings in report.

### E4 — Multi-track UI & commands
**Scope:** Tracks panel (list/add/remove/reorder/enable/lock), clip drag/trim, inspector, persist through ProjectStore/commands. Based on SPARK Variant A.  
**DoD:** mounted in Editor; command registration+invoke smoke; i18n complete; no `tAny`; save/load round-trip.

### E4P — Preview parity: cursor/zoom/layers (CODEX R3)
**Scope:** close preview gap where cursor/zoom/layers not rendered in live preview.  
**DoD:** preview vs export parity artifacts for cursor/zoom/layer cases; capability-skip explicit; UI badge when preview degrades; no "preview truth" claim when degraded.

### E4X — Export UX (MP4 + quality)
**Scope:** finalize export dialog: MP4, quality draft/balanced/high/archive, save path, validation, report, i18n. Quality selector UI slice already DONE (6da2952).  
**DoD:** see §4.2.

### E5 — GPU default-on matrix
**Scope:** staged S1-S3 enablement, license regen, CI/runtime capability matrix, fallback UX/reporting.  
**DoD:** license runbook executed; CI green; Windows real-window smoke; no silent degrade; parity green.

### E6 — Platform/backend expansion
**Scope:** macOS/Linux recorder backends parity, cross-platform preview smoke, packaging constraints.  
**DoD:** platform parity contracts or explicit documented limits; smoke evidence.

### E7 — RC hardening & release
**Scope:** nits, docs, migration UX, perf, signing/updater E2E if owner secrets available.  
**DoD:** blocking nits closed or owner-deferred with target; release checklist complete; final status/retro updated.

## 7. Risk register (consolidated)

| Risk | Sev | Status | Mitigation / owner |
|---|---:|---|---|
| R1 z-order scope explosion (full NLE) | HIGH | OPEN | Keep Variant A MVP; fixed semantic slots; defer arbitrary layer semantics. Owner: ARCH/ALICE. |
| R2 GPU never compiled in CI | HIGH | **MITIGATED** | `fd34fc1` compile-check; keep matrix in CI. Owner: DEVIN/CODEX. |
| R3 Preview missing cursor/zoom/layers | MED | OPEN | E4P phase; parity artifacts; explicit degrade badge. Owner: DEVIN/CODEX. |
| R4 z-order/graph order drift ffmpeg/preview/GPU | MED | OPEN | single canonical order constant + parity tests. Owner: DEVIN. |
| R5 schema v1->v2 migration/drift | MED | OPEN | v1 shim, fixtures, rev tests, no dual-write ambiguity. Owner: DEVIN/ARCH. |
| R6 License/notices incomplete on enable | LOW | PREPARED | `docs/Licenses-E3B-ENABLE.md`, regen before enable. Owner: FORGE/DEVIN. |
| R7 Native preview separate window UX | LOW | OPEN | E4D-N2 UX note; embedded preview later. Owner: SPARK. |
| R8 Command registration/i18n regressions | MED | OPEN | RETRO gates: handler+invoke smoke, i18n key diff, no `tAny`. Owner: SPARK/DEVIN. |

## 8. Source report mapping

- **ARCH-w070spec.md:** base architecture, v2 direction, E3-B staged enable, E0..E6 skeleton, E4X addendum.
- **DEVIN-w070tracks.md:** engine-grounded gaps, ClipResolver/timeline seam, ffmpeg filter graph/input registry, preview 2-layer generalization, export CRF/quality facts.
- **ALICE-w070model.md:** additive convergence, z-order owner rule, export MP4+quality owner requirement, validation/i18n gaps.
- **CODEX-w070pre.md:** single-track hardcoding, z-order triplication, R1-R7 risks; R2 fixed by fd34fc1; cursor/zoom preview absence -> E4P.
- **SPARK-w070ui.md:** current Editor reality, TrackSet fixed 6 tracks, missing persistence commands, Variant A UI proposal, backend dependency split.

## 9. Addendum — 2026-12-03 (post-fcf7a6f, E5/media/narration/quickwins)

This addendum tracks items landed or in-flight after the consolidated spec commit `fcf7a6f`. Status legend: **LANDED** = merged in master with commit evidence; **IN-FLIGHT** = actively being implemented, not final-accepted; **OWNER-GATED** = blocked on owner decision; **PLANNED** = scoped, not started.

| Item | Status | Evidence / scope | DoD / gate notes |
|---|---:|---|---|
| **E5 clip transitions (engine)** | **LANDED** | `2e75821` `feat(editor-engine): clip transitions, waveform peaks, filmstrip (E5)`. `TrackClip.transitionIn/transitionOut: Option<ClipTransition>`; `ClipTransition { kind: crossfade|dip, durationMs }` (additive v2). `ClipPlan` exposes `vis_end_ms`, clamped transition fields, `transition_alpha_at()`. Export: video via `format=rgba` + fade alpha ramps and extended enable/trim windows for crossfade tails; audio via `afade curve=qsin` ramps (dip inside span, crossfade extended atrim) feeding amix. Preview parity: same alpha ramp per frame (clamped). | DoD: transition schema serde round-trip; clamped durations; crossfade extends vis_end only for crossfade-out; dip stays inside nominal span; export/preview alpha parity artifact; no silent wrong timing. |
| **Media helpers: waveform + filmstrip** | **LANDED** | `2e75821`. `waveform.json` peaks cache (`crates/nexusvl-editor-engine/src/media/waveform.rs`) + filmstrip thumbnails (`media/filmstrip.rs`), desktop commands wired in `recorder_cmds.rs`/`main.rs`. | DoD: deterministic cache key/path, invalidation on source change, command registration+invoke smoke, error handling for missing/unsupported media, no blocking UI thread on large files. |
| **Narration track (captions->TTS->audio layer)** | **LANDED** | `8f38590` `desktop: narration track — captions cues -> TTS -> audio layer clips`. Tauri command `recorder_project_narrate` in `recorder_cmds.rs` (138 LOC) + main registration; locale keys updated. | DoD: command registered; captions cues mapped deterministically to TTS segments/audio clips; output lands as audio layer clips with known source paths; failure surfaces clear error; i18n keys present in all locales; no overwrite without explicit intent. |
| **Quickwins: splitClip / undo / redo / delete / snap** | **IN-FLIGHT** | SPARK in flight (not final-accepted in this addendum). | DoD: timeline ops are deterministic and rev-aware; undo/redo stack covers clip/layer edits with bounded memory; split preserves clip IDs/source/timing invariants; delete/snap have keyboard/a11y coverage; command/UI smoke; i18n; no regression to E4 Tracks panel save/load. |
| **Transitions UI** | **PLANNED** | Engine landed (2e75821), UI wiring pending. | DoD: mounted in Editor; transitionIn/Out controls for crossfade/dip+duration; preview reflects same alpha semantics; i18n; command registration if needed; parity smoke for at least one crossfade and one dip case. |
| **Narration UI button** | **PLANNED** | Command landed (8f38590), UI button/flow pending. | DoD: reachable in Editor; confirms captions source/voice; progress/error states; generated audio clips visible in track/layers; i18n; no `tAny` for shipped strings. |
| **Text clips eval** | **PLANNED** | Product/engine evaluation not started. | DoD: decision doc (schema impact, render path ffmpeg/GPU, export/preview parity, i18n/font/licensing). No implementation before accepted spec delta. |
| **E3-B enable** | **OWNER-GATED** | S0 OFF by default; runbook `docs/Licenses-E3B-ENABLE.md`; fd34fc1 CI compile-check mitigates R2. | Gate: owner approval + license/notices regen + cargo tree verify + CI matrix + real-window smoke + parity/perf evidence before default-on. |
| **Rebuild gate** | **OWNER-GATED** | Release/rebuild/signing path remains owner-controlled. | Gate: owner decision on signed `latest.json`/updater E2E key reuse, macOS notarization, Windows Authenticode; CI 3-platform green; release checklist complete. Unsigned alpha only by explicit owner decision. |

### 9.1 Delta to phase map

- **E4P** still owns preview parity; transition alpha parity is partially landed in engine (2e75821) but needs artifact/e2e confirmation in preview/export parity runs.
- **E4X** quality selector UI landed (6da2952); remaining E4X DoD items remain tracked in §4.2.
- **New UI follow-ups** (transitions UI, narration UI button, quickwins completion) should be tracked as E4/E4X-adjacent UI slices with EDITOR-RETRO DoD: mounted/reachable, command registration smoke, i18n, no `tAny`, dirty-tree discipline.

## 10. Addendum — 2026-12-03 (W-070-SPEC-E6, UI/backend/E4X/SEC updates)

| Item | Status | Evidence / scope | DoD / gate notes |
|---|---:|---|---|
| **Transitions/narration/waveform/filmstrip UI** | **LANDED** | `bb24d5a` `feat(editor): transitions, narration, waveform + filmstrip for tracks (W-070-E5UI)`. | DoD: mounted/reachable in Editor; command wiring smoke; i18n keys present (follow-up a5d6651); no `tAny` for shipped strings; parity/UX behavior matches engine semantics (crossfade/dip alpha, narration flow, waveform/filmstrip loading/error states). |
| **Media relink** | **LANDED** | `a76757b` `feat(recorder): media relink command for layer clips`. | DoD: command registered; relinks project-relative clip sources safely (AssetContext rules); missing-media UX recovers without corrupting layers.json; regression test for moved/missing source. |
| **E4X backend: save-path/overwrite/report.settings** | **LANDED** | `98b1676` `feat(export): user-chosen save path + overwrite flag for editor_export (E4X)`; `7328083` `feat(export): echo effective settings in ExportReport (E4X)`. | DoD: save-path picker/overwrite behavior explicit; cancel/error states clear; ExportReport echoes effective settings/quality/preset/container/output path; validate_document covers unknown quality/container/codec (remaining audit if any). |
| **i18n final (0.7.0 E4X/transition/narration)** | **LANDED** | `a5d6651` `i18n: E4X export keys + transition/narration in all 7 locales`. | DoD: key parity across locales; no orphan keys; no shipped `tAny`; i18n check green in CI. |
| **SEC hardening closed** | **LANDED** | `f7c3779` `fix(security): close remaining i64-overflow paths in clip time math (W-070-SEC M1)`; `a2f8a4d` `fix(security): sanitize project-relative media paths in render pipeline (W-070-SEC)`. | DoD: overflow/path-traversal regressions covered by tests; AssetContext/project-relative rules enforced in render/import/relink paths; no silent unsafe fallback. |
| **Transition catalog (Slide/Wipe/Zoom/Dissolve)** | **IN-FLIGHT** (DEVIN) | DEVIN implementing extended transition catalog beyond landed crossfade/dip engine/UI baseline. Marked in-flight/planned for acceptance until merged+reviewed. | DoD: schema additive + serde stable; ClipTransition kind catalog/versioned validation; preview/export alpha/geometry parity artifacts; capability/fallback documented; i18n labels; no silent downgrade except explicit warning. |
| **E3-B enable** | **OWNER-GATED** | Unchanged: S0 evidence only (fd34fc1, 3710652). | Gate: owner approval + licenses/notices regen + cargo tree verify + CI/runtime capability matrix + real-window smoke + parity/perf evidence. |
| **Rebuild/signing gate** | **OWNER-GATED** | Unchanged. | Gate: signed latest.json/updater E2E key reuse, macOS notarization, Windows Authenticode, CI 3-platform green, release checklist. |

### 10.1 §9 status refresh

- §9 "Transitions UI, narration UI button, waveform/filmstrip UI" are now **LANDED** by `bb24d5a` (with i18n `a5d6651`), except extended catalog Slide/Wipe/Zoom/Dissolve which remains **IN-FLIGHT**.
- §9 "E4X remaining gaps" reduced by `98b1676`/`7328083`; keep validate_document/report/i18n/a11y audit as residual verify items until acceptance evidence is attached.
- §9 quickwins `4d83aae` remain landed in git, pending final accept/review.

## 11. Addendum — 2026-12-03 (W-070-SPEC-E7, post-catalog / text clips proposal)

| Item | Status | Evidence / scope | DoD / gate notes |
|---|---:|---|---|
| **Transition catalog (engine+export+preview)** | **LANDED** | `ce6c19f` `feat(engine): W-070 transition catalog — slide/wipe/zoom/dissolve kinds`. Catalog extends beyond crossfade/dip: Dissolve, Slide x4, Wipe, Zoom x2 (per commit scope) across engine/export/preview paths. | DoD: serde-stable additive kind enum/validation; preview/export parity artifacts for each catalog kind; deterministic clamping; explicit fallback/warning for unsupported kind; i18n labels/UX strings complete (`f61e4be` covers locale gaps). |
| **E4X export UX** | **LANDED** | `c241970` `feat(editor): export UX — save location, overwrite confirm, progress, settings echo (W-070-E4X)`. Builds on 98b1676/7328083 backend slices. | DoD: mounted/reachable; save location/overwrite confirm/progress/settings echo wired; command registration+invoke smoke; i18n complete; export report echoes effective settings; validate_document residual audit closed or tracked. |
| **Narration chunking** | **LANDED** | `6646373` `fix(recorder): chunk narration clips across layers at MAX_CLIPS_PER_LAYER`. | DoD: respects shared layer caps (51f59f6); deterministic chunk/layer naming; no clip loss/overlap regression; command/UI surfaces clear result/errors. |
| **Media relink UI (SPARK)** | **IN-FLIGHT** | SPARK in flight; command/backend relink landed earlier (`a76757b`). | DoD: mounted in Editor; picks replacement media, updates clip source safely (AssetContext/project-relative), refreshes preview/waveform/filmstrip; i18n/a11y; no `tAny`; regression test. |

### 11.1 TEXT CLIPS — backend landed, UI/i18n in-flight (as-built)

**Status:** **DONE (0.7.0 scope).** Backend `65b95fc`; UI/style `41fe07a`+`9fde043`; markers `bffb93c`/`32cd0bc`; i18n `e17ea70`/`36bdce8`/`0974dff`. Remaining are v1 limits / 0.7.x polish, not release blockers.

#### As-built model (v1 backend)
- **Layer kind:** `LayerKind::Text` (v2 additive).
- **Clip payload:** inline `TextClip` (serde, additive) — no media file/source decode. Fields as landed: `text` (required), optional styling/placement fields (`font?`, `size?`, `color?`, `bg?`, `align?`, `outline?` and common clip timing fields) per `document.rs`/`textclips.rs`.
- **Resolver:** static span on output timeline; no media decode. `ClipPlan`/caption conversion maps active text clip by output time.

#### As-built render path
- **Single styling/placement model:** text clip plans converted into caption items (`crates/nexusvl-editor-engine/src/textclips.rs`, `STYLE_PREFIX="tc:"`) merged into caption overlay pipeline.
- **Export:** ASS/libass subtitle burn via caption overlay path (`export/gpu_overlay.rs`, `captions/ass_write.rs` integrate text clip items). ffmpeg drawtext not used as primary v1 path.
- **Preview:** same caption/glyphon overlay path as captions (`preview/scene_compositor.rs`, `preview/session.rs`); parity by construction with caption overlay model.

#### v1 limits (documented in `textclips.rs`)
- Text renders **above all media layers** (overlay slot), regardless of text layer z-position.
- Overlapping text clips draw in caption-item order (sorted by start/id), not layer order.
- `transitionIn`/`transitionOut`, `speed`, `transform`, `crop`, `muted`, fades and gain are ignored — `srcInMs..srcOutMs` is the on-screen span. `collect_warnings()` surfaces ignored fields.

#### Validation / N1
- `validate_document` / contract integration present in backend commit; invalid/missing values should warn/normalize per existing caption/text rules.
- `document_rev` includes effective text/style/timing fields via document serialization (N1 rule).

#### Remaining DoD (post-backend)
- [x] SPARK UI: mounted text-clip create/edit/inspect controls, i18n, a11y, no `tAny` (`41fe07a`, `9fde043`).
- [x] FORGE i18n: key drafting/translation for text clip UI/errors (`e17ea70`, `36bdce8`, `0974dff`).
- [ ] Export/preview parity artifacts for text clips (named path pair, tolerance, capability-skip) — covered by release verification/evidence wave as needed.
- [ ] Font licensing/fallback documented for glyphon/ASS path.
- [ ] Follow-up spec decision: lift v1 limits (z-order/layer compositing, transitions/transform on text clips) or document as 0.7.x constraints.

### 11.2 Remaining wave gaps

| Gap | Status | Owner | Target | Notes |
|---|---:|---|---:|---|
| E4P parity artifacts (cursor/zoom/layers/audio/crossfade/catalog) | OPEN | DEVIN/CODEX | 0.7.x | Self-producing artifacts, named path pair, tolerance, capability-skip. |
| E4 smoke/a11y | PARTIAL | SPARK/ALICE | 0.7.x | ALICE audit: 120 invoke() calls have registered #[tauri::command] handlers (0 missing; editor_preview_open regex false-negative, handler present main.rs:998). tAny audit clean in editor/ (remaining tAny are legit site names in i18n/sites.ts). **Remaining:** SPARK a11y-pass Tracks panel + focus/labels. |
| Ripple ops | PARTIAL (ripple-delete landed, trim/move deferred) | SPARK/DEVIN/ALICE | 0.7.x | **ripple-delete LANDED:** `rippleDeleteClip` (tracks.ts) + Shift+Delete, committed `9fde043`; closes deleted clip span (`clipOutEndMs` without transition tail), shifts only clips >= end; overlap intersections remain legal. Tests: node script 5/5. **Ripple trim/move: explicitly DEFER to 0.7.x.** |
| Snap polish | OPEN | SPARK | 0.7.x | Playhead/clip/marker snap thresholds, toggle, visual affordance, i18n/a11y. |
| Text clips decision+impl | PLANNED | ARCH/DEVIN/SPARK | 0.7.x | Accept §11.1 spec delta before coding. |
