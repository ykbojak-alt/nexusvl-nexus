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

console.log("gridMath.test.ts: all checks passed");
