/* Instagram：网页上的视频是哪一个帖子，下载按钮放在哪（设计稿 work/native-buttons/design/instagram.jpg）。
 * 靠认帖子：Instagram 的视频元素上没有编号（地址是 blob:），交出去的地址和比对用的是同一个短编号，所以下面几条宁可认不出，也不认错。
 * - 包着视频的链接（原声页、个人主页的格子：视频就在 /reel/<短编号>/ 的链接里）：用它。
 * - 首页信息流、帖子页：帖子（article）里 /p/<短编号>/、/reel/<短编号>/ 的链接；帖子里出现两个不同的编号（推荐的 Reels 一排、引用）时认不出。
 * - Reels 页（/reels/<短编号>/）：每一格里没有自己的链接，网址跟着正在播的那一格换。往下滑时网址先换、上一格的视频还可能跨在中线上，
 *   所以只认窗口正中那一格，而且网址已经稳定了一小段时间（SETTLE），这个视频正在播（或者网址换了以后最后开始播的就是它，用户自己暂停了也认）；
 *   交出去之前除了编号还比时长（sameLength）：网址还停在上一格、正中放的是广告时编号对得上，时长对不上。
 * 编号后面不能再跟一段路径：/reels/audio/<编号>/ 是原声页，原来会认成编号「audio」。
 * 下载引擎读回的 id 是短编号（多张的帖子读回来是列表，列表本身的 id 是短编号）。2026-11-28 实测。
 * 按钮：Reels 右边那一列（赞、评论、转发、分享、收藏、更多）分享下面，线性图标 + 「下载」，菜单往左开；信息流里帖子下面那一排（赞、评论、转发、分享）分享后面。 */

const CODE = /^\/(?:[\w.]+\/)?(p|reel|reels|tv)\/([\w-]{5,})\/?$/;
/* 不是帖子编号的路径（/reels/audio/<编号>/ 原声页） */
const NOT_CODE = /^(audio|explore|saved|tagged|liked_by|comments)$/i;
const SHARE = /^(分享|Share|分享到|Compartir|Partager|Teilen|シェア|공유)$/;

/** 地址里的帖子编号：{kind: 'p' | 'reel', code}；不是帖子地址（原声页、个人主页、带了别的后缀）是 null */
export function codeOf(href, base = 'https://www.instagram.com/') {
  let path = '';
  try {
    const u = new URL(String(href || ''), base);
    if (!/(^|\.)instagram\.com$/.test(u.hostname)) return null;
    path = u.pathname;
  } catch { return null; }
  const m = path.match(CODE);
  if (!m || NOT_CODE.test(m[2])) return null;
  return { kind: m[1] === 'p' ? 'p' : 'reel', code: m[2] };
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
  // 包着视频的链接：就是它
  const wrap = v.closest('a[href]');
  const w = wrap && codeOf(wrap.getAttribute('href'), loc.href);
  if (w) return mk(w, wrap);
  const art = v.closest('article');
  if (art) {
    // 帖子里所有指向帖子的链接（时间、「查看全部评论」……），都是同一个编号才认
    const codes = new Map();
    for (const a of art.querySelectorAll('a[href]')) {
      const c = codeOf(a.getAttribute('href'), loc.href);
      if (c) codes.set(c.code, c);
    }
    if (codes.size === 1) return mk([...codes.values()][0], art);
    if (codes.size > 1) return null;
  }
  // 网址上的编号只给窗口正中、正在播的那一个（Reels 往下滑时网址先换、下一格才到正中）
  const c = codeOf(loc.pathname, loc.href);
  if (c && center(v) && settled(v, loc)) return mk(c, null, v);
  return null;
}
/** byUrl：按网址认出来的那个视频，比对时再比时长（见 sameLength） */
function mk(c, el, byUrl = null) {
  const code = c.code;
  return { url: `https://www.instagram.com/${c.kind}/${code}/`, key: code, n: 1, of: 1, el, byUrl: !!byUrl, match: (x, _thumb, dur) => x == null ? null : String(x) === code && sameLength(byUrl, dur) };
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
  const out = [];
  for (const svg of doc.querySelectorAll('svg[aria-label]')) {
    if (!SHARE.test((svg.getAttribute('aria-label') || '').trim()) || !svg.getBoundingClientRect().width) continue;
    const art = svg.closest('article');
    if (art) {
      // 信息流：那一排是横的（赞、评论、转发、分享），只给带视频的帖子
      const v = art.querySelector('video');
      const item = itemOf(svg.closest('[role=button], button, a') || svg, 3);
      if (!v || !item) continue;
      out.push({ bar: item.parentElement, parent: item.parentElement, after: item, videos: [v], style: 'row', icon: 'line', ref: item, align: 'left' });
      continue;
    }
    // Reels：竖的一列（赞、评论、转发、分享、收藏、更多）；往上找到包着视频的那一层，找这一列对应的视频
    // 分享那一项：往上第一层有 3 个以上看得见的兄弟（Reels 那一列有 6 项；帖子页那一排左边一组是赞、评论、分享）
    const item = itemOf(svg.closest('[role=button], button, a') || svg, 3);
    if (!item) continue;
    let v = null;
    for (let e = item.parentElement; e && e !== document.body && !v; e = e.parentElement) v = e.querySelector('video');
    if (!v) continue;
    // 帖子页（/reel/<短编号>/，没登录时）上那一排是横的（赞、评论、分享 | 收藏），不是 Reels 那种竖的一列
    const row = horizontal(item.parentElement, item);
    out.push({ bar: item.parentElement, parent: item.parentElement, after: item, videos: [v], style: row ? 'row' : 'col', icon: 'line', ref: item, ...(row ? { align: 'left' } : { side: 'left' }) });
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
