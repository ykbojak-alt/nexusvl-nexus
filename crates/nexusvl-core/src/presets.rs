//! Preset workflows.
//!
//! Steps are stored as human-readable text ("Download best quality", "Convert to ProRes 422",
//! "Keep the first 30 seconds"), matching the design's step editor; this module parses them into
//! executable actions. The agent calls the same logic by name through `preset_run`.
//!
//! Stored steps are canonical English source strings (storage format). Chinese is no longer a
//! supported language, so steps written by the old Chinese versions are not migrated.
//! For display, [`step_label`] translates the canonical English into the current UI language;
//! see docs/I18N.md 2.4.

use crate::queue::Core;
use crate::model::AddRequest;
use crate::queue::JobHandle;
use crate::tr;
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Preset {
    pub name: String,
    pub steps: Vec<String>,
    /// The AI assistant can use it too
    #[serde(default = "yes")]
    pub agent: bool,
    /// Target for a "Move to… folder" step; if absent, inferred from the step text
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<PathBuf>,
}

fn yes() -> bool {
    true
}

/// Options in the design's step editor. Stored as canonical source strings (marked with tr_key! so they
/// enter the dictionary); displayed via [`step_label`].
pub const STEP_OPTIONS: &[&str] = &[
    crate::tr_key!("Download best quality"),
    crate::tr_key!("Download 1080p"),
    crate::tr_key!("Download audio only (MP3)"),
    crate::tr_key!("Remove watermark"),
    crate::tr_key!("Convert to MP4"),
    crate::tr_key!("Convert to ProRes 422"),
    crate::tr_key!("Convert to WebM"),
    crate::tr_key!("Download site subtitles"),
    crate::tr_key!("Speech to text"),
    crate::tr_key!("Keep the first 30 seconds"),
    crate::tr_key!("Remove audio"),
    crate::tr_key!("Move to a chosen folder"),
];

/// Whole steps used by the default presets but not in STEP_OPTIONS: displayed by looking up the whole sentence
const MORE_STEPS: &[&str] = &[crate::tr_key!("Export transcript"), crate::tr_key!("Save to the Documents folder"), crate::tr_key!("Move to the Final Cut Media folder")];

/// Folder names recognized in "Move to…" / "Save to…" (used by `target_dir` to find the real folder); displayed via translation
const DIR_NAMES: &[&str] = &[crate::tr_key!("the Documents folder"), crate::tr_key!("the Final Cut Media folder")];

/// Trim a stored step. Stored steps are canonical English source strings; Chinese is not a supported
/// language anymore, so there is no legacy mapping.
fn canonical_step(t: &str) -> String {
    t.trim().to_string()
}

/// A step -> human-readable text (used in task records), following the UI language. Display only; the
/// stored step is unchanged. Same rules and same English as the UI's stepLabel (pages/agent/model.ts):
/// - complete steps (STEP_OPTIONS, MORE_STEPS): look up the whole sentence
/// - parameterized steps: fill a template ("Download 1080p", "Convert to MP4", "Keep the first 30 seconds",
///   "Keep the first 2 minutes", "Move to {folder}", "Save to {folder}")
/// - unrecognized: return as is
pub fn step_label(s: &str) -> String {
    use crate::i18n::{decimal, dynamic};
    let t = canonical_step(s);
    if STEP_OPTIONS.contains(&t.as_str()) || MORE_STEPS.contains(&t.as_str()) {
        return dynamic(&t);
    }
    let q = t.strip_prefix("Download ").map(str::trim).filter(|q| !q.is_empty());
    if let Some(q) = q {
        return tr!("Download {quality}", quality = q);
    }
    let f = t.strip_prefix("Convert to ").map(str::trim).filter(|f| !f.is_empty());
    if let Some(f) = f {
        return tr!("Convert to {format}", format = f);
    }
    if let Some(rest) = t.strip_prefix("Keep the first ") {
        let (num, minutes) = match (rest.strip_suffix("minutes"), rest.strip_suffix("seconds")) {
            (Some(x), _) => (x.trim(), true),
            (_, Some(x)) => (x.trim(), false),
            _ => ("", false),
        };
        if !num.is_empty() && num.chars().all(|c| c.is_ascii_digit() || c == '.') {
            if let Ok(x) = num.parse::<f64>() {
                // Keep the original number of decimal places; the decimal point follows the language
                let n = decimal(x, num.split_once('.').map(|(_, f)| f.len()).unwrap_or(0));
                return if minutes { tr!("Keep the first {n} minutes", n = n) } else { tr!("Keep the first {n} seconds", n = n) };
            }
        }
        return s.to_string();
    }
    for (prefix, save) in [("Move to ", false), ("Save to ", true)] {
        if let Some(d) = t.strip_prefix(prefix).map(str::trim).filter(|d| !d.is_empty()) {
            let dir = if DIR_NAMES.contains(&d) { dynamic(d) } else { d.to_string() };
            return if save { tr!("Save to {dir}", dir = dir) } else { tr!("Move to {dir}", dir = dir) };
        }
    }
    s.to_string()
}

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Download { quality: Option<String>, audio: Option<String> },
    NoWatermark,
    Convert(String),
    PlatformSubs,
    Transcribe,
    ExportTranscript,
    TrimHead(f64),
    Mute,
    MoveTo(Option<String>),
    Unknown(String),
}

impl Step {
    /// Parse a stored step. Stored steps are canonical English source strings.
    pub fn parse(s: &str) -> Step {
        let t = canonical_step(s);
        // audio-only: English "Download audio only…"
        if t.starts_with("Download audio only") {
            let fmt = if t.contains("FLAC") { "FLAC" } else if t.contains("AAC") { "AAC" } else { "MP3" };
            return Step::Download { quality: None, audio: Some(fmt.into()) };
        }
        if let Some(q) = t.strip_prefix("Download ") {
            return Step::Download { quality: Some(q.trim().into()), audio: None };
        }
        if t == "Download best quality" || t == "Download" {
            return Step::Download { quality: None, audio: None };
        }
        if t.contains("watermark") || t.contains("Watermark") {
            return Step::NoWatermark;
        }
        if let Some(f) = t.strip_prefix("Convert to ") {
            return Step::Convert(f.trim().into());
        }
        if t.contains("site subtitles") || t.contains("Site subtitles") {
            return Step::PlatformSubs;
        }
        if t.contains("Speech to text") || t.contains("speech to text") {
            return Step::Transcribe;
        }
        if t.contains("Export transcript") || t.contains("export transcript") {
            return Step::ExportTranscript;
        }
        if let Some(rest) = t.strip_prefix("Keep the first ") {
            let n: String = rest.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
            let mul = if rest.contains("min") { 60.0 } else { 1.0 };
            return Step::TrimHead(n.parse::<f64>().unwrap_or(30.0) * mul);
        }
        if t.contains("Remove audio") || t.contains("remove audio") {
            return Step::Mute;
        }
        if let Some(name) = t.strip_prefix("Move to ").or_else(|| t.strip_prefix("Save to ")) {
            return Step::MoveTo(Some(name.trim().to_string()).filter(|s| s != "a chosen folder"));
        }
        Step::Unknown(t.into())
    }
}

impl Preset {
    /// Write the download-related steps into the download request.
    pub fn apply_download(&self, req: &mut AddRequest) {
        for s in &self.steps {
            if let Step::Download { quality, audio } = Step::parse(s) {
                if let Some(q) = quality {
                    req.quality = Some(q);
                }
                if let Some(a) = audio {
                    req.audio_only = true;
                    req.format = Some(a);
                }
            }
        }
    }

    pub fn target_dir(&self, label: Option<&str>) -> PathBuf {
        if let Some(d) = &self.dir {
            return d.clone();
        }
        let ud = directories::UserDirs::new();
        let home = ud.as_ref().map(|u| u.home_dir().to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
        let l = label.unwrap_or("");
        if l.contains("Documents") {
            return ud.as_ref().and_then(|u| u.document_dir().map(Path::to_path_buf)).unwrap_or_else(|| home.join("Documents")).join("NexusVL");
        }
        if l.contains("Final Cut") {
            // The folder name follows the UI language (English: Final Cut Media)
            return ud.as_ref().and_then(|u| u.video_dir().map(Path::to_path_buf)).unwrap_or_else(|| home.join("Movies")).join(tr!("Final Cut Media"));
        }
        let clean = l.trim_matches('"').replace(" folder", "");
        home.join(if clean.trim().is_empty() { "NexusVL" } else { clean.trim() })
    }
}

/// The three default presets. Names are generated in the current UI language (regenerated each time until
/// saved); steps are storage format, written in canonical English source.
pub fn defaults() -> Vec<Preset> {
    let p = |name: String, steps: &[&str], agent: bool| Preset { name, steps: steps.iter().map(|s| s.to_string()).collect(), agent, dir: None };
    vec![
        p(tr!("Douyin footage"), &["Download best quality", "Remove watermark", "Convert to ProRes 422", "Move to the Final Cut Media folder"], true),
        p(tr!("Podcast to text"), &["Download audio only (MP3)", "Speech to text", "Export transcript", "Save to the Documents folder"], true),
        p(tr!("Reference clip"), &["Download 1080p", "Keep the first 30 seconds", "Remove audio", "Convert to WebM"], false),
    ]
}

pub fn load(p: &Path) -> Vec<Preset> {
    std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(defaults)
}

pub fn save(p: &Path, v: &[Preset]) -> Result<()> {
    std::fs::write(p, serde_json::to_vec_pretty(v)?)?;
    Ok(())
}

/// Result of running one step (the UI's "trial run" shows these one by one).
#[derive(Debug, Clone, Serialize)]
pub struct StepResult {
    pub index: usize,
    pub step: String,
    /// run / ok / skip / err
    pub status: &'static str,
    /// Human-readable detail: reason for skipping, error message (follows the UI language)
    pub detail: String,
    /// Skipped because this step wasn't understood (task records judge by this flag, not by `detail`,
    /// whose text follows the UI language)
    #[serde(skip)]
    pub unknown: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<PathBuf>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct RunReport {
    pub steps: Vec<StepResult>,
    pub outputs: Vec<PathBuf>,
    /// The asset produced at the end (the new asset after convert/trim)
    #[serde(rename = "assetId")]
    pub asset_id: i64,
    /// Why a step failed, if one did; later steps are not run
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
}

/// Run a preset's post-download steps on an asset already in the library; returns the files produced.
pub async fn run_post(core: &Core, p: &Preset, asset_id: i64, h: Option<JobHandle>) -> Result<Vec<PathBuf>> {
    let n = p.steps.len().max(1);
    let r = run_steps(core, p, asset_id, false, |r| {
        let Some(h) = &h else { return };
        // Task record: steps are shown in the current language (the stored text is English source)
        let msg = match r.status {
            "run" => tr!("Preset step {index}: {step}", index = r.index + 1, step = step_label(&r.step)),
            "skip" if r.unknown => tr!("Skipped unrecognized step “{step}”", step = r.step),
            _ => return,
        };
        h.update(|j| {
            j.merge = r.index as f64 / n as f64 * 100.0;
            j.log(msg);
        });
    })
    .await;
    match r.failed {
        Some(e) => Err(anyhow!(e)),
        None => Ok(r.outputs),
    }
}

/// Run a preset step by step (download steps are skipped; the asset is already in the library),
/// calling `on` at the start and end of each step.
///
/// `trial` is the UI's "trial run": it runs on an asset the user already has, and for a "Move to…"
/// step whose target is the original file itself, it copies instead, leaving the original in place.
pub async fn run_steps(core: &Core, p: &Preset, asset_id: i64, trial: bool, mut on: impl FnMut(&StepResult)) -> RunReport {
    let mut rep = RunReport { asset_id, ..Default::default() };
    let mut cur_id = asset_id;
    let mut cur = match core.lib.get(asset_id) {
        Ok(Some(a)) if a.exists => a.path,
        Ok(Some(a)) => {
            rep.failed = Some(tr!("The file is no longer there: {path}", path = a.path.display()));
            PathBuf::new()
        }
        _ => {
            rep.failed = Some(tr!("Item not found"));
            PathBuf::new()
        }
    };
    let mut transcript: Option<PathBuf> = None;
    // Media steps (convert, trim, mute): intermediate results go in a temp dir and are not imported;
    // only the last step's result is placed next to the original, named "original name (preset name)"
    let last_media = p.steps.iter().rposition(|s| matches!(Step::parse(s), Step::Convert(_) | Step::TrimHead(_) | Step::Mute));
    crate::tasks::sweep_scratch(&core.paths.work);
    let mc = MediaCtx { tmp: core.paths.work.join(format!("preset-{}", crate::util::now_ms())), orig: cur.clone(), name: p.name.clone() };
    // Intermediates: deleted when the run finishes, errors, or a trial run is cancelled (the last
    // step's result goes next to the original, not in here)
    let _tmp = crate::tasks::Scratch::new(&mc.tmp);
    for (i, s) in p.steps.iter().enumerate() {
        let mut res = StepResult { index: i, step: s.clone(), status: "skip", detail: String::new(), unknown: false, output: None };
        if rep.failed.is_some() {
            res.detail = tr!("An earlier step didn't finish, so this step didn't run");
            on(&res);
            rep.steps.push(res);
            continue;
        }
        let step = Step::parse(s);
        let skip = match &step {
            Step::Download { .. } if trial => Some(tr!("The trial run uses an item that's already downloaded, so the download is skipped")),
            Step::Download { .. } => Some(tr!("Already handled during download")),
            Step::NoWatermark => Some(tr!("Watermark removal happens during download")),
            Step::Unknown(_) => Some(tr!("Didn't understand this step, so it was skipped")),
            _ => None,
        };
        if let Some(why) = skip {
            res.detail = why;
            res.unknown = matches!(step, Step::Unknown(_));
            on(&res);
            rep.steps.push(res);
            continue;
        }
        res.status = "run";
        on(&res);
        let r = run_one(core, p, step, asset_id, trial, &mut cur_id, &mut cur, &mut transcript, &mc, Some(i) == last_media).await;
        match r {
            Ok(out) => {
                res.status = "ok";
                if let Some(o) = &out {
                    rep.outputs.push(o.clone());
                }
                res.output = out;
            }
            Err(e) => {
                res.status = "err";
                res.detail = e.to_string();
                rep.failed = Some(e.to_string());
            }
        }
        on(&res);
        rep.steps.push(res);
    }
    rep.asset_id = cur_id;
    core.emit(crate::model::Event::Library);
    rep
}

struct MediaCtx {
    /// Temp dir for intermediate results, deleted when the run finishes
    tmp: PathBuf,
    /// The original file at the start of the preset
    orig: PathBuf,
    name: String,
}

/// Result of a media step: if it isn't the last one, just pass it along; the last one is renamed and
/// placed next to the original, then imported.
async fn place_media(core: &Core, mc: &MediaCtx, out: PathBuf, last: bool, cur_id: &mut i64, cur: &mut PathBuf) -> Result<Option<PathBuf>> {
    if !last {
        *cur = out;
        return Ok(None);
    }
    let dir = mc.orig.parent().map(Path::to_path_buf).unwrap_or_default();
    let stem = mc.orig.file_stem().unwrap_or_default().to_string_lossy().to_string();
    let ext = out.extension().unwrap_or_default().to_string_lossy().to_string();
    // "original name (preset name)": follows the UI language (English: "original name (preset name)").
    // The original name may already be near 255 bytes (long CJK titles, files from other apps): trim
    // both parts by bytes so the joined name still fits (single filename max is 255 bytes on Linux)
    let preset = crate::util::safe_name(&mc.name);
    let preset = crate::util::cut_bytes(&preset, 60).trim_end();
    let name = tr!("{name} ({preset})§output file name of a preset’s last step: original name (preset name)", name = crate::util::cut_bytes(&stem, crate::util::NAME_BYTES), preset = preset);
    let dst = crate::util::unique_path(dir.join(format!("{name}.{ext}")));
    if tokio::fs::rename(&out, &dst).await.is_err() {
        tokio::fs::copy(&out, &dst).await?;
        let _ = tokio::fs::remove_file(&out).await;
    }
    *cur_id = core.import_file(&dst, Some(*cur_id), None).await?;
    *cur = dst.clone();
    Ok(Some(dst))
}

#[allow(clippy::too_many_arguments)]
async fn run_one(
    core: &Core,
    p: &Preset,
    step: Step,
    orig_id: i64,
    trial: bool,
    cur_id: &mut i64,
    cur: &mut PathBuf,
    transcript: &mut Option<PathBuf>,
    mc: &MediaCtx,
    last_media: bool,
) -> Result<Option<PathBuf>> {
    let tools = core.toolbox();
    if matches!(step, Step::Convert(_) | Step::TrimHead(_) | Step::Mute) {
        tokio::fs::create_dir_all(&mc.tmp).await?;
    }
    Ok(match step {
        Step::Convert(f) => {
            let out = crate::ffmpeg::convert(&tools, cur, &f, Some(&mc.tmp), vec![], |_| {}).await?;
            place_media(core, mc, out, last_media, cur_id, cur).await?
        }
        Step::TrimHead(secs) => {
            let dur = crate::ffmpeg::probe(&tools, cur).await?.duration.unwrap_or(secs);
            let o = crate::ffmpeg::TrimOpts { start: 0.0, end: secs.min(dur), ..Default::default() };
            let out = crate::ffmpeg::trim(&tools, cur, &o, Some(&mc.tmp), vec![], |_| {}).await?;
            place_media(core, mc, out, last_media, cur_id, cur).await?
        }
        Step::Mute => {
            let dur = crate::ffmpeg::probe(&tools, cur).await?.duration.unwrap_or(0.0);
            let o = crate::ffmpeg::TrimOpts { start: 0.0, end: dur.max(0.01), mute: true, ..Default::default() };
            let out = crate::ffmpeg::trim(&tools, cur, &o, Some(&mc.tmp), vec![], |_| {}).await?;
            place_media(core, mc, out, last_media, cur_id, cur).await?
        }
        Step::PlatformSubs => {
            let a = core.lib.get(*cur_id)?.ok_or_else(|| anyhow!(tr!("Item not found")))?;
            let url = if a.page.is_empty() { a.url.clone() } else { a.page.clone() };
            if url.is_empty() {
                return Err(anyhow!(tr!("This item has no source URL, so site subtitles can't be downloaded")));
            }
            let o = crate::subtitle::SubOpts { source: crate::subtitle::Source::Platform, ..Default::default() };
            let r = crate::subtitle::run(core, *cur_id, &url, cur, &o, |_| {}).await?;
            *transcript = Some(r.path.clone());
            Some(r.path)
        }
        Step::Transcribe => {
            let o = crate::subtitle::SubOpts { source: crate::subtitle::Source::Whisper, format: "srt".into(), ..Default::default() };
            let r = crate::subtitle::run(core, *cur_id, "", cur, &o, |_| {}).await?;
            *transcript = Some(r.path.clone());
            Some(r.path)
        }
        Step::ExportTranscript => {
            let text = core.lib.transcript(*cur_id)?;
            if text.trim().is_empty() {
                return Err(anyhow!(tr!("There's no transcript yet. Put “Speech to text” or “Download site subtitles” before this step.")));
            }
            let out = crate::util::unique_path(cur.with_extension("txt"));
            tokio::fs::write(&out, text).await?;
            *transcript = Some(out.clone());
            Some(out)
        }
        Step::MoveTo(label) => {
            let dir = p.target_dir(label.as_deref());
            tokio::fs::create_dir_all(&dir).await.map_err(|e| anyhow!(tr!("Can't write to the folder “{path}”: {error}", path = dir.display(), error = e)))?;
            // A transcript-based flow (Podcast to text) moves only the transcript; the media file stays in the library folder
            let src = transcript.clone().unwrap_or_else(|| cur.clone());
            let dst = crate::util::unique_path(dir.join(src.file_name().unwrap_or_default()));
            if trial && transcript.is_none() && *cur_id == orig_id {
                // A trial run doesn't touch the user's original file: copy it over as a new asset
                tokio::fs::copy(&src, &dst).await?;
                *cur_id = core.import_file(&dst, Some(orig_id), None).await?;
                *cur = dst.clone();
                return Ok(Some(dst));
            }
            if tokio::fs::rename(&src, &dst).await.is_err() {
                tokio::fs::copy(&src, &dst).await?;
                tokio::fs::remove_file(&src).await?;
            }
            if transcript.is_none() {
                core.lib.set_path(*cur_id, &dst)?;
                *cur = dst.clone();
            } else {
                *transcript = Some(dst.clone());
            }
            Some(dst)
        }
        Step::Download { .. } | Step::NoWatermark | Step::Unknown(_) => None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parse_steps() {
        // Current English canonical forms
        assert_eq!(Step::parse("Download 1080p"), Step::Download { quality: Some("1080p".into()), audio: None });
        assert_eq!(Step::parse("Download audio only (MP3)"), Step::Download { quality: None, audio: Some("MP3".into()) });
        assert_eq!(Step::parse("Convert to ProRes 422"), Step::Convert("ProRes 422".into()));
        assert_eq!(Step::parse("Keep the first 30 seconds"), Step::TrimHead(30.0));
        assert_eq!(Step::parse("Keep the first 2 minutes"), Step::TrimHead(120.0));
        assert_eq!(Step::parse("Remove watermark"), Step::NoWatermark);
        assert_eq!(Step::parse("Save to the Documents folder"), Step::MoveTo(Some("the Documents folder".into())));
        assert_eq!(Step::parse("Move to a chosen folder"), Step::MoveTo(None));
        for s in STEP_OPTIONS {
            assert!(!matches!(Step::parse(s), Step::Unknown(_)), "{s}");
        }
    }
    /// Step display (for task records): canonical English resolved to the current language; legacy Chinese
    /// normalized first; unrecognized returns as is
    #[test]
    fn step_labels() {
        use crate::i18n::{with_lang, Lang};
        with_lang(Lang::En, || {
            for s in ["Download 1080p", "Keep the first 30 seconds", "Convert to MP4", "Move to ~/Desktop/clips", "Do some magic"] {
                assert_eq!(step_label(s), s);
            }
            assert_eq!(step_label("Download best quality"), "Download best quality");
            assert_eq!(step_label("Download 720p"), "Download 720p");
            assert_eq!(step_label("Convert to MOV"), "Convert to MOV");
            assert_eq!(step_label("Keep the first 1 minute"), "Keep the first 1 minute");
            assert_eq!(step_label("Keep the first 45 seconds"), "Keep the first 45 seconds");
            assert_eq!(step_label("Keep the first 1.5 minutes"), "Keep the first 1.5 minutes");
            assert_eq!(step_label("Move to a chosen folder"), "Move to a chosen folder");
            assert_eq!(step_label("Move to the Final Cut Media folder"), "Move to the Final Cut Media folder");
            assert_eq!(step_label("Save to the Documents folder"), "Save to the Documents folder");
            assert_eq!(step_label("Move to ~/Desktop/clips"), "Move to ~/Desktop/clips");
            // All catalogued steps have English
            for s in STEP_OPTIONS.iter().chain(MORE_STEPS) {
                let l = step_label(s);
                assert!(!l.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)), "{s} → {l}");
            }
            assert_eq!(defaults()[2].name, "Reference clip");
        });
    }
    #[test]
    fn apply() {
        let mut r = AddRequest::default();
        defaults()[1].apply_download(&mut r);
        assert!(r.audio_only);
        assert_eq!(r.format.as_deref(), Some("MP3"));
        let mut r = AddRequest::default();
        defaults()[2].apply_download(&mut r);
        assert_eq!(r.quality.as_deref(), Some("1080p"));
    }

    /// Trial run: download steps skipped, "Move to" copies instead of moving the original, and a
    /// failed step stops the later ones. Needs ffmpeg on the machine.
    #[tokio::test]
    async fn trial_run_steps() {
        if std::process::Command::new("ffmpeg").arg("-version").output().is_err() {
            eprintln!("no ffmpeg, skipping");
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let core = Core::open(crate::Options { paths: crate::Paths::portable(d.path()), sidecar_dir: None, restore: false }).await.unwrap();
        let src = d.path().join("clip.mp4");
        let st = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=160x120:rate=10:duration=2", "-f", "lavfi", "-i", "sine=duration=2", "-shortest", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac"])
            .arg(&src)
            .status()
            .unwrap();
        assert!(st.success());
        let id = core.import_file(&src, None, None).await.unwrap();
        let out = d.path().join("out");
        let p = Preset { name: "t".into(), steps: ["Download 1080p", "Move to a chosen folder", "Do some magic", "Remove audio"].map(String::from).to_vec(), agent: true, dir: Some(out.clone()) };
        let mut seen = vec![];
        let r = run_steps(&core, &p, id, true, |s| seen.push((s.index, s.status))).await;
        assert!(r.failed.is_none(), "{:?}", r.failed);
        let st: Vec<&str> = r.steps.iter().map(|s| s.status).collect();
        assert_eq!(st, ["skip", "ok", "skip", "ok"]);
        assert!(seen.contains(&(1, "run")) && seen.contains(&(1, "ok")));
        // The original is still in place and the library path is unchanged; the copy is a new asset
        assert!(src.exists());
        assert_eq!(core.lib.get(id).unwrap().unwrap().path, src);
        assert!(out.join("clip.mp4").exists());
        assert_ne!(r.asset_id, id);
        assert_eq!(r.outputs.len(), 2);

        // A failing step: the ones after it are not run
        let p = Preset { name: "t2".into(), steps: ["Export transcript", "Remove audio"].map(String::from).to_vec(), agent: true, dir: None };
        let r = run_steps(&core, &p, id, true, |_| {}).await;
        assert!(r.failed.is_some());
        assert_eq!(r.steps[0].status, "err");
        assert_eq!(r.steps[1].status, "skip");
        assert!(run_post(&core, &p, id, None).await.is_err());
    }
}

