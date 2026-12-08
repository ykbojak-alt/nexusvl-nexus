// W-075 P4 — clip badges: what is hanging on a clip, visible on the timeline
// without opening a panel. Pure and self-contained (no imports) so node
// --experimental-strip-types can load it; the effect catalogue lookup is
// injected (the app passes effects.data's byId, the test a stub).

export type BadgeKind = "effect" | "keyframe";

/** Honest render reality of a badge — drives the icon colour + tooltip. */
export type BadgeState = "live" | "export" | "none";

export type ClipBadge = {
  kind: BadgeKind;
  /** Effect id; for the keyframe roll-up it is the constant "keyframes". */
  id: string;
  /** Display label (effect name, or "keyframes"). */
  label: string;
  /** live = preview+export; export = export only; none = not rendered. */
  state: BadgeState;
  /** Keyframe roll-up only: total keys counted across rendered params. */
  count?: number;
  /** Keyframe roll-up only: per-param breakdown (rendered params only). */
  breakdown?: { param: string; count: number }[];
};

/** Params the engine actually samples into the render (document.rs). */
const RENDERED_PARAMS = new Set(["opacity", "volume", "gainDb"]);

/** The subset of a catalogue package the badge cares about. */
export type BadgePackage = {
  id: string;
  name: string;
  kind: string;
  renders: boolean;
  /** True when the engine's WGSL runtime draws it in preview + export (0.7.2). */
  gpu?: boolean;
};

export type BadgeClip = {
  effects?: { id: string; enabled: boolean }[];
  keyframes?: { param: string; keys?: unknown[] }[];
};

/**
 * Build the badge list for a clip.
 *
 * Effects — one per applied, ENABLED package, state from the catalogue:
 *   - kind "audio" + renders   → live    (decoded through ffmpeg, heard in preview and on export)
 *   - renders (visual)         → export  (ffmpeg chain; drawn on export, not in preview)
 *   - gpu (WGSL visual)        → live    (0.7.2: drawn in preview AND on export; needs a GPU)
 *   - !renders && !gpu         → none    (data-only WGSL package the engine cannot draw)
 *   A package missing from the catalogue is treated as renders:false → none
 *   (honest: we can't promise what we can't find).
 *
 * Keyframes — a single roll-up badge counting keys across the params the
 * engine actually renders (opacity/volume/gainDb). Params it cannot keyframe
 * yet are excluded entirely from the count and the breakdown (honest: they
 * have no live keys). Omitted when the rendered count is 0.
 */
export function buildClipBadges(
  clip: BadgeClip,
  lookup: (id: string) => BadgePackage | undefined,
): ClipBadge[] {
  const out: ClipBadge[] = [];
  for (const fx of clip.effects ?? []) {
    if (!fx.enabled) continue;
    const pkg = lookup(fx.id);
    const state: BadgeState = !pkg
      ? "none"
      : !pkg.renders && !(pkg.gpu ?? false)
        ? "none"
        : pkg.kind === "audio"
          ? "live"
          : pkg.gpu
            ? "live"
            : "export";
    out.push({ kind: "effect", id: fx.id, label: pkg?.name ?? fx.id, state });
  }
  // Keyframe roll-up: count only rendered params' keys.
  const breakdown: { param: string; count: number }[] = [];
  let count = 0;
  for (const tr of clip.keyframes ?? []) {
    if (!RENDERED_PARAMS.has(tr.param)) continue;
    const n = tr.keys?.length ?? 0;
    if (n === 0) continue;
    breakdown.push({ param: tr.param, count: n });
    count += n;
  }
  if (count > 0) {
    out.push({ kind: "keyframe", id: "keyframes", label: "keyframes", state: "export", count, breakdown });
  }
  return out;
}
