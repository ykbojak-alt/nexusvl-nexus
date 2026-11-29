use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Seconds → "9:56" / "1:02:03", matching the thumbnail badge in the design mock.
pub fn clock(secs: f64) -> String {
    if !secs.is_finite() || secs <= 0.0 {
        return String::new();
    }
    let s = secs.round() as u64;
    let (h, m, s) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Millisecond timestamp → "Today 10:12" / "Yesterday 22:15" / "3 days ago" (follows the interface language).
pub fn when(ts_ms: i64) -> String {
    use crate::tr;
    let now = now_ms();
    let off = time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC);
    let to_local = |ms: i64| {
        time::OffsetDateTime::from_unix_timestamp(ms / 1000)
            .unwrap_or(time::OffsetDateTime::UNIX_EPOCH)
            .to_offset(off)
    };
    let (t, n) = (to_local(ts_ms), to_local(now));
    let days = (n.date() - t.date()).whole_days();
    let hm = format!("{:02}:{:02}", t.hour(), t.minute());
    match days {
        d if d <= 0 => {
            if now - ts_ms < 60_000 {
                tr!("Just now")
            } else {
                tr!("Today {time}", time = hm)
            }
        }
        1 => tr!("Yesterday {time}", time = hm),
        d => tr!("{n} days ago", n = d),
    }
}

pub fn mb(bytes: f64) -> f64 {
    bytes / 1_000_000.0
}

/// The user's home directory (unix's HOME; on Windows USERPROFILE is checked first, since things like Git Bash set a HOME); an empty path when neither exists
pub fn home_dir() -> std::path::PathBuf {
    let (a, b) = if cfg!(windows) { ("USERPROFILE", "HOME") } else { ("HOME", "USERPROFILE") };
    std::path::PathBuf::from(std::env::var_os(a).filter(|v| !v.is_empty()).or_else(|| std::env::var_os(b)).unwrap_or_default())
}

/// How many bytes a name from `safe_name` may take at most (UTF-8). ext4 and APFS allow at most 255 bytes per file name, and a CJK character is 3 bytes:
/// it used to truncate at 120 characters only, so a long CJK title was 360 bytes and couldn't be stored on Linux (File name too long).
/// Leave 150, like the download engine's output template `%(title).150B`, and the remaining 105 bytes for suffixes the caller appends:
/// `.zh-Hans.srt`, `.f137.mp4.part-Frag123`, `.temp.mp4`, ` (2)` for duplicates
pub const NAME_BYTES: usize = 150;

/// Truncate to at most `max` bytes of UTF-8 without splitting a character
pub fn cut_bytes(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Replace characters a file name can't contain, and truncate to 120 characters and `NAME_BYTES` bytes (without splitting a character). All three platforms follow Windows' rules (files may be copied to another computer or a cloud sync folder):
/// no `<>:"/\|?*` or control characters, no leading or trailing dots or spaces (Windows silently strips trailing dots and spaces, so names wouldn't match),
/// and no reserved names like CON, PRN, AUX, NUL, COM1–9, LPT1–9 (not even with an extension, e.g. `con.mp4`), with `_` prepended
pub fn safe_name(s: &str) -> String {
    let cleaned: String = s
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let edge = |c: char| c == '.' || c.is_whitespace();
    let t: String = cleaned.trim_matches(edge).chars().take(120).collect();
    // After truncation the end may again be a dot or a space; the `_` prepended for reserved names counts in the byte budget too
    let t = cut_bytes(&t, NAME_BYTES - 1).trim_matches(edge).to_string();
    if t.is_empty() {
        return "nexusvl".into();
    }
    if reserved_name(&t) {
        return format!("_{t}");
    }
    t
}

/// A file name with an extension (a `xxx.mp4` from a site): cleaned like `safe_name`; when it's too long and the extension got cut off, truncate the stem instead and keep the extension
pub fn safe_file_name(name: &str) -> String {
    let whole = safe_name(name);
    let long = name.trim().len() >= NAME_BYTES || name.trim().chars().count() > 120;
    match name.rsplit_once('.') {
        Some((stem, ext)) if long && !ext.is_empty() && ext.len() <= 8 && ext.chars().all(|c| c.is_ascii_alphanumeric()) && !whole.ends_with(&format!(".{ext}")) => {
            let s = safe_name(stem);
            let s = cut_bytes(&s, NAME_BYTES - 2 - ext.len()).trim_end_matches(|c: char| c == '.' || c.is_whitespace());
            format!("{s}.{ext}")
        }
        _ => whole,
    }
}

/// How many bytes a joined file name may take at most: 255 minus the ` (99)` that `unique_path` adds for duplicates, with a little margin
pub const FILE_BYTES: usize = 240;

/// A file name built as “stem + suffix” (`title` + `.zh-Hans.srt`): the stem is truncated by bytes so the whole name stays within `FILE_BYTES`.
/// The stem may be the name of a file already on disk (written by other software, not necessarily truncated by `safe_name`), and appending the suffix could exceed 255 bytes
pub fn fit_name(stem: &str, tail: &str) -> String {
    let s = cut_bytes(stem, FILE_BYTES.saturating_sub(tail.len()).max(1));
    let s = if s.len() < stem.len() { s.trim_end_matches(|c: char| c == '.' || c.is_whitespace()) } else { s };
    format!("{s}{tail}")
}

/// Windows' reserved device names (case-insensitive; `CON.mp4`, `com1.tar.gz` count too: it looks before the first dot)
pub fn reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
        || (stem.chars().count() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem[3..].chars().all(|c| matches!(c, '1'..='9' | '¹' | '²' | '³')))
}

/// Lone surrogate escapes in JSON text (`\ud83d` not followed by a low surrogate, or a lone low surrogate) become `�`, everything else untouched.
/// JS's `JSON.stringify` writes these escapes for a string cut in the middle of an emoji, and serde_json errors out reading them (cloned-site manifests, messages from the extension).
/// `\\ud83d` (backslash itself escaped) isn't an escape, left alone
pub fn fix_lone_surrogates(s: &str) -> std::borrow::Cow<'_, str> {
    if !s.contains("\\u") && !s.contains("\\U") {
        return std::borrow::Cow::Borrowed(s);
    }
    let b = s.as_bytes();
    let hex4 = |i: usize| -> Option<u16> {
        // b[i] is a backslash: what follows must be u plus 4 hex digits
        if i + 6 > b.len() || b[i + 1] != b'u' {
            return None;
        }
        u16::from_str_radix(std::str::from_utf8(&b[i + 2..i + 6]).ok()?, 16).ok()
    };
    let mut out = String::with_capacity(s.len());
    let mut last = 0;
    let mut i = 0;
    let mut changed = false;
    while i < b.len() {
        if b[i] != b'\\' {
            i += 1;
            continue;
        }
        let Some(u) = hex4(i) else {
            // Other escapes (\\, \", \n…) are skipped together with the byte after them
            i += 2;
            continue;
        };
        match u {
            0xD800..=0xDBFF if matches!(hex4(i + 6), Some(0xDC00..=0xDFFF)) && b.get(i + 6) == Some(&b'\\') => i += 12,
            0xD800..=0xDFFF => {
                out.push_str(&s[last..i]);
                out.push_str("\\ufffd");
                i += 6;
                last = i;
                changed = true;
            }
            _ => i += 6,
        }
    }
    if !changed {
        return std::borrow::Cow::Borrowed(s);
    }
    out.push_str(&s[last..]);
    std::borrow::Cow::Owned(out)
}

/// When a file of the same name already exists, add " (2)", " (3)".
pub fn unique_path(p: std::path::PathBuf) -> std::path::PathBuf {
    if !p.exists() {
        return p;
    }
    let stem = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = p.extension().map(|s| format!(".{}", s.to_string_lossy())).unwrap_or_default();
    let dir = p.parent().map(|d| d.to_path_buf()).unwrap_or_default();
    for n in 2.. {
        let c = dir.join(format!("{stem} ({n}){ext}"));
        if !c.exists() {
            return c;
        }
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clock_formats() {
        assert_eq!(clock(596.0), "9:56");
        assert_eq!(clock(3723.0), "1:02:03");
        assert_eq!(clock(0.0), "");
    }
    #[test]
    fn names() {
        assert_eq!(safe_name("a/b:c?"), "a_b_c_");
        assert_eq!(safe_name("  "), "nexusvl");
        // What Windows doesn't allow: trailing dots and spaces, reserved names
        assert_eq!(safe_name("abc . "), "abc");
        assert_eq!(safe_name("..hidden"), "hidden");
        assert_eq!(safe_name("CON"), "_CON");
        assert_eq!(safe_name("con.mp4"), "_con.mp4");
        assert_eq!(safe_name("Lpt3"), "_Lpt3");
        assert_eq!(safe_name("COM10"), "COM10");
        assert_eq!(safe_name("Console"), "Console");
        // After truncating to 120 characters the end is a space again
        let long = format!("{} x", "a".repeat(119));
        assert_eq!(safe_name(&long), "a".repeat(119));
    }
    /// Lone surrogate escapes become U+FFFD; paired ones, escaped backslashes and other escapes are untouched
    #[test]
    fn lone_surrogates() {
        let bad = r#"{"t":"title\ud83d","d":"\ude00end","ok":"\ud83d\ude00","esc":"\\ud83d","q":"\"\u4e2d"}"#;
        assert!(serde_json::from_str::<serde_json::Value>(bad).is_err());
        let fixed = fix_lone_surrogates(bad);
        let v: serde_json::Value = serde_json::from_str(&fixed).unwrap();
        assert_eq!(v["t"], "title\u{fffd}");
        assert_eq!(v["d"], "\u{fffd}end");
        assert_eq!(v["ok"], "😀");
        assert_eq!(v["esc"], "\\ud83d");
 assert_eq!(v["q"], "\"");
        // The end is exactly half of one
        assert_eq!(fix_lone_surrogates(r#""\ud83d""#), r#""\ufffd""#);
        // Nothing to change: borrowed as is
        assert!(matches!(fix_lone_surrogates(r#"{"a":"\u00e9\n"}"#), std::borrow::Cow::Borrowed(_)));
    }

    /// Long CJK titles: it used to truncate at 120 characters only (360 bytes), and appending “.lang.srt” exceeded ext4's 255 bytes for one file name, so subtitles couldn't be stored on Linux (pre-release review item 3).
    /// Now it also truncates by UTF-8 bytes to within NAME_BYTES without splitting a character; with the common suffixes the whole name stays within 255 bytes
    #[test]
    fn names_fit_in_255_bytes() {
        // A 3-byte character, like the CJK titles this used to guard against
        let zh = "\u{20ac}".repeat(130);
        let n = safe_name(&zh);
        assert!(n.len() <= NAME_BYTES && n.chars().all(|c| c == '\u{20ac}'), "{} bytes", n.len());
        assert_eq!(n.chars().count(), (NAME_BYTES - 1) / 3);
        // A 4-byte character (emoji) mixed with English: truncates between characters
        let mixed = format!("{}{}", "a".repeat(100), "\u{1f600}".repeat(30));
        let n = safe_name(&mixed);
        assert!(n.len() <= NAME_BYTES && std::str::from_utf8(n.as_bytes()).is_ok() && n.ends_with('\u{1f600}'), "{n}");
        // After truncation the end is a space or dot: still stripped
        let n = safe_name(&format!("{}. .{}", "\u{20ac}".repeat(48), "\u{20ac}".repeat(10)));
        assert!(!n.ends_with(' ') && !n.ends_with('.') && n.len() <= NAME_BYTES, "{n:?}");
        // The suffixes downloads, subtitles and converts append: the whole name stays within 255 bytes (even with ` (2)` from unique_path)
        for tail in [".zh-Hans.srt", ".ai-zh.srt", ".f137.mp4.part-Frag123", ".temp.mp4", ".mp4"] {
            let full = format!("{}{tail} (99)", safe_name(&zh));
            assert!(full.len() <= 255, "{tail}: {} bytes", full.len());
        }
        // Short names behave as before
        assert_eq!(safe_name("my video"), "my video");
        assert_eq!(cut_bytes("\u{20ac}\u{20ac}", 4), "\u{20ac}");
        assert_eq!(cut_bytes("\u{20ac}\u{20ac}", 2), "");
    }
    #[test]
    fn file_names_keep_extension() {
        // A very long file name from a site: truncate the stem, keep the extension
        let n = safe_file_name(&format!("{}.mp4", "\u{20ac}".repeat(100)));
        assert!(n.ends_with(".mp4") && n.len() <= NAME_BYTES, "{n}");
        // Short ones behave like safe_name
        assert_eq!(safe_file_name("a/b.mp4"), "a_b.mp4");
        assert_eq!(safe_file_name("con.mp4"), "_con.mp4");
        assert_eq!(safe_file_name("..hidden"), "hidden");
        assert_eq!(safe_file_name("no extension"), "no extension");
        // Joining a suffix: the stem is truncated so the whole name stays within FILE_BYTES
        let stem = "\u{20ac}".repeat(84); // 252 bytes: a file written by other software, its name already close to 255
        let n = fit_name(&stem, ".zh-Hans.srt");
        assert!(n.len() <= FILE_BYTES && n.ends_with(".zh-Hans.srt"), "{} bytes", n.len());
        assert_eq!(fit_name("short", ".en.srt"), "short.en.srt");
    }
    /// Relative times follow the interface language (docs/I18N.md 2.5)
    #[test]
    fn when_follows_language() {
        let now = now_ms();
        assert_eq!((when(now), when(now - 3 * 86_400_000)), ("Just now".to_string(), "3 days ago".to_string()));
        crate::i18n::with_lang(crate::i18n::Lang::En, || {
            assert_eq!((when(now), when(now - 3 * 86_400_000)), ("Just now".to_string(), "3 days ago".to_string()));
        });
    }
}

/// A stable short name computed from a link, used to name temporary directories.
/// Task ids restart from 1 on every launch, so naming by id would let one task mistake another's leftover segments for its own.
pub fn url_key(s: &str) -> String {
    // FNV-1a 64
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}
