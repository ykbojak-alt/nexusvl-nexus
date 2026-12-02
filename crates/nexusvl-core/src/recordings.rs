//! Raw data left behind when a live recording quits before being processed (two Ctrl-C presses while recording from the command line, or killed or crashed while recording): kept for 7 days, then deleted at startup.
//!
//! There are three kinds of raw data (`model::Rec::raw`):
//! - M3U8 engine: `<data dir>/work/hls-rec-…/`, found by name.
//! - yt-dlp: the job's temporary directory under the save location, `.nexusvl-tmp/<…>/`. The save location can be any folder, so when the command line quits without processing,
//!   it's recorded in `<data dir>/work/recordings-left.json` (`remember`), and found at startup by that record.
//! - Radio streams: the file aria2 writes straight into the save location, named as the final file and playable as is; it isn't a scratch file, so it isn't deleted.
//!
//! Ones still recorded in the desktop app's queue.json (NexusVL quit mid-recording, waiting to be processed next time it opens) are never deleted no matter how old.
//! “How old” means the last write (the directory itself and the newest file in it), so something recorded for days and still recording isn't taken for old.
//! Both the desktop app and the command line (and the Core the MCP process starts when the desktop app isn't running) clear once at startup (`Core::open`).

use crate::config::Paths;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// How long to keep it
pub const KEEP: Duration = Duration::from_secs(7 * 24 * 3600);

/// The yt-dlp temporary directories the command line recorded (in `<data dir>/work/`)
const LEFT: &str = "recordings-left.json";
/// The name prefix of the M3U8 engine's live-recording raw data directories (hls::record)
const HLS_REC: &str = "hls-rec-";

/// Whether this raw data gets deleted automatically in due time (the command line says so based on this): the M3U8 engine's directories and yt-dlp's temp directories do, the radio-stream files don't
pub fn swept(paths: &Paths, raw: &Path) -> bool {
    is_hls_rec(paths, raw) || is_ytdlp_tmp(raw)
}

fn is_hls_rec(paths: &Paths, p: &Path) -> bool {
    p.parent() == Some(paths.work.as_path()) && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(HLS_REC))
}

/// A job's yt-dlp temporary directory: `<save location>/.nexusvl-tmp/<…>` (ytdlp::temp_dir)
fn is_ytdlp_tmp(p: &Path) -> bool {
    p.file_name().is_some() && p.parent().and_then(Path::file_name).is_some_and(|n| n == ".nexusvl-tmp")
}

/// Called when the command line quits without processing: record the yt-dlp temp directories left in the save location, to be deleted at startup later.
/// `<data dir>/work/hls-rec-…` is found by name and needn't be recorded; radio-stream files aren't deleted and aren't recorded either
pub fn remember(paths: &Paths, raws: &[PathBuf]) {
    let add: Vec<&PathBuf> = raws.iter().filter(|p| is_ytdlp_tmp(p)).collect();
    if add.is_empty() {
        return;
    }
    let mut list = load(paths);
    for p in add {
        if !list.contains(p) {
            list.push(p.clone());
        }
    }
    save(paths, &list);
}

fn load(paths: &Paths) -> Vec<PathBuf> {
    std::fs::read(paths.work.join(LEFT)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn save(paths: &Paths, list: &[PathBuf]) {
    let f = paths.work.join(LEFT);
    if list.is_empty() {
        let _ = std::fs::remove_file(&f);
        return;
    }
    let _ = std::fs::create_dir_all(&paths.work);
    // Write to the side first, then swap: while the desktop app and the command line clean at the same time, no one reads a half-written file
    let tmp = paths.work.join(format!("{LEFT}.{}", std::process::id()));
    if std::fs::write(&tmp, serde_json::to_vec(list).unwrap_or_default()).is_ok() {
        let _ = std::fs::rename(&tmp, &f);
    }
}

/// Recording raw data recorded in queue.json: the desktop app's recordings waiting to be processed next time it opens (interrupted ones), and failed jobs still in the list.
/// Returns None when it can't be read (the desktop app may be writing it): nothing is deleted this time, try again later
fn in_queue(paths: &Paths) -> Option<HashSet<PathBuf>> {
    let b = match std::fs::read(paths.data.join("queue.json")) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(HashSet::new()),
        Err(_) => return None,
    };
    let v = serde_json::from_slice::<Vec<serde_json::Value>>(&b).ok()?;
    Some(v.iter().filter_map(|x| x["job"]["rec"]["raw"].as_str()).map(PathBuf::from).collect())
}

/// The last write: a file checks itself; a directory checks itself and the newest inside (three levels down). Doesn't follow symlinks
fn last_write(p: &Path, depth: u32) -> Option<SystemTime> {
    let m = std::fs::symlink_metadata(p).ok()?;
    let mut t = m.modified().ok()?;
    if m.is_dir() && depth > 0 {
        for e in std::fs::read_dir(p).ok()?.flatten() {
            if let Some(c) = last_write(&e.path(), depth - 1) {
                t = t.max(c);
            }
        }
    }
    Some(t)
}

/// Whether the last write is before `keep` (times in the future — the system clock was changed — don't count as old)
fn stale(p: &Path, keep: Duration) -> bool {
    last_write(p, 3).and_then(|t| t.elapsed().ok()).is_some_and(|age| age > keep)
}

/// Called at startup: delete recording raw data whose last write is before `keep`, returning which were deleted. Ones in queue.json aren't deleted
pub fn sweep(paths: &Paths, keep: Duration) -> Vec<PathBuf> {
    let Some(busy) = in_queue(paths) else {
        tracing::info!("queue.json couldn't be read this time; not cleaning up the raw data left by live recordings yet");
        return vec![];
    };
    let mut gone = vec![];
    // M3U8 engine's: <data dir>/work/hls-rec-…
    if let Ok(rd) = std::fs::read_dir(&paths.work) {
        for e in rd.flatten() {
            let p = e.path();
            if is_hls_rec(paths, &p) && p.is_dir() && !busy.contains(&p) && stale(&p, keep) && std::fs::remove_dir_all(&p).is_ok() {
                gone.push(p);
            }
        }
    }
    // yt-dlp's: recorded when the command line quit
    let list = load(paths);
    if !list.is_empty() {
        let mut left = vec![];
        for p in list {
            // Already gone (processed, deleted by the user, moved away); or not a yt-dlp temp directory at all (the record was edited): leave it, and drop the record too
            if !p.is_dir() || !is_ytdlp_tmp(&p) {
                continue;
            }
            if busy.contains(&p) || !stale(&p, keep) {
                left.push(p);
                continue;
            }
            if std::fs::remove_dir_all(&p).is_ok() {
                // Delete .nexusvl-tmp too once it's empty (keep it if other jobs' directories are inside)
                if let Some(parent) = p.parent() {
                    let _ = std::fs::remove_dir(parent);
                }
                gone.push(p);
            } else {
                left.push(p);
            }
        }
        save(paths, &left);
    }
    let days = keep.as_secs() / 86_400;
    for p in &gone {
        tracing::info!("Deleted unprocessed live-recording raw data from over {days} days ago: {}", p.display());
    }
    gone
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Set a file's or directory's (and its contents') last modified time to be `ago` in the past
    fn age(p: &Path, ago: Duration) {
        let t = SystemTime::now() - ago;
        if p.is_dir() {
            for e in std::fs::read_dir(p).unwrap().flatten() {
                age(&e.path(), ago);
            }
        }
        // File::set_modified can't open a directory on Windows; fs::set_times can
        std::fs::set_times(p, std::fs::FileTimes::new().set_modified(t)).unwrap();
    }

    fn raw_dir(p: &Path) -> PathBuf {
        std::fs::create_dir_all(p).unwrap();
        std::fs::write(p.join("video"), b"ts").unwrap();
        p.to_path_buf()
    }

    const DAY: Duration = Duration::from_secs(86_400);

    #[test]
    fn keeps_seven_days_and_what_queue_still_needs() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::portable(dir.path());
        paths.ensure().unwrap();
        // M3U8 engine ones: from 8 days ago, from yesterday, and from 8 days ago but still waiting for the desktop app to process
        let old = raw_dir(&paths.work.join("hls-rec-aaaa-1"));
        let new = raw_dir(&paths.work.join("hls-rec-bbbb-2"));
        let waiting = raw_dir(&paths.work.join("hls-rec-cccc-3"));
        // Not from live recording: the segments an ordinary M3U8 download keeps for resuming (hls-…), other scratch files
        let resume = raw_dir(&paths.work.join("hls-0123456789ab"));
        let other = raw_dir(&paths.work.join("subs-x"));
        // yt-dlp ones: under the save location's .nexusvl-tmp, recorded when the command line quit
        let save = dir.path().join("Elsewhere");
        let y_old = raw_dir(&save.join(".nexusvl-tmp/0123456789ab"));
        let y_new = raw_dir(&dir.path().join("Movies/.nexusvl-tmp/ba9876543210"));
        // Another one in the same .nexusvl-tmp that wasn't recorded (left for another paused job to resume): left alone
        let y_other = raw_dir(&dir.path().join("Movies/.nexusvl-tmp/aaaaaaaaaaaa"));
        // Radio-stream files: not deleted, not recorded either
        let radio = dir.path().join("Music/radio.mp3");
        std::fs::create_dir_all(radio.parent().unwrap()).unwrap();
        std::fs::write(&radio, b"mp3").unwrap();
        remember(&paths, &[y_old.clone(), y_new.clone(), radio.clone(), old.clone()]);
        assert_eq!(load(&paths), vec![y_old.clone(), y_new.clone()], "only yt-dlp temp directories are recorded");
        remember(&paths, &[y_old.clone()]);
        assert_eq!(load(&paths).len(), 2, "something recorded before isn't recorded twice");
        for p in [&old, &waiting, &resume, &other, &y_old, &y_other, &radio] {
            age(p, 8 * DAY);
        }
        age(&new, DAY);
        age(&y_new, DAY);
        let saved = serde_json::json!([{"req": {"url": "https://a.invalid/live.m3u8", "record_live": true}, "title": "Live",
            "job": {"state": "run", "phase": "dl", "live": true, "rec": {"since": 1, "raw": waiting}}}]);
        std::fs::write(paths.data.join("queue.json"), serde_json::to_vec(&saved).unwrap()).unwrap();

        let gone = sweep(&paths, KEEP);
        assert_eq!(gone.len(), 2, "{gone:?}");
        assert!(!old.exists() && !y_old.exists(), "ones from over 7 days ago are deleted");
        assert!(!save.join(".nexusvl-tmp").exists(), "an emptied .nexusvl-tmp is deleted too");
        assert!(new.exists() && y_new.exists(), "ones from within 7 days are kept");
        assert!(waiting.exists(), "ones queue.json still waits to process aren't deleted");
        assert!(resume.exists() && other.exists() && y_other.exists() && radio.exists(), "other things are left alone");
        assert_eq!(load(&paths), vec![y_new.clone()], "deleted ones aren't recorded anymore");

        // Recorded for many days and still being written: look at the last write, so it isn't old
        let long = raw_dir(&paths.work.join("hls-rec-dddd-4"));
        age(&long, 9 * DAY);
        std::fs::write(long.join("video"), b"ts ts").unwrap();
        assert!(sweep(&paths, KEEP).is_empty() && long.exists());

        // queue.json can't be read (being written): nothing is deleted this time
        age(&long, 9 * DAY);
        std::fs::write(paths.data.join("queue.json"), b"[{\"req\":").unwrap();
        assert!(sweep(&paths, KEEP).is_empty() && long.exists());
        std::fs::remove_file(paths.data.join("queue.json")).unwrap();
        let mut g = sweep(&paths, KEEP);
        g.sort();
        let mut want = vec![long.clone(), waiting.clone()];
        want.sort();
        assert_eq!(g, want, "cleans as usual without queue.json (ones no longer recorded in queue.json too)");

        // 7 days pass, the recorded one is deleted too; the record goes with it
        age(&y_new, 8 * DAY);
        assert_eq!(sweep(&paths, KEEP), vec![y_new.clone()]);
        assert!(!paths.work.join(LEFT).exists());
        assert!(y_other.exists() && dir.path().join("Movies/.nexusvl-tmp").exists(), ".nexusvl-tmp with other jobs is kept");
    }

    #[test]
    fn only_touches_its_own_kinds() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::portable(dir.path());
        paths.ensure().unwrap();
        // A record that was edited to point elsewhere: not deleted, and the record dropped
        let mine = raw_dir(&dir.path().join("Documents/important"));
        age(&mine, 30 * DAY);
        save(&paths, &[mine.clone()]);
        assert!(sweep(&paths, KEEP).is_empty() && mine.exists());
        assert!(load(&paths).is_empty());
        // Ones outside work/ whose names start with hls-rec- are left alone
        let outside = raw_dir(&dir.path().join("hls-rec-zzzz-1"));
        age(&outside, 30 * DAY);
        assert!(sweep(&paths, KEEP).is_empty() && outside.exists());
        // Whether it's deleted automatically: the command line says so based on this
        assert!(swept(&paths, &paths.work.join("hls-rec-x-1")));
        assert!(swept(&paths, &dir.path().join("Movies/.nexusvl-tmp/0123456789ab")));
        assert!(!swept(&paths, &dir.path().join("Music/radio.mp3")));
        assert!(!swept(&paths, &outside));
    }
}
