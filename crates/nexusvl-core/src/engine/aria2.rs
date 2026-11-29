//! aria2 path: direct media links. Send a HEAD first (fall back to GET Range 0-0 on failure) to get the size, type and file name,
//! then hand it to aria2c for multi-connection downloading; `-c` makes sure a paused download can resume.

use super::{Ctx, MediaInfo, Output, SpeedMeter};
use crate::tools::Tool;
use crate::tr;
use crate::util::mb;
use anyhow::Result;
use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tokio::io::AsyncReadExt;

#[derive(Debug, Clone, Default)]
pub struct Head {
    pub size: Option<u64>,
    pub content_type: Option<String>,
    pub filename: String,
    /// Has `icy-*` headers (icy-name, icy-br): an Icecast / SHOUTcast radio station
    pub icy: bool,
}

impl Head {
    /// Radio live stream: has icy headers, or is audio with no size (FIP, Radio Paradise). Downloaded as an ordinary file it would never end (FIXES item 13)
    pub fn is_stream(&self) -> bool {
        let audio = self.content_type.as_deref().is_some_and(|c| {
            let c = c.to_ascii_lowercase();
            (c.starts_with("audio/") || c.starts_with("application/ogg")) && !c.contains("mpegurl")
        });
        self.icy || (self.size.is_none() && audio)
    }

    /// Web page (a Dropbox share page or a Commons file page, where the URL ends in .mp4/.jpg)
    pub fn is_html(&self) -> bool {
        self.content_type.as_deref().is_some_and(|c| {
            let c = c.to_ascii_lowercase();
            c.starts_with("text/html") || c.starts_with("application/xhtml")
        })
    }
}

pub fn filename_from(url: &str, disposition: Option<&str>, content_type: Option<&str>) -> String {
    static CD: Lazy<Regex> = Lazy::new(|| Regex::new(r#"filename\*?=(?:UTF-8'')?"?([^";]+)"?"#).unwrap());
    if let Some(d) = disposition {
        if let Some(c) = CD.captures(d) {
            let raw = c.get(1).unwrap().as_str();
            let dec = url::form_urlencoded::parse(format!("x={raw}").as_bytes()).next().map(|(_, v)| v.to_string()).unwrap_or(raw.to_string());
            // The site's file name carries an extension: when it's too long, truncate the front part and keep the extension
            return crate::util::safe_file_name(&dec);
        }
    }
    let from_path = url::Url::parse(url)
        .ok()
        .and_then(|u| u.path_segments().and_then(|mut s| s.next_back().map(str::to_string)))
        .map(|s| url::form_urlencoded::parse(format!("x={s}").as_bytes()).next().map(|(_, v)| v.to_string()).unwrap_or(s))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "download".into());
    let mut name = crate::util::safe_file_name(&from_path);
    if !name.contains('.') {
        if let Some(ext) = content_type.and_then(ext_for_type) {
            name.push('.');
            name.push_str(ext);
        }
    }
    name
}

fn ext_for_type(ct: &str) -> Option<&'static str> {
    let ct = ct.split(';').next()?.trim().to_ascii_lowercase();
    Some(match ct.as_str() {
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        "video/quicktime" => "mov",
        "video/x-matroska" => "mkv",
        "audio/mpeg" => "mp3",
        "audio/mp4" | "audio/x-m4a" => "m4a",
        "audio/flac" => "flac",
        "audio/wav" | "audio/x-wav" => "wav",
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        "image/avif" => "avif",
        "image/gif" => "gif",
        _ => return None,
    })
}

pub async fn head(http: &reqwest::Client, url: &str, headers: &BTreeMap<String, String>, jar: &crate::login::Jar) -> Result<Head> {
    let mk = |m: reqwest::Method| {
        let mut r = http.request(m, url);
        for (k, v) in headers {
            r = r.header(k, v);
        }
        jar.apply(r, url, headers)
    };
    let resp = match mk(reqwest::Method::HEAD).send().await {
        Ok(r) if r.status().is_success() => r,
        _ => mk(reqwest::Method::GET).header("Range", "bytes=0-0").send().await.map_err(|e| crate::errors::from_reqwest(&e, url))?,
    };
    if !resp.status().is_success() {
        return Err(crate::errors::http_status(resp.status().as_u16(), url).into());
    }
    let h = resp.headers();
    let get = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).map(str::to_string);
    // The HEAD response has no body, so reqwest's content_length() gives the body length (0); read the Content-Length header directly
    let declared = get("content-length").and_then(|s| s.trim().parse::<u64>().ok()).filter(|n| *n > 0);
    let size = get("content-range")
        .and_then(|r| r.rsplit('/').next().and_then(|s| s.parse().ok()))
        .or_else(|| if resp.status().as_u16() == 206 { None } else { declared.or_else(|| resp.content_length().filter(|n| *n > 0)) });
    let ct = get("content-type");
    let icy = h.keys().any(|k| k.as_str().starts_with("icy-"));
    // For a 206 from a radio stream the total in Content-Range is bogus (Radio Paradise: bytes 0-0/1073741823); don't trust it
    let size = if icy { None } else { size };
    Ok(Head { size, filename: filename_from(url, get("content-disposition").as_deref(), ct.as_deref()), content_type: ct, icy })
}

#[derive(Debug, PartialEq)]
pub struct Readout {
    pub got: f64,
    pub total: Option<f64>,
    pub conns: u32,
    pub speed: f64,
}

/// Parse an aria2 console readout: `[#2089b0 12MiB/100MiB(12%) CN:16 DL:4.2MiB ETA:18s]`;
/// with no known total size (radio streams) it's `[#274b0c 31KiB/0B CN:1 DL:15KiB]`, no percentage, total written as 0B
pub fn parse_readout(l: &str) -> Option<Readout> {
    static RE: Lazy<Regex> = Lazy::new(|| {
        Regex::new(r"\[#\w+ ([\d.]+[KMGT]?i?B)(?:/([\d.]+[KMGT]?i?B)(?:\(\d+%\))?)? CN:(\d+) DL:([\d.]+[KMGT]?i?B)").unwrap()
    });
    let c = RE.captures(l)?;
    Some(Readout {
        got: super::parse_size(c.get(1)?.as_str())?,
        total: c.get(2).and_then(|m| super::parse_size(m.as_str())).filter(|t| *t > 0.0),
        conns: c.get(3)?.as_str().parse().ok()?,
        speed: super::parse_size(c.get(4)?.as_str())?,
    })
}

pub fn args(dir: &Path, name: &str, threads: u32, headers: &BTreeMap<String, String>, raw: Option<&[String]>) -> Vec<String> {
    let n = threads.clamp(1, 16);
    let mut a = vec![
        format!("--dir={}", dir.display()),
        format!("--out={name}"),
        format!("--max-connection-per-server={n}"),
        format!("--split={n}"),
        "--min-split-size=1M".into(),
        "--continue=true".into(),
        // Write progress to the .aria2 control file every second. Pausing kills the child process outright (SIGKILL), so aria2 has no time to save;
        // by default it saves only every 60 seconds, so pausing within 60 seconds makes the resume start over (measured 2026-11-23)
        "--auto-save-interval=1".into(),
        "--auto-file-renaming=false".into(),
        "--allow-overwrite=false".into(),
        "--summary-interval=1".into(),
        "--console-log-level=warn".into(),
        "--download-result=hide".into(),
        "--show-console-readout=true".into(),
        "--enable-color=false".into(),
        "--max-tries=5".into(),
        "--retry-wait=2".into(),
        "--file-allocation=none".into(),
        // Don't send aria2's own Want-Digest header (neither browsers nor curl send it; with Wikimedia rate limiting it once succeeded with the header removed, but later alternating tests kept getting rate-limited, so no definite difference was found),
        // and don't follow a metalink to download anything else
        "--no-want-digest-header=true".into(),
        "--follow-metalink=false".into(),
    ];
    // When no User-Agent is given, use the same one NexusVL's own requests use (net::UA, like Chrome): that's what probing (head) uses,
    // and some sites 403 aria2's own UA outright, so probing succeeds but the download is refused (2026-11-24 w3schools sample was like this).
    // With a login, Auth::aria2's --user-agent comes later and takes precedence; advanced-mode custom args also come later
    if !headers.keys().any(|k| k.eq_ignore_ascii_case("user-agent")) {
        a.push(format!("--user-agent={}", crate::net::UA));
    }
    for (k, v) in headers {
        a.push(format!("--header={k}: {v}"));
    }
    if let Some(r) = raw {
        a.extend(r.iter().cloned());
    }
    a
}

pub fn probe_info(h: &Head) -> MediaInfo {
    MediaInfo {
        title: Some(h.filename.clone()),
        filesize: h.size,
        ext: h.filename.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()),
        ..Default::default()
    }
}

pub async fn download(ctx: &Ctx, url: &str, out_dir: &Path, name: &str) -> Result<Output> {
    let req = ctx.h.snapshot().req;
    let threads = req.threads.unwrap_or(ctx.settings.threads);
    let target: PathBuf = out_dir.join(name);
    // A same-named file that's already finished: aria2 won't overwrite, so pick another name here
    let target = if target.exists() && !out_dir.join(format!("{name}.aria2")).exists() { crate::util::unique_path(target) } else { target };
    let final_name = target.file_name().unwrap().to_string_lossy().to_string();
    // The job records the file actually written (after renaming, not the old same-named file), so cancel/failure deletes this task's own file.
    // Save to queue.json right away: if it exits mid-download and reopens, resuming continues and cancel knows which file to delete
    ctx.h.update(|j| j.path = Some(target.clone()));
    ctx.h.persist();
    // No aria2c (on phones, decided by the Runner, not the compile switch): hand off to Rust's own downloader, which likewise marks unfinished files with `<file>.aria2` (direct.rs).
    // The desktop Runner always says yes; when aria2c can't be found it still reports a tool error
    if !ctx.tools.has(Tool::Aria2) {
        return super::direct::run(ctx, url, &target).await;
    }
    if ctx.live() {
        return record(ctx, url, out_dir, &final_name).await;
    }
    match run(ctx, url, out_dir, &final_name, threads).await {
        // Some sites won't allow multiple connections to the same file; the extra connection gets 403 / 429 and the whole download stops: switch to one connection and continue the same file
        Err(e) if threads > 1 && crate::errors::failure_in(&e).is_some_and(parallel_refused) => {
            ctx.h.update(|j| j.warn(tr!("The site doesn't allow multiple connections. Continuing with one connection")));
            run(ctx, url, out_dir, &final_name, 1).await
        }
        r => r,
    }
}

/// Parallel connections were refused by the site (one of them got 403 / 429). A large Dropbox file got 403 on one of 16 connections but finished on a single connection (measured 2026-11-24, dropbox-8b4b13);
/// Wikimedia also rate-limits by connection count
pub fn parallel_refused(f: &crate::errors::Failure) -> bool {
    f.raw.contains("status=403") || f.raw.contains("status=429")
}

/// Record a radio stream (an audio stream that keeps playing forever): aria2 keeps writing the same file; on "Stop and save" let it finish,
/// then tidy the recorded part into a seekable file with an accurate duration (a headerless MP3 / AAC stream has no reliable duration in players).
/// Network dropped: whatever was recorded is still saved
async fn record(ctx: &Ctx, url: &str, out_dir: &Path, final_name: &str) -> Result<Output> {
    let raw = out_dir.join(final_name);
    ctx.note_raw(&raw);
    let r = run(ctx, url, out_dir, final_name, 1).await;
    let _ = tokio::fs::remove_file(format!("{}.aria2", raw.display())).await;
    let got = tokio::fs::metadata(&raw).await.map(|m| m.len()).unwrap_or(0);
    let stopped = ctx.h.snapshot().rec.is_some_and(|r| r.stopping);
    match r {
        Err(e) if got == 0 => return Err(e),
        Err(e) if !stopped => {
            let f = crate::errors::from_anyhow(&e, url);
            ctx.h.update(|j| j.warn(tr!("Recording was interrupted ({reason}). What was recorded is still saved", reason = f.message)));
            ctx.note_stopping();
        }
        _ if got == 0 => return Err(anyhow::anyhow!(tr!("Nothing has been recorded yet"))),
        _ => {
            if !stopped {
                // The station disconnected on its own (broadcast ended)
                ctx.note_stopping();
            }
        }
    }
    ctx.h.update(|j| j.log(tr!("Turning what was recorded into a playable file")));
    let path = tidy_stream(&ctx.tools, &raw).await?;
    Ok(Output { path, format_done: true })
}

/// Tidy the recorded radio stream (the file aria2 wrote straight to the save location) into a seekable file with an accurate duration, replacing the original.
/// Tidy into a staging directory next to it first, then swap (same name, no extra "(2)"; the extension is decided by content and added if missing)
pub(crate) async fn tidy_stream(tools: &crate::tools::Toolbox, raw: &Path) -> Result<PathBuf> {
    let out_dir = raw.parent().unwrap_or(Path::new("."));
    let tmp = out_dir.join(".nexusvl-tmp").join(format!("rec-{}", &crate::util::url_key(&raw.display().to_string())[..12]));
    let stem = raw.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| tr!("Recording"));
    let tidy = crate::ffmpeg::tidy_recording(tools, raw, None, &tmp, &stem).await?;
    let _ = tokio::fs::remove_file(raw).await;
    let dest = crate::util::unique_path(out_dir.join(format!("{stem}.{}", tidy.extension().unwrap_or_default().to_string_lossy())));
    tokio::fs::rename(&tidy, &dest).await?;
    let _ = tokio::fs::remove_dir_all(&tmp).await;
    let _ = tokio::fs::remove_dir(out_dir.join(".nexusvl-tmp")).await;
    Ok(dest)
}

async fn run(ctx: &Ctx, url: &str, out_dir: &Path, final_name: &str, threads: u32) -> Result<Output> {
    let req = ctx.h.snapshot().req;
    let live = ctx.live();
    let target = out_dir.join(final_name);
    let mut c = ctx.tools.command(Tool::Aria2)?;
    // Login: a temporary cookies file (--load-cookies), deleted once `_cookies` is dropped after aria2 exits
    let (auth_args, _cookies) = ctx.auth.aria2()?;
    c.args(args(out_dir, final_name, threads, &req.headers, req.raw_args.as_deref())).args(auth_args);
    if live {
        // Recording radio: no disk cache (by default it buffers 16 MB before writing, which for a 128 kbps station is over ten minutes; if NexusVL is ended midway the cache is lost)
        c.arg("--disk-cache=0");
    }
    c.arg(url);
    c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let mut child = crate::tools::spawn(&mut c).map_err(|e| crate::tools::spawn_failure("aria2c", &e))?;
    let pid = child.id();
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let err_task = tokio::spawn(async move {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s).await;
        s
    });
    // Readout lines refresh with \r instead of \n, so split by byte ourselves
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let mut meter = SpeedMeter::default();
    // aria2's errors go to stdout (console-log-level=warn); keep the last 40 lines for error classification
    let mut tail: std::collections::VecDeque<String> = std::collections::VecDeque::new();
    // Recording radio, "Stop and save" pressed: send SIGINT to aria2c (it writes the remaining data then exits); wait until at most this instant
    let mut stop_by: Option<tokio::time::Instant> = None;
    loop {
        let n = match stop_by {
            Some(t) => match tokio::time::timeout_at(t, stdout.read(&mut chunk)).await {
                Ok(r) => r?,
                Err(_) => {
                    if let Some(p) = pid {
                        crate::tools::kill_tree(p);
                    }
                    0
                }
            },
            None if live => tokio::select! {
                r = stdout.read(&mut chunk) => r?,
                _ = ctx.finish.cancelled() => {
                    ctx.note_stopping();
                    // If the request can't be delivered, don't wait; stop right away (aria2 writes as it downloads, so the recorded part survives the stop)
                    let sent = pid.is_some_and(crate::tools::interrupt);
                    stop_by = Some(tokio::time::Instant::now() + std::time::Duration::from_secs(if sent { 15 } else { 0 }));
                    continue;
                }
            },
            None => stdout.read(&mut chunk).await?,
        };
        if n == 0 {
            break;
        }
        for &b in &chunk[..n] {
            if b == b'\r' || b == b'\n' {
                let line = String::from_utf8_lossy(&buf).to_string();
                buf.clear();
                if let Some(r) = parse_readout(&line) {
                    let sp = if r.speed > 0.0 { r.speed } else { meter.push(r.got) };
                    ctx.h.update(|j| {
                        j.got = mb(r.got);
                        if let Some(t) = r.total.filter(|_| !live) {
                            j.size = mb(t);
                        }
                        j.speed = mb(sp);
                    });
                } else if !line.trim().is_empty() {
                    tail.push_back(line);
                    if tail.len() > 40 {
                        tail.pop_front();
                    }
                }
            } else {
                buf.push(b);
            }
        }
    }
    let st = match stop_by {
        Some(_) => match tokio::time::timeout(std::time::Duration::from_secs(15), child.wait()).await {
            Ok(s) => s?,
            Err(_) => {
                if let Some(p) = pid {
                    crate::tools::kill_tree(p);
                }
                child.wait().await?
            }
        },
        None => child.wait().await?,
    };
    let err = err_task.await.unwrap_or_default();
    // Recording radio, stop pressed: aria2c reports "incomplete" when asked to exit; not an error
    if stop_by.is_some() {
        return Ok(Output { path: target, format_done: false });
    }
    if !st.success() {
        let mut out: Vec<String> = tail.into_iter().collect();
        out.extend(err.lines().map(str::to_string));
        // Before the error goes into the job record and the raw text, redact cookie values
        return Err(crate::errors::classify_aria2(st.code(), &ctx.auth.redact(&out.join("\n")), url).into());
    }
    Ok(Output { path: target, format_done: false })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn readout() {
        let r = parse_readout("[#2089b0 12MiB/100MiB(12%) CN:16 DL:4.2MiB ETA:18s]").unwrap();
        assert_eq!(r.conns, 16);
        assert_eq!(r.total, Some(100.0 * 1024.0 * 1024.0));
        let r = parse_readout("[#2089b0 400KiB CN:1 DL:0B]").unwrap();
        assert_eq!((r.got, r.total), (400.0 * 1024.0, None));
        assert!(parse_readout("09/25 12:00:00 [NOTICE] Download complete").is_none());
        // Radio stream (no known total size): no percentage, total written as 0B (measured with aria2 1.37 on 2026-11-24)
        let r = parse_readout("[#274b0c 31KiB/0B CN:1 DL:15KiB]").unwrap();
        assert_eq!((r.got, r.total, r.speed), (31.0 * 1024.0, None, 15.0 * 1024.0));
    }
    /// dropbox-8b4b13: one of 16 connections got 403 (aria2's raw text); re-download on a single connection
    #[test]
    fn refused_parallel_connections() {
        let out = "Exception: [AbstractCommand.cc:351] errorCode=22 URI=https://uc.dropboxusercontent.com/cd/0/get/x/file\n  -> [HttpSkipResponseCommand.cc:240] errorCode=22 The response status is not successful. status=403\n\naria2 will resume download if the transfer is restarted.";
        let f = crate::errors::classify_aria2(Some(22), out, "https://www.dropbox.com/scl/fi/r2kd2skcy5ylbbta5y1pz/DJI_0003.MP4?dl=1");
        assert!(parallel_refused(&f));
        let f = crate::errors::classify_aria2(Some(22), "errorCode=22 The response status is not successful. status=429", "https://upload.wikimedia.org/a.jpg");
        assert!(parallel_refused(&f));
        let f = crate::errors::classify_aria2(Some(3), "errorCode=3 Resource not found", "https://a.com/x.mp4");
        assert!(!parallel_refused(&f));
    }

    /// Start a local HTTP server that returns just the headers (same response per connection), for the head() test
    async fn serve_head(resp: &'static str) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf).await;
                let _ = s.write_all(resp.as_bytes()).await;
                let _ = s.shutdown().await;
            }
        });
        format!("http://{addr}")
    }

    /// Found by a control group: ordinary MP3s (soundhelix-448aa3) and OGGs (wikimedia-433921) whose HEAD carried Content-Length used to be read as sizeless and treated as radio streams
    #[tokio::test]
    async fn head_reads_declared_size() {
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        let jar = crate::login::Jar::default();
        let none = BTreeMap::new();
        let mp3 = serve_head("HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nContent-Length: 8945229\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n").await;
        let h = head(&http, &format!("{mp3}/SoundHelix-Song-1.mp3"), &none, &jar).await.unwrap();
        assert_eq!(h.size, Some(8_945_229));
        assert!(!h.is_stream(), "an MP3 with a size is not a radio stream");
        // FIP: audio, has icy headers, no Content-Length
        let radio = serve_head("HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nicy-br: 128\r\nicy-name: fip-midfi.mp3\r\nConnection: close\r\n\r\n").await;
        let h = head(&http, &format!("{radio}/fip-midfi.mp3"), &none, &jar).await.unwrap();
        assert!(h.icy && h.size.is_none() && h.is_stream());
    }

    #[test]
    fn radio_and_html() {
        // radiofrance-a01fec, radioparadise-0c5a37: HEAD returns audio/mpeg, icy-*, no Content-Length
        let h = Head { size: None, content_type: Some("audio/mpeg".into()), filename: "fip-midfi.mp3".into(), icy: true };
        assert!(h.is_stream() && !h.is_html());
        assert!(Head { size: None, content_type: Some("audio/aac".into()), ..Default::default() }.is_stream());
        // An ordinary mp3 file (has a size, no icy) doesn't count
        assert!(!Head { size: Some(3_000_000), content_type: Some("audio/mpeg".into()), ..Default::default() }.is_stream());
        assert!(!Head { size: None, content_type: Some("audio/x-mpegurl".into()), ..Default::default() }.is_stream());
        // dropbox-8b4b13: the share page is a web page
        assert!(Head { size: Some(90_000), content_type: Some("text/html; charset=utf-8".into()), ..Default::default() }.is_html());
    }
    #[test]
    fn plain_request_headers() {
        let a = args(Path::new("/o"), "a.webm", 16, &BTreeMap::new(), None);
        assert!(a.contains(&"--no-want-digest-header=true".to_string()) && a.contains(&"--follow-metalink=false".to_string()));
        // No User-Agent given: use the same one as when probing
        assert!(a.contains(&format!("--user-agent={}", crate::net::UA)));
        // Given (headers forwarded by the extension, any case): don't add another, send only the one given
        let hs = BTreeMap::from([("user-agent".to_string(), "Test/1.0".to_string())]);
        let a = args(Path::new("/o"), "a.webm", 16, &hs, None);
        assert!(!a.iter().any(|x| x.starts_with("--user-agent=")), "{a:?}");
        assert!(a.contains(&"--header=user-agent: Test/1.0".to_string()));
    }

    #[test]
    fn names() {
        assert_eq!(filename_from("https://a.com/x/sintel_trailer-1080p.mp4?t=1", None, None), "sintel_trailer-1080p.mp4");
        assert_eq!(filename_from("https://a.com/get", Some("attachment; filename=\"clip.mov\""), None), "clip.mov");
        assert_eq!(filename_from("https://a.com/v/abc", None, Some("video/mp4")), "abc.mp4");
        assert_eq!(filename_from("https://a.com/%D0%B2%D0%B8%D0%B4%D0%B5%D0%BE.mp4", None, None), "видео.mp4");
        // The server's name contains a path: slashes become _, leading dots are stripped, so it only ever lands inside the save location (PR #1 review note)
        assert_eq!(filename_from("https://a.com/get", Some("attachment; filename=\"../../etc/x.mp4\""), None), "_.._etc_x.mp4");
        assert_eq!(filename_from("https://a.com/get", Some("attachment; filename*=UTF-8''..%2F..%5Cx.mp4"), None), "_.._x.mp4");
        assert_eq!(filename_from("https://a.com/x/..%2F..%2Fy.mp4", None, None), "_.._y.mp4");
        assert_eq!(filename_from("https://a.com/get", Some("attachment; filename=\"..\""), None), "nexusvl");
    }
}
