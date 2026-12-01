# ARCH W-REC-E3-SPEC — Editor/export engine E3 impl spec (annotations/captions GPU compositor) (read-only)

ОТ: t4 (ARCH) -> КОМУ: ALICE (t1) / DEVIN (post-flip impl)  
Дата: 2026-12-01  
Режим: **spec only, no code**. Основано на `ARCH-wreceditor.md` (E0-E5), `ARCH-wrece0spec.md`, `ARCH-wrece2spec.md`, R4 `project.rs` annotations contract, E1 ASS burn-in path.

## 0. Scope

Разложение **E3 — Annotations/captions in GPU compositor** на impl-tasks. Цель: заменить ASS-overlay export path для поддерживаемых kinds GPU-композицией (wgpu + glyphon), сохранив детерминированный headless export и fallback на ASS для неподдерживаемых/legacy случаев.

### In scope
- GPU compositor path for annotation overlays: text, box, highlight, arrow (MVP subset; degrade with warning if unsupported).
- glyphon text rendering for annotations and captions.
- Caption track import: SRT/ASS (minimum viable parser/import), mapped to internal caption model.
- RenderDocument additive tracks for annotations/captions render config.
- Export path: decode screen/camera -> compose GPU overlays -> encode ffmpeg; ASS fallback retained.
- CLI/reporting/test plan.

### Out of scope
- Full live preview editor parity (E4).
- Advanced motion graphics/keyframe animation editor.
- Complex rich-text layout beyond MVP (multi-font inline markup, RTL/bidi full perfection can be phased; MVP targets LTR/common cases).
- Blur/mask/background removal effects.

## 1. Inputs / contracts

### 1.1 Annotations artifact (R4 canonical)

`annotations.json` (`AnnotationDocument`):

```json
{
  "version": 1,
  "items": [
    {
      "id": "ann_01",
      "kind": "text|box|highlight|arrow",
      "startMs": 1000,
      "endMs": 2500,
      "x": 0.1, "y": 0.1, "w": 0.2, "h": 0.08,
      "text": "Click here",
      "color": "#FFD400",
      "opacity": 1.0,
      "strokePx": 4,
      "fontSizePx": 32,
      "filled": false
    }
  ]
}
```

Rules:
- `version==1`; unknown >1 hard error.
- Coords normalized 0..1 in **screen-content space** (нарисованный прямоугольник экрана), не output canvas. Пересчёт через `CanvasLayoutTransform` (E0 §E0.9).
- `endMs == null` means until end of effective timeline.
- Kinds: `text, box, highlight, arrow`. R4 ASS path supported text/box; E3 adds GPU rendering for supported kinds and keeps ASS fallback.

### 1.2 Captions input (E3)

Supported imports (MVP):
- `.srt` — standard timecodes + plain text.
- `.ass/.ssa` — import basic Dialogue lines (start/end/text/style name minimal mapping); advanced ASS overrides may be preserved as raw fallback or warned.

Imported captions normalize into `CaptionDocument v1`:

```json
{
  "version": 1,
  "items": [
    { "id": "cap_01", "startMs": 1000, "endMs": 2400, "text": "Hello", "style": "default" }
  ],
  "styles": {
    "default": { "fontFamily": "Inter", "fontSizePx": 42, "color": "#FFFFFF", "outlineColor": "#000000", "outlinePx": 2, "bgColor": null, "align": "bottom-center" }
  }
}
```

## 2. RenderDocument additive extensions

```json
{
  "tracks": {
    "annotations": {
      "enabled": true,
      "file": "annotations.json",
      "render": {
        "mode": "gpu_compositor",
        "fallback": "ass_overlay",
        "supportedKinds": ["text","box","highlight","arrow"],
        "fontFamily": "Inter",
        "defaultTextColor": "#FFFFFF"
      }
    },
    "captions": {
      "enabled": false,
      "file": "captions.srt",
      "format": "srt",
      "render": {
        "mode": "gpu_compositor",
        "fallback": "ass_overlay",
        "style": "default",
        "maxWidthPct": 0.86,
        "bottomMarginPct": 0.08
      }
    }
  }
}
```

Rules:
- Additive/defaulted fields; old documents parse. Поля уже в E0 §E0.2, эта фаза добавляет только impl-tasks.
- `mode`: канон `gpu_compositor | ass_overlay | none` (`tracks.annotations.render.mode`); `burnMode` — legacy-алиас (E0 §E0.2/§E0.10).
- `fallback`: used when GPU path unavailable or kind unsupported. `ass_overlay` retains E1 behavior.
- For captions, `ass_overlay` may use ffmpeg subtitles/ass filter directly from original ASS or generated ASS.

## 3. Crate/file layout additions

`crates/nexusvl-editor-engine`:

```text
src/
  annotations/
    mod.rs
    loader.rs          # annotations.json v1 load/validate
    model.rs           # normalized annotation/caption models
    layout.rs          # normalized->pixel layout, text wrapping boxes
  captions/
    mod.rs
    srt.rs             # SRT parser/import
    ass_import.rs      # minimal ASS/SSA dialogue import
    normalize.rs       # to CaptionDocument
  gpu/
    mod.rs             # wgpu device/context, feature-gated
    compositor.rs      # frame compose passes; implements E0 Compositor trait
    text.rs            # glyphon text rendering
    shapes.rs          # box/highlight/arrow pipelines
    overlay.rs         # RGBA overlay texture for composition
  export/
    gpu_export.rs      # decode->gpu compose->encode loop
    ass_fallback.rs    # existing E1 ASS path adapter
  assets/
    fonts/             # bundled license-safe fonts (Inter/Roboto/Noto subset as needed)
```

H2 contract: `gpu/compositor.rs` implements `Compositor`; timeline/resolver path implements `TimelineResolver`; `AssetContext` shared immutable per session/export (E0 §E0.8).

Cargo features:

| Feature | Default | Purpose |
|---|---:|---|
| `wgpu` | no | GPU compositor/export |
| `glyphon` | no | text/caption rendering |
| `captions-import` | yes | SRT/ASS import parsers, no GPU dep |

E3 default headless export remains possible without wgpu by selecting `ass_overlay` fallback.

## 4. Implementation tasks

| ID | Task | Files | Acceptance |
|---|---|---|---|
| E3-T1 | Annotation loader/validator v1 | `annotations/loader.rs`, `model.rs` | loads v1, rejects >1, clamps coords/times, unknown kind warned |
| E3-T2 | Caption import SRT | `captions/srt.rs` | parses standard SRT, normalizes to CaptionDocument |
| E3-T3 | Caption import ASS/SSA minimal | `captions/ass_import.rs` | imports Dialogue lines; unsupported overrides warned/fallback noted |
| E3-T4 | RenderDocument E3 schema | `document.rs` | additive tracks.annotations.render, tracks.captions; old docs parse |
| E3-T5 | GPU compositor scaffold (feature `wgpu`) | `gpu/mod.rs`, `gpu/compositor.rs` | creates headless wgpu device/surface-equivalent texture target; deterministic render loop |
| E3-T6 | glyphon text renderer | `gpu/text.rs` | renders annotation text and captions with font size/color/outline/bg |
| E3-T7 | Shape renderer | `gpu/shapes.rs` | box/highlight/arrow render; filled/outline/opacity supported |
| E3-T8 | GPU export pipeline | `export/gpu_export.rs` | decode frames, composite overlays per output frame/time, encode ffmpeg |
| E3-T9 | ASS fallback integration | `export/ass_fallback.rs` | unsupported kinds/GPU unavailable fall back to ASS; warnings in report |
| E3-T10 | CLI/reporting | `bin/nexusvl-render.rs` | validate reports caption/annotation modes, fallback decisions; export report includes renderer used |
| E3-T11 | Tests/fixtures | `tests/*` | unit + ffmpeg-gated smoke; GPU tests feature-gated/skipped appropriately |

## 5. Render pipeline

### 5.1 Frame pipeline (GPU export)

```text
RenderDocument + resolved artifacts
  -> timeline/output frame clock (E1/E2)
  -> decode source frame(s) at output time (screen, optional camera)
  -> layout base scene (background/screen/camera)
  -> resolve active annotations/captions for frame time
  -> GPU pass: draw base + shapes + glyphon text into RGBA target
  -> readback/encode frame to ffmpeg stdin (or gpu->encode path later)
  -> mux audio
```

### 5.2 Timing/segments

- Annotation/caption times are source timeline ms; remap through E1 enabled segments to output timeline.
- Items crossing cut boundaries are clipped. `endMs==null` resolves to effective source end before remap.
- Deterministic ordering: by startMs, then z/index/id.

### 5.3 Coordinate/layout

- Normalized x/y/w/h -> output canvas pixels.
- Text layout uses glyphon metrics with canvas DPI/scale factor 1 for deterministic export unless configured.
- Caption wrapping respects `maxWidthPct`; bottom-center alignment default.

### 5.4 Unsupported/fallback

| Case | Behavior |
|---|---|
| `mode=gpu_compositor`, wgpu feature unavailable | warn, use `fallback` |
| kind unsupported by GPU renderer | warn, render other kinds via GPU; unsupported kind via ASS fallback only if safe/isolated, else skip+warn |
| glyphon/font missing | warn, use bundled fallback font |
| SRT/ASS parse error | validation/export error for hard parse fail; warning for recoverable line skip |

Fallback must never silently change text content; it may change visual fidelity with warning.

## 6. Export path

### 6.1 GPU compositor export (feature `wgpu`/`glyphon`)

- Headless offscreen target (wgpu texture). No window/surface required.
- For MVP, CPU readback to RGBA/BGRA pipe into ffmpeg is acceptable; optimize later.
- Audio: copy from screen where possible; re-encode AAC when filter graph requires.

### 6.2 ASS fallback export

- Keep E1 `ass_overlay` path for `mode=ass_overlay` or fallback.
- Captions SRT can be converted to ASS for styling parity or passed through ffmpeg subtitles filter where sufficient.

### 6.3 Renderer selection

`effective_renderer = requested_mode if available_and_supported else fallback else error`

Report — единый `ExportReport` (C4, канон в E0 §E1.3 / E5 §8): `renderer{requested,effective,backend,parityGrade}` + структурированный `fallbacks[]{layer:"renderer",requested,effective,reason}`; плоские `fallbackReasons[]`/`requestedRenderer` упразднены.

## 7. CLI / reporting

### CLI
```text
nexusvl-render validate --project <dir>
nexusvl-render export --project <dir> --out out.mp4
nexusvl-render export --document render.json --out out.mp4
nexusvl-render captions import --in captions.srt --out captions.json
```

`captions import` is optional if implemented in same crate; can also be `document` subcommand.

### Export report additions

```json
{
  "renderer": {
    "requested": "gpu_compositor",
    "effective": "ass_overlay",
    "backend": "ffmpeg_filter",
    "parityGrade": "approximate"
  },
  "fallbacks": [
    { "layer": "renderer", "requested": "gpu_compositor", "effective": "ass_overlay", "reason": "wgpu feature not enabled" }
  ],
  "annotations": { "total": 12, "rendered": 10, "skipped": 2 },
  "captions": { "total": 120, "rendered": 120, "format": "srt" }
}
```

## 8. Test plan

### Unit
- Annotation loader: v1 ok, >1 error, coord/time clamp, unknown kind warning.
- SRT parser: basic, multiline, BOM, CRLF, malformed cue skip/warn.
- ASS minimal import: Dialogue lines map to captions; unsupported overrides warned.
- Timeline remap: annotations/captions clipped across segment cuts.
- Layout: normalized -> pixel, wrapping, bottom-center caption placement.

### GPU/headless integration (feature-gated)
- `wgpu+glyphon` export with text/box/highlight/arrow overlay produces mp4; smoke-check frames contain overlay change.
- Caption SRT overlay renders at expected times.
- Missing font falls back to bundled font warning.

### Fallback integration (ffmpeg-gated)
- `mode=gpu_compositor` without wgpu feature -> ASS fallback warning, export succeeds for supported kinds.
- Unsupported kind in ASS-only path -> skipped with warning, no crash.

### Determinism/robustness
- Same inputs+document -> stable export report counts.
- No panic on empty annotations/captions.
- Temp files cleaned.

## 9. Risks / guards

- **GPU portability/readback perf:** start with offscreen wgpu + readback; optimize later. Keep ASS fallback.
- **Glyphon/wgpu version compatibility:** pin compatible versions; isolate behind feature flags.
- **Font licensing:** bundle only license-safe fonts and record in THIRD_PARTY_NOTICES.
- **ASS feature gap:** ASS supports rich styling; GPU MVP may not match all overrides. Be explicit in fallback/warnings.
- **A/V sync:** overlay composition must use same output frame clock as E1/E2.

## 10. Definition of done (E3)

- RenderDocument accepts additive annotation/caption render config.
- Annotations v1 and SRT/ASS-minimal caption import load/validate/deterministically remap through segments.
- With `wgpu+glyphon`, headless export renders supported annotation kinds and captions via GPU compositor.
- Without GPU features or for unsupported cases, export falls back to ASS/skip with explicit warnings and report fields.
- Tests cover loader/import/remap, GPU-gated smoke, and fallback behavior.