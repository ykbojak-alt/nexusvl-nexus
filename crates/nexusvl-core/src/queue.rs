//! `Core`. 
//!
//! : 
//! - = ; `pri` 
//! - (, "", ) `boost`, , +1
//! - 
//! - = ; = , yt-dlp / aria2 `-c` , M3U8 

use crate::config::{Paths, Settings};
use crate::detect::{self, Kind};
use crate::engine::{aria2, hls, ytdlp, Ctx};
use crate::library::{Library, NewAsset};
use crate::login;
use crate::model::*;
use crate::presets::{Preset, Step};
use crate::sniff::Sniffed;
use crate::tools::Toolbox;
use crate::tr;
use crate::util::{clock, mb, now_ms};
use anyhow::{anyhow, Result};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use tokio::sync::{broadcast, Notify};
use tokio_util::sync::CancellationToken;

pub(crate) struct Running {
    cancel: CancellationToken,
    pick: Arc<Notify>,
 /// "": (, , )
    finish: CancellationToken,
}

pub struct Inner {
    pub paths: Paths,
    pub(crate) settings: RwLock<Settings>,
    pub(crate) tools: RwLock<Toolbox>,
    sidecar_dir: Option<PathBuf>,
 /// , ( / Android / iOS, `tools::Runner`). Toolbox 
    runner: Arc<dyn crate::tools::Runner>,
 /// HTTP ; ( `Core::http`)
    http: RwLock<(crate::net::Effective, reqwest::Client)>,
    pub lib: Library,
    jobs: Mutex<BTreeMap<JobId, Job>>,
    running: Mutex<HashMap<JobId, Running>>,
    next_id: AtomicU64,
    pub(crate) tx: broadcast::Sender<Event>,
    wake: Notify,
    pub(crate) presets: RwLock<Vec<Preset>>,
    pub(crate) sniffed: Mutex<Vec<Sniffed>>,
    pub(crate) tasks: crate::tasks::Tasks,
 /// Core queue.json(, ). , MCP 
 /// Core , 
    owns_queue: bool,
 /// queue.json : ( restore_queue)
    restoring: AtomicBool,
 /// "" NexusVL , (`hold_for_update`). 
 /// queue.json `held`: ( `add`), , 
    held: Mutex<std::collections::HashSet<JobId>>,
 /// `held` queue.json ("", release_held )
    restored: Mutex<std::collections::HashSet<JobId>>,
 /// (agent )
    done: Mutex<HashMap<JobId, Vec<tokio::sync::oneshot::Sender<Job>>>>,
 /// (; , MCP )
    login_store: RwLock<Option<Arc<dyn login::Store>>>,
 /// NexusVL / (logins.json, )
    logins: Mutex<login::Logins>,
 /// AI : , (categorize.rs)
    pub(crate) categorize: crate::categorize::State,
}

#[derive(Clone)]
pub struct Core(pub Arc<Inner>);

impl std::ops::Deref for Core {
    type Target = Inner;
    fn deref(&self) -> &Inner {
        &self.0
    }
}

#[derive(Clone)]
pub struct JobHandle {
    pub id: JobId,
    core: Core,
}

impl JobHandle {
    pub fn update<R>(&self, f: impl FnOnce(&mut Job) -> R) -> Option<R> {
        let (r, snap) = {
            let mut jobs = self.core.jobs.lock().unwrap();
            let j = jobs.get_mut(&self.id)?;
            let r = f(j);
            (r, j.clone())
        };
        let _ = self.core.tx.send(Event::Job { job: Box::new(snap) });
        Some(r)
    }
    pub fn snapshot(&self) -> Job {
        self.core.jobs.lock().unwrap().get(&self.id).cloned().expect("job exists")
    }
 /// queue.json(: NexusVL , )
    pub fn persist(&self) {
        self.core.persist_queue();
    }
}

pub struct Options {
    pub paths: Paths,
 /// yt-dlp / ffmpeg / aria2 
    pub sidecar_dir: Option<PathBuf>,
 ///. true, 
    pub restore: bool,
}

impl Core {
 /// , : (`tools::DesktopRunner`)
    pub async fn open(o: Options) -> Result<Core> {
        Self::open_with(o, Arc::new(crate::tools::DesktopRunner)).await
    }

 /// , (: Android , iOS , `tools::Runner`)
    pub async fn open_with(o: Options, runner: Arc<dyn crate::tools::Runner>) -> Result<Core> {
        o.paths.ensure()?;
        let settings = Settings::load(&o.paths.settings());
 // : , (i18n.rs)
        crate::i18n::apply(&settings.language);
        let tools = Toolbox::from_settings(&settings, o.sidecar_dir.clone(), Some(o.paths.data.clone())).with_runner(runner.clone());
        let lib = Library::open(&o.paths.db())?;
        let presets = crate::presets::load(&o.paths.presets());
        let (tx, _) = broadcast::channel(1024);
        let eff = crate::net::effective(&settings);
        let http = crate::net::build_with(&eff);
        let logins = login::Logins::load(&o.paths.logins());
        if o.restore {
 // cookies (). 10 : 
 // , 
            login::sweep(&o.paths, std::time::Duration::from_secs(600));
        }
 // ( Ctrl-C, ): 7 , 
 // queue.json. , , MCP , , 
        {
            let p = o.paths.clone();
            tokio::task::spawn_blocking(move || crate::recordings::sweep(&p, crate::recordings::KEEP));
        }
        let core = Core(Arc::new(Inner {
            paths: o.paths,
            settings: RwLock::new(settings),
            tools: RwLock::new(tools),
            sidecar_dir: o.sidecar_dir,
            runner,
            http: RwLock::new((eff, http)),
            lib,
            jobs: Mutex::new(BTreeMap::new()),
            running: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            tx,
            wake: Notify::new(),
            presets: RwLock::new(presets),
            sniffed: Mutex::new(vec![]),
            tasks: crate::tasks::Tasks::default(),
            owns_queue: o.restore,
            restoring: AtomicBool::new(false),
            held: Mutex::new(std::collections::HashSet::new()),
            restored: Mutex::new(std::collections::HashSet::new()),
            done: Mutex::new(HashMap::new()),
            login_store: RwLock::new(None),
            logins: Mutex::new(logins),
            categorize: Default::default(),
        }));
        if o.restore {
            core.restore_queue();
 // yt-dlp: (macOS ) Android (zipapp, updater::Flavor). iOS App , 
            if matches!(core.runner.kind(), "desktop" | "android") {
                crate::updater::spawn_daily(core.clone());
            }
        }
        let c = core.clone();
        tokio::spawn(async move { c.scheduler().await });
        Ok(core)
    }

 /// HTTP (M3U8, , , , oEmbed), : 
 /// ,. 
    pub fn http(&self) -> reqwest::Client {
        let eff = crate::net::effective(&self.settings());
        {
            let g = self.http.read().unwrap();
            if g.0 == eff {
                return g.1.clone();
            }
        }
        let c = crate::net::build_with(&eff);
        *self.http.write().unwrap() = (eff, c.clone());
        c
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.tx.subscribe()
    }
    pub(crate) fn emit(&self, e: Event) {
        let _ = self.tx.send(e);
    }
 /// (). 
    pub fn emit_library(&self) {
        self.emit(Event::Library);
    }
 /// ( 1 , clipboard.rs)
    pub fn emit_clipboard(&self, url: String) {
        self.emit(Event::Clipboard { url });
    }

    pub fn settings(&self) -> Settings {
        self.settings.read().unwrap().clone()
    }
    pub fn set_settings(&self, s: Settings) -> Result<()> {
        let s = s.with_hint();
        s.save(&self.paths.settings())?;
        crate::i18n::apply(&s.language);
        *self.tools.write().unwrap() = Toolbox::from_settings(&s, self.sidecar_dir.clone(), Some(self.paths.data.clone())).with_runner(self.runner.clone());
        *self.settings.write().unwrap() = s;
        self.wake.notify_one();
        Ok(())
    }
fn normalize_save_dir(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    if s.is_empty() { return String::new(); }
    // Expand ~
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from);
    if s == "~" {
        if let Some(h) = &home { s = h.to_string_lossy().to_string(); }
    } else if let Some(rest) = s.strip_prefix("~/").or_else(|| s.strip_prefix("~\\")) {
        if let Some(h) = &home { s = h.join(rest).to_string_lossy().to_string(); }
    }
    // Expand %VAR% on Windows
    if cfg!(windows) && s.contains('%') {
        let mut out = String::with_capacity(s.len());
        let mut chars = s.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '%' {
                let mut name = String::new();
                let mut closed = false;
                while let Some(&nc) = chars.peek() {
                    chars.next();
                    if nc == '%' { closed = true; break; }
                    name.push(nc);
                }
                if closed && !name.is_empty() {
                    if let Ok(val) = std::env::var(&name) { out.push_str(&val); }
                    else { out.push('%'); out.push_str(&name); out.push('%'); }
                } else {
                    out.push('%'); out.push_str(&name);
                }
            } else {
                out.push(c);
            }
        }
        s = out;
    }
    // Normalize separators to native for consistency, trim trailing separators (keep root like C:\)
    let p = PathBuf::from(&s);
    let mut s = p.to_string_lossy().to_string();
    if cfg!(windows) {
        s = s.replace('/', "\\");
    }
    // Trim trailing separators but preserve drive root "C:\"
    let trimmed = s.trim_end_matches(|c| c == '/' || c == '\\');
    if trimmed.len() == 2 && trimmed.as_bytes().get(1) == Some(&b':') {
        format!("{}\\", trimmed)
    } else if trimmed.is_empty() {
        String::new()
    } else {
        trimmed.to_string()
    }
}

 /// (, ). 
    pub fn patch_settings(&self, patch: &serde_json::Value) -> Result<Settings> {
        let old = self.settings();
        let mut cur = serde_json::to_value(&old)?;
        if let (Some(c), Some(p)) = (cur.as_object_mut(), patch.as_object()) {
            for (k, v) in p {
                c.insert(k.clone(), v.clone());
            }
        }
        let mut s: Settings = serde_json::from_value(cur)?;
        // Normalize saveDir: expand ~/%VAR%, trim, make absolute-ish for Windows paths like D:/downloads.
        if patch.get("saveDir").is_some() {
            s.save_dir = Self::normalize_save_dir(&s.save_dir);
        }
 // (config.rs):. 
 // (, , , DeepSeek OpenAI ): 
 // , ,. , 
        if patch.get("llmApiKey").is_none() {
            let moved = !old.llm_base_url.trim().is_empty() && crate::llm::origin(&s.llm_base_url) != crate::llm::origin(&old.llm_base_url);
            if !moved {
                s.llm_api_key = old.llm_api_key;
            }
        }
 // : ""
        if (patch.get("llmBaseUrl").is_some() || patch.get("llmModel").is_some()) && patch.get("llmVision").is_none() && (s.llm_base_url != old.llm_base_url || s.llm_model != old.llm_model) {
            s.llm_vision.clear();
        }
        let s = s.with_hint();
        self.set_settings(s.clone())?;
        self.emit(Event::Settings { settings: s.clone() });
        Ok(s)
    }
 /// (CLI / MCP) settings.json 
    pub fn reload_settings(&self) {
        let s = Settings::load(&self.paths.settings());
        crate::i18n::apply(&s.language);
        *self.tools.write().unwrap() = Toolbox::from_settings(&s, self.sidecar_dir.clone(), Some(self.paths.data.clone())).with_runner(self.runner.clone());
        *self.settings.write().unwrap() = s;
    }
    pub fn toolbox(&self) -> Toolbox {
        self.tools.read().unwrap().clone()
    }

    pub fn jobs(&self) -> Vec<Job> {
        self.jobs.lock().unwrap().values().cloned().collect()
    }
    pub fn job(&self, id: JobId) -> Option<Job> {
        self.jobs.lock().unwrap().get(&id).cloned()
    }
    fn handle(&self, id: JobId) -> JobHandle {
        JobHandle { id, core: self.clone() }
    }

 // ------------------------------------------------------------------ 

    pub fn add(&self, mut req: AddRequest) -> Result<Job> {
 // (YouTube /redirect?q=...), B , Dropbox , Commons : (detect::canonical)
        req.url = detect::canonical(&req.url);
        let d = detect::detect(&req.url).ok_or_else(|| anyhow!(tr!("The link looks incomplete. Check that you copied the https:// at the start")))?;
 // Cookie cookies( yt-dlp / aria2 ); 
        let moved = login::take_cookie_header(&mut req.headers, &req.url);
        req.cookies.extend(moved);
        req.cookies.retain(login::Cookie::writable);
 // 
        let preset = match &req.preset {
            Some(n) => Some(self.preset(n).ok_or_else(|| anyhow!(tr!("There's no preset named “{name}”", name = n)))?),
            None => None,
        };
        if let Some(p) = &preset {
            p.apply_download(&mut req);
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let min_pri = self.jobs.lock().unwrap().values().map(|j| j.pri).min().unwrap_or(0);
        let max_pri = self.jobs.lock().unwrap().values().map(|j| j.pri).max().unwrap_or(0);
        let url = url::Url::parse(&req.url)?;
        let name = url.path_segments().and_then(|mut s| s.next_back().map(str::to_string)).filter(|s| !s.is_empty()).unwrap_or_else(|| d.host.clone());
        let name = url::form_urlencoded::parse(format!("x={name}").as_bytes()).next().map(|(_, v)| v.to_string()).unwrap_or(name);
        let fmt = match (d.kind, req.audio_only) {
            (Kind::Hls, _) => "MP4".to_string(),
            (_, true) => req.format.clone().unwrap_or_else(|| "MP3".into()),
            (Kind::File, false) => {
                let src = d.ext.clone().unwrap_or_default().to_uppercase();
                match req.format.as_deref() {
                    Some(f) if f != "Keep original format" && !f.eq_ignore_ascii_case(&src) && detect::media_kind_of_ext(&src.to_lowercase()) == "video" => format!("{src} → {}", f.to_uppercase()),
                    _ => src,
                }
            }
            (Kind::Page, false) => {
                let f = req.format.clone().filter(|f| f != "Keep original format").unwrap_or_else(|| "MP4".into());
                match req.quality.as_deref() {
                    Some(q) if q != "Highest available" => format!("{f} · {q}"),
                    _ => f,
                }
            }
        };
        let fmt = match &req.preset {
 // " - ", 
            Some(p) => format!("{fmt} · {}", tr!("Preset “{name}”", name = p)),
            None => fmt,
        };
        let from_sniff = req.from_sniff;
        let origin = req.origin.clone().unwrap_or_else(|| "ui".into());
 // ; , AI , 
 // ""(nexusvl-remote , origin `remote:<>`)
        let remote = origin.strip_prefix("remote:").map(str::to_string);
        let manual = !from_sniff && (origin == "ui" || origin == "extension" || remote.is_some());
        let untitled = d.kind == Kind::Page && req.page_title.is_none();
        let mut job = Job {
            id,
            untitled,
            from: remote,
            title: match d.kind {
                Kind::Page => req.page_title.clone().unwrap_or_else(|| tr!("{host} · Loading title…", host = d.host)),
 // M3U8 index / master , , 
                _ => req.page_title.clone().filter(|_| d.kind == Kind::Hls).unwrap_or(name),
            },
            src: detect::short_src(&req.url),
            url: req.url.clone(),
            plat: d.plat.map(str::to_string),
            eng: d.eng,
            fmt,
            dur: String::new(),
            thumb: None,
            audio: req.audio_only,
            size: 0.0,
            got: 0.0,
            speed: 0.0,
            state: if manual { JobState::Run } else { JobState::Queue },
            phase: Phase::Probe,
            pri: if manual { min_pri - 1 } else { max_pri + 1 },
            boost: manual,
            err: None,
            fail: None,
            choose: false,
            entries: vec![],
            playlist: None,
            retry_at: None,
            auto_retries: 0,
            probe_args: vec![],
            needs_login: false,
            live: false,
            rec: None,
            when: None,
            probe_at: None,
            done_at: None,
            log: vec![],
            segs: vec![],
            tries: vec![],
            vars: vec![],
            v_idx: 0,
            pick_until: None,
            merge: 0.0,
            path: None,
            asset_id: None,
            tmp: None,
            req,
            meta: None,
        };
 // , 
        job.state = JobState::Queue;
        job.log(match origin.as_str() {
            "extension" => tr!("From the browser extension: {url}", url = job.url),
            "clipboard" => tr!("From the clipboard: {url}", url = job.url),
            o if o.starts_with("agent:") => tr!("From an AI assistant ({client}): {url}", client = &o[6..], url = job.url),
            o if o.starts_with("remote:") => tr!("From {name}: {url}", name = &o[7..], url = job.url),
            _ => tr!("Added link: {url}", url = job.url),
        });
        if !job.req.cookies.is_empty() {
            job.log(tr!("The browser extension provided your sign-in for this site (used only for this download, not saved)"));
        }
        self.jobs.lock().unwrap().insert(id, job.clone());
        self.emit(Event::Job { job: Box::new(job.clone()) });
        self.persist_queue();
        self.wake.notify_one();
        Ok(job)
    }

 /// (), agent. 
    pub async fn wait(&self, id: JobId) -> Result<Job> {
        let rx = {
            let j = self.job(id).ok_or_else(|| anyhow!(tr!("Download not found")))?;
 // ()
            if !j.state.is_active() || j.choose {
                return Ok(j);
            }
            let (tx, rx) = tokio::sync::oneshot::channel();
            self.done.lock().unwrap().entry(id).or_default().push(tx);
            rx
        };
        rx.await.map_err(|_| anyhow!(tr!("The download was canceled")))
    }

 // ------------------------------------------------------------------ 

    pub fn act(&self, id: JobId, a: JobAction) -> Result<()> {
        let h = self.handle(id);
        let st = self.job(id).ok_or_else(|| anyhow!(tr!("Download not found")))?.state;
        match a {
            JobAction::Toggle => return self.act(id, if st == JobState::Pause { JobAction::Resume } else { JobAction::Pause }),
            JobAction::Pause if st.is_active() => {
                // A live recording is stopped and saved, not paused (see “stop and save”)
                if self.job(id).is_some_and(|j| j.recording() || j.rec.as_ref().is_some_and(|r| r.stopping)) {
                    return Err(anyhow!(tr!("A live recording can't be paused. Click “Stop and save” to put what's been recorded in your Library, or click “Cancel”")));
                }
                self.pause_now(id, tr!("Paused§task record"));
            }
            JobAction::Resume if st == JobState::Pause => {
                h.update(|j| {
                    j.state = JobState::Queue;
                    j.log(tr!("Resumed§task record"));
                });
            }
            JobAction::Now => {
                h.update(|j| {
                    j.boost = true;
                    if j.state == JobState::Pause {
                        j.state = JobState::Queue;
                    }
                    j.log(tr!("Starting now§task record"));
                });
            }
            JobAction::Up | JobAction::Down => {
                let mut jobs = self.jobs.lock().unwrap();
                let mut act: Vec<(i64, JobId)> = jobs.values().filter(|j| j.state.is_active()).map(|j| (j.pri, j.id)).collect();
                act.sort();
                if let Some(k) = act.iter().position(|(_, i)| *i == id) {
                    let other = if a == JobAction::Up { k.checked_sub(1) } else { Some(k + 1).filter(|x| *x < act.len()) };
                    if let Some(o) = other {
                        let (pa, pb) = (act[k].0, act[o].0);
                        jobs.get_mut(&id).unwrap().pri = pb;
                        jobs.get_mut(&act[o].1).unwrap().pri = pa;
                        let (x, y) = (jobs[&id].clone(), jobs[&act[o].1].clone());
                        drop(jobs);
                        self.emit(Event::Job { job: Box::new(x) });
                        self.emit(Event::Job { job: Box::new(y) });
                    }
                }
            }
            JobAction::Cancel | JobAction::Remove => {
                self.stop(id);
                let mut jobs = self.jobs.lock().unwrap();
                let j = jobs.remove(&id);
 // (""): , 
                let shared = j.as_ref().is_some_and(|j| jobs.values().any(|o| o.url == j.url));
                drop(jobs);
                if let Some(j) = j {
 // :. (): , , 
 //. , 
                    if a == JobAction::Cancel || (j.state != JobState::Done && !shared) {
                        self.cleanup_partial(&j);
                    }
                }
                self.done.lock().unwrap().remove(&id);
                self.emit(Event::JobRemoved { id });
            }
            JobAction::Retry if st == JobState::Failed => {
                h.update(|j| {
                    j.state = JobState::Queue;
                    j.err = None;
                    j.fail = None;
                    j.retry_at = None;
                    j.boost = true;
                    for (k, s) in j.segs.iter_mut().enumerate() {
                        if *s == SegState::Failed {
                            *s = SegState::Wait;
                            j.tries[k] = 0;
                        }
                    }
                    if j.phase != Phase::Pick {
                        j.phase = if j.meta.is_some() { Phase::Dl } else { Phase::Probe };
                    }
                    j.log(tr!("Retrying§task record"));
                });
            }
            JobAction::Segretry => {
                h.update(|j| {
                    for (k, s) in j.segs.iter_mut().enumerate() {
                        if *s == SegState::Failed {
                            *s = SegState::Wait;
                            j.tries[k] = 0;
                        }
                    }
                    if j.state == JobState::Failed {
                        j.state = JobState::Queue;
                        j.err = None;
                        j.fail = None;
                        j.retry_at = None;
                        j.boost = true;
                        j.phase = Phase::Dl;
                    }
                    j.log(tr!("Trying again§task record"));
                });
            }
            JobAction::Pickgo => {
                if let Some(r) = self.running.lock().unwrap().get(&id) {
                    r.pick.notify_one();
                }
            }
            JobAction::Stop => self.stop_recording(id, None)?,
            _ => {}
        }
        self.persist_queue();
        self.wake.notify_one();
        Ok(())
    }

 /// "": ""(), , 
 /// ,. `limit`: , (AI , `--max-minutes`), 
    fn stop_recording(&self, id: JobId, limit: Option<u64>) -> Result<()> {
        let j = self.job(id).ok_or_else(|| anyhow!(tr!("Download not found")))?;
 // (, )
        if j.rec.as_ref().is_some_and(|r| r.stopping) {
            return Ok(());
        }
        if !j.recording() {
 // "", (content.js, Popup.tsx)
            return Err(crate::errors::coded("NOT_RECORDING", tr!("Only a live stream that's being recorded can use “Stop and save”")));
        }
        self.handle(id).update(|j| {
            j.phase = Phase::Merge;
            j.merge = 0.0;
            j.speed = 0.0;
            if let Some(r) = j.rec.as_mut() {
                r.stopping = true;
                r.until.get_or_insert(now_ms());
                r.full = limit.is_some();
            }
            match limit {
                Some(s) => j.log(tr!("Recorded the full {limit}, so recording stopped automatically. Saving what was recorded", limit = limit_label(s))),
                None => j.log(tr!("Recording stopped. Saving what was recorded")),
            }
        });
        if let Some(r) = self.running.lock().unwrap().get(&id) {
            r.finish.cancel();
        }
        Ok(())
    }

    pub fn set_variant(&self, id: JobId, idx: usize) -> Result<()> {
        self.handle(id).update(|j| {
            if idx < j.vars.len() && j.phase == Phase::Pick {
                j.v_idx = idx;
                j.size = j.vars[idx].mb;
            }
        });
        Ok(())
    }

    pub fn pause_all(&self) {
        let ids: Vec<JobId> = self.jobs().into_iter().filter(|j| matches!(j.state, JobState::Run | JobState::Queue)).map(|j| j.id).collect();
        for id in ids {
            let _ = self.act(id, JobAction::Pause);
        }
    }
    pub fn resume_all(&self) {
        let ids: Vec<JobId> = self.jobs().into_iter().filter(|j| j.state == JobState::Pause).map(|j| j.id).collect();
        for id in ids {
            let _ = self.act(id, JobAction::Resume);
        }
    }

 /// / , ""(: , )
    fn pause_now(&self, id: JobId, log: String) {
        self.stop(id);
        self.handle(id).update(|j| {
            j.state = JobState::Pause;
            j.speed = 0.0;
            j.boost = false;
            for s in j.segs.iter_mut() {
                if matches!(s, SegState::Loading | SegState::Retrying) {
                    *s = SegState::Wait;
                }
            }
            if j.phase == Phase::Pick {
                j.pick_until = None;
            }
            j.log(log);
        });
    }

 /// "" NexusVL ( app_update.rs): , "", , queue.json; 
 /// `release_held(true)`. (),. 
 /// , aria2c, yt-dlp : Windows (), 
 /// "" queue.json, (Devin Windows U4). 
    pub fn hold_for_update(&self) -> usize {
        let ids: Vec<JobId> = self
            .jobs()
            .into_iter()
            .filter(|j| matches!(j.state, JobState::Run | JobState::Queue) && j.rec.is_none() && !j.choose)
            .map(|j| j.id)
            .collect();
        for &id in &ids {
            self.pause_now(id, tr!("Paused to relaunch NexusVL for the update. It continues once the new version opens"));
        }
        self.held.lock().unwrap().extend(ids.iter().copied());
        self.persist_queue();
        ids.len()
    }

 /// `hold_for_update`. `resume`: (; , ). 
 /// (), "". 
    pub fn release_held(&self, resume: bool) -> Vec<JobId> {
        let ids: Vec<JobId> = self.held.lock().unwrap().drain().collect();
        let mut out = vec![];
        for id in ids {
            let paused = self.job(id).is_some_and(|j| j.state == JobState::Pause && !j.choose);
            if resume && paused && self.act(id, JobAction::Resume).is_ok() {
                out.push(id);
            } else if paused && self.restored.lock().unwrap().contains(&id) {
                self.handle(id).update(|j| j.log(tr!("NexusVL reopened and restored this download. Click “Resume” to continue")));
            }
        }
        self.restored.lock().unwrap().clear();
        self.persist_queue();
        out
    }

    fn stop(&self, id: JobId) {
        if let Some(r) = self.running.lock().unwrap().remove(&id) {
            r.cancel.cancel();
        }
    }

    fn cleanup_partial(&self, j: &Job) {
        for v in j.vars.iter().map(|v| v.uri.as_str()).chain(std::iter::once(j.url.as_str())) {
            let _ = std::fs::remove_dir_all(self.paths.work.join(format!("hls-{}", crate::util::url_key(v))));
        }
 // : (M3U8 ; yt-dlp remove_tmp , j.path)
        if let Some(raw) = j.rec.as_ref().and_then(|r| r.raw.as_ref()) {
            if raw.is_dir() && raw.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("hls-rec-")) {
                let _ = std::fs::remove_dir_all(raw);
            }
        }
        remove_tmp(j);
 // NexusVL (tmp ): , 
        if j.tmp.is_none() && j.eng == Engine::YtDlp {
            let s = self.settings();
            let dirs = [j.req.output_dir.clone(), Some(PathBuf::from(&s.save_dir)).filter(|p| !p.as_os_str().is_empty()), Some(self.paths.movies.clone()), Some(self.paths.music.clone()), Some(self.paths.pictures.clone())];
            for d in dirs.into_iter().flatten() {
                let t = ytdlp::temp_dir(&d, &j.url, j.req.playlist_item);
                if t.is_dir() {
                    let _ = std::fs::remove_dir_all(&t);
                    let _ = std::fs::remove_dir(d.join(".nexusvl-tmp"));
                }
            }
        }
        let _ = std::fs::remove_file(info_json_path(&self.paths, &j.url, j.req.playlist_item));
 // (, ): , , 
        if j.state != JobState::Done && j.asset_id.is_none() {
            if let Some(p) = &j.path {
                let _ = std::fs::remove_file(p);
                let _ = std::fs::remove_file(format!("{}.aria2", p.display()));
            }
        }
    }

 // ------------------------------------------------------------------ 

    async fn scheduler(self) {
        loop {
            self.schedule_once();
            tokio::select! {
                _ = self.wake.notified() => {}
                _ = tokio::time::sleep(std::time::Duration::from_millis(1000)) => {}
            }
        }
    }

    fn schedule_once(&self) {
 // (rate_limited): 
        let now = now_ms();
        let due: Vec<JobId> = self.jobs().into_iter().filter(|j| j.state == JobState::Failed && j.retry_at.is_some_and(|t| t <= now)).map(|j| j.id).collect();
        for id in due {
            self.handle(id).update(|j| {
                j.retry_at = None;
                j.auto_retries += 1;
                j.state = JobState::Queue;
                j.err = None;
                j.fail = None;
                if j.phase != Phase::Pick {
                    j.phase = if j.meta.is_some() { Phase::Dl } else { Phase::Probe };
                }
                j.log(tr!("Retrying automatically (attempt {n})", n = j.auto_retries));
            });
        }
        let conc = self.settings.read().unwrap().concurrency.max(1) as usize;
        let mut order: Vec<Job> = self.jobs().into_iter().filter(|j| matches!(j.state, JobState::Run | JobState::Queue)).collect();
        order.sort_by_key(|j| j.pri);
 // (AI 10 , --max-minutes): "". 
 // , 
        let full: Vec<(JobId, u64)> = order
            .iter()
            .filter_map(|j| {
                let max = j.rec.as_ref()?.max?;
                (j.recording() && now - j.rec.as_ref()?.since >= max as i64 * 1000).then_some((j.id, max))
            })
            .collect();
        for (id, max) in full {
            if self.stop_recording(id, Some(max)).is_ok() {
                self.persist_queue();
            }
        }
        let mut slots = conc;
        for j in order {
            let running = self.running.lock().unwrap().contains_key(&j.id);
 // : , 
            if j.boost || j.rec.is_some() {
                if !running {
                    self.start(j.id);
                }
                continue;
            }
            if slots > 0 {
                if !running {
                    self.start(j.id);
                }
                slots -= 1;
            } else if running {
 // : , 
                self.stop(j.id);
                self.handle(j.id).update(|j| {
                    j.state = JobState::Queue;
                    j.speed = 0.0;
                    for s in j.segs.iter_mut() {
                        if matches!(s, SegState::Loading | SegState::Retrying) {
                            *s = SegState::Wait;
                        }
                    }
                });
            }
        }
    }

    fn start(&self, id: JobId) {
        let cancel = CancellationToken::new();
        let pick = Arc::new(Notify::new());
        self.running.lock().unwrap().insert(id, Running { cancel: cancel.clone(), pick: pick.clone(), finish: CancellationToken::new() });
        let h = self.handle(id);
        h.update(|j| {
            j.state = JobState::Run;
            j.err = None;
            j.fail = None;
            j.retry_at = None;
            j.log(tr!("Started§task record"));
        });
        let core = self.clone();
        tokio::spawn(async move {
            let r = tokio::select! {
                r = core.pipeline(id, pick) => Some(r),
                _ = cancel.cancelled() => None,
            };
            let Some(r) = r else { return };
 // NexusVL (`tools::kill_all` ): aria2c, yt-dlp, ffmpeg , , 
 // , queue.json, "", (). 
 // Windows : , (Devin Windows U4)
            if r.is_err() && crate::tools::quitting() {
                return;
            }
            core.running.lock().unwrap().remove(&id);
            let h = core.handle(id);
            match r {
                Ok(()) => {}
                Err(e) => {
                    let url = core.job(id).map(|j| j.url).unwrap_or_default();
                    let f = crate::errors::from_anyhow(&e, &url);
 // (, , DRM,......):.nexusvl-tmp (FIXES 6 )
                    use crate::errors::ErrorCode::*;
                    if matches!(f.code, NoMedia | Unavailable | Drm | Unsupported | Live | LiveUpcoming | NeedLogin) {
                        if let Some(j) = core.job(id) {
                            remove_tmp(&j);
 // (aria2): (Dropbox 410.MP4)
 //.aria2 (, ), 
                            if j.eng == Engine::Aria2 {
                                if let Some(p) = &j.path {
                                    let ctl = PathBuf::from(format!("{}.aria2", p.display()));
                                    if ctl.exists() {
                                        let _ = std::fs::remove_file(p);
                                        let _ = std::fs::remove_file(&ctl);
                                    }
                                }
                            }
                        }
                    }
                    h.update(|j| fail_job(j, f));
                }
            }
            core.finish_waiters(id);
            core.persist_queue();
            core.wake.notify_one();
        });
    }

    fn finish_waiters(&self, id: JobId) {
        if let Some(j) = self.job(id) {
            if let Some(ws) = self.done.lock().unwrap().remove(&id) {
                for w in ws {
                    let _ = w.send(j.clone());
                }
            }
        }
    }

    fn ctx(&self, id: JobId) -> Ctx {
        let finish = self.running.lock().unwrap().get(&id).map(|r| r.finish.clone()).unwrap_or_default();
        Ctx { tools: self.toolbox(), http: self.http(), paths: self.paths.clone(), settings: self.settings(), h: self.handle(id), auth: login::Auth::default(), finish }
    }

 /// / : ,. 
 /// `ids` id(`entries[].id`); `["all"]`.. 
    pub fn choose(&self, id: JobId, ids: &[String]) -> Result<Vec<Job>> {
        let parent = self.job(id).ok_or_else(|| anyhow!(tr!("Download not found")))?;
        if !parent.choose || parent.entries.is_empty() {
            return Err(anyhow!(tr!("This download isn't a playlist waiting for you to choose items")));
        }
        let all = ids.iter().any(|x| x == "all");
        let picked: Vec<&Entry> = parent.entries.iter().filter(|e| all || ids.iter().any(|x| x == &e.id || x == &e.n.to_string())).collect();
        if picked.is_empty() {
            return Err(anyhow!(tr!("No items selected")));
        }
        let mut out = vec![];
        for e in picked {
            let mut req = parent.req.clone();
            match e.item {
                Some(n) => {
                    req.url = parent.url.clone();
                    req.playlist_item = Some(n);
                }
                None => {
                    req.url = e.url.clone();
                    req.playlist_item = None;
                }
            }
            req.page_title = Some(e.title.clone()).filter(|t| !t.is_empty());
            out.push(self.add(req)?);
        }
        self.stop(id);
        self.jobs.lock().unwrap().remove(&id);
        self.done.lock().unwrap().remove(&id);
        self.emit(Event::JobRemoved { id });
        self.persist_queue();
        self.wake.notify_one();
        Ok(out)
    }

 ///. 
    async fn pipeline(&self, id: JobId, pick: Arc<Notify>) -> Result<()> {
        let h = self.handle(id);
        let mut ctx = self.ctx(id);
 // NexusVL : , 
        if h.snapshot().rec.as_ref().is_some_and(|r| r.interrupted) {
            return self.recover_recording(&h, &ctx).await;
        }
 // lnkd.in : (FIXES 11 )
        if let Some(t) = detect::unwrap_remote(&ctx.http, &h.snapshot().url).await {
            if let Some(d2) = detect::detect(&t) {
                h.update(|j| {
                    j.log(tr!("This is a redirect link. It goes to {target}", target = t));
                    j.url = t.clone();
                    j.req.url = t.clone();
                    j.src = detect::short_src(&t);
                    j.plat = d2.plat.map(str::to_string);
                    j.eng = d2.eng;
                });
            }
        }
        let job = h.snapshot();
 // : , ( login.rs). YouTube / 
        ctx.auth = self.auth_for(&job, job.needs_login).await;
        self.note_auth(&h, &ctx.auth, &job);
        let req = job.req.clone();
        let preset = req.preset.as_deref().and_then(|n| self.preset(n));
        let no_watermark = preset.as_ref().map(|p| p.steps.iter().any(|s| matches!(Step::parse(s), Step::NoWatermark))).unwrap_or(false);
        let d = detect::detect(&job.url).ok_or_else(|| anyhow!(tr!("Invalid link")))?;
        let mut eng = job.eng;
        let mut kind_hint = if req.audio_only { "audio" } else { "video" };

 // ---- 1. ----
        let info_json = info_json_path(&self.paths, &job.url, req.playlist_item);
        let mut aria_name: Option<String> = job.path.as_ref().and_then(|p| p.file_name()).map(|s| s.to_string_lossy().to_string());
        let mut hls_pick: Option<(String, Option<String>)> = None;
        if job.meta.is_none() || (eng == Engine::Hls && job.phase == Phase::Pick) || (eng == Engine::Hls && job.vars.is_empty() && job.segs.is_empty()) {
            h.update(|j| {
                j.phase = Phase::Probe;
                j.log(tr!("Getting video info"));
                j.probe_at = Some(crate::util::now_ms());
            });
 // HEAD: (Dropbox , Commons )(FIXES 9 ); ( 13 )
            let mut pre_head: Option<aria2::Head> = None;
            if eng == Engine::Aria2 {
                let head = aria2::head(&ctx.http, &job.url, &req.headers, &ctx.auth.jar()).await?;
                if head.is_html() {
                    eng = Engine::YtDlp;
                    h.update(|j| {
                        j.eng = Engine::YtDlp;
                        j.log(tr!("This address opens a web page, not a file. Reading it with the download engine instead"));
                    });
                } else {
                    let m3u8 = head.content_type.as_deref().is_some_and(|c| c.contains("mpegurl"));
                    if !m3u8 && head.is_stream() && !req.record_live {
                        return Err(crate::errors::radio(format!("audio stream without length (icy={}): {}", head.icy, job.url)).into());
                    }
                    pre_head = Some(head);
                }
            }
            match eng {
                Engine::YtDlp => {
                    let nh = h.clone();
                    let note = move |s: String| {
                        nh.update(|j| j.warn(s));
                    };
                    let pr = ytdlp::ProbeReq { url: &job.url, headers: &req.headers, item: req.playlist_item, record_live: req.record_live, note: &note, auth: Some(&ctx.auth).filter(|a| !a.is_empty()), extra: vec![] };
                    let mut res = ytdlp::probe_url(&ctx.tools, &ctx.http, &pr).await;
 // YouTube / (, , ): , 
                    if let Err(f) = &res {
                        if matches!(f.code, crate::errors::ErrorCode::NeedLogin | crate::errors::ErrorCode::NeedVerify) && ctx.auth.is_empty() && !job.needs_login {
                            h.update(|j| j.needs_login = true);
                            let a = self.auth_for(&h.snapshot(), true).await;
                            if !a.is_empty() {
                                let msg = f.message.clone();
                                h.update(|j| j.warn(tr!("{reason}. Trying again with your sign-in", reason = msg)));
                                self.note_auth(&h, &a, &job);
                                ctx.auth = a;
                                let pr = ytdlp::ProbeReq { url: &job.url, headers: &req.headers, item: req.playlist_item, record_live: req.record_live, note: &note, auth: Some(&ctx.auth), extra: vec![] };
                                res = ytdlp::probe_url(&ctx.tools, &ctx.http, &pr).await;
                            }
                        }
                    }
 // (Windows Chrome app-bound , , Linux......): 
 // yt-dlp. , ()
                    if let (Err(f), Some(b)) = (&res, ctx.auth.browser.clone()) {
                        if let Some(hint) = login::browser_failure_hint(&format!("{}\n{}", f.raw, f.message), &b) {
                            h.update(|j| j.warn(tr!("{reason}. Trying again this time without that browser's sign-in", reason = hint)));
                            ctx.auth = login::Auth::default();
                            let pr = ytdlp::ProbeReq { url: &job.url, headers: &req.headers, item: req.playlist_item, record_live: req.record_live, note: &note, auth: None, extra: vec![] };
                            res = ytdlp::probe_url(&ctx.tools, &ctx.http, &pr).await;
                        }
                    }
                    match res? {
                        ytdlp::Probed::List { title, entries, .. } => {
 // , : (state=pause + phase=probe + choose)
                            let n = entries.len();
                            h.update(|j| {
                                j.state = JobState::Pause;
                                j.phase = Phase::Probe;
                                j.boost = false;
                                j.speed = 0.0;
                                j.choose = true;
                                j.thumb = entries.iter().find_map(|e| e.thumb.clone());
                                j.entries = entries;
                                j.title = title.filter(|t| !t.trim().is_empty()).unwrap_or_else(|| tr!("{n} videos from {host}", host = d.host, n = n));
                                j.untitled = false;
                                j.log(tr!("There are {n} videos here. Choose the ones to download, then start", n = n));
                            });
                            return Ok(());
                        }
                        ytdlp::Probed::Video { info, mut raw, playlist, extra } => {
 // --load-info-json,. cookie()
                            ytdlp::strip_auth_cookies(&mut raw, &ctx.auth);
                            ytdlp::prepare_info(&mut raw);
 // (picsum, Truth Social ): (FIXES 8 )
                            let image = ytdlp::Shape::of(Some(&info)).image;
                            if let Ok(b) = serde_json::to_vec(&raw) {
                                let _ = tokio::fs::write(&info_json, b).await;
                            }
                            let title = ytdlp::title_or(&info, &d.host);
                            h.update(|j| {
                                j.title = title;
                                j.untitled = false;
                                j.dur = ytdlp::dur_label(&info);
                                j.thumb = info.thumbnail.clone();
                                if let Some(sz) = info.filesize {
                                    j.size = mb(sz as f64);
                                }
                                if image {
                                    j.fmt = tr!("{ext} image", ext = info.ext.clone().unwrap_or_default().to_uppercase());
                                    j.log(tr!("This is an image. Saving it as is"));
                                }
                                if let Some(p) = &playlist {
                                    if ytdlp::bilibili_set_of(&j.url).is_some() {
                                        j.log(match (p.index, p.count) {
                                            (Some(i), Some(n)) => tr!("This is part {index} of {n} of a multi-part video. Downloading only this part (all parts: {url})", index = i, n = n, url = p.url),
                                            _ => tr!("This is one part of a multi-part video. Downloading only this part (all parts: {url})", url = p.url),
                                        });
                                    } else {
                                        j.log(tr!("This video is part of a playlist. Downloading only this one (whole playlist: {url})", url = p.url));
                                    }
                                }
                                j.playlist = playlist;
                                j.probe_args = extra;
 // , (ytdlp::probe_url is_live)
                                j.live = j.req.record_live && info.live_status.as_deref() == Some("is_live");
                                j.meta = Some(info);
                            });
                        }
                    }
                }
                Engine::Aria2 => {
                    let head = match pre_head.take() {
                        Some(x) => x,
                        None => aria2::head(&ctx.http, &job.url, &req.headers, &ctx.auth.jar()).await?,
                    };
                    if head.content_type.as_deref().map(|c| c.contains("mpegurl")).unwrap_or(false) {
                        eng = Engine::Hls;
                        h.update(|j| j.eng = Engine::Hls);
                    } else {
                        kind_hint = detect::media_kind_of_ext(head.filename.rsplit('.').next().unwrap_or(""));
                        aria_name = Some(head.filename.clone());
                        let info = aria2::probe_info(&head);
 // , : ""
                        let live = req.record_live && head.is_stream();
                        if live {
                            kind_hint = "audio";
                        }
                        h.update(|j| {
                            j.live = live;
                            if j.untitled || !j.title.contains(' ') || j.title == d.host {
                                j.title = head.filename.clone();
                                j.untitled = false;
                            }
                            if let Some(s) = head.size {
                                j.size = mb(s as f64);
                            }
                            j.meta = Some(info);
                        });
                    }
                }
                Engine::Hls => {}
            }
            if eng == Engine::Hls {
                let p = hls::probe_live(&ctx.http, &job.url, &req.headers, &ctx.auth.jar(), req.record_live).await?;
                let pick_secs = ctx.settings.pick_seconds as i64;
                h.update(|j| {
                    j.live = p.live;
                    j.dur = p.info.duration.map(clock).unwrap_or_default();
                    j.meta = Some(p.info.clone());
                    if !p.variants.is_empty() {
                        j.vars = p.variants.clone();
                        j.size = j.vars[j.v_idx.min(j.vars.len() - 1)].mb;
                        let list: Vec<&str> = j.vars.iter().map(|v| v.p.as_str()).collect();
                        j.log(tr!("{n} qualities available: {list}", n = j.vars.len(), list = crate::i18n::join(&list)));
                    }
                });
 // ("1080p", AI quality): , 
 let wanted = req.quality.as_deref().filter(|q| !q.is_empty() && *q != "").and_then(|q| {
                    let vs = &p.variants;
                    vs.iter().position(|v| v.p == q).or_else(|| {
                        let h: u32 = q.trim_end_matches(['p', 'P']).parse().ok()?;
                        vs.iter().position(|v| v.p.trim_end_matches('p').parse::<u32>().map(|x| x <= h).unwrap_or(false)).or(Some(vs.len().saturating_sub(1)))
                    })
                });
                if let (Some(k), true) = (wanted, p.variants.len() > 1) {
                    let v = p.variants[k].clone();
                    h.update(|j| {
                        j.v_idx = k;
                        j.size = v.mb;
                        j.log(tr!("Using {quality} as requested", quality = v.p));
                    });
                    hls_pick = Some((v.uri.clone(), v.audio.clone()));
                } else if p.variants.len() > 1 {
                    h.update(|j| {
                        j.phase = Phase::Pick;
                        j.pick_until = Some(now_ms() + pick_secs * 1000);
                    });
                    let picked = tokio::time::timeout(std::time::Duration::from_secs(pick_secs as u64), pick.notified()).await.is_ok();
                    let v = h.snapshot().vars[h.snapshot().v_idx].clone();
                    h.update(|j| {
                        j.pick_until = None;
                        j.log(if picked { tr!("Chose {quality}", quality = v.p) } else { tr!("Nothing chosen. Using {quality} automatically", quality = v.p) });
                    });
                    hls_pick = Some((v.uri.clone(), v.audio.clone()));
                } else if let Some(v) = p.variants.first() {
                    hls_pick = Some((v.uri.clone(), v.audio.clone()));
                } else {
                    hls_pick = p.media_url.map(|u| (u, None));
                }
            }
        } else if eng == Engine::Hls {
            let j = h.snapshot();
            hls_pick = j.vars.get(j.v_idx).map(|v| (v.uri.clone(), v.audio.clone())).or(Some((j.url.clone(), None)));
        }

 // ---- 2. ----
        if eng == Engine::YtDlp && ytdlp::Shape::of(h.snapshot().meta.as_ref()).image && !req.audio_only {
            kind_hint = "image";
        }
        let out_dir = req
            .output_dir
            .clone()
            .or_else(|| Some(PathBuf::from(&ctx.settings.save_dir)).filter(|p| !p.as_os_str().is_empty()))
            .unwrap_or_else(|| self.paths.dir_for_kind(kind_hint).to_path_buf());
        tokio::fs::create_dir_all(&out_dir).await?;
        h.update(|j| {
            j.phase = Phase::Dl;
            if let (Engine::Hls, Some(v)) = (j.eng, j.vars.get(j.v_idx)) {
                j.fmt = format!("MP4 · {}", v.p);
            }
            if j.live {
 // : ""; (note_raw), queue.json
                let max = j.req.record_max_secs.filter(|s| *s > 0);
                j.rec = Some(Rec { since: now_ms(), out: Some(out_dir.clone()), max, ..Default::default() });
                j.size = 0.0;
                j.got = 0.0;
                match max {
                    Some(s) => j.log(tr!("Recording the live stream for up to {limit}, then stopping and saving automatically (you can also click “Stop and save” sooner)", limit = limit_label(s))),
                    None => j.log(tr!("Recording the live stream until you click “Stop and save”")),
                }
            } else {
                j.log(tr!("Downloading§task record"));
            }
        });
 // queue.json: , , (""); 
 // 
        self.persist_queue();
        let out = match eng {
            Engine::YtDlp => {
                let mut ij = info_json.exists().then_some(info_json.as_path()).filter(|p| {
 // , 
                    std::fs::metadata(p).and_then(|m| m.modified()).map(|t| t.elapsed().map(|e| e.as_secs() < 1800).unwrap_or(false)).unwrap_or(false)
                });
 // : (, ) yt-dlp , (douyin.rs)
                if ij.is_none() && crate::douyin::handles(&job.url) {
                    h.update(|j| j.log(tr!("Getting video info")));
                    let nh = h.clone();
                    let note = move |s: String| {
                        nh.update(|j| j.warn(s));
                    };
                    let pr = ytdlp::ProbeReq { url: &job.url, headers: &req.headers, item: req.playlist_item, record_live: false, note: &note, auth: None, extra: vec![] };
                    if let ytdlp::Probed::Video { info, mut raw, .. } = ytdlp::probe_url(&ctx.tools, &ctx.http, &pr).await? {
                        ytdlp::prepare_info(&mut raw);
                        tokio::fs::write(&info_json, serde_json::to_vec(&raw).unwrap_or_default()).await?;
                        h.update(|j| j.meta = Some(info));
                        ij = Some(info_json.as_path());
                    }
                }
                let tmp = ytdlp::temp_dir(&out_dir, &job.url, req.playlist_item);
                h.update(|j| j.tmp = Some(tmp));
                match ytdlp::download(&ctx, &job.url, ij, &out_dir, no_watermark).await {
 // YouTube 403: "", , (FIXES 17 )
                    Err(e) if ytdlp::is_youtube(&job.url) && !h.snapshot().probe_args.iter().any(|a| a.contains("player_client")) && crate::errors::failure_in(&e).is_some_and(|f| f.code == crate::errors::ErrorCode::NeedVerify && f.raw.contains("403")) => {
                        h.update(|j| j.warn(tr!("YouTube refused the download (403). Getting the info again with other clients ({clients}) and downloading once more", clients = ytdlp::YT_ALT_CLIENTS)));
                        let nh = h.clone();
                        let note = move |s: String| {
                            nh.update(|j| j.warn(s));
                        };
                        let pr = ytdlp::ProbeReq { url: &job.url, headers: &req.headers, item: req.playlist_item, record_live: req.record_live, note: &note, auth: Some(&ctx.auth).filter(|a| !a.is_empty()), extra: ytdlp::alt_clients() };
                        let ytdlp::Probed::Video { info, mut raw, extra, .. } = ytdlp::probe_url(&ctx.tools, &ctx.http, &pr).await? else {
                            return Err(e);
                        };
                        ytdlp::strip_auth_cookies(&mut raw, &ctx.auth);
                        ytdlp::prepare_info(&mut raw);
                        tokio::fs::write(&info_json, serde_json::to_vec(&raw).unwrap_or_default()).await?;
                        h.update(|j| {
                            j.probe_args = extra;
                            j.meta = Some(info);
                        });
                        ytdlp::download(&ctx, &job.url, Some(&info_json), &out_dir, no_watermark).await?
                    }
                    r => r?,
                }
            }
            Engine::Aria2 => {
                let name = aria_name.ok_or_else(|| anyhow!(tr!("Couldn't get the file name")))?;
                h.update(|j| j.path = Some(out_dir.join(&name)));
                aria2::download(&ctx, &job.url, &out_dir, &name).await?
            }
            Engine::Hls => {
                let (media, audio) = hls_pick.ok_or_else(|| anyhow!(tr!("No quality is available")))?;
                let snap = h.snapshot();
                let base = snap.req.page_title.clone().or(snap.meta.as_ref().and_then(|m| m.title.clone())).unwrap_or_else(|| snap.title.trim_end_matches(".m3u8").to_string());
                let target = crate::util::unique_path(out_dir.join(format!("{}.mp4", crate::util::safe_name(&base))));
                if snap.live {
                    hls::record(&ctx, &media, audio.as_deref(), &target).await?
                } else {
                    hls::download(&ctx, &media, audio.as_deref(), &target).await?
                }
            }
        };
        let _ = tokio::fs::remove_file(&info_json).await;
        let mut path = out.path.clone();

 // ---- 3. : ----
 // yt-dlp MP4, format_done = false(FIXES 16 ): MP4, 
 let want = req.format.clone().or_else(|| (eng == Engine::YtDlp && !req.audio_only).then(|| "MP4".to_string())).filter(|f| f != "");
        if let (false, Some(f)) = (out.format_done, want) {
            let cur = path.extension().map(|e| e.to_string_lossy().to_ascii_uppercase()).unwrap_or_default();
            let is_video = detect::media_kind_of_ext(&cur.to_lowercase()) == "video";
            if is_video && !f.eq_ignore_ascii_case(&cur) {
                h.update(|j| {
                    j.phase = Phase::Post;
                    j.merge = 0.0;
                    j.speed = 0.0;
                    j.log(tr!("Converting to {format}", format = f));
                });
                let h2 = h.clone();
                let newp = crate::ffmpeg::convert(&ctx.tools, &path, &f, None, vec![], move |p| {
                    h2.update(|j| j.merge = p * 100.0);
                })
                .await?;
                let _ = tokio::fs::remove_file(&path).await;
                path = newp;
            }
        }

 // ---- 3.5 , 4. ----
        let (asset_id, media) = self.check_and_ingest(&h, &ctx.tools, &path).await?;

 // ---- 5. ----
        if let Some(p) = preset {
            h.update(|j| {
                j.phase = Phase::Post;
                j.log(tr!("Running preset “{name}”", name = p.name));
            });
            let res = crate::presets::run_post(self, &p, asset_id, Some(h.clone())).await?;
            if let Some(last) = res.last() {
                h.update(|j| j.path = Some(last.clone()));
            }
        }

        self.finish_done(&h, &path, asset_id, media.as_ref());
        Ok(())
    }

 /// (): , (FIXES 7, 8, 9 ), , 
 /// ,. ffprobe 
    async fn check_and_ingest(&self, h: &JobHandle, tools: &Toolbox, path: &Path) -> Result<(i64, Option<crate::ffmpeg::Probe>)> {
 // : , HTML.mp4 , 5
        let snap = h.snapshot();
        // A path that doesn't exist must never reach the library as "done". yt-dlp can name the expected final
        // file even when merging (separate video+audio streams need ffmpeg) didn't produce it, and a failed
        // convert/postprocess can leave the path dangling. Fail here with a clear status instead of ingesting a broken asset.
        if tokio::fs::metadata(path).await.is_err() {
            let msg = if tools.path(crate::tools::Tool::Ffmpeg).is_err() {
                tr!("The video and audio couldn't be combined into one file because ffmpeg wasn't found. Check NexusVL's settings or reinstall NexusVL, then try again")
            } else {
                tr!("The download finished, but the final file wasn't created. Check NexusVL's settings or reinstall NexusVL, then try again")
            };
            let mut f = crate::errors::Failure::new(crate::errors::ErrorCode::Tool, msg, format!("final file is missing: {}", path.display()));
            f.site = crate::errors::site_name(&snap.url).map(str::to_string);
            return Err(f.into());
        }
        let media = match crate::ffmpeg::probe(tools, path).await {
            Ok(p) => Some(p),
 // ffprobe , : , 
            Err(e) if crate::errors::from_anyhow(&e, &snap.url).code == crate::errors::ErrorCode::Tool => None,
            Err(e) => {
                let _ = tokio::fs::remove_file(&path).await;
                return Err(not_media(&tr!("ffprobe can't read {path}: {error}", path = path.display(), error = format!("{e:#}"))).into());
            }
        };
        if let Some(p) = &media {
            if !usable(p) {
                let _ = tokio::fs::remove_file(&path).await;
                return Err(not_media(&format!("ffprobe: kind={} format={} size={:?}x{:?} duration={:?} ({})", p.kind, p.format, p.width, p.height, p.duration, path.display())).into());
            }
            if let Some(f) = preview_after(&snap, p) {
                let _ = tokio::fs::remove_file(&path).await;
                return Err(f.into());
            }
        }

 // 
        let asset_id = self.ingest_probed(&snap, path, media.clone()).await?;
        let local_thumb = self.lib.get(asset_id).ok().flatten().and_then(|a| a.thumb).map(|t| t.display().to_string());
        h.update(|j| {
            j.path = Some(path.to_path_buf());
            j.asset_id = Some(asset_id);
 // M3U8 , 
            if j.thumb.is_none() {
                j.thumb = local_thumb;
            }
        });
        Ok((asset_id, media))
    }

 /// : , (, ). ; 
 /// , , 
    fn finish_done(&self, h: &JobHandle, path: &Path, asset_id: i64, media: Option<&crate::ffmpeg::Probe>) {
        let dir = self.paths.human_dir(path);
 // " › NexusVL"( App , App ): ,. 
 // Rust iPhone iPad, 
        let phone = self.runner.kind() != "desktop";
        let secs = media.and_then(|m| m.duration);
        let bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let mut interrupted = false;
        h.update(|j| {
            j.state = JobState::Done;
            j.phase = Phase::Done;
            j.boost = false;
            j.speed = 0.0;
            j.got = j.size.max(j.got);
            j.when = Some(tr!("Just now"));
            j.done_at = Some(now_ms());
            match j.rec.as_mut() {
                Some(r) => {
                    r.until.get_or_insert(now_ms());
                    r.stopping = false;
                    r.secs = secs;
                    interrupted = r.interrupted;
                    if bytes > 0 {
                        j.size = mb(bytes as f64);
                        j.got = j.size;
                    }
                    if let Some(s) = secs {
                        j.dur = clock(s);
                    }
 // "": , 
                    j.log(match (interrupted, secs) {
                        _ if phone => match (interrupted, secs) {
                            (true, Some(s)) => tr!("Recording was interrupted (NexusVL quit while recording). The {dur} recorded so far was saved to your library", dur = long_dur(s)),
                            (true, None) => tr!("Recording was interrupted (NexusVL quit while recording). What was recorded so far was saved to your library"),
                            (false, Some(s)) => tr!("Recorded {dur}, saved to your library", dur = long_dur(s)),
                            (false, None) => tr!("Recording saved to your library"),
                        },
                        (true, Some(s)) => tr!("Recording was interrupted (NexusVL quit while recording). The {dur} recorded has been processed and saved to {dir}", dur = long_dur(s), dir = dir),
                        (true, None) => tr!("Recording was interrupted (NexusVL quit while recording). What was recorded has been processed and saved to {dir}", dir = dir),
                        (false, Some(s)) => tr!("Recorded {dur}, saved to {dir}", dur = long_dur(s), dir = dir),
                        (false, None) => tr!("Recording saved to {dir}", dir = dir),
                    });
                }
                None if phone => j.log(tr!("Done, saved to your library")),
                None => j.log(tr!("Done, saved to {dir}", dir = dir)),
            }
        });
        let title = h.snapshot().title;
        if interrupted {
            self.emit(Event::Notice {
                key: format!("rec_interrupted_{}", h.id),
                title: tr!("The live stream that was recording when NexusVL quit has been saved"),
                text: match secs {
                    Some(s) if phone => tr!("The {dur} recorded from “{title}” is ready in your library", title = title, dur = long_dur(s)),
                    None if phone => tr!("The recording from “{title}” is ready in your library", title = title),
                    Some(s) => tr!("The {dur} recorded from “{title}” has been processed. It's in {dir} and in your Library", title = title, dur = long_dur(s), dir = dir),
                    None => tr!("What was recorded from “{title}” has been processed. It's in {dir} and in your Library", title = title, dir = dir),
                },
            });
        }
        self.emit(Event::Finished { id: h.id, title, path: path.to_path_buf(), asset_id: Some(asset_id) });
        self.emit(Event::Library);
    }

 /// NexusVL (, ): , , , 
 /// , "". MPEG-TS, , 
    async fn recover_recording(&self, h: &JobHandle, ctx: &Ctx) -> Result<()> {
        let job = h.snapshot();
        let rec = job.rec.clone().unwrap_or_default();
        let raw = rec.raw.clone().filter(|p| p.exists()).ok_or_else(|| anyhow!(tr!("Recording was interrupted, and what was recorded couldn't be found (it may have been removed)")))?;
        let out_dir = rec.out.clone().unwrap_or_else(|| self.paths.dir_for_kind(if job.audio { "audio" } else { "video" }).to_path_buf());
        let stem = if job.untitled { tr!("Live recording") } else { job.title.trim_end_matches(".m3u8").to_string() };
        let path = if raw.is_dir() {
 // M3U8 (, ), yt-dlp ()
            let (v, a) = hls::recorded_tracks(&raw);
            let (v, a) = match v {
                Some(v) => (v, a),
                None => (crate::engine::largest_file(&raw).ok_or_else(|| anyhow!(tr!("Recording was interrupted before anything was recorded")))?, None),
            };
            let p = crate::ffmpeg::tidy_recording(&ctx.tools, &v, a.as_deref(), &out_dir, &stem).await?;
            let _ = tokio::fs::remove_dir_all(&raw).await;
            if let Some(parent) = raw.parent().filter(|p| p.ends_with(".nexusvl-tmp")) {
                let _ = tokio::fs::remove_dir(parent).await;
            }
            p
        } else {
 // : aria2 
            let _ = tokio::fs::remove_file(format!("{}.aria2", raw.display())).await;
            aria2::tidy_stream(&ctx.tools, &raw).await?
        };
        let (asset_id, media) = self.check_and_ingest(h, &ctx.tools, &path).await?;
        self.finish_done(h, &path, asset_id, media.as_ref());
        Ok(())
    }

 /// : ffprobe , ,. 
    pub async fn ingest(&self, job: &Job, path: &Path) -> Result<i64> {
        let probe = crate::ffmpeg::probe(&self.toolbox(), path).await.ok();
        self.ingest_probed(job, path, probe).await
    }

    async fn ingest_probed(&self, job: &Job, path: &Path, probe: Option<crate::ffmpeg::Probe>) -> Result<i64> {
        let tools = self.toolbox();
 // ffprobe(): MP4 / M4A moov, , , ; 
        let no_ffprobe = !tools.has(crate::tools::Tool::Ffprobe);
        let probe = probe.or_else(|| no_ffprobe.then(|| crate::engine::remux::mp4_info(path)).flatten()).unwrap_or_default();
        let meta = job.meta.clone().unwrap_or_default();
        let kind = if probe.kind.is_empty() { detect::media_kind_of_ext(&path.extension().unwrap_or_default().to_string_lossy()).to_string() } else { probe.kind.clone() };
        let thumb = if kind == "video" || kind == "image" {
            let t = self.paths.thumbs.join(format!("{}.jpg", now_ms()));
            crate::ffmpeg::thumbnail(&tools, path, &kind, probe.duration, &t).await.ok().map(|_| t)
        } else {
            None
        };
        let size = tokio::fs::metadata(path).await.map(|m| m.len()).unwrap_or(0);
        let site = site_label(&job.url, job.req.page_url.as_deref(), meta.extractor.as_deref());
        let title = if job.untitled { path.file_stem().unwrap_or_default().to_string_lossy().to_string() } else { job.title.clone() };
        let a = NewAsset {
            kind,
            title,
            description: meta.description.clone().unwrap_or_default().chars().take(4000).collect(),
            source_url: job.url.clone(),
            page_url: job.req.page_url.clone().or(meta.webpage_url.clone()).unwrap_or_default(),
            site,
            uploader: meta.uploader.clone().unwrap_or_default(),
            path: path.to_path_buf(),
            format: if probe.format.is_empty() && no_ffprobe { path.extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default() } else { probe.format.clone() },
            width: probe.width.or(meta.width),
            height: probe.height.or(meta.height),
            duration: probe.duration.or(meta.duration),
            size,
            thumb,
            tags: vec![],
            parent_id: None,
 // : , AI ""()
            live: job.rec.is_some(),
        };
        let id = self.lib.add(&a)?;
 // , , ()
        crate::categorize::on_added(self, id);
        Ok(id)
    }

 /// (, ). 
    pub async fn import_file(&self, path: &Path, parent: Option<i64>, title: Option<String>) -> Result<i64> {
        let tools = self.toolbox();
        let probe = crate::ffmpeg::probe(&tools, path).await?;
        let parent_asset = parent.and_then(|p| self.lib.get(p).ok().flatten());
        let thumb = if probe.kind == "video" || probe.kind == "image" {
            let t = self.paths.thumbs.join(format!("{}.jpg", now_ms()));
            crate::ffmpeg::thumbnail(&tools, path, &probe.kind, probe.duration, &t).await.ok().map(|_| t)
        } else {
            None
        };
        let a = NewAsset {
            kind: probe.kind.clone(),
            title: title.unwrap_or_else(|| path.file_stem().unwrap_or_default().to_string_lossy().to_string()),
            description: parent_asset.as_ref().map(|p| p.desc.clone()).unwrap_or_default(),
            source_url: parent_asset.as_ref().map(|p| p.url.clone()).unwrap_or_default(),
            page_url: parent_asset.as_ref().map(|p| p.page.clone()).unwrap_or_default(),
 site: parent_asset.as_ref().map(|p| p.src.clone()).unwrap_or_else(|| "".into()),
            uploader: parent_asset.as_ref().map(|p| p.uploader.clone()).unwrap_or_default(),
            path: path.to_path_buf(),
            format: probe.format.clone(),
            width: probe.width,
            height: probe.height,
            duration: probe.duration,
            size: probe.size.max(tokio::fs::metadata(path).await.map(|m| m.len()).unwrap_or(0)),
            thumb,
 // , : ""
            live: parent_asset.as_ref().is_some_and(|p| p.live),
            tags: parent_asset.map(|p| p.tags).unwrap_or_default(),
            parent_id: parent,
        };
        let id = self.lib.add(&a)?;
 // , ; 
        crate::categorize::on_added(self, id);
        self.emit(Event::Library);
        Ok(id)
    }

 // ------------------------------------------------------------------ ()

 /// 
    pub fn set_login_store(&self, s: Arc<dyn login::Store>) {
        *self.login_store.write().unwrap() = Some(s);
    }

 /// NexusVL / 
    pub fn logins(&self) -> login::Logins {
        self.logins.lock().unwrap().clone()
    }

 /// : NexusVL / ()
    pub fn login_mark(&self, key: &str, how: login::How, at: Option<i64>) {
        let mut l = self.logins.lock().unwrap();
        l.mark(key, how, at);
        let _ = l.save(&self.paths.logins());
    }

 /// (, )
    pub fn login_forget(&self, key: &str) -> bool {
        let mut l = self.logins.lock().unwrap();
        let gone = l.forget(key);
        if gone {
            let _ = l.save(&self.paths.logins());
        }
        gone
    }

 /// / : , need_login / need_verify, 
    pub fn login_waiting(&self, key: &str) -> Vec<JobId> {
        use crate::errors::ErrorCode::{NeedLogin, NeedVerify};
        self.jobs()
            .into_iter()
            .filter(|j| j.state == JobState::Failed && j.fail.as_ref().is_some_and(|f| matches!(f.code, NeedLogin | NeedVerify)))
            .filter(|j| login::url_in_key(&j.url, key) || j.req.page_url.as_deref().is_some_and(|p| login::url_in_key(p, key)))
            .map(|j| j.id)
            .collect()
    }

 /// / : (YouTube ). 
    pub fn login_retry(&self, ids: &[JobId]) -> usize {
        let mut n = 0;
        for &id in ids {
            if self.job(id).is_some_and(|j| j.state == JobState::Failed) {
                self.handle(id).update(|j| j.needs_login = true);
                if self.act(id, JobAction::Retry).is_ok() {
                    n += 1;
                }
            }
        }
        n
    }

 /// ( `login::plan`). `needed`: / (YouTube )
    pub async fn auth_for(&self, job: &Job, needed: bool) -> login::Auth {
        let req = &job.req;
        let browser = self.settings().cookies_from_browser;
        let plan = {
            let l = self.logins.lock().unwrap();
            login::plan(&job.url, req.page_url.as_deref(), !req.cookies.is_empty(), needed, &l, &browser)
        };
        let dir = login::auth_dir(&self.paths);
        let tools = self.toolbox();
        match plan {
            login::Plan::None => login::Auth::default(),
            login::Plan::Extension => login::extension_auth(req.cookies.clone(), req.user_agent.clone(), &tools, dir).await,
            login::Plan::Store(key) => {
                let store = self.login_store.read().unwrap().clone();
                let Some(store) = store else { return login::Auth::default() };
                let how = self.logins.lock().unwrap().get(&key).map(|r| r.how).unwrap_or(login::How::Login);
                match store.cookies(login::key_domains(&key)).await {
                    Ok(c) if !c.is_empty() => login::store_auth(&key, how, c, &tools, dir).await,
                    Ok(_) => login::Auth::default(),
                    Err(e) => {
 tracing::warn!(": {e:#}");
                        login::Auth::default()
                    }
                }
            }
 // yt-dlp : , M3U8 
            login::Plan::Browser(b) if job.eng == Engine::YtDlp => {
                login::Auth { browser: Some(b.into()), from: tr!("sign-in from {browser}", browser = login::browser_name(b)), dir, ..Default::default() }
            }
            login::Plan::Browser(_) => login::Auth::default(),
        }
    }

 /// (); YouTube 
    fn note_auth(&self, h: &JobHandle, auth: &login::Auth, job: &Job) {
        if auth.is_empty() {
            return;
        }
        let from = auth.from.clone();
        h.update(|j| j.log(tr!("Using {from}", from = from)));
        let youtube = login::is_youtube(&job.url) || job.req.page_url.as_deref().is_some_and(login::is_youtube);
        if !youtube {
            return;
        }
        let first = {
            let mut l = self.logins.lock().unwrap();
            let first = l.tell_once("youtube");
            if first {
                let _ = l.save(&self.paths.logins());
            }
            first
        };
        if first {
            self.emit(Event::Notice {
                key: "youtube_login".into(),
                title: tr!("Used your YouTube sign-in this time"),
                text: tr!("This video needs sign-in. Your sign-in is only used for age-restricted or members-only videos, or when YouTube asks you to confirm you're not a bot. Downloading a lot with your account may get it restricted by YouTube."),
            });
        }
    }

 // ------------------------------------------------------------------ 

    pub fn presets(&self) -> Vec<Preset> {
        self.presets.read().unwrap().clone()
    }
    pub fn preset(&self, name: &str) -> Option<Preset> {
        self.presets.read().unwrap().iter().find(|p| p.name == name).cloned()
    }
    pub fn set_presets(&self, v: Vec<Preset>) -> Result<()> {
        crate::presets::save(&self.paths.presets(), &v)?;
        *self.presets.write().unwrap() = v;
        Ok(())
    }

 // ------------------------------------------------------------------ 

    pub fn push_sniffed(&self, s: Sniffed) {
        let mut v = self.sniffed.lock().unwrap();
        v.retain(|x| x.url != s.url);
        v.insert(0, s.clone());
        v.truncate(50);
        drop(v);
        self.emit(Event::Sniffed { item: s });
    }
    pub fn sniffed(&self) -> Vec<Sniffed> {
        self.sniffed.lock().unwrap().clone()
    }
    pub fn take_sniffed(&self, url: &str) -> Option<Sniffed> {
        let mut v = self.sniffed.lock().unwrap();
        let i = v.iter().position(|s| s.url == url)?;
        Some(v.remove(i))
    }

 // ------------------------------------------------------------------ 

    fn queue_file(&self) -> PathBuf {
        self.paths.data.join("queue.json")
    }

 /// , ,. 
    fn persist_queue(&self) {
        if !self.owns_queue || self.restoring.load(Ordering::SeqCst) {
            return;
        }
        let jobs = self.jobs();
        let held = self.held.lock().unwrap().clone();
 // ; 30 , ""
        let done: Vec<_> = jobs.iter().filter(|j| j.state == JobState::Done).rev().take(30).collect();
        let v: Vec<serde_json::Value> = jobs
            .iter()
            .filter(|j| j.state.is_active() || j.state == JobState::Failed)
            .chain(done.into_iter().rev())
 // ( cookies, Cookie ) queue.json
            .map(|j| {
                let mut x = serde_json::json!({"req": j.req.without_secrets(), "title": j.title, "pri": j.pri, "err": j.err, "job": j});
                if held.contains(&j.id) {
                    x["held"] = true.into();
                }
                x
            })
            .collect();
        let _ = std::fs::write(self.queue_file(), serde_json::to_vec(&v).unwrap_or_default());
    }

 ///. `add` : `add` " / ", 
 /// , ()"" queue.json ,. 
 /// `persist_queue` , (, queue.json ). 
 /// (open_with), 
    fn restore_queue(&self) {
        self.restoring.store(true, Ordering::SeqCst);
        self.restore_queue_inner();
        self.restoring.store(false, Ordering::SeqCst);
        self.persist_queue();
    }

    fn restore_queue_inner(&self) {
        let Ok(b) = std::fs::read(self.queue_file()) else { return };
        let Ok(v) = serde_json::from_slice::<Vec<serde_json::Value>>(&b) else { return };
        for x in v {
            let Ok(mut req) = serde_json::from_value::<AddRequest>(x["req"].clone()) else { continue };
            req.from_sniff = true;
            if let Ok(j) = self.add(req) {
                let title = x["title"].as_str().map(str::to_string);
                let saved = &x["job"];
 // ""(hold_for_update): , "", 
 // ("", ); release_held 
                let held = x["held"].as_bool() == Some(true);
                let st = saved["state"].as_str().unwrap_or("");
                self.handle(j.id).update(|j| {
                    j.boost = false;
                    if let Some(t) = title {
 j.untitled = saved["untitled"].as_bool().unwrap_or_else(|| t.contains("Reading"));
                        j.title = t;
                    }
 // ()
                    let saved_log: Vec<crate::model::LogLine> = saved["log"]
                        .as_array()
                        .map(|a| {
                            a.iter()
                                .map(|l| {
                                    let lv = match l[2].as_str() {
                                        Some("warn") => "warn",
                                        Some("err") => "err",
                                        _ => "",
                                    };
                                    crate::model::LogLine(l[0].as_i64().unwrap_or(0), l[1].as_str().unwrap_or("").to_string(), lv)
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    if !saved_log.is_empty() {
                        j.log = saved_log;
                    }
                    if st == "done" || st == "failed" {
 // , 
                        let s = |k: &str| saved[k].as_str().map(str::to_string);
                        j.state = if st == "done" { JobState::Done } else { JobState::Failed };
                        j.phase = serde_json::from_value(saved["phase"].clone()).unwrap_or(Phase::Done);
                        j.size = saved["size"].as_f64().unwrap_or(0.0);
                        j.got = saved["got"].as_f64().unwrap_or(0.0);
                        j.fmt = s("fmt").unwrap_or_default();
                        j.dur = s("dur").unwrap_or_default();
                        j.thumb = s("thumb");
                        j.when = s("when");
                        j.err = s("err");
                        j.audio = saved["audio"].as_bool().unwrap_or(false);
                        j.path = s("path").map(PathBuf::from);
                        j.asset_id = saved["assetId"].as_i64();
                        j.done_at = saved["doneAt"].as_i64();
                        j.fail = serde_json::from_value(saved["fail"].clone()).ok();
                        j.needs_login = j.fail.as_ref().is_some_and(|f: &crate::errors::Failure| matches!(f.code, crate::errors::ErrorCode::NeedLogin | crate::errors::ErrorCode::NeedVerify));
                        j.retry_at = saved["retryAt"].as_i64();
                        j.playlist = serde_json::from_value(saved["playlist"].clone()).ok();
                    } else if let Some(rec) = serde_json::from_value::<Rec>(saved["rec"].clone()).ok().filter(|r| r.raw.is_some()) {
 // (): , (recover_recording)
                        let raw = rec.raw.clone().unwrap_or_default();
                        let until = last_write(&raw).unwrap_or_else(now_ms);
                        j.state = JobState::Queue;
                        j.phase = Phase::Merge;
                        j.live = true;
                        j.fmt = saved["fmt"].as_str().unwrap_or_default().to_string();
                        j.thumb = saved["thumb"].as_str().map(str::to_string);
                        j.got = saved["got"].as_f64().unwrap_or(0.0);
                        j.rec = Some(Rec { until: Some(rec.until.unwrap_or(until)), stopping: true, interrupted: true, ..rec });
                        j.log(tr!("NexusVL quit while recording this live stream. Processing what was recorded"));
                    } else if saved["choose"].as_bool() == Some(true) {
 // : , 
                        j.state = JobState::Pause;
                        j.phase = Phase::Probe;
                        j.choose = true;
                        j.entries = serde_json::from_value(saved["entries"].clone()).unwrap_or_default();
                        j.thumb = saved["thumb"].as_str().map(str::to_string);
                    } else if st != "pause" && saved["phase"].as_str().unwrap_or("probe") == "probe" {
 // : , ,. 
 // : phase probe, state 
                        j.state = JobState::Queue;
                        j.log(tr!("NexusVL reopened. Continuing to get video info"));
                    } else {
                        j.state = JobState::Pause;
 // (aria2 ): , , 
 // (: , )
                        j.path = saved["path"].as_str().map(PathBuf::from).filter(|p| p.exists());
 // (): path , (cleanup_partial)
                        j.asset_id = saved["assetId"].as_i64();
                        if !held {
                            j.log(tr!("NexusVL reopened and restored this download. Click “Resume” to continue"));
                        }
                    }
                });
 // ()
                if held && self.job(j.id).is_some_and(|j| j.state == JobState::Pause) {
                    self.held.lock().unwrap().insert(j.id);
                    self.restored.lock().unwrap().insert(j.id);
                }
            }
        }
    }
}

/// yt-dlp , `--load-info-json`.. 
pub(crate) fn info_json_path(paths: &Paths, url: &str, item: Option<u32>) -> PathBuf {
    let key = match item {
        Some(n) => crate::util::url_key(&format!("{url}#item={n}")),
        None => crate::util::url_key(url),
    };
    paths.work.join(format!("{key}.info.json"))
}

/// "12 34 ""1 5 ""45 "()
pub(crate) fn long_dur(s: f64) -> String {
    let s = s.max(0.0).round() as u64;
    if s >= 3600 {
        tr!("{h} hr {m} min", h = s / 3600, m = s % 3600 / 60)
    } else if s >= 60 {
        tr!("{m} min {s} sec", m = s / 60, s = s % 60)
    } else {
        tr!("{n} seconds", n = s)
    }
}

/// : ("10 ""3 ""1 30 "), `long_dur`("45 ")
pub(crate) fn limit_label(s: u64) -> String {
    if s < 60 || s % 60 != 0 {
        return long_dur(s as f64);
    }
    let m = s / 60;
    match (m / 60, m % 60) {
        (0, m) => tr!("{n} minutes", n = m),
        (h, 0) => tr!("{n} hours", n = h),
        (h, m) => tr!("{h} hr {m} min", h = h, m = m),
    }
}

/// ()(): , NexusVL 
fn last_write(p: &Path) -> Option<i64> {
    let m = std::fs::metadata(p).ok()?;
    let t = if m.is_dir() {
        std::fs::read_dir(p).ok()?.flatten().filter_map(|e| e.metadata().ok()?.modified().ok()).max()?
    } else {
        m.modified().ok()?
    };
    Some(t.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64)
}

/// yt-dlp (, )
fn remove_tmp(j: &Job) {
    if let Some(t) = &j.tmp {
        let _ = std::fs::remove_dir_all(t);
        if let Some(parent) = t.parent() {
            let _ = std::fs::remove_dir(parent);
        }
    }
}

/// (, HTML.mp4, FIXES 8 )
fn not_media(raw: &str) -> crate::errors::Failure {
    crate::errors::Failure::new(crate::errors::ErrorCode::NoMedia, tr!("The downloaded file isn't video or audio (it may be a web page), so it wasn't saved"), raw)
}

/// : , (, 0), 
fn usable(p: &crate::ffmpeg::Probe) -> bool {
    match p.kind.as_str() {
        "video" | "image" => p.width.unwrap_or(0) > 0 && p.height.unwrap_or(0) > 0,
        "audio" => p.has_audio,
        _ => false,
    }
}

/// : , , (, TV, VIP ). 
/// : 60%, 30 (; ). , , 
fn preview_after(job: &Job, p: &crate::ffmpeg::Probe) -> Option<crate::errors::Failure> {
    if job.eng != Engine::YtDlp || job.req.record_live || job.req.raw_args.as_ref().is_some_and(|a| !a.is_empty()) {
        return None;
    }
    let meta = job.meta.as_ref()?;
    if meta.live_status.as_deref().is_some_and(|s| s != "not_live") {
        return None;
    }
    let want = meta.duration.filter(|d| *d >= 60.0)?;
    let got = p.duration.filter(|d| *d > 0.0)?;
    (got < want * 0.6 && want - got >= 30.0).then(|| ytdlp::preview_failure(&job.url, Some(got), p.kind == "audio", format!("downloaded file is {got:.1}s, the page says {want:.0}s")))
}

/// : , ; (15 , 45 ). 
pub(crate) fn fail_job(j: &mut Job, mut f: crate::errors::Failure) {
 // ("TV"); 
    if f.site.is_none() {
        f.site = crate::errors::site_name(&j.url).or_else(|| j.req.page_url.as_deref().and_then(crate::errors::site_name)).map(str::to_string);
    }
    let msg = f.message.clone();
    j.state = JobState::Failed;
    j.boost = false;
    j.speed = 0.0;
    j.err = Some(msg.clone());
    j.error(tr!("Download didn't finish: {reason}", reason = msg));
    if !f.raw.is_empty() && f.raw != msg {
        let raw: String = f.raw.lines().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n");
        j.log(tr!("Original error: {raw}", raw = raw));
    }
    j.retry_at = None;
 // / : YouTube 
    if matches!(f.code, crate::errors::ErrorCode::NeedLogin | crate::errors::ErrorCode::NeedVerify) {
        j.needs_login = true;
    }
    if f.code == crate::errors::ErrorCode::RateLimited && j.auto_retries < 2 {
        let mins = if j.auto_retries == 0 { 15 } else { 45 };
        j.retry_at = Some(now_ms() + mins * 60_000);
        j.log(tr!("Retrying automatically in {n} minutes", n = mins));
    }
    j.fail = Some(f);
}

/// : YouTube / / blender.org...
pub fn site_label(url: &str, page: Option<&str>, extractor: Option<&str>) -> String {
    let pick = page.unwrap_or(url);
    if let Some(d) = detect::detect(pick) {
        if let Some(p) = d.plat {
            return match p {
                "youtube" => "YouTube",
 "bilibili" => "Bilibili",
 "tiktok" => if d.host.contains("douyin") { "Douyin" } else { "TikTok" },
                "x" => "X",
                "instagram" => "Instagram",
                _ => p,
            }
            .to_string();
        }
        let parts: Vec<&str> = d.host.split('.').collect();
        if d.host.parse::<std::net::IpAddr>().is_err() && parts.len() >= 2 {
            return parts[parts.len() - 2..].join(".");
        }
        return d.host;
    }
    extractor.unwrap_or("").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sites() {
        assert_eq!(site_label("https://www.youtube.com/watch?v=1", None, None), "YouTube");
        assert_eq!(site_label("https://download.blender.org/a.mp4", None, None), "blender.org");
 assert_eq!(site_label("https://cdn.x.com/a.m3u8", Some("https://www.bilibili.com/video/1"), None), "Bilibili");
    }

    struct FakeStore(Vec<login::Cookie>);
    impl login::Store for FakeStore {
        fn cookies(&self, domains: Vec<String>) -> futures_util::future::BoxFuture<'static, Result<Vec<login::Cookie>>> {
            let v: Vec<login::Cookie> = self.0.iter().filter(|c| domains.iter().any(|d| c.related_to(d))).cloned().collect();
            Box::pin(async move { Ok(v) })
        }
    }

    fn ck(name: &str, value: &str, domain: &str) -> login::Cookie {
        login::Cookie { name: name.into(), value: value.into(), domain: domain.into(), path: "/".into(), secure: true, http_only: true, host_only: false, expires: None }
    }

 /// (Core ), queue.json cookie, , 
    #[tokio::test]
    async fn login_state_for_jobs() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::portable(dir.path());
        paths.ensure().unwrap();
        let core = Core::open(Options { paths: paths.clone(), sidecar_dir: None, restore: true }).await.unwrap();
 // yt-dlp()
        core.patch_settings(&serde_json::json!({"ytdlpPath": "/nonexistent/nexusvl-test/yt-dlp", "aria2Path": "/nonexistent/nexusvl-test/aria2c"})).unwrap();
        core.set_login_store(Arc::new(FakeStore(vec![ck("SESSDATA", "sess-123456", ".bilibili.com"), ck("SAPISID", "yt-123456", ".youtube.com"), ck("SID", "google-123456", ".google.com")])));
        let add = |url: &str| {
            let j = core.add(AddRequest { url: url.into(), ..Default::default() }).unwrap();
            core.act(j.id, JobAction::Pause).unwrap();
            core.job(j.id).unwrap()
        };
        let bili = add("https://www.bilibili.com/video/BV121yjzQEWf");
 assert!(core.auth_for(&bili, false).await.is_empty(), " NexusVL : ");
        core.login_mark("bilibili", login::How::Login, Some(1));
        let a = core.auth_for(&bili, false).await;
        assert_eq!(a.cookies.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), vec!["SESSDATA"]);
        // login_user_agent() is platform-dependent: Safari's on macOS/Linux, Edge/WebView2's on Windows
        let ua = a.user_agent.as_deref().unwrap_or_default();
        assert!(ua.contains(if cfg!(windows) { "Edg/" } else { "Safari/605.1.15" }), "{ua}");
 // YouTube , / ; Google cookie 
        let yt = add("https://www.youtube.com/watch?v=mC73amqYFpQ");
        core.login_mark("youtube", login::How::Login, Some(1));
        assert!(core.auth_for(&yt, false).await.is_empty());
        let a = core.auth_for(&yt, true).await;
        assert_eq!(a.cookies.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), vec!["SAPISID"]);
 // YouTube : 
        let mut rx = core.subscribe();
        core.note_auth(&core.handle(yt.id), &a, &yt);
        core.note_auth(&core.handle(yt.id), &a, &yt);
        let mut notices = 0;
        while let Ok(ev) = rx.try_recv() {
            if matches!(ev, Event::Notice { .. }) {
                notices += 1;
            }
        }
 assert_eq!(notices, 1, "The YouTube sign-in notice should appear only once");
 assert!(core.job(yt.id).unwrap().log.iter().any(|l| l.1.contains("signed in through NexusVL") && !l.1.contains("yt-123456")));
 // cookies( Cookie): , queue.json
        let chrome_ua = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/142.0.0.0 Safari/537.36";
        let ext = core
            .add(AddRequest {
                url: "https://media.example.com/v.m3u8".into(),
                cookies: vec![ck("sid", "ext-secret-1", ".example.com")],
                headers: BTreeMap::from([("Cookie".to_string(), "tok=hdr-secret-2".to_string()), ("Referer".to_string(), "https://example.com/".to_string())]),
                user_agent: Some(chrome_ua.into()),
                origin: Some("extension".into()),
                ..Default::default()
            })
            .unwrap();
        core.act(ext.id, JobAction::Pause).unwrap();
        let ej = core.job(ext.id).unwrap();
 assert!(!ej.req.headers.keys().any(|k| k.eq_ignore_ascii_case("cookie")), "Cookie ()");
        let a = core.auth_for(&ej, false).await;
        assert_eq!(a.cookies.len(), 2);
        assert_eq!(a.user_agent.as_deref(), Some(chrome_ua));
 // Cookie ;.example.com 
        assert_eq!(a.jar().header_for("https://media.example.com/seg1.ts").as_deref(), Some("sid=ext-secret-1; tok=hdr-secret-2"));
        assert_eq!(a.jar().header_for("https://cdn.example.com/seg1.ts").as_deref(), Some("sid=ext-secret-1"));
        let q = std::fs::read_to_string(paths.data.join("queue.json")).unwrap();
        assert!(q.contains("media.example.com") && !q.contains("ext-secret-1") && !q.contains("hdr-secret-2"), "{q}");
 // (, , AI JSON)
        let v = serde_json::to_string(&ej).unwrap();
        assert!(!v.contains("ext-secret-1") && !v.contains("hdr-secret-2"));
 // : , need_login / need_verify, 
        core.handle(yt.id).update(|j| fail_job(j, crate::errors::classify("ERROR: [youtube] mC73amqYFpQ: Sign in to confirm your age. This video may be inappropriate for some users.", &j.url)));
        core.handle(bili.id).update(|j| fail_job(j, crate::errors::classify("ERROR: [BiliBili] 1: Unable to download webpage: HTTP Error 500", &j.url)));
        assert_eq!(core.login_waiting("youtube"), vec![yt.id]);
 assert!(core.login_waiting("bilibili").is_empty(), "A non-login failure should not wait for sign-in");
        assert!(core.job(yt.id).unwrap().needs_login);
 // : , YouTube 
        assert_eq!(core.login_retry(&[yt.id]), 1);
        let j = core.job(yt.id).unwrap();
        assert!(j.state != JobState::Failed && j.needs_login);
        for id in [yt.id, bili.id, ext.id] {
            core.act(id, JobAction::Remove).unwrap();
        }
 // ()
        assert!(core.login_forget("bilibili"));
        assert!(core.auth_for(&bili, false).await.is_empty());
        assert!(login::Logins::load(&paths.logins()).get("bilibili").is_none());
    }

 /// FIXES 7, 8 : 
    #[test]
    fn checks_before_ingest() {
        use crate::ffmpeg::Probe;
 // giphy-1d28e6 ffprobe ; Commons.jpg 0×0
        assert!(!usable(&Probe { kind: "image".into(), width: Some(0), height: Some(0), ..Default::default() }));
        assert!(!usable(&Probe { kind: "other".into(), ..Default::default() }));
        assert!(usable(&Probe { kind: "image".into(), width: Some(800), height: Some(600), ..Default::default() }));
        assert!(usable(&Probe { kind: "video".into(), width: Some(1280), height: Some(720), duration: Some(10.0), ..Default::default() }));
        assert!(usable(&Probe { kind: "audio".into(), has_audio: true, duration: Some(30.0), ..Default::default() }));
        assert_eq!(not_media("x").code, crate::errors::ErrorCode::NoMedia);
 // mgtv-55e8de: 80 , 5 
 let mut j = Job { id: 1, title: "2026".into(), src: String::new(), url: "https://www.mgtv.com/b/899395/24812225.html".into(), plat: None, eng: Engine::YtDlp, fmt: String::new(), dur: String::new(), thumb: None, audio: false, size: 0.0, got: 0.0, speed: 0.0, state: JobState::Run, phase: Phase::Dl, pri: 0, boost: false, err: None, fail: None, choose: false, entries: vec![], playlist: None, retry_at: None, auto_retries: 0, probe_args: vec![], needs_login: false, live: false, rec: None, when: None, untitled: false, probe_at: None, from: None, done_at: None, log: vec![], segs: vec![], tries: vec![], vars: vec![], v_idx: 0, pick_until: None, merge: 0.0, path: None, asset_id: None, tmp: None, req: AddRequest::default(), meta: Some(crate::engine::MediaInfo { duration: Some(4849.0),..Default::default() }) };
        let got = Probe { kind: "video".into(), width: Some(1280), height: Some(720), duration: Some(300.0), ..Default::default() };
        let f = preview_after(&j, &got).unwrap();
 assert_eq!((f.code, f.message.as_str()), (crate::errors::ErrorCode::NeedLogin, "This is members-only content. Without signing in, you only get a preview clip of 5 minutes. For the full version, sign in to a Mango TV account with a membership"));
 // ; , 
        assert!(preview_after(&j, &Probe { duration: Some(4700.0), ..got.clone() }).is_none());
        j.meta.as_mut().unwrap().live_status = Some("was_live".into());
        assert!(preview_after(&j, &got).is_none());
        j.meta.as_mut().unwrap().live_status = None;
        j.req.record_live = true;
        assert!(preview_after(&j, &got).is_none());
    }

 /// FIXES 15 : yt-dlp , yt-dlp ( ffmpeg)
    #[tokio::test]
    async fn pause_kills_ytdlp_children() {
        use crate::tools::testkit;
        let dir = tempfile::tempdir().unwrap();
        let pidf = dir.path().join("child.pid");
        let info = r#"{"id":"x","title":"t","duration":100,"ext":"mp4","width":640,"height":360,"formats":[{"format_id":"18","url":"https://example.invalid/x.mp4","ext":"mp4","vcodec":"avc1","acodec":"mp4a","width":640,"height":360}]}"#;
        let fake = testkit::fake(
            dir.path(),
            "yt-dlp",
            &format!("for a; do if [ \"$a\" = \"-J\" ]; then echo '{info}'; exit 0; fi; done\n{}", testkit::sh_wait_child(&pidf)),
            &format!("if ($args -contains '-J') {{ Write-Output '{info}'; exit 0 }}\n{}", testkit::ps_wait_child(&pidf)),
        );
        let paths = Paths::portable(&dir.path().join("home"));
        paths.ensure().unwrap();
        let core = Core::open(Options { paths, sidecar_dir: None, restore: false }).await.unwrap();
        core.patch_settings(&serde_json::json!({"ytdlpPath": fake.display().to_string(), "ffmpegPath": "/nonexistent/nexusvl-test/ffmpeg", "proxyMode": "none"})).unwrap();
        let j = core.add(AddRequest { url: "https://example.com/watch/1".into(), ..Default::default() }).unwrap();
        let pids = testkit::read_pids(&pidf).await;
        core.act(j.id, JobAction::Pause).unwrap();
        for p in pids {
 assert!(testkit::gone(p).await, " yt-dlp {p} ");
        }
        assert_eq!(core.job(j.id).unwrap().state, JobState::Pause);
    }

 /// FIXES 17 : YouTube 403(youtube-4c4598 2 ), , , 
    #[cfg(unix)]
    #[tokio::test]
    async fn youtube_403_retries_with_other_clients() {
        let dir = tempfile::tempdir().unwrap();
        let calls = dir.path().join("calls.txt");
        let out = dir.path().join("out");
        let file = out.join("zoo.mp4");
        let fake = dir.path().join("yt-dlp");
        let info = r#"{"id":"jNQXAC9IVRw","title":"Me at the zoo","duration":19,"ext":"mp4","extractor_key":"Youtube","width":320,"height":240,"formats":[{"format_id":"18","url":"https://rr1.googlevideo.com/videoplayback","ext":"mp4","vcodec":"avc1","acodec":"mp4a","width":320,"height":240}]}"#;
 // yt-dlp: ; player_client 403, ""
        crate::tools::testkit::write_script(
            &fake,
            &format!(
                "#!/bin/sh\necho \"$*\" >> '{c}'\nfor a; do if [ \"$a\" = \"-J\" ]; then echo '{info}'; exit 0; fi; done\ncase \"$*\" in\n  *player_client=*) printf x > '{f}'; echo 'CAPTAE|F|{f}'; exit 0;;\nesac\necho 'ERROR: unable to download video data: HTTP Error 403: Forbidden' >&2\nexit 1\n",
                c = calls.display(),
                f = file.display()
            ),
        );
        let paths = Paths::portable(&dir.path().join("home"));
        paths.ensure().unwrap();
        let core = Core::open(Options { paths, sidecar_dir: None, restore: false }).await.unwrap();
        core.patch_settings(&serde_json::json!({"ytdlpPath": fake.display().to_string(), "ffmpegPath": "/nonexistent/nexusvl-test/ffmpeg", "proxyMode": "none", "ytdlpUseAria2": false})).unwrap();
        let j = core.add(AddRequest { url: "https://www.youtube.com/watch?v=jNQXAC9IVRw".into(), output_dir: Some(out.clone()), ..Default::default() }).unwrap();
 let done = tokio::time::timeout(std::time::Duration::from_secs(30), core.wait(j.id)).await.expect(" 30 ").unwrap();
        assert_eq!(done.state, JobState::Done, "{:?}", done.fail);
 assert!(done.log.iter().any(|l| l.1.contains("other clients")), "The log should mention the client retry");
        let calls = std::fs::read_to_string(&calls).unwrap();
        let lines: Vec<&str> = calls.lines().collect();
 // → (403)→ → 
        assert_eq!(lines.len(), 4, "{calls}");
        assert!(lines[0].contains("-J") && !lines[0].contains("player_client"));
        assert!(!lines[1].contains("-J") && !lines[1].contains("player_client"));
        assert!(lines[2].contains("-J") && lines[2].contains("player_client"));
        assert!(!lines[3].contains("-J") && lines[3].contains("player_client"));
        assert!(file.exists());
    }

 /// "": , ,. 
 /// (Devin Linux D5: caf2129 , , )
    #[tokio::test]
    async fn held_for_update_follows_jobs_across_restart() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::portable(dir.path());
        paths.ensure().unwrap();
        std::fs::write(paths.settings(), br#"{"autoUpdate": false, "ytdlpPath": "/nonexistent/nexusvl-test/yt-dlp", "aria2Path": "/nonexistent/nexusvl-test/aria2c"}"#).unwrap();
        let saved = serde_json::json!([
 {"req": {"url": "https://example.invalid/a.mp4"}, "title": "Downloading", "job": {"state": "run", "phase": "dl", "log": []}},
 {"req": {"url": "https://example.invalid/b"}, "title": "Queued", "job": {"state": "pause", "phase": "probe", "log": []}},
 {"req": {"url": "https://example.invalid/c.mp4"}, "title": "Paused by the user", "job": {"state": "pause", "phase": "dl", "log": []}}
        ]);
        std::fs::write(paths.data.join("queue.json"), serde_json::to_vec(&saved).unwrap()).unwrap();
        // The scheduler only runs once this test yields: everything below is a synchronous call, so no job ever starts
        let core = Core::open(Options { paths: paths.clone(), sidecar_dir: None, restore: true }).await.unwrap();
        let by = |c: &Core, t: &str| c.jobs().into_iter().find(|j| j.title == t).unwrap();
        core.act(by(&core, "Downloading").id, JobAction::Resume).unwrap();
        core.act(by(&core, "Queued").id, JobAction::Resume).unwrap();
        assert_eq!(core.hold_for_update(), 2, "the downloading and queued jobs stop; the user-paused one doesn't count");
        for t in ["Downloading", "Queued", "Paused by the user"] {
            assert_eq!(by(&core, t).state, JobState::Pause);
        }
        let q: Vec<serde_json::Value> = serde_json::from_slice(&std::fs::read(paths.data.join("queue.json")).unwrap()).unwrap();
        let held: Vec<&str> = q.iter().filter(|x| x["held"] == true).filter_map(|x| x["title"].as_str()).collect();
        assert_eq!(held.len(), 2);
        assert!(held.contains(&"Downloading") && held.contains(&"Queued"));

        // The new version opens: one more finished job in front, so all the ids shift
        let dir2 = tempfile::tempdir().unwrap();
        let p2 = Paths::portable(dir2.path());
        p2.ensure().unwrap();
        std::fs::copy(paths.settings(), p2.settings()).unwrap();
        let mut q2 = vec![serde_json::json!({"req": {"url": "https://example.invalid/done.mp4"}, "title": "Finished", "job": {"state": "done", "phase": "done", "log": []}})];
        q2.extend(q);
        std::fs::write(p2.data.join("queue.json"), serde_json::to_vec(&q2).unwrap()).unwrap();
        let core2 = Core::open(Options { paths: p2.clone(), sidecar_dir: None, restore: true }).await.unwrap();
        assert_ne!(by(&core2, "Downloading").id, by(&core, "Downloading").id, "the id changed");
        // The last log line: a held job still says "paused until the new version opens" (restore doesn't
        // write the "tap resume" line, since resuming is what happens next, and the two would contradict each other)
        let last = |c: &Core, t: &str| by(c, t).log.last().map(|l| l.1.clone()).unwrap_or_default();
        let restore_line = tr!("NexusVL reopened and restored this download. Click “Resume” to continue");
        let hold_line = tr!("Paused to relaunch NexusVL for the update. It continues once the new version opens");
        assert_eq!(last(&core2, "Downloading"), hold_line);
        assert_eq!(last(&core2, "Paused by the user"), restore_line, "a job without a held marker is written the usual way");
        let resumed = core2.release_held(true);
        assert_eq!(resumed.len(), 2);
        assert_eq!(last(&core2, "Downloading"), tr!("Resumed§task record"));
        assert_eq!(by(&core2, "Downloading").state, JobState::Queue);
        assert_eq!(by(&core2, "Queued").state, JobState::Queue);
        assert_eq!(by(&core2, "Paused by the user").state, JobState::Pause, "a job the user paused stays paused");
        assert!(core2.release_held(true).is_empty(), "the marker is used only once");
        let q3: Vec<serde_json::Value> = serde_json::from_slice(&std::fs::read(p2.data.join("queue.json")).unwrap()).unwrap();
        assert!(q3.iter().all(|x| x.get("held").is_none()), "after continuing there is no marker left in queue.json");

 // (): , 
        let dir3 = tempfile::tempdir().unwrap();
        let p3 = Paths::portable(dir3.path());
        p3.ensure().unwrap();
        std::fs::copy(paths.settings(), p3.settings()).unwrap();
        std::fs::write(p3.data.join("queue.json"), serde_json::to_vec(&q2).unwrap()).unwrap();
        let core3 = Core::open(Options { paths: p3.clone(), sidecar_dir: None, restore: true }).await.unwrap();
        assert!(core3.release_held(false).is_empty());
        assert_eq!(by(&core3, "Downloading").state, JobState::Pause);
        assert_eq!(last(&core3, "Downloading"), restore_line, "a job paused the usual way gets its “tap resume to continue” hint back");
    }

    #[tokio::test]
    async fn restore_after_quit() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::portable(dir.path());
        paths.ensure().unwrap();
 // : , , , ; 
 // (, phase probe): , ()
        let saved = serde_json::json!([
 {"req": {"url": "https://example.invalid/a"}, "title": "Reading info", "job": {"state": "run", "phase": "probe", "log": []}},
 {"req": {"url": "https://example.invalid/b.mp4"}, "title": "Downloading", "job": {"state": "run", "phase": "dl", "log": []}},
 {"req": {"url": "https://example.invalid/p.mp4"}, "title": "Paused after restore", "job": {"state": "pause", "phase": "probe", "log": []}},
 {"req": {"url": "https://x.com/a/status/1"}, "title": "Two videos", "job": {"state": "pause", "phase": "probe", "choose": true, "log": [],
                "entries": [{"id": "1", "title": "#1", "dur": 3.0, "thumb": null, "url": "https://x.com/a/status/1", "n": 1, "item": 1}]}},
 {"req": {"url": "https://vimeo.com/1"}, "title": "Failed", "job": {"state": "failed", "phase": "probe", "err": "Your network blocked the connection. Check your proxy settings", "log": [],
 "fail": {"code": "blocked", "message": "Your network blocked the connection. Check your proxy settings", "raw": "certificate verify failed", "action": "retry", "next": "Check your proxy settings"}}}
        ]);
        std::fs::write(paths.data.join("queue.json"), serde_json::to_vec(&saved).unwrap()).unwrap();
 // , 
        let core = Core::open(Options { paths: paths.clone(), sidecar_dir: None, restore: true }).await.unwrap();
        let jobs = core.jobs();
        let by = |t: &str| jobs.iter().find(|j| j.title == t).cloned().unwrap();
 assert_eq!(by("Reading info").state, JobState::Queue, "Info lookup restarts after reopening");
 assert_eq!(by("Downloading").state, JobState::Pause, "An active download is restored paused");
 assert_eq!(by("Paused after restore").state, JobState::Pause, "A previously paused job stays paused");
 let c = by("Two videos");
        assert!(c.choose && c.state == JobState::Pause && c.entries.len() == 1);
 let f = by("Failed");
        assert_eq!((f.state, f.fail.as_ref().map(|x| x.code)), (JobState::Failed, Some(crate::errors::ErrorCode::Blocked)));
        let v = serde_json::to_value(&f).unwrap();
 assert_eq!((v["err"].as_str(), v["fail"]["action"].as_str()), (Some("Your network blocked the connection. Check your proxy settings"), Some("retry")));
        drop(core);

 // , (), : yt-dlp ()
        let dir3 = tempfile::tempdir().unwrap();
        let p3 = Paths::portable(dir3.path());
        p3.ensure().unwrap();
        std::fs::write(p3.settings(), br#"{"autoUpdate": false, "ytdlpPath": "/nonexistent/nexusvl-test/yt-dlp", "aria2Path": "/nonexistent/nexusvl-test/aria2c"}"#).unwrap();
        let half = p3.movies.join("half.mp4");
        std::fs::create_dir_all(&p3.movies).unwrap();
        std::fs::write(&half, b"partial").unwrap();
        std::fs::write(p3.movies.join("half.mp4.aria2"), b"ctl").unwrap();
        let page = "https://example.invalid/watch/9";
        let ytmp = crate::engine::ytdlp::temp_dir(&p3.movies, page, None);
        std::fs::create_dir_all(&ytmp).unwrap();
        std::fs::write(ytmp.join("x.mp4.part"), b"partial").unwrap();
 // , , : , 
        let kept = p3.movies.join("kept.mp4");
        std::fs::write(&kept, b"in library").unwrap();
        let saved = serde_json::json!([
 {"req": {"url": "https://example.invalid/half.mp4"}, "title": "Partial direct download", "job": {"state": "run", "phase": "dl", "path": half, "size": 10.0, "got": 4.0, "log": []}},
 {"req": {"url": page}, "title": "Partial webpage download", "job": {"state": "run", "phase": "dl", "log": []}},
 {"req": {"url": "https://example.invalid/kept.mp4"}, "title": "Preset in progress", "job": {"state": "run", "phase": "post", "path": kept, "assetId": 1, "log": []}}
        ]);
        std::fs::write(p3.data.join("queue.json"), serde_json::to_vec(&saved).unwrap()).unwrap();
        let core = Core::open(Options { paths: p3.clone(), sidecar_dir: None, restore: true }).await.unwrap();
        let by = |t: &str| core.jobs().into_iter().find(|j| j.title == t).unwrap();
 let a = by("Partial direct download");
        assert_eq!((a.state, a.path.as_deref()), (JobState::Pause, Some(half.as_path())));
        core.act(a.id, JobAction::Cancel).unwrap();
 core.act(by("Partial webpage download").id, JobAction::Cancel).unwrap();
 assert!(!half.exists() && !p3.movies.join("half.mp4.aria2").exists(), "The partial direct download and aria2 marker should be removed");
 assert!(!ytmp.exists() && !p3.movies.join(".nexusvl-tmp").exists(), "yt-dlp ");
 let k = by("Preset in progress");
 assert_eq!(k.asset_id, Some(1), "The restored job should keep its library asset id");
        core.act(k.id, JobAction::Cancel).unwrap();
 assert!(kept.exists(), ", ");

 // , MCP Core() queue.json
        let dir2 = tempfile::tempdir().unwrap();
        let p2 = Paths::portable(dir2.path());
        p2.ensure().unwrap();
        std::fs::write(p2.data.join("queue.json"), b"[]").unwrap();
        let tmp = Core::open(Options { paths: p2.clone(), sidecar_dir: None, restore: false }).await.unwrap();
        tmp.add(AddRequest { url: "https://example.invalid/c.mp4".into(), ..Default::default() }).unwrap();
        assert_eq!(std::fs::read(p2.data.join("queue.json")).unwrap(), b"[]");
    }

 /// : , yt-dlp (, ); 
 /// (, ); 
    #[tokio::test]
    async fn remove_failed_cleans_partial() {
        let dir = tempfile::tempdir().unwrap();
        let p = Paths::portable(dir.path());
        p.ensure().unwrap();
        std::fs::write(p.settings(), br#"{"autoUpdate": false, "ytdlpPath": "/nonexistent/nexusvl-test/yt-dlp", "aria2Path": "/nonexistent/nexusvl-test/aria2c"}"#).unwrap();
        std::fs::create_dir_all(&p.movies).unwrap();
        let half = p.movies.join("half.mp4");
        std::fs::write(&half, b"partial").unwrap();
        std::fs::write(p.movies.join("half.mp4.aria2"), b"ctl").unwrap();
        let page = "https://example.invalid/watch/9";
        let ytmp = crate::engine::ytdlp::temp_dir(&p.movies, page, None);
        std::fs::create_dir_all(&ytmp).unwrap();
        std::fs::write(ytmp.join("x.mp4.part"), b"partial").unwrap();
        let done = p.movies.join("done.mp4");
        std::fs::write(&done, b"in library").unwrap();
        let fail = serde_json::json!({"code": "blocked", "message": "x", "raw": "", "action": "retry", "next": ""});
        let saved = serde_json::json!([
 {"req": {"url": "https://example.invalid/half.mp4"}, "title": "Direct download failed", "job": {"state": "failed", "phase": "dl", "path": half, "log": [], "fail": fail}},
 {"req": {"url": page}, "title": "Webpage download failed", "job": {"state": "failed", "phase": "dl", "log": [], "fail": fail}},
 {"req": {"url": page}, "title": "Another paused job for this page", "job": {"state": "pause", "phase": "dl", "log": []}},
 {"req": {"url": "https://example.invalid/done.mp4"}, "title": "Downloaded", "job": {"state": "done", "phase": "done", "path": done, "assetId": 1, "log": []}}
        ]);
        std::fs::write(p.data.join("queue.json"), serde_json::to_vec(&saved).unwrap()).unwrap();
        let core = Core::open(Options { paths: p.clone(), sidecar_dir: None, restore: true }).await.unwrap();
        let by = |t: &str| core.jobs().into_iter().find(|j| j.title == t).unwrap();
 assert_eq!(by("Direct download failed").state, JobState::Failed);
 core.act(by("Direct download failed").id, JobAction::Remove).unwrap();
 assert!(!half.exists() && !p.movies.join("half.mp4.aria2").exists(), "Removing a failed direct download should delete its partial file");
 core.act(by("Webpage download failed").id, JobAction::Remove).unwrap();
 assert!(ytmp.exists(), "Keep the temp directory while another job uses the same URL");
 core.act(by("Downloaded").id, JobAction::Remove).unwrap();
 assert!(done.exists(), "Removing a completed job should leave its library file");
 core.act(by("Another paused job for this page").id, JobAction::Remove).unwrap();
 assert!(!ytmp.exists() && !p.movies.join(".nexusvl-tmp").exists(), ": ");
    }

 // ------------------------------------------------------------------ ""()

 /// yt-dlp: ""; live.mp4.part ,. 
 /// `on_int` SIGINT (shell trap)
    #[cfg(unix)]
    fn fake_live_ytdlp(dir: &Path, on_int: &str) -> (PathBuf, PathBuf) {
        let pidf = dir.join("ytdlp.pid");
        let fake = dir.join("yt-dlp");
 let info = r#"{"id":"live1","title":"Live test","live_status":"is_live","is_live":true,"ext":"mp4","protocol":"m3u8_native","url":"https://example.invalid/live.m3u8","formats":[{"format_id":"hls-1","url":"https://example.invalid/live.m3u8","ext":"mp4","protocol":"m3u8_native","vcodec":"avc1","acodec":"mp4a","width":640,"height":360}]}"#;
        let script = format!(
            "#!/bin/sh\nfor a; do if [ \"$a\" = \"-J\" ]; then echo '{info}'; exit 0; fi; done\nhome=\"\"; tmp=\"\"; prev=\"\"\nfor a; do\n  if [ \"$prev\" = \"-P\" ]; then case \"$a\" in temp:*) tmp=\"${{a#temp:}}\";; *) home=\"$a\";; esac; fi\n  prev=\"$a\"\ndone\nmkdir -p \"$tmp\"\necho $$ > '{pid}'\ntrap '{on_int}' INT\nwhile :; do printf '0123456789abcdef' >> \"$tmp/live.mp4.part\"; sleep 0.1; done\n",
            pid = pidf.display()
        );
        crate::tools::testkit::write_script(&fake, &script);
        (fake, pidf)
    }

 /// ( yt-dlp sh , trap SIGINT, unix )
    #[cfg(unix)]
    async fn until<F: Fn() -> bool>(secs: u64, f: F) -> bool {
        for _ in 0..secs * 20 {
            if f() {
                return true;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        false
    }

 /// "", ; yt-dlp ( SIGINT ), 
 /// , , 
    #[cfg(unix)]
    #[tokio::test]
    async fn stop_and_save_recording() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        let marker = dir.path().join("got-sigint");
        let on_int = format!("mv \"$tmp/live.mp4.part\" \"$home/live.mp4\"; echo int > \"{}\"; echo \"CAPTAE|F|$home/live.mp4\"; exit 0", marker.display());
        let (fake, _pidf) = fake_live_ytdlp(dir.path(), &on_int);
        let paths = Paths::portable(&dir.path().join("home"));
        paths.ensure().unwrap();
        let core = Core::open(Options { paths, sidecar_dir: None, restore: false }).await.unwrap();
        core.patch_settings(&serde_json::json!({"ytdlpPath": fake.display().to_string(), "ffmpegPath": "/nonexistent/nexusvl-test/ffmpeg", "proxyMode": "none", "ytdlpUseAria2": false})).unwrap();
        // Not a live-recording job: can't stop and save
        let plain = core.add(AddRequest { url: "https://example.invalid/plain.mp4".into(), ..Default::default() }).unwrap();
        core.act(plain.id, JobAction::Pause).unwrap();
        assert!(core.act(plain.id, JobAction::Stop).is_err(), "a job that isn't a live recording can't “stop and save”");
        let j = core.add(AddRequest { url: "https://example.com/live/1".into(), record_live: true, output_dir: Some(out.clone()), ..Default::default() }).unwrap();
 assert!(until(15, || core.job(j.id).is_some_and(|x| x.recording() && x.got > 0.0)).await, ": {:?}", core.job(j.id).map(|x| x.log));
        let rec = core.job(j.id).unwrap();
        assert!(rec.live && rec.size == 0.0 && rec.rec.as_ref().is_some_and(|r| r.since > 0 && r.raw.as_ref().is_some_and(|p| p.starts_with(&out))), "{:?}", rec.rec);
 assert!(core.act(j.id, JobAction::Pause).is_err(), "A live recording cannot be paused");
 assert!(core.act(j.id, JobAction::Toggle).is_err(), "()");
        core.pause_all();
 assert!(core.job(j.id).unwrap().recording(), "“pause all” doesn't touch a live recording");
        core.act(j.id, JobAction::Stop).unwrap();
 // "", (, )
        let s = core.job(j.id).unwrap();
        assert!(s.phase == Phase::Merge && s.rec.as_ref().is_some_and(|r| r.stopping && r.until.is_some()) && !s.recording(), "{:?}", s.rec);
 assert!(core.act(j.id, JobAction::Pause).is_err(), "A recording being saved cannot be paused");
        core.act(j.id, JobAction::Stop).unwrap();
 let done = tokio::time::timeout(std::time::Duration::from_secs(30), core.wait(j.id)).await.expect(" 30 ").unwrap();
        assert_eq!(done.state, JobState::Done, "{:?}", done.fail);
 assert!(marker.exists(), "yt-dlp SIGINT ");
        let path = done.path.clone().unwrap();
        assert_eq!(path, out.join("live.mp4"));
        assert!(path.exists() && std::fs::metadata(&path).unwrap().len() > 0);
        let a = core.lib.get(done.asset_id.unwrap()).unwrap().unwrap();
 assert_eq!(a.path, path, "The recording should be added to the library");
 // 2 : , ""
 assert!(a.live, " live");
 // (desktop feature); 
        #[cfg(feature = "desktop")]
        {
            let chk = crate::native_host::check(&core.lib, &core.paths, &crate::native_host::CheckReq { urls: vec!["https://example.com/live/1".into()], page_url: Some("https://example.com/live/1".into()) }).unwrap();
 assert_eq!(chk["found"], false, "A recorded live link should not count as downloaded");
        }
        let r = done.rec.clone().unwrap();
        assert!(r.until.is_some_and(|u| u >= r.since) && !r.stopping && !r.interrupted);
 assert!(done.log.iter().any(|l| l.1.contains("Recording stopped")) && done.log.iter().any(|l| l.1.starts_with("Recording saved")), "{:?}", done.log);
 assert!(!out.join(".nexusvl-tmp").exists(), "The temporary directory should be removed");
 // 
        assert!(core.act(j.id, JobAction::Stop).is_err());
    }

 /// 2 : (record_max_secs), "", ; 
    #[cfg(unix)]
    #[tokio::test]
    async fn full_recording_stops_itself() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        let on_int = "mv \"$tmp/live.mp4.part\" \"$home/live.mp4\"; echo \"CAPTAE|F|$home/live.mp4\"; exit 0";
        let (fake, _pidf) = fake_live_ytdlp(dir.path(), on_int);
        let paths = Paths::portable(&dir.path().join("home"));
        paths.ensure().unwrap();
        let core = Core::open(Options { paths, sidecar_dir: None, restore: false }).await.unwrap();
        core.patch_settings(&serde_json::json!({"ytdlpPath": fake.display().to_string(), "ffmpegPath": "/nonexistent/nexusvl-test/ffmpeg", "proxyMode": "none", "ytdlpUseAria2": false})).unwrap();
        let j = core.add(AddRequest { url: "https://example.com/live/2".into(), record_live: true, record_max_secs: Some(2), output_dir: Some(out.clone()), ..Default::default() }).unwrap();
 assert!(until(15, || core.job(j.id).is_some_and(|x| x.recording())).await, ": {:?}", core.job(j.id).map(|x| x.log));
        let rec = core.job(j.id).unwrap();
 assert_eq!(rec.rec.as_ref().and_then(|r| r.max), Some(2), "The maximum recording time should be available to the UI");
        assert_eq!(serde_json::to_value(&rec).unwrap()["rec"]["max"], 2);
 assert!(rec.log.iter().any(|l| l.1.contains("2 seconds")), "{:?}", rec.log);
 let done = tokio::time::timeout(std::time::Duration::from_secs(30), core.wait(j.id)).await.expect(", 30 ").unwrap();
        assert_eq!(done.state, JobState::Done, "{:?}", done.fail);
        let r = done.rec.clone().unwrap();
        let took = r.until.unwrap() - r.since;
 assert!(r.full && (2000..4000).contains(&took), " 2 (): {took}ms {r:?}");
 assert!(done.log.iter().any(|l| l.1.contains("Recorded the full 2 seconds")), "{:?}", done.log);
 assert!(done.path.as_ref().is_some_and(|p| p.exists()) && done.asset_id.is_some(), ", ");
 // AI 
        let v = crate::agent::job_result(&core, &done);
 assert!(v["recording"]["note"].as_str().is_some_and(|n| n.contains(" 2 ")), "{v}");
 assert_eq!(limit_label(600), "10 minutes");
 assert_eq!(limit_label(10800), "3 hours");
 assert_eq!(limit_label(5400), "1 hr 30 min");
 assert_eq!(limit_label(6), "6 seconds");
 assert_eq!(limit_label(90), "1 min 30 sec");
    }

 /// = : , , 
    #[cfg(unix)]
    #[tokio::test]
    async fn cancel_recording_deletes_it() {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("out");
        let (fake, pidf) = fake_live_ytdlp(dir.path(), "exit 1");
        let paths = Paths::portable(&dir.path().join("home"));
        paths.ensure().unwrap();
        let core = Core::open(Options { paths, sidecar_dir: None, restore: false }).await.unwrap();
        core.patch_settings(&serde_json::json!({"ytdlpPath": fake.display().to_string(), "ffmpegPath": "/nonexistent/nexusvl-test/ffmpeg", "proxyMode": "none"})).unwrap();
        let j = core.add(AddRequest { url: "https://example.com/live/2".into(), record_live: true, output_dir: Some(out.clone()), ..Default::default() }).unwrap();
        assert!(until(15, || core.job(j.id).is_some_and(|x| x.recording() && x.got > 0.0)).await);
        let pid: u32 = std::fs::read_to_string(&pidf).unwrap().trim().parse().unwrap();
        let tmp = core.job(j.id).unwrap().rec.unwrap().raw.unwrap();
        assert!(tmp.join("live.mp4.part").exists());
        core.act(j.id, JobAction::Cancel).unwrap();
        assert!(core.job(j.id).is_none());
 assert!(until(5, || !crate::tools::test_alive(pid)).await, " {pid} ");
 assert!(!tmp.exists() && !out.join(".nexusvl-tmp").exists(), "Cancelling should remove the unfinished recording data");
 assert_eq!(core.lib.count().unwrap(), 0, "A cancelled recording should not enter the library");
    }

 /// ffmpeg ( ffmpeg )
    #[cfg(unix)]
    fn make_media(args: &[&str], out: &Path) -> bool {
        let Some(ff) = crate::tools::which("ffmpeg") else { return false };
        std::process::Command::new(ff).args(["-hide_banner", "-loglevel", "error", "-y"]).args(args).arg(out).status().is_ok_and(|s| s.success()) && out.exists()
    }

    #[cfg(unix)]
    fn ts_args() -> Vec<&'static str> {
        vec!["-f", "lavfi", "-i", "testsrc2=size=320x240:rate=25", "-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000", "-t", "4", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "aac", "-f", "mpegts"]
    }

 /// yt-dlp ( SIGINT , ): , NexusVL MP4, 
    #[cfg(unix)]
    #[tokio::test]
    async fn recording_leftover_is_tidied() {
        let dir = tempfile::tempdir().unwrap();
        let ts = dir.path().join("src.ts");
        if !make_media(&ts_args(), &ts) || crate::tools::which("ffprobe").is_none() {
 eprintln!(" ffmpeg( libx264), ");
            return;
        }
        let out = dir.path().join("out");
        let (fake, _) = fake_live_ytdlp(dir.path(), "exit 1");
 // MPEG-TS ( ffmpeg 4 ), 
        let s = std::fs::read_to_string(&fake).unwrap().replace("echo $$ >", &format!("cp '{}' \"$tmp/live.mp4.part\"; echo $$ >", ts.display()));
        let s = s.replace("printf '0123456789abcdef' >> \"$tmp/live.mp4.part\"; ", "");
        std::fs::write(&fake, s).unwrap();
        let paths = Paths::portable(&dir.path().join("home"));
        paths.ensure().unwrap();
        let core = Core::open(Options { paths, sidecar_dir: None, restore: false }).await.unwrap();
        let ff = crate::tools::which("ffmpeg").unwrap();
        core.patch_settings(&serde_json::json!({"ytdlpPath": fake.display().to_string(), "ffmpegPath": ff.display().to_string(), "proxyMode": "none"})).unwrap();
        let j = core.add(AddRequest { url: "https://example.com/live/3".into(), record_live: true, output_dir: Some(out.clone()), ..Default::default() }).unwrap();
        assert!(until(15, || core.job(j.id).is_some_and(|x| x.recording() && x.got > 0.0)).await);
        core.act(j.id, JobAction::Stop).unwrap();
        let done = tokio::time::timeout(std::time::Duration::from_secs(60), core.wait(j.id)).await.unwrap().unwrap();
        assert_eq!(done.state, JobState::Done, "{:?} {:?}", done.fail, done.log);
        let path = done.path.clone().unwrap();
        assert_eq!(path.extension().unwrap(), "mp4");
        let secs = done.rec.as_ref().and_then(|r| r.secs).unwrap();
 assert!((secs - 4.0).abs() < 0.6, " {secs}");
 assert!(done.log.iter().any(|l| l.1.contains(" 4 ") || l.1.contains(" 3 ") || l.1.contains(" 5 ")), "{:?}", done.log);
        assert!(!out.join(".nexusvl-tmp").exists());
    }

 /// yt-dlp.mp4 MPEG-TS( MP4, 2026-11-24 YouTube ): MP4, 
    #[cfg(unix)]
    #[tokio::test]
    async fn stopped_ts_becomes_mp4() {
        let dir = tempfile::tempdir().unwrap();
        let ts = dir.path().join("src.ts");
        if !make_media(&ts_args(), &ts) || crate::tools::which("ffprobe").is_none() {
 eprintln!(" ffmpeg( libx264), ");
            return;
        }
        let out = dir.path().join("out");
        let on_int = format!("cp '{}' \"$home/live.mp4\"; echo \"CAPTAE|F|$home/live.mp4\"; exit 0", ts.display());
        let (fake, _) = fake_live_ytdlp(dir.path(), &on_int);
        let paths = Paths::portable(&dir.path().join("home"));
        paths.ensure().unwrap();
        let core = Core::open(Options { paths, sidecar_dir: None, restore: false }).await.unwrap();
        let ff = crate::tools::which("ffmpeg").unwrap();
        core.patch_settings(&serde_json::json!({"ytdlpPath": fake.display().to_string(), "ffmpegPath": ff.display().to_string(), "proxyMode": "none"})).unwrap();
        let j = core.add(AddRequest { url: "https://example.com/live/4".into(), record_live: true, output_dir: Some(out.clone()), ..Default::default() }).unwrap();
        assert!(until(15, || core.job(j.id).is_some_and(|x| x.recording() && x.got > 0.0)).await);
        core.act(j.id, JobAction::Stop).unwrap();
        let done = tokio::time::timeout(std::time::Duration::from_secs(60), core.wait(j.id)).await.unwrap().unwrap();
        assert_eq!(done.state, JobState::Done, "{:?} {:?}", done.fail, done.log);
        let path = done.path.clone().unwrap();
 assert_eq!(path, out.join("live.mp4"), "The processed recording should keep the live.mp4 filename");
        let c = crate::ffmpeg::container(&core.toolbox(), &path).await.unwrap();
        assert!(c.contains("mp4") && !c.contains("mpegts"), "{c}");
        assert!(done.rec.as_ref().and_then(|r| r.secs).is_some_and(|s| (s - 4.0).abs() < 0.6));
 assert!(std::fs::read_dir(&out).unwrap().flatten().filter(|e| e.path().is_file()).count() == 1, "Only the processed output file should remain");
    }

 /// NexusVL : , (M3U8 , ), 
 /// , , 
    #[cfg(unix)]
    #[tokio::test]
    async fn interrupted_recording_is_saved_next_time() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::portable(&dir.path().join("home"));
        paths.ensure().unwrap();
        let out = dir.path().join("out");
        std::fs::create_dir_all(&out).unwrap();
        let hls_raw = paths.work.join("hls-rec-test-1");
        std::fs::create_dir_all(&hls_raw).unwrap();
        let radio = out.join("radio-stream.mp3");
        let mp3 = ["-f", "lavfi", "-i", "sine=frequency=330:sample_rate=44100", "-t", "4", "-c:a", "libmp3lame", "-b:a", "128k", "-f", "mp3"];
        if !make_media(&ts_args(), &hls_raw.join("video.ts")) || !make_media(&mp3, &radio) || crate::tools::which("ffprobe").is_none() {
 eprintln!(" ffmpeg( libx264 / libmp3lame), ");
            return;
        }
        std::fs::write(out.join("radio-stream.mp3.aria2"), b"x").unwrap();
        let ff = crate::tools::which("ffmpeg").unwrap();
        std::fs::write(paths.settings(), serde_json::to_vec(&serde_json::json!({"ffmpegPath": ff.display().to_string(), "ytdlpPath": "/nonexistent/nexusvl-test/yt-dlp", "aria2Path": "/nonexistent/nexusvl-test/aria2c", "autoUpdate": false, "proxyMode": "none"})).unwrap()).unwrap();
        let since = now_ms() - 60_000;
        let saved = serde_json::json!([
 {"req": {"url": "https://example.invalid/live/index.m3u8", "record_live": true}, "title": "Live A", "job": {"state": "run", "phase": "dl", "fmt": "MP4", "log": [], "live": true,
                "rec": {"since": since, "raw": hls_raw, "out": out}}},
 {"req": {"url": "https://radio.example.invalid/stream.mp3", "record_live": true}, "title": "Radio B", "job": {"state": "run", "phase": "dl", "fmt": "MP3", "log": [], "live": true,
                "rec": {"since": since, "raw": radio, "out": out}}}
        ]);
        std::fs::write(paths.data.join("queue.json"), serde_json::to_vec(&saved).unwrap()).unwrap();
        let core = Core::open(Options { paths: paths.clone(), sidecar_dir: None, restore: true }).await.unwrap();
        let mut rx = core.subscribe();
        let by = |t: &str| core.jobs().into_iter().find(|j| j.title == t);
 assert!(until(60, || ["Live A", "Radio B"].iter().all(|t| by(t).is_some_and(|j| !j.state.is_active()))).await, "{:?}", core.jobs().iter().map(|j| (j.title.clone(), j.state, j.log.clone())).collect::<Vec<_>>());
 for t in ["Live A", "Radio B"] {
            let j = by(t).unwrap();
            assert_eq!(j.state, JobState::Done, "{t}: {:?} {:?}", j.fail, j.log);
            let r = j.rec.clone().unwrap();
            assert!(r.interrupted && r.until.is_some() && r.secs.is_some_and(|s| (s - 4.0).abs() < 0.6), "{t}: {r:?}");
            assert!(j.log.iter().any(|l| l.1.contains("Recording was interrupted")), "{t}: {:?}", j.log);
            assert!(j.asset_id.is_some() && j.path.as_ref().is_some_and(|p| p.starts_with(&out) && p.exists()));
        }
 assert_eq!(by("Live A").unwrap().path.unwrap().extension().unwrap(), "mp4");
 assert_eq!(by("Radio B").unwrap().path.unwrap(), radio, "The radio stream should keep its original filename");
        assert!(!hls_raw.exists() && !out.join("radio-stream.mp3.aria2").exists() && !out.join(".nexusvl-tmp").exists());
        assert_eq!(core.lib.count().unwrap(), 2);
 // 2 : ; , ()
 let a = core.lib.get(by("Live A").unwrap().asset_id.unwrap()).unwrap().unwrap();
 assert!(a.live && core.lib.get(by("Radio B").unwrap().asset_id.unwrap()).unwrap().unwrap().live);
 let copy = out.join("Live A clip.mp4");
        std::fs::copy(&a.path, &copy).unwrap();
        let cid = core.import_file(&copy, Some(a.id), None).await.unwrap();
        let c = core.lib.get(cid).unwrap().unwrap();
 assert!(c.live && c.url == a.url, "A converted live recording should retain its live flag and source URL: {c:?}");
 assert!(core.lib.find_by_url("https://example.invalid/live/index.m3u8", true).unwrap().is_none(), "A previously recorded live link should not count as already downloaded");
        assert!(core.lib.find_by_url("https://radio.example.invalid/stream.mp3", true).unwrap().is_none());
        let mut notices = 0;
        while let Ok(ev) = rx.try_recv() {
            if matches!(ev, Event::Notice { ref key, .. } if key.starts_with("rec_interrupted")) {
                notices += 1;
            }
        }
 assert_eq!(notices, 2, "Each interrupted recording should produce one location notice");
    }
}
