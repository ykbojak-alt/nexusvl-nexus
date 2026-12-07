// W-075-P7: where an effect package actually runs (spec 04-effects.md).
//
// Three truths the UI must keep apart:
//   · audio package with a backend  → heard in the preview AND on export
//     (ALICE's W-075 track B, commit cfa5495: the preview decoder runs the
//     same audio_effect_chain as the export);
//   · visual package with a backend → export only (the preview does not draw
//     visual effects yet);
//   · no backend (the WGSL packages) → soon, the engine cannot draw it.
//
// The signal is already in the catalogue: `renders` (engine-set backend flag)
// and `kind`. No new catalogue field. Pure, no React, so it unit-tests alone.

/** Where a package runs today. */
export type RenderReality = "preview+export" | "export" | "soon";

/** The only fields this needs — a full CataloguePackage fits. */
export interface HonestyPackage {
  kind: string;
  /** True when the engine has an ffmpeg backend. Absent = legacy audio default. */
  renders?: boolean;
}

/** Whether the engine can draw the package at all (mirrors effects.data.ts). */
function hasBackend(pkg: HonestyPackage): boolean {
  return pkg.renders ?? pkg.kind === "audio";
}

/**
 * The honest reality for a package: audio with a backend is audible in the
 * preview too; a visual with a backend renders on export only; anything else
 * is "soon". Never claims a visual effect is visible in the preview.
 */
export function renderReality(pkg: HonestyPackage): RenderReality {
  if (!hasBackend(pkg)) return "soon";
  if (pkg.kind === "audio") return "preview+export";
  return "export";
}
