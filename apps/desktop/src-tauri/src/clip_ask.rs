//! The desktop half of the clipboard prompt: after a video link is copied, only ask if NexusVL is brought to the front within 1 minute (rules and AskGate are in nexusvl-core's clipboard.rs).
//!
//! - A background thread checks the system clipboard's change count every half second: only the count, never the content. macOS uses NSPasteboard.changeCount,
//!   Windows uses GetClipboardSequenceNumber; Linux has no ready-made counter, so it counts X11 XFixes events itself (the count goes up when the clipboard changes owner,
//!   which also arrives through XWayland on Wayland); when X11 is unreachable (pure Wayland, no XWayland) it falls back to content matching: read once on window focus gain / loss, nothing in the background;
//! - On window focus gain / loss it records whether NexusVL is in the foreground. On Windows it does not rely on window focus events: focus normally lives in a WebView2 child window,
//!   and when the user clicks back into NexusVL the main window does not receive WM_SETFOCUS and tao does not emit Focused(true) (2026-11-24, Devin: the clipboard prompt never appeared once);
//!   instead the background thread checks every half second whether the foreground window (GetForegroundWindow) is NexusVL's main or sign-in window, and treats a change as a focus change;
//! - After all that: when the main window gains focus, ask once: read the clipboard and, if it is a video link, emit a clipboard event (`Core::emit_clipboard`)
//!   (the downloads page shows it above the input box, other pages show a notice strip);
//! - Right after NexusVL starts, the main window's focus gain usually happens before the page is listening for events: once the page starts listening it calls `clip_check`, which does the asking this time.
//!
//! Debug-build test switches (not compiled into release builds):
//! - `CAPTAE_TEST_CLIPBOARD=<file>`: use this file instead of the system clipboard (its content is the clipboard text; changing the file counts as a copy), so testing never touches the user's clipboard;
//! - `CAPTAE_TEST_CLIP_SECS=<seconds>`: shorten "within 1 minute" to test the timeout;
//! - write `{"focus": true}` or `{"focus": false}` to `<data dir>/clip-test.json`: treat it as the main window gaining / losing focus (the test build's window is hidden, so it cannot get real focus).

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use nexusvl_core::clipboard::{is_media_link, Ask, AskGate, ASK_WITHIN};
use tauri::{AppHandle, Manager};

static GATE: Mutex<AskGate> = Mutex::new(AskGate::new());
/// The NexusVL windows that currently have focus (main window, sign-in window): one is enough for NexusVL to count as in the foreground
static FOCUSED: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// The page is already listening for events (clip_check has been called)
static PAGE_READY: AtomicBool = AtomicBool::new(false);

fn front() -> bool {
    !FOCUSED.lock().unwrap().is_empty()
}

fn within() -> Duration {
    #[cfg(debug_assertions)]
    if let Some(s) = std::env::var("CAPTAE_TEST_CLIP_SECS").ok().and_then(|v| v.parse().ok()) {
        return Duration::from_secs(s);
    }
    ASK_WITHIN
}

/// At startup: take the copy the extension recorded (copied on a web page while NexusVL was closed) and start watching the clipboard change count
pub fn start(app: AppHandle, data: &Path) {
    if let Some((url, age)) = nexusvl_core::clipboard::take_hint(data, within()) {
        if let Some(at) = Instant::now().checked_sub(age) {
            tracing::info!("Clipboard prompt: the extension recorded a video link copied on a web page {:.0} seconds ago", age.as_secs_f64());
            GATE.lock().unwrap().hinted(url, at);
        }
    }
    #[cfg(target_os = "linux")]
    x11::start();
    #[cfg(windows)]
    let app2 = app.clone();
    std::thread::spawn(move || loop {
        #[cfg(windows)]
        win_front::poll(&app2);
        // When there is no change count (Linux falling back to content matching) the background does not watch; only focus changes do
        if let Some(n) = count() {
            let f = front();
            GATE.lock().unwrap().observe(n, Instant::now(), f);
        }
        std::thread::sleep(Duration::from_millis(500));
    });
    #[cfg(debug_assertions)]
    debug_hook(app, data.to_path_buf());
    #[cfg(not(debug_assertions))]
    let _ = app;
}

/// Windows: which NexusVL window (main, sign-in) is the foreground window; a change is handled as "focus changed" (see the top of the file)
#[cfg(windows)]
mod win_front {
    use std::sync::Mutex;
    use tauri::{AppHandle, Manager};

    static LAST: Mutex<Option<String>> = Mutex::new(None);

    fn front_label(app: &AppHandle) -> Option<String> {
        // SAFETY: no arguments, only reads the system's current foreground window handle
        let fg = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() } as isize;
        if fg == 0 {
            return None;
        }
        ["main", crate::login::WINDOW]
            .into_iter()
            .find(|l| app.get_window(l).and_then(|w| w.hwnd().ok()).is_some_and(|h| h.0 as isize == fg))
            .map(str::to_string)
    }

    pub fn poll(app: &AppHandle) {
        let now = front_label(app);
        let prev = {
            let mut last = LAST.lock().unwrap();
            if *last == now {
                return;
            }
            std::mem::replace(&mut *last, now.clone())
        };
        if let Some(l) = prev {
            super::focus_changed(app, &l, false);
        }
        if let Some(l) = now {
            super::focus_changed(app, &l, true);
        }
    }
}

/// Window focus changed (called by main.rs's on_window_event, by `win_front` on Windows, and by the debug hook)
pub fn focus_changed(app: &AppHandle, label: &str, focused: bool) {
    if focused {
        // First record the change the background has not seen yet as "copied while NexusVL was in the background", then mark it as foreground
        if let Some(n) = count_now() {
            GATE.lock().unwrap().observe(n, Instant::now(), false);
        }
        let mut f = FOCUSED.lock().unwrap();
        if !f.iter().any(|l| l == label) {
            f.push(label.to_string());
        }
    } else {
        // With content matching nobody watches in the background: look once at this moment of focus loss; a copy made inside NexusVL (still counted as foreground then) is recorded as our own and not asked about later
        if count().is_none() {
            if let Some(n) = count_now() {
                GATE.lock().unwrap().observe(n, Instant::now(), true);
            }
        }
        FOCUSED.lock().unwrap().retain(|l| l != label);
    }
    if focused && label == "main" && PAGE_READY.load(Ordering::SeqCst) {
        ask(app);
    }
}

/// Called once after the page starts listening for events: the focus the main window had when NexusVL just opened is asked about here
#[tauri::command]
pub fn clip_check(app: AppHandle) {
    PAGE_READY.store(true, Ordering::SeqCst);
    if FOCUSED.lock().unwrap().iter().any(|l| l == "main") {
        ask(&app);
    }
}

/// Ask once: if the clipboard changed within 1 minute (not copied inside NexusVL) and is now a video link, emit Event::Clipboard
fn ask(app: &AppHandle) {
    let Some(st) = app.try_state::<crate::App>() else { return };
    if !st.core.settings().clipboard {
        return;
    }
    let Some(n) = count_now() else { return };
    let ask = GATE.lock().unwrap().activate(n, Instant::now(), within());
    if ask == Ask::No {
        return;
    }
    let Some(url) = read_text().as_deref().and_then(is_media_link) else {
        tracing::info!("Clipboard prompt: something was copied within 1 minute, but the clipboard is not a video link; not asking");
        return;
    };
    if let Ask::Only(u) = &ask {
        if u.trim() != url {
            tracing::info!("Clipboard prompt: the link the extension recorded was later replaced by another copy; not asking");
            return;
        }
    }
    // Log only the site, not the whole link
    let site = url.split("://").nth(1).and_then(|r| r.split('/').next()).unwrap_or_default();
    tracing::info!("Clipboard prompt: asking whether to download ({site})");
    st.core.emit_clipboard(url);
}

/// The clipboard text: read once only when asking; the downloads page's "Paste" goes through here too. In a debug build with CAPTAE_TEST_CLIPBOARD set, read that file
pub fn read_text() -> Option<String> {
    #[cfg(debug_assertions)]
    if let Some(f) = fake() {
        return std::fs::read_to_string(f).ok();
    }
    use clipboard_rs::{Clipboard, ClipboardContext};
    ClipboardContext::new().ok()?.get_text().ok()
}

/// The system clipboard's change count (one per copy). None when unavailable (Linux cannot reach X11); then the background does not watch, see `count_now`
fn count() -> Option<isize> {
    #[cfg(debug_assertions)]
    if let Some(f) = fake() {
        // One file change counts as one copy: use the modification time (nanoseconds) as the change count
        return Some(
            std::fs::metadata(f)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos() as isize)
                .unwrap_or(0),
        );
    }
    system_count()
}

/// Used on focus changes and when asking: use the change count when present; otherwise read the clipboard once and match by content (None when unreadable, so skip this time)
fn count_now() -> Option<isize> {
    count().or_else(|| {
        use std::hash::{Hash, Hasher};
        let text = read_text()?;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        text.hash(&mut h);
        Some(h.finish() as isize)
    })
}

#[cfg(target_os = "macos")]
fn system_count() -> Option<isize> {
    Some(objc2::rc::autoreleasepool(|_| objc2_app_kit::NSPasteboard::generalPasteboard().changeCount()))
}

/// Windows: the clipboard sequence number, incremented each time someone puts something on the clipboard, without opening the clipboard
#[cfg(windows)]
fn system_count() -> Option<isize> {
    // SAFETY: no arguments, does not touch memory, only reads one system counter
    Some(unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() } as isize)
}

#[cfg(target_os = "linux")]
fn system_count() -> Option<isize> {
    x11::count()
}

/// Other systems (BSD and the like; not released): no change count, fall back to content matching
#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
fn system_count() -> Option<isize> {
    None
}

/// Linux: X11 has no clipboard change count, so count XFixes "clipboard changed owner" events ourselves. Only receive events, never read content.
/// On Wayland desktops (GNOME, KDE) something copied by a Wayland program also changes owner on the XWayland side (so X11 programs can paste it), so the events arrive too;
/// the clipboard-rs we use reads the clipboard through X11 anyway, so when X11 is unreachable neither works; then `count()` is None and it falls back to content matching
#[cfg(target_os = "linux")]
mod x11 {
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use x11rb::connection::Connection;
    use x11rb::protocol::xfixes::{self, ConnectionExt as _};
    use x11rb::protocol::xproto::ConnectionExt as _;
    use x11rb::protocol::Event;

    static COUNT: AtomicIsize = AtomicIsize::new(0);
    /// Receiving events: COUNT is trustworthy
    static WATCHING: AtomicBool = AtomicBool::new(false);

    pub fn count() -> Option<isize> {
        WATCHING.load(Ordering::SeqCst).then(|| COUNT.load(Ordering::SeqCst))
    }

    /// Connect and subscribe on the calling thread (a local socket, fast); the background thread only receives events:
    /// so the background's first look is already the change count, rather than matching by content first and then switching to the count, which would be read as a copy
    pub fn start() {
        match subscribe() {
            Ok(conn) => {
                WATCHING.store(true, Ordering::SeqCst);
                std::thread::spawn(move || {
                    loop {
                        match conn.wait_for_event() {
                            Ok(Event::XfixesSelectionNotify(_)) => {
                                COUNT.fetch_add(1, Ordering::SeqCst);
                            }
                            Ok(_) => {}
                            Err(err) => {
                                tracing::warn!("Clipboard prompt: the X11 connection dropped ({err}); switching to content matching on focus");
                                break;
                            }
                        }
                    }
                    WATCHING.store(false, Ordering::SeqCst);
                });
            }
            Err(err) => tracing::info!("Clipboard prompt: cannot receive X11 clipboard events ({err}); switching to content matching on focus"),
        }
    }

    fn subscribe() -> Result<x11rb::rust_connection::RustConnection, Box<dyn std::error::Error>> {
        let (conn, screen) = x11rb::connect(None)?;
        let root = conn.setup().roots.get(screen).ok_or("no screen")?.root;
        conn.xfixes_query_version(5, 0)?.reply()?;
        let clipboard = conn.intern_atom(false, b"CLIPBOARD")?.reply()?.atom;
        let mask = xfixes::SelectionEventMask::SET_SELECTION_OWNER
            | xfixes::SelectionEventMask::SELECTION_WINDOW_DESTROY
            | xfixes::SelectionEventMask::SELECTION_CLIENT_CLOSE;
        conn.xfixes_select_selection_input(root, clipboard, mask)?.check()?;
        Ok(conn)
    }
}

#[cfg(debug_assertions)]
fn fake() -> Option<std::path::PathBuf> {
    std::env::var_os("CAPTAE_TEST_CLIPBOARD").map(Into::into)
}

/// Test hook: write {"focus": true|false} to <data dir>/clip-test.json to treat it as the main window gaining / losing focus
#[cfg(debug_assertions)]
fn debug_hook(app: AppHandle, data: std::path::PathBuf) {
    let f = data.join("clip-test.json");
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_millis(200));
        let Ok(s) = std::fs::read_to_string(&f) else { continue };
        let _ = std::fs::remove_file(&f);
        let v: serde_json::Value = serde_json::from_str(&s).unwrap_or_default();
        if let Some(focus) = v["focus"].as_bool() {
            tracing::info!("Test hook clip-test.json: treating it as the main window {} focus", if focus { "gaining" } else { "losing" });
            focus_changed(&app, "main", focus);
        }
    });
}
