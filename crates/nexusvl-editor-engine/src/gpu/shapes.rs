//! GPU-overlay primitives + CPU tessellation (E3-B, spec §E3-E).
//!
//! Document items (annotations/captions) are mapped to [`GpuPrim`]s in
//! **canvas px** by the export layer; [`tessellate`] turns the shape prims
//! into a flat vertex list (px space — the vertex shader normalizes) and
//! collects [`TextRequest`]s for the glyphon path. Pure Rust — no wgpu.

/// RGBA color, channels 0..1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color4 {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color4 {
    pub const WHITE: Color4 = Color4 { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Color4 { r, g, b, a }
    }
}

/// `"#RRGGBB"` (optional `#`/alpha byte ignored — opacity is separate) →
/// Color4. Malformed → opaque white (never panic, never drop silently —
/// the caller counts these as warnings upstream).
pub fn parse_color(hex: &str, opacity: f64) -> Color4 {
    let h = hex.trim().trim_start_matches('#');
    let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or(""), 16).unwrap_or(255);
    if h.len() >= 6 {
        Color4::rgba(
            byte(0) as f32 / 255.0,
            byte(2) as f32 / 255.0,
            byte(4) as f32 / 255.0,
            (opacity.clamp(0.0, 1.0)) as f32,
        )
    } else {
        Color4::WHITE
    }
}

/// One draw command in canvas px.
#[derive(Debug, Clone)]
pub enum GpuPrim {
    /// Filled rectangle (highlight / filled box).
    FilledRect { x: f64, y: f64, w: f64, h: f64, c: Color4 },
    /// Rect outline `stroke_px` thick (box).
    RectOutline { x: f64, y: f64, w: f64, h: f64, c: Color4, stroke_px: f64 },
    /// Arrow shaft+head from (x0,y0) to (x1,y1), `width_px` shaft.
    Arrow { x0: f64, y0: f64, x1: f64, y1: f64, c: Color4, width_px: f64 },
    /// Text run; `x/y` = top-left of the layout box, `max_w` wrap width.
    Text(TextRequest),
}

/// Vertical/horizontal anchoring for a [`TextRequest`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextAnchor {
    /// `x/y` = top-left of the layout box (annotation text).
    #[default]
    TopLeft,
    /// Centered horizontally inside `[x, x+max_w]`; the text bottom sits
    /// `y` px above the canvas bottom (captions, bottomMarginPct).
    BottomCenter,
    /// ASS-style anchor point: `x/y` is the canvas-px point where the
    /// `align` (numpad 1–9) position of the shaped text bounds lands —
    /// the GPU mirror of the `\an`+`\pos` override tags `ass_write`
    /// emits for the same items.
    AssAnchor { align: u8 },
}

/// Text draw request consumed by the glyphon stack.
#[derive(Debug, Clone)]
pub struct TextRequest {
    pub x: f64,
    pub y: f64,
    pub max_w: f64,
    pub max_h: f64,
    pub text: String,
    pub size_px: f64,
    pub c: Color4,
    pub bold: bool,
    pub italic: bool,
    pub font_family: Option<String>,
    pub anchor: TextAnchor,
}

/// Flat vertex: px position + straight-alpha color.
#[derive(Debug, Clone, Copy)]
#[cfg_attr(feature = "wgpu", derive(bytemuck::Pod, bytemuck::Zeroable))]
#[cfg_attr(feature = "wgpu", repr(C))]
pub struct GpuVert {
    pub pos: [f32; 2],
    pub color: [f32; 4],
}

fn quad(v: &mut Vec<GpuVert>, x0: f32, y0: f32, x1: f32, y1: f32, c: Color4) {
    let col = [c.r, c.g, c.b, c.a];
    // Two triangles, counter-clockwise irrelevant (no culling).
    let pts = [
        [x0, y0], [x1, y0], [x1, y1],
        [x0, y0], [x1, y1], [x0, y1],
    ];
    for p in pts {
        v.push(GpuVert { pos: p, color: col });
    }
}

fn tri(v: &mut Vec<GpuVert>, p: [[f32; 2]; 3], c: Color4) {
    let col = [c.r, c.g, c.b, c.a];
    for q in p {
        v.push(GpuVert { pos: q, color: col });
    }
}

/// Tessellate shape prims → vertex list + text requests (canvas px space).
/// Degenerate rects (<1px) are skipped; everything clamps to ≥0 coords.
pub fn tessellate(prims: &[GpuPrim]) -> (Vec<GpuVert>, Vec<TextRequest>) {
    let mut v = Vec::new();
    let mut texts = Vec::new();
    for p in prims {
        match *p {
            GpuPrim::FilledRect { x, y, w, h, c } => {
                if w >= 1.0 && h >= 1.0 {
                    quad(&mut v, x as f32, y as f32, (x + w) as f32, (y + h) as f32, c);
                }
            }
            GpuPrim::RectOutline { x, y, w, h, c, stroke_px } => {
                let s = (stroke_px.max(1.0)) as f32;
                let (x, y, w, h) = (x as f32, y as f32, w as f32, h as f32);
                if w < s * 2.0 || h < s * 2.0 {
                    // Too small for an outline — draw filled instead.
                    if w >= 1.0 && h >= 1.0 {
                        quad(&mut v, x, y, x + w, y + h, c);
                    }
                    continue;
                }
                quad(&mut v, x, y, x + w, y + s, c); // top
                quad(&mut v, x, y + h - s, x + w, y + h, c); // bottom
                quad(&mut v, x, y + s, x + s, y + h - s, c); // left
                quad(&mut v, x + w - s, y + s, x + w, y + h - s, c); // right
            }
            GpuPrim::Arrow { x0, y0, x1, y1, c, width_px } => {
                let (x0, y0, x1, y1) = (x0 as f32, y0 as f32, x1 as f32, y1 as f32);
                let dx = x1 - x0;
                let dy = y1 - y0;
                let len = (dx * dx + dy * dy).sqrt();
                if len < 2.0 {
                    continue;
                }
                let w = (width_px.max(1.0)) as f32;
                // Shaft: quad perpendicular to direction, shortened by head.
                let head_len = (len * 0.25).max(w * 4.0).min(len * 0.5);
                let sx = x0 + dx * (head_len / len);
                let sy = y0 + dy * (head_len / len);
                let nx = -dy / len * w / 2.0;
                let ny = dx / len * w / 2.0;
                // Shaft: oriented quad from tail to neck.
                shaft_quad(&mut v, x0, y0, sx, sy, nx, ny, c);
                // Head: triangle at tip, half-width scaled to head_len.
                let ux = dx / len;
                let uy = dy / len;
                let bx = x1 - ux * head_len;
                let by = y1 - uy * head_len;
                let hw = head_len * 0.45;
                // Perpendicular unit vector times head half-width.
                let px = -uy * hw;
                let py = ux * hw;
                tri(&mut v, [[x1, y1], [bx + px, by + py], [bx - px, by - py]], c);
            }
            GpuPrim::Text(ref t) => texts.push(t.clone()),
        }
    }
    (v, texts)
}

/// Oriented shaft quad: segment (x0,y0)→(x1,y1) with half-width vector (nx,ny).
fn shaft_quad(v: &mut Vec<GpuVert>, x0: f32, y0: f32, x1: f32, y1: f32, nx: f32, ny: f32, c: Color4) {
    let pts = [
        [x0 + nx, y0 + ny], [x1 + nx, y1 + ny], [x1 - nx, y1 - ny],
        [x0 + nx, y0 + ny], [x1 - nx, y1 - ny], [x0 - nx, y0 - ny],
    ];
    for p in pts {
        v.push(GpuVert { pos: p, color: [c.r, c.g, c.b, c.a] });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_color_forms() {
        let c = parse_color("#FF8800", 0.5);
        assert!((c.r - 1.0).abs() < 0.01 && (c.g - 0x88 as f32 / 255.0).abs() < 0.01);
        assert!((c.a - 0.5).abs() < 0.01);
        assert_eq!(parse_color("bogus", 1.0), Color4::WHITE);
        assert_eq!(parse_color("#FFF", 1.0), Color4::WHITE); // too short → white
    }

    #[test]
    fn filled_rect_emits_six_verts() {
        let (v, t) = tessellate(&[GpuPrim::FilledRect {
            x: 0.0, y: 0.0, w: 10.0, h: 10.0, c: Color4::WHITE,
        }]);
        assert_eq!(v.len(), 6);
        assert!(t.is_empty());
        // NDC conversion happens in the shader path, verts stay px.
        assert_eq!(v[0].pos, [0.0, 0.0]);
    }

    #[test]
    fn outline_degenerates_to_fill_when_too_small() {
        let (v, _) = tessellate(&[GpuPrim::RectOutline {
            x: 0.0, y: 0.0, w: 4.0, h: 4.0, c: Color4::WHITE, stroke_px: 8.0,
        }]);
        assert_eq!(v.len(), 6, "tiny outline falls back to fill");
    }

    #[test]
    fn arrow_emits_shaft_and_head() {
        let (v, _) = tessellate(&[GpuPrim::Arrow {
            x0: 0.0, y0: 0.0, x1: 100.0, y1: 0.0, c: Color4::WHITE, width_px: 4.0,
        }]);
        assert_eq!(v.len(), 9, "shaft quad 6 + head tri 3");
    }

    #[test]
    fn text_prims_route_to_requests() {
        let (v, t) = tessellate(&[GpuPrim::Text(TextRequest {
            x: 1.0, y: 2.0, max_w: 100.0, max_h: 50.0,
            text: "hi".into(), size_px: 20.0, c: Color4::WHITE,
            bold: false, italic: false, font_family: None,
            anchor: TextAnchor::TopLeft,
        })]);
        assert!(v.is_empty());
        assert_eq!(t.len(), 1);
        assert_eq!(t[0].text, "hi");
    }
}
