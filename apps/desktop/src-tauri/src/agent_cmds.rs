//! Commands for the "AI assistant" page: MCP connection status, writing Claude / Cursor config, exporting the Skill, preset dry-run.

use super::{e, mcp_command, App, R};
use nexusvl_core::mcp;
use nexusvl_core::presets::{self, Preset};
use nexusvl_core::tr;
use serde_json::{json, Value};
use std::path::PathBuf;
use tauri::{AppHandle, Emitter, Manager, State};

/// The Skill description written for AI assistants; it is the same file as skills/captae/SKILL.md in the repo.
const SKILL_MD: &str = include_str!("../../../../skills/captae/SKILL.md");

fn home(app: &AppHandle) -> R<PathBuf> {
    app.path().home_dir().map_err(|_| tr!("Couldn't find the home folder"))
}

fn config_path(app: &AppHandle, client: &str) -> R<PathBuf> {
    mcp::client_config_path(client, &home(app)?).ok_or_else(|| tr!("Unsupported client: {client}", client = client))
}

/// Connected AI assistants: name, version, last activity, whether connected now.
#[tauri::command]
pub fn mcp_status(st: State<App>) -> Value {
    let now = nexusvl_core::util::now_ms();
    json!({"now": now, "clients": mcp::client_status(&st.core.paths.data, now)})
}

/// Static info the page needs at once: home directory (for shortening paths), config file locations, the MCP command, the full Skill text.
#[tauri::command]
pub fn agent_info(app: AppHandle, st: State<App>) -> R<Value> {
    let p = &st.core.paths;
    Ok(json!({
        "home": home(&app)?,
        "dirs": {"movies": p.movies, "music": p.music, "pictures": p.pictures, "shares": p.shares},
        "configs": {"claude": config_path(&app, "claude")?, "cursor": config_path(&app, "cursor")?},
        "mcpCommand": mcp_command(),
        "skill": SKILL_MD,
    }))
}

/// Shown to the user before the "one-click write": which file will change and what gets merged into it.
#[tauri::command]
pub fn mcp_config_plan(app: AppHandle, client: String) -> R<mcp::ConfigPlan> {
    let p = config_path(&app, &client)?;
    mcp::plan_config(&p, &mcp::server_entry(&mcp_command())).map_err(e)
}

/// Merge and write after the user confirms (the original is backed up as .bak and other servers are kept).
#[tauri::command]
pub fn mcp_config_write(app: AppHandle, client: String) -> R<mcp::ConfigWritten> {
    let p = config_path(&app, &client)?;
    mcp::write_config(&p, &mcp::server_entry(&mcp_command())).map_err(e)
}

async fn pick(app: &AppHandle, title: &str) -> R<Option<PathBuf>> {
    use tauri_plugin_dialog::DialogExt;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog().file().set_title(title).pick_folder(move |f| {
        let _ = tx.send(f);
    });
    match rx.await.map_err(e)? {
        Some(d) => Ok(Some(d.into_path().map_err(e)?)),
        None => Ok(None),
    }
}

/// Pick a folder (without changing any setting), used by the preset's "move to a specific folder".
#[tauri::command]
pub async fn pick_folder(app: AppHandle, title: Option<String>) -> R<Option<String>> {
    // The title comes from the UI (already translated there); use the default when none is passed
    let title = title.unwrap_or_else(|| tr!("Choose a folder"));
    Ok(pick(&app, &title).await?.map(|p| p.display().to_string()))
}

/// Export the Skill to a folder the user chooses: <folder>/nexusvl/SKILL.md. If a same-named file with different content exists, back it up first.
#[tauri::command]
pub async fn export_skill(app: AppHandle) -> R<Option<String>> {
    let Some(dir) = pick(&app, &tr!("Export Skill to…")).await? else { return Ok(None) };
    let dir = dir.join("nexusvl");
    std::fs::create_dir_all(&dir).map_err(|x| tr!("Can't write to this folder: {err}", err = x))?;
    let f = dir.join("SKILL.md");
    if f.exists() && std::fs::read_to_string(&f).map(|t| t != SKILL_MD).unwrap_or(true) {
        let b = nexusvl_core::util::unique_path(dir.join("SKILL.md.bak"));
        std::fs::rename(&f, &b).map_err(e)?;
    }
    std::fs::write(&f, SKILL_MD).map_err(e)?;
    Ok(Some(f.display().to_string()))
}

/// Connectivity test for WanGP: launches wgp.py (from Settings.wangp_root / the WAN2 root) over
/// MCP stdio, performs initialize and tools/list, and returns the elapsed time and the tool list.
#[tauri::command]
pub async fn wangp_test(app: AppHandle, st: State<'_, App>, root: String, model: String) -> R<Value> {
    let _ = (&app, &st);
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::process::Command;

    // WanGP needs its own venv (torch/tqdm); use <root>/env_uv python when present, and the root's wgp.py
    let root_path = std::path::Path::new(&root);
    let python: String = std::env::var("WAN_PYTHON")
        .ok()
        .or_else(|| nexusvl_core::engine::wan::venv_python(root_path))
        .unwrap_or_else(|| "python".to_string());
    let wgp: String = std::env::var("WAN_WGP").unwrap_or_else(|_| root_path.join("wgp.py").to_string_lossy().into_owned());

    let mut cmd = Command::new(&python);
    cmd.arg(&wgp)
        .arg("--mcp")
        .arg("--mcp-api-version")
        .arg("1")
        .arg("--mcp-transport")
        .arg("stdio")
        // wgp.py loads models/_settings.json and ckpts relative to its working directory.
        .current_dir(root_path)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    nexusvl_core::tools::no_window(&mut cmd);
    let mut child = cmd
        .spawn()
        .map_err(|x| tr!("Failed to start wgp.py: {err}", err = x))?;

    let mut stdin = child.stdin.take().ok_or_else(|| tr!("wgp.py has no stdin"))?;
    let stdout = child.stdout.take().ok_or_else(|| tr!("wgp.py has no stdout"))?;
    let mut reader = BufReader::new(stdout).lines();

    let start = std::time::Instant::now();

    // JSON-RPC initialize
    let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"nexusvl-test","version":"0.3.0"}}}"#;
    let mut line = String::from(init);
    line.push('\n');
    stdin.write_all(line.as_bytes()).await.map_err(|x| tr!("Failed to send initialize: {err}", err = x))?;
    stdin.flush().await.map_err(|x| tr!("Failed to send initialize: {err}", err = x))?;

    let init_resp = reader
        .next_line()
        .await
        .map_err(|x| tr!("Failed to read initialize: {err}", err = x))?
        .ok_or_else(|| tr!("wgp.py closed stdout, no reply to initialize"))?;

    // Then tools/list
    let list = r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#;
    let mut line = String::from(list);
    line.push('\n');
    stdin.write_all(line.as_bytes()).await.map_err(|x| tr!("Failed to send tools/list: {err}", err = x))?;
    stdin.flush().await.map_err(|x| tr!("Failed to send tools/list: {err}", err = x))?;
    let list_resp = reader
        .next_line()
        .await
        .map_err(|x| tr!("Failed to read tools/list: {err}", err = x))?
        .ok_or_else(|| tr!("wgp.py closed stdout, no reply to tools/list"))?;

    let _ = child.start_kill();

    let ms = start.elapsed().as_millis() as u64;
    // Count tools from tools/list result; tolerate whitespace variants in JSON.
    let tools_count = serde_json::from_str::<serde_json::Value>(&list_resp)
        .ok()
        .and_then(|v| v.get("result").and_then(|r| r.get("tools")).and_then(|t| t.as_array()).map(|a| {
            a.iter().filter(|t| {
                t.get("name").and_then(|n| n.as_str()).is_some_and(|n| n.starts_with("wangp_"))
            }).count()
        }))
        .unwrap_or_else(|| list_resp.matches("wangp_").count());

    Ok(json!({
        "ok": true,
        "ms": ms,
        "tools": tools_count,
        "initialize": init_resp,
        "tools_list": list_resp,
        "root": root,
        "model": model,
    }))
}

/// Generate a video through the WanGP bridge (WAN2): runs wangp_generate over the MCP streamable-http
/// transport (default; stdio only via WAN_TRANSPORT=stdio) and returns the job id, the output path,
/// the media id and the attribution credit. Blocking, so the UI calls it from an async task.
#[tauri::command]
pub async fn wangp_generate(
    handle: AppHandle,
    st: State<'_, App>,
    prompt: String,
    model: String,
    resolution: Option<String>,
    video_length: Option<u32>,
    num_inference_steps: Option<u32>,
    seed: Option<i64>,
) -> R<Value> {
    let prompt = prompt.trim().to_string();
    if prompt.is_empty() {
        return Err(tr!("Describe what to generate"));
    }
    let cfg = nexusvl_core::engine::wan::wan_config_from_settings(&st.core.settings());
    let model = if model.trim().is_empty() { cfg.model.clone() } else { model.trim().to_string() };
    let gen = nexusvl_core::engine::wan::WanGenerateSettings {
        model_type: model,
        prompt,
        wait: true,
        timeout_s: Some(900),
        event_limit: 40,
        resolution: resolution.unwrap_or_else(|| "480x272".into()),
        video_length: video_length.unwrap_or(33),
        num_inference_steps: num_inference_steps.unwrap_or(12),
        seed: seed.unwrap_or(-1),
    };
    let tools = st.core.toolbox();
    let r = tokio::time::timeout(
        std::time::Duration::from_secs(900),
        nexusvl_core::engine::wan::wan_generate(&gen, &cfg, &tools),
    )
    .await
    .map_err(|_| tr!("Generation exceeded 15 minutes"))?
    .map_err(|x| x.to_string())?;
    let mut v = json!({ "job_id": r.job_id });
    if let Some(o) = &r.output {
        v["path"] = json!(o.path.display().to_string());
        if !o.file_id.is_empty() {
            v["media_id"] = json!(o.file_id);
        }
        // credit (WanGP Community License 2.0, §6): output may be sold only with attribution
        v["credit"] = json!("Made with WanGP");
        // The page plays the result via <video src={convertFileSrc(path)}>; the asset protocol scope is
        // empty in tauri.conf.json, so the file's folder must be allowed at runtime or playback is blocked.
        crate::asset_scope::allow_parent(&handle, &o.path);
        // WanGP writes each job into outputs/mcp_workspaces/<id>/ — also allow the whole outputs tree so a
        // file path we could not resolve (folder returned instead of the file) still plays.
        crate::asset_scope::allow_dir(&handle, &cfg.root.join("outputs"), true);
    }
    Ok(v)
}

#[tauri::command]
pub async fn preset_trial(app: AppHandle, st: State<'_, App>, preset: Preset, asset_id: Option<i64>) -> R<Value> {
    let core = st.core.clone();
    let asset = match asset_id {
        Some(id) => core.lib.get(id).map_err(e)?.ok_or_else(|| tr!("Item not found"))?,
        None => {
            let q = nexusvl_core::library::Query { limit: Some(50), ..Default::default() };
            let (items, _) = core.lib.query(&q).map_err(e)?;
            items.into_iter().find(|a| a.exists && a.kind != "image").ok_or_else(|| tr!("There's no video or audio in your library to test run with yet"))?
        }
    };
    if !asset.exists {
        return Err(tr!("The file is no longer there: {path}", path = asset.path.display()));
    }
    let aid = asset.id;
    let id = core.new_task_id();
    let title = tr!("Test run “{name}” · {title}", name = preset.name, title = asset.title);
    tauri::async_runtime::spawn(async move {
        let c2 = core.clone();
        let _ = core
            .run_task_as(id, "preset", title, Some(aid), |rep| async move {
                let n = preset.steps.len().max(1) as f64;
                let r = presets::run_steps(&c2, &preset, aid, true, |s| {
                    let _ = app.emit("nexusvl://event", json!({"type": "preset_step", "task": id, "step": s}));
                    if s.status != "run" {
                        rep.pct((s.index + 1) as f64 / n);
                    }
                })
                .await;
                match r.failed {
                    Some(f) => Err(anyhow::anyhow!(f)),
                    None => Ok(serde_json::to_value(r)?),
                }
            })
            .await;
    });
    Ok(json!({"task": id, "assetId": aid, "title": asset.title}))
}
