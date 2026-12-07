// W-075 P2 — dopesheet EDITING: pure operations on a clip's keyframe tracks.
// No React, no runtime imports (only `import type`, erased at build), so the
// test (dopesheet-edit.test.ts) loads the REAL code under plain
// `node --experimental-strip-types`, the repo's keyframes.test.ts pattern.
//
// The time bridge (keyframes.ts: contentTickAt / outMsAtContentTick /
// keyframeTickAt / TICKS_PER_MS) is passed in as `EditBridge` — the test and
// the Dopesheet component both build the same one from ./keyframes — so these
// functions reuse that bridge's formulas instead of duplicating them, while
// staying node-loadable (a runtime `import "./keyframes"` would not resolve
// under node and a `.ts` specifier would break tsc).
//
// Keys keep `at` = absolute source-media ticks (Rust ClipKey); tracks keep the
// existing ClipKeyframeTrack { param, keys } shape — no new fields in tracks.ts.

import type { ClipKey, ClipKeyframeTrack } from "./tracks";
import type { ClipTiming } from "./keyframes";

/** Structural clip timing (subset of TrackClip used by the time bridge). */
export type EditClip = ClipTiming;

/** The keyframes.ts functions these edits need, injected for node-loadability. */
export type EditBridge = {
  /** keyframes.ts `TICKS_PER_MS` (705_600). */
  ticksPerMs: number;
  /** keyframes.ts `outMsAtContentTick`. */
  outMsAtContentTick: (c: EditClip, contentTick: number) => number;
  /** keyframes.ts `keyframeTickAt` (snap-to-frame + clamp-to-range). */
  keyframeTickAt: (
    c: EditClip,
    outMs: number,
    opts?: { snapToFrames?: boolean; fps?: number },
  ) => number;
};

/** Options shared by the drag-move: where the clip lives, and the snap setting. */
export type MoveOptions = {
  clip: EditClip;
  fps: number;
  /** Snap the landed tick to the nearest output frame (timeline N / no Shift). */
  snapToFrames: boolean;
  bridge: EditBridge;
};

/** Replace one param's key list, leaving every other track untouched. */
function withKeys(
  tracks: ClipKeyframeTrack[],
  param: string,
  keys: ClipKey[],
): ClipKeyframeTrack[] {
  return tracks.map((tr) => (tr.param === param ? { ...tr, keys } : tr));
}

/**
 * Move the key at `index` of `param` to content tick `newAtTick`.
 *
 * Clamps to the clip's content range `[srcIn, srcOut]` in ticks, then (when
 * `snapToFrames`) snaps to the nearest output frame via the shared bridge
 * (`keyframeTickAt`) — the same snap the ruler uses, so a key dragged in the
 * dopesheet lands on the identical tick the ruler would give it. Keys are
 * re-sorted by `at` after the move.
 */
export function moveKey(
  tracks: ClipKeyframeTrack[],
  param: string,
  index: number,
  newAtTick: number,
  opts: MoveOptions,
): ClipKeyframeTrack[] {
  const track = tracks.find((tr) => tr.param === param);
  const keys = track?.keys;
  if (!track || !keys || index < 0 || index >= keys.length) return tracks;

  const { clip, fps, snapToFrames, bridge } = opts;
  const kpm = bridge.ticksPerMs;
  const minTick = clip.srcInMs * kpm;
  const maxTick = clip.srcOutMs * kpm;

  let at = Math.min(maxTick, Math.max(minTick, Math.round(newAtTick)));
  if (snapToFrames && fps > 0) {
    const outMs = bridge.outMsAtContentTick(clip, at);
    at = bridge.keyframeTickAt(clip, outMs, { snapToFrames: true, fps });
    at = Math.min(maxTick, Math.max(minTick, at)); // re-clamp after snap
  }

  const next = keys.map((k, i) => (i === index ? { ...k, at } : k)).sort((a, b) => a.at - b.at);
  return withKeys(tracks, param, next);
}

/**
 * Add a key at `atTick` with `value` (linear easing), creating the track on the
 * first key. Keys stay sorted by `at`; an existing key at the same tick is
 * replaced rather than duplicated (keeps Rust's strictly-increasing rule).
 */
export function addKey(
  tracks: ClipKeyframeTrack[],
  param: string,
  atTick: number,
  value: number,
): ClipKeyframeTrack[] {
  const at = Math.round(atTick);
  const fresh: ClipKey = { at, value, easing: { type: "linear" } };
  const idx = tracks.findIndex((tr) => tr.param === param);
  if (idx < 0) return [...tracks, { param, keys: [fresh] }];

  const kept = (tracks[idx].keys ?? []).filter((k) => k.at !== at);
  const next = [...kept, fresh].sort((a, b) => a.at - b.at);
  return withKeys(tracks, param, next);
}

/**
 * Remove the key at `index` of `param`. The track is dropped once it has no
 * keys left (matches the inspector panel, which treats an empty track as gone).
 */
export function removeKey(
  tracks: ClipKeyframeTrack[],
  param: string,
  index: number,
): ClipKeyframeTrack[] {
  const track = tracks.find((tr) => tr.param === param);
  const keys = track?.keys;
  if (!track || !keys || index < 0 || index >= keys.length) return tracks;

  const next = keys.filter((_, i) => i !== index);
  if (next.length === 0) return tracks.filter((tr) => tr.param !== param);
  return withKeys(tracks, param, next);
}

/** Clip fields `currentValue` reads (structural subset of TrackClip). */
type ValueSource = {
  opacity?: number | null;
  volume?: number | null;
  gainDb?: number | null;
};

/** The value a fresh key takes for `param` — the clip's current static field,
 *  mirroring the inspector panel (opacity/volume default 1, gain 0). */
export function currentValue(clip: ValueSource, param: string): number {
  switch (param) {
    case "opacity":
      return clip.opacity ?? 1;
    case "volume":
      return clip.volume ?? 1;
    case "gainDb":
      return clip.gainDb ?? 0;
    default:
      return 0;
  }
}
