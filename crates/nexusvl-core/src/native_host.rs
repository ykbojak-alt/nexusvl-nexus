//! Native Messaging. 
//!
//! - : Chromium (Chrome Beta/Dev/Canary, Chrome for Testing, Chromium, 
//! Edge Beta/Dev/Canary, Brave, Vivaldi, Opera, Opera GX, Arc, Aside; Windows ), 
//! , `nexusvl native-host`. 
//! , ; `nexusvl install-native-host`. 
//! - : `nexusvl native-host`, 4 () JSON. 
//! , " AI". 
//! - : (macOS: `proc_pidpath`), 16 , 
//! (, Arc, Aside Chrome). 
//!
//! Firefox(). 

use crate::api::{Client, FocusTarget};
use crate::config::{Paths, Settings};
use crate::library::Library;
use crate::model::{AddRequest, JobAction};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const HOST_NAME: &str = "app.nexusvl.bridge";
/// ID, manifest.json `key`. ID , --extension-id. 
pub const CHROME_EXTENSION_ID: &str = "docjnhebpmdchlahmhkjladmehlcfkcp";

// ------------------------------------------------------------------ Registration

#[derive(Debug, Clone)]
pub struct Install {
 /// `nexusvl` 
    pub exe: PathBuf,
 /// , (Windows: )
    pub data: PathBuf,
    /// The user's home directory, where the browsers' configs live
    pub home: PathBuf,
    pub ext_id: Option<String>,
 /// true: ; false: ( Chrome)
    pub all: bool,
 /// (CAPTAE_HOME): , 
    pub env_home: Option<PathBuf>,
 ///.app (), /Applications ~/Applications( macOS )
    pub app_dirs: Vec<PathBuf>,
 /// Windows: HKCU. None HKCU (); `Software\NexusVLTest\...`, 
    pub reg_prefix: Option<String>,
}

impl Install {
    pub fn new(exe: PathBuf, data: PathBuf) -> Install {
        let home = home_dir();
        let app_dirs = if cfg!(target_os = "macos") { vec![PathBuf::from("/Applications"), home.join("Applications")] } else { vec![] };
        Install { exe, data, home, ext_id: None, all: false, env_home: None, app_dirs, reg_prefix: None }
    }
    fn ext_id(&self) -> &str {
        self.ext_id.as_deref().unwrap_or(CHROME_EXTENSION_ID)
    }
 /// Windows nexusvl.exe( `chrome-extension://.../` , native-host), 
 ///.bat:.bat cmd.exe, ,. ( CAPTAE_HOME).bat
    fn direct(&self) -> bool {
        cfg!(windows) && self.env_home.is_none()
    }
 /// `path` : , (Windows )nexusvl.exe 
    pub fn wrapper(&self) -> PathBuf {
        if self.direct() {
            return self.exe.clone();
        }
        self.data.join(if cfg!(windows) { "nexusvl-native-host.bat" } else { "nexusvl-native-host" })
    }
 /// Windows: , , 
    pub fn win_manifest(&self) -> PathBuf {
        self.data.join(format!("{HOST_NAME}.json"))
    }
 /// (Windows )
    fn manifests_of(&self, b: &Browser) -> Vec<PathBuf> {
        if cfg!(windows) {
            vec![self.win_manifest()]
        } else {
            b.manifests()
        }
    }
 /// Flatpak ( `Sandbox::Flatpak`)
    fn wrapper_of(&self, b: &Browser) -> PathBuf {
        match &b.sandbox {
            Some(Sandbox::Flatpak(_)) => b.dirs[0].join("nexusvl-native-host"),
            _ => self.wrapper(),
        }
    }
}

pub fn home_dir() -> PathBuf {
    crate::util::home_dir()
}

/// (Linux)
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "id", rename_all = "lowercase")]
pub enum Sandbox {
 /// Flatpak ( id, com.google.Chrome). , nexusvl: 
 /// (`~/.var/app/<id>/...`), `flatpak-spawn --host` nexusvl. 
 /// `org.freedesktop.Flatpak` , Flathub , : 
 /// `flatpak override --user --talk-name=org.freedesktop.Flatpak <id>`(KeePassXC, 1Password ). 
 /// NexusVL : 
    Flatpak(&'static str),
 /// Snap Chromium: `~/snap/chromium/common/chromium/NativeMessagingHosts`. , 
 /// ; ( Snap ), 
    Snap,
}

#[derive(Debug, Clone, Serialize)]
pub struct Browser {
    /// chrome / chrome-beta / edge / brave / vivaldi / opera / arc / aside / chrome-flatpak …
    pub id: &'static str,
    pub name: &'static str,
    /// The browser's default user-data directory
    pub root: PathBuf,
 /// (macOS, Linux). ; Opera Chrome ,. Windows ()
    pub dirs: Vec<PathBuf>,
 /// (macOS), 
    pub app: &'static str,
 /// Windows: HKCU (, )
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<&'static str>,
 /// Windows, Linux: (; , `exe()`)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub exes: Vec<PathBuf>,
 /// Windows, Linux: (, , `*` ), `browser_of_path`
    #[serde(skip)]
    pub marks: Vec<&'static str>,
 /// (Linux Flatpak, Snap)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<Sandbox>,
}

impl Browser {
    pub fn manifest(&self) -> PathBuf {
        self.dirs.first().map(|d| d.join(format!("{HOST_NAME}.json"))).unwrap_or_default()
    }
    pub fn manifests(&self) -> Vec<PathBuf> {
        self.dirs.iter().map(|d| d.join(format!("{HOST_NAME}.json"))).collect()
    }
 /// : ( `Local State`),.app / (Flatpak, Snap ). 
 /// : 1Password NativeMessagingHosts. 
    pub fn installed(&self, app_dirs: &[PathBuf]) -> bool {
        self.root.join("Local State").is_file() || (!self.app.is_empty() && app_dirs.iter().any(|d| d.join(self.app).exists())) || self.exes.iter().any(|p| p.is_file())
    }
 /// (Windows, Linux; None),. 
 /// Flatpak (`exes` ), None: `flatpak run <id>` 
    pub fn exe(&self) -> Option<PathBuf> {
        if matches!(self.sandbox, Some(Sandbox::Flatpak(_))) {
            return None;
        }
        self.exes.iter().find(|p| p.is_file()).cloned()
    }
}

/// Linux: Flatpak (, )
#[cfg(all(unix, not(target_os = "macos")))]
fn flatpak_installed(home: &Path, id: &str) -> Vec<PathBuf> {
    vec![home.join(".local/share/flatpak/app").join(id).join("current/active/metadata"), PathBuf::from("/var/lib/flatpak/app").join(id).join("current/active/metadata")]
}

/// Where each browser reads the host manifest from.
///
/// macOS(Chromium macOS : + NativeMessagingHosts): 
/// - Arc `Arc/User Data`(1Password, passvalet , 2026-11-23 )
/// - Opera Chrome (Opera ); Anthropic, OpenAI `com.operasoftware.Opera`, 
/// - Chrome for Testing Chromium (chromium-extensions 2025-08 ), 
/// - Aside: `Aside/NativeMessagingHosts`
///
/// Windows( NexusVL , HKCU. 2026-11-24 Chromium 
/// `chrome/browser/extensions/api/messaging/launch_context_win.cc` ): 
/// - Chrome (, Beta, Dev, Canary) `Software\Google\Chrome\NativeMessagingHosts`(, )
/// - Google Chromium (Chromium, Brave, Vivaldi, Opera, Arc) `Software\Chromium\NativeMessagingHosts`, 
/// Chrome ; Brave (brave-core , Brave 2022 )
/// - Edge `Software\Microsoft\Edge\NativeMessagingHosts`, Chromium, Chrome ( Native messaging )
/// -.exe ( cmd.exe, crbug.com/41084583), `chrome-extension://<id>/` `--parent-window=<>`
///
/// Linux(`~/.config/<>/NativeMessagingHosts`): 
/// - Chrome Dev google-chrome-unstable; Edge Beta / Dev microsoft-edge-beta / -dev
/// - Brave (brave_main_delegate.cc)"", Opera Chrome : 
/// - Flatpak, Snap `Sandbox`
pub fn browsers(home: &Path) -> Vec<Browser> {
    #[cfg(target_os = "macos")]
    {
        let s = home.join("Library/Application Support");
        let nmh = |p: &str| s.join(p).join("NativeMessagingHosts");
        let mk = |id, name, root: &str, app, also: &[&str]| {
            let mut dirs = vec![nmh(root)];
            dirs.extend(also.iter().map(|a| nmh(a)));
            Browser { id, name, root: s.join(root), dirs, app, keys: vec![], exes: vec![], marks: vec![], sandbox: None }
        };
        vec![
            mk("chrome", "Chrome", "Google/Chrome", "Google Chrome.app", &[]),
            mk("chrome-beta", "Chrome Beta", "Google/Chrome Beta", "Google Chrome Beta.app", &[]),
            mk("chrome-dev", "Chrome Dev", "Google/Chrome Dev", "Google Chrome Dev.app", &[]),
            mk("chrome-canary", "Chrome Canary", "Google/Chrome Canary", "Google Chrome Canary.app", &[]),
            mk("chrome-for-testing", "Chrome for Testing", "Google/Chrome for Testing", "Google Chrome for Testing.app", &["Chromium"]),
            mk("chromium", "Chromium", "Chromium", "Chromium.app", &[]),
            mk("edge", "Edge", "Microsoft Edge", "Microsoft Edge.app", &[]),
            mk("edge-beta", "Edge Beta", "Microsoft Edge Beta", "Microsoft Edge Beta.app", &[]),
            mk("edge-dev", "Edge Dev", "Microsoft Edge Dev", "Microsoft Edge Dev.app", &[]),
            mk("edge-canary", "Edge Canary", "Microsoft Edge Canary", "Microsoft Edge Canary.app", &[]),
            mk("brave", "Brave", "BraveSoftware/Brave-Browser", "Brave Browser.app", &[]),
            mk("vivaldi", "Vivaldi", "Vivaldi", "Vivaldi.app", &[]),
            mk("opera", "Opera", "com.operasoftware.Opera", "Opera.app", &["Google/Chrome"]),
            mk("opera-gx", "Opera GX", "com.operasoftware.OperaGX", "Opera GX.app", &["Google/Chrome"]),
            mk("arc", "Arc", "Arc/User Data", "Arc.app", &[]),
            mk("aside", "Aside", "Aside", "Aside.app", &[]),
        ]
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let c = home.join(".config");
        let nmh = |p: &Path| p.join("NativeMessagingHosts");
        let mk = |id, name, root: PathBuf, also: &[&str], exes: &[&str], marks: Vec<&'static str>| {
            let mut dirs = vec![nmh(&root)];
            dirs.extend(also.iter().map(|a| nmh(&c.join(a))));
            Browser { id, name, root, dirs, app: "", keys: vec![], exes: exes.iter().map(PathBuf::from).collect(), marks, sandbox: None }
        };
 // Flatpak : ~/.var/app/<id>/config/<> ; , "" Flatpak 
        let flat = |id, name, app_id: &'static str, sub: &str| {
            let root = home.join(".var/app").join(app_id).join("config").join(sub);
            Browser { id, name, dirs: vec![nmh(&root)], root, app: "", keys: vec![], exes: flatpak_installed(home, app_id), marks: vec![], sandbox: Some(Sandbox::Flatpak(app_id)) }
        };
        vec![
            mk("chrome", "Chrome", c.join("google-chrome"), &[], &["/opt/google/chrome/chrome"], vec!["/opt/google/chrome/chrome"]),
            mk("chrome-beta", "Chrome Beta", c.join("google-chrome-beta"), &[], &["/opt/google/chrome-beta/chrome"], vec!["/opt/google/chrome-beta/chrome"]),
            mk("chrome-dev", "Chrome Dev", c.join("google-chrome-unstable"), &[], &["/opt/google/chrome-unstable/chrome"], vec!["/opt/google/chrome-unstable/chrome"]),
            mk(
                "chromium",
                "Chromium",
                c.join("chromium"),
                &[],
                &["/usr/lib/chromium/chromium", "/usr/lib/chromium-browser/chromium-browser", "/usr/lib64/chromium-browser/chromium-browser"],
                vec!["/usr/lib/chromium/chromium", "/usr/lib/chromium-browser/chromium-browser", "/usr/lib64/chromium-browser/chromium-browser", "/usr/lib/chromium/chrome"],
            ),
            mk("edge", "Edge", c.join("microsoft-edge"), &[], &["/opt/microsoft/msedge/msedge"], vec!["/opt/microsoft/msedge/msedge"]),
            mk("edge-beta", "Edge Beta", c.join("microsoft-edge-beta"), &[], &["/opt/microsoft/msedge-beta/msedge"], vec!["/opt/microsoft/msedge-beta/msedge"]),
            mk("edge-dev", "Edge Dev", c.join("microsoft-edge-dev"), &[], &["/opt/microsoft/msedge-dev/msedge"], vec!["/opt/microsoft/msedge-dev/msedge"]),
            mk("brave", "Brave", c.join("BraveSoftware/Brave-Browser"), &["google-chrome"], &["/opt/brave.com/brave/brave"], vec!["/opt/brave.com/brave/brave", "/opt/brave.com/brave-beta/brave"]),
            mk("vivaldi", "Vivaldi", c.join("vivaldi"), &[], &["/opt/vivaldi/vivaldi-bin"], vec!["/opt/vivaldi/vivaldi-bin", "/opt/vivaldi-snapshot/vivaldi-bin"]),
            mk(
                "opera",
                "Opera",
                c.join("opera"),
                &["google-chrome"],
                &["/usr/lib/x86_64-linux-gnu/opera/opera", "/usr/lib64/opera/opera"],
                vec!["/usr/lib/x86_64-linux-gnu/opera/opera", "/usr/lib64/opera/opera", "/snap/opera/*/usr/lib/x86_64-linux-gnu/opera/opera"],
            ),
            flat("chrome-flatpak", "Chrome (Flatpak)", "com.google.Chrome", "google-chrome"),
            flat("chromium-flatpak", "Chromium (Flatpak)", "org.chromium.Chromium", "chromium"),
            flat("brave-flatpak", "Brave (Flatpak)", "com.brave.Browser", "BraveSoftware/Brave-Browser"),
            flat("edge-flatpak", "Edge (Flatpak)", "com.microsoft.Edge", "microsoft-edge"),
            {
                let root = home.join("snap/chromium/common/chromium");
                Browser {
                    id: "chromium-snap",
                    name: "Chromium (Snap)",
                    dirs: vec![nmh(&root)],
                    root,
                    app: "",
                    keys: vec![],
                    exes: vec![PathBuf::from("/snap/bin/chromium")],
                    marks: vec!["/snap/chromium/*/usr/lib/chromium-browser/chrome"],
                    sandbox: Some(Sandbox::Snap),
                }
            },
        ]
    }
    #[cfg(windows)]
    {
        const CHROME: &str = r"Software\Google\Chrome\NativeMessagingHosts";
        const CHROMIUM: &str = r"Software\Chromium\NativeMessagingHosts";
        const EDGE: &str = r"Software\Microsoft\Edge\NativeMessagingHosts";
        let local = home.join("AppData").join("Local");
        let roaming = home.join("AppData").join("Roaming");
        let pf: Vec<PathBuf> = ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"].iter().filter_map(std::env::var_os).map(PathBuf::from).chain([PathBuf::from(r"C:\Program Files"), PathBuf::from(r"C:\Program Files (x86)")]).collect();
 // "Program Files"() %LOCALAPPDATA%()
        let exes = |rel: &str| -> Vec<PathBuf> { pf.iter().chain(std::iter::once(&local)).map(|d| d.join(rel)).collect() };
        let mk = |id, name, root: PathBuf, keys: Vec<&'static str>, exe: &str, marks: Vec<&'static str>| Browser { id, name, root, dirs: vec![], app: "", keys, exes: exes(exe), marks, sandbox: None };
        vec![
            mk("chrome", "Chrome", local.join(r"Google\Chrome\User Data"), vec![CHROME], r"Google\Chrome\Application\chrome.exe", vec!["google/chrome/application/chrome.exe"]),
            mk("chrome-beta", "Chrome Beta", local.join(r"Google\Chrome Beta\User Data"), vec![CHROME], r"Google\Chrome Beta\Application\chrome.exe", vec!["google/chrome beta/application/chrome.exe"]),
            mk("chrome-dev", "Chrome Dev", local.join(r"Google\Chrome Dev\User Data"), vec![CHROME], r"Google\Chrome Dev\Application\chrome.exe", vec!["google/chrome dev/application/chrome.exe"]),
            mk("chrome-canary", "Chrome Canary", local.join(r"Google\Chrome SxS\User Data"), vec![CHROME], r"Google\Chrome SxS\Application\chrome.exe", vec!["google/chrome sxs/application/chrome.exe"]),
            mk("chromium", "Chromium", local.join(r"Chromium\User Data"), vec![CHROMIUM, CHROME], r"Chromium\Application\chrome.exe", vec!["chromium/application/chrome.exe", "chrome-win/chrome.exe"]),
            mk("edge", "Edge", local.join(r"Microsoft\Edge\User Data"), vec![EDGE, CHROMIUM, CHROME], r"Microsoft\Edge\Application\msedge.exe", vec!["microsoft/edge/application/msedge.exe"]),
            mk("edge-beta", "Edge Beta", local.join(r"Microsoft\Edge Beta\User Data"), vec![EDGE, CHROMIUM, CHROME], r"Microsoft\Edge Beta\Application\msedge.exe", vec!["microsoft/edge beta/application/msedge.exe"]),
            mk("edge-dev", "Edge Dev", local.join(r"Microsoft\Edge Dev\User Data"), vec![EDGE, CHROMIUM, CHROME], r"Microsoft\Edge Dev\Application\msedge.exe", vec!["microsoft/edge dev/application/msedge.exe"]),
            mk("edge-canary", "Edge Canary", local.join(r"Microsoft\Edge SxS\User Data"), vec![EDGE, CHROMIUM, CHROME], r"Microsoft\Edge SxS\Application\msedge.exe", vec!["microsoft/edge sxs/application/msedge.exe"]),
            mk("brave", "Brave", local.join(r"BraveSoftware\Brave-Browser\User Data"), vec![CHROMIUM, CHROME], r"BraveSoftware\Brave-Browser\Application\brave.exe", vec!["bravesoftware/brave-browser/application/brave.exe"]),
            mk("vivaldi", "Vivaldi", local.join(r"Vivaldi\User Data"), vec![CHROMIUM, CHROME], r"Vivaldi\Application\vivaldi.exe", vec!["vivaldi/application/vivaldi.exe"]),
 // Opera Roaming, %LOCALAPPDATA%\Programs\Opera\(launcher.exe, )
            mk("opera", "Opera", roaming.join(r"Opera Software\Opera Stable"), vec![CHROMIUM, CHROME], r"Programs\Opera\opera.exe", vec!["programs/opera/*/opera.exe", "programs/opera/opera.exe"]),
            mk("opera-gx", "Opera GX", roaming.join(r"Opera Software\Opera GX Stable"), vec![CHROMIUM, CHROME], r"Programs\Opera GX\opera.exe", vec!["programs/opera gx/*/opera.exe", "programs/opera gx/opera.exe"]),
 // Arc for Windows MSIX ( WindowsApps , ), LocalCache ; 
 // HKCU , Chromium, Chrome 
            Browser {
                id: "arc",
                name: "Arc",
                root: arc_root(&local).unwrap_or_else(|| local.join(r"Packages\TheBrowserCompany.Arc\LocalCache\Local\Arc\User Data")),
                dirs: vec![],
                app: "",
                keys: vec![CHROMIUM, CHROME],
                exes: vec![],
                marks: vec!["windowsapps/thebrowsercompany.arc_*/arc.exe"],
                sandbox: None,
            },
        ]
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = home;
        vec![]
    }
}

/// Arc for Windows : `%LOCALAPPDATA%\Packages\TheBrowserCompany.Arc_<>\LocalCache\Local\Arc\User Data`
#[cfg(windows)]
fn arc_root(local: &Path) -> Option<PathBuf> {
    std::fs::read_dir(local.join("Packages"))
        .ok()?
        .flatten()
        .find(|e| e.file_name().to_string_lossy().to_ascii_lowercase().starts_with("thebrowsercompany.arc_"))
        .map(|e| e.path().join(r"LocalCache\Local\Arc\User Data"))
}

pub fn wrapper_script(exe: &Path, env_home: Option<&Path>) -> String {
    if cfg!(windows) {
        let env = env_home.map(|h| format!("set \"CAPTAE_HOME={}\"\r\n", h.display())).unwrap_or_default();
 // chcp 65001: UTF-8 
        format!("@echo off\r\nchcp 65001 >nul\r\n{env}\"{}\" native-host %*\r\n", exe.display())
    } else {
        let env = env_home.map(|h| format!("CAPTAE_HOME='{}'\nexport CAPTAE_HOME\n", sh_quote_inner(&h.display().to_string()))).unwrap_or_default();
        format!("#!/bin/sh\n{env}exec \"{}\" native-host \"$@\"\n", exe.display())
    }
}

/// The contents of single quotes: `'` becomes `'\''`
fn sh_quote_inner(s: &str) -> String {
    s.replace('\'', "'\\''")
}

/// Flatpak : , `flatpak-spawn --host` nexusvl
pub fn flatpak_wrapper_script(exe: &Path, env_home: Option<&Path>) -> String {
    let env = env_home.map(|h| format!(" '--env=CAPTAE_HOME={}'", sh_quote_inner(&h.display().to_string()))).unwrap_or_default();
    format!("#!/bin/sh\nexec flatpak-spawn --host{env} '{}' native-host \"$@\"\n", sh_quote_inner(&exe.display().to_string()))
}

/// Flatpak org.freedesktop.Flatpak (`flatpak-spawn --host` ): , override 
#[cfg(all(unix, not(target_os = "macos")))]
pub fn flatpak_host_access(home: &Path, app_id: &str) -> bool {
    [home.join(".local/share/flatpak/overrides"), PathBuf::from("/var/lib/flatpak/overrides")].iter().any(|d| {
        std::fs::read_to_string(d.join(app_id)).is_ok_and(|s| s.lines().any(|l| {
            let l = l.trim();
            l.starts_with("org.freedesktop.Flatpak=") && (l.ends_with("=talk") || l.ends_with("=own"))
        }))
    })
}

pub fn manifest(wrapper: &Path, ext_id: &str) -> Value {
    json!({
        "name": HOST_NAME, "description": "NexusVL desktop bridge", "path": wrapper, "type": "stdio",
        "allowed_origins": [format!("chrome-extension://{ext_id}/")]
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct BrowserStatus {
    pub id: &'static str,
    pub name: &'static str,
    pub installed: bool,
    /// Every location that should be written has been
    pub registered: bool,
    /// The main location's manifest
    pub manifest: PathBuf,
 /// (Opera Chrome )
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<PathBuf>,
 /// Windows: (HKCU )
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<String>,
 /// (Linux Flatpak, Snap): , 
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<Sandbox>,
 /// Flatpak: ( `fix` )
    #[serde(rename = "hostAccess", skip_serializing_if = "Option::is_none")]
    pub host_access: Option<bool>,
 /// (Flatpak: )
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub exe: PathBuf,
    pub wrapper: PathBuf,
 /// nexusvl
    #[serde(rename = "wrapperOk")]
    pub wrapper_ok: bool,
    pub browsers: Vec<BrowserStatus>,
    /// Everything that should be registered has been
    pub ok: bool,
}

fn manifest_ok(f: &Path, wrapper: &Path, ext_id: &str) -> bool {
    let Ok(v) = std::fs::read(f).map(|b| serde_json::from_slice::<Value>(&b).unwrap_or_default()) else { return false };
    v["name"] == HOST_NAME
        && v["path"].as_str().map(Path::new) == Some(wrapper)
        && v["allowed_origins"].as_array().is_some_and(|a| a.iter().any(|o| o.as_str() == Some(&format!("chrome-extension://{ext_id}/"))))
}

/// : ; Chrome, Chrome. 
fn targets(o: &Install) -> Vec<Browser> {
    let all = browsers(&o.home);
    if o.all {
        return all;
    }
    let present: Vec<Browser> = all.iter().filter(|b| b.installed(&o.app_dirs)).cloned().collect();
    if present.is_empty() {
        all.into_iter().take(1).collect()
    } else {
        present
    }
}

/// (Windows nexusvl.exe : )
fn wrapper_ok(o: &Install) -> bool {
    if o.direct() {
        return o.exe.is_file();
    }
    std::fs::read_to_string(o.wrapper()).map(|s| s == wrapper_script(&o.exe, o.env_home.as_deref())).unwrap_or(false)
}

/// ( Flatpak , Windows )
fn registered(o: &Install, b: &Browser) -> bool {
    let w = o.wrapper_of(b);
    if !o.manifests_of(b).iter().all(|m| manifest_ok(m, &w, o.ext_id())) {
        return false;
    }
    if let Some(Sandbox::Flatpak(_)) = b.sandbox {
        if std::fs::read_to_string(&w).ok().as_deref() != Some(flatpak_wrapper_script(&o.exe, o.env_home.as_deref()).as_str()) {
            return false;
        }
    }
    #[cfg(windows)]
    {
        let want = o.win_manifest();
        if !b.keys.iter().all(|k| reg::read(o, k).is_some_and(|v| Path::new(&v) == want)) {
            return false;
        }
    }
    true
}

pub fn status(o: &Install) -> Status {
    let wrapper = o.wrapper();
    let wrapper_ok = wrapper_ok(o);
    let want: Vec<&'static str> = targets(o).iter().map(|b| b.id).collect();
    let browsers: Vec<BrowserStatus> = browsers(&o.home)
        .into_iter()
        .map(|b| {
            let ms = o.manifests_of(&b);
            #[cfg(all(unix, not(target_os = "macos")))]
            let host_access = match b.sandbox {
                Some(Sandbox::Flatpak(id)) => Some(flatpak_host_access(&o.home, id)),
                _ => None,
            };
            #[cfg(not(all(unix, not(target_os = "macos"))))]
            let host_access: Option<bool> = None;
            let fix = match (&b.sandbox, host_access) {
                (Some(Sandbox::Flatpak(id)), Some(false)) => Some(format!("flatpak override --user --talk-name=org.freedesktop.Flatpak {id}")),
                _ => None,
            };
            BrowserStatus {
                id: b.id,
                name: b.name,
                installed: b.installed(&o.app_dirs),
                registered: registered(o, &b),
                manifest: ms.first().cloned().unwrap_or_default(),
                also: ms.into_iter().skip(1).collect(),
                keys: b.keys.iter().map(|k| format!(r"HKCU\{k}\{HOST_NAME}")).collect(),
                sandbox: b.sandbox.clone(),
                host_access,
                fix,
            }
        })
        .collect();
    let ok = wrapper_ok && browsers.iter().filter(|b| want.contains(&b.id)).all(|b| b.registered);
    Status { exe: o.exe.clone(), wrapper, wrapper_ok, browsers, ok }
}

/// (Windows ),. 
pub fn install(o: &Install) -> Result<Vec<PathBuf>> {
    std::fs::create_dir_all(&o.data)?;
    let wrapper = o.wrapper();
    let mut written = vec![];
 // Chrome , ; (Windows nexusvl.exe)
    if !o.direct() {
        std::fs::write(&wrapper, wrapper_script(&o.exe, o.env_home.as_deref()))?;
        set_exec(&wrapper)?;
        written.push(wrapper.clone());
    }
    let m = serde_json::to_vec_pretty(&manifest(&wrapper, o.ext_id()))?;
    let targets = targets(o);
    #[cfg(windows)]
    {
        let f = o.win_manifest();
        std::fs::write(&f, &m)?;
        written.push(f.clone());
        let mut keys: Vec<&'static str> = targets.iter().flat_map(|b| b.keys.iter().copied()).collect();
        keys.sort();
        keys.dedup();
        for k in keys {
            reg::write(o, k, &f).with_context(|| crate::tr!("Couldn't write to the registry at {path}", path = format!(r"HKCU\{k}\{HOST_NAME}")))?;
        }
    }
    #[cfg(not(windows))]
    for b in targets {
        let w = o.wrapper_of(&b);
        let m = match b.sandbox {
            Some(Sandbox::Flatpak(_)) => serde_json::to_vec_pretty(&manifest(&w, o.ext_id()))?,
            _ => m.clone(),
        };
        for (dir, f) in b.dirs.iter().zip(b.manifests()) {
            if written.contains(&f) {
                continue;
            }
            std::fs::create_dir_all(dir).with_context(|| crate::tr!("Couldn't write to {path}", path = dir.display()))?;
            std::fs::write(&f, &m)?;
            written.push(f);
        }
        if let Some(Sandbox::Flatpak(_)) = b.sandbox {
            std::fs::write(&w, flatpak_wrapper_script(&o.exe, o.env_home.as_deref()))?;
            set_exec(&w)?;
            written.push(w);
        }
    }
    Ok(written)
}

fn set_exec(_p: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(_p, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

/// Windows : HKCU\<>\app.nexusvl.bridge ( winreg, reg )
#[cfg(windows)]
mod reg {
    use super::{Install, HOST_NAME};
    use std::path::Path;
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    fn path(o: &Install, key: &str) -> String {
        match &o.reg_prefix {
            Some(p) => format!(r"{p}\{key}\{HOST_NAME}"),
            None => format!(r"{key}\{HOST_NAME}"),
        }
    }

    pub fn read(o: &Install, key: &str) -> Option<String> {
        RegKey::predef(HKEY_CURRENT_USER).open_subkey(path(o, key)).ok()?.get_value::<String, _>("").ok()
    }

    pub fn write(o: &Install, key: &str, manifest: &Path) -> std::io::Result<()> {
        let (k, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(path(o, key))?;
        k.set_value("", &manifest.display().to_string())
    }

    /// For tests: delete the whole test prefix
    #[cfg(test)]
    pub fn drop_prefix(prefix: &str) {
        let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(prefix);
    }
}

/// Called by the desktop app at startup: re-register when it's unregistered or points at another program. Returns whether a file was written.
pub fn ensure(o: &Install) -> Result<bool> {
    if status(o).ok {
        return Ok(false);
    }
    install(o)?;
    Ok(true)
}

/// `nexusvl`: Contents/MacOS/nexusvl(sidecar), target/<profile>/nexusvl. 
pub fn cli_next_to(exe: &Path) -> Option<PathBuf> {
 // Linux deb / AppImage: nexusvl../lib/NexusVL/ (tools::sidecar_dir_of)
    let p = crate::tools::sidecar_dir_of(exe)?.join(if cfg!(windows) { "nexusvl.exe" } else { "nexusvl" });
    p.is_file().then_some(p)
}

/// nexusvl.exe (Windows), `chrome-extension://< id>/`: `native-host`
pub fn is_browser_origin(arg: &str) -> bool {
    arg.starts_with("chrome-extension://")
}

// ------------------------------------------------------------------ Recognizing the browser

/// `browsers()` , id(chrome / arc / edge-beta......). 
/// macOS:.app , (`Google Chrome.app/.../Google Chrome Helper.app/...` Chrome, 
/// , AppTranslocation ); `Contents/MacOS/` (). 
/// Windows, Linux: `marks` (, `\` `/`), , 
pub fn browser_of_path(path: &Path, table: &[Browser]) -> Option<&'static str> {
    let parts: Vec<String> = path.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    let known: Vec<&Browser> = table.iter().filter(|b| !b.app.is_empty()).collect();
    for p in parts.iter().filter(|p| p.to_ascii_lowercase().ends_with(".app")) {
        if let Some(b) = known.iter().find(|b| b.app.eq_ignore_ascii_case(p)) {
            return Some(b.id);
        }
    }
    if let [.., contents, macos, exe] = parts.as_slice() {
        if contents == "Contents" && macos == "MacOS" {
            if let Some(b) = known.iter().find(|b| b.app.trim_end_matches(".app").eq_ignore_ascii_case(exe)) {
                return Some(b.id);
            }
        }
    }
    let norm = path.to_string_lossy().replace('\\', "/").to_lowercase();
    let segs: Vec<&str> = norm.split('/').filter(|s| !s.is_empty()).collect();
    table.iter().find(|b| b.marks.iter().any(|m| mark_matches(m, &segs))).map(|b| b.id)
}

/// `marks` (, `/` ): , `*` 
fn mark_matches(mark: &str, segs: &[&str]) -> bool {
    let m: Vec<&str> = mark.split('/').filter(|s| !s.is_empty()).collect();
    m.len() <= segs.len() && m.iter().rev().zip(segs.iter().rev()).all(|(p, s)| glob_seg(p, s))
}

/// The wildcard in a segment: only `*` is recognized
fn glob_seg(pat: &str, s: &str) -> bool {
    match pat.split_once('*') {
        None => pat == s,
        Some((head, tail)) => s.len() >= head.len() + tail.len() && s.starts_with(head) && glob_seg_rest(tail, &s[head.len()..]),
    }
}

fn glob_seg_rest(pat: &str, s: &str) -> bool {
    match pat.split_once('*') {
        None => s.ends_with(pat),
        Some((mid, tail)) => (0..=s.len()).filter(|i| s.is_char_boundary(*i)).any(|i| s[i..].starts_with(mid) && glob_seg_rest(tail, &s[i + mid.len()..])),
    }
}

///. `exec`, (); 
/// , sh exec , shell,. 
const MAX_HOPS: usize = 4;

/// shell, env :. (.app, ""), 
/// ,. Windows.bat cmd.exe
fn is_launcher(path: &Path) -> bool {
 // / \ : Windows ()
    let full = path.to_string_lossy().to_ascii_lowercase();
    let name = full.rsplit(['/', '\\']).next().unwrap_or("");
    let name = name.strip_suffix(".exe").unwrap_or(name);
    matches!(name, "sh" | "bash" | "zsh" | "dash" | "ksh" | "tcsh" | "csh" | "fish" | "env" | "nohup" | "cmd")
}

/// `pid`. `lookup` (). 
fn detect_from(mut pid: u32, lookup: impl Fn(u32) -> Option<(PathBuf, u32)>, table: &[Browser]) -> Option<&'static str> {
    for _ in 0..MAX_HOPS {
 // 0 (Windows ), 1 launchd / init: 
        if pid <= 1 {
            return None;
        }
        let (path, parent) = lookup(pid)?;
        if let Some(id) = browser_of_path(&path, table) {
            return Some(id);
        }
        if !is_launcher(&path) {
            return None;
        }
        pid = parent;
    }
    None
}

/// (`browsers()` id); None,. 
/// Flatpak `flatpak-spawn --host`, flatpak-session-helper, ()
pub fn detect_browser() -> Option<&'static str> {
    #[cfg(unix)]
    let parent = std::os::unix::process::parent_id();
    #[cfg(windows)]
    let parent = proc_info(std::process::id()).map(|(_, p)| p).unwrap_or(0);
    #[cfg(any(unix, windows))]
    {
        detect_from(parent, proc_info, &browsers(&home_dir()))
    }
    #[cfg(not(any(unix, windows)))]
    {
        None
    }
}

///. libSystem (libproc.h), libc,. 
#[cfg(target_os = "macos")]
fn proc_info(pid: u32) -> Option<(PathBuf, u32)> {
    use std::os::raw::{c_int, c_void};
    use std::os::unix::ffi::OsStringExt;
    extern "C" {
        fn proc_pidpath(pid: c_int, buffer: *mut c_void, buffersize: u32) -> c_int;
        fn proc_pidinfo(pid: c_int, flavor: c_int, arg: u64, buffer: *mut c_void, buffersize: c_int) -> c_int;
    }
    // PROC_PIDPATHINFO_MAXSIZE = 4 * MAXPATHLEN
    let mut buf = vec![0u8; 4 * 1024];
    let n = unsafe { proc_pidpath(pid as c_int, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if n <= 0 {
        return None;
    }
    buf.truncate(n as usize);
    let path = PathBuf::from(std::ffi::OsString::from_vec(buf));
 // PROC_PIDT_SHORTBSDINFO(13): struct proc_bsdshortinfo 64 , pbsi_pid, pbsi_ppid uint32
    const PROC_PIDT_SHORTBSDINFO: c_int = 13;
    let mut info = [0u32; 16];
    let size = std::mem::size_of_val(&info) as c_int;
    let got = unsafe { proc_pidinfo(pid as c_int, PROC_PIDT_SHORTBSDINFO, 0, info.as_mut_ptr().cast(), size) };
    let parent = if got == size { info[1] } else { 0 };
    Some((path, parent))
}

/// (Linux: /proc/<pid>/exe /proc/<pid>/stat 4 )
#[cfg(all(unix, not(target_os = "macos")))]
fn proc_info(pid: u32) -> Option<(PathBuf, u32)> {
    let path = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The program name is in the parentheses and may contain spaces and parentheses: count back from the last )
    let parent = stat.rsplit_once(')')?.1.split_whitespace().nth(1)?.parse().ok()?;
    Some((path, parent))
}

/// (Windows: , QueryFullProcessImageNameW )
#[cfg(windows)]
fn proc_info(pid: u32) -> Option<(PathBuf, u32)> {
    let parent = crate::tools::win::snapshot().into_iter().find(|(p, _)| *p == pid)?.1;
    Some((crate::tools::win::image_path(pid)?, parent))
}

// ------------------------------------------------------------------ Frames

/// (, web.rs)
pub const MAX_MSG: usize = 8 * 1024 * 1024;
/// , (Chrome 64 MiB); 
const MAX_SCAN: usize = 64 * 1024 * 1024;

/// One frame read from the extension
#[derive(Debug)]
pub enum Frame {
    Msg(Value),
 /// , (JSON , ): ,. 
 /// id ( Null, )
    Bad { id: Value, code: &'static str, error: String },
}

///. () Ok(None); Err. 
/// , , `Frame::Bad`, (, 
/// : emoji )
pub fn read_frame(r: &mut impl Read) -> Result<Option<Frame>> {
    let mut len = [0u8; 4];
    if r.read_exact(&mut len).is_err() {
        return Ok(None);
    }
    let n = u32::from_ne_bytes(len) as usize;
    if n > MAX_MSG {
        let id = if n <= MAX_SCAN {
            let mut buf = vec![0u8; n];
            r.read_exact(&mut buf)?;
            guess_id(&buf)
        } else {
            let got = std::io::copy(&mut r.by_ref().take(n as u64), &mut std::io::sink())?;
            if (got as usize) < n {
                bail!("frame truncated");
            }
            Value::Null
        };
        return Ok(Some(Frame::Bad { id, code: "MESSAGE_TOO_LARGE", error: format!("message too large ({n} bytes)") }));
    }
    let mut buf = vec![0u8; n];
    r.read_exact(&mut buf)?;
    match serde_json::from_slice(&buf) {
        Ok(v) => Ok(Some(Frame::Msg(v))),
        Err(e) => {
 // (\ud83d ): U+FFFD 
            if let Ok(s) = std::str::from_utf8(&buf) {
                if let Ok(v) = serde_json::from_str(&crate::util::fix_lone_surrogates(s)) {
                    return Ok(Some(Frame::Msg(v)));
                }
            }
            Ok(Some(Frame::Bad { id: guess_id(&buf), code: "BAD_MESSAGE", error: format!("bad message: {e}") }))
        }
    }
}

/// : `"id": ` ( id , )
fn guess_id(buf: &[u8]) -> Value {
    static RE: once_cell::sync::Lazy<regex::bytes::Regex> = once_cell::sync::Lazy::new(|| regex::bytes::Regex::new(r#""id"\s*:\s*(\d{1,15})\b"#).unwrap());
    let ids: std::collections::BTreeSet<u64> = RE.captures_iter(buf).filter_map(|c| std::str::from_utf8(&c[1]).ok()?.parse().ok()).collect();
    match (ids.len(), ids.first()) {
        (1, Some(&id)) => json!(id),
        _ => Value::Null,
    }
}

/// ; f, f false 
pub fn read_frames(r: &mut impl Read, mut f: impl FnMut(Frame) -> bool) {
    loop {
        match read_frame(r) {
            Ok(Some(fr)) => {
                if !f(fr) {
                    return;
                }
            }
            Ok(None) => return,
            Err(e) => {
 tracing::warn!(", : {e}");
                return;
            }
        }
    }
}

pub fn read_msg(r: &mut impl Read) -> Result<Option<Value>> {
    match read_frame(r)? {
        Some(Frame::Msg(v)) => Ok(Some(v)),
        Some(Frame::Bad { error, .. }) => bail!(error),
        None => Ok(None),
    }
}

pub fn write_msg(w: &mut impl Write, v: &Value) -> Result<()> {
    let b = serde_json::to_vec(v)?;
    w.write_all(&(b.len() as u32).to_ne_bytes())?;
    w.write_all(&b)?;
    w.flush()?;
    Ok(())
}

// ------------------------------------------------------------------ Duplicate check

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CheckReq {
 /// (M3U8 )
    pub urls: Vec<String>,
    /// The page address for whole-page downloads: a video whose source page is this also counts as downloaded
    pub page_url: Option<String>,
}

/// : {found, assetId, title, where, dur, kind}. 
pub fn check(lib: &Library, paths: &Paths, r: &CheckReq) -> Result<Value> {
    let mut hit = None;
    for u in &r.urls {
        if let Some(a) = lib.find_by_url(u, false)? {
            hit = Some(a);
            break;
        }
    }
    if hit.is_none() {
        if let Some(p) = &r.page_url {
            hit = lib.find_by_url(p, true)?;
        }
    }
    Ok(match hit {
        Some(a) => json!({"found": true, "assetId": a.id, "title": a.title, "where": paths.human_dir(&a.path), "dur": a.dur, "kind": a.kind}),
        None => json!({"found": false}),
    })
}

/// ( jobs ). `rec` : (`since` , `max` ), 
/// (`stopping`), (`until`, `secs`, `full` ). 
pub fn job_lite(j: &Value) -> Value {
    let rec = j["rec"].as_object().map(|r| {
        let keep = ["since", "until", "stopping", "secs", "max", "full", "interrupted"];
        Value::Object(r.iter().filter(|(k, _)| keep.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect())
    });
    json!({"id": j["id"], "title": j["title"], "state": j["state"], "phase": j["phase"], "got": j["got"], "size": j["size"], "err": j["err"], "path": j["path"], "fmt": j["fmt"], "assetId": j["assetId"],
        "fail": j["fail"], "choose": j["choose"], "entries": j["entries"], "live": j["live"], "rec": rec})
}

// ------------------------------------------------------------------ Running

/// ( app_path). 
async fn ensure_app(paths: &Paths) -> Option<Client> {
 // , : , `open` 
    if let Some(c) = Client::connect_patient(&paths.control()).await {
        return Some(c);
    }
    let app = std::fs::read_to_string(paths.data.join("app_path")).ok()?;
    let app = app.trim();
 tracing::info!(", {app} ( 10 )");
    if !launch_app(Path::new(app), &paths.data.join("launch.log")) {
        return None;
    }
    for _ in 0..40 {
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        if let Some(c) = Client::connect(&paths.control()).await {
            return Some(c);
        }
    }
    None
}

/// Open the desktop app in the background, detached from the host: when the browser closes the host (the extension is closed, the browser is closed) the desktop app doesn't end with it, nor hold the pipe between the browser and the host.
/// macOS `open -g -a`; Windows exe(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP, Job Job); 
/// Linux , (setsid),. 
/// `log`( `launch.log`, ): , 
/// (2026-11-24 Devin Linux AppImage ). , , 
fn launch_app(app: &Path, log: &Path) -> bool {
    use std::process::{Command, Stdio};
    #[cfg(target_os = "macos")]
    let mut c = {
        let mut c = Command::new("open");
        c.args(["-g", "-a"]).arg(app);
        c
    };
    #[cfg(not(target_os = "macos"))]
    let mut c = {
        let mut c = Command::new(app);
        c.arg("--background");
        c
    };
    c.stdin(Stdio::null()).stdout(Stdio::null());
    match std::fs::File::create(log) {
        Ok(f) => {
            c.stderr(f);
            if std::env::var_os("CAPTAE_LOG").is_none() {
                c.env("CAPTAE_LOG", "info");
            }
        }
        Err(_) => {
            c.stderr(Stdio::null());
        }
    }
    let started = |r: std::io::Result<std::process::Child>| match r {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let st = child.wait();
 tracing::info!(": {st:?}");
            });
            true
        }
        Err(e) => {
 tracing::warn!(": {e}");
            false
        }
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS};
 // Job CREATE_BREAKAWAY_FROM_JOB (), 
        c.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB);
        if let Ok(child) = c.spawn() {
            return started(Ok(child));
        }
        c.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::os::unix::process::CommandExt;
 // Chrome DBUS_SESSION_BUS_ADDRESS=disabled: (, main)
        if std::env::var("DBUS_SESSION_BUS_ADDRESS").is_ok_and(|v| v.starts_with("disabled")) {
            c.env_remove("DBUS_SESSION_BUS_ADDRESS");
        }
        extern "C" {
            fn setsid() -> i32;
        }
 // SAFETY: fork , exec setsid(async-signal-safe)
        unsafe {
            c.pre_exec(|| {
                setsid();
                Ok(())
            });
        }
    }
    started(c.spawn())
}

/// `nexusvl native-host`: stdin , stdout. 
pub async fn run(paths: Paths, sidecar_dir: Option<PathBuf>) -> Result<()> {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
    let (out_tx, mut out_rx) = tokio::sync::mpsc::unbounded_channel::<Value>();
    let bad_tx = out_tx.clone();
    std::thread::spawn(move || {
        let mut stdin = std::io::stdin().lock();
        read_frames(&mut stdin, |f| match f {
            Frame::Msg(v) => tx.send(v).is_ok(),
            // An unreadable one: reply with an error and carry on reading the next
            Frame::Bad { id, code, error } => {
 tracing::warn!("({code}, {id}): {error}");
                bad_tx.send(json!({"id": id, "ok": false, "error": error, "code": code})).is_ok()
            }
        });
    });
    let writer = tokio::task::spawn_blocking(move || -> Result<()> {
        let mut out = std::io::stdout().lock();
        while let Some(v) = out_rx.blocking_recv() {
            write_msg(&mut out, &v)?;
        }
        Ok(())
    });
    // Unfinished staging files for saved pages / cloned whole sites (the extension was closed midway): ones over a day old are deleted
    crate::web::clean_incoming(&paths);
    // Which browser started the host: recognized once at startup (one host process corresponds to one browser)
    let host = std::sync::Arc::new(Host { paths, sidecar_dir, browser: detect_browser(), stale: Default::default(), busy: Default::default() });
    while let Some(msg) = rx.recv().await {
        let (host, out_tx) = (host.clone(), out_tx.clone());
        host.busy.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        tokio::spawn(async move {
            let id = msg.get("id").cloned().unwrap_or(Value::Null);
            let ty = msg.get("type").and_then(Value::as_str).unwrap_or("");
            let t0 = std::time::Instant::now();
            let reply = match host.handle(ty, &msg).await {
                Ok(v) => json!({"id": id.clone(), "ok": true, "data": v}),
                Err(e) => error_reply(id.clone(), ty, &msg, &e),
            };
 // (CAPTAE_LOG=nexusvl_core::native_host=debug): , ; 3 
            let ms = t0.elapsed().as_millis();
            let ok = reply["ok"].as_bool() == Some(true);
            if ms > 3000 {
 tracing::info!(" {ty}({id}) {ms}ms, {}", if ok { "" } else { reply["error"].as_str().unwrap_or("") });
            } else {
 tracing::debug!(" {ty}({id}){ms}ms {}", if ok { "" } else { reply["error"].as_str().unwrap_or("") });
            }
            let _ = out_tx.send(reply);
 // NexusVL (hello ): , 
            if host.busy.fetch_sub(1, std::sync::atomic::Ordering::SeqCst) == 1 && host.stale.load(std::sync::atomic::Ordering::SeqCst) {
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                if host.busy.load(std::sync::atomic::Ordering::SeqCst) == 0 {
 tracing::info!(", ");
                    std::process::exit(0);
                }
            }
        });
    }
    drop(out_tx);
    let _ = writer.await;
    Ok(())
}

/// : `error` (), `code` `fail`(, , ). 
/// , ; APP_NOT_RUNNING. 
pub fn error_reply(id: Value, ty: &str, msg: &Value, e: &anyhow::Error) -> Value {
    let f = match crate::errors::failure_in(e) {
        Some(f) => Some(f.clone()),
        None if matches!(ty, "probe" | "download") && e.to_string() != "APP_NOT_RUNNING" => {
            let url = msg["url"].as_str().or_else(|| msg["req"]["url"].as_str()).unwrap_or("");
            Some(crate::errors::from_anyhow(e, url))
        }
        None => None,
    };
    match f {
        Some(f) => json!({"id": id, "ok": false, "error": f.message, "code": f.code, "fail": f.to_json()}),
        None => {
            let mut v = json!({"id": id, "ok": false, "error": e.to_string()});
 // (NOT_RECORDING......): , ()
            if let Some(c) = crate::errors::code_in(e) {
                v["code"] = json!(c);
            }
            v
        }
    }
}

struct Host {
    paths: Paths,
    sidecar_dir: Option<PathBuf>,
 /// (`browsers()` id), None
    browser: Option<&'static str>,
 /// NexusVL : 
    stale: std::sync::atomic::AtomicBool,
    /// The number of messages being processed
    busy: std::sync::atomic::AtomicUsize,
}

fn not_running() -> anyhow::Error {
    anyhow!("APP_NOT_RUNNING")
}

impl Host {
 ///. (), APP_NOT_RUNNING: 
 /// "NexusVL "( t3 )
    async fn app(&self) -> Option<Client> {
        Client::connect_patient(&self.paths.control()).await
    }

    async fn handle(&self, ty: &str, m: &Value) -> Result<Value> {
        let paths = &self.paths;
        match ty {
 // ; test ,. 
 // : (detected), (browser), 
            "hello" => {
                let c = self.app().await;
                let mut app_version: Option<String> = None;
                if let (Some(c), false) = (&c, m["test"].as_bool().unwrap_or(false)) {
                    if let Ok(v) = c.hello(m["version"].as_str(), m["browser"].as_str(), self.browser).await {
                        app_version = v["version"].as_str().map(String::from);
                    }
                }
 // NexusVL , : , (run stale)
                if app_version.as_deref().is_some_and(|v| crate::updater::newer(v, env!("CARGO_PKG_VERSION"))) {
 tracing::info!("NexusVL {}, {}: ", app_version.as_deref().unwrap_or(""), env!("CARGO_PKG_VERSION"));
                    self.stale.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                let s = Settings::load(&paths.settings());
 // : langSet ( = ), lang. NexusVL , 
                let lang = crate::i18n::apply(&s.language);
 // appVersion: NexusVL (). (background.js followApp)
                Ok(json!({"app": c.is_some(), "version": env!("CARGO_PKG_VERSION"), "appVersion": app_version, "clipboard": s.clipboard, "lang": lang.code(), "langSet": s.language}))
            }
            "sniffed" => {
                let item: crate::sniff::Sniffed = serde_json::from_value(m["item"].clone())?;
                // Sniffing is informational only; don't bother when the desktop app isn't running
                match self.app().await {
                    Some(c) => c.sniffed(&item).await,
                    None => Ok(json!({"app": false})),
                }
            }
 // : (, ), NexusVL,. 
 // 1 NexusVL , (NexusVL , clipboard.rs)
            "copied" => {
                let url = m["url"].as_str().unwrap_or_default();
                if let Some(url) = crate::clipboard::is_media_link(url) {
                    crate::clipboard::write_hint(&paths.data, &url)?;
                }
                Ok(json!({}))
            }
            "download" => {
                let req: AddRequest = serde_json::from_value(m["req"].clone()).context(crate::tr!("The request isn't in the right format"))?;
                let c = ensure_app(paths).await.ok_or_else(not_running)?;
                c.add(&AddRequest { origin: Some("extension".into()), ..req }).await
            }
            "share" => {
                let c = ensure_app(paths).await.ok_or_else(not_running)?;
                c.share(m["opts"].clone()).await
            }
 // "": (, task )
            "subs" => {
                let c = ensure_app(paths).await.ok_or_else(not_running)?;
                c.subs(m["opts"].clone()).await
            }
 // , : {page} / {asset} / {job} / {paste}
            "open" => {
                let c = ensure_app(paths).await.ok_or_else(not_running)?;
                let t: FocusTarget = serde_json::from_value(m["target"].clone()).unwrap_or_default();
                c.focus(&t).await
            }
            // The extension polls download progress: reply only with the few jobs it cares about, and keep only the fields the card uses
            "jobs" => {
                let c = self.app().await.ok_or_else(not_running)?;
                let ids: Vec<u64> = serde_json::from_value(m["ids"].clone()).unwrap_or_default();
                let all = c.jobs().await?;
                let list: Vec<Value> = all
                    .as_array()
                    .map(|a| a.iter().filter(|j| j["id"].as_u64().is_some_and(|i| ids.contains(&i))).cloned().collect())
                    .unwrap_or_default();
                Ok(Value::Array(list.iter().map(job_lite).collect()))
            }
            // Stop / pause / resume a download
            "job" => {
                let c = self.app().await.ok_or_else(not_running)?;
                let action: JobAction = serde_json::from_value(m["action"].clone()).context(crate::tr!("Unknown action"))?;
                c.job_action(m["job"].as_u64().unwrap_or(0), action).await
            }
            // Before downloading, check whether it was already downloaded; read the library directly when the desktop app isn't running
            "check" => {
                let r: CheckReq = serde_json::from_value(m["req"].clone()).unwrap_or_default();
                match self.app().await {
                    Some(c) => c.check(&r).await,
                    None if paths.db().exists() => check(&Library::open(&paths.db())?, paths, &r),
                    None => Ok(json!({"found": false})),
                }
            }
            // Title, duration, thumbnail and each quality's size; read in the host itself when the desktop app isn't running.
 // cookies User-Agent(`cookies`, `user_agent`), 
            "probe" => {
                let url = m["url"].as_str().ok_or_else(|| anyhow!(crate::tr!("The link is missing")))?;
                let headers: std::collections::BTreeMap<String, String> = serde_json::from_value(m["headers"].clone()).unwrap_or_default();
                let cookies: Vec<crate::login::Cookie> = serde_json::from_value(m["cookies"].clone()).unwrap_or_default();
                let ua = m["user_agent"].as_str().map(str::to_string);
                match self.app().await {
                    Some(c) => c.probe(url, &headers, &cookies, ua.as_deref()).await,
                    None => {
                        let s = Settings::load(&paths.settings());
                        let tools = crate::tools::Toolbox::from_settings(&s, self.sidecar_dir.clone(), Some(paths.data.clone()));
                        let http = crate::net::build_client(&s);
                        let mut headers = headers;
                        let mut cookies = cookies;
                        cookies.extend(crate::login::take_cookie_header(&mut headers, url));
                        Ok(serde_json::to_value(crate::probe::probe_ext(&tools, &http, url, &headers, cookies, ua, crate::login::auth_dir(paths)).await?)?)
                    }
                }
            }
            "task" => {
                let c = self.app().await.ok_or_else(not_running)?;
                c.task(m["task"].as_u64().unwrap_or(0)).await
            }
            "task-cancel" => {
                let c = self.app().await.ok_or_else(not_running)?;
                c.task_cancel(m["task"].as_u64().unwrap_or(0)).await
            }
            "recopy" => {
                let c = self.app().await.ok_or_else(not_running)?;
                c.task_copy(m["task"].as_u64().unwrap_or(0)).await
            }
 // , : , (web.rs). text , b64. 
            // The extension waits for the previous chunk to be written before sending the next, so a file's chunks are never out of order
            "web-put" => {
                let data = match m["text"].as_str() {
                    Some(t) => t.as_bytes().to_vec(),
                    None => {
                        use base64::Engine;
                        base64::engine::general_purpose::STANDARD.decode(m["b64"].as_str().unwrap_or_default()).context("bad base64")?
                    }
                };
                crate::web::put(paths, m["session"].as_str().unwrap_or_default(), m["path"].as_str().unwrap_or_default(), &data, m["append"].as_bool().unwrap_or(false))?;
                Ok(json!({}))
            }
 // magpie (AI ): 
            "magpie" => match crate::web::magpie_gateway() {
                Some(url) => Ok(json!({"url": url})),
                None => Err(crate::errors::coded("MAGPIE_MISSING", "magpie not found")),
            },
            "web-sites" => {
                let c = self.app().await.ok_or_else(not_running)?;
                c.web_sites().await
            }
 // AI : {asset, fresh, clear, files, copies}( id, background.js web-open)
            "site-project" => {
                let c = self.app().await.ok_or_else(not_running)?;
                c.site_project(&json!({"id": m["asset"], "fresh": m["fresh"], "clear": m["clear"], "files": m["files"], "copies": m["copies"]})).await
            }
 // ("", NexusVL ): , 
            "web-cancel" => {
                crate::web::cancel(paths, m["session"].as_str().unwrap_or_default())?;
                Ok(json!({}))
            }
            // Open a cloned whole site: the desktop app starts the replay service, replies with the local address, and the extension opens it in the browser
            "web-open" => {
                let c = self.app().await.ok_or_else(not_running)?;
                c.web_open(m["asset"].as_i64().unwrap_or(0)).await
            }
 // :. {id}() {pending: true}(, ), web.rs. 
 // launch: NexusVL ( NexusVL , " NexusVL "); , 
            "web-import" => {
                let c = if m["launch"].as_bool() == Some(true) { ensure_app(paths).await } else { self.app().await }.ok_or_else(not_running)?;
                c.web_import(&json!({"session": m["session"], "kind": m["kind"], "meta": m["meta"]})).await
            }
            _ => bail!("unknown message type {ty}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(root: &Path) -> Install {
        let exe = root.join(if cfg!(windows) { "bin/nexusvl.exe" } else { "bin/nexusvl" });
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, b"").unwrap();
 // Windows: (), 
        let reg_prefix = cfg!(windows).then(|| format!(r"Software\NexusVLTest\{}", root.file_name().unwrap().to_string_lossy()));
        Install { exe, data: root.join("data"), home: root.join("home"), ext_id: None, all: false, env_home: None, app_dirs: vec![root.join("Applications")], reg_prefix }
    }

 /// (Windows)
    struct RegCleanup(Option<String>);
    impl Drop for RegCleanup {
        fn drop(&mut self) {
            #[cfg(windows)]
            if let Some(p) = &self.0 {
                reg::drop_prefix(p);
            }
            #[cfg(not(windows))]
            let _ = &self.0;
        }
    }

    /// Wrap-up fix item 1: a live-recording job carries the recording state (the extension card shows “Recorded 12:34” and offers “Stop and save”), without the local path
    #[test]
    fn job_lite_carries_recording() {
 let j = json!({"id": 7, "title": "", "state": "run", "phase": "dl", "got": 3.2, "size": 0.0, "live": true,
 "rec": {"since": 1000, "max": 600, "raw": "/Users/x/.nexusvl-tmp/a", "out": "/Users/x/Movies/NexusVL"}, "log": [[1, "", ""]]});
        let v = job_lite(&j);
        assert_eq!((v["live"].as_bool(), v["rec"]["since"].as_i64(), v["rec"]["max"].as_u64()), (Some(true), Some(1000), Some(600)));
        assert!(v["rec"].get("raw").is_none() && v["rec"].get("out").is_none() && v.get("log").is_none(), "{v}");
        // Saving, recorded
        let v = job_lite(&json!({"id": 7, "state": "run", "phase": "merge", "rec": {"since": 1000, "until": 9000, "stopping": true}}));
        assert_eq!(v["rec"]["stopping"].as_bool(), Some(true));
 // : rec null
        assert!(job_lite(&json!({"id": 8, "state": "run", "phase": "dl"}))["rec"].is_null());
    }

    #[test]
    fn framing_roundtrip() {
        let mut buf = vec![];
        write_msg(&mut buf, &json!({"id": 1, "type": "hello"})).unwrap();
        write_msg(&mut buf, &json!({"id": 2, "type": "jobs", "ids": [3]})).unwrap();
        assert_eq!(u32::from_ne_bytes(buf[..4].try_into().unwrap()) as usize, serde_json::to_vec(&json!({"id": 1, "type": "hello"})).unwrap().len());
        let mut r = std::io::Cursor::new(buf);
        assert_eq!(read_msg(&mut r).unwrap().unwrap()["type"], "hello");
        assert_eq!(read_msg(&mut r).unwrap().unwrap()["ids"][0], 3);
        assert!(read_msg(&mut r).unwrap().is_none());
    }

 /// , (JSON , ): , ; ; 
    #[test]
    fn bad_frames_do_not_stop_the_loop() {
        let raw = |b: &[u8]| -> Vec<u8> { [(b.len() as u32).to_ne_bytes().to_vec(), b.to_vec()].concat() };
        let mut buf = vec![];
        write_msg(&mut buf, &json!({"id": 1, "type": "hello"})).unwrap();
 // 8 MB: , 
        let mut big = br#"{"id":2,"type":"web-put","text":""#.to_vec();
        big.extend(std::iter::repeat_n(b'x', MAX_MSG));
        big.extend(br#""}"#);
        buf.extend(raw(&big));
 // JSON 
        buf.extend(raw(br#"{"id":3,"type":"web-put","text":"abc"#));
 // emoji (JS JSON.stringify ): 
        buf.extend(raw(br#"{"id":4,"type":"web-import","meta":{"title":"\ud83d"}}"#));
 // ( id): , null
        buf.extend(raw(br#"{"id":5,"meta":{"id":6},"#));
        write_msg(&mut buf, &json!({"id": 7, "type": "jobs"})).unwrap();
        // The pipe broke before the last frame was fully read: stop
        buf.extend(100u32.to_ne_bytes());
        buf.extend(b"{\"id\":8");
        let mut got = vec![];
        read_frames(&mut std::io::Cursor::new(buf), |f| {
            got.push(match f {
                Frame::Msg(v) => format!("msg {} {}", v["id"], v["meta"]["title"].as_str().unwrap_or("")),
                Frame::Bad { id, code, .. } => format!("bad {id} {code}"),
            });
            true
        });
        assert_eq!(got, ["msg 1 ", "bad 2 MESSAGE_TOO_LARGE", "bad 3 BAD_MESSAGE", "msg 4 \u{fffd}", "bad null BAD_MESSAGE", "msg 7 "]);
    }

    #[test]
    fn install_into_temp_home() {
        let dir = tempfile::tempdir().unwrap();
        let o = opts(dir.path());
        let _clean = RegCleanup(o.reg_prefix.clone());
 // browsers() checks real install locations (Program Files, /opt, …) for exes: on a host that has
 // Chromium browsers the "browser isn't installed" assertions below can't hold — skip there.
        if browsers(&o.home).iter().any(|b| b.installed(&o.app_dirs)) {
            eprintln!("host has browsers installed; install_into_temp_home needs a clean host, skipping");
            return;
        }
 // : Chrome
        assert!(!status(&o).ok);
        assert!(ensure(&o).unwrap());
        let st = status(&o);
        assert!(st.ok && st.wrapper_ok);
        let chrome = &st.browsers[0];
        assert_eq!(chrome.id, "chrome");
 // : macOS, Linux ; Windows , 
        assert!(chrome.registered && chrome.manifest.starts_with(if cfg!(windows) { &o.data } else { &o.home }), "{chrome:?}");
        let m: Value = serde_json::from_slice(&std::fs::read(&chrome.manifest).unwrap()).unwrap();
        assert_eq!(m["path"].as_str().map(PathBuf::from), Some(o.wrapper()));
        assert_eq!(m["allowed_origins"][0], format!("chrome-extension://{CHROME_EXTENSION_ID}/"));
        if cfg!(windows) {
 // Windows nexusvl.exe,.bat
            assert_eq!(o.wrapper(), o.exe);
            assert!(!o.data.join("nexusvl-native-host.bat").exists());
            assert_eq!(chrome.keys, vec![format!(r"HKCU\Software\Google\Chrome\NativeMessagingHosts\{HOST_NAME}")]);
        } else {
            assert!(std::fs::read_to_string(o.wrapper()).unwrap().contains(&o.exe.display().to_string()));
            assert!(st.browsers[1..].iter().all(|b| !b.registered));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(o.wrapper()).unwrap().permissions().mode() & 0o111, 0o111);
        }
        // Already registered, so don't write again
        assert!(!ensure(&o).unwrap());
        // Another program created a directory for a browser that isn't installed: doesn't count as installed
        let edge = browsers(&o.home).into_iter().find(|b| b.id == "edge").unwrap();
        std::fs::create_dir_all(edge.root.join("NativeMessagingHosts")).unwrap();
        assert!(!edge.installed(&o.app_dirs));
        assert!(status(&o).ok);
 // Edge(, Local State): Edge (Chrome , )
        std::fs::write(edge.root.join("Local State"), b"{}").unwrap();
        assert!(!status(&o).ok);
        assert!(ensure(&o).unwrap());
        assert!(status(&o).browsers.iter().find(|b| b.id == "edge").unwrap().registered);
 // nexusvl ( App ): (Windows: )
        let moved_exe = dir.path().join(if cfg!(windows) { "elsewhere/nexusvl.exe" } else { "elsewhere/nexusvl" });
        std::fs::create_dir_all(moved_exe.parent().unwrap()).unwrap();
        std::fs::write(&moved_exe, b"").unwrap();
        let moved = Install { exe: moved_exe, ..o.clone() };
        assert!(!status(&moved).ok);
        assert!(ensure(&moved).unwrap());
        assert!(status(&moved).ok);
        if !cfg!(windows) {
            assert!(std::fs::read_to_string(o.wrapper()).unwrap().contains("elsewhere"));
        }
 // : (Windows.bat)
        let home = dir.path().join("it's portable");
        let portable = Install { env_home: Some(home.clone()), ..o.clone() };
        assert!(ensure(&portable).unwrap());
        let w = std::fs::read_to_string(portable.wrapper()).unwrap();
 // sh '\'';.bat 
        let want = if cfg!(windows) { home.display().to_string() } else { home.display().to_string().replace('\'', "'\\''") };
        assert!(w.contains(&want), "{w}");
        if cfg!(windows) {
            assert!(portable.wrapper().ends_with("nexusvl-native-host.bat"));
        }
 // (unix )
        #[cfg(unix)]
        {
            let fake = dir.path().join("fake-nexusvl");
            crate::tools::testkit::write_script(&fake, &"#!/bin/sh\nprintf '%s|%s' \"$CAPTAE_HOME\" \"$1\"\n");
            let run = Install { exe: fake, ..portable.clone() };
            assert!(ensure(&run).unwrap());
            let out = std::process::Command::new(run.wrapper()).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&out.stdout), format!("{}|native-host", home.display()));
        }
 // Opera.app(macOS): Opera Chrome 
        #[cfg(target_os = "macos")]
        {
            let opera_only = Install { home: dir.path().join("home2"), app_dirs: vec![dir.path().join("Apps2")], ..o.clone() };
            std::fs::create_dir_all(dir.path().join("Apps2/Opera.app")).unwrap();
            let w = install(&opera_only).unwrap();
            assert!(w.iter().any(|f| f.to_string_lossy().contains("com.operasoftware.Opera/NativeMessagingHosts")));
            assert!(w.iter().any(|f| f.to_string_lossy().contains("Google/Chrome/NativeMessagingHosts")));
            let arc = browsers(&o.home).into_iter().find(|b| b.id == "arc").unwrap();
            assert!(arc.manifest().to_string_lossy().contains("Arc/User Data/NativeMessagingHosts"));
            let aside = browsers(&o.home).into_iter().find(|b| b.id == "aside").unwrap();
            assert!(aside.manifest().ends_with("Library/Application Support/Aside/NativeMessagingHosts/app.nexusvl.bridge.json"));
            assert!(status(&opera_only).ok);
        }
 // --all: ()
        let all = Install { all: true, ..o.clone() };
        let written = install(&all).unwrap();
        if cfg!(windows) {
            assert_eq!(written, vec![all.win_manifest()]);
        } else {
            let mut uniq: Vec<PathBuf> = browsers(&o.home).iter().flat_map(|b| b.manifests()).collect();
            uniq.sort();
            uniq.dedup();
            let flatpaks = browsers(&o.home).iter().filter(|b| matches!(b.sandbox, Some(Sandbox::Flatpak(_)))).count();
            assert_eq!(written.len(), 1 + uniq.len() + flatpaks);
        }
        assert!(status(&all).browsers.iter().all(|b| b.registered), "{:?}", status(&all).browsers.iter().filter(|b| !b.registered).map(|b| b.id).collect::<Vec<_>>());
    }

 /// Linux: Flatpak (flatpak-spawn --host nexusvl), 
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn flatpak_wrapper() {
        let dir = tempfile::tempdir().unwrap();
        let o = Install { all: true, ..opts(dir.path()) };
        install(&o).unwrap();
        let b = browsers(&o.home).into_iter().find(|b| b.id == "chrome-flatpak").unwrap();
        assert!(b.dirs[0].starts_with(o.home.join(".var/app/com.google.Chrome/config/google-chrome")));
        let m: Value = serde_json::from_slice(&std::fs::read(b.manifest()).unwrap()).unwrap();
        let w = PathBuf::from(m["path"].as_str().unwrap());
        assert!(w.starts_with(&b.dirs[0]), "{}", w.display());
        let script = std::fs::read_to_string(&w).unwrap();
        assert!(script.contains("flatpak-spawn --host") && script.contains(&o.exe.display().to_string()), "{script}");
        let st = status(&o);
        let s = st.browsers.iter().find(|x| x.id == "chrome-flatpak").unwrap();
        assert!(s.registered && s.host_access == Some(false));
        assert_eq!(s.fix.as_deref(), Some("flatpak override --user --talk-name=org.freedesktop.Flatpak com.google.Chrome"));
        // The user granted permission
        let ov = o.home.join(".local/share/flatpak/overrides");
        std::fs::create_dir_all(&ov).unwrap();
        std::fs::write(ov.join("com.google.Chrome"), "[Session Bus Policy]\norg.freedesktop.Flatpak=talk\n").unwrap();
        assert_eq!(status(&o).browsers.iter().find(|x| x.id == "chrome-flatpak").unwrap().host_access, Some(true));
 // Snap , Chrome Dev 
        let snap = browsers(&o.home).into_iter().find(|b| b.id == "chromium-snap").unwrap();
        assert_eq!(snap.sandbox, Some(Sandbox::Snap));
        assert!(snap.manifest().ends_with("snap/chromium/common/chromium/NativeMessagingHosts/app.nexusvl.bridge.json"));
        let dev = browsers(&o.home).into_iter().find(|b| b.id == "chrome-dev").unwrap();
        assert!(dev.manifest().starts_with(o.home.join(".config/google-chrome-unstable")));
 // : CAPTAE_HOME flatpak-spawn --env 
        assert!(flatpak_wrapper_script(Path::new("/opt/x/nexusvl"), Some(Path::new("/h/it's"))).contains("'--env=CAPTAE_HOME=/h/it'\\''s'"));
    }

 /// Windows, Linux (: )
    #[test]
    fn marks_match_paths() {
        let b = |id: &'static str, marks: Vec<&'static str>| Browser { id, name: id, root: PathBuf::new(), dirs: vec![], app: "", keys: vec![], exes: vec![], marks, sandbox: None };
        let t = vec![
            b("chrome", vec!["google/chrome/application/chrome.exe", "/opt/google/chrome/chrome"]),
            b("chrome-canary", vec!["google/chrome sxs/application/chrome.exe"]),
            b("edge", vec!["microsoft/edge/application/msedge.exe", "/opt/microsoft/msedge/msedge"]),
            b("opera", vec!["programs/opera/*/opera.exe", "programs/opera/opera.exe"]),
            b("arc", vec!["windowsapps/thebrowsercompany.arc_*/arc.exe"]),
            b("chromium-snap", vec!["/snap/chromium/*/usr/lib/chromium-browser/chrome"]),
        ];
        let id = |p: &str| browser_of_path(Path::new(p), &t);
        assert_eq!(id(r"C:\Program Files\Google\Chrome\Application\chrome.exe"), Some("chrome"));
 assert_eq!(id(r"C:\Users\\AppData\Local\Google\Chrome\Application\chrome.exe"), Some("chrome"));
        assert_eq!(id(r"c:\program files (x86)\microsoft\edge\application\MSEDGE.EXE"), Some("edge"));
        assert_eq!(id(r"C:\Users\a\AppData\Local\Google\Chrome SxS\Application\chrome.exe"), Some("chrome-canary"));
        assert_eq!(id(r"C:\Users\a\AppData\Local\Programs\Opera\115.0.5322.68\opera.exe"), Some("opera"));
        assert_eq!(id(r"C:\Program Files\WindowsApps\TheBrowserCompany.Arc_1.43.0.0_x64__ttt1ap7aakyb4\Arc.exe"), Some("arc"));
        assert_eq!(id("/opt/google/chrome/chrome"), Some("chrome"));
        assert_eq!(id("/opt/microsoft/msedge/msedge"), Some("edge"));
        assert_eq!(id("/snap/chromium/3013/usr/lib/chromium-browser/chrome"), Some("chromium-snap"));
        // Unrecognizable ones
        assert_eq!(id(r"C:\Windows\System32\cmd.exe"), None);
        assert_eq!(id(r"C:\Program Files\NexusVL\nexusvl-desktop.exe"), None);
        assert_eq!(id("/usr/bin/bash"), None);
        assert_eq!(id(r"C:\x\Google\Chrome\Application\chrome_proxy.exe"), None);
        assert!(is_launcher(Path::new(r"C:\Windows\System32\CMD.EXE")) && is_launcher(Path::new("/bin/sh")));
        assert!(!is_launcher(Path::new(r"C:\Windows\explorer.exe")));
    }

    #[test]
    fn origin_arg() {
        assert!(is_browser_origin("chrome-extension://docjnhebpmdchlahmhkjladmehlcfkcp/"));
        assert!(!is_browser_origin("native-host") && !is_browser_origin("--parent-window=0"));
    }

 /// → (macOS )
    #[cfg(target_os = "macos")]
    #[test]
    fn browser_from_path() {
        let t = browsers(Path::new("/Users/x"));
        let id = |p: &str| browser_of_path(Path::new(p), &t);
        assert_eq!(id("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"), Some("chrome"));
        assert_eq!(id("/Applications/Arc.app/Contents/MacOS/Arc"), Some("arc"));
        assert_eq!(id("/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge"), Some("edge"));
        assert_eq!(id("/Applications/Brave Browser.app/Contents/MacOS/Brave Browser"), Some("brave"));
        assert_eq!(id("/Applications/Vivaldi.app/Contents/MacOS/Vivaldi"), Some("vivaldi"));
        assert_eq!(id("/Users/x/Applications/Aside.app/Contents/MacOS/Aside"), Some("aside"));
        assert_eq!(id("/Applications/Opera GX.app/Contents/MacOS/Opera"), Some("opera-gx"));
        assert_eq!(id("/Applications/Opera.app/Contents/MacOS/Opera"), Some("opera"));
        assert_eq!(id("/Applications/Chromium.app/Contents/MacOS/Chromium"), Some("chromium"));
        assert_eq!(id("/Applications/Google Chrome Beta.app/Contents/MacOS/Google Chrome Beta"), Some("chrome-beta"));
        assert_eq!(id("/Applications/Microsoft Edge Canary.app/Contents/MacOS/Microsoft Edge Canary"), Some("edge-canary"));
 // "": Puppeteer Chrome for Testing, AppTranslocation 
        assert_eq!(
            id("/Users/x/.cache/puppeteer/chrome/mac_arm-131/chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing"),
            Some("chrome-for-testing")
        );
        assert_eq!(id("/private/var/folders/ab/T/AppTranslocation/1234/d/Arc.app/Contents/MacOS/Arc"), Some("arc"));
        // Helper programs inside a browser: recognize by the outer bundle
        assert_eq!(
            id("/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Versions/131/Helpers/Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper"),
            Some("chrome")
        );
        // The bundle was renamed: go by the program name
 assert_eq!(id("/Applications/Chrome.app/Contents/MacOS/Google Chrome"), Some("chrome"));
 // : Safari, shell, NexusVL 
        assert_eq!(id("/Applications/Safari.app/Contents/MacOS/Safari"), None);
        assert_eq!(id("/bin/bash"), None);
        assert_eq!(id("/Applications/NexusVL.app/Contents/MacOS/nexusvl-desktop"), None);
    }

 /// : shell , MAX_HOPS ( macOS , )
    #[test]
    fn browser_from_parents() {
        let mk = |id: &'static str, app: &'static str| Browser { id, name: id, root: PathBuf::new(), dirs: vec![], app, keys: vec![], exes: vec![], marks: vec![], sandbox: None };
        let t = vec![mk("chrome", "Google Chrome.app"), mk("arc", "Arc.app")];
        let procs: std::collections::HashMap<u32, (&str, u32)> = [
            (500, ("/Applications/Arc.app/Contents/MacOS/Arc", 1)),
            (600, ("/bin/sh", 500)),
            (601, ("/bin/zsh", 600)),
            (700, ("/Applications/Safari.app/Contents/MacOS/Safari", 1)),
            (710, ("/bin/sh", 700)),
            (800, ("/usr/bin/env", 801)),
            (801, ("/bin/bash", 802)),
            (802, ("/bin/sh", 803)),
            (803, ("/bin/sh", 500)),
            (900, ("/Applications/NexusVL.app/Contents/MacOS/nexusvl-desktop", 1)),
            (950, ("/bin/sh", 900)),
        ]
        .into_iter()
        .collect();
        let look = |pid: u32| procs.get(&pid).map(|(p, parent)| (PathBuf::from(p), *parent));
 // exec : 
        assert_eq!(detect_from(500, look, &t), Some("arc"));
 // shell
        assert_eq!(detect_from(600, look, &t), Some("arc"));
        assert_eq!(detect_from(601, look, &t), Some("arc"));
        // An unrecognizable program: stop, don't keep guessing up the tree
        assert_eq!(detect_from(700, look, &t), None);
        assert_eq!(detect_from(710, look, &t), None);
 // shell : , 
        assert_eq!(detect_from(800, look, &t), None);
        // A host started by the desktop app's “Test connection”
        assert_eq!(detect_from(950, look, &t), None);
        // Reached the top, the process is already gone
        assert_eq!(detect_from(1, look, &t), None);
        assert_eq!(detect_from(4242, look, &t), None);
    }

 /// (macOS proc_pidpath / proc_pidinfo, Linux /proc, Windows ): 
    #[cfg(any(unix, windows))]
    #[test]
    fn proc_info_of_self() {
        let (path, parent) = proc_info(std::process::id()).expect("Should read information for the current process");
        assert_eq!(path.canonicalize().unwrap(), std::env::current_exe().unwrap().canonicalize().unwrap());
        #[cfg(unix)]
        assert_eq!(parent, std::os::unix::process::parent_id());
        #[cfg(windows)]
        assert!(parent != 0 && parent != std::process::id());
        assert!(proc_info(0x7fff_fff0).is_none());
    }

    /// The greeting the host passes to the desktop app: the recognized browser wins; when it can't be recognized, the extension's own report
 /// : (, base64 ), 
    #[tokio::test]
    async fn web_page_goes_through_host_into_library() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::portable(dir.path());
        let core = crate::Core::open(crate::Options { paths: paths.clone(), sidecar_dir: None, restore: false }).await.unwrap();
        crate::api::serve(core.clone(), std::sync::Arc::new(|_| {})).await.unwrap();
        let host = Host { paths: paths.clone(), sidecar_dir: None, browser: None, stale: Default::default(), busy: Default::default() };
        let session = "5b1c2f0e-1111-2222-3333-444455556666";
 host.handle("web-put", &json!({"session": session, "path": "page.html", "text": "<!DOCTYPE html><p>", "append": false})).await.unwrap();
 host.handle("web-put", &json!({"session": session, "path": "page.html", "text": "</p>", "append": true})).await.unwrap();
        host.handle("web-put", &json!({"session": session, "path": "thumb.jpg", "b64": "/9j/4AAQ", "append": false})).await.unwrap();
        // Bad paths and bad session ids are all rejected
        assert!(host.handle("web-put", &json!({"session": session, "path": "../x.html", "text": "x"})).await.is_err());
        assert!(host.handle("web-put", &json!({"session": "../../x", "path": "a.html", "text": "x"})).await.is_err());
 let r = host.handle("web-import", &json!({"session": session, "kind": "page", "meta": {"title": "", "url": "https://example.com/a", "desc": "", "name": ""}})).await.unwrap();
        let a = core.lib.get(r["id"].as_i64().unwrap()).unwrap().unwrap();
 assert_eq!((a.kind.as_str(), a.title.as_str(), a.src.as_str()), ("page", "nexusvl", "example.com"));
 assert_eq!(std::fs::read_to_string(&a.path).unwrap(), "<!DOCTYPE html><p></p>");
        assert_eq!(std::fs::read(a.thumb.unwrap()).unwrap(), [0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10]);
        assert!(a.path.starts_with(&paths.documents));
        // Check web pages and whole sites together
        assert_eq!(core.lib.query(&crate::library::Query { kind: Some("web".into()), ..Default::default() }).unwrap().1, 1);
        // The same session handed over again (the extension didn't get the last reply): return the same id, don't store another copy
 let again = host.handle("web-import", &json!({"session": session, "kind": "page", "meta": {"title": ""}})).await.unwrap();
        assert_eq!(again["id"], r["id"]);
        assert_eq!(core.lib.query(&crate::library::Query { kind: Some("web".into()), ..Default::default() }).unwrap().1, 1);
        // Chunks arriving after a cancel aren't written, so the staging folder isn't recreated
        let s2 = "6b1c2f0e-1111-2222-3333-444455556666";
        host.handle("web-put", &json!({"session": s2, "path": "page.html", "text": "a", "append": false})).await.unwrap();
        host.handle("web-cancel", &json!({"session": s2})).await.unwrap();
        assert!(host.handle("web-put", &json!({"session": s2, "path": "page.html", "text": "b", "append": true})).await.is_err());
        assert!(!crate::web::incoming(&paths).join(s2).exists());
    }

    #[tokio::test]
    async fn hello_carries_detected_browser() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::portable(dir.path());
        let core = crate::Core::open(crate::Options { paths: paths.clone(), sidecar_dir: None, restore: false }).await.unwrap();
        crate::api::serve(core.clone(), std::sync::Arc::new(|_| {})).await.unwrap();
        let hello = json!({"type": "hello", "version": "0.4.0", "browser": "chrome"});
        let host = Host { paths: paths.clone(), sidecar_dir: None, browser: Some("arc"), stale: Default::default(), busy: Default::default() };
        let r = host.handle("hello", &hello).await.unwrap();
        assert_eq!(r["app"], true);
 // NexusVL ; , 
        assert_eq!(r["appVersion"], env!("CARGO_PKG_VERSION"));
        assert!(!host.stale.load(std::sync::atomic::Ordering::SeqCst));
        let s = core.extension_status();
        assert!(s.connected);
        assert_eq!((s.browser.as_deref(), s.version.as_deref()), (Some("arc"), Some("0.4.0")));
        let host = Host { browser: None, ..host };
        host.handle("hello", &hello).await.unwrap();
        assert_eq!(core.extension_status().browser.as_deref(), Some("chrome"));
        // The desktop app testing the host itself: doesn't count as the extension visiting, and doesn't change the recorded browser
        let host = Host { browser: Some("edge"), ..host };
        host.handle("hello", &json!({"type": "hello", "test": true})).await.unwrap();
        assert_eq!(core.extension_status().browser.as_deref(), Some("chrome"));
    }

    #[test]
    fn cli_next_to_exe() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("nexusvl-desktop");
        assert!(cli_next_to(&app).is_none());
        let cli = dir.path().join(if cfg!(windows) { "nexusvl.exe" } else { "nexusvl" });
        std::fs::write(&cli, b"").unwrap();
        assert_eq!(cli_next_to(&app), Some(cli));
    }

    #[test]
    fn check_finds_downloads() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::portable(dir.path());
        paths.ensure().unwrap();
        let lib = Library::memory().unwrap();
        let file = paths.movies.join("v.mp4");
        std::fs::write(&file, b"x").unwrap();
        let id = lib
            .add(&crate::library::NewAsset { kind: "video".into(), title: "V".into(), source_url: "https://a.com/720.m3u8".into(), page_url: "https://a.com/watch/1".into(), path: file, ..Default::default() })
            .unwrap();
        let r = check(&lib, &paths, &CheckReq { urls: vec!["https://a.com/1080.m3u8".into(), "https://a.com/720.m3u8".into()], page_url: None }).unwrap();
 let movies = if cfg!(target_os = "macos") { "Movies › NexusVL" } else { "Videos › NexusVL" };
        assert_eq!((r["found"].as_bool(), r["assetId"].as_i64(), r["where"].as_str()), (Some(true), Some(id), Some(movies)));
        let r = check(&lib, &paths, &CheckReq { urls: vec!["https://a.com/other.mp4".into()], page_url: Some("https://a.com/watch/1".into()) }).unwrap();
        assert_eq!(r["assetId"].as_i64(), Some(id));
        let r = check(&lib, &paths, &CheckReq { urls: vec!["https://a.com/other.mp4".into()], page_url: None }).unwrap();
        assert_eq!(r["found"], false);
    }

    /// Saved web pages' and cloned whole sites' source is the page address: the extension's duplicate check doesn't count them (it used to say “already downloaded” for a video on this page)
    #[test]
    fn check_skips_saved_pages_and_sites() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::portable(dir.path());
        paths.ensure().unwrap();
        let lib = Library::memory().unwrap();
        let page = "https://b.com/watch?v=1";
        std::fs::create_dir_all(&paths.documents).unwrap();
        let html = paths.documents.join("p.html");
        std::fs::write(&html, b"<p>").unwrap();
        let site = paths.documents.join("site");
        std::fs::create_dir_all(&site).unwrap();
        for (kind, path) in [("page", html), ("site", site)] {
            lib.add(&crate::library::NewAsset { kind: kind.into(), title: kind.into(), source_url: page.into(), page_url: page.into(), path, ..Default::default() }).unwrap();
        }
        // Neither the video link nor the page address is found
        for req in [CheckReq { urls: vec![page.into()], page_url: None }, CheckReq { urls: vec!["https://b.com/v.mp4".into()], page_url: Some(page.into()) }] {
            assert_eq!(check(&lib, &paths, &req).unwrap()["found"], false);
        }
        assert!(lib.find_by_url(page, true).unwrap().is_none());
        // A video downloaded from the same page still counts (even if the page or whole site is newer than it)
        let file = paths.movies.join("v.mp4");
        std::fs::write(&file, b"x").unwrap();
        let vid = lib.add(&crate::library::NewAsset { kind: "video".into(), title: "V".into(), source_url: page.into(), page_url: page.into(), path: file, ..Default::default() }).unwrap();
        let html2 = paths.documents.join("p2.html");
        std::fs::write(&html2, b"<p>").unwrap();
        lib.add(&crate::library::NewAsset { kind: "page".into(), title: "p2".into(), source_url: page.into(), page_url: page.into(), path: html2, ..Default::default() }).unwrap();
        assert_eq!(check(&lib, &paths, &CheckReq { urls: vec![page.into()], page_url: None }).unwrap()["assetId"].as_i64(), Some(vid));
        assert_eq!(lib.find_by_url(page, true).unwrap().map(|a| a.id), Some(vid));
    }
}

#[cfg(test)]
mod find_by_url_tests {
    use crate::library::*;
    #[test]
    fn find_by_url() {
        let dir = tempfile::tempdir().unwrap();
        let f = |n: &str| {
            let p = dir.path().join(n);
            std::fs::write(&p, b"x").unwrap();
            p
        };
        let l = Library::memory().unwrap();
        let v = f("v.mp4");
        let id = l
            .add(&NewAsset { kind: "video".into(), title: "V".into(), source_url: "https://a.com/v.m3u8".into(), page_url: "https://a.com/watch/1".into(), path: v.clone(), ..Default::default() })
            .unwrap();
        // Converted output carries the same source, but the original download takes priority
        l.add(&NewAsset { kind: "audio".into(), title: "V mp3".into(), source_url: "https://a.com/v.m3u8".into(), path: f("v.mp3"), parent_id: Some(id), ..Default::default() }).unwrap();
        // Images on the same page don't count as this video
        l.add(&NewAsset { kind: "image".into(), title: "img".into(), source_url: "https://a.com/i.jpg".into(), page_url: "https://a.com/watch/2".into(), path: f("i.jpg"), ..Default::default() }).unwrap();
        assert_eq!(l.find_by_url("https://a.com/v.m3u8#t=3", false).unwrap().map(|a| a.id), Some(id));
        assert_eq!(l.find_by_url("https://a.com/watch/1", false).unwrap().map(|a| a.id), None);
        assert_eq!(l.find_by_url("https://a.com/watch/1", true).unwrap().map(|a| a.id), Some(id));
        assert!(l.find_by_url("https://a.com/watch/2", true).unwrap().is_none());
        assert!(l.find_by_url("", true).unwrap().is_none());
        // A deleted file counts as not downloaded
        std::fs::remove_file(&v).unwrap();
        let left = l.find_by_url("https://a.com/v.m3u8", false).unwrap().unwrap();
        assert_eq!(left.kind, "audio");
    }
}
