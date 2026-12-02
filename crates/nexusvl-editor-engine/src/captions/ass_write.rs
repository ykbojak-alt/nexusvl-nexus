//! CaptionDocument → minimal `.ass` for the ffmpeg `subtitles` filter
//! (E3 §E3-F ASS fallback path). One `Caption` style per used style name;
//! bottom-center alignment, `bottomMarginPct`/`maxWidthPct` honored via
//! MarginV + PlayRes sizing. Deterministic output (sorted items).

use super::model::{CaptionDocument, DEFAULT_STYLE};

/// ASS time `h:mm:ss.cc`.
fn ass_time(ms: i64) -> String {
    let ms = ms.max(0);
    let h = ms / 3_600_000;
    let m = (ms / 60_000) % 60;
    let s = (ms / 1000) % 60;
    let cs = (ms / 10) % 100;
    format!("{h}:{m:02}:{s:02}.{cs:02}")
}

/// `#RRGGBB` → ASS `&H00BBGGRR&` (alpha 00 = opaque).
/// Non-ASCII-hex input → white. Validation runs on BYTES before any str
/// slicing — a multibyte char in a 6-byte string would otherwise panic on
/// a non-char-boundary slice (CODEX-wede3areview MED-2).
fn ass_color(hex: &str) -> String {
    let h = hex.trim_start_matches('#');
    let b = h.as_bytes();
    if b.len() == 6 && b.iter().all(|c| c.is_ascii_hexdigit()) {
        // All-ASCII ⇒ byte slices are char-boundary safe.
        let (r, g, bl) = (&h[0..2], &h[2..4], &h[4..6]);
        format!("&H00{bl}{g}{r}&")
    } else {
        "&H00FFFFFF&".into()
    }
}

/// Sanitize a value interpolated into a comma-separated ASS field
/// (style name, fontname): newlines would inject whole script lines and
/// commas would shift every following field (CODEX-wede3areview MED-3).
fn ass_field(s: &str) -> String {
    s.replace(['\r', '\n', ','], " ")
}

/// Escape text for the Dialogue Text field: `\` → `\\` is NOT needed
/// inside Text (only `{}` override blocks matter) — but literal `{`/`}`
/// would be parsed as override tags, so escape them. Newlines → `\N`.
fn escape_text(t: &str) -> String {
    t.replace('{', "(").replace('}', ")")
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', "\\N")
}

/// Render the document as an ASS file body.
/// `canvas_w`/`canvas_h` = OUTPUT canvas px (PlayRes matches the export).
pub fn to_ass(doc: &CaptionDocument, canvas_w: u32, canvas_h: u32) -> String {
    let w = canvas_w.max(2);
    let h = canvas_h.max(2);
    let mut out = String::with_capacity(4096 + doc.items.len() * 96);
    out.push_str("[Script Info]\n");
    out.push_str("ScriptType: v4.00+\n");
    out.push_str(&format!("PlayResX: {w}\nPlayResY: {h}\n"));
    out.push_str("ScaledBorderAndShadow: yes\n\n");

    // Collect used styles (item.style → styles map → default).
    let mut used: Vec<(String, super::model::CaptionStyle)> = Vec::new();
    for item in doc.sorted_items() {
        let name = item.style.clone().unwrap_or_else(|| DEFAULT_STYLE.into());
        if used.iter().any(|(n, _)| *n == name) {
            continue;
        }
        let style = doc.style_for(item);
        used.push((name, style));
    }
    if used.is_empty() {
        used.push((DEFAULT_STYLE.into(), Default::default()));
    }

    out.push_str("[V4+ Styles]\n");
    out.push_str("Format: Name, Fontname, Fontsize, PrimaryColour, SecondaryColour, OutlineColour, BackColour, Bold, Italic, Underline, StrikeOut, ScaleX, ScaleY, Spacing, Angle, BorderStyle, Outline, Shadow, Alignment, MarginL, MarginR, MarginV, Encoding\n");
    for (name, s) in &used {
        // Fontsize scales with canvas height relative to 1080p reference.
        let fs = ((s.font_size_px.max(8) as f64) * h as f64 / 1080.0).round().max(8.0) as u32;
        let outline = ((s.outline_px.max(0) as f64) * h as f64 / 1080.0).round() as u32;
        let shadow = ((s.shadow_px.max(0) as f64) * h as f64 / 1080.0).round() as u32;
        let margin_v = (s.bottom_margin_pct.clamp(0.0, 50.0) / 100.0 * h as f64).round() as u32;
        let margin_l = ((100.0 - s.max_width_pct.clamp(10.0, 100.0)) / 2.0 / 100.0 * w as f64).round() as u32;
        let margin_r = margin_l;
        let bold = if s.bold { -1 } else { 0 };
        let italic = if s.italic { -1 } else { 0 };
        let font = ass_field(&s.font_family.clone().unwrap_or_else(|| "Arial".into()));
        out.push_str(&format!(
            "Style: {},{font},{fs},{},{},{},{}, {},{},0,0,100,100,0,0,1,{outline},{shadow},2,{margin_l},{margin_r},{margin_v},1\n",
            ass_field(name),
            ass_color(&s.color),
            "&H000000FF&", // secondary ( karaoke ) — unused
            ass_color(&s.outline_color),
            "&H00000000&", // back
            bold,
            italic,
        ));
    }
    out.push('\n');

    out.push_str("[Events]\n");
    out.push_str("Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\n");
    for item in doc.sorted_items() {
        let end = item.end_ms.unwrap_or(i64::MAX);
        if end <= item.start_ms {
            continue;
        }
        let style_name = item.style.clone().unwrap_or_else(|| DEFAULT_STYLE.into());
        // Style must exist in [V4+ Styles] — unknown names fall back.
        // Compare on the SANITIZED form so a hostile style name can't split
        // the Dialogue line via ',' or '\n' (MED-3).
        let style_name = if used.iter().any(|(n, _)| ass_field(n) == ass_field(&style_name)) {
            style_name
        } else {
            DEFAULT_STYLE.into()
        };
        // Free placement (text clips): `\an`+`\pos` pin the text block's
        // alignment point at canvas px; absent coords default to center.
        // `opacity` maps to primary-alpha `\1a` (ASS alpha: 00=opaque).
        let mut override_tags = String::new();
        if item.align.is_some() || item.x.is_some() || item.y.is_some() {
            let align = item.align.unwrap_or(5).clamp(1, 9);
            let x = item.x.unwrap_or((w / 2) as i64);
            let y = item.y.unwrap_or((h / 2) as i64);
            override_tags.push_str(&format!("\\an{align}\\pos({x},{y})"));
        }
        if let Some(op) = item.opacity {
            let a = ((1.0 - op.clamp(0.0, 1.0)) * 255.0).round() as u32;
            override_tags.push_str(&format!("\\1a&H{a:02X}&"));
        }
        // Linear fades (text clips): `\fad(in,out)` — `out` counts back
        // from the event's own end time, matching the GPU envelope.
        let fi = item.fade_in_ms.max(0);
        let fo = item.fade_out_ms.max(0);
        if fi > 0 || fo > 0 {
            override_tags.push_str(&format!("\\fad({fi},{fo})"));
        }
        let text = if override_tags.is_empty() {
            escape_text(&item.text)
        } else {
            format!("{{{override_tags}}}{}", escape_text(&item.text))
        };
        out.push_str(&format!(
            "Dialogue: 0,{},{},{},,0,0,0,,{}\n",
            ass_time(item.start_ms),
            ass_time(end.min(i64::MAX / 2)),
            ass_field(&style_name),
            text,
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::captions::model::CaptionItem;

    #[test]
    fn produces_valid_ass_shape() {
        let doc = CaptionDocument {
            version: 1,
            items: vec![CaptionItem {
                id: "c1".into(), start_ms: 1500, end_ms: Some(3000),
                text: "Hello {world}\nline2".into(), style: None,
            ..Default::default()
            }],
            styles: Default::default(),
        };
        let ass = to_ass(&doc, 1920, 1080);
        assert!(ass.contains("[Script Info]"));
        assert!(ass.contains("PlayResX: 1920"));
        assert!(ass.contains("Style: default"));
        assert!(ass.contains("Dialogue: 0,0:00:01.50,0:00:03.00,default,,0,0,0,,Hello (world)\\Nline2"));
    }

    #[test]
    fn ass_time_format() {
        assert_eq!(ass_time(0), "0:00:00.00");
        assert_eq!(ass_time(65_400), "0:01:05.40");
        assert_eq!(ass_time(3_723_000), "1:02:03.00");
    }

    /// CODEX-wede3areview MED-2: non-ASCII-hex colors must not panic the
    /// byte-slice and must degrade to white.
    #[test]
    fn ass_color_survives_multibyte_and_garbage() {
        assert_eq!(ass_color("#FFD400"), "&H0000D4FF&");
        for bad in ["фыва", "ééééé", "#12345", "#1234567", "gggggg", ""] {
            assert_eq!(ass_color(bad), "&H00FFFFFF&", "input {bad:?}");
        }
    }

    /// CODEX-wede3areview MED-3: fontFamily/style names are interpolated
    /// into comma-separated ASS fields — CR/LF/comma must be neutralized
    /// so a hostile value can't inject lines or shift fields.
    #[test]
    fn ass_fields_neutralize_injection() {
        let doc = CaptionDocument {
            version: 1,
            items: vec![CaptionItem {
                id: "c1".into(), start_ms: 0, end_ms: Some(1000),
                text: "hi".into(), style: Some("evil\nDialogue: 0,0:00:00.00,default,,0,0,0,,pwned".into()),
            ..Default::default()
            }],
            styles: Default::default(),
        };
        let mut style = super::super::model::CaptionStyle::default();
        style.font_family = Some("Evil,Font\nInjected: x".into());
        let mut styles = std::collections::BTreeMap::new();
        styles.insert("evil\nDialogue: 0,0:00:00.00,default,,0,0,0,,pwned".to_string(), style);
        let doc = CaptionDocument { styles, ..doc };
        let ass = to_ass(&doc, 1920, 1080);
        // Exactly one injected-looking Dialogue? No — the hostile style name
        // sanitizes to a single field; count real Dialogue lines = 1.
        assert_eq!(ass.matches("Dialogue: 0,").count(), 1, "{ass}");
        // No raw newline survived inside the Style/Dialogue fields: every
        // line is a well-formed ASS record.
        for line in ass.lines() {
            if line.starts_with("Style:") {
                assert_eq!(line.matches(',').count(), 22, "style field count: {line}");
            }
        }
        // The injected payload must not become its own script line.
        assert!(!ass.lines().any(|l| l.starts_with("Injected")), "{ass}");
    }

    #[test]
    fn text_clip_overrides_emit_an_pos_alpha_and_fad() {
        let doc = CaptionDocument {
            version: 1,
            items: vec![CaptionItem {
                id: "t1".into(), start_ms: 1000, end_ms: Some(3000),
                text: "Title".into(), style: None,
                align: Some(8), x: Some(100), y: Some(50),
                opacity: Some(0.5), fade_in_ms: 200, fade_out_ms: 300,
            ..Default::default()
            }],
            styles: Default::default(),
        };
        let ass = to_ass(&doc, 1920, 1080);
        assert!(ass.contains("\\an8\\pos(100,50)"), "{ass}");
        assert!(ass.contains("\\1a&H80&"), "{ass}");
        assert!(ass.contains("\\fad(200,300)"), "{ass}");
    }
}
