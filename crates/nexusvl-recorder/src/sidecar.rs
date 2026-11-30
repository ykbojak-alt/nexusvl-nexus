//! Line-delimited JSON IPC to a recorder sidecar process (stdin commands, stdout events).
//!
//! Same shape as the WanGP stdio bridge in nexusvl-core (`engine/wan.rs`): spawn with
//! piped stdio, `kill_on_drop`, drain stderr on a task so a full pipe can't deadlock the
//! child, and skip stdout lines that aren't JSON (banners, progress noise).

use crate::model::{RecorderCommand, RecorderEvent};
use anyhow::{anyhow, Result};
use serde_json::Value;
use std::path::Path;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

pub struct Sidecar {
    stdin: tokio::process::ChildStdin,
    lines: tokio::io::Lines<BufReader<tokio::process::ChildStdout>>,
    /// Owner of the spawned process: kept alive so `kill_on_drop` reaps it with the session.
    #[allow(dead_code)]
    child: tokio::process::Child,
}

impl Sidecar {
    /// Spawn `<bin>` and wire stdin/stdout. The binary is expected to read JSON commands
    /// on stdin and emit `RecorderEvent` JSON lines on stdout.
    pub async fn spawn(bin: &Path) -> Result<Self> {
        let mut c = Command::new(bin);
        c.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = c
            .spawn()
            .map_err(|e| anyhow!("recorder: couldn't start {}: {e}", bin.display()))?;

        let stdin = child.stdin.take().expect("stdin piped");
        let stdout = child.stdout.take().expect("stdout piped");
        let lines = BufReader::new(stdout).lines();

        // A sidecar that logs verbosely to stderr would block once the pipe fills;
        // drain it on a background task (trace level) instead of deadlocking.
        if let Some(stderr) = child.stderr.take() {
            tokio::spawn(async move {
                use tokio::io::AsyncReadExt;
                let mut err = stderr;
                let mut chunk = [0u8; 4096];
                loop {
                    match err.read(&mut chunk).await {
                        Ok(0) => break,
                        Ok(n) => tracing::trace!(target: "recorder.stderr", "{}", String::from_utf8_lossy(&chunk[..n]).trim_end()),
                        Err(_) => break,
                    }
                }
            });
        }

        Ok(Sidecar { stdin, lines, child })
    }

    pub async fn send(&mut self, cmd: &RecorderCommand) -> Result<()> {
        let mut s = serde_json::to_string(cmd).map_err(|e| anyhow!("recorder: serialization: {e}"))?;
        s.push('\n');
        self.stdin.write_all(s.as_bytes()).await.map_err(|e| anyhow!("recorder: write to stdin: {e}"))?;
        self.stdin.flush().await.map_err(|e| anyhow!("recorder: flush stdin: {e}"))?;
        Ok(())
    }

    /// Next RecorderEvent from stdout. Non-JSON lines (banners, noise) are skipped;
    /// EOF or a JSON line that doesn't parse as an event is an error.
    pub async fn next_event(&mut self) -> Result<RecorderEvent> {
        loop {
            let line = self
                .lines
                .next_line()
                .await
                .map_err(|e| anyhow!("recorder: failed to read stdout: {e}"))?
                .ok_or_else(|| anyhow!("recorder: sidecar closed stdout"))?;
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            return serde_json::from_value(v).map_err(|e| anyhow!("recorder: bad event line: {e}"));
        }
    }

    /// Send a command and wait for the terminal event (Started / Stopped / Failed).
    /// Progress events are skipped — callers that want them poll `next_event` themselves.
    pub async fn roundtrip(&mut self, cmd: &RecorderCommand) -> Result<RecorderEvent> {
        self.send(cmd).await?;
        loop {
            match self.next_event().await? {
                ev @ (RecorderEvent::Started { .. } | RecorderEvent::Stopped { .. } | RecorderEvent::Failed { .. }) => return Ok(ev),
                RecorderEvent::Progress { .. } => continue,
            }
        }
    }
}
