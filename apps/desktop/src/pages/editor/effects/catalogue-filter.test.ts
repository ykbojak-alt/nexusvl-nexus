// W-075-P3 — renderable-package filter tests. Run:
//   node --experimental-strip-types apps/desktop/src/pages/editor/effects/catalogue-filter.test.ts
// catalogue-filter.ts is self-contained (no imports), and the catalogue is
// read straight from assets/effects/catalogue.json, so Node loads both directly.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import {
  countRendering,
  filterRenderable,
  onlyRendered,
  rendersOf,
} from "./catalogue-filter.ts";

const here = dirname(fileURLToPath(import.meta.url));
const catalogue = JSON.parse(
  readFileSync(join(here, "../../../assets/effects/catalogue.json"), "utf8"),
) as { id: string; kind: string; renders?: boolean; gpu?: boolean }[];

// --- the raw catalogue is the 166-package one -----------------------------
assert.equal(catalogue.length, 166, "catalogue has 166 packages");

// --- rendersOf mirrors the normaliser default -----------------------------
// A missing flag defaults to "audio renders, everything else does not", and the
// `gpu` (WGSL runtime, preview+export) flag also counts as rendering.
for (const p of catalogue) {
  const expected = (p.renders ?? p.kind === "audio") || p.gpu === true;
  assert.equal(
    rendersOf(p),
    expected,
    `${p.id}: rendersOf matches the catalogue's flag / audio default / gpu flag`,
  );
}
// spot checks that pin the semantics, not the data volume.
assert.equal(rendersOf({ kind: "audio" }), true, "audio with no flag renders (legacy default)");
assert.equal(rendersOf({ kind: "filter" }), false, "filter with no flag does not render");
assert.equal(rendersOf({ kind: "effect", renders: true }), true, "explicit renders:true wins");
assert.equal(rendersOf({ kind: "audio", renders: false }), false, "explicit renders:false wins");
assert.equal(rendersOf({ kind: "filter", gpu: true }), true, "gpu (WGSL preview+export) renders");

// --- onlyRendered keeps exactly the renderable packages -------------------
const rendered = onlyRendered(catalogue);
const expectedRendered = catalogue.filter((p) => rendersOf(p)).map((p) => p.id);
assert.deepEqual(
  rendered.map((p) => p.id),
  expectedRendered,
  "onlyRendered keeps exactly the renders:true packages, in catalogue order",
);
// every kept package renders; every dropped one does not.
for (const p of rendered) assert.ok(rendersOf(p), `${p.id} kept ⇒ renders`);
for (const p of catalogue) {
  if (!rendersOf(p)) assert.ok(!rendered.includes(p), `${p.id} dropped ⇒ does not render`);
}

// --- the count matches the engine's real renderable set (43 today) --------
// 43 = 25 audio Concat + 12 nexus.* ffmpeg visuals + 6 built-in WGSL shaders
//      (adjust is a filter, the other five are effects: 12+5 = 17 effects, 1
//      filter, 25 audio).
const live = countRendering(catalogue);
assert.equal(live, 43, "engine can draw 43 packages right now");
assert.equal(rendered.length, live, "onlyRendered length equals the live count");
const liveByKind: Record<string, number> = {};
for (const p of catalogue) if (rendersOf(p)) liveByKind[p.kind] = (liveByKind[p.kind] ?? 0) + 1;
assert.deepEqual(
  liveByKind,
  { effect: 17, filter: 1, audio: 25 },
  "live split: 17 effects + 1 filter + 25 audio",
);

// --- filterRenderable: the toggle is a no-op off, the filter on -----------
assert.equal(
  filterRenderable(catalogue, false).length,
  catalogue.length,
  "toggle off ⇒ everything (default view shows all)",
);
assert.equal(
  filterRenderable(catalogue, true).length,
  live,
  "toggle on ⇒ only the renderable ones",
);

console.log("catalogue-filter.test.ts: all assertions passed (166 packages, 43 render)");
