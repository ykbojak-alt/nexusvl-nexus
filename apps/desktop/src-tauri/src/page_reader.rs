//! The invisible page (the desktop implementation of the core library's `nexusvl_core::webpage`).
//!
//! Some sites the download engine cannot read, yet the page itself can obtain the info (Douyin, see `nexusvl_core::douyin`): this opens the page silently and catches the video info the page requests itself.
//! - A separate invisible window `page-reader` (never shown, not in the taskbar, does not take focus), containing one webview `page-reader-view`.
//!   It shares storage with the sign-in window's website webview (the signed-in and verified state is all there), the same User-Agent, and the same blocking rules (blocking asset: and NexusVL's other own protocols,
//!   see `login::attach_blocker`). It may call no commands (`login::allowed` denies by default). It also initially opens an `.invalid` URL and navigates on (reason in login.rs's header).
//! - The page gets `webpage::init_script()` from the start: mute; catch the response to the request we want, navigate to `nexusvl-page.invalid` to hand the response over, and this side intercepts it in the navigation check.
//! - It cannot make sound: beyond the script mute, `login::mute_media` (macOS suspends media playback entirely, Windows / Linux mute the whole webview) runs again on every load start.
//! - No background throttling (`background_throttling` Disabled, effective from macOS 14): the window is never shown, so the page is treated as backgrounded by default.
//! - It reads one page at a time and switches to a blank page right after. The window is kept after being built and closed only when NexusVL exits (on macOS wry leaks one when destroying a webview, see login.rs's destroy_window).

use crate::login;
use anyhow::{anyhow, Result};
use nexusvl_core::webpage::{self, Capture, Seen, Verdict};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::webview::{NewWindowResponse, PageLoadEvent, WebviewBuilder};
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, WebviewUrl};

pub const WINDOW: &str = "page-reader";
pub const VIEW: &str = "page-reader-view";
/// The window size the page lays out for (invisible; only affects the layout the page itself picks)
const SIZE: (f64, f64) = (1280.0, 800.0);
/// How many leading characters of an unwanted response to keep (for the error text)
const LAST_CHARS: usize = 300;

/// The one page currently being read
struct Current {
    judge: Box<dyn FnMut(&str, &str) -> Verdict + Send>,
    seen: Seen,
    /// Got it, or no need to wait any more: wake `capture`
    done: Option<tokio::sync::oneshot::Sender<()>>,
}

#[derive(Default)]
struct Inner {
    /// Read one page at a time
    busy: tokio::sync::Mutex<()>,
    cur: Mutex<Option<Current>>,
    /// Switching to a blank page after reading and waiting for it to load (`unload`): on_page_load consumes it once the blank page has loaded
    blank: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
}

impl Inner {
    /// The page handed over a response
    fn got(&self, api: &str, body: &str) {
        let mut cur = self.cur.lock().unwrap();
        let Some(c) = cur.as_mut() else { return };
        if c.done.is_none() {
            return;
        }
        c.seen.count += 1;
        match (c.judge)(api, body) {
            Verdict::Take => c.seen.taken = Some(body.to_string()),
            v => {
                c.seen.last = Some(body.chars().take(LAST_CHARS).collect());
                if v == Verdict::Wait {
                    return;
                }
                c.seen.stopped = true;
            }
        }
        if let Some(tx) = c.done.take() {
            let _ = tx.send(());
        }
    }
}

/// The invisible page handed to the core library
pub struct Reader {
    app: AppHandle,
    inner: Arc<Inner>,
}

impl Reader {
    pub fn new(app: AppHandle) -> Reader {
        Reader { app, inner: Arc::default() }
    }
}

impl webpage::Reader for Reader {
    fn capture(&self, c: Capture) -> Pin<Box<dyn Future<Output = Result<Seen>> + Send + 'static>> {
        let (app, inner) = (self.app.clone(), self.inner.clone());
        Box::pin(async move { capture(app, inner, c).await })
    }
}

async fn capture(app: AppHandle, inner: Arc<Inner>, c: Capture) -> Result<Seen> {
    let _g = inner.busy.lock().await;
    let url: tauri::Url = c.url.parse()?;
    let wv = webview(&app, &inner).await?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    *inner.cur.lock().unwrap() = Some(Current { judge: c.judge, seen: Seen::default(), done: Some(tx) });
    let t = std::time::Instant::now();
    let mut guard = Leave { wv: wv.clone(), inner: &inner, armed: true };
    if let Err(e) = wv.navigate(url) {
        return Err(anyhow!("page reader: navigate failed: {e}"));
    }
    let _ = tokio::time::timeout(c.timeout, rx).await;
    let seen = inner.cur.lock().unwrap().take().map(|c| c.seen).unwrap_or_default();
    tracing::info!("Invisible page: {} took {} ms, caught {} responses, {}", c.url, t.elapsed().as_millis(), seen.count, if seen.taken.is_some() { "got it" } else if seen.stopped { "no need to wait further" } else { "timed out" });
    unload(&wv, &inner).await;
    guard.armed = false;
    Ok(seen)
}

/// When dropped halfway (task cancelled, read timed out): stop receiving, tell the page to stop reporting, and switch to a blank page (no time to wait for it to load)
struct Leave<'a> {
    wv: tauri::Webview,
    inner: &'a Inner,
    armed: bool,
}

impl Drop for Leave<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        self.inner.cur.lock().unwrap().take();
        let _ = self.wv.eval(webpage::STOP_SCRIPT);
        if let Ok(u) = "about:blank".parse() {
            let _ = self.wv.navigate(u);
        }
    }
}

/// Switch to a blank page right after reading (so the page does not keep running in the background) and wait for it to load before letting the next page in.
/// We must wait: the responses the page has queued to hand over are also navigations and override the navigation sent right after, so the next page waits uselessly until it times out (verified 2026-11-28:
/// one video's detail page handed over three responses; we read the next video after the first, and the latter two overrode the next video's navigation). So let the page stop reporting first, then switch to the blank page, and retry if it fails
async fn unload(wv: &tauri::Webview, inner: &Inner) {
    let _ = wv.eval(webpage::STOP_SCRIPT);
    for n in 1..=3 {
        let (tx, rx) = tokio::sync::oneshot::channel();
        *inner.blank.lock().unwrap() = Some(tx);
        let Ok(u) = "about:blank".parse() else { return };
        if wv.navigate(u).is_err() {
            return;
        }
        if matches!(tokio::time::timeout(std::time::Duration::from_millis(1500), rx).await, Ok(Ok(()))) {
            return;
        }
        tracing::info!("Invisible page: failed to switch to a blank page on attempt {n}");
    }
}

/// Get that webview, building it if absent (built once, kept afterwards)
async fn webview(app: &AppHandle, inner: &Arc<Inner>) -> Result<tauri::Webview> {
    if let Some(w) = app.get_webview(VIEW) {
        return Ok(w);
    }
    let win = tauri::window::WindowBuilder::new(app, WINDOW).title("NexusVL").visible(false).focused(false).skip_taskbar(true).inner_size(SIZE.0, SIZE.1).build()?;
    let i2 = inner.clone();
    let i3 = inner.clone();
    #[allow(unused_mut)]
    let mut b = WebviewBuilder::new(VIEW, WebviewUrl::External(login::START.parse()?))
        .initialization_script(webpage::init_script())
        .background_throttling(BackgroundThrottlingPolicy::Disabled)
        .focused(false)
        .on_navigation(move |u| {
            // A response the page handed over: record it and block it (the page does not navigate)
            if webpage::is_report(u) {
                match webpage::parse_report(u.as_str()) {
                    Some((api, body)) => {
                        tracing::debug!("Invisible page handed one over ({} chars): {}", body.len(), api.chars().take(120).collect::<String>());
                        i2.got(&api, &body)
                    }
                    None => tracing::warn!("Could not parse what the invisible page handed over"),
                }
                return false;
            }
            login::may_navigate(u)
        })
        .on_page_load(move |wv, p| {
            tracing::debug!("Invisible page: {:?} {}", p.event(), p.url().as_str().chars().take(120).collect::<String>());
            match p.event() {
                PageLoadEvent::Started => {
                    let _ = wv.with_webview(|pv| {
                        login::mute_media(pv);
                    });
                }
                PageLoadEvent::Finished if p.url().scheme() == "about" => {
                    if let Some(tx) = i3.blank.lock().unwrap().take() {
                        let _ = tx.send(());
                    }
                }
                _ => {}
            }
        })
        // The page wants a new window: do not open one
        .on_new_window(|_, _| NewWindowResponse::Deny);
    // User-Agent and storage are the same as the sign-in window's website webview (Windows leaves the User-Agent as WebView2's own)
    #[cfg(not(windows))]
    {
        b = b.user_agent(&nexusvl_core::login::login_user_agent());
    }
    #[cfg(target_os = "macos")]
    {
        b = b.data_store_identifier(login::store_id());
    }
    #[cfg(any(windows, target_os = "linux"))]
    {
        b = b.data_directory(login::store_dir(app)?);
    }
    let wv = win.add_child(b, LogicalPosition::new(0.0, 0.0), LogicalSize::new(SIZE.0, SIZE.1))?;
    // Block NexusVL's own protocols; if that fails, do not use this webview (attach_blocker waits on callbacks queued on the main thread, which cannot be busy-waited from an async thread)
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    {
        let w2 = wv.clone();
        if !tokio::task::spawn_blocking(move || login::attach_blocker(&w2)).await.unwrap_or(false) {
            let _ = win.destroy();
            return Err(anyhow!("page reader: content blocker not attached"));
        }
    }
    let _ = wv.with_webview(|pv| {
        let ok = login::mute_media(pv);
        tracing::info!("Built the invisible reader page (fully muted: {ok})");
    });
    Ok(wv)
}

/// Close it when NexusVL exits (otherwise the app cannot exit)
pub fn close(app: &AppHandle) {
    if let Some(w) = app.get_window(WINDOW) {
        let _ = w.destroy();
    }
}
