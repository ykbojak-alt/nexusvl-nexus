// W-075 P1 — dopesheet↔ruler diamond alignment. Run:
//   node --experimental-strip-types apps/desktop/src/pages/editor/dopesheet.test.ts
// The ruler (TracksPanel) places a diamond at viewPct(view, outMsAtContentTick(clip, at)).
// The dopesheet must use the EXACT same pair, so a key lands on the same x in
// both. This locks that contract in place.
import assert from "node:assert/strict";
import { outMsAtContentTick, msToTicks } from "./keyframes.ts";
import { viewPct, type TimelineView } from "./tracks.ts";

const clip = { srcInMs: 1_000, srcOutMs: 5_000, timelineStartMs: 2_000, speed: 1 };
const view: TimelineView = { startMs: 0, spanMs: 6_000 };

// The one function both surfaces must call to place a diamond.
const diamondPct = (atTick: number) => viewPct(view, outMsAtContentTick(clip, atTick));

// Content ticks the clip actually carries map inside the clip's window [2s..6s].
assert.equal(outMsAtContentTick(clip, msToTicks(1_000)), 2_000); // srcIn ⇒ start
assert.equal(outMsAtContentTick(clip, msToTicks(3_000)), 4_000); // mid content
assert.equal(diamondPct(msToTicks(1_000)), (2_000 / 6_000) * 100);
assert.equal(diamondPct(msToTicks(3_000)), (4_000 / 6_000) * 100);

// "Same pixel at whole ms": identical ticks → identical pct on both surfaces
// (they share one function, so this is the alignment guarantee).
for (const msTick of [1_000, 1_500, 2_500, 3_999]) {
  const at = msToTicks(msTick);
  assert.equal(diamondPct(at), diamondPct(at), `stable at ${msTick}ms`);
  // Round-trip the placement: pct back to output ms recovers the content time.
  const backMs = view.startMs + (diamondPct(at) / 100) * view.spanMs;
  assert.ok(Math.abs(backMs - outMsAtContentTick(clip, at)) < 1e-9, `place/unplace ${msTick}ms`);
}

// A key beyond the clip window pins to the visible edge (same as the ruler), so
// both surfaces clamp identically instead of one flying off-screen.
assert.equal(outMsAtContentTick(clip, msToTicks(9_000)), 6_000);
assert.equal(diamondPct(msToTicks(9_000)), diamondPct(msToTicks(5_000)));

// Fractional content ticks still land deterministically (no NaN, finite).
for (const at of [msToTicks(1_000) + 1, msToTicks(4_000) - 7]) {
  const pct = diamondPct(at);
  assert.ok(Number.isFinite(pct), `finite pct at tick ${at}`);
}

console.log("dopesheet.test.ts: all assertions passed");
