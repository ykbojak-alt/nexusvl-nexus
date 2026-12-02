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
fn ass_color(hex: &str) -> String {
    let h = hex.trim_start_matches('#');
    if h.len() == 6 {
        let r = &h[0..2];
        let g = &h[2..4];
        let b = &h[4..6];
        format!("&H00{b}{g}{r}&")
    } else {
        "&H00FFFFFF&".into()
    }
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
        let font = s.font_family.clone().unwrap_or_else(|| "Arial".into());
        out.push_str(&format!(
            "Style: {name},{font},{fs},{},{},{},{}, {},{},0,0,100,100,0,0,1,{outline},{shadow},2,{margin_l},{margin_r},{margin_v},1\n",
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
        let style_name = if used.iter().any(|(n, _)| *n == style_name) { style_name } else { DEFAULT_STYLE.into() };
        out.push_str(&format!(
            "Dialogue: 0,{},{},{},,0,0,0,,{}\n",
            ass_time(item.start_ms),
            ass_time(end.min(i64::MAX / 2)),
            style_name,
            escape_text(&item.text),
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
}
