/* Facebook：网页上的视频是哪一个，下载按钮放在哪。
 * 靠认帖子：Facebook 的视频元素上没有编号（地址是 blob:），交出去的地址和比对用的是同一个编号，所以下面几条宁可认不出，也不认错。
 * - 包着视频的链接（/reel/<编号>、/videos/<编号>、watch?v=<编号>）：用它；视频外层带 data-video-id 的也用它。
 * - 信息流里的视频帖子（aria-posinset 那一层，或 role=article）：只认帖子头上（DOM 里在视频前面）、不在评论里的这几种链接，几个链接是同一个编号才认。
 *   原来取帖子里第一个这样的链接：评论区里别人贴的 Reel 也算进去了；帖子头上的时间链接在鼠标停上去之前常是「#」，这时认不出（不下、说明原因）。
 * - Reels（/reel/<编号>）、/watch/?v=<编号>、/<主页>/videos/<编号>：网址跟着正在播的那一个换。只认窗口正中、正在播的那一个，
 *   而且网址已经稳定了一小段时间（往下滑时网址先换、上一格的视频还可能跨在中线上）；用户自己暂停了，网址换了以后最后开始播的就是它也认。
 *   交出去之前除了编号还比时长（sameLength）：网址还停在上一格、正中放的是广告时编号对得上，时长对不上。
 * 下载引擎读回的 id 就是视频编号（2026-11-28 实测 /reel/）。
 * 按钮：Reels 右边那一列（赞、评论、分享、更多）分享下面，线性图标 + 「下载」，菜单往左开。信息流里的帖子先用浮在视频上的按钮组（只认对了帖子）。 */

// 分享按钮的名字是「分享」或「分享，173次分享」；「分享对象： 公开」（作者那一行的公开范围）不是
const SHARE = /^(分享|Share|Compartir|Partager|Teilen|シェア|공유)\s*([，,、:：]\s*[\d.,\s]+.*)?$/;
const POST = '[aria-posinset], [role=article]';

/** 地址里的视频编号：/reel/<编号>、/<主页>/videos/<编号>、/watch/?v=<编号>；不是视频地址是 '' */
export function idOfUrl(href, base = 'https://www.facebook.com/') {
  try {
    const u = new URL(String(href || ''), base);
    if (!/(^|\.)facebook\.com$/.test(u.hostname)) return '';
    return (u.pathname.match(/\/(?:reel|videos)\/(\d{6,})(?=\/|$)/) || [])[1] || (u.pathname.startsWith('/watch') ? (u.searchParams.get('v') || '').match(/^\d{6,}$/)?.[0] || '' : '');
  } catch { return ''; }
}

/* ---- 网址稳定了没有、哪个视频最后开始播（Reels 往下滑时网址先换，见上面）。第一次用到时才开始记 ---- */
const SETTLE = 700;
let watching = false, seen = { href: '', at: 0 }, lastPlay = null;
function noteHref(href) {
  if (href !== seen.href) seen = { href, at: performance.now() };
}
function watch(loc) {
  if (watching) return;
  watching = true;
  noteHref(loc.href);
  const t = setInterval(() => noteHref(location.href), 200);
  if (t && t.unref) t.unref(); // 只在 node 里跑测试时有（scripts/test-extension.mjs 跑完能退出）
  document.addEventListener('play', e => { if (e.target instanceof HTMLVideoElement) lastPlay = { v: e.target, at: performance.now() }; }, true);
}
/** 这个视频是不是「网址说的那一个」：网址稳定了 SETTLE 毫秒，它在播，或者网址换了前后最后开始播的就是它 */
function settled(v, loc) {
  watch(loc);
  noteHref(loc.href);
  if (performance.now() - seen.at < SETTLE) return false;
  if (!v.paused) return true;
  return !!lastPlay && lastPlay.v === v && lastPlay.at >= seen.at - 1000;
}
/** 跨在窗口中线上，而且没有别的正在播的视频也跨在中线上 */
function center(v) {
  const hit = x => { const r = x.getBoundingClientRect(); return r.height > 0 && r.top < innerHeight / 2 && r.bottom > innerHeight / 2; };
  if (!hit(v)) return false;
  for (const o of document.querySelectorAll('video')) if (o !== v && !o.paused && hit(o)) return false;
  return true;
}

export function owner(v, loc = location) {
  // 视频自己带的：包着它的链接、外层的 data-video-id
  const wrap = v.closest('a[href]');
  const w = wrap ? idOfUrl(wrap.getAttribute('href'), loc.href) : '';
  if (w) return mk(w, wrap);
  const tagged = v.closest('[data-video-id]');
  const t = tagged ? (tagged.getAttribute('data-video-id') || '').match(/^\d{6,}$/)?.[0] : '';
  if (t) return mk(t, tagged);
  const post = v.closest(POST);
  if (post) {
    // 帖子头上的链接：在视频前面、属于这条帖子本身（不在评论这类里面一层的 article 里）
    const ids = new Set();
    for (const a of post.querySelectorAll('a[href]')) {
      if (a.closest(POST) !== post || !(a.compareDocumentPosition(v) & Node.DOCUMENT_POSITION_FOLLOWING)) continue;
      const id = idOfUrl(a.getAttribute('href'), loc.href);
      if (id) ids.add(id);
    }
    if (ids.size === 1) return mk([...ids][0], post);
    if (ids.size > 1) return null;
    // 一个也没有（时间链接还是「#」）：信息流里认不出；Reels、视频页上整块也可能是 role=article，往下按网址认
  }
  // 网址是视频地址时（Reels、视频页）才按网址认；信息流的网址是首页，不会走到这里
  const id = idOfUrl(loc.href);
  if (id && center(v) && settled(v, loc)) return mk(id, null, v);
  return null;
}
/** byUrl：按网址认出来的那个视频，比对时再比时长（见 sameLength） */
function mk(id, el, byUrl = null) {
  return { url: `https://www.facebook.com/reel/${id}`, key: id, n: 1, of: 1, el, byUrl: !!byUrl, match: (x, _thumb, dur) => x == null ? null : String(x) === id && sameLength(byUrl, dur) };
}
/** 按网址认出来的（网址和视频之间没有别的证据）：再比一次时长。网页上这个视频的时长和下载引擎读回的差太多，就不是同一个
 *  （网址还停在上一格、正中放的是广告）。两边有一边不知道时长时不比 */
function sameLength(v, d) {
  const a = v ? v.duration : NaN;
  if (!isFinite(a) || !(a > 0) || !(d > 0)) return true;
  return Math.abs(a - d) <= Math.max(1.5, 0.03 * Math.max(a, d));
}

function itemOf(el, min) {
  for (let e = el; e && e.parentElement && e !== document.body; e = e.parentElement) {
    if ([...e.parentElement.children].filter(c => c.getBoundingClientRect().width > 0).length >= min) return e;
  }
  return null;
}

export function slots(doc = document) {
  if (!/^\/reel\//.test(location.pathname)) return [];
  const out = [];
  for (const b of doc.querySelectorAll('[role=button][aria-label]')) {
    if (!SHARE.test((b.getAttribute('aria-label') || '').trim()) || !b.getBoundingClientRect().width) continue;
    const item = itemOf(b, 3);
    if (!item) continue;
    let v = null;
    for (let e = item.parentElement; e && e !== document.body && !v; e = e.parentElement) v = e.querySelector('video');
    if (!v) continue;
    // Reels 的分享在视频旁边竖的那一列；横着的（作者那一行之类）不要
    if (horizontal(item.parentElement, item)) continue;
    out.push({ bar: item.parentElement, parent: item.parentElement, after: item, videos: [v], style: 'col', side: 'left', icon: 'line', ref: item });
  }
  return out;
}
/** 那一排是横的还是竖的：分享那一项旁边有没有和它在同一行的兄弟（有就是横的） */
function horizontal(bar, item) {
  const r = item.getBoundingClientRect();
  return [...bar.children].some(c => {
    if (c === item || c.localName === 'nexuscapta-nb') return false;
    const q = c.getBoundingClientRect();
    return q.width > 0 && Math.abs(q.left - r.left) > r.width / 2 && Math.abs(q.top + q.height / 2 - (r.top + r.height / 2)) < r.height / 2;
  });
}
export const CSS = ``;
