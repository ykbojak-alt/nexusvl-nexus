//! A quick look before downloading: title, duration, thumbnail, roughly how big each quality is.
//! The browser extension's quality menu, copy-link hint and popup panel use it to show “1080p · about 420 MB”.
//!
//! - Sites with an extractor (YouTube, Bilibili…): `yt-dlp -J`, estimating each quality's size from the format table
//! - M3U8: read the master list and the highest quality's segment list, estimating from bitrate × duration
//! - Direct media links: HEAD for the size
//!
//! Results are cached for 10 minutes: the same video gets asked for once each by the menu, the panel and the copy hint.
//!
//! Playlists and multi-video posts: `choose: true` plus `entries` (title, duration, thumbnail), with qualities empty.
//! On failure the error chain carries an `errors::Failure` (error code, one sentence, original text), and the extension host and the command line return the error code from it.
//!
//! The extension can bring the browser's cookies for this site (`probe_ext`): YouTube still only sends them after reporting “needs sign-in / needs verification”.

use crate::detect::{self, Kind};
use crate::errors::ErrorCode;
use crate::login::{Auth, Cookie, Jar};
use crate::model::{Entry, PlaylistRef};
use crate::tools::Toolbox;
use crate::tr;
use anyhow::{anyhow, Result};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct Quality {
    /// 1080p
    pub label: String,
    pub height: Option<u32>,
    /// The estimated byte count
    pub bytes: Option<u64>,
    /// This M3U8 route's segment list address; once the extension picks a quality it downloads this route directly
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uri: Option<String>,
    /// This M3U8 route's audio is in a separate list (downloading the uri directly would have no sound)
    #[serde(rename = "separateAudio", skip_serializing_if = "std::ops::Not::not")]
    pub separate_audio: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct ProbeInfo {
    /// page / hls / file
    pub kind: String,
    /// The video's id on the site (yt-dlp's `id`: on X it's the media id, on YouTube the video id).
    /// The extension compares it with the id it got from the web page to confirm it's this video in this post (a mismatch means no download)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub title: Option<String>,
    pub duration: Option<f64>,
    pub thumbnail: Option<String>,
    pub site: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// Highest to lowest
    pub qualities: Vec<Quality>,
    /// Roughly how big “audio only” is
    pub audio: Option<u64>,
    /// The direct-link file's size
    pub size: Option<u64>,
    /// Playlists and multi-video posts: the user must choose an entry
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub choose: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<Entry>,
    /// YouTube `watch?v=…&list=…`: which playlist this video belongs to
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playlist: Option<PlaylistRef>,
    /// Live stream (read only when `record_live`)
    #[serde(rename = "isLive", skip_serializing_if = "std::ops::Not::not")]
    pub is_live: bool,
    /// Subtitles downloadable on the site (manual subtitles all listed, automatic ones only the original language, see `subtitle::tracks_from_info`). Used by the extension menu's “Subtitles” section
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub subs: Vec<crate::subtitle::Track>,
    /// The video's language (yt-dlp's `language`), used by the extension to order subtitles (the original language comes first)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
}

type Cache = Mutex<HashMap<String, (Instant, ProbeInfo)>>;
static CACHE: once_cell::sync::Lazy<Cache> = once_cell::sync::Lazy::new(Default::default);
const TTL: Duration = Duration::from_secs(600);

fn cached(url: &str) -> Option<ProbeInfo> {
    let c = CACHE.lock().unwrap();
    c.get(url).filter(|(t, _)| t.elapsed() < TTL).map(|(_, v)| v.clone())
}

fn remember(url: &str, v: &ProbeInfo) {
    let mut c = CACHE.lock().unwrap();
    c.retain(|_, (t, _)| t.elapsed() < TTL);
    if c.len() > 200 {
        c.clear();
    }
    c.insert(url.to_string(), (Instant::now(), v.clone()));
}

pub async fn probe(tools: &Toolbox, http: &reqwest::Client, url: &str, headers: &BTreeMap<String, String>) -> Result<ProbeInfo> {
    probe_with(tools, http, url, headers, &Auth::default()).await
}

/// The extension asks with the browser's cookies (`cookies` is the result of chrome.cookies.getAll, `user_agent` is the browser's).
/// YouTube: don't send them first; send them and read once more after reporting “needs sign-in / needs verification” (the same rule as when downloading). Temporary cookies file goes in `dir` and is deleted afterwards
pub async fn probe_ext(tools: &Toolbox, http: &reqwest::Client, url: &str, headers: &BTreeMap<String, String>, cookies: Vec<Cookie>, user_agent: Option<String>, dir: PathBuf) -> Result<ProbeInfo> {
    if cookies.is_empty() {
        return probe(tools, http, url, headers).await;
    }
    let auth = crate::login::extension_auth(cookies, user_agent, tools, dir).await;
    if !crate::login::is_youtube(url) {
        return probe_with(tools, http, url, headers, &auth).await;
    }
    match probe(tools, http, url, headers).await {
        Err(e) if crate::errors::failure_in(&e).is_some_and(|f| matches!(f.code, ErrorCode::NeedLogin | ErrorCode::NeedVerify)) => probe_with(tools, http, url, headers, &auth).await,
        r => r,
    }
}

async fn probe_with(tools: &Toolbox, http: &reqwest::Client, url: &str, headers: &BTreeMap<String, String>, auth: &Auth) -> Result<ProbeInfo> {
    // Redirect wrappers, the Bilibili language prefix, Dropbox share pages and Commons file pages are straightened out first (detect::canonical)
    let url = &crate::detect::canonical(url);
    // Results with cookies are cached separately (signing in may expose more qualities)
    let key = if auth.is_empty() { url.to_string() } else { format!("{url}#login") };
    if let Some(v) = cached(&key) {
        return Ok(v);
    }
    let d = detect::detect(url).ok_or_else(|| anyhow!(tr!("The link is incomplete")))?;
    let jar = auth.jar();
    let v = match d.kind {
        Kind::Hls => hls(http, url, headers, &jar).await?,
        Kind::File => match file(http, url, headers, &jar).await? {
            Some(v) => v,
            // Address ends in .mp4/.jpg but opens as a web page (Dropbox share page, Commons file page): leave it to the download engine (FIXES item 9)
            None => page(tools, http, url, headers, auth).await?,
        },
        Kind::Page => page(tools, http, url, headers, auth).await?,
    };
    remember(&key, &v);
    Ok(v)
}

async fn page(tools: &Toolbox, http: &reqwest::Client, url: &str, headers: &BTreeMap<String, String>, auth: &Auth) -> Result<ProbeInfo> {
    // The read itself takes up to 2 minutes and may auto-retry, so leave a little extra
    tokio::time::timeout(Duration::from_secs(300), ytdlp(tools, http, url, headers, auth))
        .await
        .map_err(|_| anyhow::Error::new(crate::errors::Failure::new(crate::errors::ErrorCode::Network, tr!("Getting video info is taking too long. The network may be unstable"), format!("probe timed out: {url}"))))?
}

async fn ytdlp(tools: &Toolbox, http: &reqwest::Client, url: &str, headers: &BTreeMap<String, String>, auth: &Auth) -> Result<ProbeInfo> {
    use crate::engine::ytdlp::{probe_url, ProbeReq, Probed};
    let note = |s: String| tracing::info!("Reading {url}: {s}");
    let r = ProbeReq { url, headers, item: None, record_live: false, note: &note, auth: (!auth.is_empty()).then_some(auth), extra: vec![] };
    Ok(match probe_url(tools, http, &r).await? {
        Probed::Video { raw, playlist, .. } => ProbeInfo { playlist, ..from_ytdlp(&raw) },
        Probed::List { title, entries, id } => ProbeInfo { kind: "page".into(), id, title, thumbnail: entries.iter().find_map(|e| e.thumb.clone()), choose: true, entries, ..Default::default() },
    })
}

/// yt-dlp `-J` result → each quality's size. Split out separately to make testing easy.
pub fn from_ytdlp(v: &Value) -> ProbeInfo {
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let dur = v.get("duration").and_then(Value::as_f64);
    let formats = v.get("formats").and_then(Value::as_array).cloned().unwrap_or_default();
    let size_of = |f: &Value| -> Option<u64> {
        f.get("filesize").and_then(Value::as_u64).or_else(|| f.get("filesize_approx").and_then(Value::as_u64)).or_else(|| {
            let tbr = f.get("tbr").and_then(Value::as_f64)?;
            Some((tbr * 1000.0 / 8.0 * dur?) as u64)
        })
    };
    let codec = |f: &Value, k: &str| f.get(k).and_then(Value::as_str).map(|c| c != "none");
    // Pick the best audio-only format
    let audio = formats
        .iter()
        .filter(|f| codec(f, "vcodec") == Some(false) && codec(f, "acodec") != Some(false))
        .max_by(|a, b| {
            let r = |f: &Value| f.get("abr").or_else(|| f.get("tbr")).and_then(Value::as_f64).unwrap_or(0.0);
            r(a).partial_cmp(&r(b)).unwrap_or(std::cmp::Ordering::Equal)
        });
    let audio_bytes = audio.and_then(size_of);
    // For each quality take the highest-bitrate video format; ones without audio get the audio route added.
    // Qualities are named by the short edge: a portrait 1080×1920 is 1080p, not 1920p (found by the extension: Bilibili portrait was listed as “1920p, 854p, 640p”)
    let mut best: BTreeMap<u32, (f64, Option<u64>)> = BTreeMap::new();
    for f in &formats {
        if codec(f, "vcodec") == Some(false) {
            continue;
        }
        let Some(h) = short_edge(f).filter(|h| *h >= 144) else { continue };
        let tbr = f.get("tbr").and_then(Value::as_f64).unwrap_or(0.0);
        let mut bytes = size_of(f);
        if codec(f, "acodec") == Some(false) {
            bytes = bytes.map(|b| b + audio_bytes.unwrap_or(0));
        }
        let e = best.entry(h).or_insert((-1.0, None));
        if tbr > e.0 || (e.1.is_none() && bytes.is_some()) {
            *e = (tbr, bytes);
        }
    }
    let mut qualities: Vec<Quality> = best.into_iter().rev().map(|(h, (_, bytes))| Quality { label: format!("{h}p"), height: Some(h), bytes, ..Default::default() }).collect();
    if qualities.is_empty() {
        // No format table (direct-link web pages etc.): at least give the overall size
        if let Some(h) = short_edge(v) {
            qualities.push(Quality { label: format!("{h}p"), height: Some(h), bytes: size_of(v), ..Default::default() });
        }
    }
    ProbeInfo {
        kind: "page".into(),
        id: s("id"),
        title: s("title"),
        duration: dur,
        thumbnail: s("thumbnail"),
        site: s("extractor_key").or_else(|| s("extractor")),
        width: v.get("width").and_then(Value::as_u64).map(|x| x as u32),
        height: qualities.first().and_then(|q| q.height).or_else(|| short_edge(v)),
        qualities,
        audio: audio_bytes,
        size: None,
        is_live: v.get("live_status").and_then(Value::as_str) == Some("is_live"),
        subs: crate::subtitle::tracks_from_info(v),
        lang: s("language"),
        ..Default::default()
    }
}

/// A format's quality number: the short edge when both width and height are present, the height when only height is
pub fn short_edge(f: &Value) -> Option<u32> {
    let n = |k: &str| f.get(k).and_then(Value::as_u64).map(|x| x as u32).filter(|x| *x > 0);
    match (n("width"), n("height")) {
        (Some(w), Some(h)) => Some(w.min(h)),
        (_, h) => h,
    }
}

async fn hls(http: &reqwest::Client, url: &str, headers: &BTreeMap<String, String>, jar: &Jar) -> Result<ProbeInfo> {
    let p = crate::engine::hls::probe(http, url, headers, jar).await?;
    let qualities = p
        .variants
        .iter()
        .map(|v| Quality {
            label: v.p.clone(),
            height: v.p.trim_end_matches('p').parse().ok(),
            bytes: (v.mb > 0.0).then(|| (v.mb * 1e6) as u64),
            uri: Some(v.uri.clone()),
            separate_audio: v.audio.is_some(),
        })
        .collect::<Vec<_>>();
    // Audio only: rough estimate at 128 kbps
    let audio = p.info.duration.map(|d| (d * 128_000.0 / 8.0) as u64);
    Ok(ProbeInfo { kind: "hls".into(), duration: p.info.duration, height: p.info.height, qualities, audio, ..Default::default() })
}

/// Direct link: HEAD for the size. Returns None when it opens as a web page (leave it to the download engine); radio streams error out as live (FIXES item 13)
async fn file(http: &reqwest::Client, url: &str, headers: &BTreeMap<String, String>, jar: &Jar) -> Result<Option<ProbeInfo>> {
    let h = crate::engine::aria2::head(http, url, headers, jar).await?;
    if h.is_html() {
        return Ok(None);
    }
    if h.content_type.as_deref().is_some_and(|c| c.to_ascii_lowercase().contains("mpegurl")) {
        // The address has no .m3u8 suffix but is really M3U8
        return hls(http, url, headers, jar).await.map(Some);
    }
    if h.is_stream() {
        return Err(anyhow::Error::new(crate::errors::radio(format!("audio stream without length (icy={}): {url}", h.icy))));
    }
    // A HEAD response has no body, and reqwest's content_length() can't give the size, so read the header directly
    let size = match h.size {
        Some(s) => Some(s),
        None => {
            let mut r = http.head(url);
            for (k, v) in headers {
                r = r.header(k, v);
            }
            r = jar.apply(r, url, headers);
            r.send().await.ok().and_then(|r| r.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|s| s.parse().ok())).filter(|n: &u64| *n > 0)
        }
    };
    Ok(Some(ProbeInfo { kind: "file".into(), title: Some(h.filename), size, ..Default::default() }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ytdlp_sizes() {
        let v = json!({
            "title": "Sintel", "duration": 100.0, "thumbnail": "https://i/x.jpg", "extractor_key": "Youtube",
            "formats": [
                {"format_id": "140", "vcodec": "none", "acodec": "mp4a", "abr": 128.0, "filesize": 1_600_000},
                {"format_id": "139", "vcodec": "none", "acodec": "mp4a", "abr": 48.0, "filesize": 600_000},
                {"format_id": "137", "vcodec": "avc1", "acodec": "none", "height": 1080, "tbr": 4000.0, "filesize": 50_000_000},
                {"format_id": "248", "vcodec": "vp9", "acodec": "none", "height": 1080, "tbr": 2500.0, "filesize": 31_000_000},
                {"format_id": "22", "vcodec": "avc1", "acodec": "mp4a", "height": 720, "tbr": 2000.0},
                {"format_id": "sb0", "vcodec": "none", "acodec": "none", "format_note": "storyboard"},
                {"format_id": "18", "vcodec": "avc1", "acodec": "mp4a", "height": 360, "tbr": 600.0, "filesize_approx": 7_500_000}
            ]
        });
        let p = from_ytdlp(&v);
        assert_eq!(p.title.as_deref(), Some("Sintel"));
        assert_eq!(p.height, Some(1080));
        let labels: Vec<_> = p.qualities.iter().map(|q| (q.label.as_str(), q.bytes)).collect();
        // 1080p: the highest-bitrate route plus the best audio; 720p has no size so estimate from bitrate × duration
        assert_eq!(labels, vec![("1080p", Some(51_600_000)), ("720p", Some(25_000_000)), ("360p", Some(7_500_000))]);
        assert_eq!(p.audio, Some(1_600_000));
        // A result with no id, subtitles or language doesn't carry these fields
        let j = serde_json::to_value(&p).unwrap();
        assert!(p.id.is_none() && j.get("id").is_none() && j.get("subs").is_none() && j.get("lang").is_none());
    }

    /// The id used by the extension to compare: for an X post the `id` yt-dlp returns is the media id (the same as in the web page's cover address amplify_video_thumb/<id>/, measured 2026-11-28)
    #[test]
    fn ytdlp_id() {
        let v = json!({"id": "2126337185918201857", "display_id": "2126359984024027269", "title": "x", "duration": 5.0,
            "formats": [{"vcodec": "avc1", "acodec": "mp4a", "height": 720, "tbr": 900.0}]});
        let p = from_ytdlp(&v);
        assert_eq!(p.id.as_deref(), Some("2126337185918201857"));
        assert_eq!(serde_json::to_value(&p).unwrap()["id"], "2126337185918201857");
    }

    /// The extension menu's “Subtitles”: brings back the subtitle list and the video language while reading qualities (YouTube automatic captions list only the original language)
    #[test]
    fn ytdlp_subs() {
        let v = json!({"id": "x", "language": "en", "duration": 5.0, "formats": [{"vcodec": "avc1", "acodec": "mp4a", "height": 720, "tbr": 900.0}],
            "subtitles": {"zh-Hans": [{"ext": "vtt", "name": "Chinese (Simplified)"}], "live_chat": [{"ext": "json"}]},
            "automatic_captions": {"en-orig": [{"ext": "vtt", "name": "English (Original)"}], "en": [{"ext": "vtt"}], "de-en": [{"ext": "vtt"}], "fr": [], "ja": [], "ko": [], "es": [], "it": []}});
        let p = from_ytdlp(&v);
        assert_eq!(p.lang.as_deref(), Some("en"));
        let j = serde_json::to_value(&p).unwrap();
        assert_eq!(j["subs"], json!([{"code": "zh-Hans", "name": "Chinese (Simplified)", "auto": false}, {"code": "en-orig", "name": "English", "auto": true}]));
    }

    /// Portrait qualities are named by the short edge (found by the extension: Bilibili portrait was listed as “1920p, 854p, 640p”). bilibili-d0e5fb is 864×1920
    #[test]
    fn vertical_labels() {
        let v = json!({"title": "Portrait", "duration": 100.0, "width": 864, "height": 1920, "formats": [
            {"format_id": "100026", "vcodec": "av01", "acodec": "none", "width": 864, "height": 1920, "tbr": 1000.0},
            {"format_id": "100024", "vcodec": "av01", "acodec": "none", "width": 480, "height": 854, "tbr": 500.0},
            {"format_id": "100023", "vcodec": "av01", "acodec": "none", "width": 360, "height": 640, "tbr": 300.0},
            {"format_id": "30280", "vcodec": "none", "acodec": "mp4a", "abr": 128.0, "filesize": 1_600_000}]});
        let p = from_ytdlp(&v);
        assert_eq!(p.qualities.iter().map(|q| q.label.as_str()).collect::<Vec<_>>(), ["864p", "480p", "360p"]);
        assert_eq!(p.height, Some(864));
        // Landscape still goes by height
        let h = json!({"duration": 10.0, "formats": [{"vcodec": "avc1", "width": 1920, "height": 1080, "tbr": 4000.0}, {"vcodec": "avc1", "width": 1920, "height": 800, "tbr": 3000.0}]});
        assert_eq!(from_ytdlp(&h).qualities.iter().map(|q| q.label.as_str()).collect::<Vec<_>>(), ["1080p", "800p"]);
        assert_eq!(short_edge(&json!({"height": 720})), Some(720));
    }

    #[test]
    fn cache_roundtrip() {
        let v = ProbeInfo { kind: "file".into(), size: Some(3), ..Default::default() };
        remember("https://cache.test/a.mp4", &v);
        assert_eq!(cached("https://cache.test/a.mp4").unwrap().size, Some(3));
        assert!(cached("https://cache.test/b.mp4").is_none());
    }
}
