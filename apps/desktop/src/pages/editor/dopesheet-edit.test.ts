// W-075 P2 — dopesheet editing operations. Run:
//   node --experimental-strip-types --no-warnings apps/desktop/src/pages/editor/dopesheet-edit.test.ts
//
// dopesheet-edit.ts has no runtime imports (only `import type`), and
// keyframes.ts is dependency-free, so both load directly under Node 26. The
// test builds the same EditBridge the component builds, then exercises the REAL
// move/add/remove code — Covers: expected `at` in ticks after a move, clamp to
// the clip content range, snap-to-frame (identical to the ruler), and that
// add/remove keep keys sorted and never corrupt the track list.
import assert from "node:assert/strict";
import {
  moveKey,
  addKey,
  removeKey,
  currentValue,
  type EditBridge,
} from "./dopesheet-edit.ts";
import {
  TICKS_PER_MS,
  keyframeTickAt,
  msToTicks,
  outMsAtContentTick,
} from "./keyframes.ts";
import type { ClipKeyframeTrack } from "./tracks.ts";

// The exact bridge the Dopesheet component wires from keyframes.ts.
const bridge: EditBridge = { ticksPerMs: TICKS_PER_MS, outMsAtContentTick, keyframeTickAt };

// srcIn 1s..srcOut 5s, clip starts at 2s on the output timeline, speed 1×.
const clip = { srcInMs: 1_000, srcOutMs: 5_000, timelineStartMs: 2_000, speed: 1 };
const minTick = clip.srcInMs * TICKS_PER_MS; // 1_000 * 705_600
const maxTick = clip.srcOutMs * TICKS_PER_MS; // 5_000 * 705_600

const track = (param: string, ats: number[]): ClipKeyframeTrack => ({
  param,
  keys: ats.map((at, i) => ({ at, value: i, easing: { type: "linear" } })),
});

// --- moveKey: expected at in ticks (no snap) -----------------------------
{
  const tracks = [track("opacity", [msToTicks(1_000), msToTicks(3_000)])];
  const target = msToTicks(2_000);
  const out = moveKey(tracks, "opacity", 0, target, {
    clip, fps: 30, snapToFrames: false, bridge,
  });
  const keys = out.find((t) => t.param === "opacity")!.keys!;
  assert.equal(keys[0].at, target, "moved key lands on the target tick");
  assert.equal(keys[0].value, 0, "value carried over on move");
  assert.ok(keys[0].easing, "easing carried over on move");
}

// --- moveKey: clamp to the clip content range [srcIn, srcOut] ------------
{
  const tracks = [track("opacity", [msToTicks(3_000)])];
  const high = moveKey(tracks, "opacity", 0, maxTick + 10 * TICKS_PER_MS, {
    clip, fps: 30, snapToFrames: false, bridge,
  });
  assert.equal(high[0].keys![0].at, maxTick, "past srcOut clamps to srcOut tick");
  const low = moveKey(tracks, "opacity", 0, minTick - 10 * TICKS_PER_MS, {
    clip, fps: 30, snapToFrames: false, bridge,
  });
  assert.equal(low[0].keys![0].at, minTick, "before srcIn clamps to srcIn tick");
}

// --- moveKey: snap to frame matches the ruler exactly ---------------------
{
  // A deliberately off-frame target: 4_033.7 ms of content.
  const tracks = [track("opacity", [msToTicks(1_000), msToTicks(3_000)])];
  const rawTick = msToTicks(1_000) + Math.round(3_033.7 * TICKS_PER_MS);
  const out = moveKey(tracks, "opacity", 1, rawTick, {
    clip, fps: 30, snapToFrames: true, bridge,
  });
  const got = out.find((t) => t.param === "opacity")!.keys!.find((k) => k.value === 1)!.at;
  // What the ruler would compute for the same drag target:
  const outMs = outMsAtContentTick(clip, rawTick);
  const expected = keyframeTickAt(clip, outMs, { snapToFrames: true, fps: 30 });
  assert.equal(got, expected, "snap lands on the same tick the ruler would give");
  // Snapping moved the key off the raw off-frame tick, and the stored tick is a
  // whole content-ms (the bridge quantises ticks to integer ms after the snap):
  assert.notEqual(got, Math.round(rawTick), "snap moved the key off the raw tick");
  assert.equal(got % TICKS_PER_MS, 0, "stored tick is a whole content ms");
}

// --- moveKey: keys stay sorted after a move across neighbours ------------
{
  const tracks = [track("opacity", [msToTicks(1_000), msToTicks(2_000), msToTicks(3_000)])];
  // Move the first key past the last → must re-sort.
  const out = moveKey(tracks, "opacity", 0, msToTicks(4_500), {
    clip, fps: 30, snapToFrames: false, bridge,
  });
  const ats = out.find((t) => t.param === "opacity")!.keys!.map((k) => k.at);
  assert.deepEqual(ats, [...ats].sort((a, b) => a - b), "keys sorted ascending after move");
  assert.equal(ats[ats.length - 1], msToTicks(4_500), "moved key ends up last");
}

// --- moveKey: bad index / unknown param is a no-op ------------------------
{
  const tracks = [track("opacity", [msToTicks(2_000)])];
  assert.equal(moveKey(tracks, "opacity", 5, msToTicks(3_000), { clip, fps: 30, snapToFrames: false, bridge }), tracks);
  assert.equal(moveKey(tracks, "volume", 0, msToTicks(3_000), { clip, fps: 30, snapToFrames: false, bridge }), tracks);
}

// --- addKey: creates the track on first key, keeps sorted ----------------
{
  const empty: ClipKeyframeTrack[] = [];
  const one = addKey(empty, "volume", msToTicks(3_000), 0.5);
  assert.equal(one.length, 1, "track created on first key");
  assert.equal(one[0].param, "volume");
  assert.equal(one[0].keys!.length, 1);
  assert.deepEqual(one[0].keys![0].easing, { type: "linear" }, "new key is linear");

  // Add out of order → stays sorted.
  const two = addKey(one, "volume", msToTicks(1_500), 0.8);
  assert.deepEqual(two[0].keys!.map((k) => k.at), [msToTicks(1_500), msToTicks(3_000)], "added key sorted in");
  // Same tick replaces, no duplicate (Rust strictly-increasing rule).
  const dup = addKey(two, "volume", msToTicks(1_500), 0.2);
  assert.equal(dup[0].keys!.length, 2, "same-tick add replaces, no duplicate");
  assert.equal(dup[0].keys!.find((k) => k.at === msToTicks(1_500))!.value, 0.2, "replaced value wins");
}

// --- removeKey: keeps order; drops empty track ---------------------------
{
  const tracks = [track("opacity", [msToTicks(1_000), msToTicks(2_000), msToTicks(3_000)])];
  const out = removeKey(tracks, "opacity", 1);
  assert.deepEqual(out[0].keys!.map((k) => k.at), [msToTicks(1_000), msToTicks(3_000)], "removed the middle key, order intact");
  assert.equal(out[0].keys!.length, 2);

  // Removing the last key drops the whole track (empty track = gone).
  const single = [track("gainDb", [msToTicks(2_000)])];
  assert.equal(removeKey(single, "gainDb", 0).length, 0, "emptied track is dropped");

  // Bad index / unknown param is a no-op.
  assert.equal(removeKey(tracks, "opacity", 9), tracks);
  assert.equal(removeKey(tracks, "volume", 0), tracks);
}

// --- currentValue mirrors the inspector's defaults ----------------------
{
  assert.equal(currentValue({ opacity: 0.4 }, "opacity"), 0.4);
  assert.equal(currentValue({}, "opacity"), 1, "opacity default 1");
  assert.equal(currentValue({ volume: null }, "volume"), 1, "volume default 1");
  assert.equal(currentValue({ gainDb: null }, "gainDb"), 0, "gain default 0");
}

console.log("dopesheet-edit.test.ts: all assertions passed");
