//! Fake recorder sidecar for tests: same command/event surface as `Sidecar`, no process.
//!
//! `start` queues Started + a few Progress events; `stop` writes a small dummy file into
//! the mock directory and queues Stopped with its metadata — enough to exercise the whole
//! Recorder/commands/library pipeline without a real Capptivo install.

use crate::model::{RecorderCommand, RecorderEvent, Recording, RecordingSpec};
use anyhow::{anyhow, Result};
use std::collections::VecDeque;
use std::path::PathBuf;

pub(crate) fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

pub struct MockSidecar {
    /// Where the fake recording file is written.
    dir: PathBuf,
    events: VecDeque<RecorderEvent>,
    recording: bool,
    spec_seen: Option<RecordingSpec>,
}

impl MockSidecar {
    pub fn new(dir: PathBuf) -> Self {
        MockSidecar { dir, events: VecDeque::new(), recording: false, spec_seen: None }
    }

    pub fn spec_seen(&self) -> Option<&RecordingSpec> {
        self.spec_seen.as_ref()
    }

    async fn handle(&mut self, cmd: &RecorderCommand) -> Result<()> {
        match cmd {
            RecorderCommand::Start { spec } => {
                if self.recording {
                    return Err(anyhow!("recorder(mock): already recording"));
                }
                self.recording = true;
                self.spec_seen = Some(spec.clone());
                let at = now_ms();
                self.events.push_back(RecorderEvent::Started { at });
                for (i, pct) in [10.0, 45.0, 80.0].into_iter().enumerate() {
                    self.events.push_back(RecorderEvent::Progress { pct, note: Some(format!("mock step {}", i + 1)) });
                }
                Ok(())
            }
            RecorderCommand::Stop => {
                if !self.recording {
                    return Err(anyhow!("recorder(mock): nothing is recording"));
                }
                self.recording = false;
                let id = format!("mock-{}", now_ms());
                let path = self.dir.join(format!("{id}.mp4"));
                std::fs::create_dir_all(&self.dir)?;
                // A few hundred KB of plausible-looking bytes; content doesn't matter, only the file existing for import.
                let bytes = vec![0u8; 256 * 1024];
                std::fs::write(&path, &bytes)?;
                self.events.push_back(RecorderEvent::Stopped {
                    recording: Recording {
                        id,
                        path,
                        started_at: now_ms() - 5_000,
                        duration_ms: 5_000,
                        bytes: bytes.len() as u64,
                    },
                });
                Ok(())
            }
        }
    }

    pub async fn next_event(&mut self) -> Result<RecorderEvent> {
        self.events.pop_front().ok_or_else(|| anyhow!("recorder(mock): no pending events"))
    }

    /// Same call shape as `Sidecar::roundtrip`: run the command, return its terminal event.
    pub async fn roundtrip(&mut self, cmd: &RecorderCommand) -> Result<RecorderEvent> {
        self.handle(cmd).await?;
        loop {
            match self.next_event().await? {
                ev @ (RecorderEvent::Started { .. } | RecorderEvent::Stopped { .. } | RecorderEvent::Failed { .. }) => return Ok(ev),
                RecorderEvent::Progress { .. } => continue,
            }
        }
    }
}
