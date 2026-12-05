// Portions derived from ObsLite (MIT), Copyright its authors.
// https://github.com/25Dark25/ObsLite — see THIRD_PARTY_NOTICES.md.
// backend/linux/mod.rs in NexusVL (AGPL-3.0-or-later).

//! Linux native capture backend (W-L1): xdg-desktop-portal ScreenCast →
//! PipeWire → GStreamer `pipewiresrc` → appsink → [`RawFrame`]s.
//!
//! - [`portal`] — portal session (source picker, restore token, PipeWire fd).
//! - [`LinuxBackend`] — [`CaptureBackend`] impl; video only (audio is W-L2,
//!   camera overlay is W-L3).
//!
//! Reference: ObsLite `src/linux/` (MIT) and the porting plan at
//! `docs/research/nexusvl-linux-backend.md`.

mod audio;
mod capture;
mod portal;

pub use capture::LinuxBackend;
