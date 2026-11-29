//! Clipboard hint: only when a video link was copied and NexusVL is brought to the front (or opened) within 1 minute does the app ask whether to download it.
//! Nothing pops up at the moment of copying (it used to hint on every copy, which users found intrusive: a copied link is usually meant for someone else).
//!
//! - While NexusVL is running: the desktop app checks the system clipboard's change count every half second (only the count, never the content), recording when it last changed and
//!   whether NexusVL was in the foreground then (`AskGate`); the clipboard is read once only when NexusVL is brought to the front, and it asks only if it's a video link.
//!   Copies made inside NexusVL itself aren't asked about, and at most one question per copy.
//! - While NexusVL isn't running nothing watches the clipboard: the browser extension sees a video link copied on a web page and, through the host, writes a `copied-link.json`
//!   (which link, when, via `write_hint`); when NexusVL opens it reads it away (`take_hint`), and if the clipboard still holds this link and it's within 1 minute, it asks.
//!   Copies made in other programs while NexusVL wasn't running have an unknown copy time, so they aren't asked about.
//!
//! Only text that is exactly a link counts, and it must be a platform video page, a direct media link or an m3u8; ordinary web page links aren't bothered with.

use std::path::Path;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::detect::{detect, Kind};

/// How long after copying NexusVL must be brought to the front to ask
pub const ASK_WITHIN: Duration = Duration::from_secs(60);

/// A copy recorded by the extension (while NexusVL wasn't running), kept in the data directory
const HINT_FILE: &str = "copied-link.json";

/// Test switch for debug builds: with the `CAPTAE_TEST_NO_CLIPBOARD` environment variable set, NexusVL doesn't write the system clipboard (“Send to AI”, copy buttons),
/// just logging a line instead. Turned on for all manual testing so the user's clipboard isn't overwritten. Not compiled into release builds, always false there
pub fn writes_disabled() -> bool {
    #[cfg(debug_assertions)]
    {
        std::env::var_os("CAPTAE_TEST_NO_CLIPBOARD").is_some()
    }
    #[cfg(not(debug_assertions))]
    {
        false
    }
}

pub fn is_media_link(text: &str) -> Option<String> {
    let t = text.trim();
    if t.contains(char::is_whitespace) || t.len() > 2048 {
        return None;
    }
    let d = detect(t)?;
    match d.kind {
        Kind::Hls | Kind::File => Some(t.to_string()),
        Kind::Page if d.plat.is_some() || d.host.contains("vimeo") => Some(t.to_string()),
        _ => None,
    }
}

/// Whether to read the clipboard when NexusVL is brought to the front
#[derive(Debug, PartialEq, Eq)]
pub enum Ask {
    /// Don't ask
    No,
    /// Read the clipboard and ask if it's a video link
    Any,
    /// Read the clipboard and ask only if it's still this link (the copy the extension recorded: if something else was copied since, the copy time is unknown)
    Only(String),
}

/// A record of the clipboard's last change, deciding whether to ask when NexusVL is brought to the front (rules at the top of the file). All times are passed in by the caller, to make testing easy
#[derive(Debug, Default)]
pub struct AskGate {
    /// The change count last seen; None = not seen yet (whatever the clipboard already held at startup doesn't count as a new copy)
    seen: Option<isize>,
    last: Option<Change>,
}

#[derive(Debug)]
struct Change {
    at: Instant,
    /// NexusVL was in the foreground when it changed: copied inside NexusVL
    front: bool,
    /// The link recorded by the extension (copied while NexusVL wasn't running)
    url: Option<String>,
    /// This copy has been asked about, or already judged not to ask
    done: bool,
}

impl AskGate {
    pub const fn new() -> Self {
        Self { seen: None, last: None }
    }

    /// Check the clipboard's change count (checked periodically in the background; also checked right before NexusVL is brought to the front). front: whether NexusVL is in the foreground right now
    pub fn observe(&mut self, count: isize, now: Instant, front: bool) {
        if self.seen.is_some_and(|s| s != count) {
            self.last = Some(Change { at: now, front, url: None, done: false });
        }
        self.seen = Some(count);
    }

    /// A copy recorded by the extension: url was copied at at (NexusVL wasn't running then)
    pub fn hinted(&mut self, url: String, at: Instant) {
        self.last = Some(Change { at, front: false, url: Some(url), done: false });
    }

    /// NexusVL was brought to the front. count is the change count at this moment: a copy made between two background checks and switched over at once counts as before the switch (not a copy inside NexusVL)
    pub fn activate(&mut self, count: isize, now: Instant, within: Duration) -> Ask {
        self.observe(count, now, false);
        let Some(c) = self.last.as_mut() else { return Ask::No };
        if c.done {
            return Ask::No;
        }
        c.done = true;
        if c.front || now.saturating_duration_since(c.at) > within {
            return Ask::No;
        }
        match c.url.take() {
            Some(u) => Ask::Only(u),
            None => Ask::Any,
        }
    }
}

/// Extension: a video link was copied on a web page (called by the host). Written whether or not NexusVL is running, read only when NexusVL opens
pub fn write_hint(data_dir: &Path, url: &str) -> std::io::Result<()> {
    let at = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let tmp = data_dir.join(format!("{HINT_FILE}.tmp"));
    std::fs::write(&tmp, serde_json::json!({ "url": url, "at": at }).to_string())?;
    std::fs::rename(tmp, data_dir.join(HINT_FILE))
}

/// When NexusVL opens: read away the copy recorded by the extension (deleted once read), returning the link and how long ago; ones older than within or with a future time (clock changed) are discarded
pub fn take_hint(data_dir: &Path, within: Duration) -> Option<(String, Duration)> {
    let f = data_dir.join(HINT_FILE);
    let s = std::fs::read_to_string(&f).ok()?;
    let _ = std::fs::remove_file(&f);
    let v: serde_json::Value = serde_json::from_str(&s).ok()?;
    let url = v["url"].as_str()?.to_string();
    let at = UNIX_EPOCH + Duration::from_millis(v["at"].as_u64()?);
    let age = SystemTime::now().duration_since(at).ok()?;
    (age <= within).then_some((url, age))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links() {
        assert!(is_media_link("https://www.youtube.com/watch?v=1").is_some());
        assert!(is_media_link(" https://a.com/x.mp4 ").is_some());
        assert!(is_media_link("https://vimeo.com/1084537").is_some());
        assert!(is_media_link("https://news.example.com/article").is_none());
        assert!(is_media_link("Look at this https://youtube.com/watch?v=1").is_none());
    }

    #[test]
    fn ask_gate() {
        let t0 = Instant::now();
        let s = |n: u64| t0 + Duration::from_secs(n);
        let w = ASK_WITHIN;

        // Whatever's already on the clipboard at startup doesn't count
        let mut g = AskGate::new();
        g.observe(5, s(0), false);
        assert_eq!(g.activate(5, s(1), w), Ask::No);
        // Copied in another program, switched over 30 seconds later: asks; switched over again: no more asking
        g.observe(6, s(10), false);
        assert_eq!(g.activate(6, s(40), w), Ask::Any);
        assert_eq!(g.activate(6, s(45), w), Ask::No);
        // Switched over 1 minute after copying: doesn't ask
        g.observe(7, s(100), false);
        assert_eq!(g.activate(7, s(161), w), Ask::No);
        // Exactly 1 minute: still asks
        g.observe(8, s(200), false);
        assert_eq!(g.activate(8, s(260), w), Ask::Any);
        // Copied inside NexusVL (NexusVL was in the foreground then): doesn't ask
        g.observe(9, s(300), true);
        assert_eq!(g.activate(9, s(310), w), Ask::No);
        // Switched over right after copying, the background hasn't seen this change yet: counts as before the switch, asks
        assert_eq!(g.activate(10, s(400), w), Ask::Any);
        // Never changed (just switching back and forth): doesn't ask
        assert_eq!(g.activate(10, s(405), w), Ask::No);

        // Recorded by the extension (copied while NexusVL wasn't running): only this link counts
        let mut g = AskGate::new();
        g.hinted("https://youtu.be/x".into(), s(0));
        g.observe(3, s(5), false);
        assert_eq!(g.activate(3, s(20), w), Ask::Only("https://youtu.be/x".into()));
        assert_eq!(g.activate(3, s(25), w), Ask::No);
        // Something else copied after the extension recorded it: the later one wins
        let mut g = AskGate::new();
        g.hinted("https://youtu.be/x".into(), s(0));
        g.observe(3, s(1), false);
        g.observe(4, s(2), false);
        assert_eq!(g.activate(4, s(3), w), Ask::Any);
        // Opening more than 1 minute after the extension recorded it: doesn't ask
        let mut g = AskGate::new();
        g.hinted("https://youtu.be/x".into(), s(0));
        assert_eq!(g.activate(1, s(61), w), Ask::No);
    }

    #[test]
    fn hint_file() {
        let d = tempfile::tempdir().unwrap();
        write_hint(d.path(), "https://youtu.be/x").unwrap();
        let (url, age) = take_hint(d.path(), ASK_WITHIN).unwrap();
        assert_eq!(url, "https://youtu.be/x");
        assert!(age < Duration::from_secs(5));
        // Deleted once read
        assert!(!d.path().join(HINT_FILE).exists());
        assert!(take_hint(d.path(), ASK_WITHIN).is_none());
        // Too old ones are discarded, and deleted too
        let old = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64 - 120_000;
        std::fs::write(d.path().join(HINT_FILE), format!(r#"{{"url":"https://youtu.be/y","at":{old}}}"#)).unwrap();
        assert!(take_hint(d.path(), ASK_WITHIN).is_none());
        assert!(!d.path().join(HINT_FILE).exists());
        // Ones with a future time (clock changed) are discarded
        let later = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64 + 600_000;
        std::fs::write(d.path().join(HINT_FILE), format!(r#"{{"url":"https://youtu.be/z","at":{later}}}"#)).unwrap();
        assert!(take_hint(d.path(), ASK_WITHIN).is_none());
    }
}
