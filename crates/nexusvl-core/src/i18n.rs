//! UI text localization (i18n). The rules live in `docs/I18N.md`; this file covers usage.
//!
//! Written like gettext: the English source text is written directly in code, and translations
//! are looked up by that source text.
//! - `tr!("Task not found")`, `tr!("Sign in to {site} to watch this video", site = name)`: placeholders are `{name}`,
//!   just like `format!`.
//! - Counted sentences name the count `n`: `tr!("There are {n} videos here", n = count)`. In dictionaries this entry
//!   is written as `{"one": "…", "other": "…"}` and picked by `n`.
//! - When the same English source must read differently in different places, add "§note" after the source:
//!   `tr!("Download§sidebar page name")`. English display strips "§" and everything after it.
//! - In CJK languages (Japanese) a placeholder touching a CJK character, with the inserted value starting or ending
//!   with a letter or digit, gets an automatic space. So don't add your own spaces around placeholders in CJK sources.
//! - Sources not written in code (site names, stored source names…) are looked up with [`dynamic`]; mark them with
//!   `tr_key!("…")` somewhere so `scripts/i18n.py check` knows to include them in the dictionaries.
//! - Not translated: logs only developers see (tracing), test assertions; fixed instructions for AI (MCP tool
//!   descriptions, `next_step`) are English only and don't go through here.
//!
//! Translations live in `locales/<language>/<part>.json` and are compiled into the program.
//! English is the source language: its catalog holds only entries whose display text differs from the
//! source (e.g. plural forms and placeholders) — everything else falls back to the source itself.
//! When a translation is missing, lookups fall back to English, then to the source.
//! The current language is process-wide: set when `Core` is created, when settings change, or on CLI startup from
//! the `language` setting (empty = follow system; if none of the system's preferred languages is supported, use
//! English; the `CAPTAE_LANG` env var wins, for tests). If never set, it is English (unit-test assertions are
//! written in English).

use std::cell::Cell;
use std::collections::HashMap;
use std::fmt::Display;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

/// Supported languages. The value is the index into [`ALL`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Lang {
    En = 0,
    Ru = 1,
    De = 2,
    Es = 3,
    Fr = 4,
    Ja = 5,
    Ko = 6,
}

pub const ALL: [Lang; 7] = [Lang::En, Lang::Ru, Lang::De, Lang::Es, Lang::Fr, Lang::Ja, Lang::Ko];

impl Lang {
    /// The code stored in settings and passed to the UI.
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Ru => "ru",
            Lang::De => "de",
            Lang::Es => "es",
            Lang::Fr => "fr",
            Lang::Ja => "ja",
            Lang::Ko => "ko",
        }
    }

    /// "en-US", "ru_RU", "de_DE.UTF-8", "ja" -> supported language; unsupported -> None.
    /// Chinese locales are no longer part of the product model and return None.
    pub fn parse(s: &str) -> Option<Lang> {
        let s = s.trim().replace('_', "-").to_ascii_lowercase();
        let s = s.split(['.', '@']).next().unwrap_or("");
        let mut parts = s.split('-');
        match parts.next()? {
            "en" => Some(Lang::En),
            "ru" => Some(Lang::Ru),
            "de" => Some(Lang::De),
            "es" => Some(Lang::Es),
            "fr" => Some(Lang::Fr),
            "ja" => Some(Lang::Ja),
            "ko" => Some(Lang::Ko),
            _ => None,
        }
    }

    /// CJK: a placeholder touching a CJK character needs an automatic space.
    fn cjk_spacing(self) -> bool {
        matches!(self, Lang::Ja)
    }

    /// Plural category (CLDR integer rules, enough for these languages).
    fn plural(self, n: f64) -> &'static str {
        match self {
            Lang::En | Lang::De | Lang::Es => {
                if n == 1.0 {
                    "one"
                } else {
                    "other"
                }
            }
            // Russian: 1, 21, 31… are "one"; 2-4, 22-24… are "few"; the rest "many"
            Lang::Ru => {
                let i = n.trunc() as i64;
                if n.fract() == 0.0 && i % 10 == 1 && i % 100 != 11 {
                    "one"
                } else if n.fract() == 0.0 && (2..=4).contains(&(i % 10)) && !(12..=14).contains(&(i % 100)) {
                    "few"
                } else {
                    "many"
                }
            }
            // French: 0 and 1 are singular
            Lang::Fr => {
                if (0.0..2.0).contains(&n) {
                    "one"
                } else {
                    "other"
                }
            }
            _ => "other",
        }
    }
}

// ------------------------------------------------------------------ current language

static CURRENT: AtomicU8 = AtomicU8::new(Lang::En as u8);

thread_local! {
    static OVERRIDE: Cell<Option<Lang>> = const { Cell::new(None) };
}

pub fn set(l: Lang) {
    CURRENT.store(l as u8, Ordering::Relaxed);
}

pub fn current() -> Lang {
    OVERRIDE.with(|o| o.get()).unwrap_or_else(|| ALL[CURRENT.load(Ordering::Relaxed) as usize])
}

/// Temporarily switch language on this thread only (for tests; doesn't affect other threads).
pub fn with_lang<R>(l: Lang, f: impl FnOnce() -> R) -> R {
    let prev = OVERRIDE.with(|o| o.replace(Some(l)));
    let r = f();
    OVERRIDE.with(|o| o.set(prev));
    r
}

fn env_override() -> Option<Lang> {
    std::env::var("CAPTAE_LANG").ok().and_then(|s| Lang::parse(&s))
}

/// First supported system-preferred language; English if none. `CAPTAE_LANG` wins.
pub fn system() -> Lang {
    if let Some(l) = env_override() {
        return l;
    }
    // The core library's own unit tests: regardless of platform, use English (assertions are English).
    if cfg!(test) {
        return Lang::En;
    }
    sys_locale::get_locales().find_map(|s| Lang::parse(&s)).unwrap_or(Lang::En)
}

/// The `language` setting (empty = follow system) -> which language to use. `CAPTAE_LANG` wins.
pub fn resolve(setting: &str) -> Lang {
    env_override().or_else(|| Lang::parse(setting)).unwrap_or_else(system)
}

/// Set this process's language from the setting.
pub fn apply(setting: &str) -> Lang {
    let l = resolve(setting);
    set(l);
    l
}

// ------------------------------------------------------------------ dictionaries

/// Dictionary parts: several people add translations at once, each touching their own part.
/// download: the download pipeline, error codes, download engines; core: the rest of the core library;
/// app: the desktop shell, CLI.
pub const PARTS: [&str; 3] = ["download", "core", "app"];

macro_rules! parts {
    ($lang:literal) => {
        &[
            include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/locales/", $lang, "/download.json")),
            include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/locales/", $lang, "/core.json")),
            include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/locales/", $lang, "/app.json")),
        ]
    };
}

fn sources(l: Lang) -> &'static [&'static str] {
    match l {
        Lang::En => parts!("en"),
        Lang::Ru => parts!("ru"),
        Lang::De => parts!("de"),
        Lang::Es => parts!("es"),
        Lang::Fr => parts!("fr"),
        Lang::Ja => parts!("ja"),
        Lang::Ko => parts!("ko"),
    }
}

/// One translation: a single sentence, or several forms by count (one / few / many / other …).
#[derive(Debug)]
enum Entry {
    Text(String),
    Plural(HashMap<String, String>),
}

impl Entry {
    fn from_json(v: &serde_json::Value) -> Option<Entry> {
        match v {
            serde_json::Value::String(s) => Some(Entry::Text(s.clone())),
            serde_json::Value::Object(m) => Some(Entry::Plural(m.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())),
            _ => None,
        }
    }

    fn form(&self, l: Lang, n: Option<f64>) -> &str {
        match self {
            Entry::Text(s) => s,
            Entry::Plural(m) => n.and_then(|n| m.get(l.plural(n))).or_else(|| m.get("other")).map(String::as_str).unwrap_or(""),
        }
    }
}

static CATALOGS: [OnceLock<HashMap<String, Entry>>; 7] = [const { OnceLock::new() }; 7];

fn catalog(l: Lang) -> &'static HashMap<String, Entry> {
    CATALOGS[l as usize].get_or_init(|| {
        let mut m = HashMap::new();
        for src in sources(l) {
            match serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(src) {
                Ok(obj) => {
                    for (k, v) in &obj {
                        if let Some(e) = Entry::from_json(v) {
                            m.insert(k.clone(), e);
                        }
                    }
                }
                Err(e) => tracing::error!("could not read the {} catalog: {e}", l.code()),
            }
        }
        m
    })
}

/// Source text without the "§note".
fn source(key: &str) -> &str {
    key.split('§').next().unwrap_or(key)
}

/// Return the translation template (placeholders not yet filled) and the language it is written in
/// (which decides whether to add spaces between CJK characters and letters).
fn lookup(l: Lang, key: &str, n: Option<f64>) -> (String, Lang) {
    // English's own catalog holds only entries whose display text differs from the source (plural forms, overrides),
    // so it must be consulted for En too; otherwise counted sentences fall back to the source's "other" form (always plural).
    if let Some(e) = catalog(l).get(key) {
        return (e.form(l, n).to_string(), l);
    }
    if l != Lang::En {
        if let Some(e) = catalog(Lang::En).get(key) {
            return (e.form(Lang::En, n).to_string(), Lang::En);
        }
    }
    (source(key).to_string(), Lang::En)
}

/// `tr!("source")`
pub fn text(key: &str) -> String {
    lookup(current(), key, None).0
}

/// `tr!("source {x}", x = …)`
pub fn fill(key: &str, args: &[(&str, &dyn Display)]) -> String {
    let vals: Vec<(&str, String)> = args.iter().map(|(k, v)| (*k, v.to_string())).collect();
    let n = vals.iter().find(|(k, _)| *k == "n").and_then(|(_, v)| v.trim().parse::<f64>().ok());
    let (tpl, l) = lookup(current(), key, n);
    render(&tpl, &vals, l.cjk_spacing())
}

/// Sources not written in code (site names, stored source names, preset steps…): use the translation if any,
/// otherwise return as is.
pub fn dynamic(s: &str) -> String {
    text(s)
}

/// List separator: ", " for English/languages that use a comma, ", " for Japanese.
/// `join(&["1080p", "720p"])` -> "1080p, 720p".
pub fn join<S: AsRef<str>>(items: &[S]) -> String {
    let sep = crate::tr!(", §list separator");
    items.iter().map(|s| s.as_ref()).collect::<Vec<_>>().join(&sep)
}

/// A decimal number: German, Spanish, French, and Russian use a comma as the decimal point ("1,4 GB").
/// `digits` is how many decimal places to keep.
pub fn decimal(x: f64, digits: usize) -> String {
    let s = format!("{x:.digits$}");
    match current() {
        Lang::De | Lang::Es | Lang::Fr | Lang::Ru => s.replace('.', ","),
        _ => s,
    }
}

/// Fill placeholders. `cjk`: add a space between a CJK character and an adjacent letter or digit.
fn render(tpl: &str, vals: &[(&str, String)], cjk: bool) -> String {
    let mut out = String::with_capacity(tpl.len() + 16);
    let mut rest = tpl;
    while let Some(i) = rest.find('{') {
        let Some(len) = rest[i..].find('}') else { break };
        let name = &rest[i + 1..i + len];
        let after = &rest[i + len + 1..];
        match vals.iter().find(|(k, _)| *k == name) {
            Some((_, v)) => {
                out.push_str(&rest[..i]);
                if cjk && needs_space(out.chars().last(), v.chars().next()) {
                    out.push(' ');
                }
                out.push_str(v);
                if cjk && needs_space(v.chars().last(), after.chars().next()) {
                    out.push(' ');
                }
            }
            None => out.push_str(&rest[..i + len + 1]),
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

fn is_cjk(c: char) -> bool {
    matches!(c, '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}' | '\u{F900}'..='\u{FAFF}' | '\u{3040}'..='\u{30FF}')
}

fn needs_space(a: Option<char>, b: Option<char>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => (is_cjk(a) && b.is_ascii_alphanumeric()) || (a.is_ascii_alphanumeric() && is_cjk(b)),
        _ => false,
    }
}

/// UI text: `tr!("source")`, `tr!("Sign in to {site}", site = name)`, `tr!("There are {n} videos", n = count)`. Returns `String`.
/// The source must be a string literal (`scripts/i18n.py` finds them in the source); don't use `r"…"`. See the module docs.
#[macro_export]
macro_rules! tr {
    ($key:literal $(,)?) => {
        $crate::i18n::text($key)
    };
    ($key:literal, $($name:ident = $val:expr),+ $(,)?) => {
        $crate::i18n::fill($key, &[$((stringify!($name), &$val as &dyn ::std::fmt::Display)),+])
    };
}

/// Only marks "this source text goes into the dictionary", returns the literal unchanged (gettext's N_).
/// Used in constant tables; looked up with [`dynamic`] at use time.
#[macro_export]
macro_rules! tr_key {
    ($key:literal) => {
        $key
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_codes() {
        assert_eq!(Lang::parse("en-US"), Some(Lang::En));
        assert_eq!(Lang::parse("en_US"), Some(Lang::En));
        assert_eq!(Lang::parse("ru-RU"), Some(Lang::Ru));
        assert_eq!(Lang::parse("de_DE.UTF-8"), Some(Lang::De));
        assert_eq!(Lang::parse("ja-JP"), Some(Lang::Ja));
        // Chinese locales are no longer supported
        assert_eq!(Lang::parse("zh-CN"), None);
        assert_eq!(Lang::parse("zh-Hant-TW"), None);
        assert_eq!(Lang::parse("pt-BR"), None);
        assert_eq!(Lang::parse(""), None);
        for l in ALL {
            assert_eq!(Lang::parse(l.code()), Some(l));
            assert_eq!(ALL[l as usize], l);
        }
    }

    #[test]
    fn placeholders_and_decimal() {
        with_lang(Lang::En, || {
            assert_eq!(render("Sign in to {site}", &[("site", "YouTube".into())], false), "Sign in to YouTube");
            assert_eq!(fill("There are {n} items", &[("n", &3)]), "There are 3 items");
            assert_eq!(fill("Unfilled {x} stays", &[]), "Unfilled {x} stays");
            assert_eq!(text("Download§sidebar page name"), "Download");
            assert_eq!(decimal(1.25, 1), "1.2");
        });
        // CJK spacing: when enabled, a placeholder touching a CJK character gets an automatic space.
        // This test keeps ASCII-only input after CJK cleanup; no extra space is inserted.
        assert_eq!(render("Watch on {site}", &[("site", "YouTube".into())], true), "Watch on YouTube");
        with_lang(Lang::De, || assert_eq!(decimal(1.5, 1), "1,5"));
        with_lang(Lang::Ru, || assert_eq!(decimal(1.5, 1), "1,5"));
    }

    #[test]
    fn plural_forms() {
        let e = Entry::Plural([("one".to_string(), "{n} video".to_string()), ("other".to_string(), "{n} videos".to_string())].into());
        assert_eq!(e.form(Lang::En, Some(1.0)), "{n} video");
        assert_eq!(e.form(Lang::En, Some(0.0)), "{n} videos");
        assert_eq!(e.form(Lang::Fr, Some(0.0)), "{n} video");
        assert_eq!(e.form(Lang::Ja, Some(1.0)), "{n} videos");
        assert_eq!(e.form(Lang::En, None), "{n} videos");
        // Russian plural categories
        assert_eq!(Lang::Ru.plural(1.0), "one");
        assert_eq!(Lang::Ru.plural(2.0), "few");
        assert_eq!(Lang::Ru.plural(5.0), "many");
        assert_eq!(Lang::Ru.plural(21.0), "one");
        assert_eq!(Lang::Ru.plural(11.0), "many");
    }

    /// Every language's catalog is valid JSON (whether entries are complete is up to `scripts/i18n.py check`).
    #[test]
    fn catalogs_parse() {
        for l in ALL {
            for (i, src) in sources(l).iter().enumerate() {
                assert!(serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(src).is_ok(), "{}'s {} is not a valid JSON object", l.code(), PARTS[i]);
            }
        }
    }
}
