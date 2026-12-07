// W-075-P3: renderable-package filter (spec 04-effects.md / 08-media-bin.md).
//
// The 166-package catalogue is too big to scan by eye, and only 37 packages
// actually render today (25 Concat audio + 12 nexus.* visuals). This module is
// the single source of truth for "does this package render", so the pane's
// "only rendered" toggle and the tests agree with the catalogue.
//
// It is deliberately self-contained (no imports) so a node
// --experimental-strip-types test can load it directly, and so the UI can feed
// it either the normalised CataloguePackage records or raw catalogue.json rows.

/** The only fields the filter needs — a superset fits both callers. */
export interface RenderablePackage {
  id: string;
  kind: string;
  /** True when the engine has a backend. Absent = legacy default (audio). */
  renders?: boolean;
}

/**
 * Whether the engine can actually draw this package. Mirrors the normaliser in
 * effects.data.ts: a missing flag means an audio package (the legacy default),
 * everything else renders only when the catalogue explicitly says so.
 */
export function rendersOf(p: { kind: string; renders?: boolean }): boolean {
  return p.renders ?? p.kind === "audio";
}

/** Keep only packages that render — the "only rendered" toggle. */
export function onlyRendered<T extends RenderablePackage>(pkgs: T[]): T[] {
  return pkgs.filter((p) => rendersOf(p));
}

/** Apply the toggle: pass everything through, or only the renderable ones. */
export function filterRenderable<T extends RenderablePackage>(
  pkgs: T[],
  renderedOnly: boolean,
): T[] {
  return renderedOnly ? onlyRendered(pkgs) : pkgs;
}

/** How many of these packages the engine can draw. */
export function countRendering(pkgs: RenderablePackage[]): number {
  let n = 0;
  for (const p of pkgs) if (rendersOf(p)) n += 1;
  return n;
}
