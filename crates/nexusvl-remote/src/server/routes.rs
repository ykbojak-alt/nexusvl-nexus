//!. 403 `NOT_ALLOWED`( fallback method_not_allowed_fallback). 
//! (`deny_unknown_fields`): , yt-dlp / ffmpeg ,. 
//!
//! : `GET /v1/info`, `POST /v1/pair`, `POST /v1/pair/start`, `POST /v1/pair/finish`
//! `Authorization: Bearer <>`:. 

use super::{now_ms, Remote, Session, Shared};
use crate::proto::{self, code, AddJob, LibQuery, PairReq, SpakeFinish, SpakeStart, SpakeStarted};
use axum::body::{Body, Bytes};
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Extension, Path, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use nexusvl_core::errors::{code_in, failure_in};
use nexusvl_core::model::{AddRequest, Event, Job, JobAction};
use nexusvl_core::tr;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncSeekExt};

type St = State<Remote>;

/// A phone whose token is already verified (put in the request by the middleware)
#[derive(Clone)]
struct Phone {
    id: String,
    name: String,
}

pub fn router(r: Remote) -> Router {
    let authed = Router::new()
        .route("/v1/me", get(me))
        .route("/v1/jobs", get(jobs).post(add))
        .route("/v1/jobs/{id}/action", post(action))
        .route("/v1/jobs/{id}/variant", post(variant))
        .route("/v1/jobs/{id}/entries", post(entries))
        .route("/v1/probe", post(probe))
        .route("/v1/library", get(library))
        .route("/v1/library/{id}", get(asset))
        .route("/v1/library/{id}/thumb", get(thumb))
        .route("/v1/library/{id}/file", get(file))
        .route("/v1/events", get(events))
        .route_layer(middleware::from_fn_with_state(r.clone(), auth));
    Router::new()
        .route("/v1/info", get(info))
        .route("/v1/pair", post(pair))
        .route("/v1/pair/start", post(pair_start))
        .route("/v1/pair/finish", post(pair_finish))
        .merge(authed)
        .fallback(not_allowed)
        .method_not_allowed_fallback(not_allowed)
        .with_state(r)
}

// ------------------------------------------------------------------ Responses

fn reply(status: StatusCode, code: &str, msg: String) -> Response {
    (status, Json(json!({"error": msg, "code": code}))).into_response()
}

async fn not_allowed() -> Response {
    reply(StatusCode::FORBIDDEN, code::NOT_ALLOWED, tr!("This can’t be done from a phone"))
}

fn bad(msg: String) -> Response {
    reply(StatusCode::BAD_REQUEST, code::BAD_REQUEST, msg)
}

fn not_found() -> Response {
    reply(StatusCode::NOT_FOUND, code::NOT_FOUND, tr!("Not found. It may have been deleted on the computer"))
}

/// →. `fail`(), 
fn fail(e: anyhow::Error) -> Response {
    let msg = e.to_string();
    if let Some(f) = failure_in(&e) {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": msg, "code": code::FAILED, "fail": f.to_json()}))).into_response();
    }
    let c = code_in(&e).unwrap_or(code::FAILED).to_string();
    let st = match c.as_str() {
        code::NOT_FOUND => StatusCode::NOT_FOUND,
        code::PAIR_EXPIRED | code::PAIR_VOID => StatusCode::GONE,
        code::PAIR_CLOSED => StatusCode::CONFLICT,
        _ => StatusCode::BAD_REQUEST,
    };
    reply(st, &c, msg)
}

/// Request body → struct. Extra fields and wrong types are all rejected
fn parse<T: DeserializeOwned>(b: &Bytes) -> Result<T, Response> {
    serde_json::from_slice(b).map_err(|e| {
 tracing::debug!(": {e}");
        bad(tr!("The request isn’t in the right format"))
    })
}

fn path_id(p: Result<Path<u64>, axum::extract::rejection::PathRejection>) -> Result<u64, Response> {
    p.map(|x| x.0).map_err(|_| not_found())
}

/// How a job looks to the phone: strips the computer's file paths, the live recording's intermediate directories, and the local cover file paths
pub(crate) fn job_json(j: &Job) -> Value {
    let mut v = serde_json::to_value(j).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        o.remove("path");
        if let Some(r) = o.get_mut("rec").and_then(Value::as_object_mut) {
            r.remove("raw");
            r.remove("out");
        }
        if o.get("thumb").and_then(Value::as_str).is_some_and(|t| !t.starts_with("http://") && !t.starts_with("https://")) {
            o.remove("thumb");
        }
    }
    v
}

/// : , ( `/v1/library/{id}/thumb` )
fn asset_json(a: &nexusvl_core::library::Asset) -> Value {
    let mut v = serde_json::to_value(a).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        o.remove("path");
        let has = a.thumb.as_ref().is_some_and(|p| p.exists());
        o.remove("thumb");
        o.insert("hasThumb".into(), json!(has));
    }
    v
}

// ------------------------------------------------------------------ Sign-in

async fn auth(State(r): St, mut req: Request, next: Next) -> Response {
    let token = req.headers().get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).map(str::trim).map(str::to_string);
    match token.and_then(|t| r.0.device_by_token(&t)) {
        Some(d) => {
            req.extensions_mut().insert(Phone { id: d.id, name: d.name });
            next.run(req).await
        }
        None => reply(StatusCode::UNAUTHORIZED, code::UNAUTHORIZED, tr!("This phone isn’t paired, or it was removed on the computer")),
    }
}

async fn info(State(r): St) -> Json<Value> {
    let s = &r.0;
    Json(json!({"app": "nexusvl", "v": proto::VERSION, "version": env!("CARGO_PKG_VERSION"), "name": s.opts.name}))
}

async fn me(State(r): St, Extension(p): Extension<Phone>) -> Json<Value> {
    Json(json!({"device": p.id, "name": p.name, "computer": r.0.opts.name, "version": env!("CARGO_PKG_VERSION")}))
}

// ------------------------------------------------------------------ Pairing

/// The currently valid round of pairing codes (errors when absent or expired)
fn live_pairing(s: &Shared) -> Result<(), Response> {
    let p = s.pairing.lock().unwrap();
    match p.as_ref() {
        None => Err(reply(StatusCode::CONFLICT, code::PAIR_CLOSED, tr!("The computer isn’t showing a pairing code. On the computer, open NexusVL › Settings › Phones"))),
        Some(x) if x.expires <= now_ms() => Err(reply(StatusCode::GONE, code::PAIR_EXPIRED, tr!("The pairing code has expired. Get a new one on the computer"))),
        Some(_) => Ok(()),
    }
}

/// QR pairing: issue the token once the one-time code matches
async fn pair(State(r): St, body: Bytes) -> Response {
    let req: PairReq = match parse(&body) {
        Ok(x) => x,
        Err(e) => return e,
    };
    let s = &r.0;
    if let Err(e) = live_pairing(s) {
        return e;
    }
    {
        let mut p = s.pairing.lock().unwrap();
        let x = p.as_mut().unwrap();
        if !proto::same(&x.qr, req.code.trim()) {
            x.qr_wrong += 1;
            // A 128-bit code can't be guessed; someone tried 20 times at random, so the whole round is voided and a new one is generated on the computer
            if x.qr_wrong >= 20 {
                *p = None;
                drop(p);
                s.changed();
            }
            return reply(StatusCode::FORBIDDEN, code::PAIR_WRONG, tr!("This QR code has been replaced. Scan the one the computer shows now"));
        }
    }
    match s.add_device(&req.phone) {
        Ok(x) => Json(x).into_response(),
        Err(e) => fail(e),
    }
}

/// 6 : SPAKE2 ,. ()
async fn pair_start(State(r): St, body: Bytes) -> Response {
    use spake2::{Ed25519Group, Identity, Password, Spake2};
    let req: SpakeStart = match parse(&body) {
        Ok(x) => x,
        Err(e) => return e,
    };
    let Some(msg_phone) = proto::unb64(&req.msg) else { return bad(tr!("The request isn’t in the right format")) };
    let s = &r.0;
    if let Err(e) = live_pairing(s) {
        return e;
    }
    let (gen, digits) = {
        let mut p = s.pairing.lock().unwrap();
        let x = p.as_mut().unwrap();
        if x.void || x.tries >= proto::PAIR_MAX_TRIES {
            x.void = true;
            return reply(StatusCode::GONE, code::PAIR_VOID, tr!("The code was entered wrong 5 times and no longer works. Get a new one on the computer"));
        }
        x.tries += 1;
        let gen = x.gen;
        let digits = x.digits.clone();
        drop(p);
        s.changed();
        (gen, digits)
    };
    let fp = match super::tls::fingerprint_of(&s.dir) {
        Ok(f) => f,
        Err(e) => return fail(e),
    };
    let (st, msg_desktop) = Spake2::<Ed25519Group>::start_b(&Password::new(digits.as_bytes()), &Identity::new(proto::SPAKE_ID_PHONE), &Identity::new(proto::SPAKE_ID_DESKTOP));
    let key = match st.finish(&msg_phone) {
        Ok(k) => k,
        Err(_) => return bad(tr!("The request isn’t in the right format")),
    };
    let confirm = proto::spake_confirm(&key, b"desktop", &fp, &msg_phone, &msg_desktop);
    let session = proto::random_b64(16);
    {
        let mut ss = s.sessions.lock().unwrap();
        let now = now_ms();
        ss.retain(|_, v| v.until > now);
        ss.insert(session.clone(), Session { gen, key, msg_phone, msg_desktop: msg_desktop.clone(), until: now + 60_000 });
    }
    Json(SpakeStarted { session, msg: proto::b64(&msg_desktop), confirm: proto::b64(&confirm), name: s.opts.name.clone() }).into_response()
}

/// 6-digit pairing step two: issue the token once the phone's confirmation code matches (the phone knows the 6 digits and saw this certificate)
async fn pair_finish(State(r): St, body: Bytes) -> Response {
    let req: SpakeFinish = match parse(&body) {
        Ok(x) => x,
        Err(e) => return e,
    };
    let s = &r.0;
    let Some(ss) = s.sessions.lock().unwrap().remove(&req.session) else {
        return reply(StatusCode::GONE, code::PAIR_EXPIRED, tr!("The pairing code has expired. Get a new one on the computer"));
    };
    if ss.until <= now_ms() {
        return reply(StatusCode::GONE, code::PAIR_EXPIRED, tr!("The pairing code has expired. Get a new one on the computer"));
    }
    if let Err(e) = live_pairing(s) {
        return e;
    }
    let fp = match super::tls::fingerprint_of(&s.dir) {
        Ok(f) => f,
        Err(e) => return fail(e),
    };
    let ok = proto::unb64(&req.confirm).is_some_and(|c| proto::spake_check(&ss.key, b"phone", &fp, &ss.msg_phone, &ss.msg_desktop, &c));
    {
        let mut p = s.pairing.lock().unwrap();
        let x = p.as_mut().unwrap();
        if x.gen != ss.gen {
            return reply(StatusCode::GONE, code::PAIR_EXPIRED, tr!("The pairing code has expired. Get a new one on the computer"));
        }
        if !ok {
            let left = proto::PAIR_MAX_TRIES.saturating_sub(x.tries);
            if left == 0 {
                x.void = true;
                drop(p);
                s.changed();
                return reply(StatusCode::GONE, code::PAIR_VOID, tr!("The code was entered wrong 5 times and no longer works. Get a new one on the computer"));
            }
            return (StatusCode::FORBIDDEN, Json(json!({"error": tr!("That code is wrong. Check the 6 digits on the computer"), "code": code::PAIR_WRONG, "left": left}))).into_response();
        }
    }
    match s.add_device(&req.phone) {
        Ok(x) => Json(x).into_response(),
        Err(e) => fail(e),
    }
}

// ------------------------------------------------------------------ Jobs

async fn jobs(State(r): St) -> Json<Value> {
    Json(Value::Array(r.0.core.jobs().iter().map(job_json).collect()))
}

/// : , , , ,. `remote:<>`, " iPhone"
async fn add(State(r): St, Extension(p): Extension<Phone>, body: Bytes) -> Response {
    let a: AddJob = match parse(&body) {
        Ok(x) => x,
        Err(e) => return e,
    };
    let url = a.url.trim();
    let ok = url.len() <= 4096 && url::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https"));
    if !ok {
        return bad(tr!("The link looks incomplete. Check that you copied the https:// at the start"));
    }
    let req = AddRequest {
        url: url.to_string(),
        quality: a.quality,
        format: a.format,
        audio_only: a.audio_only,
        preset: a.preset,
        origin: Some(format!("remote:{}", p.name)),
        ..Default::default()
    };
    match r.0.core.add(req) {
        Ok(j) => Json(job_json(&j)).into_response(),
        Err(e) => fail(e),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ActBody {
    action: JobAction,
}

async fn action(State(r): St, id: Result<Path<u64>, axum::extract::rejection::PathRejection>, body: Bytes) -> Response {
    let id = match path_id(id) {
        Ok(x) => x,
        Err(e) => return e,
    };
    let b: ActBody = match parse(&body) {
        Ok(x) => x,
        Err(e) => return e,
    };
    if r.0.core.job(id).is_none() {
        return not_found();
    }
    match r.0.core.act(id, b.action) {
        Ok(()) => Json(json!({"ok": true})).into_response(),
        Err(e) => fail(e),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VariantBody {
    index: usize,
}

/// M3U8 (). action `pickgo`
async fn variant(State(r): St, id: Result<Path<u64>, axum::extract::rejection::PathRejection>, body: Bytes) -> Response {
    let id = match path_id(id) {
        Ok(x) => x,
        Err(e) => return e,
    };
    let b: VariantBody = match parse(&body) {
        Ok(x) => x,
        Err(e) => return e,
    };
    if r.0.core.job(id).is_none() {
        return not_found();
    }
    match r.0.core.set_variant(id, b.index) {
        Ok(()) => Json(json!({"ok": true})).into_response(),
        Err(e) => fail(e),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EntriesBody {
    ids: Vec<String>,
}

/// , : (`["all"]` = )
async fn entries(State(r): St, id: Result<Path<u64>, axum::extract::rejection::PathRejection>, body: Bytes) -> Response {
    let id = match path_id(id) {
        Ok(x) => x,
        Err(e) => return e,
    };
    let b: EntriesBody = match parse(&body) {
        Ok(x) => x,
        Err(e) => return e,
    };
    if r.0.core.job(id).is_none() {
        return not_found();
    }
    match r.0.core.choose(id, &b.ids) {
        Ok(js) => Json(Value::Array(js.iter().map(job_json).collect())).into_response(),
        Err(e) => fail(e),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProbeBody {
    url: String,
}

/// Read video info (title, duration, thumbnail, each quality's size). Sends no sign-in state at all
async fn probe(State(r): St, body: Bytes) -> Response {
    let b: ProbeBody = match parse(&body) {
        Ok(x) => x,
        Err(e) => return e,
    };
    let url = b.url.trim().to_string();
    if !url::Url::parse(&url).is_ok_and(|u| matches!(u.scheme(), "http" | "https")) {
        return bad(tr!("The link looks incomplete. Check that you copied the https:// at the start"));
    }
    let core = &r.0.core;
    let (tools, http) = (core.toolbox(), core.http());
    match nexusvl_core::probe::probe(&tools, &http, &url, &Default::default()).await {
        Ok(p) => Json(p).into_response(),
        Err(e) => fail(e),
    }
}

// ------------------------------------------------------------------ Library

async fn library(State(r): St, q: Result<Query<LibQuery>, axum::extract::rejection::QueryRejection>) -> Response {
    let Ok(Query(q)) = q else { return bad(tr!("The request isn’t in the right format")) };
    let query = nexusvl_core::library::Query {
        q: q.q,
        kind: q.kind,
        site: q.site,
        format: q.format,
        days: q.days,
        since: None,
        tags: q.tag.into_iter().collect(),
        // Filter by category isn't in the protocol yet (the phone doesn't have it), so add it when the phone does categories
        cat: None,
        category: None,
        limit: Some(q.limit.unwrap_or(60).clamp(1, 200)),
        offset: q.offset,
    };
    match r.0.core.lib.query(&query) {
        Ok((items, total)) => Json(json!({"items": items.iter().map(asset_json).collect::<Vec<_>>(), "total": total})).into_response(),
        Err(e) => fail(e),
    }
}

fn get_asset(r: &Remote, id: Result<Path<u64>, axum::extract::rejection::PathRejection>) -> Result<nexusvl_core::library::Asset, Response> {
    let id = path_id(id)?;
    match r.0.core.lib.get(id as i64) {
        Ok(Some(a)) => Ok(a),
        Ok(None) => Err(not_found()),
        Err(e) => Err(fail(e)),
    }
}

async fn asset(State(r): St, id: Result<Path<u64>, axum::extract::rejection::PathRejection>) -> Response {
    match get_asset(&r, id) {
        Ok(a) => Json(asset_json(&a)).into_response(),
        Err(e) => e,
    }
}

async fn thumb(State(r): St, id: Result<Path<u64>, axum::extract::rejection::PathRejection>, h: HeaderMap) -> Response {
    let a = match get_asset(&r, id) {
        Ok(a) => a,
        Err(e) => return e,
    };
    match a.thumb {
        Some(p) if p.is_file() => send_file(&p, &h, false).await,
        _ => not_found(),
    }
}

///. `Range: bytes=a-b`() `If-Range`
async fn file(State(r): St, id: Result<Path<u64>, axum::extract::rejection::PathRejection>, h: HeaderMap) -> Response {
    let a = match get_asset(&r, id) {
        Ok(a) => a,
        Err(e) => return e,
    };
    if !a.path.is_file() {
        return not_found();
    }
    send_file(&a.path, &h, true).await
}

fn mime_of(p: &std::path::Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("mp4" | "m4v") => "video/mp4",
        Some("mov") => "video/quicktime",
        Some("webm") => "video/webm",
        Some("mkv") => "video/x-matroska",
        Some("mp3") => "audio/mpeg",
        Some("m4a" | "aac") => "audio/mp4",
        Some("flac") => "audio/flac",
        Some("wav") => "audio/wav",
        Some("ogg" | "opus") => "audio/ogg",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("srt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// `Range: bytes=a-b` / `bytes=a-` / `bytes=-n` → [, ](). ; , Range
pub(crate) fn parse_range(v: &str, len: u64) -> Option<Result<(u64, u64), ()>> {
    let spec = v.trim().strip_prefix("bytes=")?;
    if spec.contains(',') {
        return None;
    }
    let (a, b) = spec.split_once('-')?;
    let (a, b) = (a.trim(), b.trim());
    let r = if a.is_empty() {
        let n: u64 = b.parse().ok()?;
        if n == 0 {
            return Some(Err(()));
        }
        (len.saturating_sub(n), len.checked_sub(1)?)
    } else {
        let s: u64 = a.parse().ok()?;
        let e: u64 = if b.is_empty() { len.saturating_sub(1) } else { b.parse::<u64>().ok()?.min(len.saturating_sub(1)) };
        (s, e)
    };
    if len == 0 || r.0 >= len || r.0 > r.1 {
        return Some(Err(()));
    }
    Some(Ok(r))
}

/// ETag: + (, )
fn etag_of(m: &std::fs::Metadata) -> String {
    let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis()).unwrap_or(0);
    format!("\"{:x}-{:x}\"", m.len(), t)
}

/// Content-Disposition(RFC 5987: UTF-8 )
fn disposition(p: &std::path::Path) -> String {
    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let enc: String = name
        .bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect();
    format!("attachment; filename*=UTF-8''{enc}")
}

async fn send_file(p: &std::path::Path, h: &HeaderMap, attach: bool) -> Response {
    let Ok(mut f) = tokio::fs::File::open(p).await else { return not_found() };
    let Ok(meta) = f.metadata().await else { return not_found() };
    let len = meta.len();
    let etag = etag_of(&meta);
 // If-Range (): 
    let if_range_ok = h.get(header::IF_RANGE).and_then(|v| v.to_str().ok()).is_none_or(|v| v == etag);
    let range = h.get(header::RANGE).and_then(|v| v.to_str().ok()).filter(|_| if_range_ok).and_then(|v| parse_range(v, len));
    let mut res = Response::builder()
        .header(header::CONTENT_TYPE, mime_of(p))
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::ETAG, etag);
    if attach {
        if let Ok(v) = HeaderValue::from_str(&disposition(p)) {
            res = res.header(header::CONTENT_DISPOSITION, v);
        }
    }
    let (status, start, n) = match range {
        None => (StatusCode::OK, 0, len),
        Some(Err(())) => {
            return (StatusCode::RANGE_NOT_SATISFIABLE, [(header::CONTENT_RANGE, format!("bytes */{len}"))], Json(json!({"error": tr!("The requested range is beyond the end of the file"), "code": code::RANGE}))).into_response();
        }
        Some(Ok((a, b))) => {
            res = res.header(header::CONTENT_RANGE, format!("bytes {a}-{b}/{len}"));
            (StatusCode::PARTIAL_CONTENT, a, b - a + 1)
        }
    };
    if start > 0 && f.seek(std::io::SeekFrom::Start(start)).await.is_err() {
        return not_found();
    }
    let body = Body::from_stream(tokio_util::io::ReaderStream::with_capacity(f.take(n), 256 * 1024));
    res.status(status).header(header::CONTENT_LENGTH, n).body(body).unwrap_or_else(|_| not_found())
}

// ------------------------------------------------------------------ Real-time events

/// : (`job`, `job_removed`, `finished`)(`library`), , AI , 
pub(crate) fn event_json(e: &Event) -> Option<Value> {
    match e {
        Event::Job { job } => Some(json!({"type": "job", "job": job_json(job)})),
        Event::JobRemoved { id } => Some(json!({"type": "job_removed", "id": id})),
        Event::Finished { id, title, asset_id, .. } => Some(json!({"type": "finished", "id": id, "title": title, "asset_id": asset_id})),
        Event::Library => Some(json!({"type": "library"})),
        _ => None,
    }
}

async fn events(State(r): St, Extension(p): Extension<Phone>, ws: WebSocketUpgrade) -> Response {
    ws.on_upgrade(move |sock| ws_loop(sock, r.0.clone(), p))
}

fn text(v: &Value) -> Message {
    Message::Text(v.to_string().into())
}

fn close(code: u16, why: &str) -> Message {
    Message::Close(Some(CloseFrame { code, reason: why.to_string().into() }))
}

/// : (`{"type":"jobs","jobs":[...]}`, ),. 
/// A snapshot is also sent when pushes are too slow and fall behind. 4001 / 4002 close it when this phone is revoked or the service is shut down
async fn ws_loop(mut ws: WebSocket, s: Arc<Shared>, p: Phone) {
    let Some(cancel) = s.cancel_token() else { return };
    let mut rx = s.core.subscribe();
    let mut rev = s.revoked.subscribe();
    s.set_online(&p.id, 1);
    let snap = |s: &Shared| json!({"type": "jobs", "jobs": s.core.jobs().iter().map(job_json).collect::<Vec<_>>()});
    let mut ok = ws.send(text(&snap(&s))).await.is_ok();
    let mut ping = tokio::time::interval(Duration::from_secs(20));
    ping.tick().await;
    while ok {
        tokio::select! {
            _ = cancel.cancelled() => {
                let _ = ws.send(close(proto::CLOSE_STOPPED, "stopped")).await;
                break;
            }
            c = rev.changed() => {
                if c.is_err() || !s.has_device(&p.id) {
                    let _ = ws.send(close(proto::CLOSE_REVOKED, "revoked")).await;
                    break;
                }
            }
            ev = rx.recv() => match ev {
                Ok(e) => {
                    if let Some(v) = event_json(&e) {
                        ok = ws.send(text(&v)).await.is_ok();
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => ok = ws.send(text(&snap(&s))).await.is_ok(),
                Err(_) => break,
            },
            m = ws.recv() => match m {
                None | Some(Err(_)) | Some(Ok(Message::Close(_))) => break,
                _ => {}
            },
            _ = ping.tick() => ok = ws.send(Message::Ping(Bytes::new())).await.is_ok(),
        }
    }
    s.set_online(&p.id, -1);
}
