# Effect packages (built-in)

These `effect.toml` files are the **audio** packages of Concat v0.2.13
(`crates/concat-effects/packages/`), copied verbatim so our engine can
render them with ffmpeg alone.

- Origin: Concat v0.2.13 — https://github.com/concat (AGPL-3.0-or-later).
- License: AGPL-3.0-or-later, the same licence as this repository.
- Why only the audio ones: every visual package in Concat (44 `effect`
  + 57 `filter`) is a **WGSL shader** — it has no ffmpeg chain. Our
  engine is ffmpeg-only today, so the visual packages are honest
  placeholders in the UI ("Soon") and warn at render time
  ("has no ffmpeg backend — not rendered").

What changed against Concat's files: **nothing**. The manifest format
(2), the parameter list and the `[ffmpeg]` chain templates are used as
they are, which is what makes them portable.

If a visual package gains an ffmpeg chain upstream, drop its folder
here — the engine picks it up from the same list.

## Our own visual packages (`nexus.*`)

Concat's visual packages are WGSL shaders, so we wrote our own twelve
visual packages with plain ffmpeg chains (`nexus.*/effect.toml`) — the
first visual packages the engine can really render, through the same
`[ffmpeg] chain` template as the audio ones.

- Origin: ours (W-074-P4-B). No third-party code — only ffmpeg filter
  names and their documented options.
- Licence: the same as this repository.
- Every chain was run through ffmpeg 9.0.2 before it was committed, and
  the compiled defaults are pinned by unit tests.
- They are **size-safe on purpose**: a chain must not change the frame
  size, because the export composites the placed frame onto the canvas.
  Filters that change the geometry (rotate, crop) are deliberately
  absent.
- One exception is possible now: the export hands every video chain the
  frame size it runs at (`width`/`height` in scope), so a chain that
  changes the size can put it back — that is how `nexus.pixelate` scales
  the picture down and back to the exact frame size.
- A visual package rides the **video** chain of its clip, an audio
  package the **audio** chain. A package on a clip that has no chain of
  that kind warns instead of being pushed into the wrong filter graph
  (ffmpeg would refuse the whole export over one misplaced filter).

## The WGSL packages (`concat.*` with a shader)

W-075 (track C) brought Concat's **visual** packages in: six of them
(`concat.adjust`, `concat.flicker`, `concat.posterize`,
`concat.remove-black`, `concat.vignette`, `concat.white-balance`) with
their `effect.wgsl` beside their manifest, copied verbatim.

- Origin: Concat v0.2.13 - the same origin and licence as the audio
  packages above (AGPL-3.0-or-later).
- What changed against Concat's files: **nothing** - the manifest and the
  shader are used as they are, which is what makes them portable.
- The engine stitches a package's shader into the host contract
  (`src/wgsl/`) and has naga parse and validate the result. The packages
  copied here are the ones the host can carry: a single pass, format 2.
  Concat's 23 multi-pass packages are not copied yet.
- **They do not draw yet.** Batch 1 builds and checks the module; the GPU
  pipeline is the next step. Until then the UI badges them "Soon", like any
  visual package without an ffmpeg chain.