// W-076 — ComfyUI frame helpers. Pure, no React and no imports, so
// node --experimental-strip-types loads it and dev/mock.ts can reuse the exact
// filter the UI relies on. A "pair" is two consecutively numbered PNG frames
// (first → last); the run skips every pair whose first frame is BELOW the
// chosen start frame — a pair starting exactly at startFrame is kept.

/** Structural pair — matches store.ts ComfyPair (first/last/hasPrompt). */
export type FramePair = { first: string; last: string };

/** Leading number in a frame name: "007.png" → 7, "frame-014.png" → 14. */
export function frameNumber(name: string): number {
  const m = name.match(/\d+/);
  return m ? parseInt(m[0], 10) : 0;
}

/**
 * Drop pairs whose first frame is below `startFrame`. A pair starting exactly
 * at `startFrame` is KEPT (>= comparison). startFrame ≤ 0 keeps everything.
 */
export function pairsFromFrame<T extends FramePair>(pairs: T[], startFrame: number): T[] {
  if (!(startFrame > 0)) return pairs.slice();
  return pairs.filter((p) => frameNumber(p.first) >= startFrame);
}
