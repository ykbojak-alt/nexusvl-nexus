//! (yt-dlp)( 2.2). 
//!
//! Flow:
//! 1. GitHub release( NexusVL )
//! 2. `SHA2-256SUMS`, `SHA2-256SUMS.sig`, yt-dlp 
//! 3. (macOS `yt-dlp_macos.zip`, Windows `yt-dlp_win.zip`, Linux `yt-dlp_linux.zip`), SHA256 
//! 4. `<>/engines/yt-dlp/<>/`(macOS ditto, Windows, Linux zip ), 
//! macOS , 
//! 5. : `--version` , ; 
//! 6. Keep the previous version. When the new version in use repeatedly gives “component / unknown” errors, run a health check, and roll back once it's confirmed to be the new version's problem
//!
//! (`engines/yt-dlp/state.json`),. 
//! yt-dlp (). 
//!
//! Android (`Flavor::ANDROID`), : release `yt-dlp`(zipapp, Python), 
//! , , `engines/yt-dlp/<>/yt-dlp`; (`tools::Runner::ytdlp_command`). 

use crate::errors::ErrorCode;
use crate::tools::{run_full, Toolbox};
use crate::tr;
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

pub const LATEST_API: &str = "https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest";
pub const LATEST_PAGE: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest";
pub const DOWNLOAD_BASE: &str = "https://github.com/yt-dlp/yt-dlp/releases/download";
/// ( Python, , scripts/fetch-sidecars.sh ). 
/// 2026.10.26 SHA2-256SUMS(testdata ): Windows zip yt-dlp.exe `_internal\`, 
/// Linux yt-dlp_linux(ARM yt-dlp_linux_aarch64) `_internal/`
#[cfg(target_os = "macos")]
pub const ASSET: &str = "yt-dlp_macos.zip";
#[cfg(target_os = "macos")]
pub const EXE: &str = "yt-dlp_macos";
#[cfg(all(windows, target_arch = "aarch64"))]
pub const ASSET: &str = "yt-dlp_win_arm64.zip";
#[cfg(all(windows, not(target_arch = "aarch64")))]
pub const ASSET: &str = "yt-dlp_win.zip";
#[cfg(windows)]
pub const EXE: &str = "yt-dlp.exe";
#[cfg(all(not(target_os = "macos"), not(windows), target_arch = "aarch64"))]
pub const ASSET: &str = "yt-dlp_linux_aarch64.zip";
#[cfg(all(not(target_os = "macos"), not(windows), target_arch = "aarch64"))]
pub const EXE: &str = "yt-dlp_linux_aarch64";
#[cfg(all(not(target_os = "macos"), not(windows), not(target_arch = "aarch64")))]
pub const ASSET: &str = "yt-dlp_linux.zip";
#[cfg(all(not(target_os = "macos"), not(windows), not(target_arch = "aarch64")))]
pub const EXE: &str = "yt-dlp_linux";
/// yt-dlp , https://github.com/yt-dlp/yt-dlp/blob/master/public.key
const PUBLIC_KEY: &str = include_str!("../assets/yt-dlp-public.key");
/// (Simon Sawicki (yt-dlp signing key)), , 
pub const KEY_FINGERPRINT: &str = "ac0cbbe6848d6a873464af4e57cf65933b5a7581";
/// : YouTube (19 ), , 
pub const SELFTEST_URL: &str = "https://www.youtube.com/watch?v=jNQXAC9IVRw";
const DAY_MS: i64 = 24 * 3600 * 1000;
/// After the new version in use gives this many “unknown” errors in a row, run a health check (a single “component” error triggers one)
const UNKNOWN_FAULTS_BEFORE_CHECK: u32 = 3;

// ------------------------------------------------------------------ State

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct State {
 /// (`engines/yt-dlp/<active>/<EXE>`); None 
    pub active: Option<String>,
 /// , ; None 
    pub previous: Option<String>,
    /// The time of the last check (milliseconds)
    pub last_check: Option<i64>,
    /// The latest version found last time
    pub latest: Option<String>,
    /// The last check's result (one sentence for people, written in the interface language at check time)
    pub last_result: Option<String>,
    /// Why the last check failed
    pub last_error: Option<String>,
    /// How many errors in a row the new version in use has given (reset on one success)
    pub faults: u32,
    /// Versions that failed the self-check or were rolled back aren't auto-installed again (a manual “Check for updates” still retries)
    pub bad: Vec<String>,
    /// The time of the last “unknown”-error health check (milliseconds): this kind of check happens at most once an hour, so batch downloads don't trigger it repeatedly
    pub last_health: Option<i64>,
    /// The recent update records (time, what happened), at most 30
    pub log: Vec<(i64, String)>,
}

impl State {
    fn note(&mut self, text: impl Into<String>) {
        let t = text.into();
 tracing::info!(": {t}");
        self.log.push((crate::util::now_ms(), t));
        let n = self.log.len();
        if n > 30 {
            self.log.drain(..n - 30);
        }
    }
}

pub fn engine_dir(data: &Path) -> PathBuf {
    data.join("engines").join("yt-dlp")
}

fn state_file(data: &Path) -> PathBuf {
    engine_dir(data).join("state.json")
}

pub fn load(data: &Path) -> State {
    std::fs::read(state_file(data)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save(data: &Path, s: &State) -> Result<()> {
    let f = state_file(data);
    std::fs::create_dir_all(f.parent().unwrap())?;
    let tmp = f.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(s)?)?;
    std::fs::rename(tmp, f)?;
    Ok(())
}

/// : , ,. (, , MCP),. 
fn update_state<R>(data: &Path, f: impl FnOnce(&mut State) -> R) -> R {
    let mut s = load(data);
    let before = s.clone();
    let r = f(&mut s);
    if s != before {
        if let Err(e) = save(data, &s) {
 tracing::warn!(": {e}");
        }
    }
    r
}

/// Which file for this platform, and what it's called once installed
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Flavor {
 /// release (SHA2-256SUMS )
    pub asset: &'static str,
 /// `<>/` ( zipapp)
    pub exe: &'static str,
    /// What's downloaded is an archive (must be extracted and code-signature checked)
    pub zipped: bool,
}

impl Flavor {
 /// (macOS, Windows, Linux): (ASSET / EXE ; MACOS)
    pub const MACOS: Flavor = Flavor { asset: ASSET, exe: EXE, zipped: true };
 /// Android : zipapp
    pub const ANDROID: Flavor = Flavor { asset: "yt-dlp", exe: "yt-dlp", zipped: false };
}

/// Runner (`tools::Runner::kind`): android → Android zipapp, → 
pub fn flavor_of(runner_kind: &str) -> Flavor {
    if runner_kind == "android" {
        Flavor::ANDROID
    } else {
        Flavor::MACOS
    }
}

/// : (, `platform_ok`), Android. (iOS) None
fn flavor(tools: &Toolbox) -> Option<Flavor> {
    match tools.runner.kind() {
        "android" => Some(Flavor::ANDROID),
        "desktop" if platform_ok() => Some(Flavor::MACOS),
        _ => None,
    }
}

///. ( Linux yt-dlp), 
fn exe_in(dir: &Path) -> PathBuf {
    let alt: &[&str] = if cfg!(windows) { &["yt-dlp.exe"] } else { &["yt-dlp"] };
    std::iter::once(EXE).chain(alt.iter().copied()).map(|n| dir.join(n)).find(|p| p.is_file()).unwrap_or_else(|| dir.join(EXE))
}

pub(crate) fn exe_as(dir: &Path, f: Flavor) -> PathBuf {
    dir.join(f.exe)
}

/// , yt-dlp: (, ). None. 
pub fn active_engine(data: &Path) -> Option<(String, PathBuf)> {
    active_engine_as(data, Flavor::MACOS)
}

/// , (Android `<>/yt-dlp`)
pub fn active_engine_as(data: &Path, f: Flavor) -> Option<(String, PathBuf)> {
    let v = load(data).active?;
    let p = exe_as(&engine_dir(data).join(&v), f);
    p.is_file().then_some((v, p))
}

// ------------------------------------------------------------------ Version, manifest, signature

/// "2026.10.26" / "2026.10.26.1" → [2026, 10, 26, 1]; unrecognized parts count as 0.
pub fn parse_version(s: &str) -> Vec<u64> {
    s.trim().trim_start_matches('v').split('.').map(|p| p.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0)).collect()
}

/// a b 
pub fn newer(a: &str, b: &str) -> bool {
    let (mut x, mut y) = (parse_version(a), parse_version(b));
    let n = x.len().max(y.len());
    x.resize(n, 0);
    y.resize(n, 0);
    x > y
}

/// A version number may only contain digits and dots (it's used to build directory names and download addresses)
pub fn valid_version(v: &str) -> bool {
    !v.is_empty() && v.len() <= 32 && v.chars().all(|c| c.is_ascii_digit() || c == '.') && v.chars().next().is_some_and(|c| c.is_ascii_digit())
}

/// `SHA2-256SUMS` sha256. 
pub fn sum_of(sums: &str, name: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let mut it = l.split_whitespace();
        let (h, n) = (it.next()?, it.next()?);
        (n.trim_start_matches('*') == name && h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit())).then(|| h.to_ascii_lowercase())
    })
}

/// yt-dlp `SHA2-256SUMS.sig`( ASCII armor ). 
pub fn verify_sums(sums: &[u8], sig: &[u8]) -> Result<()> {
    use pgp::composed::{Deserializable, DetachedSignature, SignedPublicKey};
    use pgp::types::KeyDetails;
    let (key, _) = SignedPublicKey::from_string(PUBLIC_KEY).map_err(|e| anyhow!(tr!("Couldn't read the bundled yt-dlp public key: {error}", error = e)))?;
    let fp = format!("{:x}", key.fingerprint());
    if fp != KEY_FINGERPRINT {
        bail!(tr!("The bundled yt-dlp public key has the wrong fingerprint ({fingerprint})", fingerprint = fp));
    }
    let sig = match DetachedSignature::from_bytes(sig) {
        Ok(s) => s,
        Err(_) => {
            let text = std::str::from_utf8(sig).map_err(|_| anyhow!(tr!("The signature file is in the wrong format")))?;
            DetachedSignature::from_string(text).map_err(|e| anyhow!(tr!("The signature file is in the wrong format: {error}", error = e)))?.0
        }
    };
    if sig.verify(&key, sums).is_ok() {
        return Ok(());
    }
    for sub in &key.public_subkeys {
        if sig.verify(sub, sums).is_ok() {
            return Ok(());
        }
    }
    bail!(tr!("The SHA2-256SUMS signature didn't verify (it wasn't signed by yt-dlp, or the file was changed)"))
}

// ------------------------------------------------------------------ Network

/// GitHub. API "". 
pub async fn latest_tag(http: &reqwest::Client) -> Result<String> {
    let api = async {
        let r = http.get(LATEST_API).header("Accept", "application/vnd.github+json").timeout(Duration::from_secs(20)).send().await?;
        if !r.status().is_success() {
            bail!(tr!("GitHub API returned {status}", status = r.status().as_u16()));
        }
        let v: Value = r.json().await?;
        v["tag_name"].as_str().map(str::to_string).ok_or_else(|| anyhow!(tr!("The GitHub API response has no version number")))
    };
    let tag = match api.await {
        Ok(t) => t,
        Err(e) => {
 tracing::debug!("GitHub API , : {e}");
 // "" https://github.com/yt-dlp/yt-dlp/releases/tag/2026.10.26, 
            let r = http.get(LATEST_PAGE).timeout(Duration::from_secs(20)).send().await.map_err(|e2| anyhow!(tr!("{error}; reading the release page also failed: {error2}", error = e, error2 = e2)))?;
            let u = r.url().to_string();
            u.rsplit('/').next().map(str::to_string).filter(|t| valid_version(t)).ok_or_else(|| anyhow!(tr!("{error}; the release page address has no version number: {url}", error = e, url = u)))?
        }
    };
    if !valid_version(&tag) {
        bail!(tr!("Invalid version number: {tag}", tag = tag));
    }
    Ok(tag)
}

async fn fetch_bytes(http: &reqwest::Client, url: &str) -> Result<Vec<u8>> {
    let r = http.get(url).timeout(Duration::from_secs(60)).send().await.map_err(|e| anyhow::Error::new(crate::errors::from_reqwest(&e, url)))?;
    if !r.status().is_success() {
        return Err(crate::errors::http_status(r.status().as_u16(), url).into());
    }
    Ok(r.bytes().await?.to_vec())
}

/// sha256,. 60. 
async fn download_to(http: &reqwest::Client, url: &str, dst: &Path) -> Result<String> {
    use futures_util::StreamExt;
    use tokio::io::AsyncWriteExt;
    let r = http.get(url).send().await.map_err(|e| anyhow::Error::new(crate::errors::from_reqwest(&e, url)))?;
    if !r.status().is_success() {
        return Err(crate::errors::http_status(r.status().as_u16(), url).into());
    }
    let mut f = tokio::fs::File::create(dst).await?;
    let mut h = Sha256::new();
    let mut s = r.bytes_stream();
    while let Some(c) = tokio::time::timeout(Duration::from_secs(60), s.next()).await.map_err(|_| anyhow!(tr!("No data received for 60 seconds while downloading the new engine")))? {
        let c = c?;
        h.update(&c);
        f.write_all(&c).await?;
    }
    f.flush().await?;
    Ok(hex::encode(h.finalize()))
}

// ------------------------------------------------------------------ Extraction, signature, self-check

async fn sh(prog: &str, args: &[&str], timeout: u64) -> Result<String> {
    let mut c = tokio::process::Command::new(prog);
    c.args(args).kill_on_drop(true).stdin(std::process::Stdio::null());
    crate::tools::no_window(&mut c);
    let r = run_full(c, Duration::from_secs(timeout)).await.map_err(anyhow::Error::new)?;
    if !r.ok {
        bail!(tr!("{command} failed: {error}", command = format!("{prog} {}", args.join(" ")), error = r.stderr.lines().last().unwrap_or("").trim()));
    }
    Ok(String::from_utf8_lossy(&r.stdout).to_string())
}

/// zip. macOS ditto(, , Python.framework , 
/// ), Windows, Linux zip (`extract_zip`), unzip. 
async fn unzip(zip: &Path, dst: &Path) -> Result<PathBuf> {
    tokio::fs::create_dir_all(dst).await?;
    if cfg!(target_os = "macos") {
        let (z, d) = (zip.display().to_string(), dst.display().to_string());
        sh("/usr/bin/ditto", &["-x", "-k", &z, &d], 300).await?;
    } else {
        let (z, d) = (zip.to_path_buf(), dst.to_path_buf());
        tokio::task::spawn_blocking(move || extract_zip(&z, &d)).await.map_err(|e| anyhow!("{e}"))??;
    }
    // In the official archive the program is at the top level; if an extra directory is nested around it, that's recognized too
    if exe_in(dst).is_file() {
        return Ok(dst.to_path_buf());
    }
    let mut rd = tokio::fs::read_dir(dst).await?;
    while let Some(e) = rd.next_entry().await? {
        if exe_in(&e.path()).is_file() {
            return Ok(e.path());
        }
    }
    bail!(tr!("{name} wasn't found in the archive", name = EXE))
}

/// zip : `dst` (`enclosed_name` `../` ); unix , 
/// Symlinks are created as is (only ones pointing inside the archive are allowed); add execute permission to the main program if it lacks it
pub fn extract_zip(zip: &Path, dst: &Path) -> Result<()> {
    let f = std::fs::File::open(zip)?;
    let mut a = ::zip::ZipArchive::new(std::io::BufReader::new(f)).map_err(|e| anyhow!(tr!("Couldn't open the archive: {error}", error = e)))?;
    for i in 0..a.len() {
        let mut e = a.by_index(i).map_err(|e| anyhow!(tr!("Couldn't open the archive: {error}", error = e)))?;
        let Some(rel) = e.enclosed_name() else { bail!(tr!("The archive has an unsafe path: {path}", path = e.name())) };
        let out = dst.join(rel);
        if e.is_dir() {
            std::fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        #[cfg(unix)]
        if e.is_symlink() {
            use std::io::Read;
            let mut target = String::new();
            e.read_to_string(&mut target)?;
            if !inside(dst, &out.parent().unwrap_or(dst).join(&target)) {
                bail!(tr!("The archive has an unsafe path: {path}", path = format!("{} -> {target}", e.name())));
            }
            let _ = std::fs::remove_file(&out);
            std::os::unix::fs::symlink(&target, &out)?;
            continue;
        }
        let mut w = std::fs::File::create(&out)?;
        std::io::copy(&mut e, &mut w)?;
        #[cfg(unix)]
        if let Some(mode) = e.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&out, std::fs::Permissions::from_mode(mode & 0o777))?;
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for exe in [dst.join(EXE)].into_iter().chain(std::fs::read_dir(dst).into_iter().flatten().flatten().map(|e| e.path().join(EXE))) {
            if let Ok(m) = std::fs::metadata(&exe) {
                if m.is_file() && m.permissions().mode() & 0o111 == 0 {
                    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(m.permissions().mode() | 0o755))?;
                }
            }
        }
    }
    Ok(())
}

/// `p`( `..`) `root` 
#[cfg(unix)]
fn inside(root: &Path, p: &Path) -> bool {
    use std::path::Component;
    let mut out: Vec<Component> = vec![];
    for c in p.components() {
        match c {
            Component::ParentDir => {
                if out.pop().is_none() {
                    return false;
                }
            }
            Component::CurDir => {}
            c => out.push(c),
        }
    }
    out.iter().collect::<PathBuf>().starts_with(root)
}

fn is_macho(p: &Path) -> bool {
    use std::io::Read;
    let mut b = [0u8; 4];
    std::fs::File::open(p).and_then(|mut f| f.read_exact(&mut b)).is_ok()
        && matches!(u32::from_be_bytes(b), 0xfeedface | 0xfeedfacf | 0xcefaedfe | 0xcffaedfe | 0xcafebabe | 0xbebafeca)
}

fn macho_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let Ok(ft) = e.file_type() else { continue };
        if ft.is_dir() {
            macho_files(&p, out);
        } else if ft.is_file() && is_macho(&p) {
            out.push(p);
        }
    }
}

/// ; () Mach-O. 
/// Apple Silicon. (). 
async fn ensure_signed(dir: &Path) -> Result<String> {
    if !cfg!(target_os = "macos") {
        return Ok(tr!("Not macOS, so there's no code signature to check"));
    }
    let d = dir.display().to_string();
    let _ = sh("/usr/bin/xattr", &["-dr", "com.apple.quarantine", &d], 60).await;
    let exe = exe_in(dir).display().to_string();
    if sh("/usr/bin/codesign", &["-v", &exe], 60).await.is_ok() {
        return Ok(tr!("Code signature is valid"));
    }
    let mut files = vec![];
    macho_files(dir, &mut files);
    // Sign the libraries first, the main program last
    files.sort_by_key(|p| p.file_name().map(|n| n == EXE).unwrap_or(false));
    for f in &files {
        let f = f.display().to_string();
        sh("/usr/bin/codesign", &["--force", "-s", "-", &f], 60).await.with_context(|| tr!("Couldn't add a local signature: {path}", path = f))?;
    }
    sh("/usr/bin/codesign", &["-v", &exe], 60).await.context(tr!("Still doesn't verify after adding a local signature"))?;
    Ok(tr!("No valid code signature, so a local signature was added to {n} program files", n = files.len()))
}

/// 0.2 WAV: YouTube (`--enable-file-urls` )
fn tiny_wav() -> Vec<u8> {
    let n: u32 = 1600;
    let len = n * 2;
    let mut b = Vec::with_capacity(44 + len as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    for x in [16u32.to_le_bytes(), [1, 0, 1, 0], 8000u32.to_le_bytes(), 16000u32.to_le_bytes(), [2, 0, 16, 0]] {
        b.extend_from_slice(&x);
    }
    b.extend_from_slice(b"data");
    b.extend_from_slice(&len.to_le_bytes());
    b.resize(44 + len as usize, 0);
    b
}

/// `<exe> --version`,. macOS ,. 
pub async fn exe_version(tools: &Toolbox, exe: &Path) -> Result<String> {
    let mut c = tools.ytdlp_at(exe);
    c.arg("--version");
    let r = run_full(c, Duration::from_secs(120)).await.map_err(anyhow::Error::new)?;
    let v = String::from_utf8_lossy(&r.stdout).lines().next().unwrap_or("").trim().to_string();
    if !r.ok || v.is_empty() {
        bail!(tr!("{path} --version failed: {error}", path = exe.display(), error = r.stderr.lines().last().unwrap_or("").trim()));
    }
    Ok(v)
}

/// Read the self-check video's info. Returns the number of formats on success, the classified reason on failure.
/// YouTube , : , ,. 
pub async fn probe_selftest(tools: &Toolbox, exe: &Path) -> std::result::Result<usize, crate::errors::Failure> {
    let alt = vec!["--extractor-args".to_string(), format!("youtube:player_client={}", crate::engine::ytdlp::YT_ALT_CLIENTS)];
    let mut last = None;
    for extra in [vec![], alt] {
        let mut c = tools.ytdlp_at(exe);
        c.args(["-J", "--no-playlist"]).args(&extra).arg(SELFTEST_URL);
        let r = run_full(c, Duration::from_secs(120)).await?;
        if !r.ok {
            let f = crate::errors::classify(&r.stderr, SELFTEST_URL);
            let again = crate::engine::ytdlp::youtube_flaky(&f);
            last = Some(f);
            if again {
                continue;
            }
            break;
        }
        let v: Value = serde_json::from_slice(&r.stdout).map_err(|e| crate::errors::Failure::new(ErrorCode::Tool, tr!("Couldn't read the information returned by the download component"), e.to_string()))?;
        let n = v["formats"].as_array().map(|a| a.len()).unwrap_or(0);
        if n == 0 {
            return Err(crate::errors::Failure::new(ErrorCode::NoMedia, tr!("No formats were found for the self-test video"), "formats is empty"));
        }
        return Ok(n);
    }
    Err(last.unwrap_or_else(|| crate::errors::Failure::new(ErrorCode::Unknown, tr!("The self-test returned no result"), "")))
}

/// Offline self-check: read a small local audio file to confirm the program itself parses fine.
async fn offline_selftest(tools: &Toolbox, exe: &Path, work: &Path) -> Result<()> {
    let wav = work.join("selftest.wav");
    tokio::fs::write(&wav, tiny_wav()).await?;
    let mut c = tools.ytdlp_at(exe);
 // Windows file:///C:/...(, yt-dlp ); macOS, Linux 
    let url = if cfg!(windows) { url::Url::from_file_path(&wav).map(String::from).unwrap_or_else(|_| format!("file:///{}", wav.display())) } else { format!("file://{}", wav.display()) };
    c.args(["--enable-file-urls", "-J"]).arg(url);
    let r = run_full(c, Duration::from_secs(60)).await.map_err(anyhow::Error::new)?;
    let _ = tokio::fs::remove_file(&wav).await;
    let v: Value = serde_json::from_slice(&r.stdout).unwrap_or(Value::Null);
    if !r.ok || !(v["url"].is_string() || v["formats"].is_array()) {
        bail!(tr!("The offline self-test failed: {error}", error = r.stderr.lines().last().unwrap_or("").trim()));
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The new version works
    Pass(String),
    /// The new version has a problem (the reason)
    Fail(String),
}

/// : `--version` →. : 
/// , → ; ( YouTube)→. 
pub async fn selftest(tools: &Toolbox, new_exe: &Path, expect: &str, current_exe: Option<&Path>, work: &Path) -> Verdict {
    match exe_version(tools, new_exe).await {
        Ok(v) if v == expect || v.starts_with(&format!("{expect} ")) => {}
        Ok(v) => return Verdict::Fail(tr!("Version mismatch: expected {expect}, got {actual}", expect = expect, actual = v)),
        Err(e) => return Verdict::Fail(format!("{e:#}")),
    }
    let new_err = match probe_selftest(tools, new_exe).await {
        Ok(n) => return Verdict::Pass(tr!("Read the self-test video ({n} formats)", n = n)),
        Err(f) => f,
    };
    if let Some(cur) = current_exe {
        if probe_selftest(tools, cur).await.is_ok() {
            return Verdict::Fail(tr!("The new version can't read the self-test video ({reason}), but the current version can", reason = new_err.message));
        }
    }
    match offline_selftest(tools, new_exe, work).await {
        Ok(()) => Verdict::Pass(tr!("Couldn't reach the self-test video ({reason}), but the offline self-test passed", reason = new_err.message)),
        Err(e) => Verdict::Fail(tr!("Couldn't read the self-test video ({reason}), and the offline self-test also failed: {error}", reason = new_err.message, error = format!("{e:#}"))),
    }
}

// ------------------------------------------------------------------ Checking for updates

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
 /// updated / latest / skipped (, , )/
 /// rejected / failed 
    pub result: &'static str,
    /// One sentence for people
    pub message: String,
    /// The version in use before the check
    pub current: Option<String>,
    pub latest: Option<String>,
 /// (None = )
    pub active: Option<String>,
    /// What each step did
    pub steps: Vec<String>,
}

static CHECKING: AtomicBool = AtomicBool::new(false);
static HEALTH: AtomicBool = AtomicBool::new(false);

pub fn checking() -> bool {
    CHECKING.load(Ordering::SeqCst)
}

/// : macOS, Windows(x64, ARM), Linux(x64, ARM64, glibc)
fn platform_ok() -> bool {
    cfg!(target_os = "macos") || cfg!(windows) || (cfg!(target_os = "linux") && cfg!(any(target_arch = "x86_64", target_arch = "aarch64")))
}

/// Who is checking for updates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// Check automatically once a day: skip versions that failed the self-check before
    Daily,
 /// "" `nexusvl update`: 
    Manual,
    /// Reinstall even the same version (“Repair” and tests)
    Reinstall,
}

/// Check for and install a new version.
pub async fn check(tools: &Toolbox, http: &reqwest::Client, data: &Path, how: How) -> Report {
    if CHECKING.swap(true, Ordering::SeqCst) {
        return Report { result: "skipped", message: tr!("Already checking for updates, one moment"), current: None, latest: None, active: load(data).active, steps: vec![] };
    }
    let r = check_inner(tools, http, data, how).await;
    CHECKING.store(false, Ordering::SeqCst);
    update_state(data, |s| {
        s.last_check = Some(crate::util::now_ms());
        s.last_result = Some(r.message.clone());
        if r.latest.is_some() {
            s.latest = r.latest.clone();
        }
        s.last_error = (r.result == "failed").then(|| r.message.clone());
        if r.result != "latest" && r.result != "skipped" {
            s.note(r.message.clone());
        }
    });
    r
}

async fn check_inner(tools: &Toolbox, http: &reqwest::Client, data: &Path, how: How) -> Report {
    let force = how == How::Reinstall;
    let mut steps = vec![];
    let state = load(data);
    let rep = |result: &'static str, message: String, current: Option<String>, latest: Option<String>, steps: Vec<String>| Report { result, message, current, latest, active: load(data).active, steps };
    if tools.ytdlp_source() == "custom" {
        return rep("skipped", tr!("A yt-dlp path is set in Settings, so it isn't updated automatically"), None, None, steps);
    }
    let Some(fl) = flavor(tools) else {
        return rep("skipped", tr!("Automatic download engine updates aren't supported on this system yet"), None, None, steps);
    };
    // The version in use now: the auto-updated one, or the installer-bundled / system one
    let current_exe = tools.path(crate::tools::Tool::YtDlp).ok();
    let current = match (&state.active, active_engine_as(data, fl)) {
        (Some(v), Some(_)) => Some(v.clone()),
        _ => match &current_exe {
            Some(p) => exe_version(tools, p).await.ok(),
            None => None,
        },
    };
    steps.push(tr!("Current version: {version}", version = current.clone().unwrap_or_else(|| tr!("not found§update check when the current download engine cannot be found"))));
    let latest = match latest_tag(http).await {
        Ok(t) => t,
        Err(e) => return rep("failed", tr!("Couldn't check for updates: {error}", error = format!("{e:#}")), current, None, steps),
    };
    steps.push(tr!("Latest version on GitHub: {latest}", latest = latest));
    let is_newer = current.as_deref().map(|c| newer(&latest, c)).unwrap_or(true);
    if !force && !is_newer {
        return rep("latest", tr!("Already up to date ({version})", version = current.as_deref().unwrap_or(&latest)), current, Some(latest), steps);
    }
    if how == How::Daily && state.bad.iter().any(|b| b == &latest) {
        return rep("skipped", tr!("{latest} failed the self-test before, so it won't be installed automatically", latest = latest), current, Some(latest), steps);
    }
    match install(tools, http, data, fl, &latest, current_exe.as_deref(), &mut steps).await {
        Ok(Verdict::Pass(why)) => {
            steps.push(tr!("Self-test passed: {why}", why = why));
            update_state(data, |s| {
                if s.active.as_deref() != Some(latest.as_str()) {
                    s.previous = s.active.take();
                }
                s.active = Some(latest.clone());
                s.faults = 0;
                s.bad.retain(|b| b != &latest);
            });
            prune(data);
            let msg = match &current {
                Some(c) if c != &latest => tr!("Download engine updated from {from} to {to}", from = c, to = latest),
                _ => tr!("Download engine {version} reinstalled", version = latest),
            };
            rep("updated", msg, current, Some(latest), steps)
        }
        Ok(Verdict::Fail(why)) => {
            steps.push(tr!("Self-test failed: {why}", why = why));
            update_state(data, |s| {
                if !s.bad.contains(&latest) {
                    s.bad.push(latest.clone());
                }
            });
            rep("rejected", tr!("The new version {latest} failed the self-test, so NexusVL keeps using {current}: {why}", latest = latest, current = current.clone().unwrap_or_else(|| tr!("the previous version")), why = why), current, Some(latest), steps)
        }
        Err(e) => rep("failed", tr!("Couldn't update to {latest}, so NexusVL keeps using the previous version: {error}", latest = latest, error = format!("{e:#}")), current, Some(latest), steps),
    }
}

/// , , , , ,. `engines/yt-dlp/<>/`. 
/// Android zipapp , , `<>/`. 
async fn install(tools: &Toolbox, http: &reqwest::Client, data: &Path, fl: Flavor, ver: &str, current_exe: Option<&Path>, steps: &mut Vec<String>) -> Result<Verdict> {
    let root = engine_dir(data);
    let dl = root.join(".download");
    tokio::fs::create_dir_all(&dl).await?;
    let base = format!("{DOWNLOAD_BASE}/{ver}");
    let sums = fetch_bytes(http, &format!("{base}/SHA2-256SUMS")).await.context(tr!("Couldn't download {file}", file = "SHA2-256SUMS"))?;
    let sig = fetch_bytes(http, &format!("{base}/SHA2-256SUMS.sig")).await.context(tr!("Couldn't download {file}", file = "SHA2-256SUMS.sig"))?;
    verify_sums(&sums, &sig)?;
    steps.push(tr!("SHA2-256SUMS signature verified (official yt-dlp public key)"));
    let asset = fl.asset;
    let want = sum_of(&String::from_utf8_lossy(&sums), asset).ok_or_else(|| anyhow!(tr!("{name} isn't listed in SHA2-256SUMS", name = asset)))?;
    let zip = dl.join(format!("{ver}-{asset}"));
    let got = download_to(http, &format!("{base}/{asset}"), &zip).await.context(tr!("Couldn't download the new engine"))?;
    if got != want {
        let _ = tokio::fs::remove_file(&zip).await;
        bail!(tr!("The SHA256 of {name} doesn't match (list {expected}, actual {actual})", name = asset, expected = want, actual = got));
    }
    steps.push(tr!("The SHA256 of {name} matches the signed list ({hash}…)", name = asset, hash = &want[..12]));
    let partial = root.join(format!(".{ver}.partial"));
    let _ = tokio::fs::remove_dir_all(&partial).await;
    let dir = if fl.zipped {
        let dir = unzip(&zip, &partial).await?;
        let _ = tokio::fs::remove_file(&zip).await;
        steps.push(tr!("Unzipped"));
        steps.push(ensure_signed(&dir).await?);
        dir
    } else {
 // zipapp: ( Python , , )
        tokio::fs::create_dir_all(&partial).await?;
        tokio::fs::rename(&zip, exe_as(&partial, fl)).await?;
        partial.clone()
    };
    let verdict = selftest(tools, &exe_as(&dir, fl), ver, current_exe, &dl).await;
    if let Verdict::Pass(_) = verdict {
        let target = root.join(ver);
        // When “reinstalling” the same version, move the one in use aside first
        if target.exists() {
            let old = root.join(format!(".{ver}.old"));
            let _ = tokio::fs::remove_dir_all(&old).await;
            tokio::fs::rename(&target, &old).await?;
            let _ = tokio::fs::remove_dir_all(&old).await;
        }
        tokio::fs::rename(&dir, &target).await?;
    }
    let _ = tokio::fs::remove_dir_all(&partial).await;
    Ok(verdict)
}

/// , ( 100 MB). 
fn prune(data: &Path) {
    let s = load(data);
    let keep: Vec<&str> = [s.active.as_deref(), s.previous.as_deref()].into_iter().flatten().collect();
    let Ok(rd) = std::fs::read_dir(engine_dir(data)) else { return };
    for e in rd.flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        if e.path().is_dir() && (valid_version(&n) && !keep.contains(&n.as_str()) || n.ends_with(".partial") || n.ends_with(".old")) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

// ------------------------------------------------------------------ Error in use → health check → rollback

/// The result of reading the info (recorded only while using an auto-updated version). A “component” error once, or an “unknown” error 3 times in a row (at most once an hour)
/// ; , true,. 
/// Not done in the background: the command-line process exits after reading, and background tasks would be dropped.
pub async fn note_result(tools: &Toolbox, outcome: std::result::Result<(), ErrorCode>) -> bool {
    let Some(data) = tools.data_dir.clone() else { return false };
    if tools.ytdlp_source() != "managed" {
        return false;
    }
    let now = crate::util::now_ms();
    let check_now = update_state(&data, |s| match outcome {
        Ok(()) => {
            s.faults = 0;
            false
        }
        Err(ErrorCode::Tool) => {
            s.faults += 1;
            true
        }
        Err(code) if code.engine_fault() => {
            s.faults += 1;
            let quiet = s.last_health.is_some_and(|t| now - t < 3600 * 1000);
            if s.faults >= UNKNOWN_FAULTS_BEFORE_CHECK && !quiet {
                s.last_health = Some(now);
                true
            } else {
                false
            }
        }
        Err(_) => false,
    });
    check_now && health_check(tools, &data).await
}

/// Health-check the auto-updated version in use: it can't read the self-check video while the version to use after a rollback can → roll back.
/// `--version`.. 
pub async fn health_check(tools: &Toolbox, data: &Path) -> bool {
    if HEALTH.swap(true, Ordering::SeqCst) {
        return false;
    }
    let r = health_inner(tools, data).await;
    HEALTH.store(false, Ordering::SeqCst);
    r
}

async fn health_inner(tools: &Toolbox, data: &Path) -> bool {
    let fl = flavor_of(tools.runner.kind());
    let Some((ver, exe)) = active_engine_as(data, fl) else { return false };
    let managed_ok = match exe_version(tools, &exe).await {
        Ok(_) => probe_selftest(tools, &exe).await.map_err(|f| f.message),
        Err(e) => Err(format!("{e:#}")),
    };
    if managed_ok.is_ok() {
        update_state(data, |s| s.faults = 0);
        return false;
    }
    let why = managed_ok.err().unwrap_or_default();
    // Compare against the version to use after a rollback
    let s = load(data);
    let fallback = s.previous.as_ref().map(|p| exe_as(&engine_dir(data).join(p), fl)).filter(|p| p.is_file()).or_else(|| tools.base_ytdlp());
    let fallback_ok = match &fallback {
        Some(p) => probe_selftest(tools, p).await.is_ok(),
        None => false,
    };
 // --version , ; , 
    let broken = exe_version(tools, &exe).await.is_err();
    if !(broken || fallback_ok) {
        update_state(data, |s| {
            s.faults = 0;
            s.note(tr!("Health check: {version} can't read the self-test video ({why}), and neither can the version used for comparison. It's probably a network problem, so there's no rollback for now.", version = ver, why = why));
        });
        return false;
    }
    rollback(data, &tr!("{version} kept failing and didn't pass the health check ({why})", version = ver, why = why));
    true
}

/// (), bad. 
pub fn rollback(data: &Path, why: &str) {
    let root = engine_dir(data);
    update_state(data, |s| {
        let Some(bad) = s.active.take() else { return };
        if !s.bad.contains(&bad) {
            s.bad.push(bad.clone());
        }
 // (macOS yt-dlp_macos, Android zipapp)
        s.active = s.previous.take().filter(|p| [Flavor::MACOS, Flavor::ANDROID].iter().any(|f| exe_as(&root.join(p), *f).is_file()));
        s.faults = 0;
 // " 2026.08.19": tr! (docs/I18N.md 2.2)
        let to = s.active.clone().unwrap_or_else(|| tr!("the version bundled with NexusVL"));
        let why: String = why.chars().take(300).collect();
        s.note(tr!("Rolled back to {to}: {why}", to = to, why = why));
        let _ = std::fs::remove_dir_all(root.join(&bad));
    });
}

// ------------------------------------------------------------------ Check once a day

/// Called while the desktop app stays running: check 30 seconds after startup (only if a full day has passed since the last check), then once an hour.
pub fn spawn_daily(core: crate::Core) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(30)).await;
        loop {
            let s = core.settings();
            let data = core.paths.data.clone();
            let due = load(&data).last_check.map(|t| crate::util::now_ms() - t >= DAY_MS).unwrap_or(true);
            if s.auto_update && due {
                let r = check(&core.toolbox(), &core.http(), &data, How::Daily).await;
 tracing::info!(": {}", r.message);
            }
            tokio::time::sleep(Duration::from_secs(3600)).await;
        }
    });
}

/// Settings page, command line “engine status”: the version in use, where it came from, the auto-update state.
pub async fn status(tools: &Toolbox, data: &Path, auto_update: bool) -> Value {
    let s = load(data);
    let path = tools.path(crate::tools::Tool::YtDlp).ok();
    let version = match &path {
        Some(p) => exe_version(tools, p).await.ok(),
        None => None,
    };
    let bundled = match tools.bundled_ytdlp() {
        Some(p) => exe_version(tools, &p).await.ok(),
        None => None,
    };
    json!({
        "version": version,
        "source": tools.ytdlp_source(),
        "path": path,
        "bundled": bundled,
        "autoUpdate": auto_update,
        "checking": checking(),
        "active": s.active,
        "previous": s.previous,
        "latest": s.latest,
        "lastCheck": s.last_check,
        "lastResult": s.last_result,
        "lastError": s.last_error,
        "bad": s.bad,
        "log": s.log.iter().rev().take(10).collect::<Vec<_>>(),
        "jsRuntime": tools.js_runtime(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUMS: &[u8] = include_bytes!("../testdata/yt-dlp-2026.10.26/SHA2-256SUMS");
    const SIG: &[u8] = include_bytes!("../testdata/yt-dlp-2026.10.26/SHA2-256SUMS.sig");

    #[test]
    fn versions() {
        assert!(newer("2026.10.26", "2026.08.19"));
        assert!(newer("2026.10.26.1", "2026.10.26"));
        assert!(!newer("2026.10.26", "2026.10.26"));
        assert!(!newer("2025.12.31", "2026.01.01"));
        assert!(valid_version("2026.10.26"));
        assert!(!valid_version("../x") && !valid_version("") && !valid_version("v1"));
    }

    #[test]
    fn sums_lookup() {
        let s = String::from_utf8_lossy(SUMS);
        assert_eq!(sum_of(&s, "yt-dlp_macos.zip").as_deref(), Some("20d98fa608998eff87d1d35a6e9fb65e4b874639a6cc89addc19da3becde3ef1"));
        assert_eq!(sum_of(&s, "yt-dlp_win.zip").as_deref(), Some("fd51b212cf8380c7a52ee08c0d6be7f3c59b2f2c832eaf7b45acfae6eab57419"));
        assert_eq!(sum_of(&s, "yt-dlp_linux.zip").as_deref(), Some("f34053415136e55073dd64ba5326d161ecc23ce0e98c081d8752867b37809450"));
        // The archive to download for this platform is in the manifest
        assert!(sum_of(&s, ASSET).is_some(), "{ASSET}");
        assert_eq!(sum_of(&s, "yt-dlp").as_deref(), Some("e51e69e89489f199530f13d32a4342da3ddb2cf34842f364603a066db05afbf3"));
        assert!(sum_of(&s, "nope.zip").is_none());
    }

    #[test]
    fn signature() {
        // Measured: the manifest and signature officially published for 2026.10.26
        verify_sums(SUMS, SIG).unwrap();
 // ( zip )
        let mut bad = SUMS.to_vec();
        let i = bad.iter().position(|b| *b == b'2').unwrap();
        bad[i] = b'3';
        assert!(verify_sums(&bad, SIG).is_err());
        // A broken signature isn't accepted either
        let mut sig = SIG.to_vec();
        let n = sig.len();
        sig[n - 10] ^= 0xff;
        assert!(verify_sums(SUMS, &sig).is_err());
        assert!(verify_sums(SUMS, b"not a signature").is_err());
    }

    #[test]
    fn wav_header() {
        let w = tiny_wav();
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(&w[8..16], b"WAVEfmt ");
        assert_eq!(w.len(), 44 + 3200);
    }

    #[test]
    fn state_roundtrip_and_rollback() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        assert!(active_engine(data).is_none());
        // Pretend two versions were installed
        for v in ["2026.08.19", "2026.10.26"] {
            let d = engine_dir(data).join(v);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join(EXE), b"#!/bin/sh\n").unwrap();
        }
        update_state(data, |s| {
            s.active = Some("2026.10.26".into());
            s.previous = Some("2026.08.19".into());
        });
        assert_eq!(active_engine(data).map(|x| x.0).as_deref(), Some("2026.10.26"));
        rollback(data, "test");
        let s = load(data);
        assert_eq!(s.active.as_deref(), Some("2026.08.19"));
        assert_eq!(s.previous, None);
        assert_eq!(s.bad, vec!["2026.10.26".to_string()]);
        assert!(!engine_dir(data).join("2026.10.26").exists());
 assert!(s.log.last().unwrap().1.contains(" 2026.08.19"));
        // Roll back once more: no previous version left, back to the installer-bundled one
        rollback(data, "test");
        assert!(load(data).active.is_none() && active_engine(data).is_none());
    }

    #[tokio::test]
    async fn selftest_rejects_broken_engine() {
        use crate::tools::testkit::fake;
        let dir = tempfile::tempdir().unwrap();
 // "": --version 
        let exe = fake(dir.path(), "new-ytdlp", "echo 'Traceback (most recent call last):' >&2\nexit 1", "[Console]::Error.WriteLine('Traceback (most recent call last):')\nexit 1");
        let tb = Toolbox::default();
        assert!(matches!(selftest(&tb, &exe, "2026.10.26", None, dir.path()).await, Verdict::Fail(_)));
        // The version number doesn't match
        let exe = fake(dir.path(), "old-ytdlp", "echo 2026.01.01", "Write-Output 2026.01.01");
        match selftest(&tb, &exe, "2026.10.26", None, dir.path()).await {
            Verdict::Fail(why) => assert!(why.contains("Version mismatch"), "{why}"),
            v => panic!("{v:?}"),
        }
    }

 /// Android: `<>/yt-dlp`(zipapp), macOS ; 
    #[test]
    fn android_state_and_rollback() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        assert_eq!((flavor_of("android"), flavor_of("desktop")), (Flavor::ANDROID, Flavor::MACOS));
        for v in ["2026.10.26", "2026.11.23"] {
            let d = engine_dir(data).join(v);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("yt-dlp"), b"PK").unwrap();
        }
        update_state(data, |s| {
            s.active = Some("2026.11.23".into());
            s.previous = Some("2026.10.26".into());
        });
        assert!(active_engine(data).is_none());
        let (v, p) = active_engine_as(data, Flavor::ANDROID).unwrap();
        assert_eq!((v.as_str(), p), ("2026.11.23", engine_dir(data).join("2026.11.23/yt-dlp")));
        rollback(data, "test");
        let s = load(data);
        assert_eq!((s.active.as_deref(), s.bad.clone()), (Some("2026.10.26"), vec!["2026.11.23".to_string()]));
        rollback(data, "test");
        assert!(active_engine_as(data, Flavor::ANDROID).is_none());
    }

 /// Android : zipapp (CAPTAE_YTDLP ). 
 /// shell zipapp: , ; zipapp (--version )
    #[cfg(unix)]
    #[tokio::test]
    async fn android_selftest_through_launcher() {
        let dir = tempfile::tempdir().unwrap();
        let lib = dir.path().join("lib");
        std::fs::create_dir_all(&lib).unwrap();
        let launcher = lib.join("libytdlp.so");
        crate::tools::testkit::write_script(&launcher, &"#!/bin/sh\nexec /bin/sh \"${CAPTAE_YTDLP:?}\" \"$@\"\n");
 // zipapp: --version ; -J file:// , 
        let zipapp = dir.path().join("yt-dlp");
        std::fs::write(
            &zipapp,
            "for a in \"$@\"; do case \"$a\" in --version) echo 2026.11.23; exit 0;; file://*) echo '{\"url\": \"x\"}'; exit 0;; esac; done\n\
             echo 'ERROR: [youtube] jNQXAC9IVRw: Unable to download webpage: <urlopen error [Errno 101] Network is unreachable>' >&2; exit 1\n",
        )
        .unwrap();
        let tb = Toolbox::default().with_runner(std::sync::Arc::new(crate::tools::AndroidRunner::new(&lib)));
        match selftest(&tb, &zipapp, "2026.11.23", None, dir.path()).await {
            Verdict::Pass(why) => assert!(why.contains("offline self-test"), "{why}"),
            v => panic!("{v:?}"),
        }
 // zipapp(, )
        std::fs::write(&zipapp, "echo 'SyntaxError: source code string cannot contain null bytes' >&2; exit 1\n").unwrap();
        assert!(matches!(selftest(&tb, &zipapp, "2026.11.23", None, dir.path()).await, Verdict::Fail(_)));
    }

 /// zip : , , ; `../` 
    #[test]
    fn zip_extract() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let zp = dir.path().join("t.zip");
        {
            let mut z = ::zip::ZipWriter::new(std::fs::File::create(&zp).unwrap());
            let exe = ::zip::write::SimpleFileOptions::default().unix_permissions(0o755);
            let data = ::zip::write::SimpleFileOptions::default().unix_permissions(0o644);
            z.start_file(EXE, exe).unwrap();
            z.write_all(b"#!/bin/sh\necho 2026.10.26\n").unwrap();
            z.add_directory("_internal/", data).unwrap();
            z.start_file("_internal/base_library.zip", data).unwrap();
            z.write_all(b"py").unwrap();
            z.add_symlink("_internal/libpython.so", "base_library.zip", data).unwrap();
            z.finish().unwrap();
        }
        let out = dir.path().join("out");
        extract_zip(&zp, &out).unwrap();
        assert_eq!(std::fs::read(out.join("_internal/base_library.zip")).unwrap(), b"py");
        assert_eq!(exe_in(&out), out.join(EXE));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(out.join(EXE)).unwrap().permissions().mode() & 0o777, 0o755);
            assert_eq!(std::fs::read_link(out.join("_internal/libpython.so")).unwrap(), Path::new("base_library.zip"));
            assert_eq!(std::fs::read(out.join("_internal/libpython.so")).unwrap(), b"py");
        }
        // A path escaping upward
        let bad = dir.path().join("bad.zip");
        {
            let mut z = ::zip::ZipWriter::new(std::fs::File::create(&bad).unwrap());
            z.start_file("../evil", ::zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(b"x").unwrap();
            z.finish().unwrap();
        }
        assert!(extract_zip(&bad, &dir.path().join("out2")).is_err());
        assert!(!dir.path().join("evil").exists());
        #[cfg(unix)]
        {
            let link = dir.path().join("link.zip");
            let mut z = ::zip::ZipWriter::new(std::fs::File::create(&link).unwrap());
            z.add_symlink("x", "../../etc/passwd", ::zip::write::SimpleFileOptions::default()).unwrap();
            z.finish().unwrap();
            assert!(extract_zip(&link, &dir.path().join("out3")).is_err());
        }
        assert!(platform_ok() || !cfg!(any(target_os = "macos", windows, target_os = "linux")));
    }
}
