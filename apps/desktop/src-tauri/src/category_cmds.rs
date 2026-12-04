//! Library categories and "organize with AI" (core categorize.rs and the category part of library.rs).

use crate::{e, App, R};
use nexusvl_core::categorize::{self, Edit};
use nexusvl_core::tr;
use serde_json::{json, Value};
use tauri::State;

/// All categories (each with its item count) and the uncategorized count
#[tauri::command]
pub fn library_categories(app: State<App>) -> R<Value> {
    let (items, none) = app.core.lib.categories().map_err(e)?;
    Ok(json!({"items": items, "none": none}))
}

/// Create (with no id) or rename and change the description. User-created and user-renamed ones count as the user's: kept on reorganization
#[tauri::command]
pub fn category_save(app: State<App>, id: Option<i64>, name: String, desc: Option<String>) -> R<i64> {
    let lib = &app.core.lib;
    let id = match id {
        Some(id) => {
            let (cats, _) = lib.categories().map_err(e)?;
            let cur = cats.iter().find(|c| c.id == id).ok_or_else(|| tr!("This category no longer exists"))?;
            let renamed = cur.name != name.trim();
            lib.update_category(id, renamed.then_some(name.as_str()), desc.as_deref(), renamed.then_some("user")).map_err(e)?;
            id
        }
        None => lib.add_category(&name, desc.as_deref().unwrap_or(""), "user").map_err(e)?,
    };
    app.core.emit_library();
    Ok(id)
}

/// Delete a category; its items go back to uncategorized
#[tauri::command]
pub fn category_delete(app: State<App>, id: i64) -> R<()> {
    app.core.lib.delete_category(id).map_err(e)?;
    app.core.emit_library();
    Ok(())
}

#[tauri::command]
pub fn category_merge(app: State<App>, from: i64, into: i64) -> R<()> {
    app.core.lib.merge_category(from, into).map_err(e)?;
    app.core.emit_library();
    Ok(())
}

#[tauri::command]
pub fn category_reorder(app: State<App>, ids: Vec<i64>) -> R<()> {
    app.core.lib.reorder_categories(&ids).map_err(e)?;
    app.core.emit_library();
    Ok(())
}

/// The user puts items into a category by hand (cat empty = uncategorized): automatic organization no longer touches them afterwards
#[tauri::command]
pub fn asset_set_category(app: State<App>, ids: Vec<i64>, cat: Option<i64>) -> R<()> {
    app.core.lib.set_category(&ids, cat, "user").map_err(e)?;
    app.core.emit_library();
    Ok(())
}

/// Before organizing: how many items get sent, to whom, and roughly how many tokens
#[tauri::command]
pub async fn categorize_estimate(app: State<'_, App>) -> R<categorize::Estimate> {
    // estimate() loads every asset + fs-stats thumbs/captions — O(library)
    // work that must not run on the main thread (W-070.21).
    let core = app.core.clone();
    tauri::async_runtime::spawn_blocking(move || categorize::estimate(&core).map_err(e))
        .await
        .map_err(|err| err.to_string())?
}

/// Organize (a background task, kind = categorize, progress via task events): returns a proposal; the library is unchanged until the user confirms
#[tauri::command]
pub async fn categorize_propose(st: State<'_, App>) -> R<Value> {
    let core = st.core.clone();
    let c2 = core.clone();
    core.run_task("categorize", tr!("Organize library with AI"), None, |rep| async move { Ok(serde_json::to_value(categorize::propose(&c2, &rep).await?)?) })
        .await
        .map_err(e)
}

/// The user confirmed the proposal (edits: rename, merge, delete)
#[tauri::command]
pub fn categorize_apply(app: State<App>, edits: Vec<Edit>) -> R<categorize::Applied> {
    categorize::apply(&app.core, &edits).map_err(e)
}

/// Discard this proposal
#[tauri::command]
pub fn categorize_discard(app: State<App>) {
    categorize::discard(&app.core);
}

/// "File the uncategorized": only place into existing categories (a background task)
#[tauri::command]
pub async fn categorize_rest(st: State<'_, App>) -> R<Value> {
    let core = st.core.clone();
    let c2 = core.clone();
    let r = core
        .run_task("categorize", tr!("Filing uncategorized items"), None, |rep| async move {
            let (filed, none) = categorize::file_items(&c2, &nexusvl_core::library::Pick::Uncategorized, Some(&rep)).await?;
            Ok(json!({"filed": filed, "none": none}))
        })
        .await
        .map_err(e)?;
    core.emit_library();
    Ok(r)
}

/// Clear all AI-added tags
#[tauri::command]
pub fn ai_tags_clear(app: State<App>) -> R<u64> {
    let n = app.core.lib.clear_ai_tags().map_err(e)?;
    app.core.emit_library();
    Ok(n)
}

/// The "Test connection" in the settings: whether it connected and whether it can see images (stored in the setting's llmVision)
#[tauri::command]
pub async fn llm_test(st: State<'_, App>) -> R<Value> {
    let core = st.core.clone();
    let llm = nexusvl_core::llm::Llm::from_settings(&core.settings()).ok_or_else(|| tr!("Add the address and model name first"))?;
    let r = nexusvl_core::llm::test(&core.http(), &llm).await.map_err(e)?;
    core.patch_settings(&json!({"llmVision": if r.vision { "yes" } else { "no" }})).map_err(e)?;
    Ok(json!(r))
}

/// The "Test" button for text-to-speech: synthesizes a short sample and
/// returns it base64-encoded so the UI can play it.
#[tauri::command]
pub async fn tts_test(st: State<'_, App>) -> R<Value> {
    let core = st.core.clone();
    let s = core.settings();
    if s.tts_provider.trim().is_empty() {
        return Err(tr!("Choose a speech provider first"));
    }
    let sample = nexusvl_core::tts::synthesize(&core.http(), &s, "Hello! This is a test of text-to-speech.").await.map_err(e)?;
    use base64::Engine;
    Ok(json!({
        "audio": base64::engine::general_purpose::STANDARD.encode(&sample.bytes),
        "contentType": sample.content_type,
    }))
}
