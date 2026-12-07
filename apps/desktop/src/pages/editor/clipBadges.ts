// W-075 P4 — clip badges: what is hanging on a clip, visible on the timeline
// without opening a panel. Pure and self-contained (no imports) so node
// --experimental-strip-types can load it; the effect catalogue lookup is
// injected (the app passes effects.data's byId, the test a stub).

export type BadgeKind = "effect" | "keyframe";

/** Honest render reality of a badge — drives the icon colour + tooltip. */
export type BadgeState = "live" | "export" | "none";

export type ClipBadge = {
  kind: BadgeKind;
  /** Effect id or keyframe param (stable key for React + data-attr). */
  id: string;
  /** Display label (effect name, or the param). */
  label: string;
  /** live = preview+export; export = export only; none = not rendered. */
  state: BadgeState;
};

/** Params the engine actually samples into the render (document.rs). */
const RENDERED_PARAMS = new Set(["opacity", "volume", "gainDb"]);

/** The subset of a catalogue package the badge cares about. */
export type BadgePackage = { id: string; name: string; kind: string; renders: boolean };

export type BadgeClip = {
  effects?: { id: string; enabled: boolean }[];
  keyframes?: { param: string; keys?: unknown[] }[];
};

/**
 * Build the badge list for a clip.
 *
 * Effects — one per applied, ENABLED package, state from the catalogue:
 *   - kind "audio" + renders  → live   (decoded through ffmpeg, heard in preview and on export)
 *   - renders (visual)        → export (ffmpeg chain; drawn on export, not in preview)
 *   - !renders                → none   (shader/filterless package the engine cannot draw)
 *   A package missing from the catalogue is treated as renders:false → none
 *   (honest: we can't promise what we can't find).
 *
 * Keyframes — one per param track that actually has keys:
 *   - opacity/volume/gainDb   → export (engine samples them)
 *   - any other param         → none   (kept in the doc, not rendered yet)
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
      : !pkg.renders
        ? "none"
        : pkg.kind === "audio"
          ? "live"
          : "export";
    out.push({ kind: "effect", id: fx.id, label: pkg?.name ?? fx.id, state });
  }
  for (const tr of clip.keyframes ?? []) {
    if (!tr.keys || tr.keys.length === 0) continue;
    const state: BadgeState = RENDERED_PARAMS.has(tr.param) ? "export" : "none";
    out.push({ kind: "keyframe", id: tr.param, label: tr.param, state });
  }
  return out;
}
