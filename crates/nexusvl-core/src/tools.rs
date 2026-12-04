//! : yt-dlp, ffmpeg, ffprobe, aria2c, python(faster-whisper), deno(JS ). 
//!
//! All are invoked as subprocesses, without linking their source. This is the premise of the license strategy:
//! ffmpeg(GPL ), aria2(GPLv2+) , "", 
//! NexusVL ( AGPL-3.0, ). docs/LICENSING.md. 
//!
//! : → (yt-dlp) → → PATH Homebrew. 
//! : yt-dlp `--ignore-config` `--js-runtimes`,. 

use crate::config::Settings;
use crate::errors::{ErrorCode, Failure};
use crate::tr;
use anyhow::{anyhow, Result};
use serde::Serialize;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::process::Command;

/// (, , PATH ). , 
/// (`errors::from_anyhow`), 
#[derive(Debug, Clone)]
pub struct Missing {
 /// : yt-dlp, ffmpeg, ffprobe, aria2c, python3, deno
    pub name: String,
    message: String,
}

impl std::fmt::Display for Missing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Missing {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    YtDlp,
    Ffmpeg,
    Ffprobe,
    Aria2,
    Python,
 /// JS : yt-dlp YouTube JS. deno, 
 /// , node / bun
    Deno,
    /// WanGP: WAN-мост к generative-art серверу через MCP stdio + Python subprocess.
    WanGp,
}

impl Tool {
    pub fn exe(self) -> &'static str {
        match self {
            Tool::YtDlp => "yt-dlp",
            Tool::Ffmpeg => "ffmpeg",
            Tool::Ffprobe => "ffprobe",
            Tool::Aria2 => "aria2c",
            Tool::Python => "python3",
            Tool::Deno => "deno",
            Tool::WanGp => "wgp.py",
        }
    }
}

/// yt-dlp JS. 
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JsRuntime {
    /// deno / node / bun / quickjs
    pub kind: &'static str,
    pub path: PathBuf,
 /// custom()/ bundled()/ system(PATH, Homebrew)
    pub source: &'static str,
}

impl JsRuntime {
 /// `--js-runtimes` : deno:/Applications/NexusVL.app/Contents/MacOS/deno
    pub fn arg(&self) -> String {
        format!("{}:{}", self.kind, self.path.display())
    }
}

/// Path → runtime kind (by file name).
pub fn js_kind(p: &Path) -> &'static str {
    let n = p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if n.contains("node") {
        "node"
    } else if n.contains("bun") {
        "bun"
    } else if n.contains("qjs") || n.contains("quickjs") {
        "quickjs"
    } else {
        "deno"
    }
}

// ------------------------------------------------------------------ Runner: , 

/// (yt-dlp, ffmpeg, ffprobe, aria2c, python, JS ),. 
///
/// - (`DesktopRunner`, ): ,. 
/// - Android (`AndroidRunner`): , Android 10 App , 
/// `lib<>.so`(`libffmpeg.so`, `libaria2c.so`......), App. 
/// - iOS(`InProcessRunner`): , (M6)yt-dlp Python , ffmpeg. 
/// , `Missing`( `tool` ). 
///
/// , (`spawn` / `kill_tree` / `kill_all`), , Runner , Runner. 
pub trait Runner: Send + Sync + std::fmt::Debug {
 /// , : desktop / android / in-process
    fn kind(&self) -> &'static str;

    /// Find this tool's program
    fn locate(&self, tb: &Toolbox, t: Tool) -> Result<PathBuf>;

 /// (). : aria2c Rust (engine/direct.rs), 
 /// ffmpeg M3U8 Rust MP4(engine/remux.rs). 
 /// : `tool`(, )
    fn has(&self, tb: &Toolbox, t: Tool) -> bool;

 /// (Android: `LD_LIBRARY_PATH` , ffmpeg )
    fn env(&self) -> Vec<(String, String)> {
        vec![]
    }

 ///. iOS : (M6 )
    fn spawns(&self) -> bool {
        true
    }

 /// yt-dlp (). `target` `locate(YtDlp)` , ,. 
 /// ; Android yt-dlp zipapp(, ), 
    fn ytdlp_command(&self, target: &Path) -> Command {
        Command::new(target)
    }

 /// App yt-dlp( `Toolbox::bundled_ytdlp` , None; Android )
    fn bundled_ytdlp(&self) -> Option<PathBuf> {
        None
    }
}

/// : → (yt-dlp) → → PATH Homebrew
#[derive(Debug, Clone, Copy, Default)]
pub struct DesktopRunner;

impl Runner for DesktopRunner {
    fn kind(&self) -> &'static str {
        "desktop"
    }
    fn locate(&self, tb: &Toolbox, t: Tool) -> Result<PathBuf> {
        tb.desktop_path(t)
    }
    fn has(&self, _tb: &Toolbox, _t: Tool) -> bool {
        true
    }
}

/// Android : App (`ApplicationInfo.nativeLibraryDir`), `lib<>.so`. 
/// A path set in Settings still takes priority (for debugging)
#[derive(Debug, Clone)]
pub struct AndroidRunner {
    pub lib_dir: PathBuf,
}

impl AndroidRunner {
    pub fn new(lib_dir: impl Into<PathBuf>) -> AndroidRunner {
        AndroidRunner { lib_dir: lib_dir.into() }
    }

 /// : yt-dlp → libytdlp.so, aria2c → libaria2c.so, python3 → libpython3.so, JS → libqjs.so(QuickJS)
    pub fn file_name(t: Tool) -> &'static str {
        match t {
            Tool::YtDlp => "libytdlp.so",
            Tool::Ffmpeg => "libffmpeg.so",
            Tool::Ffprobe => "libffprobe.so",
            Tool::Aria2 => "libaria2c.so",
            Tool::Python => "libpython3.so",
            Tool::Deno => "libqjs.so",
            Tool::WanGp => "libwgp.so",
        }
    }
}

impl Runner for AndroidRunner {
    fn kind(&self) -> &'static str {
        "android"
    }
    fn locate(&self, tb: &Toolbox, t: Tool) -> Result<PathBuf> {
        let key = if t == Tool::Deno { "js-runtime" } else { t.exe() };
        if let Some(p) = tb.override_of(key) {
            return Ok(p);
        }
 // , yt-dlp(zipapp): (ytdlp_command )
        if t == Tool::YtDlp && self.lib_dir.join(Self::file_name(t)).is_file() {
            if let Some((_, p)) = tb.managed_ytdlp() {
                return Ok(p);
            }
        }
        let p = self.lib_dir.join(Self::file_name(t));
        if p.is_file() {
            Ok(p)
        } else {
            Err(missing(t.exe()))
        }
    }
    fn has(&self, tb: &Toolbox, t: Tool) -> bool {
        self.locate(tb, t).is_ok()
    }
    fn env(&self) -> Vec<(String, String)> {
        vec![("LD_LIBRARY_PATH".into(), self.lib_dir.display().to_string())]
    }
 /// (libytdlp.so): App yt-dlp. (, , ) zipapp, 
 /// `CAPTAE_YTDLP` (Android 10 , zipapp Python )
    fn ytdlp_command(&self, target: &Path) -> Command {
        let launcher = self.lib_dir.join(Self::file_name(Tool::YtDlp));
        let mut c = Command::new(&launcher);
        if target != launcher {
            c.env("CAPTAE_YTDLP", target);
        }
        c
    }
    fn bundled_ytdlp(&self) -> Option<PathBuf> {
        let p = self.lib_dir.join(Self::file_name(Tool::YtDlp));
        p.is_file().then_some(p)
    }
}

/// iOS:. M6 Python(yt-dlp) ffmpeg ; , 
/// `Missing`(`errors::from_anyhow` `tool`)
#[derive(Debug, Clone, Copy, Default)]
pub struct InProcessRunner;

impl Runner for InProcessRunner {
    fn kind(&self) -> &'static str {
        "in-process"
    }
    fn locate(&self, _tb: &Toolbox, t: Tool) -> Result<PathBuf> {
        Err(anyhow::Error::new(Missing { name: t.exe().into(), message: tr!("{name} can't run on this device yet", name = t.exe()) }))
    }
    fn has(&self, _tb: &Toolbox, _t: Tool) -> bool {
        false
    }
    fn spawns(&self) -> bool {
        false
    }
}

fn missing(name: &str) -> anyhow::Error {
    anyhow::Error::new(Missing { name: name.into(), message: tr!("Can't find {name}. Set its path in Settings or reinstall NexusVL", name = name) })
}

#[derive(Debug, Clone)]
pub struct Toolbox {
 /// sidecar (Tauri externalBin )
    pub sidecar_dir: Option<PathBuf>,
    pub overrides: Vec<(String, PathBuf)>,
 /// : yt-dlp `<data>/engines/yt-dlp/<>/`
    pub data_dir: Option<PathBuf>,
 /// (system / none / manual), 
    pub proxy_mode: String,
    pub proxy_url: String,
    /// How an external program is found on this platform and whether it runs (desktop app by default)
    pub runner: std::sync::Arc<dyn Runner>,
}

impl Default for Toolbox {
    fn default() -> Self {
        Toolbox { sidecar_dir: None, overrides: vec![], data_dir: None, proxy_mode: String::new(), proxy_url: String::new(), runner: std::sync::Arc::new(DesktopRunner) }
    }
}

impl Toolbox {
 /// Runner()
    pub fn with_runner(mut self, runner: std::sync::Arc<dyn Runner>) -> Self {
        self.runner = runner;
        self
    }

 /// (). `Runner::has`
    pub fn has(&self, t: Tool) -> bool {
        self.runner.has(self, t)
    }

    pub fn from_settings(s: &Settings, sidecar_dir: Option<PathBuf>, data_dir: Option<PathBuf>) -> Self {
        let mut overrides = vec![];
        for (k, v) in [("yt-dlp", &s.ytdlp_path), ("ffmpeg", &s.ffmpeg_path), ("aria2c", &s.aria2_path), ("python3", &s.python_path), ("js-runtime", &s.js_runtime_path)] {
            if !v.trim().is_empty() {
                overrides.push((k.to_string(), PathBuf::from(v.trim())));
            }
        }
 // ffprobe ffmpeg : , ffmpeg ffprobe(ffmpeg.exe → ffprobe.exe, ffmpeg-9 → ffprobe-9), 
 // ffmpeg ffprobe
        if !s.ffmpeg_path.trim().is_empty() {
            let p = PathBuf::from(s.ffmpeg_path.trim());
            if let Some(dir) = p.parent() {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let probe = if name.to_ascii_lowercase().contains("ffmpeg") { replace_ci(&name, "ffmpeg", "ffprobe") } else { exe_name("ffprobe") };
                overrides.push(("ffprobe".into(), dir.join(probe)));
            }
        }
        Toolbox { sidecar_dir, overrides, data_dir, proxy_mode: s.proxy_mode.clone(), proxy_url: s.proxy_url.clone(), ..Default::default() }
    }

    fn override_of(&self, key: &str) -> Option<PathBuf> {
        self.overrides.iter().find(|(k, _)| k == key).map(|(_, p)| p.clone())
    }

 /// yt-dlp: Tauri `yt-dlp/` , sidecar. 
 /// (`bundled_ytdlp_candidates`). Android: ( App )
    pub fn bundled_ytdlp(&self) -> Option<PathBuf> {
        if let Some(p) = self.runner.bundled_ytdlp() {
            return Some(p);
        }
        let dir = self.sidecar_dir.as_ref()?;
        bundled_ytdlp_candidates(dir).into_iter().find(|p| p.is_file())
    }

 /// , , yt-dlp( None). 
    pub fn managed_ytdlp(&self) -> Option<(String, PathBuf)> {
        crate::updater::active_engine_as(self.data_dir.as_deref()?, crate::updater::flavor_of(self.runner.kind()))
    }

    /// Whether the desktop app uses the one installed by auto-update: it exists, and isn't older than the one bundled with the installer.
 /// NexusVL yt-dlp, yt-dlp (), 
    fn managed_ytdlp_in_use(&self) -> Option<PathBuf> {
        let (v, p) = self.managed_ytdlp()?;
        let bundled = self.bundled_ytdlp().as_deref().and_then(bundled_ytdlp_version);
        match bundled {
            Some(b) if crate::updater::newer(&b, &v) => None,
            _ => Some(p),
        }
    }

 /// yt-dlp : custom / managed / bundled / system
    pub fn ytdlp_source(&self) -> &'static str {
        if self.override_of("yt-dlp").is_some() {
            "custom"
        } else if self.managed_ytdlp_in_use().is_some() {
            "managed"
        } else if self.bundled_ytdlp().is_some() {
            "bundled"
        } else {
            "system"
        }
    }

 /// : → → PATH. ,. 
    pub fn base_ytdlp(&self) -> Option<PathBuf> {
        self.override_of("yt-dlp").or_else(|| self.bundled_ytdlp()).or_else(|| which("yt-dlp"))
    }

 /// ( Runner ; , iOS `Missing`)
    pub fn path(&self, t: Tool) -> Result<PathBuf> {
        self.runner.locate(self, t)
    }

 /// (`DesktopRunner` )
    fn desktop_path(&self, t: Tool) -> Result<PathBuf> {
        let name = t.exe();
        if t == Tool::Deno {
            return self.js_runtime().map(|r| r.path).ok_or_else(|| anyhow::Error::new(Missing { name: name.into(), message: tr!("Can't find deno. Choose a JS runtime in Settings or reinstall NexusVL") }));
        }
        if let Some(p) = self.override_of(name) {
            return Ok(p);
        }
        if t == Tool::YtDlp {
            if let Some(p) = self.managed_ytdlp_in_use() {
                return Ok(p);
            }
            if let Some(p) = self.bundled_ytdlp() {
                return Ok(p);
            }
        } else if let Some(dir) = &self.sidecar_dir {
            let p = dir.join(exe_name(name));
            if p.exists() {
                return Ok(p);
            }
        }
        if t == Tool::Python {
            for n in ["python3", "python"] {
                if let Some(p) = which(n) {
                    return Ok(p);
                }
            }
        }
        which(name).ok_or_else(|| missing(name))
    }

 /// yt-dlp JS : → deno → PATH / Homebrew deno, node, bun. 
 /// Runner (Android QuickJS)
    pub fn js_runtime(&self) -> Option<JsRuntime> {
        if let Some(p) = self.override_of("js-runtime") {
            return Some(JsRuntime { kind: js_kind(&p), path: p, source: "custom" });
        }
        if self.runner.kind() != "desktop" {
            return self.runner.locate(self, Tool::Deno).ok().map(|p| JsRuntime { kind: js_kind(&p), path: p, source: "bundled" });
        }
        if let Some(dir) = &self.sidecar_dir {
            let p = dir.join(exe_name("deno"));
            if p.is_file() {
                return Some(JsRuntime { kind: "deno", path: p, source: "bundled" });
            }
        }
 // deno, bun (Windows %USERPROFILE%\.deno\bin\deno.exe)
        let home = crate::util::home_dir();
        for (kind, extra) in [("deno", home.join(".deno/bin").join(exe_name("deno"))), ("node", PathBuf::new()), ("bun", home.join(".bun/bin").join(exe_name("bun")))] {
            if let Some(p) = which(kind).or_else(|| is_exe(&extra).then(|| extra.clone())) {
                return Some(JsRuntime { kind, path: p, source: "system" });
            }
        }
        None
    }

    /// The proxy actually to use now (when following the system, the system setting is re-read every 30 seconds).
    pub fn proxy(&self) -> crate::net::Effective {
        crate::net::effective_from(&self.proxy_mode, &self.proxy_url)
    }

    pub fn command(&self, t: Tool) -> Result<Command> {
        let p = self.path(t)?;
        let c = if t == Tool::YtDlp { self.runner.ytdlp_command(&p) } else { Command::new(&p) };
        let mut c = self.prepare(c, t);
        for (k, v) in self.runner.env() {
            c.env(k, v);
        }
        Ok(c)
    }

 /// yt-dlp(, ), , JS ,. 
 /// Android `exe` zipapp, (`Runner::ytdlp_command`)
    pub fn ytdlp_at(&self, exe: &Path) -> Command {
        let mut c = self.prepare(self.runner.ytdlp_command(exe), Tool::YtDlp);
        for (k, v) in self.runner.env() {
            c.env(k, v);
        }
        c
    }

    fn prepare(&self, mut c: Command, t: Tool) -> Command {
        c.kill_on_drop(true).stdin(std::process::Stdio::null());
        match t {
            Tool::YtDlp => {
 // yt-dlp (~/.config/yt-dlp/config -o, -f, --write-subs, --embed-thumbnail...)
 // NexusVL , , , 
                c.arg("--ignore-config");
                python_utf8(&mut c);
 // PATH deno, yt-dlp JS , YouTube This video is not available
 // (DIAGNOSIS 1 ). , , PATH deno 
                if let Some(js) = self.js_runtime() {
                    c.arg("--no-js-runtimes").arg("--js-runtimes").arg(js.arg());
                }
                let eff = self.proxy();
                c.args(crate::net::ytdlp_args(&eff));
                crate::net::apply_env(&mut c, &eff);
 // (`--print after_move:...%(filepath)s`, ) UTF-8. yt-dlp stdout `encode(..., 'ignore')`, 
 // Windows ANSI : "?"": """, NexusVL , ""
 // (2026-11-25 Devin ). PyInstaller yt-dlp PYTHONUTF8 , --encoding
                c.args(["--encoding", "utf-8"]);
            }
            Tool::Aria2 => {
                let eff = self.proxy();
                c.args(crate::net::aria2_args(&eff));
                crate::net::apply_env(&mut c, &eff);
 // Linux: aria2c , , , 
 // https ; ( SSL_CERT_FILE )
                if cfg!(target_os = "linux") && std::env::var_os("SSL_CERT_FILE").is_none() {
                    if let Some(ca) = system_ca_file() {
                        c.arg(format!("--ca-certificate={}", ca.display()));
                    }
                }
                if let Some(m) = aria2_modules(Path::new(c.as_std().get_program())) {
                    c.env("OPENSSL_MODULES", m);
                }
            }
            Tool::Ffmpeg | Tool::Ffprobe => crate::net::apply_env(&mut c, &self.proxy()),
 // (Windows ANSI )
            Tool::Python => python_utf8(&mut c),
            _ => {}
        }
        if matches!(t, Tool::Ffmpeg | Tool::Ffprobe | Tool::YtDlp | Tool::Aria2) {
            ca_bundle(&mut c);
        }
        no_window(&mut c);
        c
    }

    /// Each tool's version, for “Settings › About” and troubleshooting.
    pub async fn versions(&self) -> Vec<(String, Option<String>)> {
        let mut out = vec![];
        for (t, arg) in [(Tool::YtDlp, "--version"), (Tool::Ffmpeg, "-version"), (Tool::Aria2, "--version"), (Tool::Deno, "--version")] {
            let v = match self.command(t) {
                Ok(mut c) => output(c.arg(arg)).await.ok().map(|o| String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("").to_string()),
                Err(_) => None,
            };
            out.push((t.exe().to_string(), v));
        }
        out
    }
}

/// For the onboarding guide and “Settings › About”: whether each external tool was found, its version and actual path.
#[derive(Debug, Clone, serde::Serialize)]
pub struct DepStatus {
    /// ytdlp / ffmpeg / aria2 / deno / whisper
    pub key: &'static str,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
 /// : custom / managed / bundled / system(yt-dlp, JS )
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<&'static str>,
}

impl Toolbox {
    pub async fn status(&self) -> Vec<DepStatus> {
        let mut out = vec![];
        for (key, t, arg) in [("ytdlp", Tool::YtDlp, "--version"), ("ffmpeg", Tool::Ffmpeg, "-version"), ("aria2", Tool::Aria2, "--version"), ("deno", Tool::Deno, "--version")] {
            let path = self.path(t).ok();
            let version = match self.command(t) {
                Ok(mut c) => output(c.arg(arg)).await.ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).lines().next().unwrap_or("").trim().to_string()),
                Err(_) => None,
            };
            let source = match t {
                Tool::YtDlp => Some(self.ytdlp_source()),
                Tool::Deno => self.js_runtime().map(|r| r.source),
                _ => None,
            };
            out.push(DepStatus { key, ok: version.is_some(), version, path, source });
        }
 // : python import faster_whisper 
        let path = self.path(Tool::Python).ok();
        let version = match self.command(Tool::Python) {
            Ok(mut c) => output(c.args(["-c", "import faster_whisper,sys;sys.stdout.write(faster_whisper.__version__)"]))
                .await
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()),
            Err(_) => None,
        };
        out.push(DepStatus { key: "whisper", ok: version.is_some(), version, path, source: None });
        out
    }
}

/// yt-dlp (`dir` ), : 
/// - macOS: `Contents/Resources/yt-dlp/yt-dlp_macos`( `Contents/MacOS/`)
/// - Windows(NSIS): , `yt-dlp\yt-dlp.exe`( `yt-dlp_win.zip` yt-dlp.exe `_internal\`)
/// - Linux:.deb `/usr/bin/`, `/usr/lib/<productName>/`, AppImage `usr/bin` `usr/lib/<productName>`; 
/// `yt-dlp_linux.zip` yt-dlp_linux `_internal/`
/// - : yt-dlp(, )
/// yt-dlp : `version.txt`(fetch-sidecars ), 
pub fn bundled_ytdlp_version(exe: &Path) -> Option<String> {
    let v = std::fs::read_to_string(exe.parent()?.join("version.txt")).ok()?;
    let v = v.trim();
    crate::updater::valid_version(v).then(|| v.to_string())
}

fn bundled_ytdlp_candidates(dir: &Path) -> Vec<PathBuf> {
    let mut v = vec![];
    if cfg!(target_os = "macos") {
        v.push(dir.join("../Resources/yt-dlp/yt-dlp_macos"));
    } else if cfg!(windows) {
        v.push(dir.join("yt-dlp").join("yt-dlp.exe"));
    } else {
 // : x86_64 yt-dlp_linux, ARM yt-dlp_linux_aarch64
        let main = if cfg!(target_arch = "aarch64") { "yt-dlp/yt-dlp_linux_aarch64" } else { "yt-dlp/yt-dlp_linux" };
        for name in ["NexusVL", "nexusvl", "nexusvl-desktop"] {
            v.push(dir.join("../lib").join(name).join(main));
        }
        v.push(dir.join(main));
    }
    v.push(dir.join(exe_name("yt-dlp")));
    v
}

///. (macOS Contents/MacOS, Windows ); 
/// Linux deb AppImage Tauri `<exe >/../lib/NexusVL/` ( /usr/bin ffmpeg, aria2c , 
/// scripts/build-release-linux.sh), nexusvl. , , 
pub fn sidecar_dir_of(exe: &Path) -> Option<PathBuf> {
    let dir = exe.parent()?;
    if cfg!(target_os = "linux") {
        let lib = dir.join("../lib/NexusVL");
        if lib.join("nexusvl").is_file() {
            return Some(lib.canonicalize().unwrap_or(lib));
        }
    }
    Some(dir.to_path_buf())
}

/// , `from` `to`( FFmpeg.exe )
fn replace_ci(s: &str, from: &str, to: &str) -> String {
    match s.to_ascii_lowercase().find(&from.to_ascii_lowercase()) {
        Some(i) => format!("{}{to}{}", &s[..i], &s[i + from.len()..]),
        None => s.to_string(),
    }
}

/// Python (yt-dlp Python) UTF-8,. 
/// Windows ANSI (cp1252, cp936......): yt-dlp `?` `:` `?` `: `, 
/// (`--print after_move:...%(filepath)s`), NexusVL , 
/// ""(2026-11-24 Devin TED, Dailymotion );. 
/// pip. macOS, Linux C, 
pub fn python_utf8(c: &mut Command) {
    c.env("PYTHONIOENCODING", "utf-8").env("PYTHONUTF8", "1").env("PYTHONUNBUFFERED", "1");
}

fn exe_name(n: &str) -> String {
    if cfg!(windows) {
        format!("{n}.exe")
    } else {
        n.to_string()
    }
}

pub fn which(name: impl AsRef<OsStr>) -> Option<PathBuf> {
    let name = name.as_ref();
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
 // / app, Chrome , PATH /usr/bin:/bin:/usr/sbin:/sbin, 
 // Homebrew pipx , ( PATH ). 
 // Linux PATH ~/.local/bin(pipx, pip --user yt-dlp )
    let home = crate::util::home_dir();
    let extra: Vec<PathBuf> = if cfg!(target_os = "macos") {
        vec![PathBuf::from("/opt/homebrew/bin"), PathBuf::from("/usr/local/bin"), home.join(".local/bin")]
    } else if cfg!(target_os = "linux") && !home.as_os_str().is_empty() {
        vec![home.join(".local/bin"), PathBuf::from("/usr/local/bin")]
    } else {
        vec![]
    };
    for d in extra {
        if !dirs.contains(&d) {
            dirs.push(d);
        }
    }
 // Windows:.exe (.bat /.cmd: NexusVL cmd.exe, )
    let win_exe = cfg!(windows) && Path::new(name).extension().is_none();
    for dir in dirs {
        let p = dir.join(name);
        if is_exe(&p) {
            return Some(p);
        }
        if win_exe {
            let p = dir.join(format!("{}.exe", name.to_string_lossy()));
            if is_exe(&p) {
                return Some(p);
            }
        }
    }
    None
}

fn is_exe(p: &Path) -> bool {
    p.is_file()
}

/// Windows: (, ). 
/// `Toolbox::command` ( Python , pip)
#[cfg(windows)]
pub fn no_window(c: &mut Command) {
    c.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
}
#[cfg(not(windows))]
pub fn no_window(_: &mut Command) {}

/// Same flag for a synchronous `std::process::Command` (blocking pools).
#[cfg(windows)]
pub fn no_window_std(c: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    c.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
}
#[cfg(not(windows))]
pub fn no_window_std(_: &mut std::process::Command) {}

/// ffmpeg 9 OpenSSL: , , https 
/// "certificate verify failed"(2026-11-23 , ). macOS /etc/ssl/cert.pem, 
///. yt-dlp : `--download-sections`, ffmpeg ( certifi, ), 
/// aria2c aria2c. 
/// aria2c : aria2c Homebrew , OpenSSL , Homebrew cert.pem, 
/// Homebrew Mac https "unable to get local issuer certificate"(2026-11-24 Homebrew ). 
///
/// Linux: ffmpeg(BtbN ) OpenSSL, /etc/ssl/cert.pem, Debian / Ubuntu 
/// ( /etc/ssl/certs/ca-certificates.crt), aria2c ; ,. 
/// Windows : ffmpeg(BtbN Windows , schannel, 2026-11-24 FFmpeg-Builds scripts.d/50-schannel.sh, 25-openssl.sh: 
/// OpenSSL Linux ) aria2c( Windows WinTLS); yt-dlp certifi. 
/// SSL_CERT_FILE 
fn ca_bundle(c: &mut Command) {
    if std::env::var_os("SSL_CERT_FILE").is_some() {
        return;
    }
    if let Some(ca) = system_ca_file() {
        c.env("SSL_CERT_FILE", ca);
    }
}

/// (PEM), None
pub fn system_ca_file() -> Option<&'static Path> {
    ca_candidates().iter().map(Path::new).find(|p| p.is_file())
}

fn ca_candidates() -> &'static [&'static str] {
    if cfg!(target_os = "macos") {
        &["/etc/ssl/cert.pem"]
    } else if cfg!(target_os = "linux") {
        &[
 // Debian, Ubuntu, Arch, Gentoo
            "/etc/ssl/certs/ca-certificates.crt",
 // Fedora, RHEL
            "/etc/pki/tls/certs/ca-bundle.crt",
            "/etc/pki/ca-trust/extracted/pem/tls-ca-bundle.pem",
            // openSUSE
            "/etc/ssl/ca-bundle.pem",
            "/var/lib/ca-certificates/ca-bundle.pem",
 // Alpine, 
            "/etc/ssl/cert.pem",
        ]
    } else {
        &[]
    }
}

/// aria2c OpenSSL (Contents/Resources/aria2-libs/ossl-modules), aria2c None. 
/// aria2c Homebrew , libcrypto /opt/homebrew/Cellar/openssl@3/<>/lib/ossl-modules; 
/// aria2 1.37 legacy , ("OSSL_PROVIDER_load 'legacy' failed"). 
/// Mac ; Developer ID ,. (scripts/fetch-sidecars.sh), 
/// aria2c OPENSSL_MODULES (yt-dlp aria2c , aria2c yt-dlp ). 
/// , Homebrew aria2c , 
pub fn aria2_modules(aria2: &Path) -> Option<PathBuf> {
    let d = aria2.parent()?.join("../Resources/aria2-libs/ossl-modules");
    d.join("legacy.dylib").is_file().then_some(d)
}

/// (, , CPU )→. 
pub fn spawn_failure(what: &str, e: &std::io::Error) -> Failure {
    Failure::new(ErrorCode::Tool, tr!("Something's wrong with a download component ({tool} won't start)", tool = what), tr!("Couldn't start an external tool: {tool}: {error}", tool = what, error = e))
}

// ------------------------------------------------------------------ Subprocesses: end together with the descendants they started

/// `spawn`. (, , : future ), 
/// (`kill_tree`). 
///
/// `kill_on_drop`: (yt-dlp) SIGKILL, yt-dlp ffmpeg, 
/// ffmpeg ( FIXES 15 : ffmpeg 23 ). 
///
/// (`process_group(0)` + killpg): NexusVL 
/// ( Ctrl-C, `run.py` `os.killpg(..., SIGKILL)`) yt-dlp ffmpeg,. 
/// NexusVL , ; NexusVL. 
///
/// Windows: Job Object("Job "), ffmpeg, aria2c. 
/// `kill_tree` Job; `Proc` Job , (); 
/// NexusVL , , ,. 
pub struct Proc {
    child: tokio::process::Child,
 /// ( LIVE )
    pid: Option<u32>,
}

impl std::ops::Deref for Proc {
    type Target = tokio::process::Child;
    fn deref(&self) -> &tokio::process::Child {
        &self.child
    }
}

impl std::ops::DerefMut for Proc {
    fn deref_mut(&mut self) -> &mut tokio::process::Child {
        &mut self.child
    }
}

impl Proc {
 /// , stdout, stderr( `Command::output` , )
    pub async fn output(&mut self) -> std::io::Result<std::process::Output> {
        use tokio::io::AsyncReadExt;
        let mut out = self.child.stdout.take();
        let mut err = self.child.stderr.take();
        let fo = async {
            let mut v = Vec::new();
            if let Some(o) = out.as_mut() {
                o.read_to_end(&mut v).await?;
            }
            Ok::<_, std::io::Error>(v)
        };
        let fe = async {
            let mut v = Vec::new();
            if let Some(e) = err.as_mut() {
                e.read_to_end(&mut v).await?;
            }
            Ok::<_, std::io::Error>(v)
        };
        let (status, stdout, stderr) = tokio::try_join!(self.child.wait(), fo, fe)?;
        Ok(std::process::Output { status, stdout, stderr })
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
 // (wait ); 
        if matches!(self.child.try_wait(), Ok(None)) {
            if let Some(pid) = self.child.id() {
                kill_tree(pid);
            }
        }
        if let Some(pid) = self.pid {
            LIVE.lock().unwrap().remove(&pid);
 // Job : (, )
            #[cfg(windows)]
            win::release(pid);
        }
    }
}

/// (`spawn` , ). , SIGTERM `kill_all` : 
/// future , `Proc` 
static LIVE: std::sync::Mutex<std::collections::BTreeSet<u32>> = std::sync::Mutex::new(std::collections::BTreeSet::new());

/// (`Toolbox::command` ). `Proc` , ffmpeg, aria2c. 
pub fn spawn(c: &mut Command) -> std::io::Result<Proc> {
    let child = c.spawn()?;
    let pid = child.id();
    if let Some(p) = pid {
 // Windows: Job. , `kill_tree` 
        #[cfg(windows)]
        if let Some(h) = child.raw_handle() {
            win::adopt(p, h);
        }
        LIVE.lock().unwrap().insert(p);
    }
    Ok(Proc { child, pid })
}

/// , ( `Command::output` ), `spawn`: , 
/// NexusVL (, , ); 
pub async fn output(c: &mut Command) -> std::io::Result<std::process::Output> {
    c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    spawn(c)?.output().await
}

/// : `kill_all`. aria2c, yt-dlp (queue.rs `start`)
static QUITTING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn quitting() -> bool {
    QUITTING.load(std::sync::atomic::Ordering::SeqCst)
}

/// (), (, , `tasks::Partial`). 
/// Download resume files and partially recorded live streams aren't included (resumed and tidied up next time it opens).
/// (`quitting`): 
pub fn kill_all() {
    QUITTING.store(true, std::sync::atomic::Ordering::SeqCst);
    let pids: Vec<u32> = LIVE.lock().unwrap().iter().copied().collect();
    for p in pids {
        kill_tree(p);
    }
    crate::tasks::discard_partials();
}

/// : SIGSTOP(, , 
/// launchd, ), SIGKILL. 
#[cfg(unix)]
pub fn kill_tree(root: u32) {
    let me = std::process::id() as i32;
    let mut seen: Vec<i32> = vec![];
    let mut stack = vec![root as i32];
 // : , fork 
    for _ in 0..2 {
        while let Some(p) = stack.pop() {
            if p <= 1 || p == me || seen.contains(&p) {
                continue;
            }
            unsafe { sys::kill(p, sys::SIGSTOP) };
            seen.push(p);
            stack.extend(sys::children(p));
        }
        stack = seen.iter().flat_map(|p| sys::children(*p)).filter(|c| !seen.contains(c)).collect();
        if stack.is_empty() {
            break;
        }
    }
    for p in seen {
        unsafe { sys::kill(p, sys::SIGKILL) };
    }
}

/// (Windows): Job(`spawn` , ), 
/// ( Job , Job ), ,. 
/// Windows , : 
#[cfg(windows)]
pub fn kill_tree(root: u32) {
    let me = std::process::id();
    if root == 0 || root == me {
        return;
    }
    win::terminate_job(root);
    // The processes found (pid, creation time). The first pass goes down from the root and ends them all; the second pass goes down again from those found, ending only newly appeared ones
    // (ones already ended aren't touched again: their pid may already have been reused by another program)
    let mut seen: Vec<(u32, u64)> = vec![(root, win::created(root).unwrap_or(0))];
    let mut done = 0;
    for _ in 0..2 {
        let table = win::snapshot();
        let mut stack = seen.clone();
        while let Some((p, born)) = stack.pop() {
            for &(c, _) in table.iter().filter(|(c, parent)| *parent == p && *c != 0 && *c != me && *c != p) {
                if seen.iter().any(|(s, _)| *s == c) {
                    continue;
                }
                let t = win::created(c);
                if t.is_some_and(|t| t < born) {
                    continue;
                }
                seen.push((c, t.unwrap_or(born)));
                stack.push((c, t.unwrap_or(born)));
            }
        }
        if seen.len() == done {
            break;
        }
        for (p, _) in &seen[done..] {
            win::terminate(*p);
        }
        done = seen.len();
    }
}

#[cfg(not(any(unix, windows)))]
pub fn kill_tree(_root: u32) {}

/// (SIGINT, Ctrl-C ), ,. 
/// "": yt-dlp ffmpeg ( ffmpeg q), ; 
/// aria2c. , `kill_tree`. 
/// Returns whether the request was delivered: when not, the caller needn't wait and should end the process tree right away and tidy up what was recorded itself
#[cfg(unix)]
pub fn interrupt(pid: u32) -> bool {
    pid > 1 && pid as i32 != std::process::id() as i32 && unsafe { sys::kill(pid as i32, sys::SIGINT) } == 0
}

/// Windows SIGINT. CREATE_NO_WINDOW, ; Ctrl-C
/// (`GenerateConsoleCtrlEvent(CTRL_C_EVENT)`), : 
/// - yt-dlp(Python) Ctrl-C KeyboardInterrupt, , (`ExternalFD.real_download` `is_live` ), 
/// ffmpeg Ctrl-C, (yt-dlp : Windows ffmpeg ); 
/// - aria2c Ctrl-C(SIGINT). 
///
/// CTRL_BREAK + CREATE_NEW_PROCESS_GROUP: Python Ctrl-Break ( KeyboardInterrupt), yt-dlp ; 
/// aria2c SIGINT. Ctrl-C. 
///
/// , (FreeConsole / AttachConsole), , , 
/// : `nexusvl __ctrl-c <pid>`( `send_ctrl_c`), ,. 
/// nexusvl() false, : , ffmpeg 
#[cfg(windows)]
pub fn interrupt(pid: u32) -> bool {
    use std::os::windows::process::CommandExt;
    if pid == 0 || pid == std::process::id() {
        return false;
    }
    let Some(helper) = ctrl_c_helper() else {
 tracing::info!(" nexusvl, Ctrl-C, ");
        return false;
    };
    let mut c = std::process::Command::new(&helper);
    c.arg(CTRL_C_ARG).arg(pid.to_string()).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    c.creation_flags(windows_sys::Win32::System::Threading::DETACHED_PROCESS);
    match c.status() {
        Ok(s) => s.success(),
        Err(e) => {
 tracing::warn!(" {} Ctrl-C : {e}", helper.display());
            false
        }
    }
}

#[cfg(not(any(unix, windows)))]
pub fn interrupt(_pid: u32) -> bool {
    false
}

/// : `nexusvl __ctrl-c <pid>`, `interrupt` (Windows)
pub const CTRL_C_ARG: &str = "__ctrl-c";

/// Ctrl-C : nexusvl(); nexusvl.exe( sidecar); 
/// target/<profile>/deps/ , nexusvl.exe 
#[cfg(windows)]
fn ctrl_c_helper() -> Option<PathBuf> {
    let me = std::env::current_exe().ok()?;
    if me.file_stem().is_some_and(|s| s.eq_ignore_ascii_case("nexusvl")) {
        return Some(me);
    }
    let dir = me.parent()?;
    [dir.join("nexusvl.exe"), dir.join("../nexusvl.exe")].into_iter().find(|p| p.is_file())
}

/// `nexusvl __ctrl-c <pid>` : , Ctrl-C. : 
/// , Ctrl-C. true
#[cfg(windows)]
pub fn send_ctrl_c(pid: u32) -> bool {
    use windows_sys::Win32::System::Console::{AttachConsole, FreeConsole, GenerateConsoleCtrlEvent, SetConsoleCtrlHandler, CTRL_C_EVENT};
    unsafe {
        FreeConsole();
        if AttachConsole(pid) == 0 {
            return false;
        }
 // , Ctrl-C
        SetConsoleCtrlHandler(None, 1);
        let ok = GenerateConsoleCtrlEvent(CTRL_C_EVENT, 0) != 0;
 // Ctrl-C , 
        std::thread::sleep(Duration::from_millis(300));
        FreeConsole();
        ok
    }
}

#[cfg(not(windows))]
pub fn send_ctrl_c(_pid: u32) -> bool {
    false
}

/// : (unix: kill 0 , ; Windows: `alive`)
#[cfg(all(test, unix))]
pub(crate) fn test_alive(pid: u32) -> bool {
    unsafe { sys::kill(pid as i32, 0) == 0 }
}

#[cfg(all(test, windows))]
pub(crate) fn test_alive(pid: u32) -> bool {
    alive(pid)
}

/// (kill 0 ; , EPERM, ). 
/// The extension host uses this to tell whether the desktop app is “not running” or “just didn't reply for a moment”
#[cfg(unix)]
pub fn alive(pid: u32) -> bool {
    if pid <= 1 {
        return false;
    }
    let r = unsafe { sys::kill(pid as i32, 0) };
    r == 0 || std::io::Error::last_os_error().raw_os_error() == Some(1)
}

/// (Windows: , STILL_ACTIVE; "", )
#[cfg(windows)]
pub fn alive(pid: u32) -> bool {
    pid != 0 && win::alive(pid)
}

#[cfg(not(any(unix, windows)))]
pub fn alive(_pid: u32) -> bool {
    true
}

#[cfg(windows)]
pub(crate) mod win {
    use std::collections::BTreeMap;
    use std::sync::Mutex;
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED, FILETIME, HANDLE, INVALID_HANDLE_VALUE, STILL_ACTIVE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, GetProcessTimes, OpenProcess, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE};

 /// Job: → Job ( usize: static)
    static JOBS: Mutex<BTreeMap<u32, usize>> = Mutex::new(BTreeMap::new());

 /// "" Job,. ( NexusVL Job ), 
 /// `kill_tree` 
    pub fn adopt(pid: u32, process: std::os::windows::io::RawHandle) {
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return;
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = SetInformationJobObject(job, JobObjectExtendedLimitInformation, &info as *const _ as *const _, std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32) != 0
                && AssignProcessToJobObject(job, process as HANDLE) != 0;
            if !ok {
 tracing::debug!(" {pid} Job({}), ", GetLastError());
                CloseHandle(job);
                return;
            }
            if let Some(old) = JOBS.lock().unwrap().insert(pid, job as usize) {
                CloseHandle(old as HANDLE);
            }
        }
    }

 /// Job ( Job )
    pub fn terminate_job(pid: u32) {
        if let Some(j) = JOBS.lock().unwrap().get(&pid) {
            unsafe { TerminateJobObject(*j as HANDLE, 1) };
        }
    }

 /// Job (KILL_ON_JOB_CLOSE: )
    pub fn release(pid: u32) {
        if let Some(j) = JOBS.lock().unwrap().remove(&pid) {
            unsafe { CloseHandle(j as HANDLE) };
        }
    }

    /// Every process's (pid, parent pid)
    pub fn snapshot() -> Vec<(u32, u32)> {
        let mut out = vec![];
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE || snap.is_null() {
                return out;
            }
            let mut e: PROCESSENTRY32W = std::mem::zeroed();
            e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            if Process32FirstW(snap, &mut e) != 0 {
                loop {
                    out.push((e.th32ProcessID, e.th32ParentProcessID));
                    if Process32NextW(snap, &mut e) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
        }
        out
    }

    /// Direct children (by the snapshot's parent pid; ones created earlier than the parent don't count: that's a reused pid)
    #[cfg(test)]
    pub fn children(pid: u32) -> Vec<u32> {
        let born = created(pid).unwrap_or(0);
        snapshot().into_iter().filter(|(c, p)| *p == pid && *c != 0 && *c != pid && created(*c).is_none_or(|t| t >= born)).map(|(c, _)| c).collect()
    }

 /// (FILETIME, 100 ), None
    pub fn created(pid: u32) -> Option<u64> {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return None;
            }
            let z = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
            let (mut c, mut e, mut k, mut u) = (z, z, z, z);
            let ok = GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u) != 0;
            CloseHandle(h);
            ok.then(|| (c.dwHighDateTime as u64) << 32 | c.dwLowDateTime as u64)
        }
    }

 /// (QueryFullProcessImageNameW), None. 
    pub fn image_path(pid: u32) -> Option<std::path::PathBuf> {
        use std::os::windows::ffi::OsStringExt;
        use windows_sys::Win32::System::Threading::{QueryFullProcessImageNameW, PROCESS_NAME_WIN32};
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return None;
            }
            let mut buf = vec![0u16; 32 * 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) != 0;
            CloseHandle(h);
            ok.then(|| std::path::PathBuf::from(std::ffi::OsString::from_wide(&buf[..len as usize])))
        }
    }

    pub fn terminate(pid: u32) {
        unsafe {
            let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
            if !h.is_null() {
                TerminateProcess(h, 1);
                CloseHandle(h);
            }
        }
    }

    pub fn alive(pid: u32) -> bool {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return GetLastError() == ERROR_ACCESS_DENIED;
            }
            let mut code = 0u32;
            let ok = GetExitCodeProcess(h, &mut code) != 0;
            CloseHandle(h);
            ok && code == STILL_ACTIVE as u32
        }
    }
}

#[cfg(unix)]
mod sys {
    extern "C" {
        pub fn kill(pid: i32, sig: i32) -> i32;
    }
    pub const SIGKILL: i32 = 9;
    pub const SIGINT: i32 = 2;
 // Android target_os "android" "linux", Linux (SIGSTOP 19; 17 Linux SIGCHLD)
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub const SIGSTOP: i32 = 19;
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    pub const SIGSTOP: i32 = 17;

 /// (macOS: libproc proc_listchildpids, libSystem )
    #[cfg(target_os = "macos")]
    pub fn children(pid: i32) -> Vec<i32> {
        extern "C" {
            fn proc_listchildpids(ppid: i32, buffer: *mut std::ffi::c_void, buffersize: i32) -> i32;
        }
        let mut buf = vec![0i32; 1024];
        let n = unsafe { proc_listchildpids(pid, buf.as_mut_ptr().cast(), (buf.len() * std::mem::size_of::<i32>()) as i32) };
        if n <= 0 {
            return vec![];
        }
        buf.truncate((n as usize).min(buf.len()));
        buf.retain(|p| *p > 1);
        buf
    }

 /// (Linux, Android: /proc/*/stat )
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub fn children(pid: i32) -> Vec<i32> {
        let Ok(rd) = std::fs::read_dir("/proc") else { return vec![] };
        rd.flatten()
            .filter_map(|e| e.file_name().to_str().and_then(|n| n.parse::<i32>().ok()))
            .filter(|c| {
                std::fs::read_to_string(format!("/proc/{c}/stat"))
                    .ok()
                    .and_then(|s| s.rsplit_once(')').and_then(|(_, rest)| rest.split_whitespace().nth(1).and_then(|x| x.parse::<i32>().ok())))
                    == Some(pid)
            })
            .collect()
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "android")))]
    pub fn children(_pid: i32) -> Vec<i32> {
        vec![]
    }
}

/// , stderr. 
pub async fn run_ok(mut c: Command) -> Result<Vec<u8>> {
    let what = c.as_std().get_program().to_string_lossy().to_string();
    c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let mut p = spawn(&mut c).map_err(|e| spawn_failure(&what, &e))?;
    let out = p.output().await.map_err(|e| spawn_failure(&what, &e))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let tail: Vec<&str> = err.lines().rev().take(4).collect();
        let tail: Vec<&str> = tail.into_iter().rev().collect();
        return Err(anyhow!("{}", tail.join("\n")));
    }
    Ok(out.stdout)
}

/// , stdout, stderr ( WARNING / ERROR). 
pub struct Ran {
    pub ok: bool,
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: String,
}

///. → ; → ( ffmpeg , `Proc`). 
pub async fn run_full(mut c: Command, timeout: Duration) -> std::result::Result<Ran, Failure> {
    let what = c.as_std().get_program().to_string_lossy().to_string();
    c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let mut p = spawn(&mut c).map_err(|e| spawn_failure(&what, &e))?;
    let fut = p.output();
    match tokio::time::timeout(timeout, fut).await {
        Err(_) => Err(Failure::new(ErrorCode::Network, tr!("No result after {n} seconds. The network may be unstable", n = timeout.as_secs()), format!("{what}: timed out after {}s", timeout.as_secs()))),
        Ok(Err(e)) => Err(spawn_failure(&what, &e)),
        Ok(Ok(o)) => Ok(Ran { ok: o.status.success(), code: o.status.code(), stdout: o.stdout, stderr: String::from_utf8_lossy(&o.stderr).to_string() }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn js_runtime_order() {
        let dir = tempfile::tempdir().unwrap();
 // deno 
        let deno = dir.path().join(exe_name("deno"));
        std::fs::write(&deno, b"").unwrap();
        let tb = Toolbox { sidecar_dir: Some(dir.path().to_path_buf()), ..Default::default() };
        let r = tb.js_runtime().unwrap();
        assert_eq!((r.kind, r.source, r.path.clone()), ("deno", "bundled", deno.clone()));
        assert_eq!(r.arg(), format!("deno:{}", deno.display()));
        // The one set in Settings takes priority, kind by file name
        let s = Settings { js_runtime_path: "/opt/homebrew/bin/node".into(), ..Default::default() };
        let tb = Toolbox::from_settings(&s, Some(dir.path().to_path_buf()), None);
        let r = tb.js_runtime().unwrap();
        assert_eq!((r.kind, r.source), ("node", "custom"));
        assert_eq!(tb.path(Tool::Deno).unwrap(), PathBuf::from("/opt/homebrew/bin/node"));
        assert_eq!(js_kind(Path::new("/Users/a/.bun/bin/bun")), "bun");
        assert_eq!(js_kind(Path::new("/x/qjs")), "quickjs");
    }

    #[test]
    fn sidecar_dir_on_linux_lib() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("usr/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let exe = bin.join("nexusvl-desktop");
 // lib/NexusVL: 
        assert_eq!(sidecar_dir_of(&exe), Some(bin.clone()));
        let lib = dir.path().join("usr/lib/NexusVL");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(lib.join("nexusvl"), b"").unwrap();
        let got = sidecar_dir_of(&exe).unwrap();
        if cfg!(target_os = "linux") {
            assert_eq!(got.canonicalize().unwrap(), lib.canonicalize().unwrap());
        } else {
            assert_eq!(got, bin);
        }
    }

    #[tokio::test]
    async fn ytdlp_gets_js_runtime_and_proxy() {
        let dir = tempfile::tempdir().unwrap();
 // yt-dlp: 
        let fake = testkit::fake(dir.path(), "yt-dlp", "echo \"$@\"\necho \"proxy=$https_proxy\"", "Write-Output ($args -join ' ')\nWrite-Output \"proxy=$env:https_proxy\"");
        std::fs::write(dir.path().join(exe_name("deno")), b"").unwrap();
        let s = Settings { ytdlp_path: fake.display().to_string(), proxy_mode: "manual".into(), proxy_url: "127.0.0.1:7890".into(), ..Default::default() };
        let tb = Toolbox::from_settings(&s, Some(dir.path().to_path_buf()), None);
        assert_eq!(tb.ytdlp_source(), "custom");
        let mut c = tb.command(Tool::YtDlp).unwrap();
        c.arg("URL");
        let out = String::from_utf8(c.output().await.unwrap().stdout).unwrap();
        assert!(out.starts_with("--ignore-config --no-js-runtimes --js-runtimes deno:"), "{out}");
        assert!(out.contains("--proxy http://127.0.0.1:7890 --encoding utf-8 URL"), "{out}");
        assert!(out.contains("proxy=http://127.0.0.1:7890"), "{out}");
 // Python UTF-8(Windows ANSI , )
        let c = tb.command(Tool::YtDlp).unwrap();
        let env = |k: &str| c.as_std().get_envs().find(|(n, _)| *n == OsStr::new(k)).and_then(|(_, v)| v.map(|v| v.to_string_lossy().to_string()));
        assert_eq!((env("PYTHONIOENCODING").as_deref(), env("PYTHONUTF8").as_deref()), (Some("utf-8"), Some("1")));
        assert!(out.contains("--encoding utf-8"), "{out}");
    }

 /// aria2c OPENSSL_MODULES( OpenSSL ); aria2c. 
    /// Look only at what's set on the command, without running it (running it would let this test process's own environment variables affect the result)
    #[test]
    fn bundled_aria2_gets_openssl_modules() {
        let dir = tempfile::tempdir().unwrap();
 // : Contents/MacOS/aria2c, Contents/Resources/aria2-libs/ossl-modules/legacy.dylib
        let macos = dir.path().join("Contents/MacOS");
        let modules = dir.path().join("Contents/Resources/aria2-libs/ossl-modules");
        std::fs::create_dir_all(&macos).unwrap();
        std::fs::create_dir_all(&modules).unwrap();
        let aria2 = macos.join(exe_name("aria2c"));
        std::fs::write(&aria2, b"").unwrap();
        // No proxy: so the test doesn't read this computer's system proxy settings
        let tb = Toolbox { sidecar_dir: Some(macos.clone()), proxy_mode: "off".into(), ..Default::default() };
 // OPENSSL_MODULES( None)
        let modules_of = |c: &Command| {
            c.as_std().get_envs().find(|(k, _)| *k == OsStr::new("OPENSSL_MODULES")).and_then(|(_, v)| v.map(PathBuf::from))
        };
        let same = |a: &Path, b: &Path| a.canonicalize().unwrap() == b.canonicalize().unwrap();

        // Module not there: don't include it
        assert!(modules_of(&tb.command(Tool::Aria2).unwrap()).is_none());
        assert!(aria2_modules(&aria2).is_none());
        // Module there: include it, pointing at that directory
        std::fs::write(modules.join("legacy.dylib"), b"").unwrap();
 let got = modules_of(&tb.command(Tool::Aria2).unwrap()).expect(" OPENSSL_MODULES");
        assert!(same(&got, &modules), "{}", got.display());
        assert!(same(&aria2_modules(&aria2).unwrap(), &modules));
 // : ffmpeg macOS ( aria2c Homebrew cert.pem)
        if cfg!(target_os = "macos") && std::env::var_os("SSL_CERT_FILE").is_none() && Path::new("/etc/ssl/cert.pem").is_file() {
            let c = tb.command(Tool::Aria2).unwrap();
            let ca = c.as_std().get_envs().find(|(k, _)| *k == OsStr::new("SSL_CERT_FILE")).and_then(|(_, v)| v);
            assert_eq!(ca, Some(OsStr::new("/etc/ssl/cert.pem")));
        }
        // Other tools don't get the module directory
        std::fs::write(macos.join(exe_name("ffmpeg")), b"").unwrap();
        assert!(modules_of(&tb.command(Tool::Ffmpeg).unwrap()).is_none());
 // Homebrew ( Resources/aria2-libs): 
        assert!(aria2_modules(Path::new("/opt/homebrew/bin/aria2c")).is_none());
    }

 /// , ( yt-dlp ffmpeg)( FIXES 15 )
    #[tokio::test]
    async fn timeout_kills_grandchildren() {
        let dir = tempfile::tempdir().unwrap();
        let pidf = dir.path().join("pids");
        let fake = testkit::fake(dir.path(), "fake-ytdlp", &testkit::sh_wait_child(&pidf), &testkit::ps_wait_child(&pidf));
        let pidf2 = pidf.clone();
        let watch = tokio::spawn(async move { testkit::read_pids(&pidf2).await });
 // 2.5 : ( ffmpeg ), 800ms (2026-11-24 ). 
 // Windows PowerShell, , 
        let wait = if cfg!(windows) { 8000 } else { 2500 };
        let f = run_full(Command::new(&fake), Duration::from_millis(wait)).await.err().unwrap();
        assert_eq!(f.code, ErrorCode::Network);
        for p in watch.await.unwrap() {
 assert!(testkit::gone(p).await, " {p} ");
        }
    }

 /// , : future , Proc , 
    #[tokio::test]
    async fn dropped_proc_kills_grandchildren() {
        let dir = tempfile::tempdir().unwrap();
        let pidf = dir.path().join("pids");
        let fake = testkit::fake(dir.path(), "fake-ytdlp", &testkit::sh_wait_child(&pidf), &testkit::ps_wait_child(&pidf));
        let mut c = Command::new(&fake);
        c.kill_on_drop(true).stdout(std::process::Stdio::piped());
        let p = spawn(&mut c).unwrap();
        let root = p.id().unwrap();
        let pids = testkit::read_pids(&pidf).await;
 //. unix: (root) sleep; Windows: cmd(root) PowerShell, PowerShell ping
        #[cfg(unix)]
 assert_eq!(sys::children(root as i32), vec![pids[1] as i32], "Should list direct child processes");
        #[cfg(windows)]
 assert!(win::children(root).contains(&pids[0]) && win::children(pids[0]).contains(&pids[1]), "Should list direct child processes");
        drop(p);
 assert!(testkit::gone(root).await, " {root} ");
        for p in pids {
 assert!(testkit::gone(p).await, " {p} ");
        }
        // Ones that ended normally are unaffected
        let mut c = if cfg!(windows) { Command::new("cmd") } else { Command::new("/bin/echo") };
        if cfg!(windows) {
            c.args(["/c", "echo", "hi"]);
        } else {
            c.arg("hi");
        }
        c.stdout(std::process::Stdio::piped());
        let mut p = spawn(&mut c).unwrap();
        let o = p.output().await.unwrap();
        assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), "hi");
    }

 /// Runner: Android lib*.so(), iOS , Missing( tool); 
    /// The desktop app still says everything is there (an error is reported at startup when it isn't found)
    #[test]
    fn runners() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("libffmpeg.so"), b"").unwrap();
        std::fs::write(dir.path().join("libqjs.so"), b"").unwrap();
        let tb = Toolbox::default().with_runner(std::sync::Arc::new(AndroidRunner::new(dir.path())));
        assert_eq!(tb.path(Tool::Ffmpeg).unwrap(), dir.path().join("libffmpeg.so"));
        assert!(tb.has(Tool::Ffmpeg) && !tb.has(Tool::Aria2) && !tb.has(Tool::YtDlp));
        let e = tb.path(Tool::Aria2).unwrap_err();
        assert_eq!(crate::errors::from_anyhow(&e, "").code, ErrorCode::Tool);
 // JS QuickJS
        let js = tb.js_runtime().unwrap();
        assert_eq!((js.kind, js.path.clone()), ("quickjs", dir.path().join("libqjs.so")));
 // LD_LIBRARY_PATH(ffmpeg )
        let c = tb.command(Tool::Ffmpeg).unwrap();
        let ld = c.as_std().get_envs().find(|(k, _)| *k == OsStr::new("LD_LIBRARY_PATH")).and_then(|(_, v)| v.map(PathBuf::from));
        assert_eq!(ld, Some(dir.path().to_path_buf()));
        // The one set in Settings takes priority
        let s = Settings { ffmpeg_path: "/custom/ffmpeg".into(), ..Default::default() };
        let tb = Toolbox::from_settings(&s, None, None).with_runner(std::sync::Arc::new(AndroidRunner::new(dir.path())));
        assert_eq!(tb.path(Tool::Ffmpeg).unwrap(), PathBuf::from("/custom/ffmpeg"));
 // iOS: 
        let tb = Toolbox::default().with_runner(std::sync::Arc::new(InProcessRunner));
        assert!(!tb.has(Tool::Ffmpeg) && !tb.runner.spawns());
        let e = tb.command(Tool::YtDlp).unwrap_err();
        assert_eq!(crate::errors::from_anyhow(&e, "").code, ErrorCode::Tool);
        assert!(tb.js_runtime().is_none());
        // Desktop app: the default one, always reported as present
        let tb = Toolbox::default();
        assert_eq!(tb.runner.kind(), "desktop");
        assert!(tb.has(Tool::Aria2));
    }

 /// Android yt-dlp: ; (zipapp), (CAPTAE_YTDLP). 
    /// The desktop app starts it the same way (the program itself, no extra environment variables)
    #[test]
    fn android_ytdlp_launcher() {
        let lib = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let launcher = lib.path().join("libytdlp.so");
        let tb = Toolbox { data_dir: Some(data.path().to_path_buf()), ..Default::default() }.with_runner(std::sync::Arc::new(AndroidRunner::new(lib.path())));
        assert!(!tb.has(Tool::YtDlp) && tb.bundled_ytdlp().is_none());
        std::fs::write(&launcher, b"").unwrap();
        let envs = |c: &Command| c.as_std().get_envs().filter_map(|(k, v)| Some((k.to_string_lossy().to_string(), v?.to_string_lossy().to_string()))).collect::<Vec<_>>();
        let ytdlp_env = |c: &Command| envs(c).into_iter().find(|(k, _)| k == "CAPTAE_YTDLP").map(|(_, v)| v);
 // App : 
        assert_eq!((tb.path(Tool::YtDlp).unwrap(), tb.ytdlp_source()), (launcher.clone(), "bundled"));
        assert_eq!(tb.base_ytdlp(), Some(launcher.clone()));
        let c = tb.command(Tool::YtDlp).unwrap();
        assert_eq!((PathBuf::from(c.as_std().get_program()), ytdlp_env(&c)), (launcher.clone(), None));
        // A new version was installed
        let d = crate::updater::engine_dir(data.path()).join("2026.11.23");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("yt-dlp"), b"PK").unwrap();
        std::fs::write(crate::updater::engine_dir(data.path()).join("state.json"), br#"{"active":"2026.11.23"}"#).unwrap();
        let zipapp = d.join("yt-dlp");
        assert_eq!((tb.path(Tool::YtDlp).unwrap(), tb.ytdlp_source()), (zipapp.clone(), "managed"));
        let c = tb.command(Tool::YtDlp).unwrap();
        assert_eq!(PathBuf::from(c.as_std().get_program()), launcher);
        assert_eq!(ytdlp_env(&c), Some(zipapp.display().to_string()));
        assert!(c.as_std().get_args().any(|a| a == "--ignore-config"));
 // ytdlp_at: , LD_LIBRARY_PATH
        let c = tb.ytdlp_at(&zipapp);
        assert_eq!(PathBuf::from(c.as_std().get_program()), launcher);
        assert!(envs(&c).iter().any(|(k, _)| k == "LD_LIBRARY_PATH"));
 // : ytdlp_at , 
        let c = Toolbox::default().ytdlp_at(Path::new("/x/yt-dlp_macos"));
        assert_eq!(PathBuf::from(c.as_std().get_program()), PathBuf::from("/x/yt-dlp_macos"));
        assert!(ytdlp_env(&c).is_none() && !envs(&c).iter().any(|(k, _)| k == "LD_LIBRARY_PATH"));
    }

 /// `alive`: ; ; 
    #[tokio::test]
    async fn alive_checks() {
        assert!(alive(std::process::id()));
        let mut c = if cfg!(windows) { Command::new("cmd") } else { Command::new("/bin/sh") };
        c.args(if cfg!(windows) { ["/c", "exit 0"] } else { ["-c", "exit 0"] });
        let mut child = c.spawn().unwrap();
        let pid = child.id().unwrap();
        child.wait().await.unwrap();
 // unix: wait ; Windows: , STILL_ACTIVE
 assert!(!alive(pid), "{pid} ");
        assert!(!alive(0));
    }

    #[tokio::test]
    async fn spawn_errors_are_tool_failures() {
        let c = Command::new("/nonexistent/nexusvl-test-tool");
        let e = run_ok(c).await.unwrap_err();
        let f = crate::errors::from_anyhow(&e, "");
        assert_eq!(f.code, ErrorCode::Tool);
        let c = Command::new("/nonexistent/nexusvl-test-tool");
        assert_eq!(run_full(c, Duration::from_secs(5)).await.err().unwrap().code, ErrorCode::Tool);
        let mut c = if cfg!(windows) { Command::new("ping") } else { Command::new("/bin/sleep") };
        if cfg!(windows) {
            c.args(["-n", "6", "127.0.0.1"]);
        } else {
            c.arg("5");
        }
        c.kill_on_drop(true);
        let f = run_full(c, Duration::from_millis(200)).await.err().unwrap();
        assert_eq!(f.code, ErrorCode::Network);
    }

    #[test]
    fn ffprobe_follows_ffmpeg() {
        let probe = |ff: &str| Toolbox::from_settings(&Settings { ffmpeg_path: ff.into(), ..Default::default() }, None, None).override_of("ffprobe").unwrap();
        assert_eq!(probe("/opt/homebrew/bin/ffmpeg"), Path::new("/opt/homebrew/bin/ffprobe"));
        assert_eq!(probe("/x/FFmpeg.exe"), Path::new("/x/ffprobe.exe"));
        assert_eq!(probe("/x/ffmpeg-9"), Path::new("/x/ffprobe-9"));
        assert_eq!(probe("/x/fake.cmd"), Path::new("/x").join(exe_name("ffprobe")));
    }

 /// yt-dlp (NexusVL yt-dlp, yt-dlp )
    #[test]
    fn newer_bundled_ytdlp_wins() {
        let dir = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let bundled = bundled_ytdlp_candidates(&bin).remove(0);
        std::fs::create_dir_all(bundled.parent().unwrap()).unwrap();
        std::fs::write(&bundled, b"").unwrap();
        let tb = Toolbox { sidecar_dir: Some(bin.clone()), data_dir: Some(data.path().to_path_buf()), ..Default::default() };
        // Auto-update installed 2026.11.23
        let f = crate::updater::flavor_of(tb.runner.kind());
        let managed = crate::updater::exe_as(&crate::updater::engine_dir(data.path()).join("2026.11.23"), f);
        std::fs::create_dir_all(managed.parent().unwrap()).unwrap();
        std::fs::write(&managed, b"").unwrap();
        std::fs::write(crate::updater::engine_dir(data.path()).join("state.json"), br#"{"active":"2026.11.23"}"#).unwrap();
        // The bundled one has no version written (an old installer): use the auto-updated one as before
        assert_eq!((tb.path(Tool::YtDlp).unwrap(), tb.ytdlp_source()), (managed.clone(), "managed"));
        // The bundled one is older: still use the auto-updated one
        std::fs::write(bundled.parent().unwrap().join("version.txt"), "2026.10.26\n").unwrap();
        assert_eq!(bundled_ytdlp_version(&bundled).as_deref(), Some("2026.10.26"));
        assert_eq!(tb.ytdlp_source(), "managed");
        // The bundled one is newer: use the bundled one
        std::fs::write(bundled.parent().unwrap().join("version.txt"), "2026.12.24\n").unwrap();
        assert_eq!((tb.path(Tool::YtDlp).unwrap(), tb.ytdlp_source()), (bundled.clone(), "bundled"));
        // A garbled version number isn't accepted
        std::fs::write(bundled.parent().unwrap().join("version.txt"), "../x").unwrap();
        assert_eq!(bundled_ytdlp_version(&bundled), None);
    }

    #[test]
    fn bundled_ytdlp_layout() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let tb = Toolbox { sidecar_dir: Some(bin.clone()), ..Default::default() };
        assert!(tb.bundled_ytdlp().is_none());
        // The official directory-based version's location in each platform's installer
        let want = if cfg!(target_os = "macos") {
            dir.path().join("Resources/yt-dlp/yt-dlp_macos")
        } else if cfg!(windows) {
            bin.join("yt-dlp/yt-dlp.exe")
        } else {
            dir.path().join(if cfg!(target_arch = "aarch64") { "lib/NexusVL/yt-dlp/yt-dlp_linux_aarch64" } else { "lib/NexusVL/yt-dlp/yt-dlp_linux" })
        };
        std::fs::create_dir_all(want.parent().unwrap()).unwrap();
        std::fs::write(&want, b"").unwrap();
        let got = tb.bundled_ytdlp().unwrap();
        assert_eq!(got.canonicalize().unwrap(), want.canonicalize().unwrap());
        assert_eq!(tb.ytdlp_source(), "bundled");
    }

    #[test]
    fn ca_file_for_children() {
        let mut c = Command::new("x");
        ca_bundle(&mut c);
        let set = c.as_std().get_envs().find(|(k, _)| *k == OsStr::new("SSL_CERT_FILE")).and_then(|(_, v)| v.map(PathBuf::from));
        if std::env::var_os("SSL_CERT_FILE").is_some() || cfg!(windows) {
 assert!(set.is_none(), "Windows , ");
        } else if let Some(ca) = system_ca_file() {
            assert_eq!(set.as_deref(), Some(ca));
        }
        if cfg!(target_os = "linux") {
 assert!(system_ca_file().is_some(), "Linux ");
        }
    }

 /// Windows: "" Ctrl-C( nexusvl __ctrl-c ),. 
 /// nexusvl.exe(`cargo build -p nexusvl-cli`), 
    #[cfg(windows)]
    #[tokio::test]
    async fn interrupt_lets_tool_finish() {
        if ctrl_c_helper().is_none() {
 eprintln!(": nexusvl.exe( cargo build -p nexusvl-cli)");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let (ready, saved) = (dir.path().join("ready"), dir.path().join("saved"));
        let q = |p: &Path| p.display().to_string().replace('\'', "''");
 // Ctrl-C PowerShell , finally( yt-dlp KeyboardInterrupt )
        let ps = format!("[IO.File]::WriteAllText('{}', 'x')\ntry {{ while ($true) {{ Start-Sleep -Milliseconds 100 }} }} finally {{ [IO.File]::WriteAllText('{}', 'saved') }}", q(&ready), q(&saved));
        let fake = testkit::fake(dir.path(), "fake-live", "", &ps);
        let mut c = Command::new(&fake);
        no_window(&mut c);
        c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        let mut p = spawn(&mut c).unwrap();
        let t0 = std::time::Instant::now();
        while !ready.exists() {
 assert!(t0.elapsed() < Duration::from_secs(20), "The fake process did not start");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
 assert!(interrupt(p.id().unwrap()), "Ctrl-C should be delivered to the child process");
        let t0 = std::time::Instant::now();
        while !saved.exists() {
 assert!(t0.elapsed() < Duration::from_secs(15), "The child process did not clean up after Ctrl-C");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let _ = tokio::time::timeout(Duration::from_secs(10), p.wait()).await;
    }
}

/// : unix sh , Windows.cmd PowerShell.ps1
/// (NexusVL.cmd cmd.exe, Windows cmd → powershell → )
#[cfg(test)]
pub(crate) mod testkit {
    use std::path::{Path, PathBuf};
    use std::time::Duration;

 /// ,. `sh` sh ( #!), `ps` PowerShell ( `$args` )
    pub fn fake(dir: &Path, name: &str, sh: &str, ps: &str) -> PathBuf {
        if cfg!(windows) {
            let ps1 = dir.join(format!("{name}.ps1"));
 // BOM UTF-8: Windows PowerShell 5 
            let mut body = vec![0xEF, 0xBB, 0xBF];
            body.extend_from_slice(ps.as_bytes());
            std::fs::write(&ps1, body).unwrap();
            let cmd = dir.join(format!("{name}.cmd"));
            std::fs::write(&cmd, "@echo off\r\npowershell.exe -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"%~dpn0.ps1\" %*\r\nexit /b %ERRORLEVEL%\r\n").unwrap();
            cmd
        } else {
            let p = dir.join(name);
            write_script(&p, &format!("#!/bin/sh\n{sh}\n"));
            p
        }
    }

    /// Write a script that can run directly (permissions 755). It's written in a subprocess so this test process doesn't keep a write handle to the file:
 /// , , ( exec ), 
 /// , Linux Text file busy(ETXTBSY), (2026-11-28 Ubuntu 22.04 )
    pub fn write_script(p: &Path, body: &str) {
        use std::io::Write;
        let mut c = std::process::Command::new("sh")
            .arg("-c")
            .arg("cat > \"$1\" && chmod 755 \"$1\"")
            .arg("sh")
            .arg(p)
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        c.stdin.take().unwrap().write_all(body.as_bytes()).unwrap();
 assert!(c.wait().unwrap().success(), " {}", p.display());
    }

    fn ps_quote(p: &Path) -> String {
        p.display().to_string().replace('\'', "''")
    }

 /// sh: , " " `pidf`, 
    pub fn sh_wait_child(pidf: &Path) -> String {
        format!("sleep 300 &\necho \"$$ $!\" > '{}'\nwait", pidf.display())
    }

 /// PowerShell: (ping 300 ), "PowerShell " `pidf`, 
    pub fn ps_wait_child(pidf: &Path) -> String {
        format!(
            "$si = New-Object Diagnostics.ProcessStartInfo 'ping.exe', '-n 300 127.0.0.1'\n$si.UseShellExecute = $false\n$si.RedirectStandardOutput = $true\n$si.CreateNoWindow = $true\n$c = [Diagnostics.Process]::Start($si)\n[IO.File]::WriteAllText('{}', \"$PID $($c.Id)\")\n$c.WaitForExit()",
            ps_quote(pidf)
        )
    }

 /// `sh_wait_child` / `ps_wait_child` ( 10 )
    pub async fn read_pids(f: &Path) -> Vec<u32> {
        for _ in 0..500 {
            if let Some(v) = std::fs::read_to_string(f).ok().map(|s| s.split_whitespace().filter_map(|x| x.parse().ok()).collect::<Vec<u32>>()).filter(|v| v.len() == 2) {
                return v;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("Child process did not start");
    }

 /// ( 3 ). unix launchd / init 
    pub async fn gone(pid: u32) -> bool {
        for _ in 0..60 {
            if !super::test_alive(pid) {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        false
    }
}
