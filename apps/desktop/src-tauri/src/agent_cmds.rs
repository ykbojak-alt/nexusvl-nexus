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
