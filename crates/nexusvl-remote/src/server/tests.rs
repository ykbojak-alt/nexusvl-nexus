//! : 127.0.0.1, Bonjour, crate. 
//! : , , 6 5 , , , Range ,. 

use super::*;
use crate::client::{self, error_code, pair_code, pair_qr, Client, Credentials, RemoteEvent};
use crate::proto::{AddJob, LibQuery, PairLink, PhoneHello};
use nexusvl_core::{Options, Paths};
use serde_json::{json, Value};
use std::time::Duration;

struct T {
    _dir: tempfile::TempDir,
    core: Core,
    remote: Remote,
}

async fn setup() -> T {
    let dir = tempfile::tempdir().unwrap();
    let core = Core::open(Options { paths: Paths::portable(dir.path()), sidecar_dir: None, restore: false }).await.unwrap();
 let remote = Remote::new(core.clone(), Opts { name: "Test computer".into(), on_change: None, bind: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)), bonjour: false });
    let st = remote.set_enabled(true).await.unwrap();
    assert!(st.enabled && st.running);
    assert_eq!(st.hosts, vec!["127.0.0.1".to_string()]);
    T { _dir: dir, core, remote }
}

fn phone() -> PhoneHello {
    PhoneHello { name: "iPhone".into(), platform: "ios".into() }
}

async fn paired(t: &T) -> (Credentials, Arc<Client>) {
    let link = PairLink::parse(&t.remote.pairing(false).unwrap().uri).unwrap();
    let creds = pair_qr(&link, &phone()).await.unwrap();
    let c = Arc::new(Client::connect(creds.clone()).await.unwrap());
    (creds, c)
}

#[tokio::test]
async fn qr_pairing_is_one_time_and_revoke_locks_out() {
    let t = setup().await;
    let view = t.remote.pairing(false).unwrap();
    let link = PairLink::parse(&view.uri).unwrap();
    assert_eq!(link.fp, t.remote.fingerprint().unwrap());
 assert_eq!(link.name, "Test computer");
    let creds = pair_qr(&link, &phone()).await.unwrap();
 assert_eq!(creds.name, "Test computer");
 assert_eq!(creds.token.len(), 43, "The token should contain 256 bits");
    // Scanning the same QR code again: voided
    let e = pair_qr(&link, &phone()).await.unwrap_err();
    assert_eq!(error_code(&e), Some(code::PAIR_CLOSED));

    // The computer stores only the hash, the file is 0600
    let dir = t.core.paths.data.join("remote");
    let state = std::fs::read_to_string(dir.join("state.json")).unwrap();
    assert!(!state.contains(&creds.token) && state.contains(&proto::token_hash(&creds.token)));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for f in ["state.json", "key.der", "cert.der"] {
            assert_eq!(std::fs::metadata(dir.join(f)).unwrap().permissions().mode() & 0o777, 0o600, "{f}");
        }
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
    }

    let c = Client::connect(creds.clone()).await.unwrap();
 assert_eq!(c.me().await.unwrap()["computer"], "Test computer");
    let st = t.remote.status();
    assert_eq!(st.devices.len(), 1);
    assert_eq!((st.devices[0].name.as_str(), st.devices[0].platform.as_str()), ("iPhone", "ios"));

    // Revoked: rejected at once
    t.remote.revoke(&creds.device).unwrap();
    let e = c.me().await.unwrap_err();
    assert_eq!(error_code(&e), Some(code::UNAUTHORIZED));
    let e = c.jobs().await.unwrap_err();
    assert_eq!(error_code(&e), Some(code::UNAUTHORIZED));
    assert!(t.remote.status().devices.is_empty());
    assert_eq!(nexusvl_core::errors::code_in(&t.remote.revoke(&creds.device).unwrap_err()), Some(code::NOT_FOUND));

    // A different fingerprint (not this computer): can't connect, reports a certificate mismatch
    let mut fake = creds.clone();
    fake.fp = proto::fingerprint(b"another computer");
    let e = Client::connect(fake).await.err().unwrap();
    assert_eq!(error_code(&e), Some(client::code::CERT_MISMATCH));
}

#[tokio::test]
async fn pairing_codes_expire() {
    let t = setup().await;
    let view = t.remote.pairing(false).unwrap();
    let link = PairLink::parse(&view.uri).unwrap();
    // Valid for 5 minutes
    let ttl = view.expires_at - now_ms();
    assert!(ttl > proto::PAIR_TTL_MS - 5_000 && ttl <= proto::PAIR_TTL_MS);
    t.remote.0.pairing.lock().unwrap().as_mut().unwrap().expires = now_ms() - 1;
    let e = pair_qr(&link, &phone()).await.unwrap_err();
    assert_eq!(error_code(&e), Some(code::PAIR_EXPIRED));
    let e = pair_code("127.0.0.1", link.port, &view.code, &phone()).await.unwrap_err();
    assert_eq!(error_code(&e), Some(code::PAIR_EXPIRED));
    // Asking again after expiry: a new round is rotated in automatically
    let v2 = t.remote.pairing(false).unwrap();
    assert_ne!(v2.uri, view.uri);
    assert!(v2.expires_at > now_ms());
    // Turning off “let phones connect”: all pairing codes are voided, and no new one can be had
    t.remote.set_enabled(false).await.unwrap();
    assert_eq!(nexusvl_core::errors::code_in(&t.remote.pairing(false).unwrap_err()), Some(code::PAIR_CLOSED));
    let e = pair_qr(&PairLink::parse(&v2.uri).unwrap(), &phone()).await.unwrap_err();
    assert_eq!(error_code(&e), Some(client::code::UNREACHABLE));
}

#[tokio::test]
async fn six_digits_void_after_five_wrong() {
    let t = setup().await;
    let view = t.remote.pairing(false).unwrap();
    let port = t.remote.status().port.unwrap();
    let wrong = if view.code == "000000" { "111111" } else { "000000" };
    for k in 1..=5 {
        let e = pair_code("127.0.0.1", port, wrong, &phone()).await.unwrap_err();
 assert_eq!(error_code(&e), Some(client::code::PAIR_MISMATCH), " {k} ");
        assert_eq!(t.remote.pairing(false).unwrap().left, 5 - k);
    }
    // The 6th time: even correct isn't allowed
    let e = pair_code("127.0.0.1", port, &view.code, &phone()).await.unwrap_err();
    assert_eq!(error_code(&e), Some(code::PAIR_VOID));
    let v = t.remote.pairing(false).unwrap();
 assert!(v.void && v.left == 0 && v.code == view.code, "()");
    // Rotate a new round, the correct 6 digits: pairs, and the fingerprint obtained is this computer's
    let v = t.remote.pairing(true).unwrap();
    assert!(!v.void);
    let creds = pair_code("127.0.0.1", port, &v.code, &PhoneHello { name: "Pixel 9".into(), platform: "android".into() }).await.unwrap();
    assert_eq!(creds.fp, t.remote.fingerprint().unwrap());
    let c = Client::connect(creds).await.unwrap();
    assert_eq!(c.me().await.unwrap()["name"], "Pixel 9");
    // Used once, the whole round is voided
    let e = pair_code("127.0.0.1", port, &v.code, &phone()).await.unwrap_err();
    assert_eq!(error_code(&e), Some(code::PAIR_CLOSED));
}

#[tokio::test]
async fn only_whitelisted_requests() {
    let t = setup().await;
    let (creds, _c) = paired(&t).await;
    let tls = client::tls(Some(&creds.fp));
    let http = client::http_client(&tls, Some(Duration::from_secs(10))).unwrap();
    let base = proto::base_url("127.0.0.1", creds.port);
    let tok = creds.token.clone();
    use reqwest::Method;
 // : , AI , cookies, , ,...... 403
    let forbidden: &[(Method, &str)] = &[
        (Method::GET, "/"),
        (Method::GET, "/v1/settings"),
        (Method::POST, "/v1/settings"),
        (Method::PATCH, "/v1/settings"),
        (Method::POST, "/v1/call"),
        (Method::GET, "/v1/cookies"),
        (Method::GET, "/v1/logins"),
        (Method::POST, "/v1/share"),
        (Method::POST, "/v1/sniffed"),
        (Method::POST, "/v1/focus"),
        (Method::POST, "/v1/check"),
        (Method::GET, "/v1/agent"),
        (Method::DELETE, "/v1/library/1"),
        (Method::POST, "/v1/library/1"),
        (Method::DELETE, "/v1/library/1/file"),
        (Method::PUT, "/v1/library/1/file"),
        (Method::DELETE, "/v1/jobs"),
        (Method::PUT, "/v1/jobs"),
        (Method::DELETE, "/v1/jobs/1"),
        (Method::GET, "/v1/jobs/1/wait"),
        (Method::POST, "/v1/tasks/1/cancel"),
        (Method::GET, "/v1/presets"),
        (Method::GET, "/v1/../v1/settings"),
    ];
    for (m, p) in forbidden {
        let r = http.request(m.clone(), format!("{base}{p}")).bearer_auth(&tok).body("{}").header("content-type", "application/json").send().await.unwrap();
        assert_eq!(r.status().as_u16(), 403, "{m} {p}");
        let v: Value = r.json().await.unwrap();
        assert_eq!(v["code"], code::NOT_ALLOWED, "{m} {p}");
    }
 // (, yt-dlp / ffmpeg , , , cookies): , 
    for extra in [
        json!({"output_dir": "/tmp"}),
        json!({"raw_args": ["--exec", "touch /tmp/x"]}),
        json!({"ytdlp_args": ["-o", "/tmp/x"]}),
        json!({"ffmpeg_args": ["-y"]}),
        json!({"origin": "ui"}),
        json!({"headers": {"Cookie": "a=b"}}),
        json!({"cookies": [{"name": "a", "value": "b"}]}),
        json!({"threads": 16}),
        json!({"record_live": true}),
    ] {
        let mut body = json!({"url": "https://example.com/a.mp4"});
        body.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        let r = http.post(format!("{base}/v1/jobs")).bearer_auth(&tok).json(&body).send().await.unwrap();
        assert_eq!(r.status().as_u16(), 400, "{body}");
        assert_eq!(r.json::<Value>().await.unwrap()["code"], code::BAD_REQUEST);
    }
 // http / https 
    for u in ["file:///etc/passwd", "ftp://x/a.mp4", "javascript:alert(1)", ""] {
        let r = http.post(format!("{base}/v1/jobs")).bearer_auth(&tok).json(&json!({"url": u})).send().await.unwrap();
        assert_eq!(r.status().as_u16(), 400, "{u}");
    }
    assert!(t.core.jobs().is_empty());
 // JobAction 
    let r = http.post(format!("{base}/v1/jobs/1/action")).bearer_auth(&tok).json(&json!({"action": "delete_files"})).send().await.unwrap();
    assert_eq!(r.status().as_u16(), 400);
    // No token, a wrong token, a right token used elsewhere: 401
    for (p, auth) in [("/v1/jobs", None), ("/v1/jobs", Some("x".repeat(43))), ("/v1/library", Some(String::new())), ("/v1/events", None), ("/v1/library/1/file", None)] {
        let mut rq = http.get(format!("{base}{p}"));
        if let Some(a) = auth {
            rq = rq.bearer_auth(a);
        }
        let r = rq.send().await.unwrap();
        assert_eq!(r.status().as_u16(), 401, "{p}");
    }
    // These are the only ones that don't use a token
    let r = http.get(format!("{base}/v1/info")).send().await.unwrap();
    assert_eq!(r.status().as_u16(), 200);
    assert!(r.json::<Value>().await.unwrap().get("fp").is_none());
}

#[tokio::test]
async fn range_download() {
    let t = setup().await;
    let (_, c) = paired(&t).await;
    // Put a file with known content into the library
 let src = t.core.paths.movies.join("clip-1.mp4");
    std::fs::create_dir_all(src.parent().unwrap()).unwrap();
    let data: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect();
    std::fs::write(&src, &data).unwrap();
    let id = t
        .core
        .lib
.add(&nexusvl_core::library::NewAsset { kind: "video".into(), title: "Clip 1".into(), path: src.clone(), format: "MP4".into(), size: data.len() as u64,..Default::default() })
        .unwrap();
    let lib = c.library(&LibQuery::default()).await.unwrap();
    assert_eq!(lib["total"], 1);
    let item = &lib["items"][0];
 assert_eq!(item["title"], "Clip 1");
 assert!(item.get("path").is_none(), "The computer's local path should not be exposed to the phone");
    assert_eq!(item["hasThumb"], false);
    assert_eq!(error_code(&c.thumb(id).await.unwrap_err()), Some(code::NOT_FOUND));
    assert_eq!(error_code(&c.asset(id + 99).await.unwrap_err()), Some(code::NOT_FOUND));

    // One segment
    let (b, total) = c.file_range(id, 10, 19).await.unwrap();
    assert_eq!((b.as_slice(), total), (&data[10..20], data.len() as u64));
    let (b, _) = c.file_range(id, 299_990, 400_000).await.unwrap();
    assert_eq!(b.as_slice(), &data[299_990..]);
    // Out of range: 416
    let e = c.file_range(id, 300_000, 300_010).await.unwrap_err();
    assert_eq!(error_code(&e), Some(code::RANGE));

    // The whole download, then resume from halfway
    let out = t._dir.path().join("phone.mp4");
    let n = c.download_to(id, &out, |_, _| {}).await.unwrap();
    assert_eq!((n, std::fs::read(&out).unwrap()), (data.len() as u64, data.clone()));
 // : 100000 etag
    let tls = client::tls(Some(&c.credentials().fp));
    let http = client::http_client(&tls, None).unwrap();
    let r = http.head(format!("{}/v1/library/{id}/file", proto::base_url("127.0.0.1", c.credentials().port))).bearer_auth(&c.credentials().token).send().await.unwrap();
    assert_eq!(r.headers()["accept-ranges"], "bytes");
    let etag = r.headers()["etag"].to_str().unwrap().to_string();
    std::fs::write(&out, &data[..100_000]).unwrap();
    std::fs::write(t._dir.path().join("phone.mp4.etag"), &etag).unwrap();
    let mut first = None;
    let n = c
        .download_to(id, &out, |got, _| {
            first.get_or_insert(got);
        })
        .await
        .unwrap();
 assert_eq!(first, Some(100_000), "The download should resume from the saved byte offset");
    assert_eq!((n, std::fs::read(&out).unwrap()), (data.len() as u64, data.clone()));
 // (etag ): 
    std::fs::write(&out, b"stale").unwrap();
    std::fs::write(t._dir.path().join("phone.mp4.etag"), "\"old\"").unwrap();
    c.download_to(id, &out, |_, _| {}).await.unwrap();
    assert_eq!(std::fs::read(&out).unwrap(), data);
}

/// Wait for the next event that satisfies the condition (at most 10 seconds)
async fn next_where(s: &mut client::Subscription, f: impl Fn(&RemoteEvent) -> bool) -> RemoteEvent {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let e = s.recv().await.expect("The event subscription ended unexpectedly");
            if f(&e) {
                return e;
            }
        }
    })
    .await
    .expect("Timed out while waiting for the next remote event")
}

#[tokio::test]
async fn events_are_pushed() {
    let t = setup().await;
    let (creds, c) = paired(&t).await;
    let mut sub = c.subscribe();
    assert_eq!(next_where(&mut sub, |_| true).await, RemoteEvent::Connected);
    assert_eq!(next_where(&mut sub, |_| true).await, RemoteEvent::Jobs(vec![]));
    assert!(t.remote.status().devices[0].online);
 // : "iPhone", ; " iPhone"
    let j = c.add(&AddJob { url: "http://127.0.0.1:9/movie.mp4".into(), ..Default::default() }).await.unwrap();
    assert_eq!(j["from"], "iPhone");
    let id = j["id"].as_u64().unwrap();
    let core_job = t.core.job(id).unwrap();
    assert_eq!(core_job.from.as_deref(), Some("iPhone"));
    assert!(core_job.log.iter().any(|l| l.1.contains("iPhone")));
    let ev = next_where(&mut sub, |e| matches!(e, RemoteEvent::Job(v) if v["id"] == id)).await;
    let RemoteEvent::Job(v) = ev else { unreachable!() };
    assert_eq!(v["from"], "iPhone");
    assert!(v.get("path").is_none());
    // Job list, cancel
    assert!(c.jobs().await.unwrap().iter().any(|x| x["id"] == id));
    c.action(id, "cancel").await.unwrap();
    assert_eq!(next_where(&mut sub, |e| matches!(e, RemoteEvent::JobRemoved(_))).await, RemoteEvent::JobRemoved(id));
    assert_eq!(error_code(&c.action(id, "pause").await.unwrap_err()), Some(code::NOT_FOUND));
    // The library changed
    t.core.emit_library();
    assert_eq!(next_where(&mut sub, |e| matches!(e, RemoteEvent::Library)).await, RemoteEvent::Library);
    // Revoked: that push connection disconnects at once and the client stops reconnecting
    t.remote.revoke(&creds.device).unwrap();
    assert_eq!(next_where(&mut sub, |e| !matches!(e, RemoteEvent::Job(_) | RemoteEvent::JobRemoved(_))).await, RemoteEvent::Revoked);
    assert!(tokio::time::timeout(Duration::from_secs(3), sub.recv()).await.unwrap().is_none());
}

#[test]
fn ranges() {
    use super::routes::parse_range;
    assert_eq!(parse_range("bytes=0-9", 100), Some(Ok((0, 9))));
    assert_eq!(parse_range("bytes=90-", 100), Some(Ok((90, 99))));
    assert_eq!(parse_range("bytes=-10", 100), Some(Ok((90, 99))));
    assert_eq!(parse_range("bytes=50-500", 100), Some(Ok((50, 99))));
    assert_eq!(parse_range("bytes=100-", 100), Some(Err(())));
    assert_eq!(parse_range("bytes=5-1", 100), Some(Err(())));
    assert_eq!(parse_range("bytes=0-1,5-6", 100), None);
    assert_eq!(parse_range("items=0-1", 100), None);
}

#[test]
fn names_are_cleaned() {
    assert_eq!(clean_name("  iPhone\n\u{7}  ").as_deref(), Some("iPhone"));
    assert_eq!(clean_name("   "), None);
 assert_eq!(clean_name(&"x".repeat(80)).unwrap().chars().count(), 40);
}
