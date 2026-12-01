# ARCH W-REC-EDITOR-EPIC — Editor/export engine epic (read-only)

ОТ: t4 (ARCH) -> КОМУ: ALICE (t1)  
Дата: 2026-12-01  
Режим: read-only. Код не изменялся. Основано на Capptivo recon `src-tauri/engine/*` (`wgpu 30`, `glyphon 0.12`, timeline/layout/scene/gpu/encode/export) и NexusVL R1-R4 decisions.

## 1. Why separate epic

R4 MVP explicitly cuts full wgpu engine: annotations export via ASS-overlay/ffmpeg, no live-FX TS engine. Capptivo engine is effectively a second product: decode, timeline math, scene composition, GPU text/shapes/effects, and hardware-accelerated encode. It should be planned as a separate epic after recorder-core/project format stabilize.

## 2. Goal

Provide NexusVL-native editor/export engine for recorded projects with deterministic preview/export parity:

- render `project.json + screen.mp4 + cursor.json + camera.mp4 + annotations.json` into final video;
- support timeline edits, cursor FX, zoom/follow, camera layout, backgrounds/padding/shadows, captions/annotations;
- optional live preview path (later), but export parity is primary.

## 3. Scope

### In scope

1. **Engine crate** (`nexusvl-editor-engine` or similar, separate from recorder core).
2. **Document/contract**: render document JSON (schemaVersioned) derived from project manifest/editor state.
3. **Timeline model**: segments/cuts/trim, playhead mapping, speed/zoom keyframes (phase), cursor/camera/annotation tracks.
4. **Decode pipeline**: ffmpeg sidecar decode to NV12/RGBA frames; hw decode optional later; frame cache for preview.
5. **Scene/layout**: deterministic layout math for screen, camera bubble, background, padding, shadow, crop/zoom.
6. **GPU compositor**: `wgpu` render passes (background, screen, camera, cursor, overlays, text/shapes), `glyphon` for text/captions.
7. **Encode/export**: ffmpeg encoder (hardware when available, software fallback), audio mux, progress/cancel, export presets.
8. **Live-FX preview**: separate phase; not MVP. R4 excluded live-FX TS engine; this epic defines proper native/GPU preview path.

### Out of scope (initial epic)

- Full NLE multi-track arbitrary media editing.
- AI auto-editing/director.
- Cloud collaborative editing.
- Full Capptivo pixel-perfect UI clone.
- Replacing recorder-core capture.

## 4. Architecture (proposed)

```text
project format (R4)
  -> RenderDocument builder
      -> Timeline resolver (source time <-> output time)
      -> Media decode (ffmpeg sidecar, NV12)
      -> Scene evaluator (layout/cursor/zoom/camera/annotations)
      -> GPU compositor (wgpu + glyphon)
      -> Encoder (ffmpeg hw/sw)
      -> exported mp4
```

### 4.1 Key components

| Component | Responsibility | Capptivo reference |
|---|---|---|
| `document` | Versioned render contract, serde-stable | `engine/src/document.rs` |
| `timeline/*` | segments, zoom, cursor smoothing, face cam, captions | `engine/src/timeline/*` |
| `layout` | deterministic layout math | `engine/src/layout.rs` |
| `scene` | per-frame scene graph/state | `engine/src/scene.rs` |
| `media` | ffmpeg probe/decode/process | `engine/src/media/*` |
| `gpu/*` | wgpu compositor, shaders, nv12 upload, text | `engine/src/gpu/*` |
| `encode/export` | ffmpeg encode and export orchestration | `engine/src/encode.rs`, `export.rs` |
| `assets` | fonts/cursors/backgrounds | `engine/src/assets.rs` |

### 4.2 Tech choices

- **wgpu 30+** (or current stable vetted): Metal/DX12/Vulkan/GL portability.
- **glyphon**: text/captions rendering; evaluate version compatibility with selected wgpu.
- **ffmpeg sidecar**: decode/encode consistency with NexusVL bundle and recorder.
- **No webview canvas as source of truth**: preview can be webview for UI, but export renders through engine.

## 5. Dependency on recorder-core / project format

This epic depends on R1-R4 contracts being stable:

- `schemaVersion=1` project manifest, atomic store, migration seam.
- Artifact files: `screen.mp4`, `meta.json`, `cursor.json`, `camera.mp4`, `annotations.json`.
- Shared epoch/offset semantics: `cameraOffsetMs`, cursor `t` in seconds from screen timeline.
- Normalized cursor coords (`capture_rect`, `scale_factor`, 0..1 samples).
- Timeline segments/cuts model in project manifest/editor state.
- Annotation schema with normalized coords and versioned kinds.

**Contract rule:** editor engine reads canonical artifacts; it does not reach into recorder internals. Recorder can evolve if artifacts/contracts remain compatible.

## 6. Live-FX (excluded from R4 MVP)

Live-FX is split into two subtracks:

1. **Preview live-FX (later):** real-time preview in editor using engine/GPU path or lightweight preview renderer. Must not define export truth.
2. **Export FX (epic core):** deterministic render in export pipeline.

R4 MVP gives post-recording basic editing + ASS burn-in. Live-FX engine track starts after project format + basic engine export are stable.

## 7. Work order / phases

### Phase E0 — ADR & contracts (S-M)
- Finalize RenderDocument schemaVersion 1.
- Define artifact compatibility contract with R4.
- Decide crate boundary/name and feature flags.
- License/NOTICE plan for Capptivo-inspired code (MIT attribution).

### Phase E1 — Headless export MVP (L-XL)
- ffmpeg decode screen/video -> frames.
- basic timeline segments/cuts.
- simple compositor (screen + background/padding/camera placement).
- ffmpeg encode output, audio copy/mux.
- CLI/bin for headless export and golden tests.

### Phase E2 — Cursor + zoom FX (L)
- cursor.json loader, smoothing, shape sprites.
- zoom-follow/keyframes, deadzone/speed limits.
- click pulse/highlight (depends on click data availability).

### Phase E3 — Annotations/captions in GPU compositor (M-L)
- Replace ASS-overlay export path for supported kinds.
- glyphon text rendering, boxes/arrows/highlights.
- caption track/SRT/ASS import as needed.

### Phase E4 — Live preview parity (XL)
- frame cache, scrub, playback.
- GPU preview surface integration with Tauri window/webview.
- performance tuning and memory caps.

### Phase E5 — Polish/export presets (M-L)
- presets, quality, hw encoder selection, progress/cancel/retry.
- metadata, thumbnails, social aspect ratios/layout templates.

## 8. Risks

- **Complexity:** engine is large; avoid big-bang port. Start headless export.
- **GPU portability:** wgpu backend/driver bugs across Windows/macOS/Linux.
- **Decode/seek performance:** ffmpeg sidecar frame-accurate seeking is non-trivial.
- **A/V sync parity:** export must match preview and source timing contracts.
- **Dependency weight:** wgpu/glyphon increase build time and binary size.
- **License hygiene:** Capptivo MIT code adaptation needs attribution.

## 9. Acceptance criteria (epic-level)

- Headless export produces deterministic MP4 from project artifacts.
- Trim/cut segments and camera layout match project timeline.
- Cursor/zoom FX render from cursor.json without webview runtime.
- Export uses same document contract as preview.
- Hardware encoder optional; software fallback always works when ffmpeg present.
- No full wgpu engine required for R4 MVP path; ASS export remains fallback until E3 complete.

## Bottom line

- Editor/export engine is a **separate epic**, not R4 MVP. R4 uses ASS-overlay; this epic delivers wgpu/glyphon compositor + timeline + live-FX/preview parity.
- Build order: contracts -> headless export -> cursor/zoom -> GPU annotations/captions -> live preview -> polish.
- Hard dependency: stable R1-R4 artifact/project contracts (`schemaVersion`, cursor/camera/meta semantics, atomic store).