# ARCH W-REC-E4-SPEC — Editor/export engine E4 impl spec (Live preview parity) (read-only)

ОТ: t4 (ARCH) -> КОМУ: ALICE (t1) / DEVIN (post-flip impl)  
Дата: 2026-12-01  
Режим: **spec only, no code**. Основано на `ARCH-wreceditor.md` (E0-E5), `ARCH-wrece0spec.md`/E1, `ARCH-wrece2spec.md`, `ARCH-wrece3spec.md`. E4 зависит от E3 compositor; этот spec определяет контрактные точки и не дублирует E3 rendering internals.

## 0. Scope

Разложение **E4 — Live preview parity (XL)**: frame cache, scrub, playback, GPU preview surface integration with Tauri window/webview, performance and memory caps.

### In scope
- Preview session model (play/pause/scrub/seek) over same RenderDocument/timeline as export.
- Frame cache API and eviction policy.
- Playback clock and A/V sync contract (preview path).
- GPU preview surface contract for Tauri desktop/webview integration.
- Performance budgets, memory caps, degrade/fallback behavior.
- CLI/debug hooks and test plan.

### Out of scope
- Full NLE UI implementation (only engine contracts/hooks).
- New annotation/caption rendering logic beyond E3 contracts.
- Cloud preview/render.
- Pixel-perfect identity guarantee across every GPU vendor; target is practical parity with deterministic tolerances where documented.

## 1. Dependency contract with E3

E4 consumes E3, it does not redefine it.

### 1.1 Required E3 contracts

Сигнатуры — канон E0 §E0.8 (`TimelineResolver`, `AssetContext`, `FrameInput`, `Compositor{backend,parity_grade,render_frame}`, `FrameReport`); E4 не переопределяет их.

| Contract | E3 provides | E4 uses |
|---|---|---|
| `RenderDocument` | additive tracks/config including annotations/captions/zoom/cursor | single source of truth for preview and export |
| `Compositor::render_frame(input, output_time, target)` | compose base scene + cursor/zoom + annotations/captions into GPU texture/RGBA target | preview frame generation on scrub/playback |
| `TimelineResolver` | source<->output time mapping, segment cuts | seek/scrub/playback clock mapping |
| `AssetContext` | fonts, cursor sprites, shape resources | shared immutable resources across preview session |
| `ExportReport` sub-objects (warnings/fallbacks/renderer) | renderer/fallback decisions — единый отчёт C4, `RenderReport` не существует как отдельный тип | preview diagnostics surface |

### 1.2 Preview/export parity rule

```text
Preview/export parity rule:
- Эталон parity: preview(GpuCompositor) vs export(GpuCompositor) — толеранс Exact (hash/SSIM по документу).
- export(FfmpegFilter) помечается ParityGrade::Approximate; НЕ сравнивается с GPU-превью.
  Для него parity-тест сравнивает два прогона FfmpegFilter между собой (детерминизм), не с превью.
- Любое расхождение GpuCompositor↔GpuCompositor сверх толеранса — баг.
- RendererBackend и ParityGrade пишутся в ExportReport.renderer.
```

Preview may use lower-quality decode/cache, half-res proxy, or dropped frames under load; export must not.

## 2. RenderDocument preview path extensions (additive)

```json
{
  "preview": {
    "enabled": true,
    "resolution": "full",
    "targetFps": 30,
    "maxCachedFrames": 90,
    "maxCacheMb": 512,
    "decodeAheadSeconds": 2.0,
    "decodeBehindSeconds": 1.0,
    "audioEnabled": true,
    "lowLatencyScrub": true
  }
}
```

Fields:
- `resolution`: `full | half | quarter | auto`.
- `targetFps`: preview cap; export uses document/canvas fps.
- `maxCachedFrames` / `maxCacheMb`: hard caps; both enforced, lower effective limit wins.
- `decodeAheadSeconds/decodeBehindSeconds`: cache window around playhead.
- `lowLatencyScrub`: prefer nearest/cached/lower-res frame for interactive scrub.

All fields optional/defaulted. Unknown >1 schema behavior unchanged from E0.

## 3. Architecture

```text
Tauri UI (timeline/scrub/play controls)
  -> preview commands/events (IPC)
      -> PreviewSession
          -> PlaybackClock
          -> FrameCache
          -> DecodeScheduler (ffmpeg sidecar decode workers)
          -> E3 Compositor (wgpu)
          -> PreviewSurface presenter
              -> Tauri native child window / GPU surface handle
              -> fallback RGBA bitmap to webview (debug/compat only)
```

### 3.1 Main components

| Component | Responsibility |
|---|---|
| `PreviewSession` | owns state for one open document/project; play/pause/seek/scrub; emits state/events |
| `PlaybackClock` | authoritative preview time; handles play rate, pause, seek, frame stepping |
| `DecodeScheduler` | plans decode jobs around playhead; prioritizes nearest frames; cancels stale jobs |
| `FrameCache` | stores decoded/composited frames keyed by output frame/time+quality tier; eviction by LRU+window |
| `CompositorAdapter` | thin wrapper over E3 compositor; no rendering logic duplication |
| `PreviewSurface` | presents GPU texture to desktop window; reports resize/dpi/format |
| `PreviewAudio` (optional MVP+) | audio playback synced to clock; can be disabled initially with explicit warning |

## 4. Frame cache API (contract)

Public engine API shape (spec-level):

```text
CacheKey { output_frame_index: u64, quality: QualityTier, document_rev: String }
QualityTier = Full | Half | Quarter

FrameCache::get(key) -> Option<CachedFrame>
FrameCache::put(key, frame) -> PutResult { evicted: Vec<CacheKey>, bytes: usize }
FrameCache::invalidate(range|document_rev) -> usize
FrameCache::stats() -> CacheStats { entries, bytes, hits, misses, evictions }
FrameCache::set_limits(max_frames, max_bytes)
```

`CachedFrame` metadata: `output_t_ms`, `width`, `height`, `format`, `gpu_texture?`/`cpu_rgba?`, `last_used`, `bytes_estimate`.

Rules:
- Cache keyed by `document_rev` — sha256 канон-JSON пиксель-влияющей части по E0 §E0.6 (encode/preview-параметры исключены: правка crf/preset/preview не инвалидирует кэш). Любое изменение полей R → новый rev.
- LRU eviction, but protected window: frames near playhead within `behind/ahead` are less evictable.
- Hard memory cap enforced before/after put; never exceed cap by more than one in-flight frame.
- GPU textures may be downscaled or demoted to CPU/RGBA only if explicitly configured; default keep GPU when possible.

## 5. Playback, scrub, seek

### 5.1 PlaybackClock

States: `idle | ready | playing | paused | scrubbing | seeking | error`.

Commands:
- `open(document)`
- `play(rate=1.0)`
- `pause()`
- `seek(output_t_ms)` (precise)
- `scrub(output_t_ms)` (interactive, low-latency)
- `step(delta_frames)`
- `close()`

Events:
- `state_changed`
- `time_updated { output_t_ms, frame_index }`
- `frame_presented { output_t_ms, quality, latency_ms }`
- `cache_stats`
- `warning/error`

### 5.2 Scrub behavior

- `lowLatencyScrub=true`: show nearest cached frame immediately, then refine to exact/full-quality frame when ready.
- Scrub cancels stale decode/render jobs older than current scrub target generation.
- No audio pops: audio muted or micro-faded during active scrub.

### 5.3 Playback behavior

- Clock drives target output frame by document fps.
- If render late: drop display frame, never block clock indefinitely; present latest completed frame and record dropped-preview metric.
- Seek during playback: cancel in-flight old generation, re-prime cache window.

## 6. GPU preview surface + Tauri/webview integration

### 6.1 Preferred path: native GPU surface

- Create wgpu surface against a native child window/handle owned by Tauri window (platform-specific integration layer in desktop app).
- Engine renders into swapchain-compatible texture and presents directly.
- Webview overlays UI controls; webview does not own video pixels.

Contract:
- `attach_surface(window_handle, size_px, dpi_scale) -> SurfaceId`
- `resize_surface(surface_id, size_px, dpi_scale)`
- `detach_surface(surface_id)`
- `present(frame)`

### 6.2 Fallback path: bitmap bridge (compat/debug)

- Engine readbacks RGBA frame to shared memory / IPC buffer / canvas image.
- Used only when native surface unavailable or for debugging; explicitly marked lower perf.
- Not the default export-parity path.

### 6.3 Tauri integration

Desktop commands/events (spec names):

| Command/Event | Direction | Purpose |
|---|---|---|
| `editor_preview_open` | UI->Rust | create PreviewSession from project/document |
| `editor_preview_play/pause/seek/scrub/step/close` | UI->Rust | playback control |
| `editor_preview_resize` | UI->Rust | surface resize/DPI change |
| `editor_preview_state` | Rust->UI event | time/state/quality/warnings |
| `editor_preview_stats` | Rust->UI event | cache/fps/dropped/latency stats |

UI timeline remains webview; pixels presented via native GPU surface. No webview canvas as export/preview truth.

## 7. Performance and memory caps

### 7.1 Defaults (initial)

| Setting | Default | Note |
|---|---:|---|
| `maxCachedFrames` | 90 | ~3s at 30fps |
| `maxCacheMb` | 512 | hard cap, lower of frames/bytes wins |
| `decodeAheadSeconds` | 2.0 | playback lookahead |
| `decodeBehindSeconds` | 1.0 | scrub backtrack |
| `targetFps` | 30 | preview cap |
| `resolution` | auto | drops to half/quarter under pressure |

### 7.2 Degrade ladder

Under pressure (decode/render over budget or memory cap hit):
1. Reduce cache window.
2. Drop preview fps (present every Nth frame).
3. Switch `resolution` full -> half -> quarter (auto mode only).
4. Disable non-critical overlays in preview only? **No by default**; parity preferred. Only if explicitly user-enabled "performance mode".
5. Pause decode-ahead and keep current frame.

All degrade actions emit warnings/stats.

### 7.3 Memory accounting

- CPU RGBA bytes = width*height*4.
- GPU texture bytes estimated by format/size; include mip/aux only if allocated.
- Cache stats exposed to UI and logs.

## 8. Test plan

### Unit
- PlaybackClock: play/pause/seek/scrub/step state transitions, generation cancellation.
- FrameCache: LRU eviction, window protection, maxFrames/maxBytes enforcement, invalidation on document_rev.
- Timeline mapping: preview seek/scrub uses same E1/E2/E3 resolver as export.

### Integration (feature-gated)
- Preview session opens project, seeks to arbitrary time, returns/presents frame.
- Scrub burst: stale jobs cancelled, last target wins.
- Playback loop: dropped-preview frames counted under forced slow decode, clock continues.
- Resize/DPI change: surface resize without crash/leak.

### Parity smoke (ffmpeg-gated / golden)
- For selected timestamps, export frame and preview frame hash/SSIM within documented tolerance.
- Segment cut boundaries, cursor overlay, zoom, annotation/caption frames match export path.

### Performance/memory
- Cache never exceeds configured max bytes/frames.
- Long scrub/play session shows no unbounded memory growth.
- Degrade ladder triggers and recovers.

## 9. Risks / guards

- **Tauri surface integration complexity:** platform-specific window handle/surface lifecycle; isolate behind `PreviewSurface` trait.
- **Decode seek latency:** ffmpeg sidecar seeking can be slow; use decode-ahead window and nearest-frame scrub.
- **A/V sync drift:** preview audio optional in MVP; if enabled, clock must be master and drift corrected.
- **GPU memory pressure:** enforce caps, downscale, evict aggressively.
- **Parity gaps:** same compositor contract mandatory; log renderer/quality tier in debug.

## 10. Definition of done (E4)

- PreviewSession supports open/play/pause/seek/scrub/step/close with deterministic clock behavior.
- FrameCache enforces maxFrames/maxBytes with LRU+window eviction and stats.
- GPU preview surface can attach/resize/detach in Tauri desktop path; fallback bitmap bridge documented.
- Preview uses same RenderDocument/timeline/E3 compositor contracts as export.
- Memory caps and degrade ladder prevent unbounded growth; tests cover cache bounds, scrub/playback, and parity smoke.