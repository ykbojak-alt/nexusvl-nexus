//! Douyin: read video info from an invisible web page (the download engine can't; invisible web pages are in `webpage.rs`, desktop app only).
//!
//! yt-dlp's Douyin extractor sends only the video id to `/aweme/v1/web/aweme/detail/`, while Douyin requires signature parameters the page computes itself (a_bogus etc.), returning 403 without them,
//! and 504 when impersonating Safari; no matter how fresh the cookies or whether signed in (the yt-dlp source has a TODO here; measured on 2026-11-28 with 2026.11.23).
//! The detail the page itself requests holds direct mp4 links for each quality (downloadable without a Referer, with audio), so open the video page in an invisible web page, catch this detail
//! and turn it into yt-dlp's info JSON (the format table follows yt-dlp's `_parse_aweme_video_app`); choosing quality, downloading, converting and adding to the library then go through `--load-info-json` as usual.
//!
//! The page's own detail request is sometimes blocked by Douyin (returning `Blocked by ArgusSecurityPlugin Sign Invalid`, the page then plays another video from the recommendation feed):
//! 2026-11-28: opening offscreen 8 times in a row got 3 blocks. When blocked, reopen, up to [`ATTEMPTS`] times; if all fail, report “needs verification”
//! (opening the Douyin page once in the sign-in window leaves better state in that store, and the read uses the same one).

use crate::engine::ytdlp::{info_from_json, Probed};
use crate::errors::{self, ErrorCode, Failure};
use crate::tr;
use crate::webpage::{self, Capture, Verdict};
use serde_json::{json, Map, Value};
use std::time::Duration;

/// How many times to open the page at most
pub const ATTEMPTS: usize = 3;
/// How long to wait each time at most (the page is 850 KB, and the detail is usually requested within seconds)
const PAGE_TIMEOUT: Duration = Duration::from_secs(20);
/// After this many blocks in the same page, stop waiting (the page itself requests four or five more times, then switches to the recommendation feed)
const BLOCKED_ENOUGH: usize = 3;
/// The most characters in a title (same as yt-dlp; the full text goes in the description)
const TITLE_CHARS: usize = 72;

fn host_of(url: &str) -> Option<(String, url::Url)> {
    let u = url::Url::parse(url.trim()).ok()?;
    let h = u.host_str()?.to_ascii_lowercase();
    Some((h, u))
}

fn under(host: &str, d: &str) -> bool {
    host == d || host.ends_with(&format!(".{d}"))
}

/// Douyin's share short link (`v.douyin.com/xxxx/`); needs one network redirect to know which video it is
pub fn is_short(url: &str) -> bool {
    host_of(url).is_some_and(|(h, _)| h == "v.douyin.com")
}

/// The video id in a link: `douyin.com/video/<id>`, `iesdouyin.com/share/video/<id>`, `douyin.com/…?modal_id=<id>` (videos opened from the featured page or a profile).
/// Image posts (`/note/`), live streams (`live.douyin.com`) and short links don't count
pub fn video_id(url: &str) -> Option<String> {
    let (h, u) = host_of(url)?;
    if !(under(&h, "douyin.com") || under(&h, "iesdouyin.com")) || h == "live.douyin.com" || h == "v.douyin.com" {
        return None;
    }
    let digits = |s: &str| (s.len() >= 6 && s.chars().all(|c| c.is_ascii_digit())).then(|| s.to_string());
    let segs: Vec<&str> = u.path_segments().map(|s| s.filter(|x| !x.is_empty()).collect()).unwrap_or_default();
    let from_path = match segs.as_slice() {
        ["video", id, ..] | ["share", "video", id, ..] => digits(id),
        _ => None,
    };
    from_path.or_else(|| u.query_pairs().find(|(k, _)| k == "modal_id").and_then(|(_, v)| digits(&v)))
}

/// Reads this link on download (desktop app, a Douyin video or short link). When the info expires and must be re-read, yt-dlp can't read it itself, so it has to be read from the page again
pub fn handles(url: &str) -> bool {
    webpage::reader().is_some() && (video_id(url).is_some() || is_short(url))
}

/// Follow a short link once, returning the address it lands on
async fn follow(http: &reqwest::Client, url: &str) -> Option<String> {
    let r = tokio::time::timeout(Duration::from_secs(15), http.get(url).send()).await.ok()?.ok()?;
    Some(r.url().to_string())
}

/// A Douyin video: read from an invisible web page. Returns None for a non-Douyin video, or when there's no invisible page (command line, mobile), leaving it to the download engine as usual
pub async fn probe(http: &reqwest::Client, url: &str, note: &(dyn Fn(String) + Send + Sync)) -> Option<Result<Probed, Failure>> {
    let reader = webpage::reader()?;
    let id = match video_id(url) {
        Some(id) => id,
        None if is_short(url) => video_id(&follow(http, url).await?)?,
        None => return None,
    };
    let page = format!("https://www.douyin.com/video/{id}");
    tracing::info!("Douyin {id}: the download engine can't read it, reading from an invisible web page ({page})");
    let mut last: Option<String> = None;
    for n in 1..=ATTEMPTS {
        let want = format!("aweme_id={id}");
        let mut blocked = 0usize;
        let judge = Box::new(move |api: &str, body: &str| {
            // The page also requests details of recommended videos: only take this video's
            if !api.contains(&want) {
                return Verdict::Wait;
            }
            if usable(body) {
                return Verdict::Take;
            }
            blocked += 1;
            if blocked >= BLOCKED_ENOUGH {
                Verdict::Stop
            } else {
                Verdict::Wait
            }
        });
        let seen = match reader.capture(Capture { url: page.clone(), timeout: PAGE_TIMEOUT, judge }).await {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!("Douyin {id}: the invisible web page wouldn't open: {e:#}");
                return None;
            }
        };
        tracing::info!("Douyin {id}: attempt {n}, caught {} details, {}", seen.count, if seen.taken.is_some() { "got it" } else { "nothing" });
        if let Some(body) = seen.taken {
            let detail: Value = match serde_json::from_str(&body) {
                Ok(v) => v,
                Err(e) => return Some(Err(errors::by_code(ErrorCode::Unknown, &page, format!("douyin page: bad aweme detail JSON: {e}")))),
            };
            return Some(to_info(&detail, &page).map(|raw| Probed::Video { info: info_from_json(&raw), raw, playlist: None, extra: vec![] }));
        }
        last = seen.last.or(last);
        if n < ATTEMPTS {
            note(tr!("The Douyin page didn't give the video info this time. Opening it again"));
        }
    }
    let raw = format!("douyin page: no aweme detail after {ATTEMPTS} tries (last: {}): {page}", last.as_deref().map(|s| s.chars().take(120).collect::<String>()).unwrap_or_else(|| "no response".into()));
    Some(Err(errors::by_code(ErrorCode::NeedVerify, &page, raw)))
}

/// Whether this detail caught by the page is usable: it has a video, or it clearly says the video is gone (status_code 0, aweme_detail null).
/// Blocked ones (“Blocked by ArgusSecurityPlugin Sign Invalid”), empty ones and other errors are unusable
fn usable(body: &str) -> bool {
    let t = body.trim_start();
    if !t.starts_with('{') {
        return false;
    }
    let Ok(v) = serde_json::from_str::<Value>(t) else { return false };
    v.get("aweme_detail").is_some_and(Value::is_object) || (v.get("status_code").and_then(Value::as_i64) == Some(0) && v.get("aweme_detail").is_some_and(Value::is_null) && v.get("filter_detail").is_some())
}

fn s<'a>(v: &'a Value, path: &[&str]) -> Option<&'a str> {
    path.iter().try_fold(v, |v, k| v.get(*k))?.as_str().filter(|s| !s.is_empty())
}

fn n(v: &Value, path: &[&str]) -> Option<i64> {
    let x = path.iter().try_fold(v, |v, k| v.get(*k))?;
    x.as_i64().or_else(|| x.as_str().and_then(|s| s.parse().ok()))
}

/// Pick one of a group of mirror addresses: the CDN one first, and an API address like `www.douyin.com/aweme/v1/play/` last (yt-dlp says API downloads may be blocked)
fn pick_url(list: &Value) -> Option<String> {
    let urls: Vec<&str> = list.as_array()?.iter().filter_map(Value::as_str).filter(|u| u.starts_with("http")).collect();
    urls.iter().find(|u| !u.contains("aweme/v1")).or(urls.first()).map(|u| u.to_string())
}

/// Title: the description is cut at the first hashtag (#…) or @mention, and cut again if too long; if that leaves nothing, use the original text, and if that's empty too, the video id.
/// Hashtags often sit right after the text (“colliding.#basketball”); a # or @ right after an English letter or digit doesn't count (“C#”, email)
fn title_of(desc: &str, id: &str) -> String {
    let mut prev: Option<char> = None;
    let mut cut = desc.len();
    for (i, c) in desc.char_indices() {
        if (c == '#' || c == '@') && !prev.is_some_and(|p| p.is_ascii_alphanumeric()) {
            cut = i;
            break;
        }
        prev = Some(c);
    }
    let t = desc[..cut].split_whitespace().collect::<Vec<_>>().join(" ");
    let t = t.trim();
    let t = if t.is_empty() { desc.trim() } else { t };
    let t = if t.is_empty() { id } else { t };
    if t.chars().count() > TITLE_CHARS {
        format!("{}...", t.chars().take(TITLE_CHARS - 3).collect::<String>())
    } else {
        t.to_string()
    }
}

/// Build the format table: one entry per address (url_key)
struct Formats {
    list: Vec<Value>,
    keys: Vec<String>,
    headers: Value,
}

impl Formats {
    fn add(&mut self, id: String, addr: &Value, h265: bool, tbr: Option<f64>, fps: Option<i64>) {
        let key = s(addr, &["url_key"]).map(str::to_string).unwrap_or_else(|| id.clone());
        if key.contains("bytevc2") || self.keys.contains(&key) {
            return;
        }
        let Some(url) = addr.get("url_list").and_then(pick_url) else { return };
        self.keys.push(key);
        let mut f = Map::new();
        f.insert("format_id".into(), json!(id));
        f.insert("url".into(), json!(url));
        f.insert("ext".into(), json!("mp4"));
        f.insert("protocol".into(), json!("https"));
        f.insert("vcodec".into(), json!(if h265 { "h265" } else { "h264" }));
        f.insert("acodec".into(), json!("aac"));
        f.insert("http_headers".into(), self.headers.clone());
        for (k, x) in [("width", n(addr, &["width"])), ("height", n(addr, &["height"])), ("filesize", n(addr, &["data_size"])), ("fps", fps)] {
            if let Some(x) = x.filter(|x| *x > 0) {
                f.insert(k.into(), json!(x));
            }
        }
        if let Some(t) = tbr.filter(|t| *t > 0.0) {
            f.insert("tbr".into(), json!(t));
        }
        self.list.push(Value::Object(f));
    }
}

/// Drop h265 whose bitrate is lower than the best h264. Douyin's 2160p and 1440p are mostly low-bitrate h265 (`adapt_lowest_4_1`: 4K is only 2.4 Mbps,
/// 1080p h264 is 5.8 Mbps, measured 2026-11-28), and the quality menu puts them first; downloading to MP4 then prefers h264 (the -S in `ytdlp::download_args`),
/// so picking “2160p” downloads 1080p and the size shown in the menu doesn't match either. When there's no h264, all h265 is kept; higher-bitrate h265 is kept too
fn drop_weak_h265(list: Vec<Value>) -> Vec<Value> {
    let tbr = |f: &Value| f.get("tbr").and_then(Value::as_f64).unwrap_or(0.0);
    let h264 = |f: &Value| f.get("vcodec").and_then(Value::as_str) == Some("h264");
    let Some(best) = list.iter().filter(|f| h264(f)).map(tbr).reduce(f64::max) else { return list };
    list.into_iter().filter(|f| h264(f) || tbr(f) > best).collect()
}

/// The page's detail → yt-dlp's info JSON (for `--load-info-json`). The format table follows yt-dlp's `_parse_aweme_video_app`:
/// - one format per `bit_rate`, `is_h265` / `is_bytevc1` means h265; ByteDance's own bytevc2 (h266) can't be played, so it's skipped
/// - `download_addr` is watermarked (and a 720×720 square), so it's skipped; `play_addr` duplicates one of the bitrate entries, so it's used only when there's no `bit_rate`
/// - all are mp4 with audio (measured 2026-11-28: h264 + aac)
/// - h265 with a lower bitrate than the best h264 is skipped (see [`drop_weak_h265`])
pub fn to_info(detail: &Value, page: &str) -> Result<Value, Failure> {
    let Some(a) = detail.get("aweme_detail").filter(|a| a.is_object()) else {
        let why = s(detail, &["filter_detail", "detail_msg"]).or_else(|| s(detail, &["filter_detail", "filter_reason"])).unwrap_or("aweme_detail is null");
        return Err(errors::by_code(ErrorCode::Unavailable, page, format!("douyin page: {why}: {page}")));
    };
    let id = s(a, &["aweme_id"]).map(str::to_string).or_else(|| video_id(page)).unwrap_or_default();
    if a.get("images").and_then(Value::as_array).is_some_and(|v| !v.is_empty()) {
        return Err(errors::image_post(format!("douyin page: image post {id}: {page}")));
    }
    let v = a.get("video").cloned().unwrap_or(Value::Null);
    // Source only; the User-Agent is left to yt-dlp (with sign-in state it decides by --impersonate / --user-agent, and hard-coding it here would mismatch the impersonated browser)
    let headers = json!({"Referer": "https://www.douyin.com/"});
    let mut t = Formats { list: vec![], keys: vec![], headers };
    let is_h265 = |b: &Value| n(b, &["is_h265"]).unwrap_or(0) != 0 || n(b, &["is_bytevc1"]).unwrap_or(0) != 0;
    for b in v.get("bit_rate").and_then(Value::as_array).into_iter().flatten() {
        let Some(addr) = b.get("play_addr") else { continue };
        let fid = s(b, &["gear_name"]).map(str::to_string).unwrap_or_else(|| format!("br{}", n(b, &["bit_rate"]).unwrap_or(0)));
        t.add(fid, addr, is_h265(b), n(b, &["bit_rate"]).map(|x| x as f64 / 1000.0), n(b, &["FPS"]));
    }
    if t.list.is_empty() {
        if let Some(addr) = v.get("play_addr") {
            t.add("play_addr".into(), addr, is_h265(&v), None, None);
        }
    }
    let formats = drop_weak_h265(t.list);
    if formats.is_empty() {
        return Err(errors::by_code(ErrorCode::NoMedia, page, format!("douyin page: no playable address in aweme detail: {page}")));
    }
    let desc = s(a, &["desc"]).unwrap_or("");
    let nickname = s(a, &["author", "nickname"]);
    let sec_uid = s(a, &["author", "sec_uid"]);
    let cover = ["origin_cover", "cover"].iter().find_map(|k| v.get(*k).and_then(|c| c.get("url_list")).and_then(pick_url));
    let mut info = Map::new();
    info.insert("_type".into(), json!("video"));
    info.insert("id".into(), json!(id));
    info.insert("title".into(), json!(title_of(desc, &id)));
    info.insert("description".into(), json!(desc));
    info.insert("webpage_url".into(), json!(format!("https://www.douyin.com/video/{id}")));
    info.insert("original_url".into(), json!(page));
    info.insert("webpage_url_domain".into(), json!("douyin.com"));
    info.insert("extractor".into(), json!("Douyin"));
    info.insert("extractor_key".into(), json!("Douyin"));
    info.insert("ext".into(), json!("mp4"));
    info.insert("epoch".into(), json!(crate::util::now_ms() / 1000));
    let opt = [
        ("timestamp", n(a, &["create_time"]).map(|x| json!(x))),
        ("duration", n(&v, &["duration"]).filter(|d| *d > 0).map(|d| json!(d as f64 / 1000.0))),
        ("uploader", nickname.map(|x| json!(x))),
        ("channel", nickname.map(|x| json!(x))),
        ("uploader_id", s(a, &["author", "unique_id"]).or_else(|| s(a, &["author", "uid"])).map(|x| json!(x))),
        ("channel_id", sec_uid.map(|x| json!(x))),
        ("uploader_url", sec_uid.map(|x| json!(format!("https://www.douyin.com/user/{x}")))),
        ("thumbnail", cover.map(|x| json!(x))),
        ("width", n(&v, &["play_addr", "width"]).filter(|x| *x > 0).map(|x| json!(x))),
        ("height", n(&v, &["play_addr", "height"]).filter(|x| *x > 0).map(|x| json!(x))),
        ("like_count", n(a, &["statistics", "digg_count"]).map(|x| json!(x))),
        ("comment_count", n(a, &["statistics", "comment_count"]).map(|x| json!(x))),
        ("repost_count", n(a, &["statistics", "share_count"]).map(|x| json!(x))),
    ];
    for (k, x) in opt {
        if let Some(x) = x {
            info.insert(k.into(), x);
        }
    }
    info.insert("formats".into(), Value::Array(formats));
    Ok(Value::Object(info))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        assert_eq!(video_id("https://www.douyin.com/video/7693510493986868901?previous_page=web_code_link").as_deref(), Some("7693510493986868901"));
        assert_eq!(video_id("https://www.iesdouyin.com/share/video/7704278089505695333/?region=CN").as_deref(), Some("7704278089505695333"));
        assert_eq!(video_id("https://www.douyin.com/jingxuan?modal_id=7693510493986868901").as_deref(), Some("7693510493986868901"));
        assert_eq!(video_id("https://www.douyin.com/user/MS4wLjABAAAA?modal_id=7693510493986868901").as_deref(), Some("7693510493986868901"));
        // Image posts, live streams, short links and other sites: not counted
        for u in ["https://www.douyin.com/note/7657170973843024753", "https://live.douyin.com/747833069881", "https://v.douyin.com/AbCd1234/", "https://www.tiktok.com/@a/video/7693510493986868901", "https://www.douyin.com/video/abc"] {
            assert_eq!(video_id(u), None, "{u}");
        }
        assert!(is_short("https://v.douyin.com/AbCd1234/") && !is_short("https://www.douyin.com/video/1"));
    }

    #[test]
    fn titles() {
        assert_eq!(title_of("Flying-car BGM with push-ups, youth and strength colliding. #basketball #calisthenics @Dongfeng #M8", "1"), "Flying-car BGM with push-ups, youth and strength colliding.");
        assert_eq!(title_of("#onlyhashtags #nobody", "1"), "#onlyhashtags #nobody");
        // A # or @ right after an English letter or digit isn't a hashtag
        assert_eq!(title_of("Learning C# in three days, email a@b.com #coding", "1"), "Learning C# in three days, email a@b.com");
        assert_eq!(title_of("", "7693510493986868901"), "7693510493986868901");
        let long = "a".repeat(100);
        assert_eq!(title_of(&long, "1").chars().count(), TITLE_CHARS);
    }

    #[test]
    fn usable_bodies() {
        assert!(usable(r#"{"aweme_detail":{"aweme_id":"1"},"status_code":0}"#));
        assert!(usable(r#"{"aweme_detail":null,"filter_detail":{"detail_msg":"This video is no longer available"},"status_code":0}"#));
        assert!(!usable("Blocked by ArgusSecurityPlugin Sign Invalid"));
        assert!(!usable(""));
        assert!(!usable(r#"{"status_code":8,"status_msg":"x"}"#));
    }

 /// 2026-11-28 (7693510493986868901, 1080p), , 
    fn sample() -> Value {
        let addr = |key: &str, w: i64, h: i64, size: i64| json!({"url_key": key, "width": w, "height": h, "data_size": size, "url_list": [format!("https://v5-hl-mly-ov.zjcdn.com/{key}/"), format!("https://v3-dy-o.zjcdn.com/{key}/"), format!("https://www.douyin.com/aweme/v1/play/?video_id={key}")]});
        let br = |gear: &str, h265: i64, key: &str, w: i64, h: i64, size: i64, rate: i64, fps: i64| json!({"gear_name": gear, "is_h265": h265, "is_bytevc1": h265, "format": "mp4", "FPS": fps, "bit_rate": rate, "play_addr": addr(key, w, h, size)});
        json!({"status_code": 0, "aweme_detail": {
            "aweme_id": "7693510493986868901", "aweme_type": 0, "images": null, "create_time": 1791285000,
            "desc": "Flying-car BGM with push-ups, youth and strength colliding. #basketball #calisthenics @Dongfeng",
            "author": {"nickname": "Some author", "uid": "100000000000001", "unique_id": "author_1", "sec_uid": "MS4wLjABAAAAexample"},
            "statistics": {"digg_count": 218016, "comment_count": 8766, "share_count": 70630},
            "video": {
                "duration": 12967, "width": 3840, "height": 2160, "has_watermark": true, "is_h265": 0,
                "cover": {"url_list": ["https://p3-pc-sign.douyinpic.com/cover.jpeg"]},
                "origin_cover": {"url_list": ["https://p3-pc-sign.douyinpic.com/origin.jpeg"]},
                "play_addr": addr("v28_h264_1080p_5801956", 1920, 1080, 9404247),
                "download_addr": addr("v28_watermark", 720, 720, 3971753),
                "bit_rate": [
                    br("normal_1080_0", 0, "v28_h264_1080p_5801956", 1920, 1080, 9404247, 5801956, 60),
                    br("normal_720_0", 0, "v28_h264_720p_3109908", 1280, 720, 5040773, 3109908, 60),
                    br("adapt_lowest_4_1", 1, "v28_bytevc1_4k_2396617", 3840, 2160, 3884618, 2396617, 60),
                    br("normal_540_0", 0, "v28_h264_540p_1271032", 1024, 576, 2065427, 1271032, 30),
                    br("vvc_1080", 1, "v28_bytevc2_1080p_1", 1920, 1080, 1, 1, 30),
                    br("dup_1080", 0, "v28_h264_1080p_5801956", 1920, 1080, 9404247, 5801956, 60)
                ]
            }
        }})
    }

    #[test]
    fn info_json() {
        let v = to_info(&sample(), "https://www.douyin.com/video/7693510493986868901").unwrap();
        assert_eq!(v["id"], "7693510493986868901");
        assert_eq!(v["title"], "Flying-car BGM with push-ups, youth and strength colliding.");
        assert!(v["description"].as_str().unwrap().contains("#basketball"));
        assert_eq!(v["duration"], 12.967);
        assert_eq!(v["uploader"], "Some author");
        assert_eq!(v["thumbnail"], "https://p3-pc-sign.douyinpic.com/origin.jpeg");
        assert_eq!((v["width"].as_i64(), v["height"].as_i64()), (Some(1920), Some(1080)));
        let f = v["formats"].as_array().unwrap();
        let ids: Vec<&str> = f.iter().map(|x| x["format_id"].as_str().unwrap()).collect();
        // No bytevc2, no duplicates, no watermarked download_addr, no 4K h265 with a lower bitrate than 1080p h264
        assert_eq!(ids, ["normal_1080_0", "normal_720_0", "normal_540_0"]);
        assert!(f.iter().all(|x| x["vcodec"] == "h264"));
        assert_eq!(f[0]["acodec"], "aac");
        assert_eq!(f[0]["url"], "https://v5-hl-mly-ov.zjcdn.com/v28_h264_1080p_5801956/");
        assert_eq!(f[0]["filesize"], 9404247);
        assert_eq!(f[0]["tbr"], 5801.956);
        assert_eq!(f[0]["http_headers"]["Referer"], "https://www.douyin.com/");
        // NexusVL's own format table and quality menu are computed from yt-dlp's result
        let info = info_from_json(&v);
        assert_eq!(info.title.as_deref(), Some("Flying-car BGM with push-ups, youth and strength colliding."));
        let p = crate::probe::from_ytdlp(&v);
        assert_eq!(p.qualities.iter().map(|q| q.label.as_str()).collect::<Vec<_>>(), ["1080p", "720p", "576p"]);
        assert_eq!(p.site.as_deref(), Some("Douyin"));
    }

    #[test]
    fn strong_h265_stays() {
        let f = |id: &str, codec: &str, tbr: f64| json!({"format_id": id, "vcodec": codec, "tbr": tbr});
        let ids = |v: Vec<Value>| v.iter().map(|x| x["format_id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        // h265 4K with a higher bitrate than h264 is kept, lower ones aren't
        assert_eq!(ids(drop_weak_h265(vec![f("4k", "h265", 9000.0), f("1080", "h264", 5800.0), f("1440", "h265", 1400.0)])), ["4k", "1080"]);
        // No h264: keep all h265
        assert_eq!(ids(drop_weak_h265(vec![f("4k", "h265", 2400.0), f("1080", "h265", 600.0)])), ["4k", "1080"]);
    }

    #[test]
    fn info_failures() {
        let gone = json!({"status_code": 0, "aweme_detail": null, "filter_detail": {"detail_msg": "This video is no longer available"}});
        let f = to_info(&gone, "https://www.douyin.com/video/1234567").unwrap_err();
        assert_eq!(f.code, ErrorCode::Unavailable);
        assert!(f.raw.contains("This video is no longer available"));
        let mut img = sample();
        img["aweme_detail"]["images"] = json!([{"url_list": ["https://p3/1.jpeg"]}]);
        assert_eq!(to_info(&img, "https://www.douyin.com/video/7693510493986868901").unwrap_err().reason.as_deref(), Some("image_post"));
        let mut none = sample();
        none["aweme_detail"]["video"] = json!({});
        assert_eq!(to_info(&none, "https://www.douyin.com/video/7693510493986868901").unwrap_err().code, ErrorCode::NoMedia);
    }
}
