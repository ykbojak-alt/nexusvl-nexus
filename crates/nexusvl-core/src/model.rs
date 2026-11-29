//!. 
//!
//! `apps/desktop/src/lib/types.ts` `Job` ( docs/DESIGN.md"")
//! (id / title / src / eng / fmt / size / got / speed / state / phase / segs...), 
//! ,. 

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

pub type JobId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobState {
 /// 
    Queue,
 /// 
    Run,
 /// 
    Pause,
    Done,
    Failed,
}

impl JobState {
    pub fn is_active(self) -> bool {
        matches!(self, JobState::Queue | JobState::Run | JobState::Pause)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
 /// 
    Probe,
 /// (M3U8 )
    Pick,
 /// 
    Dl,
 /// / 
    Merge,
 /// : , 
    Post,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Engine {
    #[serde(rename = "yt-dlp")]
    YtDlp,
    #[serde(rename = "aria2")]
    Aria2,
    #[serde(rename = "M3U8")]
    Hls,
}

/// , `.segstrip i.s0..s4`. 
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum SegState {
    Wait = 0,
    Loading = 1,
    Done = 2,
    Retrying = 3,
    Failed = 4,
}

impl Serialize for SegState {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_u8(*self as u8)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Variant {
    /// 1920×1080
    pub r: String,
    /// 1080p
    pub p: String,
 /// Mbps
    pub b: f64,
 /// MB
    pub mb: f64,
 /// (bit/s, AVERAGE-BANDWIDTH, BANDWIDTH). `b` , 
    #[serde(skip)]
    pub bps: f64,
    #[serde(skip)]
    pub uri: String,
 /// (EXT-X-MEDIA TYPE=AUDIO)
    #[serde(skip)]
    pub audio: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LogLine(pub i64, pub String, pub &'static str);

///. , , Agent. 
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AddRequest {
    pub url: String,
 /// "" / "2160p" / "1080p" / "720p"...
    pub quality: Option<String>,
 /// MP4 / WebM / MKV / MP3 / AAC / FLAC / 
    pub format: Option<String>,
    pub audio_only: bool,
    pub preset: Option<String>,
    pub output_dir: Option<PathBuf>,
 /// ()
    pub page_url: Option<String>,
    pub page_title: Option<String>,
 /// (Referer / Cookie / User-Agent), M3U8 
    pub headers: BTreeMap<String, String>,
 /// : , 
    pub from_sniff: bool,
 /// : ui / extension / clipboard / agent:<client>
    pub origin: Option<String>,
 /// agent 
    pub raw_args: Option<Vec<String>>,
 /// aria2 
    pub threads: Option<u32>,
 /// ( 1 ): yt-dlp `--playlist-items`. 
    pub playlist_item: Option<u32>,
 /// (, live)
    pub record_live: bool,
 /// : ""(AI 10 , `--max-minutes`); 
    pub record_max_secs: Option<u64>,
 /// cookies(`chrome.cookies.getAll` , `login::Cookie`). 
 /// : queue.json, , AI ; `Debug` 
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cookies: Vec<crate::login::Cookie>,
 /// User-Agent( cookies , , )
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_agent: Option<String>,
}

impl AddRequest {
 /// queue.json : cookies `Cookie`()
    pub fn without_secrets(&self) -> AddRequest {
        let mut r = self.clone();
        r.cookies.clear();
        r.headers.retain(|k, _| !k.eq_ignore_ascii_case("cookie"));
        r
    }
}

/// , (). 
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Entry {
 /// id, 
    pub id: String,
    pub title: String,
 /// ()
    pub dur: Option<f64>,
    pub thumb: Option<String>,
 /// ()
    pub url: String,
 /// ( 1 )
    pub n: u32,
 /// (`--playlist-items`), `url`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<u32>,
}

/// YouTube `watch?v=...&list=...`: ,. 
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PlaylistRef {
    pub id: String,
 /// : ""
    pub url: String,
 /// (B P: P , )
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
 /// (B `?p=`)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<u32>,
}

/// : ,. queue.json: NexusVL (), 
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Rec {
 /// (): " 12:34"
    pub since: i64,
 /// ("", , )
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
 /// : yt-dlp , M3U8 `<>/work/hls-rec-...` , aria2 
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw: Option<PathBuf>,
 /// ()
    #[serde(skip_serializing_if = "Option::is_none")]
    pub out: Option<PathBuf>,
 /// ()
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secs: Option<f64>,
 /// "", 
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub stopping: bool,
 /// : NexusVL , 
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub interrupted: bool,
 /// ( `record_max_secs`), " 10 "
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<u64>,
 /// , ("")
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub full: bool,
}

fn ser_fail<S: serde::Serializer>(f: &Option<crate::errors::Failure>, s: S) -> Result<S::Ok, S::Error> {
    match f {
        Some(f) => f.to_json().serialize(s),
        None => s.serialize_none(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobAction {
    Toggle,
    Pause,
    Resume,
    Now,
    Up,
    Down,
    Cancel,
    Remove,
    Retry,
    Segretry,
    Pickgo,
 /// : (, ). 
    Stop,
}

#[derive(Debug, Clone, Serialize)]
pub struct Job {
    pub id: JobId,
    pub title: String,
 /// host + path, 
    pub src: String,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plat: Option<String>,
    pub eng: Engine,
    pub fmt: String,
    pub dur: String,
 /// : URL 
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumb: Option<String>,
    pub audio: bool,
    /// MB
    pub size: f64,
    /// MB
    pub got: f64,
    /// MB/s
    pub speed: f64,
    pub state: JobState,
    pub phase: Phase,
    pub pri: i64,
    pub boost: bool,
 /// ()
    #[serde(skip_serializing_if = "Option::is_none")]
    pub err: Option<String>,
 /// : {code, message, raw, action, next, startsAt?}, `errors::Failure::to_json`
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "ser_fail")]
    pub fail: Option<crate::errors::Failure>,
 /// / : state=pause, phase=probe, 
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub choose: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub entries: Vec<Entry>,
 /// (YouTube `watch?v=...&list=...`)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playlist: Option<PlaylistRef>,
 /// (rate_limited), ()
    #[serde(rename = "retryAt", skip_serializing_if = "Option::is_none")]
    pub retry_at: Option<i64>,
 /// (rate_limited)
    #[serde(skip)]
    pub auto_retries: u8,
 /// yt-dlp (YouTube ), 
    #[serde(skip)]
    pub probe_args: Vec<String>,
 /// need_login / need_verify: YouTube ()
    #[serde(skip)]
    pub needs_login: bool,
 /// , (`record_live`)
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub live: bool,
 /// ()
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rec: Option<Rec>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
 /// ("youtube.com -..."),. , "". 
 /// , ""( queue.json , )
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub untitled: bool,
 /// (), "". 
 /// "", , 
    #[serde(rename = "probeAt", skip_serializing_if = "Option::is_none")]
    pub probe_at: Option<i64>,
 /// (`origin` `remote:<>` ): " iPhone". crates/nexusvl-remote
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
 /// (), "3 "" 22:15"
    #[serde(rename = "doneAt", skip_serializing_if = "Option::is_none")]
    pub done_at: Option<i64>,
    pub log: Vec<LogLine>,
 // ---- M3U8 ----
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub segs: Vec<SegState>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tries: Vec<u8>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub vars: Vec<Variant>,
    #[serde(rename = "vIdx")]
    pub v_idx: usize,
    #[serde(rename = "pickUntil", skip_serializing_if = "Option::is_none")]
    pub pick_until: Option<i64>,
    pub merge: f64,
 // ---- ----
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    #[serde(rename = "assetId", skip_serializing_if = "Option::is_none")]
    pub asset_id: Option<i64>,
 /// yt-dlp (`<>/.nexusvl-tmp/<...>`): , 
    #[serde(skip)]
    pub tmp: Option<PathBuf>,
    #[serde(skip)]
    pub req: AddRequest,
    #[serde(skip)]
    pub meta: Option<crate::engine::MediaInfo>,
}

impl Job {
 /// (, ): "", 
    pub fn recording(&self) -> bool {
        self.state == JobState::Run && self.phase == Phase::Dl && self.rec.as_ref().is_some_and(|r| r.until.is_none() && !r.stopping)
    }

    pub fn log(&mut self, text: impl Into<String>) {
        self.log_lv(text, "");
    }
    pub fn warn(&mut self, text: impl Into<String>) {
        self.log_lv(text, "warn");
    }
    pub fn error(&mut self, text: impl Into<String>) {
        self.log_lv(text, "err");
    }
    fn log_lv(&mut self, text: impl Into<String>, lv: &'static str) {
        self.log.push(LogLine(crate::util::now_ms(), text.into(), lv));
        if self.log.len() > 200 {
            self.log.remove(0);
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
 /// (, , )
    Job { job: Box<Job> },
 /// 
    JobRemoved { id: JobId },
 /// 
    Finished { id: JobId, title: String, path: PathBuf, asset_id: Option<i64> },
 /// 
    Library,
 /// Agent 
    AgentCall { call: crate::agent::CallRecord },
 /// 
    Sniffed { item: crate::sniff::Sniffed },
 /// "": 1 NexusVL ( clipboard.rs)
    Clipboard { url: String },
 /// (, , , )
    Task { task: crate::tasks::TaskStatus },
 /// ()
    Settings { settings: crate::config::Settings },
 /// ( YouTube ), 
    Notice { key: String, title: String, text: String },
}
