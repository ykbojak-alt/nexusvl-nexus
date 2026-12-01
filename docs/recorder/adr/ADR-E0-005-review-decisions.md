# ADR-E0-005 — CODEX-wedreview contract decisions (C1–C5, HIGH-1..3)

**Status:** accepted (W-ED-E0-IMPL) — pending ARCH spec-fix wave landing;
this ADR records the decisions the code implements so spec patches can
converge on them.

- **C1 render mode:** `tracks.annotations.render.mode` is canonical;
  `burnMode` survives only as a wire-compat alias. Precedence:
  `render.mode > burnMode`, applied by `AnnotationTrack::effective_mode()`.
  `render.mode:none` disables the track even when `enabled` is set.
  Same pattern for `tracks.captions` (E3).
- **C2 export config:** `export.preset` is the canonical preset id;
  `presetId` is a serde alias into the same field — no second namespace.
  E0 `speed` (x264 preset) retained; E5 flat fields (`container`,
  `videoCodec`, `quality`, `crf`, `bitrateKbps`, `fps`, `resolution`,
  `aspect`, `layoutTemplate`, `hwAccel`, `encoder`, `metadata`,
  `thumbnail`) are additive optional overrides. `audio` (E0 handling
  mode: aac/copy/none) and `audioCodec` (E5 codec) are distinct concepts.
- **C3 camera layout:** `export.layoutTemplate` (E5) overrides
  `tracks.camera.layout` when set — one winner, documented.
- **C4 report:** `ExportReport` (export.rs) is the single report type for
  export AND preview diagnostics; `RenderReport` is a type alias. It now
  carries `document_rev`, `backend: RendererBackend`, `warnings`,
  structured `fallbacks[]` and the ffmpeg argv.
- **C5 document_rev:** `RenderDocument::revision()` = SHA-256 hex over
  canonical JSON of pixel-affecting inputs (source file names, canvas,
  timeline, tracks, export) — `projectId`, `source.projectDir` (serde
  skip) and `preview` excluded. Single implementation point; E4 cache
  keys and E5 job equality must call it.
- **HIGH-1 parity:** `RendererBackend { FfmpegFilter, GpuCompositor }` in
  `compositor.rs`; `GpuCompositor` is the reference, `FfmpegFilter` the
  approximation that converges as E2/E3 land.
- **HIGH-2 trait contracts:** `TimelineResolver` (impl by
  `SegmentResolver` over `SegmentPlan`), `Compositor::render_frame`,
  `AssetContext` (project-dir-confined asset resolution) — pure traits,
  no wgpu dep, shared by preview and export.
- **HIGH-3 coordinates:** `layout::CanvasLayoutTransform` — normalized
  content coords ↔ canvas px bridge; cursor (source space) and
  annotations (canvas space) both route through it; E5 layout templates
  reuse it with different screen rects.
- **MED-1 schema completeness:** the full E2–E5 additive surface is
  declared in schema v1 (`tracks.zoom`, `tracks.captions`,
  `tracks.cursor.render`, `annotations.render`/`captions.render`,
  `preview`, extended `export`) — all `#[serde(default)]`, old docs parse.
