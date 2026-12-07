// W-074-P13: transition catalogue mapping (spec 04-effects.md §transitions).
//
// The 154-package catalogue carries 28 `kind:"transition"` packages. The
// engine (tracks.ts `TRANSITION_KINDS`) can only draw a subset of them as
// clip-edge transitions; the rest are shaders with no ffmpeg path yet. This
// module is the single source of truth for "which catalogue transition maps to
// which engine kind", so the page can show the mapping and disable the rest.
//
// The mapping is deliberately total over the 28 ids (see transitions.test.ts):
// every package either has a `TransitionKind` here or is listed in
// UNSUPPORTED, and nothing is silently missing.

import type { TransitionKind } from "../tracks";

/** Catalogue id → engine transition kind, for packages the engine renders. */
export const TRANSITION_MAP: Record<string, TransitionKind> = {
  // kind wipe
  "concat.blinds": "wipe",
  "concat.clock-wipe": "wipe",
  "concat.iris": "wipe",
  "concat.linear-wipe": "wipe",
  "concat.luma-wipe": "wipe",
  "concat.shape-wipe": "wipe",
  // kind dissolve
  "concat.blur-dissolve": "dissolve",
  "concat.dissolve": "dissolve",
  "concat.mosaic": "dissolve",
  // kind dip
  "concat.fade-black": "dip",
  "concat.fade-white": "dip",
  // kind slide_left
  "concat.push": "slide_left",
  "concat.slide": "slide_left",
  // kind zoom_in
  "concat.zoom-blur-transition": "zoom_in",
  "concat.zoom-transition": "zoom_in",
};

/**
 * Catalogue transitions the engine does not draw yet (shaders, no ffmpeg
 * backend). Kept explicit so the page tells the truth instead of offering a
 * dead button, and so the test can assert the table covers every package.
 */
export const UNSUPPORTED: string[] = [
  "concat.cube",
  "concat.doors",
  "concat.film-burn",
  "concat.flash-transition",
  "concat.glitch-transition",
  "concat.glitch-warp",
  "concat.light-leak-flash",
  "concat.light-leak-transition",
  "concat.rgb-split-wipe",
  "concat.ripple",
  "concat.spin",
  "concat.swirl",
  "concat.whip-pan",
];

/** The engine kind for a catalogue transition id, or null when unsupported. */
export function transitionKindOf(id: string): TransitionKind | null {
  return TRANSITION_MAP[id] ?? null;
}

/** Ranges the apply controls allow, mirroring the clip triplebar contract. */
export const DURATION_MIN_MS = 100;
export const DURATION_MAX_MS = 3000;
export const DURATION_DEFAULT_MS = 500;
