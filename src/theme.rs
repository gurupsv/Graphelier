//! Design tokens taken from the Figma frame "Graphelier · Agentic Workflow IDE" (node 2:2),
//! plus small text-drawing helpers.

use std::cell::Cell;

use egui::{pos2, vec2, Align2, Color32, Context, CornerRadius, FontFamily, FontId, Painter, Pos2, Rect, RichText, Stroke, SystemTheme, Theme, ThemePreference, Ui, ViewportCommand, Visuals};

pub const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// The colours of one appearance. Draw with [`pal()`]; never keep a colour from it across frames.
pub struct Colors {
    // Surfaces & borders
    /// Bars, side panels, cards and form fields.
    pub panel: Color32,
    /// A slightly set-apart area on a panel.
    pub surface: Color32,
    pub canvas: Color32,
    pub border: Color32,
    /// Lines between major sections and panels; stronger than `border`, which outlines boxes and fields.
    pub divider: Color32,
    pub node_border: Color32,
    pub label_border: Color32,
    pub grid_dot: Color32,
    // Text
    pub ink: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub dot_sep: Color32,
    // Brand. `primary` is for text, icons and lines; fill with `accent_fill` under [`ON_ACCENT`] text.
    pub primary: Color32,
    pub primary_soft: Color32,
    pub primary_hint: Color32,
    pub selected: Color32,
    pub accent_fill: Color32,
    pub accent_hover: Color32,
    // Status. `danger` is for text, icons and lines; fill with `danger_fill` under [`ON_ACCENT`] text.
    pub success: Color32,
    pub success_ring: Color32,
    pub danger: Color32,
    pub danger_soft: Color32,
    pub danger_border: Color32,
    pub danger_fill: Color32,
    pub danger_hover: Color32,
    // Node category tiles (background, glyph); purple is `primary_soft` / `primary`.
    pub tile_green: Color32,
    pub glyph_green: Color32,
    pub tile_amber: Color32,
    pub glyph_amber: Color32,
    pub tile_blue: Color32,
    pub glyph_blue: Color32,
    // Tags in the run log: text that stays readable (>= 4.5:1) on the soft backgrounds.
    pub amber_text: Color32,
    pub blue_text: Color32,
    pub grey_tag: Color32,
    // Canvas
    /// Plain edges; conditional ones are `selected`.
    pub edge: Color32,
    pub minimap_node: Color32,
    // Toast (inverted against the window).
    pub toast_bg: Color32,
    pub toast_text: Color32,
    pub shadow: Color32,
}

pub static LIGHT: Colors = Colors {
    panel: rgb(0xffffff),
    surface: rgb(0xfaf9fc),
    canvas: rgb(0xf8f7fb),
    border: rgb(0xe7e4ed),
    divider: rgb(0xcbc6d6),
    node_border: rgb(0xe2deeb),
    label_border: rgb(0xddd4f7),
    grid_dot: rgb(0xddd8e8),
    ink: rgb(0x211f2b),
    muted: rgb(0x625d72),
    faint: rgb(0xaea7bc),
    dot_sep: rgb(0x767083),
    primary: rgb(0x5939ca),
    primary_soft: rgb(0xf0ebff),
    primary_hint: rgb(0xf6f3ff),
    selected: rgb(0x7957e4),
    accent_fill: rgb(0x5939ca),
    accent_hover: rgb(0x4d2fb5),
    success: rgb(0x16815c),
    success_ring: rgb(0xd5efe4),
    danger: rgb(0xc2392f),
    danger_soft: rgb(0xfdf0ee),
    danger_border: rgb(0xf3c9c4),
    danger_fill: rgb(0xc2392f),
    danger_hover: rgb(0xb42318),
    tile_green: rgb(0xe6f6ef),
    glyph_green: rgb(0x1a8a62),
    tile_amber: rgb(0xfff2d9),
    glyph_amber: rgb(0xc27a0e),
    tile_blue: rgb(0xe8f3fb),
    glyph_blue: rgb(0x2b73b0),
    amber_text: rgb(0x8a5200),
    blue_text: rgb(0x1f5f94),
    grey_tag: rgb(0xefedf4),
    edge: rgb(0x8f89a6),
    minimap_node: rgb(0xcfc4f4),
    toast_bg: rgb(0x211f2b),
    toast_text: rgb(0xffffff),
    shadow: Color32::from_rgba_premultiplied(2, 1, 4, 20),
};

pub static DARK: Colors = Colors {
    panel: rgb(0x1c1a24),
    surface: rgb(0x23212d),
    canvas: rgb(0x131218),
    border: rgb(0x343140),
    divider: rgb(0x4d4960),
    node_border: rgb(0x3f3b4c),
    label_border: rgb(0x4b3f7c),
    grid_dot: rgb(0x2f2c3a),
    ink: rgb(0xeceaf4),
    muted: rgb(0xaca7bd),
    faint: rgb(0x6f6a81),
    dot_sep: rgb(0x8b8699),
    primary: rgb(0xab96ff),
    primary_soft: rgb(0x2f2752),
    primary_hint: rgb(0x262040),
    selected: rgb(0x9274f7),
    accent_fill: rgb(0x6a4bd8),
    accent_hover: rgb(0x7a5ce6),
    success: rgb(0x4cc596),
    success_ring: rgb(0x1f4a39),
    danger: rgb(0xff7d73),
    danger_soft: rgb(0x3a1e1f),
    danger_border: rgb(0x6e3330),
    danger_fill: rgb(0xc2392f),
    danger_hover: rgb(0xd4483d),
    tile_green: rgb(0x17352b),
    glyph_green: rgb(0x4cc596),
    tile_amber: rgb(0x3a2d12),
    glyph_amber: rgb(0xe6a23c),
    tile_blue: rgb(0x182e42),
    glyph_blue: rgb(0x6cb2ea),
    amber_text: rgb(0xf0bd66),
    blue_text: rgb(0x8cc4f0),
    grey_tag: rgb(0x2d2b38),
    edge: rgb(0x716c88),
    minimap_node: rgb(0x55489a),
    toast_bg: rgb(0xeceaf4),
    toast_text: rgb(0x211f2b),
    shadow: Color32::from_rgba_premultiplied(0, 0, 0, 90),
};

/// Text and icons on `accent_fill` and `danger_fill`, the same in both appearances.
pub const ON_ACCENT: Color32 = rgb(0xffffff);
/// The pulsing dot of a running workflow, the same in light and dark.
pub const RUN_YELLOW: Color32 = rgb(0xeab308);

thread_local! {
    // Per thread, not global: only the UI thread draws, and tests run side by side.
    static IS_DARK: Cell<bool> = const { Cell::new(false) };
}

/// Whether the frame being drawn is dark.
pub fn is_dark() -> bool {
    IS_DARK.with(Cell::get)
}

/// The colours of the current appearance.
pub fn pal() -> &'static Colors {
    if is_dark() {
        &DARK
    } else {
        &LIGHT
    }
}

/// What the user chose (Settings -> General).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    /// Follow the operating system.
    #[default]
    Auto,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Appearance; 3] = [Appearance::Auto, Appearance::Light, Appearance::Dark];

    pub fn label(self) -> &'static str {
        match self {
            Appearance::Auto => "Auto",
            Appearance::Light => "Light",
            Appearance::Dark => "Dark",
        }
    }

    /// The word kept in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            Appearance::Auto => "auto",
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }

    pub fn from_key(s: &str) -> Appearance {
        Appearance::ALL.into_iter().find(|a| a.key() == s).unwrap_or_default()
    }

    fn preference(self) -> ThemePreference {
        match self {
            Appearance::Auto => ThemePreference::System,
            Appearance::Light => ThemePreference::Light,
            Appearance::Dark => ThemePreference::Dark,
        }
    }
}

/// How large the interface is drawn (Settings -> Appearance). It scales everything, not only the text: most of Graphelier
/// is painted at fixed positions, which larger text alone would run over.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextSize {
    Small,
    #[default]
    Medium,
    Large,
}

impl TextSize {
    pub const ALL: [TextSize; 3] = [TextSize::Small, TextSize::Medium, TextSize::Large];

    pub fn label(self) -> &'static str {
        match self {
            TextSize::Small => "Small",
            TextSize::Medium => "Medium",
            TextSize::Large => "Large",
        }
    }

    /// The word kept in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            TextSize::Small => "small",
            TextSize::Medium => "medium",
            TextSize::Large => "large",
        }
    }

    pub fn from_key(s: &str) -> TextSize {
        TextSize::ALL.into_iter().find(|a| a.key() == s).unwrap_or_default()
    }

    /// egui's zoom factor.
    pub fn zoom(self) -> f32 {
        match self {
            TextSize::Small => 0.9,
            TextSize::Medium => 1.0,
            TextSize::Large => 1.15,
        }
    }
}

/// Applies a size when the choice changes, from the next frame on. Not every frame, so that Cmd/Ctrl with + and -
/// still zooms until another size is picked.
pub fn apply_size(ctx: &Context, size: TextSize) {
    let key = egui::Id::unique("graphelier_text_size");
    if ctx.data(|d| d.get_temp::<TextSize>(key)).unwrap_or_default() != size {
        ctx.set_zoom_factor(size.zoom());
        ctx.data_mut(|d| d.insert_temp(key, size));
    }
}

/// egui's own widgets (fields, menus, tooltips, scroll bars) in Graphelier's colours.
fn visuals(c: &Colors, dark: bool) -> Visuals {
    let mut v = if dark { Visuals::dark() } else { Visuals::light() };
    v.override_text_color = None;
    v.selection.bg_fill = c.primary_soft;
    v.selection.stroke = Stroke::new(1.0, c.primary);
    v.extreme_bg_color = c.panel;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, c.border);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, c.label_border);
    if dark {
        v.panel_fill = c.panel;
        v.window_fill = c.panel;
        v.window_stroke = Stroke::new(1.0, c.border);
        v.faint_bg_color = c.surface;
        v.hyperlink_color = c.primary;
        v.warn_fg_color = c.glyph_amber;
        v.error_fg_color = c.danger;
    }
    v
}

/// Give egui both sets of visuals and the spacing Graphelier uses. Without a word from the system, Auto is light.
/// The bundled faces (`assets/fonts`, SIL Open Font License): name and file.
const FACES: [(&str, &[u8]); 7] = [
    ("inter", include_bytes!("../assets/fonts/Inter-Regular.ttf")),
    ("inter-medium", include_bytes!("../assets/fonts/Inter-Medium.ttf")),
    ("inter-semibold", include_bytes!("../assets/fonts/Inter-SemiBold.ttf")),
    ("inter-bold", include_bytes!("../assets/fonts/Inter-Bold.ttf")),
    ("plex", include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf")),
    ("plex-medium", include_bytes!("../assets/fonts/IBMPlexMono-Medium.ttf")),
    ("plex-semibold", include_bytes!("../assets/fonts/IBMPlexMono-SemiBold.ttf")),
];

/// The heavier faces, each a family of its own: family, face, whether it is monospace. There is no bold monospace;
/// [`W::Bold`] uses the semibold one.
const WEIGHTS: [(&str, &str, bool); 5] = [("medium", "inter-medium", false), ("semibold", "inter-semibold", false), ("bold", "inter-bold", false), ("mono-medium", "plex-medium", true), ("mono-semibold", "plex-semibold", true)];

/// Inter and IBM Plex Mono come first; egui's own fonts stay behind them for the symbols they lack. Ubuntu and the
/// monospace Hack also cover arrows, dots and the like (Hack is the last fallback of the proportional family too);
/// `ui_tests::every_symbol_in_the_code_has_a_glyph` checks that nothing is left out.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    for (name, bytes) in FACES {
        fonts.font_data.insert(name.into(), std::sync::Arc::new(egui::FontData::from_static(bytes)));
    }
    let proportional = fonts.families.entry(FontFamily::Proportional).or_default();
    proportional.insert(0, "inter".into());
    proportional.push("Hack".into());
    fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "plex".into());
    for (family, face, mono) in WEIGHTS {
        let mut list = fonts.families[&if mono { FontFamily::Monospace } else { FontFamily::Proportional }].clone();
        list[0] = face.into();
        fonts.families.insert(FontFamily::Name(family.into()), list);
    }
    ctx.set_fonts(fonts);
}

/// The family that draws weight `w`. Only call it during a frame. A context without Graphelier's fonts (a test that draws a
/// panel on its own) gets the regular family: egui panics on a family it does not know.
pub fn family(ctx: &Context, w: W, mono: bool) -> FontFamily {
    let base = if mono { FontFamily::Monospace } else { FontFamily::Proportional };
    let name = match (w, mono) {
        (W::Regular, _) => return base,
        (W::Medium, false) => "medium",
        (W::Semi, false) => "semibold",
        (W::Bold, false) => "bold",
        (W::Medium, true) => "mono-medium",
        (W::Semi | W::Bold, true) => "mono-semibold",
    };
    let heavy = FontFamily::Name(name.into());
    if ctx.fonts(|f| f.definitions().families.contains_key(&heavy)) {
        heavy
    } else {
        base
    }
}

/// Real weights for widget text. `RichText::strong` only changes the colour.
pub trait Weighted {
    fn medium(self, ui: &Ui) -> Self;
    fn semi(self, ui: &Ui) -> Self;
    fn semi_mono(self, ui: &Ui) -> Self;
}

impl Weighted for RichText {
    fn medium(self, ui: &Ui) -> Self {
        self.family(family(ui.ctx(), W::Medium, false))
    }

    fn semi(self, ui: &Ui) -> Self {
        self.family(family(ui.ctx(), W::Semi, false))
    }

    fn semi_mono(self, ui: &Ui) -> Self {
        self.family(family(ui.ctx(), W::Semi, true))
    }
}

/// The text size of egui's own widgets, the same as `ui_kit`'s fields and checkboxes.
const WIDGET_TEXT: f32 = 12.0;

fn install(ctx: &Context) {
    install_fonts(ctx);
    ctx.set_visuals_of(Theme::Light, visuals(&LIGHT, false));
    ctx.set_visuals_of(Theme::Dark, visuals(&DARK, true));
    ctx.all_styles_mut(|s| {
        s.spacing.item_spacing = vec2(8.0, 6.0);
        // menus, radio buttons, number boxes and empty fields name no size: the one of the text around them
        for style in [egui::TextStyle::Body, egui::TextStyle::Button] {
            s.text_styles.insert(style, FontId::proportional(WIDGET_TEXT));
        }
    });
    ctx.options_mut(|o| o.fallback_theme = Theme::Light);
}

/// Call at the start of every frame: resolves the choice (live for Auto) and makes [`pal()`] and `ui` follow it.
pub fn apply(ui: &mut Ui, choice: Appearance) {
    let ctx = ui.ctx().clone();
    let installed = egui::Id::unique("graphelier_theme_installed");
    if ctx.data(|d| d.get_temp::<bool>(installed)).is_none() {
        install(&ctx);
        ctx.data_mut(|d| d.insert_temp(installed, true));
    }
    // While a choice is forced on the window, the system says nothing about its own changes (macOS), so the theme egui
    // remembers may be old. Dressing the window in that one before letting go makes the system report any difference.
    let forced = ctx.options(|o| o.theme_preference) != ThemePreference::System;
    if let (true, Appearance::Auto, Some(old)) = (forced, choice, ctx.system_theme()) {
        ctx.send_viewport_cmd(ViewportCommand::SetTheme(if old == Theme::Dark { SystemTheme::Dark } else { SystemTheme::Light }));
    }
    ctx.set_theme(choice.preference());
    let dark = ctx.theme() == Theme::Dark;
    IS_DARK.with(|c| c.set(dark));
    // The root `ui` was made before the choice was applied.
    if ui.visuals().dark_mode != dark {
        ui.set_style(ctx.global_style());
        ctx.request_repaint();
    }
}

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

/// Draw a single line of text.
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
    let g = p.layout_no_wrap(s.to_string(), FontId::new(size, family(p.ctx(), w, mono)), color);
    let rect = anchor.anchor_size(pos, g.size());
    p.galley(rect.min, g, color);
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

/// The width of a line, taken at semibold, so that a box sized by it also fits the text when it is drawn heavier.
pub fn measure(p: &Painter, s: &str, size: f32, mono: bool) -> f32 {
    p.layout_no_wrap(s.to_string(), FontId::new(size, family(p.ctx(), W::Semi, mono)), Color32::WHITE)
        .size()
        .x
}
