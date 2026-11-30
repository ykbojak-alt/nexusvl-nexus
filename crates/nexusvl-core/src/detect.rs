//! Link detection: decides whether a URL goes through yt-dlp, aria2 or M3U8 segment downloading.
//! The rules match the front end's `detect()` in `apps/desktop/src/lib/detect.ts` (see docs/DESIGN.md “Download engine”): the front end uses it for instant hints,
//! the back end for the actual routing; a page yt-dlp can't read falls back to aria2 as a direct link.

use crate::model::Engine;
use serde::Serialize;
use url::Url;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Detected {
    /// Human-readable kind label (“YouTube video”, “MP4 file”). Nothing in the back end displays it (the UI uses its own wording from lib/detect.ts),
    /// so it doesn't go through tr! or into the dictionaries; if it ever needs displaying, switch it to tr! first
    pub label: String,
    pub plat: Option<&'static str>,
    pub eng: Engine,
    pub host: String,
    pub kind: Kind,
    /// File extension (for direct links)
    pub ext: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Page,
    Hls,
    File,
}

const PLAT: &[(&str, &str, Option<&str>)] = &[
    ("youtube.com", "YouTube", Some("youtube")),
    ("youtu.be", "YouTube", Some("youtube")),
    ("bilibili.com", crate::tr_key!("Bilibili"), Some("bilibili")),
    ("b23.tv", crate::tr_key!("Bilibili"), Some("bilibili")),
    ("douyin.com", crate::tr_key!("Douyin"), Some("tiktok")),
    ("tiktok.com", "TikTok", Some("tiktok")),
    ("x.com", "X", Some("x")),
    ("twitter.com", "X", Some("x")),
    ("instagram.com", "Instagram", Some("instagram")),
    ("vk.com", "VK", Some("vk")),
    ("vk.ru", "VK", Some("vk")),
    ("vkvideo.ru", "VK", Some("vk")),
    ("vimeo.com", "Vimeo", None),
];

const VIDEO: &[&str] = &["mp4", "mov", "webm", "mkv", "m4v", "flv", "ts", "ogv"];
const AUDIO: &[&str] = &["mp3", "m4a", "flac", "wav", "aac", "ogg", "opus", "oga"];
const IMAGE: &[&str] = &["png", "jpg", "jpeg", "webp", "avif", "gif"];

// ------------------------------------------------------------------ Normalize links before handing them to the download engine

/// Kinds of links that can be normalized without going online (`Core::add`, info reads and sample videos all pass through here first):
/// - redirect wrappers: YouTube `/redirect?q=`, Google `/url?q=` (or `url=`), `l.facebook.com/l.php?u=`, `l.instagram.com/?u=`,
///   `out.reddit.com/?url=`, Steam `linkfilter/?url=`, Tumblr `t.umblr.com/redirect?z=`. These aren't HTTP redirects,
///   so yt-dlp doesn't understand them (YouTube's is taken for a channel address and reports “video deleted”)
/// - Bilibili addresses with a language prefix: `bilibili.com/zh-Hans/video/BV…` → `bilibili.com/video/BV…` (opening from abroad redirects here, which yt-dlp doesn't understand,
///   and reading yields only the title with no qualities). Same rule as `canonicalPage` in the extension's `extension/lib/sniff.js`
/// - Dropbox file share pages: `?dl=0` → `?dl=1` (the official direct-download parameter), otherwise the web page itself is downloaded
/// - Wikimedia Commons file pages `wiki/File:x.webm` → `wiki/Special:FilePath/x.webm` (giving the file directly), otherwise the web page itself is downloaded
pub fn canonical(input: &str) -> String {
    let mut cur = input.trim().to_string();
    // A wrapper may nest another one
    for _ in 0..3 {
        match unwrap_once(&cur) {
            Some(n) if n != cur => cur = n,
            _ => break,
        }
    }
    let Ok(mut u) = Url::parse(&cur) else { return cur };
    let host = u.host_str().unwrap_or("").to_ascii_lowercase();
    let on = |d: &str| host == d || host.ends_with(&format!(".{d}"));
    if on("bilibili.com") {
        static RE: once_cell::sync::Lazy<regex::Regex> = once_cell::sync::Lazy::new(|| regex::Regex::new(r"^/[a-z]{2}(?:-[A-Za-z]{2,4})?(/(?:video|bangumi)/)").unwrap());
        let p = RE.replace(u.path(), "$1").to_string();
        if p != u.path() {
            u.set_path(&p);
            return u.to_string();
        }
    } else if on("dropbox.com") && (u.path().starts_with("/s/") || u.path().starts_with("/scl/fi/")) {
        let pairs: Vec<(String, String)> = u.query_pairs().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        if pairs.iter().all(|(k, v)| k != "dl" || v != "1") {
            let mut q = u.query_pairs_mut();
            q.clear();
            let mut seen = false;
            for (k, v) in &pairs {
                if k == "dl" {
                    seen = true;
                    q.append_pair("dl", "1");
                } else {
                    q.append_pair(k, v);
                }
            }
            if !seen {
                q.append_pair("dl", "1");
            }
            drop(q);
            return u.to_string();
        }
    } else if on("rednote.com") && (u.path().starts_with("/explore/") || u.path().starts_with("/discovery/item/")) {
        // Note addresses on rednote.com: yt-dlp's RedNote extractor only knows www.xiaohongshu.com, so switch back (keeping parameters like xsec_token)
        if u.set_host(Some("www.xiaohongshu.com")).is_ok() {
            return u.to_string();
        }
    } else if host == "commons.wikimedia.org" || host == "commons.m.wikimedia.org" {
        if let Some(name) = u.path().strip_prefix("/wiki/File:") {
            let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
            if VIDEO.contains(&ext.as_str()) || AUDIO.contains(&ext.as_str()) || IMAGE.contains(&ext.as_str()) {
                return format!("https://commons.wikimedia.org/wiki/Special:FilePath/{name}");
            }
        }
    }
    cur
}

/// Unwrap one redirect wrapper; None when it isn't one.
fn unwrap_once(s: &str) -> Option<String> {
    let u = Url::parse(s).ok()?;
    let host = u.host_str()?.to_ascii_lowercase();
    let bare = host.trim_start_matches("www.").trim_start_matches("m.");
    let path = u.path();
    let param = |names: &[&str]| -> Option<String> {
        let v = u.query_pairs().find(|(k, _)| names.contains(&k.as_ref())).map(|(_, v)| v.to_string())?;
        let t = Url::parse(v.trim()).ok().filter(|t| matches!(t.scheme(), "http" | "https"))?;
        Some(t.to_string())
    };
    let google = bare == "google.com" || bare.starts_with("google.");
    if (bare == "youtube.com" && path == "/redirect") || (google && path == "/url") {
        return param(&["q", "url"]);
    }
    if matches!(host.as_str(), "l.facebook.com" | "lm.facebook.com" | "l.messenger.com") && path == "/l.php" {
        return param(&["u"]);
    }
    if host == "l.instagram.com" {
        return param(&["u"]);
    }
    if host == "out.reddit.com" {
        return param(&["url"]);
    }
    if bare == "steamcommunity.com" && path.starts_with("/linkfilter") {
        return param(&["url", "u"]);
    }
    if host == "t.umblr.com" && path == "/redirect" {
        return param(&["z"]);
    }
    None
}

/// LinkedIn's lnkd.in short links open a “You're leaving LinkedIn” interstitial, with the target on a button in the page
/// (`<a... data-tracking-control-name="external_url_click"... href="...">`). 
pub fn lnkd_target(html: &str) -> Option<String> {
    let i = html.find("external_url_click")?;
    let start = html[..i].rfind("<a")?;
    let end = i + html[i..].find('>')?;
    let tag = &html[start..end];
    let h = tag.find("href=\"")? + 6;
    let href = &tag[h..h + tag[h..].find('"')?];
    let href = href.replace("&amp;", "&").replace("&#x3d;", "=").replace("&#61;", "=").replace("&quot;", "\"");
    Url::parse(&href).ok().filter(|t| matches!(t.scheme(), "http" | "https")).map(|t| t.to_string())
}

/// The address a RedNote share short link (xhslink.com) redirects to → the note link. From outside mainland China it redirects to rednote.com, which yt-dlp doesn't understand, so switch back to xiaohongshu.com;
/// sometimes it first goes to the sign-in page, with the note address in `redirectPath`. Only note pages count; the home page (expired share link) and 404 pages return None, left to yt-dlp to report
pub fn xhs_target(landed: &str) -> Option<String> {
    let u = Url::parse(landed).ok()?;
    let host = u.host_str()?.to_ascii_lowercase();
    let ours = |h: &str| ["rednote.com", "xiaohongshu.com"].iter().any(|d| h == *d || h.ends_with(&format!(".{d}")));
    if !ours(&host) {
        return None;
    }
    let note = if u.path().starts_with("/login") {
        let p = u.query_pairs().find(|(k, _)| k == "redirectPath").map(|(_, v)| v.to_string())?;
        // redirectPath may be a full address or just a path
        Url::parse(&p).or_else(|_| u.join(&p)).ok()?
    } else {
        u
    };
    if !note.host_str().is_some_and(ours) || !(note.path().starts_with("/explore/") || note.path().starts_with("/discovery/item/")) {
        return None;
    }
    // exSource=null spliced in by the sign-in page is useless; drop it
    let mut note = note;
    let keep: Vec<(String, String)> = note.query_pairs().filter(|(k, _)| k != "exSource").map(|(k, v)| (k.to_string(), v.to_string())).collect();
    if keep.is_empty() {
        note.set_query(None);
    } else {
        note.query_pairs_mut().clear().extend_pairs(keep);
    }
    let _ = note.set_scheme("https");
    let _ = note.set_host(Some("www.xiaohongshu.com"));
    Some(note.to_string())
}

/// Wrappers that need the network to unwrap (lnkd.in, RedNote share short links xhslink.com): returns the target link once unwrapped (then through `canonical` again).
pub async fn unwrap_remote(http: &reqwest::Client, url: &str) -> Option<String> {
    let host = Url::parse(url.trim()).ok()?.host_str()?.to_ascii_lowercase();
    if host == "xhslink.com" || host.ends_with(".xhslink.com") {
        // Following the redirect without cookies reveals which note it is; yt-dlp following it itself lands on rednote.com and can't download via the generic extractor
        let r = http.get(url).timeout(std::time::Duration::from_secs(15)).send().await.ok()?;
        return xhs_target(r.url().as_str());
    }
    if host != "lnkd.in" {
        return None;
    }
    let r = http.get(url).timeout(std::time::Duration::from_secs(15)).send().await.ok()?;
    // Sometimes lnkd.in redirects straight over HTTP to the target
    let fin = r.url().clone();
    if fin.host_str().is_some_and(|h| h != "lnkd.in" && !h.ends_with("linkedin.com")) {
        return Some(canonical(fin.as_str()));
    }
    let html = r.text().await.ok()?;
    lnkd_target(&html).map(|t| canonical(&t))
}

pub fn media_kind_of_ext(ext: &str) -> &'static str {
    let e = ext.to_ascii_lowercase();
    if VIDEO.contains(&e.as_str()) {
        "video"
    } else if AUDIO.contains(&e.as_str()) {
        "audio"
    } else if IMAGE.contains(&e.as_str()) {
        "image"
    } else if matches!(e.as_str(), "srt" | "vtt" | "ass") {
        "subtitle"
    } else {
        "other"
    }
}

/// Is this link from a site known to go through yt-dlp (YouTube, Bilibili…, in the `PLAT` table), and if so its name (the stored source form, translated with `i18n::dynamic` when shown).
/// The mobile app says “open this site on your computer” from it (crates/nexusvl-mobile)
pub fn known_site(input: &str) -> Option<&'static str> {
    let url = Url::parse(input.trim()).ok()?;
    let host = url.host_str()?.trim_start_matches("www.").to_ascii_lowercase();
    PLAT.iter().find(|(k, _, _)| host == *k || host.ends_with(&format!(".{k}"))).map(|(_, name, _)| *name)
}

pub fn detect(input: &str) -> Option<Detected> {
    let url = Url::parse(input.trim()).ok()?;
    if !matches!(url.scheme(), "http" | "https" | "ftp") {
        return None;
    }
    let host = url.host_str()?.trim_start_matches("www.").to_string();
    let path = url.path().to_ascii_lowercase();
    if let Some((_, name, plat)) = PLAT.iter().find(|(k, _, _)| host == *k || host.ends_with(&format!(".{k}"))) {
        return Some(Detected { label: format!("{name} video"), plat: *plat, eng: Engine::YtDlp, host, kind: Kind::Page, ext: None });
    }
    if path.ends_with(".m3u8") {
        return Some(Detected { label: "Streaming video".into(), plat: None, eng: Engine::Hls, host, kind: Kind::Hls, ext: Some("m3u8".into()) });
    }
    let ext = path.rsplit_once('.').map(|(_, e)| e.to_string()).filter(|e| !e.contains('/'));
    if let Some(e) = ext.as_deref() {
        if VIDEO.contains(&e) || AUDIO.contains(&e) || IMAGE.contains(&e) {
            return Some(Detected { label: format!("{} file", e.to_uppercase()), plat: None, eng: Engine::Aria2, host, kind: Kind::File, ext: Some(e.to_string()) });
        }
    }
    Some(Detected { label: "Web page".into(), plat: None, eng: Engine::YtDlp, host, kind: Kind::Page, ext: None })
}

/// Decide from the Content-Type (URLs sniffed by the extension often have no extension).
pub fn from_content_type(ct: &str) -> Option<Kind> {
    let ct = ct.to_ascii_lowercase();
    if ct.contains("mpegurl") {
        Some(Kind::Hls)
    } else if ct.starts_with("video/") || ct.starts_with("audio/") || ct.starts_with("image/") {
        Some(Kind::File)
    } else {
        None
    }
}

/// "download.blender.org/demo/movies/ToS", for display in the queue row.
pub fn short_src(u: &str) -> String {
    match Url::parse(u) {
        Ok(url) => {
            let host = url.host_str().unwrap_or("").trim_start_matches("www.");
            let mut s = format!("{host}{}", url.path());
            if let Some(q) = url.query() {
                if host.contains("youtube") {
                    s.push('?');
                    s.push_str(q);
                }
            }
            s.chars().take(64).collect()
        }
        Err(_) => u.chars().take(64).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn known_sites() {
        assert_eq!(known_site("https://www.youtube.com/watch?v=x"), Some("YouTube"));
        assert_eq!(known_site("https://m.bilibili.com/video/BV1"), Some("Bilibili"));
        assert_eq!(known_site("https://example.com/a.mp4"), None);
        assert_eq!(known_site("not a link"), None);
    }

    #[test]
    fn routes() {
        assert_eq!(detect("https://www.youtube.com/watch?v=aqz-KE-bpKQ").unwrap().eng, Engine::YtDlp);
        assert_eq!(detect("https://www.youtube.com/watch?v=x").unwrap().plat, Some("youtube"));
        assert_eq!(detect("https://m.bilibili.com/video/BV1").unwrap().plat, Some("bilibili"));
        // VK goes through yt-dlp like the other known sites (no in-page site module)
        assert_eq!(detect("https://vk.com/video-123_456").unwrap().plat, Some("vk"));
        assert_eq!(detect("https://vkvideo.ru/video-123_456").unwrap().eng, Engine::YtDlp);
        assert_eq!(known_site("https://m.vk.com/video-1_2"), Some("VK"));
        assert_eq!(detect("https://test-streams.mux.dev/x36xhzz/x36xhzz.m3u8").unwrap().kind, Kind::Hls);
        let f = detect("https://download.blender.org/durian/trailer/sintel_trailer-1080p.mp4").unwrap();
        assert_eq!((f.eng, f.kind, f.ext.as_deref()), (Engine::Aria2, Kind::File, Some("mp4")));
        assert_eq!(detect("https://example.com/some/page").unwrap().kind, Kind::Page);
        assert!(detect("javascript:alert(1)").is_none());
        assert!(detect("vimeo.com/1").is_none());
    }
    /// Phase 3 FIXES items 9 and 11, plus the Bilibili language prefix the extension found (all links are real links from the first test round)
    #[test]
    fn canonical_links() {
        // youtube-89ba86: an external link in a YouTube description
        assert_eq!(canonical("https://www.youtube.com/redirect?q=https%3A%2F%2Fwww.bilibili.com%2Fvideo%2FBV1jT421a72z"), "https://www.bilibili.com/video/BV1jT421a72z");
        assert_eq!(canonical("https://www.youtube.com/redirect?event=video_description&redir_token=x&q=https%3A%2F%2Fexample.com%2Fv.mp4&v=abc"), "https://example.com/v.mp4");
        assert_eq!(canonical("https://www.google.com/url?sa=t&url=https%3A%2F%2Fyoutu.be%2FmC73amqYFpQ&ved=1"), "https://youtu.be/mC73amqYFpQ");
        assert_eq!(canonical("https://www.google.co.jp/url?q=https://vimeo.com/1084537"), "https://vimeo.com/1084537");
        assert_eq!(canonical("https://l.facebook.com/l.php?u=https%3A%2F%2Fwww.youtube.com%2Fwatch%3Fv%3DmC73amqYFpQ&h=AT0"), "https://www.youtube.com/watch?v=mC73amqYFpQ");
        assert_eq!(canonical("https://l.instagram.com/?u=https%3A%2F%2Fyoutu.be%2FmC73amqYFpQ&e=AT1"), "https://youtu.be/mC73amqYFpQ");
        assert_eq!(canonical("https://out.reddit.com/t3_abc?url=https%3A%2F%2Fv.redd.it%2Fxyz&token=1"), "https://v.redd.it/xyz");
        assert_eq!(canonical("https://steamcommunity.com/linkfilter/?url=https://www.youtube.com/watch?v=mC73amqYFpQ"), "https://www.youtube.com/watch?v=mC73amqYFpQ");
        // No sensible target inside the wrapper: leave as is
        assert_eq!(canonical("https://www.youtube.com/redirect?q=javascript:alert(1)"), "https://www.youtube.com/redirect?q=javascript:alert(1)");
        assert_eq!(canonical("https://www.youtube.com/watch?v=mC73amqYFpQ"), "https://www.youtube.com/watch?v=mC73amqYFpQ");
        // Bilibili with a language prefix (the rule on lines 16–17 of the extension's sniff.js)
        assert_eq!(canonical("https://www.bilibili.com/zh-Hans/video/BV1LpD3YsETa/"), "https://www.bilibili.com/video/BV1LpD3YsETa/");
        assert_eq!(canonical("https://www.bilibili.com/en/video/BV1LpD3YsETa/?p=2"), "https://www.bilibili.com/video/BV1LpD3YsETa/?p=2");
        assert_eq!(canonical("https://www.bilibili.com/zh-Hant/bangumi/play/ep123"), "https://www.bilibili.com/bangumi/play/ep123");
        assert_eq!(canonical("https://www.bilibili.com/video/BV1LpD3YsETa/"), "https://www.bilibili.com/video/BV1LpD3YsETa/");
        assert_eq!(detect(&canonical("https://www.bilibili.com/zh-Hans/video/BV1LpD3YsETa/")).unwrap().plat, Some("bilibili"));
        // dropbox-8b4b13, dropbox-e2db04: share page → direct download
        assert_eq!(
            canonical("https://www.dropbox.com/scl/fi/r2kd2skcy5ylbbta5y1pz/DJI_0003.MP4?dl=0&rlkey=wcdgqangn7t3lnmmv6li9mu9h"),
            "https://www.dropbox.com/scl/fi/r2kd2skcy5ylbbta5y1pz/DJI_0003.MP4?dl=1&rlkey=wcdgqangn7t3lnmmv6li9mu9h"
        );
        assert_eq!(canonical("https://www.dropbox.com/s/nelirfsxnmcfbfh/a.mp4"), "https://www.dropbox.com/s/nelirfsxnmcfbfh/a.mp4?dl=1");
        // Folder shares are left alone (dl=1 would download a zip)
        assert_eq!(canonical("https://www.dropbox.com/scl/fo/abc/def?dl=0"), "https://www.dropbox.com/scl/fo/abc/def?dl=0");
        // wikimedia-07cb1f, wikimedia-e4ba2c: file page → the file itself
        assert_eq!(canonical("https://commons.wikimedia.org/wiki/File:Shila_Waterfall_in_Zanaskar.webm"), "https://commons.wikimedia.org/wiki/Special:FilePath/Shila_Waterfall_in_Zanaskar.webm");
        let c = canonical("https://commons.wikimedia.org/wiki/File:Pointe_Saint_Mathieu_-_Phare.jpg");
        assert_eq!(c, "https://commons.wikimedia.org/wiki/Special:FilePath/Pointe_Saint_Mathieu_-_Phare.jpg");
        assert_eq!(detect(&c).unwrap().kind, Kind::File);
        assert_eq!(canonical("https://commons.wikimedia.org/wiki/Main_Page"), "https://commons.wikimedia.org/wiki/Main_Page");
        // Note links in the address bar after RedNote redirects to rednote.com: yt-dlp only knows xiaohongshu.com
        assert_eq!(
            canonical("https://www.rednote.com/explore/6b0336bd000000001b01ff7f?xsec_token=AB1&xsec_source=pc_feed"),
            "https://www.xiaohongshu.com/explore/6b0336bd000000001b01ff7f?xsec_token=AB1&xsec_source=pc_feed"
        );
        assert_eq!(canonical("https://rednote.com/discovery/item/6b0336bd000000001b01ff7f"), "https://www.xiaohongshu.com/discovery/item/6b0336bd000000001b01ff7f");
        // Sign-in and home pages are left alone
        assert_eq!(canonical("https://www.rednote.com/login?redirectPath=%2Fexplore"), "https://www.rednote.com/login?redirectPath=%2Fexplore");
    }

    /// The address an xhslink short link redirects to (measured 2026-11-26) → the xiaohongshu.com note link yt-dlp understands
    #[test]
    fn xhs_short_link_targets() {
        assert_eq!(
            xhs_target("https://www.rednote.com/discovery/item/6ae4810f000000002501c4bb?xsec_source=app_share&type=video&xsec_token=CB8=").as_deref(),
            Some("https://www.xiaohongshu.com/discovery/item/6ae4810f000000002501c4bb?xsec_source=app_share&type=video&xsec_token=CB8%3D")
        );
        // xiaohongshu-a50820: first goes to the sign-in page, the note is in redirectPath
        assert_eq!(
            xhs_target("https://www.rednote.com/login?redirectPath=http%3A%2F%2Fwww.rednote.com%2Fdiscovery%2Fitem%2F6ae4810f000000002501c4bb%3Fxsec_token%3DAB%26exSource%3Dnull").as_deref(),
            Some("https://www.xiaohongshu.com/discovery/item/6ae4810f000000002501c4bb?xsec_token=AB")
        );
        assert_eq!(xhs_target("https://www.xiaohongshu.com/explore/6655").as_deref(), Some("https://www.xiaohongshu.com/explore/6655"));
        // xiaohongshu-a3612b: after signing in it only returns to the home page (expired share link), and 404 pages: don't switch, let yt-dlp report
        assert_eq!(xhs_target("https://www.rednote.com/login?redirectPath=http%3A%2F%2Fwww.rednote.com%2Fexplore%3FexSource%3Dnull"), None);
        assert_eq!(xhs_target("https://www.rednote.com/404?source=/404/sec_x&error_code=300031"), None);
        assert_eq!(xhs_target("https://evil.example/discovery/item/1"), None);
    }

    /// linkedin-1ba5e6: the lnkd.in interstitial page (the original text captured 2026-11-24)
    #[test]
    fn lnkd_page() {
        let html = "<h1 class=\"t-24 t-bold t-black mb2\">This link will take you to a page that’s not on LinkedIn</h1>\n            <h2 class=\"t-16 t-black mb3\">Because this is an external link, we’re unable to verify it for safety.</h2>\n            <a class=\"artdeco-button artdeco-button--tertiary\" data-tracking-control-name=\"external_url_click\" data-tracking-will-navigate href=\"https://youtu.be/gXMqoHhh6TE?si=xg7xkT36YzzvifXl\">\n                https://youtu.be/gXMqoHhh6TE?si=xg7xkT36YzzvifXl\n            </a>";
        assert_eq!(lnkd_target(html).as_deref(), Some("https://youtu.be/gXMqoHhh6TE?si=xg7xkT36YzzvifXl"));
        let amp = "<a data-tracking-control-name=\"external_url_click\" href=\"https://www.youtube.com/watch?v=k8r3BKWbMoc&amp;t=3s\">x</a>";
        assert_eq!(lnkd_target(amp).as_deref(), Some("https://www.youtube.com/watch?v=k8r3BKWbMoc&t=3s"));
        assert_eq!(lnkd_target("<html>nothing</html>"), None);
    }

    #[test]
    fn short() {
        assert_eq!(short_src("https://www.youtube.com/watch?v=aqz"), "youtube.com/watch?v=aqz");
        assert_eq!(short_src("https://download.blender.org/demo/movies/ToS"), "download.blender.org/demo/movies/ToS");
    }
}
