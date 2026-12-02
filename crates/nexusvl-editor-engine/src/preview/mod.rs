//! E4 — Live preview parity runtime (ARCH-wede4implspec.md + delta D1–D6).
//!
//! Engine-side contracts and orchestration for previewing the same
//! [`crate::document::RenderDocument`] that export renders:
//!
//! - [`clock`] — [`PlaybackClock`] state machine
//!   (`idle|ready|playing|paused|scrubbing|seeking|error`) with generation
//!   tokens so stale seek/scrub jobs lose.
//! - [`cache`] — [`FrameCache`]: LRU + protected playhead window + hard
//!   `maxFrames`/`maxCacheMb` caps + stats, keyed by canonical
//!   `document_rev` (N1 — [`RenderDocument::revision`], never reimplemented).
//! - [`scheduler`] — [`DecodeScheduler`] contract + priority scheduler over
//!   an injected [`FrameDecoder`] (ffmpeg impl + test mocks).
//! - [`degrade`] — deterministic degrade ladder (window → fps →
//!   full/half/quarter → pause decode-ahead) with stats/warnings.
//! - [`scene_compositor`] — CPU scene composer: background + screen base
//!   frame (fit or fill-crop from the E5 [`LayoutPlan`]) + camera PiP +
//!   overlay layer via the E3-B [`crate::gpu::GpuOverlayCompositor`] when
//!   `wgpu`+`glyphon` are compiled (same HIGH-2 contract/path family as
//!   export — see parity notes in the E4 report).
//! - [`session`] — [`PreviewSession`] orchestration: open/play/pause/
//!   seek/scrub/step/close, stale-job cancellation, events, stats.
//! - [`surface`] — [`PreviewSurface`] trait; [`BitmapSurface`] debug
//!   fallback (never parity truth) and `WgpuSurface` (feature `preview`).
//!
//! Everything except the `wgpu` surface compiles in the default build —
//! no mandatory GPU deps (accept §9).

pub mod audio;
pub mod cache;
pub mod clock;
pub mod degrade;
pub mod scheduler;
pub mod scene_compositor;
pub mod session;
pub mod surface;

pub use audio::{
    AudioDecoder, AudioDecoderSet, AudioDecoderSpec, AudioWindow, FfmpegAudioDecoder,
    SAMPLE_RATE as AUDIO_SAMPLE_RATE,
};
pub use cache::{CacheKey, CacheLimits, CacheStats, CachedFrame, FrameCache, QualityTier};
pub use clock::{ClockState, PlaybackClock, PlaybackEvent};
pub use degrade::{DegradeController, DegradeLevel};
pub use scheduler::{DecodedFrame, DecodeScheduler, DecodedRaw, FrameDecoder, PriorityDecodeScheduler};
pub use scene_compositor::SceneCompositor;
pub use session::{PreviewEvent, PreviewSession, PreviewSessionStats};
pub use surface::{BitmapSurface, PreviewSurface, SurfaceKind};
