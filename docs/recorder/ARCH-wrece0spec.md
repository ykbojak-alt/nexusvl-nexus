# ARCH W-REC-E0-SPEC — Editor/export engine E0+E1 impl spec (read-only)

ОТ: t4 (ARCH) -> КОМУ: ALICE (t1) / DEVIN (post-flip impl)  
Дата: 2026-12-01  
Режим: **spec only, no code**. Основано на `ARCH-wreceditor.md` (E0-E5), `ARCH-wrecr4design.md`, R4 project schema в `crates/nexusvl-recorder/src/project.rs`, и Capptivo recon `src-tauri/engine/*` (reference, MIT attribution required).

## 0. Scope

Разложение **E0 (contracts/ADR) + E1 (headless export MVP)** из editor epic на конкретные impl-tasks. Цель — подготовка к post-flip editor track, без реализации сейчас.

### In scope
- E0: RenderDocument schema v1, artifact compatibility contract with R4, crate boundary/feature flags, license/attribution plan.
- E1: headless export MVP (screen+audio+basic segments/cuts+camera placement+background/padding) через ffmpeg/wgpu-light path; CLI/bin for golden tests.

### Out of scope (later phases)
- E2 cursor/zoom FX, E3 GPU annotations/captions, E4 live preview parity, E5 presets/polish.
- Full wgpu compositor parity with Capptivo engine.
- Webview-based export truth.

## 1. E0 — Contracts / ADR

### E0.1 Crate boundary and naming

**Task:** create new crate `crates/nexusvl-editor-engine` (workspace member), separate from `nexusvl-recorder`.

Rationale: recorder-core captures artifacts; editor-engine consumes artifacts and produces exports. Avoid coupling recorder runtime to wgpu/glyphon/ffmpeg decode graph.

Proposed Cargo layout:

```text
crates/nexusvl-editor-engine/
  Cargo.toml
  src/
    lib.rs
    document.rs        # RenderDocument schema v1
    contract.rs        # R4 artifact compatibility checks
    timeline/mod.rs
    layout.rs
    scene.rs
    media/mod.rs       # ffmpeg probe/decode abstractions
    export/mod.rs
    error.rs
  bin/
    nexusvl-render.rs  # headless export driver (optional, feature-gated)
```

Feature flags (initial):

| Feature | Default | Purpose |
|---|---:|---|
| `headless` | yes | document/timeline/export without GPU window |
| `wgpu` | no | GPU compositor path (E2+) |
| `glyphon` | no | text/captions (E3+) |
| `cli` | no | `nexusvl-render` binary |

Dependencies (E0/E1 minimal): `serde`, `serde_json`, `thiserror`, `anyhow` or crate error, `tokio`/`std::process` as needed, `tracing`. Defer `wgpu/glyphon` until needed.

### E0.2 RenderDocument schema v1

**Task:** define versioned render contract, serde-stable, camelCase JSON.

```json
{
  "schemaVersion": 1,
  "projectId": "rec_...",
  "source": {
    "projectDir": "...optional absolute at runtime, not persisted in portable form...",
    "screen": "screen.mp4",
    "camera": "camera.mp4",
    "cursor": "cursor.json",
    "annotations": "annotations.json",
    "meta": "meta.json"
  },
  "canvas": { "width": 1920, "height": 1080, "fps": 30, "background": "#000000" },
  "timeline": {
    "durationMs": 12345,
    "segments": [ { "id": "seg1", "startMs": 0, "endMs": 12345, "enabled": true } ]
  },
  "tracks": {
    "screen": { "enabled": true, "crop": null, "transform": { "x": 0, "y": 0, "w": 1920, "h": 1080 }, "opacity": 1.0 },
    "camera": { "enabled": false, "file": "camera.mp4", "offsetMs": 0, "layout": "bottom-right", "transform": null },
    "cursor": { "enabled": true, "file": "cursor.json" },
    "annotations": { "enabled": true, "file": "annotations.json", "burnMode": "ass_overlay" }
  },
  "export": { "preset": "mp4-h264", "crf": 18, "speed": "veryfast", "audio": "copy_or_aac" }
}
```

Rules:
- `schemaVersion` required. Unknown >1 hard error.
- All artifact file references portable/relative inside project dir; runtime resolver may absolutize.
- `burnMode` E1 default `ass_overlay`; future `gpu_compositor`.
- Document is derivable from R4 `project.json` + `meta.json` + editor state; not a replacement for project manifest.

### E0.3 R4 artifact compatibility contract

**Task:** define and validate inputs from R4.

| Artifact | Required | Contract |
|---|---:|---|
| `project.json` | yes | `schemaVersion==1`, has `files.screen`, valid timeline/segments |
| `screen.mp4` | yes | readable by ffprobe, has video stream |
| `meta.json` | recommended | duration/fps/size/encoder; missing = probe fallback |
| `cursor.json` | optional | version 1, normalized samples; missing disables cursor FX |
| `camera.mp4` | optional | canonical normalized MP4 preferred; missing disables camera |
| `annotations.json` | optional | version 1, normalized 0..1 coords; missing disables annotations |

Validation output: `CompatibilityReport { ok, errors[], warnings[], resolved: ResolvedProject }`.

### E0.4 ADR / decisions to record

Create `docs/adr/` or `docs/recorder/adr/` entries (spec task, actual files post-flip):

1. **ADR-E0-001 Engine boundary:** separate crate `nexusvl-editor-engine`, recorder-core owns capture, engine owns export/render.
2. **ADR-E0-002 Export truth:** ffmpeg/engine export is source of truth; webview preview is not.
3. **ADR-E0-003 MVP burn-in:** E1 uses ffmpeg `ass` filter for annotations; GPU compositor deferred E2/E3+.
4. **ADR-E0-004 Artifact contract:** engine consumes R4 project artifacts; no direct recorder internals.

### E0.5 License / attribution plan

- Any code adapted from Capptivo engine (`src-tauri/engine/*`, MIT) must include per-file header: "Portions derived from Capptivo v1.0.4 (MIT)... see THIRD_PARTY_NOTICES.md".
- Add `THIRD_PARTY_NOTICES.md` entry for `capptivo-engine` / referenced files if code imported/adapted.
- New NexusVL-original code: AGPL-3.0-or-later consistent with repo.
- Do not copy large engine subsystems blindly; E1 should be minimal original implementation unless explicitly ported.

## 2. E1 — Headless export MVP

### E1.1 Export pipeline (MVP)

**Input:** project dir or RenderDocument JSON.  
**Output:** MP4 file + export report JSON.

MVP stages:
1. Resolve/validate project artifacts.
2. Build RenderDocument from project manifest (or accept explicit document).
3. Compute effective timeline (enabled segments, trims/cuts).
4. Render/export:
   - Single-segment simple case: ffmpeg trim + optional ass overlay + optional camera overlay/pad.
   - Multi-segment: ffmpeg filter_complex concat with setpts/asetpts; annotations remapped to output timeline.
5. Emit `ExportReport`.

### E1.2 MVP visual composition scope

| Feature | E1 | Notes |
|---|---:|---|
| Screen video | yes | primary input |
| Audio from screen | yes | copy or AAC |
| Trim/cut segments | yes | single/multi segment |
| Annotations burn-in | yes | ASS overlay path; highlight/arrow degrade warn |
| Camera overlay | basic | fixed layout presets (bottom-right/bottom-left/top-right/small circle optional later); static scale/position |
| Background/padding | basic | solid color background, centered screen fit |
| Cursor FX | no | E2 |
| Zoom/follow | no | E2 |
| GPU text/shapes | no | E3 |
| Live preview | no | E4 |

### E1.3 Types (spec)

```text
RenderDocument { schema_version, project_id, source, canvas, timeline, tracks, export }
Timeline { duration_ms, segments[] }
Segment { id, start_ms, end_ms, enabled }
ScreenTrack { enabled, crop, transform, opacity }
CameraTrack { enabled, file, offset_ms, layout, transform }
CursorTrackRef { enabled, file }
AnnotationsTrack { enabled, file, burn_mode }
ExportRequest { project_dir?, document?, output_path, overwrite, ffmpeg_path?, ffprobe_path? }
ExportReport { ok, output_path, duration_ms, warnings[], encoder, ffmpeg_cmd_summary }
CompatibilityReport { ok, errors[], warnings[], resolved }
```

### E1.4 Commands / CLI

#### Rust API
- `load_project(project_dir) -> ResolvedProject`
- `build_render_document(project) -> RenderDocument`
- `validate_document(doc) -> CompatibilityReport`
- `export_headless(req) -> ExportReport`

#### CLI (`nexusvl-render`, feature `cli`)
```text
nexusvl-render export --project <dir> --out <file.mp4> [--document render.json] [--overwrite]
nexusvl-render validate --project <dir>
nexusvl-render document --project <dir> --out render.json
```

Exit codes: 0 ok, 2 validation error, 3 export error.

### E1.5 File/task breakdown

| ID | Task | Files | Acceptance |
|---|---|---|---|
| E0-T1 | Create crate skeleton + workspace member | `Cargo.toml`, `crates/nexusvl-editor-engine/Cargo.toml`, `src/lib.rs` | crate compiles empty |
| E0-T2 | RenderDocument schema/types + serde tests | `src/document.rs` | roundtrip JSON, schemaVersion reject >1 |
| E0-T3 | R4 compatibility resolver | `src/contract.rs` | validates real project fixture; warnings for missing optional artifacts |
| E0-T4 | ADR/license notes | `docs/recorder/adr/*` or report appendix; `THIRD_PARTY_NOTICES.md` plan | decisions recorded, attribution rule explicit |
| E1-T1 | ffmpeg probe/command builder | `src/media/ffmpeg.rs` | resolves ffmpeg/ffprobe, probes streams |
| E1-T2 | Timeline segment resolver | `src/timeline/mod.rs` | maps source->output ms for single/multi segments |
| E1-T3 | ASS remap for segment cuts | `src/export/annotations.rs` | annotations times remapped to output timeline; skipped kinds warned |
| E1-T4 | Headless exporter | `src/export/mod.rs` | produces mp4 for screen-only and screen+annotations cases |
| E1-T5 | Camera basic overlay | `src/export/camera.rs` or filter builder | bottom-right overlay with offset; disabled when missing |
| E1-T6 | CLI driver | `src/bin/nexusvl-render.rs` | validate/document/export commands work |
| E1-T7 | Golden tests/fixtures | `crates/nexusvl-editor-engine/tests/*` | fixture project exports deterministically enough for smoke checks |

## 3. Test plan

### Unit tests
- RenderDocument serde roundtrip, unknown schemaVersion rejected.
- Segment resolver: disabled segments skipped, trims/cuts remap correctly.
- Annotation time remap: start/end shifted/clamped across cuts.
- Compatibility resolver: missing optional artifacts -> warnings; missing screen -> error.

### Integration tests (gated by ffmpeg availability)
- Screen-only project -> exported mp4 exists, ffprobe has video+audio as expected.
- Single segment trim -> output duration near expected.
- Multi-segment cut -> output duration equals sum of enabled segments.
- Annotations burn-in -> export succeeds; ASS generated; unsupported kinds produce warning.
- Camera overlay basic -> export succeeds when camera present; warning/skip when missing.

### Golden/smoke fixtures
- Minimal fixture project dir under `tests/fixtures/project_v1_minimal/`.
- Do not commit large media binaries if avoidable; generate tiny test media via ffmpeg in test setup.

### Non-functional checks
- No full wgpu dependency in default/headless path.
- Export failure returns structured report/error, no panic.
- Temp files cleaned on success/failure.

## 4. Risks / guards

- **Segment+ASS remap complexity:** keep E1 simple; single timeline output, no keyframes.
- **ffmpeg filter escaping:** reuse safe arg building, never shell-string concatenation.
- **Large dependency creep:** no wgpu/glyphon in E0/E1 default features.
- **Contract drift with R4:** validate against real `ProjectStore` output fixtures.
- **Attribution:** enforce MIT header/checklist for any Capptivo-derived code.

## 5. Definition of done (E0+E1)

- `nexusvl-editor-engine` crate exists, compiles, has RenderDocument v1 + compatibility resolver.
- Headless export produces MP4 from R4 project dir for screen-only and screen+annotations; multi-segment trim/cut supported in MVP scope.
- CLI can validate/build document/export.
- Tests cover schema, segment remap, and ffmpeg-gated smoke exports.
- No wgpu/glyphon/live-preview dependency required for E0/E1.