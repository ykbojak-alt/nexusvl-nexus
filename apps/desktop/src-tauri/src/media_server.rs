//! The small local service used to play video and audio directly from the library on Linux (started on Linux only).
//!
//! WebKitGTK's media playback (GStreamer) cannot read the URLs handed out by Tauri's asset protocol: through the asset protocol the same file always yields "FormatError" and
//! won't play, even with every decoder installed (verified 2026-11-25 with both the deb and AppImage on Devin's Ubuntu 22.04 / WebKitGTK 2.50);
//! but it can play an ordinary http URL. So on Linux the `<video>` and `<audio>` URLs are provided by this service instead:
//!
//! - It listens only on a random 127.0.0.1 port; the URL carries a token generated randomly on each startup that other programs cannot guess;
//! - It only serves files the page has asked for: the `media_src` command first checks the file is within the asset protocol's allowed scope (the same rules as `<img>`, see asset_scope.rs),
//!   then registers a random id; the URL is `http://127.0.0.1:<port>/<token>/<id>`, and any path other than an id returns 404;
//! - It supports Range (needed for seeking and for reading the index at the end of an MP4), serving one segment at a time; multi-range is not supported.
//!
//! macOS and Windows keep using the asset protocol (`fileSrc`) and do not start this service.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::{Path as AxPath, State};
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use tauri::Manager;

#[derive(Clone)]
pub struct MediaServer {
    port: u16,
    token: String,
    files: Arc<Mutex<HashMap<String, PathBuf>>>,
}

fn random_hex(bytes: usize) -> String {
    use rand::RngCore;
    let mut b = vec![0u8; bytes];
    rand::rng().fill_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

impl MediaServer {
    /// Start the service on Tauri's runtime and register it in the app's state
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn start(app: &tauri::AppHandle) {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            match tokio::net::TcpListener::bind(("127.0.0.1", 0)).await {
                Ok(l) => {
                    let Ok(addr) = l.local_addr() else { return };
                    let s = MediaServer { port: addr.port(), token: random_hex(16), files: Default::default() };
                    let router = Router::new().route("/{token}/{id}", get(serve)).with_state(s.clone());
                    app.manage(s);
                    tracing::info!("Local playback service listening on 127.0.0.1:{}", addr.port());
                    if let Err(e) = axum::serve(l, router).await {
                        tracing::warn!("Local playback service stopped: {e}");
                    }
                }
                Err(e) => tracing::warn!("Local playback service failed to start: {e}"),
            }
        });
    }

    /// Register an id for a file and return the URL. Asking again for the same file returns the same id
    fn url_for(&self, p: &Path) -> String {
        let mut files = self.files.lock().unwrap();
        let id = match files.iter().find(|(_, v)| v.as_path() == p) {
            Some((k, _)) => k.clone(),
            None => {
                let k = random_hex(12);
                files.insert(k.clone(), p.to_path_buf());
                k
            }
        };
        format!("http://127.0.0.1:{}/{}/{}", self.port, self.token, id)
    }
}

/// The page wants to play a local file: return a playable URL. Outside Linux this service does not exist and the page will not call it
#[tauri::command]
pub fn media_src(app: tauri::AppHandle, path: PathBuf) -> Result<String, String> {
    let s = app.try_state::<MediaServer>().ok_or_else(|| "media server not running".to_string())?;
    // The same allow rules as the asset protocol: only give out files the page could already read with <img>
    if !path.is_absolute() || !path.is_file() || !app.asset_protocol_scope().is_allowed(&path) {
        return Err("not allowed".into());
    }
    Ok(s.url_for(&path))
}

/// Content-Type by extension (GStreamer inspects the content itself; giving it right here is more reliable)
fn mime(p: &Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("mp4" | "m4v") => "video/mp4",
        Some("mov") => "video/quicktime",
        Some("webm") => "video/webm",
        Some("mkv") => "video/x-matroska",
        Some("ts") => "video/mp2t",
        Some("ogv") => "video/ogg",
        Some("mp3") => "audio/mpeg",
        Some("m4a") => "audio/mp4",
        Some("aac") => "audio/aac",
        Some("wav") => "audio/wav",
        Some("flac") => "audio/flac",
        Some("ogg" | "oga") => "audio/ogg",
        Some("opus") => "audio/opus",
        _ => "application/octet-stream",
    }
}

/// Parse `Range: bytes=...` into [start, end] (both ends inclusive). No Range gives Ok(None); a format we don't recognise or a range past the file size gives Err (respond 416).
/// Multi-range (comma separated) keeps only the first segment: players only ever ask for one
fn parse_range(h: Option<&str>, len: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(h) = h else { return Ok(None) };
    let spec = h.trim().strip_prefix("bytes=").ok_or(())?.split(',').next().unwrap_or("").trim();
    let (a, b) = spec.split_once('-').ok_or(())?;
    let (a, b) = (a.trim(), b.trim());
    if len == 0 {
        return Err(());
    }
    let r = if a.is_empty() {
        // The last n bytes
        let n: u64 = b.parse().map_err(|_| ())?;
        if n == 0 {
            return Err(());
        }
        (len.saturating_sub(n), len - 1)
    } else {
        let start: u64 = a.parse().map_err(|_| ())?;
        let end = if b.is_empty() { len - 1 } else { b.parse::<u64>().map_err(|_| ())?.min(len - 1) };
        if start > end || start >= len {
            return Err(());
        }
        (start, end)
    };
    Ok(Some(r))
}

/// Compare tokens so the comparison does not run faster when the first few bytes match
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

async fn serve(State(s): State<MediaServer>, AxPath((token, id)): AxPath<(String, String)>, method: Method, h: HeaderMap) -> Response {
    let status = |c: StatusCode| Response::builder().status(c).body(Body::empty()).unwrap();
    if !same(&token, &s.token) {
        return status(StatusCode::NOT_FOUND);
    }
    let Some(path) = s.files.lock().unwrap().get(&id).cloned() else { return status(StatusCode::NOT_FOUND) };
    let Ok(mut f) = tokio::fs::File::open(&path).await else { return status(StatusCode::NOT_FOUND) };
    let Ok(len) = f.metadata().await.map(|m| m.len()) else { return status(StatusCode::NOT_FOUND) };
    let range = match parse_range(h.get(header::RANGE).and_then(|v| v.to_str().ok()), len) {
        Ok(r) => r,
        Err(()) => {
            return Response::builder().status(StatusCode::RANGE_NOT_SATISFIABLE).header(header::CONTENT_RANGE, format!("bytes */{len}")).body(Body::empty()).unwrap();
        }
    };
    let (start, end) = range.unwrap_or((0, len.saturating_sub(1)));
    let count = if len == 0 { 0 } else { end - start + 1 };
    let mut r = Response::builder()
        .status(if range.is_some() { StatusCode::PARTIAL_CONTENT } else { StatusCode::OK })
        .header(header::CONTENT_TYPE, mime(&path))
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, count)
        .header(header::CACHE_CONTROL, "no-store");
    if range.is_some() {
        r = r.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}"));
    }
    if method == Method::HEAD || count == 0 {
        return r.body(Body::empty()).unwrap();
    }
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    if f.seek(std::io::SeekFrom::Start(start)).await.is_err() {
        return status(StatusCode::INTERNAL_SERVER_ERROR);
    }
    r.body(Body::from_stream(tokio_util::io::ReaderStream::new(f.take(count)))).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        assert_eq!(parse_range(None, 100), Ok(None));
        assert_eq!(parse_range(Some("bytes=0-"), 100), Ok(Some((0, 99))));
        assert_eq!(parse_range(Some("bytes=10-19"), 100), Ok(Some((10, 19))));
        assert_eq!(parse_range(Some("bytes=90-200"), 100), Ok(Some((90, 99))));
        assert_eq!(parse_range(Some("bytes=-10"), 100), Ok(Some((90, 99))));
        assert_eq!(parse_range(Some("bytes=-500"), 100), Ok(Some((0, 99))));
        assert_eq!(parse_range(Some("bytes=0-1, 5-6"), 100), Ok(Some((0, 1))));
        assert_eq!(parse_range(Some("bytes=100-"), 100), Err(()));
        assert_eq!(parse_range(Some("bytes=5-1"), 100), Err(()));
        assert_eq!(parse_range(Some("items=0-1"), 100), Err(()));
        assert_eq!(parse_range(Some("bytes=-0"), 100), Err(()));
        assert_eq!(parse_range(Some("bytes=0-"), 0), Err(()));
    }

    #[test]
    fn token_compare() {
        assert!(same("abc", "abc"));
        assert!(!same("abc", "abd") && !same("abc", "ab"));
    }

    /// Start a real service: whole body, Range, HEAD, wrong token, wrong id
    #[tokio::test]
    async fn serves_ranges() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("a.mp4");
        std::fs::write(&f, (0u8..=99).collect::<Vec<_>>()).unwrap();
        let s = MediaServer { port: 0, token: "t0k".into(), files: Default::default() };
        let l = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = l.local_addr().unwrap().port();
        let s = MediaServer { port, ..s };
        let url = s.url_for(&f);
        assert_eq!(url, s.url_for(&f), "the same file gets the same id");
        let router = Router::new().route("/{token}/{id}", get(serve)).with_state(s.clone());
        tokio::spawn(async move { axum::serve(l, router).await });
        let c = reqwest::Client::new();
        let r = c.get(&url).send().await.unwrap();
        assert_eq!(r.status(), 200);
        assert_eq!(r.headers()["content-type"], "video/mp4");
        assert_eq!(r.bytes().await.unwrap().len(), 100);
        let r = c.get(&url).header("Range", "bytes=10-19").send().await.unwrap();
        assert_eq!(r.status(), 206);
        assert_eq!(r.headers()["content-range"], "bytes 10-19/100");
        assert_eq!(r.bytes().await.unwrap().to_vec(), (10u8..=19).collect::<Vec<_>>());
        let r = c.head(&url).send().await.unwrap();
        assert_eq!((r.status().as_u16(), r.headers()["content-length"].to_str().unwrap()), (200, "100"));
        let r = c.get(&url).header("Range", "bytes=200-").send().await.unwrap();
        assert_eq!(r.status(), 416);
        let bad = url.replace("/t0k/", "/t0x/");
        assert_eq!(c.get(&bad).send().await.unwrap().status(), 404);
        assert_eq!(c.get(format!("http://127.0.0.1:{port}/t0k/nope")).send().await.unwrap().status(), 404);
    }
}
