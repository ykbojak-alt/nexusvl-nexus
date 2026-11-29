


import { N_, t, type Key } from "@/i18n";
import { bytes, clock } from "@/lib/format";


export type Conn = "ok" | "off" | "nohost" | "broken";

export type Variant = { p: string; h: number; uri: string; bytes: number; audio: boolean };
export type Quality = { label: string; height?: number | null; bytes?: number | null };

export type Probe = {
  kind?: string;
  title?: string | null;
  duration?: number | null;
  thumbnail?: string | null;
  qualities?: Quality[];
  audio?: number | null;
  size?: number | null;
  choose?: boolean;
  entries?: { id: string; title: string }[];
};

export type Item = {
  id: string;
  src: "page" | "sniff" | "cover" | "link";
  kind: "video" | "audio" | "image";
  hls?: boolean;
  ext?: string;
  name: string;
  url: string;
  site?: string;
  size?: number;
  host?: string;
  dur?: string;
  variants?: Variant[];
  q?: boolean;
  img?: string;
  probe?: Probe;
  dims?: [number, number];
  named?: boolean;
};

export type Choice = { q?: string; vi?: number; uri?: string; label?: string };
export type Dl = { job: number; ch: Choice };

export type Fail = { code: string; message: string; raw?: string; action?: string; site?: string };

export type Rec = { since: number; until?: number | null; stopping?: boolean; secs?: number | null; max?: number | null; full?: boolean; interrupted?: boolean };

export type JobLite = {
  id: number;
  title: string;
  state: "queue" | "run" | "pause" | "done" | "failed";
  phase: string;
  got: number;
  size: number;
  err?: string | null;
  assetId?: number | null;
  fmt?: string;
  fail?: Fail | null;
  choose?: boolean;
  entries?: { id: string; title: string }[] | null;
  live?: boolean | null;
  rec?: Rec | null;
};
export type Settings = { inj: boolean; intro: boolean; qpref: string };
export type Page = { title: string; url: string; favIconUrl: string };
export type State = {
  conn: Conn;
  reason?: string;

  stale?: string;

  login?: { site: string; on: boolean };
  items: Item[];
  dl: Record<string, Dl>;
  qual: Record<string, Choice>;
  settings: Settings;
  page: Page;
};

export type Check = { found: boolean; assetId?: number; title?: string; where?: string; dur?: string; kind?: string };


export const KIND: Record<Item["kind"], Key> = { video: N_("Video§legacy-c20f7618"), audio: N_("Audio§legacy-47340081"), image: N_("Image§legacy-d24c10d3") };



export type Opt = { ch: Choice; label: string; size: string; rec?: boolean };

const REC_MAX = 1080;
const sizeOf = (b?: number | null) => (b ? t("~{size}", { size: bytes(b) }) : "");


export function options(it: Item): Opt[] {
  if (it.hls && it.variants && it.variants.length > 1) {
    const rec = it.variants.findIndex((v) => !v.h || v.h <= REC_MAX);
    const o: Opt[] = it.variants.map((v, k) => ({ ch: { vi: k }, label: v.p, size: sizeOf(v.bytes), rec: k === rec }));
    o.push({ ch: { q: "audio" }, label: t("Audio only"), size: "" });
    return o;
  }
  if (it.src === "page") {
    const qs: Quality[] = [];
    for (const q of it.probe?.qualities ?? []) if (q.height && !qs.some((x) => x.height === q.height)) qs.push(q);
    if (!qs.length) {

      return [
        { ch: { q: "best" }, label: t("Best quality"), size: "", rec: true },
        { ch: { q: "720p" }, label: "720p", size: "" },
        { ch: { q: "480p" }, label: "480p", size: "" },
        { ch: { q: "audio" }, label: t("Audio only"), size: "" },
      ];
    }
    const list = [qs[0]];
    for (const h of [1080, 720, 480]) {
      const q = qs.find((x) => (x.height ?? 0) <= h);
      if (q && !list.includes(q) && list.length < 4) list.push(q);
    }
    let rec = list.findIndex((q) => (q.height ?? 0) <= REC_MAX);
    if (rec < 0) rec = 0;
    const o: Opt[] = list.map((q, k) => ({ ch: k ? { q: `${q.height}p` } : { q: "best" }, label: q.label || `${q.height}p`, size: sizeOf(q.bytes), rec: k === rec }));
    o.push({ ch: { q: "audio" }, label: t("Audio only"), size: sizeOf(it.probe?.audio) });
    return o;
  }
  return [];
}

const same = (a?: Choice | null, b?: Choice | null) => !!a && !!b && a.q === b.q && a.vi === b.vi && a.uri === b.uri;


export function chosen(it: Item, opts: Opt[], qual: Record<string, Choice>, qpref?: string): number {
  if (!opts.length) return -1;
  const c = qual[it.id] ?? (qpref && it.src === "page" ? { q: qpref } : null);
  const k = c ? opts.findIndex((x) => same(x.ch, c)) : -1;
  if (k >= 0) return k;
  const rec = opts.findIndex((x) => x.rec);
  return rec >= 0 ? rec : 0;
}



export type RowView =
  | { k: "idle" }

  | { k: "got"; check: Check }
  | { k: "run"; p: number; busy: boolean; text: string }

  | { k: "rec"; job: JobLite }

  | { k: "saving"; job: JobLite }
  | { k: "done"; job: JobLite }
  | { k: "failed"; job: JobLite }
  | { k: "choose"; job: JobLite };

export function rowView(it: Item, dl: Record<string, Dl>, jobs: Record<number, JobLite>, checks: Record<string, Check>): RowView {
  const d = dl[it.id];
  if (d) {
    const j = jobs[d.job];
    if (!j) return { k: "run", p: 0, busy: true, text: t("Sending to NexusVL…") };
    if (j.state === "done") return { k: "done", job: j };
    if (j.state === "failed") return { k: "failed", job: j };
    if (j.choose) return { k: "choose", job: j };
    if (recording(j)) return { k: "rec", job: j };
    if (j.rec && (j.state === "run" || j.state === "queue")) return { k: "saving", job: j };
    const p = j.size > 0 ? Math.min(0.99, j.got / j.size) : 0;
    if (j.state === "queue") return { k: "run", p, busy: true, text: t("Queued§legacy-d6f766f2") };
    if (j.state === "pause") return { k: "run", p, busy: false, text: t("Paused") };
    if (j.phase === "probe") return { k: "run", p, busy: true, text: t("Getting info") };
    if (j.phase === "merge" || j.phase === "post") return { k: "run", p, busy: true, text: t("Almost done, creating the file") };
    if (j.size > 0) return { k: "run", p, busy: false, text: t("Downloading {pct}%", { pct: Math.round(p * 100) }) };
    return { k: "run", p, busy: true, text: t("Downloading") };
  }
  const c = checks[it.id];
  if (c && c.found) return { k: "got", check: c };
  return { k: "idle" };
}


export function recording(j: JobLite): boolean {
  const r = j.rec;
  return !!r && j.state === "run" && j.phase === "dl" && r.until == null && !r.stopping;
}


export function metaBits(it: Item): string[] {
  const b: string[] = [t(KIND[it.kind])];
  if (it.kind === "image" && it.dims) b.push(`${it.dims[0]}×${it.dims[1]}`);
  const dur = it.dur || (it.probe?.duration ? clock(it.probe.duration) : "");
  if (dur) b.push(dur);
  return b;
}


export function plainSize(it: Item): string {
  if (it.src === "page" || it.hls) return "";
  return sizeOf(it.size);
}


export function cleanTitle(title: string): string {
  return (title || "").replace(/\s*[-|–_]\s*(YouTube|Bilibili.*|bilibili.*)$/i, "").trim();
}


export type PopupError = Error & { code?: string; fail?: Fail; reason?: string; login?: "sent" | "off" | "none" };
