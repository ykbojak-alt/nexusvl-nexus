// W-074 P16 — cubic-bézier easing editor geometry. Run:
//   node --experimental-strip-types --no-warnings apps/desktop/src/pages/editor/inspector/easingModel.test.ts
//
// easingModel.ts has no runtime imports (only a type import from ../keyframes),
// and keyframes.ts itself imports nothing, so both load directly under Node 26.
// The test exercises the REAL model + the REAL engine solver (sampleTrack), not
// a copy — the solver is passed in exactly as the React component passes it.
import assert from "node:assert/strict";
import {
  clamp01,
  pointsOf,
  bezierEasing,
  bezierProgress,
  curvePath,
  type Sampler,
} from "./easingModel.ts";
import { sampleTrack } from "../keyframes.ts";

const sample: Sampler = sampleTrack;
const near = (a: number, b: number, eps = 1e-4) => Math.abs(a - b) < eps;

// --- clamp01: the engine's 0..=1 domain (points_ok) -----------------------
{
  assert.equal(clamp01(0.5), 0.5);
  assert.equal(clamp01(-0.3), 0, "below range clamps to 0");
  assert.equal(clamp01(1.5), 1, "above range clamps to 1");
  assert.equal(clamp01(NaN), 0, "non-finite → 0");
  assert.equal(clamp01(Infinity), 0, "non-finite → 0 (engine points_ok rejects non-finite)");
}

// --- pointsOf: linear → identity line; bezier → clamped points ------------
{
  assert.deepEqual(pointsOf(undefined), { x1: 0, y1: 0, x2: 1, y2: 1 }, "unset = identity");
  assert.deepEqual(pointsOf({ type: "linear" }), { x1: 0, y1: 0, x2: 1, y2: 1 }, "linear = identity");
  assert.deepEqual(
    pointsOf({ type: "bezier", x1: 0.42, y1: 0, x2: 0.58, y2: 1 }),
    { x1: 0.42, y1: 0, x2: 0.58, y2: 1 },
  );
  // Out-of-range points are clamped on read too (defensive, matches engine).
  assert.deepEqual(
    pointsOf({ type: "bezier", x1: -1, y1: 2, x2: 0.5, y2: 0.5 }),
    { x1: 0, y1: 1, x2: 0.5, y2: 0.5 },
  );
  assert.equal(pointsOf({ type: "unknown", raw: "spring(1)" }), undefined, "unknown = no geometry");
}

// --- bezierEasing: writing clamps every point into 0..1 -------------------
{
  const e = bezierEasing({ x1: -0.5, y1: 0.25, x2: 2, y2: 3 });
  assert.deepEqual(e, { type: "bezier", x1: 0, y1: 0.25, x2: 1, y2: 1 }, "all points clamped on write");
  // round-trip: a legal bezier survives pointsOf → bezierEasing unchanged
  const legal = { x1: 0.25, y1: 0.1, x2: 0.75, y2: 0.9 };
  const wire = bezierEasing(pointsOf({ type: "bezier", ...legal })!);
  assert.deepEqual(wire, { type: "bezier", ...legal }, "legal bezier round-trips");
}

// --- bezierProgress: matches the engine solver (same cubicBezier) ---------
{
  // identity/linear endpoints and midpoint
  const lin = { x1: 0, y1: 0, x2: 1, y2: 1 };
  assert.ok(near(bezierProgress(lin, 0, sample), 0), "linear start = 0");
  assert.ok(near(bezierProgress(lin, 1, sample), 1), "linear end = 1");
  assert.ok(near(bezierProgress(lin, 0.5, sample), 0.5, 1e-3), "linear mid = 0.5");
  // ease-in-out symmetric around 0.5
  const io = { x1: 0.42, y1: 0, x2: 0.58, y2: 1 };
  assert.ok(near(bezierProgress(io, 0, sample), 0), "io start = 0");
  assert.ok(near(bezierProgress(io, 1, sample), 1), "io end = 1");
  assert.ok(near(bezierProgress(io, 0.5, sample), 0.5, 1e-3), "io mid = 0.5 (symmetric)");
  // monotonic non-decreasing across the whole range (engine holds this too)
  let prev = -1;
  for (let i = 0; i <= 100; i++) {
    const v = bezierProgress(io, i / 100, sample);
    assert.ok(v >= prev - 1e-6, `monotonic at t=${i / 100}: ${v} < ${prev}`);
    prev = v;
  }
  // clamping the input t
  assert.ok(near(bezierProgress(io, 2, sample), 1), "t>1 clamps to 1");
  assert.ok(near(bezierProgress(io, -1, sample), 0), "t<0 clamps to 0");
}

// --- curvePath: a dense, well-formed polyline ----------------------------
{
  const p = curvePath({ x1: 0.42, y1: 0, x2: 0.58, y2: 1 }, 100, sample, 8);
  const pts = p.split(" ");
  assert.equal(pts.length, 9, "samples+1 points (8 segments → 9 vertices)");
  const [x0, y0] = pts[0].split(",").map(Number);
  assert.ok(near(x0, 0) && near(y0, 100), "starts at bottom-left (0, size)");
  const [xl, yl] = pts[pts.length - 1].split(",").map(Number);
  assert.ok(near(xl, 100) && near(yl, 0), "ends at top-right (size, 0)");
  // every coordinate stays inside the square
  for (const pt of pts) {
    for (const c of pt.split(",").map(Number)) assert.ok(c >= -1e-6 && c <= 100 + 1e-6, `coord in box: ${c}`);
  }
}

console.log("easingModel.test.ts: all assertions passed");
