//! NexusVL's own updater (docs/DESIGN.md section 15). Updating the yt-dlp download engine is a separate matter, in the core library's updater.rs.
//!
//! It uses Tauri's official updater plugin (tauri-plugin-updater): query latest.json on the GitHub Release, verify the minisign signature, install by install type.
//! This module handles when to check, where a downloaded package is stored, when to install, and what the UI says:
//! - Check once 1 minute after launch, and every 24 hours while open; the settings can trigger a manual check at any time.
//! - With "Automatically update NexusVL" on: a new version is downloaded in the background (the plugin verifies the signature on completion), stored in `<data dir>/app-update/`,
//!   together with the raw latest.json (so it can install offline after NexusVL restarts). It installs on the next normal exit; clicking "Restart" installs it right away too.
//! - Before installing, the plugin re-verifies against the signature in latest.json (`Update::install`), and the version recorded in the signature must match the one latest.json states (`requireSignedVersion`).
//! - Cases where it cannot install (opened straight from a dmg, translocated by the system, the AppImage's folder is not writable, deb without pkexec, a program run directly in development,
//!   a release URL with a test data directory) do not download; the UI states the reason and offers "Go to the download page".
//! - After 3 consecutive failures for the same version it stops trying automatically and waits for the user to click.

use nexusvl_core::tr;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

/// Whether the update URL is the official one on GitHub (tauri.conf.json's plugins.updater.endpoints; test builds swap in a local http address).
/// A program run with a test data directory does not check the official URL, so a release build is not installed over a test build.
/// Only the prefix is checked here; the full official URL is not written into the program: the packaging checks on all three platforms search the binary for that string to confirm the built-in update URL is official;
/// this used to hold a constant with the full URL, which showed up in test builds too, so the check reported "it is the official URL" (Devin's Windows B1 / B2)
fn official_endpoint(u: &str) -> bool {
    u.starts_with("https://github.com/")
}
const DAY_MS: i64 = 24 * 3600 * 1000;
/// After this many consecutive failures for the same version, stop auto-downloading and stop auto-installing on exit
const MAX_FAILS: u32 = 3;

/// Stored in `<data dir>/app-update/state.json`
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Saved {
    last_check: Option<i64>,
    /// Last error: which step (check, download, install), and the reason
    error: Option<Problem>,
    /// How many consecutive failures per version
    fails: BTreeMap<String, u32>,
    /// The last run's version: this one being newer means it was just updated
    last_run: Option<String>,
    /// A downloaded, signature-verified update package
    ready: Option<Ready>,
}

/// An error during install
#[derive(Debug)]
enum InstallError {
    /// The user clicked "Cancel" in the system password prompt: do not install and do not count it as a failure for this version (only deb recognises it now, see deb::install)
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    Cancelled,
    Failed(String),
}

impl From<String> for InstallError {
    fn from(e: String) -> Self {
        InstallError::Failed(e)
    }
}

impl InstallError {
    fn text(&self) -> String {
        match self {
            InstallError::Cancelled => tr!("Password entry was canceled"),
            InstallError::Failed(e) => e.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Ready {
    version: String,
    /// The file name under `app-update/`
    file: String,
    /// The raw latest.json: `Updater::restore_update` rebuilds `Update` from it without a network call
    raw: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    /// check / download / install
    pub step: String,
    pub message: String,
    pub at: i64,
}

/// The status for the UI (`app_update_status`; emits a `{type: "app_update", status}` event whenever it changes)
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub current: String,
    /// idle / checking / downloading / ready / available / installing
    pub state: &'static str,
    /// The new version found
    pub latest: Option<String>,
    /// Download progress 0–1 (empty when the total size is unknown)
    pub progress: Option<f64>,
    pub last_check: Option<i64>,
    pub error: Option<Problem>,
    /// Why it cannot install: dmg / translocated / readonly / no_pkexec / unsupported / test; empty means it can
    pub blocked: Option<&'static str>,
    /// Install type: app / nsis / appimage / deb / unknown
    pub kind: &'static str,
    /// Which version it updated from (the first launch after updating); the UI shows a one-time notice from this
    pub updated_from: Option<String>,
    /// Whether a downloaded update will auto-install on a normal exit (deb and ones needing an admin password will not)
    pub install_on_quit: bool,
    /// Whether "Automatically update NexusVL" is on
    pub auto: bool,
}

pub struct AppUpdate {
    dir: PathBuf,
    data: PathBuf,
    busy: AtomicBool,
    inner: Mutex<Inner>,
}

struct Inner {
    saved: Saved,
    state: &'static str,
    latest: Option<String>,
    progress: Option<f64>,
    blocked: Option<&'static str>,
    kind: &'static str,
    updated_from: Option<String>,
    needs_auth: bool,
}

fn now_ms() -> i64 {
    nexusvl_core::util::now_ms()
}

fn current_version(app: &AppHandle) -> String {
    app.package_info().version.to_string()
}

/// Whether a is newer than b (x.y.z; unparsable parts count as 0)
fn newer(a: &str, b: &str) -> bool {
    nexusvl_core::updater::newer(a, b)
}

// ------------------------------------------------------------------ Install type, and whether it can install

/// How this program was installed (a marker Tauri writes into the binary at package time)
fn kind() -> &'static str {
    use tauri::utils::platform::bundle_type;
    use tauri::utils::config::BundleType;
    match bundle_type() {
        Some(BundleType::App) | Some(BundleType::Dmg) if cfg!(target_os = "macos") => "app",
        Some(BundleType::Nsis) => "nsis",
        Some(BundleType::AppImage) => "appimage",
        Some(BundleType::Deb) => "deb",
        _ => "unknown",
    }
}

/// What file name to store the update package under
fn file_name(kind: &str, version: &str) -> String {
    let ext = match kind {
        "app" => "app.tar.gz",
        "nsis" => "exe",
        "appimage" => "AppImage",
        "deb" => "deb",
        _ => "bin",
    };
    format!("NexusVL_{version}.{ext}")
}

/// Whether this folder is directly writable (create a temp file and delete it). Err tells a read-only filesystem (dmg) from a permission problem
fn writable(dir: &Path) -> Result<(), std::io::ErrorKind> {
    match tempfile::Builder::new().prefix(".nexusvl-update-probe").tempfile_in(dir) {
        Ok(_) => Ok(()),
        Err(e) => Err(e.kind()),
    }
}

/// macOS: whether the .app itself belongs to this account and is writable. Replacing the .app moves this directory to another parent (which modifies its ..), so the parent being writable is not enough.
/// When it was installed by another account (a different admin dragged it in) the plugin switches to the admin password prompt; at exit the main thread is already wrapping up and cannot show that prompt, so count it as "needs a password"
#[cfg(target_os = "macos")]
fn bundle_is_mine(bundle: &Path, parent: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    // A temp file created in the parent belongs to this process's effective user; compare its uid (no need to pull in libc)
    let Ok(probe) = tempfile::Builder::new().prefix(".nexusvl-update-probe").tempfile_in(parent) else { return false };
    let (Ok(me), Ok(b)) = (probe.as_file().metadata(), std::fs::symlink_metadata(bundle)) else { return false };
    b.uid() == me.uid() && b.mode() & 0o200 != 0
}

/// macOS: the .app the program is in (`.../NexusVL.app/Contents/MacOS/nexusvl-desktop`, two levels up)
#[cfg(target_os = "macos")]
fn app_bundle(exe: &Path) -> Option<PathBuf> {
    let b = exe.parent()?.parent()?.parent()?;
    (b.extension().is_some_and(|e| e == "app") && exe.parent()?.ends_with("Contents/MacOS")).then(|| b.to_path_buf())
}

/// Why it cannot install, and whether installing needs an admin password
fn blocked_reason(app: &AppHandle, kind: &'static str) -> (Option<&'static str>, bool) {
    // Test data directory + official URL: do not check (the test build has a different identifier, so installing would replace the test build with the release one). Test programs swap in a local address in the build config
    if std::env::var_os("CAPTAE_HOME").is_some() && endpoints(app).iter().any(|u| official_endpoint(u)) {
        return (Some("test"), false);
    }
    let Ok(exe) = std::env::current_exe() else { return (Some("unsupported"), false) };
    blocked_for(kind, &exe)
}

fn blocked_for(kind: &'static str, exe: &Path) -> (Option<&'static str>, bool) {
    match kind {
        #[cfg(target_os = "macos")]
        "app" => {
            // The system moves an app opened straight from the Downloads folder to a random read-only location to run it (App Translocation), so the original cannot be replaced
            if exe.to_string_lossy().contains("/AppTranslocation/") {
                return (Some("translocated"), false);
            }
            let Some(bundle) = app_bundle(exe) else { return (Some("unsupported"), false) };
            let Some(parent) = bundle.parent() else { return (Some("unsupported"), false) };
            match writable(parent) {
                Ok(()) => (None, !bundle_is_mine(&bundle, parent)),
                // Opened straight inside a dmg: the disk image is read-only
                Err(std::io::ErrorKind::ReadOnlyFilesystem) => (Some("dmg"), false),
                // The Applications folder is not writable (a non-admin account): the system shows the admin password prompt when installing
                Err(_) => (None, true),
            }
        }
        "appimage" => {
            // The AppImage runtime puts the .AppImage file's own location in APPIMAGE
            let file = std::env::var_os("APPIMAGE").map(PathBuf::from).unwrap_or_else(|| exe.to_path_buf());
            match file.parent().map(writable) {
                Some(Ok(())) => (None, false),
                _ => (Some("readonly"), false),
            }
        }
        "deb" => {
            // The plugin installs via pkexec (the system shows a password prompt); without pkexec it falls back to zenity / kdialog for a password and hands it to sudo
            if ["pkexec", "zenity", "kdialog"].iter().any(|p| nexusvl_core::tools::which(p).is_some()) {
                (None, true)
            } else {
                (Some("no_pkexec"), false)
            }
        }
        "nsis" => (None, false),
        _ => (Some("unsupported"), false),
    }
}

/// The update URL written in tauri.conf.json
fn endpoints(app: &AppHandle) -> Vec<String> {
    app.config()
        .plugins
        .0
        .get("updater")
        .and_then(|u| u.get("endpoints"))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default()
}

// ------------------------------------------------------------------ State

impl AppUpdate {
    fn save(&self, s: &Saved) {
        let _ = std::fs::create_dir_all(&self.dir);
        let tmp = self.dir.join("state.json.tmp");
        if std::fs::write(&tmp, serde_json::to_vec_pretty(s).unwrap_or_default()).is_ok() {
            let _ = std::fs::rename(&tmp, self.dir.join("state.json"));
        }
    }

    /// This is the first launch right after an update (the last run's version is older than this one)
    pub fn just_updated(&self) -> bool {
        self.inner.lock().unwrap().updated_from.is_some()
    }

    fn auto(&self) -> bool {
        nexusvl_core::Settings::load(&self.data.join("settings.json")).app_auto_update
    }

    pub fn status(&self, app: &AppHandle) -> Status {
        let auto = self.auto();
        let i = self.inner.lock().unwrap();
        Status {
            current: current_version(app),
            state: i.state,
            latest: i.latest.clone(),
            progress: i.progress,
            last_check: i.saved.last_check,
            error: i.saved.error.clone(),
            blocked: i.blocked,
            kind: i.kind,
            updated_from: i.updated_from.clone(),
            install_on_quit: i.kind != "deb" && !i.needs_auth,
            auto,
        }
    }

    fn emit(&self, app: &AppHandle) {
        let _ = app.emit("nexusvl://event", json!({"type": "app_update", "status": self.status(app)}));
    }

    fn set_state(&self, app: &AppHandle, state: &'static str) {
        self.inner.lock().unwrap().state = state;
        self.emit(app);
    }

    /// Record an error; the state before this step (ready / available / idle) is decided by the caller
    fn fail(&self, app: &AppHandle, step: &str, version: Option<&str>, err: &str, state: &'static str) {
        tracing::warn!("NexusVL update: {step} failed: {err}");
        let mut i = self.inner.lock().unwrap();
        i.saved.error = Some(Problem { step: step.into(), message: err.into(), at: now_ms() });
        if let Some(v) = version {
            *i.saved.fails.entry(v.to_string()).or_default() += 1;
        }
        i.state = state;
        i.progress = None;
        let s = i.saved.clone();
        drop(i);
        self.save(&s);
        self.emit(app);
    }

    fn fails(&self, version: &str) -> u32 {
        self.inner.lock().unwrap().saved.fails.get(version).copied().unwrap_or(0)
    }

    fn ready_path(&self) -> Option<(Ready, PathBuf)> {
        let r = self.inner.lock().unwrap().saved.ready.clone()?;
        let p = self.dir.join(&r.file);
        p.is_file().then_some((r, p))
    }

    /// Delete the downloaded update package (installed, outdated, or bad signature)
    fn drop_ready(&self) {
        let mut i = self.inner.lock().unwrap();
        if let Some(r) = i.saved.ready.take() {
            let _ = std::fs::remove_file(self.dir.join(&r.file));
        }
        let s = i.saved.clone();
        drop(i);
        self.save(&s);
    }
}

/// Called at startup: read the records, work out whether it can install, record this run's version, and start the periodic check
pub fn init(app: &AppHandle, data: &Path) {
    let dir = data.join("app-update");
    let mut saved: Saved = std::fs::read(dir.join("state.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let cur = current_version(app);
    // The last run's version is older than this one: just updated (the UI shows a one-time "Updated to x.y.z"); clear the failure and error records
    let updated_from = saved.last_run.clone().filter(|v| newer(&cur, v));
    if updated_from.is_some() {
        saved.fails.clear();
        saved.error = None;
        tracing::info!("NexusVL updated from {} to {cur}", updated_from.as_deref().unwrap_or(""));
    }
    saved.last_run = Some(cur.clone());
    // Tasks held before installing an update via "Restart" (the core's hold_for_update marks them in queue.json): resume only if the update really happened;
    // if it did not install or the version is unchanged, treat it as an ordinary relaunch, drop the marks, and leave them paused
    if let Some(a) = app.try_state::<crate::App>() {
        let resumed = a.core.release_held(updated_from.is_some());
        if !resumed.is_empty() {
            tracing::info!("NexusVL update: resuming {} tasks that were downloading before the update", resumed.len());
        }
    }
    // The downloaded package is no longer newer than the current version (it installed, or the user installed a new one): delete it
    if saved.ready.as_ref().is_some_and(|r| !newer(&r.version, &cur) || !dir.join(&r.file).is_file()) {
        if let Some(r) = saved.ready.take() {
            let _ = std::fs::remove_file(dir.join(&r.file));
        }
    }
    // Delete any other files left behind (partial downloads, old versions' packages)
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let keep = name == "state.json" || saved.ready.as_ref().is_some_and(|r| r.file == name);
            if !keep {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    saved.fails.retain(|v, _| newer(v, &cur));
    let kind = kind();
    let (blocked, needs_auth) = blocked_reason(app, kind);
    let state = if saved.ready.is_some() { "ready" } else { "idle" };
    let latest = saved.ready.as_ref().map(|r| r.version.clone());
    let me = AppUpdate {
        dir,
        data: data.to_path_buf(),
        busy: AtomicBool::new(false),
        inner: Mutex::new(Inner { saved: saved.clone(), state, latest, progress: None, blocked, kind, updated_from, needs_auth }),
    };
    me.save(&saved);
    tracing::info!("NexusVL update: install type {kind}, {}", blocked.map(|b| format!("cannot install ({b})")).unwrap_or_else(|| "can update automatically".into()));
    app.manage(me);
    let h = app.clone();
    tauri::async_runtime::spawn(async move { daily(h).await });
}

/// Check once 1 minute after launch, then every 10 minutes see whether 24 hours have passed since the last check (so it catches up after the computer wakes from sleep)
async fn daily(app: AppHandle) {
    let mut first = Duration::from_secs(60);
    // Debug builds never hit the production update endpoint on their own: the release repo
    // behind it does not serve dev builds, so every launch just logs "endpoint did not respond
    // with a successful status code". Run the check only when explicitly testing, via
    // CAPTAE_TEST_UPDATE_DELAY (seconds). Manual "Check for updates" still works in debug.
    #[cfg(debug_assertions)]
    {
        match std::env::var("CAPTAE_TEST_UPDATE_DELAY").ok().and_then(|v| v.parse().ok()) {
            Some(s) => first = Duration::from_secs(s),
            None => return,
        }
    }
    tokio::time::sleep(first).await;
    let mut initial = true;
    loop {
        let Some(u) = app.try_state::<AppUpdate>() else { return };
        let due = initial || u.inner.lock().unwrap().saved.last_check.map(|t| now_ms() - t >= DAY_MS).unwrap_or(true);
        let test = u.inner.lock().unwrap().blocked == Some("test");
        if due && !test {
            check(&app).await;
        }
        initial = false;
        tokio::time::sleep(Duration::from_secs(600)).await;
    }
}

/// Build an updater that goes through NexusVL's proxy settings
fn updater(app: &AppHandle, data: &Path) -> Result<tauri_plugin_updater::Updater, String> {
    let s = nexusvl_core::Settings::load(&data.join("settings.json"));
    let eff = nexusvl_core::net::effective(&s);
    let mut b = app.updater_builder().timeout(Duration::from_secs(30));
    if !eff.unknown {
        // Configure the proxy ourselves, including "hosts that bypass the proxy" (the plugin's .proxy() uses Proxy::all, which ignores exceptions): the plugin clears it with no_proxy(), then configure_client adds ours.
        // When the system proxy cannot be read (eff.unknown), set nothing and let the plugin read the system settings itself
        b = b.no_proxy();
        if eff.active() {
            b = b.configure_client(move |c| with_proxy(c, &eff));
        }
    }
    #[cfg(windows)]
    {
        // Windows: the plugin ends the process before running the installer, cleaning up like a normal exit (delete control.json, end yt-dlp, etc.)
        let h = app.clone();
        b = b.on_before_exit(move || crate::cleanup_on_exit(&h));
    }
    b.build().map_err(|e| e.to_string())
}

/// Add the proxy to the plugin's HTTP client per NexusVL's proxy settings (as net::build_with does; the plugin uses reqwest 0.13)
fn with_proxy(mut c: reqwest13::ClientBuilder, eff: &nexusvl_core::net::Effective) -> reqwest13::ClientBuilder {
    let np = || reqwest13::NoProxy::from_string(&eff.no_proxy_list());
    if let Some(Ok(p)) = eff.http.as_deref().map(reqwest13::Proxy::http) {
        c = c.proxy(p.no_proxy(np()));
    }
    if let Some(Ok(p)) = eff.https.as_deref().map(reqwest13::Proxy::https) {
        c = c.proxy(p.no_proxy(np()));
    }
    c
}

/// Check once (both the periodic check and "Check for updates" go here): when there is a new version, decide whether to download by the "Automatically update NexusVL" switch; when off, only report it
pub async fn check(app: &AppHandle) -> Status {
    let Some(u) = app.try_state::<AppUpdate>() else { return unavailable(app) };
    if u.inner.lock().unwrap().blocked == Some("test") {
        return u.status(app);
    }
    if u.busy.swap(true, Ordering::SeqCst) {
        return u.status(app);
    }
    let before = u.inner.lock().unwrap().state;
    // Do nothing while installing
    if before == "installing" {
        u.busy.store(false, Ordering::SeqCst);
        return u.status(app);
    }
    u.set_state(app, "checking");
    let res = match updater(app, &u.data) {
        Ok(up) => up.check().await.map_err(|e| e.to_string()),
        Err(e) => Err(e),
    };
    {
        let mut i = u.inner.lock().unwrap();
        i.saved.last_check = Some(now_ms());
        let s = i.saved.clone();
        drop(i);
        u.save(&s);
    }
    let next = match res {
        Err(e) => {
            // A failed check does not count as a failure for this version; an already-downloaded one still waits to install
            let back = if u.ready_path().is_some() { "ready" } else if before == "available" { "available" } else { "idle" };
            u.fail(app, "check", None, &e, back);
            u.busy.store(false, Ordering::SeqCst);
            return u.status(app);
        }
        Ok(None) => {
            tracing::info!("NexusVL update: already up to date");
            let mut i = u.inner.lock().unwrap();
            i.latest = None;
            // The check succeeded: stop showing the previous check error (keep download and install errors)
            if i.saved.error.as_ref().is_some_and(|p| p.step == "check") {
                i.saved.error = None;
            }
            let s = i.saved.clone();
            drop(i);
            u.save(&s);
            u.drop_ready();
            "idle"
        }
        Ok(Some(up)) => {
            let v = up.version.clone();
            tracing::info!("NexusVL update: new version {v}");
            {
                let mut i = u.inner.lock().unwrap();
                i.latest = Some(v.clone());
                if i.saved.error.as_ref().is_some_and(|p| p.step == "check") {
                    i.saved.error = None;
                }
                let s = i.saved.clone();
                drop(i);
                u.save(&s);
            }
            // The same version is already downloaded: verify it is still intact and there is no need to download again
            if let Some((r, p)) = u.ready_path() {
                if r.version == v && std::fs::read(&p).ok().is_some_and(|b| up.verify(&b).is_ok()) {
                    u.busy.store(false, Ordering::SeqCst);
                    u.set_state(app, "ready");
                    return u.status(app);
                }
                u.drop_ready();
            }
            let blocked = u.inner.lock().unwrap().blocked.is_some();
            let auto = u.auto() && u.fails(&v) < MAX_FAILS;
            if !blocked && auto {
                u.busy.store(false, Ordering::SeqCst);
                return download_update(app, up).await;
            }
            "available"
        }
    };
    u.busy.store(false, Ordering::SeqCst);
    u.set_state(app, next);
    u.status(app)
}

fn unavailable(app: &AppHandle) -> Status {
    Status {
        current: current_version(app),
        state: "idle",
        latest: None,
        progress: None,
        last_check: None,
        error: None,
        blocked: Some("unsupported"),
        kind: "unknown",
        updated_from: None,
        install_on_quit: false,
        auto: false,
    }
}

/// The user clicked "Download and update": check once and download (ignoring the auto-update switch and failure count)
pub async fn download(app: &AppHandle) -> Result<Status, String> {
    let Some(u) = app.try_state::<AppUpdate>() else { return Err(tr!("This copy of NexusVL can't update itself")) };
    if let Some(b) = u.inner.lock().unwrap().blocked {
        return Err(blocked_text(b));
    }
    if u.busy.swap(true, Ordering::SeqCst) {
        return Ok(u.status(app));
    }
    u.set_state(app, "checking");
    let res = match updater(app, &u.data) {
        Ok(up) => up.check().await.map_err(|e| e.to_string()),
        Err(e) => Err(e),
    };
    u.busy.store(false, Ordering::SeqCst);
    match res {
        Ok(Some(up)) => {
            if let Some((r, p)) = u.ready_path() {
                if r.version == up.version && std::fs::read(&p).ok().is_some_and(|b| up.verify(&b).is_ok()) {
                    u.set_state(app, "ready");
                    return Ok(u.status(app));
                }
                u.drop_ready();
            }
            Ok(download_update(app, up).await)
        }
        Ok(None) => {
            u.inner.lock().unwrap().latest = None;
            u.set_state(app, "idle");
            Ok(u.status(app))
        }
        Err(e) => {
            u.fail(app, "check", None, &e, "available");
            Err(e)
        }
    }
}

/// Download, verify the signature (the plugin verifies on completion), and store in app-update/
async fn download_update(app: &AppHandle, up: Update) -> Status {
    let Some(u) = app.try_state::<AppUpdate>() else { return unavailable(app) };
    if u.busy.swap(true, Ordering::SeqCst) {
        return u.status(app);
    }
    let v = up.version.clone();
    {
        let mut i = u.inner.lock().unwrap();
        i.state = "downloading";
        i.progress = Some(0.0);
        i.latest = Some(v.clone());
    }
    u.emit(app);
    let mut got: u64 = 0;
    let mut last_emit = std::time::Instant::now();
    let h = app.clone();
    let res = up
        .download(
            |n, total| {
                got += n as u64;
                let Some(u) = h.try_state::<AppUpdate>() else { return };
                let p = total.filter(|t| *t > 0).map(|t| (got as f64 / t as f64).min(1.0));
                u.inner.lock().unwrap().progress = p;
                // Emit progress at most every 250 ms
                if last_emit.elapsed() >= Duration::from_millis(250) {
                    last_emit = std::time::Instant::now();
                    u.emit(&h);
                }
            },
            || {},
        )
        .await;
    match res {
        Err(e) => u.fail(app, "download", Some(&v), &e.to_string(), "available"),
        Ok(bytes) => {
            let kind = u.inner.lock().unwrap().kind;
            let name = file_name(kind, &v);
            let _ = std::fs::create_dir_all(&u.dir);
            let tmp = u.dir.join(format!("{name}.part"));
            match std::fs::write(&tmp, &bytes).and_then(|_| std::fs::rename(&tmp, u.dir.join(&name))) {
                Err(e) => {
                    let _ = std::fs::remove_file(&tmp);
                    u.fail(app, "download", Some(&v), &e.to_string(), "available");
                }
                Ok(()) => {
                    tracing::info!("NexusVL update: {v} downloaded ({} MB) and signature verified", bytes.len() / 1_000_000);
                    let mut i = u.inner.lock().unwrap();
                    i.saved.ready = Some(Ready { version: v.clone(), file: name, raw: up.raw_json.clone() });
                    // Download succeeded: stop showing earlier check and download errors (keep the install error; the next exit will try again)
                    if i.saved.error.as_ref().is_some_and(|p| p.step != "install") {
                        i.saved.error = None;
                    }
                    i.state = "ready";
                    i.progress = None;
                    let s = i.saved.clone();
                    drop(i);
                    u.save(&s);
                    u.emit(app);
                }
            }
        }
    }
    u.busy.store(false, Ordering::SeqCst);
    u.status(app)
}

/// Install the downloaded update package. `restart`: relaunch after installing ("Restart" was clicked); false: install on a normal exit without relaunching.
/// On Windows the plugin ends the process right after running the installer (cleanup was done beforehand by on_before_exit), so this function does not return
fn install(app: &AppHandle, restart: bool) -> Result<String, InstallError> {
    let u = app.try_state::<AppUpdate>().ok_or_else(|| tr!("This copy of NexusVL can't update itself"))?;
    let (r, path) = u.ready_path().ok_or_else(|| tr!("No update has been downloaded yet"))?;
    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
    let up = updater(app, &u.data)?.restore_update(r.raw.clone()).map_err(|e| e.to_string())?.ok_or_else(|| tr!("The downloaded version isn't newer than this one"))?;
    #[cfg(windows)]
    let up = up.restart_after_install(restart);
    #[cfg(not(windows))]
    let _ = restart;
    // Bad signature: the package is corrupt or was swapped; delete it and download again next time
    if let Err(e) = up.verify(&bytes) {
        u.drop_ready();
        return Err(e.to_string().into());
    }
    tracing::info!("NexusVL update: installing {}", r.version);
    // deb installs itself (if the user cancels the password prompt, it does not install; see deb::install); the rest go to the plugin (which verifies the signature again before installing)
    #[cfg(target_os = "linux")]
    let own = u.inner.lock().unwrap().kind == "deb";
    #[cfg(not(target_os = "linux"))]
    let own = false;
    if own {
        #[cfg(target_os = "linux")]
        deb::install(&bytes)?;
    } else {
        up.install(&bytes).map_err(|e| e.to_string())?;
    }
    // Installed: delete the package and stop reporting "downloaded" (this run is still the old version; a relaunch is the new one)
    u.drop_ready();
    Ok(r.version)
}

/// "Restart": install the downloaded new version, then relaunch NexusVL
pub async fn restart(app: &AppHandle) -> Result<(), String> {
    let u = app.try_state::<AppUpdate>().ok_or_else(|| tr!("This copy of NexusVL can't update itself"))?;
    if u.busy.swap(true, Ordering::SeqCst) {
        return Err(tr!("Checking for or downloading an update. Try again in a moment"));
    }
    let version = u.ready_path().map(|(r, _)| r.version);
    // Before installing, stop the downloading and queued tasks, mark them "paused" and mark them in queue.json, so they resume after the new version opens (the core's hold_for_update; init resumes them).
    // On Windows the plugin ends the process right after running the installer, with no "after install"; without stopping them first, the plugin ending aria2c during cleanup would be recorded as a download failure (Devin's Windows U4)
    if let Some(a) = app.try_state::<crate::App>() {
        let n = a.core.hold_for_update();
        if n > 0 {
            tracing::info!("NexusVL update: pausing {n} tasks to resume after the new version opens");
        }
    }
    u.set_state(app, "installing");
    let h = app.clone();
    // When macOS needs an admin password, the plugin has the main thread show the system prompt, so the main thread must not be occupied here
    let res = tauri::async_runtime::spawn_blocking(move || install(&h, true)).await.map_err(|e| InstallError::Failed(e.to_string())).and_then(|r| r);
    match res {
        Ok(v) => {
            tracing::info!("NexusVL update: {v} installed, relaunching");
            // Test data directory: relaunch ourselves with CAPTAE_HOME and friends (see relaunch_after_exit)
            #[cfg(unix)]
            if std::env::var_os("CAPTAE_HOME").is_some() {
                // Linux AppImage: what must be relaunched is the .AppImage file itself (current_exe is in a temp mount point that changes every launch)
                let exe = match std::env::var_os("APPIMAGE").map(PathBuf::from).filter(|p| p.is_file()) {
                    Some(p) => p,
                    None => std::env::current_exe().map_err(|e| e.to_string())?,
                };
                let mut cmd = vec![exe.into_os_string()];
                cmd.extend(std::env::args_os().skip(1));
                tracing::info!("Test data directory: relaunching ourselves (with the environment variables)");
                return relaunch_after_exit(app, &u.data, cmd);
            }
            // macOS: open through LaunchServices, to the front (see relaunch_after_exit)
            #[cfg(target_os = "macos")]
            if let Some(bundle) = std::env::current_exe().ok().as_deref().and_then(app_bundle) {
                let mut cmd = vec!["/usr/bin/open".into(), "-n".into(), bundle.into_os_string()];
                let args: Vec<_> = std::env::args_os().skip(1).collect();
                if !args.is_empty() {
                    cmd.push("--args".into());
                    cmd.extend(args);
                }
                return relaunch_after_exit(app, &u.data, cmd);
            }
            app.restart();
        }
        Err(e) => {
            // Install failed: the paused tasks resume downloading in this process
            if let Some(a) = app.try_state::<crate::App>() {
                a.core.release_held(true);
            }
            let back = if u.ready_path().is_some() { "ready" } else { "available" };
            // The user cancelled the password prompt: not counted as a failure for this version (does not affect auto-download); the settings still say "Last install failed: password entry was canceled"
            let counted = if matches!(e, InstallError::Cancelled) { None } else { version.as_deref() };
            let msg = e.text();
            u.fail(app, "install", counted, &msg, back);
            u.busy.store(false, Ordering::SeqCst);
            Err(msg)
        }
    }
}

/// Relaunch ourselves after installing instead of using Tauri's `restart`: hand off to a sh that waits for this PID to disappear, then execs `cmd` (while the single-instance plugin's lock is still held, a new process hands itself to this one and exits),
/// with error output going to `<data dir>/relaunch.log`. Two cases:
/// - CAPTAE_HOME set (test data directory): run the program directly with the environment and arguments unchanged. Tauri's restart reopens through LaunchServices on macOS, and
///   the new process does not get CAPTAE_HOME, so the test build would read and write the release data directory and change the browser extension host registration (docs/DESIGN.md section 11).
/// - macOS release build: `open -n NexusVL.app`. Tauri's restart uses `open -n -g` (-g: not to the front), so the new window appears behind Finder;
///   the new process cannot grab the foreground itself either (since macOS 14 `activateIgnoringOtherApps` can no longer grab it from another program; Devin's macOS M2).
///   Without -g, LaunchServices opens it and brings it to the front, the same as double-clicking in Finder
#[cfg(unix)]
fn relaunch_after_exit(app: &AppHandle, data: &Path, cmd: Vec<std::ffi::OsString>) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    let log = std::fs::File::create(data.join("relaunch.log")).map(Stdio::from).unwrap_or_else(|_| Stdio::null());
    Command::new("/bin/sh")
        .arg("-c")
        .arg(r#"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done; shift; exec "$@""#)
        .arg("sh")
        .arg(std::process::id().to_string())
        .args(&cmd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log)
        .process_group(0)
        .spawn()
        .map_err(|e| e.to_string())?;
    tracing::info!("NexusVL update: relaunching after exit: {}", cmd.iter().map(|s| s.to_string_lossy()).collect::<Vec<_>>().join(" "));
    app.exit(0);
    Ok(())
}

/// Linux deb: installed by us via pkexec, not handed to the updater plugin. After pkexec fails (including the user clicking "Cancel" in the system authentication window),
/// the plugin would still show a zenity / kdialog password prompt, and cancelling that too would run `sudo dpkg -i` directly: on a machine where sudo needs no password, the user cancelling would still install it (Devin's Linux D4).
/// Here a user cancel means no install, NexusVL stays open, and the settings say "Last install failed: password entry was canceled".
/// - pkexec: the system authentication window (polkit). Exit code 126 means the user closed the authentication window; 127 means authentication could not happen (no running authentication agent, common on minimal desktops and remote desktops;
///   or the wrong-password tries are used up); then it falls back to zenity / kdialog for a password and hands it to `sudo -S`.
/// - Cancelling zenity / kdialog (exit code 1) also means no install; if neither is present or neither can show, it counts as a failure. It never falls back to a password-less sudo
#[cfg(target_os = "linux")]
mod deb {
    use super::InstallError;
    use nexusvl_core::tr;
    use std::process::{Command, Output, Stdio};

    pub fn install(bytes: &[u8]) -> Result<(), InstallError> {
        let dir = tempfile::Builder::new().prefix("nexusvl-update").tempdir().map_err(|e| e.to_string())?;
        let pkg = dir.path().join("NexusVL.deb");
        std::fs::write(&pkg, bytes).map_err(|e| e.to_string())?;
        let mut why = None;
        if nexusvl_core::tools::which("pkexec").is_some() {
            match Command::new("pkexec").arg("dpkg").arg("-i").arg(&pkg).stdin(Stdio::null()).output() {
                Ok(o) if o.status.success() => return Ok(()),
                Ok(o) if o.status.code() == Some(126) => return Err(InstallError::Cancelled),
                Ok(o) if o.status.code() == Some(127) => {
                    tracing::info!("NexusVL update: pkexec could not authenticate ({}); using a password prompt instead", tail(&o));
                    why = Some(tail(&o));
                }
                // Authentication succeeded but dpkg itself failed
                Ok(o) => return Err(InstallError::Failed(tail(&o))),
                Err(e) => tracing::warn!("NexusVL update: pkexec did not run: {e}"),
            }
        }
        let password = match ask_password() {
            Ask::Password(p) => p,
            Ask::Cancelled => return Err(InstallError::Cancelled),
            Ask::Unavailable => return Err(InstallError::Failed(why.unwrap_or_else(|| tr!("Couldn't open a password prompt")))),
        };
        let mut child = Command::new("sudo")
            .args(["-S", "-p", "", "dpkg", "-i"])
            .arg(&pkg)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        if let Some(mut stdin) = child.stdin.take() {
            use std::io::Write;
            let _ = writeln!(stdin, "{password}");
        }
        let o = child.wait_with_output().map_err(|e| e.to_string())?;
        if o.status.success() {
            Ok(())
        } else {
            Err(InstallError::Failed(tail(&o)))
        }
    }

    enum Ask {
        Password(String),
        Cancelled,
        Unavailable,
    }

    /// zenity, and kdialog if absent. Cancel (exit code 1) counts as cancelled; not installed or unable to show (no GUI etc.) moves on to the next
    fn ask_password() -> Ask {
        let text = tr!("Enter your password to install the NexusVL update");
        let tries: [(&str, Vec<String>); 2] = [
            ("zenity", vec!["--password".into(), format!("--title={text}")]),
            ("kdialog", vec!["--title".into(), "NexusVL".into(), "--password".into(), text.clone()]),
        ];
        for (prog, args) in tries {
            if nexusvl_core::tools::which(prog).is_none() {
                continue;
            }
            match Command::new(prog).args(&args).stdin(Stdio::null()).stderr(Stdio::null()).output() {
                Ok(o) if o.status.success() => {
                    let p = String::from_utf8_lossy(&o.stdout);
                    return Ask::Password(p.trim_end_matches(['\r', '\n']).to_string());
                }
                Ok(o) if o.status.code() == Some(1) => return Ask::Cancelled,
                _ => continue,
            }
        }
        Ask::Unavailable
    }

    /// The user-facing error text: the last few lines of stderr (or stdout if empty), or the exit code if neither
    fn tail(o: &Output) -> String {
        let pick = if o.stderr.iter().any(|b| !b.is_ascii_whitespace()) { &o.stderr } else { &o.stdout };
        let s = String::from_utf8_lossy(pick);
        let lines: Vec<&str> = s.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        let t = lines[lines.len().saturating_sub(3)..].join(" / ");
        if t.is_empty() {
            format!("exit {}", o.status.code().unwrap_or(-1))
        } else {
            t.chars().take(400).collect()
        }
    }

    /// Run several cases with fake pkexec / zenity / kdialog / sudo (in a temp directory with PATH pointing only at it), checking that cancelling means no install and never falls back to a password-less sudo.
    /// On a real machine pkexec's authentication window needs a polkit agent and a login session, which cannot come up on Devin's VM (so D4b cannot be done); here we test by pkexec's exit-code convention (126 authentication window closed, 127 could not authenticate)
    #[cfg(test)]
    mod tests {
        use super::*;
        use std::path::Path;

        /// A fake program: record its own name and arguments (plus stdin, the password for sudo) in calls.log, then exit per `body`
        fn fake(dir: &Path, name: &str, body: &str) {
            let p = dir.join(name);
            let log = dir.join("calls.log");
            // The body uses $L to refer to calls.log. Write it in a child process (as the core's testkit::write_script does): tests run multithreaded,
            // and if this process holds a write handle while another thread happens to start a child process, running this script fails with Text file busy (ETXTBSY)
            let body = format!("#!/bin/sh\nL='{}'\nprintf '%s %s\\n' {name} \"$*\" >> \"$L\"\n{body}\n", log.display());
            let mut c = std::process::Command::new("sh")
                .arg("-c")
                .arg("cat > \"$1\" && chmod 755 \"$1\"")
                .arg("sh")
                .arg(&p)
                .stdin(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            std::io::Write::write_all(&mut c.stdin.take().unwrap(), body.as_bytes()).unwrap();
            assert!(c.wait().unwrap().success(), "cannot write {}", p.display());
        }

        /// PATH is shared across the whole process: run tests one at a time
        static PATH_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

        fn run(progs: &[(&str, &str)]) -> (Result<(), InstallError>, String) {
            let _g = PATH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let dir = tempfile::tempdir().unwrap();
            for (n, b) in progs {
                fake(dir.path(), n, b);
            }
            let old = std::env::var_os("PATH");
            std::env::set_var("PATH", dir.path());
            let r = install(b"!<arch>\ndebian-binary");
            match old {
                Some(p) => std::env::set_var("PATH", p),
                None => std::env::remove_var("PATH"),
            }
            (r, std::fs::read_to_string(dir.path().join("calls.log")).unwrap_or_default())
        }

        #[test]
        fn cancel_never_installs() {
            // The system authentication window was cancelled (126): no further prompts, no install
            let (r, calls) = run(&[("pkexec", "exit 126"), ("kdialog", "echo pw"), ("sudo", "exit 0")]);
            assert!(matches!(r, Err(InstallError::Cancelled)), "{r:?}");
            assert!(calls.starts_with("pkexec dpkg -i ") && !calls.contains("kdialog") && !calls.contains("sudo"), "{calls}");

            // Could not authenticate (127, no agent) -> kdialog cancelled (1): no install, no sudo (the plugin used to then run `sudo dpkg -i`, installing anyway when sudo needs no password)
            let (r, calls) = run(&[("pkexec", "echo 'Error creating textual authentication agent' >&2; exit 127"), ("kdialog", "exit 1"), ("sudo", "exit 0")]);
            assert!(matches!(r, Err(InstallError::Cancelled)), "{r:?}");
            assert!(calls.contains("kdialog") && !calls.contains("sudo"), "{calls}");

            // No pkexec, zenity cancelled
            let (r, calls) = run(&[("zenity", "exit 1"), ("kdialog", "echo pw"), ("sudo", "exit 0")]);
            assert!(matches!(r, Err(InstallError::Cancelled)), "{r:?}");
            assert!(calls.contains("zenity") && !calls.contains("kdialog") && !calls.contains("sudo"), "{calls}");

            // After 127 no password prompt can show: counts as a failure, and no fallback to sudo
            let (r, calls) = run(&[("pkexec", "echo 'No session for pid' >&2; exit 127"), ("sudo", "exit 0")]);
            assert!(matches!(&r, Err(InstallError::Failed(e)) if e.contains("No session")), "{r:?}");
            assert!(!calls.contains("sudo"), "{calls}");
        }

        #[test]
        fn installs_with_password() {
            // pkexec authenticated and installed
            let (r, calls) = run(&[("pkexec", "exit 0"), ("kdialog", "echo pw")]);
            assert!(r.is_ok(), "{r:?}");
            assert!(!calls.contains("kdialog"), "{calls}");

            // Authenticated but dpkg itself failed: failure, carrying dpkg's message
            let (r, _) = run(&[("pkexec", "echo 'dpkg: error processing archive' >&2; exit 1")]);
            assert!(matches!(&r, Err(InstallError::Failed(e)) if e.contains("dpkg: error")), "{r:?}");

            // 127 -> kdialog entered a password -> sudo -S reads the password from stdin
            let (r, calls) = run(&[("pkexec", "exit 127"), ("kdialog", "echo 'p w'"), ("sudo", "read pw; printf 'stdin %s\\n' \"$pw\" >> \"$L\"")]);
            assert!(r.is_ok(), "{r:?}");
            assert!(calls.contains("sudo -S -p  dpkg -i ") && calls.contains("stdin p w"), "{calls}");

            // Wrong password (sudo failed): failure
            let (r, _) = run(&[("pkexec", "exit 127"), ("zenity", "echo bad"), ("sudo", "echo 'Sorry, try again.' >&2; exit 1")]);
            assert!(matches!(&r, Err(InstallError::Failed(e)) if e.contains("Sorry")), "{r:?}");
        }
    }
}

/// On a normal exit (`RunEvent::Exit`, already cleaned up): install if a new version is downloaded, auto-update is on, no password is needed, and it is not shutdown (no relaunch after installing)
pub fn on_exit(app: &AppHandle, quitting_on_signal: bool) {
    let Some(u) = app.try_state::<AppUpdate>() else { return };
    let st = u.status(app);
    if st.state != "ready" || !st.auto || !st.install_on_quit || st.blocked.is_some() || quitting_on_signal || shutting_down() {
        return;
    }
    let Some(v) = st.latest.clone() else { return };
    if u.fails(&v) >= MAX_FAILS || u.busy.swap(true, Ordering::SeqCst) {
        return;
    }
    match install(app, false) {
        Ok(v) => tracing::info!("NexusVL update: installed {v} on exit; the next launch is the new version"),
        Err(e) => {
            // Do not emit events during the exit path (the window is gone); just record it so the settings show it next launch
            let e = e.text();
            tracing::warn!("NexusVL update: could not install on exit: {e}");
            let mut i = u.inner.lock().unwrap();
            i.saved.error = Some(Problem { step: "install".into(), message: e, at: now_ms() });
            *i.saved.fails.entry(v).or_default() += 1;
            let s = i.saved.clone();
            drop(i);
            u.save(&s);
        }
    }
}

/// Windows is shutting down or signing out: do not run the installer then
fn shutting_down() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SHUTTINGDOWN};
        return GetSystemMetrics(SM_SHUTTINGDOWN) != 0;
    }
    #[allow(unreachable_code)]
    false
}

/// The reason it cannot install, phrased for the user
pub fn blocked_text(b: &str) -> String {
    match b {
        "dmg" => tr!("NexusVL can't update itself while it runs from the disk image. Drag it to the “Applications” folder first"),
        "translocated" => tr!("Drag NexusVL to the “Applications” folder and open it from there to get automatic updates"),
        "readonly" => tr!("NexusVL can't update itself because its folder isn't writable"),
        "no_pkexec" => tr!("NexusVL can't update itself because pkexec, which asks for your password, isn't installed"),
        "test" => tr!("No automatic updates with a test data folder"),
        _ => tr!("This copy of NexusVL can't update itself"),
    }
}

// ------------------------------------------------------------------ Commands the page calls

#[tauri::command]
pub fn app_update_status(app: AppHandle) -> Result<Status, String> {
    Ok(match app.try_state::<AppUpdate>() {
        Some(u) => u.status(&app),
        None => unavailable(&app),
    })
}

/// "Check for updates"
#[tauri::command]
pub async fn app_update_check(app: AppHandle) -> Result<Status, String> {
    Ok(check(&app).await)
}

/// "Download and update" (when auto-update is off, or after 3 failed auto-downloads)
#[tauri::command]
pub async fn app_update_download(app: AppHandle) -> Result<Status, String> {
    download(&app).await
}

/// "Restart": install the downloaded new version and relaunch
#[tauri::command]
pub async fn app_update_restart(app: AppHandle) -> Result<(), String> {
    restart(&app).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names() {
        assert_eq!(file_name("app", "0.3.0"), "NexusVL_0.3.0.app.tar.gz");
        assert_eq!(file_name("nsis", "0.3.0"), "NexusVL_0.3.0.exe");
        assert_eq!(file_name("appimage", "0.3.0"), "NexusVL_0.3.0.AppImage");
        assert_eq!(file_name("deb", "0.3.0"), "NexusVL_0.3.0.deb");
    }

    #[test]
    fn versions() {
        assert!(newer("0.3.0", "0.2.0"));
        assert!(newer("0.10.0", "0.9.9"));
        assert!(!newer("0.2.0", "0.2.0"));
        assert!(!newer("0.2.0", "0.3.0"));
    }

    #[test]
    fn unknown_install_cannot_update() {
        assert_eq!(blocked_for("unknown", Path::new("/tmp/nexusvl-desktop")), (Some("unsupported"), false));
        assert_eq!(blocked_for("nsis", Path::new("C:/Users/a/AppData/Local/NexusVL/nexusvl-desktop.exe")), (None, false));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_bundle_rules() {
        // Translocated by the system
        let t = Path::new("/private/var/folders/xx/T/AppTranslocation/ABC/d/NexusVL.app/Contents/MacOS/nexusvl-desktop");
        assert_eq!(blocked_for("app", t), (Some("translocated"), false));
        // Not inside a .app (running target/debug/nexusvl-desktop directly in development)
        assert_eq!(blocked_for("app", Path::new("/Users/x/NexusVL/target/debug/nexusvl-desktop")), (Some("unsupported"), false));
        // A .app in a writable folder
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("NexusVL.app/Contents/MacOS/nexusvl-desktop");
        assert_eq!(app_bundle(&exe).unwrap(), dir.path().join("NexusVL.app"));
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        assert_eq!(blocked_for("app", &exe), (None, false));
        // The .app itself is not writable (what an install by another account looks like): it can install but needs an admin password, and will not install on exit
        use std::os::unix::fs::PermissionsExt;
        let bundle = dir.path().join("NexusVL.app");
        std::fs::set_permissions(&bundle, std::fs::Permissions::from_mode(0o555)).unwrap();
        assert_eq!(blocked_for("app", &exe), (None, true));
        std::fs::set_permissions(&bundle, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn saved_state_round_trips() {
        let mut s = Saved::default();
        s.fails.insert("0.3.0".into(), 2);
        s.ready = Some(Ready { version: "0.3.0".into(), file: "NexusVL_0.3.0.app.tar.gz".into(), raw: json!({"version": "0.3.0"}) });
        let back: Saved = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(back.fails["0.3.0"], 2);
        assert_eq!(back.ready.unwrap().file, "NexusVL_0.3.0.app.tar.gz");
        // Old, incomplete records still parse
        let old: Saved = serde_json::from_str(r#"{"lastCheck": 5}"#).unwrap();
        assert_eq!(old.last_check, Some(5));
        assert!(old.ready.is_none());
    }
}
