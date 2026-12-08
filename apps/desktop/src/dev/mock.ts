

//



















//

import type { CallRecord, ComfyEvent, NexusVLEvent, Entry, Job, Preset, ScreenRecording, SegState, Settings, Sniffed, TaskStatus } from "@/lib/types";
import { pairsFromFrame } from "@/lib/comfy-frames";
import { AGENT_TOOLS, agentHandlers, DEMO_PRESETS, demoCalls } from "./mock-agent";
import { extensionHandlers } from "./mock-extension";
import { libraryHandlers } from "./mock-library";
import { categoryHandlers } from "./mock-categories";
import { remoteHandlers } from "./mock-remote";
import { updateHandlers } from "./mock-update";
import bbb from "./img/bbb-frank.jpg";
import edEmo from "./img/ed-emo-proog.jpg";
import edPlat from "./img/ed-platform.jpg";
import sintel1 from "./img/sintel-1.jpg";
import sintel3 from "./img/sintel-3.jpg";
import tos1 from "./img/tos-01.jpg";
import tos5 from "./img/tos-05.jpg";
import webSintel from "./img/web-sintel.jpg";
import { localizer } from "./mock-i18n";

export const IMG = { bbb, edEmo, edPlat, sintel1, sintel3, tos1, tos5, webSintel };

export type MockState = {
  settings: Settings;
  jobs: Map<number, Job>;
  sniffed: Sniffed[];
  presets: Preset[];
  calls: CallRecord[];
  tasks: Map<number, TaskStatus>;
  libraryCount: number;
  nextId: number;
};
export type MockCtx = {
  state: MockState;
  emit: (ev: NexusVLEvent) => void;
  /** Stream a ComfyUI episode-runner event on its own `nexusvl://comfy` channel. */
  emitComfy: (ev: ComfyEvent) => void;

  still: boolean;
  img: typeof IMG;
};
// eslint-disable-next-line @typescript-eslint/no-explicit-any
export type MockHandler = (args: Record<string, any>, ctx: MockCtx) => unknown;

const q = new URLSearchParams(location.search);
const STILL = q.has("still");

let clipAsked = false;
const EMPTY = q.get("mock") === "empty";
const TOUR = q.has("tour");
if (STILL) {
  for (const k of Object.keys(localStorage)) if (k.startsWith("nexusvl3:")) localStorage.removeItem(k);
  localStorage.setItem("nexusvl3:migrated", "1");
  localStorage.setItem("nexusvl3:onboarded", "true");
  if (q.get("side") === "off") localStorage.setItem("nexusvl3:sideOff", "true");
}
const T0 = Date.now();
const MIN = 60_000;

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const bare = (u: string) => u.replace(/^https?:\/\/(www\.)?/, "");



const SETTINGS: Settings = {
  concurrency: 3,
  threads: 16,
  clipboard: true,
  mcpOn: true,
  adv: false,
  toolsOff: [],
  pickSeconds: 6,
  whisperModel: "small",

  llmBaseUrl: q.has("llm") ? "https://api.deepseek.com" : "",
  llmModel: q.has("llm") ? "deepseek-flash" : "",
  llmKeyHint: q.has("llm") ? "…3f9a" : "",
  llmVision: q.has("llm") ? "yes" : "",
  aiAutoCategorize: true,
  aiSendCovers: true,
  ytdlpPath: "",
  ffmpegPath: "",
  aria2Path: "",
  pythonPath: "",
  ytdlpUseAria2: false,
  saveDir: "",
  browser: "chrome",
  jsRuntimePath: "",
  autoUpdate: true,

  appAutoUpdate: q.get("upd") !== "available",
  proxyMode: "system",
  proxyUrl: "",
  cookiesFromBrowser: "",
  recorderEnabled: q.has("rec"),
  recorderBin: "",
};

// Demo state for the Record page (?mock&rec): one seeded recording plus live start/stop.
const recState = { state: "idle" as "idle" | "recording", since: 0 };

// Demo preview clock: play advances positionMs in wall-clock time so the editor's
// playhead-sync (W-070.18) is visible in the mock, not just a frozen frame.
const prevState = { state: "paused" as "idle" | "paused" | "playing", posMs: 0, since: 0, rate: 1, durationMs: 12_000 };
function prevSnapshot() {
  const elapsed = prevState.state === "playing" ? (Date.now() - prevState.since) * prevState.rate : 0;
  // Negative rate (reverse shuttle, W-070.24) walks back to 0 and pauses.
  const positionMs = Math.min(prevState.durationMs, Math.max(0, Math.round(prevState.posMs + elapsed)));
  const hitEnd = prevState.rate > 0 ? positionMs >= prevState.durationMs : positionMs <= 0;
  if (hitEnd && prevState.state === "playing") {
    prevState.state = "paused";
    prevState.posMs = positionMs;
    prevState.since = Date.now();
  }
  return {
    state: prevState.state === "idle" ? "paused" : prevState.state,
    positionMs,
    durationMs: prevState.durationMs,
    rate: prevState.rate,
    degradeLevel: "full",
    surfaceKind: "bitmap",
    overlaysDegraded: false,
    hasAudio: false,
    canvas: [1920, 1080, 30] as [number, number, number],
  };
}
const recList: ScreenRecording[] = [
  { id: 1, path: "/Users/demo/Movies/NexusVL/Capptivo Demo.mp4", title: "Capptivo Demo", startedAt: T0 - 3 * 3600e3, durationMs: 84_000, bytes: 18_400_000, hasSubtitles: true, projectId: "rec_1" },
];

// W-REC-PERM-IMPL: demo permission snapshot — Windows-WGC shape, all green.
const mockPermissions = () => ({
  schemaVersion: 1,
  platform: "windows",
  nativeAvailable: true,
  backend: "windows-wgc",
  screenCapture: { state: "not_applicable", required: true, canRequest: false, canOpenSettings: false, needsRestartAfterGrant: false, detail: "WGC screen capture has no OS screen-recording TCC gate." },
  microphone: { state: "unknown", required: false, canRequest: false, canOpenSettings: true, needsRestartAfterGrant: false, detail: null },
  camera: { state: "unknown", required: false, canRequest: false, canOpenSettings: true, needsRestartAfterGrant: false, detail: null },
  sourcePickerConsent: { state: "not_applicable", required: false, canRequest: false, canOpenSettings: false, needsRestartAfterGrant: false, detail: null },
  canEnumerateSources: true,
  canPickArea: true,
  canCaptureSystemAudio: true,
  canCaptureMicrophone: true,
  canExcludeOwnWindows: false,
  hasPermission: true,
});



const SITE_NAME: Record<string, string> = { youtube: "YouTube", bilibili: "Bilibili", douyin: "Douyin", x: "X", instagram: "Instagram", tiktok: "TikTok" };
const SITE_OF = (url: string) =>
  /youtu\.?be/.test(url) ? "youtube" : /bilibili|b23\.tv/.test(url) ? "bilibili" : /douyin/.test(url) ? "douyin" : /(^|\/\/|\.)(x|twitter)\.com/.test(url) ? "x" : /instagram/.test(url) ? "instagram" : /tiktok/.test(url) ? "tiktok" : null;
type DemoSite = { site: string; name: string; state: "in" | "verified" | "out"; gain: string; at?: number | null; note?: string };
const demoSites = (): DemoSite[] => [
  { site: "youtube", name: "YouTube", state: "in", gain: "Used only for age-restricted and members-only videos, or when asked to confirm you're not a bot", at: T0 - 3 * 864e5 },
  { site: "bilibili", name: "Bilibili", state: "in", gain: "Download 1080P and above, and Premium videos", at: T0 - 864e5 },
  { site: "x", name: "X", state: "out", gain: "Sign in to download restricted posts", note: "Sign in to download restricted posts" },
  { site: "instagram", name: "Instagram", state: "out", gain: "Sign in to download most posts", note: "Sign in to download most posts" },
  { site: "douyin", name: "Douyin", state: "verified", gain: "If it asks for new cookies, just open the site once", at: new Date(2026, 10, 22, 21, 10).getTime(), note: "Verified" },
  { site: "tiktok", name: "TikTok", state: "out", gain: "Sign in for age-restricted and private videos", note: "Sign in for age-restricted and private videos" },
];
function demoBar() {
  switch (q.get("bar")) {
    case "verify":
      return { kind: "verify", site: "douyin", name: "Douyin", host: "douyin.com", secure: true, waiting: 1, auto: false };
    case "insecure":
      return { kind: "login", site: "host:video.example.com", name: "video.example.com", host: "video.example.com", secure: false, waiting: 2, auto: false };
    case "other":
      return { kind: "login", site: "host:example.com", name: "example.com", host: "example.com", secure: true, waiting: 0, auto: false };
    default:
      return { kind: "login", site: "youtube", name: "YouTube", host: "accounts.google.com", secure: true, waiting: 1, auto: true };
  }
}

function job(p: Partial<Job> & Pick<Job, "id" | "title" | "url">): Job {
  return {
    src: bare(p.url),
    eng: "yt-dlp",
    fmt: "MP4 · 1080p",
    dur: "",
    audio: false,
    size: 0,
    got: 0,
    speed: 0,
    state: "run",
    phase: "dl",
    pri: p.id,
    boost: false,
    log: [],
    vIdx: 0,
    merge: 0,
    ...p,
  };
}


function segs(n: number, done: number, live = 4, retry = -1): SegState[] {
  return Array.from({ length: n }, (_, i) => (i === retry ? 3 : i < done ? 2 : i < done + live ? 1 : 0)) as SegState[];
}


const BBB_VARS = [
  { r: "3840x2160", p: "2160p", b: 16_000_000, mb: 1240 },
  { r: "1920x1080", p: "1080p", b: 4_100_000, mb: 312 },
  { r: "1280x720", p: "720p", b: 2_000_000, mb: 158 },
];

const TOS_VARS = [
  { r: "3840x1714", p: "2160p", b: 14_000_000, mb: 1400 },
  { r: "1920x856", p: "1080p", b: 4_200_000, mb: 420 },
  { r: "1280x534", p: "720p", b: 2_100_000, mb: 210 },
  { r: "854x356", p: "480p", b: 1_100_000, mb: 112 },
];

function demoJobs(): Job[] {
  const t = T0;
  return [
    job({
      id: 21,
      title: "youtube.com/watch?v=aqz-KE-bpKQ",
      url: "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
      plat: "youtube",
      phase: "probe",
      fmt: "MP4 · Best quality",
      pri: 1,
      log: [[t - 2400, "Getting video info", ""]],
    }),
    job({
      id: 22,
      title: "Tears of Steel · Full Film",
      url: "https://mango.blender.org/tos/master.m3u8",
      eng: "M3U8",
      fmt: "M3U8 → MP4",
      dur: "12:14",
      thumb: IMG.tos1,
      phase: "pick",
      vars: TOS_VARS,
      vIdx: 0,
      pickUntil: t + 6000,
      pri: 2,
      log: [
        [t - 3100, "Getting video info", ""],
        [t - 2300, "4 qualities found", ""],
      ],
    }),
    job({
      id: 23,
      title: "Sintel · Full Short Film",
      url: q.get("bili") === "parts" ? "https://www.bilibili.com/video/BV1qJ411m7Sg?p=2" : "https://www.bilibili.com/video/BV1qJ411m7Sg",
      playlist: q.get("bili") === "parts" ? { id: "BV1qJ411m7Sg", url: "https://www.bilibili.com/video/BV1qJ411m7Sg", count: 5, index: 2 } : undefined,
      plat: "bilibili",

      from: "iPhone",
      dur: "14:48",
      thumb: IMG.sintel1,
      size: 312,
      got: 143.2,
      speed: 6.4,
      pri: 3,
      log: [
        [t - 52_500, "From  iPhone: https://www.bilibili.com/video/BV1qJ411m7Sg", ""],
        [t - 52_000, "Getting video info", ""],
        [t - 49_000, "Selected quality: 1080p · ~312 MB", ""],
        [t - 48_500, "Start download", ""],
      ],
    }),
    job({
      id: 24,
      title: "Elephants Dream",
      url: "https://cdn.example.org/ed/1080/index.m3u8",
      eng: "M3U8",
      fmt: "M3U8 → MP4",
      dur: "10:54",
      thumb: IMG.edPlat,
      size: 286,
      got: 107,
      speed: 4.8,
      vars: TOS_VARS.slice(1),
      vIdx: 0,
      segs: segs(48, 18, 4, 21),
      pri: 4,
      log: [
        [t - 70_000, "Getting video info", ""],
        [t - 64_000, "Downloading in 1080p · 48 segments", ""],
        [t - 9_000, "Segment 22 disconnected, retrying download", "warn"],
      ],
    }),
    job({
      id: 25,
      title: "Tears of Steel · Trailer",
      url: "https://mango.blender.org/download/tears_of_steel_trailer.mp4",
      eng: "aria2",
      fmt: "MP4 file",
      dur: "1:04",
      thumb: IMG.tos5,
      size: 96,
      got: 61.5,
      state: "pause",
      pri: 5,
    }),
    job({
      id: 26,
      title: "Sintel · Trailer",
      url: "https://download.blender.org/durian/trailer/sintel_trailer-1080p.mp4",
      eng: "aria2",
      fmt: "MP4 file",
      dur: "0:52",
      thumb: IMG.sintel3,
      size: 48,
      state: "queue",
      pri: 6,
    }),
    job({
      id: 27,
      title: "youtube.com/watch?v=Qn7mG1pR2xE",
      url: "https://www.youtube.com/watch?v=Qn7mG1pR2xE",
      plat: "youtube",
      state: "failed",
      phase: "probe",
      err: "This video is age-restricted. You need to sign in to  YouTube  to watch it",
      fail: {
        code: "need_login",
        message: "This video is age-restricted. You need to sign in to  YouTube  to watch it",
        raw: "ERROR: [youtube] Qn7mG1pR2xE: Sign in to confirm your age. This video may be inappropriate for some users.",
        action: "login",
        site: "YouTube",
      },
      pri: 7,
      log: [
        [t - 30_000, "Getting video info", ""],
        [t - 27_000, "Sign in to confirm your age", "err"],
      ],
    }),
    job({
      id: 28,
      title: "douyin.com/video/7312094587203624219",
      url: "https://www.douyin.com/video/7312094587203624219",
      plat: "douyin",
      state: "failed",
      phase: "probe",
      err: "Open Douyin in a web page once first (it needs fresh cookies)",
      fail: {
        code: "need_verify",
        message: "Open Douyin in a web page once first (it needs fresh cookies)",
        raw: "ERROR: [Douyin] 7312094587203624219: Fresh cookies (not necessarily logged in) are needed",
        action: "verify",
      },
      pri: 8,
    }),
    job({
      id: 29,
      title: "Post by @BlenderFoundation",
      url: "https://x.com/BlenderFoundation/status/1856200118852337664",
      plat: "x",
      thumb: IMG.edEmo,
      state: "pause",
      phase: "probe",
      choose: true,
      entries: [
        { id: "1", n: 1, item: 1, title: "Elephants Dream · Clip 1", dur: 30, thumb: IMG.edEmo, url: "https://x.com/BlenderFoundation/status/1856200118852337664" },
        { id: "2", n: 2, item: 2, title: "Elephants Dream · Clip 2", dur: 78, thumb: IMG.edPlat, url: "https://x.com/BlenderFoundation/status/1856200118852337664" },
      ],
      pri: 9,
    }),
    job({
      id: 30,
      title: "vimeo.com/1084537",
      url: "https://vimeo.com/1084537",
      state: "failed",
      phase: "probe",
      err: "Your network blocked the connection. Check your proxy settings",
      fail: {
        code: "blocked",
        message: "Your network blocked the connection. Check your proxy settings",
        raw: "ERROR: [vimeo] 1084537: Unable to download webpage: [SSL: CERTIFICATE_VERIFY_FAILED] certificate verify failed: Hostname mismatch, certificate is not valid for 'vimeo.com'. (caused by CertificateVerifyFailed)",
        action: "retry",
      },
      pri: 10,
    }),
    ...(q.has("rec") ? recJobs(t) : []),
    ...(q.has("fails") ? failJobs() : []),

    job({
      id: 11,
      title: "Big Buck Bunny · 60fps 4K",
      url: "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
      plat: "youtube",
      dur: "10:34",
      thumb: IMG.bbb,
      size: 640,
      got: 640,
      state: "done",
      phase: "done",
      doneAt: t - 2 * MIN,
      path: "/Users/demo/Movies/NexusVL/Big Buck Bunny 60fps 4K.mp4",
      assetId: 128,
      playlist: { id: "PL6B3937A5D230E335", url: "https://www.youtube.com/playlist?list=PL6B3937A5D230E335" },
    }),
    job({
      id: 12,
      title: "Sintel · Trailer",
      url: "https://download.blender.org/durian/trailer/sintel_trailer-1080p.mp4",
      eng: "aria2",
      fmt: "MP4 file",
      dur: "0:52",
      thumb: IMG.sintel3,
      size: 48,
      got: 48,
      state: "done",
      phase: "done",
      doneAt: t - 41 * MIN,
      path: "/Users/demo/Movies/NexusVL/sintel_trailer-1080p.mp4",
      assetId: 127,
    }),
    job({
      id: 13,
      title: "Clip of Tears of Steel · 4K",
      url: "https://mango.blender.org/tos/4k/master.m3u8",
      eng: "M3U8",
      fmt: "M3U8 → MP4",
      dur: "3:12",
      thumb: IMG.tos5,
      size: 412,
      got: 412,
      state: "done",
      phase: "done",
      doneAt: t - 3 * 60 * MIN,
      path: "/Users/demo/Movies/NexusVL/Tears of Steel 4K.mp4",
      assetId: 126,
    }),
    job({
      id: 14,
      title: "Elephants Dream · Soundtrack",
      url: "https://www.youtube.com/watch?v=TLkA0RELQ1g",
      plat: "youtube",
      audio: true,
      fmt: "MP3 · Audio only",
      dur: "10:54",
      thumb: IMG.edEmo,
      size: 11,
      got: 11,
      state: "done",
      phase: "done",
      doneAt: t - 26 * 60 * MIN,
      path: "/Users/demo/Music/NexusVL/Elephants Dream.mp3",
      assetId: 125,
    }),
  ];
}


function failJobs(): Job[] {
  const f = (id: number, title: string, url: string, fail: NonNullable<Job["fail"]>, extra: Partial<Job> = {}) =>
    job({ id, title, url, state: "failed", phase: "probe", err: fail.message, fail, pri: id, ...extra });
  return [
    f(41, "meipai.com/media/1234567", "https://www.meipai.com/media/1234567", {
      code: "unsupported",
      message: "The download engine can't read this site right now (the site may have changed). You can download it on the web page with the browser extension",
      raw: "ERROR: [Meipai] 1234567: Unable to extract video url",
      action: "use_extension",
    }),
    f(42, "flickr.com/photos/blender/53712345", "https://www.flickr.com/photos/blender/53712345", {
      code: "unsupported",
      message: "This is an image post. Download the images on the web page with the browser extension",
      raw: "playlist has no entries (https://www.flickr.com/photos/blender/53712345)",
      action: "use_extension",
    }),
    f(43, "My Daughter 2026 · Ep. 1", "https://www.mgtv.com/b/899395/24812225.html", {
      code: "need_login",
      message: "This is members-only content. Without signing in, only a 5-minute preview can be downloaded. Sign in with a Mango TV VIP account for the full video",
      raw: "segments add up to 300s, duration says 4849s",
      action: "login",

      site: "Mango TV",
    }),
    f(44, "svtplay.se/video/jXvZ1nB", "https://www.svtplay.se/video/jXvZ1nB", {
      code: "geo",
      message: "This video isn't available in your region",
      raw: "ERROR: [SVTPlay] jXvZ1nB: This video is only available in Sweden",
      action: "retry",
    }),
    f(45, "Blender Conference 2026 · Live", "https://www.youtube.com/watch?v=live-demo2", { code: "live", message: "This is a live stream in progress", raw: "live_status=is_live", action: "record_live" }, { plat: "youtube", thumb: IMG.tos5 }),
  ];
}



function recJobs(t: number): Job[] {
  const mode = q.get("rec");
  const saving = mode === "saving";
  const limit = mode === "limit";
  return [
    job({
      id: 31,
      title: "Blender Conference 2026 · Live",
      url: "https://www.youtube.com/watch?v=live-demo",
      plat: "youtube",
      fmt: "MP4 · Best quality",
      thumb: IMG.tos1,
      live: true,
      rec: { since: t - (limit ? 254_000 : 754_000), stopping: saving || undefined, until: saving ? t - 2000 : undefined, max: limit ? 600 : undefined },
      phase: saving ? "merge" : "dl",
      got: 186.4,
      speed: saving ? 0 : 0.3,
      pri: 0,
      log: [
        [t - 760_000, "Getting video info", ""],
        [t - 755_000, limit ? "Live recording started, up to 10 minutes. It stops and saves automatically when full (or click “Stop and Save” anytime)" : "Recording the live stream until you click “Stop and save”", ""],
        ...(saving ? ([[t - 2000, "Recording stopped. Saving what was recorded", ""]] as Job["log"]) : []),
      ],
    }),
    job({
      id: 15,
      title: "FIP · Live Radio",
      url: "https://icecast.radiofrance.fr/fip-midfi.mp3",
      eng: "aria2",
      fmt: "MP3",
      audio: true,
      live: true,
      rec: { since: t - 40 * MIN, until: t - 18 * MIN, secs: 1312, interrupted: mode === "interrupted" || undefined },
      size: 21,
      got: 21,
      dur: "21:52",
      state: "done",
      phase: "done",
      doneAt: t - 18 * MIN,
      path: "/Users/demo/Music/NexusVL/fip-midfi.mp3",
      assetId: 124,
      log: [[t - 18 * MIN, mode === "interrupted" ? "Recording interrupted when NexusVL quit. The 21m 52s captured was saved to Music › NexusVL" : "Recorded 21m 52s, saved to Music › NexusVL", ""]],
    }),
  ];
}


function revealFor(url: string): Partial<Job> & { failWith?: Job["fail"] } {
  const u = url.toLowerCase();
  if (/weixin\.qq\.com|channels\.weixin/.test(u)) return { failWith: { code: "unsupported", message: "WeChat Channels isn't supported yet", raw: "ERROR: Unsupported URL: " + url, action: "use_extension" } };
  if (u.endsWith(".m3u8")) return { title: "Tears of Steel", thumb: IMG.tos1, dur: "12:14", eng: "M3U8", fmt: "M3U8 → MP4", vars: TOS_VARS, vIdx: 0, phase: "pick" };
  if (/\.(mp4|mov|webm)$/.test(u)) return { title: decodeURIComponent(u.split("/").pop() ?? "Video"), thumb: IMG.sintel3, dur: "0:52", eng: "aria2", fmt: "MP4 file", size: 48 };
  if (TOUR && u.includes("youtube")) return { title: "Big Buck Bunny", thumb: IMG.bbb, dur: "10:34", plat: "youtube", fmt: "MP4", vars: BBB_VARS, vIdx: 0, phase: "pick" };
  if (u.includes("bilibili")) return { title: "Sintel · Full Short Film", thumb: IMG.sintel1, dur: "14:48", plat: "bilibili", size: 312 };
  return { title: "Big Buck Bunny · 60fps 4K", thumb: IMG.bbb, dur: "10:34", plat: "youtube", fmt: "MP4 · 2160p", size: 640 };
}


function manySniffed(): Sniffed[] {
  const item = (k: number, t: string, m: string, host: string, i: string, page: string): Sniffed => ({
    t,
    m,
    host,
    url: `https://${host}/media/${k}-${t}`,
    i,
    page_url: `https://${host}/`,
    page_title: page,
    variants: [],
    headers: {},
    at: T0 - (14 + k) * MIN,
  });
  return [
    item(1, "hero-banner.jpg", "JPG · 860 KB", "news.example.com", "image", "Today's News"),
    item(2, "preroll-ad.mp4", "MP4 · 3.1 MB", "ads.example.net", "film", "Today's News"),
    item(3, "episode-42.mp3", "MP3 · 41 MB", "podcast.example.org", "music", "Ep. 42"),
    item(4, "avatar-1.png", "PNG · 24 KB", "forum.example.com", "image", "Discussions"),
    item(5, "avatar-2.png", "PNG · 31 KB", "forum.example.com", "image", "Discussions"),
    item(6, "product-1.webp", "WEBP · 210 KB", "shop.example.com", "image", "New Releases"),
    item(7, "product-demo.mp4", "MP4 · 18 MB", "shop.example.com", "film", "New Releases"),
    item(8, "product-2.webp", "WEBP · 190 KB", "shop.example.com", "image", "New Releases"),
    item(9, "cover.jpg", "JPG · 1.4 MB", "blog.example.com", "image", "Travel Journal"),
    item(10, "clip.webm", "WEBM · 6.2 MB", "blog.example.com", "film", "Travel Journal"),
    item(11, "theme.m4a", "M4A · 2.8 MB", "music.example.com", "music", "Song of the Day"),
    item(12, "map.png", "PNG · 640 KB", "blog.example.com", "image", "Travel Journal"),
  ];
}



// Mutable layers document for the editor mock: `layers_save` writes here and
// `layers_get` reads it back, so text clips + style picks survive a re-read.
type MockClip = Record<string, unknown>;
type MockLayer = Record<string, unknown> & { clips?: MockClip[] };
const mockLayersDoc: { version: number; layers: MockLayer[]; textClipStyles: Record<string, unknown>; markers: Array<{ id: string; atMs: number; name: string }> } = {
  version: 1,
  layers: [
    { id: "trk_1", kind: "video", name: "B-roll", enabled: true, locked: false, opacity: 1, blend: "normal", clips: [{ id: "c1", source: { kind: "project", file: "media/broll.mp4" }, srcInMs: 0, srcOutMs: 5000, timelineStartMs: 2000, speed: 1, transform: null, crop: null, volume: null, gainDb: null, muted: false, fadeInMs: 0, fadeOutMs: 0 }] },
    { id: "trk_2", kind: "audio", name: "Voiceover", enabled: true, locked: false, opacity: 1, blend: "normal", clips: [{ id: "a1", source: { kind: "project", file: "media/vo.wav" }, srcInMs: 0, srcOutMs: 4000, timelineStartMs: 1000, speed: 1, transform: null, crop: null, volume: 1, gainDb: null, muted: false, fadeInMs: 200, fadeOutMs: 200 }] },
  ],
  textClipStyles: {
    default: { fontFamily: null, fontSizePx: 42, color: "#FFFFFF", outlineColor: "#000000", outlinePx: 2, shadowPx: 1, bottomMarginPct: 8, maxWidthPct: 90, bold: false, italic: false },
    title: { fontFamily: null, fontSizePx: 72, color: "#FFD400", outlineColor: "#000000", outlinePx: 3, shadowPx: 2, bottomMarginPct: 20, maxWidthPct: 90, bold: true, italic: false },
  },
  markers: [
    { id: "mk_demo_1", atMs: 0, name: "Intro" },
    { id: "mk_demo_2", atMs: 4000, name: "Chapter 2" },
  ],
};

// W-073-P7c: in-memory project templates for the mock bridge — mirrors the
// backend's list/save/apply/delete contract closely enough for UI dev.
const mockTemplates = (() => {
  const items: Array<Record<string, unknown>> = [];
  let seq = 0;
  const clipCount = () =>
    (mockLayersDoc.layers as Array<{ clips?: unknown[] }>).reduce((n, l) => n + (l.clips?.length ?? 0), 0);
  return {
    list: () => items.map((t) => ({ ...t })),
    save: (name: string) => {
      seq += 1;
      const t = {
        id: `tpl_mock_${seq}`,
        name,
        createdMs: Date.now(),
        clipCount: clipCount(),
        mediaFiles: 2,
      };
      items.unshift(t);
      return { ...t, linked: 2, missing: 0 };
    },
    apply: (id: string) => {
      if (!items.some((t) => t.id === id)) throw new Error("Unknown template");
      return { applied: true, clips: clipCount(), mediaLinked: 2, mediaMissing: [] as string[] };
    },
    remove: (id: string) => {
      const i = items.findIndex((t) => t.id === id);
      if (i >= 0) items.splice(i, 1);
    },
  };
})();

export function createMock() {
  const state: MockState = {    settings: { ...SETTINGS, cookiesFromBrowser: q.get("browser") ?? "", language: q.get("lang") ?? "" },
    jobs: new Map(EMPTY ? [] : demoJobs().map((j) => [j.id, j])),
    sniffed: EMPTY
      ? []
      : [
          {
            t: "sintel_trailer-1080p.mp4",
            m: "MP4 · 48 MB",
            host: "durian.blender.org",
            url: "https://download.blender.org/durian/trailer/sintel_trailer-1080p.mp4",
            i: "film",
            page_url: "https://durian.blender.org/download/",
            page_title: "Sintel Download",
            size: 48_000_000,
            variants: [],
            headers: {},
            at: T0 - 5 * MIN,
          },
          {
            t: "master.m3u8",
            m: "M3U8 · 4 qualities",
            host: "mango.blender.org",
            url: "https://mango.blender.org/tos/master.m3u8",
            i: "list",
            page_url: "https://mango.blender.org/",
            page_title: "Tears of Steel",
            variants: ["2160p", "1080p", "720p", "480p"],
            headers: {},
            at: T0 - 9 * MIN,
          },
          {
            t: "Sintel_poster.jpg",
            m: "JPG · 1.2 MB",
            host: "durian.blender.org",
            url: "https://durian.blender.org/wp-content/uploads/2010/06/poster.jpg",
            i: "image",
            page_url: "https://durian.blender.org/",
            page_title: "Sintel",
            variants: [],
            headers: {},
            at: T0 - 12 * MIN,
          },

          ...(q.has("many") ? manySniffed() : []),
        ],

    presets: EMPTY ? [] : DEMO_PRESETS.map((p) => ({ ...p, steps: [...p.steps] })),
    calls: demoCalls(),
    tasks: new Map(),
    libraryCount: EMPTY ? 0 : 130,
    nextId: 100,
  };
  const subs = new Set<(ev: NexusVLEvent) => void>();
  const comfySubs = new Set<(ev: ComfyEvent) => void>();

  const loc = localizer(q.get("lang"));
  const emit = (ev: NexusVLEvent) =>
    queueMicrotask(() => {
      const e = loc(ev);
      subs.forEach((f) => f(e));
    });
  const emitComfy = (ev: ComfyEvent) =>
    queueMicrotask(() => {
      comfySubs.forEach((f) => f(ev));
    });
  const ctx: MockCtx = { state, emit, emitComfy, still: STILL, img: IMG };

  if (TOUR)
    addEventListener("message", (e: MessageEvent) => {
      if (e.origin !== location.origin || e.data?.nexusvlDemo !== "clipboard" || typeof e.data.url !== "string") return;
      emit({ type: "clipboard", url: e.data.url });
    });

  let loginCur: { site: string; name: string; kind: "login" | "verify"; jobs: number[] } | null = null;
  // The active comfy run id + totals, so comfyui_cancel can emit the terminal event.
  let comfyCur: { runId: string; total: number } | null = null;
  const loginRows = demoSites();
  const copy = (j: Job): Job => ({ ...j, log: [...j.log], segs: j.segs && [...j.segs] });
  const send = (j: Job) => emit({ type: "job", job: copy(j) });
  const log = (j: Job, text: string, lv: "" | "warn" | "err" = "") => j.log.push([Date.now(), text, lv]);
  const active = () => [...state.jobs.values()].filter((j) => j.state === "run" || j.state === "queue" || j.state === "pause").sort((a, b) => a.pri - b.pri);
  const probeStart = new Map<number, number>([[21, T0 - 2400]]);
  const reveals = new Map<number, ReturnType<typeof revealFor>>([[21, revealFor("https://www.youtube.com/watch?v=aqz-KE-bpKQ")]]);


  function schedule() {
    const running = active().filter((j) => j.state === "run" && !j.boost).length;
    let free = state.settings.concurrency - running;
    for (const j of active()) {
      if (free <= 0) break;
      if (j.state !== "queue") continue;
      j.state = "run";
      j.phase = j.size ? "dl" : "probe";
      if (j.phase === "probe") probeStart.set(j.id, Date.now());
      log(j, j.phase === "dl" ? "Start download" : "Getting video info");
      free--;
      send(j);
    }
  }

  function startDl(j: Job) {
    j.phase = "dl";
    if (j.eng === "M3U8" && j.vars?.length) {
      const v = j.vars[j.vIdx] ?? j.vars[0];
      j.size = v.mb;
      j.segs = segs(40, 0, 0);
      j.fmt = `M3U8 → MP4 · ${v.p}`;
      log(j, `Using ${v.p} Downloads · 40 segments`);
    } else if (TOUR && j.vars?.length) {
      const v = j.vars[j.vIdx] ?? j.vars[0];
      j.size = v.mb;
      j.fmt = `MP4 · ${v.p}`;
      log(j, "Start download");
    } else log(j, "Start download");
    j.speed = 6;
  }

  function finish(j: Job) {
    j.state = "done";
    j.phase = "done";
    j.got = j.size;
    j.speed = 0;
    j.doneAt = Date.now();
    j.assetId = ++state.libraryCount;
    j.path = `/Users/demo/Movies/NexusVL/${j.title}.mp4`;
    log(j, "Added to library");
    send(j);
    emit({ type: "finished", id: j.id, title: j.title, path: j.path, asset_id: j.assetId });
    emit({ type: "library" });
    schedule();
  }

  function tick() {
    const now = Date.now();
    for (const j of state.jobs.values()) {
      if (j.state !== "run") continue;
      if (j.phase === "probe") {
        if (now - (probeStart.get(j.id) ?? now) < (TOUR ? 1400 : 2600)) continue;
        const r = reveals.get(j.id) ?? revealFor(j.url);
        reveals.delete(j.id);
        if (r.failWith) {
          j.state = "failed";
          j.fail = r.failWith;
          j.err = r.failWith.message;
          log(j, r.failWith.raw ?? r.failWith.message, "err");
        } else {
          const { failWith: _f, ...meta } = r;
          Object.assign(j, meta);
          log(j, j.vars?.length ? `Found ${j.vars.length} quality options` : `Loaded: ${j.title}`);
          if (meta.phase === "pick") j.pickUntil = now + state.settings.pickSeconds * 1000;
          else startDl(j);
        }
        send(j);
        continue;
      }
      if (j.phase === "pick") {
        if (now >= (j.pickUntil ?? 0)) {
          startDl(j);
          send(j);
        }
        continue;
      }
      if (j.phase === "dl" && j.rec) {

        j.speed = 0.25 + Math.random() * 0.1;
        j.got += j.speed * 0.5;
        send(j);
        continue;
      }
      if (j.phase === "dl") {
        const base = j.eng === "aria2" ? 9 : j.eng === "M3U8" ? 5 : 6.5;
        j.speed = base * (0.85 + Math.random() * 0.3) * (TOUR ? 10 : 1);
        j.got = Math.min(j.size, j.got + j.speed * 0.5);
        if (j.segs) {
          const n = j.segs.length;
          const done = Math.floor((j.got / j.size) * n);
          j.segs = j.segs.map((s, i) => (i < done ? 2 : i < done + 4 ? (s === 3 ? 3 : 1) : s === 3 ? 3 : 0)) as SegState[];

          if (Math.random() < 0.08) j.segs = j.segs.map((s) => (s === 3 ? 2 : s)) as SegState[];
        }
        if (j.got >= j.size) {
          j.phase = j.eng === "M3U8" ? "merge" : j.audio ? "post" : "merge";
          j.merge = 0;
          j.speed = 0;
          log(j, j.eng === "M3U8" ? "Downloaded, building video file" : "Downloaded, packaging as MP4");
        }
        send(j);
        continue;
      }
      if (j.phase === "merge" || j.phase === "post") {
        j.merge = Math.min(100, j.merge + (TOUR ? 50 : 22));
        if (j.merge >= 100) finish(j);
        else send(j);
      }
    }
  }
  if (!STILL) setInterval(tick, 500);

  const find = (id: number) => {
    const j = state.jobs.get(id);
    if (!j) throw new Error("Task not found");
    return j;
  };
  const drop = (id: number) => {
    state.jobs.delete(id);
    emit({ type: "job_removed", id });
    schedule();
  };

  const core: Record<string, MockHandler> = {
    boot: () => ({

      systemLang: "en",
      settings: { ...state.settings },
      jobs: [...state.jobs.values()].map(copy),
      sniffed: state.sniffed,
      presets: state.presets,
      libraryCount: state.libraryCount,
      tools: AGENT_TOOLS,
      calls: state.calls,
      mcpCommand: "/Applications/NexusVL.app/Contents/MacOS/nexusvl",
    }),
    set_settings: ({ patch }) => {

      const origin = (u: string) => {
        try {
          const x = new URL(u.trim());
          return `${x.protocol}//${x.host}`;
        } catch {
          return u.trim().replace(/\/+$/, "");
        }
      };
      if ("llmBaseUrl" in patch && !("llmApiKey" in patch) && state.settings.llmBaseUrl.trim() && origin(String(patch.llmBaseUrl ?? "")) !== origin(state.settings.llmBaseUrl)) {
        patch = { ...patch, llmApiKey: "" };
      }
      if ("llmApiKey" in patch) {
        const k = String(patch.llmApiKey ?? "").trim();
        patch = { ...patch, llmKeyHint: k ? `…${k.slice(-4)}` : "" };
        delete patch.llmApiKey;
      }
      if (("llmBaseUrl" in patch || "llmModel" in patch) && !("llmVision" in patch)) patch = { ...patch, llmVision: "" };
      state.settings = { ...state.settings, ...patch };
      emit({ type: "settings", settings: { ...state.settings } });
      if ("concurrency" in patch) schedule();
      return { ...state.settings };
    },
    // W-071 ComfyUI episode runner — demo stubs so the contract surface
    // renders (and streams) without a live ComfyUI. Args are camelCase on
    // the wire; scan builds a synthetic episode, start replays a run.
    // Edge-case query flags: ?comfy=down|busy|error|empty|big|wait|slow.
    comfyui_status: async () => {
      const mode = q.get("comfy");
      if (mode === "down") {
        return { ok: false, url: "http://127.0.0.1:8188", queue_running: 0, queue_pending: 0, error: "connect ECONNREFUSED 127.0.0.1:8188" };
      }
      return { ok: true, url: "http://127.0.0.1:8188", version: "0.3.x-demo", queue_running: 0, queue_pending: mode === "busy" ? 2 : 0 };
    },
    comfyui_scan: async ({ episodeDir, outDir, variants, startFrame }: { episodeDir?: string; outDir?: string; variants?: number; startFrame?: number }) => {
      await sleep(250);
      const mode = q.get("comfy");
      if (mode === "error") throw new Error("EACCES: permission denied, scandir 'episode'");
      const ep = episodeDir || "/demo/episode";
      // ?comfy=big — 119 frames → 118 pairs to check long-list render.
      const n = mode === "empty" ? 1 : mode === "big" ? 118 : 6;
      const allPairs = Array.from({ length: n }, (_, i) => ({
        first: String(i + 1).padStart(3, "0"),
        last: String(i + 2).padStart(3, "0"),
        // the 3rd pair is missing a prompt unless we're in empty (all missing)
        hasPrompt: mode === "empty" ? false : i !== 2,
      }));
      // Mirror the Rust backend: drop pairs starting before startFrame.
      const pairs = pairsFromFrame(allPairs, startFrame ?? 0);
      const variantsN = Math.max(1, variants ?? 1);
      const withPrompt = pairs.filter((p) => p.hasPrompt).length;
      return {
        frames: n + (mode === "empty" ? 0 : 1),
        pairs: mode === "empty" ? [] : pairs,
        promptsFile: mode === "empty" ? null : `${ep}/H3_prompts_01.md`,
        outDir: outDir || `${ep}/VIDEO_NEW`,
        done: 0,
        todo: withPrompt * variantsN,
      };
    },
    comfyui_start: async ({ variants, startFrame }: { variants?: number; startFrame?: number }) => {
      const runId = `mock-run-${Date.now()}`;
      // Pair indexes that have a prompt, filtered by the same start-frame rule
      // the backend applies (drop pairs whose first frame is below startFrame).
      const withPrompt = [0, 1, 3, 4, 5].filter((i) => (startFrame ?? 0) <= 0 || i + 1 >= (startFrame ?? 0));
      const variantsN = Math.max(1, variants ?? 1);
      const clips: { first: string; last: string; variant: number }[] = [];
      for (const i of withPrompt) {
        for (let v = 1; v <= variantsN; v++) clips.push({ first: String(i + 1).padStart(3, "0"), last: String(i + 2).padStart(3, "0"), variant: v });
      }
      const total = clips.length;
      const mode = q.get("comfy");
      comfyCur = { runId, total };
      (async () => {
        // ?comfy=wait — replay the "waiting for ComfyUI queue to drain" note
        // (a run stuck before the first clip), so Cancel-during-wait is testable.
        if (mode === "wait") {
          ctx.emitComfy({ type: "run", run_id: runId, status: "running", done: 0, total, note: "waiting for ComfyUI queue to drain" });
          return;
        }
        // ?comfy=slow — a single run event, then silence: exercises the
        // stale/no-updates watchdog + manual Refresh recovery.
        if (mode === "slow") {
          ctx.emitComfy({ type: "run", run_id: runId, status: "running", done: 0, total });
          return;
        }
        await sleep(200);
        ctx.emitComfy({ type: "run", run_id: runId, status: "running", done: 0, total });
        let done = 0;
        let failed = 0;
        const errors: string[] = [];
        const pushErr = (e: string) => {
          failed += 1;
          if (!errors.includes(e)) errors.push(e);
        };
        for (const c of clips) {
          // Cancelled mid-run: stop streaming (comfyui_cancel emitted the terminal event).
          if (!comfyCur || comfyCur.runId !== runId) return;
          ctx.emitComfy({ type: "clip", run_id: runId, ...c, status: "queued" });
          await sleep(80);
          if (!comfyCur || comfyCur.runId !== runId) return;
          ctx.emitComfy({ type: "clip", run_id: runId, ...c, status: "running", attempt: 1, seed: 1000 + done, progress: { value: 0, max: 20, node: "KSampler" } });
          for (let step = 1; step <= 4; step++) {
            await sleep(70);
            if (!comfyCur || comfyCur.runId !== runId) return;
            ctx.emitComfy({ type: "clip", run_id: runId, ...c, status: "running", attempt: 1, seed: 1000 + done, progress: { value: step * 5, max: 20, node: "KSampler" } });
          }
          // One clip fails to prove the per-clip error path renders.
          if (done === 1) {
            ctx.emitComfy({ type: "clip", run_id: runId, ...c, status: "error", attempt: 2, error: "CUDA out of memory (demo)" });
            pushErr("CUDA out of memory (demo)");
          } else {
            ctx.emitComfy({ type: "clip", run_id: runId, ...c, status: "done", attempt: 1, seed: 1000 + done });
          }
          done += 1;
          ctx.emitComfy({ type: "run", run_id: runId, status: "running", done, total, failed, errors: [...errors] });
        }
        if (!comfyCur || comfyCur.runId !== runId) return;
        ctx.emitComfy({ type: "run", run_id: runId, status: "done", done, total, failed, errors: [...errors] });
        comfyCur = null;
      })();
      return { run_id: runId };
    },
    // Cancel emits the contract's terminal Cancelled run event so the UI's
    // "Run cancelled" state renders (real backend sends the same shape).
    comfyui_cancel: async () => {
      if (comfyCur) {
        ctx.emitComfy({ type: "run", run_id: comfyCur.runId, status: "cancelled", done: 0, total: comfyCur.total });
        comfyCur = null;
      }
      return {};
    },
    // The previous run persisted in the out dir. ?comfy=nolastrun simulates a
    // binary that predates the command (throws "not supported" — the UI must
    // hide the banner silently). ?comfy=nolast simulates ok:false (no prior run).
    comfyui_last_run: async ({ outDir }: { outDir?: string }) => {
      void outDir;
      const mode = q.get("comfy");
      if (mode === "nolastrun") throw new Error("comfyui_last_run is not supported by this build");
      if (mode === "nolast") return { ok: false, run: null };
      const now = Date.now();
      return {
        ok: true,
        run: {
          run_id: "run-demo-41",
          started_at: now - 1000 * 60 * 42,
          updated_at: now - 1000 * 60 * 3,
          status: "done",
          done: 41,
          total: 118,
          failed: 3,
          errors: [
            "CUDA out of memory: tried to allocate 2.5 GiB",
            "ptxas 0xC0000142 (commit limit)",
            "timeout waiting 60s for ComfyUI queue to drain",
          ],
        },
      };
    },

    // Screen recorder: demo data so the Record page renders under ?mock&rec
    recorder_status: () => ({
      enabled: state.settings.recorderEnabled ?? false,
      native: true,
      status: recState.state === "recording" ? { state: "recording", started_at: recState.since } : { state: "idle" },
      whisper: { available: true, model: "small", modelReady: true },
      replayAvailable: recState.state === "recording",
    }),
    // Demo: synthesize a small BGRA frame (a moving diagonal gradient) so the
    // live-preview canvas shows something. Real builds forward the recorder's
    // captured frame; here we just prove the decode/paint path.
    // W-070.19 demo: pretend the replay save produced a project.
    recorder_replay_save: async (args: { includeAudio?: boolean }) => ({
      projectId: `rec_mock_replay_${Date.now()}`,
      dir: "Recordings/projects/mock",
      assetId: null,
      importError: null,
      durationMs: 30000,
    }),
    recorder_preview_frame: async () => {
      const w = 160;
      const h = 90;
      const bgra = new Uint8Array(w * h * 4);
      const t = Date.now() / 40;
      for (let y = 0; y < h; y++) {
        for (let x = 0; x < w; x++) {
          const i = (y * w + x) * 4;
          bgra[i] = (x * 2 + t) & 0xff; // B
          bgra[i + 1] = (y * 3) & 0xff; // G
          bgra[i + 2] = (x + y) & 0xff; // R
          bgra[i + 3] = 255;
        }
      }
      let bin = "";
      const CHUNK = 0x8000;
      for (let i = 0; i < bgra.length; i += CHUNK) {
        bin += String.fromCharCode(...bgra.subarray(i, i + CHUNK));
      }
      return { width: w, height: h, timestampMs: Date.now(), bgra: btoa(bin) };
    },
    // W-070.17 in-panel preview: open a bitmap-backed session, hand back a
    // synthetic RGBA frame on each snapshot (mirrors the real command shapes).
    editor_preview_open: async ({ mode }: { mode?: string }) => {
      const m = mode === "auto" ? "native" : "bitmap";
      prevState.state = "paused";
      prevState.posMs = 0;
      prevState.since = Date.now();
      prevState.rate = 1;
      return {
        sessionId: "prev_mock",
        mode: m,
        warnings: [],
        state: { ...prevSnapshot(), surfaceKind: m === "native" ? "native" : "bitmap" },
      };
    },
    editor_preview_state: () => ({
      state: prevSnapshot(),
    }),
    editor_preview_snapshot: () => {
      const w = 256;
      const h = 144;
      const rgba = new Uint8Array(w * h * 4);
      const t = Date.now() / 40;
      for (let y = 0; y < h; y++) {
        for (let x = 0; x < w; x++) {
          const i = (y * w + x) * 4;
          rgba[i] = (x * 2 + t) & 0xff; // R
          rgba[i + 1] = (y * 2) & 0xff; // G
          rgba[i + 2] = (x + y) & 0xff; // B
          rgba[i + 3] = 255;
        }
      }
      let bin = "";
      const CHUNK = 0x8000;
      for (let i = 0; i < rgba.length; i += CHUNK) bin += String.fromCharCode(...rgba.subarray(i, i + CHUNK));
      return { width: w, height: h, rgba: btoa(bin) };
    },
    // W-070.25 still export: tiny synthetic 8x8 PNG (real PNG bytes,
    // gradient-ish) so the save flow can be exercised in mock mode.
    editor_export_frame: async ({ at_ms, atMs }: { at_ms?: number; atMs?: number } = {}) => {
      await sleep(STILL ? 0 : 400);
      const at = Number(at_ms ?? atMs ?? 0);
      return {
        pngBase64:
          "iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAYAAADED76LAAAAhUlEQVR4nBXKMREAQQjAwFOCEpSgBCUoQURqDOXnt973HsbDfFgP++E83If38L3ACMzACuzACdzAiz8kRmImVmInTuImXv6hMAqzsAq7cAq38OoPjdGYjdXYjdO4jdd/GIzBHKzBHpzBHbz5w2Is5mIt9uIs7uLtHw7jMA/rsA/ncA/v8APJqaZBKa/rmgAAAABJRU5ErkJggg==",
        width: 8,
        height: 8,
        atMs: at,
        durationMs: prevState.durationMs,
        warnings: [],
      };
    },
    // W-070.25: save flow — mock has no real filesystem, so pretend the user
    // picked a path and report it. Returns null to simulate a cancelled dialog
    // when `cancel: true` is passed (used by tests).
    editor_export_frame_save: async ({ at_ms, atMs, cancel }: { at_ms?: number; atMs?: number; cancel?: boolean } = {}) => {
      await sleep(STILL ? 0 : 400);
      if (cancel) return null;
      const at = Number(at_ms ?? atMs ?? 0);
      return `/mock/Recordings/frame-${at}.png`;
    },
    editor_preview_close: async () => {
      prevState.state = "idle";
      return null;
    },
    editor_preview_play: ({ rate }: { rate?: number } = {}) => {
      prevState.state = "playing";
      prevState.posMs = prevSnapshot().positionMs;
      prevState.rate = rate ?? 1;
      prevState.since = Date.now();
      return { state: prevSnapshot() };
    },
    editor_preview_pause: () => {
      prevState.posMs = prevSnapshot().positionMs;
      prevState.state = "paused";
      prevState.since = Date.now();
      return { state: prevSnapshot() };
    },
    editor_preview_step: ({ deltaFrames }: { deltaFrames?: number } = {}) => {
      prevState.posMs = Math.max(0, Math.min(prevState.durationMs, prevSnapshot().positionMs + (deltaFrames ?? 1) * (1000 / 30)));
      prevState.state = "paused";
      prevState.since = Date.now();
      return { state: prevSnapshot() };
    },
    editor_preview_scrub: ({ outMs }: { outMs?: number } = {}) => {
      prevState.posMs = Math.max(0, Math.min(prevState.durationMs, outMs ?? 0));
      prevState.state = "paused";
      prevState.since = Date.now();
      return { state: prevSnapshot() };
    },
    editor_preview_seek: ({ outMs }: { outMs?: number } = {}) => {
      prevState.posMs = Math.max(0, Math.min(prevState.durationMs, outMs ?? 0));
      return { state: prevSnapshot() };
    },
    editor_preview_audio: () => ({ pcm: "" }),
    recorder_start: async () => {
      await sleep(300);
      recState.state = "recording";
      recState.since = Date.now();
      return null;
    },
    recorder_stop: async () => {
      await sleep(STILL ? 0 : 1200);
      recState.state = "idle";
      const r = {
        id: `mock-${Date.now()}`,
        path: "/Users/demo/Movies/NexusVL/Capptivo Demo.mp4",
        startedAt: recState.since,
        durationMs: 5000,
        bytes: 18_400_000,
      };
      recList.unshift({ id: recList.length + 1, path: r.path, title: "Capptivo Demo", startedAt: r.startedAt, durationMs: r.durationMs, bytes: r.bytes, hasSubtitles: false });
      return { recording: r, assetId: null, importError: null };
    },
    recorder_list: () => recList.map((r) => ({ ...r })),
    recorder_import_file: async () => {
      await sleep(400);
      const p = "/Users/demo/Movies/NexusVL/Capptivo Demo.mp4";
      const title = p.split("/").pop()?.replace(/\.\w+$/, "") ?? "recording";
      recList.unshift({ id: recList.length + 1, path: p, title, startedAt: Date.now(), durationMs: 5000, bytes: 18_400_000, hasSubtitles: false });
      return state.libraryCount++;
    },
    recorder_annotations_list: ({ path }: { path?: string }) => {
      if (path !== "/Users/demo/Movies/NexusVL/Capptivo Demo.mp4") return [];
      return [
        { id: "a1", kind: "text", startMs: 0, endMs: null, text: "Demo annotation", x: 40, y: 40, w: 0, h: 0, size: 36, color: "#FFFFFF", filled: true },
        { id: "a2", kind: "box", startMs: 1000, endMs: 4000, text: "", x: 200, y: 120, w: 300, h: 80, size: 0, color: "#FF3B30", filled: true },
      ];
    },
    recorder_annotations_write: async ({ anns }: { anns?: unknown[] }) => {
      await sleep(150);
      return (anns ?? []).map((a, i) => ({ id: `a${i}`, ...(a as object) }));
    },
    recorder_annotations_export: async () => "/Users/demo/Desktop/Capptivo Demo.annotations.json",
    recorder_annotations_import: async () => [
      { id: "a1", kind: "text", startMs: 0, endMs: null, text: "Imported", x: 40, y: 40, w: 0, h: 0, size: 36, color: "#FFFFFF", filled: true },
    ],
    recorder_export_annotated: async () => {
      await sleep(STILL ? 0 : 2000);
      return { path: "/Users/demo/Movies/NexusVL/Capptivo Demo (annotated).mp4", assetId: state.libraryCount++ };
    },
    recorder_camera_ingest: async () => {
      await sleep(STILL ? 0 : 1200);
      return { projectId: "rec_1", camera: "/Users/demo/Movies/NexusVL/projects/rec_1/camera.mp4", source: "camera.webm", transcoded: true, cameraOffsetMs: 120 };
    },
    recorder_export_annotations: async () => {
      await sleep(STILL ? 0 : 2000);
      return { path: "/Users/demo/Movies/NexusVL/projects/rec_1/Capptivo Demo (subtitled).mp4", assetId: state.libraryCount++ };
    },
    recorder_transcribe: async ({ path }: { path?: string }) => {
      await sleep(STILL ? 0 : 2500);
      const p = String(path ?? "/Users/demo/Movies/NexusVL/Capptivo Demo.mp4");
      const item = recList.find((r) => r.path === p);
      if (item) item.hasSubtitles = true;
      return { srt: p.replace(/\.\w+$/, ".srt"), vtt: p.replace(/\.\w+$/, ".vtt"), lang: "en", cues: 12, assetId: item?.assetId ?? null };
    },
    recorder_export_subtitled: async () => {
      await sleep(STILL ? 0 : 2000);
      return { path: "/Users/demo/Movies/NexusVL/Capptivo Demo (subtitled).mp4", assetId: state.libraryCount++ };
    },
    recorder_export_subtitled_many: async ({ paths }: { paths?: string[] }) => {
      await sleep(STILL ? 0 : 1500);
      const n = (paths ?? []).length;
      return { exported: n, skipped: 0, errors: [] };
    },

    // Editor page (?mock&editor): minimal project so the multi-track Tracks
    // panel and inspector render under mock. Read-only demo data.
    recorder_project_get: () => ({
      schemaVersion: 1,
      id: "rec_1",
      title: "Capptivo Demo",
      createdAt: "2026-12-01T12:00:00Z",
      updatedAt: "2026-12-01T12:05:00Z",
      source: { kind: "display", sourceTitle: "Display 1" },
      capture: { fps: 30, width: 1920, height: 1080, scaleFactor: 1, capturedSystemAudio: true, capturedMicrophone: false, capturedCamera: false, tracksCursor: false },
      files: { screen: "screen.mp4", annotations: "annotations.json" },
      timeline: { durationMs: 12_000, segments: [{ id: "s1", startMs: 0, endMs: 12_000, enabled: true }] },
      editorState: { version: 1, playheadMs: 0, zoom: 1, annotationsVisible: true },
    }),
    recorder_project_meta_get: () => ({
      width: 1920, height: 1080, fps: 30, durationSeconds: 12,
      framesEncoded: 360, framesDropped: 0, scaleFactor: 1,
      cameraOffsetMs: null, cameraFile: null, cameraNormalized: false,
    }),
    recorder_project_asset_id: () => null,
    editor_project_from_asset: async ({ asset_id, assetId }: { asset_id?: number; assetId?: number }) => ({
      projectId: `lib_${asset_id ?? assetId ?? 0}`,
      dir: `/Users/demo/Movies/NexusVL/Recordings/lib_${asset_id ?? assetId ?? 0}`,
    }),
    recorder_project_annotations_get: () => ({ items: [], version: 1, project_id: "rec_1" }),
    recorder_project_annotations_save: async () => "/Users/demo/Movies/NexusVL/projects/rec_1/annotations.json",
    recorder_project_layers_get: () => ({
      version: 1,
      textClipStyles: mockLayersDoc.textClipStyles,
      markers: mockLayersDoc.markers,
      layers: mockLayersDoc.layers,
    }),
    recorder_project_layers_save: async ({
      layers,
      textClipStyles,
      markers,
    }: {
      layers?: unknown[];
      textClipStyles?: unknown;
      markers?: unknown[];
    }) => {
      // Roundtrip: each optional arg only overwrites when actually sent, so
      // None (omitted) preserves what's already stored — mirrors the backend.
      if (Array.isArray(layers)) mockLayersDoc.layers = layers as typeof mockLayersDoc.layers;
      if (textClipStyles && typeof textClipStyles === "object") {
        mockLayersDoc.textClipStyles = textClipStyles as typeof mockLayersDoc.textClipStyles;
      }
      if (Array.isArray(markers)) mockLayersDoc.markers = markers as typeof mockLayersDoc.markers;
      return null;
    },
    // W-070.20: pretend the media has two scene cuts; dedup mirrors the backend.
    recorder_project_scene_markers: async ({ threshold }: { threshold?: number | null }) => {
      const t = threshold ?? 0.4;
      const existing = new Set(
        (mockLayersDoc.markers as { atMs?: number }[]).map((m) => m.atMs ?? -1),
      );
      const cuts = [5000, 12345].filter((ms) => !existing.has(ms));
      void t;
      for (const [i, ms] of cuts.entries()) {
        mockLayersDoc.markers.push({
          id: `mk_scene_${ms}`,
          atMs: ms,
          name: `Scene ${mockLayersDoc.markers.length + i + 1}`,
        } as never);
      }
      return { cuts: [5000, 12345], added: cuts.length, threshold: t };
    },
    // W-073-P7c: project templates — in-memory list mirroring the backend.
    recorder_project_templates_list: () => mockTemplates.list(),
    recorder_project_template_save: async ({ name }: { name?: string }) => {
      const t = mockTemplates.save(String(name ?? "Template"));
      return t;
    },
    recorder_project_template_apply: async ({ templateId, template_id }: { templateId?: string; template_id?: string }) =>
      mockTemplates.apply(String(templateId ?? template_id ?? "")),
    recorder_project_template_delete: async ({ templateId, template_id }: { templateId?: string; template_id?: string }) => {
      mockTemplates.remove(String(templateId ?? template_id ?? ""));
      return null;
    },
    recorder_project_media_import: async ({ path }: { path?: string }) => `media/${String(path ?? "media.mp4").split(/[\\/]/).pop()}`,
    recorder_project_media_relink: async ({ path, oldFile }: { path?: string; oldFile?: string }) => ({
      relinked: 1,
      file: `media/${String(path ?? "media.mp4").split(/[\\/]/).pop()}`,
      oldFile: String(oldFile ?? ""),
    }),
    recorder_project_media_pick: async () => ({
      path: "/Users/demo/Movies/NexusVL/broll.mp4",
      kind: "video",
      durationMs: 4000,
      width: 1920,
      height: 1080,
    }),
    recorder_probe_media: ({ path }: { path?: string } = {}) => {
      const p = String(path ?? "clip.mp4");
      const ext = p.split(".").pop()?.toLowerCase() ?? "mp4";
      const kind = ["png", "jpg", "jpeg", "webp", "gif"].includes(ext) ? "image" : ["mp3", "wav", "aac", "m4a", "flac", "ogg"].includes(ext) ? "audio" : "video";
      return { path: p, kind, durationMs: kind === "image" ? 5000 : 4000, width: 1920, height: 1080 };
    },
    recorder_project_detach_audio: async ({ clipId }: { clipId?: string }) => {
      // Mirror the backend: append a detached audio clip to an audio layer (or
      // create one) so the editor's reload shows the result in the demo.
      const detachedId = `detached-${clipId ?? "mock"}`;
      let src: MockLayer | undefined;
      for (const l of mockLayersDoc.layers) {
        const c = l.clips?.find((x) => x.id === clipId);
        if (c) {
          src = l;
          break;
        }
      }
      const found = src && clipId ? src.clips?.find((x) => x.id === clipId) : undefined;
      let audioLayer = mockLayersDoc.layers.find((l) => l.kind === "audio");
      if (!audioLayer) {
        audioLayer = { id: "trk_audio", kind: "audio", name: "Detached audio", enabled: true, locked: false, opacity: 1, blend: "normal", clips: [] };
        mockLayersDoc.layers.push(audioLayer);
      }
      if (!audioLayer.clips) audioLayer.clips = [];
      audioLayer.clips.push({
        id: detachedId,
        source: { kind: "project", file: "media/screen-audio.m4a" },
        srcInMs: (found?.srcInMs as number) ?? 0,
        srcOutMs: (found?.srcOutMs as number) ?? 4000,
        timelineStartMs: (found?.timelineStartMs as number) ?? 0,
        speed: 1,
        transform: null,
        crop: null,
        volume: 1,
        gainDb: null,
        muted: false,
        fadeInMs: 0,
        fadeOutMs: 0,
      });
      return { file: "media/screen-audio.m4a", clipId: detachedId, layerId: audioLayer.id };
    },
    recorder_project_transcribe: async () => ({ srt: "", vtt: "", lang: "en", cues: 0 }),
    recorder_project_narrate: async () => ({ clips: 3, warnings: [] }),
    // W-070.20 demo: two fake silence ranges + a cut that reports stats.
    recorder_project_silences: () => ({
      ranges: [
        { startMs: 5000, endMs: 8200, durationMs: 3200 },
        { startMs: 30000, endMs: 34500, durationMs: 4500 },
      ],
      cached: false,
      durationMs: 60000,
    }),
    recorder_project_cut_silences: ({ ranges }: { ranges?: { startMs: number; endMs: number }[] }) => ({
      removedMs: (ranges ?? []).reduce((a, r) => a + (r.endMs - r.startMs), 0),
      keptMs: 60000 - (ranges ?? []).reduce((a, r) => a + (r.endMs - r.startMs), 0),
      segments: (ranges?.length ?? 0) + 1,
      clipsDropped: 0,
      clipsSplit: 1,
    }),
    recorder_project_waveform: ({ file }: { file?: string }) => ({
      cached: false,
      peaks: {
        file: String(file ?? "media/vo.wav"),
        blockMs: 250,
        version: 1,
        peaks: Array.from({ length: 120 }, (_, i) => Math.abs(Math.sin(i * 0.7)) * (0.5 + 0.5 * Math.sin(i * 0.13))),
      },
    }),
    recorder_project_filmstrip: ({ items }: { items?: { file: string }[] }) => ({
      items: (items ?? []).map((it) => ({ file: it.file, thumbs: [] })),
    }),
    editor_export_presets: () => [
      { id: "mp4-1080p30-balanced", label: "MP4 1080p30 balanced", description: "1920×1080 @ 30 fps, balanced quality" },
      { id: "mp4-1080p60-high", label: "MP4 1080p60 high", description: "1920×1080 @ 60 fps, high quality" },
    ],
    editor_export: async ({ output_path, outputPath, quality, preset_id, presetId }: { output_path?: string; outputPath?: string; quality?: string; preset_id?: string; presetId?: string }) => {
      await sleep(STILL ? 0 : 1500);
      const out = String(output_path ?? outputPath ?? "/Users/demo/Movies/NexusVL/projects/rec_1/export.mp4");
      return {
        ok: true,
        outputPath: out,
        output_path: out,
        settings: {
          preset_id: String(preset_id ?? presetId ?? "mp4-1080p30-balanced"),
          preset_label: "MP4 1080p30 balanced",
          container: "mp4",
          video_codec: "h264",
          audio_codec: "aac",
          audio_policy: "copy_if_aac_else_aac",
          encoder_preset: "veryfast",
          quality: String(quality ?? "balanced"),
          crf: null,
          bitrate_kbps: null,
          resolution: null,
          fps: null,
          aspect: null,
          layout_template: null,
          encoder_policy: "auto",
          hw_accel: null,
          metadata: null,
          thumbnail: null,
        },
      };
    },
    recorder_export_annotated_many: async ({ paths }: { paths?: string[] }) => {
      await sleep(STILL ? 0 : 1500);
      return { exported: (paths ?? []).length, skipped: 0, errors: [] };
    },
    recorder_delete_many: async ({ paths }: { paths?: string[] }) => {
      await sleep(300);
      return { removed: (paths ?? []).length, errors: [] };
    },
    // W-REC-R0/R1: native capture contract — mock advertises itself as supported.
    recorder_sources: () => ({
      supported: true,
      native: true,
      backend: "windows-wgc",
      hasPermission: true,
      permissions: mockPermissions(),
      sources: [
        { id: "display:0", kind: "display", title: "Demo Display", width: 1920, height: 1080, isPrimary: true, available: true, availability: "available", reason: null },
        { id: "display:1", kind: "display", title: "Demo Display 2", width: 2560, height: 1440, isPrimary: false, available: true, availability: "available", reason: null },
      ],
      devices: [{ deviceId: "cam:0", label: "Demo Camera" }],
      microphones: [{ deviceId: "mic:0", label: "Demo Mic" }],
    }),
    // W-REC-PERM-IMPL: permission preflight/request/settings commands.
    recorder_permissions: () => mockPermissions(),
    recorder_request_screen_permission: () => mockPermissions(),
    recorder_request_microphone_permission: () => mockPermissions(),
    recorder_open_screen_recording_settings: async () => ({ ok: true }),
    recorder_open_microphone_settings: async () => ({ ok: true }),
    recorder_open_camera_settings: async () => ({ ok: true }),
    recorder_relaunch: async () => ({ ok: false }),
    recorder_config: ({ spec }: { spec?: Record<string, unknown> }) => ({
      ok: true,
      schemaVersion: spec?.schemaVersion ?? 1,
      config: {
        sourceId: spec?.sourceId ?? spec?.display ?? "",
        crop: spec?.area ?? null,
        fps: spec?.fps ?? 0,
        showCursor: true,
        systemAudio: spec?.systemAudio ?? false,
        microphone: spec?.audio ?? false,
        micDeviceId: spec?.audio ? (spec?.micDeviceId ?? null) : null,
        quality: spec?.quality ?? null,
      },
    }),
    add_job: ({ req }) => {
      const id = state.nextId++;

      const manual = !req.from_sniff;
      const pris = [...state.jobs.values()].map((x) => x.pri);
      const running = active().filter((j) => j.state === "run" && !j.boost).length;
      const fmt = req.audio_only
        ? `${req.format || "MP3"} · Audio only`
        : req.quality
          ? `${req.format || "MP4"} · ${req.quality}`
          : `${req.format === "Keep original format" ? "Original format" : req.format || "MP4"} · Highest quality`;
      const j = job({
        id,
        title: bare(req.url),
        url: req.url,
        phase: "probe",
        state: manual || running < state.settings.concurrency ? "run" : "queue",
        boost: manual,
        fmt,
        audio: !!req.audio_only,
        pri: manual ? Math.min(0, ...pris) - 1 : Math.max(0, ...pris) + 1,
      });
      if (j.state === "run") {
        probeStart.set(id, Date.now());
        log(j, "Getting video info");
      }
      state.jobs.set(id, j);
      send(j);
      return copy(j);
    },
    job_action: ({ id, action }) => {
      const j = find(id);
      switch (action) {
        case "toggle":
          return core.job_action({ id, action: j.state === "pause" ? "resume" : "pause" }, ctx);
        case "stop":

          if (!(j.rec && j.state === "run" && j.phase === "dl" && !j.rec.until)) throw new Error("Only a live stream that's being recorded can use “Stop and save”");
          j.rec = { ...j.rec, stopping: true, until: Date.now() };
          j.phase = "merge";
          j.speed = 0;
          log(j, "Recording stopped. Saving what was recorded");
          setTimeout(() => {
            if (!state.jobs.has(j.id)) return;
            const secs = (Date.now() - (j.rec?.since ?? Date.now())) / 1000;
            j.rec = { ...j.rec!, stopping: undefined, secs };
            j.size = j.got;
            j.dur = `${Math.floor(secs / 60)}:${String(Math.floor(secs % 60)).padStart(2, "0")}`;
            finish(j);
          }, STILL ? 0 : 1500);
          break;
        case "pause":
          if (j.rec && j.state === "run") throw new Error("A live recording can't be paused. Click “Stop and save” to put what's been recorded in your Library, or click “Cancel”");
          if (j.state === "run" || j.state === "queue") {
            j.state = "pause";
            j.speed = 0;
            log(j, "Paused");
          }
          break;
        case "resume":
          if (j.state === "pause") {
            j.state = "queue";
            log(j, "Keep downloading");
            send(j);
            schedule();
            return;
          }
          break;
        case "now":
          j.state = "run";
          j.boost = true;
          if (!j.size) {
            j.phase = "probe";
            probeStart.set(j.id, Date.now());
          }
          log(j, "Starting right away, no queue");
          break;
        case "up":
        case "down": {
          const list = active();
          const i = list.findIndex((x) => x.id === id);
          const k = action === "up" ? i - 1 : i + 1;
          if (i < 0 || k < 0 || k >= list.length) return;
          const o = list[k];
          [j.pri, o.pri] = [o.pri, j.pri];
          send(o);
          break;
        }
        case "cancel":
        case "remove":
          drop(id);
          return;
        case "retry":
          j.state = "run";
          j.phase = "probe";
          j.fail = undefined;
          j.err = undefined;
          probeStart.set(j.id, Date.now());
          log(j, "Retrying: Reading video info");
          break;
        case "segretry":
          if (j.segs) j.segs = j.segs.map((s) => (s === 4 ? 1 : s)) as SegState[];
          break;
        case "pickgo":
          if (j.phase === "pick") startDl(j);
          break;
      }
      send(j);
    },
    set_variant: ({ id, idx }) => {
      const j = find(id);
      j.vIdx = idx;
      send(j);
    },
    pause_all: () => active().forEach((j) => core.job_action({ id: j.id, action: "pause" }, ctx)),
    resume_all: () => active().forEach((j) => core.job_action({ id: j.id, action: "resume" }, ctx)),

    choose_entries: ({ id, ids }) => {
      const j = find(id);
      const all = (ids as string[]).includes("all");
      const picked = (j.entries ?? []).filter((e: Entry) => all || (ids as string[]).includes(e.id));
      drop(id);
      return picked.map((e) => core.add_job({ req: { url: e.url || j.url } }, ctx));
    },

    login_open: ({ jobId, site, url, kind }) => {
      const j = jobId != null ? state.jobs.get(jobId) : undefined;
      const key: string = site ?? SITE_OF(j?.url ?? url ?? "") ?? `host:${bare(j?.url ?? url ?? "example.com").split("/")[0]}`;
      const name = SITE_NAME[key] ?? key.replace(/^host:/, "");
      const k: "login" | "verify" = key === "youtube" ? "login" : kind === "verify" ? "verify" : "login";
      const jobs = [...state.jobs.values()].filter((x) => x.state === "failed" && (x.fail?.action === "login" || x.fail?.action === "verify") && SITE_OF(x.url) === key).map((x) => x.id);
      if (jobId != null && !jobs.includes(jobId)) jobs.unshift(jobId);
      if (loginCur) emit({ type: "login", state: "closed", site: loginCur.site, name: loginCur.name, kind: loginCur.kind, jobs: loginCur.jobs, retried: 0 });
      const cur = { site: key, name, kind: k, jobs };
      loginCur = cur;
      emit({ type: "login", state: "open", ...cur, retried: 0 });
      if (!STILL)
        setTimeout(() => {
          if (loginCur !== cur) return;
          loginCur = null;
          for (const id of jobs) core.job_action({ id, action: "retry" }, ctx);
          const row = loginRows.find((r) => r.site === key);
          if (row) Object.assign(row, { state: k === "verify" ? "verified" : "in", at: Date.now() });
          emit({ type: "login", state: "done", ...cur, retried: jobs.length, how: k });
        }, 3000);
      return { site: key, name, kind: k, waiting: jobs.length, url: url ?? j?.url ?? "" };
    },
    login_close: ({ jobId }) => {
      if (!loginCur || (jobId != null && !loginCur.jobs.includes(jobId))) return;
      emit({ type: "login", state: "closed", ...loginCur, retried: 0 });
      loginCur = null;
    },
    login_sites: () => loginRows.map((r) => ({ ...r })),
    login_logout: ({ site }) => {
      const row = loginRows.find((r) => r.site === site);
      if (row) Object.assign(row, { state: "out", at: null, note: row.gain });
      return { site, removed: 7 };
    },
    login_bar_state: () => ({ ...demoBar(), lang: q.get("lang") || "en" }),
    login_done: () => undefined,
    login_cancel: () => undefined,

    engine_status: () => ({
      version: "2026.10.26",
      source: "bundled",
      bundled: "2026.10.26",
      autoUpdate: state.settings.autoUpdate,
      checking: false,
      active: null,
      latest: "2026.10.26",
      lastCheck: T0 - 47 * MIN,
      lastResult: "Already up to date",
      bad: [],
      log: [],
      jsRuntime: { kind: "deno", path: "/Applications/NexusVL.app/Contents/MacOS/deno", source: "bundled" },
    }),
    engine_update: async () => {
      await sleep(STILL ? 0 : 1200);
      return { result: "latest", message: "Already up to date", current: "2026.10.26", latest: "2026.10.26", active: null, steps: [] };
    },
    proxy_status: () => {
      const mode = state.settings.proxyMode ?? "system";
      const sysp = { http: "127.0.0.1:6152", https: "127.0.0.1:6152", socks: "127.0.0.1:6153", exceptions: ["127.0.0.1", "localhost", "*.local"], pac: false };
      const use = mode === "none" ? null : mode === "manual" ? state.settings.proxyUrl || null : "http://127.0.0.1:6152";
      return { mode, http: use, https: use, noProxy: ["localhost", ".local"], pac: false, system: sysp, aria2: true };
    },
    take_sniffed: ({ url }) => {
      state.sniffed = state.sniffed.filter((s) => s.url !== url);
    },
    library_count: () => state.libraryCount,

    deps_status: () => [
      { key: "ytdlp", ok: true, version: "2026.10.26" },
      { key: "ffmpeg", ok: true, version: "8.0.1" },
      { key: "aria2", ok: true, version: "aria2 version 1.37.0" },
      { key: "deno", ok: true, version: "deno 2.9.8 (stable, release, aarch64-apple-darwin)", source: "bundled" },

      TOUR ? { key: "whisper", ok: true, version: "1.2.0", models: ["small"] } : { key: "whisper", ok: false, models: [] },
    ],
    install_whisper: async () => {
      const id = 900 + state.tasks.size;
      const steps = [
        [6, "Downloading components", 140],
        [28, "Downloading components", 96],
        [52, "Downloading \"Balanced\" model", 60],
        [78, "Downloading \"Balanced\" model", 24],
        [96, "Checking", 4],
        [100, "Installed", 0],
      ] as const;
      for (const [pct, note, eta] of steps) {
        const t: TaskStatus = { id, kind: "setup", title: "Speech to text", pct, st: pct < 100 ? "run" : "ok", note, eta };
        state.tasks.set(id, t);
        emit({ type: "task", task: t });
        await sleep(STILL ? 0 : 900);
      }
      return { model: state.settings.whisperModel };
    },
    save_dir_label: () => state.settings.saveDir || "Movies › NexusVL",
    choose_save_dir: () => {
      state.settings.saveDir = "/Users/demo/Movies/NexusVL Media";
      emit({ type: "settings", settings: { ...state.settings } });
      return state.settings.saveDir;
    },
    read_clipboard: () => "https://www.youtube.com/watch?v=aqz-KE-bpKQ",

    clip_check: () => {
      if (!q.has("clip") || clipAsked) return;
      clipAsked = true;
      setTimeout(() => emit({ type: "clipboard", url: "https://www.youtube.com/watch?v=eRsGyueVLvQ" }), 0);
    },
    set_presets: ({ presets }) => {
      state.presets = presets;
    },
    copy_text: () => undefined,
    reveal: () => undefined,
    open_url: () => undefined,
    open_path: () => undefined,
    site_open: () => "http://127.0.0.1:50000/__nexusvl/enter?t=0&to=%2F",

    site_project_dir: ({ id }) => (Number(id) === 130 ? "/Users/demo/Documents/NexusVL/Durian Open Movie 2026-11-25/project" : null),

    site_snapshot: ({ id }) => (Number(id) === 130 && !q.has("nosnap") ? "/Users/demo/Documents/NexusVL/Durian Open Movie 2026-11-25/snapshots/p01.html" : null),
    site_open_project: () => "http://127.0.0.1:50000/__nexusvl/enter?t=0&to=%2F__nexusvl%2Fproject%2F",
    js_log: () => undefined,
    window_ctl: () => undefined,
  };

  const tables = [core, libraryHandlers, categoryHandlers, agentHandlers, extensionHandlers, remoteHandlers, updateHandlers];


  if (q.has("wait")) setTimeout(() => void core.login_open({ jobId: 27, kind: "login" }, ctx), STILL ? 400 : 1200);

  if (q.has("subs"))
    setTimeout(() => {
      const src = "https://www.youtube.com/watch?v=aqz-KE-bpKQ";
      const list: TaskStatus[] = [
        { id: 950, kind: "subs", title: "Big Buck Bunny 60fps 4K - Official Blender Foundation Short Film", pct: 5, st: "run", src },
        { id: 951, kind: "subs", title: "Big Buck Bunny 60fps 4K - Official Blender Foundation Short Film", pct: 100, st: "ok", src, result: { path: "/Users/demo/Movies/NexusVL/Big Buck Bunny.en.srt", file: "Big Buck Bunny.en.srt", lang: "en", cues: 112, assetId: 3 } },
        { id: 952, kind: "subs", title: "Sintel - Open Movie by Blender Foundation", pct: 5, st: "err", src: "https://www.youtube.com/watch?v=eRsGyueVLvQ", err: "The site temporarily blocked subtitle downloads because of too many requests. Try again later." },
      ];
      for (const t of list) {
        state.tasks.set(t.id, t);
        emit({ type: "task", task: t });
      }
    }, STILL ? 300 : 900);
  if (q.has("notice"))
    setTimeout(
      () =>
        emit({
          type: "notice",
          key: "youtube_login",
          title: "Used your YouTube sign-in this time",
          text: "This video needs sign-in. Your sign-in is only used for age-restricted or members-only videos, or when YouTube asks you to confirm you're not a bot. Downloading a lot with your account may get it restricted by YouTube.",
        }),
      STILL ? 400 : 1200,
    );

  return {
    async invoke(cmd: string, args: Record<string, unknown> = {}) {
      await sleep(30);
      const h = tables.find((t) => cmd in t)?.[cmd];
      if (!h) throw new Error(`The demo backend does not support this command: ${cmd}`);
      try {
        return loc(await h(args, ctx));
      } catch (e) {

        throw e instanceof Error ? Object.assign(new Error(loc(e.message)), loc({ ...e })) : loc(e);
      }
    },
    listen(fn: (ev: NexusVLEvent) => void) {
      subs.add(fn);
      return () => {
        subs.delete(fn);
      };
    },
    listenComfy(fn: (ev: ComfyEvent) => void) {
      comfySubs.add(fn);
      return () => {
        comfySubs.delete(fn);
      };
    },
  };
}
