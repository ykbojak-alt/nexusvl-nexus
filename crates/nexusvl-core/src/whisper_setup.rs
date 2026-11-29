//! : Python faster-whisper, 
//! `<>/models`. Python, NexusVL. 
//!
//! : (pip, 60 MB)(small 480 MB), 
//!. `--download` - - 
//! huggingface_hub xet models ,. 

use crate::queue::Core;
use crate::tr;
use anyhow::{anyhow, bail, Context, Result};
use std::path::PathBuf;
use tokio::io::{AsyncBufReadExt, BufReader};

/// faster-whisper ( 56 MB), pip ,. 
const PIP_EST: f64 = 60e6;

/// Rough size of each model, used before the script reports the real total.
fn model_est(model: &str) -> f64 {
    match model {
        "tiny" => 78e6,
        "base" => 145e6,
        "small" => 484e6,
        "medium" => 1.53e9,
        _ => 3.1e9,
    }
}

fn mb(b: f64) -> String {
    let m = b / 1e6;
    if m >= 1000.0 {
        // The decimal point follows the interface language (German, French and Spanish use a comma)
        format!("{} GB", crate::i18n::decimal(m / 1000.0, 1))
    } else {
        format!("{m:.0} MB")
    }
}

/// Download speed → seconds remaining. The speed is the average over the last 10 seconds (steadier than weighting every update, and won't jump around when reports come at irregular intervals);
/// nothing is given until there are 3 seconds of samples.
struct Eta {
    samples: std::collections::VecDeque<(std::time::Instant, f64)>,
}

impl Eta {
    const WINDOW: f64 = 10.0;
    fn new() -> Self {
        Eta { samples: Default::default() }
    }
    fn push(&mut self, done: f64, total: f64) -> Option<u64> {
        let now = std::time::Instant::now();
        self.samples.push_back((now, done));
        while self.samples.len() > 2 && now.duration_since(self.samples[1].0).as_secs_f64() >= Self::WINDOW {
            self.samples.pop_front();
        }
        let (t0, d0) = *self.samples.front()?;
        let dt = now.duration_since(t0).as_secs_f64();
        let speed = (done - d0) / dt.max(1e-3);
        if dt < 3.0 || speed < 20e3 {
            return None;
        }
        Some(((total - done).max(0.0) / speed).ceil() as u64)
    }
}

/// Python 3: , , 3.x, venv. 
/// Windows py(python.org ), python, python3: Python `python.exe`, `python3.exe` 
/// (%LOCALAPPDATA%\Microsoft\WindowsApps , ), 
///
/// (faster-whisper av, ctranslate2, onnxruntime) wheel (`PREFERRED`), 
/// Python : 2026-11-25 Devin Windows `py` 3.15, 3.15 wheel,. 
/// ,. (, ): Windows py `-3.12` 
async fn system_python() -> Option<(PathBuf, Vec<String>)> {
    let mut tries: Vec<(&str, Vec<String>)> = vec![];
    if cfg!(windows) {
        tries.extend(PREFERRED.iter().map(|v| ("py", vec![format!("-{v}")])));
        tries.extend([("py", vec![]), ("python", vec![]), ("python3", vec![])]);
    } else {
 // python3.12 (deadsnakes, Fedora )
        let named: Vec<String> = PREFERRED.iter().map(|v| format!("python{v}")).collect();
        for n in &named {
            if let Some(p) = crate::tools::which(n) {
                if python_ok(&p, &[]).await {
                    return Some((p, vec![]));
                }
            }
        }
        tries.extend([("python3", vec![]), ("python", vec![])]);
    }
    for (n, args) in tries {
        let Some(p) = crate::tools::which(n) else { continue };
        if python_ok(&p, &args).await {
            return Some((p, args));
        }
    }
    None
}

/// wheel Python , 
const PREFERRED: &[&str] = &["3.12", "3.13", "3.11", "3.10"];

/// , 3.x, venv
async fn python_ok(p: &std::path::Path, args: &[String]) -> bool {
    let mut c = tokio::process::Command::new(p);
    c.args(args).args(["-c", "import sys, venv; print(sys.version_info[0])"]).kill_on_drop(true);
    crate::tools::no_window(&mut c);
    matches!(crate::tools::run_full(c, std::time::Duration::from_secs(30)).await, Ok(r) if r.ok && String::from_utf8_lossy(&r.stdout).trim() == "3")
}

/// pip , `--progress-bar` : pip 24.1 raw(), off
async fn pip_progress_arg(py: &std::path::Path) -> &'static str {
    let mut c = tokio::process::Command::new(py);
    c.args(["-m", "pip", "install", "--disable-pip-version-check", "--quiet", "--upgrade", "pip"]).kill_on_drop(true).stdin(std::process::Stdio::null());
    crate::tools::no_window(&mut c);
    crate::tools::python_utf8(&mut c);
    match crate::tools::run_full(c, std::time::Duration::from_secs(300)).await {
        Ok(r) if r.ok => {}
 Ok(r) => tracing::warn!(" pip : {}", r.stderr.trim()),
 Err(f) => tracing::warn!(" pip : {}", f.raw),
    }
    let mut c = tokio::process::Command::new(py);
    c.args(["-m", "pip", "--version"]).kill_on_drop(true);
    crate::tools::no_window(&mut c);
    crate::tools::python_utf8(&mut c);
    let ver = crate::tools::run_full(c, std::time::Duration::from_secs(60)).await.ok().filter(|r| r.ok).map(|r| String::from_utf8_lossy(&r.stdout).to_string()).unwrap_or_default();
 tracing::info!("pip : {}", ver.trim());
    if pip_has_raw(&ver) { "raw" } else { "off" }
}

/// `pip 24.1.2 from...` → 24.1 raw 
fn pip_has_raw(version_line: &str) -> bool {
    let v = version_line.split_whitespace().nth(1).unwrap_or("");
    let mut it = v.split('.').map(|x| x.parse::<u32>().unwrap_or(0));
    let (a, b) = (it.next().unwrap_or(0), it.next().unwrap_or(0));
    (a, b) >= (24, 1)
}

/// python ("3.14"), None
async fn python_version(py: &std::path::Path) -> Option<String> {
    let mut c = tokio::process::Command::new(py);
    c.args(["-c", "import sys; print('%d.%d' % sys.version_info[:2])"]).kill_on_drop(true);
    crate::tools::no_window(&mut c);
    let r = crate::tools::run_full(c, std::time::Duration::from_secs(30)).await.ok()?;
    r.ok.then(|| String::from_utf8_lossy(&r.stdout).trim().to_string())
}

/// Python 3 ()
fn no_python_hint() -> String {
    if cfg!(target_os = "macos") {
        tr!("Python 3 isn't installed on this computer. On macOS, run xcode-select --install in Terminal, or install python with Homebrew.")
    } else if cfg!(windows) {
        tr!("Python 3 isn't installed on this computer. Download it from python.org (check “Add python.exe to PATH” during setup), then try again")
    } else {
        tr!("Python 3 isn't installed on this computer. Install python3 and python3-venv with your package manager (Ubuntu, Debian: sudo apt install python3 python3-venv)")
    }
}

impl Core {
    pub fn whisper_venv(&self) -> PathBuf {
        self.paths.data.join("venv")
    }

    fn venv_python(&self) -> PathBuf {
        let v = self.whisper_venv();
        if cfg!(windows) {
            v.join("Scripts").join("python.exe")
        } else {
            v.join("bin").join("python3")
        }
    }

 /// python (, ). 
 /// `on( 0–1, , )`
    pub async fn install_whisper(&self, model: &str, on: impl Fn(f64, String, Option<u64>)) -> Result<PathBuf> {
        let py = self.venv_python();
        let mut total = PIP_EST + model_est(model);
        let mut eta = Eta::new();

 // ---- 1. Python ----
        if !py.exists() {
            on(0.0, tr!("Preparing the Python environment (1/2)"), None);
 // python3 ( python_path )
            let (base, base_args) = system_python().await.ok_or_else(|| anyhow!(no_python_hint()))?;
 tracing::info!(" {} {} Python ", base.display(), base_args.join(" "));
 // tools::spawn: Python 
            let mut c = tokio::process::Command::new(&base);
            c.args(&base_args).arg("-m").arg("venv").arg(self.whisper_venv()).kill_on_drop(true).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
            crate::tools::no_window(&mut c);
            crate::tools::python_utf8(&mut c);
            let out = crate::tools::spawn(&mut c).context(tr!("Couldn't start Python"))?.output().await.context(tr!("Couldn't start Python"))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr);
 // Debian, Ubuntu python3 venv( python3-venv), ensurepip 
                if cfg!(target_os = "linux") && (err.contains("ensurepip") || err.contains("python3-venv")) {
                    bail!(tr!("Couldn't set up the Python environment: the system Python has no venv module. Install python3-venv first (Ubuntu, Debian: sudo apt install python3-venv)"));
                }
                bail!(tr!("Couldn't create the Python environment: {error}", error = err.lines().last().unwrap_or("")));
            }
        }

 // ---- 2. : pip raw "Progress of ", ----
        on(0.0, tr!("Downloading components (1/2)"), None);
 // raw pip 24.1. Ubuntu 22.04 python3-venv pip 22.0.2, raw, 
 // (2026-11-24 Devin Ubuntu ). pip ; (, )
        let progress = pip_progress_arg(&py).await;
        let mut c = tokio::process::Command::new(&py);
 // av<19: faster-whisper 1.2.1 av.open metadata_errors PyAV 19 , TypeError(). 
 // --only-binary: wheel. Python , (ctranslate2, av......) wheel , 
 // pip (, , 0%, 2026-11-24 Devin Windows ), ""
        c.args(["-m", "pip", "install", "--disable-pip-version-check", "--progress-bar", progress, "--only-binary", ":all:", "--upgrade", "faster-whisper", "av<19"]);
        c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true);
        crate::tools::no_window(&mut c);
        crate::tools::python_utf8(&mut c);
        let mut child = crate::tools::spawn(&mut c).context(tr!("Couldn't start pip"))?;
        let err = child.stderr.take().unwrap();
        let err_task = tokio::spawn(async move {
            let mut s = String::new();
            let mut r = BufReader::new(err).lines();
            while let Ok(Some(l)) = r.next_line().await {
                s.push_str(&l);
                s.push('\n');
            }
            s
        });
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let (mut finished, mut cur) = (0.0_f64, (0.0_f64, 0.0_f64));
        while let Some(l) = lines.next_line().await? {
            if let Some((x, y)) = parse_pip_progress(&l) {
                if cur.1 > 0.0 && (y != cur.1 || x < cur.0) {
                    finished += cur.1;
                }
                cur = (x, y);
                let got = finished + x;
                total = total.max(got + model_est(model));
 // : pip , 
                let left = eta.push(got, PIP_EST.max(got * 1.02));
                on((got / total).min(0.99), tr!("Downloading components (1/2) · {done} / about {total}", done = mb(got), total = mb(PIP_EST.max(got))), left);
            } else if !l.trim().is_empty() {
                // Lines that aren't progress go into the log (so you can tell where it got stuck or failed)
 tracing::info!("pip: {}", l.trim());
            }
            if l.starts_with("Installing collected packages") {
                on(((finished + cur.1) / total).min(0.99), tr!("Installing components (1/2)"), None);
            }
        }
        let st = child.wait().await?;
        let stderr = err_task.await.unwrap_or_default();
        if !st.success() {
 tracing::warn!("pip : {}", stderr.trim());
            if stderr.contains("No matching distribution") || stderr.contains("Could not find a version") || stderr.contains("ResolutionImpossible") {
                let ver = python_version(&py).await.unwrap_or_default();
 // Python : , Python ()
                let _ = tokio::fs::remove_dir_all(self.whisper_venv()).await;
                bail!(tr!("Couldn't install speech recognition: there are no ready-made speech recognition packages for Python {version} on this computer yet. Install Python 3.12 (python.org), then try again", version = ver));
            }
 // pip ERROR ; optparse , ERROR, 
            let last = stderr
                .lines()
                .rev()
                .find(|l| l.contains("ERROR"))
                .or_else(|| stderr.lines().rev().find(|l| !l.trim().is_empty()))
                .map(|l| l.trim().to_string())
                .unwrap_or_else(|| tr!("Installation failed"));
            bail!(tr!("Couldn't install the speech recognition components: {error}", error = last));
        }
        let pip_bytes = finished + cur.1;
        self.patch_settings(&serde_json::json!({"pythonPath": py.display().to_string(), "whisperModel": model}))?;

        // ---- 3. Models ---- (there's no download during the ten-odd seconds the component installs, so start measuring speed anew)
        let mut eta = Eta::new();
        self.download_whisper_model(model, |done, model_total| {
            let all = pip_bytes + model_total;
            let left = eta.push(done, model_total);
            on(((pip_bytes + done) / all).min(0.99), tr!("Downloading the model (2/2) · {done} / {total}", done = mb(done), total = mb(model_total)), left);
        })
        .await?;
        on(1.0, tr!("Speech to text is ready"), Some(0));
        Ok(py)
    }

 /// : small, medium...( models huggingface model.bin)
    pub fn whisper_models(&self) -> Vec<String> {
        let dir = self.paths.data.join("models");
        let Ok(rd) = std::fs::read_dir(&dir) else { return vec![] };
        let mut out: Vec<String> = rd
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().to_string();
                let m = name.strip_prefix("models--Systran--faster-whisper-")?.to_string();
                let snaps = std::fs::read_dir(e.path().join("snapshots")).ok()?;
                snaps.flatten().any(|s| s.path().join("model.bin").exists()).then_some(m)
            })
            .collect();
        out.sort();
        out
    }

    pub fn whisper_model_ready(&self, model: &str) -> bool {
        self.whisper_models().iter().any(|m| m == model)
    }

    /// Download only the model (for when the component is installed and a different model is chosen). Progress is the same as installing.
    pub async fn fetch_whisper_model(&self, model: &str, on: impl Fn(f64, String, Option<u64>)) -> Result<()> {
        let mut eta = Eta::new();
        self.download_whisper_model(model, |done, total| {
            let left = eta.push(done, total);
            on((done / total).min(0.99), tr!("Downloading the model · {done} / {total}", done = mb(done), total = mb(total)), left);
        })
        .await?;
        self.patch_settings(&serde_json::json!({"whisperModel": model}))?;
        on(1.0, tr!("The recognition model is downloaded"), Some(0));
        Ok(())
    }

 /// faster-whisper models (). 
 /// `on(, )`,. 
    pub async fn download_whisper_model(&self, model: &str, mut on: impl FnMut(f64, f64)) -> Result<()> {
        let script = self.paths.data.join("nexusvl_whisper.py");
        if tokio::fs::read_to_string(&script).await.ok().as_deref() != Some(crate::subtitle::WHISPER_SCRIPT) {
            tokio::fs::write(&script, crate::subtitle::WHISPER_SCRIPT).await?;
        }
        let mut c = self.toolbox().command(crate::tools::Tool::Python)?;
        c.arg("-u").arg(&script).args(["--download", "--model", model, "--models-dir"]).arg(self.paths.data.join("models"));
        c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        let mut child = crate::tools::spawn(&mut c).context(tr!("Couldn't start Python"))?;
        let err = child.stderr.take().unwrap();
        let err_task = tokio::spawn(async move {
            let mut s = String::new();
            let mut r = BufReader::new(err).lines();
            while let Ok(Some(l)) = r.next_line().await {
                s.push_str(&l);
                s.push('\n');
            }
            s
        });
        let est = model_est(model);
        on(0.0, est);
        let mut failed: Option<String> = None;
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        while let Some(l) = lines.next_line().await? {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&l) else { continue };
            match v["type"].as_str() {
                Some("download") => {
                    let done = v["done"].as_f64().unwrap_or(0.0);
 // KB , 
                    let total = v["total"].as_f64().filter(|t| *t >= est * 0.5).unwrap_or(est).max(done);
                    on(done, total);
                }
                Some("error") => failed = Some(v["message"].as_str().unwrap_or("").to_string()),
                _ => {}
            }
        }
        let st = child.wait().await?;
        let stderr = err_task.await.unwrap_or_default();
        if st.success() && failed.is_none() {
            return Ok(());
        }
        let msg = failed.unwrap_or_else(|| stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string());
        let low = msg.to_ascii_lowercase();
        if ["connection", "max retries", "resolve", "timed out", "timeout", "network"].iter().any(|k| low.contains(k)) {
            bail!(tr!("Couldn't connect to the network (huggingface.co) while downloading the recognition model. Try again later, or it will download automatically the first time you transcribe."));
        }
        bail!(tr!("Couldn't download the recognition model: {error}", error = msg));
    }
}

/// "Progress 3145728 of 21545313" → (3145728, 21545313)
fn parse_pip_progress(l: &str) -> Option<(f64, f64)> {
    let rest = l.trim().strip_prefix("Progress ")?;
    let (a, b) = rest.split_once(" of ")?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pip_raw_by_version() {
        assert!(!pip_has_raw("pip 22.0.2 from /x/site-packages/pip (python 3.10)"));
        assert!(!pip_has_raw("pip 24.0 from /x (python 3.12)"));
        assert!(pip_has_raw("pip 24.1 from /x (python 3.12)"));
        assert!(pip_has_raw("pip 25.3 from /x (python 3.14)"));
        assert!(!pip_has_raw(""));
    }

    #[test]
    fn pip_progress() {
        assert_eq!(parse_pip_progress("Progress 3145728 of 21545313"), Some((3145728.0, 21545313.0)));
        assert_eq!(parse_pip_progress("Collecting tqdm"), None);
    }
    #[test]
    fn sizes() {
        assert_eq!(mb(484e6), "484 MB");
        assert_eq!(mb(1.53e9), "1.5 GB");
    }
}
