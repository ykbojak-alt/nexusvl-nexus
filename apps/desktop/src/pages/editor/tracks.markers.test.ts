// Node-runnable checks for the marker (chapter) helpers. Run:
//   node apps/desktop/src/pages/editor/tracks.markers.test.ts
// tracks.ts stays self-contained (relative import only) so Node 26 can load it.
import assert from "node:assert/strict";
import {
  addMarker,
  moveMarker,
  nextChapterName,
  nextMarkerMs,
  prevMarkerMs,
  removeMarker,
  renameMarker,
  sortMarkers,
  type TrackMarker,
} from "./tracks.ts";

const mk = (atMs: number, name: string): TrackMarker => ({ id: `x${atMs}`, atMs, name });

// sortMarkers keeps order by time and does not mutate the input.
{
  const input = [mk(5000, "c"), mk(0, "a"), mk(2000, "b")];
  const sorted = sortMarkers(input);
  assert.deepEqual(sorted.map((m) => m.atMs), [0, 2000, 5000]);
  assert.deepEqual(input.map((m) => m.atMs), [5000, 0, 2000], "input untouched");
}

// addMarker clamps negatives to 0, rounds, and inserts time-sorted.
{
  const out = addMarker([mk(4000, "b")], 1000.6, "a");
  assert.equal(out.length, 2);
  assert.deepEqual(out.map((m) => m.name), ["a", "b"]);
  assert.equal(out[0].atMs, 1001, "rounds fractional ms");

  const clamped = addMarker([], -50, "z");
  assert.equal(clamped[0].atMs, 0, "negative clamps to 0");
  assert.ok(clamped[0].id.length > 0, "generates an id");
}

// Two markers at the same time keep insertion order (stable sort).
{
  const out = addMarker([mk(1000, "first")], 1000, "second");
  assert.deepEqual(out.map((m) => m.name), ["first", "second"]);
}

// removeMarker drops only the matching id.
{
  const list = [mk(1000, "a"), mk(2000, "b"), mk(3000, "c")];
  const out = removeMarker(list, "x2000");
  assert.deepEqual(out.map((m) => m.name), ["a", "c"]);
  assert.deepEqual(list.map((m) => m.name), ["a", "b", "c"], "input untouched");
  assert.equal(removeMarker(list, "nope").length, 3, "unknown id is a no-op");
}

// renameMarker renames in place and leaves others alone.
{
  const list = [mk(1000, "a"), mk(2000, "b")];
  const out = renameMarker(list, "x1000", "Intro");
  assert.equal(out[0].name, "Intro");
  assert.equal(out[1].name, "b");
  assert.equal(renameMarker(list, "nope", "z")[0].name, "a", "unknown id is a no-op");
}

// moveMarker re-sorts and clamps/rounds the new time.
{
  const list = [mk(1000, "a"), mk(2000, "b")];
  const out = moveMarker(list, "x1000", 3000.4);
  assert.deepEqual(out.map((m) => m.name), ["b", "a"], "re-sorted after move");
  assert.equal(out[1].atMs, 3000, "rounded");
  assert.equal(moveMarker(list, "x2000", -10).find((m) => m.name === "b")!.atMs, 0, "clamped");
  assert.equal(moveMarker(list, "nope", 500).length, 2, "unknown id is a no-op");
  // No-op when the position is unchanged: identity (so a grab-without-move
  // never records an undo step).
  assert.equal(moveMarker(list, "x1000", 1000), list, "same position is identity");
}

// nextChapterName: count+1, bumped past existing auto names (format receives n).
{
  const fmt = (n: number) => `Chapter ${n}`;
  assert.equal(nextChapterName([], fmt), "Chapter 1", "empty list → 1");
  const one = [mk(1000, "Chapter 1")];
  assert.equal(nextChapterName(one, fmt), "Chapter 2", "next after existing");
  // Gap in numbering: two markers named "Chapter 2" and "Chapter 3"; start is
  // count+1 = 3 (taken) → bump to 4.
  const gap = [mk(1000, "Chapter 2"), mk(2000, "Chapter 3")];
  assert.equal(nextChapterName(gap, fmt), "Chapter 4", "skips a taken name");
  // Custom names don't collide: starts from count+1.
  const custom = [mk(1000, "Intro"), mk(2000, "Outro")];
  assert.equal(nextChapterName(custom, fmt), "Chapter 3", "custom names ignored for N");
}

// prev/next chapter navigation: strict before/after, clamped at the ends.
{
  const list = [mk(2000, "b"), mk(1000, "a"), mk(3000, "c")]; // unsorted
  // prev strictly before 2500 → 2000; before 1000 → none → clamp to first (1000).
  assert.equal(prevMarkerMs(list, 2500), 2000, "prev before 2500");
  assert.equal(prevMarkerMs(list, 1000), 1000, "at first → clamps to first");
  assert.equal(prevMarkerMs(list, 500), 1000, "before all → clamps to first");
  // next strictly after 1500 → 2000; after last → clamp to last (3000).
  assert.equal(nextMarkerMs(list, 1500), 2000, "next after 1500");
  assert.equal(nextMarkerMs(list, 3000), 3000, "at last → clamps to last");
  assert.equal(nextMarkerMs(list, 9999), 3000, "past all → clamps to last");
  // No markers → null both ways.
  assert.equal(prevMarkerMs([], 1000), null);
  assert.equal(nextMarkerMs([], 1000), null);
}

console.log("tracks.markers: all checks passed");