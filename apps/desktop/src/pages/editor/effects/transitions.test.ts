// W-074-P13 — transition catalogue mapping tests. Run:
//   node --experimental-strip-types apps/desktop/src/pages/editor/effects/transitions.test.ts
// transitions.data.ts is self-contained (its only import is type-only and
// stripped), and tracks.ts has no imports, so Node loads both directly.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
import { TRANSITION_MAP, UNSUPPORTED, transitionKindOf } from "./transitions.data.ts";
import { TRANSITION_KINDS } from "../tracks.ts";

const here = dirname(fileURLToPath(import.meta.url));
const catalogue = JSON.parse(
  readFileSync(join(here, "../../../assets/effects/catalogue.json"), "utf8"),
) as { id: string; kind: string }[];

const transitions = catalogue.filter((p) => p.kind === "transition").map((p) => p.id);
const validKinds = new Set(TRANSITION_KINDS.map((k) => k.value));

// --- the catalogue carries exactly 28 transitions -------------------------
assert.equal(transitions.length, 28, "catalogue has 28 transitions");
assert.equal(new Set(transitions).size, 28, "transition ids are unique");

// --- the table is total over the catalogue --------------------------------
const mapped = Object.keys(TRANSITION_MAP);
const known = new Set([...mapped, ...UNSUPPORTED]);
for (const id of transitions) {
  assert.ok(known.has(id), `catalogue transition ${id} is in the mapping or UNSUPPORTED`);
}

// --- nothing extra: every key in the table is a real catalogue transition --
for (const id of mapped) {
  assert.ok(transitions.includes(id), `mapped id ${id} exists in the catalogue`);
}
for (const id of UNSUPPORTED) {
  assert.ok(transitions.includes(id), `unsupported id ${id} exists in the catalogue`);
}
// mapped and unsupported must not overlap.
for (const id of mapped) {
  assert.ok(!UNSUPPORTED.includes(id), `${id} is not both mapped and unsupported`);
}

// --- every mapped kind is a real engine TransitionKind --------------------
for (const [id, kind] of Object.entries(TRANSITION_MAP)) {
  assert.ok(validKinds.has(kind), `${id} → ${kind} is a valid TransitionKind`);
}

// --- transitionKindOf behaviour -------------------------------------------
assert.equal(transitionKindOf("concat.dissolve"), "dissolve");
assert.equal(transitionKindOf("concat.blinds"), "wipe");
assert.equal(transitionKindOf("concat.cube"), null, "unsupported → null");

// every catalogue id resolves to mapped-or-null (never a stray kind).
for (const id of transitions) {
  const k = transitionKindOf(id);
  assert.ok(k === null || validKinds.has(k), `${id} resolves to a kind or null`);
}

console.log("transitions.test.ts: all assertions passed");
