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

**Task:** define versioned render contract, serde-stable, camelCase JSON. E0 фиксирует **полную** additive-схему v1 (все поля, которые используют E2..E5) — позже фазы добавляют только поведение, не форму.

```json
{
  "schemaVersion": 1,
  "projectId": "rec_...",
  "source": {
    "projectDir": null,
    "screen": "screen.mp4",
    "camera": "camera.mp4",
    "cursor": "cursor.json",
    "annotations": "annotations.json",
    "captions": null,
    "meta": "meta.json"
  },
  "canvas": { "width": 1920, "height": 1080, "fps": 30, "background": "#000000" },
  "timeline": {
    "durationMs": 12345,
    "segments": [ { "id": "seg1", "startMs": 0, "endMs": 12345, "enabled": true } ]
  },
  "tracks": {
    "screen":      { "enabled": true, "crop": null, "transform": { "x": 0, "y": 0, "w": 1920, "h": 1080 }, "opacity": 1.0 },
    "camera":      { "enabled": false, "file": "camera.mp4", "offsetMs": 0, "layout": "bottom-right", "transform": null },
    "cursor": {
      "enabled": true, "file": "cursor.json",
      "render": {
        "visible": true, "sizePx": 24, "shapeSprites": "system-default-v1",
        "smoothing": { "mode": "spring", "stiffness": 180, "damping": 24, "maxDtMs": 50 },
        "clickPulse": { "enabled": true, "radiusPx": 24, "durationMs": 280, "opacity": 0.35 }
      }
    },
    "zoom": {
      "enabled": false, "mode": "auto_follow", "maxScale": 1.8, "minScale": 1.0,
      "deadzone": { "x": 0.18, "y": 0.14 },
      "speedLimit": { "panPerSec": 0.9, "zoomPerSec": 1.2 },
      "easeMs": 180, "paddingPx": 24, "keyframes": []
    },
    "annotations": {
      "enabled": true, "file": "annotations.json",
      "render": {
        "mode": "gpu_compositor", "fallback": "ass_overlay",
        "supportedKinds": ["text", "box", "highlight", "arrow"],
        "fontFamily": "Inter", "defaultTextColor": "#FFFFFF"
      }
    },
    "captions": {
      "enabled": false, "file": null, "format": "srt",
      "render": { "mode": "gpu_compositor", "fallback": "ass_overlay", "style": "default", "maxWidthPct": 0.86, "bottomMarginPct": 0.08 }
    }
  },
  "export": {
    "presetId": "mp4-1080p30-balanced",
    "container": "mp4", "videoCodec": "h264", "audioCodec": "aac", "audioPolicy": "copy_if_aac_else_aac",
    "quality": "balanced", "crf": 20, "bitrateKbps": null, "encoderPreset": "veryfast",
    "fps": 30, "resolution": { "w": 1920, "h": 1080 }, "aspect": "16:9",
    "layoutTemplate": "screen-center", "safeMarginPct": 0.0,
    "hwAccel": "auto", "encoder": "auto",
    "metadata": { "title": "", "artist": "NexusVL", "comment": "" },
    "thumbnail": { "enabled": true, "atMs": 0, "path": null }
  },
  "preview": {
    "enabled": true, "resolution": "auto", "targetFps": 30,
    "maxCachedFrames": 90, "maxCacheMb": 512,
    "decodeAheadSeconds": 2.0, "decodeBehindSeconds": 1.0,
    "audioEnabled": true, "lowLatencyScrub": true
  }
}
```

Rules:
- `schemaVersion` required. Unknown >1 hard error.
- Все поля `#[serde(default)]` (additive v1). E2..E5 не добавляют полей — только реализуют поведение.
- All artifact file references portable/relative inside project dir; runtime resolver may absolutize (`source.projectDir` runtime-only, not persisted as portable contract field).
- `tracks.annotations.render.mode` — канон (`gpu_compositor|ass_overlay|none`). Legacy `burnMode` читается только на load: `burnMode:"ass_overlay"→render.mode:"ass_overlay"`, `burnMode:"gpu_compositor"→render.mode:"gpu_compositor"`; если оба присутствуют, побеждает `render.mode` и при расхождении эмитится warning `legacy field 'burnMode' ignored`. Новые документы `burnMode` не сериализуют.
- `export` использует единый ExportConfig (см. `ARCH-wrece5spec.md §1`). Legacy E0 поля на load: `preset→presetId`, `audio:"copy_or_aac"→audioCodec:"aac", audioPolicy:"copy_if_aac_else_aac"`, `speed→encoderPreset`.
- `export.layoutTemplate` — глобальный владелец раскладки; `tracks.camera.layout` — хинт, применяется только если слот камеры в шаблоне `null` (см. `ARCH-wrece5spec.md §6.2`).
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
| `annotations.json` | optional | version 1, normalized 0..1 coords; missing disables annotations. Loader rule: if JSON object with `version` -> `version==1` accepted, `version>1` hard error; if JSON array -> legacy per-video pixel coords, convert via `from_legacy(array, canvas.width, canvas.height)` + warning; else hard error. |
| `captions` (`.srt/.ass/.ssa`) | optional | resolved by `tracks.captions.file` relative to projectDir; fallback: look for `captions.srt` in projectDir; missing -> warning, captions track disabled. |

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
- Asset attribution rule applies also to E2 `assets/cursors/` and E3 `assets/fonts/`: CC0/MIT/OFL only, record in `THIRD_PARTY_NOTICES.md`.

### E0.6 `document_rev` (C5)

`document_rev = sha256(canonical_json(R))`, где `R` — только пиксель-влияющая часть документа. Encode/preview-параметры исключены.

**Входит в rev (R):**
```text
schemaVersion
canvas                       // width,height,fps,background
timeline                     // durationMs, segments[] (id,startMs,endMs,enabled)
tracks.screen                // enabled, crop, transform, opacity
tracks.camera                // enabled, file, offsetMs, layout, transform
tracks.cursor                // enabled, file, render{smoothing,sizePx,shapeSprites,visible,clickPulse}
tracks.zoom                  // весь блок
tracks.annotations           // enabled, file, render{mode,fallback,supportedKinds,fontFamily,defaultTextColor}
tracks.captions              // enabled, file, format, render{style,maxWidthPct,bottomMarginPct,fontFamily,...}
export.layoutTemplate        // + export.safeMarginPct
export.resolution            // w,h
export.aspect
source_fingerprints          // для каждого referenced media: {name, size, mtime_ms}  (или content sha256, если дёшево)
```

**НЕ входит (исключено явно):**
```text
export.{presetId,quality,crf,bitrateKbps,encoderPreset,encoder,hwAccel,fps,metadata,thumbnail}
preview.*                    // targetFps,resolution,maxCacheMb — не влияют на пиксели экспорта
```

**Правила потребителей:**
- E4 кэш: `CacheKey{document_rev, output_frame_index, quality_tier}`.
- E5 job identity: `job_identity = (document_rev, export.fps, export.*encode-params)`; `retry` переиспользует `document_rev` и `presetId`, но пере-пробует encoder, если не запинен как known-good.
- Канонизация JSON: ключи сортированы, числа — фиксированный формат (нет `1.0` vs `1`), floats минимум 6 знаков.

Инвалидация: любое изменение полей R → новый rev; изменение только encode/preview → rev не меняется.

### E0.7 RendererBackend + parity (HIGH-1)

```rust
pub enum RendererBackend { FfmpegFilter, GpuCompositor }
pub enum ParityGrade { Exact, Approximate, NotComparable }
```

- E1/E2 экспорт-путь: `backend = FfmpegFilter`, `parityGrade = Approximate`.
- E3: `GpuCompositor` при доступной фиче; иначе fallback с `backend=FfmpegFilter, parityGrade=Approximate`.
- E4 parity-эталон: только `GpuCompositor↔GpuCompositor` (hash/SSIM tolerance). FfmpegFilter export сравнивается только сам с собой (детерминизм), не с GPU preview.
- `RendererBackend` и `ParityGrade` пишутся в `ExportReport.renderer`.

### E0.8 Engine traits (HIGH-2)

```rust
// source<->output time
pub trait TimelineResolver {
    fn output_duration_ms(&self) -> i64;
    fn source_to_output_ms(&self, source_ms: i64) -> Option<i64>;
    fn output_to_source_ms(&self, output_ms: i64) -> Option<i64>;
    fn segments(&self) -> &[ResolvedSegment];
}

// immutable shared resources для preview-сессии и экспорта
pub struct AssetContext {
    pub fonts: FontRegistry,
    pub cursor_sprites: CursorSpriteSet,
    pub shape_assets: ShapeAssets,
}

pub struct FrameInput<'a> {
    pub document: &'a RenderDocument,
    pub resolver: &'a dyn TimelineResolver,
    pub assets: &'a AssetContext,
    pub layout: &'a CanvasLayoutTransform,
    pub output_frame_index: u64,
    pub output_time_ms: u64,
}

pub trait Compositor {
    type Target;                                   // wgpu texture / RGBA buffer / ffmpeg frame
    fn backend(&self) -> RendererBackend;
    fn parity_grade(&self) -> ParityGrade;
    fn render_frame(&self, input: FrameInput<'_>, target: &mut Self::Target) -> Result<FrameReport>;
}

pub struct FrameReport {
    pub output_time_ms: u64,
    pub annotations_rendered: u32,
    pub captions_rendered: u32,
    pub fallbacks: Vec<Fallback>,                  // см. C4 / ExportReport.fallbacks
}
```

E4 `CompositorAdapter` — тонкая обёртка; `AssetContext` создаётся один раз на сессию и шарится immutable; `TimelineResolver` — единственный источник source↔output mapping (E1/E2/E3 его не дублируют).

### E0.9 `CanvasLayoutTransform` (HIGH-3)

Три пространства:
1. **source (capture) space** — `captureRect` в физических px; сюда нормирован `cursor.json` (0..1 в captureRect).
2. **screen-content space** — где на выходном canvas нарисован контент экрана (после template/pad/crop), 0..1 по нарисованному screen-прямоугольнику.
3. **output-canvas space** — финальный canvas (w×h), 0..1 по всему кадру (включая letterbox/фон).

```rust
pub struct CanvasLayoutTransform {
    pub capture_rect: Rect,        // source, physical px
    pub source_size: (u32, u32),   // screen.mp4 px
    pub content_rect: Rect,        // screen drawn on canvas, canvas px (template/pad/crop)
    pub scale: f64,                // content_rect.w / visible source width
}
impl CanvasLayoutTransform {
    pub fn cursor_norm_to_canvas(&self, nx: f64, ny: f64) -> (f64, f64);     // nx,ny in captureRect
    pub fn content_norm_to_canvas(&self, nx: f64, ny: f64) -> (f64, f64);    // nx,ny in screen-content
    pub fn source_px_to_canvas(&self, sx: f64, sy: f64) -> (f64, f64);
    pub fn canvas_to_content_norm(&self, cx: f64, cy: f64) -> (f64, f64);    // инверсия для hit-test/UI
}
```

| Данные | Нормированы в | Пересчёт | Обоснование |
|---|---|---|---|
| `cursor.json` samples (x,y) | `captureRect` | `cursor_norm_to_canvas` | курсор приклеен к контенту под кроп/letterbox |
| zoom center / keyframes | screen-content | zoom применяется в content-space → `content_rect` | зум вокруг точки контента |
| `annotations.json` (x,y,w,h) | screen-content | `content_norm_to_canvas` | аннотация на экране, не уезжает в чёрную полосу |
| captions (maxWidthPct/bottomMarginPct) | output-canvas | canvas-space | капшены — UI зрителя, по низу финального кадра |
| `camera.layout` slot | output-canvas | template/camera.layout (C3) | камера — элемент раскладки финального кадра |
| cursor `sizePx`, pulse radius | output-canvas px | `sizePx` в canvas-px (фиксированный размер на выходе) | |

### E0.10 Precedence / backward compatibility (§12)

```text
1. schemaVersion=1 остаётся; все новые поля #[serde(default)]; отсутствие = default.
2. Legacy-алиасы (burnMode, preset, audio, speed) читаются ТОЛЬКО при отсутствии канона.
3. Оба поля присутствуют → канон побеждает; расхождение значений → warning "legacy '<x>' ignored".
4. При записи документа legacy-поля НЕ сериализуются.
5. Неизвестный schemaVersion>1 → hard error (как сейчас).
```

## 2. E1 — Headless export MVP

### E1.1 Export pipeline (MVP)

**Input:** project dir or RenderDocument JSON.  
**Output:** MP4 file + export report JSON.

**Renderer backend (HIGH-1):** E1 uses `RendererBackend::FfmpegFilter`, `ParityGrade::Approximate`. GPU compositor path is E3+.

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
RenderDocument { schema_version, project_id, source, canvas, timeline, tracks, export, preview }
Timeline { duration_ms, segments[] }
Segment { id, start_ms, end_ms, enabled }
ScreenTrack { enabled, crop, transform, opacity }
CameraTrack { enabled, file, offset_ms, layout, transform }
CursorTrackRef { enabled, file, render? }
ZoomTrack { enabled, mode, maxScale, minScale, deadzone, speedLimit, easeMs, paddingPx, keyframes[] }
AnnotationsTrack { enabled, file, render{mode,fallback,...} }  // burnMode legacy alias
CaptionsTrack { enabled, file, format, render{mode,fallback,...} }
ExportRequest { project_dir?, document?, output_path, overwrite, ffmpeg_path?, ffprobe_path? }
ExportReport — единый канон, см. `ARCH-wrece5spec.md §8` (renderer/encoder/layout/annotations/captions/metadata/thumbnail/fallbacks[])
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