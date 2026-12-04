//! Media probing + ffmpeg invocation helpers.

pub mod ffmpeg;
pub mod filmstrip;
pub mod scenes;
pub mod waveform;

pub use ffmpeg::{probe, run_ffmpeg, run_ffmpeg_feed, run_ffmpeg_progress, FfmpegProgress, MediaInfo, Tools};
pub use filmstrip::thumbnails;
pub use waveform::{peaks, WaveformPeaks, BLOCK_MS, MAX_PEAKS};
