# ARCH W-REC-E2-SPEC — Editor/export engine E2 impl spec (cursor + zoom) (read-only)

ОТ: t4 (ARCH) -> КОМУ: ALICE (t1) / DEVIN (post-flip impl)  
Дата: 2026-12-01  
Режим: **spec only, no code**. Основано на `ARCH-wreceditor.md` (E0-E5), `ARCH-wrece0spec.md` (E0+E1), R3 cursor contract (`crates/nexusvl-recorder/src/cursor.rs`), R4 project artifacts.

## 0. Scope

Разложение **E2 — Cursor + zoom FX** на конкретные impl-tasks поверх `nexusvl-editor-engine` (E0/E1). Цель: headless export с cursor overlay и auto-zoom/follow из `cursor.json`, детерминированно, без webview/live-FX engine.

### In scope
- Cursor track loader/validator (`cursor.json` v1).
- Cursor smoothing/resampling to output timeline.
- Cursor sprite/shape rendering in export (headless).
- Zoom-follow transform generation (deadzone, max speed, easing, bounds clamping).
- Click pulse/highlight hooks — **data-contract ready**, rendered only when click events exist (R3 MVP has Move+shape; Down/Up optional R3.1).
- RenderDocument v1 additive extensions for cursor/zoom config.
- CLI/document/export support and ffmpeg-gated tests.

### Out of scope
- Live preview UI (E4).
- GPU glyphon text/captions editor (E3).
- Full wgpu compositor parity (separate track; E2 may add optional wgpu path but default is headless ffmpeg).
- ML auto-editing, smart scene detection.
- Recording-time cursor capture (done in R3).

## 1. Inputs / contracts

### 1.1 Cursor artifact (R3, canonical)

`cursor.json`:

```json
{
  "version": 1,
  "captureRect": { "x": 0.0, "y": 0.0, "w": 1920.0, "h": 1080.0 },
  "scaleFactor": 1.0,
  "samples": [
    { "t": 0.016, "x": 0.5, "y": 0.25, "kind": "move", "shape": "default" }
  ]
}
```

Rules:
- `version==1` required; unknown >1 hard error.
- `t` seconds since capture epoch / recording timeline t=0.
- `x,y` normalized 0..=1 in capture rect; clamp on load.
- `kind`: `move|down|up`. R3 MVP usually only `move`.
- `shape` optional; default `default`.
- Missing cursor.json => cursor track disabled with warning, export continues.

### 1.2 Compatibility with R4 project

E2 consumes `project.json`/RenderDocument source refs from E0. Cursor file is resolved relative to project dir. Timeline segment cuts (E1) remap cursor sample times to output timeline.

## 2. RenderDocument additive extensions

E0 document already has `tracks.cursor { enabled, file }`. E2 adds optional config blocks; all defaulted for backward compat.

```json
{
  "tracks": {
    "cursor": {
      "enabled": true,
      "file": "cursor.json",
      "render": {
        "visible": true,
        "sizePx": 24,
        "shapeSprites": "system-default-v1",
        "smoothing": { "mode": "spring", "stiffness": 180, "damping": 24, "maxDtMs": 50 },
        "clickPulse": { "enabled": true, "radiusPx": 24, "durationMs": 280, "opacity": 0.35 }
      }
    },
    "zoom": {
      "enabled": false,
      "mode": "auto_follow",
      "maxScale": 1.8,
      "minScale": 1.0,
      "deadzone": { "x": 0.18, "y": 0.14 },
      "speedLimit": { "panPerSec": 0.9, "zoomPerSec": 1.2 },
      "easeMs": 180,
      "paddingPx": 24,
      "keyframes": []
    }
  }
}
```

Schema rules:
- All E2 fields `#[serde(default)]` / optional in JSON. Поля уже в E0 §E0.2, эта фаза добавляет только impl-tasks.
- `zoom.keyframes` allows manual override later: `{tMs, scale, centerX, centerY, easeMs}`.
- Zoom validation ranges: `deadzone` 0..0.45, `maxScale` 1.0..4.0, `minScale` 1.0..maxScale, `easeMs` 0..2000, `speedLimit.* >= 0`; clamp on load + warning.
- `shapeSprites` is an id; actual assets resolved by engine asset pack.
- `burnMode` — legacy-алиас, см. E0 §E0.2; рендерер выбирает `tracks.annotations.render.mode`, курсор/zoom он не затрагивает.

## 3. Crate/file layout additions

Inside `crates/nexusvl-editor-engine`:

```text
src/
  cursor/
    mod.rs              # public cursor API
    loader.rs           # cursor.json parse/validate/version
    smooth.rs           # resample + smoothing/spring
    shape.rs            # shape id -> sprite asset mapping
    pulse.rs            # click pulse events (Down/Up)
  zoom/
    mod.rs
    follow.rs           # auto-follow center from smoothed cursor
    keyframes.rs        # manual keyframe evaluation/merge
    bounds.rs           # clamp scale/center to canvas
  export/
    cursor_overlay.rs   # headless cursor overlay plan (ffmpeg filter graph or intermediate frames)
    zoompan.rs          # zoom transform to ffmpeg filter expressions/segments
  assets/
    cursors/            # packaged cursor sprites (svg/png), license-safe
```

Feature flags: keep `headless` default. `wgpu` remains optional; E2 default implementation should not require wgpu.

## 4. E2 implementation tasks

| ID | Task | Files | Acceptance |
|---|---|---|---|
| E2-T1 | Cursor loader/validator | `cursor/loader.rs` | loads v1, rejects >1, clamps coords, warns on missing/empty |
| E2-T2 | Timeline remap for cursor samples | `cursor/mod.rs`, `timeline/*` | samples remapped across E1 segment cuts; t monotonic in output |
| E2-T3 | Smoothing/resampler | `cursor/smooth.rs` | produces per-frame cursor positions at canvas fps; no jitter spikes; deterministic |
| E2-T4 | Shape sprite mapping/assets | `cursor/shape.rs`, `assets/cursors/*` | default/pointer/text/resize shapes map to sprites; unknown -> default |
| E2-T5 | Click pulse events | `cursor/pulse.rs` | Down/Up generate pulse overlays; Move-only track gives no pulses, no error |
| E2-T6 | Zoom follow solver | `zoom/follow.rs`, `zoom/bounds.rs` | center follows cursor with deadzone/speed limit; never exceeds bounds |
| E2-T7 | Zoom keyframes/merge | `zoom/keyframes.rs` | manual keyframes override/merge with auto-follow by config |
| E2-T8 | RenderDocument E2 schema | `document.rs` | additive fields serde default; old E0 docs parse |
| E2-T9 | Headless export integration | `export/cursor_overlay.rs`, `export/zoompan.rs`, `export/mod.rs` | ffmpeg export can render cursor overlay; zoom enabled/disabled; segment cuts respected |
| E2-T10 | CLI/reporting | `bin/nexusvl-render.rs` | validate reports cursor/zoom warnings; export report includes cursor/zoom flags |
| E2-T11 | Tests/fixtures | `tests/*` | unit + ffmpeg-gated smoke tests |

## 5. Headless rendering strategy (MVP)

**Renderer backend (HIGH-1):** E2 headless export uses `RendererBackend::FfmpegFilter`, `ParityGrade::Approximate`. Same-compositor GPU parity is E3/E4 concern.

### 5.1 Cursor overlay

Two acceptable MVP implementations (choose one, keep contract stable):

**A. Pre-rendered cursor overlay video (recommended for determinism)**
- Generate transparent MOV/PNG sequence/WebM-alpha intermediate from smoothed cursor samples at output fps/size.
- Overlay onto screen via ffmpeg `overlay` filter after zoom/layout composition.
- Pros: deterministic, easy sprite/pulse rendering, avoids huge filter expressions.

**B. FFmpeg filter-only**
- Use `overlay` with static sprite + per-frame expressions / sendcmd. Complex for shapes/pulses; less maintainable.

Spec recommendation: **A** for MVP, behind internal implementation detail; public contract is RenderDocument + export result.

### 5.2 Zoom

- Convert zoom solver output to per-frame camera transform (scale + center).
- For headless ffmpeg path, implement as segmented `crop/scale` or `zoompan`-equivalent strategy. Prefer deterministic precomputed segments over long dynamic expressions when possible.
- Must preserve output canvas size and aspect; clamp to source bounds.

### 5.3 Segment cuts

- Apply E1 segment mapping before cursor/zoom solving, or solve in source time and remap carefully. Preferred: map to output timeline once, then solve/render in output time to avoid drift.
- Click pulses crossing cut boundaries are clipped/dropped deterministically.

## 6. Data model details

### CursorSample (loaded)

```text
t: f64 seconds
x: f64 0..1
y: f64 0..1
kind: move|down|up
shape: CursorShape (default if missing)
```

### SmoothedCursorFrame

```text
frame: u32
t_ms: u64
x: f64
y: f64
shape: CursorShape
visible: bool
```

### ZoomFrame / ZoomKeyframe

```text
ZoomFrame { t_ms, scale, center_x, center_y }
ZoomKeyframe { t_ms, scale, center_x, center_y, ease_ms? }
```

All coordinates in normalized output/capture space unless explicitly pixel fields; pixel conversion happens at render boundary.

## 7. CLI / API additions

### Rust API
- `load_cursor_track(path) -> CursorTrack`
- `smooth_cursor(track, timeline, fps, cfg) -> SmoothedCursorTrack`
- `solve_zoom(track, canvas, timeline, cfg) -> ZoomPlan`
- `export_headless(...)` already exists; gains cursor/zoom behavior when enabled.

### CLI
```text
nexusvl-render validate --project <dir>     # reports cursor/zoom availability/warnings
nexusvl-render export --project <dir> --out out.mp4
nexusvl-render export --document render.json --out out.mp4
```

No new required flags for MVP; cursor/zoom controlled by RenderDocument. Optional debug flags later: `--dump-cursor-frames`, `--dump-zoom-plan`.

## 8. Test plan

### Unit
- Cursor loader: accepts v1, rejects v2, clamps x/y, missing shape defaults.
- Smoothing: stable output at fixed fps, no NaN/Inf, deterministic given same input.
- Segment remap: cursor timestamps remapped across cuts; order preserved.
- Zoom solver: deadzone prevents micro-jitter, speed limit respected, bounds clamped.
- Keyframes: manual keyframe overrides auto-follow at specified times.

### Integration (ffmpeg-gated)
- Project with cursor.json, zoom disabled -> export has visible cursor overlay.
- Zoom enabled -> output dimensions unchanged, motion present (smoke via frame sampling/hash/ffprobe).
- Move-only cursor.json (no Down/Up) -> no click pulses, no error.
- Missing cursor.json with cursor.enabled=true -> warning, export succeeds without cursor.
- Multi-segment cut + cursor/zoom -> no desync/drift at segment boundaries.

### Fixtures
- `fixtures/project_v1_cursor/` with small screen.mp4 + cursor.json.
- `fixtures/project_v1_cursor_clicks/` optional with Down/Up samples.

## 9. Risks / guards

- **Filter complexity/perf:** avoid giant dynamic ffmpeg expressions; prefer precomputed overlay/segments.
- **Desync at cuts:** solve in output timeline after E1 segment mapping.
- **Shape asset licensing:** use original/CC0/MIT-compatible sprites; record attribution if adapted.
- **Click events absent in R3 MVP:** treat as normal; click pulse disabled unless events exist.
- **Coordinate spaces:** курсор нормирован в `captureRect`; zoom — в screen-content; обе через `CanvasLayoutTransform` (E0 §E0.9).

## 10. Definition of done (E2)

- RenderDocument v1 accepts additive `tracks.cursor.render` and `tracks.zoom` config.
- Engine loads cursor.json v1, remaps through segments, smooths to output fps.
- Headless export can render cursor overlay and optional zoom-follow without wgpu dependency.
- Click pulses render when Down/Up events exist; Move-only tracks export cleanly.
- ffmpeg-gated smoke tests cover cursor overlay, zoom, missing cursor, segment cuts.