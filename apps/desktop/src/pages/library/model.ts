

import { home } from "@/lib/format";
import { decimal, lang, LANGS, N_, sourceName, t, tAny, type Key } from "@/i18n";
import { isMac } from "@/lib/os";




export type AssetKind = "video" | "audio" | "image" | "page" | "site" | "subtitle" | "other";

export type Asset = {
  id: number;
  type: AssetKind | string;
  title: string;
  desc: string;

  url: string;

  page: string;

  src: string;
  uploader: string;
  path: string;

  fmt: string;
  width?: number | null;
  height?: number | null;

  durS?: number | null;
  bytes: number;
  thumb?: string | null;
  tags: string[];

  created_at: number;

  parent_id?: number | null;
  has_transcript: boolean;

  res: string;

  dur: string;
  /** "420 MB" */
  size: string;

  when: string;
  day: number;

  exists: boolean;

  category_id?: number | null;

  category_by?: string;

  ai_tags?: string[];

  /** Screen recording managed by the recorder. Recordings stay `type: "video"`; the
   * backend computes this flag from the `screen_recordings` link (asset_id or path). */
  isRecording?: boolean;

  /** Recording project indexes a camera track (backend `hasCamera`). */
  hasCamera?: boolean;
};


export type LibPage = { items: Asset[]; total: number; all: number; sites: [string, number][]; tags: [string, number][] };


export type Track = { code: string; name: string; auto: boolean };


export type SubInfo = { tracks: Track[]; err: string | null; hasAudio: boolean; whisper: boolean; canBurn: boolean };


export type SubResult = { path: string; source: string; language?: string | null; cues: number; preview?: [string, string][]; burned?: string; burnedId?: number };


export type NewFile = { path: string; assetId: number };




export type KindFilter = "" | "video" | "audio" | "image" | "web" | "recording";

export type Filters = { kind: KindFilter; site: string; days: 0 | 1 | 7 | 30; tag: string; q: string; cat: string };
export const NO_FILTERS: Filters = { kind: "", site: "", days: 0, tag: "", q: "", cat: "" };


export const PAGE = 60;


export function queryOf(f: Filters, offset: number, limit: number): Record<string, unknown> {
  const q: Record<string, unknown> = { limit, offset };
  if (f.kind) q.kind = f.kind;
  if (f.site) q.site = f.site;
  if (f.days) q.days = f.days;
  if (f.tag) q.tags = [f.tag];
  if (f.cat) q.cat = f.cat === "none" ? 0 : Number(f.cat);
  const text = f.q.trim();
  if (text) q.q = text;
  return q;
}


export const extraFilters = (f: Filters) => !!(f.site || f.days || f.tag);
export const anyFilter = (f: Filters) => !!(f.kind || f.site || f.days || f.tag || f.cat || f.q.trim());


export const DAYS: { v: Filters["days"]; label: Key }[] = [
  { v: 0, label: N_("Any time") },
  { v: 1, label: N_("Today") },
  { v: 7, label: N_("Last 7 days") },
  { v: 30, label: N_("Last 30 days") },
];


export function filterLabel(f: Filters): string {
  const day = f.days ? DAYS.find((d) => d.v === f.days)?.label : undefined;
  const parts = [f.site ? tAny(f.site) : "", day ? t(day) : "", f.tag ? `#${f.tag}` : ""].filter(Boolean);
  if (!parts.length) return t("Filter");
  return parts.length > 2 ? t("{n} filters: {first}, …", { first: parts[0], n: parts.length }) : parts.join(" · ");
}


const NO_MATCH: Record<KindFilter, Key> = {
  "": N_("No matching items"),
  video: N_("No matching videos"),
  audio: N_("No matching audio"),
  image: N_("No matching images"),
  web: N_("No matching web pages"),
  recording: N_("No matching recordings"),
};


export function emptyText(all: number, f: Filters): { title: string; text: string; clear: boolean } {
  if (!all && !anyFilter(f)) return { title: t("Your Library is empty"), text: t("Videos, music and images you download are added here automatically"), clear: false };
  if (f.q.trim()) return { title: t("No results"), text: t("You can search titles, descriptions, tags and subtitles. Try another word"), clear: true };
  if (f.cat && !extraFilters(f) && !f.kind) return f.cat === "none" ? { title: t("Everything is filed"), text: t("No uncategorized items"), clear: false } : { title: t("Nothing in this category yet"), text: t("You can move items here from their details"), clear: false };
  return { title: t(NO_MATCH[f.kind] ?? NO_MATCH[""]), text: t("Try different filters"), clear: extraFilters(f) || !!f.kind };
}




export const KIND_NAME: Record<AssetKind, Key> = {
  video: N_("Video§legacy-ee3658fb"),
  audio: N_("Audio§legacy-2e0c0b24"),
  image: N_("Image§legacy-21fdf24c"),
  page: N_("Web page§legacy-e3a6af83"),
  site: N_("Website"),
  subtitle: N_("Subtitles"),
  other: N_("File"),
};
export const kindName = (a: Asset) => t(KIND_NAME[a.type as AssetKind] ?? KIND_NAME.other);
export const isVideo = (a: Asset) => a.type === "video";
export const isAudio = (a: Asset) => a.type === "audio";
export const isImage = (a: Asset) => a.type === "image";
export const isRecording = (a: Asset) => a.isRecording === true;

/** Where an item came from — the library is one store for all of it
 *  (downloaded / recorded / disk-import / generated). Derived from fields the
 *  backend already sends, so no schema change:
 *  - `isRecording` set  → recorded by the screen recorder
 *  - `parent_id` set    → a derivative (convert/trim/split/snapshot) of another item
 *  - a source URL/site  → downloaded from the web
 *  - otherwise          → imported from disk */
export type AssetSource = "downloaded" | "recorded" | "generated" | "imported";
export const assetSource = (a: Asset): AssetSource => {
  if (a.isRecording) return "recorded";
  if (a.parent_id != null) return "generated";
  // A real web source URL, or a non-local site label, means it was downloaded.
  // "Local" (and an empty src) is a file that came straight from disk.
  if (sourceUrl(a) || (a.src && a.src !== "Local")) return "downloaded";
  return "imported";
};

export const isWeb = (a: Asset) => a.type === "page" || a.type === "site";

export const isSite = (a: Asset) => a.type === "site";
export const sitePages = (a: Asset) => Math.max(1, Number(a.fmt) || 1);

export const isMedia = (a: Asset) => isVideo(a) || isAudio(a) || isRecording(a);


const SITE_KEYS: Record<string, string> = { YouTube: "youtube", X: "x", Instagram: "instagram", VK: "vk" };
export const siteKey = (a: Asset) => SITE_KEYS[sourceName(a.src)] ?? (a.page || a.url || null);
export const siteKeyOf = (site: string) => SITE_KEYS[sourceName(site)] ?? site;


export const sourceUrl = (a: Asset) => (/^https?:\/\//i.test(a.page) ? a.page : /^https?:\/\//i.test(a.url) ? a.url : "");


export const siteName = (a: Asset) => tAny(a.src || "Local");


export const metaFmt = (a: Asset) =>
  isSite(a) ? t("Website · {n} pages", { n: sitePages(a) }) : isImage(a) && a.res && a.res !== "—" ? a.res : a.fmt || kindName(a);



function hm(d: Date): string {
  return new Intl.DateTimeFormat(lang(), { hour: "2-digit", minute: "2-digit", hourCycle: "h23" }).format(d);
}



export function dayLabel(ms: number, fallback = ""): string {
  if (!ms) return fallback;
  const d = new Date(ms);
  const today = new Date();
  today.setHours(0, 0, 0, 0);
  if (d >= today) return t("Today {time}", { time: hm(d) });
  if (d.getTime() >= today.getTime() - 864e5) return t("Yesterday {time}", { time: hm(d) });
  const thisYear = d.getFullYear() === today.getFullYear();
  return new Intl.DateTimeFormat(lang(), thisYear ? { month: "short", day: "numeric" } : { year: "numeric", month: "short", day: "numeric" }).format(d);
}


export function fullTime(ms: number): string {
  if (!ms) return "";
  const d = new Date(ms);
  return new Intl.DateTimeFormat(lang(), { year: "numeric", month: "short", day: "numeric", hour: "2-digit", minute: "2-digit", hourCycle: "h23" }).format(d);
}




const PLACES: [RegExp, Key][] = isMac
  ? [
      [/^~\/Movies\b/, N_("Movies§legacy-3c6c99ce")],
      [/^~\/Music\b/, N_("Music§legacy-64bdae05")],
      [/^~\/Pictures\b/, N_("Pictures§legacy-5858c6ec")],
      [/^~\/Downloads\b/, N_("Downloads§legacy-67c56f7a")],
      [/^~\/Desktop\b/, N_("Desktop§legacy-23aafd4a")],
      [/^~\/Documents\b/, N_("Documents§legacy-d118fc80")],
    ]
  : [
      [/^~[/\\]Videos\b/, N_("Videos§legacy-ccf712fe")],
      [/^~[/\\]Music\b/, N_("Music§legacy-de807210")],
      [/^~[/\\]Pictures\b/, N_("Pictures§legacy-b1e83a0a")],
      [/^~[/\\]Downloads\b/, N_("Downloads§legacy-38c423f8")],
      [/^~[/\\]Desktop\b/, N_("Desktop§legacy-6b537bb9")],
      [/^~[/\\]Documents\b/, N_("Documents§legacy-cffbe76b")],
    ];
export function placeOf(path: string): string {
  const dir = home(path).replace(/[/\\][^/\\]*$/, "");
  for (const [re, name] of PLACES) if (re.test(dir)) return dir.replace(re, () => t(name)).split(/[/\\]/).filter(Boolean).join(" › ");
  return dir;
}

export const fileName = (p: string) => String(p).split(/[\\/]/).pop() ?? "";



export type FmtOpt = { value: string; label: string; description: string };


export function fmtOpts(a: Asset): FmtOpt[] {
  if (isAudio(a))
    return [
      { value: "MP3", label: "MP3", description: t("Plays anywhere") },
      { value: "AAC", label: "AAC", description: t("Small, common on Apple devices") },
      { value: "FLAC", label: "FLAC", description: t("Lossless, large files") },
      { value: "WAV", label: "WAV", description: t("Lossless, common in editing apps") },
    ];
  if (isImage(a))
    return [
      { value: "PNG", label: "PNG", description: t("Lossless") },
      { value: "JPG", label: "JPG", description: t("Opens anywhere") },
      { value: "WebP", label: "WebP", description: t("For the web, small files") },
      { value: "AVIF", label: "AVIF", description: t("Even smaller, a newer format") },
    ];
  return [
    { value: "MP4", label: t("MP4 (H.264)"), description: t("Plays anywhere") },
    { value: "MOV", label: "MOV", description: t("Apple devices and editing apps") },
    { value: "ProRes 422", label: "ProRes 422", description: t("For editing apps, large files") },
    { value: "WebM", label: "WebM", description: t("For the web, small files") },
    { value: "MP3", label: t("Audio only · {fmt}", { fmt: "MP3" }), description: t("Saves the audio on its own") },
    { value: "AAC", label: t("Audio only · {fmt}", { fmt: "AAC" }), description: t("Small files") },
    { value: "FLAC", label: t("Audio only · {fmt}", { fmt: "FLAC" }), description: t("Lossless") },
  ];
}


export function defaultFmt(a: Asset): string {
  const opts = fmtOpts(a).map((o) => o.value);
  const want = isVideo(a) ? "ProRes 422" : isAudio(a) ? "AAC" : "WebP";
  if (sameFormat(a.fmt, want)) return opts.find((o) => !sameFormat(a.fmt, o)) ?? want;
  return want;
}


export const isAudioFmt = (f: string) => ["MP3", "AAC", "FLAC", "WAV"].includes(f);

const EXT: Record<string, string> = { "ProRes 422": "mov", MOV: "mov", MP4: "mp4", WebM: "webm", MP3: "mp3", AAC: "m4a", FLAC: "flac", WAV: "wav", PNG: "png", WebP: "webp", AVIF: "avif", JPG: "jpg" };
export const extOf = (f: string) => EXT[f] ?? f.toLowerCase();


export function sameFormat(src: string, target: string): boolean {
  const n = (x: string) => x.toLowerCase().replace("jpeg", "jpg").replace("m4a", "aac");
  return n(src) === n(target) || n(src) === extOf(target);
}



export function outPath(a: Asset, fmt: string): string {
  const ext = extOf(fmt);
  const m = a.path.match(/^(.*?)(\.([^./\\]+))?$/);
  const stem = m?.[1] ?? a.path;
  const old = (m?.[3] ?? "").toLowerCase();
  return stem + (old === ext ? " " + t("(converted)") : "") + "." + ext;
}


export const fileIconFmt = (f: string) => (f === "AAC" ? "M4A" : f);


export const resOpts = () => [
  { value: "", label: t("Same as original") },
  { value: "1080", label: "1080p" },
  { value: "720", label: "720p" },
];
export const qualityOpts = () => [
  { value: "", label: t("Same as original") },
  { value: "high", label: t("Higher quality"), description: t("Larger file") },
  { value: "small", label: t("Smaller file"), description: t("Slightly lower quality") },
];



export type SubMode = "platform" | "whisper";
export const SUB_FORMATS = ["SRT", "VTT", "TXT"] as const;

export const whisperLangs = (): [string, string][] => [
  ["", t("Auto-detect")],
  ["zh", "Chinese"],
  ["en", "English"],
  ["ja", "Japanese"],
  ["ko", "Korean"],
];



export const trackName = (tk: Track) => (tk.auto ? t("{name} (auto-generated)", { name: tk.name.replace(/ \(auto-generated\)$/, "") }) : tk.name);



export const translateTarget = () => LANGS.find((l) => l.code === lang())?.name ?? "English";


export function subSteps(mode: SubMode, trackLabel: string, fmt: string, translate: boolean, burn: boolean): string[] {
  const s = mode === "platform" ? [t("Get the site's subtitles"), t("Download {lang} subtitles", { lang: trackLabel })] : [t("Extract audio"), t("Transcribe speech")];
  if (translate) s.push(t("Translate to English"));
  s.push(t("Export {fmt}", { fmt }));
  if (burn) s.push(t("Burn in subtitles"));
  return s;
}



/** 00:12.4 */
export function tc(s: number): string {
  const ds = Math.round(Math.max(0, s) * 10);
  return String(Math.floor(ds / 600)).padStart(2, "0") + ":" + String(Math.floor(ds / 10) % 60).padStart(2, "0") + "." + (ds % 10);
}

export function secs(s: number): string {
  const r = Math.round(s * 10) / 10;
  if (r >= 60) return t("{m} min {s} sec", { m: Math.floor(r / 60), s: Math.round(r % 60) });
  return t("{n} sec", { n: r % 1 ? decimal(r, 1) : r });
}

export function defaultRange(d: number): [number, number] {
  const i = Math.round(d * 0.2 * 10) / 10;
  return [i, Math.min(d, Math.round((i + Math.max(5, d * 0.1)) * 10) / 10)];
}




export const concatable = (L: Asset[]) => L.filter((a) => isVideo(a) && a.exists);

export const needMp4 = (L: Asset[]) => L.filter((a) => isVideo(a) && a.exists && !sameFormat(a.fmt, "MP4"));


export function concatInfo(L: Asset[]): { total: number; sameRes: boolean } {
  return { total: L.reduce((s, a) => s + (a.durS ?? 0), 0), sameRes: L.every((a) => a.res === L[0]?.res) };
}


export function gridColumns(el: HTMLElement | null): number {
  if (!el) return 1;
  const cols = getComputedStyle(el).gridTemplateColumns.split(" ").filter(Boolean).length;
  return Math.max(1, cols);
}
