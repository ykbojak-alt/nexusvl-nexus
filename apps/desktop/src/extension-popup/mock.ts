








import sintel1 from "@/dev/img/sintel-1.jpg";
import sintel3 from "@/dev/img/sintel-3.jpg";
import tos1 from "@/dev/img/tos-01.jpg";
import tos5 from "@/dev/img/tos-05.jpg";
import bbb from "@/dev/img/bbb-frank.jpg";
import type { Check, Dl, Item, JobLite, PopupError, Settings, State } from "./model";
import { localizer } from "@/dev/mock-i18n";

type Msg = { t: string; tabId: number | null; [k: string]: unknown };

const MB = 1e6;

export function createMock(q: URLSearchParams) {
  const scene = q.get("scene") || "design";
  const still = q.has("still");
  const conn = (q.get("conn") as State["conn"]) || "ok";
  const settings: Settings = { inj: true, intro: true, qpref: "" };
  let items: Item[] = [];
  const dl: Record<string, Dl> = {};
  const checks: Record<string, Check> = {};
  const jobs: Record<number, JobLite> = {};
  let page = { title: "Sintel · Full Short Film", url: "https://video.example.org/films/sintel", favIconUrl: "" };
  let seq = 20;

  const login = { site: "", on: !q.has("loginoff") };

  if (scene === "design" || scene === "many") {
    items = [
      {
        id: "i1",
        src: "sniff",
        kind: "video",
        hls: true,
        q: true,
        name: "Sintel · Full Short Film",
        url: "https://video.example.org/hls/sintel/master.m3u8",
        host: "video.example.org",
        dur: "14:48",
        img: sintel1,
        variants: [
          { p: "1080p", h: 1080, uri: "https://video.example.org/hls/sintel/1080.m3u8", bytes: 312 * MB, audio: false },
          { p: "720p", h: 720, uri: "https://video.example.org/hls/sintel/720.m3u8", bytes: 158 * MB, audio: false },
          { p: "480p", h: 480, uri: "https://video.example.org/hls/sintel/480.m3u8", bytes: 74 * MB, audio: false },
        ],
      },
      { id: "i2", src: "sniff", kind: "video", name: "Tears of Steel · Trailer", url: "https://video.example.org/media/tos-trailer.mp4", ext: "mp4", size: 64 * MB, host: "video.example.org", dur: "1:34", img: tos5 },
      { id: "i3", src: "sniff", kind: "image", name: "Sintel_poster.jpg", url: sintel3, ext: "jpg", size: 412_000, host: "video.example.org", dims: [1920, 1080] },
    ];
    dl.i2 = { job: 12, ch: { q: "best" } };
    jobs[12] = { id: 12, title: "Tears of Steel · Trailer", state: "run", phase: "dl", got: 29.4, size: 64, fmt: "MP4" };
    checks.i3 = { found: true, assetId: 7, title: "Sintel_poster.jpg", where: "Pictures › NexusVL", kind: "image" };
    if (q.has("rec")) {

      const saving = q.get("rec") === "saving";
      items.unshift({ id: "live", src: "sniff", kind: "video", hls: true, name: "Live: Open Film Screening", url: "https://video.example.org/live/stream.m3u8", host: "video.example.org", img: tos1 });
      dl.live = { job: 30, ch: {} };
      jobs[30] = {
        id: 30,
        title: "Live: Open Film Screening",
        state: "run",
        phase: saving ? "merge" : "dl",
        got: 41.2,
        size: 0,
        fmt: "MP4",
        live: true,
        rec: saving ? { since: Date.now() - 754_000, until: Date.now() - 2000, stopping: true } : { since: Date.now() - 754_000 },
      };
    }
    if (scene === "many") {
      for (let k = 0; k < 9; k++)
        items.push({ id: "m" + k, src: "sniff", kind: k % 3 ? "image" : "audio", name: k % 3 ? `still-${k + 1}.jpg` : `track-${k + 1}.mp3`, url: k % 3 ? tos1 : "https://video.example.org/a.mp3", ext: k % 3 ? "jpg" : "mp3", size: (k + 2) * 210_000, img: k % 3 ? (k % 2 ? tos1 : bbb) : undefined, dims: k % 3 ? [1600, 900] : undefined });
      dl.m0 = { job: 13, ch: {} };
      jobs[13] = { id: 13, title: "track-1.mp3", state: "failed", phase: "dl", got: 0, size: 0, err: "The network is unstable. Couldn't connect to the site", fail: { code: "network", message: "The network is unstable. Couldn't connect to the site" } };
    }
  } else if (scene === "page") {
    page = { title: "Big Buck Bunny 60fps 4K - Official Blender Foundation Short Film - YouTube", url: "https://www.youtube.com/watch?v=aqz-KE-bpKQ", favIconUrl: "" };
    items = [
      { id: "page", src: "page", kind: "video", q: true, name: "Big Buck Bunny 60fps 4K - Official Blender Foundation Short Film", url: page.url, site: "YouTube", host: "www.youtube.com", img: bbb },
      { id: "cover", src: "cover", kind: "image", name: "Video Cover", url: bbb, ext: "jpg", host: "i.ytimg.com", dims: [1280, 720] },
    ];
  } else {
    page = { title: "About Us · Example", url: "https://example.org/about", favIconUrl: "" };
  }

  login.site = new URL(page.url).hostname.split(".").slice(-2).join(".");
  const err = (code: string, reason?: string) => Object.assign(new Error(code), { code, reason }) as PopupError;

  const answer = async (m: Msg): Promise<unknown> => {
    await new Promise((r) => setTimeout(r, 40));
    switch (m.t) {

      case "magpie":
        if (q.has("nomagpie")) throw Object.assign(new Error("magpie not found"), { code: "MAGPIE_MISSING" });
        return { url: "http://127.0.0.1:3425" };
      case "state":
        return { conn, reason: conn === "broken" ? q.get("reason") || "exited" : undefined, items, dl, qual: {}, settings, login, page } satisfies State;
      case "login":
        login.on = m.on !== false;
        return login;
      case "jobs": {
        const ids = m.ids as number[];
        return ids.map((id) => jobs[id]).filter(Boolean);
      }
      case "probe":
        await new Promise((r) => setTimeout(r, 900));
        return {
          kind: "page",
          title: items[0]?.name,
          duration: 634,
          thumbnail: bbb,
          qualities: [
            { label: "2160p", height: 2160, bytes: 1.21e9 },
            { label: "1440p", height: 1440, bytes: 640 * MB },
            { label: "1080p", height: 1080, bytes: 318 * MB },
            { label: "720p", height: 720, bytes: 152 * MB },
            { label: "480p", height: 480, bytes: 71 * MB },
          ],
          audio: 10 * MB,
        };
      case "check":
        return checks[m.itemId as string] ?? { found: false };
      case "download": {
        if (conn !== "ok") throw err("APP_NOT_RUNNING");
        const id = ++seq;
        const it = items.find((i) => i.id === m.itemId);
        jobs[id] = { id, title: it?.name || "", state: "run", phase: "probe", got: 0, size: 0, fmt: "MP4" };
        dl[m.itemId as string] = { job: id, ch: (m.ch as Dl["ch"]) || {} };
        setTimeout(() => Object.assign(jobs[id], { phase: "dl", size: 120 }), 1200);
        return jobs[id];
      }
      case "save": {

        const j = jobs[m.job as number];
        if (!j?.rec) throw new Error("Only a live stream that's being recorded can use “Stop and save”");
        Object.assign(j, { phase: "merge", rec: { ...j.rec, stopping: true, until: Date.now() } });
        setTimeout(() => Object.assign(j, { state: "done", phase: "done", assetId: 98, rec: { ...j.rec, stopping: false, secs: (Date.now() - j.rec!.since) / 1000 } }), 1500);
        return true;
      }
      case "stop": {
        const d = dl[m.itemId as string];
        if (d) delete jobs[d.job];
        delete dl[m.itemId as string];
        return true;
      }
      case "open":
      case "qual":
      case "dims":
      case "share":
        return true;
      case "settings":
        Object.assign(settings, m.patch);
        return settings;
      default:
        throw new Error("The demo backend does not recognize " + m.t);
    }
  };


  if (!still)
    setInterval(() => {
      for (const j of Object.values(jobs)) {
        if (j.state !== "run" || j.phase !== "dl" || !j.size) continue;
        j.got = Math.min(j.size, j.got + j.size * 0.03);
        if (j.got >= j.size) Object.assign(j, { state: "done", phase: "done", assetId: 99 });
      }
    }, 800);


  const loc = localizer(q.get("lang"));
  const send = async (m: Msg): Promise<unknown> => loc(await answer(m));
  return { send, tell: (m: unknown) => console.info("Page received", m) };
}
