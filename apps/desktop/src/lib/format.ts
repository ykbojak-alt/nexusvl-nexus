


import { decimal, lang, t } from "@/i18n";


export function mb(n: number): string {
  if (!isFinite(n) || n <= 0) return "0 MB";
  if (n >= 1000) return decimal(n / 1000, 2) + " GB";
  if (n < 10) return decimal(n, 1) + " MB";
  return Math.round(n) + " MB";
}


export function bytes(n?: number | null): string {
  if (!n || n <= 0) return "";
  return mb(n / 1e6);
}


export function dur(s: number): string {
  s = Math.max(0, Math.round(s));
  if (s >= 3600) return t("{h} hr {m} min", { h: Math.floor(s / 3600), m: Math.floor((s % 3600) / 60) });
  if (s >= 60) return t("{m} min {s} sec", { m: Math.floor(s / 60), s: s % 60 });
  return t("{n} sec", { n: s });
}


export function clock(s?: number | null): string {
  if (s == null || !isFinite(s)) return "";
  s = Math.max(0, Math.round(s));
  const h = Math.floor(s / 3600),
    m = Math.floor((s % 3600) / 60),
    r = String(s % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${r}` : `${m}:${r}`;
}


function hm(d: Date): string {
  return new Intl.DateTimeFormat(lang(), { hour: "2-digit", minute: "2-digit", hourCycle: "h23" }).format(d);
}




export function dayLabel(ms?: number | null): string {
  if (!ms) return "";
  const d = new Date(ms);
  const today = new Date();
  today.setHours(0, 0, 0, 0);
  if (d >= today) return t("today");
  if (d.getTime() >= today.getTime() - 864e5) return t("yesterday");
  const thisYear = d.getFullYear() === today.getFullYear();
  return new Intl.DateTimeFormat(lang(), thisYear ? { month: "short", day: "numeric" } : { year: "numeric", month: "short", day: "numeric" }).format(d);
}




export function whenLabel(ms?: number | null, fallback = ""): string {
  if (!ms) return fallback;
  const d = new Date(ms),
    s = (Date.now() - ms) / 1000;
  if (s < 60) return t("just now");
  if (s < 3600) return t("{n} minutes ago", { n: Math.floor(s / 60) });
  const today = new Date();
  today.setHours(0, 0, 0, 0);
  if (d >= today) return t("today at {time}", { time: hm(d) });
  if (d.getTime() >= today.getTime() - 864e5) return t("yesterday at {time}", { time: hm(d) });
  return new Intl.DateTimeFormat(lang(), { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit", hourCycle: "h23" }).format(d);
}


export function since(ms: number): string {
  const d = Math.max(0, (Date.now() - ms) / 1000);
  if (d < 60) return t("{s}s", { s: decimal(d, 1) });
  return t("{m}m {s}s", { m: Math.floor(d / 60), s: String(Math.floor(d % 60)).padStart(2, "0") });
}


export function etaText(s?: number | null): string {
  if (s == null) return "";
  if (s <= 5) return t("Almost done§legacy-5e17d605");
  if (s < 60) return t("About {n} sec left", { n: Math.max(10, Math.ceil(s / 10) * 10) });
  if (s < 3600) return t("About {n} min left", { n: Math.ceil(s / 60) });
  return t("Over an hour left");
}



export const home = (p?: string | null) =>
  String(p ?? "")
    .replace(/^\/Users\/[^/]+/, "~")
    .replace(/^\/home\/[^/]+/, "~")
    .replace(/^[A-Za-z]:\\Users\\[^\\]+/, "~");


export function host(u: string): string {
  try {
    return new URL(/^[a-z]+:\/\//i.test(u) ? u : "https://" + u).hostname.replace(/^www\./, "");
  } catch {
    return u.split("/")[0];
  }
}


export const bare = (u: string) => u.replace(/^https?:\/\/(www\.)?/, "");
