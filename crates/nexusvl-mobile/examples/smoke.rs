//! : nexusvl-mobile API( Swift / Kotlin ), M1 : 
//! 1. , 2 (Range ), = Content-Length, `ftyp`
//! 2. M3U8(TS , ): "", , , MP4( ffmpeg, Rust )
//! 3. M3U8(fMP4 , ): MP4
//! 4. ; (YouTube , )
//! 5. Library query (kind, search, paging)
//!
//! : `smoke <> --base <> [--platform ios-store|android] [--direct <>] [--pause-at 0.3]`
//! - `nexusvl-smoke`(, , , )
//! - work/mobile/m1/serve.py(, iOS 127.0.0.1, Android 10.0.2.2)
//! - `OUTPUT <> <>`, ffprobe 
//!
//! `SMOKE OK`, 0; 1. 
use nexusvl_mobile::*;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const DEFAULT_DIRECT: &str = "https://download.blender.org/durian/trailer/sintel_trailer-480p.mp4";

/// Print events: a line whenever the state or phase changes
struct Printer {
    t0: Instant,
    last: Mutex<std::collections::HashMap<u64, (MobileJobState, String)>>,
}

impl CoreListener for Printer {
    fn on_job(&self, j: MobileJob) {
        let mut g = self.last.lock().unwrap();
        let key = (j.state, j.phase.clone());
        if g.get(&j.id) != Some(&key) {
 let why = j.failure.as_ref().map(|f| format!("{}: {}", f.code, f.message)).unwrap_or_default();
 println!("[{:6.2}s] {} {:?} {} {why}", self.t0.elapsed().as_secs_f64(), j.id, j.state, j.phase);
            g.insert(j.id, key);
        }
    }
    fn on_removed(&self, id: u64) {
 println!("[{:6.2}s] {id} ", self.t0.elapsed().as_secs_f64());
    }
    fn on_finished(&self, id: u64, title: String, path: String, asset_id: Option<i64>) {
 println!("[{:6.2}s] {id} : {title} → {path}( {asset_id:?})", self.t0.elapsed().as_secs_f64());
    }
    fn on_library(&self) {}
    fn on_notice(&self, key: String, title: String, _text: String) {
 println!("[{:6.2}s] {key}: {title}", self.t0.elapsed().as_secs_f64());
    }
    fn on_resync(&self) {
 println!("[{:6.2}s] , ", self.t0.elapsed().as_secs_f64());
    }
}

fn fail(msg: &str) -> ! {
 println!("SMOKE FAIL: {msg}");
    std::process::exit(1)
}

fn check(ok: bool, msg: &str) {
    if !ok {
        fail(msg);
    }
}

fn arg(args: &mut Vec<String>, name: &str) -> Option<String> {
    let i = args.iter().position(|a| a == name)?;
    let v = args.get(i + 1).cloned();
    args.drain(i..(i + 2).min(args.len()));
    v
}

/// Wait for the job to finish (done or failed); a timeout counts as failure
fn wait_end(m: &MobileCore, id: u64, secs: u64) -> MobileJob {
    let t0 = Instant::now();
    loop {
 let j = m.job(id).unwrap_or_else(|| fail(&format!(" {id} ")));
        match j.state {
            MobileJobState::Done => return j,
 MobileJobState::Failed => fail(&format!(" {id} : {:?}", j.failure)),
            _ => {}
        }
        if t0.elapsed() > Duration::from_secs(secs) {
 fail(&format!(" {id} {secs} : {j:?}"));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// MP4( 4–8 `ftyp`)
fn is_mp4(p: &str) -> bool {
    let mut b = [0u8; 8];
    use std::io::Read;
    std::fs::File::open(p).and_then(|mut f| f.read_exact(&mut b)).is_ok() && &b[4..8] == b"ftyp"
}

fn block<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
}

fn main() {
    let t0 = Instant::now();
    let mut args: Vec<String> = std::env::args().skip(1).collect();
 let base = arg(&mut args, "--base").unwrap_or_else(|| fail(" --base()"));
    let platform = match arg(&mut args, "--platform").as_deref() {
        Some("android") => Platform::Android,
        Some("ios-store") | None => Platform::IosStore,
 Some(x) => fail(&format!(" {x}")),
    };
    let direct = arg(&mut args, "--direct").unwrap_or_else(|| DEFAULT_DIRECT.to_string());
    let pause_at: f64 = arg(&mut args, "--pause-at").and_then(|s| s.parse().ok()).unwrap_or(0.3);
        let root = std::path::PathBuf::from(args.first().cloned().unwrap_or_else(|| fail("Provide a test directory")));
    if !root.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.contains("nexusvl-smoke")) {
 fail(" nexusvl-smoke");
    }
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    let m = MobileCore::new(InitOptions {
        data_dir: root.join("data").display().to_string(),
        downloads_dir: root.join("Downloads").display().to_string(),
        platform,
        language: "zh-CN".into(),
        native_lib_dir: (platform == Platform::Android).then(|| root.join("no-native-libs").display().to_string()),
    })
 .unwrap_or_else(|e| fail(&format!(": {e}")));
    let info = m.info();
 println!(" {} / {}, {}, {}, {}, {}", info.platform, std::env::consts::ARCH, info.language, info.tls, info.runner, root.join("data").display());
    m.set_listener(Arc::new(Printer { t0, last: Mutex::new(Default::default()) }));

    // ---------------------------------------------------------------- 1. Direct link + pause/resume
 println!("== 1. : {direct}");
 let j = m.add(AddOptions { url: direct.clone(), ..Default::default() }).unwrap_or_else(|e| fail(&format!(": {e}")));
    let mut paused = false;
    loop {
        let j = m.job(j.id).unwrap();
        if j.state == MobileJobState::Failed {
 fail(&format!(": {:?}", j.failure));
        }
        if j.state == MobileJobState::Done {
            break;
        }
        if !paused && j.total_bytes > 0 && j.got_bytes as f64 >= j.total_bytes as f64 * pause_at {
            m.action(j.id, MobileAction::Pause).unwrap();
            std::thread::sleep(Duration::from_secs(2));
            let p = m.job(j.id).unwrap();
            let on_disk = p.path.as_ref().and_then(|p| std::fs::metadata(p).ok()).map(|x| x.len()).unwrap_or(0);
 println!("[{:6.2}s] : {:?}, {on_disk} ; ", t0.elapsed().as_secs_f64(), p.state);
 check(p.state == MobileJobState::Paused, " Paused");
            m.action(j.id, MobileAction::Resume).unwrap();
            paused = true;
        }
        if t0.elapsed() > Duration::from_secs(300) {
 fail(" 300 ");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let done = wait_end(&m, j.id, 10);
    let path = done.path.clone().unwrap();
    let size = std::fs::metadata(&path).unwrap().len();
    let len = block(async { reqwest::Client::new().head(&direct).send().await.ok().and_then(|r| r.headers().get("content-length").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok())) });
 println!(": {size} ; Content-Length: {len:?}; MP4 : {}; : {paused}", is_mp4(&path));
    check(Some(size) == len && is_mp4(&path) && paused, "Direct download validation failed");
    check(!std::path::Path::new(&format!("{path}.aria2")).exists(), "The resume marker should be removed");
    check(m.job_log(j.id).iter().any(|l| l.text.contains("Resumed")), "The download log should mention resuming");
    println!("OUTPUT direct {path}");

 // ---------------------------------------------------------------- 2. M3U8(TS, , )
    let ts = format!("{base}/ts/master.m3u8");
 println!("== 2. M3U8(TS): {ts}");
 let j = m.add(AddOptions { url: ts.clone(), page_title: Some(" M3U8 TS".into()), ..Default::default() }).unwrap_or_else(|e| fail(&format!(": {e}")));
    let t1 = Instant::now();
    loop {
        let x = m.job(j.id).unwrap();
        if x.phase == "pick" && x.variants.len() >= 2 {
 println!(": {}; 2 , ", x.variants.iter().map(|v| format!("{} {}", v.label, v.resolution)).collect::<Vec<_>>().join(" / "));
            m.set_variant(j.id, 1).unwrap();
            m.action(j.id, MobileAction::PickGo).unwrap();
            break;
        }
        if x.state == MobileJobState::Failed || t1.elapsed() > Duration::from_secs(30) {
 fail(&format!(": {x:?}"));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let done = wait_end(&m, j.id, 120);
    let p = done.path.clone().unwrap();
 check(is_mp4(&p) && done.variant_index == 1, "TS MP4, ");
 println!(" {} , : {}", done.segments.len(), done.segments.iter().all(|s| *s == 2));
    println!("OUTPUT hls-ts {p}");

 // ---------------------------------------------------------------- 3. M3U8(fMP4, )
    let fm = format!("{base}/fmp4/master.m3u8");
 println!("== 3. M3U8(fMP4, ): {fm}");
 let j = m.add(AddOptions { url: fm, page_title: Some(" M3U8 fMP4".into()), ..Default::default() }).unwrap_or_else(|e| fail(&format!(": {e}")));
    let t1 = Instant::now();
    let done = loop {
        let x = m.job(j.id).unwrap();
        if x.phase == "pick" {
            m.action(j.id, MobileAction::PickGo).unwrap();
        }
        if x.state == MobileJobState::Done {
            break x;
        }
        if x.state == MobileJobState::Failed || t1.elapsed() > Duration::from_secs(120) {
 fail(&format!("fMP4 : {x:?}"));
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let p = done.path.clone().unwrap();
 check(is_mp4(&p), "fMP4 MP4");
    println!("OUTPUT hls-fmp4 {p}");

    // ---------------------------------------------------------------- 4. Read info: cancel, store-version rules
 println!("== 4. ");
    let slow = format!("{base}/slow/index.m3u8");
    let token = CancelToken::new();
    let t2 = token.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(1));
        t2.cancel();
    });
    let t1 = Instant::now();
    let r = block(m.probe(slow, Some(token)));
    let waited = t1.elapsed().as_secs_f64();
    match &r {
 Err(e) => println!(", 1 : {:.2} {}({})", waited, e.detail().code, e.detail().message),
 Ok(p) => fail(&format!(": {p:?}")),
    }
    check(r.as_ref().is_err_and(|e| e.detail().code == "cancelled") && waited < 2.5, "Cancellation should return promptly");
 let p = block(m.probe(ts.clone(), None)).unwrap_or_else(|e| fail(&format!(" M3U8 : {e}")));
 println!(" M3U8: {} , {:?}", p.qualities.len(), p.duration);
    if platform == Platform::IosStore {
 let p = block(m.probe(format!("{base}/page.html"), None)).unwrap_or_else(|e| fail(&format!(": {e}")));
 println!(": {:?}, {:?}", p.title, p.media_urls);
 check(p.resolved_url.as_deref() == Some(ts.as_str()), " M3U8 ");
        let e = block(m.probe("https://www.youtube.com/watch?v=aqz-KE-bpKQ".into(), None)).unwrap_err();
 println!(" YouTube: {} / {} / {:?}", e.detail().code, e.detail().action, e.detail().site);
 check(e.detail().code == "unsupported_here", "YouTube ");
    }

    // ---------------------------------------------------------------- 5. Library
 println!("== 5. ");
    let all = m.library(LibraryQuery::default()).unwrap();
    for a in &all.items {
 println!(" {}: {} [{}] {} - {:?} - {}×{} - {} - {}", a.id, a.title, a.kind, a.format, a.duration, a.width.unwrap_or(0), a.height.unwrap_or(0), a.bytes, a.site);
    }
    let videos = m.library(LibraryQuery { kind: Some("video".into()), limit: 2, ..Default::default() }).unwrap();
    let page2 = m.library(LibraryQuery { kind: Some("video".into()), limit: 2, offset: 2, ..Default::default() }).unwrap();
    let search = m.library(LibraryQuery { search: Some("fMP4".into()), ..Default::default() }).unwrap();
 println!(" {} ; {} ( {} , {} ); "fMP4"{} ", all.total, videos.total, videos.items.len(), page2.items.len(), search.items.len());
    check(all.total == 3 && videos.total == 3 && videos.items.len() == 2 && page2.items.len() == 1 && search.items.len() == 1, "Library filters and pagination returned unexpected results");

 println!(" {:.2} ", t0.elapsed().as_secs_f64());
    println!("SMOKE OK");
}
