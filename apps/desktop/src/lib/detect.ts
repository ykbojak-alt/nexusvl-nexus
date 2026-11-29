
import { t, tAny } from "@/i18n";
import { host } from "./format";

export type LinkKind = "page" | "hls" | "file";
export type Detected = {

  url: string;
  host: string;
  kind: LinkKind;

  label: string;

  note: string;

  site?: string;

  unsupported?: boolean;
};

/** [domain, display name, site id]. Display names are English source strings. */
const SITES: [string, string, string][] = [
  ["youtube.com", "YouTube", "youtube"],
  ["youtu.be", "YouTube", "youtube"],
  ["bilibili.com", "Bilibili", "bilibili"],
  ["b23.tv", "Bilibili", "bilibili"],
  ["douyin.com", "Douyin", "douyin"],
  ["tiktok.com", "TikTok", "tiktok"],
  ["x.com", "X", "x"],
  ["twitter.com", "X", "x"],
  ["instagram.com", "Instagram", "instagram"],
  ["vimeo.com", "Vimeo", "vimeo"],
  ["xiaohongshu.com", "RedNote", "xiaohongshu"],
  ["rednote.com", "RedNote", "xiaohongshu"],
  ["weibo.com", "Weibo", "weibo"],
];

const NAMES: Record<string, string> = Object.fromEntries(SITES.map(([, n, k]) => [k, n]));

function siteOf(h: string) {
  return SITES.find(([d]) => h === d || h.endsWith("." + d));
}


export function normalizeUrl(input: string): string | null {
  const s = input.trim();
  if (!s || /\s/.test(s)) return null;
  const full = /^[a-z][a-z0-9+.-]*:\/\//i.test(s) ? s : /^[\w-]+(\.[\w-]+)+([/:?#]|$)/.test(s) ? "https://" + s : null;
  if (!full) return null;
  try {
    const u = new URL(full);
    if (!/^(https?|ftp):$/.test(u.protocol) || !u.hostname.includes(".")) return null;
    return full;
  } catch {
    return null;
  }
}


const isChannels = (u: URL) => u.hostname === "channels.weixin.qq.com" || (u.hostname.endsWith("weixin.qq.com") && u.pathname.startsWith("/sph"));

export function detect(input: string): Detected | null {
  const url = normalizeUrl(input);
  if (!url) return null;
  const u = new URL(url);
  const h = u.hostname.replace(/^www\./, "");
  const p = u.pathname.toLowerCase();
  if (isChannels(u)) return { url, host: h, kind: "page", label: t("WeChat Channels"), note: t("Not supported yet"), unsupported: true };
  const s = siteOf(h);
  if (s) return { url, host: h, kind: "page", label: t("{site} video", { site: tAny(s[1]) }), note: t("Picks the best quality automatically"), site: s[2] };
  if (p.endsWith(".m3u8")) return { url, host: h, kind: "hls", label: t("Online video (M3U8)"), note: t("Choose the quality once it loads. Saved as MP4.") };
  const m = p.match(/\.(mp4|mov|webm|mkv|mp3|m4a|flac|wav|png|jpe?g|webp|avif|gif)$/);
  if (m) return { url, host: h, kind: "file", label: t("{fmt} file", { fmt: m[1].toUpperCase() }), note: t("Downloads directly. You can pause and resume.") };
  return { url, host: h, kind: "page", label: t("Web page§legacy-005074b6"), note: t("Finds the videos on the page") };
}


const MORE: [string, string][] = [
  ["iesdouyin.com", "Douyin"],
  ["fb.watch", "Facebook"],
  ["facebook.com", "Facebook"],
  ["twitch.tv", "Twitch"],
  ["weibo.cn", "Weibo"],
  ["xhslink.com", "RedNote"],
  ["rednote.com", "RedNote"],
  ["kuaishou.com", "Kuaishou"],
  ["reddit.com", "Reddit"],
  ["soundcloud.com", "SoundCloud"],
  ["dailymotion.com", "Dailymotion"],
  ["threads.net", "Threads"],
  ["threads.com", "Threads"],
  ["weixin.qq.com", "WeChat"],
  ["v.qq.com", "Tencent Video"],
  ["iqiyi.com", "iQIYI"],
  ["youku.com", "Youku"],
  ["nicovideo.jp", "niconico"],
  ["ixigua.com", "Xigua Video"],
  ["zhihu.com", "Zhihu"],
  ["acfun.cn", "AcFun"],
  ["mgtv.com", "Mango TV"],
  ["music.163.com", "NetEase Cloud Music"],
  ["ximalaya.com", "Ximalaya"],
  ["patreon.com", "Patreon"],
  ["flickr.com", "Flickr"],
  ["pixiv.net", "pixiv"],
  ["9gag.com", "9GAG"],
  ["imgur.com", "Imgur"],
  ["lemon8-app.com", "Lemon8"],
];





export function siteLabel(plat: string | null | undefined, url: string, named?: string | null): string {
  if (named) return named;
  const h = host(url);
  const s = siteOf(h);
  if (s) return s[1];
  if (plat && NAMES[plat]) return NAMES[plat];
  const m = MORE.find(([d]) => h === d || h.endsWith("." + d));
  return m ? m[1] : h;
}
