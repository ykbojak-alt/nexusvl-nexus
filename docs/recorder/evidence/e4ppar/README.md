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

### F1 — CONFIRMED BUG: premultiplied-alpha double application (GPU path)

The GPU overlay intermediate stores **premultiplied RGB with straight
alpha**. Decoded `.mov` probe frame (64×48, box fill): pixel =
`(89,0,0,89)` — RGB already scaled by α=0.35 (would be `(255,0,0,89)`
for straight alpha). ffmpeg `overlay` treats the input as straight
alpha, so semi-transparent fills contribute `fill·α²` instead of
`fill·α`.

Pixel-level proof (t=2.5, box interior, src=(0,255,255)):
- intended 35% red blend → `(89,184,184)` — **CPU/ASS output matches
  exactly**;
- observed GPU `(31,171,172)` = `src·0.65 + (89,18,18)·0.35` — i.e.
  premultiplied RGB re-blended as straight. Effective fill ≈ 12% instead
  of 35%.

Consequence: every semi-transparent prim is too faint — filled boxes
(~3× too transparent), highlight fills, and **all antialiased glyph
edges** (text looks thinner/dimmer vs libass). Opaque content unaffected.
Root cause candidate: `wgpu::BlendState::ALPHA_BLENDING` in
`gpu/device.rs` produces premultiplied RGB in the target; readback →
rawvideo rgba → qtrle → `overlay` never unpremultiplies. Fix direction:
unpremultiply on readback (rgb/a where a>0) or emit straight-alpha.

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
