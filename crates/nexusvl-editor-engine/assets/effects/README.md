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
