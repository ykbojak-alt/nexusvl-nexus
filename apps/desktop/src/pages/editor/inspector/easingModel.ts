// W-074 P16: pure geometry for the cubic-bézier easing editor. No React, no
// "./x.css", no "@/..." imports, and NO runtime import of keyframes (only a
// type import, erased at build) — so the test loads the real file under plain
// `node --experimental-strip-types`, the repo's keymap.ts pattern.
//
// The curve is drawn with the SAME solver export uses: `bezierProgress` takes
// the engine's `sampleTrack` (keyframes.ts) as an argument and runs a two-key
// 0→1 track carrying this easing through it. The engine's `cubicBezier` is not
// exported, so this is how we reuse it rather than duplicate it. Callers pass
// `sampleTrack`; the test passes it too (from keyframes.ts, which has no
// imports of its own and thus loads directly).
//
// Every control coordinate is clamped to 0..1: the engine's `Easing::points_ok`
// rejects anything outside (`document.rs` fails the whole document), so the UI
// must never write such a point.

import type { KeyEasing, KeyframeTrackData } from "../keyframes";

export type BezierPoints = { x1: number; y1: number; x2: number; y2: number };

/** The two non-linear presets, identical to the inspector's easing select. */
export const EASING_PRESETS = {
  "ease-in": { x1: 0.42, y1: 0, x2: 1, y2: 1 },
  "ease-out": { x1: 0, y1: 0, x2: 0.58, y2: 1 },
} as const;

/** `KeyframeTrack::sample`-shaped function (keyframes.ts `sampleTrack`). */
export type Sampler = (track: KeyframeTrackData, at: number) => number | null;

/** Clamp one coordinate into 0..1 (engine `points_ok` domain). Non-finite → 0. */
export function clamp01(v: number): number {
  return !Number.isFinite(v) ? 0 : Math.min(1, Math.max(0, v));
}

/** A key's easing as editable control points; linear → the identity line
 *  (0,0)-(1,1); unknown → undefined (no editable geometry, leave untouched). */
export function pointsOf(e: KeyEasing | undefined): BezierPoints | undefined {
  if (!e || e.type === "linear") return { x1: 0, y1: 0, x2: 1, y2: 1 };
  if (e.type === "bezier")
    return { x1: clamp01(e.x1), y1: clamp01(e.y1), x2: clamp01(e.x2), y2: clamp01(e.y2) };
  return undefined;
}

/** Wire `KeyEasing` for a bezier from (clamped) control points. */
export function bezierEasing(p: BezierPoints): KeyEasing {
  return {
    type: "bezier",
    x1: clamp01(p.x1),
    y1: clamp01(p.y1),
    x2: clamp01(p.x2),
    y2: clamp01(p.y2),
  };
}

/** Eased progress 0..1 for a bezier via the injected engine sampler. `tx` is
 *  clamped to 0..1. `null` from the sampler (empty track) is impossible here —
 *  the synthetic track always has two keys — but fall back to identity anyway. */
export function bezierProgress(p: BezierPoints, tx: number, sample: Sampler): number {
  const t = Math.min(1, Math.max(0, tx));
  const v = sample(
    {
      param: "__easing",
      keys: [
        { at: 0, value: 0 },
        { at: 1, value: 1, easing: bezierEasing(p) },
      ],
    },
    t,
  );
  return v ?? t;
}

/** SVG polyline points for the curve in a `size`-square viewBox (y flipped so
 *  progress goes up). Densely sampled from the same solver as export. */
export function curvePath(p: BezierPoints, size: number, sample: Sampler, samples = 64): string {
  const out: string[] = [];
  for (let i = 0; i <= samples; i++) {
    const tx = i / samples;
    const ty = bezierProgress(p, tx, sample);
    out.push(`${(tx * size).toFixed(2)},${((1 - ty) * size).toFixed(2)}`);
  }
  return out.join(" ");
}
