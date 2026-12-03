

//



//






import type { Asset, SubInfo, Track } from "@/pages/library/model";
import type { MockCtx, MockHandler } from "./mock";
import { catFilter, decorate } from "./mock-categories";

const qs = new URLSearchParams(location.search);
const EMPTY = qs.get("mock") === "empty";
const WHISPER = qs.has("whisper");
const FAIL = qs.has("fail");
const T0 = Date.now();
const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

type Img = MockCtx["img"];
type Seed = Partial<Asset> & Pick<Asset, "id" | "type" | "title" | "src" | "fmt" | "path"> & { ago: number; transcript?: string; hasAudio?: boolean };



function humanSize(b: number): string {
  if (b >= 1e9) return (b / 1e9).toFixed(2) + " GB";
  if (b >= 1e6) return Math.round(b / 1e6) + " MB";
  if (b >= 1e3) return Math.round(b / 1e3) + " KB";
  return b + " B";
}
function clock(s?: number | null): string {
  if (!s || s <= 0) return "";
  const r = Math.round(s);
  const h = Math.floor(r / 3600),
    m = Math.floor((r % 3600) / 60),
    x = String(r % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${x}` : `${m}:${x}`;
}

function when(ms: number): string {
  const d = new Date(ms);
  const today = new Date();
  today.setHours(0, 0, 0, 0);
  const days = Math.max(0, Math.ceil((today.getTime() - new Date(d).setHours(0, 0, 0, 0)) / DAY));
  const hm = d.toTimeString().slice(0, 5);
  if (days <= 0) return Date.now() - ms < MIN ? "just now" : `today ${hm}`;
  if (days === 1) return `yesterday ${hm}`;
  return `${days} days ago`;
}

const transcripts = new Map<number, string>();
const silent = new Set<number>();

function make(s: Seed): Asset {
  const created = T0 - s.ago;
  if (s.transcript) transcripts.set(s.id, s.transcript);
  if (s.hasAudio === false) silent.add(s.id);
  const w = s.width ?? null,
    h = s.height ?? null;
  return {
    id: s.id,
    type: s.type,
    title: s.title,
    desc: s.desc ?? "",
    url: s.url ?? "",
    page: s.page ?? "",
    src: s.src,
    uploader: s.uploader ?? "",
    path: s.path,
    fmt: s.fmt,
    width: w,
    height: h,
    durS: s.durS ?? null,
    bytes: s.bytes ?? 0,
    thumb: s.thumb ?? null,
    tags: s.tags ?? [],
    created_at: created,
    parent_id: s.parent_id ?? null,
    has_transcript: !!s.transcript,
    res: w && h ? `${w}×${h}` : "—",
    dur: clock(s.durS),
    size: humanSize(s.bytes ?? 0),
    when: when(created),
    day: Math.floor((T0 - created) / DAY),
    exists: s.exists ?? true,
    isRecording: s.isRecording,
  };
}

const MOV = "/Users/demo/Movies/NexusVL/";
const MUS = "/Users/demo/Music/NexusVL/";
const PIC = "/Users/demo/Pictures/NexusVL/";
const DOC = "/Users/demo/Documents/NexusVL/";


function handmade(img: Img): Seed[] {
  return [
    {
      id: 128,
      type: "video",
      title: "Big Buck Bunny · 60fps 4K",
      desc: "A big rabbit and three mischievous rodents. A 2008 open movie by the Blender Foundation.",
      page: "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
      url: "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
      src: "YouTube",
      uploader: "Blender",
      path: MOV + "Big Buck Bunny 60fps 4K.mp4",
      fmt: "MP4",
      width: 3840,
      height: 2160,
      durS: 634,
      bytes: 640e6,
      thumb: img.bbb,
      tags: ["Short Film", "Animation"],
      ago: 2 * MIN,
      transcript: "rabbit squirrel butterfly forest good morning",
    },
    {
      id: 127,
      type: "video",
      title: "Sintel · Trailer",
      url: "https://download.blender.org/durian/trailer/sintel_trailer-1080p.mp4",
      src: "blender.org",
      path: MOV + "sintel_trailer-1080p.mp4",
      fmt: "MP4",
      width: 1920,
      height: 818,
      durS: 52,
      bytes: 48e6,
      thumb: img.sintel3,
      tags: ["Trailer"],
      ago: 41 * MIN,
    },
    {
      id: 126,
      type: "video",
      title: "Clip of Tears of Steel · 4K",
      url: "https://mango.blender.org/tos/4k/master.m3u8",
      page: "https://mango.blender.org/",
      src: "blender.org",
      path: MOV + "Tears of Steel 4K.mp4",
      fmt: "MP4",
      width: 3840,
      height: 1714,
      durS: 192,
      bytes: 412e6,
      thumb: img.tos5,
      tags: ["Sci-Fi"],
      ago: 3 * HOUR,
    },
    {
      id: 125,
      type: "audio",
      title: "Elephants Dream · Soundtrack",
      page: "https://www.youtube.com/watch?v=TLkA0RELQ1g",
      url: "https://www.youtube.com/watch?v=TLkA0RELQ1g",
      src: "YouTube",
      path: MUS + "Elephants Dream.mp3",
      fmt: "MP3",
      durS: 654,
      bytes: 11e6,
      tags: ["Score"],
      ago: 26 * HOUR,
    },
    {
      id: 124,
      type: "video",
      title: "Sintel · Full Short Film",
      desc: "A young girl named Sintel searches for her baby dragon in the freezing highlands. A 2010 open movie by the Blender Foundation.",
      page: "https://www.bilibili.com/video/BV1qJ411m7Sg",
      url: "https://www.bilibili.com/video/BV1qJ411m7Sg",
      src: "Bilibili",
      uploader: "Blender Foundation",
      path: MOV + "Sintel Full Short Film.mp4",
      fmt: "MP4",
      width: 1920,
      height: 818,
      durS: 888,
      bytes: 312e6,
      thumb: img.sintel1,
      tags: ["Short Film"],
      ago: 27 * HOUR,
      transcript: "baby dragon snowy mountain guard have you seen a dragon",
    },
    {
      id: 123,
      type: "audio",
      title: "Sintel · Soundtrack",
      page: "https://www.bilibili.com/video/BV1qJ411m7Sg",
      url: "https://www.bilibili.com/video/BV1qJ411m7Sg",
      src: "Bilibili",
      path: MUS + "Sintel Soundtrack.mp3",
      fmt: "MP3",
      durS: 888,
      bytes: 34e6,
      tags: ["Score"],
      ago: 27 * HOUR + 4 * MIN,
    },
    {
      id: 122,
      type: "video",
      title: "Tears of Steel · Full Film",
      desc: "A group of scientists and warriors in Amsterdam try to reclaim the past. A 2012 open movie by the Blender Foundation.",
      url: "https://mango.blender.org/tos/master.m3u8",
      page: "https://mango.blender.org/",
      src: "blender.org",
      path: MOV + "Tears of Steel Full Film.mp4",
      fmt: "MP4",
      width: 1920,
      height: 800,
      durS: 734,
      bytes: 420e6,
      thumb: img.tos1,
      tags: ["Sci-Fi"],
      ago: 28 * HOUR,
    },
    {
      id: 121,
      type: "video",
      title: "Elephants Dream · Clip 1",
      page: "https://x.com/BlenderFoundation/status/1856200118852337664",
      url: "https://video.twimg.com/ext_tw_video/1856200118852337664/pu/vid/1280x720/ed1.mp4",
      src: "X",
      uploader: "Blender",
      path: MOV + "Elephants Dream Clip 1.mp4",
      fmt: "MP4",
      width: 1280,
      height: 720,
      durS: 30,
      bytes: 8.4e6,
      thumb: img.edEmo,
      ago: 2 * DAY + 2 * HOUR,
    },
    {
      id: 120,
      type: "video",
      title: "Elephants Dream · Clip 2",
      page: "https://x.com/BlenderFoundation/status/1856200118852337664",
      url: "https://video.twimg.com/ext_tw_video/1856200118852337664/pu/vid/1280x720/ed2.mp4",
      src: "X",
      uploader: "Blender",
      path: MOV + "Elephants Dream Clip 2.mp4",
      fmt: "MP4",
      width: 1280,
      height: 720,
      durS: 78,
      bytes: 21e6,
      thumb: img.edPlat,
      ago: 2 * DAY + 2 * HOUR + MIN,
    },

    {
      id: 129,
      type: "page",
      title: "Sintel · Durian Open Movie",
      desc: "Sintel is an independently produced short film, made with free and open source software.",
      url: "https://durian.blender.org/",
      page: "https://durian.blender.org/",
      src: "blender.org",
      path: DOC + "Sintel · Durian Open Movie.html",
      fmt: "HTML",
      bytes: 3.4e6,
      thumb: img.webSintel,
      ago: 2 * DAY + 3 * HOUR,
    },

    {
      id: 130,
      type: "site",
      title: "Durian Open Movie",
      desc: "Sintel is an independently produced short film, made with free and open source software.",
      url: "https://durian.blender.org/",
      page: "https://durian.blender.org/",
      src: "blender.org",
      path: DOC + "Durian Open Movie 2026-11-25",
      fmt: "6",
      bytes: 48e6,
      thumb: img.webSintel,
      ago: 3 * DAY + 5 * HOUR,
    },
    {
      id: 119,
      type: "image",
      title: "Tears_of_Steel_frame_05",
      url: "https://mango.blender.org/wp-content/gallery/4k-renders/05_thom_robot.jpg",
      page: "https://mango.blender.org/production/4k-renders/",
      src: "blender.org",
      path: PIC + "Tears_of_Steel_frame_05.jpg",
      fmt: "JPG",
      width: 960,
      height: 400,
      bytes: 182e3,
      thumb: img.tos5,
      ago: 2 * DAY + 4 * HOUR,
    },
    {
      id: 118,
      type: "image",
      title: "Elephants_Dream_platform",
      url: "https://orange.blender.org/wp-content/uploads/platform.jpg",
      src: "blender.org",
      path: PIC + "Elephants_Dream_platform.jpg",
      fmt: "JPG",
      width: 960,
      height: 540,
      bytes: 204e3,
      thumb: img.edPlat,
      tags: ["Reference"],
      ago: 3 * DAY,
    },
    {
      id: 117,
      type: "video",
      title: "Big Buck Bunny · Trailer",
      page: "https://www.youtube.com/watch?v=YE7VzlLtp-4",
      url: "https://www.youtube.com/watch?v=YE7VzlLtp-4",
      src: "YouTube",
      path: "/Users/demo/Desktop/Big Buck Bunny Trailer.mp4",
      fmt: "MP4",
      width: 1280,
      height: 720,
      durS: 33,
      bytes: 9.8e6,
      thumb: img.bbb,
      ago: 4 * DAY,
      exists: false,
    },
    {
      id: 116,
      type: "image",
      title: "Sintel_poster",
      url: "https://durian.blender.org/wp-content/uploads/2010/06/poster.jpg",
      page: "https://durian.blender.org/",
      src: "blender.org",
      path: PIC + "Sintel_poster.jpg",
      fmt: "JPG",
      width: 1240,
      height: 1754,
      bytes: 1.2e6,
      thumb: null,
      ago: 4 * DAY + HOUR,
      exists: false,
    },
    {
      id: 115,
      type: "video",
      title: "Clip of Big Buck Bunny 60fps 4K",
      page: "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
      url: "https://www.youtube.com/watch?v=aqz-KE-bpKQ",
      src: "YouTube",
      path: MOV + "Big Buck Bunny 60fps 4K Clip.mp4",
      fmt: "MP4",
      width: 3840,
      height: 2160,
      durS: 12,
      bytes: 18e6,
      thumb: img.bbb,
      tags: ["Short Film", "Animation"],
      parent_id: 128,
      ago: 5 * DAY,
    },
    {
      id: 114,
      type: "video",
      title: "Tears of Steel Full Film",
      url: "https://mango.blender.org/tos/master.m3u8",
      page: "https://mango.blender.org/",
      src: "blender.org",
      path: MOV + "Tears of Steel Full Film.mov",
      fmt: "MOV",
      width: 1920,
      height: 800,
      durS: 734,
      bytes: 9.6e9,
      thumb: img.tos1,
      tags: ["Sci-Fi"],
      parent_id: 122,
      ago: 5 * DAY + 2 * HOUR,
    },
    {
      id: 113,
      type: "audio",
      title: "How Open Movies Are Made · Podcast",
      desc: "Directors and artists at Blender Studio discuss how open movies are made.",
      page: "https://www.youtube.com/watch?v=WhWc3b3KhnY",
      url: "https://www.youtube.com/watch?v=WhWc3b3KhnY",
      src: "YouTube",
      path: MUS + "How Open Movies Are Made.m4a",
      fmt: "M4A",
      durS: 2712,
      bytes: 41e6,
      tags: ["Podcast"],
      ago: 6 * DAY,
      transcript: "open movie rendering storyboard budget community",
    },
    {
      id: 112,
      type: "subtitle",
      title: "Sintel Full Short Film.zh",
      page: "https://www.bilibili.com/video/BV1qJ411m7Sg",
      src: "Bilibili",
      path: MOV + "Sintel Full Short Film.zh.srt",
      fmt: "SRT",
      bytes: 18e3,
      parent_id: 124,
      ago: 6 * DAY + HOUR,
    },
    {
      id: 111,
      type: "video",
      title: "City Night Timelapse",
      src: "Local",
      path: "/Users/demo/Movies/Timelapse/City Night Timelapse.mov",
      fmt: "MOV",
      width: 3840,
      height: 2160,
      durS: 46,
      bytes: 1.1e9,
      thumb: img.tos1,
      ago: 7 * DAY,
      hasAudio: false,
    },
    // M4: screen recordings — stay type "video" with the backend's isRecording flag.
    {
      id: 110,
      type: "video",
      title: "Capptivo Demo",
      src: "Capptivo",
      path: MOV + "Capptivo Demo.mp4",
      fmt: "MP4",
      width: 1920,
      height: 1080,
      durS: 84,
      bytes: 18_400_000,
      thumb: img.sintel1,
      ago: 3 * HOUR,
      isRecording: true,
    },
    {
      id: 109,
      type: "video",
      title: "Bug report walkthrough",
      src: "Capptivo",
      path: MOV + "Bug report walkthrough.mp4",
      fmt: "MP4",
      width: 2560,
      height: 1440,
      durS: 212,
      bytes: 45_800_000,
      thumb: img.tos1,
      ago: 2 * DAY,
      isRecording: true,
    },
    {
      id: 108,
      type: "video",
      title: "Sprint demo",
      src: "Capptivo",
      path: MOV + "Sprint demo.mp4",
      fmt: "MP4",
      width: 1920,
      height: 1080,
      durS: 631,
      bytes: 132_000_000,
      thumb: img.bbb,
      ago: 6 * DAY,
      isRecording: true,
    },
  ];
}


function generated(img: Img, from: number): Seed[] {
  const T: { t: string; type: Asset["type"]; src: string; fmt: string; thumb?: keyof Img; dur?: number; w?: number; h?: number; page?: string; tags?: string[] }[] = [
    { t: "Big Buck Bunny · Shot", type: "video", src: "YouTube", fmt: "MP4", thumb: "bbb", dur: 18, w: 1920, h: 1080, page: "https://www.youtube.com/watch?v=aqz-KE-bpKQ", tags: ["Animation"] },
    { t: "Sintel · Shot", type: "video", src: "Bilibili", fmt: "MP4", thumb: "sintel1", dur: 24, w: 1920, h: 818, page: "https://www.bilibili.com/video/BV1qJ411m7Sg" },
    { t: "Tears of Steel · Shot", type: "video", src: "blender.org", fmt: "MP4", thumb: "tos1", dur: 31, w: 1920, h: 800 },
    { t: "Elephants Dream · Shot", type: "video", src: "X", fmt: "MP4", thumb: "edEmo", dur: 15, w: 1280, h: 720, page: "https://x.com/BlenderFoundation/status/1856200118852337664" },
    { t: "Ambient sound · track", type: "audio", src: "archive.org", fmt: "MP3", dur: 182, page: "https://archive.org/details/ambient" },
    { t: "Still ", type: "image", src: "blender.org", fmt: "JPG", thumb: "tos5", w: 960, h: 400 },
    { t: "Sintel · Trailer Shot", type: "video", src: "YouTube", fmt: "WEBM", thumb: "sintel3", dur: 9, w: 1280, h: 545, page: "https://www.youtube.com/watch?v=eRsGyueVLvQ", tags: ["Trailer"] },
    { t: "Elephants Dream · Scene", type: "image", src: "blender.org", fmt: "PNG", thumb: "edPlat", w: 960, h: 540 },
  ];
  const out: Seed[] = [];
  for (let id = from, k = 0; id >= 1; id--, k++) {
    const x = T[k % T.length];
    const n = Math.floor(k / T.length) + 1;
    const title = x.type === "image" ? `${x.t}${String(n).padStart(2, "0")}` : x.type === "audio" ? `${x.t} ${n}` : `${x.t} ${n}`;
    const dir = x.type === "audio" ? MUS : x.type === "image" ? PIC : MOV;
    out.push({
      id,
      type: x.type,
      title,
      src: x.src,
      fmt: x.fmt,
      page: x.page ?? "",
      url: x.page ?? `https://${x.src}/media/${id}`,
      path: `${dir}${title}.${x.fmt.toLowerCase()}`,
      width: x.w,
      height: x.h,
      durS: x.dur ? x.dur + (k % 7) * 3 : null,
      bytes: x.type === "image" ? 150e3 + (k % 5) * 40e3 : x.type === "audio" ? 3e6 + (k % 4) * 1e6 : 12e6 + (k % 9) * 6e6,
      thumb: x.thumb ? img[x.thumb] : null,
      tags: x.tags ?? [],
      ago: 8 * DAY + k * 9 * HOUR,
    });
  }
  return out;
}



let db: Map<number, Asset> | null = null;
const gone = new Set<number>();
const SITE_NAME: Record<string, string> = { youtube: "YouTube", bilibili: "Bilibili", x: "X", tiktok: "TikTok", douyin: "Douyin", instagram: "Instagram" };

const copy0 = (a: Asset): Asset => ({ ...a, tags: [...a.tags] });


export function libOf(ctx: MockCtx): Map<number, Asset> {
  return lib(ctx);
}

function lib(ctx: MockCtx): Map<number, Asset> {
  if (!db) {
    db = new Map();
    if (!EMPTY) {
      const hand = handmade(ctx.img);
      const low = Math.min(...hand.map((s) => s.id));
      for (const s of [...hand, ...generated(ctx.img, low - 1)]) db.set(s.id, make(s));
    }
  }

  for (const j of ctx.state.jobs.values()) {
    if (j.state !== "done" || j.assetId == null || db.has(j.assetId) || gone.has(j.assetId)) continue;
    const isAudio = j.audio;
    db.set(
      j.assetId,
      make({
        id: j.assetId,
        type: isAudio ? "audio" : "video",
        title: j.title,
        url: j.url,
        page: j.plat ? j.url : "",
        src: j.plat ? (SITE_NAME[j.plat] ?? j.plat) : j.src.split("/")[0].replace(/^www\./, ""),
        path: j.path ?? MOV + j.title + ".mp4",
        fmt: isAudio ? "MP3" : "MP4",
        width: isAudio ? null : 1920,
        height: isAudio ? null : 1080,
        durS: parseClock(j.dur),
        bytes: j.size * 1e6,
        thumb: isAudio ? null : (j.thumb ?? null),
        ago: T0 - (j.doneAt ?? Date.now()),
      }),
    );
  }
  return db;
}

function parseClock(s?: string): number | null {
  if (!s) return null;
  const p = s.split(":").map(Number);
  if (p.some((x) => !isFinite(x))) return null;
  return p.reduce((a, b) => a * 60 + b, 0);
}

function matches(a: Asset, text: string): boolean {
  const t = text.toLowerCase();
  const hay = [a.title, a.desc, a.src, ...a.tags, transcripts.get(a.id) ?? ""].join("\n").toLowerCase();
  return hay.includes(t);
}

function counted(L: string[]): [string, number][] {
  const m = new Map<string, number>();
  for (const x of L) if (x) m.set(x, (m.get(x) ?? 0) + 1);
  return [...m.entries()].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
}


const copy = (a: Asset): Asset => decorate({ ...a, tags: [...a.tags] });

function need(ctx: MockCtx, id: number): Asset {
  const a = lib(ctx).get(Number(id));
  if (!a) throw new Error("Item not found");
  return a;
}
function needFile(ctx: MockCtx, id: number): Asset {
  const a = need(ctx, id);
  if (!a.exists) throw new Error(`File no longer exists: ${a.path}`);
  return a;
}



let taskSeq = 500;


const live = new Map<number, boolean>();

export const liveStart = (id: number) => void live.set(id, false);
export const liveEnd = (id: number) => void live.delete(id);

export const liveCancelled = (id: number) => live.get(id) === true && live.delete(id);



async function runTask(ctx: MockCtx, kind: string, title: string, assetId: number | undefined, ms: number, fail?: string): Promise<void> {
  const id = ++taskSeq;
  const send = (pct: number, st: "run" | "ok" | "err" | "cancel", err?: string) => {
    const t = { id, kind, title, assetId, pct, st, err };
    ctx.state.tasks.set(id, t);
    ctx.emit({ type: "task", task: t });
  };
  send(0, "run");
  liveStart(id);
  const steps = ctx.still ? 1 : Math.max(4, Math.round(ms / 250));
  let last = 0;
  for (let i = 1; i <= steps; i++) {
    await sleep(ctx.still ? 0 : ms / steps);
    if (liveCancelled(id)) {
      send(last, "cancel", "CANCELLED");
      throw new Error("CANCELLED");
    }
    const pct = Math.min(100, Math.round((i / steps) * 1000) / 10);
    last = pct;
    if (FAIL && pct >= 55) {
      const e = fail ?? "ffmpeg error: Conversion failed!";
      liveEnd(id);
      send(pct, "err", e);
      throw new Error(e);
    }
    if (pct >= 100) liveEnd(id);
    send(pct, pct >= 100 ? "ok" : "run");
  }
}


function addChild(ctx: MockCtx, parent: Asset, patch: Partial<Asset> & Pick<Asset, "path" | "fmt" | "type">): number {
  const id = ++ctx.state.libraryCount;
  const stem = patch.path.split("/").pop()!.replace(/\.[^.]+$/, "");
  const a = make({
    ...parent,
    ...patch,
    id,
    title: patch.title ?? stem,
    parent_id: parent.id,
    exists: true,
    ago: T0 - Date.now(),
    tags: [...parent.tags],
  } as Seed);
  lib(ctx).set(id, a);
  ctx.emit({ type: "library" });
  return id;
}

const EXT: Record<string, string> = { "prores 422": "mov", mov: "mov", mp4: "mp4", webm: "webm", mp3: "mp3", aac: "m4a", flac: "flac", wav: "wav", png: "png", webp: "webp", avif: "avif", jpg: "jpg" };


function peaks(id: number, n: number, speech: boolean): number[] {
  let s = id * 9301 + 49297;
  const rnd = () => ((s = (s * 9301 + 49297) % 233280) / 233280);
  const out: number[] = [];
  for (let i = 0; i < n; i++) {
    const x = i / n;
    const env = speech ? 0.55 + 0.25 * Math.sin(x * 23 + id) : 0.35 + 0.45 * Math.sin(x * Math.PI) * (0.8 + 0.2 * Math.sin(x * 9 + id));
    const gap = speech && rnd() < 0.12 ? 0.15 : 1;
    out.push(Math.max(0.04, Math.min(1, env * gap * (0.55 + 0.45 * rnd()))));
  }
  return out;
}

const YT_TRACKS: Track[] = [
  { code: "en", name: "English", auto: false },
  { code: "zh-Hans", name: "Chinese (Simplified)", auto: false },
  { code: "en-orig", name: "English (auto-generated)", auto: true },
];
const BILI_TRACKS: Track[] = [{ code: "ai-zh", name: "Chinese (auto-generated)", auto: true }];

const CUES: [string, string][] = [
  ["0:00", "(Wind blowing)"],
  ["0:07", "Hello? Is anyone there?"],
  ["0:12", "I'm looking for a baby dragon. Have you seen it?"],
  ["0:19", "It's about this big, with red wings."],
  ["0:26", "Head up the mountain, there are still people there."],
  ["0:33", "Thank you."],
];


let demoTask = false;
function startDemoTask(ctx: MockCtx) {
  if (demoTask || !qs.has("ltask")) return;
  demoTask = true;
  const t = { id: 499, kind: "convert", title: "Sintel · Full Short Film → ProRes 422", assetId: 124, pct: 37, st: "run" as const };
  ctx.state.tasks.set(t.id, t);
  ctx.emit({ type: "task", task: t });
}



export const libraryHandlers: Record<string, MockHandler> = {

  task_cancel: ({ id }, ctx) => {
    if (live.has(id)) {
      live.set(id, true);
      return true;
    }
    const t = ctx.state.tasks.get(id);
    if (!t || t.st !== "run") return false;
    const c = { ...t, st: "cancel" as const, err: "CANCELLED" };
    ctx.state.tasks.set(id, c);
    ctx.emit({ type: "task", task: c });
    return true;
  },
  library_query: ({ q = {} }, ctx) => {
    startDemoTask(ctx);
    const all = [...lib(ctx).values()];
    let L = all;

    if (q.kind) L = L.filter((a) => (q.kind === "web" ? a.type === "page" || a.type === "site" : q.kind === "recording" ? a.isRecording === true : a.type === q.kind));
    if (q.site) L = L.filter((a) => a.src.toLowerCase() === String(q.site).toLowerCase());
    if (q.format) L = L.filter((a) => a.fmt.toUpperCase() === String(q.format).toUpperCase());
    if (q.days) L = L.filter((a) => a.created_at >= Date.now() - Number(q.days) * DAY);
    for (const t of (q.tags ?? []) as string[]) L = L.filter((a) => decorate(copy0(a)).tags.includes(t));
    if (q.cat != null) L = L.filter((a) => catFilter(a.id, Number(q.cat)));
    const text = String(q.q ?? "").trim();
    if (text) L = L.filter((a) => matches(decorate(copy0(a)), text));
    L = L.sort((a, b) => b.created_at - a.created_at);
    const offset = Number(q.offset ?? 0),
      limit = Math.min(1000, Number(q.limit ?? 200));
    return {
      items: L.slice(offset, offset + limit).map(copy),
      total: L.length,
      all: all.length,
      sites: counted(all.map((a) => a.src)),
      tags: counted(all.flatMap((a) => decorate(copy0(a)).tags)),
    };
  },
  library_get: ({ id }, ctx) => {
    const a = lib(ctx).get(Number(id));
    return a ? copy(a) : null;
  },
  library_tags: ({ id, add, remove }, ctx) => {
    const a = need(ctx, id);
    if (remove) a.tags = a.tags.filter((t) => t !== remove);
    else if (add && !a.tags.includes(add)) a.tags = [...a.tags, add];
    ctx.emit({ type: "library" });
    return [...a.tags];
  },
  library_remove: ({ id }, ctx) => {
    need(ctx, id);
    lib(ctx).delete(Number(id));
    gone.add(Number(id));
    ctx.emit({ type: "library" });
  },
  library_trash: async ({ id }, ctx) => {
    need(ctx, id);
    await sleep(ctx.still ? 0 : 200);
    lib(ctx).delete(Number(id));
    gone.add(Number(id));
    ctx.emit({ type: "library" });
  },
  library_share: async ({ id }, ctx) => {
    const a = needFile(ctx, id);
    await runTask(ctx, "share", `Send “${a.title}” to AI`, a.id, 2400, "Couldn't prepare the transcript");
    return { copied: true, dir: `/Users/demo/Library/Caches/NexusVL/share/${a.id}`, frames: 12, transcript: transcripts.has(a.id) ? "subtitles" : "whisper" };
  },
  library_frames: async ({ id, n = 10 }, ctx) => {
    const a = needFile(ctx, id);
    if (!a.durS) throw new Error("Couldn't tell how long this video is");
    await sleep(ctx.still ? 0 : 450);

    const pool = [a.thumb, ctx.img.tos1, ctx.img.sintel1, ctx.img.edEmo, ctx.img.bbb, ctx.img.tos5, ctx.img.edPlat, ctx.img.sintel3].filter(Boolean) as string[];
    return Array.from({ length: Math.max(1, Math.min(30, Number(n))) }, (_, k) => pool[(k * 3 + a.id) % pool.length]);
  },
  library_waveform: async ({ id, n = 48 }, ctx) => {
    const a = needFile(ctx, id);
    await sleep(ctx.still ? 0 : 260);
    return peaks(a.id, Math.max(8, Math.min(400, Number(n))), /Podcast|podcast/i.test(a.title));
  },
  subtitle_tracks: async ({ id }, ctx): Promise<SubInfo> => {
    const a = need(ctx, id);
    await sleep(ctx.still ? 0 : 650);
    const tracks = a.src === "YouTube" ? YT_TRACKS : a.src === "Bilibili" ? BILI_TRACKS : [];
    return { tracks, err: null, hasAudio: a.exists && (a.type === "video" || a.type === "audio") && !silent.has(a.id), whisper: WHISPER, canBurn: true };
  },
  pick_audio_file: async () => {
    await sleep(300);
    return "/Users/demo/Music/Background Music · Summer.m4a";
  },
  library_import_file: async (_args, ctx) => {
    await sleep(350);
    const id = ++ctx.state.libraryCount;
    const a = make({
      id,
      type: "video",
      title: "Imported Clip",
      src: "Disk",
      path: `${MOV}Imported Clip.mp4`,
      fmt: "MP4",
      width: 1920,
      height: 1080,
      durS: 12,
      bytes: 24e6,
      ago: 0,
    });
    lib(ctx).set(id, a);
    ctx.emit({ type: "library" });
    return { assetId: id, path: a.path };
  },
  task_convert: async ({ id, format, height }, ctx) => {
    const a = needFile(ctx, id);
    const f = String(format);
    const ext = EXT[f.toLowerCase()] ?? f.toLowerCase();
    const stem = a.path.replace(/\.[^./]+$/, "");
    const same = a.path.toLowerCase().endsWith("." + ext);
    const path = `${stem}${same ? " (Converted)" : ""}.${ext}`;
    await runTask(ctx, "convert", `${a.title} → ${f}`, a.id, f.startsWith("ProRes") ? 4200 : 2600);
    const audio = ["mp3", "m4a", "flac", "wav"].includes(ext);
    const h = height && a.height && a.height > height ? Number(height) : a.height;
    const w = h && a.width && a.height ? Math.round((a.width * h) / a.height / 2) * 2 : a.width;
    const nid = addChild(ctx, a, {
      path,
      fmt: ext.toUpperCase(),
      type: audio ? "audio" : a.type,
      width: audio ? null : w,
      height: audio ? null : h,
      thumb: audio ? null : a.thumb,
      bytes: f.startsWith("ProRes") ? a.bytes * 18 : audio ? (a.durS ?? 60) * 24e3 : a.bytes * 0.8,
    });
    return { path, assetId: nid };
  },
  task_subtitle: async ({ id, opts = {}, burn }, ctx) => {
    const a = needFile(ctx, id);
    const fmt = String(opts.format ?? "srt").toLowerCase();
    const lang = opts.language || (opts.source === "whisper" ? "zh" : "en");
    await runTask(ctx, "subtitle", `Subtitles for ${a.title}`, a.id, burn ? 5200 : opts.source === "whisper" ? 4200 : 1800, "Couldn't download subtitles: HTTP Error 429");
    const path = a.path.replace(/\.[^./]+$/, "") + `.${lang}.${fmt}`;
    const r: Record<string, unknown> = { path, source: opts.source === "whisper" ? "whisper" : "platform", language: lang, cues: 182, preview: CUES };
    if (burn) {
      const bpath = a.path.replace(/\.[^./]+$/, "") + " (Subtitles).mp4";
      r.burned = bpath;
      r.burnedId = addChild(ctx, a, { path: bpath, fmt: "MP4", type: "video" });
    }
    return r;
  },
  task_trim: async ({ id, opts = {} }, ctx) => {
    const a = needFile(ctx, id);
    const len = Math.max(0.1, Number(opts.end) - Number(opts.start));
    await runTask(ctx, "trim", `${a.title} clip`, a.id, opts.precise ? 3200 : 1600);
    const ext = a.path.split(".").pop() ?? "mp4";
    const path = a.path.replace(/\.[^./]+$/, "") + ` clip.${ext}`;
    const nid = addChild(ctx, a, { path, fmt: a.fmt, type: a.type, durS: len, bytes: (a.bytes * len) / Math.max(1, a.durS ?? len) });
    return { path, assetId: nid };
  },
  task_concat: async ({ ids }, ctx) => {
    const L = (ids as number[]).map((i) => needFile(ctx, i));
    if (L.length < 2) throw new Error("Select at least two videos");
    const bad = L.find((a) => a.type !== "video");
    if (bad) throw new Error(`“${bad.title}” is not a video. Only videos can be combined.`);
    await runTask(ctx, "concat", `Combine ${L.length} video clips`, L[0].id, 3600);
    const path = L[0].path.replace(/\.[^./]+$/, "") + " (Merged).mp4";
    const nid = addChild(ctx, L[0], {
      path,
      fmt: "MP4",
      type: "video",
      title: `${L[0].title} + ${L.length - 1} more`,
      durS: L.reduce((s, a) => s + (a.durS ?? 0), 0),
      bytes: L.reduce((s, a) => s + a.bytes, 0),
    });
    return { path, assetId: nid };
  },
};
