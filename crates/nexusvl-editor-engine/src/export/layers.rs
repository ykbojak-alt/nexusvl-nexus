//! v2 multi-track layers → ffmpeg filter-graph planning (E2, Option A —
//! DEVIN-w070tracks §4.1).
//!
//! [`plan`] turns `tracks.layers[].clips[]` (resolved by
//! [`crate::timeline::resolve_clips`]) into:
//!
//! - [`LayerGraph::inputs`] — one [`InputSpec`] per unique media file
//!   (dedup by path+loop-flag). These occupy ffmpeg input indices
//!   `1..=N` immediately after the screen input (`0`); `build_argv`
//!   appends camera/cursor/gpu-overlay inputs after them, so clip filter
//!   chains can reference absolute `[{idx}:v]`/`[{idx}:a]` pads.
//! - [`LayerGraph::video`] — per-clip secondary-stream chains
//!   (`trim/setpts → crop → scale/pad → [lvK]`) plus overlay parameters
//!   (`x`,`y`, `enable=between(t,t0,t1)`). Z-order = plan order
//!   (bottom → top); `build_argv` chains them after the screen composite
//!   and before camera/cursor/gpu/text overlays.
//! - [`LayerGraph::audio`] — per-clip audio chains (`atrim/asetpts →
//!   aresample/aformat → volume/gain → afade → adelay → apad/atrim`) that
//!   `build_argv` mixes via `amix normalize=0 + alimiter`.
//!
//! Deliberate MVP limits (all surfaced as warnings, never silent):
//! - `speed != 1.0` is supported: video via `setpts=PTS/speed`, audio via
//!   chained `atempo` (0.5–2.0 per instance). Extreme ratios render but
//!   may judder (no minterpolate) — documented, not silent.
//! - `muted` audio clips are excluded from the mix (user intent).
//! - Video/image clip `volume`/`gainDb`/`muted` are ignored — only
//!   `LayerKind::Audio` clips feed the audio bus.
//! - `blend` (W-073-P3): `normal` composites via `overlay` as before;
//!   other modes use a `split → crop(region) → blend → overlay` stage
//!   (`build_argv`). Clips with animated geometry (slide/zoom
//!   transitions → `pos_expr`) can't be region-cropped statically —
//!   they warn once per mode and render normal.
//! - Caps: [`MAX_LAYERS`] enabled layers,
//!   [`MAX_CLIPS_PER_LAYER`](crate::timeline::clips::MAX_CLIPS_PER_LAYER)
//!   clips per layer — excess clips are skipped with a warning.

use crate::document::{BlendMode, LayerKind, RenderDocument, TrackClip, TrackLayer};
use crate::export::kf;
use crate::timeline::clips::apply_layer_caps;
use crate::timeline::{resolve_clips, ClipPlan};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// One ffmpeg input: path + options emitted before `-i`.
#[derive(Debug, Clone)]
pub struct InputSpec {
    pub path: PathBuf,
    /// ffmpeg input options (e.g. `-loop 1 -framerate 30 -t 5.0` for
    /// still images). Empty for regular media.
    pub pre_args: Vec<String>,
    /// WGSL pre-render (feature `wgpu`): this `.mov` is the clip's source
    /// frame with its visual effect chain already baked by the GPU and cut
    /// to the clip's own span starting at output `0`. Consumed via
    /// `overlay` with a `between(t,…)` gate at the clip's output window
    /// instead of the plain `trim/setpts` chain. `None` = regular media.
    pub pre_render: bool,
}

impl InputSpec {
    fn plain(path: PathBuf) -> Self {
        InputSpec { path, pre_args: Vec::new(), pre_render: false }
    }
}

/// A resolved video/image clip ready to overlay.
#[derive(Debug, Clone)]
pub struct ClipChain {
    /// Absolute ffmpeg input index (screen = 0, layer inputs start at 1).
    pub input_idx: usize,
    /// Secondary-stream filter fragment ending in its output label
    /// (`[lvK]` — `label` holds that bracketed label).
    pub filter: String,
    /// Bracketed secondary label, e.g. `"[lv3]"`.
    pub label: String,
    /// Overlay origin on canvas (px).
    pub x: i64,
    pub y: i64,
    /// Animated overlay position (slide transitions / zoom recentering):
    /// `(x_expr, y_expr)` evaluated per frame by `overlay` (`t` = output
    /// timeline seconds). `None` → static `x`/`y`.
    pub pos_expr: Option<(String, String)>,
    /// `enable=between(t,…)` window seconds (output timeline).
    pub t0_s: f64,
    pub t1_s: f64,
    /// Padded clip-frame size (px) — the crop rect for the blend stage.
    pub w: i64,
    pub h: i64,
    /// Non-normal blend mode → `build_argv` composites via
    /// `split/crop/blend/overlay` instead of plain `overlay`.
    /// `None` = normal.
    pub blend: Option<BlendMode>,
    /// WGSL pre-render input (feature `wgpu`): the clip's source frames
    /// with its visual effect chain baked, cut to the clip span. When
    /// `true`, `build_argv` composites `[input_idx:v]` by `overlay` over
    /// `[t0_s, t1_s]` directly (the trim/setpts/scale chain already ran
    /// inside the pre-render), skipping the ordinary per-clip filter.
    pub pre_render: bool,
}

/// A resolved audio clip ready to mix.
#[derive(Debug, Clone)]
pub struct AudioChain {
    pub input_idx: usize,
    pub filter: String,
    /// Bracketed output label, e.g. `"[al2]"`.
    pub label: String,
}

/// Everything `build_argv` needs for the v2 layer stage.
#[derive(Debug, Default)]
pub struct LayerGraph {
    /// Layer media inputs in registry order — ffmpeg indices `1..=len`.
    pub inputs: Vec<InputSpec>,
    /// Video/image overlay chains, bottom → top.
    pub video: Vec<ClipChain>,
    /// Audio clip chains (mix inputs).
    pub audio: Vec<AudioChain>,
    /// Clips rendered (video chains + audio chains emitted).
    pub clips_rendered: u32,
    /// Clips skipped (caps, missing stream, muted n/a).
    pub clips_skipped: u32,
    /// Distinct layers that contributed ≥1 chain.
    pub layers_rendered: u32,
    /// The effect packages applied across the document and what became
    /// of them (rendered / not rendered).
    pub effects: Vec<EffectUse>,
    /// Visual clips whose WGSL effect chain was pre-rendered to a `.mov`
    /// (feature `wgpu`), for the report.
    pub wgsl_pre_rendered: u32,
}

impl LayerGraph {
    pub fn is_empty(&self) -> bool {
        self.inputs.is_empty() && self.video.is_empty() && self.audio.is_empty()
    }
}

/// Plan the v2 layer stage for `doc`.
///
/// `ffprobe` enables per-file stream checks (has_video/has_audio) and
/// duration warnings; `None` = blind include (ffmpeg errors surface
/// honestly at encode time, same policy as the screen track).
#[allow(clippy::too_many_arguments)]
pub fn plan(
    doc: &RenderDocument,
    base_dir: &Path,
    ffprobe: Option<&Path>,
    canvas_w: u32,
    canvas_h: u32,
    fps: u32,
    out_ms: i64,
    // ffmpeg binary + scratch dir for the WGSL pre-render (feature `wgpu`).
    // `None` in tests / non-GPU builds → visual WGSL packages keep the
    // honest "not rendered" warning.
    bake_tools: Option<(&Path, &Path)>,
    warnings: &mut Vec<String>,
) -> LayerGraph {
    let mut g = LayerGraph::default();
    let plans = resolve_clips(doc);
    if plans.is_empty() {
        return g;
    }
    let mut skipped = 0u32;
    // ---- effect packages (W-073-P4) ---------------------------------
    // Packages live in <project>/effects/<author.name>/effect.toml.
    let catalogue = crate::effects::EffectCatalogue::for_project(&base_dir.join("effects"));
    warnings.extend(catalogue.warnings.iter().cloned());

    // ---- caps --------------------------------------------------------------
    // Shared with preview via `apply_layer_caps`: keep the TOP
    // MAX_LAYERS contributing layers (upper track has priority → bottom
    // shed first) and the first MAX_CLIPS_PER_LAYER clips per layer.
    let (capped, cap_warnings) = apply_layer_caps(&plans);
    warnings.extend(cap_warnings);
    skipped += (plans.len() - capped.len()) as u32;
    let final_plans: Vec<&ClipPlan> = capped.iter().collect();

    // ---- per-file probe cache ------------------------------------------------
    // key = (path, is_image_loop) — an image-loop input and a plain input of
    // the same file are distinct ffmpeg inputs (loop/t flags differ).
    let mut probe_cache: HashMap<PathBuf, Option<crate::media::MediaInfo>> = HashMap::new();
    let mut probe = |path: &Path| -> Option<crate::media::MediaInfo> {
        if let Some(hit) = probe_cache.get(path) {
            return hit.clone();
        }
        let info = ffprobe.and_then(|fp| crate::media::ffmpeg::probe(fp, path).ok());
        probe_cache.insert(path.to_path_buf(), info.clone());
        info
    };

    // ---- pass 1: input registry + eligibility --------------------------------
    // input key → position; image-loop inputs get `-t` = max clip span.
    let mut input_pos: HashMap<(String, bool), usize> = HashMap::new();
    let mut image_max_span: HashMap<(String, bool), f64> = HashMap::new();
    let mut eligible: Vec<(&ClipPlan, &TrackClip, &TrackLayer)> = Vec::new();

    for p in &final_plans {
        let layer = &doc.tracks.layers[p.layer_index];
        let clip = &layer.clips[p.clip_index];
        // Text clips carry no media — they render through the caption
        // overlay stage (textclips::collect), never the layer graph.
        if p.layer_kind == LayerKind::Text {
            continue;
        }
        // muted audio clip = user intent, exclude silently. `muted` on
        // visual clips is irrelevant — we don't take their audio anyway.
        if p.layer_kind == LayerKind::Audio && p.muted {
            continue;
        }
        // Defense in depth: validate() rejects unsafe paths, but a doc can
        // reach plan() unvalidated — never join an unsafe project-relative
        // file onto the filesystem.
        if !crate::document::is_safe_project_rel(&p.file) {
            skipped += 1;
            warnings.push(format!(
                "layer '{}' clip '{}': unsafe source.file — skipped",
                p.layer_id, p.clip_id
            ));
            continue;
        }
        let path = base_dir.join(&p.file);
        if !path.is_file() {
            skipped += 1;
            continue; // validate_document already warned
        }
        let is_image = p.layer_kind == LayerKind::Image;
        let key = (p.file.clone(), is_image);
        if !input_pos.contains_key(&key) {
            input_pos.insert(key.clone(), g.inputs.len());
            // placeholder; pre_args finalized in pass 2 for images.
            g.inputs.push(InputSpec::plain(path.clone()));
        }
        if is_image {
            // Visible span incl. crossfade-out tails — the looped input
            // must outlive the last fade frame.
            let span_s = (p.vis_end_ms - p.out_start_ms).max(0) as f64 / 1000.0;
            let e = image_max_span.entry(key).or_insert(0.0);
            if span_s > *e {
                *e = span_s;
            }
        }
        eligible.push((p, clip, layer));
    }

    // finalize image input pre_args now that max spans are known
    for ((file, is_image), &pos) in &input_pos {
        if *is_image {
            let span = image_max_span
                .get(&(file.clone(), *is_image))
                .copied()
                .unwrap_or(1.0)
                .max(0.1);
            g.inputs[pos].pre_args = vec![
                "-loop".into(),
                "1".into(),
                "-framerate".into(),
                fps.max(1).to_string(),
                "-t".into(),
                format!("{span:.3}"),
            ];
            // -loop image input path may be relative — keep as stored.
        }
    }

    // ---- pass 2: probe + chains ------------------------------------------------
    let out_s = (out_ms.max(0) as f64 / 1000.0).max(0.001);
    let mut vseq = 0usize;
    let mut aseq = 0usize;
    let mut layer_set: std::collections::HashSet<usize> = std::collections::HashSet::new();
    // Blend fallback warnings dedupe per mode (W-073-P3).
    let mut blend_fallback_warned: std::collections::HashSet<BlendMode> =
        std::collections::HashSet::new();

    // Which effect packages the document applies, and what became of
    // them (W-074-P4-B — the report carries this).
    let mut effect_uses: std::collections::BTreeMap<String, EffectUse> =
        std::collections::BTreeMap::new();

    // ---- WGSL pre-render (feature `wgpu`, FORGE 0.7.2 Variant 1) ----------
    // A visual clip carrying a drawable WGSL package is baked to a `.mov`
    // (decode → ffmpeg geometry → GPU WGSL → qtrle) and becomes its own
    // input, composited by `overlay` at the clip window. Baked clips are
    // pulled out of the ordinary per-clip chain loop and recorded here.
    let mut pre_render_chains: Vec<ClipChain> = Vec::new();
    let mut pre_render_excluded: std::collections::HashSet<(usize, usize)> =
        std::collections::HashSet::new();
    #[cfg(feature = "wgpu")]
    if let Some((bake_ffmpeg, bake_dir)) = bake_tools {
        if crate::wgsl::runtime::WgslEffectRuntime::new().is_ok() {
            for p in &final_plans {
                if !matches!(p.layer_kind, LayerKind::Video | LayerKind::Image) {
                    continue;
                }
                let layer = &doc.tracks.layers[p.layer_index];
                let clip = &layer.clips[p.clip_index];
                let effects: Vec<(
                    crate::effects::EffectPackage,
                    std::collections::BTreeMap<String, f64>,
                )> = clip
                    .effects
                    .iter()
                    .filter(|e| e.enabled)
                    .filter_map(|e| {
                        let pkg = catalogue.get(&e.id)?;
                        (pkg.kind.is_video() && pkg.wgsl.is_some())
                            .then(|| (pkg.clone(), e.params.clone()))
                    })
                    .collect();
                if effects.is_empty() {
                    continue;
                }
                let (tw, th, ox, oy) = match clip.transform {
                    Some(t) if t.w > 0 && t.h > 0 => (t.w, t.h, t.x, t.y),
                    _ => (canvas_w as i64, canvas_h as i64, 0, 0),
                };
                let t0 = p.out_start_ms as f64 / 1000.0;
                let t1v = p.vis_end_ms as f64 / 1000.0;
                let effect_kinds: Vec<(String, String)> = effects
                    .iter()
                    .map(|(pkg, _)| (pkg.id.clone(), pkg.kind.as_str().to_owned()))
                    .collect();
                let spec = crate::export::wgsl_bake::BakeSpec {
                    source: &base_dir.join(&p.file),
                    src_in_ms: clip.src_in_ms,
                    out_span_ms: (p.vis_end_ms - p.out_start_ms).max(1),
                    fps,
                    crop: clip.crop,
                    out_size: (tw.max(1) as u32, th.max(1) as u32),
                    flip_h: clip.flip_h,
                    flip_v: clip.flip_v,
                    effects,
                };
                let mov = bake_dir.join(format!("wgsl_clip_{}_{}.mov", p.layer_index, p.clip_index));
                match crate::export::wgsl_bake::bake(
                    bake_ffmpeg,
                    &spec,
                    &mov,
                    std::time::Duration::from_secs(3600),
                    None,
                ) {
                    Ok(()) => {
                        let input_idx = 1 + g.inputs.len();
                        g.inputs.push(InputSpec {
                            path: mov,
                            pre_args: Vec::new(),
                            pre_render: true,
                        });
                        let label = format!("[lvc{vseq}]");
                        pre_render_chains.push(ClipChain {
                            input_idx,
                            filter: String::new(),
                            label,
                            x: ox,
                            y: oy,
                            pos_expr: None,
                            t0_s: t0,
                            t1_s: t1v,
                            w: tw,
                            h: th,
                            blend: None,
                            pre_render: true,
                        });
                        vseq += 1;
                        pre_render_excluded.insert((p.layer_index, p.clip_index));
                        g.wgsl_pre_rendered += 1;
                        for (id, kind) in effect_kinds {
                            let entry = effect_uses.entry(id.clone()).or_insert_with(|| EffectUse {
                                id,
                                kind,
                                applied: 0,
                                rendered: 0,
                                renders: true,
                            });
                            entry.applied += 1;
                            entry.rendered += 1;
                        }
                    }
                    Err(e) => warnings.push(format!(
                        "layer '{}' clip '{}': WGSL effect pre-render failed — not rendered: {e}",
                        layer.id, clip.id
                    )),
                }
            }
        } else {
            warnings.push(
                "WGSL effects not pre-rendered: GPU runtime unavailable (export)".into(),
            );
        }
    }

    for (p, clip, layer) in eligible {
        // WGSL pre-rendered clips already became their own overlay chain —
        // don't also build the ordinary trim/scale chain for them.
        if pre_render_excluded.contains(&(p.layer_index, p.clip_index)) {
            continue;
        }
        let is_visual = matches!(p.layer_kind, LayerKind::Video | LayerKind::Image);
        let path = base_dir.join(&p.file);
        let is_image = p.layer_kind == LayerKind::Image;
        let input_idx = 1 + input_pos[&(p.file.clone(), is_image)];

        // Stream-kind check via probe (when available).
        if let Some(info) = probe(&path) {
            if is_visual && !info.has_video {
                skipped += 1;
                warnings.push(format!(
                    "layer '{}' clip '{}': {} has no video stream — skipped",
                    layer.id, clip.id, p.file
                ));
                continue;
            }
            if !is_visual && !info.has_audio {
                skipped += 1;
                warnings.push(format!(
                    "layer '{}' clip '{}': {} has no audio stream — skipped",
                    layer.id, clip.id, p.file
                ));
                continue;
            }
            if info.duration_ms > 0 && clip.src_out_ms > info.duration_ms {
                warnings.push(format!(
                    "layer '{}' clip '{}': srcOutMs {} beyond media duration {}ms — tail may be short",
                    layer.id, clip.id, clip.src_out_ms, info.duration_ms
                ));
            }
        }

        layer_set.insert(p.layer_index);
        // W-073-P3-EXPORT-KF: keyframed params this build renders.
        // Anything else keeps its static value — say so out loud
        // instead of silently dropping the animation.
        for kf_track in &clip.keyframes {
            if kf_track.keys.is_empty() {
                continue;
            }
            if !kf::is_renderable(&kf_track.param) {
                warnings.push(format!(
                    "layer '{}' clip '{}': keyframed param '{}' is not rendered by the export — static value used",
                    layer.id, clip.id, kf_track.param
                ));
            }
        }
        if is_visual {
            // E5 transitions: `vis_end` extends the enable window for
            // crossfade-out tails; `ext_src_s` extends the source trim
            // by the same output duration (play-on — media EOF degrades
            // to the overlay's last-frame hold, same as preview's
            // decode clamp).
            let t0 = p.out_start_ms as f64 / 1000.0;
            let t1 = p.out_end_ms as f64 / 1000.0;
            let t1v = p.vis_end_ms as f64 / 1000.0;
            // Source-domain extension for crossfade tails (output ms ×
            // speed = source ms).
            let ext_src_ms =
                ((p.vis_end_ms - p.out_end_ms) as f64 * p.speed).round() as i64;
            let mut f = format!("[{input_idx}:v]");
            if is_image {
                // Still image: input is already -loop/-t bounded; trim to
                // this clip's VISIBLE span and place on the output
                // timeline (crossfade tails show the same frame).
                let vis_span_s = (p.vis_end_ms - p.out_start_ms).max(1) as f64 / 1000.0;
                f.push_str(&format!(
                    "trim=duration={vis_span_s:.3},setpts=PTS-STARTPTS+{t0:.3}/TB"
                ));
            } else {
                // speed != 1 compresses/expands the source timestamps —
                // output span becomes src_span/speed (ClipPlan already
                // shaped the enable window the same way).
                let pts = if (p.speed - 1.0).abs() > f64::EPSILON {
                    format!("setpts=(PTS-STARTPTS)/{:.6}+{t0:.3}/TB", p.speed)
                } else {
                    format!("setpts=PTS-STARTPTS+{t0:.3}/TB")
                };
                f.push_str(&format!(
                    "trim=start={}:end={},{}",
                    secs(clip.src_in_ms),
                    secs(clip.src_out_ms.saturating_add(ext_src_ms)),
                    pts
                ));
            }
            if let Some(c) = clip.crop {
                if c.w > 0 && c.h > 0 {
                    // Negative crop offsets make ffmpeg abort — clamp to 0.
                    f.push_str(&format!(
                        ",crop={}:{}:{}:{}",
                        c.w,
                        c.h,
                        c.x.max(0),
                        c.y.max(0)
                    ));
                }
            }
            // Placement: explicit transform rect wins; otherwise fit the
            // whole canvas (same semantics as the screen track).
            let (tw, th, ox, oy) = match clip.transform {
                Some(t) if t.w > 0 && t.h > 0 => (t.w, t.h, t.x, t.y),
                _ => (canvas_w as i64, canvas_h as i64, 0, 0),
            };
            f.push_str(&format!(
                ",scale={tw}:{th}:force_original_aspect_ratio=decrease,pad={tw}:{th}:(ow-iw)/2:(oh-ih)/2,setsar=1"
            ));
            // Picture flips (W-073-P3, Concat `flip_h`/`flip_v`) — mirror
            // the placed frame before any transition/alpha work.
            if clip.flip_h {
                f.push_str(",hflip");
            }
            if clip.flip_v {
                f.push_str(",vflip");
            }
            // W-073-P4: applied effect packages ride the picture. A
            // package without an ffmpeg backend (Concat's visual ones
            // are WGSL shaders) warns instead of pretending to render.
            // Only visual packages belong here — an audio package on a
            // picture clip has no chain to ride.
            // The chain runs at the placement size — hand it to the
            // packages so a chain can size its own output (pixelate).
            let mut frame_env = std::collections::BTreeMap::new();
            frame_env.insert("width".to_owned(), tw as f64);
            frame_env.insert("height".to_owned(), th as f64);
            let effects = effect_fragments(
                &catalogue,
                clip,
                layer,
                true,
                false,
                false, // has_runtime: this clip was NOT pre-rendered
                warnings,
                &frame_env,
                &mut effect_uses,
            );
            for fragment in &effects.video {
                f.push_str(&format!(",{fragment}"));
            }
            // --- E6 transition catalog -----------------------------------
            // `t`/`T` in every expression = output-timeline seconds: clip
            // frames carry shifted PTS (setpts above), so scale eval=frame
            // `t`, geq `T`, and the overlay x/y `t` all share one clock.
            // Spatial kinds animate the clip rect; alpha kinds keep the
            // linear `fade` ramps (Dissolve = Crossfade alias).
            use crate::document::TransitionKind as TK;
            let mut geq_factors: Vec<String> = Vec::new();
            let mut zoom_factors: Vec<String> = Vec::new();
            let mut pos_x: Vec<String> = Vec::new();
            let mut pos_y: Vec<String> = Vec::new();
            let mut fade_in_d: Option<f64> = None;
            let mut fade_out: Option<(f64, f64)> = None; // (st_s, d_s)
            if let Some(t) = p.transition_in {
                let d = t.duration_ms as f64 / 1000.0;
                let pr = prog_expr("t", t0, d);
                match t.kind {
                    TK::Crossfade | TK::Dip | TK::Dissolve => fade_in_d = Some(d),
                    TK::ZoomIn => {
                        zoom_factors.push(format!("(0.5+0.5*{pr})"));
                        fade_in_d = Some(d);
                    }
                    TK::ZoomOut => {
                        zoom_factors.push(format!("(1.5-0.5*{pr})"));
                        fade_in_d = Some(d);
                    }
                    // Slide: offset = ±rect_size * (1 - p_in), px units.
                    TK::SlideLeft => pos_x.push(format!("+{tw}*(1-({pr}))")),
                    TK::SlideRight => pos_x.push(format!("-{tw}*(1-({pr}))")),
                    TK::SlideUp => pos_y.push(format!("+{th}*(1-({pr}))")),
                    TK::SlideDown => pos_y.push(format!("-{th}*(1-({pr}))")),
                    // Wipe-in: reveal x < W*p (grows left → right).
                    // geq's clock var is `T` (uppercase), not `t`.
                    TK::Wipe => {
                        let pr = prog_expr("T", t0, d);
                        geq_factors.push(format!("if(lt(X,W*({pr})),1,0)"));
                    }
                }
            }
            if let Some(t) = p.transition_out {
                let d = t.duration_ms as f64 / 1000.0;
                let pr = prog_expr("t", t1, d);
                match t.kind {
                    // Dip: ramp down inside the clip's own tail.
                    TK::Dip => fade_out = Some((t1 - d, d)),
                    TK::Crossfade | TK::Dissolve => fade_out = Some((t1, d)),
                    TK::ZoomIn => {
                        zoom_factors.push(format!("(1+0.5*{pr})"));
                        fade_out = Some((t1, d));
                    }
                    TK::ZoomOut => {
                        zoom_factors.push(format!("(1-0.5*{pr})"));
                        fade_out = Some((t1, d));
                    }
                    TK::SlideLeft => pos_x.push(format!("-{tw}*({pr})")),
                    TK::SlideRight => pos_x.push(format!("+{tw}*({pr})")),
                    TK::SlideUp => pos_y.push(format!("-{th}*({pr})")),
                    TK::SlideDown => pos_y.push(format!("+{th}*({pr})")),
                    // Wipe-out: visible x >= W*p (conceal sweeps L → R).
                    TK::Wipe => {
                        let pr = prog_expr("T", t1, d);
                        geq_factors.push(format!("if(gte(X,W*({pr})),1,0)"));
                    }
                }
            }
            // Zoom: uniform per-frame scale of the padded clip frame;
            // overlay recentering below keeps the rect center fixed.
            if !zoom_factors.is_empty() {
                let zf = zoom_factors.join("*");
                f.push_str(&format!(
                    ",scale=w='iw*({zf})':h='ih*({zf})':eval=frame,setsar=1"
                ));
            }
            // Alpha domain: needed for layer opacity, alpha fades, or a
            // wipe mask. fade (alpha) ramps; geq multiplies the wipe
            // reveal; colorchannelmixer then multiplies combined
            // layer×clip opacity — order matters.
            let needs_rgba = p.opacity < 1.0
                || fade_in_d.is_some()
                || fade_out.is_some()
                || !geq_factors.is_empty()
                || clip.keyframes.iter().any(|k| k.param == "opacity" && !k.keys.is_empty());
            if needs_rgba {
                f.push_str(",format=rgba");
            }
            if !geq_factors.is_empty() {
                let a = geq_factors.join("*");
                // geq `T` = frame pts seconds (output timeline, same as
                // the overlay `t` clock). NOTE: geq is per-pixel — slow
                // on large clips; wipe is opt-in per clip.
                f.push_str(&format!(
                    ",geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='alpha(X,Y)*{a}'"
                ));
            }
            if let Some(d) = fade_in_d {
                f.push_str(&format!(",fade=t=in:st={t0:.3}:d={d:.3}:alpha=1"));
            }
            if let Some((st, d)) = fade_out {
                f.push_str(&format!(",fade=t=out:st={st:.3}:d={d:.3}:alpha=1"));
            }
            // W-073-P3-EXPORT-KF: a keyframed opacity replaces the
            // static clip opacity (the lane opacity stays a constant
            // factor) and is evaluated per frame on the content clock.
            let kf_opacity = clip
                .keyframes
                .iter()
                .find(|k| k.param == "opacity" && !k.keys.is_empty());
            if let Some(tr) = kf_opacity {
                let ct = kf::video_content_time(
                    "T",
                    t0,
                    p.speed,
                    clip.src_in_ms as f64 / 1000.0,
                );
                if let Some(expr) = kf::value_expr(tr, &ct) {
                    let alpha = format!("alpha(X,Y)*({expr})*{:.6}", layer.opacity);
                    f.push_str(&format!(
                        ",geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='{alpha}'"
                    ));
                }
            } else if p.opacity < 1.0 {
                f.push_str(&format!(",colorchannelmixer=aa={:.3}", p.opacity));
            }
            // Animated overlay position: slide px terms + zoom recenter
            // (`w`/`h` = per-frame overlay dims from the eval=frame scale).
            let pos_expr = if pos_x.is_empty() && pos_y.is_empty() && zoom_factors.is_empty()
            {
                None
            } else {
                let mut xe = ox.to_string();
                for term in &pos_x {
                    xe.push_str(term);
                }
                let mut ye = oy.to_string();
                for term in &pos_y {
                    ye.push_str(term);
                }
                if !zoom_factors.is_empty() {
                    xe.push_str(&format!("+({tw}-w)/2"));
                    ye.push_str(&format!("+({th}-h)/2"));
                }
                Some((xe, ye))
            };
            // W-073-P3 blend: clip override wins over the lane default.
            // Non-normal modes composite via the `blend` filter on the
            // clip's static rect (build_argv). `pos_expr` means animated
            // geometry (slide/zoom) — the crop region can't follow it,
            // so warn once per mode and render normal.
            let eff_blend = clip.blend.unwrap_or(layer.blend);
            let mut blend = None;
            if !eff_blend.is_normal() {
                if pos_expr.is_some() {
                    if blend_fallback_warned.insert(eff_blend) {
                        warnings.push(format!(
                            "blend '{}' with animated clip geometry — rendered normal",
                            eff_blend
                        ));
                    }
                } else {
                    blend = Some(eff_blend);
                }
            }
            let label = format!("[lvc{vseq}]");
            f.push_str(&label);
            g.video.push(ClipChain {
                input_idx,
                filter: f,
                label,
                x: ox,
                y: oy,
                pos_expr,
                t0_s: t0,
                t1_s: t1v,
                w: tw,
                h: th,
                blend,
                pre_render: false,
            });
            vseq += 1;
        } else {
            // Audio clip chain.
            // E5: crossfade-out extends the source trim by the tail
            // duration (×speed) so real audio plays under the incoming
            // clip's fade-in; media EOF → apad silence (same as preview).
            let ext_src_ms =
                ((p.vis_end_ms - p.out_end_ms) as f64 * p.speed).round() as i64;
            let si = secs(clip.src_in_ms);
            let so = secs(clip.src_out_ms.saturating_add(ext_src_ms));
            let clip_dur_s =
                ((clip.src_out_ms.saturating_sub(clip.src_in_ms).max(1)) as f64) / 1000.0;
            // Fades live on the OUTPUT timeline: the clip's audible span
            // is src_span/speed (ClipPlan.out_* already reflects that).
            let out_clip_dur_s = clip_dur_s / p.speed.max(f64::EPSILON);
            let t0_ms = p.out_start_ms.max(0);
            let mut f = format!(
                "[{input_idx}:a]atrim=start={si}:end={so},asetpts=PTS-STARTPTS,aresample=async=1:first_pts=0,aformat=sample_fmts=fltp:sample_rates=48000:channel_layouts=stereo"
            );
            // Variable speed: chained atempo (each instance covers
            // 0.5–2.0×; wider ratios cascade).
            if (p.speed - 1.0).abs() > f64::EPSILON {
                f.push_str(&atempo_chain(p.speed));
            }
            // Level: gainDb (dB) wins over linear volume when both set.
            // W-073-P3-EXPORT-KF: a keyframed level replaces the static
            // one and is evaluated per frame on the content clock.
            let kf_level = clip
                .keyframes
                .iter()
                .find(|k| k.param == "volume" && !k.keys.is_empty())
                .or_else(|| {
                    clip.keyframes
                        .iter()
                        .find(|k| k.param == "gainDb" && !k.keys.is_empty())
                });
            if let Some(tr) = kf_level {
                let ct =
                    kf::audio_content_time("t", p.speed, clip.src_in_ms as f64 / 1000.0);
                if let Some(expr) = kf::value_expr(tr, &ct) {
                    // dB → linear gain.
                    let expr = if tr.param == "gainDb" {
                        format!("pow(10,({expr})/20)")
                    } else {
                        expr
                    };
                    f.push_str(&format!(",volume=volume='{expr}':eval=frame"));
                }
            } else if let Some(db) = clip.gain_db {
                f.push_str(&format!(",volume={db:.2}dB"));
            } else if let Some(v) = clip.volume {
                f.push_str(&format!(",volume={v:.3}"));
            }
            // W-073-P4: applied effect packages (the audio ones carry an
            // ffmpeg chain; the rest warn). Only audio packages belong
            // on the audio chain.
            let effects = effect_fragments(
                &catalogue,
                clip,
                layer,
                false,
                true,
                false, // has_runtime: audio chain — no WGSL pre-render
                warnings,
                &std::collections::BTreeMap::new(),
                &mut effect_uses,
            );
            for fragment in &effects.audio {
                f.push_str(&format!(",{fragment}"));
            }
            let fi_s = (clip.fade_in_ms.max(0) as f64 / 1000.0).min(out_clip_dur_s);
            let fo_s = (clip.fade_out_ms.max(0) as f64 / 1000.0).min(out_clip_dur_s);
            if fi_s > 0.0 {
                f.push_str(&format!(",afade=t=in:st=0:d={fi_s:.3}"));
            }
            if fo_s > 0.0 && out_clip_dur_s - fo_s > 0.0 {
                f.push_str(&format!(
                    ",afade=t=out:st={:.3}:d={fo_s:.3}",
                    out_clip_dur_s - fo_s
                ));
            }
            // E5 transitions — afade curve=qsin (quarter-sine ≈
            // equal-power pair; preview mirrors with sin/cos ramps).
            // st/d are clip-local seconds (post-asetpts timeline).
            if let Some(t) = p.transition_in {
                f.push_str(&format!(
                    ",afade=t=in:st=0:d={:.3}:curve=qsin",
                    t.duration_ms as f64 / 1000.0
                ));
            }
            if let Some(t) = p.transition_out {
                let d = t.duration_ms as f64 / 1000.0;
                match t.kind {
                    // Dip: ramp inside the clip's own tail.
                    crate::document::TransitionKind::Dip => {
                        f.push_str(&format!(
                            ",afade=t=out:st={:.3}:d={d:.3}:curve=qsin",
                            (out_clip_dur_s - d).max(0.0)
                        ));
                    }
                    // Every other kind (incl. spatial — audio has no
                    // spatial meaning): ramp across the extended tail
                    // [dur, dur+D), overlapping the next clip's
                    // fade-in.
                    _ => {
                        f.push_str(&format!(
                            ",afade=t=out:st={out_clip_dur_s:.3}:d={d:.3}:curve=qsin"
                        ));
                    }
                }
            }
            f.push_str(&format!(",adelay={t0_ms}|{t0_ms},apad,atrim=0:{out_s:.3},asetpts=PTS-STARTPTS"));
            let label = format!("[al{aseq}]");
            f.push_str(&label);
            g.audio.push(AudioChain { input_idx, filter: f, label });
            aseq += 1;
        }
        g.clips_rendered += 1;
    }

    // WGSL pre-rendered clips composite first (bottom of the layer stack),
    // then the ordinary clip chains in plan order.
    g.video.extend(pre_render_chains);
    g.effects = effect_uses.into_values().collect();
    g.clips_skipped += skipped;
    g.layers_rendered = layer_set.len() as u32;
    g
}

/// One applied effect package and what became of it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectUse {
    /// The package id.
    pub id: String,
    /// The package kind (audio / effect / filter / transition / generator).
    pub kind: String,
    /// How many clip instances applied it.
    pub applied: u32,
    /// How many of them landed in a filter chain.
    pub rendered: u32,
    /// Whether the engine can render the package here — via its ffmpeg
    /// chain, or (visual WGSL under feature `wgpu`) via the GPU pre-render.
    pub renders: bool,
}

/// The ffmpeg fragments of a clip's applied effect packages, split
/// by the chain that can carry them.
#[derive(Debug, Default)]
struct EffectFragments {
    /// Fragments for the clip's video chain.
    video: Vec<String>,
    /// Fragments for the clip's audio chain.
    audio: Vec<String>,
}

/// The ffmpeg fragments of the clip's applied effect packages, in
/// application order.
///
/// A package rides the chain its kind describes: an audio package on the
/// audio chain, a visual package on the video chain. A package that
/// cannot be rendered here (no ffmpeg backend, unknown id, or the clip
/// has no chain of that kind) warns — never a silent drop, and never a
/// fragment pushed into the wrong chain: ffmpeg would refuse the whole
/// graph over one misplaced filter.
fn effect_fragments(
    catalogue: &crate::effects::EffectCatalogue,
    clip: &TrackClip,
    layer: &TrackLayer,
    has_video: bool,
    has_audio: bool,
    // Whether a WGSL visual package on this clip is pre-rendered by the GPU
    // (feature `wgpu`) — then it counts as rendered even without an ffmpeg
    // chain.
    has_runtime: bool,
    warnings: &mut Vec<String>,
    extra: &std::collections::BTreeMap<String, f64>,
    uses: &mut std::collections::BTreeMap<String, EffectUse>,
) -> EffectFragments {
    let mut out = EffectFragments::default();
    for (index, effect) in clip.effects.iter().enumerate() {
        if !effect.enabled {
            continue;
        }
        let package = match catalogue.get(&effect.id) {
            Some(package) => package,
            None => {
                warnings.push(format!(
                    "layer '{}' clip '{}': unknown effect package '{}'",
                    layer.id, clip.id, effect.id
                ));
                continue;
            }
        };
        let wgsl_baked = has_runtime && package.kind.is_video() && package.wgsl.is_some();
        let use_entry = uses
            .entry(effect.id.clone())
            .or_insert_with(|| EffectUse {
                id: effect.id.clone(),
                kind: package.kind.as_str().to_owned(),
                applied: 0,
                rendered: 0,
                renders: package.ffmpeg.is_some() || wgsl_baked,
            });
        use_entry.applied += 1;
        // A WGSL visual package rides the GPU pre-render, not the ffmpeg
        // chain: count it rendered and emit no fragment (the `.mov` pair
        // carries the pixels).
        if wgsl_baked {
            use_entry.rendered += 1;
            continue;
        }
        // Which chain can carry this package — checked before the
        // chain is compiled: a package that has no chain here must not
        // even be evaluated (its context may not exist).
        let wants_audio = package.kind.is_audio();
        if wants_audio && !has_audio {
            warnings.push(format!(
                "layer '{}' clip '{}': audio effect package '{}' — this clip has no audio chain, not rendered",
                layer.id, clip.id, effect.id
            ));
            continue;
        }
        if !wants_audio && !has_video {
            warnings.push(format!(
                "layer '{}' clip '{}': visual effect package '{}' — this clip has no video chain, not rendered",
                layer.id, clip.id, effect.id
            ));
            continue;
        }
        let fragment = match package.ffmpeg_fragment_with_env(&effect.params, index, extra) {
            Ok(Some(fragment)) => fragment,
            Ok(None) => {
                warnings.push(format!(
                    "layer '{}' clip '{}': effect package '{}' has no ffmpeg backend — not rendered",
                    layer.id, clip.id, effect.id
                ));
                continue;
            }
            Err(error) => {
                warnings.push(format!(
                    "layer '{}' clip '{}': effect package '{}': {error}",
                    layer.id, clip.id, effect.id
                ));
                continue;
            }
        };
        if wants_audio {
            out.audio.push(fragment);
        } else {
            out.video.push(fragment);
        }
        uses
            .get_mut(&effect.id)
            .expect("the entry was just created")
            .rendered += 1;
    }
    out
}

/// `atempo` filter chain covering `speed` — each instance handles
/// 0.5–2.0×, wider ratios cascade (e.g. 4× → `atempo=2,atempo=2`).
fn atempo_chain(speed: f64) -> String {
    let mut s = speed;
    let mut parts: Vec<String> = Vec::new();
    while s > 2.0 {
        parts.push("atempo=2.000".into());
        s /= 2.0;
    }
    while s < 0.5 {
        parts.push("atempo=0.500".into());
        s /= 0.5;
    }
    parts.push(format!("atempo={s:.3}"));
    format!(",{}", parts.join(","))
}

/// ffmpeg seconds with millisecond precision (same as export::secs).
fn secs(ms: i64) -> String {
    format!("{:.3}", ms as f64 / 1000.0)
}

/// Clamped 0→1 progress expression for an edge window: `var` is the
/// filter's clock variable (`t` for scale/overlay, `T` for geq),
/// `start_s`/`d_s` are output-timeline seconds.
fn prog_expr(var: &str, start_s: f64, d_s: f64) -> String {
    format!("min(max(({var}-{start_s:.3})/{d_s:.3},0),1)")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::clips::MAX_LAYERS;
    use crate::document::*;
    use crate::keyframes::{ClipKey, Easing, KeyframeTrack};

    fn clip(id: &str, file: &str, _kind_src: &str) -> TrackClip {
        TrackClip {
            effects: Vec::new(),
            id: id.into(),
            source: ClipSource { kind: ClipSourceKind::Project, file: file.into() },
            src_in_ms: 0,
            src_out_ms: 2_000,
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
        }
    }

    fn layer(id: &str, kind: LayerKind, clips: Vec<TrackClip>) -> TrackLayer {
        TrackLayer {
            id: id.into(),
            kind: kind.into(),
            name: String::new(),
            enabled: true,
            locked: false,
            opacity: 1.0,
            blend: "normal".into(), muted: false, size: Default::default(),
            clips,
        }
    }

    fn doc_with(layers: Vec<TrackLayer>) -> RenderDocument {
        RenderDocument {
            schema_version: RENDER_SCHEMA_VERSION,
            project_id: None,
            source: Default::default(),
            canvas: Canvas { width: 64, height: 48, fps: 10, background: "#000".into() },
            timeline: RenderTimeline { duration_ms: 2_000, segments: vec![] },
            tracks: TrackSet { layers, ..Default::default() },
            export: ExportSettings::default(),
            preview: PreviewConfig::default(),
        }
    }

    #[test]
    fn empty_layers_produce_empty_graph() {
        let d = doc_with(vec![]);
        let g = plan(&d, Path::new("."), None, 64, 48, 10, 2_000, None, &mut Vec::new());
        assert!(g.is_empty());
    }

    #[test]
    fn video_and_audio_chains_generate() {
        let dir = tempfile::tempdir().unwrap();
        // Blind mode (ffprobe=None): files must exist for eligibility.
        std::fs::write(dir.path().join("v.mp4"), b"x").unwrap();
        std::fs::write(dir.path().join("a.wav"), b"x").unwrap();
        let mut vc = clip("c1", "v.mp4", "project");
        vc.transform = Some(Transform { x: 4, y: 4, w: 16, h: 16 });
        vc.timeline_start_ms = 500;
        let mut ac = clip("a1", "a.wav", "project");
        ac.gain_db = Some(-3.0);
        ac.fade_in_ms = 100;
        ac.timeline_start_ms = 250;
        let d = doc_with(vec![
            layer("L1", LayerKind::Video, vec![vc]),
            layer("L2", LayerKind::Audio, vec![ac]),
        ]);
        let mut w = Vec::new();
        let g = plan(&d, dir.path(), None, 64, 48, 10, 2_000, None, &mut w);
        assert_eq!(g.inputs.len(), 2, "one input per unique file");
        assert_eq!(g.video.len(), 1);
        assert_eq!(g.audio.len(), 1);
        assert_eq!(g.clips_rendered, 2);

        let v = &g.video[0];
        assert!(v.filter.contains("[1:v]trim=start=0.000:end=2.000"), "{}", v.filter);
        assert!(v.filter.contains("setpts=PTS-STARTPTS+0.500/TB"), "{}", v.filter);
        assert!(v.filter.contains("scale=16:16"), "{}", v.filter);
        assert_eq!((v.x, v.y), (4, 4));
        assert!((v.t0_s - 0.5).abs() < 1e-6 && (v.t1_s - 2.0).abs() < 1e-6);

        let a = &g.audio[0];
        assert!(a.filter.contains("[2:a]atrim=start=0.000:end=2.000"), "{}", a.filter);
        assert!(a.filter.contains("volume=-3.00dB"), "{}", a.filter);
        assert!(a.filter.contains("afade=t=in:st=0:d=0.100"), "{}", a.filter);
        assert!(a.filter.contains("adelay=250|250"), "{}", a.filter);
        assert!(a.filter.contains("apad,atrim=0:2.000"), "{}", a.filter);
        assert!(a.filter.ends_with("[al0]"), "{}", a.filter);
    }

    #[test]
    fn image_clip_gets_loop_input_and_trim() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("still.png"), b"x").unwrap();
        let mut c = clip("c1", "still.png", "project");
        c.src_out_ms = 1_500;
        let d = doc_with(vec![layer("L1", LayerKind::Image, vec![c])]);
        let mut w = Vec::new();
        let g = plan(&d, dir.path(), None, 64, 48, 10, 2_000, None, &mut w);
        assert_eq!(g.inputs.len(), 1);
        let pre = &g.inputs[0].pre_args;
        assert!(pre.windows(2).any(|w| w == ["-loop", "1"]), "{pre:?}");
        assert!(pre.windows(2).any(|w| w == ["-framerate", "10"]), "{pre:?}");
        assert!(g.video[0].filter.contains("trim=duration=1.500"), "{}", g.video[0].filter);
    }

    #[test]
    fn transitions_emit_fades_enable_extension_and_audio_ramps() {
        use crate::document::{ClipTransition, TransitionKind};
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("v.mp4"), b"x").unwrap();
        std::fs::write(dir.path().join("a.wav"), b"x").unwrap();
        // video clip: crossfade-out 400ms on a 2s clip at t=0
        let mut vc = clip("v1", "v.mp4", "project");
        vc.src_out_ms = 2_000;
        vc.transition_out = Some(ClipTransition { kind: TransitionKind::Crossfade, duration_ms: 400 });
        vc.transition_in = Some(ClipTransition { kind: TransitionKind::Dip, duration_ms: 200 });
        // audio clip: dip-out 300ms
        let mut ac = clip("a1", "a.wav", "project");
        ac.src_out_ms = 2_000;
        ac.transition_out = Some(ClipTransition { kind: TransitionKind::Dip, duration_ms: 300 });
        let mut d = doc_with(vec![
            layer("L1", LayerKind::Video, vec![vc]),
            layer("L2", LayerKind::Audio, vec![ac]),
        ]);
        d.timeline.duration_ms = 5_000; // room for the crossfade tail
        let mut w = Vec::new();
        let g = plan(&d, dir.path(), None, 64, 48, 10, 5_000, None, &mut w);
        assert_eq!(g.video.len(), 1);
        let v = &g.video[0];
        // enable window extends 400ms past nominal end (2.0 → 2.4)
        assert!((v.t1_s - 2.4).abs() < 1e-6, "t1_s={}", v.t1_s);
        // trim end extended by 400ms of source
        assert!(v.filter.contains("end=2.400"), "{}", v.filter);
        assert!(v.filter.contains("format=rgba"), "{}", v.filter);
        assert!(v.filter.contains("fade=t=in:st=0.000:d=0.200:alpha=1"), "{}", v.filter);
        assert!(v.filter.contains("fade=t=out:st=2.000:d=0.400:alpha=1"), "{}", v.filter);
        // audio: dip-out inside own tail → st = 2.0-0.3 = 1.7
        let a = &g.audio[0];
        assert!(a.filter.contains("afade=t=out:st=1.700:d=0.300:curve=qsin"), "{}", a.filter);
        // no crossfade → no atrim extension on audio
        assert!(a.filter.contains("end=2.000"), "{}", a.filter);
    }

    #[test]
    fn audio_crossfade_extends_atrim() {
        use crate::document::{ClipTransition, TransitionKind};
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.wav"), b"x").unwrap();
        let mut ac = clip("a1", "a.wav", "project");
        ac.src_out_ms = 2_000;
        ac.transition_out = Some(ClipTransition { kind: TransitionKind::Crossfade, duration_ms: 500 });
        let mut d = doc_with(vec![layer("L2", LayerKind::Audio, vec![ac])]);
        d.timeline.duration_ms = 4_000; // room for the crossfade tail
        let mut w = Vec::new();
        let g = plan(&d, dir.path(), None, 64, 48, 10, 4_000, None, &mut w);
        let a = &g.audio[0];
        // atrim extended 500ms past src_out
        assert!(a.filter.contains("end=2.500"), "{}", a.filter);
        // fade-out starts at nominal clip-local end (2.0s)
        assert!(a.filter.contains("afade=t=out:st=2.000:d=0.500:curve=qsin"), "{}", a.filter);
    }

    #[test]
    fn spatial_transitions_emit_position_geq_and_zoom_chains() {
        use crate::document::{ClipTransition, TransitionKind as TK};
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("v.mp4"), b"x").unwrap();
        let mk = |kind_in: TK, kind_out: TK| {
            let mut c = clip("v", "v.mp4", "project");
            c.src_out_ms = 2_000;
            c.transition_in = Some(ClipTransition { kind: kind_in, duration_ms: 400 });
            c.transition_out = Some(ClipTransition { kind: kind_out, duration_ms: 300 });
            c
        };
        // Slide left in + slide left out → animated overlay x, no alpha.
        let d = doc_with(vec![layer("L", LayerKind::Video, vec![mk(TK::SlideLeft, TK::SlideLeft)])]);
        let mut dd = d;
        dd.timeline.duration_ms = 4_000;
        let mut w = Vec::new();
        let g = plan(&dd, dir.path(), None, 64, 48, 10, 4_000, None, &mut w);
        let v = &g.video[0];
        assert!((v.t1_s - 2.3).abs() < 1e-6, "slide-out extends vis_end: {}", v.t1_s);
        let (xe, ye) = v.pos_expr.as_ref().expect("slide → pos_expr");
        assert!(xe.contains("64*(1-(min(max((t-0.000)/0.400,0),1)))"), "{xe}");
        assert!(xe.contains("-64*(min(max((t-2.000)/0.300,0),1))"), "{xe}");
        assert!(!v.filter.contains("fade="), "slide has no alpha fade: {}", v.filter);
        assert!(!v.filter.contains("format=rgba"), "slide needs no rgba: {}", v.filter);
        assert_eq!(ye, "0");

        // Wipe both edges → geq alpha mask with T-clock factors.
        let d = doc_with(vec![layer("L", LayerKind::Video, vec![mk(TK::Wipe, TK::Wipe)])]);
        let mut dd = d;
        dd.timeline.duration_ms = 4_000;
        let g = plan(&dd, dir.path(), None, 64, 48, 10, 4_000, None, &mut w);
        let f = &g.video[0].filter;
        assert!(f.contains("format=rgba"), "{f}");
        assert!(f.contains("geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='alpha(X,Y)*"), "{f}");
        assert!(f.contains("if(lt(X,W*(min(max((T-0.000)/0.400,0),1))),1,0)"), "{f}");
        assert!(f.contains("if(gte(X,W*(min(max((T-2.000)/0.300,0),1))),1,0)"), "{f}");
        assert!(g.video[0].pos_expr.is_none(), "wipe does not move the rect");

        // Zoom in/out → scale eval=frame + recentered overlay exprs + fades.
        let d = doc_with(vec![layer("L", LayerKind::Video, vec![mk(TK::ZoomIn, TK::ZoomOut)])]);
        let mut dd = d;
        dd.timeline.duration_ms = 4_000;
        let g = plan(&dd, dir.path(), None, 64, 48, 10, 4_000, None, &mut w);
        let v = &g.video[0];
        let f = &v.filter;
        assert!(f.contains("scale=w='iw*((0.5+0.5*min(max((t-0.000)/0.400,0),1))*(1-0.5*min(max((t-2.000)/0.300,0),1)))':h='ih*((0.5+0.5*min(max((t-0.000)/0.400,0),1))*(1-0.5*min(max((t-2.000)/0.300,0),1)))':eval=frame"), "{f}");
        assert!(f.contains("fade=t=in:st=0.000:d=0.400:alpha=1"), "{f}");
        assert!(f.contains("fade=t=out:st=2.000:d=0.300:alpha=1"), "{f}");
        let (xe, ye) = v.pos_expr.as_ref().unwrap();
        assert!(xe.contains("+(64-w)/2"), "{xe}");
        assert!(ye.contains("+(48-h)/2"), "{ye}");

        // Dissolve = crossfade alias → same fade chain, extended tail.
        let d = doc_with(vec![layer("L", LayerKind::Video, vec![mk(TK::Dissolve, TK::Dissolve)])]);
        let mut dd = d;
        dd.timeline.duration_ms = 4_000;
        let g = plan(&dd, dir.path(), None, 64, 48, 10, 4_000, None, &mut w);
        let v = &g.video[0];
        assert!((v.t1_s - 2.3).abs() < 1e-6);
        assert!(v.filter.contains("fade=t=in:st=0.000:d=0.400:alpha=1"), "{}", v.filter);
        assert!(v.filter.contains("fade=t=out:st=2.000:d=0.300:alpha=1"), "{}", v.filter);
        assert!(v.pos_expr.is_none());
    }

    #[test]
    fn muted_audio_excluded_speed_clips_render() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.wav"), b"x").unwrap();
        std::fs::write(dir.path().join("v.mp4"), b"x").unwrap();
        let mut muted = clip("m", "a.wav", "project");
        muted.muted = true;
        let mut fast = clip("f", "v.mp4", "project");
        fast.speed = 2.0;
        let mut slow_a = clip("s", "a.wav", "project");
        slow_a.speed = 0.5;
        let d = doc_with(vec![
            layer("LA", LayerKind::Audio, vec![muted, slow_a]),
            layer("LV", LayerKind::Video, vec![fast]),
        ]);
        let mut w = Vec::new();
        let g = plan(&d, dir.path(), None, 64, 48, 10, 2_000, None, &mut w);
        assert_eq!(g.audio.len(), 1, "muted excluded, slow audio kept");
        assert_eq!(g.video.len(), 1, "speed!=1 video now renders");
        assert_eq!(g.clips_rendered, 2);
        // 2x video: timestamps compressed → setpts division by speed.
        assert!(
            g.video[0].filter.contains("setpts=(PTS-STARTPTS)/2.000000"),
            "{}",
            g.video[0].filter
        );
        // 0.5x audio: atempo=0.500 stretches; out span doubles to 4s but
        // clamps at doc duration 2s via resolver.
        assert!(
            g.audio[0].filter.contains("atempo=0.500"),
            "{}",
            g.audio[0].filter
        );
    }

    #[test]
    fn atempo_chain_cascades_wide_ratios() {
        assert_eq!(atempo_chain(1.5), ",atempo=1.500");
        assert_eq!(atempo_chain(4.0), ",atempo=2.000,atempo=2.000");
        assert_eq!(atempo_chain(0.25), ",atempo=0.500,atempo=0.500");
    }

    #[test]
    fn layer_and_clip_caps_warn_and_skip() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("v.mp4"), b"x").unwrap();
        // 10 layers > MAX_LAYERS=8 → bottom 2 shed.
        let layers: Vec<TrackLayer> = (0..10)
            .map(|i| {
                let mut c = clip(&format!("c{i}"), "v.mp4", "project");
                c.timeline_start_ms = i as i64 * 100;
                layer(&format!("L{i}"), LayerKind::Video, vec![c])
            })
            .collect();
        let d = doc_with(layers);
        let mut w = Vec::new();
        let g = plan(&d, dir.path(), None, 64, 48, 10, 2_000, None, &mut w);
        assert_eq!(g.video.len(), MAX_LAYERS, "top {} layers kept", MAX_LAYERS);
        assert!(w.iter().any(|x| x.contains("MAX_LAYERS")), "{w:?}");
        // Top layer = L9 → its clip must be present.
        assert!(g.video.iter().any(|c| c.t0_s >= 0.9), "top layer clip kept");
    }

    #[test]
    fn flips_emit_hflip_vflip() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("v.mp4"), b"x").unwrap();
        let mut c = clip("c1", "v.mp4", "project");
        c.flip_h = true;
        c.flip_v = true;
        let d = doc_with(vec![layer("L", LayerKind::Video, vec![c])]);
        let mut w = Vec::new();
        let g = plan(&d, dir.path(), None, 64, 48, 10, 2_000, None, &mut w);
        let f = &g.video[0].filter;
        assert!(f.contains(",hflip"), "{f}");
        assert!(f.contains(",vflip"), "{f}");
        // Flips land after placement scale, before transition/alpha work.
        let hi = f.find(",hflip").unwrap();
        let si = f.find("setsar=1").unwrap();
        assert!(hi > si, "flip after setsar: {f}");
    }

    #[test]
    fn blend_modes_resolve_clip_over_lane() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("v.mp4"), b"x").unwrap();
        // Lane-level multiply applies to clips without an override.
        let mut l = layer("L", LayerKind::Video, vec![clip("c1", "v.mp4", "project")]);
        l.blend = BlendMode::Multiply;
        let d = doc_with(vec![l]);
        let mut w = Vec::new();
        let g = plan(&d, dir.path(), None, 64, 48, 10, 2_000, None, &mut w);
        assert_eq!(g.video[0].blend, Some(BlendMode::Multiply));
        assert_eq!((g.video[0].w, g.video[0].h), (64, 48), "full-canvas rect");
        // Clip override: normal clip on multiply lane → normal composite.
        let mut l2 = layer("L2", LayerKind::Video, vec![{
            let mut c = clip("c2", "v.mp4", "project");
            c.blend = Some(BlendMode::Normal);
            c
        }]);
        l2.blend = BlendMode::Multiply;
        let d2 = doc_with(vec![l2]);
        let g2 = plan(&d2, dir.path(), None, 64, 48, 10, 2_000, None, &mut w);
        assert_eq!(g2.video[0].blend, None, "clip normal overrides lane");
        // Clip-level screen on normal lane → screen.
        let mut c3 = clip("c3", "v.mp4", "project");
        c3.blend = Some(BlendMode::Screen);
        let d3 = doc_with(vec![layer("L3", LayerKind::Video, vec![c3])]);
        let g3 = plan(&d3, dir.path(), None, 64, 48, 10, 2_000, None, &mut w);
        assert_eq!(g3.video[0].blend, Some(BlendMode::Screen));
    }

    #[test]
    fn blend_with_animated_geometry_falls_back_with_warning() {
        use crate::document::{ClipTransition, TransitionKind};
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("v.mp4"), b"x").unwrap();
        // Slide transition → pos_expr → static crop impossible.
        let mut c = clip("c1", "v.mp4", "project");
        c.blend = Some(BlendMode::Multiply);
        c.transition_in = Some(ClipTransition { kind: TransitionKind::SlideLeft, duration_ms: 300 });
        let d = doc_with(vec![layer("L", LayerKind::Video, vec![c])]);
        let mut w = Vec::new();
        let g = plan(&d, dir.path(), None, 64, 48, 10, 2_000, None, &mut w);
        assert_eq!(g.video[0].blend, None, "animated geometry → normal");
        assert!(g.video[0].pos_expr.is_some());
        assert!(w.iter().any(|x| x.contains("blend 'multiply'")), "{w:?}");
        // Static geometry + wipe (geq alpha, no pos_expr) → blend kept.
        let mut c2 = clip("c2", "v.mp4", "project");
        c2.blend = Some(BlendMode::Darken);
        c2.transition_in = Some(ClipTransition { kind: TransitionKind::Wipe, duration_ms: 300 });
        let d2 = doc_with(vec![layer("L2", LayerKind::Video, vec![c2])]);
        let g2 = plan(&d2, dir.path(), None, 64, 48, 10, 2_000, None, &mut w);
        assert_eq!(g2.video[0].blend, Some(BlendMode::Darken), "wipe keeps static rect");
        assert!(g2.video[0].pos_expr.is_none());
    }

    // --- W-073-P3-EXPORT-KF: keyframes reach the filter graph --------

    fn kf_track(param: &str, keys: &[(i64, f64)]) -> KeyframeTrack {
        KeyframeTrack {
            param: param.into(),
            keys: keys
                .iter()
                .map(|(at_ms, value)| ClipKey {
                    at: crate::time::ms_to_ticks(*at_ms),
                    value: *value,
                    easing: Easing::LINEAR,
                })
                .collect(),
        }
    }

    #[test]
    fn keyframed_opacity_emits_animated_alpha() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("v.mp4"), b"x").unwrap();
        let mut vc = clip("c1", "v.mp4", "project");
        vc.opacity = Some(1.0);
        vc.keyframes = vec![kf_track("opacity", &[(0, 0.0), (2_000, 1.0)])];
        let d = doc_with(vec![layer("L1", LayerKind::Video, vec![vc])]);
        let mut w = Vec::new();
        let g = plan(&d, dir.path(), None, 64, 48, 10, 2_000, None, &mut w);
        let f = &g.video[0].filter;
        // Animated alpha on the content clock.
        assert!(
            f.contains("geq=r='r(X,Y)':g='g(X,Y)':b='b(X,Y)':a='alpha(X,Y)*"),
            "{f}"
        );
        assert!(f.contains("if(lt("), "{f}");
        // The static clip opacity is replaced by the animation — no
        // constant mixer on top of it.
        assert!(!f.contains("colorchannelmixer"), "{f}");
        // opacity IS a rendered param → no warning.
        assert!(!w.iter().any(|x| x.contains("not rendered")), "{w:?}");
    }

    #[test]
    fn keyframed_volume_emits_frame_evaluated_gain() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.wav"), b"x").unwrap();
        let mut ac = clip("a1", "a.wav", "project");
        ac.volume = Some(1.0);
        ac.keyframes = vec![kf_track("volume", &[(0, 0.0), (2_000, 2.0)])];
        let d = doc_with(vec![layer("L2", LayerKind::Audio, vec![ac])]);
        let mut w = Vec::new();
        let g = plan(&d, dir.path(), None, 64, 48, 10, 2_000, None, &mut w);
        let f = &g.audio[0].filter;
        assert!(f.contains("volume=volume='"), "{f}");
        assert!(f.contains("eval=frame"), "{f}");
        // The static level is replaced by the animation.
        assert!(!f.contains("volume=1.000"), "{f}");
    }

    #[test]
    fn keyframed_gain_db_converts_to_linear_gain() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.wav"), b"x").unwrap();
        let mut ac = clip("a1", "a.wav", "project");
        ac.gain_db = Some(-3.0);
        ac.keyframes = vec![kf_track("gainDb", &[(0, -6.0), (2_000, 0.0)])];
        let d = doc_with(vec![layer("L2", LayerKind::Audio, vec![ac])]);
        let mut w = Vec::new();
        let g = plan(&d, dir.path(), None, 64, 48, 10, 2_000, None, &mut w);
        let f = &g.audio[0].filter;
        // dB → linear factor at render time.
        assert!(f.contains("pow(10,"), "{f}");
        assert!(!f.contains("volume=-3.00dB"), "{f}");
    }

    #[test]
    fn unrenderable_keyframed_param_warns_and_keeps_static_value() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("v.mp4"), b"x").unwrap();
        let mut vc = clip("c1", "v.mp4", "project");
        vc.keyframes = vec![kf_track("transform.x", &[(0, 10.0), (2_000, 20.0)])];
        let d = doc_with(vec![layer("L1", LayerKind::Video, vec![vc])]);
        let mut w = Vec::new();
        let _g = plan(&d, dir.path(), None, 64, 48, 10, 2_000, None, &mut w);
        assert!(
            w.iter().any(|x| x.contains("transform.x") && x.contains("not rendered")),
            "{w:?}"
        );
    }

    // -- W-073-P4: effect packages reach the filter graph --------------

    const VINYL_TOML: &str = r##"
[effect]
id = "concat.vinyl"
name = "Vinyl"
kind = "audio"
category = "Tone"

[[param]]
key = "warmth"
label = "Warmth"
min = 0
max = 10
default = 5
step = 0.5

[ffmpeg]
chain = "highpass=f=250,lowpass=f=5000,equalizer=f=1200:t=q:w=1.5:g={fixed(2 + warmth * 0.4, 2)},alimiter=limit=0.95"
"##;

    fn write_package(dir: &Path, id: &str, toml: &str) {
        let pkg = dir.join("effects").join(id);
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(pkg.join("effect.toml"), toml).unwrap();
    }

    #[test]
    fn applied_audio_effect_emits_its_chain() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.wav"), b"x").unwrap();
        write_package(dir.path(), "concat.vinyl", VINYL_TOML);
        let mut ac = clip("a1", "a.wav", "project");
        ac.effects = vec![crate::document::AppliedEffect {
            id: "concat.vinyl".into(),
            params: std::collections::BTreeMap::from([("warmth".to_string(), 10.0)]),
            enabled: true,
        }];
        let d = doc_with(vec![layer("L2", LayerKind::Audio, vec![ac])]);
        let mut w = Vec::new();
        let g = plan(&d, dir.path(), None, 64, 48, 10, 2_000, None, &mut w);
        let f = &g.audio[0].filter;
        assert!(f.contains("highpass=f=250"), "{f}");
        // warmth = 10 → fixed(2 + 10 * 0.4, 2) = 6.00
        assert!(f.contains("g=6.00"), "{f}");
    }

    #[test]
    fn a_visual_effect_rides_the_video_chain() {
        // Our own visual packages have an ffmpeg chain — the picture
        // clip carries it, no project file needed.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("v.mp4"), b"x").unwrap();
        let mut vc = clip("c1", "v.mp4", "project");
        vc.effects = vec![crate::document::AppliedEffect {
            id: "nexus.adjust".into(),
            params: std::collections::BTreeMap::new(),
            enabled: true,
        }];
        let d = doc_with(vec![layer("L1", LayerKind::Video, vec![vc])]);
        let mut w = Vec::new();
        let g = plan(&d, dir.path(), None, 64, 48, 10, 2_000, None, &mut w);
        let f = &g.video[0].filter;
        assert!(f.contains("eq=brightness=0.000"), "{f}");
        assert!(!w.iter().any(|x| x.contains("not rendered")), "{w:?}");
    }

    #[test]
    fn an_audio_effect_on_a_picture_clip_warns_instead_of_breaking_the_graph() {
        // A picture clip has no audio chain in the layer graph — pushing
        // an audio filter into the video chain would make ffmpeg refuse
        // the whole export.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("v.mp4"), b"x").unwrap();
        let mut vc = clip("c1", "v.mp4", "project");
        vc.effects = vec![crate::document::AppliedEffect {
            id: "concat.vinyl".into(),
            params: std::collections::BTreeMap::new(),
            enabled: true,
        }];
        let d = doc_with(vec![layer("L1", LayerKind::Video, vec![vc])]);
        let mut w = Vec::new();
        let g = plan(&d, dir.path(), None, 64, 48, 10, 2_000, None, &mut w);
        assert!(
            !g.video[0].filter.contains("highpass"),
            "{}",
            g.video[0].filter
        );
        assert!(
            w.iter()
                .any(|x| x.contains("concat.vinyl") && x.contains("no audio chain")),
            "{w:?}"
        );
    }

    #[test]
    fn the_graph_records_which_packages_were_applied() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("v.mp4"), b"x").unwrap();
        let mut vc = clip("c1", "v.mp4", "project");
        vc.effects = vec![
            crate::document::AppliedEffect {
                id: "nexus.adjust".into(),
                params: std::collections::BTreeMap::new(),
                enabled: true,
            },
            crate::document::AppliedEffect {
                // An audio package on a picture clip: applied, not rendered.
                id: "concat.vinyl".into(),
                params: std::collections::BTreeMap::new(),
                enabled: true,
            },
        ];
        let d = doc_with(vec![layer("L1", LayerKind::Video, vec![vc])]);
        let mut w = Vec::new();
        let g = plan(&d, dir.path(), None, 64, 48, 10, 2_000, None, &mut w);
        let adjust = g
            .effects
            .iter()
            .find(|e| e.id == "nexus.adjust")
            .expect("the visual package is recorded");
        assert_eq!(adjust.kind, "effect");
        assert_eq!(adjust.applied, 1);
        assert_eq!(adjust.rendered, 1);
        assert!(adjust.renders);
        let vinyl = g
            .effects
            .iter()
            .find(|e| e.id == "concat.vinyl")
            .expect("the audio package is recorded");
        assert_eq!(vinyl.kind, "audio");
        assert_eq!(vinyl.applied, 1);
        assert_eq!(vinyl.rendered, 0, "no audio chain on a picture clip");
        assert!(vinyl.renders, "the package itself has a backend");
    }

    #[test]
    fn a_visual_effect_on_an_audio_clip_warns() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.wav"), b"x").unwrap();
        let mut ac = clip("a1", "a.wav", "project");
        ac.effects = vec![crate::document::AppliedEffect {
            id: "nexus.adjust".into(),
            params: std::collections::BTreeMap::new(),
            enabled: true,
        }];
        let d = doc_with(vec![layer("L2", LayerKind::Audio, vec![ac])]);
        let mut w = Vec::new();
        let g = plan(&d, dir.path(), None, 64, 48, 10, 2_000, None, &mut w);
        assert!(
            !g.audio[0].filter.contains("eq=brightness"),
            "{}",
            g.audio[0].filter
        );
        assert!(
            w.iter()
                .any(|x| x.contains("nexus.adjust") && x.contains("no video chain")),
            "{w:?}"
        );
    }

    #[test]
    fn a_disabled_effect_is_not_emitted() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.wav"), b"x").unwrap();
        write_package(dir.path(), "concat.vinyl", VINYL_TOML);
        let mut ac = clip("a1", "a.wav", "project");
        ac.effects = vec![crate::document::AppliedEffect {
            id: "concat.vinyl".into(),
            params: std::collections::BTreeMap::new(),
            enabled: false,
        }];
        let d = doc_with(vec![layer("L2", LayerKind::Audio, vec![ac])]);
        let mut w = Vec::new();
        let g = plan(&d, dir.path(), None, 64, 48, 10, 2_000, None, &mut w);
        assert!(!g.audio[0].filter.contains("highpass"), "{}", g.audio[0].filter);
    }

    #[test]
    fn a_builtin_package_renders_without_a_project_package() {
        // The audio packages ship with the engine — the UI's "Live"
        // badge is real: no project file needed.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.wav"), b"x").unwrap();
        let mut ac = clip("a1", "a.wav", "project");
        ac.effects = vec![crate::document::AppliedEffect {
            id: "concat.vinyl".into(),
            params: std::collections::BTreeMap::new(),
            enabled: true,
        }];
        let d = doc_with(vec![layer("L2", LayerKind::Audio, vec![ac])]);
        let mut w = Vec::new();
        let g = plan(&d, dir.path(), None, 64, 48, 10, 2_000, None, &mut w);
        let f = &g.audio[0].filter;
        assert!(f.contains("highpass=f=250"), "{f}");
        // The package default (warmth = 5) → fixed(2 + 5 * 0.4, 2) = 4.00
        assert!(f.contains("g=4.00"), "{f}");
        assert!(!w.iter().any(|x| x.contains("unknown effect")), "{w:?}");
    }

    #[test]
    fn unknown_effect_package_warns() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.wav"), b"x").unwrap();
        let mut ac = clip("a1", "a.wav", "project");
        ac.effects = vec![crate::document::AppliedEffect {
            id: "concat.nope".into(),
            params: std::collections::BTreeMap::new(),
            enabled: true,
        }];
        let d = doc_with(vec![layer("L2", LayerKind::Audio, vec![ac])]);
        let mut w = Vec::new();
        let _g = plan(&d, dir.path(), None, 64, 48, 10, 2_000, None, &mut w);
        assert!(
            w.iter().any(|x| x.contains("unknown effect package 'concat.nope'")),
            "{w:?}"
        );
    }

    #[test]
    fn a_visual_package_without_a_backend_warns() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("v.mp4"), b"x").unwrap();
        write_package(
            dir.path(),
            "concat.adjust",
            "[effect]\nid = \"concat.adjust\"\nkind = \"filter\"\ncategory = \"Adjust\"\n",
        );
        let mut vc = clip("c1", "v.mp4", "project");
        vc.effects = vec![crate::document::AppliedEffect {
            id: "concat.adjust".into(),
            params: std::collections::BTreeMap::new(),
            enabled: true,
        }];
        let d = doc_with(vec![layer("L1", LayerKind::Video, vec![vc])]);
        let mut w = Vec::new();
        let _g = plan(&d, dir.path(), None, 64, 48, 10, 2_000, None, &mut w);
        assert!(w.iter().any(|x| x.contains("no ffmpeg backend")), "{w:?}");
    }
}
