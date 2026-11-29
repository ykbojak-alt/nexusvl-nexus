//! Cloned whole sites: replay, on this computer, a site the extension recorded (docs/DESIGN.md section 8 “Cloned whole sites”).
//!
//! The extension uses Chrome's debugging interface (CDP) to record, byte for byte, every response the browser actually received when the page was opened (`extension/lib/clone.js`),
//! the folder holds `nexusvl-site.json` (manifest), `files/<host>/<path>` (raw responses), `snapshots/` (a frozen copy of each page) and `shots/` (full-page screenshots).
//! On open, a small service starts on a random 127.0.0.1 port:
//! - the first open of any address returns a bootstrap page: register the Service Worker (`/__nexusvl_sw.js`), then reload once it's registered;
//! - the Service Worker intercepts every request the page makes (to the main site and other domains) and asks here by “method + URL + request body hash” (`/__nexusvl/r`),
//!   getting back the recorded copy; ones not recorded get 404, with no network access (the original site's analytics and trackers can't report the visit back, and it really is offline);
//! - absolute addresses in the main site's HTML that point at the original site itself are rewritten to relative ones (clicking links stays local), and CSP and integrity are stripped (the address and bytes have changed, so keeping them would make the browser block it);
//! - only `Host: 127.0.0.1:<port>` is accepted (blocking DNS rebinding: another page resolving its own domain to 127.0.0.1 to read this), and no CORS headers are added;
//! - access token: a random token is generated each time the service starts, and the entry address `open()` returns, `/__nexusvl/enter?t=<token>&to=<first page>`, is traded for an HttpOnly, SameSite=Strict cookie
//!   and then redirects to the first page; every later request checks the cookie (or the `x-nexusvl-token` header, used by the extension's AI clone page). Other programs and other accounts on this computer can connect to the port but still can't read what was recorded
//!   (cloning carries the sign-in state, so private pages were recorded too);
//! - videos and other range-read content (`Range`): if the recorded copy is the whole file, the requested range comes back as 206 + Content-Range (Chrome asks `<video>` for `bytes=0-` first, and a 206 without Content-Range is treated as unplayable).
//!
//! Known limitations: WebSockets and pages inside cross-origin iframes don't pass through the Service Worker; content depending on the current time or randomness may replay differently;
//! pages that check `location.hostname` (only allowed to run on their own domain) won't work; interactions that weren't recorded have no data; a video not fully read while recording (only the first part captured) won't play in full.

use anyhow::{bail, Context, Result};
use axum::body::Body;
use axum::extract::State;
use axum::http::{header, HeaderMap, Method, StatusCode, Uri};
use axum::response::Response;
use axum::Router;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use url::Url;

/// The manifest's file name (at the root of the clone folder)
pub const MANIFEST: &str = "nexusvl-site.json";

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Manifest {
    pub version: u32,
    /// The first page's origin (`https://aside.com`)
    pub origin: String,
    /// The first page's URL
    pub start: String,
    pub title: String,
    pub pages: Vec<Page>,
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Page {
    pub url: String,
    pub title: String,
    /// This page's frozen copy (`snapshots/p01.html`); empty when none was saved
    pub snapshot: String,
    /// Full-page screenshot (`shots/p01.jpg`)
    pub shot: String,
    /// The page outline (`outline/p01.json`, extension/lib/outline.js), used by the AI clone feature
    pub outline: String,
}

/// One recorded request and its response
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Entry {
    /// Method
    pub m: String,
    /// URL (without the part after #)
    pub u: String,
    /// SHA-256 of the request body (hex); empty when there's no body
    pub b: String,
    /// Status code
    pub s: u16,
    /// Content-Type
    pub t: String,
    /// Where it redirects (3xx)
    pub loc: String,
    /// The response body's relative path in the folder; empty when there's no body (204, ones that couldn't be fetched)
    pub f: String,
    /// The response's Content-Range at record time (only 206s, `bytes 0-26287/26288`); old versions didn't record it
    #[serde(skip_serializing_if = "String::is_empty")]
    pub cr: String,
}

impl Manifest {
    pub fn load(dir: &Path) -> Result<Manifest> {
        let b = std::fs::read(dir.join(MANIFEST)).with_context(|| format!("read {}", dir.join(MANIFEST).display()))?;
        match serde_json::from_slice(&b) {
            Ok(m) => Ok(m),
            // Manifests written by older extensions may have lone surrogate escapes (a title or description cut in the middle of an emoji): replace them with U+FFFD before reading, so clones recorded earlier still open
            Err(e) => {
                let s = std::str::from_utf8(&b).map_err(|_| anyhow::anyhow!(e.to_string()))?;
                serde_json::from_str(&crate::util::fix_lone_surrogates(s)).map_err(|_| e.into())
            }
        }
    }
}

/// Normalize a URL: drop everything after #. Ones that can't be parsed are left as is
fn norm(u: &str) -> String {
    match Url::parse(u) {
        Ok(mut x) => {
            x.set_fragment(None);
            x.to_string()
        }
        Err(_) => u.to_string(),
    }
}

/// The key for the same path ignoring the query: origin + path
fn path_key(u: &str) -> Option<String> {
    let x = Url::parse(u).ok()?;
    Some(format!("{}{}", x.origin().ascii_serialization(), x.path()))
}

/// The other spelling of a path's trailing slash (`/docs` ↔ `/docs/`)
fn slash_variant(u: &str) -> Option<String> {
    let mut x = Url::parse(u).ok()?;
    let p = x.path().to_string();
    if p == "/" {
        return None;
    }
    x.set_path(&if let Some(s) = p.strip_suffix('/') { s.to_string() } else { format!("{p}/") });
    Some(x.to_string())
}

struct Site {
    dir: PathBuf,
    m: Manifest,
    /// The main site's origin (`https://aside.com`)
    origin: String,
    /// (method, URL) → the manifest's entries
    exact: HashMap<(String, String), Vec<usize>>,
    /// (method, origin + path) → the manifest's entries (when the query differs, pick the closest one)
    by_path: HashMap<(String, String), Vec<usize>>,
    /// The only Host accepted
    host: String,
    sw: String,
    /// The access token generated for this run
    token: String,
    /// The cookie name holding the token: cookies aren't per-port, so several clones open at once each use their own
    cookie: String,
}

impl Site {
    fn new(dir: PathBuf, m: Manifest, port: u16, token: String) -> Site {
        let origin = Url::parse(&m.start).map(|u| u.origin().ascii_serialization()).unwrap_or_else(|_| m.origin.clone());
        let mut exact: HashMap<(String, String), Vec<usize>> = HashMap::new();
        let mut by_path: HashMap<(String, String), Vec<usize>> = HashMap::new();
        for (i, e) in m.entries.iter().enumerate() {
            let method = e.m.to_ascii_uppercase();
            exact.entry((method.clone(), norm(&e.u))).or_default().push(i);
            if let Some(k) = path_key(&e.u) {
                by_path.entry((method, k)).or_default().push(i);
            }
        }
        let sw = SW.replace("%MAIN%", &serde_json::to_string(&origin).unwrap_or_default());
        Site { dir, m, origin, exact, by_path, host: format!("127.0.0.1:{port}"), sw, token, cookie: format!("nexusvl_site_{port}") }
    }

    /// Whether the request's token is right: the cookie (pages opened in the browser, the Service Worker) or the `x-nexusvl-token` header (the extension's AI clone page)
    fn authed(&self, h: &HeaderMap) -> bool {
        if h.get("x-nexusvl-token").and_then(|v| v.to_str().ok()).is_some_and(|t| same(t, &self.token)) {
            return true;
        }
        h.get_all(header::COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(';'))
            .filter_map(|kv| kv.trim().split_once('='))
            .any(|(k, v)| k == self.cookie && same(v, &self.token))
    }

    /// Find the recorded copy: same method and URL (one with an identical body preferred) → the other spelling of the trailing slash → HEAD as GET →
    /// same path with the closest query (parameters like timestamps differ every time; used only for requests from the page, opening a page needs the URL to match, so the wrong page isn't served)
    fn find(&self, m: &str, u: &str, b: &str, nav: bool) -> Option<&Entry> {
        let u = norm(u);
        let mut methods = vec![m.to_ascii_uppercase()];
        if methods[0] == "HEAD" {
            methods.push("GET".into());
        }
        for method in &methods {
            let mut urls = vec![u.clone()];
            urls.extend(slash_variant(&u));
            for x in &urls {
                if let Some(v) = self.exact.get(&(method.clone(), x.clone())) {
                    // Redirects back to itself (Chrome's internal 307s, HSTS) don't count; identical bodies are preferred, ones with content over redirects
                    let v: Vec<usize> = v.iter().copied().filter(|&i| !self.self_redirect(&self.m.entries[i])).collect();
                    let pick = |ok: &dyn Fn(&Entry) -> bool| v.iter().copied().find(|&i| ok(&self.m.entries[i]));
                    let i = pick(&|e| e.b == b && !is_redirect(e)).or_else(|| pick(&|e| e.b == b)).or_else(|| pick(&|e| !is_redirect(e))).or_else(|| v.first().copied());
                    if let Some(i) = i {
                        return Some(&self.m.entries[i]);
                    }
                }
            }
        }
        if nav {
            return None;
        }
        let want = Url::parse(&u).ok()?;
        let pairs: Vec<(String, String)> = want.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
        let v = self.by_path.get(&(methods[0].clone(), path_key(&u)?))?;
        v.iter()
            .map(|&i| {
                let e = &self.m.entries[i];
                let theirs: Vec<(String, String)> = Url::parse(&e.u).map(|x| x.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect()).unwrap_or_default();
                // Same parameters add points, same name with a different value doesn't subtract, ones only on one side subtract; an identical body adds more
                let same = pairs.iter().filter(|p| theirs.contains(p)).count() as i64;
                let names = |a: &[(String, String)], b: &[(String, String)]| a.iter().filter(|p| !b.iter().any(|q| q.0 == p.0)).count() as i64;
                let score = same * 2 - names(&pairs, &theirs) - names(&theirs, &pairs) + if e.b == b { 1 } else { 0 };
                (score, i)
            })
            .max_by_key(|&(score, i)| (score, std::cmp::Reverse(i)))
            .map(|(_, i)| &self.m.entries[i])
    }

    /// A redirect back to itself (the same URL after dropping #): replaying a recorded one would loop
    fn self_redirect(&self, e: &Entry) -> bool {
        is_redirect(e) && Url::parse(&e.u).and_then(|b| b.join(&e.loc)).map(|x| norm(x.as_str()) == norm(&e.u)).unwrap_or(false)
    }

    /// A relative path from the manifest → the file in the folder (must not escape the folder)
    fn file(&self, rel: &str) -> Option<PathBuf> {
        let p = Path::new(rel);
        if rel.is_empty() || p.components().any(|c| !matches!(c, Component::Normal(_))) {
            return None;
        }
        Some(self.dir.join(p))
    }

    /// The main site's HTML: absolute addresses in links that point at the original site itself become relative, and CSP and integrity are stripped (nothing inside scripts or styles is touched)
    fn rewrite_html(&self, html: &str) -> String {
        rewrite_html(html, &self.origin)
    }
}

fn is_redirect(e: &Entry) -> bool {
    (300..400).contains(&e.s) && !e.loc.is_empty()
}

fn host_of(origin: &str) -> String {
    Url::parse(origin).ok().and_then(|u| u.host_str().map(|h| match u.port() {
        Some(p) => format!("{h}:{p}"),
        None => h.to_string(),
    })).unwrap_or_default()
}

/// See `Site::rewrite_html`. `href="https://aside.com/x"` → `href="/x"`, `href="https://aside.com"` → `href="/"`; ones like `https://aside.com.evil.com` are left alone.
/// Only markup outside `<script>` and `<style>` is changed: sites like Next.js write page data into scripts, split by byte count (a `1a:T4f2,` followed by 0x4f2 bytes),
/// and changing the URL length inside breaks the count and errors out the whole page (aside.com replays as “This page couldn't load”). Image and script addresses don't need changing: they all go through the Service Worker
pub fn rewrite_html(html: &str, origin: &str) -> String {
    let host = regex::escape(&host_of(origin));
    if host.is_empty() {
        return html.to_string();
    }
    let link = regex::Regex::new(&format!(r#"(?i)(\s(?:href|action|formaction)\s*=\s*["']?)(?:https?:)?//{host}([/?#"'\s>]|$)"#)).unwrap();
    let csp = regex::Regex::new(r#"(?is)<meta[^>]+http-equiv\s*=\s*["']?content-security-policy[^>]*>"#).unwrap();
    let sri = regex::Regex::new(r#"(?i)\s+integrity\s*=\s*("[^"]*"|'[^']*')"#).unwrap();
    let fix = |part: &str| -> String {
        let out = link.replace_all(part, |c: &regex::Captures| match &c[2] {
            x @ ("/" | "?" | "#") => format!("{}{x}", &c[1]),
            x => format!("{}/{x}", &c[1]),
        });
        let out = csp.replace_all(&out, "");
        sri.replace_all(&out, "").into_owned()
    };
    // Split on <script>…</script> and <style>…</style> and only change what's outside
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut at = 0;
    while let Some(k) = ["<script", "<style"].iter().filter_map(|t| lower[at..].find(t).map(|p| (at + p, *t))).min_by_key(|x| x.0) {
        let (start, tag) = k;
        let Some(open_end) = lower[start..].find('>').map(|p| start + p + 1) else { break };
        let close = format!("</{}", &tag[1..]);
        let end = lower[open_end..].find(&close).map(|p| open_end + p).unwrap_or(html.len());
        out.push_str(&fix(&html[at..open_end]));
        out.push_str(&html[open_end..end]);
        at = end;
    }
    out.push_str(&fix(&html[at..]));
    out
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Token comparison doesn't return early on a matching prefix (same as the desktop app's media_server.rs)
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn random_hex(bytes: usize) -> String {
    use rand::RngCore;
    let mut b = vec![0u8; bytes];
    rand::rng().fill_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Parse `Range: bytes=…` into [start, end] (inclusive), the same scheme as the desktop app's media_server.rs: no Range is Ok(None); a bad format or a value beyond the size is Err (answers 416).
/// Multiple ranges (comma-separated) use only the first: players only ever ask for one
fn parse_range(h: Option<&str>, len: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(h) = h else { return Ok(None) };
    let spec = h.trim().strip_prefix("bytes=").ok_or(())?.split(',').next().unwrap_or("").trim();
    let (a, b) = spec.split_once('-').ok_or(())?;
    let (a, b) = (a.trim(), b.trim());
    if len == 0 {
        return Err(());
    }
    let r = if a.is_empty() {
        let n: u64 = b.parse().map_err(|_| ())?;
        if n == 0 {
            return Err(());
        }
        (len.saturating_sub(n), len - 1)
    } else {
        let start: u64 = a.parse().map_err(|_| ())?;
        let end = if b.is_empty() { len - 1 } else { b.parse::<u64>().map_err(|_| ())?.min(len - 1) };
        if start > end || start >= len {
            return Err(());
        }
        (start, end)
    };
    Ok(Some(r))
}

/// The recorded Content-Range (`bytes 0-26287/26288`) → (start, end, total length)
fn parse_content_range(s: &str) -> Option<(u64, u64, u64)> {
    let (r, total) = s.trim().strip_prefix("bytes")?.trim().split_once('/')?;
    let (a, b) = r.split_once('-')?;
    let (a, b, total) = (a.trim().parse().ok()?, b.trim().parse().ok()?, total.trim().parse().ok()?);
    (a <= b && b < total).then_some((a, b, total))
}

/// Serve the recorded body by the requested Range: when the recorded copy is the whole file (200, or 206 with a Content-Range from start to end, and ones from old versions without a recorded Content-Range are treated as whole)
/// no Range wanted returns the whole 200, a Range wanted returns 206 + Content-Range; when only a part was recorded, the requested range is sliced from it if inside it, otherwise 416
fn ranged(status: StatusCode, ct: &str, body: Vec<u8>, recorded: &str, want: Option<&str>) -> Response {
    let len = body.len() as u64;
    let (a, b, total) = parse_content_range(recorded).unwrap_or((0, len.saturating_sub(1), len));
    let complete = a == 0 && total == len && (len == 0 || b == len - 1);
    let base = |st: StatusCode| Response::builder().status(st).header(header::CONTENT_TYPE, ct).header(header::CACHE_CONTROL, "no-store").header(header::ACCEPT_RANGES, "bytes");
    let unsatisfiable = || base(StatusCode::RANGE_NOT_SATISFIABLE).header(header::CONTENT_RANGE, format!("bytes */{total}")).body(Body::empty()).unwrap();
    if complete {
        return match parse_range(want, len) {
            Ok(None) => base(if status == StatusCode::PARTIAL_CONTENT { StatusCode::OK } else { status }).body(Body::from(body)).unwrap(),
            Ok(Some((s, e))) => base(StatusCode::PARTIAL_CONTENT).header(header::CONTENT_RANGE, format!("bytes {s}-{e}/{len}")).body(Body::from(body[s as usize..=e as usize].to_vec())).unwrap(),
            Err(()) => unsatisfiable(),
        };
    }
    // Only a part was recorded (a..=b, total length total): only serve what falls inside it
    let (s, e) = match parse_range(want, total) {
        Ok(Some((s, e))) if s >= a && s <= b => (s, e.min(b)),
        Ok(None) => (a, b),
        _ => return unsatisfiable(),
    };
    let from = (s - a) as usize;
    let to = ((e - a) as usize).min(body.len().saturating_sub(1));
    if body.is_empty() || from > to {
        return unsatisfiable();
    }
    base(StatusCode::PARTIAL_CONTENT).header(header::CONTENT_RANGE, format!("bytes {s}-{}/{total}", a + to as u64)).body(Body::from(body[from..=to].to_vec())).unwrap()
}

fn is_html(t: &str) -> bool {
    let t = t.to_ascii_lowercase();
    t.starts_with("text/html") || t.starts_with("application/xhtml")
}

fn resp(status: StatusCode, ct: &str, body: impl Into<Body>) -> Response {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, ct)
        .header(header::CACHE_CONTROL, "no-store")
        .body(body.into())
        .unwrap()
}

/// The bootstrap page for the browser's first open (no Service Worker controlling it yet): register the Service Worker, then reload once
fn bootstrap(site: &Site) -> Response {
    let snap = site.m.pages.iter().find(|p| !p.snapshot.is_empty()).map(|p| p.snapshot.clone()).unwrap_or_default();
    let link = if snap.is_empty() { String::new() } else { format!(r#" <a href="/__nexusvl/{}">{}</a>"#, esc(&snap), esc(&crate::tr!("View the snapshot"))) };
    let no_sw = format!("{}{}", esc(&crate::tr!("This browser can't open cloned sites (it doesn't support Service Workers, as in Safari's private browsing).")), link);
    let failed = format!("{}{}", esc(&crate::tr!("The cloned site couldn't be opened.")), link);
    let html = format!(
        r#"<!DOCTYPE html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>{title}</title>
<style>html{{color-scheme:light dark}}body{{margin:0;height:100vh;display:grid;place-items:center;font:15px/1.6 -apple-system,system-ui,sans-serif;color:#666}}p{{max-width:32em;padding:0 24px;text-align:center}}</style></head>
<body><p id="m">{wait}</p><script>
const m = document.getElementById('m');
if (!('serviceWorker' in navigator)) m.innerHTML = {no_sw};
else navigator.serviceWorker.register('/__nexusvl_sw.js', {{ scope: '/' }}).then(() => navigator.serviceWorker.ready).then(() => location.reload()).catch(() => {{ m.innerHTML = {failed}; }});
</script></body></html>"#,
        title = esc(&site.m.title),
        wait = esc(&crate::tr!("Opening the cloned site…")),
        no_sw = serde_json::to_string(&no_sw).unwrap(),
        failed = serde_json::to_string(&failed).unwrap(),
    );
    resp(StatusCode::OK, "text/html; charset=utf-8", html)
}

/// The opened page wasn't recorded
fn missing_page(site: &Site, url: &str) -> Response {
    let html = format!(
        r#"<!DOCTYPE html><html><head><meta charset="utf-8"><title>{t}</title>
<style>html{{color-scheme:light dark}}body{{margin:0;height:100vh;display:grid;place-items:center;font:15px/1.6 -apple-system,system-ui,sans-serif;color:#666}}div{{max-width:34em;padding:0 24px;text-align:center}}b{{color:CanvasText;font-size:17px}}</style></head>
<body><div><b>{t}</b><p>{why}</p><p><a href="/">{home}</a> · <a href="{url}" target="_blank" rel="noopener">{orig}</a></p></div></body></html>"#,
        t = esc(&crate::tr!("This page wasn't recorded")),
        why = esc(&crate::tr!("This page wasn't opened when the site was cloned, so it isn't here.")),
        home = esc(&crate::tr!("Back to the first page")),
        orig = esc(&crate::tr!("Open the original page")),
        url = esc(url),
    );
    let _ = site;
    resp(StatusCode::NOT_FOUND, "text/html; charset=utf-8", html)
}

/// Replayed pages aren't allowed to load iframes from other domains: pages inside an iframe don't pass through the Service Worker and would go online directly (analytics, embedded videos).
/// The replay service puts this in `x-nexusvl-csp`, and the Service Worker adds it as the page's CSP
const FRAME_CSP: &str = "frame-src 'self' data: blob:";

/// Service Worker: intercept every request the page makes and ask the replay service for the recorded copy. `%MAIN%` is replaced with the main site's origin
const SW: &str = r#"// NexusVL: replay a cloned site (crates/nexusvl-core/src/site.rs)
const MAIN = %MAIN%;
const HERE = self.location.origin;
self.addEventListener('install', () => self.skipWaiting());
self.addEventListener('activate', e => e.waitUntil(self.clients.claim()));
self.addEventListener('fetch', e => {
  const u = new URL(e.request.url);
  if (!/^https?:$/.test(u.protocol)) return;
  if (u.origin === HERE && u.pathname.startsWith('/__nexusvl')) return;
  e.respondWith(replay(e.request));
});
const hex = b => [...new Uint8Array(b)].map(x => x.toString(16).padStart(2, '0')).join('');
const toLocal = s => (s === MAIN || s.startsWith(MAIN + '/') || s.startsWith(MAIN + '?')) ? HERE + (s.slice(MAIN.length) || '/') : s;
async function replay(req) {
  const u = new URL(req.url);
  let orig = u.origin === HERE ? MAIN + u.pathname + u.search : req.url;
  let m = req.method, b = '';
  if (m !== 'GET' && m !== 'HEAD') {
    try { const buf = await req.clone().arrayBuffer(); if (buf.byteLength) b = hex(await crypto.subtle.digest('SHA-256', buf)); } catch (e) {}
  }
  const nav = req.mode === 'navigate' ? '1' : '';
  // Videos and other range-read content: pass the Range through and add Content-Range on a 206 (without it Chrome treats it as unplayable)
  const range = req.headers.get('range');
  for (let hop = 0; hop < 6; hop++) {
    const r = await fetch('/__nexusvl/r?' + new URLSearchParams({ u: orig, m, b, nav }), { cache: 'no-store', headers: range ? { 'x-nexusvl-range': range } : {} });
    const loc = r.headers.get('x-nexusvl-redirect');
    if (loc) {
      if (nav) return Response.redirect(toLocal(loc), 302);
      orig = loc; m = 'GET'; b = '';
      continue;
    }
    const h = new Headers();
    for (const k of ['content-type', 'content-range', 'accept-ranges', 'content-length']) {
      const v = r.headers.get(k);
      if (v) h.set(k, v);
    }
    const csp = r.headers.get('x-nexusvl-csp');
    if (csp) h.set('content-security-policy', csp);
    const empty = [204, 205, 304].includes(r.status) || m === 'HEAD';
    return new Response(empty ? null : r.body, { status: r.status, statusText: r.statusText, headers: h });
  }
  return new Response('', { status: 508 });
}
"#;

/// No token (another program connecting to the port directly, a replay address opened from a bookmark later, NexusVL restarted): give a note page on opening a page, an empty 403 for other requests
fn locked(headers: &HeaderMap) -> Response {
    let page = headers.get("sec-fetch-dest").and_then(|v| v.to_str().ok()) == Some("document")
        || headers.get(header::ACCEPT).and_then(|v| v.to_str().ok()).is_some_and(|a| a.contains("text/html"));
    if !page {
        return resp(StatusCode::FORBIDDEN, "text/plain", "");
    }
    let html = format!(
        r#"<!DOCTYPE html><html><head><meta charset="utf-8"><title>{t}</title>
<style>html{{color-scheme:light dark}}body{{margin:0;height:100vh;display:grid;place-items:center;font:15px/1.6 -apple-system,system-ui,sans-serif;color:#666}}div{{max-width:34em;padding:0 24px;text-align:center}}b{{color:CanvasText;font-size:17px}}</style></head>
<body><div><b>{t}</b><p>{why}</p></div></body></html>"#,
        t = esc(&crate::tr!("Open it from NexusVL")),
        why = esc(&crate::tr!("A cloned site only shows in a browser opened from NexusVL. Find it in the NexusVL Library and click “Open in browser”.")),
    );
    resp(StatusCode::FORBIDDEN, "text/html; charset=utf-8", html)
}

/// Entry: `/__nexusvl/enter?t=<token>&to=<local path>`. If the token matches, put it in a cookie (HttpOnly, SameSite=Strict, only for this port) and redirect to to
fn enter(site: &Site, uri: &Uri) -> Response {
    let q: HashMap<String, String> = url::form_urlencoded::parse(uri.query().unwrap_or("").as_bytes()).into_owned().collect();
    if !q.get("t").is_some_and(|t| same(t, &site.token)) {
        return resp(StatusCode::FORBIDDEN, "text/plain", "");
    }
    // Only redirect to local paths (`/x`), never elsewhere (`//evil.com`, `https://…`)
    let to = q.get("to").map(String::as_str).filter(|t| t.starts_with('/') && !t.starts_with("//") && !t.starts_with("/\\")).unwrap_or("/");
    Response::builder()
        .status(StatusCode::FOUND)
        .header(header::LOCATION, to)
        .header(header::SET_COOKIE, format!("{}={}; Path=/; HttpOnly; SameSite=Strict", site.cookie, site.token))
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::REFERRER_POLICY, "no-referrer")
        .body(Body::empty())
        .unwrap()
}

async fn handle(State(site): State<Arc<Site>>, method: Method, uri: Uri, headers: HeaderMap) -> Response {
    // Only accept our own Host: when another page resolves its own domain to 127.0.0.1 to read this (DNS rebinding) the Host won't match
    if headers.get(header::HOST).and_then(|h| h.to_str().ok()) != Some(site.host.as_str()) {
        return resp(StatusCode::FORBIDDEN, "text/plain", "");
    }
    let path = uri.path();
    if path == "/__nexusvl/enter" {
        return enter(&site, &uri);
    }
    // Every other request must carry the token (cookie or x-nexusvl-token header)
    if !site.authed(&headers) {
        return locked(&headers);
    }
    // When the page registers its own Service Worker, also give it ours (a later registration in the same scope replaces an earlier one)
    if path == "/__nexusvl_sw.js" || headers.get("service-worker").and_then(|v| v.to_str().ok()) == Some("script") {
        return Response::builder()
            .header(header::CONTENT_TYPE, "text/javascript; charset=utf-8")
            .header(header::CACHE_CONTROL, "no-store")
            .header("service-worker-allowed", "/")
            .body(Body::from(site.sw.clone()))
            .unwrap();
    }
    if path == "/__nexusvl/r" {
        let q: HashMap<String, String> = url::form_urlencoded::parse(uri.query().unwrap_or("").as_bytes()).into_owned().collect();
        let get = |k: &str| q.get(k).map(String::as_str).unwrap_or("");
        let (u, nav) = (get("u"), get("nav") == "1");
        let Some(e) = site.find(if get("m").is_empty() { "GET" } else { get("m") }, u, get("b"), nav) else {
            if nav {
                return missing_page(&site, u);
            }
            let mut r = resp(StatusCode::NOT_FOUND, "text/plain", "");
            r.headers_mut().insert("x-nexusvl-missing", "1".parse().unwrap());
            return r;
        };
        if (300..400).contains(&e.s) && !e.loc.is_empty() {
            let to = Url::parse(&e.u).and_then(|b| b.join(&e.loc)).map(|x| x.to_string()).unwrap_or_else(|_| e.loc.clone());
            let mut r = resp(StatusCode::OK, "text/plain", "");
            if let Ok(v) = to.parse() {
                r.headers_mut().insert("x-nexusvl-redirect", v);
            }
            return r;
        }
        let status = match e.s {
            0 | 304 => StatusCode::OK,
            s => StatusCode::from_u16(s).unwrap_or(StatusCode::OK),
        };
        let ct = if e.t.is_empty() { "application/octet-stream" } else { e.t.as_str() };
        let body = match site.file(&e.f) {
            Some(f) => tokio::fs::read(&f).await.unwrap_or_default(),
            None => Vec::new(),
        };
        if is_html(ct) && e.u.starts_with(&site.origin) {
            let mut r = resp(status, ct, site.rewrite_html(&String::from_utf8_lossy(&body)));
            r.headers_mut().insert("x-nexusvl-csp", FRAME_CSP.parse().unwrap());
            return r;
        }
        // Range-read (video), or recorded as a 206: serve by Range (the Service Worker puts the page's request Range in x-nexusvl-range)
        let want = headers.get("x-nexusvl-range").and_then(|v| v.to_str().ok());
        if want.is_some() || status == StatusCode::PARTIAL_CONTENT {
            return ranged(status, ct, body, &e.cr, want);
        }
        return resp(status, ct, body);
    }
    // Things in the clone folder: manifest, frozen copies, full-page screenshots, page outlines (the AI clone reads these), and projects the AI wrote (`/__nexusvl/project/`, served like an ordinary site)
    if let Some(rest) = path.strip_prefix("/__nexusvl/") {
        if rest == "manifest" {
            return resp(StatusCode::OK, "application/json", serde_json::to_vec(&site.m).unwrap_or_default());
        }
        let ok = ["snapshots/", "shots/", "outline/", "project/"].iter().any(|p| rest.starts_with(p)) || rest == "project";
        let mut rest = percent_decode(rest);
        if rest == "project" || rest.ends_with('/') {
            rest = format!("{}/index.html", rest.trim_end_matches('/'));
        }
        if let (true, Some(f)) = (ok, site.file(&rest)) {
            if let Ok(b) = tokio::fs::read(&f).await {
                return resp(StatusCode::OK, mime_of(&rest), b);
            }
        }
        return resp(StatusCode::NOT_FOUND, "text/plain", "");
    }
    if method == Method::GET || method == Method::HEAD {
        return bootstrap(&site);
    }
    resp(StatusCode::NOT_FOUND, "text/plain", "")
}

/// Content-Type by extension (for the clone folder's own files: frozen copies, screenshots, outlines, projects the AI wrote)
fn mime_of(p: &str) -> &'static str {
    match p.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => "application/octet-stream",
    }
}

/// The file recorded for one URL in the manifest (used by the AI clone feature when copying images and fonts into a project): GET, redirects-to-self don't count, the one with content
pub fn recorded_file(dir: &Path, m: &Manifest, url: &str) -> Option<PathBuf> {
    let u = norm(url);
    let e = m.entries.iter().find(|e| e.m.eq_ignore_ascii_case("GET") && norm(&e.u) == u && !e.f.is_empty())?;
    let p = Path::new(&e.f);
    if p.components().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    Some(dir.join(p))
}

fn percent_decode(s: &str) -> String {
    url::form_urlencoded::parse(format!("x={}", s.replace('+', "%2B")).as_bytes()).next().map(|(_, v)| v.into_owned()).unwrap_or_default()
}

/// A started replay service: address (`http://127.0.0.1:<port>`), access token, and the first page's local path
#[derive(Debug, Clone)]
pub struct Opened {
    pub base: String,
    pub token: String,
    pub start: String,
}

impl Opened {
    /// The entry address for opening to (a local path, `/`, `/__nexusvl/project/`): trade for a cookie first, then redirect
    pub fn url(&self, to: &str) -> String {
        let q: String = url::form_urlencoded::Serializer::new(String::new()).append_pair("t", &self.token).append_pair("to", to).finish();
        format!("{}/__nexusvl/enter?{q}", self.base)
    }
    /// The entry address for opening the first page
    pub fn start_url(&self) -> String {
        self.url(&self.start)
    }
}

/// Already opened clones: folder → (address, token) (opening the same clone again uses the same port: the Service Worker is already registered)
fn sites() -> &'static Mutex<HashMap<PathBuf, (String, String)>> {
    static S: OnceLock<Mutex<HashMap<PathBuf, (String, String)>>> = OnceLock::new();
    S.get_or_init(Default::default)
}

/// Start a clone's replay service (reuse the existing one if already started, address and token unchanged)
pub async fn serve(dir: &Path) -> Result<Opened> {
    let key = dir.canonicalize().with_context(|| format!("open {}", dir.display()))?;
    let m = Manifest::load(&key)?;
    if m.entries.is_empty() {
        bail!("{}", crate::tr!("Nothing was recorded in this clone"));
    }
    let start = Url::parse(&m.start).map(|u| format!("{}{}", u.path(), u.query().map(|q| format!("?{q}")).unwrap_or_default())).unwrap_or_else(|_| "/".into());
    if let Some((base, token)) = sites().lock().unwrap().get(&key).cloned() {
        return Ok(Opened { base, token, start });
    }
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = listener.local_addr()?.port();
    let token = random_hex(16);
    let site = Arc::new(Site::new(key.clone(), m, port, token.clone()));
    let app = Router::new().fallback(handle).with_state(site);
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let base = format!("http://127.0.0.1:{port}");
    sites().lock().unwrap().insert(key, (base.clone(), token.clone()));
    Ok(Opened { base, token, start })
}

/// Open a clone: start the replay service and return the entry address for opening the first page (with token)
pub async fn open(dir: &Path) -> Result<String> {
    Ok(serve(dir).await?.start_url())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::Digest;

    fn entry(m: &str, u: &str, b: &str, s: u16, t: &str, loc: &str, f: &str) -> Entry {
        Entry { m: m.into(), u: u.into(), b: b.into(), s, t: t.into(), loc: loc.into(), f: f.into(), cr: String::new() }
    }

    #[test]
    fn rewrites_own_links_only() {
        let h = r#"<meta http-equiv="Content-Security-Policy" content="script-src 'self'"><a href="https://ex.com/about">a</a><a href="https://ex.com">h</a>
<a href="//ex.com/x?y=1">p</a><a href="https://ex.com.evil.com/">e</a><script src="https://cdn.ex.net/a.js" integrity="sha384-abc" crossorigin></script>
<SCRIPT>self.__next_f.push([1,"1a:T2c,<a href=\"https://ex.com/in-script\">x</a>"]);{"u":"https:\/\/ex.com\/api"}</SCRIPT><base href="https://ex.com/">
<style>.a{background:url(https://ex.com/bg.png)}</style><form action="https://ex.com/search"><img src="https://ex.com/a.png">"#;
        let o = rewrite_html(h, "https://ex.com");
        assert!(o.contains(r#"href="/about""#) && o.contains(r#"href="/""#) && o.contains(r#"href="/x?y=1""#) && o.contains(r#"action="/search""#), "{o}");
        assert!(o.contains("https://ex.com.evil.com/") && o.contains("https://cdn.ex.net/a.js") && o.contains(r#"<base href="/">"#), "{o}");
        assert!(!o.contains("integrity") && !o.contains("Content-Security-Policy"), "{o}");
        // Inside scripts and styles unchanged (Next.js segment lengths must not change), image addresses unchanged (go through the Service Worker)
        assert!(o.contains(r#"<a href=\"https://ex.com/in-script\">"#) && o.contains(r#""u":"https:\/\/ex.com\/api""#), "{o}");
        assert!(o.contains("url(https://ex.com/bg.png)") && o.contains(r#"src="https://ex.com/a.png""#), "{o}");
    }

    #[tokio::test]
    async fn replays_recorded_site() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path();
        let w = |p: &str, b: &str| {
            let f = dir.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, b).unwrap();
        };
        w("files/ex.com/index.html", r#"<html><a href="https://ex.com/about">About</a><script src="https://cdn.ex.net/a.js" integrity="sha384-x"></script></html>"#);
        w("files/ex.com/about/index.html", "<p>about</p>");
        w("files/cdn.ex.net/a.js", "console.log(1)");
        w("files/ex.com/api/one.json", r#"{"q":1}"#);
        w("files/ex.com/api/two.json", r#"{"q":2}"#);
        w("files/ex.com/data.json", r#"{"d":1}"#);
        w("snapshots/p01.html", "<p>frozen</p>");
        let vid: Vec<u8> = (0u8..100).collect();
        std::fs::create_dir_all(dir.join("files/ex.com")).unwrap();
        std::fs::write(dir.join("files/ex.com/v.mp4"), &vid).unwrap();
        std::fs::write(dir.join("files/ex.com/part.mp4"), &vid[..40]).unwrap();
        let hash = |s: &str| hex::encode(sha2::Sha256::digest(s.as_bytes()));
        let m = Manifest {
            version: 1,
            origin: "https://ex.com".into(),
            start: "https://ex.com/".into(),
            title: "Ex".into(),
            pages: vec![Page { url: "https://ex.com/".into(), title: "Ex".into(), snapshot: "snapshots/p01.html".into(), shot: String::new(), outline: String::new() }],
            entries: vec![
                entry("GET", "https://ex.com/", "", 307, "", "https://ex.com/#x", ""),
                entry("GET", "https://ex.com/", "", 200, "text/html; charset=utf-8", "", "files/ex.com/index.html"),
                entry("GET", "https://ex.com/about", "", 200, "text/html", "", "files/ex.com/about/index.html"),
                entry("GET", "https://cdn.ex.net/a.js", "", 200, "text/javascript", "", "files/cdn.ex.net/a.js"),
                entry("POST", "https://ex.com/api", &hash(r#"{"n":1}"#), 200, "application/json", "", "files/ex.com/api/one.json"),
                entry("POST", "https://ex.com/api", &hash(r#"{"n":2}"#), 200, "application/json", "", "files/ex.com/api/two.json"),
                entry("GET", "https://ex.com/old", "", 301, "", "/about", ""),
                entry("GET", "https://ex.com/data.json?x=1&t=111", "", 200, "application/json", "", "files/ex.com/data.json"),
                entry("GET", "https://ex.com/../../etc/passwd", "", 200, "text/plain", "", "../../etc/passwd"),
                Entry { cr: "bytes 0-99/100".into(), ..entry("GET", "https://ex.com/v.mp4", "", 206, "video/mp4", "", "files/ex.com/v.mp4") },
                Entry { cr: "bytes 10-49/1000".into(), ..entry("GET", "https://ex.com/part.mp4", "", 206, "video/mp4", "", "files/ex.com/part.mp4") },
            ],
        };
        std::fs::write(dir.join(MANIFEST), serde_json::to_vec(&m).unwrap()).unwrap();
        let o = serve(dir).await.unwrap();
        let start = open(dir).await.unwrap();
        assert!(o.base.starts_with("http://127.0.0.1:") && o.token.len() == 32, "{o:?}");
        assert_eq!(start, format!("{}/__nexusvl/enter?t={}&to=%2F", o.base, o.token));
        // Opening the same clone again: same port, same token
        assert_eq!(open(dir).await.unwrap(), start);
        let base = o.base.clone();
        let port = base.rsplit(':').next().unwrap().to_string();
        let cookie = format!("nexusvl_site_{port}={}", o.token);
        let c = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).build().unwrap();
        let get = |p: &str| c.get(format!("{base}{p}")).header(header::COOKIE, cookie.clone()).send();
        let r = |q: &[(&str, &str)]| {
            let qs: String = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(q).finish();
            c.get(format!("{base}/__nexusvl/r?{qs}")).header(header::COOKIE, format!("other=1; {cookie}")).send()
        };

        // Token: the entry trades for a cookie then redirects to the first page; a wrong token or no cookie is always 403 (other programs and accounts can connect to the port but can't read)
        let ent = c.get(&start).send().await.unwrap();
        assert_eq!(ent.status(), 302);
        assert_eq!(ent.headers()["location"], "/");
        let set = ent.headers()["set-cookie"].to_str().unwrap();
        assert!(set.starts_with(&cookie) && set.contains("HttpOnly") && set.contains("SameSite=Strict") && set.contains("Path=/"), "{set}");
        assert_eq!(c.get(o.url("//evil.example/x")).send().await.unwrap().headers()["location"], "/");
        assert_eq!(c.get(o.url("/__nexusvl/project/")).send().await.unwrap().headers()["location"], "/__nexusvl/project/");
        assert_eq!(c.get(format!("{base}/__nexusvl/enter?t=00&to=%2F")).send().await.unwrap().status(), 403);
        for p in ["/", "/__nexusvl/manifest", "/__nexusvl_sw.js", "/__nexusvl/r?u=https%3A%2F%2Fex.com%2F&m=GET", "/__nexusvl/snapshots/p01.html"] {
            assert_eq!(c.get(format!("{base}{p}")).send().await.unwrap().status(), 403, "{p}");
            let wrong = c.get(format!("{base}{p}")).header(header::COOKIE, format!("nexusvl_site_{port}=00000000000000000000000000000000")).send().await.unwrap();
            assert_eq!(wrong.status(), 403, "{p}");
        }
        // A cookie from another port (cookies aren't per-port) doesn't count
        let other = c.get(format!("{base}/__nexusvl/manifest")).header(header::COOKIE, format!("nexusvl_site_1={}", o.token)).send().await.unwrap();
        assert_eq!(other.status(), 403);
        let page = c.get(format!("{base}/x")).header(header::ACCEPT, "text/html").send().await.unwrap();
        assert_eq!(page.status(), 403);
        assert!(page.text().await.unwrap().contains("Open it from NexusVL"));
        // The extension's AI clone page uses the x-nexusvl-token header
        assert_eq!(c.get(format!("{base}/__nexusvl/manifest")).header("x-nexusvl-token", &o.token).send().await.unwrap().status(), 200);

        // First open: the bootstrap page registers the Service Worker
        let t = get("/some/page").await.unwrap().text().await.unwrap();
        assert!(t.contains("serviceWorker.register('/__nexusvl_sw.js'"), "{t}");
        let sw = get("/__nexusvl_sw.js").await.unwrap();
        assert_eq!(sw.headers()["service-worker-allowed"], "/");
        assert!(sw.text().await.unwrap().contains(r#"const MAIN = "https://ex.com";"#));
        // A Service Worker the page registers itself is replaced with ours
        let own = c.get(format!("{base}/sw.js")).header("service-worker", "script").header(header::COOKIE, cookie.clone()).send().await.unwrap().text().await.unwrap();
        assert!(own.contains("const MAIN"));

        // Home page: its own absolute addresses become relative, integrity stripped
        let home = r(&[("u", "https://ex.com/"), ("m", "GET"), ("nav", "1")]).await.unwrap();
        assert_eq!(home.status(), 200);
        assert!(home.headers()["content-type"].to_str().unwrap().starts_with("text/html"));
        // A 307 back to itself doesn't count; the main site's HTML carries the CSP blocking iframes
        assert!(home.headers().get("x-nexusvl-redirect").is_none());
        assert_eq!(home.headers()["x-nexusvl-csp"], FRAME_CSP);
        let home = home.text().await.unwrap();
        assert!(home.contains(r#"href="/about""#) && !home.contains("integrity"), "{home}");
        // Other domains left as is
        assert_eq!(r(&[("u", "https://cdn.ex.net/a.js"), ("m", "GET")]).await.unwrap().text().await.unwrap(), "console.log(1)");
        // The other spelling of the trailing slash; HEAD as GET
        assert_eq!(r(&[("u", "https://ex.com/about/"), ("m", "HEAD"), ("nav", "1")]).await.unwrap().status(), 200);
        // POST picks by body; a mismatched body gets the first copy of the same URL
        let one = hash(r#"{"n":1}"#);
        let two = hash(r#"{"n":2}"#);
        assert_eq!(r(&[("u", "https://ex.com/api"), ("m", "POST"), ("b", &two)]).await.unwrap().text().await.unwrap(), r#"{"q":2}"#);
        assert_eq!(r(&[("u", "https://ex.com/api"), ("m", "POST"), ("b", &one)]).await.unwrap().text().await.unwrap(), r#"{"q":1}"#);
        assert_eq!(r(&[("u", "https://ex.com/api"), ("m", "POST"), ("b", "ff")]).await.unwrap().status(), 200);
        // Redirects handed to the Service Worker
        let red = r(&[("u", "https://ex.com/old"), ("m", "GET"), ("nav", "1")]).await.unwrap();
        assert_eq!(red.headers()["x-nexusvl-redirect"], "https://ex.com/about");
        // A different timestamp in the query is still found; opening a page doesn't guess like this
        assert_eq!(r(&[("u", "https://ex.com/data.json?x=1&t=999"), ("m", "GET")]).await.unwrap().text().await.unwrap(), r#"{"d":1}"#);
        // Not recorded: a request from the page gets 404, opening the page gets a note page
        let miss = r(&[("u", "https://tracker.example/hit"), ("m", "GET")]).await.unwrap();
        assert_eq!((miss.status().as_u16(), miss.headers()["x-nexusvl-missing"].to_str().unwrap()), (404, "1"));
        let miss = r(&[("u", "https://ex.com/nope"), ("m", "GET"), ("nav", "1")]).await.unwrap();
        assert_eq!(miss.status(), 404);
        assert!(miss.text().await.unwrap().contains("https://ex.com/nope"));
        // A path in the manifest escaping the folder: not read
        assert_eq!(r(&[("u", "https://ex.com/../../etc/passwd"), ("m", "GET")]).await.unwrap().text().await.unwrap(), "");
        // Frozen copies, manifest, projects written by the AI (a directory gives index.html)
        assert_eq!(get("/__nexusvl/snapshots/p01.html").await.unwrap().text().await.unwrap(), "<p>frozen</p>");
        assert!(get("/__nexusvl/manifest").await.unwrap().text().await.unwrap().contains("\"start\":\"https://ex.com/\""));
        w("project/index.html", "<p>project</p>");
        w("project/styles.css", "p{}");
        assert_eq!(get("/__nexusvl/project/").await.unwrap().text().await.unwrap(), "<p>project</p>");
        let css = get("/__nexusvl/project/styles.css").await.unwrap();
        assert_eq!(css.headers()["content-type"], "text/css; charset=utf-8");
        assert_eq!(get("/__nexusvl/files/ex.com/index.html").await.unwrap().status(), 404);
        assert_eq!(recorded_file(dir, &m, "https://cdn.ex.net/a.js#x"), Some(dir.join("files/cdn.ex.net/a.js")));
        // Host doesn't match (DNS rebinding): rejected even with the token
        let bad = c.get(format!("{base}/")).header(header::HOST, format!("evil.example:{port}")).header(header::COOKIE, cookie.clone()).send().await.unwrap();
        assert_eq!(bad.status(), 403);

        // Video: a recorded whole file (206, Content-Range from start to end) answered by Range as 206 + Content-Range, and 200 without a Range; a partial recording serves only what falls inside it
        let rr = |u: &str, range: Option<&str>| {
            let qs: String = url::form_urlencoded::Serializer::new(String::new()).extend_pairs([("u", u), ("m", "GET")]).finish();
            let q = c.get(format!("{base}/__nexusvl/r?{qs}")).header(header::COOKIE, cookie.clone());
            match range {
                Some(x) => q.header("x-nexusvl-range", x),
                None => q,
            }
            .send()
        };
        let full = rr("https://ex.com/v.mp4", Some("bytes=0-")).await.unwrap();
        assert_eq!((full.status().as_u16(), full.headers()["content-range"].to_str().unwrap(), full.headers()["accept-ranges"].to_str().unwrap()), (206, "bytes 0-99/100", "bytes"));
        assert_eq!(full.bytes().await.unwrap().len(), 100);
        let mid = rr("https://ex.com/v.mp4", Some("bytes=10-19")).await.unwrap();
        assert_eq!((mid.status().as_u16(), mid.headers()["content-range"].to_str().unwrap()), (206, "bytes 10-19/100"));
        assert_eq!(mid.bytes().await.unwrap().to_vec(), (10u8..=19).collect::<Vec<_>>());
        let whole = rr("https://ex.com/v.mp4", None).await.unwrap();
        assert_eq!((whole.status().as_u16(), whole.headers().get("content-range").is_none()), (200, true));
        assert_eq!(rr("https://ex.com/v.mp4", Some("bytes=200-")).await.unwrap().status(), 416);
        // A file recorded as 200 still slices when the page asks for a Range
        let plain = rr("https://cdn.ex.net/a.js", Some("bytes=0-6")).await.unwrap();
        assert_eq!((plain.status().as_u16(), plain.headers()["content-range"].to_str().unwrap()), (206, "bytes 0-6/14"));
        assert_eq!(plain.text().await.unwrap(), "console");
        let part = rr("https://ex.com/part.mp4", Some("bytes=10-")).await.unwrap();
        assert_eq!((part.status().as_u16(), part.headers()["content-range"].to_str().unwrap()), (206, "bytes 10-49/1000"));
        assert_eq!(part.bytes().await.unwrap().len(), 40);
        assert_eq!(rr("https://ex.com/part.mp4", Some("bytes=500-")).await.unwrap().status(), 416);
    }

    /// A manifest written by an older extension has lone surrogate escapes (a title cut in the middle of an emoji): still readable
    #[test]
    fn loads_manifest_with_lone_surrogates() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join(MANIFEST), r#"{"version":1,"start":"https://ex.com/","title":"Ex \ud83d","pages":[{"url":"https://ex.com/","title":"\ude00"}],"entries":[]}"#).unwrap();
        let m = Manifest::load(d.path()).unwrap();
        assert_eq!((m.title.as_str(), m.pages[0].title.as_str()), ("Ex \u{fffd}", "\u{fffd}"));
    }

    #[test]
    fn content_ranges() {
        assert_eq!(parse_content_range("bytes 0-99/100"), Some((0, 99, 100)));
        assert_eq!(parse_content_range("bytes 10-19/1000"), Some((10, 19, 1000)));
        assert_eq!(parse_content_range("bytes */100"), None);
        assert_eq!(parse_content_range("bytes 5-200/100"), None);
        assert_eq!(parse_range(Some("bytes=-10"), 100), Ok(Some((90, 99))));
        assert_eq!(parse_range(Some("bytes=100-"), 100), Err(()));
    }
}
