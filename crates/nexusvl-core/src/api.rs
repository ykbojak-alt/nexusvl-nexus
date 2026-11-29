//! Local control interface: while the desktop app runs it serves HTTP on a random 127.0.0.1 port,
//! with the address and a one-time token written into `<data>/control.json` (readable only by the current user).
//! The `nexusvl` command line, MCP processes and the browser extension's Native Messaging host all hand requests to the desktop app through it.

use crate::model::{AddRequest, JobAction};
use crate::queue::Core;
use crate::sniff::Sniffed;
use anyhow::{anyhow, Result};
use axum::extract::{Path as AxPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ControlInfo {
    pub port: u16,
    pub token: String,
    pub pid: u32,
}

/// Where to go when the extension or command line asks for the window to be brought to the front.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FocusTarget {
    /// downloads / library / agent / extension
    pub page: Option<String>,
    /// Select this item in the library
    pub asset: Option<i64>,
    /// Select this job on the Downloads page (the extension's “View in NexusVL” for a job not yet finished)
    pub job: Option<u64>,
    /// The Downloads page, with the paste-link box opened
    pub paste: bool,
    /// Reveal the file this background task produced in Finder (the file manager) (the extension's “Show in Finder” for downloaded subtitles).
    /// The extension can only name the task, not pass a path: the path is filled in by `reveal` below, from the task's result, in this local interface
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<u64>,
    /// The file to select in the file manager (filled in only by this local interface from `task`, never read from the request)
    #[serde(skip)]
    pub reveal: Option<std::path::PathBuf>,
}

impl FocusTarget {
    /// The interface route the window should go to (a single-page app; the part after `#` in `#/library?asset=5`); None means just bring the window forward without changing the page.
    pub fn href(&self) -> Option<String> {
        if let Some(id) = self.asset {
            return Some(format!("/library?asset={id}"));
        }
        if let Some(id) = self.job {
            return Some(format!("/downloads?t={id}"));
        }
        if self.paste {
            return Some("/downloads?paste".into());
        }
        match self.page.as_deref() {
            Some(p @ ("downloads" | "library" | "agent" | "extension")) => Some(format!("/{p}")),
            _ => None,
        }
    }
}

pub type OnFocus = std::sync::Arc<dyn Fn(FocusTarget) + Send + Sync>;

#[derive(Clone)]
struct AppState {
    core: Core,
    token: String,
    /// Extra events the desktop app wants to know about (e.g. the extension asking to open the window)
    on_focus: OnFocus,
}

struct ApiError(anyhow::Error);
impl IntoResponse for ApiError {
    /// `{"error": one sentence}`; a classified failure also carries `fail` (error code, original text…), from which the client restores it, so MCP and the extension get the error code.
    fn into_response(self) -> Response {
        let mut v = json!({"error": self.0.to_string()});
        if let Some(f) = crate::errors::failure_in(&self.0) {
            v["fail"] = f.to_json();
        }
        if let Some(c) = crate::errors::code_in(&self.0) {
            v["code"] = json!(c);
        }
        (StatusCode::BAD_REQUEST, Json(v)).into_response()
    }
}

/// A failure response → error. With `fail` it's restored into a `Failure` (into `Tagged` when it has an uppercase code), so the error code isn't lost in forwarding.
fn api_error(v: &Value) -> anyhow::Error {
    let msg = v["error"].as_str().map(str::to_string).unwrap_or_else(|| crate::tr!("Request failed"));
    match serde_json::from_value::<crate::errors::Failure>(v["fail"].clone()) {
        Ok(failure) => {
            let (tag, _) = crate::agent::split_error(&msg);
            if tag == "FAILED" {
                anyhow::Error::new(failure)
            } else {
                anyhow::Error::new(crate::errors::Tagged { tag, failure })
            }
        }
        // Ones with a fixed code (NOT_RECORDING…) are restored into Coded, so the code survives when the extension host forwards it
        Err(_) => match v["code"].as_str() {
            Some(c) => crate::errors::coded(c, msg),
            None => anyhow!("{msg}"),
        },
    }
}
impl<E: Into<anyhow::Error>> From<E> for ApiError {
    fn from(e: E) -> Self {
        ApiError(e.into())
    }
}

fn authed(s: &AppState, h: &HeaderMap) -> Result<(), StatusCode> {
    let ok = h.get("authorization").and_then(|v| v.to_str().ok()).map(|v| v == format!("Bearer {}", s.token)).unwrap_or(false);
    if ok { Ok(()) } else { Err(StatusCode::UNAUTHORIZED) }
}

#[derive(Deserialize)]
struct CallBody {
    client: String,
    tool: String,
    #[serde(default)]
    args: Value,
}

async fn ping(State(s): State<AppState>, h: HeaderMap) -> Result<Json<Value>, StatusCode> {
    authed(&s, &h)?;
    Ok(Json(json!({"app": "nexusvl", "version": env!("CARGO_PKG_VERSION"), "pid": std::process::id()})))
}

async fn call(State(s): State<AppState>, h: HeaderMap, Json(b): Json<CallBody>) -> Result<Json<Value>, Response> {
    authed(&s, &h).map_err(IntoResponse::into_response)?;
    crate::agent::call(&s.core, &b.client, &b.tool, b.args).await.map(Json).map_err(|e| ApiError(e).into_response())
}

async fn add(State(s): State<AppState>, h: HeaderMap, Json(mut r): Json<AddRequest>) -> Result<Json<Value>, Response> {
    authed(&s, &h).map_err(IntoResponse::into_response)?;
    r.origin.get_or_insert_with(|| "api".into());
    let j = s.core.add(r).map_err(|e| ApiError(e).into_response())?;
    Ok(Json(serde_json::to_value(j).unwrap()))
}

async fn jobs(State(s): State<AppState>, h: HeaderMap) -> Result<Json<Value>, StatusCode> {
    authed(&s, &h)?;
    Ok(Json(serde_json::to_value(s.core.jobs()).unwrap()))
}

async fn job_wait(State(s): State<AppState>, h: HeaderMap, AxPath(id): AxPath<u64>) -> Result<Json<Value>, Response> {
    authed(&s, &h).map_err(IntoResponse::into_response)?;
    let j = s.core.wait(id).await.map_err(|e| ApiError(e).into_response())?;
    Ok(Json(serde_json::to_value(j).unwrap()))
}

async fn sniffed(State(s): State<AppState>, h: HeaderMap, Json(v): Json<Sniffed>) -> Result<Json<Value>, StatusCode> {
    authed(&s, &h)?;
    s.core.push_sniffed(v);
    Ok(Json(json!({"ok": true})))
}

async fn share(State(s): State<AppState>, h: HeaderMap, Json(mut o): Json<crate::share::ShareOpts>) -> Result<Json<Value>, StatusCode> {
    authed(&s, &h)?;
    o.copy = true;
    let core = s.core.clone();
    let title = o.page_title.clone().unwrap_or_else(|| o.url.clone().unwrap_or_default());
    let id = core.new_task_id();
    tokio::spawn(async move {
        let c2 = core.clone();
        let _ = core
            .run_task_as(id, "share", title, None, |rep| async move {
                let b = crate::share::share(&c2, o, |p, _| rep.pct(p.min(0.99))).await?;
                let mut v = serde_json::to_value(&b)?;
                // Key frame thumbnails on the extension card
                v["thumbs"] = json!(crate::share::frame_thumbs(&c2.toolbox(), &b.frames).await);
                if let Ok(Some(a)) = c2.lib.get(b.asset_id) {
                    v["title"] = json!(a.title);
                    v["site"] = json!(a.src);
                    v["dur"] = json!(a.dur);
                }
                Ok(v)
            })
            .await;
    });
    Ok(Json(json!({"accepted": true, "task": id})))
}

async fn task_cancel(State(s): State<AppState>, h: HeaderMap, AxPath(id): AxPath<u64>) -> Result<Json<Value>, StatusCode> {
    authed(&s, &h)?;
    Ok(Json(json!({"ok": s.core.cancel_task(id)})))
}

/// “Copy again”: put the text and key frames back on the clipboard
async fn task_copy(State(s): State<AppState>, h: HeaderMap, AxPath(id): AxPath<u64>) -> Result<Json<Value>, Response> {
    authed(&s, &h).map_err(IntoResponse::into_response)?;
    let t = s.core.task(id).ok_or_else(|| ApiError(anyhow!(crate::tr!("The prepared material can't be found anymore"))).into_response())?;
    let r = t.result.ok_or_else(|| ApiError(anyhow!(crate::tr!("It's not ready yet"))).into_response())?;
    crate::share::recopy(&r).map_err(|e| ApiError(e).into_response())?;
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct ActBody {
    action: JobAction,
}

async fn job_action(State(s): State<AppState>, h: HeaderMap, AxPath(id): AxPath<u64>, Json(b): Json<ActBody>) -> Result<Json<Value>, Response> {
    authed(&s, &h).map_err(IntoResponse::into_response)?;
    s.core.act(id, b.action).map_err(|e| ApiError(e).into_response())?;
    Ok(Json(json!({"ok": true})))
}

async fn check(State(s): State<AppState>, h: HeaderMap, Json(b): Json<crate::native_host::CheckReq>) -> Result<Json<Value>, Response> {
    authed(&s, &h).map_err(IntoResponse::into_response)?;
    crate::native_host::check(&s.core.lib, &s.core.paths, &b).map(Json).map_err(|e| ApiError(e).into_response())
}

#[derive(Deserialize)]
struct ProbeBody {
    url: String,
    #[serde(default)]
    headers: std::collections::BTreeMap<String, String>,
    /// Browser cookies and User-Agent brought by the extension (used once, not kept)
    #[serde(default)]
    cookies: Vec<crate::login::Cookie>,
    #[serde(default)]
    user_agent: Option<String>,
}

async fn probe(State(s): State<AppState>, h: HeaderMap, Json(b): Json<ProbeBody>) -> Result<Json<Value>, Response> {
    authed(&s, &h).map_err(IntoResponse::into_response)?;
    let mut headers = b.headers;
    let mut cookies = b.cookies;
    cookies.extend(crate::login::take_cookie_header(&mut headers, &b.url));
    let dir = crate::login::auth_dir(&s.core.paths);
    let p = crate::probe::probe_ext(&s.core.toolbox(), &s.core.http(), &b.url, &headers, cookies, b.user_agent, dir).await.map_err(|e| ApiError(e).into_response())?;
    let mut v = serde_json::to_value(p).unwrap();
    // Whether the extension's “Subtitles” menu offers “Translate into…”: only when an address and model are set under “AI model” in Settings
    let st = s.core.settings();
    if !v["subs"].is_null() && !st.llm_base_url.trim().is_empty() && !st.llm_model.trim().is_empty() {
        v["canTranslate"] = json!(true);
    }
    Ok(Json(v))
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct HelloBody {
    version: Option<String>,
    /// The browser the extension guessed (background.js only knows a few; unknown ones are all reported as chrome)
    browser: Option<String>,
    /// The browser the host recognized from the parent process (native_host::browsers' id)
    detected: Option<String>,
}

/// The extension says hello (once a minute); the desktop app shows “Extension connected · Arc” from it. The browser is the one the host recognized, falling back to what the extension reports
async fn hello(State(s): State<AppState>, h: HeaderMap, Json(b): Json<HelloBody>) -> Result<Json<Value>, StatusCode> {
    authed(&s, &h)?;
    let browser = b.detected.filter(|d| !d.is_empty()).or(b.browser);
    s.core.note_extension(b.version, browser);
    // Carries the desktop app's version: after NexusVL updates, an old host still running in the browser uses it to know it should exit (stale in native_host.rs)
    Ok(Json(json!({"ok": true, "version": env!("CARGO_PKG_VERSION")})))
}

async fn task(State(s): State<AppState>, h: HeaderMap, AxPath(id): AxPath<u64>) -> Result<Json<Value>, StatusCode> {
    authed(&s, &h)?;
    s.core.task(id).map(|t| Json(serde_json::to_value(t).unwrap())).ok_or(StatusCode::NOT_FOUND)
}

async fn focus(State(s): State<AppState>, h: HeaderMap, body: Option<Json<FocusTarget>>) -> Result<Json<Value>, StatusCode> {
    authed(&s, &h)?;
    let mut t = body.map(|b| b.0).unwrap_or_default();
    if let Some(id) = t.task {
        // Only accept files written by a subtitle task that still exist
        let path = s.core.task(id).filter(|x| x.kind == "subs").and_then(|x| x.result).and_then(|r| r["path"].as_str().map(std::path::PathBuf::from)).filter(|p| p.is_file());
        match path {
            Some(p) => t.reveal = Some(p),
            None => return Err(StatusCode::NOT_FOUND),
        }
    }
    (s.on_focus)(t);
    Ok(Json(json!({"ok": true})))
}

#[derive(Deserialize)]
struct WebImportBody {
    session: String,
    kind: String,
    #[serde(default)]
    meta: crate::web::WebMeta,
}

/// Save a web page / cloned whole site handed over by the extension into the library (the files are already written to a staging folder by the host, see web.rs).
/// Reply first, move the files in the background: `{id}` once moved, `{pending: true}` while still moving, and the extension asks again later (asking repeatedly within the same session is fine)
async fn web_import(State(s): State<AppState>, h: HeaderMap, Json(b): Json<WebImportBody>) -> Result<Json<Value>, Response> {
    authed(&s, &h).map_err(IntoResponse::into_response)?;
    match s.core.import_web_poll(&b.session, &b.kind, &b.meta, std::time::Duration::from_secs(3)).await {
        Ok(crate::web::WebImport::Done(id)) => Ok(Json(json!({"id": id}))),
        Ok(crate::web::WebImport::Pending) => Ok(Json(json!({"pending": true}))),
        Err(e) => Err(ApiError(e).into_response()),
    }
}

#[derive(Deserialize)]
struct WebOpenBody {
    id: i64,
}

/// Open a cloned whole site (the “Open” on the extension's completion card, the AI clone page): start the playback service and return the entry address `url` for the first page (carrying an access token, opened by the extension in the browser),
/// plus `base` and `token` (the AI clone page reads the manifest and takes screenshots with them in the x-nexusvl-token header, and builds the entry address itself when opening the project)
async fn web_open(State(s): State<AppState>, h: HeaderMap, Json(b): Json<WebOpenBody>) -> Result<Json<Value>, Response> {
    authed(&s, &h).map_err(IntoResponse::into_response)?;
    let o = s.core.serve_site(b.id).await.map_err(|e| ApiError(e).into_response())?;
    Ok(Json(json!({"url": o.start_url(), "base": o.base, "token": o.token})))
}

/// Cloned whole sites in the library (listed for selection on the extension's AI clone page)
async fn web_sites(State(s): State<AppState>, h: HeaderMap) -> Result<Json<Value>, Response> {
    authed(&s, &h).map_err(IntoResponse::into_response)?;
    let list = s.core.sites().map_err(|e| ApiError(e).into_response())?;
    Ok(Json(serde_json::to_value(list).unwrap()))
}

#[derive(Deserialize)]
struct SiteProjectBody {
    id: i64,
    /// First round of a fresh clone: move the existing project to the trash
    #[serde(default)]
    fresh: bool,
    #[serde(default)]
    clear: bool,
    #[serde(default)]
    files: Vec<crate::web::ProjectFile>,
    #[serde(default)]
    copies: Vec<crate::web::ProjectCopy>,
}

/// The extension's AI clone page writes the project (once per round, see write_site_project in web.rs)
async fn site_project(State(s): State<AppState>, h: HeaderMap, Json(b): Json<SiteProjectBody>) -> Result<Json<Value>, Response> {
    authed(&s, &h).map_err(IntoResponse::into_response)?;
    let core = s.core.clone();
    let n = tokio::task::spawn_blocking(move || core.write_site_project(b.id, b.fresh, b.clear, &b.files, &b.copies))
        .await
        .map_err(|e| ApiError(e.into()).into_response())?
        .map_err(|e| ApiError(e).into_response())?;
    Ok(Json(json!({"copied": n})))
}

/// The “Subtitles” section of the browser extension's menu: download just one subtitle from the site by URL, run as a background task, return `{task}`, and the extension polls `/v1/tasks/{id}`.
/// The kind is called subs (not subtitle): the desktop app lists it as a row on the Downloads page; subtitle belongs to the library's “Generate subtitles”, and the library tracks its own progress by that
async fn subs(State(s): State<AppState>, h: HeaderMap, Json(o): Json<crate::subtitle::UrlSubs>) -> Result<Json<Value>, StatusCode> {
    authed(&s, &h)?;
    let core = s.core.clone();
    let title = o.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| o.url.clone());
    // A video already in the library: record the task on that item (progress is visible in the library)
    let asset = core.lib.find_by_url(&o.url, true).ok().flatten().filter(|a| a.kind == "video").map(|a| a.id);
    let id = core.new_task_id();
    tokio::spawn(async move {
        let c2 = core.clone();
        let _ = core
            .run_task_as(id, "subs", title, asset, |rep| async move {
                rep.source(&o.url);
                // Progress carries a note of what's happening now (TaskStatus.note): the Downloads page row and the extension card show it
                crate::subtitle::from_url(&c2, o, |p, note| rep.progress(p.min(0.99), note, None)).await
            })
            .await;
    });
    Ok(Json(json!({"task": id})))
}

/// Start the control interface, returning the info written into control.json.
pub async fn serve(core: Core, on_focus: OnFocus) -> Result<ControlInfo> {
    let token: String = {
        use rand::Rng;
        let mut r = rand::rng();
        (0..32).map(|_| format!("{:02x}", r.random::<u8>())).collect()
    };
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let port = listener.local_addr()?.port();
    let st = AppState { core: core.clone(), token: token.clone(), on_focus };
    let app = Router::new()
        .route("/v1/ping", get(ping))
        .route("/v1/call", post(call))
        .route("/v1/jobs", post(add).get(jobs))
        .route("/v1/jobs/{id}/wait", get(job_wait))
        .route("/v1/jobs/{id}/action", post(job_action))
        .route("/v1/sniffed", post(sniffed))
        .route("/v1/share", post(share))
        .route("/v1/subs", post(subs))
        .route("/v1/tasks/{id}", get(task))
        .route("/v1/tasks/{id}/cancel", post(task_cancel))
        .route("/v1/tasks/{id}/copy", post(task_copy))
        .route("/v1/check", post(check))
        .route("/v1/probe", post(probe))
        .route("/v1/hello", post(hello))
        .route("/v1/focus", post(focus))
        .route("/v1/web/import", post(web_import))
        .route("/v1/web/open", post(web_open))
        .route("/v1/web/sites", get(web_sites))
        .route("/v1/site/project", post(site_project))
        .with_state(st);
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let info = ControlInfo { port, token, pid: std::process::id() };
    write_private(&core.paths.control(), &serde_json::to_vec(&info)?)?;
    Ok(info)
}

fn write_private(p: &Path, b: &[u8]) -> Result<()> {
    std::fs::write(p, b)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

pub fn clear(core: &Core) {
    let _ = std::fs::remove_file(core.paths.control());
}

/// Client: used by the command line and MCP processes.
#[derive(Clone)]
pub struct Client {
    base: String,
    token: String,
    http: reqwest::Client,
}

impl Client {
    /// Returns a client if the desktop app is running, otherwise None.
    pub async fn connect(control: &Path) -> Option<Client> {
        Self::connect_within(control, 800).await
    }

    async fn connect_within(control: &Path, ms: u64) -> Option<Client> {
        let info: ControlInfo = serde_json::from_slice(&std::fs::read(control).ok()?).ok()?;
        let c = Client { base: format!("http://127.0.0.1:{}", info.port), token: info.token, http: reqwest::Client::builder().no_proxy().build().ok()? };
        let ok = c.http.get(format!("{}/v1/ping", c.base)).bearer_auth(&c.token).timeout(std::time::Duration::from_millis(ms)).send().await.ok()?.status().is_success();
        ok.then_some(c)
    }

    /// Like `connect`, but when the desktop app process in control.json is alive and just didn't answer the ping in time (busy: several downloads finishing at once, thumbnails being added)
    /// it waits a bit and asks a couple more times, without treating “busy” as “not running”. Used by the extension host: the browser extension's card once said “NexusVL is closed” after one 800ms timeout.
    /// When it really isn't running (no control.json, or the process in it is gone) it returns immediately like `connect`
    pub async fn connect_patient(control: &Path) -> Option<Client> {
        for ms in [800, 2000, 4000] {
            if let Some(c) = Self::connect_within(control, ms).await {
                return Some(c);
            }
            let info: ControlInfo = serde_json::from_slice(&std::fs::read(control).ok()?).ok()?;
            if !crate::tools::alive(info.pid) {
                return None;
            }
            tracing::info!("The desktop app (process {}) didn't answer in {ms}ms, asking again", info.pid);
        }
        None
    }

    async fn post(&self, path: &str, body: &Value) -> Result<Value> {
        let r = self.http.post(format!("{}{path}", self.base)).bearer_auth(&self.token).json(body).send().await?;
        let st = r.status();
        let v: Value = r.json().await.unwrap_or(json!({}));
        if !st.is_success() {
            return Err(api_error(&v));
        }
        Ok(v)
    }

    async fn get(&self, path: &str) -> Result<Value> {
        let r = self.http.get(format!("{}{path}", self.base)).bearer_auth(&self.token).send().await?;
        let st = r.status();
        let v: Value = r.json().await.unwrap_or(json!({}));
        if !st.is_success() {
            return Err(api_error(&v));
        }
        Ok(v)
    }

    pub async fn call(&self, client: &str, tool: &str, args: Value) -> Result<Value> {
        self.post("/v1/call", &json!({"client": client, "tool": tool, "args": args})).await
    }
    pub async fn add(&self, r: &AddRequest) -> Result<Value> {
        self.post("/v1/jobs", &serde_json::to_value(r)?).await
    }
    pub async fn sniffed(&self, s: &Sniffed) -> Result<Value> {
        self.post("/v1/sniffed", &serde_json::to_value(s)?).await
    }
    pub async fn share(&self, v: Value) -> Result<Value> {
        self.post("/v1/share", &v).await
    }

    pub async fn subs(&self, v: Value) -> Result<Value> {
        self.post("/v1/subs", &v).await
    }
    pub async fn jobs(&self) -> Result<Value> {
        self.get("/v1/jobs").await
    }
    pub async fn task(&self, id: u64) -> Result<Value> {
        self.get(&format!("/v1/tasks/{id}")).await
    }
    pub async fn web_import(&self, v: &Value) -> Result<Value> {
        self.post("/v1/web/import", v).await
    }
    pub async fn web_sites(&self) -> Result<Value> {
        self.get("/v1/web/sites").await
    }
    pub async fn site_project(&self, v: &Value) -> Result<Value> {
        self.post("/v1/site/project", v).await
    }
    pub async fn web_open(&self, id: i64) -> Result<Value> {
        self.post("/v1/web/open", &json!({"id": id})).await
    }
    pub async fn focus(&self, target: &FocusTarget) -> Result<Value> {
        self.post("/v1/focus", &serde_json::to_value(target)?).await
    }
    pub async fn job_action(&self, id: u64, action: JobAction) -> Result<Value> {
        self.post(&format!("/v1/jobs/{id}/action"), &json!({"action": action})).await
    }
    pub async fn task_cancel(&self, id: u64) -> Result<Value> {
        self.post(&format!("/v1/tasks/{id}/cancel"), &json!({})).await
    }
    pub async fn task_copy(&self, id: u64) -> Result<Value> {
        self.post(&format!("/v1/tasks/{id}/copy"), &json!({})).await
    }
    pub async fn check(&self, req: &crate::native_host::CheckReq) -> Result<Value> {
        self.post("/v1/check", &serde_json::to_value(req)?).await
    }
    pub async fn probe(&self, url: &str, headers: &std::collections::BTreeMap<String, String>, cookies: &[crate::login::Cookie], user_agent: Option<&str>) -> Result<Value> {
        self.post("/v1/probe", &json!({"url": url, "headers": headers, "cookies": cookies, "user_agent": user_agent})).await
    }
    /// `browser` is what the extension reports, `detected` is what the host recognized (None when it can't tell)
    pub async fn hello(&self, version: Option<&str>, browser: Option<&str>, detected: Option<&str>) -> Result<Value> {
        self.post("/v1/hello", &json!({"version": version, "browser": browser, "detected": detected})).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn focus_href() {
        assert_eq!(FocusTarget::default().href(), None);
        assert_eq!(FocusTarget { asset: Some(5), ..Default::default() }.href().as_deref(), Some("/library?asset=5"));
        assert_eq!(FocusTarget { paste: true, ..Default::default() }.href().as_deref(), Some("/downloads?paste"));
        assert_eq!(FocusTarget { page: Some("extension".into()), ..Default::default() }.href().as_deref(), Some("/extension"));
        assert_eq!(FocusTarget { page: Some("../../etc".into()), ..Default::default() }.href(), None);
        let t: FocusTarget = serde_json::from_value(json!({})).unwrap();
        assert_eq!(t, FocusTarget::default());
        // The extension's “View in NexusVL” for a job not yet finished: {page: 'downloads', job: 12}
        let t: FocusTarget = serde_json::from_value(json!({"page": "downloads", "job": 12})).unwrap();
        assert_eq!(t.href().as_deref(), Some("/downloads?t=12"));
        // No job number (the extension doesn't have it yet): just go to the Downloads page
        let t: FocusTarget = serde_json::from_value(json!({"page": "downloads", "job": null})).unwrap();
        assert_eq!(t.href().as_deref(), Some("/downloads"));
        // The item takes priority (once downloaded, look at the item)
        assert_eq!(FocusTarget { asset: Some(5), job: Some(12), ..Default::default() }.href().as_deref(), Some("/library?asset=5"));
    }

    #[tokio::test]
    async fn routes_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(crate::Options { paths: crate::Paths::portable(dir.path()), sidecar_dir: None, restore: false }).await.unwrap();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(vec![]));
        let s2 = seen.clone();
        serve(core.clone(), std::sync::Arc::new(move |t| s2.lock().unwrap().push(t))).await.unwrap();
        let c = Client::connect(&core.paths.control()).await.expect("api is up");
        c.focus(&FocusTarget { asset: Some(7), ..Default::default() }).await.unwrap();
        assert_eq!(seen.lock().unwrap()[0].asset, Some(7));
        c.focus(&FocusTarget { page: Some("downloads".into()), job: Some(12), ..Default::default() }).await.unwrap();
        assert_eq!(seen.lock().unwrap()[1].href().as_deref(), Some("/downloads?t=12"));
        // Browser: the host's detection wins; when it can't tell (empty, not given), use what the extension reports
        c.hello(Some("0.2.0"), Some("chrome"), Some("arc")).await.unwrap();
        assert!(core.extension_status().connected);
        assert_eq!(core.extension_status().browser.as_deref(), Some("arc"));
        c.hello(Some("0.2.0"), Some("chrome"), None).await.unwrap();
        assert_eq!(core.extension_status().browser.as_deref(), Some("chrome"));
        c.post("/v1/hello", &json!({"version": "0.2.0", "browser": "edge", "detected": ""})).await.unwrap();
        assert_eq!(core.extension_status().browser.as_deref(), Some("edge"));
        let r = c.check(&crate::native_host::CheckReq { urls: vec!["https://nope.test/a.mp4".into()], page_url: None }).await.unwrap();
        assert_eq!(r["found"], false);
        assert_eq!(c.task_cancel(42).await.unwrap()["ok"], false);
        assert!(c.task_copy(42).await.is_err());
        assert!(c.job_action(42, JobAction::Cancel).await.is_err());
    }

    #[test]
    fn errors_keep_their_code() {
        use crate::errors::{failure_in, ErrorCode, Failure};
        // A failure returned by the desktop app: the error code is still there after the MCP process and extension host restore it
        let f = Failure::new(ErrorCode::Blocked, "Your network blocked the connection. Check your proxy settings", "ERROR: [vimeo] 1084537: Unable to download webpage: certificate verify failed");
        let e = api_error(&json!({"error": "DOWNLOAD_FAILED: Your network blocked the connection. Check your proxy settings", "fail": f.to_json()}));
        assert_eq!(failure_in(&e).map(|x| x.code), Some(ErrorCode::Blocked));
        let j = crate::agent::error_json(&e);
        assert_eq!((j["error"].as_str(), j["code"].as_str(), j["action"].as_str()), (Some("DOWNLOAD_FAILED"), Some("blocked"), Some("retry")));
        assert!(j["next"].as_str().is_some_and(|n| n.contains("proxy")));
        // No uppercase code: restored into the Failure itself
        let e = api_error(&json!({"error": "WeChat Channels isn't supported yet", "fail": crate::errors::wechat_channels("https://weixin.qq.com/sph/x").to_json()}));
        assert_eq!(e.to_string(), "WeChat Channels isn't supported yet");
        assert_eq!(failure_in(&e).map(|x| x.code), Some(ErrorCode::Unsupported));
        // Ordinary errors as before
        let e = api_error(&json!({"error": "There's no such task"}));
        assert!(failure_in(&e).is_none() && e.to_string() == "There's no such task");
        // A fixed code: still there after forwarding
        let e = api_error(&json!({"error": "Only a live stream that's being recorded can use “Stop and save”", "code": "NOT_RECORDING"}));
        assert_eq!((crate::errors::code_in(&e), e.to_string().as_str()), (Some("NOT_RECORDING"), "Only a live stream that's being recorded can use “Stop and save”"));
    }
}
