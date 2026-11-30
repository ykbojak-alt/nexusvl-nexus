//! : nexusvl-mobile API(`RemoteHub`) NexusVL. Mac , iOS `simctl spawn` . 
//! , / , (work/mobile/m-remote-test/run.sh): 
//!
//! ```text
//! remote_smoke <> pair <> 
//! remote_smoke <> run <> → → → → → → → ()
//! remote_smoke <> queue <> : ""
//! remote_smoke <> resend : , 
//! remote_smoke <> revoked : , , 
//! : --platform ios-store|android( ios-store), --name <>
//! ```
//!
//! `<>/fake-keychain.json` (; App / Keystore, ). 

use nexusvl_mobile::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// "": JSON 
struct FileKeychain(PathBuf);

impl FileKeychain {
    fn load(&self) -> HashMap<String, String> {
        std::fs::read(&self.0).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
}

impl SecureStore for FileKeychain {
    fn read(&self, key: String) -> Option<String> {
        self.load().get(&key).cloned()
    }
    fn write(&self, key: String, value: String) -> bool {
        let mut m = self.load();
        m.insert(key, value);
        std::fs::write(&self.0, serde_json::to_vec_pretty(&m).unwrap()).is_ok()
    }
    fn delete(&self, key: String) {
        let mut m = self.load();
        m.remove(&key);
        let _ = std::fs::write(&self.0, serde_json::to_vec_pretty(&m).unwrap());
    }
}

/// Record callbacks and poll from the main thread
struct Events {
    t0: Instant,
    jobs: Mutex<HashMap<u64, MobileJob>>,
    lines: Mutex<Vec<String>>,
    job_events: Mutex<u32>,
}

impl Events {
    fn say(&self, s: String) {
        println!("[{:6.2}s] {s}", self.t0.elapsed().as_secs_f64());
        self.lines.lock().unwrap().push(s);
    }
    fn has(&self, p: &str) -> bool {
        self.lines.lock().unwrap().iter().any(|l| l.contains(p))
    }
    fn job(&self, id: u64) -> Option<MobileJob> {
        self.jobs.lock().unwrap().get(&id).cloned()
    }
}

impl RemoteListener for Events {
    fn on_job(&self, j: DeviceJob) {
        *self.job_events.lock().unwrap() += 1;
        self.jobs.lock().unwrap().insert(j.job.id, j.job);
    }
    fn on_removed(&self, _d: String, id: u64) {
 self.say(format!("Event: job {id} removed"));
    }
    fn on_finished(&self, _d: String, id: u64, title: String, asset_id: Option<i64>) {
 self.say(format!("Event: job {id} finished: {title} (asset {asset_id:?})"));
    }
    fn on_library(&self, _d: String) {}
    fn on_resync(&self, d: String) {
 self.say(format!("Event: job snapshot ({})", &d[..8.min(d.len())]));
    }
    fn on_device(&self, d: MobileDevice) {
 self.say(format!("Event: device {} is {:?}, running {}, waiting {}", d.name, d.status, d.running, d.waiting));
    }
    fn on_devices(&self) {}
    fn on_pending(&self) {
 self.say("Event: offline queue changed".into());
    }
    fn on_pending_sent(&self, t: PendingTask, j: DeviceJob) {
 self.say(format!("Event: queued {} was sent automatically to computer job {} (from {:?})", t.url, j.job.id, j.from));
    }
    fn on_save(&self, s: SaveProgress) {
        if s.state != SaveState::Running {
 self.say(format!("Event: phone save {:?} {}/{} bytes", s.state, s.got_bytes, s.total_bytes));
        }
    }
    fn on_saves_restored(&self, saves: Vec<SaveProgress>) {
 self.say(format!("Event: restored {} unfinished saves", saves.len()));
    }
}

fn block<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(f)
}

fn wait(ev: &Events, what: &str, secs: u64, mut ok: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < until {
        if ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
 ev.say(format!("Failed: did not see {what} within {secs} seconds"));
    std::process::exit(1);
}

fn check(ev: &Events, ok: bool, what: &str) {
    if !ok {
        ev.say(format!("Failed: {what}"));
        std::process::exit(1);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
 eprintln!(": remote_smoke <> pair|run|queue|resend|revoked [] [--platform ios-store|android] [--name ]");
        std::process::exit(2);
    }
    let dir = PathBuf::from(&args[1]);
    let step = args[2].as_str();
    let arg = args.get(3).filter(|a| !a.starts_with("--")).cloned().unwrap_or_default();
    let opt = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let platform = match opt("--platform").as_deref() {
        Some("android") => Platform::Android,
        _ => Platform::IosStore,
    };
    let name = opt("--name").unwrap_or_else(|| "Smoke iPhone".into());
    std::fs::create_dir_all(&dir).unwrap();

    let core = MobileCore::new(InitOptions {
        data_dir: dir.join("data").display().to_string(),
        downloads_dir: dir.join("dl").display().to_string(),
        platform,
        language: "zh-CN".into(),
        native_lib_dir: None,
    })
    .unwrap();
    let keychain = Arc::new(FileKeychain(dir.join("fake-keychain.json")));
    let hub = RemoteHub::new(core.clone(), RemoteOptions { phone_name: name.clone(), cache_dir: dir.join("cache").display().to_string() }, keychain.clone()).unwrap();
    let ev = Arc::new(Events { t0: Instant::now(), jobs: Default::default(), lines: Default::default(), job_events: Mutex::new(0) });
    hub.set_listener(ev.clone());
    let info = core.info();
 ev.say(format!(" {} / {}, {name}, {step}", info.platform, std::env::consts::ARCH));
    let computer = || hub.devices().into_iter().find(|d| !d.local);
    let status = |fp: &str| hub.device(fp.to_string()).map(|d| d.status);

    match step {
        "pair" => {
            let link = hub.parse_pair_link(arg.clone());
 check(&ev, link.is_some(), "The QR code could not be parsed");
            let link = link.unwrap();
 ev.say(format!("Pairing code: {}, address {:?}:{}, fingerprint {}…", link.name, link.hosts, link.port, &link.fingerprint[..10]));
            let d = block(hub.pair_qr(arg.clone())).unwrap_or_else(|e| {
 ev.say(format!("Failed to pair: {} {}", e.detail().code, e.detail().message));
                std::process::exit(1)
            });
            let token = keychain.read(format!("nexusvl.remote.token.{}", d.id)).unwrap_or_default();
            let file = std::fs::read_to_string(dir.join("data/remote/computers.json")).unwrap_or_default();
 ev.say(format!("Paired with {} ({}…); token has {} characters in the keychain; computers.json contains token: {}", d.name, &d.id[..10], token.len(), file.contains(&token)));
 check(&ev, token.len() == 43 && !file.contains(&token), "The token was not stored securely");
            let again = block(hub.pair_qr(arg));
 ev.say(format!("Second scan of the same QR code: {}", again.err().map(|e| e.detail().code.clone()).unwrap_or("unexpected success".into())));
        }
        "run" => {
 let d = computer().expect("Pair with a computer first");
            hub.set_active(true);
 wait(&ev, "computer online", 30, || status(&d.id) == Some(DeviceStatus::Online));
            let r = block(hub.send(d.id.clone(), SendOptions { url: arg.clone(), ..Default::default() })).unwrap_or_else(|e| {
 ev.say(format!("Failed to add job: {} {}", e.detail().code, e.detail().message));
                std::process::exit(1)
            });
            let SendResult::Sent { job } = r else {
 ev.say("Failed: the computer is online but the job was queued".into());
                std::process::exit(1)
            };
            let id = job.id;
 ev.say(format!("Added computer job {id}: {}", job.url));
 wait(&ev, "download progress", 30, || ev.job(id).is_some_and(|j| j.got_bytes > 0 && j.state == MobileJobState::Running));
            let j = ev.job(id).unwrap();
 ev.say(format!("Progress: {:.1} / {:.1} MB, {:.1} MB/s", j.got_bytes as f64 / 1e6, j.total_bytes as f64 / 1e6, j.speed as f64 / 1e6));
            block(hub.remote_action(d.id.clone(), id, MobileAction::Pause)).unwrap();
 wait(&ev, "job paused", 10, || ev.job(id).is_some_and(|j| j.state == MobileJobState::Paused));
            let at = ev.job(id).unwrap().got_bytes;
            std::thread::sleep(Duration::from_secs(2));
            let jobs = block(hub.refresh_remote_jobs(d.id.clone())).unwrap();
            let still = jobs.iter().find(|j| j.id == id).unwrap();
 ev.say(format!("Paused at {:.1} MB; after 2 seconds the computer reports {:?} and {:.1} MB", at as f64 / 1e6, still.state, still.got_bytes as f64 / 1e6));
 check(&ev, still.state == MobileJobState::Paused, "The job resumed without a resume request");
            block(hub.remote_action(d.id.clone(), id, MobileAction::Resume)).unwrap();
 ev.say("Resuming download".into());
 wait(&ev, "download completion", 180, || ev.has(&format!("job {id} finished")));
            let done = ev.job(id).unwrap();
 ev.say(format!("Download finished: {:?}, asset {:?}, {} job events received", done.state, done.asset_id, ev.job_events.lock().unwrap()));
            let log = hub.remote_job_log(d.id.clone(), id);
 ev.say(format!("First download log line: {}", log.first().map(|l| l.text.as_str()).unwrap_or("")));

            let secs = block(hub.merged_library(LibraryQuery { limit: 5, ..Default::default() }, None));
            for s in &secs {
 ev.say(format!("Library for {} ({:?}): {} items, error {:?}", s.device.name, s.device.status, s.total, s.error.as_ref().map(|e| &e.code)));
            }
            let a = secs[0].items.iter().find(|a| Some(a.asset.id) == done.asset_id).map(|a| a.asset.clone());
 check(&ev, a.is_some(), "The downloaded asset is missing from the computer library");
            let a = a.unwrap();
 ev.say(format!("Asset {}: {} [{}], {} bytes; local path omitted: {}", a.id, a.title, a.kind, a.bytes, a.path.is_empty()));
            let thumb = block(hub.remote_thumbnail(d.id.clone(), a.id, false)).unwrap();
 ev.say(format!("Thumbnail: {:?} ({} bytes)", thumb, thumb.as_ref().and_then(|t| std::fs::metadata(t).ok()).map(|m| m.len()).unwrap_or(0)));

            let dest = dir.join("saved").join(format!("asset-{}.mp4", a.id));
            let _ = std::fs::remove_file(&dest);
            let s = hub.save_to_phone(d.id.clone(), a.id, dest.display().to_string()).unwrap();
            let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
            let until = Instant::now() + Duration::from_secs(20);
            while size(&dest) == 0 && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(1));
            }
            hub.pause_save(s.id).unwrap();
            // Measure only after the in-flight write has landed
            std::thread::sleep(Duration::from_millis(300));
            let p1 = size(&dest);
            std::thread::sleep(Duration::from_millis(800));
            let p2 = size(&dest);
 ev.say(format!("Phone save paused at {p1} bytes, then {p2} after 0.8 seconds (total {})", a.bytes));
 check(&ev, p1 > 0 && p1 == p2 && p2 < a.bytes, "The save did not pause mid-transfer (the file is too small or pause did not take effect)");
            hub.resume_save(s.id).unwrap();
 wait(&ev, "save finishes on the phone", 60, || hub.saves().iter().any(|x| x.id == s.id && x.state == SaveState::Done));
 ev.say(format!("Saved {} bytes to {}", size(&dest), dest.display()));
 check(&ev, size(&dest) == a.bytes, "The saved file size does not match the library asset");
            hub.set_active(false);
        }
        "queue" => {
 let d = computer().expect("Pair with a computer first");
            hub.set_active(true);
 wait(&ev, "computer offline", 30, || status(&d.id) == Some(DeviceStatus::Offline));
 let r = block(hub.send(d.id.clone(), SendOptions { url: arg.clone(), title: Some("Queued while offline".into()), ..Default::default() })).unwrap();
            match r {
 SendResult::Queued { task } => ev.say(format!("Queued job {}: {}; can download on phone: {}", task.id, task.url, task.can_run_here)),
                SendResult::Sent { .. } => {
 ev.say("Failed: the offline job was sent immediately".into());
                    std::process::exit(1)
                }
            }
            let file = std::fs::read_to_string(dir.join("data/remote/pending.json")).unwrap_or_default();
 ev.say(format!("pending.json contains this job: {}; device has {} waiting", file.contains(&arg), hub.device(d.id.clone()).unwrap().waiting));
            hub.set_active(false);
        }
        "resend" => {
 let d = computer().expect("Pair with a computer first");
            let before = hub.pending();
 ev.say(format!("{} jobs are queued; connecting", before.len()));
 check(&ev, !before.is_empty(), "The pending queue should contain a job");
            hub.set_active(true);
 wait(&ev, "queued job sent automatically", 40, || hub.pending().is_empty() && ev.has("was sent automatically"));
 let id = ev.lines.lock().unwrap().iter().find(|l| l.contains("was sent automatically")).and_then(|l| l.split("computer job ").nth(1)).and_then(|x| x.split('(').next()).and_then(|x| x.trim().parse::<u64>().ok());
            if let Some(id) = id {
 wait(&ev, "queued download completion", 180, || ev.has(&format!("job {id} finished")));
            }
            let jobs = block(hub.refresh_remote_jobs(d.id.clone())).unwrap();
 ev.say(format!("Computer now has {} jobs", jobs.len()));
            hub.set_active(false);
        }
        "revoked" => {
 let d = computer().expect("Pair with a computer first");
            hub.set_active(true);
 wait(&ev, "computer revocation", 30, || status(&d.id) == Some(DeviceStatus::Revoked));
            let token = keychain.read(format!("nexusvl.remote.token.{}", d.id));
 ev.say(format!("Revoked: token remains in keychain: {}", token.is_some()));
            let e = block(hub.send(d.id.clone(), SendOptions { url: arg.clone(), ..Default::default() })).err();
 ev.say(format!("Request after revocation: {:?}", e.as_ref().map(|e| (e.detail().code.clone(), e.detail().message.clone()))));
 check(&ev, e.is_some_and(|e| e.detail().code == "unauthorized") && token.is_none() && hub.pending().is_empty(), "A revoked computer should reject requests and clear its token");
            hub.set_active(false);
        }
        _ => {
            eprintln!("Unknown step: {step}");
            std::process::exit(2);
        }
    }
    println!("SMOKE OK {step}");
}
