// 上手引导的四页。版式都一样：标题、导语、三条要点、一行操作、注脚（照设计稿 6-onboarding-*.png，三条要点的文字也照设计稿）。
// 「一行操作」接住旧向导（第二轮原生 HTML 界面的 onboarding.js，已删除，git 历史里有）每一步能做的事，结果都看真实状态：
//   1 存进 Mac：复制链接时提醒（设置 clipboard）；外部工具缺了才在注脚换成提醒（deps_status）
//   2 浏览器：选浏览器（设置 browser）+ 安装插件（extension_install_help，等 extension_status 连上）
//   3 语音转文字：下载语音识别（lib/whisper.ts，进度和设置弹窗共用一份）
//   4 AI 助手：复制给 Claude 的设置、连接状态（mcp_status）；「你说了算」那条右边是总开关（设置 mcpOn）
import {
  AiBrain01Icon,
  AiTranscribeAudioIcon,
  Album02Icon,
  AlertCircleIcon,
  ArrowDown01Icon,
  BrowserIcon,
  CheckmarkCircle02Icon,
  ClipboardIcon,
  ClosedCaptionIcon,
  Copy01Icon,
  FolderLibraryIcon,
  LaptopIcon,
  Link01Icon,
  Mic01Icon,
  PuzzleIcon,
  Search01Icon,
  Shield01Icon,
  SquareLock02Icon,
  Tick02Icon,
  Video02Icon,
} from "@hugeicons/core-free-icons";
import { useEffect, useMemo, useState, type ReactNode } from "react";
import { Button } from "@/components/ui/button";
import { Select } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { joinList, N_, t, tAny, type Key } from "@/i18n";
import { copyText, errText, platform } from "@/lib/bridge";
import { etaText } from "@/lib/format";
import { notify } from "@/lib/notify";
import { setSettings, useApp } from "@/lib/store";
import type { DepStatus } from "@/lib/types";
import { installWhisper, modelInfo, useWhisper } from "@/lib/whisper";
import { Icon, IconSwap, ProgressBar, Swap, type HugeIcon } from "@/parts";
import { useConfigWriter } from "@/pages/agent/ConfigWrite";
import { seenBrowser } from "@/pages/extension/model";
import { ART, type Art } from "./scenes";
import { installExtension, useOb } from "./state";

/** title 是原文（模块顶层的表，用 N_ 标出），显示时 t(title) */
export type PageDef = { key: string; title: Key; art: Art; Body: (p: { id: string; title: string }) => ReactNode };

type Item = { icon: HugeIcon; name: string; d: string; end?: ReactNode };

/** 一页的版式 */
function Layout({ id, title, lead, items, action, note }: { id: string; title: string; lead: string; items: Item[]; action: ReactNode; note: ReactNode }) {
  return (
    <>
      <h2 id={id}>{title}</h2>
      <p className="lead">{lead}</p>
      <div className="cp-ob-list">
        {items.map((it) => (
          <div className="cp-ob-item" key={it.name} data-end={it.end ? "" : undefined}>
            <span className="tile">
              <Icon icon={it.icon} size={19} />
            </span>
            <div>
              <strong>{it.name}</strong>
              <span>{it.d}</span>
            </div>
            {it.end}
          </div>
        ))}
      </div>
      {action}
      {typeof note === "string" ? <p className="cp-ob-note">{note}</p> : note}
    </>
  );
}

/** 「一行操作」：浅灰凹面里的一行（参考录屏里「下载本地模型」那一行）。
 *  状态变了（没装 → 等它连上 → 已连上）说明和右边的按钮一起换：新的从上方 8px 带 4px 模糊进来，旧的往下淡出，弹簧 0.4s 不回弹（parts 的 Swap，配方 g3）。
 *  同一个状态里的数值（安装进度）原地更新，不重播动画 */
function Action({ icon, title, state, sub, tone, end }: { icon: HugeIcon; title: string; state: string; sub: ReactNode; tone?: "ok" | "warn"; end?: ReactNode }) {
  return (
    <div className="cp-ob-do">
      <span className="tile">
        <Icon icon={icon} size={18} />
      </span>
      <div className="txt">
        <b>{title}</b>
        <Swap k={state}>
          <div className="sub" data-tone={tone}>
            {tone && <Icon icon={tone === "ok" ? CheckmarkCircle02Icon : AlertCircleIcon} size={14} />}
            {/* 说明最多两行（后端给的出错原因可能很长，完整的放在悬停提示里），这一行的高度就不会变，卡片也不会跟着变高 */}
            {typeof sub === "string" ? (
              <span className="line" title={sub}>
                {sub}
              </span>
            ) : (
              <div className="rich">{sub}</div>
            )}
          </div>
        </Swap>
      </div>
      <Swap k={state} className="end">
        <div className="acts">{end}</div>
      </Swap>
    </div>
  );
}

/** 只有一个开关的「一行操作」：整行文字是开关的标签，点文字也能切换（和设置里的开关行一样） */
function SwitchAction({ icon, title, sub, id, checked, onChange }: { icon: HugeIcon; title: string; sub: string; id: string; checked: boolean; onChange: (on: boolean) => void }) {
  return (
    <div className="cp-ob-do">
      <span className="tile">
        <Icon icon={icon} size={18} />
      </span>
      <label className="txt" htmlFor={id}>
        <b>{title}</b>
        <span className="sub">{sub}</span>
      </label>
      <div className="end">
        <Switch id={id} checked={checked} onChange={(e) => onChange(e.target.checked)} />
      </div>
    </div>
  );
}

/* ---------------- 1 把网上的视频存进 Mac ---------------- */

const TOOL_NAME: Record<string, Key> = { ytdlp: N_("Site downloads (yt-dlp)"), ffmpeg: N_("Format conversion (ffmpeg)"), aria2: N_("Faster downloads (aria2)") };

/** 下载要用的外部工具里缺了哪几个（还没查到时当作都在，不闪警告） */
function missingTools(deps: DepStatus[] | null): string[] {
  if (!deps) return [];
  return Object.keys(TOOL_NAME).filter((k) => !deps.find((d) => d.key === k)?.ok);
}

function SaveBody({ id, title }: { id: string; title: string }) {
  const clip = useApp((s) => s.settings?.clipboard ?? true);
  const deps = useApp((s) => s.deps);
  const missing = missingTools(deps);
  return (
    <Layout
      id={id}
      title={title}
      lead={t("Paste a link, and NexusVL picks the quality, downloads it and saves a file that just works.")}
      items={[
        { icon: Link01Icon, name: t("Just paste"), d: t("YouTube, Bilibili, X and thousands of other sites") },
        { icon: SquareLock02Icon, name: t("Works with sign-in too"), d: t("Sign in once in NexusVL and it's used from then on") },
        { icon: Album02Icon, name: t("Organized for you"), d: t("Downloads go to your Library, searchable by what's said in the subtitles") },
      ]}
      action={
        <SwitchAction
          icon={ClipboardIcon}
          title={t("Ask to download when I copy a link")}
          sub={t("When you copy a video link and come back to NexusVL within 1 minute, it asks above the link field")}
          id="cp-ob-clip"
          checked={clip}
          onChange={(on) => setSettings({ clipboard: on })}
        />
      }
      note={
        missing.length ? (
          <p className="cp-ob-note" data-tone="warn">
            <Icon icon={AlertCircleIcon} size={14} />
            <span>{t("Some components are missing: {list}. Those features won't work for now. Reinstalling NexusVL usually fixes this.", { list: joinList(missing.map((k) => t(TOOL_NAME[k]))) })}</span>
          </p>
        ) : (
          t("Your downloads, sign-ins and Library stay on this computer.")
        )
      }
    />
  );
}

/* ---------------- 2 在浏览器里一键下载 ---------------- */

/** extension_install_help 认识的浏览器（main.rs）；别的值它会当成 Chrome */
const BROWSERS = [
  { value: "chrome", label: "Chrome" },
  { value: "edge", label: "Edge" },
  { value: "brave", label: "Brave" },
  { value: "arc", label: "Arc" },
];

function BrowserBody({ id, title }: { id: string; title: string }) {
  const browser = useApp((s) => s.settings?.browser) || "chrome";
  const ext = useOb((s) => s.ext);
  const wait = useOb((s) => s.extWait);
  const err = useOb((s) => s.extErr);
  const known = BROWSERS.find((b) => b.value === browser);
  const name = known?.label ?? "Chrome";
  const state = ext?.connected ? "on" : err ? "err" : wait ? "wait" : "off";
  const sub =
    state === "on"
      ? // 连上来的浏览器：宿主看父进程认出来的（16 家都认得，Arc、Aside 不会再说成 Chrome），名字和「浏览器插件」页同一张表
        [ext?.browser ? t("Connected to {browser}", { browser: seenBrowser(ext.browser) }) : t("Connected§legacy-55e00037"), ext?.version ? t("Extension {version}", { version: ext.version }) : ""].filter(Boolean).join(" · ")
      : state === "err"
        ? err
        : state === "wait"
          ? t("Turn on “Developer mode”, click “Load unpacked” and choose the extension folder")
          : t("Opens the Extensions page in {name}. Follow the steps there to install it", { name });
  return (
    <Layout
      id={id}
      title={title}
      lead={t("With the extension, a “Download” button appears next to videos on web pages.")}
      items={[
        { icon: Video02Icon, name: t("Download what you see"), d: t("Finds video, audio, images and M3U8") },
        { icon: ArrowDown01Icon, name: t("See sizes first"), d: t("Pick the quality before downloading, so no space is wasted") },
        { icon: BrowserIcon, name: t("Uses your browser sign-ins"), d: t("Sites you're signed in to in your browser just work") },
      ]}
      action={
        <Action
          icon={PuzzleIcon}
          title={t("Install the NexusVL extension")}
          state={state}
          tone={state === "on" ? "ok" : state === "err" ? "warn" : undefined}
          sub={sub}
          end={
            state === "on" ? null : state === "wait" ? (
              // 等它连上的时候浏览器已经选定了，下拉收起来，把地方让给安装步骤
              <Button size="sm" variant="secondary" className="cp-pill" loading>
                {t("Waiting…")}
              </Button>
            ) : (
              <>
                <Select
                  size="sm"
                  aria-label={t("Your browser")}
                  className="cp-ob-browser"
                  value={known ? browser : "chrome"}
                  onChange={(v) => setSettings({ browser: v })}
                  options={BROWSERS}
                />
                <Button size="sm" variant="secondary" className="cp-pill" onClick={() => installExtension(known ? browser : "chrome")}>
                  {t("Install§legacy-edc3f028")}
                </Button>
              </>
            )
          }
        />
      }
      note={t("The extension only sends a link to NexusVL when you click its button.")}
    />
  );
}

/* ---------------- 3 把视频里说的话转成文字 ---------------- */

function WhisperBody({ id, title }: { id: string; title: string }) {
  const { state, model, task } = useWhisper();
  const tasks = useApp((s) => s.tasks);
  const m = modelInfo(model);
  // 最近一次安装（task 事件 kind = setup）没成功：说明里写原因，按钮换成「重试」
  const last = useMemo(
    () =>
      Object.values(tasks)
        .filter((x) => x.kind === "setup")
        .sort((a, b) => b.id - a.id)[0],
    [tasks],
  );
  const failed = (state === "need_install" || state === "need_model") && last?.st === "err" ? last.err || t("The installation didn't finish") : "";
  const key = failed ? "err" : state;
  const pct = Math.round(task?.pct ?? 0);
  const sub =
    key === "err" ? (
      t("Couldn't install: {error}", { error: failed })
    ) : state === "checking" ? (
      t("Checking…§legacy-6b72c3d6")
    ) : state === "ready" ? (
      t("Ready · “{name}” model, runs on this computer", { name: m.label })
    ) : state === "installing" ? (
      // 两行：说明和剩余时间一行，进度条一行（和设置里的安装进度同一份数据）
      <>
        <span className="num">
          {task?.note || t("Preparing…")} · {etaText(task?.eta) || `${pct}%`}
        </span>
        <ProgressBar p={pct / 100} indeterminate={!task || pct <= 0} tick={900} label={t("Installing speech recognition")} />
      </>
    ) : state === "need_model" ? (
      t("Components installed. The “{name}” model still needs to be downloaded · {size}", { name: m.label, size: m.model })
    ) : (
      t("“{name}” model · {size} to download. You can also do this later in Settings", { name: m.label, size: m.full })
    );
  return (
    <Layout
      id={id}
      title={title}
      lead={t("Install speech recognition to create subtitles and transcripts for videos that have none.")}
      items={[
        { icon: LaptopIcon, name: t("Runs on this computer§legacy-7805952a"), d: t("Audio isn't uploaded, and it works offline") },
        { icon: Search01Icon, name: t("Search what's said"), d: t("Find videos in your Library by their dialogue") },
        { icon: ClosedCaptionIcon, name: t("Subtitles ready to use"), d: t("Export SRT, VTT or plain text, or burn them into the video") },
      ]}
      action={
        <Action
          icon={AiTranscribeAudioIcon}
          title={t("Speech recognition")}
          state={key}
          tone={key === "ready" ? "ok" : key === "err" ? "warn" : undefined}
          sub={sub}
          end={
            key === "err" || state === "need_install" || state === "need_model" ? (
              <Button size="sm" variant="secondary" className="cp-pill" onClick={installWhisper}>
                {key === "err" ? t("Retry") : t("Download")}
              </Button>
            ) : null
          }
        />
      }
      note={t("You can skip this for now and download it later under “Subtitles” in Settings.")}
    />
  );
}

/* ---------------- 4 让 AI 助手也能用 ---------------- */

/** 给 Claude 的设置：和旧界面、AI 助手页同一段（命令由桌面端算好：装在 PATH 上是 nexusvl，否则是安装包里的完整路径） */
function claudeConfig(cmd: unknown): string {
  const command = typeof cmd === "string" && cmd ? cmd : "nexusvl";
  return JSON.stringify({ mcpServers: { nexusvl: { command, args: ["mcp", "--stdio"] } } }, null, 2);
}

function AgentBody({ id, title }: { id: string; title: string }) {
  const mcpOn = useApp((s) => s.settings?.mcpOn ?? true);
  const clients = useApp((s) => s.mcpClients);
  const cmd = useApp((s) => s.mcpCommand);
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(false), 2000);
    return () => window.clearTimeout(timer);
  }, [copied]);
  // 一键连接：和「AI 助手」页同一个确认弹窗（先给看会改哪个文件、改成什么，确认了才写）；写好以后要重启 Claude 才连得上
  const [written, setWritten] = useState(false);
  const writer = useConfigWriter(null, () => setWritten(true));
  const live = (clients ?? []).filter((c) => c.connected);
  const state = !mcpOn ? "off" : live.length ? "on" : "idle";
  const sub =
    state === "off"
      ? t("Turned off. AI assistants can't use NexusVL right now")
      : state === "on"
        ? // 客户端没报名字时后端存的是「AI 助手」，显示时翻译
          t("Connected: {names}§legacy-32aa8ef9", { names: joinList(live.map((c) => tAny(c.name))) })
        : written
          ? t("Done. Restart Claude to use it. Connect Cursor and others on the “AI assistant” page")
          : t("Click “Connect” to set up Claude Desktop. Connect others on the “AI assistant” page");
  const copy = () =>
    copyText(claudeConfig(cmd))
      .then(() => setCopied(true))
      .catch((e) => notify(t("Couldn't copy"), errText(e)));
  return (
    <Layout
      id={id}
      title={title}
      lead={t("AI assistants like Claude and Cursor can have NexusVL download, find things in your Library and transcribe.")}
      items={[
        { icon: FolderLibraryIcon, name: t("Search your Library"), d: t("Find videos by title, tag or what's said in the subtitles") },
        { icon: Mic01Icon, name: t("Transcribe"), d: t("Turns speech into text on this computer for videos without subtitles") },
        {
          icon: Shield01Icon,
          name: t("You're in control"),
          d: t("Turn it off any time, or allow only some of it"),
          end: <Switch aria-label={t("Let AI assistants use NexusVL§legacy-9451e562")} checked={mcpOn} onChange={(e) => setSettings({ mcpOn: e.target.checked })} />,
        },
      ]}
      action={
        <Action
          icon={AiBrain01Icon}
          title={t("Connect Claude")}
          state={state}
          tone={state === "on" ? "ok" : undefined}
          sub={sub}
          end={
            <>
              <Button
                size="sm"
                variant="ghost"
                onClick={copy}
                icon={
                  <IconSwap k={copied ? "done" : "copy"}>
                    <Icon icon={copied ? Tick02Icon : Copy01Icon} size={14} />
                  </IconSwap>
                }
              >
                {copied ? t("Copied") : t("Copy")}
              </Button>
              {state !== "on" && (
                <Button size="sm" variant="secondary" className="cp-pill" loading={writer.busy} onClick={() => writer.start("claude")}>
                  {t("Connect")}
                </Button>
              )}
              {writer.dialog}
            </>
          }
        />
      }
      note={t("AI assistants can't see your sign-ins. When one has NexusVL download something, they're used just as when you download it yourself.")}
    />
  );
}

export const PAGES: PageDef[] = [
  { key: "save", title: platform === "mac" ? N_("Save videos from the web to your Mac") : N_("Save videos from the web to your computer"), art: ART.save, Body: SaveBody },
  { key: "browser", title: N_("Download from your browser in one click"), art: ART.browser, Body: BrowserBody },
  { key: "whisper", title: N_("Turn what's said in videos into text"), art: ART.whisper, Body: WhisperBody },
  { key: "agent", title: N_("Let AI assistants use it too"), art: ART.agent, Body: AgentBody },
];
