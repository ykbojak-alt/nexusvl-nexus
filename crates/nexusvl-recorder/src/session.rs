//! Tauri-free recorder session state machine (W-REC-R0).
//!
//! Mirrors Capptivo's `RecorderController` phases without any UI dependency:
//! `Idle → Recording → Stopping`, with `Failed` as the error sink. The desktop
//! commands layer maps phases onto recorder events/progress.

use crate::backend::{CaptureBackend, CaptureHandle};
use crate::model::CaptureConfig;
use anyhow::{anyhow, Result};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use tokio::sync::mpsc;

/// Session lifecycle phase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionPhase {
    Idle,
    /// `backend.start()` in flight.
    Prepare,
    Recording { started_at: i64 },
    /// `stop()` in flight — encoder flushing.
    Finalizing,
    Failed { message: String },
}

/// Owns one [`CaptureBackend`] and at most one live [`CaptureHandle`].
/// All methods are `&mut self` — a session is single-owner by design.
pub struct CaptureSession {
    backend: Arc<dyn CaptureBackend>,
    handle: Option<CaptureHandle>,
    phase: SessionPhase,
    /// Frames consumed by the caller (for stats on stop).
    frames_seen: u64,
}

/// What [`CaptureSession::stop`] reports back to the caller.
#[derive(Debug, Clone)]
pub struct SessionStats {
    pub frames_seen: u64,
    pub frames_dropped: u64,
    pub notice: Option<String>,
}

impl CaptureSession {
    pub fn new(backend: Arc<dyn CaptureBackend>) -> Self {
        CaptureSession { backend, handle: None, phase: SessionPhase::Idle, frames_seen: 0 }
    }

    pub fn phase(&self) -> &SessionPhase {
        &self.phase
    }

    pub fn is_recording(&self) -> bool {
        matches!(self.phase, SessionPhase::Recording { .. })
    }

    /// Begin capture. Errors leave the session in `Failed` (or `Idle` if the
    /// backend refused before allocating anything).
    pub async fn start(&mut self, config: &CaptureConfig) -> Result<()> {
        if !matches!(self.phase, SessionPhase::Idle | SessionPhase::Failed { .. }) {
            return Err(anyhow!("recorder: session is {:?}", self.phase));
        }
        self.phase = SessionPhase::Prepare;
        match self.backend.start(config) {
            Ok(mut handle) => {
                // Take the frames receiver out so callers can poll it while we
                // hold the handle — keeps `next_frame` non-blocking on &mut self.
                self.phase = SessionPhase::Recording { started_at: now_ms() };
                // Store handle; frames are pulled via take_frames().
                let _ = &mut handle;
                self.handle = Some(handle);
                Ok(())
            }
            Err(e) => {
                self.phase = SessionPhase::Failed { message: e.to_string() };
                Err(e)
            }
        }
    }

    /// Borrow the live frame receiver (None when not recording).
    pub fn frames(&mut self) -> Option<&mut mpsc::Receiver<crate::backend::RawFrame>> {
        self.handle.as_mut().map(|h| &mut h.frames)
    }

    /// Stop capture and report stats. Safe to call when not recording (error).
    pub async fn stop(&mut self) -> Result<SessionStats> {
        if !matches!(self.phase, SessionPhase::Recording { .. } | SessionPhase::Prepare) {
            return Err(anyhow!("recorder: nothing is recording"));
        }
        self.phase = SessionPhase::Finalizing;
        let handle = self.handle.take().ok_or_else(|| anyhow!("recorder: capture handle missing"))?;
        let dropped = handle.dropped_frames();
        let notice = handle.notice.clone();
        drop(handle); // Drop runs CaptureHandle::stop → backend teardown.
        self.phase = SessionPhase::Idle;
        Ok(SessionStats { frames_seen: self.frames_seen, frames_dropped: dropped, notice })
    }

    /// Record that the caller consumed a frame (stats only).
    pub fn note_frame(&mut self) {
        self.frames_seen += 1;
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Shared drop-counter helper for backend implementations.
pub fn new_drop_counter() -> Arc<AtomicU64> {
    Arc::new(AtomicU64::new(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::CaptureBackend;
    use crate::mock::MockBackend;

    #[tokio::test]
    async fn session_lifecycle_with_mock_backend() {
        let backend = Arc::new(MockBackend::default());
        let mut session = CaptureSession::new(backend);
        assert_eq!(session.phase(), &SessionPhase::Idle);

        session.start(&CaptureConfig::default()).await.unwrap();
        assert!(session.is_recording());

        // Pull a few frames through the session.
        let mut got = 0;
        for _ in 0..3 {
            let frame = match session.frames() {
                Some(rx) => rx.recv().await,
                None => None,
            };
            if frame.is_some() {
                session.note_frame();
                got += 1;
            }
        }
        assert_eq!(got, 3);

        // Double start rejected.
        assert!(session.start(&CaptureConfig::default()).await.is_err());

        let stats = session.stop().await.unwrap();
        assert_eq!(stats.frames_seen, 3);
        assert_eq!(session.phase(), &SessionPhase::Idle);
        assert!(session.stop().await.is_err());
    }

    #[tokio::test]
    async fn session_failed_backend_lands_in_failed_phase() {
        struct Dead;
        impl CaptureBackend for Dead {
            fn name(&self) -> &'static str { "dead" }
            fn is_supported(&self) -> bool { true }
            fn has_permission(&self) -> bool { true }
            fn request_permission(&self) -> Result<()> { Ok(()) }
            fn list_sources(&self, _t: bool) -> Result<Vec<crate::model::CaptureSource>> { Ok(vec![]) }
            fn start(&self, _c: &CaptureConfig) -> Result<CaptureHandle> {
                Err(anyhow!("no display"))
            }
        }
        let mut session = CaptureSession::new(Arc::new(Dead));
        assert!(session.start(&CaptureConfig::default()).await.is_err());
        assert!(matches!(session.phase(), SessionPhase::Failed { .. }));
        // Failed sessions may retry.
        session.start(&CaptureConfig::default()).await.unwrap_err();
    }
}
