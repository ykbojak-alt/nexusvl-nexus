//! Headless export MVP (E1): RenderDocument/project → MP4 via ffmpeg.
//!
//! Pipeline: resolve artifacts → effective segments → optional ASS remap →
//! one `filter_complex` (trim/concat → fit/pad → subtitles burn → camera
//! PiP) → libx264 + AAC → faststart MP4 + [`ExportReport`].
//!
//! Deliberately ffmpeg-only: no wgpu/glyphon deps (ADR-E0-002/003). All
//! paths are argv elements — never shell strings (spec §4 guard).

pub mod annotations;
pub mod chapters;
pub mod cursor_overlay;
pub mod encoder_probe;
pub mod layers;
pub mod gpu_overlay;
pub mod job;
pub mod kf;
pub mod layout_templates;
pub mod metadata;
pub mod presets;
pub mod thumbnail;
pub mod wgsl_bake;
pub mod zoompan;

use crate::contract::{build_render_document, load_project, validate_document};
use crate::document::{RenderDocument, RenderMode};
use crate::error::{EngineError, Result};
use crate::media::{self, MediaInfo, Tools};
use crate::scene::{self, build_scene};
use crate::timeline::{output_duration, resolve_clips, resolve_segments, SegmentPlan};
use crate::timeline::clips::apply_layer_caps;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

/// What the caller asks for.
#[derive(Debug, Clone)]
pub struct ExportRequest {
    /// Project dir (R4 layout). Required unless `document.source.projectDir`
    /// is set and the document is fully self-describing.
    pub project_dir: Option<PathBuf>,
    /// Explicit RenderDocument; `None` = build from the project manifest.
    pub document: Option<RenderDocument>,
    pub output_path: PathBuf,
    pub overwrite: bool,
    pub ffmpeg_path: Option<PathBuf>,
    pub ffprobe_path: Option<PathBuf>,
}

/// One renderer fallback recorded in the report — never silent (E3 contract,
/// unified per CODEX C4: `layer ∈ {renderer, encoder, graphics, layout}`).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FallbackEntry {
    pub layer: String,
    pub requested: String,
    pub effective: String,
    pub reason: String,
}

/// `renderer{requested,effective,backend,parityGrade}` sub-object (C4).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RendererInfo {
    /// Mode the document requested (`gpu_compositor`|`ass_overlay`|`none`).
    pub requested: String,
    /// Mode actually used.
    pub effective: String,
    /// Pixel backend implementation ([`RendererBackend`]).
    pub backend: crate::compositor::RendererBackend,
    /// Parity grade vs the GPU reference ([`ParityGrade`]).
    pub parity_grade: crate::compositor::ParityGrade,
}

/// `encoder{requested,effective,hwAccel}` sub-object (C4/E5).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EncoderInfo {
    pub requested: String,
    pub effective: String,
    pub hw_accel: String,
}

/// `layout{template,canvas,aspect}` sub-object (C4/E5).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutInfo {
    pub template: String,
    pub canvas: crate::document::ExportResolution,
    pub aspect: String,
}

/// Per-track render accounting (`annotations`/`captions`, C4).
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackCounts {
    pub total: u32,
    pub rendered: u32,
    pub skipped: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
}

/// v2 multi-track layer accounting (`layers` sub-object, E2).
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayersInfo {
    /// Distinct layers that contributed ≥1 rendered clip.
    pub layers: u32,
    /// Clips actually rendered into the filter graph.
    pub clips: u32,
    /// Clips skipped (caps, missing stream, muted n/a).
    pub skipped: u32,
}

/// `metadata`/`thumbnail` sub-objects — E5 scope; present but empty in E1.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetadataInfo {
    pub written: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThumbnailInfo {
    pub path: Option<String>,
    pub at_ms: i64,
}

/// `cursor` sub-object (E2): what the overlay actually rendered.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CursorInfo {
    /// cursor.json samples inside kept segments.
    pub samples: u32,
    /// Smoothed frames generated (= output frame count).
    pub frames: u32,
    /// Click pulses rendered (0 for move-only tracks).
    pub pulses: u32,
    pub sprite_pack: String,
    pub size_px: u32,
}

/// `zoom` sub-object (E2): solver outcome + filter segments used.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ZoomInfo {
    pub mode: String,
    pub keyframes: u32,
    /// zoompan segments emitted into the filter graph (0 = static view).
    pub segments: usize,
    /// True when the plan is a constant min-scale view (no zoompan emitted).
    pub static_view: bool,
}

/// The effects sub-object (W-074-P4-B): what the applied effect
/// packages did. The text warnings say why a package did not render;
/// this says which packages were in play.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectsInfo {
    /// Applied package instances (one clip can apply the same package).
    pub applied: u32,
    /// How many of them landed in a filter chain.
    pub rendered: u32,
    /// Per package: kind, how often it was applied, how often it rendered.
    pub packages: Vec<layers::EffectUse>,
}

/// Structured outcome — success or the reason it didn't happen.
/// This is the single report type for the whole editor epic (CODEX C4):
/// sub-objects `renderer`/`encoder`/`layout`/`annotations`/`captions`/
/// `metadata`/`thumbnail` are additive — later phases fill them without
/// changing the top level. `RenderReport` is a type alias.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportReport {
    pub ok: bool,
    /// [`RenderDocument::revision`] of the document that produced this
    /// report — E4 cache keys and E5 job equality key off this (C5).
    pub document_rev: String,
    pub output_path: PathBuf,
    pub duration_ms: i64,
    pub renderer: RendererInfo,
    pub encoder: EncoderInfo,
    pub layout: LayoutInfo,
    pub annotations: TrackCounts,
    pub captions: TrackCounts,
    pub metadata: MetadataInfo,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<ThumbnailInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cursor: Option<CursorInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zoom: Option<ZoomInfo>,
    /// v2 multi-track layers — present only when the document has layers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layers: Option<LayersInfo>,
    /// The effect packages the document applied and what became of them
    /// (W-074-P4-B) — present only when a package was applied.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effects: Option<EffectsInfo>,
    /// E4X: the fully-resolved export settings actually used (preset +
    /// explicit overrides merged) — lets the UI echo what will be written.
    pub settings: presets::EffectiveExport,
    pub fallbacks: Vec<FallbackEntry>,
    pub warnings: Vec<String>,
    /// E5 job id that produced this report — set by [`crate::export::job::ExportJob::run`],
    /// absent for direct `export_headless*` calls (D3).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job_id: Option<String>,
    /// Full ffmpeg argv (E1-T1 "ffmpeg_cmd_summary" — argv is the summary;
    /// no shell was involved so nothing is lost).
    pub command: Vec<String>,
}

/// Export timeout — generous for long recordings; ffmpeg is killed past it.
const EXPORT_TIMEOUT: Duration = Duration::from_secs(3600);

/// Event stream for E5 job integration (§4.2): stage transitions plus
/// throttled ffmpeg `-progress` updates.
pub enum ExportEvent {
    /// Lifecycle stage: `"probing" | "rendering" | "encoding" | "muxing" | "thumbnailing"`.
    Stage(&'static str),
    Ffmpeg(crate::media::FfmpegProgress),
}

/// Optional hooks for [`export_headless_ex`]: cooperative cancel + event
/// sink. `export_headless` passes `None`.
pub struct ExportHooks<'a> {
    pub cancel: Option<Arc<AtomicBool>>,
    pub on_event: Option<&'a mut dyn FnMut(ExportEvent)>,
}

/// Fire a stage event into `hooks` (no-op when absent).
fn emit_stage(hooks: &mut Option<&mut ExportHooks>, s: &'static str) {
    if let Some(h) = hooks.as_deref_mut() {
        if let Some(cb) = h.on_event.as_deref_mut() {
            cb(ExportEvent::Stage(s));
        }
    }
}

/// E1.4 `export_headless`: produce `req.output_path` MP4.
pub fn export_headless(req: &ExportRequest) -> Result<ExportReport> {
    export_headless_ex(req, None)
}

/// [`export_headless`] with E5 hooks (progress/cancel). Identical pipeline;
/// hooks only observe and may cancel.
/// C1 mode resolution for one overlay track (E3 §E3 contract):
/// `gpu_compositor` is honored only when `gpu_ready`; otherwise the track's
/// `render.fallback` decides — `ass_overlay` degrades with a recorded
/// [`FallbackEntry`], `none` is a hard error, and `gpu_compositor` as a
/// *fallback* is meaningless (the requested mode already failed) so it is
/// coerced to `ass_overlay` with a warning instead of panicking
/// (CODEX-wede3areview MED-1).
fn resolve_render_mode(
    requested: RenderMode,
    fallback: RenderMode,
    gpu_ready: bool,
    gpu_reason: &str,
    layer: &str,
    fallbacks: &mut Vec<FallbackEntry>,
    warnings: &mut Vec<String>,
) -> Result<RenderMode> {
    if requested != RenderMode::GpuCompositor {
        return Ok(requested);
    }
    if gpu_ready {
        return Ok(RenderMode::GpuCompositor);
    }
    match fallback {
        RenderMode::AssOverlay => {
            fallbacks.push(FallbackEntry {
                layer: "renderer".into(),
                requested: "gpu_compositor".into(),
                effective: "ass_overlay".into(),
                reason: gpu_reason.into(),
            });
            warnings.push(format!(
                "{layer} requested gpu_compositor — fell back to ass_overlay ({gpu_reason})"
            ));
            Ok(RenderMode::AssOverlay)
        }
        RenderMode::None => Err(EngineError::Unsupported(format!(
            "{layer} render.mode gpu_compositor without ass_overlay fallback"
        ))),
        RenderMode::GpuCompositor => {
            fallbacks.push(FallbackEntry {
                layer: "renderer".into(),
                requested: "gpu_compositor".into(),
                effective: "ass_overlay".into(),
                reason: format!("{gpu_reason}; invalid fallback gpu_compositor coerced to ass_overlay"),
            });
            warnings.push(format!(
                "{layer} render.fallback gpu_compositor is invalid — fell back to ass_overlay ({gpu_reason})"
            ));
            Ok(RenderMode::AssOverlay)
        }
    }
}

pub fn export_headless_ex(req: &ExportRequest, hooks: Option<&mut ExportHooks>) -> Result<ExportReport> {
    let tools = Tools::resolve(req.ffmpeg_path.as_deref(), req.ffprobe_path.as_deref())?;
    let mut hooks = hooks;
    let cancel_flag = hooks.as_ref().and_then(|h| h.cancel.clone());
    emit_stage(&mut hooks, "probing");

    // --- document -----------------------------------------------------------
    let (mut doc, base_dir) = match &req.document {
        Some(d) => {
            let base = d
                .source
                .project_dir
                .as_deref()
                .map(PathBuf::from)
                .or_else(|| req.project_dir.clone())
                .ok_or_else(|| EngineError::Export(
                    "document has no source.projectDir and request has no project_dir".into(),
                ))?;
            (d.clone(), base)
        }
        None => {
            let dir = req.project_dir.clone().ok_or_else(|| {
                EngineError::Export("export requires project_dir or document".into())
            })?;
            let resolved = load_project(&dir)?;
            (build_render_document(&resolved), dir)
        }
    };
    doc.validate().map_err(EngineError::Export)?;

    let mut warnings = Vec::new();
    let mut fallbacks: Vec<FallbackEntry> = Vec::new();
    // D7: legacy/canonical key conflicts resolved at parse (canon won) —
    // surface them as warnings, never silently.
    warnings.extend(doc.export.legacy_conflicts.iter().cloned());

    // --- E5 preset resolution (§2) ------------------------------------------
    // Explicit export.* fields win over preset defaults; the merged result
    // drives canvas/fps/codec/encoder below. Unknown presetId → error.
    let eff = presets::resolve(&doc.export).map_err(EngineError::Export)?;
    if eff.preset_label.is_some() {
        tracing::debug!(preset = %eff.preset_id, label = ?eff.preset_label, "export preset resolved");
    }
    // Output canvas/fps overrides come from preset/explicit export fields —
    // they change pixels, so they belong to document_rev already (§E0.6
    // exportLayout covers resolution/aspect/layoutTemplate/safeMarginPct).
    // E5L-C: aspect resolves the canvas too — explicit resolution wins over
    // a conflicting aspect (warning + mismatch flag); aspect alone fits
    // inside the document canvas box. `canvas_res.aspect` is the DERIVED
    // effective aspect reported in ExportReport.layout.
    let canvas_res = layout_templates::resolve_canvas(
        eff.aspect.as_deref(),
        eff.resolution,
        doc.canvas.width,
        doc.canvas.height,
    );
    doc.canvas.width = canvas_res.w;
    doc.canvas.height = canvas_res.h;
    warnings.extend(canvas_res.warnings.iter().cloned());
    if canvas_res.mismatch {
        if let (Some(a), Some(r)) = (eff.aspect.as_deref(), eff.resolution) {
            fallbacks.push(FallbackEntry {
                layer: "layout".into(),
                requested: a.to_string(),
                effective: format!("{}x{}", r.w, r.h),
                reason: "aspect conflicts with resolution — resolution wins".into(),
            });
        }
    }
    if let Some(f) = eff.fps {
        doc.canvas.fps = f;
    }
    // CORE container support: mp4/mov share the h264+aac arg path; other
    // containers are E5-layout/later scope → structured error, not silent.
    if !matches!(eff.container.as_str(), "mp4" | "mov") {
        return Err(EngineError::Unsupported(format!(
            "container '{}' not supported by E5-CORE export (mp4/mov only)",
            eff.container
        )));
    }
    // Opus-in-mp4 is invalid — degrade to AAC with a warning (§5.1 report).
    let audio_codec = if eff.audio_codec == "aac" {
        "aac"
    } else {
        warnings.push(format!(
            "audioCodec '{}' not valid in {} — using AAC",
            eff.audio_codec, eff.container
        ));
        "aac"
    };

    // Contract check on the *effective* document (artifact presence etc.).
    let check = validate_document(&base_dir, &doc);
    if !check.ok {
        return Err(EngineError::Export(format!(
            "document validation failed: {}",
            check.errors.join("; ")
        )));
    }
    warnings.extend(check.warnings);

    // C1: `render.mode` is canonical; `burnMode` is the legacy alias —
    // effective_mode() applies the documented precedence. `gpu_compositor`
    // (E3-B): with `wgpu`+`glyphon` compiled AND a usable adapter the GPU
    // overlay path runs; otherwise it falls back per `render.fallback`
    // with a recorded FallbackEntry; a `none` fallback stays a hard error.
    // `*_effective` is the mode actually used downstream (burn gate, GPU
    // prim selection and report) — distinct from the *requested* mode.
    let ann_requested = doc.tracks.annotations.effective_mode();
    let cap_requested = doc.tracks.captions.effective_mode();
    let gpu_wanted = ann_requested == RenderMode::GpuCompositor
        || cap_requested == RenderMode::GpuCompositor;
    // One adapter probe per export, only when a track asked for GPU.
    let gpu_ready = gpu_wanted && gpu_overlay::available();
    let gpu_reason: &str = if gpu_overlay::compiled() {
        "no usable GPU adapter"
    } else {
        "wgpu/glyphon features not compiled"
    };
    let mut ann_effective = resolve_render_mode(
        ann_requested,
        doc.tracks.annotations.effective_fallback(),
        gpu_ready,
        gpu_reason,
        "annotations",
        &mut fallbacks,
        &mut warnings,
    )?;
    let mut cap_effective = resolve_render_mode(
        cap_requested,
        doc.tracks.captions.effective_fallback(),
        gpu_ready,
        gpu_reason,
        "captions",
        &mut fallbacks,
        &mut warnings,
    )?;
    if !doc.tracks.screen.enabled {
        return Err(EngineError::Unsupported("screen track disabled — E1 requires screen".into()));
    }
    if req.output_path.exists() && !req.overwrite {
        return Err(EngineError::Export(format!(
            "output exists (pass overwrite): {}",
            req.output_path.display()
        )));
    }
    if let Some(parent) = req.output_path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    // --- media ---------------------------------------------------------------
    let screen_path = base_dir.join(&doc.source.screen);
    if !screen_path.is_file() {
        return Err(EngineError::Media(format!("screen missing: {}", screen_path.display())));
    }
    let screen_info = probe_or_warn(&tools, &screen_path, &mut warnings)?;
    let src_duration = if screen_info.duration_ms > 0 {
        screen_info.duration_ms
    } else {
        doc.timeline.duration_ms
    };
    // Clamp segment ends to the probed duration when known.
    let clamp_ms = if screen_info.duration_ms > 0 { screen_info.duration_ms } else { doc.timeline.duration_ms };

    // --- E5L layout plan (template + safe margin) ---------------------------
    // Resolved once here — screen_rect feeds the annotation/caption/GPU
    // coordinate transforms below, the camera slot feeds build_scene, and
    // `safe_margin` bumps caption margins. Template fallbacks
    // (blur-bg-fill, unknown ids) are recorded, never fatal.
    let layout_plan = layout_templates::resolve_layout(
        eff.layout_template.as_deref(),
        doc.canvas.width,
        doc.canvas.height,
        (screen_info.width.max(1), screen_info.height.max(1)),
        doc.export.safe_margin_pct,
    );
    warnings.extend(layout_plan.warnings.iter().cloned());
    if let Some((req, eff_t, reason)) = &layout_plan.fallback {
        fallbacks.push(FallbackEntry {
            layer: "layout".into(),
            requested: req.clone(),
            effective: eff_t.clone(),
            reason: reason.clone(),
        });
    }

    // Screen-content → canvas transform, shared by the annotation ASS layout
    // (E3-A HIGH fix), the GPU overlay prims and any ASS fallback write.
    // Computed before the scene exists — identical inputs to build_scene +
    // the explicit screen.transform override below. E5L: the rect comes
    // from the layout plan (template-aware), not a bare fit-to-canvas.
    let screen_rect_pre = {
        let t = doc.tracks.screen.transform;
        if t.w > 0 && t.h > 0 {
            (t.x, t.y, t.w, t.h)
        } else {
            layout_plan.screen_rect
        }
    };
    let content_transform = crate::layout::CanvasLayoutTransform::new(
        crate::layout::RectF {
            x: 0.0,
            y: 0.0,
            w: screen_info.width.max(1) as f64,
            h: screen_info.height.max(1) as f64,
        },
        (screen_info.width.max(1), screen_info.height.max(1)),
        crate::layout::RectF {
            x: screen_rect_pre.0 as f64,
            y: screen_rect_pre.1 as f64,
            w: screen_rect_pre.2 as f64,
            h: screen_rect_pre.3 as f64,
        },
    );
    // Editor crop in source px — cursor samples outside it are off-frame.
    let screen_crop = doc.tracks.screen.crop.map(|c| crate::layout::RectF {
        x: c.x as f64,
        y: c.y as f64,
        w: c.w as f64,
        h: c.h as f64,
    });

    let camera_path = camera_file(&doc, &base_dir);
    let camera_info = match (doc.tracks.camera.enabled, &camera_path) {
        (true, Some(p)) if p.is_file() => {
            match tools.ffprobe.as_deref().map(|f| media::probe(f, p)) {
                Some(Ok(i)) => Some(i),
                Some(Err(e)) => {
                    warnings.push(format!("camera probe failed, overlay skipped: {e}"));
                    None
                }
                None => {
                    warnings.push("ffprobe missing — camera overlay skipped".into());
                    None
                }
            }
        }
        (true, _) => {
            warnings.push("camera track enabled but file missing — camera disabled".into());
            None
        }
        _ => None,
    };
    let camera_enabled = doc.tracks.camera.enabled && camera_info.is_some();

    // --- C3 camera-slot warnings (E5L) ---------------------------------------
    // Template-owned slot + explicit camera.layout/transform → ignored with
    // structured warnings. Slot owned but camera absent → degraded warning.
    if layout_plan.camera_slot.is_some() {
        if !camera_enabled {
            warnings.push(format!(
                "layoutTemplate '{}' defines a camera slot but camera is disabled/missing — slot unused",
                layout_plan.template
            ));
        }
        if doc.tracks.camera.layout_explicit {
            warnings.push(format!(
                "camera.layout ignored by layoutTemplate '{}'",
                layout_plan.template
            ));
            fallbacks.push(FallbackEntry {
                layer: "layout".into(),
                requested: "camera.layout".into(),
                effective: format!("layoutTemplate:{}", layout_plan.template),
                reason: "camera.layout ignored by layoutTemplate".into(),
            });
        }
        if doc.tracks.camera.transform.is_some() {
            warnings.push(format!(
                "camera.transform ignored — layoutTemplate '{}' owns camera placement",
                layout_plan.template
            ));
        }
    } else if let Some(t) = doc.tracks.camera.transform {
        if t.w <= 0 || t.h <= 0 {
            warnings.push("camera.transform has non-positive size — ignored".into());
        }
    }

    // --- timeline ------------------------------------------------------------
    let plans = resolve_segments(&doc.timeline.segments, clamp_ms);
    if plans.is_empty() {
        return Err(EngineError::Export("no enabled timeline segments".into()));
    }
    let out_ms = output_duration(&plans);
    if out_ms <= 0 {
        return Err(EngineError::Export("effective timeline is empty".into()));
    }

    // --- annotations → ASS or GPU prims (E3-B) -------------------------------
    // render.mode:none disables the track even when `enabled` is set.
    // GPU-effective tracks are remapped once and kept for frame_prims;
    // ASS-effective tracks go through write_ass as before (E3-A path).
    let tmp = tempfile::tempdir()?;
    let mut ass_path: Option<PathBuf> = None;
    let mut ann_counts = annotations::AssCounts::default();
    let mut ann_remapped: Option<nexusvl_recorder::project::AnnotationDocument> = None;
    if doc.tracks.annotations.enabled && ann_effective != RenderMode::None {
        if let Some(name) = doc.tracks.annotations.file.as_ref().or(doc.source.annotations.as_ref()) {
            let p = base_dir.join(name);
            if p.is_file() {
                // N2: same loader as validate — legacy pixel array converts
                // via from_legacy against the PROBED source size (not the
                // output canvas, which presets may change).
                let pa = crate::annotations::load(&p, screen_info.width.max(1), screen_info.height.max(1))
                    .map_err(|e| EngineError::Media(format!("annotations read: {e}")))?;
                if pa.was_legacy {
                    warnings.push(
                        "annotations.json is a legacy pixel-space array — converted via from_legacy"
                            .into(),
                    );
                }
                if ann_effective == RenderMode::GpuCompositor {
                    // GPU path renders ALL spec kinds (text/box/highlight/
                    // arrow) — nothing is "unrenderable" here.
                    let (remapped, dropped) =
                        annotations::remap_document(&pa.doc, &plans, src_duration);
                    ann_counts = annotations::AssCounts {
                        total: pa.doc.items.len() as u32,
                        rendered: remapped.items.len() as u32,
                        skipped: dropped as u32,
                    };
                    if dropped > 0 {
                        warnings.push(format!(
                            "{dropped} annotation item(s) fully inside disabled segments — dropped"
                        ));
                    }
                    ann_remapped = Some(remapped);
                } else {
                    let (ass, counts) = annotations::write_ass(
                        &pa.doc, &plans, src_duration, doc.canvas.width, doc.canvas.height, tmp.path(),
                        Some(&content_transform),
                    )?;
                    ann_counts = counts;
                    if counts.skipped > 0 {
                        warnings.push(format!(
                            "{} annotation item(s) skipped (unsupported kind or outside kept segments)",
                            counts.skipped
                        ));
                    }
                    ass_path = Some(ass);
                }
            } else {
                warnings.push(format!("annotations file missing: {}", p.display()));
            }
        }
    }

    // --- captions → ASS or GPU prims (E3 §E3-C/D, E3-B) -----------------------
    // Same C1 contract as annotations — `cap_effective` was resolved above.
    let mut cap_counts = crate::export::TrackCounts::default();
    let mut cap_ass_path: Option<PathBuf> = None;
    let mut cap_remapped: Option<crate::captions::CaptionDocument> = None;
    // Text clips (W-070) ride the same overlay: resolved clip plans →
    // caption items merged into whichever doc the captions track yields
    // (or a fresh doc when captions are off). Same cap set as preview.
    let (tc_plans, _) = apply_layer_caps(&resolve_clips(&doc));
    let (tc_items, tc_styles) = crate::textclips::collect(&doc, &tc_plans);
    let mut cap_doc: Option<crate::captions::CaptionDocument> = None;
    if doc.tracks.captions.enabled && cap_effective != RenderMode::None {
        if let Some(name) = doc.tracks.captions.file.as_ref() {
            let p = base_dir.join(name);
            if p.is_file() {
                let text = std::fs::read_to_string(&p)
                    .map_err(|e| EngineError::Media(format!("captions read: {e}")))?;
                let hint = doc.tracks.captions.format.as_deref().unwrap_or("auto");
                let outcome = crate::captions::parse(&text, hint, src_duration)
                    .map_err(|e| EngineError::Media(format!("captions parse: {e}")))?;
                warnings.extend(outcome.warnings.iter().map(|w| format!("captions: {w}")));
                let total = outcome.doc.items.len();
                let (mut remapped, dropped) =
                    crate::captions::remap::remap(&outcome.doc, &plans, src_duration);
                if dropped > 0 {
                    warnings.push(format!(
                        "{dropped} caption item(s) fully inside disabled segments — dropped"
                    ));
                }
                let rendered = remapped.items.len();
                // E5L-D: safeMarginPct reserves the bottom strip for social
                // UI — captions must clear it. Bump every caption style's
                // bottom margin to at least the safe margin (both the ASS
                // writer and GPU prims read the same styles).
                let safe_bottom_pct = layout_plan.safe_margin * 100.0;
                if safe_bottom_pct > 0.0 {
                    for s in remapped.styles.values_mut() {
                        if s.bottom_margin_pct < safe_bottom_pct {
                            s.bottom_margin_pct = safe_bottom_pct;
                        }
                    }
                    remapped
                        .styles
                        .entry(crate::captions::model::DEFAULT_STYLE.to_string())
                        .and_modify(|s| {
                            if s.bottom_margin_pct < safe_bottom_pct {
                                s.bottom_margin_pct = safe_bottom_pct;
                            }
                        })
                        .or_insert_with(|| crate::captions::CaptionStyle {
                            bottom_margin_pct: safe_bottom_pct.max(8.0),
                            ..Default::default()
                        });
                }
                cap_doc = Some(remapped);
                cap_counts = crate::export::TrackCounts {
                    total: total as u32,
                    rendered: rendered as u32,
                    skipped: dropped as u32,
                    format: Some(outcome.format),
                };
            } else {
                warnings.push(format!("captions file missing: {}", p.display()));
            }
        } else {
            warnings.push("captions track enabled but no file configured".into());
        }
    }

    // --- text clips → caption overlay (W-070) --------------------------------
    // Merge resolved text-clip items into the captions doc (fresh doc
    // when the captions track produced none), then route to the GPU
    // overlay doc or a generated .ass — whichever `cap_effective` says.
    // Text clips are their OWN track: a captions `render.mode: "none"`
    // (or disabled captions track) must not silence placed text — in
    // that case pick GPU when available, else the ASS burn path.
    if !tc_items.is_empty() {
        if cap_effective == RenderMode::None {
            cap_effective = if gpu_overlay::compiled() && gpu_overlay::available() {
                RenderMode::GpuCompositor
            } else {
                RenderMode::AssOverlay
            };
        }
        cap_doc = crate::textclips::merge_into(cap_doc.take(), tc_items, tc_styles);
    }
    if let Some(cd) = cap_doc {
        if cd.items.is_empty() {
            // Nothing survived remap — no overlay needed.
        } else if cap_effective == RenderMode::GpuCompositor {
            cap_remapped = Some(cd);
        } else {
            let ass = crate::captions::ass_write::to_ass(
                &cd, doc.canvas.width, doc.canvas.height,
            );
            let ass_path = tmp.path().join("captions.ass");
            std::fs::write(&ass_path, ass)
                .map_err(|e| EngineError::Media(format!("captions ass write: {e}")))?;
            cap_ass_path = Some(ass_path);
        }
    }

    emit_stage(&mut hooks, "rendering");

    // --- scene ----------------------------------------------------------------
    let mut scene = build_scene(
        &doc,
        plans.clone(),
        (screen_info.width, screen_info.height),
        camera_info.map(|i| (i.width, i.height)),
        ass_path.map(|p| p.display().to_string()),
        cap_ass_path.map(|p| p.display().to_string()),
        &layout_plan,
    );
    // Explicit screen transform wins over fit-to-canvas.
    let t = doc.tracks.screen.transform;
    if t.w > 0 && t.h > 0 {
        scene.screen_rect = (t.x, t.y, t.w, t.h);
    }
    if doc.tracks.screen.opacity < 1.0 {
        warnings.push("screen opacity < 1.0 not composited in E1 — rendered opaque".into());
    }

    // --- E2 cursor + zoom ---------------------------------------------------
    // Order: load cursor → smooth → solve zoom (needs cursor positions) →
    // rasterize overlay (needs zoom plan for cursor remap) → build_argv.
    // All solving happens on the OUTPUT timeline after segment remap (E2 §5.3).
    let mut cursor_overlay_path: Option<PathBuf> = None;
    let mut cursor_info: Option<CursorInfo> = None;
    let mut zoom_info: Option<ZoomInfo> = None;
    let mut zoom_chain: Option<(String, String)> = None;

    let mut cursor_frames: Vec<crate::cursor::smooth::CursorFrame> = Vec::new();
    let mut cursor_pulses: Vec<crate::cursor::pulse::Pulse> = Vec::new();
    let mut cursor_track: Option<crate::cursor::CursorTrackRt> = None;
    let mut cursor_render = doc.tracks.cursor.render.clone().unwrap_or_default();
    let mut cursor_samples = 0u32;

    if doc.tracks.cursor.enabled {
        if !cursor_render.visible {
            warnings.push("cursor render.visible=false — cursor overlay disabled".into());
        } else {
            let name = doc
                .tracks
                .cursor
                .file
                .as_ref()
                .or(doc.source.cursor.as_ref());
            match name {
                Some(n) => {
                    let p = base_dir.join(n);
                    match crate::cursor::loader::load(&p) {
                        Ok(l) => {
                            warnings.extend(l.warnings);
                            if l.samples.is_empty() {
                                warnings.push("cursor.json has no samples — cursor disabled".into());
                            } else {
                                let rt = crate::cursor::CursorTrackRt::remap(
                                    l.samples, l.capture_rect, l.scale_factor, &plans,
                                );
                                cursor_samples = rt.samples.len() as u32;
                                if rt.samples.is_empty() {
                                    warnings.push(
                                        "cursor.json has no samples inside kept segments — cursor disabled".into(),
                                    );
                                } else {
                                    cursor_frames = crate::cursor::smooth::smooth(
                                        &rt.samples, doc.canvas.fps, out_ms, &cursor_render.smoothing,
                                    );
                                    cursor_pulses = crate::cursor::pulse::collect(
                                        &rt.samples, &plans, &cursor_render.click_pulse,
                                    );
                                    cursor_track = Some(rt);
                                }
                            }
                        }
                        Err(e) => {
                            warnings.push(format!("cursor.json unusable — cursor disabled: {e}"))
                        }
                    }
                }
                None => warnings.push("cursor track enabled but no cursor file — disabled".into()),
            }
        }
    }

    // Zoom solve needs per-frame cursor positions (content norm, visible
    // only). Under tracks.screen.crop positions are renormalized into the
    // crop sub-rect and off-crop samples count as hidden — same space the
    // zoompan chain draws (CODEX-wede2review MED).
    let mut zoom_plan: Option<crate::zoom::ZoomPlan> = None;
    if doc.tracks.zoom.enabled {
        let zoom_space = content_transform.with_crop(screen_crop);
        let positions: Vec<Option<(f64, f64)>> = cursor_frames
            .iter()
            .map(|f| {
                if !f.visible || !zoom_space.cursor_in_view(f.x, f.y) {
                    return None;
                }
                let (nx, ny) = zoom_space.cursor_content_norm(f.x, f.y);
                Some((nx, ny))
            })
            .collect();
        let mut plan = crate::zoom::solve(&positions, &doc.tracks.zoom, doc.canvas.fps, out_ms);
        // zoom.paddingPx → normalized edge padding on the solved window
        // (px of the drawn content = screen_rect px). CODEX-wede2review LOW.
        let pad_px = doc.tracks.zoom.padding_px.max(0.0);
        if pad_px > 0.0 && !plan.frames.is_empty() {
            let (sw, sh) = (
                scene.screen_rect.2.max(1) as f64,
                scene.screen_rect.3.max(1) as f64,
            );
            let (px, py) = (pad_px / sw, pad_px / sh);
            for f in plan.frames.iter_mut() {
                *f = crate::zoom::bounds::apply_edge_padding(*f, px, py);
            }
        }
        warnings.extend(plan.warnings.iter().cloned());
        let static_view = plan
            .frames
            .first()
            .map(|f| {
                plan.frames
                    .iter()
                    .all(|g| *g == *f && f.scale == plan.config.min_scale && f.cx == 0.5 && f.cy == 0.5)
            })
            .unwrap_or(true);
        let nseg = if static_view { 0 } else { crate::export::zoompan::segments(&plan).len() };
        zoom_info = Some(ZoomInfo {
            mode: plan.config.mode.clone(),
            keyframes: plan.config.keyframes.len() as u32,
            segments: nseg,
            static_view,
        });
        if !static_view {
            let (sw, sh) = (scene.screen_rect.2.max(2) as u32, scene.screen_rect.3.max(2) as u32);
            let (frag, _) = crate::export::zoompan::filter_chain(&plan, doc.canvas.fps, sw, sh);
            zoom_chain = Some((frag, "[vzoom]".to_string()));
            zoom_plan = Some(plan);
        }
    }

    // Cursor overlay video (only when frames exist and cursor enabled).
    if doc.tracks.cursor.enabled && cursor_render.visible && cursor_track.is_some() && !cursor_frames.is_empty() {
        let rt = cursor_track.as_ref().unwrap();
        let (pack_id, pack_warn) = crate::cursor::shape::resolve_pack(&cursor_render.shape_sprites);
        if let Some(w) = pack_warn {
            warnings.push(w);
        }
        cursor_render.shape_sprites = pack_id.clone();
        let transform = crate::layout::CanvasLayoutTransform::new(
            rt.capture_rect,
            (screen_info.width.max(1), screen_info.height.max(1)),
            crate::layout::RectF {
                x: scene.screen_rect.0 as f64,
                y: scene.screen_rect.1 as f64,
                w: scene.screen_rect.2 as f64,
                h: scene.screen_rect.3 as f64,
            },
        )
        .with_crop(screen_crop);
        let spec = cursor_overlay::OverlaySpec {
            canvas_w: doc.canvas.width as usize,
            canvas_h: doc.canvas.height as usize,
            fps: doc.canvas.fps,
            frames: &cursor_frames,
            pulses: &cursor_pulses,
            transform,
            zoom: zoom_plan.as_ref(),
            size_px: cursor_render.size_px.max(4) as f64,
            pack: &pack_id,
            click: &cursor_render.click_pulse,
        };
        let ov = tmp.path().join("cursor_overlay.mov");
        match cursor_overlay::render_overlay(
            &tools.ffmpeg, &spec, &ov, EXPORT_TIMEOUT, cancel_flag.as_ref(),
        ) {
            Ok(()) => {
                cursor_overlay_path = Some(ov);
                cursor_info = Some(CursorInfo {
                    samples: cursor_samples,
                    frames: cursor_frames.len() as u32,
                    pulses: cursor_pulses.len() as u32,
                    sprite_pack: pack_id,
                    size_px: cursor_render.size_px,
                });
            }
            Err(e) => {
                warnings.push(format!("cursor overlay render failed — cursor disabled: {e}"));
                fallbacks.push(FallbackEntry {
                    layer: "cursor".into(),
                    requested: "cursor_overlay".into(),
                    effective: "none".into(),
                    reason: format!("{e}"),
                });
            }
        }
    }

    // --- E3-B GPU overlay (annotations+captions via wgpu/glyphon) -------------
    // Runs only for tracks whose effective mode is GpuCompositor. Produces a
    // full-canvas RGBA qtrle .mov consumed as an `overlay` input between the
    // annotations-ASS and captions-ASS stages — ordering stays correct for
    // every gpu/ass mix (captions always land on top of annotations).
    // Runtime failure degrades per-track to ASS when `render.fallback`
    // allows; `none` fallback makes it a hard error (same C1 contract).
    let mut gpu_overlay_path: Option<PathBuf> = None;
    let mut gpu_ran = false;
    let mut ann_on_gpu = false;
    let want_gpu = ann_effective == RenderMode::GpuCompositor
        || cap_effective == RenderMode::GpuCompositor;
    if want_gpu {
        let has_ann = ann_remapped.as_ref().map(|d| !d.items.is_empty()).unwrap_or(false);
        let has_cap = cap_remapped.as_ref().map(|d| !d.items.is_empty()).unwrap_or(false);
        if !has_ann && !has_cap {
            // Nothing to draw — mode honored trivially, no overlay needed.
        } else {
            let input = gpu_overlay::OverlayInput {
                canvas_w: doc.canvas.width,
                canvas_h: doc.canvas.height,
                annotations: if ann_effective == RenderMode::GpuCompositor {
                    ann_remapped.as_ref()
                } else {
                    None
                },
                annotation_transform: content_transform,
                captions: if cap_effective == RenderMode::GpuCompositor {
                    cap_remapped.as_ref()
                } else {
                    None
                },
            };
            let frames =
                ((out_ms as f64 * doc.canvas.fps.max(1) as f64) / 1000.0).ceil() as usize;
            let ov = tmp.path().join("gpu_overlay.mov");
            match gpu_overlay::render_overlay(
                &tools.ffmpeg, &input, frames, doc.canvas.fps.max(1), &ov,
                EXPORT_TIMEOUT, cancel_flag.as_ref(),
            ) {
                Ok(()) => {
                    // Debug aid: keep the intermediate for container-timing
                    // inspection (S0 parity work). No-op unless env is set.
                    if let Some(dir) = std::env::var_os("NXV_DUMP_FRAMES").map(std::path::PathBuf::from) {
                        let _ = std::fs::create_dir_all(&dir);
                        let _ = std::fs::copy(&ov, dir.join("gpu_overlay_export.mov"));
                    }
                    gpu_overlay_path = Some(ov);
                    gpu_ran = true;
                    ann_on_gpu = ann_effective == RenderMode::GpuCompositor && has_ann;
                }
                Err(e) => {
                    // Per-track fallback honoring render.fallback (C1) —
                    // the two doc types differ, so this stays explicit.
                    if ann_effective == RenderMode::GpuCompositor && ann_remapped.is_some() {
                        match doc.tracks.annotations.effective_fallback() {
                            RenderMode::AssOverlay => {
                                fallbacks.push(FallbackEntry {
                                    layer: "annotations".into(),
                                    requested: "gpu_compositor".into(),
                                    effective: "ass_overlay".into(),
                                    reason: format!("gpu overlay render failed: {e}"),
                                });
                                let docu = ann_remapped.take().unwrap();
                                let laid = crate::annotations::layout::to_canvas_space(
                                    &docu, &content_transform,
                                    doc.canvas.width, doc.canvas.height,
                                );
                                let ass = nexusvl_recorder::annotations_to_ass(
                                    &laid, doc.canvas.width, doc.canvas.height, out_ms,
                                );
                                let p = tmp.path().join("annotations.ass");
                                if std::fs::write(&p, ass).is_ok() {
                                    scene.burn_ass = Some(p.display().to_string());
                                }
                                ann_effective = RenderMode::AssOverlay;
                            }
                            _ => {
                                return Err(EngineError::Unsupported(format!(
                                    "annotations gpu_compositor render failed and fallback is not ass_overlay: {e}"
                                )));
                            }
                        }
                    }
                    if cap_effective == RenderMode::GpuCompositor && cap_remapped.is_some() {
                        match doc.tracks.captions.effective_fallback() {
                            RenderMode::AssOverlay => {
                                fallbacks.push(FallbackEntry {
                                    layer: "captions".into(),
                                    requested: "gpu_compositor".into(),
                                    effective: "ass_overlay".into(),
                                    reason: format!("gpu overlay render failed: {e}"),
                                });
                                let docu = cap_remapped.take().unwrap();
                                let ass = crate::captions::ass_write::to_ass(
                                    &docu, doc.canvas.width, doc.canvas.height,
                                );
                                let p = tmp.path().join("captions.ass");
                                if std::fs::write(&p, ass).is_ok() {
                                    scene.captions_ass = Some(p.display().to_string());
                                }
                                cap_effective = RenderMode::AssOverlay;
                            }
                            _ => {
                                return Err(EngineError::Unsupported(format!(
                                    "captions gpu_compositor render failed and fallback is not ass_overlay: {e}"
                                )));
                            }
                        }
                    }
                    warnings.push(format!(
                        "gpu overlay render failed — affected tracks fell back to ASS: {e}"
                    ));
                }
            }
        }
    }

    // --- v2 multi-track layers (E2) ------------------------------------------
    // Resolve tracks.layers[].clips[] into filter chains + input specs once —
    // identical for every encoder attempt. Warnings (caps, speed, missing
    // streams) are collected here; the graph itself is pure data.
    let layer_graph = layers::plan(
        &doc,
        &base_dir,
        tools.ffprobe.as_deref(),
        doc.canvas.width,
        doc.canvas.height,
        doc.canvas.fps,
        out_ms,
        #[cfg(feature = "wgpu")]
        Some((tools.ffmpeg.as_path(), tmp.path())),
        #[cfg(not(feature = "wgpu"))]
        None,
        &mut warnings,
    );

    // --- E5 encoder selection (§3) ---------------------------------------------
    // hw_accel:"none" forces sw_only; otherwise the preset/document policy
    // (auto|hw_prefer|sw_only) drives probe → smoke → sw fallback.
    let encoder_policy = if doc.export.hw_accel.as_deref() == Some("none") {
        "sw_only"
    } else {
        eff.encoder_policy.as_str()
    };
    let crf = eff.crf.unwrap_or_else(|| presets::default_crf(&eff.quality));
    if eff.quality == "archive" {
        warnings.push(
            "quality 'archive' = very low CRF — large files (h264 is not lossless)".into(),
        );
    }
    let mut sel = encoder_probe::select(
        &tools.ffmpeg,
        &eff.video_codec,
        encoder_policy,
        crf,
        &eff.encoder_preset,
        eff.bitrate_kbps,
        doc.canvas.fps,
        true,
    )?;
    // Every skipped hw candidate is a recorded fallback — never silent.
    for (cand, reason) in sel.skipped.drain(..) {
        fallbacks.push(FallbackEntry {
            layer: "encoder".into(),
            requested: cand,
            effective: sel.encoder.clone(),
            reason,
        });
    }
    let mut final_encoder = sel.encoder.clone();
    let mut final_hw_accel = sel.hw_accel.clone();

    // Metadata args (§5.1) — computed once, appended to every attempt.
    let (meta_args, mut meta_written) = metadata::args(eff.metadata.as_ref(), None);

    // Atomic output (E1.6): ffmpeg writes a sibling temp file; only a
    // successful run is renamed over the requested path — a failed or
    // crashed export never leaves a partial file at `output_path`.
    // Keep the final extension — ffmpeg infers the muxer from it.
    let tmp_out = match req.output_path.extension().and_then(|e| e.to_str()) {
        Some(ext) => req.output_path.with_file_name(format!(
            "{}.nexusvl-tmp.{ext}",
            req.output_path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "export".into())
        )),
        None => req.output_path.with_file_name(format!(
            "{}.nexusvl-tmp",
            req.output_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "export".into())
        )),
    };

    // Timeline markers → chapters: ffmetadata input mapped via
    // `-map_chapters`. Temp file lives next to the output and is removed
    // as soon as the ffmpeg run ends (success or failure).
    let chapters_tmp = if chapters::has_chapters(&doc.tracks.markers, out_ms) {
        match chapters::write_temp(&doc.tracks.markers, out_ms, &tmp_out) {
            Ok(p) => {
                meta_written.push("chapters".into());
                Some(p)
            }
            Err(e) => {
                warnings.push(format!("chapters temp file failed: {e}"));
                None
            }
        }
    } else {
        None
    };

    // --- ffmpeg argv + run -------------------------------------------------------
    // One retry allowed: a failing hw encoder falls back to libx264 once
    // (§4.2 optional auto-retry on transient encoder failure) with a
    // recorded FallbackEntry{layer:"encoder"}.
    emit_stage(&mut hooks, "encoding");
    let want_events = hooks.is_some();
    let mut last_argv: Vec<String> = Vec::new();
    let mut run_err: Option<EngineError> = None;
    for attempt in 0..2 {
        let venc = match encoder_probe::encoder_args_for(
            &final_encoder, crf, &eff.encoder_preset, eff.bitrate_kbps, doc.canvas.fps,
        ) {
            Some(v) => v,
            None => {
                run_err = Some(EngineError::Export(format!(
                    "no arg mapping for encoder '{final_encoder}'"
                )));
                break;
            }
        };
        let mut argv = build_argv(
            &doc, &scene, &plans, &screen_path,
            if camera_enabled { camera_path.as_deref() } else { None },
            screen_info.has_audio && doc.export.effective_audio_mode() != "none",
            &tmp_out, out_ms, &mut warnings,
            &venc, audio_codec, &meta_args,
            cursor_overlay_path.as_deref(),
            zoom_chain.as_ref().map(|(f, l)| (f.as_str(), l.as_str())),
            gpu_overlay_path.as_deref(),
            &layer_graph,
            chapters_tmp.as_deref(),
        );
        if want_events {
            // -progress is a global option; pipe:1 carries out_time blocks.
            argv.splice(1..1, ["-progress".into(), "pipe:1".into()]);
        }
        tracing::debug!(?argv, "editor export ffmpeg");
        last_argv = argv;

        let res = if want_events {
            let mut prog_cb = |p: media::FfmpegProgress| {
                if let Some(h) = hooks.as_deref_mut() {
                    if let Some(cb) = h.on_event.as_deref_mut() {
                        cb(ExportEvent::Ffmpeg(p));
                    }
                }
            };
            media::run_ffmpeg_progress(
                &tools.ffmpeg, &last_argv, EXPORT_TIMEOUT, out_ms,
                cancel_flag.as_deref(), &mut prog_cb,
            )
        } else {
            media::run_ffmpeg(&tools.ffmpeg, &last_argv, EXPORT_TIMEOUT)
        };

        match res {
            Ok(()) => {
                run_err = None;
                break;
            }
            Err(e) => {
                let retryable = encoder_probe::is_hw(&final_encoder)
                    && encoder_policy != "sw_only"
                    && attempt == 0
                    && !matches!(e, EngineError::Cancelled);
                if retryable {
                    fallbacks.push(FallbackEntry {
                        layer: "encoder".into(),
                        requested: final_encoder.clone(),
                        effective: "libx264".into(),
                        reason: format!("encode failed — sw fallback: {e}"),
                    });
                    warnings.push(format!(
                        "encoder '{final_encoder}' failed ({e}) — retrying with libx264"
                    ));
                    final_encoder = "libx264".into();
                    final_hw_accel = "none".into();
                    continue;
                }
                run_err = Some(e);
                break;
            }
        }
    }
    if let Some(p) = &chapters_tmp {
        let _ = std::fs::remove_file(p);
    }
    if let Some(e) = run_err {
        let _ = std::fs::remove_file(&tmp_out);
        return Err(e);
    }
    if !tmp_out.is_file() {
        return Err(EngineError::Export("ffmpeg exited 0 but output missing".into()));
    }
    // `overwrite` was validated above — reaching here means the target is
    // absent or replacement is authorized.
    emit_stage(&mut hooks, "muxing");
    if req.output_path.exists() {
        std::fs::remove_file(&req.output_path)
            .map_err(|e| EngineError::Export(format!("replace existing output: {e}")))?;
    }
    std::fs::rename(&tmp_out, &req.output_path)
        .map_err(|e| EngineError::Export(format!("publish output: {e}")))?;

    // --- thumbnail (§5.2) -------------------------------------------------------
    // Single-frame extract from the finished output; failure warns, never
    // fails the export.
    let mut thumb_info = None;
    if let Some(t) = &eff.thumbnail {
        if t.enabled {
            emit_stage(&mut hooks, "thumbnailing");
            let dest = match &t.path {
                Some(p) => {
                    let p = PathBuf::from(p);
                    if p.is_absolute() {
                        p
                    } else {
                        req.output_path
                            .parent()
                            .map(|d| d.join(&p))
                            .unwrap_or(p)
                    }
                }
                None => thumbnail::default_path(&req.output_path),
            };
            match thumbnail::extract(&tools.ffmpeg, &req.output_path, t.at_ms, &dest) {
                Ok(()) => {
                    thumb_info = Some(ThumbnailInfo {
                        path: Some(dest.display().to_string()),
                        at_ms: t.at_ms,
                    });
                }
                Err(e) => warnings.push(format!("thumbnail extract failed: {e}")),
            }
        }
    }

    // document_rev reflects the EFFECTIVE document: preset-resolved
    // layout/resolution are written back into doc.export before revision()
    // so two presets can't collide on the same rev (§E0.6 consumers).
    doc.export.resolution = eff.resolution;
    doc.export.aspect = eff.aspect.clone();
    doc.export.layout_template = eff.layout_template.clone();
    let canvas = crate::document::ExportResolution {
        w: doc.canvas.width,
        h: doc.canvas.height,
    };

    // Renderer report (C4/D-E3B-5): `requested`/`effective` describe the
    // overlay renderer across BOTH tracks — gpu wins over ass, ass over
    // none. `backend` is the pixel path actually used; parity stays
    // Approximate at PIPELINE level (ffmpeg base frame + overlay layer;
    // GPU-overlay vs ASS-overlay cross-backend parity is not proven —
    // HIGH-1/E3B-N1). The overlay compositor's own trait grade is
    // self-referential Exact and must not be read as a pipeline claim.
    let any_requested_gpu = ann_requested == RenderMode::GpuCompositor
        || cap_requested == RenderMode::GpuCompositor;
    let any_requested_ass = ann_requested == RenderMode::AssOverlay
        || cap_requested == RenderMode::AssOverlay;
    let rep_requested = if any_requested_gpu {
        "gpu_compositor"
    } else if any_requested_ass {
        "ass_overlay"
    } else {
        "none"
    };
    let any_effective_ass = ann_effective == RenderMode::AssOverlay
        || cap_effective == RenderMode::AssOverlay;
    let rep_effective = if gpu_ran {
        "gpu_compositor"
    } else if any_effective_ass {
        "ass_overlay"
    } else {
        "none"
    };
    Ok(ExportReport {
        ok: true,
        document_rev: doc.revision(),
        output_path: req.output_path.clone(),
        duration_ms: out_ms,
        renderer: RendererInfo {
            requested: rep_requested.into(),
            effective: rep_effective.into(),
            backend: if gpu_ran {
                crate::compositor::RendererBackend::GpuCompositor
            } else {
                crate::compositor::RendererBackend::FfmpegFilter
            },
            parity_grade: crate::compositor::ParityGrade::Approximate,
        },
        encoder: EncoderInfo {
            requested: eff.encoder_policy.clone(),
            effective: final_encoder,
            hw_accel: final_hw_accel,
        },
        layout: LayoutInfo {
            // Effective (post-fallback) template + derived canvas aspect —
            // E5L/D3: never the raw request, never "screen-fit".
            template: layout_plan.template.clone(),
            canvas,
            aspect: canvas_res.aspect.clone(),
        },
        annotations: TrackCounts {
            total: ann_counts.total,
            rendered: ann_counts.rendered,
            skipped: ann_counts.skipped,
            format: Some(if ann_on_gpu { "gpu".into() } else { "ass".into() }),
        },
        captions: cap_counts,
        metadata: MetadataInfo { written: meta_written },
        thumbnail: thumb_info,
        cursor: cursor_info,
        zoom: zoom_info,
        layers: (!layer_graph.is_empty()).then(|| LayersInfo {
            layers: layer_graph.layers_rendered,
            clips: layer_graph.clips_rendered,
            skipped: layer_graph.clips_skipped,
        }),
        effects: (!layer_graph.effects.is_empty()).then(|| EffectsInfo {
            applied: layer_graph.effects.iter().map(|e| e.applied).sum::<u32>(),
            rendered: layer_graph.effects.iter().map(|e| e.rendered).sum::<u32>(),
            packages: layer_graph.effects.clone(),
        }),
        settings: eff.clone(),
        fallbacks,
        warnings,
        job_id: None,
        command: last_argv,
    })
}

fn probe_or_warn(tools: &Tools, path: &Path, warnings: &mut Vec<String>) -> Result<MediaInfo> {
    match tools.ffprobe.as_deref() {
        Some(fp) => media::probe(fp, path),
        None => {
            warnings.push("ffprobe missing — media info unavailable, export continues blind".into());
            Ok(MediaInfo::default())
        }
    }
}

fn camera_file(doc: &RenderDocument, base: &Path) -> Option<PathBuf> {
    let name = doc.tracks.camera.file.as_ref().or(doc.source.camera.as_ref())?;
    let p = base.join(name);
    p.is_file().then_some(p)
}

/// ffmpeg seconds with millisecond precision.
fn secs(ms: i64) -> String {
    format!("{:.3}", ms as f64 / 1000.0)
}

/// Compose the full ffmpeg argv. Filter graph:
/// `trim/concat → [crop] → scale/fit(+bg) → subtitles → camera overlay →
/// fps/format`. Audio: `atrim/concat → aac` when the screen has audio.
#[allow(clippy::too_many_arguments)]
fn build_argv(
    doc: &RenderDocument,
    scene: &scene::Scene,
    plans: &[SegmentPlan],
    screen: &Path,
    camera: Option<&Path>,
    has_audio: bool,
    out: &Path,
    out_ms: i64,
    warnings: &mut Vec<String>,
    // `venc_args`: encoder output args from encoder_probe::encoder_args_for
    // (includes `-c:v` … rate-control flags).
    venc_args: &[String],
    // `audio_codec`: "aac" for mp4/mov (opus is degraded upstream).
    audio_codec: &str,
    // `meta_args`: `-metadata` pairs from metadata::args.
    meta_args: &[String],
    // E2: pre-rendered cursor overlay video (extra `-i`, last index).
    cursor_overlay: Option<&Path>,
    // E2: zoom filter fragment + its output label (`[vzoom]`), inserted
    // between `[vfit]` and the background composite.
    zoom_chain: Option<(&str, &str)>,
    // E3-B: pre-rendered GPU overlay video (annotations/captions), extra
    // `-i` appended after cursor — index = 1 + camera? + cursor?.
    gpu_overlay: Option<&Path>,
    // v2 (E2): resolved media-layer graph — inputs occupy ffmpeg indices
    // 1..=N right after the screen input; camera/cursor/gpu follow.
    layer_graph: &layers::LayerGraph,
    // Timeline markers → ffmetadata input (chapters); appended LAST.
    chapters: Option<&Path>,
) -> Vec<String> {
    let n = plans.len();
    let mut filters: Vec<String> = Vec::new();
    let mut labels_v = Vec::with_capacity(n);
    let mut labels_a = Vec::with_capacity(n);

    for (i, p) in plans.iter().enumerate() {
        filters.push(format!(
            "[0:v]trim=start={}:end={},setpts=PTS-STARTPTS[v{}]",
            secs(p.src_start_ms), secs(p.src_end_ms), i
        ));
        labels_v.push(format!("[v{i}]"));
        if has_audio {
            filters.push(format!(
                "[0:a]atrim=start={}:end={},asetpts=PTS-STARTPTS[a{}]",
                secs(p.src_start_ms), secs(p.src_end_ms), i
            ));
            labels_a.push(format!("[a{i}]"));
        }
    }

    // Concat (single segment reuses its trim labels directly).
    let (vcat, acat) = if n == 1 {
        (labels_v[0].clone(), if has_audio { "[a0]".to_string() } else { String::new() })
    } else {
        // concat consumes inputs per segment: [v0][a0][v1][a1]… — NOT
        // all-videos-then-all-audios (that mislinks pads for n>1).
        let ins: String = (0..n)
            .map(|i| {
                if has_audio {
                    format!("{}{}", labels_v[i], labels_a[i])
                } else {
                    labels_v[i].clone()
                }
            })
            .collect();
        let a_part = if has_audio { ":a=1" } else { ":a=0" };
        filters.push(format!("{ins}concat=n={n}:v=1{a_part}[vcat][acat]"));
        ("[vcat]".to_string(), if has_audio { "[acat]".to_string() } else { String::new() })
    };

    // Crop (pixel rect in source space) before scaling.
    let mut cur = vcat;
    if let Some(c) = doc.tracks.screen.crop {
        if c.w > 0 && c.h > 0 {
            filters.push(format!("{cur}crop={}:{}:{}:{}[vcrop]", c.w, c.h, c.x, c.y));
            cur = "[vcrop]".into();
        }
    }

    // Fit screen into its canvas rect. E5L `screen-fill-crop`: scale to
    // cover + crop overflow (no letterbox); otherwise fit + pad.
    let (sx, sy, sw, sh) = scene.screen_rect;
    if scene.fill_crop {
        filters.push(format!(
            "{cur}scale={sw}:{sh}:force_original_aspect_ratio=increase,crop={sw}:{sh},setsar=1[vfit]"
        ));
    } else {
        filters.push(format!(
            "{cur}scale={sw}:{sh}:force_original_aspect_ratio=decrease,pad={sw}:{sh}:(ow-iw)/2:(oh-ih)/2,setsar=1[vfit]"
        ));
    }
    // E2 zoom: segmented zoompan chain consumes [vfit], emits [vzoom];
    // without zoom the fitted stream flows straight to the background.
    let vcontent: String = match zoom_chain {
        Some((frag, label)) => {
            filters.push(frag.to_string());
            label.to_string()
        }
        None => "[vfit]".to_string(),
    };
    let vbg = if sx == 0 && sy == 0 && sw == scene.canvas_w as i64 && sh == scene.canvas_h as i64 {
        filters.push(format!("{vcontent}null[vout]"));
        "[vout]".to_string()
    } else {
        filters.push(format!(
            "color=c={}:s={}x{}:d={}:r={} [bg]; [bg]{vcontent}overlay={}:{}[vbg]",
            scene.background, scene.canvas_w, scene.canvas_h, secs(out_ms), scene.fps, sx, sy
        ));
        "[vbg]".to_string()
    };

    // --- E2 z-order (v2): screen → layers(bottom→top) → camera → cursor →
    // gpu-overlay → annotations → captions ---------------------------------
    // Media layers composite first (plan order = z-order, owner rule: upper
    // track wins). Each clip's secondary stream is PTS-aligned to its
    // output window via setpts; `enable=between(t,…)` gates the draw.
    let mut vcur = vbg;
    for (i, c) in layer_graph.video.iter().enumerate() {
        if c.pre_render {
            // WGSL-baked clip: `[idx:v]` is the clip span starting at PTS 0
            // — shift it to the clip's output start and overlay over its
            // window. The geometry/effect already ran inside the bake.
            let label = format!("[lvc{i}]");
            filters.push(format!(
                "[{}:v]setpts=PTS-STARTPTS+{:.3}/TB,setsar=1{label}",
                c.input_idx, c.t0_s
            ));
            filters.push(format!(
                "{vcur}{label}overlay=x={}:y={}:enable='between(t,{:.3},{:.3})':eof_action=pass:format=auto[lv{i}]",
                c.x, c.y, c.t0_s, c.t1_s
            ));
            vcur = format!("[lv{i}]");
            continue;
        }
        filters.push(c.filter.clone());
        // Slide/zoom transitions carry per-frame position expressions;
        // static clips keep the constant x:y form.
        let pos = match &c.pos_expr {
            Some((xe, ye)) => format!("x='{xe}':y='{ye}'"),
            None => format!("x={}:y={}", c.x, c.y),
        };
        if let Some(mode) = c.blend.and_then(|b| b.ffmpeg_mode()) {
            // W-073-P3 non-normal blend: ffmpeg `overlay` has no blend
            // option, so composite the clip's static rect through the
            // `blend` filter — split the accumulated frame, crop the
            // clip rect (trim keeps output PTS for framesync pairing),
            // blend clip(top)×region(bottom), overlay the result back.
            // c3 stays `normal` → the clip's alpha (fades/wipe) wins.
            filters.push(format!("{vcur}split=2[vba{i}][vbb{i}]"));
            filters.push(format!(
                "[vba{i}]trim=start={:.3}:end={:.3},crop={}:{}:{}:{}[vbr{i}]",
                c.t0_s, c.t1_s, c.w, c.h, c.x, c.y
            ));
            filters.push(format!(
                "{}[vbr{i}]blend=c0_mode={mode}:c1_mode={mode}:c2_mode={mode}:c3_mode=normal[vbl{i}]",
                c.label
            ));
            // framesync output PTS follows the inputs; re-anchor to the
            // clip window so `enable` gating is exact either way.
            filters.push(format!(
                "[vbl{i}]setpts=PTS-STARTPTS+{:.3}/TB[vblt{i}]",
                c.t0_s
            ));
            filters.push(format!(
                "[vbb{i}][vblt{i}]overlay={}:enable='between(t,{:.3},{:.3})':eof_action=pass:format=auto[lv{i}]",
                pos, c.t0_s, c.t1_s
            ));
        } else {
            filters.push(format!(
                "{vcur}{}overlay={}:enable='between(t,{:.3},{:.3})':eof_action=pass:format=auto[lv{i}]",
                c.label, pos, c.t0_s, c.t1_s
            ));
        }
        vcur = format!("[lv{i}]");
    }

    // Camera PiP — above media layers, below generated overlays/text.
    let vcam = if let (Some(_cam), Some(place)) = (camera, scene.camera.as_ref()) {
        let cam_idx = 1 + layer_graph.inputs.len();
        let off_s = place.offset_ms as f64 / 1000.0;
        filters.push(format!("[{cam_idx}:v]setpts=PTS{:+.3}/TB,scale={}: -2[cam]", off_s, place.w).replace(": -2", ":-2"));
        filters.push(format!(
            "{vcur}[cam]overlay={}:{}:eof_action=repeat:format=auto[vcam]",
            place.x, place.y
        ));
        "[vcam]".to_string()
    } else {
        vcur
    };

    // E2 cursor overlay: full-canvas RGBA intermediate overlaid at 0,0.
    let vcur2 = if cursor_overlay.is_some() {
        let idx = 1 + layer_graph.inputs.len() + camera.map(|_| 1usize).unwrap_or(0);
        filters.push(format!(
            "{vcam}[{idx}:v]overlay=0:0:format=auto:eof_action=pass[vcursor]"
        ));
        "[vcursor]".to_string()
    } else {
        vcam
    };

    // E3-B GPU overlay sits above cursor, below BOTH text stages.
    let vgpu = if gpu_overlay.is_some() {
        let idx = 1
            + layer_graph.inputs.len()
            + camera.map(|_| 1usize).unwrap_or(0)
            + cursor_overlay.map(|_| 1usize).unwrap_or(0);
        filters.push(format!(
            "{vcur2}[{idx}:v]overlay=0:0:format=auto:eof_action=pass[vgpu]"
        ));
        "[vgpu]".to_string()
    } else {
        vcur2
    };

    // Mixed-mode caveat: captions on GPU + annotations on ASS → the ASS
    // burn lands ABOVE the GPU captions (gpu stage precedes both ASS
    // stages). Rare config; surfaced, not silently wrong.
    if gpu_overlay.is_some() && scene.burn_ass.is_some() && scene.captions_ass.is_none() {
        warnings.push(
            "mixed overlay modes: ASS annotations render above GPU captions — captions may be covered".into(),
        );
    }

    // Annotations burn (ASS) — top text-adjacent stage under captions.
    let vsub = if let Some(ass) = &scene.burn_ass {
        let esc = annotations::escape_subtitles_path(Path::new(ass));
        filters.push(format!("{vgpu}subtitles={esc}[vsub]"));
        "[vsub]".to_string()
    } else {
        vgpu
    };

    // Captions burn (E3) — topmost stage: captions always on top.
    let vcap = if let Some(ass) = &scene.captions_ass {
        let esc = annotations::escape_subtitles_path(Path::new(ass));
        filters.push(format!("{vsub}subtitles={esc}[vcap]"));
        "[vcap]".to_string()
    } else {
        vsub
    };

    filters.push(format!("{vcap}fps={},format=yuv420p[vout2]", scene.fps));

    // --- audio bus -------------------------------------------------------------
    // Screen concat ([acat]/[a0]) + v2 layer clip chains → amix
    // (normalize=0 + alimiter). Without layer audio the v1 map is
    // bit-identical (`-map [acat]` / `-an`).
    let mut a_ins: Vec<String> = Vec::new();
    if has_audio {
        a_ins.push(acat.clone());
    }
    for a in &layer_graph.audio {
        filters.push(a.filter.clone());
        a_ins.push(a.label.clone());
    }
    let audio_map: Option<String> = if layer_graph.audio.is_empty() {
        has_audio.then(|| acat.clone())
    } else {
        filters.push(format!(
            "{}amix=inputs={}:normalize=0:duration=longest,alimiter=limit=0.95,atrim=0:{},asetpts=PTS-STARTPTS[amix]",
            a_ins.concat(),
            a_ins.len(),
            secs(out_ms)
        ));
        Some("[amix]".to_string())
    };

    // --- argv ------------------------------------------------------------------
    // C2: canon audioPolicy/legacy audio → effective mode. Stream copy is
    // impossible once audio passes the concat filter graph — the export
    // always re-encodes (or drops audio on "none").
    match doc.export.effective_audio_mode() {
        "copy" | "copy_if_aac" => {
            warnings.push("audio copy impossible after segment filters — using re-encode".into());
        }
        "none" => {}
        _ => {}
    }
    // Input registry — every `-i` gets an InputSpec; filter chains
    // reference the indices assigned here. Contractual order:
    //   0 = screen, 1..=N = layer_graph.inputs (same order),
    //   then camera, cursor overlay, gpu overlay, chapters (ffmetadata).
    // plan() assigns clip input_idx assuming exactly this layout.
    let mut inputs: Vec<layers::InputSpec> =
        Vec::with_capacity(5 + layer_graph.inputs.len());
    inputs.push(layers::InputSpec { path: screen.to_path_buf(), pre_args: Vec::new(), pre_render: false });
    inputs.extend(layer_graph.inputs.iter().cloned());
    if let Some(c) = camera {
        inputs.push(layers::InputSpec { path: c.to_path_buf(), pre_args: Vec::new(), pre_render: false });
    }
    if let Some(c) = cursor_overlay {
        inputs.push(layers::InputSpec { path: c.to_path_buf(), pre_args: Vec::new(), pre_render: false });
    }
    if let Some(g) = gpu_overlay {
        inputs.push(layers::InputSpec { path: g.to_path_buf(), pre_args: Vec::new(), pre_render: false });
    }
    // Chapters input is ALWAYS last so clip/camera/cursor/gpu indices
    // stay stable; `-f ffmetadata` makes ffmpeg parse it as tags only.
    let chapters_idx = chapters.map(|p| {
        inputs.push(layers::InputSpec {
            path: p.to_path_buf(),
            pre_args: vec!["-f".into(), "ffmetadata".into()],
            pre_render: false,
        });
        inputs.len() - 1
    });
    let mut argv: Vec<String> = vec![
        "-hide_banner".into(), "-loglevel".into(), "error".into(), "-y".into(),
    ];
    for spec in &inputs {
        argv.extend(spec.pre_args.iter().cloned());
        argv.push("-i".into());
        argv.push(spec.path.display().to_string());
    }
    argv.push("-filter_complex".into());
    argv.push(filters.join(";"));
    argv.push("-map".into());
    argv.push("[vout2]".into());
    match audio_map {
        Some(lbl) => {
            argv.push("-map".into());
            argv.push(lbl);
            argv.extend(["-c:a".into(), audio_codec.into(), "-b:a".into(), "192k".into()]);
        }
        None => argv.push("-an".into()),
    }
    argv.extend(venc_args.iter().cloned());
    argv.extend(["-t".into(), secs(out_ms)]);
    if let Some(idx) = chapters_idx {
        argv.extend(["-map_chapters".into(), idx.to_string()]);
    }
    argv.extend(meta_args.iter().cloned());
    argv.extend([
        "-movflags".into(), "+faststart".into(),
        out.display().to_string(),
    ]);
    argv
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::*;
    use crate::timeline::resolve_segments;

    fn doc() -> RenderDocument {
        RenderDocument {
            schema_version: 1,
            project_id: None,
            source: RenderSource {
                project_dir: None, screen: "screen.mp4".into(),
                camera: None, cursor: None, annotations: None, meta: None, captions: None,
            },
            canvas: Canvas { width: 640, height: 360, fps: 30, background: "#000000".into() },
            timeline: RenderTimeline {
                duration_ms: 4_000,
                segments: vec![
                    Segment { id: "a".into(), start_ms: 1_000, end_ms: 3_000, enabled: true },
                ],
            },
            tracks: TrackSet::default(),
            export: ExportSettings::default(),
            preview: crate::document::PreviewConfig::default(),
        }
    }

    #[test]
    fn argv_single_segment_trim_and_maps() {
        let d = doc();
        let plans = resolve_segments(&d.timeline.segments, 4_000);
        let pl = layout_templates::resolve_layout(None, 640, 360, (640, 360), 0.0);
        let sc = build_scene(&d, plans.clone(), (640, 360), None, None, None, &pl);
        let mut w = Vec::new();
        let venc = encoder_probe::encoder_args_for("libx264", 20, "veryfast", None, 30).unwrap();
        let argv = build_argv(&d, &sc, &plans, Path::new("screen.mp4"), None, true, Path::new("out.mp4"), 2_000, &mut w, &venc, "aac", &[], None, None, None, &layers::LayerGraph::default(), None);
        let joined = argv.join(" ");
        assert!(joined.contains("trim=start=1.000:end=3.000"), "{joined}");
        assert!(joined.contains("-map [vout2]"));
        assert!(joined.contains("-map [a0]"), "single-seg audio passthrough label");
        assert!(joined.contains("libx264") && joined.contains("+faststart"));
        assert!(joined.contains("-t 2.000"));
    }

    #[test]
    fn argv_multisegment_concat_and_camera() {
        let mut d = doc();
        d.timeline.segments = vec![
            Segment { id: "a".into(), start_ms: 0, end_ms: 1_000, enabled: true },
            Segment { id: "b".into(), start_ms: 2_000, end_ms: 4_000, enabled: true },
        ];
        d.tracks.camera.enabled = true;
        d.tracks.camera.offset_ms = 250;
        let plans = resolve_segments(&d.timeline.segments, 4_000);
        let pl = layout_templates::resolve_layout(None, 640, 360, (640, 360), 0.0);
        let sc = build_scene(&d, plans.clone(), (640, 360), Some((320, 240)), Some("/tmp/a.ass".into()), None, &pl);
        let mut w = Vec::new();
        let venc = encoder_probe::encoder_args_for("libx264", 20, "veryfast", None, 30).unwrap();
        let argv = build_argv(&d, &sc, &plans, Path::new("screen.mp4"), Some(Path::new("cam.mp4")), true, Path::new("out.mp4"), 3_000, &mut w, &venc, "aac", &[], None, None, None, &layers::LayerGraph::default(), None);
        let joined = argv.join(" ");
        assert!(joined.contains("concat=n=2:v=1:a=1"), "{joined}");
        assert!(joined.contains("subtitles="), "ass burn present");
        assert!(joined.contains("overlay="), "camera overlay present");
        assert!(joined.contains("setpts=PTS+0.250/TB"), "camera offset");
        assert_eq!(argv.iter().filter(|a| *a == "-i").count(), 2, "two inputs");
    }

    #[test]
    fn debug_argv_social_canvas() {
        let mut d = doc();
        d.canvas.width = 270;
        d.canvas.height = 480;
        let plans = resolve_segments(&d.timeline.segments, 4_000);
        let pl = layout_templates::resolve_layout(None, 270, 480, (64, 48), 0.0);
        eprintln!("plan.screen_rect={:?} fill_crop={}", pl.screen_rect, pl.fill_crop);
        let sc = build_scene(&d, plans.clone(), (64, 48), None, None, None, &pl);
        let mut w = Vec::new();
        let venc = encoder_probe::encoder_args_for("libx264", 20, "veryfast", None, 30).unwrap();
        let argv = build_argv(&d, &sc, &plans, Path::new("screen.mp4"), None, true, Path::new("out.mp4"), 2_000, &mut w, &venc, "aac", &[], None, None, None, &layers::LayerGraph::default(), None);
        eprintln!("ARGV: {}", argv.join(" "));
    }

    /// W-073-P3: a non-normal clip blend emits the split/crop/blend/
    /// overlay region composite instead of a plain overlay.
    #[test]
    fn argv_blend_mode_uses_blend_filter_stage() {
        let d = doc();
        let plans = resolve_segments(&d.timeline.segments, 4_000);
        let pl = layout_templates::resolve_layout(None, 640, 360, (640, 360), 0.0);
        let sc = build_scene(&d, plans.clone(), (640, 360), None, None, None, &pl);
        let mut graph = layers::LayerGraph::default();
        graph.video.push(layers::ClipChain {
            input_idx: 1,
            filter: "[1:v]trim=0,scale=32:24,setsar=1[lvc0]".into(),
            label: "[lvc0]".into(),
            x: 8,
            y: 8,
            pos_expr: None,
            t0_s: 1.0,
            t1_s: 2.0,
            w: 32,
            h: 24,
            blend: Some(BlendMode::Multiply),
            pre_render: false,
        });
        let mut w = Vec::new();
        let venc = encoder_probe::encoder_args_for("libx264", 20, "veryfast", None, 30).unwrap();
        let argv = build_argv(&d, &sc, &plans, Path::new("screen.mp4"), None, true, Path::new("out.mp4"), 2_000, &mut w, &venc, "aac", &[], None, None, None, &graph, None);
        let joined = argv.join(" ");
        assert!(joined.contains("split=2[vba0][vbb0]"), "{joined}");
        assert!(joined.contains("crop=32:24:8:8"), "{joined}");
        assert!(joined.contains("blend=c0_mode=multiply:c1_mode=multiply:c2_mode=multiply:c3_mode=normal"), "{joined}");
        assert!(joined.contains("setpts=PTS-STARTPTS+1.000/TB"), "{joined}");
        assert!(joined.contains("[vbb0][vblt0]overlay=x=8:y=8:enable='between(t,1.000,2.000)'"), "{joined}");
    }

    #[test]
    fn argv_no_audio_uses_an() {
        let d = doc();
        let plans = resolve_segments(&d.timeline.segments, 4_000);
        let pl = layout_templates::resolve_layout(None, 640, 360, (640, 360), 0.0);
        let sc = build_scene(&d, plans.clone(), (640, 360), None, None, None, &pl);
        let mut w = Vec::new();
        let venc = encoder_probe::encoder_args_for("libx264", 20, "veryfast", None, 30).unwrap();
        let argv = build_argv(&d, &sc, &plans, Path::new("s.mp4"), None, false, Path::new("o.mp4"), 2_000, &mut w, &venc, "aac", &[], None, None, None, &layers::LayerGraph::default(), None);
        let joined = argv.join(" ");
        assert!(joined.contains("-an"));
        assert!(!joined.contains("atrim"));
        assert!(!joined.contains("-c:a"));
    }

    /// CODEX-wede3areview MED-1: `fallback: gpu_compositor` must degrade to
    /// ass_overlay with a recorded FallbackEntry — never panic.
    #[test]
    fn resolve_mode_gpu_fallback_coerces_to_ass() {
        let mut fbs = Vec::new();
        let mut warns = Vec::new();
        let m = resolve_render_mode(
            RenderMode::GpuCompositor, RenderMode::GpuCompositor, false,
            "no adapter", "annotations", &mut fbs, &mut warns,
        ).unwrap();
        assert_eq!(m, RenderMode::AssOverlay);
        assert_eq!(fbs.len(), 1);
        assert_eq!(fbs[0].effective, "ass_overlay");
        assert!(!warns.is_empty());
    }

    #[test]
    fn resolve_mode_none_fallback_is_hard_error() {
        let mut fbs = Vec::new();
        let mut warns = Vec::new();
        let r = resolve_render_mode(
            RenderMode::GpuCompositor, RenderMode::None, false,
            "no adapter", "captions", &mut fbs, &mut warns,
        );
        assert!(r.is_err());
        assert!(fbs.is_empty());
    }

    #[test]
    fn resolve_mode_gpu_ready_and_non_gpu_passthrough() {
        let mut fbs = Vec::new();
        let mut warns = Vec::new();
        assert_eq!(
            resolve_render_mode(RenderMode::GpuCompositor, RenderMode::None, true, "", "a", &mut fbs, &mut warns).unwrap(),
            RenderMode::GpuCompositor
        );
        assert_eq!(
            resolve_render_mode(RenderMode::AssOverlay, RenderMode::None, false, "", "a", &mut fbs, &mut warns).unwrap(),
            RenderMode::AssOverlay
        );
        assert!(fbs.is_empty() && warns.is_empty());
    }
}
