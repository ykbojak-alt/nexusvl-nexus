//! `CaptionDocument` v1 wire model (E3 §E3-C).
//!
//! `{version:1, items:[{id,startMs,endMs,text,style?}], styles:{name:{...}}}`.
//! `style` on an item names a key in `styles` (absent → `"default"`).

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const CAPTION_DOC_VERSION: u32 = 1;
pub const DEFAULT_STYLE: &str = "default";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CaptionDocument {
    pub version: u32,
    pub items: Vec<CaptionItem>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub styles: BTreeMap<String, CaptionStyle>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CaptionItem {
    pub id: String,
    pub start_ms: i64,
    /// `None` treated as +∞ at parse; normalize clamps to source duration.
    pub end_ms: Option<i64>,
    pub text: String,
    /// Style name into `styles`; absent/unknown → `"default"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    /// Optional free placement (text clips): ASS `\an` alignment 1–9.
    /// When `align`/`x`/`y` are all absent the item renders in the
    /// style's default position (bottom-center captions).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<u8>,
    /// Anchor point x/y in canvas px (with `align`); absent → canvas
    /// center when placement fields are used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<i64>,
    /// Optional opacity multiplier 0.0–1.0 (text-clip layer opacity).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<f64>,
    /// Linear fade-in/out ramps in ms (text clips); `0` = hard cut.
    /// ASS renders via `\fad`; the GPU path multiplies glyph alpha by
    /// the same linear envelope.
    #[serde(default)]
    pub fade_in_ms: i64,
    #[serde(default)]
    pub fade_out_ms: i64,
}

impl Default for CaptionItem {
    fn default() -> Self {
        CaptionItem {
            id: String::new(),
            start_ms: 0,
            end_ms: None,
            text: String::new(),
            style: None,
            align: None,
            x: None,
            y: None,
            opacity: None,
            fade_in_ms: 0,
            fade_out_ms: 0,
        }
    }
}

/// Caption style block — the subset the ASS fallback + GPU path honor.
/// Unknown fields are ignored on parse (forward-compat), never fatal.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CaptionStyle {
    /// Font family name; `None` → engine default (bundled/ASS default).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub font_family: Option<String>,
    /// Font size px at 1080p reference height (scaled by canvas height).
    pub font_size_px: u32,
    /// "#RRGGBB" primary color.
    pub color: String,
    /// Outline color "#RRGGBB".
    pub outline_color: String,
    /// Outline width px (1080p reference).
    pub outline_px: u32,
    /// Drop shadow px.
    pub shadow_px: u32,
    /// Bottom margin as % of canvas height (0..100).
    pub bottom_margin_pct: f64,
    /// Max text width as % of canvas width (0 = unconstrained).
    pub max_width_pct: f64,
    pub bold: bool,
    pub italic: bool,
}

impl Default for CaptionStyle {
    fn default() -> Self {
        CaptionStyle {
            font_family: None,
            font_size_px: 42,
            color: "#FFFFFF".into(),
            outline_color: "#000000".into(),
            outline_px: 2,
            shadow_px: 1,
            bottom_margin_pct: 8.0,
            max_width_pct: 90.0,
            bold: false,
            italic: false,
        }
    }
}

impl CaptionDocument {
    /// Items sorted deterministically: startMs, then endMs, then id.
    pub fn sorted_items(&self) -> Vec<&CaptionItem> {
        let mut v: Vec<&CaptionItem> = self.items.iter().collect();
        v.sort_by_key(|i| (i.start_ms, i.end_ms.unwrap_or(i64::MAX), i.id.clone()));
        v
    }

    /// Style for an item: named style → fallback `"default"` → built-in.
    pub fn style_for(&self, item: &CaptionItem) -> CaptionStyle {
        item.style
            .as_deref()
            .and_then(|n| self.styles.get(n))
            .or_else(|| self.styles.get(DEFAULT_STYLE))
            .cloned()
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_roundtrip() {
        let doc = CaptionDocument {
            version: 1,
            items: vec![CaptionItem {
                id: "c1".into(),
                start_ms: 0,
                end_ms: Some(1500),
                text: "hello".into(),
                style: Some("pop".into()),
            ..Default::default()
            }],
            styles: BTreeMap::from([(
                "pop".into(),
                CaptionStyle { color: "#FFD400".into(), ..Default::default() },
            )]),
        };
        let j = serde_json::to_string(&doc).unwrap();
        let back: CaptionDocument = serde_json::from_str(&j).unwrap();
        assert_eq!(back.items.len(), 1);
        assert_eq!(back.style_for(&back.items[0]).color, "#FFD400");
        // Unknown style name falls back to default.
        let mut it = back.items[0].clone();
        it.style = Some("nope".into());
        assert_eq!(back.style_for(&it).color, "#FFFFFF");
    }
}
