











import { SidebarLeftIcon } from "@hugeicons/core-free-icons";
import { useEffect, useState } from "react";
import { IconButton } from "@/components/ui/icon-button";
import { t } from "@/i18n";
import { native, platform, windowCtl } from "@/lib/bridge";


function useWindowState() {
  const [max, setMax] = useState(false);
  const [active, setActive] = useState(() => document.hasFocus());

  useEffect(() => {
    const on = () => setActive(true);
    const off = () => setActive(false);
    addEventListener("focus", on);
    addEventListener("blur", off);
    return () => {
      removeEventListener("focus", on);
      removeEventListener("blur", off);
    };
  }, []);

  useEffect(() => {
    if (!native) return;
    let dead = false;
    let unlisten: (() => void) | null = null;
    import("@tauri-apps/api/window").then(({ getCurrentWindow }) => {
      if (dead) return;
      const w = getCurrentWindow();
      const check = () => w.isMaximized().then((m) => !dead && setMax(m)).catch(() => undefined);
      check();

      w.onResized(check).then((u) => (dead ? u() : (unlisten = u)));
    });
    return () => {
      dead = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    const el = document.documentElement;
    el.toggleAttribute("data-win-max", max);
    el.toggleAttribute("data-win-inactive", !active);
  }, [max, active]);

  return { max, active, setMax };
}


export function TitleBar({ collapsed, onToggle }: { collapsed: boolean; onToggle: () => void }) {
  return (
    <div className="cp-titlebar" data-tauri-drag-region>
      <span className="cp-titlebar-lead">
        <IconButton icon={SidebarLeftIcon} label={collapsed ? t("Show sidebar") : t("Hide sidebar")} size="sm" onClick={onToggle} />
      </span>
      <span className="cp-titlebar-fill" data-tauri-drag-region />
      <WindowControls />
    </div>
  );
}

function WindowControls() {
  const { max, setMax } = useWindowState();
  const os = platform === "win" ? "win" : "linux";

  const toggleMax = () => {
    windowCtl("max");
    if (!native) setMax((m) => !m);
  };
  return (

    <span className="cp-wc" data-os={os} role="group" aria-label={t("Window")}>
      <button type="button" tabIndex={-1} className="cp-wc-btn" data-kind="min" aria-label={t("Minimize")} title={t("Minimize")} onClick={() => windowCtl("min")}>
        <Glyph os={os} kind="min" />
      </button>
      <button
        type="button"
        tabIndex={-1}
        className="cp-wc-btn"
        data-kind="max"
        aria-label={max ? t("Restore") : t("Maximize§legacy-26b6a0dd")}
        title={max ? t("Restore") : t("Maximize§legacy-26b6a0dd")}
        onClick={toggleMax}
      >
        <Glyph os={os} kind={max ? "restore" : "max"} />
      </button>
      <button type="button" tabIndex={-1} className="cp-wc-btn" data-kind="close" aria-label={t("Close")} title={t("Close")} onClick={() => windowCtl("close")}>
        <Glyph os={os} kind="close" />
      </button>
    </span>
  );
}



function Glyph({ os, kind }: { os: "win" | "linux"; kind: "min" | "max" | "restore" | "close" }) {
  if (os === "win")
    return (
      <svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" strokeWidth="1" aria-hidden focusable="false">
        {kind === "min" && <path d="M0 5.5h10" />}
        {kind === "max" && <rect x="0.5" y="0.5" width="9" height="9" rx="1.25" />}
        {kind === "restore" && (
          <>
            <rect x="0.5" y="2.5" width="7" height="7" rx="1" />
            <path d="M2.5 2.5v-.75A1.25 1.25 0 0 1 3.75.5h4.5A1.25 1.25 0 0 1 9.5 1.75v4.5A1.25 1.25 0 0 1 8.25 7.5H7.5" />
          </>
        )}
        {kind === "close" && <path d="M.5.5l9 9m0-9l-9 9" />}
      </svg>
    );
  return (
    <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round" aria-hidden focusable="false">
      {kind === "min" && <path d="M4.75 10.75h6.5" />}
      {kind === "max" && <rect x="4.75" y="4.75" width="6.5" height="6.5" rx="1" />}
      {kind === "restore" && (
        <>
          <rect x="4.25" y="6.25" width="5.5" height="5.5" rx="1" />
          <path d="M6.25 4.25h4.5a1 1 0 0 1 1 1v4.5" />
        </>
      )}
      {kind === "close" && <path d="M5 5l6 6m0-6l-6 6" />}
    </svg>
  );
}
