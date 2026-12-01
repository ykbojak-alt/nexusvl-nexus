//! Native in-process capture wiring for the desktop app (W-REC-R1-WIRE).
//!
//! The recorder crate ships a platform-independent pipeline
//! ([`nexusvl_recorder::NativePipeline`]) plus, behind its `wgc-capture`
//! feature, a Windows backend (WGC video + cpal loopback/mic). This module is
//! the desktop-side seam:
//!
//! - [`NativeSlot`] — Tauri-managed state holding at most one live
//!   [`NativeSession`], the native counterpart of `RecorderSlot` (sidecar).
//! - [`backend`] — returns the compiled-in platform backend, or `None` when
//!   the `native-recorder` cargo feature is off / the OS has no backend.
//!   Callers treat `None` as "use the sidecar/Capptivo flow" — the runtime
//!   `recorderEnabled` setting remains the second gate on top.
//!
//! Feature chain: `nexusvl-desktop/native-recorder` →
//! `nexusvl-recorder/wgc-capture` → `windows-capture` + `cpal` (Windows only).

use nexusvl_recorder::{CaptureBackend, NativeSession};
use std::sync::Arc;

/// At most one native recording at a time (same rule as the sidecar slot).
pub struct NativeSlot {
    pub session: tokio::sync::Mutex<Option<NativeSession>>,
}

impl Default for NativeSlot {
    fn default() -> Self {
        NativeSlot { session: tokio::sync::Mutex::new(None) }
    }
}

/// The native capture backend for this build+platform, or `None` when native
/// capture isn't compiled in / isn't supported — callers fall back to the
/// sidecar flow. Cheap to call; constructs a fresh stateless backend each time
/// (pipeline start is what actually allocates OS capture resources).
pub fn backend() -> Option<Arc<dyn CaptureBackend>> {
    backend_inner()
}

#[cfg(all(feature = "native-recorder", windows))]
fn backend_inner() -> Option<Arc<dyn CaptureBackend>> {
    let b: Arc<dyn CaptureBackend> = Arc::new(nexusvl_recorder::backend::windows::WgcBackend::new());
    b.is_supported().then_some(b)
}

#[cfg(not(all(feature = "native-recorder", windows)))]
fn backend_inner() -> Option<Arc<dyn CaptureBackend>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without the `native-recorder` feature (and on non-Windows even with it)
    /// there is no backend — the fallback contract the commands rely on.
    #[test]
    fn backend_absent_without_feature_or_platform() {
        #[cfg(not(all(feature = "native-recorder", windows)))]
        assert!(backend().is_none());
        // With the feature on Windows the backend exists and reports support;
        // that case is covered by the recorder crate's own WGC smoke test.
    }
}
