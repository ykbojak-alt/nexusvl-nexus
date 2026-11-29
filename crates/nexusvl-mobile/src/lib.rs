//! NexusVL Rust : UniFFI nexusvl-core Swift(iOS) Kotlin(Android). 
//!
//! `MobileCore` , App , : 
//! - : `MobileCore::new(InitOptions)`: , , (iOS / iOS / Android), , Android 
//! - : `add`, `jobs`, `job`, `job_log`, `action`(`JobAction` ), `set_variant`(M3U8 ), `choose_entries`(), 
//! `pause_all`, `resume_all`
//! - : `probe(, CancelToken)`(async; UniFFI async Swift / Kotlin , `CancelToken`, `cancel()`)
//! - : `set_listener(CoreListener)`: , , , , 
//! - : `library`(, , ), `asset`, `delete_asset`, `thumbnail_path`
//! - : `settings`, `set_settings`, `set_language`; `info`(, , , )
//! - : `MobileError.Failed(detail)`, `detail` , , , 
//!
//! (yt-dlp, ffmpeg......): Android `lib*.so`, iOS (`tools::Runner`). 
//! aria2c Rust (engine/direct.rs), ffmpeg M3U8 Rust MP4(engine/remux.rs). 
//! tokio Runtime. Rust ,. 

uniffi::setup_scaffolding!();

#[cfg(target_os = "android")]
mod android;
mod engine;
mod import;
mod page;
mod remote;
mod types;

pub use engine::*;
pub use import::*;
pub use remote::*;
pub use types::*;

use nexusvl_core::detect::{self, Kind};
use nexusvl_core::errors;
use nexusvl_core::tools::{AndroidRunner, InProcessRunner, Runner};
use nexusvl_core::{i18n, tr, AddRequest, Core, Event, Options, Paths, Settings};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

/// ( settings.json ), mobile.json
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Prefs {
    default_quality: String,
    default_format: String,
}

impl Default for Prefs {
    fn default() -> Self {
 // , (docs/I18N.md 2.4)
 Prefs { default_quality: "".into(), default_format: "MP4".into() }
    }
}

/// : Swift / Kotlin , `cancel()`
#[derive(Debug, Default, uniffi::Object)]
pub struct CancelToken {
    token: CancellationToken,
}

#[uniffi::export]
impl CancelToken {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(CancelToken::default())
    }
    pub fn cancel(&self) {
        self.token.cancel();
    }
    pub fn is_cancelled(&self) -> bool {
        self.token.is_cancelled()
    }
}

/// , Swift / Kotlin. Rust , 
#[uniffi::export(with_foreign)]
pub trait CoreListener: Send + Sync {
    /// A job changed (progress, state). Progress at most every 250 milliseconds
    fn on_job(&self, job: MobileJob);
    /// A job was cancelled or removed
    fn on_removed(&self, id: u64);
    /// Finished and added to the library
    fn on_finished(&self, id: u64, title: String, path: String, asset_id: Option<i64>);
    /// The library changed (new or deleted item); query it again
    fn on_library(&self);
    /// A one-time notice (like a live stream still recording at last exit having been saved)
    fn on_notice(&self, key: String, title: String, text: String);
 /// , : `jobs()` 
    fn on_resync(&self);
}

#[derive(uniffi::Object)]
pub struct MobileCore {
 // core rt()
    core: Core,
    platform: Platform,
    listener: Mutex<Option<tokio::task::JoinHandle<()>>>,
    rt: Rt,
}

/// tokio Runtime. (remote/) `MobileCore`, Runtime : 
/// Runtime(tokio panic), `shutdown_background`
struct Rt(Option<tokio::runtime::Runtime>);

impl std::ops::Deref for Rt {
    type Target = tokio::runtime::Runtime;
    fn deref(&self) -> &tokio::runtime::Runtime {
 self.0.as_ref().expect("Runtime ")
    }
}

impl Drop for Rt {
    fn drop(&mut self) {
        if let Some(rt) = self.0.take() {
            if tokio::runtime::Handle::try_current().is_ok() {
                rt.shutdown_background();
            } else {
                drop(rt);
            }
        }
    }
}

/// (Swift / Kotlin await , )
struct AbortOnDrop<T>(tokio::task::JoinHandle<T>);

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn cancelled() -> MobileError {
    MobileError::Failed { detail: MobileFailure::coded("cancelled", tr!("Reading info was canceled"), None) }
}

fn fail(e: anyhow::Error, url: &str) -> MobileError {
    types::to_mobile(&e, url)
}

impl MobileCore {
    fn prefs_path(&self) -> PathBuf {
        self.core.paths.data.join("mobile.json")
    }
    fn prefs(&self) -> Prefs {
        std::fs::read(self.prefs_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

 /// : YouTube yt-dlp ; , 
    fn store_rule(&self, url: &str) -> Result<(), MobileError> {
        if self.platform != Platform::IosStore || detect::detect(url).is_none_or(|d| d.kind != Kind::Page) {
            return Ok(());
        }
        if let Some(name) = detect::known_site(url) {
            let site = i18n::dynamic(name);
            return Err(fail(errors::coded("unsupported_here", tr!("Download {site} videos on your computer", site = site)), url));
        }
        Err(fail(errors::coded("probe_first", tr!("Read this page's info first to find the video link, then download it")), url))
    }
}

/// ( Runtime )
async fn probe_inner(core: Core, platform: Platform, url: String) -> Result<MobileProbe, MobileError> {
    let url = detect::canonical(&url);
    let d = detect::detect(&url).ok_or_else(|| fail(anyhow::anyhow!(tr!("The link looks incomplete. Check that you copied the https:// at the start")), &url))?;
    let tools = core.toolbox();
    let http = core.http();
    let headers = Default::default();
    if platform != Platform::IosStore || d.kind != Kind::Page {
        let p = nexusvl_core::probe::probe(&tools, &http, &url, &headers).await.map_err(|e| fail(e, &url))?;
        return Ok(p.into());
    }
 // : yt-dlp "", 
    if let Some(name) = detect::known_site(&url) {
        let site = i18n::dynamic(name);
        return Err(fail(errors::coded("unsupported_here", tr!("Download {site} videos on your computer", site = site)), &url));
    }
    let found = page::scan(&http, &url).await.map_err(|e| fail(e, &url))?;
    let Some(first) = found.media.first().cloned() else {
        return Err(fail(errors::coded("unsupported_here", tr!("This page doesn't contain a direct video link. Download it on your computer")), &url));
    };
    let mut h = std::collections::BTreeMap::new();
    h.insert("Referer".to_string(), url.clone());
    let p = nexusvl_core::probe::probe(&tools, &http, &first, &h).await.map_err(|e| fail(e, &first))?;
    let mut p: MobileProbe = p.into();
    if found.title.is_some() {
        p.title = found.title;
    }
    p.kind = "page".into();
    p.resolved_url = Some(first);
    p.media_urls = found.media;
    Ok(p)
}

#[uniffi::export]
impl MobileCore {
 /// (). (App , )
    #[uniffi::constructor]
    pub fn new(o: InitOptions) -> Result<Arc<Self>, MobileError> {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).thread_name("nexusvl").enable_all().build().map_err(anyhow::Error::from)?;
        let data = PathBuf::from(&o.data_dir);
        let dl = PathBuf::from(&o.downloads_dir);
 // , , ( / "" App , PLAN 5.4"")
        let paths = Paths { work: data.join("work"), thumbs: data.join("thumbs"), shares: data.join("shares"), data, movies: dl.clone(), music: dl.clone(), pictures: dl.clone(), documents: dl };
        paths.ensure()?;
 // (, ); iOS App , 
        let sp = paths.settings();
        let mut s = Settings::load(&sp);
        let fresh = !sp.exists();
        let mut changed = fresh || s.language != o.language;
        s.language = o.language.clone();
        if o.platform.ios() && s.auto_update {
            s.auto_update = false;
            changed = true;
        }
        if fresh {
 // (scutil macOS ), ; Android M3 , 
            s.proxy_mode = "none".into();
            s.auto_update = false;
        }
        if changed {
            s.save(&sp)?;
        }
        let runner: Arc<dyn Runner> = match o.platform {
            Platform::Android => Arc::new(AndroidRunner::new(o.native_lib_dir.clone().unwrap_or_default())),
            Platform::IosStore | Platform::IosFull => Arc::new(InProcessRunner),
        };
        let core = rt.block_on(Core::open_with(Options { paths, sidecar_dir: None, restore: true }, runner))?;
        Ok(Arc::new(MobileCore { core, platform: o.platform, listener: Mutex::new(None), rt: Rt(Some(rt)) }))
    }

    // ------------------------------------------------------------------ Jobs

 ///. yt-dlp (`unsupported_here`), `probe` `resolved_url` (`probe_first`)
    pub fn add(&self, o: AddOptions) -> Result<MobileJob, MobileError> {
        let _g = self.rt.enter();
        let url = detect::canonical(o.url.trim());
        self.store_rule(&url)?;
        let prefs = self.prefs();
        let page_link = detect::detect(&url).is_some_and(|d| d.kind == Kind::Page);
        let mut headers = std::collections::BTreeMap::new();
        if let Some(p) = o.page_url.as_ref().filter(|p| !p.is_empty()) {
            headers.insert("Referer".to_string(), p.clone());
        }
        let req = AddRequest {
            url: url.clone(),
            quality: o.quality.or_else(|| page_link.then(|| prefs.default_quality.clone())),
            format: o.format.or_else(|| (page_link && !o.audio_only).then(|| prefs.default_format.clone())),
            audio_only: o.audio_only,
            page_url: o.page_url,
            page_title: o.page_title,
            headers,
 // App : , 
            origin: Some("ui".into()),
            ..Default::default()
        };
        let j = self.core.add(req).map_err(|e| fail(e, &url))?;
        Ok(MobileJob::from(&j))
    }

 /// ( id )
    pub fn jobs(&self) -> Vec<MobileJob> {
        let mut v: Vec<MobileJob> = self.core.jobs().iter().map(MobileJob::from).collect();
        v.sort_by_key(|j| j.id);
        v
    }

    pub fn job(&self, id: u64) -> Option<MobileJob> {
        self.core.job(id).as_ref().map(MobileJob::from)
    }

    /// The job record (the “download log” in job details)
    pub fn job_log(&self, id: u64) -> Vec<MobileLogLine> {
        self.core.job(id).map(|j| j.log.iter().map(|l| MobileLogLine { at: l.0, text: l.1.clone(), level: l.2.to_string() }).collect()).unwrap_or_default()
    }

    pub fn action(&self, id: u64, action: MobileAction) -> Result<(), MobileError> {
        let _g = self.rt.enter();
        self.core.act(id, action.core()).map_err(|e| fail(e, ""))
    }

 /// M3U8 (`MobileJob.variants` ). , `action(PickGo)`
    pub fn set_variant(&self, id: u64, index: u32) -> Result<(), MobileError> {
        let _g = self.rt.enter();
        self.core.set_variant(id, index as usize).map_err(|e| fail(e, ""))
    }

 /// (`MobileEntry.id`): , 
    pub fn choose_entries(&self, id: u64, ids: Vec<String>) -> Result<Vec<MobileJob>, MobileError> {
        let _g = self.rt.enter();
        Ok(self.core.choose(id, &ids).map_err(|e| fail(e, ""))?.iter().map(MobileJob::from).collect())
    }

    pub fn pause_all(&self) {
        let _g = self.rt.enter();
        self.core.pause_all();
    }

    pub fn resume_all(&self) {
        let _g = self.rt.enter();
        self.core.resume_all();
    }

 /// (, , , ). `cancel` `cancelled`,. 
 /// ( `resolved_url`)
    pub async fn probe(&self, url: String, cancel: Option<Arc<CancelToken>>) -> Result<MobileProbe, MobileError> {
        let token = cancel.map(|c| c.token.clone()).unwrap_or_default();
        let (core, platform) = (self.core.clone(), self.platform);
        let mut task = AbortOnDrop(self.rt.spawn(async move {
            tokio::select! {
                biased;
                _ = token.cancelled() => Err(cancelled()),
                r = probe_inner(core, platform, url) => r,
            }
        }));
        match (&mut task.0).await {
            Ok(r) => r,
            Err(e) => Err(fail(anyhow::anyhow!("probe task: {e}"), "")),
        }
    }

    // ------------------------------------------------------------------ Events

    /// Set the callback (setting it again replaces the previous one)
    pub fn set_listener(&self, listener: Arc<dyn CoreListener>) {
        let mut rx = self.core.subscribe();
        let task = self.rt.spawn(async move {
            use tokio::sync::broadcast::error::RecvError;
            loop {
                match rx.recv().await {
                    Ok(Event::Job { job }) => listener.on_job(MobileJob::from(job.as_ref())),
                    Ok(Event::JobRemoved { id }) => listener.on_removed(id),
                    Ok(Event::Finished { id, title, path, asset_id }) => listener.on_finished(id, title, path.display().to_string(), asset_id),
                    Ok(Event::Library) => listener.on_library(),
                    Ok(Event::Notice { key, title, text }) => listener.on_notice(key, title, text),
                    Ok(_) => {}
                    Err(RecvError::Lagged(_)) => listener.on_resync(),
                    Err(RecvError::Closed) => break,
                }
            }
        });
        if let Some(old) = self.listener.lock().unwrap().replace(task) {
            old.abort();
        }
    }

    // ------------------------------------------------------------------ Library

    /// Query the library (newest to oldest by download time)
    pub fn library(&self, q: LibraryQuery) -> Result<LibraryPage, MobileError> {
        let query = nexusvl_core::library::Query {
            kind: q.kind.filter(|k| !k.is_empty() && k != "all"),
            q: q.search.filter(|s| !s.trim().is_empty()),
            limit: (q.limit > 0).then_some(q.limit),
            offset: (q.offset > 0).then_some(q.offset),
            ..Default::default()
        };
        let (items, total) = self.core.lib.query(&query)?;
        Ok(LibraryPage { items: items.iter().map(MobileAsset::from).collect(), total })
    }

    pub fn asset(&self, id: i64) -> Result<Option<MobileAsset>, MobileError> {
        Ok(self.core.lib.get(id)?.as_ref().map(MobileAsset::from))
    }

 ///. `delete_file`: ()
    pub fn delete_asset(&self, id: i64, delete_file: bool) -> Result<(), MobileError> {
        let a = self.core.lib.get(id)?;
        self.core.lib.remove(id)?;
        if let Some(a) = a {
            if let Some(t) = &a.thumb {
                let _ = std::fs::remove_file(t);
            }
            if delete_file {
                if let Err(e) = std::fs::remove_file(&a.path) {
                    if e.kind() != std::io::ErrorKind::NotFound {
                        return Err(fail(e.into(), ""));
                    }
                }
            }
        }
        self.core.emit_library();
        Ok(())
    }

    /// The thumbnail file (if still there)
    pub fn thumbnail_path(&self, id: i64) -> Option<String> {
        let a = self.core.lib.get(id).ok().flatten()?;
        a.thumb.filter(|t| t.is_file()).map(|t| t.display().to_string())
    }

    // ------------------------------------------------------------------ Settings

    pub fn settings(&self) -> MobileSettings {
        let s = self.core.settings();
        let p = self.prefs();
        MobileSettings {
            concurrency: s.concurrency,
            pick_seconds: s.pick_seconds,
            proxy_mode: s.proxy_mode,
            proxy_url: s.proxy_url,
            auto_update: s.auto_update && !self.platform.ios(),
            default_quality: p.default_quality,
            default_format: p.default_format,
            language: s.language,
        }
    }

 /// (, `settings()` ). , iOS `auto_update` false
    pub fn set_settings(&self, s: MobileSettings) -> Result<MobileSettings, MobileError> {
        let _g = self.rt.enter();
        let mode = if matches!(s.proxy_mode.as_str(), "system" | "none" | "manual") { s.proxy_mode.clone() } else { "none".into() };
        let patch = serde_json::json!({
            "concurrency": s.concurrency.clamp(1, 10),
            "pickSeconds": s.pick_seconds.clamp(1, 60),
            "proxyMode": mode,
            "proxyUrl": s.proxy_url.trim(),
            "autoUpdate": s.auto_update && !self.platform.ios(),
            "language": s.language,
        });
        self.core.patch_settings(&patch)?;
        let p = Prefs { default_quality: s.default_quality, default_format: s.default_format };
        std::fs::write(self.prefs_path(), serde_json::to_vec_pretty(&p).map_err(anyhow::Error::from)?).map_err(|e| fail(e.into(), ""))?;
        Ok(self.settings())
    }

    /// Change the interface language (empty = follow the system), returning the language code actually used. Wording generated afterwards and job records use the new language; already generated ones don't change
    pub fn set_language(&self, language: String) -> Result<String, MobileError> {
        let _g = self.rt.enter();
        self.core.patch_settings(&serde_json::json!({ "language": language }))?;
        Ok(i18n::current().code().to_string())
    }

    pub fn info(&self) -> MobileInfo {
        MobileInfo {
            version: env!("CARGO_PKG_VERSION").to_string(),
            platform: self.platform.code().to_string(),
            language: i18n::current().code().to_string(),
            tls: nexusvl_core::net::tls_kind().to_string(),
            runner: self.core.toolbox().runner.kind().to_string(),
        }
    }
}

impl MobileCore {
    /// The data directory (for tests and smoke programs)
    pub fn data_dir(&self) -> &Path {
        &self.core.paths.data
    }
}

impl Drop for MobileCore {
    fn drop(&mut self) {
        if let Some(t) = self.listener.lock().unwrap().take() {
            t.abort();
        }
    }
}

#[cfg(test)]
mod tests;
