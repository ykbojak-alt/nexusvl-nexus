//! Which locations the asset protocol (a page's <img>, <video> reading local files, `convertFileSrc`) can read.
//!
//! It used to hard-code the whole home directory (`$HOME/**`) in tauri.conf.json, so pages in the main window could read any file under home (wrap-up checklist item 15).
//! Now the scope in the config is empty and locations are allowed on demand after startup:
//! - At startup: thumbnails in the data directory (covers, filmstrip, `<data dir>/thumbs`), and the save location (the one chosen in the settings, plus NexusVL folders under Movies / Music / Pictures);
//! - When used: the folders that assets live in (the library loading its list, opening a single asset, adding a finished download, changing the save location). Only that one folder level is allowed, not subfolders.
//!
//! The data directory itself is not allowed: it holds the library, settings and control.json (the local control API token), which the page has no need to read.
//! The website pane of the login window has its own content-blocking rules that block asset: (the blocker in login.rs); unrelated to this.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tauri::Manager;

/// Already-allowed (folder, whether subfolders are included): the same folder is not registered twice, so the scope's entries do not pile up
#[derive(Default)]
pub struct Allowed(Mutex<HashSet<(PathBuf, bool)>>);

/// Allow a folder. `recursive`: include subfolders (thumbnails, save locations); an asset's own folder allows only that one level
pub fn allow_dir(app: &tauri::AppHandle, dir: &Path, recursive: bool) {
    if dir.as_os_str().is_empty() || !dir.is_absolute() {
        return;
    }
    let Some(st) = app.try_state::<Allowed>() else { return };
    {
        let mut seen = st.0.lock().unwrap();
        // An ancestor already allowed with subfolders included does not need registering again
        if seen.iter().any(|(d, rec)| (*rec && dir.starts_with(d)) || (d == dir && (*rec || !recursive))) {
            return;
        }
        seen.insert((dir.to_path_buf(), recursive));
    }
    match app.asset_protocol_scope().allow_directory(dir, recursive) {
        Ok(()) => tracing::debug!("asset protocol allowed {}{}", dir.display(), if recursive { " (including subfolders)" } else { "" }),
        Err(err) => tracing::warn!("asset protocol failed to allow {}: {err}", dir.display()),
    }
}

/// The folder a file lives in (an asset, a downloaded file)
pub fn allow_parent(app: &tauri::AppHandle, file: &Path) {
    if let Some(d) = file.parent() {
        allow_dir(app, d, false);
    }
}

/// At startup: thumbnails (covers, filmstrip) and the save location
pub fn init(app: &tauri::AppHandle, core: &nexusvl_core::Core) {
    app.manage(Allowed::default());
    let p = &core.paths;
    allow_dir(app, &p.thumbs, true);
    for d in [&p.movies, &p.music, &p.pictures] {
        allow_dir(app, d, true);
    }
    allow_save_dir(app, &core.settings());
}

/// The save location chosen in the settings (so newly downloaded files show up after the save location changes)
pub fn allow_save_dir(app: &tauri::AppHandle, s: &nexusvl_core::Settings) {
    if !s.save_dir.trim().is_empty() {
        allow_dir(app, Path::new(s.save_dir.trim()), true);
    }
}

/// A batch of assets from the library: the folders they each live in (for preview playback, image assets' thumbnails use the original file directly); covers in the thumbnail directory were already allowed at startup
pub fn allow_assets<'a>(app: &tauri::AppHandle, items: impl IntoIterator<Item = &'a nexusvl_core::library::Asset>) {
    for a in items {
        allow_parent(app, &a.path);
        if let Some(t) = &a.thumb {
            allow_parent(app, t);
        }
    }
}

/// Core events that carry a new file: a finished download added to the library, a changed save location
pub fn on_event(app: &tauri::AppHandle, ev: &nexusvl_core::Event) {
    match ev {
        nexusvl_core::Event::Finished { path, .. } => allow_parent(app, path),
        nexusvl_core::Event::Settings { settings } => allow_save_dir(app, settings),
        _ => {}
    }
}
