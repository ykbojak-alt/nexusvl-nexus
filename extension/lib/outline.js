/* 网页大纲：复刻整站时每页录一份（outline/pNN.json），给「用 AI 复刻成可改的工程」用（docs/DESIGN.md 第 8 节）。
 * 模型看截图知道长什么样，看大纲知道确切的文字、位置、尺寸、字体、颜色和用到的图片。
 *
 * 写成缩进的文本（比 JSON 省一半 token），一行一个看得见的元素：
 *   标签 [x,y,宽,高] 和父元素不一样的样式 「直接的文字」 src=assets/i3.png href=/about
 * 只套一层、自己没有样式和文字的包装元素跳过（孩子往上提一层）；藏起来的、零大小的不写。最多 2500 行，超过的截掉并注明。
 * 图片（img 和背景图）、内联 SVG、字体都编上本地名字（assets/…），AI 写的工程照这些名字引用，NexusCaptae 把录下的文件复制过去。 */

const MAX_LINES = 2500;
const MAX_TEXT = 300;
const MAX_SVG = 30000;
const SKIP = new Set(['script', 'style', 'noscript', 'template', 'link', 'meta', 'head', 'title', 'nexuscapta-ui', 'nexuscapta-nb', 'source', 'track', 'br', 'wbr']);
/* 记哪些样式：和父元素不一样时才写。值都是算好的（getComputedStyle） */
const PROPS = [
  ['color', 'c'], ['background-color', 'bg'], ['font-family', 'ff'], ['font-size', 'fs'], ['font-weight', 'fw'], ['font-style', 'fst'],
  ['line-height', 'lh'], ['letter-spacing', 'ls'], ['text-align', 'ta'], ['text-transform', 'tt'], ['text-decoration-line', 'td'],
  ['border-radius', 'r'], ['box-shadow', 'sh'], ['opacity', 'op'], ['display', 'd'], ['flex-direction', 'fd'], ['justify-content', 'jc'],
  ['align-items', 'ai'], ['gap', 'gap'], ['padding', 'p'], ['object-fit', 'of'], ['backdrop-filter', 'bf'], ['filter', 'fi'], ['white-space', 'ws'],
];
/* 不继承的样式：父元素的值不算数，和初始值比 */
const INITIAL = {
  'background-color': 'rgba(0, 0, 0, 0)', 'border-radius': '0px', 'box-shadow': 'none', opacity: '1', display: 'block', 'flex-direction': 'row',
  'justify-content': 'normal', 'align-items': 'normal', gap: 'normal', padding: '0px', 'object-fit': 'fill', 'backdrop-filter': 'none', filter: 'none',
  'text-decoration-line': 'none',
};
const INHERITED = new Set(['color', 'font-family', 'font-size', 'font-weight', 'font-style', 'line-height', 'letter-spacing', 'text-align', 'text-transform', 'white-space']);

const round = n => Math.round(n);
const firstFamily = f => (f || '').split(',')[0].trim().replace(/^["']|["']$/g, '');
const extOf = (u, fallback) => ((u.split(/[?#]/)[0].match(/\.([a-z0-9]{2,5})$/i) || [])[1] || fallback).toLowerCase();

export function outline(doc = document) {
  const sx = scrollX, sy = scrollY;
  const assets = new Map();   // 原网址 → assets/…
  const svgs = [];
  const asset = (u, kind) => {
    if (!/^https?:/i.test(u || '')) return '';
    if (!assets.has(u)) assets.set(u, `assets/${kind}${assets.size + 1}.${extOf(u, kind === 'f' ? 'woff2' : 'png')}`);
    return assets.get(u);
  };
  const lines = [];
  let cut = false;

  const styleOf = (el, cs, parent) => {
    const out = [];
    for (const [prop, key] of PROPS) {
      const v = cs.getPropertyValue(prop);
      const base = INHERITED.has(prop) ? (parent ? parent.getPropertyValue(prop) : '') : INITIAL[prop];
      if (!v || v === base) continue;
      if (prop === 'display' && /^(block|inline|inline-block)$/.test(v)) continue;
      out.push(`${key}:${prop === 'font-family' ? firstFamily(v) : v.replace(/\s+/g, ' ')}`);
    }
    const bi = cs.backgroundImage;
    if (bi && bi !== 'none') {
      const u = (bi.match(/url\("?([^")]+)"?\)/) || [])[1];
      if (u) out.push(`bgimg:${asset(u, 'i') || 'inline'} bgsize:${cs.backgroundSize} bgpos:${cs.backgroundPosition}`);
      else if (/gradient/.test(bi)) out.push(`bgimg:${bi.slice(0, 200)}`);
    }
    const bw = cs.borderTopWidth;
    if (bw && bw !== '0px' && cs.borderTopStyle !== 'none') out.push(`border:${bw} ${cs.borderTopStyle} ${cs.borderTopColor}`);
    if (cs.position === 'fixed' || cs.position === 'sticky') out.push(`pos:${cs.position}`);
    return out.join(' ');
  };

  const ownText = el => {
    let t = '';
    for (const n of el.childNodes) if (n.nodeType === 3) t += n.nodeValue;
    t = t.replace(/\s+/g, ' ').trim();
    return t.length > MAX_TEXT ? t.slice(0, MAX_TEXT) + '…' : t;
  };

  const walk = (el, parentCs, depth) => {
    if (lines.length >= MAX_LINES) { cut = true; return; }
    const tag = el.localName;
    if (SKIP.has(tag)) return;
    const cs = getComputedStyle(el);
    if (cs.display === 'none' || cs.visibility === 'hidden' || cs.opacity === '0') return;
    const r = el.getBoundingClientRect();
    if (r.width < 1 || r.height < 1) {
      // 零大小的包装（display: contents 之类）：孩子照样写
      if (cs.display === 'contents') for (const c of el.children) walk(c, parentCs, depth);
      return;
    }
    if (tag === 'svg') {
      const markup = el.outerHTML;
      let ref = '';
      if (markup.length <= MAX_SVG) { ref = `assets/s${svgs.length + 1}.svg`; svgs.push({ name: ref, svg: markup }); }
      lines.push(`${'  '.repeat(depth)}svg [${round(r.left + sx)},${round(r.top + sy)},${round(r.width)},${round(r.height)}]${ref ? ' src=' + ref : ''} ${styleOf(el, cs, parentCs)}`.trimEnd());
      return;
    }
    const style = styleOf(el, cs, parentCs);
    const text = ownText(el);
    const kids = [...el.children];
    // 只套一层、自己没有样式和文字的包装：跳过，孩子往上提一层
    if (!style && !text && kids.length === 1 && !/^(a|button|img|input|textarea|select|video|canvas|picture|h[1-6]|p|li|ul|ol|nav|header|footer|main|section)$/.test(tag)) {
      walk(kids[0], cs, depth);
      return;
    }
    let attrs = '';
    if (tag === 'img') attrs += ` src=${asset(el.currentSrc || el.src, 'i') || 'inline'} alt=${JSON.stringify((el.alt || '').slice(0, 80))}`;
    if (tag === 'video') attrs += ` video${el.poster ? ' poster=' + asset(el.poster, 'i') : ''}`;
    if (tag === 'a' && el.getAttribute('href')) attrs += ` href=${el.getAttribute('href').slice(0, 120)}`;
    if (/^(input|textarea)$/.test(tag)) attrs += ` placeholder=${JSON.stringify((el.placeholder || '').slice(0, 80))}`;
    lines.push(`${'  '.repeat(depth)}${tag} [${round(r.left + sx)},${round(r.top + sy)},${round(r.width)},${round(r.height)}]${style ? ' ' + style : ''}${text ? ' 「' + text + '」' : ''}${attrs}`);
    for (const c of kids) walk(c, cs, depth + 1);
    if (el.shadowRoot) for (const c of el.shadowRoot.children) walk(c, cs, depth + 1);
  };
  if (doc.body) walk(doc.body, null, 0);

  // 用到的字体：网页的 @font-face 里浏览器加载过的那几个
  const fonts = [];
  const loaded = new Set();
  try { for (const f of doc.fonts) if (f.status === 'loaded') loaded.add(`${firstFamily(f.family)}|${f.weight}|${f.style}`); } catch { /* 没有 */ }
  const seen = new Set();
  const visit = rules => {
    for (const rule of rules) {
      if (rule instanceof CSSFontFaceRule) {
        const fam = firstFamily(rule.style.getPropertyValue('font-family'));
        const w = rule.style.getPropertyValue('font-weight') || '400', st = rule.style.getPropertyValue('font-style') || 'normal';
        const u = ((rule.style.getPropertyValue('src') || '').match(/url\("?([^")]+)"?\)/) || [])[1];
        const key = `${fam}|${w}|${st}`;
        if (!u || seen.has(key) || ![...loaded].some(k => k.startsWith(fam + '|'))) continue;
        seen.add(key);
        fonts.push({ family: fam, weight: w, style: st, file: asset(u, 'f') });
      } else if (rule.cssRules) visit(rule.cssRules);
    }
  };
  for (const s of doc.styleSheets) { try { visit(s.cssRules); } catch { /* 读不了的跨域样式表 */ } }

  return {
    url: location.href,
    title: doc.title,
    width: doc.documentElement.clientWidth,
    height: doc.documentElement.scrollHeight,
    text: lines.join('\n') + (cut ? `\n… (outline cut at ${MAX_LINES} lines)` : ''),
    assets: [...assets].map(([url, name]) => ({ url, name })),
    svgs,
    fonts,
  };
}
