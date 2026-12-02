//! Timeline markers → MP4/MOV chapters (W-070 markers).
//!
//! [`crate::document::TrackSet::markers`] become ffmpeg chapters by
//! feeding a generated `ffmetadata` file as an extra `-f ffmetadata`
//! input and mapping its chapters onto the output (`-map_chapters`).
//! Chapter spans run marker→next-marker (last → document end); markers
//! with empty names or out-of-range positions are skipped, never fatal.

use std::path::{Path, PathBuf};

use crate::document::TrackMarker;

/// Sorted, in-range, named markers.
fn usable(markers: &[TrackMarker], duration_ms: i64) -> Vec<&TrackMarker> {
    let mut v: Vec<&TrackMarker> = markers
        .iter()
        .filter(|m| !m.name.trim().is_empty() && m.at_ms >= 0 && m.at_ms < duration_ms.max(1))
        .collect();
    v.sort_by_key(|m| m.at_ms);
    // Duplicate positions: first wins (stable sort keeps document order).
    v.dedup_by_key(|m| m.at_ms);
    v
}

/// ffmetadata body for `markers` over `[0, duration_ms)`.
/// TIMEBASE is 1/1000 so START/END are plain milliseconds.
pub fn ffmetadata(markers: &[TrackMarker], duration_ms: i64) -> String {
    let ms = duration_ms.max(1);
    let mut out = String::from(";FFMETADATA1\n");
    let list = usable(markers, ms);
    for (i, m) in list.iter().enumerate() {
        let start = m.at_ms.max(0);
        let end = list.get(i + 1).map(|n| n.at_ms).unwrap_or(ms);
        if end <= start {
            continue;
        }
        out.push_str("[CHAPTER]\nTIMEBASE=1/1000\n");
        out.push_str(&format!("START={start}\nEND={end}\n"));
        out.push_str(&format!("title={}\n", m.name.replace('\n', " ").replace('\r', " ")));
    }
    out
}

/// Whether markers produce at least one chapter.
pub fn has_chapters(markers: &[TrackMarker], duration_ms: i64) -> bool {
    ffmetadata(markers, duration_ms).contains("[CHAPTER]")
}

/// Write the ffmetadata file next to `anchor` (same dir → same volume,
/// no cross-device rename issues) with a unique name; caller deletes.
pub fn write_temp(markers: &[TrackMarker], duration_ms: i64, anchor: &Path) -> std::io::Result<PathBuf> {
    let dir = anchor.parent().unwrap_or_else(|| Path::new("."));
    let body = ffmetadata(markers, duration_ms);
    for attempt in 0..100u32 {
        let p = dir.join(format!(
            ".nexusvl-chapters-{}-{attempt}.ffmeta",
            std::process::id()
        ));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(mut f) => {
                use std::io::Write;
                f.write_all(body.as_bytes())?;
                return Ok(p);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "could not allocate chapters temp file",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(id: &str, at: i64, name: &str) -> TrackMarker {
        TrackMarker { id: id.into(), at_ms: at, name: name.into() }
    }

    #[test]
    fn ffmetadata_orders_and_spans_chapters() {
        let f = ffmetadata(
            &[m("b", 2_000, "Second"), m("a", 500, "First"), m("x", 9_999, "Late"), m("e", 700, "  ")],
            4_000,
        );
        assert!(f.starts_with(";FFMETADATA1\n"));
        assert!(f.contains("START=500\nEND=2000\ntitle=First"), "{f}");
        assert!(f.contains("START=2000\nEND=4000\ntitle=Second"), "{f}");
        assert!(!f.contains("Late") && !f.contains("9_999"), "{f}");
        assert_eq!(f.matches("[CHAPTER]").count(), 2);
    }

    #[test]
    fn no_markers_no_chapters() {
        assert!(!has_chapters(&[], 1_000));
        assert_eq!(ffmetadata(&[], 1_000), ";FFMETADATA1\n");
    }
}
