//! : 
//! - `ytdlp`: YouTube, B extractor , (yt-dlp generic )
//! - `aria2`: , +. aria2c (, `tools::Runner::has`) `direct`(Rust , , Range )
//! - `hls`: M3U8. , , AES-128 , ffmpeg MP4. 
//! m3u8 , ( GPL-3.0, ). 
//! ffmpeg () `remux` ( Rust, ). 

pub mod aria2;
pub mod direct;
pub mod hls;
pub mod remux;
pub mod wan;
pub mod ytdlp;

use crate::config::{Paths, Settings};
use crate::queue::JobHandle;
use crate::tools::Toolbox;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// ,. 
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MediaInfo {
    pub title: Option<String>,
    pub description: Option<String>,
    pub uploader: Option<String>,
    pub duration: Option<f64>,
    pub thumbnail: Option<String>,
    pub webpage_url: Option<String>,
    pub extractor: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub ext: Option<String>,
    pub filesize: Option<u64>,
    pub subtitles: Vec<String>,
 /// yt-dlp live_status(was_live / post_live , , )
    #[serde(default)]
    pub live_status: Option<String>,
}

///. 
pub struct Ctx {
    pub tools: Toolbox,
    pub http: reqwest::Client,
    pub paths: Paths,
    pub settings: Settings,
    pub h: JobHandle,
 /// (), `login::Auth`
    pub auth: crate::login::Auth,
 /// "": , ()
    pub finish: tokio_util::sync::CancellationToken,
}

impl Ctx {
 /// (, )
    pub fn live(&self) -> bool {
        self.h.snapshot().live
    }

 /// (). queue.json: NexusVL , 
    pub fn note_raw(&self, raw: &Path) {
        let raw = raw.to_path_buf();
        self.h.update(|j| {
            if let Some(r) = j.rec.as_mut() {
                r.raw = Some(raw);
            }
        });
        self.h.persist();
    }

 /// "": ""
    pub fn note_stopping(&self) {
        self.h.update(|j| {
            j.phase = crate::model::Phase::Merge;
            j.merge = 0.0;
            j.speed = 0.0;
            if let Some(r) = j.rec.as_mut() {
                r.stopping = true;
                r.until.get_or_insert(crate::util::now_ms());
            }
        });
    }
}

/// (`path` , ). 
/// yt-dlp ffmpeg , ,. 
pub(crate) struct SizeWatch(tokio::task::JoinHandle<()>);

impl Drop for SizeWatch {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(crate) fn watch_size(h: JobHandle, path: PathBuf) -> SizeWatch {
    SizeWatch(tokio::spawn(async move {
        let mut meter = SpeedMeter::default();
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            let n = size_under(&path) as f64;
            let sp = meter.push(n);
            h.update(|j| {
                if j.phase == crate::model::Phase::Dl {
                    j.got = crate::util::mb(n);
                    j.speed = crate::util::mb(sp);
                }
            });
        }
    }))
}

/// ; 
pub(crate) fn size_under(p: &Path) -> u64 {
    match std::fs::metadata(p) {
        Ok(m) if m.is_dir() => std::fs::read_dir(p).map(|rd| rd.flatten().map(|e| size_under(&e.path())).sum()).unwrap_or(0),
        Ok(m) => m.len(),
        Err(_) => 0,
    }
}

/// (, yt-dlp )
pub(crate) fn largest_file(dir: &Path) -> Option<PathBuf> {
    let mut best: Option<(u64, PathBuf)> = None;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            match e.metadata() {
                Ok(m) if m.is_dir() => stack.push(p),
                Ok(m) if m.len() > 0 && best.as_ref().is_none_or(|(n, _)| m.len() > *n) => best = Some((m.len(), p)),
                _ => {}
            }
        }
    }
    best.map(|(_, p)| p)
}

/// : (yt-dlp ). 
#[derive(Debug, Clone)]
pub struct Output {
    pub path: PathBuf,
 /// , 
    pub format_done: bool,
}

/// "12.5MiB" / "340KiB" / "1.2GB". 
pub(crate) fn parse_size(s: &str) -> Option<f64> {
    let s = s.trim();
    let idx = s.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(s.len());
    let (num, unit) = s.split_at(idx);
    let n: f64 = num.trim().parse().ok()?;
    let mul = match unit.trim() {
        "" | "B" => 1.0,
        "KiB" => 1024.0,
        "MiB" => 1024.0 * 1024.0,
        "GiB" => 1024.0 * 1024.0 * 1024.0,
        "TiB" => 1024f64.powi(4),
        "KB" | "kB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        _ => return None,
    };
    Some(n * mul)
}

/// : ,. 
#[derive(Debug, Default)]
pub(crate) struct SpeedMeter {
    last_bytes: f64,
    last_t: Option<std::time::Instant>,
    pub ema: f64,
}

impl SpeedMeter {
    pub fn push(&mut self, bytes: f64) -> f64 {
        let now = std::time::Instant::now();
        if let Some(t) = self.last_t {
            let dt = now.duration_since(t).as_secs_f64();
            if dt >= 0.25 {
                let inst = ((bytes - self.last_bytes).max(0.0)) / dt;
                self.ema = if self.ema == 0.0 { inst } else { self.ema * 0.7 + inst * 0.3 };
                self.last_bytes = bytes;
                self.last_t = Some(now);
            }
        } else {
            self.last_bytes = bytes;
            self.last_t = Some(now);
        }
        self.ema
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sizes() {
        assert_eq!(parse_size("1KiB"), Some(1024.0));
        assert_eq!(parse_size("1.5MiB"), Some(1.5 * 1024.0 * 1024.0));
        assert_eq!(parse_size("0B"), Some(0.0));
        assert_eq!(parse_size("x"), None);
    }
}
