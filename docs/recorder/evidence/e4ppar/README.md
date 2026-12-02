# E4P parity evidence — CPU(ASS) vs GPU(gpu_overlay .mov) overlay paths

**Decision doc — W-070-E4P-CLOSEOUT.** Quantifies the two overlay render
paths on identical input and records the parity contract: what must match,
what is allowed to diverge, and when the GPU leg is skipped.

Generated 2026-12-03. Re-run post-F1-fix (`b43ae38` unpremultiply on GPU
readback; artifacts refreshed `2bef476`).

## Path pair under test (named)

| leg | `tracks.annotations.render.mode` / `tracks.captions.render.mode` | pipeline |
|---|---|---|
| **CPU** | `ass_overlay` | remap → generated `.ass` → ffmpeg `subtitles` burn (libass) |
| **GPU** | `gpu_compositor` (fallback `ass_overlay`) | `frame_prims` → wgpu/glyphon → RGBA → qtrle `.mov` → ffmpeg `overlay` |

Driver: `nexusvl-render document --project <dir> --out render.json`, patch
`tracks.{annotations,captions}.render.mode`, then
`nexusvl-render export --project <dir> --document render_<mode>.json --out <mode>.mp4`.
Text clips (`LayerKind::Text`) ride the captions overlay doc on both paths
(`textclips::merge_into`), so they are covered by the same comparison.

## Fixture

`D:\Temp\e4ppar\proj` (regenerate per Reproduce below): testsrc
960×540@30 8s + sine; annotations = filled box + text + highlight +
arrow; `captions.srt` 3 cues; `layers.json` one text clip
("TEXT CLIP / SECOND LINE", align 7 @ 640,300).

## Tolerance per metric (decision)

| metric | definition | GPU-present bar | no-adapter bar |
|---|---|---|---|
| whole-frame %px>16 | % pixels with max-channel \|diff\|>16/255 | ≤ ~10% (measured 1.75–8.63%) | ≥0.999 SSIM-equivalent: identical ASS fallback |
| `annotation_box` region | fill+outline rect | fill matches (post-F1); edge/outline style may differ | identical |
| `captions_band` / `text_clip` | glyph areas | edge-only diffs allowed (glyphon≠libass) | identical |
| `highlight_arrow` region | GPU-only kinds | structural diff EXPECTED (F3) | n/a — ASS skips, warns |
| `far_field` (no overlays) | codec noise floor | ≤ ~1% px>16 (measured 0.48–0.77%) | identical |

Grading implementation: `e2e_gpu_cpu_parity_grade` (S1-PREP) gates the
same contract with ffmpeg `ssim`/`psnr`: **SSIM_All ≥ 0.90,
PSNR_avg ≥ 28 dB** (measured 0.9780 / 29.57 dB @720p30).

## Capability-skip rule

- `gpu_overlay::compiled()` false (no `wgpu`+`glyphon` features) or
  `gpu_overlay::available()` false (no adapter) → the GPU leg is **not
  run**; export falls back to `ass_overlay` per `TrackRender.fallback`,
  and parity assertions compare identical-path outputs (SSIM ≥ 0.999).
- Evidence artifacts on adapter-less machines: mark the GPU column
  `skipped: no adapter` — never substitute a software-rasterized fake.
- This machine: NVIDIA adapter present, `backend: "gpu_compositor"`
  confirmed in both export reports.

## Findings register

- **F1 — FIXED (`b43ae38`).** GPU `.mov` stored premultiplied RGB +
  straight alpha; `overlay` composited as straight → semi-transparent
  prims at ~α² (box fill 35%→~12%). Post-fix: fill pixel
  `(88,181,182)` GPU ≈ `(88,184,184)` CPU. Box region diff
  99.4–99.7% → 4.3–14.0% (residual = outline style + edge AA).
- **F2 — documented divergence (not a bug).** glyphon vs libass text
  rasterization: caption band 1–13% px>16, text-clip zone 4–24% px>16.
  Edge-only; covered by SSIM/PSNR tolerance above.
- **F3 — documented divergence (not a bug).** `highlight`/`arrow`
  annotation kinds have no ASS equivalent → CPU export warns
  "2 annotation item(s) skipped"; GPU renders them (~93% px diff in that
  region while active). GPU path is the parity reference.
- **F4 — noise floor.** x264 re-encode on testsrc: 0.5–0.9% px>16
  far-field even with no overlays — all thresholds sit above it.

## Text-clip zone coverage (4–24% explained)

Text clips convert to caption items (`textclips::collect` →
`merge_into`) and render as glyphon text on GPU vs libass on CPU —
identical content, different rasterizers. The 4–24% px>16 in
`text_clip`/`highlight_arrow` regions is F2 edge divergence plus the
region's overlap with caption-band glyphs at cue boundaries; it is NOT
missing content (both paths emit the text — verified by pixel presence
and the `e2e_text_clips_*` e2e asserts). Where text-clip style uses
`align`/`x`/`y` placement, both paths honor the same anchor contract.

## Artifacts

- `overlay_parity_metrics.json` — 6 timestamps × whole-frame + 5 regions
  (post-fix revision noted inside).
- `cpu_/gpu_/diff_t{0.75,2.50,5.00}.png` — frames + ×8 diff heatmaps.
- `boxfill_cpu_left_gpu_right_t2.50.png` — box-fill close-up.

## Reproduce

```bash
cargo build -p nexusvl-editor-engine --features cli,wgpu,glyphon --bin nexusvl-render
# project: screen.mp4 (testsrc 960x540@30 8s+sine), project.json,
#   annotations.json, captions.srt, layers.json (text clip) — see
#   D:\Temp\e4ppar\proj or regenerate per fixture description above
nexusvl-render document --project proj --out render.json
# set tracks.{annotations,captions}.render={mode,fallback} per leg
nexusvl-render export --project proj --document render_<mode>.json --out <mode>.mp4
# per-frame |diff| via ffmpeg rawvideo rgb24 → numpy (scripts:
#   D:\Temp\e4ppar\{diff_metrics,full_metrics,analyze,probe}.py)
```
