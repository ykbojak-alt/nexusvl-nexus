//! The Windows (WebView2) implementation of the sign-in window, used by login.rs (how it works and why: docs/DESIGN.md section 5.1).
//!
//! - Sign-in storage: the website webview uses a separate WebView2 user data directory (`WebviewBuilder::data_directory`). WebView2's rule is that the environment settings for one data directory
//!   must match; different directories mean different environments and different browser processes, and putting two webviews with different directories in one window is fine
//!   (wry 0.55 builds its own environment per webview, see `wry::webview2::InnerWebView::create_environment`).
//! - Reading and deleting cookies: calls `ICoreWebView2CookieManager` directly via webview2-com. Not Tauri / wry's cookie API:
//!   they go through the cookie crate, which strips the leading dot from `.youtube.com`, losing the difference between "this one host" and "subdomains", and cannot delete the dot-prefixed ones;
//!   wry's `cookies()` also waits for the result on the main thread (`wait_with_pump`), which would block if called from a sync command. Everything here is asynchronous: started on the main thread, with the result delivered through a completion callback.
//! - Blocking: wry attaches Tauri's protocols (`http://asset.localhost/...`, `ipc.`, `tauri.`) as WebResourceRequested filters on every webview,
//!   so the website webview's page could also use `<img src="http://asset.localhost/...">` to read files NexusVL can read (the same problem as asset: on macOS).
//!   Removing these filters on the website webview stops the events, so wry's handler never serves it content (requests go out to the network as usual,
//!   `*.localhost` points at the local machine, as in an ordinary browser). We do not add our own filter to answer 403: WebResourceRequested handlers are called one by one,
//!   and wry's takes the request first and answers it asynchronously, overriding our reply.
//!
//! Every function here may only be called on the main thread (Tauri's `with_webview` callback runs on the main thread).

use nexusvl_core::login::Cookie;
use std::cell::RefCell;
use std::rc::Rc;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2, ICoreWebView2Controller, ICoreWebView2Cookie, ICoreWebView2CookieList, ICoreWebView2CookieManager, ICoreWebView2Settings2, ICoreWebView2_2, ICoreWebView2_22, ICoreWebView2_8,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL,
};
use webview2_com::{take_pwstr, GetCookiesCompletedHandler};
use windows_core::{Interface, BOOL, HSTRING, PCWSTR, PWSTR};

type WinResult<T> = windows_core::Result<T>;

fn webview(c: &ICoreWebView2Controller) -> WinResult<ICoreWebView2> {
    unsafe { c.CoreWebView2() }
}

fn cookie_manager(c: &ICoreWebView2Controller) -> WinResult<ICoreWebView2CookieManager> {
    unsafe { webview(c)?.cast::<ICoreWebView2_2>()?.CookieManager() }
}

fn text(get: impl FnOnce(*mut PWSTR) -> WinResult<()>) -> WinResult<String> {
    let mut p = PWSTR::null();
    get(&mut p)?;
    Ok(take_pwstr(p))
}

fn flag(get: impl FnOnce(*mut BOOL) -> WinResult<()>) -> WinResult<bool> {
    let mut b = BOOL::default();
    get(&mut b)?;
    Ok(b.as_bool())
}

/// WebView2 cookie -> the core library's. Domain keeps the dot as-is: `.youtube.com` covers subdomains, `x.com` is this one host (WebView2 docs: these count as different domains)
fn convert(c: &ICoreWebView2Cookie) -> WinResult<Cookie> {
    unsafe {
        let session = flag(|b| c.IsSession(b))?;
        let mut exp = 0f64;
        c.Expires(&mut exp)?;
        Ok(Cookie {
            name: text(|p| c.Name(p))?,
            value: text(|p| c.Value(p))?,
            domain: text(|p| c.Domain(p))?,
            path: text(|p| c.Path(p))?,
            secure: flag(|b| c.IsSecure(b))?,
            http_only: flag(|b| c.IsHttpOnly(b))?,
            host_only: false,
            // A session cookie's Expires is -1
            expires: (!session && exp > 0.0).then_some(exp as i64),
        })
    }
}

fn list(l: Option<ICoreWebView2CookieList>) -> WinResult<Vec<(ICoreWebView2Cookie, Cookie)>> {
    let Some(l) = l else { return Ok(vec![]) };
    let mut n = 0u32;
    unsafe { l.Count(&mut n)? };
    let mut out = Vec::with_capacity(n as usize);
    for i in 0..n {
        let raw = unsafe { l.GetValueAtIndex(i)? };
        // Skip the odd one that cannot be read, rather than failing the whole batch
        if let Ok(c) = convert(&raw) {
            out.push((raw, c));
        }
    }
    Ok(out)
}

/// Read all cookies from sign-in storage (along with the original WebView2 objects; deleting uses the originals, so the domain matches with or without the dot). `done` is called only once
fn get_all(c: &ICoreWebView2Controller, done: impl FnOnce(Result<Vec<(ICoreWebView2Cookie, Cookie)>, String>) + 'static) {
    // On a failed start the completion callback never comes, so call it ourselves; on success hand it to the completion callback
    let done = Rc::new(RefCell::new(Some(done)));
    let d2 = done.clone();
    let handler = GetCookiesCompletedHandler::create(Box::new(move |hr, l| {
        let r = hr.and_then(|_| list(l)).map_err(|e| e.to_string());
        if let Some(f) = d2.borrow_mut().take() {
            f(r);
        }
        Ok(())
    }));
    // Empty uri: all cookies under this user data directory (profile)
    let started = cookie_manager(c).and_then(|m| unsafe { m.GetCookies(PCWSTR::null(), &handler) });
    if let Err(e) = started {
        if let Some(f) = done.borrow_mut().take() {
            f(Err(e.to_string()));
        }
    }
}

/// Read all cookies
pub fn all(c: &ICoreWebView2Controller, done: impl FnOnce(Result<Vec<Cookie>, String>) + 'static) {
    get_all(c, move |r| done(r.map(|v| v.into_iter().map(|(_, c)| c).collect())));
}

/// Delete the cookies `pick` selects and hand back how many (DeleteCookie is synchronous, taking effect at once)
pub fn delete(c: &ICoreWebView2Controller, pick: impl Fn(&Cookie) -> bool + 'static, done: impl FnOnce(Result<usize, String>) + 'static) {
    let m = match cookie_manager(c) {
        Ok(m) => m,
        Err(e) => return done(Err(e.to_string())),
    };
    get_all(c, move |r| {
        done(r.and_then(|v| {
            let mut n = 0;
            for (raw, ck) in v.iter().filter(|(_, ck)| pick(ck)) {
                unsafe { m.DeleteCookie(raw) }.map_err(|e| format!("{}: {e}", ck.name))?;
                n += 1;
            }
            Ok(n)
        }))
    });
}

/// For test hooks: put a cookie into sign-in storage (the domain as-is, `.example.com` covering subdomains)
#[cfg(debug_assertions)]
pub fn add(c: &ICoreWebView2Controller, ck: &Cookie) -> Result<(), String> {
    (|| unsafe {
        let m = cookie_manager(c)?;
        let raw = m.CreateCookie(&HSTRING::from(&ck.name), &HSTRING::from(&ck.value), &HSTRING::from(&ck.domain), &HSTRING::from(&ck.path))?;
        raw.SetIsSecure(ck.secure)?;
        if let Some(t) = ck.expires {
            raw.SetExpires(t as f64)?;
        }
        m.AddOrUpdateCookie(&raw)
    })()
    .map_err(|e| e.to_string())
}

/// The protocols Tauri attaches to every webview (http when tauri.conf.json has not enabled useHttpsScheme, https when it has; remove both)
const PROTOCOLS: [&str; 3] = ["asset", "ipc", "tauri"];

/// The website webview: remove Tauri's protocol filters (see the top of the file). Only success once asset's is removed (only then may the site be opened)
pub fn drop_protocol_filters(c: &ICoreWebView2Controller) -> bool {
    let Ok(wv) = webview(c) else { return false };
    let wv22 = wv.cast::<ICoreWebView2_22>().ok();
    let mut asset_gone = false;
    for name in PROTOCOLS {
        for scheme in ["http", "https"] {
            // Spelled the way wry adds it: `http://asset.*` (`custom_protocol_workaround::work_around_uri_prefix` + `*`)
            let filter = HSTRING::from(format!("{scheme}://{name}.*"));
            // When WebView2 is new enough, wry adds it with the request-source-kinds API (which also catches requests in iframes and Shared Workers), so removal must use the matching API
            let a = wv22.as_ref().is_some_and(|w| unsafe { w.RemoveWebResourceRequestedFilterWithRequestSourceKinds(&filter, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, COREWEBVIEW2_WEB_RESOURCE_REQUEST_SOURCE_KINDS_ALL) }.is_ok());
            let b = unsafe { wv.RemoveWebResourceRequestedFilter(&filter, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL) }.is_ok();
            if name == "asset" && (a || b) {
                asset_gone = true;
            }
        }
    }
    asset_gone
}

/// The User-Agent this webview actually uses (WebView2's own, spelled like the Edge browser)
/// Mute the whole webview (used by the invisible reader window, see page_reader.rs). Only since WebView2 1.0.1072; returns false otherwise
pub fn mute(c: &ICoreWebView2Controller) -> bool {
    unsafe { webview(c).and_then(|w| w.cast::<ICoreWebView2_8>()).and_then(|w| w.SetIsMuted(true)).is_ok() }
}

pub fn user_agent(c: &ICoreWebView2Controller) -> Option<String> {
    let s = unsafe { webview(c).ok()?.Settings().ok()?.cast::<ICoreWebView2Settings2>().ok()? };
    text(|p| unsafe { s.UserAgent(p) }).ok().filter(|s| !s.is_empty())
}
