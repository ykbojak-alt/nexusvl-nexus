import { t } from "@/i18n";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { native } from "@/lib/bridge";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { DropdownMenu, type DropdownMenuItem } from "@/components/ui/dropdown-menu";
import { NumberInput } from "@/components/ui/number-input";
import { Select, type SelectOption } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { TextField } from "@/components/ui/text-field";
import { Icon, type HugeIcon } from "@/parts";
import { ContextMenu, type ContextMenuItem } from "@/components/ui/context-menu";
import {
  Add01Icon,
  ArrowDown01Icon,
  ArrowLeft02Icon,
  ArrowRight02Icon,
  ArrowUp01Icon,
  Activity01Icon,
  SparklesIcon,
  Cancel01Icon,
  CenterFocusIcon,
  ClipboardCopyIcon,
  ClipboardPasteIcon,
  Copy01Icon,
  Cursor01Icon,
  Delete02Icon,
  EyeIcon,
  Film01Icon,
  Flag01Icon,
  Folder01Icon,
  HandIcon,
  Image02Icon,
  Layout3RowIcon,
  LockIcon,
  Magnet01Icon,
  MusicNote01Icon,
  PencilEdit01Icon,
  PlayListAddIcon,
  PlusIcon,
  RedoIcon,
  RefreshIcon,
  ScissorIcon,
  TextFontIcon,
  UndoIcon,
  ViewOffSlashIcon,
  VolumeHighIcon,
  VolumeOffIcon,
  ZoomInAreaIcon,
  ZoomOutAreaIcon,
} from "@hugeicons/core-free-icons";
import {
  addLayer,
  adjacentPairAt,
  clipOutEndMs,
  clamp,
  clampView,
  followPlayhead,
  formatTimecode,
  fullView,
  MAX_CLIP_GAIN,
  MIN_CLIP_GAIN,
  MIN_VIEW_SPAN_MS,
  moveClipToLayer,
  moveLayer,
  nextNeighborStartMs,
  panView,
  rateStretchClip,
  removeLayer,
  renderLaneKind,
  reorderLayer,
  rippleMoveClip,
  rippleTrimEnd,
  rollEdit,
  setClipFade,
  setClipGain,
  snapMs,
  trimClip,
  viewMs,
  viewPct,
  zoomView,
  type ClipTransition,
  type ClipKey,
  type ClipKeyframeTrack,
  type TimelineView,
  type TransitionKind,
  type TrackClip,
  type TrackLayer,
  LAYER_KINDS,
  TRANSITION_KINDS,
  type TextClip,
  type CaptionStyle,
  type TextAlign,
  type TrackMarker,
  DEFAULT_CAPTION_STYLE,
} from "./tracks";
import { Filmstrip, Waveform } from "./clipMedia";
import { Dopesheet } from "./Dopesheet";
import { buildClipBadges, type BadgeState } from "./clipBadges";
import { byId } from "./effects/effects.data";
import { contentTickAt, outMsAtContentTick, keyframeTickAt, ticksToMs } from "./keyframes";
import { nextKeyAt, prevKeyAt } from "./keynav";

// Minimum visible span when zoomed in — 1 s keeps clips grabbable.
const MIN_SPAN_MS = MIN_VIEW_SPAN_MS;

/** Timeline tool mode (W-073-P2b, Concat select/razor/hand). Owned by Editor. */
export type TimelineTool = "select" | "split" | "pan";

// Volume-line / fade-knob drag scales: vertical px → value.
const GAIN_PX_PER_UNIT = 24; // 24 px drag = 1.0 gain (range 0..2)
const FADE_PX_PER_SEC = 10; // 10 px drag = 1 s of fade
// Media-bin → timeline HTML5 drag payload (Concat `media:{id}` analogue).
export const MEDIA_DRAG_MIME = "application/x-nexusvl-media";

// Resolve the layer id under a screen point (for cross-track clip drops). The
// lane carries data-layer-id; walk up from the hit element to find it.
function laneLayerIdAt(clientX: number, clientY: number): string | null {
  const el = document.elementFromPoint(clientX, clientY);
  if (!el) return null;
  const lane = (el as HTMLElement).closest<HTMLElement>("[data-layer-id]");
  return lane?.dataset.layerId ?? null;
}

function formatMs(ms: number): string {
  const total = Math.max(0, Math.round(ms / 1000));
  const m = Math.floor(total / 60);
  const s = total % 60;
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

function kindIcon(kind: TrackLayer["kind"]): HugeIcon {
  if (kind === "audio") return MusicNote01Icon;
  if (kind === "image") return Image02Icon;
  if (kind === "text") return TextFontIcon;
  return Film01Icon;
}

function kindLabel(kind: TrackLayer["kind"]): "Video" | "Image" | "Audio" | "Text" {
  if (kind === "audio") return "Audio";
  if (kind === "image") return "Image";
  if (kind === "text") return "Text";
  return "Video";
}

function laneSizeLabel(size: TrackLayer["size"]): string {
  if (size === "small") return t("Small");
  if (size === "medium") return t("Medium");
  if (size === "large") return t("Large");
  return t("Auto height");
}

// ---------------------------------------------------------------------------
// W-070 E4 (frontend half): multi-track Tracks panel over the v2 `layers[]`
// model (crates/nexusvl-editor-engine schemaVersion 2). Add / remove / reorder
// / enable / lock and clip trimming live in React state; the caller persists
// via `recorder_project_layers_save` (backend `131ec21`). Drag uses pointer
// events — no dnd dependency.
// ---------------------------------------------------------------------------

type Change = (next: TrackLayer[], transient?: boolean) => void;

export function TracksPanel({
  projectId,
  layers,
  selectedId,
  selectedClipId,
  selectedClipIds,
  durationMs,
  playheadMs,
  fps,
  follow,
  dirty,
  saving,
  canUndo,
  canRedo,
  onSelect,
  onSelectClip,
  onSelectClips,
  onChange,
  onSeek,
  onSave,
  onAddClip,
  onAddFromLibrary,
  onDeleteClip,
  onSplitClip,
  onDuplicateClip,
  onNudgeClip,
  onDetachAudio,
  onCopyAttrs,
  onPasteAttrs,
  canPasteAttrs,
  onDropFile,
  onDropMedia,
  onUndo,
  onRedo,
  onEndDrag,
  onCancelDrag,
  onRelinkClip,
  onAddTextClip,
  markers,
  onAddMarker,
  onAddMarkerAt,
  onMoveMarker,
  onEndMarkerDrag,
  onCancelMarkerDrag,
  onDetectScenes,
  sceneDetecting,
  onDetectSilences,
  silenceDetecting,
  onDeleteMarker,
  onSeekMarker,
  onRenameMarker,
  tool,
  onToolChange,
  snapEnabled: snapProp,
  onSnapChange,
  previewAxis,
  onPreviewAxisChange,
  onHoverTime,
  viewControlsRef,
}: {
  projectId: string;
  layers: TrackLayer[];
  selectedId: string | null;
  selectedClipId: string | null;
  /** All selected clip ids (marquee / shift-select); primary = selectedClipId. */
  selectedClipIds: string[];
  durationMs: number;
  playheadMs: number;
  /** Output fps for the HH:MM:SS:FF timecode readout. */
  fps: number;
  /** When true the viewport follows the playhead during playback (auto-scroll). */
  follow: boolean;
  dirty: boolean;
  saving: boolean;
  canUndo: boolean;
  canRedo: boolean;
  onSelect: (id: string) => void;
  onSelectClip: (clipId: string | null, additive?: boolean) => void;
  /** Replace the whole multi-selection (marquee / Ctrl+A). */
  onSelectClips: (clipIds: string[]) => void;
  onChange: Change;
  onSeek: (ms: number) => void;
  onSave: () => void;
  onAddClip: (layerId?: string) => void;
  onAddFromLibrary: () => void;
  onDeleteClip: (layerId: string, clipId: string) => void;
  onSplitClip: (layerId: string, clipId: string, atMs: number) => void;
  onDuplicateClip: (layerId: string, clipId: string) => void;
  onNudgeClip: (layerId: string, clipId: string, deltaMs: number) => void;
  onDetachAudio: (layerId: string, clipId: string) => void;
  /** W-070.27: copy a clip's attributes, or paste them onto the selected clip(s). */
  onCopyAttrs: (clipId: string) => void;
  onPasteAttrs: (clipIds: string[]) => void;
  /** True when an attributes clipboard is available (enables the paste entry). */
  canPasteAttrs: boolean;
  /** A file dragged from the OS onto the timeline; layerId is the drop lane (null = auto). */
  onDropFile: (path: string, layerId: string | null) => void;
  /** W-073 P2c: media-bin card dropped on the timeline (Concat `media:{id}`). */
  onDropMedia?: (payload: { path: string; kind: string; durMs: number }, layerId: string | null, atMs: number) => void;
  onUndo: () => void;
  onRedo: () => void;
  onEndDrag: () => void;
  onCancelDrag: () => void;
  onRelinkClip: (layerId: string, clipId: string, file: string) => void;
  onAddTextClip: () => void;
  markers: TrackMarker[];
  onAddMarker: () => void;
  /** Drop a marker at an exact position (double-click on empty ruler space). */
  onAddMarkerAt: (atMs: number) => void;
  /** Move a marker; `transient` batches a whole drag into one undo step. */
  onMoveMarker: (id: string, atMs: number, transient?: boolean) => void;
  onEndMarkerDrag: () => void;
  onCancelMarkerDrag: () => void;
  /** Scene-cut detection → appends "Scene N" markers (W-070.20). */
  onDetectScenes?: () => void;
  sceneDetecting?: boolean;
  /** W-070.20b: detect silence ranges → cut them from the timeline. */
  onDetectSilences?: () => void;
  silenceDetecting?: boolean;
  onDeleteMarker: (id: string) => void;
  onSeekMarker: (atMs: number) => void;
  onRenameMarker: (id: string, name: string) => void;
  /** W-073-P2b: active timeline tool (select / razor / pan). Owned by Editor. */
  tool: TimelineTool;
  onToolChange?: (tool: TimelineTool) => void;
  /** Snap toggle — controlled when both props are passed (Editor owns the N key). */
  snapEnabled?: boolean;
  onSnapChange?: (on: boolean) => void;
  /** W-073-P5d: Concat preview axis — monitor follows the pointer over lanes. */
  previewAxis?: boolean;
  onPreviewAxisChange?: (on: boolean) => void;
  /** Pointer time over the lanes (ms), null on leave — only fires when
   *  previewAxis is on. The Editor seeks the monitor, not the playhead. */
  onHoverTime?: (ms: number | null) => void;
  /** Imperative zoom-in/out for the Editor's Ctrl+= / Ctrl+- keys. */
  viewControlsRef?: { current: { zoomIn: () => void; zoomOut: () => void } | null };
}) {
  const rulerRef = useRef<HTMLDivElement>(null);
  // Drag bookkeeping: raw pointer ms at grab + the grabbed clip's original
  // start, so snapping applies to the *result*, not the delta.
  const dragRawBegin = useRef(0);
  const dragOrigStart = useRef(0);
  // Layer snapshot from the gesture start. Ripple helpers are absolute (recomputed
  // from this base each move), so a whole drag stays one undo step and repeated
  // moves never compound.
  const dragBaseLayer = useRef<TrackLayer | null>(null);
  // Live rate-stretch feedback: the speed being applied to the dragged clip's
  // right edge (Alt+drag). Null while not stretching.
  const [rateBadge, setRateBadge] = useState<{ clipId: string; speed: number } | null>(null);
  const [drag, setDrag] = useState<{ layerId: string; clipId: string; edge: "body" | "start" | "end" } | null>(null);
  // Snap ON/OFF (grid + playhead). Shift still bypasses it per-gesture.
  // Controlled from Editor when snapEnabled/onSnapChange are passed (N key).
  const [snapInner, setSnapInner] = useState(true);
  const snapEnabled = snapProp ?? snapInner;
  const setSnapEnabled = onSnapChange ?? setSnapInner;
  // Position (ms) of the last snap the drag landed on — drawn as a guide line
  // on the ruler so the snap is visible, not just felt. null = not snapped.
  const [snapLineMs, setSnapLineMs] = useState<number | null>(null);
  // Marker drag: the id being dragged plus the raw ms at grab (delta-based so a
  // small pointer jitter doesn't teleport the marker). null = no marker drag.
  const [markerDrag, setMarkerDrag] = useState<{ id: string } | null>(null);
  const markerDragRawBegin = useRef(0);
  const markerDragStartAt = useRef(0);
  // Roll edit (Ctrl+drag on a shared cut): the pair being rolled + grab geometry.
  const [rollDrag, setRollDrag] = useState<{ leftId: string; rightId: string; cutMs: number } | null>(null);
  const rollBaseLayer = useRef<TrackLayer | null>(null);
  const rollRawBegin = useRef(0);
  // Timeline viewport (zoom/pan). Default = the whole duration; ctrl+wheel zooms
  // around the cursor, drag on the ruler pans. Clamped to [MIN_SPAN, duration].
  const [view, setView] = useState<TimelineView>(() => fullView(durationMs));
  const viewRef = useRef(view);
  viewRef.current = view;
  // Ruler-pan bookkeeping (drag on the ruler scrolls instead of seeking).
  const panStart = useRef<{ x: number; startMs: number } | null>(null);
  // True while a pan actually moved; suppresses the seek-click that follows.
  const panMovedRef = useRef(false);
  // Track reorder via the label grip: id of the layer being dragged + hover target.
  const [reorderDrag, setReorderDrag] = useState<string | null>(null);
  // Marquee (rubber-band) multi-select over the lanes body: drag rect in client
  // coords while active; null = idle.
  const layersRef = useRef<HTMLDivElement>(null);
  const [marquee, setMarquee] = useState<{ x0: number; y0: number; x1: number; y1: number } | null>(null);
  const marqueeAdditiveRef = useRef(false);
  const marqueeBaseRef = useRef<string[]>([]);

  // Reset the viewport whenever the duration changes shape (new project/asset).
  useEffect(() => {
    setView((v) => clampView(v, durationMs, MIN_SPAN_MS));
  }, [durationMs]);

  // Auto-scroll: while playback drives the playhead, pan the view so it stays
  // on screen (only when zoomed in — a full-duration view needs no scrolling).
  useEffect(() => {
    if (!follow) return;
    setView((v) => (v.spanMs >= durationMs - 0.5 ? v : followPlayhead(v, playheadMs, durationMs, MIN_SPAN_MS)));
  }, [follow, playheadMs, durationMs]);

  // OS drag-drop (native only): a file dragged onto the timeline becomes a clip.
  // Tauri reports drop points in physical pixels; convert to CSS and find the
  // lane under the cursor, else let the editor pick a matching layer.
  useEffect(() => {
    if (!native) return;
    let un: (() => void) | undefined;
    let dead = false;
    getCurrentWebview()
      .onDragDropEvent((event) => {
        if (event.payload.type !== "drop") return;
        const paths = event.payload.paths;
        if (!paths.length) return;
        const pos = event.payload.position;
        const dpr = window.devicePixelRatio || 1;
        const lane = laneLayerIdAt(pos.x / dpr, pos.y / dpr);
        onDropFile(paths[0], lane);
      })
      .then((u) => {
        if (dead) u();
        else un = u;
      })
      .catch(() => {
        /* older webview without drag-drop — ignore */
      });
    return () => {
      dead = true;
      un?.();
    };
  }, [onDropFile]);

  // Marquee multi-select: pointer-down on empty lane space starts a rubber-band;
  // move sizes it, up selects every clip whose DOM rect intersects. Shift keeps
  // the existing selection (additive), plain click clears. Esc cancels.
  const beginMarquee = (e: React.PointerEvent) => {
    if (e.button !== 0) return;
    // Pan tool: empty-lane press scrolls the viewport (same machinery as the
    // ruler pan — panStart is consumed by the window-level move/up effect).
    if (tool === "pan") {
      panMovedRef.current = false;
      panStart.current = { x: e.clientX, startMs: viewRef.current.startMs };
      return;
    }
    // Razor mode: clicks off a clip do nothing (no marquee, no seek).
    if (tool !== "select") return;
    // Only on empty space — a press that landed on a clip/label/handle is theirs.
    if ((e.target as HTMLElement).closest(".cp-editor-tracks-clip, .cp-editor-tracks-label")) return;
    marqueeAdditiveRef.current = e.shiftKey;
    marqueeBaseRef.current = e.shiftKey ? selectedClipIds.slice() : [];
    setMarquee({ x0: e.clientX, y0: e.clientY, x1: e.clientX, y1: e.clientY });
  };
  useEffect(() => {
    if (!marquee) return;
    const onMove = (e: PointerEvent) => {
      setMarquee((m) => (m ? { ...m, x1: e.clientX, y1: e.clientY } : m));
    };
    const finish = (e: PointerEvent) => {
      const host = layersRef.current;
      setMarquee(null);
      if (!host) return;
      // Selection rect in viewport space → intersect each clip's DOM rect.
      const left = Math.min(marquee.x0, e.clientX);
      const top = Math.min(marquee.y0, e.clientY);
      const right = Math.max(marquee.x0, e.clientX);
      const bottom = Math.max(marquee.y0, e.clientY);
      const tiny = right - left < 3 && bottom - top < 3;
      const picked: string[] = [];
      if (!tiny) {
        for (const el of host.querySelectorAll<HTMLElement>(".cp-editor-tracks-clip")) {
          const r = el.getBoundingClientRect();
          if (r.right >= left && r.left <= right && r.bottom >= top && r.top <= bottom) {
            const id = el.dataset.clipId;
            if (id) picked.push(id);
          }
        }
      }
      const merged = marqueeAdditiveRef.current
        ? Array.from(new Set([...marqueeBaseRef.current, ...picked]))
        : picked;
      onSelectClips(merged);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      setMarquee(null);
      onSelectClips(marqueeAdditiveRef.current ? marqueeBaseRef.current : []);
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", finish, { once: true });
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", finish);
      window.removeEventListener("keydown", onKey);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [marquee !== null, onSelectClips]);


  // UI shows the highest-priority layer at the top = reverse of the data array.
  const ordered = useMemo(() => layers.slice().reverse(), [layers]);

  const pctToMs = useCallback(
    (clientX: number): number => {
      const el = rulerRef.current;
      if (!el || durationMs <= 0) return 0;
      const rect = el.getBoundingClientRect();
      const pct = Math.min(1, Math.max(0, (clientX - rect.left) / rect.width));
      return Math.round(viewMs(viewRef.current, pct * 100));
    },
    [durationMs],
  );

  // Ctrl/Cmd + wheel zooms around the cursor; plain wheel pans. Both clamped.
  const onWheel = useCallback(
    (e: WheelEvent) => {
      if (durationMs <= 0) return;
      if (!e.ctrlKey && !e.metaKey) {
        // Pan with a trackpad / wheel when zoomed in.
        if (viewRef.current.spanMs >= durationMs) return;
        e.preventDefault();
        setView((v) => panView(v, (e.deltaY / 400) * v.spanMs, durationMs, MIN_SPAN_MS));
        return;
      }
      e.preventDefault();
      const el = rulerRef.current;
      if (!el) return;
      const rect = el.getBoundingClientRect();
      const pct = Math.min(1, Math.max(0, (e.clientX - rect.left) / rect.width));
      const anchorMs = viewMs(viewRef.current, pct * 100);
      const factor = e.deltaY < 0 ? 1.2 : 1 / 1.2;
      setView((v) => zoomView(v, factor, anchorMs, durationMs, MIN_SPAN_MS));
    },
    [durationMs],
  );

  // non-passive so preventDefault can stop browser page zoom on ctrl+wheel.
  useEffect(() => {
    const el = rulerRef.current;
    if (!el) return;
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, [onWheel]);

  // Ruler pan: pointer-down starts a pan; move scrolls; up ends. A click that
  // didn't move seeks (handled on click with a moving guard).
  const beginPan = (e: React.PointerEvent) => {
    if (e.button !== 0) return;
    panMovedRef.current = false;
    panStart.current = { x: e.clientX, startMs: viewRef.current.startMs };
  };
  useEffect(() => {
    const onMove = (e: PointerEvent) => {
      const p = panStart.current;
      if (!p) return;
      const el = rulerRef.current;
      if (!el) return;
      const rect = el.getBoundingClientRect();
      if (rect.width <= 0) return;
      const movedPx = e.clientX - p.x;
      if (Math.abs(movedPx) < 3) return;
      panMovedRef.current = true;
      const perPx = viewRef.current.spanMs / rect.width;
      setView((v) => panView({ ...v, startMs: p.startMs - movedPx * perPx }, 0, durationMs, MIN_SPAN_MS));
    };
    const onUp = () => {
      panStart.current = null;
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
    };
  }, [durationMs]);

  useEffect(() => {
    if (!drag) return;
    // Collect snap targets: the playhead, every other clip's edges, and the
    // chapter markers. Plus the 100ms grid. Shift bypasses all of it.
    const targets: number[] = [Math.round(playheadMs)];
    for (const l of layers) {
      for (const c of l.clips) {
        if (c.id === drag.clipId) continue;
        targets.push(c.timelineStartMs, clipOutEndMs(c));
      }
    }
    for (const m of markers) targets.push(m.atMs);
    // Snap to the playhead (within 120ms), clip edges / markers, or the 100ms
    // grid, unless the gesture bypasses it (Shift) or the toggle is off. Returns
    // the snapped ms + whether a snap actually moved the raw value (guide line).
    const snap = (ms: number, bypass: boolean): { ms: number; snapped: boolean; at: number | null } => {
      if (bypass || !snapEnabled) return { ms: Math.round(ms), snapped: false, at: null };
      const nearest = snapMs(ms, { playheadMs, gridMs: 100, targets, thresholdMs: 120 });
      const moved = Math.abs(nearest - Math.round(ms)) > 0.5;
      return { ms: nearest, snapped: moved, at: moved ? nearest : null };
    };
    const onMove = (e: PointerEvent) => {
      const bypass = e.shiftKey;
      // Find the dragged clip wherever it currently lives (it may have already
      // crossed into another lane on an earlier move of this same gesture).
      let owner: TrackLayer | undefined;
      for (const l of layers) {
        if (l.clips.some((c) => c.id === drag.clipId)) {
          owner = l;
          break;
        }
      }
      if (!owner) return;
      const raw = pctToMs(e.clientX);
      const delta = raw - dragRawBegin.current;
      let guide: number | null = null;
      if (drag.edge === "body") {
        const r = snap(dragOrigStart.current + delta, bypass);
        // Ripple move: Alt-drag shifts the clip and everything after it on the
        // same layer by the same delta (base snapshot keeps it one undo step).
        if (e.altKey && dragBaseLayer.current && dragBaseLayer.current.id === owner.id) {
          const nextLayer = rippleMoveClip(dragBaseLayer.current, drag.clipId, r.ms);
          setSnapLineMs(r.snapped ? r.ms : null);
          onChange(
            layers.map((l) => (l.id === owner!.id ? nextLayer : l)),
            true,
          );
          return;
        }
        // Cross-track drop: if the pointer is over a different (compatible,
        // unlocked) lane, move there; otherwise stay in the current owner lane.
        const overId = laneLayerIdAt(e.clientX, e.clientY);
        const targetId = overId && overId !== owner.id ? overId : owner.id;
        const next = moveClipToLayer(layers, owner.id, drag.clipId, targetId, r.ms);
        setSnapLineMs(r.snapped ? r.ms : null);
        if (next.some((l, i) => l !== layers[i])) onChange(next, true);
        return;
      }
      const r = snap(raw, bypass);
      const base = dragBaseLayer.current;
      const onEnd = drag.edge === "end" && base && base.id === owner.id;
      // Alt on the right edge = rate-stretch (Premiere-style): keep the source
      // window fixed and change the clip's speed so its output span reaches the
      // pointer. Absolute from the gesture-start layer → one undo step.
      if (onEnd && e.altKey) {
        const nextLayer = rateStretchClip(base!, drag.clipId, r.ms);
        const stretched = nextLayer.clips.find((c) => c.id === drag.clipId);
        setRateBadge(stretched ? { clipId: drag.clipId, speed: stretched.speed } : null);
        setSnapLineMs(r.snapped ? r.ms : null);
        onChange(
          layers.map((l) => (l.id === owner!.id ? nextLayer : l)),
          true,
        );
        return;
      }
      // Right-edge ripple trim: when the trimmed end runs into the following
      // clip, pull/push the followers instead of overlapping. Always computed
      // from the gesture-start layer so it stays one undo step.
      const collides = onEnd ? (nextNeighborStartMs(base!, drag.clipId) ?? Infinity) < r.ms : false;
      let nextLayer: TrackLayer;
      if (onEnd && collides) {
        nextLayer = rippleTrimEnd(base!, drag.clipId, r.ms, { durationMs });
      } else {
        nextLayer = trimClip(owner, drag.clipId, drag.edge, r.ms, { durationMs });
      }
      setRateBadge(null);
      guide = r.snapped ? r.at : null;
      setSnapLineMs(guide);
      // Transient: the whole gesture becomes one undo step (committed on up).
      onChange(
        layers.map((l) => (l.id === owner!.id ? nextLayer : l)),
        true,
      );
    };
    const onUp = () => {
      setDrag(null);
      setSnapLineMs(null);
      setRateBadge(null);
      dragBaseLayer.current = null;
      onEndDrag();
    };
    // ESC cancels: the parent's undo-snapshot machinery drops the transient
    // gesture without committing it (we just end the drag without a pointerup).
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      setDrag(null);
      setSnapLineMs(null);
      setRateBadge(null);
      dragBaseLayer.current = null;
      onCancelDrag();
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp, { once: true });
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("keydown", onKey);
    };
  }, [drag, layers, durationMs, pctToMs, onChange, playheadMs, onEndDrag, onCancelDrag, snapEnabled, markers]);

  // Marker drag on the ruler: drag its flag to reposition atMs. Snap to the
  // playhead / other markers / clips / the 100ms grid (Shift bypasses), clamped
  // ≥ 0. Delta-based from the grab position; `startAt` is frozen at grab so the
  // effect restarting on each marker update (markers is a dep) can't compound.
  useEffect(() => {
    if (!markerDrag) return;
    const dragId = markerDrag.id;
    const startAt = markerDragStartAt.current;
    const targets: number[] = [Math.round(playheadMs)];
    for (const m of markers) if (m.id !== dragId) targets.push(m.atMs);
    for (const l of layers) for (const c of l.clips) targets.push(c.timelineStartMs, clipOutEndMs(c));
    const onMove = (e: PointerEvent) => {
      const raw = pctToMs(e.clientX);
      const next = startAt + (raw - markerDragRawBegin.current);
      const snapped =
        e.shiftKey || !snapEnabled
          ? Math.max(0, Math.round(next))
          : snapMs(next, { playheadMs, gridMs: 100, targets, thresholdMs: 120 });
      setSnapLineMs(snapped !== Math.round(next) ? snapped : null);
      onMoveMarker(dragId, Math.max(0, snapped), true);
    };
    const onUp = () => {
      setMarkerDrag(null);
      setSnapLineMs(null);
      onEndMarkerDrag();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      setMarkerDrag(null);
      setSnapLineMs(null);
      onCancelMarkerDrag();
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp, { once: true });
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("keydown", onKey);
    };
  }, [markerDrag, markers, layers, playheadMs, pctToMs, snapEnabled, onMoveMarker, onEndMarkerDrag, onCancelMarkerDrag]);

  const beginMarkerDrag = (e: React.PointerEvent, id: string, atMs: number) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    markerDragRawBegin.current = pctToMs(e.clientX);
    markerDragStartAt.current = atMs;
    setMarkerDrag({ id });
  };

  // Roll edit (Ctrl+drag on a shared cut): the cut between two adjacent clips
  // moves, left's out and right's in shift together, the outer edges stay put.
  // Snap to playhead / other cuts / grid; one undo step via the base snapshot.
  useEffect(() => {
    if (!rollDrag) return;
    const { leftId, rightId } = rollDrag;
    const targets: number[] = [Math.round(playheadMs)];
    for (const l of layers) for (const c of l.clips) targets.push(c.timelineStartMs, clipOutEndMs(c));
    for (const m of markers) targets.push(m.atMs);
    const onMove = (e: PointerEvent) => {
      const base = rollBaseLayer.current;
      if (!base) return;
      const raw = pctToMs(e.clientX);
      const target = rollDrag.cutMs + (raw - rollRawBegin.current);
      const snapped =
        e.shiftKey || !snapEnabled
          ? Math.round(target)
          : snapMs(target, { playheadMs, gridMs: 100, targets, thresholdMs: 120 });
      setSnapLineMs(snapped !== Math.round(target) ? snapped : null);
      // Roll with a large min span so both clips keep material (100ms).
      const nextLayer = rollEdit(base, leftId, rightId, snapped, { minSpanMs: 100 });
      onChange(
        layers.map((l) => (l.id === base.id ? nextLayer : l)),
        true,
      );
    };
    const onUp = () => {
      setRollDrag(null);
      setSnapLineMs(null);
      rollBaseLayer.current = null;
      onEndDrag();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      setRollDrag(null);
      setSnapLineMs(null);
      rollBaseLayer.current = null;
      onCancelDrag();
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp, { once: true });
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("keydown", onKey);
    };
  }, [rollDrag, layers, markers, playheadMs, pctToMs, snapEnabled, onChange, onEndDrag, onCancelDrag]);

  // Arm a roll edit on Ctrl+pointerdown near a shared clip boundary. Runs in the
  // capture phase on the lane so it pre-empts the clip's own trim/move drag;
  // returns whether it took the gesture. TOL_PX is the grab tolerance.
  const ROLL_TOL_PX = 8;
  const tryArmRoll = (e: React.PointerEvent, layerId: string): boolean => {
    if (e.button !== 0 || !(e.ctrlKey || e.metaKey)) return false;
    const layer = layers.find((l) => l.id === layerId);
    if (!layer || layer.locked) return false;
    // Convert the pointer x to ms, then find a shared cut within the px tolerance.
    const rect = rulerRef.current?.getBoundingClientRect();
    if (!rect || rect.width <= 0) return false;
    const pxPerMs = rect.width / Math.max(1, viewRef.current.spanMs);
    const tolMs = ROLL_TOL_PX / Math.max(pxPerMs, Number.EPSILON);
    const pair = adjacentPairAt(layer, pctToMs(e.clientX), tolMs);
    if (!pair) return false;
    e.preventDefault();
    e.stopPropagation();
    rollBaseLayer.current = { ...layer };
    rollRawBegin.current = pctToMs(e.clientX);
    setRollDrag(pair);
    return true;
  };

  // Expose zoom in/out to the Editor's Ctrl+= / Ctrl+- keys. Re-assigned every
  // render so the closures always see fresh playhead/duration.
  useEffect(() => {
    if (!viewControlsRef) return;
    viewControlsRef.current = {
      zoomIn: () => setView((v) => zoomView(v, 1.5, playheadMs, durationMs, MIN_SPAN_MS)),
      zoomOut: () => setView((v) => zoomView(v, 1 / 1.5, playheadMs, durationMs, MIN_SPAN_MS)),
    };
  });

  // Volume-line / fade-knob drag (W-073-P2b): grab geometry frozen at pointer-
  // down; each move recomputes an ABSOLUTE value (gain 0..2, fade ms) from the
  // drag delta and applies it transiently — one undo step per gesture.
  type FxKind = "gain" | "fadeIn" | "fadeOut";
  const [fxDrag, setFxDrag] = useState<{
    layerId: string;
    clipId: string;
    kind: FxKind;
    startY: number;
    base: number;
  } | null>(null);

  const beginFxDrag = (e: React.PointerEvent, layerId: string, clipId: string, kind: FxKind) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    const layer = layers.find((l) => l.id === layerId);
    const clip = layer?.clips.find((c) => c.id === clipId);
    if (!layer || layer.locked || !clip) return;
    const base =
      kind === "gain"
        ? clip.volume ?? 1
        : kind === "fadeIn"
          ? clip.fadeInMs
          : clip.fadeOutMs;
    setFxDrag({ layerId, clipId, kind, startY: e.clientY, base });
  };

  useEffect(() => {
    if (!fxDrag) return;
    const onMove = (e: PointerEvent) => {
      const layer = layers.find((l) => l.id === fxDrag.layerId);
      const clip = layer?.clips.find((c) => c.id === fxDrag.clipId);
      if (!layer || !clip) return;
      const dy = fxDrag.startY - e.clientY;
      let nextLayer = layer;
      if (fxDrag.kind === "gain") {
        const gain = clamp(
          fxDrag.base + dy / GAIN_PX_PER_UNIT,
          MIN_CLIP_GAIN,
          MAX_CLIP_GAIN,
        );
        nextLayer = setClipGain(layer, fxDrag.clipId, gain);
      } else {
        const ms = Math.max(
          0,
          fxDrag.base + (dy / FADE_PX_PER_SEC) * 1000,
        );
        nextLayer = setClipFade(
          layer,
          fxDrag.clipId,
          fxDrag.kind === "fadeIn" ? "in" : "out",
          ms,
        );
      }
      if (nextLayer !== layer) {
        onChange(
          layers.map((l) => (l.id === layer.id ? nextLayer : l)),
          true,
        );
      }
    };
    const onUp = () => {
      setFxDrag(null);
      onEndDrag();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      setFxDrag(null);
      onCancelDrag();
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp, { once: true });
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("keydown", onKey);
    };
  }, [fxDrag, layers, onChange, onEndDrag, onCancelDrag]);

  const beginDrag = (e: React.PointerEvent, layerId: string, clipId: string, edge: "body" | "start" | "end") => {
    e.preventDefault();
    e.stopPropagation();
    // Pan tool: any press on a clip scrolls the viewport instead of editing.
    if (tool === "pan") {
      panMovedRef.current = false;
      panStart.current = { x: e.clientX, startMs: viewRef.current.startMs };
      return;
    }
    // Razor tool: a body click splits the clip AT the click point (Concat
    // `split-at`); edge handles keep their trim meaning.
    if (tool === "split" && edge === "body") {
      onSelectClip(clipId, e.shiftKey);
      onSplitClip(layerId, clipId, pctToMs(e.clientX));
      return;
    }
    // Shift-click (or shift-press on a handle) adds to the selection (W-070.19).
    const additive = e.shiftKey;
    const layer = layers.find((l) => l.id === layerId);
    // A locked track is read-only: no move, no edge trim (F-D2).
    if (layer?.locked) {
      onSelectClip(clipId, additive);
      return;
    }
    onSelectClip(clipId, additive);
    dragRawBegin.current = pctToMs(e.clientX);
    const clip = layer?.clips.find((c) => c.id === clipId);
    dragOrigStart.current = clip?.timelineStartMs ?? dragRawBegin.current;
    // Snapshot the owner layer at grab: ripple helpers recompute from here.
    dragBaseLayer.current = layer ? { ...layer } : null;
    setDrag({ layerId, clipId, edge });
  };

  const addTrack = useCallback(
    (kind: TrackLayer["kind"]) => {
      const base = t(kind === "audio" ? "Audio track" : kind === "image" ? "Image track" : "Video track");
      const taken = layers.map((l) => l.name);
      let name = base;
      let n = 2;
      while (taken.includes(name)) name = `${base} ${n++}`;
      const next = addLayer(layers, kind, name);
      onChange(next);
      onSelect(next[next.length - 1].id);
    },
    [layers, onChange, onSelect],
  );

  const toggleEnabled = (id: string) =>
    onChange(layers.map((l) => (l.id === id ? { ...l, enabled: !l.enabled } : l)));
  const toggleLocked = (id: string) =>
    onChange(layers.map((l) => (l.id === id ? { ...l, locked: !l.locked } : l)));
  // W-073-P2b lane chrome: speaker = lane mute (silences every clip's audio),
  // size = row-height hint (auto|small|medium|large). Both persist via
  // layers_save like the rest of the layer record.
  const toggleMuted = (id: string) =>
    onChange(layers.map((l) => (l.id === id ? { ...l, muted: !l.muted } : l)));
  const setLayerSize = (id: string, size: TrackLayer["size"]) =>
    onChange(layers.map((l) => (l.id === id ? { ...l, size } : l)));
  const move = (id: string, dir: "up" | "down") => onChange(moveLayer(layers, id, dir));
  const remove = (id: string) => onChange(removeLayer(layers, id));

  // Selected clip (across all layers) → for Split / Delete buttons.
  const selected = useMemo(() => {
    if (!selectedClipId) return null;
    for (const l of layers) {
      const c = l.clips.find((x) => x.id === selectedClipId);
      if (c) return { layer: l, clip: c };
    }
    return null;
  }, [layers, selectedClipId]);

  // ---- W-074 P8: keyframe diamonds on the ruler (selected clip) ----
  // (t.param, tick) of the key opened in the edit panel; cleared when the
  // selection moves to another clip so a stale diamond can't be edited.
  const [selKey, setSelKey] = useState<{ param: string; at: number } | null>(null);
  useEffect(() => {
    setSelKey(null);
  }, [selectedClipId]);
  const selKeyState = useMemo(() => {
    if (!selected || !selKey) return null;
    const track = (selected.clip.keyframes ?? []).find((tr) => tr.param === selKey.param);
    const index = track?.keys?.findIndex((k) => k.at === selKey.at) ?? -1;
    if (!track || index < 0) return null;
    const key = track.keys![index];
    return { param: track.param, index, at: key.at, value: key.value, easing: key.easing };
  }, [selected, selKey]);
  // Write a keyframe value: replace that param's key list on the clip and hand
  // the whole layer array to onChange (the P8 rule: edit writes clip.keyframes).
  const setKeyframeValue = useCallback(
    (param: string, index: number, value: number) => {
      if (!selected) return;
      const clip = selected.clip;
      const tracks = clip.keyframes ?? [];
      const nextTracks = tracks.map((tr) =>
        tr.param === param
          ? { ...tr, keys: (tr.keys ?? []).map((k, i) => (i === index ? { ...k, value } : k)) }
          : tr,
      );
      onChange(
        layers.map((l) =>
          l.id === selected.layer.id
            ? { ...l, clips: l.clips.map((c) => (c.id === clip.id ? { ...c, keyframes: nextTracks } : c)) }
            : l,
        ),
      );
    },
    [selected, layers, onChange],
  );
  // Rewrite one param's key list (move/delete share it): re-keys by contact,
  // keeps other tracks and other clips untouched, hands the layer array to
  // onChange. `transient` batches a drag into one undo step.
  const mapKeyframes = useCallback(
    (param: string, fn: (keys: ClipKey[]) => ClipKey[], transient = false) => {
      if (!selected) return;
      const clip = selected.clip;
      const tracks = clip.keyframes ?? [];
      const nextTracks = tracks.map((tr) => (tr.param === param ? { ...tr, keys: fn(tr.keys ?? []) } : tr));
      onChange(
        layers.map((l) =>
          l.id === selected.layer.id
            ? { ...l, clips: l.clips.map((c) => (c.id === clip.id ? { ...c, keyframes: nextTracks } : c)) }
            : l,
        ),
        transient,
      );
    },
    [selected, layers, onChange],
  );
  const removeKeyframe = useCallback(
    (param: string, at: number) => {
      mapKeyframes(param, (keys) => keys.filter((k) => k.at !== at));
      setSelKey(null);
    },
    [mapKeyframes],
  );
  // W-075 P2B: the dopesheet hands a whole new track list per discrete edit
  // (drag commits once on pointer-up; add/remove are single calls). Write it to
  // the selected clip and hand `onChange` WITHOUT transient — a non-transient
  // change is exactly ONE undo step (Editor.changeLayers commits the baseline),
  // so Ctrl+Z reverts a whole dopesheet edit, same as any other discrete edit.
  const writeKeyframes = useCallback(
    (next: ClipKeyframeTrack[]) => {
      if (!selected) return;
      const clip = selected.clip;
      onChange(
        layers.map((l) =>
          l.id === selected.layer.id
            ? { ...l, clips: l.clips.map((c) => (c.id === clip.id ? { ...c, keyframes: next } : c)) }
            : l,
        ),
      );
    },
    [selected, layers, onChange],
  );
  // W-075 P6: jump the playhead to the prev/next key of the selected clip. If a
  // key/param is selected, navigate that track; otherwise navigate every track
  // (keys live in source ticks → convert to timeline ms with the bridge).
  const keyNavContext = useMemo(() => {
    if (!selected) return { tracks: [] as ClipKeyframeTrack[] };
    const all = selected.clip.keyframes ?? [];
    const tracks = selKey ? all.filter((tr) => tr.param === selKey.param) : all;
    return { tracks };
  }, [selected, selKey]);
  const keyNavHasKeys = keyNavContext.tracks.some((tr) => (tr.keys?.length ?? 0) > 0);
  const goToKey = useCallback(
    (dir: "prev" | "next") => {
      if (!selected) return;
      const fromTick = contentTickAt(selected.clip, playheadMs);
      const tick = dir === "next" ? nextKeyAt(keyNavContext.tracks, fromTick) : prevKeyAt(keyNavContext.tracks, fromTick);
      if (tick === null) return;
      onSeek(Math.round(outMsAtContentTick(selected.clip, tick)));
    },
    [selected, playheadMs, keyNavContext, onSeek],
  );
  // Drag state: which param is dragging, the key's CURRENT tick (advanced on
  // every move so the next write still finds it), and the live target output-ms.
  const [keyDrag, setKeyDrag] = useState<{ param: string } | null>(null);
  const [keyDragMs, setKeyDragMs] = useState<number | null>(null);
  const keyDragCur = useRef(0); // current content tick of the dragged key
  // Latest values the drag loop reads without re-subscribing every move.
  const kfLayersRef = useRef(layers);
  kfLayersRef.current = layers;
  const kfSelectedRef = useRef(selected);
  kfSelectedRef.current = selected;
  const kfSetSelKeyRef = useRef(setSelKey);
  kfSetSelKeyRef.current = setSelKey;

  useEffect(() => {
    if (!keyDrag) return;
    const { param } = keyDrag;
    // Move `param`'s key from `from` to `to` on the CURRENT layers, bypassing
    // the stale `selected` closure; returns whether it found the key.
    const moveKey = (from: number, to: number): boolean => {
      const sel = kfSelectedRef.current;
      if (!sel) return false;
      let found = false;
      const next = kfLayersRef.current.map((l) =>
        l.id === sel.layer.id
          ? {
              ...l,
              clips: l.clips.map((c) => {
                if (c.id !== sel.clip.id) return c;
                const tracks = c.keyframes ?? [];
                const nextTracks = tracks.map((tr) =>
                  tr.param === param
                    ? {
                        ...tr,
                        keys: (tr.keys ?? [])
                          .map((k) => {
                            if (k.at !== from) return k;
                            found = true;
                            return { ...k, at: to };
                          })
                          .sort((a, b) => a.at - b.at),
                      }
                    : tr,
                );
                return { ...c, keyframes: nextTracks };
              }),
            }
          : l,
      );
      if (found) onChange(next, true);
      return found;
    };
    // Snap-to-frame while snapping is on; Shift bypasses it. The write then maps
    // to a content tick clamped to the clip's range (keyframeTickAt).
    const onMove = (e: PointerEvent) => {
      const sel = kfSelectedRef.current;
      if (!sel) return;
      const raw = pctToMs(e.clientX);
      setKeyDragMs(raw);
      const nextAt = keyframeTickAt(sel.clip, raw, { snapToFrames: !e.shiftKey && snapEnabled, fps });
      if (nextAt === keyDragCur.current) return;
      if (moveKey(keyDragCur.current, nextAt)) {
        keyDragCur.current = nextAt;
        kfSetSelKeyRef.current({ param, at: nextAt });
      }
    };
    const onUp = () => {
      setKeyDrag(null);
      setKeyDragMs(null);
      onEndDrag();
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      setKeyDrag(null);
      setKeyDragMs(null);
      onCancelDrag();
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp, { once: true });
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("keydown", onKey);
    };
    // Deliberately NOT depending on layers/selected/mapKeyframes: the refs above
    // carry fresh state so the gesture never re-subscribes mid-drag.
  }, [keyDrag, pctToMs, snapEnabled, fps, onChange, onEndDrag, onCancelDrag]);

  const beginKeyDrag = (e: React.PointerEvent, param: string, at: number) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    keyDragCur.current = at;
    setSelKey({ param, at });
    setKeyDrag({ param });
  };

  // Split is valid only when the playhead sits inside the clip with ≥0.1s each side.
  const canSplit =
    !!selected &&
    !drag &&
    playheadMs - selected.clip.timelineStartMs >= 100 &&
    clipOutEndMs(selected.clip) - playheadMs >= 100;

  const ticks = useMemo(
    () => Array.from({ length: 9 }).map((_, i) => viewMs(view, (i / 8) * 100)),
    [view],
  );
  const playheadPct = viewPct(view, playheadMs);
  const zoomed = view.spanMs < durationMs - 0.5;

  const addItems: DropdownMenuItem[] = [
    { label: t("Video track"), icon: Film01Icon, onSelect: () => addTrack("video") },
    { label: t("Image track"), icon: Image02Icon, onSelect: () => addTrack("image") },
    { label: t("Audio track"), icon: MusicNote01Icon, onSelect: () => addTrack("audio") },
  ];
  const addClipItems: DropdownMenuItem[] = [
    { label: t("From file…"), icon: Folder01Icon, onSelect: () => onAddClip() },
    { label: t("From Library…"), icon: PlayListAddIcon, onSelect: onAddFromLibrary },
  ];

  return (
    <div className={`cp-editor-tracks is-tool-${tool}`}>
      <div className="cp-editor-tracks-head">
        <b>{t("Tracks")}</b>
        <div className="cp-editor-tracks-head-actions">
          <IconButton
            size="sm"
            variant="ghost"
            icon={UndoIcon}
            label={`${t("Undo")} (Ctrl+Z)`}
            disabled={!canUndo}
            onClick={onUndo}
          />
          <IconButton
            size="sm"
            variant="ghost"
            icon={RedoIcon}
            label={`${t("Redo")} (Ctrl+Shift+Z)`}
            disabled={!canRedo}
            onClick={onRedo}
          />
          <IconButton
            size="sm"
            variant={tool === "select" ? "secondary" : "ghost"}
            icon={Cursor01Icon}
            label={`${t("Select tool")} (V)`}
            pressed={tool === "select"}
            onClick={() => onToolChange?.("select")}
          />
          <IconButton
            size="sm"
            variant={tool === "split" ? "secondary" : "ghost"}
            icon={ScissorIcon}
            label={`${t("Split tool")} (B)`}
            pressed={tool === "split"}
            onClick={() => onToolChange?.("split")}
          />
          <IconButton
            size="sm"
            variant={tool === "pan" ? "secondary" : "ghost"}
            icon={HandIcon}
            label={t("Pan tool")}
            pressed={tool === "pan"}
            onClick={() => onToolChange?.("pan")}
          />
          <IconButton
            size="sm"
            variant={snapEnabled ? "secondary" : "ghost"}
            icon={Magnet01Icon}
            label={snapEnabled ? t("Snapping on") : t("Snapping off")}
            pressed={snapEnabled}
            onClick={() => setSnapEnabled(!snapEnabled)}
          />
          {onPreviewAxisChange ? (
            <IconButton
              size="sm"
              variant={previewAxis ? "secondary" : "ghost"}
              icon={CenterFocusIcon}
              label={previewAxis ? t("Preview axis on") : t("Preview axis off")}
              title={t("Preview axis: the monitor follows the pointer over the lanes")}
              pressed={!!previewAxis}
              onClick={() => onPreviewAxisChange(!previewAxis)}
            />
          ) : null}
          <IconButton
            size="sm"
            variant="ghost"
            icon={ZoomOutAreaIcon}
            label={t("Zoom out")}
            disabled={!zoomed}
            onClick={() => setView((v) => zoomView(v, 1 / 1.5, playheadMs, durationMs, MIN_SPAN_MS))}
          />
          <IconButton
            size="sm"
            variant="ghost"
            icon={ZoomInAreaIcon}
            label={t("Zoom in")}
            disabled={durationMs <= MIN_SPAN_MS}
            onClick={() => setView((v) => zoomView(v, 1.5, playheadMs, durationMs, MIN_SPAN_MS))}
          />
          {zoomed && (
            <IconButton
              size="sm"
              variant="ghost"
              icon={RefreshIcon}
              label={t("Fit to width")}
              onClick={() => setView(fullView(durationMs))}
            />
          )}
          <IconButton
            size="sm"
            variant="ghost"
            icon={ArrowLeft02Icon}
            label={t("Previous key")}
            disabled={!keyNavHasKeys}
            title={
              !selected
                ? t("Select a clip to navigate its keys")
                : !keyNavHasKeys
                  ? t("No keyframes on this clip")
                  : `${t("Previous key")} · ${selKey ? selKey.param : t("All parameters")}`
            }
            onClick={() => goToKey("prev")}
          />
          <IconButton
            size="sm"
            variant="ghost"
            icon={ArrowRight02Icon}
            label={t("Next key")}
            disabled={!keyNavHasKeys}
            title={
              !selected
                ? t("Select a clip to navigate its keys")
                : !keyNavHasKeys
                  ? t("No keyframes on this clip")
                  : `${t("Next key")} · ${selKey ? selKey.param : t("All parameters")}`
            }
            onClick={() => goToKey("next")}
          />
          <Button
            size="sm"
            variant="ghost"
            icon={<Icon icon={ScissorIcon} size={15} />}
            disabled={!canSplit}
            title={`${t("Split")} (S)`}
            onClick={() => selected && onSplitClip(selected.layer.id, selected.clip.id, playheadMs)}
          >
            {t("Split")}
          </Button>
          <Button
            size="sm"
            variant="ghost"
            icon={<Icon icon={TextFontIcon} size={15} />}
            onClick={onAddTextClip}
          >
            {t("Add text clip")}
          </Button>
          <Button
            size="sm"
            variant="ghost"
            icon={<Icon icon={Flag01Icon} size={15} />}
            onClick={onAddMarker}
          >
            {t("Add marker")}
          </Button>
          {onDetectScenes ? (
            <Button
              size="sm"
              variant="ghost"
              loading={sceneDetecting}
              disabled={sceneDetecting}
              icon={<Icon icon={Film01Icon} size={15} />}
              onClick={onDetectScenes}
            >
              {t("Detect scenes")}
            </Button>
          ) : null}
          {onDetectSilences ? (
            <Button
              size="sm"
              variant="ghost"
              loading={silenceDetecting}
              disabled={silenceDetecting}
              icon={<Icon icon={VolumeOffIcon} size={15} />}
              onClick={onDetectSilences}
            >
              {t("Detect silences")}
            </Button>
          ) : null}
          <Button
            size="sm"
            variant={dirty ? "primary" : "ghost"}
            loading={saving}
            disabled={saving || !dirty}
            onClick={onSave}
          >
            {dirty ? t("Save tracks") : t("Saved")}
          </Button>
          <DropdownMenu
            align="end"
            aria-label={t("Add clip")}
            items={addClipItems}
            trigger={({ triggerProps }) => (
              <Button size="sm" variant="ghost" icon={<Icon icon={PlusIcon} size={15} />} {...triggerProps}>
                {t("Add clip")}
              </Button>
            )}
          />
          <DropdownMenu
            align="end"
            aria-label={t("Add track")}
            items={addItems}
            trigger={({ triggerProps }) => (
              <Button size="sm" variant="ghost" icon={<Icon icon={PlayListAddIcon} size={15} />} {...triggerProps}>
                {t("Add track")}
              </Button>
            )}
          />
        </div>
      </div>

      <div
        className="cp-editor-tracks-body"
        onDragOver={(e) => {
          // HTML5 media-bin drag (application/x-nexusvl-media) — the native
          // OS-file path goes through Tauri's drag-drop, not these events.
          if (onDropMedia && e.dataTransfer.types.includes(MEDIA_DRAG_MIME)) {
            e.preventDefault();
            e.dataTransfer.dropEffect = "copy";
          }
        }}
        onDrop={(e) => {
          if (!onDropMedia) return;
          const raw = e.dataTransfer.getData(MEDIA_DRAG_MIME);
          if (!raw) return;
          e.preventDefault();
          try {
            const payload = JSON.parse(raw) as { path: string; kind: string; durMs: number };
            onDropMedia(payload, laneLayerIdAt(e.clientX, e.clientY), pctToMs(e.clientX));
          } catch {
            /* malformed payload — ignore */
          }
        }}
      >
        {/* Minimap (W-070.19): the whole timeline as a thin strip of clip blocks
            with the viewport window drawn over it. Only shown when zoomed in
            (full view needs no overview). Click/drag pans the viewport. */}
        {zoomed && (
          <div
            className="cp-editor-tracks-minimap"
            role="group"
            aria-label={t("Timeline overview")}
            onPointerDown={(e) => {
              const rect = e.currentTarget.getBoundingClientRect();
              if (rect.width <= 0) return;
              const frac = Math.min(1, Math.max(0, (e.clientX - rect.left) / rect.width));
              const center = frac * durationMs;
              setView((v) => clampView({ startMs: center - v.spanMs / 2, spanMs: v.spanMs }, durationMs, MIN_SPAN_MS));
            }}
          >
            {layers.flatMap((l) =>
              l.clips.map((c) => {
                const s = (c.timelineStartMs / Math.max(1, durationMs)) * 100;
                const e = (clipOutEndMs(c) / Math.max(1, durationMs)) * 100;
                return (
                  <span
                    key={c.id}
                    className="cp-editor-tracks-minimap-clip"
                    style={{ left: `${s}%`, width: `${Math.max(0.4, e - s)}%` }}
                  />
                );
              }),
            )}
            <span
              className="cp-editor-tracks-minimap-view"
              style={{
                left: `${(view.startMs / Math.max(1, durationMs)) * 100}%`,
                width: `${(view.spanMs / Math.max(1, durationMs)) * 100}%`,
              }}
            />
          </div>
        )}
        <div className="cp-editor-tracks-ruler-row">
          <div className="cp-editor-tracks-label-spacer">
            <span className="cp-editor-tracks-timecode" aria-label={t("Playhead position")}>
              {formatTimecode(playheadMs, fps)}
            </span>
          </div>
          <div
            className="cp-editor-tracks-ruler"
            ref={rulerRef}
            onPointerDown={beginPan}
            onClick={(e) => {
              // A pan (drag) ends with a click; don't seek when the view moved.
              if (!panMovedRef.current) {
                onSeek(pctToMs(e.clientX));
              }
              panMovedRef.current = false;
            }}
            onDoubleClick={(e) => {
              // Double-click empty ruler space drops a marker right there. A
              // double-click on a marker flag is that flag's own concern.
              if ((e.target as HTMLElement).closest(".cp-editor-tracks-marker-pin")) return;
              onAddMarkerAt(pctToMs(e.clientX));
            }}
            role="slider"
            tabIndex={0}
            aria-label={t("Playhead position")}
            aria-valuemin={0}
            aria-valuemax={Math.round(durationMs)}
            aria-valuenow={Math.round(playheadMs)}
            aria-valuetext={formatMs(playheadMs)}
            onKeyDown={(e) => {
              // ←/→ seek by 1% of the duration (1 s minimum); Home/End jump to
              // the ends. Keeps the ruler usable without a pointer. Stop
              // propagation so the editor's window-level preview frame-step
              // handler doesn't also fire.
              const stepMs = Math.max(1000, Math.round(durationMs / 100));
              if (e.key === "ArrowLeft") {
                e.preventDefault();
                e.stopPropagation();
                onSeek(Math.max(0, playheadMs - stepMs));
              } else if (e.key === "ArrowRight") {
                e.preventDefault();
                e.stopPropagation();
                onSeek(Math.min(durationMs, playheadMs + stepMs));
              } else if (e.key === "Home") {
                e.preventDefault();
                e.stopPropagation();
                onSeek(0);
              } else if (e.key === "End") {
                e.preventDefault();
                e.stopPropagation();
                onSeek(durationMs);
              }
            }}
          >
            {ticks.map((ms, i) => (
              <span key={i} className="cp-editor-tracks-tick" style={{ left: `${(i / 8) * 100}%` }}>
                {formatMs(ms)}
              </span>
            ))}
            {/* Chapter marker pins on the ruler: drag to reposition, click to
               seek, double-click the flag to rename (W-070.23). */}
            {markers.map((m) => (
              <span
                key={m.id}
                className={`cp-editor-tracks-marker-pin${markerDrag?.id === m.id ? " is-dragging" : ""}`}
                style={{ left: `${viewPct(view, m.atMs)}%` }}
                data-marker-id={m.id}
                title={`${m.name} · ${formatMs(m.atMs)}`}
                role="button"
                tabIndex={0}
                aria-label={`${t("Go to chapter")}: ${m.name} (${formatMs(m.atMs)})`}
                onPointerDown={(e) => beginMarkerDrag(e, m.id, m.atMs)}
                onClick={(e) => {
                  e.stopPropagation();
                  onSeekMarker(m.atMs);
                }}
                onDoubleClick={(e) => {
                  // Kills the ruler's add-marker double-click (it would also
                  // add/seek); the row's rename is reachable from the list.
                  e.stopPropagation();
                }}
                onKeyDown={(e) => {
                  if (e.key === "Enter" || e.key === " ") {
                    e.preventDefault();
                    e.stopPropagation();
                    onSeekMarker(m.atMs);
                  }
                }}
              >
                <Icon icon={Flag01Icon} size={12} className="cp-editor-tracks-marker-flag" />
              </span>
            ))}
            {/* Keyframe diamonds for the selected clip: one per key on each
               param track, positioned by the inverse content→output bridge. */}
            {selected &&
              (selected.clip.keyframes ?? []).flatMap((tr) =>
                (tr.keys ?? []).map((k) => {
                  const isDragging = keyDrag?.param === tr.param && selKey?.param === tr.param && selKey.at === k.at;
                  const out = isDragging && keyDragMs !== null
                    ? keyDragMs
                    : outMsAtContentTick(selected.clip, k.at);
                  const isSel = selKey?.param === tr.param && selKey.at === k.at;
                  const easing = k.easing?.type ?? "linear";
                  const timeLabel = formatMs(Math.round(out));
                  return (
                    <span
                      key={`${tr.param}@${k.at}`}
                      className={`cp-editor-tracks-keyframe${isSel ? " is-selected" : ""}${isDragging ? " is-dragging" : ""}`}
                      style={{ left: `${viewPct(view, out)}%` }}
                      data-param={tr.param}
                      data-at={k.at}
                      title={`${tr.param} · ${k.value} · ${easing}${isDragging ? ` · ${timeLabel}` : ""}`}
                      role="button"
                      tabIndex={0}
                      aria-label={`${t("Keyframe")}: ${tr.param} ${k.value} (${easing})`}
                      onPointerDown={(e) => beginKeyDrag(e, tr.param, k.at)}
                      onContextMenu={(e) => {
                        // Right-click deletes the key (P14).
                        e.preventDefault();
                        e.stopPropagation();
                        removeKeyframe(tr.param, k.at);
                      }}
                      onKeyDown={(e) => {
                        if (e.key === "Enter" || e.key === " ") {
                          e.preventDefault();
                          e.stopPropagation();
                          setSelKey({ param: tr.param, at: k.at });
                        } else if ((e.key === "Delete" || e.key === "Backspace") && isSel) {
                          e.preventDefault();
                          e.stopPropagation();
                          removeKeyframe(tr.param, k.at);
                        }
                      }}
                    />
                  );
                }),
              )}
            {/* Snap guide: a thin accent line at the snapped boundary while a
               drag is in flight (see `snapLineMs`). */}
            {(drag || markerDrag) && snapLineMs !== null && (
              <span className="cp-editor-tracks-snap-line" style={{ left: `${viewPct(view, snapLineMs)}%` }} />
            )}
          </div>
          {/* Matches the per-row VU column so ruler ticks align with lanes. */}
          <div className="cp-editor-tracks-vu" aria-hidden="true" />
        </div>

        {/* W-075 P1/P2B: dopesheet under the ruler, sharing the same `view` so
           its diamonds line up with the ruler's to the pixel; live editing
           writes the clip's keyframes in one undo step. */}
        <Dopesheet
          clip={selected?.clip ?? null}
          outEndMs={selected ? clipOutEndMs(selected.clip) : 0}
          view={view}
          selectedKey={selKey}
          onSelectKey={(k) => setSelKey(k)}
          onEditKeyframes={writeKeyframes}
          fps={fps}
          snapEnabled={snapEnabled}
        />

        <div className="cp-editor-tracks-layers" ref={layersRef} onPointerDown={beginMarquee}>
          {drag && snapLineMs !== null && (
            <span
              className="cp-editor-tracks-snap-line cp-editor-tracks-snap-line-full"
              style={{ left: `calc(var(--cp-trk-label-w) + (100% - var(--cp-trk-label-w) - 18px) * ${viewPct(view, snapLineMs) / 100})` }}
            />
          )}
          {marquee && (
            <span
              className="cp-editor-tracks-marquee"
              style={{
                position: "fixed",
                left: Math.min(marquee.x0, marquee.x1),
                top: Math.min(marquee.y0, marquee.y1),
                width: Math.abs(marquee.x1 - marquee.x0),
                height: Math.abs(marquee.y1 - marquee.y0),
              }}
            />
          )}
          {ordered.length === 0 ? (
            <div className="cp-editor-tracks-empty">{t("No extra tracks yet")}</div>
          ) : (
            ordered.map((layer, uiIdx) => (
              <div
                key={layer.id}
                className={`cp-editor-tracks-row${layer.id === selectedId ? " is-selected" : ""}${layer.enabled ? "" : " is-disabled"}${layer.muted ? " is-muted" : ""}${layer.size !== "auto" ? ` is-size-${layer.size}` : ""}${reorderDrag === layer.id ? " is-dragging" : ""}`}
                onClick={() => onSelect(layer.id)}
                role="group"
                aria-label={layer.name || t("Untitled track")}
                onDragOver={(e) => {
                  // Only accept a sibling track drag; reorder live as you hover.
                  // Transient (F-6): hovering many rows must not push one undo
                  // entry per move — a single commit lands on drag-end.
                  if (!reorderDrag || reorderDrag === layer.id) return;
                  e.preventDefault();
                  const toIndex = layers.length - 1 - uiIdx;
                  const next = reorderLayer(layers, reorderDrag, toIndex);
                  if (next.some((l, i) => l !== layers[i])) onChange(next, true);
                }}
              >
                <div
                  className="cp-editor-tracks-label"
                  draggable
                  onDragStart={(e) => {
                    setReorderDrag(layer.id);
                    e.dataTransfer.effectAllowed = "move";
                  }}
                  onDragEnd={() => {
                    // Commit the transient hover-reorder as one undo step (F-6).
                    setReorderDrag(null);
                    onEndDrag();
                  }}
                >
                  <IconButton
                    size="sm"
                    variant="ghost"
                    icon={layer.enabled ? EyeIcon : ViewOffSlashIcon}
                    label={layer.enabled ? t("Hide track") : t("Show track")}
                    pressed={!layer.enabled}
                    onClick={(e) => {
                      e.stopPropagation();
                      toggleEnabled(layer.id);
                    }}
                  />
                  <span className="cp-editor-tracks-kind" title={t(kindLabel(layer.kind))}>
                    <Icon icon={kindIcon(layer.kind)} size={15} />
                  </span>
                  <span className="cp-editor-tracks-name" title={layer.name}>
                    {layer.name || t("Untitled track")}
                  </span>
                  <div className="cp-editor-tracks-row-btns">
                    <IconButton
                      size="sm"
                      variant="ghost"
                      icon={Add01Icon}
                      label={t("Add clip")}
                      disabled={layer.locked}
                      onClick={(e) => {
                        e.stopPropagation();
                        onAddClip(layer.id);
                      }}
                    />
                    <IconButton
                      size="sm"
                      variant="ghost"
                      icon={layer.muted ? VolumeOffIcon : VolumeHighIcon}
                      label={layer.muted ? t("Unmute track") : t("Mute track")}
                      pressed={layer.muted}
                      onClick={(e) => {
                        e.stopPropagation();
                        toggleMuted(layer.id);
                      }}
                    />
                    <DropdownMenu
                      align="start"
                      aria-label={t("Track height")}
                      items={(["auto", "small", "medium", "large"] as TrackLayer["size"][]).map((value) => ({
                        label: laneSizeLabel(value),
                        icon: Layout3RowIcon,
                        onSelect: () => setLayerSize(layer.id, value),
                      }))}
                      trigger={({ triggerProps }) => (
                        <IconButton
                          size="sm"
                          variant={layer.size !== "auto" ? "secondary" : "ghost"}
                          icon={Layout3RowIcon}
                          label={`${t("Track height")}: ${laneSizeLabel(layer.size)}`}
                          {...triggerProps}
                          onClick={(e) => {
                            e.stopPropagation();
                            triggerProps.onClick(e);
                          }}
                        />
                      )}
                    />
                    <IconButton
                      size="sm"
                      variant="ghost"
                      icon={LockIcon}
                      label={layer.locked ? t("Unlock track") : t("Lock track")}
                      pressed={layer.locked}
                      onClick={(e) => {
                        e.stopPropagation();
                        toggleLocked(layer.id);
                      }}
                    />
                    <IconButton
                      size="sm"
                      variant="ghost"
                      icon={ArrowUp01Icon}
                      label={t("Move up")}
                      onClick={(e) => {
                        e.stopPropagation();
                        move(layer.id, "up");
                      }}
                    />
                    <IconButton
                      size="sm"
                      variant="ghost"
                      icon={ArrowDown01Icon}
                      label={t("Move down")}
                      onClick={(e) => {
                        e.stopPropagation();
                        move(layer.id, "down");
                      }}
                    />
                    <IconButton
                      size="sm"
                      variant="ghost"
                      icon={Delete02Icon}
                      label={t("Remove track")}
                      onClick={(e) => {
                        e.stopPropagation();
                        remove(layer.id);
                      }}
                    />
                  </div>
                </div>
                <div
                  className="cp-editor-tracks-lane"
                  data-layer-id={layer.id}
                  onMouseMove={(e) => {
                    // W-073-P5d preview axis: report pointer time over lanes.
                    if (previewAxis && onHoverTime) onHoverTime(pctToMs(e.clientX));
                  }}
                  onMouseLeave={() => {
                    if (previewAxis && onHoverTime) onHoverTime(null);
                  }}
                  onPointerDownCapture={(e) => {
                    // Ctrl+drag near a shared cut rolls the edit; the clip's own
                    // pointerdown never fires when this takes the gesture.
                    if (tryArmRoll(e, layer.id)) e.stopPropagation();
                  }}
                >
                  {layer.clips.map((clip) => (
                    <ClipView
                      key={clip.id}
                      projectId={projectId}
                      layerKind={layer.kind}
                      clip={clip}
                      view={view}
                      selected={selectedClipIds.includes(clip.id)}
                      primary={clip.id === selectedClipId}
                      speed={rateBadge && rateBadge.clipId === clip.id ? rateBadge.speed : null}
                      onBeginDrag={(e, edge) => beginDrag(e, layer.id, clip.id, edge)}
                      onSelect={() => onSelectClip(clip.id)}
                      onDelete={() => onDeleteClip(layer.id, clip.id)}
                      onDuplicate={() => onDuplicateClip(layer.id, clip.id)}
                      onSplit={() => onSplitClip(layer.id, clip.id, playheadMs)}
                      onNudge={(d) => onNudgeClip(layer.id, clip.id, d)}
                      onDetach={() => onDetachAudio(layer.id, clip.id)}
                      onRelink={() => onRelinkClip(layer.id, clip.id, clip.source.file)}
                      onCopyAttrs={() => onCopyAttrs(clip.id)}
                      // Paste onto the whole selection when this clip is part of
                      // it; otherwise just this clip.
                      onPasteAttrs={() =>
                        onPasteAttrs(
                          selectedClipIds.includes(clip.id) ? selectedClipIds : [clip.id],
                        )
                      }
                      canPasteAttrs={canPasteAttrs}
                      isImageOrAudio={layer.kind === "audio" || layer.kind === "image"}
                      onFxDown={(e, kind) => beginFxDrag(e, layer.id, clip.id, kind)}
                    />
                  ))}
                  <span className="cp-editor-tracks-playhead-mini" style={{ left: `${playheadPct}%` }} />
                </div>
                {/* VU meter stub (W-073-P2b): static bars at the right edge of
                    each lane — real level metering lands with the audio engine. */}
                <div className="cp-editor-tracks-vu" aria-hidden="true">
                  <i /><i /><i />
                </div>
              </div>
            ))
          )}
        </div>
      </div>

      {selKeyState && (
        <div className="cp-editor-tracks-keyframe-panel" role="group" aria-label={t("Keyframe")}>
          <div className="cp-editor-tracks-keyframe-head">
            <span className="cp-editor-tracks-hint">{t("Keyframe")}</span>
            <span className="cp-editor-tracks-keyframe-param">{selKeyState.param}</span>
            <span className="cp-editor-tracks-hint">{formatMs(ticksToMs(selKeyState.at))}</span>
            <span className="cp-editor-tracks-keyframe-easing">
              {selKeyState.easing?.type ?? "linear"}
            </span>
          </div>
          <NumberInput
            size="sm"
            label={t("Keyframe value")}
            value={selKeyState.value}
            step={0.1}
            onValueChange={(v) => {
              if (v === null) return;
              setKeyframeValue(selKeyState.param, selKeyState.index, v);
            }}
          />
        </div>
      )}

      <div className="cp-editor-tracks-markers">
        <div className="cp-editor-tracks-markers-head">
          <span className="cp-editor-tracks-hint">{t("Chapters")}</span>
          {markers.length > 0 ? <span className="cp-editor-tracks-hint">{markers.length}</span> : null}
        </div>
        {markers.length === 0 ? (
          <div className="cp-editor-tracks-hint">{t("No chapters yet")}</div>
        ) : (
          <div className="cp-editor-tracks-marker-list" role="list">
            {markers.map((m) => (
              <MarkerRow
                key={m.id}
                marker={m}
                onSeek={() => onSeekMarker(m.atMs)}
                onDelete={() => onDeleteMarker(m.id)}
                onRename={(name) => onRenameMarker(m.id, name)}
              />
            ))}
          </div>
        )}
      </div>
    </div>
  );
}

// W-075 P4: compact badge strip on a clip — applied effects + keyframe params,
// coloured by honest render reality. Click selects the clip (the inspector
// shows the detail; there is no timeline→panel tab switch to reuse).
const BADGE_STATE_KEY: Record<BadgeState, () => string> = {
  live: () => t("Drawn in preview and on export"),
  export: () => t("Rendered on export"),
  none: () => t("Not rendered in export"),
};

function ClipBadges({ clip, onSelect }: { clip: TrackClip; onSelect: () => void }) {
  const badges = useMemo(() => buildClipBadges(clip, byId), [clip]);
  if (badges.length === 0) return null;
  return (
    <span className="cp-editor-tracks-clip-badges" aria-hidden="true">
      {badges.map((b) => {
        if (b.kind === "keyframe") {
          // Roll-up: icon + key count. Tooltip lists per-param counts (rendered
          // params only) so the number is explainable.
          const detail = (b.breakdown ?? []).map((x) => `${x.param}: ${x.count}`).join(" · ");
          const title = `${t("Keyframes")} · ${b.count} · ${detail}`;
          return (
            <span
              key="keyframe:rollup"
              className={`cp-editor-tracks-clip-badge is-keyframe is-${b.state}`}
              title={title}
              data-kind="keyframe"
              data-state={b.state}
              onPointerDown={(e) => e.stopPropagation()}
              onClick={(e) => {
                e.stopPropagation();
                onSelect();
              }}
            >
              <Icon icon={Activity01Icon} size={10} />
              <span className="cp-editor-tracks-clip-badge-count">{b.count}</span>
            </span>
          );
        }
        const stateLabel = BADGE_STATE_KEY[b.state]();
        const title = `${t("Effects")} · ${b.label} · ${stateLabel}`;
        return (
          <span
            key={`${b.kind}:${b.id}`}
            className={`cp-editor-tracks-clip-badge is-${b.kind} is-${b.state}`}
            title={title}
            data-kind={b.kind}
            data-state={b.state}
            onPointerDown={(e) => {
              // Don't start a clip drag; a click just selects the clip.
              e.stopPropagation();
            }}
            onClick={(e) => {
              e.stopPropagation();
              onSelect();
            }}
          >
            <Icon icon={SparklesIcon} size={10} />
          </span>
        );
      })}
    </span>
  );
}

function MarkerRow({
  marker,
  onSeek,
  onDelete,
  onRename,
}: {
  marker: TrackMarker;
  onSeek: () => void;
  onDelete: () => void;
  onRename: (name: string) => void;
}) {
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(marker.name);
  const inputRef = useRef<HTMLInputElement>(null);

  // Autofocus + select the current name when the field opens.
  useEffect(() => {
    if (editing) {
      inputRef.current?.focus();
      inputRef.current?.select();
    }
  }, [editing]);

  const beginEdit = () => {
    setDraft(marker.name);
    setEditing(true);
  };
  // Empty (or "   ") name ⇒ remove the chapter: an untitled chapter is noise on
  // the exported MP4, so the delete doubles as "clear". (Documented in the
  // report as the chosen behaviour vs. a disabled save.)
  const commit = () => {
    const name = draft.trim();
    setEditing(false);
    if (name === marker.name) return;
    if (name === "") onDelete();
    else onRename(name);
  };
  const cancel = () => {
    setDraft(marker.name);
    setEditing(false);
  };

  if (editing) {
    return (
      <div className="cp-editor-tracks-marker-row is-editing" role="listitem">
        <input
          ref={inputRef}
          className="cp-editor-tracks-marker-input"
          type="text"
          value={draft}
          maxLength={120}
          aria-label={t("Chapter name")}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              commit();
            } else if (e.key === "Escape") {
              e.preventDefault();
              cancel();
            }
          }}
          onBlur={commit}
        />
        <IconButton
          size="sm"
          variant="ghost"
          icon={Cancel01Icon}
          label={t("Cancel")}
          // Keep focus on the input so clicking Cancel doesn't fire onBlur→commit
          // first; the click then runs cancel() cleanly.
          onMouseDown={(e) => e.preventDefault()}
          onClick={cancel}
        />
      </div>
    );
  }

  return (
    <ContextMenu
      aria-label={t("Chapter actions")}
      items={[
        { label: t("Go to chapter"), icon: Flag01Icon, divider: false, onSelect: onSeek },
        { label: t("Rename chapter"), icon: PencilEdit01Icon, onSelect: beginEdit },
        { label: t("Remove chapter"), icon: Delete02Icon, danger: true, divider: true, onSelect: onDelete },
      ]}
    >
    <div className="cp-editor-tracks-marker-row" role="listitem">
      <button
        type="button"
        className="cp-editor-tracks-marker-seek"
        onClick={onSeek}
        onDoubleClick={beginEdit}
        title={t("Go to chapter")}
        aria-label={`${t("Go to chapter")}: ${marker.name} (${formatMs(marker.atMs)})`}
      >
        <Icon icon={Flag01Icon} size={13} />
        <span className="cp-editor-tracks-marker-time">{formatMs(marker.atMs)}</span>
        <span className="cp-editor-tracks-marker-name">{marker.name}</span>
      </button>
      <IconButton
        size="sm"
        variant="ghost"
        icon={PencilEdit01Icon}
        label={`${t("Rename chapter")}: ${marker.name}`}
        onClick={beginEdit}
      />
      <IconButton
        size="sm"
        variant="ghost"
        icon={Cancel01Icon}
        label={`${t("Remove chapter")}: ${marker.name}`}
        onClick={onDelete}
      />
    </div>
    </ContextMenu>
  );
}

function ClipView({
  projectId,
  layerKind,
  clip,
  view,
  selected,
  primary,
  speed,
  isImageOrAudio,
  onBeginDrag,
  onSelect,
  onDelete,
  onDuplicate,
  onSplit,
  onNudge,
  onDetach,
  onRelink,
  onCopyAttrs,
  onPasteAttrs,
  canPasteAttrs,
  onFxDown,
}: {
  projectId: string;
  layerKind: TrackLayer["kind"];
  clip: TrackClip;
  view: TimelineView;
  selected: boolean;
  /** The primary selection — the one the inspector edits. */
  primary: boolean;
  /** Live rate-stretch speed while the gesture is active (percent badge), else null. */
  speed: number | null;
  isImageOrAudio: boolean;
  onBeginDrag: (e: React.PointerEvent, edge: "body" | "start" | "end") => void;
  onSelect: () => void;
  onDelete: () => void;
  onDuplicate: () => void;
  onSplit: () => void;
  onNudge: (deltaMs: number) => void;
  onDetach: () => void;
  onRelink: () => void;
  onCopyAttrs: () => void;
  onPasteAttrs: () => void;
  canPasteAttrs: boolean;
  /** W-073-P2b: volume-line / fade-knob grab start (gain 0..2, fades in ms). */
  onFxDown: (e: React.PointerEvent, kind: "gain" | "fadeIn" | "fadeOut") => void;
}) {
  // Media gone → the waveform/filmstrip fetch reports it; show a Relink affordance.
  const [missing, setMissing] = useState(false);
  useEffect(() => {
    setMissing(false);
  }, [clip.source.file]);
  const markMissing = useCallback(() => setMissing(true), []);

  const start = viewPct(view, clip.timelineStartMs);
  const end = viewPct(view, clipOutEndMs(clip));
  const clippedStart = Math.max(0, start);
  const clippedEnd = Math.min(100, end);
  const width = Math.max(0.5, clippedEnd - clippedStart);
  const showThumbs = layerKind === "video" || layerKind === "image";
  const label = clip.text ? clip.text.text || t("Text clip") : clip.source.file;

  // W-073-P2b: volume line + fade knobs on audible clips (video/audio lanes —
  // free-form kinds render as video). Hidden on text clips and stills.
  const renderKind = renderLaneKind(layerKind);
  const showFx = !clip.text && (renderKind === "video" || renderKind === "audio");
  // Linear gain 0..2 (volume field; gainDb wins at export but the line edits
  // the linear value). gain=2 → line at top, gain=0 → bottom, 1 → middle.
  const gain = clip.volume ?? 1;
  const gainPct = ((MAX_CLIP_GAIN - gain) / (MAX_CLIP_GAIN - MIN_CLIP_GAIN)) * 100;
  const clipSpanMs = Math.max(1, clipOutEndMs(clip) - clip.timelineStartMs);
  const fadeInPct = Math.min(100, (clip.fadeInMs / clipSpanMs) * 100);
  const fadeOutPct = Math.min(100, (clip.fadeOutMs / clipSpanMs) * 100);

  // Right-click menu: the fast path to split / duplicate / detach / delete that
  // otherwise lives in the inspector or a toolbar button.
  const menuItems: ContextMenuItem[] = [
    // W-070.27: copy / paste visual+audio attributes (timing/source preserved).
    { label: t("Copy attributes"), icon: ClipboardCopyIcon, onSelect: onCopyAttrs },
    { label: t("Paste attributes"), icon: ClipboardPasteIcon, divider: true, disabled: !canPasteAttrs, onSelect: onPasteAttrs },
    { label: t("Split"), icon: ScissorIcon, shortcut: "S", divider: true, onSelect: onSplit },
    { label: t("Duplicate"), icon: Copy01Icon, shortcut: "Ctrl+D", onSelect: onDuplicate },
    ...(!clip.text && !isImageOrAudio ? [{ label: t("Detach audio"), icon: MusicNote01Icon, divider: true, onSelect: onDetach }] : []),
    { label: t("Nudge left"), shortcut: "Alt+←", onSelect: () => onNudge(-100) },
    { label: t("Nudge right"), shortcut: "Alt+→", onSelect: () => onNudge(100) },
    ...(missing && !clip.text ? [{ label: t("Relink"), icon: RefreshIcon, divider: true, onSelect: onRelink }] : []),
    { label: t("Delete clip"), icon: Delete02Icon, danger: true, divider: true, shortcut: "Del", onSelect: onDelete },
  ];

  return (
    <ContextMenu aria-label={t("Clip actions")} items={menuItems}>
    <div
      className={`cp-editor-tracks-clip${selected ? " is-selected" : ""}${primary ? " is-primary" : ""}${missing ? " is-missing" : ""}`}
      style={{ left: `${clippedStart}%`, width: `${width}%` }}
      data-clip-id={clip.id}
      title={missing ? t("Media file is missing") : clip.source.file}
      onPointerDown={(e) => onBeginDrag(e, "body")}
      role="group"
      tabIndex={0}
      aria-label={`${label}${selected ? " · " + t("Selected") : ""}`}
      onKeyDown={(e) => {
        // Enter/Space selects the clip; Delete/Backspace removes it. Stop the
        // window-level handler from seeing these so a focused clip owns them.
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          e.stopPropagation();
          onSelect();
        } else if (e.key === "Delete" || e.key === "Backspace") {
          e.preventDefault();
          e.stopPropagation();
          onDelete();
        }
      }}
    >
      {showThumbs ? (
        <Filmstrip projectId={projectId} clip={clip} onMissing={markMissing} />
      ) : layerKind === "audio" ? (
        <Waveform projectId={projectId} clip={clip} onMissing={markMissing} />
      ) : null}
      <span className="cp-editor-tracks-clip-handle cp-editor-tracks-clip-handle-start" onPointerDown={(e) => onBeginDrag(e, "start")} />
      {clip.transitionIn && <span className="cp-editor-tracks-clip-tr cp-editor-tracks-clip-tr-in" title={transitionHint(clip.transitionIn)} />}
      <span className="cp-editor-tracks-clip-name">{clip.text ? clip.text.text || t("Text clip") : clip.source.file}</span>
      <ClipBadges clip={clip} onSelect={onSelect} />
      {speed != null && (
        <span className="cp-editor-tracks-clip-rate" aria-live="polite">
          {Math.round(speed * 100)}%
        </span>
      )}
      {missing && !clip.text && (
        <button
          type="button"
          className="cp-editor-tracks-clip-relink"
          onPointerDown={(e) => e.stopPropagation()}
          onClick={(e) => {
            e.stopPropagation();
            onRelink();
          }}
        >
          {t("Relink")}
        </button>
      )}
      <button
        type="button"
        className="cp-editor-tracks-clip-del"
        aria-label={t("Delete clip")}
        onPointerDown={(e) => e.stopPropagation()}
        onClick={(e) => {
          e.stopPropagation();
          onDelete();
        }}
      >
        <Icon icon={Cancel01Icon} size={11} />
      </button>
      {clip.transitionOut && <span className="cp-editor-tracks-clip-tr cp-editor-tracks-clip-tr-out" title={transitionHint(clip.transitionOut)} />}
      {showFx && (
        <>
          {/* Volume line (Concat gain 0..2): drag vertically to change gain. */}
          <span
            className={`cp-editor-tracks-clip-gain${gain !== 1 ? " is-off-unity" : ""}`}
            style={{ top: `${gainPct}%` }}
            title={t("Volume")}
            onPointerDown={(e) => onFxDown(e, "gain")}
          />
          {/* Fade regions + corner knobs (drag vertically; px→seconds in panel). */}
          {clip.fadeInMs > 0 && (
            <span className="cp-editor-tracks-clip-fade cp-editor-tracks-clip-fade-in" style={{ width: `${fadeInPct}%` }} />
          )}
          {clip.fadeOutMs > 0 && (
            <span className="cp-editor-tracks-clip-fade cp-editor-tracks-clip-fade-out" style={{ width: `${fadeOutPct}%` }} />
          )}
          <span
            className="cp-editor-tracks-clip-fade-knob cp-editor-tracks-clip-fade-knob-in"
            style={{ left: `${fadeInPct}%` }}
            title={t("Fade in")}
            onPointerDown={(e) => onFxDown(e, "fadeIn")}
          />
          <span
            className="cp-editor-tracks-clip-fade-knob cp-editor-tracks-clip-fade-knob-out"
            style={{ left: `${100 - fadeOutPct}%` }}
            title={t("Fade out")}
            onPointerDown={(e) => onFxDown(e, "fadeOut")}
          />
        </>
      )}
      <span className="cp-editor-tracks-clip-handle cp-editor-tracks-clip-handle-end" onPointerDown={(e) => onBeginDrag(e, "end")} />
    </div>
    </ContextMenu>
  );
}

function transitionHint(tr: ClipTransition): string {
  return `${transitionKindLabel(tr.kind)} · ${(tr.durationMs / 1000).toFixed(2)}s`;
}

// ---------------------------------------------------------------------------
// Inspector: settings for the selected layer (reads/edits the v2 TrackLayer).
// ---------------------------------------------------------------------------

export function TrackInspector({
  layer,
  clip,
  textClipStyles,
  onChange,
  onRemove,
  onTransition,
  onTextChange,
  onClipPatch,
  onStyleChange,
  onDetachAudio,
}: {
  layer: TrackLayer | null;
  clip: TrackClip | null;
  textClipStyles: Record<string, CaptionStyle>;
  onChange: (patch: Partial<TrackLayer>) => void;
  onRemove: () => void;
  onTransition: (edge: "in" | "out", tr: ClipTransition | null) => void;
  onTextChange: (patch: Partial<TextClip>) => void;
  onClipPatch: (patch: { opacity?: number | null; fadeInMs?: number; fadeOutMs?: number }) => void;
  onStyleChange: (name: string, patch: Partial<CaptionStyle>) => void;
  onDetachAudio: () => void;
}) {
  if (!layer) {
    return (
      <div className="cp-editor-inspector cp-editor-inspector-empty">
        <span>{t("Select a track to edit its settings")}</span>
      </div>
    );
  }
  const kindOptions: SelectOption[] = LAYER_KINDS.map((k) => ({ value: k.value, label: t(kindLabel(k.value)) }));
  return (
    <div className="cp-editor-inspector">
      <div className="cp-editor-inspector-head">
        <b>{t("Track settings")}</b>
      </div>
      <div className="cp-editor-inspector-field">
        <TextField size="sm" label={t("Track name")} value={layer.name} onChange={(e) => onChange({ name: e.target.value })} />
      </div>
      <div className="cp-editor-inspector-field">
        <Select size="sm" label={t("Kind")} value={layer.kind} onChange={(v) => onChange({ kind: v as TrackLayer["kind"] })} options={kindOptions} />
      </div>
      <div className="cp-editor-inspector-field">
        <Switch size="sm" label={t("Enabled")} placement="end" checked={layer.enabled} onChange={(e) => onChange({ enabled: e.target.checked })} />
      </div>
      <div className="cp-editor-inspector-field">
        <Switch size="sm" label={t("Locked")} placement="end" checked={layer.locked} onChange={(e) => onChange({ locked: e.target.checked })} />
      </div>
      <div className="cp-editor-inspector-field">
        <NumberInput
          size="sm"
          label={t("Opacity")}
          value={Math.round(layer.opacity * 100)}
          min={0}
          max={100}
          step={5}
          unit="%"
          onValueChange={(v) => onChange({ opacity: Math.max(0, Math.min(1, (v ?? 100) / 100)) })}
        />
      </div>
      {clip?.text && (
        <div className="cp-editor-inspector-text">
          <div className="cp-editor-inspector-subhead">
            <b>{t("Text")}</b>
          </div>
          <div className="cp-editor-inspector-field">
            <label className="cp-editor-inspector-textarea-label" htmlFor="cp-text-clip">
              {t("Text")}
            </label>
            <textarea
              id="cp-text-clip"
              className="cp-editor-inspector-textarea"
              value={clip.text.text}
              rows={3}
              maxLength={4000}
              onChange={(e) => onTextChange({ text: e.target.value })}
            />
          </div>
          <div className="cp-editor-inspector-field">
            <span className="cp-editor-inspector-textarea-label">{t("Alignment")}</span>
            <AlignGrid value={clip.text.align ?? 5} onChange={(n) => onTextChange({ align: n })} />
          </div>
          <div className="cp-editor-inspector-text-pos">
            <NumberInput
              size="sm"
              label={t("X")}
              value={clip.text.x ?? null}
              placeholder={t("Auto")}
              step={1}
              onValueChange={(v) => onTextChange({ x: v === null ? null : Math.round(v) })}
            />
            <NumberInput
              size="sm"
              label={t("Y")}
              value={clip.text.y ?? null}
              placeholder={t("Auto")}
              step={1}
              onValueChange={(v) => onTextChange({ y: v === null ? null : Math.round(v) })}
            />
          </div>
          <div className="cp-editor-inspector-field">
            <Select
              size="sm"
              label={t("Style")}
              value={clip.text.style ?? "default"}
              onChange={(v) => onTextChange({ style: v === "default" ? null : v })}
              options={[
                { value: "default", label: t("Default style") },
                ...Object.keys(textClipStyles)
                  .filter((k) => k !== "default")
                  .map((k) => ({ value: k, label: k })),
              ]}
            />
          </div>
          <StyleEditor
            name={clip.text.style ?? "default"}
            style={textClipStyles[clip.text.style ?? "default"] ?? DEFAULT_CAPTION_STYLE}
            onChange={(patch) => onStyleChange(clip.text!.style ?? "default", patch)}
          />
        </div>
      )}
      {clip && (
        <div className="cp-editor-inspector-clipfx">
          <div className="cp-editor-inspector-subhead">
            <b>{t("Clip opacity & fades")}</b>
          </div>
          <div className="cp-editor-inspector-field">
            <NumberInput
              size="sm"
              label={t("Clip opacity")}
              value={Math.round((clip.opacity ?? 1) * 100)}
              min={0}
              max={100}
              step={5}
              unit="%"
              onValueChange={(v) => {
                const pct = v ?? 100;
                onClipPatch({ opacity: pct >= 100 ? null : Math.max(0, Math.min(1, pct / 100)) });
              }}
            />
          </div>
          <div className="cp-editor-inspector-text-pos">
            <NumberInput
              size="sm"
              label={t("Fade in")}
              value={Math.round(clip.fadeInMs / 10) / 100}
              min={0}
              step={0.1}
              unit="s"
              onValueChange={(v) => onClipPatch({ fadeInMs: Math.max(0, Math.round((v ?? 0) * 1000)) })}
            />
            <NumberInput
              size="sm"
              label={t("Fade out")}
              value={Math.round(clip.fadeOutMs / 10) / 100}
              min={0}
              step={0.1}
              unit="s"
              onValueChange={(v) => onClipPatch({ fadeOutMs: Math.max(0, Math.round((v ?? 0) * 1000)) })}
            />
          </div>
        </div>
      )}
      {clip && (
        <div className="cp-editor-inspector-transitions">
          <div className="cp-editor-inspector-subhead">
            <b>{t("Clip transitions")}</b>
          </div>
          <TransitionRow
            label={t("In")}
            transition={clip.transitionIn}
            onChange={(tr) => onTransition("in", tr)}
          />
          <TransitionRow
            label={t("Out")}
            transition={clip.transitionOut}
            onChange={(tr) => onTransition("out", tr)}
          />
        </div>
      )}
      {/* Detach a non-audio clip's audio into its own track (backend extracts it
          and appends an audio clip). Hidden for text clips and audio clips. */}
      {clip && !clip.text && layer.kind !== "audio" && (
        <div className="cp-editor-inspector-field">
          <Button
            size="sm"
            variant="ghost"
            onClick={onDetachAudio}
            icon={<Icon icon={MusicNote01Icon} size={15} />}
            title={t("Detach audio")}
          >
            {t("Detach audio")}
          </Button>
        </div>
      )}
      <div className="cp-editor-inspector-field">
        <Button size="sm" variant="destructive" onClick={onRemove} icon={<Icon icon={Delete02Icon} size={15} />}>
          {t("Remove track")}
        </Button>
      </div>    </div>
  );
}

export function transitionKindLabel(kind: TransitionKind): string {
  switch (kind) {
    case "crossfade": return t("Crossfade");
    case "dissolve": return t("Dissolve");
    case "dip": return t("Dip");
    case "slide_left": return t("Slide left");
    case "slide_right": return t("Slide right");
    case "slide_up": return t("Slide up");
    case "slide_down": return t("Slide down");
    case "wipe": return t("Wipe");
    case "zoom_in": return t("Zoom in");
    case "zoom_out": return t("Zoom out");
  }
}

// One edge-transition editor: kind select + duration (s) + clear.
function TransitionRow({
  label,
  transition,
  onChange,
}: {
  label: string;
  transition: ClipTransition | null;
  onChange: (tr: ClipTransition | null) => void;
}) {
  const kindOptions: SelectOption[] = TRANSITION_KINDS.map((k) => ({ value: k.value, label: transitionKindLabel(k.value) }));
  const kind: TransitionKind = transition?.kind ?? "crossfade";
  return (
    <div className="cp-editor-inspector-transition-row">
      <span className="cp-editor-inspector-transition-label">{label}</span>
      <Select
        size="sm"
        value={transition ? kind : "none"}
        onChange={(v) => {
          if (v === "none") onChange(null);
          else onChange({ kind: v as TransitionKind, durationMs: transition?.durationMs ?? 500 });
        }}
        options={[{ value: "none", label: t("None") }, ...kindOptions]}
      />
      <NumberInput
        size="sm"
        value={Math.round((transition?.durationMs ?? 0) / 10) / 100}
        min={0}
        max={10}
        step={0.1}
        unit="s"
        disabled={!transition}
        onValueChange={(v) => {
          if (!transition) return;
          const ms = Math.round((v ?? 0) * 1000);
          // durationMs 0 = ignored by the engine; clear instead of saving it.
          onChange(ms <= 0 ? null : { kind: transition.kind, durationMs: ms });
        }}
      />
    </div>
  );
}

// 9-cell ASS alignment picker (numpad layout: 1=bottom-left … 9=top-right).
function AlignGrid({ value, onChange }: { value: number; onChange: (n: TextAlign) => void }) {
  // Rows top→bottom = 7,8,9 / 4,5,6 / 1,2,3 (numpad order).
  const cells: TextAlign[] = [7, 8, 9, 4, 5, 6, 1, 2, 3];
  return (
    <div className="cp-editor-align-grid" role="radiogroup" aria-label={t("Alignment")}>
      {cells.map((n) => (
        <button
          key={n}
          type="button"
          role="radio"
          aria-checked={value === n}
          aria-label={String(n)}
          className={`cp-editor-align-cell${value === n ? " is-active" : ""}`}
          onClick={() => onChange(n)}
        />
      ))}
    </div>
  );
}

// Editor for one named text-clip style (font size/color/outline/shadow/bold/
// italic). Writes into tracks.textClipStyles via the parent's onStyleChange.
function StyleEditor({
  name,
  style,
  onChange,
}: {
  name: string;
  style: CaptionStyle;
  onChange: (patch: Partial<CaptionStyle>) => void;
}) {
  return (
    <div className="cp-editor-style-editor">
      <div className="cp-editor-inspector-subhead">
        <b>{t("Edit style")}: {name}</b>
      </div>
      <div className="cp-editor-style-grid">
        <NumberInput
          size="sm"
          label={t("Font size")}
          value={style.fontSizePx}
          min={8}
          max={300}
          step={1}
          unit="px"
          onValueChange={(v) => onChange({ fontSizePx: Math.max(8, Math.round(v ?? 42)) })}
        />
        <NumberInput
          size="sm"
          label={t("Outline")}
          value={style.outlinePx}
          min={0}
          max={20}
          step={1}
          unit="px"
          onValueChange={(v) => onChange({ outlinePx: Math.max(0, Math.round(v ?? 0)) })}
        />
        <NumberInput
          size="sm"
          label={t("Shadow")}
          value={style.shadowPx}
          min={0}
          max={20}
          step={1}
          unit="px"
          onValueChange={(v) => onChange({ shadowPx: Math.max(0, Math.round(v ?? 0)) })}
        />
      </div>
      <div className="cp-editor-style-colors">
        <label className="cp-editor-style-color">
          <span>{t("Color")}</span>
          <input
            type="color"
            value={/^#[0-9a-fA-F]{6}$/.test(style.color) ? style.color : "#ffffff"}
            onChange={(e) => onChange({ color: e.target.value.toUpperCase() })}
          />
        </label>
        <label className="cp-editor-style-color">
          <span>{t("Outline color")}</span>
          <input
            type="color"
            value={/^#[0-9a-fA-F]{6}$/.test(style.outlineColor) ? style.outlineColor : "#000000"}
            onChange={(e) => onChange({ outlineColor: e.target.value.toUpperCase() })}
          />
        </label>
      </div>
      <div className="cp-editor-style-toggles">
        <Switch
          size="sm"
          label={t("Bold")}
          placement="end"
          checked={style.bold}
          onChange={(e) => onChange({ bold: e.target.checked })}
        />
        <Switch
          size="sm"
          label={t("Italic")}
          placement="end"
          checked={style.italic}
          onChange={(e) => onChange({ italic: e.target.checked })}
        />
      </div>
    </div>
  );
}
