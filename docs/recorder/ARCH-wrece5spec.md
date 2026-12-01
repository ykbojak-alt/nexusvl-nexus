# ARCH W-REC-E5-SPEC — Editor/export engine E5 impl spec (Polish/export presets) (read-only)

ОТ: t4 (ARCH) -> КОМУ: ALICE (t1) / DEVIN (post-flip impl)  
Дата: 2026-12-01  
Режим: **spec only, no code**. Основано на `ARCH-wreceditor.md` (E0-E5), `ARCH-wrece0spec.md`..`ARCH-wrece4spec.md`. E5 полирует export path поверх E1-E4 контрактов и не дублирует compositor/preview internals.

## 0. Scope

Разложение **E5 — Polish/export presets (M-L)**: presets, quality, hw encoder selection, progress/cancel/retry, metadata, thumbnails, social aspect ratios/layout templates.

### In scope
- Export preset model and built-in preset catalog.
- Quality/encoder selection policy (hw preferred when safe, software fallback).
- Export job lifecycle: progress, cancel, retry, resumable-safe failure semantics.
- Output metadata embedding and thumbnail/poster generation.
- Social aspect ratios and layout templates (canvas fit, padding, safe areas).
- CLI/reporting/test plan.

### Out of scope
- Cloud render farm / distributed encoding.
- Full video editor publishing integrations (YouTube/TikTok upload APIs).
- AI reframing/subject tracking.
- New rendering primitives beyond E2/E3; E5 consumes existing render pipeline.

## 1. RenderDocument additive extensions

```json
{
  "export": {
    "presetId": "mp4-1080p30-balanced",
    "container": "mp4",
    "videoCodec": "h264",
    "audioCodec": "aac",
    "audioPolicy": "copy_if_aac_else_aac",
    "encoderPreset": "veryfast",
    "quality": "balanced",
    "crf": 20,
    "bitrateKbps": null,
    "fps": 30,
    "resolution": { "w": 1920, "h": 1080 },
    "aspect": "16:9",
    "layoutTemplate": "screen-center",
    "safeMarginPct": 0.0,
    "hwAccel": "auto",
    "encoder": "auto",
    "metadata": { "title": "", "artist": "NexusVL", "comment": "" },
    "thumbnail": { "enabled": true, "atMs": 0, "path": null }
  }
}
```

Rules:
- Additive/defaulted; old E0 docs parse. Поля уже в E0 §E0.2, эта фаза добавляет только impl-tasks.
- `encoderPreset` — ffmpeg `-preset` для libx264/libx265 (E0 legacy `speed` маппится сюда, единое имя с ffmpeg-семантикой `ultrafast..veryslow`).
- `audioPolicy` — `copy|reencode` политика аудио (E0 legacy `audio:"copy_or_aac"` → `copy_if_aac_else_aac`).
- `hwAccel/encoder=auto` resolves through capability probe. Explicit values may fail with structured error if unavailable.
- `resolution/aspect/layoutTemplate` affect output canvas/layout; source timeline/content unchanged.

## 2. Preset model

### 2.1 Preset schema

```text
ExportPreset {
  id: string
  label: string
  container: mp4|mov|webm
  videoCodec: h264|hevc|vp9|av1? (MVP may limit)
  audioCodec: aac|opus
  quality: draft|balanced|high|archive   // "archive" = very low CRF / high bitrate (h264 not lossless; report marks it)
  resolution: {w,h} | "source"
  fps: number | "source"
  aspect: 16:9|9:16|1:1|4:5|source
  layoutTemplate: string
  encoderPolicy: auto|hw_prefer|sw_only
  defaultCrf/bitrate
}
```

### 2.2 Built-in presets (MVP)

| ID | Use | Container/codec | Default |
|---|---|---|---|
| `mp4-1080p30-balanced` | general | mp4/h264+aac | 1920x1080, 30fps, CRF 20 |
| `mp4-1080p60-high` | smooth motion | mp4/h264+aac | 1920x1080, 60fps, CRF 18 |
| `mp4-720p30-draft` | fast preview share | mp4/h264+aac | 1280x720, 30fps, CRF 23 |
| `mp4-vertical-1080x1920` | shorts/reels | mp4/h264+aac | 9:16, layout template |
| `mp4-square-1080` | social square | mp4/h264+aac | 1:1 |
| `source-match-archive` | archival-ish | mp4/h264+aac or source-aware | source res/fps, high quality |

Catalog is data-driven (JSON/TOML in assets/config), not hardcoded in UI only.

## 3. Quality / encoder selection

### 3.1 Probe and policy

Reuse/extend encoder probe logic (existing recorder hw probe experience): detect available encoders via ffmpeg `-encoders` and short smoke encode.

Selection order for `encoderPolicy=auto|hw_prefer`:
1. platform-preferred hw encoder (nvenc/qsv/amf/videotoolbox where applicable)
2. compatible hw fallback
3. software fallback (`libx264/libx265/libvpx-*`)

For `sw_only`, skip hw.

### 3.2 Capability matrix

```text
EncoderCapability {
  name, codec, hw: bool, pixelFormats[], maxWidth?, maxHeight?, supportsCrf?, supportsBitrate?, notes
}
```

If selected encoder cannot satisfy requested resolution/pixel format/profile, emit warning and fall back to compatible encoder with `effectiveEncoder` in report.

### 3.3 Quality mapping

| Quality | Intent | Typical mapping |
|---|---|---|
| draft | fast | lower bitrate/higher CRF, faster preset |
| balanced | default | CRF ~20 h264 |
| high | quality | CRF ~18, slower preset allowed |
| lossless-ish | archive | very low CRF / high bitrate; large files |

Exact values per codec; report resolved values.

## 4. Export job lifecycle

### 4.1 Job model

```text
ExportJob {
  id, document_rev, preset_id, output_path, state,
  progress: { percent, stage, frame?, totalFrames?, etaMs? },
  startedAt, finishedAt?, error?, warnings[], attempt
}
```

`document_rev` — sha256 канон-JSON пиксель-влияющей части документа по E0 §E0.6 (encode/preview-параметры исключены). Job identity = `(document_rev, export.fps, export.*encode-params)`; `retry` переиспользует `document_rev` и `presetId`, но пере-пробует encoder, если не запинен как known-good (см. E0 §E0.6 «Правила потребителей»).

States: `queued | probing | rendering | encoding | muxing | thumbnailing | completed | cancelled | failed`.

### 4.2 Progress / cancel / retry

- Progress events emitted at least every 500ms or N frames.
- `cancel(job_id)` sets cancellation token; pipeline stops at safe boundary, cleans temp files, state `cancelled`.
- `retry(job_id, overrides?)` creates new attempt; default reuses resolved preset but re-probes encoder unless explicitly pinned and known good.
- Retry policy: manual retry in MVP; optional auto-retry once on transient encoder failure with software fallback.

### 4.3 Failure semantics

- No partial final output published on failure; write to temp file then atomic rename/move on success.
- Temp dir per job: `<output>.nexusvl-export.tmp/` or app temp with job id; cleaned on success/cancel/failure (best effort).
- Error report includes stage, ffmpeg exit, stderr tail (bounded), effective encoder.

## 5. Metadata and thumbnails

### 5.1 Metadata

Embed with ffmpeg metadata flags when container supports:
- `title`, `artist/author`, `comment`, `creation_time`, `encoder=NexusVL`.
- Preserve source creation time optionally.

Report metadata written/skipped by container support.

### 5.2 Thumbnails

- Generate poster frame at `thumbnail.atMs` (default 0 or first visible non-empty frame).
- Output `jpg/png` next to export or in project artifacts as configured.
- For social presets, also allow aspect-cropped thumbnail template (optional).
- Use ffmpeg single-frame extraction/render; avoid full export rerun.

## 6. Social aspect ratios / layout templates

### 6.1 Aspect targets

`16:9, 9:16, 1:1, 4:5, source`.

### 6.2 Layout templates

| Template | Behavior |
|---|---|
| `screen-center` | fit screen into canvas, letterbox/pad background |
| `screen-fill-crop` | fill canvas, crop edges |
| `screen-top-camera-bottom` | vertical/social stack layout |
| `camera-pip` | camera overlay preserved; repositioned by safe layout |
| `blur-bg-fill` | optional later; MVP may fallback to solid/padded bg |

Template resolves to deterministic layout transforms over E1/E2 screen/camera/background composition. Captions/annotations remain in output canvas space; safe-margin option avoids social UI overlays.

Разрешение конфликта `camera.layout` ↔ `layoutTemplate` (C3):
```text
slot = template.resolve_camera_slot(canvas)          // Rect | None
if slot is None:
    camera_rect = camera_layout_to_rect(camera.layout, canvas)  // bottom-right/... → Rect
else:
    camera_rect = slot
    if camera.layout was explicitly set: warn("camera.layout ignored by layoutTemplate")
```
- `screen-center` / `screen-fill-crop`: слот камеры `null` → действует `camera.layout`, `camera.transform` (если задан) поверх слота.
- `screen-top-camera-bottom` / `camera-pip`: слот камеры задан шаблоном → `camera.layout` игнорируется; явно заданный `camera.layout` → warning.
- `screen::enabled=false` или `camera::enabled=false` — соответствующий слот резолвится в `None`, шаблон деградирует (warning).

`layoutTemplate` меняет `content_rect`; все оверлеи пересчитываются через `CanvasLayoutTransform` (E0 §E0.9), поэтому стабильны под crop/letterbox/стек (HIGH-3).

## 7. Files / crate additions

```text
crates/nexusvl-editor-engine/src/
  export/
    presets.rs         # preset catalog/load/resolve
    encoder_probe.rs   # hw/sw capability probe
    job.rs             # job state machine, progress, cancel, retry
    metadata.rs        # ffmpeg metadata args
    thumbnail.rs       # poster extraction
    layout_templates.rs# aspect/layout resolution
  document.rs          # additive export fields
  error.rs             # structured export errors
```

Desktop/Tauri (spec target):
- `editor_export_start`, `editor_export_cancel`, `editor_export_retry`, `editor_export_status`, `editor_export_presets`.
- progress events `editor://export-progress`.

## 8. CLI / reporting

### CLI
```text
nexusvl-render presets
nexusvl-render export --project <dir> --preset mp4-1080p30-balanced --out out.mp4
nexusvl-render export --project <dir> --aspect 9:16 --layout screen-center --out out.mp4
nexusvl-render thumbnail --project <dir> --at 1500 --out poster.jpg
```

### Export report

Единый канон `ExportReport` — см. `ARCH-wrece0spec.md` §E1.3 / CODEX C4 (поля `renderer{requested,effective,backend,parityGrade}`, `encoder{requested,effective,hwAccel}`, `layout{template,canvas,aspect}`, `annotations`, `captions`, `metadata`, `thumbnail`, структурированный `fallbacks[]{layer,requested,effective,reason}`, `warnings`). Example:

```json
{
  "ok": true,
  "jobId": "exp_...",
  "documentRev": "sha256:9f2c...",
  "renderer": { "requested": "gpu_compositor", "effective": "ass_overlay", "backend": "ffmpeg_filter", "parityGrade": "approximate" },
  "encoder": { "requested": "auto", "effective": "libx264", "hwAccel": "none" },
  "layout": { "template": "screen-center", "canvas": { "w": 1920, "h": 1080 }, "aspect": "16:9" },
  "annotations": { "total": 12, "rendered": 10, "skipped": 2 },
  "captions": { "total": 120, "rendered": 120, "format": "srt" },
  "metadata": { "written": ["title", "encoder"] },
  "thumbnail": { "path": "poster.jpg", "atMs": 1500 },
  "fallbacks": [
    { "layer": "renderer", "requested": "gpu_compositor", "effective": "ass_overlay", "reason": "wgpu feature not enabled" },
    { "layer": "encoder",  "requested": "auto",            "effective": "libx264",     "reason": "hw probe failed" }
  ],
  "durationMs": 12345,
  "warnings": []
}
```

`fallbacks[].layer ∈ {renderer, encoder, graphics, layout}` — плоский `fallbackReasons[]` упразднён.

## 9. Test plan

### Unit
- Preset resolve/override: explicit fields override preset, resolved values reported.
- Encoder selection: hw preferred -> sw fallback when probe fails/unavailable.
- Aspect/layout templates: deterministic output canvas transforms for 16:9/9:16/1:1/4:5.
- Job state machine: queued->probing->...->completed/cancelled/failed; invalid transitions rejected.
- Metadata arg builder: container-supported fields only.

### Integration (ffmpeg-gated)
- Export with each built-in preset produces playable mp4/mov/webm as supported.
- Cancel mid-export leaves no partial final file; temp cleaned.
- Retry after forced encoder failure succeeds with software fallback.
- Thumbnail generated at requested time.
- Vertical/square layout exports preserve annotations/captions within canvas.

### Performance/robustness
- Progress events monotonic percent (0-100).
- No temp-file leak on cancel/failure.
- hw probe timeout/failure does not block sw-only export.

## 10. Risks / guards

- **HW encoder variability:** driver/ffmpeg build differences; always keep sw fallback and report effective encoder.
- **Aspect/layout regressions:** captions/camera/zoom can be clipped; use safe margins and golden fixtures.
- **Cancel safety:** terminate ffmpeg/child processes and clean temp atomically.
- **Preset sprawl:** keep built-in catalog small/data-driven; allow custom preset file later.

## 11. Definition of done (E5)

- RenderDocument accepts additive export preset/quality/layout/metadata/thumbnail config.
- Built-in presets resolve to deterministic effective export settings; hw auto-selection falls back to software with report.
- Export jobs expose progress, cancel, retry; no partial final files left on failure/cancel.
- Metadata embedding and thumbnail generation work for supported containers.
- Social aspect ratios/layout templates produce correct output canvases; tests cover presets, fallback, cancel/retry, and layout fixtures.