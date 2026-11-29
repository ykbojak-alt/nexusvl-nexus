//!. 
//!
//! , : , yt-dlp 403( `douyin.rs`). 
//! webview (, , ), [`init_script`]: 
//! - , ()
//! - [`APIS`] fetch / XHR , `https://nexusvl-page.invalid/...`, ; 
//! ([`parse_report`]), (), [`Capture::judge`] 
//!
//! , MCP , webview([`reader`] None),. 

use anyhow::Result;
use base64::Engine;
use futures_util::future::BoxFuture;
use std::sync::{Arc, RwLock};
use std::time::Duration;

/// (`.invalid` )
pub const REPORT_HOST: &str = "nexusvl-page.invalid";

/// :. webview , 
pub const APIS: &[&str] = &["/aweme/v1/web/aweme/detail/"];

/// 
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
 /// , 
    Take,
 /// (, ), 
    Wait,
 /// (), 
    Stop,
}

/// 
pub struct Capture {
 /// 
    pub url: String,
 /// 
    pub timeout: Duration,
 /// : (, ) → 
    pub judge: Box<dyn FnMut(&str, &str) -> Verdict + Send>,
}

/// 
#[derive(Debug, Default, Clone)]
pub struct Seen {
 /// judge 
    pub taken: Option<String>,
 /// , ()
    pub last: Option<String>,
 /// 
    pub count: usize,
 /// judge 
    pub stopped: bool,
}

/// , 
pub trait Reader: Send + Sync + 'static {
    fn capture(&self, c: Capture) -> BoxFuture<'static, Result<Seen>>;
}

static READER: RwLock<Option<Arc<dyn Reader>>> = RwLock::new(None);

/// 
pub fn set_reader(r: Arc<dyn Reader>) {
    *READER.write().unwrap() = Some(r);
}

/// ()
pub fn reader() -> Option<Arc<dyn Reader>> {
    READER.read().unwrap().clone()
}

/// , ( [`init_script`]), 
pub const STOP_SCRIPT: &str = "window.__nexusvlPage&&(window.__nexusvlStop=true)";

/// (): , [`APIS`] , ( 150 , )
pub fn init_script() -> String {
    let apis = serde_json::to_string(APIS).unwrap_or_else(|_| "[]".into());
    SCRIPT.replace("__APIS__", &apis).replace("__HOST__", REPORT_HOST)
}

const SCRIPT: &str = r#"(() => {
  if (window.__nexusvlPage) return;
  window.__nexusvlPage = true;
 // : 
  try {
    const P = HTMLMediaElement.prototype, md = Object.getOwnPropertyDescriptor(P, 'muted');
    const hush = (el) => { try { md.set.call(el, true); } catch (e) {} };
    Object.defineProperty(P, 'muted', { configurable: true, get() { return md.get.call(this); }, set() { hush(this); } });
    const play = P.play;
    P.play = function () { hush(this); return play.apply(this, arguments); };
    ['loadstart', 'play', 'playing', 'volumechange'].forEach((t) => document.addEventListener(t, (e) => { if (e.target instanceof HTMLMediaElement) hush(e.target); }, true));
    ['AudioContext', 'webkitAudioContext'].forEach((n) => {
      const A = window[n];
      if (!A) return;
      A.prototype.resume = function () { return Promise.resolve(); };
      window[n] = new Proxy(A, { construct(t, a) { const c = new t(...a); try { c.suspend(); } catch (e) {} return c; } });
    });
  } catch (e) {}
  const APIS = __APIS__;
  const q = [];
  let busy = false;
  const b64 = (t) => {
    const b = new TextEncoder().encode(t);
    let s = '';
    for (let i = 0; i < b.length; i += 0x8000) s += String.fromCharCode.apply(null, b.subarray(i, i + 0x8000));
    return btoa(s).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  };
 // (window.__nexusvlStop):. (, )
  const pump = () => {
    if (window.__nexusvlStop) q.length = 0;
    if (busy || !q.length) return;
    busy = true;
    const [u, t] = q.shift();
    try { location.href = 'https://__HOST__/r?u=' + encodeURIComponent(u) + '#' + b64(t); } catch (e) {}
    setTimeout(() => { busy = false; pump(); }, 150);
  };
  const report = (u, t) => {
    if (window.__nexusvlStop) return;
    try {
      const abs = new URL(String(u), location.href).href;
      if (!APIS.some((a) => abs.includes(a))) return;
      q.push([abs, String(t || '')]);
      pump();
    } catch (e) {}
  };
  const f = window.fetch;
  if (f) {
    window.fetch = function (...a) {
      return f.apply(this, a).then((r) => {
        try {
          const u = typeof a[0] === 'string' ? a[0] : (a[0] && a[0].url) || String(a[0]);
          if (APIS.some((x) => String(u).includes(x))) r.clone().text().then((t) => report(u, t), () => {});
        } catch (e) {}
        return r;
      });
    };
  }
  const X = XMLHttpRequest.prototype, open = X.open, send = X.send;
  X.open = function (m, u, ...rest) { this.__nexusvlUrl = u; return open.call(this, m, u, ...rest); };
  X.send = function (...a) {
    try {
      if (APIS.some((x) => String(this.__nexusvlUrl).includes(x))) {
        this.addEventListener('load', () => {
          try {
            const t = this.responseType === '' || this.responseType === 'text' ? this.responseText : JSON.stringify(this.response);
            report(this.__nexusvlUrl, t);
          } catch (e) {}
        });
      }
    } catch (e) {}
    return send.apply(this, a);
  };
})();"#;

/// → (, ). , None
pub fn parse_report(url: &str) -> Option<(String, String)> {
    let u = url::Url::parse(url).ok()?;
    if u.host_str()? != REPORT_HOST {
        return None;
    }
    let api = u.query_pairs().find(|(k, _)| k == "u").map(|(_, v)| v.into_owned())?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(u.fragment()?).ok()?;
    Some((api, String::from_utf8(bytes).ok()?))
}

/// ()
pub fn is_report(u: &url::Url) -> bool {
    u.host_str() == Some(REPORT_HOST)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_roundtrip() {
 // b64 : UTF-8 → base64url, =
 let body = r#"{"aweme_detail":{"desc":"BGM"}}"#;
        let enc = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(body.as_bytes());
        let api = "https://www.douyin.com/aweme/v1/web/aweme/detail/?aweme_id=1&a_bogus=x%2Fy";
        let url = format!("https://{REPORT_HOST}/r?u={}#{enc}", urlencoding(api));
        assert_eq!(parse_report(&url), Some((api.to_string(), body.to_string())));
        assert!(is_report(&url::Url::parse(&url).unwrap()));
 // , : 
        assert_eq!(parse_report("https://example.com/r?u=x#e30"), None);
        assert_eq!(parse_report(&format!("https://{REPORT_HOST}/r?u=x#***")), None);
        assert_eq!(parse_report(&format!("https://{REPORT_HOST}/r#e30")), None);
    }

    #[test]
    fn script_has_apis() {
        let s = init_script();
        assert!(s.contains(REPORT_HOST) && s.contains("/aweme/v1/web/aweme/detail/"));
        assert!(!s.contains("__APIS__") && !s.contains("__HOST__"));
    }

    fn urlencoding(s: &str) -> String {
        url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
    }
}
