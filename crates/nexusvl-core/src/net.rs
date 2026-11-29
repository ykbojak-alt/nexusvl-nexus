//! : ( / / ) HTTP. 
//!
//! reqwest "" HTTP, HTTPS , "", 
//! localhost; aria2c, ffmpeg. , / TUN , 
//! M3U8 (DIAGNOSIS 6 ). (macOS `scutil --proxy`; Windows 
//! Internet Settings; Linux , GNOME gsettings, KDE kioslaverc), 
//! "", reqwest, aria2c, ffmpeg, yt-dlp : 
//! - reqwest: `Proxy::http/https` + 
//! - aria2c: `--all-proxy` + `--no-proxy`(aria2 HTTP )
//! - ffmpeg / ffprobe / yt-dlp: `http_proxy`, `https_proxy`, `no_proxy` 
//! - yt-dlp `--proxy`, "" `--proxy ""`
//!
//!. 

use crate::config::Settings;
use serde::Serialize;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// HTTP ( reqwest )
pub use reqwest::Client as HttpClient;

/// Chrome UA: UA 403. 
pub const UA: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/129.0 Safari/537.36";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
 /// 
    System,
 /// 
    Off,
 /// 
    Manual,
}

impl Mode {
    pub fn parse(s: &str) -> Mode {
        match s.trim() {
            "none" | "off" | "direct" => Mode::Off,
            "manual" => Mode::Manual,
            _ => Mode::System,
        }
    }
}

/// (macOS `scutil --proxy`, Windows , Linux / GNOME / KDE ). 
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SystemProxy {
    /// "127.0.0.1:6152"
    pub http: Option<String>,
    pub https: Option<String>,
    pub socks: Option<String>,
 /// ("")
    pub exceptions: Vec<String>,
 /// "(PAC)": NexusVL PAC, 
    pub pac: bool,
}

/// `scutil --proxy`. 
pub fn parse_scutil(text: &str) -> SystemProxy {
    let mut kv = std::collections::HashMap::new();
    let mut exceptions = vec![];
    let mut in_exc = false;
    for l in text.lines().map(str::trim) {
        if l.starts_with("ExceptionsList") {
            in_exc = true;
            continue;
        }
        if in_exc {
            if l.starts_with('}') {
                in_exc = false;
            } else if let Some((_, v)) = l.split_once(" : ") {
                exceptions.push(v.trim().to_string());
            }
            continue;
        }
        if let Some((k, v)) = l.split_once(" : ") {
            kv.insert(k.trim().to_string(), v.trim().to_string());
        }
    }
    let on = |k: &str| kv.get(k).map(|v| v == "1").unwrap_or(false);
    let hp = |enable: &str, host: &str, port: &str| -> Option<String> {
        if !on(enable) {
            return None;
        }
        let h = kv.get(host).filter(|h| !h.is_empty())?;
        Some(match kv.get(port) {
            Some(p) if !p.is_empty() && p != "0" => format!("{h}:{p}"),
            _ => h.clone(),
        })
    };
    SystemProxy {
        http: hp("HTTPEnable", "HTTPProxy", "HTTPPort"),
        https: hp("HTTPSEnable", "HTTPSProxy", "HTTPSPort"),
        socks: hp("SOCKSEnable", "SOCKSProxy", "SOCKSPort"),
        exceptions,
        pac: on("ProxyAutoConfigEnable"),
    }
}

#[cfg(target_os = "macos")]
fn read_system() -> Option<SystemProxy> {
    let out = std::process::Command::new("/usr/sbin/scutil").arg("--proxy").stdin(std::process::Stdio::null()).output().ok()?;
    out.status.success().then(|| parse_scutil(&String::from_utf8_lossy(&out.stdout)))
}

/// Windows: " › › "(`HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings`). 
/// (), 
#[cfg(windows)]
fn read_system() -> Option<SystemProxy> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let env = from_env(|k| std::env::var(k).ok());
    let Ok(k) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings") else { return Some(env) };
    let enable: u32 = k.get_value("ProxyEnable").unwrap_or(0);
    let server: String = k.get_value("ProxyServer").unwrap_or_default();
    let bypass: String = k.get_value("ProxyOverride").unwrap_or_default();
    let pac: String = k.get_value("AutoConfigURL").unwrap_or_default();
    let sys = parse_windows(enable != 0, &server, &bypass, &pac);
    if sys.http.is_none() && sys.https.is_none() && sys.socks.is_none() && (env.http.is_some() || env.https.is_some() || env.socks.is_some()) {
        return Some(SystemProxy { pac: sys.pac, ..env });
    }
    Some(sys)
}

/// Linux: (`http_proxy` , , ); : 
/// KDE KDE (`~/.config/kioslaverc`), GNOME (`gsettings`, Ubuntu, Fedora ), 
/// gsettings 
#[cfg(all(unix, not(target_os = "macos")))]
fn read_system() -> Option<SystemProxy> {
    let env = from_env(|k| std::env::var(k).ok());
    if env.http.is_some() || env.https.is_some() || env.socks.is_some() {
        return Some(env);
    }
    let kde_first = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_ascii_uppercase().contains("KDE"));
    let gnome = || {
        let out = std::process::Command::new("gsettings").args(["list-recursively", "org.gnome.system.proxy"]).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output().ok()?;
        out.status.success().then(|| parse_gsettings(&String::from_utf8_lossy(&out.stdout))).flatten()
    };
    let kde = || {
        let home = crate::util::home_dir();
        let cfg = std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home.join(".config"));
        parse_kioslaverc(&std::fs::read_to_string(cfg.join("kioslaverc")).ok()?)
    };
    let found = if kde_first { kde().or_else(gnome) } else { gnome().or_else(kde) };
    Some(found.unwrap_or(env))
}

#[cfg(not(any(unix, windows)))]
fn read_system() -> Option<SystemProxy> {
    Some(from_env(|k| std::env::var(k).ok()))
}

/// "http://127.0.0.1:7890/"→"127.0.0.1:7890"(, )
fn host_port(u: &str) -> String {
    let u = u.trim();
    let u = u.split_once("://").map(|(_, r)| r).unwrap_or(u);
    u.trim_end_matches('/').to_string()
}

/// : `http_proxy`, `https_proxy`, `all_proxy`(socks socks), `no_proxy`, 
pub fn from_env(get: impl Fn(&str) -> Option<String>) -> SystemProxy {
    let env = |ks: &[&str]| ks.iter().find_map(|k| get(k).filter(|v| !v.trim().is_empty()));
    let all = env(&["all_proxy", "ALL_PROXY"]);
    let all_socks = all.as_deref().is_some_and(|a| a.trim().to_ascii_lowercase().starts_with("socks"));
    let (all_http, socks) = match all {
        Some(a) if all_socks => (None, Some(host_port(&a))),
        Some(a) => (Some(host_port(&a)), None),
        None => (None, None),
    };
    SystemProxy {
        http: env(&["http_proxy", "HTTP_PROXY"]).map(|u| host_port(&u)).or_else(|| all_http.clone()),
        https: env(&["https_proxy", "HTTPS_PROXY"]).map(|u| host_port(&u)).or(all_http),
        socks,
        exceptions: env(&["no_proxy", "NO_PROXY"]).map(|v| v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect()).unwrap_or_default(),
        pac: false,
    }
}

/// Windows. `server` : `127.0.0.1:7890`(), 
/// `http=127.0.0.1:7890;https=127.0.0.1:7890;socks=127.0.0.1:7891`("socks=" SOCKS, socks5 ). 
/// `bypass`(ProxyOverride): `<local>` , , ; `127.*`, `192.168.*`. 
/// `pac` AutoConfigURL(PAC ), NexusVL PAC, ( macOS )
pub fn parse_windows(enable: bool, server: &str, bypass: &str, pac: &str) -> SystemProxy {
    let mut p = SystemProxy { pac: !pac.trim().is_empty(), ..Default::default() };
    if !enable || server.trim().is_empty() {
        return p;
    }
    if server.contains('=') {
        for part in server.split(';').map(str::trim).filter(|x| !x.is_empty()) {
            let Some((k, v)) = part.split_once('=') else { continue };
            let v = host_port(v);
            if v.is_empty() {
                continue;
            }
            match k.trim().to_ascii_lowercase().as_str() {
                "http" => p.http = Some(v),
                "https" => p.https = Some(v),
                "socks" => p.socks = Some(v),
                _ => {}
            }
        }
    } else {
        let v = host_port(server.split(';').next().unwrap_or(""));
        p.http = Some(v.clone());
        p.https = Some(v);
    }
    p.exceptions = bypass.split(';').map(str::trim).filter(|e| !e.is_empty() && *e != "<local>").map(wildcard_net).collect();
    p
}

/// `127.*` → `127.0.0.0/8`, `192.168.*` → `192.168.0.0/16`(reqwest, aria2 , ); 
fn wildcard_net(e: &str) -> String {
    let Some(head) = e.strip_suffix(".*") else { return e.to_string() };
    let parts: Vec<&str> = head.split('.').collect();
    if parts.is_empty() || parts.len() > 3 || !parts.iter().all(|x| x.parse::<u8>().is_ok()) {
        return e.to_string();
    }
    let mut oct: Vec<&str> = parts.clone();
    oct.resize(4, "0");
    format!("{}/{}", oct.join("."), parts.len() * 8)
}

/// GNOME (`gsettings list-recursively org.gnome.system.proxy` ). 
/// mode none ; auto() PAC; manual , ignore-hosts. 
/// mode () None
pub fn parse_gsettings(text: &str) -> Option<SystemProxy> {
    let mut kv = std::collections::HashMap::new();
    for l in text.lines() {
        let mut it = l.trim().splitn(3, ' ');
        let (Some(schema), Some(key), Some(val)) = (it.next(), it.next(), it.next()) else { continue };
        kv.insert(format!("{schema} {key}"), val.trim().to_string());
    }
    let unq = |v: &str| v.trim().trim_matches('\'').to_string();
    let mode = unq(kv.get("org.gnome.system.proxy mode")?);
    let mut p = SystemProxy::default();
    match mode.as_str() {
        "manual" => {}
        "auto" => {
            p.pac = true;
            return Some(p);
        }
        _ => return Some(p),
    }
    let hp = |proto: &str| -> Option<String> {
        let host = unq(kv.get(&format!("org.gnome.system.proxy.{proto} host"))?);
        if host.is_empty() {
            return None;
        }
 // : "8080""uint32 8080"
        let port = kv.get(&format!("org.gnome.system.proxy.{proto} port")).and_then(|v| v.split_whitespace().last()).and_then(|v| v.parse::<u32>().ok()).filter(|p| *p > 0);
        Some(match port {
            Some(port) => format!("{}:{port}", host_port(&host)),
            None => host_port(&host),
        })
    };
    p.http = hp("http");
    p.https = hp("https");
    p.socks = hp("socks");
    if let Some(list) = kv.get("org.gnome.system.proxy ignore-hosts") {
        p.exceptions = list.trim_start_matches("@as").trim().trim_start_matches('[').trim_end_matches(']').split(',').map(unq).filter(|x| !x.is_empty()).collect();
    }
    Some(p)
}

/// KDE (`~/.config/kioslaverc` [Proxy Settings]). ProxyType: 0 , 1 , 2 PAC , 3 ( PAC), 
/// 4 (, ). `http://127.0.0.1 8080`() `http://127.0.0.1:8080`. 
/// [Proxy Settings] None
pub fn parse_kioslaverc(text: &str) -> Option<SystemProxy> {
    let mut in_sec = false;
    let mut kv = std::collections::HashMap::new();
    for l in text.lines().map(str::trim) {
        if l.starts_with('[') {
            in_sec = l == "[Proxy Settings]";
            continue;
        }
        if in_sec {
            if let Some((k, v)) = l.split_once('=') {
                kv.insert(k.trim().to_string(), v.trim().to_string());
            }
        }
    }
    if kv.is_empty() {
        return None;
    }
    let mut p = SystemProxy::default();
    match kv.get("ProxyType").map(String::as_str) {
        Some("1") => {}
        Some("2") | Some("3") => {
            p.pac = true;
            return Some(p);
        }
        _ => return Some(p),
    }
    let hp = |k: &str| -> Option<String> {
        let v = kv.get(k)?.trim();
        if v.is_empty() {
            return None;
        }
        let v = host_port(v);
        Some(match v.split_once(' ') {
            Some((h, port)) if !port.trim().is_empty() && port.trim() != "0" => format!("{h}:{}", port.trim()),
            Some((h, _)) => h.to_string(),
            None => v,
        })
    };
    p.http = hp("httpProxy");
    p.https = hp("httpsProxy");
    p.socks = hp("socksProxy");
 // ReversedException=true "", NexusVL , 
    if kv.get("ReversedException").map(String::as_str) != Some("true") {
        p.exceptions = kv.get("NoProxyFor").map(|v| v.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()).unwrap_or_default();
    }
    Some(p)
}

type SysCache = Mutex<Option<(Instant, Option<SystemProxy>)>>;
static SYS: once_cell::sync::Lazy<SysCache> = once_cell::sync::Lazy::new(|| Mutex::new(None));
const SYS_TTL: Duration = Duration::from_secs(30);

/// (30 ; None). 
pub fn system_proxy() -> Option<SystemProxy> {
    let mut g = SYS.lock().unwrap();
    if let Some((t, v)) = g.as_ref() {
        if t.elapsed() < SYS_TTL {
            return v.clone();
        }
    }
    let v = read_system();
    *g = Some((Instant::now(), v.clone()));
    v
}

///. 
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Effective {
    /// system / manual / none
    pub mode: &'static str,
 /// http:// : `http://host:port` `socks5://host:port`; None = 
    pub http: Option<String>,
 /// https:// 
    pub https: Option<String>,
 /// ( `*.local` `.local`, localhost)
    #[serde(rename = "noProxy")]
    pub no_proxy: Vec<String>,
 /// (scutil ): reqwest 
    #[serde(skip)]
    pub unknown: bool,
 /// PAC, NexusVL 
    pub pac: bool,
}

impl Effective {
    pub fn direct() -> Effective {
        Effective { mode: "none", http: None, https: None, no_proxy: vec![], unknown: false, pac: false }
    }
 /// aria2c / ffmpeg HTTP ( socks)
    pub fn http_only(&self) -> Option<&str> {
        self.https.as_deref().or(self.http.as_deref()).filter(|u| u.starts_with("http://") || u.starts_with("https://"))
    }
    pub fn no_proxy_list(&self) -> String {
        self.no_proxy.join(",")
    }
 /// ()
    pub fn active(&self) -> bool {
        self.http.is_some() || self.https.is_some()
    }
}

/// "127.0.0.1:6152"→"http://127.0.0.1:6152";. 
fn with_scheme(s: &str, scheme: &str) -> String {
    if s.contains("://") {
        s.to_string()
    } else {
        format!("{scheme}://{s}")
    }
}

fn normalize_exceptions(list: &[String]) -> Vec<String> {
    let mut out: Vec<String> = list
        .iter()
        .map(|e| e.trim())
        .filter(|e| !e.is_empty() && *e != "*")
        .map(|e| e.strip_prefix('*').unwrap_or(e).to_string())
        .collect();
    for d in ["localhost", "127.0.0.1", "::1"] {
        if !out.iter().any(|x| x == d) {
            out.push(d.to_string());
        }
    }
    out
}

///. 
pub fn effective(s: &Settings) -> Effective {
    effective_from(&s.proxy_mode, &s.proxy_url)
}

pub fn effective_from(mode: &str, manual: &str) -> Effective {
    match Mode::parse(mode) {
        Mode::Off => Effective::direct(),
        Mode::Manual => {
            let u = manual.trim();
            if u.is_empty() {
                return Effective { mode: "manual", ..Effective::direct() };
            }
            let u = with_scheme(u, "http");
            Effective { mode: "manual", http: Some(u.clone()), https: Some(u), no_proxy: normalize_exceptions(&[]), unknown: false, pac: false }
        }
        Mode::System => match system_proxy() {
            None => Effective { mode: "system", unknown: true, ..Effective::direct() },
            Some(sp) => {
                let socks = sp.socks.as_deref().map(|x| with_scheme(x, "socks5"));
                let http = sp.http.as_deref().map(|x| with_scheme(x, "http")).or_else(|| socks.clone());
                let https = sp.https.as_deref().map(|x| with_scheme(x, "http")).or_else(|| socks.clone());
                Effective { mode: "system", http, https, no_proxy: normalize_exceptions(&sp.exceptions), unknown: false, pac: sp.pac }
            }
        },
    }
}

/// HTTP (M3U8, HEAD, , ). 
pub fn build_client(s: &Settings) -> reqwest::Client {
    build_with(&effective(s))
}

pub fn build_with(eff: &Effective) -> reqwest::Client {
    let mut b = reqwest::Client::builder().user_agent(UA).connect_timeout(Duration::from_secs(15));
    if eff.unknown {
 // : reqwest (macos-system-configuration / )
    } else if !eff.active() {
        b = b.no_proxy();
    } else {
        let np = || reqwest::NoProxy::from_string(&eff.no_proxy_list());
        if let Some(Ok(p)) = eff.http.as_deref().map(reqwest::Proxy::http) {
            b = b.proxy(p.no_proxy(np()));
        }
        if let Some(Ok(p)) = eff.https.as_deref().map(reqwest::Proxy::https) {
            b = b.proxy(p.no_proxy(np()));
        }
    }
    #[cfg(any(target_os = "ios", target_os = "android"))]
    if let Some(tls) = platform_tls() {
        b = b.use_preconfigured_tls(tls);
    }
    b.build().unwrap_or_else(|_| reqwest::Client::new())
}

// ------------------------------------------------------------------ 

/// Android Kotlin (JNI Context, crates/nexusvl-mobile NexusVLTls). 
/// ; ( adb shell , JVM) Mozilla (webpki-roots), 
/// panic. iOS , 
#[cfg(target_os = "android")]
static PLATFORM_TLS_READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Android: (nexusvl-mobile JNI ). Core , Core 
#[cfg(target_os = "android")]
pub fn set_platform_tls_ready() {
    PLATFORM_TLS_READY.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// : platform()/ webpki( Mozilla ). , 
pub fn tls_kind() -> &'static str {
    #[cfg(target_os = "ios")]
    return "platform";
    #[cfg(target_os = "android")]
    return if PLATFORM_TLS_READY.load(std::sync::atomic::Ordering::SeqCst) { "platform" } else { "webpki" };
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    return "webpki";
}

/// rustls. reqwest 0.12 ring, 
#[cfg(any(target_os = "ios", target_os = "android"))]
fn platform_tls() -> Option<rustls::ClientConfig> {
    use rustls_platform_verifier::BuilderVerifierExt;
    if tls_kind() != "platform" {
        return None;
    }
    let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
    let r = rustls::ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().map_err(|e| e.to_string()).and_then(|b| b.with_platform_verifier().map_err(|e| e.to_string()));
    match r {
        Ok(b) => Some(b.with_no_client_auth()),
        Err(e) => {
 tracing::warn!(", : {e}");
            None
        }
    }
}

/// (yt-dlp, ffmpeg, ffprobe, aria2c). "". 
pub fn apply_env(c: &mut tokio::process::Command, eff: &Effective) {
    if eff.unknown {
        return;
    }
    for k in ["http_proxy", "HTTP_PROXY", "https_proxy", "HTTPS_PROXY", "all_proxy", "ALL_PROXY", "no_proxy", "NO_PROXY"] {
        c.env_remove(k);
    }
    if let Some(h) = &eff.http {
        c.env("http_proxy", h);
    }
    if let Some(h) = &eff.https {
        c.env("https_proxy", h);
    }
    if eff.active() {
        c.env("no_proxy", eff.no_proxy_list());
    }
}

/// aria2c. aria2 socks, socks. 
pub fn aria2_args(eff: &Effective) -> Vec<String> {
    if eff.unknown {
        return vec![];
    }
    match eff.http_only() {
        Some(p) => vec![format!("--all-proxy={p}"), format!("--no-proxy={}", eff.no_proxy_list())],
 // : aria2 ( http_proxy )
        None => vec!["--all-proxy=".into()],
    }
}

/// yt-dlp : → `--proxy `; → `--proxy ""`; → ( + ). 
pub fn ytdlp_args(eff: &Effective) -> Vec<String> {
    match eff.mode {
        "manual" => eff.https.clone().map(|u| vec!["--proxy".to_string(), u]).unwrap_or_default(),
        "none" => vec!["--proxy".into(), String::new()],
        _ => vec![],
    }
}

/// :. 
pub fn status(s: &Settings) -> serde_json::Value {
    let eff = effective(s);
    serde_json::json!({
        "mode": eff.mode,
        "http": eff.http,
        "https": eff.https,
        "noProxy": eff.no_proxy,
        "pac": eff.pac,
        "system": system_proxy(),
        "aria2": eff.http_only().is_some() || !eff.active(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

 // : (Surge)`scutil --proxy` 
    const SURGE: &str = "<dictionary> {
  ExceptionsList : <array> {
    0 : 127.0.0.1
    1 : 192.168.0.0/16
    2 : 10.0.0.0/8
    3 : 172.16.0.0/12
    4 : 100.64.0.0/10
    5 : localhost
    6 : *.local
    7 : *.ts.net
  }
  ExcludeSimpleHostnames : 1
  FTPPassive : 1
  HTTPEnable : 1
  HTTPPort : 6152
  HTTPProxy : 127.0.0.1
  HTTPSEnable : 1
  HTTPSPort : 6152
  HTTPSProxy : 127.0.0.1
  ProxyAutoConfigEnable : 0
  ProxyAutoDiscoveryEnable : 0
  SOCKSEnable : 0
}";

    #[test]
    fn scutil() {
        let p = parse_scutil(SURGE);
        assert_eq!(p.http.as_deref(), Some("127.0.0.1:6152"));
        assert_eq!(p.https.as_deref(), Some("127.0.0.1:6152"));
        assert_eq!(p.socks, None);
        assert_eq!(p.exceptions.len(), 8);
        assert_eq!(p.exceptions[6], "*.local");
        assert!(!p.pac);
 // 
        let off = parse_scutil("<dictionary> {\n  HTTPEnable : 0\n  HTTPSEnable : 0\n}");
        assert_eq!(off, SystemProxy::default());
 // socks
        let s = parse_scutil("<dictionary> {\n  SOCKSEnable : 1\n  SOCKSPort : 1080\n  SOCKSProxy : 10.0.0.2\n}");
        assert_eq!(s.socks.as_deref(), Some("10.0.0.2:1080"));
    }

    #[test]
    fn modes() {
        let manual = Settings { proxy_mode: "manual".into(), proxy_url: "127.0.0.1:7890".into(), ..Default::default() };
        let e = effective(&manual);
        assert_eq!(e.https.as_deref(), Some("http://127.0.0.1:7890"));
        assert_eq!(aria2_args(&e), vec!["--all-proxy=http://127.0.0.1:7890".to_string(), "--no-proxy=localhost,127.0.0.1,::1".to_string()]);
        assert_eq!(ytdlp_args(&e), vec!["--proxy".to_string(), "http://127.0.0.1:7890".to_string()]);
        let socks = Settings { proxy_mode: "manual".into(), proxy_url: "socks5://127.0.0.1:1080".into(), ..Default::default() };
        let e = effective(&socks);
 // aria2 socks: ()
        assert_eq!(e.http_only(), None);
        assert_eq!(aria2_args(&e), vec!["--all-proxy=".to_string()]);
        assert_eq!(ytdlp_args(&e)[1], "socks5://127.0.0.1:1080");
        let off = Settings { proxy_mode: "none".into(), ..Default::default() };
        let e = effective(&off);
        assert!(!e.active());
        assert_eq!(ytdlp_args(&e), vec!["--proxy".to_string(), String::new()]);
        assert_eq!(aria2_args(&e), vec!["--all-proxy=".to_string()]);
 // : 
        assert!(!effective(&Settings { proxy_mode: "manual".into(), ..Default::default() }).active());
    }

    #[test]
    fn exceptions_normalized() {
        let ex = normalize_exceptions(&["*.local".into(), "192.168.0.0/16".into(), "localhost".into(), "*".into()]);
        assert_eq!(ex, vec![".local", "192.168.0.0/16", "localhost", "127.0.0.1", "::1"]);
    }

 /// (unix env, Windows cmd /c set)
    fn env_cmd() -> tokio::process::Command {
        if cfg!(windows) {
            let mut c = tokio::process::Command::new("cmd");
            c.args(["/c", "set"]);
            c
        } else {
            tokio::process::Command::new("/usr/bin/env")
        }
    }

    #[tokio::test]
    async fn env_for_children() {
        let e = Effective { mode: "system", http: Some("http://127.0.0.1:6152".into()), https: Some("http://127.0.0.1:6152".into()), no_proxy: vec![".local".into(), "localhost".into()], unknown: false, pac: false };
        let mut c = env_cmd();
        apply_env(&mut c, &e);
        let out = c.output().await.unwrap();
        let s = String::from_utf8_lossy(&out.stdout);
        assert!(s.contains("https_proxy=http://127.0.0.1:6152"), "{s}");
        assert!(s.contains("no_proxy=.local,localhost"), "{s}");
 // : 
        let mut c = env_cmd();
        c.env("HTTPS_PROXY", "http://x:1");
        apply_env(&mut c, &Effective::direct());
        let s = String::from_utf8_lossy(&c.output().await.unwrap().stdout).to_string();
        assert!(!s.to_lowercase().contains("https_proxy"), "{s}");
    }

    #[test]
    fn windows_settings() {
 // (Clash, v2rayN ); <local> , , 127.* 
        let p = parse_windows(true, "127.0.0.1:7890", "localhost;127.*;10.*;172.16.*;192.168.*;*.local;<local>", "");
        assert_eq!((p.http.as_deref(), p.https.as_deref(), p.socks.as_deref()), (Some("127.0.0.1:7890"), Some("127.0.0.1:7890"), None));
        assert_eq!(p.exceptions, vec!["localhost", "127.0.0.0/8", "10.0.0.0/8", "172.16.0.0/16", "192.168.0.0/16", "*.local"]);
        assert!(!p.pac);
 // 
        let p = parse_windows(true, "http=127.0.0.1:8080;https=127.0.0.1:8443;ftp=x:21;socks=127.0.0.1:1080", "", "");
        assert_eq!((p.http.as_deref(), p.https.as_deref(), p.socks.as_deref()), (Some("127.0.0.1:8080"), Some("127.0.0.1:8443"), Some("127.0.0.1:1080")));
 // socks: http, https socks(effective socks5)
        let p = parse_windows(true, "socks=127.0.0.1:1080", "", "");
        assert_eq!((p.http, p.socks.as_deref()), (None, Some("127.0.0.1:1080")));
 // 
        assert_eq!(parse_windows(true, "http://127.0.0.1:7890/", "", "").https.as_deref(), Some("127.0.0.1:7890"));
 // : ()
        assert_eq!(parse_windows(false, "127.0.0.1:7890", "localhost", ""), SystemProxy::default());
 // ""(PAC)
        let p = parse_windows(false, "", "", "http://wpad/proxy.pac");
        assert!(p.pac && p.http.is_none());
    }

    #[test]
    fn gnome_settings() {
 // Ubuntu 22.04 `gsettings list-recursively org.gnome.system.proxy` 
        let manual = "org.gnome.system.proxy use-same-proxy true
org.gnome.system.proxy mode 'manual'
org.gnome.system.proxy autoconfig-url ''
org.gnome.system.proxy ignore-hosts ['localhost', '127.0.0.0/8', '::1', '*.local']
org.gnome.system.proxy.ftp host ''
org.gnome.system.proxy.ftp port 0
org.gnome.system.proxy.socks host '127.0.0.1'
org.gnome.system.proxy.socks port 7891
org.gnome.system.proxy.http host '127.0.0.1'
org.gnome.system.proxy.http port 7890
org.gnome.system.proxy.http use-authentication false
org.gnome.system.proxy.http enabled false
org.gnome.system.proxy.https host '127.0.0.1'
org.gnome.system.proxy.https port 7890
";
        let p = parse_gsettings(manual).unwrap();
        assert_eq!((p.http.as_deref(), p.https.as_deref(), p.socks.as_deref()), (Some("127.0.0.1:7890"), Some("127.0.0.1:7890"), Some("127.0.0.1:7891")));
        assert_eq!(p.exceptions, vec!["localhost", "127.0.0.0/8", "::1", "*.local"]);
 // : 
        let none = manual.replace("mode 'manual'", "mode 'none'");
        assert_eq!(parse_gsettings(&none).unwrap(), SystemProxy::default());
 // : PAC
        assert!(parse_gsettings(&manual.replace("mode 'manual'", "mode 'auto'")).unwrap().pac);
 // https, 
        let p = parse_gsettings("org.gnome.system.proxy mode 'manual'\norg.gnome.system.proxy ignore-hosts @as []\norg.gnome.system.proxy.http host 'proxy.lan'\norg.gnome.system.proxy.http port 3128\norg.gnome.system.proxy.https host ''\norg.gnome.system.proxy.https port 0\n").unwrap();
        assert_eq!((p.http.as_deref(), p.https.as_deref(), p.exceptions.len()), (Some("proxy.lan:3128"), None, 0));
 // 
        assert!(parse_gsettings("No such schema").is_none());
    }

    #[test]
    fn kde_settings() {
        let rc = "[$Version]\nupdate_info=kioslave.upd:change-proxy-types\n\n[Proxy Settings]\nNoProxyFor=localhost,127.0.0.1,.lan\nProxyType=1\nReversedException=false\nhttpProxy=http://127.0.0.1 7890\nhttpsProxy=http://127.0.0.1:7890\nsocksProxy=socks://127.0.0.1 7891\n";
        let p = parse_kioslaverc(rc).unwrap();
        assert_eq!((p.http.as_deref(), p.https.as_deref(), p.socks.as_deref()), (Some("127.0.0.1:7890"), Some("127.0.0.1:7890"), Some("127.0.0.1:7891")));
        assert_eq!(p.exceptions, vec!["localhost", "127.0.0.1", ".lan"]);
        assert_eq!(parse_kioslaverc(&rc.replace("ProxyType=1", "ProxyType=0")).unwrap(), SystemProxy::default());
        assert!(parse_kioslaverc(&rc.replace("ProxyType=1", "ProxyType=2")).unwrap().pac);
 // "": 
        assert!(parse_kioslaverc(&rc.replace("ReversedException=false", "ReversedException=true")).unwrap().exceptions.is_empty());
        assert!(parse_kioslaverc("[General]\nx=1\n").is_none());
    }

    #[test]
    fn env_proxy() {
        let vars = |pairs: &'static [(&'static str, &'static str)]| move |k: &str| pairs.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string());
        let p = from_env(vars(&[("https_proxy", "http://127.0.0.1:7890/"), ("HTTP_PROXY", "127.0.0.1:7890"), ("no_proxy", "localhost, .lan")]));
        assert_eq!((p.http.as_deref(), p.https.as_deref(), p.socks), (Some("127.0.0.1:7890"), Some("127.0.0.1:7890"), None));
        assert_eq!(p.exceptions, vec!["localhost", ".lan"]);
 // all_proxy: socks socks, http, https 
        let p = from_env(vars(&[("ALL_PROXY", "socks5://127.0.0.1:1080")]));
        assert_eq!((p.http, p.socks.as_deref()), (None, Some("127.0.0.1:1080")));
        let p = from_env(vars(&[("all_proxy", "http://10.0.0.2:3128")]));
        assert_eq!((p.http.as_deref(), p.https.as_deref()), (Some("10.0.0.2:3128"), Some("10.0.0.2:3128")));
        assert_eq!(from_env(|_| None), SystemProxy::default());
    }
}
