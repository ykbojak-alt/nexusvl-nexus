//! Text clips → caption-overlay items (W-070 text clips, v1).
//!
//! [`LayerKind::Text`] clips carry an inline [`TextClip`] payload and no
//! media file. Both render paths already composite timed text: export
//! burns a generated `.ass` through the `subtitles` filter (or the GPU
//! overlay intermediate), preview feeds the same [`CaptionDocument`]
//! to the glyphon overlay. Converting resolved clip plans into caption
//! items keeps ONE styling/placement model and pixel parity by
//! construction — at the cost of v1 limitations:
//!
//! - text renders ABOVE all media layers (overlay slot), regardless of
//!   the text layer's z-position;
//! - overlapping text clips draw in caption-item order (sorted by
//!   start/id), not layer order;
//! - clip `transitionIn`/`transitionOut`, `speed`, `transform`, `crop`,
//!   `muted`, `volume`/`gainDb` are ignored — `srcInMs..srcOutMs` is the
//!   on-screen span. `fadeInMs`/`fadeOutMs` ARE honored: they ride the
//!   caption item as `\fad` (ASS) / alpha envelope (GPU).

use std::collections::BTreeMap;

use crate::captions::model::{CaptionItem, CaptionStyle, DEFAULT_STYLE};
use crate::document::{LayerKind, RenderDocument};
use crate::timeline::ClipPlan;

/// Style-name prefix for text-clip styles inside a merged
/// [`crate::captions::CaptionDocument`] — keeps the `"tc:"` namespace
/// disjoint from caption-track style names.
pub const STYLE_PREFIX: &str = "tc:";

/// Convert cap-applied clip plans into caption items + the style map
/// they reference. `plans` MUST come from `apply_layer_caps` so preview
/// and export shed the same clips. Items are already on the OUTPUT
/// timeline (`out_start_ms`/`out_end_ms`); `end_ms` uses the nominal end
/// (transitions do not extend text visibility in v1).
pub fn collect(
    doc: &RenderDocument,
    plans: &[ClipPlan],
) -> (Vec<CaptionItem>, BTreeMap<String, CaptionStyle>) {
    let mut items = Vec::new();
    let mut styles: BTreeMap<String, CaptionStyle> = BTreeMap::new();
    // The implicit default style for unstyled text clips.
    styles.insert(
        format!("{STYLE_PREFIX}{DEFAULT_STYLE}"),
        doc.tracks.text_clip_styles.get(DEFAULT_STYLE).cloned().unwrap_or_default(),
    );
    for p in plans {
        if p.layer_kind != LayerKind::Text {
            continue;
        }
        let Some(t) = &p.text else { continue };
        if t.text.trim().is_empty() {
            continue;
        }
        let style_name = t.style.clone().unwrap_or_else(|| DEFAULT_STYLE.into());
        let key = format!("{STYLE_PREFIX}{style_name}");
        if !styles.contains_key(&key) {
            styles.insert(
                key.clone(),
                doc.tracks
                    .text_clip_styles
                    .get(&style_name)
                    .cloned()
                    .unwrap_or_default(),
            );
        }
        let clip = &doc.tracks.layers[p.layer_index].clips[p.clip_index];
        items.push(CaptionItem {
            id: format!("{}:{}", p.layer_id, p.clip_id),
            start_ms: p.out_start_ms,
            end_ms: Some(p.out_end_ms),
            text: t.text.clone(),
            style: Some(key),
            align: t.align,
            // Anchor px clamped to the canvas — unbounded \pos values
            // produce degenerate ASS/GPU placement (CODEX REVIEW3 LOW).
            x: t.x.map(|v| v.clamp(0, doc.canvas.width as i64)),
            y: t.y.map(|v| v.clamp(0, doc.canvas.height as i64)),
            // Combined layer×clip opacity rides the item so both
            // renderers multiply it into the glyph alpha identically.
            opacity: (p.opacity < 1.0).then_some(p.opacity.clamp(0.0, 1.0)),
            fade_in_ms: clip.fade_in_ms.max(0),
            fade_out_ms: clip.fade_out_ms.max(0),
        });
    }
    (items, styles)
}

/// Merge text-clip items/styles into an existing caption doc (or build
/// a fresh one). Returns `None` when there is nothing to add.
pub fn merge_into(
    base: Option<crate::captions::CaptionDocument>,
    items: Vec<CaptionItem>,
    styles: BTreeMap<String, CaptionStyle>,
) -> Option<crate::captions::CaptionDocument> {
    if items.is_empty() {
        return base;
    }
    let mut doc = base.unwrap_or_else(|| crate::captions::CaptionDocument {
        version: crate::captions::model::CAPTION_DOC_VERSION,
        items: Vec::new(),
        styles: BTreeMap::new(),
    });
    doc.items.extend(items);
    for (k, v) in styles {
        doc.styles.entry(k).or_insert(v);
    }
    Some(doc)
}

/// Validation warnings for ignored text-clip fields — surfaced through
/// the contract validator (never fatal).
pub fn clip_warnings(doc: &RenderDocument, plans: &[ClipPlan]) -> Vec<String> {
    let mut w = Vec::new();
    for p in plans {
        if p.layer_kind != LayerKind::Text {
            if p.text.is_some() {
                w.push(format!(
                    "layer '{}' clip '{}': text payload on a non-text layer — ignored",
                    p.layer_id, p.clip_id
                ));
            }
            continue;
        }
        let clip = &doc.tracks.layers[p.layer_index].clips[p.clip_index];
        let tag = format!("layer '{}' clip '{}'", p.layer_id, p.clip_id);
        if p.speed != 1.0 {
            w.push(format!("{tag}: speed ignored on text clips"));
        }
        if p.transition_in.is_some() || p.transition_out.is_some() {
            w.push(format!("{tag}: transitions ignored on text clips"));
        }
        if clip
            .transform
            .map(|t| t.w > 0 && t.h > 0)
            .unwrap_or(false)
            || clip.crop.is_some()
            || clip.muted
            || clip.volume.is_some()
            || clip.gain_db.is_some()
        {
            w.push(format!(
                "{tag}: transform/crop/mute/gain ignored on text clips"
            ));
        }
        if clip.text.is_none() {
            w.push(format!("{tag}: text layer clip missing text payload — skipped"));
        }
    }
    w
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::*;

    fn doc_with_text_layer(clips: Vec<TrackClip>) -> RenderDocument {
        RenderDocument {
            schema_version: RENDER_SCHEMA_VERSION,
            project_id: None,
            source: RenderSource { screen: "screen.mp4".into(), ..Default::default() },
            canvas: Canvas { width: 640, height: 360, fps: 30, background: "#000".into() },
            timeline: RenderTimeline { duration_ms: 10_000, segments: vec![] },
            tracks: TrackSet {
                layers: vec![TrackLayer {
                    id: "T1".into(),
                    kind: LayerKind::Text.into(),
                    name: String::new(),
                    enabled: true,
                    locked: false,
                    opacity: 0.5,
                    blend: "normal".into(), muted: false, size: Default::default(),
                    clips,
                }],
                ..Default::default()
            },
            export: ExportSettings::default(),
            preview: PreviewConfig::default(),
        }
    }

    fn tclip(id: &str, text: &str, start: i64, dur: i64) -> TrackClip {
        TrackClip {
            effects: Vec::new(),
            id: id.into(),
            source: ClipSource { kind: ClipSourceKind::Project, file: String::new() },
            src_in_ms: 0,
            src_out_ms: dur,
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
            text: Some(TextClip {
                text: text.into(),
                style: None,
                align: Some(8),
                x: Some(100),
                y: Some(50),
            }),
            flip_h: false,
            flip_v: false,
            blend: None,
            keyframes: vec![],
        }
    }

    #[test]
    fn collect_maps_clips_to_caption_items() {
        let doc = doc_with_text_layer(vec![tclip("c1", "Hello", 1_000, 3_000)]);
        let plans = crate::timeline::resolve_clips(&doc);
        let (items, styles) = collect(&doc, &plans);
        assert_eq!(items.len(), 1);
        let it = &items[0];
        assert_eq!((it.start_ms, it.end_ms), (1_000, Some(4_000)));
        assert_eq!(it.text, "Hello");
        assert_eq!(it.align, Some(8));
        assert_eq!(it.opacity, Some(0.5));
        assert_eq!((it.fade_in_ms, it.fade_out_ms), (0, 0));
        assert!(styles.contains_key("tc:default"));
        assert_eq!(it.style.as_deref(), Some("tc:default"));
    }

    #[test]
    fn collect_clamps_anchor_to_canvas() {
        let mut doc = doc_with_text_layer(vec![tclip("c1", "Edge", 0, 1_000)]);
        doc.tracks.layers[0].clips[0].text.as_mut().unwrap().x = Some(-50);
        doc.tracks.layers[0].clips[0].text.as_mut().unwrap().y = Some(99_999);
        let plans = crate::timeline::resolve_clips(&doc);
        let (items, _) = collect(&doc, &plans);
        assert_eq!(items[0].x, Some(0));
        assert_eq!(items[0].y, Some(360));
    }

    #[test]
    fn collect_maps_clip_fades_onto_items() {
        let mut doc = doc_with_text_layer(vec![tclip("c1", "Fade", 0, 2_000)]);
        doc.tracks.layers[0].clips[0].fade_in_ms = 200;
        doc.tracks.layers[0].clips[0].fade_out_ms = 400;
        let plans = crate::timeline::resolve_clips(&doc);
        let (items, _) = collect(&doc, &plans);
        assert_eq!((items[0].fade_in_ms, items[0].fade_out_ms), (200, 400));
    }

    #[test]
    fn collect_uses_named_style_and_skips_media() {
        let mut doc = doc_with_text_layer(vec![tclip("c1", "Hi", 0, 1_000)]);
        doc.tracks.layers[0].clips[0].text.as_mut().unwrap().style = Some("title".into());
        doc.tracks.text_clip_styles.insert(
            "title".into(),
            CaptionStyle { color: "#FF0000".into(), ..Default::default() },
        );
        // A media clip on a video layer must not produce items.
        doc.tracks.layers.push(TrackLayer {
            id: "V1".into(), kind: LayerKind::Video.into(), name: String::new(), enabled: true,
            locked: false, opacity: 1.0, blend: "normal".into(), muted: false, size: Default::default(),
            clips: vec![TrackClip {
                effects: Vec::new(),
                id: "m1".into(),
                source: ClipSource { kind: ClipSourceKind::Project, file: "a.mp4".into() },
                src_in_ms: 0, src_out_ms: 1_000, timeline_start_ms: 0, speed: 1.0,
                transform: None, crop: None, volume: None, gain_db: None, muted: false,
                fade_in_ms: 0, fade_out_ms: 0, transition_in: None, transition_out: None,
                opacity: None,
                text: None,
                flip_h: false,
                flip_v: false,
                blend: None,
                keyframes: vec![],
            }],
        });
        let plans = crate::timeline::resolve_clips(&doc);
        let (items, styles) = collect(&doc, &plans);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].style.as_deref(), Some("tc:title"));
        assert_eq!(styles["tc:title"].color, "#FF0000");
    }

    #[test]
    fn validate_requires_text_payload_on_text_layers() {
        let mut doc = doc_with_text_layer(vec![TrackClip {
            effects: Vec::new(),
            id: "bad".into(),
            source: ClipSource { kind: ClipSourceKind::Project, file: String::new() },
            src_in_ms: 0, src_out_ms: 1_000, timeline_start_ms: 0, speed: 1.0,
            transform: None, crop: None, volume: None, gain_db: None, muted: false,
            fade_in_ms: 0, fade_out_ms: 0, transition_in: None, transition_out: None,
            opacity: None,
            text: None,
                flip_h: false,
                flip_v: false,
                blend: None,
                keyframes: vec![],
            }]);
        assert!(doc.validate().is_err());
        doc.tracks.layers[0].clips[0].text = Some(TextClip {
            text: "ok".into(), style: None, align: None, x: None, y: None,
        });
        assert!(doc.validate().is_ok());
    }
}
