//! Design tokens taken from the Figma frame "Relay · Agentic Workflow IDE" (node 2:2),
//! plus small text-drawing helpers.

use egui::{pos2, vec2, Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect};

pub const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

// Surfaces & borders
pub const WHITE: Color32 = rgb(0xffffff);
pub const SURFACE: Color32 = rgb(0xfaf9fc);
pub const CANVAS_BG: Color32 = rgb(0xf8f7fb);
pub const BORDER: Color32 = rgb(0xe7e4ed);
pub const NODE_BORDER: Color32 = rgb(0xe2deeb);
pub const LABEL_BORDER: Color32 = rgb(0xddd4f7);
pub const GRID_DOT: Color32 = rgb(0xddd8e8);

// Text
pub const INK: Color32 = rgb(0x211f2b);
pub const MUTED: Color32 = rgb(0x625d72);
pub const FAINT: Color32 = rgb(0xaea7bc);
pub const DOT_SEP: Color32 = rgb(0x767083);

// Brand
pub const PRIMARY: Color32 = rgb(0x5939ca);
pub const PRIMARY_SOFT: Color32 = rgb(0xf0ebff);
pub const PRIMARY_HINT: Color32 = rgb(0xf6f3ff);
pub const SELECTED: Color32 = rgb(0x7957e4);

// Status
pub const SUCCESS: Color32 = rgb(0x16815c);
pub const DANGER: Color32 = rgb(0xc2392f);

// Node category tiles (background, glyph)
pub const TILE_GREEN: Color32 = rgb(0xe6f6ef);
pub const GLYPH_GREEN: Color32 = rgb(0x1a8a62);
pub const TILE_AMBER: Color32 = rgb(0xfff2d9);
pub const GLYPH_AMBER: Color32 = rgb(0xc27a0e);
pub const TILE_PURPLE: Color32 = PRIMARY_SOFT;
pub const GLYPH_PURPLE: Color32 = PRIMARY;
pub const TILE_BLUE: Color32 = rgb(0xe8f3fb);
pub const GLYPH_BLUE: Color32 = rgb(0x2b73b0);

// Edges
pub const EDGE: Color32 = rgb(0x8f89a6);
pub const EDGE_COND: Color32 = SELECTED;

pub const SHADOW: Color32 = Color32::from_rgba_premultiplied(2, 1, 4, 20);

pub fn cr(r: f32) -> CornerRadius {
    CornerRadius::same(r.round().clamp(0.0, 255.0) as u8)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum W {
    Regular,
    Medium,
    Semi,
    Bold,
}

fn font(size: f32, mono: bool) -> FontId {
    if mono {
        FontId::monospace(size)
    } else {
        FontId::proportional(size)
    }
}

/// Draw a single line of text. The bundled egui fonts have one weight, so heavier
/// weights are approximated by overdrawing with a sub-pixel offset.
#[allow(clippy::too_many_arguments)]
pub fn text(
    p: &Painter,
    pos: Pos2,
    anchor: Align2,
    s: &str,
    size: f32,
    w: W,
    mono: bool,
    color: Color32,
) -> Rect {
    if size < 3.0 || s.is_empty() {
        return Rect::from_min_size(pos, vec2(0.0, 0.0));
    }
    let g = p.layout_no_wrap(s.to_string(), font(size, mono), color);
    let rect = anchor.anchor_size(pos, g.size());
    p.galley(rect.min, g.clone(), color);
    let extras: &[f32] = match w {
        W::Semi => &[0.3],
        W::Bold => &[0.35, 0.7],
        _ => &[],
    };
    for dx in extras {
        p.galley(rect.min + vec2(*dx * size / 12.0, 0.0), g.clone(), color);
    }
    rect
}

/// Text with letter-spacing (used for the small UPPERCASE section labels).
#[allow(clippy::too_many_arguments)]
pub fn text_tracked(
    p: &Painter,
    pos: Pos2,
    s: &str,
    size: f32,
    w: W,
    mono: bool,
    tracking: f32,
    color: Color32,
) {
    let mut x = pos.x;
    for ch in s.chars() {
        let mut buf = [0u8; 4];
        let t = ch.encode_utf8(&mut buf);
        let r = text(p, pos2(x, pos.y), Align2::LEFT_CENTER, t, size, w, mono, color);
        x += r.width() + tracking;
    }
}

pub fn measure(p: &Painter, s: &str, size: f32, mono: bool) -> f32 {
    p.layout_no_wrap(s.to_string(), font(size, mono), Color32::WHITE)
        .size()
        .x
}
