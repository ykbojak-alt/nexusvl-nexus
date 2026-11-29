/// W26/W27: WAN-мост (WanGP) — связь NexusVL с WanGP-сервером через Python subprocess + MCP stdio.
/// Запуск: <python> <wgp.py> --mcp --mcp-transport stdio
/// Протокол: JSON-RPC 2.0 поверх stdio (newline-delimited). Сессия:
///   initialize → tools/list → tools/call wangp_generate (wait=true) → wangp_session(action=get_job)
/// → wangp_io (download-карточка) или путь из результата. WanGP Community License 2.0: интеграция
/// бесплатная, credit «Made with WanGP» нужен только при продаже выходов (см. THIRD_PARTY_NOTICES.md).

use crate::config::Settings;
use crate::tools::Toolbox;
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

/// Параметры submit-джоба.
#[derive(Debug, Clone, Serialize)]
pub struct WanGenerateSettings {
    pub model_type: String,
    pub prompt: String,
    pub wait: bool,
    pub timeout_s: Option<u64>,
    pub event_limit: u32,
}

/// Ответ от wangp_generate.
#[derive(Debug, Clone)]
pub struct WanGenerateResponse {
    pub job_id: String,
    pub queued: bool,
}

/// Конфигурация WAN-моста.
#[derive(Debug, Clone)]
pub struct WanConfig {
    /// Корень WAN2-репозитория: F:\WAN2
    pub root: PathBuf,
    /// Модель по умолчанию: t2v_nexus_1.3B
    pub model: String,
}

impl WanConfig {
    pub fn default() -> Self {
        WanConfig {
            root: PathBuf::from(r"F:\WAN2"),
            model: "t2v_nexus_1.3B".into(),
        }
    }

    /// Python-интерпретатор и wgp.py из корня. Слой-переопределения для тестов: WAN_PYTHON / WAN_WGP.
    fn paths(&self) -> (String, String) {
        let python = std::env::var("WAN_PYTHON")
            .or_else(|_| std::env::var("WAN_WGP_PYTHON"))
            .unwrap_or_else(|_| "python3".into());
        // wgp.py лежит в корне; WAN_WGP — полный путь (тесты используют мок-скрипт)
        let wgp = std::env::var("WAN_WGP").unwrap_or_else(|_| self.root.join("wgp.py").to_string_lossy().into_owned());
        (python, wgp)
    }
}

/// Ответ от poll: фаза, шаг, total.
#[derive(Debug, Clone)]
pub struct WanProgress {
    pub phase: String,
    pub step: i64,
    pub total: i64,
}

/// Результат выполнения джоба (файл/путь).
#[derive(Debug, Clone)]
pub struct WanOutput {
    pub file_id: String,
    pub path: PathBuf,
}

/// Ответ от job (ProgressUpdate).
#[derive(Debug, Clone)]
pub struct WanJobResult {
    pub job_id: String,
    pub progress: Option<WanProgress>,
    pub output: Option<WanOutput>,
}

/// Одна сессия MCP-stdio: запускает wgp.py, делает initialize, дальше — tools/call.
struct WanMcp {
    stdin: tokio::process::ChildStdin,
    lines: BufReader<tokio::process::ChildStdout>,
    next_id: u64,
    pub child: crate::tools::Proc,
}

impl WanMcp {
    /// Запустить wgp.py и пройти handshake (initialize → notifications/initialized).
    async fn connect(config: &WanConfig, box_tools: &Toolbox) -> Result<Self> {
        let (python, wgp) = config.paths();
        // wgp.py — чужой скрипт (не наш инструмент), запускать напрямую; интерпретатор
        // берём из Toolbox, если он его знает, иначе по умолчанию.
        let python = box_tools
            .path(crate::tools::Tool::Python)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or(python);

        let mut c = Command::new(&python)
            .arg(&wgp)
            .arg("--mcp")
            .arg("--mcp-transport")
            .arg("stdio")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        let _ = wgp; // path used above
        let mut child = crate::tools::spawn(&mut c).map_err(|e| {
            crate::errors::Tagged {
                tag: "WAN_FAILED".into(),
                failure: crate::errors::Failure::new(
                    crate::errors::ErrorCode::Tool,
                    crate::tr!("WanGP 无法启动 (wgp.py / Python)"),
                    format!("WanGP: wgp.py 不能启动: {e} (根目录 {wgp}, 解释器 {python})"),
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
            return Err(anyhow!("WanGP: initialize не вернул serverInfo"));
        }
        // notifications/initialized (без id)
        m.notify("notifications/initialized", json!({})).await?;
        Ok(m)
    }

    /// Отправить request (с id) и дождаться ответа с тем же id.
    async fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        let msg = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.send(msg).await?;
        loop {
            let line = self.lines.next_line().await.map_err(|e| anyhow!("WanGP: не удалось прочитать stdout: {e}"))?;
            let line = match line {
                Some(l) => l,
                None => return Err(anyhow!("WanGP: сервер закрыл stdout без ответа на {method}")),
            };
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let v: Value = serde_json::from_str(line).map_err(|e| anyhow!("WanGP: не-JSON строка от сервера ({e}): {line}"))?;
            match v.get("id").and_then(Value::as_u64) {
                Some(x) if x == id => {
                    if let Some(err) = v.get("error") {
                        return Err(anyhow!(
                            "WanGP {method}: {}",
                            err.get("message").and_then(Value::as_str).unwrap_or("ошибка без текста")
                        ));
                    }
                    return Ok(v.get("result").cloned().unwrap_or(Value::Null));
                }
                _ => continue, // чужие id / notifications — пропустить
            }
        }
    }

    /// Отправить notification (без id, без ответа).
    async fn notify(&mut self, method: &str, params: Value) -> Result<()> {
        let msg = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        self.send(msg).await
    }

    async fn send(&mut self, msg: Value) -> Result<()> {
        let mut s = serde_json::to_string(&msg).map_err(|e| anyhow!("WanGP: сериализация: {e}"))?;
        s.push('\n');
        self.stdin.write_all(s.as_bytes()).await.map_err(|e| anyhow!("WanGP: запись в stdin: {e}"))?;
        self.stdin.flush().await.map_err(|e| anyhow!("WanGP: flush stdin: {e}"))?;
        Ok(())
    }

    /// tools/call на конкретный инструмент.
    async fn call_tool(&mut self, name: &str, args: Value) -> Result<Value> {
        let r = self
            .request(
                "tools/call",
                json!({ "name": name, "arguments": args }),
            )
            .await?;
        // MCP tools/call → { content: [ { type:"text", text:"<json>" } ], isError?: bool }
        if r.get("isError").and_then(Value::as_bool).unwrap_or(false) {
            return Err(anyhow!("WanGP {name}: {}", r.get("content").and_then(|c| first_text(c)).unwrap_or_else(|| "ошибка без текста".into())));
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

/// Текст внутри content[0].text — у WanGP это JSON, распарсим.
fn parse_content_json(content: &Value) -> Result<Value> {
    let txt = first_text(content);
    if txt.is_empty() {
        Ok(Value::Null)
    } else {
        serde_json::from_str(&txt).map_err(|e| anyhow!("WanGP: content не JSON ({e}): {txt}"))
    }
}

/// tools/list: сколько инструментов и их имена.
pub async fn wan_tools(config: &WanConfig, box_tools: &Toolbox) -> Result<Vec<String>> {
    let mut m = WanMcp::connect(config, box_tools).await?;
    let r = m.request("tools/list", json!({})).await?;
    Ok(r.get("tools").and_then(Value::as_array).map(|a| {
        a.iter()
            .filter_map(|t| t.get("name").and_then(Value::as_str).map(String::from))
            .collect()
    }).unwrap_or_default())
}

/// Запустить генерацию: wangp_generate (wait=true) и вернуть результат (job_id + путь к выходу).
///
/// Сессия MCP живёт на время всего вызова (один запуск wgp.py, один handshake), чтобы не держать
/// процесс и не трогать пользовательский WanGP UI. При падении — ошибка, процесс кончит (kill_on_drop).
pub async fn wan_generate(settings: &WanGenerateSettings, config: &WanConfig, box_tools: &Toolbox) -> Result<WanJobResult> {
    let mut m = WanMcp::connect(config, box_tools).await?;

    // timeout_s ограничивает ожидание, не отменяет джоб (как в описании wangp_generate у WanGP).
    let gen = m
        .call_tool(
            "wangp_generate",
            json!({
                "settings": {
                    "model_type": settings.model_type,
                    "prompt": settings.prompt,
                    "wait": settings.wait,
                },
                "wait": true,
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

    // Если wait=true и djob завершил — ищем выход: media/путь из результата, иначе get_job.
    let mut output: Option<WanOutput> = media_output(&payload, config);
    if output.is_none() && !job_id.is_empty() {
        if let Ok(job) = m
            .call_tool("wangp_session", json!({ "action": "get_job", "arguments": { "job_id": job_id } }))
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

/// Извлечь выход (media id / путь) из результата генерации.
fn media_output(v: &Value, config: &WanConfig) -> Option<WanOutput> {
    // Варианты форм: { "media_id": ..., "path": ... } / { "outputs": [ ... ] } / media-array.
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

/// Конфиг WAN-моста по умолчанию из Settings.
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
