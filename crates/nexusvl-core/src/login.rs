//! Sign-in and bot checks (plan section 3): site rules, when to send sign-in state, temporary cookies files, arguments for the download tools.
//!
//! The sign-in state comes from one of three places, only one per download (in this order):
//! 1. cookies brought by the browser extension (`AddRequest.cookies` and `user_agent`)
//! 2. the NexusVL sign-in window's store: the desktop app implements [`Store`], read out by the site's domain
//! 3. “Also read sign-in state from the browser” turned on in Settings: yt-dlp `--cookies-from-browser`
//!
//! YouTube is the exception: downloading a lot with an account's cookies may get the account restricted (yt-dlp's own warning), so by default they aren't sent;
//! they're only sent once this job has reported `need_login` / `need_verify` (age restriction, membership, a confirm-you're-not-a-bot check).
//!
//! Rule: a cookie's value only ever appears in memory and in a temporary file. Temporary files live in `<data>/work/auth/` (directory 700, files 600),
//! are used only by this run's child processes, and are deleted when the process ends (success, failure, cancel); they never go into queue.json, job records or error text, and never to the AI assistant.
//! A child process's error is scrubbed of cookie values with [`Auth::redact`] before it's classified.

use crate::config::Paths;
use anyhow::{Context, Result};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

// ------------------------------------------------------------------ Sites

/// A site with built-in rules.
#[derive(Debug)]
pub struct Site {
    /// Code name: youtube / bilibili / x … (used for the app's icons and the Settings row)
    pub id: &'static str,
    /// Site name. For names written in non-Latin script the English source is stored, translated for display with `i18n::dynamic` (marked with tr_key! in the table)
    pub name: &'static str,
    /// These domains and their subdomains all count as this site; only cookies for these domains are picked from the sign-in store
    pub domains: &'static [&'static str],
    /// Being signed in means one of these is present (has a value, isn't expired). The rules come from the cookies yt-dlp's extractors for each site look for
    pub login_cookies: &'static [&'static str],
    /// Address the sign-in window opens
    pub login_url: &'static str,
    /// What signing in gets you (the description on that Settings row). English source, translated for display with `i18n::dynamic`
    pub gain: &'static str,
    /// Listed in Settings by default (listed even when not signed in, to make signing in easy)
    pub featured: bool,
    /// Extra domains to clear on “sign out” (YouTube signs in with a Google account, so signing out clears the Google sign-in too)
    pub logout_also: &'static [&'static str],
}

/// The address of the “sign in” button on the YouTube page: the Google sign-in page, which returns to youtube.com once done (YouTube's cookies are set on the way back)
pub const YOUTUBE_LOGIN: &str = "https://accounts.google.com/ServiceLogin?service=youtube&uilel=3&passive=true&continue=https%3A%2F%2Fwww.youtube.com%2Fsignin%3Faction_handle_signin%3Dtrue%26app%3Ddesktop%26hl%3Dzh-CN%26next%3Dhttps%253A%252F%252Fwww.youtube.com%252F&hl=zh-CN";

pub static SITES: &[Site] = &[
    Site {
        id: "youtube",
        name: "YouTube",
        domains: &["youtube.com", "youtu.be", "youtube-nocookie.com"],
        // yt-dlp youtube/_base.py: SAPISID, or __Secure-3PAPISID when it's absent
        login_cookies: &["SAPISID", "__Secure-3PAPISID"],
        login_url: YOUTUBE_LOGIN,
        gain: crate::tr_key!("Used only for age-restricted and members-only videos, or when asked to confirm you're not a bot"),
        featured: true,
        logout_also: &["google.com"],
    },
    Site {
        id: "bilibili",
        name: crate::tr_key!("Bilibili"),
        domains: &["bilibili.com", "b23.tv"],
        login_cookies: &["SESSDATA"],
        login_url: "https://passport.bilibili.com/login",
        gain: crate::tr_key!("Download 1080P and above, and Premium videos"),
        featured: true,
        logout_also: &[],
    },
    Site {
        id: "x",
        name: "X",
        domains: &["x.com", "twitter.com"],
        login_cookies: &["auth_token"],
        login_url: "https://x.com/i/flow/login",
        gain: crate::tr_key!("Sign in to download restricted posts"),
        featured: true,
        logout_also: &[],
    },
    Site {
        id: "instagram",
        name: "Instagram",
        domains: &["instagram.com"],
        login_cookies: &["sessionid"],
        login_url: "https://www.instagram.com/accounts/login/",
        gain: crate::tr_key!("Sign in to download most posts"),
        featured: true,
        logout_also: &[],
    },
    Site {
        id: "douyin",
        name: crate::tr_key!("Douyin"),
        domains: &["douyin.com", "iesdouyin.com"],
        // yt-dlp tiktok.py: sign-in is checked via sid_tt; “wants new cookies” only requires the page to have been opened once (s_v_web_id), not necessarily signed in
        login_cookies: &["sid_tt", "sessionid"],
        login_url: "https://www.douyin.com/",
        gain: crate::tr_key!("If it asks for new cookies, just open the site once"),
        featured: true,
        logout_also: &[],
    },
    Site {
        id: "tiktok",
        name: "TikTok",
        domains: &["tiktok.com"],
        login_cookies: &["sid_tt", "sessionid"],
        login_url: "https://www.tiktok.com/login",
        gain: crate::tr_key!("Sign in for age-restricted and private videos"),
        featured: true,
        logout_also: &[],
    },
    Site {
        id: "facebook",
        name: "Facebook",
        domains: &["facebook.com", "fb.watch"],
        login_cookies: &["c_user"],
        login_url: "https://www.facebook.com/login/",
        gain: crate::tr_key!("Sign in for videos visible to friends only"),
        featured: false,
        logout_also: &[],
    },
    Site {
        id: "twitch",
        name: "Twitch",
        domains: &["twitch.tv"],
        login_cookies: &["auth-token"],
        login_url: "https://www.twitch.tv/login",
        gain: crate::tr_key!("Sign in for subscriber-only replays"),
        featured: false,
        logout_also: &[],
    },
    Site {
        id: "reddit",
        name: "Reddit",
        domains: &["reddit.com", "redd.it"],
        login_cookies: &["reddit_session"],
        login_url: "https://www.reddit.com/login/",
        gain: crate::tr_key!("Sign in for adult content and private communities"),
        featured: false,
        logout_also: &[],
    },
    Site {
        id: "niconico",
        name: "niconico",
        domains: &["nicovideo.jp"],
        login_cookies: &["user_session"],
        login_url: "https://account.nicovideo.jp/login",
        gain: crate::tr_key!("Sign in for high quality and premium videos"),
        featured: false,
        logout_also: &[],
    },
    Site {
        id: "xiaohongshu",
        name: crate::tr_key!("RedNote"),
        // Since 2026-11, opening xiaohongshu.com from outside mainland China redirects 302 to rednote.com, where the signed-in web_session is set on .rednote.com;
        // without it listed here, an existing sign-in isn't recognized and isn't sent with downloads (yt-dlp's requests to xiaohongshu.com get redirected to rednote.com too)
        domains: &["xiaohongshu.com", "xhslink.com", "rednote.com"],
        login_cookies: &["web_session"],
        // Don't write rednote.com directly: opening from mainland China doesn't redirect, it stays on xiaohongshu.com, so let the site decide
        login_url: "https://www.xiaohongshu.com/explore",
        gain: crate::tr_key!("Sign in to view some posts"),
        featured: false,
        logout_also: &[],
    },
];

/// The sign-in store's UUID (WKWebsiteDataStore(forIdentifier:), shared by all sites).
pub const STORE_UUID: [u8; 16] = [0x5c, 0x1a, 0x7e, 0x0f, 0x3b, 0x9d, 0x4d, 0x2e, 0x8a, 0x61, 0xc7, 0xf0, 0xe4, 0xb2, 0xd9, 0x13];

/// Release builds use the fixed [`STORE_UUID`]; test builds (CAPTAE_HOME set) derive one from the data directory, so tests can't touch the release sign-in store.
pub fn store_uuid(test_home: Option<&Path>) -> [u8; 16] {
    let Some(h) = test_home else { return STORE_UUID };
    use sha2::Digest;
    let d = sha2::Sha256::digest(format!("nexusvl-login-store:{}", h.display()).as_bytes());
    let mut b = [0u8; 16];
    b.copy_from_slice(&d[..16]);
    // Mark it as a version 4 UUID
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    b
}

/// The URL's host name (lowercase, www. removed)
pub fn host_of(url: &str) -> Option<String> {
    let u = url::Url::parse(url.trim()).ok()?;
    if !matches!(u.scheme(), "http" | "https") {
        return None;
    }
    let h = u.host_str()?.to_ascii_lowercase();
    Some(h.strip_prefix("www.").map(str::to_string).unwrap_or(h))
}

/// `host` is `domain` itself or one of its subdomains
pub fn host_under(host: &str, domain: &str) -> bool {
    let (h, d) = (host.trim_start_matches('.'), domain.trim_start_matches('.'));
    !d.is_empty() && (h.eq_ignore_ascii_case(d) || (h.len() > d.len() && h.to_ascii_lowercase().ends_with(&format!(".{}", d.to_ascii_lowercase()))))
}

pub fn site_by_id(id: &str) -> Option<&'static Site> {
    SITES.iter().find(|s| s.id == id)
}

/// Which built-in site a link belongs to
pub fn site_of(url: &str) -> Option<&'static Site> {
    let h = host_of(url)?;
    SITES.iter().find(|s| s.domains.iter().any(|d| host_under(&h, d)))
}

pub fn is_youtube(url: &str) -> bool {
    site_of(url).is_some_and(|s| s.id == "youtube")
}

/// Link → site code: built-in sites use the id, other sites use `host:hostname` (www. removed)
pub fn site_key(url: &str) -> Option<String> {
    if let Some(s) = site_of(url) {
        return Some(s.id.to_string());
    }
    host_of(url).map(|h| format!("host:{h}"))
}

/// Site code → which domains' cookies to pick from the sign-in store
pub fn key_domains(key: &str) -> Vec<String> {
    match key.strip_prefix("host:") {
        Some(h) => vec![h.to_string()],
        None => site_by_id(key).map(|s| s.domains.iter().map(|d| d.to_string()).collect()).unwrap_or_default(),
    }
}

/// Does this link belong to this site code (built-in sites by domain; `host:` by host name, subdomains count too)
pub fn url_in_key(url: &str, key: &str) -> bool {
    match (key.strip_prefix("host:"), host_of(url)) {
        (Some(k), Some(h)) => host_under(&h, k),
        (None, _) => site_of(url).is_some_and(|s| s.id == key),
        _ => false,
    }
}

/// Site code → display name (“Bilibili”, “example.com”). Returns the source form (the name stored in data), translated with `i18n::dynamic` when shown
pub fn key_name(key: &str) -> String {
    match key.strip_prefix("host:") {
        Some(h) => h.to_string(),
        None => site_by_id(key).map(|s| s.name.to_string()).unwrap_or_else(|| key.to_string()),
    }
}

/// Is this site signed in according to these cookies (looking at the sign-in cookie in the site rules). Sites without rules (host:…) are always false
pub fn logged_in(key: &str, cookies: &[Cookie], now: i64) -> bool {
    let Some(site) = site_by_id(key) else { return false };
    cookies.iter().any(|c| site.login_cookies.contains(&c.name.as_str()) && !c.value.is_empty() && !c.expired(now) && site.domains.iter().any(|d| host_under(c.bare_domain(), d)))
}

// ------------------------------------------------------------------ cookie

/// One cookie. Comes from the sign-in window's store or the browser extension (`chrome.cookies.getAll`'s result can be passed through as is:
/// name / value / domain / path / secure / httpOnly / hostOnly / expirationDate）。
///
/// the value only appears in memory and temporary files: `Debug` doesn't print it, and `AddRequest` strips it before writing queue.json.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cookie {
    pub name: String,
    #[serde(default)]
    pub value: String,
    /// `.bilibili.com` (leading dot: subdomains included) or `www.bilibili.com` (only that one host)
    pub domain: String,
    #[serde(default = "root_path")]
    pub path: String,
    #[serde(default)]
    pub secure: bool,
    #[serde(default)]
    pub http_only: bool,
    /// chrome.cookies' hostOnly: when true, only the `domain` host gets it (regardless of a leading dot)
    #[serde(default)]
    pub host_only: bool,
    /// Expiry time (Unix seconds); absent = session cookie. The extension's `expirationDate` (fractional seconds) is accepted too
    #[serde(default, alias = "expirationDate", deserialize_with = "de_secs", skip_serializing_if = "Option::is_none")]
    pub expires: Option<i64>,
}

fn root_path() -> String {
    "/".into()
}

fn de_secs<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Option<i64>, D::Error> {
    let v = Option::<serde_json::Value>::deserialize(d)?;
    Ok(v.and_then(|v| v.as_f64()).filter(|x| x.is_finite() && *x > 0.0).map(|x| x as i64))
}

impl fmt::Debug for Cookie {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The value isn't printed: AddRequest and job snapshots may be logged with {:?}
        f.debug_struct("Cookie").field("name", &self.name).field("domain", &self.domain).field("path", &self.path).field("value", &"<hidden>").finish()
    }
}

impl Cookie {
    pub fn bare_domain(&self) -> &str {
        self.domain.trim_start_matches('.')
    }
    /// Only the `domain` host gets it (no leading dot, or the extension said hostOnly)
    pub fn is_host_only(&self) -> bool {
        self.host_only || !self.domain.starts_with('.')
    }
    pub fn expired(&self, now: i64) -> bool {
        self.expires.is_some_and(|t| t <= now)
    }
    /// Safe to write into a Netscape file and into a Cookie request header: the name isn't empty, the name and value contain no tabs, newlines or other control characters,
    /// and the name contains no `=` or `;`. Anything failing these is skipped — yt-dlp prints the whole malformed line (value included) in its error
    pub fn writable(&self) -> bool {
        let bad = |s: &str| s.chars().any(|c| c.is_control());
        !self.name.is_empty() && !bad(&self.name) && !bad(&self.value) && !self.name.contains(['=', ';', ' ']) && !self.value.contains(';') && !self.bare_domain().is_empty() && !bad(&self.domain) && !bad(&self.path) && !self.domain.contains(' ')
    }
    /// Relates to this domain: the cookie's domain is it, a subdomain of it, or (when not restricted to a single host) a parent domain of it
    pub fn related_to(&self, domain: &str) -> bool {
        let cd = self.bare_domain();
        host_under(cd, domain) || (!self.is_host_only() && host_under(domain, cd))
    }
    /// Would the browser send it to this address (domain, path, https, expiry)
    pub fn applies_to(&self, url: &url::Url, now: i64) -> bool {
        let Some(host) = url.host_str() else { return false };
        let domain_ok = if self.is_host_only() { host.eq_ignore_ascii_case(self.bare_domain()) } else { host_under(host, self.bare_domain()) };
        let p = self.path.as_str();
        let path_ok = p.is_empty() || p == "/" || url.path() == p || url.path().starts_with(&format!("{}/", p.trim_end_matches('/'))) || (p.ends_with('/') && url.path().starts_with(p));
        domain_ok && path_ok && (!self.secure || url.scheme() == "https") && !self.expired(now) && self.writable()
    }
}

/// A `Cookie:` request header captured by the extension (`a=1; b=2`) → only the cookies for this URL's host.
pub fn from_header(header: &str, url: &str) -> Vec<Cookie> {
    let Ok(u) = url::Url::parse(url) else { return vec![] };
    let Some(host) = u.host_str() else { return vec![] };
    header
        .split(';')
        .filter_map(|p| {
            let (n, v) = p.trim().split_once('=')?;
            let n = n.trim();
            (!n.is_empty()).then(|| Cookie {
                name: n.to_string(),
                value: v.trim().to_string(),
                domain: host.to_ascii_lowercase(),
                path: "/".into(),
                secure: u.scheme() == "https",
                http_only: false,
                host_only: true,
                expires: None,
            })
        })
        .collect()
}

/// Netscape format (what yt-dlp `--cookies` and aria2 `--load-cookies` read).
/// No `#HttpOnly_` prefix: aria2 treats such lines as comments and skips them, and it means nothing to the download tools anyway.
/// The first column starts with a dot ⇔ the second column is TRUE; if they disagree yt-dlp errors out and prints the whole line.
pub fn netscape(cookies: &[Cookie], now: i64) -> String {
    let mut s = String::from("# Netscape HTTP Cookie File\n# Written by NexusVL for a single download; deleted when it ends.\n\n");
    for c in cookies.iter().filter(|c| c.writable() && !c.expired(now)) {
        let (domain, sub) = if c.is_host_only() { (c.bare_domain().to_string(), "FALSE") } else { (format!(".{}", c.bare_domain()), "TRUE") };
        let path = if c.path.is_empty() { "/" } else { c.path.as_str() };
        s.push_str(&format!("{domain}\t{sub}\t{path}\t{}\t{}\t{}\t{}\n", if c.secure { "TRUE" } else { "FALSE" }, c.expires.unwrap_or(0), c.name, c.value));
    }
    s
}

/// Directory for temporary cookies files: `<data>/work/auth`
pub fn auth_dir(paths: &Paths) -> PathBuf {
    paths.work.join("auth")
}

/// At startup, delete temporary cookies files left by a previous abnormal exit (older than `older`)
pub fn sweep(paths: &Paths, older: std::time::Duration) {
    let Ok(rd) = std::fs::read_dir(auth_dir(paths)) else { return };
    for e in rd.flatten() {
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_none_or(|age| age >= older);
        if old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// A temporary cookies file: permissions 600, deleted when this value is dropped (success, failure, cancel all pass through here).
pub struct CookieFile {
    path: PathBuf,
}

impl CookieFile {
    pub fn write(dir: &Path, cookies: &[Cookie]) -> Result<CookieFile> {
        std::fs::create_dir_all(dir).with_context(|| crate::tr!("Couldn't create {path}", path = dir.display()))?;
        let name: String = {
            use rand::Rng;
            let mut r = rand::rng();
            (0..12).map(|_| format!("{:02x}", r.random::<u8>())).collect()
        };
        let path = dir.join(format!("c-{name}.txt"));
        let body = netscape(cookies, crate::util::now_ms() / 1000);
        #[cfg(unix)]
        {
            use std::io::Write;
            use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
            // Created with 600 from the start (not created then chmod'ed, so there's no window where others can read it)
            let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path)?;
            f.write_all(body.as_bytes())?;
        }
        #[cfg(not(unix))]
        std::fs::write(&path, body)?;
        Ok(CookieFile { path })
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for CookieFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

impl fmt::Debug for CookieFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CookieFile").field("path", &self.path).finish()
    }
}

// ------------------------------------------------------------------ Sites signed in to

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    /// Signed into the account
    Login,
    /// Passed a bot check (no fixed cookie; the user clicked “Done”)
    Verify,
}

/// A site that has been signed in to / verified in NexusVL. Only the site and the time, no cookies at all.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Record {
    /// Site code (youtube / host:example.com)
    pub site: String,
    pub how: How,
    /// When (milliseconds); None when the sign-in store already had it and NexusVL didn't record a time
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<i64>,
}

/// `<data>/logins.json`: which sites have been signed in to, which things have been hinted about. Downloads use it to decide whether to read the sign-in store.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Logins {
    pub sites: Vec<Record>,
    /// Things already hinted about (e.g. "youtube": hinted the first time downloading with a YouTube account)
    pub told: Vec<String>,
}

impl Logins {
    pub fn load(p: &Path) -> Logins {
        std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    pub fn save(&self, p: &Path) -> Result<()> {
        let tmp = p.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(tmp, p)?;
        Ok(())
    }
    pub fn get(&self, key: &str) -> Option<&Record> {
        self.sites.iter().find(|r| r.site == key)
    }
    /// Record one (only one per site). Verifying a signed-in site again still counts as signed in
    pub fn mark(&mut self, key: &str, how: How, at: Option<i64>) {
        match self.sites.iter_mut().find(|r| r.site == key) {
            Some(r) => {
                if how == How::Login || r.how != How::Login {
                    r.how = how;
                }
                if at.is_some() {
                    r.at = at;
                }
            }
            None => self.sites.push(Record { site: key.to_string(), how, at }),
        }
    }
    pub fn forget(&mut self, key: &str) -> bool {
        let n = self.sites.len();
        self.sites.retain(|r| r.site != key);
        n != self.sites.len()
    }
    /// Which signed-in / verified site this link belongs to: built-in sites by code; other sites by host name, subdomains count too
    pub fn find_for_url(&self, url: &str) -> Option<&Record> {
        let key = site_key(url)?;
        if !key.starts_with("host:") {
            return self.get(&key);
        }
        let h = host_of(url)?;
        self.sites.iter().filter_map(|r| r.site.strip_prefix("host:").map(|d| (r, d))).filter(|(_, d)| host_under(&h, d)).max_by_key(|(_, d)| d.len()).map(|(r, _)| r)
    }
    /// Returns true the first time (and records it), false after that
    pub fn tell_once(&mut self, what: &str) -> bool {
        if self.told.iter().any(|t| t == what) {
            return false;
        }
        self.told.push(what.to_string());
        true
    }
}

// ------------------------------------------------------------------ When to send it

/// Browsers `--cookies-from-browser` supports (yt-dlp 2026.10.26's cookies.py; Arc isn't supported: yt-dlp can't unlock its keychain entry).
/// This is the whole table across the three systems; Safari only exists on macOS. What's selectable on this computer is in [`browsers`]
pub const BROWSERS: &[(&str, &str)] = &[
    ("chrome", "Chrome"),
    ("safari", "Safari"),
    ("edge", "Edge"),
    ("brave", "Brave"),
    ("firefox", "Firefox"),
    ("vivaldi", "Vivaldi"),
    ("opera", "Opera"),
    ("chromium", "Chromium"),
];

/// Browsers selectable on this computer (the order they're listed in Settings).
/// - macOS: the whole table as is.
/// - Windows: no Safari; Firefox comes first, because since Chrome 127 (Edge and other Chromium browsers followed one by one) cookies use app-bound encryption,
///   which yt-dlp can only try to decrypt via DPAPI and, failing that, reports `Failed to decrypt with DPAPI` and fails the whole download; the cookie database is also locked while the browser is open
///   (`Could not copy Chrome cookie database`). yt-dlp still hasn't solved this as of 2026 (issue #10927), so the Chromium family is marked “usually unreadable” ([`browser_readable`]).
/// - Linux: no Safari. The Chromium family's cookies are decrypted with a key from GNOME Keyring / KWallet, which yt-dlp picks by desktop environment (`_choose_linux_keyring`),
///   so NexusVL doesn't add forms like `chrome+gnomekeyring`: guessing wrong (e.g. LXQt using BASICTEXT) and specifying it by hand just trades one error for another, better to leave it to yt-dlp.
pub fn browsers() -> Vec<(&'static str, &'static str)> {
    let mut v: Vec<(&str, &str)> = BROWSERS.iter().copied().filter(|(id, _)| cfg!(target_os = "macos") || *id != "safari").collect();
    if cfg!(windows) {
        v.sort_by_key(|(id, _)| *id != "firefox");
    }
    v
}

/// Whether this browser's sign-in state is usually readable on this computer (Settings phrases its note based on this). On Windows the Chromium family can't be read, see [`browsers`]
pub fn browser_readable(id: &str) -> bool {
    !(cfg!(windows) && id != "firefox")
}

/// Settings value → `--cookies-from-browser` value; empty, unrecognized, or not on this system (Safari chosen on another system's settings) → None
pub fn browser_arg(setting: &str) -> Option<&'static str> {
    let s = setting.trim().to_ascii_lowercase();
    browsers().into_iter().find(|(id, _)| *id == s).map(|(id, _)| id)
}

/// The browser's name (Chrome, Safari… not translated); unrecognized gives “browser” (following the interface language)
pub fn browser_name(id: &str) -> String {
    BROWSERS.iter().find(|(b, _)| *b == id).map(|(_, n)| n.to_string()).unwrap_or_else(|| crate::tr!("the browser"))
}

/// yt-dlp failed to read the browser's sign-in state: one sentence for the user (unrecognized errors return None and are classified as usual).
/// The text is yt-dlp cookies.py's error; a failed browser read makes the whole read / download fail, so it must say which step and what to do
pub fn browser_failure_hint(text: &str, browser: &str) -> Option<String> {
    let l = text.to_ascii_lowercase();
    let name = browser_name(browser);
    if l.contains("failed to decrypt with dpapi") || l.contains("cannot decrypt v20") || l.contains("app-bound") {
        // Windows: app-bound encryption since Chrome 127
        Some(crate::tr!("Can't read sign-in from {browser}: on Windows, {browser} encrypts it so that only {browser} itself can read it. Switch to Firefox in Settings, or sign in to this site in NexusVL", browser = name))
    } else if l.contains("could not copy chrome cookie database") {
        // Windows: the cookie database is locked while the browser is open
        Some(crate::tr!("Can't read sign-in from {browser}: other apps can't read it while {browser} is open. Quit {browser} and try again, or sign in to this site in NexusVL", browser = name))
    } else if l.contains("failed to read from keyring") || l.contains("secretstorage not available") || l.contains("kwallet-query") || l.contains("failed to read networkwallet") {
        // Linux: the decryption key can't be fetched from GNOME Keyring / KWallet
        Some(crate::tr!("Can't read sign-in from {browser}: couldn't get its key from the system keyring (GNOME Keyring / KWallet). Make sure the keyring is unlocked, or sign in to this site in NexusVL", browser = name))
    } else if l.contains("could not find") && l.contains("cookies database") {
        Some(crate::tr!("Couldn't find sign-in data for {browser}: it isn't installed, or it's installed where yt-dlp can't find it (Flatpak or Snap)", browser = name))
    } else {
        None
    }
}

/// Which sign-in state this download uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// None
    None,
    /// Cookies brought by the browser extension
    Extension,
    /// This site's cookies from the NexusVL sign-in window's store (site code)
    Store(String),
    /// yt-dlp `--cookies-from-browser`
    Browser(&'static str),
}

/// Decide whether to send sign-in state (pure logic, covered by unit tests).
/// - `has_ext`: the extension brought cookies
/// - `needed`: this job has reported need_login / need_verify (YouTube only sends it then)
/// - `browser`: the browser chosen under “Also read sign-in state from the browser” in Settings (empty = off)
pub fn plan(url: &str, page_url: Option<&str>, has_ext: bool, needed: bool, logins: &Logins, browser: &str) -> Plan {
    let youtube = is_youtube(url) || page_url.is_some_and(is_youtube);
    if youtube && !needed {
        return Plan::None;
    }
    if has_ext {
        return Plan::Extension;
    }
    if let Some(r) = logins.find_for_url(url).or_else(|| page_url.and_then(|p| logins.find_for_url(p))) {
        return Plan::Store(r.site.clone());
    }
    match browser_arg(browser) {
        Some(b) => Plan::Browser(b),
        None => Plan::None,
    }
}

/// Whether there's any existing sign-in state to try (when YouTube reports need_login, this decides whether to attach it and retry right away)
pub fn available(url: &str, page_url: Option<&str>, has_ext: bool, logins: &Logins, browser: &str) -> bool {
    plan(url, page_url, has_ext, true, logins, browser) != Plan::None
}

/// The sign-in window's store, implemented by the desktop app (processes the command line and MCP start don't have it).
pub trait Store: Send + Sync + 'static {
    /// Cookies related to these domains (the domain itself, subdomains, parent domains; see [`Cookie::related_to`])
    fn cookies(&self, domains: Vec<String>) -> futures_util::future::BoxFuture<'static, Result<Vec<Cookie>>>;
}

/// The User-Agent the site pane actually uses, read by the desktop app from WebView2 (not changed on Windows, see [`login_user_agent`])
static LOGIN_UA: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);

/// The desktop app tells the core library the User-Agent the site pane actually uses (on Windows, read from WebView2 after the webview is created)
pub fn set_login_user_agent(ua: String) {
    if !ua.trim().is_empty() {
        *LOGIN_UA.write().unwrap() = Some(ua);
    }
}

/// The User-Agent used by the sign-in window's site pane; downloads send the same one (Cloudflare-style checks bind their result to the User-Agent).
/// - macOS, Linux: Safari's ([`safari_user_agent`]). macOS's engine is Safari's WebKit anyway; Linux's WebKitGTK is WebKit too,
///   but its own User-Agent says X11 / Linux and sites like Google treat it as an uncommon browser, so it masquerades as Safari the same way macOS does.
/// - Windows: WebView2's own (written like the Edge browser). WebView2 is Chromium-based, so masquerading as Safari would mismatch (the TLS fingerprint and Client Hints are Chromium's).
///   The desktop app builds one with [`edge_ua_for`] until it can read the real one.
pub fn login_user_agent() -> String {
    if let Some(ua) = LOGIN_UA.read().unwrap().clone() {
        return ua;
    }
    if cfg!(windows) {
        edge_ua_for("142")
    } else {
        safari_user_agent()
    }
}

/// Edge / WebView2's User-Agent on Windows (Chromium only reports the major version; the last three parts are always 0)
pub fn edge_ua_for(major: &str) -> String {
    format!("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{major}.0.0.0 Safari/537.36 Edg/{major}.0.0.0")
}

/// Safari's User-Agent on this Mac: the sign-in window and downloads use the same one, so Cloudflare-style checks can carry over.
/// The version is read from /Applications/Safari.app; when that fails (and on Linux) a recent version is used.
pub fn safari_user_agent() -> String {
    static UA: once_cell::sync::Lazy<String> = once_cell::sync::Lazy::new(|| safari_ua_for(&safari_version().unwrap_or_else(|| "18.6".into())));
    UA.clone()
}

pub fn safari_ua_for(version: &str) -> String {
    format!("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/{version} Safari/605.1.15")
}

fn safari_version() -> Option<String> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    let plist = "/Applications/Safari.app/Contents/Info.plist";
    let out = std::process::Command::new("/usr/bin/plutil").args(["-extract", "CFBundleShortVersionString", "raw", "-o", "-", plist]).output().ok()?;
    let v = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (out.status.success() && !v.is_empty() && v.len() < 16 && v.chars().all(|c| c.is_ascii_digit() || c == '.')).then_some(v)
}

/// User-Agent → yt-dlp `--impersonate` browser (the Chromium family all use chrome's TLS fingerprint)
pub fn ua_family(ua: &str) -> Option<&'static str> {
    let l = ua.to_ascii_lowercase();
    if l.contains("firefox/") {
        Some("firefox")
    } else if l.contains("chrome/") || l.contains("chromium/") || l.contains("edg/") {
        Some("chrome")
    } else if l.contains("safari/") && l.contains("version/") {
        Some("safari")
    } else {
        None
    }
}

/// `yt-dlp --list-impersonate-targets` output → [(browser, system)], all lowercase; ones marked unavailable are skipped
pub fn parse_targets(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter(|l| !l.contains("unavailable") && !l.starts_with('[') && !l.starts_with('-'))
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let (client, os) = (it.next()?, it.next()?);
            let c = client.split('-').next()?.to_ascii_lowercase();
            let o = os.split('-').next()?.to_ascii_lowercase();
            (c != "client" && it.next().is_some()).then_some((c, o))
        })
        .collect()
}

/// The system written in the User-Agent → yt-dlp `--impersonate` system name (windows / macos / linux / android / ios)
pub fn ua_os(ua: &str) -> Option<&'static str> {
    let l = ua.to_ascii_lowercase();
    if l.contains("windows nt") {
        Some("windows")
    } else if l.contains("iphone") || l.contains("ipad") {
        Some("ios")
    } else if l.contains("android") {
        Some("android")
    } else if l.contains("macintosh") || l.contains("mac os x") {
        Some("macos")
    } else if l.contains("linux") || l.contains("x11") {
        Some("linux")
    } else {
        None
    }
}

/// Choose the `--impersonate` value: prefer this browser's target on `os` (the system the User-Agent says), otherwise any system, and None if there's none (no such argument)
pub fn pick_impersonate(targets: &[(String, String)], family: &str, os: Option<&str>) -> Option<String> {
    if let Some(os) = os.filter(|o| targets.iter().any(|(c, t)| c == family && t == o)) {
        return Some(format!("{family}:{os}"));
    }
    targets.iter().any(|(c, _)| c == family).then(|| family.to_string())
}

/// Which browsers this yt-dlp can impersonate (asked once per yt-dlp). A user-specified yt-dlp may not ship curl_cffi,
/// in which case `--impersonate` errors out directly, so ask first.
pub async fn impersonate_targets(tools: &crate::tools::Toolbox) -> Vec<(String, String)> {
    static CACHE: once_cell::sync::Lazy<std::sync::Mutex<BTreeMap<PathBuf, Vec<(String, String)>>>> = once_cell::sync::Lazy::new(Default::default);
    let Ok(exe) = tools.path(crate::tools::Tool::YtDlp) else { return vec![] };
    if let Some(v) = CACHE.lock().unwrap().get(&exe) {
        return v.clone();
    }
    let mut c = tools.ytdlp_at(&exe);
    c.arg("--list-impersonate-targets");
    let v = match crate::tools::run_full(c, std::time::Duration::from_secs(60)).await {
        Ok(r) if r.ok => parse_targets(&format!("{}\n{}", String::from_utf8_lossy(&r.stdout), r.stderr)),
        _ => vec![],
    };
    CACHE.lock().unwrap().insert(exe, v.clone());
    v
}

/// Cookies brought by the extension → the sign-in state to send this time: the same User-Agent, impersonating the same browser family (TLS fingerprint).
/// When handed to yt-dlp, impersonating the Chrome family uses the impersonated User-Agent (see `Auth::ytdlp`); aria2 and NexusVL's own requests use the browser's
pub async fn extension_auth(cookies: Vec<Cookie>, user_agent: Option<String>, tools: &crate::tools::Toolbox, dir: PathBuf) -> Auth {
    let impersonate = match user_agent.as_deref().and_then(ua_family) {
        Some(f) => pick_impersonate(&impersonate_targets(tools).await, f, user_agent.as_deref().and_then(ua_os)),
        None => None,
    };
    let cookies = cookies.into_iter().filter(Cookie::writable).collect();
    Auth { cookies, user_agent, impersonate, browser: None, from: crate::tr!("sign-in from the browser extension"), dir }
}

/// Cookies read from the sign-in window store → the sign-in state to send this time: the same User-Agent as the sign-in window ([`login_user_agent`]), impersonating the same browser family
/// (macOS and Linux impersonate Safari, Windows impersonates Chrome; Cloudflare-style checks bind their result to the User-Agent and TLS fingerprint).
/// When impersonating the Chrome family yt-dlp adds no User-Agent of its own (see [`Auth::ytdlp`]); aria2 and NexusVL's own requests still use the sign-in window's
pub async fn store_auth(key: &str, how: How, cookies: Vec<Cookie>, tools: &crate::tools::Toolbox, dir: PathBuf) -> Auth {
    let ua = login_user_agent();
    let impersonate = pick_impersonate(&impersonate_targets(tools).await, ua_family(&ua).unwrap_or("safari"), ua_os(&ua));
    // The site name is shown in the interface language; spaces between CJK and Latin text such as “的 YouTube 账号” are added by tr! automatically (docs/I18N.md 2.2)
    let name = crate::i18n::dynamic(&key_name(key));
    let from = match how {
        How::Login => crate::tr!("your {site} account signed in through NexusVL", site = name),
        How::Verify => crate::tr!("your {site} verification in NexusVL", site = name),
    };
    Auth { cookies: cookies.into_iter().filter(Cookie::writable).collect(), user_agent: Some(ua), impersonate, browser: None, from, dir }
}

// ------------------------------------------------------------------ Prepared sign-in state

/// The sign-in state one job sends this time. `Debug` doesn't print cookie values.
#[derive(Clone, Default)]
pub struct Auth {
    pub cookies: Vec<Cookie>,
    pub user_agent: Option<String>,
    /// yt-dlp `--impersonate` (safari:macos / chrome:macos …); None when this yt-dlp doesn't support it
    pub impersonate: Option<String>,
    /// yt-dlp `--cookies-from-browser`
    pub browser: Option<String>,
    /// Human-readable source: “Bilibili signed in in NexusVL”, “brought by the browser extension”, “from Chrome”
    pub from: String,
    /// Where the temporary cookies file goes (`<data>/work/auth`)
    pub dir: PathBuf,
}

impl fmt::Debug for Auth {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Auth").field("cookies", &self.cookies.len()).field("from", &self.from).field("impersonate", &self.impersonate).field("browser", &self.browser).finish()
    }
}

impl Auth {
    pub fn is_empty(&self) -> bool {
        self.cookies.is_empty() && self.browser.is_none()
    }

    /// yt-dlp arguments. With cookies, a temporary file is written and the returned `CookieFile` must live until yt-dlp exits (dropping it deletes the file)
    pub fn ytdlp(&self) -> Result<(Vec<String>, Option<CookieFile>)> {
        let mut a: Vec<String> = vec![];
        let mut file = None;
        if !self.cookies.is_empty() {
            let f = CookieFile::write(&self.dir, &self.cookies)?;
            a.extend(["--cookies".into(), f.path().display().to_string()]);
            file = Some(f);
        } else if let Some(b) = &self.browser {
            a.extend(["--cookies-from-browser".into(), b.clone()]);
        }
        if self.is_empty() {
            return Ok((a, file));
        }
        // When impersonating the Chromium family (chrome / edge), don't change the User-Agent separately, use the impersonated one.
        // Measured with the extension sub-task on Bilibili, 2026-11-24: adding only the browser's User-Agent, or only impersonating Chrome, both read 15 formats;
        // adding both gives no formats at all (same when the User-Agent is written as the same version as the impersonated one; cause not understood).
        // Cost: Cloudflare checks bound to the User-Agent (cf_clearance) may not match; when hit, it simply reports “needs verification” and one verification in the NexusVL window fixes it.
        // Safari (the sign-in window path) still sends the same User-Agent, which measured fine; it's also sent when this yt-dlp can't impersonate.
        let chromium = self.impersonate.as_deref().is_some_and(|t| t.starts_with("chrome") || t.starts_with("edge"));
        if let Some(ua) = self.user_agent.as_ref().filter(|_| !chromium) {
            a.extend(["--user-agent".into(), ua.clone()]);
        }
        if let Some(t) = &self.impersonate {
            a.extend(["--impersonate".into(), t.clone()]);
        }
        Ok((a, file))
    }

    /// aria2c arguments (direct links): `--load-cookies`, `--user-agent`
    pub fn aria2(&self) -> Result<(Vec<String>, Option<CookieFile>)> {
        if self.cookies.is_empty() {
            return Ok((vec![], None));
        }
        let f = CookieFile::write(&self.dir, &self.cookies)?;
        let mut a = vec![format!("--load-cookies={}", f.path().display())];
        if let Some(ua) = &self.user_agent {
            a.push(format!("--user-agent={ua}"));
        }
        Ok((a, Some(f)))
    }

    /// The cookie jar used by places that make their own HTTP requests (the M3U8 engine, reading direct-link info)
    pub fn jar(&self) -> Jar {
        Jar(Arc::new(JarInner { cookies: self.cookies.clone(), user_agent: self.user_agent.clone().filter(|_| !self.cookies.is_empty()) }))
    }

    /// Replace cookie values appearing in text with `***` (a child process's error goes through this before being classified and recorded).
    /// Very short values (under 6 characters) aren't replaced, so as not to blank out normal words; such values aren't sign-in credentials anyway.
    pub fn redact(&self, text: &str) -> String {
        redact(text, &self.cookies)
    }
}

pub fn redact(text: &str, cookies: &[Cookie]) -> String {
    let mut vals: Vec<&str> = cookies.iter().map(|c| c.value.as_str()).filter(|v| v.chars().count() >= 6).collect();
    // Longest first: when one value contains another, it's never half-replaced
    vals.sort_by_key(|v| std::cmp::Reverse(v.len()));
    vals.dedup();
    let mut out = text.to_string();
    for v in vals {
        if out.contains(v) {
            out = out.replace(v, "***");
        }
        // Values in URLs may be percent-encoded
        let enc: String = url::form_urlencoded::byte_serialize(v.as_bytes()).collect();
        if enc != v && out.contains(&enc) {
            out = out.replace(&enc, "***");
        }
    }
    out
}

#[derive(Default)]
struct JarInner {
    cookies: Vec<Cookie>,
    user_agent: Option<String>,
}

/// The cookie jar used for own requests: picks the cookies each request should carry by address (never sends one site's cookie to another CDN).
#[derive(Clone, Default)]
pub struct Jar(Arc<JarInner>);

impl fmt::Debug for Jar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Jar({} cookies)", self.0.cookies.len())
    }
}

impl Jar {
    pub fn is_empty(&self) -> bool {
        self.0.cookies.is_empty()
    }
    /// The `Cookie` request header this address should carry
    pub fn header_for(&self, url: &str) -> Option<String> {
        let u = url::Url::parse(url).ok()?;
        let now = crate::util::now_ms() / 1000;
        let mut v: Vec<&Cookie> = self.0.cookies.iter().filter(|c| c.applies_to(&u, now)).collect();
        // Longer paths first (same as browsers)
        v.sort_by_key(|c| std::cmp::Reverse(c.path.len()));
        let s: Vec<String> = v.iter().map(|c| format!("{}={}", c.name, c.value)).collect();
        (!s.is_empty()).then(|| s.join("; "))
    }
    /// Add cookies to a request (and the browser's User-Agent, when the header doesn't specify one)
    pub fn apply(&self, mut r: reqwest::RequestBuilder, url: &str, headers: &BTreeMap<String, String>) -> reqwest::RequestBuilder {
        if let Some(c) = self.header_for(url) {
            r = r.header("Cookie", c);
        }
        if let Some(ua) = &self.0.user_agent {
            if !headers.keys().any(|k| k.eq_ignore_ascii_case("user-agent")) {
                r = r.header("User-Agent", ua);
            }
        }
        r
    }
}

/// Move a `Cookie` request header the extension put in `headers` into cookies (only for this URL's host), and remove it from the headers:
/// headers are spliced as is into the yt-dlp / aria2 command line, where any other program can see them with `ps`.
pub fn take_cookie_header(headers: &mut BTreeMap<String, String>, url: &str) -> Vec<Cookie> {
    let keys: Vec<String> = headers.keys().filter(|k| k.eq_ignore_ascii_case("cookie")).cloned().collect();
    let mut out = vec![];
    for k in keys {
        if let Some(v) = headers.remove(&k) {
            out.extend(from_header(&v, url));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ck(name: &str, value: &str, domain: &str) -> Cookie {
        Cookie { name: name.into(), value: value.into(), domain: domain.into(), path: "/".into(), secure: true, http_only: true, host_only: false, expires: Some(4_102_444_800) }
    }

    #[test]
    fn sites_and_keys() {
        assert_eq!(site_key("https://www.youtube.com/watch?v=x").as_deref(), Some("youtube"));
        assert_eq!(site_key("https://youtu.be/abc").as_deref(), Some("youtube"));
        assert_eq!(site_key("https://music.youtube.com/watch?v=x").as_deref(), Some("youtube"));
        assert_eq!(site_key("https://b23.tv/x").as_deref(), Some("bilibili"));
        assert_eq!(site_key("https://twitter.com/a/status/1").as_deref(), Some("x"));
        assert_eq!(site_key("https://www.example.com/v/1").as_deref(), Some("host:example.com"));
        assert_eq!(site_key("ftp://example.com/a"), None);
        // “notyoutube.com” isn't YouTube
        assert_eq!(site_key("https://notyoutube.com/x").as_deref(), Some("host:notyoutube.com"));
        assert_eq!(key_domains("x"), vec!["x.com", "twitter.com"]);
        assert_eq!(key_domains("host:example.com"), vec!["example.com"]);
        assert_eq!(key_name("bilibili"), "Bilibili");
        assert_eq!(key_name("host:example.com"), "example.com");
    }

    /// Sign-in detection rules for each site (plan 3.2)
    #[test]
    fn login_rules() {
        let now = 1_800_000_000;
        let yes = |key: &str, c: Cookie| logged_in(key, &[c], now);
        assert!(yes("youtube", ck("SAPISID", "abc", ".youtube.com")));
        assert!(yes("youtube", ck("__Secure-3PAPISID", "abc", ".youtube.com")));
        // Google's own account cookies (.google.com) don't count as signed in to YouTube
        assert!(!yes("youtube", ck("SAPISID", "abc", ".google.com")));
        assert!(!yes("youtube", ck("VISITOR_INFO1_LIVE", "abc", ".youtube.com")));
        assert!(yes("bilibili", ck("SESSDATA", "abc", ".bilibili.com")));
        assert!(!yes("bilibili", ck("buvid3", "abc", ".bilibili.com")));
        assert!(yes("x", ck("auth_token", "abc", ".x.com")));
        assert!(yes("x", ck("auth_token", "abc", ".twitter.com")));
        assert!(!yes("x", ck("guest_id", "abc", ".x.com")));
        assert!(yes("instagram", ck("sessionid", "abc", ".instagram.com")));
        assert!(!yes("instagram", ck("csrftoken", "abc", ".instagram.com")));
        assert!(yes("douyin", ck("sid_tt", "abc", ".douyin.com")));
        assert!(!yes("douyin", ck("s_v_web_id", "abc", ".douyin.com")));
        // RedNote: opening from mainland China stays on xiaohongshu.com, elsewhere it redirects to rednote.com; web_session on either counts
        assert!(yes("xiaohongshu", ck("web_session", "abc", ".xiaohongshu.com")));
        assert!(yes("xiaohongshu", ck("web_session", "abc", ".rednote.com")));
        assert!(!yes("xiaohongshu", ck("a1", "abc", ".rednote.com")));
        assert_eq!(site_key("https://www.rednote.com/explore/6b0336bd000000001b01ff7f").as_deref(), Some("xiaohongshu"));
        // Expired or empty ones don't count
        let mut old = ck("SESSDATA", "abc", ".bilibili.com");
        old.expires = Some(now - 1);
        assert!(!yes("bilibili", old));
        assert!(!yes("bilibili", ck("SESSDATA", "", ".bilibili.com")));
        // Session cookies (no expiry time) count
        let mut sess = ck("SESSDATA", "abc", ".bilibili.com");
        sess.expires = None;
        assert!(yes("bilibili", sess));
        // Sites without rules: can't tell, always false (a bot check waits for the user to click “Done”)
        assert!(!yes("host:example.com", ck("cf_clearance", "abc", ".example.com")));
    }

    /// When cookies are sent (plan 3.2 / 3.4), especially the YouTube exception
    #[test]
    fn when_to_send() {
        let mut l = Logins::default();
        let yt = "https://www.youtube.com/watch?v=mC73amqYFpQ";
        let bili = "https://www.bilibili.com/video/BV121yjzQEWf";
        // Nothing at all: send none
        assert_eq!(plan(bili, None, false, false, &l, ""), Plan::None);
        // Signed in to Bilibili in NexusVL: sent from the start
        l.mark("bilibili", How::Login, Some(1));
        assert_eq!(plan(bili, None, false, false, &l, ""), Plan::Store("bilibili".into()));
        // Signed in to YouTube: still not sent, unless this job has reported need_login / need_verify
        l.mark("youtube", How::Login, Some(1));
        assert_eq!(plan(yt, None, false, false, &l, ""), Plan::None);
        assert_eq!(plan(yt, None, false, true, &l, ""), Plan::Store("youtube".into()));
        // Cookies brought by the extension take priority; YouTube still only when needed
        assert_eq!(plan(bili, None, true, false, &l, ""), Plan::Extension);
        assert_eq!(plan(yt, None, true, false, &l, ""), Plan::None);
        assert_eq!(plan(yt, None, true, true, &l, ""), Plan::Extension);
        // An M3U8 sniffed by the extension: the media address is on a CDN, so the site is taken from the source page
        let cdn = "https://upos-sz-mirror.bilivideo.com/a.m3u8";
        assert_eq!(plan(cdn, Some(bili), false, false, &l, ""), Plan::Store("bilibili".into()));
        assert_eq!(plan(cdn, Some(yt), false, false, &l, ""), Plan::None);
        // Browser reading turned on in Settings: sites not signed in to in NexusVL use the browser's; YouTube still only when needed
        let ig = "https://www.instagram.com/p/C9xYzAbCdEf/";
        assert_eq!(plan(ig, None, false, false, &l, "chrome"), Plan::Browser("chrome"));
        assert_eq!(plan(bili, None, false, false, &l, "chrome"), Plan::Store("bilibili".into()));
        l.forget("youtube");
        assert_eq!(plan(yt, None, false, false, &l, "firefox"), Plan::None);
        assert_eq!(plan(yt, None, false, true, &l, "firefox"), Plan::Browser("firefox"));
        // Safari only exists on macOS: on other systems it's as good as off (settings copied from a Mac)
        assert_eq!(plan(yt, None, false, true, &l, "safari") == Plan::Browser("safari"), cfg!(target_os = "macos"));
        // An unrecognized browser (e.g. arc) is as good as off
        assert_eq!(plan(ig, None, false, false, &l, "arc"), Plan::None);
        assert!(!available(yt, None, false, &l, ""));
        assert!(available(yt, None, false, &l, "chrome"));
        // A verified ordinary site: subdomains count too
        l.mark("host:example.com", How::Verify, Some(2));
        assert_eq!(plan("https://video.example.com/v/1", None, false, false, &l, ""), Plan::Store("host:example.com".into()));
        assert_eq!(plan("https://example.org/v/1", None, false, false, &l, ""), Plan::None);
    }

    #[test]
    fn records() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("logins.json");
        let mut l = Logins::load(&p);
        assert!(l.sites.is_empty());
        l.mark("douyin", How::Verify, Some(10));
        // Verified first, signed in second: counted as signed in; verifying a signed-in site again is still signed in
        l.mark("douyin", How::Login, Some(20));
        l.mark("douyin", How::Verify, Some(30));
        assert_eq!(l.get("douyin").map(|r| (r.how, r.at)), Some((How::Login, Some(30))));
        assert!(l.tell_once("youtube"));
        assert!(!l.tell_once("youtube"));
        l.save(&p).unwrap();
        let back = Logins::load(&p);
        assert_eq!(back, l);
        // The file holds only the site and the time, no cookies
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.contains("douyin") && !text.contains("value"));
        let mut back = back;
        assert!(back.forget("douyin") && !back.forget("douyin"));
    }

    /// Netscape format: both yt-dlp and aria2 must be able to read it
    #[test]
    fn netscape_format() {
        let mut host_only = ck("ct0", "v2", "x.com");
        host_only.secure = false;
        host_only.expires = None;
        let mut bad = ck("evil", "a\tb", ".x.com");
        bad.http_only = false;
        let mut gone = ck("old", "zzz", ".x.com");
        gone.expires = Some(100);
        let text = netscape(&[ck("auth_token", "secret-1", ".x.com"), host_only, bad, gone], 1_000);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "# Netscape HTTP Cookie File");
        let rows: Vec<Vec<&str>> = lines.iter().filter(|l| !l.starts_with('#') && !l.is_empty()).map(|l| l.split('\t').collect()).collect();
        assert_eq!(rows.len(), 2, "rows with a tab in the value, and expired ones, are skipped: {text}");
        assert_eq!(rows[0], vec![".x.com", "TRUE", "/", "TRUE", "4102444800", "auth_token", "secret-1"]);
        // Single host only: the first column has no dot, the second is FALSE; a session cookie's expiry is written as 0
        assert_eq!(rows[1], vec!["x.com", "FALSE", "/", "FALSE", "0", "ct0", "v2"]);
        assert!(!text.contains("#HttpOnly_"));
        // The extension said hostOnly: even with a leading dot on the domain, only this one host gets it
        let mut ho = ck("a", "b", ".m.x.com");
        ho.host_only = true;
        assert!(netscape(&[ho], 1_000).contains("\nm.x.com\tFALSE\t"));
    }

    /// Temporary file: permissions 600, directory 700, deleted once used (dropped)
    #[cfg(unix)]
    #[test]
    fn temp_file_lifecycle() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let adir = dir.path().join("work/auth");
        let f = CookieFile::write(&adir, &[ck("SESSDATA", "s3cr3t-value", ".bilibili.com")]).unwrap();
        let p = f.path().to_path_buf();
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(&adir).unwrap().permissions().mode() & 0o777, 0o700);
        assert!(std::fs::read_to_string(&p).unwrap().contains("s3cr3t-value"));
        drop(f);
        assert!(!p.exists(), "deleted once dropped");
        // Left behind by a previous abnormal exit: cleaned up at startup
        let paths = Paths::portable(dir.path());
        std::fs::create_dir_all(auth_dir(&paths)).unwrap();
        let left = auth_dir(&paths).join("c-left.txt");
        std::fs::write(&left, "x").unwrap();
        sweep(&paths, std::time::Duration::from_secs(600));
        assert!(left.exists(), "one just written (and possibly in use) isn't deleted");
        sweep(&paths, std::time::Duration::ZERO);
        assert!(!left.exists());
    }

    #[test]
    fn ytdlp_args() {
        let dir = tempfile::tempdir().unwrap();
        // The sign-in window's store: cookies file + Safari's User-Agent + impersonate Safari
        let a = Auth { cookies: vec![ck("SESSDATA", "v", ".bilibili.com")], user_agent: Some(safari_ua_for("27.2")), impersonate: Some("safari:macos".into()), browser: None, from: "x".into(), dir: dir.path().to_path_buf() };
        let (args, file) = a.ytdlp().unwrap();
        let file = file.unwrap();
        assert_eq!(args[0], "--cookies");
        assert_eq!(args[1], file.path().display().to_string());
        assert!(args.windows(2).any(|w| w[0] == "--user-agent" && w[1].contains("Version/27.2 Safari/605.1.15")));
        assert!(args.windows(2).any(|w| w[0] == "--impersonate" && w[1] == "safari:macos"));
        // Reading the browser: --cookies-from-browser, no file written, User-Agent unchanged
        let b = Auth { browser: Some("chrome".into()), dir: dir.path().to_path_buf(), ..Default::default() };
        let (args, file) = b.ytdlp().unwrap();
        assert_eq!(args, vec!["--cookies-from-browser", "chrome"]);
        assert!(file.is_none());
        // Brought by the extension (Chrome family): impersonate chrome, don't change the User-Agent (adding both makes Bilibili return an empty format list); aria2 still uses the browser's User-Agent
        let chrome_ua = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/142.0.0.0 Safari/537.36";
        let c = Auth { cookies: vec![ck("SESSDATA", "v", ".bilibili.com")], user_agent: Some(chrome_ua.into()), impersonate: Some("chrome:macos".into()), browser: None, from: "x".into(), dir: dir.path().to_path_buf() };
        let (args, cf) = c.ytdlp().unwrap();
        assert!(args.windows(2).any(|w| w[0] == "--impersonate" && w[1] == "chrome:macos"));
        assert!(!args.iter().any(|x| x == "--user-agent"), "{args:?}");
        drop(cf);
        let (args, cf) = c.aria2().unwrap();
        assert!(args.iter().any(|x| x == &format!("--user-agent={chrome_ua}")));
        drop(cf);
        // This yt-dlp can't impersonate (no curl_cffi): send the browser's User-Agent anyway
        let d = Auth { impersonate: None, ..c.clone() };
        let (args, cf) = d.ytdlp().unwrap();
        assert!(args.windows(2).any(|w| w[0] == "--user-agent" && w[1] == chrome_ua));
        drop(cf);
        // Nothing at all: add no arguments
        let (args, file) = Auth::default().ytdlp().unwrap();
        assert!(args.is_empty() && file.is_none());
        // aria2
        let (args, file) = a.aria2().unwrap();
        assert_eq!(args[0], format!("--load-cookies={}", file.as_ref().unwrap().path().display()));
        assert!(args[1].starts_with("--user-agent=Mozilla/5.0 (Macintosh"));
        drop(file);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1, "all used files are deleted, only the one still in use above remains");
    }

    #[test]
    fn impersonate_targets_parse() {
        let out = "[info] Available impersonate targets\nClient          OS           Source\n--------------------------------------\nChrome-133      Macos-15     curl_cffi\nSafari-27.0     Macos-27     curl_cffi\nSafari-26.0     Ios-26.0     curl_cffi\nEdge-101        Windows-10   curl_cffi\nFirefox-135     Macos-14     curl_cffi (unavailable)\n";
        let t = parse_targets(out);
        assert!(t.contains(&("safari".into(), "macos".into())) && t.contains(&("edge".into(), "windows".into())));
        assert!(!t.iter().any(|(c, _)| c == "firefox" || c == "client"));
        assert_eq!(pick_impersonate(&t, "safari", Some("macos")).as_deref(), Some("safari:macos"));
        // Picked by the system the User-Agent says: Edge has a Windows target, Chrome doesn't, so no system restriction
        assert_eq!(pick_impersonate(&t, "edge", Some("windows")).as_deref(), Some("edge:windows"));
        assert_eq!(pick_impersonate(&t, "edge", None).as_deref(), Some("edge"));
        assert_eq!(pick_impersonate(&t, "chrome", Some("windows")).as_deref(), Some("chrome"));
        assert_eq!(pick_impersonate(&t, "chrome", Some("macos")).as_deref(), Some("chrome:macos"));
        assert_eq!(pick_impersonate(&t, "firefox", Some("macos")), None);
        assert_eq!(pick_impersonate(&[], "safari", Some("macos")), None);
        assert_eq!(ua_family(&safari_ua_for("27.2")), Some("safari"));
        // System
        assert_eq!(ua_os(&safari_ua_for("27.2")), Some("macos"));
        assert_eq!(ua_os(&edge_ua_for("142")), Some("windows"));
        assert_eq!(ua_family(&edge_ua_for("142")), Some("chrome"));
        assert_eq!(ua_os("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/142.0.0.0 Safari/537.36"), Some("linux"));
        assert_eq!(ua_os("Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/142.0.0.0 Mobile Safari/537.36"), Some("android"));
        assert_eq!(ua_os("Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1"), Some("ios"));
        assert_eq!(ua_os("curl/8"), None);
        assert_eq!(ua_family("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/142.0.0.0 Safari/537.36 Edg/142.0.0.0"), Some("chrome"));
        assert_eq!(ua_family("Mozilla/5.0 (Macintosh; Intel Mac OS X 10.15; rv:145.0) Gecko/20100101 Firefox/145.0"), Some("firefox"));
    }

    /// The sign-in window's User-Agent: WebView2's (Chromium) on Windows, Safari's on macOS and Linux; once the desktop app reads the real one, use that
    #[test]
    fn login_window_user_agent() {
        let ua = login_user_agent();
        if cfg!(windows) {
            assert_eq!((ua_family(&ua), ua_os(&ua)), (Some("chrome"), Some("windows")));
        } else {
            assert_eq!((ua_family(&ua), ua_os(&ua)), (Some("safari"), Some("macos")));
        }
        set_login_user_agent("  ".into());
        assert_eq!(login_user_agent(), ua, "empty doesn't count");
    }

    /// Which browsers are selectable on each system; browser-read failures are recognized
    #[test]
    fn browsers_per_system() {
        let ids: Vec<&str> = browsers().iter().map(|(id, _)| *id).collect();
        assert_eq!(ids.contains(&"safari"), cfg!(target_os = "macos"));
        assert!(ids.contains(&"firefox") && ids.contains(&"chrome") && ids.contains(&"edge"));
        if cfg!(windows) {
            assert_eq!(ids[0], "firefox");
            assert!(!browser_readable("chrome") && browser_readable("firefox"));
        } else {
            assert!(browser_readable("chrome") && browser_readable("firefox"));
        }
        assert_eq!(browser_arg(" Firefox "), Some("firefox"));
        let dpapi = "ERROR: Failed to decrypt with DPAPI. See  https://github.com/yt-dlp/yt-dlp/issues/10927  for more info";
        assert!(browser_failure_hint(dpapi, "chrome").unwrap().contains("Chrome"));
        let locked = "ERROR: Could not copy Chrome cookie database. See  https://github.com/yt-dlp/yt-dlp/issues/7271  for more info";
        assert!(browser_failure_hint(locked, "edge").unwrap().contains("Edge"));
        assert!(browser_failure_hint("WARNING: failed to read from keyring", "chrome").is_some());
        assert!(browser_failure_hint("ERROR: could not find firefox cookies database in \"/home/a/.mozilla/firefox\"", "firefox").is_some());
        assert_eq!(browser_failure_hint("ERROR: [youtube] x: Sign in to confirm your age", "chrome"), None);
    }

    /// No cookie values in logs or error text
    #[test]
    fn redaction() {
        let a = Auth { cookies: vec![ck("SESSDATA", "a1b2c3d4%2Ce5", ".bilibili.com"), ck("x", "abc", ".bilibili.com")], ..Default::default() };
        let err = "ERROR: [BiliBili] 1: HTTP Error 412 for https://api.bilibili.com/x?SESSDATA=a1b2c3d4%2Ce5 cookie a1b2c3d4%252Ce5";
        let r = a.redact(err);
        assert!(!r.contains("a1b2c3d4%2Ce5") && !r.contains("a1b2c3d4%252Ce5"), "{r}");
        assert!(r.contains("SESSDATA=***"));
        // Very short values aren't replaced (not credentials, and replacing them would blank out normal words)
        assert!(a.redact("abc def").contains("abc"));
        // Debug doesn't print the value
        let d = format!("{:?} {:?}", a.cookies[0], a);
        assert!(!d.contains("a1b2c3d4"), "{d}");
    }

    #[test]
    fn jar_picks_by_url() {
        let mut path = ck("p", "on-path", ".cdn.example.com");
        path.path = "/videos".into();
        let mut plain = ck("plain", "only-https-no", "media.example.com");
        plain.secure = true;
        let jar = Auth { cookies: vec![ck("auth", "tok", ".example.com"), path, plain, ck("other", "nope", ".other.net")], ..Default::default() }.jar();
        assert_eq!(jar.header_for("https://cdn.example.com/videos/1.ts").as_deref(), Some("p=on-path; auth=tok"));
        assert_eq!(jar.header_for("https://cdn.example.com/img/1.png").as_deref(), Some("auth=tok"));
        // Single-host only: subdomains don't get it; secure: http doesn't get it
        assert_eq!(jar.header_for("https://a.media.example.com/x").as_deref(), Some("auth=tok"));
        assert_eq!(jar.header_for("http://media.example.com/x"), None, "a secure cookie isn't sent over http");
        assert_eq!(jar.header_for("https://media.example.com/x").as_deref(), Some("auth=tok; plain=only-https-no"));
        // Another site (CDN) doesn't get this site's cookie
        assert_eq!(jar.header_for("https://evil.net/x"), None);
        assert!(Jar::default().header_for("https://example.com/").is_none());
    }

    #[test]
    fn cookie_header_moves_out_of_headers() {
        let mut h = BTreeMap::from([("Referer".to_string(), "https://a.com/".to_string()), ("cookie".to_string(), "sid=12345678; theme=dark".to_string())]);
        let c = take_cookie_header(&mut h, "https://media.a.com/v.m3u8");
        assert_eq!(h.len(), 1);
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].name.as_str(), c[0].value.as_str(), c[0].domain.as_str(), c[0].is_host_only()), ("sid", "12345678", "media.a.com", true));
    }

    /// The extension passes chrome.cookies.getAll's result directly
    #[test]
    fn chrome_cookie_shape() {
        let v = serde_json::json!({"name": "SESSDATA", "value": "v", "domain": ".bilibili.com", "path": "/", "secure": true, "httpOnly": true, "hostOnly": false,
            "session": false, "expirationDate": 1795450609.123, "sameSite": "no_restriction", "storeId": "0"});
        let c: Cookie = serde_json::from_value(v).unwrap();
        assert_eq!((c.expires, c.http_only, c.is_host_only()), (Some(1795450609), true, false));
        let s: Cookie = serde_json::from_value(serde_json::json!({"name": "a", "value": "b", "domain": "x.com", "session": true})).unwrap();
        assert_eq!((s.expires, s.path.as_str(), s.is_host_only()), (None, "/", true));
        // Passed through as is when forwarding (host → desktop)
        let back: Cookie = serde_json::from_value(serde_json::to_value(&c).unwrap()).unwrap();
        assert_eq!(back, c);
    }

    #[test]
    fn store_ids() {
        assert_eq!(store_uuid(None), STORE_UUID);
        let a = store_uuid(Some(Path::new("/tmp/a")));
        assert_ne!(a, STORE_UUID);
        assert_eq!(a, store_uuid(Some(Path::new("/tmp/a"))), "the same for the same test directory every time");
        assert_ne!(a, store_uuid(Some(Path::new("/tmp/b"))));
        assert_eq!((a[6] >> 4, a[8] >> 6), (4, 2));
        assert_eq!((STORE_UUID[6] >> 4, STORE_UUID[8] >> 6), (4, 2));
        assert_eq!(site_by_id("youtube").unwrap().logout_also, &["google.com"]);
    }

    #[test]
    fn related_domains() {
        assert!(ck("a", "b", ".youtube.com").related_to("youtube.com"));
        assert!(ck("a", "b", "www.youtube.com").related_to("youtube.com"));
        assert!(!ck("a", "b", ".google.com").related_to("youtube.com"));
        // A cookie on the parent domain (cf_clearance is often set on .example.com) counts for video.example.com too
        assert!(ck("cf_clearance", "b", ".example.com").related_to("video.example.com"));
        assert!(!ck("a", "b", "example.com").related_to("video.example.com"));
        assert!(host_under("a.b.example.com", "example.com") && !host_under("badexample.com", "example.com"));
    }
}
