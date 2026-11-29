

//



//






import skillMd from "../../../../skills/nexusvl/SKILL.md?raw";
import { normalizePresetStep } from "@/pages/agent/model";
import type { CallRecord, Preset, TaskStatus } from "@/lib/types";
import type { MockCtx, MockHandler } from "./mock";
import { liveCancelled, liveEnd, liveStart } from "./mock-library";

const qs = new URLSearchParams(location.search);
const MODE = qs.get("mock") === "empty" ? "new" : qs.get("agent");
const T0 = Date.now();
const MIN = 60_000;
const HOME = "/Users/demo";
const CMD = "/Applications/NexusVL.app/Contents/MacOS/nexusvl";
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));


export const AGENT_TOOLS = [
  { name: "nexusvl.download", label: "Download videos, music or images" },
  { name: "nexusvl.convert", label: "Convert file formats" },
  { name: "nexusvl.subtitle", label: "Download or generate subtitles" },
  { name: "nexusvl.trim", label: "Trim video clips" },
  { name: "nexusvl.concat", label: "Combine videos into one" },
  { name: "nexusvl.library.query", label: "Search the Library" },
  { name: "nexusvl.library.add_tag", label: "Tag Library items" },
  { name: "nexusvl.preset.run", label: "Use your presets" },
  { name: "nexusvl.preset.list", label: "List your presets" },
  { name: "nexusvl.share.video", label: "Turn videos into transcripts and key frames" },
  { name: "nexusvl.agent.generate.video", label: "Local video generation (WanGP)" },
];


export const DEMO_PRESETS: Preset[] = [
  { name: "Douyin footage", steps: ["Download best quality", "Remove watermark", "Convert to ProRes 422", "Move to a chosen folder"], agent: true, dir: `${HOME}/Movies/Final Cut Media` },
  { name: "Podcast to text", steps: ["Download audio only (MP3)", "Speech to text", "Export transcript", "Save to the Documents folder"], agent: true },
  { name: "Xiaohongshu Vertical", steps: ["Download 1080p", "Crop to 9:16 vertical", "Remove audio", "Convert to MP4"], agent: false },
];

const MOV = `${HOME}/Movies/NexusVL`;


export function demoCalls(): CallRecord[] {
  if (MODE === "new") return [];
  const at = (m: number) => T0 - m * MIN;
  const list: CallRecord[] = [
    {
      id: 108,
      at: at(0.15),
      who: "Claude Desktop",
      tool: "nexusvl.share.video",
      args: { asset_id: 124 },
      st: "run",
      ms: null,
    },
    {
      id: 107,
      at: at(3),
      who: "Claude Desktop",
      tool: "nexusvl.download",
      args: { url: "https://www.youtube.com/watch?v=aqz-KE-bpKQ", quality: "1080p" },
      st: "ok",
      res: { job_id: 31, title: "Big Buck Bunny · 60fps 4K", state: "queue" },
      ms: 820,
    },
    {
      id: 106,
      at: at(4),
      who: "Claude Desktop",
      tool: "nexusvl.library.query",
      args: { q: "Sintel", type: "video" },
      st: "ok",
      res: { count: 2, items: [{ title: "Sintel · Full Short Film" }, { title: "Sintel trailer" }] },
      ms: 46,
    },
    {
      id: 105,
      at: at(7),
      who: "Claude Desktop",
      tool: "nexusvl.trim",
      args: { asset_id: 126, start: "0:30", end: "1:00", ffmpeg_args: ["-crf", "18"] },
      st: "err",
      res: { error: "ADVANCED_MODE_OFF", message: "These parameters need the user to turn on “Advanced mode” on the “AI assistant” page in NexusVL" },
      ms: 3,
    },
    {
      id: 104,
      at: at(38),
      who: "Claude Desktop",
      tool: "nexusvl.subtitle",
      args: { asset_id: 124, language: "zh" },
      st: "ok",
      res: { path: `${MOV}/Sintel · Full Short Film.zh.srt`, asset_id: 124, source: "faster-whisper" },
      ms: 48_200,
    },
    {
      id: 103,
      at: at(26 * 60),
      who: "Cursor",
      tool: "nexusvl.download",
      args: { url: "https://www.youtube.com/watch?v=Qn7mG1pR2xE" },
      st: "err",
      res: {
        error: "DOWNLOAD_FAILED",
        message: "Age-restricted. Sign in to YouTube to download",
        code: "need_login",
        raw: "ERROR: [youtube] Qn7mG1pR2xE: Sign in to confirm your age. This video may be inappropriate for some users. Use --cookies-from-browser or --cookies for the authentication.",
        action: "login",
        next: "Ask the user to sign in to this site in NexusVL (or sign in via browser and use the extension), then try again",
      },
      ms: 3100,
    },
    {
      id: 102,
      at: at(26 * 60 + 4),
      who: "Cursor",
      tool: "nexusvl.convert",
      args: { asset_id: 127, format: "MP4", height: 720 },
      st: "ok",
      res: { path: `${MOV}/Tears of Steel · 720p.mp4`, asset_id: 129 },
      ms: 12_800,
    },
    {
      id: 101,
      at: at(26 * 60 + 9),
      who: "Cursor",
      tool: "nexusvl.preset.list",
      args: {},
      st: "ok",
      res: { presets: [{ name: "Douyin footage" }, { name: "Podcast to text" }] },
      ms: 5,
    },
  ];
  if (qs.get("calls") === "login")
    list.splice(
      4,
      0,
      {
        id: 1052,
        at: at(9),
        who: "Claude Desktop",
        tool: "nexusvl.download",
        args: { url: "https://www.douyin.com/video/7391234567890123456" },
        st: "err",
        res: {
          error: "DOWNLOAD_FAILED",
          message: "Douyin requires verification first",
          code: "need_verify",
          raw: "ERROR: [Douyin] 7391234567890123456: Fresh cookies (not necessarily logged in) are needed",
          action: "verify",
          next: "Ask the user to complete verification in the page opened by NexusVL, then try again",
        },
        ms: 2400,
      },
      {
        id: 1051,
        at: at(12),
        who: "Claude Desktop",
        tool: "nexusvl.download",
        args: { url: "https://www.bilibili.com/video/BV1GJ411x7h7", resolution: "1080p" },
        st: "err",
        res: {
          error: "DOWNLOAD_FAILED",
          message: "Sign in to Bilibili to download this video in 1080P",
          code: "need_login",
          raw: "WARNING: [BiliBili] BV1GJ411x7h7: Login is required for 1080P",
          action: "login",
          next: "Ask the user to sign in to this site in NexusVL (or sign in via browser and use the extension), then try again",
        },
        ms: 1900,
      },
    );
  return list;
}

function clients() {
  if (MODE === "new") return [];
  const now = Date.now();
  const idle = MODE === "idle";
  const long = MODE === "long";
  return [
    ...(long
      ? [{ name: "local-agent-mode-nexusvl", version: "1.0.0", lastSeen: now - 5_000, lastCall: T0 - 1 * MIN, lastTool: "nexusvl.probe", calls: 4, connected: true }]
      : []),
    {
      name: "Claude Desktop",
      version: "0.14.2",
      lastSeen: idle ? T0 - 25 * 60 * MIN : now - 20_000,
      lastCall: idle ? T0 - 25 * 60 * MIN : T0 - 3 * MIN,
      lastTool: "nexusvl.download",
      calls: 37,
      connected: !idle,
    },
    {
      name: "Cursor",
      version: "1.9.4",
      lastSeen: T0 - 26 * 60 * MIN,
      lastCall: T0 - 26 * 60 * MIN,
      lastTool: "nexusvl.download",
      calls: 6,
      connected: false,
    },
  ];
}

/* ---------------- Preset step simulation ---------------- */

function knownStep(s: string): boolean {
  const value = normalizePresetStep(s);
  return /^(Download|Convert to|Remove watermark|Remove audio|Speech to text|Transcribe|Export|Keep the first|Move to|Save to)/i.test(value);
}

/** Simulate one preset step. */
function stepResult(p: Preset, i: number, title: string) {
  const s = p.steps[i];
  const value = normalizePresetStep(s);
  if (!knownStep(s)) return { status: "skip" as const, detail: `Unknown step: ${s}. Skipped.` };
  if (/^Download/.test(value)) return { status: "skip" as const, detail: "The demo does not download files; it uses the selected item." };
  if (value.startsWith("Convert to ")) {
    const f = value.slice("Convert to ".length).trim();
    return { status: "ok" as const, detail: "", output: `${MOV}/${title} · ${f}.${f.includes("ProRes") ? "mov" : f.toLowerCase()}` };
  }
  if (/^(Move to|Save to)/.test(value)) return { status: "ok" as const, detail: "Copied to the destination folder.", output: p.dir ?? `${HOME}/NexusVL` };
  if (/watermark/i.test(value)) return { status: "ok" as const, detail: "No watermark was found; the original was kept." };
  return { status: "ok" as const, detail: "" };
}



const LIVE: Omit<CallRecord, "id" | "at" | "st">[] = [
  { who: "Claude Desktop", tool: "nexusvl.library.query", args: { q: "Elephants Dream", type: "video" }, res: { count: 1, items: [{ title: "Elephants Dream · Clip 1" }] }, ms: 38 },
  { who: "Claude Desktop", tool: "nexusvl.library.add_tag", args: { asset_id: 125, tag: "Reference" }, res: { tags: ["Open Movie", "Reference"] }, ms: 12 },
  {
    who: "Claude Desktop",
    tool: "nexusvl.download",
    args: { url: "https://vimeo.com/1084537" },
    res: { error: "DOWNLOAD_FAILED", message: "Your network blocked the connection. Check your proxy settings", code: "blocked", raw: "ERROR: [vimeo] 1084537: Unable to download webpage: [SSL: CERTIFICATE_VERIFY_FAILED]", action: "retry", next: "Connection blocked by the user's network. Ask the user to check proxy settings and try again" },
    ms: 2400,
  },
  { who: "Claude Desktop", tool: "nexusvl.preset.run", args: { name: "Podcast to text", asset_id: 120 }, res: { path: `${HOME}/Documents/NexusVL/Podcast · Ep. 12.txt`, asset_id: 130 }, ms: 31_000 },
];

let live: number | null = null;
function startLive(ctx: MockCtx) {
  if (live != null || ctx.still || MODE === "new") return;
  let k = 0;
  let id = 200;
  live = window.setInterval(() => {
    const tpl = LIVE[k++ % LIVE.length];
    const call: CallRecord = { ...tpl, id: id++, at: Date.now(), st: "run", res: undefined, ms: null };
    ctx.state.calls = [call, ...ctx.state.calls].slice(0, 200);
    ctx.emit({ type: "agent_call", call });
    setTimeout(() => {
      const err = !!(tpl.res as { error?: string } | undefined)?.error;
      const done: CallRecord = { ...call, st: err ? "err" : "ok", res: tpl.res, ms: tpl.ms };
      ctx.state.calls = ctx.state.calls.map((c) => (c.id === call.id ? done : c));
      ctx.emit({ type: "agent_call", call: done });
    }, Math.min(2200, (tpl.ms ?? 500) + 400));
  }, 11_000);
}



let written = new Set<string>();
let nextTask = 700;

const CONFIGS = {
  claude: `${HOME}/Library/Application Support/Claude/claude_desktop_config.json`,
  cursor: `${HOME}/.cursor/mcp.json`,
};
const entry = { command: CMD, args: ["mcp", "--stdio"] };

export const agentHandlers: Record<string, MockHandler> = {
  agent_info: (_a, ctx) => {
    startLive(ctx);
    return {
      home: HOME,
      dirs: { movies: MOV, music: `${HOME}/Music/NexusVL`, pictures: `${HOME}/Pictures/NexusVL`, shares: `${HOME}/NexusVL/Shared` },
      configs: CONFIGS,
      mcpCommand: CMD,
      skill: skillMd,
    };
  },
  mcp_status: () => ({ now: Date.now(), clients: clients() }),
  mcp_config_plan: ({ client }) => {
    const path = CONFIGS[client as "claude" | "cursor"];
    if (!path) throw new Error(`Unsupported client: ${client}`);
    const exists = client === "claude";
    return {
      path,
      exists,
      snippet: JSON.stringify({ mcpServers: { nexusvl: entry } }, null, 2),
      previous: null,
      unchanged: written.has(client),
      others: exists ? ["filesystem", "github"] : [],
    };
  },
  mcp_config_write: async ({ client }) => {
    await sleep(500);
    const path = CONFIGS[client as "claude" | "cursor"];
    const unchanged = written.has(client);
    written = new Set([...written, client]);
    return { path, backup: client === "claude" && !unchanged ? path + ".bak" : null, unchanged };
  },
  pick_folder: async () => {
    await sleep(200);
    return `${HOME}/Movies/Final Cut Media`;
  },
  export_skill: async () => {
    await sleep(300);
    return `${HOME}/Documents/AI Skills/nexusvl/SKILL.md`;
  },
  preset_check: ({ preset }) => (preset as Preset).steps.map(knownStep),

  preset_trial: ({ preset, assetId }, ctx) => {
    const p = preset as Preset;
    const id = nextTask++;
    const title = "Sintel · Full Short Film";
    const task = (st: TaskStatus["st"], pct: number, result?: unknown): TaskStatus => ({ id, kind: "preset", title: `Running “${p.name}” · ${title}`, assetId, pct, st, result });

    const send = (t: TaskStatus) => {
      ctx.state.tasks.set(id, t);
      ctx.emit({ type: "task", task: t });
    };
    (async () => {
      const outputs: string[] = [];
      await sleep(120);
      send(task("run", 0));
      liveStart(id);
      for (let i = 0; i < p.steps.length; i++) {
        ctx.emit({ type: "preset_step", task: id, step: { index: i, step: p.steps[i], status: "run", detail: "" } });

        if (ctx.still && i >= 2) return liveEnd(id);
        await sleep(ctx.still ? 0 : 900);

        if (liveCancelled(id)) return send({ ...task("cancel", i / p.steps.length), err: "CANCELLED" });
        const r = stepResult(p, i, title);
        if (r.output) outputs.push(r.output);
        ctx.emit({ type: "preset_step", task: id, step: { index: i, step: p.steps[i], ...r } });
        send(task("run", (i + 1) / p.steps.length));
      }
      liveEnd(id);
      send(task("ok", 1, { steps: [], outputs, assetId: 131 }));
    })();
    return { task: id, assetId, title };
  },
};
