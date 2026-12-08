// W-073-P4: Concat effect catalogue (spec 04-effects.md / 08-media-bin.md).
//
// The 154 built-in packages live in Concat v0.2.13 as `effect.toml` manifests;
// ALICE exported them verbatim to `assets/effects/catalogue.json` (id, kind,
// category, params...). This module reads that file, normalises the param
// records into typed controls (the export carries only min/max/step/unit — no
// `type` field), and groups/searches packages for the pane.
//
// Rendering reality (ALICE, W-074): the 25 `kind:"audio"` packages of
// Concat carry an ffmpeg backend, and so do our own 11 `nexus.*` visual
// packages (W-074-P4-B) — they are the first visual packages that really
// render. As of 0.7.2 the 6 built-in WGSL shaders (adjust, vignette, flicker,
// posterize, remove-black, white-balance) draw via the engine's WGSL runtime in
// BOTH the preview and on export (CODEX d5bc82a: export bake path, preview↔
// export parity ±3), GPU-dependent. We carry two flags: `renders` (ffmpeg
// export backend) and `gpu` (WGSL runtime, preview+export, needs an adapter),
// so the UI can badge each package honestly instead of promising a result the
// engine cannot deliver. Both flags come from the catalogue record, so a
// package that gains a backend needs no code change here.

import raw from "@/assets/effects/catalogue.json";

export type EffectKind = "filter" | "effect" | "audio" | "transition" | "generator";

export type ParamControl = "slider" | "stepper" | "toggle" | "dropdown";

export interface CatalogueParam {
  key: string;
  label: string;
  group: string | null;
  min: number | null;
  max: number | null;
  default: number;
  step: number | null;
  unit: string | null;
  control: ParamControl;
  /** True for "on/off" knobs (0..1 with step 1 and a 0 default). */
  values?: { value: number; label: string }[];
}

export interface CataloguePackage {
  id: string;
  name: string;
  kind: EffectKind;
  category: string;
  order: number;
  /** Param key this package treats as its overall intensity, or null. */
  intensity: string | null;
  version: number;
  description: string;
  nParams: number;
  params: CatalogueParam[];
  /**
   * Has an ffmpeg backend that runs today: the audio packages of Concat
   * and our own `nexus.*` visual packages. Everything else is a WGSL
   * shader the engine cannot draw yet.
   */
  renders: boolean;
  /**
   * The engine draws this package via its WGSL runtime in BOTH the live
   * preview and on export (0.7.2: the 6 built-in WGSL shaders, whose export
   * bake path landed with CODEX d5bc82a). GPU-dependent: with no GPU adapter
   * both paths degrade honestly to a warning + skip, not a silent fake. A
   * `gpu:true` package draws wherever a GPU is present.
   */
  gpu: boolean;
}

interface RawParam {
  key: string;
  label?: string;
  group?: string | null;
  min?: number | null;
  max?: number | null;
  default?: number | null;
  step?: number | null;
  unit?: string | null;
  values?: number[];
  labels?: string[];
}

interface RawPackage {
  id: string;
  name: string;
  kind: EffectKind;
  category: string;
  order?: number | null;
  intensity?: string | null;
  version?: number | null;
  description?: string | null;
  n_params?: number | null;
  params?: RawParam[];
  /**
   * True when the engine has an ffmpeg chain for the package. Absent =
   * the legacy default (an audio package renders).
   */
  renders?: boolean;
  /**
   * True when the engine's WGSL runtime draws the package in the preview AND
   * on export (0.7.2). Absent = not GPU-drawn. Only the 6 built-in WGSL
   * shaders carry this today; GPU-dependent at runtime.
   */
  gpu?: boolean;
}

/** A 0..1 integer knob reads as a switch (Invert, Direction, Order). */
function isToggle(p: RawParam): boolean {
  return (
    p.min === 0 &&
    p.max === 1 &&
    (p.step == null || p.step === 1) &&
    (p.default == null || p.default === 0 || p.default === 1)
  );
}

function controlOf(p: RawParam): ParamControl {
  if (p.values && p.labels && p.values.length > 0) return "dropdown";
  if (isToggle(p)) return "toggle";
  if (p.step != null && p.step >= 1 && p.min != null && p.max != null && p.max - p.min <= 64) {
    return "stepper";
  }
  return "slider";
}

function normParam(p: RawParam): CatalogueParam {
  const control = controlOf(p);
  const out: CatalogueParam = {
    key: p.key,
    label: p.label || p.key,
    group: p.group ?? null,
    min: p.min ?? null,
    max: p.max ?? null,
    default: p.default ?? 0,
    step: p.step ?? null,
    unit: p.unit ?? null,
    control,
  };
  if (control === "dropdown" && p.values && p.labels) {
    out.values = p.values.map((v, i) => ({ value: v, label: p.labels![i] ?? String(v) }));
  }
  return out;
}

/** Values a fresh application starts at: every param at its default. */
export function defaultParams(pkg: CataloguePackage): Record<string, number> {
  const out: Record<string, number> = {};
  for (const p of pkg.params) out[p.key] = p.default;
  return out;
}

const packages: CataloguePackage[] = (raw as RawPackage[]).map((r) => ({
  id: r.id,
  name: r.name,
  kind: r.kind,
  category: r.category,
  order: r.order ?? 0,
  intensity: r.intensity ?? null,
  version: r.version ?? 1,
  description: r.description ?? "",
  nParams: r.n_params ?? (r.params?.length ?? 0),
  params: (r.params ?? []).map(normParam),
  renders: r.renders ?? (r.kind === "audio"),
  gpu: r.gpu ?? false,
}));

export const CATALOGUE = packages;

export interface KindTab {
  kind: EffectKind;
  /** Page label — reuses the shell's page keys where they exist. */
  labelKey: "Filters" | "Effects" | "Transitions" | "Audio";
}

/** The four kinds the catalogue carries, in the spec's order (04-effects.md). */
export const KIND_TABS: KindTab[] = [
  { kind: "filter", labelKey: "Filters" },
  { kind: "effect", labelKey: "Effects" },
  { kind: "transition", labelKey: "Transitions" },
  { kind: "audio", labelKey: "Audio" },
];

export function byId(id: string): CataloguePackage | undefined {
  return packages.find((p) => p.id === id);
}

/**
 * Packages of `kind` that match `query` (case-insensitive on name and id),
 * grouped by category in catalogue order, each category's packages sorted by
 * `order` then name.
 */
export function groupedByCategory(
  kind: EffectKind,
  query: string,
): { category: string; items: CataloguePackage[] }[] {
  const q = query.trim().toLowerCase();
  const match = packages.filter(
    (p) =>
      p.kind === kind &&
      (q === "" || p.name.toLowerCase().includes(q) || p.id.toLowerCase().includes(q)),
  );
  const groups = new Map<string, CataloguePackage[]>();
  for (const p of match) {
    const arr = groups.get(p.category) ?? [];
    arr.push(p);
    groups.set(p.category, arr);
  }
  return [...groups.entries()]
    .sort((a, b) => a[0].localeCompare(b[0]))
    .map(([category, items]) => ({
      category,
      items: items.sort((a, b) => a.order - b.order || a.name.localeCompare(b.name)),
    }));
}

export function countOf(kind: EffectKind): number {
  return packages.filter((p) => p.kind === kind).length;
}
