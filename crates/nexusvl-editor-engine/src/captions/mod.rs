//! Captions track: SRT/ASS-minimal/CaptionDocument-v1 import → normalized
//! document → output-timeline remap → ASS burn (E3-P0, ARCH-wede3implspec
//! §E3-C/D).
//!
//! Normalized [`CaptionDocument`] v1 (wire, camelCase):
//! `{version:1, items:[{id,startMs,endMs,text,style?}], styles:{name:{...}}}`.
//! `startMs`/`endMs` are SOURCE-timeline ms at import time; export remaps
//! them through the segment plans to output ms. Captions live in
//! **output-canvas space** (bottom-center by default) — unlike annotations
//! they are not tied to the screen-content rect (E0 §E0.9).

pub mod ass_import;
pub mod ass_write;
pub mod model;
pub mod normalize;
pub mod remap;
pub mod srt;

pub use model::{CaptionDocument, CaptionItem, CaptionStyle};
pub use normalize::{parse, ParseOutcome};
