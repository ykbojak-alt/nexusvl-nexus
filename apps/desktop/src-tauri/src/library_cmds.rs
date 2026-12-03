//! Commands for the library page: a single asset, remove / move to Trash, send to AI, filmstrip, waveform,
//! the site subtitle list, picking an audio file, concatenation.

use super::{asset_path, e, App, R};
use nexusvl_core::library::Asset;
use nexusvl_core::tools::{run_ok, Tool};
use nexusvl_core::tr;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{Manager, State};

fn get(app: &App, id: i64) -> R<Asset> {
    app.core.lib.get(id).map_err(e)?.ok_or_else(|| tr!("Item not found"))
}

/// File modification time (seconds), so caches follow the file
fn stamp(p: &Path) -> u64 {
    std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0)
}

/// Delete the thumbnail only if it is in our own cache directory; never touch the user's own files
pub(crate) fn drop_thumb(app: &App, a: &Asset) {
    if let Some(t) = &a.thumb {
        if t.starts_with(&app.core.paths.thumbs) {
            let _ = std::fs::remove_file(t);
        }
    }
}

/// When opening `#asset=<id>`, this asset may not be in the page that has already loaded
#[tauri::command]
pub fn library_get(handle: tauri::AppHandle, app: State<App>, id: i64) -> R<Option<Asset>> {
    let a = app.core.lib.get(id).map_err(e)?;
    // Opening a single asset: allow the folder it lives in (for preview playback)
    crate::asset_scope::allow_assets(&handle, a.iter());
    Ok(a)
}

/// Remove only the record from the library, without touching the file (used when the file is already gone)
#[tauri::command]
pub fn library_remove(app: State<App>, id: i64) -> R<()> {
    let a = get(&app, id)?;
    app.core.lib.remove(id).map_err(e)?;
    drop_thumb(&app, &a);
    app.core.emit_library();
    Ok(())
}

/// Move the file to Trash, then remove it from the library
#[tauri::command]
pub async fn library_trash(app: State<'_, App>, id: i64) -> R<()> {
    let a = get(&app, id)?;
    if a.path.exists() {
        let p = a.path.clone();
        tokio::task::spawn_blocking(move || move_to_trash(&p)).await.map_err(e)?.map_err(trash_error)?;
    }
    app.core.lib.remove(id).map_err(e)?;
    drop_thumb(&app, &a);
    app.core.emit_library();
    Ok(())
}

/// The user-facing message when it cannot be moved: the name of that place follows the system (Trash on macOS, Recycle Bin on Windows and Linux; GNOME's and KDE's own wording applies).
/// On Linux external, network and read-only locations often have no Trash (the spec requires a .Trash-<uid> at that drive's root, and without it the move fails), so add a note on what to do
pub(crate) fn trash_error(x: trash::Error) -> String {
    if cfg!(target_os = "macos") {
        tr!("Couldn't move to Trash: {err}", err = x)
    } else if cfg!(windows) {
        tr!("Couldn't move to the Recycle Bin: {err}", err = x)
    } else {
        tr!("Couldn't move to the Trash: {err}. External and network drives may not have a Trash. You can delete the file in your file manager instead", err = x)
    }
}

pub(crate) fn move_to_trash(p: &Path) -> Result<(), trash::Error> {
    #[cfg(target_os = "macos")]
    {
        // The default Finder method triggers a "control Finder" permission request, so use NSFileManager directly
        use trash::macos::{DeleteMethod, TrashContextExtMacos};
        let mut ctx = trash::TrashContext::default();
        ctx.set_delete_method(DeleteMethod::NsFileManager);
        ctx.delete(p)
    }
    #[cfg(not(target_os = "macos"))]
    {
        trash::delete(p)
    }
}

/// Send to AI: prepare the transcript and keyframes and put them on the clipboard. Runs as a background task; the UI tracks progress by assetId.
/// An AI-written project inside a mirrored site (the extension's "clone into an editable project with AI" writes into project/): return its folder when present
#[tauri::command]
pub fn site_project_dir(app: State<App>, id: i64) -> R<Option<String>> {
    Ok(app.core.site_project_dir(id).map_err(e)?.map(|p| p.display().to_string()))
}

/// The first page's frozen snapshot inside a mirrored site (viewed when the original site's code cannot be replayed): return the path only when the file really exists; None if it was not saved (then the detail view hides the button)
#[tauri::command]
pub fn site_snapshot(app: State<App>, id: i64) -> R<Option<String>> {
    Ok(app.core.site_snapshot(id).map_err(e)?.map(|p| p.display().to_string()))
}

/// Preview the AI-written project: open it through the replay service (the entry URL first swaps in a cookie for the access token, then redirects to /__nexusvl/project/) in the default browser
#[tauri::command]
pub async fn site_open_project(app: State<'_, App>, id: i64) -> R<String> {
    let o = app.core.serve_site(id).await.map_err(e)?;
    let u = o.url("/__nexusvl/project/");
    tauri_plugin_opener::open_url(u.clone(), None::<&str>).map_err(e)?;
    Ok(u)
}

/// Open a mirrored site: start the replay service (nexusvl_core::site), open the first page in the default browser (the entry URL carries the access token), and return the URL
#[tauri::command]
pub async fn site_open(app: State<'_, App>, id: i64) -> R<String> {
    let url = app.core.open_site(id).await.map_err(e)?;
    tauri_plugin_opener::open_url(url.clone(), None::<&str>).map_err(e)?;
    Ok(url)
}

#[tauri::command]
pub async fn library_share(app: State<'_, App>, id: i64) -> R<Value> {
    let core = app.core.clone();
    let (a, _) = asset_path(&core, id)?;
    let c2 = core.clone();
    // Compute the task title separately first: tr!'s arguments are borrowed (&dyn Display, not Send), so they cannot be held across the .await below
    let title = tr!("Send “{title}” to AI", title = a.title);
    let r = core
        .run_task("share", title, Some(id), |rep| async move {
            let o = nexusvl_core::share::ShareOpts { asset_id: Some(id), copy: true, ..Default::default() };
            let b = nexusvl_core::share::share(&c2, o, |p, _| rep.pct(p)).await?;
            Ok(json!({"copied": b.copied, "dir": b.dir, "frames": b.frames.len(), "transcript": b.transcript_source}))
        })
        .await
        .map_err(e)?;
    if r["copied"] != json!(true) {
        return Err(tr!("Ready, but couldn't copy it to the clipboard"));
    }
    Ok(r)
}

/// The editor panel's filmstrip: take a few evenly spaced small frames, cached in the thumbnail directory.
#[tauri::command]
pub async fn library_frames(app: State<'_, App>, id: i64, n: Option<usize>) -> R<Vec<PathBuf>> {
    let core = app.core.clone();
    let (a, p) = asset_path(&core, id)?;
    let d = a.duration.filter(|d| *d > 0.0).ok_or_else(|| tr!("Couldn't tell how long this video is"))?;
    let n = n.unwrap_or(10).clamp(1, 30);
    let dir = core.paths.thumbs.join("strip").join(format!("{id}-{}-{n}", stamp(&p)));
    nexusvl_core::ffmpeg::strip_frames(&core.toolbox(), &p, d, &dir, n).await.map_err(e)
}

/// Audio waveform: `n` peaks in 0..1, cached as JSON.
#[tauri::command]
pub async fn library_waveform(app: State<'_, App>, id: i64, n: Option<usize>) -> R<Vec<f32>> {
    let core = app.core.clone();
    let (_, p) = asset_path(&core, id)?;
    let n = n.unwrap_or(48).clamp(8, 400);
    let cache = core.paths.thumbs.join("wave").join(format!("{id}-{}-{n}.json", stamp(&p)));
    if let Ok(v) = std::fs::read(&cache).map_err(e).and_then(|b| serde_json::from_slice::<Vec<f32>>(&b).map_err(e)) {
        return Ok(v);
    }
    let v = nexusvl_core::ffmpeg::peaks(&core.toolbox(), &p, n).await.map_err(e)?;
    if let Some(d) = cache.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(&cache, serde_json::to_vec(&v).unwrap_or_default());
    Ok(v)
}

/// Silence scan for auto-trim suggestions: silent spans + the keep-ranges
/// (non-silent, padded) for the asset's video. Cached like the waveform.
#[tauri::command]
pub async fn library_silence_scan(app: State<'_, App>, id: i64, pad: Option<f64>) -> R<Value> {
    let core = app.core.clone();
    let (a, p) = asset_path(&core, id)?;
    let duration = a.duration.filter(|d| *d > 0.0).ok_or_else(|| tr!("Couldn't tell how long this video is"))?;
    let pad = pad.unwrap_or(0.4).clamp(0.0, 5.0);
    let cache = core.paths.thumbs.join("silence").join(format!("{id}-{}-{pad}.json", stamp(&p)));
    if let Ok(v) = std::fs::read(&cache).map_err(e).and_then(|b| serde_json::from_slice::<Value>(&b).map_err(e)) {
        return Ok(v);
    }
    let silences = nexusvl_core::ffmpeg::detect_silence(&core.toolbox(), &p, -35.0, 0.5).await.map_err(e)?;
    let keep = nexusvl_core::ffmpeg::keep_ranges(duration, &silences, pad);
    let v = serde_json::json!({
        "duration": duration,
        "pad": pad,
        "silences": silences.iter().map(|s| serde_json::json!({"start": s.start, "end": if s.end.is_infinite() { duration } else { s.end }})).collect::<Vec<_>>(),
        "keep": keep.iter().map(|(a, b)| serde_json::json!({"start": a, "end": b})).collect::<Vec<_>>(),
    });
    if let Some(d) = cache.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(&cache, serde_json::to_vec(&v).unwrap_or_default());
    Ok(v)
}

/// Cache the check result for one minute, so the user need not restart NexusVL after installing the components
static CAPS: Mutex<Option<(Instant, bool, bool)>> = Mutex::new(None);

async fn capabilities(app: &App) -> (bool, bool) {
    if let Some((t, w, b)) = *CAPS.lock().unwrap() {
        if t.elapsed() < Duration::from_secs(60) {
            return (w, b);
        }
    }
    let tools = app.core.toolbox();
    let (w, b) = tokio::join!(nexusvl_core::subtitle::whisper_available(&tools), nexusvl_core::ffmpeg::has_filter(&tools, "subtitles"));
    *CAPS.lock().unwrap() = Some((Instant::now(), w, b));
    (w, b)
}

/// What the subtitle panel needs to know: which subtitles the site has (cached per asset), whether the file has audio,
/// and whether local recognition and burning are available.
#[tauri::command]
pub async fn subtitle_tracks(app: State<'_, App>, id: i64, refresh: Option<bool>) -> R<Value> {
    let core = app.core.clone();
    let a = get(&app, id)?;
    let url = if a.page.is_empty() { a.url.clone() } else { a.page.clone() };
    const KEY: &str = "subtitle_tracks";
    let cached = if refresh.unwrap_or(false) {
        None
    } else {
        core.lib.cache_get(id, KEY).map_err(e)?.and_then(|(v, at)| {
            let v: Value = serde_json::from_str(&v).ok()?;
            // Keep a successful read for a week; retry a failed one (network issues etc.) after an hour
            let ttl: i64 = if v["err"].is_null() { 7 * 86_400_000 } else { 3_600_000 };
            (nexusvl_core::util::now_ms() - at < ttl).then_some(v)
        })
    };
    let site = match cached {
        Some(v) => v,
        None => {
            let v = match nexusvl_core::subtitle::tracks(&core, &url).await {
                Ok(t) => json!({"tracks": t, "err": null}),
                Err(x) => json!({"tracks": [], "err": x.to_string()}),
            };
            core.lib.cache_set(id, KEY, &v.to_string()).map_err(e)?;
            v
        }
    };
    let has_audio = if a.exists { nexusvl_core::ffmpeg::probe(&core.toolbox(), &a.path).await.map(|p| p.has_audio).unwrap_or(true) } else { false };
    let (whisper, burn) = capabilities(&app).await;
    Ok(json!({"tracks": site["tracks"], "err": site["err"], "hasAudio": has_audio, "whisper": whisper, "canBurn": burn}))
}

/// Capture a single frame at the given time (ms) via ffmpeg -ss <time> -i <path> -frames:v 1 png → new image asset
#[tauri::command]
pub async fn library_snapshot(app: State<'_, App>, id: i64, time_ms: i64) -> R<Value> {
    let core = app.core.clone();
    let (asset, path) = asset_path(&core, id)?;
    let tools = core.toolbox();
    let p = PathBuf::from(&path);
    // ffmpeg -ss <time_ms/1000> -i <path> -frames:v 1 -f png <output-path>
    // Use core.paths.pictures (persistent) — import_file will persist the file
    let out_dir = core.paths.pictures.join("snapshots");
    tokio::fs::create_dir_all(&out_dir).await.ok();
    // Format: HH:MM:SS for uniqueness (avoid collisions in same second)
    let time_str = format!("{:02}:{:02}:{:02}", (time_ms / 3600000) % 24, (time_ms / 60000) % 60, (time_ms / 1000) % 60);
    let out_path = out_dir.join(format!("snapshot-{}-{}.png", id, time_str.replace(':', "-")));
    let mut c = tools.command(Tool::Ffmpeg).map_err(e)?;
    c.args([
        "-hide_banner", "-nostdin", "-y", "-loglevel", "error",
        "-ss", &format!("{:.3}", time_ms as f64 / 1000.0), "-i",
    ]).arg(&p).args([
        "-frames:v", "1", "-f", "png", "-vsync", "vfr",
        out_path.to_str().ok_or_else(|| tr!("Invalid output path"))?,
    ]);
    if run_ok(c).await.is_ok() && out_path.exists() {
        let nid = core.import_file(&out_path, None, Some(format!("{} ({})", asset.title, time_str))).await.map_err(e)?;
        Ok(json!({"assetId": nid, "path": out_path.to_string_lossy().to_string(), "timeMs": time_ms}))
    } else {
        Err(tr!("Couldn't capture snapshot"))
    }
}

/// "Swap in a different audio": pick an audio file from the computer (a video file works too; its audio is used)
#[tauri::command]
pub async fn pick_audio_file(app: tauri::AppHandle) -> R<Option<String>> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title(tr!("Choose audio"))
        .add_filter(tr!("Audio§file type in the audio file picker"), &["mp3", "m4a", "aac", "wav", "flac", "ogg", "opus", "aiff", "aif", "caf", "mp4", "mov", "m4v", "webm", "mkv"])
        .pick_file(move |f| {
            let _ = tx.send(f);
        });
    let Some(f) = rx.await.map_err(e)? else { return Ok(None) };
    Ok(Some(f.into_path().map_err(e)?.display().to_string()))
}

/// "Add media": pick a video/audio/image file from disk and register it in
/// the library. The file is referenced in place — the library indexes the
/// path, it doesn't own a copy (same as recorder imports).
#[tauri::command]
pub async fn library_import_file(app: tauri::AppHandle) -> R<Option<Value>> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title(tr!("Add media"))
        .add_filter(
            tr!("Media§file type in the media file picker"),
            &[
                "mp4", "m4v", "mov", "webm", "mkv", "avi", "wmv", "flv",
                "mp3", "wav", "aac", "m4a", "flac", "ogg", "opus", "aiff", "aif", "caf",
                "png", "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff",
            ],
        )
        .pick_file(move |f| {
            let _ = tx.send(f);
        });
    let Some(f) = rx.await.map_err(e)? else { return Ok(None) };
    let path = f.into_path().map_err(e)?;
    if !path.is_file() {
        return Err(tr!("The file is no longer there: {path}", path = path.display()));
    }
    let core = app.state::<App>().core.clone();
    let nid = core.import_file(&path, None, None).await.map_err(e)?;
    Ok(Some(json!({"assetId": nid, "path": path.display().to_string()})))
}

/// Concatenate: in the order of ids, place the result next to the first segment and add it to the library.
#[tauri::command]
pub async fn task_concat(app: State<'_, App>, ids: Vec<i64>) -> R<Value> {
    if ids.len() < 2 {
        return Err(tr!("Select at least two videos"));
    }
    let core = app.core.clone();
    let mut paths = vec![];
    for id in &ids {
        let (a, p) = asset_path(&core, *id)?;
        if a.kind != "video" {
            return Err(tr!("“{title}” isn't a video. Only videos can be combined", title = a.title));
        }
        paths.push(p);
    }
    let first = ids[0];
    let tools = core.toolbox();
    let n = paths.len();
    // Compute the task title separately first (as in library_share)
    let title = tr!("Combine {n} videos", n = n);
    let out = core
        .run_task("concat", title, Some(first), |rep| async move {
            let o = nexusvl_core::ffmpeg::concat(&tools, &paths, None, |x| rep.pct(x)).await?;
            Ok(json!(o))
        })
        .await
        .map_err(e)?;
    let out: PathBuf = serde_json::from_value(out).map_err(e)?;
    let nid = core.import_file(&out, Some(first), None).await.map_err(e)?;
    Ok(json!({"path": out, "assetId": nid}))
}
