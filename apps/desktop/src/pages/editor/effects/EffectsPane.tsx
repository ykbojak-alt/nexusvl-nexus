// W-073-P4 / W-074-P10: effect catalogue pane (spec 04-effects.md /
// 08-media-bin.md §4).
//
// The 154-package catalogue, grouped by kind tab (or a single kind for the
// Audio page) then category, with a search. Click a card to open its
// parameter panel; "Apply to selected clip" writes the package (id + params)
// into the clip's `effects` chain via the parent's `onPatchClip`. The applied
// chain at the top lists the selected clip's effects with on/off, edit, remove.
//
// Kind-aware (W-074-P10): a clip's lane kind decides what it can take — an
// audio clip only takes kind:"audio" packages, a video/image/text clip only
// takes filter/effect/transition. An incompatible package disables Apply and
// says why; it is never a silently dead button.
//
// Rendering honesty: the badge reads `pkg.renders` only (never the kind) —
// whoever owns the catalogue sets which packages the engine draws today; the
// WGSL visuals stay "Soon" until their backend lands.

import { t, tAny } from "@/i18n";
import { useMemo, useState } from "react";
import { Icon } from "@/parts";
import {
  ArrowDown02Icon,
  ArrowUp02Icon,
  Copy01Icon,
  Delete02Icon,
  Tick02Icon,
} from "@hugeicons/core-free-icons";
import {
  CATALOGUE,
  KIND_TABS,
  byId,
  countOf,
  defaultParams,
  groupedByCategory,
  type CataloguePackage,
  type CatalogueParam,
  type EffectKind,
} from "./effects.data";
import { countRendering, filterRenderable } from "./catalogue-filter";
import { renderReality } from "./effects-honesty";
import {
  canTake,
  clearChain,
  copyChain,
  kindTarget,
  moveDown,
  moveUp,
  type ChainTarget,
} from "./effects-chain";
import { Param, SelectField, SwitchRow } from "../inspector/controls";
import { renderLaneKind, type ClipEffect, type TrackClip, type TrackLayer } from "../tracks";
import "./effects.css";

/** The lane kind of the selected clip, which decides what it can take. */
type ClipTarget = "audio" | "visual";

/** The clip family an entry lives on, from its lane's render kind. */
function layerTarget(layer: TrackLayer): ChainTarget {
  return kindTarget(renderLaneKind(layer.kind));
}

/** A short human label for a clip: text payload, else the source file name. */
function clipTitle(c: TrackClip): string {
  if (c.text) {
    const s = c.text.text.trim();
    if (s) return s.length > 28 ? `${s.slice(0, 28)}…` : s;
  }
  const base = c.source.file.split(/[\\/]/).pop();
  return base || c.id.slice(0, 8);
}

function findClip(
  layers: TrackLayer[],
  clipId: string | null,
): { clip: TrackClip; target: ClipTarget } | null {
  if (!clipId) return null;
  for (const layer of layers) {
    const clip = layer.clips.find((c) => c.id === clipId);
    if (clip) return { clip, target: layerTarget(layer) };
  }
  return null;
}

/** Audio clip ⇢ audio packages; visual clip ⇢ filter/effect/transition. */
function compatible(pkgKind: EffectKind, target: ClipTarget | null): boolean {
  if (!target) return false;
  return target === "audio" ? pkgKind === "audio" : pkgKind !== "audio";
}

function formatOf(p: CatalogueParam): "int" | "plain" {
  return p.control === "stepper" ? "int" : "plain";
}

/** W-075-P7 / 0.7.2: the honest one-line label for where a package runs today. */
function realityLabel(reality: ReturnType<typeof renderReality>, gpu = false): string {
  switch (reality) {
    case "preview+export":
      return gpu
        ? t("Drawn in the preview and on export (needs a GPU)")
        : t("Heard in the preview and on export");
    case "export":
      return t("Rendered on export only");
    default:
      return t("Stored now · drawn by the engine soon");
  }
}

/** The badge word: Live when it draws anywhere the engine reaches, else Soon. */
function badgeText(reality: ReturnType<typeof renderReality>): string {
  return reality === "soon" ? t("Soon") : t("Live");
}

/** One parameter row, dispatched on the control the catalogue implies. */
function ParamRow({
  p,
  value,
  onChange,
}: {
  p: CatalogueParam;
  value: number;
  onChange: (v: number) => void;
}) {
  if (p.control === "toggle") {
    return (
      <div className="cx-fx-switchrow">
        <span>{tAny(p.label)}</span>
        <SwitchRow
          label={tAny(p.label)}
          checked={value >= 0.5}
          onChange={(on) => onChange(on ? 1 : 0)}
        />
      </div>
    );
  }
  if (p.control === "dropdown" && p.values) {
    return (
      <div className="cx-param">
        <span className="cx-param-label" title={tAny(p.label)}>
          {tAny(p.label)}
        </span>
        <SelectField
          value={String(value)}
          options={p.values.map((v) => ({ value: String(v.value), label: tAny(v.label) }))}
          onChange={(v) => onChange(Number(v))}
        />
      </div>
    );
  }
  // Slider / stepper. Curves (no min/max) are not a single-number control —
  // the panel notes them instead (see ParamPanel). Unit carries dB / % / EV…
  // straight from the manifest, so audio packages read in dB and percent.
  return (
    <Param
      label={tAny(p.label)}
      value={value}
      min={p.min ?? 0}
      max={p.max ?? 1}
      step={p.step ?? 0}
      defaultValue={p.default}
      format={formatOf(p)}
      unit={p.unit ?? undefined}
      onCommit={onChange}
    />
  );
}

/** The opened package: description, grouped parameters, and the apply button. */
function ParamPanel({
  pkg,
  initial,
  canApply,
  hint,
  onApply,
}: {
  pkg: CataloguePackage;
  initial: Record<string, number> | null;
  canApply: boolean;
  /** Why Apply is disabled, when it is — shown instead of a dead button. */
  hint: string | null;
  onApply: (params: Record<string, number>) => void;
}) {
  const [draft, setDraft] = useState<Record<string, number>>(
    () => initial ?? defaultParams(pkg),
  );

  const set = (key: string, v: number) => setDraft((d) => ({ ...d, [key]: v }));

  // Group params by their `group` label (Adjust's Color/Lightness/Curves…),
  // keeping catalogue order; ungrouped params fall under one plain list.
  const sections = useMemo(() => {
    const order: string[] = [];
    const map = new Map<string, CatalogueParam[]>();
    for (const p of pkg.params) {
      const key = p.group ?? "";
      if (!map.has(key)) {
        map.set(key, []);
        if (key) order.push(key);
      }
      map.get(key)!.push(p);
    }
    return order.map((g) => ({ group: g, params: map.get(g)! }));
  }, [pkg]);

  const plain = pkg.params.filter((p) => !p.group);
  // Curves have no min/max → they can't be a single row; note them.
  const curves = pkg.params.filter((p) => p.control === "slider" && p.min == null && p.max == null);

  return (
    <div className="cx-fx-params">
      <div className="cx-fx-params-head">
        <span className="cx-fx-params-title">{pkg.name}</span>
        <span className="cx-fx-card-meta">
          {pkg.category} · {t("{n} parameters", { n: pkg.params.length })}
        </span>
      </div>
      {pkg.description && <div className="cx-fx-params-desc">{pkg.description}</div>}

      {plain.length > 0 && (
        <div className="cx-fx-params-group">
          {plain.map((p) => (
            <ParamRow key={p.key} p={p} value={draft[p.key] ?? p.default} onChange={(v) => set(p.key, v)} />
          ))}
        </div>
      )}

      {sections.map(({ group, params }) => (
        <div className="cx-fx-params-group" key={group}>
          <div className="cx-fx-params-grouphead">{group}</div>
          {params.map((p) => (
            <ParamRow key={p.key} p={p} value={draft[p.key] ?? p.default} onChange={(v) => set(p.key, v)} />
          ))}
        </div>
      ))}

      {curves.length > 0 && (
        <div className="cx-fx-applied-warn">
          {t("Curves ({n}) are edited on the timeline, not here.", { n: curves.length })}
        </div>
      )}

      <div className="cx-fx-foot">
        <button
          type="button"
          className="cx-btn"
          disabled={!canApply}
          onClick={() => onApply(draft)}
        >
          <Icon icon={Tick02Icon} size={14} />
          {t("Apply to selected clip")}
        </button>
        {hint ? (
          <span className="cx-fx-foot-note">{hint}</span>
        ) : (
          <span className="cx-fx-foot-note">{realityLabel(renderReality(pkg), pkg.gpu)}</span>
        )}
      </div>
    </div>
  );
}

export function EffectsPane({
  layers = [],
  selectedClipId = null,
  onPatchClip,
  onPatchClipById,
  onlyKind,
}: {
  layers?: TrackLayer[];
  selectedClipId?: string | null;
  onPatchClip?: (patch: Partial<TrackClip>) => void;
  /** W-075 P5: write a chain into another clip (the "copy to…" target). */
  onPatchClipById?: (clipId: string, patch: Partial<TrackClip>) => void;
  /** Pin to one kind (the Audio page) and hide the kind tabs. */
  onlyKind?: EffectKind;
}) {
  const [kind, setKind] = useState<EffectKind>(onlyKind ?? "filter");
  const [q, setQ] = useState("");
  const [renderedOnly, setRenderedOnly] = useState(false);
  const [openId, setOpenId] = useState<string | null>(null);
  const [copyOpen, setCopyOpen] = useState(false);

  const found = useMemo(() => findClip(layers, selectedClipId), [layers, selectedClipId]);
  const clip = found?.clip ?? null;
  const target = found?.target ?? null;
  const chain: ClipEffect[] = clip?.effects ?? [];

  // The applied chain is scoped to the page: the Audio page shows audio
  // effects, the catalogue page shows them all.
  const shownChain = onlyKind ? chain.filter((e) => byId(e.id)?.kind === onlyKind) : chain;

  const activeKind = onlyKind ?? kind;
  const groups = useMemo(() => {
    const gs = groupedByCategory(activeKind, q);
    if (!renderedOnly) return gs;
    return gs
      .map((g) => ({ category: g.category, items: filterRenderable(g.items, true) }))
      .filter((g) => g.items.length > 0);
  }, [activeKind, q, renderedOnly]);
  // Live/total counts for the active kind, shown over the grid.
  const ofKind = useMemo(() => CATALOGUE.filter((p) => p.kind === activeKind), [activeKind]);
  const liveOfKind = countRendering(ofKind);
  const openPkg = openId ? byId(openId) : undefined;
  const openInChain = openId ? chain.find((e) => e.id === openId) : undefined;

  const writeChain = (next: ClipEffect[]) => {
    onPatchClip?.({ effects: next.length ? next : undefined });
  };

  const apply = (pkg: CataloguePackage, params: Record<string, number>) => {
    if (!compatible(pkg.kind, target)) return;
    const existing = chain.findIndex((e) => e.id === pkg.id);
    const entry: ClipEffect = { id: pkg.id, params, enabled: true };
    const next =
      existing >= 0
        ? chain.map((e, i) => (i === existing ? entry : e))
        : [...chain, entry];
    writeChain(next);
    setOpenId(null);
  };

  const toggle = (id: string) => {
    writeChain(chain.map((e) => (e.id === id ? { ...e, enabled: !e.enabled } : e)));
  };

  const remove = (id: string) => {
    writeChain(chain.filter((e) => e.id !== id));
    if (openId === id) setOpenId(null);
  };

  // W-075-P5: reorder — operate on the FULL chain by id so the engine's
  // render order (array index) is what changes. On the scoped (Audio) page the
  // hidden visual packages stay put; we step past them to the nearest *shown*
  // neighbour so the visible order and the result agree.
  const move = (id: string, dir: "up" | "down") => {
    const sIdx = shownChain.findIndex((e) => e.id === id);
    if (sIdx < 0) return;
    const nbIdx = dir === "up" ? sIdx - 1 : sIdx + 1;
    if (nbIdx < 0 || nbIdx >= shownChain.length) return;
    if (!onlyKind) {
      writeChain(dir === "up" ? moveUp(chain, sIdx) : moveDown(chain, sIdx));
      return;
    }
    const neighborId = shownChain[nbIdx].id;
    const i = chain.findIndex((e) => e.id === id);
    const j = chain.findIndex((e) => e.id === neighborId);
    if (i < 0 || j < 0) return;
    const next = chain.slice();
    [next[i], next[j]] = [next[j], next[i]];
    writeChain(next);
  };

  // Copy this clip's chain onto another clip: a deep copy, replacing the
  // target's chain (the picker says "Replace" so there is no surprise).
  const copyTo = (targetClipId: string) => {
    if (!onPatchClipById) return;
    onPatchClipById(targetClipId, { effects: copyChain(chain) });
    setCopyOpen(false);
  };

  const clear = () => {
    onPatchClip?.({ effects: clearChain() });
    setOpenId(null);
  };

  // Candidate clips for "copy to…": every clip but the source, each with a
  // compatibility verdict (kind-aware, like apply) so incompatible targets
  // are disabled with a reason instead of silently hidden.
  const copyTargets = useMemo(() => {
    if (!clip) return [];
    const kinds = chain.map((e) => byId(e.id)?.kind ?? "effect");
    const out: { clip: TrackClip; layer: TrackLayer; ok: boolean; replace: boolean }[] = [];
    for (const layer of layers) {
      for (const c of layer.clips) {
        if (c.id === clip.id) continue;
        const ok = canTake(kinds, layerTarget(layer));
        out.push({ clip: c, layer, ok, replace: (c.effects?.length ?? 0) > 0 });
      }
    }
    return out;
  }, [clip, layers, chain]);

  // The chain's family, for the "incompatible" title (audio chain ⇒ audio clips).
  const chainTarget: ChainTarget =
    chain.length > 0 ? kindTarget(byId(chain[0].id)?.kind ?? "effect") : "visual";

  // Why the open package cannot be applied right now, if it cannot.
  const openHint = useMemo(() => {
    if (!openPkg) return null;
    if (!clip) return t("Select a clip or track");
    if (!compatible(openPkg.kind, target)) {
      return openPkg.kind === "audio"
        ? t("This effect applies to audio clips")
        : t("This effect applies to video clips");
    }
    if (!onPatchClip) return t("This clip cannot take effects");
    return null;
  }, [openPkg, clip, target, onPatchClip]);

  const canApply = !!clip && !!onPatchClip && !!openPkg && compatible(openPkg.kind, target);
  const scoped = onlyKind === "audio";

  return (
    <div className="cx-fx">
      {!onlyKind && (
        <div className="cx-fx-kinds" role="tablist">
          {KIND_TABS.map((tab) => {
            const total = countOf(tab.kind);
            const live = countRendering(CATALOGUE.filter((p) => p.kind === tab.kind));
            return (
              <button
                key={tab.kind}
                type="button"
                role="tab"
                className="cx-fx-kind"
                aria-selected={kind === tab.kind}
                data-active={kind === tab.kind ? "" : undefined}
                onClick={() => {
                  setKind(tab.kind);
                  setOpenId(null);
                }}
              >
                {t(tab.labelKey)}
                <span
                  className="cx-fx-kind-count"
                  title={t("{rendering} of {total} render", { rendering: live, total })}
                >
                  {live}/{total}
                </span>
              </button>
            );
          })}
        </div>
      )}

      <div className="cx-fx-search">
        <input
          className="cx-field"
          value={q}
          onChange={(e) => setQ(e.target.value)}
          placeholder={t("Search")}
          aria-label={t("Search")}
        />
        <label className="cx-fx-toggle" title={t("Only rendered")}>
          <input
            type="checkbox"
            checked={renderedOnly}
            onChange={(e) => setRenderedOnly(e.target.checked)}
          />
          <span>{t("Only rendered")}</span>
        </label>
      </div>

      <div className="cx-fx-subbar">
        <span
          className="cx-fx-subbar-count"
          title={t("{rendering} of {total} render", { rendering: liveOfKind, total: ofKind.length })}
        >
          {t("{rendering} of {total} render", { rendering: liveOfKind, total: ofKind.length })}
        </span>
      </div>

      <div className="cx-fx-body">
        {!clip ? (
          <div className="cx-fx-empty">{t("Select a clip or track")}</div>
        ) : (
          <div className="cx-fx-applied">
            <div className="cx-fx-applied-head">
              <b>{scoped ? t("Applied audio effects") : t("Applied effects")}</b>
              <span>{shownChain.length ? t("{n} applied", { n: shownChain.length }) : ""}</span>
              {chain.length > 0 && (
                <div className="cx-fx-applied-actions">
                  <button
                    type="button"
                    className="cx-iconbtn"
                    title={t("Copy chain to…")}
                    onClick={() => setCopyOpen((v) => !v)}
                    data-active={copyOpen ? "" : undefined}
                  >
                    <Icon icon={Copy01Icon} size={14} />
                    {t("Copy chain to…")}
                  </button>
                  <button
                    type="button"
                    className="cx-iconbtn"
                    title={t("Clear chain")}
                    onClick={clear}
                  >
                    {t("Clear chain")}
                  </button>
                </div>
              )}
            </div>

            {chain.length > 0 && (
              <div className="cx-fx-applied-order-note">{t("Applied in order, top to bottom")}</div>
            )}

            {copyOpen && chain.length > 0 && (
              <div className="cx-fx-copy">
                <div className="cx-fx-copy-head">{t("Copy chain to…")}</div>
                {copyTargets.length === 0 ? (
                  <div className="cx-fx-empty">{t("No other clips in this project")}</div>
                ) : (
                  copyTargets.map(({ clip: c, layer, ok, replace }) => (
                    <button
                      key={c.id}
                      type="button"
                      className="cx-fx-copy-target"
                      disabled={!ok || !onPatchClipById}
                      title={
                        ok
                          ? replace
                            ? t("Replace this clip's effects")
                            : t("Copy here")
                          : chainTarget === "audio"
                            ? t("This effect applies to audio clips")
                            : t("This effect applies to video clips")
                      }
                      onClick={() => copyTo(c.id)}
                    >
                      <span className="cx-fx-copy-name">{clipTitle(c)}</span>
                      <span className="cx-fx-copy-meta">
                        {layer.name} · {t("at {ms} ms", { ms: Math.round(c.timelineStartMs) })}
                        {replace ? ` · ${t("Replace")}` : ""}
                      </span>
                    </button>
                  ))
                )}
              </div>
            )}

            {shownChain.length === 0 ? (
              <div className="cx-fx-empty">{t("No effects applied yet")}</div>
            ) : (
              shownChain.map((e, idx) => {
                const pkg = byId(e.id);
                const firstShown = idx === 0;
                const lastShown = idx === shownChain.length - 1;
                const reality = pkg ? renderReality(pkg) : "soon";
                return (
                  <div key={e.id} className="cx-fx-applied-item" data-off={e.enabled ? undefined : ""}>
                    <div className="cx-fx-applied-row">
                      <span className="cx-fx-applied-order">{idx + 1}</span>
                      <button
                        type="button"
                        className="cx-iconbtn"
                        title={e.enabled ? t("Turn off") : t("Turn on")}
                        onClick={() => toggle(e.id)}
                      >
                        <Icon icon={Tick02Icon} size={14} />
                      </button>
                      <span className="cx-fx-applied-name" title={e.id}>
                        {pkg?.name ?? e.id}
                      </span>
                      {reality === "soon" && (
                        <span className="cx-fx-applied-warn" data-reality={reality}>
                          {t("Soon")}
                        </span>
                      )}
                      <button
                        type="button"
                        className="cx-iconbtn cx-fx-move"
                        disabled={firstShown}
                        title={firstShown ? t("Already first") : t("Move up")}
                        onClick={() => move(e.id, "up")}
                      >
                        <Icon icon={ArrowUp02Icon} size={14} />
                      </button>
                      <button
                        type="button"
                        className="cx-iconbtn cx-fx-move"
                        disabled={lastShown}
                        title={lastShown ? t("Already last") : t("Move down")}
                        onClick={() => move(e.id, "down")}
                      >
                        <Icon icon={ArrowDown02Icon} size={14} />
                      </button>
                      {pkg && (
                        <button
                          type="button"
                          className="cx-iconbtn"
                          title={t("Edit")}
                          onClick={() => setOpenId(e.id)}
                        >
                          {t("Edit")}
                        </button>
                      )}
                      <button
                        type="button"
                        className="cx-iconbtn"
                        title={t("Remove")}
                        onClick={() => remove(e.id)}
                      >
                        <Icon icon={Delete02Icon} size={14} />
                      </button>
                    </div>
                    {pkg && (
                      <div className="cx-fx-applied-reality" data-reality={reality}>
                        {realityLabel(reality)}
                      </div>
                    )}
                  </div>
                );
              })
            )}
          </div>
        )}

        {openPkg && (
          <ParamPanel
            key={`${openPkg.id}:${openInChain ? "chain" : "new"}`}
            pkg={openPkg}
            initial={openInChain?.params ?? null}
            canApply={canApply}
            hint={openHint}
            onApply={(params) => apply(openPkg, params)}
          />
        )}

        {groups.length === 0 ? (
          <div className="cx-fx-empty">{t("No effects match your search")}</div>
        ) : (
          groups.map(({ category, items }) => (
            <div className="cx-fx-group" key={category}>
              <div className="cx-fx-group-head">{category}</div>
              <div className="cx-fx-grid">
                {items.map((pkg) => {
                  const ok = compatible(pkg.kind, target);
                  const reality = renderReality(pkg);
                  return (
                    <button
                      key={pkg.id}
                      type="button"
                      className="cx-fx-card"
                      data-selected={openId === pkg.id ? "" : undefined}
                      data-incompat={clip && !ok ? "" : undefined}
                      onClick={() => setOpenId(pkg.id === openId ? null : pkg.id)}
                      title={`${pkg.description || pkg.id} — ${realityLabel(reality, pkg.gpu)}`}
                    >
                      <span className="cx-fx-card-name">{pkg.name}</span>
                      <span className="cx-fx-card-meta">
                        <span
                          className="cx-fx-badge"
                          data-live={reality !== "soon" ? "" : undefined}
                          data-soon={reality === "soon" ? "" : undefined}
                          title={realityLabel(reality, pkg.gpu)}
                        >
                          {badgeText(reality)}
                        </span>
                        {t("{n} parameters", { n: pkg.nParams })}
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

/** Kept for callers that want the raw catalogue (tests, other shelves). */
export { CATALOGUE };
