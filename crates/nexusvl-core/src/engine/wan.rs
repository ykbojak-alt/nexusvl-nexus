/// W26/W27: WAN bridge (WanGP) — connection from NexusVL to WanGP server via Python subprocess + MCP stdio.
/// Launch: <python> <wgp.py> --mcp --mcp-transport stdio
/// Protocol: JSON-RPC 2.0 over stdio (newline-delimited). Session:
///   initialize -> tools/list -> tools/call wangp_generate (wait=true) -> wangp_session(action=get_job)
/// -> wangp_io (download card) or path from result. WanGP Community License 2.0: integration
/// is free, credit "Made with WanGP" required only when selling outputs (see THIRD_PARTY_NOTICES.md).

use crate::config::Settings;
use crate::tools::Toolbox;
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;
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
    /// WAN2 repository root: F:\WAN2
    pub root: PathBuf,
    /// Default model: t2v_nexus_1.3B
    pub model: String,
}

impl WanConfig {
    pub fn default() -> Self {
        WanConfig {
            root: PathBuf::from(r"F:\WAN2"),
            model: "t2v_nexus_1.3B".into(),
        }
    }

    /// Python interpreter and wgp.py from root. Override layer for tests: WAN_PYTHON / WAN_WGP.
    /// WanGP needs its own venv (F:\WAN2\env_uv) with torch/tqdm/etc — the system python lacks them.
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
    pub child: crate::tools::Proc,
}

impl WanMcp {
    /// Launch wgp.py and perform handshake (initialize -> notifications/initialized).
    async fn connect(config: &WanConfig, box_tools: &Toolbox) -> Result<Self> {
        let (python, wgp) = config.paths();
        // wgp.py is a foreign script (not our tool), launch directly; interpreter
        // taken from Toolbox if known, otherwise default.
        let python = box_tools
            .path(crate::tools::Tool::Python)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or(python);

        let python_exe = python.as_str();
        let mut c = Command::new(python_exe);
        c.arg(&wgp)
            .arg("--mcp")
            .arg("--mcp-transport")
            .arg("stdio")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        c.kill_on_drop(true);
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
        let mut lines = BufReader::new(stdout).lines();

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

/// Text inside content[0].text — at WanGP it's JSON, parse it.
fn parse_content_json(content: &Value) -> Result<Value> {
    let txt = first_text(content);
    if txt.is_empty() {
        Ok(Value::Null)
    } else {
        serde_json::from_str(&txt).map_err(|e| anyhow!("WanGP: content not JSON ({e}): {txt}"))
    }
}

/// tools/list: how many tools and their names.
pub async fn wan_tools(config: &WanConfig, box_tools: &Toolbox) -> Result<Vec<String>> {
    let mut m = WanMcp::connect(config, box_tools).await?;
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
    let mut m = WanMcp::connect(config, box_tools).await?;

    // timeout_s limits waiting, does not cancel the job (as per WanGP's wangp_generate description).
    let gen = m
        .call_tool(
            "wangp_generate",
            json!({
                // WanGP's wangp_generate takes the settings dict as "source"
                "source": {
                    "model_type": settings.model_type,
                    "prompt": settings.prompt,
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

    // If wait=true and job finished — look for output: media/path from result, otherwise get_job.
    let mut output: Option<WanOutput> = media_output(&payload, config);
    if output.is_none() && !job_id.is_empty() {
        if let Ok(job) = m
            .call_tool("wangp_get_job", json!({ "job_id": job_id }))
            .await
            .and_then(|r| parse_content_json(&r))
        {
            output = media_output(&job, config);
        }
    }

    Ok(WanJobResult {
        job_id,
        progress: None,
        output,
    })
}

/// Extract output (media id / path) from generation result.
fn media_output(v: &Value, config: &WanConfig) -> Option<WanOutput> {
    // Variant forms: { "media_id": ..., "path": ... } / { "outputs": [ ... ] } / media-array.
    if let Some(mid) = v.get("media_id").and_then(Value::as_str) {
        if let Some(p) = v.get("path").and_then(Value::as_str) {
            return Some(WanOutput { file_id: mid.into(), path: p.into() });
        }
        return Some(WanOutput {
            file_id: mid.into(),
            path: config.root.join("outputs"),
        });
    }
    if let Some(p) = v.get("path").and_then(Value::as_str) {
        return Some(WanOutput { file_id: String::new(), path: p.into() });
    }
    None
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
        assert_eq!(c.model, "t2v_nexus_1.3B");
        assert_eq!(c.root, PathBuf::from(r"F:\WAN2"));
    }

    #[test]
    fn first_text_picks_text_block() {
        let c = json!([{"type":"text","text":"hi"},{"type":"image","data":"x"}]);
        assert_eq!(first_text(&c), "hi");
        assert_eq!(first_text(&json!([{}])), "");
    }
}