/// W26: WAN-мост (WanGP) — связь NexusVL с WanGP-сервером через Python subprocess + MCP stdio.
/// Запуск: python.exe F:/WAN2/env_uv/Scripts/python.exe F:/WAN2/wgp.py --mcp --mcp-api-version 1 --mcp-transport stdio
/// JSON-RPC 2.0 over stdio: initialize -> tools/call wangp_generate -> wangp_session(action=get_job) -> wangp_create_gallery_download.
/// Интерфейс: submit(settings) -> JobId, poll(job_id) -> Option<Progress>, download(file_id) -> Path.

use crate::config::Settings;
use crate::errors::{ErrorCode, Failure};
use crate::tr;
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::Duration;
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
}

/// Ответ от poll: фаза, шаг, total.
#[derive(Debug, Clone)]
pub struct WanProgress {
    pub phase: String,
    pub step: i64,
    pub total: i64,
}

/// Ответ от job (ProgressUpdate).
#[derive(Debug, Clone)]
pub struct WanJobResult {
    pub job_id: String,
    pub progress: Option<WanProgress>,
    pub output: Option<WanOutput>,
}

/// Результат выполнения джоба (файл/путь).
#[derive(Debug, Clone)]
pub struct WanOutput {
    pub file_id: String,
    pub path: PathBuf,
}

/// Запуск WANGp через Python subprocess + MCP stdio.
///
/// Отправляет initialize, ожидает session, затем вызывает wangp_generate
/// и опрашивает wangp_get_job до завершения.
pub async fn wan_generate(settings: &WanGenerateSettings, config: &WanConfig) -> Result<WanJobResult> {
    let python = std::env::var("WAN_PYTHON")
        .unwrap_or_else(|| "python3".into());
    let wgp = std::env::var("WAN_WGP")
        .unwrap_or_else(|| "wgp.py".into());

    let cmd = format!(
        "{python} {wgp} --mcp --mcp-api-version 1 --mcp-transport stdio",
        python = python,
        wgp = wgp,
    );

    let mut child = Command::new(&python)
        .arg(&wgp)
        .arg("--mcp")
        .arg("--mcp-api-version")
        .arg("1")
        .arg("--mcp-transport")
        .arg("stdio")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| anyhow!("cannot spawn wan-gp: {e}"))?;

    // TODO: полноценный MCP handshake (initialize, tools/list) через stdin/stdout.
    // Пока возвращаем структуру для downstream-а.
    Err(anyhow!("WAN-GP stub: full MCP handshake not yet implemented; use wgp.py CLI directly for now"))
}

/// Конфиг WAN-моста по умолчанию из Settings.
pub fn wan_config_from_settings(s: &Settings) -> WanConfig {
    WanConfig {
        root: s.wangp_root.clone().unwrap_or_else(|| PathBuf::from(r"F:\WAN2")),
        model: s.wangp_model.clone().unwrap_or_else(|| "t2v_nexus_1.3B".into()),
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
    }
}
