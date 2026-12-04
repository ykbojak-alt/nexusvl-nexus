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

console.log("tracks.ergonomics: all checks passed");
