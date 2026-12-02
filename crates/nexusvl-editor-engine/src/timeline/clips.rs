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

use crate::document::{LayerKind, RenderDocument, TrackClip};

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
    /// Playback speed multiplier (1.0 = realtime).
    pub speed: f64,
    /// Layer-wide opacity (video/image only).
    pub opacity: f64,
    pub muted: bool,
}

impl ClipPlan {
    /// Source ms for an output-timeline ms inside this clip.
    /// `out == out_end_ms` maps to the clip's source out-point.
    /// Linear speed mapping, clamped to `[src_in, src_out]` so a clamped
    /// output tail never seeks past the media.
    pub fn map_out_to_src(&self, out_ms: i64) -> Option<i64> {
        if out_ms < self.out_start_ms || out_ms > self.out_end_ms {
            return None;
        }
        let src = self.src_in_ms
            + ((out_ms - self.out_start_ms) as f64 * self.speed).round() as i64;
        Some(src.clamp(self.src_in_ms, self.src_out_ms))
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
    let src_span = clip.src_out_ms - clip.src_in_ms;
    let out_span = (src_span as f64 / clip.speed) as i64;
    if out_span <= 0 {
        return None;
    }
    let out_start = clip.timeline_start_ms.clamp(0, duration_ms);
    let out_end = (out_start + out_span).min(duration_ms);
    if out_end <= out_start {
        return None;
    }
    Some(ClipPlan {
        layer_index: li,
        layer_id: layer.id.clone(),
        layer_kind: layer.kind,
        clip_index: ci,
        clip_id: clip.id.clone(),
        file: clip.source.file.clone(),
        src_in_ms: clip.src_in_ms,
        src_out_ms: clip.src_out_ms,
        out_start_ms: out_start,
        out_end_ms: out_end,
        speed: clip.speed,
        opacity: layer.opacity,
        muted: clip.muted,
    })
}

/// All clips covering output time `out_ms`, ordered bottom → top
/// (layer order, then clip order). Callers composite in this order —
/// later entries paint over earlier ones (owner priority rule).
pub fn clips_at<'a>(plans: &'a [ClipPlan], out_ms: i64) -> Vec<&'a ClipPlan> {
    plans
        .iter()
        .filter(|p| out_ms >= p.out_start_ms && out_ms < p.out_end_ms)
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
        }
    }

    #[test]
    fn resolve_orders_bottom_to_top_and_skips_disabled() {
        let l1 = TrackLayer {
            id: "L1".into(), kind: LayerKind::Video, name: String::new(),
            enabled: true, locked: false, opacity: 1.0, blend: "normal".into(),
            clips: vec![clip("c1", "a.mp4", 0, 5_000, 0)],
        };
        let l2 = TrackLayer {
            id: "L2".into(), kind: LayerKind::Video, name: String::new(),
            enabled: false, locked: false, opacity: 1.0, blend: "normal".into(),
            clips: vec![clip("c2", "b.mp4", 0, 5_000, 0)],
        };
        let l3 = TrackLayer {
            id: "L3".into(), kind: LayerKind::Audio, name: String::new(),
            enabled: true, locked: false, opacity: 1.0, blend: "normal".into(),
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
            id: id.into(), kind, name: String::new(), enabled: true, locked: false,
            opacity: 1.0, blend: "normal".into(), clips,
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
            id: "L".into(), kind: LayerKind::Video, name: String::new(), enabled: true,
            locked: false, opacity: 1.0, blend: "normal".into(),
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
            id: "L".into(), kind: LayerKind::Video, name: String::new(), enabled: true,
            locked: false, opacity: 1.0, blend: "normal".into(), clips: vec![c],
        }]);
        let plans = resolve_clips(&doc);
        assert_eq!(plans[0].out_end_ms, 2_000);
    }

    #[test]
    fn apply_layer_caps_sheds_bottom_layers_and_clip_tail() {
        // 10 contributing layers → bottom 2 shed, top 8 kept.
        let layers: Vec<TrackLayer> = (0..10)
            .map(|i| TrackLayer {
                id: format!("L{i}"), kind: LayerKind::Video, name: String::new(),
                enabled: true, locked: false, opacity: 1.0, blend: "normal".into(),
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

    #[test]
    fn apply_layer_caps_keeps_first_clips_per_layer() {
        let many: Vec<TrackClip> = (0..(MAX_CLIPS_PER_LAYER + 3))
            .map(|i| clip(&format!("c{i}"), "v.mp4", 0, 100, i as i64 * 100))
            .collect();
        let doc = doc_with_layers(vec![TrackLayer {
            id: "L".into(), kind: LayerKind::Video, name: String::new(), enabled: true,
            locked: false, opacity: 1.0, blend: "normal".into(), clips: many,
        }]);
        let plans = resolve_clips(&doc);
        let (kept, w) = apply_layer_caps(&plans);
        assert_eq!(kept.len(), MAX_CLIPS_PER_LAYER);
        assert_eq!(kept[0].clip_id, "c0");
        assert_eq!(kept.last().unwrap().clip_id, "c63");
        assert!(w.iter().any(|x| x.contains("clip")), "{w:?}");
    }
}
