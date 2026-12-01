//! Windows native capture backend (W-REC-R1): WGC frames + cpal audio.
//!
//! - [`WgcBackend`] — windows-capture 2.x (Windows.Graphics.Capture) for
//!   displays and windows, BGRA8 frames timestamped against the shared epoch.
//! - [`audio`] — cpal loopback (system mix via input-on-output-device) and
//!   cpal microphone, f32le chunks timestamped per PoC/reference pattern.
//!
//! Reference: CODEX `rec-sync-reference/main.rs` + `CODEX-wrecproto.md` /
//! `CODEX-wrecaudio.md` (both proven on this machine).

pub mod cursor;
mod audio;
mod wgc;

pub use wgc::WgcBackend;
