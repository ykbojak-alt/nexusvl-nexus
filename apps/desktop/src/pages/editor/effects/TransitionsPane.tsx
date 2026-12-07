// W-074-P13: transitions page (spec 04-effects.md §transitions,
// 02-timeline.md transitions). The 28 `kind:"transition"` packages, grouped by
// category with a search — the Audio page's shape from P10. A package the
// engine can draw (TRANSITION_MAP) shows which TransitionKind it renders as and
// applies to the selected clip's start or end edge: an in/out toggle and a
// 100..3000 ms duration written into transitionIn / transitionOut via
// onPatchClip. A package with no engine kind is disabled with an honest note —
// never a dead button.

import { t, tAny } from "@/i18n";
import { useMemo, useState } from "react";
import { Icon } from "@/parts";
import { Delete02Icon, Tick02Icon } from "@hugeicons/core-free-icons";
import { byId, groupedByCategory, type CataloguePackage } from "./effects.data";
import {
  DURATION_DEFAULT_MS,
  DURATION_MAX_MS,
  DURATION_MIN_MS,
  transitionKindOf,
} from "./transitions.data";
import { Param, SelectField } from "../inspector/controls";
import { TRANSITION_KINDS, type TrackClip, type TrackLayer } from "../tracks";
import "./effects.css";

type Edge = "in" | "out";

function findClip(layers: TrackLayer[], clipId: string | null): TrackClip | null {
  if (!clipId) return null;
  for (const layer of layers) {
    const c = layer.clips.find((x) => x.id === clipId);
    if (c) return c;
  }
  return null;
}

const kindLabel = (kind: string): string =>
  TRANSITION_KINDS.find((k) => k.value === kind)?.label ?? kind;

/** The opened transition: which engine kind it renders as, and the edge form. */
function TransitionForm({
  pkg,
  clip,
  onApply,
  onClear,
}: {
  pkg: CataloguePackage;
  clip: TrackClip | null;
  onApply: (edge: Edge, durationMs: number) => void;
  onClear: (edge: Edge) => void;
}) {
  const engineKind = transitionKindOf(pkg.id);
  const [edge, setEdge] = useState<Edge>("in");
  const existing = clip ? (edge === "in" ? clip.transitionIn : clip.transitionOut) : null;
  const [duration, setDuration] = useState<number>(
    existing?.durationMs ?? DURATION_DEFAULT_MS,
  );

  if (!engineKind) {
    return (
      <div className="cx-fx-params">
        <div className="cx-fx-params-head">
          <span className="cx-fx-params-title">{pkg.name}</span>
        </div>
        <div className="cx-fx-params-desc">{pkg.description}</div>
        <div className="cx-fx-foot">
          <button type="button" className="cx-btn" disabled>
            <Icon icon={Tick02Icon} size={14} />
            {t("Apply to selected clip")}
          </button>
          <span className="cx-fx-foot-note">{t("The engine does not draw this transition yet")}</span>
        </div>
      </div>
    );
  }

  const canApply = !!clip;
  return (
    <div className="cx-fx-params">
      <div className="cx-fx-params-head">
        <span className="cx-fx-params-title">{pkg.name}</span>
        <span className="cx-fx-card-meta">
          {pkg.category} · {t("Renders as")} {tAny(kindLabel(engineKind))}
        </span>
      </div>
      {pkg.description && <div className="cx-fx-params-desc">{pkg.description}</div>}

      <div className="cx-param">
        <span className="cx-param-label">{t("Edge")}</span>
        <SelectField
          value={edge}
          options={[
            { value: "in", label: t("Transition in") },
            { value: "out", label: t("Transition out") },
          ]}
          onChange={(v) => setEdge(v as Edge)}
        />
      </div>

      <Param
        label={t("Duration")}
        value={duration}
        min={DURATION_MIN_MS}
        max={DURATION_MAX_MS}
        step={50}
        defaultValue={DURATION_DEFAULT_MS}
        format="int"
        unit="ms"
        onCommit={setDuration}
      />

      <div className="cx-fx-foot">
        <button
          type="button"
          className="cx-btn"
          disabled={!canApply}
          onClick={() => onApply(edge, duration)}
        >
          <Icon icon={Tick02Icon} size={14} />
          {t("Apply to selected clip")}
        </button>
        {existing ? (
          <button type="button" className="cx-btn" onClick={() => onClear(edge)}>
            <Icon icon={Delete02Icon} size={14} />
            {t("Clear transition")}
          </button>
        ) : (
          <span className="cx-fx-foot-note">
            {canApply ? t("Applied · rendered on export") : t("Select a clip or track")}
          </span>
        )}
      </div>
    </div>
  );
}

export function TransitionsPane({
  layers = [],
  selectedClipId = null,
  onPatchClip,
}: {
  layers?: TrackLayer[];
  selectedClipId?: string | null;
  onPatchClip?: (patch: Partial<TrackClip>) => void;
}) {
  const [q, setQ] = useState("");
  const [openId, setOpenId] = useState<string | null>(null);

  const clip = useMemo(() => findClip(layers, selectedClipId), [layers, selectedClipId]);
  const groups = useMemo(() => groupedByCategory("transition", q), [q]);
  const openPkg = openId ? byId(openId) : undefined;

  const apply = (edge: Edge, durationMs: number) => {
    if (!openPkg || !clip) return;
    const kind = transitionKindOf(openPkg.id);
    if (!kind) return;
    const ms = Math.max(DURATION_MIN_MS, Math.min(DURATION_MAX_MS, Math.round(durationMs)));
    onPatchClip?.({
      ...(edge === "in" ? { transitionIn: { kind, durationMs: ms } } : {}),
      ...(edge === "out" ? { transitionOut: { kind, durationMs: ms } } : {}),
    });
  };

  const clear = (edge: Edge) => {
    onPatchClip?.(edge === "in" ? { transitionIn: null } : { transitionOut: null });
  };

  return (
    <div className="cx-fx">
      <div className="cx-fx-search">
        <input
          className="cx-field"
          value={q}
          onChange={(e) => setQ(e.target.value)}
          placeholder={t("Search")}
          aria-label={t("Search")}
        />
      </div>
      <div className="cx-fx-body">
        {!clip && <div className="cx-fx-empty">{t("Select a clip or track")}</div>}
        {openPkg && (
          <TransitionForm
            key={openPkg.id}
            pkg={openPkg}
            clip={clip}
            onApply={apply}
            onClear={clear}
          />
        )}
        {groups.length === 0 ? (
          <div className="cx-fx-empty">{t("No transitions match your search")}</div>
        ) : (
          groups.map(({ category, items }) => (
            <div className="cx-fx-group" key={category}>
              <div className="cx-fx-group-head">{category}</div>
              <div className="cx-fx-grid">
                {items.map((pkg) => {
                  const engineKind = transitionKindOf(pkg.id);
                  return (
                    <button
                      key={pkg.id}
                      type="button"
                      className="cx-fx-card"
                      data-selected={openId === pkg.id ? "" : undefined}
                      data-incompat={engineKind ? undefined : ""}
                      onClick={() => setOpenId(pkg.id === openId ? null : pkg.id)}
                      title={pkg.description || pkg.id}
                    >
                      <span className="cx-fx-card-name">{pkg.name}</span>
                      <span className="cx-fx-card-meta">
                        <span
                          className="cx-fx-badge"
                          data-live={engineKind ? "" : undefined}
                          data-soon={engineKind ? undefined : ""}
                        >
                          {engineKind ? t("Live") : t("Soon")}
                        </span>
                        {engineKind ? tAny(kindLabel(engineKind)) : t("Not drawn yet")}
                      </span>
                    </button>
                  );
                })}
              </div>
            </div>
          ))
        )}
      </div>
    </div>
  );
}
