/* 抖音：网页上的视频是哪一个，下载按钮放在哪（设计稿 work/native-buttons/design/douyin.jpg）。
 * 推荐流、精选点开的弹窗：每一格（data-e2e=feed-item）上有 data-e2e-vid=<视频编号>（弹窗打开时和网址的 modal_id 一致）；单个视频页 /video/<编号> 用网址。
 * 交给下载引擎的地址写成 douyin.com/video/<编号>，下载引擎读回的 id 就是视频编号（要带浏览器里的 cookies，没登录也有，插件照常带）。
 * 按钮：视频右边那一列（头像、赞、评论、收藏、分享、听抖音、更多）里分享下面，实心图标 + 「下载」，菜单往左开。 */

export function owner(v, loc = location) {
  const box = v.closest('[data-e2e-vid]');
  let id = box ? box.getAttribute('data-e2e-vid') : '';
  if (!id) id = (loc.pathname.match(/^\/video\/(\d{6,})/) || [])[1] || '';
  if (!/^\d{6,}$/.test(id || '')) return null;
  return { url: `https://www.douyin.com/video/${id}`, key: id, n: 1, of: 1, el: box, match: x => x == null ? null : String(x) === id };
}

export function slots(doc = document) {
  const out = [];
  for (const share of doc.querySelectorAll('[data-e2e="video-player-share"]')) {
    if (!share.getBoundingClientRect().width) continue;
    const box = share.closest('[data-e2e-vid]') || share.closest('[data-e2e="feed-active-video"]');
    const v = box && box.querySelector('video');
    if (!v) continue;
    out.push({ bar: share.parentElement, parent: share.parentElement, after: share, videos: [v], ...(horizontal(share.parentElement, share) ? { style: 'row', align: 'left' } : { style: 'col', side: 'left' }), icon: 'fill', ref: share });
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
