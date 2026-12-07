//! NexusVL editor/export engine (W-REC-E0/E1, ARCH-wrece0spec.md).
//!
//! Contract layer: [`document`] defines the versioned [`RenderDocument`]
//! schema (camelCase JSON, `schemaVersion` required); [`contract`] resolves
//! and validates R4 project artifacts (`project.json`, `screen.mp4`,
//! `meta.json`, `cursor.json`, `camera.mp4`, `annotations.json`).
//!
//! Export layer (feature `headless`, default): [`timeline`] computes the
//! effective segment list, [`export`] drives ffmpeg to produce an MP4 plus
//! an [`ExportReport`]. GPU compositor (`wgpu`), glyphon text and live
//! preview are later phases (E2–E5) and intentionally have no deps yet.
//!
//! Engine boundary (ADR-E0-001/004): this crate consumes R4 *artifact
//! files* through `nexusvl-recorder`'s public serde types — it never calls
//! recorder runtime internals. Export truth is the ffmpeg/engine output,
//! not any webview preview (ADR-E0-002).

pub mod annotations;
pub mod captions;
pub mod compositor;
pub mod contract;
pub mod cursor;
pub mod document;
pub mod effects;
pub mod effects_expr;
pub mod error;
pub mod export;
pub mod gpu;
pub mod keyframes;
pub mod layout;
pub mod media;
pub mod preview;
pub mod scene;
pub mod time;
pub mod timeline;
pub mod textclips;
pub mod wgsl;
pub mod zoom;

/// Windows: console-subsystem children (ffmpeg/ffprobe) would flash a
/// terminal window without `CREATE_NO_WINDOW`. No-op elsewhere.
#[cfg(windows)]
pub(crate) fn no_window(c: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
}
#[cfg(not(windows))]
pub(crate) fn no_window(_: &mut std::process::Command) {}

pub use compositor::{
    AssetContext, Compositor, FrameInput, FrameTarget, ParityGrade, RendererBackend, SegmentResolver,
    TimelineResolver,
};
pub use contract::{load_project, validate_document, validate_project, CompatibilityReport, ResolvedProject};
pub use document::{
    AnnotationTrack, BlendMode, BurnMode, CameraLayout, CameraTrack, Canvas, CaptionTrack,
    ClickPulse, ClipSource, ClipSourceKind, ClipTransition, CursorRender, CursorSmoothing,
    CursorTrackRef, Deadzone, ExportMetadata, ExportResolution, ExportSettings,
    ExportThumbnail, LaneKind, LaneSize, LayerKind, PreviewConfig, RenderDocument, RenderMode,
    RenderSource, ScreenTrack, RenderTimeline, Segment, Sequence, SpeedLimit, TrackClip,
    TrackLayer, TrackMarker, TrackRender, TrackSet, Transform, TransitionKind, ZoomKeyframe,
    ZoomTrack, RENDER_SCHEMA_VERSION, is_safe_project_rel,
};
pub use keyframes::{sample_param, ClipKey, Easing, KeyframeTrack};
pub use error::EngineError;
pub use time::{
    ms_to_ticks, seconds_to_ticks, ticks_to_ms, ticks_to_seconds, Rate, Tick, TickDur,
    FPS_24, FPS_25, FPS_30, FPS_50, FPS_59_94, FPS_60, FPS_119_88, FPS_120, FILM_NTSC,
    HZ_44_100, HZ_48_000, HZ_96_000, HZ_192_000, NTSC_30, NTSC_60, PAL, TICKS_PER_MS,
    TICKS_PER_SECOND, TICK_LIMIT,
};
pub use export::{
    export_headless, export_headless_ex, ExportEvent, ExportHooks, ExportReport, ExportRequest,
    FallbackEntry,
};
pub use export::job::{ExportJob, JobProgress, JobState};
pub use export::presets::{catalog as preset_catalog, find as find_preset, ExportPreset};
/// C4: one report type for export AND preview — `RenderReport` is an alias.
pub type RenderReport = ExportReport;
