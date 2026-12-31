//! Colours of the Run viewer. They come from a `Palette`, never from `theme::pal()`, so the tab has a dark and a light
//! variant of its own (which one follows Graphelier's appearance and tint settings).
//! The dark variant follows the Figma design for the viewer; the light one, and the dark one of every tint but Violet,
//! reuse Graphelier's own colours.

use egui::Color32;

use crate::theme::{self, rgb, Tint};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    /// The page behind the cards.
    pub bg: Color32,
    pub card: Color32,
    /// An inset area inside a card (the note box, the chart plot).
    pub inset: Color32,
    pub border: Color32,
    /// The outline of a field to type or choose in.
    pub field_border: Color32,
    pub text: Color32,
    pub muted: Color32,
    /// Decoration only, never text.
    pub faint: Color32,
    /// Lines that carry meaning (the arrows between passes): at least 3:1 on a card.
    pub line: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub ok: Color32,
    pub ok_bg: Color32,
    pub ok_border: Color32,
    pub bad: Color32,
    pub bad_bg: Color32,
    pub bad_border: Color32,
    pub warn: Color32,
    pub warn_bg: Color32,
    pub warn_border: Color32,
    /// The cache-hit bars.
    pub bars: Color32,
    /// One colour per agent, in the order they first run.
    pub series: [Color32; 6],
}

impl Palette {
    pub fn dark() -> Palette {
        Palette {
            dark: true,
            bg: rgb(0x0a0e17),
            card: rgb(0x111826),
            inset: rgb(0x0c121d),
            border: rgb(0x1f2a3b),
            field_border: rgb(0x5a6679),
            text: rgb(0xe9edf5),
            muted: rgb(0x93a0b6),
            faint: rgb(0x5d6a80),
            line: rgb(0x5d6a80),
            accent: rgb(0x9db4ff),
            accent_soft: rgb(0x1a2540),
            ok: rgb(0x5fd6a8),
            ok_bg: rgb(0x10261d),
            ok_border: rgb(0x1f4733),
            bad: rgb(0xff8078),
            bad_bg: rgb(0x2a1416),
            bad_border: rgb(0x5a2a2c),
            warn: rgb(0xe9c46a),
            warn_bg: rgb(0x2a2410),
            warn_border: rgb(0x544a22),
            bars: rgb(0x52c9a5),
            series: [rgb(0x5fd0d6), rgb(0x7aa2ff), rgb(0xb59cff), rgb(0xc9a8ff), rgb(0xf2c75c), rgb(0xff9ec4)],
        }
    }

    /// The page of a tint other than Violet: its own surfaces, text and accent around the status colours of [`Palette::dark`].
    fn dark_tinted(c: &theme::Colors) -> Palette {
        Palette { bg: c.canvas, card: c.panel, inset: c.canvas, border: c.border, field_border: c.field_border, text: c.ink, muted: c.muted, faint: c.faint, line: c.edge, accent: c.primary, accent_soft: c.primary_soft, bad: c.danger, warn: c.amber_text, ..Palette::dark() }
    }

    fn light(c: &theme::Colors) -> Palette {
        Palette {
            dark: false,
            bg: c.canvas,
            card: c.panel,
            inset: c.surface,
            border: c.border,
            field_border: c.field_border,
            text: c.ink,
            muted: c.muted,
            faint: c.faint,
            line: c.edge,
            accent: c.primary,
            accent_soft: c.primary_soft,
            ok: c.success,
            ok_bg: c.tile_green,
            ok_border: rgb(0xbfe5d3),
            bad: c.danger,
            bad_bg: rgb(0xfdeceb),
            bad_border: rgb(0xf3c4c0),
            warn: c.glyph_amber,
            warn_bg: c.tile_amber,
            warn_border: rgb(0xf0d49b),
            bars: rgb(0x2fa88a),
            // The same in every tint: an accent that changes could come too close to another agent's colour.
            series: [theme::LIGHT.glyph_blue, theme::LIGHT.primary, theme::LIGHT.glyph_amber, theme::LIGHT.glyph_green, rgb(0xb0457a), rgb(0x2b8a8a)],
        }
    }

    /// The palette for the dark or the light appearance in a tint.
    pub fn new(dark: bool, tint: Tint) -> Palette {
        match (dark, tint) {
            (true, Tint::Violet) => Palette::dark(),
            (true, _) => Palette::dark_tinted(tint.colors(true)),
            (false, _) => Palette::light(tint.colors(false)),
        }
    }

    pub fn series_at(&self, i: usize) -> Color32 {
        self.series[i % self.series.len()]
    }
}
