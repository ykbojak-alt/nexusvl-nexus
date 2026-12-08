// W-075-P7 / 0.7.2: where an effect package actually runs (spec 04-effects.md).
//
// Three truths the UI must keep apart:
//   · audio package with a backend  → heard in the preview AND on export
//     (ALICE's W-075 track B, commit cfa5495: the preview decoder runs the
//     same audio_effect_chain as the export);
//   · a visual the engine draws     → in the preview AND on export. Two kinds
//     of backend reach this: an ffmpeg chain (nexus.* visuals) and — 0.7.2 —
//     the WGSL runtime, which now renders both in the preview and on export
//     (CODEX d5bc82a export bake, preview↔export parity ±3). The WGSL path is
//     GPU-dependent: with no adapter both preview and export fall back to a
//     warning + skip (honest), so it "renders" only where a GPU is present;
//   · no backend at all (the data-only WGSL packages) → soon, not drawn
//     anywhere.
//
// The signal is in the catalogue: `renders` (ffmpeg export backend), `gpu`
// (WGSL runtime, preview+export, GPU-dependent) and `kind`. Pure, no React, so
// it unit-tests alone.

/** Where a package runs today. */
export type RenderReality = "preview+export" | "export" | "soon";

/** The only fields this needs — a full CataloguePackage fits. */
export interface HonestyPackage {
  kind: string;
  /** True when the engine has an ffmpeg export backend. Absent = legacy audio default. */
  renders?: boolean;
  /** True when the engine's WGSL runtime draws it (preview+export, GPU-dependent). */
  gpu?: boolean;
}

/** Whether the engine has an ffmpeg export backend. */
function hasBackend(pkg: HonestyPackage): boolean {
  return pkg.renders ?? pkg.kind === "audio";
}

/**
 * The honest reality for a package:
 *   · audio with a backend → preview+export (heard both places);
 *   · a visual with an ffmpeg backend → export only (the preview does not draw
 *     ffmpeg visual chains);
 *   · a WGSL visual the engine draws (`gpu`) → preview+export (0.7.2; needs a
 *     GPU adapter at runtime, else honest warning + skip on both paths);
 *   · anything else → soon.
 * It never claims a preview or export the engine cannot deliver.
 */
export function renderReality(pkg: HonestyPackage): RenderReality {
  const backend = hasBackend(pkg);
  if (pkg.kind === "audio") return backend ? "preview+export" : "soon";
  // The WGSL runtime draws in both the preview and on export (0.7.2); it is
  // GPU-dependent but, when a GPU is present, both paths render it — so it is
  // preview+export, not preview-only.
  if (pkg.gpu) return "preview+export";
  return backend ? "export" : "soon";
}
