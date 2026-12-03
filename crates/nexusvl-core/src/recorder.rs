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
    /// The recording's project dir indexes a camera track (`files.camera` in
    /// project.json, or a `camera.mp4` next to the video). Derived at list
    /// time, not stored.
    pub has_camera: bool,
    /// Project thumbnail (`files.thumbnail` in project.json) when the file
    /// exists. `None` for flat recordings.
    pub thumbnail: Option<PathBuf>,
    /// Project dir id (`projects/<id>`) for project recordings — what
    /// `recorder_project_*` commands expect as `projectId`. `None` for flat
    /// recordings, which have no project manifest and can't open the editor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
}

/// What a recording project dir (`<root>/projects/<id>/`) tells the listing:
/// the freshest title/duration live in the manifest, not the DB row — the
/// user can rename/re-time in the editor after import. Parsed minimally via
/// `serde_json::Value` so core doesn't depend on the recorder crate's typed
/// schema (single source of truth stays `nexusvl_recorder::project`).
#[derive(Debug, Clone, Default)]
pub struct ProjectIndex {
    pub title: Option<String>,
    pub duration_ms: Option<i64>,
    pub has_camera: bool,
    pub thumbnail: Option<PathBuf>,
}

/// Read the project index for a video that lives inside a project dir
/// (`…/projects/<id>/screen.mp4` → sibling `project.json`). Returns `None`
/// for flat recordings — the caller keeps the stored row values.
pub fn project_index(video: &std::path::Path) -> Option<ProjectIndex> {
    let dir = video.parent()?;
    let raw = std::fs::read(dir.join("project.json")).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&raw).ok()?;
    let mut idx = ProjectIndex::default();
    idx.title = v.get("title").and_then(|t| t.as_str()).map(|s| s.to_string());
    idx.duration_ms = v
        .pointer("/timeline/durationMs")
        .and_then(|d| d.as_i64())
        .or_else(|| {
            std::fs::read(dir.join("meta.json"))
                .ok()
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
                .and_then(|m| m.get("durationSeconds").and_then(|d| d.as_f64()))
                .map(|s| (s * 1000.0) as i64)
        });
    idx.has_camera = v
        .pointer("/files/camera")
        .and_then(|c| c.as_str())
        .map(|c| !c.is_empty())
        .unwrap_or(false)
        || v.pointer("/capture/capturedCamera").and_then(|c| c.as_bool()).unwrap_or(false)
        || dir.join("camera.mp4").is_file();
    idx.thumbnail = v
        .pointer("/files/thumbnail")
        .and_then(|t| t.as_str())
        .map(|name| dir.join(name))
        .filter(|p| p.is_file());
    Some(idx)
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

/// Whether `path` has a `screen_recordings` row — guards batch operations so they
/// only touch files the recorder actually produced (not arbitrary library videos).
pub fn is_recording_path(lib: &Library, path: &std::path::Path) -> Result<bool> {
    let db = lib.db.lock().unwrap();
    let n: i64 = db.query_row(
        "SELECT COUNT(*) FROM screen_recordings WHERE path = ?1",
        [path.display().to_string()],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

/// Delete the `screen_recordings` row for `path` (the file itself is handled by the
/// caller — trashed or kept). Returns true when a row existed.
pub fn forget_recording(lib: &Library, path: &std::path::Path) -> Result<bool> {
    let db = lib.db.lock().unwrap();
    let n = db.execute("DELETE FROM screen_recordings WHERE path = ?1", [path.display().to_string()])?;
    Ok(n > 0)
}

/// Clear `asset_id` on the recording row — used by "remove from library" where the
/// file stays on disk and the row remains so the import scan doesn't re-import it.
pub fn unlink_recording(lib: &Library, path: &std::path::Path) -> Result<()> {
    let db = lib.db.lock().unwrap();
    db.execute("UPDATE screen_recordings SET asset_id = NULL WHERE path = ?1", [path.display().to_string()])?;
    Ok(())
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

/// Extensions the import scan treats as recordings (matched case-insensitively).
const VIDEO_EXTS: &[&str] = &["mp4", "mov", "m4v", "mkv", "webm", "avi"];

/// Video files directly inside `dir` (non-recursive), newest modification first.
/// Non-video files and subfolders are skipped; a missing/unreadable dir yields an
/// empty list — the caller checks `dir.is_dir()` for the error message.
pub fn video_files(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut out: Vec<(i64, PathBuf)> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
                .filter(|e| {
                    e.path()
                        .extension()
                        .map(|x| VIDEO_EXTS.contains(&x.to_string_lossy().to_ascii_lowercase().as_str()))
                        .unwrap_or(false)
                })
                .map(|e| {
                    let mt = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0);
                    (mt, e.path())
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by(|a, b| b.0.cmp(&a.0));
    out.into_iter().map(|(_, p)| p).collect()
}

/// Whether `path` is already known to the library — a `screen_recordings` row or an
/// `assets` row with the same path. Used by the import scan to dedup.
pub fn is_known(lib: &Library, path: &std::path::Path) -> Result<bool> {
    let db = lib.db.lock().unwrap();
    let p = path.display().to_string();
    let n: i64 = db.query_row(
        "SELECT (SELECT COUNT(*) FROM screen_recordings WHERE path = ?1) +
                (SELECT COUNT(*) FROM assets WHERE path = ?1)",
        [&p],
        |r| r.get(0),
    )?;
    Ok(n > 0)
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
            // Project recordings: the manifest/meta are fresher than the DB
            // row (editor renames, re-times, camera/thumbnail attaches).
            // Flat files keep the stored values — backward compatible.
            let idx = project_index(&path);
            let title = idx.as_ref().and_then(|i| i.title.clone()).unwrap_or(title);
            let duration_ms = idx.as_ref().and_then(|i| i.duration_ms).unwrap_or(duration_ms);
            // Project mode: size comes from the canonical screen.mp4 on disk;
            // flat rows keep the stored value.
            let bytes = if idx.is_some() {
                std::fs::metadata(&path).map(|m| m.len() as i64).unwrap_or(bytes)
            } else {
                bytes
            };
            // Project dir id = the video's parent dir name when it indexes a
            // manifest (`…/projects/<id>/screen.mp4`). Derived, not stored.
            let project_id = idx
                .as_ref()
                .and_then(|_| path.parent()?.file_name()?.to_str().map(|s| s.to_string()));
            ScreenRecording {
                id,
                has_subtitles: has_subtitles(&path),
                has_camera: idx.as_ref().map(|i| i.has_camera).unwrap_or(false),
                thumbnail: idx.and_then(|i| i.thumbnail),
                project_id,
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
            has_camera: false,
            thumbnail: None,
            project_id: None,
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

    #[test]
    fn video_files_filters_and_sorts() {
        let dir = tempfile::tempdir().unwrap();
        for n in ["a.mp4", "b.MOV", "c.txt", "d.webm"] {
            std::fs::write(dir.path().join(n), b"x").unwrap();
        }
        std::fs::create_dir(dir.path().join("sub.mp4")).unwrap(); // a dir named like a video is skipped
        let files = video_files(dir.path());
        let names: Vec<String> = files.iter().map(|p| p.file_name().unwrap().to_string_lossy().to_lowercase()).collect();
        assert_eq!(names.len(), 3, "{names:?}");
        assert!(names.contains(&"a.mp4".to_string()) && names.contains(&"b.mov".to_string()) && names.contains(&"d.webm".to_string()));
        assert!(!names.iter().any(|n| n == "sub.mp4" || n == "c.txt"));
        assert!(video_files(&dir.path().join("missing")).is_empty());
    }

    #[test]
    fn is_known_dedups() {
        let lib = Library::memory().unwrap();
        let p = PathBuf::from("/tmp/rec.mp4");
        assert!(!is_known(&lib, &p).unwrap());
        remember_recording(&lib, &rec("/tmp/rec.mp4", None, 1)).unwrap();
        assert!(is_known(&lib, &p).unwrap(), "screen_recordings row counts");
        assert!(!is_known(&lib, &PathBuf::from("/tmp/other.mp4")).unwrap());
    }

    /// W-REC-PROJ-INDEX: a video inside `projects/<id>/` gets title/duration/
    /// size/camera/thumbnail from project.json+meta.json at list time; flat
    /// files keep the stored row values.
    #[test]
    fn list_recordings_reads_project_index() {
        let lib = Library::memory().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let proj = dir.path().join("projects").join("rec_1");
        std::fs::create_dir_all(&proj).unwrap();
        let screen = proj.join("screen.mp4");
        std::fs::write(&screen, vec![0u8; 2048]).unwrap();
        std::fs::write(proj.join("camera.mp4"), b"cam").unwrap();
        std::fs::write(proj.join("thumb.jpg"), b"jpg").unwrap();
        std::fs::write(
            proj.join("project.json"),
            serde_json::json!({
                "schemaVersion": 1, "id": "rec_1", "title": "Editor Title",
                "createdAt": "2026-01-01T00:00:00Z", "updatedAt": "2026-01-01T00:00:00Z",
                "source": {"kind": "display"},
                "capture": {"fps": 30, "width": 1920, "height": 1080, "scaleFactor": 1.0,
                            "capturedSystemAudio": false, "capturedMicrophone": false,
                            "capturedCamera": true, "tracksCursor": true},
                "files": {"screen": "screen.mp4", "camera": "camera.mp4", "thumbnail": "thumb.jpg"},
                "timeline": {"durationMs": 12345, "segments": []},
                "editorState": {"version": 1, "playheadMs": 0, "zoom": 1.0, "annotationsVisible": true}
            })
            .to_string(),
        )
        .unwrap();
        // DB row has stale values on purpose — the manifest must win.
        remember_recording(
            &lib,
            &ScreenRecording {
                path: screen.clone(),
                title: "Stale".into(),
                started_at: 1,
                duration_ms: 1,
                bytes: 1,
                ..rec("x", None, 1)
            },
        )
        .unwrap();
        // Flat file next to it: stored values untouched.
        let flat = dir.path().join("flat.mp4");
        std::fs::write(&flat, b"flat").unwrap();
        remember_recording(&lib, &rec(&flat.display().to_string(), None, 2)).unwrap();

        let list = list_recordings(&lib, 10).unwrap();
        let proj_rec = list.iter().find(|r| r.path == screen).unwrap();
        assert_eq!(proj_rec.title, "Editor Title");
        assert_eq!(proj_rec.duration_ms, 12345);
        assert_eq!(proj_rec.bytes, 2048);
        assert!(proj_rec.has_camera);
        assert_eq!(
            proj_rec.thumbnail.as_deref(),
            Some(proj.join("thumb.jpg").as_path())
        );
        // Project dir id is derived from the manifest's parent dir — this is
        // what `go("editor", { projectId })` must send (not the DB row id).
        assert_eq!(proj_rec.project_id.as_deref(), Some("rec_1"));

        let flat_rec = list.iter().find(|r| r.path == flat).unwrap();
        assert_eq!(flat_rec.title, "clip");
        assert_eq!(flat_rec.duration_ms, 1000);
        assert_eq!(flat_rec.bytes, 10);
        assert!(!flat_rec.has_camera);
        assert!(flat_rec.thumbnail.is_none());
        assert!(flat_rec.project_id.is_none());
    }

    /// The dedup also catches files already in the library under the same path —
    /// e.g. imported by hand before the recording row existed, or via library add.
    #[test]
    fn is_known_assets_path_fallback() {
        let lib = Library::memory().unwrap();
        let p = PathBuf::from("/tmp/plain.mp4");
        lib.add(&crate::library::NewAsset {
            kind: "video".into(),
            title: "plain".into(),
            path: p.clone(),
            ..Default::default()
        })
        .unwrap();
        assert!(is_known(&lib, &p).unwrap(), "assets.path row counts as known");
        // …but a different path with the same title is not a duplicate
        assert!(!is_known(&lib, &PathBuf::from("/tmp/plain (1).mp4")).unwrap());
    }
}
