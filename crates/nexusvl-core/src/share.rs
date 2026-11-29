//! Share to Agent: turn a video into material an AI can read directly.
//!
//! Download (720p is enough) → transcript (platform subtitles first, local recognition otherwise) → key frames (scene changes plus evenly spaced fill)
//! → pack into `context.md` + `frames/*.jpg` + `meta.json` → put on the clipboard (text + image files).
//! The user pastes it into any AI chat box; the agent doesn't have to watch the video itself.

use crate::model::AddRequest;
use crate::queue::Core;
use crate::subtitle::{self, Cue};
use crate::util::clock;
use anyhow::{anyhow, Result};
use serde::Serialize;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize)]
pub struct Bundle {
    pub dir: PathBuf,
    pub markdown: String,
    pub frames: Vec<PathBuf>,
    pub asset_id: i64,
    pub transcript_source: Option<String>,
    pub copied: bool,
}

#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(default)]
pub struct ShareOpts {
    pub url: Option<String>,
    pub asset_id: Option<i64>,
    pub page_title: Option<String>,
    pub max_frames: Option<usize>,
    pub language: Option<String>,
    /// Put it on the clipboard (agents calling it usually don't need this)
    pub copy: bool,
    pub headers: std::collections::BTreeMap<String, String>,
    /// This site's cookies and User-Agent brought by the browser extension. Same rule as downloading: only for this one download by URL (handed to the download job),
    /// not into the job record or the error text, not saved to disk. The AI-assistant route (the share_video tool) doesn't accept these two fields (agent.rs builds them itself, left empty)
    pub cookies: Vec<crate::login::Cookie>,
    pub user_agent: Option<String>,
    /// For a multi-video post, send only the n-th (starting from 1, yt-dlp `--playlist-items`): brought when the extension has compared which one it is on the page (content.js's verify)
    pub playlist_item: Option<u32>,
}

/// The transcript is one paragraph per ~30 seconds, with timestamps.
pub fn paragraphs(cues: &[Cue]) -> String {
    let mut out = String::new();
    let mut start: Option<f64> = None;
    let mut buf = String::new();
    for c in cues {
        if start.is_none() {
            start = Some(c.start);
        }
        if !buf.is_empty() {
            buf.push(' ');
        }
        buf.push_str(c.text.trim());
        if c.end - start.unwrap() >= 30.0 {
            out.push_str(&format!("[{}] {}\n\n", clock(start.unwrap()).max("0:00".into()), buf));
            buf.clear();
            start = None;
        }
    }
    if !buf.is_empty() {
        out.push_str(&format!("[{}] {}\n", clock(start.unwrap_or(0.0)).max("0:00".into()), buf));
    }
    out
}

pub struct Meta<'a> {
    pub site: &'a str,
    pub title: &'a str,
    pub uploader: &'a str,
    pub dur: Option<f64>,
    pub url: &'a str,
    pub desc: &'a str,
}

/// “Send to AI”’s context.md. Written in the interface language (the user pastes it into their own AI chat box)
pub fn markdown(m: &Meta, transcript: Option<&str>, frame_times: &[f64]) -> String {
    use crate::tr;
    let mut s = String::new();
    // The site name is shown in the interface language (what's stored is the original text: Chrome); say “a web page” when there's no site name.
    // The spaces around “from {site}” were there originally; a CJK site name keeps them, so the CJK display is character-for-character unchanged
    let site = if m.site.is_empty() { tr!("a web page§context.md opening “This is a video from…” when there is no site name") } else { crate::i18n::dynamic(m.site) };
    let n = frame_times.len();
    // Whether there's a duration and an author: four whole sentences, never fragments (docs/I18N.md 2.3)
    let intro = match (m.dur, m.uploader.is_empty()) {
        (None, true) => tr!("This is a video from {site}. Below are its transcript and {n} key frames, so you can understand it without opening the video.", site = site, n = n),
        (Some(d), true) => tr!("This is a {dur} video from {site}. Below are its transcript and {n} key frames, so you can understand it without opening the video.", site = site, dur = clock(d), n = n),
        (None, false) => tr!("This is a video from {site} by {uploader}. Below are its transcript and {n} key frames, so you can understand it without opening the video.", site = site, uploader = m.uploader, n = n),
        (Some(d), false) => tr!("This is a {dur} video from {site} by {uploader}. Below are its transcript and {n} key frames, so you can understand it without opening the video.", site = site, dur = clock(d), uploader = m.uploader, n = n),
    };
    s.push_str(&intro);
    s.push_str("\n\n");
    s.push_str(&format!("- {}\n- {}\n", tr!("Title: {title}", title = m.title), tr!("Link: {url}", url = m.url)));
    if !m.desc.trim().is_empty() {
        let d: String = m.desc.trim().chars().take(600).collect();
        s.push_str(&format!("- {}\n", tr!("Description: {text}", text = d.replace('\n', " "))));
    }
    s.push_str(&format!("\n## {}\n\n", tr!("Transcript§context.md subheading")));
    match transcript {
        Some(t) if !t.trim().is_empty() => s.push_str(t),
        _ => {
            s.push_str(&tr!("(This video has no recognizable speech)"));
            s.push('\n');
        }
    }
    if !frame_times.is_empty() {
        let ts: Vec<String> = frame_times.iter().map(|t| clock(*t).max("0:00".into())).collect();
        s.push_str(&format!("\n## {}\n\n{}\n", tr!("Key frames§context.md subheading"), tr!("The attached images are in time order, taken at {times}.", times = crate::i18n::join(&ts))));
    }
    s
}

/// “Send to AI”’s download job for itself: if it's dropped (cancelled) before the result arrives, cancel the job too.
struct JobGuard {
    core: Core,
    id: u64,
    armed: bool,
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = self.core.act(self.id, crate::model::JobAction::Cancel);
        }
    }
}

pub async fn share(core: &Core, o: ShareOpts, on: impl Fn(f64, &str)) -> Result<Bundle> {
    use crate::tr;
    // 1. Get the material (each step's wording is for people: the extension card, the progress on screen)
    on(0.02, &tr!("Downloading the video"));
    let asset_id = match (o.asset_id, &o.url) {
        (Some(id), _) => id,
        (None, Some(url)) => {
            // Already downloaded ones are used directly. Not so when only “the n-th video in the post” is given: a post's several videos are recorded in the library under the same post address, and what's found might be a different one
            let have = if o.playlist_item.is_some() { None } else { core.lib.find_by_url(url, true)?.filter(|a| a.kind == "video") };
            match have {
                Some(a) => a.id,
                None => {
                    let job = core.add(AddRequest {
                        url: url.clone(),
                        quality: Some("720p".into()),
                        format: Some("MP4".into()),
                        page_title: o.page_title.clone(),
                        headers: o.headers.clone(),
                        // The extension's sign-in state goes to the download job (the queue side doesn't write it into queue.json or the job record)
                        cookies: o.cookies.clone(),
                        user_agent: o.user_agent.clone(),
                        playlist_item: o.playlist_item,
                        origin: Some("share".into()),
                        ..Default::default()
                    })?;
                    // When the user cancels “Send to AI” midway this future gets dropped, so stop the download opened for it while we're at it
                    let mut guard = JobGuard { core: core.clone(), id: job.id, armed: true };
                    let done = core.wait(job.id).await?;
                    // Read back as a list (a multi-video post with no entry specified): the job stops at “choose an entry”. Not keeping it: the guard hasn't released yet, so on return it's cancelled and removed from the list
                    if done.choose {
                        return Err(anyhow!(tr!("This post has {n} videos, and it's not clear which one to send to AI. Click “Send to AI” on that video on the page, or choose and download it in NexusVL first, then send it to AI from your Library",
                            n = done.entries.len()
                        )));
                    }
                    guard.armed = false;
                    done.asset_id.ok_or_else(|| anyhow!(done.err.unwrap_or_else(|| tr!("The video didn't download"))))?
                }
            }
        }
        _ => return Err(anyhow!(tr!("Needs a link or a library item"))),
    };
    let a = core.lib.get(asset_id)?.ok_or_else(|| anyhow!(tr!("Item not found")))?;

    // 2. Transcript
    on(0.45, &tr!("Preparing the transcript"));
    let src_url = if a.page.is_empty() { a.url.clone() } else { a.page.clone() };
    let work = core.paths.work.join(format!("share-subs-{asset_id}"));
    let (cues, source) = match subtitle::platform(core, &src_url, o.language.as_deref(), &work).await {
        Ok((c, _)) => (c, Some("platform".to_string())),
        Err(_) => match subtitle::whisper(core, &a.path, o.language.as_deref(), &core.settings().whisper_model, |p| on(0.45 + p * 0.3, &tr!("Transcribing the speech"))).await {
            Ok((c, _)) => (c, Some("faster-whisper".to_string())),
            Err(e) => {
                tracing::warn!("share: no transcript: {e}");
                (vec![], None)
            }
        },
    };
    if !cues.is_empty() {
        core.lib.set_transcript(asset_id, &subtitle::to_txt(&cues))?;
    }

    // 3. Key frames
    on(0.8, &tr!("Extracting key frames"));
    // After truncation the end may be a space or a dot (Windows strips it silently, and the directory names then don't match), so clean up again after truncating
    let slug = crate::util::safe_name(&crate::util::safe_name(&a.title).chars().take(40).collect::<String>());
    let dir = core.paths.shares.join(format!("{}-{slug}", crate::util::now_ms()));
    let frames = crate::ffmpeg::keyframes(&core.toolbox(), &a.path, &dir.join("frames"), o.max_frames.map(|n| n.clamp(1, crate::ffmpeg::MAX_FRAMES)).unwrap_or_else(|| crate::ffmpeg::auto_frames(a.duration)), a.duration).await?;

    // 4. Pack
    let para = paragraphs(&cues);
    let md = markdown(
        &Meta { site: &a.src, title: &a.title, uploader: &a.uploader, dur: a.duration, url: &src_url, desc: &a.desc },
        Some(&para).filter(|p| !p.is_empty()).map(|s| s.as_str()),
        &frames.iter().map(|(t, _)| *t).collect::<Vec<_>>(),
    );
    tokio::fs::write(dir.join("context.md"), &md).await?;
    if !cues.is_empty() {
        tokio::fs::write(dir.join("transcript.srt"), subtitle::to_srt(&cues)).await?;
    }
    let meta = serde_json::json!({
        "title": a.title, "platform": a.src, "uploader": a.uploader, "duration": a.duration,
        "url": src_url, "frames": frames.iter().map(|(t, p)| serde_json::json!({"time": t, "file": p.file_name().map(|f| f.to_string_lossy().to_string())})).collect::<Vec<_>>(),
        "transcript_source": source,
    });
    tokio::fs::write(dir.join("meta.json"), serde_json::to_vec_pretty(&meta)?).await?;
    let frame_paths: Vec<PathBuf> = frames.into_iter().map(|(_, p)| p).collect();

    // 5. Clipboard
    let copied = if o.copy { copy_bundle(&md, &frame_paths).is_ok() } else { false };
    on(1.0, &tr!("Done§progress wording when “Send to AI” has finished preparing"));
    Ok(Bundle { dir, markdown: md, frames: frame_paths, asset_id, transcript_source: source, copied })
}

/// Put the text in text/plain and text/html, the key frames as a file list; pasting into an AI chat box brings both along.
#[cfg(feature = "clipboard")]
pub fn copy_bundle(md: &str, frames: &[PathBuf]) -> Result<()> {
    use clipboard_rs::{Clipboard, ClipboardContent, ClipboardContext};
    if crate::clipboard::writes_disabled() {
        tracing::info!("The CAPTAE_TEST_NO_CLIPBOARD test switch is on: “Send to AI” didn't write the system clipboard (text {} chars, key frames {} images)", md.chars().count(), frames.len());
        return Ok(());
    }
    let ctx = ClipboardContext::new().map_err(|e| anyhow!("{e}"))?;
    let files: Vec<String> = frames.iter().map(|p| p.display().to_string()).collect();
    let html = format!("<pre>{}</pre>", md.replace('&', "&amp;").replace('<', "&lt;"));
    ctx.set(vec![ClipboardContent::Text(md.to_string()), ClipboardContent::Html(html), ClipboardContent::Files(files)]).map_err(|e| anyhow!("{e}"))?;
    Ok(())
}

#[cfg(not(feature = "clipboard"))]
pub fn copy_bundle(_: &str, _: &[PathBuf]) -> Result<()> {
    Err(anyhow!(crate::tr!("This version doesn't support the clipboard")))
}

/// The extension card's “Copy again”: put the text and key frames back on the clipboard from the job result (how `Bundle` serializes).
pub fn recopy(result: &serde_json::Value) -> Result<()> {
    let md = result.get("markdown").and_then(|v| v.as_str()).ok_or_else(|| anyhow!(crate::tr!("The prepared material can't be found anymore")))?;
    let frames: Vec<PathBuf> = result.get("frames").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|p| p.as_str()).map(PathBuf::from).filter(|p| p.exists()).collect()).unwrap_or_default();
    copy_bundle(md, &frames)
}

/// Key-frame thumbnails for the extension card: each scaled to 160 wide, then turned into a data URL.
/// A single message a Native Messaging host sends to the extension can't exceed 1 MB, and the originals are too big.
pub async fn frame_thumbs(tools: &crate::tools::Toolbox, frames: &[PathBuf]) -> Vec<String> {
    use base64::Engine;
    let mut out = vec![];
    for f in frames.iter().take(12) {
        let Ok(mut c) = tools.command(crate::tools::Tool::Ffmpeg) else { break };
        c.args(["-hide_banner", "-nostdin", "-loglevel", "error", "-i"]).arg(f).args(["-frames:v", "1", "-vf", "scale=160:-2", "-q:v", "6", "-f", "image2", "-c:v", "mjpeg", "pipe:1"]);
        match crate::tools::run_ok(c).await {
            Ok(b) if !b.is_empty() && b.len() < 60_000 => out.push(format!("data:image/jpeg;base64,{}", base64::engine::general_purpose::STANDARD.encode(b))),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Integration item 2: the “Send to AI” sent by the extension carries this site's cookies and User-Agent, handed to the download-by-URL step
    /// (yt-dlp gets a temporary --cookies file), values don't go into the job record or the error text, and the temp file is deleted afterwards;
    /// the AI-assistant route (the share_video tool) doesn't accept these two fields, and passes them through empty even if given
    #[cfg(unix)]
    #[tokio::test]
    async fn share_carries_browser_login() {
        let dir = tempfile::tempdir().unwrap();
        let calls = dir.path().join("calls.txt");
        let fake = dir.path().join("yt-dlp");
        // Fake yt-dlp: records the arguments; if --cookies is passed, records that file's contents too; reports the URL as unsupported when reading info (“Send to AI” stops at the download step)
        crate::tools::testkit::write_script(
            &fake,
            &format!(
                "#!/bin/sh\nfor a; do case \"$a\" in --list-impersonate-targets) exit 0;; esac; done\necho \"ARGS $*\" >> '{c}'\nprev=\"\"\nfor a; do if [ \"$prev\" = \"--cookies\" ]; then cat \"$a\" >> '{c}'; fi; prev=\"$a\"; done\necho 'ERROR: Unsupported URL: https://example.com/v/1' >&2\nexit 1\n",
                c = calls.display()
            ),
        );
        let paths = crate::config::Paths::portable(&dir.path().join("home"));
        paths.ensure().unwrap();
        let core = Core::open(crate::queue::Options { paths: paths.clone(), sidecar_dir: None, restore: false }).await.unwrap();
        core.patch_settings(&serde_json::json!({"ytdlpPath": fake.display().to_string(), "ffmpegPath": "/nonexistent/nexusvl-test/ffmpeg", "proxyMode": "none"})).unwrap();
        let ck = |v: &str| serde_json::json!({"name": "sid", "value": v, "domain": ".example.com", "path": "/", "secure": true, "httpOnly": true, "hostOnly": false});
        let chrome = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/142.0.0.0 Safari/537.36";
        // This is the JSON the extension and the local control endpoint /v1/share receive
        let o: ShareOpts = serde_json::from_value(serde_json::json!({"url": "https://example.com/v/1", "page_title": "Example", "cookies": [ck("share-secret-1")], "user_agent": chrome})).unwrap();
        assert_eq!((o.cookies.len(), o.user_agent.as_deref()), (1, Some(chrome)));
        assert!(!format!("{o:?}").contains("share-secret-1"), "the value isn't visible even when printed");
        assert!(share(&core, o, |_, _| {}).await.is_err());
        let log = std::fs::read_to_string(&calls).unwrap();
        assert!(log.contains("--cookies") && log.contains("share-secret-1"), "the download step must carry the cookies the extension gave: {log}");
        let jobs = core.jobs();
        assert_eq!(jobs.len(), 1);
        let j = &jobs[0];
        assert!(j.state == crate::model::JobState::Failed && j.log.iter().any(|l| l.1.contains("The browser extension provided your sign-in for this site")));
        let snap = serde_json::to_string(j).unwrap();
        assert!(!snap.contains("share-secret-1") && !format!("{:?}", j.log).contains("share-secret-1"), "the value doesn't go into the job record or the error text");
        let left: Vec<_> = std::fs::read_dir(crate::login::auth_dir(&paths)).map(|r| r.flatten().map(|e| e.path()).collect()).unwrap_or_default();
        assert!(left.is_empty(), "the temporary cookies file is deleted afterwards: {left:?}");
        // AI assistant (MCP's share_video): passes cookies through empty even if given
        std::fs::write(&calls, "").unwrap();
        let r = crate::agent::call(&core, "test", "share_video", serde_json::json!({"url": "https://example.com/v/2", "cookies": [ck("ai-secret-2")], "user_agent": chrome})).await;
        assert!(r.is_err());
        let log = std::fs::read_to_string(&calls).unwrap();
        assert!(log.contains("ARGS") && !log.contains("--cookies") && !log.contains("ai-secret-2"), "the AI-assistant route doesn't accept cookies: {log}");
    }
    /// Multi-video post: when the extension says which one (after comparing which it is on the page), download only that one (yt-dlp gets --playlist-items);
    /// when it doesn't, what's read back is a list and the job stops at “choose an entry”: cancel it, remove it from the list, and report the reason clearly.
    /// It used to report “the video didn't download” and leave a job stuck at “choose an entry” in NexusVL (pre-release review item 1)
    #[cfg(unix)]
    #[tokio::test]
    async fn share_multi_video_post() {
        let dir = tempfile::tempdir().unwrap();
        let calls = dir.path().join("calls.txt");
        let fake = dir.path().join("yt-dlp");
        let entry = |id: &str, n: u32| format!(r#"{{"id":"{id}","title":"Video {n}","duration":3,"ext":"mp4","playlist_index":{n},"width":320,"height":240,"formats":[{{"format_id":"18","url":"https://video.example/{id}.mp4","ext":"mp4","vcodec":"avc1","acodec":"mp4a","width":320,"height":240}}]}}"#);
        let list = format!(r#"{{"_type":"playlist","id":"100","title":"Two videos","entries":[{},{}]}}"#, entry("a1", 1), entry("a2", 2));
        let one = format!(r#"{{"_type":"playlist","id":"100","title":"Two videos","entries":[{}]}}"#, entry("a2", 2));
        // Fake yt-dlp: reading (-J) without --playlist-items returns the list of two videos, with it returns that one from the list; downloading errors (Send to AI stops at the download step)
        crate::tools::testkit::write_script(
            &fake,
            &format!(
                "#!/bin/sh\nfor a; do case \"$a\" in --list-impersonate-targets) exit 0;; esac; done\necho \"ARGS $*\" >> '{c}'\ncase \"$*\" in\n  *-J*--playlist-items*) echo '{one}'; exit 0;;\n  *-J*) echo '{list}'; exit 0;;\nesac\necho 'ERROR: unable to download video data: HTTP Error 404: Not Found' >&2\nexit 1\n",
                c = calls.display()
            ),
        );
        let paths = crate::config::Paths::portable(&dir.path().join("home"));
        paths.ensure().unwrap();
        let core = Core::open(crate::queue::Options { paths: paths.clone(), sidecar_dir: None, restore: false }).await.unwrap();
        core.patch_settings(&serde_json::json!({"ytdlpPath": fake.display().to_string(), "ffmpegPath": "/nonexistent/nexusvl-test/ffmpeg", "proxyMode": "none"})).unwrap();

        // No entry given: report the reason, leave no job behind
        let o: ShareOpts = serde_json::from_value(serde_json::json!({"url": "https://example.com/post/100"})).unwrap();
        let e = share(&core, o, |_, _| {}).await.unwrap_err().to_string();
        assert!(e.contains("2 videos") && !e.contains("didn't download"), "{e}");
        assert!(core.jobs().is_empty(), "a job stuck at “choose an entry” must be removed: {:?}", core.jobs().iter().map(|j| (j.id, j.state, j.choose)).collect::<Vec<_>>());

        // The 2nd one given (this is how the JSON from the extension via the host looks): read and download only that one
        std::fs::write(&calls, "").unwrap();
        let o: ShareOpts = serde_json::from_value(serde_json::json!({"url": "https://example.com/post/100", "playlist_item": 2})).unwrap();
        assert_eq!(o.playlist_item, Some(2));
        assert!(share(&core, o, |_, _| {}).await.is_err());
        let log = std::fs::read_to_string(&calls).unwrap();
        let lines: Vec<&str> = log.lines().collect();
        assert!(lines.len() >= 2 && lines.iter().all(|l| l.contains("--playlist-items 2")), "both reading and downloading must carry --playlist-items 2: {log}");
        let jobs = core.jobs();
        assert_eq!(jobs.len(), 1);
        assert!(!jobs[0].choose && jobs[0].req.playlist_item == Some(2) && jobs[0].state == crate::model::JobState::Failed, "{:?}", (jobs[0].choose, jobs[0].state));
    }
    #[test]
    fn md() {
        let cues = vec![Cue { start: 0.0, end: 12.0, text: "a".into() }, Cue { start: 12.0, end: 31.0, text: "b".into() }, Cue { start: 31.0, end: 40.0, text: "c".into() }];
        let p = paragraphs(&cues);
        assert_eq!(p, "[0:00] a b\n\n[0:31] c\n");
        let m = markdown(&Meta { site: "YouTube", title: "Sintel", uploader: "Blender", dur: Some(888.0), url: "https://y/1", desc: "" }, Some(&p), &[12.0, 60.0]);
        assert!(m.starts_with("This is a 14:48 video from YouTube by Blender. "));
 assert!(m.contains("0:12, 1:00"));
    }
    /// “Send to AI”’s context.md follows the interface language: site name, singular/plural, subheadings
    #[test]
    fn md_follows_language() {
        crate::i18n::with_lang(crate::i18n::Lang::En, || {
        let m = markdown(&Meta { site: "Bilibili", title: "Sintel", uploader: "", dur: Some(888.0), url: "https://b/1", desc: "" }, None, &[12.0]);
            assert!(m.starts_with("This is a 14:48 video from Bilibili. Below are its transcript and 1 key frame, so you can"), "{m}");
            assert!(m.contains("- Title: Sintel\n- Link: https://b/1\n") && m.contains("## Transcript") && m.contains("(This video has no recognizable speech)"), "{m}");
            assert!(m.contains("## Key frames\n\nThe attached images are in time order, taken at 0:12."), "{m}");
        });
    }
}
