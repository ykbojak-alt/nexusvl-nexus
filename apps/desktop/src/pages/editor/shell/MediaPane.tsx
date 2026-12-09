import { t } from "@/i18n";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@/lib/bridge";
import { Icon } from "@/parts";
import { Film01Icon, Image02Icon, MusicNote01Icon, Upload01Icon } from "@hugeicons/core-free-icons";
import type { Asset, AssetKind, LibPage } from "@/pages/library/model";
import { EffectsPane } from "../effects/EffectsPane";
import { TransitionsPane } from "../effects/TransitionsPane";
import { FiltersPane } from "../effects/FiltersPane";
import { CaptionsPane } from "../captions/CaptionsPane";
import { TemplatesPane } from "./TemplatesPane";
import { TextPane } from "./TextPane";
import { MediaPreview } from "./MediaPreview";
import type { CaptionStyle } from "../tracks";
import { CATALOGUE } from "../effects/effects.data";
import { countRendering } from "../effects/catalogue-filter";
import type { TrackClip, TrackLayer } from "../tracks";

// W-073 P1: Concat media bin (spec 08-media-bin.md). Page-chip strip +
// kind sidebar + card grid over the same `library_query` the picker uses.
// P2 adds drag payloads `media:{id}`; P4 fills the Effects shelf and a real
// "soon" placeholder for the rest.

type PickKind = "video" | "audio" | "image";

const PAGES = [
  "Media",
  "Audio",
  "Text",
  "Captions",
  "Stickers",
  "Transitions",
  "Effects",
  "Filters",
  "Adjustments",
  "Templates",
] as const;

function kindOf(a: Asset): PickKind | null {
  const k = a.type as AssetKind;
  return k === "video" || k === "audio" || k === "image" ? k : null;
}

function kindIcon(kind: PickKind) {
  if (kind === "audio") return MusicNote01Icon;
  if (kind === "image") return Image02Icon;
  return Film01Icon;
}

const PAGE_LIMIT = 200;

// W-075-P3: per-page package counts — how many of each kind, how many render.
// "Media" spans the whole catalogue; the shelf pages pin one kind each.
const PAGE_KIND: Partial<Record<(typeof PAGES)[number], string | null>> = {
  Media: null,
  Effects: "effect",
  Audio: "audio",
  Transitions: "transition",
  Filters: "filter",
};

function pageCounts(page: (typeof PAGES)[number]): { total: number; live: number } | null {
  if (!(page in PAGE_KIND)) return null;
  const kind = PAGE_KIND[page];
  const pkgs = kind ? CATALOGUE.filter((p) => p.kind === kind) : CATALOGUE;
  return { total: pkgs.length, live: countRendering(pkgs) };
}

export function MediaPane({
  busy,
  onPick,
  onImport,
  layers,
  selectedClipId,
  onPatchClip,
  onPatchClipById,
  onLayersChange,
  projectId,
  captionStyles,
  onTemplateApplied,
  onTemplateBeforeApply,
  onAddTextClip,
}: {
  busy?: boolean;
  onPick: (a: Asset) => void;
  onImport: () => void;
  /** W-073 P4: the editor's layers + selection + clip patch, for the
   *  Effects shelf. Optional so the picker (no editor state) still works —
   *  without them the Effects pane shows "select a clip". */
  layers?: TrackLayer[];
  selectedClipId?: string | null;
  onPatchClip?: (patch: Partial<TrackClip>) => void;
  /** W-075 P5: patch an arbitrary clip by id — the effect-chain "copy to…"
   *  writes into another clip, not just the selected one. */
  onPatchClipById?: (clipId: string, patch: Partial<TrackClip>) => void;
  /** W-073-P5a: whole-layers write for the Captions page (SRT import). */
  onLayersChange?: (next: TrackLayer[]) => void;
  /** W-073-P5b: enables "From transcript" on the Captions page. */
  projectId?: string;
  /** W-073-P5c: named caption styles for imported clips. */
  captionStyles?: Record<string, unknown>;
  /** W-073-P7c: reload the project after a template is applied. */
  onTemplateApplied?: () => void;
  /** W-073 fix: snapshot the timeline before a template replaces it (undo). */
  onTemplateBeforeApply?: () => void;
  /** W-073-P7d: Text page — add a styled text clip at the playhead. */
  onAddTextClip?: (style: string | null) => void;
}) {
  const [page, setPage] = useState<(typeof PAGES)[number]>("Media");
  const [kind, setKind] = useState<PickKind | "">("");
  const [q, setQ] = useState("");
  const [items, setItems] = useState<Asset[]>([]);
  const [loading, setLoading] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  // W-073: double-click opens a built-in player; single click still adds.
  // A click waits briefly so a double-click never also fires the add.
  const [preview, setPreview] = useState<Asset | null>(null);
  const clickTimer = useRef<number | null>(null);
  const gen = useRef(0);

  const load = useCallback(async (kindArg: PickKind | "", text: string) => {
    const my = ++gen.current;
    setLoading(true);
    setErr(null);
    try {
      const query: Record<string, unknown> = { limit: PAGE_LIMIT, offset: 0 };
      if (kindArg) query.kind = kindArg;
      if (text.trim()) query.q = text.trim();
      const r = await invoke<LibPage>("library_query", { q: query });
      if (my !== gen.current) return;
      setItems((r.items ?? []).filter((a) => a.exists && kindOf(a) !== null));
    } catch (e) {
      if (my === gen.current) setErr(String(e));
    } finally {
      if (my === gen.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    const id = window.setTimeout(() => void load(kind, q), 180);
    return () => window.clearTimeout(id);
  }, [kind, q, load]);

  // Clear a pending single-click when the pane unmounts mid-wait.
  useEffect(() => () => {
    if (clickTimer.current != null) window.clearTimeout(clickTimer.current);
  }, []);

  const onCardClick = (a: Asset) => {
    if (clickTimer.current != null) window.clearTimeout(clickTimer.current);
    clickTimer.current = window.setTimeout(() => {
      clickTimer.current = null;
      onPick(a);
    }, 220);
  };

  const onCardDoubleClick = (a: Asset) => {
    if (clickTimer.current != null) {
      window.clearTimeout(clickTimer.current);
      clickTimer.current = null;
    }
    setPreview(a);
  };

  const kinds = useMemo(
    () => [
      { value: "" as const, label: t("All media") },
      { value: "video" as const, label: t("Video") },
      { value: "audio" as const, label: t("Audio") },
      { value: "image" as const, label: t("Images") },
    ],
    [],
  );

  return (
    <section className="cx-pane cx-media" aria-label={t("Media")}>
      <div className="cx-media-pages">
        {PAGES.map((p) => {
          const live =
            p === "Media" || p === "Text" || p === "Effects" || p === "Audio" || p === "Transitions" || p === "Filters" || p === "Captions" || p === "Templates";
          const counts = pageCounts(p);
          return (
            <button
              key={p}
              type="button"
              className="cx-chip"
              data-active={page === p ? "" : undefined}
              data-live={live ? "" : undefined}
              title={live ? undefined : t("Coming in a later update")}
              onClick={() => setPage(p)}
            >
              {t(p)}
              {counts && (
                <span
                  className="cx-chip-count"
                  title={t("{rendering} of {total} render", { rendering: counts.live, total: counts.total })}
                >
                  {counts.live}/{counts.total}
                </span>
              )}
            </button>
          );
        })}
      </div>
      {page === "Effects" ? (
        <EffectsPane
          layers={layers}
          selectedClipId={selectedClipId}
          onPatchClip={onPatchClip}
          onPatchClipById={onPatchClipById}
        />
      ) : page === "Audio" ? (
        <EffectsPane
          layers={layers}
          selectedClipId={selectedClipId}
          onPatchClip={onPatchClip}
          onPatchClipById={onPatchClipById}
          onlyKind="audio"
        />
      ) : page === "Transitions" ? (
        <TransitionsPane
          layers={layers}
          selectedClipId={selectedClipId}
          onPatchClip={onPatchClip}
        />
      ) : page === "Filters" ? (
        <FiltersPane />
      ) : page === "Captions" ? (
        <CaptionsPane layers={layers} onLayersChange={onLayersChange} busy={busy} projectId={projectId} captionStyles={captionStyles} />
      ) : page === "Templates" ? (
        <TemplatesPane
          projectId={projectId}
          onApplied={onTemplateApplied}
          onBeforeApply={onTemplateBeforeApply}
          busy={busy}
        />
      ) : page === "Text" ? (
        <TextPane
          styles={captionStyles as Record<string, CaptionStyle> | undefined}
          onAddText={onAddTextClip}
          busy={busy}
        />
      ) : page !== "Media" ? (
        <div className="cx-media-body">
          <div className="cx-media-empty">
            {t(page)} · {t("Coming in a later update")}
          </div>
        </div>
      ) : (
      <div className="cx-media-body">
        <div className="cx-media-side">
          {kinds.map((k) => (
            <button
              key={k.value || "all"}
              type="button"
              className="cx-sideitem"
              data-active={kind === k.value ? "" : undefined}
              onClick={() => setKind(k.value)}
            >
              {k.label}
            </button>
          ))}
        </div>
        <div className="cx-media-main">
          <div className="cx-media-bar">
            <input
              className="cx-field cx-media-search"
              value={q}
              onChange={(e) => setQ(e.target.value)}
              placeholder={t("Search")}
              aria-label={t("Search")}
            />
            <button type="button" className="cx-btn" onClick={onImport} disabled={busy}>
              <Icon icon={Upload01Icon} size={14} />
              {busy ? t("Importing…") : t("Import")}
            </button>
          </div>
          <div className="cx-media-grid" role="list">
            {err ? (
              <div className="cx-media-empty">{t("Couldn't load the Library§legacy-fdc6609d")}</div>
            ) : loading && items.length === 0 ? (
              <div className="cx-media-empty">{t("Loading…")}</div>
            ) : items.length === 0 ? (
              <div className="cx-media-empty">{t("No media in the Library")}</div>
            ) : (
              items.map((a) => {
                const k = kindOf(a)!;
                return (
                  <button
                    key={a.id}
                    type="button"
                    role="listitem"
                    className="cx-mediacard"
                    disabled={busy}
                    onClick={() => onCardClick(a)}
                    onDoubleClick={() => onCardDoubleClick(a)}
                    // W-073 P2c: Concat `media:{id}` drag payload — the
                    // timeline accepts application/x-nexusvl-media drops.
                    draggable
                    onDragStart={(e) => {
                      e.dataTransfer.setData(
                        "application/x-nexusvl-media",
                        JSON.stringify({
                          path: a.path,
                          kind: k,
                          durMs: Math.round((a.durS ?? 0) * 1000),
                        }),
                      );
                      e.dataTransfer.effectAllowed = "copy";
                    }}
                    title={a.title || a.path}
                  >
                    <span className="cx-mediacard-thumb">
                      <Icon icon={kindIcon(k)} size={22} />
                    </span>
                    <span className="cx-mediacard-name">{a.title || a.path}</span>
                    <span className="cx-mediacard-meta">
                      {[k, a.dur, a.size].filter(Boolean).join(" · ")}
                    </span>
                  </button>
                );
              })
            )}
          </div>
        </div>
      </div>
      )}
      <MediaPreview asset={preview} onClose={() => setPreview(null)} />
    </section>
  );
}
