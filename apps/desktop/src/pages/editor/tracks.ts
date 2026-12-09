// W-070 multi-track montage: frontend model for the engine's RenderDocument
// schema v2 `tracks.layers[] → clips[]` (crates/nexusvl-editor-engine/src/document.rs,
// commit 5120121). Data order = render order bottom → top: the LAST enabled
// visible layer wins overlaps (owner rule "upper track has priority"). The UI
// shows the list top→bottom, i.e. reversed against the data — keep the mapping
// in one place (see `uiOrder`).
//
// No backend save command exists yet (E-phase); callers hold this in React
// state and persist later. All helpers are pure and immutable-friendly.

/**
 * Known lane kinds (W-073-P2a untyped lanes): the wire `kind` is a FREE-FORM
 * string — Concat lanes carry no kind; these four keep their render
 * semantics. Unknown/custom values are preserved verbatim and resolve to
 * `"video"` (general media lane) via `renderLaneKind`, matching the engine's
 * `LaneKind::render_kind`.
 */
export type LayerKind = "video" | "image" | "audio" | "text";

/** Lane row-height hint (W-073-P2a): UI-only, render-irrelevant. */
export type LaneSize = "auto" | "small" | "medium" | "large";

/** Render dispatch kind for a free-form lane `kind` (engine `LaneKind::render_kind`). */
export function renderLaneKind(kind: string): LayerKind {
  return kind === "image" || kind === "audio" || kind === "text" ? kind : "video";
}

export type ClipSource = { kind: "project"; file: string };

/**
 * Pixel-space rect on canvas (transform) or inside the source frame (crop).
 * Mirrors engine `Transform`/`CropRect` (document.rs, serde camelCase).
 */
export type ClipRect = { x: number; y: number; w: number; h: number };

// Text-clip payload + style types are defined here (self-contained so the model
// stays runnable under plain `node` for unit tests). They mirror the public
// contract in `@/lib/types` (engine document.rs TextClip / captions CaptionStyle,
// serde camelCase). Keep the two in sync.
export type TextAlign = 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 | 9;

export type TextClip = {
  text: string;
  style: string | null;
  align: TextAlign | null;
  x: number | null;
  y: number | null;
};

export type CaptionStyle = {
  fontFamily: string | null;
  fontSizePx: number;
  color: string;
  outlineColor: string;
  outlinePx: number;
  shadowPx: number;
  bottomMarginPct: number;
  maxWidthPct: number;
  bold: boolean;
  italic: boolean;
};

export const DEFAULT_CAPTION_STYLE: CaptionStyle = {
  fontFamily: null,
  fontSizePx: 42,
  color: "#FFFFFF",
  outlineColor: "#000000",
  outlinePx: 2,
  shadowPx: 1,
  bottomMarginPct: 8,
  maxWidthPct: 90,
  bold: false,
  italic: false,
};

/**
 * Transition kind at a clip seam (E5, additive v2 schema field). Matches the
 * engine's TransitionKind catalog (serde snake_case, commit ce6c19f):
 * - `crossfade`/`dissolve`: alpha ramp (axis-aligned crossfade; dissolve is a
 *   film-term alias of crossfade today);
 * - `dip`: fade through the layers below;
 * - `slide_*`: content slides in from / out to an edge;
 * - `wipe`: rectangular reveal sweep;
 * - `zoom_in`/`zoom_out`: scale + fade.
 */
export type TransitionKind =
  | "crossfade"
  | "dip"
  | "dissolve"
  | "slide_left"
  | "slide_right"
  | "slide_up"
  | "slide_down"
  | "wipe"
  | "zoom_in"
  | "zoom_out";

/** All transition kinds with their i18n label (order = dropdown order). */
export const TRANSITION_KINDS: { value: TransitionKind; label: string }[] = [
  { value: "crossfade", label: "Crossfade" },
  { value: "dissolve", label: "Dissolve" },
  { value: "dip", label: "Dip" },
  { value: "slide_left", label: "Slide left" },
  { value: "slide_right", label: "Slide right" },
  { value: "slide_up", label: "Slide up" },
  { value: "slide_down", label: "Slide down" },
  { value: "wipe", label: "Wipe" },
  { value: "zoom_in", label: "Zoom in" },
  { value: "zoom_out", label: "Zoom out" },
];

/** One edge transition: kind + duration in output-timeline ms (`<=0` ignored). */
export type ClipTransition = { kind: TransitionKind; durationMs: number };

/** One timed item on a media lane; timing is absolute on the output timeline. */
export type TrackClip = {
  id: string;
  source: ClipSource;
  srcInMs: number;
  srcOutMs: number;
  timelineStartMs: number;
  speed: number;
  transform: ClipRect | null;
  crop: ClipRect | null;
  volume: number | null;
  gainDb: number | null;
  muted: boolean;
  fadeInMs: number;
  fadeOutMs: number;
  /** Transition at the clip's start edge; null = hard cut (schema additive). */
  transitionIn: ClipTransition | null;
  /** Transition at the clip's end edge; null = hard cut (schema additive). */
  transitionOut: ClipTransition | null;
  /**
   * Inline text payload — required on `kind:"text"` layers, null elsewhere.
   * On text clips `source.file` is empty and timing = on-screen span.
   */
  text: TextClip | null;
  /** Per-clip opacity 0..1; multiplies layer.opacity at resolve (null = inherit). */
  opacity: number | null;
  /** Mirror the picture horizontally (engine `flipH` → ffmpeg hflip). */
  flipH?: boolean;
  /** Mirror the picture vertically (engine `flipV` → ffmpeg vflip). */
  flipV?: boolean;
  /** Per-clip blend override (engine `blend`); absent = lane `blend` wins. */
  blend?: BlendMode;
  /** Keyframe tracks on the clip's content axis (engine `keyframes`). */
  keyframes?: ClipKeyframeTrack[];
  /** Clip linkage group (Concat): clips sharing a `link` value select and
   *  operate together — set by detach-audio (group = source clip id). */
  link?: string;
  /** Applied effect packages on this clip (engine effects; P4 catalogue). */
  effects?: ClipEffect[];
};

/** One applied effect package: catalogue id + numeric params + on/off (P4). */
export type ClipEffect = { id: string; params: Record<string, number>; enabled: boolean };

/** Blend modes — engine `BlendMode` / Concat `picture.blend` (string-tolerant for forward-compat). */
export type BlendMode =
  | "normal"
  | "multiply"
  | "screen"
  | "add"
  | "lighten"
  | "darken"
  | "unknown"
  | (string & {});

/** Easing between two keys — engine `Easing` wire shape (internally tagged). */
export type ClipEasing =
  | { type: "linear" }
  | { type: "bezier"; x1: number; y1: number; x2: number; y2: number }
  | { type: "unknown"; raw: string };

/** One key on a clip's content axis (`at` = source-media ticks). */
export type ClipKey = {
  at: number;
  value: number;
  easing?: ClipEasing;
};

/** Per-param keyframe track (engine `KeyframeTrack`). */
export type ClipKeyframeTrack = {
  param: string;
  keys?: ClipKey[];
};

/** A z-ordered media lane. `kind` is a free-form label (untyped lanes). */
export type TrackLayer = {
  id: string;
  kind: string;
  name: string;
  enabled: boolean;
  locked: boolean;
  /** Lane-level audio mute: silences every clip's audio on this lane. */
  muted: boolean;
  /** Row-height hint (UI-only). */
  size: LaneSize;
  opacity: number;
  blend: string;
  clips: TrackClip[];
};

export const LAYER_KINDS: { value: LayerKind; label: string }[] = [
  { value: "video", label: "Video" },
  { value: "image", label: "Image" },
  { value: "audio", label: "Audio" },
  { value: "text", label: "Text" },
];

let seq = 0;
/** Stable-enough local id (no crypto needed; the engine only needs uniqueness). */
function newId(prefix: string): string {
  seq += 1;
  return `${prefix}_${Date.now().toString(36)}_${seq}`;
}

export function newLayer(kind: string, name: string): TrackLayer {
  return {
    id: newId("trk"),
    kind,
    name,
    enabled: true,
    locked: false,
    muted: false,
    size: "auto",
    opacity: 1,
    blend: "normal",
    clips: [],
  };
}

/** Output-timeline length of a clip (speed-adjusted), matching TrackClip::out_end_ms. */
export function clipOutEndMs(c: TrackClip): number {
  const span = Math.max(0, c.srcOutMs - c.srcInMs);
  return c.timelineStartMs + Math.floor(span / Math.max(c.speed, Number.EPSILON));
}

/**
 * Visible end of a clip including a transition-out tail (matches ClipPlan::vis_end_ms
 * on the engine side): every kind EXCEPT `dip` keeps the clip visible `durationMs`
 * past its nominal end (crossfade/slide/wipe/zoom share the extended tail); `dip`
 * fades inside the span. Tail clamped to the clip span.
 */
export function clipVisEndMs(c: TrackClip): number {
  const outEnd = clipOutEndMs(c);
  const t = c.transitionOut;
  if (!t || t.kind === "dip" || t.durationMs <= 0) return outEnd;
  return outEnd + Math.min(t.durationMs, Math.max(0, outEnd - c.timelineStartMs));
}

/** An empty clip on a lane, spanning the given source range at timelineStart. */
export function newClip(file: string, srcOutMs: number, timelineStartMs = 0): TrackClip {
  return {
    id: newId("clip"),
    source: { kind: "project", file },
    srcInMs: 0,
    srcOutMs: Math.max(1, Math.round(srcOutMs)),
    timelineStartMs,
    speed: 1,
    transform: null,
    crop: null,
    volume: null,
    gainDb: null,
    muted: false,
    fadeInMs: 0,
    fadeOutMs: 0,
    transitionIn: null,
    transitionOut: null,
    text: null,
    opacity: null,
  };
}

/**
 * A text clip on a `kind:"text"` layer: empty source file (unused), spans
 * `[0, durationMs)` of the source = on-screen from `timelineStartMs`, speed 1,
 * and an inline `text` payload (align defaults to 5 = middle-center).
 */
export function newTextClip(text: string, durationMs: number, timelineStartMs = 0): TrackClip {
  return {
    id: newId("clip"),
    source: { kind: "project", file: "" },
    srcInMs: 0,
    srcOutMs: Math.max(1, Math.round(durationMs)),
    timelineStartMs: Math.max(0, Math.round(timelineStartMs)),
    speed: 1,
    transform: null,
    crop: null,
    volume: null,
    gainDb: null,
    muted: false,
    fadeInMs: 0,
    fadeOutMs: 0,
    transitionIn: null,
    transitionOut: null,
    text: { text, style: null, align: 5, x: null, y: null },
    opacity: null,
  };
}

// ---- list operations (pure, always return a new array) ----

/** Append a clip to one layer (by id); other layers untouched. */
export function appendClip(layers: TrackLayer[], layerId: string, clip: TrackClip): TrackLayer[] {
  return layers.map((l) => (l.id === layerId ? { ...l, clips: [...l.clips, clip] } : l));
}

export function addLayer(layers: TrackLayer[], kind: string, name: string): TrackLayer[] {
  // Append = new layer on top (highest priority), matching "create new track" intent.
  return [...layers, newLayer(kind, name)];
}

export function removeLayer(layers: TrackLayer[], id: string): TrackLayer[] {
  return layers.filter((l) => l.id !== id);
}

/**
 * Move a layer within the canonical bottom→top array.
 * `dir = "up"` raises render priority (later in array); `"down"` lowers it.
 */
export function moveLayer(layers: TrackLayer[], id: string, dir: "up" | "down"): TrackLayer[] {
  const i = layers.findIndex((l) => l.id === id);
  if (i < 0) return layers;
  const j = dir === "up" ? i + 1 : i - 1;
  if (j < 0 || j >= layers.length) return layers;
  const next = layers.slice();
  [next[i], next[j]] = [next[j], next[i]];
  return next;
}

export function updateLayer(layers: TrackLayer[], id: string, patch: Partial<TrackLayer>): TrackLayer[] {
  return layers.map((l) => (l.id === id ? { ...l, ...patch } : l));
}

/**
 * Move a layer to an absolute index in the canonical bottom→top array (drag
 * reorder). Index is clamped; the moved layer keeps its id. Returns the same
 * array when the layer is absent or already at that index.
 */
export function reorderLayer(layers: TrackLayer[], id: string, toIndex: number): TrackLayer[] {
  const from = layers.findIndex((l) => l.id === id);
  if (from < 0) return layers;
  const to = Math.min(layers.length - 1, Math.max(0, toIndex));
  if (to === from) return layers;
  const next = layers.slice();
  const [moved] = next.splice(from, 1);
  next.splice(to, 0, moved);
  return next;
}

export function toggleLayerEnabled(layers: TrackLayer[], id: string): TrackLayer[] {
  return layers.map((l) => (l.id === id ? { ...l, enabled: !l.enabled } : l));
}

export function toggleLayerLocked(layers: TrackLayer[], id: string): TrackLayer[] {
  return layers.map((l) => (l.id === id ? { ...l, locked: !l.locked } : l));
}

/** UI order: top of the panel = last array element (highest render priority). */
export function uiOrder(layers: TrackLayer[]): TrackLayer[] {
  return layers.slice().reverse();
}

/**
 * Coerce layers loaded from JSON to the full `TrackLayer` shape: the engine
 * omits `transition_in/out` (and other optional fields) when absent, so older
 * clips arrive with `undefined`. Fill them with `null` so identity checks in
 * `setTransition`/diffs behave. Returns new objects only when something changed.
 */
export function normalizeLayers(raw: TrackLayer[]): TrackLayer[] {
  return raw.map((l) => ({
    ...l,
    // W-073-P2a: docs predating untyped lanes lack muted/size — fill
    // defaults; `kind` stays whatever string the doc carries.
    muted: l.muted ?? false,
    size: l.size ?? "auto",
    clips: l.clips.map((c) => ({
      ...c,
      volume: c.volume ?? null,
      gainDb: c.gainDb ?? null,
      fadeInMs: c.fadeInMs ?? 0,
      fadeOutMs: c.fadeOutMs ?? 0,
      transitionIn: c.transitionIn ?? null,
      transitionOut: c.transitionOut ?? null,
      text: c.text ?? null,
      opacity: c.opacity ?? null,
    })),
  }));
}

/** Move a clip's whole time span (drag body); keeps duration, clamps start ≥ 0. */
export function moveClip(layer: TrackLayer, clipId: string, timelineStartMs: number): TrackLayer {
  return {
    ...layer,
    clips: layer.clips.map((c) =>
      c.id === clipId ? { ...c, timelineStartMs: Math.max(0, Math.round(timelineStartMs)) } : c,
    ),
  };
}

/**
 * Trim one edge of a clip (drag handle).
 * `edge = "start"` moves `timelineStartMs` and `srcInMs` together so the visible
 * media stays put — but only within the source's own bounds; `"end"` changes
 * `srcOutMs` (hence the clip's output length).
 */
export function trimClip(
  layer: TrackLayer,
  clipId: string,
  edge: "start" | "end",
  valueMs: number,
  opts: { durationMs: number },
): TrackLayer {
  return {
    ...layer,
    clips: layer.clips.map((c) => {
      if (c.id !== clipId) return c;
      if (edge === "start") {
        // Don't let the start cross the clip's current end or the output duration.
        const maxStart = Math.min(clipOutEndMs(c) - 1, Math.max(0, opts.durationMs));
        const start = clamp(Math.round(valueMs), 0, Math.max(0, maxStart));
        const deltaOut = start - c.timelineStartMs;
        return {
          ...c,
          timelineStartMs: start,
          srcInMs: Math.max(0, c.srcInMs + deltaOut),
        };
      }
      const srcSpan = Math.max(1, Math.round(valueMs - c.timelineStartMs));
      return { ...c, srcOutMs: c.srcInMs + srcSpan };
    }),
  };
}

export function removeClip(layer: TrackLayer, clipId: string): TrackLayer {
  return { ...layer, clips: layer.clips.filter((c) => c.id !== clipId) };
}

/**
 * Remove several clips by id in one pass (multi-select delete). One layer
 * object per changed layer; untouched layers keep identity. Ripple variants
 * stay single-clip by design — a marquee delete leaves the gaps.
 */
export function removeClips(layers: TrackLayer[], clipIds: Set<string>): TrackLayer[] {
  return layers.map((l) => {
    if (!l.locked && l.clips.some((c) => clipIds.has(c.id))) {
      return { ...l, clips: l.clips.filter((c) => !clipIds.has(c.id)) };
    }
    return l;
  });
}

/**
 * Every clip id whose rectangle intersects the given time range — the marquee
 * selection in time space. `[fromMs, toMs]` normalised internally; a per-layer
 * spatial filter is the DOM rect's job (TracksPanel), this covers the time axis
 * shared by all lanes.
 */
export function clipsInRange(layers: TrackLayer[], fromMs: number, toMs: number): Set<string> {
  const lo = Math.min(fromMs, toMs);
  const hi = Math.max(fromMs, toMs);
  const hit = new Set<string>();
  for (const l of layers) {
    if (l.locked) continue;
    for (const c of l.clips) {
      const s = c.timelineStartMs;
      const e = clipVisEndMs(c);
      if (e >= lo && s <= hi) hit.add(c.id);
    }
  }
  return hit;
}

/**
 * Duplicate a clip on the same layer, offset later by `offsetMs` (default = its
 * own output length, i.e. butt-up against the original). The copy gets a fresh
 * id so selection/undo treat it as a distinct clip; every other field carries
 * over verbatim EXCEPT `link` — a duplicate is a new clip, not a member of the
 * original's linkage group (keeping the shared id would make a click on either
 * copy select the whole group, originals included). Returns the layer unchanged
 * when the clip isn't there.
 */
export function duplicateClip(layer: TrackLayer, clipId: string, offsetMs?: number): TrackLayer {
  const c = layer.clips.find((x) => x.id === clipId);
  if (!c) return layer;
  const offset = offsetMs ?? clipOutEndMs(c) - c.timelineStartMs;
  const { link: _link, ...rest } = c;
  const dup: TrackClip = {
    ...rest,
    id: newId("clip"),
    timelineStartMs: Math.max(0, Math.round(c.timelineStartMs + offset)),
  };
  return { ...layer, clips: [...layer.clips, dup] };
}

/**
 * The visual/audio attributes an NLE copy/paste carries between clips — timing
 * and source are deliberately excluded. Transitions are deep-ish copies so the
 * clipboard can't be mutated through the source clip afterwards.
 */
export type ClipAttrs = {
  opacity: number | null;
  fadeInMs: number;
  fadeOutMs: number;
  speed: number;
  transitionIn: ClipTransition | null;
  transitionOut: ClipTransition | null;
};

/** Snapshot a clip's copyable attributes (timing/source excluded). */
export function copyClipAttrs(clip: TrackClip): ClipAttrs {
  return {
    opacity: clip.opacity,
    fadeInMs: clip.fadeInMs,
    fadeOutMs: clip.fadeOutMs,
    speed: clip.speed,
    transitionIn: clip.transitionIn ? { ...clip.transitionIn } : null,
    transitionOut: clip.transitionOut ? { ...clip.transitionOut } : null,
  };
}

/**
 * Apply copied attributes to every clip in `clipIds` (across layers), keeping
 * each clip's timing and source untouched. Returns the SAME layers array when
 * nothing changes (no undo entry). Locked layers are left alone.
 */
export function applyClipAttrs(
  layers: TrackLayer[],
  clipIds: Set<string>,
  attrs: ClipAttrs,
): TrackLayer[] {
  let changed = false;
  const next = layers.map((l) => {
    if (l.locked || !l.clips.some((c) => clipIds.has(c.id))) return l;
    const clips = l.clips.map((c) => {
      if (!clipIds.has(c.id)) return c;
      const patch: Partial<TrackClip> = {
        opacity: attrs.opacity,
        fadeInMs: attrs.fadeInMs,
        fadeOutMs: attrs.fadeOutMs,
        speed: attrs.speed,
        transitionIn: attrs.transitionIn ? { ...attrs.transitionIn } : null,
        transitionOut: attrs.transitionOut ? { ...attrs.transitionOut } : null,
      };
      // Skip a clip that already matches on every attribute (no needless churn).
      if (
        c.opacity === attrs.opacity &&
        c.fadeInMs === attrs.fadeInMs &&
        c.fadeOutMs === attrs.fadeOutMs &&
        c.speed === attrs.speed &&
        sameTransition(c.transitionIn, attrs.transitionIn) &&
        sameTransition(c.transitionOut, attrs.transitionOut)
      ) {
        return c;
      }
      changed = true;
      return { ...c, ...patch };
    });
    return { ...l, clips };
  });
  return changed ? next : layers;
}

function sameTransition(a: ClipTransition | null, b: ClipTransition | null): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  return a.kind === b.kind && a.durationMs === b.durationMs;
}

/**
 * Nudge a clip's start by `deltaMs` (keyboard frame/step move), clamped to 0 and * rounded. Returns the same layer object when the clip is absent or the start
 * already equals the clamped target (so the no-op skips an undo entry).
 */
export function nudgeClip(layer: TrackLayer, clipId: string, deltaMs: number): TrackLayer {
  const c = layer.clips.find((x) => x.id === clipId);
  if (!c) return layer;
  const start = Math.max(0, Math.round(c.timelineStartMs + deltaMs));
  if (start === c.timelineStartMs) return layer;
  return { ...layer, clips: layer.clips.map((x) => (x.id === clipId ? { ...x, timelineStartMs: start } : x)) };
}

/**
 * Move a clip from one layer to another, landing at `timelineStartMs`. Used by
 * cross-track drag. Returns the layers array unchanged if either layer is
 * missing, either is locked, or the source/target kinds are incompatible
 * (video/image ↔ audio — a clip can't change media type by dragging). The moved
 * clip keeps its id so selection/undo stay stable.
 */
export function moveClipToLayer(
  layers: TrackLayer[],
  fromLayerId: string,
  clipId: string,
  toLayerId: string,
  timelineStartMs: number,
): TrackLayer[] {
  const from = layers.find((l) => l.id === fromLayerId);
  if (from?.locked) return layers;
  if (fromLayerId === toLayerId) {
    return layers.map((l) =>
      l.id === fromLayerId ? moveClip(l, clipId, timelineStartMs) : l,
    );
  }
  const to = layers.find((l) => l.id === toLayerId);
  if (!from || !to || to.locked) return layers;
  const clip = from.clips.find((c) => c.id === clipId);
  if (!clip) return layers;
  const isAudio = (k: string) => k === "audio";
  if (isAudio(from.kind) !== isAudio(to.kind)) return layers;
  const moved: TrackClip = { ...clip, timelineStartMs: Math.max(0, Math.round(timelineStartMs)) };
  return layers.map((l) => {
    if (l.id === fromLayerId) return { ...l, clips: l.clips.filter((c) => c.id !== clipId) };
    if (l.id === toLayerId) return { ...l, clips: [...l.clips, moved] };
    return l;
  });
}

/** Delete a clip by id (alias of removeClip with an explicit name for quick-wins). */
export function deleteClip(layer: TrackLayer, clipId: string): TrackLayer {
  return removeClip(layer, clipId);
}

/**
 * Ripple delete: remove the clip AND close its timeline span — every clip
 * on the layer starting at/after the deleted clip's output end
 * (`clipOutEndMs`, transition tail excluded) shifts left by the removed
 * span, so an adjacent successor lands where the deleted clip started.
 * Clips overlapping the removed span stay put (overlap is legal and the
 * result stays deterministic); the shift can never push a clip below 0
 * because only clips at/after `end` move, by `end - start`.
 * Zero/negative spans fall back to a plain delete. Pure + undo-friendly.
 */
export function rippleDeleteClip(layer: TrackLayer, clipId: string): TrackLayer {
  const c = layer.clips.find((x) => x.id === clipId);
  if (!c) return layer;
  const end = clipOutEndMs(c);
  const span = end - c.timelineStartMs;
  if (span <= 0) return removeClip(layer, clipId);
  return {
    ...layer,
    clips: layer.clips
      .filter((x) => x.id !== clipId)
      .map((x) =>
        x.timelineStartMs >= end ? { ...x, timelineStartMs: x.timelineStartMs - span } : x,
      ),
  };
}

/** Speed clamp for rate-stretch — mirrors what export/preview honour in practice. */
export const MIN_SPEED = 0.25;
export const MAX_SPEED = 4;

/** Minimum output span kept by rate-stretch, so a clip never collapses to nothing. */
export const MIN_STRETCH_MS = 100;

/** Source (media) span of a clip — fixed during a rate-stretch; only `speed` changes. */
export function clipSrcSpanMs(c: TrackClip): number {
  return Math.max(0, c.srcOutMs - c.srcInMs);
}

/**
 * Rate-stretch: keep the clip's source window and start fixed, and pick the
 * speed that makes its output span reach `valueMs` on the timeline (Premiere-
 * style Alt-drag on the right edge). Slow down = output grows, speed up =
 * output shrinks. Speed is clamped to [MIN_SPEED, MAX_SPEED] and the output
 * span to `MIN_STRETCH_MS`. Derived from the gesture-start layer snapshot so
 * repeating a move reproduces the same result (one undo step per drag).
 */
export function rateStretchClip(
  layer: TrackLayer,
  clipId: string,
  valueMs: number,
): TrackLayer {
  const c = layer.clips.find((x) => x.id === clipId);
  if (!c) return layer;
  const srcSpan = clipSrcSpanMs(c);
  if (srcSpan <= 0) return layer;
  const desiredOut = Math.max(MIN_STRETCH_MS, Math.round(valueMs) - c.timelineStartMs);
  const rawSpeed = srcSpan / desiredOut;
  const speed = clamp(Math.round(rawSpeed * 1000) / 1000, MIN_SPEED, MAX_SPEED);
  if (speed === c.speed) return layer;
  return {
    ...layer,
    clips: layer.clips.map((x) => (x.id === clipId ? { ...x, speed } : x)),
  };
}

/**
 * Start of the nearest clip that begins after this clip (the neighbour a
 * right-edge trim runs into), or null when this clip is the last on its layer.
 */
export function nextNeighborStartMs(layer: TrackLayer, clipId: string): number | null {
  const c = layer.clips.find((x) => x.id === clipId);
  if (!c) return null;
  let best = Infinity;
  for (const x of layer.clips) {
    if (x.id === clipId) continue;
    if (x.timelineStartMs > c.timelineStartMs && x.timelineStartMs < best) best = x.timelineStartMs;
  }
  return best === Infinity ? null : best;
}

/**
 * Ripple trim on the right edge: trims the clip's out point, then shifts every
 * later clip on the same layer by the same delta so the edit leaves no gap and
 * no overlap (standard NLE ripple trim — dragging the end right pushes the
 * followers, dragging it left pulls them in). Feed the layer snapshot from the
 * start of the gesture: the delta is recomputed from that layer's out end each
 * call, so repeating a move never compounds.
 */
export function rippleTrimEnd(
  layer: TrackLayer,
  clipId: string,
  valueMs: number,
  opts: { durationMs: number },
): TrackLayer {
  const c = layer.clips.find((x) => x.id === clipId);
  if (!c) return layer;
  const oldEnd = clipOutEndMs(c);
  const trimmed = trimClip(layer, clipId, "end", valueMs, opts);
  const tc = trimmed.clips.find((x) => x.id === clipId);
  if (!tc) return trimmed;
  const delta = clipOutEndMs(tc) - oldEnd;
  if (delta === 0) return trimmed;
  return {
    ...trimmed,
    clips: trimmed.clips.map((x) =>
      x.id !== clipId && x.timelineStartMs >= oldEnd
        ? { ...x, timelineStartMs: Math.max(0, x.timelineStartMs + delta) }
        : x,
    ),
  };
}

/**
 * Ripple move: move one clip to an absolute start and shift every clip that
 * follows it on the same layer by the same delta, preserving their relative
 * gaps. Absolute target (not incremental), so the same pre-gesture layer can be
 * passed on every pointer move and the whole drag stays one undo step.
 */
export function rippleMoveClip(
  layer: TrackLayer,
  clipId: string,
  timelineStartMs: number,
): TrackLayer {
  const c = layer.clips.find((x) => x.id === clipId);
  if (!c) return layer;
  const start = Math.max(0, Math.round(timelineStartMs));
  const delta = start - c.timelineStartMs;
  if (delta === 0) return layer;
  const end = clipOutEndMs(c);
  return {
    ...layer,
    clips: layer.clips.map((x) => {
      if (x.id === clipId) return { ...x, timelineStartMs: start };
      if (x.timelineStartMs >= end) {
        return { ...x, timelineStartMs: Math.max(0, x.timelineStartMs + delta) };
      }
      return x;
    }),
  };
}

/**
 * Set (or clear) one edge transition on a clip. Pure + undo-stack friendly:
 * returns the same layer when nothing changes. `transition = null` clears the
 * edge (hard cut). Duration is clamped to `>= 0` and rounded; a `0` duration
 * with a kind still serializes as a transition the engine ignores, so callers
 * should clear instead of saving `durationMs: 0`.
 */
export function setTransition(
  layer: TrackLayer,
  clipId: string,
  edge: "in" | "out",
  transition: ClipTransition | null,
): TrackLayer {
  const c = layer.clips.find((x) => x.id === clipId);
  if (!c) return layer;
  const field = edge === "in" ? "transitionIn" : "transitionOut";
  const cur = c[field];
  const nextVal: ClipTransition | null =
    transition === null
      ? null
      : { kind: transition.kind, durationMs: Math.max(0, Math.round(transition.durationMs)) };
  // Identity check so an unchanged set is a true no-op (no history push).
  if (
    (cur === null && nextVal === null) ||
    (cur && nextVal && cur.kind === nextVal.kind && cur.durationMs === nextVal.durationMs)
  ) {
    return layer;
  }
  return {
    ...layer,
    clips: layer.clips.map((x) => (x.id === clipId ? { ...x, [field]: nextVal } : x)),
  };
}

/** Minimum output length of each half of a split, in ms (both sides must keep ≥ this). */
export const MIN_SPLIT_MS = 100;

/**
 * Patch a text clip's inline payload. Pure + undo-friendly: returns the same
 * layer when the clip isn't a text clip or nothing changes. Fields set to
 * `undefined` in `patch` are left untouched; `null` clears (engine defaults).
 */
export function setTextClip(layer: TrackLayer, clipId: string, patch: Partial<TextClip>): TrackLayer {
  const c = layer.clips.find((x) => x.id === clipId);
  if (!c || !c.text) return layer;
  const next: TextClip = { ...c.text };
  if (patch.text !== undefined) next.text = patch.text;
  if (patch.style !== undefined) next.style = patch.style;
  if (patch.align !== undefined) next.align = patch.align;
  if (patch.x !== undefined) next.x = patch.x;
  if (patch.y !== undefined) next.y = patch.y;
  if (
    next.text === c.text.text &&
    next.style === c.text.style &&
    next.align === c.text.align &&
    next.x === c.text.x &&
    next.y === c.text.y
  ) {
    return layer;
  }
  return { ...layer, clips: layer.clips.map((x) => (x.id === clipId ? { ...x, text: next } : x)) };
}

/**
 * Split a clip at an output-timeline ms into two clips that are adjacent
 * (no gap, no overlap). The left keeps `[srcIn, srcIn+leftOut]`, the right
 * starts at the split point with the matching source offset. Returns the
 * layer unchanged when the split point leaves either half under
 * `MIN_SPLIT_MS` (or falls outside the clip).
 *
 * Forward-compatible: the two halves keep all other clip fields; a future
 * transition model can key off `left/right` adjacency without a schema change.
 */
export function splitClip(layer: TrackLayer, clipId: string, atMs: number): TrackLayer {
  const c = layer.clips.find((x) => x.id === clipId);
  if (!c) return layer;
  const outEnd = clipOutEndMs(c);
  const at = Math.round(atMs);
  const leftOut = at - c.timelineStartMs;
  const rightOut = outEnd - at;
  if (leftOut < MIN_SPLIT_MS || rightOut < MIN_SPLIT_MS) return layer;
  // Source offset for the split point (speed-aware via the same out-span ratio).
  const srcAt = c.srcInMs + Math.round(leftOut * c.speed);
  // Fades belong to the outer edges: the left half keeps fade_in, the right
  // half keeps fade_out; the inner seam has no fade. Same for transitions.
  // `link` (W-073 linkage) belongs to the whole clip, not one half: the left
  // (which keeps the original id) retains it, the right drops it, so a click on
  // either half selects only that half — the two are independent clips now.
  const { link: _link, ...rbase } = c;
  const left: TrackClip = { ...c, srcOutMs: srcAt, fadeOutMs: 0, transitionOut: null };
  const right: TrackClip = {
    ...rbase,
    id: newId("clip"),
    srcInMs: srcAt,
    timelineStartMs: at,
    fadeInMs: 0,
    transitionIn: null,
  };
  return {
    ...layer,
    clips: layer.clips.flatMap((x) => (x.id === clipId ? [left, right] : [x])),
  };
}

// ---------------------------------------------------------------------------
// W-073-P2b: Concat timeline interactions — razor split, volume-line gain,
// fade knobs, Q/W trim-to-playhead, clip copy/paste, lane mute.
// ---------------------------------------------------------------------------

/** Minimum visible span of the timeline viewport (ms) — shared with Editor zoom keys. */
export const MIN_VIEW_SPAN_MS = 1000;

/**
 * Razor split (Concat `split-at`): split `clipId` at absolute output-timeline
 * `atMs`, wherever the clip lives. Identity-preserving: returns the SAME array
 * when the clip isn't found, its layer is locked, or the split point leaves a
 * half under `MIN_SPLIT_MS` — so a razor click that can't cut is a no-op (no
 * undo entry, no "can't split" toast noise on every miss).
 */
export function splitClipAtMs(layers: TrackLayer[], clipId: string, atMs: number): TrackLayer[] {
  let changed = false;
  const next = layers.map((l) => {
    if (l.locked || !l.clips.some((c) => c.id === clipId)) return l;
    const nl = splitClip(l, clipId, atMs);
    if (nl !== l) changed = true;
    return nl;
  });
  return changed ? next : layers;
}

/** Linear gain range for the clip volume line (Concat `volume` = gain 0..2). */
export const MIN_CLIP_GAIN = 0;
export const MAX_CLIP_GAIN = 2;

/**
 * Set a clip's linear gain (`volume`, 0..2 — Concat volume-line drag).
 * `gain === 1` stores `null` (unity = inherit); any drag also clears
 * `gainDb` because the engine prefers dB when both are set — the line is
 * the linear-gain authority. Locked layers untouched; same layer back on
 * no-op.
 */
export function setClipGain(layer: TrackLayer, clipId: string, gain: number): TrackLayer {
  const c = layer.clips.find((x) => x.id === clipId);
  if (!c) return layer;
  const g = clamp(Math.round(gain * 100) / 100, MIN_CLIP_GAIN, MAX_CLIP_GAIN);
  const volume = g === 1 ? null : g;
  if (c.volume === volume && c.gainDb === null) return layer;
  return {
    ...layer,
    clips: layer.clips.map((x) =>
      x.id === clipId ? { ...x, volume, gainDb: null } : x,
    ),
  };
}

/**
 * Set one edge fade in ms (Concat `fade-dragged(out, seconds)` — the UI
 * converts its px drag to seconds then ms here). Clamped to `[0, clipSpan]`
 * so a fade never exceeds the clip's own duration. Same layer back on no-op.
 */
export function setClipFade(
  layer: TrackLayer,
  clipId: string,
  edge: "in" | "out",
  ms: number,
): TrackLayer {
  const c = layer.clips.find((x) => x.id === clipId);
  if (!c) return layer;
  const span = clipOutEndMs(c) - c.timelineStartMs;
  const v = clamp(Math.round(ms), 0, Math.max(0, span));
  const field = edge === "in" ? "fadeInMs" : "fadeOutMs";
  if (c[field] === v) return layer;
  return {
    ...layer,
    clips: layer.clips.map((x) => (x.id === clipId ? { ...x, [field]: v } : x)),
  };
}

/**
 * Q/W delete-left/right at the playhead (Concat §8): every selected clip the
 * playhead sits strictly inside is cut there and the part on `side` is
 * removed; the gap closes — clips after the removed span on the same layer
 * ripple left by the removed duration (one undo step for the whole op).
 *
 * `side === "left"` (Q) keeps `[playhead, end)`; `"right"` (W) keeps
 * `[start, playhead)`. The kept part must stay ≥ `MIN_SPLIT_MS`; the removed
 * part must be > 0. Locked layers and clips not spanning the playhead are
 * skipped; returns the SAME array when nothing qualifies.
 *
 * Ripple composition: each trimmed clip contributes `(removedMs,
 * boundaryMs = its original out-end)`; every OTHER clip on that layer whose
 * start is at/after `boundaryMs` shifts left by the summed removals —
 * playhead-anchored trims themselves never shift (the playhead defines the
 * edit point in output time).
 */
export function trimClipsToPlayhead(
  layers: TrackLayer[],
  clipIds: Set<string>,
  playheadMs: number,
  side: "left" | "right",
): TrackLayer[] {
  const p = Math.round(playheadMs);
  if (p < 0 || clipIds.size === 0) return layers;
  let changed = false;
  const next = layers.map((layer) => {
    if (layer.locked) return layer;
    // Pass 1: plan each qualifying trim against the ORIGINAL geometry.
    const trims = new Map<string, { clip: TrackClip; removedMs: number; boundaryMs: number }>();
    for (const c of layer.clips) {
      if (!clipIds.has(c.id) || c.text) continue;
      const start = c.timelineStartMs;
      const end = clipOutEndMs(c);
      if (p <= start || p >= end) continue;
      const keptMs = side === "left" ? end - p : p - start;
      const removedMs = side === "left" ? p - start : end - p;
      if (keptMs < MIN_SPLIT_MS || removedMs <= 0) continue;
      trims.set(c.id, { clip: c, removedMs, boundaryMs: end });
    }
    if (trims.size === 0) return layer;
    changed = true;
    // Pass 2: apply trims + ripple followers (non-trimmed clips only).
    const clips = layer.clips.map((c) => {
      const trim = trims.get(c.id);
      if (trim) {
        const { clip, removedMs } = trim;
        const speed = Math.max(clip.speed, Number.EPSILON);
        if (side === "left") {
          // Keep [p, end): advance the source in-point by the deleted span;
          // the timeline start STAYS at s so the gap closes (the kept part
          // ripples back to fill [s, s + (end - p))).
          const srcIn = clip.srcInMs + Math.round((p - clip.timelineStartMs) * speed);
          return { ...clip, srcInMs: Math.min(srcIn, clip.srcOutMs - 1) };
        }
        // Keep [start, p): pull the source out-point in; end becomes p.
        const srcOut = clip.srcInMs + Math.round((p - clip.timelineStartMs) * speed);
        return { ...clip, srcOutMs: Math.max(clip.srcInMs + 1, Math.min(srcOut, clip.srcOutMs)) };
      }
      // Follower ripple: sum removals whose boundary the clip starts at/after.
      let shift = 0;
      for (const t of trims.values()) {
        if (c.timelineStartMs >= t.boundaryMs) shift += t.removedMs;
      }
      if (shift === 0) return c;
      return { ...c, timelineStartMs: Math.max(0, c.timelineStartMs - shift) };
    });
    return { ...layer, clips };
  });
  return changed ? next : layers;
}

/** A clip copied to the clipboard: which layer it came from + the clip data. */
export type ClipClipboardItem = { layerId: string; clip: TrackClip };

/**
 * Snapshot the selected clips for Ctrl+C (deep-enough copy: transitions and
 * the text payload are cloned so later edits can't mutate the clipboard).
 * Locked layers are skipped; returns `[]` when nothing qualifies.
 */
export function copyClipsForPaste(layers: TrackLayer[], clipIds: string[]): ClipClipboardItem[] {
  const want = new Set(clipIds);
  const out: ClipClipboardItem[] = [];
  for (const l of layers) {
    if (l.locked) continue;
    for (const c of l.clips) {
      if (!want.has(c.id)) continue;
      out.push({
        layerId: l.id,
        clip: {
          ...c,
          source: { ...c.source },
          transitionIn: c.transitionIn ? { ...c.transitionIn } : null,
          transitionOut: c.transitionOut ? { ...c.transitionOut } : null,
          text: c.text ? { ...c.text } : null,
        },
      });
    }
  }
  return out;
}

/**
 * Ctrl+V: paste copied clips back onto their ORIGINAL layers, anchored so the
 * earliest copied clip lands at `anchorMs` (the playhead) with all relative
 * offsets preserved. Fresh clip ids; locked/missing layers skipped. Returns
 * `null` when nothing can be pasted, else the new layers + the pasted ids
 * (for selecting the paste).
 */
export function pasteClipsAt(
  layers: TrackLayer[],
  items: ClipClipboardItem[],
  anchorMs: number,
): { next: TrackLayer[]; pastedIds: string[] } | null {
  if (items.length === 0) return null;
  const minStart = Math.min(...items.map((i) => i.clip.timelineStartMs));
  const delta = Math.round(anchorMs) - minStart;
  const pastedIds: string[] = [];
  // Each copied `link` group becomes a NEW group id on paste: a pasted A/V pair
  // stays linked to each other but never merges with (and bloats the selection
  // of) the originals it was copied from. Clips without `link` stay unlinked.
  const linkRemap = new Map<string, string>();
  for (const i of items) {
    const link = i.clip.link;
    if (link && !linkRemap.has(link)) linkRemap.set(link, newId("link"));
  }
  let changed = false;
  const next = layers.map((l) => {
    const group = items.filter((i) => i.layerId === l.id);
    if (group.length === 0 || l.locked) return l;
    changed = true;
    const pasted = group.map((i) => {
      const id = newId("clip");
      pastedIds.push(id);
      const { link: _link, ...base } = i.clip;
      // Re-clone nested payloads per paste so two pastes never share objects.
      return {
        ...base,
        id,
        link: _link ? linkRemap.get(_link) : undefined,
        timelineStartMs: Math.max(0, i.clip.timelineStartMs + delta),
        source: { ...i.clip.source },
        transitionIn: i.clip.transitionIn ? { ...i.clip.transitionIn } : null,
        transitionOut: i.clip.transitionOut ? { ...i.clip.transitionOut } : null,
        text: i.clip.text ? { ...i.clip.text } : null,
      };
    });
    return { ...l, clips: [...l.clips, ...pasted] };
  });
  return changed ? { next, pastedIds } : null;
}

/**
 * M key — mute/unmute: invert `muted` on every listed clip (per-clip toggle,
 * so a mixed selection mutes the unmuted and unmutes the muted). Locked
 * layers untouched. Same array back when no clip matches.
 */
export function toggleClipsMuted(layers: TrackLayer[], clipIds: string[]): TrackLayer[] {
  const want = new Set(clipIds);
  if (want.size === 0) return layers;
  let changed = false;
  const next = layers.map((l) => {
    if (l.locked || !l.clips.some((c) => want.has(c.id))) return l;
    const clips = l.clips.map((c) => {
      if (!want.has(c.id)) return c;
      changed = true;
      return { ...c, muted: !c.muted };
    });
    return { ...l, clips };
  });
  return changed ? next : layers;
}

/**
 * Split every selected clip at `atMs` (Concat `Ctrl+B` parity: selected clips
 * cut at the playhead). Returns the SAME array when nothing splits.
 */
export function splitClipsAtMs(layers: TrackLayer[], clipIds: string[], atMs: number): TrackLayer[] {
  const want = new Set(clipIds);
  if (want.size === 0) return layers;
  let changed = false;
  const next = layers.map((l) => {
    if (l.locked) return l;
    let cur = l;
    for (const id of want) {
      if (!cur.clips.some((c) => c.id === id)) continue;
      const nl = splitClip(cur, id, atMs);
      if (nl !== cur) {
        changed = true;
        cur = nl;
      }
    }
    return cur;
  });
  return changed ? next : layers;
}

/** Ids of every clip spanning `atMs` (for "split all under playhead"). */
export function clipIdsAtMs(layers: TrackLayer[], atMs: number): string[] {
  const out: string[] = [];
  for (const l of layers) {
    if (l.locked) continue;
    for (const c of l.clips) {
      if (atMs > c.timelineStartMs && atMs < clipOutEndMs(c)) out.push(c.id);
    }
  }
  return out;
}

/**
 * Snap a ms to the nearest "magnetic" target within `thresholdMs`: the playhead,
 * any of `targets` (other clip edges, markers), else the `gridMs` multiple
 * (grid 0 = off). Targets win over the grid when they are closer.
 */
export function snapMs(
  ms: number,
  opts: { playheadMs?: number; thresholdMs?: number; gridMs?: number; targets?: number[] },
): number {
  const { playheadMs, thresholdMs = 120, gridMs = 0, targets = [] } = opts;
  let best: number | null = null;
  let bestDist = Infinity;
  const consider = (t: number) => {
    const d = Math.abs(ms - t);
    if (d <= thresholdMs && d < bestDist) {
      best = Math.round(t);
      bestDist = d;
    }
  };
  if (playheadMs !== undefined) consider(playheadMs);
  for (const t of targets) consider(t);
  if (best !== null) return best;
  if (gridMs > 0) return Math.round(ms / gridMs) * gridMs;
  return Math.round(ms);
}

/**
 * Find the adjacent pair (left → right) sharing the cut nearest an absolute
 * time on one layer: `left` ends exactly where `right` begins (no gap/overlap)
 * and both are media-backed (not text). Returns null when no such cut is within
 * `tolMs`. Used to arm a roll edit (Ctrl+drag on a shared edge).
 */
export function adjacentPairAt(
  layer: TrackLayer,
  atMs: number,
  tolMs: number,
): { leftId: string; rightId: string; cutMs: number } | null {
  let best: { leftId: string; rightId: string; cutMs: number } | null = null;
  let bestDist = Infinity;
  for (const a of layer.clips) {
    if (a.text) continue;
    const aEnd = clipOutEndMs(a);
    for (const b of layer.clips) {
      if (b.id === a.id || b.text) continue;
      // The cut between a and b must be exact (butt-up neighbours).
      if (b.timelineStartMs !== aEnd) continue;
      const dist = Math.abs(aEnd - atMs);
      if (dist <= tolMs && dist < bestDist) {
        best = { leftId: a.id, rightId: b.id, cutMs: aEnd };
        bestDist = dist;
      }
    }
  }
  return best;
}

/**
 * Roll edit: move the shared cut between two butt-up clips. The left clip's out
 * point and the right clip's in point shift together by the same delta, so the
 * combined span and the outer edges stay put — only where the cut falls moves.
 * `valueMs` is the requested absolute cut position. Clamped so neither clip
 * collapses below `minSpanMs` and neither source is pushed out of bounds
 * (`srcIn ≥ 0`, `srcOut ≥ srcIn`). Source edits are scaled by each clip's speed
 * so the timeline delta is what the pointer drives. Absolute (from the
 * gesture-start layer snapshot) → one undo step per drag.
 */
export function rollEdit(
  layer: TrackLayer,
  leftId: string,
  rightId: string,
  valueMs: number,
  opts: { minSpanMs?: number } = {},
): TrackLayer {
  const minSpan = Math.max(1, Math.round(opts.minSpanMs ?? 100));
  const left = layer.clips.find((c) => c.id === leftId);
  const right = layer.clips.find((c) => c.id === rightId);
  if (!left || !right) return layer;
  const cut = clipOutEndMs(left);
  if (right.timelineStartMs !== cut) return layer; // not butt-up

  const leftOutSpan = cut - left.timelineStartMs; // timeline (output) length of left
  const rightOutSpan = clipOutEndMs(right) - right.timelineStartMs; // of right
  const ls = Math.max(left.speed, Number.EPSILON);
  const rs = Math.max(right.speed, Number.EPSILON);

  // Delta > 0 rolls the cut right: left plays more (unbounded, play-on), right
  // shrinks — bounded by right staying ≥ minSpan. Delta < 0 rolls left: left
  // shrinks (≥ minSpan), right plays more from earlier source — bounded by
  // right's srcIn not going below 0. All bounds are in OUTPUT ms.
  const leftMin = -(leftOutSpan - minSpan);
  const rightMin = -(right.srcInMs / rs);
  const rightMax = rightOutSpan - minSpan;

  let delta = Math.round(valueMs) - cut;
  delta = clamp(delta, Math.max(leftMin, rightMin), rightMax);
  if (delta === 0) return layer;

  // Two-pass so rounding can't leave a 1ms sliver when speed ≠ 1 (F-16/F-17):
  // first move left's out (min-span floor converted to SOURCE units via speed),
  // then start right exactly at left's ACTUAL new out end and derive right's
  // srcIn from the fixed outer edge — keeping every butt-up seam exact.
  const newLeft: TrackClip = {
    ...left,
    srcOutMs: Math.max(left.srcInMs + Math.round(minSpan * ls), left.srcOutMs + Math.round(delta * ls)),
  };
  const newCut = clipOutEndMs(newLeft);
  const oldRightOutEnd = clipOutEndMs(right);
  const rightSpanOut = Math.max(minSpan, oldRightOutEnd - newCut); // desired output span
  const newRight: TrackClip = {
    ...right,
    timelineStartMs: newCut,
    srcInMs: Math.max(0, right.srcOutMs - Math.round(rightSpanOut * rs)),
  };

  return {
    ...layer,
    clips: layer.clips.map((c) => {
      if (c.id === leftId) return newLeft;
      if (c.id === rightId) return newRight;
      return c;
    }),
  };
}

/**
 * Timeline viewport: a window `[startMs, startMs+spanMs)` of the output timeline
 * the panel draws. Default = the whole duration. Zoom keeps `anchorMs` (the time
 * under the cursor / playhead) fixed on screen while the span shrinks/grows.
 */
export type TimelineView = { startMs: number; spanMs: number };
export function fullView(durationMs: number): TimelineView {
  return { startMs: 0, spanMs: Math.max(1, durationMs) };
}

/** Clamp a view so it never scrolls past the ends or zooms out beyond the full duration. */
export function clampView(view: TimelineView, durationMs: number, minSpanMs: number): TimelineView {
  const dur = Math.max(1, durationMs);
  const span = Math.min(dur, Math.max(minSpanMs, view.spanMs));
  const start = Math.min(Math.max(0, view.startMs), Math.max(0, dur - span));
  return { startMs: Math.round(start), spanMs: Math.round(span) };
}

/**
 * Zoom in (factor > 1) or out (< 1) around `anchorMs`, keeping that time at the
 * same on-screen fraction. Returns a clamped view; a factor of 1 or a full-dur
 * duration is a no-op.
 */
export function zoomView(
  view: TimelineView,
  factor: number,
  anchorMs: number,
  durationMs: number,
  minSpanMs: number,
): TimelineView {
  if (!(factor > 0) || factor === 1) return clampView(view, durationMs, minSpanMs);
  const frac = view.spanMs > 0 ? (anchorMs - view.startMs) / view.spanMs : 0.5;
  const spanMs = view.spanMs / factor;
  const startMs = anchorMs - frac * spanMs;
  return clampView({ startMs, spanMs }, durationMs, minSpanMs);
}

/** Pan the view by `deltaMs` (positive = later in time), clamped to the ends. */
export function panView(view: TimelineView, deltaMs: number, durationMs: number, minSpanMs: number): TimelineView {
  return clampView({ startMs: view.startMs + deltaMs, spanMs: view.spanMs }, durationMs, minSpanMs);
}

/** Time → percent within the view (0 at view start, 100 at view end). */
export function viewPct(view: TimelineView, ms: number): number {
  return view.spanMs > 0 ? ((ms - view.startMs) / view.spanMs) * 100 : 0;
}

/** Percent within the view → time. */
export function viewMs(view: TimelineView, pct: number): number {
  return view.startMs + (pct / 100) * view.spanMs;
}

/**
 * Follow the playhead during playback: if it has drifted outside the visible
 * window (or within `marginPct` of an edge), pan so it sits `leadPct` from the
 * leading edge. Returns the same view when the playhead is comfortably inside,
 * so a caller can skip a redundant setState. `marginPct`/`leadPct` default to a
 * one-frame-ish comfort band and a gentle lead.
 */
export function followPlayhead(
  view: TimelineView,
  playheadMs: number,
  durationMs: number,
  minSpanMs: number,
  opts: { marginPct?: number; leadPct?: number } = {},
): TimelineView {
  const { marginPct = 5, leadPct = 20 } = opts;
  const frac = view.spanMs > 0 ? (playheadMs - view.startMs) / view.spanMs : 0.5;
  // Inside with margin on both sides — no scroll needed.
  if (frac >= marginPct / 100 && frac <= 1 - marginPct / 100) return view;
  const startMs = playheadMs - (leadPct / 100) * view.spanMs;
  const next = clampView({ startMs, spanMs: view.spanMs }, durationMs, minSpanMs);
  if (next.startMs === view.startMs) return view;
  return next;
}

/**
 * Format a timeline ms as SMPTE-style timecode `HH:MM:SS:FF` at `fps`
 * (frame part is the frame within the current second). Negative clamps to 0.
 */
export function formatTimecode(ms: number, fps: number): string {
  const safeFps = Math.max(1, Math.round(fps));
  const totalMs = Math.max(0, Math.round(ms));
  const totalSeconds = Math.floor(totalMs / 1000);
  const frame = Math.floor(((totalMs % 1000) / 1000) * safeFps);
  const h = Math.floor(totalSeconds / 3600);
  const m = Math.floor((totalSeconds % 3600) / 60);
  const s = totalSeconds % 60;
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(h)}:${pad(m)}:${pad(s)}:${pad(frame)}`;
}

export function clamp(v: number, lo: number, hi: number): number {
  return Math.min(hi, Math.max(lo, v));
}

/**
 * Mirror of the engine's `timeline::clips::resolve_clips`: flatten enabled
 * layers' clips onto the output timeline, clamped to `[0, durationMs]`, in
 * bottom→top order. Used to draw overlapping clips and to answer "what is on
 * screen at t". Keep in sync with crates/nexusvl-editor-engine/src/timeline/clips.rs.
 */
export type ClipPlan = {
  layerIndex: number;
  layerId: string;
  layerKind: LayerKind;
  clipId: string;
  file: string;
  outStartMs: number;
  /** Nominal end (speed-adjusted out length). */
  outEndMs: number;
  /** Visible end including a crossfade tail (>= outEndMs). */
  visEndMs: number;
  opacity: number;
  muted: boolean;
  transitionIn: ClipTransition | null;
  transitionOut: ClipTransition | null;
};

export function resolveClips(layers: TrackLayer[], durationMs: number): ClipPlan[] {
  const dur = Math.max(0, durationMs);
  const out: ClipPlan[] = [];
  layers.forEach((layer, layerIndex) => {
    if (!layer.enabled) return;
    for (const c of layer.clips) {
      if (c.srcOutMs <= c.srcInMs || c.speed <= 0) continue;
      const outSpan = Math.floor((c.srcOutMs - c.srcInMs) / c.speed);
      if (outSpan <= 0) continue;
      const outStart = clamp(c.timelineStartMs, 0, dur);
      const outEnd = Math.min(outStart + outSpan, dur);
      if (outEnd <= outStart) continue;
      const visEnd = Math.min(clipVisEndMs(c), dur);
      out.push({
        layerIndex,
        layerId: layer.id,
        // Engine resolve_clips: a clip with an inline text payload is a
        // text clip on ANY lane; otherwise the lane's render kind applies
        // (unknown/custom lane kinds → "video").
        layerKind: c.text ? "text" : renderLaneKind(layer.kind),
        clipId: c.id,
        file: c.source.file,
        outStartMs: outStart,
        outEndMs: outEnd,
        visEndMs: visEnd,
        opacity: layer.opacity,
        // Lane mute ORs into every clip (engine: clip.muted || layer.muted).
        muted: c.muted || layer.muted,
        transitionIn: c.transitionIn,
        transitionOut: c.transitionOut,
      });
    }
  });
  return out;
}

// ---------------------------------------------------------------------------
// Timeline markers → MP4/MOV chapters (engine c48937d, `tracks.markers`).
// Pure helpers over a flat marker list, sorted by position.
// ---------------------------------------------------------------------------

export type TrackMarker = {
  id: string;
  /** Position on the output timeline (ms). */
  atMs: number;
  /** Chapter title (empty names are skipped on export). */
  name: string;
};

/** Markers ordered by position (stable for equal positions). */
export function sortMarkers(markers: TrackMarker[]): TrackMarker[] {
  return markers.slice().sort((a, b) => a.atMs - b.atMs);
}

/** Add a marker at `atMs`; returns the list sorted by position. */
export function addMarker(markers: TrackMarker[], atMs: number, name: string): TrackMarker[] {
  const m: TrackMarker = { id: newId("mk"), atMs: Math.max(0, Math.round(atMs)), name };
  return sortMarkers([...markers, m]);
}

export function removeMarker(markers: TrackMarker[], id: string): TrackMarker[] {
  return markers.filter((m) => m.id !== id);
}

export function renameMarker(markers: TrackMarker[], id: string, name: string): TrackMarker[] {
  return markers.map((m) => (m.id === id ? { ...m, name } : m));
}

/** Move a marker to a new position; returns the list re-sorted. Identity when
 * the marker isn't found or the position doesn't change. */
export function moveMarker(markers: TrackMarker[], id: string, atMs: number): TrackMarker[] {
  const cur = markers.find((m) => m.id === id);
  if (!cur) return markers;
  const at = Math.max(0, Math.round(atMs));
  if (at === cur.atMs) return markers;
  return sortMarkers(markers.map((m) => (m.id === id ? { ...m, atMs: at } : m)));
}

/**
 * Chapter navigation: the ms of the previous marker strictly before `fromMs`,
 * or the last marker when none is before it (so prev stops at the first
 * chapter instead of doing nothing). `null` when there are no markers.
 */
export function prevMarkerMs(markers: TrackMarker[], fromMs: number): number | null {
  if (markers.length === 0) return null;
  const sorted = sortMarkers(markers);
  let prev: number | null = null;
  for (const m of sorted) {
    if (m.atMs < fromMs) prev = m.atMs;
    else break;
  }
  return prev ?? sorted[0].atMs;
}

/**
 * Chapter navigation: the ms of the next marker strictly after `fromMs`, or the
 * last marker when none is after it (next stops at the final chapter). `null`
 * when there are no markers.
 */
export function nextMarkerMs(markers: TrackMarker[], fromMs: number): number | null {
  if (markers.length === 0) return null;
  const sorted = sortMarkers(markers);
  for (const m of sorted) if (m.atMs > fromMs) return m.atMs;
  return sorted[sorted.length - 1].atMs;
}

/**
 * Next free auto chapter name: start at `count + 1` and bump past any name the * `format` function would produce for an existing marker, so a delete/drag
 * never yields a duplicate. `format(n)` localizes the whole name (i18n-safe).
 */
export function nextChapterName(markers: TrackMarker[], format: (n: number) => string): string {
  const taken = new Set(markers.map((m) => m.name));
  let n = markers.length + 1;
  while (taken.has(format(n))) n += 1;
  return format(n);
}

