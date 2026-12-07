//! v2 clip resolution (0.7.0 multi-track, ARCH-w070spec / DEVIN-w070tracks).
//!
//! [`resolve_clips`] turns `tracks.layers[].clips[]` into flat [`ClipPlan`]s
//! on the OUTPUT timeline; [`clips_at`] answers "which clips cover this
//! output time" — the seam preview compositors and the export filter-graph
//! generator share. Screen keep-ranges stay on [`super::SegmentResolver`];
//! clips are a separate axis (media lanes), per the converged spec.
//!
//! Timing rule (DEVIN §2.3): `timeline.durationMs` is authoritative —
//! clip output ranges are clamped to `[0, durationMs]`; `validate_document`
//! already warns on overflow. `speed != 1.0` maps src↔out linearly and
//! renders via `setpts`/`atempo` retimestamping on both paths.

use crate::document::{ClipTransition, LayerKind, RenderDocument, TextClip, TrackClip, TransitionKind};

/// One clip resolved onto the output timeline.
#[derive(Debug, Clone, PartialEq)]
pub struct ClipPlan {
    /// Index into `doc.tracks.layers` (z-order: higher = on top).
    pub layer_index: usize,
    pub layer_id: String,
    pub layer_kind: LayerKind,
    /// Index of the clip inside its layer.
    pub clip_index: usize,
    pub clip_id: String,
    /// Project-relative media file.
    pub file: String,
    pub src_in_ms: i64,
    pub src_out_ms: i64,
    /// Output-timeline range (clamped to document duration).
    pub out_start_ms: i64,
    pub out_end_ms: i64,
    /// Visibility end on the output timeline: `out_end_ms` plus the
    /// transition-out extension (every kind except `Dip` animates across
    /// the tail; dip fades inside the nominal span and does not extend).
    /// `clips_at` and decoders use this bound.
    pub vis_end_ms: i64,
    /// Edge transitions with durations already clamped to the clip's
    /// output span (`<= 0` durations resolve to `None`).
    pub transition_in: Option<ClipTransition>,
    pub transition_out: Option<ClipTransition>,
    /// Playback speed multiplier (1.0 = realtime).
    pub speed: f64,
    /// Inline text payload (`LayerKind::Text` clips); `None` for media.
    pub text: Option<TextClip>,
    /// Combined layer×clip opacity (video/image/text; 0.0–1.0).
    pub opacity: f64,
    pub muted: bool,
}

impl ClipPlan {
    /// Source ms for an output-timeline ms inside this clip's VISIBLE
    /// range `[out_start, vis_end)`. Inside the nominal span this is the
    /// linear speed map; inside a crossfade-out tail it keeps advancing
    /// past `src_out` (play-on semantics — export extends `atrim`/`trim`
    /// the same way; media EOF degrades to the decoder's last frame).
    pub fn map_out_to_src(&self, out_ms: i64) -> Option<i64> {
        if out_ms < self.out_start_ms || out_ms > self.vis_end_ms {
            return None;
        }
        let src = self.src_in_ms
            + ((out_ms - self.out_start_ms) as f64 * self.speed).round() as i64;
        let max_src = self.src_in_ms
            + ((self.vis_end_ms - self.out_start_ms) as f64 * self.speed).round() as i64;
        Some(src.clamp(self.src_in_ms, max_src.max(self.src_out_ms)))
    }

    /// Combined transition alpha at output time `out_ms` (1.0 outside
    /// ramps) — the preview-side mirror of export's `fade`/`afade`
    /// chains. Linear for video parity with `fade type=tri`; callers
    /// square/curve it for audio (see `preview::audio`). Spatial kinds
    /// keep alpha at 1.0 except `Zoom*` (which also fade); use
    /// [`Self::transition_fx_at`] for the full transform state.
    pub fn transition_alpha_at(&self, out_ms: i64) -> f64 {
        self.transition_fx_at(out_ms).alpha
    }

    /// Full per-frame transition state at output time `out_ms` — alpha
    /// multiplier plus spatial offsets (fractions of the clip rect),
    /// uniform scale about the rect center, and an optional normalized
    /// reveal window `(x, y, w, h)` in `0..=1` clip-rect space (wipe).
    /// Preview applies this to [`super::super::preview::scene_compositor::ClipDraw`];
    /// export mirrors it with `overlay` position expressions, `scale
    /// eval=frame`, and `geq` alpha masks — keep the two in lockstep.
    pub fn transition_fx_at(&self, out_ms: i64) -> ClipFx {
        let mut fx = ClipFx::default();
        if let Some(t) = self.transition_in {
            if t.duration_ms > 0 {
                let p = (out_ms.saturating_sub(self.out_start_ms) as f64
                    / t.duration_ms as f64)
                .clamp(0.0, 1.0);
                fx.apply_in(t.kind, p);
            }
        }
        if let Some(t) = self.transition_out {
            if t.duration_ms > 0 {
                match t.kind {
                    // Dip fades inside the nominal span — no tail window.
                    TransitionKind::Dip => {
                        let p = (self.out_end_ms.saturating_sub(out_ms) as f64
                            / t.duration_ms as f64)
                        .clamp(0.0, 1.0);
                        fx.alpha *= p;
                    }
                    // Every other kind animates across the extended
                    // tail [out_end, vis_end).
                    _ => {
                        let p = (out_ms.saturating_sub(self.out_end_ms) as f64
                            / t.duration_ms as f64)
                        .clamp(0.0, 1.0);
                        fx.apply_out(t.kind, p);
                    }
                }
            }
        }
        fx
    }
}

/// Per-frame transition transform state (see
/// [`ClipPlan::transition_fx_at`]). `dx`/`dy` are fractions of the clip
/// rect's width/height; `scale` is uniform about the rect center;
/// `reveal` is a normalized sub-rect of the clip rect (wipe scissor).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClipFx {
    pub alpha: f64,
    pub dx: f64,
    pub dy: f64,
    pub scale: f64,
    pub reveal: Option<(f64, f64, f64, f64)>,
}

impl Default for ClipFx {
    fn default() -> Self {
        ClipFx { alpha: 1.0, dx: 0.0, dy: 0.0, scale: 1.0, reveal: None }
    }
}

impl ClipFx {
    /// `transitionIn` progress `p` (0→1 across the clip head).
    fn apply_in(&mut self, kind: TransitionKind, p: f64) {
        match kind {
            TransitionKind::Crossfade
            | TransitionKind::Dip
            | TransitionKind::Dissolve => self.alpha *= p,
            TransitionKind::SlideLeft => self.dx += 1.0 - p,
            TransitionKind::SlideRight => self.dx -= 1.0 - p,
            TransitionKind::SlideUp => self.dy += 1.0 - p,
            TransitionKind::SlideDown => self.dy -= 1.0 - p,
            TransitionKind::Wipe => self.intersect_reveal(0.0, 0.0, p, 1.0),
            TransitionKind::ZoomIn => {
                self.scale *= 0.5 + 0.5 * p;
                self.alpha *= p;
            }
            TransitionKind::ZoomOut => {
                self.scale *= 1.5 - 0.5 * p;
                self.alpha *= p;
            }
        }
    }

    /// `transitionOut` progress `p` (0→1 across the extended tail;
    /// `Dip` never reaches here — it fades inside the span).
    fn apply_out(&mut self, kind: TransitionKind, p: f64) {
        match kind {
            TransitionKind::Crossfade | TransitionKind::Dissolve => self.alpha *= 1.0 - p,
            TransitionKind::SlideLeft => self.dx -= p,
            TransitionKind::SlideRight => self.dx += p,
            TransitionKind::SlideUp => self.dy -= p,
            TransitionKind::SlideDown => self.dy += p,
            // Conceal sweeps left → right, mirroring the in-edge reveal.
            TransitionKind::Wipe => self.intersect_reveal(p, 0.0, 1.0 - p, 1.0),
            TransitionKind::ZoomIn => {
                self.scale *= 1.0 + 0.5 * p;
                self.alpha *= 1.0 - p;
            }
            TransitionKind::ZoomOut => {
                self.scale *= 1.0 - 0.5 * p;
                self.alpha *= 1.0 - p;
            }
            TransitionKind::Dip => {}
        }
    }

    /// Intersect the current reveal window with `(x, y, w, h)` — both
    /// edges may be wipes on a short clip.
    fn intersect_reveal(&mut self, x: f64, y: f64, w: f64, h: f64) {
        let r = match self.reveal {
            Some((ax, ay, aw, ah)) => {
                let nx = x.max(ax);
                let ny = y.max(ay);
                let nx1 = (x + w).min(ax + aw);
                let ny1 = (y + h).min(ay + ah);
                (nx, ny, (nx1 - nx).max(0.0), (ny1 - ny).max(0.0))
            }
            None => (x, y, w.max(0.0), h.max(0.0)),
        };
        self.reveal = Some(r);
    }
}

/// Resolve all enabled layers' clips onto the output timeline.
///
/// - Disabled layers and empty/invalid clips are skipped (validation is
///   `RenderDocument::validate`'s job — the resolver is total).
/// - Output ranges clamp to `[0, timeline.durationMs]`; clips fully
///   outside the duration drop out.
/// - Result order = layer order (bottom → top), clips in authored order —
///   stable for z-order compositing.
pub fn resolve_clips(doc: &RenderDocument) -> Vec<ClipPlan> {
    let dur = doc.timeline.duration_ms.max(0);
    let mut plans = Vec::new();
    for (li, layer) in doc.tracks.layers.iter().enumerate() {
        if !layer.enabled {
            continue;
        }
        for (ci, clip) in layer.clips.iter().enumerate() {
            if let Some(p) = plan_clip(li, ci, layer, clip, dur) {
                plans.push(p);
            }
        }
    }
    plans
}

fn plan_clip(
    li: usize,
    ci: usize,
    layer: &crate::document::TrackLayer,
    clip: &TrackClip,
    duration_ms: i64,
) -> Option<ClipPlan> {
    if clip.src_out_ms <= clip.src_in_ms || clip.speed <= 0.0 {
        return None;
    }
    // out span = src span / speed (speed-adjusted output duration).
    let src_span = clip.src_out_ms.saturating_sub(clip.src_in_ms);
    let out_span = (src_span as f64 / clip.speed) as i64;
    if out_span <= 0 {
        return None;
    }
    let out_start = clip.timeline_start_ms.clamp(0, duration_ms);
    let out_end = (out_start + out_span).min(duration_ms);
    if out_end <= out_start {
        return None;
    }
    // Transitions: durations clamp to the clip's output span; <=0 drops.
    // Every non-Dip out-transition extends visibility past out_end (the
    // tail overlaps the next clip's entrance — alpha for fades, motion
    // for slide/wipe/zoom); dip stays inside the nominal span.
    let span = out_end - out_start;
    let clamp_tr = |t: Option<ClipTransition>| -> Option<ClipTransition> {
        t.filter(|t| t.duration_ms > 0).map(|mut t| {
            t.duration_ms = t.duration_ms.min(span);
            t
        })
    };
    let transition_in = clamp_tr(clip.transition_in);
    let transition_out = clamp_tr(clip.transition_out);
    let vis_end = out_end
        + transition_out
            .filter(|t| t.kind != TransitionKind::Dip)
            .map(|t| t.duration_ms)
            .unwrap_or(0);
    Some(ClipPlan {
        layer_index: li,
        layer_id: layer.id.clone(),
        // Untyped lanes (W-073-P2a): an inline text payload makes the
        // clip a text item on ANY lane; otherwise the lane's free-form
        // kind resolves to a render kind (unknown → general media).
        layer_kind: if clip.text.is_some() {
            LayerKind::Text
        } else {
            layer.kind.render_kind()
        },
        clip_index: ci,
        clip_id: clip.id.clone(),
        file: clip.source.file.clone(),
        src_in_ms: clip.src_in_ms,
        src_out_ms: clip.src_out_ms,
        out_start_ms: out_start,
        out_end_ms: out_end,
        vis_end_ms: vis_end.min(duration_ms),
        transition_in,
        transition_out,
        speed: clip.speed,
        text: clip.text.clone(),
        // Combined layer×clip opacity — every consumer (export filter
        // chain, preview ClipDraw, text-clip caption item) multiplies
        // once, so per-clip fades/transitions stay consistent.
        opacity: layer.opacity * clip.opacity.unwrap_or(1.0).clamp(0.0, 1.0),
        // Lane-level mute (W-073-P2a) silences every clip on the lane;
        // clip-level `muted` still applies per clip.
        muted: clip.muted || layer.muted,
    })
}

/// All clips covering output time `out_ms`, ordered bottom → top
/// (layer order, then clip order). Callers composite in this order —
/// later entries paint over earlier ones (owner priority rule).
pub fn clips_at<'a>(plans: &'a [ClipPlan], out_ms: i64) -> Vec<&'a ClipPlan> {
    plans
        .iter()
        .filter(|p| out_ms >= p.out_start_ms && out_ms < p.vis_end_ms)
        .collect()
}

/// Enabled contributing layers beyond this are shed, bottom-first
/// (owner rule: the upper track has priority).
pub const MAX_LAYERS: usize = 8;
/// Clips per layer beyond this are shed, tail-first.
pub const MAX_CLIPS_PER_LAYER: usize = 64;

/// Apply the render caps shared by export and preview so both paths shed
/// exactly the same clips. Plans are ordered bottom → top; when more
/// than [`MAX_LAYERS`] layers contribute clips the BOTTOM excess is
/// dropped, and each layer keeps at most the first
/// [`MAX_CLIPS_PER_LAYER`] of its clips (authored order preserved).
///
/// Returns the kept plans (z-order preserved) plus warning strings —
/// callers push them into their own warning channel.
pub fn apply_layer_caps(plans: &[ClipPlan]) -> (Vec<ClipPlan>, Vec<String>) {
    let mut layer_first_seen: Vec<usize> = Vec::new();
    for p in plans {
        if !layer_first_seen.contains(&p.layer_index) {
            layer_first_seen.push(p.layer_index);
        }
    }
    let overflow_layers = layer_first_seen.len().saturating_sub(MAX_LAYERS);
    let allowed: std::collections::HashSet<usize> = layer_first_seen
        .iter()
        .skip(overflow_layers)
        .copied()
        .collect();
    let mut warnings = Vec::new();
    if overflow_layers > 0 {
        warnings.push(format!(
            "{overflow_layers} media layer(s) exceed MAX_LAYERS={MAX_LAYERS} — bottom layers skipped"
        ));
    }

    let mut kept = Vec::with_capacity(plans.len());
    let mut per_layer_kept: std::collections::HashMap<usize, usize> =
        std::collections::HashMap::new();
    let mut clip_skips = 0u32;
    for p in plans {
        if !allowed.contains(&p.layer_index) {
            clip_skips += 1;
            continue;
        }
        let n = per_layer_kept.entry(p.layer_index).or_insert(0);
        if *n >= MAX_CLIPS_PER_LAYER {
            clip_skips += 1;
            continue;
        }
        *n += 1;
        kept.push(p.clone());
    }
    if clip_skips > 0 {
        warnings.push(format!(
            "{clip_skips} layer clip(s) skipped — caps MAX_LAYERS={MAX_LAYERS}/MAX_CLIPS_PER_LAYER={MAX_CLIPS_PER_LAYER}"
        ));
    }
    (kept, warnings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::*;

    fn doc_with_layers(layers: Vec<TrackLayer>) -> RenderDocument {
        RenderDocument {
            schema_version: RENDER_SCHEMA_VERSION,
            project_id: None,
            source: Default::default(),
            canvas: Canvas { width: 640, height: 360, fps: 30, background: "#000".into() },
            timeline: RenderTimeline { duration_ms: 10_000, segments: vec![] },
            tracks: TrackSet { layers, ..Default::default() },
            export: ExportSettings::default(),
            preview: PreviewConfig::default(),
        }
    }

    fn clip(id: &str, file: &str, src_in: i64, src_out: i64, start: i64) -> TrackClip {
        TrackClip {
            effects: Vec::new(),
            id: id.into(),
            source: ClipSource { kind: ClipSourceKind::Project, file: file.into() },
            src_in_ms: src_in,
            src_out_ms: src_out,
            timeline_start_ms: start,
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

    #[test]
    fn resolve_orders_bottom_to_top_and_skips_disabled() {
        let l1 = TrackLayer {
            id: "L1".into(), kind: LayerKind::Video.into(), name: String::new(),
            enabled: true, locked: false, opacity: 1.0, blend: "normal".into(), muted: false, size: Default::default(),
            clips: vec![clip("c1", "a.mp4", 0, 5_000, 0)],
        };
        let l2 = TrackLayer {
            id: "L2".into(), kind: LayerKind::Video.into(), name: String::new(),
            enabled: false, locked: false, opacity: 1.0, blend: "normal".into(), muted: false, size: Default::default(),
            clips: vec![clip("c2", "b.mp4", 0, 5_000, 0)],
        };
        let l3 = TrackLayer {
            id: "L3".into(), kind: LayerKind::Audio.into(), name: String::new(),
            enabled: true, locked: false, opacity: 1.0, blend: "normal".into(), muted: false, size: Default::default(),
            clips: vec![clip("c3", "vo.wav", 0, 3_000, 1_000)],
        };
        let doc = doc_with_layers(vec![l1, l2, l3]);
        let plans = resolve_clips(&doc);
        assert_eq!(plans.len(), 2, "disabled layer skipped");
        assert_eq!(plans[0].layer_id, "L1");
        assert_eq!(plans[1].layer_id, "L3");
        assert_eq!(plans[1].out_start_ms, 1_000);
        assert_eq!(plans[1].out_end_ms, 4_000);
    }

    #[test]
    fn clips_at_returns_z_ordered_actives() {
        let mk = |id: &str, kind: LayerKind, clips: Vec<TrackClip>| TrackLayer {
            id: id.into(), kind: kind.into(), name: String::new(), enabled: true, locked: false,
            opacity: 1.0, blend: "normal".into(), muted: false, size: Default::default(), clips,
        };
        let doc = doc_with_layers(vec![
            mk("bottom", LayerKind::Video, vec![clip("b", "b.mp4", 0, 9_000, 0)]),
            mk("top", LayerKind::Video, vec![clip("t", "t.mp4", 0, 2_000, 5_000)]),
        ]);
        let plans = resolve_clips(&doc);
        let at_1s = clips_at(&plans, 1_000);
        assert_eq!(at_1s.len(), 1);
        assert_eq!(at_1s[0].clip_id, "b");
        let at_6s = clips_at(&plans, 6_000);
        assert_eq!(at_6s.len(), 2);
        // bottom→top order: later paints over earlier.
        assert_eq!(at_6s[0].clip_id, "b");
        assert_eq!(at_6s[1].clip_id, "t");
        assert!(clips_at(&plans, 9_500).is_empty());
    }

    #[test]
    fn clips_clamp_to_duration_and_map_src() {
        let doc = doc_with_layers(vec![TrackLayer {
            id: "L".into(), kind: LayerKind::Video.into(), name: String::new(), enabled: true,
            locked: false, opacity: 1.0, blend: "normal".into(), muted: false, size: Default::default(),
            clips: vec![
                clip("late", "x.mp4", 0, 5_000, 20_000), // fully beyond 10s dur → dropped
                clip("over", "y.mp4", 2_000, 8_000, 8_000), // ends 14s → clamp 10s
            ],
        }]);
        let plans = resolve_clips(&doc);
        assert_eq!(plans.len(), 1);
        assert_eq!(plans[0].clip_id, "over");
        assert_eq!(plans[0].out_end_ms, 10_000);
        // out 9s → src 2s + (9-8)*1.0 = 3s
        assert_eq!(plans[0].map_out_to_src(9_000), Some(3_000));
        assert_eq!(plans[0].map_out_to_src(10_000), Some(4_000));
        assert_eq!(plans[0].map_out_to_src(11_000), None);
    }

    #[test]
    fn speed_scales_output_span() {
        let mut c = clip("sp", "s.mp4", 0, 4_000, 0);
        c.speed = 2.0; // 4s src → 2s out
        let doc = doc_with_layers(vec![TrackLayer {
            id: "L".into(), kind: LayerKind::Video.into(), name: String::new(), enabled: true,
            locked: false, opacity: 1.0, blend: "normal".into(), muted: false, size: Default::default(), clips: vec![c],
        }]);
        let plans = resolve_clips(&doc);
        assert_eq!(plans[0].out_end_ms, 2_000);
    }

    #[test]
    fn clip_opacity_combines_with_layer() {
        let mut c = clip("op", "o.mp4", 0, 1_000, 0);
        c.opacity = Some(0.5);
        let doc = doc_with_layers(vec![TrackLayer {
            id: "L".into(), kind: LayerKind::Video.into(), name: String::new(), enabled: true,
            locked: false, opacity: 0.5, blend: "normal".into(), muted: false, size: Default::default(), clips: vec![c],
        }]);
        let plans = resolve_clips(&doc);
        assert!((plans[0].opacity - 0.25).abs() < 1e-9);
    }

    #[test]
    fn transitions_clamp_resolve_and_extend_visibility() {
        use crate::document::{ClipTransition, TransitionKind};
        let mut a = clip("a", "a.mp4", 0, 4_000, 0); // out [0,4000)
        a.transition_out = Some(ClipTransition { kind: TransitionKind::Crossfade, duration_ms: 500 });
        let mut b = clip("b", "b.mp4", 0, 4_000, 4_000);
        b.transition_in = Some(ClipTransition { kind: TransitionKind::Dip, duration_ms: 1_000_000 }); // clamps to span
        let c = {
            let mut c = clip("c", "c.mp4", 0, 4_000, 8_000);
            c.transition_out = Some(ClipTransition { kind: TransitionKind::Dip, duration_ms: 300 });
            c
        };
        let mut doc = doc_with_layers(vec![TrackLayer {
            id: "L".into(), kind: LayerKind::Video.into(), name: String::new(), enabled: true,
            locked: false, opacity: 1.0, blend: "normal".into(), muted: false, size: Default::default(),
            clips: vec![a, b, c],
        }]);
        doc.timeline.duration_ms = 20_000; // room for all three clips
        let plans = resolve_clips(&doc);
        assert_eq!(plans.len(), 3);
        // crossfade-out extends visibility 500ms past nominal end.
        assert_eq!(plans[0].out_end_ms, 4_000);
        assert_eq!(plans[0].vis_end_ms, 4_500);
        assert_eq!(plans[0].transition_out.unwrap().duration_ms, 500);
        // dip-out does NOT extend.
        assert_eq!(plans[2].out_end_ms, 12_000);
        assert_eq!(plans[2].vis_end_ms, 12_000);
        // oversized transition_in clamps to the clip's 4s span.
        assert_eq!(plans[1].transition_in.unwrap().duration_ms, 4_000);
        // clips_at sees the crossfade tail; map_out_to_src plays on.
        let at = clips_at(&plans, 4_200);
        assert_eq!(at.len(), 2, "a-tail + b overlap at 4.2s");
        assert_eq!(at[0].clip_id, "a");
        // out 4.2s → src 4.2s (past src_out=4.0 — play-on semantics)
        assert_eq!(plans[0].map_out_to_src(4_200), Some(4_200));
        assert_eq!(plans[0].map_out_to_src(4_600), None, "past vis_end");
        // alpha ramps: a fades 1→0 across [4000,4500].
        assert_eq!(plans[0].transition_alpha_at(4_000), 1.0);
        assert!((plans[0].transition_alpha_at(4_250) - 0.5).abs() < 1e-6);
        assert_eq!(plans[0].transition_alpha_at(4_500), 0.0);
        // b transition_in (clamped 4000ms = full span): fades in over
        // its whole [4000,8000) range.
        assert_eq!(plans[1].transition_alpha_at(4_000), 0.0);
        assert_eq!(plans[1].transition_alpha_at(6_000), 0.5);
        assert_eq!(plans[1].transition_alpha_at(8_000), 1.0);
        // c dip-out: inside last 300ms of [8000,12000) → [11700,12000).
        assert_eq!(plans[2].transition_alpha_at(11_700), 1.0);
        assert!((plans[2].transition_alpha_at(11_850) - 0.5).abs() < 1e-6);
        assert_eq!(plans[2].transition_alpha_at(12_000), 0.0);
    }

    #[test]
    fn nonpositive_transition_drops() {
        use crate::document::{ClipTransition, TransitionKind};
        let mut c = clip("z", "z.mp4", 0, 2_000, 0);
        c.transition_in = Some(ClipTransition { kind: TransitionKind::Crossfade, duration_ms: 0 });
        let doc = doc_with_layers(vec![TrackLayer {
            id: "L".into(), kind: LayerKind::Video.into(), name: String::new(), enabled: true,
            locked: false, opacity: 1.0, blend: "normal".into(), muted: false, size: Default::default(), clips: vec![c],
        }]);
        let plans = resolve_clips(&doc);
        assert!(plans[0].transition_in.is_none());
        assert_eq!(plans[0].vis_end_ms, plans[0].out_end_ms);
    }

    #[test]
    fn apply_layer_caps_sheds_bottom_layers_and_clip_tail() {
        // 10 contributing layers → bottom 2 shed, top 8 kept.
        let layers: Vec<TrackLayer> = (0..10)
            .map(|i| TrackLayer {
                id: format!("L{i}"), kind: LayerKind::Video.into(), name: String::new(),
                enabled: true, locked: false, opacity: 1.0, blend: "normal".into(), muted: false, size: Default::default(),
                clips: vec![clip(&format!("c{i}"), "v.mp4", 0, 1_000, i as i64 * 100)],
            })
            .collect();
        let plans = resolve_clips(&doc_with_layers(layers));
        let (kept, w) = apply_layer_caps(&plans);
        assert_eq!(kept.len(), MAX_LAYERS);
        assert_eq!(kept[0].layer_id, "L2", "bottom layers shed first");
        assert_eq!(kept.last().unwrap().layer_id, "L9");
        assert!(w.iter().any(|x| x.contains("MAX_LAYERS")), "{w:?}");
    }

    fn plan_with_tr(kind_in: Option<TransitionKind>, kind_out: Option<TransitionKind>) -> ClipPlan {
        let mut c = clip("fx", "f.mp4", 0, 4_000, 1_000); // out [1000,5000)
        c.transition_in = kind_in.map(|kind| ClipTransition { kind, duration_ms: 500 });
        c.transition_out = kind_out.map(|kind| ClipTransition { kind, duration_ms: 400 });
        let mut doc = doc_with_layers(vec![TrackLayer {
            id: "L".into(), kind: LayerKind::Video.into(), name: String::new(), enabled: true,
            locked: false, opacity: 1.0, blend: "normal".into(), muted: false, size: Default::default(), clips: vec![c],
        }]);
        doc.timeline.duration_ms = 10_000;
        resolve_clips(&doc).remove(0)
    }

    #[test]
    fn fx_slide_offsets_and_alpha() {
        // slide_left in: enters from +1 width → 0 over [1000,1500).
        let p = plan_with_tr(Some(TransitionKind::SlideLeft), None);
        let f0 = p.transition_fx_at(1_000);
        assert!((f0.dx - 1.0).abs() < 1e-6 && f0.alpha == 1.0);
        let fmid = p.transition_fx_at(1_250);
        assert!((fmid.dx - 0.5).abs() < 1e-6);
        assert_eq!(p.transition_fx_at(1_500).dx, 0.0);
        // slide_left out: exits toward -1 over tail [5000,5400).
        let p = plan_with_tr(None, Some(TransitionKind::SlideLeft));
        assert_eq!(p.vis_end_ms, 5_400, "non-dip out extends vis_end");
        let f = p.transition_fx_at(5_200); // p_out = 0.5
        assert!((f.dx + 0.5).abs() < 1e-6 && f.alpha == 1.0);
        assert_eq!(p.transition_fx_at(5_400).dx, -1.0);
        // directions: up enters from below (+dy), down exits downward (+dy tail)
        let p = plan_with_tr(Some(TransitionKind::SlideUp), Some(TransitionKind::SlideDown));
        assert!(p.transition_fx_at(1_250).dy > 0.4);
        assert!(p.transition_fx_at(5_200).dy > 0.4);
    }

    #[test]
    fn fx_wipe_reveal_windows() {
        let p = plan_with_tr(Some(TransitionKind::Wipe), Some(TransitionKind::Wipe));
        // in-edge: reveal grows L→R over [1000,1500).
        let r = p.transition_fx_at(1_250).reveal.unwrap();
        assert!((r.0).abs() < 1e-6 && (r.2 - 0.5).abs() < 1e-6 && (r.3 - 1.0).abs() < 1e-6);
        // mid-clip: full reveal.
        let r = p.transition_fx_at(3_000).reveal.unwrap();
        assert!((r.2 - 1.0).abs() < 1e-6);
        // out-edge tail [5000,5400): conceal sweeps L→R — visible right part.
        let r = p.transition_fx_at(5_200).reveal.unwrap(); // p_out=0.5
        assert!((r.0 - 0.5).abs() < 1e-6 && (r.2 - 0.5).abs() < 1e-6);
        assert!(p.transition_fx_at(5_400).reveal.unwrap().2 <= 1e-6);
        assert_eq!(p.transition_alpha_at(5_200), 1.0, "wipe keeps alpha 1");
    }

    #[test]
    fn fx_zoom_scale_and_alpha() {
        let p = plan_with_tr(Some(TransitionKind::ZoomIn), Some(TransitionKind::ZoomOut));
        // in: scale 0.5→1 + alpha 0→1 over head.
        let f = p.transition_fx_at(1_250); // p=0.5
        assert!((f.scale - 0.75).abs() < 1e-6);
        assert!((f.alpha - 0.5).abs() < 1e-6);
        assert_eq!(p.transition_fx_at(1_500).scale, 1.0);
        // out tail [5000,5400): ZoomOut scale 1→0.5, alpha 1→0.
        let f = p.transition_fx_at(5_200); // p_out=0.5
        assert!((f.scale - 0.75).abs() < 1e-6);
        assert!((f.alpha - 0.5).abs() < 1e-6);
        let f = p.transition_fx_at(5_400);
        assert!(f.scale <= 0.5 + 1e-6 && f.alpha <= 1e-6);
    }

    #[test]
    fn fx_dissolve_matches_crossfade_and_dip_stays_inside() {
        let pd = plan_with_tr(Some(TransitionKind::Dissolve), Some(TransitionKind::Dissolve));
        assert_eq!(pd.vis_end_ms, 5_400);
        assert!((pd.transition_alpha_at(5_200) - 0.5).abs() < 1e-6);
        // dip out does NOT extend and ramps inside the span.
        let p = plan_with_tr(None, Some(TransitionKind::Dip));
        assert_eq!(p.vis_end_ms, p.out_end_ms);
        assert!((p.transition_alpha_at(4_800) - 0.5).abs() < 1e-6);
        assert_eq!(p.transition_alpha_at(5_000), 0.0);
    }

    #[test]
    fn apply_layer_caps_keeps_first_clips_per_layer() {
        let many: Vec<TrackClip> = (0..(MAX_CLIPS_PER_LAYER + 3))
            .map(|i| clip(&format!("c{i}"), "v.mp4", 0, 100, i as i64 * 100))
            .collect();
        let doc = doc_with_layers(vec![TrackLayer {
            id: "L".into(), kind: LayerKind::Video.into(), name: String::new(), enabled: true,
            locked: false, opacity: 1.0, blend: "normal".into(), muted: false, size: Default::default(), clips: many,
        }]);
        let plans = resolve_clips(&doc);
        let (kept, w) = apply_layer_caps(&plans);
        assert_eq!(kept.len(), MAX_CLIPS_PER_LAYER);
        assert_eq!(kept[0].clip_id, "c0");
        assert_eq!(kept.last().unwrap().clip_id, "c63");
        assert!(w.iter().any(|x| x.contains("clip")), "{w:?}");
    }
}
