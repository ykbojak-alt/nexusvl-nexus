





import { LANGS, lang, loadAndSetLang, parseLang, setCatalogs, type Lang } from "@/i18n";
import { en, setCopy, type Copy } from "./copy";

setCatalogs(import.meta.glob("../i18n/locales/*/*.json", { import: "default" }));
const siteCopy = import.meta.glob<Copy>("./locales/*.json", { import: "default" });

export { LANGS, lang, type Lang };


export const slugOf = (l: Lang) => l.toLowerCase();
const fromSlug = (s: string): Lang | null => LANGS.find((x) => slugOf(x.code) === s.toLowerCase())?.code ?? null;


export function langFromPath(): Lang | null {
  const s = location.pathname.split("/").filter(Boolean)[0];
  return s ? fromSlug(s) : null;
}


export function pickLang(): Lang {
  const p = langFromPath();
  if (p) return p;
  for (const x of navigator.languages ?? [navigator.language]) {
    const l = parseLang(x);
    if (l) return l;
  }
  return "en";
}


export const urlOf = (l: Lang) => `/${slugOf(l)}/${location.search}${location.hash}`;


export async function applyLang(l: Lang): Promise<void> {
  // The marketing site copy exists only for en + ru; every other UI language
  // falls back to the English copy rather than the Russian one (using `ru`
  // for de/es/fr/ja/ko would render Russian text on those pages).
  const [, c] = await Promise.all([
    loadAndSetLang(l),
    l === "ru" ? siteCopy["./locales/ru.json"]!() : en,
  ]);
  setCopy(c);
  document.title = c.meta.title;
  document.querySelector('meta[name="description"]')?.setAttribute("content", c.meta.description);
}
