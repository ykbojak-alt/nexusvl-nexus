// W-075 P6 — key navigation logic. Run:
//   node --experimental-strip-types apps/desktop/src/pages/editor/keynav.test.ts
import assert from "node:assert/strict";
import {
  firstKeyTick,
  keyCount,
  lastKeyTick,
  nextKey,
  nextKeyAt,
  prevKey,
  prevKeyAt,
  type NavTrack,
} from "./keynav.ts";

const tr = (at: number) => ({ at });

// One track: keys at 100, 300, 500.
const track: NavTrack = { param: "opacity", keys: [tr(100), tr(300), tr(500)] };

// --- next/prev from the middle (strict > / <) ---
assert.equal(nextKey(track, 300)?.at, 500, "next after middle");
assert.equal(prevKey(track, 300)?.at, 100, "prev before middle");
assert.equal(nextKey(track, 200)?.at, 300, "next with no exact hit");
assert.equal(prevKey(track, 200)?.at, 100, "prev with no exact hit");

// --- edges ---
assert.equal(nextKey(track, 500), null, "no next past the last key");
assert.equal(prevKey(track, 100), null, "no prev before the first key");
assert.equal(nextKey(track, 0)?.at, 100, "next from before all keys");
assert.equal(prevKey(track, 9_999)?.at, 500, "prev from after all keys");
// Strictness: from exactly on a key, next skips it and prev skips it.
assert.equal(nextKey(track, 100)?.at, 300, "next is strict > (skips current)");
assert.equal(prevKey(track, 500)?.at, 300, "prev is strict < (skips current)");

// --- empty / missing track ---
assert.equal(nextKey({ param: "x", keys: [] }, 0), null, "empty track → no next");
assert.equal(prevKey({ param: "x" }, 9_999), null, "missing keys → no prev");
assert.equal(keyCount([{ param: "x", keys: [] }]), 0, "empty track counts 0");

// --- multiple tracks ---
const tracks: NavTrack[] = [
  { param: "opacity", keys: [tr(100), tr(400)] },
  { param: "volume", keys: [tr(250), tr(700), tr(900)] },
];
assert.equal(keyCount(tracks), 5, "counts every key across tracks");
assert.equal(firstKeyTick(tracks), 100, "earliest key across tracks");
assert.equal(lastKeyTick(tracks), 900, "latest key across tracks");
assert.equal(firstKeyTick([]), null, "no tracks → no first key");
assert.equal(lastKeyTick([{ param: "x", keys: [] }]), null, "empty → no last key");

// Cross-track navigation is done by the caller over each track; this is the
// per-track primitive plus the whole-clip span helpers above.
assert.equal(keyCount([{ param: "a", keys: [tr(1), tr(2), tr(3)] }, { param: "b", keys: [tr(4)] }]), 4);

// --- cross-track next/prev (whole-clip navigation, any param's key) ---
// keys at 100, 400 (opacity), 250, 700, 900 (volume).
assert.equal(nextKeyAt(tracks, 0), 100, "next across tracks from the start");
assert.equal(nextKeyAt(tracks, 100), 250, "next skips current, crosses into volume");
assert.equal(nextKeyAt(tracks, 300), 400, "next stays in opacity before volume");
assert.equal(nextKeyAt(tracks, 900), null, "no next past the last key overall");
assert.equal(prevKeyAt(tracks, 9_999), 900, "prev across tracks from the end");
assert.equal(prevKeyAt(tracks, 900), 700, "prev skips current");
assert.equal(prevKeyAt(tracks, 250), 100, "prev crosses back into opacity");
assert.equal(prevKeyAt(tracks, 100), null, "no prev before the first key overall");
assert.equal(nextKeyAt([], 0), null, "no tracks → no next");
assert.equal(prevKeyAt([{ param: "x" }], 9_999), null, "missing keys → no prev");

console.log("keynav.test.ts: all assertions passed");
