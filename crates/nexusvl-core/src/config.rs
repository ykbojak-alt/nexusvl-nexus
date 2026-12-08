//! Directory conventions and user settings.
//!
//! Settings are stored as `<data_dir>/settings.json`, shared by the desktop app and the `nexusvl` command line,
//! so turning off “Allow AI assistant access” in the app makes the next MCP process call fail.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Paths {
    /// SQLite, settings, control.json, logs
    pub data: PathBuf,
    /// Temporary files while downloading (M3U8 segments etc.)
    pub work: PathBuf,
    /// Movies › NexusVL
    pub movies: PathBuf,
    /// Music › NexusVL
    pub music: PathBuf,
    /// Pictures › NexusVL
    pub pictures: PathBuf,
    /// Documents › NexusVL: web pages saved and whole sites cloned by the extension (web.rs). Created only when needed
    pub documents: PathBuf,
    /// Thumbnail cache
    pub thumbs: PathBuf,
    /// Share to Agent bundle directory
    pub shares: PathBuf,
}

impl Paths {
    /// Data directory:
 /// - macOS: `~/Library/Application Support/app.NexusVL.NexusVL`
    /// - Windows: `%LOCALAPPDATA%\NexusVL\data`. Not under %APPDATA% (the roaming directory): the library, thumbnails, auto-updated engines (about 100 MB each)
    ///   and speech recognition models (hundreds of MB to several GB) shouldn't roam with the profile between domain computers; nor uses directories' default two-level “Organization\App”
    /// - Linux: `$XDG_DATA_HOME/nexusvl` (default `~/.local/share/nexusvl`)
    ///
    /// Save location: NexusVL under the system's “Videos”, “Music” and “Pictures” folders (Linux falls back to ~/Videos etc. when XDG user dirs aren't set)
    pub fn default_for_user() -> Result<Self> {
        let none = || anyhow::anyhow!(crate::tr!("Couldn't find the home folder"));
        let data = if cfg!(windows) {
            directories::ProjectDirs::from_path(PathBuf::from("NexusVL")).ok_or_else(none)?.data_local_dir().to_path_buf()
        } else {
            directories::ProjectDirs::from("app", "NexusVL", "NexusVL").ok_or_else(none)?.data_dir().to_path_buf()
        };
        let ud = directories::UserDirs::new().ok_or_else(none)?;
        let home = ud.home_dir().to_path_buf();
        let videos = if cfg!(target_os = "macos") { "Movies" } else { "Videos" };
        let movies = ud.video_dir().map(Path::to_path_buf).unwrap_or_else(|| home.join(videos));
        let music = ud.audio_dir().map(Path::to_path_buf).unwrap_or_else(|| home.join("Music"));
        let pics = ud.picture_dir().map(Path::to_path_buf).unwrap_or_else(|| home.join("Pictures"));
        let docs = ud.document_dir().map(Path::to_path_buf).unwrap_or_else(|| home.join("Documents"));
        Ok(Self::under(data, movies.join("NexusVL"), music.join("NexusVL"), pics.join("NexusVL"), docs.join("NexusVL")))
    }

    /// Tests and portable mode: everything under one directory.
    pub fn portable(root: &Path) -> Self {
        Self::under(root.join("data"), root.join("Movies"), root.join("Music"), root.join("Pictures"), root.join("Documents"))
    }

    fn under(data: PathBuf, movies: PathBuf, music: PathBuf, pictures: PathBuf, documents: PathBuf) -> Self {
        Paths {
            work: data.join("work"),
            thumbs: data.join("thumbs"),
            shares: data.join("shares"),
            data,
            movies,
            music,
            pictures,
            documents,
        }
    }

    pub fn ensure(&self) -> Result<()> {
        for d in [&self.data, &self.work, &self.movies, &self.music, &self.pictures, &self.thumbs, &self.shares] {
            std::fs::create_dir_all(d)?;
        }
        Ok(())
    }

    pub fn db(&self) -> PathBuf {
        self.data.join("library.sqlite")
    }
    pub fn settings(&self) -> PathBuf {
        self.data.join("settings.json")
    }
    pub fn presets(&self) -> PathBuf {
        self.data.join("presets.json")
    }
    /// Written while the desktop app runs as {port, token, pid}; the command line and MCP processes find the desktop app by it.
    pub fn control(&self) -> PathBuf {
        self.data.join("control.json")
    }
    /// Auto-updated engines: `<data>/engines/yt-dlp/<version>/`
    pub fn engines(&self) -> PathBuf {
        self.data.join("engines")
    }
    /// Sites signed in to / verified in NexusVL (only the site and time, no cookies), see `login::Logins`
    pub fn logins(&self) -> PathBuf {
        self.data.join("logins.json")
    }

    pub fn dir_for_kind(&self, kind: &str) -> &Path {
        match kind {
            "audio" => &self.music,
            "image" => &self.pictures,
            "page" | "site" => &self.documents,
            _ => &self.movies,
        }
    }

    /// "~/Movies/NexusVL/x.mp4" → "Movies › NexusVL", the human-readable path shown in the app.
    /// Follows the interface language, with folder names as the system calls them in that language (macOS English is Movies › NexusVL, docs/I18N.md 8.2);
    /// the video folder on Windows and Linux is “Videos”; music and pictures are the same as macOS
    pub fn human_dir(&self, p: &Path) -> String {
        let movies = if cfg!(target_os = "macos") { crate::tr!("Movies › NexusVL") } else { crate::tr!("Videos › NexusVL") };
        let docs = if cfg!(target_os = "macos") { crate::tr!("Documents › NexusVL") } else { crate::tr!("Documents › NexusVL") };
        let pairs = [(&self.movies, movies), (&self.music, crate::tr!("Music › NexusVL")), (&self.pictures, crate::tr!("Pictures › NexusVL")), (&self.documents, docs)];
        for (d, label) in pairs {
            if p.starts_with(d) {
                return label;
            }
        }
        p.parent().map(|d| d.display().to_string()).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// How many downloads at once
    pub concurrency: u32,
    /// aria2 threads per file
    pub threads: u32,
    /// Clipboard watching
    pub clipboard: bool,
    /// Allow AI assistant access to NexusVL (the MCP master switch)
    pub mcp_on: bool,
    /// Advanced mode: the agent can pass ffmpeg / yt-dlp / aria2 arguments directly
    pub adv: bool,
    /// Tools turned off individually
    pub tools_off: Vec<String>,
    /// How many seconds to wait before using the best quality when no M3U8 quality is chosen
    pub pick_seconds: u32,
    /// faster-whisper model
    pub whisper_model: String,
    /// “AI model”: an OpenAI-compatible endpoint (DeepSeek, OpenAI, local Ollama…), shared by subtitle translation and library categorization. Both are unavailable when the address or model is empty
    pub llm_base_url: String,
    pub llm_model: String,
    /// The key: not written into settings.json, kept separately in secrets.json in the same directory (permissions 600), see `save` / `load`.
    /// The app can't get it (skipped when serializing), only `llm_key_hint`; an `llmApiKey` sent by the app is accepted as usual (filling in a new key)
    #[serde(skip_serializing)]
    pub llm_api_key: String,
    /// A hint of the key (“…3f9a”), for the app to show “set”. Computed by `with_hint`, never stored
    #[serde(skip_deserializing)]
    pub llm_key_hint: String,
    /// Whether this model can see images: empty = not known yet / yes / no (measured by “Test connection” in Settings, see llm.rs)
    pub llm_vision: String,
    /// Text-to-speech provider: "" = off, "fish" = Fish Audio API (api.fish.audio)
    pub tts_provider: String,
    /// Fish Audio voice/reference id used for synthesis
    pub tts_voice: String,
    /// TTS API key: secrets.json like `llm_api_key`, never in settings.json
    #[serde(skip_serializing)]
    pub tts_api_key: String,
    /// Hint of the TTS key (“…3f9a”), computed by `with_hint`, never stored
    #[serde(skip_deserializing)]
    pub tts_key_hint: String,
    /// Local OpenAI-compatible TTS server (`tts-server.exe` / audiocpp_server),
    /// used when `tts_provider` is "local". Default is the Qwen3-TTS port.
    pub tts_local_url: String,
    /// Model id on the local server; empty = pick the first from `/v1/models`.
    pub tts_local_model: String,
    /// Reference wav for registering a cloned voice on the local server
    /// (the `.txt` next to it holds the transcript). Empty = no auto-register.
    pub tts_voice_ref: String,
    /// Once the library has been organized, file newly downloaded items automatically (categorize.rs)
    pub ai_auto_categorize: bool,
    /// When categorizing, attach the cover for items whose title and description don't show what they are
    pub ai_send_covers: bool,
    /// Custom tool paths; when empty, looked up in order: bundled sidecar → PATH
    pub ytdlp_path: String,
    pub ffmpeg_path: String,
    pub aria2_path: String,
    pub python_path: String,
    /// Whether to auto-accelerate yt-dlp's direct media segments with aria2 after a download finishes
    pub ytdlp_use_aria2: bool,
    /// Custom save location; when empty, saved by type under Movies / Music / Pictures › NexusVL
    pub save_dir: String,
    /// The browser chosen in onboarding (chrome / edge / brave / arc), deciding which extension page to open
    pub browser: String,
    /// A custom JS runtime (deno / node / bun path), needed by yt-dlp to solve YouTube's checks;
    /// when empty, used in order: the deno bundled with the installer → deno, node, bun on PATH and in Homebrew
    pub js_runtime_path: String,
    /// Check once a day whether the download engine (yt-dlp) has a new version
    pub auto_update: bool,
    /// Auto-update NexusVL itself (desktop app_update.rs): on finding a new version, download and verify it in the background and install it on the next normal exit.
    /// When off it still checks daily but doesn't download automatically, leaving it to the user. Separate from yt-dlp's `auto_update` above
    pub app_auto_update: bool,
    /// Proxy: system follows the OS / none uses no proxy / manual specifies one
    pub proxy_mode: String,
    /// Manual proxy address, such as http://127.0.0.1:7890 or socks5://127.0.0.1:1080 (used when proxy_mode is manual)
    pub proxy_url: String,
    /// Also read sign-in state from the browser (yt-dlp `--cookies-from-browser`): empty = don't read (the default);
    /// chrome / safari / edge / brave / firefox / vivaldi / opera / chromium. YouTube still only sends it when needed
    pub cookies_from_browser: String,
    /// UI language: empty = follow system (English when none of the system's preferred languages is supported); en / ru / de / es / fr / ja / ko. See i18n.rs
    pub language: String,
    /// UI theme: empty = follow system / light / dark
    pub theme: String,
    /// ComfyUI episode runner (W-071): base URL of the local ComfyUI server.
    /// Empty = default http://127.0.0.1:8188 (see comfyui::DEFAULT_BASE_URL).
    pub comfyui_url: String,
    /// Screen recording through the recorder pipeline (experimental; off by default)
    pub recorder_enabled: bool,
    /// Path/name of the recorder sidecar binary; empty = look up `capptivo` on PATH
    pub recorder_bin: String,
    /// OS-wide hotkey that toggles screen recording from any app
    /// (tauri-plugin-global-shortcut accelerator, e.g. "Ctrl+Shift+F9").
    /// Empty = off. Applied live by hotkey.rs in the desktop shell.
    pub recorder_hotkey: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            concurrency: 3,
            threads: 16,
            clipboard: true,
            mcp_on: true,
            adv: false,
            tools_off: vec![],
            pick_seconds: 6,
            whisper_model: "small".into(),
            llm_base_url: String::new(),
            llm_model: String::new(),
            llm_api_key: String::new(),
            llm_key_hint: String::new(),
            llm_vision: String::new(),
            tts_provider: String::new(),
            tts_voice: String::new(),
            tts_api_key: String::new(),
            tts_key_hint: String::new(),
            tts_local_url: "http://127.0.0.1:8799".into(),
            tts_local_model: String::new(),
            tts_voice_ref: String::new(),
            ai_auto_categorize: true,
            ai_send_covers: true,
            ytdlp_path: String::new(),
            ffmpeg_path: String::new(),
            aria2_path: String::new(),
            python_path: String::new(),
            ytdlp_use_aria2: false,
            save_dir: String::new(),
            browser: "chrome".into(),
            js_runtime_path: String::new(),
            auto_update: true,
            app_auto_update: true,
            proxy_mode: "system".into(),
            proxy_url: String::new(),
            cookies_from_browser: String::new(),
            language: String::new(),
            theme: String::new(),
            comfyui_url: String::new(),
            // Flip (W-REC gate 9/9): native WGC capture is the default on
            // Windows; macOS/Linux stay off until their backends land.
            // Per-user opt-out via Settings; existing stored values win.
            recorder_enabled: cfg!(windows),
            recorder_bin: String::new(),
            // Off by default: a system-wide grab is opt-in (Record page → Global hotkey).
            recorder_hotkey: String::new(),
        }
    }
}

/// “…3f9a” tail hint for a stored key; empty when no key is set.
fn key_hint(k: &str) -> String {
    let k = k.trim();
    if k.is_empty() {
        return String::new();
    }
    let tail: String = k.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
    format!("…{tail}")
}

impl Settings {
    /// Secrets file: in the same directory as settings.json
    pub fn secrets_path(p: &Path) -> PathBuf {
        p.with_file_name("secrets.json")
    }

    pub fn load(p: &Path) -> Settings {
        let raw: Option<serde_json::Value> = std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok());
        let mut s: Settings = raw.clone().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
        let sp = Self::secrets_path(p);
        match std::fs::read(&sp).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) {
            Some(v) => {
                s.llm_api_key = v["llmApiKey"].as_str().unwrap_or("").to_string();
                s.tts_api_key = v["ttsApiKey"].as_str().unwrap_or("").to_string();
            }
            // Older versions wrote the key into settings.json: move it to secrets.json and remove it from settings.json (retry next time on failure, use it as usual this time)
            None if !s.llm_api_key.is_empty() && raw.as_ref().is_some_and(|v| v.get("llmApiKey").is_some()) => {
                if let Err(e) = s.save(p) {
                    tracing::warn!("Couldn't move the key to secrets.json: {e}");
                }
            }
            None => {}
        }
        s.with_hint()
    }

    /// Work out the key hints shown in the app
    pub fn with_hint(mut self) -> Self {
        self.llm_key_hint = key_hint(&self.llm_api_key);
        self.tts_key_hint = key_hint(&self.tts_api_key);
        self
    }

    pub fn save(&self, p: &Path) -> Result<()> {
        let mut v = serde_json::to_value(self)?;
        if let Some(o) = v.as_object_mut() {
            o.remove("llmKeyHint");
            o.remove("ttsKeyHint");
        }
        // Merge into the existing secrets file so other providers' keys survive.
        let mut sec = std::fs::read(&Self::secrets_path(p))
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .unwrap_or_else(|| serde_json::json!({}));
        if let Some(o) = sec.as_object_mut() {
            o.insert("llmApiKey".into(), serde_json::json!(self.llm_api_key.trim()));
            o.insert("ttsApiKey".into(), serde_json::json!(self.tts_api_key.trim()));
        }
        write_private(&Self::secrets_path(p), &serde_json::to_vec_pretty(&sec)?)?;
        let tmp = p.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&v)?)?;
        std::fs::rename(tmp, p)?;
        Ok(())
    }
}

/// A file only its owner can read and write (unix 600; on Windows the data directory is in %LOCALAPPDATA%, already readable only by this user). Write a temp file first, then swap it in
fn write_private(p: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let tmp = p.with_extension("json.tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let mut f = o.open(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, p)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Human-readable paths like “Movies › NexusVL” follow the interface language; English uses macOS's folder names (docs/I18N.md 8.2)
    #[test]
    fn human_dir_follows_language() {
        let p = Paths::portable(Path::new("/nonexistent/nexusvl-test"));
        let f = p.movies.join("a.mp4");
        let mac = cfg!(target_os = "macos");
        assert_eq!(p.human_dir(&f), if mac { "Movies › NexusVL" } else { "Videos › NexusVL" });
        crate::i18n::with_lang(crate::i18n::Lang::En, || {
            assert_eq!(p.human_dir(&f), if mac { "Movies › NexusVL" } else { "Videos › NexusVL" });
            assert_eq!(p.human_dir(&p.music.join("a.mp3")), "Music › NexusVL");
            assert_eq!(p.human_dir(&p.pictures.join("a.jpg")), "Pictures › NexusVL");
        });
        assert_eq!(p.human_dir(Path::new("/nonexistent/x/a.mp4")), "/nonexistent/x");
    }

    /// The key doesn't go into settings.json: it's in secrets.json (600) and reads back as usual; one an older version wrote into settings.json is moved over on open
    #[test]
    fn api_key_lives_in_secrets_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.json");
        let s = Settings { llm_base_url: "https://api.deepseek.com".into(), llm_api_key: "sk-test-1234abcd".into(), ..Default::default() };
        s.save(&p).unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(!text.contains("sk-test") && !text.contains("llmApiKey") && !text.contains("llmKeyHint"), "{text}");
        assert!(std::fs::read_to_string(Settings::secrets_path(&p)).unwrap().contains("sk-test-1234abcd"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(Settings::secrets_path(&p)).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let back = Settings::load(&p);
        assert_eq!((back.llm_api_key.as_str(), back.llm_key_hint.as_str()), ("sk-test-1234abcd", "…abcd"));
        // The JSON given to the app has no key, only the hint
        let ui = serde_json::to_value(&back).unwrap();
        assert!(ui.get("llmApiKey").is_none());
        assert_eq!(ui["llmKeyHint"], "…abcd");
        // A new key sent by the app is accepted as usual
        let patched: Settings = serde_json::from_value(serde_json::json!({"llmApiKey": "sk-new"})).unwrap();
        assert_eq!(patched.llm_api_key, "sk-new");

        // Older version: the key is in settings.json, no secrets.json
        let old = dir.path().join("old").join("settings.json");
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        std::fs::write(&old, r#"{"llmBaseUrl":"http://localhost:11434/v1","llmModel":"qwen","llmApiKey":"sk-old-9999"}"#).unwrap();
        let s = Settings::load(&old);
        assert_eq!(s.llm_api_key, "sk-old-9999");
        assert!(!std::fs::read_to_string(&old).unwrap().contains("sk-old"), "settings.json no longer holds the key after opening");
        assert_eq!(Settings::load(&old).llm_api_key, "sk-old-9999");
    }

    /// Default data directory (without CAPTAE_HOME): Windows under %LOCALAPPDATA%\NexusVL\data, Linux under the XDG data dir, macOS as before
    #[test]
    fn default_data_dir() {
        let Ok(p) = Paths::default_for_user() else { return };
        let d = p.data.to_string_lossy().replace('\\', "/");
        if cfg!(target_os = "macos") {
            assert!(d.ends_with("Library/Application Support/app.NexusVL.NexusVL"), "{d}");
        } else if cfg!(windows) {
            assert!(d.ends_with("/NexusVL/data") && !d.contains("Roaming"), "{d}");
        } else {
            assert!(d.ends_with("/nexusvl"), "{d}");
        }
        assert!(p.movies.ends_with("NexusVL"));
    }
}
