//! Minimal SSA/ASS import (E3 §E3-C): `Dialogue:` lines → cues.
//!
//! Unsupported override tags are STRIPPED from the text and reported as
//! warnings — text content is never silently altered beyond tag removal
//! (spec: never silently change text content; we warn per file, not per
//! tag, to keep warning volume sane).

use super::srt::SrtCue;

/// Parse SSA/ASS text → cues + warnings. Only `Dialogue:` lines in the
/// `Events` section are read; everything else is ignored.
pub fn parse(text: &str) -> (Vec<SrtCue>, Vec<String>) {
    let mut warnings = Vec::new();
    let mut cues = Vec::new();
    let mut stripped_tags = std::collections::BTreeSet::new();
    let mut in_events = false;

    for raw in text.lines() {
        let line = raw.trim_end();
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("[events]") {
            in_events = true;
            continue;
        }
        if lower.starts_with('[') && lower.ends_with(']') {
            if in_events {
                in_events = false;
            }
            continue;
        }
        if !in_events || !lower.starts_with("dialogue:") {
            continue;
        }
        // Dialogue: Layer,Start,End,Style,Name,MarginL,MarginR,MarginV,Effect,Text
        let body = &line["dialogue:".len()..];
        let fields = split_ass_fields(body);
        if fields.len() < 10 {
            warnings.push(format!("ass dialogue with {} fields — skipped", fields.len()));
            continue;
        }
        let (Some(start), Some(end)) = (ass_time(&fields[1]), ass_time(&fields[2])) else {
            warnings.push("ass dialogue with bad time — skipped".into());
            continue;
        };
        if end <= start {
            warnings.push("ass dialogue end <= start — skipped".into());
            continue;
        }
        let mut txt = fields[9..].join(",");
        txt = strip_override_tags(&mut txt, &mut stripped_tags);
        // ASS hard line break \N → keep as newline for the ASS writer;
        // soft break \n → space.
        let txt = txt.replace("\\N", "\n").replace("\\n", " ");
        let txt = txt.trim().to_string();
        if txt.is_empty() {
            continue;
        }
        cues.push(SrtCue { start_ms: start, end_ms: end, text: txt });
    }
    if !stripped_tags.is_empty() {
        warnings.push(format!(
            "ass import: stripped unsupported override tags: {}",
            stripped_tags.iter().cloned().collect::<Vec<_>>().join(",")
        ));
    }
    cues.sort_by_key(|c| (c.start_ms, c.end_ms));
    (cues, warnings)
}

/// ASS Dialogue field split: commas separate fields, but text may contain
/// commas — the first 9 commas are structural, the rest belong to Text.
fn split_ass_fields(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut commas = 0;
    for ch in body.chars() {
        if ch == ',' && commas < 9 {
            out.push(std::mem::take(&mut cur));
            commas += 1;
        } else {
            cur.push(ch);
        }
    }
    out.push(cur);
    out
}

/// `h:mm:ss.cc` (centiseconds) → ms.
fn ass_time(s: &str) -> Option<i64> {
    let s = s.trim();
    let (h, rest) = s.split_once(':')?;
    let (m, rest) = rest.split_once(':')?;
    let (sec, cs) = rest.split_once('.').or_else(|| rest.split_once(','))?;
    let h: i64 = h.parse().ok()?;
    let m: i64 = m.parse().ok()?;
    let sec: i64 = sec.parse().ok()?;
    let cs: i64 = format!("{:0<2}", cs).chars().take(2).collect::<String>().parse().ok()?;
    Some(((h * 60 + m) * 60 + sec) * 1000 + cs * 10)
}

/// Remove `{\...}` override blocks; records tag names seen.
fn strip_override_tags(text: &mut String, seen: &mut std::collections::BTreeSet<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('}') {
            Some(end) => {
                let inner = &after[..end];
                // First token = tag name (may be like \pos or \an8 or \1c&H...&).
                let name = inner
                    .trim_start_matches('\\')
                    .split(|c: char| c == '\\' || c == '(' || c.is_ascii_digit() || c == '&' || c == ' ')
                    .next()
                    .unwrap_or("")
                    .to_string();
                if !name.is_empty() {
                    seen.insert(name);
                }
                rest = &after[end + 1..];
            }
            None => {
                // Unclosed brace — keep remainder literally.
                out.push_str(&rest[start..]);
                return out;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASS: &str = r#"[Script Info]
Title: test
ScriptType: v4.00+

[V4+ Styles]
Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding
Style: Default,Arial,20,&H00FFFFFF,&H000000FF,&H00000000,&H00000000,0,0,0,0,100,100,0,0,1,2,0,2,10,10,10,1

[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
Dialogue: 0,0:00:01.00,0:00:02.50,Default,,0,0,0,,Hello {\pos(100,200)\an8}world\Nsecond line
Dialogue: 0,0:00:03.00,0:00:04.00,Default,,0,0,0,,Plain, with comma
"#;

    #[test]
    fn dialogue_lines_map() {
        let (cues, w) = parse(ASS);
        assert_eq!(cues.len(), 2, "{w:?}");
        assert_eq!(cues[0].start_ms, 1000);
        assert_eq!(cues[0].end_ms, 2500);
        assert!(cues[0].text.contains("Hello world"), "{}", cues[0].text);
        assert!(cues[0].text.contains("second line"));
        assert_eq!(cues[1].text, "Plain, with comma");
        assert!(w.iter().any(|x| x.contains("stripped")), "{w:?}");
    }

    #[test]
    fn no_events_section_empty() {
        let (cues, _) = parse("[Script Info]\nTitle: x\n");
        assert!(cues.is_empty());
    }
}
