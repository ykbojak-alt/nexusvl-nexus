//! Annotations for screen recordings: timed text labels and highlight boxes.
//!
//! Annotations live next to the video as `<name>.annotations.json` — a plain JSON
//! array, easy to export/import by hand or from another tool. Burning them into the
//! video is done by `filter_chain` (drawtext/drawbox filters) + the ffmpeg runner in
//! nexusvl-core. Freehand strokes and arrows are deliberately out of scope: drawtext
//! and drawbox cover text and rectangles only.

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// What kind of mark an annotation is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AnnotationKind {
    Text,
    Box,
}

impl Default for AnnotationKind {
    fn default() -> Self {
        AnnotationKind::Text
    }
}

/// One timed mark on the video. Times are milliseconds from the start; `end_ms = None`
/// means "until the end of the video". `x/y/w/h` are pixels in the video's own
/// resolution (for Text only x/y are used; w/h stay 0).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Annotation {
    pub id: String,
    pub kind: AnnotationKind,
    pub start_ms: i64,
    pub end_ms: Option<i64>,
    /// Text payload (kind = text).
    pub text: String,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// Font size in px (text) or border thickness in px, 0 = filled (box).
    pub size: u32,
    /// "#RRGGBB" (a leading '#' is optional; anything unparseable falls back to yellow).
    pub color: String,
    /// Box only: filled highlight vs outline. Ignored for text.
    pub filled: bool,
}

impl Default for Annotation {
    fn default() -> Self {
        Annotation {
            id: String::new(),
            kind: AnnotationKind::Text,
            start_ms: 0,
            end_ms: None,
            text: String::new(),
            x: 40.0,
            y: 40.0,
            w: 0.0,
            h: 0.0,
            size: 0,
            color: String::new(),
            filled: true,
        }
    }
}

/// A fresh id: timestamp + counter, unique enough for a per-video list.
pub fn new_id() -> String {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("a{}-{n}", now_ms())
}

/// `<video>.annotations.json` next to the video file ("demo.mp4" → "demo.annotations.json").
pub fn file_path(video: &Path) -> PathBuf {
    let stem = video.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "recording".into());
    video.with_file_name(format!("{stem}.annotations.json"))
}

/// Load the annotation list for `video`; a missing file means "no annotations".
pub async fn load(video: &Path) -> Result<Vec<Annotation>> {
    let p = file_path(video);
    let Ok(raw) = tokio::fs::read_to_string(&p).await else {
        return Ok(Vec::new());
    };
    let anns: Vec<Annotation> = serde_json::from_str(&raw).map_err(|e| anyhow!("annotations: couldn't parse {}: {e}", p.display()))?;
    Ok(anns)
}

/// Persist the whole list next to `video`. Returns the path written.
pub async fn save(video: &Path, anns: &[Annotation]) -> Result<PathBuf> {
    let p = file_path(video);
    if let Some(dir) = p.parent() {
        tokio::fs::create_dir_all(dir).await?;
    }
    let raw = serde_json::to_string_pretty(anns)?;
    tokio::fs::write(&p, raw).await?;
    Ok(p)
}

/// Parse an annotations file picked by the user (import). Same JSON shape as `save`.
pub async fn parse_file(p: &Path) -> Result<Vec<Annotation>> {
    let raw = tokio::fs::read_to_string(p).await.map_err(|e| anyhow!("annotations: couldn't read {}: {e}", p.display()))?;
    serde_json::from_str(&raw).map_err(|e| anyhow!("annotations: couldn't parse {}: {e}", p.display()))
}

/// ffmpeg `-vf` filter chain drawing every annotation. Empty string when there's nothing
/// drawable — callers should skip the export in that case. Coordinates are pixels in the
/// source video; times are seconds.
pub fn filter_chain(anns: &[Annotation]) -> String {
    anns.iter().filter_map(Annotation::filter).collect::<Vec<_>>().join(",")
}

impl Annotation {
    /// One drawtext/drawbox filter for this annotation, or None when it draws nothing
    /// (empty text, degenerate box, or a non-positive time window).
    fn filter(&self) -> Option<String> {
        let start = self.start_ms.max(0) as f64 / 1000.0;
        let end = self.end_ms.filter(|e| *e > self.start_ms).map(|e| e as f64 / 1000.0);
        let enable = match end {
            Some(e) => format!("between(t,{start:.3},{e:.3})"),
            None => format!("gte(t,{start:.3})"),
        };
        match self.kind {
            AnnotationKind::Text => {
                let text = self.text.trim();
                if text.is_empty() {
                    return None;
                }
                let size = if self.size == 0 { 36 } else { self.size };
                Some(format!(
                    "drawtext=text='{}':x={}:y={}:fontsize={}:fontcolor={}:box=1:boxborderw=4:boxcolor=black@0.55:enable='{enable}'",
                    escape_text(text),
                    fmt(self.x),
                    fmt(self.y),
                    size,
                    color(&self.color, "0xFFFFFF"),
                ))
            }
            AnnotationKind::Box => {
                if self.w <= 1.0 || self.h <= 1.0 {
                    return None;
                }
                let (x, y) = (self.x.min(self.x + self.w), self.y.min(self.y + self.h));
                let (w, h) = (self.w.abs(), self.h.abs());
                let c = color(&self.color, "0xFF3B30");
                if self.filled {
                    Some(format!("drawbox=x={}:y={}:w={}:h={}:color={c}@0.35:t=fill:enable='{enable}'", fmt(x), fmt(y), fmt(w), fmt(h)))
                } else {
                    let t = if self.size == 0 { 3 } else { self.size.min(20) };
                    Some(format!("drawbox=x={}:y={}:w={}:h={}:color={c}:t={t}:enable='{enable}'", fmt(x), fmt(y), fmt(w), fmt(h)))
                }
            }
        }
    }
}

fn fmt(v: f64) -> String {
    let r = (v * 100.0).round() / 100.0;
    if r.fract() == 0.0 {
        format!("{}", r as i64)
    } else {
        format!("{r}")
    }
}

/// "#RRGGBB" / "RRGGBB" / "#RRGGBBAA" → ffmpeg "0xRRGGBB"; anything else → `fallback`.
fn color(input: &str, fallback: &str) -> String {
    let h = input.trim().trim_start_matches('#');
    let b = h.as_bytes();
    if b.len() >= 6 && b[..6].iter().all(|c| c.is_ascii_hexdigit()) {
        format!("0x{}", h[..6].to_ascii_uppercase())
    } else {
        fallback.to_string()
    }
}

/// Escape a drawtext `text='…'` payload: backslash and quote need escaping; `%` would
/// start an expansion (`%{n}`), so it becomes `%%`. `:` and `,` are safe inside the
/// single quotes.
fn escape_text(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\'', "\\'").replace('%', "%%")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(t: &str) -> Annotation {
        Annotation { text: t.into(), ..Default::default() }
    }

    #[test]
    fn filter_text_and_box() {
        let anns = vec![
            text("hello"),
            Annotation { kind: AnnotationKind::Box, x: 10.0, y: 20.0, w: 100.0, h: 50.0, start_ms: 500, end_ms: Some(2500), ..Default::default() },
        ];
        let chain = filter_chain(&anns);
        assert!(chain.contains("drawtext=text='hello'"), "{chain}");
        assert!(chain.contains("drawbox=x=10:y=20:w=100:h=50"), "{chain}");
        assert!(chain.contains("enable='between(t,0.500,2.500)'"), "{chain}");
        assert!(chain.contains("t=fill"), "{chain}");
    }

    #[test]
    fn skips_empty_and_bad_window() {
        let anns = vec![
            text("   "),
            Annotation { kind: AnnotationKind::Box, w: 0.0, h: 10.0, ..Default::default() },
            Annotation { start_ms: 5000, end_ms: Some(1000), ..text("late") }, // end <= start → treated as "to end", still drawn
        ];
        let chain = filter_chain(&anns);
        assert!(!chain.contains("drawbox"), "{chain}");
        assert!(chain.contains("gte(t,5.000)"), "{chain}");
    }

    #[test]
    fn escaping() {
        let a = text("it's 100%, ok: fine, really");
        let f = a.filter().unwrap();
        assert!(f.contains("it\\'s 100%%, ok: fine, really"), "{f}");
    }

    #[tokio::test]
    async fn save_load_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("demo.mp4");
        std::fs::write(&video, b"x").unwrap();
        assert!(load(&video).await.unwrap().is_empty(), "missing file → empty");
        let anns = vec![text("hi")];
        let p = save(&video, &anns).await.unwrap();
        assert_eq!(p.file_name().unwrap().to_string_lossy(), "demo.annotations.json");
        let back = load(&video).await.unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].text, "hi");
    }

    #[tokio::test]
    async fn corrupt_truncated_and_wrong_shape_error() {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("demo.mp4");
        std::fs::write(&video, b"x").unwrap();
        let p = file_path(&video);
        for bad in [
            &b"{not json"[..],                    // garbage
            b"[{\"id\":\"a1\"",                    // truncated mid-object
            b"{\"kind\":\"text\"}",                // valid JSON, not an array
            b"",                                  // empty file
            b"null",                              // JSON null, not an array
        ] {
            tokio::fs::write(&p, bad).await.unwrap();
            assert!(load(&video).await.is_err(), "load should fail on {bad:?}");
        }
    }

    #[tokio::test]
    async fn sparse_entries_fall_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("demo.mp4");
        std::fs::write(&video, b"x").unwrap();
        let p = file_path(&video);
        // `#[serde(default)]` on the struct: missing fields get Annotation::default().
        tokio::fs::write(&p, br#"[{"kind":"box","w":10,"h":20},{"text":"hi"}]"#).await.unwrap();
        let anns = load(&video).await.unwrap();
        assert_eq!(anns.len(), 2);
        assert_eq!(anns[0].kind, AnnotationKind::Box);
        assert_eq!((anns[0].w, anns[0].h), (10.0, 20.0));
        assert_eq!(anns[1].text, "hi");
        assert_eq!(anns[1].kind, AnnotationKind::Text, "missing kind defaults to text");
    }

    #[tokio::test]
    async fn parse_file_validates_picked_json() {
        let dir = tempfile::tempdir().unwrap();
        let good = dir.path().join("good.json");
        tokio::fs::write(&good, br#"[{"kind":"text","text":"yo"}]"#).await.unwrap();
        assert_eq!(parse_file(&good).await.unwrap().len(), 1);

        let bad = dir.path().join("bad.json");
        tokio::fs::write(&bad, b"[{").await.unwrap();
        assert!(parse_file(&bad).await.is_err(), "truncated import file rejected");
        assert!(parse_file(&dir.path().join("missing.json")).await.is_err(), "missing file rejected");
    }
}
