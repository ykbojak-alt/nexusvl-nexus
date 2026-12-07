import { t } from "@/i18n";
import { Icon } from "@/parts";
import { ArrowLeft02Icon, ArrowRight02Icon, KeyboardIcon } from "@hugeicons/core-free-icons";
import { Button } from "@/components/ui/button";

/**
 * Concat-style 32px title bar (W-073 P1, spec 01-layout.md §Window).
 * Left: back + project name + save status. Center: chapter nav.
 * Right: shortcuts + export (accent). Window buttons stay OS-drawn.
 */
export function TitleBar({
  title,
  projectId,
  saving,
  dirty,
  markersCount,
  onBack,
  onChapterPrev,
  onChapterNext,
  onShortcuts,
  onExport,
  exporting,
}: {
  title: string;
  projectId: string;
  saving: boolean;
  dirty: boolean;
  markersCount: number;
  onBack: () => void;
  onChapterPrev: () => void;
  onChapterNext: () => void;
  onShortcuts: () => void;
  onExport: () => void;
  exporting: boolean;
}) {
  return (
    <header className="cx-titlebar">
      <div className="cx-titlebar-left">
        <button type="button" className="cx-iconbtn" onClick={onBack} aria-label={t("Back")} title={t("Back")}>
          <Icon icon={ArrowLeft02Icon} size={15} />
        </button>
        <span className="cx-titlebar-name" title={projectId}>
          {title}
        </span>
        <span className={`cx-save-dot${saving ? " is-saving" : dirty ? " is-dirty" : ""}`} aria-hidden />
        <span className="cx-titlebar-status">
          {saving ? t("Saving…") : dirty ? t("Unsaved changes") : t("Saved")}
        </span>
      </div>
      <div className="cx-titlebar-center">
        <button
          type="button"
          className="cx-iconbtn"
          onClick={onChapterPrev}
          disabled={markersCount === 0}
          aria-label={t("Previous chapter")}
          title={t("Previous chapter")}
        >
          <Icon icon={ArrowLeft02Icon} size={15} />
        </button>
        <button
          type="button"
          className="cx-iconbtn"
          onClick={onChapterNext}
          disabled={markersCount === 0}
          aria-label={t("Next chapter")}
          title={t("Next chapter")}
        >
          <Icon icon={ArrowRight02Icon} size={15} />
        </button>
      </div>
      <div className="cx-titlebar-right">
        <button type="button" className="cx-iconbtn" onClick={onShortcuts} aria-label={t("Shortcuts")} title="?">
          <Icon icon={KeyboardIcon} size={15} />
        </button>
        <Button size="sm" onClick={onExport} loading={exporting} disabled={exporting}>
          {t("Export")}
        </Button>
      </div>
    </header>
  );
}
