

import { decimal, lang, N_, t, tAny } from "@/i18n";
import { siteLabel } from "@/lib/detect";
import { dur, home, mb } from "@/lib/format";
import { MOVIES_CAPTAE } from "@/lib/os";
import type { Job, Settings } from "@/lib/types";
import type { Step } from "@/parts";

export type Tab = "run" | "done" | "fail";


export function inTab(j: Job, tab: Tab): boolean {
  if (tab === "done") return j.state === "done";
  if (tab === "fail") return j.state === "failed";
  return j.state !== "done";
}


export type View =
  | "probe" // Getting video info
  | "pick"
  | "dl"
  | "rec"
  | "merge"
  | "starting"
  | "queue"
  | "pause"
  | "choose"
  | "login"
  | "verify"
  | "wait_login"
  | "fail"
  | "done";

export function viewOf(j: Job, waitingLogin: boolean): View {
  switch (j.state) {
    case "done":
      return "done";
    case "failed": {
      const a = j.fail?.action;
      if ((a === "login" || a === "verify") && waitingLogin) return "wait_login";
      return a === "login" ? "login" : a === "verify" ? "verify" : "fail";
    }
    case "pause":
      return j.choose ? "choose" : "pause";
    case "queue":
      return j.boost ? "starting" : "queue";
    default:
      if (j.phase === "probe") return "probe";
      if (j.phase === "pick") return "pick";
      if (j.phase === "merge" || j.phase === "post") return "merge";
      return recording(j) ? "rec" : "dl";
  }
}


export const recording = (j: Job) => j.state === "run" && j.phase === "dl" && !!j.rec && !j.rec.until && !j.rec.stopping;



export function recLimit(j: Job): string {
  const s = j.rec?.max;
  if (!s) return "";
  const m = s / 60;

  if (s % 60 || (m >= 60 && m % 60)) return t("Stops automatically after {time}", { time: dur(s) });
  return m >= 60 ? t("Stops automatically after {n} hours", { n: m / 60 }) : t("Stops automatically after {n} minutes", { n: m });
}


export const recBusy = (j: Job) => j.state === "run" && !!j.rec && (j.phase === "dl" || j.phase === "merge" || j.phase === "post");



export const untitled = (j: Job) => !!j.untitled || !j.title || j.title === j.src || j.title === j.url || j.title.endsWith("\u6B63\u5728\u8BFB\u53D6\u6807\u9898\u2026");

export const isHls = (j: Job) => j.eng === "M3U8";

export const progress = (j: Job) => (j.size > 0 ? Math.min(1, j.got / j.size) : 0);


export function etaOf(j: Job): string {
  if (!j.speed || !j.size) return "";
  return dur((j.size - j.got) / j.speed);
}


export const tickOf = (j: Job) => (j.eng === "aria2" ? 1000 : isHls(j) ? 400 : 250);


export function probeSince(j: Job): number | null {
  if (j.probeAt) return j.probeAt;
  for (let i = j.log.length - 1; i >= 0; i--) if (j.log[i][1].includes("Getting video info")) return j.log[i][0];
  return null;
}


export function segCount(j: Job) {
  const s = j.segs ?? [];
  return { all: s.length, done: s.filter((x) => x === 2).length, retry: s.filter((x) => x === 3).length, failed: s.filter((x) => x === 4).length };
}


export function variantNote(k: number, n: number): string {
  if (n <= 1) return "";
  if (k === 0) return t("Best quality");
  if (k === n - 1) return t("Data saver");
  return k === 1 ? t("HD") : t("SD");
}

export const variantName = (j: Job) => (j.vars?.[j.vIdx] ?? j.vars?.[0])?.p ?? "";


export function saveDirOf(j: Job, s: Settings | null): string {
  if (j.path) return home(j.path.replace(/[/\\][^/\\]*$/, ""));
  if (s?.saveDir) return home(s.saveDir);
  return j.audio ? t("Music › NexusVL") : t(MOVIES_CAPTAE);
}




export function formatPair(j: Job): { from: string | null; to: string } {
  if (isHls(j)) return { from: "M3U8", to: "MP4" };
  const f = j.fmt.split(" · ")[0];
  if (f.includes("→")) {
    const [a, b] = f.split("→").map((x) => x.trim());
    return { from: /segment|M3U8/i.test(a) ? "M3U8" : a, to: b };
  }
  return { from: null, to: f.replace(/ file$/i, "") || "MP4" };
}



type Flow = { names: string[]; subs: (string | undefined)[]; at: Partial<Record<Job["phase"], number>> };

function flowOf(j: Job, s: Settings | null): Flow {
  const dir = saveDirOf(j, s);

  const site = tAny(siteLabel(j.plat, j.url));

  if (j.live)
    return {
      names: [t("Get stream info"), t("Record"), t("Make a playable file"), t("Add to Library")],
      subs: [isHls(j) ? j.src.split("/")[0] : site, undefined, undefined, dir],
      at: { probe: 0, pick: 0, dl: 1, merge: 2, post: 2 },
    };
  if (isHls(j))
    return {
      names: [t("Get video info"), t("Choose quality§legacy-cf6eea4a"), t("Download"), t("Create the video file"), t("Add to Library")],
      subs: [j.src.split("/")[0], variantName(j) || undefined, undefined, t("Saved as one MP4"), dir],
      at: { probe: 0, pick: 1, dl: 2, merge: 3, post: 3 },
    };
  if (j.eng === "yt-dlp")
    return {
      names: [t("Get video info"), t("Choose quality§legacy-ee019d75"), j.audio ? t("Download audio") : t("Download video"), j.audio ? t("Convert to {fmt}", { fmt: formatPair(j).to }) : t("Assemble the video file"), t("Add to Library")],
      subs: [site, untitled(j) ? undefined : j.fmt, undefined, undefined, dir],
      at: { probe: 0, pick: 1, dl: 2, merge: 3, post: 3 },
    };
  return { names: [t("Connect to server"), t("Download"), t("Check the file"), t("Add to Library")], subs: [j.src.split("/")[0], t("You can pause and resume"), undefined, dir], at: { probe: 0, pick: 0, dl: 1, merge: 2, post: 2 } };
}


export function stepIndex(j: Job, s: Settings | null): number {
  const f = flowOf(j, s);
  return j.state === "done" ? f.names.length : (f.at[j.phase] ?? 0);
}


export function stepsOf(j: Job, s: Settings | null, fresh: [number, number] | null): Step[] {
  const f = flowOf(j, s);
  const cur = stepIndex(j, s);
  return f.names.map((label, i) => {
    let sub = f.subs[i];
    let st: Step["s"] = i < cur ? "done" : i === cur ? "now" : "todo";
    if (i === cur) {
      if (j.state === "failed") {
        st = "err";
        sub = j.fail?.message || j.err || t("Didn't work");
      } else if (j.state === "queue") sub = j.boost ? t("Starting…") : t("Queued · Up to {n} downloads at a time", { n: s?.concurrency ?? 3 });
      else if (j.state === "pause") sub = j.choose ? t("Choose the videos to download to continue") : t("Paused · The {size} downloaded so far is kept", { size: mb(j.got) });
      else if (j.phase === "probe") sub = t("Opening the page");
      else if (j.phase === "pick") sub = t("Choose a quality. {quality} is used when the countdown ends.", { quality: variantName(j) });
      else if (j.live && (j.phase === "merge" || j.phase === "post")) sub = j.rec?.interrupted ? t("NexusVL quit during recording. Finishing what was recorded.") : t("Saving what's been recorded");
      else if (j.live && j.phase === "dl") sub = t("Recording · {size} so far", { size: mb(j.got) });
      else if (j.phase === "merge" || j.phase === "post") sub = `${Math.round(j.merge)}%`;
      else if (j.phase === "dl") sub = j.size ? `${Math.floor(progress(j) * 100)}% · ${decimal(j.speed, 1)} MB/s` : `${mb(j.got)} · ${decimal(j.speed, 1)} MB/s`;
    }
    return { label, sub, s: st, fresh: !!fresh && i >= fresh[0] && i < fresh[1] };
  });
}



export type FailAction = "login" | "verify" | "retry" | "open_page" | "record_live" | "change_dir" | "settings" | null;


export function failInfo(j: Job): { title: string; hint?: string; action: FailAction; label?: string } {
  const f = j.fail;
  const title = f?.message || j.err || t("Download failed§legacy-8a03e35a");


  const site = siteLabel(j.plat, j.url, f?.site);
  const name = tAny(site);
  switch (f?.action) {
    case "login":
      return {
        title,

        hint: site === "YouTube" ? t("Sign in once, and it's used automatically for age-restricted and members-only videos") : t("Sign in once in NexusVL, and downloads from this site will use it automatically"),
        action: "login",
        label: t("Sign in to {site}", { site: name }),
      };
    case "verify":

      if (site === "YouTube") return { title, hint: t("YouTube needs you to sign in to confirm. The download continues once you sign in."), action: "verify", label: t("Sign in to {site}", { site: "YouTube" }) };
      return { title, hint: t("Finish verifying on the page that opens, then click “Done” to continue"), action: "verify", label: t("Verify") };
    case "none":
      return { title, hint: f.code === "drm" ? t("This video is copy-protected. No download tool can download it.") : undefined, action: null };
    case "use_extension":

      return {
        title,
        hint: f.reason === "image_post" ? t("Open the page, click the NexusVL icon in the toolbar, and choose the images to download") : t("Open the page and press play, then click the NexusVL icon in the toolbar and choose the video to download"),
        action: "open_page",
        label: t("Open in browser§legacy-cba2f6a7"),
      };
    case "wait_live":
      return {
        title,
        hint: f.startsAt ? t("The live stream starts {time}. Download it once it starts.", { time: startsAt(f.startsAt) }) : t("Download it once the live stream starts"),
        action: "retry",
        label: t("Retry"),
      };
    case "record_live":

      return {
        title,
        hint: f.reason === "radio" ? t("You can record from now. A radio stream doesn't stop on its own, so click “Stop and save” when you have enough.") : t("You can record from now. Click “Stop and save” when you have enough. It also stops when the live stream ends."),
        action: "record_live",
        label: t("Record from now"),
      };
    case "auto_retry": {

      const min = j.retryAt ? Math.max(1, Math.ceil((j.retryAt - Date.now()) / 60_000)) : null;
      return { title, hint: min ? t("Tries again automatically in about {n} minutes, or retry now", { n: min }) : t("Tries again automatically in a few minutes, or retry now"), action: "retry", label: t("Retry") };
    }
    case "change_dir":
      return { title, hint: t("Choose another save location, or free up some space"), action: "change_dir", label: t("Change save location") };
    case "repair":
      return { title, hint: t("Something's wrong with the download components. Check them in Settings."), action: "settings", label: t("Open Settings§legacy-37aa6ad6") };
    case "retry":
      return { title, hint: f.code === "geo" ? t("Try a different network or turn on a proxy") : f.code === "network" ? t("Retry when the network is back. It continues where it stopped.") : undefined, action: "retry", label: t("Retry") };
    default:
      return { title, hint: t("You can copy the error details and try again"), action: "retry", label: t("Retry") };
  }
}


function startsAt(ms: number): string {
  return new Date(ms).toLocaleString(lang(), { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit", hourCycle: "h23" });
}


export const errorText = (j: Job) => [j.fail?.message || j.err || t("Download failed§legacy-8a03e35a"), j.fail?.raw, j.url].filter(Boolean).join("\n");


export const logText = (j: Job) => j.log.map(([t, x]) => `${new Date(t).toTimeString().slice(0, 8)}  ${x}`).join("\n");



export type FmtChoice = "best" | "1080p" | "720p" | "mp3" | "webm" | "mkv" | "keep" | "aac" | "flac";
type FmtReq = { quality: string | null; format: string; audio_only: boolean };

export const FMT: Record<FmtChoice, { label: string; req: FmtReq }> = {
  best: { label: N_("MP4 · Best quality"), req: { quality: null, format: "MP4", audio_only: false } },
  "1080p": { label: "MP4 · 1080p", req: { quality: "1080p", format: "MP4", audio_only: false } },
  "720p": { label: "MP4 · 720p", req: { quality: "720p", format: "MP4", audio_only: false } },
  mp3: { label: N_("Audio only · MP3"), req: { quality: null, format: "MP3", audio_only: true } },
  webm: { label: N_("WebM · Best quality"), req: { quality: null, format: "WebM", audio_only: false } },
  mkv: { label: N_("MKV · Best quality"), req: { quality: null, format: "MKV", audio_only: false } },
  keep: { label: N_("Keep original format"), req: { quality: null, format: "\u4fdd\u6301\u539f\u683c\u5f0f", audio_only: false } },
  aac: { label: N_("Audio only · AAC"), req: { quality: null, format: "AAC", audio_only: true } },
  flac: { label: N_("Audio only · FLAC"), req: { quality: null, format: "FLAC", audio_only: true } },
};

export const fmtLabel = (k: FmtChoice) => tAny(FMT[k].label);
export const MAIN_FMTS: FmtChoice[] = ["best", "1080p", "720p", "mp3"];
export const MORE_FMTS: FmtChoice[] = ["webm", "mkv", "keep", "aac", "flac"];
