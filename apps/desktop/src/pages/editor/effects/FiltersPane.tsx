// W-075-P3: filters page (spec 04-effects.md / 08-media-bin.md). The 57
// `kind:"filter"` packages of Concat, grouped by category with a search — the
// Transitions page's shape (P13). None of them carry an ffmpeg backend yet
// (they are WGSL shaders), so every card is badged Soon and says honestly that
// the engine does not draw it; there is no Apply button that would promise a
// result it cannot deliver.

import { t, tAny } from "@/i18n";
import { useMemo, useState } from "react";
import { groupedByCategory, type CataloguePackage } from "./effects.data";
import { rendersOf } from "./catalogue-filter";
import { renderReality } from "./effects-honesty";
import "./effects.css";

/** The 57 filters, grouped by category, searched on name/id. */
export function FiltersPane({ query = "" }: { query?: string }) {
  const [q, setQ] = useState(query);
  const groups = useMemo(() => groupedByCategory("filter", q), [q]);

  const total = useMemo(() => groups.reduce((n, g) => n + g.items.length, 0), [groups]);
  const rendering = useMemo(
    () => groups.reduce((n, g) => n + g.items.filter((p) => rendersOf(p)).length, 0),
    [groups],
  );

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
        <span className="cx-fx-count" title={t("{rendering} of {total} render", { rendering, total })}>
          {t("{rendering} of {total} render", { rendering, total })}
        </span>
      </div>
      <div className="cx-fx-body">
        <div className="cx-fx-honest-note">{t("The engine does not draw most filters yet")}</div>
        {groups.length === 0 ? (
          <div className="cx-fx-empty">{t("No filters match your search")}</div>
        ) : (
          groups.map(({ category, items }) => (
            <div className="cx-fx-group" key={category}>
              <div className="cx-fx-group-head">{category}</div>
              <div className="cx-fx-grid">
                {items.map((pkg: CataloguePackage) => {
                  const reality = renderReality(pkg);
                  const drawn = reality !== "soon";
                  return (
                    <div
                      key={pkg.id}
                      className="cx-fx-card cx-fx-card-static"
                      title={pkg.description || pkg.id}
                    >
                      <span className="cx-fx-card-name">{pkg.name}</span>
                      <span className="cx-fx-card-meta">
                        <span
                          className="cx-fx-badge"
                          data-live={drawn ? "" : undefined}
                          data-soon={drawn ? undefined : ""}
                        >
                          {drawn ? t("Live") : t("Soon")}
                        </span>
                        <span>
                          {pkg.gpu
                            ? t("Drawn in the preview and on export")
                            : drawn
                              ? t("Drawn")
                              : t("Not drawn yet")}
                        </span>
                      </span>
                    </div>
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
