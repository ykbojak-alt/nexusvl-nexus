/// W26/W27: WAN bridge (WanGP) — connection from NexusVL to WanGP server over MCP.
/// Default transport is streamable-http (one JSON-RPC POST per call, ~10× faster than the
/// in-process stdio loop and it does not hang); stdio stays as a fallback (WAN_TRANSPORT=stdio).
///   http:  <python> -u <wgp.py> --mcp --mcp-transport streamable-http --mcp-host 127.0.0.1 --mcp-port <p>
///   stdio: <python> -u <wgp.py> --mcp --mcp-transport stdio
/// Protocol: JSON-RPC 2.0. Session:
///   initialize -> tools/call wangp_generate -> (wait) result with gallery_items[].path
/// -> wangp_session(create_file_download) -> resources/read (binary output). WanGP Community
/// License 2.0: integration is free, credit "Made with WanGP" required only when selling outputs.

use crate::config::Settings;
use crate::tools::Toolbox;
use anyhow::{anyhow, Result};
use base64::Engine as _;
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

/// Submit-job parameters.
#[derive(Debug, Clone, Serialize)]
pub struct WanGenerateSettings {
    pub model_type: String,
    pub prompt: String,
    pub wait: bool,
    pub timeout_s: Option<u64>,
    pub event_limit: u32,
    /// Fast demo defaults for 8GB VRAM: 480x272, 33 frames (~2s), 12 steps.
    #[serde(default = "default_resolution")]
    pub resolution: String,
    #[serde(default = "default_video_length")]
    pub video_length: u32,
    #[serde(default = "default_num_inference_steps")]
    pub num_inference_steps: u32,
    #[serde(default = "default_seed")]
    pub seed: i64,
}

fn default_resolution() -> String { "480x272".into() }
fn default_video_length() -> u32 { 33 }
fn default_num_inference_steps() -> u32 { 12 }
fn default_seed() -> i64 { -1 }

impl Default for WanGenerateSettings {
    fn default() -> Self {
        Self {
            model_type: "t2v_1.3B".into(),
            prompt: String::new(),
            wait: true,
            // A cold 1.3B run on 8 GB VRAM spends most of its time loading/offloading
            // (~340 s seen); 900 s leaves headroom for the first run.
            timeout_s: Some(900),
            event_limit: 40,
            resolution: default_resolution(),
            video_length: default_video_length(),
            num_inference_steps: default_num_inference_steps(),
            seed: default_seed(),
        }
    }
}

/// Response from wangp_generate.
#[derive(Debug, Clone)]
pub struct WanGenerateResponse {
    pub job_id: String,
    pub queued: bool,
}

/// WAN bridge configuration.
#[derive(Debug, Clone)]
pub struct WanConfig {
    /// WAN2 repository root the user picks in Settings (where wgp.py and its venv live).
    pub root: PathBuf,
    /// Default model: t2v_1.3B. The 14B `t2v` also runs on 8 GB by offloading, but takes ~500 s
    /// per 9-frame clip instead of ~9 s, so 1.3B is the sane default.
    pub model: String,
}

impl WanConfig {
    pub fn default() -> Self {
        WanConfig {
            root: PathBuf::new(),
            model: "t2v_1.3B".into(),
        }
    }

    /// Python interpreter and wgp.py from root. Override layer for tests: WAN_PYTHON / WAN_WGP.
    /// WanGP needs its own venv (`<root>/env_uv`) with torch/tqdm/etc — the system python lacks them.
    /// Resolution order: WAN_PYTHON/WAN_WGP_PYTHON env -> <root>/env_uv venv -> "python".
    fn paths(&self) -> (String, String) {
        let python = std::env::var("WAN_PYTHON")
            .or_else(|_| std::env::var("WAN_WGP_PYTHON"))
            .unwrap_or_else(|_| venv_python(&self.root).unwrap_or_else(|| "python".into()));
        // wgp.py is at root; WAN_WGP — full path (tests use mock script)
        let wgp = std::env::var("WAN_WGP").unwrap_or_else(|_| self.root.join("wgp.py").to_string_lossy().into_owned());
        (python, wgp)
    }
}

/// Find WanGP's own Python: Windows `<root>/env_uv/Scripts/python.exe`, Unix `<root>/env_uv/bin/python`.
/// Returns None when the venv isn't there (caller falls back to "python").
pub fn venv_python(root: &Path) -> Option<String> {
    for cand in [
        root.join("env_uv").join("Scripts").join("python.exe"),
        root.join("env_uv").join("bin").join("python"),
    ] {
        if cand.is_file() {
            return Some(cand.to_string_lossy().into_owned());
        }
    }
    None
}

/// Poll response: phase, step, total.
#[derive(Debug, Clone)]
pub struct WanProgress {
    pub phase: String,
    pub step: i64,
    pub total: i64,
}

/// Job result (file/path).
#[derive(Debug, Clone)]
pub struct WanOutput {
    pub file_id: String,
    pub path: PathBuf,
}

/// Job response (ProgressUpdate).
#[derive(Debug, Clone)]
pub struct WanJobResult {
    pub job_id: String,
    pub progress: Option<WanProgress>,
    pub output: Option<WanOutput>,
}

/// One MCP-stdio session: launches wgp.py, does initialize, then tools/call.
struct WanMcp {
    stdin: tokio::process::ChildStdin,
    lines: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    next_id: u64,
    /// Owner of the spawned wgp.py: kept alive so `kill_on_drop` reaps it when the session ends.
    #[allow(dead_code)]
    child: crate::tools::Proc,
}

/// One MCP-over-HTTP session (streamable-http transport): a JSON-RPC request per POST.
/// The server is stateless (no Mcp-Session-Id), so every call is one HTTP round-trip;
/// responses come back as application/json (or SSE frames — both are handled).
struct WanHttp {
    client: reqwest::Client,
    url: String,
    next_id: u64,
    /// Kept alive so the spawned wgp.py http server dies with the session (None when the
    /// server was already running and we only attached to it via WAN_HTTP_URL).
    _child: Option<crate::tools::Proc>,
}

/// Active MCP connection: HTTP (default) or stdio (WAN_TRANSPORT=stdio fallback).
enum WanSession {
    Http(WanHttp),
    Stdio(WanMcp),
}

impl WanSession {
    /// Connect using the transport selected by env (WAN_TRANSPORT, default http).
    async fn connect(config: &WanConfig, box_tools: &Toolbox) -> Result<Self> {
        let transport = std::env::var("WAN_TRANSPORT").unwrap_or_default().to_ascii_lowercase();
        if transport == "stdio" {
            return Ok(WanSession::Stdio(WanMcp::connect(config, box_tools).await?));
        }
        Ok(WanSession::Http(WanHttp::connect(config, box_tools).await?))
    }

    async fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        match self {
            WanSession::Http(h) => h.request(method, params).await,
            WanSession::Stdio(m) => m.request(method, params).await,
        }
    }

    async fn call_tool(&mut self, name: &str, args: Value) -> Result<Value> {
        match self {
            WanSession::Http(h) => h.call_tool(name, args).await,
            WanSession::Stdio(m) => m.call_tool(name, args).await,
        }
    }

    async fn read_resource(&mut self, uri: &str) -> Result<Vec<u8>> {
        match self {
            WanSession::Http(h) => h.read_resource(uri).await,
            WanSession::Stdio(m) => m.read_resource(uri).await,
        }
    }
}

impl WanMcp {
    /// Launch wgp.py and perform handshake (initialize -> notifications/initialized).
    async fn connect(config: &WanConfig, box_tools: &Toolbox) -> Result<Self> {
        let (python, wgp) = config.paths();
        if !Path::new(&wgp).is_file() {
            return Err(anyhow!("WanGP: wgp.py not found: {wgp}"));
        }
        // WanGP needs its own venv (torch/tqdm/etc); the system Python in the Toolbox
        // lacks them. Prefer an explicit WAN_PYTHON/WAN_WGP_PYTHON override, then the
        // venv under the root, and only fall back to the Toolbox interpreter last.
        let explicit = std::env::var_os("WAN_PYTHON").is_some() || std::env::var_os("WAN_WGP_PYTHON").is_some();
        let python = if explicit {
            python
        } else if let Some(venv) = venv_python(&config.root) {
            venv
        } else {
            box_tools
                .path(crate::tools::Tool::Python)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or(python)
        };

        let mut c = Command::new(&python);
        // -u: unbuffered stdio, so MCP responses are written immediately instead of
        // being held in Python's block buffer (the wangp_generate reply then reaches us
        // without waiting for the buffer to fill).
        c.arg("-u")
            .arg(&wgp)
            .arg("--mcp")
            .arg("--mcp-transport")
            .arg("stdio")
            // wgp.py resolves models/_settings.json, ckpts/ and outputs/ relative to the
            // process working directory; without this it inherits the app's cwd and exits
            // before answering initialize.
            .current_dir(&config.root)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        c.kill_on_drop(true);
        crate::tools::no_window(&mut c);
        let _ = wgp; // path used above
        let mut child = crate::tools::spawn(&mut c).map_err(|e| {
            crate::errors::Tagged {
                tag: "WAN_FAILED".into(),
                failure: crate::errors::Failure::new(
                    crate::errors::ErrorCode::Tool,
                    crate::tr!("WanGP failed to start (wgp.py / Python)"),
                    format!("WanGP: wgp.py could not start: {e} (root {wgp}, interpreter {python})"),
                ),
            }
        })?;

        let stdin = child.stdin.take().expect("stdin piped");
        let stdout = child.stdout.take().expect("stdout piped");
        let lines = BufReader::new(stdout).lines();

        // wgp.py logs startup banners and warnings to stderr; if the pipe fills and nobody
        // reads it, the child blocks writing diagnostics and the MCP session deadlocks.
        // Drain it on a background task (trace level) and drop the tail otherwise.
        if let Some(stderr) = child.stderr.take() {
            tokio::spawn(async move {
                use tokio::io::AsyncReadExt;
                let mut err = stderr;
                let mut chunk = [0u8; 4096];
                loop {
                    match err.read(&mut chunk).await {
                        Ok(0) => break,
                        Ok(n) => tracing::trace!(target: "wangp.stderr", "{}", String::from_utf8_lossy(&chunk[..n]).trim_end()),
                        Err(_) => break,
                    }
                }
            });
        }

        let mut m = WanMcp {
            stdin,
            lines,
            next_id: 1,
            child,
        };

        // initialize
        let init = m
            .request(
                "initialize",
                json!({
                    "protocolVersion": "2024-11-05",
                    "capabilities": {},
                    "clientInfo": { "name": "NexusVL", "version": "0.3.0" }
                }),
            )
            .await?;
        if init.get("serverInfo").is_none() {
            return Err(anyhow!("WanGP: initialize did not return serverInfo"));
        }
        // notifications/initialized (no id)
        m.notify("notifications/initialized", json!({})).await?;
        Ok(m)
    }

    /// Send request (with id) and wait for response with same id.
    async fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let msg = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.send(msg).await?;
        loop {
            let line = self.lines.next_line().await.map_err(|e| anyhow!("WanGP: failed to read stdout: {e}"))?;
            let line = match line {
                Some(l) => l,
                None => return Err(anyhow!("WanGP: server closed stdout without response to {method}")),
            };
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            // WanGP prints a startup banner and progress lines to stdout; only JSON-RPC messages matter.
            let Some(v) = serde_json::from_str::<Value>(line).ok().filter(Value::is_object) else {
                continue;
            };
            match v.get("id").and_then(Value::as_u64) {
                Some(x) if x == id => {
                    if let Some(err) = v.get("error") {
                        return Err(anyhow!(
                            "WanGP {method}: {}",
                            err.get("message").and_then(Value::as_str).unwrap_or("error without text")
                        ));
                    }
                    return Ok(v.get("result").cloned().unwrap_or(Value::Null));
                }
                _ => continue, // foreign ids / notifications — skip
            }
        }
    }

    /// Send notification (no id, no response).
    async fn notify(&mut self, method: &str, params: Value) -> Result<()> {
        let msg = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        self.send(msg).await
    }

    async fn send(&mut self, msg: Value) -> Result<()> {
        let mut s = serde_json::to_string(&msg).map_err(|e| anyhow!("WanGP: serialization: {e}"))?;
        s.push('\n');
        self.stdin.write_all(s.as_bytes()).await.map_err(|e| anyhow!("WanGP: write to stdin: {e}"))?;
        self.stdin.flush().await.map_err(|e| anyhow!("WanGP: flush stdin: {e}"))?;
        Ok(())
    }

    /// tools/call for a specific tool.
    async fn call_tool(&mut self, name: &str, args: Value) -> Result<Value> {
        let r = self
            .request(
                "tools/call",
                json!({ "name": name, "arguments": args }),
            )
            .await?;
        // MCP tools/call -> { content: [ { type:"text", text:"<json>" } ], isError?: bool }
        if r.get("isError").and_then(Value::as_bool).unwrap_or(false) {
            return Err(anyhow!("WanGP {name}: {}", first_text(&r.get("content").unwrap_or(&Value::Null))));
        }
        Ok(r)
    }

    /// Read binary bytes through the MCP resource returned by create_file_download.
    async fn read_resource(&mut self, uri: &str) -> Result<Vec<u8>> {
        let result = self.request("resources/read", json!({ "uri": uri })).await?;
        let contents = result
            .get("contents")
            .and_then(Value::as_array)
            .ok_or_else(|| anyhow!("WanGP resources/read returned no contents for {uri}"))?;
        let blob = contents
            .iter()
            .find_map(|item| item.get("blob").and_then(Value::as_str))
            .ok_or_else(|| anyhow!("WanGP resources/read returned no binary blob for {uri}"))?;
        base64::engine::general_purpose::STANDARD
            .decode(blob)
            .map_err(|e| anyhow!("WanGP resources/read returned invalid base64 for {uri}: {e}"))
    }
}

impl WanHttp {
    /// Connect to WanGP over streamable-http. If WAN_HTTP_URL is set (and the server is
    /// already listening) we attach to it; otherwise we spawn `wgp.py --mcp-transport
    /// streamable-http` on a free port, drain stderr, and wait for `initialize` to answer.
    async fn connect(config: &WanConfig, box_tools: &Toolbox) -> Result<Self> {
        // The bridge talks to a loopback server: never route through a system proxy.
        let client = reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(std::time::Duration::from_secs(15))
            // wangp_generate(long) — the whole request (incl. generation) is one POST, so the
            // request timeout must cover a cold 900 s run plus slack.
            .timeout(std::time::Duration::from_secs(960))
            .build()
            .map_err(|e| anyhow!("WanGP HTTP: client build: {e}"))?;

        let (url, child) = if let Ok(url) = std::env::var("WAN_HTTP_URL") {
            (url, None)
        } else {
            let (url, child) = WanHttp::spawn_server(config, box_tools).await?;
            (url, Some(child))
        };

        let mut h = WanHttp { client, url, next_id: 1, _child: child };
        let init = h
            .request(
                "initialize",
                json!({
                    "protocolVersion": "2024-11-05",
                    "capabilities": {},
                    "clientInfo": { "name": "NexusVL", "version": "0.3.0" }
                }),
            )
            .await?;
        if init.get("serverInfo").is_none() {
            return Err(anyhow!("WanGP HTTP: initialize did not return serverInfo"));
        }
        h.notify("notifications/initialized", json!({})).await?;
        Ok(h)
    }

    /// Start `wgp.py --mcp --mcp-transport streamable-http --mcp-host 127.0.0.1 --mcp-port <p>`
    /// and wait until it answers HTTP. Returns the /mcp URL and the live process handle.
    async fn spawn_server(config: &WanConfig, box_tools: &Toolbox) -> Result<(String, crate::tools::Proc)> {
        let (python, wgp) = config.paths();
        if !Path::new(&wgp).is_file() {
            return Err(anyhow!("WanGP: wgp.py not found: {wgp}"));
        }
        let explicit = std::env::var_os("WAN_PYTHON").is_some() || std::env::var_os("WAN_WGP_PYTHON").is_some();
        let python = if explicit {
            python
        } else if let Some(venv) = venv_python(&config.root) {
            venv
        } else {
            box_tools
                .path(crate::tools::Tool::Python)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or(python)
        };

        let port = free_loopback_port()?;
        let mut c = Command::new(&python);
        c.arg("-u")
            .arg(&wgp)
            .arg("--mcp")
            .arg("--mcp-transport")
            .arg("streamable-http")
            .arg("--mcp-host")
            .arg("127.0.0.1")
            .arg("--mcp-port")
            .arg(port.to_string())
            .current_dir(&config.root)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            // stderr is drained on a task; a full pipe would block the server's startup logs.
            .stderr(std::process::Stdio::piped());
        c.kill_on_drop(true);
        crate::tools::no_window(&mut c);
        let mut child = crate::tools::spawn(&mut c).map_err(|e| {
            crate::errors::Tagged {
                tag: "WAN_FAILED".into(),
                failure: crate::errors::Failure::new(
                    crate::errors::ErrorCode::Tool,
                    crate::tr!("WanGP failed to start (wgp.py / Python)"),
                    format!("WanGP HTTP: wgp.py could not start: {e} (root {wgp}, interpreter {python})"),
                ),
            }
        })?;
        if let Some(stderr) = child.stderr.take() {
            tokio::spawn(async move {
                use tokio::io::AsyncReadExt;
                let mut err = stderr;
                let mut chunk = [0u8; 4096];
                loop {
                    match err.read(&mut chunk).await {
                        Ok(0) => break,
                        Ok(n) => tracing::trace!(target: "wangp.stderr", "{}", String::from_utf8_lossy(&chunk[..n]).trim_end()),
                        Err(_) => break,
                    }
                }
            });
        }

        let url = format!("http://127.0.0.1:{port}/mcp");
        // uvicorn is up in ~8 s; poll the TCP port until it accepts, up to ~60 s.
        let ready = reqwest::Client::builder().no_proxy().build()
            .map_err(|e| anyhow!("WanGP HTTP: client build: {e}"))?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        loop {
            if std::time::Instant::now() > deadline {
                return Err(anyhow!("WanGP HTTP: server on 127.0.0.1:{port} did not become ready within 60 s"));
            }
            if let Ok(resp) = ready
                .post(&url)
                .header("Content-Type", "application/json")
                .header("Accept", "application/json, text/event-stream")
                .body(json!({"jsonrpc":"2.0","id":0,"method":"ping","params":{}}).to_string())
                .send()
                .await
            {
                // Any HTTP answer (even an error status) means uvicorn is listening.
                let _ = resp.text().await;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
        Ok((url, child))
    }

    async fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let msg = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let body = self.post(&msg).await?;
        match body.get("id").and_then(Value::as_u64) {
            Some(x) if x == id => {
                if let Some(err) = body.get("error") {
                    return Err(anyhow!(
                        "WanGP {method}: {}",
                        err.get("message").and_then(Value::as_str).unwrap_or("error without text")
                    ));
                }
                Ok(body.get("result").cloned().unwrap_or(Value::Null))
            }
            _ => Err(anyhow!("WanGP HTTP: response id mismatch for {method} (got {:?}, want {id})", body.get("id"))),
        }
    }

    async fn notify(&mut self, method: &str, params: Value) -> Result<()> {
        let msg = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        // Notifications get 202 Accepted with an empty body; post and ignore the payload.
        let _ = self.post(&msg).await?;
        Ok(())
    }

    /// POST a JSON-RPC message to /mcp and return the parsed response object. Accepts both
    /// application/json and text/event-stream (SSE `data:` frames) replies.
    async fn post(&self, msg: &Value) -> Result<Value> {
        let resp = self
            .client
            .post(&self.url)
            .header("Content-Type", "application/json")
            // The server rejects (HTTP 406 / -32600) a request that does not accept both.
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", "2024-11-05")
            .body(serde_json::to_string(msg).map_err(|e| anyhow!("WanGP HTTP: serialize: {e}"))?)
            .send()
            .await
            .map_err(|e| anyhow!("WanGP HTTP: POST {} failed: {e}", self.url))?;
        let status = resp.status();
        let ctype = resp.headers().get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
        let text = resp.text().await.map_err(|e| anyhow!("WanGP HTTP: read body: {e}"))?;
        if text.trim().is_empty() {
            // 202 Accepted for notifications, or an empty reply.
            return Ok(Value::Null);
        }
        let head = text.trim_start();
        if ctype.contains("text/event-stream") || head.starts_with("data:") || head.starts_with("event:") {
            return parse_sse_response(&text);
        }
        let v: Value = serde_json::from_str(text.trim())
            .map_err(|e| anyhow!("WanGP HTTP: response not JSON (HTTP {status}): {e}: {}", text.chars().take(200).collect::<String>()))?;
        Ok(v)
    }

    async fn call_tool(&mut self, name: &str, args: Value) -> Result<Value> {
        let r = self.request("tools/call", json!({ "name": name, "arguments": args })).await?;
        if r.get("isError").and_then(Value::as_bool).unwrap_or(false) {
            return Err(anyhow!("WanGP {name}: {}", first_text(&r.get("content").unwrap_or(&Value::Null))));
        }
        Ok(r)
    }

    async fn read_resource(&mut self, uri: &str) -> Result<Vec<u8>> {
        let result = self.request("resources/read", json!({ "uri": uri })).await?;
        let contents = result
            .get("contents")
            .and_then(Value::as_array)
            .ok_or_else(|| anyhow!("WanGP resources/read returned no contents for {uri}"))?;
        let blob = contents
            .iter()
            .find_map(|item| item.get("blob").and_then(Value::as_str))
            .ok_or_else(|| anyhow!("WanGP resources/read returned no binary blob for {uri}"))?;
        base64::engine::general_purpose::STANDARD
            .decode(blob)
            .map_err(|e| anyhow!("WanGP resources/read returned invalid base64 for {uri}: {e}"))
    }
}

/// Parse an SSE stream body, returning the JSON payload of the last `data:` frame that
/// looks like a JSON-RPC response.
fn parse_sse_response(text: &str) -> Result<Value> {
    let mut last: Option<Value> = None;
    for line in text.lines() {
        let line = line.trim_end();
        let Some(data) = line.strip_prefix("data:") else { continue };
        let data = data.trim_start();
        if data.is_empty() || data == "[DONE]" {
            continue;
        }
        if let Ok(v) = serde_json::from_str::<Value>(data) {
            last = Some(v);
        }
    }
    last.ok_or_else(|| anyhow!("WanGP HTTP: SSE stream had no JSON data frame"))
}

/// Bind to 127.0.0.1:0 to let the OS pick a free TCP port, then release it. There is a
/// small reuse window, but uvicorn retries are not needed for a one-shot bridge launch.
fn free_loopback_port() -> Result<u16> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0")
        .map_err(|e| anyhow!("WanGP HTTP: could not bind a free loopback port: {e}"))?;
    let port = listener.local_addr().map_err(|e| anyhow!("WanGP HTTP: local_addr: {e}"))?.port();
    drop(listener);
    Ok(port)
}

fn first_text(content: &Value) -> String {
    content
        .as_array()
        .and_then(|a| a.iter().find(|c| c.get("type").and_then(Value::as_str) == Some("text")))
        .and_then(|c| c.get("text"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

/// Extract payload from MCP tools/call result. Tolerates real WanGP forms:
/// - full result object with content[0].text JSON and/or structuredContent
/// - content array passed directly
/// - structuredContent object
fn parse_content_json(v: &Value) -> Result<Value> {
    // structuredContent is preferred when present (real WanGP)
    if let Some(sc) = v.get("structuredContent") {
        if !sc.is_null() {
            if sc.is_object() || sc.is_array() {
                return Ok(sc.clone());
            }
            if let Some(s) = sc.as_str() {
                if !s.is_empty() {
                    return serde_json::from_str(s).map_err(|e| anyhow!("WanGP: structuredContent not JSON ({e}): {s}"));
                }
            }
        }
    }
    // content may be at v.content (full result) or v itself may be the content array
    let content = v.get("content").unwrap_or(v);
    let txt = first_text(content);
    if txt.is_empty() {
        // If v itself is an object with useful fields (not a wrapper), return it
        if v.is_object() && v.get("content").is_none() && v.get("structuredContent").is_none() {
            return Ok(v.clone());
        }
        Ok(Value::Null)
    } else {
        serde_json::from_str(&txt).map_err(|e| anyhow!("WanGP: content not JSON ({e}): {txt}"))
    }
}

/// tools/list: how many tools and their names.
pub async fn wan_tools(config: &WanConfig, box_tools: &Toolbox) -> Result<Vec<String>> {
    let mut m = WanSession::connect(config, box_tools).await?;
    let r = m.request("tools/list", json!({})).await?;
    Ok(r.get("tools").and_then(Value::as_array).map(|a| {
        a.iter()
            .filter_map(|t| t.get("name").and_then(Value::as_str).map(String::from))
            .collect()
    }).unwrap_or_default())
}

/// Run generation: wangp_generate (wait=true) and return result (job_id + output path).
///
/// MCP session lives for the whole call (one wgp.py launch, one handshake), to avoid keeping
/// the process and not touching user's WanGP UI. On failure — error, process exits (kill_on_drop).
pub async fn wan_generate(settings: &WanGenerateSettings, config: &WanConfig, box_tools: &Toolbox) -> Result<WanJobResult> {
    let mut m = WanSession::connect(config, box_tools).await?;

    // timeout_s limits waiting, does not cancel the job (as per WanGP's wangp_generate description).
    let gen = m
        .call_tool(
            "wangp_generate",
            json!({
                // WanGP's wangp_generate takes the settings dict as "settings".
                "settings": {
                    "model_type": settings.model_type,
                    "prompt": settings.prompt,
                    "resolution": settings.resolution,
                    "video_length": settings.video_length,
                    "num_inference_steps": settings.num_inference_steps,
                    "seed": settings.seed,
                },
                "wait": settings.wait,
                "timeout_s": settings.timeout_s,
                "event_limit": settings.event_limit,
            }),
        )
        .await?;
    let payload = parse_content_json(&gen)?;

    let job_id = payload
        .get("job_id")
        .or_else(|| payload.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    // Resolve a direct result first; with wait=false the completed result is available via get_job.
    let mut output = materialize_output(&mut m, &payload, config).await?;
    if output.is_none() && !job_id.is_empty() {
        if let Ok(job) = m
            .call_tool(
                "wangp_session",
                json!({ "action": "get_job", "arguments": { "job_id": job_id } }),
            )
            .await
            .and_then(|r| parse_content_json(&r))
        {
            output = materialize_output(&mut m, &job, config).await?;
        }
    }

    Ok(WanJobResult {
        job_id,
        progress: None,
        output,
    })
}

struct MediaReference {
    source: String,
    file_id: String,
    path: Option<PathBuf>,
    filename: Option<String>,
}

/// Find an output path or media ID in WanGP's job and Gallery response shapes.
/// `path` may be an absolute path or a WanGP virtual reference like `@outputs/foo.mp4`
/// (the `@` prefix means "relative to the WanGP root"); both are resolved to a real PathBuf.
fn media_reference(v: &Value, root: &Path) -> Option<MediaReference> {
    let media_id = v
        .get("media_id")
        .or_else(|| v.get("file_id"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    let path = ["path", "file_path", "output_path", "video_path", "output_file"]
        .iter()
        .find_map(|key| v.get(*key).and_then(Value::as_str).filter(|s| !s.is_empty()));
    let resolved = path.map(|p| resolve_wangp_path(p, root));
    let file_id = media_id.unwrap_or("").to_string();
    if let Some(id) = media_id {
        return Some(MediaReference {
            source: id.to_string(),
            file_id,
            path: resolved,
            filename: v.get("filename").and_then(Value::as_str).map(str::to_string),
        });
    }
    if let Some(path) = resolved {
        return Some(MediaReference {
            source: path.to_string_lossy().into_owned(),
            file_id,
            path: Some(path),
            filename: v.get("filename").and_then(Value::as_str).map(str::to_string),
        });
    }

    for key in ["outputs", "files", "media", "result", "output", "gallery_items", "generated_files"] {
        if let Some(inner) = v.get(key) {
            if let Some(arr) = inner.as_array() {
                for item in arr {
                    if let Some(reference) = media_reference(item, root) {
                        return Some(reference);
                    }
                }
            } else if inner.is_object() {
                if let Some(reference) = media_reference(inner, root) {
                    return Some(reference);
                }
            } else if inner.is_string() && ["generated_files", "outputs"].contains(&key) {
                let raw = inner.as_str().unwrap();
                let path = resolve_wangp_path(raw, root);
                return Some(MediaReference {
                    source: path.to_string_lossy().into_owned(),
                    file_id: String::new(),
                    path: Some(path),
                    filename: None,
                });
            }
        }
    }
    None
}

/// Resolve a WanGP media path to a real filesystem path. `@<x>` references are relative to
/// the WanGP root (`@outputs/a.mp4` -> `<root>/outputs/a.mp4`); plain paths are used as is.
fn resolve_wangp_path(p: &str, root: &Path) -> PathBuf {
    if let Some(rest) = p.strip_prefix('@') {
        // `@outputs/...` and `@documents/...` both hang off the WanGP root.
        root.join(rest)
    } else {
        PathBuf::from(p)
    }
}

/// Create an exclusive destination file, adding a numeric suffix when needed.
fn create_output_file(dir: &Path, filename: &str) -> Result<(PathBuf, File)> {
    let leaf = filename.rsplit(['/', '\\']).next().unwrap_or("");
    let safe = leaf
        .chars()
        .map(|ch| if ch.is_control() || [':', '/', '\\'].contains(&ch) { '_' } else { ch })
        .collect::<String>();
    let safe = if safe.is_empty() || safe == "." || safe == ".." { "wangp-output.bin" } else { &safe };
    let path = Path::new(safe);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("wangp-output");
    let ext = path.extension().and_then(|s| s.to_str());
    for suffix in 0..1000 {
        let name = match (suffix, ext) {
            (0, _) => safe.to_string(),
            (_, Some(ext)) => format!("{stem}-{suffix}.{ext}"),
            (_, None) => format!("{stem}-{suffix}"),
        };
        let dst = dir.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&dst) {
            Ok(file) => return Ok((dst, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Err(anyhow!("WanGP: could not reserve a unique output filename in {}", dir.display()))
}

struct PartialOutput {
    path: PathBuf,
    file: Option<File>,
    committed: bool,
}

impl Drop for PartialOutput {
    fn drop(&mut self) {
        // Close first so cleanup also works on Windows, where open files cannot be removed.
        self.file.take();
        if !self.committed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Download a completed output via WanGP's authorized binary MCP resource.
async fn materialize_output(m: &mut WanSession, v: &Value, config: &WanConfig) -> Result<Option<WanOutput>> {
    let Some(reference) = media_reference(v, &config.root) else { return Ok(None) };
    if let Some(path) = reference.path.as_ref().filter(|p| p.is_file()) {
        return Ok(Some(WanOutput { file_id: reference.file_id, path: path.clone() }));
    }

    let descriptor = m.call_tool(
        "wangp_session",
        json!({ "action": "create_file_download", "arguments": { "source": reference.source, "include_sha256": true } }),
    ).await?;
    let descriptor = parse_content_json(&descriptor)?;
    if descriptor.get("status").and_then(Value::as_str) == Some("error") {
        return Err(anyhow!("WanGP file download: {}", descriptor.get("error").and_then(Value::as_str).unwrap_or("transfer creation failed")));
    }
    let size = descriptor.get("size_bytes").and_then(Value::as_u64)
        .ok_or_else(|| anyhow!("WanGP file download metadata has no size_bytes"))?;
    let resource_uri = descriptor.get("resource_uri").and_then(Value::as_str)
        .ok_or_else(|| anyhow!("WanGP file download metadata has no resource_uri"))?;
    let uri_tail = resource_uri.strip_prefix("wangp://files/")
        .ok_or_else(|| anyhow!("WanGP returned unsupported download resource URI: {resource_uri}"))?;
    let token = uri_tail.split('/').next().filter(|token| !token.is_empty())
        .ok_or_else(|| anyhow!("WanGP returned malformed download resource URI: {resource_uri}"))?;
    let resource_root = format!("wangp://files/{token}");
    let chunk_bytes = descriptor.get("resource_chunk_bytes").and_then(Value::as_u64)
        .unwrap_or(8 * 1024 * 1024).clamp(1, 8 * 1024 * 1024);
    let filename = descriptor.get("filename").and_then(Value::as_str)
        .or(reference.filename.as_deref()).unwrap_or("wangp-output.bin");
    let output_dir = config.root.join("outputs");
    fs::create_dir_all(&output_dir)?;
    let (path, file) = create_output_file(&output_dir, filename)?;
    let mut partial = PartialOutput { path: path.clone(), file: Some(file), committed: false };
    let expected_sha = descriptor.get("sha256").and_then(Value::as_str).map(str::to_ascii_lowercase);
    let mut hasher = Sha256::new();
    let mut offset = 0_u64;
    while offset < size {
        let length = (size - offset).min(chunk_bytes);
        let uri = format!("{resource_root}/{offset}/{length}");
        let bytes = m.read_resource(&uri).await?;
        if bytes.len() as u64 != length {
            return Err(anyhow!("WanGP download returned {} bytes for requested range {offset}..{}, expected {length}", bytes.len(), offset + length));
        }
        partial.file.as_mut().expect("partial download file is open").write_all(&bytes)?;
        hasher.update(&bytes);
        offset += length;
    }
    partial.file.as_mut().expect("partial download file is open").flush()?;
    let actual_sha = format!("{:x}", hasher.finalize());
    if let Some(expected_sha) = expected_sha {
        if actual_sha != expected_sha {
            return Err(anyhow!("WanGP download SHA-256 mismatch: expected {expected_sha}, got {actual_sha}"));
        }
    }
    partial.file.take();
    partial.committed = true;
    let file_id = if reference.file_id.is_empty() {
        descriptor.get("media_id").or_else(|| descriptor.get("file_id")).and_then(Value::as_str).unwrap_or("").to_string()
    } else {
        reference.file_id
    };
    Ok(Some(WanOutput { file_id, path }))
}

/// WAN bridge config from Settings.
pub fn wan_config_from_settings(s: &Settings) -> WanConfig {
    WanConfig {
        root: Path::new(&s.wangp_root).to_path_buf(),
        model: s.wangp_model.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config() {
        let s = crate::config::Settings::default();
        let c = wan_config_from_settings(&s);
        assert_eq!(c.model, "t2v_1.3B");
        assert_eq!(c.root, PathBuf::new());
    }

    #[test]
    fn first_text_picks_text_block() {
        let c = json!([{"type":"text","text":"hi"},{"type":"image","data":"x"}]);
        assert_eq!(first_text(&c), "hi");
        assert_eq!(first_text(&json!([{}])), "");
    }

    #[test]
    fn resolves_outputs_prefix() {
        // Compare with root.join(...) so the assertion matches the platform separator (CI runs on macOS).
        let root = Path::new("wangp-root");
        assert_eq!(resolve_wangp_path("@outputs/a.mp4", root), root.join("outputs/a.mp4"));
        // An absolute path (no "@") is passed through verbatim.
        assert_eq!(resolve_wangp_path("abs/x.mp4", root), PathBuf::from("abs/x.mp4"));
    }

    #[test]
    fn media_reference_reads_real_http_shape() {
        // Shape observed from WanGP over streamable-http (SPARK, 2026-11-30):
        // result.result.gallery_items[0] carries media_id + "@outputs/..." path.
        let root = Path::new("wangp-root");
        let payload = json!({
            "done": true,
            "result": {
                "gallery_items": [{
                    "media_id": "visual:eaaa2673946e",
                    "media_type": "video",
                    "path": "@outputs/2026-11-30-14h37m51s_seed693601079_a red fox in snow.mp4",
                    "frame_count": 9, "fps": 16
                }]
            }
        });
        let r = media_reference(&payload, root).expect("reference");
        assert_eq!(r.file_id, "visual:eaaa2673946e");
        assert_eq!(r.source, "visual:eaaa2673946e");
        // root.join(...) so the expected path uses the platform separator (CI runs on macOS).
        assert_eq!(r.path, Some(root.join("outputs/2026-11-30-14h37m51s_seed693601079_a red fox in snow.mp4")));
    }

    /// Live reference run against a real WanGP server (ignored by default). Run with a
    /// server already up: `WAN_HTTP_URL=http://127.0.0.1:7870/mcp cargo test -p nexusvl-core wan_generate_live -- --ignored --nocapture`
    #[tokio::test]
    #[ignore]
    async fn wan_generate_live() {
        let settings = WanGenerateSettings {
            model_type: "t2v_1.3B".into(),
            prompt: "a red fox in snow".into(),
            wait: true,
            timeout_s: Some(900),
            event_limit: 5,
            resolution: "480x272".into(),
            video_length: 9,
            num_inference_steps: 4,
            seed: -1,
        };
        let cfg = WanConfig::default();
        let toolbox = crate::tools::Toolbox::from_settings(&crate::config::Settings::default(), None, None);
        let t0 = std::time::Instant::now();
        let r = wan_generate(&settings, &cfg, &toolbox).await.expect("wan_generate");
        let secs = t0.elapsed().as_secs_f64();
        eprintln!("wan_generate live: job_id={} output={:?} in {secs:.1}s", r.job_id, r.output);
        assert!(!r.job_id.is_empty(), "job_id must be non-empty");
        let out = r.output.expect("output expected on a successful run");
        assert!(out.path.is_file(), "output file must exist: {:?}", out.path);
        assert_eq!(out.path.extension().and_then(|e| e.to_str()), Some("mp4"));
    }
}
