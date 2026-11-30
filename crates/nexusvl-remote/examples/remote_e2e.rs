//! M2 : nexusvl-remote Rust (). work/mobile/M2.md. 
//!
//! ```text
//! remote-e2e pair < nexusvl://pair?...> <.json> , (0600)
//! remote-e2e run <.json> <> < SHA-256> <> → → → → → → Range 
//! remote-e2e check <.json> : ( 0)
//! ```
//! `[] ...`, JSON . 

use anyhow::{anyhow, bail, Context, Result};
use nexusvl_remote::client::{error_code, pair_qr, Client, Credentials, RemoteEvent, Subscription};
use nexusvl_remote::proto::{code, AddJob, LibQuery, PairLink, PhoneHello};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn step(s: impl AsRef<str>) {
    println!("[{:>6.1}s] {}", START.elapsed().as_secs_f64(), s.as_ref());
}

static START: std::sync::LazyLock<Instant> = std::sync::LazyLock::new(Instant::now);

fn load(p: &str) -> Result<Credentials> {
 Ok(serde_json::from_slice(&std::fs::read(p).with_context(|| format!("Could not read credentials from {p}"))?)?)
}

/// Wait for one event that satisfies the condition
async fn wait_for(sub: &mut Subscription, secs: u64, what: &str, mut f: impl FnMut(&RemoteEvent) -> bool) -> Result<RemoteEvent> {
    let r = tokio::time::timeout(Duration::from_secs(secs), async {
        while let Some(e) = sub.recv().await {
            if let RemoteEvent::Disconnected { reason, .. } = &e {
 step(format!("Live event connection lost: {reason} (reconnecting automatically)"));
            }
            if f(&e) {
                return Some(e);
            }
        }
        None
    })
    .await;
    match r {
        Ok(Some(e)) => Ok(e),
 Ok(None) => bail!("The subscription ended while waiting for {what}"),
 Err(_) => bail!("Timed out after {secs} seconds waiting for {what}"),
    }
}

fn job_of(e: &RemoteEvent, id: u64) -> Option<&Value> {
    match e {
        RemoteEvent::Job(j) if j["id"] == id => Some(j),
        _ => None,
    }
}

async fn run(creds: Credentials, url: &str, want: &str, out: &str) -> Result<Value> {
    let c = Arc::new(Client::connect(creds).await?);
    let me = c.me().await?;
 step(format!("Connected: computer {} (phone name {})", me["computer"], me["name"]));
    let mut sub = c.subscribe();
 wait_for(&mut sub, 10, "live event connection", |e| matches!(e, RemoteEvent::Connected)).await?;
 let snap = wait_for(&mut sub, 10, "initial job snapshot", |e| matches!(e, RemoteEvent::Jobs(_))).await?;
    if let RemoteEvent::Jobs(v) = &snap {
 step(format!("Received job snapshot: {} jobs", v.len()));
    }

    // 1. Add a job
    let j = c.add(&AddJob { url: url.into(), ..Default::default() }).await?;
 let id = j["id"].as_u64().ok_or_else(|| anyhow!("The new job has no numeric id: {j}"))?;
 step(format!("Added job {id}: source={}, title=\"{}\"", j["from"], j["title"]));
    if j["from"] != json!("iPhone") {
 bail!("Unexpected job source: {}", j["from"]);
    }

    // 2. Receive progress
    let mut events = 0u32;
 let e = wait_for(&mut sub, 60, "download progress", |e| {
        events += matches!(e, RemoteEvent::Job(_)) as u32;
        job_of(e, id).is_some_and(|j| j["state"] == "run" && j["phase"] == "dl" && j["got"].as_f64().unwrap_or(0.0) > 0.5)
    })
    .await?;
    let j = job_of(&e, id).unwrap();
 step(format!("Progress: {:.1} / {:.1} MB, {:.1} MB/s", j["got"].as_f64().unwrap_or(0.0), j["size"].as_f64().unwrap_or(0.0), j["speed"].as_f64().unwrap_or(0.0)));

    // 3. Pause
    c.action(id, "pause").await?;
 let e = wait_for(&mut sub, 15, "job paused", |e| job_of(e, id).is_some_and(|j| j["state"] == "pause")).await?;
    let paused_at = job_of(&e, id).unwrap()["got"].as_f64().unwrap_or(0.0);
 step(format!("Paused at {paused_at:.1} MB"));
    tokio::time::sleep(Duration::from_secs(2)).await;
 let still = c.jobs().await?.into_iter().find(|x| x["id"] == id).ok_or_else(|| anyhow!("The job disappeared from the computer's job list"))?;
 step(format!("After 2 seconds the job is still {} ({:.1} MB)", still["state"], still["got"].as_f64().unwrap_or(0.0)));
    if still["state"] != "pause" {
 bail!("The job resumed before a resume request: {}", still["state"]);
    }

    // 4. Resume, finish
    c.action(id, "resume").await?;
 wait_for(&mut sub, 15, "job resumed", |e| job_of(e, id).is_some_and(|j| j["state"] == "run" || j["state"] == "queue")).await?;
 step("Resumed download");
    let t = Instant::now();
 let fin = wait_for(&mut sub, 180, "download completion", |e| {
        events += matches!(e, RemoteEvent::Job(_)) as u32;
        if let Some(j) = job_of(e, id) {
            if j["state"] == "failed" {
                return true;
            }
        }
        matches!(e, RemoteEvent::Finished { id: x, .. } if *x == id)
    })
    .await?;
 let RemoteEvent::Finished { asset_id, title, .. } = fin else { bail!("The download failed: {fin:?}") };
 let asset_id = asset_id.ok_or_else(|| anyhow!("The finished job has no library asset id"))?;
 step(format!("Finished in {:.1}s: \"{title}\" → asset {asset_id}; received {events} job events", t.elapsed().as_secs_f64()));
 wait_for(&mut sub, 10, "library update", |e| matches!(e, RemoteEvent::Library)).await.ok();

    // 5. Library
    let lib = c.library(&LibQuery { limit: Some(20), ..Default::default() }).await?;
 let item = lib["items"].as_array().and_then(|v| v.iter().find(|a| a["id"] == asset_id)).cloned().ok_or_else(|| anyhow!("Library asset {asset_id} was not found: {lib}"))?;
 step(format!("Library: {} items, \"{}\" {} · {} bytes · has thumbnail={} · computer path omitted={}", lib["total"], item["title"], item["fmt"], item["size"], item["hasThumb"], item.get("path").is_none()));
    let bytes = item["bytes"].as_u64().unwrap_or(0);

 // 6. Range: 1 KB 1 KB, (), 
    let (head, total) = c.file_range(asset_id, 0, 1023).await?;
    let (tail, _) = c.file_range(asset_id, total - 1024, total - 1).await?;
 step(format!("Range: first {} bytes, last {} bytes, total {total} bytes (library reports {bytes})", head.len(), tail.len()));
    let _ = std::fs::remove_file(out);
    let n = c.download_to(asset_id, std::path::Path::new(out), |_, _| {}).await?;
    let got = hex::encode(Sha256::digest(std::fs::read(out)?));
 step(format!("Downloaded to {out}: {n} bytes, SHA-256 {got}"));
    let same = got == want.to_ascii_lowercase();
 step(if same { "The downloaded file matches the server's SHA-256".to_string() } else { format!("SHA-256 mismatch; expected {want}") });
    if !same {
 bail!("Downloaded file SHA-256 does not match the expected value");
    }
    if c.thumb(asset_id).await.is_ok() {
 step("Thumbnail was retrieved");
    }
    Ok(json!({"ok": true, "job": id, "asset": asset_id, "bytes": n, "sha256": got, "pausedAtMb": paused_at, "jobEvents": events}))
}

async fn check(creds: Credentials) -> Result<Value> {
    let c = Arc::new(Client::new(creds)?);
 let e = c.me().await.err().ok_or_else(|| anyhow!("The revoked client could still access the account"))?;
 step(format!("GET /v1/me : {}", error_code(&e).unwrap_or("?")));
 let e2 = c.jobs().await.err().ok_or_else(|| anyhow!("The revoked client could still read the job list"))?;
 step(format!("GET /v1/jobs : {}", error_code(&e2).unwrap_or("?")));
 let e3 = c.add(&AddJob { url: "http://127.0.0.1:9/x.mp4".into(), ..Default::default() }).await.err().ok_or_else(|| anyhow!("The revoked client could still add a job"))?;
 step(format!("POST /v1/jobs : {}", error_code(&e3).unwrap_or("?")));
    let mut sub = c.subscribe();
 let ev = wait_for(&mut sub, 15, "revocation event", |e| matches!(e, RemoteEvent::Revoked | RemoteEvent::Connected)).await?;
 step(format!("Live event after revocation: {ev:?}"));
    let ok = [&e, &e2, &e3].iter().all(|e| error_code(e) == Some(code::UNAUTHORIZED)) && ev == RemoteEvent::Revoked;
    if !ok {
 bail!("The revoked client was not rejected by every endpoint and the live event stream");
    }
    Ok(json!({"ok": true, "rejected": code::UNAUTHORIZED}))
}

#[tokio::main]
async fn main() {
    let _ = START.elapsed();
    let a: Vec<String> = std::env::args().skip(1).collect();
    let r = match a.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["pair", uri, file] => async {
 let link = PairLink::parse(uri).ok_or_else(|| anyhow!("Input is not a NexusVL pairing QR code"))?;
 step(format!("Pairing code: \"{}\", hosts {:?}, port {}, fingerprint {}", link.name, link.hosts, link.port, link.fp));
            let creds = pair_qr(&link, &PhoneHello { name: "iPhone".into(), platform: "ios".into() }).await?;
 step(format!("Paired device {}; token is {} bits", creds.device, nexusvl_remote::proto::unb64(&creds.token).map(|b| b.len() * 8).unwrap_or(0)));
            let b = serde_json::to_vec_pretty(&creds)?;
            std::fs::write(file, b)?;
 // : ( / Keystore)
            #[cfg(unix)]
            std::fs::set_permissions(file, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
            Ok(json!({"ok": true, "device": creds.device}))
        }
        .await,
        ["run", file, url, sha, out] => match load(file) {
            Ok(c) => run(c, url, sha, out).await,
            Err(e) => Err(e),
        },
        ["check", file] => match load(file) {
            Ok(c) => check(c).await,
            Err(e) => Err(e),
        },
 _ => Err(anyhow!("Usage: remote-e2e pair <pairing QR> <credentials.json> | run <credentials.json> <URL> <SHA-256> <output path> | check <credentials.json>")),
    };
    match r {
        Ok(v) => println!("{v}"),
        Err(e) => {
            println!("{}", json!({"ok": false, "error": format!("{e:#}"), "code": error_code(&e)}));
            std::process::exit(1);
        }
    }
}
