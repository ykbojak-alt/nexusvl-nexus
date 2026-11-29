//! Swift / Kotlin (UniFFI Record / Enum / Error). 
//!
//! ( MB , ),. 
//! (, , ), App. 

use nexusvl_core::errors::{self, Failure};
use nexusvl_core::{i18n, Job, JobState};

/// App , (work/mobile/PLAN.md 2 )
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Platform {
 /// iOS : , M3U8, ; YouTube ""
    IosStore,
 /// iOS (): yt-dlp. M6 Python, yt-dlp `tool`
    IosFull,
 /// Android : yt-dlp, ffmpeg `lib*.so`(M3 ), 
    Android,
}

impl Platform {
    pub fn code(self) -> &'static str {
        match self {
            Platform::IosStore => "ios-store",
            Platform::IosFull => "ios-full",
            Platform::Android => "android",
        }
    }
    pub fn ios(self) -> bool {
        matches!(self, Platform::IosStore | Platform::IosFull)
    }
}

/// `MobileCore::new` 
#[derive(Debug, Clone, uniffi::Record)]
pub struct InitOptions {
 /// (, , queue.json, , ), App 
    pub data_dir: String,
 /// (, , ; / "" App )
    pub downloads_dir: String,
    pub platform: Platform,
 /// : = ; zh-CN / en / zh-TW / ja / ko / es / fr / de(docs/I18N.md)
    pub language: String,
 /// Android: `ApplicationInfo.nativeLibraryDir`(yt-dlp, ffmpeg `lib*.so` ). iOS nil
    pub native_lib_dir: Option<String>,
}

/// : , , AI (docs/DESIGN.md 4.2)
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct MobileFailure {
 /// 15 (need_login, network, tool......), : 
 /// `unsupported_here`(: ), `probe_first`(: , ), `cancelled`()
    pub code: String,
    /// One sentence for people (already in the current language)
    pub message: String,
 /// : login / verify / retry / use_extension / wait_live / record_live / auto_retry / change_dir / repair / copy_error / none, 
 /// `use_computer`(), `probe`()
    pub action: String,
    /// The last few lines of the original text (viewable, copyable)
    pub raw: String,
 /// (), " X"; 
    pub site: Option<String>,
 /// : image_post(), radio()
    pub reason: Option<String>,
    /// The short wording with the trailing hint removed (only wordings that have a hint do)
    pub brief: Option<String>,
    /// The start time when a live stream hasn't started yet
    pub starts_at: Option<i64>,
}

impl MobileFailure {
    pub fn from_failure(f: &Failure) -> MobileFailure {
        MobileFailure {
            code: f.code.as_str().to_string(),
            message: f.message.clone(),
            action: f.code.action().to_string(),
            raw: f.raw.clone(),
            site: f.site.as_deref().map(i18n::dynamic),
            reason: f.reason.clone(),
            brief: f.brief.clone(),
            starts_at: f.starts_at,
        }
    }

 /// (`errors::coded` )
    pub fn coded(code: &str, message: String, site: Option<String>) -> MobileFailure {
        let action = match code {
            "unsupported_here" => "use_computer",
            "probe_first" => "probe",
            _ => "none",
        };
        MobileFailure { code: code.into(), message, action: action.into(), raw: String::new(), site, reason: None, brief: None, starts_at: None }
    }
}

/// Swift / Kotlin (Swift `MobileError.Failed(detail:)`, Kotlin `MobileException.Failed`)
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum MobileError {
    #[error("{}", .detail.message)]
    Failed { detail: MobileFailure },
}

impl MobileError {
    pub fn detail(&self) -> &MobileFailure {
        match self {
            MobileError::Failed { detail } => detail,
        }
    }
}

/// →. (`errors::coded`), (`errors::from_anyhow`)
pub fn to_mobile(e: &anyhow::Error, url: &str) -> MobileError {
    let detail = match errors::code_in(e) {
        Some(code) => MobileFailure::coded(code, e.to_string(), site_of(url)),
        None => MobileFailure::from_failure(&errors::from_anyhow(e, url)),
    };
    MobileError::Failed { detail }
}

impl From<anyhow::Error> for MobileError {
    fn from(e: anyhow::Error) -> Self {
        to_mobile(&e, "")
    }
}

/// Which site the link is from (the translated name); absent when unrecognizable
pub fn site_of(url: &str) -> Option<String> {
    nexusvl_core::detect::known_site(url).or_else(|| errors::site_name(url)).map(i18n::dynamic)
}

/// Job state
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MobileJobState {
    /// Waiting for a free slot
    Queued,
    Running,
    Paused,
    Done,
    Failed,
}

/// , `JobAction` 
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MobileAction {
    /// Resume if paused, otherwise pause
    Toggle,
    Pause,
    Resume,
    /// Start right away (skip the queue)
    Now,
    /// Move up or down in the queue
    Up,
    Down,
    /// Cancel and delete the half-downloaded file
    Cancel,
    /// Remove from the list (already finished or failed)
    Remove,
    /// Retry a failed job
    Retry,
 /// M3U8: 
    SegmentRetry,
 /// M3U8: ()
    PickGo,
    /// Recording a live stream: stop and save
    Stop,
}

impl MobileAction {
    pub fn core(self) -> nexusvl_core::JobAction {
        use nexusvl_core::JobAction as A;
        match self {
            MobileAction::Toggle => A::Toggle,
            MobileAction::Pause => A::Pause,
            MobileAction::Resume => A::Resume,
            MobileAction::Now => A::Now,
            MobileAction::Up => A::Up,
            MobileAction::Down => A::Down,
            MobileAction::Cancel => A::Cancel,
            MobileAction::Remove => A::Remove,
            MobileAction::Retry => A::Retry,
            MobileAction::SegmentRetry => A::Segretry,
            MobileAction::PickGo => A::Pickgo,
            MobileAction::Stop => A::Stop,
        }
    }
}

/// `add` 
#[derive(Debug, Clone, Default, uniffi::Record)]
pub struct AddOptions {
    pub url: String,
 /// ""/ 2160p / 1080p / 720p......(, ); ()
    pub quality: Option<String>,
 /// MP4 / WEBM / MP3......, ""; ()
    pub format: Option<String>,
    pub audio_only: bool,
 /// (`probe` `resolved_url` ): , Referer
    pub page_url: Option<String>,
    /// The web page title, used as the title of the job and the item
    pub page_title: Option<String>,
}

/// One entry in a playlist (listed when the job stops at “waiting for you to choose”)
#[derive(Debug, Clone, uniffi::Record)]
pub struct MobileEntry {
    /// Passed back when choosing an entry
    pub id: String,
    pub title: String,
    /// Seconds
    pub duration: Option<f64>,
    pub thumb: Option<String>,
    pub url: String,
    /// Which one (starting from 1)
    pub index: u32,
}

impl From<&nexusvl_core::Entry> for MobileEntry {
    fn from(e: &nexusvl_core::Entry) -> Self {
        MobileEntry { id: e.id.clone(), title: e.title.clone(), duration: e.dur, thumb: e.thumb.clone(), url: e.url.clone(), index: e.n }
    }
}

/// YouTube `watch?v=...&list=...`, B P: 
#[derive(Debug, Clone, uniffi::Record)]
pub struct MobilePlaylist {
    /// The whole list's address (used to create a new job when “download the whole list instead” is chosen)
    pub url: String,
    pub count: Option<u32>,
    pub index: Option<u32>,
}

impl From<&nexusvl_core::PlaylistRef> for MobilePlaylist {
    fn from(p: &nexusvl_core::PlaylistRef) -> Self {
        MobilePlaylist { url: p.url.clone(), count: p.count, index: p.index }
    }
}

/// M3U8 
#[derive(Debug, Clone, uniffi::Record)]
pub struct MobileVariant {
    /// 1920×1080
    pub resolution: String,
    /// 1080p
    pub label: String,
    pub mbps: f64,
    /// The estimated size (bytes)
    pub bytes: u64,
}

/// One job record
#[derive(Debug, Clone, uniffi::Record)]
pub struct MobileLogLine {
    pub at: i64,
    pub text: String,
 /// / warn / err
    pub level: String,
}

///. 250 , ( `job_log`)
#[derive(Debug, Clone, uniffi::Record)]
pub struct MobileJob {
    pub id: u64,
    pub title: String,
    /// The title is still the pre-read placeholder (the real title isn't fetched yet); the interface shows “Reading”
    pub untitled: bool,
    /// Host + path, for display
    pub src: String,
    pub url: String,
 /// youtube / bilibili / x / tiktok......()
    pub plat: Option<String>,
    /// yt-dlp / aria2 / M3U8
    pub engine: String,
 /// "MP4 - 1080p"
    pub format: String,
    /// Duration “12:34”
    pub duration: String,
    pub thumb: Option<String>,
    pub audio_only: bool,
    pub state: MobileJobState,
 /// probe()/ pick()/ dl()/ merge()/ post()/ done
    pub phase: String,
    /// Total size; 0 while unknown
    pub total_bytes: u64,
    pub got_bytes: u64,
    /// Bytes / second
    pub speed: u64,
 /// 0–100(phase merge )
    pub merge_percent: f64,
 /// : (`choose_entries`)
    pub choose: bool,
    pub entries: Vec<MobileEntry>,
    pub playlist: Option<MobilePlaylist>,
 /// M3U8 (phase pick , `set_variant`)
    pub variants: Vec<MobileVariant>,
    pub variant_index: u32,
    /// When to fall back to the highest quality automatically if not chosen
    pub pick_until: Option<i64>,
 /// M3U8 : 0 , 1 , 2 , 3 , 4 
    pub segments: Vec<u8>,
    /// Live stream
    pub live: bool,
    /// Recording (only then “Stop and save” is effective; can't be paused)
    pub recording: bool,
    pub record_since: Option<i64>,
    pub record_max_secs: Option<u64>,
    /// When this info read started
    pub probe_at: Option<i64>,
    pub done_at: Option<i64>,
    /// When to retry automatically after rate limiting
    pub retry_at: Option<i64>,
    /// Where the file is (while downloading, the half-written file)
    pub path: Option<String>,
    pub asset_id: Option<i64>,
    pub failure: Option<MobileFailure>,
}

/// MB(10^6 )
pub fn bytes(mb: f64) -> u64 {
    (mb * 1_000_000.0).round().max(0.0) as u64
}

/// serde (Phase, Engine )
pub fn code_str<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_value(v).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}

impl From<&Job> for MobileJob {
    fn from(j: &Job) -> Self {
        MobileJob {
            id: j.id,
            title: j.title.clone(),
            untitled: j.untitled,
            src: j.src.clone(),
            url: j.url.clone(),
            plat: j.plat.clone(),
            engine: code_str(&j.eng),
            format: j.fmt.clone(),
            duration: j.dur.clone(),
            thumb: j.thumb.clone(),
            audio_only: j.audio,
            state: match j.state {
                JobState::Queue => MobileJobState::Queued,
                JobState::Run => MobileJobState::Running,
                JobState::Pause => MobileJobState::Paused,
                JobState::Done => MobileJobState::Done,
                JobState::Failed => MobileJobState::Failed,
            },
            phase: code_str(&j.phase),
            total_bytes: bytes(j.size),
            got_bytes: bytes(j.got),
            speed: bytes(j.speed),
            merge_percent: j.merge,
            choose: j.choose,
            entries: j.entries.iter().map(MobileEntry::from).collect(),
            playlist: j.playlist.as_ref().map(MobilePlaylist::from),
            variants: j.vars.iter().map(|v| MobileVariant { resolution: v.r.clone(), label: v.p.clone(), mbps: v.b, bytes: bytes(v.mb) }).collect(),
            variant_index: j.v_idx as u32,
            pick_until: j.pick_until,
            segments: j.segs.iter().map(|s| *s as u8).collect(),
            live: j.live,
            recording: j.recording(),
            record_since: j.rec.as_ref().map(|r| r.since),
            record_max_secs: j.rec.as_ref().and_then(|r| r.max),
            probe_at: j.probe_at,
            done_at: j.done_at,
            retry_at: j.retry_at,
            path: j.path.as_ref().map(|p| p.display().to_string()),
            asset_id: j.asset_id,
            failure: j.fail.as_ref().map(MobileFailure::from_failure).or_else(|| j.err.as_ref().map(|e| MobileFailure::from_failure(&Failure::new(errors::ErrorCode::Unknown, e.clone(), e.clone())))),
        }
    }
}

/// One quality from reading info (a quick look before downloading)
#[derive(Debug, Clone, uniffi::Record)]
pub struct MobileQuality {
    /// 1080p
    pub label: String,
    pub height: Option<u32>,
    /// The estimated byte count
    pub bytes: Option<u64>,
}

/// The result of reading info
#[derive(Debug, Clone, uniffi::Record)]
pub struct MobileProbe {
    /// page / hls / file
    pub kind: String,
    pub title: Option<String>,
    /// Seconds
    pub duration: Option<f64>,
    pub thumbnail: Option<String>,
    pub site: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// Highest to lowest
    pub qualities: Vec<MobileQuality>,
    /// Roughly how big “audio only” is
    pub audio_bytes: Option<u64>,
    /// The direct-link file's size
    pub size: Option<u64>,
    /// Playlist: the user must choose an entry
    pub choose: bool,
    pub entries: Vec<MobileEntry>,
    pub playlist: Option<MobilePlaylist>,
    pub is_live: bool,
 /// : (). `add` , `page_url` 
    pub resolved_url: Option<String>,
    /// All media addresses found in the page (in the order they appear)
    pub media_urls: Vec<String>,
}

impl From<nexusvl_core::probe::ProbeInfo> for MobileProbe {
    fn from(p: nexusvl_core::probe::ProbeInfo) -> Self {
        MobileProbe {
            kind: p.kind,
            title: p.title,
            duration: p.duration,
            thumbnail: p.thumbnail,
            site: p.site,
            width: p.width,
            height: p.height,
            qualities: p.qualities.iter().map(|q| MobileQuality { label: q.label.clone(), height: q.height, bytes: q.bytes }).collect(),
            audio_bytes: p.audio,
            size: p.size,
            choose: p.choose,
            entries: p.entries.iter().map(MobileEntry::from).collect(),
            playlist: p.playlist.as_ref().map(MobilePlaylist::from),
            is_live: p.is_live,
            resolved_url: None,
            media_urls: vec![],
        }
    }
}

/// One item in the library
#[derive(Debug, Clone, uniffi::Record)]
pub struct MobileAsset {
    pub id: i64,
    /// video / audio / image
    pub kind: String,
    pub title: String,
    pub description: String,
    /// The download link
    pub url: String,
    /// The source web page
    pub page_url: String,
    /// The source (the translated site name)
    pub site: String,
    pub uploader: String,
    pub path: String,
    /// MP4 / MP3……
    pub format: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// Seconds
    pub duration: Option<f64>,
    pub bytes: u64,
 /// ( ffmpeg )
    pub thumb: Option<String>,
    pub tags: Vec<String>,
    pub created_at: i64,
    /// Which item this was converted or clipped from
    pub parent_id: Option<i64>,
    /// A live recording
    pub live: bool,
    /// Whether the file is still there
    pub exists: bool,
}

impl From<&nexusvl_core::library::Asset> for MobileAsset {
    fn from(a: &nexusvl_core::library::Asset) -> Self {
        MobileAsset {
            id: a.id,
            kind: a.kind.clone(),
            title: a.title.clone(),
            description: a.desc.clone(),
            url: a.url.clone(),
            page_url: a.page.clone(),
            site: i18n::dynamic(&a.src),
            uploader: a.uploader.clone(),
            path: a.path.display().to_string(),
            format: a.fmt.clone(),
            width: a.width,
            height: a.height,
            duration: a.duration,
            bytes: a.bytes,
            thumb: a.thumb.as_ref().map(|p| p.display().to_string()),
            tags: a.tags.clone(),
            created_at: a.created_at,
            parent_id: a.parent_id,
            live: a.live,
            exists: a.exists,
        }
    }
}

/// Library query
#[derive(Debug, Clone, Default, uniffi::Record)]
pub struct LibraryQuery {
 /// video / audio / image; nil = 
    pub kind: Option<String>,
    /// Search title, description, tags, source
    pub search: Option<String>,
    /// Items per page (0 = default 200, at most 1000)
    pub limit: u32,
    pub offset: u32,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct LibraryPage {
    /// Newest to oldest by download time
    pub items: Vec<MobileAsset>,
    /// How many match in total (for paging)
    pub total: u64,
}

/// The settings that matter on a phone
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct MobileSettings {
    /// How many to download at once (1–10)
    pub concurrency: u32,
 /// M3U8 
    pub pick_seconds: u32,
 /// system(: , )/ none / manual
    pub proxy_mode: String,
 /// : 127.0.0.1:7890, http://..., socks5://...
    pub proxy_url: String,
 ///. iOS false(App Store App ); Android (M3 )
    pub auto_update: bool,
 /// : ""/ 2160p / 1080p / 720p......(, )
    pub default_quality: String,
 /// : MP4 / WEBM /""
    pub default_format: String,
    /// Interface language: empty = follow the system
    pub language: String,
}

/// For troubleshooting: version, platform, language in use, certificate checking, external programs
#[derive(Debug, Clone, uniffi::Record)]
pub struct MobileInfo {
    pub version: String,
    pub platform: String,
    /// The language code actually in use (the computed one when following the system)
    pub language: String,
 /// platform()/ webpki()
    pub tls: String,
    /// desktop / android / in-process
    pub runner: String,
}
