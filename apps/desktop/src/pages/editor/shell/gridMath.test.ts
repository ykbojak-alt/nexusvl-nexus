// Node-runnable checks for the shell grid clamp (W-077 fix). Run:
//   node apps/desktop/src/pages/editor/shell/gridMath.test.ts
import assert from "node:assert/strict";
import { CENTER_MIN_PX, clampSideColumns } from "./gridMath.ts";

// Fits comfortably → unchanged.
{
  const [m, i] = clampSideColumns(280, 300, 1280 - 16);
  assert.equal(m, 280);
  assert.equal(i, 300);
}

// Exactly at the budget → unchanged.
{
  const [m, i] = clampSideColumns(400, 400, CENTER_MIN_PX + 800);
  assert.equal(m, 400);
  assert.equal(i, 400);
}

// At the 640px window minimum with both columns maxed (560+560): the centre
// must keep CENTER_MIN_PX — both sides shrink proportionally, never collapse.
{
  const avail = 640 - 16; // shell content width at minWidth:640
  const [m, i] = clampSideColumns(560, 560, avail);
  assert.equal(m + i, Math.floor(avail - CENTER_MIN_PX), "sides fill the non-centre budget");
  assert.ok(m + i + CENTER_MIN_PX <= avail, "centre keeps its minimum");
  assert.ok(m > 0 && i > 0, "neither side collapses to zero");
  // proportional split: equal requests → equal result
  assert.equal(m, i);
}

// Non-equal requests keep their relative sizes when clamped.
{
  const [m, i] = clampSideColumns(560, 280, 640 - 16);
  assert.ok(m > i, "wider request stays wider after clamping");
  assert.ok(m + i + CENTER_MIN_PX <= 640 - 16);
}

// Pathologically small viewport: budget floors at 0, no negative widths.
{
  const [m, i] = clampSideColumns(560, 560, 100);
  assert.equal(m, 0);
  assert.equal(i, 0);
}

// SPARK-W-077-qa-final: end-to-end at the reported numbers. `shellW` is the
// shell CONTENT width (ResizeObserver contentRect): the centre is
// `shellW - 16(gaps) - media - insp`. Prior bug: shellW never set (observer
// attached to a null ref) → clamp skipped → 560/0/560. These pin the maths so
// a regression to "clamp not applied" reddens.
const centerFor = (shellW: number, reqM: number, reqI: number): number => {
  const [m, i] = clampSideColumns(reqM, reqI, shellW - 16);
  return shellW - 16 - m - i;
};

// shellW=704 (content box) with both columns maxed → centre must be >= 280,
// sides stay > 0.
{
  const c = centerFor(704, 560, 560);
  assert.ok(c >= CENTER_MIN_PX, `centre ${c} >= ${CENTER_MIN_PX} at shellW=704`);
}
// 640px window minimum content width ≈ 640 - 2*8(shell padding) = 624 →
// still centre >= 280.
{
  const c = centerFor(640 - 16, 560, 560);
  assert.ok(c >= CENTER_MIN_PX, `centre ${c} >= ${CENTER_MIN_PX} at minWidth`);
}
// Generous window: no clamping, centre takes the slack.
{
  const c = centerFor(1920, 280, 300);
  assert.ok(c > 1000, "wide window: centre is large");
}
// The bug scenario itself: clamp(call) must NEVER return 560/560 when the
// shell can't hold 560+560+280.
{
  const [m, i] = clampSideColumns(560, 560, 640 - 16 - 0);
  assert.notEqual(`${m}/${i}`, "560/560", "must clamp, not pass raw 560/560 through");
}

console.log("gridMath.test.ts: all checks passed");
