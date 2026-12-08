// W-075-P3 / 0.7.2: renderable-package filter (spec 04-effects.md / 08-media-bin.md).
//
// The 166-package catalogue is too big to scan by eye, and only a subset
// produces a visible result: the 25 Concat audio + 12 nexus.* ffmpeg visuals
// render today, and (0.7.2) 6 built-in WGSL shaders now draw via the engine's
// WGSL runtime in both the preview and on export (CODEX d5bc82a). This module
// is the single source of truth for "does this package draw anywhere", so the
// pane's "only rendered" toggle and the tests agree with the catalogue.
//
// It is deliberately self-contained (no imports) so a node
// --experimental-strip-types test can load it directly, and so the UI can feed
// it either the normalised CataloguePackage records or raw catalogue.json rows.

/** The only fields the filter needs — a superset fits both callers. */
export interface RenderablePackage {
  id: string;
  kind: string;
  /** True when the engine has an ffmpeg export backend. */
  renders?: boolean;
  /** True when the engine's WGSL runtime draws it (preview+export, GPU-dependent). */
  gpu?: boolean;
}

/** Whether the engine has an export (ffmpeg) backend. */
export function hasExportBackend(p: { kind: string; renders?: boolean }): boolean {
  return p.renders ?? p.kind === "audio";
}

/**
 * Whether the engine draws this package today — via an ffmpeg export backend
 * (audio + nexus.* visuals) or the WGSL runtime (the 6 built-in WGSL shaders,
 * which render in the preview AND on export, GPU-dependent). Either way it
 * produces a visible result, so the "only rendered" toggle keeps it.
 */
export function rendersOf(p: { kind: string; renders?: boolean; gpu?: boolean }): boolean {
  return hasExportBackend(p) || (p.gpu ?? false);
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
