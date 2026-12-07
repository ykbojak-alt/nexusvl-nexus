//! The WGSL host (W-075, track C).
//!
//! Concat draws its visual effect packages as WGSL shaders: the package
//! carries its own body, and the host stitches around it a fixed contract —
//! the frame block, the samplers, the shared library and the draw stages —
//! then hands the whole module to the GPU.
//!
//! This is that contract, ported from Concat v0.2.13
//! (`crates/concat-effects/src/shader.rs`, AGPL-3.0-or-later — the same
//! licence as this repository). The host's WGSL text is verbatim; what is
//! new here is the engine around it:
//!
//! - [`contract`] — the host's half of the contract, as WGSL.
//! - [`compile`] — a package's body stitched into the contract, parsed
//!   and validated by naga (no GPU needed), and its parameters laid out.
//! - [`params`] — the uniform buffer behind the parameters.
//!
//! Batch 1 stops at the module: the shader is built and checked, and the
//! parameters are laid out and readable. Drawing it on the GPU is the next
//! step — the contract is already bound the way the renderer will want it.

pub mod compile;
pub mod contract;
pub mod params;
