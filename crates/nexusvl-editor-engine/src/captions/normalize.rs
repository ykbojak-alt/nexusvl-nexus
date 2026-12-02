//! Caption import dispatch + normalization to `CaptionDocument` v1
//! (E3 §E3-C): SRT, ASS/SSA-minimal, or native JSON.

use super::model::{CaptionDocument, CaptionItem, CAPTION_DOC_VERSION, DEFAULT_STYLE};
use super::{ass_import, srt};
use std::collections::BTreeMap;

/// What the parser detected/produced.
#[derive(Debug)]
pub struct ParseOutcome {
    pub doc: CaptionDocument,
    /// `"srt" | "ass" | "ssa" | "json"` — reported in ExportReport.captions.format.
    pub format: String,
    pub warnings: Vec<String>,
}

/// Parse caption text. `format_hint`: `"srt"|"ass"|"ssa"|"json"|"auto"`.
/// `auto` sniffs: JSON object → json; `[Script Info]`/`Dialogue:` → ass;
/// `-->` timecodes → srt; otherwise tries srt then ass.
pub fn parse(text: &str, format_hint: &str, src_duration_ms: i64) -> Result<ParseOutcome, String> {
    let hint = format_hint.trim().to_ascii_lowercase();
    let detected = if hint == "auto" || hint.is_empty() {
        detect(text)
    } else {
        hint.as_str()
    };
    match detected {
        "json" => parse_json(text, src_duration_ms),
        "ass" | "ssa" => parse_ass(text, src_duration_ms),
        _ => parse_srt(text, src_duration_ms),
    }
}

fn detect(text: &str) -> &'static str {
    let t = text.trim_start_matches('\u{feff}');
    if t.trim_start().starts_with('{') {
        return "json";
    }
    let head: String = t.chars().take(4096).collect::<String>().to_ascii_lowercase();
    if head.contains("[script info]") || head.contains("dialogue:") {
        return "ass";
    }
    if head.contains("-->") {
        return "srt";
    }
    "srt"
}

fn parse_json(text: &str, src_duration_ms: i64) -> Result<ParseOutcome, String> {
    let mut doc: CaptionDocument = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if doc.version != CAPTION_DOC_VERSION {
        return Err(format!("captions version {} != {} — unsupported", doc.version, CAPTION_DOC_VERSION));
    }
    let warnings = normalize_doc(&mut doc, src_duration_ms);
    doc.items.sort_by_key(|i| (i.start_ms, i.end_ms.unwrap_or(i64::MAX), i.id.clone()));
    Ok(ParseOutcome { doc, format: "json".into(), warnings })
}

fn parse_srt(text: &str, src_duration_ms: i64) -> Result<ParseOutcome, String> {
    let (cues, warnings) = srt::parse(text);
    let mut doc = CaptionDocument {
        version: CAPTION_DOC_VERSION,
        items: cues
            .into_iter()
            .enumerate()
            .map(|(i, c)| CaptionItem {
                id: format!("srt-{i}"),
                start_ms: c.start_ms,
                end_ms: Some(c.end_ms),
                text: c.text,
                style: None,
                ..Default::default()
            })
            .collect(),
        styles: BTreeMap::new(),
    };
    let mut w = warnings;
    w.extend(normalize_doc(&mut doc, src_duration_ms));
    Ok(ParseOutcome { doc, format: "srt".into(), warnings: w })
}

fn parse_ass(text: &str, src_duration_ms: i64) -> Result<ParseOutcome, String> {
    let (cues, warnings) = ass_import::parse(text);
    let mut doc = CaptionDocument {
        version: CAPTION_DOC_VERSION,
        items: cues
            .into_iter()
            .enumerate()
            .map(|(i, c)| CaptionItem {
                id: format!("ass-{i}"),
                start_ms: c.start_ms,
                end_ms: Some(c.end_ms),
                text: c.text,
                style: None,
                ..Default::default()
            })
            .collect(),
        styles: BTreeMap::new(),
    };
    let mut w = warnings;
    w.extend(normalize_doc(&mut doc, src_duration_ms));
    Ok(ParseOutcome { doc, format: "ass".into(), warnings: w })
}

/// Shared hygiene: drop empty/negative items, clamp `endMs` to source
/// duration, ensure a readable `"default"` style exists, stable sort.
fn normalize_doc(doc: &mut CaptionDocument, src_duration_ms: i64) -> Vec<String> {
    let mut warnings = Vec::new();
    let before = doc.items.len();
    doc.items.retain(|i| {
        let end = i.end_ms.unwrap_or(i64::MAX);
        end > i.start_ms && i.start_ms >= 0 && !i.text.trim().is_empty()
    });
    let dropped = before - doc.items.len();
    if dropped > 0 {
        warnings.push(format!("{dropped} caption item(s) dropped (empty/invalid range)"));
    }
    if src_duration_ms > 0 {
        for i in &mut doc.items {
            if let Some(e) = i.end_ms {
                if e > src_duration_ms {
                    i.end_ms = Some(src_duration_ms);
                }
            }
        }
    }
    // Ensure default style exists and is readable.
    doc.styles.entry(DEFAULT_STYLE.to_string()).or_insert_with(Default::default);
    for name in doc.items.iter().filter_map(|i| i.style.clone()).collect::<Vec<_>>() {
        if !doc.styles.contains_key(&name) {
            warnings.push(format!("caption style '{name}' referenced but undefined — default used"));
        }
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn srt_import_produces_v1_doc() {
        let s = "1\n00:00:01,000 --> 00:00:02,000\nHi there\n";
        let o = parse(s, "auto", 10_000).unwrap();
        assert_eq!(o.format, "srt");
        assert_eq!(o.doc.version, 1);
        assert_eq!(o.doc.items.len(), 1);
        assert!(o.doc.styles.contains_key(DEFAULT_STYLE));
    }

    #[test]
    fn ass_import_detected_and_parsed() {
        let s = "[Script Info]\nTitle: x\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,Hey\n";
        let o = parse(s, "auto", 10_000).unwrap();
        assert_eq!(o.format, "ass");
        assert_eq!(o.doc.items[0].text, "Hey");
    }

    #[test]
    fn json_doc_version_enforced() {
        let bad = r#"{"version":2,"items":[]}"#;
        assert!(parse(bad, "json", 1000).is_err());
        let good = r#"{"version":1,"items":[{"startMs":0,"endMs":100,"text":"x"}]}"#;
        let o = parse(good, "auto", 1000).unwrap();
        assert_eq!(o.format, "json");
        assert_eq!(o.doc.items.len(), 1);
    }

    #[test]
    fn items_clamped_to_source_duration() {
        let s = "1\n00:00:01,000 --> 00:00:30,000\nlong cue\n";
        let o = parse(s, "srt", 5_000).unwrap();
        assert_eq!(o.doc.items[0].end_ms, Some(5_000));
    }
}
