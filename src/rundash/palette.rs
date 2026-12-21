//! Colours of the Run viewer. They come from a `Palette`, never from constants, so the tab renders in a dark or a
//! light variant (it follows the system until the app gets its own appearance setting, see `Palette::of`).
//! The dark variant follows the Figma design for the viewer; the light one reuses Relay's own colours.

use egui::Color32;

use crate::theme::{self, rgb};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    /// The page behind the cards.
    pub bg: Color32,
    pub card: Color32,
    /// An inset area inside a card (the note box, the chart plot).
    pub inset: Color32,
    pub border: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub faint: Color32,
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
            text: rgb(0xe9edf5),
            muted: rgb(0x93a0b6),
            faint: rgb(0x5d6a80),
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

    pub fn light() -> Palette {
        Palette {
            dark: false,
            bg: theme::CANVAS_BG,
            card: theme::WHITE,
            inset: theme::SURFACE,
            border: theme::BORDER,
            text: theme::INK,
            muted: theme::MUTED,
            faint: theme::FAINT,
            accent: theme::PRIMARY,
            accent_soft: theme::PRIMARY_SOFT,
            ok: theme::SUCCESS,
            ok_bg: theme::TILE_GREEN,
            ok_border: rgb(0xbfe5d3),
            bad: theme::DANGER,
            bad_bg: rgb(0xfdeceb),
            bad_border: rgb(0xf3c4c0),
            warn: theme::GLYPH_AMBER,
            warn_bg: theme::TILE_AMBER,
            warn_border: rgb(0xf0d49b),
            bars: rgb(0x2fa88a),
            series: [theme::GLYPH_BLUE, theme::PRIMARY, theme::GLYPH_AMBER, theme::GLYPH_GREEN, rgb(0xb0457a), rgb(0x2b8a8a)],
        }
    }

    /// The palette for the dark or the light appearance.
    pub fn new(dark: bool) -> Palette {
        if dark {
            Palette::dark()
        } else {
            Palette::light()
        }
    }

    pub fn series_at(&self, i: usize) -> Color32 {
        self.series[i % self.series.len()]
    }
}
