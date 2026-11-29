/* YouTube：网页上的视频是哪个视频。
 * - 看视频页的播放器（#movie_player）：网址里的 v=，和 ytd-watch-flexy 的 video-id 一致才算（不刷新换视频时网址先变、播放器后换）
 * - Shorts：每一格（ytd-reel-video-renderer）里第一个「/shorts/编号」链接，和网址一致才算（往下滑时同样是先变网址）
 * - 首页、搜索页鼠标停在缩略图上播放的预览：预览（ytd-video-preview）里的视频链接
 * 下载引擎读回的 id 就是视频编号。2026-11-28 实测。 */

const ID = /^[A-Za-z0-9_-]{11}$/;
/* Shorts 的一格：YouTube 同时在用两种版式，名字不一样（2026-11-28 实测，开 8 次碰到 1 次 -cow 的） */
const REEL = 'ytd-reel-video-renderer, ytd-reel-video-renderer-cow';
function idOf(href) {
  try {
    const u = new URL(href, location.href);
    const v = u.searchParams.get('v') || (u.pathname.match(/^\/shorts\/([^/?#]+)/) || [])[1] || '';
    return ID.test(v) ? v : '';
  } catch { return ''; }
}
const mk = (id, url, extra = {}) => ({ url, key: id, n: 1, of: 1, match: x => x == null ? null : String(x) === id, ...extra });

export function owner(v, loc = location) {
  const prev = v.closest('ytd-video-preview');
  if (prev) {
    const id = idOf(prev.querySelector('a[href*="watch?v="], a[href*="/shorts/"]')?.getAttribute('href') || '');
    return id ? mk(id, `https://www.youtube.com/watch?v=${id}`, { preview: true }) : null;
  }
  const reel = v.closest(REEL);
  if (reel) {
    const id = idOf(reel.querySelector('a[href*="/shorts/"]')?.getAttribute('href') || '');
    const at = (loc.pathname.match(/^\/shorts\/([^/?#]+)/) || [])[1];
    if (!id || (at && at !== id)) return null;
    return mk(id, `https://www.youtube.com/shorts/${id}`, { shorts: true });
  }
  if (v.closest('#movie_player') && loc.pathname === '/watch') {
    const id = new URLSearchParams(loc.search).get('v') || '';
    const now = document.querySelector('ytd-watch-flexy')?.getAttribute('video-id');
    if (!ID.test(id) || (now && now !== id)) return null;
    // 网址原样交出去（带着 list=，NexusCaptae 默认只下这一个、记下它属于哪个播放列表）
    return mk(id, loc.href);
  }
  // 小窗播放（回到首页时继续播的那个）、别的地方：认不出
  return null;
}

/* ---------------- 操作栏里的下载按钮（设计稿 work/native-buttons/design/youtube.jpg、youtube-shorts.jpg） ----------------
 * 看视频页：点赞左边（操作栏最前面），「[NexusCaptae 标] 下载 ⌄」，和分享同一种 40px 胶囊。带 NexusCaptae 的标：YouTube Premium 自己也有一个「下载」，要分得出来。
 * Shorts：右边那一列，分享下面，48px 圆钮 + 一行小字，菜单往左开。首页、搜索页的悬停预览不加（浮动按钮组照旧）。 */
const SHARE = /^(分享|分享到|共用|Share|Teilen|Compartir|Partager|共有|공유)$/;
export function slots(doc = document) {
  const out = [];
  if (location.pathname === '/watch') {
    const bar = doc.querySelector('ytd-watch-metadata #top-level-buttons-computed');
    const v = doc.querySelector('#movie_player video');
    if (bar && v) out.push({ bar, parent: bar, first: true, videos: [v], style: 'yt', ref: bar.querySelector('button'), align: 'left' });
  }
  for (const reel of doc.querySelectorAll(REEL)) {
    const bar = reel.querySelector('reel-action-bar-view-model');
    const v = reel.querySelector('video');
    if (!bar || !v) continue;
    const kids = [...bar.children].filter(k => k.localName !== 'nexuscapta-nb');
    const share = kids.find(k => SHARE.test((k.querySelector('button')?.getAttribute('aria-label') || '').trim()));
    // 找不到分享（换了语言、改版）：放在最后那个头像前面
    const after = share || null;
    const before = share ? null : kids.find(k => k.localName === 'pivot-button-view-model') || null;
    out.push({ bar, parent: bar, after, before, videos: [v], style: 'shorts', ref: (share || kids[0])?.querySelector('button'), side: 'left', height: (share || kids[0])?.getBoundingClientRect().height || 78 });
  }
  return out;
}

/* 样子照 YouTube 自己的按钮（2026-11-28 量的）：看视频页 40px 高、圆角 20、底色 rgba(0,0,0,.05)、Roboto 500 14px；深色主题（html[dark]）底色 rgba(255,255,255,.1)。
 * Shorts 48px 圆钮、图标 24px，下面 12px 的字 */
export const CSS = `
:host { display: inline-flex; flex: none; }
.b { font-family: "Roboto", "Arial", sans-serif; }
.b.yt { height: 40px; margin-right: 8px; padding: 0 12px 0 10px; gap: 6px; border-radius: 20px; font-size: 14px; font-weight: 500; line-height: 40px; white-space: nowrap;
  color: #0f0f0f; background-color: rgba(0, 0, 0, 0.05); }
.b.yt .ico, .b.yt .ico svg { width: 20px; height: 20px; }
.b.yt .chev svg { width: 16px; height: 16px; }
.b.yt[aria-expanded="true"] { background-color: rgba(0, 0, 0, 0.1); }
.b.yt:active { background-color: rgba(0, 0, 0, 0.15); }
:host-context(html[dark]) .b.yt { color: #f1f1f1; background-color: rgba(255, 255, 255, 0.1); }
:host-context(html[dark]) .b.yt[aria-expanded="true"] { background-color: rgba(255, 255, 255, 0.2); }
.b.shorts { flex-direction: column; gap: 4px; padding-top: 0; font-size: 12px; line-height: 18px; color: #0f0f0f; }
.b.shorts .c { display: flex; align-items: center; justify-content: center; width: 48px; height: 48px; border-radius: 24px; background-color: rgba(0, 0, 0, 0.05); }
.b.shorts .ico, .b.shorts .ico svg { width: 24px; height: 24px; }
.b.shorts[aria-expanded="true"] .c { background-color: rgba(0, 0, 0, 0.1); }
:host-context(html[dark]) .b.shorts { color: #f1f1f1; }
:host-context(html[dark]) .b.shorts .c { background-color: rgba(255, 255, 255, 0.1); }
:host-context(html[dark]) .b.shorts[aria-expanded="true"] .c { background-color: rgba(255, 255, 255, 0.2); }
@media (hover: hover) and (pointer: fine) {
  .b.yt:hover { background-color: rgba(0, 0, 0, 0.1); }
  :host-context(html[dark]) .b.yt:hover { background-color: rgba(255, 255, 255, 0.2); }
  .b.shorts:hover .c { background-color: rgba(0, 0, 0, 0.1); }
  :host-context(html[dark]) .b.shorts:hover .c { background-color: rgba(255, 255, 255, 0.2); }
}
`;
