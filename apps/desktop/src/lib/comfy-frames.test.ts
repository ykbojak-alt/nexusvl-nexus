// W-076 — ComfyUI start-frame helpers. Run:
//   node --experimental-strip-types apps/desktop/src/lib/comfy-frames.test.ts
import assert from "node:assert/strict";
import { frameNumber, pairsFromFrame } from "./comfy-frames.ts";

// --- frameNumber ---
assert.equal(frameNumber("007.png"), 7, "zero-padded stem");
assert.equal(frameNumber("1.png"), 1);
assert.equal(frameNumber("012.png"), 12);
assert.equal(frameNumber("frame-014.png"), 14, "leading text before the number");
assert.equal(frameNumber("no_number.png"), 0, "no digits → 0");

// A representative scan (stems from the runner are zero-padded PNGs).
const pairs = [
  { first: "001.png", last: "002.png" },
  { first: "003.png", last: "004.png" },
  { first: "005.png", last: "006.png" },
  { first: "007.png", last: "008.png" },
];

// --- startFrame 0 / negative / absent → keep everything ---
assert.equal(pairsFromFrame(pairs, 0).length, 4, "start 0 keeps all");
assert.equal(pairsFromFrame(pairs, -3).length, 4, "negative start keeps all");

// --- pair starting exactly at startFrame is KEPT (>=) ---
const from3 = pairsFromFrame(pairs, 3);
assert.deepEqual(
  from3.map((p) => p.first),
  ["003.png", "005.png", "007.png"],
  "pair beginning exactly at startFrame stays; earlier dropped",
);

// --- inside the range: everything from a mid frame on ---
assert.deepEqual(
  pairsFromFrame(pairs, 5).map((p) => p.first),
  ["005.png", "007.png"],
);

// --- past the last pair → empty ---
assert.deepEqual(pairsFromFrame(pairs, 99), [], "start past the last pair → nothing");
// Boundary: exactly the last pair's first frame is the last pair.
assert.deepEqual(pairsFromFrame(pairs, 7).map((p) => p.first), ["007.png"]);

// --- input is not mutated ---
const snapshot = JSON.stringify(pairs);
pairsFromFrame(pairs, 5);
assert.equal(JSON.stringify(pairs), snapshot, "pairsFromFrame must not mutate its input");

console.log("comfy-frames.test.ts: all assertions passed");
