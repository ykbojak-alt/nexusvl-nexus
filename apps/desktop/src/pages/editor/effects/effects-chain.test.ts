// W-075-P5 — effect-chain pure-function tests. Run:
//   node --experimental-strip-types src/pages/editor/effects/effects-chain.test.ts
// effects-chain.ts imports only a type (stripped), so Node loads it directly.
import assert from "node:assert/strict";
import {
  canTake,
  clearChain,
  copyChain,
  kindTarget,
  moveDown,
  moveUp,
} from "./effects-chain.ts";

type E = { id: string; params: Record<string, number>; enabled: boolean };
const e = (id: string, enabled = true, params: Record<string, number> = {}): E => ({
  id,
  params,
  enabled,
});

// --- kindTarget: audio vs visual ----------------------------------------
assert.equal(kindTarget("audio"), "audio");
assert.equal(kindTarget("filter"), "visual");
assert.equal(kindTarget("effect"), "visual");
assert.equal(kindTarget("transition"), "visual");

// --- canTake: whole chain must belong to one family ---------------------
assert.equal(canTake([], "audio"), true, "empty chain fits anything");
assert.equal(canTake([], "visual"), true);
assert.equal(canTake(["audio", "audio"], "audio"), true);
assert.equal(canTake(["audio"], "visual"), false, "audio chain can't go on a visual clip");
assert.equal(canTake(["filter", "effect"], "visual"), true);
assert.equal(canTake(["filter"], "audio"), false, "visual chain can't go on an audio clip");
assert.equal(canTake(["audio", "filter"], "audio"), false, "mixed chain fits neither");

// --- moveUp -------------------------------------------------------------
const c = [e("a"), e("b"), e("c")];
assert.deepEqual(moveUp(c, 1).map((x) => x.id), ["b", "a", "c"], "move index 1 up");
assert.deepEqual(moveUp(c, 2).map((x) => x.id), ["a", "c", "b"], "move index 2 up");
assert.equal(moveUp(c, 0), c, "top is a no-op (same ref, unchanged)");
assert.equal(moveUp(c, 3), c, "out of range is a no-op");
// the source array is untouched.
assert.deepEqual(c.map((x) => x.id), ["a", "b", "c"], "moveUp does not mutate input");

// --- moveDown -----------------------------------------------------------
assert.deepEqual(moveDown(c, 0).map((x) => x.id), ["b", "a", "c"], "move index 0 down");
assert.deepEqual(moveDown(c, 1).map((x) => x.id), ["a", "c", "b"], "move index 1 down");
assert.equal(moveDown(c, 2), c, "bottom is a no-op");
assert.equal(moveDown(c, -1), c, "negative index is a no-op");
assert.deepEqual(c.map((x) => x.id), ["a", "b", "c"], "moveDown does not mutate input");

// --- move preserves params + enabled of every entry ---------------------
const rich = [e("x", false, { amount: 0.5 }), e("y", true, { amount: 0.9 })];
const moved = moveDown(rich, 0);
assert.deepEqual(moved, [rich[1], rich[0]], "order swaps, entries unchanged (params + enabled kept)");
assert.equal(moved[0].enabled, true);
assert.equal(moved[1].params.amount, 0.5);

// --- copyChain is a deep copy -------------------------------------------
const src = [e("x", true, { amount: 0.5, softness: 2 }), e("y", false, {})];
const dup = copyChain(src);
assert.deepEqual(dup, src, "copy equals source, same order/values");
assert.notEqual(dup, src, "copy is a new array");
assert.notEqual(dup[0], src[0], "entries are new objects");
assert.notEqual(dup[0].params, src[0].params, "params are new objects (no shared ref)");
// mutating the copy must not leak into the source.
dup[0].params.amount = 99;
dup[0].enabled = false;
assert.equal(src[0].params.amount, 0.5, "source params untouched");
assert.equal(src[0].enabled, true, "source enabled untouched");

// --- clearChain yields undefined (absent, not an empty list) ------------
assert.equal(clearChain(), undefined, "clear ⇒ undefined, engine treats absent ≠ empty");

console.log("effects-chain.test.ts: all assertions passed");
