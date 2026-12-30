//! The fonts and the text rendering on Settings -> Appearance: choosing, trying out, and the way back.

use egui::{FontFamily, FontId, RichText, ScrollArea, TextEdit, Ui};

use crate::app::App;
use crate::fonts::{self, Family, FontChoice, SYSTEM};
use crate::theme::*;
use crate::ui_kit as kit;

/// Letters as they occur in Graphelier, to compare how wide two fonts are.
const SAMPLE: &str = "Support ticket triage: route_ticket Run workflow Drag blocks onto the canvas 0123456789";
/// A font this much wider than the bundled one gets a note: from about here on texts are cut off in narrow places.
const WIDE: f32 = 1.04;

/// What the page remembers while it is open.
#[derive(Default)]
pub struct FontPage {
    /// The list that is unfolded: of the interface font (`false`) or of the code font (`true`).
    open: Option<bool>,
    search: String,
    /// Why the chosen interface font and the chosen code font are not in use.
    problems: [Option<String>; 2],
}

impl App {
    /// Uses the chosen fonts when the choice changed; says so when one cannot be used. Call it in every frame.
    pub fn apply_fonts(&mut self, ctx: &egui::Context, now: f64) {
        let Some(problems) = fonts::apply(ctx, &self.config.fonts) else { return };
        self.settings_tab.fonts.problems = [None, None];
        for (code, why) in problems {
            let name = shown_name(if code { &self.config.fonts.code } else { &self.config.fonts.ui });
            self.show_toast(format!("Can't use the font “{name}”: {why}. Graphelier uses its own."), now);
            self.settings_tab.fonts.problems[usize::from(code)] = Some(why);
        }
    }

    pub(crate) fn fonts_section(&mut self, ui: &mut Ui, now: f64) {
        kit::section(ui, "Interface font");
        self.font_picker(ui, false, now);
        kit::hint(ui, "The font of menus, forms and blocks. System font is the one your computer uses itself.");
        kit::separator(ui);
        kit::section(ui, "Code font");
        self.font_picker(ui, true, now);
        kit::hint(ui, "The font of code, names of state keys and run details. Only fonts whose letters all have the same width are listed.");
        kit::separator(ui);

        kit::section(ui, "Text weight");
        ui.horizontal(|ui| {
            for choice in TextWeight::ALL {
                if kit::toggle_chip(ui, choice.label(), self.config.text_weight == choice) && self.config.text_weight != choice {
                    self.config.text_weight = choice;
                    self.save_config(now);
                }
            }
        });
        kit::hint(ui, "Stronger helps when letters look thin, Lighter when they look too bold, for example in dark.");
        kit::separator(ui);
        kit::section(ui, "Letter spacing");
        ui.horizontal(|ui| {
            for (label, crisp) in [("Even", false), ("Crisp", true)] {
                if kit::toggle_chip(ui, label, self.config.crisp_text == crisp) && self.config.crisp_text != crisp {
                    self.config.crisp_text = crisp;
                    self.save_config(now);
                }
            }
        });
        kit::hint(ui, "Crisp draws sharper letters with less even gaps. You see it on a standard display, hardly on a high-resolution one.");
        kit::separator(ui);

        kit::section(ui, "Preview");
        kit::card(ui, |ui| {
            ui.label(RichText::new("Route the ticket to the right agent").semi(ui).size(14.0).color(pal().ink));
            ui.label(RichText::new("Drag blocks onto the canvas, connect them and run the workflow. 0123456789").size(12.0).color(pal().ink));
            ui.label(RichText::new("A hint in small, muted letters: il1I O0 rn m").size(11.0).color(pal().muted));
            ui.label(RichText::new("def route_ticket(state): return state[\"urgent\"]  # il1I O0").monospace().size(11.5).color(pal().ink));
        });
        let standard = self.config.fonts == FontChoice::default() && self.config.text_weight == TextWeight::Standard && !self.config.crisp_text;
        if !standard {
            ui.add_space(6.0);
            // In the bundled font, so that it can be read whatever was chosen.
            let label = RichText::new("Reset fonts and text").family(bundled(ui, false)).size(12.0).color(pal().ink);
            if ui.add(egui::Button::new(label).fill(pal().panel).stroke(egui::Stroke::new(1.0, pal().border)).corner_radius(cr(6.0))).clicked() {
                self.config.fonts = FontChoice::default();
                self.config.text_weight = TextWeight::Standard;
                self.config.crisp_text = false;
                self.settings_tab.fonts.open = None;
                self.save_config(now);
            }
        }
    }

    fn font_picker(&mut self, ui: &mut Ui, code: bool, now: f64) {
        let chosen = if code { &self.config.fonts.code } else { &self.config.fonts.ui }.clone();
        let list = fonts::families(ui.ctx());
        let mut pick: Option<String> = None;
        let own = if code { "IBM Plex Mono" } else { "Inter" };
        ui.horizontal_wrapped(|ui| {
            if kit::toggle_chip(ui, own, chosen.is_empty()) {
                pick = Some(String::new());
            }
            if !code && kit::toggle_chip(ui, "System font", chosen == SYSTEM) {
                pick = Some(SYSTEM.into());
            }
            let other = !chosen.is_empty() && chosen != SYSTEM;
            let label = if other { format!("{chosen}…") } else { "Other font…".to_string() };
            if kit::toggle_chip(ui, &label, other) {
                let page = &mut self.settings_tab.fonts;
                page.open = if page.open == Some(code) { None } else { Some(code) };
                page.search.clear();
            }
        });
        if self.settings_tab.fonts.open == Some(code) {
            kit::card(ui, |ui| match list {
                None => kit::hint(ui, "Looking for the fonts of this computer…"),
                Some(all) => {
                    let search = &mut self.settings_tab.fonts.search;
                    ui.add(TextEdit::singleline(search).hint_text("Find a font").font(FontId::proportional(12.0)).text_color(pal().ink).desired_width(f32::INFINITY));
                    let found = matching(all, code, search);
                    if found.is_empty() {
                        kit::hint(ui, "No font with that name.");
                    }
                    ScrollArea::vertical().id_salt(("fonts", code)).max_height(180.0).auto_shrink([false, true]).show_rows(ui, 20.0, found.len(), |ui, rows| {
                        for font in &found[rows] {
                            if ui.selectable_label(font.name == chosen, RichText::new(&font.name).size(12.0)).clicked() {
                                pick = Some(font.name.clone());
                            }
                        }
                    });
                }
            });
        }
        if let Some(name) = pick.filter(|name| *name != chosen) {
            *(if code { &mut self.config.fonts.code } else { &mut self.config.fonts.ui }) = name;
            self.save_config(now);
            return;
        }
        if let Some(why) = &self.settings_tab.fonts.problems[usize::from(code)] {
            ui.label(RichText::new(format!("“{}” is not in use: {why}. Graphelier uses {own}.", shown_name(&chosen))).size(11.0).color(pal().danger));
        } else if !chosen.is_empty() {
            if wider(ui, code) > WIDE {
                ui.label(RichText::new("This font is wide: some texts may be cut off in narrow places.").size(11.0).color(pal().amber_text));
            }
            if list.is_some_and(|all| all.iter().any(|f| f.name == chosen && !f.weights)) {
                kit::hint(ui, "This font has few weights, so headings stand out less.");
            }
        }
    }
}

/// The name of a choice for a message.
fn shown_name(choice: &str) -> &str {
    if choice == SYSTEM {
        "System font"
    } else {
        choice
    }
}

/// The fonts for one of the lists whose name contains the words of `search`.
fn matching<'a>(all: &'a [Family], code: bool, search: &str) -> Vec<&'a Family> {
    let search = search.to_lowercase();
    all.iter().filter(|f| (!code || f.mono) && search.split_whitespace().all(|word| f.name.to_lowercase().contains(word))).collect()
}

/// The family of the bundled font. A context without Graphelier's fonts gets the regular one, as in `theme::family`.
fn bundled(ui: &Ui, code: bool) -> FontFamily {
    let own = FontFamily::Name(if code { BUILT_IN_MONO } else { BUILT_IN }.into());
    if ui.ctx().fonts(|f| f.definitions().families.contains_key(&own)) {
        own
    } else if code {
        FontFamily::Monospace
    } else {
        FontFamily::Proportional
    }
}

/// How wide the font in use is, against the bundled one.
fn wider(ui: &Ui, code: bool) -> f32 {
    let width = |family| ui.painter().layout_no_wrap(SAMPLE.into(), FontId::new(12.0, family), pal().ink).size().x;
    width(if code { FontFamily::Monospace } else { FontFamily::Proportional }) / width(bundled(ui, code)).max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lists_are_searched_by_word_and_code_shows_fixed_width_only() {
        let font = |name: &str, mono| Family { name: name.into(), mono, weights: true };
        let all = [font("Avenir Next", false), font("Menlo", true), font("Ubuntu Sans Mono", true)];
        let names = |code, search| matching(&all, code, search).iter().map(|f| f.name.as_str()).collect::<Vec<_>>();
        assert_eq!(names(false, ""), ["Avenir Next", "Menlo", "Ubuntu Sans Mono"]);
        assert_eq!(names(true, ""), ["Menlo", "Ubuntu Sans Mono"]);
        assert_eq!(names(false, "NEXT av"), ["Avenir Next"]);
        assert!(names(true, "avenir").is_empty());
    }
}
