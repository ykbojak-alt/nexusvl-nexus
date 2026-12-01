# ADR-E0-003 — MVP annotation burn-in

**Status:** accepted (W-ED-E0-IMPL)

E1 burns annotations via ffmpeg `subtitles=` filter + generated ASS
(`export/annotations.rs` remaps normalized timed docs onto the output
timeline, splitting across segment cuts). The GPU compositor path
(`render.mode = gpu_compositor`) is E3; until then `render.fallback =
ass_overlay` is honored and recorded as a `FallbackEntry` in the report —
fallbacks are never silent.
