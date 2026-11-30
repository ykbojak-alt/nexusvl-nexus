//! Screen recordings made through the external recorder app (Capptivo, recorder feature).
//!
//! The recorder itself is a separate process (`nexusvl-recorder` crate + the Capptivo
//! binary); this module only keeps the metadata — one row per produced file in the
//! `screen_recordings` table of the same SQLite library — and links each recording to the
//! library asset it was imported as (`asset_id`, filled by `remember_recording`'s caller
//! after `Core::import_file`). The file content itself lives wherever the recorder wrote it.

use crate::library::Library;
use anyhow::Result;
use rusqlite::{params, OptionalExtension};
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
    /// A `<name>.srt` or `<name>.vtt` sits next to the video (transcription ran).
    /// Derived at list time, not stored.
    pub has_subtitles: bool,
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

/// The library asset a recording file was imported as: the link kept in
/// `screen_recordings`, falling back to a direct `assets.path` match (covers files
/// imported before the recording row existed, or rows whose import failed).
pub fn asset_id_for_path(lib: &Library, path: &std::path::Path) -> Result<Option<i64>> {
    let db = lib.db.lock().unwrap();
    let p = path.display().to_string();
    let linked: Option<i64> = db
        .query_row("SELECT asset_id FROM screen_recordings WHERE path = ?1", [&p], |r| r.get(0))
        .optional()?
        .flatten();
    if linked.is_some() {
        return Ok(linked);
    }
    Ok(db
        .query_row("SELECT id FROM assets WHERE path = ?1", [&p], |r| r.get(0))
        .optional()?)
}

/// `<video>.srt` / `<video>.vtt` next to the recording (transcription output, M3).
pub fn subtitle_paths(video: &std::path::Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let stem = video.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "recording".into());
    let dir = video.parent().map(|d| d.to_path_buf()).unwrap_or_default();
    (dir.join(format!("{stem}.srt")), dir.join(format!("{stem}.vtt")))
}

/// Whether a subtitle file (SRT or VTT) exists next to `video`.
pub fn has_subtitles(video: &std::path::Path) -> bool {
    let (srt, vtt) = subtitle_paths(video);
    srt.is_file() || vtt.is_file()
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
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<i64>>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, i64>(6)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .map(|(id, path, asset_id, title, started_at, duration_ms, bytes)| {
            let path = PathBuf::from(path);
            ScreenRecording {
                id,
                has_subtitles: has_subtitles(&path),
                path,
                asset_id,
                title,
                started_at,
                duration_ms,
                bytes,
            }
        })
        .collect())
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
            has_subtitles: false,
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
