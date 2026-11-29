//! (yt-dlp): Android (F-Droid, GitHub Releases App ). 
//!
//! nexusvl-core `updater.rs`: `SHA2-256SUMS.sig` → SHA256 → (`--version` , ; 
//! )→ , ; ,. Android zipapp, 
//! `<>/engines/yt-dlp/<>/yt-dlp`, (libytdlp.so). 
//! iOS App : `check_engine_update` `skipped`. 
//! ( `auto_update` , Android ), """ › ". 

use crate::{MobileCore, MobileError};
use nexusvl_core::updater::{self, How};
use serde_json::Value;

/// The result of checking for updates
#[derive(Debug, Clone, uniffi::Record)]
pub struct EngineUpdate {
 /// updated / latest / skipped (, , )/
 /// rejected ()/ failed ()
    pub result: String,
    /// One sentence for people (current language)
    pub message: String,
    /// The version in use before the check
    pub current: Option<String>,
 /// GitHub 
    pub latest: Option<String>,
 /// (None = App )
    pub active: Option<String>,
    /// What each step did (signature check, verification, self-check…)
    pub steps: Vec<String>,
}

/// One line of the update record
#[derive(Debug, Clone, uniffi::Record)]
pub struct EngineLogLine {
    /// Millisecond timestamp
    pub at: i64,
    pub text: String,
}

/// The download engine's current state (“Settings › About”)
#[derive(Debug, Clone, uniffi::Record)]
pub struct EngineStatus {
 /// yt-dlp ( `--version`; None)
    pub version: Option<String>,
 /// : managed()/ bundled( App )/ custom()/ system
    pub source: String,
 /// App 
    pub bundled: Option<String>,
    /// The version installed and in use by in-app update
    pub active: Option<String>,
    /// The previous version (rolled back to when the new one has problems)
    pub previous: Option<String>,
    /// The latest version found last time
    pub latest: Option<String>,
    /// The time of the last check (milliseconds)
    pub last_check: Option<i64>,
    pub last_result: Option<String>,
    pub last_error: Option<String>,
    /// Versions that failed the self-check or were rolled back (the daily check no longer installs them)
    pub bad: Vec<String>,
    /// “Auto-update” in Settings
    pub auto_update: bool,
    /// Checking now
    pub checking: bool,
    /// The recent update records (newest first, at most 10)
    pub log: Vec<EngineLogLine>,
}

fn s(v: &Value) -> Option<String> {
    v.as_str().map(str::to_string)
}

#[uniffi::export]
impl MobileCore {
 /// yt-dlp(""). `force` = true (),. 
 /// : `result` failed / rejected,. , App 
    pub async fn check_engine_update(&self, force: bool) -> Result<EngineUpdate, MobileError> {
        let core = self.core.clone();
        let how = if force { How::Reinstall } else { How::Manual };
        let task = self.rt.spawn(async move {
            let r = updater::check(&core.toolbox(), &core.http(), &core.paths.data, how).await;
            EngineUpdate { result: r.result.to_string(), message: r.message, current: r.current, latest: r.latest, active: r.active, steps: r.steps }
        });
        task.await.map_err(|e| MobileError::from(anyhow::anyhow!("engine update task: {e}")))
    }

    /// The download engine's current state: version, where it came from, the auto-update records
    pub async fn engine_status(&self) -> EngineStatus {
        let core = self.core.clone();
        let auto = self.settings().auto_update;
        let task = self.rt.spawn(async move { updater::status(&core.toolbox(), &core.paths.data, auto).await });
        let v = task.await.unwrap_or(Value::Null);
        let log = v["log"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| Some(EngineLogLine { at: x[0].as_i64()?, text: x[1].as_str()?.to_string() })).collect())
            .unwrap_or_default();
        EngineStatus {
            version: s(&v["version"]),
            source: s(&v["source"]).unwrap_or_default(),
            bundled: s(&v["bundled"]),
            active: s(&v["active"]),
            previous: s(&v["previous"]),
            latest: s(&v["latest"]),
            last_check: v["lastCheck"].as_i64(),
            last_result: s(&v["lastResult"]),
            last_error: s(&v["lastError"]),
            bad: v["bad"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default(),
            auto_update: auto,
            checking: v["checking"].as_bool().unwrap_or(false),
            log,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::{InitOptions, MobileCore, Platform};

    fn open(dir: &std::path::Path, platform: Platform, lib: Option<&std::path::Path>) -> std::sync::Arc<MobileCore> {
 // : Core , (tests::language)
        let _g = crate::tests::lang_lock();
        MobileCore::new(InitOptions {
            data_dir: dir.join("data").display().to_string(),
            downloads_dir: dir.join("dl").display().to_string(),
            platform,
            // Empty = follow the system
            language: String::new(),
            native_lib_dir: lib.map(|p| p.display().to_string()),
        })
        .unwrap()
    }

 /// iOS ; Android , 
    #[cfg(unix)]
    #[test]
    fn status_and_ios_skip() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let ios = open(&dir.path().join("ios"), Platform::IosFull, None);
        let r = ios.rt.block_on(ios.check_engine_update(false)).unwrap();
        assert_eq!(r.result, "skipped");

 // : CAPTAE_YTDLP , App 
        let lib = dir.path().join("lib");
        std::fs::create_dir_all(&lib).unwrap();
        let launcher = lib.join("libytdlp.so");
        std::fs::write(&launcher, "#!/bin/sh\nif [ -n \"$CAPTAE_YTDLP\" ]; then exec /bin/sh \"$CAPTAE_YTDLP\" \"$@\"; fi\necho 2026.11.23\n").unwrap();
        std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755)).unwrap();
        let m = open(&dir.path().join("android"), Platform::Android, Some(&lib));
        let st = m.rt.block_on(m.engine_status());
        assert_eq!((st.version.as_deref(), st.source.as_str(), st.bundled.as_deref(), st.active.as_deref()), (Some("2026.11.23"), "bundled", Some("2026.11.23"), None));
        assert!(!st.auto_update);
 // ( zipapp + )
        let eng = m.data_dir().join("engines/yt-dlp");
        std::fs::create_dir_all(eng.join("2026.12.01")).unwrap();
        std::fs::write(eng.join("2026.12.01/yt-dlp"), "echo 2026.12.01\n").unwrap();
        std::fs::write(eng.join("state.json"), r#"{"active":"2026.12.01","previous":null}"#).unwrap();
        let st = m.rt.block_on(m.engine_status());
        assert_eq!((st.version.as_deref(), st.source.as_str(), st.active.as_deref(), st.bundled.as_deref()), (Some("2026.12.01"), "managed", Some("2026.12.01"), Some("2026.11.23")));
    }
}
