//! `pub mod gpu` — E3-B GPU compositor (feature-gated).
//!
//! Layout: [`shapes`] (primitives + CPU tessellation + color parsing) is
//! pure Rust and always compiled — unit-testable without GPU deps.
//! [`GpuOverlay`] (wgpu offscreen context) exists only under `feature =
//! "wgpu"`; glyphon text under `feature = "glyphon"` (implies `wgpu`).

pub mod shapes;
pub use shapes::{parse_color, Color4, GpuPrim, GpuVert, TextAnchor, TextRequest, tessellate};

#[cfg(feature = "wgpu")]
mod device;
#[cfg(feature = "wgpu")]
pub use device::{probe, GpuOverlay};

#[cfg(all(feature = "wgpu", feature = "glyphon"))]
mod text;
#[cfg(all(feature = "wgpu", feature = "glyphon"))]
pub use text::TextStack;

// Requires glyphon too: without the text stack, TextRequest prims would be
// silently dropped — the export path gates on the same feature pair.
#[cfg(all(feature = "wgpu", feature = "glyphon"))]
mod compositor;
#[cfg(all(feature = "wgpu", feature = "glyphon"))]
pub use compositor::{GpuOverlayCompositor, GpuOverlaySpec};
