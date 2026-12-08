//! The NexusVL desktop app (Tauri 2).
//!
//! The UI is a React single-page app (apps/desktop/src, `npm run build` output in apps/desktop/dist, embedded at package time); this side does only three things:
//! 1. Start nexusvl-core (download queue, library, clipboard watching) and the local control interface (for the CLI / MCP / browser extension)
//! 2. Forward core events to the page (`nexusvl://event`)
//! 3. Provide the commands the page calls

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use nexusvl_core::ffmpeg::{ConvertOpts, Quality, TrimOpts};
use nexusvl_core::library::Query;
use nexusvl_core::presets::{Preset, Step};
use nexusvl_core::subtitle::SubOpts;
use nexusvl_core::tr;
use nexusvl_core::{AddRequest, Core, Job, JobAction, Options, Paths, Settings};
use serde_json::{json, Value};
use std::path::PathBuf;
use tauri::{Emitter, Manager, State};

mod agent_cmds;
mod app_update;
mod asset_scope;
mod category_cmds;
mod clip_ask;
mod comfyui_cmds;
mod editor_preview_cmds;
mod ext_cmds;
mod hotkey;
mod login;
mod media_server;
mod page_reader;
mod remote_cmds;
#[cfg(target_os = "macos")]
mod menu;
mod open_browser;
mod recorder_cmds;
mod recorder_native;
mod task_cmds;

type R<T> = Result<T, String>;
fn e<E: std::fmt::Display>(x: E) -> String {
    x.to_string()
}

mod library_cmds;
#[cfg(test)]
mod assets_probe;

struct App {
    core: Core,
}

fn mcp_command() -> String {
    // Write nexusvl when it is on PATH, otherwise give the full path from the install bundle
    if nexusvl_core::tools::which("nexusvl").is_some() {
        return "nexusvl".into();
    }
    std::env::current_exe()
        .ok()
        .and_then(|p| nexusvl_core::native_host::cli_next_to(&p))
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "nexusvl".into())
}

#[tauri::command]
fn boot(app: State<App>) -> R<Value> {
    let c = &app.core;
    let tools: Vec<Value> = nexusvl_core::agent::TOOLS.iter().map(|t| json!({"name": nexusvl_core::agent::display_name(t.name), "label": t.label})).collect();
    let sniffed: Vec<Value> = c.sniffed().into_iter().map(|s| serde_json::to_value(s).unwrap()).collect();
    Ok(json!({
        // UI language: use systemLang when settings.language is empty (follow the system); lang is the one in effect now (i18n.rs)
        "systemLang": nexusvl_core::i18n::system().code(),
        "lang": nexusvl_core::i18n::current().code(),
        "settings": c.settings(),
        "jobs": c.jobs(),
        "sniffed": sniffed,
        "presets": c.presets(),
        "libraryCount": c.lib.count().map_err(e)?,
        // Library categories (the "Categories" group in the sidebar)
        "categories": c.lib.categories().map_err(e)?.0,
        "tools": tools,
        "calls": c.lib.calls(100).map_err(e)?,
        "mcpCommand": mcp_command(),
    }))
}

/// Pass only the changed fields: `{"concurrency": 4}`. Returns the full merged settings.
#[tauri::command]
fn set_settings(handle: tauri::AppHandle, app: State<App>, patch: Value) -> R<Settings> {
    let s = app.core.patch_settings(&patch).map_err(e)?;
    // The OS-wide record hotkey changed: swap the registration live (hotkey.rs)
    if patch.get("recorderHotkey").is_some() {
        hotkey::apply(&handle);
    }
    // The UI language changed (already swapped in patch_settings): rebuild the macOS menu bar in the new language
    #[cfg(target_os = "macos")]
    if patch.get("language").is_some() {
        menu::apply(&handle);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = handle;
    Ok(s)
}

#[tauri::command]
async fn deps_status(st: State<'_, App>) -> R<Value> {
    let tools = st.core.toolbox();
    let mut v = json!(tools.status().await);
    // Speech to text: also tell the UI which models are already downloaded
    if let Some(w) = v.as_array_mut().and_then(|a| a.iter_mut().find(|d| d["key"] == "whisper")) {
        w["models"] = json!(st.core.whisper_models());
    }
    Ok(v)
}

/// One-click speech-recognition install (faster-whisper + model), run as a background task with progress via task events (kind = setup).
#[tauri::command]
async fn install_whisper(st: State<'_, App>, model: Option<String>) -> R<Value> {
    let core = st.core.clone();
    let model = model.filter(|m| !m.is_empty()).unwrap_or_else(|| core.settings().whisper_model);
    let c2 = core.clone();
    // Components already work and only this model is not downloaded yet: download just the model
    let ready = core.toolbox().status().await.iter().any(|d| d.key == "whisper" && d.ok);
    core.run_task("setup", tr!("Speech to text"), None, |rep| async move {
        if ready {
            c2.fetch_whisper_model(&model, |p, note, eta| rep.progress(p, note, eta)).await?;
            return Ok(json!({"model": model}));
        }
        let py = c2.install_whisper(&model, |p, note, eta| rep.progress(p, note, eta)).await?;
        Ok(json!({"python": py, "model": model}))
    })
    .await
    .map_err(e)
}

/// The extension folder: bundled in Resources/extension in the install package; in development the repo's extension/ is used.
/// The repo location is an absolute path baked in at compile time (containing the builder's username), compiled only into debug builds; release builds only accept the bundled one (scripts/build-release.sh)
fn extension_dir(app: &tauri::AppHandle) -> Option<PathBuf> {
    let bundled = app.path().resource_dir().ok().map(|d| d.join("extension"));
    // Linux AppImage: use the copy in the data directory (ext_cmds::stable_extension_dir)
    let bundled = match (bundled, app.try_state::<App>()) {
        (Some(b), Some(a)) if b.join("manifest.json").exists() => Some(ext_cmds::stable_extension_dir(b, &a.core.paths.data)),
        (b, _) => b,
    };
    #[cfg(debug_assertions)]
    let dev = Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../extension"));
    #[cfg(not(debug_assertions))]
    let dev: Option<PathBuf> = None;
    [bundled, dev].into_iter().flatten().find(|p| p.join("manifest.json").exists()).map(|p| p.canonicalize().unwrap_or(p))
}

#[tauri::command]
fn extension_path(app: tauri::AppHandle) -> R<PathBuf> {
    extension_dir(&app).ok_or_else(|| tr!("Couldn't find the extension folder"))
}

/// The extension is not in a store yet: reveal the extension folder in the file manager (Finder / Explorer) and open the extensions page in the matching browser, so the user installs it via "Load unpacked".
/// The browsers it recognises are the same table the extension host registers with (`native_host::browsers`); `browser` is an id from the table (chrome / edge-beta / vivaldi / aside...).
/// How to launch the browser differs by platform (open_browser.rs)
#[tauri::command]
fn extension_install_help(app: tauri::AppHandle, browser: Option<String>) -> R<PathBuf> {
    let dir = extension_dir(&app).ok_or_else(|| tr!("Couldn't find the extension folder"))?;
    let _ = reveal_path(&dir);
    let id = browser.unwrap_or_else(|| "chrome".into());
    let list = nexusvl_core::native_host::browsers(&nexusvl_core::native_host::home_dir());
    // On macOS fall back to Chrome when this one is not in the table (as before); Windows / Linux still look it up by id
    let b = list.iter().find(|b| b.id == id).or_else(|| if cfg!(target_os = "macos") { list.iter().find(|b| b.id == "chrome") } else { None });
    let id = b.map(|b| b.id).unwrap_or(&id);
    open_browser::open(id, b, extensions_page(id))?;
    Ok(dir)
}

/// Each browser's extensions page. Most Chromium forks also understand chrome://; anything unrecognised uses it
fn extensions_page(id: &str) -> &'static str {
    match id {
        x if x.starts_with("edge") => "edge://extensions",
        "brave" => "brave://extensions",
        "arc" => "arc://extensions",
        "vivaldi" => "vivaldi://extensions",
        x if x.starts_with("opera") => "opera://extensions",
        _ => "chrome://extensions",
    }
}

/// Open external URLs such as source links in the system browser (in Tauri, target=_blank does not open on its own).
#[tauri::command]
fn open_url(url: String) -> R<()> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(tr!("Only web links can be opened"));
    }
    tauri_plugin_opener::open_url(url, None::<&str>).map_err(e)
}

#[tauri::command]
fn set_presets(app: State<App>, presets: Vec<Preset>) -> R<()> {
    app.core.set_presets(presets).map_err(e)
}

#[tauri::command]
fn preset_check(preset: Preset) -> Vec<bool> {
    preset.steps.iter().map(|s| !matches!(Step::parse(s), Step::Unknown(_))).collect()
}

#[tauri::command]
fn take_sniffed(app: State<App>, url: String) {
    app.core.take_sniffed(&url);
}

#[tauri::command]
fn library_count(app: State<App>) -> R<u64> {
    app.core.lib.count().map_err(e)
}

#[tauri::command]
fn add_job(app: State<App>, req: AddRequest) -> R<Job> {
    app.core.add(req).map_err(e)
}

#[tauri::command]
fn job_action(app: State<App>, id: u64, action: JobAction) -> R<()> {
    app.core.act(id, action).map_err(e)
}

#[tauri::command]
fn set_variant(app: State<App>, id: u64, idx: usize) -> R<()> {
    app.core.set_variant(id, idx).map_err(e)
}

#[tauri::command]
fn pause_all(app: State<App>) {
    app.core.pause_all();
}

#[tauri::command]
fn resume_all(app: State<App>) {
    app.core.resume_all();
}

#[tauri::command]
fn reveal(path: Option<PathBuf>) -> R<()> {
    let p = path.ok_or_else(|| tr!("The file hasn't been created yet"))?;
    reveal_path(&p)
}

/// Reveal in the file manager (select this file).
/// On Linux the opener goes through D-Bus's org.freedesktop.FileManager1 (Nautilus, Dolphin, Nemo all have it); failing that, it opens the folder through the desktop portal;
/// failing both (minimal desktops, window managers) it falls back further and opens the containing folder with the default program (xdg-open) without selecting
fn reveal_path(p: &std::path::Path) -> R<()> {
    match tauri_plugin_opener::reveal_item_in_dir(p) {
        Ok(()) => Ok(()),
        #[cfg(all(unix, not(target_os = "macos")))]
        Err(err) => {
            tracing::info!("Couldn't select {} in the file manager ({err}); opening the containing folder instead", p.display());
            let dir = if p.is_dir() { p } else { p.parent().unwrap_or(p) };
            tauri_plugin_opener::open_path(dir, None::<&str>).map_err(e)
        }
        #[cfg(not(all(unix, not(target_os = "macos"))))]
        Err(err) => Err(e(err)),
    }
}

#[tauri::command]
fn open_path(path: PathBuf) -> R<()> {
    tauri_plugin_opener::open_path(path, None::<&str>).map_err(e)
}

#[tauri::command]
fn copy_text(text: String) -> R<()> {
    // Debug-build test switch CAPTAE_TEST_NO_CLIPBOARD: do not write the system clipboard, just log one line (not the content)
    if nexusvl_core::clipboard::writes_disabled() {
        tracing::info!("Test switch CAPTAE_TEST_NO_CLIPBOARD is on: did not write the system clipboard ({} chars)", text.chars().count());
        return Ok(());
    }
    clip::set_text(&text)
}

#[tauri::command]
fn read_clipboard() -> R<String> {
    clip_ask::read_text().ok_or_else(|| tr!("There's no text on the clipboard"))
}

mod clip {
    use clipboard_rs::{Clipboard, ClipboardContext};
    pub fn set_text(t: &str) -> Result<(), String> {
        ClipboardContext::new().and_then(|c| c.set_text(t.to_string())).map_err(|e| e.to_string())
    }
}

#[tauri::command]
async fn choose_save_dir(app: tauri::AppHandle, st: State<'_, App>) -> R<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().set_title(tr!("Choose a save location")).pick_folder(move |f| {
        let _ = tx.send(f);
    });
    let Some(dir) = rx.await.map_err(e)? else { return Ok(None) };
    let dir = dir.into_path().map_err(e)?;
    st.core.patch_settings(&json!({"saveDir": dir.display().to_string()})).map_err(e)?;
    Ok(Some(dir.display().to_string()))
}

#[tauri::command]
fn save_dir_label(app: State<App>) -> String {
    let s = app.core.settings();
    if s.save_dir.is_empty() {
        // The name of that folder in the system: "Movies" on macOS, "Videos" on Windows and Linux
        if cfg!(target_os = "macos") {
            tr!("Movies › NexusVL")
        } else {
            tr!("Videos › NexusVL")
        }
    } else {
        s.save_dir
    }
}

#[tauri::command]
fn window_ctl(window: tauri::Window, action: String) -> R<()> {
    match action.as_str() {
        "close" => window.close(),
        "min" => window.minimize(),
        "max" => {
            if window.is_maximized().unwrap_or(false) {
                window.unmaximize()
            } else {
                window.maximize()
            }
        }
        _ => Ok(()),
    }
    .map_err(e)
}

/// One library page: `items` is this page, `total` is how many match the filter, `all` is how many are in the library in total,
/// and `sites` / `tags` feed the filter bar. Page with q.limit / q.offset.
#[tauri::command]
fn library_query(handle: tauri::AppHandle, app: State<App>, q: Query) -> R<Value> {
    let lib = &app.core.lib;
    let (items, total) = lib.query(&q).map_err(e)?;
    // The folders this page's assets live in (image assets in the grid and preview playback use the original files)
    asset_scope::allow_assets(&handle, &items);
    Ok(json!({"items": items, "total": total, "all": lib.count().map_err(e)?, "sites": lib.sites().map_err(e)?, "tags": lib.tags().map_err(e)?}))
}

#[tauri::command]
fn library_tags(app: State<App>, id: i64, add: Option<String>, remove: Option<String>) -> R<Vec<String>> {
    let lib = &app.core.lib;
    let tags = if let Some(t) = remove { lib.remove_tag(id, &t) } else { lib.add_tags(id, &add.into_iter().collect::<Vec<_>>()) }.map_err(e)?;
    app.core.emit_library();
    Ok(tags)
}

fn asset_path(core: &Core, id: i64) -> R<(nexusvl_core::library::Asset, PathBuf)> {
    let a = core.lib.get(id).map_err(e)?.ok_or_else(|| tr!("Item not found"))?;
    if !a.exists {
        return Err(tr!("The file is no longer there: {path}", path = a.path.display()));
    }
    let p = a.path.clone();
    Ok((a, p))
}

#[tauri::command]
async fn task_convert(st: State<'_, App>, id: i64, format: String, height: Option<u32>, quality: Option<String>) -> R<Value> {
    let core = st.core.clone();
    let (a, p) = asset_path(&core, id)?;
    let opts = ConvertOpts { height, quality: Quality::parse(quality.as_deref()) };
    let tools = core.toolbox();
    let f2 = format.clone();
    let out = core
        .run_task("convert", format!("{} → {format}", a.title), Some(id), |rep| async move {
            let o = nexusvl_core::ffmpeg::convert_with(&tools, &p, &f2, None, &opts, vec![], |x| rep.pct(x)).await?;
            Ok(json!(o))
        })
        .await
        .map_err(e)?;
    let out: PathBuf = serde_json::from_value(out).map_err(e)?;
    let nid = core.import_file(&out, Some(id), None).await.map_err(e)?;
    Ok(json!({"path": out, "assetId": nid}))
}

#[tauri::command]
async fn task_subtitle(st: State<'_, App>, id: i64, opts: SubOpts, burn: bool) -> R<Value> {
    let core = st.core.clone();
    let (a, p) = asset_path(&core, id)?;
    let url = if a.page.is_empty() { a.url.clone() } else { a.page.clone() };
    let c2 = core.clone();
    let p2 = p.clone();
    // Compute the task title separately first: tr!'s arguments are borrowed (&dyn Display, not Send), so they cannot be held across the .await below
    let title = tr!("Subtitles for {title}", title = a.title);
    let r = core
        .run_task("subtitle", title, Some(id), |rep| async move {
            let r = nexusvl_core::subtitle::run(&c2, id, &url, &p2, &opts, |x| rep.pct(x * if burn { 0.6 } else { 1.0 })).await?;
            let mut v = serde_json::to_value(&r)?;
            v["preview"] = json!(r.list.iter().take(6).map(|c| (nexusvl_core::util::clock(c.start).max("0:00".into()), c.text.clone())).collect::<Vec<_>>());
            if burn {
                // The exported format may be TXT (no timeline), so burning always uses an SRT written separately from the subtitle content
                let b = nexusvl_core::subtitle::burn(&c2, &p2, &r.list, |x| rep.pct(0.6 + x * 0.4)).await?;
                v["burnedId"] = json!(c2.import_file(&b, Some(id), None).await?);
                v["burned"] = json!(b);
            }
            Ok(v)
        })
        .await
        .map_err(e)?;
    Ok(r)
}

#[tauri::command]
async fn task_trim(st: State<'_, App>, id: i64, opts: TrimOpts) -> R<Value> {
    let core = st.core.clone();
    let (a, p) = asset_path(&core, id)?;
    let tools = core.toolbox();
    // Compute the task title separately first (as in task_subtitle)
    let title = tr!("Clip of {title}", title = a.title);
    let out = core
        .run_task("trim", title, Some(id), |rep| async move {
            let o = nexusvl_core::ffmpeg::trim(&tools, &p, &opts, None, vec![], |x| rep.pct(x)).await?;
            Ok(json!(o))
        })
        .await
        .map_err(e)?;
    let out: PathBuf = serde_json::from_value(out).map_err(e)?;
    let nid = core.import_file(&out, Some(id), None).await.map_err(e)?;
    Ok(json!({"path": out, "assetId": nid}))
}

/// Multi-range cut (e.g. applying a silence scan's keep-ranges): one ffmpeg
/// pass, result imported as a new asset.
#[tauri::command]
async fn task_cut_ranges(st: State<'_, App>, id: i64, ranges: Vec<(f64, f64)>) -> R<Value> {
    let core = st.core.clone();
    let (a, p) = asset_path(&core, id)?;
    let tools = core.toolbox();
    let title = tr!("Cut of {title}", title = a.title);
    let out = core
        .run_task("cut-ranges", title, Some(id), |rep| async move {
            let o = nexusvl_core::ffmpeg::cut_ranges(&tools, &p, &ranges, None, |x| rep.pct(x)).await?;
            Ok(json!(o))
        })
        .await
        .map_err(e)?;
    let out: PathBuf = serde_json::from_value(out).map_err(e)?;
    let nid = core.import_file(&out, Some(id), None).await.map_err(e)?;
    Ok(json!({"path": out, "assetId": nid}))
}

/// Split point in seconds for task_split. Rejects points that would leave a
/// piece at or under cut_ranges' 0.05s minimum — such a piece fails mid-task
/// with "No ranges to keep" (CODEX-wplayersplit N1 edge via direct IPC).
fn split_point(dur: f64, time_ms: i64) -> Result<f64, String> {
    const MIN_PIECE: f64 = 0.05;
    if !(dur > 0.0) {
        return Err(tr!("Split point must be inside the video"));
    }
    let t = (time_ms as f64 / 1000.0).clamp(0.0, dur);
    if t <= MIN_PIECE || dur - t <= MIN_PIECE {
        return Err(tr!("Split point must be inside the video"));
    }
    Ok(t)
}

/// Split video at playhead time_ms into two separate assets: [0,t] and [t,duration].
/// One task renders both pieces first, then both import — a failed render leaves
/// no half-imported assets, and a failed second import rolls the first back.
#[tauri::command]
async fn task_split(st: State<'_, App>, id: i64, time_ms: i64) -> R<Value> {
    let core = st.core.clone();
    let (a, p) = asset_path(&core, id)?;
    let tools = core.toolbox();
    let title = tr!("Split of {title}", title = a.title);
    let dur = a.duration.unwrap_or(0.0);
    let t_sec = split_point(dur, time_ms)?;
    let (tools_c, p_c) = (tools.clone(), p.clone());
    let out = core
        .run_task("split", title, Some(id), |rep| async move {
            let first = nexusvl_core::ffmpeg::cut_ranges(&tools_c, &p_c, &[(0.0, t_sec)], None, |x| rep.pct(x * 0.5)).await?;
            let second = nexusvl_core::ffmpeg::cut_ranges(&tools_c, &p_c, &[(t_sec, dur)], None, |x| rep.pct(0.5 + x * 0.5)).await?;
            Ok(json!([first, second]))
        })
        .await
        .map_err(e)?;
    let outs: Vec<PathBuf> = serde_json::from_value(out).map_err(e)?;
    let part = |n: i64| tr!("Split of {title} · part {part}/{total}", title = a.title, part = n, total = 2);
    let nid1 = core.import_file(&outs[0], Some(id), Some(part(1))).await.map_err(e)?;
    let nid2 = match core.import_file(&outs[1], Some(id), Some(part(2))).await {
        Ok(n) => n,
        Err(err) => {
            let _ = core.lib.remove(nid1);
            let _ = std::fs::remove_file(&outs[0]);
            return Err(e(err));
        }
    };
    Ok(json!({
        "assetId1": nid1,
        "assetId2": nid2,
        "path1": outs[0].to_string_lossy().to_string(),
        "path2": outs[1].to_string_lossy().to_string(),
        "splitAtMs": time_ms
    }))
}

fn show_main(app: &tauri::AppHandle) {
    // Dev/debug: the test build does not bring the window to the front (when testing the extension, "View in NexusVL" / "Open NexusVL" would pop the test build to the top of the screen and steal focus,
    // disturbing the user and even being mistaken for their own NexusVL). The page still jumps to where it should; the debug entry point reads the page to verify. Not in release builds
    #[cfg(debug_assertions)]
    if std::env::var_os("CAPTAE_TEST_NO_SHOW").is_some() {
        tracing::info!("Test switch CAPTAE_TEST_NO_SHOW is on: did not bring the window to the front");
        return;
    }
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn fit_to_screen(w: &tauri::WebviewWindow) {
    let Ok(Some(m)) = w.current_monitor().or_else(|_| w.primary_monitor()) else { return };
    let scale = m.scale_factor();
    let area = m.work_area();
    let (aw, ah) = (area.size.width as f64 / scale, area.size.height as f64 / scale);
    let Ok(size) = w.outer_size() else { return };
    let (ww, wh) = (size.width as f64 / scale, size.height as f64 / scale);
    if ww <= aw && wh <= ah {
        return;
    }
    let nw = ww.min(aw * 0.94).max(360.0);
    let nh = wh.min(ah * 0.94).max(560.0);
    let _ = w.set_size(tauri::LogicalSize::new(nw, nh));
    let _ = w.center();
}

/// The destination the extension or CLI asks for when opening the window (core's `FocusTarget::href`, e.g. /library?asset=5),
/// handed to the page to navigate itself (`window.nexusvlGo`, see src/lib/route.ts) without reloading the page.
fn go_to(app: &tauri::AppHandle, href: &str) {
    let Some(w) = app.get_webview_window("main") else { return };
    let js = format!("window.nexusvlGo && window.nexusvlGo({})", serde_json::to_string(&route_of(href)).unwrap_or_default());
    let _ = w.eval(&js);
}

/// Routes are used as-is; old UI addresses are also recognised (app-library.html#asset=5 -> /library?asset=5, app-downloads.html#paste -> /downloads?paste,
/// app-agent.html -> /agent) so no stale spelling is left behind. Any page it does not recognise goes to the downloads page.
fn route_of(href: &str) -> String {
    let (path, hash) = match href.split_once('#') {
        Some(x) => x,
        None => href.split_once('?').unwrap_or((href, "")),
    };
    let page = path.trim_start_matches('/').trim_start_matches("app-").trim_end_matches(".html");
    let page = if matches!(page, "downloads" | "library" | "agent" | "extension") { page } else { "downloads" };
    if hash.is_empty() {
        format!("/{page}")
    } else {
        format!("/{page}?{hash}")
    }
}

/// Written into `<data dir>/app_path`; the extension host uses it to launch the desktop app when it is closed
fn app_path() -> Option<PathBuf> {
    // Linux AppImage: the program actually runs from a temp mount point that changes every launch (/tmp/.mount_XXXX/usr/bin/...),
    // so what must be written is the .AppImage file itself (the AppImage runtime puts it in the APPIMAGE environment variable)
    #[cfg(target_os = "linux")]
    if let Some(p) = std::env::var_os("APPIMAGE").map(PathBuf::from).filter(|p| p.is_file()) {
        return Some(p);
    }
    let exe = std::env::current_exe().ok()?;
    // macOS: write the .app bundle path, used by `open -a`
    if cfg!(target_os = "macos") {
        if let Some(app) = exe.ancestors().find(|p| p.extension().map(|e| e == "app").unwrap_or(false)) {
            return Some(app.to_path_buf());
        }
    }
    // Windows: nexusvl-desktop.exe in the install directory; Linux deb: /usr/bin/nexusvl-desktop (current_exe has already resolved symlinks)
    Some(exe)
}

/// Log page script errors for debugging user reports.
#[tauri::command]
fn js_log(level: String, msg: String) {
    if level == "error" {
        tracing::error!(target: "ui", "{msg}");
    } else {
        tracing::info!(target: "ui", "{msg}");
    }
}

// ------------------------------------------------------------------ Download reliability (phase one): newly added commands

/// Download engine (yt-dlp) status: version, source (custom / managed / bundled / system), auto-update record, JS runtime.
#[tauri::command]
async fn engine_status(st: State<'_, App>) -> R<Value> {
    let c = &st.core;
    Ok(nexusvl_core::updater::status(&c.toolbox(), &c.paths.data, c.settings().auto_update).await)
}

/// "Check for updates": query the latest yt-dlp on GitHub and, if there is one, download it, verify its signature, self-test, and swap it in. When `force` is true, reinstall even the same version.
#[tauri::command]
async fn engine_update(st: State<'_, App>, force: Option<bool>) -> R<nexusvl_core::updater::Report> {
    use nexusvl_core::updater::{check, How};
    let c = st.core.clone();
    let how = if force.unwrap_or(false) { How::Reinstall } else { How::Manual };
    Ok(check(&c.toolbox(), &c.http(), &c.paths.data, how).await)
}

/// The proxy currently in use: {mode, http, https, noProxy, pac, system, aria2}.
#[tauri::command]
async fn proxy_status(st: State<'_, App>) -> R<Value> {
    Ok(nexusvl_core::net::status(&st.core.settings()))
}

/// The user chose entries from a playlist / multi-video post: each entry becomes its own download task and the task that was waiting for the choice is removed.
/// `ids` is `entries[].id` (an index `n` is also accepted); `["all"]` means all. Returns the new tasks.
#[tauri::command]
fn choose_entries(app: State<App>, id: u64, ids: Vec<String>) -> R<Vec<Job>> {
    app.core.choose(id, &ids).map_err(e)
}

/// Data directory: under CAPTAE_HOME (test builds) when set, otherwise the release one
fn data_paths() -> anyhow::Result<Paths> {
    match std::env::var_os("CAPTAE_HOME") {
        Some(h) => Ok(Paths::portable(&PathBuf::from(h))),
        None => Paths::default_for_user(),
    }
}

fn main() {
    // Linux: Chrome sets DBUS_SESSION_BUS_ADDRESS=disabled: for the programs it launches (the extension host, which in turn launches NexusVL),
    // and the single-instance plugin does not understand that spelling when connecting to the session bus and panics on startup (2026-11-25, Devin: extension launching the AppImage).
    // Remove it so the session bus is looked up in the default location ($XDG_RUNTIME_DIR/bus). Must be done before starting any thread
    #[cfg(target_os = "linux")]
    if std::env::var("DBUS_SESSION_BUS_ADDRESS").is_ok_and(|v| v.trim().is_empty() || v.starts_with("disabled")) {
        std::env::remove_var("DBUS_SESSION_BUS_ADDRESS");
    }
    // Logs go to stderr (like the CLI): the extension host pipes stderr to launch.log when launching the desktop app, and a Windows GUI program often has nowhere for stdout to go
    tracing_subscriber::fmt().with_writer(std::io::stderr).with_env_filter(tracing_subscriber::EnvFilter::from_env("CAPTAE_LOG")).init();
    let args: Vec<String> = std::env::args().collect();
    let background = args.iter().any(|a| a == "--background");
    // --page library|agent: open a specific page directly (used by the tray menu and system notifications)
    let start_page = args.iter().position(|a| a == "--page").and_then(|i| args.get(i + 1)).cloned();
    // UI language: the macOS menu bar is built and installed before setup (menu.rs), so set it from the settings first (Core::open sets it again from the same settings)
    nexusvl_core::i18n::apply(&data_paths().map(|p| Settings::load(&p.settings()).language).unwrap_or_default());
    let builder = tauri::Builder::default();
    // macOS: swap in our own menu bar that follows the UI language (Tauri's default one is hard-coded English); other platforms have no menu bar, so leave them as-is
    #[cfg(target_os = "macos")]
    let builder = builder.menu(menu::initial);
    builder
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| show_main(app)))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        // OS-wide record hotkey (hotkey.rs): registered from Settings.recorder_hotkey at setup and on every set_settings patch
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        // NexusVL's own updater (app_update.rs): used only from Rust; the page does not call the plugin directly (no updater:* permission granted)
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(move |app| {
            let paths = data_paths()?;
            let sidecar = std::env::current_exe().ok().and_then(|p| nexusvl_core::tools::sidecar_dir_of(&p));
            let core = tauri::async_runtime::block_on(Core::open(Options { paths: paths.clone(), sidecar_dir: sidecar, restore: true }))?;
            let _ = core.lib.interrupt_running_calls();
            // Where the page can read via the asset protocol: thumbnails and the save location; an asset's folder is allowed when used (asset_scope.rs)
            asset_scope::init(app.handle(), &core);
            // Linux: library playback goes through the small local service (WebKitGTK cannot play asset: video, see media_server.rs)
            #[cfg(target_os = "linux")]
            media_server::MediaServer::start(app.handle());
            // Hand the sign-in store to the core library (downloads read cookies per site); do it early because restored tasks start right away
            app.manage(login::Login::default());
            login::prepare(app.handle());
            core.set_login_store(std::sync::Arc::new(login::DesktopStore(app.handle().clone())));
            // The invisible page (sites like Douyin the download engine cannot read but the page itself can obtain, see page_reader.rs)
            nexusvl_core::webpage::set_reader(std::sync::Arc::new(page_reader::Reader::new(app.handle().clone())));
            // A later "clone with AI" run moves the existing project to the Trash (the core has no trash; see set_trasher in web.rs)
            nexusvl_core::web::set_trasher(std::sync::Arc::new(|p: &std::path::Path| library_cmds::move_to_trash(p).map_err(library_cmds::trash_error)));
            if !login::separate_store() {
                tracing::info!("Below macOS 14 there is no separate web data store: the sign-in window uses the default store (shared with the NexusVL UI)");
            }
            // Local control interface: the CLI, MCP and browser extension find this window through it
            let h = app.handle().clone();
            let on_focus: nexusvl_core::api::OnFocus = std::sync::Arc::new(move |t: nexusvl_core::api::FocusTarget| {
                let h2 = h.clone();
                let _ = h.run_on_main_thread(move || {
                    // The extension's "Show in Finder" for a downloaded subtitle: only select it in the file manager, do not bring NexusVL to the front
                    if let Some(p) = &t.reveal {
                        if let Err(err) = reveal_path(p) {
                            tracing::info!("Couldn't reveal {} in the file manager: {err}", p.display());
                        }
                        return;
                    }
                    show_main(&h2);
                    if let Some(href) = t.href() {
                        go_to(&h2, &href);
                    }
                });
            });
            tauri::async_runtime::block_on(nexusvl_core::api::serve(core.clone(), on_focus))?;
            // Let phones connect to this computer (LAN, separate from the local control interface above): start again if it was on last time (remote_cmds.rs)
            remote_cmds::init(app.handle(), &core);
            if let Some(p) = app_path() {
                let _ = std::fs::write(paths.data.join("app_path"), p.display().to_string());
            }
            // The browser-extension host: re-register if unregistered or pointing at another nexusvl.
            // A test build run with CAPTAE_HOME does not register (otherwise it would point the browser extension at the test build); set CAPTAE_REGISTER_HOST=1 when testing the extension
            if std::env::var_os("CAPTAE_HOME").is_none() || std::env::var_os("CAPTAE_REGISTER_HOST").is_some() {
                ext_cmds::register_native_host(&paths.data);
            }
            // Clipboard prompt: after a video link is copied, ask only if NexusVL is brought to the front within 1 minute (clip_ask.rs)
            clip_ask::start(app.handle().clone(), &paths.data);
            // Prewarm the external tools: on macOS the first run of an unfamiliar program does a security check (yt-dlp takes about 10 s),
            // so run each once in the background at startup and the user need not wait on the first download
            {
                let c = core.clone();
                tauri::async_runtime::spawn(async move {
                    let t = std::time::Instant::now();
                    let _ = c.toolbox().status().await;
                    tracing::info!("Prewarming the external tools took {:.1}s", t.elapsed().as_secs_f64());
                });
            }
            // The library was organized and auto-categorizing is on: catch up the uncategorized (those not filed last time, or added from the CLI while NexusVL was closed). Do it after startup settles
            {
                let c = core.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(20)).await;
                    nexusvl_core::categorize::sweep(&c).await;
                });
            }
            // core events -> the page
            let mut rx = core.subscribe();
            let h = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    match rx.recv().await {
                        Ok(ev) => {
                            // A newly downloaded file or a changed save location: allow it first, so the page can show it when it reads after receiving the event
                            asset_scope::on_event(&h, &ev);
                            let _ = h.emit("nexusvl://event", &ev);
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                        Err(_) => break,
                    }
                }
            });
            app.manage(App { core });
            // Screen recorder session slot (JSON-lines sidecar; created lazily on first start)
            app.manage(recorder_cmds::RecorderSlot::default());
            // Native in-process capture session (W-REC-R1; stays empty unless the
            // `native-recorder` feature compiled a backend in and it was used)
            app.manage(recorder_native::NativeSlot::default());
            // E4D1: live preview sessions (engine PreviewSession; bitmap
            // surface until the native wgpu attach lands in E4D2)
            app.manage(editor_preview_cmds::PreviewRegistry::default());
            // W-071: active ComfyUI episode runs (run_id → cancel flag)
            app.manage(comfyui_cmds::ComfyRuns::default());
            // Global record hotkey: reads Settings.recorder_hotkey ("" = off); re-applied by set_settings on change
            hotkey::apply(app.handle());
            // AppImage: copy the extension folder to the data directory at startup (updating it when the AppImage moves to a new version); the extension reloads itself from there
            #[cfg(target_os = "linux")]
            let _ = extension_dir(app.handle());
            // NexusVL's own updater: read records, work out whether it can install, check once 1 minute after launch and then every 24 hours (app_update.rs)
            app_update::init(app.handle(), &paths.data);
            // On kill (SIGTERM), terminal closed (SIGHUP) or Ctrl-C in a terminal (SIGINT), clean up and exit just like ⌘Q
            quit_on_signals(app.handle().clone());
            // --page library: the page is not loaded yet, so swap the URL straight to index.html#/library (the single-page app selects a page by the #)
            if let (Some(p), Some(w)) = (start_page.as_deref(), app.get_webview_window("main")) {
                if matches!(p, "downloads" | "library" | "agent" | "extension") {
                    if let Ok(mut u) = w.url() {
                        u.set_path("/index.html");
                        u.set_fragment(Some(&format!("/{p}")));
                        let _ = w.navigate(u);
                    }
                }
            }
            // Dev/debug: the sign-in window test hook (<data dir>/login-test.json, see login.rs; not in release builds)
            #[cfg(debug_assertions)]
            login::debug_hooks(app.handle().clone(), paths.data.clone());
            // Dev/debug: with Stage Manager on, a test build's main window that does not get the foreground shrinks into the sidebar (reporting a thumbnail-sized size) and WebKit stops drawing.
            // Set CAPTAE_TEST_ONTOP when testing to float the main window on top and keep drawing (as with the sign-in window; not in release builds)
            #[cfg(all(debug_assertions, target_os = "macos"))]
            if std::env::var_os("CAPTAE_TEST_ONTOP").is_some() {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.set_always_on_top(true);
                    let _ = w.with_webview(login::keep_painting_pv);
                }
            }
            // Dev/debug: write JS into <data dir>/eval.js and the main window runs it (for automated UI walkthroughs; not in release builds)
            #[cfg(debug_assertions)]
            {
                let h = app.handle().clone();
                let f = paths.data.join("eval.js");
                tauri::async_runtime::spawn(async move {
                    loop {
                        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                        if let Ok(js) = std::fs::read_to_string(&f) {
                            let _ = std::fs::remove_file(&f);
                            if let Some(w) = h.get_webview_window("main") {
                                let _ = w.eval(&js);
                            }
                        }
                    }
                });
            }
            // When the default 1440x900 is larger than a small screen's (13" laptop) usable area, shrink to the screen and center,
            // otherwise the system squashes the window while the web layer does not follow, shifting the content down and cutting off the bottom.
            if let Some(w) = app.get_webview_window("main") {
                fit_to_screen(&w);
            }
            if background {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.hide();
                }
            }
            // The Windows / Linux main window starts borderless (tauri.windows.conf.json, tauri.linux.conf.json) and draws its own window buttons (shell/WindowControls.tsx);
            // do not remove the border at runtime here, which would draw the system title bar and then have it disappear, flashing.
            // In both configs the main window starts hidden: show it only after fitting it to the screen, and with --background (launched by the extension host) it stays hidden and never flashes then hides
            #[cfg(not(target_os = "macos"))]
            if !background {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.show();
                }
            }
            // First launch after an update: bring the main window to the front. On macOS Tauri's restart opens it through LaunchServices with `open -n -g` (-g: not to the front),
            // so with the old window closed the new one appears behind other windows; on Windows the installer launches it, also not necessarily in front. A --background launch is left alone
            if !background && app.try_state::<app_update::AppUpdate>().is_some_and(|u| u.just_updated()) {
                show_main(app.handle());
            }
            Ok(())
        })
        .on_window_event(|w, ev| {
            // The clipboard prompt needs to know whether NexusVL is in the foreground and when the main window is brought to the front (a copy inside the sign-in window also counts as inside NexusVL).
            // On Windows the focus lives in a WebView2 child window, so this event is unreliable; clip_ask watches the foreground window itself
            #[cfg(not(windows))]
            if let tauri::WindowEvent::Focused(f) = ev {
                clip_ask::focus_changed(w.app_handle(), w.label(), *f);
            }
            if w.label() == login::WINDOW {
                login::on_window_event(w, ev);
                return;
            }
            // Only closing the main window counts as exiting: delete control.json (the CLI, MCP and extension find the desktop app through it) and close the sign-in window too
            if let (tauri::WindowEvent::Destroyed, "main") = (ev, w.label()) {
                if let Some(a) = w.app_handle().try_state::<App>() {
                    nexusvl_core::api::clear(&a.core);
                }
                login::close_all(w.app_handle());
                page_reader::close(w.app_handle());
                remote_cmds::shutdown(w.app_handle());
                // Still downloading or converting at exit: end yt-dlp, ffmpeg, aria2c along with their child processes, so they do not keep running in the background
                nexusvl_core::tools::kill_all();
            }
        })
        .invoke_handler(invoke_handler())
        .build(tauri::generate_context!())
        .expect("NexusVL failed to start")
        .run(|app, ev| {
            // ⌘Q (the menu's "Quit") goes through NSApp terminate: the main window does not get Destroyed before the process ends.
            // This also deletes control.json and ends the running yt-dlp, ffmpeg, aria2c, Python along with their child processes.
            // SIGTERM, SIGHUP, SIGINT (on Windows the console's Ctrl-C, Ctrl-Break, closing the console) also come here (quit_on_signals calls AppHandle::exit).
            // Windows shutdown or sign-out: the system sends WM_ENDSESSION, tao ends the event loop on receipt and Tauri emits RunEvent::Exit, which comes here too,
            // finishing before this callback returns (only then does the system end the process); see docs/DESIGN.md section 11 "Quitting"
            // The raw data of a live recording is written in a readable-while-writing format; leave it in place and tidy it up on the next launch (recover_recording in queue.rs)
            if let tauri::RunEvent::Exit = ev {
                cleanup_on_exit(app);
                // A new version is downloaded: install it on a normal exit so the next launch is the new version (not installed on a quit signal or shutdown; see app_update::on_exit)
                app_update::on_exit(app, QUITTING.load(std::sync::atomic::Ordering::SeqCst));
            }
        });
}

/// Cleanup on exit: delete control.json (the CLI, MCP and extension find the desktop app through it), stop the phone service, and end the running yt-dlp, ffmpeg, aria2c along with their child processes.
/// On Windows the updater plugin ends the process outright; it also calls this before running the installer (app_update.rs's on_before_exit)
fn cleanup_on_exit(app: &tauri::AppHandle) {
    if let Some(a) = app.try_state::<App>() {
        nexusvl_core::api::clear(&a.core);
    }
    remote_cmds::shutdown(app);
    nexusvl_core::tools::kill_all();
}

/// Already exiting (an end signal has been received)
static QUITTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// On SIGTERM (`kill`, the system ending the process on shutdown), SIGHUP (the terminal that started it closed), SIGINT (Ctrl-C in a terminal):
/// call `AppHandle::exit(0)`, which triggers `RunEvent::Exit`, deleting control.json and ending the running yt-dlp, ffmpeg, aria2c along with their child processes just like ⌘Q.
/// Without catching them the process would vanish and the exit path would not run at all, leaving them as orphans that keep downloading and recording. The raw data of a live recording stays in place and is tidied up next launch (recover_recording).
/// Fallback: if the normal exit has not finished in 5 s (the UI hung), or another signal arrives, clean up ourselves and exit directly. Linux uses this one too (systemd sends SIGTERM first on sign-out or shutdown)
#[cfg(unix)]
fn quit_on_signals(app: tauri::AppHandle) {
    use tokio::signal::unix::{signal, SignalKind};
    for (kind, name) in [(SignalKind::terminate(), "SIGTERM"), (SignalKind::hangup(), "SIGHUP"), (SignalKind::interrupt(), "SIGINT")] {
        let app = app.clone();
        // signal() attaches to the tokio runtime and must be called inside it: setup runs on the main thread, outside the runtime (calling it directly panics)
        tauri::async_runtime::spawn(async move {
            let mut s = match signal(kind) {
                Ok(s) => s,
                Err(err) => {
                    tracing::warn!("Failed to catch {name}: {err}");
                    return;
                }
            };
            while s.recv().await.is_some() {
                quit_on(&app, name);
            }
        });
    }
}

/// Windows: the release build is a windowed program with no console, and shutdown or sign-out goes through WM_ENDSESSION (see the comment on `RunEvent::Exit` in main), so nothing to do here.
/// For a debug build, or one run from a console on the command line, catch the console's Ctrl-C, Ctrl-Break and console close, and clean up and exit just like unix signals
#[cfg(windows)]
fn quit_on_signals(app: tauri::AppHandle) {
    use tokio::signal::windows::{ctrl_break, ctrl_c, ctrl_close};
    macro_rules! on {
        ($make:expr, $name:literal) => {{
            let app = app.clone();
            tauri::async_runtime::spawn(async move {
                let mut s = match $make {
                    Ok(s) => s,
                    Err(err) => {
                        tracing::warn!("Failed to catch {}: {err}", $name);
                        return;
                    }
                };
                while s.recv().await.is_some() {
                    quit_on(&app, $name);
                }
            });
        }};
    }
    on!(ctrl_c(), "Ctrl-C");
    on!(ctrl_break(), "Ctrl-Break");
    on!(ctrl_close(), "closing the console");
}

#[cfg(not(any(unix, windows)))]
fn quit_on_signals(_app: tauri::AppHandle) {}

/// An end signal arrived: the first one takes the normal exit path, and if it has not finished in 5 s, clean up and exit directly; another one no longer waits
#[cfg(any(unix, windows))]
fn quit_on(app: &tauri::AppHandle, name: &str) {
    use std::sync::atomic::Ordering;
    if QUITTING.swap(true, Ordering::SeqCst) {
        tracing::info!("Got {name} again: no more waiting, cleaning up and exiting directly");
        force_quit(app);
    }
    tracing::info!("Got {name}: cleaning up and exiting like ⌘Q");
    app.exit(0);
    let a2 = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(5));
        tracing::warn!("Normal exit did not finish in 5 s: cleaning up and exiting directly");
        force_quit(&a2);
    });
}

/// Skip Tauri's exit path: do the two things from `RunEvent::Exit` ourselves and exit
#[cfg(any(unix, windows))]
fn force_quit(app: &tauri::AppHandle) -> ! {
    if let Some(a) = app.try_state::<App>() {
        nexusvl_core::api::clear(&a.core);
    }
    nexusvl_core::tools::kill_all();
    std::process::exit(0);
}

/// The commands the page may call. Webviews in the sign-in window pass a whitelist first (login::allowed): the website webview may call nothing,
/// the toolbar only its own few. (Tauri already runs a permission check on remote origins; this is a second layer.)
fn invoke_handler() -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
    // Let the compiler know what the closure generate_handler! builds receives
    fn typed<F: Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static>(f: F) -> F {
        f
    }
    let handler = typed(tauri::generate_handler![
            boot, set_settings, set_presets, preset_check, take_sniffed, library_count, add_job, job_action, set_variant, pause_all, resume_all,
            reveal, open_path, copy_text, read_clipboard, clip_ask::clip_check, media_server::media_src, choose_save_dir, save_dir_label, window_ctl, library_query, library_tags,
            task_convert, task_subtitle, task_trim, task_cut_ranges, task_split, js_log, deps_status, open_url, install_whisper, extension_path, extension_install_help,
            library_cmds::library_get, library_cmds::library_remove, library_cmds::library_trash, library_cmds::library_share,
            library_cmds::library_frames, library_cmds::library_waveform, library_cmds::library_silence_scan, library_cmds::library_snapshot, library_cmds::subtitle_tracks, library_cmds::pick_audio_file, library_cmds::library_import_file,
            library_cmds::task_concat, library_cmds::site_open, library_cmds::site_project_dir, library_cmds::site_open_project, library_cmds::site_snapshot,
            category_cmds::library_categories, category_cmds::category_save, category_cmds::category_delete, category_cmds::category_merge,
            category_cmds::category_reorder, category_cmds::asset_set_category, category_cmds::categorize_estimate, category_cmds::categorize_propose,
            category_cmds::categorize_apply, category_cmds::categorize_discard, category_cmds::categorize_rest, category_cmds::ai_tags_clear, category_cmds::llm_test, category_cmds::tts_test,
            agent_cmds::mcp_status, agent_cmds::agent_info, agent_cmds::mcp_config_plan, agent_cmds::mcp_config_write,
            agent_cmds::pick_folder, agent_cmds::export_skill, agent_cmds::preset_trial,
            comfyui_cmds::comfyui_status, comfyui_cmds::comfyui_scan, comfyui_cmds::comfyui_start, comfyui_cmds::comfyui_cancel, comfyui_cmds::comfyui_last_run,
            ext_cmds::extension_status, ext_cmds::extension_register, ext_cmds::extension_test,
            engine_status, engine_update, proxy_status, choose_entries,
            login::login_open, login::login_close, login::login_sites, login::login_logout,
            login::login_bar_state, login::login_done, login::login_cancel,
            task_cmds::task_cancel,
            remote_cmds::remote_status, remote_cmds::remote_enable, remote_cmds::remote_pairing, remote_cmds::remote_revoke,
            recorder_cmds::recorder_status, recorder_cmds::recorder_start,
            recorder_cmds::recorder_stop, recorder_cmds::recorder_list, recorder_cmds::recorder_import_file,
            recorder_cmds::recorder_preview_frame, recorder_cmds::recorder_replay_save,
            recorder_cmds::recorder_annotations_list, recorder_cmds::recorder_annotations_write,
            recorder_cmds::recorder_annotations_export, recorder_cmds::recorder_annotations_import,
            recorder_cmds::recorder_export_annotated, recorder_cmds::recorder_export_annotations,
            recorder_cmds::recorder_camera_ingest,
            recorder_cmds::recorder_transcribe, recorder_cmds::recorder_export_subtitled,
            recorder_cmds::recorder_export_subtitled_many, recorder_cmds::recorder_export_annotated_many,
            recorder_cmds::recorder_delete_many,
            recorder_cmds::recorder_sources, recorder_cmds::recorder_config,
            recorder_cmds::recorder_permissions, recorder_cmds::recorder_request_screen_permission,
            recorder_cmds::recorder_project_get, recorder_cmds::recorder_project_meta_get, recorder_cmds::recorder_project_transcribe, recorder_cmds::editor_export, recorder_cmds::editor_export_presets,
            editor_preview_cmds::editor_preview_open, editor_preview_cmds::editor_preview_play,
            editor_preview_cmds::editor_preview_pause, editor_preview_cmds::editor_preview_seek,
            editor_preview_cmds::editor_preview_scrub, editor_preview_cmds::editor_preview_step,
            editor_preview_cmds::editor_preview_frame, editor_preview_cmds::editor_preview_snapshot,
            editor_preview_cmds::editor_preview_state,
            editor_preview_cmds::editor_preview_stats, editor_preview_cmds::editor_preview_tick,
            editor_preview_cmds::editor_preview_audio, editor_preview_cmds::editor_preview_resize, editor_preview_cmds::editor_preview_close,
            editor_preview_cmds::editor_export_frame,
            editor_preview_cmds::editor_export_frame_save,
            recorder_cmds::recorder_project_asset_id, recorder_cmds::editor_project_from_asset, recorder_cmds::recorder_project_annotations_get, recorder_cmds::recorder_project_annotations_save,
            recorder_cmds::recorder_project_layers_get, recorder_cmds::recorder_project_layers_save,
            recorder_cmds::recorder_project_sequence_select, recorder_cmds::recorder_project_sequence_add,
            recorder_cmds::recorder_project_sequence_duplicate, recorder_cmds::recorder_project_sequence_delete,
            recorder_cmds::recorder_project_sequence_rename,
            recorder_cmds::recorder_project_media_import, recorder_cmds::recorder_project_media_probe, recorder_cmds::recorder_project_waveform,
            recorder_cmds::recorder_project_srt_pick, recorder_cmds::recorder_project_srt_read,
            recorder_cmds::recorder_project_srt_save, recorder_cmds::recorder_project_captions_get,
            recorder_cmds::recorder_project_templates_list, recorder_cmds::recorder_project_template_save,
            recorder_cmds::recorder_project_template_apply, recorder_cmds::recorder_project_template_delete,
            recorder_cmds::recorder_project_filmstrip,
            recorder_cmds::recorder_project_media_pick,
            recorder_cmds::recorder_probe_media,
            recorder_cmds::recorder_project_scene_markers,
            recorder_cmds::recorder_project_media_relink,
            recorder_cmds::recorder_project_detach_audio,
            recorder_cmds::recorder_project_silences, recorder_cmds::recorder_project_cut_silences,
            recorder_cmds::recorder_project_narrate,
            recorder_cmds::recorder_request_microphone_permission,
            recorder_cmds::recorder_open_screen_recording_settings,
            recorder_cmds::recorder_open_microphone_settings, recorder_cmds::recorder_open_camera_settings,
            recorder_cmds::recorder_relaunch,
            app_update::app_update_status, app_update::app_update_check, app_update::app_update_download, app_update::app_update_restart
        ]);
    move |invoke| {
        let (label, cmd) = (invoke.message.webview_ref().label().to_string(), invoke.message.command().to_string());
        if !login::allowed(&label, &cmd) {
            tracing::warn!("Refused {cmd} from {label}");
            invoke.resolver.reject(tr!("{cmd} isn't allowed here", cmd = cmd));
            return true;
        }
        handler(invoke)
    }
}

#[cfg(test)]
mod tests {
    use super::{route_of, split_point};

    #[test]
    fn routes() {
        // The routes core gives now
        assert_eq!(route_of("/library?asset=5"), "/library?asset=5");
        assert_eq!(route_of("/downloads?paste"), "/downloads?paste");
        assert_eq!(route_of("/extension"), "/extension");
        // The extension's "View in NexusVL" for a task (core FocusTarget::job): the downloads page understands ?t=
        let job = nexusvl_core::api::FocusTarget { page: Some("downloads".into()), job: Some(12), ..Default::default() };
        assert_eq!(route_of(&job.href().unwrap()), "/downloads?t=12");
        assert_eq!(route_of("/downloads?t=12"), "/downloads?t=12");
        // Old UI spellings are also recognised
        assert_eq!(route_of("app-library.html#asset=5"), "/library?asset=5");
        assert_eq!(route_of("app-downloads.html#paste"), "/downloads?paste");
        assert_eq!(route_of("app-downloads.html#t=12"), "/downloads?t=12");
        assert_eq!(route_of("app-agent.html"), "/agent");
        // Anything unrecognised goes to the downloads page
        assert_eq!(route_of("nowhere.html"), "/downloads");
    }

    #[test]
    fn split_point_guards() {
        // Mid-video split is fine and returns seconds
        assert_eq!(split_point(10.0, 5_000), Ok(5.0));
        // Edges and sub-0.05s pieces are rejected up front — the second
        // cut_ranges would fail with "No ranges to keep" (CODEX N1 edge)
        for ms in [0, 50, 10_000, -5] {
            assert!(split_point(10.0, ms).is_err(), "ms={ms}");
        }
        // Unknown/zero/negative duration can't be split
        for dur in [0.0, -1.0, f64::NAN] {
            assert!(split_point(dur, 5_000).is_err(), "dur={dur}");
        }
        // Pieces at/under the 0.05s floor are rejected (cut_ranges drops <= 0.05)
        assert!(split_point(10.0, 50).is_err());
        assert!(split_point(10.0, 9_999).is_err());
        // …just inside it is allowed
        assert!(split_point(10.0, 51).is_ok());
        assert!(split_point(10.0, 9_949).is_ok());
    }
}
