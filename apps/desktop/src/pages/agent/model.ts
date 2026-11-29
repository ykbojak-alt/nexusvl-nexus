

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
import { decimal, joinList, lang, N_, sourceName, t, tAny, type Key } from "@/i18n";
import { siteLabel } from "@/lib/detect";
import { isMac } from "@/lib/os";
import { dur, whenLabel } from "@/lib/format";
import type { CallRecord } from "@/lib/types";
import type { HugeIcon } from "@/parts";




export type Client = {
  name: string;
  version?: string;

  lastSeen?: number;
  lastCall?: number | null;

  lastTool?: string | null;
  calls?: number;
  connected: boolean;
};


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


export type StepResult = { index: number; step: string; status: "run" | "ok" | "skip" | "err"; detail: string; output?: string };


export type AssetLite = { id: number; title: string; type: string; fmt?: string; dur?: string; when?: string; exists: boolean };


export type CallError = { error?: string; message?: string; code?: string; raw?: string; action?: string; next?: string; startsAt?: number };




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

const SEP = /[/\\]/;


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






export const clientName = (n: string) => {
  const name = sourceName(n);
  return name === "AI assistant" ? t("AI assistant") : name === "Command line" ? t("Command line") : name;
};


export function mcpLine(on: boolean, clients: Client[] | null): { text: string; live: boolean } {
  if (!on) return { text: t("Off. AI assistants can't use NexusVL right now"), live: false };
  if (!clients) return { text: t("On · This computer only"), live: true };
  const live = clients.filter((c) => c.connected);
  if (live.length) return { text: t("Connected · {names}", { names: joinList(live.map((c) => clientName(c.name))) }), live: true };
  const past = clients.find((c) => c.lastCall);
  if (past) return { text: t("On · No AI assistant connected · {name} used it {when}", { name: clientName(past.name), when: whenLabel(past.lastCall) }), live: false };
  return { text: t("On · No AI assistant has connected yet"), live: false };
}


export function clientNote(c: Client, label: (tool: string) => string): string {
  const parts: string[] = [];
  if (c.version) parts.push(t("Version {version}", { version: c.version }));
  if (c.lastCall) parts.push(c.lastTool ? t("Used “{tool}” {when}", { when: whenLabel(c.lastCall), tool: label(c.lastTool) }) : t("Used {when}", { when: whenLabel(c.lastCall) }));
  else if (c.lastSeen) parts.push(t("Connected {when}, not used yet", { when: whenLabel(c.lastSeen) }));
  if (c.calls) parts.push(t("{n} calls in total", { n: c.calls }));
  return parts.join(" · ");
}



export type Target = "claude" | "cursor" | "code" | "skill";
export const TARGET_NAME: Record<Target, string> = { claude: "Claude Desktop", cursor: "Cursor", code: "Claude Code", skill: N_("Other AI assistants") };

export const targetName = (x: Target): string => tAny(TARGET_NAME[x]);


export const tidyJson = (s: string) => s.replace(/\[\n\s+((?:"[^"\n]*",\n\s+)*"[^"\n]*")\n\s+\]/g, (_m, inner: string) => "[" + inner.split(/,\n\s+/).join(", ") + "]");


export const configJson = (cmd: string) => tidyJson(JSON.stringify({ mcpServers: { nexusvl: { command: cmd, args: ["mcp", "--stdio"] } } }, null, 2));


export const shq = (s: string) => (/^[\w@%+=:,./-]+$/.test(s) ? s : `'${s.replace(/'/g, `'\\''`)}'`);

export const claudeCodeLine = (cmd: string) => `claude mcp add nexusvl -- ${shq(cmd)} mcp --stdio`;

/* ---------------- Tools ---------------- */

/** Normalize the legacy dotted alias to library_add_tag. */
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

/** Keep tool labels in the UI catalog; the backend sends the English source labels. */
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
/** Translate known labels and show unknown labels as received. */
export const toolLabel = (label: string) => tAny(label);

/* ---------------- Call history ---------------- */

/** Transcript source labels used in call results. */
const SRC: Record<string, Key> = { platform: N_("site subtitles"), "faster-whisper": N_("on-device speech recognition") };

/** Render user-facing arguments; omit booleans, objects, and empty values. */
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

/** Show the backend message, with a fallback for older records that only have an error code. */
export function errLine(c: CallRecord): string {
  const e = callError(c);
  if (e.message) return e.message;
  if (e.error === "ACCESS_OFF") return t("AI assistant access was off in NexusVL at the time");
  return t("Couldn't do that");
}

/** Suggest a user-facing next step for common failures. */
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

/** Return the sign-in or verification action and its URL when one is available. */
export function loginAct(c: CallRecord): { kind: "login" | "verify"; label: string; url: string } | null {
  const e = callError(c);
  const kind = e.code === "need_login" || e.action === "login" ? "login" : e.code === "need_verify" || e.action === "verify" ? "verify" : null;
  if (!kind) return null;
  const url = c.args && typeof c.args === "object" ? (c.args as { url?: unknown }).url : null;
  if (typeof url !== "string" || !/^https?:\/\//i.test(url)) return null;
  const site = siteLabel(null, url);
  // Stored site names are normalized for display; templates handle spacing.
  if (kind === "login") return { kind, label: t("Sign in to {site}", { site: tAny(site) }), url };
  // YouTube bot checks require signing in; open the sign-in page.
  if (site === "YouTube") return { kind: "login", label: t("Sign in to {site}", { site }), url };
  return { kind, label: t("Verify"), url };
}

/** Return the raw failure text for copying. */
export function errRaw(c: CallRecord): string {
  const e = callError(c);
  return e.raw?.trim() || "";
}

/** Summarize successful or in-progress results in one or two lines. */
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

/** Get the asset and file produced by a successful call. */
export function callOutputs(c: CallRecord): { asset: number | null; file: string | null } {
  if (c.st !== "ok" || !c.res || typeof c.res !== "object") return { asset: null, file: null };
  const r = c.res as Record<string, unknown>;
  const a = r.asset_id ?? r.burned_asset_id;
  const f = r.bundle_dir ?? r.path ?? r.output;
  return { asset: typeof a === "number" ? a : null, file: typeof f === "string" ? f : null };
}

/** Format elapsed call time. */
export function msText(ms?: number | null): string {
  if (ms == null) return "";
  if (ms < 1000) return `${Math.max(0, Math.round(ms))} ms`;
  if (ms < 60_000) return `${decimal(ms / 1000, ms < 10_000 ? 1 : 0)} s`;
  return dur(ms / 1000);
}

/** Show today as a time and other dates with the active locale. */
export function callTime(at: number): string {
  const d = new Date(at);
  const hms = d.toTimeString().slice(0, 8);
  if (d.toDateString() === new Date().toDateString()) return hms;
  return new Intl.DateTimeFormat(lang(), { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit", hourCycle: "h23" }).format(d);
}

export const joinSentences = (xs: string[]) => xs.join(" ");

const LEGACY_STEPS = [
  "\u4e0b\u8f7d\u6700\u9ad8\u753b\u8d28",
  "\u4e0b\u8f7d 1080p",
  "\u53ea\u4e0b\u8f7d\u58f0\u97f3\uff08MP3\uff09",
  "\u53bb\u9664\u6c34\u5370",
  "\u8f6c\u4e3a MP4",
  "\u8f6c\u4e3a ProRes 422",
  "\u8f6c\u4e3a WebM",
  "\u4e0b\u8f7d\u7f51\u7ad9\u5b57\u5e55",
  "\u8bed\u97f3\u8f6c\u6587\u5b57",
  "\u53ea\u7559\u524d 30 \u79d2",
  "\u53bb\u6389\u58f0\u97f3",
  "\u79fb\u52a8\u5230\u6307\u5b9a\u6587\u4ef6\u5939",
  "\u5bfc\u51fa\u6587\u5b57\u7a3f",
  "\u4fdd\u5b58\u5230\u300c\u6587\u7a3f\u300d\u6587\u4ef6\u5939",
  "\u79fb\u52a8\u5230 Final Cut \u7d20\u6750\u6587\u4ef6\u5939",
];
const ENGLISH_STEPS: Key[] = [
  N_("Download best quality"), N_("Download 1080p"), N_("Download audio only (MP3)"), N_("Remove watermark"),
  N_("Convert to MP4§legacy-e7413a28"), N_("Convert to ProRes 422"), N_("Convert to WebM"), N_("Download site subtitles"),
  N_("Speech to text"), N_("Keep the first 30 seconds"), N_("Remove audio"), N_("Move to a chosen folder"),
  N_("Export transcript"), N_("Save to the Documents folder"), N_("Move to the Final Cut Media folder"),
];
const LEGACY_TO_ENGLISH = Object.fromEntries(LEGACY_STEPS.map((step, index) => [step, ENGLISH_STEPS[index]]));
const WHOLE_STEPS = new Set<string>([...LEGACY_STEPS, ...ENGLISH_STEPS]);
const DOCS_FOLDER = "\u300c\u6587\u7a3f\u300d\u6587\u4ef6\u5939";
const FINAL_CUT_FOLDER = "Final Cut \u7d20\u6750\u6587\u4ef6\u5939";
const CHOSEN_FOLDER = "\u6307\u5b9a\u6587\u4ef6\u5939";
const DIR_LABELS: Record<string, Key> = {
  [DOCS_FOLDER]: N_("the Documents folder"),
  [FINAL_CUT_FOLDER]: N_("the Final Cut Media folder"),
  [CHOSEN_FOLDER]: N_("a chosen folder"),
};

export const STEP_OPTS = LEGACY_STEPS.slice(0, 12);

export function normalizePresetStep(step: string): string {
  const value = step.trim();
  const exact = LEGACY_TO_ENGLISH[value];
  if (exact) return exact;
  const downloadPrefix = "\u4e0b\u8f7d ";
  if (value.startsWith(downloadPrefix)) return `Download ${value.slice(downloadPrefix.length)}`;
  for (const prefix of ["\u8f6c\u4e3a ", "\u8f6c\u6210 "]) {
    if (value.startsWith(prefix)) return `Convert to ${value.slice(prefix.length)}`;
  }
  const keep = value.match(/^\u53ea\u7559\u524d\s*(\d+(?:\.\d+)?)\s*(\u79d2|\u5206\u949f?)$/);
  if (keep) return `Keep the first ${keep[1]} ${keep[2] === "\u79d2" ? "seconds" : "minutes"}`;
  const move = value.match(/^(\u79fb\u52a8\u5230|\u4fdd\u5b58\u5230)\s*(.+)$/);
  if (move) {
    const dir = DIR_LABELS[move[2]] ? t(DIR_LABELS[move[2]]) : move[2];
    return `${move[1] === "\u79fb\u52a8\u5230" ? "Move to" : "Save to"} ${dir}`;
  }
  return value;
}

export function stepLabel(step: string): string {
  const value = normalizePresetStep(step);
  if (WHOLE_STEPS.has(step.trim()) || WHOLE_STEPS.has(value)) return tAny(value);
  let match: RegExpMatchArray | null;
  if ((match = value.match(/^Download (.+)$/))) return t("Download {quality}", { quality: match[1].trim() });
  if ((match = value.match(/^Convert to (.+)$/))) return t("Convert to {format}", { format: match[1].trim() });
  if ((match = value.match(/^Keep the first\s*(\d+(?:\.\d+)?)\s*(seconds|minutes)$/))) {
    return t(match[2] === "seconds" ? "Keep the first {n} seconds" : "Keep the first {n} minutes", { n: Number(match[1]) });
  }
  if ((match = value.match(/^(Move to|Save to)\s*(.+)$/))) {
    return t(match[1] === "Move to" ? "Move to {dir}" : "Save to {dir}", { dir: match[2] });
  }
  return value;
}

export function stepIcon(step: string): HugeIcon {
  const value = normalizePresetStep(step);
  if (/^Download/.test(value) && !/subtitles/i.test(value)) return Download04Icon;
  if (/watermark/i.test(value)) return EraserIcon;
  if (/clip|first \d+/i.test(value)) return ScissorIcon;
  if (/convert|export/i.test(value)) return ArrowDataTransferHorizontalIcon;
  if (/transcrib|subtitle|transcript/i.test(value)) return SubtitleIcon;
  if (/audio/i.test(value)) return VolumeOffIcon;
  if (/move|save/i.test(value)) return Folder01Icon;
  return SparklesIcon;
}

export const pickDir = (step: string) => normalizePresetStep(step) === "Move to a chosen folder";
export const isDownload = (step: string) => /^(Download|Keep the first)/.test(normalizePresetStep(step));
export const isMove = (step: string) => /^(Move to|Save to)/.test(normalizePresetStep(step));
