// 侧栏（蓝本：Perplexity Computer Mac 版的侧栏）：logo、导航、进行中、浏览器里发现的、预设、AI 助手状态。
// 侧栏是最高频的操作：悬停和选中都即时，不做过渡（实测 m2 I 节也是一帧切换；配方 a）。
import {
  AiBrain01Icon,
  Album02Icon,
  Download04Icon,
  FileVideoIcon,
  Folder01Icon,
  Image01Icon,
  MusicNote01Icon,
  PlayListIcon,
  PuzzleIcon,
  Search01Icon,
  Settings02Icon,
  SidebarLeftIcon,
  SparklesIcon,
} from "@hugeicons/core-free-icons";
import { useMemo } from "react";
import { IconButton } from "@/components/ui/icon-button";
import { joinList, t, tAny } from "@/i18n";
import { native, platform, windowCtl } from "@/lib/bridge";
import { shortcut } from "@/lib/os";
import { go, useRoute, type Page } from "@/lib/route";
import { isActive, useApp } from "@/lib/store";
import { NexusVLLogo, Icon, MiniRing, type HugeIcon } from "@/parts";
import { Checklist } from "@/dialogs/Onboarding";
import { downloadSniffed, openDialog } from "./actions";
import { UpdateRow } from "./AppUpdate";

const SNIFF_ICON: Record<string, HugeIcon> = { list: PlayListIcon, film: FileVideoIcon, music: MusicNote01Icon, image: Image01Icon };
/** 侧栏「浏览器里发现的」最多放几条 */
const SIDE_FOUND = 3;
/** 侧栏「分类」最多放几个（其余在素材库的筛选里） */
const SIDE_CATS = 8;

/** macOS 的红绿灯：NexusVL 里用系统自己的（位置在 tauri.conf.json 里定），这里只留出位置；
 *  在浏览器里看演示数据时没有系统的，画三个圆点，截图才和真窗口一样。
 *  Windows、Linux 不用红绿灯：窗口按钮在右上角，跟着系统的样子（WindowControls.tsx） */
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
  // 「浏览器里发现的」侧栏只放最近 3 条视频和声音：开着很多网页时找到的东西很多（图片最多），全列出来太占地方；
  // 全部（含图片）在「浏览器插件」页，标题右边的链接写着一共几个
  const found = sniffed.filter((s) => s.i !== "image").slice(0, SIDE_FOUND);
  const presets = useApp((s) => s.presets);
  const libraryCount = useApp((s) => s.libraryCount);
  const settings = useApp((s) => s.settings);
  const clients = useApp((s) => s.mcpClients);
  const cats = useApp((s) => s.categories);
  const uncategorized = useApp((s) => s.uncategorized);
  const libCat = useApp((s) => s.libCat);

  // 「下载」后面的数和下载页「进行中」页签一致：还没下完的都算，包括要登录、要验证、失败了等你处理的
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
  ];

  // 「AI 助手」那一行的真实连接状态（mcp_status，30 秒看一次）
  const mcpOn = settings?.mcpOn ?? true;
  const live = clients ? clients.filter((c) => c.connected) : null;
  // 右边只写状态，不写 AI 助手的名字（名字可能很长，比如 local-agent-mode-nexusvl，挤在这里只剩半截）；
  // 名字在鼠标停上去的提示里，AI 助手页列着全部
  const mcpText = !mcpOn ? t("Off") : !live ? t("On") : live.length > 1 ? t("{n} connected", { n: live.length }) : live.length ? t("Connected§legacy-5be0323e") : t("Not connected§legacy-3d52574c");
  // 客户端没报名字时后端存的是「AI 助手」（原文），显示时翻译
  const mcpTip = !mcpOn ? t("AI assistants can't use NexusVL right now") : !live ? "" : live.length ? t("Connected: {names}§legacy-fc9d739e", { names: joinList(live.map((c) => tAny(c.name))) }) : t("No AI assistant is connected right now");

  return (
    <aside className="cp-side" aria-label={t("Sidebar")}>
      {/* macOS：红绿灯 + 收起侧栏；Windows、Linux 的这两样在窗口最上面的标题条里（WindowControls.tsx 的 TitleBar） */}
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
              // 素材库正按某个分类筛着时，选中的是下面「分类」里那一行
              aria-current={page === id && !(id === "library" && libCat) ? "page" : undefined}
              onClick={() => (id === "library" ? go("library", { cat: "" }) : go(id))}
            >
              <Icon icon={icon} size={16} />
              {label}
              {count !== "" && <span className="count">{count}</span>}
            </button>
          ))}
        </nav>

        {active.length > 0 && (
          <>
            <div className="cp-side-label">{t("In progress")}</div>
            {active.slice(0, 4).map((j) => (
              <button key={j.id} className="cp-side-row" onClick={() => go("downloads", { t: j.id })}>
                <span className="glyph">
                  {/* 只有真在干活、又不知道进度（读取中、不知道大小）时才呼吸；暂停和排队是静止的 */}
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

        {/* 素材库的分类：整理过才有。最多列 8 个，其余在素材库的筛选里；有未分类的列在最后 */}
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
          {/* 这一行很窄（名字 + 连接状态只有约 134px）：名字单独一条，别的语言可以译得比导航里的页面名短 */}
          <span className="t">{t("AI")}</span>
          <span className="trail">{mcpText}</span>
        </button>
        <IconButton icon={Settings02Icon} label={t("Settings")} size="sm" onClick={() => openDialog("settings")} />
      </div>
    </aside>
  );
}
