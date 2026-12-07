// W-075 P1 batch 1 — dopesheet skeleton. Read-only view of the selected
// clip's keyframes (clip.keyframes): one row per param track, time across.
// Diamonds sit at the exact same x as the ruler diamonds in TracksPanel:
// both use viewPct(view, outMsAtContentTick(clip, key.at)) over one shared
// `view` (same px-per-ms / zoom / scroll), and the same 190px label column.
// This batch does NOT write clip.keyframes — editing is batch 2 (CODEX).
import { useMemo } from "react";
import { t } from "@/i18n";
import "./dopesheet.css";
import type { TimelineView, TrackClip } from "./tracks";
import { clipOutEndMs, viewPct } from "./tracks";
import { outMsAtContentTick, ticksToMs } from "./keyframes";

/** Params the engine actually samples into the render (document.rs). Others in
 *  clip.keyframes are preserved but not yet rendered by the exporter. */
const RENDERED_PARAMS = new Set(["opacity", "volume", "gainDb"]);

export type DopesheetKey = { param: string; at: number };

type Row = { param: string; rendered: boolean; keys: { at: number; value: number; easing?: string }[] };

export function Dopesheet({
  clip,
  outEndMs,
  view,
  selectedKey,
  onSelectKey,
}: {
  /** Selected clip (owns the keyframes); null when nothing is selected. */
  clip: TrackClip | null;
  /** Visible end of the clip on the output timeline (for the span shading). */
  outEndMs: number;
  /** Shared timeline viewport — identical object the ruler uses. */
  view: TimelineView;
  selectedKey: DopesheetKey | null;
  onSelectKey: (key: DopesheetKey) => void;
}) {
  const rows = useMemo<Row[]>(() => {
    const tracks = clip?.keyframes ?? [];
    return tracks.map((tr) => ({
      param: tr.param,
      rendered: RENDERED_PARAMS.has(tr.param),
      keys: (tr.keys ?? [])
        .map((k) => ({ at: k.at, value: k.value, easing: k.easing?.type }))
        .sort((a, b) => a.at - b.at),
    }));
  }, [clip]);

  const hasKeys = rows.some((r) => r.keys.length > 0);

  // Client-left percent of a content tick, exactly as the ruler does it.
  const pctForTick = (at: number) => (clip ? viewPct(view, outMsAtContentTick(clip, at)) : 0);
  // Shade the clip's own visible [start, outEnd] window so rows read as the clip.
  const clipStartPct = clip ? Math.max(0, viewPct(view, clip.timelineStartMs)) : 0;
  const clipEndPct = clip ? Math.max(0, viewPct(view, outEndMs)) : 0;

  return (
    <div className="cp-editor-tracks-dopesheet" role="region" aria-label={t("Dopesheet")}>
      <div className="cp-editor-tracks-dopesheet-head">
        <span className="cp-editor-tracks-hint">{t("Dopesheet")}</span>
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
              <div className="cp-editor-tracks-dopesheet-lane">
                <span
                  className="cp-editor-tracks-dopesheet-span"
                  style={{ left: `${clipStartPct}%`, width: `${Math.max(0, clipEndPct - clipStartPct)}%` }}
                />
                {row.keys.map((k) => {
                  const isSel = selectedKey?.param === row.param && selectedKey.at === k.at;
                  const timeLabel = `${Math.round(ticksToMs(k.at))}ms`;
                  return (
                    <span
                      key={k.at}
                      className={`cp-editor-tracks-keyframe${isSel ? " is-selected" : ""}`}
                      style={{ left: `${pctForTick(k.at)}%` }}
                      data-param={row.param}
                      data-at={k.at}
                      role="button"
                      tabIndex={0}
                      title={`${row.param} · ${timeLabel} · ${k.value} · ${k.easing ?? "linear"}`}
                      aria-label={`${t("Keyframe")}: ${row.param} ${k.value} (${k.easing ?? "linear"})`}
                      onClick={(e) => {
                        e.stopPropagation();
                        onSelectKey({ param: row.param, at: k.at });
                      }}
                      onKeyDown={(e) => {
                        if (e.key === "Enter" || e.key === " ") {
                          e.preventDefault();
                          e.stopPropagation();
                          onSelectKey({ param: row.param, at: k.at });
                        }
                      }}
                    />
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
