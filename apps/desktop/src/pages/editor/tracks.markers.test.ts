// Node-runnable checks for the marker (chapter) helpers. Run:
//   node apps/desktop/src/pages/editor/tracks.markers.test.ts
// tracks.ts stays self-contained (relative import only) so Node 26 can load it.
import assert from "node:assert/strict";
import {
  addMarker,
  moveMarker,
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
}

console.log("tracks.markers: all checks passed");
