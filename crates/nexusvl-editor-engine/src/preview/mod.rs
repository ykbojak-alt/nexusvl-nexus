//! E4 — Live preview parity runtime (ARCH-wede4implspec.md + delta D1–D6).
//!
//! Engine-side contracts and orchestration for previewing the same
//! [`crate::document::RenderDocument`] that export renders. See the
//! module docs for the full pipeline; this file grows per PR slice.

pub mod clock;
pub mod surface;

pub use clock::{ClockState, PlaybackClock, PlaybackEvent};
pub use surface::{BitmapSurface, PreviewSurface, SurfaceKind};
