//! Profiles (phase 2 of `docs/SETTINGS_WINDOW_DESIGN.md`): choosing the profile a tab runs with, and the
//! **Profiles page** of the Settings tab.
//!
//! The page shows one profile at a time. Each variable of the shared list has a state in that profile: its own
//! *Value*, *Same as Default* (a link), *From shell*, or *Not set* (the start state of a variable that was added
//! in Default: nothing is inherited by accident). A variable may also exist in one profile only. Default edits the
//! shared list (names, secret and required flags). Secret values are masked everywhere on this page; the
//! *Effective environment* card shows where each value of a run would come from.

use std::collections::HashSet;

use egui::{Color32, RichText, TextEdit, Ui};

use crate::app::App;
use crate::config::{self, Cell, Source, Start, DEFAULT_ID};
use crate::theme::*;
use crate::ui_kit as kit;

/// Variables that belong to one workflow, never to a profile.
pub const PROJECT_SPECIFIC: [&str; 2] = ["RELAY_PROJECT_DIR", "GRAPHLR_PROJECT_DIR"];

/// A delete that waits for a second click.
#[derive(Clone, Debug, PartialEq)]
pub enum Confirm {
    Variable(String),
    Own(String),
    Profile(String),
}

/// What the Profiles page remembers between frames (UI only, never saved).
#[derive(Default)]
pub struct ProfileUi {
    /// The profile shown (an id); empty or unknown: the one this tab runs with.
    pub sel: String,
    pub adding: bool,
    pub new_name: String,
    pub new_var: String,
    pub new_secret: bool,
    pub new_required: bool,
    pub new_own: String,
    pub new_own_secret: bool,
    /// `profile/variable` keys whose secret value is shown.
    pub shown: HashSet<String>,
    pub confirm: Option<Confirm>,
    /// A variable being renamed: (old name, text being typed).
    pub renaming: Option<(String, String)>,
}

/// `●●●●` for a secret, the value itself otherwise.
fn masked(value: &str, secret: bool) -> String {
    if !secret {
        value.to_string()
    } else if value.is_empty() {
        "(empty)".to_string()
    } else {
        "••••••••".to_string()
    }
}

fn shell_value(name: &str) -> Option<String> {
    crate::brand::shell(name)
}

impl App {
    /// Make `id` the profile this tab runs with and the one new tabs start with. Mock / Live and the Responses API
    /// of the tab follow the profile (unless a run is going).
    pub fn select_profile(&mut self, id: &str, now: f64) {
        if self.config.profile(id).is_none() {
            return;
        }
        self.profile = id.to_string();
        self.config.active = id.to_string();
        if !self.run.active() {
            self.run.mock = self.config.mode_of(id);
            self.run.responses_api = self.config.responses_api_of(id);
        }
        self.save_config(now);
    }

    /// The profile the page shows.
    fn shown_profile(&self) -> String {
        let s = &self.settings_tab.prof.sel;
        if self.config.profile(s).is_some() {
            s.clone()
        } else {
            self.profile_id()
        }
    }

    pub fn profiles_page(&mut self, ui: &mut Ui, now: f64) {
        let sel = self.shown_profile();
        self.settings_tab.prof.sel = sel.clone();
        let mut changed = false;

        // The profiles
        kit::section(ui, "Profiles");
        let list: Vec<(String, String, usize)> = self.config.profiles.iter().map(|p| (p.id.clone(), p.name.clone(), self.config.gaps(&p.id).len())).collect();
        ui.horizontal_wrapped(|ui| {
            for (id, name, gaps) in &list {
                let label = if *gaps > 0 { format!("{name} · {gaps} not set") } else { name.clone() };
                if kit::toggle_chip(ui, &label, *id == sel) {
                    self.settings_tab.prof.sel = id.clone();
                    self.settings_tab.prof.confirm = None;
                    self.settings_tab.prof.renaming = None;
                }
            }
            if kit::toggle_chip(ui, "+ New profile", self.settings_tab.prof.adding) {
                self.settings_tab.prof.adding = !self.settings_tab.prof.adding;
            }
        });
        kit::hint(ui, "A profile is the set of values a local run gets: keys, model names, Mock or Live, a Python. The profile a tab runs with is chosen next to Mock | Live. A workflow's own values always win over the profile.");
        if self.config.from_v1 {
            let project_vars: Vec<String> = PROJECT_SPECIFIC.iter().filter(|n| self.config.def(n).is_some()).map(|n| n.to_string()).collect();
            kit::card(ui, |ui| {
                ui.label(RichText::new("Your earlier global variables are Default's values now.").size(12.0).strong().semi(ui).color(pal().ink));
                kit::hint(ui, "Every other profile starts with all variables Not set, so nothing is inherited by accident: give each one a value, link it to Default, or use Fill from Default.");
                for n in &project_vars {
                    ui.add_space(4.0);
                    ui.label(RichText::new(format!("{n} belongs to a single workflow: in a profile it would apply to every workflow.")).size(11.5).color(pal().danger));
                    ui.horizontal(|ui| {
                        if kit::button(ui, "Move to the open workflow", false, false) {
                            self.move_to_workflow(n, now);
                            changed = true;
                        }
                        if kit::button(ui, "Remove from Default", false, true) {
                            self.config.remove_def(n);
                            changed = true;
                        }
                    });
                }
                ui.add_space(4.0);
                if kit::button(ui, "Got it", true, false) {
                    self.config.from_v1 = false;
                    changed = true;
                }
            });
        }
        if self.settings_tab.prof.adding {
            let sel_name = self.config.profile(&sel).map(|p| p.name.clone()).unwrap_or_default();
            kit::card(ui, |ui| {
                kit::field(ui, "Name of the new profile", &mut self.settings_tab.prof.new_name, false);
                ui.horizontal(|ui| {
                    let name = self.settings_tab.prof.new_name.trim().to_string();
                    let ok = !name.is_empty();
                    ui.add_enabled_ui(ok, |ui| {
                        if kit::button(ui, "Blank profile", true, false) {
                            let id = self.config.add_profile(&name, Start::Blank);
                            self.settings_tab.prof.sel = id;
                            changed = true;
                        }
                        if kit::button(ui, &format!("Copy of {sel_name}"), false, false) {
                            let id = self.config.add_profile(&name, Start::CopyOf(&sel));
                            self.settings_tab.prof.sel = id;
                            changed = true;
                        }
                    });
                    if kit::button(ui, "Cancel", false, false) {
                        self.settings_tab.prof.adding = false;
                    }
                });
                kit::hint(ui, "Blank: every variable starts Not set, so nothing is inherited by accident. Copy: a snapshot of the settings and values of the profile on show (later changes do not follow).");
            });
            if changed {
                self.settings_tab.prof.adding = false;
                self.settings_tab.prof.new_name.clear();
            }
        }
        let sel = self.shown_profile();
        let is_default = sel == DEFAULT_ID;
        let Some(prof) = self.config.profile(&sel).cloned() else { return };

        kit::separator(ui);
        ui.horizontal(|ui| {
            ui.label(RichText::new(&prof.name).size(15.0).strong().semi(ui).color(pal().ink));
            if self.profile_id() == sel {
                kit::chip(ui, "this tab", pal().primary, pal().primary_soft);
            } else if kit::small_button(ui, "Use in this tab", "Run the open workflow with this profile") {
                self.select_profile(&sel, now);
            }
            if !is_default && kit::small_button(ui, "Rename", "") {
                self.settings_tab.prof.renaming = Some((String::new(), prof.name.clone()));
            }
        });
        if let Some((old, buf)) = self.settings_tab.prof.renaming.clone() {
            if old.is_empty() && !is_default {
                let mut text = buf;
                ui.horizontal(|ui| {
                    let field = ui.add(TextEdit::singleline(&mut text).desired_width(220.0));
                    crate::ui_kit::name(&field, "New name of the profile");
                    let edited = field.changed();
                    if edited {
                        self.settings_tab.prof.renaming = Some((String::new(), text.clone()));
                    }
                    if kit::button(ui, "Apply", true, false) && !text.trim().is_empty() {
                        self.config.rename_profile(&sel, &text);
                        self.settings_tab.prof.renaming = None;
                        changed = true;
                    }
                    if kit::button(ui, "Cancel", false, false) {
                        self.settings_tab.prof.renaming = None;
                    }
                });
            }
        }

        // What the profile sets
        kit::section(ui, "Runs with");
        let none_label = |what: &str| format!("As Default{what}");
        ui.horizontal_wrapped(|ui| {
            kit::label(ui, "Model");
            let own = prof.mock;
            if !is_default && kit::toggle_chip(ui, &none_label(&format!(" ({})", if self.config.mode_of(DEFAULT_ID) { "Mock" } else { "Live" })), own.is_none()) {
                self.set_profile_setting(&sel, |p| p.mock = None);
                changed = true;
            }
            let shown = if is_default { Some(self.config.mode_of(DEFAULT_ID)) } else { own };
            if kit::toggle_chip(ui, "Mock", shown == Some(true)) {
                self.set_profile_setting(&sel, |p| p.mock = Some(true));
                changed = true;
            }
            if kit::toggle_chip(ui, "Live", shown == Some(false)) {
                self.set_profile_setting(&sel, |p| p.mock = Some(false));
                changed = true;
            }
        });
        ui.horizontal_wrapped(|ui| {
            kit::label(ui, "OpenAI Responses API");
            let own = prof.responses_api;
            if !is_default && kit::toggle_chip(ui, &none_label(""), own.is_none()) {
                self.set_profile_setting(&sel, |p| p.responses_api = None);
                changed = true;
            }
            let shown = if is_default { Some(self.config.responses_api_of(DEFAULT_ID)) } else { own };
            if kit::toggle_chip(ui, "On", shown == Some(true)) {
                self.set_profile_setting(&sel, |p| p.responses_api = Some(true));
                changed = true;
            }
            if kit::toggle_chip(ui, "Off", shown == Some(false)) {
                self.set_profile_setting(&sel, |p| p.responses_api = Some(false));
                changed = true;
            }
        });
        ui.horizontal_wrapped(|ui| {
            kit::label(ui, "Python");
            let own = prof.interpreter.clone();
            if !is_default && kit::toggle_chip(ui, &none_label(""), own.is_none()) {
                self.set_profile_setting(&sel, |p| p.interpreter = None);
                changed = true;
            }
            let shown = if is_default { Some(self.config.interpreter_of(DEFAULT_ID)) } else { own };
            if kit::toggle_chip(ui, "Auto", shown.as_deref() == Some("auto") || (is_default && shown.is_none())) {
                self.set_profile_setting(&sel, |p| p.interpreter = Some("auto".to_string()));
                changed = true;
            }
            for i in self.config.interpreters.clone() {
                if kit::toggle_chip(ui, &i.label, shown.as_deref() == Some(i.id.as_str())) {
                    let id = i.id.clone();
                    self.set_profile_setting(&sel, move |p| p.interpreter = Some(id));
                    changed = true;
                }
            }
        });
        kit::hint(ui, "Mock | Live next to the Run button saves into the profile the tab runs with. Python interpreters are listed on the Python page.");

        // The confirmation of a delete
        if let Some(c) = self.settings_tab.prof.confirm.clone() {
            kit::card(ui, |ui| {
                let (msg, ok) = match &c {
                    Confirm::Variable(n) => (format!("Remove {n} from every profile? Values: {}.", self.config.holders(n).join(", ")), "Yes, remove it"),
                    Confirm::Own(n) => (format!("Remove {n} from this profile?"), "Yes, remove it"),
                    Confirm::Profile(id) => (format!("Delete the profile “{}” with all its values?", self.config.profile(id).map_or("", |p| p.name.as_str())), "Yes, delete it"),
                };
                ui.label(RichText::new(msg).size(12.0).color(pal().danger));
                ui.horizontal(|ui| {
                    if kit::button(ui, ok, true, true) {
                        match &c {
                            Confirm::Variable(n) => self.config.remove_def(n),
                            Confirm::Own(n) => self.config.remove_own(&sel, n),
                            Confirm::Profile(id) => {
                                self.config.remove_profile(id);
                                self.settings_tab.prof.sel = DEFAULT_ID.to_string();
                                if self.profile == *id {
                                    self.profile = self.config.active.clone();
                                }
                            }
                        }
                        self.settings_tab.prof.confirm = None;
                        changed = true;
                    }
                    if kit::button(ui, "Cancel", false, false) {
                        self.settings_tab.prof.confirm = None;
                    }
                });
            });
        }

        // The variables
        kit::section(ui, "Variables");
        let defs = self.config.defs.clone();
        if defs.is_empty() && prof.own.is_empty() {
            kit::hint(ui, if is_default { "No variables yet. Add the keys and settings your workflows read from the environment." } else { "Default has no variables yet." });
        }
        for d in &defs {
            changed |= self.variable_row(ui, &sel, &d.name, d.secret, Some(d.required), &d.description, now);
        }
        if !prof.own.is_empty() {
            kit::section(ui, "Only in this profile");
            for o in prof.own.clone() {
                changed |= self.variable_row(ui, &sel, &o.name, o.secret, None, &o.description, now);
            }
        }

        // Adding
        ui.add_space(6.0);
        if is_default {
            kit::label(ui, "Add a variable (every profile gets it, Not set)");
            ui.horizontal_wrapped(|ui| {
                ui.add(TextEdit::singleline(&mut self.settings_tab.prof.new_var).font(egui::FontId::monospace(11.5)).hint_text("NAME").desired_width(200.0));
                ui.checkbox(&mut self.settings_tab.prof.new_secret, RichText::new("secret").size(11.0).color(pal().muted));
                ui.checkbox(&mut self.settings_tab.prof.new_required, RichText::new("required").size(11.0).color(pal().muted));
                if kit::button(ui, "Add", true, false) {
                    let (n, s, r) = (self.settings_tab.prof.new_var.clone(), self.settings_tab.prof.new_secret, self.settings_tab.prof.new_required);
                    match self.config.add_def(&n, s || crate::scrub::secret_name(n.trim()), r, "") {
                        Ok(()) => {
                            self.settings_tab.prof.new_var.clear();
                            changed = true;
                        }
                        Err(e) => self.show_toast(e, now),
                    }
                }
                egui::ComboBox::from_id_salt("profile_presets").selected_text("+ Common variables…").show_ui(ui, |ui| {
                    for (label, names) in crate::env::PRESETS {
                        if ui.selectable_label(false, label).clicked() {
                            for (name, secret) in names {
                                if !self.config.defs.iter().any(|d| crate::brand::same_var(&d.name, name)) {
                                    let _ = self.config.add_def(name, *secret, true, "");
                                }
                            }
                            changed = true;
                        }
                    }
                });
            });
        } else {
            kit::label(ui, "Add a variable that exists in this profile only");
            ui.horizontal_wrapped(|ui| {
                ui.add(TextEdit::singleline(&mut self.settings_tab.prof.new_own).font(egui::FontId::monospace(11.5)).hint_text("NAME").desired_width(200.0));
                ui.checkbox(&mut self.settings_tab.prof.new_own_secret, RichText::new("secret").size(11.0).color(pal().muted));
                if kit::button(ui, "Add", true, false) {
                    let (n, s) = (self.settings_tab.prof.new_own.clone(), self.settings_tab.prof.new_own_secret);
                    match self.config.add_own(&sel, &n, s || crate::scrub::secret_name(n.trim())) {
                        Ok(()) => {
                            self.settings_tab.prof.new_own.clear();
                            changed = true;
                        }
                        Err(e) => self.show_toast(e, now),
                    }
                }
            });
            kit::hint(ui, "A variable every profile should have is added in Default. Share with all profiles on a variable moves it there.");
        }

        // Actions
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if !is_default && kit::button(ui, "Fill from Default", false, false) {
                let skipped = self.config.fill_from_default(&sel);
                changed = true;
                if skipped.is_empty() {
                    self.show_toast("Linked every plain variable that Default has a value for", now);
                } else {
                    self.show_toast(format!("Linked the plain variables; secrets are linked one at a time: {}", skipped.join(", ")), now);
                }
            }
            if kit::button(ui, "Import a .env file…", false, false) {
                if let Some(path) = rfd::FileDialog::new().set_title("Import variables from a .env file").pick_file() {
                    match crate::safefs::read_text(&path) {
                        Ok(text) => {
                            let n = self.import_dotenv(&sel, &text);
                            changed = true;
                            self.show_toast(format!("Imported {n} value{} into {} (secret values are not shown)", if n == 1 { "" } else { "s" }, prof.name), now);
                        }
                        Err(e) => self.show_toast(format!("Couldn't read {}: {e}", path.display()), now),
                    }
                }
            }
            if !is_default && kit::button(ui, "Delete this profile…", false, true) {
                self.settings_tab.prof.confirm = Some(Confirm::Profile(sel.clone()));
            }
        });
        kit::hint(ui, "Fill from Default links the plain variables that are Not set here to Default's value (secrets are skipped: link them one at a time). A .env file's values become this profile's own values; names Graphelier does not know yet are added.");

        self.effective_card(ui, &sel);

        if changed {
            self.save_config(now);
        }
    }

    fn set_profile_setting(&mut self, id: &str, f: impl FnOnce(&mut config::Profile)) {
        if let Some(p) = self.config.profiles.iter_mut().find(|p| p.id == id) {
            f(p);
        }
    }

    /// One variable of the profile on show. `required` is `Some` for a variable of the shared list. Returns whether
    /// anything changed.
    #[allow(clippy::too_many_arguments)]
    fn variable_row(&mut self, ui: &mut Ui, sel: &str, name: &str, secret: bool, required: Option<bool>, description: &str, now: f64) -> bool {
        let is_default = sel == DEFAULT_ID;
        let shared = required.is_some();
        let mut changed = false;
        let cell = self.config.cell(sel, name).cloned();
        let key = format!("{sel}/{name}");
        let shown = self.settings_tab.prof.shown.contains(&key);
        egui::Frame::new().stroke(egui::Stroke::new(1.0, pal().border)).corner_radius(cr(6.0)).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                if let Some((old, buf)) = self.settings_tab.prof.renaming.clone().filter(|(o, _)| o == name && !o.is_empty()) {
                    let mut text = buf;
                    let field = ui.add(TextEdit::singleline(&mut text).font(egui::FontId::monospace(11.5)).desired_width(200.0));
                    crate::ui_kit::name(&field, "New name of the variable");
                    if field.changed() {
                        self.settings_tab.prof.renaming = Some((old.clone(), text.clone()));
                    }
                    if kit::small_button(ui, "Apply", "") {
                        match self.config.rename_def(&old, &text) {
                            Ok(()) => {
                                self.settings_tab.prof.renaming = None;
                                changed = true;
                            }
                            Err(e) => self.show_toast(e, now),
                        }
                    }
                    if kit::small_button(ui, "Cancel", "") {
                        self.settings_tab.prof.renaming = None;
                    }
                } else {
                    ui.label(RichText::new(name).monospace().size(12.0).strong().semi_mono(ui).color(pal().ink));
                }
                if secret {
                    kit::chip(ui, "secret", pal().glyph_amber, pal().surface);
                }
                if shared && is_default {
                    let mut req = required.unwrap_or(true);
                    if ui.checkbox(&mut req, RichText::new("required").size(11.0).color(pal().muted)).on_hover_text("A real run warns when a required variable is Not set in the profile").changed() {
                        if let Some(d) = self.config.defs.iter_mut().find(|d| d.name == name) {
                            d.required = req;
                        }
                        changed = true;
                    }
                    if kit::small_button(ui, "Rename", "Renames it in every profile") {
                        self.settings_tab.prof.renaming = Some((name.to_string(), name.to_string()));
                    }
                    if let Some(new) = crate::brand::renamed(name).filter(|n| self.config.def(n).is_none()) {
                        if kit::small_button(ui, &format!("Rename to {new}"), "The old name still works") {
                            match self.config.rename_def(name, &new) {
                                Ok(()) => changed = true,
                                Err(e) => self.show_toast(e, now),
                            }
                        }
                    }
                    if kit::small_button(ui, "Remove", "Removes it from every profile") {
                        self.settings_tab.prof.confirm = Some(Confirm::Variable(name.to_string()));
                    }
                } else if shared && required == Some(true) {
                    kit::chip(ui, "required", pal().muted, pal().surface);
                }
                if !shared {
                    if kit::small_button(ui, "Share with all profiles", "Default lists it; this profile keeps its value, the others have it Not set") {
                        match self.config.share_own(sel, name) {
                            Ok(()) => changed = true,
                            Err(e) => self.show_toast(e, now),
                        }
                    }
                    if kit::small_button(ui, "Remove", "") {
                        self.settings_tab.prof.confirm = Some(Confirm::Own(name.to_string()));
                    }
                }
            });
            if !description.is_empty() {
                kit::hint(ui, description);
            }
            // the state
            ui.horizontal_wrapped(|ui| {
                let is_value = matches!(cell, Some(Cell::Value(_)));
                if kit::toggle_chip(ui, "Value", is_value) && !is_value {
                    self.config.set_cell(sel, name, Some(Cell::Value(String::new())));
                    changed = true;
                }
                if shared && !is_default {
                    let on = cell == Some(Cell::SameAsDefault);
                    if kit::toggle_chip(ui, "Same as Default", on) && !on {
                        self.config.set_cell(sel, name, Some(Cell::SameAsDefault));
                        changed = true;
                    }
                }
                let on = cell == Some(Cell::FromShell);
                if kit::toggle_chip(ui, "From shell", on) && !on {
                    self.config.set_cell(sel, name, Some(Cell::FromShell));
                    changed = true;
                }
                let on = cell.is_none();
                if kit::toggle_chip(ui, "Not set", on) && !on {
                    self.config.set_cell(sel, name, None);
                    changed = true;
                }
            });
            match &cell {
                Some(Cell::Value(v)) => {
                    let mut text = v.clone();
                    ui.horizontal(|ui| {
                        let edit = TextEdit::singleline(&mut text).password(secret && !shown).font(egui::FontId::monospace(11.5)).text_color(pal().ink).hint_text(if secret { "secret value" } else { "value" }).desired_width((ui.available_width() - 60.0).max(120.0));
                        if ui.add(edit).changed() {
                            self.config.set_cell(sel, name, Some(Cell::Value(text.clone())));
                            changed = true;
                        }
                        if secret && kit::small_button(ui, if shown { "hide" } else { "show" }, "") {
                            if shown {
                                self.settings_tab.prof.shown.remove(&key);
                            } else {
                                self.settings_tab.prof.shown.insert(key.clone());
                            }
                        }
                    });
                }
                Some(Cell::SameAsDefault) => match self.config.value_of(sel, name, &shell_value) {
                    Some((v, _)) => kit::hint(ui, &format!("Follows Default: {}", masked(&v, secret))),
                    None => {
                        ui.label(RichText::new("Default has no value for it, so this run gets nothing").size(11.0).color(pal().danger));
                    }
                },
                Some(Cell::FromShell) => {
                    let set = shell_value(name).is_some();
                    ui.label(RichText::new(if set { "Read from the shell Graphelier was started from (set there)" } else { "Not set in the shell Graphelier was started from: this run gets nothing" }).size(11.0).color(if set { pal().muted } else { pal().danger }));
                }
                None => {
                    let gap = shared && required == Some(true);
                    ui.label(RichText::new(if gap { "Not set: a real run will probably need it" } else { "Not set: nothing is passed to a run" }).size(11.0).color(if gap { pal().danger } else { pal().muted }));
                }
            }
        });
        ui.add_space(4.0);
        changed
    }

    /// What a run with the profile on show would get, and where each value comes from. Values of secrets are masked.
    fn effective_card(&self, ui: &mut Ui, sel: &str) {
        kit::section(ui, "Effective environment");
        let mut rows: Vec<(String, String, String, Color32)> = vec![];
        let flag = |name: &str, secret: bool| secret || crate::scrub::secret_name(name);
        for d in &self.config.defs {
            if let Some((v, src)) = self.config.value_of(sel, &d.name, &shell_value) {
                let from = match src {
                    Source::Profile => "this profile",
                    Source::Default => "Default",
                    Source::Shell => "the shell",
                };
                rows.push((d.name.clone(), masked(&v, flag(&d.name, d.secret)), from.to_string(), pal().ink));
            }
        }
        if let Some(p) = self.config.profile(sel) {
            for o in &p.own {
                if let Some((v, src)) = self.config.value_of(sel, &o.name, &shell_value) {
                    rows.push((o.name.clone(), masked(&v, flag(&o.name, o.secret)), format!("this profile ({})", if src == Source::Shell { "shell" } else { "own variable" }), pal().ink));
                }
            }
        }
        // the open workflow's own values win, when this is the profile the tab runs with
        let this_tab = self.profile_id() == sel;
        if this_tab {
            for v in self.graph.env.iter().filter(|v| !v.name.trim().is_empty() && !v.value.is_empty()) {
                let shown = masked(&v.value, flag(v.name.trim(), v.secret));
                match rows.iter_mut().find(|r| r.0 == v.name.trim()) {
                    Some(r) => {
                        r.1 = shown;
                        r.2 = "this workflow (wins)".to_string();
                    }
                    None => rows.push((v.name.trim().to_string(), shown, "this workflow".to_string(), pal().ink)),
                }
            }
        }
        for g in self.config.gaps(sel) {
            if !rows.iter().any(|r| r.0 == g) {
                rows.push((g, "not set".to_string(), "required, no value".to_string(), pal().danger));
            }
        }
        kit::card(ui, |ui| {
            if rows.is_empty() {
                kit::hint(ui, "This profile gives a run no variables.");
            }
            for (n, v, from, color) in rows {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{n} = {v}")).monospace().size(11.5).color(color));
                    ui.label(RichText::new(format!("· {from}")).size(11.0).color(pal().muted));
                });
            }
            kit::hint(ui, if this_tab { "Includes the open workflow's own values. The shell Graphelier was started from is the layer below all of these." } else { "The open workflow's own values are added only when its tab runs with this profile." });
        });
    }

    /// Take a variable that belongs to one workflow out of the profiles: its Default value becomes the open
    /// workflow's own (unless the workflow has one).
    pub fn move_to_workflow(&mut self, name: &str, now: f64) {
        let value = match self.config.cell(DEFAULT_ID, name) {
            Some(Cell::Value(v)) => v.clone(),
            _ => String::new(),
        };
        if !value.is_empty() && !self.graph.env.iter().any(|v| v.name.trim() == name && !v.value.is_empty()) {
            self.graph.env.retain(|v| v.name.trim() != name);
            self.graph.env.push(crate::env::EnvVar::new(name, &value, false));
            self.mark_dirty(now);
            self.show_toast(format!("{name} is now a value of this workflow (save it to keep it)"), now);
        }
        self.config.remove_def(name);
    }

    /// Give profile `id` the values of a `.env` file (its own values; unknown names are added). Returns how many.
    pub fn import_dotenv(&mut self, id: &str, text: &str) -> usize {
        let mut n = 0;
        for (name, value) in config::parse_dotenv(text) {
            let known = self.config.def(&name).is_some() || self.config.profile(id).is_some_and(|p| p.own.iter().any(|o| o.name == name));
            if !known {
                let secret = crate::scrub::secret_name(&name);
                let added = if id == DEFAULT_ID { self.config.add_def(&name, secret, true, "") } else { self.config.add_own(id, &name, secret) };
                if added.is_err() {
                    continue;
                }
            }
            self.config.set_cell(id, &name, Some(Cell::Value(value)));
            n += 1;
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::env::EnvVar;
    use crate::settings_tab::Page;
    use egui::{pos2, vec2, Rect};

    /// Draw the Settings tab in a headless window and return every piece of text it painted.
    fn page_texts(app: &mut App) -> Vec<String> {
        let ctx = egui::Context::default();
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 1600.0))), ..Default::default() };
        let mut texts = vec![];
        for _ in 0..3 {
            let mut out = ctx.run_ui(input.clone(), |ui| {
                let r = Rect::from_min_max(pos2(0.0, 118.0), pos2(1440.0, 1580.0));
                app.settings_tab_ui(ui, r);
            });
            texts = out
                .shapes
                .iter()
                .filter_map(|cs| match &cs.shape {
                    egui::Shape::Text(t) => Some(t.galley.text().to_string()),
                    _ => None,
                })
                .collect();
            out.textures_delta.clear();
        }
        texts
    }

    fn has(t: &[String], s: &str) -> bool {
        t.iter().any(|x| x.contains(s))
    }

    /// An app whose settings have Default with a secret and a plain value, and a profile "Work" with every state.
    fn with_profiles() -> (App, String) {
        let mut app = App::new();
        app.config.set_default_vars(&[EnvVar::new("OPENAI_API_KEY", "sk-default-secret", true), EnvVar::new("ANTHROPIC_API_KEY", "", true), EnvVar::new("LLM_MODEL", "openai:gpt-5", false), EnvVar::new("LLM_TIMEOUT", "120", false)]);
        let work = app.config.add_profile("Work", Start::Blank);
        app.config.set_cell(&work, "ANTHROPIC_API_KEY", Some(Cell::Value("sk-work-secret".into())));
        app.config.set_cell(&work, "LLM_MODEL", Some(Cell::Value("anthropic:claude-sonnet-5-5".into())));
        app.config.set_cell(&work, "LLM_TIMEOUT", Some(Cell::SameAsDefault));
        app.config.add_own(&work, "STRIPE_TEST_KEY", true).unwrap();
        app.config.set_cell(&work, "STRIPE_TEST_KEY", Some(Cell::Value("sk-stripe-secret".into())));
        (app, work)
    }

    #[test]
    fn the_profiles_page_shows_every_state_and_never_a_secret_value() {
        let (mut app, work) = with_profiles();
        app.settings_tab.page = Page::Profiles;
        app.open_settings(Some(Page::Profiles));
        for id in [DEFAULT_ID.to_string(), work.clone()] {
            app.settings_tab.prof.sel = id.clone();
            let t = page_texts(&mut app);
            for s in ["Profiles", "Variables", "Effective environment", "OPENAI_API_KEY", "LLM_MODEL", "From shell", "Not set", "Value"] {
                assert!(t.iter().any(|x| x == s), "{id}: {s} in {t:?}");
            }
            for s in ["Same as Default", "Fill from Default", "Delete this profile…"] {
                assert_eq!(t.iter().any(|x| x == s), id != DEFAULT_ID, "{id}: {s} is for other profiles only: {t:?}");
            }
            for secret in ["sk-default-secret", "sk-work-secret", "sk-stripe-secret"] {
                assert!(!has(&t, secret), "{id}: {secret} must stay masked");
            }
        }
        // the profile with gaps says how many; its card of effective values masks secrets and names the layer
        app.settings_tab.prof.sel = work.clone();
        app.profile = work.clone();
        let t = page_texts(&mut app);
        assert!(has(&t, "Work · 1 not set"), "{t:?}");
        assert!(has(&t, "LLM_TIMEOUT = 120") && has(&t, "Default"), "{t:?}");
        assert!(has(&t, "ANTHROPIC_API_KEY = ••••••••") && has(&t, "OPENAI_API_KEY = not set") && has(&t, "required, no value"), "a required variable with no value is listed as a gap, not with Default's value: {t:?}");
        // the notice, the new-profile card and a pending delete render too
        app.config.from_v1 = true;
        app.settings_tab.prof.adding = true;
        app.settings_tab.prof.confirm = Some(Confirm::Profile(work.clone()));
        let t = page_texts(&mut app);
        assert!(has(&t, "Your earlier global variables") && has(&t, "Blank profile") && has(&t, "Delete the profile"), "{t:?}");
    }

    #[test]
    fn a_tab_runs_with_its_own_profile_and_mock_live_follows_it() {
        let (mut app, work) = with_profiles();
        app.config.profiles[1].mock = Some(false);
        assert!(app.run.mock);
        app.select_profile(&work, 0.0);
        assert_eq!((app.profile.as_str(), app.config.active.as_str(), app.run.mock), (work.as_str(), work.as_str(), false), "the tab, the one new tabs start with, and the mode");
        // another tab starts with it, and each tab keeps its own afterwards
        app.new_workflow(0.0);
        assert_eq!(app.profile, work);
        app.select_profile(DEFAULT_ID, 0.0);
        assert!(app.run.mock);
        app.switch_to(0);
        assert_eq!(app.profile, work, "the first tab still runs with Work");
        app.switch_to(1);
        assert_eq!(app.profile, DEFAULT_ID);
        // flipping Mock | Live is saved in the profile the tab runs with, not in the others
        app.run.mock = false;
        app.remember_prefs(0.0);
        assert!(!app.config.mode_of(DEFAULT_ID) && !app.config.mode_of(&work));
        app.run.mock = true;
        app.remember_prefs(0.0);
        assert!(app.config.mode_of(DEFAULT_ID) && !app.config.mode_of(&work), "Work stays Live");
        // a deleted profile falls back to the one chosen last
        app.config.remove_profile(&work);
        app.switch_to(0);
        assert_eq!(app.profile_id(), DEFAULT_ID);
    }

    #[test]
    fn what_a_run_gets_is_the_profile_with_the_workflow_on_top_and_an_empty_profile_value_counts() {
        let (mut app, work) = with_profiles();
        app.select_profile(&work, 0.0);
        let get = |app: &App, k: &str| app.effective_env().into_iter().find(|(n, _)| n == k).map(|(_, v)| v);
        assert_eq!(get(&app, "LLM_MODEL").as_deref(), Some("anthropic:claude-sonnet-5-5"));
        assert_eq!(get(&app, "LLM_TIMEOUT").as_deref(), Some("120"), "linked to Default");
        assert_eq!(get(&app, "OPENAI_API_KEY"), None, "Not set here although Default has a value");
        assert_eq!(get(&app, "STRIPE_TEST_KEY").as_deref(), Some("sk-stripe-secret"));
        // an explicit empty value is passed (it overrides what the shell has); Not set passes nothing
        app.config.set_cell(&work, "LLM_TIMEOUT", Some(Cell::Value(String::new())));
        assert_eq!(get(&app, "LLM_TIMEOUT").as_deref(), Some(""));
        app.config.set_cell(&work, "LLM_TIMEOUT", None);
        assert_eq!(get(&app, "LLM_TIMEOUT"), None);
        // the workflow's own value wins; its empty one lets the profile through
        app.graph.env = vec![EnvVar::new("LLM_MODEL", "mine:model", false), EnvVar::new("STRIPE_TEST_KEY", "", true)];
        assert_eq!(get(&app, "LLM_MODEL").as_deref(), Some("mine:model"));
        assert_eq!(get(&app, "STRIPE_TEST_KEY").as_deref(), Some("sk-stripe-secret"));
        let t = {
            app.open_settings(Some(Page::Profiles));
            app.settings_tab.prof.sel = work.clone();
            page_texts(&mut app)
        };
        assert!(has(&t, "LLM_MODEL = mine:model") && has(&t, "this workflow (wins)"), "{t:?}");
    }

    #[test]
    fn a_required_variable_with_no_value_is_a_gap_unless_the_workflow_gives_one() {
        let (mut app, work) = with_profiles();
        app.select_profile(&work, 0.0);
        assert_eq!(app.config.gaps(&work), vec!["OPENAI_API_KEY".to_string()]);
        app.config.defs.iter_mut().find(|d| d.name == "OPENAI_API_KEY").unwrap().required = false;
        assert!(app.config.gaps(&work).is_empty());
    }

    #[test]
    fn an_env_file_becomes_the_profiles_own_values_and_adds_names_nobody_had() {
        let (mut app, work) = with_profiles();
        let text = "OPENAI_API_KEY=sk-from-file\nLLM_MODEL=openai:gpt-5-mini\nNEW_PLAIN=a\nNEW_TOKEN=tok-xyz\n# c\nbad line\n";
        assert_eq!(app.import_dotenv(&work, text), 4);
        assert_eq!(app.config.cell(&work, "OPENAI_API_KEY"), Some(&Cell::Value("sk-from-file".into())));
        assert_eq!(app.config.cell(DEFAULT_ID, "OPENAI_API_KEY"), Some(&Cell::Value("sk-default-secret".into())), "Default is untouched");
        let p = app.config.profile(&work).unwrap();
        let own: Vec<(&str, bool)> = p.own.iter().map(|o| (o.name.as_str(), o.secret)).collect();
        assert!(own.contains(&("NEW_PLAIN", false)) && own.contains(&("NEW_TOKEN", true)), "unknown names are this profile's own, secret-looking ones masked: {own:?}");
        assert!(app.config.def("NEW_PLAIN").is_none());
        // into Default, a new name joins the shared list for everyone, Not set elsewhere
        assert_eq!(app.import_dotenv(DEFAULT_ID, "SHARED_ONE=1\n"), 1);
        assert!(app.config.def("SHARED_ONE").is_some() && app.config.cell(&work, "SHARED_ONE").is_none());
    }

    #[test]
    fn a_variable_of_one_workflow_moves_out_of_the_profiles() {
        let mut app = App::new();
        app.config.set_default_vars(&[EnvVar::new("GRAPHLR_PROJECT_DIR", "/work/proj", false), EnvVar::new("LLM_MODEL", "m", false)]);
        app.config.from_v1 = true;
        app.move_to_workflow("GRAPHLR_PROJECT_DIR", 0.0);
        assert!(app.config.def("GRAPHLR_PROJECT_DIR").is_none() && app.config.def("LLM_MODEL").is_some());
        assert!(app.graph.env.iter().any(|v| v.name == "GRAPHLR_PROJECT_DIR" && v.value == "/work/proj"));
        assert!(app.unsaved, "the workflow changed");
        // a value the workflow already has is kept
        app.config.set_default_vars(&[EnvVar::new("GRAPHLR_PROJECT_DIR", "/other", false)]);
        app.move_to_workflow("GRAPHLR_PROJECT_DIR", 0.0);
        assert!(app.graph.env.iter().any(|v| v.name == "GRAPHLR_PROJECT_DIR" && v.value == "/work/proj"));
    }

    #[test]
    fn secrets_of_inactive_profiles_are_scrubbed_from_a_run_of_another_profile() {
        let (mut app, work) = with_profiles();
        app.select_profile(DEFAULT_ID, 0.0);
        let masked = crate::scrub::secret_values(&app.config.scrub_vars(), &app.graph.env);
        assert!(masked.iter().any(|v| v == "sk-work-secret") && masked.iter().any(|v| v == "sk-stripe-secret"), "{masked:?} (profile {work} is not the selected one)");
    }

    #[test]
    fn the_settings_file_of_an_older_build_opens_as_default_and_the_notice_stays_until_dismissed() {
        let dir = crate::safefs::test_dir().join("profiles-mig");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("settings.json");
        std::fs::write(&path, r#"{"env":[{"name":"GRAPHLR_PROJECT_DIR","value":"/p","secret":false},{"name":"OPENAI_API_KEY","value":"sk-1","secret":true}],"run_mock":false}"#).unwrap();
        let mut c = config::load_from(&path);
        assert!(c.from_v1 && c.def("GRAPHLR_PROJECT_DIR").is_some());
        config::save_to(&path, &c).unwrap();
        let mut again = config::load_from(&path);
        assert!(again.from_v1, "saving for another reason does not hide the notice");
        again.from_v1 = false;
        config::save_to(&path, &again).unwrap();
        c = config::load_from(&path);
        assert!(!c.from_v1);
        assert_eq!(c.cell(DEFAULT_ID, "OPENAI_API_KEY"), Some(&Cell::Value("sk-1".into())));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
