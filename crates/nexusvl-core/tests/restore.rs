//! : , ( / ), , . 
//!
//! : `restore_queue` `add`(`add` queue.json, " / "), 
//! "", . (, ) queue.json queue/probe; 
//! (, ), "", . 
//!
//! , M3U8, yt-dlp , , , 
//! : , queue.json , , . , . 

use nexusvl_core::library::NewAsset;
use nexusvl_core::tools::InProcessRunner;
use nexusvl_core::*;
use serde_json::Value;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// : , GET
fn serve(hits: Arc<AtomicUsize>) -> u16 {
    let data: Vec<u8> = (0..256 * 1024).map(|i| (i * 13 % 251) as u8).collect();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let (data, hits) = (data.clone(), hits.clone());
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let get = !String::from_utf8_lossy(&buf[..n]).starts_with("HEAD");
                if get {
                    hits.fetch_add(1, Ordering::SeqCst);
                }
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", data.len());
                if get {
                    let _ = s.write_all(&data);
                }
            });
        }
    });
    port
}

fn rt() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap()
}

/// App / (). Runner: Rust , M3U8 Rust , `restore_queue`
fn open(rt: &tokio::runtime::Runtime, dir: &Path) -> Core {
    rt.block_on(Core::open_with(Options { paths: Paths::portable(dir), sidecar_dir: None, restore: true }, Arc::new(InProcessRunner))).unwrap()
}

/// (`Core::open` = Runner). , ; 30 , 
fn open_desktop(rt: &tokio::runtime::Runtime, dir: &Path) -> Core {
    rt.block_on(Core::open(Options { paths: Paths::portable(dir), sidecar_dir: None, restore: true })).unwrap()
}

fn wait(what: &str, secs: u64, mut ok: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < until {
        if ok() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
 panic!(" {secs} : {what}");
}

fn saved(dir: &Path) -> Vec<Value> {
    serde_json::from_slice(&std::fs::read(dir.join("data/queue.json")).unwrap()).unwrap()
}

/// queue.json (, )
fn saved_states(dir: &Path) -> Vec<(String, String)> {
    saved(dir).iter().map(|x| (x["req"]["url"].as_str().unwrap_or_default().to_string(), x["job"]["state"].as_str().unwrap_or_default().to_string())).collect()
}

/// , , , 
fn clone_done(core: &Core, real: &Value, url: &str, eng: &str, title: &str) -> Value {
    let id = core
        .lib
        .add(&NewAsset { kind: "video".into(), title: title.into(), source_url: url.into(), page_url: url.into(), path: core.paths.movies.join(format!("{title}.mp4")), format: "MP4".into(), size: 1, ..Default::default() })
        .unwrap();
    let mut x = real.clone();
    x["req"]["url"] = url.into();
    x["title"] = title.into();
    x["job"]["url"] = url.into();
    x["job"]["title"] = title.into();
    x["job"]["eng"] = eng.into();
    x["job"]["assetId"] = id.into();
    x
}

#[test]
fn finished_jobs_stay_finished_after_reopening() {
    let d = tempfile::tempdir().unwrap();
    let dir = d.path();
    std::fs::create_dir_all(dir.join("data")).unwrap();
    std::fs::write(dir.join("data/settings.json"), r#"{"autoUpdate": false, "language": "zh-CN", "proxyMode": "none"}"#).unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let port = serve(hits.clone());

 // : , (, queue.json)
    let direct = format!("http://127.0.0.1:{port}/sintel_trailer-1080p.mp4");
    let entries = {
        let rt = rt();
        let core = open(&rt, dir);
        let j = {
            let _g = rt.enter();
            core.add(AddRequest { url: direct.clone(), origin: Some("ui".into()), ..Default::default() }).unwrap()
        };
        wait("Direct download finishes", 30, || core.job(j.id).is_some_and(|j| j.state == JobState::Done && j.asset_id.is_some()));
 // " › NexusVL"
        let log: Vec<String> = core.job(j.id).unwrap().log.iter().map(|l| l.1.clone()).collect();
        assert!(log.iter().any(|l| l == "Done, saved to your library") && !log.iter().any(|l| l.contains("Videos › NexusVL")), "{log:?}");
 // 
 wait("queue.json done", 5, || saved_states(dir).iter().any(|(u, s)| *u == direct && s == "done"));
        let real = saved(dir).into_iter().find(|x| x["req"]["url"] == direct.as_str()).unwrap();
        let hls = clone_done(&core, &real, &format!("http://127.0.0.1:{port}/hls/master.m3u8"), "M3U8", "M3U8 finished");
        let ytdlp = clone_done(&core, &real, "https://www.youtube.com/watch?v=aqz-KE-bpKQ", "yt-dlp", "yt-dlp finished");
        let mut failed = real.clone();
        failed["req"]["url"] = format!("http://127.0.0.1:{port}/broken.mp4").into();
        failed["job"]["state"] = "failed".into();
        failed["job"]["assetId"] = Value::Null;
        failed["job"]["fail"] = serde_json::json!({"code": "network", "message": "Network connection lost", "raw": ""});
        vec![real, hls, ytdlp, failed]
    };
    let assets = {
        let rt = rt();
        let core = Core::open_with(Options { paths: Paths::portable(dir), sidecar_dir: None, restore: false }, Arc::new(InProcessRunner));
        rt.block_on(core).unwrap().lib.count().unwrap()
    };
    assert_eq!(assets, 3);
    let before_hits = hits.load(Ordering::SeqCst);

 // , M3U8, yt-dlp (), 3 
    for last in 0..3 {
        let mut order: Vec<Value> = entries.iter().enumerate().filter(|(i, _)| *i != last).map(|(_, x)| x.clone()).collect();
        order.push(entries[last].clone());
        std::fs::write(dir.join("data/queue.json"), serde_json::to_vec(&order).unwrap()).unwrap();
        let want: Vec<(String, String)> = {
            let mut v: Vec<(String, String)> = order.iter().map(|x| (x["req"]["url"].as_str().unwrap().to_string(), x["job"]["state"].as_str().unwrap().to_string())).collect();
            v.sort();
            v
        };
        for round in 1..=3 {
            let rt = rt();
 // , , : restore_queue
            let desktop = round == 2;
            let core = if desktop { open_desktop(&rt, dir) } else { open(&rt, dir) };
            let what = format!("Last entry {last}, reopen {round} ({})", if desktop { "desktop" } else { "mobile" });
 // (): 
            std::thread::sleep(Duration::from_millis(1500));
            let jobs = core.jobs();
            assert_eq!(jobs.len(), 4, "{what}");
            for j in &jobs {
 assert!(matches!(j.state, JobState::Done | JobState::Failed), "{what}: {} {:?}", j.url, j.state);
            }
 // : queue.json 
            let mut got = saved_states(dir);
            got.sort();
 assert_eq!(got, want, "{what}: queue.json");
 assert_eq!(core.lib.count().unwrap(), assets, "{what}: ");
 assert_eq!(hits.load(Ordering::SeqCst), before_hits, "{what}: ");
            drop(core);
            drop(rt);
        }
    }
}
