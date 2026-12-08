//! [`PreviewSession`] — E4 preview orchestration (accept §0/§4/§5).
//!
//! Owns the full preview pipeline for one [`RenderDocument`]:
//!
//! ```text
//! open → resolve (preset → canvas → layout plan → remapped tracks)
//!      → PlaybackClock + DecodeScheduler + FrameCache + SceneCompositor
//! play/pause/seek/scrub/step → generation-tokened target changes
//! present → cache → decode (scheduler) → compose → surface.present
//! ```
//!
//! **Same-resolution rule (D-E4-3/D4):** the session resolves canvas,
//! layout plan, content transform and remapped annotation/caption docs
//! with the *same functions and inputs* as `export_headless_ex` — no
//! preview-only layout math. `document_rev` is the canonical
//! [`RenderDocument::revision`] computed on the same effective-mutated
//! document export produces (N1: rev(input doc) == rev(export report) ==
//! preview cache identity).
//!
//! Decode is synchronous per presented frame (scheduler orders +
//! cancels); a threaded decode-ahead pool is a desktop follow-up —
//! cached frames are identical regardless of decode scheduling.

use crate::compositor::{AssetContext, FrameTarget, SegmentResolver};
use crate::document::{LayerKind, RenderDocument, RenderMode};
use crate::error::{EngineError, Result};
use crate::export::layout_templates::{self, LayoutPlan};
use crate::export::presets;
use crate::layout::CanvasLayoutTransform;
use crate::media::ffmpeg::Tools;
use crate::scene::CameraPlacement;
use crate::timeline::clips::apply_layer_caps;
use crate::timeline::{clips_at, output_duration, resolve_clips, resolve_segments, ClipPlan};
use crate::zoom::ZoomPlan;
use nexusvl_recorder::project::AnnotationDocument;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::time::Instant;

use super::audio::{
    AudioDecoder, AudioDecoderSet, AudioDecoderSpec, AudioMixer, AudioWindow, ClipBed,
    FfmpegAudioDecoder, PcmSource, SAMPLE_RATE as AUDIO_RATE,
};
use super::cache::{CacheKey, CacheLimits, CachedFrame, FrameCache, QualityTier};
use super::clock::{ClockState, PlaybackClock, PlaybackEvent};
use super::degrade::{validate_config, DegradeController, DegradeLevel, PressureSample};
use super::scheduler::{DecodedFrame, DecodedRaw, DecodeScheduler, FfmpegDecoder, FrameDecoder, PriorityDecodeScheduler};
use super::scene_compositor::{ClipDraw, LayerFrame, SceneCompositor, SceneSpec};
use super::surface::{PreviewSurface, SurfaceKind};
use crate::captions::CaptionDocument;

/// What the host hands to [`PreviewSession::open`].
pub struct PreviewOpenRequest {
    pub project_dir: PathBuf,
    pub document: RenderDocument,
    pub ffmpeg_path: Option<PathBuf>,
    pub ffprobe_path: Option<PathBuf>,
    /// Pre-loaded annotation doc (output-timeline remap happens inside).
    pub annotations: Option<AnnotationDocument>,
    /// Pre-loaded caption doc.
    pub captions: Option<CaptionDocument>,
    /// Optional surface to present into.
    pub surface: Option<Box<dyn PreviewSurface>>,
}

/// Caller-supplied decoder for one media-layer source file (v2
/// `tracks.layers[].clips[]`). Keyed by the project-relative
/// `ClipSource.file` the clips reference.
pub struct LayerDecoderSpec {
    pub file: String,
    pub decoder: Box<dyn FrameDecoder>,
}

/// [`FrameDecoder`] for still images: decodes once, then replays the
/// cached frame for any source timestamp (image clips have no timeline).
struct StillDecoder {
    inner: Box<dyn FrameDecoder>,
    frame: Option<DecodedRaw>,
}

impl StillDecoder {
    fn new(inner: Box<dyn FrameDecoder>) -> Self {
        StillDecoder { inner, frame: None }
    }
}

impl FrameDecoder for StillDecoder {
    fn decode(&mut self, _src_ms: i64) -> Result<DecodedRaw> {
        if self.frame.is_none() {
            self.frame = Some(self.inner.decode(0)?);
        }
        Ok(self.frame.clone().expect("just filled"))
    }
}

/// Cursor overlay state for preview (E4P parity): the same solved inputs
/// export feeds `cursor_overlay::render_overlay`, rasterized per frame
/// through the shared `rasterize` — identical pixels, no .mov roundtrip.
struct CursorOverlayRt {
    /// content-capture → canvas transform (crop-aware, same as export).
    transform: CanvasLayoutTransform,
    frames: Vec<crate::cursor::smooth::CursorFrame>,
    pulses: Vec<crate::cursor::pulse::Pulse>,
    size_px: f64,
    pack: String,
    click: crate::document::ClickPulse,
}

/// Session-level events (clock events are forwarded inside).
#[derive(Debug, Clone)]
pub enum PreviewEvent {
    Clock(PlaybackEvent),
    FramePresented {
        out_ms: i64,
        frame_index: u64,
        quality: QualityTier,
        latency_ms: u64,
        from_cache: bool,
    },
    Warning(String),
    Error(String),
    Degraded { level: DegradeLevel },
}

/// Observable counters for `editor_preview_stats` / reports.
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewSessionStats {
    pub frames_presented: u64,
    pub frames_from_cache: u64,
    pub frames_decoded: u64,
    pub frames_dropped_stale: u64,
    pub decode_calls: u64,
    pub last_frame_latency_ms: u64,
}

/// Serde-able state snapshot for Tauri `editor_preview_state`.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewStateSnapshot {
    pub state: ClockState,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub rate: f64,
    pub generation: u64,
    pub document_rev: String,
    pub canvas: (u32, u32, u32), // w,h,fps
    pub degrade_level: DegradeLevel,
    pub surface_kind: Option<SurfaceKind>,
    pub overlays_degraded: bool,
}

/// Live preview session.
pub struct PreviewSession {
    doc: RenderDocument,
    /// Canonical rev — same value export would report (N1).
    document_rev: String,
    duration_ms: i64,
    canvas_w: u32,
    canvas_h: u32,
    fps: u32,
    /// Kept for overlay re-remap on doc changes (desktop follow-up).
    #[allow(dead_code)]
    resolver: SegmentResolver,
    compositor: SceneCompositor,
    scheduler: PriorityDecodeScheduler<SegmentResolver, Box<dyn FrameDecoder>>,
    cam_decoder: Option<Box<dyn FrameDecoder>>,
    cam_offset_ms: i64,
    /// v2 media layers resolved onto the output timeline (z-order kept).
    clip_plans: Vec<ClipPlan>,
    /// Canvas placement per clip, keyed `(layer_index, clip_index)`.
    clip_draws: HashMap<(usize, usize), ClipDraw>,
    /// One decoder per unique visual clip source file.
    layer_decoders: HashMap<String, Box<dyn FrameDecoder>>,
    /// E4P audio bus — `None` when the document has no audible content.
    audio: Option<AudioMixer>,
    /// Solved zoom plan (output frames); `None` = static min-scale view.
    zoom_plan: Option<ZoomPlan>,
    /// Cursor sprite+pulse overlay inputs; `None` = cursor disabled.
    cursor_overlay: Option<CursorOverlayRt>,
    clock: PlaybackClock,
    cache: FrameCache,
    degrade: DegradeController,
    surface: Option<Box<dyn PreviewSurface>>,
    /// Shared immutable assets (fonts/sprites resolve per E3 contract).
    #[allow(dead_code)]
    assets: AssetContext,
    events: VecDeque<PreviewEvent>,
    stats: PreviewSessionStats,
    warnings: Vec<String>,
    #[allow(dead_code)]
    tools: Option<Tools>,
    /// GPU visual-effect passes (feature `wgpu`); `None` when no clip carries
    /// a drawable WGSL package or the adapter is unavailable. Each clip's
    /// chain runs post-decode, pre-compose.
    #[cfg(feature = "wgpu")]
    wgsl: Option<PreviewWgsl>,
    #[allow(dead_code)]
    project_dir: PathBuf,
}

/// Result of [`PreviewSession::render_at_inner`].
struct Rendered {
    target: FrameTarget,
    from_cache: bool,
}

/// GPU visual-effect pass for preview: the WGSL runtime (feature `wgpu`)
/// plus the compiled effect chain of every visual clip that carries a
/// drawable package. Applied to a decoded source frame after ffmpeg-decode
/// and before scene compositing — the preview mirror of export's video
/// effect chain.
#[cfg(feature = "wgpu")]
struct PreviewWgsl {
    runtime: crate::wgsl::runtime::WgslEffectRuntime,
    passes: HashMap<(usize, usize), Vec<PreviewWgslPass>>,
}

#[cfg(feature = "wgpu")]
struct PreviewWgslPass {
    pass: crate::wgsl::runtime::CompiledWgslPass,
    params: std::collections::BTreeMap<String, f64>,
}

#[cfg(feature = "wgpu")]
impl PreviewWgsl {
    /// Build the GPU pass set for `doc`, or `None` when no clip carries a
    /// visual WGSL package or no adapter exists (a warning, never a hard
    /// error — the preview degrades to untinted frames).
    fn build(
        catalogue: &crate::effects::EffectCatalogue,
        doc: &RenderDocument,
        warnings: &mut Vec<String>,
    ) -> Option<PreviewWgsl> {
        let drawable = |effect: &&crate::document::AppliedEffect| {
            effect.enabled
                && catalogue
                    .get(&effect.id)
                    .is_some_and(|pkg| pkg.kind.is_video() && pkg.wgsl.is_some())
        };
        let any = doc
            .tracks
            .layers
            .iter()
            .filter(|l| l.enabled && l.is_visual())
            .any(|l| l.clips.iter().any(|c| c.effects.iter().any(|e| drawable(&e))));
        if !any {
            return None;
        }
        let runtime = match crate::wgsl::runtime::WgslEffectRuntime::new() {
            Ok(rt) => rt,
            Err(e) => {
                warnings.push(format!(
                    "preview GPU unavailable — visual effects not rendered: {e}"
                ));
                return None;
            }
        };
        let mut passes: HashMap<(usize, usize), Vec<PreviewWgslPass>> = HashMap::new();
        for (li, layer) in doc.tracks.layers.iter().enumerate() {
            if !layer.enabled || !layer.is_visual() {
                continue;
            }
            for (ci, clip) in layer.clips.iter().enumerate() {
                let mut chain = Vec::new();
                for effect in clip.effects.iter().filter(|e| e.enabled) {
                    let Some(pkg) = catalogue.get(&effect.id) else {
                        continue;
                    };
                    if !pkg.kind.is_video() || pkg.wgsl.is_none() {
                        continue;
                    }
                    match runtime.compile_package(pkg) {
                        Ok(pass) => chain.push(PreviewWgslPass {
                            pass,
                            params: effect.params.clone(),
                        }),
                        Err(e) => warnings.push(format!(
                            "layer '{}' clip '{}': visual effect '{}' compile failed — not rendered: {e}",
                            layer.id, clip.id, effect.id
                        )),
                    }
                }
                if !chain.is_empty() {
                    passes.insert((li, ci), chain);
                }
            }
        }
        if passes.is_empty() {
            None
        } else {
            Some(PreviewWgsl { runtime, passes })
        }
    }

    /// Run this clip's effect chain over a decoded frame, replacing its
    /// RGBA in place when an effect output is produced.
    fn apply(
        &self,
        layer: usize,
        clip: usize,
        raw: &mut DecodedRaw,
        out_ms: i64,
        warnings: &mut Vec<String>,
    ) {
        let Some(chain) = self.passes.get(&(layer, clip)) else {
            return;
        };
        let time = out_ms as f32 / 1000.0;
        let empty = std::collections::BTreeMap::new();
        for step in chain {
            match self.runtime.render_rgba(
                &step.pass,
                crate::wgsl::runtime::WgslFrameInput {
                    rgba: &raw.rgba,
                    width: raw.width,
                    height: raw.height,
                    time,
                    intensity: 1.0,
                    clip_time: time,
                    values: &step.params,
                    defaults: &empty,
                },
            ) {
                Ok(out) => raw.rgba = out,
                Err(e) => warnings.push(format!("preview visual effect render failed: {e}")),
            }
        }
    }
}

impl PreviewSession {
    /// Open a preview session: resolves tools, probes media, applies the
    /// same effective-layout pipeline as export, builds clock/cache/
    /// scheduler/compositor.
    pub fn open(req: PreviewOpenRequest) -> Result<Self> {
        let document = req.document;
        document.validate().map_err(EngineError::Export)?;
        let tools = Tools::resolve(req.ffmpeg_path.as_deref(), req.ffprobe_path.as_deref())?;
        let base = req.project_dir.clone();
        let screen_path = base.join(&document.source.screen);
        if !screen_path.is_file() {
            return Err(EngineError::Media(format!(
                "screen missing: {}",
                screen_path.display()
            )));
        }
        // Media info: ffprobe when present; otherwise assume canvas dims
        // (documented blind-preview fallback, same spirit as export's
        // probe_or_warn — decode still reads real frame bytes).
        let screen_info = match tools.ffprobe.as_deref() {
            Some(fp) => crate::media::ffmpeg::probe(fp, &screen_path)?,
            None => crate::media::ffmpeg::MediaInfo {
                width: document.canvas.width,
                height: document.canvas.height,
                ..Default::default()
            },
        };
        let mut warnings = Vec::new();
        if tools.ffprobe.is_none() {
            warnings.push(
                "ffprobe missing — preview assumes canvas-sized source (blind)".into(),
            );
        }
        let src_duration = if screen_info.duration_ms > 0 {
            screen_info.duration_ms
        } else {
            document.timeline.duration_ms
        };
        let cam_path = camera_file(&document, &base);
        let cam_info = match (document.tracks.camera.enabled, &cam_path) {
            (true, Some(p)) if p.is_file() => tools
                .ffprobe
                .as_deref()
                .and_then(|f| crate::media::ffmpeg::probe(f, p).ok()),
            _ => None,
        };
        let screen_size = (
            if screen_info.width > 0 { screen_info.width } else { document.canvas.width },
            if screen_info.height > 0 { screen_info.height } else { document.canvas.height },
        );

        let screen_dec: Box<dyn FrameDecoder> = Box::new(FfmpegDecoder::new(
            tools.ffmpeg.clone(),
            screen_path.clone(),
            screen_size,
        ));
        let cam_size = cam_info.as_ref().map(|c| (c.width, c.height));
        let cam_dec: Option<Box<dyn FrameDecoder>> = cam_info.as_ref().and_then(|ci| {
            cam_path.clone().map(|p| {
                Box::new(FfmpegDecoder::new(
                    tools.ffmpeg.clone(),
                    p,
                    (ci.width, ci.height),
                )) as Box<dyn FrameDecoder>
            })
        });

        // v2 media layers: one decoder per unique visual clip source.
        // Still images get a caching decoder (image files have no
        // meaningful `-ss` timeline). Missing files warn, never block.
        // Only files referenced by cap-surviving visual plans get a
        // decoder — same shed set as export.
        let (capped_plans, _) = apply_layer_caps(&resolve_clips(&document));
        let kept_visual_files: HashSet<String> = capped_plans
            .iter()
            .filter(|p| p.layer_kind.is_visual())
            .map(|p| p.file.clone())
            .collect();
        // Audio bus: files referenced by cap-surviving, unmuted
        // audio-kind plans (muted clips never reach the mix).
        let kept_audio_files: HashSet<String> = capped_plans
            .iter()
            .filter(|p| p.layer_kind == LayerKind::Audio && !p.muted)
            .map(|p| p.file.clone())
            .collect();
        let mut layer_specs: Vec<LayerDecoderSpec> = Vec::new();
        {
            let mut seen = HashSet::new();
            for layer in &document.tracks.layers {
                if !layer.enabled || !layer.is_visual() {
                    continue;
                }
                for clip in &layer.clips {
                    if !seen.insert(clip.source.file.clone())
                        || !kept_visual_files.contains(&clip.source.file)
                        || !crate::document::is_safe_project_rel(&clip.source.file)
                    {
                        continue;
                    }
                    let path = base.join(&clip.source.file);
                    if !path.is_file() {
                        warnings.push(format!(
                            "layer media missing: {}",
                            clip.source.file
                        ));
                        continue;
                    }
                    let still = layer.render_kind() == LayerKind::Image;
                    let size = tools
                        .ffprobe
                        .as_deref()
                        .and_then(|f| crate::media::ffmpeg::probe(f, &path).ok())
                        .map(|i| (i.width.max(1), i.height.max(1)))
                        .unwrap_or((document.canvas.width.max(1), document.canvas.height.max(1)));
                    let dec: Box<dyn FrameDecoder> = Box::new(FfmpegDecoder::new(
                        tools.ffmpeg.clone(),
                        path,
                        size,
                    ));
                    layer_specs.push(LayerDecoderSpec {
                        file: clip.source.file.clone(),
                        decoder: if still {
                            Box::new(StillDecoder::new(dec))
                        } else {
                            dec
                        },
                    });
                }
            }
        }

        // --- E4P audio bus decoders -------------------------------------
        // Screen bed gated by audioPolicy (same rule as export's
        // has_audio); camera bed when the probed camera file has audio;
        // one decoder per unique audio-layer clip file. Files that probe
        // as audio-less get a warning instead of a decoder (export parity).
        let screen_audio: Option<Box<dyn AudioDecoder>> =
            if screen_info.has_audio && document.export.effective_audio_mode() != "none" {
                Some(Box::new(FfmpegAudioDecoder::new(
                    tools.ffmpeg.clone(),
                    screen_path,
                )))
            } else {
                None
            };
        let camera_audio: Option<Box<dyn AudioDecoder>> = match (&cam_info, &cam_path) {
            (Some(ci), Some(p)) if ci.has_audio => Some(Box::new(FfmpegAudioDecoder::new(
                tools.ffmpeg.clone(),
                p.clone(),
            ))),
            _ => None,
        };
        // W-075: the applied audio effect packages become an ffmpeg chain
        // the preview decodes through - an audio effect is audible here as
        // well as on export.
        let effect_catalogue =
            crate::effects::EffectCatalogue::for_project(&base.join("effects"));
        let mut audio_specs: Vec<AudioDecoderSpec> = Vec::new();
        {
            let mut seen = HashSet::new();
            for layer in &document.tracks.layers {
                if !layer.enabled || layer.render_kind() != LayerKind::Audio {
                    continue;
                }
                for clip in &layer.clips {
                    // The clip's audio effect packages compile into one ffmpeg
                    // chain. The dedup key carries it: two clips of the same
                    // file with different effects need different decoders.
                    let chain = audio_effect_chain(&effect_catalogue, clip);
                    let key = match &chain {
                        Some(c) => format!("{}\u{1}{c}", clip.source.file),
                        None => clip.source.file.clone(),
                    };
                    if !seen.insert(key)
                        || !kept_audio_files.contains(&clip.source.file)
                        || !crate::document::is_safe_project_rel(&clip.source.file)
                    {
                        continue;
                    }
                    let path = base.join(&clip.source.file);
                    if !path.is_file() {
                        warnings.push(format!(
                            "layer media missing: {}",
                            clip.source.file
                        ));
                        continue;
                    }
                    let has_audio = tools
                        .ffprobe
                        .as_deref()
                        .and_then(|f| crate::media::ffmpeg::probe(f, &path).ok())
                        .map(|i| i.has_audio);
                    if has_audio == Some(false) {
                        warnings.push(format!(
                            "layer media has no audio stream: {}",
                            clip.source.file
                        ));
                        continue;
                    }
                    let decoder: Box<dyn AudioDecoder> = match &chain {
                        Some(c) => Box::new(FfmpegAudioDecoder::new_with_chain(
                            tools.ffmpeg.clone(),
                            path.clone(),
                            c.clone(),
                        )),
                        None => Box::new(FfmpegAudioDecoder::new(
                            tools.ffmpeg.clone(),
                            path.clone(),
                        )),
                    };
                    audio_specs.push(AudioDecoderSpec {
                        file: clip.source.file.clone(),
                        decoder,
                        effect_chain: chain,
                    });
                }
            }
        }
        let audio_set = AudioDecoderSet {
            screen: screen_audio,
            camera: camera_audio,
            layers: audio_specs,
        };

        Self::assemble(
            document,
            req.project_dir,
            Some(tools),
            screen_dec,
            cam_dec,
            screen_size,
            cam_size,
            src_duration,
            req.annotations,
            req.captions,
            layer_specs,
            audio_set,
            req.surface,
            warnings,
        )
    }

    /// Assemble with caller-supplied decoders/sizes — used by tests and by
    /// hosts that already probed media. Skips ffmpeg entirely.
    /// No audio bus (silent preview); use
    /// [`PreviewSession::open_with_decoders_and_audio`] to inject one.
    #[allow(clippy::too_many_arguments)]
    pub fn open_with_decoders(
        document: RenderDocument,
        project_dir: PathBuf,
        screen_decoder: Box<dyn FrameDecoder>,
        camera_decoder: Option<Box<dyn FrameDecoder>>,
        screen_size: (u32, u32),
        camera_size: Option<(u32, u32)>,
        src_duration_ms: i64,
        annotations: Option<AnnotationDocument>,
        captions: Option<CaptionDocument>,
        layer_decoders: Vec<LayerDecoderSpec>,
        surface: Option<Box<dyn PreviewSurface>>,
    ) -> Result<Self> {
        Self::open_with_decoders_and_audio(
            document,
            project_dir,
            screen_decoder,
            camera_decoder,
            screen_size,
            camera_size,
            src_duration_ms,
            annotations,
            captions,
            layer_decoders,
            AudioDecoderSet::default(),
            surface,
        )
    }

    /// [`PreviewSession::open_with_decoders`] plus an [`AudioDecoderSet`]
    /// for the E4P audio bus (screen/camera beds + per-file layer audio).
    #[allow(clippy::too_many_arguments)]
    pub fn open_with_decoders_and_audio(
        document: RenderDocument,
        project_dir: PathBuf,
        screen_decoder: Box<dyn FrameDecoder>,
        camera_decoder: Option<Box<dyn FrameDecoder>>,
        screen_size: (u32, u32),
        camera_size: Option<(u32, u32)>,
        src_duration_ms: i64,
        annotations: Option<AnnotationDocument>,
        captions: Option<CaptionDocument>,
        layer_decoders: Vec<LayerDecoderSpec>,
        audio_set: AudioDecoderSet,
        surface: Option<Box<dyn PreviewSurface>>,
    ) -> Result<Self> {
        Self::assemble(
            document,
            project_dir,
            None,
            screen_decoder,
            camera_decoder,
            screen_size,
            camera_size,
            src_duration_ms,
            annotations,
            captions,
            layer_decoders,
            audio_set,
            surface,
            Vec::new(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn assemble(
        mut doc: RenderDocument,
        project_dir: PathBuf,
        tools: Option<Tools>,
        screen_decoder: Box<dyn FrameDecoder>,
        camera_decoder: Option<Box<dyn FrameDecoder>>,
        screen_size: (u32, u32),
        camera_size: Option<(u32, u32)>,
        src_duration: i64,
        annotations: Option<AnnotationDocument>,
        captions: Option<CaptionDocument>,
        layer_decoder_specs: Vec<LayerDecoderSpec>,
        audio_set: AudioDecoderSet,
        surface: Option<Box<dyn PreviewSurface>>,
        mut warnings: Vec<String>,
    ) -> Result<Self> {
        doc.validate().map_err(EngineError::Export)?;
        warnings.extend(doc.export.legacy_conflicts.iter().cloned());

        // --- E5 effective layout: identical steps to export_headless_ex ---
        let eff = presets::resolve(&doc.export).map_err(EngineError::Export)?;
        let canvas_res = layout_templates::resolve_canvas(
            eff.aspect.as_deref(),
            eff.resolution,
            doc.canvas.width,
            doc.canvas.height,
        );
        warnings.extend(canvas_res.warnings.iter().cloned());
        doc.canvas.width = canvas_res.w;
        doc.canvas.height = canvas_res.h;
        if let Some(f) = eff.fps {
            doc.canvas.fps = f;
        }
        // Export writeback (N1): effective layout fields into doc.export so
        // revision() sees the same effective document export reports.
        doc.export.resolution = eff.resolution;
        doc.export.aspect = eff.aspect.clone();
        doc.export.layout_template = eff.layout_template.clone();
        let document_rev = doc.revision();

        let canvas_w = doc.canvas.width;
        let canvas_h = doc.canvas.height;
        let fps = doc.canvas.fps.max(1);
        let cam_offset_ms = doc.tracks.camera.offset_ms;

        // --- timeline (same clamp rule as export) ---
        let clamp_ms = if src_duration > 0 { src_duration } else { doc.timeline.duration_ms };
        let plans = resolve_segments(&doc.timeline.segments, clamp_ms);
        if plans.is_empty() {
            return Err(EngineError::Export("no enabled timeline segments".into()));
        }
        let duration_ms = output_duration(&plans);
        if duration_ms <= 0 {
            return Err(EngineError::Export("effective timeline is empty".into()));
        }
        let resolver = SegmentResolver::new(plans);

        // --- layout plan + transforms (same inputs as export) ---
        let layout_plan: LayoutPlan = layout_templates::resolve_layout(
            eff.layout_template.as_deref(),
            canvas_w,
            canvas_h,
            (screen_size.0.max(1), screen_size.1.max(1)),
            doc.export.safe_margin_pct,
        );
        warnings.extend(layout_plan.warnings.iter().cloned());
        let screen_rect = {
            let t = doc.tracks.screen.transform;
            if t.w > 0 && t.h > 0 {
                (t.x, t.y, t.w, t.h)
            } else {
                layout_plan.screen_rect
            }
        };
        let content_transform = CanvasLayoutTransform::new(
            crate::layout::RectF {
                x: 0.0,
                y: 0.0,
                w: screen_size.0.max(1) as f64,
                h: screen_size.1.max(1) as f64,
            },
            (screen_size.0.max(1), screen_size.1.max(1)),
            crate::layout::RectF {
                x: screen_rect.0 as f64,
                y: screen_rect.1 as f64,
                w: screen_rect.2 as f64,
                h: screen_rect.3 as f64,
            },
        );

        // C3 slot warnings — same rules as export.
        let camera_placed: Option<CameraPlacement> = if doc.tracks.camera.enabled {
            camera_size.map(|cs| {
                if layout_plan.camera_slot.is_some() && doc.tracks.camera.layout_explicit {
                    warnings.push(format!(
                        "camera.layout ignored by layoutTemplate '{}'",
                        layout_plan.template
                    ));
                }
                crate::scene::place_camera(&doc, canvas_w, canvas_h, cs, &layout_plan)
            })
        } else {
            None
        };

        // --- remap overlay tracks onto the output timeline ---
        let ann_remapped = match (doc.tracks.annotations.enabled, annotations) {
            (true, Some(pa)) if doc.tracks.annotations.effective_mode() != RenderMode::None => {
                let (remapped, _dropped) =
                    crate::export::annotations::remap_document(&pa, &resolver.plans(), src_duration);
                Some(remapped)
            }
            _ => None,
        };
        let cap_remapped = match (doc.tracks.captions.enabled, captions) {
            (true, Some(cd)) if doc.tracks.captions.effective_mode() != RenderMode::None => {
                let (remapped, _dropped) =
                    crate::captions::remap::remap(&cd, &resolver.plans(), src_duration);
                Some(remapped)
            }
            _ => None,
        };

        // --- v2 media layers: clip plans + canvas draw specs ----------
        // Same `resolve_clips`/`clips_at` seam export's layer graph uses,
        // plus the SAME caps (`apply_layer_caps`) so preview sheds exactly
        // the clips export would. Placement = clip.transform rect
        // (full-canvas contain fallback) + pixel crop + layer opacity.
        let (clip_plans, cap_warnings) = apply_layer_caps(&resolve_clips(&doc));
        warnings.extend(cap_warnings);
        // Text clips (W-070): same clip→caption-item conversion export
        // uses, merged into the overlay doc so preview and export share
        // one styling/placement model. Text layers are not `is_visual`
        // — they never reach the decoder/draw loops.
        let (tc_items, tc_styles) = crate::textclips::collect(&doc, &clip_plans);
        warnings.extend(crate::textclips::clip_warnings(&doc, &clip_plans));
        let cap_remapped = if tc_items.is_empty() {
            cap_remapped
        } else {
            crate::textclips::merge_into(cap_remapped, tc_items, tc_styles)
        };
        // W-075: an applied AUDIO effect package renders in the preview
        // too — the clip's audio is decoded through the same ffmpeg chain
        // the export builds. A visual package still cannot be drawn here,
        // and a package the engine cannot render at all is a plain
        // warning. Say which is which instead of a blanket "not in
        // preview".
        {
            let catalogue =
                crate::effects::EffectCatalogue::for_project(&project_dir.join("effects"));
            for layer in &doc.tracks.layers {
                let is_audio_layer = layer.render_kind() == LayerKind::Audio;
                for clip in &layer.clips {
                    let chain = audio_effect_chain(&catalogue, clip);
                    let chain_applied = is_audio_layer
                        && chain.as_ref().is_some_and(|c| {
                            audio_set.layers.iter().any(|s| {
                                s.file == clip.source.file
                                    && s.effect_chain.as_deref() == Some(c.as_str())
                            })
                        });
                    for effect in clip.effects.iter().filter(|e| e.enabled) {
                        let Some(package) = catalogue.get(&effect.id) else {
                            warnings.push(format!(
                                "layer '{}' clip '{}': unknown effect package '{}'",
                                layer.id, clip.id, effect.id
                            ));
                            continue;
                        };
                        if package.ffmpeg.is_none() {
                            warnings.push(format!(
                                "layer '{}' clip '{}': effect package '{}' has no ffmpeg backend — not rendered",
                                layer.id, clip.id, effect.id
                            ));
                            continue;
                        }
                        if chain_applied && package.kind.is_audio() {
                            // Audible here and on export — nothing to warn about.
                            continue;
                        }
                        warnings.push(format!(
                            "layer '{}' clip '{}': effect package '{}' renders on export only — not in preview",
                            layer.id, clip.id, effect.id
                        ));
                    }
                }
            }
        }
        let mut clip_draws: HashMap<(usize, usize), ClipDraw> = HashMap::new();
        for p in &clip_plans {
            let clip = &doc.tracks.layers[p.layer_index].clips[p.clip_index];
            let rect = match clip.transform {
                Some(t) if t.w > 0 && t.h > 0 => (t.x, t.y, t.w, t.h),
                _ => (0, 0, canvas_w as i64, canvas_h as i64),
            };
            // W-073-P3 preview parity: flips + blend mode of the clip
            // (clip blend overrides the lane default — export rule).
            let lane = &doc.tracks.layers[p.layer_index];
            clip_draws.insert(
                (p.layer_index, p.clip_index),
                ClipDraw {
                    rect,
                    crop: clip.crop,
                    opacity: p.opacity,
                    reveal: None,
                    flip_h: clip.flip_h,
                    flip_v: clip.flip_v,
                    blend: clip.blend.unwrap_or(lane.blend),
                },
            );
        }
        let layer_decoders: HashMap<String, Box<dyn FrameDecoder>> = layer_decoder_specs
            .into_iter()
            .map(|s| (s.file, s.decoder))
            .collect();
        {
            let mut missing = HashSet::new();
            for p in clip_plans.iter().filter(|p| p.layer_kind.is_visual()) {
                if !layer_decoders.contains_key(&p.file) && missing.insert(p.file.clone()) {
                    warnings.push(format!(
                        "no preview decoder for layer media: {}",
                        p.file
                    ));
                }
            }
        }

        // --- E4P audio bus ------------------------------------------------
        // Same ClipPlan seam as video; beds mirror export's amix inputs:
        // screen (segment-mapped, audioPolicy-gated), camera (offset-mapped,
        // preview-only — export does not mix camera audio yet), and
        // LayerKind::Audio clips (muted excluded, gainDb > volume, fades,
        // speed resample). Sources dedup by file; missing decoders warn.
        let audio_mode_none = doc.export.effective_audio_mode() == "none";
        let mut audio_sources: Vec<PcmSource> = Vec::new();
        let screen_src = if audio_mode_none {
            None
        } else {
            audio_set.screen.map(|d| {
                audio_sources.push(PcmSource::new(d, AUDIO_RATE));
                0usize
            })
        };
        let camera_src = if doc.tracks.camera.enabled {
            audio_set.camera.map(|d| {
                audio_sources.push(PcmSource::new(d, AUDIO_RATE));
                audio_sources.len() - 1
            })
        } else {
            None
        };
        if camera_src.is_some() {
            warnings.push(
                "camera audio is preview-only — export does not mix camera audio yet".into(),
            );
        }
        // Unique audio files among unmuted audio-kind plans, plan order.
        let mut audio_files: Vec<String> = Vec::new();
        for p in clip_plans
            .iter()
            .filter(|p| p.layer_kind == LayerKind::Audio && !p.muted)
        {
            if !audio_files.contains(&p.file) {
                audio_files.push(p.file.clone());
            }
        }
        let mut layer_audio_decoders: HashMap<String, Box<dyn AudioDecoder>> = audio_set
            .layers
            .into_iter()
            .map(|s| (s.file, s.decoder))
            .collect();
        let mut audio_src_for_file: HashMap<String, usize> = HashMap::new();
        for f in &audio_files {
            match layer_audio_decoders.remove(f) {
                Some(d) => {
                    audio_src_for_file.insert(f.clone(), audio_sources.len());
                    audio_sources.push(PcmSource::new(d, AUDIO_RATE));
                }
                None => warnings.push(format!(
                    "no preview audio decoder for layer media: {f}"
                )),
            }
        }
        let mut clip_beds: Vec<ClipBed> = Vec::new();
        for p in clip_plans
            .iter()
            .filter(|p| p.layer_kind == LayerKind::Audio && !p.muted)
        {
            let Some(&src) = audio_src_for_file.get(&p.file) else {
                continue;
            };
            let clip = &doc.tracks.layers[p.layer_index].clips[p.clip_index];
            // gainDb (dB) wins over linear volume — ffmpeg volume=dB
            // semantics: gain = 10^(db/20).
            let gain = match clip.gain_db {
                Some(db) => 10f64.powf(db / 20.0),
                None => clip.volume.unwrap_or(1.0),
            };
            // A keyframed level **replaces** the static one — the export
            // does the same (its volume filter with eval=frame takes
            // the place of the static level). volume first, then gainDb:
            // the export's order.
            let kf_level = clip
                .keyframes
                .iter()
                .find(|k| k.param == "volume" && !k.keys.is_empty())
                .or_else(|| {
                    clip.keyframes
                        .iter()
                        .find(|k| k.param == "gainDb" && !k.keys.is_empty())
                });
            let (gain_track, gain_track_is_db) = match kf_level {
                Some(track) => (Some(track.clone()), track.param == "gainDb"),
                None => (None, false),
            };
            clip_beds.push(ClipBed {
                src,
                src_in_ms: p.src_in_ms,
                out_start_ms: p.out_start_ms as f64,
                out_end_ms: p.out_end_ms as f64,
                vis_end_ms: p.vis_end_ms as f64,
                transition_in: p.transition_in,
                transition_out: p.transition_out,
                speed: p.speed,
                gain,
                gain_track,
                gain_track_is_db,
                fade_in_ms: clip.fade_in_ms,
                fade_out_ms: clip.fade_out_ms,
            });
        }
        let screen_resolver = if screen_src.is_some() {
            Some(resolver.clone())
        } else {
            None
        };
        let audio = if screen_src.is_none()
            && camera_src.is_none()
            && clip_beds.is_empty()
        {
            None
        } else {
            Some(AudioMixer::new(
                AUDIO_RATE,
                audio_sources,
                screen_src,
                screen_resolver,
                camera_src,
                cam_offset_ms,
                clip_beds,
            ))
        };

        // --- E2 cursor + zoom (preview parity with export) -------------
        // Same pipeline as export_headless_ex §E2: load cursor.json →
        // remap onto output timeline → smooth → pulses → solve zoom →
        // rasterize per frame through the shared cursor_overlay raster.
        let screen_crop = doc.tracks.screen.crop.map(|c| crate::layout::RectF {
            x: c.x as f64,
            y: c.y as f64,
            w: c.w as f64,
            h: c.h as f64,
        });
        let mut cursor_frames: Vec<crate::cursor::smooth::CursorFrame> = Vec::new();
        let mut cursor_pulses: Vec<crate::cursor::pulse::Pulse> = Vec::new();
        let mut cursor_rt: Option<crate::cursor::CursorTrackRt> = None;
        let mut cursor_render = doc.tracks.cursor.render.clone().unwrap_or_default();

        if doc.tracks.cursor.enabled {
            if !cursor_render.visible {
                warnings.push("cursor render.visible=false — cursor overlay disabled".into());
            } else {
                let name = doc.tracks.cursor.file.as_ref().or(doc.source.cursor.as_ref());
                match name {
                    Some(n) => {
                        let p = project_dir.join(n);
                        match crate::cursor::loader::load(&p) {
                            Ok(l) => {
                                warnings.extend(l.warnings);
                                if l.samples.is_empty() {
                                    warnings.push(
                                        "cursor.json has no samples — cursor disabled".into(),
                                    );
                                } else {
                                    let rt = crate::cursor::CursorTrackRt::remap(
                                        l.samples,
                                        l.capture_rect,
                                        l.scale_factor,
                                        resolver.plans(),
                                    );
                                    if rt.samples.is_empty() {
                                        warnings.push(
                                            "cursor.json has no samples inside kept segments — cursor disabled"
                                                .into(),
                                        );
                                    } else {
                                        cursor_frames = crate::cursor::smooth::smooth(
                                            &rt.samples,
                                            doc.canvas.fps,
                                            duration_ms,
                                            &cursor_render.smoothing,
                                        );
                                        cursor_pulses = crate::cursor::pulse::collect(
                                            &rt.samples,
                                            resolver.plans(),
                                            &cursor_render.click_pulse,
                                        );
                                        cursor_rt = Some(rt);
                                    }
                                }
                            }
                            Err(e) => warnings
                                .push(format!("cursor.json unusable — cursor disabled: {e}")),
                        }
                    }
                    None => warnings
                        .push("cursor track enabled but no cursor file — disabled".into()),
                }
            }
        }

        // Zoom solve needs per-frame cursor positions in content norm —
        // identical inputs to export (crop-aware space, edge padding).
        let mut zoom_plan: Option<ZoomPlan> = None;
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
            let mut plan =
                crate::zoom::solve(&positions, &doc.tracks.zoom, doc.canvas.fps, duration_ms);
            let pad_px = doc.tracks.zoom.padding_px.max(0.0);
            if pad_px > 0.0 && !plan.frames.is_empty() {
                let (sw, sh) = (
                    screen_rect.2.max(1) as f64,
                    screen_rect.3.max(1) as f64,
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
                    plan.frames.iter().all(|g| {
                        *g == *f
                            && f.scale == plan.config.min_scale
                            && f.cx == 0.5
                            && f.cy == 0.5
                    })
                })
                .unwrap_or(true);
            if !static_view {
                zoom_plan = Some(plan);
            }
        }

        let cursor_overlay = if doc.tracks.cursor.enabled
            && cursor_render.visible
            && cursor_rt.is_some()
            && !cursor_frames.is_empty()
        {
            let rt = cursor_rt.as_ref().unwrap();
            let (pack_id, pack_warn) =
                crate::cursor::shape::resolve_pack(&cursor_render.shape_sprites);
            if let Some(w) = pack_warn {
                warnings.push(w);
            }
            cursor_render.shape_sprites = pack_id.clone();
            let transform = CanvasLayoutTransform::new(
                rt.capture_rect,
                (screen_size.0.max(1), screen_size.1.max(1)),
                crate::layout::RectF {
                    x: screen_rect.0 as f64,
                    y: screen_rect.1 as f64,
                    w: screen_rect.2 as f64,
                    h: screen_rect.3 as f64,
                },
            )
            .with_crop(screen_crop);
            Some(CursorOverlayRt {
                transform,
                frames: cursor_frames,
                pulses: cursor_pulses,
                size_px: cursor_render.size_px.max(4) as f64,
                pack: pack_id,
                click: cursor_render.click_pulse.clone(),
            })
        } else {
            None
        };

        // --- preview config: validated/clamped, excluded from rev ---
        let (preview_cfg, cfg_warnings) = validate_config(&doc.preview);
        warnings.extend(cfg_warnings);

        let spec = SceneSpec {
            canvas_w,
            canvas_h,
            background: doc.canvas.background.clone(),
            screen_rect,
            fill_crop: layout_plan.fill_crop,
            camera: camera_placed,
            annotation_transform: content_transform,
            annotations: ann_remapped,
            captions: cap_remapped,
        };
        let compositor = SceneCompositor::new(spec)?;
        if compositor.overlays_degraded {
            warnings.push(
                "preview overlays degraded: wgpu/glyphon not compiled or no adapter — base+camera only"
                    .into(),
            );
        }

        // --- GPU visual effects (feature `wgpu`): compile each clip's
        // drawable WGSL chain once; applied per frame after decode. ---
        #[cfg(feature = "wgpu")]
        let wgsl = {
            let catalogue = crate::effects::EffectCatalogue::for_project(&project_dir.join("effects"));
            PreviewWgsl::build(&catalogue, &doc, &mut warnings)
        };

        let scheduler = PriorityDecodeScheduler::new(resolver.clone(), screen_decoder);
        let cache = FrameCache::new(
            document_rev.clone(),
            CacheLimits {
                max_frames: preview_cfg.max_cached_frames as usize,
                max_bytes: preview_cfg.max_cache_mb as usize * 1024 * 1024,
            },
        );
        let degrade = DegradeController::new(&preview_cfg);

        let mut clock = PlaybackClock::default();
        clock.open(duration_ms);

        Ok(PreviewSession {
            doc,
            document_rev,
            duration_ms,
            canvas_w,
            canvas_h,
            fps,
            resolver,
            compositor,
            scheduler,
            cam_decoder: camera_decoder,
            cam_offset_ms,
            clip_plans,
            clip_draws,
            layer_decoders,
            audio,
            zoom_plan,
            cursor_overlay,
            clock,
            cache,
            degrade,
            surface,
            assets: AssetContext::new(project_dir.clone()),
            events: VecDeque::new(),
            stats: PreviewSessionStats::default(),
            warnings,
            tools,
            #[cfg(feature = "wgpu")]
            wgsl,
            project_dir,
        })
    }


    // -- transport ----------------------------------------------------------

    pub fn play(&mut self, rate: f64) -> Result<()> {
        self.clock.play(rate).map_err(EngineError::Export)?;
        self.sync_scheduler_window();
        Ok(())
    }

    pub fn pause(&mut self) {
        self.clock.pause();
    }

    pub fn seek(&mut self, out_ms: i64) {
        self.clock.seek(out_ms);
        self.on_target_changed();
    }

    pub fn scrub(&mut self, out_ms: i64) {
        self.clock.scrub(out_ms);
        self.on_target_changed();
    }

    pub fn step(&mut self, delta_frames: i64) -> Result<()> {
        self.clock.step(delta_frames, self.fps).map_err(EngineError::Export)?;
        self.on_target_changed();
        Ok(())
    }

    pub fn close(&mut self) {
        self.clock.close();
        self.cache.clear();
        self.scheduler.cancel_older_than(u64::MAX);
    }

    /// Advance playback by wall time `dt_ms`; presents a frame when the
    /// playhead advances while Playing.
    pub fn tick(&mut self, dt_ms: i64) -> Result<()> {
        let was_playing = self.clock.state() == ClockState::Playing;
        self.clock.tick(dt_ms);
        if was_playing && self.clock.state() == ClockState::Playing {
            self.present_current()?;
        }
        Ok(())
    }

    /// Render + present the frame at the current playhead.
    pub fn present_current(&mut self) -> Result<()> {
        let out_ms = self.clock.position_ms();
        let t0 = Instant::now();
        let rendered = self.render_at_inner(out_ms)?;
        let latency = t0.elapsed().as_millis() as u64;
        self.stats.last_frame_latency_ms = latency;
        if let Some(s) = &mut self.surface {
            s.present(&rendered.target).map_err(|e| {
                self.events.push_back(PreviewEvent::Error(format!("surface present: {e}")));
                e
            })?;
        }
        let idx = self.frame_index(out_ms);
        self.stats.frames_presented += 1;
        if rendered.from_cache {
            // already counted inside render_at_inner
        }
        self.events.push_back(PreviewEvent::FramePresented {
            out_ms,
            frame_index: idx,
            quality: self.degrade.quality_tier(),
            latency_ms: latency,
            from_cache: rendered.from_cache,
        });
        // Decode+compose are synchronous, so the seek/scrub/step target
        // frame has landed — leave the transient state and restore the
        // recorded resume intent (Playing/Paused/Ready). Without this a
        // step/seek left the clock stuck in `Seeking` forever (W-NITS-2).
        self.clock.finish_seek();
        Ok(())
    }

    /// Render the output frame at `out_ms` (cache → decode → compose).
    /// Public for parity tests — does not touch the clock.
    pub fn render_at(&mut self, out_ms: i64) -> Result<FrameTarget> {
        Ok(self.render_at_inner(out_ms)?.target)
    }

    fn render_at_inner(&mut self, out_ms: i64) -> Result<Rendered> {
        let generation = self.clock.generation();
        let idx = self.frame_index(out_ms);
        let quality = self.degrade.quality_tier();
        let key = CacheKey {
            output_frame_index: idx,
            quality,
            document_rev: self.document_rev.clone(),
        };
        self.cache.set_playhead_window(
            idx,
            (self.degrade.decode_behind_seconds() * self.fps as f64 / 1000.0) as u64,
            (self.degrade.decode_ahead_seconds() * self.fps as f64 / 1000.0) as u64,
        );
        if let Some(hit) = self.cache.get(&key) {
            self.stats.frames_from_cache += 1;
            return Ok(Rendered {
                target: FrameTarget {
                    width: hit.width,
                    height: hit.height,
                    rgba: hit.rgba,
                },
                from_cache: true,
            });
        }

        let t0 = Instant::now();
        // --- decode base frame through the scheduler ---
        self.scheduler.set_playhead(out_ms);
        self.scheduler.request(out_ms, generation);
        // Poll until we get our frame (or queue drains). Scheduler returns
        // playhead-nearest first; with a single request that's us.
        let decoded: Option<DecodedFrame> = loop {
            match self.scheduler.poll()? {
                Some(f) => {
                    if f.out_ms == out_ms || f.input.pts_ms >= 0 {
                        break Some(f);
                    }
                }
                None => break None,
            }
        };
        // Generation moved during decode → drop (sync decode makes this
        // rare; the check keeps the contract honest for future async).
        if self.clock.generation() != generation {
            self.stats.frames_dropped_stale += 1;
        }
        let base_frame = decoded.as_ref().and_then(|f| {
            if f.input.pts_ms < 0 || f.input.width == 0 {
                None // timeline gap → background only
            } else {
                Some(LayerFrame {
                    rgba: f.input.rgba.as_slice(),
                    width: f.input.width,
                    height: f.input.height,
                })
            }
        });

        // --- camera frame (inline decode; camera timeline = out+offset) ---
        let cam_storage;
        let cam_frame = match &mut self.cam_decoder {
            Some(dec) => {
                let cam_ms = (out_ms + self.cam_offset_ms).max(0);
                match dec.decode(cam_ms) {
                    Ok(raw) => {
                        cam_storage = raw;
                        Some(LayerFrame {
                            rgba: cam_storage.rgba.as_slice(),
                            width: cam_storage.width,
                            height: cam_storage.height,
                        })
                    }
                    Err(e) => {
                        self.warnings.push(format!("camera decode failed: {e}"));
                        None
                    }
                }
            }
            None => None,
        };

        // --- v2 media layers: clips_at → decode → z-ordered blits -----
        let active: Vec<&ClipPlan> = clips_at(&self.clip_plans, out_ms)
            .into_iter()
            .filter(|p| p.layer_kind.is_visual())
            .collect();
        let mut layer_raws: Vec<Option<DecodedRaw>> = Vec::with_capacity(active.len());
        for p in &active {
            let raw = match p.map_out_to_src(out_ms) {
                Some(src_ms) => match self.layer_decoders.get_mut(&p.file) {
                    Some(dec) => match dec.decode(src_ms) {
                        Ok(r) => Some(r),
                        Err(e) => {
                            self.warnings
                                .push(format!("layer decode failed ({}): {e}", p.file));
                            None
                        }
                    },
                    None => None,
                },
                None => None,
            };
            // Visual effect chain (feature `wgpu`): applied to the decoded
            // source frame before the scene compositor — the preview mirror
            // of export's video chain. Without the feature the decode path
            // is unchanged.
            #[cfg(feature = "wgpu")]
            let raw = {
                let mut raw = raw;
                if let (Some(wgsl), Some(frame)) = (self.wgsl.as_ref(), raw.as_mut()) {
                    wgsl.apply(p.layer_index, p.clip_index, frame, out_ms, &mut self.warnings);
                }
                raw
            };
            layer_raws.push(raw);
        }
        let layer_frames: Vec<(LayerFrame, ClipDraw)> = active
            .iter()
            .zip(layer_raws.iter())
            .filter_map(|(p, r)| {
                let raw = r.as_ref()?;
                let mut draw = *self.clip_draws.get(&(p.layer_index, p.clip_index))?;
                // W-074 preview parity: a keyframed opacity REPLACES the
                // static clip opacity (the export rule) but keeps the lane
                // opacity - sample it at this frame's output ms instead of
                // using the static value.
                let clip = &self.doc.tracks.layers[p.layer_index].clips[p.clip_index];
                if let Some(value) = clip.key_value_at_ms("opacity", out_ms) {
                    let lane_opacity = self.doc.tracks.layers[p.layer_index].opacity;
                    draw.opacity = (value.clamp(0.0, 1.0) * lane_opacity).clamp(0.0, 1.0);
                }
                // E5/E6 transitions: per-frame fx — alpha ramp plus
                // slide offsets, zoom scale about the rect center, and
                // wipe reveal windows. The preview mirror of export's
                // fade/overlay-expr/scale-eval/geq chains.
                let fx = p.transition_fx_at(out_ms);
                draw.opacity *= fx.alpha;
                if fx.dx != 0.0 || fx.dy != 0.0 || fx.scale != 1.0 {
                    let (x, y, w, h) = draw.rect;
                    let (wf, hf) = (w as f64, h as f64);
                    let nw = (wf * fx.scale).max(1.0);
                    let nh = (hf * fx.scale).max(1.0);
                    draw.rect = (
                        (x as f64 + (wf - nw) / 2.0 + fx.dx * wf).round() as i64,
                        (y as f64 + (hf - nh) / 2.0 + fx.dy * hf).round() as i64,
                        nw.round() as i64,
                        nh.round() as i64,
                    );
                }
                if let Some((rx, ry, rw, rh)) = fx.reveal {
                    let (x, y, w, h) = draw.rect;
                    draw.reveal = Some((
                        x + (rx * w as f64).round() as i64,
                        y + (ry * h as f64).round() as i64,
                        (rw * w as f64).round().max(0.0) as i64,
                        (rh * h as f64).round().max(0.0) as i64,
                    ));
                }
                Some((
                    LayerFrame {
                        rgba: raw.rgba.as_slice(),
                        width: raw.width,
                        height: raw.height,
                    },
                    draw,
                ))
            })
            .collect();

        // --- zoom window + cursor overlay for this frame ---------------
        let frame_idx = idx as usize;
        let zoom = self
            .zoom_plan
            .as_ref()
            .and_then(|p| p.frames.get(frame_idx).or_else(|| p.frames.last()))
            .copied();
        let mut cursor_pixels: Vec<u8> = Vec::new();
        if let Some(co) = &self.cursor_overlay {
            if frame_idx < co.frames.len() {
                let need = self.canvas_w as usize * self.canvas_h as usize * 4;
                cursor_pixels.clear();
                cursor_pixels.resize(need, 0);
                let spec = crate::export::cursor_overlay::OverlaySpec {
                    canvas_w: self.canvas_w as usize,
                    canvas_h: self.canvas_h as usize,
                    fps: self.doc.canvas.fps,
                    frames: &co.frames,
                    pulses: &co.pulses,
                    transform: co.transform,
                    zoom: self.zoom_plan.as_ref(),
                    size_px: co.size_px,
                    pack: &co.pack,
                    click: &co.click,
                };
                crate::export::cursor_overlay::rasterize_frame(
                    &spec,
                    frame_idx,
                    &mut cursor_pixels,
                );
            }
        }
        let cursor_slice = if cursor_pixels.iter().any(|&b| b != 0) {
            Some(cursor_pixels.as_slice())
        } else {
            None
        };

        let mut target = FrameTarget::new(self.canvas_w, self.canvas_h);
        self.compositor.render(
            base_frame,
            cam_frame,
            &layer_frames,
            zoom,
            cursor_slice,
            out_ms,
            &mut target,
        )?;

        let latency = t0.elapsed().as_millis() as u64;
        self.stats.frames_decoded += 1;
        self.stats.decode_calls += 1;
        self.stats.last_frame_latency_ms = latency;
        self.cache.put(
            key,
            CachedFrame {
                rgba: target.rgba.clone(),
                width: target.width,
                height: target.height,
            },
        );
        if let Some(w) = self.degrade.observe(PressureSample {
            decoded: true,
            latency_ms: latency,
            cache_fill: self.cache_fill(),
        }) {
            self.events.push_back(PreviewEvent::Warning(w.clone()));
            self.events.push_back(PreviewEvent::Degraded { level: self.degrade.level() });
        }
        Ok(Rendered { target, from_cache: false })
    }

    // -- introspection -------------------------------------------------------

    pub fn state(&self) -> PreviewStateSnapshot {
        PreviewStateSnapshot {
            state: self.clock.state(),
            position_ms: self.clock.position_ms(),
            duration_ms: self.duration_ms,
            rate: self.clock.rate(),
            generation: self.clock.generation(),
            document_rev: self.document_rev.clone(),
            canvas: (self.canvas_w, self.canvas_h, self.fps),
            degrade_level: self.degrade.level(),
            surface_kind: self.surface.as_ref().map(|s| s.kind()),
            overlays_degraded: self.compositor.overlays_degraded,
        }
    }

    pub fn stats(&self) -> PreviewSessionStats {
        self.stats.clone()
    }

    pub fn cache_stats(&self) -> super::cache::CacheStats {
        self.cache.stats()
    }

    pub fn document_rev(&self) -> &str {
        &self.document_rev
    }

    // -- audio bus (E4P) -----------------------------------------------------

    /// Whether the session has an audio bus (screen/camera/layer clips).
    pub fn has_audio(&self) -> bool {
        self.audio.is_some()
    }

    /// Mixed preview audio for `[t0_ms, t1_ms)` on the output timeline —
    /// interleaved stereo f32 @ [`AUDIO_RATE`] Hz. Pull-based and
    /// loop-safe: pure function of the window, safe to call in any
    /// order. Returns silence when the document has no audio bus.
    pub fn audio_window(&mut self, t0_ms: i64, t1_ms: i64) -> Result<AudioWindow> {
        self.audio_window_f64(t0_ms as f64, t1_ms as f64)
    }

    /// Audio for the frame containing `out_ms`: the window
    /// `[frame_idx·1000/fps, (frame_idx+1)·1000/fps)` — the doc-fps
    /// cadence the host plays back. Consecutive calls tile the timeline
    /// exactly; loop-safe.
    pub fn audio_frame(&mut self, out_ms: i64) -> Result<AudioWindow> {
        let idx = self.frame_index(out_ms);
        let frame_ms = 1000.0 / self.fps as f64;
        self.audio_window_f64(idx as f64 * frame_ms, (idx + 1) as f64 * frame_ms)
    }

    fn audio_window_f64(&mut self, t0_ms: f64, t1_ms: f64) -> Result<AudioWindow> {
        match &mut self.audio {
            Some(m) => {
                let w = m.mix(t0_ms, t1_ms)?;
                for warn in m.take_warnings() {
                    self.warnings.push(warn);
                }
                Ok(w)
            }
            None => Ok(AudioWindow::silence(AUDIO_RATE, t0_ms, t1_ms)),
        }
    }

    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    pub fn drain_events(&mut self) -> Vec<PreviewEvent> {
        let mut out: Vec<PreviewEvent> = self.events.drain(..).collect();
        for e in self.clock.drain_events() {
            out.push(PreviewEvent::Clock(e));
        }
        out
    }

    /// Swap the presentation surface (desktop attach/detach).
    pub fn set_surface(&mut self, surface: Option<Box<dyn PreviewSurface>>) {
        self.surface = surface;
    }

    /// Latest presented frame as owned RGBA8 — `Some` only for surfaces
    /// that keep pixels readable (BitmapSurface); `None` for native/GPU
    /// surfaces and when nothing was presented yet.
    pub fn snapshot_rgba(&self) -> Option<(u32, u32, Vec<u8>)> {
        self.surface.as_ref().and_then(|s| s.latest_rgba())
    }

    /// Presented-frame counter of the attached surface (`0` when none or
    /// the surface doesn't count) — snapshot change detection (W-070.18).
    pub fn surface_presents(&self) -> u64 {
        self.surface.as_ref().map(|s| s.presents()).unwrap_or(0)
    }

    /// Resize the attached surface (window resize / DPI change).
    /// No-op when no surface is attached.
    pub fn resize_surface(&mut self, width: u32, height: u32) -> Result<()> {
        if let Some(s) = &mut self.surface {
            s.resize(width, height)?;
        }
        Ok(())
    }

    pub fn surface_kind(&self) -> Option<SurfaceKind> {
        self.surface.as_ref().map(|s| s.kind())
    }

    // -- internals ------------------------------------------------------------

    fn frame_index(&self, out_ms: i64) -> u64 {
        ((out_ms.max(0) as f64) * self.fps as f64 / 1000.0).round() as u64
    }

    fn cache_fill(&self) -> f64 {
        let s = self.cache.stats();
        let cap = (self.doc.preview.max_cache_mb.max(1) as usize) * 1024 * 1024;
        if cap == 0 {
            0.0
        } else {
            (s.bytes as f64 / cap as f64).min(1.0)
        }
    }

    fn on_target_changed(&mut self) {
        // Scrub/seek/step: drop stale decode jobs, re-center the cache
        // protection window on the new target.
        let gen = self.clock.generation();
        self.scheduler.cancel_older_than(gen);
        self.scheduler.set_playhead(self.clock.position_ms());
        let idx = self.frame_index(self.clock.position_ms());
        let behind = (self.degrade.decode_behind_seconds() * self.fps as f64 / 1000.0) as u64;
        let ahead = (self.degrade.decode_ahead_seconds() * self.fps as f64 / 1000.0) as u64;
        self.cache.set_playhead_window(idx, behind, ahead);
    }

    fn sync_scheduler_window(&mut self) {
        self.scheduler.set_playhead(self.clock.position_ms());
    }
}

/// The ffmpeg audio chain of a clip's applied audio effect packages —
/// what the preview decodes the clip through (W-075). `None` when the clip
/// carries no audio package.
///
/// The chain is the same one the export builds, so an audio effect sounds
/// the same in the preview and in the rendered file.
fn audio_effect_chain(
    catalogue: &crate::effects::EffectCatalogue,
    clip: &crate::document::TrackClip,
) -> Option<String> {
    let mut parts: Vec<String> = Vec::new();
    for (index, effect) in clip.effects.iter().enumerate() {
        if !effect.enabled {
            continue;
        }
        let Some(package) = catalogue.get(&effect.id) else {
            continue;
        };
        if !package.kind.is_audio() {
            continue;
        }
        if let Ok(Some(fragment)) = package.ffmpeg_fragment_with_env(
            &effect.params,
            index,
            &std::collections::BTreeMap::new(),
        ) {
            parts.push(fragment);
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(","))
    }
}

fn camera_file(doc: &RenderDocument, base: &std::path::Path) -> Option<PathBuf> {
    let name = doc.tracks.camera.file.as_ref().or(doc.source.camera.as_ref())?;
    let p = base.join(name);
    p.is_file().then_some(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::{Canvas, ExportSettings, RenderDocument as RD, RenderSource, RenderTimeline, Segment, TrackSet};
    use crate::preview::scheduler::DecodedRaw;
    use crate::preview::surface::BitmapSurface;

    struct MockDecoder {
        w: u32,
        h: u32,
        shade: u8,
    }
    impl FrameDecoder for MockDecoder {
        fn decode(&mut self, src_ms: i64) -> Result<DecodedRaw> {
            Ok(DecodedRaw {
                rgba: vec![self.shade; (self.w * self.h * 4) as usize],
                width: self.w,
                height: self.h,
                pts_ms: src_ms,
            })
        }
    }

    fn doc() -> RD {
        RD {
            schema_version: 1,
            project_id: None,
            source: RenderSource { screen: "screen.mp4".into(), ..Default::default() },
            canvas: Canvas { width: 16, height: 16, fps: 10, background: "#102030".into() },
            timeline: RenderTimeline {
                duration_ms: 1000,
                segments: vec![Segment {
                    id: "s1".into(),
                    start_ms: 0,
                    end_ms: 1000,
                    enabled: true,
                }],
            },
            tracks: TrackSet::default(),
            export: ExportSettings::default(),
            preview: Default::default(),
        }
    }

    fn session() -> PreviewSession {
        PreviewSession::open_with_decoders(
            doc(),
            PathBuf::from("."),
            Box::new(MockDecoder { w: 8, h: 8, shade: 200 }),
            None,
            (8, 8),
            None,
            1000,
            None,
            None,
            Vec::new(),
            Some(Box::new(BitmapSurface::new(16, 16))),
        )
        .unwrap()
    }

    #[test]
    fn open_sets_state_and_rev() {
        let s = session();
        let st = s.state();
        assert_eq!(st.state, ClockState::Ready);
        assert_eq!(st.duration_ms, 1000);
        assert_eq!(st.canvas, (16, 16, 10));
        assert!(!st.document_rev.is_empty());
        assert_eq!(st.surface_kind, Some(SurfaceKind::BitmapFallback));
    }

    #[test]
    fn render_at_produces_canvas_frame() {
        let mut s = session();
        let f = s.render_at(100).unwrap();
        assert_eq!((f.width, f.height), (16, 16));
        assert_eq!(f.rgba.len(), 16 * 16 * 4);
        // Mock decoder emits shade=200 gray → screen area pixels ~200.
        let mid = (8 * 16 + 8) * 4;
        assert!(f.rgba[mid] > 100, "center should be decoded frame, got {}", f.rgba[mid]);
    }

    #[test]
    fn cache_hit_on_second_render() {
        let mut s = session();
        s.render_at(100).unwrap();
        s.render_at(100).unwrap();
        assert_eq!(s.stats().frames_from_cache, 1);
        assert_eq!(s.stats().frames_decoded, 1);
    }

    #[test]
    fn seek_scrub_step_lifecycle() {
        let mut s = session();
        s.play(1.0).unwrap();
        assert_eq!(s.state().state, ClockState::Playing);
        s.scrub(500);
        assert_eq!(s.state().state, ClockState::Scrubbing);
        s.seek(250);
        assert_eq!(s.state().position_ms, 250);
        s.pause();
        s.step(1).unwrap(); // +1 frame @10fps = +100ms
        assert_eq!(s.state().position_ms, 350);
        s.close();
        assert_eq!(s.state().state, ClockState::Idle);
    }

    #[test]
    fn rev_matches_export_canonical() {
        // N1 verify-only: session rev == doc.revision() on same input.
        let d = doc();
        let rev_doc = d.revision();
        let s = session();
        // Session applies preset writeback; with default preset (mp4-h264
        // no-op) revs must agree.
        assert_eq!(s.document_rev(), rev_doc);
    }

    #[test]
    fn tick_advances_and_presents() {
        let mut s = session();
        s.play(1.0).unwrap();
        s.tick(100).unwrap();
        assert!(s.state().position_ms > 0);
        let st = s.stats();
        assert!(st.frames_presented >= 1);
    }

    struct PosDecoder {
        w: u32,
        h: u32,
    }
    impl FrameDecoder for PosDecoder {
        fn decode(&mut self, src_ms: i64) -> Result<DecodedRaw> {
            let mut rgba = Vec::with_capacity((self.w * self.h * 4) as usize);
            for y in 0..self.h {
                for x in 0..self.w {
                    rgba.extend_from_slice(&[(x * 30) as u8, (y * 30) as u8, 100, 255]);
                }
            }
            Ok(DecodedRaw { rgba, width: self.w, height: self.h, pts_ms: src_ms })
        }
    }

    #[test]
    fn manual_zoom_keyframes_change_render() {
        use crate::document::{ZoomKeyframe, ZoomTrack};
        let mk = |zoom: bool| {
            let mut d = doc();
            if zoom {
                d.tracks.zoom = ZoomTrack {
                    enabled: true,
                    mode: "manual".into(),
                    keyframes: vec![ZoomKeyframe {
                        t_ms: 0,
                        scale: 2.0,
                        center_x: 0.5,
                        center_y: 0.5,
                        ease_ms: 0,
                    }],
                    ..ZoomTrack::auto_follow()
                };
            }
            PreviewSession::open_with_decoders(
                d,
                PathBuf::from("."),
                Box::new(PosDecoder { w: 8, h: 8 }),
                None,
                (8, 8),
                None,
                1000,
                None,
                None,
                Vec::new(),
                None,
            )
            .unwrap()
        };
        let mut plain = mk(false);
        let mut zoomed = mk(true);
        let a = plain.render_at(500).unwrap();
        let b = zoomed.render_at(500).unwrap();
        assert_ne!(
            a.rgba, b.rgba,
            "2x manual zoom must crop the screen content"
        );
    }

    #[test]
    fn media_layer_clip_renders_over_screen() {
        use crate::document::{
            ClipSource, ClipSourceKind, LayerKind, RENDER_SCHEMA_VERSION, TrackClip, TrackLayer,
            Transform,
        };
        let mut d = doc();
        d.schema_version = RENDER_SCHEMA_VERSION;
        d.tracks.layers = vec![TrackLayer {
            id: "L1".into(),
            kind: LayerKind::Video.into(),
            name: String::new(),
            enabled: true,
            locked: false,
            opacity: 1.0,
            blend: "normal".into(), muted: false, size: Default::default(),
            clips: vec![TrackClip {
                effects: Vec::new(),
                id: "c1".into(),
                source: ClipSource {
                    kind: ClipSourceKind::Project,
                    file: "broll.mp4".into(),
                },
                src_in_ms: 0,
                src_out_ms: 1000,
                timeline_start_ms: 0,
                speed: 1.0,
                transform: Some(Transform { x: 0, y: 0, w: 16, h: 16 }),
                crop: None,
                volume: None,
                gain_db: None,
                muted: false,
                fade_in_ms: 0,
                fade_out_ms: 0,
            transition_in: None,
            transition_out: None,
            opacity: None,
            text: None,
                flip_h: false,
                flip_v: false,
                blend: None,
                keyframes: vec![],
            }],
        }];
        let mut s = PreviewSession::open_with_decoders(
            d,
            PathBuf::from("."),
            Box::new(MockDecoder { w: 8, h: 8, shade: 200 }),
            None,
            (8, 8),
            None,
            1000,
            None,
            None,
            vec![LayerDecoderSpec {
                file: "broll.mp4".into(),
                decoder: Box::new(MockDecoder { w: 8, h: 8, shade: 40 }),
            }],
            Some(Box::new(BitmapSurface::new(16, 16))),
        )
        .unwrap();
        let f = s.render_at(500).unwrap();
        // Layer covers the whole canvas → center px is the layer shade,
        // not the screen's 200.
        let mid = (8 * 16 + 8) * 4;
        assert!(
            f.rgba[mid] < 100,
            "layer clip should cover center, got {}",
            f.rgba[mid]
        );
    }

    #[test]
    fn keyframed_opacity_is_sampled_per_frame() {
        use crate::document::{
            ClipSource, ClipSourceKind, LayerKind, RENDER_SCHEMA_VERSION, TrackClip, TrackLayer,
            Transform,
        };
        use crate::keyframes::{ClipKey, Easing, KeyframeTrack};
        // A layer clip whose opacity is keyframed 0 -> 1 over its span.
        // The export renders it per frame (geq alpha); the preview must
        // sample it, not fall back to the static value.
        let mk = |keyed: bool| {
            let mut d = doc();
            d.schema_version = RENDER_SCHEMA_VERSION;
            d.tracks.layers = vec![TrackLayer {
                id: "L1".into(),
                kind: LayerKind::Video.into(),
                name: String::new(),
                enabled: true,
                locked: false,
                opacity: 1.0,
                blend: "normal".into(),
                muted: false,
                size: Default::default(),
                clips: vec![TrackClip {
                    effects: Vec::new(),
                    id: "c1".into(),
                    source: ClipSource {
                        kind: ClipSourceKind::Project,
                        file: "broll.mp4".into(),
                    },
                    src_in_ms: 0,
                    src_out_ms: 1000,
                    timeline_start_ms: 0,
                    speed: 1.0,
                    transform: Some(Transform { x: 0, y: 0, w: 16, h: 16 }),
                    crop: None,
                    volume: None,
                    gain_db: None,
                    muted: false,
                    fade_in_ms: 0,
                    fade_out_ms: 0,
                    transition_in: None,
                    transition_out: None,
                    opacity: None,
                    text: None,
                    flip_h: false,
                    flip_v: false,
                    blend: None,
                    keyframes: if keyed {
                        vec![KeyframeTrack {
                            param: "opacity".into(),
                            keys: vec![
                                ClipKey {
                                    at: 0,
                                    value: 0.0,
                                    easing: Easing::Linear,
                                },
                                ClipKey {
                                    at: crate::time::ms_to_ticks(1000),
                                    value: 1.0,
                                    easing: Easing::Linear,
                                },
                            ],
                        }]
                    } else {
                        vec![]
                    },
                }],
            }];
            PreviewSession::open_with_decoders(
                d,
                PathBuf::from("."),
                Box::new(MockDecoder { w: 8, h: 8, shade: 200 }),
                None,
                (8, 8),
                None,
                1000,
                None,
                None,
                vec![LayerDecoderSpec {
                    file: "broll.mp4".into(),
                    decoder: Box::new(MockDecoder { w: 8, h: 8, shade: 40 }),
                }],
                Some(Box::new(BitmapSurface::new(16, 16))),
            )
            .unwrap()
        };
        let mut keyed = mk(true);
        let mid = (8 * 16 + 8) * 4;
        // At the start the keyframed opacity is 0 - the layer is invisible
        // and the screen (shade 200) shows through.
        let start = keyed.render_at(0).unwrap();
        assert!(
            start.rgba[mid] > 150,
            "the layer must be transparent at 0 ms, got {}",
            start.rgba[mid]
        );
        // At the end of the clip it is ~1 - the layer (shade 40) covers
        // the screen. The clip's span is [0, 1000), so the last live
        // millisecond is 999.
        let end = keyed.render_at(999).unwrap();
        assert!(
            end.rgba[mid] < 100,
            "the layer must be opaque at 999 ms, got {}",
            end.rgba[mid]
        );
        // Without the keyframe track the layer is opaque the whole time -
        // the static value must not be replaced by a sampled one.
        let mut plain = mk(false);
        let plain_start = plain.render_at(0).unwrap();
        assert!(
            plain_start.rgba[mid] < 100,
            "a clip without keyframes keeps its static opacity, got {}",
            plain_start.rgba[mid]
        );
    }

    // -- E4P audio bus -------------------------------------------------------

    /// Constant-level stereo audio decoder for session tests.
    struct ConstAudio(f32);
    impl AudioDecoder for ConstAudio {
        fn decode_span(&mut self, src_ms: i64, dur_ms: i64) -> Result<Vec<f32>> {
            let frames =
                (dur_ms.max(0) as f64 * AUDIO_RATE as f64 / 1000.0).round() as usize;
            let _ = src_ms;
            Ok(vec![self.0; frames * 2])
        }
    }

    fn audio_doc(muted: bool, gain_db: Option<f64>) -> RD {
        use crate::document::{
            ClipSource, ClipSourceKind, LayerKind, RENDER_SCHEMA_VERSION, TrackClip, TrackLayer,
        };
        let mut d = doc();
        d.schema_version = RENDER_SCHEMA_VERSION;
        d.tracks.layers = vec![TrackLayer {
            id: "A1".into(),
            kind: LayerKind::Audio.into(),
            name: String::new(),
            enabled: true,
            locked: false,
            opacity: 1.0,
            blend: "normal".into(), muted: false, size: Default::default(),
            clips: vec![TrackClip {
                effects: Vec::new(),
                id: "vo".into(),
                source: ClipSource {
                    kind: ClipSourceKind::Project,
                    file: "vo.wav".into(),
                },
                src_in_ms: 0,
                src_out_ms: 1000,
                timeline_start_ms: 0,
                speed: 1.0,
                transform: None,
                crop: None,
                volume: None,
                gain_db,
                muted,
                fade_in_ms: 0,
                fade_out_ms: 0,
            transition_in: None,
            transition_out: None,
            opacity: None,
            text: None,
                flip_h: false,
                flip_v: false,
                blend: None,
                keyframes: vec![],
            }],
        }];
        d
    }

    fn audio_session(d: RD, audio: AudioDecoderSet) -> PreviewSession {
        PreviewSession::open_with_decoders_and_audio(
            d,
            PathBuf::from("."),
            Box::new(MockDecoder { w: 8, h: 8, shade: 200 }),
            None,
            (8, 8),
            None,
            1000,
            None,
            None,
            Vec::new(),
            audio,
            None,
        )
        .unwrap()
    }

    #[test]
    fn audio_effect_chain_is_the_export_chain() {
        let catalogue = crate::effects::EffectCatalogue::builtin();
        let mut d = audio_doc(false, None);
        d.tracks.layers[0].clips[0].effects = vec![crate::document::AppliedEffect {
            id: "concat.vinyl".into(),
            params: std::collections::BTreeMap::new(),
            enabled: true,
        }];
        let clip = &d.tracks.layers[0].clips[0];
        let chain = audio_effect_chain(&catalogue, clip).expect("a chain");
        assert!(chain.contains("highpass=f=250"), "{chain}");
        // The export builds the same fragment for the same package and
        // position - one chain, two consumers.
        let fragment = catalogue
            .get("concat.vinyl")
            .unwrap()
            .ffmpeg_fragment(&std::collections::BTreeMap::new(), 0)
            .unwrap()
            .unwrap();
        assert_eq!(chain, fragment, "the preview decodes through the export's chain");
    }

    #[test]
    fn an_applied_audio_effect_is_audible_in_the_preview() {
        let catalogue = crate::effects::EffectCatalogue::builtin();
        let mut d = audio_doc(false, None);
        d.tracks.layers[0].clips[0].effects = vec![crate::document::AppliedEffect {
            id: "concat.vinyl".into(),
            params: std::collections::BTreeMap::new(),
            enabled: true,
        }];
        let chain = audio_effect_chain(&catalogue, &d.tracks.layers[0].clips[0]).expect("a chain");
        // The decoder runs the chain → the effect is audible here and on
        // export, so the preview must not warn that it is missing.
        let s = audio_session(
            d.clone(),
            AudioDecoderSet {
                layers: vec![AudioDecoderSpec {
                    file: "vo.wav".into(),
                    decoder: Box::new(ConstAudio(0.5)),
                    effect_chain: Some(chain),
                }],
                ..Default::default()
            },
        );
        assert!(
            !s.warnings().iter().any(|w| w.contains("not in preview")),
            "{:?}",
            s.warnings()
        );
        // Without the chain the preview really cannot render it - and it
        // says so.
        let s2 = audio_session(
            d,
            AudioDecoderSet {
                layers: vec![AudioDecoderSpec {
                    file: "vo.wav".into(),
                    decoder: Box::new(ConstAudio(0.5)),
                    effect_chain: None,
                }],
                ..Default::default()
            },
        );
        assert!(
            s2.warnings().iter().any(|w| w.contains("not in preview")),
            "{:?}",
            s2.warnings()
        );
    }

    #[test]
    fn audio_silent_without_bus() {
        let mut s = session(); // open_with_decoders → no audio set
        assert!(!s.has_audio());
        let w = s.audio_window(0, 100).unwrap();
        assert_eq!(w.frames(), 4800, "100ms @48k");
        assert!(w.samples.iter().all(|&x| x == 0.0));
    }

    #[test]
    fn audio_layer_clip_mixes_at_gain() {
        let d = audio_doc(false, Some(-6.0)); // -6dB → gain ≈ 0.501
        let mut s = audio_session(
            d,
            AudioDecoderSet {
                layers: vec![AudioDecoderSpec {
                    file: "vo.wav".into(),
                    decoder: Box::new(ConstAudio(0.5)),
                    effect_chain: None,
                }],
                ..Default::default()
            },
        );
        assert!(s.has_audio());
        let w = s.audio_window(0, 100).unwrap();
        // 0.5 * 10^(-6/20) ≈ 0.2505
        let expect = 0.5 * 10f32.powf(-6.0 / 20.0);
        assert!(
            (w.samples[0] - expect).abs() < 0.01,
            "got {} expect ~{expect}",
            w.samples[0]
        );
        // Outside clip? clip covers 0..1000 → window 100..200 also hot.
        let w2 = s.audio_frame(0).unwrap(); // frame 0 @10fps = [0,100ms)
        assert_eq!(w2.frames(), 4800);
        assert!(w2.samples.iter().any(|&x| x != 0.0));
    }

    #[test]
    fn a_keyframed_level_moves_the_preview_level() {
        use crate::keyframes::{ClipKey, Easing, KeyframeTrack};
        use crate::time::ms_to_ticks;
        let mut d = audio_doc(false, None);
        // The level climbs from 0 to 1 over the clip's first second. The
        // export renders this as a volume filter evaluated per frame; the
        // preview must move with it (it used to keep the static level).
        d.tracks.layers[0].clips[0].keyframes = vec![KeyframeTrack {
            param: "volume".into(),
            keys: vec![
                ClipKey { at: ms_to_ticks(0), value: 0.0, easing: Easing::LINEAR },
                ClipKey { at: ms_to_ticks(1_000), value: 1.0, easing: Easing::LINEAR },
            ],
        }];
        let mut s = audio_session(
            d,
            AudioDecoderSet {
                layers: vec![AudioDecoderSpec {
                    file: "vo.wav".into(),
                    decoder: Box::new(ConstAudio(0.5)),
                    effect_chain: None,
                }],
                ..Default::default()
            },
        );
        let w = s.audio_window(0, 100).unwrap();
        // At the very start the level is 0 → silence.
        assert!(
            w.samples[0].abs() < 1e-6,
            "the clip starts silent, got {}",
            w.samples[0]
        );
        // At 50 ms the level is 0.05 of the source (0.5) → 0.025.
        let frame = 50 * 48;
        let value = w.samples[frame * 2];
        assert!(
            (value - 0.025).abs() < 0.002,
            "got {value}, expected ~0.025"
        );
    }

    #[test]
    fn a_keyframed_gain_db_is_read_in_decibels() {
        use crate::keyframes::{ClipKey, Easing, KeyframeTrack};
        use crate::time::ms_to_ticks;
        let mut d = audio_doc(false, None);
        // -6 dB over the clip's first second, then 0 dB.
        d.tracks.layers[0].clips[0].keyframes = vec![KeyframeTrack {
            param: "gainDb".into(),
            keys: vec![
                ClipKey { at: ms_to_ticks(0), value: -6.0, easing: Easing::LINEAR },
                ClipKey { at: ms_to_ticks(1_000), value: 0.0, easing: Easing::LINEAR },
            ],
        }];
        let mut s = audio_session(
            d,
            AudioDecoderSet {
                layers: vec![AudioDecoderSpec {
                    file: "vo.wav".into(),
                    decoder: Box::new(ConstAudio(0.5)),
                    effect_chain: None,
                }],
                ..Default::default()
            },
        );
        let w = s.audio_window(0, 100).unwrap();
        // At the start: -6 dB → 10^(-6/20) ≈ 0.5012 of the source.
        let expect = 0.5 * 10f32.powf(-6.0 / 20.0);
        assert!(
            (w.samples[0] - expect).abs() < 0.01,
            "got {}, expected ~{expect}",
            w.samples[0]
        );
    }

    #[test]
    fn audio_muted_clip_is_silent() {
        let d = audio_doc(true, None);
        let mut s = audio_session(
            d,
            AudioDecoderSet {
                layers: vec![AudioDecoderSpec {
                    file: "vo.wav".into(),
                    decoder: Box::new(ConstAudio(0.5)),
                    effect_chain: None,
                }],
                ..Default::default()
            },
        );
        // Muted → no beds → no bus at all.
        assert!(!s.has_audio());
        let w = s.audio_window(0, 100).unwrap();
        assert!(w.samples.iter().all(|&x| x == 0.0));
    }

    #[test]
    fn audio_missing_decoder_warns_and_stays_silent() {
        let d = audio_doc(false, None);
        let mut s = audio_session(d, AudioDecoderSet::default());
        assert!(!s.has_audio(), "no decoder → no bed");
        let _ = s.audio_window(0, 100).unwrap();
        // Warning is emitted at assemble time (before mix).
        assert!(
            s.warnings().iter().any(|w| w.contains("no preview audio decoder")),
            "{:?}",
            s.warnings()
        );
    }

    #[test]
    fn audio_screen_bed_and_policy_none() {
        // Screen decoder supplied → bed exists even without layers.
        let mut s = audio_session(
            doc(),
            AudioDecoderSet {
                screen: Some(Box::new(ConstAudio(0.5))),
                ..Default::default()
            },
        );
        assert!(s.has_audio());
        let w = s.audio_window(0, 100).unwrap();
        assert!(w.samples.iter().all(|&x| (x - 0.5).abs() < 1e-6));

        // audioPolicy "none" → screen bed dropped → silent.
        let mut d = doc();
        d.export.audio_policy = "none".into();
        let s2 = audio_session(
            d,
            AudioDecoderSet {
                screen: Some(Box::new(ConstAudio(0.5))),
                ..Default::default()
            },
        );
        assert!(!s2.has_audio(), "audioPolicy none must drop screen bed");
    }

    #[test]
    fn effect_packages_warn_that_the_preview_does_not_render_them() {
        // W-073-P4: the export builds the package's ffmpeg chain, the
        // preview mixes PCM in Rust and cannot — the user is told.
        use crate::document::{
            AppliedEffect, ClipSource, ClipSourceKind, LayerKind, TrackClip, TrackLayer,
        };
        let mut d = doc();
        d.tracks.layers = vec![TrackLayer {
            id: "A1".into(),
            kind: LayerKind::Audio.into(),
            name: String::new(),
            enabled: true,
            locked: false,
            opacity: 1.0,
            blend: "normal".into(),
            muted: false,
            size: Default::default(),
            clips: vec![TrackClip {
                effects: vec![AppliedEffect {
                    id: "concat.vinyl".into(),
                    params: std::collections::BTreeMap::new(),
                    enabled: true,
                }],
                id: "vo".into(),
                source: ClipSource {
                    kind: ClipSourceKind::Project,
                    file: "vo.wav".into(),
                },
                src_in_ms: 0,
                src_out_ms: 1000,
                timeline_start_ms: 0,
                speed: 1.0,
                transform: None,
                crop: None,
                volume: None,
                gain_db: None,
                muted: false,
                fade_in_ms: 0,
                fade_out_ms: 0,
                transition_in: None,
                transition_out: None,
                opacity: None,
                text: None,
                flip_h: false,
                flip_v: false,
                blend: None,
                keyframes: vec![],
            }],
        }];
        let s = PreviewSession::open_with_decoders(
            d,
            PathBuf::from("."),
            Box::new(MockDecoder { w: 8, h: 8, shade: 200 }),
            None,
            (8, 8),
            None,
            1000,
            None,
            None,
            Vec::new(),
            Some(Box::new(BitmapSurface::new(16, 16))),
        )
        .unwrap();
        assert!(
            s.warnings
                .iter()
                .any(|w| w.contains("concat.vinyl") && w.contains("renders on export only")),
            "{:?}",
            s.warnings
        );
    }
}
