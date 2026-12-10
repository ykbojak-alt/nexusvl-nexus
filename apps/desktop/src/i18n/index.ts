// UI localization. English source strings are keys in t(), tx(), or N_().
import { createElement, Fragment, type ReactNode } from "react";
import type { Key } from "./keys";

export type { Key };

export const LANGS = [
  { code: "en", name: "English" },
  { code: "ru", name: "Русский" },
  { code: "de", name: "Deutsch" },
  { code: "es", name: "Español" },
  { code: "fr", name: "Français" },
  { code: "ja", name: "日本語" },
  { code: "ko", name: "한국어" },
] as const;
export type Lang = (typeof LANGS)[number]["code"];

const LANG_CODES = new Set<string>(LANGS.map((l) => l.code));

type Entry = string | Partial<Record<Intl.LDMLPluralRule, string>>;
type Dict = Record<string, Entry>;
export type Params = Record<string, string | number>;
export type Catalogs = Record<string, () => Promise<unknown>>;

let loaders: Catalogs = {};
let cur: Lang = "en";
let dict: Dict = {};
let en: Dict = {};
let rules = new Intl.PluralRules("en");
const enRules = new Intl.PluralRules("en");
const cache = new Map<Lang, Dict>();

// Backend site names and saved preset steps still use the legacy wire format.
// Escaped code points keep those protocol values out of source text.
const storedNameAliases: Record<string, string> = {
  "\u54d4\u54e9\u54d4\u54e9": "Bilibili",
  "\u6296\u97f3": "Douyin",
  "\u5fae\u535a": "Weibo",
  "\u5c0f\u7ea2\u4e66": "RedNote",
  "\u5feb\u624b": "Kuaishou",
  "\u5fae\u4fe1": "WeChat",
  "\u817e\u8baf\u89c6\u9891": "Tencent Video",
  "\u7231\u5947\u827a": "iQIYI",
  "\u4f18\u9177": "Youku",
  "\u897f\u74dc\u89c6\u9891": "Xigua Video",
  "\u77e5\u4e4e": "Zhihu",
  "\u8292\u679cTV": "Mango TV",
  "\u7f51\u6613\u4e91\u97f3\u4e50": "NetEase Cloud Music",
  "\u559c\u9a6c\u62c9\u96c5": "Ximalaya",
  "\u672c\u5730": "Local",
  "AI \u52a9\u624b": "AI assistant",
  "\u547d\u4ee4\u884c": "Command line",
};

export function setCatalogs(c: Catalogs): void {
  loaders = c;
}

export function parseLang(s?: string | null): Lang | null {
  if (!s) return null;
  const code = s.trim().replace(/_/g, "-").toLowerCase().split(/[.@]/)[0].split("-")[0];
  return LANG_CODES.has(code) ? (code as Lang) : null;
}

export const lang = (): Lang => cur;

export const sourceName = (key: string): string => storedNameAliases[key] ?? key;

async function loadDict(l: Lang): Promise<void> {
  if (cache.has(l)) return;
  const files = Object.entries(loaders).filter(([p]) => p.includes(`/locales/${l}/`));
  const parts = (await Promise.all(files.map(([, load]) => load()))) as Dict[];
  cache.set(l, Object.assign({}, ...parts));
}

export async function loadLang(l: Lang): Promise<void> {
  // Always load the English catalog alongside a non-English one: `setLang`
  // points `en` at it for fallback, and every non-en localization relies on
  // it for any key its own catalog lacks (the ×5 catalogs cover `common` but
  // not the smaller parts yet).
  await Promise.all([loadDict(l), l === "en" ? undefined : loadDict("en")]);
}

export function setLang(l: Lang): void {
  const next = cache.get(l);
  if (!next) throw new Error(`The ${l} catalog has not loaded`);
  cur = l;
  dict = next;
  // `en` is the fallback catalog for every non-English language (used when a
  // key is missing from the active catalog). English itself is its own source.
  en = l === "en" ? next : (cache.get("en") ?? {});
  rules = new Intl.PluralRules(l);
  if (typeof document !== "undefined") document.documentElement.lang = l;
}

export async function loadAndSetLang(l: Lang): Promise<void> {
  await loadLang(l);
  setLang(l);
}

const source = (key: string) => {
  const i = key.indexOf("§");
  return i < 0 ? key : key.slice(0, i);
};

function form(entry: Entry, pluralRules: Intl.PluralRules, n: unknown): string {
  if (typeof entry === "string") return entry;
  return entry[typeof n === "number" ? pluralRules.select(n) : "other"] ?? entry.other ?? "";
}

function lookup(key: string, n: unknown): string {
  const translated = dict[key];
  if (translated !== undefined) return form(translated, rules, n);
  const fallback = en[key];
  if (fallback !== undefined) return form(fallback, enRules, n);
  return source(key);
}

function fill(template: string, params: Params): string {
  return template.replace(/\{(\w+)\}/g, (match, name: string) => {
    const value = params[name];
    return value === undefined ? match : String(value);
  });
}

export function t(key: Key, params?: Params): string {
  return tAny(key, params);
}

export function tAny(key: string, params?: Params): string {
  const normalized = sourceName(key);
  const template = lookup(normalized, params?.n);
  return params ? fill(template, params) : template;
}

export const N_ = <K extends Key>(key: K): K => key;

export const joinList = (items: readonly string[]) => items.join(t(", §legacy-4211d0cc"));

// Decimal separator by locale: comma for the continental-European and
// most other non-English locales, dot for English and East-Asian ones.
const COMMA_DECIMAL = new Set<string>(["ru", "de", "es", "fr", "ko"]);

export const decimal = (value: number, digits: number) => {
  const result = value.toFixed(digits);
  return COMMA_DECIMAL.has(cur) ? result.replace(".", ",") : result;
};

type Rich = Record<string, ReactNode | ((inner: ReactNode) => ReactNode)>;

export function tx(key: Key, params: Rich): ReactNode {
  const template = lookup(key, params.n);
  return createElement(Fragment, null, ...rich(template, params));
}

function rich(template: string, params: Rich): ReactNode[] {
  const out: ReactNode[] = [];
  const re = /<(\w+)>([\s\S]*?)<\/\1>|\{(\w+)\}/g;
  let last = 0;
  let match: RegExpExecArray | null;
  while ((match = re.exec(template))) {
    if (match.index > last) out.push(template.slice(last, match.index));
    if (match[1]) {
      const render = params[match[1]];
      const inner = createElement(Fragment, null, ...rich(match[2], params));
      out.push(typeof render === "function" ? render(inner) : inner);
    } else {
      const value = params[match[3]];
      if (value === undefined) out.push(match[0]);
      else if (typeof value === "string" || typeof value === "number") out.push(String(value));
      else out.push(value as ReactNode);
    }
    last = re.lastIndex;
  }
  if (last < template.length) out.push(template.slice(last));
  return out;
}
