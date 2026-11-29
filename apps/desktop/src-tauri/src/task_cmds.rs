//! Operations on background tasks (conversion, subtitles, editing, joining, preset dry-run, ..., core tasks.rs).

use crate::App;
use tauri::State;

/// Cancel a background task that is still running: the task's future is dropped, ffmpeg and other child processes end with it, and half-written files are deleted (core tasks::Partial),
/// so they never enter the library. Afterwards a task event arrives with `st` set to `cancel`, and the command that started the task returns the error `CANCELLED`.
/// Returns false when the task has already finished (or does not exist).
#[tauri::command]
pub fn task_cancel(app: State<App>, id: u64) -> bool {
    let ok = app.core.cancel_task(id);
    tracing::info!("Cancel background task {id}: {}", if ok { "cancelled" } else { "already finished" });
    ok
}
