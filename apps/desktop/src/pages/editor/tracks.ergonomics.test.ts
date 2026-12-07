// Node-runnable checks for the W-070.18 playback + editing helpers. Run:
//   node apps/desktop/src/pages/editor/tracks.ergonomics.test.ts
// tracks.ts stays self-contained (relative import only) so Node can load it.
import assert from "node:assert/strict";
import {
  adjacentPairAt,
  rollEdit,
  applyClipAttrs,
  copyClipAttrs,
  duplicateClip,
  nudgeClip,
  reorderLayer,
  followPlayhead,
  formatTimecode,
  clipsInRange,
  removeClips,
  nextNeighborStartMs,
  rippleMoveClip,
  rippleTrimEnd,
  rateStretchClip,
  MIN_SPEED,
  MAX_SPEED,
  clipOutEndMs,
  newClip,
  clampView,
  fullView,
  type TrackLayer,
} from "./tracks.ts";

const layer = (id: string, clips = [] as ReturnType<typeof newClip>[]): TrackLayer => ({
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
});

// formatTimecode: HH:MM:SS:FF at fps, frame-in-second, negatives clamp to 0.
{
  assert.equal(formatTimecode(0, 30), "00:00:00:00");
  assert.equal(formatTimecode(1000, 30), "00:00:01:00");
  assert.equal(formatTimecode(1500, 30), "00:00:01:15");
  assert.equal(formatTimecode(3_723_000, 30), "01:02:03:00");
  assert.equal(formatTimecode(-500, 30), "00:00:00:00", "negative clamps");
  // 60fps frame boundary.
  assert.equal(formatTimecode(1516, 60), "00:00:01:30");
}

// duplicateClip: fresh id, start offset by the source length, other fields kept.
{
  const c = { ...newClip("media/a.mp4", 2000, 1000) };
  const l = layer("L", [c]);
  const out = duplicateClip(l, c.id);
  assert.equal(out.clips.length, 2);
  const dup = out.clips[1];
  assert.notEqual(dup.id, c.id, "fresh id");
  assert.equal(dup.timelineStartMs, 3000, "butt-up after the original");
  assert.equal(dup.srcOutMs, c.srcOutMs, "source span carries over");
  // Unknown clip = no-op.
  assert.equal(duplicateClip(l, "nope"), l);
}

// nudgeClip: shifts start, clamps at 0, rounds, skips no-op identity.
{
  const c = { ...newClip("m.mp4", 2000, 1000) };
  const l = layer("L", [c]);
  assert.equal(nudgeClip(l, c.id, -250).clips[0].timelineStartMs, 750);
  assert.equal(nudgeClip(l, c.id, -5000).clips[0].timelineStartMs, 0, "clamped to 0");
  assert.equal(nudgeClip(l, c.id, 0), l, "zero nudge is identity");
  // A start already at 0 nudged further left clamps to 0 → identity (no undo entry).
  const at0 = layer("Z", [{ ...newClip("m.mp4", 2000, 0) }]);
  assert.equal(nudgeClip(at0, at0.clips[0].id, -500), at0, "clamped-to-0 is identity");
}

// reorderLayer: absolute index in bottom→top, clamped, identity when unchanged.
{
  const a = layer("a"), b = layer("b"), c = layer("c");
  const out = reorderLayer([a, b, c], "a", 2);
  assert.deepEqual(out.map((l) => l.id), ["b", "c", "a"]);
  assert.deepEqual(reorderLayer([a, b, c], "c", 0).map((l) => l.id), ["c", "a", "b"]);
  const arr = [a, b, c];
  assert.equal(reorderLayer(arr, "b", 1), arr, "same index is identity");
  assert.deepEqual(reorderLayer(arr, "a", 99).map((l) => l.id), reorderLayer(arr, "a", 2).map((l) => l.id), "index clamped");
}

// followPlayhead: inside margin = no change; outside = pan so it sits at lead.
{
  const dur = 10_000;
  const view = clampView({ startMs: 0, spanMs: 4000 }, dur, 1000);
  const inside = followPlayhead(view, 2000, dur, 1000); // 50% — inside
  assert.equal(inside, view, "inside margin is identity");
  const after = followPlayhead(view, 3950, dur, 1000); // ~99% — outside
  assert.ok(after.startMs > view.startMs, "scrolls forward");
  assert.ok(after.startMs !== view.startMs);
}

// fullView sanity for the auto-scroll guard (full span = no scroll needed).
{
  const fv = fullView(5000);
  assert.equal(fv.startMs, 0);
  assert.equal(fv.spanMs, 5000);
}

// clipsInRange: time-window intersection across lanes; locked lanes skipped.
{
  const a = { ...newClip("a.mp4", 2000, 0) }; // [0,2000)
  const b = { ...newClip("b.mp4", 2000, 3000) }; // [3000,5000)
  const L1 = layer("L1", [a]);
  const L2 = layer("L2", [b]);
  const hit = clipsInRange([L1, L2], 1500, 3200); // touches both ends
  assert.ok(hit.has(a.id) && hit.has(b.id), "both intersect the window");
  const miss = clipsInRange([L1, L2], 2200, 2800); // in the gap
  assert.equal(miss.size, 0, "gap selects nothing");
  const locked = { ...L1, locked: true };
  assert.equal(clipsInRange([locked], 0, 2000).size, 0, "locked lane is skipped");
}

// removeClips: drops every listed id across lanes; locked lanes untouched.
{
  const a = { ...newClip("a.mp4", 1000, 0) };
  const b = { ...newClip("b.mp4", 1000, 0) };
  const c = { ...newClip("c.mp4", 1000, 0) };
  const L1 = layer("L1", [a, b]);
  const L2 = { ...layer("L2", [c]), locked: true };
  const out = removeClips([L1, L2], new Set([a.id, b.id, c.id]));
  assert.equal(out[0].clips.length, 0, "both on unlocked lane removed");
  assert.equal(out[1].clips.length, 1, "locked lane keeps its clip");
}

// nextNeighborStartMs: nearest clip starting after this clip; null when last.
{
  const a = { ...newClip("a.mp4", 1000, 0) }; // [0,1000)
  const b = { ...newClip("b.mp4", 1000, 2000) }; // next
  const c = { ...newClip("c.mp4", 1000, 5000) };
  const l = layer("L", [a, b, c]);
  assert.equal(nextNeighborStartMs(l, a.id), 2000, "nearest follower");
  assert.equal(nextNeighborStartMs(l, b.id), 5000, "skips to next");
  assert.equal(nextNeighborStartMs(l, c.id), null, "last clip has none");
  assert.equal(nextNeighborStartMs(l, "nope"), null, "unknown id");
}

// rippleTrimEnd: grows/shrinks the out point and pulls/pushes followers together.
{
  const a = { ...newClip("a.mp4", 1000, 0) }; // [0,1000)
  const b = { ...newClip("b.mp4", 1000, 1000) }; // [1000,2000)
  const c = { ...newClip("c.mp4", 1000, 2000) }; // [2000,3000)
  const base = layer("L", [a, b, c]);
  // Extend a's end to 1500: durationMs just needs to be large enough.
  const out = rippleTrimEnd(base, a.id, 1500, { durationMs: 10_000 });
  const [ra, rb, rc] = out.clips;
  assert.equal(ra.srcOutMs, 1500, "trimmed clip grew");
  assert.equal(rb.timelineStartMs, 1500, "follower pushed by +500");
  assert.equal(rc.timelineStartMs, 2500, "second follower pushed by +500");
  // Shrink a's end to 600: followers pulled in by -400.
  const out2 = rippleTrimEnd(base, a.id, 600, { durationMs: 10_000 });
  assert.equal(out2.clips[1].timelineStartMs, 600, "follower pulled by -400");
  assert.equal(out2.clips[2].timelineStartMs, 1600);
  // Idempotent from the same base (undo-as-one-step, no compounding).
  const twice = rippleTrimEnd(base, a.id, 1500, { durationMs: 10_000 });
  assert.deepEqual(
    twice.clips.map((x) => x.timelineStartMs),
    out.clips.map((x) => x.timelineStartMs),
    "same base reproduces, never compounds",
  );
  // Trim before the neighbour (no collision) still shifts nobody when end < next start.
  const short = rippleTrimEnd(base, a.id, 800, { durationMs: 10_000 });
  assert.equal(short.clips[1].timelineStartMs, 800, "follower tracks the smaller end");
}

// rippleMoveClip: absolute move shifts the clip and every follower by one delta.
{
  const a = { ...newClip("a.mp4", 1000, 1000) }; // [1000,2000)
  const b = { ...newClip("b.mp4", 1000, 3000) }; // [3000,4000)
  const c = { ...newClip("c.mp4", 1000, 5000) }; // [5000,6000)
  const before = { ...newClip("z.mp4", 1000, 0) }; // earlier clip, unaffected
  const base = layer("L", [before, a, b, c]);
  // Move a from 1000 → 1500 (+500): followers shift +500, earlier clip untouched.
  const out = rippleMoveClip(base, a.id, 1500);
  assert.equal(out.clips.find((x) => x.id === before.id)!.timelineStartMs, 0, "earlier clip stays");
  assert.equal(out.clips.find((x) => x.id === a.id)!.timelineStartMs, 1500);
  assert.equal(out.clips.find((x) => x.id === b.id)!.timelineStartMs, 3500, "+500");
  assert.equal(out.clips.find((x) => x.id === c.id)!.timelineStartMs, 5500, "+500");
  // Relative gaps preserved: b-a = 2000, c-b = 2000 still.
  assert.equal(3500 - 1500, 2000);
  // Absolute recompute from the same base → no compounding.
  const twice = rippleMoveClip(base, a.id, 1500);
  assert.deepEqual(
    twice.clips.map((x) => x.timelineStartMs),
    out.clips.map((x) => x.timelineStartMs),
    "idempotent from base",
  );
  // No-op delta returns the same layer object (no undo entry).
  assert.equal(rippleMoveClip(base, a.id, 1000), base, "zero delta is identity");
  // Clamp at 0: moving the clip to a negative start clamps to 0.
  const clamped = rippleMoveClip(base, a.id, -500);
  assert.equal(clamped.clips.find((x) => x.id === a.id)!.timelineStartMs, 0, "clamped to 0");
}

// rateStretchClip: keep source window, change speed so the out span hits the
// pointer; right = slower (bigger span), left = faster (smaller span).
{
  // 1000ms source at speed 1 → [0,1000) at start 0.
  const c = { ...newClip("m.mp4", 1000, 0) };
  const base = layer("L", [c]);
  assert.equal(MIN_SPEED, 0.25);
  assert.equal(MAX_SPEED, 4);

  // Drag end out to 2000ms: twice as long → half speed.
  const slow = rateStretchClip(base, c.id, 2000).clips[0];
  assert.equal(slow.speed, 0.5, "grow span → slower");
  assert.equal(clipOutEndMs(slow), 2000, "out span reaches the pointer");
  assert.equal(slow.srcInMs, 0, "source window untouched");
  assert.equal(slow.srcOutMs, 1000, "source window untouched");

  // Drag end in to 500ms: half as long → double speed.
  const fast = rateStretchClip(base, c.id, 500).clips[0];
  assert.equal(fast.speed, 2, "shrink span → faster");
  assert.equal(clipOutEndMs(fast), 500);

  // Clamp: dragging past 4× the source (end < 25% of span) → capped at 4×.
  const capped = rateStretchClip(base, c.id, 100).clips[0];
  assert.equal(capped.speed, MAX_SPEED, "speed clamped to 4×");
  assert.equal(clipOutEndMs(capped), 250, "min output span at max speed");

  // Clamp the other way: a huge drag → slower than 0.25× is capped.
  const slowCap = rateStretchClip(base, c.id, 100_000).clips[0];
  assert.equal(slowCap.speed, MIN_SPEED, "speed clamped to 0.25×");
  assert.equal(clipOutEndMs(slowCap), 4000, "1000ms source at 0.25× → 4000ms out");

  // Respects the clip's start: a clip at 1000ms dragged to 2000ms → 1000ms span.
  const moved = { ...newClip("m.mp4", 1000, 1000) };
  const sl = layer("L", [moved]);
  assert.equal(rateStretchClip(sl, moved.id, 2000).clips[0].speed, 1, "span unchanged → 1×");

  // Idempotent from the same base; identity when the speed would not change.
  const again = rateStretchClip(base, c.id, 2000);
  assert.equal(again.clips[0].speed, 0.5, "reproduces from base");
  assert.equal(rateStretchClip(base, c.id, 1000), base, "no change → identity object");
  // Unknown clip / empty source span are no-ops.
  const zeroSrc = { ...newClip("z.mp4", 1, 0), srcInMs: 0, srcOutMs: 0 };
  const zbase = layer("Z", [zeroSrc]);
  assert.equal(rateStretchClip(zbase, zeroSrc.id, 3000), zbase, "zero source span → identity");
}

// adjacentPairAt: finds the butt-up pair whose shared cut is nearest a time.
{
  // a [0,1000) ends exactly where b [1000,2000) starts.
  const a = { ...newClip("a.mp4", 1000, 0) };
  const b = { ...newClip("b.mp4", 1000, 1000) };
  const c = { ...newClip("c.mp4", 1000, 5000) }; // isolated, no neighbours
  const L = layer("L", [a, b, c]);
  const near = adjacentPairAt(L, 1005, 8);
  assert.equal(near?.leftId, a.id, "left = earlier clip");
  assert.equal(near?.rightId, b.id, "right = later clip");
  assert.equal(near?.cutMs, 1000, "cut reported");
  assert.equal(adjacentPairAt(L, 1100, 8), null, "beyond tolerance → none");
  // Gap between b and c (c starts at 5000, b ends at 2000) ⇒ no cut there.
  assert.equal(adjacentPairAt(L, 2000, 8), null, "gap has no pair at b/c");
  // Text clips are ineligible as either side.
  const t = { ...a, id: "t", text: { text: "x", style: "", align: 5, x: 0, y: 0 } };
  const L2 = layer("L2", [t, b]);
  assert.equal(adjacentPairAt(L2, 1000, 8), null, "text left excluded");
}

// rollEdit: move the cut; left out & right in shift together; combined span fixed.
{
  const a = { ...newClip("a.mp4", 1000, 0) }; // [0,1000)
  // b starts 400ms into its media so there's room to roll the cut both ways.
  const b = { ...newClip("b.mp4", 1400, 1000), srcInMs: 400, srcOutMs: 1400 }; // [1000,2000)
  const base = layer("L", [a, b]);
  // Roll cut right to 1400: a grows to 1400, b starts 1400, b's srcIn +400.
  const out = rollEdit(base, a.id, b.id, 1400);
  const ra = out.clips.find((c) => c.id === a.id)!;
  const rb = out.clips.find((c) => c.id === b.id)!;
  assert.equal(clipOutEndMs(ra), 1400, "left out moved to 1400");
  assert.equal(rb.timelineStartMs, 1400, "right start moved to 1400");
  assert.equal(rb.srcInMs, 800, "right src in trimmed by +400");
  assert.equal(clipOutEndMs(rb), 2000, "right outer edge unchanged");

  // Roll cut left to 600: a shrinks to 600, b starts 600, b's srcIn back to 0.
  const back = rollEdit(base, a.id, b.id, 600);
  const ba = back.clips.find((c) => c.id === a.id)!;
  const bb = back.clips.find((c) => c.id === b.id)!;
  assert.equal(clipOutEndMs(ba), 600, "left shrunk");
  assert.equal(bb.timelineStartMs, 600, "right start back");
  assert.equal(bb.srcInMs, 0, "right src in rolled to 0");
  assert.equal(clipOutEndMs(bb), 2000, "right outer edge still unchanged");

  // Idempotent from base: same target reproduces (one undo step per drag).
  const again = rollEdit(base, a.id, b.id, 1400);
  assert.deepEqual(
    again.clips.map((c) => [c.srcInMs, c.srcOutMs, c.timelineStartMs]),
    out.clips.map((c) => [c.srcInMs, c.srcOutMs, c.timelineStartMs]),
    "absolute from base",
  );

  // Source-bound clamp: with b.srcIn=0 there's no earlier source, so rolling
  // left past the current cut is blocked (delta clamped to 0 → identity).
  const noRoom = { ...newClip("b2.mp4", 1000, 1000), srcInMs: 0, srcOutMs: 1000 }; // [1000,2000)
  const nb = layer("N", [a, noRoom]);
  assert.equal(rollEdit(nb, a.id, noRoom.id, 600), nb, "no srcIn room → identity");

  // Min-span clamp: can't shrink left below 100ms.
  const tight = rollEdit(base, a.id, b.id, 50, { minSpanMs: 100 });
  assert.ok(clipOutEndMs(tight.clips.find((c) => c.id === a.id)!) >= 100, "left clamped ≥ minSpan");

  // Not butt-up (gap) → no-op identity.
  const gapB = { ...b, timelineStartMs: 1200 };
  const gbase = layer("G", [a, gapB]);
  assert.equal(rollEdit(gbase, a.id, gapB.id, 1400), gbase, "gap is identity");

  // No-op when the cut doesn't actually move.
  assert.equal(rollEdit(base, a.id, b.id, 1000), base, "same cut → identity");
}

// F-16: the min-span floor is OUTPUT ms, not source ms — with speed ≠ 1 the
// roll must keep each clip's output span ≥ minSpan (not shrink to minSpan×speed
// or, worse, allow a tiny output span at high speed).
{
  // Left at 0.25×: src 0..800 (span 800) → output 3200ms at start 0. Right at
  // 1×: src 4000..5000 (span 1000) starting at 3200 — srcIn 4000 is ample so the
  // roll-left bound is the LEFT clip's floor, not the right's source headroom.
  const a = { ...newClip("a.mp4", 1, 0), srcInMs: 0, srcOutMs: 800, speed: 0.25 }; // out end 3200
  const b = { ...newClip("b.mp4", 1, 3200), srcInMs: 4000, srcOutMs: 5000, speed: 1 }; // out end 4200
  const L = layer("L", [a, b]);
  assert.equal(clipOutEndMs(a), 3200);
  // Roll hard left: left shrinks to its floor. Output floor must be minSpan
  // (100ms output), NOT minSpan×speed (25 source → 100 output would be right;
  // the old source-floor bug would let it stop early / mis-size the clip).
  const leftTight = rollEdit(L, a.id, b.id, -99000, { minSpanMs: 100 });
  const la = leftTight.clips.find((c) => c.id === a.id)!;
  const lb = leftTight.clips.find((c) => c.id === b.id)!;
  assert.equal(clipOutEndMs(la) - la.timelineStartMs, 100, "left shrinks to exactly minSpan OUTPUT ms");
  assert.equal(lb.timelineStartMs, clipOutEndMs(la), "butt-up seam exact on roll-left");

  // Right at 4×: src span 400 (100 output ms floor test) — roll right to the
  // right clip's floor; its OUTPUT span must reach minSpan, not stop at source.
  const a2 = { ...newClip("a.mp4", 1, 0), srcInMs: 0, srcOutMs: 1000, speed: 1 }; // out 0..1000
  const b2 = { ...newClip("b.mp4", 1, 1000), srcInMs: 0, srcOutMs: 1600, speed: 4 }; // span 1600/4=400 output
  const L2 = layer("L2", [a2, b2]);
  const rightTight = rollEdit(L2, a2.id, b2.id, 99000, { minSpanMs: 100 });
  const rb2 = rightTight.clips.find((c) => c.id === b2.id)!;
  assert.equal(clipOutEndMs(rb2) - rb2.timelineStartMs, 100, "right shrinks to exactly minSpan OUTPUT ms");
  assert.equal(rb2.timelineStartMs, clipOutEndMs(rightTight.clips.find((c) => c.id === a2.id)!), "seam exact on roll-right");
}

// F-17: rolling one cut in a 3-clip ring doesn't leave a sliver at the far seam.
{
  // Three butt-up clips at speed 1, 1s each: [0,1000) [1000,2000) [2000,3000).
  const a = { ...newClip("a.mp4", 1000, 0) };
  const b = { ...newClip("b.mp4", 1000, 1000) };
  const c = { ...newClip("c.mp4", 1000, 2000) };
  const L = layer("L", [a, b, c]);
  const out = rollEdit(L, a.id, b.id, 1300); // roll first cut +300
  const [ra, rb, rc] = ["a", "b", "c"].map((_, i) => out.clips[i]);
  void ra;
  assert.equal(clipOutEndMs(rb), 2000, "second cut (b→c) untouched");
  assert.equal(rc.timelineStartMs, 2000, "third clip start unchanged");
  assert.equal(rb.timelineStartMs, clipOutEndMs(out.clips.find((c) => c.id === a.id)!), "first seam exact");
}

// copyClipAttrs / applyClipAttrs: copy visual+audio attributes, keep timing/source.
{
  const src = {
    ...newClip("src.mp4", 2000, 1000),
    opacity: 0.8,
    fadeInMs: 200,
    fadeOutMs: 300,
    speed: 1.5,
    transitionIn: { kind: "crossfade" as const, durationMs: 250 },
    transitionOut: { kind: "dip" as const, durationMs: 150 },
  };
  const attrs = copyClipAttrs(src);
  assert.equal(attrs.opacity, 0.8);
  assert.equal(attrs.speed, 1.5);
  assert.deepEqual(attrs.transitionIn, { kind: "crossfade", durationMs: 250 });
  // Deep copy: mutating the snapshot must not touch the source clip.
  (attrs.transitionIn as { durationMs: number }).durationMs = 999;
  assert.equal(src.transitionIn!.durationMs, 250, "transition deep-copied");

  // Target clip on another layer, different timing/source — attributes copied,
  // start/src window untouched.
  const target = { ...newClip("t.mp4", 3000, 5000) }; // start 5000, src 0..3000
  const tLayer = layer("T", [target]);
  const out = applyClipAttrs([tLayer], new Set([target.id]), copyClipAttrs(src));
  const r = out[0].clips[0];
  assert.equal(r.timelineStartMs, 5000, "timing preserved");
  assert.equal(r.srcInMs, 0, "source preserved");
  assert.equal(r.srcOutMs, 3000, "source preserved");
  assert.equal(r.opacity, 0.8, "opacity copied");
  assert.equal(r.fadeInMs, 200, "fade in copied");
  assert.equal(r.fadeOutMs, 300, "fade out copied");
  assert.equal(r.speed, 1.5, "speed copied");
  assert.deepEqual(r.transitionIn, { kind: "crossfade", durationMs: 250 });
  assert.deepEqual(r.transitionOut, { kind: "dip", durationMs: 150 });

  // Multi-select across two layers.
  const a = { ...newClip("a.mp4", 1000, 0) };
  const b = { ...newClip("b.mp4", 1000, 2000) };
  const multi = applyClipAttrs(
    [layer("L1", [a]), layer("L2", [b])],
    new Set([a.id, b.id]),
    copyClipAttrs(src),
  );
  assert.equal(multi[0].clips[0].speed, 1.5, "layer1 target patched");
  assert.equal(multi[1].clips[0].speed, 1.5, "layer2 target patched");

  // Identity when nothing changes (already matches) — no undo entry.
  const unchangedLayers = [layer("Z", [target])];
  assert.equal(applyClipAttrs(unchangedLayers, new Set([target.id]), copyClipAttrs(target)), unchangedLayers, "no-op identity");

  // Locked layer is skipped.
  const locked = { ...layer("K", [{ ...newClip("k.mp4", 1000, 0) }]), locked: true };
  assert.equal(applyClipAttrs([locked], new Set([locked.clips[0].id]), copyClipAttrs(src))[0].clips[0].speed, 1, "locked untouched");
}

console.log("tracks.ergonomics: all checks passed");