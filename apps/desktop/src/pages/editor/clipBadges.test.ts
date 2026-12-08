// W-075 P4 — clip badge builder. Run:
//   node --experimental-strip-types apps/desktop/src/pages/editor/clipBadges.test.ts
import assert from "node:assert/strict";
import { buildClipBadges, type BadgePackage } from "./clipBadges.ts";

// Stub catalogue lookup mirroring effects.data: id → {name, kind, renders, gpu}.
const catalogue: Record<string, BadgePackage> = {
  "audio.reverb": { id: "audio.reverb", name: "Reverb", kind: "audio", renders: true },
  "nexus.glow": { id: "nexus.glow", name: "Glow", kind: "effect", renders: true }, // ffmpeg visual
  "wgsl.chromatic": { id: "wgsl.chromatic", name: "Chromatic", kind: "filter", renders: false },
  "concat.vignette": { id: "concat.vignette", name: "Vignette", kind: "effect", renders: false, gpu: true }, // WGSL runtime
};
const lookup = (id: string) => catalogue[id];

// --- effect cases ---
// audio package → live (heard in preview AND export).
const audio = buildClipBadges({ effects: [{ id: "audio.reverb", enabled: true }] }, lookup);
assert.equal(audio.length, 1);
assert.equal(audio[0].state, "live", "audio package is live");
assert.equal(audio[0].label, "Reverb");

// visual package with an ffmpeg backend → export only.
const visual = buildClipBadges({ effects: [{ id: "nexus.glow", enabled: true }] }, lookup);
assert.equal(visual[0].state, "export", "ffmpeg visual renders on export only");

// 0.7.2: a WGSL package the runtime draws → live (preview + export).
const wgsl = buildClipBadges({ effects: [{ id: "concat.vignette", enabled: true }] }, lookup);
assert.equal(wgsl[0].state, "live", "WGSL runtime effect is live (preview + export)");

// package with no backend (shader/filter) → none.
const shader = buildClipBadges({ effects: [{ id: "wgsl.chromatic", enabled: true }] }, lookup);
assert.equal(shader[0].state, "none", "no-backend package is not rendered");

// unknown package → none (honest: can't promise what we can't find).
const unknown = buildClipBadges({ effects: [{ id: "ghost.pkg", enabled: true }] }, lookup);
assert.equal(unknown[0].state, "none", "unknown package → none");
assert.equal(unknown[0].label, "ghost.pkg", "unknown falls back to id as label");

// disabled effect is skipped entirely.
assert.equal(buildClipBadges({ effects: [{ id: "audio.reverb", enabled: false }] }, lookup).length, 0);

// --- keyframe cases ---
// engine-rendered params → export; others → none; empty tracks skipped.
// --- keyframe roll-up: one badge counting keys across rendered params only ---
const kf = buildClipBadges(
  {
    keyframes: [
      { param: "opacity", keys: [{ at: 0 }, { at: 1 }] }, // 2 keys
      { param: "volume", keys: [{ at: 0 }] }, // 1
      { param: "gainDb", keys: [{ at: 0 }, { at: 1 }, { at: 2 }] }, // 3
      { param: "transform.x", keys: [{ at: 0 }] }, // not keyframed by engine → excluded
      { param: "empty", keys: [] }, // empty → excluded
    ],
  },
  lookup,
);
assert.equal(kf.length, 1, "keyframes collapse to one roll-up badge");
assert.equal(kf[0].kind, "keyframe");
assert.equal(kf[0].count, 6, "counts only rendered params (2+1+3)");
assert.equal(kf[0].state, "export");
assert.deepEqual(
  kf[0].breakdown,
  [
    { param: "opacity", count: 2 },
    { param: "volume", count: 1 },
    { param: "gainDb", count: 3 },
  ],
  "breakdown lists rendered params only, not transform.x/empty",
);

// Only non-rendered params → no keyframe badge at all (honest: no live keys).
const unrenderable = buildClipBadges({ keyframes: [{ param: "transform.x", keys: [{ at: 0 }] }] }, lookup);
assert.equal(unrenderable.length, 0, "non-rendered params produce no keyframe badge");

// --- mixed clip: effects then the keyframe roll-up ---
const mixed = buildClipBadges(
  {
    effects: [{ id: "audio.reverb", enabled: true }, { id: "wgsl.chromatic", enabled: true }],
    keyframes: [{ param: "opacity", keys: [{ at: 0 }, { at: 1 }] }],
  },
  lookup,
);
assert.equal(mixed.length, 3);
assert.deepEqual(mixed.map((b) => b.kind), ["effect", "effect", "keyframe"]);
assert.deepEqual(mixed.map((b) => b.state), ["live", "none", "export"]);
assert.equal(mixed[2].count, 2);

// Empty clip → no badges (renders nothing, no empty chrome).
assert.equal(buildClipBadges({}, lookup).length, 0);

console.log("clipBadges.test.ts: all assertions passed");
