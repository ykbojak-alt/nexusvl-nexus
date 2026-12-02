//! Annotations track: `annotations.json` v1 load/validate + layout helpers
//! (E3-P0, ARCH-wede3implspec §E3-B/D).
//!
//! The wire/document type is [`nexusvl_recorder::project::AnnotationDocument`]
//! — shared with the recorder's project store. This module owns the *engine*
//! side: tolerant parsing (incl. the legacy pixel-space array, MED-4/N2),
//! per-mode kind support and normalized→canvas layout via
//! [`crate::layout::CanvasLayoutTransform`] (E0 §E0.9: annotation coords are
//! normalized 0..1 in **screen-content space**).

pub mod layout;
pub mod loader;

pub use loader::{load, parse, ParsedAnnotations};
