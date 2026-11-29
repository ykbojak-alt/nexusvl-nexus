// AI 助手页的纯逻辑：后端返回的结构、路径缩短、连接状态的说法、调用记录的说明文字、预设步骤。
// 界面组件只管画，判断都在这里，方便和旧界面（ui/js/page-agent.js）逐条对照。
import {
  AiBrain01Icon,
  ArrowDataTransferHorizontalIcon,
  Download04Icon,
  Folder01Icon,
  Layers01Icon,
  PlayListIcon,
  EraserIcon,
  ScissorIcon,
  Search01Icon,
  SparklesIcon,
  SubtitleIcon,
  Tag01Icon,
  VolumeOffIcon,
} from "@hugeicons/core-free-icons";
import { decimal, joinList, lang, N_, t, tAny, type Key } from "@/i18n";
import { siteLabel } from "@/lib/detect";
import { isMac } from "@/lib/os";
import { dur, whenLabel } from "@/lib/format";
import type { CallRecord } from "@/lib/types";
import type { HugeIcon } from "@/parts";

/* ---------------- 后端返回的结构（serde 的 rename_all 已经对过） ---------------- */

/** mcp_status 里的一个 AI 助手（core mcp.rs ClientStatus，camelCase） */
export type Client = {
  name: string;
  version?: string;
  /** 最近一次有动静（心跳或调用），毫秒 */
  lastSeen?: number;
  lastCall?: number | null;
  /** 最近一次调用的工具，界面上的名字（nexusvl.download） */
  lastTool?: string | null;
  calls?: number;
  connected: boolean;
};

/** agent_info：用户目录、三个保存位置、两个客户端的配置文件、MCP 命令、Skill 全文 */
export type AgentInfo = {
  home?: string;
  dirs?: Partial<Record<"movies" | "music" | "pictures" | "shares", string>>;
  configs?: Partial<Record<"claude" | "cursor", string>>;
  mcpCommand?: string;
  skill?: string;
};

/** mcp_config_plan（core mcp.rs ConfigPlan） */
export type ConfigPlan = { path: string; exists: boolean; snippet: string; previous: unknown; unchanged: boolean; others: string[] };

/** mcp_config_write（core mcp.rs ConfigWritten） */
export type ConfigWritten = { path: string; backup: string | null; unchanged: boolean };

/** 试运行时一步的结果（presets.rs StepResult），从 preset_step 事件来 */
export type StepResult = { index: number; step: string; status: "run" | "ok" | "skip" | "err"; detail: string; output?: string };

/** library_query 里的一个素材（试运行选文件只用到这几个字段） */
export type AssetLite = { id: number; title: string; type: string; fmt?: string; dur?: string; when?: string; exists: boolean };

/** 调用失败时后端存的结果（agent.rs error_json）：第一阶段以后下载类的失败另带 code / raw / action / next */
export type CallError = { error?: string; message?: string; code?: string; raw?: string; action?: string; next?: string; startsAt?: number };

/* ---------------- 路径 ---------------- */

/** 三个保存位置所在的文件夹，名字照系统的叫法（docs/I18N.md 8.3）：macOS「影片」，Windows、Linux「视频」 */
const SAVE_DIRS: ["movies" | "music" | "pictures", Key][] = isMac
  ? [
      ["movies", N_("Movies§legacy-24a8980b")],
      ["music", N_("Music§legacy-680bf9e8")],
      ["pictures", N_("Pictures§legacy-9f604a89")],
    ]
  : [
      ["movies", N_("Videos§legacy-ccf712fe")],
      ["music", N_("Music§legacy-de807210")],
      ["pictures", N_("Pictures§legacy-b1e83a0a")],
    ];
/** 路径分隔符：Windows 是反斜杠 */
const SEP = /[/\\]/;

/** NexusVL 的三个保存位置说成「影片 › NexusVL › …」，用户目录下的写成 ~/…，其他原样 */
export function shortPath(p: unknown, info: AgentInfo | null): string {
  const s = String(p ?? "");
  if (!s) return "";
  for (const [k, label] of SAVE_DIRS) {
    const d = info?.dirs?.[k];
    if (d && (s === d || s.startsWith(d + "/") || s.startsWith(d + "\\"))) {
      const rest = s.slice(d.length + 1);
      return [t(label), d.split(SEP).pop(), ...(rest ? rest.split(SEP) : [])].join(" › ");
    }
  }
  const h = info?.home;
  if (h && (s === h || s.startsWith(h + "/") || s.startsWith(h + "\\"))) return "~" + s.slice(h.length);
  return s.replace(/^\/Users\/[^/]+/, "~").replace(/^\/home\/[^/]+/, "~").replace(/^[A-Za-z]:\\Users\\[^\\]+/, "~");
}

const looksPath = (v: unknown, info: AgentInfo | null) => typeof v === "string" && (/^(\/|~[/\\]|[A-Za-z]:\\)/.test(v) || (!!info?.home && v.startsWith(info.home)));

/* ---------------- 连接状态 ---------------- */
// 「3 分钟前用过」「今天 09:47 用过」：时间（lib/format 的 whenLabel）放进整句模板，数字结尾时的空格由自动空格补上

/** AI 助手的名字：客户端没报名字时后端存的是原文「AI 助手」（mcp.rs），按界面语言显示；别的名字原样 */
/** 调用记录里的来源：两个是 NexusVL 自己起的名字（存的是中文原文），按界面语言显示；别的是 AI 助手报的名字，原样 */
export const clientName = (n: string) => (n === "AI 助手" ? t("AI assistant") : n === "命令行" ? t("Command line") : n);

/** 顶栏那一句：开没开、谁连着、最近谁用过 */
export function mcpLine(on: boolean, clients: Client[] | null): { text: string; live: boolean } {
  if (!on) return { text: t("Off. AI assistants can't use NexusVL right now"), live: false };
  if (!clients) return { text: t("On · This computer only"), live: true };
  const live = clients.filter((c) => c.connected);
  if (live.length) return { text: t("Connected · {names}", { names: joinList(live.map((c) => clientName(c.name))) }), live: true };
  const past = clients.find((c) => c.lastCall);
  if (past) return { text: t("On · No AI assistant connected · {name} used it {when}", { name: clientName(past.name), when: whenLabel(past.lastCall) }), live: false };
  return { text: t("On · No AI assistant has connected yet"), live: false };
}

/** 一个 AI 助手那一行的第二句：版本、最近一次用了什么、一共调用了几次 */
export function clientNote(c: Client, label: (tool: string) => string): string {
  const parts: string[] = [];
  if (c.version) parts.push(t("Version {version}", { version: c.version }));
  if (c.lastCall) parts.push(c.lastTool ? t("Used “{tool}” {when}", { when: whenLabel(c.lastCall), tool: label(c.lastTool) }) : t("Used {when}", { when: whenLabel(c.lastCall) }));
  else if (c.lastSeen) parts.push(t("Connected {when}, not used yet", { when: whenLabel(c.lastSeen) }));
  if (c.calls) parts.push(t("{n} calls in total", { n: c.calls }));
  return parts.join(" · ");
}

/* ---------------- 连接你的 AI 助手 ---------------- */

export type Target = "claude" | "cursor" | "code" | "skill";
export const TARGET_NAME: Record<Target, string> = { claude: "Claude Desktop", cursor: "Cursor", code: "Claude Code", skill: N_("Other AI assistants") };
/** 显示用的名字：产品名原样，「其他 AI 助手」按界面语言 */
export const targetName = (x: Target): string => tAny(TARGET_NAME[x]);

/** 只装了几个短字符串的数组写成一行（"args": ["mcp", "--stdio"]），配置短一截、好读；内容不变 */
export const tidyJson = (s: string) => s.replace(/\[\n\s+((?:"[^"\n]*",\n\s+)*"[^"\n]*")\n\s+\]/g, (_m, inner: string) => "[" + inner.split(/,\n\s+/).join(", ") + "]");

/** 配置文件里要有的那一段（和 core mcp.rs server_entry 一样） */
export const configJson = (cmd: string) => tidyJson(JSON.stringify({ mcpServers: { nexusvl: { command: cmd, args: ["mcp", "--stdio"] } } }, null, 2));

/** 命令行里的一个参数：有空格或特殊字符就加单引号 */
export const shq = (s: string) => (/^[\w@%+=:,./-]+$/.test(s) ? s : `'${s.replace(/'/g, `'\\''`)}'`);

export const claudeCodeLine = (cmd: string) => `claude mcp add nexusvl -- ${shq(cmd)} mcp --stdio`;

/* ---------------- 工具 ---------------- */

/** nexusvl.library.add_tag / library_add_tag / 旧版的 nexusvl.library.add.tag 都归到 library_add_tag */
export const normTool = (n: string) => String(n).replace(/^nexusvl[._]/, "").replace(/\./g, "_");

const TOOL_ICON: Record<string, HugeIcon> = {
  download: Download04Icon,
  convert: ArrowDataTransferHorizontalIcon,
  subtitle: SubtitleIcon,
  trim: ScissorIcon,
  concat: Layers01Icon,
  library_query: Search01Icon,
  library_add_tag: Tag01Icon,
  preset_run: SparklesIcon,
  preset_list: PlayListIcon,
  share_video: AiBrain01Icon,
  agent_generate_video: AiBrain01Icon,
};
export const toolIcon = (n: string): HugeIcon => TOOL_ICON[normTool(n)] ?? SparklesIcon;

/** 启动快照 tools 里的 label 是后端写的中文原文（core agent.rs 的 label，后端不翻），这里标出来进词表（一字不差地抄） */
export const TOOL_LABELS = [
  N_("Download videos, music or images"),
  N_("Convert file formats"),
  N_("Download or generate subtitles"),
  N_("Trim video clips"),
  N_("Combine videos into one"),
  N_("Search the Library"),
  N_("Tag Library items"),
  N_("Use your presets"),
  N_("List your presets"),
  N_("Turn videos into transcripts and key frames"),
  N_("Generate a video locally (WanGP)"),
];
/** 工具在界面上的名字：有译文用译文，后端新加了还没进词表的原样显示 */
export const toolLabel = (label: string) => tAny(label);

/* ---------------- 调用记录 ---------------- */

/** 文字稿的来源（share.rs 的 transcript_source）：嵌在「文字稿来自…」里，和别处单独用的「网站字幕」分开 */
const SRC: Record<string, Key> = { platform: N_("site subtitles"), "faster-whisper": N_("on-device speech recognition") };

/** 参数里给人看的部分：素材 #12 · 1080p · 影片 › NexusVL › …；布尔值、对象和空值不显示 */
export function argText(args: unknown, info: AgentInfo | null): string {
  if (!args || typeof args !== "object") return "";
  return Object.entries(args as Record<string, unknown>)
    .filter(([k, v]) => k !== "wait" && v !== false && v !== true && v != null && v !== "" && (typeof v !== "object" || Array.isArray(v)))
    .map(([k, v]) => {
      if (k === "asset_id") return t("Item #{id}", { id: String(v) });
      if (Array.isArray(v)) return v.map((x) => (looksPath(x, info) ? shortPath(x, info) : String(x))).join(" ");
      return looksPath(v, info) ? shortPath(v, info) : String(v);
    })
    .join(" · ");
}

export const callError = (c: CallRecord): CallError => (c.st === "err" && c.res && typeof c.res === "object" ? (c.res as CallError) : {});

/** 失败的调用：一句话（后端的 message）。旧记录只有 error 代码时给个兜底 */
export function errLine(c: CallRecord): string {
  const e = callError(c);
  if (e.message) return e.message;
  if (e.error === "ACCESS_OFF") return t("AI assistant access was off in NexusVL at the time");
  return t("Couldn't do that");
}

/** 失败的调用补一句：给用户的下一步。后端的 next 是写给 AI 看的，这里只给几种常见的人话 */
export function errHint(c: CallRecord): string {
  const e = callError(c);
  switch (e.error) {
    case "ADVANCED_MODE_OFF":
      return t("These parameters need “Advanced mode” below to be on");
    case "TOOL_OFF":
      return t("This feature is turned off in “Features AI can use”");
    case "ACCESS_OFF":
      return t("Turn on “Let AI assistants use NexusVL” above, then ask the AI to try again");
    case "OUTPUT_NOT_WRITABLE":
      return t("Connect the external drive or choose another location, then ask the AI to try again");
    case "OUTPUT_EXISTS":
      return t("A file with the same name already exists, and normal mode doesn't overwrite it");
  }
  switch (e.code) {
    case "need_login":
      return t("Sign in to this site in NexusVL, then ask the AI to try again");
    case "need_verify":
      return t("Complete the verification on the page NexusVL opens, then ask the AI to try again");
    case "drm":
      return t("This video is copy-protected. No download tool can download it.");
    case "unsupported":
      return t("Open this page in your browser and use the NexusVL extension to find and download the video");
    case "rate_limited":
      return t("Wait a few minutes, then ask the AI to try again");
    case "network":
    case "blocked":
    case "geo":
      return t("Check your network or proxy, then ask the AI to try again");
  }
  return "";
}

/** 要登录、要验证的失败：按钮的说法和要打开的网址，和下载页任务行一样（「登录哔哩哔哩」「登录 YouTube」「去验证」，
 *  中文名前后不加空格）。网址取 AI 给的参数里的 url（下载、预设、发给 AI 才有），没有网址的不给按钮 */
export function loginAct(c: CallRecord): { kind: "login" | "verify"; label: string; url: string } | null {
  const e = callError(c);
  const kind = e.code === "need_login" || e.action === "login" ? "login" : e.code === "need_verify" || e.action === "verify" ? "verify" : null;
  if (!kind) return null;
  const url = c.args && typeof c.args === "object" ? (c.args as { url?: unknown }).url : null;
  if (typeof url !== "string" || !/^https?:\/\//i.test(url)) return null;
  const site = siteLabel(null, url);
  // 站点名可能是存下来的中文原文（「哔哩哔哩」），按界面语言显示；中文名前后的空格由模板的自动空格决定
  if (kind === "login") return { kind, label: t("Sign in to {site}", { site: tAny(site) }), url };
  // YouTube 的「确认不是机器人」要登录账号才能过，登录窗口打开的是登录页（src-tauri/src/login.rs）
  if (site === "YouTube") return { kind: "login", label: t("Sign in to {site}", { site }), url };
  return { kind, label: t("Verify"), url };
}

/** 失败的原文：复制给我们看的就是它 */
export function errRaw(c: CallRecord): string {
  const e = callError(c);
  return e.raw?.trim() || "";
}

/** 成功或者还在进行中的调用：结果说成一两句话（多行用 \n） */
export function resText(c: CallRecord, info: AgentInfo | null): string {
  if (c.st === "run") return t("Still in progress…");
  const r = (c.res ?? null) as Record<string, unknown> | null;
  if (!r || typeof r !== "object") return t("Completed");
  if (r.bundle_dir) {
    const n = Array.isArray(r.frames) ? r.frames.length : 0;
    const from = r.transcript_source ? SRC[String(r.transcript_source)] : undefined;
    const second = r.transcript_source
      ? t("{n} key frames · Transcript from {source}", { n, source: from ? t(from) : String(r.transcript_source) })
      : t("{n} key frames · No transcript", { n });
    return t("Saved to {path}§legacy-83960e57", { path: shortPath(r.bundle_dir, info) }) + "\n" + second;
  }
  if (r.job_id != null) return r.title ? t("Added to the download queue: {title}", { title: String(r.title) }) : t("Added to the download queue");
  const out = r.path ?? r.output;
  if (out) {
    const lines = [t("Saved to {path}§legacy-e1bd39cb", { path: shortPath(out, info) })];
    if (r.burned_path) lines.push(t("Video with burned-in subtitles: {path}", { path: shortPath(r.burned_path, info) }));
    if (Array.isArray(r.outputs) && r.outputs.length > 1) lines.push(t("{n} files made in total", { n: r.outputs.length }));
    return lines.join("\n");
  }
  if (r.count != null) {
    const items = Array.isArray(r.items) ? r.items.map((i) => (typeof i === "string" ? i : String((i as { title?: string }).title ?? ""))).filter(Boolean) : [];
    const n = typeof r.count === "number" ? r.count : String(r.count);
    return items.length ? t("Found {n}: {items}", { n, items: joinList(items) }) : t("Found {n} items", { n });
  }
  if (Array.isArray(r.presets))
    return r.presets.length ? t("{n} presets: {names}", { n: r.presets.length, names: joinList(r.presets.map((p) => (p as { name: string }).name)) }) : t("No presets are available to AI");
  if (Array.isArray(r.tags)) return t("Tags now: {tags}", { tags: joinList(r.tags.map(String)) });
  return t("Completed");
}

/** 成功的调用产出的素材和文件（展开后的「在素材库里看」「在访达中显示」） */
export function callOutputs(c: CallRecord): { asset: number | null; file: string | null } {
  if (c.st !== "ok" || !c.res || typeof c.res !== "object") return { asset: null, file: null };
  const r = c.res as Record<string, unknown>;
  const a = r.asset_id ?? r.burned_asset_id;
  const f = r.bundle_dir ?? r.path ?? r.output;
  return { asset: typeof a === "number" ? a : null, file: typeof f === "string" ? f : null };
}

/** 调用用了多久：820 ms / 1.2 s / 48 s；一分钟以上用 lib/format 的 dur（3 分 12 秒） */
export function msText(ms?: number | null): string {
  if (ms == null) return "";
  if (ms < 1000) return `${Math.max(0, Math.round(ms))} ms`;
  if (ms < 60_000) return `${decimal(ms / 1000, ms < 10_000 ? 1 : 0)} s`;
  return dur(ms / 1000);
}

/** 调用的时间：今天的写 14:03:21，别的天写 11月22日 22:15。中文照原来的写法，其他语言用 Intl（24 小时制） */
export function callTime(at: number): string {
  const d = new Date(at);
  const hms = d.toTimeString().slice(0, 8);
  if (d.toDateString() === new Date().toDateString()) return hms;
  if (lang() === "zh-CN") return `${d.getMonth() + 1}月${d.getDate()}日 ${hms.slice(0, 5)}`;
  return new Intl.DateTimeFormat(lang(), { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit", hourCycle: "h23" }).format(d);
}

/** 几句话连成一段：中文、日文句号后面不空格，其他语言空一格 */
export const joinSentences = (xs: string[]) => xs.join(lang() === "zh-CN" || lang() === "zh-TW" || lang() === "ja" ? "" : " ");

/* ---------------- 预设 ---------------- */
// 预设的步骤存的是中文原文（core presets.rs 按中文解析，旧版存下来的也要能读），存的值不能变；
// 界面上显示用 stepLabel 换成界面语言。下面的 stepIcon、pickDir、isDownload、isMove 照旧按原文判断。

/** 步骤编辑器里的选项（和 core presets.rs STEP_OPTIONS 一致）。值是存下来的原文，显示用 stepLabel */
export const STEP_OPTS: string[] = [
  N_("Download best quality"),
  N_("Download 1080p"),
  N_("Download audio only (MP3)"),
  N_("Remove watermark"),
  N_("Convert to MP4§legacy-e7413a28"),
  N_("Convert to ProRes 422"),
  N_("Convert to WebM"),
  N_("Download site subtitles"),
  N_("Speech to text"),
  N_("Keep the first 30 seconds"),
  N_("Remove audio"),
  N_("Move to a chosen folder"),
];

/** 默认预设里另外几步（core presets.rs defaults）：也是完整的步骤，按原文查 */
const MORE_STEPS: string[] = [N_("Export transcript"), N_("Save to the Documents folder"), N_("Move to the Final Cut Media folder")];
const WHOLE_STEPS = new Set([...STEP_OPTS, ...MORE_STEPS]);

/** 「移动到…」「保存到…」后面认得的文件夹；别的（用户自己写的文件夹名）原样 */
const STEP_DIRS: Record<string, Key> = {
  "「文稿」文件夹": N_("the Documents folder"),
  "Final Cut 素材文件夹": N_("the Final Cut Media folder"),
  指定文件夹: N_("a chosen folder"),
};

/** 一步在界面上怎么说。完整的步骤按原文查；带参数的（下载 720p、转为 MOV、只留前 2 分钟、移动到 Projects）按样子套模板，
 *  样子照 presets.rs 的 Step::parse；认不出的原样显示。中文就是存的原文，原样返回 */
export function stepLabel(s: string): string {
  if (lang() === "zh-CN") return s;
  const x = s.trim();
  if (WHOLE_STEPS.has(x)) return tAny(x);
  let m: RegExpMatchArray | null;
  if ((m = x.match(/^下载 (.+)$/))) return t("Download {quality}", { quality: m[1].trim() });
  if ((m = x.match(/^(?:转为|转成) (.+)$/))) return t("Convert to {format}", { format: m[1].trim() });
  if ((m = x.match(/^只留前\s*(\d+(?:\.\d+)?)\s*(秒|分钟?)$/))) {
    const n = Number(m[1]);
    return m[2] === "秒" ? t("Keep the first {n} seconds", { n }) : t("Keep the first {n} minutes", { n });
  }
  if ((m = x.match(/^(移动到|保存到)\s*(.+)$/))) {
    const dir = STEP_DIRS[m[2]] ? t(STEP_DIRS[m[2]]) : m[2];
    return m[1] === "移动到" ? t("Move to {dir}", { dir }) : t("Save to {dir}", { dir });
  }
  return s;
}

export function stepIcon(s: string): HugeIcon {
  if (/下载/.test(s) && !/字幕/.test(s)) return Download04Icon;
  if (/水印/.test(s)) return EraserIcon;
  if (/裁剪|只留/.test(s)) return ScissorIcon;
  if (/转为|转成|导出/.test(s)) return ArrowDataTransferHorizontalIcon;
  if (/识别|字幕|文字/.test(s)) return SubtitleIcon;
  if (/静音|声音/.test(s)) return VolumeOffIcon;
  if (/移动|保存/.test(s)) return Folder01Icon;
  return SparklesIcon;
}

/** 「移动到指定文件夹」：要用户自己选文件夹（存在预设的 dir 里） */
export const pickDir = (s: string) => s.trim() === "移动到指定文件夹";
export const isDownload = (s: string) => /^(下载|只下载声音|仅下载音频)/.test(s.trim());
export const isMove = (s: string) => /^(移动到|保存到)/.test(s.trim());
