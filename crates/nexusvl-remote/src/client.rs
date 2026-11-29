//! Rust (feature `client`), crates/nexusvl-mobile Swift / Kotlin. CLIENT.md. 
//!
//! - : ([`pair_qr`], ) 6 ([`pair_code`], SPAKE2, ). 
//! [`Credentials`] , iOS / Android Keystore. 
//! - ([`Client`]), ,. 
//! - ([`Client::subscribe`]): WebSocket, (1, 2, 4... 30 ), ;. 
//! - : [`RemoteError`](`code` `proto::code`); , ([`code`]). 
//! App ( message , ). 

use crate::proto::{self, AddJob, LibQuery, PairLink, Paired, PhoneHello, SpakeFinish, SpakeStart, SpakeStarted};
use anyhow::{anyhow, Context, Result};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;

/// ( `proto::code`)
pub mod code {
 /// ( Wi-Fi, NexusVL, "")
    pub const UNREACHABLE: &str = "UNREACHABLE";
    /// The connected machine's certificate doesn't match (it isn't the paired computer, or the computer regenerated its certificate)
    pub const CERT_MISMATCH: &str = "CERT_MISMATCH";
    /// 6-digit pairing: the computer's confirmation code doesn't match (the 6 digits are wrong, or someone impersonating the computer is in between)
    pub const PAIR_MISMATCH: &str = "PAIR_MISMATCH";
 /// NexusVL 
    pub const BAD_LINK: &str = "BAD_LINK";
}

/// An error returned by the server, or a few cases the client itself recognizes
#[derive(Debug, Clone)]
pub struct RemoteError {
 /// HTTP ; 0
    pub status: u16,
    pub code: String,
    pub message: String,
 /// (: need_login, network......), `code` FAILED 
    pub fail: Option<Value>,
    /// How many more tries the wrong pairing code allows
    pub left: Option<u32>,
}

impl std::fmt::Display for RemoteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
 write!(f, "{}({})", self.message, self.code)
    }
}

impl std::error::Error for RemoteError {}

fn local_err(code: &str, msg: &str) -> anyhow::Error {
    anyhow::Error::new(RemoteError { status: 0, code: code.into(), message: msg.into(), fail: None, left: None })
}

/// The code in the error chain (the server's or the client's)
pub fn error_code(e: &anyhow::Error) -> Option<&str> {
    e.chain().find_map(|c| c.downcast_ref::<RemoteError>()).map(|r| r.code.as_str())
}

pub fn remote_error(e: &anyhow::Error) -> Option<&RemoteError> {
    e.chain().find_map(|c| c.downcast_ref::<RemoteError>())
}

// ------------------------------------------------------------------ Certificate pinning

/// : (`want` None , , 6 ). 
/// The handshake signature is checked as usual: the other side really holds this certificate's private key
#[derive(Debug)]
struct Pin {
    want: Option<String>,
    seen: Arc<Mutex<Option<String>>>,
    mismatch: Arc<AtomicBool>,
    provider: Arc<rustls::crypto::CryptoProvider>,
}

impl ServerCertVerifier for Pin {
    fn verify_server_cert(&self, end: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &ServerName<'_>, _: &[u8], _: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
        let got = proto::fingerprint(end.as_ref());
        *self.seen.lock().unwrap() = Some(got.clone());
        match &self.want {
            Some(w) if !proto::same(w, &got) => {
                self.mismatch.store(true, Ordering::SeqCst);
                Err(rustls::Error::General("certificate fingerprint mismatch".into()))
            }
            _ => Ok(ServerCertVerified::assertion()),
        }
    }

    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

pub(crate) struct Tls {
    pub(crate) config: Arc<rustls::ClientConfig>,
    seen: Arc<Mutex<Option<String>>>,
    mismatch: Arc<AtomicBool>,
}

pub(crate) fn tls(want: Option<&str>) -> Tls {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let (seen, mismatch) = (Arc::new(Mutex::new(None)), Arc::new(AtomicBool::new(false)));
    let pin = Pin { want: want.map(str::to_string), seen: seen.clone(), mismatch: mismatch.clone(), provider: provider.clone() };
    let mut config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
.expect("ring TLS ")
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(pin))
        .with_no_client_auth();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Tls { config: Arc::new(config), seen, mismatch }
}

pub(crate) fn http_client(t: &Tls, total: Option<Duration>) -> Result<reqwest::Client> {
    let mut b = reqwest::Client::builder()
        .use_preconfigured_tls((*t.config).clone())
        // A LAN address, so don't go through the proxy set on the phone
        .no_proxy()
        .connect_timeout(Duration::from_secs(4))
        .read_timeout(Duration::from_secs(30))
        .user_agent(concat!("NexusVL-Remote/", env!("CARGO_PKG_VERSION")));
    if let Some(t) = total {
        b = b.timeout(t);
    }
    Ok(b.build()?)
}

/// → JSON; 2xx RemoteError
async fn json_of(r: reqwest::Response) -> Result<Value> {
    let st = r.status();
    let v: Value = r.json().await.unwrap_or(Value::Null);
    if st.is_success() {
        return Ok(v);
    }
    Err(anyhow::Error::new(RemoteError {
        status: st.as_u16(),
        code: v["code"].as_str().unwrap_or("FAILED").to_string(),
        message: v["error"].as_str().unwrap_or("request failed").to_string(),
        fail: v.get("fail").cloned().filter(|f| !f.is_null()),
        left: v["left"].as_u64().map(|n| n as u32),
    }))
}

/// When sending a request fails: report a certificate mismatch as such, and everything else as can't connect
fn send_err(t: &Tls, e: reqwest::Error) -> anyhow::Error {
    if t.mismatch.load(Ordering::SeqCst) {
        return local_err(code::CERT_MISMATCH, "the computer's certificate does not match the paired one");
    }
    if e.is_connect() || e.is_timeout() {
        return local_err(code::UNREACHABLE, &format!("cannot reach the computer: {e}"));
    }
    anyhow::Error::new(e)
}

// ------------------------------------------------------------------ Pairing

/// : , / Keystore(, )
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credentials {
    /// The computer name
    pub name: String,
    /// Certificate fingerprint: this computer's identity (the address changes, the fingerprint doesn't)
    pub fp: String,
    /// Addresses, in priority order (the last connected one first)
    pub hosts: Vec<String>,
    pub port: u16,
    /// Device token (256-bit)
    pub token: String,
    /// The id the computer assigned to this phone
    pub device: String,
}

/// QR pairing: connect by the fingerprint in the QR code and exchange the one-time code for a token. Addresses are tried one by one
pub async fn pair_qr(link: &PairLink, phone: &PhoneHello) -> Result<Credentials> {
    let t = tls(Some(&link.fp));
    let http = http_client(&t, Some(Duration::from_secs(15)))?;
    let mut last = None;
    for h in &link.hosts {
        let url = format!("{}/v1/pair", proto::base_url(h, link.port));
        let body = json!({"code": link.code, "name": phone.name, "platform": phone.platform});
        match http.post(&url).json(&body).send().await {
            Ok(r) => {
                let p: Paired = serde_json::from_value(json_of(r).await?)?;
                let mut hosts = vec![h.clone()];
                hosts.extend(link.hosts.iter().filter(|x| *x != h).cloned());
                return Ok(Credentials { name: p.name, fp: link.fp.clone(), hosts, port: link.port, token: p.token, device: p.device });
            }
            Err(e) => last = Some(send_err(&t, e)),
        }
        if t.mismatch.load(Ordering::SeqCst) {
            break;
        }
    }
    Err(last.unwrap_or_else(|| local_err(code::BAD_LINK, "no address in the link")))
}

/// 6 (Bonjour , 6 ). 
/// The first step accepts any certificate and records the fingerprint it sees; the computer's confirmation code binds its own fingerprint, so a match proves the other side knows the 6 digits and it's this certificate.
/// The second step reconnects pinned to this fingerprint and gets the token (a man-in-the-middle can't swap the certificate or get the token)
pub async fn pair_code(host: &str, port: u16, digits: &str, phone: &PhoneHello) -> Result<Credentials> {
    use spake2::{Ed25519Group, Identity, Password, Spake2};
    let digits: String = digits.chars().filter(|c| c.is_ascii_digit()).collect();
    let base = proto::base_url(host, port);
    let (st, msg_phone) = Spake2::<Ed25519Group>::start_a(&Password::new(digits.as_bytes()), &Identity::new(proto::SPAKE_ID_PHONE), &Identity::new(proto::SPAKE_ID_DESKTOP));
    let t = tls(None);
    let http = http_client(&t, Some(Duration::from_secs(15)))?;
    let r = http.post(format!("{base}/v1/pair/start")).json(&SpakeStart { msg: proto::b64(&msg_phone) }).send().await.map_err(|e| send_err(&t, e))?;
    let started: SpakeStarted = serde_json::from_value(json_of(r).await?)?;
    let fp = t.seen.lock().unwrap().clone().ok_or_else(|| anyhow!("no certificate seen"))?;
    let msg_desktop = proto::unb64(&started.msg).context("bad server message")?;
    let key = st.finish(&msg_desktop).map_err(|_| local_err(code::PAIR_MISMATCH, "SPAKE2 failed"))?;
    let theirs = proto::unb64(&started.confirm).unwrap_or_default();
    if !proto::spake_check(&key, b"desktop", &fp, &msg_phone, &msg_desktop, &theirs) {
        return Err(local_err(code::PAIR_MISMATCH, "the code is wrong, or this is not the computer it claims to be"));
    }
    let mine = proto::spake_confirm(&key, b"phone", &fp, &msg_phone, &msg_desktop);
    // Second step: pin to the fingerprint just confirmed
    let t2 = tls(Some(&fp));
    let http2 = http_client(&t2, Some(Duration::from_secs(15)))?;
    let fin = SpakeFinish { session: started.session, confirm: proto::b64(&mine), phone: phone.clone() };
    let r = http2.post(format!("{base}/v1/pair/finish")).json(&fin).send().await.map_err(|e| send_err(&t2, e))?;
    let p: Paired = serde_json::from_value(json_of(r).await?)?;
    Ok(Credentials { name: p.name, fp, hosts: vec![host.to_string()], port, token: p.token, device: p.device })
}

// ------------------------------------------------------------------ Once paired

/// Connected to a paired computer
pub struct Client {
    creds: Mutex<Credentials>,
    /// The address in use now
    host: Mutex<String>,
    tls: Tls,
    http: reqwest::Client,
    /// For downloading files: no overall time limit (only a read timeout)
    dl: reqwest::Client,
}

/// Real-time events
#[derive(Debug, Clone, PartialEq)]
pub enum RemoteEvent {
    /// Connected (also sent on every reconnect)
    Connected,
    /// A job snapshot: on connect, and when pushes were missed. On receiving it, replace the computer's whole job list with it
    Jobs(Vec<Value>),
    Job(Value),
    JobRemoved(u64),
    Finished { id: u64, title: String, asset_id: Option<i64> },
    Library,
 /// ,. `reason` 
    Disconnected { reason: String, retry_in: Duration },
 /// : , App 
    Revoked,
}

impl Client {
    /// Create the client (without connecting)
    pub fn new(creds: Credentials) -> Result<Client> {
        let t = tls(Some(&creds.fp));
        let http = http_client(&t, Some(Duration::from_secs(60)))?;
        let dl = http_client(&t, None)?;
        let host = creds.hosts.first().cloned().unwrap_or_default();
        Ok(Client { creds: Mutex::new(creds), host: Mutex::new(host), tls: t, http, dl })
    }

 /// ( `GET /v1/me`). (`credentials()` )
    pub async fn connect(creds: Credentials) -> Result<Client> {
        let c = Client::new(creds)?;
        c.reconnect().await?;
        Ok(c)
    }

 /// ( Wi-Fi, , Bonjour )
    pub async fn reconnect(&self) -> Result<Value> {
        let (hosts, port) = {
            let c = self.creds.lock().unwrap();
            (c.hosts.clone(), c.port)
        };
        let mut last = local_err(code::UNREACHABLE, "no address");
        for h in hosts {
            let r = self.http.get(format!("{}/v1/me", proto::base_url(&h, port))).timeout(Duration::from_secs(4)).bearer_auth(self.token()).send().await;
            match r {
                Ok(r) => {
                    // Server replies like 401 (revoked) are passed through directly: the address is right
                    let v = json_of(r).await;
                    *self.host.lock().unwrap() = h.clone();
                    let mut c = self.creds.lock().unwrap();
                    c.hosts.retain(|x| *x != h);
                    c.hosts.insert(0, h);
                    return v;
                }
                Err(e) => {
                    last = send_err(&self.tls, e);
                    if error_code(&last) == Some(code::CERT_MISMATCH) {
                        break;
                    }
                }
            }
        }
        Err(last)
    }

 /// (Bonjour ). , 
    pub fn add_hosts(&self, hosts: &[String], port: Option<u16>) {
        let mut c = self.creds.lock().unwrap();
        for h in hosts.iter().rev() {
            c.hosts.retain(|x| x != h);
            c.hosts.insert(0, h.clone());
        }
        if let Some(p) = port {
            c.port = p;
        }
    }

    /// The current pairing info (addresses ordered by most recently connected)
    pub fn credentials(&self) -> Credentials {
        self.creds.lock().unwrap().clone()
    }

    fn token(&self) -> String {
        self.creds.lock().unwrap().token.clone()
    }

    fn base(&self) -> String {
        proto::base_url(&self.host.lock().unwrap(), self.creds.lock().unwrap().port)
    }

    async fn get(&self, path: &str) -> Result<Value> {
        let r = self.http.get(format!("{}{path}", self.base())).bearer_auth(self.token()).send().await.map_err(|e| send_err(&self.tls, e))?;
        json_of(r).await
    }

    async fn post(&self, path: &str, body: &Value) -> Result<Value> {
        let r = self.http.post(format!("{}{path}", self.base())).bearer_auth(self.token()).json(body).send().await.map_err(|e| send_err(&self.tls, e))?;
        json_of(r).await
    }

    /// `{device, name, computer, version}`
    pub async fn me(&self) -> Result<Value> {
        self.get("/v1/me").await
    }

 /// ( `Job` , apps/desktop/src/lib/types.ts; path, )
    pub async fn jobs(&self) -> Result<Vec<Value>> {
        Ok(self.get("/v1/jobs").await?.as_array().cloned().unwrap_or_default())
    }

    /// Add a job, returning the new job
    pub async fn add(&self, a: &AddJob) -> Result<Value> {
        self.post("/v1/jobs", &serde_json::to_value(a)?).await
    }

 /// : toggle / pause / resume / now / up / down / cancel / remove / retry / segretry / pickgo / stop( `JobAction` )
    pub async fn action(&self, id: u64, action: &str) -> Result<()> {
        self.post(&format!("/v1/jobs/{id}/action"), &json!({"action": action})).await.map(|_| ())
    }

 /// M3U8 (`vars` )
    pub async fn set_variant(&self, id: u64, index: usize) -> Result<()> {
        self.post(&format!("/v1/jobs/{id}/variant"), &json!({"index": index})).await.map(|_| ())
    }

 /// (`entries[].id`, `["all"]` = ), 
    pub async fn choose_entries(&self, id: u64, ids: &[String]) -> Result<Vec<Value>> {
        Ok(self.post(&format!("/v1/jobs/{id}/entries"), &json!({"ids": ids})).await?.as_array().cloned().unwrap_or_default())
    }

    /// Read video info (title, duration, thumbnail, each quality's size) on the computer
    pub async fn probe(&self, url: &str) -> Result<Value> {
        self.post("/v1/probe", &json!({"url": url})).await
    }

 /// : `{items: [...], total}`
    pub async fn library(&self, q: &LibQuery) -> Result<Value> {
        let mut u = url::Url::parse(&format!("{}/v1/library", self.base()))?;
        {
            let mut qp = u.query_pairs_mut();
            if let Value::Object(m) = serde_json::to_value(q)? {
                for (k, v) in m {
                    let s = match v {
                        Value::String(s) => s,
                        other => other.to_string(),
                    };
                    qp.append_pair(&k, &s);
                }
            }
        }
        let r = self.http.get(u).bearer_auth(self.token()).send().await.map_err(|e| send_err(&self.tls, e))?;
        json_of(r).await
    }

    pub async fn asset(&self, id: i64) -> Result<Value> {
        self.get(&format!("/v1/library/{id}")).await
    }

 /// (JPEG)
    pub async fn thumb(&self, id: i64) -> Result<Vec<u8>> {
        let r = self.http.get(format!("{}/v1/library/{id}/thumb", self.base())).bearer_auth(self.token()).send().await.map_err(|e| send_err(&self.tls, e))?;
        if !r.status().is_success() {
            return Err(json_of(r).await.unwrap_err());
        }
        Ok(r.bytes().await?.to_vec())
    }

    /// Fetch a segment of an item's file (inclusive), returning the data and the file's total size
    pub async fn file_range(&self, id: i64, start: u64, end: u64) -> Result<(Vec<u8>, u64)> {
        let r = self
            .dl
            .get(format!("{}/v1/library/{id}/file", self.base()))
            .bearer_auth(self.token())
            .header("range", format!("bytes={start}-{end}"))
            .send()
            .await
            .map_err(|e| send_err(&self.tls, e))?;
        if r.status().as_u16() != 206 {
            return Err(json_of(r).await.err().unwrap_or_else(|| anyhow!("server ignored Range")));
        }
        let total = total_of(r.headers()).unwrap_or(0);
        Ok((r.bytes().await?.to_vec(), total))
    }

 /// `dest`, : `dest` (`dest` `.etag` , 
 /// ). `progress(, )`. 
    pub async fn download_to(&self, id: i64, dest: &Path, mut progress: impl FnMut(u64, u64) + Send) -> Result<u64> {
        let tag_file = {
            let mut s = dest.as_os_str().to_owned();
            s.push(".etag");
            std::path::PathBuf::from(s)
        };
        let have = tokio::fs::metadata(dest).await.map(|m| m.len()).unwrap_or(0);
        let etag = tokio::fs::read_to_string(&tag_file).await.ok().filter(|t| !t.is_empty());
        let mut req = self.dl.get(format!("{}/v1/library/{id}/file", self.base())).bearer_auth(self.token());
        if have > 0 {
            if let Some(t) = &etag {
                req = req.header("range", format!("bytes={have}-")).header("if-range", t.trim());
            }
        }
        let mut r = req.send().await.map_err(|e| send_err(&self.tls, e))?;
        let st = r.status().as_u16();
        if st == 416 && have > 0 {
            // Already finished
            let _ = tokio::fs::remove_file(&tag_file).await;
            return Ok(have);
        }
        if st != 200 && st != 206 {
            return Err(json_of(r).await.unwrap_err());
        }
        if let Some(t) = r.headers().get("etag").and_then(|v| v.to_str().ok()) {
            tokio::fs::write(&tag_file, t).await?;
        }
 // , : , tokio (), 
        // Appending writes this one after the new data; writing by position puts the same content at the same offset, so land order doesn't matter.
        // When downloading from scratch, delete the old file before creating a new one: an old write that hasn't landed yet lands on the deleted file and doesn't touch the new one
        let (mut f, mut got, total) = if st == 206 {
            use tokio::io::AsyncSeekExt;
            let mut f = tokio::fs::OpenOptions::new().write(true).open(dest).await?;
            f.seek(std::io::SeekFrom::Start(have)).await?;
            (f, have, total_of(r.headers()).unwrap_or(0))
        } else {
            let _ = tokio::fs::remove_file(dest).await;
            let f = tokio::fs::File::create(dest).await?;
            (f, 0, r.content_length().unwrap_or(0))
        };
        progress(got, total);
        while let Some(chunk) = r.chunk().await.map_err(|e| send_err(&self.tls, e))? {
            f.write_all(&chunk).await?;
            got += chunk.len() as u64;
            progress(got, total);
        }
        f.flush().await?;
        if total > 0 && got != total {
            return Err(local_err(code::UNREACHABLE, "connection closed before the file finished"));
        }
        let _ = tokio::fs::remove_file(&tag_file).await;
        Ok(got)
    }

 ///. , [`Subscription`] 
    pub fn subscribe(self: &Arc<Self>) -> Subscription {
        self.subscribe_every(Duration::from_secs(30))
    }

 /// [`Client::subscribe`], `max_wait`(1, 2, 4... ). 
 /// 15 (work/mobile/PLAN.md 5.3""), crates/nexusvl-mobile 
    pub fn subscribe_every(self: &Arc<Self>, max_wait: Duration) -> Subscription {
        let (tx, rx) = mpsc::channel(256);
        let me = self.clone();
        let max_wait = max_wait.max(Duration::from_secs(1));
        let task = tokio::spawn(async move { me.event_loop(tx, max_wait).await });
        Subscription { rx, task }
    }

    async fn event_loop(self: Arc<Self>, tx: mpsc::Sender<RemoteEvent>, max_wait: Duration) {
        use futures_util::StreamExt;
        use tokio_tungstenite::tungstenite::Message;
        let mut wait = Duration::from_secs(1);
        loop {
            let reason = match self.ws_connect().await {
                Ok(mut ws) => {
                    wait = Duration::from_secs(1);
                    if tx.send(RemoteEvent::Connected).await.is_err() {
                        return;
                    }
                    loop {
 // 20 ping : 60 
                        match tokio::time::timeout(Duration::from_secs(60), ws.next()).await {
                            Err(_) => break "no message for 60s".to_string(),
                            Ok(None) => break "closed".to_string(),
                            Ok(Some(Err(e))) => break e.to_string(),
                            Ok(Some(Ok(Message::Close(f)))) => {
                                let c = f.as_ref().map(|f| u16::from(f.code)).unwrap_or(0);
                                if c == proto::CLOSE_REVOKED {
                                    let _ = tx.send(RemoteEvent::Revoked).await;
                                    return;
                                }
                                break if c == proto::CLOSE_STOPPED { "the computer stopped accepting phones".into() } else { format!("closed ({c})") };
                            }
                            Ok(Some(Ok(Message::Text(t)))) => {
                                if let Some(ev) = parse_event(t.as_str()) {
                                    if tx.send(ev).await.is_err() {
                                        return;
                                    }
                                }
                            }
                            Ok(Some(Ok(_))) => {}
                        }
                    }
                }
                Err(e) => {
                    // Rejected during upgrade (401): revoked
                    if error_code(&e) == Some(proto::code::UNAUTHORIZED) {
                        let _ = tx.send(RemoteEvent::Revoked).await;
                        return;
                    }
                    // Can't connect to the current address: try the other addresses
                    let _ = self.reconnect().await;
                    format!("{e:#}")
                }
            };
            if tx.send(RemoteEvent::Disconnected { reason, retry_in: wait }).await.is_err() {
                return;
            }
            tokio::time::sleep(wait).await;
            wait = (wait * 2).min(max_wait);
        }
    }

    async fn ws_connect(&self) -> Result<tokio_tungstenite::WebSocketStream<tokio_rustls::client::TlsStream<tokio::net::TcpStream>>> {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;
        let host = self.host.lock().unwrap().clone();
        let port = self.creds.lock().unwrap().port;
        let tcp = tokio::time::timeout(Duration::from_secs(4), tokio::net::TcpStream::connect((host.as_str(), port)))
            .await
            .map_err(|_| local_err(code::UNREACHABLE, "connect timeout"))?
            .map_err(|e| local_err(code::UNREACHABLE, &e.to_string()))?;
        let name = ServerName::try_from(host.clone()).map_err(|_| anyhow!("bad host {host}"))?;
        let tls = tokio_rustls::TlsConnector::from(self.tls.config.clone()).connect(name, tcp).await.map_err(|e| {
            if self.tls.mismatch.load(Ordering::SeqCst) {
                local_err(code::CERT_MISMATCH, "the computer's certificate does not match the paired one")
            } else {
                local_err(code::UNREACHABLE, &e.to_string())
            }
        })?;
        let mut req = format!("{}/v1/events", proto::base_url(&host, port).replacen("https://", "wss://", 1)).into_client_request()?;
        req.headers_mut().insert("authorization", format!("Bearer {}", self.token()).parse()?);
        match tokio_tungstenite::client_async(req, tls).await {
            Ok((ws, _)) => Ok(ws),
            Err(tokio_tungstenite::tungstenite::Error::Http(r)) => {
                let st = r.status().as_u16();
                let code = if st == 401 { proto::code::UNAUTHORIZED } else { "FAILED" };
                Err(anyhow::Error::new(RemoteError { status: st, code: code.into(), message: format!("websocket refused ({st})"), fail: None, left: None }))
            }
            Err(e) => Err(e.into()),
        }
    }
}

fn total_of(h: &reqwest::header::HeaderMap) -> Option<u64> {
    h.get("content-range")?.to_str().ok()?.rsplit('/').next()?.parse().ok()
}

/// One thing pushed by the server → an event
pub fn parse_event(s: &str) -> Option<RemoteEvent> {
    let v: Value = serde_json::from_str(s).ok()?;
    Some(match v["type"].as_str()? {
        "jobs" => RemoteEvent::Jobs(v["jobs"].as_array().cloned().unwrap_or_default()),
        "job" => RemoteEvent::Job(v["job"].clone()),
        "job_removed" => RemoteEvent::JobRemoved(v["id"].as_u64()?),
        "finished" => RemoteEvent::Finished { id: v["id"].as_u64()?, title: v["title"].as_str().unwrap_or_default().to_string(), asset_id: v["asset_id"].as_i64() },
        "library" => RemoteEvent::Library,
        _ => return None,
    })
}

/// A real-time event subscription. Dropping it disconnects and stops reconnecting
pub struct Subscription {
    rx: mpsc::Receiver<RemoteEvent>,
    task: tokio::task::JoinHandle<()>,
}

impl Subscription {
 /// ; `Revoked`, None
    pub async fn recv(&mut self) -> Option<RemoteEvent> {
        self.rx.recv().await
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.task.abort();
    }
}
