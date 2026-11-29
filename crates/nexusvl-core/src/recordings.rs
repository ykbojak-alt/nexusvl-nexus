//! ( Ctrl-C, ): 7 ,. 
//!
//! (`model::Rec::raw`): 
//! - M3U8 : `<>/work/hls-rec-.../`,. 
//! - yt-dlp: `.nexusvl-tmp/<...>/`. , 
//! `<>/work/recordings-left.json`(`remember`),. 
//! - : aria2 , , , ,. 
//!
//! queue.json ( NexusVL , ). 
//! ""(), ,. 
//! ( MCP Core)(`Core::open`). 

use crate::config::Paths;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// 
pub const KEEP: Duration = Duration::from_secs(7 * 24 * 3600);

/// yt-dlp ( `<>/work/` )
const LEFT: &str = "recordings-left.json";
/// M3U8 (hls::record)
const HLS_REC: &str = "hls-rec-";

/// (): M3U8 , yt-dlp , 
pub fn swept(paths: &Paths, raw: &Path) -> bool {
    is_hls_rec(paths, raw) || is_ytdlp_tmp(raw)
}

fn is_hls_rec(paths: &Paths, p: &Path) -> bool {
    p.parent() == Some(paths.work.as_path()) && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(HLS_REC))
}

/// yt-dlp : `<>/.nexusvl-tmp/<...>`(ytdlp::temp_dir)
fn is_ytdlp_tmp(p: &Path) -> bool {
    p.file_name().is_some() && p.parent().and_then(Path::file_name).is_some_and(|n| n == ".nexusvl-tmp")
}

/// : yt-dlp ,. 
/// `<>/work/hls-rec-...` , ; , 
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
 // : , 
    let tmp = paths.work.join(format!("{LEFT}.{}", std::process::id()));
    if std::fs::write(&tmp, serde_json::to_vec(list).unwrap_or_default()).is_ok() {
        let _ = std::fs::rename(&tmp, &f);
    }
}

/// queue.json : (),. 
/// () None: , 
fn in_queue(paths: &Paths) -> Option<HashSet<PathBuf>> {
    let b = match std::fs::read(paths.data.join("queue.json")) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(HashSet::new()),
        Err(_) => return None,
    };
    let v = serde_json::from_slice::<Vec<serde_json::Value>>(&b).ok()?;
    Some(v.iter().filter_map(|x| x["job"]["rec"]["raw"].as_str()).map(PathBuf::from).collect())
}

/// : ; (). 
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

/// `keep` ( - - - - )
fn stale(p: &Path, keep: Duration) -> bool {
    last_write(p, 3).and_then(|t| t.elapsed().ok()).is_some_and(|age| age > keep)
}

/// : `keep` ,. queue.json 
pub fn sweep(paths: &Paths, keep: Duration) -> Vec<PathBuf> {
    let Some(busy) = in_queue(paths) else {
 tracing::info!("queue.json , ");
        return vec![];
    };
    let mut gone = vec![];
 // M3U8 : <>/work/hls-rec-...
    if let Ok(rd) = std::fs::read_dir(&paths.work) {
        for e in rd.flatten() {
            let p = e.path();
            if is_hls_rec(paths, &p) && p.is_dir() && !busy.contains(&p) && stale(&p, keep) && std::fs::remove_dir_all(&p).is_ok() {
                gone.push(p);
            }
        }
    }
 // yt-dlp : 
    let list = load(paths);
    if !list.is_empty() {
        let mut left = vec![];
        for p in list {
 // (, , ); yt-dlp (): , 
            if !p.is_dir() || !is_ytdlp_tmp(&p) {
                continue;
            }
            if busy.contains(&p) || !stale(&p, keep) {
                left.push(p);
                continue;
            }
            if std::fs::remove_dir_all(&p).is_ok() {
 //.nexusvl-tmp ()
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
 tracing::info!(" {days} : {}", p.display());
    }
    gone
}

#[cfg(test)]
mod tests {
    use super::*;

 /// () `ago` 
    fn age(p: &Path, ago: Duration) {
        let t = SystemTime::now() - ago;
        if p.is_dir() {
            for e in std::fs::read_dir(p).unwrap().flatten() {
                age(&e.path(), ago);
            }
        }
        std::fs::File::open(p).unwrap().set_modified(t).unwrap();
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
 // M3U8 : 8 , , 8 
        let old = raw_dir(&paths.work.join("hls-rec-aaaa-1"));
        let new = raw_dir(&paths.work.join("hls-rec-bbbb-2"));
        let waiting = raw_dir(&paths.work.join("hls-rec-cccc-3"));
 // : M3U8 (hls-...), 
        let resume = raw_dir(&paths.work.join("hls-0123456789ab"));
        let other = raw_dir(&paths.work.join("subs-x"));
 // yt-dlp :.nexusvl-tmp , 
        let save = dir.path().join("Elsewhere");
        let y_old = raw_dir(&save.join(".nexusvl-tmp/0123456789ab"));
        let y_new = raw_dir(&dir.path().join("Movies/.nexusvl-tmp/ba9876543210"));
 //.nexusvl-tmp (): 
        let y_other = raw_dir(&dir.path().join("Movies/.nexusvl-tmp/aaaaaaaaaaaa"));
 // : , 
        let radio = dir.path().join("Music/radio.mp3");
        std::fs::create_dir_all(radio.parent().unwrap()).unwrap();
        std::fs::write(&radio, b"mp3").unwrap();
        remember(&paths, &[y_old.clone(), y_new.clone(), radio.clone(), old.clone()]);
 assert_eq!(load(&paths), vec![y_old.clone(), y_new.clone()], " yt-dlp ");
        remember(&paths, &[y_old.clone()]);
 assert_eq!(load(&paths).len(), 2, "");
        for p in [&old, &waiting, &resume, &other, &y_old, &y_other, &radio] {
            age(p, 8 * DAY);
        }
        age(&new, DAY);
        age(&y_new, DAY);
 let saved = serde_json::json!([{"req": {"url": "https://a.invalid/live.m3u8", "record_live": true}, "title": "",
            "job": {"state": "run", "phase": "dl", "live": true, "rec": {"since": 1, "raw": waiting}}}]);
        std::fs::write(paths.data.join("queue.json"), serde_json::to_vec(&saved).unwrap()).unwrap();

        let gone = sweep(&paths, KEEP);
        assert_eq!(gone.len(), 2, "{gone:?}");
 assert!(!old.exists() && !y_old.exists(), "7 ");
 assert!(!save.join(".nexusvl-tmp").exists(), ".nexusvl-tmp ");
 assert!(new.exists() && y_new.exists(), "7 ");
 assert!(waiting.exists(), "queue.json ");
 assert!(resume.exists() && other.exists() && y_other.exists() && radio.exists(), "");
 assert_eq!(load(&paths), vec![y_new.clone()], "");

 // , : , 
        let long = raw_dir(&paths.work.join("hls-rec-dddd-4"));
        age(&long, 9 * DAY);
        std::fs::write(long.join("video"), b"ts ts").unwrap();
        assert!(sweep(&paths, KEEP).is_empty() && long.exists());

 // queue.json (): 
        age(&long, 9 * DAY);
        std::fs::write(paths.data.join("queue.json"), b"[{\"req\":").unwrap();
        assert!(sweep(&paths, KEEP).is_empty() && long.exists());
        std::fs::remove_file(paths.data.join("queue.json")).unwrap();
        let mut g = sweep(&paths, KEEP);
        g.sort();
        let mut want = vec![long.clone(), waiting.clone()];
        want.sort();
 assert_eq!(g, want, " queue.json (queue.json )");

 // 7 , ; 
        age(&y_new, 8 * DAY);
        assert_eq!(sweep(&paths, KEEP), vec![y_new.clone()]);
        assert!(!paths.work.join(LEFT).exists());
 assert!(y_other.exists() && dir.path().join("Movies/.nexusvl-tmp").exists(), ".nexusvl-tmp ");
    }

    #[test]
    fn only_touches_its_own_kinds() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::portable(dir.path());
        paths.ensure().unwrap();
 // , : , 
        let mine = raw_dir(&dir.path().join("Documents/important"));
        age(&mine, 30 * DAY);
        save(&paths, &[mine.clone()]);
        assert!(sweep(&paths, KEEP).is_empty() && mine.exists());
        assert!(load(&paths).is_empty());
 // work/ hls-rec- 
        let outside = raw_dir(&dir.path().join("hls-rec-zzzz-1"));
        age(&outside, 30 * DAY);
        assert!(sweep(&paths, KEEP).is_empty() && outside.exists());
 // : 
        assert!(swept(&paths, &paths.work.join("hls-rec-x-1")));
        assert!(swept(&paths, &dir.path().join("Movies/.nexusvl-tmp/0123456789ab")));
        assert!(!swept(&paths, &dir.path().join("Music/radio.mp3")));
        assert!(!swept(&paths, &outside));
    }
}
