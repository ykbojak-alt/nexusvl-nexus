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
  Delete02Icon,
  EyeIcon,
  Film01Icon,
  Image02Icon,
  LockIcon,
  MusicNote01Icon,
  PlusIcon,
  ViewOffSlashIcon,
} from "@hugeicons/core-free-icons";
import {
  addLayer,
  clipOutEndMs,
  moveClip,
  moveLayer,
  removeLayer,
  trimClip,
  type TrackClip,
  type TrackLayer,
  LAYER_KINDS,
} from "./tracks";

function formatMs(ms: number): string {
  const total = Math.max(0, Math.round(ms / 1000));
  const m = Math.floor(total / 60);
  const s = total % 60;
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

function kindIcon(kind: TrackLayer["kind"]): HugeIcon {
  if (kind === "audio") return MusicNote01Icon;
  if (kind === "image") return Image02Icon;
  return Film01Icon;
}

function kindLabel(kind: TrackLayer["kind"]): "Video" | "Image" | "Audio" {
  if (kind === "audio") return "Audio";
  if (kind === "image") return "Image";
  return "Video";
}

// ---------------------------------------------------------------------------
// W-070 E4 (frontend half): multi-track Tracks panel over the v2 `layers[]`
// model (crates/nexusvl-editor-engine schemaVersion 2). Add / remove / reorder
// / enable / lock and clip trimming live in React state; the caller persists
// via `recorder_project_layers_save` (backend `131ec21`). Drag uses pointer
// events — no dnd dependency.
// ---------------------------------------------------------------------------

type Change = (next: TrackLayer[]) => void;

export function TracksPanel({
  layers,
  selectedId,
  durationMs,
  playheadMs,
  dirty,
  saving,
  onSelect,
  onChange,
  onSeek,
  onSave,
  onAddClip,
}: {
  layers: TrackLayer[];
  selectedId: string | null;
  durationMs: number;
  playheadMs: number;
  dirty: boolean;
  saving: boolean;
  onSelect: (id: string) => void;
  onChange: Change;
  onSeek: (ms: number) => void;
  onSave: () => void;
  onAddClip: (layerId: string) => void;
}) {
  const rulerRef = useRef<HTMLDivElement>(null);
  const dragStartMs = useRef(0);
  const [drag, setDrag] = useState<{ layerId: string; clipId: string; edge: "body" | "start" | "end" } | null>(null);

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
    const onMove = (e: PointerEvent) => {
      const layer = layers.find((l) => l.id === drag.layerId);
      const clip = layer?.clips.find((c) => c.id === drag.clipId);
      if (!layer || !clip) return;
      const at = pctToMs(e.clientX);
      const nextLayer =
        drag.edge === "body"
          ? moveClip(layer, clip.id, clip.timelineStartMs + (at - dragStartMs.current))
          : trimClip(layer, clip.id, drag.edge, at, { durationMs });
      onChange(layers.map((l) => (l.id === layer.id ? nextLayer : l)));
      dragStartMs.current = at;
    };
    const onUp = () => setDrag(null);
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp, { once: true });
    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
    };
  }, [drag, layers, durationMs, pctToMs, onChange]);

  const beginDrag = (e: React.PointerEvent, layerId: string, clipId: string, edge: "body" | "start" | "end") => {
    e.preventDefault();
    e.stopPropagation();
    dragStartMs.current = pctToMs(e.clientX);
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
          <div className="cp-editor-tracks-ruler" ref={rulerRef} onClick={(e) => onSeek(pctToMs(e.clientX))} role="presentation">
            {ticks.map((ms, i) => (
              <span key={i} className="cp-editor-tracks-tick" style={{ left: `${(i / 8) * 100}%` }}>
                {formatMs(ms)}
              </span>
            ))}
          </div>
        </div>

        <div className="cp-editor-tracks-layers">
          {ordered.length === 0 ? (
            <div className="cp-editor-tracks-empty">{t("No extra tracks yet")}</div>
          ) : (
            ordered.map((layer) => (
              <div
                key={layer.id}
                className={`cp-editor-tracks-row${layer.id === selectedId ? " is-selected" : ""}${layer.enabled ? "" : " is-disabled"}`}
                onClick={() => onSelect(layer.id)}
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
                      clip={clip}
                      durationMs={durationMs}
                      onBeginDrag={(e, edge) => beginDrag(e, layer.id, clip.id, edge)}
                    />
                  ))}
                  <span className="cp-editor-tracks-playhead-mini" style={{ left: `${playheadPct}%` }} />
                </div>
              </div>
            ))
          )}
        </div>
      </div>
    </div>
  );
}

function ClipView({
  clip,
  durationMs,
  onBeginDrag,
}: {
  clip: TrackClip;
  durationMs: number;
  onBeginDrag: (e: React.PointerEvent, edge: "body" | "start" | "end") => void;
}) {
  const start = durationMs > 0 ? (clip.timelineStartMs / durationMs) * 100 : 0;
  const end = durationMs > 0 ? (clipOutEndMs(clip) / durationMs) * 100 : 0;
  const width = Math.max(0.5, end - start);
  return (
    <div
      className="cp-editor-tracks-clip"
      style={{ left: `${start}%`, width: `${width}%` }}
      title={clip.source.file}
      onPointerDown={(e) => onBeginDrag(e, "body")}
    >
      <span className="cp-editor-tracks-clip-handle cp-editor-tracks-clip-handle-start" onPointerDown={(e) => onBeginDrag(e, "start")} />
      <span className="cp-editor-tracks-clip-name">{clip.source.file}</span>
      <span className="cp-editor-tracks-clip-handle cp-editor-tracks-clip-handle-end" onPointerDown={(e) => onBeginDrag(e, "end")} />
    </div>
  );
}

// ---------------------------------------------------------------------------
// Inspector: settings for the selected layer (reads/edits the v2 TrackLayer).
// ---------------------------------------------------------------------------

export function TrackInspector({
  layer,
  onChange,
  onRemove,
}: {
  layer: TrackLayer | null;
  onChange: (patch: Partial<TrackLayer>) => void;
  onRemove: () => void;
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
      <div className="cp-editor-inspector-field">
        <Button size="sm" variant="destructive" onClick={onRemove} icon={<Icon icon={Delete02Icon} size={15} />}>
          {t("Remove track")}
        </Button>
      </div>
    </div>
  );
}
