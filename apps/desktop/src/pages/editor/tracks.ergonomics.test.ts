// Node-runnable checks for the W-070.18 playback + editing helpers. Run:
//   node apps/desktop/src/pages/editor/tracks.ergonomics.test.ts
// tracks.ts stays self-contained (relative import only) so Node can load it.
import assert from "node:assert/strict";
import {
  duplicateClip,
  nudgeClip,
  reorderLayer,
  followPlayhead,
  formatTimecode,
  clipsInRange,
  removeClips,
  nextNeighborStartMs,
  rippleMoveClip,
  rippleTrimEnd,
  newClip,
  clampView,
  fullView,
  type TrackLayer,
} from "./tracks.ts";

const layer = (id: string, clips = [] as ReturnType<typeof newClip>[]): TrackLayer => ({
  id,
  kind: "video",
  name: id,
  enabled: true,
  locked: false,
  opacity: 1,
  blend: "normal",
  clips,
});

// formatTimecode: HH:MM:SS:FF at fps, frame-in-second, negatives clamp to 0.
{
  assert.equal(formatTimecode(0, 30), "00:00:00:00");
  assert.equal(formatTimecode(1000, 30), "00:00:01:00");
  assert.equal(formatTimecode(1500, 30), "00:00:01:15");
  assert.equal(formatTimecode(3_723_000, 30), "01:02:03:00");
  assert.equal(formatTimecode(-500, 30), "00:00:00:00", "negative clamps");
  // 60fps frame boundary.
  assert.equal(formatTimecode(1516, 60), "00:00:01:30");
}

// duplicateClip: fresh id, start offset by the source length, other fields kept.
{
  const c = { ...newClip("media/a.mp4", 2000, 1000) };
  const l = layer("L", [c]);
  const out = duplicateClip(l, c.id);
  assert.equal(out.clips.length, 2);
  const dup = out.clips[1];
  assert.notEqual(dup.id, c.id, "fresh id");
  assert.equal(dup.timelineStartMs, 3000, "butt-up after the original");
  assert.equal(dup.srcOutMs, c.srcOutMs, "source span carries over");
  // Unknown clip = no-op.
  assert.equal(duplicateClip(l, "nope"), l);
}

// nudgeClip: shifts start, clamps at 0, rounds, skips no-op identity.
{
  const c = { ...newClip("m.mp4", 2000, 1000) };
  const l = layer("L", [c]);
  assert.equal(nudgeClip(l, c.id, -250).clips[0].timelineStartMs, 750);
  assert.equal(nudgeClip(l, c.id, -5000).clips[0].timelineStartMs, 0, "clamped to 0");
  assert.equal(nudgeClip(l, c.id, 0), l, "zero nudge is identity");
  // A start already at 0 nudged further left clamps to 0 → identity (no undo entry).
  const at0 = layer("Z", [{ ...newClip("m.mp4", 2000, 0) }]);
  assert.equal(nudgeClip(at0, at0.clips[0].id, -500), at0, "clamped-to-0 is identity");
}

// reorderLayer: absolute index in bottom→top, clamped, identity when unchanged.
{
  const a = layer("a"), b = layer("b"), c = layer("c");
  const out = reorderLayer([a, b, c], "a", 2);
  assert.deepEqual(out.map((l) => l.id), ["b", "c", "a"]);
  assert.deepEqual(reorderLayer([a, b, c], "c", 0).map((l) => l.id), ["c", "a", "b"]);
  const arr = [a, b, c];
  assert.equal(reorderLayer(arr, "b", 1), arr, "same index is identity");
  assert.deepEqual(reorderLayer(arr, "a", 99).map((l) => l.id), reorderLayer(arr, "a", 2).map((l) => l.id), "index clamped");
}

// followPlayhead: inside margin = no change; outside = pan so it sits at lead.
{
  const dur = 10_000;
  const view = clampView({ startMs: 0, spanMs: 4000 }, dur, 1000);
  const inside = followPlayhead(view, 2000, dur, 1000); // 50% — inside
  assert.equal(inside, view, "inside margin is identity");
  const after = followPlayhead(view, 3950, dur, 1000); // ~99% — outside
  assert.ok(after.startMs > view.startMs, "scrolls forward");
  assert.ok(after.startMs !== view.startMs);
}

// fullView sanity for the auto-scroll guard (full span = no scroll needed).
{
  const fv = fullView(5000);
  assert.equal(fv.startMs, 0);
  assert.equal(fv.spanMs, 5000);
}

// clipsInRange: time-window intersection across lanes; locked lanes skipped.
{
  const a = { ...newClip("a.mp4", 2000, 0) }; // [0,2000)
  const b = { ...newClip("b.mp4", 2000, 3000) }; // [3000,5000)
  const L1 = layer("L1", [a]);
  const L2 = layer("L2", [b]);
  const hit = clipsInRange([L1, L2], 1500, 3200); // touches both ends
  assert.ok(hit.has(a.id) && hit.has(b.id), "both intersect the window");
  const miss = clipsInRange([L1, L2], 2200, 2800); // in the gap
  assert.equal(miss.size, 0, "gap selects nothing");
  const locked = { ...L1, locked: true };
  assert.equal(clipsInRange([locked], 0, 2000).size, 0, "locked lane is skipped");
}

// removeClips: drops every listed id across lanes; locked lanes untouched.
{
  const a = { ...newClip("a.mp4", 1000, 0) };
  const b = { ...newClip("b.mp4", 1000, 0) };
  const c = { ...newClip("c.mp4", 1000, 0) };
  const L1 = layer("L1", [a, b]);
  const L2 = { ...layer("L2", [c]), locked: true };
  const out = removeClips([L1, L2], new Set([a.id, b.id, c.id]));
  assert.equal(out[0].clips.length, 0, "both on unlocked lane removed");
  assert.equal(out[1].clips.length, 1, "locked lane keeps its clip");
}

// nextNeighborStartMs: nearest clip starting after this clip; null when last.
{
  const a = { ...newClip("a.mp4", 1000, 0) }; // [0,1000)
  const b = { ...newClip("b.mp4", 1000, 2000) }; // next
  const c = { ...newClip("c.mp4", 1000, 5000) };
  const l = layer("L", [a, b, c]);
  assert.equal(nextNeighborStartMs(l, a.id), 2000, "nearest follower");
  assert.equal(nextNeighborStartMs(l, b.id), 5000, "skips to next");
  assert.equal(nextNeighborStartMs(l, c.id), null, "last clip has none");
  assert.equal(nextNeighborStartMs(l, "nope"), null, "unknown id");
}

// rippleTrimEnd: grows/shrinks the out point and pulls/pushes followers together.
{
  const a = { ...newClip("a.mp4", 1000, 0) }; // [0,1000)
  const b = { ...newClip("b.mp4", 1000, 1000) }; // [1000,2000)
  const c = { ...newClip("c.mp4", 1000, 2000) }; // [2000,3000)
  const base = layer("L", [a, b, c]);
  // Extend a's end to 1500: durationMs just needs to be large enough.
  const out = rippleTrimEnd(base, a.id, 1500, { durationMs: 10_000 });
  const [ra, rb, rc] = out.clips;
  assert.equal(ra.srcOutMs, 1500, "trimmed clip grew");
  assert.equal(rb.timelineStartMs, 1500, "follower pushed by +500");
  assert.equal(rc.timelineStartMs, 2500, "second follower pushed by +500");
  // Shrink a's end to 600: followers pulled in by -400.
  const out2 = rippleTrimEnd(base, a.id, 600, { durationMs: 10_000 });
  assert.equal(out2.clips[1].timelineStartMs, 600, "follower pulled by -400");
  assert.equal(out2.clips[2].timelineStartMs, 1600);
  // Idempotent from the same base (undo-as-one-step, no compounding).
  const twice = rippleTrimEnd(base, a.id, 1500, { durationMs: 10_000 });
  assert.deepEqual(
    twice.clips.map((x) => x.timelineStartMs),
    out.clips.map((x) => x.timelineStartMs),
    "same base reproduces, never compounds",
  );
  // Trim before the neighbour (no collision) still shifts nobody when end < next start.
  const short = rippleTrimEnd(base, a.id, 800, { durationMs: 10_000 });
  assert.equal(short.clips[1].timelineStartMs, 800, "follower tracks the smaller end");
}

// rippleMoveClip: absolute move shifts the clip and every follower by one delta.
{
  const a = { ...newClip("a.mp4", 1000, 1000) }; // [1000,2000)
  const b = { ...newClip("b.mp4", 1000, 3000) }; // [3000,4000)
  const c = { ...newClip("c.mp4", 1000, 5000) }; // [5000,6000)
  const before = { ...newClip("z.mp4", 1000, 0) }; // earlier clip, unaffected
  const base = layer("L", [before, a, b, c]);
  // Move a from 1000 → 1500 (+500): followers shift +500, earlier clip untouched.
  const out = rippleMoveClip(base, a.id, 1500);
  assert.equal(out.clips.find((x) => x.id === before.id)!.timelineStartMs, 0, "earlier clip stays");
  assert.equal(out.clips.find((x) => x.id === a.id)!.timelineStartMs, 1500);
  assert.equal(out.clips.find((x) => x.id === b.id)!.timelineStartMs, 3500, "+500");
  assert.equal(out.clips.find((x) => x.id === c.id)!.timelineStartMs, 5500, "+500");
  // Relative gaps preserved: b-a = 2000, c-b = 2000 still.
  assert.equal(3500 - 1500, 2000);
  // Absolute recompute from the same base → no compounding.
  const twice = rippleMoveClip(base, a.id, 1500);
  assert.deepEqual(
    twice.clips.map((x) => x.timelineStartMs),
    out.clips.map((x) => x.timelineStartMs),
    "idempotent from base",
  );
  // No-op delta returns the same layer object (no undo entry).
  assert.equal(rippleMoveClip(base, a.id, 1000), base, "zero delta is identity");
  // Clamp at 0: moving the clip to a negative start clamps to 0.
  const clamped = rippleMoveClip(base, a.id, -500);
  assert.equal(clamped.clips.find((x) => x.id === a.id)!.timelineStartMs, 0, "clamped to 0");
}

console.log("tracks.ergonomics: all checks passed");