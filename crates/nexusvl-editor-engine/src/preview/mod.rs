//! E4 — Live preview parity runtime (ARCH-wede4implspec.md + delta D1–D6).
//!
//! Engine-side contracts and orchestration for previewing the same
//! [`crate::document::RenderDocument`] that export renders. See the
//! module docs for the full pipeline; this file grows per PR slice.

pub mod cache;
pub mod clock;
pub mod degrade;
pub mod scheduler;
pub mod scene_compositor;
pub mod surface;

pub use cache::{CacheKey, CacheLimits, CacheStats, CachedFrame, FrameCache, QualityTier};
pub use clock::{ClockState, PlaybackClock, PlaybackEvent};
pub use degrade::{DegradeController, DegradeLevel};
pub use scheduler::{DecodedFrame, DecodeScheduler, DecodedRaw, FrameDecoder, PriorityDecodeScheduler};
pub use scene_compositor::SceneCompositor;
pub use surface::{BitmapSurface, PreviewSurface, SurfaceKind};
