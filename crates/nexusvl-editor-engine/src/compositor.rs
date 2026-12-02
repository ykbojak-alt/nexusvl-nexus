//! Renderer contract layer (CODEX-wedreview HIGH-1/HIGH-2).
//!
//! Names and signatures for the shared interfaces that E1 (ffmpeg filter
//! graph), E3 (wgpu compositor) and E4 (live preview) MUST implement. These
//! are pure contracts — no wgpu/ffmpeg dependency — so every phase can
//! compile against them today.
//!
//! ## HIGH-1 — renderer parity
//!
//! [`RendererBackend`] declares which pixel path produced a frame/report.
//! Parity rule (ARCH-wreceditor): `GpuCompositor` is the **reference**;
//! `FfmpegFilter` (E1) is an approximation that must converge toward it as
//! E2/E3 land. A document may request `render.mode = gpu_compositor`; the
//! engine resolves through [`AnnotationTrack::effective_mode`] +
//! `effective_fallback` — there is no second mode field (C1).
//!
//! ## HIGH-2 — trait contracts
//!
//! - [`TimelineResolver`]: source↔output time mapping — implemented by
//!   [`crate::timeline::SegmentResolver`] over `SegmentPlan`s.
//! - [`Compositor`]: one output frame at one output time. Preview (E4) and
//!   export (E1/E3) MUST call the same trait — no duplicated scene logic.
//! - [`AssetContext`]: shared immutable resources (fonts, cursor sprites,
//!   shape packs) resolved from the project dir; one per render session.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::timeline::SegmentPlan;

/// Which pixel path produced a frame or export. Recorded in reports so a
/// fallback is never silent (E3 contract).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RendererBackend {
    /// E1 headless ffmpeg filter-graph path — approximation of the reference.
    FfmpegFilter,
    /// E3/E4 wgpu compositor — the parity reference implementation.
    GpuCompositor,
}

/// Parity grade of a backend vs the [`RendererBackend::GpuCompositor`]
/// reference (E0 §E0.7 / HIGH-1). `FfmpegFilter` is only ever compared to
/// itself for determinism — never to the GPU preview.
///
/// Semantics (E3B-N1): the grade describes *this backend's output vs the
/// GpuCompositor reference for the same overlay inputs*. `GpuCompositor`
/// is the reference itself → trivially `Exact` (self-comparison, NOT a
/// claim that GPU and ASS overlays are pixel-identical). The export
/// report's `renderer.parityGrade` is a *pipeline-level* grade (base
/// frame via ffmpeg + overlay via GPU or ASS) and stays `Approximate`
/// until a cross-backend pixel diff is proven.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ParityGrade {
    Exact,
    Approximate,
    NotComparable,
}

/// One decoded source frame handed to a compositor.
#[derive(Debug, Clone)]
pub struct FrameInput {
    pub width: u32,
    pub height: u32,
    /// Tightly packed RGBA8, `width * height * 4` bytes, top-down rows.
    pub rgba: Vec<u8>,
    /// Media timestamp of this frame in *source* milliseconds.
    pub pts_ms: i64,
}

/// Output surface a compositor renders into (canvas-size RGBA8).
#[derive(Debug, Clone)]
pub struct FrameTarget {
    pub width: u32,
    pub height: u32,
    /// Tightly packed RGBA8, `width * height * 4` bytes.
    pub rgba: Vec<u8>,
}

impl FrameTarget {
    pub fn new(width: u32, height: u32) -> Self {
        FrameTarget { width, height, rgba: vec![0; width as usize * height as usize * 4] }
    }
}

/// Renders one frame of the scene at an *output-timeline* time.
///
/// Implementations: `FfmpegFilterCompositor` (E1 — actually a filter graph,
/// not this trait; the trait exists for GPU paths and tests),
/// `GpuCompositor` (E3). Preview and export share this contract (E4 §1).
/// `Send` is required so export can drive the compositor from the
/// ffmpeg-feed thread (`run_ffmpeg_feed` scoped writer).
pub trait Compositor: Send {
    /// Render the scene at `output_time` into `target`.
    /// `input` is the decoded base frame at the mapped source time;
    /// `None` means "no base frame" (e.g. gap) — compositor fills background.
    fn render_frame(
        &self,
        input: Option<&FrameInput>,
        output_time: Duration,
        target: &mut FrameTarget,
    ) -> Result<()>;

    /// Backend that will produce frames — must match [`RendererBackend`]
    /// reporting in the export/preview report.
    fn backend(&self) -> RendererBackend;

    /// Parity grade vs the GPU reference — reported as
    /// `ExportReport.renderer.parityGrade` (E0 §E0.7).
    fn parity_grade(&self) -> ParityGrade;
}

/// Source↔output time mapping (E4 §1 contract).
///
/// E1's `SegmentPlan`s already implement the semantics; [`SegmentResolver`]
/// exposes them through this trait so preview/export share one mapping.
pub trait TimelineResolver {
    /// Source ms → output ms; `None` when the point is in a disabled gap.
    fn map_src_to_out(&self, src_ms: i64) -> Option<i64>;
    /// Output ms → source ms; `None` outside `[0, output_duration)`.
    fn map_out_to_src(&self, out_ms: i64) -> Option<i64>;
    /// Total output duration in ms.
    fn output_duration_ms(&self) -> i64;
}

/// [`TimelineResolver`] over resolved segment plans.
#[derive(Debug, Clone, Default)]
pub struct SegmentResolver {
    plans: Vec<SegmentPlan>,
}

impl SegmentResolver {
    pub fn new(plans: Vec<SegmentPlan>) -> Self {
        SegmentResolver { plans }
    }

    pub fn plans(&self) -> &[SegmentPlan] {
        &self.plans
    }
}

impl TimelineResolver for SegmentResolver {
    fn map_src_to_out(&self, src_ms: i64) -> Option<i64> {
        self.plans.iter().find_map(|p| p.map_src_to_out(src_ms))
    }

    fn map_out_to_src(&self, out_ms: i64) -> Option<i64> {
        self.plans
            .iter()
            .find(|p| out_ms >= p.out_start_ms && out_ms <= p.out_end_ms)
            .map(|p| p.src_start_ms + (out_ms - p.out_start_ms))
    }

    fn output_duration_ms(&self) -> i64 {
        crate::timeline::output_duration(&self.plans)
    }
}

/// Shared immutable resources for a render/preview session (E4 §1).
/// Fonts, cursor sprite packs and shape resources resolve against the
/// project dir; paths are validated to stay inside it.
#[derive(Debug, Clone)]
pub struct AssetContext {
    project_dir: PathBuf,
}

impl AssetContext {
    pub fn new(project_dir: impl Into<PathBuf>) -> Self {
        AssetContext { project_dir: project_dir.into() }
    }

    pub fn project_dir(&self) -> &Path {
        &self.project_dir
    }

    /// Resolve a relative artifact name inside the project dir.
    /// Rejects absolute paths and `..` escapes.
    pub fn resolve(&self, name: &str) -> Result<PathBuf> {
        let p = Path::new(name);
        if p.is_absolute() {
            return Err(crate::EngineError::Artifact(format!(
                "asset path must be relative: {name}"
            )));
        }
        let joined = self.project_dir.join(p);
        // Normalize `..` lexically — no symlink resolution needed at this layer.
        let mut norm = PathBuf::new();
        for c in joined.components() {
            match c {
                std::path::Component::ParentDir => {
                    norm.pop();
                }
                std::path::Component::CurDir => {}
                other => norm.push(other.as_os_str()),
            }
        }
        if !norm.starts_with(&self.project_dir) {
            return Err(crate::EngineError::Artifact(format!(
                "asset path escapes project dir: {name}"
            )));
        }
        Ok(norm)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segment_resolver_roundtrip() {
        // Two contiguous 1s plans: src 0..1s→out 0..1s, src 2..3s→out 1..2s.
        let plans = vec![
            SegmentPlan { id: "a".into(), src_start_ms: 0, src_end_ms: 1_000, out_start_ms: 0, out_end_ms: 1_000 },
            SegmentPlan { id: "b".into(), src_start_ms: 2_000, src_end_ms: 3_000, out_start_ms: 1_000, out_end_ms: 2_000 },
        ];
        let r = SegmentResolver::new(plans);
        assert_eq!(r.map_src_to_out(500), Some(500));
        assert_eq!(r.map_src_to_out(2_500), Some(1_500));
        assert_eq!(r.map_src_to_out(1_500), None, "gap maps nowhere");
        assert_eq!(r.map_out_to_src(500), Some(500));
        assert_eq!(r.map_out_to_src(1_500), Some(2_500));
        assert_eq!(r.output_duration_ms(), 2_000);
        assert_eq!(r.map_out_to_src(5_000), None);
    }

    #[test]
    fn asset_context_blocks_escape() {
        let ctx = AssetContext::new("/proj");
        assert_eq!(ctx.resolve("camera.mp4").unwrap(), PathBuf::from("/proj/camera.mp4"));
        assert_eq!(ctx.resolve("a/../b.json").unwrap(), PathBuf::from("/proj/b.json"));
        assert!(ctx.resolve("../evil").is_err());
        assert!(ctx.resolve("/abs/path").is_err());
    }

    #[test]
    fn frame_target_allocates() {
        let t = FrameTarget::new(4, 4);
        assert_eq!(t.rgba.len(), 4 * 4 * 4);
    }

}
