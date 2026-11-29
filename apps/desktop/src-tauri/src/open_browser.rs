//! Open a URL in a specific browser (the "Browser extension" page and the "Open extensions page" item in onboarding; the URL is an internal page like chrome://extensions,
//! which the system's "open in default browser" does not handle, so the URL must be passed to the browser program as an argument).
//!
//! - macOS: `open -a <app name> <url>`, where the app name comes from the browser table (`app` in `native_host::browsers`).
//! - Windows: first check App Paths in the registry (chrome.exe, msedge.exe, ... registered when the browser is installed; only stable builds register), then look in the common install locations
//!   (under %LOCALAPPDATA%, %ProgramFiles%, %ProgramFiles(x86)%).
//! - Linux: commands on PATH (the official deb / rpm and each distribution name them differently, so try each in turn); for a Flatpak install, recognise the app id from the data directory in the browser table and use `flatpak run`.
//!
//! The browser table (which browsers, their names, data directories) lives in the core library; this module only handles "how to launch it". When the browser is not in the table we still try by id, just using the id as the name.

use nexusvl_core::native_host::Browser;
use nexusvl_core::tr;
#[cfg(not(target_os = "macos"))]
use std::path::PathBuf;

/// Open `url`. Returns a user-facing error when the browser can't be found or fails to start (the UI falls back to "copy the URL + reveal the extension folder")
pub fn open(id: &str, browser: Option<&Browser>, url: &str) -> Result<(), String> {
    let name = browser.map(|b| b.name).unwrap_or(id);
    let not_found = || tr!("Couldn't find {name}. Install it first, or choose another browser", name = name);
    #[cfg(target_os = "macos")]
    {
        let b = browser.ok_or_else(not_found)?;
        // The app bundle name with .app stripped is the name `open -a` expects
        let app = b.app.trim_end_matches(".app");
        let ok = std::process::Command::new("open").args(["-a", app, url]).status().map(|s| s.success()).unwrap_or(false);
        if ok {
            Ok(())
        } else {
            Err(not_found())
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let (program, mut args) = command(id, browser).ok_or_else(not_found)?;
        args.push(url.into());
        tracing::info!("Opening {url} with {}", program.display());
        let mut child = std::process::Command::new(&program).args(&args).spawn().map_err(|err| {
            tracing::warn!("Failed to start {}: {err}", program.display());
            not_found()
        })?;
        // When the browser is already running, the newly launched process hands the URL to the running one and exits: wait on it in the background so no zombie process is left behind
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
}

/// The program to run and its arguments (the URL is appended at the end)
#[cfg(windows)]
fn command(id: &str, _browser: Option<&Browser>) -> Option<(PathBuf, Vec<String>)> {
    // (Name registered in App Paths (only stable builds have it), path relative to the install location)
    let (registered, rel): (Option<&str>, &[&str]) = match id {
        "chrome" => (Some("chrome.exe"), &[r"Google\Chrome\Application\chrome.exe"]),
        "chrome-beta" => (None, &[r"Google\Chrome Beta\Application\chrome.exe"]),
        "chrome-dev" => (None, &[r"Google\Chrome Dev\Application\chrome.exe"]),
        "chrome-canary" => (None, &[r"Google\Chrome SxS\Application\chrome.exe"]),
        "chromium" => (None, &[r"Chromium\Application\chrome.exe"]),
        "edge" => (Some("msedge.exe"), &[r"Microsoft\Edge\Application\msedge.exe"]),
        "edge-beta" => (None, &[r"Microsoft\Edge Beta\Application\msedge.exe"]),
        "edge-dev" => (None, &[r"Microsoft\Edge Dev\Application\msedge.exe"]),
        "edge-canary" => (None, &[r"Microsoft\Edge SxS\Application\msedge.exe"]),
        "brave" => (Some("brave.exe"), &[r"BraveSoftware\Brave-Browser\Application\brave.exe"]),
        "brave-beta" => (None, &[r"BraveSoftware\Brave-Browser-Beta\Application\brave.exe"]),
        "brave-nightly" => (None, &[r"BraveSoftware\Brave-Browser-Nightly\Application\brave.exe"]),
        "vivaldi" => (Some("vivaldi.exe"), &[r"Vivaldi\Application\vivaldi.exe"]),
        "opera" => (Some("opera.exe"), &[r"Programs\Opera\opera.exe", r"Opera\opera.exe"]),
        "opera-gx" => (None, &[r"Programs\Opera GX\opera.exe", r"Opera GX\opera.exe"]),
        _ => return None,
    };
    if let Some(p) = registered.and_then(app_path) {
        return Some((p, vec![]));
    }
    let bases: Vec<PathBuf> = ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"].iter().filter_map(std::env::var_os).map(PathBuf::from).collect();
    bases.iter().flat_map(|b| rel.iter().map(move |r| b.join(r))).find(|p| p.is_file()).map(|p| (p, vec![]))
}

/// The default value of the registry `...\CurrentVersion\App Paths\<exe>` (current user first, then the whole machine)
#[cfg(windows)]
fn app_path(exe: &str) -> Option<PathBuf> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;
    let key = format!(r"Software\Microsoft\Windows\CurrentVersion\App Paths\{exe}");
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().find_map(|hive| {
        let v: String = RegKey::predef(hive).open_subkey(&key).ok()?.get_value("").ok()?;
        let p = PathBuf::from(v.trim().trim_matches('"'));
        p.is_file().then_some(p)
    })
}

/// Linux: a Flatpak install (data directory under ~/.var/app/<app id>/) uses `flatpak run <app id>`; the rest look up commands on PATH
#[cfg(all(unix, not(target_os = "macos")))]
fn command(id: &str, browser: Option<&Browser>) -> Option<(PathBuf, Vec<String>)> {
    if let Some(app_id) = browser.and_then(|b| flatpak_id(&b.root)) {
        let flatpak = nexusvl_core::tools::which("flatpak")?;
        return Some((flatpak, vec!["run".into(), app_id]));
    }
    let names: &[&str] = match id {
        "chrome" => &["google-chrome-stable", "google-chrome"],
        "chrome-beta" => &["google-chrome-beta"],
        "chrome-dev" => &["google-chrome-unstable", "google-chrome-dev"],
        "chromium" => &["chromium", "chromium-browser"],
        "edge" => &["microsoft-edge-stable", "microsoft-edge"],
        "edge-beta" => &["microsoft-edge-beta"],
        "edge-dev" => &["microsoft-edge-dev"],
        "brave" => &["brave-browser", "brave-browser-stable", "brave"],
        "brave-beta" => &["brave-browser-beta"],
        "brave-nightly" => &["brave-browser-nightly"],
        "vivaldi" => &["vivaldi-stable", "vivaldi"],
        "vivaldi-snapshot" => &["vivaldi-snapshot"],
        "opera" => &["opera"],
        "opera-beta" => &["opera-beta"],
        "opera-developer" => &["opera-developer"],
        _ => return None,
    };
    names.iter().find_map(|n| nexusvl_core::tools::which(n)).map(|p| (p, vec![]))
}

/// `~/.var/app/com.google.Chrome/config/google-chrome` -> `com.google.Chrome`
#[cfg(all(unix, not(target_os = "macos")))]
fn flatpak_id(root: &std::path::Path) -> Option<String> {
    let parts: Vec<_> = root.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    let i = parts.windows(2).position(|w| w[0] == ".var" && w[1] == "app")?;
    parts.get(i + 2).filter(|s| !s.is_empty()).cloned()
}

#[cfg(all(test, all(unix, not(target_os = "macos"))))]
mod tests {
    #[test]
    fn flatpak_ids() {
        use std::path::Path;
        assert_eq!(super::flatpak_id(Path::new("/home/a/.var/app/com.google.Chrome/config/google-chrome")).as_deref(), Some("com.google.Chrome"));
        assert_eq!(super::flatpak_id(Path::new("/home/a/.config/google-chrome")), None);
    }
}
