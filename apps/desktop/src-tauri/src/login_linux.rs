//! The Linux (WebKitGTK) implementation of the sign-in window, used by login.rs (how it works and why: docs/DESIGN.md section 5.1).
//!
//! - Sign-in storage: the website webview uses a separate data directory (`WebviewBuilder::data_directory`). Tauri splits `WebContext` by data directory,
//!   and wry builds each `WebContext` with a data directory its own `WebsiteDataManager` (cache and data go in this directory, cookies are stored as the `cookies` text file inside it),
//!   completely separate from the NexusVL UI's storage (`wry::webkitgtk::web_context::WebContextImpl::new`).
//! - Reading and deleting cookies: calls this webview's `WebKitCookieManager` directly. Not Tauri / wry's cookie API: they go through the cookie crate,
//!   which strips the leading dot from `.youtube.com`, so dot-prefixed cookies cannot be deleted; wry's API also spins the GTK event loop on the main thread waiting for the result. Everything here is asynchronous:
//!   started on the main thread, with the result delivered through a completion callback. The `webkit_cookie_manager_get_all_cookies` that reads all cookies (WebKitGTK 2.42+)
//!   is not in the webkit2gtk crate, so declare it ourselves the way wry does (wry links it anyway; no new system requirement).
//! - Blocking: WebKitGTK content-blocking rules (`WebKitUserContentFilterStore`) are the same JSON as Safari's WKContentRuleList,
//!   so it uses the macOS rules in login.rs directly. The compiled rules are stored under the sign-in storage directory, compiled once at startup (`prepare`), and attached when the website webview is built.
//!
//! Every function here may only be called on the GTK main thread (Tauri's `with_webview` callback runs on the main thread).

use nexusvl_core::login::Cookie;
use std::cell::{Cell, RefCell};
use std::ffi::CString;
use std::path::Path;
use std::rc::Rc;
use webkit2gtk::glib::translate::{FromGlibPtrContainer, ToGlibPtr};
use webkit2gtk::{gio, glib, CookieManager, CookieManagerExt, WebView, WebViewExt, WebsiteDataManagerExt};

type Done<T> = Box<dyn FnOnce(Result<T, String>)>;

extern "C" {
    // Present since WebKitGTK 2.42; the webkit2gtk 2.0 crate has no binding (the same declaration as wry's `cookies()`)
    fn webkit_cookie_manager_get_all_cookies(cm: *mut webkit2gtk::ffi::WebKitCookieManager, cancellable: *mut gio::ffi::GCancellable, callback: gio::ffi::GAsyncReadyCallback, user_data: glib::ffi::gpointer);
    fn webkit_cookie_manager_get_all_cookies_finish(cm: *mut webkit2gtk::ffi::WebKitCookieManager, result: *mut gio::ffi::GAsyncResult, error: *mut *mut glib::ffi::GError) -> *mut glib::ffi::GList;
}

fn cookie_manager(wv: &WebView) -> Result<CookieManager, String> {
    wv.website_data_manager().and_then(|m| m.cookie_manager()).ok_or_else(|| "this webview has no cookie manager".to_string())
}

/// libsoup cookie -> the core library's. Domain as-is: libsoup stores a subdomain-wide cookie as `.youtube.com`, a single-host one has no dot
fn convert(c: &mut soup::Cookie) -> Cookie {
    Cookie {
        name: c.name().map(|s| s.to_string()).unwrap_or_default(),
        value: c.value().map(|s| s.to_string()).unwrap_or_default(),
        domain: c.domain().map(|s| s.to_string()).unwrap_or_default(),
        path: c.path().map(|s| s.to_string()).unwrap_or_else(|| "/".into()),
        secure: c.is_secure(),
        http_only: c.is_http_only(),
        host_only: false,
        expires: c.expires().map(|d| d.to_unix()),
    }
}

/// Read all cookies (the original libsoup objects; deleting uses the originals, so the domain matches with or without the dot). `done` is called only once
fn get_all(wv: &WebView, done: Done<Vec<soup::Cookie>>) {
    let cm = match cookie_manager(wv) {
        Ok(cm) => cm,
        Err(e) => return done(Err(e)),
    };
    unsafe extern "C" fn finished(src: *mut glib::gobject_ffi::GObject, res: *mut gio::ffi::GAsyncResult, data: glib::ffi::gpointer) {
        let done: Box<Done<Vec<soup::Cookie>>> = Box::from_raw(data as *mut Done<Vec<soup::Cookie>>);
        let mut err = std::ptr::null_mut();
        let list = webkit_cookie_manager_get_all_cookies_finish(src as *mut _, res, &mut err);
        if err.is_null() {
            let v: Vec<soup::Cookie> = FromGlibPtrContainer::from_glib_full(list);
            done(Ok(v));
        } else {
            let e: glib::Error = glib::translate::from_glib_full(err);
            done(Err(e.to_string()));
        }
    }
    let data = Box::into_raw(Box::new(done)) as glib::ffi::gpointer;
    unsafe {
        let p: *mut webkit2gtk::ffi::WebKitCookieManager = cm.to_glib_none().0;
        webkit_cookie_manager_get_all_cookies(p, std::ptr::null_mut(), Some(finished), data);
    }
}

/// Read all cookies
pub fn all(wv: &WebView, done: impl FnOnce(Result<Vec<Cookie>, String>) + 'static) {
    get_all(wv, Box::new(move |r| done(r.map(|v| v.into_iter().map(|mut c| convert(&mut c)).collect()))));
}

/// Delete the cookies `pick` selects and, once all are deleted, hand back how many were deleted
pub fn delete(wv: &WebView, pick: impl Fn(&Cookie) -> bool + 'static, done: impl FnOnce(Result<usize, String>) + 'static) {
    let cm = match cookie_manager(wv) {
        Ok(cm) => cm,
        Err(e) => return done(Err(e)),
    };
    get_all(
        wv,
        Box::new(move |r| {
            let victims: Vec<soup::Cookie> = match r {
                Ok(v) => v.into_iter().filter(|c| pick(&convert(&mut c.clone()))).collect(),
                Err(e) => return done(Err(e)),
            };
            let n = victims.len();
            if n == 0 {
                return done(Ok(0));
            }
            let done: Rc<RefCell<Option<Done<usize>>>> = Rc::new(RefCell::new(Some(Box::new(done))));
            let left = Rc::new(Cell::new(n));
            let failed: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
            for mut c in victims {
                let (left, done, failed) = (left.clone(), done.clone(), failed.clone());
                cm.delete_cookie(&mut c, None::<&gio::Cancellable>, move |r| {
                    if let Err(e) = r {
                        failed.borrow_mut().get_or_insert(e.to_string());
                    }
                    left.set(left.get() - 1);
                    if left.get() == 0 {
                        if let Some(f) = done.borrow_mut().take() {
                            match failed.borrow_mut().take() {
                                Some(e) => f(Err(e)),
                                None => f(Ok(n)),
                            }
                        }
                    }
                });
            }
        }),
    );
}

/// For test hooks: put a cookie into sign-in storage (the domain as-is, `.example.com` covering subdomains)
#[cfg(debug_assertions)]
pub fn add(wv: &WebView, ck: &Cookie, done: impl FnOnce(Result<(), String>) + 'static) {
    let cm = match cookie_manager(wv) {
        Ok(cm) => cm,
        Err(e) => return done(Err(e)),
    };
    let mut c = soup::Cookie::new(&ck.name, &ck.value, &ck.domain, &ck.path, -1);
    c.set_secure(ck.secure);
    if let Some(t) = ck.expires.and_then(|t| glib::DateTime::from_unix_utc(t).ok()) {
        c.set_expires(&t);
    }
    cm.add_cookie(&mut c, None::<&gio::Cancellable>, move |r| done(r.map_err(|e| e.to_string())));
}

// ------------------------------------------------------------------ Blocking rules

/// The name of the compiled rules (change it when the rules change, so an old one in the store is not used)
const FILTER_ID: &str = "nexusvl-login-site-v2";

thread_local! {
    /// The compiled rules (holding one reference, used until the program exits)
    static FILTER: Cell<*mut webkit2gtk::ffi::WebKitUserContentFilter> = const { Cell::new(std::ptr::null_mut()) };
    static ASKED: Cell<bool> = const { Cell::new(false) };
}

/// Compile the rules (main thread, once only; before it is compiled `attach` returns false). `dir`: the directory the compiled rules are stored in
pub fn prepare(dir: &Path, rules: &'static str) {
    if ASKED.with(|a| a.replace(true)) {
        return;
    }
    let _ = std::fs::create_dir_all(dir);
    let (Ok(path), Ok(id)) = (CString::new(dir.to_string_lossy().as_bytes()), CString::new(FILTER_ID)) else {
        ASKED.with(|a| a.set(false));
        return;
    };
    unsafe extern "C" fn saved(src: *mut glib::gobject_ffi::GObject, res: *mut gio::ffi::GAsyncResult, _: glib::ffi::gpointer) {
        let mut err = std::ptr::null_mut();
        let f = webkit2gtk::ffi::webkit_user_content_filter_store_save_finish(src as *mut _, res, &mut err);
        if f.is_null() {
            let why = if err.is_null() {
                String::new()
            } else {
                let e: glib::Error = glib::translate::from_glib_full(err);
                e.to_string()
            };
            tracing::warn!("Failed to compile the website webview's blocking rules: {why}");
            // Try compiling again next time
            ASKED.with(|a| a.set(false));
        } else {
            FILTER.with(|x| x.set(f));
        }
        // The store itself is done (the compiled rules hold what they need)
        glib::gobject_ffi::g_object_unref(src);
    }
    unsafe {
        let store = webkit2gtk::ffi::webkit_user_content_filter_store_new(path.as_ptr());
        if store.is_null() {
            tracing::warn!("Could not get WebKitGTK's content-blocking rule store");
            ASKED.with(|a| a.set(false));
            return;
        }
        let bytes = glib::Bytes::from_static(rules.as_bytes());
        let b: *mut glib::ffi::GBytes = bytes.to_glib_none().0;
        webkit2gtk::ffi::webkit_user_content_filter_store_save(store, id.as_ptr(), b, std::ptr::null_mut(), Some(saved), std::ptr::null_mut());
    }
}

/// Mute the whole webview (used by the invisible reader window, see page_reader.rs; available since WebKitGTK 2.30)
pub fn mute(wv: &WebView) -> bool {
    wv.set_is_muted(true);
    true
}

/// Add them to this webview (main thread). Returns false while the rules are not compiled yet
pub fn attach(wv: &WebView) -> bool {
    let f = FILTER.with(|x| x.get());
    if f.is_null() {
        return false;
    }
    let Some(ucm) = wv.user_content_manager() else { return false };
    unsafe {
        let p: *mut webkit2gtk::ffi::WebKitUserContentManager = ucm.to_glib_none().0;
        webkit2gtk::ffi::webkit_user_content_manager_add_filter(p, f);
    }
    true
}
