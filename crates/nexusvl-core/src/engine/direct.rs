//! Rust downloader for direct links: phones have no aria2c, so when the Runner says aria2c is missing (`tools::Runner::has`) `aria2::download` hands direct links here.
//!
//! One connection, resumed via Range. A half-downloaded file is written straight to the save location, with a marker file next to it named like aria2's, `<file>.aria2`,
//! so the queue's existing rules all keep working: marker next to a file of the same name = this task's own unfinished download, keep going; no marker = a file that already existed, pick another name;
//! on cancel or failure delete the marker along with the file (`queue.rs`'s `cleanup_partial`).
//! The marker stores JSON: URL, total size, ETag / Last-Modified. Resuming sends `If-Range`; if the file on the server changed, the whole file is returned and downloaded from scratch.
//!
//! Later (M1): multi-connection downloads when the server supports it; on iOS hand direct links to background URLSession (see work/mobile/PLAN.md 5.4).

use super::{Ctx, Output, SpeedMeter};
use crate::util::mb;
use anyhow::Result;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;

/// How many times to keep retrying after the network drops (same as aria2's `--max-tries=5`), 2 seconds apart. Any progress resets the count
const TRIES: u32 = 5;
const RETRY_WAIT: Duration = Duration::from_secs(2);
/// Report progress at most every 250 ms (each report pushes a job event to the UI)
const TICK: Duration = Duration::from_millis(250);

/// What the marker file records
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct Mark {
    url: String,
    size: Option<u64>,
    etag: Option<String>,
    modified: Option<String>,
}

fn mark_path(target: &Path) -> PathBuf {
    PathBuf::from(format!("{}.aria2", target.display()))
}

/// The total size in `Content-Range: bytes 100-199/1000` (`*` means the server doesn't know)
fn total_of(content_range: &str) -> Option<u64> {
    content_range.rsplit('/').next().and_then(|s| s.trim().parse().ok())
}

/// Errors from writing the file: disk full and permission errors map to `disk`, everything else is passed through unchanged
fn io_err(e: std::io::Error) -> anyhow::Error {
    match crate::errors::from_io(&e) {
        Some(f) => f.into(),
        None => e.into(),
    }
}

async fn save_mark(p: &Path, m: &Mark) -> Result<()> {
    tokio::fs::write(p, serde_json::to_vec(m)?).await.map_err(io_err)
}

/// Download `url` to `target` (file name, renaming, and the path recorded on the job are already decided by `aria2::download`)
pub async fn run(ctx: &Ctx, url: &str, target: &Path) -> Result<Output> {
    if ctx.live() {
        // Radio streams need ffmpeg to turn them into a seekable file; phones don't have ffmpeg yet (M3)
        anyhow::bail!("{}", crate::tr!("Recording live radio isn't supported on phones yet"));
    }
    let req = ctx.h.snapshot().req;
    let jar = ctx.auth.jar();
    let mark_p = mark_path(target);
    // Prerequisite for resuming: both the file and the marker exist, and the marker records the same URL
    let old: Option<Mark> = match tokio::fs::read(&mark_p).await {
        Ok(b) if target.exists() => serde_json::from_slice(&b).ok().filter(|m: &Mark| m.url == url),
        _ => None,
    };
    let mut mark = match old {
        Some(m) => m,
        None => {
            // Download from scratch: put a marker next to it first, meaning "this is my unfinished download"
            let m = Mark { url: url.to_string(), ..Default::default() };
            save_mark(&mark_p, &m).await?;
            tokio::fs::File::create(target).await.map_err(io_err)?;
            m
        }
    };
    let mut meter = SpeedMeter::default();
    let mut fails = 0u32;
    loop {
        let have = tokio::fs::metadata(target).await.map(|m| m.len()).unwrap_or(0);
        if mark.size.is_some_and(|t| t > 0 && have == t) {
            break;
        }
        let mut r = ctx.http.get(url);
        for (k, v) in &req.headers {
            r = r.header(k, v);
        }
        r = jar.apply(r, url, &req.headers);
        if have > 0 {
            r = r.header(reqwest::header::RANGE, format!("bytes={have}-"));
            if let Some(v) = mark.etag.as_ref().or(mark.modified.as_ref()) {
                r = r.header(reqwest::header::IF_RANGE, v);
            }
        }
        let resp = match r.send().await {
            Ok(r) => r,
            Err(e) => {
                let f = crate::errors::from_reqwest(&e, url);
                fails += 1;
                if !matches!(f.code, crate::errors::ErrorCode::Network) || fails > TRIES {
                    return Err(f.into());
                }
                tokio::time::sleep(RETRY_WAIT).await;
                continue;
            }
        };
        let status = resp.status().as_u16();
        let hv = |k: reqwest::header::HeaderName| resp.headers().get(k).and_then(|v| v.to_str().ok()).map(str::to_string);
        // The requested range is past the end of the file: what we have is already the whole file
        if status == 416 && have > 0 {
            let total = hv(reqwest::header::CONTENT_RANGE).as_deref().and_then(total_of);
            if total.is_none_or(|t| t == have) {
                mark.size = Some(have);
                break;
            }
        }
        if !resp.status().is_success() {
            return Err(crate::errors::http_status(status, url).into());
        }
        let resumed = status == 206 && have > 0;
        let (mut file, mut got) = if resumed {
            ctx.h.update(|j| j.log(crate::tr!("Resuming from {size} MB", size = crate::i18n::decimal(mb(have as f64), 1))));
            let f = tokio::fs::OpenOptions::new().append(true).open(target).await.map_err(io_err)?;
            if mark.size.is_none() {
                mark.size = hv(reqwest::header::CONTENT_RANGE).as_deref().and_then(total_of);
            }
            (f, have)
        } else {
            // The whole file came back (first download, or the server ignores Range / the file changed): write from scratch, record size and validator
            mark.size = resp.content_length().filter(|n| *n > 0);
            mark.etag = hv(reqwest::header::ETAG).filter(|e| !e.starts_with("W/"));
            mark.modified = hv(reqwest::header::LAST_MODIFIED);
            save_mark(&mark_p, &mark).await?;
            (tokio::fs::File::create(target).await.map_err(io_err)?, 0)
        };
        if let Some(t) = mark.size {
            ctx.h.update(|j| j.size = mb(t as f64));
        }
        let start = got;
        let mut last = Instant::now() - TICK;
        let mut stream = resp.bytes_stream();
        let mut broke: Option<reqwest::Error> = None;
        while let Some(chunk) = stream.next().await {
            match chunk {
                Ok(b) => {
                    file.write_all(&b).await.map_err(io_err)?;
                    got += b.len() as u64;
                    if last.elapsed() >= TICK {
                        last = Instant::now();
                        let sp = meter.push(got as f64);
                        ctx.h.update(|j| {
                            j.got = mb(got as f64);
                            j.speed = mb(sp);
                        });
                    }
                }
                Err(e) => {
                    broke = Some(e);
                    break;
                }
            }
        }
        file.flush().await.map_err(io_err)?;
        drop(file);
        let short = mark.size.is_some_and(|t| got < t);
        if broke.is_none() && !short {
            mark.size = Some(got);
            break;
        }
        // Broke off halfway: reset the count if there was progress, wait a bit, and resume from where it stopped
        if got > start {
            fails = 0;
        }
        fails += 1;
        if fails > TRIES {
            return Err(match broke {
                Some(e) => crate::errors::from_reqwest(&e, url).into(),
                None => anyhow::anyhow!("{}", crate::tr!("The server didn't send the whole file")),
            });
        }
        tokio::time::sleep(RETRY_WAIT).await;
    }
    let total = mark.size.unwrap_or(0) as f64;
    ctx.h.update(|j| {
        j.got = mb(total);
        j.size = mb(total);
        j.speed = 0.0;
    });
    // Done: remove the marker; this file is now the finished product
    let _ = tokio::fs::remove_file(&mark_p).await;
    Ok(Output { path: target.to_path_buf(), format_done: false })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_range_total() {
        assert_eq!(total_of("bytes 100-199/1000"), Some(1000));
        assert_eq!(total_of("bytes */4096"), Some(4096));
        assert_eq!(total_of("bytes 0-99/*"), None);
        assert_eq!(mark_path(Path::new("/a/b.mp4")), PathBuf::from("/a/b.mp4.aria2"));
    }
}
