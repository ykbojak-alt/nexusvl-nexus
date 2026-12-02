# E4P parity evidence — CPU(ASS) vs GPU(gpu_overlay .mov) overlay paths

Generated 2026-12-03 (W-070-E4P-PARITY). Synthetic project: testsrc
960×540@30 8s + sine audio; overlays = annotations (filled box, text,
highlight, arrow) + captions.srt (3 cues) + one `LayerKind::Text` clip
("TEXT CLIP / SECOND LINE", align 7 @ 640,300). Both exports produced by
`nexusvl-render export --document render_<mode>.json` on the same
`build_render_document` output; only `tracks.{annotations,captions}.render.mode`
differed (`ass_overlay` vs `gpu_compositor`, fallback `ass_overlay`).

## Files

- `overlay_parity_metrics.json` — per-timestamp diff metrics (6 frames)
  plus per-region breakdown. `pct_*` = % of region pixels with max-channel
  |diff| > 16/255; `mean_abs` = mean abs diff.
- `cpu_t*.png` / `gpu_t*.png` — full frames at t=0.75/2.5/5.0.
- `diff_t*.png` — amplified (×8) red heatmap of |diff|.
- `boxfill_cpu_left_gpu_right_t2.50.png` — box-fill close-up, CPU left /
  GPU right.

## Findings

### F1 — FIXED (b43ae38): premultiplied-alpha double application

**Original finding (pre-fix artifacts superseded — metrics.json/PNGs below
are the POST-FIX re-run):** the GPU `.mov` intermediate stored
premultiplied RGB + straight alpha; ffmpeg `overlay` composited it as
straight → semi-transparent prims contributed `fill·α²`.

Post-fix verification (ALICE `b43ae38`, unpremultiply on GPU readback):
- box interior pixel now `(88,181,182)` GPU vs `(88,184,184)` CPU —
  intended ~35% fill on both paths;
- whole-frame %px>16 dropped **11.8–19.0% → 1.75–8.63%**;
- box region %px>16 dropped **99.4–99.7% → 4.3–14.0%** (residual =
  outline style: ASS dark `\bord` vs GPU colored stroke, plus edge AA);
- far-field noise floor unchanged (~0.5–0.8%) — no new artifacts.

Original evidence retained for the record: decoded `.mov` probe frame
showed fill pixel `(89,0,0,89)` (premultiplied RGB); buggy GPU output
`(31,171,172)` = `src·0.65 + premult(89,18,18)·0.35` exactly.

### F2 — Expected rasterization divergence (glyphon vs libass)

Caption band and text-clip regions differ at glyph edges only:
`captions_band` 1–13% px >16 (grows with on-screen text amount),
`text_clip` region 4–24%. This is the documented "visually equivalent,
not identical" class — SSIM grade (S1-PREP) measured 0.978/29.6dB at
720p, consistent with edge-only diffs.

### F3 — Structural divergence by design

`highlight` + `arrow` annotation kinds have no ASS equivalent — CPU
export warns "2 annotation item(s) skipped"; GPU renders them. In the
`highlight_arrow` region this produces ~93% px diff while active
(t=2.5–5.0). Parity contract: ASS path degrades, GPU is the reference.

### F4 — Codec noise floor

`far_field` (outside all overlay rects): 0.48–0.94% px >16,
mean_abs ≈1.2–1.5 — x264 re-encode noise on busy testsrc, present even
where overlays are absent. Any parity threshold must sit above this.

## Region caveat

`highlight_arrow` rect overlaps the text-clip glyph area, so its
t=0.75/1.5/7.0 values (~16%) are text-clip rasterization diff, not
highlight content (inactive then).
