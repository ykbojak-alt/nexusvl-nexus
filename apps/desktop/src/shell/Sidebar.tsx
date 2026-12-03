

import {
  AiBrain01Icon,
  Album02Icon,
  Download04Icon,
  Edit02Icon,
  FileVideoIcon,
  Folder01Icon,
  Image01Icon,
  MagicWand01Icon,
  MusicNote01Icon,
  PlayListIcon,
  PuzzleIcon,
  RecordIcon,
  Search01Icon,
  Settings02Icon,
  SidebarLeftIcon,
  SparklesIcon,
} from "@hugeicons/core-free-icons";
import { useMemo } from "react";
import { IconButton } from "@/components/ui/icon-button";
import { joinList, t, tAny } from "@/i18n";
import { invoke, native, platform, windowCtl } from "@/lib/bridge";
import { notify } from "@/lib/notify";
import { shortcut } from "@/lib/os";
import { go, useRoute, type Page } from "@/lib/route";
import { isActive, useApp } from "@/lib/store";
import type { ScreenRecording } from "@/lib/types";
import { NexusVLLogo, Icon, MiniRing, type HugeIcon } from "@/parts";
import { Checklist } from "@/dialogs/Onboarding";
import { downloadSniffed, openDialog } from "./actions";
import { UpdateRow } from "./AppUpdate";

const SNIFF_ICON: Record<string, HugeIcon> = { list: PlayListIcon, film: FileVideoIcon, music: MusicNote01Icon, image: Image01Icon };

const SIDE_FOUND = 3;

const SIDE_CATS = 8;




export function WindowDots() {
  if (platform !== "mac") return null;
  if (native) return <span className="cp-lights-space" aria-hidden />;
  return (
    <span className="cp-traffic" aria-label={t("Window")}>
      <button className="dot" aria-label={t("Close")} onClick={() => windowCtl("close")} />
      <button className="dot" aria-label={t("Minimize")} onClick={() => windowCtl("min")} />
      <button className="dot" aria-label={t("Maximize§legacy-f23da2b2")} onClick={() => windowCtl("max")} />
    </span>
  );
}

export function Sidebar({ onToggle }: { onToggle: () => void }) {
  const { page } = useRoute();
  const jobs = useApp((s) => s.jobs);
  const sniffed = useApp((s) => s.sniffed);


  const found = sniffed.filter((s) => s.i !== "image").slice(0, SIDE_FOUND);
  const presets = useApp((s) => s.presets);
  const libraryCount = useApp((s) => s.libraryCount);
  const settings = useApp((s) => s.settings);
  const clients = useApp((s) => s.mcpClients);
  const cats = useApp((s) => s.categories);
  const uncategorized = useApp((s) => s.uncategorized);
  const libCat = useApp((s) => s.libCat);


  const { active, open } = useMemo(() => {
    const all = Object.values(jobs);
    return {
      active: all.filter(isActive).sort((a, b) => a.pri - b.pri),
      open: all.filter((j) => j.state !== "done").length,
    };
  }, [jobs]);

  const nav: [Page, HugeIcon, string, number | ""][] = [
    ["downloads", Download04Icon, t("Downloads§legacy-46f8270c"), open || ""],
    ["library", Album02Icon, t("Library"), libraryCount || ""],
    ["agent", AiBrain01Icon, t("AI assistant"), ""],
    ["extension", PuzzleIcon, t("Browser extension"), ""],
    ["generate", MagicWand01Icon, t("Generate video"), ""],
  ];
  // Experimental screen recording (Capptivo sidecar): hidden unless recorderEnabled is on
  if (settings?.recorderEnabled) nav.push(["record", RecordIcon, t("Record"), ""]);

  // "Editor" rail entry: opens the editor for the most recent recording that
  // has a project manifest (flat recordings have no project to edit).
  const openEditor = async () => {
    try {
      const items = await invoke<ScreenRecording[]>("recorder_list");
      const proj = items.find((r) => r.projectId);
      if (proj?.projectId) go("editor", { projectId: proj.projectId });
      else notify(t("No recording projects yet"), t("Record a video first, then open it in the editor"));
    } catch {
      notify(t("Couldn't open editor"));
    }
  };


  const mcpOn = settings?.mcpOn ?? true;
  const live = clients ? clients.filter((c) => c.connected) : null;


  const mcpText = !mcpOn ? t("Off") : !live ? t("On") : live.length > 1 ? t("{n} connected", { n: live.length }) : live.length ? t("Connected§legacy-5be0323e") : t("Not connected§legacy-3d52574c");

  const mcpTip = !mcpOn ? t("AI assistants can't use NexusVL right now") : !live ? "" : live.length ? t("Connected: {names}§legacy-fc9d739e", { names: joinList(live.map((c) => tAny(c.name))) }) : t("No AI assistant is connected right now");

  return (
    <aside className="cp-side" aria-label={t("Sidebar")}>
      {                                                                                   }
      {platform === "mac" && (
        <div className="cp-side-top" data-tauri-drag-region>
          <WindowDots />
          <span className="end">
            <IconButton icon={SidebarLeftIcon} label={t("Hide sidebar")} size="sm" onClick={onToggle} />
          </span>
        </div>
      )}

      <div className="cp-side-scroll">
        <div className="cp-brand">
          <button className="cp-brand-home" onClick={() => go("downloads")} aria-label={t("NexusVL, back to Downloads")}>
            <NexusVLLogo size={22} />
            NexusVL
          </button>
          <span className="end">
            <IconButton icon={Search01Icon} label={t("Search Library {key}", { key: shortcut("K") })} size="sm" onClick={() => go("library", { search: true })} />
          </span>
        </div>

        <nav className="cp-nav" aria-label={t("Pages§legacy-452c7b10")}>
          {nav.map(([id, icon, label, count]) => (
            <button
              key={id}
              className="cp-nav-item"

              aria-current={page === id && !(id === "library" && libCat) ? "page" : undefined}
              onClick={() => (id === "library" ? go("library", { cat: "" }) : go(id))}
            >
              <Icon icon={icon} size={16} />
              {label}
              {count !== "" && <span className="count">{count}</span>}
            </button>
          ))}
          {settings?.recorderEnabled && (
            <button
              className="cp-nav-item"
              aria-current={page === "editor" ? "page" : undefined}
              onClick={() => void openEditor()}
            >
              <Icon icon={Edit02Icon} size={16} />
              {t("Editor")}
            </button>
          )}
        </nav>

        {active.length > 0 && (
          <>
            <div className="cp-side-label">{t("In progress")}</div>
            {active.slice(0, 4).map((j) => (
              <button key={j.id} className="cp-side-row" onClick={() => go("downloads", { t: j.id })}>
                <span className="glyph">
                  {                                            }
                  <MiniRing p={j.size ? j.got / j.size : 0} busy={j.state === "run" && (j.phase === "probe" || (j.phase === "dl" && !j.size))} />
                </span>
                <span className="t">{j.phase === "probe" && j.state === "run" ? t("Loading…") : j.title}</span>
                {j.state !== "run" && <span className="trail">{j.choose ? t("Choose items") : j.state === "pause" ? t("Paused") : j.boost ? t("Starting") : t("Queued§legacy-117c113c")}</span>}
              </button>
            ))}
          </>
        )}

        <div className="cp-side-label">
          {t("Found in browser")}
          <button className="cp-side-link" onClick={() => go("extension")}>
            {sniffed.length > found.length ? t("All {n}", { n: sniffed.length }) : t("See extension")}
          </button>
        </div>
        {found.length ? (
          found.map((s) => (
            <button key={s.url} className="cp-side-row" title={t("Click to download · {meta}", { meta: s.m })} onClick={() => downloadSniffed(s.url)}>
              <span className="glyph">
                <Icon icon={SNIFF_ICON[s.i] ?? FileVideoIcon} size={15} />
              </span>
              <span className="t">{s.t}</span>
              <span className="cp-dot-new" aria-label={t("New§legacy-cdd3d9aa")} />
            </button>
          ))
        ) : (
          <div className="cp-side-empty">{t("When you watch videos in your browser, what you can download shows up here")}</div>
        )}

        {                                               }
        {cats.length > 0 && (
          <>
            <div className="cp-side-label">
              {t("Categories")}
              <button className="cp-side-link" onClick={() => go("library", { org: "manage" })}>
                {t("Manage")}
              </button>
            </div>
            {cats.slice(0, SIDE_CATS).map((c) => (
              <button
                key={c.id}
                className="cp-side-row"
                aria-current={page === "library" && libCat === String(c.id) ? "page" : undefined}
                title={c.desc || undefined}
                onClick={() => go("library", { cat: c.id })}
              >
                <span className="glyph">
                  <Icon icon={Folder01Icon} size={15} />
                </span>
                <span className="t">{c.name}</span>
                <span className="trail num">{c.count}</span>
              </button>
            ))}
            {uncategorized > 0 && (
              <button className="cp-side-row" aria-current={page === "library" && libCat === "none" ? "page" : undefined} onClick={() => go("library", { cat: "none" })}>
                <span className="glyph" />
                <span className="t dim">{t("Uncategorized")}</span>
                <span className="trail num">{uncategorized}</span>
              </button>
            )}
          </>
        )}

        {presets.length > 0 && (
          <>
            <div className="cp-side-label">
              {t("Presets")}
              <button className="cp-side-link" onClick={() => go("agent", { tab: "presets" })}>
                {t("Manage")}
              </button>
            </div>
            {presets.map((p) => (
              <button key={p.name} className="cp-side-row" onClick={() => go("agent", { tab: "presets" })}>
                <span className="glyph">
                  <Icon icon={SparklesIcon} size={15} />
                </span>
                <span className="t">{p.name}</span>
                <span className="trail num">{p.steps.length}</span>
              </button>
            ))}
          </>
        )}
      </div>

      <Checklist />
      <UpdateRow />

      <div className="cp-side-foot">
        <button className="cp-side-row" title={mcpTip} onClick={() => go("agent")}>
          <span className="cp-live" data-off={!mcpOn || live?.length === 0 || undefined} />
          {                                                        }
          <span className="t">{t("AI")}</span>
          <span className="trail">{mcpText}</span>
        </button>
        <IconButton icon={Settings02Icon} label={t("Settings")} size="sm" onClick={() => openDialog("settings")} />
      </div>
    </aside>
  );
}
