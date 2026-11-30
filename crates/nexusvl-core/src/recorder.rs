//! Screen recordings made through the external recorder app (Capptivo, recorder feature).
//!
//! The recorder itself is a separate process (`nexusvl-recorder` crate + the Capptivo
//! binary); this module only keeps the metadata — one row per produced file in the
//! `screen_recordings` table of the same SQLite library — and links each recording to the
//! library asset it was imported as (`asset_id`, filled by `remember_recording`'s caller
//! after `Core::import_file`). The file content itself lives wherever the recorder wrote it.

use crate::library::Library;
use anyhow::Result;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// One recorded file, as shown on the Record page.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenRecording {
    pub id: i64,
    pub path: PathBuf,
    /// Library asset the file was imported as (assets.id); None until imported.
    pub asset_id: Option<i64>,
    pub title: String,
    /// Unix ms when recording started.
    pub started_at: i64,
    pub duration_ms: i64,
    pub bytes: i64,
}

/// Record (or refresh) a produced file. Idempotent on `path`: importing the same file
/// twice updates the row instead of duplicating it.
pub fn remember_recording(lib: &Library, r: &ScreenRecording) -> Result<()> {
    let db = lib.db.lock().unwrap();
    db.execute(
        "INSERT INTO screen_recordings(path, asset_id, title, started_at, duration_ms, bytes)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(path) DO UPDATE SET asset_id = excluded.asset_id, title = excluded.title,
             started_at = excluded.started_at, duration_ms = excluded.duration_ms, bytes = excluded.bytes",
        params![r.path.display().to_string(), r.asset_id, r.title, r.started_at, r.duration_ms, r.bytes],
    )?;
    Ok(())
}

/// Newest recordings first.
pub fn list_recordings(lib: &Library, limit: u32) -> Result<Vec<ScreenRecording>> {
    let db = lib.db.lock().unwrap();
    let mut st = db.prepare(
        "SELECT id, path, asset_id, title, started_at, duration_ms, bytes
         FROM screen_recordings ORDER BY started_at DESC LIMIT ?1",
    )?;
    let rows = st
        .query_map([limit], |r| {
            Ok(ScreenRecording {
                id: r.get(0)?,
                path: PathBuf::from(r.get::<_, String>(1)?),
                asset_id: r.get(2)?,
                title: r.get(3)?,
                started_at: r.get(4)?,
                duration_ms: r.get(5)?,
                bytes: r.get(6)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(path: &str, asset: Option<i64>, at: i64) -> ScreenRecording {
        ScreenRecording {
            id: 0,
            path: PathBuf::from(path),
            asset_id: asset,
            title: "clip".into(),
            started_at: at,
            duration_ms: 1000,
            bytes: 10,
        }
    }

    #[test]
    fn remember_and_list() {
        let lib = Library::memory().unwrap();
        assert!(list_recordings(&lib, 10).unwrap().is_empty());
        remember_recording(&lib, &rec("/tmp/a.mp4", None, 100)).unwrap();
        remember_recording(&lib, &rec("/tmp/b.mp4", Some(7), 200)).unwrap();
        // Same path again: refresh, not a duplicate
        remember_recording(&lib, &rec("/tmp/a.mp4", Some(3), 300)).unwrap();
        let list = list_recordings(&lib, 10).unwrap();
        assert_eq!(list.len(), 2);
        // Re-remembering "/tmp/a.mp4" refreshed its started_at to 300, so it sorts first now.
        assert_eq!(list[0].path.to_string_lossy(), "/tmp/a.mp4");
        assert_eq!(list[0].asset_id, Some(3), "re-remember updates the link");
        assert_eq!(list[1].path.to_string_lossy(), "/tmp/b.mp4");
        assert_eq!(list[1].asset_id, Some(7));
    }
}
