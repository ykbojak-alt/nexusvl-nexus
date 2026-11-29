/* Extension i18n: English source strings in code (tr('Download all'), tr('{n} videos', { n }), tr('Sign in to {site}', { site})),
 * dictionaries en/ru (+de/es/fr/ja/ko) under lib/i18n/<lang>.json (scripts/i18n.py checks/exports/imports), see docs/I18N.md.
 * - Counted sentences name the count n; dictionaries write {"one": …, "other": …}
 * - Same source needing different translations: append "§note"; stripped for English display
 * - CJK spacing kept for Japanese: placeholder adjacent to CJK with alphanumeric start/end gets an auto space
 * - Module-top constants marked N_('…'), rendered via tr(x); non-literal source (site names…) via tAny
 * Language is set by the host (background.js syncLang) — matches NexusVL's actual language so extension
 * errors/task records stay in one language. Without NexusVL/never connected: browser UI language. */

let cur = 'en';
let dict = {};
let en = {};
let rules = new Intl.PluralRules('en');
const enRules = new Intl.PluralRules('en');

/** Language code → supported code ('en'|'ru'|'de'|'es'|'fr'|'ja'|'ko'); unsupported → null */
export function parseLang(s) {
  if (!s) return null;
  const p = String(s).trim().replace(/_/g, '-').toLowerCase().split(/[.@]/)[0].split('-');
  return ['en', 'ru', 'de', 'es', 'fr', 'ja', 'ko'].includes(p[0]) ? p[0] : null;
}

/** Browser UI language (unsupported → English) */
export const browserLang = () => parseLang(chrome.i18n.getUILanguage()) || 'en';

export const lang = () => cur;

async function load(l) {
  try {
    return await (await fetch(chrome.runtime.getURL(`lib/i18n/${l}.json`))).json();
  } catch {
    return {};
  }
}

/** Switch language: load dictionaries first, then switch */
export async function setLang(code) {
  const l = parseLang(code) || 'en';
  const needEn = l !== 'en';
  const [d, e] = await Promise.all([load(l), needEn ? load('en') : {}]);
  cur = l;
  dict = d;
  en = l === 'en' ? d : e;
  rules = new Intl.PluralRules(l);
}

const source = k => { const i = k.indexOf('§'); return i < 0 ? k : k.slice(0, i); };
const form = (e, r, n) => typeof e === 'string' ? e : (e[typeof n === 'number' ? r.select(n) : 'other'] ?? e.other ?? '');

function lookup(key, n) {
  if (dict[key] !== undefined) return [form(dict[key], rules, n), cur === 'ja'];
  if (cur !== 'en' && en[key] !== undefined) return [form(en[key], enRules, n), false];
  return [source(key), true];
}

const CJK = /[㐀-䶿一-鿿豈-﫿぀-ヿ]/;
const ALNUM = /[A-Za-z0-9]/;
const gap = (a, b) => !!a && !!b && ((CJK.test(a) && ALNUM.test(b)) || (ALNUM.test(a) && CJK.test(b)));

/** Non-literal source: use translation if present, otherwise return as-is */
export function tAny(key, params) {
  const [tpl, cjk] = lookup(key, params && params.n);
  if (!params) return tpl;
  return tpl.replace(/\{(\w+)\}/g, (m, name, off) => {
    if (params[name] === undefined) return m;
    const v = String(params[name]);
    if (!cjk) return v;
    return (gap(tpl[off - 1], v[0]) ? ' ' : '') + v + (gap(v[v.length - 1], tpl[off + m.length]) ? ' ' : '');
  });
}

/** UI text: write source as a literal tr('…'); scripts/i18n.py finds them in sources */
export const tr = tAny;

/** Only mark "this string goes to the dictionary", return as-is */
export const N_ = k => k;

/** List: Japanese uses "、", other languages use ", " */
export const joinList = items => items.join(tr(', '));

/** Decimal number with the UI-language decimal point (de/es/fr use a comma) */
export const decimal = (x, digits) => {
  // round with toFixed, same as before (Intl.NumberFormat rounds some values differently)
  const s = x.toFixed(digits);
  return cur === 'de' || cur === 'es' || cur === 'fr' ? s.replace('.', ',') : s;
};
