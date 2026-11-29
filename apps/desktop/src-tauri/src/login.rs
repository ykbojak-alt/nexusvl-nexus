//! The sign-in window and sign-in storage (how it works and why: docs/DESIGN.md section 5.1).
//!
//! - The sign-in window: a separate system window, only one open at a time (asking to sign in to another site swaps its content). It has two webviews:
//!   `login-bar` is NexusVL's own UI (index.html#/login-bar, filling the window: a toolbar on top, a one-line note below),
//!   `login-site` is the website's own page, overlaid in the middle (a separate data store shared by all sites; User-Agent in `login::login_user_agent`).
//!   The window's appearance and disappearance are left to the system; no animation in the page (docs/MOTION.md g). All three platforms use the system title bar.
//! - Sign-in storage:
//!   - macOS: `WKWebsiteDataStore(forIdentifier:)`. Reading and deleting cookies goes straight through objc2 to WebKit: Tauri's cookie API strips the
//!     leading dot from `.youtube.com`, so deleting by that name misses the real cookie. It reads fine even with the window closed.
//!   - Windows, Linux: the website webview uses a separate data directory `<data dir>/login-store` (WebView2's user data directory, WebKitGTK's data directory);
//!     reading and deleting cookies calls WebView2 / WebKitGTK's CookieManager directly (`login_win.rs`, `login_linux.rs`). On these two platforms storage hangs off the webview, so when
//!     the window is closed (downloads, listing sites in the settings) a hidden webview (`login-store`, same data directory) is built to read it, and it is closed after 2 idle minutes.
//! - Security: the website webview's origin is a remote URL, and Tauri 2.11 runs permission checks on remote origins, which have no capability, so none of NexusVL's commands can be called;
//!   outside main.rs's invoke_handler there is also a whitelist (`allowed`). The website webview initially opens an `.invalid` URL:
//!   the asset protocol's CORS headers use the webview's initial origin, so they never match the real site and the site's scripts cannot read local files.
//!   The website webview may only open http / https (about: / data: / blob: inside iframes are also allowed); tauri: / asset: / file: etc. are never allowed.
//!   The website webview must also block images, video and scripts in the page from loading via asset: / ipc: / tauri: / file:
//!   (verified: `<img src="asset://localhost/<an image under home>">` displays, letting a site probe which videos you have downloaded):
//!   macOS uses WebKit content-blocking rules (`blocker`), Linux uses the same kind of WebKitGTK rule, and Windows removes the `http://asset.localhost`-type filters wry attaches to this webview.
//!   If the blocking cannot be applied, the site is not opened.
//! - Detecting a successful sign-in: it reads this site's cookies once a second; when a login cookie appears (or a new value appears) it closes the window and retries the waiting tasks.
//!   A CAPTCHA has no fixed cookie, so it waits for the user to click "Done". "Cancel" = close the window and leave the tasks in the failed state.

use crate::App;
use nexusvl_core::login::{self, Cookie, How};
use nexusvl_core::tr;
use serde::Serialize;
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::webview::{NewWindowResponse, PageLoadEvent, WebviewBuilder};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, State, WebviewUrl};

#[cfg(windows)]
#[path = "login_win.rs"]
mod win;
#[cfg(target_os = "linux")]
#[path = "login_linux.rs"]
mod gtk;

pub const WINDOW: &str = "login";
pub const BAR: &str = "login-bar";
pub const SITE: &str = "login-site";
/// Windows, Linux: the hidden webview used to read/write sign-in storage when the sign-in window is closed (it is its own window with the same label). It may call no commands (`allowed`)
pub const STORE: &str = "login-store";
/// How long the hidden one may sit idle before it is closed (seconds)
#[cfg(any(windows, target_os = "linux"))]
const STORE_IDLE: i64 = 120;
/// The NexusVL layer: how tall the toolbar on top and the note line below are (logical pixels), with the site in between. Matches .cp-loginbar / .cp-loginfoot in theme.css
const TOP: f64 = 58.0;
const BOTTOM: f64 = 52.0;
/// The URL the website webview initially opens (see the top of the file)
pub(crate) const START: &str = "https://nexusvl-login.invalid/";

type R<T> = Result<T, String>;
fn e<E: std::fmt::Display>(x: E) -> String {
    x.to_string()
}
fn now_secs() -> i64 {
    nexusvl_core::util::now_ms() / 1000
}

/// Which commands each webview in the sign-in window may call (main.rs's invoke_handler checks this first). The website webview may call none
pub fn allowed(webview: &str, cmd: &str) -> bool {
    match webview {
        "main" => true,
        BAR => matches!(cmd, "login_bar_state" | "login_done" | "login_cancel" | "js_log"),
        // The website webview, and any future webview not registered here: never allowed (deny by default, so a new window does not accidentally get every command)
        _ => false,
    }
}

// ------------------------------------------------------------------ State

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Login,
    Verify,
}

#[derive(Debug, Clone)]
struct Session {
    /// Which open this is (the poller uses it to tell whether it has gone stale)
    gen: u64,
    /// Site key: youtube / host:example.com
    key: String,
    kind: Kind,
    /// Tasks waiting for this site to be signed in / verified
    jobs: Vec<u64>,
    /// The host the website webview currently has open, shown on the toolbar (so the user can see which site they are entering a password into)
    host: String,
    secure: bool,
    /// Login cookies already present when opened (name=value): only a new one counts as a successful sign-in (a site already signed in before opening waits for the user to click "Done")
    before: Vec<String>,
}

/// The sign-in window's state (`app.manage`)
#[derive(Default)]
pub struct Login {
    cur: Mutex<Option<Session>>,
    next: AtomicU64,
    /// NexusVL closed the window itself (done, cancel) but its Destroyed event has not arrived yet.
    /// A Destroyed arriving then is not "the user clicked close", so the next open is not mistaken for a cancel (the Destroyed callback consumes it)
    closing: AtomicBool,
    /// Same as above, for the next `login_open`: wait until the old window has really gone from Tauri before opening a new one (`login_open` consumes it).
    /// Kept separate from `closing` because Tauri removing the window and calling the Destroyed callback happen in different places, in no fixed order
    closing_wait: AtomicBool,
    /// Windows, Linux: do one sign-in-storage read/write at a time (building and closing the hidden webview is under this lock too, so we never build two or use one that is closing)
    #[cfg(any(windows, target_os = "linux"))]
    ops: tokio::sync::Mutex<()>,
    /// Windows, Linux: when sign-in storage was last read/written (seconds), so the hidden one is closed after it has been idle too long
    #[cfg(any(windows, target_os = "linux"))]
    last_use: std::sync::atomic::AtomicI64,
    /// Closing the window and waiting for the website webview to finish loading a blank page (see `destroy_window`). The website webview's on_page_load consumes it once the blank page has loaded
    unloaded: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
}

/// How long closing the window waits at most for the website webview to load a blank page before destroying directly
const UNLOAD_WAIT: Duration = Duration::from_secs(2);

/// Close the sign-in window ourselves (first noting that we did): hide it, unload the pages, and only really destroy it once the website webview has switched to a blank page.
///
/// Why not destroy directly: on macOS wry deliberately retains the webview one extra time when destroying (wry 0.55's `InnerWebView::drop`, same in 0.57),
/// so the WKWebView is never released and the page keeps running out of sight: after clicking "Done" in a Douyin verify window the video kept playing and the only way out was to quit NexusVL
/// (2026-11-28 tester screen recording). Switching to a blank page first leaves only a blank webview behind.
/// Firing the blank-page navigation and the destroy back to back does not work: the blank page has not loaded yet when the window is gone, so the old page keeps running
/// (verified 2026-11-28, a local test page playing audio unmuted and reporting once a second: before the fix it still reported twenty-odd times in the 10 s after closing; back-to-back was the same; waiting for the load to finish then destroying stopped it.
/// A muted test page hides this: WebKit pauses muted media that is off screen on its own)
fn destroy_window(app: &AppHandle) {
    let Some(w) = app.get_window(WINDOW) else { return };
    let st = app.state::<Login>();
    st.closing.store(true, Ordering::SeqCst);
    st.closing_wait.store(true, Ordering::SeqCst);
    let _ = w.hide();
    let site = app.get_webview(SITE).is_some();
    let (tx, rx) = tokio::sync::oneshot::channel();
    *st.unloaded.lock().unwrap() = Some(tx);
    unload_pages(app);
    // It destroys this very window (holding it directly, not looking it up by name), so a newly opened sign-in window is not mistakenly closed during the wait
    tauri::async_runtime::spawn(async move {
        let t = std::time::Instant::now();
        let ok = site && matches!(tokio::time::timeout(UNLOAD_WAIT, rx).await, Ok(Ok(())));
        tracing::info!("Sign-in window: pages {} unloaded, destroying after {} ms", if ok { "already" } else { "timed out waiting to be" }, t.elapsed().as_millis());
        let _ = w.destroy();
    });
}

/// On quitting NexusVL: destroy at once without waiting for the pages to unload (otherwise the app cannot exit; the process ends right away and the pages do not run for long)
fn destroy_window_now(app: &AppHandle) {
    if let Some(w) = app.get_window(WINDOW) {
        let st = app.state::<Login>();
        st.closing.store(true, Ordering::SeqCst);
        st.closing_wait.store(true, Ordering::SeqCst);
        let _ = w.destroy();
    }
}

/// Unload the pages in both webviews: first stop audio and video (silence at once), then switch to a blank page.
/// Runs immediately when called on the main thread; queued in order when called from another thread
fn unload_pages(app: &AppHandle) {
    for label in [SITE, BAR] {
        if let Some(w) = app.get_webview(label) {
            let _ = w.eval("document.querySelectorAll('video,audio').forEach(m=>{try{m.muted=true;m.pause()}catch(e){}})");
            if let Ok(u) = "about:blank".parse() {
                let _ = w.navigate(u);
            }
        }
    }
}

fn bar_state(s: &Session) -> Value {
    json!({
        "kind": s.kind, "site": s.key, "name": login::key_name(&s.key), "host": s.host, "secure": s.secure,
        "waiting": s.jobs.len(),
        // The toolbar uses the same language as the main UI
        "lang": nexusvl_core::i18n::current().code(),
        // Sites with sign-in rules: the window closes itself once signed in
        "auto": s.kind == Kind::Login && login::site_by_id(&s.key).is_some(),
    })
}

/// Push the toolbar state over (it cannot be pushed before the toolbar page has loaded; the page fetches it itself via login_bar_state)
fn push_bar(app: &AppHandle, s: &Session) {
    if let Some(w) = app.get_webview(BAR) {
        let _ = w.eval(&format!("window.nexusvlLoginBar&&window.nexusvlLoginBar({})", bar_state(s)));
    }
}

/// Tell the main window: waiting / signed in / closed (the UI shows and cancels "waiting for you to sign in in the popup" from this).
/// `how`: whether the end counts as signed in or verified (only for done)
fn tell_main(app: &AppHandle, state: &str, s: &Session, retried: usize, how: Option<How>) {
    let _ = app.emit_to("main", "nexusvl://event", json!({"type": "login", "state": state, "site": s.key, "name": login::key_name(&s.key), "kind": s.kind, "jobs": s.jobs, "retried": retried, "how": how}));
}

/// The sign-in window title: "Sign in to YouTube", "Verify on X". The site name is the stored source text (the site name, or a host name), shown in the current language;
/// tr! adds the spaces around an embedded Latin name automatically (i18n.rs)
fn title_of(s: &Session) -> String {
    let name = nexusvl_core::i18n::dynamic(&login::key_name(&s.key));
    match s.kind {
        Kind::Login => tr!("Sign in to {site}", site = name),
        Kind::Verify => tr!("Verify on {site}", site = name),
    }
}

// ------------------------------------------------------------------ Sign-in storage

#[cfg(target_os = "macos")]
pub(crate) fn store_id() -> [u8; 16] {
    login::store_uuid(std::env::var_os("CAPTAE_HOME").map(std::path::PathBuf::from).as_deref())
}

/// Below macOS 14 there is no storage separated by UUID, so the sign-in window and the NexusVL UI share the default store (wry falls back the same way).
/// Windows and Linux are separated by data directory and have always been separate
pub fn separate_store() -> bool {
    #[cfg(target_os = "macos")]
    return wk::separate();
    #[cfg(not(target_os = "macos"))]
    true
}

/// Windows, Linux: the sign-in storage directory `<data dir>/login-store` (a test build with CAPTAE_HOME set moves with it, never touching the release build's).
/// Readable only by us (on Linux WebKitGTK stores cookies in plain text in the `cookies` file inside it)
#[cfg(any(windows, target_os = "linux"))]
pub(crate) fn store_dir(app: &AppHandle) -> anyhow::Result<std::path::PathBuf> {
    let a = app.try_state::<App>().ok_or_else(|| anyhow::anyhow!(tr!("NexusVL is still starting. Try again in a moment")))?;
    let d = a.core.paths.data.join("login-store");
    std::fs::create_dir_all(&d)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700));
    }
    Ok(d)
}

/// Linux: where the compiled blocking rules go (under the sign-in storage directory, with a different name from WebKitGTK's own subdirectories)
#[cfg(target_os = "linux")]
fn filter_dir(app: &AppHandle) -> anyhow::Result<std::path::PathBuf> {
    Ok(store_dir(app)?.join("nexusvl-filters"))
}

/// Windows, Linux: get a webview that can read/write sign-in storage. If the sign-in window is open (for this sign-in) use the website webview; otherwise use (or build) the hidden `login-store`.
/// Right after the sign-in ends the website webview is still there and about to close: do not use it. The task retried right after clicking "Done" reads storage at once, and a callback handed to the closing webview never runs,
/// so the read comes back as "sign-in data didn't respond" and the task retries without the sign-in state (verified 2026-11-25 with L3 and L4 on Devin's Windows).
/// `avoid_site`: the website webview did not respond last time, so use the hidden one for certain this time. The caller must hold the `Login::ops` lock
#[cfg(any(windows, target_os = "linux"))]
async fn store_webview(app: &AppHandle, avoid_site: bool) -> anyhow::Result<tauri::Webview> {
    let live = app.state::<Login>().cur.lock().unwrap().is_some();
    if live && !avoid_site {
        if let Some(w) = app.get_webview(SITE) {
            return Ok(w);
        }
    }
    if let Some(w) = app.get_webview(STORE) {
        return Ok(w);
    }
    let dir = store_dir(app)?;
    // Same data directory and same settings as the website webview (on Windows the WebView2 environment settings for one user data directory must match: both sides use Tauri's defaults).
    // It opens no page (Tauri does not load about:blank) and may go nowhere; not shown, not in the taskbar
    let w = tauri::WebviewWindowBuilder::new(app, STORE, WebviewUrl::External("about:blank".parse()?))
        .title("NexusVL")
        .visible(false)
        .focused(false)
        .skip_taskbar(true)
        .inner_size(320.0, 240.0)
        .data_directory(dir)
        .on_navigation(|u| u.scheme() == "about")
        .build()?;
    tracing::info!("Built the hidden webview used to read sign-in storage");
    // Windows: also read WebView2's actual User-Agent, so downloads use the same one
    #[cfg(windows)]
    let _ = w.with_webview(|pv| {
        if let Some(ua) = win::user_agent(&pv.controller()) {
            login::set_login_user_agent(ua);
        }
    });
    drop(w);
    spawn_store_closer(app.clone());
    app.get_webview(STORE).ok_or_else(|| anyhow::anyhow!(tr!("Couldn't open the window used to read sign-in data")))
}

/// Close the hidden one after it has been idle for `STORE_IDLE` seconds (one spawner per build)
#[cfg(any(windows, target_os = "linux"))]
fn spawn_store_closer(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(30)).await;
            let st = app.state::<Login>();
            let _g = st.ops.lock().await;
            let Some(w) = app.get_window(STORE) else { return };
            if now_secs() - st.last_use.load(Ordering::SeqCst) < STORE_IDLE {
                continue;
            }
            let _ = w.destroy();
            // Wait under the lock until it has really gone from Tauri, so the next read/write does not grab the one being closed (at most 2 s)
            for _ in 0..40 {
                if app.get_window(STORE).is_none() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            tracing::info!("Closed the hidden webview used to read sign-in storage");
            return;
        }
    });
}

/// Windows, Linux: do one thing on a webview that can read/write sign-in storage (main thread), waiting for it to deliver the result from the callback (at most 10 s)
#[cfg(any(windows, target_os = "linux"))]
async fn on_store<T: Send + 'static>(app: &AppHandle, timeout: String, f: impl FnOnce(tauri::webview::PlatformWebview, Box<dyn FnOnce(Result<T, String>) + Send>) + Send + 'static) -> anyhow::Result<T> {
    let st = app.state::<Login>();
    let _g = st.ops.lock().await;
    st.last_use.store(now_secs(), Ordering::SeqCst);
    // The callback may be tried again (the first webview happened to be closing and the callback was dropped), so put it in an Arc first
    let f = std::sync::Arc::new(Mutex::new(Some(f)));
    for avoid_site in [false, true] {
        let wv = store_webview(app, avoid_site).await?;
        let was_site = wv.label() == SITE;
        let (tx, rx) = tokio::sync::oneshot::channel();
        let f2 = f.clone();
        // Only take f once the callback actually ran; if the webview is closing and the callback is dropped, f stays in the Arc for the next round
        wv.with_webview(move |pv| {
            if let Some(f) = f2.lock().unwrap().take() {
                f(
                    pv,
                    Box::new(move |r| {
                        let _ = tx.send(r);
                    }),
                )
            }
        })?;
        match tokio::time::timeout(Duration::from_secs(10), rx).await {
            Err(_) => anyhow::bail!(timeout),
            Ok(Ok(r)) => return r.map_err(|e| anyhow::anyhow!(e)),
            // Callback did not run (the webview is closing) and f was not taken: retry with the hidden one
            Ok(Err(_)) if was_site && f.lock().unwrap().is_some() => {
                tracing::info!("The website webview did not respond (it is closing); reading sign-in storage from the hidden one instead");
                continue;
            }
            Ok(Err(_)) => break,
        }
    }
    anyhow::bail!(tr!("Sign-in data didn't respond"))
}

#[cfg(target_os = "macos")]
mod wk {
    //! Callable only on the main thread (WebKit rule); the result is delivered through a completion callback.
    use block2::RcBlock;
    use nexusvl_core::login::Cookie;
    use objc2::rc::Retained;
    use objc2::MainThreadMarker;
    use objc2_foundation::{NSArray, NSHTTPCookie, NSOperatingSystemVersion, NSProcessInfo, NSUUID};
    use objc2_web_kit::{WKHTTPCookieStore, WKWebsiteDataStore};
    use std::cell::{Cell, RefCell};
    use std::ptr::NonNull;
    use std::rc::Rc;

    thread_local! {
        /// Once obtained, keep it (re-acquiring and dropping it each time risks the store being released before the callback arrives)
        static STORE: RefCell<Option<Retained<WKWebsiteDataStore>>> = const { RefCell::new(None) };
    }

    pub fn separate() -> bool {
        NSProcessInfo::processInfo().isOperatingSystemAtLeastVersion(NSOperatingSystemVersion { majorVersion: 14, minorVersion: 0, patchVersion: 0 })
    }

    fn cookie_store(id: [u8; 16]) -> Option<Retained<WKHTTPCookieStore>> {
        let mtm = MainThreadMarker::new()?;
        STORE.with(|s| {
            let mut s = s.borrow_mut();
            let store = s.get_or_insert_with(|| unsafe {
                if separate() {
                    WKWebsiteDataStore::dataStoreForIdentifier(&NSUUID::from_bytes(id), mtm)
                } else {
                    WKWebsiteDataStore::defaultDataStore(mtm)
                }
            });
            Some(unsafe { store.httpCookieStore() })
        })
    }

    fn convert(c: &NSHTTPCookie) -> Cookie {
        Cookie {
            name: c.name().to_string(),
            value: c.value().to_string(),
            // NSHTTPCookie's domain keeps the dot as-is: `.youtube.com` also covers subdomains, `x.com` is this one host only
            domain: c.domain().to_string(),
            path: c.path().to_string(),
            secure: c.isSecure(),
            http_only: c.isHTTPOnly(),
            host_only: false,
            expires: c.expiresDate().map(|d| d.timeIntervalSince1970() as i64),
        }
    }

    /// Read all cookies
    pub fn all(id: [u8; 16], done: impl FnOnce(Vec<Cookie>) + 'static) {
        let Some(cs) = cookie_store(id) else { return done(vec![]) };
        let done = RefCell::new(Some(done));
        let block = RcBlock::new(move |arr: NonNull<NSArray<NSHTTPCookie>>| {
            let arr = unsafe { arr.as_ref() };
            let v: Vec<Cookie> = arr.to_vec().iter().map(|c| convert(c)).collect();
            if let Some(f) = done.borrow_mut().take() {
                f(v);
            }
        });
        unsafe { cs.getAllCookies(&block) };
    }

    /// Delete the cookies `pick` selects (delete using the original objects WebKit hands back, so the domain matches with or without the dot) and hand back how many were deleted
    pub fn delete(id: [u8; 16], pick: impl Fn(&Cookie) -> bool + 'static, done: impl FnOnce(usize) + 'static) {
        let Some(cs) = cookie_store(id) else { return done(0) };
        let done: Rc<RefCell<Option<Box<dyn FnOnce(usize)>>>> = Rc::new(RefCell::new(Some(Box::new(done))));
        let cs2 = cs.clone();
        let block = RcBlock::new(move |arr: NonNull<NSArray<NSHTTPCookie>>| {
            let arr = unsafe { arr.as_ref() };
            let victims: Vec<Retained<NSHTTPCookie>> = arr.to_vec().into_iter().filter(|c| pick(&convert(c))).collect();
            let n = victims.len();
            if n == 0 {
                if let Some(f) = done.borrow_mut().take() {
                    f(0);
                }
                return;
            }
            let left = Rc::new(Cell::new(n));
            for c in victims {
                let (left, done) = (left.clone(), done.clone());
                let cb = RcBlock::new(move || {
                    left.set(left.get() - 1);
                    if left.get() == 0 {
                        if let Some(f) = done.borrow_mut().take() {
                            f(n);
                        }
                    }
                });
                unsafe { cs2.deleteCookie_completionHandler(&c, Some(&cb)) };
            }
        });
        unsafe { cs.getAllCookies(&block) };
    }
}

/// All cookies in sign-in storage (callable from any thread; values stay in memory only)
pub async fn all_cookies(app: &AppHandle) -> anyhow::Result<Vec<Cookie>> {
    #[cfg(target_os = "macos")]
    {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let id = store_id();
        app.run_on_main_thread(move || {
            wk::all(id, move |v| {
                let _ = tx.send(v);
            })
        })?;
        Ok(tokio::time::timeout(Duration::from_secs(10), rx).await.map_err(|_| anyhow::anyhow!(tr!("Timed out reading sign-in data")))??)
    }
    #[cfg(windows)]
    return on_store(app, tr!("Timed out reading sign-in data"), |pv, done| win::all(&pv.controller(), done)).await;
    #[cfg(target_os = "linux")]
    return on_store(app, tr!("Timed out reading sign-in data"), |pv, done| gtk::all(&pv.inner(), done)).await;
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    {
        let _ = app;
        Ok(vec![])
    }
}

/// Delete the cookies related to these domains and return how many were deleted
async fn delete_cookies(app: &AppHandle, domains: Vec<String>) -> anyhow::Result<usize> {
    #[cfg(target_os = "macos")]
    {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let id = store_id();
        app.run_on_main_thread(move || {
            wk::delete(
                id,
                move |c| domains.iter().any(|d| c.related_to(d)),
                move |n| {
                    let _ = tx.send(n);
                },
            )
        })?;
        Ok(tokio::time::timeout(Duration::from_secs(10), rx).await.map_err(|_| anyhow::anyhow!(tr!("Timed out clearing sign-in data")))??)
    }
    // Delete using the original objects the store hands back (the domain matches with or without the dot, so `.youtube.com` gets deleted too)
    #[cfg(windows)]
    return on_store(app, tr!("Timed out clearing sign-in data"), move |pv, done| win::delete(&pv.controller(), move |c| domains.iter().any(|d| c.related_to(d)), done)).await;
    #[cfg(target_os = "linux")]
    return on_store(app, tr!("Timed out clearing sign-in data"), move |pv, done| gtk::delete(&pv.inner(), move |c| domains.iter().any(|d| c.related_to(d)), done)).await;
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    {
        let _ = (app, domains);
        anyhow::bail!(tr!("Signing in within NexusVL isn't supported on this system yet"))
    }
}

/// The sign-in store used by the core library (downloads fetch cookies by the site's domains)
pub struct DesktopStore(pub AppHandle);

impl login::Store for DesktopStore {
    fn cookies(&self, domains: Vec<String>) -> Pin<Box<dyn Future<Output = anyhow::Result<Vec<Cookie>>> + Send + 'static>> {
        let app = self.0.clone();
        Box::pin(async move {
            let all = all_cookies(&app).await?;
            Ok(all.into_iter().filter(|c| domains.iter().any(|d| c.related_to(d))).collect())
        })
    }
}

/// This site's login cookies (name=value, sorted): comparing before and after opening, a new one means a successful sign-in
fn login_marks(key: &str, cookies: &[Cookie]) -> Vec<String> {
    let Some(site) = login::site_by_id(key) else { return vec![] };
    let now = now_secs();
    let mut v: Vec<String> = cookies
        .iter()
        .filter(|c| site.login_cookies.contains(&c.name.as_str()) && !c.value.is_empty() && !c.expired(now) && site.domains.iter().any(|d| login::host_under(c.bare_domain(), d)))
        .map(|c| format!("{}={}", c.name, c.value))
        .collect();
    v.sort();
    v.dedup();
    v
}

// ------------------------------------------------------------------ Blocking rules for the website webview

/// The website webview must not load NexusVL's own protocols. Tauri attaches the asset: protocol to every webview (the main window needs it for thumbnails and video),
/// and a page's `<img>` `<video>` are not subject to CORS, so they can show images and videos under the home directory (the content cannot be read, but presence and size can be learned,
/// verified 2026-11-24). macOS blocks them with WebKit content-blocking rules (WKContentRuleList), Linux uses the same kind of WebKitGTK rule
/// (UserContentFilterStore, see login_linux.rs); they are applied only to the website webview. Windows does it differently, see login_win.rs.
///
/// asset: ipc: tauri: file:, plus the Windows / Android form http(s)://asset.localhost.
/// WebKit's url-filter does not support `|`, so each protocol gets its own rule
#[cfg(any(target_os = "macos", target_os = "linux", test))]
const RULES: &str = r#"[
    {"trigger": {"url-filter": "^asset:"}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^ipc:"}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^tauri:"}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^file:"}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^https?://asset\\.localhost"}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^https?://ipc\\.localhost"}, "action": {"type": "block"}},
    {"trigger": {"url-filter": "^https?://tauri\\.localhost"}, "action": {"type": "block"}}
]"#;

#[cfg(target_os = "macos")]
mod blocker {
    use super::RULES;
    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use objc2_foundation::NSString;
    use std::cell::{Cell, RefCell};

    const ID: &str = "nexusvl-login-site-v2";

    thread_local! {
        static LIST: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
        static ASKED: Cell<bool> = const { Cell::new(false) };
    }

    /// Compile the rules (main thread, once only; before it is compiled `attach` returns false)
    pub fn prepare() {
        if ASKED.with(|a| a.replace(true)) {
            return;
        }
        unsafe {
            let store: *mut AnyObject = msg_send![class!(WKContentRuleListStore), defaultStore];
            if store.is_null() {
                tracing::warn!("Could not get WebKit's content-blocking rule store");
                return;
            }
            let id = NSString::from_str(ID);
            let rules = NSString::from_str(RULES);
            let done = RcBlock::new(|list: *mut AnyObject, err: *mut AnyObject| match Retained::retain(list) {
                Some(l) => LIST.with(|x| *x.borrow_mut() = Some(l)),
                None => {
                    let why = if err.is_null() {
                        String::new()
                    } else {
                        let d: *mut NSString = msg_send![&*err, localizedDescription];
                        if d.is_null() { String::new() } else { (*d).to_string() }
                    };
                    tracing::warn!("Failed to compile the website webview's blocking rules: {why}");
                    // Try compiling again next time
                    ASKED.with(|a| a.set(false));
                }
            });
            let _: () = msg_send![&*store, compileContentRuleListForIdentifier: &*id, encodedContentRuleList: &*rules, completionHandler: &*done];
        }
    }

    /// Add them to this webview (main thread). Returns false while the rules are not compiled yet
    pub fn attach(wk: *mut AnyObject) -> bool {
        if wk.is_null() {
            return false;
        }
        LIST.with(|l| {
            let Some(list) = l.borrow().clone() else { return false };
            unsafe {
                let cfg: *mut AnyObject = msg_send![&*wk, configuration];
                let ucc: *mut AnyObject = msg_send![&*cfg, userContentController];
                let _: () = msg_send![&*ucc, addContentRuleList: &*list];
            }
            true
        })
    }
}

/// Compile the blocking rules ahead of time at startup (so the first sign-in window does not have to wait)
pub fn prepare(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    let _ = app.run_on_main_thread(blocker::prepare);
    // Linux: put it on the main thread after setup (only then is the data directory available); if it fails, attach_blocker compiles it again when the sign-in window opens
    #[cfg(target_os = "linux")]
    {
        let a = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Ok(d) = filter_dir(&a) {
                gtk::prepare(&d, RULES);
            }
        });
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let _ = app;
}

/// Block NexusVL's own protocols for the website webview (macOS and Linux add blocking rules, Windows removes the protocol filters).
/// If the rules are not compiled yet, wait a while; if blocking never applies, return false (the site is not opened then).
/// On Windows also read WebView2's actual User-Agent (downloads use the same one)
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn attach_blocker(wv: &tauri::Webview) -> bool {
    #[cfg(target_os = "linux")]
    let dir = filter_dir(wv.app_handle()).ok();
    for _ in 0..30 {
        let (tx, rx) = std::sync::mpsc::channel();
        #[cfg(target_os = "macos")]
        let _ = wv.with_webview(move |pv| {
            blocker::prepare();
            let _ = tx.send(blocker::attach(pv.inner() as *mut objc2::runtime::AnyObject));
        });
        #[cfg(windows)]
        let _ = wv.with_webview(move |pv| {
            let c = pv.controller();
            if let Some(ua) = win::user_agent(&c) {
                login::set_login_user_agent(ua);
            }
            let _ = tx.send(win::drop_protocol_filters(&c));
        });
        #[cfg(target_os = "linux")]
        {
            let dir = dir.clone();
            let _ = wv.with_webview(move |pv| {
                if let Some(d) = &dir {
                    gtk::prepare(d, RULES);
                }
                let _ = tx.send(gtk::attach(&pv.inner()));
            });
        }
        if rx.recv_timeout(Duration::from_secs(2)).unwrap_or(false) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    false
}

/// Make this webview silent (used by the invisible reader window, see page_reader.rs; an extra safety layer on top of muting in page scripts). Call on the main thread.
/// - macOS 12+: WKWebView's `setAllMediaPlaybackSuspended:`, which suspends media playback entirely and the page cannot resume it (a public API; check whether it responds first)
/// - Windows: WebView2's `IsMuted`; Linux: WebKitGTK's `is-muted`
pub(crate) fn mute_media(pv: tauri::webview::PlatformWebview) -> bool {
    #[cfg(target_os = "macos")]
    unsafe {
        use objc2::runtime::AnyObject;
        let wk = pv.inner() as *mut AnyObject;
        if wk.is_null() {
            return false;
        }
        let wk = &*wk;
        let ok: bool = objc2::msg_send![wk, respondsToSelector: objc2::sel!(setAllMediaPlaybackSuspended:completionHandler:)];
        if ok {
            let none: Option<&block2::Block<dyn Fn()>> = None;
            let _: () = objc2::msg_send![wk, setAllMediaPlaybackSuspended: true, completionHandler: none];
        }
        ok
    }
    #[cfg(windows)]
    return win::mute(&pv.controller());
    #[cfg(target_os = "linux")]
    return gtk::mute(&pv.inner());
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    {
        let _ = pv;
        false
    }
}

// ------------------------------------------------------------------ Window

/// Which URL to open: sign-in -> a known site uses its built-in login page, other sites open the link itself; verify -> the task's own link
fn target_url(key: &str, kind: Kind, page: Option<&str>) -> R<String> {
    let page = page.filter(|p| (p.starts_with("http://") || p.starts_with("https://")) && login::url_in_key(p, key));
    let site = login::site_by_id(key);
    let url = match (kind, site, page) {
        (Kind::Verify, _, Some(p)) => p.to_string(),
        (Kind::Login, Some(s), _) | (Kind::Verify, Some(s), None) => s.login_url.to_string(),
        (_, None, Some(p)) => p.to_string(),
        (_, None, None) => match key.strip_prefix("host:") {
            Some(h) if !h.is_empty() && !h.contains(['/', ' ', '@']) => format!("https://{h}/"),
            _ => return Err(tr!("Couldn't tell which page to open")),
        },
    };
    tauri::Url::parse(&url).map_err(e)?;
    Ok(url)
}

/// Where the website webview may go: http / https only; the about: / data: / blob: common in iframes are also allowed. tauri: / asset: / file: / ipc: etc. are never allowed
pub(crate) fn may_navigate(u: &tauri::Url) -> bool {
    #[cfg(debug_assertions)]
    if u.host_str() == Some("nexusvl-result.invalid") {
        // Dev/debug: the test script puts its result in this URL's query (see debug_hooks); we only log it and do not actually go there
        tracing::info!(target: "login-test", "{}", u.query().unwrap_or(""));
        return false;
    }
    matches!(u.scheme(), "http" | "https" | "about" | "data" | "blob")
}

/// The website webview starts loading a new page: swap the host name shown on the toolbar
fn on_site_load(app: &AppHandle, u: &tauri::Url) {
    if !matches!(u.scheme(), "http" | "https") || u.host_str() == Some("nexusvl-login.invalid") {
        return;
    }
    let st = app.state::<Login>();
    let snap = {
        let mut cur = st.cur.lock().unwrap();
        let Some(s) = cur.as_mut() else { return };
        s.host = u.host_str().unwrap_or("").trim_start_matches("www.").to_string();
        s.secure = u.scheme() == "https";
        s.clone()
    };
    push_bar(app, &snap);
}

/// Lay out the two webviews to the window size: the NexusVL layer fills below the title bar, the site overlaid in the middle. Call on the main thread only (it reads NSWindow)
pub fn relayout(app: &AppHandle) {
    let Some(win) = app.get_window(WINDOW) else { return };
    let (Ok(size), Ok(scale)) = (win.inner_size(), win.scale_factor()) else { return };
    let s = size.to_logical::<f64>(scale);
    // On macOS a child webview's coordinates start from the top edge of the window (including the title bar's 28–32 pt), so layout must start below the title bar,
    // otherwise the website webview covers the toolbar (verified 2026-11-24; the two-webview layout is in docs/DESIGN.md section 5.1)
    let tb = titlebar_height(&win).clamp(0.0, s.height);
    let body = s.height - tb;
    if let Some(b) = app.get_webview(BAR) {
        let _ = b.set_bounds(tauri::Rect { position: LogicalPosition::new(0.0, tb).into(), size: LogicalSize::new(s.width, body).into() });
    }
    if let Some(w) = app.get_webview(SITE) {
        let h = (body - TOP - BOTTOM).max(0.0);
        let _ = w.set_bounds(tauri::Rect { position: LogicalPosition::new(0.0, tb + TOP).into(), size: LogicalSize::new(s.width, h).into() });
    }
}

/// How much of the top of the content area the title bar covers (logical pixels): the content view height minus the part the title bar does not cover (`contentLayoutRect`).
/// Zero when the content view already sits below the title bar
#[cfg(target_os = "macos")]
fn titlebar_height(win: &tauri::Window) -> f64 {
    use objc2::runtime::AnyObject;
    use objc2_foundation::NSRect;
    let Ok(ptr) = win.ns_window() else { return 0.0 };
    if ptr.is_null() {
        return 0.0;
    }
    unsafe {
        let w = &*(ptr as *mut AnyObject);
        let cv: *mut AnyObject = objc2::msg_send![w, contentView];
        if cv.is_null() {
            return 0.0;
        }
        let content: NSRect = objc2::msg_send![&*cv, frame];
        let layout: NSRect = objc2::msg_send![w, contentLayoutRect];
        (content.size.height - layout.size.height).max(0.0)
    }
}

#[cfg(not(target_os = "macos"))]
fn titlebar_height(_: &tauri::Window) -> f64 {
    0.0
}

/// The sign-in window's own events (forwarded by main.rs's on_window_event)
pub fn on_window_event(w: &tauri::Window, ev: &tauri::WindowEvent) {
    let app = w.app_handle().clone();
    match ev {
        tauri::WindowEvent::Resized(_) | tauri::WindowEvent::ScaleFactorChanged { .. } => {
            // Schedule it for the next event-loop turn, so the window is not modified inside a window event
            let a = app.clone();
            let _ = app.run_on_main_thread(move || relayout(&a));
        }
        // The user clicked the red close button: treat it as "cancel". Stop the system from destroying at once and close in destroy_window's order (hide, unload pages, then destroy)
        tauri::WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            if end(&app, End::Closed, None).is_none() {
                destroy_window(&app);
            }
        }
        // Destroyed for another reason (not closed by NexusVL itself): also treat it as "cancel"
        tauri::WindowEvent::Destroyed => {
            if !app.state::<Login>().closing.swap(false, Ordering::SeqCst) {
                end(&app, End::Closed, None);
            }
        }
        _ => {}
    }
}

/// Open (or swap the content)
fn show(app: &AppHandle, s: &Session, target: &str) -> R<()> {
    let target: tauri::Url = target.parse().map_err(e)?;
    if let Some(win) = app.get_window(WINDOW) {
        let _ = win.set_title(&title_of(s));
        if let Some(site) = app.get_webview(SITE) {
            site.navigate(target).map_err(e)?;
        }
        push_bar(app, s);
        if may_show() {
            let _ = win.unminimize();
            let _ = win.show();
            let _ = win.set_focus();
        }
        return Ok(());
    }
    #[allow(unused_mut)]
    let mut wb = tauri::window::WindowBuilder::new(app, WINDOW)
        .title(title_of(s))
        // Bilibili's login page needs over 1000 wide to fit (at 960 the right side is cut off, verified 2026-11-24)
        .inner_size(1080.0, 800.0)
        .min_inner_size(560.0, 520.0)
        .center()
        .visible(false)
        .background_color(tauri::window::Color(246, 246, 246, 255));
    // Dev/debug: with Stage Manager on, a dev build launched from a terminal cannot come to the front and its window shrinks into the sidebar, making screenshots impossible; set CAPTAE_TEST_ONTOP when testing to float the window on top
    #[cfg(debug_assertions)]
    if std::env::var_os("CAPTAE_TEST_ONTOP").is_some() {
        wb = wb.always_on_top(true);
    }
    let win = wb.build().map_err(e)?;
    let size = win.inner_size().map_err(e)?.to_logical::<f64>(win.scale_factor().map_err(e)?);
    win.add_child(
        WebviewBuilder::new(BAR, WebviewUrl::App("index.html#/login-bar".into())).background_color(tauri::window::Color(246, 246, 246, 255)),
        LogicalPosition::new(0.0, 0.0),
        LogicalSize::new(size.width, size.height),
    )
    .map_err(e)?;
    let a = app.clone();
    #[allow(unused_mut)]
    let mut site = WebviewBuilder::new(SITE, WebviewUrl::External(START.parse().unwrap()))
        .on_navigation(may_navigate)
        .on_page_load(|wv, p| match p.event() {
            PageLoadEvent::Started => on_site_load(wv.app_handle(), p.url()),
            // The blank page switched in when closing has finished loading: the window can be destroyed now (see destroy_window)
            PageLoadEvent::Finished if p.url().scheme() == "about" => {
                if let Some(tx) = wv.app_handle().state::<Login>().unloaded.lock().unwrap().take() {
                    let _ = tx.send(());
                }
            }
            _ => {}
        })
        // The page wants a new window (target=_blank, window.open): open it in this window
        .on_new_window(move |u, _| {
            if matches!(u.scheme(), "http" | "https") {
                let a2 = a.clone();
                let _ = a.run_on_main_thread(move || {
                    if let Some(w) = a2.get_webview(SITE) {
                        let _ = w.navigate(u);
                    }
                });
            }
            NewWindowResponse::Deny
        });
    // User-Agent: macOS and Linux pose as Safari; Windows leaves it as WebView2's own (spelled like Edge, see login::login_user_agent)
    #[cfg(not(windows))]
    {
        site = site.user_agent(&login::login_user_agent());
    }
    #[cfg(target_os = "macos")]
    {
        site = site.data_store_identifier(store_id());
    }
    // Windows, Linux: a separate data directory (the hidden login-store uses the same one; if it is still open, the two share the same storage)
    #[cfg(any(windows, target_os = "linux"))]
    {
        site = site.data_directory(store_dir(app).map_err(e)?);
    }
    let wv = win.add_child(site, LogicalPosition::new(0.0, TOP), LogicalSize::new(size.width, (size.height - TOP - BOTTOM).max(0.0))).map_err(e)?;
    #[cfg(all(debug_assertions, target_os = "macos"))]
    if std::env::var_os("CAPTAE_TEST_ONTOP").is_some() {
        keep_painting(&wv);
        if let Some(b) = app.get_webview(BAR) {
            keep_painting(&b);
        }
    }
    // Block NexusVL's own protocols for the website webview first, then go to the real URL
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    if !attach_blocker(&wv) {
        destroy_window(app);
        return Err(tr!("The sign-in window isn't ready (couldn't add the page blocking rules). Try again"));
    }
    // Lay out by the title bar's actual height before showing (it must read NSWindow on the main thread; runs on the main thread in order with the show below)
    let a = app.clone();
    let _ = app.run_on_main_thread(move || relayout(&a));
    wv.navigate(target).map_err(e)?;
    if may_show() {
        let _ = win.show();
        let _ = win.set_focus();
    }
    Ok(())
}

/// Dev/debug: when CAPTAE_TEST_NO_SHOW is set the sign-in window is built and opens the page as usual, just not shown and not taking focus
/// (for testing on someone else's computer that is in use, see docs/DESIGN.md section 11). Release builds always show it
fn may_show() -> bool {
    #[cfg(debug_assertions)]
    if std::env::var_os("CAPTAE_TEST_NO_SHOW").is_some() {
        tracing::info!("Test switch CAPTAE_TEST_NO_SHOW is on: the sign-in window is not shown");
        return false;
    }
    true
}

enum End {
    /// Signed in (a login cookie appeared) / the user clicked "Done"
    Done(How),
    /// Cancelled, window closed
    Closed,
}

/// End this session: record it, retry the waiting tasks, close the window, tell the main window. Does nothing when `gen` does not match (it has switched to another site)
fn end(app: &AppHandle, how: End, gen: Option<u64>) -> Option<usize> {
    let st = app.state::<Login>();
    let s = {
        let mut cur = st.cur.lock().unwrap();
        match (&*cur, gen) {
            (None, _) => return None,
            (Some(s), Some(g)) if s.gen != g => return None,
            _ => {}
        }
        cur.take()?
    };
    let core = app.state::<App>().core.clone();
    let retried = match how {
        End::Done(h) => {
            core.login_mark(&s.key, h, Some(nexusvl_core::util::now_ms()));
            // Tasks that failed needing a sign-in while the window was open: retry them too
            let mut ids = s.jobs.clone();
            for id in core.login_waiting(&s.key) {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
            core.login_retry(&ids)
        }
        End::Closed => 0,
    };
    tracing::info!("Sign-in window ended: {} {:?}, retried {retried} tasks", s.key, s.kind);
    // End the session before closing the window; the close is recorded as ours, so the Destroyed event does not count as another "cancel"
    destroy_window(app);
    match how {
        End::Done(h) => tell_main(app, "done", &s, retried, Some(h)),
        End::Closed => tell_main(app, "closed", &s, 0, None),
    }
    Some(retried)
}

/// Read this site's cookies once a second; a new login cookie means signed in
fn spawn_poller(app: AppHandle, gen: u64) {
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let (key, before) = {
                let st = app.state::<Login>();
                let cur = st.cur.lock().unwrap();
                match &*cur {
                    Some(s) if s.gen == gen => (s.key.clone(), s.before.clone()),
                    _ => return,
                }
            };
            let Ok(all) = all_cookies(&app).await else { continue };
            let marks = login_marks(&key, &all);
            if !marks.is_empty() && marks != before {
                end(&app, End::Done(How::Login), Some(gen));
                return;
            }
        }
    });
}

// ------------------------------------------------------------------ Commands (main window)

/// Open the sign-in window. From a task: `{jobId, kind: "login" | "verify"}` (it may also carry a url); from the settings: `{site}` or `{url}`.
/// Returns `{site, name, kind, waiting, url}`. After a successful sign-in or a completed verification the backend retries the tasks waiting for this site by itself.
#[tauri::command]
pub async fn login_open(app: AppHandle, st: State<'_, App>, url: Option<String>, site: Option<String>, job_id: Option<u64>, kind: Option<String>) -> R<Value> {
    let core = st.core.clone();
    let mut kind = if kind.as_deref() == Some("verify") { Kind::Verify } else { Kind::Login };
    let job = job_id.and_then(|id| core.job(id));
    // The task's page: an M3U8 sniffed by the extension uses its source page
    let page = job.as_ref().map(|j| j.req.page_url.clone().filter(|p| p.starts_with("http")).unwrap_or_else(|| j.url.clone())).or(url);
    let key = match site.filter(|s| !s.is_empty()) {
        Some(s) if login::site_by_id(&s).is_some() || s.starts_with("host:") => s,
        Some(s) => return Err(tr!("Unknown site: {site}", site = s)),
        None => page.as_deref().and_then(login::site_key).ok_or_else(|| tr!("Couldn't tell which site to sign in to"))?,
    };
    // YouTube's "confirm you're not a bot" actually needs a sign-in to get past (per yt-dlp's docs), so open the login page
    if key == "youtube" {
        kind = Kind::Login;
    }
    let target = target_url(&key, kind, page.as_deref())?;
    let mut jobs = core.login_waiting(&key);
    if let Some(id) = job_id.filter(|id| core.job(*id).is_some()) {
        if !jobs.contains(&id) {
            jobs.insert(0, id);
        }
    }
    let before = all_cookies(&app).await.map(|c| login_marks(&key, &c)).unwrap_or_default();
    let st_login = app.state::<Login>();
    // The previous window was just closed by NexusVL and has not fully finished closing: wait until it has gone from Tauri before opening a new one, otherwise the site opens in a window that is about to close.
    // Closing waits for the pages to unload (at most UNLOAD_WAIT), so wait at most 3 s
    if st_login.closing_wait.swap(false, Ordering::SeqCst) {
        for _ in 0..60 {
            if app.get_window(WINDOW).is_none() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    let gen = st_login.next.fetch_add(1, Ordering::SeqCst) + 1;
    let s = Session { gen, key: key.clone(), kind, jobs, host: login::host_of(&target).unwrap_or_default(), secure: target.starts_with("https://"), before };
    // Another site is already open: swap the content, and the previously waiting tasks stop waiting (the "waiting for sign-in" entry is cancelled in the main window)
    let old = st_login.cur.lock().unwrap().replace(s.clone());
    if let Some(o) = old {
        tell_main(&app, "closed", &o, 0, None);
    }
    if let Err(err) = show(&app, &s, &target) {
        st_login.cur.lock().unwrap().take();
        return Err(tr!("Couldn't open the sign-in window: {err}", err = err));
    }
    tell_main(&app, "open", &s, 0, None);
    if login::site_by_id(&key).is_some() {
        spawn_poller(app.clone(), gen);
    }
    Ok(json!({"site": key, "name": login::key_name(&key), "kind": kind, "waiting": s.jobs.len(), "url": target}))
}

/// "Cancel" clicked in the main window: close the sign-in window (with a jobId, only when that task is currently waiting)
#[tauri::command]
pub fn login_close(app: AppHandle, job_id: Option<u64>) -> R<()> {
    let gen = {
        let st = app.state::<Login>();
        let cur = st.cur.lock().unwrap();
        match &*cur {
            Some(s) if job_id.is_none_or(|id| s.jobs.contains(&id)) => s.gen,
            _ => return Ok(()),
        }
    };
    end(&app, End::Closed, Some(gen));
    Ok(())
}

/// "Signed-in sites" in the settings: `[{site, name, state: in | verified | out, gain, at?, note}]`.
/// Known sites are listed even when not signed in (so the user can sign in proactively); other sites are listed only once signed in or verified.
#[tauri::command]
pub async fn login_sites(app: AppHandle, st: State<'_, App>) -> R<Vec<Value>> {
    let core = st.core.clone();
    let all = all_cookies(&app).await.unwrap_or_else(|err| {
        tracing::warn!("Failed to read sign-in storage: {err:#}");
        vec![]
    });
    let logins = core.logins();
    let now = now_secs();
    let has = |domains: &[String]| all.iter().any(|c| !c.expired(now) && domains.iter().any(|d| c.related_to(d)));
    let mut rows = vec![];
    for s in login::SITES {
        let logged = login::logged_in(s.id, &all, now);
        let rec = logins.get(s.id).cloned();
        if !(s.featured || logged || rec.is_some()) {
            continue;
        }
        // Signed in but not recorded by NexusVL (e.g. signed in along the way during another site's login flow): add a record so downloads carry it
        if logged && rec.is_none() {
            core.login_mark(s.id, How::Login, None);
        }
        let domains: Vec<String> = s.domains.iter().map(|d| d.to_string()).collect();
        let state = if logged {
            "in"
        } else if rec.as_ref().is_some_and(|r| r.how == How::Verify) && has(&domains) {
            "verified"
        } else {
            "out"
        };
        // What sign-in gets you: the source text in the core SITES (marked with tr_key!), shown in the current language. name is the stored source text; the UI translates it (tAny)
        let gain = nexusvl_core::i18n::dynamic(s.gain);
        let note = match (state, &rec) {
            ("out", Some(r)) if r.how == How::Login => tr!("Sign-in expired. Sign in again"),
            ("verified", _) => tr!("Verified"),
            _ => gain.clone(),
        };
        rows.push(json!({"site": s.id, "name": s.name, "state": state, "gain": gain, "at": rec.and_then(|r| r.at), "note": note}));
    }
    for r in logins.sites.iter().filter(|r| r.site.starts_with("host:")) {
        let domains = login::key_domains(&r.site);
        if !has(&domains) {
            continue;
        }
        let state = if r.how == How::Login { "in" } else { "verified" };
        rows.push(json!({"site": r.site, "name": login::key_name(&r.site), "state": state, "gain": "", "at": r.at, "note": if state == "in" { tr!("Signed in") } else { tr!("Verified") }}));
    }
    Ok(rows)
}

/// Sign out / clear: delete this site's cookies from sign-in storage (YouTube's includes Google's too) and have NexusVL forget it
#[tauri::command]
pub async fn login_logout(app: AppHandle, st: State<'_, App>, site: String) -> R<Value> {
    let mut domains = login::key_domains(&site);
    if domains.is_empty() {
        return Err(tr!("Unknown site: {site}", site = site));
    }
    if let Some(s) = login::site_by_id(&site) {
        domains.extend(s.logout_also.iter().map(|d| d.to_string()));
    }
    let n = delete_cookies(&app, domains).await.map_err(e)?;
    st.core.login_forget(&site);
    tracing::info!("Cleared sign-in state for {site} ({n} cookies)");
    Ok(json!({"site": site, "removed": n}))
}

// ------------------------------------------------------------------ Commands (sign-in window toolbar)

/// The toolbar fetches the state once after it loads (afterwards Rust pushes it)
#[tauri::command]
pub fn login_bar_state(app: AppHandle) -> Value {
    let st = app.state::<Login>();
    let cur = st.cur.lock().unwrap();
    cur.as_ref().map(bar_state).unwrap_or(Value::Null)
}

/// "Done": for a site with sign-in rules, check whether a login cookie is present (present = signed in, absent = treat as verified), then retry the waiting tasks and close the window
#[tauri::command]
pub async fn login_done(app: AppHandle) -> R<()> {
    let (key, gen) = {
        let st = app.state::<Login>();
        let cur = st.cur.lock().unwrap();
        match &*cur {
            Some(s) => (s.key.clone(), s.gen),
            None => return Ok(()),
        }
    };
    let how = match login::site_by_id(&key) {
        Some(_) if all_cookies(&app).await.is_ok_and(|c| login::logged_in(&key, &c, now_secs())) => How::Login,
        _ => How::Verify,
    };
    // Reply to the toolbar with this call's result first, then close the window
    let a = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(60)).await;
        end(&a, End::Done(how), Some(gen));
    });
    Ok(())
}

/// "Cancel": close the window and leave the tasks in the failed state
#[tauri::command]
pub fn login_cancel(app: AppHandle) -> R<()> {
    let gen = app.state::<Login>().cur.lock().unwrap().as_ref().map(|s| s.gen);
    if let Some(g) = gen {
        let a = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(60)).await;
            end(&a, End::Closed, Some(g));
        });
    }
    Ok(())
}

/// When the main window is destroyed (quit), close the sign-in window (and the hidden window used to read sign-in storage) too, otherwise the app cannot exit
pub fn close_all(app: &AppHandle) {
    app.state::<Login>().cur.lock().unwrap().take();
    destroy_window_now(app);
    if let Some(w) = app.get_window(STORE) {
        let _ = w.destroy();
    }
}

// ------------------------------------------------------------------ Dev/debug (not included in release builds)

/// Test hooks: `<data dir>/login-test.json`; whatever is written there runs once immediately.
/// - `{"eval": "js"}`: run JS in the website webview (the result is brought back with `location.href = "https://nexusvl-result.invalid/?" + result`, which is written to the log)
/// - `{"evalBar": "js"}`: run JS in the toolbar webview (for testing the "Cancel" and "Done" buttons)
/// - `{"resize": [width, height]}`: change the sign-in window size (logical pixels) to test that the layout follows
/// - `{"bounds": true}`: log the positions and sizes of the sign-in window and both webviews
/// - `{"top": true | false}`: float the main and sign-in windows on top / restore (for screenshots while testing with Stage Manager on)
/// - `{"paint": true}`: draw the webviews even when their window is occluded (same as above)
/// - `{"closeWindow": true}`: close the sign-in window as if the user clicked the red button
/// - `{"navigate": "url"}`: make the website webview go to this URL (like NexusVL's own navigate call; tests that pages are unloaded before closing)
/// - `{"setCookie": {"name", "value", "domain", "path"?}}`: put a cookie into sign-in storage (a fake login cookie, to test "detect a successful sign-in")
/// - `{"cookies": "domain"}`: log the names (not values) of the cookies related to this domain
/// - `{"pageRead": "url", "secs"?: seconds}`: the invisible reader window opens this URL and waits the given seconds (to test whether it makes sound, see page_reader.rs)
#[cfg(debug_assertions)]
pub fn debug_hooks(app: AppHandle, data: std::path::PathBuf) {
    tauri::async_runtime::spawn(async move {
        let f = data.join("login-test.json");
        loop {
            tokio::time::sleep(Duration::from_millis(300)).await;
            let Ok(text) = std::fs::read_to_string(&f) else { continue };
            let _ = std::fs::remove_file(&f);
            let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
            if let Some(js) = v["eval"].as_str() {
                match app.get_webview(SITE) {
                    Some(w) => {
                        let _ = w.eval(js);
                    }
                    None => tracing::info!(target: "login-test", "eval: sign-in window is not open"),
                }
            }
            if let Some([w, h]) = v["resize"].as_array().map(|a| [a.first().and_then(Value::as_f64), a.get(1).and_then(Value::as_f64)]) {
                if let (Some(w), Some(h), Some(win)) = (w, h, app.get_window(WINDOW)) {
                    let _ = win.set_size(LogicalSize::new(w, h));
                }
            }
            if let Some(top) = v["top"].as_bool() {
                for label in ["main", WINDOW] {
                    if let Some(w) = app.get_window(label) {
                        let _ = w.set_always_on_top(top);
                        // Hide then show: makes WebKit re-evaluate visibility (works with paint)
                        let _ = w.hide();
                        let _ = w.show();
                    }
                }
            }
            #[cfg(target_os = "macos")]
            if v.get("paint").is_some() {
                for label in ["main", BAR, SITE] {
                    if let Some(w) = app.get_webview(label) {
                        keep_painting(&w);
                    }
                }
            }
            if v.get("closeWindow").is_some() {
                if let Some(w) = app.get_window(WINDOW) {
                    let _ = w.close();
                }
            }
            if v.get("bounds").is_some() {
                let win = app.get_window(WINDOW).and_then(|w| Some((w.inner_size().ok()?, w.scale_factor().ok()?)));
                let site = app.get_webview(SITE).and_then(|w| Some((w.position().ok()?, w.size().ok()?)));
                let bar = app.get_webview(BAR).and_then(|w| Some((w.position().ok()?, w.size().ok()?)));
                tracing::info!(target: "login-test", "bounds window={win:?} site={site:?} bar={bar:?}");
            }
            if let Some(u) = v["navigate"].as_str().and_then(|u| u.parse::<tauri::Url>().ok()) {
                let r = app.get_webview(SITE).map(|w| w.navigate(u).is_ok());
                tracing::info!(target: "login-test", "navigate: {r:?}");
            }
            if let Some(js) = v["evalBar"].as_str() {
                if let Some(w) = app.get_webview(BAR) {
                    let _ = w.eval(js);
                }
            }
            #[cfg(not(any(windows, target_os = "linux")))]
            if let Some(c) = v.get("setCookie") {
                let cookie = tauri::webview::cookie::Cookie::build((c["name"].as_str().unwrap_or("x").to_string(), c["value"].as_str().unwrap_or("").to_string()))
                    .domain(c["domain"].as_str().unwrap_or("").to_string())
                    .path(c["path"].as_str().unwrap_or("/").to_string())
                    .secure(true)
                    .build();
                let r = app.get_webview(SITE).map(|w| w.set_cookie(cookie));
                tracing::info!(target: "login-test", "setCookie: {:?}", r.map(|x| x.is_ok()));
            }
            // Windows, Linux: put it straight into sign-in storage (the domain as-is, `.example.com` covering subdomains), even with the sign-in window closed;
            // optional `"expires": unix seconds` (on Linux session cookies are not written to disk; give one to test "still readable after closing")
            #[cfg(any(windows, target_os = "linux"))]
            if let Some(c) = v.get("setCookie") {
                let ck = Cookie {
                    name: c["name"].as_str().unwrap_or("x").to_string(),
                    value: c["value"].as_str().unwrap_or("").to_string(),
                    domain: c["domain"].as_str().unwrap_or("").to_string(),
                    path: c["path"].as_str().unwrap_or("/").to_string(),
                    secure: c["secure"].as_bool().unwrap_or(true),
                    http_only: false,
                    host_only: false,
                    expires: c["expires"].as_i64(),
                };
                #[cfg(windows)]
                let r = on_store(&app, tr!("Timed out reading sign-in data"), move |pv, done| done(win::add(&pv.controller(), &ck))).await;
                #[cfg(target_os = "linux")]
                let r = on_store(&app, tr!("Timed out reading sign-in data"), move |pv, done| gtk::add(&pv.inner(), &ck, done)).await;
                tracing::info!(target: "login-test", "setCookie: {:?}", r.map_err(|e| e.to_string()));
            }
            if let Some(u) = v["pageRead"].as_str() {
                // The invisible reader window opens this URL, asks for nothing, and waits the full secs (to test whether it makes sound and stops after reading, see page_reader.rs)
                let secs = v["secs"].as_u64().unwrap_or(8);
                let c = nexusvl_core::webpage::Capture { url: u.to_string(), timeout: Duration::from_secs(secs), judge: Box::new(|_, _| nexusvl_core::webpage::Verdict::Wait) };
                let r = match nexusvl_core::webpage::reader() {
                    Some(rd) => rd.capture(c).await.map(|s| s.count).map_err(|e| e.to_string()),
                    None => Err("no reader".into()),
                };
                tracing::info!(target: "login-test", "pageRead: {r:?}");
            }
            if let Some(d) = v["cookies"].as_str() {
                let all = all_cookies(&app).await.unwrap_or_default();
                let names: Vec<String> = all.iter().filter(|c| c.related_to(d)).map(|c| format!("{}@{}", c.name, c.domain)).collect();
                tracing::info!(target: "login-test", "cookies {d}: {names:?}");
            }
        }
    });
}

/// Dev/debug: make WebKit keep drawing even when the window is occluded. With Stage Manager on, a background app's window is treated as invisible, so the page is not drawn and screenshots are all white.
/// It uses WebKit's private API `_setWindowOcclusionDetectionEnabled:` (checked for a response first); only used when testing a debug build, not included in release builds
#[cfg(all(debug_assertions, target_os = "macos"))]
fn keep_painting(wv: &tauri::Webview) {
    let _ = wv.with_webview(keep_painting_pv);
}

/// Same as above, taking the webview directly: the main window is a WebviewWindow, so main.rs uses `w.with_webview(login::keep_painting_pv)`
#[cfg(all(debug_assertions, target_os = "macos"))]
pub fn keep_painting_pv(pv: tauri::webview::PlatformWebview) {
    unsafe {
        use objc2::runtime::AnyObject;
        let wk = pv.inner() as *mut AnyObject;
        if wk.is_null() {
            return;
        }
        let wk = &*wk;
        let sel = objc2::sel!(_setWindowOcclusionDetectionEnabled:);
        let ok: bool = objc2::msg_send![wk, respondsToSelector: sel];
        if ok {
            let _: () = objc2::msg_send![wk, _setWindowOcclusionDetectionEnabled: false];
        }
        tracing::info!(target: "login-test", "keep_painting: {ok}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_may_call_what() {
        // The website webview: may call nothing
        for c in ["boot", "add_job", "login_done", "login_bar_state", "js_log", "plugin:event|listen"] {
            assert!(!allowed(SITE, c), "{c}");
        }
        // The toolbar: only its own few
        assert!(allowed(BAR, "login_done") && allowed(BAR, "login_cancel") && allowed(BAR, "login_bar_state"));
        for c in ["boot", "add_job", "login_open", "login_logout", "set_settings", "library_query"] {
            assert!(!allowed(BAR, c), "{c}");
        }
        // The hidden webview used to read sign-in storage on Windows/Linux: may call nothing
        for c in ["boot", "login_done", "js_log", "login_bar_state"] {
            assert!(!allowed(STORE, c), "{c}");
        }
        // The main window as before; an unregistered webview may call nothing
        assert!(allowed("main", "boot") && allowed("main", "login_open"));
        assert!(!allowed("other", "boot") && !allowed("", "js_log"));
    }

    #[test]
    fn where_to_open() {
        assert_eq!(target_url("youtube", Kind::Login, Some("https://www.youtube.com/watch?v=x")).unwrap(), login::YOUTUBE_LOGIN);
        assert_eq!(target_url("bilibili", Kind::Login, None).unwrap(), "https://passport.bilibili.com/login");
        // CAPTCHA verification: open the task's own link
        assert_eq!(target_url("douyin", Kind::Verify, Some("https://www.douyin.com/video/73")).unwrap(), "https://www.douyin.com/video/73");
        // Other sites: open the link itself; with no link, open the home page
        assert_eq!(target_url("host:example.com", Kind::Login, Some("https://video.example.com/v/1")).unwrap(), "https://video.example.com/v/1");
        assert_eq!(target_url("host:example.com", Kind::Verify, None).unwrap(), "https://example.com/");
        // The link is not on this site: do not use it
        assert_eq!(target_url("host:example.com", Kind::Verify, Some("https://evil.net/")).unwrap(), "https://example.com/");
        assert!(target_url("host:", Kind::Login, None).is_err());
    }

    #[test]
    fn navigation_rules() {
        let ok = |s: &str| may_navigate(&s.parse().unwrap());
        assert!(ok("https://accounts.google.com/") && ok("http://example.com/") && ok("about:blank") && ok("blob:https://x.com/1"));
        for bad in ["tauri://localhost/index.html", "asset://localhost/Users/a/.ssh/id_rsa", "file:///etc/passwd", "ipc://localhost/boot", "x-apple.systempreferences:com.apple"] {
            assert!(!ok(bad), "{bad}");
        }
    }

    /// macOS and Linux use the same rules (WKContentRuleList / WebKitUserContentFilter is the same JSON)
    #[test]
    fn blocker_rules_are_json() {
        let v: serde_json::Value = serde_json::from_str(RULES).unwrap();
        let filters: Vec<&str> = v.as_array().unwrap().iter().map(|r| r["trigger"]["url-filter"].as_str().unwrap()).collect();
        assert!(filters.contains(&"^asset:") && filters.contains(&"^https?://asset\\.localhost"));
        // WebKit's url-filter does not support `|` (compilation fails; verified 2026-11-24)
        assert!(filters.iter().all(|f| !f.contains('|')));
    }

    #[test]
    fn titles() {
        let s = |key: &str, kind| Session { gen: 1, key: key.into(), kind, jobs: vec![], host: String::new(), secure: true, before: vec![] };
        nexusvl_core::i18n::with_lang(nexusvl_core::i18n::Lang::En, || {
            assert_eq!(title_of(&s("youtube", Kind::Login)), "Sign in to YouTube");
            assert_eq!(title_of(&s("douyin", Kind::Verify)), "Verify on Douyin");
            assert_eq!(title_of(&s("host:example.com", Kind::Verify)), "Verify on example.com");
        });
    }
}
