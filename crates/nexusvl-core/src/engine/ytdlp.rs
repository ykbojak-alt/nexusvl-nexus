//! yt-dlp path. First read info with `-J` (the UI's "Reading video info"), then download with `--load-info-json`,
//! to avoid re-parsing the page; progress is emitted by `--progress-template` as one machine-readable line per update.

use super::{Ctx, MediaInfo, Output, SpeedMeter};
use crate::errors::{self, ErrorCode, Failure};
use crate::login::Auth;
use crate::model::{AddRequest, Entry, PlaylistRef};
use crate::tr;
use crate::tools::{Tool, Toolbox};
use crate::util::{clock, mb, safe_name};
use anyhow::{anyhow, Result};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, BufReader};

const TAG: &str = "CAPTAE|";

/// How long to wait for info at most (YouTube with deno averages 3 seconds; slow sites and long playlists take longer)
pub const PROBE_TIMEOUT: Duration = Duration::from_secs(120);
/// How many playlist entries to list at most (channels and very long lists list only the first few)
pub const MAX_ENTRIES: u32 = 500;
/// A set of player_client values to switch to when YouTube's default client can't read a public video.
/// Measured 2026-11-23 with yt-dlp 2026.10.26 (the client-switching approach is in docs/DESIGN.md section 4.1)
pub const YT_ALT_CLIENTS: &str = "tv_simply,web_embedded";

pub fn info_from_json(v: &Value) -> MediaInfo {
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let mut subs: Vec<String> = v
        .get("subtitles")
        .and_then(Value::as_object)
        .map(|m| m.keys().filter(|k| *k != "live_chat").cloned().collect())
        .unwrap_or_default();
    subs.sort();
    MediaInfo {
        title: s("title"),
        description: s("description"),
        uploader: s("uploader").or_else(|| s("channel")),
        duration: v.get("duration").and_then(Value::as_f64),
        thumbnail: s("thumbnail"),
        webpage_url: s("webpage_url"),
        extractor: s("extractor_key").or_else(|| s("extractor")),
        width: v.get("width").and_then(Value::as_u64).map(|x| x as u32),
        height: v.get("height").and_then(Value::as_u64).map(|x| x as u32),
        ext: s("ext"),
        filesize: v.get("filesize").or_else(|| v.get("filesize_approx")).and_then(Value::as_u64),
        subtitles: subs,
        live_status: s("live_status"),
    }
}

/// The video shape the download needs: portrait (quality by short side, choose formats by width), a single image (not put into MP4)
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Shape {
    pub vertical: bool,
    pub image: bool,
}

impl Shape {
    pub fn of(info: Option<&MediaInfo>) -> Shape {
        let Some(m) = info else { return Shape::default() };
        Shape {
            vertical: matches!((m.width, m.height), (Some(w), Some(h)) if h > w),
            image: m.ext.as_deref().is_some_and(|e| crate::detect::media_kind_of_ext(e) == "image"),
        }
    }
}

/// Quality choice → yt-dlp format selector. Qualities are named by the short side: a portrait video's "1080p" means width 1080, so select by width
pub fn format_selector(req: &AddRequest, no_watermark: bool, vertical: bool) -> String {
    let side = if vertical { "width" } else { "height" };
    let base = if req.audio_only {
        "ba/b".to_string()
    } else {
        match req.quality.as_deref().and_then(|q| q.trim_end_matches('p').parse::<u32>().ok()) {
            Some(h) => format!("bv*[{side}<={h}]+ba/b[{side}<={h}]/bv*+ba/b"),
            None => "bv*+ba/b".to_string(),
        }
    };
    if no_watermark {
        // The TikTok / Douyin extractor tags watermarked formats with format_note=watermarked; prefer the one without a watermark
        let clean: Vec<String> = base.split('/').map(|s| format!("{s}[format_note!*=watermark]")).collect();
        format!("{}/{}", clean.join("/"), base)
    } else {
        base
    }
}

/// Each job's own intermediate-file directory (`<save location>/.nexusvl-tmp/<name derived from the job's URL>`): resuming after a pause uses the same directory and can continue;
/// on failure/cancel it can be deleted whole without touching other jobs' (FIXES item 6: after a failure .nexusvl-tmp was left with dummy.unknown_video)
pub fn temp_dir(out_dir: &Path, url: &str, item: Option<u32>) -> PathBuf {
    let key = match item {
        Some(n) => crate::util::url_key(&format!("{url}#item={n}")),
        None => crate::util::url_key(url),
    };
    out_dir.join(".nexusvl-tmp").join(&key[..12.min(key.len())])
}

/// Build the download args (without the URL). Split out for easy testing. `remux`: for MP4, whether to let yt-dlp remux itself (when it can't, NexusVL transcodes instead)
#[allow(clippy::too_many_arguments)]
pub fn download_args(req: &AddRequest, out_dir: &Path, tmp: &Path, ffmpeg: Option<&Path>, use_aria2: Option<(&Path, u32)>, no_watermark: bool, shape: Shape, remux: bool) -> Vec<String> {
    let mut a: Vec<String> = vec![
        "--newline".into(),
        "--progress".into(),
        "--no-playlist".into(),
        "--no-mtime".into(),
        "-c".into(),
        "--progress-template".into(),
        format!("download:{TAG}P|%(progress.status)s|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(info.format_id)s"),
        "--print".into(),
        format!("after_move:{TAG}N|%(format_note)s"),
        "--print".into(),
        format!("after_move:{TAG}F|%(filepath)s"),
        "-P".into(),
        out_dir.display().to_string(),
        "-P".into(),
        format!("temp:{}", tmp.display()),
        "-o".into(),
        "%(title).150B.%(ext)s".into(),
        "-f".into(),
        format_selector(req, no_watermark, shape.vertical),
    ];
    if let Some(f) = ffmpeg {
        a.push("--ffmpeg-location".into());
        a.push(f.display().to_string());
    }
    let fmt = req.format.as_deref().unwrap_or("MP4").to_ascii_uppercase();
    if shape.image {
        // A single image (picsum, a Truth Social quote post): save as-is, don't put it into MP4 (FIXES item 8)
    } else if req.audio_only {
        a.push("-x".into());
        let af = match fmt.as_str() {
            "MP3" => Some("mp3"),
            "AAC" | "M4A" => Some("m4a"),
            "FLAC" => Some("flac"),
            "WAV" => Some("wav"),
            _ => None,
        };
        if let Some(af) = af {
            a.extend(["--audio-format".into(), af.into(), "--audio-quality".into(), "0".into()]);
        }
    } else {
        match fmt.as_str() {
            // When the codec is unknown vcodec:h264 can't order them, so sort by container next (Archive.org has only mp4 240p and ogv 304p; choosing ogv can't be remuxed into MP4, FIXES item 16)
            "MP4" if remux => a.extend(["-S".into(), "vcodec:h264,ext:mp4:m4a,res,acodec:m4a".into(), "--merge-output-format".into(), "mp4".into(), "--remux-video".into(), "mp4".into()]),
            "MP4" => a.extend(["-S".into(), "vcodec:h264,ext:mp4:m4a,res,acodec:m4a".into()]),
            "WEBM" => a.extend(["-S".into(), "ext:webm".into(), "--merge-output-format".into(), "webm".into()]),
            "MKV" => a.extend(["--merge-output-format".into(), "mkv".into()]),
            _ => {}
        }
    }
    if let Some(n) = req.playlist_item {
        // The chosen item in a multi-video post (only needed when the info is stale and must be re-parsed)
        a.extend(["--playlist-items".into(), n.to_string()]);
    }
    if let Some(n) = req.threads {
        // DASH / HLS segmented sites: download several segments at once, following the "Download speed" setting
        a.extend(["-N".into(), (n / 2).clamp(1, 8).to_string()]);
    }
    if let Some((aria, n)) = use_aria2 {
        a.extend([
            "--downloader".into(),
            format!("{}", aria.display()),
            "--downloader".into(),
            "m3u8,dash:native".into(),
            "--downloader-args".into(),
            format!("aria2c:-x{n} -s{n} -k1M"),
        ]);
    }
    for (k, v) in &req.headers {
        a.push("--add-headers".into());
        a.push(format!("{k}:{v}"));
    }
    if let Some(raw) = &req.raw_args {
        a.extend(raw.iter().cloned());
    }
    a
}

// ------------------------------------------------------------------ Reading info

/// The parameters for reading info.
pub struct ProbeReq<'a> {
    pub url: &'a str,
    pub headers: &'a BTreeMap<String, String>,
    /// Which item in a multi-video post (`--playlist-items`)
    pub item: Option<u32>,
    /// Read even when it's currently live (record from now on)
    pub record_live: bool,
    /// Write a human-readable note on automatic retry (job log)
    pub note: &'a (dyn Fn(String) + Send + Sync),
    /// The login state to carry this time (None if none)
    pub auth: Option<&'a Auth>,
    /// Args added from the start (YouTube 403 on download, re-read with another client set: `youtube:player_client=…`)
    pub extra: Vec<String>,
}

/// The result of reading info.
#[derive(Debug, Clone)]
pub enum Probed {
    /// A single video. `raw` is yt-dlp's original JSON (used by `--load-info-json` at download time);
    /// `extra` is args that were added during probing (YouTube switched clients); reused at download time
    Video { info: MediaInfo, raw: Value, playlist: Option<PlaylistRef>, extra: Vec<String> },
    /// A playlist or multi-video post: waiting for the user to pick entries. `id` is the list's own ID (an Instagram multi-image post uses the post's short code; the extension compares it to tell whether it's the same post)
    List { title: Option<String>, entries: Vec<Entry>, id: Option<String> },
}

pub fn is_youtube(url: &str) -> bool {
    errors::site_name(url) == Some("YouTube")
}

/// The video ID in a YouTube link (watch?v=, youtu.be/, shorts/, live/, embed/).
pub fn youtube_id(url: &str) -> Option<String> {
    let u = url::Url::parse(url.trim()).ok()?;
    let host = u.host_str()?.to_ascii_lowercase();
    let ok = |s: &str| (s.len() == 11 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).then(|| s.to_string());
    if host == "youtu.be" {
        return ok(u.path_segments()?.next()?);
    }
    if !(host == "youtube.com" || host.ends_with(".youtube.com") || host.ends_with("youtube-nocookie.com")) {
        return None;
    }
    if let Some((_, v)) = u.query_pairs().find(|(k, _)| k == "v") {
        return ok(&v);
    }
    let mut seg = u.path_segments()?;
    match seg.next()? {
        "shorts" | "live" | "embed" | "v" => ok(seg.next()?),
        _ => None,
    }
}

/// YouTube `watch?v=…&list=…`: which playlist this video belongs to.
pub fn youtube_list_of(url: &str) -> Option<PlaylistRef> {
    youtube_id(url)?;
    let u = url::Url::parse(url.trim()).ok()?;
    let id = u.query_pairs().find(|(k, _)| k == "list").map(|(_, v)| v.to_string())?;
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return None;
    }
    Some(PlaylistRef { url: format!("https://www.youtube.com/playlist?list={id}"), id, count: None, index: None })
}

/// Bilibili multi-part video: when the link has no `?p=`, list all parts for the user to choose (FIXES item 18); when it does, read only that part
pub fn bilibili_parts(url: &str) -> bool {
    let Ok(u) = url::Url::parse(url.trim()) else { return false };
    let host = u.host_str().unwrap_or("").to_ascii_lowercase();
    (host == "bilibili.com" || host.ends_with(".bilibili.com")) && u.path().starts_with("/video/") && !u.query_pairs().any(|(k, _)| k == "p")
}

/// Bilibili `…/video/BV…?p=2`: which multi-part video this P belongs to (the whole set's URL is this one with the p param removed)
pub fn bilibili_set_of(url: &str) -> Option<PlaylistRef> {
    let mut u = url::Url::parse(url.trim()).ok()?;
    let host = u.host_str()?.to_ascii_lowercase();
    if !(host == "bilibili.com" || host.ends_with(".bilibili.com")) || !u.path().starts_with("/video/") {
        return None;
    }
    let p = u.query_pairs().find(|(k, _)| k == "p").map(|(_, v)| v.to_string())?;
    let index = p.parse::<u32>().ok()?;
    let id = u.path().trim_start_matches("/video/").trim_end_matches('/').to_string();
    let rest: Vec<(String, String)> = u.query_pairs().filter(|(k, _)| k != "p").map(|(k, v)| (k.to_string(), v.to_string())).collect();
    u.set_query(None);
    if !rest.is_empty() {
        u.query_pairs_mut().extend_pairs(rest);
    }
    Some(PlaylistRef { id, url: u.to_string(), count: None, index: Some(index) })
}

/// A Bilibili link with `?p=`: read the part list once more to learn the total (the UI shows "Part 2 of 5", so you can pick another).
/// A one-part video (share links often carry `?p=1`) doesn't count as multi-part; when the list can't be read, behave as before, just without the part count
pub async fn bilibili_set(http: &reqwest::Client, url: &str) -> Option<PlaylistRef> {
    let mut set = bilibili_set_of(url)?;
    let api = format!("https://api.bilibili.com/x/player/pagelist?bvid={}", set.id);
    let v: Option<Value> = async { http.get(&api).timeout(Duration::from_secs(10)).send().await.ok()?.json::<Value>().await.ok() }.await;
    set.count = v.as_ref().and_then(pagelist_count);
    (set.count != Some(1)).then_some(set)
}

/// The JSON from Bilibili's part-list API (`x/player/pagelist`) → the total part count
pub fn pagelist_count(v: &Value) -> Option<u32> {
    if v.get("code").and_then(Value::as_i64).unwrap_or(0) != 0 {
        return None;
    }
    let n = v.get("data")?.as_array()?.len() as u32;
    (n > 0).then_some(n)
}

/// YouTube oEmbed: Some(true) public video, Some(false) not public or nonexistent, None couldn't ask (network problem).
pub async fn youtube_public(http: &reqwest::Client, url: &str) -> Option<bool> {
    let id = youtube_id(url)?;
    let watch = format!("https://www.youtube.com/watch?v={id}");
    let api = url::Url::parse_with_params("https://www.youtube.com/oembed", &[("url", watch.as_str()), ("format", "json")]).ok()?;
    let r = http.get(api).timeout(Duration::from_secs(15)).send().await.ok()?;
    match r.status().as_u16() {
        200 => Some(true),
        400 | 401 | 403 | 404 => Some(false),
        _ => None,
    }
}

/// Several errors YouTube gives for per-session experiments (DIAGNOSIS section 1): even public videos can hit these, and switching the client set often fixes it.
pub(crate) fn youtube_flaky(f: &Failure) -> bool {
    if f.code == ErrorCode::Tool {
        return false;
    }
    let r = f.raw.to_lowercase();
    ["this video is not available", "requested format is not available", "no video formats found", "page needs to be reloaded", "video unavailable"].iter().any(|k| r.contains(k))
}

async fn run_probe(tools: &Toolbox, url: &str, headers: &BTreeMap<String, String>, item: Option<u32>, extra: &[String], auth: Option<&Auth>) -> std::result::Result<Value, Failure> {
    // Login: the temporary cookies file is only for this one yt-dlp run; when this function returns (or is cancelled) `_cookies` is dropped and the file is deleted
    let (auth_args, _cookies) = match auth {
        Some(a) => a.ytdlp().map_err(|e| errors::from_anyhow(&e, url))?,
        None => (vec![], None),
    };
    let mut c = tools.command(Tool::YtDlp).map_err(|e| errors::from_anyhow(&e, url))?;
    c.arg("-J");
    // Bilibili multi-part: yt-dlp treats parts as a playlist; with --no-playlist it only gives part 1
    if !bilibili_parts(url) {
        c.arg("--no-playlist");
    }
    match item {
        Some(n) => {
            c.arg("--playlist-items").arg(n.to_string());
        }
        // A playlist only lists entries (title, duration, thumbnail) without resolving each one, much faster
        None => {
            c.args(["--flat-playlist", "--playlist-end"]).arg(MAX_ENTRIES.to_string());
        }
    }
    for (k, v) in headers {
        c.arg("--add-headers").arg(format!("{k}:{v}"));
    }
    c.args(auth_args).args(extra).arg(url);
    let r = crate::tools::run_full(c, PROBE_TIMEOUT).await?;
    // Before the error goes into the job record, the raw text, and the AI assistant, redact cookie values
    let stderr = match auth {
        Some(a) => a.redact(&r.stderr),
        None => r.stderr,
    };
    if !r.ok {
        return Err(errors::classify(&stderr, url));
    }
    serde_json::from_slice(&r.stdout).map_err(|e| Failure::new(ErrorCode::Tool, tr!("Couldn't read the information returned by the download component"), format!("{}\n{stderr}", tr!("Couldn't parse the JSON from yt-dlp: {error}", error = e))))
}

/// In yt-dlp's `-J` result, each format's `cookies` field holds the cookies that apply to that format (plaintext, see YoutubeDL._calc_headers).
/// The result is saved as info.json for the download; before saving, strip the login cookies we fed in (matched by value, or by name plus domain);
/// keep what the site planted on its own during probing (some sites need it at download time). The download re-attaches the temporary cookies file.
pub fn strip_auth_cookies(v: &mut Value, auth: &Auth) {
    if auth.cookies.is_empty() {
        return;
    }
    match v {
        Value::Object(m) => {
            if let Some(Value::String(s)) = m.get("cookies") {
                let kept = filter_cookie_field(s, auth);
                if kept.is_empty() {
                    m.remove("cookies");
                } else {
                    m.insert("cookies".into(), Value::String(kept));
                }
            }
            if let Some(Value::Object(h)) = m.get_mut("http_headers") {
                h.retain(|k, _| !k.eq_ignore_ascii_case("cookie"));
            }
            for (_, x) in m.iter_mut() {
                strip_auth_cookies(x, auth);
            }
        }
        Value::Array(a) => {
            for x in a {
                strip_auth_cookies(x, auth);
            }
        }
        _ => {}
    }
}

/// `"SESSDATA=v; Domain=.bilibili.com; Path=/; Secure; Expires=1; buvid3=x; Domain=.bilibili.com"` → remove the ones from the login state
fn filter_cookie_field(s: &str, auth: &Auth) -> String {
    const ATTRS: &[&str] = &["domain", "path", "expires", "max-age", "secure", "httponly", "version", "samesite", "comment"];
    let mut groups: Vec<Vec<&str>> = vec![];
    for tok in s.split(';').map(str::trim).filter(|t| !t.is_empty()) {
        let key = tok.split('=').next().unwrap_or("").trim().to_ascii_lowercase();
        match groups.last_mut() {
            Some(g) if ATTRS.contains(&key.as_str()) => g.push(tok),
            _ => groups.push(vec![tok]),
        }
    }
    groups
        .into_iter()
        .filter(|g| {
            let (name, val) = g[0].split_once('=').unwrap_or((g[0], ""));
            let val = val.trim().trim_matches('"');
            let dom = g.iter().find_map(|t| t.split_once('=').filter(|(k, _)| k.trim().eq_ignore_ascii_case("domain")).map(|(_, d)| d.trim().trim_start_matches('.')));
            !auth.cookies.iter().any(|c| (c.value.len() >= 6 && c.value == val) || (c.name == name.trim() && dom.is_some_and(|d| d.eq_ignore_ascii_case(c.bare_domain()))))
        })
        .map(|g| g.join("; "))
        .collect::<Vec<_>>()
        .join("; ")
}

/// Read video info: timeout, YouTube client-switch retry, one retry on network problems, playlist entry listing, live detection — all here.
// ------------------------------------------------------------------ Caching probe results (phones: don't probe twice)
//
// On phones the input card probes first (probe.rs, the UI shows a shimmer), and after the user clicks download the queue's probe stage calls yt-dlp again; a YouTube probe takes 20+ seconds.
// So on phones the yt-dlp result is cached for 10 minutes keyed by "URL + item + record-live + headers" (as long as probe.rs's cache),
// and queuing the same URL reuses it (the download still uses `--load-info-json` on this JSON, equal to what the second probe would have produced).
// Results with a login state (cookies) or extra args (YouTube client-switch re-read) are neither cached nor reused: what you can see after signing in differs, and the login state mustn't linger in memory.
// Not enabled on desktop (DesktopRunner); behavior is as before.

const PROBE_TTL: Duration = Duration::from_secs(600);

type ProbeCache = std::sync::Mutex<HashMap<String, (std::time::Instant, Probed)>>;
static PROBE_CACHE: std::sync::LazyLock<ProbeCache> = std::sync::LazyLock::new(Default::default);

/// The cache key; None when the cache shouldn't be used this time
fn probe_cache_key(tools: &Toolbox, r: &ProbeReq<'_>) -> Option<String> {
    if tools.runner.kind() == "desktop" || r.auth.is_some_and(|a| !a.is_empty()) || !r.extra.is_empty() {
        return None;
    }
    let headers = serde_json::to_string(r.headers).unwrap_or_default();
    Some(format!("{}\n{:?}\n{}\n{headers}", crate::detect::canonical(r.url), r.item, r.record_live))
}

fn probe_cached(key: &str) -> Option<Probed> {
    let c = PROBE_CACHE.lock().unwrap();
    c.get(key).filter(|(t, _)| t.elapsed() < PROBE_TTL).map(|(_, v)| v.clone())
}

fn probe_remember(key: String, v: &Probed) {
    let mut c = PROBE_CACHE.lock().unwrap();
    c.retain(|_, (t, _)| t.elapsed() < PROBE_TTL);
    if c.len() > 100 {
        c.clear();
    }
    c.insert(key, (std::time::Instant::now(), v.clone()));
}

/// Read a link's info with yt-dlp (`-J`). On phones, if the same URL was read within 10 minutes (same item, headers, no login state), reuse the last result — see above
pub async fn probe_url(tools: &Toolbox, http: &reqwest::Client, r: &ProbeReq<'_>) -> std::result::Result<Probed, Failure> {
    let key = probe_cache_key(tools, r);
    if let Some(v) = key.as_deref().and_then(probe_cached) {
        tracing::info!("Read {} within the last 10 minutes; reusing the previous result", r.url);
        return Ok(v);
    }
    let v = probe_url_uncached(tools, http, r).await?;
    if let Some(k) = key {
        probe_remember(k, &v);
    }
    Ok(v)
}

async fn probe_url_uncached(tools: &Toolbox, http: &reqwest::Client, r: &ProbeReq<'_>) -> std::result::Result<Probed, Failure> {
    if errors::is_wechat_channels(r.url) {
        return Err(errors::wechat_channels(r.url));
    }
    // Unwrap redirect wrappers first: YouTube's /redirect?q=, lnkd.in's notice page… (FIXES item 11)
    let start = match crate::detect::unwrap_remote(http, r.url).await {
        Some(t) => {
            (r.note)(tr!("This is a redirect link. It goes to {target}", target = t));
            t
        }
        None => crate::detect::canonical(r.url),
    };
    // Douyin videos: yt-dlp can't read them; read from an invisible web page (desktop only, see douyin.rs)
    if let Some(res) = crate::douyin::probe(http, &start, r.note).await {
        return res;
    }
    let mut url = start.clone();
    let mut extra: Vec<String> = r.extra.clone();
    let mut tried_clients = extra.iter().any(|a| a.contains("player_client"));
    let (mut tried_again, mut followed, mut rolled_back) = (false, false, false);
    let mut channel: Option<String> = None;
    let mut public = None;
    loop {
        let res = run_probe(tools, &url, r.headers, r.item, &extra, r.auth).await;
        // Using the auto-updated new version: on error it may self-check and roll back to the previous version; if it did, retry with the old version.
        // "Download engine out of step with the site" used to count as unknown; the self-check still counts it as an engine error (a new version breaking an extractor reports this too)
        let outcome = res.as_ref().map(|_| ()).map_err(|f| if errors::is_engine_lag(f) { ErrorCode::Unknown } else { f.code });
        if crate::updater::note_result(tools, outcome).await && !rolled_back {
            rolled_back = true;
            (r.note)(tr!("The new download engine version has a problem. Switched back to the previous version and trying again"));
            continue;
        }
        let mut f = match res {
            Ok(v) => match interpret(v, &url, r.item, r.record_live)? {
                Interp::Done(Probed::Video { mut info, mut raw, .. }) => {
                    // Things yt-dlp didn't say: a preview clip, currently live, a non-media direct link, a paid movie's trailer.
                    // For a paid movie, compare video IDs against the URL actually read this time (when a link was followed, the ID in the URL the user pasted doesn't count)
                    if vet(http, &start, &url, &raw, r.record_live).await? {
                        // A live stream to record from now on: tell yt-dlp it's live (it can't recognize a live HLS found by the generic extractor on its own),
                        // only then does it hand off to ffmpeg to keep recording, treating "stop" (SIGINT) as a normal finish and tidying as usual
                        mark_live(&mut raw);
                        info.live_status = Some("is_live".into());
                    }
                    let playlist = match youtube_list_of(&start) {
                        Some(p) => Some(p),
                        None => bilibili_set(http, &start).await,
                    };
                    return Ok(Probed::Video { info, raw, playlist, extra });
                }
                Interp::Done(Probed::List { title, mut entries, id }) => {
                    if bilibili_parts(&url) {
                        name_bilibili_parts(http, &url, &mut entries).await;
                    }
                    let title = match &channel {
                        Some(c) => Some(tr!("{channel} · Latest videos", channel = c)),
                        None => title,
                    };
                    return Ok(Probed::List { title, entries, id });
                }
                // YouTube channel homepage: the "entries" are the Videos / Live / Shorts tabs; read the "Videos" tab instead (FIXES item 14)
                Interp::Tab { url: u, channel: c, label } if !followed => {
                    followed = true;
                    (r.note)(tr!("This is a channel page. Listing the latest videos in the “{tab}” tab ({url})", tab = tab_name(label), url = u));
                    channel = Some(c);
                    url = u;
                    continue;
                }
                // Only one entry, and it's a link (not yet resolved): follow that one
                Interp::Follow(u) if !followed => {
                    followed = true;
                    url = u;
                    continue;
                }
                Interp::Follow(u) | Interp::Tab { url: u, .. } => return Err(Failure::new(ErrorCode::NoMedia, tr!("There's no video or audio on this page"), format!("playlist entry is only a link: {u}"))),
            },
            Err(f) => f,
        };
        // Dailymotion's errors are localized by exit region (Indonesian "Konten pribadi", "Saluran offline"), so read the error code from the API
        if f.raw.contains("dailymotion said:") {
            if let Some(g) = dailymotion_failure(http, &url, &f).await {
                f = g;
            }
        }
        // YouTube: for "not available" errors first ask oEmbed whether it's a public video; if public, retry with another client set
        if is_youtube(&start) && !tried_clients && youtube_flaky(&f) {
            tried_clients = true;
            public = youtube_public(http, &start).await;
            if public == Some(true) {
                (r.note)(tr!("YouTube didn't return the video ({reason}). It's a public video, so trying again with other clients ({clients})", reason = short(&f), clients = YT_ALT_CLIENTS));
                extra = alt_clients();
                continue;
            }
        }
        // Network problems and unclear ones, plus "download engine out of step with the site" (used to count as unknown; still retried)
        if !tried_again && (f.code.transient() || errors::is_engine_lag(&f)) {
            tried_again = true;
            (r.note)(tr!("Couldn't get the info ({reason}). Retrying automatically in 2 seconds", reason = short(&f)));
            tokio::time::sleep(Duration::from_secs(2)).await;
            continue;
        }
        // A public video still unreadable after switching clients: YouTube isn't serving it right now and will likely be fine later
        if public == Some(true) && youtube_flaky(&f) {
            // The message changed, so the old reason and brief no longer match
                f = Failure { code: ErrorCode::RateLimited, message: tr!("YouTube didn't return the video this time (it's public). Retrying automatically in a while"), reason: None, brief: None, ..f };
        }
        return Err(f);
    }
}

/// Args to switch YouTube's player_client set (the same set is used for the probe A/B experiment and for a 403 at download time)
pub fn alt_clients() -> Vec<String> {
    vec!["--extractor-args".into(), format!("youtube:player_client={YT_ALT_CLIENTS}")]
}

// ------------------------------------------------------------------ A second look after probing

/// After reading a single video, check a few things yt-dlp didn't say (FIXES items 6, 7, 10, 13).
/// `url` is the address the user gave (normalized); `probed` is the address handed to yt-dlp this time (they differ when a link was followed).
/// Returns whether this is a live stream to record from now on (`record_live` and actually live)
async fn vet(http: &reqwest::Client, url: &str, probed: &str, v: &Value, record_live: bool) -> std::result::Result<bool, Failure> {
    if let Some(f) = youtube_paid(probed, v) {
        return Err(f);
    }
    if let Some(f) = preview(url, v) {
        return Err(f);
    }
    if v.get("direct").and_then(Value::as_bool) == Some(true) {
        if let Some(f) = direct_not_media(http, url, v).await {
            return Err(f);
        }
    }
    let live = match (record_live, v.get("live_status").and_then(Value::as_str) == Some("is_live")) {
        (true, true) => true,
        (true, false) => live_guess(http, v).await.is_some(),
        (false, _) => {
            if let Some(f) = live_guess(http, v).await {
                return Err(f);
            }
            false
        }
    };
    if live {
        return Ok(true);
    }
    if let Some(f) = vip_preview(http, url, v).await {
        return Err(f);
    }
    if let Some(f) = audius_gated(http, v).await {
        return Err(f);
    }
    Ok(false)
}

/// Mark as currently live (stored into info.json; the download reads it via `--load-info-json`)
pub fn mark_live(v: &mut Value) {
    if let Some(o) = v.as_object_mut() {
        o.insert("is_live".into(), Value::Bool(true));
        o.insert("live_status".into(), Value::String("is_live".into()));
        o.remove("duration");
        // Each time yt-dlp processes info for a live stream it appends " 2026-11-24 06:11" to the title (YoutubeDL.process_video_result):
        // once during probing (-J) and again during download (--load-info-json), leaving two dates in the file name. Strip the one added during probing before saving
        if let Some(t) = o.get("title").and_then(Value::as_str).map(strip_live_date) {
            o.insert("title".into(), Value::String(t));
        }
    }
}

/// Strip the date yt-dlp appends to a live stream's title (" 2026-11-24 06:11")
pub fn strip_live_date(t: &str) -> String {
    static RE: once_cell::sync::Lazy<regex::Regex> = once_cell::sync::Lazy::new(|| regex::Regex::new(r" \d{4}-\d{2}-\d{2} \d{2}:\d{2}$").unwrap());
    RE.replace(t, "").to_string()
}

/// Audius pay-to-unlock tracks (the page says PAY TO UNLOCK): yt-dlp reports the full duration; the 403 only comes when you actually download (FIXES item 2, audius-9d89b6).
/// Read the API once: `access.stream` false means not purchased
async fn audius_gated(http: &reqwest::Client, v: &Value) -> Option<Failure> {
    if v.get("extractor_key").and_then(Value::as_str) != Some("Audius") {
        return None;
    }
    let id = v.get("id").and_then(Value::as_str)?;
    let api = format!("https://api.audius.co/v1/tracks/{id}");
    let d: Value = http.get(&api).timeout(Duration::from_secs(15)).send().await.ok()?.json().await.ok()?;
    let d = d.get("data")?;
    let no_access = d.get("access").and_then(|a| a.get("stream")).and_then(Value::as_bool) == Some(false);
    let gated = d.get("is_stream_gated").and_then(Value::as_bool) == Some(true) && d.get("stream_conditions").is_some_and(|c| !c.is_null());
    let locked = no_access || gated;
    locked.then(|| Failure::new(ErrorCode::NeedLogin, tr!("This song is pay-to-unlock. Without buying it, you can only hear a preview on the web page. For the full version, sign in to the Audius account that bought it"), format!("{api}: is_stream_gated, access.stream=false")))
}

/// Headers a format carries (the User-Agent, Referer… yt-dlp read), reused when NexusVL fetches the format URL itself
fn headers_of(v: &Value) -> BTreeMap<String, String> {
    v.get("http_headers").and_then(Value::as_object).map(|m| m.iter().filter_map(|(k, x)| x.as_str().map(|x| (k.clone(), x.to_string()))).collect()).unwrap_or_default()
}

/// "30 seconds", "5 minutes", "2 min 27 sec"
fn human_len(secs: f64) -> String {
    let s = secs.round().max(1.0) as u64;
    match (s / 60, s % 60) {
        (0, x) => tr!("{n} seconds", n = x),
        (m, 0) => tr!("{n} minutes", n = m),
        (m, x) => tr!("{m} min {s} sec", m = m, s = x),
    }
}

/// Members-only / paid content where without signing in you only get a preview clip: counts as failure (need_login) and stays out of the library (the user's decision, FIXES item 7)
pub fn preview_failure(url: &str, secs: Option<f64>, audio: bool, raw: String) -> Failure {
    let site = errors::site_name(url);
    // Whether the clip length is known, audio or video preview, whether the site is known: each is one whole sentence, not pieced together (docs/I18N.md 2.3)
    let message = match (site.map(crate::i18n::dynamic), secs.map(human_len), audio) {
        (Some(site), Some(len), false) => tr!("This is members-only content. Without signing in, you only get a preview clip of {len}. For the full version, sign in to a {site} account with a membership", len = len, site = site),
        (Some(site), Some(len), true) => tr!("This is members-only content. Without signing in, you only get an audio preview of {len}. For the full version, sign in to a {site} account with a membership", len = len, site = site),
        (Some(site), None, false) => tr!("This is members-only content. Without signing in, you only get a preview clip. For the full version, sign in to a {site} account with a membership", site = site),
        (Some(site), None, true) => tr!("This is members-only content. Without signing in, you only get an audio preview. For the full version, sign in to a {site} account with a membership", site = site),
        (None, Some(len), false) => tr!("This is members-only content. Without signing in, you only get a preview clip of {len}. For the full version, sign in to an account with a membership", len = len),
        (None, Some(len), true) => tr!("This is members-only content. Without signing in, you only get an audio preview of {len}. For the full version, sign in to an account with a membership", len = len),
        (None, None, false) => tr!("This is members-only content. Without signing in, you only get a preview clip. For the full version, sign in to an account with a membership"),
        (None, None, true) => tr!("This is members-only content. Without signing in, you only get an audio preview. For the full version, sign in to an account with a membership"),
    };
    let mut f = Failure::new(ErrorCode::NeedLogin, message, raw);
    // The "Sign in to Mango TV" button and this sentence use the same name (store the source name; the UI translates it when displayed)
    f.site = site.map(str::to_string);
    f
}

/// YouTube paid movies (buy or rent): yt-dlp reads its trailer, whose video ID differs from the one in the link (youtube-f7f8d2: TrD-Woa_8Rk → XbR2BJZyaRo).
/// even after buying it's Widevine-encrypted and can't be downloaded even when signed in, so it says DRM outright (unlike other members-only previews, see FIXLOG)
fn youtube_paid(url: &str, v: &Value) -> Option<Failure> {
    let want = youtube_id(url)?;
    let got = v.get("id").and_then(Value::as_str)?;
    if got == want || v.get("extractor_key").and_then(Value::as_str) != Some("Youtube") {
        return None;
    }
    let message = match v.get("duration").and_then(Value::as_f64) {
        Some(d) => tr!("This is a paid movie. Without buying it, you only get the trailer ({len}). The full movie is copy-protected (DRM), so NexusVL can't download it", len = human_len(d)),
        None => tr!("This is a paid movie. Without buying it, you only get the trailer. The full movie is copy-protected (DRM), so NexusVL can't download it"),
    };
    Some(Failure::new(ErrorCode::Drm, message, format!("youtube paid content: {want} → trailer {got}")))
}

/// Preview clips recognizable at probe time:
/// - every format is tagged preview / sample (SoundCloud Go+'s `http_mp3_1_0_preview`, Ximalaya's `format_note: Sample`)
/// - audio only, and the length computed from size and bitrate is far shorter than the duration (NetEase Cloud VIP song: 320 s, the stream given is 480 KB at 128 kbps, only 30 s)
fn preview(url: &str, v: &Value) -> Option<Failure> {
    let formats: Vec<&Value> = match v.get("formats").and_then(Value::as_array) {
        Some(a) if !a.is_empty() => a.iter().collect(),
        _ => vec![v],
    };
    let low = |f: &Value, k: &str| f.get(k).and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
    let is_prev = |f: &Value| {
        let (id, note, u) = (low(f, "format_id"), low(f, "format_note"), low(f, "url"));
        id.contains("preview") || matches!(note.as_str(), "sample" | "preview" | "trial") || u.contains("/preview/") || u.contains("_preview")
    };
    let dur = v.get("duration").and_then(Value::as_f64).filter(|d| *d > 0.0);
    let audio = low(v, "vcodec") == "none" || formats.iter().all(|f| low(f, "vcodec") == "none");
    if formats.iter().all(|f| is_prev(f)) {
        return Some(preview_failure(url, dur, audio, format!("all formats are previews: {}", formats.iter().map(|f| low(f, "format_id")).collect::<Vec<_>>().join(","))));
    }
    if audio {
        let size = v.get("filesize").and_then(Value::as_f64).filter(|x| *x > 0.0)?;
        let rate = v.get("abr").or_else(|| v.get("tbr")).and_then(Value::as_f64).filter(|x| *x > 0.0)?;
        let d = dur?;
        let secs = size * 8.0 / (rate * 1000.0);
        if d >= 60.0 && secs < d * 0.5 && d - secs >= 20.0 {
            return Some(preview_failure(url, Some(secs), true, format!("stream is {secs:.0}s ({size} bytes at {rate} kbps), duration says {d}s")));
        }
    }
    None
}

/// For members-only-preview sites, if the segment list's total duration doesn't match the program's duration it's a preview (Mango TV: labeled 80 minutes, segments total 5). Reads only one extra segment list
async fn vip_preview(http: &reqwest::Client, url: &str, v: &Value) -> Option<Failure> {
    const VIP: &[&str] = &["mgtv.com", "iqiyi.com", "v.qq.com", "youku.com", "miguvideo.com", "tv.sohu.com", "le.com"];
    let host = url::Url::parse(url).ok()?.host_str()?.trim_start_matches("www.").to_ascii_lowercase();
    if !VIP.iter().any(|d| host == *d || host.ends_with(&format!(".{d}"))) {
        return None;
    }
    let d = v.get("duration").and_then(Value::as_f64).filter(|d| *d >= 60.0)?;
    if !v.get("protocol").and_then(Value::as_str).unwrap_or("").starts_with("m3u8") {
        return None;
    }
    let furl = v.get("url").and_then(Value::as_str)?;
    let m = super::hls::media_of(http, furl, &headers_of(v)).await.ok()?;
    let total = m.duration();
    (m.endlist && total > 0.0 && total < d * 0.6 && d - total >= 30.0).then(|| preview_failure(url, Some(total), false, format!("segments add up to {total:.0}s, duration says {d}s ({furl})")))
}

/// What the first bytes of a file are
#[derive(Debug, PartialEq)]
pub enum Magic {
    Media,
    /// Not media: PDF, archive, web page, JSON, text
    Not(&'static str),
    Unknown,
}

pub fn magic(b: &[u8]) -> Magic {
    let head = |p: &[u8]| b.starts_with(p);
    if (b.len() >= 8 && &b[4..8] == b"ftyp") || head(&[0x1a, 0x45, 0xdf, 0xa3]) || head(b"ID3") || head(b"OggS") || head(b"fLaC") || head(b"RIFF") || head(b"FLV") || head(b"#EXTM3U") {
        return Magic::Media;
    }
    if b.len() >= 2 && b[0] == 0xff && (b[1] & 0xe0) == 0xe0 {
        // MPEG audio frame, ADTS
        return Magic::Media;
    }
    if head(&[0xff, 0xd8, 0xff]) || head(&[0x89, b'P', b'N', b'G']) || head(b"GIF8") || (b.len() >= 12 && &b[8..12] == b"WEBP") {
        return Magic::Media;
    }
    if head(b"%PDF") {
        return Magic::Not("PDF document");
    }
    if head(b"PK\x03\x04") || head(&[0x1f, 0x8b]) || head(b"7z\xbc\xaf") || head(b"Rar!") {
        return Magic::Not("archive");
    }
    let t = String::from_utf8_lossy(b).trim_start().to_ascii_lowercase();
    if t.starts_with("<!doctype") || t.starts_with("<html") || t.starts_with("<?xml") || t.starts_with("<head") {
        return Magic::Not("web page");
    }
    if t.starts_with('{') || t.starts_with('[') {
        return Magic::Not("data (JSON)");
    }
    if !b.is_empty() && std::str::from_utf8(b).is_ok() && b.iter().all(|c| !matches!(c, 0..=8 | 14..=31)) {
        return Magic::Not("text");
    }
    Magic::Unknown
}

/// The kinds in `Magic::Not` (English source; tests compare against it) → the name used in the message
fn kind_label(what: &str) -> String {
    match what {
        "PDF document" => tr!("PDF document"),
        "archive" => tr!("archive"),
        "web page" => tr!("web page§file kind, used mid-sentence"),
        "data (JSON)" => tr!("data (JSON)"),
        "text" => tr!("text§file kind, used mid-sentence"),
        x => x.to_string(),
    }
}

/// The generic extractor treats any non-web-page URL as a direct video link (`direct: true`, ext usually unknown_video): peek at the first bytes (FIXES item 6)
async fn direct_not_media(http: &reqwest::Client, url: &str, v: &Value) -> Option<Failure> {
    let ext = v.get("ext").and_then(Value::as_str).unwrap_or("");
    if matches!(crate::detect::media_kind_of_ext(ext), "video" | "audio" | "image") {
        return None;
    }
    let target = v.get("url").and_then(Value::as_str).unwrap_or(url);
    let mut req = http.get(target).header("Range", "bytes=0-63").timeout(Duration::from_secs(15));
    for (k, x) in headers_of(v) {
        if !k.eq_ignore_ascii_case("accept-encoding") {
            req = req.header(k, x);
        }
    }
    let resp = req.send().await.ok()?;
    use futures_util::StreamExt;
    let mut s = resp.bytes_stream();
    let mut b = Vec::new();
    while let Ok(Some(Ok(c))) = tokio::time::timeout(Duration::from_secs(10), s.next()).await {
        b.extend_from_slice(&c);
        if b.len() >= 64 {
            break;
        }
    }
    b.truncate(64);
    let Magic::Not(what) = magic(&b) else { return None };
    let kind = kind_label(what);
    let raw = format!("generic direct link is not media ({kind}, ext={ext}): {target}");
    // A dead short link (b23.tv doesn't redirect and returns a "nothing here" JSON blob)
    let short = url::Url::parse(url).ok().and_then(|u| u.host_str().map(str::to_string)).is_some_and(|h| ["b23.tv", "v.douyin.com", "xhslink.com", "t.co", "bit.ly", "fb.watch", "vm.tiktok.com"].contains(&h.as_str()));
    Some(if short { Failure::new(ErrorCode::Unavailable, tr!("This short link has expired"), raw) } else { Failure::new(ErrorCode::NoMedia, tr!("This link is a file ({kind}), not video or audio", kind = kind), raw) })
}

/// Live streams with no live_status and no duration (FIXES items 10, 13): extractor name contains Live (Huya), HLS segment list has no end (OK.ru, DW's official live page),
/// the generic extractor's audio direct link is a radio stream (Radio Paradise)
async fn live_guess(http: &reqwest::Client, v: &Value) -> Option<Failure> {
    if v.get("duration").and_then(Value::as_f64).is_some_and(|d| d > 0.0) {
        return None;
    }
    let live = |why: String| Some(Failure::new(ErrorCode::Live, tr!("This is a live stream in progress"), why));
    if v.get("is_live").and_then(Value::as_bool) == Some(true) {
        return live("is_live=true".into());
    }
    if live_extractor(v) {
        let ek = v.get("extractor_key").and_then(Value::as_str).unwrap_or("");
        return live(format!("no duration, extractor {ek}"));
    }
    let proto = v.get("protocol").and_then(Value::as_str).unwrap_or("");
    let furl = v.get("url").and_then(Value::as_str)?;
    if proto.starts_with("m3u8") {
        let m = super::hls::media_of(http, furl, &headers_of(v)).await.ok()?;
        return if m.endlist { None } else { live(format!("no duration, HLS playlist has no #EXT-X-ENDLIST ({furl})")) };
    }
    let audio = v.get("vcodec").and_then(Value::as_str) == Some("none") || v.get("video_ext").and_then(Value::as_str) == Some("none");
    if v.get("direct").and_then(Value::as_bool) == Some(true) && audio && proto.starts_with("http") {
        let h = super::aria2::head(http, furl, &headers_of(v), &crate::login::Jar::default()).await.ok()?;
        if h.is_stream() {
            return Some(errors::radio(format!("audio stream without length (icy={}): {furl}", h.icy)));
        }
    }
    None
}

/// The extractor itself is for live streams (Huya's HuyaLive / huya:live). Only a name segment that is exactly live counts; "Olive" and "Delivery" don't
fn live_extractor(v: &Value) -> bool {
    let key = v.get("extractor_key").and_then(Value::as_str).unwrap_or("");
    let name = v.get("extractor").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
    key.ends_with("Live") || name.split([':', ' ', '_', '-']).any(|p| p == "live")
}

/// Dailymotion only puts the API's error.title into the error (localized by exit region too), so read the API once to get the error code.
/// It must carry `embedder` (the video page URL) and `locale=en`: without them the API always returns DM016 "can't be watched on this website", unlike what yt-dlp sees
/// (measured 2026-11-24 on x8qckyq: without them DM016, with them DM020 private; x8ge5un is DM003 channel not live)
async fn dailymotion_failure(http: &reqwest::Client, url: &str, f: &Failure) -> Option<Failure> {
    let u = url::Url::parse(url).ok()?;
    let xid = u.path_segments()?.skip_while(|s| *s != "video").nth(1)?.split('_').next()?.to_string();
    let api = format!("https://www.dailymotion.com/player/metadata/video/{xid}");
    let page = format!("https://www.dailymotion.com/video/{xid}");
    let v: Value = http.get(&api).query(&[("embedder", page.as_str()), ("locale", "en")]).timeout(Duration::from_secs(15)).send().await.ok()?.json().await.ok()?;
    let e = v.get("error")?;
    let code = e.get("code").and_then(Value::as_str)?;
    let title = e.get("title").and_then(Value::as_str).unwrap_or("");
    let detail = e.get("raw_message").and_then(Value::as_str).unwrap_or("");
    let g = dailymotion_said(code, title, detail, url)?;
    let mut n = Failure::new(g.code, g.message, format!("{}\n{api}: {code} {title} {detail}", f.raw));
    n.reason = g.reason;
    n.brief = g.brief;
    Some(n)
}

/// Dailymotion API error code → error code and message. Unseen codes are classified by the English title / raw_message; if that fails, None (use yt-dlp's error as-is)
pub fn dailymotion_code(code: &str, title: &str, detail: &str, url: &str) -> Option<(ErrorCode, String)> {
    dailymotion_said(code, title, detail, url).map(|f| (f.code, f.message))
}

/// Like `dailymotion_code`, plus the reason and a short brief without the extension hint. raw is empty; callers fill it in
fn dailymotion_said(code: &str, title: &str, detail: &str, url: &str) -> Option<Failure> {
    let says = |c: ErrorCode, m: String| Failure::new(c, m, "");
    Some(match code {
        "DM003" => says(ErrorCode::LiveUpcoming, tr!("The live stream hasn't started yet")),
        "DM007" => says(ErrorCode::Geo, tr!("This video isn't available in your region")),
        "DM010" | "DM020" => says(ErrorCode::NeedLogin, tr!("This is a private video. You need to sign in to an account that has access")),
        "DM008" | "DM009" => says(ErrorCode::NeedLogin, tr!("This video is age-restricted. You need to sign in to {site} to watch it", site = "Dailymotion")),
        "DM001" | "DM002" | "DM005" => says(ErrorCode::Unavailable, tr!("The video was deleted or doesn't exist")),
        "DM004" => says(ErrorCode::Unavailable, tr!("This video was taken down for copyright reasons")),
        // The creator only allows playback on Dailymotion's own site ("has limited its access to Dailymotion")
        "DM016" => says(ErrorCode::Unsupported, tr!("The creator only allows this video to be watched on the Dailymotion website. You can download it on the web page with the browser extension")).with_brief(tr!("The creator only allows this video to be watched on the Dailymotion website")),
        _ => {
            let g = errors::classify(&format!("ERROR: [dailymotion] x: dailymotion said: {title} {detail}"), url);
            if g.code == ErrorCode::Unknown {
                return None;
            }
            g
        }
    })
}

/// Bilibili multi-part entries (`--flat-playlist` only has `?p=N` URLs): read the part list once to fill in each part's name and duration
async fn name_bilibili_parts(http: &reqwest::Client, url: &str, entries: &mut [Entry]) {
    let Some(bv) = url::Url::parse(url).ok().and_then(|u| u.path_segments().and_then(|mut s| s.nth(1).map(str::to_string))) else { return };
    let api = format!("https://api.bilibili.com/x/player/pagelist?bvid={bv}");
    let pages: Option<Vec<Value>> = async { http.get(&api).timeout(Duration::from_secs(10)).send().await.ok()?.json::<Value>().await.ok()?.get("data")?.as_array().cloned() }.await;
    for e in entries.iter_mut() {
        let p = pages.as_ref().and_then(|ps| ps.iter().find(|x| x.get("page").and_then(Value::as_u64) == Some(e.n as u64)));
        let part = p.and_then(|x| x.get("part")).and_then(Value::as_str).filter(|s| !s.is_empty());
        e.title = match part {
            Some(t) => format!("P{} {t}", e.n),
            None if e.title == default_entry_title(e.n) => format!("P{}", e.n),
            None => e.title.clone(),
        };
        if e.dur.is_none() {
            e.dur = p.and_then(|x| x.get("duration")).and_then(Value::as_f64);
        }
        if e.thumb.is_none() {
            e.thumb = p.and_then(|x| x.get("first_frame")).and_then(Value::as_str).map(str::to_string);
        }
    }
}

/// What an untitled entry is called ("Item 3"). `name_bilibili_parts` uses it to recognize "this entry has no title"
fn default_entry_title(n: u32) -> String {
    tr!("Item {n}", n = n)
}

/// A channel-tab name (`Interp::Tab` holds the English source; tests compare against it) → what's shown
fn tab_name(label: &str) -> String {
    match label {
        "Videos" => tr!("Videos§YouTube channel tab"),
        "Live" => tr!("Live§YouTube channel tab"),
        x => x.to_string(),
    }
}

fn short(f: &Failure) -> String {
    f.raw.lines().rev().find(|l| l.contains("ERROR")).map(|l| l.trim_start_matches("ERROR:").trim().chars().take(120).collect()).unwrap_or_else(|| f.message.clone())
}

enum Interp {
    Done(Probed),
    Follow(String),
    /// YouTube channel homepage: read this tab instead (`/@xxx/videos`). `label` is the tab's display name (Videos / Shorts / Live)
    Tab { url: String, channel: String, label: &'static str },
}

/// A YouTube channel homepage's `--flat-playlist` "entries" are the Videos / Live / Shorts tabs (each a list itself):
/// Returns the tab URL to read, the channel name, and the tab name. If there's a "Videos" tab read it; a channel with only Shorts or live reads that one.
/// For t.co → bit.ly → channel page chains, use the webpage_url yt-dlp finally lands on
fn channel_videos_tab(v: &Value, url: &str) -> Option<(String, String, &'static str)> {
    let base = v.get("webpage_url").and_then(Value::as_str).unwrap_or(url);
    if !is_youtube(base) {
        return None;
    }
    let entries = v.get("entries")?.as_array()?;
    let tab = |e: &Value| {
        e.get("_type").and_then(Value::as_str) == Some("playlist")
            || e.get("url").and_then(Value::as_str).is_some_and(|u| ["/videos", "/shorts", "/streams", "/live", "/podcasts", "/releases"].iter().any(|t| u.trim_end_matches('/').ends_with(t)))
    };
    if entries.is_empty() || !entries.iter().all(tab) {
        return None;
    }
    let u = url::Url::parse(base).ok()?;
    let segs: Vec<&str> = u.path_segments()?.filter(|s| !s.is_empty()).collect();
    let root = match segs.first() {
        Some(s) if s.starts_with('@') => segs[..1].join("/"),
        Some(&("channel" | "c" | "user")) if segs.len() >= 2 => segs[..2].join("/"),
        _ => return None,
    };
    let name = v.get("channel").or_else(|| v.get("uploader")).or_else(|| v.get("title")).and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| tr!("This channel"));
    // A tab's title is "Channel name - Videos", and an unresolved entry's URL ends in /videos
    let has = |suffix: &str, path: &str| {
        entries.iter().any(|e| e.get("title").and_then(Value::as_str).is_some_and(|t| t.ends_with(suffix)) || e.get("url").and_then(Value::as_str).is_some_and(|u| u.trim_end_matches('/').ends_with(path)))
    };
    let (path, label) = if has(" - Videos", "/videos") {
        ("videos", "Videos")
    } else if has(" - Shorts", "/shorts") {
        ("shorts", "Shorts")
    } else if has(" - Live", "/streams") {
        ("streams", "Live")
    } else {
        ("videos", "Videos")
    };
    Some((format!("https://www.youtube.com/{root}/{path}"), name, label))
}

fn is_flat(e: &Value) -> bool {
    matches!(e.get("_type").and_then(Value::as_str), Some("url") | Some("url_transparent"))
}

/// yt-dlp `-J` result → a single video / playlist.
fn interpret(v: Value, url: &str, item: Option<u32>, record_live: bool) -> std::result::Result<Interp, Failure> {
    let ty = v.get("_type").and_then(Value::as_str).unwrap_or("video");
    if ty != "playlist" && ty != "multi_video" {
        return single(v, url, record_live).map(Interp::Done);
    }
    if item.is_none() {
        if let Some((tab, channel, label)) = channel_videos_tab(&v, url) {
            return Ok(Interp::Tab { url: tab, channel, label });
        }
    }
    let entries: Vec<Value> = v.get("entries").and_then(Value::as_array).map(|a| a.iter().filter(|e| e.is_object()).cloned().collect()).unwrap_or_default();
    if item.is_some() || entries.len() == 1 {
        let Some(e) = entries.into_iter().next() else {
            return Err(Failure::new(ErrorCode::NoMedia, tr!("There's no video or audio on this page"), "playlist has no entries"));
        };
        if is_flat(&e) {
            let u = e.get("url").and_then(Value::as_str).unwrap_or("").to_string();
            return Ok(Interp::Follow(u));
        }
        return single(e, url, record_live).map(Interp::Done);
    }
    if entries.is_empty() {
        if errors::is_image_post(url) {
            return Err(errors::image_post(format!("playlist has no entries ({url})")));
        }
        return Err(Failure::new(ErrorCode::NoMedia, tr!("There are no videos in this list"), "playlist has no entries"));
    }
    let title = v.get("title").and_then(Value::as_str).map(str::to_string);
    let id = v.get("id").and_then(Value::as_str).map(str::to_string);
    Ok(Interp::Done(Probed::List { title, entries: entries_from(&entries, url), id }))
}

/// List entry → a UI entry. An unresolved one (`_type: url`) downloads its own URL;
/// an already-resolved one (multi-video post) shares the post's URL and downloads by index.
pub fn entries_from(list: &[Value], parent: &str) -> Vec<Entry> {
    list.iter()
        .enumerate()
        .map(|(i, e)| {
            let s = |k: &str| e.get(k).and_then(Value::as_str).map(str::to_string).filter(|x| !x.is_empty());
            let n = e.get("playlist_index").and_then(Value::as_u64).map(|x| x as u32).unwrap_or(i as u32 + 1);
            let flat = is_flat(e);
            let own = if flat { s("url").filter(|u| u.starts_with("http")) } else { None };
            let thumb = s("thumbnail").or_else(|| e.get("thumbnails").and_then(Value::as_array).and_then(|a| a.iter().rev().find_map(|t| t.get("url").and_then(Value::as_str).map(str::to_string))));
            Entry {
                id: s("id").unwrap_or_else(|| n.to_string()),
                title: s("title").unwrap_or_else(|| default_entry_title(n)),
                dur: e.get("duration").and_then(Value::as_f64),
                thumb,
                url: own.clone().or_else(|| s("webpage_url")).unwrap_or_else(|| parent.to_string()),
                n,
                item: if own.is_some() { None } else { Some(n) },
            }
        })
        .collect()
}

/// Single video: live, upcoming live, no formats — caught here.
fn single(v: Value, url: &str, record_live: bool) -> std::result::Result<Probed, Failure> {
    match v.get("live_status").and_then(Value::as_str) {
        Some("is_live") if !record_live => {
            return Err(Failure::new(ErrorCode::Live, tr!("This is a live stream in progress"), "live_status=is_live"));
        }
        Some("is_upcoming") => {
            let at = v.get("release_timestamp").and_then(Value::as_i64).map(|t| t * 1000);
            let mut f = Failure::new(ErrorCode::LiveUpcoming, at.map(errors::live_at_text).unwrap_or_else(|| tr!("The live stream hasn't started yet")), "live_status=is_upcoming");
            f.starts_at = at;
            return Err(f);
        }
        _ => {}
    }
    let has_formats = v.get("formats").and_then(Value::as_array).is_some_and(|a| !a.is_empty()) || v.get("url").and_then(Value::as_str).is_some();
    if !has_formats {
        return Err(Failure::new(ErrorCode::NoMedia, tr!("There's no video or audio on this page"), format!("no formats ({url})")));
    }
    Ok(Probed::Video { info: info_from_json(&v), raw: v, playlist: None, extra: vec![] })
}

#[derive(Debug, PartialEq)]
pub enum Line {
    Progress { status: String, got: f64, total: Option<f64>, fmt: String },
    File(PathBuf),
    /// The description of the format actually selected (watermarked Douyin / TikTok formats are tagged watermarked)
    Note(String),
    Other(String),
}

pub fn parse_line(l: &str) -> Line {
    if let Some(rest) = l.strip_prefix(TAG) {
        if let Some(p) = rest.strip_prefix("F|") {
            return Line::File(PathBuf::from(p.trim()));
        }
        if let Some(p) = rest.strip_prefix("N|") {
            return Line::Note(p.trim().to_string());
        }
        if let Some(p) = rest.strip_prefix("P|") {
            let f: Vec<&str> = p.split('|').collect();
            let num = |s: &str| s.trim().parse::<f64>().ok();
            if f.len() >= 5 {
                return Line::Progress {
                    status: f[0].to_string(),
                    got: num(f[1]).unwrap_or(0.0),
                    total: num(f[2]).or_else(|| num(f[3])),
                    fmt: f.get(4).unwrap_or(&"").to_string(),
                };
            }
        }
    }
    Line::Other(l.to_string())
}

pub async fn download(ctx: &Ctx, url: &str, info_json: Option<&Path>, out_dir: &Path, no_watermark: bool) -> Result<Output> {
    let snap = ctx.h.snapshot();
    let shape = Shape::of(snap.meta.as_ref());
    let tmp = temp_dir(out_dir, url, snap.req.playlist_item);
    let mp4 = !snap.req.audio_only && !shape.image && snap.req.format.as_deref().unwrap_or("MP4").eq_ignore_ascii_case("MP4");
    let r = run_download(ctx, url, info_json, out_dir, &tmp, no_watermark, shape, true).await;
    let out = match r {
        // Only formats MP4 can't hold (Theora and the like): yt-dlp's remux fails. Download in the original format, then NexusVL transcodes it to MP4 with ffmpeg (FIXES item 16).
        // Don't re-download a recorded live stream (it can't be replayed); the recorded part is already tidied in run_download
        Err(e) if mp4 && !snap.live && errors::failure_in(&e).is_some_and(|f| f.raw.to_ascii_lowercase().contains("conversion failed")) => {
            ctx.h.update(|j| j.warn(tr!("This video's format doesn't fit in MP4. Downloading it in its original format first, then converting to MP4")));
            let mut o = run_download(ctx, url, info_json, out_dir, &tmp, no_watermark, shape, false).await?;
            o.format_done = false;
            o
        }
        r => r?,
    };
    let _ = tokio::fs::remove_dir_all(&tmp).await;
    let _ = tokio::fs::remove_dir(out_dir.join(".nexusvl-tmp")).await;
    Ok(out)
}

/// Tidy up before saving as info.json for the download. A Giphy media URL returns a web page when it sees a browser-style `Accept: text/html`
/// (the downloaded .mp4 is actually 60 KB of HTML, FIXES item 8), so set it to `*/*` (which is how a browser's <video> requests it)
pub fn prepare_info(v: &mut Value) {
    fn fix(f: &mut Value) {
        let giphy = f.get("url").and_then(Value::as_str).and_then(|u| url::Url::parse(u).ok()).and_then(|u| u.host_str().map(|h| h == "giphy.com" || h.ends_with(".giphy.com"))).unwrap_or(false);
        if giphy {
            if let Some(Value::Object(h)) = f.get_mut("http_headers") {
                h.insert("Accept".into(), Value::String("*/*".into()));
                h.remove("Sec-Fetch-Mode");
            }
        }
    }
    fix(v);
    for k in ["formats", "requested_formats"] {
        if let Some(Value::Array(fs)) = v.get_mut(k) {
            for f in fs {
                fix(f);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_download(ctx: &Ctx, url: &str, info_json: Option<&Path>, out_dir: &Path, tmp: &Path, no_watermark: bool, shape: Shape, remux: bool) -> Result<Output> {
    let snap = ctx.h.snapshot();
    let live = snap.live;
    let mut req = snap.req;
    let ffmpeg = ctx.tools.path(Tool::Ffmpeg).ok();
    // Don't hand live recording to aria2c (it can't record live; yt-dlp redirects `m3u8:native` to ffmpeg anyway, so don't add it at all here)
    let aria = if ctx.settings.ytdlp_use_aria2 && !live { ctx.tools.path(Tool::Aria2).ok() } else { None };
    req.threads = req.threads.or(Some(ctx.settings.threads));
    let mut args = download_args(&req, out_dir, tmp, ffmpeg.as_deref(), aria.as_deref().map(|p| (p, ctx.settings.threads)), no_watermark, shape, remux);
    // During probing YouTube switched clients: use that set when re-parsing stale info too
    args.extend(snap.probe_args.iter().cloned());
    // Login: the temporary cookies file is only for this yt-dlp run, deleted once `_cookies` is dropped after yt-dlp exits (same on cancel)
    let (auth_args, _cookies) = ctx.auth.ytdlp()?;
    let mut c = ctx.tools.command(Tool::YtDlp)?;
    c.args(&args).args(auth_args);
    // When the bundled aria2c does the download it inherits yt-dlp's environment: tell it where the OpenSSL module is too (see tools::aria2_modules)
    if let Some(m) = aria.as_deref().and_then(crate::tools::aria2_modules) {
        c.env("OPENSSL_MODULES", m);
    }
    match info_json {
        Some(p) => c.arg("--load-info-json").arg(p),
        None => c.arg(url),
    };
    c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    // On pause/cancel the whole future is dropped: yt-dlp ends along with the ffmpeg and aria2c it started (tools::Proc)
    let mut child = crate::tools::spawn(&mut c).map_err(|e| crate::tools::spawn_failure("yt-dlp", &e))?;
    let pid = child.id();
    // Live recording: what's recorded lives in this job's intermediate directory (tidied from here next time if NexusVL exits midway); yt-dlp reports no progress when handing recording to ffmpeg, so watch the file size
    let mut watch = None;
    if live {
        ctx.note_raw(tmp);
        watch = Some(super::watch_size(ctx.h.clone(), tmp.to_path_buf()));
    }
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let err_task = tokio::spawn(async move {
        let mut buf = String::new();
        let mut r = BufReader::new(stderr).lines();
        while let Ok(Some(l)) = r.next_line().await {
            buf.push_str(&l);
            buf.push('\n');
        }
        buf
    });

    // Downloading video and audio separately gives two progress rounds; sum them by format_id
    let mut per_fmt: HashMap<String, (f64, f64)> = HashMap::new();
    let mut meter = SpeedMeter::default();
    let mut last_emit = std::time::Instant::now() - std::time::Duration::from_secs(1);
    let mut file: Option<PathBuf> = None;
    let mut merging_logged = false;
    let mut lines = BufReader::new(stdout).lines();
    // Live recording, "Stop and save" pressed: send SIGINT to yt-dlp (on Windows a Ctrl-C to its console, see tools::interrupt) and let it finish on its own; wait until at most this instant
    let mut stop_by: Option<tokio::time::Instant> = None;
    loop {
        let next = match stop_by {
            Some(t) => match tokio::time::timeout_at(t, lines.next_line()).await {
                Ok(l) => l?,
                Err(_) => {
                    // Didn't finish in time: kill the whole process tree; the recorded part is tidied by NexusVL below
                    ctx.h.update(|j| j.warn(tr!("The download engine didn't finish in time. Stopping it, and NexusVL will process what was recorded")));
                    if let Some(p) = pid {
                        crate::tools::kill_tree(p);
                    }
                    None
                }
            },
            None if live => tokio::select! {
                l = lines.next_line() => l?,
                _ = ctx.finish.cancelled() => {
                    ctx.note_stopping();
                    watch = None;
                    // If the request can't be delivered (no nexusvl to send Ctrl-C on Windows): don't wait, kill the process tree right away, and let NexusVL tidy the recorded part
                    let sent = pid.is_some_and(crate::tools::interrupt);
                    stop_by = Some(tokio::time::Instant::now() + if sent { STOP_WAIT } else { Duration::ZERO });
                    continue;
                }
            },
            None => lines.next_line().await?,
        };
        let Some(l) = next else { break };
        match parse_line(&l) {
            Line::Progress { status, got, total, fmt } => {
                let e = per_fmt.entry(fmt).or_insert((0.0, 0.0));
                e.0 = got;
                if let Some(t) = total {
                    e.1 = t;
                }
                if status == "finished" {
                    e.1 = e.1.max(got);
                }
                let got_all: f64 = per_fmt.values().map(|v| v.0).sum();
                let total_all: f64 = per_fmt.values().map(|v| v.1.max(v.0)).sum();
                let sp = meter.push(got_all);
                if last_emit.elapsed().as_millis() >= 250 || status == "finished" {
                    last_emit = std::time::Instant::now();
                    ctx.h.update(|j| {
                        j.got = mb(got_all);
                        // The estimated total only grows, to keep the progress bar from going backwards. Live recording has no total
                        if !live {
                            j.size = j.size.max(mb(total_all)).max(j.got);
                        }
                        j.speed = mb(sp);
                    });
                }
            }
            Line::File(p) => file = Some(p),
            Line::Note(n) => {
                if no_watermark && n.to_ascii_lowercase().contains("watermark") {
                    ctx.h.update(|j| j.warn(tr!("There's no watermark-free version of this video, so the watermarked one is downloaded")));
                }
            }
            Line::Other(o) => {
                if (o.contains("[Merger]") || o.contains("[VideoRemuxer]") || o.contains("[ExtractAudio]")) && !merging_logged {
                    merging_logged = true;
                    ctx.h.update(|j| {
                        j.speed = 0.0;
                        j.log(tr!("Download complete. Creating the file"));
                    });
                }
            }
        }
    }
    drop(watch);
    let status = match stop_by {
        // At wrap-up yt-dlp has already closed its output; wait at most a little longer for the process
        Some(_) => match tokio::time::timeout(Duration::from_secs(15), child.wait()).await {
            Ok(s) => Some(s?),
            Err(_) => {
                if let Some(p) = pid {
                    crate::tools::kill_tree(p);
                }
                None
            }
        },
        None => Some(child.wait().await?),
    };
    let stderr = ctx.auth.redact(&err_task.await.unwrap_or_default());
    let ok = status.is_some_and(|s| s.success());
    if live {
        // Wrap-up succeeded (stop-and-save, or the stream ended on its own): yt-dlp has tidied it and put it in the save location (a path given means it's in place).
        // Its live recording writes MPEG-TS; with video and audio as two tracks (merged by ffmpeg) it isn't converted to MP4 (YoutubeDL's fixup skips on requested_formats),
        // so the file is named .mp4 but contains TS, which QuickTime can't play (measured 2026-11-24 recording a YouTube live stream at 144p): tidy this into a real MP4 as-is
        if let Some(p) = file.filter(|p| p.exists()) {
            let p = match crate::ffmpeg::container(&ctx.tools, &p).await {
                Some(c) if c.contains("mpegts") => {
                    ctx.h.update(|j| j.log(tr!("The recording is MPEG-TS. Converting it to MP4")));
                    super::aria2::tidy_stream(&ctx.tools, &p).await?
                }
                _ => p,
            };
            return Ok(Output { path: p, format_done: true });
        }
        // Wrap-up didn't happen (killed outright, network dropped): the half-written file in the intermediate directory is what was recorded
        let why = (!ok && stop_by.is_none()).then(|| errors::classify(&stderr, url));
        return leftover(ctx, tmp, out_dir, why).await;
    }
    if !ok {
        return Err(errors::classify(&stderr, url).into());
    }
    let path = file.ok_or_else(|| anyhow!(tr!("yt-dlp didn't return a file path")))?;
    // yt-dlp prints the expected final path (after_move) even when the last step didn't produce the file:
    // most often video and audio were downloaded as separate streams and the merge needs ffmpeg, which wasn't found.
    // Never report a non-existent file as success — that lands a broken path in the library marked "done".
    if !path.exists() {
        let msg = if ffmpeg.is_none() {
            tr!("The video and audio couldn't be combined into one file because ffmpeg wasn't found. Check NexusVL's settings or reinstall NexusVL, then try again")
        } else {
            tr!("The download finished, but the final file wasn't created. Check NexusVL's settings or reinstall NexusVL, then try again")
        };
        let detail = format!("expected final file not found: {} (ffmpeg {})", path.display(), if ffmpeg.is_some() { "found" } else { "missing" });
        let mut f = Failure::new(ErrorCode::Tool, msg, detail);
        f.site = errors::site_name(url).map(str::to_string);
        return Err(f.into());
    }
    Ok(Output { path, format_done: true })
}

/// After "Stop and save", how long to wait at most for yt-dlp to wrap up (ffmpeg finishes the file, then converts the MPEG-TS to MP4 as-is; long recordings need longer)
const STOP_WAIT: Duration = Duration::from_secs(120);

/// Live recording didn't wrap up normally: tidy the recorded part in the intermediate directory into a playable file and put it in the save location. `why` is the interruption reason (absent when the user pressed stop).
/// When nothing was recorded, report the original error
async fn leftover(ctx: &Ctx, tmp: &Path, out_dir: &Path, why: Option<Failure>) -> Result<Output> {
    let raw = super::largest_file(tmp).filter(|p| std::fs::metadata(p).is_ok_and(|m| m.len() > 4096));
    let Some(raw) = raw else {
        return Err(why.map(anyhow::Error::new).unwrap_or_else(|| anyhow!(tr!("Nothing has been recorded yet"))));
    };
    if let Some(f) = &why {
        let msg = f.message.clone();
        ctx.h.update(|j| j.warn(tr!("Recording was interrupted ({reason}). What was recorded is still saved", reason = msg)));
        ctx.note_stopping();
    }
    ctx.h.update(|j| j.log(tr!("Turning what was recorded into a playable file")));
    let snap = ctx.h.snapshot();
    let stem = if snap.untitled { raw.file_name().map(|n| n.to_string_lossy().split('.').next().unwrap_or("").to_string()).unwrap_or_default() } else { snap.title.clone() };
    let path = crate::ffmpeg::tidy_recording(&ctx.tools, &raw, None, out_dir, &stem).await?;
    let _ = tokio::fs::remove_dir_all(tmp).await;
    Ok(Output { path, format_done: true })
}

/// For titles: fall back to the host when nothing was read.
pub fn title_or(info: &MediaInfo, fallback: &str) -> String {
    info.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| fallback.to_string())
}

pub fn fmt_label(req: &AddRequest, info: &MediaInfo) -> String {
    if req.audio_only {
        // The UI splits this string on " · "; keep the separator outside
        return format!("{} · {}", req.format.clone().unwrap_or_else(|| "MP3".into()), tr!("High quality"));
    }
 let f = req.format.clone().filter(|f| f != "Keep original format" && f != "").unwrap_or_else(|| info.ext.clone().unwrap_or_default().to_uppercase());
    match info.height {
        Some(h) => format!("{f} · {h}p"),
        None => f,
    }
}

pub fn dur_label(info: &MediaInfo) -> String {
    info.duration.map(clock).unwrap_or_default()
}

pub fn default_name(info: &MediaInfo) -> String {
    safe_name(info.title.as_deref().unwrap_or("video"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_progress() {
        let l = "CAPTAE|P|downloading|1048576|10485760|NA|137";
        assert_eq!(parse_line(l), Line::Progress { status: "downloading".into(), got: 1048576.0, total: Some(10485760.0), fmt: "137".into() });
        let l = "CAPTAE|P|downloading|100|NA|2000.5|251";
        assert!(matches!(parse_line(l), Line::Progress { total: Some(t), .. } if t == 2000.5));
        assert_eq!(parse_line("CAPTAE|F|/a/b.mp4"), Line::File("/a/b.mp4".into()));
        assert!(matches!(parse_line("[download] foo"), Line::Other(_)));
    }
    #[test]
    fn selectors() {
        let mut r = AddRequest::default();
        assert_eq!(format_selector(&r, false, false), "bv*+ba/b");
        r.quality = Some("1080p".into());
        assert_eq!(format_selector(&r, false, false), "bv*[height<=1080]+ba/b[height<=1080]/bv*+ba/b");
        // A portrait "1080p" means width 1080 (qualities named by the short side)
        assert_eq!(format_selector(&r, false, true), "bv*[width<=1080]+ba/b[width<=1080]/bv*+ba/b");
        r.audio_only = true;
        assert_eq!(format_selector(&r, false, false), "ba/b");
        assert_eq!(format_selector(&r, true, false), "ba[format_note!*=watermark]/b[format_note!*=watermark]/ba/b");
    }
    #[test]
    fn youtube_links() {
        assert_eq!(youtube_id("https://www.youtube.com/watch?v=mC73amqYFpQ&t=3s").as_deref(), Some("mC73amqYFpQ"));
        assert_eq!(youtube_id("https://youtu.be/eXOYqJ6XdqA?si=x").as_deref(), Some("eXOYqJ6XdqA"));
        assert_eq!(youtube_id("https://m.youtube.com/shorts/3xEXpOE92VE").as_deref(), Some("3xEXpOE92VE"));
        assert_eq!(youtube_id("https://www.youtube.com/@someone"), None);
        assert_eq!(youtube_id("https://vimeo.com/1084537"), None);
        let p = youtube_list_of("https://www.youtube.com/watch?v=M7XYiGAYKJ4&list=PLx0sYbCqOb8TBPRdmBHs5Iftvv9TPboYG&index=2").unwrap();
        assert_eq!(p.url, "https://www.youtube.com/playlist?list=PLx0sYbCqOb8TBPRdmBHs5Iftvv9TPboYG");
        assert!(youtube_list_of("https://www.youtube.com/watch?v=M7XYiGAYKJ4").is_none());
        assert!(youtube_list_of("https://www.youtube.com/playlist?list=PLabc").is_none());
    }

    #[test]
    fn playlists() {
        use serde_json::json;
        // Multi-video post: entries are already resolved (have formats) and share the post's URL → download by index
        let tweet = json!({"_type": "playlist", "id": "2108384911245869197", "title": "Higgsfield - post",
            "entries": [
                {"id": "1", "title": "Higgsfield - post #1", "duration": 12.5, "thumbnail": "https://pbs.twimg.com/a.jpg", "webpage_url": "https://twitter.com/higgsfield/status/2108384911245869197", "formats": [{"url": "https://video.twimg.com/a.mp4"}]},
                {"id": "2", "title": "Higgsfield - post #2", "duration": 8.0, "webpage_url": "https://twitter.com/higgsfield/status/2108384911245869197", "formats": [{"url": "https://video.twimg.com/b.mp4"}]}
            ]});
        let u = "https://x.com/higgsfield/status/2108384911245869197";
        let Ok(Interp::Done(Probed::List { title, entries, .. })) = interpret(tweet.clone(), u, None, false) else { panic!() };
        assert_eq!(title.as_deref(), Some("Higgsfield - post"));
        assert_eq!(entries.len(), 2);
        assert_eq!((entries[1].n, entries[1].item, entries[1].dur), (2, Some(2), Some(8.0)));
        assert_eq!(entries[0].thumb.as_deref(), Some("https://pbs.twimg.com/a.jpg"));
        // Chose item 2: the result of --playlist-items 2 has only one entry left
        let one = json!({"_type": "playlist", "entries": [tweet["entries"][1].clone()]});
        let Ok(Interp::Done(Probed::Video { info, .. })) = interpret(one, u, Some(2), false) else { panic!() };
        assert_eq!(info.title.as_deref(), Some("Higgsfield - post #2"));
        // YouTube playlist (--flat-playlist): entries are just links → each downloads its own URL
        let yt = json!({"_type": "playlist", "title": "Mix", "entries": [
            {"_type": "url", "ie_key": "Youtube", "id": "mC73amqYFpQ", "url": "https://www.youtube.com/watch?v=mC73amqYFpQ", "title": "A", "duration": 61.0, "thumbnails": [{"url": "https://i.ytimg.com/vi/mC73amqYFpQ/hq.jpg"}]},
            {"_type": "url", "ie_key": "Youtube", "id": "eXOYqJ6XdqA", "url": "https://www.youtube.com/watch?v=eXOYqJ6XdqA", "title": "B"}
        ]});
        let Ok(Interp::Done(Probed::List { entries, .. })) = interpret(yt, "https://www.youtube.com/playlist?list=PLx", None, false) else { panic!() };
        assert_eq!((entries[0].url.as_str(), entries[0].item), ("https://www.youtube.com/watch?v=mC73amqYFpQ", None));
        assert_eq!(entries[0].thumb.as_deref(), Some("https://i.ytimg.com/vi/mC73amqYFpQ/hq.jpg"));
        // Only one entry, and it's a link: follow that one
        let single_link = json!({"_type": "playlist", "entries": [{"_type": "url", "url": "https://www.youtube.com/watch?v=mC73amqYFpQ"}]});
        assert!(matches!(interpret(single_link, "https://x", None, false), Ok(Interp::Follow(u)) if u.ends_with("mC73amqYFpQ")));
        // Empty list
        assert_eq!(interpret(json!({"_type": "playlist", "entries": []}), "https://x", None, false).err().unwrap().code, ErrorCode::NoMedia);
    }

    #[test]
    fn live_checks() {
        use serde_json::json;
        let live = json!({"id": "x", "title": "Live", "live_status": "is_live", "formats": [{"url": "https://a/b.m3u8"}]});
        assert_eq!(single(live.clone(), "https://www.youtube.com/watch?v=x", false).err().unwrap().code, ErrorCode::Live);
        assert!(single(live, "https://www.youtube.com/watch?v=x", true).is_ok());
        let soon = json!({"id": "x", "live_status": "is_upcoming", "release_timestamp": 4_102_444_800i64});
        let f = single(soon, "https://www.youtube.com/watch?v=x", false).err().unwrap();
        assert_eq!((f.code, f.starts_at), (ErrorCode::LiveUpcoming, Some(4_102_444_800_000)));
        assert!(f.to_json()["startsAt"].is_i64());
        assert_eq!(single(json!({"id": "x", "formats": []}), "https://a", false).err().unwrap().code, ErrorCode::NoMedia);
    }

    /// FIXES item 10: with no duration, recognize live by extractor name (huya-61010b is HuyaLive / huya:live)
    #[test]
    fn live_extractor_names() {
        use serde_json::json;
        assert!(live_extractor(&json!({"extractor_key": "HuyaLive", "extractor": "huya:live"})));
        assert!(live_extractor(&json!({"extractor_key": "X", "extractor": "afreecatv:live"})));
        // A name that happens to contain the letters live doesn't count
        assert!(!live_extractor(&json!({"extractor_key": "OliveTV", "extractor": "olivetv"})));
        assert!(!live_extractor(&json!({"extractor_key": "VideoDelivery", "extractor": "videodelivery"})));
        assert!(!live_extractor(&json!({"extractor_key": "Odnoklassniki", "extractor": "Odnoklassniki"})));
    }

    /// FIXES items 2, 4: Dailymotion API error codes (raw text read 2026-11-24 with embedder and locale=en)
    #[test]
    fn dailymotion_codes() {
        let u = "https://www.dailymotion.com/video/x8qckyq";
        // dailymotion-c34624: yt-dlp says "Konten pribadi"; the API says DM020 private
        let (c, m) = dailymotion_code("DM020", "Private content.", "We're sorry, but we cannot display this content because it has been labelled private by its author.", u).unwrap();
        assert_eq!((c, m.as_str()), (ErrorCode::NeedLogin, "This is a private video. You need to sign in to an account that has access"));
        // dailymotion-e539f8: channel not live
        assert_eq!(dailymotion_code("DM003", "Channel offline.", "Follow jovempannews to receive updates about upcoming live streams.", u).unwrap().0, ErrorCode::LiveUpcoming);
        // DM016 without embedder: the creator only allows playback on the Dailymotion website
        assert_eq!(dailymotion_code("DM016", "Content not Available", "The video you requested cannot be displayed on this website. trans7officialstream has limited its access to Dailymotion.", u).unwrap().0, ErrorCode::Unsupported);
        // Unseen code: classify by the English raw text; if it can't be classified, leave it unchanged
        assert_eq!(dailymotion_code("DM099", "This video is not available from your location", "", u).unwrap().0, ErrorCode::Geo);
        assert!(dailymotion_code("DM098", "Something odd", "", u).is_none());
    }

    #[test]
    fn flaky_youtube_errors() {
        let f = errors::classify("ERROR: [youtube] mC73amqYFpQ: This video is not available", "https://www.youtube.com/watch?v=mC73amqYFpQ");
        assert!(youtube_flaky(&f));
        let f = errors::classify("ERROR: [youtube] 3xEXpOE92VE: Requested format is not available. Use --list-formats for a list of available formats", "https://www.youtube.com/watch?v=3xEXpOE92VE");
        assert!(youtube_flaky(&f));
        let f = errors::classify("ERROR: [youtube] mC73amqYFpQ: The page needs to be reloaded.", "https://www.youtube.com/watch?v=mC73amqYFpQ");
        assert!(youtube_flaky(&f) && f.code.transient());
        let f = errors::classify("ERROR: [youtube] x: Private video. Sign in if you've been granted access to this video", "https://www.youtube.com/watch?v=x");
        assert!(!youtube_flaky(&f));
    }

    #[test]
    fn info_json_without_login_cookies() {
        use crate::login::{Auth, Cookie};
        use serde_json::json;
        let ck = |n: &str, v: &str, d: &str| Cookie { name: n.into(), value: v.into(), domain: d.into(), path: "/".into(), secure: true, http_only: true, host_only: false, expires: None };
        let auth = Auth { cookies: vec![ck("SESSDATA", "sess-secret-1", ".bilibili.com"), ck("cf_clearance", "cf-secret-22", ".example.com")], ..Default::default() };
        let mut v = json!({
            "id": "1", "url": "https://example.com/v.mp4",
            "cookies": "cf_clearance=cf-secret-22; Domain=.example.com; Path=/; Secure; Expires=1795450609; seen=1; Domain=example.com; Path=/",
            "http_headers": {"User-Agent": "x", "Cookie": "SESSDATA=sess-secret-1"},
            "formats": [{"url": "https://api.bilibili.com/a", "cookies": "SESSDATA=\"sess-secret-1\"; Domain=.bilibili.com; Path=/; Secure; buvid3=keep-me; Domain=.bilibili.com; Path=/"},
                        {"url": "https://cdn.example.com/b", "cookies": "SESSDATA=other-value-9; Domain=.bilibili.com; Path=/"}]
        });
        strip_auth_cookies(&mut v, &auth);
        let text = v.to_string();
        assert!(!text.contains("sess-secret-1") && !text.contains("cf-secret-22"), "{text}");
        // Keep what the site planted on its own
        assert_eq!(v["cookies"], "seen=1; Domain=example.com; Path=/");
        assert_eq!(v["formats"][0]["cookies"], "buvid3=keep-me; Domain=.bilibili.com; Path=/");
        // Also strip ones whose name and domain both match (value replaced by the site); delete the field if it's empty
        assert!(v["formats"][1].get("cookies").is_none());
        assert!(v["http_headers"].get("Cookie").is_none());
        // With no login state, leave it untouched
        let mut w = json!({"cookies": "a=b; Domain=x.com"});
        strip_auth_cookies(&mut w, &Auth::default());
        assert_eq!(w["cookies"], "a=b; Domain=x.com");
    }

    /// Probing with a login: the temporary cookies file is mode 600 and has content while yt-dlp runs; deleted when done; no cookie value in the raw error.
    /// Try GNU's `stat -c` (Linux) first, then BSD's `stat -f` (macOS): reversed, GNU stat's -f looks at the filesystem, doesn't error, and the fallback never triggers.
    /// Only runs on unix: checks file mode 600 (on Windows temp files live in the user's own data directory and there's no such check)
    #[cfg(unix)]
    #[tokio::test]
    async fn probe_with_login_cleans_up() {
        use crate::login::{Auth, Cookie};
        let dir = tempfile::tempdir().unwrap();
        let seen = dir.path().join("seen.txt");
        // Fake yt-dlp: record the --cookies file's mode, contents, and location, then error with a cookie value in it
        let fake = dir.path().join("yt-dlp");
        let script = format!(
            "#!/bin/sh\nf=''; prev=''\nfor a in \"$@\"; do if [ \"$prev\" = \"--cookies\" ]; then f=\"$a\"; fi; prev=\"$a\"; done\n\
             echo \"path=$f\" > '{0}'\necho \"mode=$(stat -c %a \"$f\" 2>/dev/null || stat -f %Lp \"$f\")\" >> '{0}'\ncat \"$f\" >> '{0}'\necho \"args=$*\" >> '{0}'\n\
             echo 'ERROR: [BiliBili] 1: HTTP Error 403: Forbidden (sent SESSDATA=sess-secret-1)' >&2\nexit 1\n",
            seen.display()
        );
        crate::tools::testkit::write_script(&fake, &script);
        let s = crate::config::Settings { ytdlp_path: fake.display().to_string(), proxy_mode: "none".into(), ..Default::default() };
        let tools = Toolbox::from_settings(&s, None, None);
        let ck = Cookie { name: "SESSDATA".into(), value: "sess-secret-1".into(), domain: ".bilibili.com".into(), path: "/".into(), secure: true, http_only: true, host_only: false, expires: None };
        let auth_dir = dir.path().join("work/auth");
        let auth = Auth { cookies: vec![ck], user_agent: Some(crate::login::safari_ua_for("27.2")), impersonate: Some("safari:macos".into()), browser: None, from: "test".into(), dir: auth_dir.clone() };
        let headers = BTreeMap::new();
        let note = |_: String| {};
        let pr = ProbeReq { url: "https://www.bilibili.com/video/BV121yjzQEWf", headers: &headers, item: None, record_live: false, note: &note, auth: Some(&auth), extra: vec![] };
        let f = probe_url(&tools, &reqwest::Client::new(), &pr).await.unwrap_err();
        assert!(!f.raw.contains("sess-secret-1") && !f.message.contains("sess-secret-1"), "{f:?}");
        assert!(f.raw.contains("SESSDATA=***"), "{}", f.raw);
        let seen = std::fs::read_to_string(&seen).unwrap();
        assert!(seen.contains("mode=600"), "{seen}");
        assert!(seen.contains(".bilibili.com\tTRUE\t/\tTRUE\t0\tSESSDATA\tsess-secret-1"), "{seen}");
        assert!(seen.contains("--user-agent Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.2 Safari/605.1.15 --impersonate safari:macos"), "{seen}");
        let used = seen.lines().find_map(|l| l.strip_prefix("path=")).unwrap();
        assert!(used.starts_with(&auth_dir.display().to_string()));
        assert!(!Path::new(used).exists(), "deleted when yt-dlp exits");
        assert_eq!(std::fs::read_dir(&auth_dir).unwrap().count(), 0);
    }

    /// Phase 3 FIXES item 7: recognize preview clips at probe time (fields taken from raw JSON read 2026-11-24 with the bundled yt-dlp)
    #[test]
    fn previews() {
        use serde_json::json;
        // soundcloud-846f28: a SoundCloud Go+ track, every format is preview
        let sc = json!({"id": "2439118695", "extractor_key": "Soundcloud", "duration": 30.0, "vcodec": "none", "acodec": "mp3", "format_id": "http_mp3_1_0_preview",
            "formats": [{"format_id": "hls_mp3_1_0_preview", "vcodec": "none", "url": "https://cf-hls-media.sndcdn.com/playlist/0/30/C4rmdfHXMaI5.128.mp3/playlist.m3u8"},
                        {"format_id": "http_mp3_1_0_preview", "vcodec": "none", "url": "https://cf-preview-media.sndcdn.com/preview/0/30/C4rmdfHXMaI5.128.mp3"}]});
        let f = preview("https://soundcloud.com/tomorrowxtogether/angel-bite", &sc).unwrap();
        assert_eq!((f.code, f.code.action()), (ErrorCode::NeedLogin, "login"));
        assert_eq!(f.message, "This is members-only content. Without signing in, you only get an audio preview of 30 seconds. For the full version, sign in to a SoundCloud account with a membership");
        // ximalaya-b5dfef: a paid Ximalaya audiobook, format_note: Sample
        let xm = json!({"id": "573096483", "duration": 180, "vcodec": "none", "format_id": "vip", "format_note": "Sample",
            "formats": [{"format_id": "vip", "format_note": "Sample", "vcodec": "none", "url": "http://audiofreepay.ali.xmcdn.com/download/1.0.0/storages/99c9-audiopay/62/D9/GKwRINsHCwReAFDeOwGpFfg7-aacv2-48K_preview_1138282.m4a"}]});
        assert_eq!(preview("https://www.ximalaya.com/sound/573096483", &xm).unwrap().message, "This is members-only content. Without signing in, you only get an audio preview of 3 minutes. For the full version, sign in to a Ximalaya account with a membership");
        // 163-bca24d: a NetEase Cloud VIP song, metadata says 320 s, the stream given is only 481115 bytes at 128 kbps (30 s)
        let ne = json!({"id": "287398", "duration": 320, "vcodec": "none", "acodec": "mp3", "abr": 128, "tbr": 128, "filesize": 481115, "format_id": "standard",
            "formats": [{"format_id": "standard", "vcodec": "none", "acodec": "mp3", "abr": 128, "filesize": 481115, "url": "http://m802.music.126.net/x.mp3"}]});
        assert_eq!(preview("https://music.163.com/#/song?id=287398", &ne).unwrap().message, "This is members-only content. Without signing in, you only get an audio preview of 30 seconds. For the full version, sign in to a NetEase Cloud Music account with a membership");
        // An ordinary song or ordinary video doesn't count
        let ok = json!({"duration": 320, "vcodec": "none", "abr": 128, "filesize": 5_120_000, "formats": [{"format_id": "standard", "vcodec": "none", "url": "https://a/x.mp3"}]});
        assert!(preview("https://music.163.com/#/song?id=1", &ok).is_none());
        let yt = json!({"duration": 212, "vcodec": "avc1", "formats": [{"format_id": "18", "url": "https://rr3---sn.googlevideo.com/videoplayback"}, {"format_id": "140", "vcodec": "none", "url": "https://rr3---sn.googlevideo.com/videoplayback"}]});
        assert!(preview("https://www.youtube.com/watch?v=dQw4w9WgXcQ", &yt).is_none());
        // youtube-f7f8d2: a paid movie; yt-dlp reads the trailer (different ID)
        let movie = json!({"id": "XbR2BJZyaRo", "extractor_key": "Youtube", "duration": 147, "title": "KUNG FU PANDA 4", "channel": "YouTube Movies"});
        let f = youtube_paid("https://www.youtube.com/watch?v=TrD-Woa_8Rk", &movie).unwrap();
        assert_eq!((f.code, f.message.as_str()), (ErrorCode::Drm, "This is a paid movie. Without buying it, you only get the trailer (2 min 27 sec). The full movie is copy-protected (DRM), so NexusVL can't download it"));
        assert!(youtube_paid("https://www.youtube.com/watch?v=XbR2BJZyaRo", &movie).is_none());
        // Playlist embed URL /embed/videoseries: "videoseries" in the path is exactly 11 characters, looking like a video ID.
        // We read the entry it followed to, comparing against the actually-read URL, so it won't falsely report a paid movie
        assert!(youtube_paid("https://www.youtube.com/watch?v=XbR2BJZyaRo", &movie).is_none() && youtube_id("https://www.youtube.com/embed/videoseries?list=PLx").as_deref() == Some("videoseries"));
        assert_eq!(human_len(4849.0), "80 min 49 sec");
        assert_eq!(human_len(300.0), "5 minutes");
    }

    /// FIXES item 6: a file the generic extractor took as a direct link, peeking at the first bytes
    #[test]
    fn file_magic() {
        assert_eq!(magic(b"%PDF-1.7\n%\xe2\xe3"), Magic::Not("PDF document"));
        assert_eq!(magic(b"PK\x03\x04\x14\x00\x00\x00"), Magic::Not("archive"));
        assert_eq!(magic("{\"code\":-404,\"message\":\"nothing here\"}".as_bytes()), Magic::Not("data (JSON)"));
        assert_eq!(magic(b"<!DOCTYPE html><html>"), Magic::Not("web page"));
        assert_eq!(magic(b"5f32a366  yt-dlp\n0123abcd  yt-dlp.exe\n"), Magic::Not("text"));
        assert_eq!(magic(b"\x00\x00\x00\x20ftypisom\x00\x00\x02\x00"), Magic::Media);
        assert_eq!(magic(&[0x1a, 0x45, 0xdf, 0xa3, 0x01]), Magic::Media);
        assert_eq!(magic(b"ID3\x04\x00"), Magic::Media);
        assert_eq!(magic(&[0xff, 0xfb, 0x90, 0x64]), Magic::Media);
        assert_eq!(magic(&[0xff, 0xd8, 0xff, 0xe0]), Magic::Media);
        assert_eq!(magic(&[0x00, 0x01, 0x02, 0x9f, 0x80]), Magic::Unknown);
    }

    /// FIXES item 14: a YouTube channel homepage's "entries" are tabs (youtube-a237de's raw JSON has three nested playlists)
    #[test]
    fn channel_tabs() {
        use serde_json::json;
        let ch = json!({"_type": "playlist", "id": "UCBR8-60-B28hp2BmDPdntcQ", "title": "YouTube", "channel": "YouTube", "webpage_url": "https://www.youtube.com/@YouTube",
            "entries": [{"_type": "playlist", "id": "UCBR8-60-B28hp2BmDPdntcQ", "title": "YouTube - Videos"},
                        {"_type": "playlist", "id": "UCBR8-60-B28hp2BmDPdntcQ", "title": "YouTube - Live"},
                        {"_type": "playlist", "id": "UCBR8-60-B28hp2BmDPdntcQ", "title": "YouTube - Shorts"}]});
        let Ok(Interp::Tab { url, channel, label }) = interpret(ch.clone(), "https://www.youtube.com/@YouTube", None, false) else { panic!() };
        assert_eq!(label, "Videos");
        assert_eq!((url.as_str(), channel.as_str()), ("https://www.youtube.com/@YouTube/videos", "YouTube"));
        // x-86abcd: t.co → bit.ly → channel page, using the URL yt-dlp finally lands on
        assert!(matches!(interpret(ch, "https://t.co/CjqYlRu1cK", None, false), Ok(Interp::Tab { url, .. }) if url == "https://www.youtube.com/@YouTube/videos"));
        let c2 = json!({"_type": "playlist", "webpage_url": "https://www.youtube.com/channel/UCabc/featured", "entries": [{"_type": "url", "url": "https://www.youtube.com/channel/UCabc/videos"}, {"_type": "url", "url": "https://www.youtube.com/channel/UCabc/shorts"}]});
        assert!(matches!(interpret(c2, "https://www.youtube.com/channel/UCabc", None, false), Ok(Interp::Tab { url, .. }) if url == "https://www.youtube.com/channel/UCabc/videos"));
        // A Shorts-only channel: read the Shorts tab, not the nonexistent "Videos" tab
        let shorts = json!({"_type": "playlist", "channel": "S", "webpage_url": "https://www.youtube.com/@onlyshorts", "entries": [{"_type": "playlist", "title": "S - Shorts"}, {"_type": "playlist", "title": "S - Live"}]});
        assert!(matches!(interpret(shorts, "https://www.youtube.com/@onlyshorts", None, false), Ok(Interp::Tab { url, label: "Shorts", .. }) if url == "https://www.youtube.com/@onlyshorts/shorts"));
        // An ordinary playlist is unaffected
        let pl = json!({"_type": "playlist", "webpage_url": "https://www.youtube.com/playlist?list=PLx", "entries": [{"_type": "url", "url": "https://www.youtube.com/watch?v=mC73amqYFpQ"}, {"_type": "url", "url": "https://www.youtube.com/watch?v=eXOYqJ6XdqA"}]});
        assert!(matches!(interpret(pl, "https://www.youtube.com/playlist?list=PLx", None, false), Ok(Interp::Done(Probed::List { .. }))));
    }

    /// FIXES item 18: Bilibili multi-part (bilibili-d0e5fb, entries of --yes-playlist --flat-playlist are ?p=1, ?p=2)
    /// Integration-and-wrap-up item 4: for a Bilibili link with `?p=`, how many parts the part list has (JSON from the API); a one-part video doesn't count as multi-part
    #[test]
    fn bilibili_part_count() {
        let v = serde_json::json!({"code": 0, "message": "0", "data": [{"cid": 1, "page": 1, "part": "a", "duration": 60}, {"cid": 2, "page": 2, "part": "b", "duration": 70}, {"cid": 3, "page": 3, "part": "c", "duration": 80}]});
        assert_eq!(pagelist_count(&v), Some(3));
        assert_eq!(pagelist_count(&serde_json::json!({"code": -404, "message": "nothing here"})), None);
        assert_eq!(pagelist_count(&serde_json::json!({"code": 0, "data": []})), None);
        let r = bilibili_set_of("https://www.bilibili.com/video/BV1LpD3YsETa?p=3").unwrap();
        assert_eq!((r.index, r.count), (Some(3), None));
        // Marked live: at download time yt-dlp reads is_live and hands off to ffmpeg to keep recording
        let mut v = serde_json::json!({"id": "x", "duration": 0.0, "url": "https://a/live.m3u8", "title": "christmas lofi radio 🎄 cozy ambience 2026-11-24 06:11"});
        mark_live(&mut v);
        assert_eq!((v["is_live"].as_bool(), v["live_status"].as_str(), v.get("duration")), (Some(true), Some("is_live"), None));
        // yt-dlp already appended a date to the title during probing and will again at download; strip the one added during probing before saving
        assert_eq!(v["title"].as_str(), Some("christmas lofi radio 🎄 cozy ambience"));
        assert_eq!(strip_live_date("2026 year-end stream"), "2026 year-end stream");
    }

    #[test]
    fn bilibili_multi_part() {
        use serde_json::json;
        assert!(bilibili_parts("https://www.bilibili.com/video/BV1LpD3YsETa/"));
        assert!(!bilibili_parts("https://www.bilibili.com/video/BV1LpD3YsETa/?p=2"));
        assert!(!bilibili_parts("https://www.bilibili.com/bangumi/play/ep123"));
        let r = bilibili_set_of("https://www.bilibili.com/video/BV1LpD3YsETa/?p=2&spm_id_from=333").unwrap();
        assert_eq!((r.id.as_str(), r.url.as_str()), ("BV1LpD3YsETa", "https://www.bilibili.com/video/BV1LpD3YsETa/?spm_id_from=333"));
        assert!(bilibili_set_of("https://www.bilibili.com/video/BV1LpD3YsETa/").is_none());
        let v = json!({"_type": "playlist", "id": "BV1LpD3YsETa", "title": "Tutorial: how to split a Bilibili video into parts", "entries": [
            {"_type": "url", "ie_key": "BiliBili", "url": "https://www.bilibili.com/video/BV1LpD3YsETa?p=1"},
            {"_type": "url", "ie_key": "BiliBili", "url": "https://www.bilibili.com/video/BV1LpD3YsETa?p=2"}]});
        let Ok(Interp::Done(Probed::List { entries, .. })) = interpret(v, "https://www.bilibili.com/video/BV1LpD3YsETa/", None, false) else { panic!() };
        assert_eq!(entries.len(), 2);
        assert_eq!((entries[1].url.as_str(), entries[1].item), ("https://www.bilibili.com/video/BV1LpD3YsETa?p=2", None));
    }

    /// FIXES items 8, 16 and portrait: download args
    #[test]
    fn args_shape() {
        let r = AddRequest { format: Some("MP4".into()), quality: Some("1080p".into()), ..Default::default() };
        let tmp = temp_dir(Path::new("/o"), "https://archive.org/details/Popeye_forPresident", None);
        assert!(tmp.starts_with("/o/.nexusvl-tmp/") && tmp != Path::new("/o/.nexusvl-tmp"));
        assert_eq!(tmp, temp_dir(Path::new("/o"), "https://archive.org/details/Popeye_forPresident", None), "resuming after a pause still uses the same directory");
        let a = download_args(&r, Path::new("/o"), &tmp, None, None, false, Shape::default(), true);
        let at = |k: &str| a.iter().position(|x| x == k).map(|i| a[i + 1].clone());
        // When the codec is unknown, sort by container: mp4 before ogv
        assert_eq!(at("-S").as_deref(), Some("vcodec:h264,ext:mp4:m4a,res,acodec:m4a"));
        assert_eq!(at("--remux-video").as_deref(), Some("mp4"));
        assert_eq!(at("-P").as_deref(), Some("/o"));
        assert!(a.contains(&format!("temp:{}", tmp.display())));
        // Re-download after a failed remux: don't let yt-dlp remux, hand it to NexusVL
        let a = download_args(&r, Path::new("/o"), &tmp, None, None, false, Shape::default(), false);
        assert!(!a.contains(&"--remux-video".to_string()) && !a.contains(&"--merge-output-format".to_string()));
        // A single image: don't put it into MP4
        let a = download_args(&r, Path::new("/o"), &tmp, None, None, false, Shape { vertical: false, image: true }, true);
        assert!(!a.contains(&"-S".to_string()) && !a.contains(&"--remux-video".to_string()));
        // Portrait: select by width
        let a = download_args(&r, Path::new("/o"), &tmp, None, None, false, Shape { vertical: true, image: false }, true);
        assert!(a.iter().any(|x| x.contains("[width<=1080]")));
        let info = MediaInfo { width: Some(864), height: Some(1920), ext: Some("mp4".into()), ..Default::default() };
        assert!(Shape::of(Some(&info)).vertical);
        let pic = MediaInfo { ext: Some("jpg".into()), ..Default::default() };
        assert!(Shape::of(Some(&pic)).image && !Shape::of(None).image);
    }

    /// giphy-1d28e6: the media URL returns a web page when it sees Accept: text/html
    #[test]
    fn giphy_accept() {
        use serde_json::json;
        let mut v = json!({"url": "https://media0.giphy.com/media/v1.x/TkpA7ELrXTnueydAqv/giphy1080p.mp4?cc=en", "http_headers": {"Accept": "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8", "Sec-Fetch-Mode": "navigate", "Referer": "https://giphy.com/clips/x"},
            "formats": [{"url": "https://media0.giphy.com/media/v1.x/a/giphy.mp4", "http_headers": {"Accept": "text/html", "Sec-Fetch-Mode": "navigate"}}]});
        prepare_info(&mut v);
        assert_eq!(v["http_headers"]["Accept"], "*/*");
        assert!(v["http_headers"].get("Sec-Fetch-Mode").is_none() && v["http_headers"]["Referer"] == "https://giphy.com/clips/x");
        assert_eq!(v["formats"][0]["http_headers"]["Accept"], "*/*");
        let mut yt = json!({"url": "https://rr3---sn.googlevideo.com/videoplayback", "http_headers": {"Accept": "text/html"}});
        prepare_info(&mut yt);
        assert_eq!(yt["http_headers"]["Accept"], "text/html", "other sites are left alone");
    }

    #[test]
    fn args_audio() {
        let r = AddRequest { audio_only: true, format: Some("MP3".into()), ..Default::default() };
        let a = download_args(&r, Path::new("/o"), Path::new("/o/.nexusvl-tmp/x"), None, None, false, Shape::default(), true);
        assert!(a.windows(2).any(|w| w[0] == "--audio-format" && w[1] == "mp3"));
        assert!(a.contains(&"-x".to_string()));
    }
}
