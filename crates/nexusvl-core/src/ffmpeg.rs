//! ffmpeg / ffprobe wrapper: format conversion, trimming, subtitle burning, key frames, thumbnails.
//! Everything goes through child processes, with progress read from `-progress pipe:1`.

use crate::tools::{run_ok, Tool, Toolbox};
use crate::tr;
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use tokio::io::{AsyncBufReadExt, BufReader};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Probe {
    pub kind: String,
    pub format: String,
    pub duration: Option<f64>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub vcodec: Option<String>,
    pub acodec: Option<String>,
    pub size: u64,
    pub has_audio: bool,
    /// Frame rate, such as 25, 29.97
    pub fps: Option<f64>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u32>,
}

/// ffprobe's "30000/1001" → 29.97
fn parse_rate(s: &str) -> Option<f64> {
    let (a, b) = s.split_once('/').unwrap_or((s, "1"));
    let (a, b) = (a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?);
    (a > 0.0 && b > 0.0).then(|| a / b)
}

pub async fn probe(tools: &Toolbox, p: &Path) -> Result<Probe> {
    let mut c = tools.command(Tool::Ffprobe)?;
    c.args(["-v", "error", "-print_format", "json", "-show_format", "-show_streams"]).arg(p);
    let out = run_ok(c).await.context(tr!("Couldn't read the file info"))?;
    let v: Value = serde_json::from_slice(&out)?;
    Ok(parse_probe(&v, p))
}

pub fn parse_probe(v: &Value, p: &Path) -> Probe {
    let streams = v.get("streams").and_then(Value::as_array).cloned().unwrap_or_default();
    let video = streams.iter().find(|s| {
        s.get("codec_type").and_then(Value::as_str) == Some("video")
            && s.get("disposition").and_then(|d| d.get("attached_pic")).and_then(Value::as_i64) != Some(1)
    });
    let audio = streams.iter().find(|s| s.get("codec_type").and_then(Value::as_str) == Some("audio"));
    let ext = p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let by_ext = crate::detect::media_kind_of_ext(&ext);
    let fmt = v.get("format");
    let duration = fmt.and_then(|f| f.get("duration")).and_then(Value::as_str).and_then(|d| d.parse().ok());
    let kind = if by_ext == "image" {
        "image"
    } else if video.is_some() && duration.map(|d: f64| d > 0.5).unwrap_or(false) {
        "video"
    } else if audio.is_some() {
        "audio"
    } else if video.is_some() {
        "image"
    } else {
        by_ext
    };
    Probe {
        kind: kind.to_string(),
        format: ext.to_uppercase(),
        duration: if kind == "image" { None } else { duration },
        width: video.and_then(|s| s.get("width")).and_then(Value::as_u64).map(|x| x as u32),
        height: video.and_then(|s| s.get("height")).and_then(Value::as_u64).map(|x| x as u32),
        vcodec: video.and_then(|s| s.get("codec_name")).and_then(Value::as_str).map(str::to_string),
        acodec: audio.and_then(|s| s.get("codec_name")).and_then(Value::as_str).map(str::to_string),
        size: fmt.and_then(|f| f.get("size")).and_then(Value::as_str).and_then(|s| s.parse().ok()).unwrap_or(0),
        has_audio: audio.is_some(),
        fps: video.and_then(|s| s.get("avg_frame_rate").and_then(Value::as_str).and_then(parse_rate).or_else(|| s.get("r_frame_rate").and_then(Value::as_str).and_then(parse_rate))),
        sample_rate: audio.and_then(|s| s.get("sample_rate")).and_then(Value::as_str).and_then(|x| x.parse().ok()),
        channels: audio.and_then(|s| s.get("channels")).and_then(Value::as_u64).map(|x| x as u32),
    }
}

/// `out_time_us=12345678` in `-progress` output → seconds
pub fn parse_progress_time(l: &str) -> Option<f64> {
    let (k, v) = l.split_once('=')?;
    match k {
        "out_time_us" | "out_time_ms" => v.trim().parse::<f64>().ok().map(|x| x / 1e6),
        _ => None,
    }
}

/// Target format → (extension, encoder arguments).
pub fn target(format: &str) -> Result<(&'static str, Vec<&'static str>)> {
    let f = format.to_ascii_lowercase().replace([' ', '_'], "");
    Ok(match f.as_str() {
        "mp4" | "h264" => ("mp4", vec!["-c:v", "libx264", "-preset", "medium", "-crf", "20", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart"]),
        "webm" => ("webm", vec!["-c:v", "libvpx-vp9", "-crf", "32", "-b:v", "0", "-row-mt", "1", "-c:a", "libopus", "-b:a", "128k"]),
        "mov" => ("mov", vec!["-c:v", "libx264", "-crf", "18", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "256k"]),
        "mkv" => ("mkv", vec!["-c", "copy"]),
        "prores" | "prores422" => ("mov", vec!["-c:v", "prores_ks", "-profile:v", "2", "-vendor", "apl0", "-pix_fmt", "yuv422p10le", "-c:a", "pcm_s16le"]),
        "proreshq" | "prores422hq" => ("mov", vec!["-c:v", "prores_ks", "-profile:v", "3", "-vendor", "apl0", "-pix_fmt", "yuv422p10le", "-c:a", "pcm_s16le"]),
        "mp3" => ("mp3", vec!["-vn", "-c:a", "libmp3lame", "-q:a", "2"]),
        "aac" | "m4a" => ("m4a", vec!["-vn", "-c:a", "aac", "-b:a", "256k"]),
        "flac" => ("flac", vec!["-vn", "-c:a", "flac"]),
        "wav" => ("wav", vec!["-vn", "-c:a", "pcm_s16le"]),
        "png" => ("png", vec!["-frames:v", "1"]),
        "jpg" | "jpeg" => ("jpg", vec!["-frames:v", "1", "-q:v", "2"]),
        "webp" => ("webp", vec!["-frames:v", "1", "-c:v", "libwebp", "-quality", "90"]),
        "avif" => ("avif", vec!["-frames:v", "1", "-c:v", "libaom-av1", "-still-picture", "1", "-crf", "30"]),
        "gif" => ("gif", vec!["-vf", "fps=12,scale=480:-1:flags=lanczos"]),
        _ => bail!(tr!("Unsupported target format: {format}", format = format)),
    })
}

/// When only the container needs to change and no re-encode is needed (much faster, and no quality loss).
fn can_remux(src: &Probe, format: &str) -> bool {
    let f = format.to_ascii_lowercase();
    let v = src.vcodec.as_deref().unwrap_or("");
    let a = src.acodec.as_deref().unwrap_or("aac");
    match f.as_str() {
        "mp4" | "mov" => matches!(v, "h264" | "hevc") && matches!(a, "aac" | "mp3" | "alac"),
        "mkv" => true,
        "webm" => matches!(v, "vp8" | "vp9" | "av1") && matches!(a, "opus" | "vorbis"),
        _ => false,
    }
}

pub struct Job<'a> {
    pub tools: &'a Toolbox,
    pub duration: Option<f64>,
    /// Extra arguments the agent passes in advanced mode, inserted before the output file
    pub extra: Vec<String>,
}

impl Job<'_> {
    /// Run ffmpeg, calling back progress (0..1) as it goes.
    pub async fn run(&self, pre: &[String], mid: &[String], out: &Path, mut on: impl FnMut(f64)) -> Result<()> {
        let mut c = self.tools.command(Tool::Ffmpeg)?;
        c.args(["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-progress", "pipe:1"]);
        c.args(pre).args(mid).args(&self.extra).arg(out);
        c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        // Can't start: carry the error code tool. errors::from_anyhow looks at the code first, no longer classifying by the words “couldn't start ffmpeg” (wording follows the interface language).
        // The wording is as before; the raw text is written the same way as tools::spawn_failure
        let child = crate::tools::spawn(&mut c).map_err(|e| crate::errors::Failure::new(crate::errors::ErrorCode::Tool, tr!("Couldn't start ffmpeg"), tr!("Couldn't start an external tool: {tool}: {error}", tool = "ffmpeg", error = e)))?;
        // From here on out is written by this run: on an error, or the task being cancelled (the whole future dropped), delete it, leaving no half-finished file (tasks::Partial).
        // child is rebound after it: when dropped, ffmpeg is ended first (and any children it started, tools::Proc), then the file is deleted
        let partial = crate::tasks::Partial::new(out);
        let mut child = child;
        let mut err = child.stderr.take().unwrap();
        let et = tokio::spawn(async move {
            let mut s = String::new();
            use tokio::io::AsyncReadExt;
            let _ = err.read_to_string(&mut s).await;
            s
        });
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        while let Some(l) = lines.next_line().await? {
            if let (Some(t), Some(d)) = (parse_progress_time(&l), self.duration) {
                if d > 0.0 {
                    on((t / d).clamp(0.0, 1.0));
                }
            }
        }
        let st = child.wait().await?;
        let e = et.await.unwrap_or_default();
        if !st.success() {
            // partial is dropped here, and the unfinished file is deleted with it
            return Err(anyhow!(humanize(&e)));
        }
        partial.keep();
        on(1.0);
        Ok(())
    }
}

fn humanize(e: &str) -> String {
    let l = e.to_ascii_lowercase();
    if l.contains("no space left") {
        tr!("Not enough disk space")
    } else if l.contains("permission denied") || l.contains("read-only") {
        tr!("No permission to write to the save location")
    } else if l.contains("unknown encoder") {
        tr!("This ffmpeg doesn't include this encoder")
    } else {
        e.lines().last().map(str::to_string).unwrap_or_else(|| tr!("Processing failed"))
    }
}

pub fn out_path(src: &Path, dir: Option<&Path>, suffix: &str, ext: &str) -> PathBuf {
    let stem = src.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "output".into());
    let dir = dir.map(Path::to_path_buf).unwrap_or_else(|| src.parent().unwrap_or(Path::new(".")).to_path_buf());
    crate::util::unique_path(dir.join(format!("{stem}{suffix}.{ext}")))
}

/// The “quality” when converting: same as before / sharper / smaller.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    #[default]
    Same,
    High,
    Small,
}

impl Quality {
    pub fn parse(s: Option<&str>) -> Self {
        match s {
            Some("high") => Quality::High,
            Some("small") => Quality::Small,
            _ => Quality::Same,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ConvertOpts {
    /// Output height (only shrinks, never enlarges)
    pub height: Option<u32>,
    pub quality: Quality,
}

impl ConvertOpts {
    fn is_default(&self) -> bool {
        self.height.is_none() && self.quality == Quality::Same
    }
}

fn set_arg(v: &mut Vec<String>, k: &str, val: &str) {
    match v.iter().position(|x| x == k) {
        Some(i) if i + 1 < v.len() => v[i + 1] = val.to_string(),
        _ => v.extend([k.to_string(), val.to_string()]),
    }
}

/// Target format + quality → (extension, encoder arguments). Each codec's “quality” knob is different:
/// H.264 / VP9 tune crf, ProRes switches profiles (LT / 422 / HQ), MP3 tunes the VBR level, AAC tunes the bitrate, images tune quality.
/// FLAC / WAV / PNG are lossless, so the quality settings have no effect.
pub fn target_with(format: &str, q: Quality) -> Result<(&'static str, Vec<String>)> {
    let f = format.to_ascii_lowercase().replace([' ', '_'], "");
    let (ext, args) = target(format)?;
    let mut v: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    if q == Quality::Same {
        return Ok((ext, v));
    }
    let hi = q == Quality::High;
    match f.as_str() {
        "mp4" | "h264" | "mov" => set_arg(&mut v, "-crf", if hi { "16" } else { "28" }),
        "mkv" => {
            v = ["-c:v", "libx264", "-preset", "medium", "-crf", if hi { "16" } else { "28" }, "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "192k"].map(String::from).to_vec();
        }
        "webm" => set_arg(&mut v, "-crf", if hi { "24" } else { "40" }),
        "prores" | "prores422" => set_arg(&mut v, "-profile:v", if hi { "3" } else { "1" }),
        "proreshq" | "prores422hq" => set_arg(&mut v, "-profile:v", if hi { "3" } else { "2" }),
        "mp3" => set_arg(&mut v, "-q:a", if hi { "0" } else { "5" }),
        "aac" | "m4a" => set_arg(&mut v, "-b:a", if hi { "320k" } else { "128k" }),
        "jpg" | "jpeg" => set_arg(&mut v, "-q:v", if hi { "1" } else { "6" }),
        "webp" => set_arg(&mut v, "-quality", if hi { "96" } else { "70" }),
        "avif" => set_arg(&mut v, "-crf", if hi { "20" } else { "40" }),
        _ => {}
    }
    Ok((ext, v))
}

/// The converted file's path (matching what `convert` actually writes): when the extension is unchanged add “ (converted)”, and a number for duplicates.
/// The suffix follows the interface language (English is “ (converted)”)
pub fn convert_out_path(src: &Path, format: &str, out_dir: Option<&Path>) -> Result<PathBuf> {
    let (ext, _) = target(format)?;
    let same_ext = src.extension().map(|e| e.to_string_lossy().eq_ignore_ascii_case(ext)).unwrap_or(false);
    let suffix = if same_ext { format!(" {}", tr!("(converted)§converted file name suffix: “Sintel (converted).mp4”")) } else { String::new() };
    Ok(out_path(src, out_dir, &suffix, ext))
}

pub async fn convert(tools: &Toolbox, src: &Path, format: &str, out_dir: Option<&Path>, extra: Vec<String>, on: impl FnMut(f64)) -> Result<PathBuf> {
    convert_with(tools, src, format, out_dir, &ConvertOpts::default(), extra, on).await
}

pub async fn convert_with(tools: &Toolbox, src: &Path, format: &str, out_dir: Option<&Path>, o: &ConvertOpts, extra: Vec<String>, on: impl FnMut(f64)) -> Result<PathBuf> {
    let info = probe(tools, src).await?;
    let (ext, mut args) = target_with(format, o.quality)?;
    if can_remux(&info, format) && extra.is_empty() && o.is_default() {
        args = vec!["-c".into(), "copy".into()];
        if ext == "mp4" || ext == "mov" {
            args.extend(["-movflags".into(), "+faststart".into()]);
        }
    }
    let video_out = matches!(ext, "mp4" | "mov" | "mkv" | "webm");
    if let (Some(h), true) = (o.height, video_out) {
        if info.height.map(|x| x > h).unwrap_or(true) {
            args.extend(["-vf".into(), format!("scale=-2:{h}")]);
        }
    }
    let out = convert_out_path(src, format, out_dir)?;
    let pre = vec!["-i".to_string(), src.display().to_string()];
    Job { tools, duration: info.duration, extra }.run(&pre, &args, &out, on).await?;
    Ok(out)
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct TrimOpts {
    pub start: f64,
    pub end: f64,
    pub mute: bool,
    /// Frame-accurate (re-encodes); otherwise cut at key frames, which is fast but the start may come a little early
    pub precise: bool,
    pub scale_height: Option<u32>,
    pub bitrate_kbps: Option<u32>,
    pub replace_audio: Option<PathBuf>,
}

/// The time in a clip's file name: 83.4 seconds → “1.23,4” (a file name can't contain colons)
fn trim_label(t: f64) -> String {
    let tenths = (t.max(0.0) * 10.0).round() as u64;
    let (s, f) = (tenths / 10, tenths % 10);
    let base = if s >= 3600 { format!("{}.{:02}.{:02}", s / 3600, s % 3600 / 60, s % 60) } else { format!("{}.{:02}", s / 60, s % 60) };
    if f > 0 {
        format!("{base},{f}")
    } else {
        base
    }
}

pub async fn trim(tools: &Toolbox, src: &Path, o: &TrimOpts, out_dir: Option<&Path>, extra: Vec<String>, on: impl FnMut(f64)) -> Result<PathBuf> {
    if o.end <= o.start {
        bail!(tr!("The end time must be after the start time"));
    }
    let info = probe(tools, src).await?;
    let has_video = info.width.is_some() && info.kind != "audio";
    let src_ext = src.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_else(|| "mp4".into());
    let replace = o.replace_audio.as_ref().filter(|_| has_video);
    if let Some(a) = replace {
        if !a.exists() {
            bail!(tr!("Couldn't find the replacement audio file: {path}", path = a.display()));
        }
    }
    let reencode_v = has_video && (o.precise || o.scale_height.is_some() || o.bitrate_kbps.is_some());
    // When re-encoding to H.264 + AAC, or replacing the audio with AAC, containers like WebM can't hold it, so save as MP4
    let ext = if has_video && (reencode_v || replace.is_some()) && !matches!(src_ext.as_str(), "mp4" | "mov" | "m4v" | "mkv") { "mp4".to_string() } else { src_ext.clone() };
    let out = out_path(src, out_dir, &format!(" {}-{}", trim_label(o.start), trim_label(o.end)), &ext);
    let mut pre = vec!["-ss".to_string(), format!("{:.3}", o.start), "-to".into(), format!("{:.3}", o.end), "-i".into(), src.display().to_string()];
    if let Some(a) = replace {
        pre.extend(["-i".into(), a.display().to_string()]);
    }
    let mut mid: Vec<String> = vec![];
    if replace.is_some() {
        // The new audio starts from the beginning; silence is added when it's shorter than the picture and trimmed when longer
        mid.extend(["-map", "0:v:0", "-map", "1:a:0", "-af", "apad", "-shortest"].map(String::from));
    }
    if reencode_v {
        mid.extend(["-c:v", "libx264", "-preset", "medium", "-crf", "20", "-pix_fmt", "yuv420p"].map(String::from));
        if let Some(h) = o.scale_height {
            mid.extend(["-vf".into(), format!("scale=-2:{h}")]);
        }
        if let Some(b) = o.bitrate_kbps {
            mid.extend(["-b:v".into(), format!("{b}k")]);
        }
    } else if has_video {
        mid.extend(["-c:v", "copy"].map(String::from));
    }
    if o.mute && replace.is_none() {
        mid.push("-an".into());
    } else if replace.is_some() || reencode_v {
        mid.extend(["-c:a", "aac", "-b:a", "192k"].map(String::from));
    } else {
        // Audio-only files: audio frames are short, so a direct copy is accurate enough
        mid.extend(["-c:a", "copy"].map(String::from));
    }
    if !reencode_v {
        mid.extend(["-avoid_negative_ts", "make_zero"].map(String::from));
    }
    if matches!(ext.as_str(), "mp4" | "mov" | "m4v" | "m4a") {
        mid.extend(["-movflags", "+faststart"].map(String::from));
    }
    Job { tools, duration: Some(o.end - o.start), extra }.run(&pre, &mid, &out, on).await?;
    Ok(out)
}

/// Cut several `[start, end)` ranges out of a video in one pass (e.g. the
/// keep-ranges from a silence scan). Re-encodes both streams; ranges are
/// sorted and merged first so overlaps can't produce empty segments.
pub async fn cut_ranges(tools: &Toolbox, src: &Path, ranges: &[(f64, f64)], out_dir: Option<&Path>, on: impl FnMut(f64)) -> Result<PathBuf> {
    if ranges.is_empty() {
        bail!(tr!("No ranges to keep"));
    }
    let info = probe(tools, src).await?;
    let has_video = info.width.is_some() && info.kind != "audio";
    let has_audio = info.has_audio;
    if !has_video && !has_audio {
        bail!(tr!("The file has neither video nor audio"));
    }
    let dur = info.duration.unwrap_or(0.0);
    // Clamp, sort, merge.
    let mut rs: Vec<(f64, f64)> = ranges
        .iter()
        .map(|(a, b)| ((*a).max(0.0), (*b).min(if dur > 0.0 { dur } else { *b })))
        .filter(|(a, b)| b - a > 0.05)
        .collect();
    rs.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap());
    let mut merged: Vec<(f64, f64)> = Vec::new();
    for (a, b) in rs {
        if let Some(l) = merged.last_mut() {
            if a <= l.1 {
                l.1 = l.1.max(b);
                continue;
            }
        }
        merged.push((a, b));
    }
    if merged.is_empty() {
        bail!(tr!("No ranges to keep"));
    }
    let total: f64 = merged.iter().map(|(a, b)| b - a).sum();
    let ext = if has_video { "mp4" } else { "m4a" };
    let out = out_path(src, out_dir, " cut", ext);

    // filter_complex: per-range trim+setpts, then concat per stream.
    let mut fc = String::new();
    let mut maps: Vec<String> = Vec::new();
    for (i, (a, b)) in merged.iter().enumerate() {
        if has_video {
            fc.push_str(&format!("[0:v]trim=start={a:.3}:end={b:.3},setpts=PTS-STARTPTS[v{i}];"));
        }
        if has_audio {
            fc.push_str(&format!("[0:a]atrim=start={a:.3}:end={b:.3},asetpts=PTS-STARTPTS[a{i}];"));
        }
    }
    if has_video {
        let ins: Vec<String> = (0..merged.len()).map(|i| format!("[v{i}]")).collect();
        fc.push_str(&format!("{}concat=n={}:v=1:a=0[vout]", ins.join(""), merged.len()));
        maps.push("[vout]".into());
    }
    if has_audio {
        if has_video {
            fc.push(';');
        }
        let ins: Vec<String> = (0..merged.len()).map(|i| format!("[a{i}]")).collect();
        fc.push_str(&format!("{}concat=n={}:v=0:a=1[aout]", ins.join(""), merged.len()));
        maps.push("[aout]".into());
    }
    let mut mid: Vec<String> = vec!["-filter_complex".into(), fc];
    if let Some(m) = maps.first() {
        mid.extend(["-map".into(), m.clone()]);
    }
    if has_video && has_audio {
        mid.extend(["-map".into(), "[aout]".into()]);
    }
    if has_video {
        mid.extend(["-c:v".into(), "libx264".into(), "-preset".into(), "medium".into(), "-crf".into(), "20".into(), "-pix_fmt".into(), "yuv420p".into()]);
    }
    if has_audio {
        mid.extend(["-c:a".into(), "aac".into(), "-b:a".into(), "192k".into()]);
    }
    if matches!(ext, "mp4" | "m4a") {
        mid.extend(["-movflags".into(), "+faststart".into()]);
    }
    let pre = vec!["-i".to_string(), src.display().to_string()];
    Job { tools, duration: Some(total), extra: vec![] }.run(&pre, &mid, &out, on).await?;
    Ok(out)
}

/// Whether two videos can be joined without re-encoding: the same codec, resolution, frame rate and audio parameters.
fn concat_compatible(infos: &[Probe]) -> bool {
    infos.windows(2).all(|w| {
        let (a, b) = (&w[0], &w[1]);
        a.vcodec == b.vcodec
            && a.width == b.width
            && a.height == b.height
            && match (a.fps, b.fps) {
                (Some(x), Some(y)) => (x - y).abs() < 0.01,
                (None, None) => true,
                _ => false,
            }
            && a.has_audio == b.has_audio
            && a.acodec == b.acodec
            && a.sample_rate == b.sample_rate
            && a.channels == b.channels
    })
}

/// Join several videos in the given order. When codec, resolution and frame rate all match, the concat demuxer joins them losslessly (`-c copy`);
/// otherwise the first clip is the reference: scale and letterbox to the same size, unify the frame rate, convert the audio to AAC, and re-encode to MP4.
/// Clips without audio get a silent track so picture and sound stay in sync.
pub async fn concat(tools: &Toolbox, inputs: &[PathBuf], out_dir: Option<&Path>, on: impl FnMut(f64)) -> Result<PathBuf> {
    if inputs.len() < 2 {
        bail!(tr!("At least two videos are needed"));
    }
    let mut infos = vec![];
    for f in inputs {
        let i = probe(tools, f).await?;
        if i.kind != "video" || i.width.is_none() {
            bail!(tr!("“{name}” isn't a video. Only videos can be combined.", name = f.file_name().unwrap_or_default().to_string_lossy()));
        }
        infos.push(i);
    }
    let first = &inputs[0];
    let total: f64 = infos.iter().filter_map(|i| i.duration).sum();
    let job = Job { tools, duration: Some(total), extra: vec![] };
    // The output file name's suffix follows the interface language (English is “ (combined)”)
    let suffix = format!(" {}", tr!("(combined)§joined file name suffix: “Sintel (joined).mp4”"));
    if concat_compatible(&infos) {
        let ext = first.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_else(|| "mp4".into());
        let out = out_path(first, out_dir, &suffix, &ext);
        let list = std::env::temp_dir().join(format!("nexusvl-concat-{}.txt", crate::util::now_ms()));
        let body: String = inputs.iter().map(|f| format!("file '{}'\n", f.display().to_string().replace('\'', "'\\''"))).collect();
        tokio::fs::write(&list, body).await?;
        let mut mid: Vec<String> = ["-map", "0", "-c", "copy"].map(String::from).to_vec();
        if matches!(ext.as_str(), "mp4" | "mov" | "m4v") {
            mid.extend(["-movflags", "+faststart"].map(String::from));
        }
        let r = job.run(&["-f".into(), "concat".into(), "-safe".into(), "0".into(), "-i".into(), list.display().to_string()], &mid, &out, on).await;
        let _ = tokio::fs::remove_file(&list).await;
        r?;
        return Ok(out);
    }
    let out = out_path(first, out_dir, &suffix, "mp4");
    let w = infos[0].width.unwrap_or(1280) / 2 * 2;
    let h = infos[0].height.unwrap_or(720) / 2 * 2;
    let fps = infos[0].fps.filter(|f| *f > 1.0 && *f <= 120.0).unwrap_or(30.0);
    let any_audio = infos.iter().any(|i| i.has_audio);
    let mut pre = vec![];
    let mut filter = String::new();
    for (i, (f, info)) in inputs.iter().zip(&infos).enumerate() {
        pre.extend(["-i".to_string(), f.display().to_string()]);
        filter.push_str(&format!(
            "[{i}:v:0]scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2,setsar=1,fps={fps:.3},format=yuv420p[v{i}];"
        ));
        if any_audio {
            if info.has_audio {
                filter.push_str(&format!("[{i}:a:0]aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo[a{i}];"));
            } else {
                let d = info.duration.unwrap_or(0.1).max(0.05);
                filter.push_str(&format!("anullsrc=r=48000:cl=stereo,atrim=duration={d:.3},aformat=sample_fmts=fltp:channel_layouts=stereo[a{i}];"));
            }
        }
    }
    for i in 0..inputs.len() {
        filter.push_str(&format!("[v{i}]"));
        if any_audio {
            filter.push_str(&format!("[a{i}]"));
        }
    }
    filter.push_str(&format!("concat=n={}:v=1:a={}[v]{}", inputs.len(), any_audio as u8, if any_audio { "[a]" } else { "" }));
    let mut mid: Vec<String> = ["-filter_complex", &filter, "-map", "[v]"].iter().map(|s| s.to_string()).collect();
    if any_audio {
        mid.extend(["-map", "[a]", "-c:a", "aac", "-b:a", "192k"].map(String::from));
    }
    mid.extend(["-c:v", "libx264", "-preset", "medium", "-crf", "20", "-pix_fmt", "yuv420p", "-movflags", "+faststart"].map(String::from));
    job.run(&pre, &mid, &out, on).await?;
    Ok(out)
}

/// Whether this ffmpeg has a certain filter (e.g. Homebrew's ffmpeg lacks libass, so it has no `subtitles`).
pub async fn has_filter(tools: &Toolbox, name: &str) -> bool {
    let Ok(mut c) = tools.command(Tool::Ffmpeg) else { return false };
    c.args(["-hide_banner", "-filters"]);
    match crate::tools::output(&mut c).await {
        Ok(o) => String::from_utf8_lossy(&o.stdout).lines().any(|l| l.split_whitespace().nth(1) == Some(name)),
        Err(_) => false,
    }
}

/// Burn subtitles in (hard subtitles). Only accepts subtitles with timing (SRT / VTT / ASS).
pub async fn burn_subtitles(tools: &Toolbox, video: &Path, subs: &Path, on: impl FnMut(f64)) -> Result<PathBuf> {
    let sext = subs.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if !matches!(sext.as_str(), "srt" | "vtt" | "ass" | "ssa") {
        bail!(tr!("TXT subtitles have no timings, so they can't be burned in. Use SRT or VTT instead."));
    }
    if !has_filter(tools, "subtitles").await {
        bail!(tr!("This ffmpeg can't burn in subtitles (libass is missing). Try again with a full build of ffmpeg."));
    }
    let info = probe(tools, video).await?;
    let out = out_path(video, None, &format!(" {}", tr!("(subtitled)§file name suffix of a video with burned-in subtitles: “Sintel (subtitles).mp4”")), "mp4");
    // The subtitles filter's parameters need escaping, and names with quotes or colons are error-prone: copy to a temp file with a clean name first
    let tmp = std::env::temp_dir().join(format!("nexusvl-burn-{}.{sext}", crate::util::now_ms()));
    tokio::fs::copy(subs, &tmp).await.context(tr!("Couldn't read the subtitle file"))?;
    let esc = tmp.display().to_string().replace('\\', "/").replace(':', "\\:").replace('\'', "\\'");
    let mid: Vec<String> = ["-vf", &format!("subtitles='{esc}'"), "-c:v", "libx264", "-crf", "20", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart"].iter().map(|s| s.to_string()).collect();
    let r = Job { tools, duration: info.duration, extra: vec![] }.run(&["-i".into(), video.display().to_string()], &mid, &out, on).await;
    let _ = tokio::fs::remove_file(&tmp).await;
    r?;
    Ok(out)
}

/// Burn a ready-made video filtergraph into the video (re-encodes to H.264 + AAC MP4).
/// Used by the recorder's annotation overlay (drawtext/drawbox chain built in
/// nexusvl-recorder); `vf` must be a complete, already-escaped filtergraph string.
pub async fn burn_filters(tools: &Toolbox, src: &Path, vf: &str, on: impl FnMut(f64)) -> Result<PathBuf> {
    let info = probe(tools, src).await?;
    let out = out_path(src, None, &format!(" {}", tr!("(annotated)§file name suffix of a video with annotations burned in: “Demo (annotated).mp4”")), "mp4");
    let mid: Vec<String> = ["-vf", vf, "-c:v", "libx264", "-crf", "20", "-pix_fmt", "yuv420p", "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart"].iter().map(|s| s.to_string()).collect();
    Job { tools, duration: info.duration, extra: vec![] }.run(&["-i".into(), src.display().to_string()], &mid, &out, on).await?;
    Ok(out)
}

/// The trim panel's filmstrip: take `n` small frames evenly, stored in `dir` (ones already there aren't re-taken).
pub async fn strip_frames(tools: &Toolbox, src: &Path, duration: f64, dir: &Path, n: usize) -> Result<Vec<PathBuf>> {
    tokio::fs::create_dir_all(dir).await?;
    let n = n.clamp(1, 30);
    let jobs = (0..n).map(|k| {
        let p = dir.join(format!("{k:02}.jpg"));
        let t = duration * (k as f64 + 0.5) / n as f64;
        async move {
            if p.exists() {
                return Some(p);
            }
            let mut c = tools.command(Tool::Ffmpeg).ok()?;
            c.args(["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-ss", &format!("{t:.2}"), "-i"]).arg(src).args(["-frames:v", "1", "-vf", "scale=-2:120", "-q:v", "5"]).arg(&p);
            run_ok(c).await.ok()?;
            p.exists().then_some(p)
        }
    });
    let v: Vec<PathBuf> = futures_util::future::join_all(jobs).await.into_iter().flatten().collect();
    if v.is_empty() {
        bail!(tr!("Couldn't get frames from the video"));
    }
    Ok(v)
}

/// The audio waveform: decode the audio to 4 kHz mono, take peaks over `n` segments, normalized to 0..1.
pub async fn peaks(tools: &Toolbox, src: &Path, n: usize) -> Result<Vec<f32>> {
    let n = n.clamp(8, 1000);
    let mut c = tools.command(Tool::Ffmpeg)?;
    c.args(["-hide_banner", "-nostdin", "-loglevel", "error", "-i"]).arg(src).args(["-vn", "-ac", "1", "-ar", "4000", "-f", "s16le", "-"]);
    let raw = run_ok(c).await.context(tr!("Couldn't read the audio"))?;
    Ok(bucket_peaks(&raw, n))
}

fn bucket_peaks(raw: &[u8], n: usize) -> Vec<f32> {
    let samples: Vec<i16> = raw.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
    if samples.is_empty() {
        return vec![0.0; n];
    }
    let mut v: Vec<f32> = (0..n)
        .map(|k| {
            let a = samples.len() * k / n;
            let b = (samples.len() * (k + 1) / n).max(a + 1).min(samples.len());
            samples[a..b].iter().map(|x| (*x as i32).unsigned_abs()).max().unwrap_or(0) as f32 / 32768.0
        })
        .collect();
    let max = v.iter().cloned().fold(0.0f32, f32::max);
    if max > 0.0 {
        v.iter_mut().for_each(|x| *x = (*x / max).clamp(0.0, 1.0));
    }
    v
}

/// A span of silence found by `ffmpeg -af silencedetect` (seconds).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Silence {
    pub start: f64,
    pub end: f64,
}

/// Detect silent spans in the audio track. `noise_db` is the silence threshold
/// (e.g. -35), `min_dur` the minimum silence length in seconds.
pub async fn detect_silence(tools: &Toolbox, src: &Path, noise_db: f64, min_dur: f64) -> Result<Vec<Silence>> {
    let mut c = tools.command(Tool::Ffmpeg)?;
    c.args(["-hide_banner", "-nostdin", "-i"]).arg(src)
        .args(["-vn", "-af"])
        .arg(format!("silencedetect=noise={noise_db}dB:d={min_dur}"))
        .args(["-f", "null", "-"]);
    let r = crate::tools::run_full(c, std::time::Duration::from_secs(600)).await?;
    if !r.ok {
        bail!("{}", r.stderr.lines().rev().take(4).collect::<Vec<_>>().join(" / "));
    }
    Ok(parse_silence(&r.stderr))
}

/// Parse `silence_start:` / `silence_end:` lines from silencedetect stderr.
/// A trailing `silence_start` without `silence_end` means silence runs to EOF —
/// callers pass `duration` via `Silence::end` already clamped where needed.
pub fn parse_silence(stderr: &str) -> Vec<Silence> {
    let mut out = Vec::new();
    let mut open: Option<f64> = None;
    for l in stderr.lines() {
        if let Some(v) = l.split("silence_start:").nth(1) {
            open = v.trim().split(|c: char| c.is_whitespace() || c == '|').next().and_then(|s| s.parse().ok());
        } else if let Some(v) = l.split("silence_end:").nth(1) {
            let end = v.trim().split(|c: char| c.is_whitespace() || c == '|').next().and_then(|s| s.parse().ok());
            if let (Some(s), Some(e)) = (open.take(), end) {
                if e > s {
                    out.push(Silence { start: s, end: e });
                }
            }
        }
    }
    // Unclosed tail: silence from `open` to +inf — represent as end=start is
    // useless, so extend with a sentinel handled by keep_ranges via duration.
    if let Some(s) = open {
        out.push(Silence { start: s, end: f64::INFINITY });
    }
    out
}

/// The parts of `[0, duration)` that are NOT silent, padded by `pad` seconds on
/// each side of every speech span and merged when overlaps collapse.
pub fn keep_ranges(duration: f64, silences: &[Silence], pad: f64) -> Vec<(f64, f64)> {
    if duration <= 0.0 {
        return vec![];
    }
    // Speech = complement of silences.
    let mut speech: Vec<(f64, f64)> = Vec::new();
    let mut cursor = 0.0f64;
    for s in silences {
        let e = s.end.min(duration);
        if s.start > cursor {
            speech.push((cursor, s.start.min(duration)));
        }
        cursor = cursor.max(e);
        if cursor >= duration {
            break;
        }
    }
    if cursor < duration {
        speech.push((cursor, duration));
    }
    // Pad each speech span and merge overlaps.
    let mut kept: Vec<(f64, f64)> = speech
        .into_iter()
        .map(|(a, b)| ((a - pad).max(0.0), (b + pad).min(duration)))
        .filter(|(a, b)| b > a)
        .collect();
    kept.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap());
    let mut merged: Vec<(f64, f64)> = Vec::new();
    for (a, b) in kept {
        if let Some(last) = merged.last_mut() {
            if a <= last.1 {
                last.1 = last.1.max(b);
                continue;
            }
        }
        merged.push((a, b));
    }
    merged
}

/// Thumbnail: a frame at 10% into a video, or the image itself scaled down.
pub async fn thumbnail(tools: &Toolbox, src: &Path, kind: &str, duration: Option<f64>, out: &Path) -> Result<()> {
    let mut c = tools.command(Tool::Ffmpeg)?;
    c.args(["-hide_banner", "-nostdin", "-y", "-loglevel", "error"]);
    if kind == "video" {
        let t = duration.map(|d| (d * 0.1).min(30.0)).unwrap_or(1.0);
        c.args(["-ss", &format!("{t:.2}")]);
    }
    c.arg("-i").arg(src).args(["-frames:v", "1", "-vf", "scale=960:-2", "-q:v", "4"]).arg(out);
    run_ok(c).await?;
    Ok(())
}

/// The most frames to capture for “Send to AI”. A Claude web message holds at most 20 files, and pasting more won't go through.
pub const MAX_FRAMES: usize = 20;

/// How many frames to capture when no count is given: about one every 20 seconds, at least 6 and at most 12.
/// There's a cap on how many images can be pasted to an AI: Claude's web version takes 20; ChatGPT doesn't say officially, and online reports range from 9 or 10 to 20. 12 is a compromise for both,
/// and the AI assistant can pass max_frames to get more (up to MAX_FRAMES).
pub fn auto_frames(duration: Option<f64>) -> usize {
    match duration {
        Some(d) if d > 0.0 => ((d / 20.0).round() as usize).clamp(6, 12),
        _ => 8,
    }
}

/// A frame while scanning the picture: its time, a change score versus the previous frame (0–1, ffmpeg's scene), and the average brightness (0–255)
#[derive(Debug, Clone, Copy, PartialEq)]
struct Sample {
    t: f64,
    scene: f64,
    luma: f64,
}

/// A change score at or above this counts as a cut
const CUT: f64 = 0.25;
/// After a cut, wait this long before capturing: avoiding transitions, half-transparent fades and motion blur
const SETTLE: f64 = 0.5;

/// Discard frames that are too dark or too bright (black frames, white flashes, the starts and ends of fades)
fn usable(s: &Sample) -> bool {
    s.luma > 16.0 && s.luma < 240.0
}

/// Scan at 4 frames per second, scaled to 160 wide, recording each frame's change score and brightness. Decodes the whole video, taking a dozen seconds for long ones
async fn scan(tools: &Toolbox, src: &Path) -> Result<Vec<Sample>> {
    let mut c = tools.command(Tool::Ffmpeg)?;
    c.args(["-hide_banner", "-nostdin", "-loglevel", "error", "-i"]).arg(src).args([
        "-an",
        "-sn",
        "-dn",
        "-vf",
        "fps=4,scale=160:-2,format=yuv420p,select='gte(scene,0)',signalstats,metadata=print:file=-",
        "-f",
        "null",
        "-",
    ]);
    // Through tools::output: ended together with its child processes on cancel or exit
    let out = crate::tools::output(&mut c).await?;
    Ok(parse_scan(&String::from_utf8_lossy(&out.stdout)))
}

/// The output of metadata=print: one line per frame `frame:… pts_time:…`, followed by `lavfi.scene_score=…` and `lavfi.signalstats.YAVG=…`
fn parse_scan(out: &str) -> Vec<Sample> {
    let mut v: Vec<Sample> = vec![];
    for l in out.lines() {
        if let Some(t) = l.split("pts_time:").nth(1).and_then(|s| s.split_whitespace().next()).and_then(|s| s.parse().ok()) {
            v.push(Sample { t, scene: 0.0, luma: 128.0 });
        } else if let Some(cur) = v.last_mut() {
            if let Some(x) = l.strip_prefix("lavfi.scene_score=").and_then(|s| s.trim().parse().ok()) {
                cur.scene = x;
            } else if let Some(x) = l.strip_prefix("lavfi.signalstats.YAVG=").and_then(|s| s.trim().parse().ok()) {
                cur.luma = x;
            }
        }
    }
    v
}

/// Pick `n` points in time: split the whole video into n equal segments by duration and take one frame per segment, so the whole thing is covered (it used to take only the first few cuts, leaving long videos with nothing from the second half).
/// A segment with a cut uses the biggest change, captured after the picture settles (SETTLE): that frame best represents the segment's new content;
/// a segment without a cut (someone talking the whole time) uses its middle. When the captured frame is too dark or bright, the nearest normal frame in the segment is used instead.
fn pick_times(samples: &[Sample], n: usize, duration: f64) -> Vec<f64> {
    let dur = if duration > 0.0 { duration } else { samples.last().map(|s| s.t + 0.25).unwrap_or(0.0) };
    if n == 0 || dur <= 0.0 {
        return vec![];
    }
    let mut out = vec![];
    for i in 0..n {
        let (a, b) = (dur * i as f64 / n as f64, dur * (i + 1) as f64 / n as f64);
        let seg: Vec<&Sample> = samples.iter().filter(|s| s.t >= a && s.t < b).collect();
        let cut = seg.iter().filter(|s| s.scene >= CUT).max_by(|x, y| x.scene.total_cmp(&y.scene));
        let mut t = match cut {
            Some(c) => {
                // Don't cross into the next cut, and don't go past this segment
                let next = samples.iter().find(|s| s.t > c.t && s.scene >= CUT).map(|s| s.t).unwrap_or(f64::MAX);
                (c.t + SETTLE).min(next - 0.1).min(b - 0.05).max(c.t)
            }
            None => (a + b) / 2.0,
        };
        let near = |t: f64| seg.iter().min_by(|x, y| (x.t - t).abs().total_cmp(&(y.t - t).abs())).copied();
        if let Some(s) = near(t).filter(|s| !usable(s)) {
            if let Some(g) = seg.iter().filter(|x| usable(x)).min_by(|x, y| (x.t - s.t).abs().total_cmp(&(y.t - s.t).abs())) {
                t = g.t;
            }
        }
        out.push(t.clamp(0.0, (dur - 0.05).max(0.0)));
    }
    out
}

/// Key frames: split the whole video into equal segments and take the one frame that best represents each (see pick_times), `max` frames in total.
/// The long side is at most 1280 (small videos aren't enlarged), JPEG. When the picture can't be scanned (unreadable, no video), frames are captured evenly by duration; if that still fails, an empty list is returned.
pub async fn keyframes(tools: &Toolbox, src: &Path, dir: &Path, max: usize, duration: Option<f64>) -> Result<Vec<(f64, PathBuf)>> {
    tokio::fs::create_dir_all(dir).await?;
    let samples = match scan(tools, src).await {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!("keyframes: scan failed: {e}");
            vec![]
        }
    };
    if samples.is_empty() && !duration.is_some_and(|d| d > 0.0) {
        return Ok(vec![]);
    }
    let times = pick_times(&samples, max, duration.unwrap_or(0.0));
    let mut frames = vec![];
    for (i, t) in times.into_iter().enumerate() {
        let p = dir.join(format!("frame-{:02}.jpg", i + 1));
        let mut c = tools.command(Tool::Ffmpeg)?;
        // -ss before -i: jump to a nearby key frame, then decode precisely to t, fast even for long videos
        c.args(["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-ss", &format!("{t:.3}"), "-i"]).arg(src).args([
            "-frames:v",
            "1",
            "-vf",
            "scale='if(gte(iw,ih),min(1280,iw),-2)':'if(gte(iw,ih),-2,min(1280,ih))'",
            "-q:v",
            "3",
        ]);
        c.arg(&p);
        if run_ok(c).await.is_ok() && p.exists() {
            frames.push((t, p));
        }
    }
    Ok(frames)
}

/// For speech recognition: 16 kHz mono WAV.
/// The file's container (ffprobe's format_name: mpegts, mov,mp4,m4a,3gp,3g2,mj2, matroska,webm…). None when unreadable
pub async fn container(tools: &Toolbox, p: &Path) -> Option<String> {
    let mut c = tools.command(Tool::Ffprobe).ok()?;
    c.args(["-v", "error", "-show_entries", "format=format_name", "-of", "default=nw=1:nk=1"]).arg(p);
    let out = run_ok(c).await.ok()?;
    Some(String::from_utf8_lossy(&out).trim().to_string()).filter(|s| !s.is_empty())
}

/// After a live recording stops, copy the raw data straight (`-c copy`, no re-encode) into a file that plays and seeks properly in `dir`:
/// the MPEG-TS yt-dlp has ffmpeg record, the segments NexusVL's own M3U8 engine stitched together, radio streams (MP3 / AAC with no file header),
/// and files ended directly and left unfinished (the last bit of broken data is dropped). `audio` is a separately recorded audio track (when M3U8 audio is a separate stream).
/// The extension is decided by content: .mp4 with video, .mp3 for MP3, .m4a for AAC, .mka for other audio; a rare codec that won't fit in MP4 becomes .mkv.
pub async fn tidy_recording(tools: &Toolbox, raw: &Path, audio: Option<&Path>, dir: &Path, stem: &str) -> Result<PathBuf> {
    // No ffmpeg (on mobile): TS / fMP4 recorded by the M3U8 engine is remuxed in Rust (engine/remux.rs)
    if !tools.has(Tool::Ffmpeg) {
        return crate::engine::remux::tidy_recording(raw, audio, dir, stem).await;
    }
    let p = probe(tools, raw).await.context(tr!("Couldn't read the recorded part"))?;
    let video = p.vcodec.is_some() && p.width.unwrap_or(0) > 0;
    let acodec = match audio {
        Some(a) => probe(tools, a).await.ok().and_then(|x| x.acodec),
        None => p.acodec.clone(),
    };
    if !video && acodec.is_none() {
        bail!(tr!("The recorded part has no video or audio"));
    }
    let aac = acodec.as_deref() == Some("aac");
    let ext = if video {
        "mp4"
    } else {
        match acodec.as_deref() {
            Some("mp3") => "mp3",
            Some("aac") => "m4a",
            _ => "mka",
        }
    };
    tokio::fs::create_dir_all(dir).await?;
    let stem = crate::util::safe_name(stem);
    let stem = if stem.trim().is_empty() { tr!("Recording§file name for a live recording when there is no title") } else { stem };
    // Try once by content (AAC in MP4 needs the audio's container converted), then retry without the conversion, then put it in Matroska (which holds any codec)
    let mut tries: Vec<(&str, bool)> = vec![(ext, aac && matches!(ext, "mp4" | "m4a"))];
    if aac && matches!(ext, "mp4" | "m4a") {
        tries.push((ext, false));
    }
    tries.push((if video { "mkv" } else { "mka" }, false));
    let mut last = String::new();
    for (ext, bsf) in tries {
        let out = crate::util::unique_path(dir.join(format!("{stem}.{ext}")));
        let guard = crate::tasks::Partial::new(&out);
        let mut c = tools.command(Tool::Ffmpeg)?;
        c.args(["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-fflags", "+genpts+discardcorrupt", "-i"]).arg(raw);
        match audio {
            Some(a) => {
                c.arg("-i").arg(a).args(["-map", "0:v:0?", "-map", "1:a:0"]);
            }
            None if video => {
                c.args(["-map", "0:v:0", "-map", "0:a:0?"]);
            }
            None => {
                c.args(["-map", "0:a:0"]);
            }
        }
        c.args(["-c", "copy"]);
        if bsf {
            c.args(["-bsf:a", "aac_adtstoasc"]);
        }
        if matches!(ext, "mp4" | "m4a") {
            c.args(["-movflags", "+faststart"]);
        }
        c.arg(&out);
        let r = crate::tools::run_full(c, std::time::Duration::from_secs(3600)).await?;
        if r.ok && probe(tools, &out).await.is_ok_and(|q| q.duration.unwrap_or(0.0) > 0.0) {
            guard.keep();
            return Ok(out);
        }
        last = r.stderr.lines().rev().take(3).collect::<Vec<_>>().join(" / ");
    }
    bail!(tr!("Couldn't turn the recorded part into a playable file: {error}", error = last))
}

pub async fn to_wav16k(tools: &Toolbox, src: &Path, out: &Path) -> Result<()> {
    let mut c = tools.command(Tool::Ffmpeg)?;
    c.args(["-hide_banner", "-nostdin", "-y", "-loglevel", "error", "-i"]).arg(src).args(["-vn", "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le"]).arg(out);
    run_ok(c).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn smp(t: f64, scene: f64, luma: f64) -> Sample {
        Sample { t, scene, luma }
    }
    #[test]
    fn scan_output() {
        let out = "frame:0    pts:0       pts_time:0\nlavfi.scene_score=0.000000\nlavfi.signalstats.YAVG=125.305\nframe:1    pts:1       pts_time:0.25\nlavfi.scene_score=0.812\nlavfi.signalstats.YAVG=3.5\n";
        assert_eq!(parse_scan(out), vec![smp(0.0, 0.0, 125.305), smp(0.25, 0.812, 3.5)]);
    }
    #[test]
    fn frame_count() {
        assert_eq!(auto_frames(Some(70.0)), 6);
        assert_eq!(auto_frames(Some(200.0)), 10);
        assert_eq!(auto_frames(Some(3600.0)), 12);
        assert_eq!(auto_frames(None), 8);
    }
    #[test]
    fn picks_cover_whole_video_and_follow_cuts() {
        // 40 seconds, one frame every 0.25 seconds; cuts at 5 and 35 seconds; black from 10 to 12 seconds
        let s: Vec<Sample> = (0..160)
            .map(|i| {
                let t = i as f64 * 0.25;
                let scene = if t == 5.0 { 0.6 } else if t == 35.0 { 0.9 } else { 0.01 };
                let luma = if (10.0..12.0).contains(&t) { 2.0 } else { 120.0 };
                smp(t, scene, luma)
            })
            .collect();
        let t = pick_times(&s, 4, 40.0);
        assert_eq!(t.len(), 4);
        // The first segment (0–10) has a cut: wait 0.5 seconds after it
        assert_eq!(t[0], 5.5);
        // The second segment (10–20) has no cut, so its middle, 15 seconds
        assert_eq!(t[1], 15.0);
        assert_eq!(t[2], 25.0);
        assert_eq!(t[3], 35.5);
        // Every segment gets a frame, covering the whole video (it used to take only the first few cuts)
        assert!(t.windows(2).all(|w| w[0] < w[1]));
    }
    #[test]
    fn picks_skip_black() {
        // The middle segment's exact middle is black: use the nearest normal frame in that segment
        let s: Vec<Sample> = (0..120).map(|i| { let t = i as f64 * 0.25; smp(t, 0.0, if (14.0..16.5).contains(&t) { 3.0 } else { 100.0 }) }).collect();
        let t = pick_times(&s, 3, 30.0);
        assert_eq!(t[1], 13.75);
        // When the picture can't be scanned, split evenly by duration
        assert_eq!(pick_times(&[], 2, 10.0), vec![2.5, 7.5]);
    }
    #[test]
    fn progress() {
        assert_eq!(parse_progress_time("out_time_us=1500000"), Some(1.5));
        assert_eq!(parse_progress_time("frame=10"), None);
    }
    #[test]
    fn targets() {
        assert_eq!(target("ProRes 422").unwrap().0, "mov");
        assert_eq!(target("MP3").unwrap().0, "mp3");
        assert!(target("xyz").is_err());
    }
    #[test]
    fn probe_parse() {
        let v: Value = serde_json::json!({
            "streams":[{"codec_type":"video","codec_name":"h264","width":1920,"height":818},{"codec_type":"audio","codec_name":"aac"}],
            "format":{"duration":"888.0","size":"612000000"}
        });
        let p = parse_probe(&v, Path::new("/a/Sintel.mp4"));
        assert_eq!((p.kind.as_str(), p.width, p.height, p.format.as_str()), ("video", Some(1920), Some(818), "MP4"));
        assert!(can_remux(&p, "MOV"));
        assert!(!can_remux(&p, "WebM"));
    }
    #[test]
    fn rates() {
        assert!((parse_rate("30000/1001").unwrap() - 29.97).abs() < 0.01);
        assert_eq!(parse_rate("25/1"), Some(25.0));
        assert_eq!(parse_rate("0/0"), None);
        let v: Value = serde_json::json!({"streams":[{"codec_type":"video","codec_name":"h264","width":640,"height":360,"avg_frame_rate":"25/1"},{"codec_type":"audio","codec_name":"aac","sample_rate":"44100","channels":2}],"format":{"duration":"6.0"}});
        let p = parse_probe(&v, Path::new("/a/x.mp4"));
        assert_eq!((p.fps, p.sample_rate, p.channels), (Some(25.0), Some(44100), Some(2)));
    }
    #[test]
    fn quality_per_codec() {
        let arg = |f: &str, q: Quality, k: &str| {
            let (_, v) = target_with(f, q).unwrap();
            v.iter().position(|x| x == k).map(|i| v[i + 1].clone())
        };
        assert_eq!(arg("MP4", Quality::High, "-crf").as_deref(), Some("16"));
        assert_eq!(arg("MP4", Quality::Same, "-crf").as_deref(), Some("20"));
        // ProRes has no crf, switch profiles instead
        assert_eq!(arg("ProRes 422", Quality::Small, "-crf"), None);
        assert_eq!(arg("ProRes 422", Quality::Small, "-profile:v").as_deref(), Some("1"));
        assert_eq!(arg("ProRes 422", Quality::High, "-profile:v").as_deref(), Some("3"));
        assert_eq!(arg("WebM", Quality::Small, "-crf").as_deref(), Some("40"));
        assert_eq!(arg("MP3", Quality::High, "-q:a").as_deref(), Some("0"));
        assert_eq!(arg("AAC", Quality::Small, "-b:a").as_deref(), Some("128k"));
        assert_eq!(arg("FLAC", Quality::Small, "-crf"), None);
        assert_eq!(arg("MKV", Quality::High, "-c:v").as_deref(), Some("libx264"));
    }
    #[test]
    fn convert_naming() {
        let p = convert_out_path(Path::new("/nonexistent/a/Sintel.mp4"), "MP4", None).unwrap();
        assert_eq!(p, Path::new("/nonexistent/a/Sintel (converted).mp4"));
        let p = convert_out_path(Path::new("/nonexistent/a/Sintel.mp4"), "ProRes 422", None).unwrap();
        assert_eq!(p, Path::new("/nonexistent/a/Sintel.mov"));
    }
    #[test]
    fn concat_check() {
        let v = |w: u32, fps: f64, a: bool| Probe { kind: "video".into(), vcodec: Some("h264".into()), width: Some(w), height: Some(360), fps: Some(fps), has_audio: a, acodec: a.then(|| "aac".into()), sample_rate: a.then_some(44100), channels: a.then_some(2), ..Default::default() };
        assert!(concat_compatible(&[v(640, 25.0, true), v(640, 25.0, true)]));
        assert!(!concat_compatible(&[v(640, 25.0, true), v(320, 25.0, true)]));
        assert!(!concat_compatible(&[v(640, 25.0, true), v(640, 30.0, true)]));
        assert!(!concat_compatible(&[v(640, 25.0, true), v(640, 25.0, false)]));
    }
    #[test]
    fn trim_labels() {
        assert_eq!(trim_label(0.0), "0.00");
        assert_eq!(trim_label(2.8), "0.02,8");
        assert_eq!(trim_label(83.4), "1.23,4");
        assert_eq!(trim_label(3723.0), "1.02.03");
    }
    /// Phase 3 FIXES item 15 (main-thread addendum): cancelling a running convert in the library (Tauri's task_cancel → cancel_task),
    /// neither ffmpeg nor the child processes it started may be left behind, and the half-written file is deleted too (tasks::Partial)
    #[tokio::test]
    async fn cancel_conversion_leaves_no_ffmpeg() {
        use crate::tools::testkit;
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let pidf = dir.path().join("ffmpeg.pid");
        // A fake ffprobe: a 10-second H.264 video; a fake ffmpeg: writes a little into the output file, then starts a child process that waits forever
        let json = r#"{"streams":[{"codec_type":"video","codec_name":"h264","width":640,"height":360}],"format":{"duration":"10.0","size":"1000"}}"#;
        testkit::fake(&bin, "ffprobe", &format!("echo '{json}'"), &format!("Write-Output '{json}'"));
        let ff = testkit::fake(
            &bin,
            "ffmpeg",
            &format!("for a; do last=\"$a\"; done\necho partial > \"$last\"\n{}", testkit::sh_wait_child(&pidf)),
            &format!("[IO.File]::WriteAllText($args[-1], 'partial')\n{}", testkit::ps_wait_child(&pidf)),
        );
        let paths = crate::config::Paths::portable(&dir.path().join("home"));
        paths.ensure().unwrap();
        let core = crate::Core::open(crate::Options { paths, sidecar_dir: None, restore: false }).await.unwrap();
        core.patch_settings(&serde_json::json!({"ffmpegPath": ff.display().to_string()})).unwrap();
        let src = dir.path().join("in.mov");
        std::fs::write(&src, b"x").unwrap();
        let out = convert_out_path(&src, "MP4", None).unwrap();
        let id = core.new_task_id();
        let (c2, tools, src2) = (core.clone(), core.toolbox(), src.clone());
        let run = tokio::spawn(async move {
            c2.run_task_as(id, "convert", "in.mov → MP4".into(), None, |_rep| async move {
                let p = convert(&tools, &src2, "MP4", None, vec![], |_| {}).await?;
                Ok(serde_json::json!({"path": p}))
            })
            .await
        });
        let pids = testkit::read_pids(&pidf).await;
        assert!(out.exists(), "the convert started writing output");
        assert!(core.cancel_task(id));
        let r = tokio::time::timeout(std::time::Duration::from_secs(5), run).await.expect("cancel must take effect at once").unwrap();
        assert!(r.is_err());
        for pid in pids {
            assert!(testkit::gone(pid).await, "process {pid} is still there after the cancel");
        }
        assert!(!out.exists(), "the half-written file must be deleted");
    }

    #[test]
    fn wave_peaks() {
        let raw: Vec<u8> = [0i16, 100, -200, 50, 16000, -8000, 0, 0].iter().flat_map(|x| x.to_le_bytes()).collect();
        let p = bucket_peaks(&raw, 4);
        assert_eq!(p.len(), 4);
        assert_eq!(p[2], 1.0);
        assert!((p[1] - 200.0 / 16000.0).abs() < 1e-4);
        assert_eq!(p[3], 0.0);
        assert_eq!(bucket_peaks(&[], 3), vec![0.0; 3]);
    }

    #[test]
    fn silence_parse_and_keep() {
        let err = "[silencedetect @ 000] silence_start: 1.5\n[silencedetect @ 000] silence_end: 3.25 | silence_duration: 1.75\n\
                   [silencedetect @ 000] silence_start: 8\n[silencedetect @ 000] silence_end: 9.5 | silence_duration: 1.5\n";
        let s = parse_silence(err);
        assert_eq!(s, vec![Silence { start: 1.5, end: 3.25 }, Silence { start: 8.0, end: 9.5 }]);
        // Trailing unclosed silence runs to EOF.
        let s2 = parse_silence("silence_start: 7\n");
        assert_eq!(s2, vec![Silence { start: 7.0, end: f64::INFINITY }]);

        // 10s video, silences 2-4 and 8-9, pad 0.5 → speech (0,2),(4,8),(9,10)
        // padded → (0,2.5),(3.5,8.5),(8.5,10) → merged (0,2.5),(3.5,10).
        let k = keep_ranges(10.0, &[Silence { start: 2.0, end: 4.0 }, Silence { start: 8.0, end: 9.0 }], 0.5);
        assert_eq!(k, vec![(0.0, 2.5), (3.5, 10.0)]);
        // Pad merges neighbouring speech when the silence is shorter than 2*pad.
        let k2 = keep_ranges(10.0, &[Silence { start: 4.9, end: 5.1 }], 0.5);
        assert_eq!(k2, vec![(0.0, 10.0)]);
        // Infinity tail clamps to duration.
        let k3 = keep_ranges(10.0, &[Silence { start: 8.0, end: f64::INFINITY }], 0.0);
        assert_eq!(k3, vec![(0.0, 8.0)]);
        assert!(keep_ranges(0.0, &[], 0.5).is_empty());
    }
}
