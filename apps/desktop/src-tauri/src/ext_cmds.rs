//! Browser-extension related: register the Native Messaging host at startup, plus the connection status and test for the "Browser extension" page.

use crate::App;
use nexusvl_core::native_host::{self, Install};
use nexusvl_core::tr;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use tauri::State;

/// The host program: `nexusvl` next to the desktop app (a sidecar in release, target/<profile>/nexusvl in development).
/// Linux AppImage: an AppImage runtime is mounted under /tmp/.mount_xxx/ and is gone as soon as NexusVL exits, so the browser manifest cannot point there;
/// in that case copy nexusvl to `host/` in the data directory and register that. The host normally only forwards to the desktop app and, when the desktop app is closed, launches the AppImage via app_path;
/// when the desktop app is closed the host reads video info using the auto-updated yt-dlp (in the data directory); it cannot reach the bundled one
fn cli(data: &Path) -> Option<PathBuf> {
    let exe = native_host::cli_next_to(&std::env::current_exe().ok()?)?;
    #[cfg(target_os = "linux")]
    if let Some(mount) = std::env::var_os("APPDIR").map(PathBuf::from).filter(|_| std::env::var_os("APPIMAGE").is_some()) {
        if exe.starts_with(&mount) {
            return copy_host(&exe, &data.join("host")).map_err(|e| tracing::warn!("Failed to copy the extension host to the data directory: {e}")).ok();
        }
    }
    let _ = data;
    Some(exe)
}

/// Re-copy only when the content differs (a new AppImage version): write a temp file and rename it, so a running host never reads a half file
#[cfg(target_os = "linux")]
fn copy_host(exe: &Path, dir: &Path) -> std::io::Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let dst = dir.join("nexusvl");
    let new = std::fs::read(exe)?;
    if std::fs::read(&dst).ok().as_deref() != Some(new.as_slice()) {
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join(".nexusvl.tmp");
        std::fs::write(&tmp, &new)?;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
        std::fs::rename(&tmp, &dst)?;
    }
    Ok(dst)
}

/// Linux AppImage: the extension folder the user "loads unpacked" cannot be in /tmp/.mount_xxx/ (it is gone as soon as NexusVL exits and the browser cannot find the extension on its next start).
/// Copy it to `extension/` in the data directory like the host, re-copying only when a new AppImage version changes the content; the extension notices NexusVL updated and reloads itself from there.
/// When it is not an AppImage, return the bundled copy as-is
pub fn stable_extension_dir(bundled: PathBuf, data: &Path) -> PathBuf {
    #[cfg(target_os = "linux")]
    if let Some(mount) = std::env::var_os("APPDIR").map(PathBuf::from).filter(|_| std::env::var_os("APPIMAGE").is_some()) {
        if bundled.starts_with(&mount) {
            return match copy_extension(&bundled, &data.join("extension")) {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!("Failed to copy the extension folder to the data directory: {e}");
                    bundled
                }
            };
        }
    }
    let _ = data;
    bundled
}

/// The relative path and content of every file in a folder, sorted by path (the extension folder is a few MB, so compare the whole thing)
#[cfg(target_os = "linux")]
fn tree(dir: &Path) -> std::io::Result<Vec<(PathBuf, Vec<u8>)>> {
    fn walk(root: &Path, d: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) -> std::io::Result<()> {
        for e in std::fs::read_dir(d)? {
            let e = e?;
            let p = e.path();
            if e.file_type()?.is_dir() {
                walk(root, &p, out)?;
            } else {
                out.push((p.strip_prefix(root).unwrap_or(&p).to_path_buf(), std::fs::read(&p)?));
            }
        }
        Ok(())
    }
    let mut out = vec![];
    walk(dir, dir, &mut out)?;
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// Re-copy only when the content differs: copy into a temp folder first, then swap it in for the old one
#[cfg(target_os = "linux")]
fn copy_extension(src: &Path, dst: &Path) -> std::io::Result<PathBuf> {
    let new = tree(src)?;
    if tree(dst).ok().as_ref() == Some(&new) {
        return Ok(dst.to_path_buf());
    }
    let parent = dst.parent().unwrap_or(Path::new("."));
    let tmp = parent.join(".extension.tmp");
    let old = parent.join(".extension.old");
    let _ = std::fs::remove_dir_all(&tmp);
    let _ = std::fs::remove_dir_all(&old);
    for (rel, bytes) in &new {
        let p = tmp.join(rel);
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(p, bytes)?;
    }
    if dst.exists() {
        std::fs::rename(dst, &old)?;
    }
    std::fs::rename(&tmp, dst)?;
    let _ = std::fs::remove_dir_all(&old);
    tracing::info!("Extension folder updated: {}", dst.display());
    Ok(dst.to_path_buf())
}

fn install_opts(data: &Path) -> Option<Install> {
    let mut o = Install::new(cli(data)?, data.to_path_buf());
    // Portable mode: the host must use the same data directory too, so it can find this desktop app
    o.env_home = std::env::var_os("CAPTAE_HOME").map(PathBuf::from);
    Some(o)
}

/// Called at startup: rewrite the manifest if it is missing or points to another program. Does nothing when nexusvl cannot be found (only the desktop app was built).
pub fn register_native_host(data: &Path) {
    let Some(o) = install_opts(data) else {
        tracing::warn!("Couldn't find the nexusvl command-line tool; the browser extension can't reach the desktop app for now");
        return;
    };
    match native_host::ensure(&o) {
        Ok(true) => tracing::info!("Registered the browser-extension host: {}", o.exe.display()),
        Ok(false) => {}
        Err(e) => tracing::warn!("Failed to register the browser-extension host: {e}"),
    }
}

fn host_status(data: &Path) -> Value {
    match install_opts(data) {
        Some(o) => json!(native_host::status(&o)),
        None => json!({"ok": false, "missing": true}),
    }
}

/// Extension connection status: a hello within the last two minutes counts as connected. `host` is the host registration status.
#[tauri::command]
pub fn extension_status(app: State<App>) -> Value {
    let mut v = json!(app.core.extension_status());
    v["host"] = host_status(&app.core.paths.data);
    v
}

/// Re-register the host (the "Fix" button on the "Browser extension" page).
#[tauri::command]
pub fn extension_register(app: State<App>) -> Result<Value, String> {
    let o = install_opts(&app.core.paths.data).ok_or_else(|| tr!("Couldn't find the nexusvl command-line tool"))?;
    native_host::install(&o).map_err(|e| e.to_string())?;
    Ok(host_status(&app.core.paths.data))
}

/// Test the connection: launch the host like a browser, send a hello, and see whether it can find this desktop app.
/// Whether the extension itself is connected is in `extension_status` (the desktop app cannot reach out to the extension).
/// As long as the host program is there (registered with at least one browser) it is actually called once; a browser being installed but unregistered does not affect whether others work,
/// the registration status is still in `host`, and the page reports which browser is unregistered separately.
#[tauri::command]
pub async fn extension_test(app: State<'_, App>) -> Result<Value, String> {
    let data = app.core.paths.data.clone();
    let mut v = json!({"host": host_status(&data)});
    let wrapper = match install_opts(&data).map(|o| o.wrapper()) {
        Some(w) if w.is_file() => w,
        _ => {
            v["reply"] = Value::Null;
            v["error"] = json!(tr!("The connector isn't registered yet"));
            v["extension"] = json!(app.core.extension_status());
            return Ok(v);
        }
    };
    match talk(&wrapper).await {
        Ok(r) => {
            v["reply"] = r;
            v["error"] = Value::Null;
        }
        Err(e) => {
            v["reply"] = Value::Null;
            v["error"] = json!(e);
        }
    }
    v["extension"] = json!(app.core.extension_status());
    Ok(v)
}

async fn talk(wrapper: &Path) -> Result<Value, String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut c = tokio::process::Command::new(wrapper);
    c.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).kill_on_drop(true);
    nexusvl_core::tools::no_window(&mut c);
    let mut child = c.spawn().map_err(|e| tr!("Couldn't start the connector: {err}", err = e))?;
    let mut buf = vec![];
    native_host::write_msg(&mut buf, &json!({"id": 1, "type": "hello", "test": true})).map_err(|e| e.to_string())?;
    let mut stdin = child.stdin.take().ok_or_else(|| tr!("Couldn't write to the connector"))?;
    stdin.write_all(&buf).await.map_err(|e| e.to_string())?;
    let mut out = child.stdout.take().ok_or_else(|| tr!("Couldn't read from the connector"))?;
    let read = async {
        let mut len = [0u8; 4];
        out.read_exact(&mut len).await?;
        let mut b = vec![0u8; u32::from_ne_bytes(len) as usize];
        out.read_exact(&mut b).await?;
        Ok::<_, std::io::Error>(b)
    };
    let b = tokio::time::timeout(std::time::Duration::from_secs(8), read).await.map_err(|_| tr!("The connector didn't respond"))?.map_err(|e| tr!("The connector quit early: {err}", err = e))?;
    drop(stdin);
    let _ = child.kill().await;
    let v: Value = serde_json::from_slice(&b).map_err(|e| e.to_string())?;
    if v["ok"] != true {
        // The host writes its error in the language of the same settings, so pass it to the UI as-is; use this line when it gives no reason
        return Err(v["error"].as_str().map(str::to_string).unwrap_or_else(|| tr!("The connector returned an error")));
    }
    Ok(v["data"].clone())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn extension_copy_follows_new_bundle() {
        let d = tempfile::tempdir().unwrap();
        let (src, dst) = (d.path().join("mount/extension"), d.path().join("data/extension"));
        std::fs::create_dir_all(src.join("lib")).unwrap();
        std::fs::write(src.join("manifest.json"), br#"{"version":"0.2.0"}"#).unwrap();
        std::fs::write(src.join("lib/a.js"), b"1").unwrap();
        assert_eq!(copy_extension(&src, &dst).unwrap(), dst);
        assert_eq!(std::fs::read(dst.join("lib/a.js")).unwrap(), b"1");
        // New version: one file changed and one file deleted
        std::fs::write(src.join("manifest.json"), br#"{"version":"0.3.0"}"#).unwrap();
        std::fs::remove_file(src.join("lib/a.js")).unwrap();
        std::fs::write(src.join("b.js"), b"2").unwrap();
        copy_extension(&src, &dst).unwrap();
        assert_eq!(std::fs::read_to_string(dst.join("manifest.json")).unwrap(), r#"{"version":"0.3.0"}"#);
        assert!(!dst.join("lib/a.js").exists());
        assert!(dst.join("b.js").exists());
        assert!(!d.path().join("data/.extension.tmp").exists() && !d.path().join("data/.extension.old").exists());
    }
}
