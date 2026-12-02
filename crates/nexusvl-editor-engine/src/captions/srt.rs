//! Minimal SRT parser (E3 §E3-C): standard `HH:MM:SS,mmm` timecodes, plain
//! text cues, BOM + CRLF tolerant, malformed cues skipped with warnings —
//! never fatal.

/// One raw cue before normalization (source-timeline ms).
#[derive(Debug, Clone)]
pub struct SrtCue {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

/// Parse SRT text → cues + non-fatal warnings.
pub fn parse(text: &str) -> (Vec<SrtCue>, Vec<String>) {
    let mut warnings = Vec::new();
    // BOM + normalize CRLF/CR → LF.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let text = text.replace("\r\n", "\n").replace('\r', "\n");

    let mut cues = Vec::new();
    // Blocks separated by blank lines; each block: optional index line,
    // timecode line `a --> b`, then text lines.
    for (bi, block) in text.split("\n\n").enumerate() {
        let lines: Vec<&str> = block.lines().filter(|l| !l.trim().is_empty()).collect();
        if lines.is_empty() {
            continue;
        }
        // Find the timecode line (first line containing "-->").
        let ti = lines.iter().position(|l| l.contains("-->"));
        let Some(ti) = ti else {
            warnings.push(format!("srt block {bi}: no timecode — skipped"));
            continue;
        };
        let (start, end) = match parse_timecodes(lines[ti]) {
            Some(v) => v,
            None => {
                warnings.push(format!("srt block {bi}: bad timecode '{}' — skipped", lines[ti].trim()));
                continue;
            }
        };
        let body: Vec<&str> = lines[ti + 1..].to_vec();
        let cue_text = body.join("\n").trim().to_string();
        if cue_text.is_empty() {
            warnings.push(format!("srt block {bi}: empty text — skipped"));
            continue;
        }
        if end <= start {
            warnings.push(format!("srt block {bi}: end <= start — skipped"));
            continue;
        }
        cues.push(SrtCue { start_ms: start, end_ms: end, text: cue_text });
    }
    cues.sort_by_key(|c| (c.start_ms, c.end_ms));
    (cues, warnings)
}

/// `HH:MM:SS,mmm --> HH:MM:SS,mmm` (also accepts `.` ms separator).
fn parse_timecodes(line: &str) -> Option<(i64, i64)> {
    let mut parts = line.split("-->");
    let a = parts.next()?.trim();
    let b = parts.next()?.trim();
    // Strip trailing SRT position metadata after the end timecode.
    let b = b.split_whitespace().next()?;
    Some((parse_tc(a)?, parse_tc(b)?))
}

fn parse_tc(s: &str) -> Option<i64> {
    // HH:MM:SS,mmm | HH:MM:SS.mmm
    let s = s.trim();
    let (hms, ms) = s.split_once([',', '.'])?;
    let mut it = hms.split(':');
    let h: i64 = it.next()?.parse().ok()?;
    let m: i64 = it.next()?.parse().ok()?;
    let sec: i64 = it.next()?.parse().ok()?;
    if it.next().is_some() {
        return None;
    }
    let ms: i64 = format!("{:0<3}", ms).chars().take(3).collect::<String>().parse().ok()?;
    Some(((h * 60 + m) * 60 + sec) * 1000 + ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_two_cues() {
        let s = "1\n00:00:01,000 --> 00:00:02,500\nHello\n\n2\n00:00:03,000 --> 00:00:04,000\nWorld\n";
        let (cues, w) = parse(s);
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].start_ms, 1000);
        assert_eq!(cues[0].end_ms, 2500);
        assert_eq!(cues[1].text, "World");
    }

    #[test]
    fn multiline_bom_crlf() {
        let s = "\u{feff}1\r\n00:00:00,000 --> 00:00:01,000\r\nline one\r\nline two\r\n";
        let (cues, w) = parse(s);
        assert!(w.is_empty());
        assert_eq!(cues[0].text, "line one\nline two");
    }

    #[test]
    fn malformed_skipped_with_warning() {
        let s = "1\nnot-a-timecode\ntext\n\n2\n00:00:02,000 --> 00:00:01,000\nbad range\n\n3\n00:00:05,000 --> 00:00:06,000\nok\n";
        let (cues, w) = parse(s);
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].text, "ok");
        assert_eq!(w.len(), 2, "{w:?}");
    }

    #[test]
    fn dot_millisecond_separator() {
        let (cues, _) = parse("00:00:01.500 --> 00:00:02.000\nx\n");
        assert_eq!(cues[0].start_ms, 1500);
    }
}
