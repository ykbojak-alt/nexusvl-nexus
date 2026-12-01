//! NexusVL. (Tauri), MCP Server. 
//!
//! (yt-dlp, ffmpeg, aria2, faster-whisper), 
//!. 

pub mod agent;
pub mod categorize;
// (desktop feature), , Cargo.toml
#[cfg(feature = "desktop")]
pub mod api;
pub mod clipboard;
pub mod config;
pub mod detect;
pub mod douyin;
pub mod engine;
pub mod errors;
pub mod ffmpeg;
pub mod i18n;
pub mod library;
pub mod llm;
pub mod login;
// (desktop feature), , Cargo.toml
#[cfg(feature = "desktop")]
pub mod mcp;
pub mod model;
// (desktop feature), , Cargo.toml
#[cfg(feature = "desktop")]
pub mod native_host;
pub mod net;
pub mod presets;
pub mod probe;
pub mod queue;
pub mod recorder;
pub mod recordings;
pub mod sample;
pub mod share;
// (axum), 
#[cfg(feature = "desktop")]
pub mod site;
pub mod sniff;
pub mod subtitle;
pub mod tasks;
pub mod tools;
pub mod tts;
pub mod updater;
pub mod util;
// , (), 
#[cfg(feature = "desktop")]
pub mod web;
pub mod webpage;
pub mod whisper_setup;

#[cfg(test)]
mod wan_probe;

pub use config::{Paths, Settings};
pub use model::*;
pub use queue::{Core, Options};
