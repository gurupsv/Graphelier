//! The fonts of this computer: which ones can be chosen (Settings -> Appearance), and loading the chosen ones.
//!
//! `fontique` finds them (eframe uses it already, for characters the bundled fonts lack). egui panics on a font file it
//! cannot read, so nothing reaches it unchecked: [`load`] tries a font on its own first, and one that fails is reported
//! and the bundled font stays. The bundled fonts always remain behind a chosen one, for the symbols it lacks.

use std::sync::{Arc, Mutex, MutexGuard, Once, OnceLock};

use egui::epaint::text::{Fonts, TextOptions, VariationCoords};
use egui::{Color32, Context, FontData, FontDefinitions, FontFamily, FontId};
use fontique::{Collection, CollectionOptions, FamilyInfo, FontStyle, FontWidth, GenericFamily};

/// The value of [`FontChoice::ui`] for the font the operating system uses itself.
pub const SYSTEM: &str = "system-ui";
/// The weights of [`crate::theme::W`]: regular, medium, semibold, bold.
const UI_WEIGHTS: [f32; 4] = [400.0, 500.0, 600.0, 700.0];
/// There is no bold monospace in Graphelier.
const CODE_WEIGHTS: [f32; 3] = [400.0, 500.0, 600.0];

/// The fonts the user chose, by family name; empty = the bundled one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FontChoice {
    pub ui: String,
    pub code: String,
}

/// A font family that can be chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Family {
    pub name: String,
    /// Every letter has the same width.
    pub mono: bool,
    /// It has at least three weights, so headings stand out as they should.
    pub weights: bool,
}

/// The faces of the chosen fonts, one per weight; empty = the bundled font.
#[derive(Default)]
pub struct Faces {
    pub ui: Vec<FontData>,
    pub code: Vec<FontData>,
}

/// Every font on this computer. The first call looks for them, which takes about a tenth of a second.
fn collection() -> MutexGuard<'static, Collection> {
    static FONTS: OnceLock<Mutex<Collection>> = OnceLock::new();
    let fonts = FONTS.get_or_init(|| Mutex::new(Collection::new(CollectionOptions { shared: false, system_fonts: true })));
    fonts.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn family(name: &str) -> Option<FamilyInfo> {
    let mut fonts = collection();
    if name != SYSTEM {
        return fonts.family_by_name(name);
    }
    [GenericFamily::SystemUi, GenericFamily::UiSansSerif, GenericFamily::SansSerif].into_iter().find_map(|kind| {
        let id = fonts.generic_families(kind).next()?;
        fonts.family(id)
    })
}

/// One face per weight of a family, or why it cannot be used.
pub fn load(name: &str, weights: &[f32]) -> Result<Vec<FontData>, String> {
    let info = family(name).ok_or("it is not installed")?;
    let faces = weights.iter().map(|weight| face(&info, *weight)).collect::<Option<Vec<_>>>().ok_or("its file could not be read")?;
    if faces.iter().all(usable) {
        Ok(faces)
    } else {
        Err("its file is damaged or of a kind Graphelier cannot draw".into())
    }
}

fn face(info: &FamilyInfo, weight: f32) -> Option<FontData> {
    let font = info.match_font(FontWidth::NORMAL, FontStyle::Normal, fontique::FontWeight::new(weight), false)?;
    let (bytes, _) = font.load(None)?.into_raw_parts();
    let mut data = FontData::from_blob(bytes, font.index());
    // A variable font holds a range of designs. `opsz` is the text size it is drawn for: Graphelier's text is small, and the
    // default of the macOS system font is one for headlines, with letters set too close.
    let small = font.axes().iter().find(|axis| axis.tag.to_be_bytes() == *b"opsz").map(|axis| (b"opsz", axis.min.max(12.0).min(axis.max)));
    let heavy = font.has_weight_axis().then_some((b"wght", weight));
    data.tweak.coords = VariationCoords::new(heavy.into_iter().chain(small));
    Some(data)
}

/// Whether egui can draw text in this face: lays out a line with nothing else installed, and survives.
fn usable(face: &FontData) -> bool {
    let mut only = FontDefinitions::empty();
    only.font_data.insert("trial".into(), Arc::new(face.clone()));
    only.families.insert(FontFamily::Proportional, vec!["trial".into()]);
    only.families.insert(FontFamily::Monospace, vec!["trial".into()]);
    let line = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut fonts = Fonts::new(TextOptions::default(), only);
        let size = fonts.with_pixels_per_point(1.0).layout_no_wrap("Graphelier 0123".into(), FontId::proportional(12.0), Color32::WHITE).size();
        size
    }));
    line.is_ok_and(|size| size.x > 20.0 && size.x < 400.0 && size.y > 6.0 && size.y < 40.0)
}

/// Where a context keeps the choice it was given.
fn key() -> egui::Id {
    egui::Id::unique("graphelier_fonts")
}

/// Whether [`apply`] was called for this context.
pub fn applied(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<FontChoice>(key())).is_some()
}

/// Makes egui use the chosen fonts, from the next frame on, when the choice changed. Returns what could not be used: whether
/// it is the code font, and why. That one stays the bundled font.
pub fn apply(ctx: &Context, choice: &FontChoice) -> Option<Vec<(bool, String)>> {
    if ctx.data(|d| d.get_temp::<FontChoice>(key())).as_ref() == Some(choice) {
        return None;
    }
    let mut problems = vec![];
    let mut get = |code: bool, name: &str, weights: &[f32]| {
        if name.is_empty() {
            return vec![];
        }
        load(name, weights).unwrap_or_else(|why| {
            problems.push((code, why));
            vec![]
        })
    };
    let faces = Faces { ui: get(false, &choice.ui, &UI_WEIGHTS), code: get(true, &choice.code, &CODE_WEIGHTS) };
    crate::theme::install_fonts(ctx, faces);
    ctx.data_mut(|d| d.insert_temp(key(), choice.clone()));
    Some(problems)
}

/// The families that can be chosen, by name. `None` while they are being looked for on a thread of their own; `ctx` is
/// repainted when they are there.
pub fn families(ctx: &Context) -> Option<&'static [Family]> {
    static LIST: OnceLock<Vec<Family>> = OnceLock::new();
    static START: Once = Once::new();
    if LIST.get().is_none() {
        let ctx = ctx.clone();
        START.call_once(|| {
            std::thread::spawn(move || {
                // A failed look ends as an empty list, not as one that never comes.
                let found = std::panic::catch_unwind(scan).unwrap_or_default();
                let _ = LIST.set(found);
                ctx.request_repaint();
            });
        });
    }
    LIST.get().map(Vec::as_slice)
}

fn scan() -> Vec<Family> {
    // The lock is not held while files are read: the window may want a font meanwhile.
    let names: Vec<String> = collection().family_names().filter(|n| !n.starts_with('.')).map(String::from).collect();
    let mut found: Vec<Family> = names.into_iter().filter_map(|name| describe(&name)).collect();
    found.sort_by_key(|f| f.name.to_lowercase());
    found.dedup_by(|a, b| a.name == b.name);
    found
}

/// `None` for a font without the letters Graphelier needs, such as one of symbols or of another script only.
fn describe(name: &str) -> Option<Family> {
    let info = family(name)?;
    let font = info.match_font(FontWidth::NORMAL, FontStyle::Normal, fontique::FontWeight::new(400.0), false)?;
    let blob = font.load(None)?;
    let bytes = blob.as_ref();
    let letters = font.charmap_index().charmap(bytes)?;
    let glyph = |c: char| letters.map(c).filter(|id| *id != 0);
    if !(' '..='~').all(|c| glyph(c).is_some()) || is_symbols(bytes, font.index()) {
        return None;
    }
    let width = |c: char| advance(bytes, font.index(), glyph(c)?);
    let narrow = width('i')?;
    let mono = narrow > 0 && ['M', '0', '.', 'W', '_'].into_iter().all(|c| width(c) == Some(narrow));
    let mut weights: Vec<u32> = info.fonts().iter().map(|f| f.weight().value() as u32).collect();
    weights.sort_unstable();
    weights.dedup();
    Some(Family { name: name.to_string(), mono, weights: weights.len() >= 3 || info.fonts().iter().any(|f| f.has_weight_axis()) })
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(bytes.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_be_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize)
}

/// A table of an OpenType file, or of one font of a collection (`.ttc`).
fn table<'a>(bytes: &'a [u8], index: u32, tag: &[u8; 4]) -> Option<&'a [u8]> {
    let start = if bytes.starts_with(b"ttcf") { u32_at(bytes, 12 + 4 * index as usize)? } else { 0 };
    let count = u16_at(bytes, start.checked_add(4)?)? as usize;
    let record = (0..count).map(|i| start + 12 + 16 * i).find(|at| bytes.get(*at..*at + 4) == Some(tag))?;
    let (from, len) = (u32_at(bytes, record + 8)?, u32_at(bytes, record + 12)?);
    bytes.get(from..from.checked_add(len)?)
}

/// How far a glyph moves the pen, in font units (`hmtx`; the last width also counts for the glyphs after it).
fn advance(bytes: &[u8], index: u32, glyph: u32) -> Option<u16> {
    let widths = u16_at(table(bytes, index, b"hhea")?, 34)? as usize;
    u16_at(table(bytes, index, b"hmtx")?, 4 * (glyph as usize).min(widths.checked_sub(1)?))
}

/// Pictures in the places of letters, by what the font says about itself (PANOSE family 5 in `OS/2`).
fn is_symbols(bytes: &[u8], index: u32) -> bool {
    table(bytes, index, b"OS/2").and_then(|t| t.get(32)) == Some(&5)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLEX: &[u8] = include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf");
    const INTER: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");

    #[test]
    fn a_font_that_would_crash_egui_is_refused() {
        assert!(usable(&FontData::from_static(INTER)));
        assert!(!usable(&FontData::from_static(b"not a font")));
        assert!(!usable(&FontData::from_static(b"")));
        assert!(!usable(&FontData::from_static(&INTER[..2000])), "cut off");
    }

    #[test]
    fn tables_are_read_and_a_damaged_file_is_no_panic() {
        assert!(table(PLEX, 0, b"hmtx").is_some() && table(PLEX, 0, b"nope").is_none());
        let units = advance(PLEX, 0, 40).expect("a width");
        assert_eq!(advance(PLEX, 0, 41), Some(units), "every glyph is as wide as the next");
        for bytes in [&b""[..], b"ttcf", b"ttcf\0\0\0\0\0\0\0\x01\xff\xff\xff\xff", &PLEX[..40]] {
            assert_eq!(advance(bytes, 0, 1), None);
            assert_eq!(advance(bytes, u32::MAX, 1), None);
            assert!(!is_symbols(bytes, 0));
        }
    }

    #[test]
    fn a_missing_font_is_reported_once_and_the_bundled_one_stays() {
        let ctx = Context::default();
        let choice = FontChoice { ui: "No Such Font 123".into(), code: String::new() };
        assert_eq!(apply(&ctx, &choice), Some(vec![(false, "it is not installed".to_string())]));
        assert_eq!(apply(&ctx, &choice), None, "not looked for in every frame");
        ctx.run_ui(Default::default(), |_| {}).textures_delta.clear();
        assert_eq!(ctx.fonts(|f| f.definitions().families[&FontFamily::Proportional][0].clone()), "inter");
    }

    /// What is installed differs, so this checks what must hold for any list; a computer without fonts has an empty one.
    #[test]
    fn listed_fonts_can_be_used() {
        let list = scan();
        assert!(list.iter().all(|f| !f.name.starts_with('.')));
        for font in list.iter().filter(|f| f.mono).take(3).chain(list.iter().filter(|f| !f.mono).take(3)) {
            assert!(load(&font.name, &UI_WEIGHTS).is_ok(), "{font:?}");
        }
        if cfg!(target_os = "macos") {
            assert!(list.iter().any(|f| f.name == "Menlo" && f.mono) && list.iter().any(|f| f.name == "Helvetica Neue" && !f.mono));
            assert!(load(SYSTEM, &UI_WEIGHTS).is_ok());
        }
    }
}
