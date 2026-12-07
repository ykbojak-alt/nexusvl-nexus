// TS bridge between the clip's OUTPUT timeline (ms) and its CONTENT axis
// (source-media ticks where keyframes live). Bit-for-bit ports of
// crates/nexusvl-editor-engine/src/{time,keyframes,document}.rs — keep in step.

/** Ticks per second — `time.rs::TICKS_PER_SECOND`; divisible by every common rate. */
export const TICKS_PER_SECOND = 705_600_000;

/** Ticks per millisecond — exact (`TICKS_PER_SECOND / 1000`). */
export const TICKS_PER_MS = 705_600;

/** ms → ticks (`time.rs::ms_to_ticks`); exact for whole ms. */
export function msToTicks(ms: number): number {
  return Math.round(ms) * TICKS_PER_MS;
}

/** ticks → ms, rounding toward −inf (`time.rs::ticks_to_ms`; div_euclid == floor). */
export function ticksToMs(ticks: number): number {
  return Math.floor(ticks / TICKS_PER_MS);
}

/** Clip fields the bridge needs (structural subset of tracks.ts `TrackClip`). */
export type ClipTiming = {
  srcInMs: number;
  srcOutMs: number;
  timelineStartMs: number;
  speed: number;
};

/**
 * Content tick at OUTPUT `outMs` — port of `TrackClip::src_ms_at_out_ms`
 * (document.rs:505): speed-linear, rounded on the SUM (not the product),
 * clamped to [srcIn, srcOut], then to ticks.
 */
export function contentTickAt(c: ClipTiming, outMs: number): number {
  const rel = Math.max(0, outMs - c.timelineStartMs) * c.speed;
  const srcMs = Math.round(c.srcInMs + rel);
  const clamped = Math.min(c.srcOutMs, Math.max(c.srcInMs, srcMs));
  return msToTicks(clamped);
}

/** Inverse of contentTickAt: plaster a content tick onto the ruler in output ms. */
export function outMsAtContentTick(c: ClipTiming, contentTick: number): number {
  const speed = Math.max(c.speed, Number.EPSILON);
  const outMs = c.timelineStartMs + (ticksToMs(contentTick) - c.srcInMs) / speed;
  const outEnd = c.timelineStartMs + Math.max(0, c.srcOutMs - c.srcInMs) / speed;
  return Math.min(outEnd, Math.max(c.timelineStartMs, outMs));
}

/** Clip's content-axis tick range `[srcIn, srcOut]` (`content_tick_range`). */
export function contentTickRange(c: ClipTiming): { min: number; max: number } {
  return { min: msToTicks(c.srcInMs), max: msToTicks(c.srcOutMs) };
}

/** Snap an output-ms to the nearest frame boundary of `fps` (frame step 1000/fps). */
export function snapToFrame(ms: number, fps: number): number {
  if (!(fps > 0)) return Math.round(ms);
  const step = 1000 / fps;
  return Math.round(ms / step) * step;
}

/**
 * Content tick for a keyframe dragged to output `outMs`: snap to the frame
 * first (unless `snapToFrames` is off), then map through {@link contentTickAt}
 * and clamp to the clip's content range so a key can't leave its source window.
 */
export function keyframeTickAt(
  c: ClipTiming,
  outMs: number,
  opts: { snapToFrames?: boolean; fps?: number } = {},
): number {
  const ms = opts.snapToFrames && opts.fps ? snapToFrame(outMs, opts.fps) : outMs;
  const tick = contentTickAt(c, ms);
  const { min, max } = contentTickRange(c);
  return Math.min(max, Math.max(min, tick));
}

/** Easing wire shape (engine `Easing`, internally tagged). */
export type KeyEasing =
  | { type: "linear" }
  | { type: "bezier"; x1: number; y1: number; x2: number; y2: number }
  | { type: "unknown"; raw: string };

export type Keyframe = { at: number; value: number; easing?: KeyEasing };
export type KeyframeTrackData = { param: string; keys?: Keyframe[] };

/** Cubic-bézier progress — `keyframes.rs::cubic_bezier` (Newton + bisection). */
function cubicBezier(x1: number, y1: number, x2: number, y2: number, t: number): number {
  if (t <= 0) return 0;
  if (t >= 1) return 1;
  const cx = 3 * x1;
  const bx = 3 * (x2 - x1) - cx;
  const ax = 1 - cx - bx;
  const cy = 3 * y1;
  const by = 3 * (y2 - y1) - cy;
  const ay = 1 - cy - by;
  const x = (u: number) => ((ax * u + bx) * u + cx) * u;
  const y = (u: number) => ((ay * u + by) * u + cy) * u;
  const dx = (u: number) => (3 * ax * u + 2 * bx) * u + cx;

  let u = t;
  for (let i = 0; i < 8; i++) {
    const err = x(u) - t;
    if (Math.abs(err) < 1e-6) return Math.min(1, Math.max(0, y(u)));
    const d = dx(u);
    if (Math.abs(d) < 1e-6) break;
    u -= err / d;
  }
  let lo = 0;
  let hi = 1;
  for (let i = 0; i < 32; i++) {
    const mid = (lo + hi) / 2;
    if (x(mid) < t) lo = mid;
    else hi = mid;
  }
  return Math.min(1, Math.max(0, y((lo + hi) / 2)));
}

/** Eased progress 0..1; `unknown` degrades to linear (`Easing::eval`). */
function ease(e: KeyEasing | undefined, t: number): number {
  const p = Math.min(1, Math.max(0, t));
  if (!e || e.type === "linear" || e.type === "unknown") return p;
  return cubicBezier(e.x1, e.y1, e.x2, e.y2, p);
}

/**
 * Value of one track at content tick `at` — `KeyframeTrack::sample`: hold
 * first/last at the edges, else lerp prev→next through `next.easing`.
 * `null` on no keys. (In the P8 UI controls easing is linear; a key carrying
 * a bezier is honoured here, but there is no curve editor yet.)
 */
export function sampleTrack(track: KeyframeTrackData, at: number): number | null {
  const keys = track.keys ?? [];
  if (keys.length === 0) return null;
  if (at <= keys[0].at) return keys[0].value;
  const last = keys.length - 1;
  if (at >= keys[last].at) return keys[last].value;
  let hi = 0;
  while (hi < keys.length && keys[hi].at <= at) hi++;
  const a = keys[hi - 1];
  const b = keys[hi];
  const span = b.at - a.at;
  if (span <= 0) return b.value;
  const t = Math.min(1, Math.max(0, (at - a.at) / span));
  return a.value + (b.value - a.value) * ease(b.easing, t);
}

/** Sample `param` across a clip's tracks (`sample_param`). */
export function sampleParam(
  tracks: KeyframeTrackData[] | undefined,
  param: string,
  atTick: number,
): number | null {
  const track = tracks?.find((t) => t.param === param);
  return track ? sampleTrack(track, atTick) : null;
}
