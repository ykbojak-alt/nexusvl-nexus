import { t } from "@/i18n";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { DropdownMenu, type DropdownMenuItem } from "@/components/ui/dropdown-menu";
import { NumberInput } from "@/components/ui/number-input";
import { Select, type SelectOption } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { TextField } from "@/components/ui/text-field";
import { Icon, type HugeIcon } from "@/parts";
import {
  Add01Icon,
  ArrowDown01Icon,
  ArrowUp01Icon,
  Cancel01Icon,
  Delete02Icon,
  EyeIcon,
  Film01Icon,
  Flag01Icon,
  Image02Icon,
  LockIcon,
  Magnet01Icon,
  MusicNote01Icon,
  PencilEdit01Icon,
  PlusIcon,
  RedoIcon,
  ScissorIcon,
  TextFontIcon,
  UndoIcon,
  ViewOffSlashIcon,
} from "@hugeicons/core-free-icons";
import {
  addLayer,
  clipOutEndMs,
  moveClip,
  moveLayer,
  removeLayer,
  snapMs,
  trimClip,
  type ClipTransition,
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
  durationMs,
  playheadMs,
  dirty,
  saving,
  canUndo,
  canRedo,
  onSelect,
  onSelectClip,
  onChange,
  onSeek,
  onSave,
  onAddClip,
  onDeleteClip,
  onSplitClip,
  onUndo,
  onRedo,
  onEndDrag,
  onRelinkClip,
  onAddTextClip,
  markers,
  onAddMarker,
  onDeleteMarker,
  onSeekMarker,
  onRenameMarker,
}: {
  projectId: string;
  layers: TrackLayer[];
  selectedId: string | null;
  selectedClipId: string | null;
  durationMs: number;
  playheadMs: number;
  dirty: boolean;
  saving: boolean;
  canUndo: boolean;
  canRedo: boolean;
  onSelect: (id: string) => void;
  onSelectClip: (clipId: string | null) => void;
  onChange: Change;
  onSeek: (ms: number) => void;
  onSave: () => void;
  onAddClip: (layerId: string) => void;
  onDeleteClip: (layerId: string, clipId: string) => void;
  onSplitClip: (layerId: string, clipId: string, atMs: number) => void;
  onUndo: () => void;
  onRedo: () => void;
  onEndDrag: () => void;
  onRelinkClip: (layerId: string, clipId: string, file: string) => void;
  onAddTextClip: () => void;
  markers: TrackMarker[];
  onAddMarker: () => void;
  onDeleteMarker: (id: string) => void;
  onSeekMarker: (atMs: number) => void;
  onRenameMarker: (id: string, name: string) => void;
}) {
  const rulerRef = useRef<HTMLDivElement>(null);
  // Drag bookkeeping: raw pointer ms at grab + the grabbed clip's original
  // start, so snapping applies to the *result*, not the delta.
  const dragRawBegin = useRef(0);
  const dragOrigStart = useRef(0);
  const [drag, setDrag] = useState<{ layerId: string; clipId: string; edge: "body" | "start" | "end" } | null>(null);
  // Snap ON/OFF (grid + playhead). Shift still bypasses it per-gesture.
  const [snapEnabled, setSnapEnabled] = useState(true);
  // Position (ms) of the last snap the drag landed on — drawn as a guide line
  // on the ruler so the snap is visible, not just felt. null = not snapped.
  const [snapLineMs, setSnapLineMs] = useState<number | null>(null);


  // UI shows the highest-priority layer at the top = reverse of the data array.
  const ordered = useMemo(() => layers.slice().reverse(), [layers]);

  const pctToMs = useCallback(
    (clientX: number): number => {
      const el = rulerRef.current;
      if (!el || durationMs <= 0) return 0;
      const rect = el.getBoundingClientRect();
      const pct = Math.min(1, Math.max(0, (clientX - rect.left) / rect.width));
      return Math.round(pct * durationMs);
    },
    [durationMs],
  );

  useEffect(() => {
    if (!drag) return;
    // Snap to the playhead (within 120ms) or the 100ms grid, unless the gesture
    // bypasses it (Shift) or the toggle is off. Returns the snapped ms + whether
    // a snap actually moved the raw value, so we can draw the guide line.
    const snap = (ms: number, bypass: boolean): { ms: number; snapped: boolean; at: number | null } => {
      if (bypass || !snapEnabled) return { ms: Math.round(ms), snapped: false, at: null };
      const onPlayhead = Math.abs(ms - playheadMs) <= 120;
      const snapped = snapMs(ms, { playheadMs, gridMs: 100 });
      const moved = Math.abs(snapped - Math.round(ms)) > 0.5;
      return { ms: snapped, snapped: moved, at: moved ? (onPlayhead ? Math.round(playheadMs) : snapped) : null };
    };
    const onMove = (e: PointerEvent) => {
      const bypass = e.shiftKey;
      const layer = layers.find((l) => l.id === drag.layerId);
      const clip = layer?.clips.find((c) => c.id === drag.clipId);
      if (!layer || !clip) return;
      const raw = pctToMs(e.clientX);
      const delta = raw - dragRawBegin.current;
      let nextLayer: TrackLayer;
      let guide: number | null = null;
      if (drag.edge === "body") {
        const r = snap(dragOrigStart.current + delta, bypass);
        nextLayer = moveClip(layer, clip.id, r.ms);
        // The guide sits at the moved clip's new start (snapped edge).
        guide = r.snapped ? r.ms : null;
      } else {
        const r = snap(raw, bypass);
        nextLayer = trimClip(layer, clip.id, drag.edge, r.ms, { durationMs });
        guide = r.snapped ? r.at : null;
      }
      setSnapLineMs(guide);
      // Transient: the whole gesture becomes one undo step (committed on up).
      onChange(
        layers.map((l) => (l.id === layer.id ? nextLayer : l)),
        true,
      );
    };
    const onUp = () => {
      setDrag(null);
      setSnapLineMs(null);
      onEndDrag();
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp, { once: true });
    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
    };
  }, [drag, layers, durationMs, pctToMs, onChange, playheadMs, onEndDrag, snapEnabled]);

  const beginDrag = (e: React.PointerEvent, layerId: string, clipId: string, edge: "body" | "start" | "end") => {
    e.preventDefault();
    e.stopPropagation();
    onSelectClip(clipId);
    dragRawBegin.current = pctToMs(e.clientX);
    const layer = layers.find((l) => l.id === layerId);
    const clip = layer?.clips.find((c) => c.id === clipId);
    dragOrigStart.current = clip?.timelineStartMs ?? dragRawBegin.current;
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
  // Split is valid only when the playhead sits inside the clip with ≥0.1s each side.
  const canSplit =
    !!selected &&
    !drag &&
    playheadMs - selected.clip.timelineStartMs >= 100 &&
    clipOutEndMs(selected.clip) - playheadMs >= 100;

  const ticks = useMemo(() => Array.from({ length: 9 }).map((_, i) => (i / 8) * durationMs), [durationMs]);
  const playheadPct = durationMs > 0 ? (playheadMs / durationMs) * 100 : 0;

  const addItems: DropdownMenuItem[] = [
    { label: t("Video track"), icon: Film01Icon, onSelect: () => addTrack("video") },
    { label: t("Image track"), icon: Image02Icon, onSelect: () => addTrack("image") },
    { label: t("Audio track"), icon: MusicNote01Icon, onSelect: () => addTrack("audio") },
  ];

  return (
    <div className="cp-editor-tracks">
      <div className="cp-editor-tracks-head">
        <b>{t("Tracks")}</b>
        <div className="cp-editor-tracks-head-actions">
          <IconButton
            size="sm"
            variant="ghost"
            icon={UndoIcon}
            label={t("Undo")}
            disabled={!canUndo}
            onClick={onUndo}
          />
          <IconButton
            size="sm"
            variant="ghost"
            icon={RedoIcon}
            label={t("Redo")}
            disabled={!canRedo}
            onClick={onRedo}
          />
          <IconButton
            size="sm"
            variant={snapEnabled ? "secondary" : "ghost"}
            icon={Magnet01Icon}
            label={snapEnabled ? t("Snapping on") : t("Snapping off")}
            pressed={snapEnabled}
            onClick={() => setSnapEnabled((v) => !v)}
          />
          <Button
            size="sm"
            variant="ghost"
            icon={<Icon icon={ScissorIcon} size={15} />}
            disabled={!canSplit}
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
            aria-label={t("Add track")}
            items={addItems}
            trigger={({ triggerProps }) => (
              <Button size="sm" variant="ghost" icon={<Icon icon={PlusIcon} size={15} />} {...triggerProps}>
                {t("Add track")}
              </Button>
            )}
          />
        </div>
      </div>

      <div className="cp-editor-tracks-body">
        <div className="cp-editor-tracks-ruler-row">
          <div className="cp-editor-tracks-label-spacer" />
          <div
            className="cp-editor-tracks-ruler"
            ref={rulerRef}
            onClick={(e) => onSeek(pctToMs(e.clientX))}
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
            {/* Snap guide: a thin accent line at the snapped boundary while a
               drag is in flight (see `snapLineMs`). */}
            {drag && snapLineMs !== null && durationMs > 0 && (
              <span className="cp-editor-tracks-snap-line" style={{ left: `${(snapLineMs / durationMs) * 100}%` }} />
            )}
          </div>
        </div>

        <div className="cp-editor-tracks-layers">
          {drag && snapLineMs !== null && durationMs > 0 && (
            <span
              className="cp-editor-tracks-snap-line cp-editor-tracks-snap-line-full"
              style={{ left: `calc(var(--cp-trk-label-w) + (100% - var(--cp-trk-label-w)) * ${snapLineMs / durationMs})` }}
            />
          )}
          {ordered.length === 0 ? (
            <div className="cp-editor-tracks-empty">{t("No extra tracks yet")}</div>
          ) : (
            ordered.map((layer) => (
              <div
                key={layer.id}
                className={`cp-editor-tracks-row${layer.id === selectedId ? " is-selected" : ""}${layer.enabled ? "" : " is-disabled"}`}
                onClick={() => onSelect(layer.id)}
                role="group"
                aria-label={layer.name || t("Untitled track")}
              >
                <div className="cp-editor-tracks-label">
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
                <div className="cp-editor-tracks-lane">
                  {layer.clips.map((clip) => (
                    <ClipView
                      key={clip.id}
                      projectId={projectId}
                      layerKind={layer.kind}
                      clip={clip}
                      durationMs={durationMs}
                      selected={clip.id === selectedClipId}
                      onBeginDrag={(e, edge) => beginDrag(e, layer.id, clip.id, edge)}
                      onSelect={() => onSelectClip(clip.id)}
                      onDelete={() => onDeleteClip(layer.id, clip.id)}
                      onRelink={() => onRelinkClip(layer.id, clip.id, clip.source.file)}
                    />
                  ))}
                  <span className="cp-editor-tracks-playhead-mini" style={{ left: `${playheadPct}%` }} />
                </div>
              </div>
            ))
          )}
        </div>
      </div>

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
  );
}

function ClipView({
  projectId,
  layerKind,
  clip,
  durationMs,
  selected,
  onBeginDrag,
  onSelect,
  onDelete,
  onRelink,
}: {
  projectId: string;
  layerKind: TrackLayer["kind"];
  clip: TrackClip;
  durationMs: number;
  selected: boolean;
  onBeginDrag: (e: React.PointerEvent, edge: "body" | "start" | "end") => void;
  onSelect: () => void;
  onDelete: () => void;
  onRelink: () => void;
}) {
  // Media gone → the waveform/filmstrip fetch reports it; show a Relink affordance.
  const [missing, setMissing] = useState(false);
  useEffect(() => {
    setMissing(false);
  }, [clip.source.file]);
  const markMissing = useCallback(() => setMissing(true), []);

  const start = durationMs > 0 ? (clip.timelineStartMs / durationMs) * 100 : 0;
  const end = durationMs > 0 ? (clipOutEndMs(clip) / durationMs) * 100 : 0;
  const width = Math.max(0.5, end - start);
  const showThumbs = layerKind === "video" || layerKind === "image";
  const label = clip.text ? clip.text.text || t("Text clip") : clip.source.file;
  return (
    <div
      className={`cp-editor-tracks-clip${selected ? " is-selected" : ""}${missing ? " is-missing" : ""}`}
      style={{ left: `${start}%`, width: `${width}%` }}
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
      <span className="cp-editor-tracks-clip-handle cp-editor-tracks-clip-handle-end" onPointerDown={(e) => onBeginDrag(e, "end")} />
    </div>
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
      <div className="cp-editor-inspector-field">
        <Button size="sm" variant="destructive" onClick={onRemove} icon={<Icon icon={Delete02Icon} size={15} />}>
          {t("Remove track")}
        </Button>
      </div>
    </div>
  );
}

function transitionKindLabel(kind: TransitionKind): string {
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
