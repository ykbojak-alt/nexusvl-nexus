import { t } from "@/i18n";
import type { ReactNode } from "react";

/**
 * Concat inspector pane chrome (W-073 P1, spec 01/03): header with the
 * selected clip/track name, optional vertical tab rail (spec 03 §1:
 * Video / Audio tabs follow the selection, ≤3 tabs), scrollable body.
 */
export type InspectorTab = { id: string; label: string };

export function InspectorPane({
  title,
  subtitle,
  tabs,
  activeTab,
  onTab,
  children,
}: {
  title: string;
  subtitle?: string;
  tabs?: InspectorTab[];
  activeTab?: string;
  onTab?: (id: string) => void;
  children: ReactNode;
}) {
  return (
    <section className="cx-pane cx-inspector" aria-label={t("Inspector")}>
      <div className="cx-inspector-head">
        <span className="cx-inspector-title">{title}</span>
        {subtitle && <span className="cx-inspector-sub">{subtitle}</span>}
      </div>
      <div className="cx-inspector-main">
        {tabs && tabs.length > 0 && (
          <div className="cx-inspector-tabs" role="tablist">
            {tabs.map((tab) => (
              <button
                key={tab.id}
                type="button"
                role="tab"
                aria-selected={activeTab === tab.id}
                className="cx-inspector-tab"
                data-active={activeTab === tab.id ? "" : undefined}
                onClick={() => onTab?.(tab.id)}
              >
                {tab.label}
              </button>
            ))}
          </div>
        )}
        <div className="cx-inspector-body">{children}</div>
      </div>
    </section>
  );
}
