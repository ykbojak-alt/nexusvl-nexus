// 输入框里的链接识别：粘贴后马上告诉用户这是什么、会怎么下。只用来显示，真正的判断在后端（detect.rs）。
import { t, tAny } from "@/i18n";
import { host } from "./format";

export type LinkKind = "page" | "hls" | "file";
export type Detected = {
  /** 补全了 https:// 的网址，加任务时用它 */
  url: string;
  host: string;
  kind: LinkKind;
  /** 「YouTube 视频」「MP4 文件」（按当前语言，detect 时生成） */
  label: string;
  /** 一句说明：会怎么下 */
  note: string;
  /** 站点代号，给 SiteIcon 用 */
  site?: string;
  /** 这一次还不支持（视频号），不让提交 */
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

/** 用户常常复制不带 https:// 的地址（youtube.com/watch?v=…），这里补上。不像网址时返回 null */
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

/** 视频号：用户决定这次先提示暂不支持 */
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

/** 后端 errors.rs 的 site_name 认得、上面那张表里没有的网站（只给 siteLabel 用：不改输入框的识别和网站图标） */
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

/** 任务来自哪个网站：「YouTube」「哔哩哔哩」「芒果TV」，不认识的显示域名。
 *  返回的是存下来的原文（判断「是不是 YouTube」用它），显示时 tAny(…)。
 *  named：后端在失败信息里给的名字（Failure.site，和那句说法用的是同一个），有就用它。
 *  先按域名认、再按站点代号：后端给抖音的代号是 tiktok（和 TikTok 共用图标），先看代号会在读取时显示成「TikTok」 */
export function siteLabel(plat: string | null | undefined, url: string, named?: string | null): string {
  if (named) return named;
  const h = host(url);
  const s = siteOf(h);
  if (s) return s[1];
  if (plat && NAMES[plat]) return NAMES[plat];
  const m = MORE.find(([d]) => h === d || h.endsWith("." + d));
  return m ? m[1] : h;
}
