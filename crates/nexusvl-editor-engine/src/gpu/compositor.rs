//! [`Compositor`] impl over the offscreen [`GpuOverlay`] (E3-B, HIGH-2).
//!
//! This is the *overlay* compositor used by the export path: it owns a
//! [`GpuOverlay`] plus an owned copy of the overlay input (annotation +
//! caption docs are cheap to clone once per session — AssetContext rule:
//! resolve once, reuse per frame). [`Compositor::render_frame`] maps
//! `output_time` → output ms → [`frame_prims`] → GPU render → tight RGBA8.
//!
//! Base-frame compositing (screen video, camera PiP) stays in the ffmpeg
//! filter graph — the same split E1 uses; this compositor produces the
//! overlay layer only. Callers pass `input: None`; a `Some` base frame is
//! accepted but not drawn (documented, not silent — see `parity_grade`).

use crate::compositor::{Compositor, FrameInput, FrameTarget, ParityGrade, RendererBackend};
use crate::error::Result;
use crate::export::gpu_overlay::{frame_prims, OverlayInput};
use crate::gpu::GpuOverlay;
use crate::layout::CanvasLayoutTransform;
use nexusvl_recorder::project::AnnotationDocument;
use std::cell::RefCell;
use std::time::Duration;

/// Owned overlay spec — the borrowed [`OverlayInput`] rebuilt per frame.
pub struct GpuOverlaySpec {
    pub canvas_w: u32,
    pub canvas_h: u32,
    pub annotations: Option<AnnotationDocument>,
    pub annotation_transform: CanvasLayoutTransform,
    pub captions: Option<crate::captions::CaptionDocument>,
}

/// Session compositor: one GPU context + immutable overlay docs.
/// `render_frame` takes `&self` per the trait — the GPU handle sits behind
/// a `RefCell` (single-threaded export loop; the trait has no `Sync`
/// requirement).
pub struct GpuOverlayCompositor {
    gpu: RefCell<GpuOverlay>,
    spec: GpuOverlaySpec,
}

impl GpuOverlayCompositor {
    /// Create the GPU context; fails when no adapter exists (caller falls
    /// back per C1 — never a panic).
    pub fn new(spec: GpuOverlaySpec) -> Result<Self> {
        let gpu = GpuOverlay::new(spec.canvas_w, spec.canvas_h)?;
        Ok(GpuOverlayCompositor { gpu: RefCell::new(gpu), spec })
    }
}

impl Compositor for GpuOverlayCompositor {
    fn render_frame(
        &self,
        _input: Option<&FrameInput>,
        output_time: Duration,
        target: &mut FrameTarget,
    ) -> Result<()> {
        let t_ms = output_time.as_millis() as i64;
        let input = OverlayInput {
            canvas_w: self.spec.canvas_w,
            canvas_h: self.spec.canvas_h,
            annotations: self.spec.annotations.as_ref(),
            annotation_transform: self.spec.annotation_transform,
            captions: self.spec.captions.as_ref(),
        };
        let prims = frame_prims(&input, t_ms);
        let mut gpu = self.gpu.borrow_mut();
        let rgba = if prims.is_empty() {
            vec![0u8; self.spec.canvas_w as usize * self.spec.canvas_h as usize * 4]
        } else {
            gpu.render(&prims)?
        };
        if target.width == self.spec.canvas_w && target.height == self.spec.canvas_h {
            target.rgba.copy_from_slice(&rgba);
        } else {
            // Defensive: target must match the session canvas.
            target.rgba = rgba;
            target.width = self.spec.canvas_w;
            target.height = self.spec.canvas_h;
        }
        Ok(())
    }

    fn backend(&self) -> RendererBackend {
        RendererBackend::GpuCompositor
    }

    /// GpuCompositor IS the HIGH-1 parity reference — Exact by definition.
    /// (Base-frame compositing is not part of this overlay compositor; the
    /// ffmpeg path owns that layer, unchanged.)
    fn parity_grade(&self) -> ParityGrade {
        ParityGrade::Exact
    }
}
