//! Sniffed results pushed by the browser extension. The “Found in the browser” list in the desktop app's sidebar shows them.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Sniffed {
    /// File name or title
    pub t: String,
    /// Online video / MP4 video / image
    pub m: String,
    pub host: String,
    pub url: String,
    /// Icon: list(m3u8) / film / music / image
    pub i: String,
    pub page_url: String,
    pub page_title: String,
    pub size: Option<u64>,
    pub content_type: Option<String>,
    /// Qualities in the M3U8 master playlist (already parsed by the extension)
    pub variants: Vec<String>,
    pub headers: BTreeMap<String, String>,
    pub at: i64,
}

impl Sniffed {
    pub fn from_url(url: &str, content_type: Option<&str>) -> Option<Sniffed> {
        let d = crate::detect::detect(url)?;
        let kind = content_type.and_then(crate::detect::from_content_type).unwrap_or(d.kind);
        let name = url::Url::parse(url).ok()?.path_segments()?.next_back()?.to_string();
        let ext = d.ext.clone().unwrap_or_default();
        // m is the human-readable kind label (the sidebar's “Found in the browser”), written in whatever the interface language was at the time
        let (m, i) = match kind {
            crate::detect::Kind::Hls => (crate::tr!("Streaming video"), "list"),
            _ => match crate::detect::media_kind_of_ext(&ext) {
                "image" => (crate::tr!("Image§kind of one item found in the browser"), "image"),
                "audio" => (crate::tr!("{format} audio", format = ext.to_uppercase()), "music"),
                _ if ext.is_empty() => (crate::tr!("Video§video found in the browser whose URL has no extension, so the format is unknown"), "film"),
                _ => (crate::tr!("{format} video", format = ext.to_uppercase()), "film"),
            },
        };
        Some(Sniffed { t: name, m, host: d.host, url: url.to_string(), i: i.into(), content_type: content_type.map(str::to_string), at: crate::util::now_ms(), ..Default::default() })
    }
}
