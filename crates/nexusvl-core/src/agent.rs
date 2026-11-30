//! Agent tools: tool definitions and dispatch shared by the MCP server and the local control interface.
//!
//! Two permission levels:
//! - Normal mode: only validated arguments are accepted, missing values are filled in automatically, and results never overwrite existing files
//!   (if `output` is given and the file already exists, the call fails with OUTPUT_EXISTS)
//! - Advanced mode (turned on by hand in Settings): also accepts `ffmpeg_args` / `ytdlp_args` / `aria2_args` / `aria2_threads`,
//!   passed straight through to the underlying tools; when convert / trim / subtitle get a full `output`, `overwrite: true` can be passed to replace an existing file.
//!   Meant for agents like Pi Agent that can tune and retry arguments themselves
//!
//! Every call is recorded in the library's agent_calls table; the “What the AI did recently” view in the app reads it.

use crate::ffmpeg::TrimOpts;
use crate::model::{AddRequest, Event, JobState};
use crate::queue::Core;
use crate::subtitle::{Source, SubOpts};
use crate::tr;
use anyhow::{anyhow, bail, Result};
use serde::Serialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize)]
pub struct CallRecord {
    pub id: i64,
    pub at: i64,
    pub who: String,
    pub tool: String,
    pub args: Value,
    /// run / ok / err
    pub st: String,
    pub res: Option<Value>,
    pub ms: Option<i64>,
}

pub struct ToolDef {
    pub name: &'static str,
    /// The human-readable description shown in the app (design mock “What the AI can do”). The stored value is the English source (marked with tr_key! in the table);
    /// it is translated for display with `i18n::dynamic` (the title AI clients see too, see mcp.rs)
    pub label: &'static str,
    /// Description shown to the AI: English only, not tied to the interface language (docs/I18N.md section 1)
    pub description: &'static str,
    pub schema: fn() -> Value,
    /// Read-only tool (MCP annotations.readOnlyHint)
    pub read_only: bool,
}

/// The name shown in the app: library_query → nexusvl.library.query, library_add_tag → nexusvl.library.add_tag
/// (only the first underscore becomes a dot, matching the design mock)
pub fn display_name(n: &str) -> String {
    format!("nexusvl.{}", n.replacen('_', ".", 1))
}

/// Whether the user turned this tool off individually. `tools_off` stores the app-facing names; older versions stored forms like nexusvl.library.add.tag, both are recognized.
pub fn tool_off(s: &crate::config::Settings, name: &str) -> bool {
    s.tools_off.iter().any(|o| tool(o).map(|t| t.name == name).unwrap_or(false))
}

/// The shape handed to the AI when a tool fails: `{"error": UPPERCASE_CODE, "message": one sentence (follows the interface language)}`; download-type failures also carry
/// `code` (error code, see errors.rs), `action` (next step in the app), `next` (next step for the AI), `raw` (original text).
pub fn error_json(e: &anyhow::Error) -> Value {
    let (tag, message) = split_error(&e.to_string());
    let mut v = json!({"error": tag, "message": message});
    if let Some(f) = crate::errors::failure_in(e) {
        for (k, x) in f.to_json().as_object().into_iter().flatten() {
            if k != "message" {
                v[k] = x.clone();
            }
        }
    }
    v
}

/// "ACCESS_OFF: the user turned off…" → ("ACCESS_OFF", "the user turned off…"); messages without a code count as FAILED.
pub fn split_error(msg: &str) -> (String, String) {
    match msg.split_once(": ") {
        Some((c, m)) if !c.is_empty() && c.chars().all(|x| x.is_ascii_uppercase() || x == '_') => (c.to_string(), m.to_string()),
        _ => ("FAILED".into(), msg.to_string()),
    }
}

// Tool and parameter descriptions shown to the AI are English only, not tied to the interface language (docs/I18N.md section 1)
fn target_props() -> Value {
    json!({
        "path": {"type": "string", "description": "Local file path"},
        "asset_id": {"type": "integer", "description": "Id of an item in the NexusVL library (from library_query)"}
    })
}

fn merge(a: Value, b: Value) -> Value {
    let mut a = a;
    if let (Some(x), Some(y)) = (a.as_object_mut(), b.as_object()) {
        for (k, v) in y {
            x.insert(k.clone(), v.clone());
        }
    }
    a
}

fn adv_ffmpeg() -> Value {
    json!({"ffmpeg_args": {"type": "array", "items": {"type": "string"}, "description": "[Advanced mode] Extra ffmpeg arguments, added before the output file"}})
}

/// `what`: what the result file is (output file / subtitle file), written into the English description shown to the AI
fn output_props(what: &str) -> Value {
    json!({
        "output": {"type": "string", "description": format!("Full path of the {what}, including the file name. If left out, it's named automatically and saved next to the original file or in output_dir. If this file already exists, the call fails with OUTPUT_EXISTS; in normal mode NexusVL never overwrites files")},
        "overwrite": {"type": "boolean", "default": false, "description": "[Advanced mode] Overwrite the file given in output if it already exists (the original file itself can never be overwritten)"}
    })
}

pub const TOOLS: &[ToolDef] = &[
    ToolDef {
        name: "download",
        label: crate::tr_key!("Download videos, music or images"),
        description: "Download a video, audio or image from a web page to the user's computer and add it to the NexusVL library. YouTube, Bilibili and 1500+ other sites go through yt-dlp, direct media links through aria2 with multiple connections, and M3U8 streams are merged into an MP4 automatically. By default it waits for the download to finish and returns the file path.",
        read_only: false,
        schema: || {
            json!({
                "type": "object",
                "properties": {
                    "url": {"type": "string", "description": "Video page URL, direct media link or m3u8 URL"},
                    "resolution": {"type": "string", "description": "Maximum resolution, such as 1080p or 720p. Leave it out for the best available"},
                    "format": {"type": "string", "description": "MP4 / WebM / MKV; for audio only, MP3 / AAC / FLAC", "default": "MP4"},
                    "audio_only": {"type": "boolean", "default": false},
                    "output_dir": {"type": "string", "description": "Folder to save to. Leave it out to save by type to Movies / Music / Pictures › NexusVL"},
                    "preset": {"type": "string", "description": "Process the file with one of the user's presets (see preset_list)"},
                    "wait": {"type": "boolean", "default": true, "description": "Wait for the download to finish before returning. With false, the job id is returned right away"},
                    "items": {"type": "array", "items": {"type": "string"}, "description": "Entries to download from a playlist or a post with several videos: the entries[].id or the number n returned earlier, or [\"all\"] for all of them. If left out and the link is a list, the call first returns status=choose with entries, so you (or the user) can choose"},
                    "record_live": {"type": "boolean", "default": false, "description": "If the link is a live stream in progress, record it from now on. Recording stops automatically after max_minutes, the recorded part is saved as a playable file in the library, and its path is returned (it also returns early if the stream ends or the user clicks “Stop and save” in NexusVL). Without it, a live stream stops the download with error code live"},
                    "max_minutes": {"type": "number", "exclusiveMinimum": 0, "maximum": 180, "default": 10, "description": "Maximum length in minutes when recording a live stream (record_live: true). Decimals are allowed. Defaults to 10 minutes, at most 180; more than 180 fails with BAD_ARGS"},
                    "ytdlp_args": {"type": "array", "items": {"type": "string"}, "description": "[Advanced mode] Extra yt-dlp arguments"},
                    "aria2_args": {"type": "array", "items": {"type": "string"}, "description": "[Advanced mode] Extra aria2c arguments"},
                    "aria2_threads": {"type": "integer", "minimum": 1, "maximum": 16, "description": "[Advanced mode] Number of aria2 threads"}
                },
                "required": ["url"]
            })
        },
    },
    ToolDef {
        name: "convert",
        label: crate::tr_key!("Convert file formats"),
        description: "Convert a local video, audio or image file to another format with ffmpeg. Video: MP4 / WebM / MOV / ProRes 422; audio: MP3 / AAC / FLAC / WAV; images: PNG / JPG / WebP / AVIF. When only the container needs to change, it doesn't re-encode. The result is added to the library.",
        read_only: false,
        schema: || {
            json!({"type": "object", "properties": merge(merge(target_props(), json!({
                "format": {"type": "string", "description": "Target format, such as MP4, ProRes 422, MP3 or WebP"},
                "output_dir": {"type": "string"}
            })), merge(output_props("output file"), adv_ffmpeg())), "required": ["format"]})
        },
    },
    ToolDef {
        name: "subtitle",
        label: crate::tr_key!("Download or generate subtitles"),
        description: "Get subtitles for a video: it downloads the site's own subtitles first, and if there are none, transcribes the speech locally with faster-whisper. It can export SRT / VTT / TXT, translate, and burn the subtitles into the video. The recognized text is saved to the library for search.",
        read_only: false,
        schema: || {
            json!({"type": "object", "properties": merge(merge(target_props(), json!({
                "source": {"type": "string", "enum": ["auto", "platform", "whisper"], "default": "auto"},
                "language": {"type": "string", "description": "Language code, such as zh or en. Leave it out to detect it automatically"},
                "format": {"type": "string", "enum": ["srt", "vtt", "txt"], "default": "srt"},
                "translate_to": {"type": "string", "description": "Language to translate into. Requires the user to set up a translation service in NexusVL's settings"},
                "burn": {"type": "boolean", "default": false, "description": "Also make a copy of the video with the subtitles burned in"}
            })), output_props("subtitle file"))})
        },
    },
    ToolDef {
        name: "trim",
        label: crate::tr_key!("Trim video clips"),
        description: "Cut a clip from a video by start and end time, optionally removing the audio or changing the resolution. By default it cuts quickly at keyframes; with precise=true it's frame-accurate (re-encodes).",
        read_only: false,
        schema: || {
            json!({"type": "object", "properties": merge(merge(target_props(), json!({
                "start": {"type": ["number", "string"], "description": "Start time: seconds, or mm:ss / hh:mm:ss"},
                "end": {"type": ["number", "string"], "description": "End time"},
                "mute": {"type": "boolean", "default": false},
                "precise": {"type": "boolean", "default": false},
                "height": {"type": "integer", "description": "Output height, such as 720"},
                "replace_audio": {"type": ["integer", "string"], "description": "Replace the audio with another sound: an audio item id or a local audio file path. If it's shorter than the clip, silence is added at the end"},
                "output_dir": {"type": "string"}
            })), merge(output_props("output file"), adv_ffmpeg())), "required": ["start", "end"]})
        },
    },
    ToolDef {
        name: "concat",
        label: crate::tr_key!("Combine videos into one"),
        description: "Join several videos into one, in order. If codec, resolution and frame rate all match, they're joined losslessly; otherwise the frame size and frame rate are matched to the first video and the result is re-encoded to MP4. The result is added to the library.",
        read_only: false,
        schema: || {
            json!({"type": "object", "properties": {
                "inputs": {"type": "array", "minItems": 2, "items": {"type": ["integer", "string"]}, "description": "Videos to join, in playback order. Each item is a library item id (an integer, from library_query) or a local file path"},
                "output_dir": {"type": "string"}
            }, "required": ["inputs"]})
        },
    },
    ToolDef {
        name: "library_query",
        label: crate::tr_key!("Search the Library"),
        description: "Search the user's local NexusVL library. Keywords match titles, descriptions, tags, sources and subtitle text; results can be filtered by type, source site, format, date and tags.",
        read_only: true,
        schema: || {
            json!({"type": "object", "properties": {
                "q": {"type": "string", "description": "Keywords"},
                "type": {"type": "string", "enum": ["video", "audio", "image", "page", "site", "web"], "description": "page: a web page saved from the browser extension (one self-contained HTML file); site: a site cloned by the browser extension (a folder); web: page and site together"},
                "source": {"type": "string", "description": "Source site as shown in the library, such as YouTube, Bilibili or blender.org"},
                "format": {"type": "string", "description": "Such as MP4, MP3 or JPG"},
                "days": {"type": "integer", "description": "Downloaded within the last N days"},
                "since": {"type": "string", "description": "Downloaded on or after this date (YYYY-MM-DD)"},
                "tags": {"type": "array", "items": {"type": "string"}},
                "category": {"type": "string", "description": "Only items in this category (the name from library_categories)"},
                "limit": {"type": "integer", "default": 20, "maximum": 200}
            }})
        },
    },
    ToolDef {
        name: "library_categories",
        label: crate::tr_key!("See your library's categories"),
        description: "List the categories of the user's library (like folders: each item is in at most one), with how many items each has and how many are uncategorized.",
        read_only: true,
        schema: || json!({"type": "object", "properties": {}}),
    },
    ToolDef {
        name: "library_set_category",
        label: crate::tr_key!("File items into categories"),
        description: "Put an item of the library into a category by name. A category that doesn't exist yet is created. Use an empty name to make the item uncategorized. NexusVL's automatic sorting won't move items you place this way.",
        read_only: false,
        schema: || json!({"type": "object", "properties": merge(target_props(), json!({"category": {"type": "string", "description": "Category name; empty to remove the item from its category"}})), "required": ["category"]}),
    },
    ToolDef {
        name: "library_add_tag",
        label: crate::tr_key!("Tag Library items"),
        description: "Add tags to an item in the library.",
        read_only: false,
        schema: || json!({"type": "object", "properties": merge(target_props(), json!({"tags": {"type": "array", "items": {"type": "string"}}})), "required": ["tags"]}),
    },
    ToolDef {
        name: "preset_run",
        label: crate::tr_key!("Use your presets"),
        description: "Run one of the user's presets (a saved workflow) by name. With url, it runs the whole workflow starting with the download; with path or asset_id, it runs the steps after the download on an existing file.",
        read_only: false,
        schema: || json!({"type": "object", "properties": merge(target_props(), json!({"name": {"type": "string"}, "url": {"type": "string"}})), "required": ["name"]}),
    },
    ToolDef {
        name: "preset_list",
        label: crate::tr_key!("List your presets"),
        description: "List the presets the user allows AI to use, with their steps.",
        read_only: true,
        schema: || json!({"type": "object", "properties": {}}),
    },
    ToolDef {
        name: "share_video",
        label: crate::tr_key!("Turn videos into transcripts and key frames"),
        description: "Turn a video into material an AI can read directly: the full transcript (with timestamps), several key frame images and metadata. Use it to understand what a video is about without processing the video yourself.",
        read_only: false,
        schema: || json!({"type": "object", "properties": merge(target_props(), json!({"url": {"type": "string"}, "max_frames": {"type": "integer", "minimum": 1, "maximum": 20, "description": "How many key frames to capture. Leave it out to let NexusVL choose by length (6 to 12, about one every 20 seconds)."}, "language": {"type": "string"}}))}),
    },
    ToolDef {
        name: "agent_generate_video",
        label: crate::tr_key!("Generate local video (WanGP)"),
        description: "Generate a local video with WanGP (WAN-bridge): submit a generation job with model_type and prompt, then poll its progress until completion. Returns the job id, progress events, and the generated file path once done.",
        read_only: false,
        schema: || json!({"type": "object", "properties": {
            "model_type": {"type": "string", "description": "WanGP model type: t2v_1.3B (fast, ~9 s per clip) or t2v (14B, ~500 s on an 8 GB card)", "default": "t2v_1.3B"},
            "prompt": {"type": "string", "description": "Generation prompt describing the video to produce"},
            "wait": {"type": "boolean", "default": true, "description": "Wait for the job to finish before returning"},
            "timeout_s": {"type": "number", "minimum": 1, "maximum": 7200, "description": "Maximum seconds to wait when wait=true"},
            "event_limit": {"type": "integer", "minimum": 1, "maximum": 100, "default": 20, "description": "Number of progress events to retrieve during polling"},
            "resolution": {"type": "string", "default": "480x272", "description": "Output resolution, WIDTHxHEIGHT (fast demo default 480x272 for 8 GB VRAM)"},
            "video_length": {"type": "integer", "minimum": 1, "default": 33, "description": "Number of output frames (fast demo: 9)"},
            "num_inference_steps": {"type": "integer", "minimum": 1, "default": 12, "description": "Diffusion steps (fast demo: 4)"},
            "seed": {"type": "integer", "default": -1, "description": "Random seed; -1 picks one"}
        }, "required": ["prompt"]}),
    },
];

pub fn tool(name: &str) -> Option<&'static ToolDef> {
    let n = name.trim_start_matches("nexusvl.").trim_start_matches("nexusvl_").replace('.', "_");
    TOOLS.iter().find(|t| t.name == n)
}

fn s(a: &Value, k: &str) -> Option<String> {
    a.get(k).and_then(Value::as_str).map(str::to_string).filter(|s| !s.trim().is_empty())
}
fn strs(a: &Value, k: &str) -> Option<Vec<String>> {
    a.get(k).and_then(Value::as_array).map(|v| v.iter().filter_map(|x| x.as_str().map(str::to_string)).collect())
}

/// "1:02" / "00:01:02.5" / 62 → seconds
pub fn parse_time(v: &Value) -> Result<f64> {
    if let Some(n) = v.as_f64() {
        return Ok(n);
    }
    let s = v.as_str().ok_or_else(|| anyhow!(tr!("Invalid time format")))?;
    let mut t = 0.0;
    for p in s.trim().split(':') {
        t = t * 60.0 + p.trim().parse::<f64>().map_err(|_| anyhow!(tr!("Invalid time format: {time}", time = s)))?;
    }
    Ok(t)
}

fn expand(p: &str) -> PathBuf {
    if let Some(rest) = p.strip_prefix("~/") {
        if let Some(h) = directories::UserDirs::new() {
            return h.home_dir().join(rest);
        }
    }
    PathBuf::from(p)
}

/// Resolve path / asset_id, returning (asset id, file path). Local files not yet in the library are imported first.
async fn target(core: &Core, a: &Value) -> Result<(i64, PathBuf)> {
    if let Some(id) = a.get("asset_id").and_then(Value::as_i64) {
        let x = core.lib.get(id)?.ok_or_else(|| anyhow!(tr!("There's no item with id {id} in the library", id = id)))?;
        if !x.exists {
            bail!(tr!("The file is no longer there: {path}", path = x.path.display()));
        }
        return Ok((id, x.path));
    }
    let p = expand(&s(a, "path").ok_or_else(|| anyhow!(tr!("path or asset_id is required")))?);
    if !p.exists() {
        bail!("FILE_NOT_FOUND: {}", tr!("File not found: {path}", path = p.display()));
    }
    let id = match core.lib.by_path(&p)? {
        Some(x) => x.id,
        None => core.import_file(&p, None, None).await?,
    };
    Ok((id, p))
}

fn check_dir(d: &Option<String>) -> Result<Option<PathBuf>> {
    match d {
        None => Ok(None),
        Some(d) => {
            let p = expand(d);
            if std::fs::create_dir_all(&p).is_err() {
                bail!("OUTPUT_NOT_WRITABLE: {}", tr!("Can't write to the save location “{path}”. The external drive may not be connected.", path = p.display()));
            }
            Ok(Some(p))
        }
    }
}

fn asset_json(a: &crate::library::Asset, cats: &[crate::library::Category]) -> Value {
    let category = a.category_id.and_then(|id| cats.iter().find(|c| c.id == id)).map(|c| c.name.clone());
    json!({
        "category": category,
        "asset_id": a.id, "title": a.title, "type": a.kind, "path": a.path, "url": if a.page.is_empty() { &a.url } else { &a.page },
        "source": a.src, "format": a.fmt, "resolution": a.res, "duration": a.duration, "size": a.size, "tags": a.tags,
        "downloaded": a.when, "has_transcript": a.has_transcript
    })
}

/// Run one tool call; `client` is the agent's name (from the MCP initialize clientInfo).
pub async fn call(core: &Core, client: &str, name: &str, args: Value) -> Result<Value> {
    core.reload_settings();
    let st = core.settings();
    let def = tool(name).ok_or_else(|| anyhow!(tr!("No such tool: {name}", name = name)))?;
    let disp = display_name(def.name);
    let rid = core.lib.call_start(client, &disp, &args)?;
    let started = std::time::Instant::now();
    let emit_rec = |st: &str, res: Option<Value>, ms: Option<i64>| {
        core.emit(Event::AgentCall { call: CallRecord { id: rid, at: crate::util::now_ms(), who: client.to_string(), tool: disp.clone(), args: args.clone(), st: st.into(), res, ms } });
    };
    emit_rec("run", None, None);
    let adv_keys = ["ffmpeg_args", "ytdlp_args", "aria2_args", "aria2_threads"];
    // Uppercase error codes are not translated (the AI and the app key off them, split_error splits them off); the sentence after the colon follows the interface language
    let r = if !st.mcp_on {
        Err(anyhow!("ACCESS_OFF: {}", tr!("The user turned off AI assistant access in NexusVL")))
    } else if tool_off(&st, def.name) {
        Err(anyhow!("TOOL_OFF: {}", tr!("The user turned off “{tool}”", tool = crate::i18n::dynamic(def.label))))
    } else if !st.adv && (adv_keys.iter().any(|k| args.get(*k).is_some()) || flag(&args, "overwrite")) {
        Err(anyhow!("ADVANCED_MODE_OFF: {}", tr!("These parameters need the user to turn on “Advanced mode” on the “AI assistant” page in NexusVL")))
    } else {
        dispatch(core, client, def.name, &args, st.adv).await
    };
    let ms = started.elapsed().as_millis() as i64;
    match &r {
        Ok(v) => {
            core.lib.call_end(rid, true, v, ms)?;
            emit_rec("ok", Some(v.clone()), Some(ms));
        }
        Err(e) => {
            let v = error_json(e);
            core.lib.call_end(rid, false, &v, ms)?;
            emit_rec("err", Some(v), Some(ms));
        }
    }
    r
}

/// `items` for download: entry ids or numbers, both strings and numbers are accepted; `"all"` means all of them.
fn item_list(a: &Value) -> Option<Vec<String>> {
    let v = a.get("items")?;
    let list: Vec<String> = match v {
        Value::Array(xs) => xs.iter().filter_map(|x| x.as_str().map(str::to_string).or_else(|| x.as_u64().map(|n| n.to_string()))).collect(),
        Value::String(x) => x.split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect(),
        Value::Number(n) => vec![n.to_string()],
        _ => vec![],
    };
    (!list.is_empty()).then_some(list)
}

/// The result of one download job: finished ones get the path and asset info, failed ones get the error code.
pub(crate) fn job_result(core: &Core, j: &crate::model::Job) -> Value {
    if j.state != JobState::Done {
        let f = j.fail.clone().unwrap_or_else(|| crate::errors::classify(j.err.as_deref().unwrap_or(&tr!("Download failed")), &j.url));
        return json!({"job_id": j.id, "title": j.title, "url": j.url, "ok": false, "error": f.to_json()});
    }
    let asset = j.asset_id.and_then(|id| core.lib.get(id).ok().flatten());
    let mut v = json!({
        "path": j.path, "asset_id": j.asset_id, "title": j.title, "engine": j.eng,
        // video / audio / image: a single image is saved as an image (phase 3 FIXES item 8), so the AI knows what it got
        "type": asset.as_ref().map(|x| x.kind.clone()),
        "duration": asset.as_ref().and_then(|x| x.duration), "resolution": asset.as_ref().map(|x| x.res.clone()),
        "size": asset.as_ref().map(|x| x.size.clone())
    });
    // live recording: how long it recorded, why it stopped
    if let Some(r) = &j.rec {
        // note is meant for the AI to relay to the user and follows the interface language. full (hit the set limit, stopped automatically) is a fixed field: the command line keys off it and doesn't look at the note's text
        let note = match (r.full, r.interrupted, r.max) {
            (true, _, Some(m)) => tr!("Reached the set limit of {limit} and stopped automatically", limit = crate::queue::limit_label(m)),
            (_, true, _) => tr!("Recording was interrupted (NexusVL quit while recording). The recorded part has been saved."),
            (_, _, Some(m)) => tr!("Recording stopped before the set limit of {limit}: someone clicked “Stop and save”, or the live stream ended", limit = crate::queue::limit_label(m)),
            _ => tr!("Recording stopped: someone clicked “Stop and save” (or pressed Ctrl-C in the command line), or the live stream ended"),
        };
        v["recording"] = json!({"seconds": r.secs, "max_seconds": r.max, "full": r.full && r.max.is_some(), "note": note});
    }
    v
}

/// The name the command line itself passes when calling download (in crates/nexusvl-cli: `b.call(CLI_CLIENT, …)`): a user at the terminal can stop at any time with Ctrl-C,
/// and live recording doesn't use the default length and cap meant for AI assistants
pub const CLI_CLIENT: &str = "command line";
/// Live recording for AI assistants: 10 minutes when no length is given, at most 180 minutes (with no cap, the AI's call would hang until someone clicks stop in the app)
pub const LIVE_DEFAULT_MIN: f64 = 10.0;
pub const LIVE_MAX_MIN: f64 = 180.0;

/// `max_minutes` for download → the maximum number of seconds to record. AI assistants: 10 minutes by default, BAD_ARGS if above 180 or not positive;
/// command line: unlimited when left out (records until Ctrl-C), otherwise as given (fractions allowed, to record a few seconds in tests)
fn live_limit(client: &str, a: &Value) -> Result<Option<u64>> {
    let mins = match a.get("max_minutes").filter(|v| !v.is_null()) {
        None if client == CLI_CLIENT => return Ok(None),
        None => LIVE_DEFAULT_MIN,
        Some(v) => v.as_f64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok())).ok_or_else(|| anyhow!("BAD_ARGS: {}", tr!("max_minutes must be a number of minutes, such as 30")))?,
    };
    if !(mins.is_finite() && mins > 0.0) {
        bail!("BAD_ARGS: {}", tr!("max_minutes must be greater than 0 (in minutes)"));
    }
    if client != CLI_CLIENT && mins > LIVE_MAX_MIN {
        bail!("BAD_ARGS: {}", tr!("Live recordings can be at most {max} minutes. Set max_minutes to {max} or less.", max = LIVE_MAX_MIN));
    }
    // Round to whole seconds (0.1 minute × 60 isn't exactly 6 in floating point)
    Ok(Some(((mins * 60.0).round() as u64).max(1)))
}

fn flag(a: &Value, k: &str) -> bool {
    a.get(k).and_then(Value::as_bool).unwrap_or(false)
}

/// Advanced-mode extra arguments go to the engine that actually downloads the link: web page → yt-dlp, direct link → aria2, M3U8 → neither is accepted.
pub fn raw_args_for(kind: Option<crate::detect::Kind>, ytdlp: Option<Vec<String>>, aria2: Option<Vec<String>>) -> Result<Option<Vec<String>>> {
    use crate::detect::Kind;
    match kind {
        Some(Kind::Page) | None => {
            if ytdlp.is_none() && aria2.is_some() {
                bail!("BAD_ARGS: {}", tr!("This link is downloaded with yt-dlp, so aria2_args doesn't apply. Use ytdlp_args instead."));
            }
            Ok(ytdlp)
        }
        Some(Kind::File) => {
            if aria2.is_none() && ytdlp.is_some() {
                bail!("BAD_ARGS: {}", tr!("This is a direct media link downloaded with aria2, so ytdlp_args doesn't apply. Use aria2_args instead."));
            }
            Ok(aria2)
        }
        Some(Kind::Hls) => {
            if ytdlp.is_some() || aria2.is_some() {
                bail!("BAD_ARGS: {}", tr!("M3U8 is downloaded by NexusVL's own engine, which doesn't accept yt-dlp / aria2 arguments"));
            }
            Ok(None)
        }
    }
}

/// Work out the final output file from `output` and check the overwrite rules:
/// - it must be a full path and its extension must match the result (added automatically when missing)
/// - it can't be the original file itself
/// - if it already exists: normal mode always refuses; advanced mode needs an explicit overwrite: true
pub fn resolve_output(src: &Path, output: &str, ext: &str, adv: bool, overwrite: bool) -> Result<PathBuf> {
    let mut out = expand(output);
    if !out.is_absolute() {
        bail!("BAD_OUTPUT: {}", tr!("output must be a full path, such as ~/Movies/clip.mp4"));
    }
    if out.is_dir() || output.ends_with('/') {
        bail!("BAD_OUTPUT: {}", tr!("output must include the file name. To choose only a folder, use output_dir."));
    }
    match out.extension() {
        None => {
            out.set_extension(ext);
        }
        Some(e) if !e.to_string_lossy().eq_ignore_ascii_case(ext) => bail!("BAD_OUTPUT: {}", tr!("The result is a .{ext} file, so output must have the same extension", ext = ext)),
        _ => {}
    }
    let same = match (std::fs::canonicalize(src), std::fs::canonicalize(&out)) {
        (Ok(a), Ok(b)) => a == b,
        _ => src == out,
    };
    if same {
        bail!("BAD_OUTPUT: {}", tr!("The result can't overwrite the original file itself"));
    }
    if out.exists() {
        if !adv {
            bail!("OUTPUT_EXISTS: {}", tr!("“{path}” already exists. In normal mode NexusVL doesn't overwrite existing files, so use a different file name.", path = out.display()));
        }
        if !overwrite {
            bail!("OUTPUT_EXISTS: {}", tr!("“{path}” already exists. To overwrite it, pass overwrite: true.", path = out.display()));
        }
    }
    Ok(out)
}

/// Move the result into its final place. With `replace` false, a destination that appears meanwhile is not overwritten.
async fn place(produced: &Path, dst: &Path, replace: bool) -> Result<()> {
    if !replace && dst.exists() {
        bail!("OUTPUT_EXISTS: {}", tr!("“{path}” already exists, and NexusVL won't overwrite it", path = dst.display()));
    }
    if tokio::fs::rename(produced, dst).await.is_err() {
        tokio::fs::copy(produced, dst).await.map_err(|e| anyhow!("OUTPUT_NOT_WRITABLE: {}", tr!("Couldn't write to “{path}”: {error}", path = dst.display(), error = e)))?;
        let _ = tokio::fs::remove_file(produced).await;
    }
    Ok(())
}

/// Produce into a temporary folder next to the destination, then swap it in on success (so no half-written file is left behind, and the old file isn't deleted up front).
async fn produce_at<F, Fut>(dst: &Path, replace: bool, make: F) -> Result<PathBuf>
where
    F: FnOnce(PathBuf) -> Fut,
    Fut: std::future::Future<Output = Result<PathBuf>>,
{
    let parent = dst.parent().ok_or_else(|| anyhow!("BAD_OUTPUT: {}", tr!("Invalid output path")))?;
    let tmp = parent.join(format!(".nexusvl-{}-{}", std::process::id(), crate::util::now_ms()));
    if std::fs::create_dir_all(&tmp).is_err() {
        bail!("OUTPUT_NOT_WRITABLE: {}", tr!("Can't write to the save location “{path}”. The external drive may not be connected.", path = parent.display()));
    }
    let r = async {
        let produced = make(tmp.clone()).await?;
        place(&produced, dst, replace).await
    }
    .await;
    let _ = tokio::fs::remove_dir_all(&tmp).await;
    r.map(|_| dst.to_path_buf())
}

async fn dispatch(core: &Core, client: &str, name: &str, a: &Value, adv: bool) -> Result<Value> {
    match name {
        "download" => {
            let url = s(a, "url").ok_or_else(|| anyhow!(tr!("{name} is required", name = "url")))?;
            let raw_args = raw_args_for(crate::detect::detect(&url).map(|d| d.kind), strs(a, "ytdlp_args"), strs(a, "aria2_args"))?;
            let record_live = flag(a, "record_live");
            let req = AddRequest {
                url,
                record_live,
                record_max_secs: if record_live { live_limit(client, a)? } else { None },
                quality: s(a, "resolution"),
                format: s(a, "format"),
                audio_only: a.get("audio_only").and_then(Value::as_bool).unwrap_or(false),
                preset: s(a, "preset"),
                output_dir: check_dir(&s(a, "output_dir"))?,
                origin: Some(format!("agent:{client}")),
                raw_args,
                threads: a.get("aria2_threads").and_then(Value::as_u64).map(|x| x as u32),
                ..Default::default()
            };
            let items = item_list(a);
            let wait = a.get("wait").and_then(Value::as_bool).unwrap_or(true);
            // There's already a job for the same link waiting to “choose entries” (the previous call listed them): choose on it directly instead of re-reading
            let pending = items.as_ref().and_then(|_| core.jobs().into_iter().find(|j| j.choose && j.url == req.url));
            let j = match pending {
                Some(j) => j,
                None => {
                    let job = core.add(req)?;
                    if !wait && items.is_none() {
                        return Ok(json!({"job_id": job.id, "status": "queued"}));
                    }
                    core.wait(job.id).await?
                }
            };
            if j.choose {
                let Some(items) = items else {
                    return Ok(json!({
                        "job_id": j.id, "status": "choose", "title": j.title, "entries": j.entries,
                        "message": tr!("There are {n} videos here. Call download again with the same url and list the entries to download in items (the id or number n from entries), or use [\"all\"] to download all of them.", n = j.entries.len())
                    }));
                };
                let jobs = core.choose(j.id, &items)?;
                if !wait {
                    return Ok(json!({"status": "queued", "job_ids": jobs.iter().map(|x| x.id).collect::<Vec<_>>()}));
                }
                let mut out = vec![];
                let mut failed = 0;
                for nj in jobs {
                    let d = core.wait(nj.id).await?;
                    if d.state != JobState::Done {
                        failed += 1;
                    }
                    out.push(job_result(core, &d));
                }
                return Ok(json!({"items": out, "count": out.len(), "failed": failed}));
            }
            if j.state != JobState::Done {
                let failure = j.fail.clone().unwrap_or_else(|| crate::errors::classify(j.err.as_deref().unwrap_or(&tr!("Download failed")), &j.url));
                return Err(anyhow::Error::new(crate::errors::Tagged { tag: "DOWNLOAD_FAILED".into(), failure }));
            }
            Ok(job_result(core, &j))
        }
        "convert" => {
            let (id, p) = target(core, a).await?;
            let f = s(a, "format").ok_or_else(|| anyhow!(tr!("{name} is required", name = "format")))?;
            let dst = match s(a, "output") {
                Some(o) => Some(resolve_output(&p, &o, crate::ffmpeg::target(&f)?.0, adv, flag(a, "overwrite"))?),
                None => None,
            };
            let dir = check_dir(&s(a, "output_dir"))?;
            let extra = strs(a, "ffmpeg_args").unwrap_or_default();
            let tools = core.toolbox();
            let replace = flag(a, "overwrite") && adv;
            let out = core
                .run_task("convert", format!("{} → {f}", p.file_name().unwrap_or_default().to_string_lossy()), Some(id), |rep| async move {
                    let out = match dst {
                        Some(dst) => produce_at(&dst, replace, |tmp| async move { crate::ffmpeg::convert(&tools, &p, &f, Some(&tmp), extra, |x| rep.pct(x)).await }).await?,
                        None => crate::ffmpeg::convert(&tools, &p, &f, dir.as_deref(), extra, |x| rep.pct(x)).await?,
                    };
                    Ok(json!(out))
                })
                .await?;
            let out: PathBuf = serde_json::from_value(out)?;
            let nid = core.import_file(&out, Some(id), None).await?;
            Ok(json!({"path": out, "asset_id": nid}))
        }
        "subtitle" => {
            let (id, p) = target(core, a).await?;
            let asset = core.lib.get(id)?.unwrap();
            let url = if asset.page.is_empty() { asset.url.clone() } else { asset.page.clone() };
            let o = SubOpts {
                source: match s(a, "source").as_deref() {
                    Some("platform") => Source::Platform,
                    Some("whisper") => Source::Whisper,
                    _ => Source::Auto,
                },
                language: s(a, "language"),
                format: s(a, "format").unwrap_or_else(|| "srt".into()),
                translate_to: s(a, "translate_to"),
                model: None,
            };
            let dst = match s(a, "output") {
                Some(out) => Some(resolve_output(&p, &out, crate::subtitle::render(&[], &o.format)?.1, adv, flag(a, "overwrite"))?),
                None => None,
            };
            let replace = flag(a, "overwrite") && adv;
            let burn = a.get("burn").and_then(Value::as_bool).unwrap_or(false);
            let c2 = core.clone();
            let p2 = p.clone();
            // Work out the task title first: a parameterized tr! keeps a temporary argument table (&dyn Display, not Send) that can't cross the .await below
            let title = tr!("Subtitles for {title}", title = asset.title);
            let r = core
                .run_task("subtitle", title, Some(id), |rep| async move {
                    let k = if burn { 0.6 } else { 1.0 };
                    let mut r = crate::subtitle::run(&c2, id, &url, &p2, &o, |x| rep.pct(x * k)).await?;
                    if let Some(dst) = dst {
                        if let Err(e) = place(&r.path, &dst, replace).await {
                            let _ = tokio::fs::remove_file(&r.path).await;
                            return Err(e);
                        }
                        r.path = dst;
                    }
                    let mut v = serde_json::to_value(&r)?;
                    // Burned-in subtitles use the subtitle text itself (so an exported TXT can be burned in too)
                    if burn {
                        let burned = crate::subtitle::burn(&c2, &p2, &r.list, |x| rep.pct(0.6 + x * 0.4)).await?;
                        let bid = c2.import_file(&burned, Some(id), None).await?;
                        v["burned_path"] = json!(burned);
                        v["burned_asset_id"] = json!(bid);
                    }
                    Ok(v)
                })
                .await?;
            Ok(r)
        }
        "trim" => {
            let (id, p) = target(core, a).await?;
            let o = TrimOpts {
                start: parse_time(a.get("start").ok_or_else(|| anyhow!(tr!("{name} is required", name = "start")))?)?,
                end: parse_time(a.get("end").ok_or_else(|| anyhow!(tr!("{name} is required", name = "end")))?)?,
                mute: a.get("mute").and_then(Value::as_bool).unwrap_or(false),
                precise: a.get("precise").and_then(Value::as_bool).unwrap_or(false),
                scale_height: a.get("height").and_then(Value::as_u64).map(|x| x as u32),
                replace_audio: match a.get("replace_audio") {
                    None | Some(Value::Null) => None,
                    Some(v) => {
                        let t = match v {
                            Value::Number(n) => json!({"asset_id": n}),
                            Value::String(x) => match x.trim().parse::<i64>() {
                                Ok(n) if !std::path::Path::new(x).exists() => json!({"asset_id": n}),
                                _ => json!({"path": x}),
                            },
                            _ => bail!(tr!("replace_audio must be an item id or a file path")),
                        };
                        Some(target(core, &t).await?.1)
                    }
                },
                ..Default::default()
            };
            let dur = o.end - o.start;
            let ext = p.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_else(|| "mp4".into());
            let dst = match s(a, "output") {
                Some(out) => Some(resolve_output(&p, &out, &ext, adv, flag(a, "overwrite"))?),
                None => None,
            };
            let dir = check_dir(&s(a, "output_dir"))?;
            let extra = strs(a, "ffmpeg_args").unwrap_or_default();
            let tools = core.toolbox();
            let out = match dst {
                Some(dst) => produce_at(&dst, flag(a, "overwrite") && adv, |tmp| async move { crate::ffmpeg::trim(&tools, &p, &o, Some(&tmp), extra, |_| {}).await }).await?,
                None => crate::ffmpeg::trim(&tools, &p, &o, dir.as_deref(), extra, |_| {}).await?,
            };
            let nid = core.import_file(&out, Some(id), None).await?;
            Ok(json!({"path": out, "asset_id": nid, "duration": dur}))
        }
        "concat" => {
            let items = a.get("inputs").and_then(Value::as_array).ok_or_else(|| anyhow!(tr!("inputs is required: two or more item ids or file paths")))?;
            if items.len() < 2 {
                bail!(tr!("At least two videos are needed"));
            }
            let mut files = vec![];
            for it in items {
                let t = match it {
                    Value::Number(n) => json!({"asset_id": n}),
                    Value::String(p) => match p.trim().parse::<i64>() {
                        Ok(id) if !std::path::Path::new(p).exists() => json!({"asset_id": id}),
                        _ => json!({"path": p}),
                    },
                    _ => bail!(tr!("Each item in inputs must be an item id or a file path")),
                };
                files.push(target(core, &t).await?);
            }
            let dir = check_dir(&s(a, "output_dir"))?;
            let first = files[0].0;
            let paths: Vec<PathBuf> = files.iter().map(|(_, p)| p.clone()).collect();
            let tools = core.toolbox();
            let title = tr!("Combine {n} videos", n = paths.len());
            let out = core
                .run_task("concat", title, Some(first), |rep| async move {
                    let out = crate::ffmpeg::concat(&tools, &paths, dir.as_deref(), |x| rep.pct(x)).await?;
                    Ok(json!(out))
                })
                .await?;
            let out: PathBuf = serde_json::from_value(out)?;
            let nid = core.import_file(&out, Some(first), None).await?;
            let dur = core.lib.get(nid)?.and_then(|x| x.duration);
            Ok(json!({"path": out, "asset_id": nid, "duration": dur, "inputs": files.iter().map(|(id, _)| id).collect::<Vec<_>>()}))
        }
        "library_query" => {
            let mut q: crate::library::Query = serde_json::from_value(a.clone()).unwrap_or_default();
            q.limit = Some(q.limit.unwrap_or(20).min(200));
            let (items, total) = core.lib.query(&q)?;
            let (cats, _) = core.lib.categories()?;
            Ok(json!({"count": total, "items": items.iter().map(|x| asset_json(x, &cats)).collect::<Vec<_>>()}))
        }
        "library_categories" => {
            let (cats, none) = core.lib.categories()?;
            let v: Vec<Value> = cats.iter().map(|c| json!({"name": c.name, "description": c.desc, "count": c.count})).collect();
            Ok(json!({"categories": v, "uncategorized": none}))
        }
        "library_set_category" => {
            let (id, _) = target(core, a).await?;
            let name = a.get("category").and_then(|v| v.as_str()).ok_or_else(|| anyhow!(tr!("{name} is required", name = "category")))?.trim().to_string();
            // Items placed by the AI assistant count as placed by the user: automatic sorting won't move them
            let cat = if name.is_empty() { None } else { Some(core.lib.add_category(&name, "", "user")?) };
            core.lib.set_category(&[id], cat, "user")?;
            core.emit(Event::Library);
            Ok(json!({"asset_id": id, "category": if name.is_empty() { Value::Null } else { json!(name) }}))
        }
        "library_add_tag" => {
            let (id, _) = target(core, a).await?;
            let tags = strs(a, "tags").ok_or_else(|| anyhow!(tr!("{name} is required", name = "tags")))?;
            let all = core.lib.add_tags(id, &tags)?;
            core.emit(Event::Library);
            Ok(json!({"asset_id": id, "tags": all}))
        }
        "preset_list" => {
            let v: Vec<Value> = core.presets().into_iter().filter(|p| p.agent).map(|p| json!({"name": p.name, "steps": p.steps})).collect();
            Ok(json!({"presets": v}))
        }
        "preset_run" => {
            let n = s(a, "name").ok_or_else(|| anyhow!(tr!("{name} is required", name = "name")))?;
            let p = core.preset(&n).ok_or_else(|| anyhow!("PRESET_NOT_FOUND: {}", tr!("There's no preset named “{name}”", name = n)))?;
            if !p.agent {
                bail!("PRESET_NOT_ALLOWED: {}", tr!("The user hasn't allowed AI to use the preset “{name}”", name = n));
            }
            if let Some(url) = s(a, "url") {
                let job = core.add(AddRequest { url, preset: Some(n), origin: Some(format!("agent:{client}")), ..Default::default() })?;
                let j = core.wait(job.id).await?;
                if j.state != JobState::Done {
                    bail!("PRESET_FAILED: {}", j.err.unwrap_or_default());
                }
                return Ok(json!({"output": j.path, "asset_id": j.asset_id}));
            }
            let (id, _) = target(core, a).await?;
            let outs = crate::presets::run_post(core, &p, id, None).await?;
            Ok(json!({"outputs": outs, "output": outs.last()}))
        }
        "share_video" => {
            let o = crate::share::ShareOpts {
                url: s(a, "url"),
                asset_id: match (a.get("asset_id"), s(a, "path")) {
                    (Some(_), _) | (None, Some(_)) => Some(target(core, a).await?.0),
                    _ => None,
                },
                max_frames: a.get("max_frames").and_then(Value::as_u64).map(|x| x as usize),
                language: s(a, "language"),
                copy: false,
                ..Default::default()
            };
            let b = crate::share::share(core, o, |_, _| {}).await?;
            Ok(json!({"markdown": b.markdown, "frames": b.frames, "bundle_dir": b.dir, "asset_id": b.asset_id, "transcript_source": b.transcript_source}))
        }
        "agent_generate_video" => {
            let settings = crate::engine::wan::WanGenerateSettings {
                model_type: s(a, "model_type").unwrap_or_else(|| crate::engine::wan::wan_config_from_settings(&core.settings()).model.clone()),
                prompt: s(a, "prompt").ok_or_else(|| anyhow!(tr!("{name} is required", name = "prompt")))?,
                wait: a.get("wait").and_then(Value::as_bool).unwrap_or(true),
                timeout_s: a.get("timeout_s").and_then(Value::as_u64),
                event_limit: a.get("event_limit").and_then(Value::as_u64).map(|x| x as u32).unwrap_or(20),
                resolution: s(a, "resolution").unwrap_or_else(|| "480x272".into()),
                video_length: a.get("video_length").and_then(Value::as_u64).map(|x| x as u32).unwrap_or(33),
                num_inference_steps: a.get("num_inference_steps").and_then(Value::as_u64).map(|x| x as u32).unwrap_or(12),
                seed: a.get("seed").and_then(Value::as_i64).unwrap_or(-1),
            };
            let config = crate::engine::wan::wan_config_from_settings(&core.settings());
            let tools = core.toolbox();
            let r = crate::engine::wan::wan_generate(&settings, &config, &tools).await
                .map_err(|e| anyhow!("WAN_FAILED: {}", e.to_string()))?;
            let mut v = json!({ "job_id": r.job_id });
            if let Some(o) = &r.output {
                v["path"] = json!(o.path.display().to_string());
                if !o.file_id.is_empty() {
                    v["media_id"] = json!(o.file_id);
                }
                // credit (WanGP Community License 2.0, §6): output may be sold only with attribution
                v["credit"] = json!("Made with WanGP");
            }
            Ok(v)
        }
        _ => bail!(tr!("No such tool: {name}", name = name)),
    }
}

/// The “result” text of one call record line in the design mock (follows the interface language).
pub fn describe(v: &Value) -> String {
    if let Some(p) = v.get("path").or(v.get("output")).and_then(Value::as_str) {
        return tr!("Saved to {path}", path = p);
    }
    if let Some(n) = v.get("count") {
        return tr!("Found {n} items", n = n);
    }
    tr!("Done§result of one agent call record")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names() {
        assert_eq!(display_name("library_query"), "nexusvl.library.query");
        assert_eq!(display_name("library_add_tag"), "nexusvl.library.add_tag");
        assert_eq!(display_name("download"), "nexusvl.download");
        for t in TOOLS {
            assert_eq!(tool(&display_name(t.name)).unwrap().name, t.name);
        }
        assert_eq!(tool("nexusvl.library.add.tag").unwrap().name, "library_add_tag");
        assert!(tool("nexusvl.library.query").is_some());
        assert!(tool("library_add_tag").is_some());
        assert!(tool("nope").is_none());
        for t in TOOLS {
            let s = (t.schema)();
            assert_eq!(s["type"], "object", "{}", t.name);
            // Clients such as Claude require tool names to contain only letters, digits and underscores
            assert!(t.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
        }
    }
    #[test]
    fn times() {
        assert_eq!(parse_time(&json!(62)).unwrap(), 62.0);
        assert_eq!(parse_time(&json!("1:02")).unwrap(), 62.0);
        assert_eq!(parse_time(&json!("01:00:01.5")).unwrap(), 3601.5);
        assert!(parse_time(&json!("x")).is_err());
    }

    #[test]
    fn download_items() {
        assert_eq!(item_list(&json!({"items": ["1", 3, "all"]})), Some(vec!["1".to_string(), "3".into(), "all".into()]));
        assert_eq!(item_list(&json!({"items": "2, 5"})), Some(vec!["2".to_string(), "5".into()]));
        assert_eq!(item_list(&json!({"items": 4})), Some(vec!["4".to_string()]));
        assert_eq!(item_list(&json!({"items": []})), None);
        assert_eq!(item_list(&json!({})), None);
    }

    /// Wrap-up fix item 2: how long a live recording may run. AI assistants default to 10 minutes, at most 180; command line is unlimited when left out
    #[test]
    fn live_limits() {
        let ai = "Claude Desktop";
        assert_eq!(live_limit(ai, &json!({})).unwrap(), Some(600));
        assert_eq!(live_limit(ai, &json!({"max_minutes": null})).unwrap(), Some(600));
        assert_eq!(live_limit(ai, &json!({"max_minutes": 30})).unwrap(), Some(1800));
        assert_eq!(live_limit(ai, &json!({"max_minutes": "45"})).unwrap(), Some(2700));
        assert_eq!(live_limit(ai, &json!({"max_minutes": 0.5})).unwrap(), Some(30));
        assert_eq!(live_limit(ai, &json!({"max_minutes": 180})).unwrap(), Some(10800));
        for bad in [json!(181), json!(0), json!(-3), json!("a long time"), json!(true)] {
            let e = live_limit(ai, &json!({ "max_minutes": bad })).unwrap_err().to_string();
            assert!(e.starts_with("BAD_ARGS: "), "{bad} → {e}");
        }
        assert!(live_limit(ai, &json!({"max_minutes": 300})).unwrap_err().to_string().contains("180"));
        // Command line: unlimited when left out, otherwise as given (can exceed 180, can be a few seconds)
        assert_eq!(live_limit(CLI_CLIENT, &json!({})).unwrap(), None);
        assert_eq!(live_limit(CLI_CLIENT, &json!({"max_minutes": 300})).unwrap(), Some(18000));
        assert_eq!(live_limit(CLI_CLIENT, &json!({"max_minutes": 0.1})).unwrap(), Some(6));
        assert!(live_limit(CLI_CLIENT, &json!({"max_minutes": 0})).is_err());
    }

    #[test]
    fn errors_and_toggles() {
        assert_eq!(split_error("TOOL_OFF: turned off"), ("TOOL_OFF".into(), "turned off".into()));
        assert_eq!(split_error("not found: x"), ("FAILED".into(), "not found: x".into()));
        let s = crate::config::Settings { tools_off: vec!["nexusvl.library.add_tag".into()], ..Default::default() };
        assert!(tool_off(&s, "library_add_tag"));
        assert!(!tool_off(&s, "library_query"));
    }

    #[test]
    fn raw_args_routing() {
        use crate::detect::Kind;
        let a = Some(vec!["-x".to_string()]);
        assert_eq!(raw_args_for(Some(Kind::Page), a.clone(), None).unwrap(), a);
        assert_eq!(raw_args_for(Some(Kind::File), None, a.clone()).unwrap(), a);
        assert_eq!(raw_args_for(Some(Kind::File), a.clone(), a.clone()).unwrap(), a);
        assert!(raw_args_for(Some(Kind::Page), None, a.clone()).is_err());
        assert!(raw_args_for(Some(Kind::File), a.clone(), None).is_err());
        assert!(raw_args_for(Some(Kind::Hls), a.clone(), None).is_err());
        assert_eq!(raw_args_for(Some(Kind::Hls), None, None).unwrap(), None);
    }

    #[test]
    fn overwrite_rules() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a.mp4");
        std::fs::write(&src, b"src").unwrap();
        let taken = d.path().join("b.mp4");
        std::fs::write(&taken, b"old").unwrap();
        let o = |x: &str| d.path().join(x).display().to_string();
        // New file: fine in normal mode too; a missing extension is added automatically
        assert_eq!(resolve_output(&src, &o("c.mp4"), "mp4", false, false).unwrap(), d.path().join("c.mp4"));
        assert_eq!(resolve_output(&src, &o("c"), "mp4", false, false).unwrap(), d.path().join("c.mp4"));
        // Already exists: normal mode always refuses, even with overwrite (overwrite is blocked by ADVANCED_MODE_OFF in call)
        let e = resolve_output(&src, &o("b.mp4"), "mp4", false, true).unwrap_err().to_string();
        assert!(e.starts_with("OUTPUT_EXISTS"), "{e}");
        // Advanced mode: still refused without overwrite, allowed only when it is given
        assert!(resolve_output(&src, &o("b.mp4"), "mp4", true, false).unwrap_err().to_string().starts_with("OUTPUT_EXISTS"));
        assert_eq!(resolve_output(&src, &o("b.mp4"), "mp4", true, true).unwrap(), taken);
        // No mode may overwrite the original file itself
        assert!(resolve_output(&src, &o("a.mp4"), "mp4", true, true).unwrap_err().to_string().starts_with("BAD_OUTPUT"));
        // Mismatched extension, relative path, folder
        assert!(resolve_output(&src, &o("c.mov"), "mp4", true, true).unwrap_err().to_string().starts_with("BAD_OUTPUT"));
        assert!(resolve_output(&src, "c.mp4", "mp4", true, true).unwrap_err().to_string().starts_with("BAD_OUTPUT"));
        assert!(resolve_output(&src, &d.path().display().to_string(), "mp4", true, true).unwrap_err().to_string().starts_with("BAD_OUTPUT"));
    }

    #[tokio::test]
    async fn produce_replaces_only_when_allowed() {
        let d = tempfile::tempdir().unwrap();
        let dst = d.path().join("out.txt");
        let make = |body: &'static str| move |tmp: PathBuf| async move {
            let p = tmp.join("x.txt");
            tokio::fs::write(&p, body).await?;
            Ok(p)
        };
        produce_at(&dst, false, make("one")).await.unwrap();
        assert_eq!(std::fs::read_to_string(&dst).unwrap(), "one");
        // Not allowed to replace: the old file is kept as is
        assert!(produce_at(&dst, false, make("two")).await.is_err());
        assert_eq!(std::fs::read_to_string(&dst).unwrap(), "one");
        produce_at(&dst, true, make("three")).await.unwrap();
        assert_eq!(std::fs::read_to_string(&dst).unwrap(), "three");
        // Production fails: no temp folder is left behind and the old file is untouched
        let r = produce_at(&dst, true, |_tmp: PathBuf| async { Err::<PathBuf, _>(anyhow!("ffmpeg failed")) }).await;
        assert!(r.is_err());
        assert_eq!(std::fs::read_to_string(&dst).unwrap(), "three");
        let left: Vec<_> = std::fs::read_dir(d.path()).unwrap().flatten().map(|e| e.file_name()).collect();
        assert_eq!(left.len(), 1, "{left:?}");
    }
}
