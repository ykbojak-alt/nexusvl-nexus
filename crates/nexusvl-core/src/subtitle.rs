//! Subtitles: two routes.
//! - Platform subtitles: yt-dlp `--write-subs --write-auto-subs`, fast and accurate
//! - Local recognition: faster-whisper (following Buzz's approach, run as a sidecar process, model downloaded on demand)
//!
//! Exports SRT / VTT / TXT; can optionally translate through an OpenAI-compatible endpoint (local Ollama or remote);
//! burning is in `ffmpeg::burn_subtitles`. Recognized text is written back to the library and joins full-text search.

use crate::queue::Core;
use crate::tools::Tool;
use crate::tr;
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tokio::io::{AsyncBufReadExt, BufReader};

pub const WHISPER_SCRIPT: &str = include_str!("../../../scripts/nexusvl_whisper.py");

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Try platform subtitles first, fall back to local recognition
    #[default]
    Auto,
    Platform,
    Whisper,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(default)]
pub struct SubOpts {
    pub source: Source,
    /// Language code, like zh / en; None means automatic
    pub language: Option<String>,
    /// srt / vtt / txt
    pub format: String,
    /// Translate into which language (needs an “AI model” set in Settings)
    pub translate_to: Option<String>,
    pub model: Option<String>,
}

impl Default for SubOpts {
    fn default() -> Self {
        SubOpts { source: Source::Auto, language: None, format: "srt".into(), translate_to: None, model: None }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cue {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SubResult {
    pub path: PathBuf,
    pub source: &'static str,
    pub language: Option<String>,
    pub cues: usize,
    /// The subtitle content itself (used for burning, whatever the export format)
    #[serde(skip)]
    pub list: Vec<Cue>,
}

/// One subtitle downloadable on a site.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Track {
    /// yt-dlp's language code, like en, zh-Hans, en-orig
    pub code: String,
    /// The name shown in the interface, like English, Chinese (Simplified)
    pub name: String,
    /// A subtitle generated automatically by the site
    pub auto: bool,
}

/// Bilibili AI subtitles: yt-dlp's Bilibili extractor copies Bilibili's language codes `ai-zh`, `ai-en` verbatim and puts them under manual subtitles (`subtitles`)
pub fn is_ai_code(code: &str) -> bool {
    code.len() > 3 && code[..3].eq_ignore_ascii_case("ai-")
}

/// The language of a subtitle code (without region or script): `zh-Hans` → `zh`, `en-orig` → `en`, Bilibili AI subtitles `ai-zh` → `zh` (this used to come out as `ai`, breaking sorting and language choice)
pub fn lang_base(code: &str) -> String {
    let c = if is_ai_code(code) { &code[3..] } else { code };
    c.split(['-', '_']).next().unwrap_or(c).to_ascii_lowercase()
}

/// Read the subtitle list from yt-dlp `-J` info. Manual subtitles are all listed; automatic ones only the original language
/// (YouTube machine-translates automatic captions into hundreds of languages, and those aren't listed). Bilibili's AI subtitles (`ai-zh`) count as automatic: when the same language has a manual CC subtitle, the manual one comes first
pub fn tracks_from_info(v: &serde_json::Value) -> Vec<Track> {
    let skip = |k: &str| matches!(k, "live_chat" | "danmaku" | "rechat" | "comments");
    let name_of = |k: &str, e: &serde_json::Value| {
        e.as_array()
            .and_then(|a| a.iter().find_map(|x| x.get("name").and_then(serde_json::Value::as_str)))
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| k.to_string())
    };
    let mut out: Vec<Track> = vec![];
    if let Some(m) = v.get("subtitles").and_then(serde_json::Value::as_object) {
        for (k, e) in m {
            if skip(k) {
                continue;
            }
            // Bilibili AI subtitles have no name (yt-dlp gives only the code): the name uses the code with ai- stripped, and the interface adds “auto-generated” based on auto
            let ai = is_ai_code(k);
            let name = name_of(k, e);
            let name = if ai && name == *k { k[3..].to_string() } else { name };
            out.push(Track { code: k.clone(), name, auto: ai });
        }
    }
    let base = |c: &str| lang_base(c);
    if let Some(m) = v.get("automatic_captions").and_then(serde_json::Value::as_object) {
        let orig: Vec<&String> = m.keys().filter(|k| k.ends_with("-orig")).collect();
        let keys: Vec<&String> = if !orig.is_empty() {
            orig
        } else if m.len() <= 6 {
            m.keys().collect()
        } else {
            vec![]
        };
        for k in keys {
            if skip(k) || out.iter().any(|t| !t.auto && base(&t.code) == base(k)) {
                continue;
            }
            let n = name_of(k, &m[k]);
            let n = n.trim_end_matches(" (Original)").trim_end_matches("（原始）").to_string();
            // The name doesn't carry “(auto-generated)”: the interface adds that itself based on auto (following the interface language)
            out.push(Track { code: k.clone(), name: n, auto: true });
        }
    }
    out.sort_by(|a, b| (a.auto, &a.code).cmp(&(b.auto, &b.code)));
    out
}

/// Ask yt-dlp which subtitles this web page has (without downloading the video).
pub async fn tracks(core: &Core, url: &str) -> Result<Vec<Track>> {
    if !url.starts_with("http") {
        return Ok(vec![]);
    }
    let mut c = core.toolbox().command(Tool::YtDlp)?;
    c.args(["-J", "--skip-download", "--no-playlist", "--no-warnings"]).arg(url);
    let out = tokio::time::timeout(std::time::Duration::from_secs(90), crate::tools::run_ok(c)).await.map_err(|_| anyhow!(tr!("Reading the site info timed out")))??;
    let v: serde_json::Value = serde_json::from_slice(&out).context(tr!("Couldn't parse the site info"))?;
    Ok(tracks_from_info(&v))
}

/// Whether the local recognition component (faster-whisper) is installed.
pub async fn whisper_available(tools: &crate::tools::Toolbox) -> bool {
    match tools.command(Tool::Python) {
        Ok(mut c) => crate::tools::output(c.args(["-c", "import faster_whisper"])).await.map(|o| o.status.success()).unwrap_or(false),
        Err(_) => false,
    }
}

/// Burn subtitles into the picture. Whatever is exported — SRT, VTT or TXT — a temporary SRT is written for ffmpeg first.
pub async fn burn(core: &Core, video: &Path, cues: &[Cue], on: impl FnMut(f64)) -> Result<PathBuf> {
    if cues.is_empty() {
        bail!(tr!("There are no subtitles to burn into the video"));
    }
    tokio::fs::create_dir_all(&core.paths.work).await?;
    crate::tasks::sweep_scratch(&core.paths.work);
    let tmp = core.paths.work.join(format!("burn-{}.srt", crate::util::now_ms()));
    // Deleted on success, error and cancellation
    let _tmp = crate::tasks::Scratch::new(&tmp);
    tokio::fs::write(&tmp, to_srt(cues)).await?;
    crate::ffmpeg::burn_subtitles(&core.toolbox(), video, &tmp, on).await
}

fn ts(t: f64, sep: char) -> String {
    let ms = (t.max(0.0) * 1000.0).round() as u64;
    format!("{:02}:{:02}:{:02}{sep}{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

pub fn to_srt(c: &[Cue]) -> String {
    c.iter().enumerate().map(|(i, c)| format!("{}\n{} --> {}\n{}\n\n", i + 1, ts(c.start, ','), ts(c.end, ','), c.text)).collect()
}

pub fn to_vtt(c: &[Cue]) -> String {
    let mut s = String::from("WEBVTT\n\n");
    for c in c {
        s.push_str(&format!("{} --> {}\n{}\n\n", ts(c.start, '.'), ts(c.end, '.'), c.text));
    }
    s
}

pub fn to_txt(c: &[Cue]) -> String {
    c.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join("\n")
}

fn parse_ts(s: &str) -> Option<f64> {
    let s = s.trim().replace(',', ".");
    let parts: Vec<&str> = s.split(':').collect();
    let (h, m, sec) = match parts.len() {
        3 => (parts[0].parse::<f64>().ok()?, parts[1].parse::<f64>().ok()?, parts[2].parse::<f64>().ok()?),
        2 => (0.0, parts[0].parse::<f64>().ok()?, parts[1].parse::<f64>().ok()?),
        _ => return None,
    };
    Some(h * 3600.0 + m * 60.0 + sec)
}

/// Read SRT or VTT.
pub fn parse(text: &str) -> Vec<Cue> {
    let mut out = vec![];
    let norm = text.replace("\r\n", "\n");
    for block in norm.split("\n\n") {
        let lines: Vec<&str> = block.lines().filter(|l| !l.trim().is_empty()).collect();
        let Some(k) = lines.iter().position(|l| l.contains("-->")) else { continue };
        let (a, b) = lines[k].split_once("-->").unwrap();
        let b = b.split_whitespace().next().unwrap_or("");
        let (Some(start), Some(end)) = (parse_ts(a), parse_ts(b)) else { continue };
        let text = lines[k + 1..].iter().map(|l| strip_tags(l)).collect::<Vec<_>>().join("\n");
        if text.trim().is_empty() {
            continue;
        }
        // YouTube automatic captions scroll word by word and repeat, so drop ones identical to the previous
        if out.last().map(|c: &Cue| c.text == text).unwrap_or(false) {
            out.last_mut().unwrap().end = end;
            continue;
        }
        out.push(Cue { start, end, text });
    }
    out
}

fn strip_tags(s: &str) -> String {
    let mut o = String::new();
    let mut depth = 0;
    for c in s.chars() {
        match c {
            '<' => depth += 1,
            '>' if depth > 0 => depth -= 1,
            c if depth == 0 => o.push(c),
            _ => {}
        }
    }
    o.trim().to_string()
}

pub fn render(c: &[Cue], fmt: &str) -> Result<(String, &'static str)> {
    Ok(match fmt.to_ascii_lowercase().as_str() {
        "srt" => (to_srt(c), "srt"),
        "vtt" => (to_vtt(c), "vtt"),
        "txt" => (to_txt(c), "txt"),
        f => bail!(tr!("Unsupported subtitle format {format}", format = f)),
    })
}

/// Platform subtitles. Returns (subtitles, language).
/// Read the subtitle list first and download only the one wanted: it used to ask for `zh.*,en.*,ja.*` at once, and YouTube downloaded dozens of machine-translated languages together, often getting blocked with 429 (measured 2026-11-28).
/// `lang`: the full code chosen from the subtitle list (en-orig, zh-Hans) downloads that one directly; a short code (zh, en) picks the one where man-made subtitles come first in that language;
/// when not given, manual subtitles first, then the interface language, and with no manual subtitles the auto caption of the video's original language.
pub async fn platform(core: &Core, url: &str, lang: Option<&str>, work: &Path) -> Result<(Vec<Cue>, String)> {
    if url.is_empty() {
        bail!(tr!("This item has no source link, so site subtitles can't be downloaded"));
    }
    let code = match lang {
        Some(l) if l.len() > 3 => l.to_string(),
        _ => {
            let list = tracks(core, url).await?;
            pick_track(&list, lang, crate::i18n::current().code()).map(|t| t.code.clone()).ok_or_else(|| anyhow!(tr!("This video has no subtitles on the site")))?
        }
    };
    let text = fetch_one(core, url, &code, work, None).await?;
    let cues = parse(&text);
    if cues.is_empty() {
        bail!(tr!("The site subtitles are empty"));
    }
    Ok((cues, code))
}

/// Pick one from the subtitle list: if `want` gives a short code (zh, en), only look at that language; if not, look at the interface language `ui` first. Manual subtitles come before automatic ones (the list is already in that order).
/// The language is taken via `lang_base` (Bilibili AI subtitles' ai-zh counts as zh)
pub fn pick_track<'a>(list: &'a [Track], want: Option<&str>, ui: &str) -> Option<&'a Track> {
    let base = |c: &str| lang_base(c);
    match want {
        Some(w) => list.iter().find(|t| base(&t.code) == base(w)),
        // Manual interface language → manual other language → auto-generated interface language (when Bilibili has two AI subtitles, ai-zh and ai-en) → the first one
        None => list
            .iter()
            .find(|t| !t.auto && base(&t.code) == base(ui))
            .or_else(|| list.iter().find(|t| !t.auto))
            .or_else(|| list.iter().find(|t| base(&t.code) == base(ui)))
            .or_else(|| list.first()),
    }
}

/// Download just this one subtitle from the site (`code` is the full code from the subtitle list) and return the subtitle file's content. The downloaded file goes in `work`, deleted on success, error and cancellation.
/// On a 429 (too many requests) wait 3 seconds, then 8, and retry once each. `auth`: the sign-in state brought by the browser extension (Bilibili CC and AI subtitles need sign-in)
async fn fetch_one(core: &Core, url: &str, code: &str, work: &Path, auth: Option<&crate::login::Auth>) -> Result<String> {
    // The subtitle code is used as a yt-dlp argument (which it matches by regex): only letters, digits, - and _ are accepted
    if code.is_empty() || !code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        bail!(tr!("Unrecognized subtitle language {code}", code = code));
    }
    tokio::fs::create_dir_all(work).await?;
    let _work = crate::tasks::Scratch::new(work);
    let mut last = String::new();
    for wait in [0u64, 3, 8] {
        if wait > 0 {
            tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
        }
        let mut c = core.toolbox().command(Tool::YtDlp)?;
        // The temporary cookies file must live until yt-dlp exits
        let (extra, _cookies) = match auth {
            Some(a) if !a.is_empty() => a.ytdlp()?,
            _ => (vec![], None),
        };
        c.args(&extra)
            .args(["--skip-download", "--write-subs", "--write-auto-subs", "--no-playlist", "--sub-format", "vtt/srt/best", "--sub-langs", code, "-P"])
            .arg(work)
            .args(["-o", "sub.%(ext)s"])
            .arg(url);
        let out = crate::tools::output(&mut c).await.context(tr!("Couldn't download the site subtitles"))?;
        let mut rd = tokio::fs::read_dir(work).await?;
        while let Some(e) = rd.next_entry().await? {
            let n = e.file_name().to_string_lossy().to_string();
            if n.starts_with("sub.") && (n.ends_with(".vtt") || n.ends_with(".srt")) && e.metadata().await.map(|m| m.len() > 0).unwrap_or(false) {
                return Ok(tokio::fs::read_to_string(e.path()).await?);
            }
        }
        let err = String::from_utf8_lossy(&out.stderr).to_string();
        // yt-dlp only prints one WARNING line on a 429 and still exits normally, just without a subtitle file
        if !err.contains("HTTP Error 429") {
            if !out.status.success() {
                return Err(anyhow::Error::new(crate::errors::classify(&err, url)));
            }
            bail!(tr!("This video doesn't have that subtitle on the site"));
        }
        last = err;
    }
    tracing::info!("Subtitles kept getting blocked with 429: {}", last.lines().last().unwrap_or(""));
    bail!(tr!("The site is temporarily blocking subtitle downloads (too many requests). Try again in a moment"))
}

/// The target language when translating subtitles: the interface language's name (same as the desktop app's “Translate to”; these are English names for the model)
pub fn translate_target() -> &'static str {
    crate::llm::lang_name(crate::i18n::current())
}

/// One entry in the browser extension menu's “Subtitles” section: download only this one subtitle from the site by URL (not the video) and save it as SRT.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct UrlSubs {
    pub url: String,
    /// The full code from the subtitle list (en, zh-Hans, en-orig)
    pub code: String,
    /// Video title (used for the file name)
    pub title: Option<String>,
    /// Translate into the interface language after downloading (needs an “AI model” set in Settings)
    pub translate: bool,
    /// Sign-in state brought by the extension (used only this once, not written into the job record)
    pub cookies: Vec<crate::login::Cookie>,
    pub user_agent: Option<String>,
}

/// Download one subtitle by URL. When this video is already in the library: the SRT goes next to the video file and the text is written into that item (findable by full-text search);
/// when not, it goes to the save location (the one in Settings, “Movies › NexusVL” by default), named “video title.language.srt”.
/// Returns `{path, file, lang, cues, text, assetId}`; `text` is the plain transcript (for the extension's “Copy text”, at most 200,000 characters).
/// `on(progress, what's happening now)`: the wording is for people, shown on the desktop app's download page line and the extension card (the interface used to guess from progress, “downloaded the original, 30%”, and near the end flashed “Translating subtitles…” when not translating)
pub async fn from_url(core: &Core, o: UrlSubs, on: impl Fn(f64, &str)) -> Result<serde_json::Value> {
    if !o.url.starts_with("http") {
        bail!(tr!("The link is incomplete"));
    }
    crate::tasks::sweep_scratch(&core.paths.work);
    let work = core.paths.work.join(format!("subs-url-{}", crate::util::now_ms()));
    on(0.05, &tr!("Downloading subtitles…"));
    // YouTube gets no sign-in state first; after the site says it needs sign-in or verification, send it and read once more (the same rule as when downloading); other sites get it right away
    let auth = if o.cookies.is_empty() { None } else { Some(crate::login::extension_auth(o.cookies.clone(), o.user_agent.clone(), &core.toolbox(), crate::login::auth_dir(&core.paths)).await) };
    let yt = crate::login::is_youtube(&o.url);
    let text = match fetch_one(core, &o.url, &o.code, &work, if yt { None } else { auth.as_ref() }).await {
        Err(e) if yt && auth.is_some() && crate::errors::failure_in(&e).is_some_and(|f| matches!(f.code, crate::errors::ErrorCode::NeedLogin | crate::errors::ErrorCode::NeedVerify)) => fetch_one(core, &o.url, &o.code, &work, auth.as_ref()).await?,
        r => r?,
    };
    let mut cues = parse(&text);
    if cues.is_empty() {
        bail!(tr!("The site subtitles are empty"));
    }
    let mut lang = o.code.clone();
    if o.translate {
        on(0.3, &tr!("Translating subtitles…"));
        cues = translate(core, &cues, translate_target()).await?;
        lang = crate::i18n::current().code().to_string();
    }
    on(0.95, &tr!("Saving subtitles…"));
    let asset = core.lib.find_by_url(&o.url, true)?.filter(|a| a.kind == "video" && a.path.exists());
    let (dir, stem) = match &asset {
        Some(a) => (a.path.parent().map(Path::to_path_buf).unwrap_or_default(), a.path.file_stem().unwrap_or_default().to_string_lossy().to_string()),
        None => {
            let s = core.settings();
            let dir = Some(PathBuf::from(&s.save_dir)).filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| core.paths.movies.clone());
            let title = o.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| tr!("Subtitles"));
            (dir, crate::util::safe_name(&title))
        }
    };
    tokio::fs::create_dir_all(&dir).await?;
    let (body, _) = render(&cues, "srt")?;
    // File name “title.language.srt”: the title has been byte-truncated (safe_name), and the video file's name may also be long, so after appending the suffix the whole name is truncated again (a single file name is at most 255 bytes on Linux)
    let lang_part = crate::util::safe_name(&lang);
    let out = crate::util::unique_path(dir.join(crate::util::fit_name(&stem, &format!(".{}.srt", crate::util::cut_bytes(&lang_part, 32)))));
    tokio::fs::write(&out, body).await?;
    let txt = to_txt(&cues);
    if let Some(a) = &asset {
        core.lib.set_transcript(a.id, &txt)?;
        core.emit(crate::model::Event::Library);
    }
    let short: String = txt.chars().take(200_000).collect();
    Ok(serde_json::json!({
        "path": out,
        "file": out.file_name().map(|n| n.to_string_lossy().to_string()),
        "lang": lang,
        "cues": cues.len(),
        "text": short,
        "assetId": asset.map(|a| a.id),
    }))
}

/// Local recognition.
pub async fn whisper(core: &Core, media: &Path, lang: Option<&str>, model: &str, mut on: impl FnMut(f64)) -> Result<(Vec<Cue>, String)> {
    // The model isn't downloaded yet: download it first with progress (the first 40%), otherwise recognition sits at 0% for several minutes
    let split = if core.whisper_model_ready(model) { 0.0 } else { 0.4 };
    if split > 0.0 {
        core.download_whisper_model(model, |d, t| on(split * (d / t).min(1.0))).await?;
    }
    let mut on = move |x: f64| on(split + (1.0 - split) * x);
    let tools = core.toolbox();
    let work = core.paths.work.join(format!("whisper-{}", crate::util::now_ms()));
    tokio::fs::create_dir_all(&work).await?;
    // The extracted audio (hundreds of MB for long videos): deleted on success, error and cancellation
    let _work = crate::tasks::Scratch::new(&work);
    let wav = work.join("audio.wav");
    crate::ffmpeg::to_wav16k(&tools, media, &wav).await?;
    let script = core.paths.data.join("nexusvl_whisper.py");
    if tokio::fs::read_to_string(&script).await.ok().as_deref() != Some(WHISPER_SCRIPT) {
        tokio::fs::write(&script, WHISPER_SCRIPT).await?;
    }
    let mut c = tools.command(Tool::Python)?;
    c.arg(&script).arg(&wav).args(["--model", model, "--models-dir"]).arg(core.paths.data.join("models"));
    if let Some(l) = lang {
        c.args(["--language", l]);
    }
    c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    // tools::spawn: on cancellation or timeout (the whole future is dropped) Python and the subprocesses it started end together, not left running recognition in the background
    let mut child = crate::tools::spawn(&mut c).context(tr!("Couldn't start speech recognition"))?;
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let mut cues = vec![];
    let mut language = lang.unwrap_or("").to_string();
    let mut err: Option<String> = None;
    while let Some(l) = lines.next_line().await? {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&l) else { continue };
        match v["type"].as_str() {
            Some("segment") => cues.push(Cue { start: v["start"].as_f64().unwrap_or(0.0), end: v["end"].as_f64().unwrap_or(0.0), text: v["text"].as_str().unwrap_or("").to_string() }),
            Some("progress") => on(v["value"].as_f64().unwrap_or(0.0)),
            Some("done") => language = v["language"].as_str().unwrap_or("").to_string(),
            Some("error") => err = Some(v["message"].as_str().map(str::to_string).unwrap_or_else(|| tr!("Speech recognition failed"))),
            _ => {}
        }
    }
    let st = child.wait().await?;
    if let Some(e) = err {
        bail!(e);
    }
    if !st.success() {
        bail!(tr!("Speech recognition didn't finish"));
    }
    on(1.0);
    Ok((cues, language))
}

/// Translate batch by batch with the “AI model” from Settings (an OpenAI-compatible endpoint, llm.rs), keeping the timeline unchanged.
pub async fn translate(core: &Core, cues: &[Cue], to: &str) -> Result<Vec<Cue>> {
    let s = core.settings();
    if s.llm_base_url.trim().is_empty() {
        bail!(tr!("No AI model set up yet. Add an OpenAI-compatible address in Settings (a local Ollama works too)"));
    }
    if s.llm_model.trim().is_empty() {
        bail!(tr!("No AI model name yet. Add it in Settings (for example deepseek-flash or qwen2.5)"));
    }
    let llm = crate::llm::Llm::from_settings(&s).expect("both address and model are set");
    translate_with(&core.http(), &llm, cues, to).await
}

pub use crate::llm::Llm;

/// At most how many per batch. Too many and the model easily drops lines; too few and there are many requests.
const BATCH: usize = 40;

/// Parse the model's “number<TAB>translation”. Tolerates “1. translation”, “1: translation”, “[1] translation” and code-fence wrapping.
pub fn parse_numbered(text: &str) -> std::collections::HashMap<usize, String> {
    let re = regex::Regex::new(r"^\s*\[?(\d+)\]?\s*(?:\t|[.:：、)）]\s*|\s+)(.*)$").unwrap();
    let mut map = std::collections::HashMap::new();
    for l in text.lines() {
        if l.trim_start().starts_with("```") {
            continue;
        }
        if let Some(c) = re.captures(l) {
            let t = c[2].trim();
            if let (Ok(n), false) = (c[1].parse::<usize>(), t.is_empty()) {
                map.entry(n).or_insert_with(|| t.to_string());
            }
        }
    }
    map
}

pub async fn translate_with(http: &reqwest::Client, llm: &Llm, cues: &[Cue], to: &str) -> Result<Vec<Cue>> {
    let mut out = Vec::with_capacity(cues.len());
    for chunk in cues.chunks(BATCH) {
        let numbered: String = chunk.iter().enumerate().map(|(i, c)| format!("{}\t{}\n", i + 1, c.text.replace('\n', " "))).collect();
        // The prompt shown to the model: English only, not following the interface language (docs/I18N.md section 1)
        let system = format!("You are a subtitle translator. Translate each subtitle line the user sends into {to}. Each line is in the form \"number<TAB>original text\". Reply in the same form, \"number<TAB>translation\", keeping the numbers and the number of lines unchanged. Don't merge or split lines, and don't output anything else.");
        let r = crate::llm::chat(http, llm, &crate::llm::Chat::new(system, vec![crate::llm::Part::Text(numbered)])).await?;
        let map = parse_numbered(&r.text);
        for (i, c) in chunk.iter().enumerate() {
            out.push(Cue { start: c.start, end: c.end, text: map.get(&(i + 1)).cloned().unwrap_or_else(|| c.text.clone()) });
        }
    }
    Ok(out)
}

/// The full flow: fetch subtitles → optional translation → write files → write back to the library.
pub async fn run(core: &Core, asset_id: i64, url: &str, media: &Path, o: &SubOpts, mut on: impl FnMut(f64)) -> Result<SubResult> {
    crate::tasks::sweep_scratch(&core.paths.work);
    let work = core.paths.work.join(format!("subs-{asset_id}-{}", crate::util::now_ms()));
    let model = o.model.clone().unwrap_or_else(|| core.settings().whisper_model);
    let (cues, lang, source) = match o.source {
        Source::Platform => {
            let (c, l) = platform(core, url, o.language.as_deref(), &work).await?;
            (c, l, "platform")
        }
        Source::Whisper => {
            let (c, l) = whisper(core, media, o.language.as_deref(), &model, &mut on).await?;
            (c, l, "faster-whisper")
        }
        Source::Auto => match platform(core, url, o.language.as_deref(), &work).await {
            Ok((c, l)) => (c, l, "platform"),
            Err(_) => {
                let (c, l) = whisper(core, media, o.language.as_deref(), &model, &mut on).await?;
                (c, l, "faster-whisper")
            }
        },
    };
    let cues = match &o.translate_to {
        Some(to) => translate(core, &cues, to).await?,
        None => cues,
    };
    let (body, ext) = render(&cues, &o.format)?;
    // The language code comes from the AI assistant's arguments and recognition results: used as part of a file name, so clean it first (no / or \ etc., lest it write into another directory)
    let suffix = match &o.translate_to {
        Some(t) => format!(".{}", crate::util::cut_bytes(&crate::util::safe_name(t), 32)),
        None if !lang.is_empty() => format!(".{}", crate::util::cut_bytes(&crate::util::safe_name(&lang), 32)),
        None => String::new(),
    };
    let stem = media.file_stem().unwrap_or_default().to_string_lossy().to_string();
    let out = crate::util::unique_path(media.with_file_name(crate::util::fit_name(&stem, &format!("{suffix}.{ext}"))));
    tokio::fs::write(&out, body).await?;
    core.lib.set_transcript(asset_id, &to_txt(&cues))?;
    core.emit(crate::model::Event::Library);
    Ok(SubResult { path: out, source, language: Some(lang).filter(|l| !l.is_empty()), cues: cues.len(), list: cues })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Integration item 3: cancelling speech recognition halfway must end Python and the subprocesses it started (faster-whisper's worker processes), and delete the extracted audio
    #[tokio::test]
    async fn cancel_whisper_kills_python() {
        use crate::tools::testkit;
        let dir = tempfile::tempdir().unwrap();
        let paths = crate::config::Paths::portable(&dir.path().join("home"));
        paths.ensure().unwrap();
        // Fake ffmpeg: writes out the output file (the last argument); fake Python: starts a subprocess, reports one progress tick, then waits forever
        let ff = testkit::fake(dir.path(), "ffmpeg", "for a; do last=\"$a\"; done\nprintf RIFF > \"$last\"", "[IO.File]::WriteAllText($args[-1], 'RIFF')");
        let pidf = dir.path().join("py.pid");
        let py = testkit::fake(
            dir.path(),
            "python3",
            &format!("echo '{{\"type\":\"progress\",\"value\":0.1}}'\n{}", testkit::sh_wait_child(&pidf)),
            &format!("[Console]::Out.WriteLine('{{\"type\":\"progress\",\"value\":0.1}}')\n[Console]::Out.Flush()\n{}", testkit::ps_wait_child(&pidf)),
        );
        let snap = paths.data.join("models/models--Systran--faster-whisper-small/snapshots/x");
        std::fs::create_dir_all(&snap).unwrap();
        std::fs::write(snap.join("model.bin"), b"x").unwrap();
        let media = dir.path().join("a.mp4");
        std::fs::write(&media, b"x").unwrap();
        let core = Core::open(crate::queue::Options { paths: paths.clone(), sidecar_dir: None, restore: false }).await.unwrap();
        core.patch_settings(&serde_json::json!({"ffmpegPath": ff.display().to_string(), "pythonPath": py.display().to_string()})).unwrap();
        let id = core.new_task_id();
        let c2 = core.clone();
        let task = tokio::spawn(async move {
            let c3 = c2.clone();
            c2.run_task_as(id, "subtitle", "test".into(), None, |rep| async move { whisper(&c3, &media, None, "small", |p| rep.pct(p)).await.map(|_| serde_json::json!({})) }).await
        });
        let pids = testkit::read_pids(&pidf).await;
        assert!(std::fs::read_dir(&paths.work).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("whisper-")), "the extracted audio is in work/whisper-…");
        assert!(core.cancel_task(id));
        let r = task.await.unwrap();
        assert!(r.is_err(), "after cancellation the task reports CANCELLED");
        for p in pids {
            assert!(testkit::gone(p).await, "after cancellation Python or its subprocess ({p}) is still there");
        }
        assert!(!std::fs::read_dir(&paths.work).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("whisper-")), "the extracted audio must be deleted");
    }
    /// The extension menu's “Subtitles” entry: the task says itself what it's doing, and no-translate ones have no “Translating” (the interface used to guess from progress and flashed “Translating subtitles…” near the end; pre-release review item 8);
    /// a long CJK title plus “.language.srt” still fits (it used to be 360 bytes, over the 255-byte single-file-name limit on both Linux and macOS; item 3)
    #[tokio::test]
    async fn url_subs_say_what_they_do() {
        use crate::tools::testkit;
        use std::sync::{Arc, Mutex};
        let dir = tempfile::tempdir().unwrap();
        let paths = crate::config::Paths::portable(&dir.path().join("home"));
        paths.ensure().unwrap();
        let out = dir.path().join("out");
        // Fake yt-dlp: writes one subtitle into the folder given by -P
        let yt = testkit::fake(
            dir.path(),
            "yt-dlp",
            "for a; do case \"$a\" in --list-impersonate-targets) exit 0;; esac; done\nprev=\"\"; for a; do if [ \"$prev\" = \"-P\" ]; then d=\"$a\"; fi; prev=\"$a\"; done\nprintf 'WEBVTT\\n\\n00:00:01.000 --> 00:00:02.000\\nhello\\n' > \"$d/sub.en.vtt\"",
            "if ($args -contains '--list-impersonate-targets') { exit 0 }\n$i = [Array]::IndexOf($args, '-P')\n[IO.File]::WriteAllText((Join-Path $args[$i + 1] 'sub.en.vtt'), \"WEBVTT`n`n00:00:01.000 --> 00:00:02.000`nhello`n\")",
        );
        let core = Core::open(crate::queue::Options { paths, sidecar_dir: None, restore: false }).await.unwrap();
        core.patch_settings(&serde_json::json!({"ytdlpPath": yt.display().to_string(), "proxyMode": "none", "saveDir": out.display().to_string()})).unwrap();
        let title = "中".repeat(130);
        let run = |translate: bool| {
            let core = core.clone();
            let title = title.clone();
            async move {
                let notes = Arc::new(Mutex::new(Vec::<String>::new()));
                let n2 = notes.clone();
                let o = UrlSubs { url: "https://example.com/v/1".into(), code: "en".into(), title: Some(title), translate, ..Default::default() };
                let r = from_url(&core, o, move |_, n| {
                    let mut v = n2.lock().unwrap();
                    if v.last().map(String::as_str) != Some(n) {
                        v.push(n.to_string());
                    }
                })
                .await;
                let v = notes.lock().unwrap().clone();
                (r, v)
            }
        };
        let (r, notes) = run(false).await;
        let r = r.unwrap();
        assert_eq!(notes, vec!["Downloading subtitles…", "Saving subtitles…"]);
        let file = r["file"].as_str().unwrap().to_string();
        assert!(file.ends_with(".en.srt") && file.len() <= 255 && file.starts_with("中中中"), "{file}: {} bytes", file.len());
        assert!(out.join(&file).is_file());
        // Translation: download, then translate, then save (the fake AI model translates every line to “Hello”)
        let (url, _) = crate::llm::testkit::serve(Arc::new(|_: &serde_json::Value| (200, "1\tHello".to_string()))).await;
        core.patch_settings(&serde_json::json!({"llmBaseUrl": url, "llmModel": "m"})).unwrap();
        let (r, notes) = run(true).await;
        assert_eq!(notes, vec!["Downloading subtitles…", "Translating subtitles…", "Saving subtitles…"]);
        assert_eq!(r.unwrap()["text"], "Hello");
    }
    /// Which one the library's “Generate subtitles” picks when no language is given: manual subtitles and the interface language first; a short code only looks at that language
    #[test]
    fn pick() {
        let t = |code: &str, auto: bool| Track { code: code.into(), name: code.into(), auto };
        let list = vec![t("en", false), t("zh-Hans", false), t("ja-orig", true)];
        assert_eq!(pick_track(&list, None, "zh-CN").unwrap().code, "zh-Hans");
        assert_eq!(pick_track(&list, None, "ko").unwrap().code, "en");
        assert_eq!(pick_track(&list, Some("ja"), "zh-CN").unwrap().code, "ja-orig");
        assert!(pick_track(&list, Some("fr"), "zh-CN").is_none());
        let auto = vec![t("ko-orig", true)];
        assert_eq!(pick_track(&auto, None, "zh-CN").unwrap().code, "ko-orig");
        assert!(pick_track(&[], None, "en").is_none());
    }

    #[test]
    fn roundtrip() {
        let c = vec![Cue { start: 107.0, end: 110.5, text: "What brings you to the land of the gatekeepers?".into() }, Cue { start: 3723.25, end: 3724.0, text: "A dragon.".into() }];
        let srt = to_srt(&c);
        assert!(srt.contains("00:01:47,000 --> 00:01:50,500"));
        assert!(srt.contains("01:02:03,250"));
        assert_eq!(parse(&srt), c);
        let vtt = to_vtt(&c);
        assert!(vtt.starts_with("WEBVTT"));
        assert_eq!(parse(&vtt), c);
        assert_eq!(to_txt(&c), "What brings you to the land of the gatekeepers?\nA dragon.");
    }
    #[test]
    fn youtube_auto() {
        let v = "WEBVTT\nKind: captions\n\n00:00:01.000 --> 00:00:02.000 align:start position:0%\nhello<00:00:01.500><c> world</c>\n\n00:00:02.000 --> 00:00:03.000\nhello world\n\n";
        let c = parse(v);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].text, "hello world");
        assert_eq!(c[0].end, 3.0);
    }
    #[test]
    fn site_tracks() {
        let v = serde_json::json!({
            "subtitles": {"en": [{"ext": "vtt", "name": "English"}], "de": [{"ext": "vtt", "name": "Deutsch"}], "live_chat": [{}]},
            "automatic_captions": {"en-orig": [{"ext": "vtt", "name": "English (Original)"}], "fr": [{"name": "French"}], "ja": [{}], "ko": [{}], "es": [{}], "it": [{}], "pt": [{}]}
        });
        let t = tracks_from_info(&v);
        // Manual subtitles de, en; automatic ones list only the original language, and English already has a manual one, so it isn't listed again
        assert_eq!(t.iter().map(|x| x.code.as_str()).collect::<Vec<_>>(), vec!["de", "en"]);
        assert!(t.iter().all(|x| !x.auto));
        let v = serde_json::json!({"automatic_captions": {"zh-Hans-orig": [{"name": "Chinese (Simplified) (Original)"}], "en": [{}], "de": [{}], "fr": [{}], "ja": [{}], "ko": [{}], "es": [{}]}});
        let t = tracks_from_info(&v);
        assert_eq!(t, vec![Track { code: "zh-Hans-orig".into(), name: "Chinese (Simplified)".into(), auto: true }]);
        assert!(tracks_from_info(&serde_json::json!({"title": "x"})).is_empty());
    }
    /// Bilibili AI subtitles: yt-dlp's codes are ai-zh, ai-en (placed under manual subtitles, with no name), and the language came out as “ai”:
    /// the extension showed “ai (ZH)”, and sorting, “Translate to” and picking one were all wrong (pre-release review item 4). Now ai- is stripped before taking the language, and it counts as automatic
    #[test]
    fn bilibili_ai_tracks() {
        let v = serde_json::json!({"subtitles": {"danmaku": [{"ext": "xml"}], "ai-zh": [{"ext": "srt"}], "ai-en": [{"ext": "srt"}], "zh-CN": [{"ext": "srt"}]}});
        let t = tracks_from_info(&v);
        // Manual CC subtitles first, AI subtitles count as automatic with the name being the code minus ai- (the interface adds “auto-generated”), and danmaku isn't a subtitle
        assert_eq!(t, vec![
            Track { code: "zh-CN".into(), name: "zh-CN".into(), auto: false },
            Track { code: "ai-en".into(), name: "en".into(), auto: true },
            Track { code: "ai-zh".into(), name: "zh".into(), auto: true },
        ]);
        assert_eq!((lang_base("ai-zh"), lang_base("AI-en"), lang_base("zh-Hans"), lang_base("ai"), lang_base("en-orig")), ("zh".into(), "en".into(), "zh".into(), "ai".into(), "en".into()));
        // The interface is Chinese: pick the manual Chinese CC when there is one; with only AI subtitles pick ai-zh (it used to take the language as “ai” and pick the first one)
        assert_eq!(pick_track(&t, None, "zh-CN").unwrap().code, "zh-CN");
        let ai = tracks_from_info(&serde_json::json!({"subtitles": {"ai-en": [{}], "ai-zh": [{}]}}));
        assert_eq!(pick_track(&ai, None, "zh-CN").unwrap().code, "ai-zh", "the interface-language one comes first when all are automatic");
        assert_eq!(pick_track(&ai, None, "ko").unwrap().code, "ai-en", "take the first in list order when none matches the interface language");
        assert_eq!(pick_track(&ai, Some("zh"), "en").unwrap().code, "ai-zh");
        assert_eq!(pick_track(&ai, Some("en"), "zh-CN").unwrap().code, "ai-en");
    }
    #[test]
    fn numbered() {
        let m = parse_numbered("```\n1\tHello\n2. World\n3：Third line\n[4] Four\n5 Five\n6\t\n```");
        assert_eq!(m[&1], "Hello");
        assert_eq!(m[&2], "World");
        assert_eq!(m[&3], "Third line");
        assert_eq!(m[&4], "Four");
        assert_eq!(m[&5], "Five");
        assert!(!m.contains_key(&6));
    }
    #[test]
    fn endpoint() {
        let l = |u: &str| Llm { base_url: u.into(), model: "m".into(), api_key: String::new() }.endpoint();
        assert_eq!(l("https://api.openai.com/v1/"), "https://api.openai.com/v1/chat/completions");
        assert_eq!(l("http://x/v1/chat/completions"), "http://x/v1/chat/completions");
    }

    /// Start a fake OpenAI-compatible endpoint locally: replies “number<TAB>[tr]original” to “number<TAB>original”,
    /// checking batching, the auth header, the unchanged timeline, and that a dropped line keeps its original text.
    #[tokio::test]
    async fn translate_mock_server() {
        use axum::{extract::State, http::HeaderMap, routing::post, Json, Router};
        use std::sync::{Arc, Mutex};
        type Seen = Arc<Mutex<Vec<(Option<String>, String, usize)>>>;
        async fn chat(State(seen): State<Seen>, h: HeaderMap, Json(v): Json<serde_json::Value>) -> Json<serde_json::Value> {
            let user = v["messages"][1]["content"].as_str().unwrap_or("").to_string();
            let lines: Vec<&str> = user.lines().collect();
            seen.lock().unwrap().push((h.get("authorization").map(|x| x.to_str().unwrap().to_string()), v["model"].as_str().unwrap().to_string(), lines.len()));
            // Deliberately drop the line numbered 3
            let reply: String = lines.iter().filter_map(|l| l.split_once('\t')).filter(|(n, _)| *n != "3").map(|(n, t)| format!("{n}\t[tr]{t}\n")).collect();
            Json(serde_json::json!({"choices": [{"message": {"role": "assistant", "content": reply}}]}))
        }
        let seen: Seen = Default::default();
        let app = Router::new().route("/v1/chat/completions", post(chat)).with_state(seen.clone());
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
        let cues: Vec<Cue> = (0..45).map(|i| Cue { start: i as f64, end: i as f64 + 0.8, text: format!("line {i}\nsecond") }).collect();
        let llm = Llm { base_url: format!("http://127.0.0.1:{port}/v1"), model: "test-model".into(), api_key: "sk-test".into() };
        let out = translate_with(&reqwest::Client::new(), &llm, &cues, "English").await.unwrap();
        assert_eq!(out.len(), 45);
        assert_eq!(out[0].text, "[tr]line 0 second");
        assert_eq!((out[44].start, out[44].end), (44.0, 44.8));
        assert_eq!(out[44].text, "[tr]line 44 second");
        // A dropped line keeps its original text (line 3 of each batch)
        assert_eq!(out[2].text, "line 2\nsecond");
        assert_eq!(out[42].text, "line 42\nsecond");
        let seen = seen.lock().unwrap();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0], (Some("Bearer sk-test".into()), "test-model".into(), 40));
        assert_eq!(seen[1].2, 5);
        // Give a plain-language message when the service errors
        let bad = Llm { base_url: format!("http://127.0.0.1:{port}/nope"), model: "m".into(), api_key: String::new() };
        let e = translate_with(&reqwest::Client::new(), &bad, &cues[..1], "English").await.unwrap_err().to_string();
        assert!(e.contains("404"), "{e}");
    }
}
