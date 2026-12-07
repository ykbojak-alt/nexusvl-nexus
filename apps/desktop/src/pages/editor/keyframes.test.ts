// Node-runnable checks for the keyframe time bridge. Run:
//   node --experimental-strip-types apps/desktop/src/pages/editor/keyframes.test.ts
// keyframes.ts stays dependency-free (no imports) so Node 26 can load it.
import assert from "node:assert/strict";
import {
  TICKS_PER_MS,
  TICKS_PER_SECOND,
  contentTickAt,
  contentTickRange,
  keyframeTickAt,
  msToTicks,
  outMsAtContentTick,
  sampleParam,
  snapToFrame,
  ticksToMs,
  type ClipTiming,
} from "./keyframes.ts";

const clip: ClipTiming = { srcInMs: 1_000, srcOutMs: 5_000, timelineStartMs: 2_000, speed: 1 };

// ---- tick/ms constants + round-trip ----
assert.equal(TICKS_PER_SECOND, 705_600_000);
assert.equal(TICKS_PER_MS, 705_600);
assert.equal(TICKS_PER_SECOND, TICKS_PER_MS * 1000);

for (const ms of [0, 1, 999, 1_000, 16_667, 3_600_000]) {
  assert.equal(ticksToMs(msToTicks(ms)), ms, `ms round-trip ${ms}`);
}
// ticksToMs floors toward −inf (div_euclid), incl. negatives (time.rs rule).
assert.equal(ticksToMs(TICKS_PER_MS - 1), 0);
assert.equal(ticksToMs(TICKS_PER_MS), 1);
assert.equal(ticksToMs(-1), -1);
assert.equal(ticksToMs(-TICKS_PER_MS - 1), -2);

// ---- contentTickAt matches src_ms_at_out_ms (clamped to [srcIn,srcOut]) ----
assert.equal(contentTickAt(clip, 2_000), msToTicks(1_000)); // out == start ⇒ srcIn
assert.equal(contentTickAt(clip, 3_000), msToTicks(2_000)); // +1s out ⇒ +1s src (speed 1)
assert.equal(contentTickAt(clip, 500), msToTicks(1_000)); // before start ⇒ clamped to srcIn
assert.equal(contentTickAt(clip, 99_000), msToTicks(5_000)); // past end ⇒ clamped to srcOut

// speed 2: two output ms advance one source ms.
const fast: ClipTiming = { ...clip, speed: 2 };
assert.equal(contentTickAt(fast, 2_500), msToTicks(2_000)); // (500*2) ⇒ srcIn+1000

// ---- contentTickRange ----
const range = contentTickRange(clip);
assert.equal(range.min, msToTicks(1_000));
assert.equal(range.max, msToTicks(5_000));

// ---- outMsAtContentTick inverts contentTickAt inside the span ----
assert.equal(outMsAtContentTick(clip, msToTicks(1_000)), 2_000); // srcIn ⇒ start
assert.equal(outMsAtContentTick(clip, msToTicks(3_000)), 4_000); // +2s content ⇒ +2s out
// Clamp: a key beyond srcOut pins to the clip's visible end, not off-screen.
assert.equal(outMsAtContentTick(clip, msToTicks(9_000)), 2_000 + 4_000); // start + span

// ---- snapToFrame (frame step = 1000/fps) ----
// 25 fps ⇒ exact 40ms grid.
assert.equal(snapToFrame(1_010, 25), 1_000); // 1010/40=25.25 ⇒ 25 ⇒ 1000
assert.equal(snapToFrame(1_030, 25), 1_040); // 1030/40=25.75 ⇒ 26 ⇒ 1040
// 30 fps ⇒ 1000/30 is fractional, so compare with a tolerance.
assert.ok(Math.abs(snapToFrame(999, 30) - 1_000) < 1e-6);
assert.ok(Math.abs(snapToFrame(994, 30) - 1_000) < 1e-6); // 994/33.3=29.8 ⇒ 30
assert.equal(snapToFrame(123, 0), 123); // bad fps ⇒ passthrough round

// ---- keyframeTickAt: snap to frame + clamp to content range ----
// clip start 2000, fps 25 (40ms frame). raw 2039 ⇒ frame 2040 ⇒ src 1040ms.
assert.equal(keyframeTickAt(clip, 2_039, { snapToFrames: true, fps: 25 }), msToTicks(1_040));
// clamp low: dragging far left stays at srcIn.
assert.equal(keyframeTickAt(clip, -5_000, { snapToFrames: true, fps: 25 }), msToTicks(1_000));
// clamp high: far right stays at srcOut.
assert.equal(keyframeTickAt(clip, 99_000, { snapToFrames: true, fps: 25 }), msToTicks(5_000));
// no snapping ⇒ free ms mapped straight through.
assert.equal(keyframeTickAt(clip, 3_015, { snapToFrames: false }), msToTicks(2_015));

// ---- sampleParam: hold at edges + linear between ----
const tracks = [
  { param: "opacity", keys: [{ at: msToTicks(1_000), value: 0 }, { at: msToTicks(3_000), value: 1 }] },
];
assert.equal(sampleParam(tracks, "opacity", msToTicks(500)), 0); // before first ⇒ first
assert.equal(sampleParam(tracks, "opacity", msToTicks(9_000)), 1); // after last ⇒ last
assert.ok(Math.abs((sampleParam(tracks, "opacity", msToTicks(2_000)) ?? 0) - 0.5) < 1e-9); // midpoint
assert.equal(sampleParam(tracks, "missing", msToTicks(2_000)), null);
assert.equal(sampleParam(undefined, "opacity", 0), null);

console.log("keyframes.test.ts: all assertions passed");
