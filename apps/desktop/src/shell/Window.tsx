
import { SidebarLeftIcon } from "@hugeicons/core-free-icons";
import { useEffect, useRef, useState, useSyncExternalStore, Component, type ReactNode } from "react";
import { Toaster } from "sonner";
import { Button } from "@/components/ui/button";
import { IconButton } from "@/components/ui/icon-button";
import { t } from "@/i18n";
import { addJob, onEvent, useApp } from "@/lib/store";
import { errText, invoke } from "@/lib/bridge";
import { bare } from "@/lib/format";
import { notify } from "@/lib/notify";
import { isMac, modKey } from "@/lib/os";
import { getPref, setPref } from "@/lib/prefs";
import { go, useRoute } from "@/lib/route";
import { Downloads } from "@/pages/Downloads";
import { Library } from "@/pages/Library";
import { Agent } from "@/pages/Agent";
import { Extension } from "@/pages/Extension";
import { Generate } from "@/pages/Generate";
import { Editor } from "@/pages/editor/Editor";
import { Player } from "@/pages/player/Player";
import { Record } from "@/pages/Record";
import { SettingsDialog } from "@/dialogs/Settings";
import { OnboardingHost } from "@/dialogs/Onboarding";
import { getDialog, openDialog, subscribeDialog } from "./actions";
import { AppUpdateHost } from "./AppUpdate";
import { Sidebar, WindowDots } from "./Sidebar";
import { TitleBar } from "./WindowControls";

const narrowQuery = matchMedia("(max-width: 760px)");

export function Window() {
  const { page } = useRoute();
  const offline = useApp((s) => s.offline);
  const recorderOn = useApp((s) => s.settings?.recorderEnabled ?? false);

  const dockBelow = useApp((s) => page === "downloads" && !s.offline && Object.keys(s.jobs).length > 0);
  const dialog = useSyncExternalStore(subscribeDialog, getDialog);
  const [sideOff, setSideOff] = useState(() => getPref("sideOff", false));
  const [narrow, setNarrow] = useState(narrowQuery.matches);
  const [sideOpen, setSideOpen] = useState(false);

  useEffect(() => {
    const f = () => setNarrow(narrowQuery.matches);
    narrowQuery.addEventListener("change", f);
    return () => narrowQuery.removeEventListener("change", f);
  }, []);

  const collapsed = narrow ? !sideOpen : sideOff;
  const toggle = () => {
    if (narrow) setSideOpen((v) => !v);
    else
      setSideOff((v) => {
        setPref("sideOff", !v);
        return !v;
      });
  };


  useEffect(() => setSideOpen(false), [page]);


  useEffect(() => {
    const f = (e: KeyboardEvent) => {
      if (modKey(e) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        go("library", { search: true });
      }
      if (e.key === "Escape") setSideOpen(false);
    };
    addEventListener("keydown", f);
    return () => removeEventListener("keydown", f);
  }, []);



  useEffect(() => {
    invoke("clip_check").catch(() => undefined);
  }, []);


  useEffect(
    () =>
      onEvent("clipboard", (ev) => {
        if (location.hash.startsWith("#/downloads") || location.hash === "" || location.hash === "#/") return;
        notify(
          t("You just copied a video link"),
          bare(ev.url).slice(0, 60),
          {
            label: t("Download"),
            run: () =>
              addJob({ url: ev.url })
                .then((j) => go("downloads", { t: j.id }))
                .catch((e) => notify(t("Couldn't start the download"), errText(e))),
          },
          { duration: 8000 },
        );
      }),
    [],
  );


  useEffect(
    () =>
      onEvent("finished", (ev) => {
        notify(t("Download complete"), t("{title} · Added to Library", { title: ev.title }), ev.asset_id != null ? { label: t("View§legacy-db8db053"), run: () => go("library", { asset: ev.asset_id! }) } : undefined);
      }),
    [],
  );




  return (
    <>
      <div className="cp cp-window" data-side={collapsed ? "off" : "on"} data-narrow={narrow || undefined}>
        {                                                             }
        {!isMac && <TitleBar collapsed={collapsed} onToggle={toggle} />}
        <Sidebar onToggle={toggle} />
        {                                                                     }
        {narrow && <div className="cp-side-scrim" data-open={sideOpen || undefined} onClick={() => setSideOpen(false)} />}
        {collapsed && isMac && (
          <div className="cp-side-float" data-tauri-drag-region>
            <WindowDots />
            <IconButton icon={SidebarLeftIcon} label={t("Show sidebar")} size="sm" onClick={toggle} />
          </div>
        )}
        <PageBoundary key={page}>
        {offline ? (
          <main className="cp-main solo">
            <div className="cp-offline">
              <b>{t("NexusVL's background service isn't responding")}</b>
              <span>{t("Try quitting NexusVL and opening it again. If that doesn't help, send us the line below.")}</span>
              <code>{offline}</code>
            </div>
          </main>
        ) : page === "library" ? (
          <Library />
        ) : page === "agent" ? (
          <Agent />
        ) : page === "extension" ? (
          <Extension />
        ) : page === "generate" ? (
          <Generate />
        ) : page === "record" && recorderOn ? (
          <Record />
        ) : page === "player" ? (
          <Player />
        ) : page === "editor" ? (
          <Editor />
        ) : (
          <Downloads />
        )}
        </PageBoundary>
      </div>
      <SettingsDialog open={dialog === "settings"} onClose={() => openDialog(null)} />
      <OnboardingHost open={dialog === "onboarding"} onClose={() => openDialog(null)} />
      <AppUpdateHost />
      <ToastLayer offset={dockBelow ? 132 : 24} />
    </>
  );
}





// Render-crash guard: without it a throw in any page unmounts the whole tree
// and the window goes blank gray. Shows the error + a reload instead.
class PageBoundary extends Component<{ children: ReactNode }, { error: string | null }> {
  state = { error: null as string | null };
  static getDerivedStateFromError(e: unknown) {
    return { error: errText(e) };
  }
  componentDidCatch(e: unknown) {
    console.error("[nexusvl] page render crash", e);
  }
  render() {
    if (this.state.error) {
      return (
        <main className="cp-main solo">
          <div className="cp-pane cp-rec-hero">
            <h2>{t("This page hit an error")}</h2>
            <p>{this.state.error}</p>
            <Button variant="secondary" onClick={() => location.reload()}>
              {t("Reload")}
            </Button>
          </div>
        </main>
      );
    }
    return this.props.children;
  }
}

function ToastLayer({ offset }: { offset: number }) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = ref.current;
    if (!el || typeof el.showPopover !== "function") return;
    const lift = () => {
      try {
        if (el.matches(":popover-open")) el.hidePopover();
        el.showPopover();
      } catch {

      }
    };
    lift();
    const mo = new MutationObserver((list) => {
      if (list.some((m) => m.target instanceof HTMLDialogElement && m.target.open)) lift();
    });
    mo.observe(document.body, { subtree: true, attributes: true, attributeFilter: ["open"] });
    return () => mo.disconnect();
  }, []);
  return (
    <div ref={ref} popover="manual" className="cp-toast-layer">
      <Toaster containerAriaLabel={t("Notifications")} position="bottom-center" offset={offset} visibleToasts={3} toastOptions={{ unstyled: true, classNames: { toast: "cp-toast", actionButton: "cp-toast-action" } }} />
    </div>
  );
}
