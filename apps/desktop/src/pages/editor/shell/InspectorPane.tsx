import { t } from "@/i18n";
import type { ReactNode } from "react";

/**
 * Concat inspector pane chrome (W-073 P1, spec 01/03): header with the
 * selected clip/track name, scrollable body. The full tab/section system
 * and ClipField protocol land in P3 — for now the body is the existing
 * TrackInspector + secondary panels.
 */
export function InspectorPane({
  title,
  subtitle,
  children,
}: {
  title: string;
  subtitle?: string;
  children: ReactNode;
}) {
  return (
    <section className="cx-pane cx-inspector" aria-label={t("Inspector")}>
      <div className="cx-inspector-head">
        <span className="cx-inspector-title">{title}</span>
        {subtitle && <span className="cx-inspector-sub">{subtitle}</span>}
      </div>
      <div className="cx-inspector-body">{children}</div>
    </section>
  );
}
