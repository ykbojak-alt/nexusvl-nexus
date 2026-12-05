//! Line-delimited JSON IPC to a recorder sidecar process (stdin commands, stdout events).
//!
//! Same shape as the old WanGP stdio bridge (removed in W-071; the ComfyUI
//! runner lives in nexusvl-core `comfyui.rs`): spawn with
//! piped stdio, `kill_on_drop`, drain stderr on a task so a full pipe can't deadlock the
//! child, and skip stdout lines that aren't JSON (banners, progress noise).

use crate::model::{RecorderCommand, RecorderEvent};
use anyhow::{anyhow, Result};
use serde_json::Value;
use std::path::Path;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::Command;

/// The command channel: whatever the sidecar reads commands from (a child stdin in
/// production, an in-memory duplex end in tests).
type In = Box<dyn AsyncWrite + Unpin + Send>;
/// The event channel: whatever the sidecar writes events to (child stdout / duplex).
type Out = Box<dyn AsyncRead + Unpin + Send>;

pub struct Sidecar {
    stdin: In,
    lines: tokio::io::Lines<BufReader<Out>>,
    /// Owner of the spawned process: kept alive so `kill_on_drop` reaps it with the session.
    #[allow(dead_code)]
    child: Option<tokio::process::Child>,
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
        crate::no_window_tokio(&mut c);
        let mut child = c
            .spawn()
            .map_err(|e| anyhow!("recorder: couldn't start {}: {e}", bin.display()))?;

        let stdin = child.stdin.take().expect("stdin piped");
        let stdout = child.stdout.take().expect("stdout piped");
        let lines = BufReader::new(Box::new(stdout) as Out);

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

        Ok(Sidecar { stdin: Box::new(stdin), lines: lines.lines(), child: Some(child) })
    }

    /// Test constructor: the same protocol over in-memory streams, no child process.
    /// `stdin` receives what `send` writes; `stdout` is where `next_event` reads.
    #[cfg(test)]
    fn from_io(stdin: In, stdout: Out) -> Self {
        Sidecar { stdin, lines: BufReader::new(stdout).lines(), child: None }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::RecordingSpec;
    use tokio::io::{duplex, AsyncBufReadExt, AsyncWriteExt};

    /// A Sidecar wired to in-memory duplex ends. Returns (sidecar, cmd_peer, ev_peer):
    /// the test writes events into `ev_peer` and reads commands from `cmd_peer`.
    fn rig() -> (Sidecar, tokio::io::DuplexStream, tokio::io::DuplexStream) {
        let (cmd_tx, cmd_rx) = duplex(64 * 1024);
        let (ev_tx, ev_rx) = duplex(64 * 1024);
        (Sidecar::from_io(Box::new(cmd_tx), Box::new(ev_rx)), cmd_rx, ev_tx)
    }

    async fn feed(ev: &mut tokio::io::DuplexStream, s: &str) {
        ev.write_all(s.as_bytes()).await.unwrap();
        ev.flush().await.unwrap();
    }

    #[tokio::test]
    async fn noise_blanks_and_non_json_lines_are_skipped() {
        let (mut sc, _cmd, mut ev) = rig();
        feed(&mut ev, "capptivo recorder v1.0.4\n\n   \nnot json at all\n{\"event\":\"progress\",\"pct\":10.0,\"note\":\"warming\"}\n{\"event\":\"started\",\"at\":1234}\n").await;
        // next_event returns Progress as a real event; only roundtrip skips it.
        match sc.next_event().await.unwrap() {
            RecorderEvent::Progress { pct, .. } => assert_eq!(pct, 10.0),
            other => panic!("expected progress, got {other:?}"),
        }
        match sc.next_event().await.unwrap() {
            RecorderEvent::Started { at } => assert_eq!(at, 1234),
            other => panic!("expected started, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn valid_json_that_is_not_an_event_is_an_error() {
        let (mut sc, _cmd, mut ev) = rig();
        feed(&mut ev, "{\"event\":\"mystery\"}\n").await;
        let e = sc.next_event().await.unwrap_err();
        assert!(e.to_string().contains("bad event line"), "{e}");

        let (mut sc, _cmd, mut ev) = rig();
        feed(&mut ev, "{\"event\":\"started\"}\n").await; // missing `at`
        assert!(sc.next_event().await.is_err());

        let (mut sc, _cmd, mut ev) = rig();
        feed(&mut ev, "42\n").await; // JSON, but not an event object
        assert!(sc.next_event().await.is_err());
    }

    #[tokio::test]
    async fn eof_is_an_error() {
        let (mut sc, _cmd, ev) = rig();
        drop(ev); // sidecar stdout closes with no events at all
        let e = sc.next_event().await.unwrap_err();
        assert!(e.to_string().contains("closed stdout"), "{e}");
    }

    #[tokio::test]
    async fn a_line_split_across_reads_still_parses() {
        let (mut sc, _cmd, mut ev) = rig();
        ev.write_all(b"{\"event\":\"sta").await.unwrap();
        tokio::task::yield_now().await;
        ev.write_all(b"rted\",\"at\":77}\n").await.unwrap();
        ev.flush().await.unwrap();
        match sc.next_event().await.unwrap() {
            RecorderEvent::Started { at } => assert_eq!(at, 77),
            other => panic!("expected started, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn roundtrip_sends_command_and_skips_progress() {
        let (mut sc, cmd_peer, mut ev) = rig();
        feed(
            &mut ev,
            "{\"event\":\"progress\",\"pct\":10.0}\n{\"event\":\"progress\",\"pct\":90.0}\n{\"event\":\"started\",\"at\":5}\n",
        )
        .await;
        let ev_out = sc.roundtrip(&RecorderCommand::Start { spec: RecordingSpec::default() }).await.unwrap();
        assert!(matches!(ev_out, RecorderEvent::Started { at: 5 }));

        // The command went out as one JSON line on stdin.
        let mut line = String::new();
        let mut peer = BufReader::new(cmd_peer);
        tokio::time::timeout(std::time::Duration::from_secs(2), peer.read_line(&mut line)).await.unwrap().unwrap();
        let v: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
        assert_eq!(v["cmd"], "start");
        assert!(v["spec"].is_object(), "spec is always sent, even when default: {v}");
    }
}
