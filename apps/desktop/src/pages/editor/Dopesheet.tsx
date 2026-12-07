// W-075 P1 batch 1 (SPARK) → batch 2 (CODEX): dopesheet of the selected clip's
// keyframes (clip.keyframes), one row per param track, time across. Diamonds
// sit at the exact same x as the ruler diamonds in TracksPanel: both use
// viewPct(view, outMsAtContentTick(clip, key.at)) over one shared `view` (same
// px-per-ms / zoom / scroll).
//
// BATCH 2 — EDITING. All writes go through dopesheet-edit.ts (moveKey / addKey
// / removeKey) and land on the clip via `onEditKeyframes(nextTracks)`. Those
// props are OPTIONAL: when the mount supplies them the panel is editable; when
// omitted (as the current TracksPanel mount does) it stays the read-only batch-1
// view, so nothing regresses. Wiring the live editor is a 3-prop mount change in
// TracksPanel (onEditKeyframes, fps, snapEnabled) — see the report.
import { useCallback, useEffect, useRef, useState } from "react";
import { t } from "@/i18n";
import "./dopesheet.css";
import type { ClipKey, ClipKeyframeTrack, TimelineView, TrackClip } from "./tracks";
import { viewMs, viewPct } from "./tracks";
import {
  keyframeTickAt,
  outMsAtContentTick,
  sampleTrack,
  ticksToMs,
  TICKS_PER_MS,
} from "./keyframes";
import {
  addKey,
  currentValue,
  moveKey,
  removeKey,
  type EditBridge,
} from "./dopesheet-edit";
import { curvePath, pointsOf } from "./inspector/easingModel";

/** Params the engine actually samples into the render (document.rs). Others in
 *  clip.keyframes are preserved but not yet rendered by the exporter. */
const RENDERED_PARAMS = new Set(["opacity", "volume", "gainDb"]);

/** The bridge the pure edits need, built once from keyframes.ts. */
const BRIDGE: EditBridge = { ticksPerMs: TICKS_PER_MS, outMsAtContentTick, keyframeTickAt };

export type DopesheetKey = { param: string; at: number };

type Row = { param: string; rendered: boolean; keys: ClipKey[] };

export function Dopesheet({
  clip,
  outEndMs,
  view,
  selectedKey,
  onSelectKey,
  onEditKeyframes,
  fps = 30,
  snapEnabled = true,
}: {
  /** Selected clip (owns the keyframes); null when nothing is selected. */
  clip: TrackClip | null;
  /** Visible end of the clip on the output timeline (for the span shading). */
  outEndMs: number;
  /** Shared timeline viewport — identical object the ruler uses. */
  view: TimelineView;
  selectedKey: DopesheetKey | null;
  onSelectKey: (key: DopesheetKey) => void;
  /* --- batch 2 (editing); omit to keep the read-only view --- */
  /** Write the clip's new keyframe track list (one undo step per call). */
  onEditKeyframes?: (next: ClipKeyframeTrack[]) => void;
  /** Output fps for frame snapping while dragging (matches the ruler). */
  fps?: number;
  /** Snap keyframe drags to frames — the timeline's current N toggle. */
  snapEnabled?: boolean;
}) {
  const editable = !!onEditKeyframes && !!clip;

  const rows = (clip?.keyframes ?? []).map<Row>((tr) => ({
    param: tr.param,
    rendered: RENDERED_PARAMS.has(tr.param),
    keys: [...(tr.keys ?? [])].sort((a, b) => a.at - b.at),
  }));

  const hasKeys = rows.some((r) => r.keys.length > 0);

  // Client-left percent of a content tick, exactly as the ruler does it.
  const pctForTick = (at: number) => (clip ? viewPct(view, outMsAtContentTick(clip, at)) : 0);
  // Shade the clip's own visible [start, outEnd] window so rows read as the clip.
  const clipStartPct = clip ? Math.max(0, viewPct(view, clip.timelineStartMs)) : 0;
  const clipEndPct = clip ? Math.max(0, viewPct(view, outEndMs)) : 0;

  // ---- drag state (batch 2) ----
  // While dragging a diamond we render it at `drag.cur` locally and commit once
  // on pointer-up, so the parent store sees a single write (one undo step).
  const [drag, setDrag] = useState<{ param: string; from: number; cur: number } | null>(null);
  const laneRect = useRef<DOMRect | null>(null);
  const shiftRef = useRef(false);
  const justDragged = useRef(false);

  // Out-ms at a client X over the captured lane rect.
  const outMsAtClientX = useCallback(
    (clientX: number) => {
      const r = laneRect.current;
      if (!r || r.width <= 0) return view.startMs;
      const pct = ((clientX - r.left) / r.width) * 100;
      return viewMs(view, pct);
    },
    [view],
  );

  useEffect(() => {
    if (!drag) return;
    const onMove = (e: PointerEvent) => {
      shiftRef.current = e.shiftKey;
      const outMs = outMsAtClientX(e.clientX);
      const at = keyframeTickAt(clip!, outMs, { snapToFrames: snapEnabled && !e.shiftKey, fps });
      setDrag((d) => (d ? { ...d, cur: at } : d));
    };
    const onUp = () => {
      const d = drag;
      setDrag(null);
      if (!d || !clip || !onEditKeyframes) return;
      if (d.cur !== d.from) {
        const tracks = clip.keyframes ?? [];
        const index = tracks.find((tr) => tr.param === d.param)?.keys?.findIndex((k) => k.at === d.from) ?? -1;
        if (index >= 0) {
          const nextTracks = moveKey(tracks, d.param, index, d.cur, {
            clip, fps, snapToFrames: snapEnabled && !shiftRef.current, bridge: BRIDGE,
          });
          const moved = nextTracks.find((tr) => tr.param === d.param)?.keys?.some((k) => k.at === d.cur);
          if (moved) {
            onEditKeyframes(nextTracks);
            onSelectKey({ param: d.param, at: d.cur });
          }
        }
      }
      // A drag shouldn't also trigger the lane's "add key on click".
      justDragged.current = true;
      setTimeout(() => (justDragged.current = false), 0);
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp, { once: true });
    return () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
    };
  }, [drag, clip, fps, snapEnabled, onEditKeyframes, onSelectKey, outMsAtClientX]);

  const beginDrag = (e: React.PointerEvent, param: string, at: number) => {
    if (!editable) return;
    const lane = (e.currentTarget as HTMLElement).closest(".cp-editor-tracks-dopesheet-lane");
    laneRect.current = lane ? lane.getBoundingClientRect() : null;
    setDrag({ param, from: at, cur: at });
  };

  const removeAt = (param: string, at: number) => {
    if (!clip || !onEditKeyframes) return;
    const tracks = clip.keyframes ?? [];
    const index = tracks.find((tr) => tr.param === param)?.keys?.findIndex((k) => k.at === at) ?? -1;
    if (index < 0) return;
    onEditKeyframes(removeKey(tracks, param, index));
  };

  const addAt = (param: string, laneEl: HTMLElement, clientX: number) => {
    if (!clip || !onEditKeyframes || justDragged.current) return;
    const r = laneEl.getBoundingClientRect();
    if (r.width <= 0) return;
    const outMs = viewMs(view, ((clientX - r.left) / r.width) * 100);
    const at = keyframeTickAt(clip, outMs, { snapToFrames: snapEnabled, fps });
    const tracks = clip.keyframes ?? [];
    const value = currentValue(clip, param);
    onEditKeyframes(addKey(tracks, param, at, value));
    onSelectKey({ param, at });
  };

  return (
    <div className="cp-editor-tracks-dopesheet" role="region" aria-label={t("Dopesheet")}>
      <div className="cp-editor-tracks-dopesheet-head">
        <span className="cp-editor-tracks-hint">{t("Dopesheet")}</span>
        {editable && <span className="cp-editor-tracks-dopesheet-help">{t("Drag to move · right-click to delete")}</span>}
      </div>
      {!clip ? (
        <div className="cp-editor-tracks-dopesheet-empty">{t("Select a clip or track")}</div>
      ) : !hasKeys ? (
        <div className="cp-editor-tracks-dopesheet-empty">
          {t("No keyframes yet — add a track to animate a property.")}
        </div>
      ) : (
        <div className="cp-editor-tracks-dopesheet-rows">
          {rows.map((row) => (
            <div key={row.param} className="cp-editor-tracks-dopesheet-row">
              <div className="cp-editor-tracks-dopesheet-label" title={row.param}>
                <span className="cp-editor-tracks-dopesheet-param">{row.param}</span>
                {row.rendered ? null : (
                  <span className="cp-editor-tracks-dopesheet-nr">{t("Not rendered in export")}</span>
                )}
              </div>
              <div
                className={`cp-editor-tracks-dopesheet-lane${editable ? " is-editable" : ""}`}
                onClick={(e) => addAt(row.param, e.currentTarget, e.clientX)}
              >
                <span
                  className="cp-editor-tracks-dopesheet-span"
                  style={{ left: `${clipStartPct}%`, width: `${Math.max(0, clipEndPct - clipStartPct)}%` }}
                />
                {row.keys.map((k) => {
                  const dragging = drag?.param === row.param && drag.from === k.at;
                  const at = dragging ? drag!.cur : k.at;
                  const isSel =
                    selectedKey?.param === row.param &&
                    (selectedKey.at === at || selectedKey.at === k.at);
                  const timeLabel = `${Math.round(ticksToMs(at))}ms`;
                  const bezier = k.easing && k.easing.type === "bezier";
                  const pts = bezier ? pointsOf(k.easing) : undefined;
                  return (
                    <span key={k.at} className="cp-editor-tracks-dopesheet-kf-wrap" style={{ left: `${pctForTick(at)}%` }}>
                      <span
                        className={`cp-editor-tracks-keyframe${isSel ? " is-selected" : ""}${dragging ? " is-dragging" : ""}${editable ? " is-editable" : ""}`}
                        style={{ left: "0" }}
                        data-param={row.param}
                        data-at={at}
                        role="button"
                        tabIndex={0}
                        title={`${row.param} · ${timeLabel} · ${k.value} · ${k.easing?.type ?? "linear"}`}
                        aria-label={`${t("Keyframe")}: ${row.param} ${k.value} (${k.easing?.type ?? "linear"})`}
                        onPointerDown={(e) => beginDrag(e, row.param, k.at)}
                        onClick={(e) => {
                          e.stopPropagation();
                          onSelectKey({ param: row.param, at });
                        }}
                        onContextMenu={(e) => {
                          if (!editable) return;
                          e.preventDefault();
                          e.stopPropagation();
                          removeAt(row.param, k.at);
                        }}
                        onKeyDown={(e) => {
                          if (e.key === "Enter" || e.key === " ") {
                            e.preventDefault();
                            e.stopPropagation();
                            onSelectKey({ param: row.param, at });
                          } else if ((e.key === "Delete" || e.key === "Backspace") && editable) {
                            e.preventDefault();
                            e.stopPropagation();
                            removeAt(row.param, k.at);
                          }
                        }}
                      />
                      {bezier && pts && (
                        <span className="cp-editor-tracks-kf-curve" aria-hidden="true">
                          <svg width={14} height={14} viewBox="0 0 14 14">
                            <polyline points={curvePath(pts, 14, sampleTrack, 14)} />
                          </svg>
                        </span>
                      )}
                    </span>
                  );
                })}
              </div>
              <div className="cp-editor-tracks-dopesheet-vu" aria-hidden="true" />
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
