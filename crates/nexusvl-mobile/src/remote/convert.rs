//! JSON( `Job`, , , apps/desktop/src/lib/types.ts)→ ; 
//! nexusvl-remote → `MobileError`( + ). 

use crate::types::{bytes, MobileFailure};
use crate::{MobileAsset, MobileEntry, MobileError, MobileJob, MobileJobState, MobileLogLine, MobilePlaylist, MobileProbe, MobileQuality, MobileVariant};
use nexusvl_core::errors::{self, Failure};
use nexusvl_core::{i18n, tr};
use nexusvl_remote::client::{self, RemoteError};
use nexusvl_remote::proto;
use serde_json::Value;

fn s(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_string()
}

fn os(v: &Value, k: &str) -> Option<String> {
    v[k].as_str().filter(|x| !x.is_empty()).map(str::to_string)
}

fn b(v: &Value, k: &str) -> bool {
    v[k].as_bool().unwrap_or(false)
}

fn f(v: &Value, k: &str) -> f64 {
    v[k].as_f64().unwrap_or(0.0)
}

fn oi(v: &Value, k: &str) -> Option<i64> {
    v[k].as_i64()
}

fn ou32(v: &Value, k: &str) -> Option<u32> {
    v[k].as_u64().map(|n| n.min(u32::MAX as u64) as u32)
}

fn entry(e: &Value) -> MobileEntry {
    MobileEntry { id: s(e, "id"), title: s(e, "title"), duration: e["dur"].as_f64(), thumb: os(e, "thumb"), url: s(e, "url"), index: ou32(e, "n").unwrap_or(0) }
}

fn playlist(p: &Value) -> Option<MobilePlaylist> {
    p.is_object().then(|| MobilePlaylist { url: s(p, "url"), count: ou32(p, "count"), index: ou32(p, "index") })
}

/// `fail`(`Failure::to_json` )→. ; ()
pub fn failure(v: &Value) -> Option<MobileFailure> {
    if !v.is_object() {
        return None;
    }
    serde_json::from_value::<Failure>(v.clone()).ok().map(|f| MobileFailure::from_failure(&f))
}

/// → `MobileJob`(, `path` ). None
pub fn job(v: &Value) -> Option<MobileJob> {
    let id = v["id"].as_u64()?;
    let state = match v["state"].as_str()? {
        "queue" => MobileJobState::Queued,
        "run" => MobileJobState::Running,
        "pause" => MobileJobState::Paused,
        "done" => MobileJobState::Done,
        "failed" => MobileJobState::Failed,
        _ => return None,
    };
    let phase = s(v, "phase");
    let rec = &v["rec"];
 // `Job::recording` : , , 
    let recording = state == MobileJobState::Running && phase == "dl" && rec.is_object() && rec["until"].is_null() && !b(rec, "stopping");
    let fail = failure(&v["fail"]).or_else(|| {
        os(v, "err").map(|e| MobileFailure::from_failure(&Failure::new(errors::ErrorCode::Unknown, e.clone(), e)))
    });
    Some(MobileJob {
        id,
        title: s(v, "title"),
        untitled: b(v, "untitled"),
        src: s(v, "src"),
        url: s(v, "url"),
        plat: os(v, "plat"),
        engine: s(v, "eng"),
        format: s(v, "fmt"),
        duration: s(v, "dur"),
        thumb: os(v, "thumb"),
        audio_only: b(v, "audio"),
        state,
        phase,
        total_bytes: bytes(f(v, "size")),
        got_bytes: bytes(f(v, "got")),
        speed: bytes(f(v, "speed")),
        merge_percent: f(v, "merge"),
        choose: b(v, "choose"),
        entries: v["entries"].as_array().map(|a| a.iter().map(entry).collect()).unwrap_or_default(),
        playlist: playlist(&v["playlist"]),
        variants: v["vars"]
            .as_array()
            .map(|a| a.iter().map(|x| MobileVariant { resolution: s(x, "r"), label: s(x, "p"), mbps: f(x, "b"), bytes: bytes(f(x, "mb")) }).collect())
            .unwrap_or_default(),
        variant_index: ou32(v, "vIdx").unwrap_or(0),
        pick_until: oi(v, "pickUntil"),
        segments: v["segs"].as_array().map(|a| a.iter().map(|x| x.as_u64().unwrap_or(0).min(4) as u8).collect()).unwrap_or_default(),
        live: b(v, "live"),
        recording,
        record_since: rec["since"].as_i64(),
        record_max_secs: rec["max"].as_u64(),
        probe_at: oi(v, "probeAt"),
        done_at: oi(v, "doneAt"),
        retry_at: oi(v, "retryAt"),
        path: None,
        asset_id: oi(v, "assetId"),
        failure: fail,
    })
}

/// Which phone added the job
pub fn job_from(v: &Value) -> Option<String> {
    os(v, "from")
}

/// (`log`: `[, , ]`)
pub fn job_log(v: &Value) -> Vec<MobileLogLine> {
    v["log"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|l| {
                    let l = l.as_array()?;
                    Some(MobileLogLine { at: l.first()?.as_i64()?, text: l.get(1)?.as_str()?.to_string(), level: l.get(2).and_then(Value::as_str).unwrap_or_default().to_string() })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// (`path` , : `hasThumb`). `thumb` ()
pub fn asset(v: &Value, thumb: Option<String>) -> Option<MobileAsset> {
    Some(MobileAsset {
        id: v["id"].as_i64()?,
        kind: s(v, "type"),
        title: s(v, "title"),
        description: s(v, "desc"),
        url: s(v, "url"),
        page_url: s(v, "page"),
        site: i18n::dynamic(v["src"].as_str().unwrap_or_default()),
        uploader: s(v, "uploader"),
        path: String::new(),
        format: s(v, "fmt"),
        width: ou32(v, "width"),
        height: ou32(v, "height"),
        duration: v["durS"].as_f64(),
        bytes: v["bytes"].as_u64().unwrap_or(0),
        thumb,
        tags: v["tags"].as_array().map(|a| a.iter().filter_map(|t| t.as_str().map(str::to_string)).collect()).unwrap_or_default(),
        created_at: v["created_at"].as_i64().unwrap_or(0),
        parent_id: v["parent_id"].as_i64(),
        live: b(v, "live"),
        exists: v["exists"].as_bool().unwrap_or(true),
    })
}

/// →. (`src`), 
pub fn import_info(v: &Value, thumb: Option<String>) -> crate::ImportInfo {
    crate::ImportInfo {
        title: os(v, "title"),
        kind: os(v, "type"),
        description: s(v, "desc"),
        source_url: s(v, "url"),
        page_url: s(v, "page"),
        site: s(v, "src"),
        uploader: s(v, "uploader"),
        format: os(v, "fmt"),
        width: ou32(v, "width"),
        height: ou32(v, "height"),
        duration: v["durS"].as_f64(),
        tags: v["tags"].as_array().map(|a| a.iter().filter_map(|t| t.as_str().map(str::to_string)).collect()).unwrap_or_default(),
        thumb_path: thumb,
        live: b(v, "live"),
    }
}

/// (`ProbeInfo` )
pub fn probe(v: &Value) -> MobileProbe {
    MobileProbe {
        kind: s(v, "kind"),
        title: os(v, "title"),
        duration: v["duration"].as_f64(),
        thumbnail: os(v, "thumbnail"),
        site: os(v, "site"),
        width: ou32(v, "width"),
        height: ou32(v, "height"),
        qualities: v["qualities"]
            .as_array()
            .map(|a| a.iter().map(|q| MobileQuality { label: s(q, "label"), height: ou32(q, "height"), bytes: q["bytes"].as_u64() }).collect())
            .unwrap_or_default(),
        audio_bytes: v["audio"].as_u64(),
        size: v["size"].as_u64(),
        choose: b(v, "choose"),
        entries: v["entries"].as_array().map(|a| a.iter().map(entry).collect()).unwrap_or_default(),
        playlist: playlist(&v["playlist"]),
        is_live: b(v, "isLive"),
        resolved_url: None,
        media_urls: vec![],
    }
}

// ------------------------------------------------------------------ Errors

/// (, `unsupported_here` ). crates/nexusvl-mobile/REMOTE.md
pub mod code {
 /// ( Wi-Fi, NexusVL, "")
    pub const UNREACHABLE: &str = "unreachable";
    /// The connected one isn't the paired computer (or the computer regenerated its certificate): pair again
    pub const CERT_MISMATCH: &str = "cert_mismatch";
    /// 6-digit pairing: the confirmation code doesn't match (typed wrong, or someone impersonating the computer)
    pub const PAIR_MISMATCH: &str = "pair_mismatch";
 /// NexusVL 
    pub const BAD_LINK: &str = "bad_link";
    /// Revoked (or a wrong token): the token is already deleted, pair again
    pub const UNAUTHORIZED: &str = "unauthorized";
    /// The computer doesn't allow the phone to do this (outside the allow-list)
    pub const NOT_ALLOWED: &str = "not_allowed";
    pub const BAD_REQUEST: &str = "bad_request";
    pub const NOT_FOUND: &str = "not_found";
    pub const PAIR_EXPIRED: &str = "pair_expired";
    /// The QR code's pairing code is wrong
    pub const PAIR_WRONG: &str = "pair_wrong";
    pub const PAIR_VOID: &str = "pair_void";
    pub const PAIR_CLOSED: &str = "pair_closed";
    /// The file on the computer changed during resume
    pub const RANGE: &str = "range";
 /// (id , )
    pub const NO_DEVICE: &str = "no_device";
    /// The secure storage doesn't have this computer's token / can't write it
    pub const NEEDS_PAIRING: &str = "needs_pairing";
    /// No such “save to phone” / no such entry in the queue
    pub const NO_TASK: &str = "no_task";
 /// (, `raw` )
    pub const FAILED: &str = "remote_failed";
}

/// → (`errors::coded` , `types::to_mobile` ), 
pub fn coded(code: &str, message: String) -> MobileError {
    let mut e = crate::types::to_mobile(&errors::coded(code, message), "");
    let MobileError::Failed { detail } = &mut e;
    detail.action = match code {
        code::UNAUTHORIZED | code::CERT_MISMATCH | code::NEEDS_PAIRING => "pair",
        code::UNREACHABLE | code::FAILED => "retry",
        _ => "none",
    }
    .into();
    e
}

/// nexusvl-remote → `MobileError`. `fail` 
pub fn remote(e: &anyhow::Error) -> MobileError {
    let Some(r) = client::remote_error(e) else {
        let mut m = coded(code::FAILED, tr!("Something went wrong talking to the computer"));
        let MobileError::Failed { detail } = &mut m;
        detail.raw = format!("{e:#}");
        return m;
    };
    if let Some(f) = r.fail.as_ref().and_then(failure) {
        return MobileError::Failed { detail: f };
    }
    let mut m = from_remote(r);
    let MobileError::Failed { detail } = &mut m;
    detail.raw = r.message.clone();
    m
}

/// The error code (lowercase phone-side code), for branching on
pub fn code_of(e: &MobileError) -> &str {
    &e.detail().code
}

fn from_remote(r: &RemoteError) -> MobileError {
    let server_msg = || (!r.message.is_empty() && r.status != 0).then(|| r.message.clone());
    match r.code.as_str() {
        client::code::UNREACHABLE => coded(code::UNREACHABLE, tr!("Can’t reach the computer. Your phone and computer need to be on the same Wi-Fi, with NexusVL open on the computer")),
        client::code::CERT_MISMATCH => coded(code::CERT_MISMATCH, tr!("This isn’t the computer you paired with, or its certificate was regenerated. Pair again")),
        client::code::PAIR_MISMATCH => coded(code::PAIR_MISMATCH, tr!("That code is wrong. Check the 6 digits on the computer")),
        client::code::BAD_LINK => coded(code::BAD_LINK, tr!("This isn’t a NexusVL pairing QR code")),
        proto::code::UNAUTHORIZED => coded(code::UNAUTHORIZED, tr!("This phone was removed on the computer. Pair again")),
        proto::code::NOT_ALLOWED => coded(code::NOT_ALLOWED, tr!("The computer doesn’t let phones do this")),
        proto::code::NOT_FOUND => coded(code::NOT_FOUND, tr!("That download or item is no longer on the computer")),
        proto::code::PAIR_EXPIRED => coded(code::PAIR_EXPIRED, tr!("The pairing code has expired. Get a new one on the computer")),
        proto::code::PAIR_WRONG => coded(code::PAIR_WRONG, tr!("Wrong pairing code. {n} tries left", n = r.left.unwrap_or(0))),
        proto::code::PAIR_VOID => coded(code::PAIR_VOID, tr!("Too many wrong tries, so this pairing code no longer works. Get a new one on the computer")),
        proto::code::PAIR_CLOSED => coded(code::PAIR_CLOSED, tr!("The computer isn’t showing a pairing code. On the computer, open NexusVL › Settings › Phones and turn on “Let phones connect to this computer”")),
        proto::code::RANGE => coded(code::RANGE, tr!("The file changed on the computer. Save it again from the start")),
        // The wording generated on the computer (like an incomplete link) is already a sentence for people (in the computer's language), so use it as is
        proto::code::BAD_REQUEST => coded(code::BAD_REQUEST, server_msg().unwrap_or_else(|| tr!("The computer didn’t accept this request"))),
        _ => coded(code::FAILED, server_msg().unwrap_or_else(|| tr!("Something went wrong talking to the computer"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn job_json_roundtrip() {
        let v = json!({
            "id": 7, "title": "Sintel", "src": "example.com/a.mp4", "url": "https://example.com/a.mp4", "eng": "aria2", "fmt": "MP4", "dur": "0:52",
            "audio": false, "size": 4.5, "got": 1.25, "speed": 2.0, "state": "run", "phase": "dl", "pri": 0, "boost": false,
            "vars": [{"r": "1920×1080", "p": "1080p", "b": 5.0, "mb": 120.5}], "vIdx": 0, "merge": 0.0, "segs": [2, 1, 0],
 "from": "iPhone", "log": [[1700000000000i64, "From iPhone: https://example.com/a.mp4", ""]],
 "fail": {"code": "network", "message": "Network connection lost", "raw": "x", "action": "retry", "next": "...", "site": "Bilibili"}
        });
        let j = job(&v).unwrap();
        assert_eq!((j.id, j.state, j.total_bytes, j.got_bytes, j.speed), (7, MobileJobState::Running, 4_500_000, 1_250_000, 2_000_000));
        assert_eq!(j.variants[0].bytes, 120_500_000);
        assert_eq!(j.segments, vec![2, 1, 0]);
        assert!(j.path.is_none() && !j.recording);
        let f = j.failure.unwrap();
 assert_eq!((f.code.as_str(), f.action.as_str(), f.site.as_deref()), ("network", "retry", Some("Bilibili")));
        assert_eq!(job_from(&v).as_deref(), Some("iPhone"));
 assert_eq!(job_log(&v)[0].text, "From iPhone: https://example.com/a.mp4");
 assert!(job(&json!({"id": 1, "state": ""})).is_none());
        // Live recording: running, downloading, hasn't stopped
        let rec = json!({"id": 2, "state": "run", "phase": "dl", "rec": {"since": 5, "max": 600}});
        let j = job(&rec).unwrap();
        assert!(j.recording);
        assert_eq!((j.record_since, j.record_max_secs), (Some(5), Some(600)));
    }

    #[test]
    fn remote_errors_have_codes() {
        let e = anyhow::Error::new(RemoteError { status: 403, code: proto::code::PAIR_WRONG.into(), message: "wrong".into(), fail: None, left: Some(3) });
        let m = remote(&e);
        assert_eq!(code_of(&m), code::PAIR_WRONG);
        assert!(m.detail().message.contains('3'), "{}", m.detail().message);
        let e = anyhow::Error::new(RemoteError { status: 401, code: proto::code::UNAUTHORIZED.into(), message: "x".into(), fail: None, left: None });
        assert_eq!((code_of(&remote(&e)), remote(&e).detail().action.as_str()), (code::UNAUTHORIZED, "pair"));
 // fail: 
        let e = anyhow::Error::new(RemoteError { status: 400, code: proto::code::FAILED.into(), message: "x".into(), fail: Some(json!({"code": "need_login", "message": "Sign in required", "raw": ""})), left: None });
        assert_eq!(code_of(&remote(&e)), "need_login");
 assert_eq!(code_of(&remote(&anyhow::anyhow!("Other error"))), code::FAILED);
    }
}
