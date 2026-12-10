import { t, type Key } from "@/i18n";
import { listen } from "@tauri-apps/api/event";
import "./editor.css";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { Select, type SelectOption } from "@/components/ui/select";
import { go, useRoute } from "@/lib/route";
import { notify } from "@/lib/notify";
import { onEvent } from "@/lib/store";
import { errText, invoke, native, reveal } from "@/lib/bridge";
import { AlertDialog, Dialog } from "@/components/ui/dialog";
import { Icon } from "@/parts";
import { Film01Icon } from "@hugeicons/core-free-icons";
import { TracksPanel, TrackInspector, type TimelineTool } from "./TracksPanel";
import { LibraryPicker } from "./LibraryPicker";
import { TitleBar, type MenuDef } from "./shell/TitleBar";
import { MediaPane } from "./shell/MediaPane";
import { PreviewPane } from "./shell/PreviewPane";
import { InspectorPane } from "./shell/InspectorPane";
import { ClipInspector } from "./inspector/ClipInspector";
import { ShortcutsDialog } from "./ShortcutsDialog";
import { clampSideColumns } from "./shell/gridMath";
import { DetailsPanel } from "./inspector/DetailsPanel";
import { ExportSheet, type ExportSheetOpts } from "./shell/ExportSheet";
import "./concat-theme.css";
import type { Asset } from "@/pages/library/model";
import type { ScreenRecording } from "@/lib/types";
import type { ClipClipboardItem, LayerKind, TrackClip, TrackLayer, TextClip, CaptionStyle, TrackMarker, ClipAttrs } from "./tracks";
import { actionHint, loadKeyOverrides, setKeyOverrides } from "./keymap";
import {
  addLayer,
  appendClip,
  addMarker,
  renameMarker,
  applyClipAttrs,
  clipIdsAtMs,
  copyClipAttrs,
  copyClipsForPaste,
  DEFAULT_CAPTION_STYLE,
  deleteClip,
  duplicateClip,
  formatTimecode,
  nudgeClip,
  pasteClipsAt,
  removeClips,
  rippleDeleteClip,
  newClip,
  newTextClip,
  normalizeLayers,
  removeMarker,
  moveMarker,
  nextChapterName,
  nextMarkerMs,
  prevMarkerMs,
  setTextClip,
  setTransition,
  splitClip,
  splitClipsAtMs,
  toggleClipsMuted,
  trimClipsToPlayhead,
  renderLaneKind,
} from "./tracks";

// Format seconds as MM:SS helper
function formatSeconds(s: number): string {
  const m = Math.floor(s / 60);
  const r = Math.round(s % 60);
  return `${String(m).padStart(2, "0")}:${String(r).padStart(2, "0")}`;
}

type AnnotationItem = {
  id: string;
  kind: "text" | "box";
  start_ms: number;
  end_ms?: number;
  text?: string;
  x?: number;
  y?: number;
  w?: number;
  h?: number;
  color?: string;
  opacity?: number;
  stroke_px?: number;
  font_size_px?: number;
  filled?: boolean;
};

type ProjectMeta = {
  width: number;
  height: number;
  fps: number;
  durationSeconds: number;
  framesEncoded: number;
  framesDropped: number;
  scaleFactor: number;
  cameraOffsetMs?: number | null;
  cameraFile?: string | null;
  cameraNormalized: boolean;
};

type Project = {
  id: string;
  title: string;
  createdAt: string;
  updatedAt: string;
  source: ProjectSource;
  capture: ProjectCapture;
  files: ProjectFiles;
  timeline: Timeline;
  editorState: EditorState;
};

type ProjectSource = { kind: string; sourceId?: string; sourceTitle?: string; crop?: Rect | null };
type Rect = { x: number; y: number; w: number; h: number };
type ProjectCapture = { fps: number; width: number; height: number; scaleFactor: number; capturedSystemAudio: boolean; capturedMicrophone: boolean; capturedCamera: boolean; tracksCursor: boolean };
type ProjectFiles = { screen?: string; camera?: string; cursor?: string; annotations?: string; meta?: string };
type Timeline = { durationMs: number; segments: TimelineSegment[] };
type TimelineSegment = { id: string; startMs: number; endMs: number; enabled: boolean };
type EditorState = { version: number; playheadMs: number; zoom: number; annotationsVisible: boolean };

export function Editor() {
  const route = useRoute();
  const projectId = route.params.get("projectId") ?? "";

  const [project, setProject] = useState<Project | null>(null);
  const [meta, setMeta] = useState<ProjectMeta | null>(null);
  const [assetId, setAssetId] = useState<number | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [transcribing, setTranscribing] = useState(false);
  const [transcribeDone, setTranscribeDone] = useState(false);
  const [narrating, setNarrating] = useState(false);
  const [narratePct, setNarratePct] = useState(0);
  const [exporting, setExporting] = useState(false);
  const [exportPreset, setExportPreset] = useState("mp4-1080p30-balanced");
  const [exportQuality, setExportQuality] = useState("balanced");
  const [exportPresets, setExportPresets] = useState<SelectOption[]>(EXPORT_PRESETS);
  const [exportDone, setExportDone] = useState(false);
  const [exportOutput, setExportOutput] = useState<string | null>(null);
  const [exportReport, setExportReport] = useState<ExportReport | null>(null);
  const [exportStage, setExportStage] = useState<string | null>(null);
  const [exportPct, setExportPct] = useState(0);
  const [exportTaskId, setExportTaskId] = useState<number | null>(null);
  // Save location: chosen folder + file name; null path = engine default.
  const [exportFolder, setExportFolder] = useState<string | null>(null);
  const [exportName, setExportName] = useState("");
  // Non-null ⇒ a file already exists at this path; show the overwrite confirm.
  const [overwriteAsk, setOverwriteAsk] = useState<string | null>(null);
  const [includeAnnotations, setIncludeAnnotations] = useState(false);
  const [annotations, setAnnotations] = useState<AnnotationItem[]>([]);
  const [showForm, setShowForm] = useState(false);
  const [editing, setEditing] = useState<AnnotationItem | null>(null);
  const [newKind, setNewKind] = useState<"text" | "box">("text");
  const [newText, setNewText] = useState("");
  const [newStart, setNewStart] = useState(0);
  const [newEnd, setNewEnd] = useState<number | null>(null);
  const [newX, setNewX] = useState(0);
  const [newY, setNewY] = useState(0);
  const [newW, setNewW] = useState(0);
  const [newH, setNewH] = useState(0);
  const [busy, setBusy] = useState(false);

  // Empty-start project picker (W-070.17): with no projectId in the route the
  // editor shows a hero with "Open project…" (list of recording projects) and
  // "From Library…". Projects come from recorder_list (project recordings).
  const [projPickerOpen, setProjPickerOpen] = useState(false);
  const [projList, setProjList] = useState<ScreenRecording[] | null>(null);
  const [projBusy, setProjBusy] = useState(false);
  // Keyboard cheatsheet (W-070.18), toggled with "?" or the header button.
  const [cheatsheetOpen, setCheatsheetOpen] = useState(false);
  // W-073 P7: rebindable shortcuts dialog (opened from the cheatsheet).
  const [shortcutsOpen, setShortcutsOpen] = useState(false);
  // Restore persisted key rebinds once — resolveChord reads them live.
  useEffect(() => {
    setKeyOverrides(loadKeyOverrides());
  }, []);
  // W-073-P2b: timeline tool mode (select / razor / pan), snap toggle, clip
  // clipboard (Ctrl+C/V — separate from the attrs clipboard), and the
  // imperative zoom handle the TracksPanel fills for Ctrl+= / Ctrl+-.
  const [toolMode, setToolMode] = useState<TimelineTool>("select");
  const [snapOn, setSnapOn] = useState(true);
  const clipClipboardRef = useRef<ClipClipboardItem[]>([]);
  const timelineZoomRef = useRef<{ zoomIn: () => void; zoomOut: () => void } | null>(null);
  // importClip / handleExport are declared below the keyboard effect — reach
  // them through refs (assigned every render) to avoid TDZ in the deps array.
  const importClipRef = useRef<() => void>(() => {});
  const exportSheetRef = useRef<() => void>(() => {});
  const openProjPicker = useCallback(async () => {
    setProjPickerOpen(true);
    if (projList) return;
    try {
      setProjBusy(true);
      const list = await invoke<ScreenRecording[]>("recorder_list");
      setProjList((list ?? []).filter((r) => r.projectId));
    } catch (e) {
      notify(t("Couldn't load projects"), errText(e));
      setProjList([]);
    } finally {
      setProjBusy(false);
    }
  }, [projList]);

  // "From Library…" on the empty start: pick a media asset, wrap it into a new
  // editor project via editor_project_from_asset (same call as the Library
  // "Open in editor"), then open that project. No projectId exists yet.
  const [emptyLibPicking, setEmptyLibPicking] = useState(false);
  const openFromLibraryAsset = useCallback(async (asset: Asset) => {
    setLibPickerOpen(false);
    if (emptyLibPicking) return;
    try {
      setEmptyLibPicking(true);
      const r = await invoke<{ projectId: string } | string>("editor_project_from_asset", { assetId: asset.id });
      const pid = typeof r === "string" ? r : r?.projectId;
      if (!pid) throw new Error("no project id");
      go("editor", { projectId: pid });
    } catch (e) {
      notify(t("Couldn't open in editor"), errText(e));
    } finally {
      setEmptyLibPicking(false);
    }
  }, [emptyLibPicking]);

  // W-070: shared playhead clock (video ↔ multi-track timeline) + layer state.
  const videoRef = useRef<HTMLVideoElement>(null);
  const [playheadMs, setPlayheadMs] = useState(0);
  const [durationMs, setDurationMs] = useState(10000);
  // W-070.18: when an engine preview is open it becomes the one playhead clock —
  // sync the timeline playhead to its position and route seeks through it.
  const previewBridgeRef = useRef<PreviewBridge | null>(null);
  const [engineLive, setEngineLive] = useState(false);
  const seekTo = useCallback((ms: number) => {
    const clamped = Math.max(0, ms);
    const bridge = previewBridgeRef.current;
    if (bridge) {
      // Always forward the seek — scrubbing while playing is legitimate (F-2);
      // the engine keeps its transport state across the jump.
      bridge.seek(clamped);
      setPlayheadMs(clamped);
      return;
    }
    if (videoRef.current) videoRef.current.currentTime = clamped / 1000;
    setPlayheadMs(clamped);
  }, []);
  const setPlayhead = useCallback((ms: number) => setPlayheadMs(ms), []);
  const setDuration = useCallback((ms: number) => setDurationMs(ms), []);

  // W-073-P5d: Concat preview axis — persisted pref; the monitor follows
  // the pointer over the lanes while on (ignored during playback).
  const [previewAxis, setPreviewAxisState] = useState(
    () => globalThis.localStorage?.getItem("nexusvl.editor.previewAxis") === "1",
  );
  const [hoverMs, setHoverMs] = useState<number | null>(null);
  const hoverMsRef = useRef<number | null>(null);
  const playheadMsRef = useRef(playheadMs);
  playheadMsRef.current = playheadMs;
  const hoverRafRef = useRef(0);
  const setPreviewAxis = useCallback((on: boolean) => {
    setPreviewAxisState(on);
    try {
      globalThis.localStorage?.setItem("nexusvl.editor.previewAxis", on ? "1" : "0");
    } catch {}
    if (!on) {
      hoverMsRef.current = null;
      setHoverMs(null);
      // Monitor returns to the playhead.
      const bridge = previewBridgeRef.current;
      if (bridge) bridge.seek(playheadMsRef.current);
      else if (videoRef.current) videoRef.current.currentTime = playheadMsRef.current / 1000;
    }
  }, []);
  // Pointer time over the lanes → seek the MONITOR only (playhead stays).
  // rAF-coalesced; ignored while playing, mirroring Concat studio.hover().
  const handleHoverTime = useCallback(
    (ms: number | null) => {
      if (hoverRafRef.current) return;
      hoverRafRef.current = requestAnimationFrame(() => {
        hoverRafRef.current = 0;
        const bridge = previewBridgeRef.current;
        const playing = bridge
          ? bridge.playing
          : videoRef.current
            ? !videoRef.current.paused
            : false;
        if (playing) {
          hoverMsRef.current = null;
          setHoverMs(null);
          return;
        }
        if (ms == null) {
          if (hoverMsRef.current != null) {
            hoverMsRef.current = null;
            setHoverMs(null);
            if (bridge) bridge.seek(playheadMsRef.current);
            else if (videoRef.current) videoRef.current.currentTime = playheadMsRef.current / 1000;
          }
          return;
        }
        const clamped = Math.max(0, Math.min(durationMs, ms));
        hoverMsRef.current = clamped;
        setHoverMs(clamped);
        if (bridge) bridge.seek(clamped);
        else if (videoRef.current) videoRef.current.currentTime = clamped / 1000;
      });
    },
    [durationMs],
  );
  // Play while hovering: the transport owns the monitor — snap it back to
  // the playhead so playback doesn't start from the hovered frame.
  useEffect(() => {
    const v = videoRef.current;
    if (!v) return;
    const onPlay = () => {
      if (hoverMsRef.current != null) {
        hoverMsRef.current = null;
        setHoverMs(null);
        v.currentTime = playheadMsRef.current / 1000;
      }
    };
    v.addEventListener("play", onPlay);
    return () => v.removeEventListener("play", onPlay);
  }, []);

  // Mirror the engine preview's position into the timeline playhead while a
  // session is open, so "preview plays → playhead moves" holds. Only while the
  // engine is PLAYING — on pause the user drives the playhead (optimistic
  // seekTo), and mirroring a stale bridge position would flicker it back (F-1).
  useEffect(() => {
    let timer = 0;
    const sync = () => {
      const b = previewBridgeRef.current;
      setEngineLive(!!b);
      if (b && b.playing) setPlayheadMs((cur) => (Math.abs(b.posMs - cur) >= 8 ? b.posMs : cur));
      timer = window.setTimeout(sync, 60);
    };
    timer = window.setTimeout(sync, 60);
    return () => window.clearTimeout(timer);
  }, []);

  const [layers, setLayers] = useState<TrackLayer[]>([]);
  // Named text-clip styles + timeline markers from layers.json — both ride
  // along in layers_save (backends 059bd43 / c48937d: optional, preserved when
  // omitted).
  const [textClipStyles, setTextClipStyles] = useState<Record<string, CaptionStyle>>({});
  const [markers, setMarkers] = useState<TrackMarker[]>([]);
  // W-073-P2e: multi-sequence tabs (layers.json v2). `sequences` is the
  // id/name list; `activeSeq` mirrors the doc's activeSequence.
  const [sequences, setSequences] = useState<{ id: string; name: string }[]>([]);
  const [activeSeq, setActiveSeq] = useState(0);
  const [layersDirty, setLayersDirty] = useState(false);
  const [sceneDetecting, setSceneDetecting] = useState(false);
  // W-070.20b: silence detection → cut. Ranges live in a dialog until chosen.
  const [silenDetecting, setSilenDetecting] = useState(false);
  const [silenceOpen, setSilenceOpen] = useState(false);
  const [silenceRanges, setSilenceRanges] = useState<{ startMs: number; endMs: number; durationMs: number }[]>([]);
  const [silenceChecked, setSilenceChecked] = useState<Set<number>>(new Set());
  const [layersSaving, setLayersSaving] = useState(false);
  const [selectedTrackId, setSelectedTrackId] = useState<string | null>(null);
  // W-070.19: multi-select. `selectedClipIds` holds every marquee/shift-selected
  // clip; the PRIMARY (inspector target) is the last one, exposed as
  // `selectedClipId` so single-clip code paths keep working unchanged.
  const [selectedClipIds, setSelectedClipIds] = useState<string[]>([]);
  const selectedClipId = selectedClipIds.length ? selectedClipIds[selectedClipIds.length - 1] : null;
  const selectClip = useCallback((clipId: string | null, additive = false) => {
    setSelectedClipIds((cur) => {
      if (clipId === null) return [];
      // W-073 linkage: a clip carrying `link` selects its whole group
      // (e.g. video + detached audio). The clicked clip stays primary.
      const seed = layersRef.current
        .flatMap((l) => l.clips)
        .find((c) => c.id === clipId);
      let group = [clipId];
      if (seed?.link) {
        group = layersRef.current
          .flatMap((l) => l.clips)
          .filter((c) => c.link === seed.link)
          .map((c) => c.id);
        if (!group.includes(clipId)) group.push(clipId);
        // Keep the clicked clip last → it remains the primary selection.
        group = [...group.filter((id) => id !== clipId), clipId];
      }
      if (!additive) return group;
      return [...new Set([...cur, ...group])];
    });
  }, []);

  // W-073 P3c: Concat inspector tab (Video/Audio follows the selection,
  // spec 03 §1). Resets to the first tab on every selection change.
  const [inspTab, setInspTab] = useState<"video" | "audio">("video");
  useEffect(() => {
    setInspTab("video");
  }, [selectedClipId]);

  // Undo/redo history for the whole editable layer doc — layers + textClipStyles
  // + markers. `layersRef` mirrors the current state so we can push snapshots
  // outside the setState updater (safe under StrictMode double-invoke).
  // Capped at HISTORY_CAP.
  const HISTORY_CAP = 50;
  type EditorSnapshot = { layers: TrackLayer[]; textClipStyles: Record<string, CaptionStyle>; markers: TrackMarker[] };
  const historyRef = useRef<EditorSnapshot[]>([]);
  const futureRef = useRef<EditorSnapshot[]>([]);
  const layersRef = useRef<TrackLayer[]>(layers);
  const textClipStylesRef = useRef<Record<string, CaptionStyle>>(textClipStyles);
  const markersRef = useRef<TrackMarker[]>(markers);
  const [canUndo, setCanUndo] = useState(false);
  const [canRedo, setCanRedo] = useState(false);
  const syncHistoryFlags = () => {
    setCanUndo(historyRef.current.length > 0);
    setCanRedo(futureRef.current.length > 0);
  };
  const snapshot = (): EditorSnapshot => ({
    layers: layersRef.current,
    textClipStyles: textClipStylesRef.current,
    markers: markersRef.current,
  });
  const applySnapshot = (s: EditorSnapshot) => {
    layersRef.current = s.layers;
    textClipStylesRef.current = s.textClipStyles;
    markersRef.current = s.markers;
    setLayers(s.layers);
    setTextClipStyles(s.textClipStyles);
    setMarkers(s.markers);
    setLayersDirty(true);
  };
  // Keep the refs in sync with the rendered state (and the initial load).
  useEffect(() => {
    layersRef.current = layers;
  }, [layers]);
  useEffect(() => {
    textClipStylesRef.current = textClipStyles;
  }, [textClipStyles]);
  useEffect(() => {
    markersRef.current = markers;
  }, [markers]);

  // Baseline for an in-progress transient edit (a pointer drag). Captured on
  // the first transient change and committed as ONE undo entry when the drag
  // ends, so a whole drag is a single Ctrl+Z — not one per pointermove.
  const pendingHistoryRef = useRef<EditorSnapshot | null>(null);

  const commitHistory = useCallback((base: EditorSnapshot) => {
    historyRef.current.push(base);
    if (historyRef.current.length > HISTORY_CAP) historyRef.current.shift();
    futureRef.current = [];
    syncHistoryFlags();
  }, []);

  // Apply a layers change. `transient` defers the history push: the first
  // transient change records the pre-edit baseline, and `endLayersDrag`
  // commits it (once) when the gesture finishes.
  const changeLayers = useCallback(
    (next: TrackLayer[], transient = false) => {
      if (next === layersRef.current) return;
      if (transient) {
        if (pendingHistoryRef.current === null) pendingHistoryRef.current = snapshot();
      } else {
        // A real edit — flush any pending transient baseline first so the
        // pre-drag state is the one that gets recorded.
        const base = pendingHistoryRef.current ?? snapshot();
        pendingHistoryRef.current = null;
        commitHistory(base);
      }
      layersRef.current = next;
      setLayers(next);
      setLayersDirty(true);
    },
    [commitHistory],
  );

  // End a transient gesture (pointer-up after a drag): commit the captured
  // baseline as a single undo step if the drag actually changed something.
  const endLayersDrag = useCallback(() => {
    const base = pendingHistoryRef.current;
    pendingHistoryRef.current = null;
    if (base && base.layers !== layersRef.current) commitHistory(base);
  }, [commitHistory]);

  // Cancel a transient gesture (ESC mid-drag): restore the pre-drag baseline and
  // drop the pending entry — no undo step recorded, edits rolled back.
  const cancelLayersDrag = useCallback(() => {
    const base = pendingHistoryRef.current;
    pendingHistoryRef.current = null;
    if (!base) return;
    layersRef.current = base.layers;
    textClipStylesRef.current = base.textClipStyles;
    markersRef.current = base.markers;
    setLayers(base.layers);
    setTextClipStyles(base.textClipStyles);
    setMarkers(base.markers);
  }, []);

  // One undo entry for an edit that touches textClipStyles and/or markers
  // (they share the layer doc with layers, so Ctrl+Z should roll them back too).
  // Call it BEFORE mutating the refs.
  const commitDocEdit = useCallback(() => {
    pendingHistoryRef.current = null;
    commitHistory(snapshot());
  }, [commitHistory]);

  const undo = useCallback(() => {
    const prev = historyRef.current.pop();
    if (prev === undefined) return;
    pendingHistoryRef.current = null;
    futureRef.current.push(snapshot());
    if (futureRef.current.length > HISTORY_CAP) futureRef.current.shift();
    applySnapshot(prev);
    syncHistoryFlags();
  }, []);

  const redo = useCallback(() => {
    const next = futureRef.current.pop();
    if (next === undefined) return;
    pendingHistoryRef.current = null;
    historyRef.current.push(snapshot());
    if (historyRef.current.length > HISTORY_CAP) historyRef.current.shift();
    applySnapshot(next);
    syncHistoryFlags();
  }, []);

  const saveLayers = useCallback(async () => {
    if (!projectId || layersSaving) return;
    try {
      setLayersSaving(true);
      // textClipStyles + markers ride along so style/chapter edits persist
      // (backends 059bd43 / c48937d: optional; omitted → on-disk map preserved).
      await invoke("recorder_project_layers_save", { projectId, layers, textClipStyles, markers });
      setLayersDirty(false);
      // A saved state is the new baseline — drop the undo/redo history.
      historyRef.current = [];
      futureRef.current = [];
      pendingHistoryRef.current = null;
      syncHistoryFlags();
      notify(t("Tracks saved"), t("Layer changes saved to the project"));
    } catch (e) {
      notify(t("Couldn't save tracks"), String(e));
    } finally {
      setLayersSaving(false);
    }
  }, [projectId, layers, textClipStyles, markers, layersSaving]);

  // Split the selected clip at the playhead (both halves ≥0.1s in the model).
  const splitSelectedClip = useCallback(
    (layerId: string, clipId: string, atMs: number) => {
      if (layers.find((l) => l.id === layerId)?.locked) return; // locked: read-only (F-D2)
      const next = layers.map((l) => (l.id === layerId ? splitClip(l, clipId, atMs) : l));
      // splitClip returns the layer unchanged when the split point is invalid;
      // every layer keeping its identity ⇒ nothing to split.
      if (next.every((l, i) => l === layers[i])) {
        notify(t("Can't split here"), t("Both halves must be at least 0.1 s"));
        return;
      }
      changeLayers(next);
      setSelectedClipIds([]);
    },
    [layers, changeLayers],
  );

  const deleteClipFromLayer = useCallback(
    (layerId: string, clipId: string) => {
      if (layers.find((l) => l.id === layerId)?.locked) return; // locked: read-only (F-D2)
      changeLayers(layers.map((l) => (l.id === layerId ? deleteClip(l, clipId) : l)));
      setSelectedClipIds((ids) => ids.filter((id) => id !== clipId));
    },
    [layers, changeLayers],
  );

  // Multi-select delete (marquee / Ctrl+A + Delete): drop every selected clip.
  const deleteClipsByIds = useCallback(
    (clipIds: string[]) => {
      const set = new Set(clipIds);
      if (!set.size) return;
      changeLayers(removeClips(layers, set));
      setSelectedClipIds((ids) => ids.filter((id) => !set.has(id)));
    },
    [layers, changeLayers],
  );

  // Shift+Delete: ripple — close the deleted clip's span on its layer.
  const rippleDeleteClipFromLayer = useCallback(
    (layerId: string, clipId: string) => {
      if (layers.find((l) => l.id === layerId)?.locked) return; // locked: read-only (F-D2)
      changeLayers(layers.map((l) => (l.id === layerId ? rippleDeleteClip(l, clipId) : l)));
      setSelectedClipIds((ids) => ids.filter((id) => id !== clipId));
    },
    [layers, changeLayers],
  );

  // Ctrl+D / context menu: duplicate a clip on its own layer, butt-up after it.
  const duplicateClipOnLayer = useCallback(
    (layerId: string, clipId: string) => {
      if (layers.find((l) => l.id === layerId)?.locked) return; // locked: read-only
      const layer = layers.find((l) => l.id === layerId);
      const src = layer?.clips.find((c) => c.id === clipId);
      if (!layer || !src) return;
      const next = layers.map((l) => (l.id === layerId ? duplicateClip(l, clipId) : l));
      changeLayers(next);
      // Select the copy so a follow-up nudge/drag targets it.
      const copy = next.find((l) => l.id === layerId)?.clips.slice(-1)[0];
      if (copy) setSelectedClipIds([copy.id]);
    },
    [layers, changeLayers],
  );

  // Alt+←/→ (or context menu): nudge a clip's start by deltaMs on its layer.
  const nudgeClipOnLayer = useCallback(
    (layerId: string, clipId: string, deltaMs: number) => {
      if (layers.find((l) => l.id === layerId)?.locked) return; // locked: read-only
      const next = layers.map((l) => (l.id === layerId ? nudgeClip(l, clipId, deltaMs) : l));
      if (next.some((l, i) => l !== layers[i])) changeLayers(next);
    },
    [layers, changeLayers],
  );

  // Quick-wins keyboard: Ctrl/Cmd+Z undo, Ctrl/Cmd+Shift+Z (or Ctrl+Y) redo,
  // Delete/Backspace removes the selected clip, S splits it at the playhead.
  // Transport (Space / ←/→ / J K L) is global and drives the engine preview when
  // one is open (else it moves the raw-video playhead). Skipped while typing.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const el = e.target as HTMLElement | null;
      if (el && (el.tagName === "INPUT" || el.tagName === "TEXTAREA" || el.tagName === "SELECT" || el.isContentEditable)) return;
      const mod = e.ctrlKey || e.metaKey;
      const key = e.key.toLowerCase();
      // "?" toggles the keyboard cheatsheet.
      if (e.key === "?" && !mod) {
        e.preventDefault();
        setCheatsheetOpen((v) => !v);
        return;
      }
      // Alt+←/→: nudge the selected clip on its layer (Shift = ×10, 1 s steps).
      // Skip on the timeline ruler — there Alt+arrow seeks, not nudges (F-4).
      const onRuler = !!(el && el.closest(".cp-editor-tracks-ruler"));
      if (e.altKey && !mod && !onRuler && (e.key === "ArrowLeft" || e.key === "ArrowRight") && selectedClipId) {
        const owner = layers.find((l) => l.clips.some((c) => c.id === selectedClipId));
        if (owner) {
          e.preventDefault();
          const step = e.shiftKey ? 1000 : 100;
          nudgeClipOnLayer(owner.id, selectedClipId, e.key === "ArrowLeft" ? -step : step);
          return;
        }
      }
      // Transport — only when a preview session owns the clock.
      const bridge = previewBridgeRef.current;
      if (bridge) {
        if (e.code === "Space") {
          // If focus is on an interactive control, let Space activate it (F-3).
          const onControl = !!(el && el.closest("button, a, [role=button], [role=option], [role=menuitem]"));
          if (onControl) return;
          e.preventDefault();
          bridge.toggle();
          return;
        }
        // Vim-style hjkl shuttle: h/j = frame step back/forward, k = pause,
        // l = forward shuttle 1×→2×→4×, Shift+J = backward shuttle −1×→−4×
        // (W-070.24; J used to step back — h took that role).
        if (!mod && (key === "h" || key === "j" || key === "k" || key === "l")) {
          e.preventDefault();
          if (key === "k") bridge.toggle();
          else if (key === "l") {
            // Shuttle forward: first press plays at 1×, then escalates 2×→4×
            // (capped) on repeat presses while already playing (F-5). L while
            // reversing returns to +1× instead of continuing backward (F-13).
            const next = bridge.playing && bridge.rate > 0 ? Math.min(4, bridge.rate * 2) : 1;
            bridge.cmd("editor_preview_play", { rate: next });
          } else if (e.shiftKey && key === "j") {
            // Shuttle backward: mirror of L — −1× first, then −2×→−4× on
            // repeat presses while already reversing.
            const next = bridge.playing && bridge.rate < 0 ? Math.max(-4, bridge.rate * 2) : -1;
            bridge.cmd("editor_preview_play", { rate: next });
          } else {
            bridge.cmd("editor_preview_step", { deltaFrames: key === "h" ? -1 : 1 });
          }
          return;
        }
        if (!mod && (e.key === "ArrowLeft" || e.key === "ArrowRight")) {
          e.preventDefault();
          bridge.cmd("editor_preview_step", { deltaFrames: e.key === "ArrowLeft" ? -1 : 1 });
          return;
        }
      }
      if (mod && key === "z") {
        e.preventDefault();
        if (e.shiftKey) redo();
        else undo();
        return;
      }
      if (mod && key === "y") {
        e.preventDefault();
        redo();
        return;
      }
      if (mod && key === "a") {
        // Ctrl/Cmd+A: select every clip across all unlocked layers.
        e.preventDefault();
        const all: string[] = [];
        for (const l of layers) if (!l.locked) for (const c of l.clips) all.push(c.id);
        setSelectedClipIds(all);
        return;
      }
      if ((e.key === "Delete" || e.key === "Backspace") && selectedClipId) {
        e.preventDefault();
        if (selectedClipIds.length > 1) {
          // Marquee/Ctrl+A selection: drop them all (ripple is single-clip only).
          deleteClipsByIds(selectedClipIds);
          return;
        }
        // Single clip: Shift = ripple delete (close the gap on that layer);
        // plain = leave the gap.
        const owner = layers.find((l) => l.clips.some((c) => c.id === selectedClipId));
        if (owner) {
          if (e.shiftKey) rippleDeleteClipFromLayer(owner.id, selectedClipId);
          else deleteClipFromLayer(owner.id, selectedClipId);
        }
        return;
      }
      if (!mod && key === "s") {
        // S = preview axis (Concat parity): the monitor follows the pointer
        // over the lanes. Split lives on Ctrl+B.
        e.preventDefault();
        setPreviewAxis(!previewAxis);
        return;
      }
      if (mod && key === "d" && selectedClipId) {
        // Ctrl/Cmd+D duplicates the selected clip on its own layer.
        const owner = layers.find((l) => l.clips.some((c) => c.id === selectedClipId));
        if (owner) {
          e.preventDefault();
          duplicateClipOnLayer(owner.id, selectedClipId);
        }
        return;
      }
      // ---- W-073-P2b: Concat-parity keymap batch ----
      if (mod && key === "s") {
        // Ctrl/Cmd+S saves the layers doc (same path as the tracks Save button).
        e.preventDefault();
        void saveLayers();
        return;
      }
      if (mod && key === "i") {
        e.preventDefault();
        importClipRef.current();
        return;
      }
      if (mod && key === "e") {
        e.preventDefault();
        exportSheetRef.current();
        return;
      }
      if (mod && (key === "=" || key === "+")) {
        e.preventDefault();
        timelineZoomRef.current?.zoomIn();
        return;
      }
      if (mod && key === "-") {
        e.preventDefault();
        timelineZoomRef.current?.zoomOut();
        return;
      }
      // Ctrl+B: Concat parity — split every selected clip at the playhead
      // (empty selection → every clip under the playhead). Plain S still
      // splits only the primary clip.
      if (mod && key === "b") {
        e.preventDefault();
        const ids = selectedClipIds.length
          ? selectedClipIds
          : selectedClipId
            ? [selectedClipId]
            : clipIdsAtMs(layers, playheadMs);
        if (ids.length) changeLayers(splitClipsAtMs(layers, ids, playheadMs));
        return;
      }
      if (mod && key === "c") {
        e.preventDefault();
        const ids = selectedClipIds.length ? selectedClipIds : selectedClipId ? [selectedClipId] : [];
        clipClipboardRef.current = copyClipsForPaste(layers, ids);
        return;
      }
      if (mod && key === "v") {
        e.preventDefault();
        const res = pasteClipsAt(layers, clipClipboardRef.current, playheadMs);
        if (res) {
          changeLayers(res.next);
          setSelectedClipIds(res.pastedIds);
        }
        return;
      }
      if (!mod && key === "v") {
        // V = select tool (Concat parity; the panel's tool switcher mirrors it).
        e.preventDefault();
        setToolMode("select");
        return;
      }
      if (!mod && key === "b") {
        // B toggles the razor (Concat): select ⇄ split-at-click.
        e.preventDefault();
        setToolMode((m) => (m === "split" ? "select" : "split"));
        return;
      }
      if (!mod && key === "m" && (selectedClipIds.length > 0 || selectedClipId)) {
        // M mutes/unmutes the selection (per-clip toggle).
        e.preventDefault();
        const ids = selectedClipIds.length ? selectedClipIds : [selectedClipId as string];
        changeLayers(toggleClipsMuted(layers, ids));
        return;
      }
      if (!mod && key === "n") {
        // N toggles snapping (magnet).
        e.preventDefault();
        setSnapOn((v) => !v);
        return;
      }
      if (!mod && (key === "q" || key === "w") && (selectedClipIds.length > 0 || selectedClipId)) {
        // Q/W: cut selected clips at the playhead and close the gap
        // (Q keeps the right side, W keeps the left).
        e.preventDefault();
        const ids = new Set(selectedClipIds.length ? selectedClipIds : [selectedClipId as string]);
        const next = trimClipsToPlayhead(layers, ids, playheadMs, key === "q" ? "left" : "right");
        if (next !== layers) changeLayers(next);
        return;
      }
      // Home / End jump the playhead to the start / end of the timeline. Skipped
      // on the ruler (it handles its own Home/End) and when a text field has
      // focus (the early return above already covers inputs).
      if (!mod && (e.key === "Home" || e.key === "End") && !onRuler) {
        e.preventDefault();
        seekTo(e.key === "Home" ? 0 : durationMs);
        return;
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [undo, redo, selectedClipId, selectedClipIds, layers, changeLayers, saveLayers, deleteClipFromLayer, deleteClipsByIds, rippleDeleteClipFromLayer, splitSelectedClip, duplicateClipOnLayer, nudgeClipOnLayer, playheadMs, seekTo, durationMs, previewAxis, setPreviewAxis]);

  // W-070 CLIP-ADD: import a media file into <project>/media/, probe (kind +
  // duration), then append a clip to the right layer. Shared by the file picker
  // and the Library picker (W-070.13) — both hand a path + kind + duration.
  const addMediaClip = useCallback(
    async (layerId: string | undefined, path: string, rawKind: string, durationMsIn: number, startMs?: number) => {
      if (!projectId) return;
      const kind: LayerKind = rawKind === "audio" ? "audio" : rawKind === "image" ? "image" : "video";
      const rel = await invoke<string>("recorder_project_media_import", { projectId, path });
      // Resolve the destination layer: explicit id, else a same-kind layer,
      // else the selected one, else append a fresh layer of that kind.
      // Kind gate (F-7): a drop/pick of an explicit lane must match its media
      // type — audio only on audio lanes, visual only on video/image lanes.
      const isAudioKind = (k: string) => k === "audio";
      const wantsVisual = (k: string) => k === "video" || k === "image";
      const compatible = (lane: TrackLayer, k: string) =>
        isAudioKind(lane.kind) ? isAudioKind(k) : wantsVisual(lane.kind) ? wantsVisual(k) : true;
      let target = layerId ? layers.find((l) => l.id === layerId && compatible(l, kind)) : undefined;
      if (!target) target = layers.find((l) => l.kind === kind);
      if (!target) target = layers.find((l) => l.id === selectedTrackId && compatible(l, kind));
      let next = layers;
      let destId: string;
      if (target) {
        destId = target.id;
      } else {
        const base = t(kind === "audio" ? "Audio track" : kind === "image" ? "Image track" : "Video track");
        const taken = layers.map((l) => l.name);
        let name = base;
        let n = 2;
        while (taken.includes(name)) name = `${base} ${n++}`;
        next = addLayer(layers, kind, name);
        destId = next[next.length - 1].id;
      }
      const srcOut = Math.max(1, durationMsIn || (kind === "image" ? 5000 : 3000));
      // Place the clip at the drop point (media-bin drag) or the playhead
      // (pickers), clamped to the output duration.
      const start = Math.min(startMs ?? playheadMs, Math.max(0, durationMs - 1));
      const clip = newClip(rel, srcOut, start);
      changeLayers(appendClip(next, destId, clip));
      setSelectedTrackId(destId);
      setSelectedClipIds([clip.id]);
      notify(t("Clip added"), t("Media imported into the project"));
    },
    [projectId, layers, selectedTrackId, playheadMs, durationMs, changeLayers],
  );

  // W-073 P2c: media-bin card dropped on the timeline — import at the drop
  // position on the lane under the cursor (Concat `media:{id}` drop).
  const dropMediaOnTimeline = useCallback(
    (payload: { path: string; kind: string; durMs: number }, layerId: string | null, atMs: number) => {
      void addMediaClip(layerId ?? undefined, payload.path, payload.kind, payload.durMs, atMs);
    },
    [addMediaClip],
  );

  const [clipImporting, setClipImporting] = useState(false);
  // Guard against a second import starting before React commits the state
  // update (double-click / fast pick) — the ref flips synchronously (F-D4).
  const clipImportingRef = useRef(false);
  const importClip = useCallback(
    async (layerId?: string) => {
      if (!projectId || clipImportingRef.current) return;
      clipImportingRef.current = true;
      try {
        setClipImporting(true);
        const picked = await invoke<{ path: string; kind: string; durationMs: number } | null>(
          "recorder_project_media_pick",
          {},
        );
        if (!picked) return;
        await addMediaClip(layerId, picked.path, picked.kind, picked.durationMs);
      } catch (e) {
        notify(t("Couldn't add clip"), String(e));
      } finally {
        clipImportingRef.current = false;
        setClipImporting(false);
      }
    },
    [projectId, addMediaClip],
  );

  // W-070.18: a file dragged from the OS onto the timeline. Probe by path (no
  // picker dialog), then import + append to the lane under the cursor (or a
  // matching layer). Same import path as the pickers.
  const dropFileOnTimeline = useCallback(
    async (path: string, layerId: string | null) => {
      if (!projectId || clipImportingRef.current) return;
      clipImportingRef.current = true;
      try {
        setClipImporting(true);
        const info = await invoke<{ path: string; kind: string; durationMs: number }>(
          "recorder_probe_media",
          { path },
        );
        await addMediaClip(layerId ?? undefined, info.path, info.kind, info.durationMs);
      } catch (e) {
        notify(t("Couldn't add clip"), String(e));
      } finally {
        clipImportingRef.current = false;
        setClipImporting(false);
      }
    },
    [projectId, addMediaClip],
  );

  // Stable handle for the OS drop (F-8: TracksPanel re-subscribes whenever the
  // prop identity changes, so an inline arrow caused unsubscribe/subscribe churn).
  const handleDropFile = useCallback(
    (path: string, layerId: string | null) => void dropFileOnTimeline(path, layerId),
    [dropFileOnTimeline],
  );

  // W-070.13: add a clip straight from a Library asset (in-place ref — the
  // library stores absolute paths, so we import asset.path, no assetId needed).
  const [libPickerOpen, setLibPickerOpen] = useState(false);
  const addFromLibrary = useCallback(
    async (asset: Asset) => {
      if (!projectId || clipImportingRef.current) return;
      clipImportingRef.current = true;
      setLibPickerOpen(false);
      try {
        setClipImporting(true);
        const kind = asset.type === "audio" ? "audio" : asset.type === "image" ? "image" : "video";
        const durMs = Math.round((asset.durS ?? 0) * 1000);
        await addMediaClip(undefined, asset.path, kind, durMs);
      } catch (e) {
        notify(t("Couldn't add clip"), String(e));
      } finally {
        clipImportingRef.current = false;
        setClipImporting(false);
      }
    },
    [projectId, addMediaClip],
  );

  // Canvas drawing state
  const [isDrawing, setIsDrawing] = useState(false);
  const [drawingKind, setDrawingKind] = useState<"text" | "box">("text");
  const [drawingStart, setDrawingStart] = useState<{ x: number; y: number }>({ x: 0, y: 0 });
  const [drawingCurrent, setDrawingCurrent] = useState<{ x: number; y: number }>({ x: 0, y: 0 });
  const [drawingBox, setDrawingBox] = useState<{ x: number; y: number; w: number; h: number } | null>(null);
  const [drawingText, setDrawingText] = useState<{ x: number; y: number } | null>(null);

  const load = useCallback(async () => {
    if (!projectId) {
      setAnnotations([]);
      return;
    }
    try {
      const data = await invoke<{ items: AnnotationItem[] }>("recorder_project_annotations_get", { projectId });
      setAnnotations(data.items ?? []);
    } catch {
      setAnnotations([]);
    }
  }, [projectId]);

  useEffect(() => {
    void load();
  }, [load]);

  const loadProject = useCallback(async (keepHistory = false) => {
    if (!projectId) {
      setLoading(false);
      return;
    }
    try {
      setLoading(true);
      const proj = await invoke<Project>("recorder_project_get", { projectId });
      setProject(proj);
      const m = await invoke<ProjectMeta>("recorder_project_meta_get", { projectId });
      setMeta(m);
      try {
        const aid = await invoke<number | null>("recorder_project_asset_id", { projectId });
        if (aid) setAssetId(aid);
      } catch {}
      // v2 multi-track layers (layers.json). Absent → empty array.
      try {
        const doc = await invoke<{
          layers?: TrackLayer[];
          textClipStyles?: Record<string, CaptionStyle>;
          markers?: TrackMarker[];
          sequences?: { id: string; name: string }[];
          activeSequence?: number;
        }>("recorder_project_layers_get", { projectId });
        const nextLayers = Array.isArray(doc?.layers) ? normalizeLayers(doc.layers) : [];
        layersRef.current = nextLayers;
        setLayers(nextLayers);
        textClipStylesRef.current = doc?.textClipStyles ?? {};
        setTextClipStyles(doc?.textClipStyles ?? {});
        const nextMarkers = Array.isArray(doc?.markers) ? doc.markers : [];
        markersRef.current = nextMarkers;
        setMarkers(nextMarkers);
        // W-073-P2e: v2 sequences — the tab strip reads id/name only;
        // content always comes from the top-level mirror (active seq).
        const seqs = Array.isArray(doc?.sequences)
          ? doc.sequences.map((s, i) => ({ id: s.id || `seq_${i}`, name: s.name || `Sequence ${i + 1}` }))
          : [];
        setSequences(seqs.length ? seqs : [{ id: "seq_1", name: "Sequence 1" }]);
        setActiveSeq(
          typeof doc?.activeSequence === "number" && doc.activeSequence >= 0 && doc.activeSequence < seqs.length
            ? doc.activeSequence
            : 0,
        );
        setLayersDirty(false);
        // Fresh load is the baseline — no history to undo back to. A template
        // apply reloads the replaced doc but keeps the snapshot pushed before
        // it, so one Ctrl+Z restores the prior timeline.
        if (!keepHistory) {
          historyRef.current = [];
          futureRef.current = [];
          pendingHistoryRef.current = null;
          setCanUndo(false);
          setCanRedo(false);
        } else {
          setCanUndo(historyRef.current.length > 0);
          setCanRedo(futureRef.current.length > 0);
        }
      } catch {
        setLayers([]);
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setLoading(false);
    }
  }, [projectId]);

  useEffect(() => {
    void loadProject();
  }, [loadProject]);
  // W-073-P2e: sequence ops — every mutation reloads the project doc so
  // the mirror (layers/markers) and the tab list stay consistent. Doc-
  // level ops bypass the layers undo history by design.
  const seqBusyRef = useRef(false);
  const runSequenceOp = useCallback(
    async (op: () => Promise<unknown>) => {
      if (seqBusyRef.current || !projectId) return;
      seqBusyRef.current = true;
      try {
        await op();
        await loadProject();
      } catch (e) {
        notify(t("Couldn't update sequences"), String(e));
      } finally {
        seqBusyRef.current = false;
      }
    },
    [projectId, loadProject],
  );
  const seqSelect = useCallback(
    (i: number) => runSequenceOp(() => invoke("recorder_project_sequence_select", { projectId, index: i })),
    [projectId, runSequenceOp],
  );
  const seqAdd = useCallback(
    () => runSequenceOp(() => invoke("recorder_project_sequence_add", { projectId })),
    [projectId, runSequenceOp],
  );
  const seqDuplicate = useCallback(
    () => runSequenceOp(() => invoke("recorder_project_sequence_duplicate", { projectId, index: activeSeq })),
    [projectId, activeSeq, runSequenceOp],
  );
  const seqDelete = useCallback(
    () => runSequenceOp(() => invoke("recorder_project_sequence_delete", { projectId, index: activeSeq })),
    [projectId, activeSeq, runSequenceOp],
  );
  const seqRename = useCallback(
    (i: number, name: string) =>
      runSequenceOp(() => invoke("recorder_project_sequence_rename", { projectId, index: i, name })),
    [projectId, runSequenceOp],
  );

  // Preset dropdown comes from the engine catalog (12 presets incl. 4:5 and
  // layout-ladder variants); EXPORT_PRESETS is only the offline fallback.
  useEffect(() => {
    let dead = false;
    invoke<{ id: string; label: string; description: string }[]>("editor_export_presets")
      .then((list) => {
        if (dead || !list?.length) return;
        setExportPresets(list.map((p) => ({ value: p.id, label: p.label, description: p.description })));
      })
      .catch(() => {});
    return () => {
      dead = true;
    };
  }, []);

  const handleBack = () => go("library");

  const handleTranscribe = useCallback(async () => {
    if (!projectId || transcribing) return;
    try {
      setTranscribing(true);
      await invoke("recorder_project_transcribe", { projectId, lang: null });
      setTranscribeDone(true);
      notify(t("Transcribe completed"), t("Transcript saved"));
    } catch (e) {
      notify(t("Couldn't do that"), String(e));
    } finally {
      setTranscribing(false);
    }
  }, [projectId, transcribing]);

  // Reload layers.json from disk (used after narration writes the layer).
  const reloadLayers = useCallback(async () => {
    if (!projectId) return;
    try {
      const doc = await invoke<{
        layers?: TrackLayer[];
        textClipStyles?: Record<string, CaptionStyle>;
        markers?: TrackMarker[];
      }>("recorder_project_layers_get", { projectId });
      const next = Array.isArray(doc?.layers) ? normalizeLayers(doc.layers) : [];
      layersRef.current = next;
      setLayers(next);
      textClipStylesRef.current = doc?.textClipStyles ?? {};
      setTextClipStyles(doc?.textClipStyles ?? {});
      const nextMarkers = Array.isArray(doc?.markers) ? doc.markers : [];
      markersRef.current = nextMarkers;
      setMarkers(nextMarkers);
      setLayersDirty(false);
      historyRef.current = [];
      futureRef.current = [];
      pendingHistoryRef.current = null;
      syncHistoryFlags();
    } catch {
      /* keep current state */
    }
  }, [projectId]);

  // W-070.20: ffmpeg scene-score pass over the first media clip (fallback
  // screen.mp4) → backend appends "Scene N" markers to layers.json.
  const detectScenes = useCallback(async () => {
    if (!projectId || sceneDetecting) return;
    const file =
      layers.flatMap((l) => l.clips).find((c) => !c.text && c.source.file)?.source.file ??
      "screen.mp4";
    try {
      setSceneDetecting(true);
      // Persist pending edits first — the backend appends markers on disk and
      // reloadLayers would otherwise resurrect a stale baseline.
      if (layersDirty) {
        await invoke("recorder_project_layers_save", { projectId, layers, textClipStyles, markers });
        setLayersDirty(false);
      }
      const res = await invoke<{ cuts: number[]; added: number }>(
        "recorder_project_scene_markers",
        { projectId, file, threshold: null },
      );
      await reloadLayers();
      notify(
        t("Scene detection finished"),
        res.added > 0 ? t("{n} scene markers added", { n: res.added }) : t("No new scene cuts found"),
      );
    } catch (e) {
      notify(t("Couldn't do that"), errText(e));
    } finally {
      setSceneDetecting(false);
    }
  }, [projectId, sceneDetecting, layers, layersDirty, textClipStyles, markers, reloadLayers]);

  // W-070.20b: detect silence ranges (ffmpeg silencedetect, defaults −35 dB /
  // 0.5 s) and open the range dialog. Cut applies the checked ranges to the
  // timeline segments + ripples clips (backend), then reloads.
  const detectSilences = useCallback(async () => {
    if (!projectId || silenDetecting) return;
    const file =
      layers.flatMap((l) => l.clips).find((c) => !c.text && c.source.file)?.source.file ??
      "screen.mp4";
    try {
      setSilenDetecting(true);
      const res = await invoke<{ ranges: { startMs: number; endMs: number; durationMs: number }[]; cached?: boolean }>(
        "recorder_project_silences",
        { projectId, file, noiseDb: -35, minDurMs: 500 },
      );
      const ranges = res?.ranges ?? [];
      setSilenceRanges(ranges);
      setSilenceChecked(new Set(ranges.map((_, i) => i)));
      setSilenceOpen(true);
    } catch (e) {
      notify(t("Couldn't detect silences"), errText(e));
    } finally {
      setSilenDetecting(false);
    }
  }, [projectId, silenDetecting, layers]);

  const cutSelectedSilences = useCallback(async () => {
    if (!projectId) return;
    const picked = silenceRanges.filter((_, i) => silenceChecked.has(i));
    if (!picked.length) {
      notify(t("Select at least one silence to cut"));
      return;
    }
    try {
      // F-1 (CODEX-w0701920): the backend rewrites layers.json on disk — persist
      // pending edits first or they are silently lost, same as detectScenes.
      if (layersDirty) {
        await invoke("recorder_project_layers_save", { projectId, layers, textClipStyles, markers });
        setLayersDirty(false);
      }
      const res = await invoke<{ removedMs: number; keptMs: number; segments: number; clipsDropped: number; clipsSplit: number }>(
        "recorder_project_cut_silences",
        { projectId, ranges: picked.map((r) => ({ startMs: r.startMs, endMs: r.endMs })) },
      );
      setSilenceOpen(false);
      // The cut rewrites timeline segments + ripples layers on disk → reload.
      await reloadLayers();
      // F-2: project.timeline.segments (overview/minimap) changed too — refetch.
      try {
        setProject(await invoke<Project>("recorder_project_get", { projectId }));
      } catch {}
      notify(
        t("Silences cut"),
        t("{n} cut · removed {sec}s", { n: picked.length, sec: (res?.removedMs ?? 0) / 1000 }),
      );
    } catch (e) {
      notify(t("Couldn't cut silences"), errText(e));
    }
  }, [projectId, silenceRanges, silenceChecked, reloadLayers, layersDirty, layers, textClipStyles, markers]);

  // Relink a clip whose source media went missing: pick a replacement file, let
  // the backend rewrite every clip pointing at the old path, then reload.
  const relinkClip = useCallback(
    async (_layerId: string, _clipId: string, oldFile: string) => {
      if (!projectId) return;
      try {
        const picked = await invoke<{ path: string } | null>("recorder_project_media_pick", {});
        if (!picked) return;
        const res = await invoke<{ relinked: number; file: string }>("recorder_project_media_relink", {
          projectId,
          oldFile,
          path: picked.path,
        });
        await reloadLayers();
        notify(t("Media relinked"), t("{count} clip(s) updated", { count: res?.relinked ?? 0 }));
      } catch (e) {
        notify(t("Couldn't relink media"), errText(e));
      }
    },
    [projectId, reloadLayers],
  );

  // Detach a clip's audio into its own audio track (backend recorder_cmds
  // `recorder_project_detach_audio` extracts media/<stem>-audio.m4a and appends
  // an audio clip itself, then persists layers.json). We reload to pick it up.
  const detachAudio = useCallback(
    async (_layerId: string, clipId: string) => {
      if (!projectId) return;
      try {
        await invoke("recorder_project_detach_audio", { projectId, clipId });
        await reloadLayers();
        notify(t("Audio detached"), t("Added as a new audio track"));
      } catch (e) {
        notify(t("Couldn't detach audio"), errText(e));
      }
    },
    [projectId, reloadLayers],
  );

  // Add a text clip at the playhead. Reuses the first `kind:"text"` layer, or
  // creates one; the clip spans the whole timeline and carries an inline payload.
  const addTextClip = useCallback((opts?: { text?: string; style?: string | null }) => {
    const srcOut = Math.max(1, durationMs);
    const start = Math.min(playheadMs, Math.max(0, durationMs - 1));
    const clip = newTextClip(opts?.text ?? t("Text"), srcOut, start);
    if (opts?.style) clip.text = { ...clip.text!, style: opts.style };
    let textLayer = layers.find((l) => l.kind === "text");
    let next: TrackLayer[];
    if (textLayer) {
      next = appendClip(layers, textLayer.id, clip);
    } else {
      const base = t("Text");
      const taken = layers.map((l) => l.name);
      let name = base;
      let n = 2;
      while (taken.includes(name)) name = `${base} ${n++}`;
      next = addLayer(layers, "text", name);
      textLayer = next[next.length - 1];
      next = appendClip(next, textLayer.id, clip);
    }
    changeLayers(next);
    setSelectedTrackId(textLayer.id);
    setSelectedClipIds([clip.id]);
  }, [layers, durationMs, playheadMs, changeLayers]);

  // Update the selected text clip's inline payload.
  const changeTextClip = useCallback(
    (patch: Partial<TextClip>) => {
      if (!selectedClipId) return;
      const owner = layers.find((l) => l.clips.some((c) => c.id === selectedClipId));
      if (!owner) return;
      const next = layers.map((l) => (l.id === owner.id ? setTextClip(l, selectedClipId, patch) : l));
      if (next.some((l, i) => l !== layers[i])) changeLayers(next);
    },
    [layers, selectedClipId, changeLayers],
  );

  // Edit a named text-clip style in textClipStyles (persisted via layers_save,
  // backend 059bd43). Creates the style from the default when absent.
  const changeTextStyle = useCallback(
    (name: string, patch: Partial<CaptionStyle>) => {
      commitDocEdit();
      const prev = textClipStylesRef.current;
      const next = { ...prev, [name]: { ...(prev[name] ?? DEFAULT_CAPTION_STYLE), ...patch } };
      textClipStylesRef.current = next;
      setTextClipStyles(next);
      setLayersDirty(true);
    },
    [commitDocEdit],
  );

  // Timeline markers (→ chapters on export, backend c48937d). Add at the
  // playhead, remove, and they persist via layers_save.
  const addMarkerAtPlayhead = useCallback(() => {
    commitDocEdit();
    const name = nextChapterName(markersRef.current, (n) => t("Chapter {n}", { n }));
    const next = addMarker(markersRef.current, playheadMs, name);
    markersRef.current = next;
    setMarkers(next);
    setLayersDirty(true);
  }, [commitDocEdit, playheadMs]);

  // Double-click on empty ruler space: drop a marker exactly there (same auto
  // name + one undo step as the playhead button).
  const addMarkerAt = useCallback(
    (atMs: number) => {
      commitDocEdit();
      const name = nextChapterName(markersRef.current, (n) => t("Chapter {n}", { n }));
      const next = addMarker(markersRef.current, atMs, name);
      markersRef.current = next;
      setMarkers(next);
      setLayersDirty(true);
    },
    [commitDocEdit],
  );

  // Drag a marker along the ruler. A dedicated baseline ref keeps this
  // independent of the clip-drag `pendingHistoryRef`; one whole drag = one Ctrl+Z.
  const pendingMarkerBaseRef = useRef<EditorSnapshot | null>(null);
  const moveMarkerTo = useCallback((id: string, atMs: number, transient = false) => {
    const next = moveMarker(markersRef.current, id, atMs);
    if (next === markersRef.current) return;
    if (transient) {
      if (pendingMarkerBaseRef.current === null) pendingMarkerBaseRef.current = snapshot();
    } else {
      commitDocEdit();
    }
    markersRef.current = next;
    setMarkers(next);
    setLayersDirty(true);
  }, [commitDocEdit]);
  const endMarkerDrag = useCallback(() => {
    const base = pendingMarkerBaseRef.current;
    pendingMarkerBaseRef.current = null;
    if (base && base.markers !== markersRef.current) commitHistory(base);
  }, [commitHistory]);
  const cancelMarkerDrag = useCallback(() => {
    const base = pendingMarkerBaseRef.current;
    pendingMarkerBaseRef.current = null;
    if (!base) return;
    markersRef.current = base.markers;
    setMarkers(base.markers);
  }, []);

  const deleteMarker = useCallback((id: string) => {
    commitDocEdit();
    const next = removeMarker(markersRef.current, id);
    markersRef.current = next;
    setMarkers(next);
    setLayersDirty(true);
  }, [commitDocEdit]);

  const renameMarkerAt = useCallback((id: string, name: string) => {
    commitDocEdit();
    const next = renameMarker(markersRef.current, id, name);
    markersRef.current = next;
    setMarkers(next);
    setLayersDirty(true);
  }, [commitDocEdit]);

  const seekMarker = useCallback((atMs: number) => seekTo(atMs), [seekTo]);

  // W-070.26: chapter navigation — jump the playhead to the previous / next
  // marker (clamped at the ends). Shared by the header buttons and keys.
  const chapterPrev = useCallback(() => {
    const at = prevMarkerMs(markersRef.current, playheadMs);
    if (at !== null) seekTo(at);
  }, [seekTo, playheadMs]);
  const chapterNext = useCallback(() => {
    const at = nextMarkerMs(markersRef.current, playheadMs);
    if (at !== null) seekTo(at);
  }, [seekTo, playheadMs]);

  // W-070.27: copy / paste clip attributes (opacity, fades, speed, transitions).
  // In-memory per editor session; timing and source are never touched.
  const [clipAttrsClipboard, setClipAttrsClipboard] = useState<ClipAttrs | null>(null);
  const copyAttributes = useCallback((clipId: string) => {
    let clip: TrackLayer["clips"][number] | undefined;
    for (const l of layersRef.current) {
      clip = l.clips.find((c) => c.id === clipId);
      if (clip) break;
    }
    if (!clip) return;
    setClipAttrsClipboard(copyClipAttrs(clip));
    notify(t("Attributes copied"), t("Paste them on another clip"));
  }, []);
  const pasteAttributes = useCallback(
    (clipIds: string[]) => {
      const attrs = clipAttrsClipboard;
      if (!attrs || clipIds.length === 0) return;
      const next = applyClipAttrs(layersRef.current, new Set(clipIds), attrs);
      if (next === layersRef.current) return;
      // One undo step for the whole paste across every selected clip.
      changeLayers(next);
      notify(t("Attributes pasted"), t("{n} clips updated", { n: clipIds.length }));
    },
    [clipAttrsClipboard, changeLayers],
  );

  // Update the selected clip's opacity / fades (engine fd75afe: opacity
  // multiplies layer.opacity; fadeIn/OutMs drive ASS \fad + preview alpha).
  const changeClipFx = useCallback(
    (patch: { opacity?: number | null; fadeInMs?: number; fadeOutMs?: number }) => {
      if (!selectedClipId) return;
      const owner = layers.find((l) => l.clips.some((c) => c.id === selectedClipId));
      if (!owner) return;
      const next = layers.map((l) =>
        l.id === owner.id
          ? {
              ...l,
              clips: l.clips.map((c) => (c.id === selectedClipId ? { ...c, ...patch } : c)),
            }
          : l,
      );
      changeLayers(next);
    },
    [layers, selectedClipId, changeLayers],
  );

  // W-073 P3b: generic single-clip patch for the Concat clip inspector
  // (transform/crop/speed/volume/mute/fades/opacity — all persisted via
  // layers_save and consumed by the engine document).
  const patchSelectedClip = useCallback(
    (patch: Partial<TrackClip>) => {
      if (!selectedClipId) return;
      const owner = layers.find((l) => l.clips.some((c) => c.id === selectedClipId));
      if (!owner) return;
      const next = layers.map((l) =>
        l.id === owner.id
          ? { ...l, clips: l.clips.map((c) => (c.id === selectedClipId ? { ...c, ...patch } : c)) }
          : l,
      );
      changeLayers(next);
    },
    [layers, selectedClipId, changeLayers],
  );

  // W-075-P5: patch a clip by id, not just the selected one — the effect-chain
  // "copy to…" writes into another clip. Same merge semantics as the above.
  const patchClipById = useCallback(
    (clipId: string, patch: Partial<TrackClip>) => {
      const owner = layers.find((l) => l.clips.some((c) => c.id === clipId));
      if (!owner) return;
      const next = layers.map((l) =>
        l.id === owner.id
          ? { ...l, clips: l.clips.map((c) => (c.id === clipId ? { ...c, ...patch } : c)) }
          : l,
      );
      changeLayers(next);
    },
    [layers, changeLayers],
  );

  // Generate a narration audio layer from captions.json (tracked task). The
  // backend itself rejects when there is no transcript — we surface that error
  // rather than pre-checking, so the button stays simple.
  const handleNarrate = useCallback(async () => {
    if (!projectId || narrating) return;
    setNarrating(true);
    setNarratePct(0);
    // Best-effort progress: the narrate task streams {kind:"narrate-project"}.
    const off = onEvent("task", (ev) => {
      if (ev.task.kind === "narrate-project" && ev.task.st === "run") setNarratePct(ev.task.pct ?? 0);
    });
    try {
      const res = await invoke<{ clips: number; warnings: string[] }>("recorder_project_narrate", { projectId });
      await reloadLayers();
      if (res?.warnings?.length) {
        notify(t("Narration ready"), res.warnings[0]);
      } else {
        notify(t("Narration ready"), t("Narration tracks added"));
      }
    } catch (e) {
      notify(t("Couldn't generate narration"), String(e));
    } finally {
      off();
      setNarrating(false);
      setNarratePct(0);
    }
  }, [projectId, narrating, reloadLayers]);

  // Map the engine's export stage to a localized label (names from recorder_cmds).
  const stageLabel = (stage: string | null): string => {
    switch (stage) {
      case "probing": return t("Preparing export…");
      case "rendering": return t("Rendering…");
      case "encoding": return t("Encoding…");
      case "muxing": return t("Muxing…");
      case "thumbnailing": return t("Finalizing…");
      default: return t("Exporting…");
    }
  };

  // Compute the absolute output path from the chosen folder + name (engine
  // forces the preset's extension, so the name need not carry one).
  const resolvedOutputPath = (): string | null => {
    if (!exportFolder) return null;
    const name = exportName.trim().replace(/[\\/]/g, "-") || exportPreset;
    return `${exportFolder.replace(/[\\/]+$/, "")}/${name}`;
  };

  const runExport = useCallback(
    async (outputPath: string | null, overwrite: boolean, opts?: ExportSheetOpts) => {
      if (!projectId) return;
      setExporting(true);
      setExportStage(null);
      setExportPct(0);
      setExportTaskId(null);
      // Track the export task for stage progress + cancel.
      const off = onEvent("task", (ev) => {
        if (ev.task.kind !== "export-project") return;
        if (ev.task.st === "run") {
          setExportTaskId(ev.task.id);
          const pct = Math.round(ev.task.pct ?? 0);
          setExportPct(pct);
          // The backend reports stages only as coarse percents (recorder_cmds):
          // probing 5 · rendering 10 · encoding 20–92 · muxing 95 · final 98.
          setExportStage(
            pct < 8 ? "probing" : pct < 20 ? "rendering" : pct < 93 ? "encoding" : pct < 97 ? "muxing" : "thumbnailing",
          );
        }
      });
      try {
        const report = await invoke<ExportReport>("editor_export", {
          projectId,
          presetId: exportPreset,
          includeAnnotations: opts?.includeAnnotations ?? includeAnnotations,
          quality: opts?.quality ?? exportQuality,
          bitrateKbps: opts?.bitrateKbps,
          container: opts?.container,
          videoCodec: opts?.videoCodec,
          fps: opts?.fps,
          resolution: opts?.resolution,
          aspect: opts?.aspect,
          colorRange: opts?.colorRange,
          colorspace: opts?.colorspace,
          pixelFormat: opts?.pixelFormat,
          outputPath,
          overwrite,
        });
        setExportDone(true);
        setExportReport(report ?? null);
        setExportOutput(report?.outputPath ?? null);
        notify(t("Export completed"), report?.ok ? t("Export saved") : t("Export failed"));
      } catch (e) {
        const msg = errText(e);
        // Backend signals a pre-existing file with "output exists" — ask to replace.
        if (/output exists/i.test(msg)) {
          setOverwriteAsk(outputPath ?? "");
        } else {
          notify(t("Couldn't do that"), msg);
        }
      } finally {
        off();
        setExporting(false);
        setExportStage(null);
        setExportPct(0);
        setExportTaskId(null);
      }
    },
    [projectId, exportPreset, exportQuality, includeAnnotations],
  );

  // W-073 P6: export goes through the Concat-parity sheet; handleExport
  // (footer button / future Ctrl+E) just opens it.
  const [exportSheetOpen, setExportSheetOpen] = useState(false);
  const [lastExportOpts, setLastExportOpts] = useState<ExportSheetOpts | null>(null);
  const handleExport = useCallback(() => {
    if (!projectId || exporting) return;
    setExportSheetOpen(true);
  }, [projectId, exporting]);
  // W-073-P2b: refresh the late-bound action refs the keyboard effect calls
  // (Ctrl+I import / Ctrl+E export sheet). No dep array — always current.
  useEffect(() => {
    importClipRef.current = () => void importClip();
    exportSheetRef.current = handleExport;
  });
  const submitSheetExport = useCallback(
    (opts: ExportSheetOpts) => {
      setLastExportOpts(opts);
      void runExport(opts.outputPath ?? null, false, opts);
    },
    [runExport],
  );
  const againSheetExport = useCallback(() => {
    if (!lastExportOpts) return;
    void runExport(lastExportOpts.outputPath ?? null, true, lastExportOpts);
  }, [lastExportOpts, runExport]);

  // W-070.25: export the composited frame at the current playhead as a PNG. The
  // backend renders it (SceneCompositor parity path) and opens a native save
  // dialog; the user chooses the destination, so nothing lands outside it.
  const [frameExporting, setFrameExporting] = useState(false);
  const exportFrame = useCallback(async () => {
    if (!projectId || frameExporting) return;
    setFrameExporting(true);
    try {
      const saved = await invoke<string | null>("editor_export_frame_save", {
        projectId,
        atMs: Math.round(playheadMs),
      });
      if (saved) notify(t("Export completed"), saved);
    } catch (e) {
      notify(t("Couldn't do that"), errText(e));
    } finally {
      setFrameExporting(false);
    }
  }, [projectId, frameExporting, playheadMs]);

  const pickExportFolder = useCallback(async () => {
    try {
      const dir = await invoke<string | null>("pick_folder", { title: t("Choose where to save") });
      if (dir) setExportFolder(dir);
    } catch (e) {
      notify(t("Couldn't choose a folder"), errText(e));
    }
  }, []);

  const cancelExport = useCallback(async () => {
    if (exportTaskId == null) return;
    try {
      await invoke("task_cancel", { id: exportTaskId });
      notify(t("Export canceled"));
    } catch {
      /* best-effort */
    }
  }, [exportTaskId]);

  const handleAdd = () => {
    setEditing(null);
    setShowForm(true);
    setNewKind("text");
    setNewText("");
    setNewStart(0);
    setNewEnd(null);
    setNewX(0);
    setNewY(0);
    setNewW(0);
    setNewH(0);
    setDrawingBox(null);
    setDrawingText(null);
  };

  const handleSave = async () => {
    if (!newText.trim() && newKind === "text") return;
    if (newKind === "box" && (newW <= 0 || newH <= 0)) return;
    setBusy(true);
    const item: AnnotationItem = {
      id: editing?.id ?? `a${Date.now()}`,
      kind: newKind,
      start_ms: newStart,
      end_ms: newEnd ?? undefined,
      text: newText.trim(),
      x: newKind === "text" ? newX : newX,
      y: newKind === "text" ? newY : newY,
      w: newKind === "box" ? newW : 0,
      h: newKind === "box" ? newH : 0,
      color: editing?.color ?? "#FFD400",
      opacity: editing?.opacity ?? 1,
      stroke_px: editing?.stroke_px ?? 3,
      font_size_px: editing?.font_size_px ?? 24,
      filled: editing?.filled ?? false,
    };
    const items = editing
      ? annotations.map((a) => (a.id === editing.id ? item : a))
      : [...annotations, item];
    try {
      await invoke("recorder_project_annotations_save", { projectId, items });
      setAnnotations(items);
      setShowForm(false);
      setEditing(null);
      notify(t("Saved"), t("Annotations saved"));
    } catch (e: any) {
      notify(t("Couldn't save"), String(e).slice(0, 100));
    } finally {
      setBusy(false);
    }
  };

  const handleEdit = (ann: AnnotationItem) => {
    setEditing(ann);
    setShowForm(true);
    setNewKind(ann.kind);
    setNewText(ann.text ?? "");
    setNewStart(ann.start_ms);
    setNewEnd(ann.end_ms ?? null);
    setNewX(ann.x ?? 0);
    setNewY(ann.y ?? 0);
    setNewW(ann.w ?? 0);
    setNewH(ann.h ?? 0);
    setDrawingBox(null);
    setDrawingText(null);
  };

  const handleDelete = async (id: string) => {
    setBusy(true);
    const items = annotations.filter((a) => a.id !== id);
    try {
      await invoke("recorder_project_annotations_save", { projectId, items });
      setAnnotations(items);
      notify(t("Deleted"), t("Annotation deleted"));
    } catch (e: any) {
      notify(t("Couldn't delete"), String(e).slice(0, 100));
    } finally {
      setBusy(false);
    }
  };

  // Canvas drawing handlers
  const handleCanvasMouseDown = (e: React.MouseEvent<HTMLDivElement>) => {
    const rect = videoRef.current?.getBoundingClientRect();
    if (!rect) return;
    const x = (e.clientX - rect.left) / rect.width;
    const y = (e.clientY - rect.top) / rect.height;
    setDrawingStart({ x, y });
    setDrawingCurrent({ x, y });
    setIsDrawing(true);
    setDrawingKind(newKind);
    if (newKind === "box") {
      setDrawingBox({ x, y, w: 0, h: 0 });
    } else {
      setDrawingText({ x, y });
    }
  };

  const handleCanvasMouseMove = (e: React.MouseEvent<HTMLDivElement>) => {
    if (!isDrawing) return;
    const rect = videoRef.current?.getBoundingClientRect();
    if (!rect) return;
    const x = (e.clientX - rect.left) / rect.width;
    const y = (e.clientY - rect.top) / rect.height;
    setDrawingCurrent({ x, y });

    if (drawingKind === "box") {
      setDrawingBox({
        x: Math.min(drawingStart.x, x),
        y: Math.min(drawingStart.y, y),
        w: Math.abs(x - drawingStart.x),
        h: Math.abs(y - drawingStart.y),
      });
    } else {
      setDrawingText({ x, y });
    }
  };

  const handleCanvasMouseUp = () => {
    if (!isDrawing) return;
    setIsDrawing(false);

    if (drawingKind === "box" && drawingBox) {
      const item: AnnotationItem = {
        id: `a${Date.now()}`,
        kind: "box",
        start_ms: newStart,
        end_ms: newEnd ?? undefined,
        text: "",
        x: drawingBox.x,
        y: drawingBox.y,
        w: drawingBox.w,
        h: drawingBox.h,
        color: "#FFD400",
        opacity: 1,
        stroke_px: 3,
        font_size_px: 24,
        filled: false,
      };
      setAnnotations(prev => [...prev, item]);
    }

    if (drawingKind === "text" && drawingText) {
      const item: AnnotationItem = {
        id: `a${Date.now()}`,
        kind: "text",
        start_ms: newStart,
        end_ms: newEnd ?? undefined,
        text: newText.trim(),
        x: drawingText.x,
        y: drawingText.y,
        w: 0,
        h: 0,
        color: "#FFD400",
        opacity: 1,
        stroke_px: 3,
        font_size_px: 24,
        filled: false,
      };
      setAnnotations(prev => [...prev, item]);
    }

    setDrawingBox(null);
    setDrawingText(null);
    setDrawingStart({ x: 0, y: 0 });
    setDrawingCurrent({ x: 0, y: 0 });
  };

  const handleCanvasClick = (e: React.MouseEvent<HTMLDivElement>) => {
    const rect = videoRef.current?.getBoundingClientRect();
    if (!rect) return;
    const x = (e.clientX - rect.left) / rect.width;
    const y = (e.clientY - rect.top) / rect.height;

    const clicked = annotations.find((a) => {
      if (a.kind === "text" && a.text) {
        const inside = x >= (a.x ?? 0) - 0.1 && x <= (a.x ?? 0) + 0.1 && y >= (a.y ?? 0) - 0.1 && y <= (a.y ?? 0) + 0.1;
        return inside;
      }
      if (a.kind === "box" && a.w && a.h) {
        const inside = x >= (a.x ?? 0) && x <= (a.x ?? 0) + (a.w ?? 0) && y >= (a.y ?? 0) && y <= (a.y ?? 0) + (a.h ?? 0);
        return inside;
      }
      return false;
    });

    if (clicked && editing?.id !== clicked.id) {
      handleEdit(clicked);
    } else if (!clicked) {
      setShowForm(true);
      setEditing(null);
    }
  };

  const handleCanvasDoubleClick = (e: React.MouseEvent<HTMLDivElement>) => {
    handleCanvasClick(e);
    setShowForm(true);
  };

  const handleSaveNew = async () => {
    if (!newText.trim() && newKind === "text") return;
    if (newKind === "box" && (newW <= 0 || newH <= 0)) return;
    setBusy(true);
    const item: AnnotationItem = {
      id: editing?.id ?? `a${Date.now()}`,
      kind: newKind,
      start_ms: newStart,
      end_ms: newEnd ?? undefined,
      text: newText.trim(),
      x: newKind === "text" ? newX : newX,
      y: newKind === "text" ? newY : newY,
      w: newKind === "box" ? newW : 0,
      h: newKind === "box" ? newH : 0,
      color: editing?.color ?? "#FFD400",
      opacity: editing?.opacity ?? 1,
      stroke_px: editing?.stroke_px ?? 3,
      font_size_px: editing?.font_size_px ?? 24,
      filled: editing?.filled ?? false,
    };
    const items = editing
      ? annotations.map((a) => (a.id === editing.id ? item : a))
      : [...annotations, item];
    try {
      await invoke("recorder_project_annotations_save", { projectId, items });
      setAnnotations(items);
      setShowForm(false);
      setEditing(null);
      notify(t("Saved"), t("Annotations saved"));
    } catch (e: any) {
      notify(t("Couldn't save"), String(e).slice(0, 100));
    } finally {
      setBusy(false);
    }
  };

  const handleFormCancel = () => {
    setShowForm(false);
    setEditing(null);
    setDrawingBox(null);
    setDrawingText(null);
    setDrawingStart({ x: 0, y: 0 });
    setDrawingCurrent({ x: 0, y: 0 });
  };

  // W-070.13/W-073 P1+P2c: inspector column width persists in localStorage
  // and resizes by dragging the divider on its left edge (240–560px).
  const [inspW, setInspW] = useState<number>(() => {
    try {
      const v = Number(window.localStorage.getItem("cp.editor.inspW"));
      if (Number.isFinite(v) && v >= 240 && v <= 560) return v;
    } catch {
      /* ignore */
    }
    return 300;
  });
  // W-073 P2g: media-bin column width — same persisted-resize pattern as the
  // inspector (200–560px), handle on the bin's right edge.
  const [mediaW, setMediaW] = useState<number>(() => {
    try {
      const v = Number(window.localStorage.getItem("cp.editor.mediaW"));
      if (Number.isFinite(v) && v >= 200 && v <= 560) return v;
    } catch {
      /* ignore */
    }
    return 280;
  });
  const beginMediaResize = useCallback(
    (e: React.PointerEvent) => {
      e.preventDefault();
      const startX = e.clientX;
      const startW = mediaW;
      const move = (ev: PointerEvent) => {
        // Dragging right widens the bin (it sits on the left edge).
        setMediaW(Math.min(560, Math.max(200, startW + (ev.clientX - startX))));
      };
      const up = () => {
        window.removeEventListener("pointermove", move);
        window.removeEventListener("pointerup", up);
        setMediaW((w) => {
          try {
            window.localStorage.setItem("cp.editor.mediaW", String(w));
          } catch {
            /* ignore */
          }
          return w;
        });
      };
      window.addEventListener("pointermove", move);
      window.addEventListener("pointerup", up);
    },
    [mediaW],
  );

  const beginInspResize = useCallback(
    (e: React.PointerEvent) => {
      e.preventDefault();
      const startX = e.clientX;
      const startW = inspW;
      const move = (ev: PointerEvent) => {
        // Dragging left widens the inspector (it sits on the right edge).
        setInspW(Math.min(560, Math.max(240, startW + (startX - ev.clientX))));
      };
      const up = () => {
        window.removeEventListener("pointermove", move);
        window.removeEventListener("pointerup", up);
        setInspW((w) => {
          try {
            window.localStorage.setItem("cp.editor.inspW", String(w));
          } catch {
            /* ignore */
          }
          return w;
        });
      };
      window.addEventListener("pointermove", move);
      window.addEventListener("pointerup", up);
    },
    [inspW],
  );

  // W-073 fix: the persisted column widths (up to 560 each) must not collapse
  // the centre pane at the 640px window minimum — clamp them to the live shell
  // width (2-gutter budget) so preview+timeline always keeps CENTER_MIN_PX.
  //
  // A callback ref (not `useEffect([])`) is essential here: `.cx-shell` only
  // renders once `project` has loaded, so on first mount `ref.current` is null
  // and a mount-only effect would never attach the observer (shellW stuck at 0
  // → clamp never applied). The callback ref fires exactly when the node is
  // added/removed, so the observer attaches whenever the shell actually mounts.
  const shellRoRef = useRef<ResizeObserver | null>(null);
  const [shellW, setShellW] = useState(0);
  const shellRef = useCallback((el: HTMLDivElement | null) => {
    shellRoRef.current?.disconnect();
    shellRoRef.current = null;
    if (!el) return;
    if (typeof ResizeObserver !== "undefined") {
      const ro = new ResizeObserver((entries) => {
        // contentRect = content-box width (padding excluded) — the grid's
        // available width, matching the `avail = shellW - gap` maths below.
        setShellW(entries[0]?.contentRect.width ?? 0);
      });
      ro.observe(el); // fires an initial callback with the current size
      shellRoRef.current = ro;
    } else {
      // No ResizeObserver: read the content-box width directly so it matches
      // the `avail = shellW - 16` maths (clientWidth is border-box and would
      // overestimate by the 16px shell padding).
      const cs = getComputedStyle(el);
      const padX =
        (parseFloat(cs.paddingLeft) || 0) + (parseFloat(cs.paddingRight) || 0);
      setShellW(Math.max(0, el.clientWidth - padX));
    }
  }, []);
  // Disconnect on final unmount: React calls the callback ref with null when
  // the node leaves, but a full component unmount isn't guaranteed to — this
  // guarantees the observer is released.
  useEffect(() => () => shellRoRef.current?.disconnect(), []);
  const [effMediaW, effInspW] = useMemo(() => {
    // `.cx-shell` packs var(--cx-seat-gap) = 8px, and the grid gap between
    // columns is the same 8px on each side of the centre → 16px net.
    const avail = shellW > 0 ? shellW - 16 : Number.POSITIVE_INFINITY;
    return clampSideColumns(mediaW, inspW, avail);
  }, [shellW, mediaW, inspW]);

  // W-073 P1: inspector header derives from the current selection.
  const inspLayer = layers.find((l) => l.id === selectedTrackId) ?? null;
  const inspClip = selectedClipId
    ? layers.flatMap((l) => l.clips).find((c) => c.id === selectedClipId) ?? null
    : null;
  const editorFps = meta?.fps || project?.capture.fps || 30;
  const inspectorTitle = inspLayer?.name ?? t("Inspector");
  const inspectorSub = inspClip
    ? `${t("Clip")} · ${formatTimecode(Math.max(0, inspClip.srcOutMs - inspClip.srcInMs), editorFps)}`
    : inspLayer
      ? t("Track")
      : t("Select a clip or track");

  // W-073 P3c: Concat tab strip (spec 03 §1) — audio-only lanes get just
  // Audio; visual media gets Video+Audio. Text clips keep the legacy
  // TrackInspector (its own text/style panels).
  const inspClipLayer = inspClip
    ? layers.find((l) => l.clips.some((c) => c.id === inspClip.id)) ?? null
    : null;
  const inspClipIsMedia = !!inspClip && inspClip.source.file !== "";
  const inspClipIsAudioOnly = inspClipIsMedia && renderLaneKind(inspClipLayer?.kind ?? "") === "audio";
  const inspectorTabs = inspClipIsMedia
    ? inspClipIsAudioOnly
      ? [{ id: "audio", label: t("Audio") }]
      : [
          { id: "video", label: t("Video") },
          { id: "audio", label: t("Audio") },
        ]
    : undefined;
  const inspectorActiveTab =
    inspectorTabs && !inspectorTabs.some((tb) => tb.id === inspTab) ? inspectorTabs[0].id : inspTab;

  // W-073 P7a: Concat app menus (File/Edit/View) — same actions as the
  // keymap, with live shortcut hints (spec 01 §TitleBar, 07-keymap).
  const hasClipSel = selectedClipIds.length > 0 || !!selectedClipId;
  const selIds = () => (selectedClipIds.length ? selectedClipIds : selectedClipId ? [selectedClipId] : []);
  const editorMenus: MenuDef[] = [
    {
      id: "file",
      label: t("File"),
      items: [
        { label: t("Save"), shortcut: actionHint("save"), onSelect: () => void saveLayers() },
        { label: t("Import media"), shortcut: actionHint("import"), disabled: clipImporting, onSelect: () => importClipRef.current() },
        { label: "", sep: true },
        { label: t("Export"), shortcut: actionHint("export"), disabled: exporting, onSelect: () => exportSheetRef.current() },
      ],
    },
    {
      id: "edit",
      label: t("Edit"),
      items: [
        { label: t("Undo"), shortcut: actionHint("undo"), disabled: !canUndo, onSelect: undo },
        { label: t("Redo"), shortcut: actionHint("redo"), disabled: !canRedo, onSelect: redo },
        { label: "", sep: true },
        {
          label: t("Copy"),
          shortcut: actionHint("copy"),
          disabled: !hasClipSel,
          onSelect: () => {
            clipClipboardRef.current = copyClipsForPaste(layers, selIds());
          },
        },
        {
          label: t("Paste"),
          shortcut: actionHint("paste"),
          onSelect: () => {
            const res = pasteClipsAt(layers, clipClipboardRef.current, playheadMs);
            if (res) {
              changeLayers(res.next);
              setSelectedClipIds(res.pastedIds);
            }
          },
        },
        { label: "", sep: true },
        {
          label: t("Delete"),
          shortcut: actionHint("delete"),
          disabled: !hasClipSel,
          onSelect: () => deleteClipsByIds(selIds()),
        },
      ],
    },
    {
      id: "view",
      label: t("View"),
      items: [
        { label: t("Zoom in"), shortcut: actionHint("zoom-in"), onSelect: () => timelineZoomRef.current?.zoomIn() },
        { label: t("Zoom out"), shortcut: actionHint("zoom-out"), onSelect: () => timelineZoomRef.current?.zoomOut() },
        { label: "", sep: true },
        { label: t("Snap to clip edges"), shortcut: actionHint("snap-toggle"), onSelect: () => setSnapOn((v) => !v) },
        { label: "", sep: true },
        { label: t("Keyboard shortcuts"), shortcut: "?", onSelect: () => setCheatsheetOpen(true) },
      ],
    },
  ];

  return (
    <main className="cp-main cp-editor">
      <div className="cp-col cp-page">
        <div className="cp-editor-body">
          {loading ? (
            <div className="cp-pane cp-editor-hero">
              <h2>{t("Loading project…")}</h2>
              <p>{t("Opening project {projectId}…", { projectId })}</p>
            </div>
          ) : error ? (
            <div className="cp-pane cp-editor-hero">
              <h2>{t("Couldn't load project")}</h2>
              <p>{error}</p>
              <Button variant="secondary" onClick={handleBack}>{t("Back to Library")}</Button>
            </div>
          ) : project ? (
            /* W-073 P1: Concat dock layout — media | preview+timeline | inspector. */
            <div
              ref={shellRef}
              className="cx-theme cx-shell"
              style={{
                // Centre keeps a hard 280px floor so it can never collapse to
                // 0 even if the JS clamp briefly lags a resize (the sides are
                // also clamped to the live shell width above).
                gridTemplateColumns: `${effMediaW}px minmax(280px, 1fr) ${effInspW}px`,
              }}
            >
              <TitleBar
                title={project.title || t("Editor")}
                projectId={projectId}
                saving={layersSaving}
                dirty={layersDirty}
                markersCount={markers.length}
                menus={editorMenus}
                onBack={handleBack}
                onChapterPrev={chapterPrev}
                onChapterNext={chapterNext}
                onShortcuts={() => setCheatsheetOpen(true)}
                onExport={() => setExportSheetOpen(true)}
                exporting={exporting}
              />
              <div className="cx-dock-media">
                <MediaPane
                  busy={clipImporting}
                  onPick={(a) => void addFromLibrary(a)}
                  onImport={() => void importClip()}
                  layers={layers}
                  selectedClipId={selectedClipId}
                  onPatchClip={patchSelectedClip}
                  onPatchClipById={patchClipById}
                  onLayersChange={changeLayers}
                  projectId={projectId}
                  captionStyles={textClipStyles}
                  onTemplateApplied={() => void loadProject(true)}
                  onTemplateBeforeApply={commitDocEdit}
                  onAddTextClip={(style) => addTextClip({ style })}
                />
                <div
                  className="cx-pane-resize cx-resize-right"
                  role="separator"
                  aria-orientation="vertical"
                  aria-label={t("Resize media bin")}
                  onPointerDown={beginMediaResize}
                />
              </div>
              <PreviewPane
                sizeLabel={`${project.capture.width} × ${project.capture.height}`}
                rateLabel={`${editorFps} fps`}
                clipName={inspClip ? inspectorTitle : undefined}
                videoRef={videoRef}
                playheadMs={hoverMs ?? playheadMs}
                durationMs={durationMs}
                fps={editorFps}
                onSeek={seekTo}
                onSaveFrame={() => void exportFrame()}
                savingFrame={frameExporting}
              >
              <VideoPreview
                project={project}
                meta={meta}
                annotations={annotations}
                onCanvasMouseDown={handleCanvasMouseDown}
                onCanvasMouseMove={handleCanvasMouseMove}
                onCanvasMouseUp={handleCanvasMouseUp}
                onCanvasClick={handleCanvasClick}
                onCanvasDoubleClick={handleCanvasDoubleClick}
                videoRef={videoRef}
                playheadMs={playheadMs}
                durationMs={durationMs}
                onPlayhead={engineLive ? () => {} : setPlayhead}
                onDuration={setDuration}
                onSeek={seekTo}
                isDrawing={isDrawing}
                drawingBox={drawingBox}
                drawingText={drawingText}
              />
              <CursorOverlay project={project} />
              </PreviewPane>
              <section className="cx-pane cx-timeline-pane">
                <TimelineView project={project} />
                {/* W-073-P2e: Concat timeline tabs — one per sequence
                    (layers.json v2). Double-click renames; +/duplicate/
                    delete act on the active tab. */}
                <div className="cx-seq-tabs" role="tablist">
                  {sequences.map((s, i) => (
                    <button
                      key={s.id}
                      type="button"
                      role="tab"
                      aria-selected={i === activeSeq}
                      className="cx-seq-tab"
                      data-active={i === activeSeq ? "" : undefined}
                      onClick={() => void seqSelect(i)}
                      onDoubleClick={() => {
                        const name = window.prompt(t("Sequence name"), s.name);
                        if (name && name.trim() && name.trim() !== s.name) void seqRename(i, name.trim());
                      }}
                      title={t("Double-click to rename")}
                    >
                      {s.name}
                    </button>
                  ))}
                  <button type="button" className="cx-seq-tab cx-seq-tab-add" onClick={() => void seqAdd()} aria-label={t("Add sequence")} title={t("Add sequence")}>
                    +
                  </button>
                  <button type="button" className="cx-seq-tab cx-seq-tab-add" onClick={() => void seqDuplicate()} disabled={sequences.length === 0} aria-label={t("Duplicate sequence")} title={t("Duplicate sequence")}>
                    ⧉
                  </button>
                  <button
                    type="button"
                    className="cx-seq-tab cx-seq-tab-add"
                    onClick={() => void seqDelete()}
                    disabled={sequences.length <= 1}
                    aria-label={t("Delete sequence")}
                    title={t("Delete sequence")}
                  >
                    ×
                  </button>
                </div>
              <TracksPanel
                  projectId={projectId}
                  layers={layers}
                  selectedId={selectedTrackId}
                  selectedClipId={selectedClipId}
                  selectedClipIds={selectedClipIds}
                  durationMs={durationMs}
                  playheadMs={playheadMs}
                  fps={meta?.fps || project.capture.fps || 30}
                  follow={engineLive && !!previewBridgeRef.current?.playing}
                  dirty={layersDirty}
                  saving={layersSaving}
                  canUndo={canUndo}
                  canRedo={canRedo}
                  onSelect={setSelectedTrackId}
                  onSelectClip={selectClip}
                  onSelectClips={setSelectedClipIds}
                  onChange={changeLayers}
                  onSeek={seekTo}
                  onSave={saveLayers}
                  onAddClip={(layerId) => void importClip(layerId)}
                  onAddFromLibrary={() => setLibPickerOpen(true)}
                  onDeleteClip={deleteClipFromLayer}
                  onSplitClip={splitSelectedClip}
                  onDuplicateClip={duplicateClipOnLayer}
                  onNudgeClip={nudgeClipOnLayer}
                  onDetachAudio={(layerId, clipId) => void detachAudio(layerId, clipId)}
                  onCopyAttrs={copyAttributes}
                  onPasteAttrs={pasteAttributes}
                  canPasteAttrs={clipAttrsClipboard !== null}
                  onDropFile={handleDropFile}
                  onDropMedia={dropMediaOnTimeline}
                  onUndo={undo}
                  onRedo={redo}
                  onEndDrag={endLayersDrag}
                  onCancelDrag={cancelLayersDrag}
                  onRelinkClip={(layerId, clipId, file) => void relinkClip(layerId, clipId, file)}
                  onAddTextClip={addTextClip}
                  markers={markers}
                  onAddMarker={addMarkerAtPlayhead}
                  onAddMarkerAt={addMarkerAt}
                  onMoveMarker={moveMarkerTo}
                  onEndMarkerDrag={endMarkerDrag}
                  onCancelMarkerDrag={cancelMarkerDrag}
                  onDetectScenes={detectScenes}
                  sceneDetecting={sceneDetecting}
                  onDetectSilences={detectSilences}
                  silenceDetecting={silenDetecting}
                  onDeleteMarker={deleteMarker}
                  onSeekMarker={seekMarker}
                  onRenameMarker={renameMarkerAt}
                  tool={toolMode}
                  onToolChange={setToolMode}
                  snapEnabled={snapOn}
                  onSnapChange={setSnapOn}
                  viewControlsRef={timelineZoomRef}
                  previewAxis={previewAxis}
                  onPreviewAxisChange={setPreviewAxis}
                  onHoverTime={handleHoverTime}
                />
              </section>
              <div className="cx-insp-col">
                <div
                  className="cx-pane-resize"
                  role="separator"
                  aria-orientation="vertical"
                  aria-label={t("Resize inspector")}
                  onPointerDown={beginInspResize}
                />
              <InspectorPane
                title={inspectorTitle}
                subtitle={inspectorSub}
                tabs={inspectorTabs}
                activeTab={inspectorActiveTab}
                onTab={(id) => setInspTab(id as "video" | "audio")}
              >
                {inspClipIsMedia && inspClip ? (
                  <ClipInspector
                    clip={inspClip}
                    canvasW={meta?.width ?? project?.capture.width ?? 1920}
                    canvasH={meta?.height ?? project?.capture.height ?? 1080}
                    projectId={projectId}
                    onPatch={patchSelectedClip}
                    tab={inspectorActiveTab as "video" | "audio"}
                  />
                ) : inspClip || inspLayer ? (
                <TrackInspector
                  layer={layers.find((l) => l.id === selectedTrackId) ?? null}
                  clip={
                    selectedClipId
                      ? layers.flatMap((l) => l.clips).find((c) => c.id === selectedClipId) ?? null
                      : null
                  }
                  textClipStyles={textClipStyles}
                  onChange={(patch) => {
                    if (!selectedTrackId) return;
                    changeLayers(layers.map((l) => (l.id === selectedTrackId ? { ...l, ...patch } : l)));
                  }}
                  onRemove={() => {
                    if (!selectedTrackId) return;
                    changeLayers(layers.filter((l) => l.id !== selectedTrackId));
                    setSelectedTrackId(null);
                  }}
                  onTransition={(edge, tr) => {
                    if (!selectedClipId) return;
                    const owner = layers.find((l) => l.clips.some((c) => c.id === selectedClipId));
                    if (!owner) return;
                    const next = layers.map((l) =>
                      l.id === owner.id ? setTransition(l, selectedClipId, edge, tr) : l,
                    );
                    if (next.some((l, i) => l !== layers[i])) changeLayers(next);
                  }}
                  onTextChange={changeTextClip}
                  onClipPatch={changeClipFx}
                  onStyleChange={changeTextStyle}
                  onDetachAudio={() => {
                    if (!selectedClipId) return;
                    const owner = layers.find((l) => l.clips.some((c) => c.id === selectedClipId));
                    if (!owner) return;
                    void detachAudio(owner.id, selectedClipId);
                  }}
                />
                ) : (
                  <DetailsPanel
                    title={project?.title ?? ""}
                    width={meta?.width ?? project?.capture.width ?? 0}
                    height={meta?.height ?? project?.capture.height ?? 0}
                    fps={editorFps}
                    durationMs={durationMs}
                    layers={layers}
                  />
                )}
                <AnnotationsPanel projectId={projectId} annotations={annotations} onEdit={handleEdit} onDelete={handleDelete} onSaveNew={handleSaveNew} onCancel={handleFormCancel} />
                <PreviewPanel projectId={projectId} bridgeRef={previewBridgeRef} />
              </InspectorPane>
              </div>
              <footer className="cx-pane cx-footer">
              <div className="cp-editor-actions">
                <Button
                  size="sm"
                  onClick={handleTranscribe}
                  loading={transcribing}
                  disabled={transcribing || !projectId}
                >
                  {transcribing ? t("Transcribing…") : transcribeDone ? t("Transcribe again") : t("Transcribe project")}
                </Button>
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={handleNarrate}
                  loading={narrating}
                  disabled={narrating || !projectId}
                >
                  {narrating ? t("Generating narration… {pct}", { pct: Math.round(narratePct) }) : t("Generate narration")}
                </Button>
                {transcribeDone && (
                  <span className="cp-editor-transcribe-status">{t("SRT")} · {t("VTT")}</span>
                )}
                <Select
                  size="sm"
                  value={exportPreset}
                  onChange={(value) => setExportPreset(value)}
                  options={exportPresets}
                  placeholder={t("Choose export preset…")}
                  disabled={exporting || !projectId || !project}
                />
                <Select
                  size="sm"
                  value={exportQuality}
                  onChange={(value) => setExportQuality(value)}
                  options={EXPORT_QUALITIES.map((o) => ({ ...o, label: t(o.label) }))}
                  placeholder={t("Quality")}
                  disabled={exporting || !projectId || !project}
                />
                <label className="cp-editor-export-include-annotations">
                  <input
                    type="checkbox"
                    checked={includeAnnotations}
                    onChange={(e) => setIncludeAnnotations(e.target.checked)}
                  />
                  {t("Include annotations")}
                </label>
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={pickExportFolder}
                  disabled={exporting || !projectId || !project}
                >
                  {t("Save to…")}
                </Button>
                {exportFolder && (
                  <input
                    type="text"
                    className="cp-editor-export-name"
                    value={exportName}
                    placeholder={`${exportPreset}`}
                    onChange={(e) => setExportName(e.target.value)}
                    disabled={exporting}
                    aria-label={t("Output file")}
                    title={resolvedOutputPath() ?? exportFolder}
                  />
                )}
                <Button
                  size="sm"
                  onClick={handleExport}
                  loading={exporting}
                  disabled={exporting || !projectId || !project}
                >
                  {exporting ? t("Exporting…") : exportDone ? t("Export again") : t("Export project")}
                </Button>
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={() => void exportFrame()}
                  loading={frameExporting}
                  disabled={frameExporting || exporting || !projectId || !project}
                  title={t("Save the current frame as a PNG")}
                >
                  {t("Export frame")}
                </Button>
                {exporting && (
                  <span className="cp-editor-export-progress" role="status">
                    <span className="cp-editor-export-progress-label">{stageLabel(exportStage)}</span>
                    <span className="cp-editor-export-progress-pct">{exportPct}%</span>
                    <Button size="sm" variant="ghost" onClick={() => void cancelExport()} disabled={exportTaskId == null}>
                      {t("Cancel export")}
                    </Button>
                  </span>
                )}
                {exportDone && (
                  <span className="cp-editor-export-status">{exportReport?.settings?.container?.toUpperCase() ?? t("MP4")}</span>
                )}
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={() => assetId && go("player", { asset: String(assetId) })}
                  disabled={!assetId || !projectId}
                >
                  {t("Open video")}
                </Button>
              </div>
              {exportDone && exportReport?.settings && (
                <div className="cp-editor-export-report">
                  <div className="cp-editor-export-report-head">
                    <b>{t("Effective settings")}</b>
                    {exportOutput && (
                      <a
                        className="cp-editor-export-report-path"
                        href="#"
                        title={exportOutput}
                        onClick={(e) => {
                          e.preventDefault();
                          void reveal(exportOutput);
                        }}
                      >
                        {t("Exported to {path}", { path: exportOutput })}
                      </a>
                    )}
                  </div>
                  <dl className="cp-editor-export-report-grid">
                    <ReportRow label={t("Preset")} value={exportReport.settings.preset_label ?? exportReport.settings.preset_id} />
                    <ReportRow label={t("Quality: {quality}", { quality: exportReport.settings.quality })} value={exportReport.settings.encoder_preset} />
                    <ReportRow label={t("Container")} value={exportReport.settings.container} />
                    <ReportRow label={t("Video codec")} value={exportReport.settings.video_codec} />
                    {exportReport.settings.crf != null && <ReportRow label={t("CRF")} value={String(exportReport.settings.crf)} />}
                    {exportReport.settings.bitrate_kbps != null && <ReportRow label={t("Bitrate (kbps)")} value={String(exportReport.settings.bitrate_kbps)} />}
                    <ReportRow
                      label={t("Hardware acceleration")}
                      value={exportReport.settings.hw_accel ?? exportReport.settings.encoder_policy}
                    />
                  </dl>
                </div>
              )}
              {exportDone &&
                (exportReport?.effects || (exportReport?.warnings?.length ?? 0) > 0) && (
                  <div className="cp-editor-export-report">
                    {exportReport?.effects && (
                      <>
                        <div className="cp-editor-export-report-head">
                          <b>{t("Effects")}</b>
                        </div>
                        <dl className="cp-editor-export-report-grid">
                          <ReportRow
                            label={t("Applied / rendered")}
                            value={`${exportReport.effects.applied} / ${exportReport.effects.rendered}`}
                          />
                        </dl>
                        <ul className="cp-editor-export-effects-list">
                          {exportReport.effects.packages.map((p) => {
                            const partial = p.rendered < p.applied;
                            return (
                              <li
                                key={p.id}
                                className="cp-editor-export-effects-item"
                                data-dim={p.renders ? undefined : ""}
                                data-warn={p.renders && partial ? "" : undefined}
                              >
                                <code className="cp-editor-export-effects-id">{p.id}</code>
                                <span className="cp-editor-export-effects-kind">{p.kind}</span>
                                <span className="cp-editor-export-effects-counts">
                                  {p.rendered}/{p.applied}
                                </span>
                                {!p.renders ? (
                                  <span className="cp-editor-export-effects-note">
                                    {t("The engine does not draw this yet")}
                                  </span>
                                ) : partial ? (
                                  <span className="cp-editor-export-effects-note">
                                    {t("Not fully rendered")}
                                  </span>
                                ) : null}
                              </li>
                            );
                          })}
                        </ul>
                      </>
                    )}
                    {exportReport?.warnings && exportReport.warnings.length > 0 && (
                      <div className="cp-editor-export-warnings">
                        <div className="cp-editor-export-report-head">
                          <b>{t("Warnings")}</b>
                        </div>
                        <ul className="cp-editor-export-warnings-list">
                          {exportReport.warnings.map((w, i) => (
                            <li key={i}>{w}</li>
                          ))}
                        </ul>
                      </div>
                    )}
                  </div>
                )}
              </footer>
            </div>
          ) : (
            <div className="cp-pane cp-editor-hero">
              <h2>{t("No project open")}</h2>
              <p>{t("Open a recording project, or start one from a Library video or audio.")}</p>
              <div className="cp-editor-hero-actions">
                <Button onClick={() => void openProjPicker()}>{t("Open project…")}</Button>
                <Button variant="secondary" onClick={() => setLibPickerOpen(true)}>{t("From Library…")}</Button>
                <Button variant="ghost" onClick={handleBack}>{t("Back to Library")}</Button>
              </div>
            </div>
          )}
        </div>
      </div>

      {/* Pickers live outside the project/empty switch so they open in both. */}
      <LibraryPicker
        open={libPickerOpen}
        busy={projectId ? clipImporting : emptyLibPicking}
        // Creating a project from an asset accepts video/audio only (F-2);
        // adding a clip to an open project takes images too.
        kinds={projectId ? undefined : ["video", "audio"]}
        onOpenChange={setLibPickerOpen}
        onPick={(a) => void (projectId ? addFromLibrary(a) : openFromLibraryAsset(a))}
      />
      <ProjectPicker
        open={projPickerOpen}
        busy={projBusy}
        list={projList}
        onOpenChange={setProjPickerOpen}
        onPick={(pid) => {
          setProjPickerOpen(false);
          go("editor", { projectId: pid });
        }}
      />
      <CheatsheetDialog open={cheatsheetOpen} onOpenChange={setCheatsheetOpen} onCustomize={() => setShortcutsOpen(true)} />
      <ShortcutsDialog open={shortcutsOpen} onOpenChange={setShortcutsOpen} />
      <SilenceDialog
        open={silenceOpen}
        ranges={silenceRanges}
        checked={silenceChecked}
        onOpenChange={setSilenceOpen}
        onToggle={(i) =>
          setSilenceChecked((cur) => {
            const next = new Set(cur);
            if (next.has(i)) next.delete(i);
            else next.add(i);
            return next;
          })
        }
        onToggleAll={(on) => setSilenceChecked(on ? new Set(silenceRanges.map((_, i) => i)) : new Set())}
        onCut={() => void cutSelectedSilences()}
      />

      <AlertDialog
        open={overwriteAsk !== null}
        title={t("Overwrite existing file?")}
        description={t("The file already exists. Replace it?")}
        confirmLabel={t("Overwrite")}
        cancelLabel={t("Pick another name")}
        onCancel={() => setOverwriteAsk(null)}
        onConfirm={async () => {
          const path = overwriteAsk;
          setOverwriteAsk(null);
          await runExport(path, true);
        }}
      />

      {project && (
        <ExportSheet
          open={exportSheetOpen}
          onOpenChange={setExportSheetOpen}
          projectTitle={project.title || t("Editor")}
          captureW={project.capture.width}
          captureH={project.capture.height}
          projectFps={editorFps}
          durationMs={durationMs}
          folder={exportFolder}
          fileName={exportName || exportPreset}
          includeAnnotations={includeAnnotations}
          exporting={exporting}
          pct={exportPct}
          stageLabel={exportStage ? stageLabel(exportStage) : t("Exporting…")}
          done={exportDone}
          outputPath={exportOutput}
          onPickFolder={() => void pickExportFolder()}
          onFileName={setExportName}
          onIncludeAnnotations={setIncludeAnnotations}
          onExport={submitSheetExport}
          onCancelExport={() => void cancelExport()}
          onReveal={(p) => void reveal(p)}
          onAgain={againSheetExport}
        />
      )}
    </main>
  );
}

function ReportRow({ label, value }: { label: string; value: string }) {
  return (
    <>
      <dt>{label}</dt>
      <dd>{value}</dd>
    </>
  );
}

function VideoPreview({
  project,
  meta,
  annotations,
  onCanvasMouseDown,
  onCanvasMouseMove,
  onCanvasMouseUp,
  onCanvasClick,
  onCanvasDoubleClick,
  videoRef,
  playheadMs,
  durationMs,
  onPlayhead,
  onDuration,
  onSeek,
  isDrawing,
  drawingBox,
  drawingText,
}: {
  project: Project;
  meta: ProjectMeta | null;
  annotations: AnnotationItem[];
  onCanvasMouseDown: (e: React.MouseEvent<HTMLDivElement>) => void;
  onCanvasMouseMove: (e: React.MouseEvent<HTMLDivElement>) => void;
  onCanvasMouseUp: () => void;
  onCanvasClick: (e: React.MouseEvent<HTMLDivElement>) => void;
  onCanvasDoubleClick: (e: React.MouseEvent<HTMLDivElement>) => void;
  videoRef: React.RefObject<HTMLVideoElement | null>;
  playheadMs: number;
  durationMs: number;
  onPlayhead: (ms: number) => void;
  onDuration: (ms: number) => void;
  onSeek: (ms: number) => void;
  isDrawing: boolean;
  drawingBox: { x: number; y: number; w: number; h: number } | null;
  drawingText: { x: number; y: number } | null;
}) {
  useEffect(() => {
    if (!videoRef.current) return;
    const video = videoRef.current;
    video.src = `./projects/${project.id}/${project.files.screen ?? "screen.mp4"}`;
    video.onloadedmetadata = () => {
      onDuration(Math.max(1, Math.round(video.duration * 1000)));
      video.play().catch(() => undefined);
    };
    video.ontimeupdate = () => {
      onPlayhead(Math.round(video.currentTime * 1000));
    };
    return () => {
      video.ontimeupdate = null;
      video.onloadedmetadata = null;
    };
  }, [project.id, project.files.screen, videoRef, onPlayhead, onDuration]);

  const handleSeek = useCallback(
    (e: React.MouseEvent<HTMLDivElement>) => {
      const rect = e.currentTarget.getBoundingClientRect();
      const x = e.clientX - rect.left;
      const pct = Math.max(0, Math.min(1, x / rect.width));
      onSeek(pct * durationMs);
    },
    [durationMs, onSeek],
  );

  const activeAnnotations = annotations.filter((a) => {
    const start = a.start_ms;
    const end = a.end_ms ?? durationMs;
    return playheadMs >= start && playheadMs <= end;
  });

  return (
    <div className="cp-editor-video">
      <div className="cp-editor-video-inner">
        <video ref={videoRef} autoPlay playsInline />
        {/* Canvas overlay for drawing */}
        <div
          className="cp-editor-canvas-overlay"
          onMouseDown={onCanvasMouseDown}
          onMouseMove={onCanvasMouseMove}
          onMouseUp={onCanvasMouseUp}
          onClick={onCanvasClick}
          onDoubleClick={onCanvasDoubleClick}
          style={{ position: "absolute", inset: 0, pointerEvents: "auto" }}
        >
          {/* Drawing preview while dragging */}
          {drawingBox && (
            <div
              className="cp-editor-ann-overlay cp-editor-ann-overlay-box"
              style={{
                left: `${drawingBox.x * 100}%`,
                top: `${drawingBox.y * 100}%`,
                width: `${drawingBox.w * 100}%`,
                height: `${drawingBox.h * 100}%`,
                border: "2px solid #FFD400",
                borderRadius: 0,
                background: "rgba(255, 255, 255, 0.1)",
              }}
            />
          )}
          {drawingText && (
            <div
              style={{
                position: "absolute",
                left: `${drawingText.x * 100}%`,
                top: `${drawingText.y * 100}%`,
                border: "1px dashed #FFD400",
                padding: "4px",
                background: "rgba(255, 255, 255, 0.2)",
              }}
            >
              {t("Click to add text")}
            </div>
          )}
        </div>
        {/* Active annotations covering playhead */}
        {activeAnnotations.map((ann) => {
          if (ann.kind === "text" && ann.text) {
            return (
              <div
                key={ann.id}
                className="cp-editor-ann-overlay cp-editor-ann-overlay-text"
                style={{
                  left: `${(ann.x ?? 0) * 100}%`,
                  top: `${(ann.y ?? 0) * 100}%`,
                  fontSize: `${ann.font_size_px ?? 24}px`,
                  color: ann.color ?? "#FFD400",
                }}
              >
                {ann.text}
              </div>
            );
          }
          if (ann.kind === "box" && ann.w && ann.h) {
            return (
              <div
                key={ann.id}
                className="cp-editor-ann-overlay cp-editor-ann-overlay-box"
                style={{
                  left: `${(ann.x ?? 0) * 100}%`,
                  top: `${(ann.y ?? 0) * 100}%`,
                  width: `${ann.w * 100}%`,
                  height: `${ann.h * 100}%`,
                  borderColor: ann.color ?? "#FFD400",
                  opacity: ann.opacity ?? 1,
                  borderWidth: `${ann.stroke_px ?? 3}px`,
                  backgroundColor: ann.filled ? `${ann.color ?? "#FFD400"}33` : "transparent",
                }}
              />
            );
          }
          return null;
        })}
      </div>
      <div className="cp-editor-seekline" onClick={handleSeek}>
        <div className="cp-editor-seekbar" style={{ left: `${(playheadMs / durationMs) * 100}%` }} />
      </div>
      <div className="cp-editor-time">{`${formatSeconds(playheadMs / 1000)} / ${formatSeconds(durationMs / 1000)}`}</div>
    </div>
  );
}

function TimelineView({ project }: { project: Project }) {
  const segments = project.timeline.segments ?? [];
  const [scrub, setScrub] = useState(0);

  return (
    <div className="cp-editor-timeline">
      <div className="cp-editor-timeline-label">{t("Timeline")}</div>
      <div className="cp-editor-timeline-ruler">
        {Array.from({ length: 10 }).map((_, i) => (
          <div key={i} className="cp-editor-tick">
            {formatSeconds(((i / 9) * project.timeline.durationMs) / 1000)}
          </div>
        ))}
      </div>
      <div className="cp-editor-timeline-segments" onClick={(e) => {
        const rect = e.currentTarget.getBoundingClientRect();
        const x = e.clientX - rect.left;
        const pct = Math.max(0, Math.min(1, x / rect.width));
        setScrub(pct * project.timeline.durationMs);
      }}>
        {segments.map((seg) => (
          <div
            key={seg.id}
            className={`cp-editor-segment ${seg.enabled ? "cp-editor-segment-enabled" : "cp-editor-segment-disabled"}`}
            style={{
              left: `${(seg.startMs / project.timeline.durationMs) * 100}%`,
              width: `${((seg.endMs - seg.startMs) / project.timeline.durationMs) * 100}%`,
            }}
          >
            {seg.id}
          </div>
        ))}
        <div className="cp-editor-scrub-indicator" style={{ left: `${(scrub / project.timeline.durationMs) * 100}%` }} />
      </div>
    </div>
  );
}

function AnnotationsPanel({
  projectId,
  annotations,
  onEdit,
  onDelete,
  onSaveNew,
  onCancel,
}: {
  projectId: string;
  annotations: AnnotationItem[];
  onEdit: (ann: AnnotationItem) => void;
  onDelete: (id: string) => void;
  onSaveNew: () => void;
  onCancel: () => void;
}) {
  const [localAnnotations, setLocalAnnotations] = useState<AnnotationItem[]>([]);
  const [showForm, setShowForm] = useState(false);
  const [editing, setEditing] = useState<AnnotationItem | null>(null);
  const [newKind, setNewKind] = useState<"text" | "box">("text");
  const [newText, setNewText] = useState("");
  const [newStart, setNewStart] = useState(0);
  const [newEnd, setNewEnd] = useState<number | null>(null);
  const [newX, setNewX] = useState(0);
  const [newY, setNewY] = useState(0);
  const [newW, setNewW] = useState(0);
  const [newH, setNewH] = useState(0);
  const [busy, setBusy] = useState(false);
  const [showDeleteConfirm, setShowDeleteConfirm] = useState(false);
  const [deleteId, setDeleteId] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const data = await invoke<{ items: AnnotationItem[] }>("recorder_project_annotations_get", { projectId });
      setLocalAnnotations(data.items ?? []);
    } catch {
      setLocalAnnotations([]);
    }
  }, [projectId]);

  useEffect(() => {
    void load();
  }, [load]);

  const handleAdd = () => {
    setEditing(null);
    setShowForm(true);
    setNewKind("text");
    setNewText("");
    setNewStart(0);
    setNewEnd(null);
    setNewX(0);
    setNewY(0);
    setNewW(0);
    setNewH(0);
  };

  const handleSave = async () => {
    if (!newText.trim() && newKind === "text") return;
    if (newKind === "box" && (newW <= 0 || newH <= 0)) return;
    setBusy(true);
    const item: AnnotationItem = {
      id: editing?.id ?? `a${Date.now()}`,
      kind: newKind,
      start_ms: newStart,
      end_ms: newEnd ?? undefined,
      text: newText.trim(),
      x: newKind === "text" ? newX : newX,
      y: newKind === "text" ? newY : newY,
      w: newKind === "box" ? newW : 0,
      h: newKind === "box" ? newH : 0,
      color: editing?.color ?? "#FFD400",
      opacity: editing?.opacity ?? 1,
      stroke_px: editing?.stroke_px ?? 3,
      font_size_px: editing?.font_size_px ?? 24,
      filled: editing?.filled ?? false,
    };
    const items = editing
      ? localAnnotations.map((a) => (a.id === editing.id ? item : a))
      : [...localAnnotations, item];
    try {
      await invoke("recorder_project_annotations_save", { projectId, items });
      setLocalAnnotations(items);
      setShowForm(false);
      setEditing(null);
      notify(t("Saved"), t("Annotations saved"));
    } catch (e: any) {
      notify(t("Couldn't save"), String(e).slice(0, 100));
    } finally {
      setBusy(false);
    }
  };

  const handleEdit = (ann: AnnotationItem) => {
    setEditing(ann);
    setShowForm(true);
    setNewKind(ann.kind);
    setNewText(ann.text ?? "");
    setNewStart(ann.start_ms);
    setNewEnd(ann.end_ms ?? null);
    setNewX(ann.x ?? 0);
    setNewY(ann.y ?? 0);
    setNewW(ann.w ?? 0);
    setNewH(ann.h ?? 0);
  };

  const handleDelete = async (id: string) => {
    if (!projectId) return;
    setShowDeleteConfirm(true);
    setDeleteId(id);
  };

  const handleConfirmDelete = async () => {
    if (!projectId || !deleteId) return;
    setBusy(true);
    const items = localAnnotations.filter((a) => a.id !== deleteId);
    try {
      await invoke("recorder_project_annotations_save", { projectId, items });
      setLocalAnnotations(items);
      setShowDeleteConfirm(false);
      setDeleteId(null);
      notify(t("Deleted"), t("Annotation deleted"));
    } catch (e: any) {
      notify(t("Couldn't delete"), String(e).slice(0, 100));
    } finally {
      setBusy(false);
    }
  };

  const handleUpdate = async () => {
    if (!projectId || !editing) return;
    setBusy(true);
    const items = localAnnotations.map((a) =>
      a.id === editing.id ? { ...editing, text: newText.trim() } : a
    );
    try {
      await invoke("recorder_project_annotations_save", { projectId, items });
      setLocalAnnotations(items);
      setEditing(null);
      notify(t("Saved"), t("Annotations saved"));
    } catch (e: any) {
      notify(t("Couldn't update"), String(e).slice(0, 100));
    } finally {
      setBusy(false);
    }
  };

  const handleFormCancel = () => {
    setShowForm(false);
    setEditing(null);
  };

  const confirmDeleteButtons = (
    <div className="cp-editor-ann-confirm">
      <Button size="sm" variant="destructive" onClick={handleConfirmDelete}>
        {t("Confirm")}
      </Button>
      <Button size="sm" variant="ghost" onClick={() => setShowDeleteConfirm(false)}>
        {t("Cancel")}
      </Button>
    </div>
  );

  return (
    <div className="cp-editor-annotations">
      <div className="cp-editor-annotations-head">
        <b>{t("Annotations")}</b>
        <Button size="sm" variant="ghost" onClick={handleAdd} disabled={busy}>
          {t("Add")}
        </Button>
      </div>

      {showDeleteConfirm && deleteId && (
        <div className="cp-editor-ann-confirm-wrap">
          <span>{t("Delete this annotation?")}</span>
          {confirmDeleteButtons}
        </div>
      )}

      {showForm && (
        <div className="cp-editor-ann-form">
          <div className="cp-editor-ann-form-row">
            <label>
              {t("Type")}:
              <Select
                size="sm"
                value={newKind}
                onChange={(v) => setNewKind(v as "text" | "box")}
                options={[
                  { value: "text", label: t("Text") },
                  { value: "box", label: t("Box") },
                ]}
              />
            </label>
          </div>
          {newKind === "text" && (
            <div className="cp-editor-ann-form-row">
              <input
                type="text"
                className="cp-editor-ann-input"
                placeholder={t("Annotation text")}
                value={newText}
                onChange={(e) => setNewText(e.target.value)}
              />
            </div>
          )}
          {(newKind === "text" || newKind === "box") && (
            <>
              <div className="cp-editor-ann-form-row">
                <label>
                  {t("Start (s)")}:
                  <input
                    type="number"
                    step="0.1"
                    className="cp-editor-ann-input-num"
                    value={newStart / 1000}
                    onChange={(e) => setNewStart(parseFloat(e.target.value) * 1000)}
                  />
                </label>
                <label>
                  {t("End (s)")}:
                  <input
                    type="number"
                    step="0.1"
                    className="cp-editor-ann-input-num"
                    value={newEnd ? newEnd / 1000 : ""}
                    onChange={(e) => setNewEnd(e.target.value ? parseFloat(e.target.value) * 1000 : null)}
                  />
                </label>
              </div>
              <div className="cp-editor-ann-form-row">
                <label>
                  X: <input type="number" step="0.01" min="0" max="1" className="cp-editor-ann-input-num" value={newX} onChange={(e) => setNewX(parseFloat(e.target.value))} />
                </label>
                <label>
                  Y: <input type="number" step="0.01" min="0" max="1" className="cp-editor-ann-input-num" value={newY} onChange={(e) => setNewY(parseFloat(e.target.value))} />
                </label>
                {newKind === "box" && (
                  <div>
                    <label>
                      W: <input type="number" step="0.01" min="0" max="1" className="cp-editor-ann-input-num" value={newW} onChange={(e) => setNewW(parseFloat(e.target.value))} />
                    </label>
                    <label>
                      H: <input type="number" step="0.01" min="0" max="1" className="cp-editor-ann-input-num" value={newH} onChange={(e) => setNewH(parseFloat(e.target.value))} />
                    </label>
                  </div>
                )}
              </div>
            </>
          )}
          <div className="cp-editor-ann-form-actions">
            <Button size="sm" onClick={handleSave} loading={busy}>
              {t("Save")}
            </Button>
            <Button size="sm" variant="ghost" onClick={() => setShowForm(false)}>
              {t("Cancel")}
            </Button>
          </div>
        </div>
      )}

      {localAnnotations.length > 0 ? (
        localAnnotations.map((ann) => (
          <div key={ann.id} className="cp-editor-annotation">
            <span className="cp-editor-ann-kind">{ann.kind}</span>
            <span className="cp-editor-ann-range">
              {formatSeconds(ann.start_ms / 1000)} – {ann.end_ms !== undefined ? formatSeconds(ann.end_ms / 1000) : t("—")}
            </span>
            <span className="cp-editor-ann-text">{ann.text ?? ""}</span>
            <div className="cp-editor-ann-actions">
              <Button size="sm" variant="ghost" onClick={() => onEdit(ann)}>
                {t("Edit")}
              </Button>
              <Button size="sm" variant="destructive" onClick={() => onDelete(ann.id)}>
                {t("Delete")}
              </Button>
            </div>
          </div>
        ))
      ) : (
        <span className="cp-editor-ann-empty">{t("No annotations")}</span>
      )}
    </div>
  );
}

function CursorOverlay({ project }: { project: Project }) {
  const [showCursor, setShowCursor] = useState(true);
  return (
    <div className="cp-editor-cursor-overlay">
      <label className="cp-editor-cursor-toggle">
        <input type="checkbox" checked={showCursor} onChange={(e) => setShowCursor(e.target.checked)} />
        {t("Cursor overlay")}
      </label>
      {showCursor && <span className="cp-editor-cursor-points">{t("Point data available")}</span>}
    </div>
  );
}

type ExportReport = {
  ok: boolean;
  documentRev: string;
  outputPath: string;
  durationMs: number;
  settings?: EffectiveExport;
  renderer: { requested: string; effective: string; backend: string; parityGrade: string };
  encoder: { requested: string; effective: string; hwAccel: string };
  layout: { template: string; canvas: { w: number; h: number }; aspect: string };
  annotations: { total: number; rendered: number; skipped: number; format?: string };
  captions: { total: number; rendered: number; skipped: number };
  metadata: { written: string[] };
  thumbnail?: { path?: string; atMs: number };
  cursor?: { samples: number; frames: number; pulses: number; spritePack: string; sizePx: number };
  zoom?: { mode: string; keyframes: number; segments: number; staticView: boolean };
  fallbacks: { layer: string; requested: string; effective: string; reason: string }[];
  warnings: string[];
  command: string[];
  /** W-074-P15: effect-chain report, present only when the document applies
   *  at least one effect package (engine f5d1eeb). */
  effects?: ExportEffects;
};

/** The effect chain as the engine actually rendered it (f5d1eeb). */
type ExportEffects = {
  applied: number;
  rendered: number;
  packages: {
    id: string;
    kind: string;
    applied: number;
    rendered: number;
    renders: boolean;
  }[];
};

/** Effective encoding settings echoed by the engine (E4X, commit 7328083). */
type EffectiveExport = {
  preset_id: string;
  preset_label?: string | null;
  container: string;
  video_codec: string;
  audio_codec: string;
  audio_policy: string;
  encoder_preset: string;
  quality: string;
  crf?: number | null;
  bitrate_kbps?: number | null;
  resolution?: { w?: number; h?: number } | null;
  fps?: number | null;
  aspect?: string | null;
  layout_template?: string | null;
  encoder_policy: string;
  hw_accel?: string | null;
};

// ---------------------------------------------------------------------------
// E4D3: engine preview transport panel. Talks ONLY to `editor_preview_*`
// commands + `editor://preview/*` events — no pixel logic here (spec §6.1).
// The native surface presents into its own OS window; the bitmap fallback
// is debug-only and never parity truth.
// ---------------------------------------------------------------------------

type PreviewSnap = {
  state: string;
  positionMs: number;
  durationMs: number;
  rate: number;
  degradeLevel: string;
  surfaceKind: string | null;
  overlaysDegraded: boolean;
  hasAudio?: boolean;
  canvas?: [number, number, number];
};

type PreviewOpenResult = {
  sessionId: string;
  mode: string;
  warnings: string[];
  state: PreviewSnap;
};

// --- E4P preview audio -----------------------------------------------------
// Pulls mixed PCM chunks from `editor_preview_audio` (one doc-fps frame
// each) and schedules them on a Web Audio clock anchored at play time.
// Loop-safe: chunks are pure functions of their frame index; seek/pause
// stops all sources and re-anchors on the next play.

type PreviewAudioChunk = { sampleRate: number; frames: number; pcm: number[] };

type PreviewAudioState = {
  ctx: AudioContext | null;
  gain: GainNode | null;
  /** AudioContext time at which the next chunk should start. */
  nextTime: number;
  /** Output-timeline frame index of the next chunk. */
  nextFrame: number;
  timer: number | null;
  live: Set<AudioBufferSourceNode>;
  inflight: number;
};

const AUDIO_HORIZON_S = 0.15; // schedule ~5 frames ahead @30fps
const AUDIO_MAX_INFLIGHT = 6;

/// Stop all scheduled sources without touching the scheduler timer.
function haltPreviewAudioSources(st: PreviewAudioState) {
  st.live.forEach((s) => {
    try {
      s.stop();
    } catch {
      /* already ended */
    }
  });
  st.live.clear();
}

/// Fetch one frame's PCM and schedule it at absolute `when`.
/// Out-of-order resolves are fine — Web Audio `start(when)` is absolute.
function schedulePreviewChunk(
  st: PreviewAudioState,
  sid: string,
  frame: number,
  when: number,
  fps: number,
  rate: number,
) {
  const ctx = st.ctx;
  if (!ctx) {
    st.inflight -= 1;
    return;
  }
  const frameMs = 1000 / Math.max(1, fps);
  void invoke<PreviewAudioChunk>("editor_preview_audio", {
    sessionId: sid,
    outMs: Math.round(frame * frameMs),
  })
    .then((res) => {
      if (!res || res.frames <= 0 || res.pcm.length < res.frames * 2) return;
      const buf = ctx.createBuffer(2, res.frames, res.sampleRate);
      const l = buf.getChannelData(0);
      const r = buf.getChannelData(1);
      const pcm = new Int16Array(res.pcm);
      for (let i = 0; i < res.frames; i++) {
        l[i] = pcm[i * 2] / 32768;
        r[i] = pcm[i * 2 + 1] / 32768;
      }
      const src = ctx.createBufferSource();
      src.buffer = buf;
      src.playbackRate.value = Math.max(0.01, rate);
      src.connect(st.gain ?? ctx.destination);
      src.onended = () => st.live.delete(src);
      st.live.add(src);
      // Late chunks start immediately rather than in the past.
      src.start(Math.max(when, ctx.currentTime));
    })
    .catch(() => {
      /* session closed or decode error — drop the chunk */
    })
    .finally(() => {
      st.inflight -= 1;
    });
}

/// Keep the schedule horizon filled; skip frames whose slot already passed.
function pumpPreviewAudio(st: PreviewAudioState, sid: string, fps: number, rate: number) {
  const ctx = st.ctx;
  if (!ctx || rate <= 0) return; // reverse shuttle is silent (W-070.24)
  const step = 1 / Math.max(1, fps) / Math.max(0.01, rate); // sec of ctx time per frame
  // Catch up after IPC stalls: drop frames whose slot already passed.
  while (st.nextTime < ctx.currentTime - 0.03) {
    st.nextTime += step;
    st.nextFrame += 1;
  }
  while (st.nextTime < ctx.currentTime + AUDIO_HORIZON_S && st.inflight < AUDIO_MAX_INFLIGHT) {
    const when = st.nextTime;
    const frame = st.nextFrame;
    st.nextTime += step;
    st.nextFrame += 1;
    st.inflight += 1;
    schedulePreviewChunk(st, sid, frame, when, fps, rate);
  }
}

// W-070.18: parent hands the panel a playhead bridge so the engine preview and
// the timeline playhead stay one clock (the engine is the source of truth while
// a preview is open). `posMs` mirrors the engine position; `playing` mirrors its
// transport state; `cmd` lets the editor drive play/pause/step/scrub from
// anywhere (Space, arrows, JKL, ruler seek). All null/no-op when no session.
type PreviewBridge = {
  posMs: number;
  playing: boolean;
  rate: number;
  fps: number;
  durationMs: number;
  cmd: (name: string, args?: Record<string, unknown>) => void;
  seek: (ms: number) => void;
  toggle: () => void;
};

function PreviewPanel({ projectId, bridgeRef }: { projectId: string; bridgeRef: React.MutableRefObject<PreviewBridge | null> }) {
  const [sessionId, setSessionId] = useState<string | null>(null);
  const [snap, setSnap] = useState<PreviewSnap | null>(null);
  const [mode, setMode] = useState<string | null>(null);
  // W-070.17: which surface the owner wants — "panel" (in-panel bitmap canvas)
  // or "window" (native GPU in its own OS window). Default panel so the editor
  // shows a picture without a second window.
  const [want, setWant] = useState<"panel" | "window">("panel");
  const [warnings, setWarnings] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const [scrubMs, setScrubMs] = useState<number | null>(null);
  const dragging = useRef(false);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  // Bitmap snapshot polling: draw decoded RGBA into the canvas. Runs only while
  // a bitmap-backed session is open (native has no readable frame).
  const snapTimer = useRef<number | null>(null);
  const snapBusy = useRef(false);

  const refresh = useCallback(async (sid: string) => {
    try {
      const res = await invoke<{ state: PreviewSnap }>("editor_preview_state", { sessionId: sid });
      setSnap(res.state);
    } catch {
      /* session may have closed */
    }
  }, []);

  // Draw one base64-RGBA snapshot into the canvas (W-070.17 in-panel preview).
  const drawSnapshot = useCallback(async (sid: string) => {
    if (snapBusy.current) return;
    snapBusy.current = true;
    try {
      const r = await invoke<{ width: number; height: number; rgba: string }>("editor_preview_snapshot", {
        sessionId: sid,
      });
      const canvas = canvasRef.current;
      if (!canvas || !r?.rgba || !r.width || !r.height) return;
      const bin = atob(r.rgba);
      const n = bin.length;
      const bytes = new Uint8Array(n);
      for (let i = 0; i < n; i++) bytes[i] = bin.charCodeAt(i);
      if (canvas.width !== r.width) canvas.width = r.width;
      if (canvas.height !== r.height) canvas.height = r.height;
      const ctx = canvas.getContext("2d");
      if (!ctx) return;
      const img = new ImageData(new Uint8ClampedArray(bytes.buffer, 0, r.width * r.height * 4), r.width, r.height);
      ctx.putImageData(img, 0, 0);
    } catch {
      /* native surface has no readable frame, or the session closed */
    } finally {
      snapBusy.current = false;
    }
  }, []);

  // Poll snapshots ~12 fps while a bitmap session is open.
  useEffect(() => {
    if (!sessionId || mode !== "bitmap") return;
    const tick = () => void drawSnapshot(sessionId);
    tick();
    snapTimer.current = window.setInterval(tick, 80);
    return () => {
      if (snapTimer.current != null) {
        window.clearInterval(snapTimer.current);
        snapTimer.current = null;
      }
    };
  }, [sessionId, mode, drawSnapshot]);

  // Forward engine events → state refresh + warning list. Only in the native
  // app — the browser mock has no Tauri event runtime (the snapshot polling
  // below drives the in-panel canvas without these events).
  useEffect(() => {
    if (!sessionId || !native) return;
    const offs: (() => void)[] = [];
    let dead = false;
    const reg = (p: Promise<() => void>) =>
      p.then((u) => {
        if (dead) u();
        else offs.push(u);
      });
    reg(
      listen<{ sessionId?: string; kind?: string }>("editor://preview/state", (e) => {
        if (e.payload?.sessionId === sessionId) void refresh(sessionId);
      }),
    );
    reg(
      listen<{ sessionId?: string; message?: string }>("editor://preview/warning", (e) => {
        if (e.payload?.sessionId === sessionId && e.payload.message) {
          setWarnings((w) => [...w.slice(-4), e.payload.message!]);
        }
      }),
    );
    reg(
      listen<{ sessionId?: string; message?: string }>("editor://preview/error", (e) => {
        if (e.payload?.sessionId === sessionId && e.payload.message) {
          notify(t("Preview error"), e.payload.message);
        }
      }),
    );
    return () => {
      dead = true;
      offs.forEach((u) => u());
    };
  }, [sessionId, refresh]);

  const openPreview = useCallback(async () => {
    if (busy || !projectId) return;
    setBusy(true);
    try {
      const res = await invoke<PreviewOpenResult>("editor_preview_open", {
        projectId,
        // Panel = in-panel bitmap canvas; window = native GPU OS window.
        mode: want === "panel" ? "bitmap" : "auto",
      });
      setSessionId(res.sessionId);
      setSnap(res.state);
      setMode(res.mode);
      setWarnings(res.warnings ?? []);
    } catch (e) {
      notify(t("Couldn't open preview"), String(e));
    } finally {
      setBusy(false);
    }
  }, [busy, projectId, want]);

  const closePreview = useCallback(async () => {
    if (!sessionId) return;
    try {
      await invoke("editor_preview_close", { sessionId });
    } catch {
      /* already gone */
    }
    setSessionId(null);
    setSnap(null);
    setMode(null);
    setWarnings([]);
  }, [sessionId]);

  const cmd = useCallback(
    async (name: string, args?: Record<string, unknown>) => {
      if (!sessionId) return;
      try {
        const res = await invoke<{ state: PreviewSnap }>(name, { sessionId, ...args });
        if (res?.state) setSnap(res.state);
      } catch (e) {
        notify(t("Preview command failed"), String(e));
      }
    },
    [sessionId],
  );

  const playing = snap?.state === "playing";
  const positionMs = scrubMs ?? snap?.positionMs ?? 0;
  const durationMs = snap?.durationMs ?? 0;

  // Transport keys (Space / ←/→ / J K L) are global in the editor — the parent
  // owns them (see the editor's keydown effect) so they work regardless of focus.
  // While the transport is playing, poll the engine position so the timeline
  // playhead tracks it (native also emits state events, but polling keeps the
  // mock and any missed-event case honest). ~10 Hz is plenty for a playhead.
  useEffect(() => {
    if (!sessionId || !playing) return;
    const id = window.setInterval(() => void refresh(sessionId), 100);
    return () => window.clearInterval(id);
  }, [sessionId, playing, refresh]);

  // Publish a bridge so the editor's timeline playhead + global keys drive the
  // engine session (single clock while a preview is open).
  useEffect(() => {
    if (!sessionId) {
      bridgeRef.current = null;
      return;
    }
    const fps = snap?.canvas?.[2] ?? 30;
    bridgeRef.current = {
      posMs: snap?.positionMs ?? 0,
      playing,
      rate: snap?.rate ?? 1,
      fps,
      durationMs: snap?.durationMs ?? 0,
      cmd: (name, args) => void cmd(name, args),
      seek: (ms) => void cmd("editor_preview_scrub", { outMs: Math.round(ms) }),
      toggle: () => void cmd(playing ? "editor_preview_pause" : "editor_preview_play", playing ? {} : { rate: 1 }),
    };
    return () => {
      bridgeRef.current = null;
    };
  }, [sessionId, snap, playing, cmd, bridgeRef]);

  // --- E4P preview audio ---------------------------------------------------
  // Pulls mixed PCM chunks from `editor_preview_audio` (one doc-fps frame
  // each) and schedules them on a Web Audio clock anchored at play time.
  const audioRef = useRef<PreviewAudioState | null>(null);
  const [muted, setMuted] = useState(false);
  const mutedRef = useRef(false);
  mutedRef.current = muted;
  const posRef = useRef({ ms: 0, fps: 30, rate: 1 });
  useEffect(() => {
    posRef.current = {
      ms: snap?.positionMs ?? 0,
      fps: snap?.canvas?.[2] ?? 30,
      rate: snap?.rate || 1,
    };
  }, [snap]);

  const stopAudio = useCallback(() => {
    const st = audioRef.current;
    if (!st) return;
    if (st.timer != null) {
      window.clearInterval(st.timer);
      st.timer = null;
    }
    haltPreviewAudioSources(st);
    st.inflight = 0;
  }, []);

  const startAudio = useCallback(
    (sid: string) => {
      const st = (audioRef.current ??= {
        ctx: null,
        gain: null,
        nextTime: 0,
        nextFrame: 0,
        timer: null,
        live: new Set(),
        inflight: 0,
      });
      if (!st.ctx) {
        st.ctx = new AudioContext();
        st.gain = st.ctx.createGain();
        st.gain.gain.value = mutedRef.current ? 0 : 1;
        st.gain.connect(st.ctx.destination);
      }
      void st.ctx.resume();
      const { ms, fps } = posRef.current;
      st.nextFrame = Math.round((ms / 1000) * fps);
      st.nextTime = st.ctx.currentTime + 0.08; // ~2-3 frames of lead
      haltPreviewAudioSources(st);
      st.inflight = 0;
      st.timer = window.setInterval(
        () => pumpPreviewAudio(st, sid, posRef.current.fps, posRef.current.rate),
        50,
      );
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [],
  );

  // Schedule ahead while playing FORWARD; stop everything otherwise.
  // Reverse shuttle (rate < 0, W-070.24) has no meaningful audio — the bus
  // can't play backwards, so the preview goes silent while rewinding.
  const hasAudio = !!snap?.hasAudio;
  const rate = snap?.rate ?? 1;
  useEffect(() => {
    if (sessionId && playing && hasAudio && rate > 0) startAudio(sessionId);
    else stopAudio();
    return () => stopAudio();
  }, [sessionId, playing, hasAudio, rate, startAudio, stopAudio]);

  // Mute is a gain node — scheduled chunks keep flowing so unmute is instant.
  useEffect(() => {
    const st = audioRef.current;
    if (st?.gain) st.gain.gain.value = muted ? 0 : 1;
  }, [muted]);

  // Release the AudioContext when the panel unmounts.
  useEffect(() => {
    return () => {
      const st = audioRef.current;
      if (st?.ctx) void st.ctx.close();
      audioRef.current = null;
    };
  }, []);

  return (
    <div className="cp-editor-preview">
      <div className="cp-editor-preview-head">
        <b>{t("Live preview")}</b>
        {!sessionId && (
          <div className="cp-editor-preview-modeswitch" role="group" aria-label={t("Preview surface")}>
            <Button
              size="sm"
              variant={want === "panel" ? "secondary" : "ghost"}
              aria-pressed={want === "panel"}
              onClick={() => setWant("panel")}
            >
              {t("Panel")}
            </Button>
            <Button
              size="sm"
              variant={want === "window" ? "secondary" : "ghost"}
              aria-pressed={want === "window"}
              onClick={() => setWant("window")}
            >
              {t("Window")}
            </Button>
          </div>
        )}
        {sessionId ? (
          <Button size="sm" variant="ghost" onClick={() => void closePreview()}>
            {t("Close")}
          </Button>
        ) : (
          <Button size="sm" variant="secondary" loading={busy} disabled={busy || !projectId} onClick={() => void openPreview()}>
            {t("Open preview")}
          </Button>
        )}
      </div>
      {sessionId && snap && (
        <div className="cp-editor-preview-body">
          {mode === "bitmap" && (
            <div className="cp-editor-preview-canvas-wrap">
              <canvas ref={canvasRef} className="cp-editor-preview-canvas" aria-label={t("Live preview")} />
            </div>
          )}
          <div className="cp-editor-preview-transport" role="group" aria-label={t("Preview transport")}>
            <Button size="sm" variant="ghost" aria-label={t("Previous frame")} onClick={() => void cmd("editor_preview_step", { deltaFrames: -1 })}>
              {"−1"}
            </Button>
            <Button
              size="sm"
              aria-label={playing ? t("Pause preview") : t("Play preview")}
              onClick={() => void cmd(playing ? "editor_preview_pause" : "editor_preview_play", playing ? {} : { rate: 1 })}
            >
              {playing ? t("Pause") : t("Play")}
            </Button>
            <Button size="sm" variant="ghost" aria-label={t("Next frame")} onClick={() => void cmd("editor_preview_step", { deltaFrames: 1 })}>
              {"+1"}
            </Button>
            <input
              type="range"
              aria-label={t("Seek preview")}
              min={0}
              max={Math.max(1, durationMs)}
              value={Math.min(positionMs, durationMs)}
              onChange={(e) => {
                dragging.current = true;
                setScrubMs(Number(e.target.value));
              }}
              onPointerUp={() => {
                if (dragging.current && scrubMs != null) {
                  void cmd("editor_preview_scrub", { outMs: scrubMs });
                }
                dragging.current = false;
                setScrubMs(null);
              }}
              style={{ flex: 1 }}
            />
            <span className="cp-editor-preview-time">
              {formatSeconds(positionMs / 1000)} / {formatSeconds(durationMs / 1000)}
            </span>
            {hasAudio && (
              <Button
                size="sm"
                variant="ghost"
                aria-pressed={muted}
                aria-label={muted ? t("Unmute preview") : t("Mute preview")}
                onClick={() => setMuted((m) => !m)}
              >
                {muted ? t("Unmute preview") : t("Mute preview")}
              </Button>
            )}
          </div>
          <div className="cp-editor-preview-badges">
            <span className="cp-editor-preview-badge">{mode === "native" ? t("native GPU") : t("bitmap · in panel")}</span>
            {snap.degradeLevel && snap.degradeLevel !== "full" && (
              <span className="cp-editor-preview-badge cp-editor-preview-badge-warn">
                {t("degraded")}: {snap.degradeLevel}
              </span>
            )}
            {snap.overlaysDegraded && (
              <span className="cp-editor-preview-badge cp-editor-preview-badge-warn">
                {t("overlays degraded")}
              </span>
            )}
          </div>
          {mode === "native" && (
            <div className="cp-editor-preview-hint">
              {t("Native preview opens in a separate OS window.")}
            </div>
          )}
          {warnings.length > 0 && (
            <ul className="cp-editor-preview-warnings">
              {warnings.slice(-3).map((w, i) => (
                <li key={i}>{w}</li>
              ))}
            </ul>
          )}
        </div>
      )}
    </div>
  );
}

// E4X: export quality selector — maps to engine export.quality
// (draft|balanced|high|archive → CRF/bitrate via presets::resolve).
const EXPORT_QUALITIES: { value: string; label: Key }[] = [
  { value: "draft", label: "Draft" },
  { value: "balanced", label: "Balanced" },
  { value: "high", label: "High" },
  { value: "archive", label: "Archive" },
];

const EXPORT_PRESETS: SelectOption[] = [
  { value: "mp4-1080p30-balanced", label: "MP4 1080p30 balanced", description: "1920×1080 @ 30 fps, balanced quality" },
  { value: "mp4-1080p60-high", label: "MP4 1080p60 high", description: "1920×1080 @ 60 fps, high quality" },
  { value: "mp4-720p30-draft", label: "MP4 720p30 draft", description: "1280×720 @ 30 fps, draft quality" },
  { value: "mp4-vertical-1080x1920", label: "MP4 vertical 1080x1920", description: "1080×1920 @ 30 fps, 9:16 aspect" },
  { value: "mp4-square-1080", label: "MP4 square 1080", description: "1080×1080 @ 30 fps, 1:1 aspect" },
  { value: "source-match-archive", label: "Source match archive", description: "Source resolution/FPS, archive quality" },
];

// Project picker for the empty editor start (W-070.17): lists recording
// projects (recorder_list entries that carry a projectId) so the owner can
// open one without going through the Library. Mirrors LibraryPicker's layout.
function ProjectPicker({
  open,
  busy,
  list,
  onOpenChange,
  onPick,
}: {
  open: boolean;
  busy: boolean;
  list: ScreenRecording[] | null;
  onOpenChange: (open: boolean) => void;
  onPick: (projectId: string) => void;
}) {
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title={t("Open project")}
      description={t("Pick a recording project to edit")}
      size="lg"
      closeLabel={t("Close")}
    >
      <div className="cp-libpick">
        {busy && !list ? (
          <div className="cp-libpick-empty">{t("Loading…")}</div>
        ) : !list || list.length === 0 ? (
          <div className="cp-libpick-empty">{t("No recording projects yet")}</div>
        ) : (
          <ul className="cp-libpick-list" role="listbox" aria-label={t("Projects")}>
            {list.map((r) => (
              <li key={r.id}>
                <button
                  type="button"
                  role="option"
                  aria-selected="false"
                  className="cp-libpick-item"
                  disabled={busy}
                  onClick={() => onPick(r.projectId!)}
                >
                  <span className="cp-libpick-ic">
                    <Icon icon={Film01Icon} size={16} />
                  </span>
                  <span className="cp-libpick-main">
                    <span className="cp-libpick-title">{r.title || r.projectId}</span>
                    <span className="cp-libpick-meta">{formatSeconds((r.durationMs ?? 0) / 1000)}</span>
                  </span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
    </Dialog>
  );
}

// W-070.18: keyboard cheatsheet ('?' or the header "Shortcuts" button).
const CHEATSHEET: { keys: string; label: string }[] = [
  { keys: "Space", label: "Play / pause" },
  { keys: "← / →", label: "Step one frame" },
  { keys: "H / J / K / L", label: "Frame step / pause / shuttle" },
  { keys: "Shift+J", label: "Shuttle backward (−1×→−4×)" },
  { keys: "S", label: "Preview axis (monitor follows pointer)" },
  { keys: "Ctrl+B", label: "Split selected clips at playhead" },
  { keys: "B", label: "Toggle razor tool (click clip = split at cursor)" },
  { keys: "V", label: "Select tool" },
  { keys: "Q / W", label: "Delete left / right of playhead on selection" },
  { keys: "M", label: "Mute / unmute selected clips" },
  { keys: "N", label: "Toggle snapping" },
  { keys: "Ctrl+C / V", label: "Copy / paste clips at playhead" },
  { keys: "Ctrl+S", label: "Save tracks" },
  { keys: "Ctrl+I / E", label: "Import clip / export" },
  { keys: "Ctrl+= / -", label: "Timeline zoom in / out" },
  { keys: "Ctrl+D", label: "Duplicate clip" },
  { keys: "Alt+← / →", label: "Nudge clip (±100 ms; Shift = 1 s)" },
  { keys: "Alt+drag", label: "Ripple move (shift later clips)" },
  { keys: "Alt+edge", label: "Rate stretch (slow / speed up)" },
  { keys: "Ctrl+drag cut", label: "Roll edit (move the cut between clips)" },
  { keys: "Home / End", label: "Jump to start / end" },
  { keys: "Drag edge", label: "Ripple trim on collision" },
  { keys: "Delete", label: "Delete clip (Shift = ripple)" },
  { keys: "Ctrl+Z", label: "Undo" },
  { keys: "Ctrl+Shift+Z", label: "Redo" },
  { keys: "? ", label: "Show this cheatsheet" },
];

function CheatsheetDialog({ open, onOpenChange, onCustomize }: { open: boolean; onOpenChange: (open: boolean) => void; onCustomize?: () => void }) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange} title={t("Keyboard shortcuts")} description={t("Keys that work anywhere in the editor")} closeLabel={t("Close")}>
      <table className="cp-cheatsheet">
        <tbody>
          {CHEATSHEET.map((row) => (
            <tr key={row.keys}>
              <td className="cp-cheatsheet-keys"><kbd>{row.keys}</kbd></td>
              <td className="cp-cheatsheet-label">{t(row.label as Key)}</td>
            </tr>
          ))}
        </tbody>
      </table>
      {onCustomize && (
        <div className="cp-cheatsheet-foot">
          <Button variant="secondary" onClick={onCustomize}>{t("Customize shortcuts…")}</Button>
        </div>
      )}
    </Dialog>
  );
}

// W-070.20b: silence-range review dialog. Lists detected silence spans with
// start–end + duration, lets the owner tick which to cut, and cuts on confirm.
function SilenceDialog({
  open,
  ranges,
  checked,
  onOpenChange,
  onToggle,
  onToggleAll,
  onCut,
}: {
  open: boolean;
  ranges: { startMs: number; endMs: number; durationMs: number }[];
  checked: Set<number>;
  onOpenChange: (open: boolean) => void;
  onToggle: (i: number) => void;
  onToggleAll: (on: boolean) => void;
  onCut: () => void;
}) {
  const allOn = ranges.length > 0 && checked.size === ranges.length;
  return (
    <Dialog
      open={open}
      onOpenChange={onOpenChange}
      title={t("Silences")}
      description={t("{n} silence ranges found", { n: ranges.length })}
      closeLabel={t("Close")}
      size="lg"
    >
      {ranges.length === 0 ? (
        <div className="cp-silence-empty">{t("No silences found")}</div>
      ) : (
        <div className="cp-silence">
          <div className="cp-silence-head">
            <label className="cp-silence-all">
              <input type="checkbox" checked={allOn} onChange={(e) => onToggleAll(e.target.checked)} />
              {t("Select all")}
            </label>
            <span className="cp-silence-sum">
              {t("{sel} of {total} selected", { sel: checked.size, total: ranges.length })}
            </span>
          </div>
          <ul className="cp-silence-list" role="list">
            {ranges.map((r, i) => (
              <li key={i} className="cp-silence-row">
                <label className="cp-silence-item">
                  <input type="checkbox" checked={checked.has(i)} onChange={() => onToggle(i)} />
                  <span className="cp-silence-range">
                    {formatTimecode(r.startMs, 30)} – {formatTimecode(r.endMs, 30)}
                  </span>
                  <span className="cp-silence-dur">{(r.durationMs / 1000).toFixed(1)}s</span>
                </label>
              </li>
            ))}
          </ul>
          <div className="cp-silence-actions">
            <Button variant="primary" disabled={checked.size === 0} onClick={onCut}>
              {t("Cut selected")}
            </Button>
          </div>
        </div>
      )}
    </Dialog>
  );
}
