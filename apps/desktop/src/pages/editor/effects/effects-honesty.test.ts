// W-075-P7 / 0.7.2 — render-reality (honest labels) tests. Run:
//   node --experimental-strip-types src/pages/editor/effects/effects-honesty.test.ts
// effects-honesty.ts has no imports, so Node loads it directly.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { renderReality } from "./effects-honesty.ts";

// --- the three cases, pinned by semantics ------------------------------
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
  "a visual effect with an ffmpeg backend renders on export only (not preview)",
);
assert.equal(
  renderReality({ kind: "filter", renders: true }),
  "export",
  "a visual filter with an ffmpeg backend renders on export only",
);
assert.equal(
  renderReality({ kind: "effect", gpu: true }),
  "preview+export",
  "a WGSL visual the engine draws is preview+export (0.7.2, GPU-dependent)",
);
assert.equal(
  renderReality({ kind: "filter", gpu: true }),
  "preview+export",
  "a WGSL filter the engine draws is preview+export",
);
assert.equal(
  renderReality({ kind: "effect", renders: true, gpu: true }),
  "preview+export",
  "a visual that draws in preview AND on export is preview+export",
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
  "any non-audio with an ffmpeg backend is export-only",
);

// --- honesty on the real catalogue -------------------------------------
const here = dirname(fileURLToPath(import.meta.url));
const catalogue = JSON.parse(
  readFileSync(join(here, "../../../assets/effects/catalogue.json"), "utf8"),
) as { id: string; kind: string; renders?: boolean; gpu?: boolean }[];

// No package is labelled preview+export unless it draws in both places: an audio
// backend, an ffmpeg export backend the preview also mirrors, or the WGSL runtime
// (gpu) which now renders on both paths. No package is "soon" if it has any
// backend.
let previewExportCount = 0;
let exportCount = 0;
let soonCount = 0;
for (const p of catalogue) {
  const r = renderReality(p);
  const backend = p.renders ?? p.kind === "audio";
  if (r === "preview+export") {
    previewExportCount += 1;
    assert.ok(backend || p.gpu === true, `${p.id}: preview+export ⇒ has backend or gpu`);
  } else if (r === "export") {
    exportCount += 1;
    assert.notEqual(p.kind, "audio", `${p.id}: export-only ⇒ not audio`);
    assert.ok(p.renders, `${p.id}: export-only ⇒ has backend`);
    assert.ok(p.gpu !== true, `${p.id}: export-only ⇒ not gpu (gpu would be preview+export)`);
  } else {
    soonCount += 1;
    assert.ok(!backend, `${p.id}: soon ⇒ no export backend`);
    assert.ok(p.gpu !== true, `${p.id}: soon ⇒ not gpu`);
  }
}

// Split sanity: 25 audio heard in preview+export, 6 built-in WGSL shaders drawn
// in preview+export (0.7.2, GPU-dependent), 12 nexus.* visuals on export only,
// 123 soon. 166 total.
assert.equal(previewExportCount, 31, "31 packages draw in preview + export (25 audio + 6 WGSL)");
assert.equal(exportCount, 12, "12 visual packages rendered on export only");
assert.equal(soonCount, 123, "123 packages are soon (drawn nowhere)");
assert.equal(
  previewExportCount + exportCount + soonCount,
  166,
  "split covers the whole catalogue",
);
// the 6 WGSL shaders are the preview+export visuals.
const gpuIds = catalogue.filter((p) => p.gpu === true).map((p) => p.id).sort();
assert.deepEqual(
  gpuIds,
  [
    "concat.adjust",
    "concat.flicker",
    "concat.posterize",
    "concat.remove-black",
    "concat.vignette",
    "concat.white-balance",
  ],
  "exactly the 6 built-in WGSL shaders carry gpu:true",
);

console.log(
  `effects-honesty.test.ts: all assertions passed (${previewExportCount} preview+export, ${exportCount} export, ${soonCount} soon)`,
);