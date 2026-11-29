//! Before compiling, generate the per-language descriptions for Info.plist, then hand off to tauri-build.

use std::path::Path;

/// Descriptions in Info.plist that need translating: key and source text (the source must match
/// `LOCAL_NETWORK_USAGE` in src/remote_cmds.rs; a test checks they agree)
const KEYS: &[(&str, &str)] = &[("NSLocalNetworkUsageDescription", "Let phones you paired on the same Wi-Fi find this computer")];

/// Catalog language -> macOS .lproj name. English is the source; other languages fall back to English when a
/// translation is missing (same as i18n.rs)
const LANGS: &[(&str, &str)] = &[("en", "en"), ("ru", "ru"), ("de", "de"), ("es", "es"), ("fr", "fr"), ("ja", "ja"), ("ko", "ko")];

fn catalog(lang: &str) -> serde_json::Value {
    let p = format!("../../../crates/nexusvl-core/locales/{lang}/app.json");
    println!("cargo:rerun-if-changed={p}");
    std::fs::read_to_string(&p).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

/// Generate gen/infoplist/<language>.lproj/InfoPlist.strings; tauri.conf.json's bundle.resources puts them into Contents/Resources/
fn infoplist_strings() {
    for (lang, lproj) in LANGS {
        let cat = catalog(lang);
        let mut out = String::from("/* Generated at compile time by apps/desktop/src-tauri/build.rs from the dictionaries; don't edit by hand */\n");
        for (key, src) in KEYS {
            let text = cat[*src].as_str().unwrap_or(src);
            let esc = text.replace('\\', "\\\\").replace('"', "\\\"");
            out.push_str(&format!("\"{key}\" = \"{esc}\";\n"));
        }
        let dir = Path::new("gen/infoplist").join(format!("{lproj}.lproj"));
        std::fs::create_dir_all(&dir).expect("create gen/infoplist");
        let f = dir.join("InfoPlist.strings");
        // Rewrite only when the content changed, so packaging resources isn't triggered every time
        if std::fs::read_to_string(&f).ok().as_deref() != Some(out.as_str()) {
            std::fs::write(&f, out).expect("write InfoPlist.strings");
        }
    }
}

fn main() {
    infoplist_strings();
    tauri_build::build()
}
