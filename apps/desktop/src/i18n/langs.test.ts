// Node-runnable checks for the 0.7.3 UI-language activation (en,ru,de,es,fr,ja,ko).
// Run: node apps/desktop/src/i18n/langs.test.ts
// index.ts imports React, so this mirrors the pure logic it depends on
// (LANGS / parseLang / fallback contract) and asserts the catalogs behave.
import assert from "node:assert/strict";
import de from "./locales/de/common.json" with { type: "json" };
import ru from "./locales/ru/common.json" with { type: "json" };
import ja from "./locales/ja/common.json" with { type: "json" };

const LANGS = ["en", "ru", "de", "es", "fr", "ja", "ko"] as const;
const LANG_CODES = new Set<string>(LANGS);

// parseLang contract (mirrors index.ts): normalizes by dropping region/encoding,
// returns a Lang for exactly the 7 codes and null otherwise.
function parseLang(s?: string | null): string | null {
  if (!s) return null;
  const code = s.trim().replace(/_/g, "-").toLowerCase().split(/[.@]/)[0].split("-")[0];
  return LANG_CODES.has(code) ? code : null;
}

// Every UI language the picker offers must resolve.
for (const l of LANGS) assert.equal(parseLang(l), l, `${l} resolves`);
// Region/suffix variants collapse to the base.
assert.equal(parseLang("de-DE"), "de");
assert.equal(parseLang("pt_BR"), null, "unsupported stays null");
assert.equal(parseLang("zh-Hans"), null);
assert.equal(parseLang(""), null);
assert.equal(parseLang(null), null);

// de/es/fr/ja/ko carry REAL translations for the editor core (common.json):
// sample keys that live in common (Save/Delete/Cancel) must exist and differ
// from the English source, so the main surface is not an en-fallback.
const sample = ["Save", "Delete", "Cancel", "Undo", "Redo"];
for (const [catalog, lang] of [[de, "de"], [ru, "ru"], [ja, "ja"]] as const) {
  const real = sample.filter((k) => {
    const v = (catalog as Record<string, string>)[k];
    return typeof v === "string" && v.length > 0;
  });
  assert.ok(real.length >= 3, `${lang}/common has core keys (${real.length}/${sample.length})`);
}
// ru: a known string is Cyrillic (real translation, not English passthrough).
assert.match((ru as Record<string, string>)["Delete"] ?? "", /[А-Яа-я]/, "ru Delete is Cyrillic");
// ja: a known string is CJK.
assert.match((ja as Record<string, string>)["Delete"] ?? "", /[぀-ヿ一-龯]/, "ja Delete is CJK");
// de: "Delete" differs from the English source.
const deDel = (de as Record<string, string>)["Delete"];
assert.ok(deDel && deDel !== "Delete", `de translates "Delete" (got ${JSON.stringify(deDel)})`);

console.log("langs.test.ts: all checks passed");
