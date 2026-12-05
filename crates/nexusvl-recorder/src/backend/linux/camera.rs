// Portions derived from ObsLite (MIT), Copyright its authors.
// https://github.com/25Dark25/ObsLite — see THIRD_PARTY_NOTICES.md.
// backend/linux/camera.rs in NexusVL (AGPL-3.0-or-later).

//! Camera portal presence check (W-L3 safe subset).
//!
//! The Camera portal's `IsPresent` is a read-only D-Bus query — it reports
//! whether the system has any camera WITHOUT prompting the user (unlike
//! `RequestAccess`, which pops the consent dialog and therefore must only
//! run when the user actually starts a camera capture).
//!
//! Scope note: this is deliberately presence-only. The camera *capture*
//! lane — `RequestAccess` → `OpenPipeWireRemote` fd → `pipewiredeviceprovider`
//! node enumeration → `pipewiresrc` → `camera.mp4` ingest — needs a
//! `face_cam` → `CaptureConfig` plumbing and a finalize-time
//! `attach_camera` call that don't exist on ANY native backend yet (the
//! Windows WGC backend returns `Ok(vec![])` for `list_devices` too, "camera
//! PiP is R3+"). That's the backlog item; see `DEVIN-wl3.md`.

use ashpd::desktop::camera::Camera;

/// Whether the Camera portal reports any camera device. Never prompts;
/// every failure mode (no portal, no session bus, portal error) degrades
/// to `false` — callers treat "unknown" as "no camera".
pub fn present() -> bool {
    pollster::block_on(async {
        let camera = Camera::new().await?;
        camera.is_present().await
    })
    .unwrap_or(false)
}
