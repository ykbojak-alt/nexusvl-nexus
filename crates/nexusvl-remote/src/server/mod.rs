//! : "", HTTPS , NexusVL. 
//!
//! - 127.0.0.1 (nexusvl-core api.rs): , ,. 
//! - , `<>/remote/`( 0700, 0600).. 
//! - : (5 , ), 6 (5 , 5 , SPAKE2, proto.rs). 
//! 256 , SHA-256.. 
//! - `<>/remote/state.json`, settings.json(AI , ). 
//! - (routes.rs), 403. 
//! - Bonjour `_nexusvl._tcp`: mDNSResponder(bonjour.rs, ), TXT , , ,. 

mod bonjour;
mod routes;
mod store;
mod tls;

use crate::proto::{self, code, PairLink, PhoneHello};
use anyhow::{anyhow, Context, Result};
use nexusvl_core::errors::coded;
use nexusvl_core::{tr, Core};
use serde::Serialize;
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use store::{Device, Store};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

/// (, , / , )
pub type OnChange = Arc<dyn Fn() + Send + Sync>;

pub struct Opts {
 /// ("Sol MacBook Pro"), , Bonjour, 
    pub name: String,
    pub on_change: Option<OnChange>,
 ///. None = (0.0.0.0). 127.0.0.1: macOS , 
    pub bind: Option<IpAddr>,
 /// Bonjour. 
    pub bonjour: bool,
}

/// " › "
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub enabled: bool,
    pub running: bool,
    pub port: Option<u16>,
 /// 
    pub hosts: Vec<String>,
    pub name: String,
 /// (,......)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub devices: Vec<DeviceView>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceView {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub paired_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<i64>,
 /// ()
    pub online: bool,
}

/// 
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingView {
 /// `nexusvl://pair?...`
    pub uri: String,
 /// 6 
    pub code: String,
 /// 
    pub expires_at: i64,
 /// 6 5 , (, , )
    pub void: bool,
 /// 6 
    pub left: u32,
}

/// : 6 ,. 
struct Pairing {
    gen: u64,
    qr: String,
    digits: String,
    expires: i64,
 /// (128 , , )
    qr_wrong: u32,
 /// 6 ( SPAKE2 : )
    tries: u32,
 /// 6 , : 
    void: bool,
}

/// 6 (, )
struct Session {
    gen: u64,
    key: Vec<u8>,
    msg_phone: Vec<u8>,
    msg_desktop: Vec<u8>,
    until: i64,
}

struct Running {
    port: u16,
    hosts: Vec<String>,
    cancel: CancellationToken,
 /// Bonjour ; 
    advert: Option<bonjour::Advert>,
}

pub(crate) struct Shared {
    core: Core,
    dir: PathBuf,
    opts: Opts,
    store: Mutex<Store>,
    pairing: Mutex<Option<Pairing>>,
    sessions: Mutex<HashMap<String, Session>>,
    run: Mutex<Option<Running>>,
 /// , 
    revoked: watch::Sender<u64>,
 /// 
    online: Mutex<HashMap<String, usize>>,
 /// ""()
    seen_saved: Mutex<HashMap<String, i64>>,
 /// 
    error: Mutex<Option<String>>,
    next_gen: std::sync::atomic::AtomicU64,
}

///. 
#[derive(Clone)]
pub struct Remote(pub(crate) Arc<Shared>);

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

impl Remote {
 /// (`<>/remote/state.json`), 
    pub fn new(core: Core, opts: Opts) -> Remote {
        let dir = core.paths.data.join("remote");
        let store = Store::load(&dir);
        let (revoked, _) = watch::channel(0);
        Remote(Arc::new(Shared {
            core,
            dir,
            opts,
            store: Mutex::new(store),
            pairing: Mutex::new(None),
            sessions: Mutex::new(HashMap::new()),
            run: Mutex::new(None),
            revoked,
            online: Mutex::new(HashMap::new()),
            seen_saved: Mutex::new(HashMap::new()),
            error: Mutex::new(None),
            next_gen: std::sync::atomic::AtomicU64::new(1),
        }))
    }

 /// :. (" › "), 
    pub async fn start_if_enabled(&self) {
        if !self.0.store.lock().unwrap().enabled {
            return;
        }
        if let Err(e) = self.listen().await {
 tracing::warn!(": {e:#}");
            *self.0.error.lock().unwrap() = Some(e.to_string());
        }
    }

 /// ""
    pub async fn set_enabled(&self, on: bool) -> Result<Status> {
        if on {
            self.listen().await?;
            let mut st = self.0.store.lock().unwrap();
            st.enabled = true;
            st.save(&self.0.dir)?;
        } else {
            self.stop();
            let mut st = self.0.store.lock().unwrap();
            st.enabled = false;
            st.save(&self.0.dir)?;
        }
        *self.0.error.lock().unwrap() = None;
        self.0.changed();
        Ok(self.status())
    }

    pub fn status(&self) -> Status {
        let s = &self.0;
        let st = s.store.lock().unwrap();
        let run = s.run.lock().unwrap();
        let online = s.online.lock().unwrap();
        Status {
            enabled: st.enabled,
            running: run.is_some(),
            port: run.as_ref().map(|r| r.port),
            hosts: run.as_ref().map(|r| r.hosts.clone()).unwrap_or_default(),
            name: s.opts.name.clone(),
            error: s.error.lock().unwrap().clone(),
            devices: st
                .devices
                .iter()
                .map(|d| DeviceView { id: d.id.clone(), name: d.name.clone(), platform: d.platform.clone(), paired_at: d.paired_at, last_seen: d.last_seen, online: online.get(&d.id).is_some_and(|n| *n > 0) })
                .collect(),
        }
    }

 /// ; , , `refresh`. 
    pub fn pairing(&self, refresh: bool) -> Result<PairingView> {
        let s = &self.0;
        let (port, hosts) = {
            let run = s.run.lock().unwrap();
            let r = run.as_ref().ok_or_else(|| coded(code::PAIR_CLOSED, tr!("Turn on “Let phones connect to this computer” first")))?;
            (r.port, r.hosts.clone())
        };
        let fp = tls::fingerprint_of(&s.dir)?;
        let mut p = s.pairing.lock().unwrap();
        let stale = p.as_ref().is_none_or(|x| x.expires <= now_ms());
        if refresh || stale {
            *p = Some(Pairing {
                gen: s.next_gen.fetch_add(1, std::sync::atomic::Ordering::SeqCst),
                qr: proto::random_b64(16),
                digits: six_digits(),
                expires: now_ms() + proto::PAIR_TTL_MS,
                qr_wrong: 0,
                tries: 0,
                void: false,
            });
            s.sessions.lock().unwrap().clear();
        }
        let x = p.as_ref().unwrap();
        let link = PairLink { hosts, port, fp, code: x.qr.clone(), name: s.opts.name.clone() };
        Ok(PairingView { uri: link.to_uri(), code: x.digits.clone(), expires_at: x.expires, void: x.void, left: proto::PAIR_MAX_TRIES.saturating_sub(x.tries) })
    }

 /// : , 
    pub fn revoke(&self, id: &str) -> Result<()> {
        let s = &self.0;
        {
            let mut st = s.store.lock().unwrap();
            let n = st.devices.len();
            st.devices.retain(|d| d.id != id);
            if st.devices.len() == n {
                return Err(coded(code::NOT_FOUND, tr!("Phone not found")));
            }
            st.save(&s.dir)?;
        }
        s.revoked.send_modify(|g| *g += 1);
        s.changed();
        Ok(())
    }

 /// (, ). , 
    pub fn stop(&self) {
        let s = &self.0;
        if let Some(r) = s.run.lock().unwrap().take() {
            r.cancel.cancel();
 // Bonjour 
            drop(r.advert);
 tracing::info!("( {})", r.port);
        }
        *s.pairing.lock().unwrap() = None;
        s.sessions.lock().unwrap().clear();
    }

 /// ()
    pub fn fingerprint(&self) -> Result<String> {
        tls::fingerprint_of(&self.0.dir)
    }

    async fn listen(&self) -> Result<()> {
        let s = self.0.clone();
        if s.run.lock().unwrap().is_some() {
            return Ok(());
        }
        let (config, fp) = tls::load_or_create(&s.dir).context(tr!("The security certificate isn’t ready"))?;
        let ip = s.opts.bind.unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
        let saved = s.store.lock().unwrap().port;
 // (), , 
        let mut tcp = None;
        for port in [saved.unwrap_or(proto::DEFAULT_PORT), proto::DEFAULT_PORT, 0] {
            if let Ok(l) = tokio::net::TcpListener::bind(SocketAddr::new(ip, port)).await {
                tcp = Some(l);
                break;
            }
        }
        let tcp = tcp.ok_or_else(|| anyhow!(tr!("Couldn’t find a free port")))?;
        let port = tcp.local_addr()?.port();
        if saved != Some(port) {
            let mut st = s.store.lock().unwrap();
            st.port = Some(port);
            st.save(&s.dir)?;
        }
        let hosts = if ip.is_loopback() { vec![ip.to_string()] } else { lan_hosts() };
        let cancel = CancellationToken::new();
        let listener = tls::Listener::spawn(tcp, config, cancel.clone());
        let app = routes::router(self.clone());
        {
            let c = cancel.clone();
            tokio::spawn(async move {
                let r = axum::serve(listener, app).with_graceful_shutdown(async move { c.cancelled().await }).await;
                if let Err(e) = r {
 tracing::warn!(": {e}");
                }
            });
        }
        let advert = if s.opts.bonjour {
            match bonjour::Advert::register(&s.opts.name, port, &fp) {
                Ok(m) => Some(m),
                Err(e) => {
 // , 
 tracing::warn!("Bonjour : {e:#}");
                    None
                }
            }
        } else {
            None
        };
 tracing::info!(": {port}, {hosts:?}");
        *s.run.lock().unwrap() = Some(Running { port, hosts, cancel, advert });
        Ok(())
    }
}

impl Shared {
    fn changed(&self) {
        if let Some(f) = &self.opts.on_change {
            f();
        }
    }

 /// → ; ""()
    fn device_by_token(&self, token: &str) -> Option<Device> {
        let h = proto::token_hash(token);
        let now = now_ms();
        let (dev, save) = {
            let mut st = self.store.lock().unwrap();
            let d = st.devices.iter_mut().find(|d| proto::same(&d.token_hash, &h))?;
            d.last_seen = Some(now);
            let mut saved = self.seen_saved.lock().unwrap();
            let save = saved.get(&d.id).is_none_or(|t| now - t > 60_000);
            if save {
                saved.insert(d.id.clone(), now);
            }
            (d.clone(), save)
        };
        if save {
            let st = self.store.lock().unwrap();
            if let Err(e) = st.save(&self.dir) {
 tracing::warn!(": {e}");
            }
            drop(st);
            self.changed();
        }
        Some(dev)
    }

    fn has_device(&self, id: &str) -> bool {
        self.store.lock().unwrap().devices.iter().any(|d| d.id == id)
    }

    fn set_online(&self, id: &str, delta: isize) {
        {
            let mut m = self.online.lock().unwrap();
            let n = m.entry(id.to_string()).or_default();
            *n = (*n as isize + delta).max(0) as usize;
        }
        self.changed();
    }

    fn cancel_token(&self) -> Option<CancellationToken> {
        self.run.lock().unwrap().as_ref().map(|r| r.cancel.clone())
    }

 /// : , , 
    fn add_device(&self, phone: &PhoneHello) -> Result<proto::Paired> {
        let token = proto::random_b64(32);
        let platform = match phone.platform.trim().to_ascii_lowercase().as_str() {
            p @ ("ios" | "android") => p.to_string(),
            _ => "other".to_string(),
        };
        let name = clean_name(&phone.name).unwrap_or_else(|| match platform.as_str() {
            "ios" => "iPhone".to_string(),
            "android" => tr!("Android phone"),
            _ => tr!("Phone"),
        });
        let dev = Device { id: proto::random_b64(6), name, platform, token_hash: proto::token_hash(&token), paired_at: now_ms(), last_seen: Some(now_ms()) };
        {
            let mut st = self.store.lock().unwrap();
            st.devices.push(dev.clone());
            st.save(&self.dir)?;
        }
        *self.pairing.lock().unwrap() = None;
        self.sessions.lock().unwrap().clear();
 tracing::info!(": {}({})", dev.name, dev.platform);
        self.changed();
        Ok(proto::Paired { token, device: dev.id, name: self.opts.name.clone() })
    }
}

/// : , 40 
fn clean_name(s: &str) -> Option<String> {
    let t: String = s.chars().filter(|c| !c.is_control()).take(40).collect();
    let t = t.trim().to_string();
    (!t.is_empty()).then_some(t)
}

fn six_digits() -> String {
    use rand::Rng;
    format!("{:06}", rand::rng().random_range(0..1_000_000u32))
}

/// : IPv4, 169.254 ; 
fn lan_hosts() -> Vec<String> {
    let mut v: Vec<(bool, String)> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.ip() {
            IpAddr::V4(a) if !a.is_loopback() && !a.is_link_local() && !a.is_unspecified() => Some((a.is_private(), a.to_string())),
            _ => None,
        })
        .collect();
    v.sort_by_key(|(private, _)| !*private);
    v.dedup_by(|a, b| a.1 == b.1);
    v.into_iter().map(|(_, h)| h).take(4).collect()
}

/// ("Sol MacBook Pro"): macOS "", 
pub fn computer_name() -> String {
    #[cfg(target_os = "macos")]
    if let Ok(o) = std::process::Command::new("/usr/sbin/scutil").args(["--get", "ComputerName"]).output() {
        let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
        if o.status.success() && !s.is_empty() {
            return s;
        }
    }
    std::process::Command::new("hostname")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().trim_end_matches(".local").to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "NexusVL".into())
}

#[cfg(test)]
mod tests;
