/* 小红书：网页上的视频是哪篇笔记。
 * 笔记弹窗：遮罩 .note-detail-mask 上有 note-id，弹窗打开时网址是 /explore/<笔记编号>?xsec_token=…；单独的笔记页没有遮罩，用网址。
 * 下载引擎要网址里的 xsec_token：网址里是这篇笔记就用网址，不是（比如从别的页面打开）就从网页上这篇笔记的链接里找。
 * 下载引擎读回的 id 就是笔记编号。2026-11-28 实测。 */

const NOTE = /\/(?:explore|discovery\/item|search_result|user\/profile\/[0-9a-f]+)\/([0-9a-f]{24})/;

export function owner(v, loc = location) {
  const box = v.closest('#noteContainer, .note-container');
  return box ? note(box, loc) : null;
}

/** 弹窗或笔记页上的这篇笔记（图文笔记没有视频，按钮直接问它）；认不出是 null */
export function note(box, loc = location) {
  if (!box) return null;
  const mask = box.closest('.note-detail-mask');
  const at = (loc.pathname.match(NOTE) || [])[1] || '';
  const id = (mask && mask.getAttribute('note-id')) || at;
  // 网址里也有笔记编号时两边要一样（弹窗里左右换笔记时网址先变、弹窗后换，换到一半认不出）
  if (!/^[0-9a-f]{24}$/.test(id) || (at && id !== at)) return null;
  let url = '';
  if (id === at && /xsec_token=/.test(loc.search)) url = loc.origin + loc.pathname.replace(NOTE, `/explore/${id}`) + loc.search;
  else {
    const a = document.querySelector(`a[href*="${id}"][href*="xsec_token="]`);
    if (a) {
      const u = new URL(a.getAttribute('href'), loc.href);
      url = `${loc.origin}/explore/${id}${u.search}`;
    } else url = `${loc.origin}/explore/${id}`;
  }
  return { url, key: id, n: 1, of: 1, el: box, match: x => x == null ? null : String(x) === id };
}

/** 弹窗或笔记页上正在看的是图文笔记还是视频笔记（#noteContainer 上的 data-type：normal / video） */
export function noteType(box = document.querySelector('#noteContainer')) {
  return box ? box.getAttribute('data-type') || '' : '';
}

/** 图文笔记的图：轮播里每张一格（data-swiper-slide-index），首尾各有一份复制出来的（swiper-slide-duplicate，不算）。
 *  shown 是网页上显示的那一档（webp，比原图小一档），url 是原图：sns-img-qc.xhscdn.com/<fileId>（2026-11-28 实测 1179×2556 的 PNG，显示的是 1080 宽的 webp；
 *  原图可能是 JPEG、PNG、HEIC，服务器给的类型常常是 application/octet-stream，按文件头认），
 *  取不到原图时用 shown。live：实况图的那段小视频（有直链时）。active：正在看的是第几张（从 0 开始） */
export function images(box = document.querySelector('#noteContainer')) {
  if (!box) return null;
  const seen = new Map();
  let active = -1;
  for (const s of box.querySelectorAll('.swiper-slide')) {
    if (s.classList.contains('swiper-slide-duplicate')) continue;
    const k = parseInt(s.getAttribute('data-swiper-slide-index') || '', 10);
    const img = s.querySelector('img');
    const shown = (img && (img.currentSrc || img.src)) || '';
    if (Number.isNaN(k) || seen.has(k) || !/^https?:/.test(shown)) continue;
    const vid = s.querySelector('video');
    const vs = vid ? vid.currentSrc || vid.src || '' : '';
    const url = original(shown);
    // jpg：原图同尺寸的 JPEG（原图是 HEIC 时用它，2026-11-28 实测 HEIC 原图 2268×4032，加参数拿到的 JPEG 也是 2268×4032）
    seen.set(k, { shown, url, jpg: url !== shown ? url + '?imageView2/2/format/jpg/q/95' : '', live: /^https?:/.test(vs) ? vs : '' });
    if (s.classList.contains('swiper-slide-active')) active = k;
  }
  const keys = [...seen.keys()].sort((a, b) => a - b);
  return { list: keys.map(k => seen.get(k)), active: Math.max(0, keys.indexOf(active)) };
}
/** 显示用的地址 http://sns-webpic-qc.xhscdn.com/<日期>/<签名>/<fileId>!nd_dft_…（或 rednotecdn.com）→ 原图地址；认不出的原样返回 */
function original(u) {
  try {
    const x = new URL(u);
    const p = x.pathname.split('/').filter(Boolean);
    // 大陆以外的 rednote.com 用 rednotecdn.com，fileId 一样，原图同样在 sns-img-qc.xhscdn.com 上（2026-11-28 实测）
    if (!/(^|\.)(xhscdn|rednotecdn)\.com$/.test(x.hostname) || p.length < 3 || !/^\d{8,14}$/.test(p[0])) return u;
    const id = p.slice(2).join('/').split('!')[0];
    return id ? `https://sns-img-qc.xhscdn.com/${id}` : u;
  } catch { return u; }
}

/* ---------------- 互动栏里的下载按钮（设计稿 work/native-buttons/design/xiaohongshu.jpg） ----------------
 * 笔记弹窗和单独的笔记页：互动栏（点赞、收藏、评论 | 分享）里评论和分享之间，24px 线性图标。视频笔记下视频，图文笔记下图片（video 是空的，image: true）。 */
export function slots(doc = document) {
  const box = doc.querySelector('#noteContainer');
  if (!box) return [];
  const share = box.querySelector('.interact-container .buttons .share-wrapper, .engage-bar .buttons .share-wrapper');
  if (!share) return [];
  // 图文笔记（data-type=normal）下图片，实况图里也有 <video>，不当成视频笔记
  const image = noteType(box) === 'normal';
  const v = image ? null : box.querySelector('video');
  if (!image && !v) return [];
  const chat = box.querySelector('.chat-wrapper');
  return [{ bar: share.parentElement, parent: share.parentElement, before: share, videos: v ? [v] : [], style: 'xhs', ref: chat || share, image, box, align: 'right' }];
}

/* 和小红书互动栏的图标一样：24px、同一个颜色（--c，取评论图标的颜色）；悬停变深（小红书自己的图标悬停只变深，不加底色）。
 * 和分享之间的距离取分享自己的左边距 */
export const CSS = `
:host { display: flex; align-items: center; flex: none; margin-left: var(--gap, 16px); }
.b.xhs { height: 24px; color: var(--c, #333); }
.b.xhs .ico, .b.xhs .ico svg { width: 24px; height: 24px; }
.b.xhs[aria-expanded="true"] { color: var(--ch, #000); }
@media (hover: hover) and (pointer: fine) {
  .b.xhs:hover { color: var(--ch, #000); }
}
`;

/** 文件名、卡片上用：笔记标题和作者 */
export function imageMeta(box) {
  return {
    title: (box.querySelector('#detail-title, .title')?.textContent || '').trim(),
    author: (box.querySelector('.author-wrapper .username, .author .name')?.textContent || '').trim(),
  };
}
