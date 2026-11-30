//! Error codes: sort the reports from yt-dlp / aria2 / ffmpeg / HTTP / disk into 15 classes (the table in plan 2.4).
//!
//! Every failure (`Failure`) carries three things:
//! - `code`: a machine-readable error code — the UI, the extension, the AI assistant (MCP) and the CLI all use the same set
//! - `message`: one sentence for people
//! - `raw`: the original error (the last few lines of the English output), visible in the log and copyable
//!
//! The next-step button is decided by the error code (`ErrorCode::action`); the UI doesn't have to guess.
//! Classification rules match in order, most specific first; anything that doesn't match counts as `unknown` and gets the last line of the original text.

use crate::i18n::dynamic;
use crate::{tr, tr_key};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// Age-restricted, members-only, private, sign-in required
    NeedLogin,
    /// Bot detection, Cloudflare, Douyin needs fresh cookies
    NeedVerify,
    /// DRM protection
    Drm,
    /// Region-restricted
    Geo,
    /// Bad certificate, blocked by the network
    Blocked,
    /// Deleted, doesn't exist
    Unavailable,
    /// Site not recognized
    Unsupported,
    /// No media on the page
    NoMedia,
    /// The live stream hasn't started yet
    LiveUpcoming,
    /// Live right now
    Live,
    /// 429, too many requests
    RateLimited,
    /// Timeout, dropped connection, DNS
    Network,
    /// Disk full, no write permission
    Disk,
    /// A component is missing or broken
    Tool,
    /// Anything else
    Unknown,
}

pub const ALL_CODES: [ErrorCode; 15] = [
    ErrorCode::NeedLogin,
    ErrorCode::NeedVerify,
    ErrorCode::Drm,
    ErrorCode::Geo,
    ErrorCode::Blocked,
    ErrorCode::Unavailable,
    ErrorCode::Unsupported,
    ErrorCode::NoMedia,
    ErrorCode::LiveUpcoming,
    ErrorCode::Live,
    ErrorCode::RateLimited,
    ErrorCode::Network,
    ErrorCode::Disk,
    ErrorCode::Tool,
    ErrorCode::Unknown,
];

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::NeedLogin => "need_login",
            ErrorCode::NeedVerify => "need_verify",
            ErrorCode::Drm => "drm",
            ErrorCode::Geo => "geo",
            ErrorCode::Blocked => "blocked",
            ErrorCode::Unavailable => "unavailable",
            ErrorCode::Unsupported => "unsupported",
            ErrorCode::NoMedia => "no_media",
            ErrorCode::LiveUpcoming => "live_upcoming",
            ErrorCode::Live => "live",
            ErrorCode::RateLimited => "rate_limited",
            ErrorCode::Network => "network",
            ErrorCode::Disk => "disk",
            ErrorCode::Tool => "tool",
            ErrorCode::Unknown => "unknown",
        }
    }

    pub fn parse(s: &str) -> Option<ErrorCode> {
        ALL_CODES.iter().copied().find(|c| c.as_str() == s)
    }

    /// The next-step button in the UI (the "button" column of plan 2.4).
    pub fn action(self) -> &'static str {
        match self {
            ErrorCode::NeedLogin => "login",
            ErrorCode::NeedVerify => "verify",
            ErrorCode::Drm | ErrorCode::Unavailable | ErrorCode::NoMedia => "none",
            ErrorCode::Geo | ErrorCode::Blocked | ErrorCode::Network => "retry",
            ErrorCode::Unsupported => "use_extension",
            ErrorCode::LiveUpcoming => "wait_live",
            ErrorCode::Live => "record_live",
            ErrorCode::RateLimited => "auto_retry",
            ErrorCode::Disk => "change_dir",
            ErrorCode::Tool => "repair",
            ErrorCode::Unknown => "copy_error",
        }
    }

    /// The next step shown to the AI assistant (included in MCP results so the AI can tell the user what to do). English only: fixed instructions for the AI don't follow the UI language (docs/I18N.md)
    pub fn next_step(self) -> &'static str {
        match self {
            ErrorCode::NeedLogin => "Ask the user to sign in to this site in NexusVL (or sign in in their browser and download with the NexusVL browser extension), then try again.",
            ErrorCode::NeedVerify => "Ask the user to complete the verification in the page NexusVL opens (or open this video once in their browser), then try again.",
            ErrorCode::Drm => "This content is DRM-protected and can't be downloaded. Don't retry.",
            ErrorCode::Geo => "This content isn't available in the user's region. It may work after switching network or proxy.",
            ErrorCode::Blocked => "The user's network blocked the connection. Ask the user to check their proxy settings, then try again.",
            ErrorCode::Unavailable => "The video was removed or doesn't exist. Don't retry.",
            ErrorCode::Unsupported => "NexusVL's download engine can't read this page (the link type isn't supported yet, the site changed, or it's an image post). The user can open the page in their browser and download it with the NexusVL browser extension.",
            ErrorCode::NoMedia => "There's no video or audio on this page. Check that the link is correct.",
            ErrorCode::LiveUpcoming => "The live stream hasn't started yet. Download it after it starts.",
            ErrorCode::Live => "This is a live stream in progress. To record from now on, call download with record_live: true, and set max_minutes to limit the length (default 10, at most 180).",
            ErrorCode::RateLimited => "The site asked to slow down. Wait a few minutes before trying again, and don't retry repeatedly.",
            ErrorCode::Network => "The network is unstable. Try again later.",
            ErrorCode::Disk => "The save location is full or not writable. Try again with a different output_dir.",
            ErrorCode::Tool => "A NexusVL download component is broken. Ask the user to check NexusVL's settings or reinstall NexusVL.",
            ErrorCode::Unknown => "Unknown error. Show the user the original text in raw.",
        }
    }

    /// The next step printed for people in the CLI, following the UI language. `next_step` is for the AI and English-only; use this when the CLI prints it for a person
    pub fn cli_hint(self) -> String {
        match self {
            ErrorCode::NeedLogin => crate::tr!("Sign in to this site in NexusVL (or sign in with your browser and download with the extension), then try again"),
            ErrorCode::NeedVerify => crate::tr!("Complete the verification on the page NexusVL opens (or open this video once in your browser), then try again"),
            ErrorCode::Drm => crate::tr!("This content is DRM-protected and can't be downloaded"),
            ErrorCode::Geo => crate::tr!("This content isn't available in your region. You can try again on a different network or proxy"),
            ErrorCode::Blocked => crate::tr!("Your network blocked the connection. Check your proxy settings, then try again"),
            ErrorCode::Unavailable => crate::tr!("The video was deleted or doesn't exist"),
            ErrorCode::Unsupported => crate::tr!("The download engine can't read this page (the link type isn't supported yet, the site changed, or it's an image post). You can open the page in your browser and download it with the NexusVL extension"),
            ErrorCode::NoMedia => crate::tr!("There's no video or audio on this page. Check that the link is right"),
            ErrorCode::LiveUpcoming => crate::tr!("The live stream hasn't started yet. Download it after it starts"),
            ErrorCode::Live => crate::tr!("This is a live stream in progress. To record from now on, download it with --record-live"),
            ErrorCode::RateLimited => crate::tr!("The site asked to slow down. Wait a few minutes and try again"),
            ErrorCode::Network => crate::tr!("The network is unstable. Try again later"),
            ErrorCode::Disk => crate::tr!("The save location is full or not writable. Try a different save location"),
            ErrorCode::Tool => crate::tr!("A NexusVL download component has a problem. Check NexusVL's settings, or reinstall NexusVL"),
            ErrorCode::Unknown => crate::tr!("The cause wasn't recognized. You can send us the original error"),
        }
    }

    /// Waiting a bit or trying again with different parameters may succeed (one automatic retry when reading info).
    pub fn transient(self) -> bool {
        matches!(self, ErrorCode::Network | ErrorCode::Unknown)
    }

    /// Might be the download engine itself being broken (the auto-updater uses this to decide whether to roll back to the previous version).
    pub fn engine_fault(self) -> bool {
        matches!(self, ErrorCode::Tool | ErrorCode::Unknown)
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One failure: an error code + one sentence for people + the original text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Failure {
    pub code: ErrorCode,
    pub message: String,
    #[serde(default)]
    pub raw: String,
    /// Start time when the live stream hasn't started yet (millisecond timestamp)
    #[serde(default, rename = "startsAt", skip_serializing_if = "Option::is_none")]
    pub starts_at: Option<i64>,
    /// The site name used in the wording (`site_name`: "Mango TV", "Bilibili", "YouTube"): the "Sign in to Mango TV" button in the UI uses the same name.
    /// Sites that aren't recognized have none, and the UI falls back to the host name
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
    /// A finer subdivision under the same error code, so the UI and extension can switch wording and hints: `image_post` (image post), `radio` (a radio live stream).
    /// message follows the UI language, so you can no longer tell from whether message contains "image post"/"radio" (docs/I18N.md)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// The short wording without the trailing "you can download it on the web page with the browser extension" hint: shown inside the extension (the user is already there). Only wordings that carry such a hint have one
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief: Option<String>,
}

impl Failure {
    pub fn new(code: ErrorCode, message: impl Into<String>, raw: impl Into<String>) -> Failure {
        Failure { code, message: message.into(), raw: tail(&raw.into()), starts_at: None, site: None, reason: None, brief: None }
    }

    pub fn with_reason(mut self, reason: &str) -> Failure {
        self.reason = Some(reason.into());
        self
    }

    pub fn with_brief(mut self, brief: impl Into<String>) -> Failure {
        self.brief = Some(brief.into());
        self
    }

    /// The JSON for the CLI, extension and MCP: {code, message, raw, action, next, site?}
    pub fn to_json(&self) -> Value {
        let mut v = json!({"code": self.code, "message": self.message, "raw": self.raw, "action": self.code.action(), "next": self.code.next_step()});
        if let Some(t) = self.starts_at {
            v["startsAt"] = json!(t);
        }
        if let Some(s) = &self.site {
            v["site"] = json!(s);
        }
        if let Some(r) = &self.reason {
            v["reason"] = json!(r);
        }
        if let Some(b) = &self.brief {
            v["brief"] = json!(b);
        }
        v
    }
}

/// An error with a fixed code (not the `Failure` used for download failures): cases the extension and UI judge by code, e.g. `NOT_RECORDING` (this job isn't recording, so it can't stop and save).
/// The code doesn't change with the UI language; message is one sentence for people and follows the UI language. Forwarded through the local control API (api.rs) and the extension host, the code isn't lost
#[derive(Debug, Clone)]
pub struct Coded {
    pub code: String,
    pub message: String,
}

impl fmt::Display for Coded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Coded {}

pub fn coded(code: &str, message: impl Into<String>) -> anyhow::Error {
    anyhow::Error::new(Coded { code: code.into(), message: message.into() })
}

/// The Coded's code inside the error chain
pub fn code_in(e: &anyhow::Error) -> Option<&str> {
    e.chain().find_map(|c| c.downcast_ref::<Coded>()).map(|c| c.code.as_str())
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Failure {}

/// An AI tool error: keeps the original uppercase code (DOWNLOAD_FAILED…), plus the classification.
/// Displayed as "DOWNLOAD_FAILED: this video needs sign-in on YouTube to watch", and `agent::split_error` can still split it.
#[derive(Debug, Clone)]
pub struct Tagged {
    pub tag: String,
    pub failure: Failure,
}

impl fmt::Display for Tagged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.tag, self.failure.message)
    }
}

impl std::error::Error for Tagged {}

/// Find the classification result (Failure or Tagged) in the anyhow error chain.
pub fn failure_in(e: &anyhow::Error) -> Option<&Failure> {
    e.chain().find_map(|c| c.downcast_ref::<Failure>().or_else(|| c.downcast_ref::<Tagged>().map(|t| &t.failure)))
}

/// When the error code is decided by hand (Douyin reads it from the web page): the wording is the same as when `classify` recognizes this error code (per site), and `raw` is the original text
pub fn by_code(code: ErrorCode, url: &str, raw: impl Into<String>) -> Failure {
    let raw = raw.into();
    let (message, brief) = msg(code, url, &raw.to_lowercase());
    let mut f = Failure::new(code, message, raw);
    f.brief = brief;
    f.site = site_name(url).map(str::to_string);
    f
}

/// Any error → classification. If the error chain already has a Failure, use it; then look at io / reqwest errors; finally classify by text.
pub fn from_anyhow(e: &anyhow::Error, url: &str) -> Failure {
    if let Some(f) = failure_in(e) {
        return f.clone();
    }
    // An external tool isn't found (tools.rs): recognize it by type. Its wording follows the UI language, so we can no longer classify by the literal "yt-dlp not found".
    // The wording is the same as the old text-based classification: the download components are named, python (speech-to-text) just says the component has a problem
    if let Some(m) = e.chain().find_map(|c| c.downcast_ref::<crate::tools::Missing>()) {
        let message = if ["yt-dlp", "ffmpeg", "ffprobe", "aria2c", "deno"].contains(&m.name.as_str()) {
            tr!("Something's wrong with a download component (can't find {name})", name = m.name)
        } else {
            tr!("Something's wrong with a download component")
        };
        let mut f = Failure::new(ErrorCode::Tool, message, format!("{e:#}"));
        f.site = site_name(url).map(str::to_string);
        return f;
    }
    for c in e.chain() {
        if let Some(io) = c.downcast_ref::<std::io::Error>() {
            if let Some(f) = from_io(io) {
                return f;
            }
        }
        if let Some(r) = c.downcast_ref::<reqwest::Error>() {
            return from_reqwest(r, url);
        }
    }
    classify(&format!("{e:#}"), url)
}

// ------------------------------------------------------------------ site names

/// Link → the site name shown in the UI ("Sign in to YouTube"). None when it isn't recognized.
/// Returns the source name (stored into `fail.site`, translated by the UI when displayed); when spliced into the wording it goes through `i18n::dynamic` to get the name in the current language
pub fn site_name(url: &str) -> Option<&'static str> {
    let host = url::Url::parse(url.trim()).ok()?.host_str()?.trim_start_matches("www.").to_ascii_lowercase();
    const SITES: &[(&str, &str)] = &[
        ("youtube.com", "YouTube"),
        ("youtu.be", "YouTube"),
        // Same name as in the sign-in window (SITES in login.rs), as the Library source, and as the UI: "Bilibili"
        ("bilibili.com", tr_key!("Bilibili")),
        ("b23.tv", tr_key!("Bilibili")),
        ("x.com", "X"),
        ("twitter.com", "X"),
        ("instagram.com", "Instagram"),
        ("vk.com", "VK"),
        ("vk.ru", "VK"),
        ("vkvideo.ru", "VK"),
        ("tiktok.com", "TikTok"),
        ("douyin.com", tr_key!("Douyin")),
        ("iesdouyin.com", tr_key!("Douyin")),
        ("vimeo.com", "Vimeo"),
        ("facebook.com", "Facebook"),
        ("fb.watch", "Facebook"),
        ("twitch.tv", "Twitch"),
        ("weibo.com", tr_key!("Weibo")),
        ("weibo.cn", tr_key!("Weibo")),
        ("xiaohongshu.com", tr_key!("RedNote")),
        ("xhslink.com", tr_key!("RedNote")),
        ("kuaishou.com", tr_key!("Kuaishou")),
        ("reddit.com", "Reddit"),
        ("soundcloud.com", "SoundCloud"),
        ("dailymotion.com", "Dailymotion"),
        ("threads.net", "Threads"),
        ("threads.com", "Threads"),
        ("weixin.qq.com", tr_key!("WeChat")),
        ("v.qq.com", tr_key!("Tencent Video")),
        ("iqiyi.com", tr_key!("iQIYI")),
        ("youku.com", tr_key!("Youku")),
        ("nicovideo.jp", "niconico"),
        ("ixigua.com", tr_key!("Xigua Video")),
        ("zhihu.com", tr_key!("Zhihu")),
        ("acfun.cn", "AcFun"),
        ("rednote.com", tr_key!("RedNote")),
        ("mgtv.com", tr_key!("Mango TV")),
        ("music.163.com", tr_key!("NetEase Cloud Music")),
        ("ximalaya.com", tr_key!("Ximalaya")),
        ("patreon.com", "Patreon"),
        ("flickr.com", "Flickr"),
        ("pixiv.net", "pixiv"),
        ("9gag.com", "9GAG"),
        ("imgur.com", "Imgur"),
        ("lemon8-app.com", "Lemon8"),
    ];
    SITES.iter().find(|(d, _)| host == *d || host.ends_with(&format!(".{d}"))).map(|(_, n)| *n)
}

/// WeChat Channels: yt-dlp doesn't support it, and the video is encrypted anyway, so for now this only gives "isn't supported yet".
pub fn is_wechat_channels(url: &str) -> bool {
    let Ok(u) = url::Url::parse(url.trim()) else { return false };
    let host = u.host_str().unwrap_or("").to_ascii_lowercase();
    (host == "weixin.qq.com" && u.path().starts_with("/sph/")) || host == "channels.weixin.qq.com" || host.ends_with(".channels.weixin.qq.com")
}

pub fn wechat_channels(url: &str) -> Failure {
    Failure::new(ErrorCode::Unsupported, tr!("WeChat Channels isn't supported yet"), format!("Unsupported URL: {url}"))
}

/// Image posts (RedNote image notes, Douyin and TikTok photo sets, Instagram carousels, 9GAG, Flickr, pixiv…): NexusVL only downloads video and audio, and leaves images to the extension.
/// The error code is unsupported; the UI button is "Open in browser" (action use_extension).
/// This is the source text; for display use `i18n::dynamic(IMAGE_POST)` (`image_post` is already keyed); to check whether something is an image post, look at `reason == "image_post"`
pub const IMAGE_POST: &str = tr_key!("This is an image post. Download the images on the web page with the browser extension");

/// An image-post failure: the wording follows the UI language, the subdivision is `image_post`, and the extension shows the short "This is an image post" without the extension hint
pub fn image_post(raw: impl Into<String>) -> Failure {
    let d = image_post_detail();
    let mut f = Failure::new(d.code, d.message.unwrap_or_default(), raw);
    f.reason = d.reason.map(str::to_string);
    f.brief = d.brief;
    f
}

fn image_post_detail() -> Detail {
    Detail::says(ErrorCode::Unsupported, dynamic(IMAGE_POST)).reason("image_post").brief(tr!("This is an image post"))
}

/// A radio live stream (an audio stream that plays forever with no length): error code live, subdivision `radio`, and the UI hints "the radio won't stop by itself"
pub fn radio(raw: impl Into<String>) -> Failure {
    Failure::new(ErrorCode::Live, tr!("This is a live radio stream. It plays continuously"), raw).with_reason("radio")
}

/// "NexusVL doesn't know this site yet": the wording and the short wording without the extension hint
fn unknown_site() -> (String, String) {
    (tr!("NexusVL doesn't recognize this site yet. You can download it on the web page with the browser extension"), tr!("NexusVL doesn't recognize this site yet"))
}

/// Sites and paths that can be told to be image posts from the link (yt-dlp says Unsupported URL for them, or doesn't know the site at all).
pub fn is_image_post(url: &str) -> bool {
    let Ok(u) = url::Url::parse(url.trim()) else { return false };
    let host = u.host_str().unwrap_or("").trim_start_matches("www.").to_ascii_lowercase();
    let path = u.path().to_ascii_lowercase();
    let on = |d: &str| host == d || host.ends_with(&format!(".{d}"));
    (on("douyin.com") && path.starts_with("/note/"))
        || (on("tiktok.com") && path.contains("/photo/"))
        || (on("pixiv.net") && (path.starts_with("/artworks/") || path.contains("/artworks/")))
        || (on("flickr.com") && path.starts_with("/photos/"))
        || (on("imgur.com") && (path.starts_with("/gallery/") || path.starts_with("/a/")))
        || (on("500px.com") && path.starts_with("/photo/"))
        || (on("artstation.com") && path.starts_with("/artwork/"))
        || (on("deviantart.com") && path.contains("/art/"))
        || (on("dribbble.com") && path.starts_with("/shots/"))
        || (on("pexels.com") && path.starts_with("/photo/"))
        || on("lemon8-app.com")
}

/// "The download engine (yt-dlp) can't keep up with the site": yt-dlp has an extractor for the site, but after the site changed it can no longer read it (FIXES item 1 of the third phase).
/// NexusVL can't fix this itself; it explains the reason and hands it to the extension (unsupported, button "Open in browser"); it will fix itself once yt-dlp is updated.
/// Returns the wording (with the short wording without the extension hint); None when it isn't this class. `e` is the ERROR lines (lowercased), `all` is the full text (lowercased).
fn engine_lag(e: &str, all: &str, st: Option<u16>) -> Option<Detail> {
    let lag = |m: String, b: String| Some(Detail::says(ErrorCode::Unsupported, m).brief(b));
    let base = || lag(tr!("The download engine can't read this site right now (the site may have changed). You can download it on the web page with the browser extension"), tr!("The download engine can't read this site right now (the site may have changed)"));
    // An extractor yt-dlp itself marked as broken (Pluto TV, Telemundo, NDTV): the 404 / 403 that follow aren't trustworthy
    if all.contains("has been marked as broken") {
        return base();
    }
    // A dedicated extractor's API 404: "the video doesn't exist" and "the API changed" are the same sentence (Taiwan Yahoo)
    if e.contains("unable to download json metadata: http error 404") {
        return lag(
            tr!("The download engine can't read this site right now (the site may have changed, or the video may have been removed). You can download it on the web page with the browser extension"),
            tr!("The download engine can't read this site right now (the site may have changed, or the video may have been removed)"),
        );
    }
    // The extractor's request to the site API was rejected (400 and the like): an expired link, sign-in required, or a site change all look like this, so the status code alone can't tell them apart (Khan Academy, Medal, DR TV, Fox News)
    if let Some(s) = st.filter(|s| (400..500).contains(s) && !matches!(s, 401 | 403 | 404 | 410 | 418 | 429 | 451)) {
        if e.contains("unable to download") || e.contains("http error") {
            return lag(
                tr!("The site rejected the download engine's request (HTTP {status}): the link may have expired, it may need sign-in, or the site changed. You can download it on the web page with the browser extension", status = s),
                tr!("The site rejected the download engine's request (HTTP {status}): the link may have expired, it may need sign-in, or the site changed", status = s),
            );
        }
    }
    const LAG: &[&str] = &[
        "an extractor error has occurred",
        "unable to extract",
        "unable to find embedded",
        "can't find any video",
        "cannot parse data",
        "server reported error",
        "phantomjs not found",
        "response data has no m3u header",
        "list index out of range",
        "caused by keyerror(",
        "keyerror(",
        "'nonetype' object",
        "object has no attribute",
    ];
    if has(e, LAG) {
        return base();
    }
    // The extractor warns "unable to extract …" all the way and finally says there are no formats (Meipai)
    if e.contains("no video formats found") && all.lines().any(|l| l.contains("warning:") && l.contains("unable to extract")) {
        return base();
    }
    None
}

/// Whether this failure is "the download engine can't keep up with the site" (the auto-update health check still counts it as an engine fault; reading info still retries once automatically)
pub fn is_engine_lag(f: &Failure) -> bool {
    if f.code != ErrorCode::Unsupported {
        return false;
    }
    let raw = strip_ansi(&f.raw).to_string();
    let st = http_status_in(&focus(&raw));
    engine_lag(&focus(&raw), &raw.to_lowercase(), st).is_some()
}

/// The address in "Unsupported URL: <address>": the page yt-dlp ends up on after following redirects
fn landed_url(text: &str) -> Option<String> {
    let i = text.find("Unsupported URL: ")?;
    let rest = &text[i + "Unsupported URL: ".len()..];
    let u = rest.split_whitespace().next()?;
    url::Url::parse(u).ok().map(|_| u.to_string())
}

/// These sites are fully supported by yt-dlp: when their web page reports Unsupported URL, this page simply has no video (YouTube home page, profile pages…)
fn full_support(url: &str) -> bool {
    let Ok(u) = url::Url::parse(url.trim()) else { return false };
    let host = u.host_str().unwrap_or("").trim_start_matches("www.").to_ascii_lowercase();
    ["youtube.com", "youtu.be", "bilibili.com", "x.com", "twitter.com", "instagram.com", "vimeo.com", "facebook.com", "soundcloud.com"]
        .iter()
        .any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

/// The cases of Unsupported URL (FIXES items 2, 3): landing on a sign-in page, a 404 page, or the site's home page; an image post; yt-dlp has no extractor for this site;
/// a recognized site whose page has no video.
fn unsupported_url(text: &str, all: &str, url: &str) -> Detail {
    use ErrorCode::*;
    if is_wechat_channels(url) {
        return Detail::says(Unsupported, tr!("WeChat Channels isn't supported yet"));
    }
    let landed = landed_url(text).unwrap_or_else(|| url.to_string());
    let lu = url::Url::parse(&landed).ok();
    let lpath = lu.as_ref().map(|u| u.path().to_ascii_lowercase()).unwrap_or_default();
    let site = site_name(url).or_else(|| site_name(&landed));
    // When not signed in it redirected to the sign-in page (RedNote short link → rednote.com/login). If the only thing to return to after signing in is the site home page (redirectPath=/explore),
    // the link itself doesn't point at any note: the share link has already expired (xiaohongshu-a3612b), and it can't be seen even after signing in
    if ["/login", "/signin", "/sign_in", "/sign-in", "/passport", "/account/login"].iter().any(|p| lpath.starts_with(p)) {
        let back = lu.as_ref().and_then(|u| {
            u.query_pairs().find(|(k, _)| ["redirectpath", "redirect", "redirect_uri", "redirecturl", "next", "returnurl", "return_to"].contains(&k.to_ascii_lowercase().as_str())).map(|(_, v)| v.to_string())
        });
        let home = back.as_deref().and_then(|b| url::Url::parse(b).ok().map(|u| u.path().to_string()).or_else(|| Some(b.split('?').next().unwrap_or("").to_string()))).is_some_and(|p| {
            matches!(p.trim_end_matches('/').to_ascii_lowercase().as_str(), "" | "/explore" | "/home" | "/discovery" | "/index")
        });
        if home {
            return Detail::says(Unavailable, tr!("This share link has expired (it only opens the site's home page)"));
        }
        return Detail::says(
            NeedLogin,
            match site {
                Some(s) => tr!("You need to sign in to {site} to watch this video", site = dynamic(s)),
                None => tr!("You need to sign in to an account to watch this video"),
            },
        );
    }
    // Redirected to the site's 404 page
    if lpath.starts_with("/404") {
        return Detail::says(Unavailable, tr!("The video was deleted or doesn't exist"));
    }
    if is_image_post(url) || is_image_post(&landed) {
        return image_post_detail();
    }
    // A short link redirected to the site home page: the share link has expired (old Douyin short links)
    let host_of = |s: &str| url::Url::parse(s).ok().and_then(|u| u.host_str().map(str::to_string));
    if landed != url && matches!(lpath.as_str(), "" | "/") && host_of(&landed) != host_of(url) {
        return Detail::says(Unavailable, tr!("This share link has expired (it opens the site's home page)"));
    }
    // yt-dlp has no extractor for this address and fell back to the generic extractor: NexusVL (the download engine) doesn't recognize it, rather than the page having no video
    let generic = all.contains("falling back on generic information extractor");
    if site.is_some() && !is_wechat_channels(url) && (!generic || full_support(url)) {
        return Detail::plain(NoMedia);
    }
    match site {
        Some(s) => {
            let name = dynamic(s);
            Detail::says(Unsupported, tr!("The download engine doesn't support this kind of {site} link yet. You can download it on the web page with the browser extension", site = name)).brief(tr!("The download engine doesn't support this kind of {site} link yet", site = name))
        }
        None => {
            let (m, b) = unknown_site();
            Detail::says(Unsupported, m).brief(b)
        }
    }
}

/// NRK's "Kommer i morgen kl. 18:00" ("comes tomorrow at 18:00") → "This episode isn't out yet (tomorrow at 18:00)"
fn nrk_soon(e: &str) -> String {
    static RE: once_cell::sync::Lazy<regex::Regex> = once_cell::sync::Lazy::new(|| regex::Regex::new(r"kommer (i dag|i morgen)? ?kl\.? ?(\d{1,2}[:.]\d{2})").unwrap());
    match RE.captures(e) {
        Some(c) => {
            let time = c[2].replace('.', ":");
            match c.get(1).map(|m| m.as_str()) {
                Some("i dag") => tr!("This episode isn't out yet (today at {time} Norway time)", time = time),
                Some("i morgen") => tr!("This episode isn't out yet (tomorrow at {time} Norway time)", time = time),
                _ => tr!("This episode isn't out yet ({time} Norway time)", time = time),
            }
        }
        None => tr!("This episode isn't out yet"),
    }
}

/// The various ways region restrictions are phrased (including each country's broadcasters)
fn is_geo(e: &str) -> bool {
    if has(
        e,
        &[
            "not available from your location",
            "available in your country",
            "available in your region",
            "not available in your area",
            "geo restriction",
            "geo-restriction",
            "geo restricted",
            "geo-restricted",
            "geoblock",
            "geo blocked",
            "geolocation",
            // The second line of yt-dlp's GeoRestrictedError (the Bilibili line is "try a vpn", already covered by geo-restricted)
            "use a vpn or a proxy server",
            "utenfor norge",
            // TVer: REQUEST_FAILED: 163 ("viewing this video isn't permitted" in Japanese)
            "request_failed: 163",
        ],
    ) {
        return true;
    }
    // "This video is only available in Sweden" / "only available in Switzerland"; "only available in the app" doesn't count
    e.match_indices("only available in ").any(|(i, k)| !e[i + k.len()..].starts_with("the app") && !e[i + k.len()..].starts_with("app"))
}

// ------------------------------------------------------------------ wording

/// The classification result: an error code, plus (when needed) a wording more specific than `msg`, the subdivision `reason`, and the short wording `brief` without the extension hint (see the same-named fields on `Failure`)
struct Detail {
    code: ErrorCode,
    message: Option<String>,
    reason: Option<&'static str>,
    brief: Option<String>,
}

impl Detail {
    /// Only an error code; the wording comes from `msg`
    fn plain(code: ErrorCode) -> Detail {
        Detail { code, message: None, reason: None, brief: None }
    }

    fn says(code: ErrorCode, message: String) -> Detail {
        Detail { code, message: Some(message), reason: None, brief: None }
    }

    fn reason(mut self, reason: &'static str) -> Detail {
        self.reason = Some(reason);
        self
    }

    /// When the wording ends with a hint like "you can download it on the web page with the browser extension", the sentence without the hint
    fn brief(mut self, brief: String) -> Detail {
        self.brief = Some(brief);
        self
    }
}

/// The general wording by error code. Second item: when the wording carries the extension hint, the short wording without it (see `Failure::brief`)
fn msg(code: ErrorCode, url: &str, lower: &str) -> (String, Option<String>) {
    if code == ErrorCode::Unsupported {
        let (m, b) = unknown_site();
        return (m, Some(b));
    }
    (msg_text(code, url, lower), None)
}

fn msg_text(code: ErrorCode, url: &str, lower: &str) -> String {
    let site = site_name(url);
    // The name spliced into the wording follows the current language ("Bilibili" stays "Bilibili")
    let s = site.map(dynamic).unwrap_or_default();
    match code {
        ErrorCode::NeedLogin => {
            if lower.contains("confirm your age") || lower.contains("age-restricted") || lower.contains("age restricted") || lower.contains("inappropriate for some users") {
                if s.is_empty() {
                    tr!("This video is age-restricted. You need to sign in to an account to watch it")
                } else {
                    tr!("This video is age-restricted. You need to sign in to {site} to watch it", site = s)
                }
            } else if lower.contains("private video") || lower.contains("video is private") || lower.contains("set to private") {
                tr!("This is a private video. You need to sign in to an account that has access")
            } else if lower.contains("members-only") || lower.contains("join this channel") || lower.contains("members only") {
                tr!("This is a members-only video. You need to sign in to an account with a membership")
            } else if ["--video-password", "video password", "protected by a password", "password protected", "password-protected"].iter().any(|k| lower.contains(k)) {
                // Only the video password counts; "--username and --password" is yt-dlp hinting how to sign in, not the video having a password
                tr!("This video is password-protected")
            } else if s.is_empty() {
                tr!("You need to sign in to watch this video")
            } else {
                tr!("You need to sign in to {site} to watch this video", site = s)
            }
        }
        // Recognized by the site name in the source form (site_name returns the source form, which doesn't change with the language)
        ErrorCode::NeedVerify => match site {
            Some("YouTube") => tr!("YouTube wants to confirm you're not a bot"),
            Some("Douyin") => tr!("Open Douyin in a web page once first (it needs fresh cookies)"),
            Some(_) => tr!("{site} needs you to confirm on the web page first (verification)", site = s),
            None => tr!("The site needs you to confirm on the web page first (verification)"),
        },
        ErrorCode::Drm => tr!("This video is copy-protected (DRM). NexusVL can't download it"),
        ErrorCode::Geo => {
            if lower.contains("may be deleted") {
                // Bilibili and the like can't tell them apart: "it may be deleted, or it may be region-restricted"
                tr!("This video may have been deleted, or it isn't available in your region")
            } else {
                tr!("This video isn't available in your region")
            }
        }
        ErrorCode::Blocked => tr!("Your network blocked the connection. Check your proxy settings"),
        ErrorCode::Unavailable => {
            if lower.contains("recording is not available") || lower.contains("downloadable vod is not available") {
                tr!("This live stream wasn't recorded, or the recording was deleted")
            } else {
                tr!("The video was deleted or doesn't exist")
            }
        }
        ErrorCode::Unsupported => unknown_site().0,
        ErrorCode::NoMedia => tr!("There's no video or audio on this page"),
        ErrorCode::LiveUpcoming => live_upcoming_text(lower),
        ErrorCode::Live => tr!("This is a live stream in progress"),
        ErrorCode::RateLimited => tr!("The site asked us to slow down. Retrying automatically in a while"),
        ErrorCode::Network => {
            if let Some(st) = http_status_in(lower).filter(|c| (500..600).contains(c)) {
                tr!("The site is having problems right now (HTTP {status}). Try again in a little while", status = st)
 } else if lower.contains("timed out") || lower.contains("timeout") {
                tr!("The network is unstable. The connection timed out")
            } else {
                tr!("The network is unstable. Couldn't connect to the site")
            }
        }
        ErrorCode::Disk => {
 if lower.contains("no space") || lower.contains("errno 28") || lower.contains("disk space") || lower.contains("errorcode=9 ") {
                tr!("Not enough disk space at the save location")
 } else if lower.contains("permission denied") || lower.contains("operation not permitted") || lower.contains("read-only") {
                tr!("Can't write to the save location (permission denied)")
            } else {
                tr!("The save location is full or can't be written to")
            }
        }
        ErrorCode::Tool => {
            if lower.contains("no supported javascript runtime") || lower.contains("javascript runtime could be found") {
                tr!("Something's wrong with a download component (no JS runtime)")
            } else if lower.contains("challenge solving failed") {
                // There's a JS runtime, but it can't solve this version of YouTube's challenge: most likely the download engine is too old
                tr!("The download engine can't get past YouTube's verification. It may need an update")
            } else if lower.contains("no such option") {
                tr!("A download component is too old. Update yt-dlp, or clear the path set in Settings")
 } else if let Some(n) = ["yt-dlp", "ffmpeg", "ffprobe", "aria2c", "deno"].iter().find(|n| lower.contains(&format!(" {n}"))) {
                // Chinese error text recorded by older versions (finding a missing tool is now recognized by type, see from_anyhow)
                tr!("Something's wrong with a download component (can't find {name})", name = n)
            } else {
                tr!("Something's wrong with a download component")
            }
        }
        ErrorCode::Unknown => last_line(lower),
    }
}

/// "This live event will begin in 3 hours." → "The live stream starts in about 3 hours"
fn live_upcoming_text(lower: &str) -> String {
    let premiere = lower.contains("premiere");
    if lower.contains("a few moments") {
        return if premiere { tr!("The premiere starts soon") } else { tr!("The live stream starts soon") };
    }
    static RE: once_cell::sync::Lazy<regex::Regex> = once_cell::sync::Lazy::new(|| regex::Regex::new(r"in (\d+) (minute|hour|day|week)s?").unwrap());
    if let Some(c) = RE.captures(lower) {
        let n = &c[1];
        return match (premiere, &c[2]) {
            (false, "minute") => tr!("The live stream starts in about {n} minutes", n = n),
            (false, "hour") => tr!("The live stream starts in about {n} hours", n = n),
            (false, "day") => tr!("The live stream starts in about {n} days", n = n),
            (false, _) => tr!("The live stream starts in about {n} weeks", n = n),
            (true, "minute") => tr!("The premiere starts in about {n} minutes", n = n),
            (true, "hour") => tr!("The premiere starts in about {n} hours", n = n),
            (true, "day") => tr!("The premiere starts in about {n} days", n = n),
            (true, _) => tr!("The premiere starts in about {n} weeks", n = n),
        };
    }
    if premiere {
        tr!("The premiere hasn't started yet")
    } else {
        tr!("The live stream hasn't started yet")
    }
}

/// "The live stream starts at 20:00": used when the start time is known (yt-dlp's release_timestamp).
pub fn live_at_text(starts_at_ms: i64) -> String {
    let off = time::UtcOffset::current_local_offset().unwrap_or(time::UtcOffset::UTC);
    let Ok(t) = time::OffsetDateTime::from_unix_timestamp(starts_at_ms / 1000) else { return tr!("The live stream hasn't started yet") };
    let t = t.to_offset(off);
    let now = time::OffsetDateTime::now_utc().to_offset(off);
    let hm = format!("{:02}:{:02}", t.hour(), t.minute());
    if t.date() == now.date() {
        tr!("The live stream starts at {time}", time = hm)
    } else {
        tr!("The live stream starts on {date} at {time}", date = month_day(t.month() as u8, t.day()), time = hm)
    }
}

/// The month and day, like "11/25". Japanese keeps its original form: the digits sit right against /, and going through `tr!` would let the automatic spacing insert a space in between;
/// other languages use the format from the dictionary (English "11/25")
pub(crate) fn month_day(month: u8, day: u8) -> String {
    use crate::i18n::Lang;
    match crate::i18n::current() {
 Lang::Ja => format!("{month}{day}"),
        _ => tr!("{month}/{day}§date: month and day as numbers", month = month, day = day),
    }
}

/// The last line of the original text (strip the ERROR: and "[extractor] id: " prefixes, and the "please report this issue" tail).
fn last_line(text: &str) -> String {
    let line = text.lines().rev().map(str::trim).find(|l| l.contains("error")).or_else(|| text.lines().rev().map(str::trim).find(|l| !l.is_empty())).unwrap_or("");
    clean_line(line)
}

fn clean_line(line: &str) -> String {
    let mut l = line.trim();
    for p in ["ERROR:", "error:", "Error:"] {
        if let Some(r) = l.strip_prefix(p) {
            l = r.trim();
        }
    }
    // [youtube] abc123: the actual reason
    if l.starts_with('[') {
        if let Some(end) = l.find("] ") {
            let rest = &l[end + 2..];
            l = match rest.split_once(": ") {
                Some((id, r)) if !id.contains(' ') && id.len() < 64 => r,
                _ => rest,
            };
        }
    }
    let l = l.split("; please report this issue").next().unwrap_or(l);
    let l = l.split(" please report this issue").next().unwrap_or(l).trim_end_matches([';', ',', ' ']);
    let s: String = l.chars().take(200).collect();
    if s.is_empty() { tr!("Download failed") } else { s }
}

/// Strip terminal color codes (deno's errors carry colors).
pub fn strip_ansi(s: &str) -> std::borrow::Cow<'_, str> {
    static RE: once_cell::sync::Lazy<regex::Regex> = once_cell::sync::Lazy::new(|| regex::Regex::new(r"\x1b\[[0-9;?]*[A-Za-z]").unwrap());
    RE.replace_all(s, "")
}

/// Keep only the last 12 lines and 4000 characters of the original text, so the task record doesn't get too big.
fn tail(raw: &str) -> String {
    let raw = strip_ansi(raw);
    let lines: Vec<&str> = raw.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
    let start = lines.len().saturating_sub(12);
    let s = lines[start..].join("\n");
    if s.chars().count() > 4000 {
        s.chars().rev().take(4000).collect::<Vec<_>>().into_iter().rev().collect()
    } else {
        s
    }
}

/// The HTTP status code in the text: "HTTP Error 403" "status=404" " 404" (returned 404) "HTTP 503" "Server returned 403". The " " branch is kept for legacy Chinese output.
fn http_status_in(lower: &str) -> Option<u16> {
    static RE: once_cell::sync::Lazy<regex::Regex> = once_cell::sync::Lazy::new(|| {
 regex::Regex::new(r"(?:http error |status[= ]|status code | |http |server returned |response status: )(\d{3})\b").unwrap()
    });
    RE.captures(lower).and_then(|c| c[1].parse().ok())
}

// ------------------------------------------------------------------ classification

fn has(t: &str, keys: &[&str]) -> bool {
    keys.iter().any(|k| !k.is_empty() && t.contains(k))
}

/// Mostly look at the ERROR lines (yt-dlp's WARNING lines mention cookies and the like too, which is easy to misjudge); if there are no ERROR lines, look at the whole text.
/// The continuation lines right after an ERROR line also count (they don't start with WARNING or "[extractor]"): yt-dlp's region-restriction errors span several lines,
/// and the second and third lines "This video is available in Sweden." "You might want to use a VPN …" are the most reliable markers.
fn focus(text: &str) -> String {
    let mut err: Vec<&str> = vec![];
    let mut cont = false;
    for l in text.lines() {
        if l.contains("ERROR") || l.contains("errorCode=") || l.contains("Exception:") {
            err.push(l);
            cont = l.contains("ERROR");
        } else if cont && !l.trim().is_empty() && !l.contains("WARNING") && !l.trim_start().starts_with('[') {
            err.push(l);
        } else {
            cont = false;
        }
    }
    let t = if err.is_empty() { text.to_string() } else { err.join("\n") };
    t.to_lowercase().replace(['\u{2019}', '\u{2018}'], "'")
}

/// Classify by text (yt-dlp, aria2, ffmpeg and NexusVL's own errors all go through here). `url` is used to give the site name.
pub fn classify(text: &str, url: &str) -> Failure {
    let text = &*strip_ansi(text);
    let d = classify_detail(text, url);
    let code = d.code;
    // Component problems are often hinted at on WARNING lines (a missing JS runtime), so look at the whole text; otherwise only at the ERROR lines
    let lower = if code == ErrorCode::Tool { text.to_lowercase() } else { focus(text) };
    let (message, brief) = match d.message {
        Some(m) => (m, d.brief),
        None if code == ErrorCode::Unknown => (last_line_orig(text), None),
        None => msg(code, url, &lower),
    };
    let mut f = Failure::new(code, message, text);
    f.reason = d.reason.map(str::to_string);
    f.brief = brief;
    // The same name as used in the wording: when the link isn't recognized, look at which site it redirected to (unsupported_url looks it up the same way)
    f.site = site_name(url).or_else(|| landed_url(text).as_deref().and_then(site_name)).map(str::to_string);
    f
}

/// For unknown, give the last line of the original text (keeping its case).
fn last_line_orig(text: &str) -> String {
    let line = text
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| l.contains("ERROR") || l.contains("Error") || l.contains("error"))
        .or_else(|| text.lines().rev().map(str::trim).find(|l| !l.is_empty()))
        .unwrap_or("");
    clean_line(line)
}

pub fn classify_code(text: &str, url: &str) -> ErrorCode {
    classify_detail(&strip_ansi(text), url).code
}

/// Certificate-type failures (looked for after lowercasing): the phrasings of Python ssl, curl, rustls and Apple Security
const CERT_ERRORS: &[&str] = &[
    "certificate verify failed",
    "certificate_verify_failed",
    "hostname mismatch",
    "certificate is not valid for",
    "no alternative certificate subject name",
    "self signed certificate",
    "self-signed certificate",
    "unable to get local issuer certificate",
    "ssl certificate problem",
    "certificate has expired",
    "certificate has been revoked",
    "certificate revoked",
    "certificate is not trusted",
    "invalid peer certificate",
    "notvalidforname",
    "unknownissuer",
    "invalidcertificate",
];

/// A certificate problem: error code blocked (the desktop app, extension and AI assistant all rely on those 15 codes, no new ones), reason = cert, button still retry
fn cert_detail() -> Detail {
    Detail::says(ErrorCode::Blocked, tr!("This site’s certificate has a problem (expired, revoked, or the network is intercepting the connection), so NexusVL didn’t connect, to keep you safe")).reason("cert").brief(tr!("This site’s certificate has a problem"))
}

/// Classify, plus (when needed) a sentence more specific than `msg`, the subdivision (reason), and the short wording without the extension hint (brief).
fn classify_detail(text: &str, url: &str) -> Detail {
    let all = text.to_lowercase().replace(['\u{2019}', '\u{2018}'], "'");
    let e = focus(text);
    use ErrorCode::*;
    let plain = Detail::plain;

    // ffmpeg's quiet network demux reports HTTP failures as exit code 8. This
    // must be checked before the generic component-name matcher below.
    if e.contains("ffmpeg exited with code 8") {
        return Detail::says(Network, tr!("The site refused the download request (HTTP error). Requests may have been too frequent, the video may be region-restricted, or the link may have expired. Retry in a while"));
    }
    // An ffmpeg input error means the downloaded response wasn't media, not
    // that ffmpeg itself is broken.
    if has(&e, &["error opening input files: invalid data", "invalid data found when processing input"])
        || (all.contains("the video format is unknown and cannot be downloaded") && e.contains("ffmpeg exited"))
    {
        return Detail::says(NoMedia, tr!("What was downloaded isn't video or audio. It may be a web page or another kind of file"));
    }

    // yt-dlp's standard issue-report footer mentions the executable by name;
    // don't mistake that boilerplate for a missing or broken component.
    let component_error = e.split("; please report this issue").next().unwrap_or(&e);

    // 1. Problems with the components themselves: not found, won't start, crash, unknown argument.
    // The Chinese phrases in the lists below are legacy: older versions recorded their own errors in Chinese, so classification still recognizes them.
    if has(component_error, &[" yt-dlp", " ffmpeg", " ffprobe", " aria2c", " python", " yt-dlp ", " aria2 ", " ffmpeg "])
        || has(&all, &["traceback (most recent call last)", "[pyi-", "failed to load python shared library", "modulenotfounderror", "importerror:", "bad cpu type", "exec format error", "no such option:", "killed: 9"])
        || has(&e, &["ffprobe and ffmpeg not found", "ffmpeg not found", "ffprobe not found", "ffmpeg is not installed", "--ffmpeg-location", "unknown encoder", "encoder not found", "errorcode=28 "])
    {
        return plain(Tool);
    }
    // A missing JS runtime: YouTube reports "This video is not available" or "Requested format is not available", and a warning hints at it
    if has(&all, &["no supported javascript runtime", "javascript runtime could be found", "challenge solving failed"]) && has(&e, &["this video is not available", "requested format is not available", "no video formats found"]) {
        return plain(Tool);
    }
    // 2. Live
    if has(
        &e,
        &[
            "live event will begin",
            "premieres in",
            "premiere will begin",
            "is not currently live",
            "stream has not started",
            "live event has not started",
            "waiting for scheduled stream",
            // CBC Gem
            "has not yet started",
            "channel offline",
            // Dailymotion translated it into Indonesian for the exit region
            "saluran offline",
        ],
    ) {
        return plain(LiveUpcoming);
    }
    // NRK: "Kommer i morgen kl. 18:00" (not out yet)
    if e.contains("nrk said: kommer") {
        return Detail::says(LiveUpcoming, nrk_soon(&e));
    }
    // A live stream in progress (the Chinese phrase covers legacy output from older versions)
 if has(&e, &["is currently live", "this is a live stream"]) {
        return plain(Live);
    }
    // 3. DRM
 if has(&e, &["drm protected", "drm protection", "known to use drm", "widevine", "fairplay", "playready", " drm", "sample-aes"]) {
        return plain(Drm);
    }
    // 4. Human verification (must come before "sign-in": YouTube says Sign in for both)
    if has(
        &e,
        &[
            "not a bot",
            "captcha",
            "cloudflare anti-bot",
            "anti-bot challenge",
            "fresh cookies",
            // Xigua Video: Cookies (not necessarily logged in) are needed
            "not necessarily logged in",
            "verify you are human",
            "unusual traffic",
            "are you a robot",
            "bot detection",
            // Bandcamp: Got client challenge webpage response
            "client challenge",
        ],
    ) {
        return plain(NeedVerify);
    }
    // 5. Region restriction
    let st = http_status_in(&e);
    // TikTok status code 10204, which yt-dlp calls "IP blocked"; other videos on the same network still download fine (tiktok-6436ff), so it's most likely gone or not viewable from here
    if e.contains("ip address is blocked from accessing this post") {
        return Detail::says(
            Geo,
            match site_name(url) {
                Some(s) => tr!("This video may have been deleted, or {site} won't show it on your current network", site = dynamic(s)),
                None => tr!("This video may have been deleted, or the site won't show it on your current network"),
            },
        );
    }
    if is_geo(&e) || st == Some(451) {
        return plain(Geo);
    }
    // 6. Sign-in required: age, private, members-only, password, 401
    if has(
        &e,
        &[
            "confirm your age",
            "age-restricted",
            "age restricted",
            "inappropriate for some users",
            "private video",
            "video is private",
            "set to private",
            "members-only",
            "members only",
            "join this channel",
            "only available for registered users",
            "requires authentication",
            "login required",
            "login to",
            "log in to",
            "sign in",
            "account credentials",
            "use --cookies",
            "--cookies-from-browser",
            "--video-password",
            "password protected",
            "protected by a password",
            "premium members",
            "requires a subscription",
            "appropriate subscription",
            "authorization failed",
            "errorcode=24 ",
            "unauthorized",
            // Patreon: patron-only
            "you do not have access to this post",
            // Dailymotion translated it into Indonesian for the exit region: Konten pribadi (private content)
            "konten pribadi",
            "private content",
        ],
    ) || st == Some(401)
    {
        return plain(NeedLogin);
    }
    // 7. Too many requests
    if has(&e, &["too many requests", "rate-limit", "rate limit", "rate-limited", "ratelimit", "try again later", "slow down"]) || st == Some(429) {
        return plain(RateLimited);
    }
    // 8. Certificate problem (self-signed, revoked, expired, hostname mismatch, untrusted root; carrier hijacking and a company gateway swapping the certificate look the same): the error code is still blocked, reason = cert
    if has(&e, CERT_ERRORS) {
        return cert_detail();
    }
    // Blocked by the network: TLS handshake failure, IP blocked
    if has(
        &e,
        &[
            "ssl/tls handshake failure",
            "tlsv1 alert",
            "wrong_version_number",
            "wrong version number",
            "ip address is blocked",
            "your ip is blocked",
            "access from your ip",
        ],
    ) {
        return plain(Blocked);
    }
    // The site refuses the current exit entirely (Sina returns 418 to some overseas exits): not an unstable network
    if st == Some(418) {
        return Detail::says(Blocked, tr!("This site is refusing your current network (HTTP 418). Try a different network or proxy"));
    }
    // 9. Disk
    // The Chinese phrases in the list below are kept for legacy Chinese error output from older versions.
    if has(
        &e,
        &[
            "no space left",
            "errno 28",
            "disk full",
            "not enough disk space",
            "errorcode=9 ",
            "read-only file system",
            "errno 30",
            "permission denied",
            "errno 13",
            "operation not permitted",
            "unable to open for writing",
            "unable to write data",
            "unable to create directory",
            "failed to make the directory",
            "could not create new file",
            "errorcode=13 ",
            "errorcode=14 ",
            "errorcode=15 ",
            "errorcode=16 ",
            "errorcode=17 ",
            "errorcode=18 ",
            "disk quota exceeded",
            "file name too long",
        ],
    ) {
        return plain(Disk);
    }
    // 10a. The download engine can't keep up with the site (must come before "deleted": "PhantomJS not found" contains "not found", and the 404 after a broken extractor isn't trustworthy)
    // An occasional 400 while reading YouTube still counts as a network problem (one automatic retry, button "Retry"): the first round never saw it unable to keep up
    let st_lag = if site_name(url) == Some("YouTube") { st.filter(|s| !(400..500).contains(s)) } else { st };
    if let Some(d) = engine_lag(&e, &all, st_lag) {
        return d;
    }
    // 10. Deleted, doesn't exist
    if has(
        &e,
        &[
            "video unavailable",
            "has been removed",
            "no longer available",
            "does not exist",
            "doesn't exist",
            "has been deleted",
            "was deleted",
            "been terminated",
            "this video is not available",
            "this tweet is unavailable",
            "post is unavailable",
            "post isn't available",
            "content isn't available",
            "content is not available",
            "video is unavailable",
            "this video has been disabled",
            "recording is not available",
            // Weverse: the live stream ended and there's no downloadable replay
            "downloadable vod is not available",
            // Wistia: the embed address points to a video that doesn't exist
            "error while getting the playlist: true",
            "incomplete youtube id",
            "looks truncated",
            "resource not found",
            "video not found",
            "page not found",
            "file not found",
            "errorcode=3 ",
            "errorcode=4 ",
        ],
    ) || matches!(st, Some(404) | Some(410))
    {
        return plain(Unavailable);
    }
    // 11. Site not recognized / no media on the page / image post
    if has(&e, &["unsupported url", "no suitable extractor", "is not a valid url"]) {
        return unsupported_url(text, &all, url);
    }
    // The site first returned 429 (in a WARNING) and only later said there are no formats: that's too many requests, not the page having no video (odysee-e5f804, measured against a control)
    if has(&e, &["no video formats found", "no formats found", "no video could be found"]) && has(&all, &["http error 429", "too many requests"]) {
        return plain(RateLimited);
    }
    // Image post: Flickr "not a video", 9GAG "does not contain a video", Instagram carousel "There is no video in this post", RedNote image note "No video formats found"
    if has(&e, &["not a video", "does not contain a video", "there is no video in this post"])
        || (is_image_post(url) && has(&e, &["no video formats found", "no video could be found", "playlist has no entries", "no videos"]))
        || (site_name(url) == Some("RedNote") && e.contains("no video formats found"))
    {
        return image_post_detail();
    }
    if has(
        &e,
        &[
            "no video formats found",
            "no video could be found",
            "there is no video",
            "there's no video",
            "does not contain any media",
            "does not contain a video",
            "no media found",
            "no formats found",
            "requested format is not available",
            "playlist does not have any entries",
        ],
    ) {
        return plain(NoMedia);
    }
    // 12. Site refuses (403): a web page 403 usually means confirming in the browser; a YouTube 403 while downloading means confirming you're not a bot (retry with other clients first, see queue.rs).
    // Other sites only 403 when downloading the media (ZDF: the info API isn't region-restricted, the media URL is blocked by region), which is most likely a region restriction, so don't call it human verification
    if st == Some(403) || has(&e, &["403 forbidden", "forbidden"]) {
        if has(&e, &["unable to download video data", "server returned 403"]) && site_name(url) != Some("YouTube") {
            return Detail::says(Geo, tr!("The site refused the download (403). It may be region-restricted. Try a different network"));
        }
        return plain(NeedVerify);
    }
    // 13. Network
    // The Chinese phrases at the end of the list are kept for legacy Chinese error output from older versions.
    if matches!(st, Some(500..=599))
        || has(
            &e,
            &[
                "timed out",
                "timeout",
                "connection reset",
                "connection refused",
                "connection aborted",
                "network is unreachable",
                "no route to host",
                "temporary failure in name resolution",
                "name or service not known",
                "nodename nor servname",
                "could not resolve",
                "failed to resolve",
                "getaddrinfo",
                "dns error",
                "name resolution",
                "remote end closed connection",
                "incompleteread",
                "incomplete read",
                "bytes read",
                "eof occurred in violation of protocol",
                "connection broken",
                "broken pipe",
                "error sending request",
                "failed to establish connection",
                "network problem",
                "too slow downloading speed",
                "unable to download webpage",
                "unable to download api page",
                "unable to download json",
                "unable to download video data",
                "giving up after",
                "errorcode=2 ",
                "errorcode=5 ",
                "errorcode=6 ",
                "errorcode=19 ",
                "errorcode=22 ",
                "errorcode=23 ",
                "errorcode=29 ",
            ],
        )
    {
        return plain(Network);
    }
    plain(Unknown)
}

// ------------------------------------------------------------------ per source

/// HTTP status code → classification (used when reqwest requests directly: M3U8, direct-link HEAD).
pub fn http_status(status: u16, url: &str) -> Failure {
    let raw = format!("HTTP {status} ({url})");
    let code = match status {
        // A 400 from a direct link or a signed, expired address usually means the link has expired
        400 | 404 | 410 => ErrorCode::Unavailable,
        401 => ErrorCode::NeedLogin,
        403 => ErrorCode::NeedVerify,
        418 => ErrorCode::Blocked,
        429 => ErrorCode::RateLimited,
        451 => ErrorCode::Geo,
        500..=599 => ErrorCode::Network,
        _ => ErrorCode::Unknown,
    };
    let (message, brief) = match code {
        ErrorCode::Unavailable if status == 400 => (tr!("The site doesn't accept this link (HTTP 400). The link may have expired"), None),
        ErrorCode::Unavailable => (tr!("The file doesn't exist ({status}). The link may have expired", status = status), None),
        ErrorCode::Blocked => (tr!("This site is refusing your current network (HTTP 418). Try a different network or proxy"), None),
        // The wording ends with "download it with the browser extension": the extension shows the short wording without it
        ErrorCode::NeedVerify => match site_name(url) {
            Some(n) => {
                let n = dynamic(n);
                (
                    tr!("{site} refused the download request (403). You may need to open it on the web page once first, or download it with the browser extension", site = n),
                    Some(tr!("{site} refused the download request (403). You may need to open it on the web page once first", site = n)),
                )
            }
            None => (tr!("The site refused the download request (403). You may need to download it with the browser extension"), Some(tr!("The site refused the download request (403)"))),
        },
        ErrorCode::Unknown => (tr!("The site returned HTTP {status}", status = status), None),
        c => msg(c, url, &format!("http {status}")),
    };
    let mut f = Failure::new(code, message, raw);
    f.brief = brief;
    f
}

/// aria2c's exit code + output → classification. aria2's errors go to stdout (console-log-level=warn), so both streams have to be checked.
pub fn classify_aria2(exit: Option<i32>, output: &str, url: &str) -> Failure {
    let lower = output.to_lowercase();
    // "The response status is not successful. status=403": classify by HTTP status
    if let Some(st) = http_status_in(&lower) {
        let mut f = http_status(st, url);
        f.raw = tail(output);
        return f;
    }
    let d = classify_detail(&strip_ansi(output), url);
    let by_text = d.code;
    let code = match exit {
        Some(2) | Some(5) | Some(6) | Some(7) | Some(8) | Some(19) | Some(22) | Some(23) | Some(29) | Some(32) => ErrorCode::Network,
        Some(3) | Some(4) => ErrorCode::Unavailable,
        Some(9) | Some(13) | Some(14) | Some(15) | Some(16) | Some(17) | Some(18) => ErrorCode::Disk,
        Some(24) => ErrorCode::NeedLogin,
        Some(28) => ErrorCode::Tool,
        _ => by_text,
    };
    let code = if code == ErrorCode::Network && by_text == ErrorCode::Blocked { ErrorCode::Blocked } else { code };
    // When the wording is the one classified by text, the subdivision follows it too
    let reason = if code == by_text { d.reason.map(str::to_string) } else { None };
    let (message, brief) = match code {
        ErrorCode::Unavailable => (tr!("The file doesn't exist ({status}). The link may have expired", status = 404), None),
        ErrorCode::Unknown => (tr!("aria2 download failed (error code {code})", code = exit.unwrap_or(-1)), None),
        c if c == by_text && d.message.is_some() => (d.message.unwrap_or_default(), d.brief),
        c => msg(c, url, &lower),
    };
    let mut raw = tail(output);
    if raw.is_empty() {
        raw = format!("aria2c exit {}", exit.unwrap_or(-1));
    }
    Failure { code, message, raw, starts_at: None, site: None, reason, brief }
}

/// ffmpeg's output → classification (used when merging segments, converting formats, cutting samples).
pub fn classify_ffmpeg(output: &str, url: &str) -> Failure {
    let lower = output.to_lowercase();
    // ffmpeg reading a network address: "Server returned 403 Forbidden (access denied)"
    if let Some(st) = http_status_in(&lower) {
        let mut f = http_status(st, url);
        f.raw = tail(output);
        return f;
    }
    let d = classify_detail(&strip_ansi(output), url);
    let code = d.code;
    let (message, brief) = match d.message {
        Some(m) => (m, d.brief),
        None if code == ErrorCode::Unknown => (tr!("Couldn't create the file: {error}", error = last_line_orig(output)), None),
        None => msg(code, url, &lower),
    };
    let mut f = Failure::new(code, message, output);
    f.reason = d.reason.map(str::to_string);
    f.brief = brief;
    f
}

/// io error: only recognize disk-related ones (full, no permission, read-only); the rest goes to text classification.
pub fn from_io(e: &std::io::Error) -> Option<Failure> {
    let raw = e.to_string();
    let message = match e.raw_os_error() {
        Some(28) | Some(69) => tr!("Not enough disk space at the save location"),
        Some(13) | Some(1) | Some(30) => tr!("Can't write to the save location (permission denied)"),
        Some(63) => tr!("The file name is too long to save"),
        _ => return None,
    };
    Some(Failure::new(ErrorCode::Disk, message, raw))
}

/// A reqwest error: if there's a status code, use it; timeout / can't connect count as network; a bad certificate counts as blocked.
pub fn from_reqwest(e: &reqwest::Error, url: &str) -> Failure {
    let url = e.url().map(|u| u.to_string()).unwrap_or_else(|| url.to_string());
    if let Some(st) = e.status() {
        return http_status(st.as_u16(), &url);
    }
    // The real cause is only in the error chain (certificate, DNS, timeout…)
    let mut chain = e.to_string();
    let mut src = std::error::Error::source(e);
    while let Some(s) = src {
        chain.push_str(": ");
        chain.push_str(&s.to_string());
        src = s.source();
    }
    let lower = chain.to_lowercase();
    // Certificate problem (self-signed, revoked, expired…): blocked + reason cert, wording switched
    if has(&lower, CERT_ERRORS) || (lower.contains("certificate") && !lower.contains("handshake")) {
        let d = cert_detail();
        let mut f = Failure::new(d.code, d.message.unwrap_or_default(), chain);
        f.reason = d.reason.map(str::to_string);
        f.brief = d.brief;
        return f;
    }
    let code = if has(&lower, &["certificate", "notvalidforname", "unknownissuer", "invalid peer", "handshake"]) {
        ErrorCode::Blocked
    } else if e.is_timeout() || e.is_connect() || e.is_request() || e.is_body() || e.is_decode() {
        match classify_code(&chain, &url) {
            ErrorCode::Unknown => ErrorCode::Network,
            c => c,
        }
    } else {
        classify_code(&chain, &url)
    };
    let (message, brief) = if code == ErrorCode::Unknown { (clean_line(&chain), None) } else { msg(code, &url, &lower) };
    let mut f = Failure::new(code, message, chain);
    f.brief = brief;
    f
}

// ------------------------------------------------------------------ tests

#[cfg(test)]
mod tests {
    use super::*;
    const YT: &str = "https://www.youtube.com/watch?v=dQw4w9WgXcQ";

    fn code(t: &str, url: &str) -> ErrorCode {
        classify(t, url).code
    }

    #[test]
    fn codes_roundtrip() {
        for c in ALL_CODES {
            assert_eq!(ErrorCode::parse(c.as_str()), Some(c));
            assert_eq!(serde_json::to_value(c).unwrap(), c.as_str());
            assert!(!c.action().is_empty() && !c.next_step().is_empty());
        }
        assert_eq!(ALL_CODES.len(), 15);
    }

    #[test]
    fn need_login() {
        let age = "ERROR: [youtube] 6kLq3WMV1nU: Sign in to confirm your age. This video may be inappropriate for some users. Use --cookies-from-browser or --cookies for the authentication. See  https://github.com/yt-dlp/yt-dlp/wiki/FAQ#how-do-i-pass-cookies-to-yt-dlp  for how to manually pass cookies. Also see  https://github.com/yt-dlp/yt-dlp/wiki/Extractors#exporting-youtube-cookies  for tips on effectively exporting YouTube cookies";
        let f = classify(age, YT);
        assert_eq!(f.code, ErrorCode::NeedLogin);
 assert!(f.message.contains("age-restricted") && f.message.contains("YouTube"), "{}", f.message);
        assert_eq!(f.code.action(), "login");
        let private = "ERROR: [youtube] abcdefghijk: Private video. Sign in if you've been granted access to this video. Use --cookies-from-browser or --cookies for the authentication. See  https://github.com/yt-dlp/yt-dlp/wiki/FAQ#how-do-i-pass-cookies-to-yt-dlp  for how to manually pass cookies";
 assert_eq!(classify(private, YT).message, "This is a private video. You need to sign in to an account that has access");
        let nsfw = "ERROR: [twitter] 1712345678901234567: NSFW tweet requires authentication. Use --cookies, --cookies-from-browser, --username and --password, --netrc-cmd, or --netrc (twitter) to provide account credentials. See  https://github.com/yt-dlp/yt-dlp/wiki/FAQ#how-do-i-pass-cookies-to-yt-dlp  for how to manually pass cookies";
        let f = classify(nsfw, "https://x.com/a/status/1712345678901234567");
 assert_eq!((f.code, f.message.as_str()), (ErrorCode::NeedLogin, "You need to sign in to X to watch this video"));
        let ig = "ERROR: [Instagram] C9xYzAbCdEf: Requested content is not available, rate-limit reached or login required. Use --cookies, --cookies-from-browser, --username and --password, --netrc-cmd, or --netrc (instagram) to provide account credentials. See  https://github.com/yt-dlp/yt-dlp/wiki/FAQ#how-do-i-pass-cookies-to-yt-dlp  for how to manually pass cookies";
        assert_eq!(code(ig, "https://www.instagram.com/p/C9xYzAbCdEf/"), ErrorCode::NeedLogin);
        let members = "ERROR: [youtube] abcdefghijk: Join this channel to get access to members-only content like this video, and other exclusive perks.";
 assert_eq!(classify(members, YT).message, "This is a members-only video. You need to sign in to an account with a membership");
        let bili = "ERROR: [BiliBili] BV1GJ411x7h7: This video is only available for registered users with the appropriate subscription. Use --cookies-from-browser or --cookies for the authentication. See  https://github.com/yt-dlp/yt-dlp/wiki/FAQ#how-do-i-pass-cookies-to-yt-dlp  for how to manually pass cookies";
        let f = classify(bili, "https://www.bilibili.com/video/BV1GJ411x7h7");
 assert_eq!((f.code, f.message.as_str()), (ErrorCode::NeedLogin, "You need to sign in to Bilibili to watch this video"));
 assert_eq!(classify("ERROR: [Douyin] 1: Login required", "https://www.douyin.com/video/1").message, "You need to sign in to Douyin to watch this video");
        let vimeo_pw = "ERROR: [vimeo] 123456: This video is protected by a password, use the --video-password option";
 assert_eq!(classify(vimeo_pw, "https://vimeo.com/123456").message, "This video is password-protected");
 // aria2 401
        let a = classify_aria2(Some(24), "Exception: [AbstractCommand.cc:351] errorCode=24 URI=https://a.com/x.mp4\n  -> [HttpSkipResponseCommand.cc:219] errorCode=24 Authorization failed.", "https://a.com/x.mp4");
        assert_eq!(a.code, ErrorCode::NeedLogin);
        assert_eq!(http_status(401, "https://a.com/x.m3u8").code, ErrorCode::NeedLogin);
    }

    #[test]
    fn need_verify() {
        let bot = "ERROR: [youtube] dQw4w9WgXcQ: Sign in to confirm you\u{2019}re not a bot. Use --cookies-from-browser or --cookies for the authentication. See  https://github.com/yt-dlp/yt-dlp/wiki/FAQ#how-do-i-pass-cookies-to-yt-dlp  for how to manually pass cookies. Also see  https://github.com/yt-dlp/yt-dlp/wiki/Extractors#exporting-youtube-cookies  for tips on effectively exporting YouTube cookies";
        let f = classify(bot, YT);
 assert_eq!((f.code, f.message.as_str(), f.code.action()), (ErrorCode::NeedVerify, "YouTube wants to confirm you're not a bot", "verify"));
        let douyin = "ERROR: [Douyin] 7451234567890123456: Fresh cookies (not necessarily logged in) are needed";
        let f = classify(douyin, "https://www.douyin.com/video/7451234567890123456");
        assert_eq!(f.code, ErrorCode::NeedVerify);
 assert!(f.message.contains("Douyin"));
        let cf = "ERROR: [generic] Got HTTP Error 403 caused by Cloudflare anti-bot challenge; try again with  --extractor-args \"generic:impersonate\"";
        assert_eq!(code(cf, "https://example.com/watch/1"), ErrorCode::NeedVerify);
        let captcha = "ERROR: [youtube] abcdefghijk: This video is unavailable. YouTube is requiring a captcha challenge before playback";
        assert_eq!(code(captcha, YT), ErrorCode::NeedVerify);
 // 403(YouTube PO Token )
        let dl403 = "ERROR: unable to download video data: HTTP Error 403: Forbidden";
        assert_eq!(code(dl403, YT), ErrorCode::NeedVerify);
        assert_eq!(http_status(403, "https://cdn.example.com/a.mp4").code, ErrorCode::NeedVerify);
        let a = classify_aria2(Some(22), "Exception: [AbstractCommand.cc:351] errorCode=22 URI=https://cdn.a.com/x.mp4\n  -> [HttpSkipResponseCommand.cc:219] errorCode=22 The response status is not successful. status=403", "https://cdn.a.com/x.mp4");
        assert_eq!(a.code, ErrorCode::NeedVerify);
    }

    #[test]
    fn drm() {
        let yt = "ERROR: [youtube] abcdefghijk: This video is DRM protected";
        let f = classify(yt, YT);
 assert_eq!((f.code, f.message.as_str(), f.code.action()), (ErrorCode::Drm, "This video is copy-protected (DRM). NexusVL can't download it", "none"));
        let known = "ERROR: The requested site is known to use DRM protection. It will NOT be supported.\n       Please DO NOT open an issue, unless you have evidence that the video is not DRM protected";
        assert_eq!(code(known, "https://www.netflix.com/watch/80100172"), ErrorCode::Drm);
 assert_eq!(code(" SAMPLE-AES( DRM )", "https://a.com/x.m3u8"), ErrorCode::Drm);
    }

    #[test]
    fn geo() {
        let yt = "ERROR: [youtube] abcdefghijk: The uploader has not made this video available in your country";
        assert_eq!(code(yt, YT), ErrorCode::Geo);
        let generic = "ERROR: [BiliBiliBangumi] ep123: This video is not available from your location due to geo restriction. You might want to use a VPN or a proxy server (with --proxy) to workaround.";
        let f = classify(generic, "https://www.bilibili.com/bangumi/play/ep123");
 assert_eq!((f.code, f.message.as_str(), f.code.action()), (ErrorCode::Geo, "This video isn't available in your region", "retry"));
        assert_eq!(http_status(451, "https://a.com/v").code, ErrorCode::Geo);
 // (2026-11-23, ): B 
        let bili = "ERROR: [BiliBili] 1GJ411x7h7: This video may be deleted or geo-restricted. You might want to try a VPN or a proxy server (with --proxy)";
        let f = classify(bili, "https://www.bilibili.com/video/BV1GJ411x7h7");
 assert_eq!((f.code, f.message.as_str()), (ErrorCode::Geo, "This video may have been deleted, or it isn't available in your region"));
    }

    #[test]
    fn blocked() {
 // : Vimeo , 
        let vimeo = "ERROR: [vimeo] 1084537: Unable to download webpage: [SSL: CERTIFICATE_VERIFY_FAILED] certificate verify failed: Hostname mismatch, certificate is not valid for 'vimeo.com'. (_ssl.c:1010) (caused by CertificateVerifyError(\"[SSL: CERTIFICATE_VERIFY_FAILED] certificate verify failed: Hostname mismatch, certificate is not valid for 'vimeo.com'. (_ssl.c:1010)\"))";
        let f = classify(vimeo, "https://vimeo.com/1084537");
 // : blocked, cert, 
 let cert_msg = "This site’s certificate has a problem (expired, revoked, or the network is intercepting the connection), so NexusVL didn’t connect, to keep you safe";
 assert_eq!((f.code, f.message.as_str(), f.reason.as_deref(), f.brief.as_deref(), f.code.action()), (ErrorCode::Blocked, cert_msg, Some("cert"), Some("This site’s certificate has a problem"), "retry"));
        assert_eq!(f.to_json()["reason"], "cert");
 // , , , (rustls, Apple, Python )
        for raw in [
            "error sending request for url (https://self-signed.badssl.com/a.mp4): client error (Connect): invalid peer certificate: UnknownIssuer",
            "error sending request for url (https://revoked-isrgrootx1.letsencrypt.org/a.mp4): client error (Connect): invalid peer certificate: Revoked",
            "error sending request for url (https://expired.badssl.com/a.mp4): client error (Connect): invalid peer certificate: Expired",
            "client error (Connect): invalid peer certificate: Other(OtherError(\"“*.badssl.com” certificate is not trusted: -67843\"))",
            "ERROR: [generic] Unable to download webpage: [SSL: CERTIFICATE_VERIFY_FAILED] certificate verify failed: certificate has expired (_ssl.c:1010)",
        ] {
            let f = classify(raw, "https://example.com/a.mp4");
            assert_eq!((f.code, f.reason.as_deref(), f.message.as_str()), (ErrorCode::Blocked, Some("cert"), cert_msg), "{raw}");
        }
 // , reason
        let f = classify("ERROR: [generic] Unable to download webpage: [SSL: TLSV1_ALERT_ACCESS_DENIED] tlsv1 alert access denied (_ssl.c:1010)", "https://example.com/v");
        assert_eq!((f.code, f.reason.as_deref()), (ErrorCode::Blocked, None));
        let curl = "ERROR: [vimeo] 1084537: Unable to download webpage: (60) SSL: no alternative certificate subject name matches target host name 'vimeo.com'";
        assert_eq!(code(curl, "https://vimeo.com/1084537"), ErrorCode::Blocked);
        let rustls = "error sending request for url (https://vimeo.com/1084537): client error (Connect): invalid peer certificate: NotValidForName";
        assert_eq!(code(rustls, "https://vimeo.com/1084537"), ErrorCode::Blocked);
 // : aria2 TLS 
        let a = classify_aria2(Some(1), "Exception: [AbstractCommand.cc:351] errorCode=1 URI=https://nonexistent.nexusvl-test.invalid/a.mp4\n  -> [SocketCore.cc:1022] errorCode=1 SSL/TLS handshake failure: protocol error", "https://nonexistent.nexusvl-test.invalid/a.mp4");
 assert_eq!((a.code, a.reason.as_deref(), a.message.as_str()), (ErrorCode::Blocked, None, "Your network blocked the connection. Check your proxy settings"));
    }

    #[test]
    fn unavailable() {
        let removed = "ERROR: [youtube] abcdefghijk: Video unavailable. This video has been removed by the uploader";
        let f = classify(removed, YT);
 assert_eq!((f.code, f.message.as_str(), f.code.action()), (ErrorCode::Unavailable, "The video was deleted or doesn't exist", "none"));
        let term = "ERROR: [youtube] abcdefghijk: Video unavailable. This video is no longer available because the YouTube account associated with this video has been terminated.";
        assert_eq!(code(term, YT), ErrorCode::Unavailable);
 // (2026-11-23): , 
        let f = classify("ERROR: [youtube] jfKfPfyJRdk: This live stream recording is not available.", YT);
 assert_eq!((f.code, f.message.as_str()), (ErrorCode::Unavailable, "This live stream wasn't recorded, or the recording was deleted"));
 // : YouTube A/B ( oEmbed)
        assert_eq!(code("ERROR: [youtube] mC73amqYFpQ: This video is not available", YT), ErrorCode::Unavailable);
        let http404 = "ERROR: [generic] Unable to download webpage: HTTP Error 404: Not Found (caused by <HTTPError 404: Not Found>)";
        assert_eq!(code(http404, "https://example.com/gone"), ErrorCode::Unavailable);
 // : aria2 404 ( stdout)
        let a404 = "\n11/23 22:02:29 [ERROR] CUID#7 - Download aborted. URI=https://download.blender.org/nonexistent-nexusvl-test.mp4\nException: [AbstractCommand.cc:351] errorCode=3 URI=https://download.blender.org/nonexistent-nexusvl-test.mp4\n  -> [HttpSkipResponseCommand.cc:219] errorCode=3 Resource not found\n\naria2 will resume download if the transfer is restarted.\nIf there are any errors, then see the log file. See '-l' option in help/man page for details.";
        let f = classify_aria2(Some(3), a404, "https://download.blender.org/nonexistent-nexusvl-test.mp4");
        assert_eq!(f.code, ErrorCode::Unavailable);
        assert!(f.raw.contains("Resource not found"));
 assert_eq!(http_status(404, "https://a.com/x.mp4").message, "The file doesn't exist (404). The link may have expired");
    }

    #[test]
    fn unsupported() {
 // : 
        let wx = "ERROR: Unsupported URL: https://weixin.qq.com/sph/AdaU8QsrjC";
        let f = classify(wx, "https://weixin.qq.com/sph/AdaU8QsrjC");
 assert_eq!((f.code, f.message.as_str(), f.code.action()), (ErrorCode::Unsupported, "WeChat Channels isn't supported yet", "use_extension"));
        assert!(is_wechat_channels("https://weixin.qq.com/sph/AdaU8QsrjC"));
        assert!(is_wechat_channels("https://channels.weixin.qq.com/web/pages/feed?oid=1"));
        assert!(!is_wechat_channels("https://weixin.qq.com/"));
 assert_eq!(wechat_channels("https://weixin.qq.com/sph/x").message, "WeChat Channels isn't supported yet");
        let f = classify("ERROR: Unsupported URL: https://example.com/some/page", "https://example.com/some/page");
 assert_eq!((f.code, f.message.as_str()), (ErrorCode::Unsupported, "NexusVL doesn't recognize this site yet. You can download it on the web page with the browser extension"));
    }

    #[test]
    fn no_media() {
        let tweet = "ERROR: [twitter] 1712345678901234567: No video could be found in this tweet";
        let f = classify(tweet, "https://x.com/a/status/1712345678901234567");
 assert_eq!((f.code, f.message.as_str(), f.code.action()), (ErrorCode::NoMedia, "There's no video or audio on this page", "none"));
 // Instagram : , ()
        let f = classify("ERROR: [Instagram] C9xYzAbCdEf: There is no video in this post", "https://www.instagram.com/p/C9xYzAbCdEf/");
        assert_eq!((f.code, f.message.as_str(), f.code.action()), (ErrorCode::Unsupported, IMAGE_POST, "use_extension"));
        assert_eq!(code("ERROR: [generic] index: No video formats found!", "https://example.com/index"), ErrorCode::NoMedia);
 // Unsupported URL: 
        assert_eq!(code("ERROR: Unsupported URL: https://www.youtube.com/about", "https://www.youtube.com/about"), ErrorCode::NoMedia);
 assert_eq!(code("ERROR: [generic] index: No video formats found!", "https://a.com/x.m3u8"), ErrorCode::NoMedia);
    }

    #[test]
    fn live() {
        let f = classify("ERROR: [youtube] abcdefghijk: This live event will begin in 3 hours.", YT);
 assert_eq!((f.code, f.message.as_str(), f.code.action()), (ErrorCode::LiveUpcoming, "The live stream starts in about 3 hours", "wait_live"));
 assert_eq!(classify("ERROR: [youtube] abcdefghijk: Premieres in 2 days", YT).message, "The premiere starts in about 2 days");
 assert_eq!(classify("ERROR: [youtube] abcdefghijk: This live event will begin in a few moments.", YT).message, "The live stream starts soon");
        assert_eq!(code("ERROR: [twitch:stream] somechannel: The channel is not currently live", "https://www.twitch.tv/somechannel"), ErrorCode::LiveUpcoming);
 let f = classify("This live event is currently live", "https://a.com/live.m3u8");
        assert_eq!((f.code, f.code.action()), (ErrorCode::Live, "record_live"));
 assert!(!live_at_text(crate::util::now_ms() + 3_600_000).is_empty());
    }

    #[test]
    fn rate_limited() {
        let yt = "ERROR: [youtube] abcdefghijk: This content isn't available, try again later. The current session has been rate-limited by YouTube for up to an hour. It is recommended to use `-t sleep` to add a delay between video requests to avoid exceeding the rate limit. For more information, refer to  https://github.com/yt-dlp/yt-dlp/wiki/Extractors#this-content-isnt-available-try-again-later";
        let f = classify(yt, YT);
 assert_eq!((f.code, f.message.as_str(), f.code.action()), (ErrorCode::RateLimited, "The site asked us to slow down. Retrying automatically in a while", "auto_retry"));
        let tt = "ERROR: [TikTok] 7300000000000000000: Unable to download webpage: HTTP Error 429: Too Many Requests (caused by <HTTPError 429: Too Many Requests>)";
        assert_eq!(code(tt, "https://www.tiktok.com/@a/video/7300000000000000000"), ErrorCode::RateLimited);
        assert_eq!(http_status(429, "https://a.com").code, ErrorCode::RateLimited);
    }

    #[test]
    fn network() {
        let dns = "ERROR: [youtube] abcdefghijk: Unable to download API page: <urlopen error [Errno 8] nodename nor servname provided, or not known> (caused by TransportError('<urlopen error [Errno 8] nodename nor servname provided, or not known>'))";
        let f = classify(dns, YT);
 assert_eq!((f.code, f.message.as_str(), f.code.action()), (ErrorCode::Network, "The network is unstable. Couldn't connect to the site", "retry"));
 assert_eq!(classify("ERROR: unable to download video data: The read operation timed out", YT).message, "The network is unstable. The connection timed out");
        assert_eq!(code("ERROR: [download] Got error: 1048576 bytes read, 2097152 more expected. Giving up after 10 retries", YT), ErrorCode::Network);
        assert_eq!(classify_aria2(Some(2), "Exception: [AbstractCommand.cc:351] errorCode=2 URI=https://a.com/x.mp4\n  -> [AbstractCommand.cc:405] errorCode=2 Timeout.", "https://a.com/x.mp4").code, ErrorCode::Network);
        assert_eq!(classify_aria2(Some(19), "errorCode=19 Name resolution for a.example failed:nodename nor servname provided, or not known", "https://a.example/x.mp4").code, ErrorCode::Network);
        let f = http_status(503, "https://a.com/x.m3u8");
 assert_eq!((f.code, f.message.as_str()), (ErrorCode::Network, "The site is having problems right now (HTTP 503). Try again in a little while"));
 assert_eq!(code("Segment 3 download timed out (no data received for 30 seconds)", "https://a.com/x.m3u8"), ErrorCode::Network);
    }

    #[test]
    fn disk() {
        let f = classify("ERROR: unable to write data: [Errno 28] No space left on device", YT);
 assert_eq!((f.code, f.message.as_str(), f.code.action()), (ErrorCode::Disk, "Not enough disk space at the save location", "change_dir"));
        let perm = "ERROR: unable to open for writing: [Errno 13] Permission denied: '/Volumes/Backup/NexusVL/video.f137.mp4.part'";
 assert_eq!(classify(perm, YT).message, "Can't write to the save location (permission denied)");
        assert_eq!(code("ERROR: unable to create directory [Errno 30] Read-only file system: '/Volumes/RO/NexusVL'", YT), ErrorCode::Disk);
 // : aria2 
        let a = classify_aria2(Some(18), "  -> [util.cc:1951] errNum=1 errorCode=18 Failed to make the directory /System/x, cause: Operation not permitted", "https://a.com/x.mp4");
 assert_eq!((a.code, a.message.as_str()), (ErrorCode::Disk, "Can't write to the save location (permission denied)"));
 assert_eq!(classify_aria2(Some(9), "errorCode=9 There is not enough disk space available.", "https://a.com/x.mp4").message, "Not enough disk space at the save location");
        let ff = classify_ffmpeg("[out#0/mp4 @ 0x600000c8c000] Error opening output /Volumes/RO/x.mp4: Permission denied\nError opening output file /Volumes/RO/x.mp4.", "");
        assert_eq!(ff.code, ErrorCode::Disk);
        let io = std::io::Error::from_raw_os_error(28);
 assert_eq!(from_io(&io).unwrap().message, "Not enough disk space at the save location");
        assert_eq!(from_io(&std::io::Error::from_raw_os_error(13)).unwrap().code, ErrorCode::Disk);
        assert!(from_io(&std::io::Error::from_raw_os_error(2)).is_none());
    }

    #[test]
    fn tool() {
 let f = classify(" yt-dlp, NexusVL", YT);
 assert_eq!((f.code, f.message.as_str(), f.code.action()), (ErrorCode::Tool, "Something's wrong with a download component (can't find yt-dlp)", "repair"));
        let pyi = "[PYI-48211:ERROR] Failed to load Python shared library '/Users/a/engines/yt-dlp/2026.10.26/_internal/Python': dlopen(...): tried: '...' (code signature invalid)";
        assert_eq!(code(pyi, YT), ErrorCode::Tool);
        let tb = "Traceback (most recent call last):\n  File \"yt_dlp/__main__.py\", line 17, in <module>\nImportError: cannot import name 'main' from 'yt_dlp'";
        assert_eq!(code(tb, YT), ErrorCode::Tool);
        let old = "Usage: yt-dlp [OPTIONS] URL [URL...]\n\nyt-dlp: error: no such option: --js-runtimes";
 assert!(classify(old, YT).message.contains("too old"));
        let nojs = "WARNING: [youtube] No supported JavaScript runtime could be found. Only deno is enabled by default; to use another runtime add  --js-runtimes RUNTIME[:PATH]  to your command/config. YouTube extraction without a JS runtime has been deprecated, and some formats may be missing. See  https://github.com/yt-dlp/yt-dlp/wiki/EJS  for details on installing one\nERROR: [youtube] mC73amqYFpQ: This video is not available";
        let f = classify(nojs, YT);
 assert_eq!((f.code, f.message.as_str()), (ErrorCode::Tool, "Something's wrong with a download component (no JS runtime)"));
        assert_eq!(code("ERROR: Postprocessing: ffprobe and ffmpeg not found. Please install or provide the path using --ffmpeg-location", YT), ErrorCode::Tool);
 // : yt-dlp(2026.08.19)+ deno YouTube , deno 
        let old = "WARNING: [youtube] [jsc:deno] Error solving n challenge: \u{1b}[0m\u{1b}[1mTypeError\u{1b}[0m: x is not a function\nWARNING: [youtube] M7XYiGAYKJ4: n challenge solving failed: Some formats may be missing. Ensure you have a supported JavaScript runtime and challenge solver script distribution installed.\nERROR: [youtube] M7XYiGAYKJ4: Requested format is not available. Use --list-formats for a list of available formats";
        let f = classify(old, YT);
 assert_eq!((f.code, f.message.as_str()), (ErrorCode::Tool, "The download engine can't get past YouTube's verification. It may need an update"));
        assert!(!f.raw.contains('\u{1b}'));
    }

    #[test]
    fn unknown() {
        let t = "ERROR: [someextractor] 1234567890: Something unexpected happened here; please report this issue on  https://github.com/yt-dlp/yt-dlp/issues?q= , filling out the appropriate issue template. Confirm you are on the latest version using  yt-dlp -U";
        let f = classify(t, "https://www.example.com/watch/?v=1234567890");
        assert_eq!((f.code, f.code.action()), (ErrorCode::Unknown, "copy_error"));
        assert!(f.message.contains("Something unexpected happened here"));
        assert!(f.raw.contains("please report this issue"));
        assert!(f.code.engine_fault() && f.code.transient());
    }

    #[test]
    fn error_code_retry_and_engine_fault_flags() {
        assert!(ErrorCode::Tool.engine_fault());
        assert!(!ErrorCode::Tool.transient());
        assert!(ErrorCode::Unknown.engine_fault());
        assert!(ErrorCode::Unknown.transient());
    }

    #[test]
    fn warnings_dont_mislead() {
 // WARNING cookies, 
        let t = "WARNING: [youtube] Use --cookies-from-browser or --cookies for the authentication\nERROR: [youtube] abcdefghijk: Unable to download API page: The read operation timed out";
        assert_eq!(code(t, YT), ErrorCode::Network);
    }

    #[test]
    fn anyhow_chain() {
 let f = Failure::new(ErrorCode::Geo, "This video isn\'t available in your region", "x");
 let e = anyhow::Error::new(f.clone()).context("wrap");
        assert_eq!(from_anyhow(&e, YT), f);
        let t = anyhow::Error::new(Tagged { tag: "DOWNLOAD_FAILED".into(), failure: f.clone() });
 assert_eq!(t.to_string(), "DOWNLOAD_FAILED: This video isn't available in your region");
        assert_eq!(failure_in(&t), Some(&f));
 let io = anyhow::Error::new(std::io::Error::from_raw_os_error(28)).context("");
        assert_eq!(from_anyhow(&io, YT).code, ErrorCode::Disk);
 let plain = anyhow::anyhow!("This is a live stream");
        assert_eq!(from_anyhow(&plain, "https://a.com/l.m3u8").code, ErrorCode::Live);
        let j = f.to_json();
        assert_eq!((j["code"].as_str(), j["action"].as_str()), (Some("geo"), Some("retry")));
    }

 /// (2026-11-24): ""( docs/DESIGN.md 4.2 )
    #[test]
    fn round1_engine_lag() {
        const REPORT: &str = "; please report this issue on  https://github.com/yt-dlp/yt-dlp/issues?q= , filling out the appropriate issue template. Confirm you are on the latest version using  yt-dlp -U";
        let lag = |raw: String, url: &str| {
            let f = classify(&raw, url);
            assert_eq!((f.code, f.code.action()), (ErrorCode::Unsupported, "use_extension"), "{url}: {raw}");
 assert!(f.message.starts_with("The download engine can't read this site right now") || f.message.starts_with("The site rejected the download engine's request"), "{url}: {}", f.message);
            assert!(is_engine_lag(&f), "{url}");
            f
        };
 // abc-4d0df2, acfun-d6f18a, naver-2bf105, pbs-9c30da: KeyError
        lag(format!("ERROR: LE1601V001S00: An extractor error has occurred. (caused by KeyError('playlist')){REPORT}"), "https://iview.abc.net.au/video/LE1601V001S00");
        lag(format!("ERROR: aa6145863: An extractor error has occurred. (caused by KeyError('currentVideoInfo')){REPORT}"), "https://www.acfun.cn/bangumi/aa6145863");
        lag(format!("ERROR: An extractor error has occurred. (caused by KeyError('title')){REPORT}"), "https://www.pbs.org/newshour/show/news-wrap-stocks-tumble-as-worries-about-ai-rattle-market");
 // bbc-217199, imdb-15318e, snapchat-29c9f5, tubitv-abbaee, udemy-7581c1, douyu-7bb3e9, likee-c15f63: Unable to extract
        lag(format!("ERROR: [bbc] w3ct8md0: Unable to extract playlist data{REPORT}"), "https://www.bbc.co.uk/sounds/play/w3ct8md0");
        lag(format!("ERROR: [imdb] 386512153: Unable to extract next.js data{REPORT}"), "https://www.imdb.com/video/vi386512153/");
        lag(format!("ERROR: [udemy:course] course: Unable to extract course id{REPORT}"), "https://www.udemy.com/course/the-complete-web-development-bootcamp/");
 // douyu-4fa83f: PhantomJS not found("not found")
        let f = lag("ERROR: [DouyuShow] Qyz171rONnBMBJj9: PhantomJS not found, Please download it from https://phantomjs.org/download.html".into(), "https://v.douyu.com/show/Qyz171rONnBMBJj9");
        assert_ne!(f.code, ErrorCode::Unavailable);
 // facebook-05f0e8, iqiyi-4fed90, youku-2b5ef5, mit-c423cc, nbcnews-83b364
        lag(format!("ERROR: [facebook] 2347929699321330: Cannot parse data{REPORT}"), "https://fb.watch/L4dqgbIK4A/");
        lag(format!("ERROR: [iqiyi] Can't find any video{REPORT}"), "https://www.iqiyi.com/v_1nj820ys5vg.html");
 lag(format!("ERROR: [youku] XNjU0NTk3OTUwMA: Youku server reported error -6004: , , , , {REPORT}"), "https://v.youku.com/v_show/id_XNjU0NTk3OTUwMA==.html");
        lag(format!("WARNING: [ocw.mit.edu] unable to extract WT.cg_s{REPORT}\nERROR: [ocw.mit.edu] Unable to find embedded YouTube video.{REPORT}"), "https://ocw.mit.edu/courses/18-06-linear-algebra-spring-2010/resources/lecture-1-the-geometry-of-linear-equations/");
        lag("ERROR: list index out of range".into(), "https://www.nbcnews.com/watch");
 // yahoo-3325aa: 404()
        let f = lag("ERROR: [yahoo] 150114985: Unable to download JSON metadata: HTTP Error 404: Not Found (caused by <HTTPError 404: Not Found>)".into(), "https://tw.tv.yahoo.com/newsforfanpage/x-150114985.html");
 assert!(f.message.contains("video may have been removed"), "{}", f.message);
 // pluto-208e3f, telemundo-cdf7c8, ndtv-d14cc4: yt-dlp , 404 / 403 
        let broken = "WARNING: The program functionality for this site has been marked as broken, and will probably not work.";
        lag(format!("{broken}\nERROR: [PlutoTV] 617d575eb25019001ab2caa1: Unable to download JSON metadata: HTTP Error 404: Not Found (caused by <HTTPError 404: Not Found>)"), "https://pluto.tv/us/on-demand/series/617d575eb25019001ab2caa1");
        lag(format!("{broken}\nERROR: [Telemundo] tmvo1324653: Unable to download webpage: HTTP Error 403: Forbidden (caused by <HTTPError 403: Forbidden>)"), "https://www.telemundo.com/shows/juego-de-villanos/juego-de-villanos/video/juegodevillanos-s01-1119-tmvo13246537");
        lag(format!("{broken}\nERROR: [Telemundo] tmvo1324747: Response data has no m3u header{REPORT}"), "https://www.telemundo.com/noticias/x-tmvo13247474");
 // meipai-a2f2b1: "unable to extract", 
        lag(format!("WARNING: [Meipai] unable to extract release date{REPORT}\nWARNING: [Meipai] unable to extract creator{REPORT}\nERROR: [Meipai] 581775227: No video formats found!{REPORT}"), "https://www.meipai.com/media/581775227");
 // khanacademy-ecf27f, dr-5c8cf5, medal-b81384, foxnews-54cdf5: 400()
        for (raw, u) in [
            ("ERROR: [khanacademy] math/x/v/why-we-do-the-same-thing-to-both-sides-simple-equations: Unable to download JSON metadata: HTTP Error 400: Bad Request (caused by <HTTPError 400: Bad Request>)", "https://www.khanacademy.org/math/x/v/why-we-do-the-same-thing-to-both-sides-simple-equations"),
            ("ERROR: [drtv] 00922604730: Unable to download JSON metadata: HTTP Error 400: Bad Request (caused by <HTTPError 400: Bad Request>)", "https://www.dr.dk/drtv/episode/x_634790"),
            ("ERROR: [MedalTV] nYiYMMGqugp5N9XW0: Unable to download JSON metadata: HTTP Error 400: Bad Request (caused by <HTTPError 400: Bad Request>)", "https://medal.tv/games/valorant/clips/nYiYMMGqugp5N9XW0"),
            ("ERROR: [foxnews] 1234567890123: Unable to download Akamai AMP feed: HTTP Error 400: Bad Request (caused by <HTTPError 400: Bad Request>)", "https://www.foxnews.com/video/1234567890123"),
        ] {
            let f = lag(raw.into(), u);
            assert!(f.message.contains("HTTP 400") && f.message.contains("sign-in"), "{}", f.message);
            assert_ne!(f.code, ErrorCode::Network);
        }
 // YouTube 400 
        assert_eq!(code("ERROR: [youtube] abcdefghijk: Unable to download API page: HTTP Error 400: Bad Request (caused by <HTTPError 400: Bad Request>)", YT), ErrorCode::Network);
 // : 404 ""
        assert_eq!(code("ERROR: [generic] Unable to download webpage: HTTP Error 404: Not Found (caused by <HTTPError 404: Not Found>)", "https://example.com/gone"), ErrorCode::Unavailable);
        assert!(!is_engine_lag(&classify("ERROR: Unsupported URL: https://example.com/a", "https://example.com/a")));
    }

 /// FIXES 2 : 
    #[test]
    fn round1_misc() {
        let c = |raw: &str, url: &str| classify(raw, url);
 // bandcamp-855f1f: 
        assert_eq!(c("ERROR: [Bandcamp:album] hellbound-hammered: Got client challenge webpage response with chrome-152:windows-10; please report this issue on  https://github.com/yt-dlp/yt-dlp/issues?q= ", "https://devilshour.bandcamp.com/album/hellbound-hammered").code, ErrorCode::NeedVerify);
        // ixigua-2cad08
        let f = c("ERROR: [Ixigua] 704807693762061979: Cookies (not necessarily logged in) are needed", "https://www.ixigua.com/7048076937620619790");
 assert_eq!((f.code, f.message.as_str()), (ErrorCode::NeedVerify, "Xigua Video needs you to confirm on the web page first (verification)"));
        // patreon-a22409
        let f = c("ERROR: [patreon] 160575377: You do not have access to this post", "https://www.patreon.com/koalagardens/posts/your-exclusive-160575377");
 assert_eq!((f.code, f.message.as_str()), (ErrorCode::NeedLogin, "You need to sign in to Patreon to watch this video"));
 // sina-4ccaf0: 418 , 
        let f = c("ERROR: [Sina] detail-inizrape8930495.d: Unable to download webpage: HTTP Error 418: I'm a teapot (caused by <HTTPError 418: I'm a teapot>)", "https://video.sina.com.cn/p/tech/2026-11-22/detail-inizrape8930495.d.html");
        assert_eq!((f.code, f.code.action()), (ErrorCode::Blocked, "retry"));
        assert!(f.message.contains("HTTP 418"), "{}", f.message);
 // tiktok-e3470b: , yt-dlp IP 
        let f = c("ERROR: [TikTok] 7000000000000000001: Your IP address is blocked from accessing this post", "https://www.tiktok.com/@tiktok/video/7000000000000000001");
 assert_eq!((f.code, f.message.as_str()), (ErrorCode::Geo, "This video may have been deleted, or TikTok won't show it on your current network"));
 // weverse-76bf2b: , 
        let f = c("ERROR: [Weverse] 2-177971127: Livestream has ended and downloadable VOD is not available", "https://weverse.io/weversezone/live/2-177971127");
 assert_eq!((f.code, f.message.as_str()), (ErrorCode::Unavailable, "This live stream wasn't recorded, or the recording was deleted"));
        // wistia-f09a5b
        assert_eq!(c("ERROR: [Wistia] sh7fpupwlt: Error while getting the playlist: True", "https://fast.wistia.net/embed/iframe/sh7fpupwlt").code, ErrorCode::Unavailable);
 // dailymotion-c34624: 
        assert_eq!(c("ERROR: [dailymotion] x8qckyq: dailymotion said: Konten pribadi.", "https://www.dailymotion.com/video/x8qckyq").code, ErrorCode::NeedLogin);
 // xiaohongshu-a50820: 
        let f = c("WARNING: [generic] Falling back on generic information extractor\nERROR: Unsupported URL: https://www.rednote.com/login?redirectPath=http%3A%2F%2Fwww.rednote.com%2Fdiscovery%2Fitem%2F6ae4810f000000002501c4bb", "https://xhslink.com/o/6m2K0LsSVOg");
 assert_eq!((f.code, f.message.as_str()), (ErrorCode::NeedLogin, "You need to sign in to RedNote to watch this video"));
 // xiaohongshu-a3612b: , (redirectPath=/explore): 
        let f = c("WARNING: [generic] Falling back on generic information extractor\nERROR: Unsupported URL: https://www.rednote.com/login?redirectPath=http%3A%2F%2Fwww.rednote.com%2Fexplore%3FexSource%3Dnull", "https://xhslink.com/o/7v4dOqrL30K");
 assert_eq!((f.code, f.message.as_str()), (ErrorCode::Unavailable, "This share link has expired (it only opens the site's home page)"));
 // xiaohongshu-d5ec1c: 404 
        let f = c("WARNING: [generic] Falling back on generic information extractor\nERROR: Unsupported URL: https://www.rednote.com/404?source=/404/sec_hYbDwotg?redirectPath=x&error_code=300031", "https://xhslink.com/o/1WiQ1QI6Uc0");
        assert_eq!(f.code, ErrorCode::Unavailable);
 // flickr-467d16: 
        let f = c("ERROR: [Flickr] 55666900499: not a video", "https://www.flickr.com/photos/stillinthestream/55666900499/");
        assert_eq!((f.code, f.message.as_str()), (ErrorCode::Unsupported, IMAGE_POST));
 // 400, 418
        assert_eq!(http_status(400, "https://cdn.example.com/a.mp4?sig=old").code, ErrorCode::Unavailable);
        assert_eq!(http_status(418, "https://cdn.example.com/a.mp4").code, ErrorCode::Blocked);
 assert_eq!(http_status(410, "https://cdn.example.com/a.mp4").message, "The file doesn't exist (410). The link may have expired");
    }

 /// FIXES 3 : yt-dlp , ""
    #[test]
    fn round1_unsupported_sites() {
        let generic = |landed: &str| format!("WARNING: [generic] Falling back on generic information extractor\nERROR: Unsupported URL: {landed}");
 // kuaishou-2395ba, kuaishou-4b34e9, threads-12420a, douyin-af74d1
        let f = classify(&generic("https://www.kuaishou.com/short-video/3xbfsf6nje489hy"), "https://www.kuaishou.com/short-video/3xbfsf6nje489hy");
 assert_eq!((f.code, f.message.as_str()), (ErrorCode::Unsupported, "The download engine doesn't support this kind of Kuaishou link yet. You can download it on the web page with the browser extension"));
        let f = classify(&generic("https://www.threads.com/@nasa/post/Df-IxZ8AgOO"), "https://www.threads.net/@nasa/post/Df-IxZ8AgOO");
 assert_eq!((f.code, f.message.as_str()), (ErrorCode::Unsupported, "The download engine doesn't support this kind of Threads link yet. You can download it on the web page with the browser extension"));
        assert_eq!(classify(&generic("https://live.douyin.com/747833069881"), "https://live.douyin.com/747833069881").code, ErrorCode::Unsupported);
 // douyin-a77b88, tiktok-137d07: 
        for u in ["https://www.douyin.com/note/7657170973843024753", "https://www.tiktok.com/@nasa/photo/7701866987609197837"] {
            let f = classify(&generic(u), u);
            assert_eq!((f.code, f.message.as_str()), (ErrorCode::Unsupported, IMAGE_POST), "{u}");
        }
 // douyin-860a38: ()
        let f = classify(&generic("https://www.douyin.com/"), "https://v.douyin.com/dqv3dv/");
        assert_eq!(f.code, ErrorCode::Unavailable);
 // , Unsupported URL: 
        assert_eq!(code("ERROR: Unsupported URL: https://www.youtube.com/about", "https://www.youtube.com/about"), ErrorCode::NoMedia);
        assert_eq!(code(&generic("https://www.youtube.com/about"), "https://www.youtube.com/about"), ErrorCode::NoMedia);
 // ("" 13 )
        for u in ["https://500px.com/photo/rypjyDXi64Q", "https://www.pixiv.net/artworks/152301042", "https://www.pexels.com/photo/x-40120200/", "https://dribbble.com/shots/27904373-Airduct-Logo"] {
            assert_eq!(classify(&generic(u), u).message, IMAGE_POST, "{u}");
        }
        assert_eq!(classify("ERROR: [9gag] arWvBbd: The given url does not contain a video", "https://9gag.com/gag/arWvBbd").message, IMAGE_POST);
        assert_eq!(classify("ERROR: [XiaoHongShu] 6b0336bd000000001b01ff7f: No video formats found!; please report this issue on  https://github.com/yt-dlp/yt-dlp/issues?q= ", "https://www.xiaohongshu.com/explore/6b0336bd000000001b01ff7f").message, IMAGE_POST);
        assert_eq!(classify("playlist has no entries", "https://imgur.com/gallery/3ly5zsL").message, IMAGE_POST);
    }

 /// FIXES 4 : , 
    #[test]
    fn round1_geo_and_upcoming() {
        let c = |raw: &str, url: &str| classify(raw, url).code;
        assert_eq!(c("ERROR: [bbc.co.uk] m0034qtv: bbc.co.uk returned error: geolocation", "https://www.bbc.co.uk/iplayer/episode/m0034qtv/eastenders-23112026"), ErrorCode::Geo);
        assert_eq!(c("ERROR: [NRK] KMTE30004526: NRK said: Ikke tilgjengelig utenfor Norge", "https://tv.nrk.no/serie/a-laget/sesong/3/episode/KMTE30004526"), ErrorCode::Geo);
        let srgssr = "ERROR: [SRGSSR] 4128cf0a-c704-3be2-ad9d-674c63dc19d7: For legal reasons, this video is only available in Switzerland.\nThis video is available in Switzerland.\nYou might want to use a VPN or a proxy server (with --proxy) to workaround.";
        let f = classify(srgssr, "https://www.rts.ch/play/tv/film/video/emilia-perez");
 assert_eq!((f.code, f.message.as_str()), (ErrorCode::Geo, "This video isn't available in your region"));
 // svtplay-901a25: 403 , ERROR 
        let svt = "WARNING: [svt:play] jmyWdJZ: Failed to download m3u8 information: HTTP Error 403: Forbidden\nWARNING: [svt:play] jmyWdJZ: Failed to download MPD manifest: HTTP Error 403: Forbidden\nERROR: [svt:play] KZm2Pad: This video is only available in Sweden\nThis video is available in Sweden.\nYou might want to use a VPN or a proxy server (with --proxy) to workaround.";
        assert_eq!(c(svt, "https://www.svtplay.se/video/KZm2Pad/det-grona-flyget"), ErrorCode::Geo);
 assert_eq!(c("ERROR: [TVer] epoziaoibh: REQUEST_FAILED: 163: this operation is not supported. ; please report this issue on https://github.com/yt-dlp/yt-dlp/issues?q= ", "https://tver.jp/episodes/epoziaoibh"), ErrorCode::Geo);
 // App 
        assert_ne!(c("ERROR: [x] 1: This video is only available in the app", "https://example.com/v/1"), ErrorCode::Geo);
 // 
        assert_eq!(c("ERROR: [gem.cbc.ca:live] 48589: This livestream has not yet started", "https://gem.cbc.ca/live-event/48589"), ErrorCode::LiveUpcoming);
        assert_eq!(c("ERROR: [dailymotion] x8ge5un: dailymotion said: Saluran offline.", "https://www.dailymotion.com/video/x8ge5un"), ErrorCode::LiveUpcoming);
        let f = classify("ERROR: [NRK] NNFA56112426: NRK said: Kommer i morgen kl. 18:00", "https://tv.nrk.no/serie/dagsnytt-atten-tv/sesong/202611/episode/NNFA56112426");
 assert_eq!((f.code, f.message.as_str(), f.code.action()), (ErrorCode::LiveUpcoming, "This episode isn't out yet (tomorrow at 18:00 Norway time)", "wait_live"));
 // 403(ZDF ): 
        let f = classify("ERROR: unable to download video data: HTTP Error 403: Forbidden", "https://www.zdf.de/video/serien/das-traumschiff-104/vietnam-phu-quoc-102");
        assert_eq!(f.code, ErrorCode::Geo);
 assert!(!f.message.contains("verification"), "{}", f.message);
    }

 /// ffmpeg 8 HTTP (britishpathe-972a0d : code 8, 429)
    #[test]
    fn ffmpeg_http_error() {
        let f = classify("WARNING: The video format is unknown and cannot be downloaded by ffmpeg. Explicitly set the extension in the filename to attempt download in that format\nERROR: ffmpeg exited with code 8", "https://www.britishpathe.com/asset/187203/");
        assert_eq!((f.code, f.code.action()), (ErrorCode::Network, "retry"));
 assert!(f.message.contains("HTTP "), "{}", f.message);
 // 183()
        assert_eq!(code("WARNING: The video format is unknown and cannot be downloaded by ffmpeg.\nERROR: ffmpeg exited with code 183", "https://www.rfc-editor.org/rfc/rfc9110.pdf"), ErrorCode::NoMedia);
    }

 /// FIXES 6 : 
    #[test]
    fn round1_not_media() {
        let f = classify("WARNING: The video format is unknown and cannot be downloaded by ffmpeg. Explicitly set the extension in the filename to attempt download in that format\nERROR: ffmpeg exited with code 183", "https://www.rfc-editor.org/rfc/rfc9110.pdf");
        assert_eq!(f.code, ErrorCode::NoMedia);
        let f = classify("ERROR: Postprocessing: Error opening input files: Invalid data found when processing input", "https://example.com/x");
        assert_eq!((f.code, f.message.as_str()), (ErrorCode::NoMedia, "What was downloaded isn't video or audio. It may be a web page or another kind of file"));
        let ff = classify_ffmpeg("[in#0 @ 0x14c0041b0] EBML header parsing failed\n[in#0 @ 0x14c004080] Error opening input: Invalid data found when processing input\nError opening input file https://commons.wikimedia.org/wiki/File:Shila_Waterfall_in_Zanaskar.webm.\nError opening input files: Invalid data found when processing input", "https://commons.wikimedia.org/wiki/File:Shila_Waterfall_in_Zanaskar.webm");
        assert_eq!(ff.code, ErrorCode::NoMedia);
    }

 /// : Odysee WARNING 429, ERROR 
    #[test]
    fn warning_429_then_no_formats() {
        let t = "WARNING: [lbry] @videogamescores#d/2021-Vocal-Track-of-the-Year#a: Unable to download webpage: HTTP Error 429: Too Many Requests\nERROR: [lbry] ac9a87a4c08f15c70cd47cdbaa5d89b0d68395d0: No video formats found!; please report this issue on  https://github.com/yt-dlp/yt-dlp/issues?q= ";
        let f = classify(t, "https://odysee.com/@videogamescores:d/2021-Vocal-Track-of-the-Year:a");
        assert_eq!((f.code, f.code.action()), (ErrorCode::RateLimited, "auto_retry"));
 // 429 
        assert_eq!(code("ERROR: [generic] index: No video formats found!", "https://example.com/index"), ErrorCode::NoMedia);
    }

 /// ERROR , WARNING 
    #[test]
    fn focus_keeps_continuation_lines() {
        let t = "WARNING: [x] cookies maybe\nERROR: [x] 1: For legal reasons\nThis video is available in Norway.\nYou might want to use a VPN or a proxy server (with --proxy) to workaround.\n[download] something else";
        let f = focus(t);
        assert!(f.contains("use a vpn") && !f.contains("cookies maybe") && !f.contains("something else"), "{f}");
    }

    #[test]
    fn raw_is_trimmed() {
        let long: String = (0..100).map(|i| format!("WARNING: line {i}\n")).collect();
        let f = classify(&format!("{long}ERROR: boom"), YT);
        assert!(f.raw.lines().count() <= 12);
        assert!(f.raw.ends_with("ERROR: boom"));
    }

 /// 4 : ("TV")
    #[test]
    fn site_goes_with_message() {
        let login = "ERROR: [x] 1: This video is only available for registered users. Use --cookies-from-browser or --cookies for the authentication.";
        for (url, site, msg) in [
            // cjk() name
            ("https://www.mgtv.com/b/1/2.html", Some("Mango TV"), "You need to sign in to Mango TV to watch this video"),
            ("https://www.bilibili.com/video/BV1GJ411x7h7", Some("Bilibili"), "You need to sign in to Bilibili to watch this video"),
            ("https://www.youtube.com/watch?v=abcdefghijk", Some("YouTube"), "You need to sign in to YouTube to watch this video"),
            ("https://x.com/a/status/1", Some("X"), "You need to sign in to X to watch this video"),
            ("https://video.example.org/watch/1", None, "You need to sign in to watch this video"),
        ] {
            let f = classify(login, url);
            assert_eq!((f.code, f.site.as_deref(), f.message.as_str()), (ErrorCode::NeedLogin, site, msg), "{url}");
 // JSON (, )
            assert_eq!(f.to_json().get("site").and_then(|v| v.as_str()), site);
        }
 // , : 
        let f = classify("ERROR: Unsupported URL: https://www.rednote.com/login?redirectPath=%2Fexplore%2F6655", "https://xhs.example/abc");
 assert_eq!((f.code, f.site.as_deref()), (ErrorCode::NeedLogin, Some("RedNote")));
 assert!(f.message.contains("RedNote"), "{}", f.message);
 // queue.json , 
        let back: Failure = serde_json::from_value(serde_json::to_value(&f).unwrap()).unwrap();
 assert_eq!(back.site.as_deref(), Some("RedNote"));
    }
}
