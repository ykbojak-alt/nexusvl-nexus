// Portions derived from ObsLite (MIT), Copyright its authors.
// https://github.com/25Dark25/ObsLite — see THIRD_PARTY_NOTICES.md.
// backend/linux/mod.rs in NexusVL (AGPL-3.0-or-later).

//! Linux native capture backend (W-L1): xdg-desktop-portal ScreenCast →
//! PipeWire → GStreamer `pipewiresrc` → appsink → [`RawFrame`]s.
//!
//! - [`portal`] — portal session (source picker, restore token, PipeWire fd).
//! - [`camera`] — Camera portal presence check (W-L3 safe subset; the
//!   capture lane itself is backlog — see `camera.rs` docs).
//! - [`LinuxBackend`] — [`CaptureBackend`] impl; video + audio (W-L1/W-L2).
//!   Camera overlay still needs a v2 ingest path (our camera input is
//!   file-based) — W-L3 remainder.
//!
//! Reference: ObsLite `src/linux/` (MIT) and the porting plan at
//! `docs/research/nexusvl-linux-backend.md`.

mod audio;
mod camera;
mod capture;
mod portal;

pub use audio::pulsesrc_available;
pub use capture::LinuxBackend;
