// W-075-P7 — render-reality (honest labels) tests. Run:
//   node --experimental-strip-types src/pages/editor/effects/effects-honesty.test.ts
// effects-honesty.ts has no imports, so Node loads it directly.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { renderReality } from "./effects-honesty.ts";

// --- the three cases, pinned by semantics -------------------------------
assert.equal(
  renderReality({ kind: "audio", renders: true }),
  "preview+export",
  "audio with a backend is heard in preview + export",
);
assert.equal(
  renderReality({ kind: "audio" }),
  "preview+export",
  "audio with no flag renders (legacy default) ⇒ preview+export",
);
assert.equal(
  renderReality({ kind: "effect", renders: true }),
  "export",
  "a visual effect with a backend renders on export only (not preview)",
);
assert.equal(
  renderReality({ kind: "filter", renders: true }),
  "export",
  "a visual filter with a backend renders on export only",
);
assert.equal(
  renderReality({ kind: "filter" }),
  "soon",
  "a visual with no backend is soon",
);
assert.equal(
  renderReality({ kind: "transition", renders: false }),
  "soon",
  "explicit renders:false ⇒ soon",
);
assert.equal(
  renderReality({ kind: "audio", renders: false }),
  "soon",
  "an audio package with no backend (explicit false) is soon, not preview",
);
assert.equal(
  renderReality({ kind: "generator", renders: true }),
  "export",
  "any non-audio with a backend is export-only",
);

// --- honesty on the real catalogue -------------------------------------
const here = dirname(fileURLToPath(import.meta.url));
const catalogue = JSON.parse(
  readFileSync(join(here, "../../../assets/effects/catalogue.json"), "utf8"),
) as { id: string; kind: string; renders?: boolean }[];

// No package without a backend may be labelled preview+export — that is the
// whole point: we never promise a preview that does not exist.
let previewCount = 0;
let exportCount = 0;
let soonCount = 0;
for (const p of catalogue) {
  const r = renderReality(p);
  if (r === "preview+export") {
    previewCount += 1;
    assert.equal(p.kind, "audio", `${p.id}: preview+export ⇒ audio`);
    assert.ok(p.renders ?? p.kind === "audio", `${p.id}: preview+export ⇒ has backend`);
  } else if (r === "export") {
    exportCount += 1;
    assert.notEqual(p.kind, "audio", `${p.id}: export-only ⇒ not audio`);
    assert.ok(p.renders, `${p.id}: export-only ⇒ has backend`);
  } else {
    soonCount += 1;
    assert.ok(!(p.renders ?? p.kind === "audio"), `${p.id}: soon ⇒ no backend`);
  }
}

// Split sanity: 25 audio render in preview+export, 12 nexus.* visuals in export,
// the remaining 129 are soon (166 total).
assert.equal(previewCount, 25, "25 audio packages heard in preview + export");
assert.equal(exportCount, 12, "12 visual packages rendered on export only");
assert.equal(soonCount, 129, "129 packages are soon (no backend)");
assert.equal(previewCount + exportCount + soonCount, 166, "split covers the whole catalogue");

console.log(
  `effects-honesty.test.ts: all assertions passed (${previewCount} preview+export, ${exportCount} export, ${soonCount} soon)`,
);
