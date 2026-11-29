//! Download only a short opening segment, for batch tests over hundreds of sites (command line `nexusvl download <link> --sample <MB> --json`, plan section 4).
//!
//! Reading info and the real download go through the same logic (error codes, YouTube client switching, playlists, proxies), but don't enter the queue or the library:
//! - Web pages (yt-dlp): read the info first, then `--load-info-json` plus `--download-sections "*0-N"` to download only the first N seconds.
//!   N is converted from MB by the chosen format's bitrate (3–120 seconds); a video shorter than N is downloaded whole. The cut is done by ffmpeg, so the resulting file is complete.
//!   Not `--max-filesize`: it skips large files entirely instead of truncating them
//! - Direct links: probe the same way as the aria2 engine (HEAD), then download only the first N MB with a Range. For MP4 / MOV and the like, which put the index at the end of the file,
//!   the opening segment can't be read, so ffmpeg is used to cut the first N MB from the URL instead (ffmpeg reads the index itself)
//! - M3U8: choose the best quality, download segments in order until N MB is collected, then wrap into MP4 with ffmpeg
//!
//! After downloading, ffprobe checks the file can be read.

use crate::detect::{self, Kind};
use crate::engine::{aria2, hls, ytdlp};
use crate::errors::{self, ErrorCode, Failure};
use crate::model::AddRequest;
use crate::tools::{run_full, Tool, Toolbox};
use crate::tr;
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

pub struct Opts {
    pub url: String,
    /// How many MB to download (1 MB = 1,000,000 bytes)
    pub mb: f64,
    /// The sample goes under this directory (a subdirectory per run)
    pub dir: PathBuf,
    pub headers: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Sampled {
    /// page / hls / file
    pub kind: &'static str,
    /// How it was cut: ytdlp-sections (yt-dlp downloads only the start) / ytdlp-whole (the video is short, downloaded whole) /
    /// range (direct-link Range) / whole (the whole direct-link file is smaller than N MB) / ffmpeg (direct link cut with ffmpeg) / hls-segments
    pub method: &'static str,
    pub title: Option<String>,
    pub path: PathBuf,
    pub bytes: u64,
    /// What ffprobe read: kind, format, duration, resolution, codecs
    pub media: crate::ffmpeg::Probe,
    /// How many entries a playlist / multi-video post has (only the first was downloaded)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entries: Option<usize>,
    /// Notes along the way (automatic retries, client switching, which quality was chosen…)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
}

fn io_fail(e: std::io::Error) -> Failure {
    errors::from_io(&e).unwrap_or_else(|| Failure::new(ErrorCode::Unknown, tr!("Couldn't write the sample file"), e.to_string()))
}

/// Download a short segment. On failure, give the classified reason. The whole run takes at most 900 seconds (the test script waits 960 seconds; at the limit yt-dlp and ffmpeg are ended together)
pub async fn run(tools: &Toolbox, http: &reqwest::Client, o: &Opts) -> Result<Sampled, Failure> {
    // Normalize redirect wrappers, the Bilibili language prefix, Dropbox share pages and Commons file pages first (same as a real download)
    let o = &Opts { url: detect::canonical(&o.url), mb: o.mb, dir: o.dir.clone(), headers: o.headers.clone() };
    match tokio::time::timeout(Duration::from_secs(900), run_inner(tools, http, o)).await {
        Ok(r) => r,
        Err(_) => Err(Failure::new(ErrorCode::Network, tr!("The sample still wasn't downloaded after 900 seconds. The network may be unstable"), format!("sample timed out after 900s: {}", o.url))),
    }
}

async fn run_inner(tools: &Toolbox, http: &reqwest::Client, o: &Opts) -> Result<Sampled, Failure> {
    let d = detect::detect(&o.url).ok_or_else(|| Failure::new(ErrorCode::Unsupported, tr!("The link is incomplete. Check that you copied the https:// at the start"), format!("invalid url: {}", o.url)))?;
    let key = crate::util::url_key(&o.url);
    let dir = o.dir.join(format!("{}-{}", crate::util::now_ms(), &key[..8]));
    tokio::fs::create_dir_all(&dir).await.map_err(io_fail)?;
    let max = (o.mb.max(0.1) * 1e6) as u64;
    let notes = Mutex::new(vec![]);
    let r = match d.kind {
        Kind::Page => page(tools, http, o, &dir, max, &notes).await,
        Kind::Hls => hls_sample(tools, http, &o.url, &o.headers, &dir, max, &notes).await,
        Kind::File => file(tools, http, &o.url, &o.headers, &dir, max, &notes).await,
    };
    let mut s = r?;
    s.notes = notes.into_inner().unwrap_or_default();
    Ok(s)
}

/// ffprobe check: needs video or audio with a duration greater than 0 (images need a width).
async fn check(tools: &Toolbox, path: &Path, url: &str) -> Result<crate::ffmpeg::Probe, Failure> {
    let p = match crate::ffmpeg::probe(tools, path).await {
        Ok(p) => p,
        Err(e) => {
            let f = errors::from_anyhow(&e, url);
            if f.code == ErrorCode::Tool {
                return Err(f);
            }
            return Err(Failure::new(ErrorCode::Unknown, tr!("The sample was downloaded, but ffprobe can't read it"), f.raw));
        }
    };
    let ok = match p.kind.as_str() {
        "video" | "audio" => p.duration.is_some_and(|d| d > 0.0),
        // Width and height must both be greater than 0: a Commons .jpg file page downloads the web page, and ffprobe reads 0×0 by extension (the only false success in the first round)
        "image" => p.width.unwrap_or(0) > 0 && p.height.unwrap_or(0) > 0,
        _ => false,
    };
    if !ok {
        return Err(Failure::new(ErrorCode::Unknown, tr!("The sample was downloaded, but it has no readable video or audio"), format!("ffprobe: kind={} format={} duration={:?}", p.kind, p.format, p.duration)));
    }
    Ok(p)
}

async fn size_of(p: &Path) -> u64 {
    tokio::fs::metadata(p).await.map(|m| m.len()).unwrap_or(0)
}

// ------------------------------------------------------------------ Web pages (yt-dlp)

/// MB → seconds: converted by the chosen format's bitrate (kbps), clamped to 3–120 seconds; a video no longer than that is downloaded whole (None).
pub fn sample_secs(raw: &Value, max_bytes: u64) -> Option<f64> {
    let dur = raw.get("duration").and_then(Value::as_f64).filter(|d| *d > 0.0);
    let num = |v: &Value, k: &str| v.get(k).and_then(Value::as_f64).filter(|x| *x > 0.0);
    let tbr = raw
        .get("requested_formats")
        .and_then(Value::as_array)
        .map(|fs| fs.iter().filter_map(|f| num(f, "tbr")).sum::<f64>())
        .filter(|t| *t > 0.0)
        .or_else(|| num(raw, "tbr"))
        .or_else(|| {
            let size = num(raw, "filesize").or_else(|| num(raw, "filesize_approx"))?;
            Some(size * 8.0 / 1000.0 / dur?)
        });
    let secs = match tbr {
        Some(t) => max_bytes as f64 * 8.0 / 1000.0 / t,
        None => 20.0,
    }
    .clamp(3.0, 120.0);
    match dur {
        Some(d) if d <= secs + 1.0 => None,
        _ => Some(secs),
    }
}

async fn page(tools: &Toolbox, http: &reqwest::Client, o: &Opts, dir: &Path, max: u64, notes: &Mutex<Vec<String>>) -> Result<Sampled, Failure> {
    let note = |s: String| notes.lock().unwrap().push(s);
    let (raw, extra, entries) = probe_first(tools, http, o, &note, vec![]).await?;
    let r = match sample_page(tools, o, dir, max, &raw, &extra, &note).await {
        // YouTube occasionally returns 403 on download: like a real download, switch to another client, read the info again and download again (FIXES item 17)
        Err(f) if ytdlp::is_youtube(&o.url) && f.code == ErrorCode::NeedVerify && f.raw.contains("403") && !extra.iter().any(|a| a.contains("player_client")) => {
            note(tr!("YouTube refused the download (403). Getting the info again with other clients ({clients}) and downloading once more", clients = ytdlp::YT_ALT_CLIENTS));
            let (raw, extra, _) = probe_first(tools, http, o, &note, ytdlp::alt_clients()).await?;
            sample_page(tools, o, dir, max, &raw, &extra, &note).await
        }
        r => r,
    };
    r.map(|mut s| {
        s.entries = entries;
        s
    })
}

/// Read the info; for a playlist or multi-video post, read the first one. Returns (info, extra arguments used while reading, total number of entries)
async fn probe_first(tools: &Toolbox, http: &reqwest::Client, o: &Opts, note: &(dyn Fn(String) + Send + Sync), extra: Vec<String>) -> Result<(Value, Vec<String>, Option<usize>), Failure> {
    let pr = ytdlp::ProbeReq { url: &o.url, headers: &o.headers, item: None, record_live: false, note, auth: None, extra: extra.clone() };
    Ok(match ytdlp::probe_url(tools, http, &pr).await? {
        ytdlp::Probed::Video { raw, extra, .. } => (raw, extra, None),
        ytdlp::Probed::List { entries, .. } => {
            // Playlists and multi-video posts: only download the first one
            let n = entries.len();
            let e = entries.into_iter().next().ok_or_else(|| Failure::new(ErrorCode::NoMedia, tr!("There are no videos in this list"), "playlist has no entries"))?;
            note(tr!("There are {n} videos here. Downloading only the first: {title}", n = n, title = e.title));
            let url = if e.item.is_some() { o.url.clone() } else { e.url.clone() };
            let pr = ytdlp::ProbeReq { url: &url, headers: &o.headers, item: e.item, record_live: false, note, auth: None, extra };
            match ytdlp::probe_url(tools, http, &pr).await? {
                ytdlp::Probed::Video { raw, extra, .. } => (raw, extra, Some(n)),
                ytdlp::Probed::List { .. } => return Err(Failure::new(ErrorCode::NoMedia, tr!("The first item in the list is another list. There's no video to download directly"), "nested playlist")),
            }
        }
    })
}

/// Ask yt-dlp with the same format selection as a real download (`-f` + `-S`) which stream it will actually download, and compute the seconds from that stream's bitrate (FIXES item 5:
/// it used to compute from the default format's bitrate at read time, while YouTube actually downloaded a different stream, making samples 5–10 times the requested size). Falls back to the read-time info when it can't tell
async fn selected(tools: &Toolbox, args: &[String], info: &Path) -> Option<Value> {
    let mut c = tools.command(Tool::YtDlp).ok()?;
    c.args(args).arg("--load-info-json").arg(info).args(["--simulate", "-j"]);
    let r = run_full(c, Duration::from_secs(60)).await.ok().filter(|r| r.ok)?;
    String::from_utf8_lossy(&r.stdout).lines().rev().find_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
}

async fn sample_page(tools: &Toolbox, o: &Opts, dir: &Path, max: u64, raw: &Value, extra: &[String], note: &(dyn Fn(String) + Send + Sync)) -> Result<Sampled, Failure> {
    let mut raw = raw.clone();
    ytdlp::prepare_info(&mut raw);
    let info = dir.join("info.json");
    tokio::fs::write(&info, serde_json::to_vec(&raw).unwrap_or_default()).await.map_err(io_fail)?;
    let shape = ytdlp::Shape::of(Some(&ytdlp::info_from_json(&raw)));
    let ffmpeg = tools.path(Tool::Ffmpeg).ok();
    let req = AddRequest { url: o.url.clone(), headers: o.headers.clone(), ..Default::default() };
    let tmp = dir.join(".nexusvl-tmp");
    let mut args = ytdlp::download_args(&req, dir, &tmp, ffmpeg.as_deref(), None, false, shape, true);
    // YouTube switched clients while reading: reuse that on download
    args.extend(extra.iter().cloned());
    let title = raw.get("title").and_then(Value::as_str).map(str::to_string);
    let sel = selected(tools, &args, &info).await;
    let dur = sel.as_ref().unwrap_or(&raw).get("duration").and_then(Value::as_f64).filter(|d| *d > 0.0);
    let secs = sample_secs(sel.as_ref().unwrap_or(&raw), max);
    let done = |path: PathBuf, media: crate::ffmpeg::Probe, bytes: u64, method: &'static str| Sampled { kind: "page", method, title: title.clone(), path, bytes, media, entries: None, notes: vec![] };

    // 1. Has a duration and the video is longer than wanted: cut only the first N seconds (ffmpeg cuts, and the resulting file is complete)
    let mut why_whole = None;
    if let (Some(s), Some(_), false) = (secs, dur, shape.image) {
        let mut a = args.clone();
        a.push("--download-sections".into());
        a.push(format!("*0-{}", s.ceil() as u64));
        match ytdlp_file(tools, &a, &info, &o.url).await {
            Ok(path) => {
                let media = check(tools, &path, &o.url).await?;
                let _ = tokio::fs::remove_file(&info).await;
                return Ok(done(path.clone(), media, size_of(&path).await, "ytdlp-sections"));
            }
            Err(f) if f.code == ErrorCode::Tool => return Err(f),
            // Formats that can't be cut (split HLS/DASH, a server that won't work with ffmpeg reads): download whole and stop once enough
            Err(f) => why_whole = Some(f),
        }
    }
    // 2. Download whole (the video is very short, has no duration, is an image, or the cut failed): stop at N MB and check what was downloaded
    if let Some(f) = &why_whole {
        note(tr!("Couldn't cut the beginning ({reason}). Downloading the whole thing instead and stopping at {size} MB", reason = f.message, size = max / 1_000_000));
    } else if dur.is_none() && !shape.image {
        note(tr!("No duration. Downloading the whole thing and stopping at {size} MB", size = max / 1_000_000));
    }
    let r = capped(tools, &args, &info, &tmp, max, &o.url).await;
    let _ = tokio::fs::remove_file(&info).await;
    match r {
        Ok((path, whole)) => {
            let media = check(tools, &path, &o.url).await?;
            let bytes = size_of(&path).await;
            Ok(done(path, media, bytes, if whole { "ytdlp-whole" } else { "ytdlp-capped" }))
        }
        // The cut failed too: give the reason from the cut attempt (more informative)
        Err(e) => Err(why_whole.filter(|w| w.code != ErrorCode::Unknown || e.code == ErrorCode::Unknown).unwrap_or(e)),
    }
}

/// Run one yt-dlp download, returning the file path it reports
async fn ytdlp_file(tools: &Toolbox, args: &[String], info: &Path, url: &str) -> Result<PathBuf, Failure> {
    let mut c = tools.command(Tool::YtDlp).map_err(|e| errors::from_anyhow(&e, url))?;
    c.args(args).arg("--load-info-json").arg(info);
    let r = run_full(c, Duration::from_secs(600)).await?;
    let out = String::from_utf8_lossy(&r.stdout).to_string();
    if !r.ok {
        return Err(errors::classify(&r.stderr, url));
    }
    out.lines()
        .find_map(|l| match ytdlp::parse_line(l) {
            ytdlp::Line::File(p) => Some(p),
            _ => None,
        })
        .ok_or_else(|| Failure::new(ErrorCode::Unknown, tr!("yt-dlp didn't return a file path"), format!("{}\n{}", r.stderr, out)))
}

/// Download whole, ending yt-dlp (and its ffmpeg, tools::Proc) once `max` bytes are reached, returning (file, whether it all downloaded).
/// When not finished, check the intermediate directory's main file (`x.mp4.part`, not `-FragN` segments): HLS segments, DASH fragments and MP3 can be read from the start.
/// When the total size is known and not large (under 5 times what's wanted, at least 20 MB) download it all: MP4's index (moov) is often at the end of the file, so half of it can't be read (giphy-1d28e6)
async fn capped(tools: &Toolbox, args: &[String], info: &Path, tmp: &Path, max: u64, url: &str) -> Result<(PathBuf, bool), Failure> {
    use tokio::io::{AsyncBufReadExt, BufReader};
    let mut c = tools.command(Tool::YtDlp).map_err(|e| errors::from_anyhow(&e, url))?;
    c.args(args).arg("--load-info-json").arg(info);
    c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let mut child = crate::tools::spawn(&mut c).map_err(|e| crate::tools::spawn_failure("yt-dlp", &e))?;
    let mut err = child.stderr.take().unwrap();
    let et = tokio::spawn(async move {
        let mut s = String::new();
        use tokio::io::AsyncReadExt;
        let _ = err.read_to_string(&mut s).await;
        s
    });
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut per: std::collections::HashMap<String, (f64, Option<f64>)> = Default::default();
    let mut file = None;
    let mut enough = false;
    let small = (max as f64 * 5.0).max(20e6);
    let read = async {
        while let Ok(Some(l)) = lines.next_line().await {
            match ytdlp::parse_line(&l) {
                ytdlp::Line::Progress { got, total, fmt, .. } => {
                    per.insert(fmt, (got, total));
                    let whole = per.values().all(|(_, t)| t.is_some_and(|t| t <= small));
                    if per.values().map(|(g, _)| g).sum::<f64>() >= max as f64 && !whole {
                        enough = true;
                        break;
                    }
                }
                ytdlp::Line::File(p) => file = Some(p),
                _ => {}
            }
        }
    };
    if tokio::time::timeout(Duration::from_secs(600), read).await.is_err() {
        return Err(Failure::new(ErrorCode::Network, tr!("The sample still wasn't big enough after 600 seconds. The network may be unstable"), format!("capped sample timed out: {url}")));
    }
    if enough {
        // Enough: end yt-dlp and the ffmpeg it started (dropping Proc is kill_tree), take what's been downloaded
        drop(child);
        let _ = et.await;
        let mut found = vec![];
        for p in walk(tmp) {
            let n = tokio::fs::metadata(&p).await.map(|m| m.len()).unwrap_or(0);
            found.push((p, n));
        }
        return partial_of(found).map(|p| (p, false)).ok_or_else(|| Failure::new(ErrorCode::Unknown, tr!("The sample was downloaded, but the partial file couldn't be found"), format!("no partial file in {}", tmp.display())));
    }
    let st = child.wait().await.map_err(|e| Failure::new(ErrorCode::Unknown, tr!("Failed while waiting for yt-dlp to finish"), e.to_string()))?;
    let stderr = et.await.unwrap_or_default();
    if !st.success() {
        return Err(errors::classify(&stderr, url));
    }
    file.map(|p| (p, true)).ok_or_else(|| Failure::new(ErrorCode::Unknown, tr!("yt-dlp didn't return a file path"), stderr))
}

/// Which file to check halfway: the main file (segments are appended in order after it, with an initialization segment at the start) preferred, otherwise the largest segment;
/// yt-dlp's `.ytdl` that tracks segment progress doesn't count
fn partial_of(found: Vec<(PathBuf, u64)>) -> Option<PathBuf> {
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    found
        .into_iter()
        .filter(|(p, n)| *n > 0 && !name(p).ends_with(".ytdl"))
        .max_by_key(|(p, n)| (!name(p).contains("-Frag"), *n))
        .map(|(p, _)| p)
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    let Ok(rd) = std::fs::read_dir(dir) else { return out };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push(p);
        }
    }
    out
}

// ------------------------------------------------------------------ Direct links

async fn file(tools: &Toolbox, http: &reqwest::Client, url: &str, headers: &BTreeMap<String, String>, dir: &Path, max: u64, notes: &Mutex<Vec<String>>) -> Result<Sampled, Failure> {
    let head = aria2::head(http, url, headers, &crate::login::Jar::default()).await.map_err(|e| errors::from_anyhow(&e, url))?;
    if head.content_type.as_deref().is_some_and(|c| c.contains("mpegurl")) {
        // The address has no .m3u8 extension but really is M3U8
        return hls_sample(tools, http, url, headers, dir, max, notes).await;
    }
    if head.is_html() {
        // The address ends in .mp4/.jpg but opens a web page: hand it to the download engine like a real download (FIXES item 9)
        notes.lock().unwrap().push(tr!("This address opens a web page, not a file. Reading it with the download engine instead"));
        let o = Opts { url: url.to_string(), mb: max as f64 / 1e6, dir: dir.to_path_buf(), headers: headers.clone() };
        return page(tools, http, &o, dir, max, notes).await;
    }
    if head.is_stream() {
        return Err(errors::radio(format!("audio stream without length (icy={}): {url}", head.icy)));
    }
    let path = dir.join(&head.filename);
    let got = range_get(http, url, headers, max, &path).await?;
    let whole = head.size.is_some_and(|s| got >= s);
    let first = check(tools, &path, url).await;
    match first {
        Ok(media) => {
            return Ok(Sampled { kind: "file", method: if whole { "whole" } else { "range" }, title: Some(head.filename.clone()), bytes: got, path, media, entries: None, notes: vec![] });
        }
        // The whole file downloaded and still unreadable: it really is unreadable
        Err(f) if whole => return Err(f),
        Err(f) => notes.lock().unwrap().push(tr!("Couldn't read the first {size} MB ({reason}). Cutting it with ffmpeg instead", size = got / 1_000_000, reason = f.message)),
    }
    let out = dir.join(format!("ffmpeg-{}", head.filename));
    ffmpeg_cut(tools, url, headers, max, &out).await?;
    let media = check(tools, &out, url).await?;
    let _ = tokio::fs::remove_file(&path).await;
    Ok(Sampled { kind: "file", method: "ffmpeg", title: Some(head.filename), bytes: size_of(&out).await, path: out, media, entries: None, notes: vec![] })
}

/// Download the first `max` bytes with a Range request; when the server ignores Range (returns 200) stop after reading `max`. Returns how many bytes were downloaded.
async fn range_get(http: &reqwest::Client, url: &str, headers: &BTreeMap<String, String>, max: u64, path: &Path) -> Result<u64, Failure> {
    use futures_util::StreamExt;
    use tokio::io::AsyncWriteExt;
    let mut r = http.get(url).header("Range", format!("bytes=0-{}", max.saturating_sub(1)));
    for (k, v) in headers {
        r = r.header(k, v);
    }
    let resp = r.send().await.map_err(|e| errors::from_reqwest(&e, url))?;
    if !resp.status().is_success() {
        return Err(errors::http_status(resp.status().as_u16(), url));
    }
    let mut f = tokio::fs::File::create(path).await.map_err(io_fail)?;
    let mut got = 0u64;
    let mut s = resp.bytes_stream();
    while let Some(c) = tokio::time::timeout(Duration::from_secs(30), s.next()).await.map_err(|_| Failure::new(ErrorCode::Network, tr!("The network is unstable. No data received for 30 seconds"), format!("no data for 30s: {url}")))? {
        let c = c.map_err(|e| errors::from_reqwest(&e, url))?;
        let take = ((max - got) as usize).min(c.len());
        f.write_all(&c[..take]).await.map_err(io_fail)?;
        got += take as u64;
        if got >= max {
            break;
        }
    }
    f.flush().await.map_err(io_fail)?;
    Ok(got)
}

/// ffmpeg reads the URL directly, `-c copy` cuts around the first `max` bytes, and what's written is a complete file.
/// `-fs` alone isn't enough: before writing, ffmpeg has to interleave picture and sound by time, and when one stream's data is far from the other in the original it buffers in memory (up to 10 seconds),
/// while `-fs` only looks at the size already written, so the buffered data gets written all at once at the end (a 3 MB sample of Dropbox's 4K file wrote 166 MB, about exactly 10 seconds).
/// So read the bitrate with ffprobe first, compute how many seconds are needed and cut with `-t`; `-fs` is only kept loosened to 3 times as a backstop. When the bitrate can't be read, use `-fs` alone as before
async fn ffmpeg_cut(tools: &Toolbox, url: &str, headers: &BTreeMap<String, String>, max: u64, out: &Path) -> Result<(), Failure> {
    let secs = cut_seconds(tools, url, headers, max).await;
    let mut c = tools.command(Tool::Ffmpeg).map_err(|e| errors::from_anyhow(&e, url))?;
    c.args(["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-user_agent", crate::net::UA]);
    if !headers.is_empty() {
        c.arg("-headers").arg(headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect::<String>());
    }
    c.arg("-i").arg(url).args(["-map", "0:v?", "-map", "0:a?", "-c", "copy"]);
    match secs {
        Some(t) => {
            c.arg("-t").arg(format!("{t:.2}")).arg("-fs").arg((max * 3).to_string());
        }
        None => {
            c.arg("-fs").arg(max.to_string());
        }
    }
    c.arg(out);
    let r = run_full(c, Duration::from_secs(600)).await?;
    if !r.ok {
        return Err(errors::classify_ffmpeg(&r.stderr, url));
    }
    Ok(())
}

/// How many seconds the first `max` bytes are: ffprobe reads the URL's overall bitrate (when it can't, size × 8 ÷ duration), at least 1 second. None when unreadable
async fn cut_seconds(tools: &Toolbox, url: &str, headers: &BTreeMap<String, String>, max: u64) -> Option<f64> {
    let mut c = tools.command(Tool::Ffprobe).ok()?;
    c.args(["-v", "error", "-user_agent", crate::net::UA]);
    if !headers.is_empty() {
        c.arg("-headers").arg(headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect::<String>());
    }
    c.args(["-show_entries", "format=bit_rate,duration,size", "-of", "json"]).arg(url);
    let r = run_full(c, Duration::from_secs(120)).await.ok().filter(|r| r.ok)?;
    let v: serde_json::Value = serde_json::from_slice(&r.stdout).ok()?;
    cut_seconds_of(&v, max)
}

/// ffprobe's `format` section → how many seconds the first `max` bytes are
fn cut_seconds_of(v: &serde_json::Value, max: u64) -> Option<f64> {
    let f = v.get("format")?;
    let num = |k: &str| f.get(k).and_then(|x| x.as_str()).and_then(|x| x.parse::<f64>().ok()).filter(|x| *x > 0.0);
    let rate = num("bit_rate").or_else(|| Some(num("size")? * 8.0 / num("duration")?))?;
    let t = (max as f64 * 8.0 / rate).max(1.0);
    Some(match num("duration") {
        Some(d) => t.min(d),
        None => t,
    })
}

// ------------------------------------------------------------------ M3U8

async fn hls_sample(tools: &Toolbox, http: &reqwest::Client, url: &str, headers: &BTreeMap<String, String>, dir: &Path, max: u64, notes: &Mutex<Vec<String>>) -> Result<Sampled, Failure> {
    let p = hls::probe(http, url, headers, &crate::login::Jar::default()).await.map_err(|e| errors::from_anyhow(&e, url))?;
    let (media, audio, label) = match p.variants.first() {
        Some(v) => (v.uri.clone(), v.audio.clone(), Some(v.p.clone())),
        None => (p.media_url.clone().unwrap_or_else(|| url.to_string()), None, None),
    };
    if let Some(l) = &label {
        notes.lock().unwrap().push(if audio.is_some() {
            tr!("{n} qualities available. Downloading the highest, {quality} (audio is a separate stream)", n = p.variants.len(), quality = l)
        } else {
            tr!("{n} qualities available. Downloading the highest, {quality}", n = p.variants.len(), quality = l)
        });
    }
    let out = dir.join("sample.mp4");
    let parts = dir.join("parts");
    hls::sample(http, tools, &media, audio.as_deref(), headers, max, &parts, &out).await.map_err(|e| errors::from_anyhow(&e, url))?;
    let _ = tokio::fs::remove_dir_all(&parts).await;
    let m = check(tools, &out, url).await?;
    Ok(Sampled { kind: "hls", method: "hls-segments", title: label, bytes: size_of(&out).await, path: out, media: m, entries: None, notes: vec![] })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Integration and wrap-up item 4: how many seconds a direct-link sample needs by bitrate (Dropbox's 4K file is 135 Mbps, so 3 MB is under 0.2 seconds; cut at least 1 second)
    #[test]
    fn cut_seconds_by_bitrate() {
        let v = serde_json::json!({"format": {"bit_rate": "8000000", "duration": "120.0", "size": "120000000"}});
        assert_eq!(cut_seconds_of(&v, 3_000_000), Some(3.0));
        let v = serde_json::json!({"format": {"duration": "223.5", "size": "3774375295"}});
        assert_eq!(cut_seconds_of(&v, 3_000_000), Some(1.0));
        // The file is shorter than requested: cut the whole duration
        let v = serde_json::json!({"format": {"bit_rate": "64000", "duration": "10.0"}});
        assert_eq!(cut_seconds_of(&v, 3_000_000), Some(10.0));
        assert_eq!(cut_seconds_of(&serde_json::json!({"format": {}}), 3_000_000), None);
    }
    use serde_json::json;

    /// brightcove-a0c9d3: halfway through, the directory holds the main file and the segment being downloaded, and the segment has no initialization segment, so ffprobe can't read it
    #[test]
    fn partial_file_choice() {
        let p = |s: &str, n: u64| (PathBuf::from(s), n);
        let found = vec![
            p("/t/Living Desert Giraffe.mp4.part-Frag2.part", 900_000),
            p("/t/Living Desert Giraffe.mp4.part", 600_000),
            p("/t/Living Desert Giraffe.mp4.ytdl", 2_000),
        ];
        assert_eq!(partial_of(found), Some(PathBuf::from("/t/Living Desert Giraffe.mp4.part")));
        // The main file is still empty: take the segment (a TS segment can be read on its own)
        assert_eq!(partial_of(vec![p("/t/a.mp4.part", 0), p("/t/a.mp4.part-Frag1.part", 10)]), Some(PathBuf::from("/t/a.mp4.part-Frag1.part")));
        assert_eq!(partial_of(vec![]), None);
    }

    #[test]
    fn seconds_from_bitrate() {
        // Two streams (video 2000 + audio 128 kbps), 5 MB ≈ 18.8 seconds
        let v = json!({"duration": 600.0, "requested_formats": [{"tbr": 2000.0}, {"tbr": 128.0}]});
        let s = sample_secs(&v, 5_000_000).unwrap();
        assert!((s - 18.796).abs() < 0.01, "{s}");
        // Only a top-level tbr
        assert!((sample_secs(&json!({"duration": 600.0, "tbr": 8000.0}), 5_000_000).unwrap() - 5.0).abs() < 1e-9);
        // Very low bitrate: at most 120 seconds
        assert_eq!(sample_secs(&json!({"duration": 3600.0, "tbr": 32.0}), 5_000_000), Some(120.0));
        // Very high bitrate: at least 3 seconds
        assert_eq!(sample_secs(&json!({"duration": 600.0, "tbr": 100000.0}), 5_000_000), Some(3.0));
        // No bitrate: compute from size / duration; 20 seconds when neither
        assert!((sample_secs(&json!({"duration": 100.0, "filesize": 50_000_000}), 5_000_000).unwrap() - 10.0).abs() < 1e-9);
        assert_eq!(sample_secs(&json!({}), 5_000_000), Some(20.0));
        // The video is shorter than computed: download whole
        assert_eq!(sample_secs(&json!({"duration": 12.0, "tbr": 1000.0}), 5_000_000), None);
    }
}
