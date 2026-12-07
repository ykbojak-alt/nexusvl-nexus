import { t } from "@/i18n";
import { useEffect, useRef, useState } from "react";
import { Icon } from "@/parts";
import { ArrowLeft02Icon, ArrowRight02Icon, KeyboardIcon } from "@hugeicons/core-free-icons";
import { Button } from "@/components/ui/button";

// W-073 P7a: Concat app menu (spec 01-layout §TitleBar, 07-keymap). Three
// text menus — File / Edit / View — with live shortcut hints, opening a
// dropdown under the bar. Items are supplied by the editor; the bar only
// owns open/close state.

export type MenuItem = {
  label: string;
  shortcut?: string;
  disabled?: boolean;
  /** Renders a separator row instead of an action. */
  sep?: boolean;
  onSelect?: () => void;
};
export type MenuDef = { id: string; label: string; items: MenuItem[] };

function AppMenu({ def }: { def: MenuDef }) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: PointerEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    window.addEventListener("pointerdown", onDown, true);
    window.addEventListener("keydown", onKey, true);
    return () => {
      window.removeEventListener("pointerdown", onDown, true);
      window.removeEventListener("keydown", onKey, true);
    };
  }, [open]);

  return (
    <div className="cx-appmenu" ref={ref}>
      <button
        type="button"
        className="cx-appmenu-btn"
        data-open={open ? "" : undefined}
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen((o) => !o)}
      >
        {def.label}
      </button>
      {open && (
        <div className="cx-appmenu-panel" role="menu">
          {def.items.map((it, i) =>
            it.sep ? (
              <div key={i} className="cx-appmenu-sep" role="separator" />
            ) : (
              <button
                key={i}
                type="button"
                role="menuitem"
                className="cx-appmenu-item"
                disabled={it.disabled}
                onClick={() => {
                  setOpen(false);
                  it.onSelect?.();
                }}
              >
                <span className="cx-appmenu-label">{it.label}</span>
                {it.shortcut && <span className="cx-appmenu-key">{it.shortcut}</span>}
              </button>
            ),
          )}
        </div>
      )}
    </div>
  );
}

/**
 * Concat-style 32px title bar (W-073 P1, spec 01-layout.md §Window).
 * Left: app menus + back + project name + save status. Center: chapter nav.
 * Right: shortcuts + export (accent). Window buttons stay OS-drawn.
 */
export function TitleBar({
  title,
  projectId,
  saving,
  dirty,
  markersCount,
  menus,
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
  menus?: MenuDef[];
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
        {menus?.map((m) => <AppMenu key={m.id} def={m} />)}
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
