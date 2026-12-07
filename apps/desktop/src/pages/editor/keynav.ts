// W-075 P6 — key navigation over a clip's keyframe tracks. Pure, no React and
// no imports, so node --experimental-strip-types loads it directly. Ticks are
// absolute source ticks (keyframes.ts TICKS_PER_SECOND); the caller converts a
// found tick to timeline time with outMsAtContentTick — never re-derive it here.

export type NavKey = { at: number; value?: number; easing?: unknown };
export type NavTrack = { param: string; keys?: NavKey[] };

/** Nearest key strictly AFTER `fromTick`, or null. */
export function nextKey(track: NavTrack, fromTick: number): NavKey | null {
  let best: NavKey | null = null;
  for (const k of track.keys ?? []) {
    if (k.at > fromTick && (best === null || k.at < best.at)) best = k;
  }
  return best;
}

/** Nearest key strictly BEFORE `fromTick`, or null. */
export function prevKey(track: NavTrack, fromTick: number): NavKey | null {
  let best: NavKey | null = null;
  for (const k of track.keys ?? []) {
    if (k.at < fromTick && (best === null || k.at > best.at)) best = k;
  }
  return best;
}

/** Total number of keys across every track. */
export function keyCount(tracks: NavTrack[]): number {
  let n = 0;
  for (const tr of tracks) n += tr.keys?.length ?? 0;
  return n;
}

/** Earliest key tick across all tracks, or null when there are no keys. */
export function firstKeyTick(tracks: NavTrack[]): number | null {
  let best: number | null = null;
  for (const tr of tracks) {
    for (const k of tr.keys ?? []) {
      if (best === null || k.at < best) best = k.at;
    }
  }
  return best;
}

/** Latest key tick across all tracks, or null when there are no keys. */
export function lastKeyTick(tracks: NavTrack[]): number | null {
  let best: number | null = null;
  for (const tr of tracks) {
    for (const k of tr.keys ?? []) {
      if (best === null || k.at > best) best = k.at;
    }
  }
  return best;
}

/**
 * Nearest key strictly after `fromTick` across every track (the whole clip),
 * so cross-track navigation finds the next key wherever it lives.
 */
export function nextKeyAt(tracks: NavTrack[], fromTick: number): number | null {
  let best: number | null = null;
  for (const tr of tracks) {
    const k = nextKey(tr, fromTick);
    if (k && (best === null || k.at < best)) best = k.at;
  }
  return best;
}

/** Nearest key strictly before `fromTick` across every track. */
export function prevKeyAt(tracks: NavTrack[], fromTick: number): number | null {
  let best: number | null = null;
  for (const tr of tracks) {
    const k = prevKey(tr, fromTick);
    if (k && (best === null || k.at > best)) best = k.at;
  }
  return best;
}
