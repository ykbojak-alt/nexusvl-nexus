//! ffmpeg metadata args (E5 §5.1).
//!
//! Only non-empty fields become `-metadata key=value` pairs; `encoder` is
//! always written (provenance). Container support is the caller's concern
//! (mp4/mov accept all of these; webm ignores some — reported, not fatal).

use crate::document::ExportMetadata;

/// ffmpeg `-metadata` argv fragment for `meta` (+ `encoder=NexusVL`).
/// Returns (args, written-keys) — `written` feeds `ExportReport.metadata`.
pub fn args(meta: Option<&ExportMetadata>, creation_time: Option<&str>) -> (Vec<String>, Vec<String>) {
    let mut argv = Vec::new();
    let mut written = Vec::new();
    let push = |key: &str, value: &str, argv: &mut Vec<String>, written: &mut Vec<String>| {
        if !value.trim().is_empty() {
            argv.extend(["-metadata".into(), format!("{key}={value}")]);
            written.push(key.to_string());
        }
    };
    if let Some(m) = meta {
        push("title", &m.title, &mut argv, &mut written);
        push("artist", &m.artist, &mut argv, &mut written);
        push("comment", &m.comment, &mut argv, &mut written);
    }
    if let Some(ts) = creation_time {
        push("creation_time", ts, &mut argv, &mut written);
    }
    // Provenance is unconditional (§5.1).
    argv.extend(["-metadata".into(), "encoder=NexusVL".into()]);
    written.push("encoder".into());
    (argv, written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_fields_skipped_encoder_always_written() {
        let (argv, written) = args(None, None);
        assert_eq!(argv, vec!["-metadata", "encoder=NexusVL"]);
        assert_eq!(written, vec!["encoder"]);
    }

    #[test]
    fn populated_fields_emit_pairs() {
        let m = ExportMetadata {
            title: "Demo".into(),
            artist: "NexusVL".into(),
            comment: String::new(), // empty → skipped
        };
        let (argv, written) = args(Some(&m), Some("2026-12-01T00:00:00Z"));
        assert!(argv.windows(2).any(|w| w == ["-metadata", "title=Demo"]));
        assert!(argv.windows(2).any(|w| w == ["-metadata", "artist=NexusVL"]));
        assert!(argv.windows(2).any(|w| w == ["-metadata", "creation_time=2026-12-01T00:00:00Z"]));
        assert!(!argv.iter().any(|a| a.contains("comment=")));
        assert_eq!(written, vec!["title", "artist", "creation_time", "encoder"]);
    }
}
