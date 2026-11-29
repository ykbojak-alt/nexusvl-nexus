//! M3U8 streaming download.
//!
//! 1. Read the master playlist and list the qualities (the UI's "4 qualities available")
//! 2. Read the segment list for the chosen quality, download 8 in parallel, each segment retried up to 3 times (the source of the segment bar s0..s4 states)
//! 3. AES-128-encrypted segments are decrypted in memory, then written to disk
//! 4. Concatenate in order (TS concatenated directly; fMP4 writes the init segment first), then losslessly remux into MP4 with ffmpeg (with `remux.rs` when there's no ffmpeg)
//!
//! Already-downloaded segments stay in the work directory, so pausing, retrying, or restarting after a crash never re-downloads them.

use super::{Ctx, MediaInfo, Output, SpeedMeter};
use crate::errors::{self, ErrorCode, Failure};
use crate::login::Jar;
use crate::model::{SegState, Variant};
use crate::tr;
use crate::tools::Tool;
use crate::util::{clock, mb};
use aes::cipher::{block_padding::Pkcs7, BlockDecryptMut, KeyIvInit};
use anyhow::{anyhow, bail, Result};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::Mutex;
use url::Url;

type Aes128CbcDec = cbc::Decryptor<aes::Aes128>;

/// Default number of concurrent segments; the actual value follows the "Download speed" setting (4 / 8 / 16), see `parallel()`.
pub const PARALLEL: usize = 8;

/// The thread count from settings → how many segments to download at once.
pub fn parallel(threads: u32) -> usize {
    (threads as usize).clamp(2, 16)
}
pub const MAX_TRIES: u8 = 3;

#[derive(Debug, Clone, PartialEq)]
pub struct Key {
    pub method: String,
    pub uri: Option<String>,
    pub iv: Option<[u8; 16]>,
    /// KEYFORMAT (Widevine / FairPlay / PlayReady DRM is written here)
    pub keyformat: Option<String>,
}

/// fMP4 initialization segment (`#EXT-X-MAP`). `range` is (length, offset): in Apple's example stream the whole video is one main.mp4,
/// and the init segment is only the first few hundred bytes (`BYTERANGE="719@0"`); fetching it without Range downloads the whole file as the init segment
#[derive(Debug, Clone, PartialEq)]
pub struct Init {
    pub uri: String,
    pub range: Option<(u64, u64)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub uri: String,
    pub dur: f64,
    pub seq: u64,
    pub key: Option<Key>,
    /// (length, offset)
    pub range: Option<(u64, Option<u64>)>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Media {
    pub segments: Vec<Segment>,
    pub map: Option<Init>,
    pub endlist: bool,
    /// `#EXT-X-TARGETDURATION`: the longest segment duration in seconds (used to decide how often to re-read the list while recording live)
    pub target: Option<f64>,
}

impl Media {
    pub fn duration(&self) -> f64 {
        self.segments.iter().map(|s| s.dur).sum()
    }
}

fn join(base: &Url, u: &str) -> String {
    base.join(u).map(|x| x.to_string()).unwrap_or_else(|_| u.to_string())
}

/// Parse an attribute list of the form `KEY="value",KEY2=value`.
pub fn attrs(s: &str) -> HashMap<String, String> {
    let mut m = HashMap::new();
    let mut rest = s;
    while !rest.is_empty() {
        let Some(eq) = rest.find('=') else { break };
        let k = rest[..eq].trim().trim_start_matches(',').trim().to_string();
        rest = &rest[eq + 1..];
        let v;
        if let Some(r) = rest.strip_prefix('"') {
            let end = r.find('"').unwrap_or(r.len());
            v = r[..end].to_string();
            rest = r.get(end + 1..).unwrap_or("");
        } else {
            let end = rest.find(',').unwrap_or(rest.len());
            v = rest[..end].to_string();
            rest = &rest[end..];
        }
        rest = rest.trim_start_matches(',');
        m.insert(k, v);
    }
    m
}

pub fn is_master(text: &str) -> bool {
    text.contains("#EXT-X-STREAM-INF")
}

/// Estimated size of one quality (MB, two decimals): bitrate (bit/s) × duration
pub(crate) fn size_mb(bps: f64, secs: f64) -> f64 {
    (bps * secs / 8.0 / 1e6 * 100.0).round() / 100.0
}

pub fn parse_master(text: &str, base: &Url) -> Vec<Variant> {
    let mut audio_groups: HashMap<String, String> = HashMap::new();
    for l in text.lines() {
        if let Some(a) = l.strip_prefix("#EXT-X-MEDIA:") {
            let a = attrs(a);
            if a.get("TYPE").map(String::as_str) == Some("AUDIO") {
                if let (Some(g), Some(u)) = (a.get("GROUP-ID"), a.get("URI")) {
                    let is_default = a.get("DEFAULT").map(String::as_str) == Some("YES");
                    if is_default || !audio_groups.contains_key(g) {
                        audio_groups.insert(g.clone(), join(base, u));
                    }
                }
            }
        }
    }
    let mut out = vec![];
    let mut pending: Option<HashMap<String, String>> = None;
    for l in text.lines().map(str::trim) {
        if let Some(a) = l.strip_prefix("#EXT-X-STREAM-INF:") {
            pending = Some(attrs(a));
        } else if !l.is_empty() && !l.starts_with('#') {
            if let Some(a) = pending.take() {
                let bw: f64 = a.get("AVERAGE-BANDWIDTH").or(a.get("BANDWIDTH")).and_then(|b| b.parse().ok()).unwrap_or(0.0);
                let res = a.get("RESOLUTION").cloned().unwrap_or_default();
                // Qualities are named by the short side: a portrait 1080×1920 is 1080p, not 1920p
                let mut wh = res.split('x').map(|x| x.trim().parse::<u32>().ok());
                let (w, h) = (wh.next().flatten(), wh.next().flatten());
                let h = match (w, h) {
                    (Some(w), Some(h)) => Some(w.min(h)),
                    (_, h) => h,
                };
                out.push(Variant {
                    r: res.replace('x', "×"),
                    p: h.map(|h| format!("{h}p")).unwrap_or_else(|| format!("{} kbps", (bw / 1000.0).round())),
                    b: (bw / 1e6 * 10.0).round() / 10.0,
                    mb: 0.0,
                    bps: bw,
                    uri: join(base, l),
                    audio: a.get("AUDIO").and_then(|g| audio_groups.get(g).cloned()),
                });
            }
        }
    }
    // Highest to lowest; for equal resolution keep the higher bitrate
    out.sort_by(|a, b| b.b.partial_cmp(&a.b).unwrap_or(std::cmp::Ordering::Equal));
    let mut seen = std::collections::HashSet::new();
    out.retain(|v| seen.insert(v.p.clone()));
    out
}

pub fn parse_media(text: &str, base: &Url) -> Result<Media> {
    if !text.trim_start().starts_with("#EXTM3U") {
        let head: String = text.trim_start().chars().take(200).collect();
        return Err(Failure::new(ErrorCode::NoMedia, tr!("This address isn't a valid M3U8 playlist"), format!("not an M3U8 playlist ({base}): {head}")).into());
    }
    let mut m = Media::default();
    let mut seq: u64 = 0;
    let mut key: Option<Key> = None;
    let mut dur: Option<f64> = None;
    let mut range: Option<(u64, Option<u64>)> = None;
    // When BYTERANGE omits the offset, continue from the end of the previous segment in the same file
    let mut next_off: HashMap<String, u64> = HashMap::new();
    for l in text.lines().map(str::trim) {
        if let Some(v) = l.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            seq = v.trim().parse().unwrap_or(0);
        } else if let Some(v) = l.strip_prefix("#EXT-X-TARGETDURATION:") {
            m.target = v.trim().parse().ok();
        } else if let Some(v) = l.strip_prefix("#EXT-X-KEY:") {
            let a = attrs(v);
            let method = a.get("METHOD").cloned().unwrap_or_default();
            key = if method == "NONE" {
                None
            } else {
                let iv = a.get("IV").and_then(|s| {
                    let h = s.trim_start_matches("0x").trim_start_matches("0X");
                    let b = hex::decode(format!("{h:0>32}")).ok()?;
                    b.try_into().ok()
                });
                Some(Key { method, uri: a.get("URI").map(|u| join(base, u)), iv, keyformat: a.get("KEYFORMAT").cloned() })
            };
        } else if let Some(v) = l.strip_prefix("#EXT-X-MAP:") {
            let a = attrs(v);
            m.map = a.get("URI").map(|u| Init {
                uri: join(base, u),
                range: a.get("BYTERANGE").and_then(|r| {
                    let mut p = r.split('@');
                    let len = p.next()?.trim().parse().ok()?;
                    let off = p.next().and_then(|x| x.trim().parse().ok()).unwrap_or(0);
                    Some((len, off))
                }),
            });
        } else if let Some(v) = l.strip_prefix("#EXTINF:") {
            dur = v.split(',').next().and_then(|d| d.trim().parse().ok());
        } else if let Some(v) = l.strip_prefix("#EXT-X-BYTERANGE:") {
            let mut p = v.split('@');
            let len = p.next().and_then(|x| x.trim().parse().ok()).unwrap_or(0);
            let off = p.next().and_then(|x| x.trim().parse().ok());
            range = Some((len, off));
        } else if l == "#EXT-X-ENDLIST" {
            m.endlist = true;
        } else if !l.is_empty() && !l.starts_with('#') {
            let uri = join(base, l);
            let range = range.take().map(|(len, off)| {
                let o = off.unwrap_or_else(|| next_off.get(&uri).copied().unwrap_or(0));
                next_off.insert(uri.clone(), o + len);
                (len, Some(o))
            });
            m.segments.push(Segment { uri, dur: dur.take().unwrap_or(0.0), seq, key: key.clone(), range });
            seq += 1;
        }
    }
    Ok(m)
}

/// Every place that sends a request carries `jar`: cookies from the extension or login store, chosen per request URL (it never sends a site's cookies to another CDN)
async fn fetch_text(http: &reqwest::Client, url: &str, headers: &BTreeMap<String, String>, jar: &Jar) -> Result<String> {
    let mut r = http.get(url);
    for (k, v) in headers {
        r = r.header(k, v);
    }
    r = jar.apply(r, url, headers);
    let resp = r.send().await.map_err(|e| errors::from_reqwest(&e, url))?;
    if !resp.status().is_success() {
        return Err(errors::http_status(resp.status().as_u16(), url).into());
    }
    Ok(resp.text().await.map_err(|e| errors::from_reqwest(&e, url))?)
}

fn live_failure(url: &str) -> Failure {
    Failure::new(ErrorCode::Live, tr!("This is a live stream in progress"), format!("M3U8 has no #EXT-X-ENDLIST: {url}"))
}

/// Whether the encryption method / KEYFORMAT is DRM (Widevine, PlayReady, FairPlay, CENC's SAMPLE-AES). AES-128 doesn't count (we can decrypt it)
pub fn drm_key(method: &str, keyformat: Option<&str>) -> bool {
    let m = method.to_ascii_uppercase();
    let kf = keyformat.unwrap_or("").to_ascii_lowercase();
    matches!(m.as_str(), "SAMPLE-AES" | "SAMPLE-AES-CTR" | "SAMPLE-AES-CENC" | "ISO-23001-7")
        || kf.contains("edef8ba9-79d6-4ace-a3c8-27dcd51d21ed")
        || kf.contains("9a04f079-9840-4286-ab92-e65be0885f95")
        || kf.contains("com.microsoft.playready")
        || kf.contains("com.apple.streamingkeydelivery")
        || kf.contains("com.widevine")
}

/// A DRM key in the segment or master list: say so at probe time, so the user doesn't only find out after choosing a quality and starting the download (FIXES item 19)
fn drm_in(master: Option<&str>, media: &Media) -> Option<String> {
    for l in master.unwrap_or("").lines().map(str::trim) {
        if let Some(v) = l.strip_prefix("#EXT-X-SESSION-KEY:") {
            let a = attrs(v);
            if drm_key(a.get("METHOD").map(String::as_str).unwrap_or(""), a.get("KEYFORMAT").map(String::as_str)) {
                return Some(format!("EXT-X-SESSION-KEY: {v}"));
            }
        }
    }
    media.segments.iter().filter_map(|s| s.key.as_ref()).find(|k| drm_key(&k.method, k.keyformat.as_deref())).map(|k| format!("EXT-X-KEY: METHOD={} KEYFORMAT={}", k.method, k.keyformat.as_deref().unwrap_or("")))
}

fn drm_failure(url: &str, why: String) -> Failure {
    Failure::new(ErrorCode::Drm, tr!("This video is copy-protected (DRM). NexusVL can't download it"), format!("{why} ({url})"))
}

/// Read a playlist: if it's a master list, read the first variant (the highest bitrate) and return its segment list. Used for live detection and preview-clip detection
pub(crate) async fn media_of(http: &reqwest::Client, url: &str, headers: &BTreeMap<String, String>) -> Result<Media> {
    let jar = Jar::default();
    let text = fetch_text(http, url, headers, &jar).await?;
    if !is_master(&text) {
        return parse_media(&text, &Url::parse(url)?);
    }
    let vars = parse_master(&text, &Url::parse(url)?);
    let v = vars.first().ok_or_else(|| anyhow!("master playlist has no variants"))?;
    parse_media(&fetch_text(http, &v.uri, headers, &jar).await?, &Url::parse(&v.uri)?)
}

pub struct Probe {
    pub variants: Vec<Variant>,
    /// When there's only one quality, give the segment-list URL directly
    pub media_url: Option<String>,
    pub info: MediaInfo,
    /// Currently live (the segment list has no end). Only read when `probe_live`'s `record_live` is true
    pub live: bool,
}

pub async fn probe(http: &reqwest::Client, url: &str, headers: &BTreeMap<String, String>, jar: &Jar) -> Result<Probe> {
    probe_live(http, url, headers, jar, false).await
}

/// Same as `probe`; when `record_live` is true, a currently-live list doesn't error but returns `live: true` (record from now on)
pub async fn probe_live(http: &reqwest::Client, url: &str, headers: &BTreeMap<String, String>, jar: &Jar, record_live: bool) -> Result<Probe> {
    let base = Url::parse(url)?;
    let text = fetch_text(http, url, headers, jar).await?;
    if !is_master(&text) {
        let m = parse_media(&text, &base)?;
        if let Some(why) = drm_in(None, &m) {
            return Err(drm_failure(url, why).into());
        }
        if !m.endlist && !record_live {
            return Err(live_failure(url).into());
        }
        let live = !m.endlist;
        let d = (!live).then(|| m.duration());
        return Ok(Probe { variants: vec![], media_url: Some(url.to_string()), info: MediaInfo { duration: d, live_status: live.then(|| "is_live".into()), ..Default::default() }, live });
    }
    let mut vars = parse_master(&text, &base);
    if vars.is_empty() {
        return Err(Failure::new(ErrorCode::NoMedia, tr!("Couldn't find a quality to download"), format!("master playlist has no variants: {url}")).into());
    }
    // Read the highest quality's segment list to get the duration, used to estimate each quality's size
    let top = fetch_text(http, &vars[0].uri, headers, jar).await?;
    let m = parse_media(&top, &Url::parse(&vars[0].uri)?)?;
    if let Some(why) = drm_in(Some(&text), &m) {
        return Err(drm_failure(url, why).into());
    }
    if !m.endlist && !record_live {
        return Err(live_failure(url).into());
    }
    let h = vars[0].p.trim_end_matches('p').parse().ok();
    if !m.endlist {
        // A live stream has no total duration, so each quality's size can't be estimated (shown as 0)
        return Ok(Probe { variants: vars, media_url: None, info: MediaInfo { height: h, live_status: Some("is_live".into()), ..Default::default() }, live: true });
    }
    let d = m.duration();
    // Computed from the raw bitrate, kept to two decimals: previously the bitrate was rounded to 0.1 Mbps and the result then rounded to MB, so short clips made two qualities look the same size (10 s at 0.94 / 0.43 Mbps both became 1 MB)
    for v in &mut vars {
        v.mb = size_mb(v.bps, d);
    }
    Ok(Probe { variants: vars, media_url: None, info: MediaInfo { duration: Some(d), height: h, ..Default::default() }, live: false })
}

fn decrypt(data: &[u8], key: &[u8; 16], iv: &[u8; 16]) -> Result<Vec<u8>> {
    let mut buf = data.to_vec();
    let n = Aes128CbcDec::new(key.into(), iv.into())
        .decrypt_padded_mut::<Pkcs7>(&mut buf)
        .map_err(|_| anyhow!(tr!("Couldn't decrypt the segment")))?
        .len();
    buf.truncate(n);
    Ok(buf)
}

fn seq_iv(seq: u64) -> [u8; 16] {
    let mut iv = [0u8; 16];
    iv[8..].copy_from_slice(&seq.to_be_bytes());
    iv
}

struct Shared {
    keys: Mutex<HashMap<String, [u8; 16]>>,
    bytes: Mutex<f64>,
    /// The reason for the last segment that kept failing (used for error classification)
    last_err: Mutex<Option<String>>,
}

async fn fetch_segment(http: &reqwest::Client, seg: &Segment, headers: &BTreeMap<String, String>, jar: &Jar, sh: &Shared) -> Result<Vec<u8>> {
    let mut r = http.get(&seg.uri);
    for (k, v) in headers {
        r = r.header(k, v);
    }
    r = jar.apply(r, &seg.uri, headers);
    if let Some((len, off)) = seg.range {
        let o = off.unwrap_or(0);
        r = r.header("Range", format!("bytes={}-{}", o, o + len.saturating_sub(1)));
    }
    // Only limit "connect and receive the response headers" and "the gap between two data chunks", not the total download time:
    // a large segment on a multi-connection, average-speed download takes a long time, so a total timeout would treat a normal download as a failure and retry it over and over.
    const IDLE: std::time::Duration = std::time::Duration::from_secs(30);
    let resp = tokio::time::timeout(IDLE, r.send()).await.map_err(|_| anyhow!(tr!("Connection timed out")))??;
    if !resp.status().is_success() {
        bail!("HTTP {}", resp.status().as_u16());
    }
    let mut body = Vec::new();
    let mut stream = resp.bytes_stream();
    use futures_util::StreamExt;
    let mut counted = 0.0;
    let res: Result<()> = async {
        while let Some(c) = tokio::time::timeout(IDLE, stream.next()).await.map_err(|_| anyhow!(tr!("No data received for 30 seconds")))? {
            let c = c?;
            counted += c.len() as f64;
            *sh.bytes.lock().await += c.len() as f64;
            body.extend_from_slice(&c);
        }
        Ok(())
    }
    .await;
    if let Err(e) = res {
        // This attempt didn't finish; give back the bytes already counted into progress, to be recounted on retry
        *sh.bytes.lock().await -= counted;
        return Err(e);
    }
    if let Some(k) = &seg.key {
        if k.method != "AES-128" {
            // Segment errors are finally classified by text (seg_failure): every language recognizes SAMPLE-AES in the message.
            // DRM keys are caught at probe time (drm_in); few reach here
            bail!("{}", tr!("Unsupported encryption method {method} (the video probably uses DRM protection)", method = k.method));
        }
        let ku = k.uri.clone().ok_or_else(|| anyhow!(tr!("The key URL is missing")))?;
        let key = {
            let mut cache = sh.keys.lock().await;
            if let Some(k) = cache.get(&ku) {
                *k
            } else {
                let mut r = http.get(&ku);
                for (hk, hv) in headers {
                    r = r.header(hk, hv);
                }
                r = jar.apply(r, &ku, headers);
                let b = r.send().await?.bytes().await?;
                let arr: [u8; 16] = b.as_ref().try_into().map_err(|_| anyhow!(tr!("The key has the wrong length")))?;
                cache.insert(ku.clone(), arr);
                arr
            }
        };
        body = decrypt(&body, &key, &k.iv.unwrap_or_else(|| seq_iv(seg.seq)))?;
    }
    Ok(body)
}

/// Download all segments in a segment list, updating job.segs[offset..]. Returns each segment's local path.
/// Second return value: the reason for the last segment that kept failing (None if all succeeded).
async fn download_segments(ctx: &Ctx, media: &Media, dir: &Path, offset: usize, headers: &BTreeMap<String, String>, jar: &Jar) -> Result<(Vec<PathBuf>, Option<String>)> {
    tokio::fs::create_dir_all(dir).await?;
    let n = media.segments.len();
    let paths: Vec<PathBuf> = (0..n).map(|i| dir.join(format!("{i:05}.seg"))).collect();
    // Segments already present count as done
    let mut todo = vec![];
    ctx.h.update(|j| {
        for (i, p) in paths.iter().enumerate() {
            if p.exists() {
                j.segs[offset + i] = SegState::Done;
            } else if j.segs[offset + i] != SegState::Failed {
                j.segs[offset + i] = SegState::Wait;
            }
        }
    });
    let snap = ctx.h.snapshot();
    for (i, p) in paths.iter().enumerate() {
        if !p.exists() && snap.segs[offset + i] != SegState::Failed {
            todo.push(i);
        }
    }
    let sh = Arc::new(Shared { keys: Mutex::new(HashMap::new()), bytes: Mutex::new(0.0), last_err: Mutex::new(None) });
    let sem = Arc::new(tokio::sync::Semaphore::new(parallel(ctx.settings.threads)));
    let mut set = tokio::task::JoinSet::new();
    for i in todo {
        let seg = media.segments[i].clone();
        let path = paths[i].clone();
        let (http, h, headers, jar, sh, sem) = (ctx.http.clone(), ctx.h.clone(), headers.clone(), jar.clone(), sh.clone(), sem.clone());
        set.spawn(async move {
            let _permit = sem.acquire_owned().await;
            h.update(|j| j.segs[offset + i] = SegState::Loading);
            let mut tries = h.snapshot().tries.get(offset + i).copied().unwrap_or(0);
            let mut last_err = String::new();
            loop {
                match fetch_segment(&http, &seg, &headers, &jar, &sh).await {
                    Ok(data) => {
                        let tmp = path.with_extension("part");
                        let ok = async {
                            let mut f = tokio::fs::File::create(&tmp).await?;
                            f.write_all(&data).await?;
                            f.flush().await?;
                            tokio::fs::rename(&tmp, &path).await
                        }
                        .await;
                        if ok.is_ok() {
                            h.update(|j| {
                                j.segs[offset + i] = SegState::Done;
                                if tries > 0 {
                                    j.log(tr!("Downloaded successfully on retry"));
                                }
                            });
                            return;
                        }
                    }
                    Err(e) => {
                        tracing::debug!("segment {i} failed: {e}");
                        last_err = e.to_string();
                    }
                }
                tries += 1;
                if tries >= MAX_TRIES {
                    h.update(|j| {
                        j.segs[offset + i] = SegState::Failed;
                        j.tries[offset + i] = tries;
                        j.error(tr!("Segment {index} kept failing to download ({reason})", index = offset + i + 1, reason = last_err));
                    });
                    *sh.last_err.lock().await = Some(format!("{} → {last_err}", seg.uri));
                    return;
                }
                h.update(|j| {
                    j.segs[offset + i] = SegState::Retrying;
                    j.tries[offset + i] = tries;
                    j.warn(tr!("The network is unstable. Segment {index} didn't download, retrying automatically ({reason})", index = offset + i + 1, reason = last_err));
                });
                tokio::time::sleep(std::time::Duration::from_millis(800 * tries as u64)).await;
                h.update(|j| j.segs[offset + i] = SegState::Loading);
            }
        });
    }
    // Progress reporting
    let total_segs = ctx.h.snapshot().segs.len().max(1);
    let est_total = ctx.h.snapshot().size;
    let mut meter = SpeedMeter::default();
    let mut last_pct_logged = 0usize;
    let done0 = ctx.h.snapshot().segs.iter().filter(|s| **s == SegState::Done).count();
    loop {
        tokio::select! {
            r = set.join_next() => { if r.is_none() { break; } }
            _ = tokio::time::sleep(std::time::Duration::from_millis(400)) => {}
        }
        let b = *sh.bytes.lock().await;
        let sp = meter.push(b);
        ctx.h.update(|j| {
            let done = j.segs.iter().filter(|s| **s == SegState::Done).count();
            // With large segments, counting by segment number jumps too much; include the bytes in flight, but not beyond the estimated size
            let by_segs = est_total * done as f64 / total_segs as f64;
            let by_bytes = (est_total * done0 as f64 / total_segs as f64 + mb(b)).min(est_total * 0.99);
            j.got = if done == total_segs { est_total } else { by_segs.max(by_bytes) };
            j.speed = mb(sp);
            let pct = done * 100 / total_segs;
            if pct / 25 > last_pct_logged / 25 && pct < 100 {
                j.log(tr!("Downloaded {percent}%", percent = pct / 25 * 25));
            }
            last_pct_logged = pct;
        });
    }
    let why = sh.last_err.lock().await.clone();
    Ok((paths, why))
}

/// A segment that keeps failing → error code: with an HTTP status (403, 404, …) use the status, otherwise treat it as a network problem (the UI shows "Try again").
fn seg_failure(why: &str, url: &str) -> Failure {
    static RE: once_cell::sync::Lazy<regex::Regex> = once_cell::sync::Lazy::new(|| regex::Regex::new(r"HTTP (\d{3})").unwrap());
    if let Some(st) = RE.captures(why).and_then(|c| c[1].parse::<u16>().ok()) {
        let mut f = errors::http_status(st, url);
        f.raw = why.to_string();
        return f;
    }
    let f = errors::classify(why, url);
    match f.code {
        ErrorCode::Unknown | ErrorCode::Network => Failure::new(ErrorCode::Network, tr!("A small part kept failing to download. You can try again"), why),
        _ => f,
    }
}

/// Write the segments in order into one file.
async fn concat(paths: &[PathBuf], init: Option<&[u8]>, out: &Path) -> Result<()> {
    let mut f = tokio::fs::File::create(out).await?;
    if let Some(i) = init {
        f.write_all(i).await?;
    }
    for p in paths {
        let b = tokio::fs::read(p).await?;
        f.write_all(&b).await?;
    }
    f.flush().await?;
    Ok(())
}

/// Download the selected quality and produce an MP4.
pub async fn download(ctx: &Ctx, media_url: &str, audio_url: Option<&str>, out: &Path) -> Result<Output> {
    let req = ctx.h.snapshot().req;
    let headers = req.headers.clone();
    let jar = ctx.auth.jar();
    let media = parse_media(&fetch_text(&ctx.http, media_url, &headers, &jar).await?, &Url::parse(media_url)?)?;
    if media.segments.is_empty() {
        return Err(Failure::new(ErrorCode::NoMedia, tr!("The segment list is empty"), format!("no segments: {media_url}")).into());
    }
    let audio = match audio_url {
        Some(u) => Some(parse_media(&fetch_text(&ctx.http, u, &headers, &jar).await?, &Url::parse(u)?)?),
        None => None,
    };
    let nv = media.segments.len();
    let na = audio.as_ref().map(|a| a.segments.len()).unwrap_or(0);
    ctx.h.update(|j| {
        if j.segs.len() != nv + na {
            j.segs = vec![SegState::Wait; nv + na];
            j.tries = vec![0; nv + na];
        }
        if j.dur.is_empty() {
            j.dur = clock(media.duration());
        }
    });
    let work = ctx.paths.work.join(format!("hls-{}", crate::util::url_key(media_url)));
    let (vpaths, verr) = download_segments(ctx, &media, &work.join("v"), 0, &headers, &jar).await?;
    let (apaths, aerr) = match &audio {
        Some(a) => {
            let (p, e) = download_segments(ctx, a, &work.join("a"), nv, &headers, &jar).await?;
            (Some(p), e)
        }
        None => (None, None),
    };
    let failed = ctx.h.snapshot().segs.iter().filter(|s| **s == SegState::Failed).count();
    if failed > 0 {
        return Err(seg_failure(&aerr.or(verr).unwrap_or_default(), media_url).into());
    }

    // Merge
    ctx.h.update(|j| {
        j.phase = crate::model::Phase::Merge;
        j.merge = 0.0;
        j.speed = 0.0;
        j.log(tr!("Download complete. Creating the video file"));
    });
    let init = match &media.map {
        Some(u) => Some(fetch_init(&ctx.http, u, &headers, &jar).await?),
        None => None,
    };
    let joined_v = work.join(if media.map.is_some() { "video.mp4" } else { "video.ts" });
    concat(&vpaths, init.as_deref(), &joined_v).await?;
    let joined_a = if let (Some(a), Some(p)) = (&audio, &apaths) {
        let init = match &a.map {
            Some(u) => Some(fetch_init(&ctx.http, u, &headers, &jar).await?),
            None => None,
        };
        let jp = work.join(if a.map.is_some() { "audio.mp4" } else { "audio.ts" });
        concat(p, init.as_deref(), &jp).await?;
        Some(jp)
    } else {
        None
    };
    ctx.h.update(|j| j.merge = 30.0);

    // No ffmpeg (on phones, per the Runner): remux in Rust (engine/remux.rs), no transcoding
    if !ctx.tools.has(Tool::Ffmpeg) {
        let h = ctx.h.clone();
        super::remux::remux_async(joined_v.clone(), joined_a.clone(), out.to_path_buf(), work.join("remux"), move |p| {
            h.update(|j| j.merge = 30.0 + p * 70.0);
        })
        .await?;
        ctx.h.update(|j| j.merge = 100.0);
        let _ = tokio::fs::remove_dir_all(&work).await;
        return Ok(Output { path: out.to_path_buf(), format_done: true });
    }
    let total = media.duration();
    let mut c = ctx.tools.command(Tool::Ffmpeg)?;
    c.args(["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-progress", "pipe:1", "-i"]).arg(&joined_v);
    if let Some(a) = &joined_a {
        c.arg("-i").arg(a).args(["-map", "0:v:0", "-map", "1:a:0"]);
    }
    c.args(["-c", "copy", "-bsf:a", "aac_adtstoasc", "-movflags", "+faststart"]).arg(out);
    c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let mut child = crate::tools::spawn(&mut c)?;
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    while let Some(l) = lines.next_line().await? {
        if let Some(t) = crate::ffmpeg::parse_progress_time(&l) {
            let pct = if total > 0.0 { (t / total).min(1.0) } else { 0.5 };
            ctx.h.update(|j| j.merge = 30.0 + pct * 70.0);
        }
    }
    let st = child.wait().await?;
    if !st.success() {
        let mut e = String::new();
        use tokio::io::AsyncReadExt;
        if let Some(mut s) = child.stderr.take() {
            let _ = s.read_to_string(&mut e).await;
        }
        // For some streams aac_adtstoasc doesn't apply; drop it and try again
        let mut c = ctx.tools.command(Tool::Ffmpeg)?;
        c.args(["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-i"]).arg(&joined_v);
        if let Some(a) = &joined_a {
            c.arg("-i").arg(a).args(["-map", "0:v:0", "-map", "1:a:0"]);
        }
        c.args(["-c", "copy", "-movflags", "+faststart"]).arg(out);
        let r = crate::tools::run_full(c, std::time::Duration::from_secs(3600)).await?;
        if !r.ok {
            return Err(errors::classify_ffmpeg(&format!("{e}\n{}", r.stderr), media_url).into());
        }
    }
    ctx.h.update(|j| j.merge = 100.0);
    let _ = tokio::fs::remove_dir_all(&work).await;
    Ok(Output { path: out.to_path_buf(), format_done: true })
}

// ------------------------------------------------------------------ Recording live (live lists sniffed by the extension, a pasted live M3U8)

/// One track of a live stream (video, or a separate audio track): which segment it's up to and which file it writes to
struct LiveTrack {
    url: String,
    /// `<dir>/video` or `<dir>/audio`; the extension (.mp4 / .ts) is added when the list is first read, depending on whether there's an init segment
    stem: PathBuf,
    file: Option<PathBuf>,
    /// The next segment's sequence number (counting from `#EXT-X-MEDIA-SEQUENCE`); None before starting
    next: Option<u64>,
    bytes: u64,
    /// The list has `#EXT-X-ENDLIST`: the live stream has ended
    ended: bool,
    /// The longest segment duration in seconds
    target: f64,
    /// How many segments in a row failed to download (network dropped, URL expired)
    misses: u32,
}

impl LiveTrack {
    fn new(url: &str, stem: PathBuf) -> LiveTrack {
        LiveTrack { url: url.to_string(), stem, file: None, next: None, bytes: 0, ended: false, target: 6.0, misses: 0 }
    }

    /// Read the list once and append the newly appeared segments to the file in order. Returns how many were appended this time.
    /// "Stop and save" pressed (`ctx.finish`): drop the segment being downloaded; everything already appended is a complete segment (never interrupted mid-write)
    async fn poll(&mut self, ctx: &Ctx, headers: &BTreeMap<String, String>, jar: &Jar, sh: &Shared) -> Result<usize> {
        let text = tokio::select! {
            r = fetch_text(&ctx.http, &self.url, headers, jar) => r?,
            _ = ctx.finish.cancelled() => return Ok(0),
        };
        let m = parse_media(&text, &Url::parse(&self.url)?)?;
        self.target = m.target.or_else(|| m.segments.last().map(|s| s.dur)).filter(|t| *t > 0.0).unwrap_or(6.0);
        self.ended = m.endlist;
        let (Some(first), Some(last)) = (m.segments.first().map(|s| s.seq), m.segments.last().map(|s| s.seq)) else { return Ok(0) };
        let file = match &self.file {
            Some(f) => f.clone(),
            None => {
                let f = self.stem.with_extension(if m.map.is_some() { "mp4" } else { "ts" });
                let mut out = tokio::fs::File::create(&f).await?;
                // fMP4: write the init segment once; appending the later segments directly gives a playable fragmented MP4
                if let Some(init) = &m.map {
                    out.write_all(&fetch_init(&ctx.http, init, headers, jar).await?).await?;
                    out.flush().await?;
                }
                self.file = Some(f.clone());
                f
            }
        };
        // The first time, start from the newest 3 segments (like ffmpeg and yt-dlp when recording live — a small margin, so it doesn't wait at the very start);
        // The stream restarted and the sequence numbers reset (the new list's last segment is far earlier than what we're appending to): also restart from the newest 3 segments
        let start = match self.next {
            Some(n) if n <= last + 1 || n - last <= 30 => n,
            _ => m.segments[m.segments.len().saturating_sub(3)].seq,
        };
        if self.next.is_some() && start < first {
            let lost = first - start;
            ctx.h.update(|j| j.warn(tr!("The network fell behind the live stream, so {n} segments weren't recorded", n = lost)));
        }
        let mut n = 0;
        let mut f = tokio::fs::OpenOptions::new().append(true).open(&file).await?;
        for seg in m.segments.iter().filter(|s| s.seq >= start) {
            let got = tokio::select! {
                r = fetch_retry(&ctx.http, seg, headers, jar, sh) => r,
                _ = ctx.finish.cancelled() => break,
            };
            match got {
                Ok(data) => {
                    f.write_all(&data).await?;
                    self.bytes += data.len() as u64;
                    self.misses = 0;
                    n += 1;
                }
                Err(e) => {
                    self.misses += 1;
                    let why = e.to_string();
                    ctx.h.update(|j| j.warn(tr!("Skipped a live stream segment that kept failing ({reason})", reason = why)));
                    if self.misses >= 10 {
                        return Err(seg_failure(&format!("{} → {why}", seg.uri), &self.url).into());
                    }
                }
            }
            self.next = Some(seg.seq + 1);
        }
        f.flush().await?;
        Ok(n)
    }
}

/// Record live: re-read the segment list every so often and append the newly appeared segments in order, until "Stop and save" (`ctx.finish`) or the stream ends (ENDLIST appears in the list).
/// The concatenated raw data lives in `<data dir>/work/hls-rec-…/` (if NexusVL exits midway, it's tidied from here next time), and is finally remuxed as-is into a playable file next to `out`
/// (extension decided by content, see `ffmpeg::tidy_recording`). Network dropped, URL expired: whatever was recorded is still saved; only recording nothing counts as failure
pub async fn record(ctx: &Ctx, media_url: &str, audio_url: Option<&str>, out: &Path) -> Result<Output> {
    let req = ctx.h.snapshot().req;
    let headers = req.headers.clone();
    let jar = ctx.auth.jar();
    let work = ctx.paths.work.join(format!("hls-rec-{}-{}", crate::util::url_key(media_url), crate::util::now_ms()));
    tokio::fs::create_dir_all(&work).await?;
    ctx.note_raw(&work);
    let sh = Shared { keys: Mutex::new(HashMap::new()), bytes: Mutex::new(0.0), last_err: Mutex::new(None) };
    let mut v = LiveTrack::new(media_url, work.join("video"));
    let mut a = audio_url.map(|u| LiveTrack::new(u, work.join("audio")));
    let mut meter = SpeedMeter::default();
    let mut fails = 0u32;
    let mut broke: Option<anyhow::Error> = None;
    let mut stopped = false;
    loop {
        let step = async {
            let mut n = v.poll(ctx, &headers, &jar, &sh).await?;
            if let Some(a) = a.as_mut() {
                n += a.poll(ctx, &headers, &jar, &sh).await?;
            }
            anyhow::Ok(n)
        };
        // Don't interrupt here: poll checks for "stop" between segments itself, so everything written to the file is a complete segment
        let got = step.await;
        if ctx.finish.is_cancelled() {
            stopped = true;
            break;
        }
        let n = match got {
            Ok(n) => {
                fails = 0;
                n
            }
            Err(e) => {
                // The list can't be read right now (network hiccup): read again later; only 5 failures in a row count as disconnected
                fails += 1;
                if fails >= 5 {
                    broke = Some(e);
                    break;
                }
                0
            }
        };
        let total = v.bytes + a.as_ref().map(|a| a.bytes).unwrap_or(0);
        let sp = meter.push(total as f64);
        ctx.h.update(|j| {
            j.got = mb(total as f64);
            j.speed = mb(sp);
        });
        if v.ended && a.as_ref().is_none_or(|a| a.ended) {
            ctx.h.update(|j| j.log(tr!("The live stream ended")));
            break;
        }
        // New segments: wait one segment duration and re-read; none: wait half a segment (the HLS spec's suggestion), at least 1 second, at most 10 seconds
        let wait = if n > 0 { v.target } else { v.target / 2.0 }.clamp(1.0, 10.0);
        tokio::select! {
            _ = tokio::time::sleep(std::time::Duration::from_secs_f64(wait)) => {}
            _ = ctx.finish.cancelled() => { stopped = true; break; }
        }
    }
    let total = v.bytes + a.as_ref().map(|a| a.bytes).unwrap_or(0);
    if total == 0 {
        let _ = tokio::fs::remove_dir_all(&work).await;
        return Err(broke.unwrap_or_else(|| anyhow!(tr!("Nothing has been recorded yet"))));
    }
    if let Some(e) = &broke {
        let f = errors::from_anyhow(e, media_url);
        ctx.h.update(|j| j.warn(tr!("Recording was interrupted ({reason}). What was recorded is still saved", reason = f.message)));
    }
    // If stop was pressed, act(Stop) is already recorded; the stream ending on its own or the network dropping is recorded here (may be recorded twice, which is fine)
    ctx.note_stopping();
    if !stopped && broke.is_none() {
        tracing::debug!("The live playlist ended; recording finished");
    }
    ctx.h.update(|j| j.log(tr!("Turning what was recorded into a playable file")));
    let dir = out.parent().unwrap_or(Path::new("."));
    let stem = out.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let vfile = v.file.clone().ok_or_else(|| anyhow!(tr!("Nothing has been recorded yet")))?;
    let afile = a.as_ref().and_then(|a| a.file.clone()).filter(|_| a.as_ref().is_some_and(|a| a.bytes > 0));
    let path = crate::ffmpeg::tidy_recording(&ctx.tools, &vfile, afile.as_deref(), dir, &stem).await?;
    let _ = tokio::fs::remove_dir_all(&work).await;
    Ok(Output { path, format_done: true })
}

/// The recorded part in the live-recording work directory (for tidying when NexusVL exits mid-recording and reopens): the video track and the separate audio track
pub fn recorded_tracks(dir: &Path) -> (Option<PathBuf>, Option<PathBuf>) {
    let pick = |stem: &str| ["mp4", "ts"].iter().map(|e| dir.join(format!("{stem}.{e}"))).find(|p| std::fs::metadata(p).is_ok_and(|m| m.len() > 0));
    (pick("video"), pick("audio"))
}

// ------------------------------------------------------------------ Downloading only a short piece (CLI --sample)

async fn fetch_retry(http: &reqwest::Client, seg: &Segment, headers: &BTreeMap<String, String>, jar: &Jar, sh: &Shared) -> Result<Vec<u8>> {
    let mut tries = 0u8;
    loop {
        match fetch_segment(http, seg, headers, jar, sh).await {
            Ok(b) => return Ok(b),
            Err(e) => {
                tries += 1;
                if tries >= MAX_TRIES {
                    return Err(e);
                }
                tokio::time::sleep(std::time::Duration::from_millis(800 * tries as u64)).await;
            }
        }
    }
}

async fn fetch_init(http: &reqwest::Client, init: &Init, headers: &BTreeMap<String, String>, jar: &Jar) -> Result<Vec<u8>> {
    let url = init.uri.as_str();
    let mut r = http.get(url);
    for (k, v) in headers {
        r = r.header(k, v);
    }
    r = jar.apply(r, url, headers);
    if let Some((len, off)) = init.range {
        r = r.header("Range", format!("bytes={}-{}", off, off + len.saturating_sub(1)));
    }
    let resp = r.send().await.map_err(|e| errors::from_reqwest(&e, url))?;
    if !resp.status().is_success() {
        return Err(errors::http_status(resp.status().as_u16(), url).into());
    }
    let mut b = resp.bytes().await?.to_vec();
    // The server ignored Range and returned the whole file (200): keep only the piece we want
    if let Some((len, off)) = init.range {
        if b.len() as u64 > len {
            let start = (off as usize).min(b.len());
            let end = (start + len as usize).min(b.len());
            b = b[start..end].to_vec();
        }
    }
    Ok(b)
}

/// Download the leading segments and stop once `max_bytes` (or the duration `max_secs`) is reached; returns how many seconds were downloaded.
async fn sample_track(http: &reqwest::Client, url: &str, headers: &BTreeMap<String, String>, jar: &Jar, max_bytes: u64, max_secs: Option<f64>, out: &Path) -> Result<f64> {
    let media = parse_media(&fetch_text(http, url, headers, jar).await?, &Url::parse(url)?)?;
    if media.segments.is_empty() {
        return Err(Failure::new(ErrorCode::NoMedia, tr!("The segment list is empty"), format!("no segments: {url}")).into());
    }
    let sh = Shared { keys: Mutex::new(HashMap::new()), bytes: Mutex::new(0.0), last_err: Mutex::new(None) };
    let mut f = tokio::fs::File::create(out).await?;
    if let Some(m) = &media.map {
        f.write_all(&fetch_init(http, m, headers, jar).await?).await?;
    }
    let (mut got, mut secs) = (0u64, 0.0);
    for seg in &media.segments {
        let b = fetch_retry(http, seg, headers, jar, &sh).await.map_err(|e| seg_failure(&format!("{} → {e:#}", seg.uri), url))?;
        got += b.len() as u64;
        secs += seg.dur;
        f.write_all(&b).await?;
        let enough = match max_secs {
            Some(t) => secs >= t,
            None => got >= max_bytes,
        };
        if enough {
            break;
        }
    }
    f.flush().await?;
    Ok(secs)
}

/// Download only a short piece from the start and remux it into an MP4 (CLI `nexusvl download --sample`, for batch testing).
/// Video is cut by size (stop once `max_bytes` is reached); a separate audio list is cut to the video's duration.
pub async fn sample(http: &reqwest::Client, tools: &crate::tools::Toolbox, media_url: &str, audio_url: Option<&str>, headers: &BTreeMap<String, String>, max_bytes: u64, work: &Path, out: &Path) -> Result<()> {
    tokio::fs::create_dir_all(work).await?;
    // The CLI sample: no login state
    let jar = &Jar::default();
    let probe_media = parse_media(&fetch_text(http, media_url, headers, jar).await?, &Url::parse(media_url)?)?;
    let ext = if probe_media.map.is_some() { "mp4" } else { "ts" };
    let v = work.join(format!("video.{ext}"));
    let secs = sample_track(http, media_url, headers, jar, max_bytes, None, &v).await?;
    let a = match audio_url {
        Some(u) => {
            let p = work.join("audio.part");
            sample_track(http, u, headers, jar, u64::MAX, Some(secs), &p).await?;
            Some(p)
        }
        None => None,
    };
    let run = |bsf: bool| {
        let mut c = tools.command(Tool::Ffmpeg)?;
        c.args(["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-i"]).arg(&v);
        if let Some(a) = &a {
            c.arg("-i").arg(a).args(["-map", "0:v:0", "-map", "1:a:0"]);
        }
        c.args(["-c", "copy"]);
        if bsf {
            c.args(["-bsf:a", "aac_adtstoasc"]);
        }
        c.args(["-movflags", "+faststart"]).arg(out);
        anyhow::Ok(c)
    };
    let r = crate::tools::run_full(run(true)?, std::time::Duration::from_secs(600)).await?;
    if !r.ok {
        let r2 = crate::tools::run_full(run(false)?, std::time::Duration::from_secs(600)).await?;
        if !r2.ok {
            return Err(errors::classify_ffmpeg(&format!("{}\n{}", r.stderr, r2.stderr), media_url).into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variant_sizes_follow_bitrate() {
        // Measured master list from iOS: 10 seconds, two qualities at 0.94 / 0.43 Mbps. Both used to be estimated at 1 MB
        let t = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=998656,AVERAGE-BANDWIDTH=939248,RESOLUTION=640x360\n0.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=469248,AVERAGE-BANDWIDTH=434656,RESOLUTION=320x180\n1.m3u8\n";
        let v = parse_master(t, &Url::parse("http://h/m.m3u8").unwrap());
        let (a, b) = (size_mb(v[0].bps, 10.0), size_mb(v[1].bps, 10.0));
        assert_eq!((a, b), (1.17, 0.54));
        assert!(a > b);
        // The displayed bitrate still has one decimal
        assert_eq!((v[0].b, v[1].b), (0.9, 0.4));
    }

    #[test]
    fn segment_failures() {
        let f = seg_failure("https://cdn.a.com/s1.ts → HTTP 403", "https://cdn.a.com/index.m3u8");
        assert_eq!(f.code, ErrorCode::NeedVerify);
        assert!(f.raw.contains("s1.ts"));
        assert_eq!(seg_failure("https://cdn.a.com/s1.ts → HTTP 404", "https://cdn.a.com/index.m3u8").code, ErrorCode::Unavailable);
        let f = seg_failure("https://cdn.a.com/s1.ts → no data received for 30 seconds", "https://cdn.a.com/index.m3u8");
        assert_eq!((f.code, f.message.as_str()), (ErrorCode::Network, "A small part kept failing to download. You can try again"));
        assert_eq!(seg_failure("Unsupported encryption method SAMPLE-AES (the video probably uses DRM protection)", "https://a/x.m3u8").code, ErrorCode::Drm);
        let base = Url::parse("https://a.com/x.m3u8").unwrap();
        let e = parse_media("<html>login</html>", &base).unwrap_err();
        assert_eq!(errors::failure_in(&e).unwrap().code, ErrorCode::NoMedia);
    }

    const MASTER: &str = "#EXTM3U
#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"aud\",NAME=\"en\",DEFAULT=YES,URI=\"audio/en.m3u8\"
#EXT-X-STREAM-INF:BANDWIDTH=4500000,RESOLUTION=1920x1080,AUDIO=\"aud\"
1080/index.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360
360/index.m3u8
#EXT-X-STREAM-INF:BANDWIDTH=2500000,RESOLUTION=1280x720,CODECS=\"avc1.4d401f,mp4a.40.2\"
http://cdn.example.com/720/index.m3u8
";
    #[test]
    fn master() {
        let base = Url::parse("https://a.com/x/master.m3u8").unwrap();
        let v = parse_master(MASTER, &base);
        assert_eq!(v.iter().map(|v| v.p.as_str()).collect::<Vec<_>>(), ["1080p", "720p", "360p"]);
        assert_eq!(v[0].uri, "https://a.com/x/1080/index.m3u8");
        assert_eq!(v[0].audio.as_deref(), Some("https://a.com/x/audio/en.m3u8"));
        assert_eq!(v[0].r, "1920×1080");
        assert_eq!(v[1].uri, "http://cdn.example.com/720/index.m3u8");
        assert_eq!(v[0].b, 4.5);
    }
    #[test]
    fn media() {
        let t = "#EXTM3U
#EXT-X-TARGETDURATION:10
#EXT-X-MEDIA-SEQUENCE:7
#EXT-X-KEY:METHOD=AES-128,URI=\"key.bin\",IV=0x0000000000000000000000000000000A
#EXTINF:9.009,
seg7.ts
#EXTINF:3.5,
seg8.ts
#EXT-X-KEY:METHOD=NONE
#EXTINF:1,
seg9.ts
#EXT-X-ENDLIST
";
        let m = parse_media(t, &Url::parse("https://a.com/p/index.m3u8").unwrap()).unwrap();
        assert_eq!(m.segments.len(), 3);
        assert!(m.endlist);
        assert_eq!(m.segments[0].seq, 7);
        assert_eq!(m.segments[1].uri, "https://a.com/p/seg8.ts");
        let k = m.segments[0].key.as_ref().unwrap();
        assert_eq!(k.uri.as_deref(), Some("https://a.com/p/key.bin"));
        assert_eq!(k.iv.unwrap()[15], 10);
        assert!(m.segments[2].key.is_none());
        assert!((m.duration() - 13.509).abs() < 1e-9);
    }
    #[test]
    fn aes_roundtrip() {
        use aes::cipher::BlockEncryptMut;
        type Enc = cbc::Encryptor<aes::Aes128>;
        let key = [7u8; 16];
        let iv = seq_iv(3);
        let plain = b"hello nexusvl segment data".to_vec();
        let mut buf = plain.clone();
        buf.resize(32, 0);
        let ct = Enc::new(&key.into(), &iv.into()).encrypt_padded_mut::<Pkcs7>(&mut buf, plain.len()).unwrap().to_vec();
        assert_eq!(decrypt(&ct, &key, &iv).unwrap(), plain);
    }
    /// apple-da3434 (the start of bipbop_adv_example_hevc's v2/prog_index.m3u8, captured 2026-11-24): the whole video is one main.mp4,
    /// and both the init segment and every segment are byte ranges
    #[test]
    fn byterange_init() {
        let t = "#EXTM3U
#EXT-X-TARGETDURATION:8
#EXT-X-VERSION:7
#EXT-X-MEDIA-SEQUENCE:1
#EXT-X-PLAYLIST-TYPE:VOD
#EXT-X-INDEPENDENT-SEGMENTS
#EXT-X-MAP:URI=\"main.mp4\",BYTERANGE=\"1118@0\"
#EXTINF:7.13333,\t
#EXT-X-BYTERANGE:283270@1118
main.mp4
#EXTINF:8.00000,\t
#EXT-X-BYTERANGE:315608@284388
main.mp4
#EXTINF:8.00000,\t
#EXT-X-BYTERANGE:312406
main.mp4
#EXT-X-ENDLIST
";
        let m = parse_media(t, &Url::parse("https://devstreaming-cdn.apple.com/videos/streaming/examples/bipbop_adv_example_hevc/v2/prog_index.m3u8").unwrap()).unwrap();
        let init = m.map.clone().unwrap();
        assert_eq!(init.uri, "https://devstreaming-cdn.apple.com/videos/streaming/examples/bipbop_adv_example_hevc/v2/main.mp4");
        assert_eq!(init.range, Some((1118, 0)), "the init segment is just the first 1118 bytes, not the whole file");
        assert_eq!(m.segments[0].range, Some((283270, Some(1118))));
        // No offset written: continue from the end of the previous segment in the same file (284388 + 315608)
        assert_eq!(m.segments[2].range, Some((312406, Some(599996))));
        assert!((m.duration() - 23.13333).abs() < 1e-6);
        // A MAP without BYTERANGE behaves as before
        let m = parse_media("#EXTM3U\n#EXT-X-MAP:URI=\"init.mp4\"\n#EXTINF:4,\ns1.m4s\n#EXT-X-ENDLIST\n", &Url::parse("https://a.com/x/i.m3u8").unwrap()).unwrap();
        assert_eq!(m.map, Some(Init { uri: "https://a.com/x/init.mp4".into(), range: None }));
    }

    /// googleapis-30c1e9 (Shaka's angel-one-widevine-hls, captured 2026-11-24): the first two segments are unencrypted, the rest are Widevine
    #[test]
    fn widevine_is_drm() {
        let t = "#EXTM3U
#EXT-X-VERSION:6
#EXT-X-TARGETDURATION:5
#EXT-X-PLAYLIST-TYPE:VOD
#EXT-X-MAP:URI=\"v-0576p-1400k-libx264-init.mp4\"
#EXTINF:4.000,
v-0576p-1400k-libx264-s1.mp4
#EXTINF:4.000,
v-0576p-1400k-libx264-s2.mp4
#EXT-X-DISCONTINUITY
#EXT-X-KEY:METHOD=SAMPLE-AES-CTR,URI=\"data:text/plain;base64,AAAAPnBzc2gAAAAA7e+LqXnWSs6jyCfc1R0h7QAAAB4iFnNoYWthX2NlYzJmNjRhYTc4OTBhMTFI49yVmwY=\",KEYID=0x800AACAA522958AE888062B5695DB6BF,KEYFORMATVERSIONS=\"1\",KEYFORMAT=\"urn:uuid:edef8ba9-79d6-4ace-a3c8-27dcd51d21ed\"
#EXTINF:4.000,
v-0576p-1400k-libx264-s3.mp4
#EXT-X-ENDLIST
";
        let m = parse_media(t, &Url::parse("https://storage.googleapis.com/shaka-demo-assets/angel-one-widevine-hls/playlist_v-0576p-1400k-libx264.mp4.m3u8").unwrap()).unwrap();
        assert!(drm_in(None, &m).is_some_and(|w| w.contains("SAMPLE-AES-CTR")));
        // AES-128 can be decrypted by us, so it doesn't count as DRM
        let aes = parse_media("#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k.bin\"\n#EXTINF:4,\ns1.ts\n#EXT-X-ENDLIST\n", &Url::parse("https://a.com/x.m3u8").unwrap()).unwrap();
        assert!(drm_in(None, &aes).is_none());
        // SESSION-KEY in the master list (FairPlay)
        let master = "#EXTM3U\n#EXT-X-SESSION-KEY:METHOD=SAMPLE-AES,URI=\"skd://x\",KEYFORMAT=\"com.apple.streamingkeydelivery\"\n#EXT-X-STREAM-INF:BANDWIDTH=1\nv.m3u8\n";
        assert!(drm_in(Some(master), &Media::default()).is_some());
        assert!(drm_key("SAMPLE-AES", Some("identity")) && !drm_key("AES-128", Some("identity")) && !drm_key("NONE", None));
        assert_eq!(drm_failure("https://a/x.m3u8", "x".into()).code, ErrorCode::Drm);
    }

    /// Portrait qualities are named by the short side (the extension found Bilibili listing portrait as "1920p, 854p, 640p")
    #[test]
    fn vertical_labels() {
        let t = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=4000000,RESOLUTION=1080x1920\nhi.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=1000000,RESOLUTION=480x854\nmid.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=500000,RESOLUTION=360x640\nlo.m3u8\n";
        let v = parse_master(t, &Url::parse("https://a.com/m.m3u8").unwrap());
        assert_eq!(v.iter().map(|v| v.p.as_str()).collect::<Vec<_>>(), ["1080p", "480p", "360p"]);
        assert_eq!(v[0].r, "1080×1920");
    }

    #[test]
    fn attr_parsing() {
        let a = attrs("BANDWIDTH=1,CODECS=\"a,b\",RESOLUTION=1x2");
        assert_eq!(a["CODECS"], "a,b");
        assert_eq!(a["RESOLUTION"], "1x2");
    }
}
