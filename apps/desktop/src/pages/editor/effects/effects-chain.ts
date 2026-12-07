// W-075-P5: effect-chain operations (spec 04-effects.md). Pure, no React, so
// they unit-test without a renderer.
//
// The engine builds a clip's effect chain in the order of `clip.effects` (the
// array index becomes the chain `index`), so reordering the array *is* changing
// the render order — hence moveUp/moveDown here. `copyChain` deep-copies the
// array (params get a fresh object) so the copy never aliases the source, and
// `clearChain` returns undefined because the engine distinguishes "no effects"
// (absent) from "an empty list".

import type { ClipEffect } from "../tracks";

/** Which kind of clip a chain can land on, mirroring the P10 kind-aware rule. */
export type ChainTarget = "audio" | "visual";

/** Audio packages go to audio clips; everything else (filter/effect/transition) to visuals. */
export function kindTarget(kind: string): ChainTarget {
  return kind === "audio" ? "audio" : "visual";
}

/**
 * Whether a chain (given its package kinds, in order) is compatible with a
 * target clip: every package must belong to the target's family. An empty
 * chain is compatible with anything (nothing to move).
 */
export function canTake(kinds: string[], target: ChainTarget): boolean {
  return kinds.every((k) => kindTarget(k) === target);
}

/** Move the entry at `index` one step toward the front; no-op at the top. */
export function moveUp(chain: ClipEffect[], index: number): ClipEffect[] {
  if (index <= 0 || index >= chain.length) return chain;
  const next = chain.slice();
  [next[index - 1], next[index]] = [next[index], next[index - 1]];
  return next;
}

/** Move the entry at `index` one step toward the back; no-op at the bottom. */
export function moveDown(chain: ClipEffect[], index: number): ClipEffect[] {
  if (index >= chain.length - 1 || index < 0) return chain;
  const next = chain.slice();
  [next[index + 1], next[index]] = [next[index], next[index + 1]];
  return next;
}

/**
 * A deep copy of the chain: a new array whose entries are new objects and whose
 * `params` are fresh objects, so editing the copy never touches the source.
 */
export function copyChain(chain: ClipEffect[]): ClipEffect[] {
  return chain.map((e) => ({ id: e.id, params: { ...e.params }, enabled: e.enabled }));
}

/** Clearing a chain yields undefined — the engine treats absent ≠ empty list. */
export function clearChain(): undefined {
  return undefined;
}
