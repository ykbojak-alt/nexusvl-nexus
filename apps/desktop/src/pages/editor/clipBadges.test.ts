// W-075 P4 — clip badge builder. Run:
//   node --experimental-strip-types apps/desktop/src/pages/editor/clipBadges.test.ts
import assert from "node:assert/strict";
import { buildClipBadges, type BadgePackage } from "./clipBadges.ts";

// Stub catalogue lookup mirroring effects.data: id → {name, kind, renders}.
const catalogue: Record<string, BadgePackage> = {
  "audio.reverb": { id: "audio.reverb", name: "Reverb", kind: "audio", renders: true },
  "nexus.glow": { id: "nexus.glow", name: "Glow", kind: "effect", renders: true }, // ffmpeg visual
  "wgsl.chromatic": { id: "wgsl.chromatic", name: "Chromatic", kind: "filter", renders: false },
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
const kf = buildClipBadges(
  {
    keyframes: [
      { param: "opacity", keys: [{ at: 0 }] },
      { param: "volume", keys: [{ at: 0 }] },
      { param: "gainDb", keys: [{ at: 0 }] },
      { param: "transform.x", keys: [{ at: 0 }] },
      { param: "empty", keys: [] },
    ],
  },
  lookup,
);
assert.equal(kf.length, 4, "empty keyframe track produces no badge");
const byParam = Object.fromEntries(kf.map((b) => [b.id, b.state]));
assert.equal(byParam["opacity"], "export");
assert.equal(byParam["volume"], "export");
assert.equal(byParam["gainDb"], "export");
assert.equal(byParam["transform.x"], "none", "non-engine param is marked not rendered");
assert.ok(!("empty" in byParam));
assert.ok(kf.every((b) => b.kind === "keyframe"));

// --- mixed clip: effects then keyframes, both kinds present ---
const mixed = buildClipBadges(
  {
    effects: [{ id: "audio.reverb", enabled: true }, { id: "wgsl.chromatic", enabled: true }],
    keyframes: [{ param: "opacity", keys: [{ at: 0 }] }],
  },
  lookup,
);
assert.equal(mixed.length, 3);
assert.deepEqual(mixed.map((b) => b.kind), ["effect", "effect", "keyframe"]);
assert.deepEqual(mixed.map((b) => b.state), ["live", "none", "export"]);

// Empty clip → no badges (renders nothing, no empty chrome).
assert.equal(buildClipBadges({}, lookup).length, 0);

console.log("clipBadges.test.ts: all assertions passed");
