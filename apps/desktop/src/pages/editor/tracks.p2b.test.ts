// Node-runnable checks for the W-073-P2b Concat timeline ops. Run:
//   node apps/desktop/src/pages/editor/tracks.p2b.test.ts
import assert from "node:assert/strict";
import {
  clipIdsAtMs,
  clipOutEndMs,
  copyClipsForPaste,
  duplicateClip,
  newClip,
  pasteClipsAt,
  setClipFade,
  setClipGain,
  splitClipAtMs,
  splitClipsAtMs,
  toggleClipsMuted,
  trimClipsToPlayhead,
  MAX_CLIP_GAIN,
  MIN_CLIP_GAIN,
  type TrackClip,
  type TrackLayer,
} from "./tracks.ts";

const layer = (id: string, clips: TrackClip[] = [], over: Partial<TrackLayer> = {}): TrackLayer => ({
  id,
  kind: "video",
  name: id,
  enabled: true,
  locked: false,
  muted: false,
  size: "auto",
  opacity: 1,
  blend: "normal",
  clips,
  ...over,
});

const clipAt = (start: number, dur: number, file = "m.mp4"): TrackClip => {
  const c = newClip(file, dur, start);
  c.id = `c_${start}_${dur}_${Math.random().toString(36).slice(2, 7)}`;
  return c;
};

// ---- splitClipAtMs: razor split at absolute ms across layers ----
{
  const a = clipAt(0, 4000);
  const b = clipAt(5000, 3000, "b.mp4");
  const layers = [layer("L1", [a]), layer("L2", [b])];
  const out = splitClipAtMs(layers, a.id, 2000);
  assert.notEqual(out, layers, "split produces a new array");
  const l1 = out[0];
  assert.equal(l1.clips.length, 2, "one clip became two");
  assert.equal(l1.clips[0].timelineStartMs, 0);
  assert.equal(l1.clips[0].srcOutMs, 2000, "left half keeps source [0,2000)");
  assert.equal(l1.clips[1].timelineStartMs, 2000);
  assert.equal(l1.clips[1].srcInMs, 2000);
  assert.equal(clipOutEndMs(l1.clips[1]), 4000, "right half ends at old end");
  assert.equal(out[1], layers[1], "untouched layer keeps identity");

  // No-op cases return the SAME array (no undo entry).
  assert.equal(splitClipAtMs(layers, "nope", 1000), layers, "missing clip");
  assert.equal(splitClipAtMs(layers, a.id, 50), layers, "left half < MIN_SPLIT_MS");
  assert.equal(splitClipAtMs(layers, a.id, 3990), layers, "right half < MIN_SPLIT_MS");
  const locked = [layer("L1", [a], { locked: true })];
  assert.equal(splitClipAtMs(locked, a.id, 2000), locked, "locked layer");
}

// ---- setClipGain: volume line, gain 0..2 ----
{
  const c = clipAt(0, 4000);
  const l = layer("L", [c]);
  const g2 = setClipGain(l, c.id, 2);
  assert.equal(g2.clips[0].volume, 2);
  assert.equal(g2.clips[0].gainDb, null);
  const g0 = setClipGain(g2, c.id, 0);
  assert.equal(g0.clips[0].volume, 0);
  const unity = setClipGain(g0, c.id, 1);
  assert.equal(unity.clips[0].volume, null, "unity stores null (inherit)");
  const clamped = setClipGain(l, c.id, 5);
  assert.equal(clamped.clips[0].volume, MAX_CLIP_GAIN, "clamped to 2");
  const neg = setClipGain(l, c.id, -1);
  assert.equal(neg.clips[0].volume, MIN_CLIP_GAIN, "clamped to 0");
  // gainDb set → drag clears it (linear line is the authority).
  const withDb = layer("L", [{ ...c, gainDb: -6 }]);
  const out = setClipGain(withDb, c.id, 1.5);
  assert.equal(out.clips[0].gainDb, null);
  assert.equal(out.clips[0].volume, 1.5);
  // No-op returns same layer.
  assert.equal(setClipGain(l, c.id, 1), l, "unity on fresh clip = same layer");
  assert.equal(setClipGain(l, "nope", 1.5), l);
}

// ---- setClipFade: fade knobs, clamped to clip span ----
{
  const c = clipAt(0, 5000);
  const l = layer("L", [c]);
  const out = setClipFade(l, c.id, "in", 1200);
  assert.equal(out.clips[0].fadeInMs, 1200);
  const outEnd = setClipFade(out, c.id, "out", 800);
  assert.equal(outEnd.clips[0].fadeOutMs, 800);
  assert.equal(outEnd.clips[0].fadeInMs, 1200, "other edge untouched");
  const over = setClipFade(l, c.id, "in", 99999);
  assert.equal(over.clips[0].fadeInMs, 5000, "clamped to clip span");
  const neg = setClipFade(l, c.id, "in", -50);
  assert.equal(neg.clips[0].fadeInMs, 0);
  assert.equal(setClipFade(l, c.id, "in", 0), l, "no-op same layer");
}

// ---- trimClipsToPlayhead: Q/W delete-left/right with ripple ----
{
  // Clip A [0,5000), follower B [5000,8000) on same layer; playhead 2000.
  const a = clipAt(0, 5000, "a.mp4");
  const b = clipAt(5000, 3000, "b.mp4");
  const layers = [layer("L", [a, b])];

  // Q (delete left): keep [2000,5000) → A becomes [0,3000) with srcIn=2000;
  // B ripples left by removed 2000 → starts at 3000.
  const q = trimClipsToPlayhead(layers, new Set([a.id]), 2000, "left");
  assert.notEqual(q, layers);
  const qa = q[0].clips[0];
  assert.equal(qa.timelineStartMs, 0, "kept part ripples back to clip start");
  assert.equal(qa.srcInMs, 2000, "source in-point advanced by deleted span");
  assert.equal(clipOutEndMs(qa), 3000);
  const qb = q[0].clips[1];
  assert.equal(qb.timelineStartMs, 3000, "follower closed the gap");
  assert.equal(qb.id, b.id);

  // W (delete right): keep [0,2000) → A ends at 2000 (srcOut=2000); B → 2000.
  const w = trimClipsToPlayhead(layers, new Set([a.id]), 2000, "right");
  const wa = w[0].clips[0];
  assert.equal(clipOutEndMs(wa), 2000);
  assert.equal(wa.srcOutMs, 2000);
  assert.equal(wa.timelineStartMs, 0);
  assert.equal(w[0].clips[1].timelineStartMs, 2000, "follower ripples left");

  // Playhead outside the clip → same array.
  assert.equal(trimClipsToPlayhead(layers, new Set([a.id]), 6000, "left"), layers);
  // Kept side < MIN_SPLIT_MS → skipped.
  assert.equal(trimClipsToPlayhead(layers, new Set([a.id]), 4950, "left"), layers);
  // Locked layer untouched.
  const locked = [layer("L", [a, b], { locked: true })];
  assert.equal(trimClipsToPlayhead(locked, new Set([a.id]), 2000, "left"), locked);
  // Text clips are never trimmed.
  const tc = { ...clipAt(0, 5000), text: { text: "hi", style: null, align: 5, x: null, y: null } };
  const tl = [layer("T", [tc], { kind: "text" })];
  assert.equal(trimClipsToPlayhead(tl, new Set([tc.id]), 2000, "left"), tl);
}

// ---- copyClipsForPaste / pasteClipsAt: Ctrl+C/V ----
{
  const a = clipAt(1000, 3000, "a.mp4");
  const b = clipAt(5000, 2000, "b.mp4");
  a.transitionIn = { kind: "crossfade", durationMs: 400 };
  const layers = [layer("L1", [a]), layer("L2", [b])];

  const clipboard = copyClipsForPaste(layers, [a.id, b.id]);
  assert.equal(clipboard.length, 2);
  assert.deepEqual(
    clipboard.map((i) => i.layerId).sort(),
    ["L1", "L2"],
  );
  // Mutating the source clip must not leak into the clipboard snapshot.
  a.timelineStartMs = 9999;
  assert.equal(clipboard[0].clip.timelineStartMs, 1000);

  // Paste anchored at playhead 10000: earliest copied clip (a@1000) lands at
  // 10000 → delta +9000 → a@10000, b@14000 (relative offset preserved).
  const res = pasteClipsAt(layers, clipboard, 10000);
  assert.ok(res);
  const l1 = res.next[0];
  const l2 = res.next[1];
  assert.equal(l1.clips.length, 2, "a pasted onto its original layer");
  assert.equal(l1.clips[1].timelineStartMs, 10000);
  assert.notEqual(l1.clips[1].id, a.id, "fresh id");
  assert.equal(l1.clips[1].transitionIn?.kind, "crossfade", "payload carried");
  assert.equal(l2.clips[1].timelineStartMs, 14000, "b keeps offset on its layer");
  assert.equal(res.pastedIds.length, 2);

  // Paste twice → independent objects (no shared transition refs).
  const res2 = pasteClipsAt(res.next, clipboard, 20000);
  assert.ok(res2);
  const p1 = res.next[0].clips[1];
  const p2 = res2.next[0].clips[2];
  assert.notEqual(p1.transitionIn, p2.transitionIn, "no shared nested objects");

  // Locked target layer → skipped; empty clipboard → null.
  const lockedLayers = [layer("L1", [a], { locked: true }), layer("L2", [b])];
  const partial = pasteClipsAt(lockedLayers, clipboard, 10000);
  assert.ok(partial);
  assert.equal(partial.next[0].clips.length, 1, "locked layer skipped");
  assert.equal(partial.next[1].clips.length, 2, "unlocked layer still pasted");
  assert.equal(pasteClipsAt(layers, [], 10000), null);
  assert.equal(copyClipsForPaste(layers, []).length, 0);
}

// ---- toggleClipsMuted: M key ----
{
  const a = clipAt(0, 3000);
  const b = clipAt(4000, 2000);
  b.muted = true;
  const layers = [layer("L", [a, b])];
  const out = toggleClipsMuted(layers, [a.id, b.id]);
  assert.equal(out[0].clips[0].muted, true, "unmuted → muted");
  assert.equal(out[0].clips[1].muted, false, "muted → unmuted (per-clip)");
  // No-op cases.
  assert.equal(toggleClipsMuted(layers, []), layers);
  assert.equal(toggleClipsMuted(layers, ["nope"]), layers);
  const locked = [layer("L", [a], { locked: true })];
  assert.equal(toggleClipsMuted(locked, [a.id]), locked);
}

// ---- splitClipsAtMs + clipIdsAtMs: Ctrl+B batch ----
{
  const a = clipAt(0, 5000);
  const b = clipAt(1000, 4000, "b.mp4"); // overlaps a
  const layers = [layer("L", [a, b])];
  const ids = clipIdsAtMs(layers, 2000);
  assert.deepEqual(ids.sort(), [a.id, b.id].sort(), "both clips span 2000");
  const out = splitClipsAtMs(layers, new Set(ids), 2000);
  assert.equal(out[0].clips.length, 4, "both split");
  // Locked layer contributes nothing.
  const locked = [layer("L", [a, b], { locked: true })];
  assert.equal(clipIdsAtMs(locked, 2000).length, 0);
  assert.equal(splitClipsAtMs(locked, new Set([a.id]), 2000), locked);
}

// ---- W-077 fix: `link` must not bloat the selection after dup/split/paste ----
{
  // two clips linked into ONE group (detached A/V pair)
  const v = clipAt(0, 3000, "v.mp4");
  v.link = "grp1";
  const a = clipAt(0, 3000, "a.wav");
  a.link = "grp1";

  // paste: the pasted pair keeps a NEW shared group id, distinct from the
  // originals, so clicking a pasted clip never selects the originals.
  const layers = [layer("V", [v]), layer("A", [a])];
  const clipboard = copyClipsForPaste(layers, [v.id, a.id]);
  const res = pasteClipsAt(layers, clipboard, 10000);
  assert.ok(res);
  const pastedV = res!.next[0].clips[res!.next[0].clips.length - 1];
  const pastedA = res!.next[1].clips[res!.next[1].clips.length - 1];
  assert.ok(pastedA.link, "pasted audio carries a link");
  assert.equal(pastedV.link, pastedA.link, "pasted pair stays linked together");
  assert.notEqual(pastedV.link, "grp1", "pasted group id differs from the originals'");
  // the originals are untouched
  assert.equal(res!.next[0].clips[0].link, "grp1");
  assert.equal(res!.next[1].clips[0].link, "grp1");

  // split: the right half drops `link` (the left keeps it) — clicking either
  // half selects one clip, not the source group.
  const out = splitClipAtMs([layer("V", [v])], v.id, 1000);
  const halves = out[0].clips;
  assert.equal(halves.length, 2);
  assert.equal(halves[0].link, "grp1", "left half keeps the link");
  assert.equal(halves[1].link, undefined, "right half is independent");

  // duplicate: the copy drops `link` (it's a new clip, not a group member).
  const dupd = duplicateClip(layer("V", [v]), v.id);
  assert.equal(dupd.clips.length, 2);
  assert.equal(dupd.clips[0].link, "grp1", "original keeps the link");
  assert.equal(dupd.clips[1].link, undefined, "duplicate drops the link");
}

console.log("tracks.p2b.test.ts: all checks passed");
