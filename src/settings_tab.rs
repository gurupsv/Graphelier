//! The Settings tab: a tab of its own at the right end of the workflow tab row (not a workflow, so not a `Doc`).
//!
//! Pages (phase 1 of `docs/SETTINGS_WINDOW_DESIGN.md`): General (where the settings file is, reveal, export
//! without secrets, reset), Python (the interpreter list, detect, verify), Run (auto-stop), New workflows
//! (what a new workflow starts with) and Files (everything Graphelier keeps for the user). Edits apply at once and are
//! written to the settings file (`config.rs`) as they are made; nothing here ever shows a secret value.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

use egui::{pos2, vec2, Align2, Rect, RichText, ScrollArea, Ui, UiBuilder};

use crate::app::{border_line, tab_button, App};
use crate::config::Config;
use crate::interp::{self, Candidate, Report};
use crate::theme::*;
use crate::ui_kit as kit;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    #[default]
    General,
    Appearance,
    Profiles,
    Tools,
    Share,
    Python,
    Run,
    NewWorkflows,
    Files,
}

impl Page {
    pub const ALL: [Page; 9] = [Page::General, Page::Appearance, Page::Profiles, Page::Tools, Page::Share, Page::Python, Page::Run, Page::NewWorkflows, Page::Files];

    pub fn title(self) -> &'static str {
        match self {
            Page::General => "General",
            Page::Appearance => "Appearance",
            Page::Profiles => "Profiles",
            Page::Tools => "Tool library",
            Page::Share => "Team sharing",
            Page::Python => "Python",
            Page::Run => "Run",
            Page::NewWorkflows => "New workflows",
            Page::Files => "Files",
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            Page::General => "Where Graphelier keeps your settings on this computer.",
            Page::Appearance => "Colours, size and fonts of the interface.",
            Page::Profiles => "The variables, keys and run settings of each setup you run with locally.",
            Page::Tools => "Tools you keep on this computer, with versions, to use in any workflow.",
            Page::Share => "Export and import tools and MCP servers, to share a setup with your team.",
            Page::Python => "Which Python runs your workflows, and whether it has what they need.",
            Page::Run => "How runs behave on this computer.",
            Page::NewWorkflows => "What a new workflow starts with.",
            Page::Files => "Every file and folder Graphelier keeps for you.",
        }
    }
}

/// The result of checking one interpreter.
pub enum Check {
    Running,
    Done(Report),
}

/// A line of the Files page.
#[derive(Clone, Debug, PartialEq)]
pub struct FileRow {
    pub path: PathBuf,
    pub what: String,
    /// `None`: not there (yet).
    pub size: Option<u64>,
    pub entries: usize,
}

pub struct SettingsState {
    /// The tab is open (closable, a singleton).
    pub open: bool,
    /// The tab is the one in front.
    pub active: bool,
    pub page: Page,
    add_label: String,
    add_path: String,
    detected: Option<Vec<Candidate>>,
    checks: HashMap<String, Check>,
    tx: Sender<(String, Report)>,
    rx: Receiver<(String, Report)>,
    files: Option<Vec<FileRow>>,
    /// What the move of the settings folder at start-up left open, shown on the Files page.
    folder_note: String,
    reset_confirm: bool,
    pub fonts: crate::fontpage::FontPage,
    pub prof: crate::profiles::ProfileUi,
    pub share: crate::sharepage::ShareUi,
    /// The installation into Graphelier's own environment: running, or the last one of this session.
    venv: Option<crate::venv::Job>,
    venv_result: Option<Result<(), String>>,
    /// The Python to make the environment with; empty = the one Graphelier finds.
    venv_base: String,
}

impl Default for SettingsState {
    fn default() -> Self {
        let (tx, rx) = channel();
        SettingsState { open: false, active: false, page: Page::General, add_label: String::new(), add_path: String::new(), detected: None, checks: HashMap::new(), tx, rx, files: None, folder_note: String::new(), reset_confirm: false, fonts: Default::default(), prof: Default::default(), share: Default::default(), venv: None, venv_result: None, venv_base: String::new() }
    }
}

/// A list of pages down the left side of a tab, `current` marked. Returns the page that was clicked.
pub(crate) fn side_nav(ui: &Ui, r: Rect, id: &str, titles: &[&str], current: usize) -> Option<usize> {
    let p = ui.painter_at(r);
    p.rect_filled(r, 0.0, pal().surface);
    border_line(&p, r.right_top(), r.right_bottom());
    let mut picked = None;
    for (i, title) in titles.iter().enumerate() {
        let rect = Rect::from_min_size(pos2(r.left() + 10.0, r.top() + 20.0 + i as f32 * 36.0), vec2(r.width() - 20.0, 32.0));
        let active = i == current;
        let resp = tab_button(ui, rect, &format!("{id}_{title}"), title, active);
        if active {
            p.rect_filled(rect, cr(6.0), pal().primary_soft);
        } else if resp.hovered() {
            p.rect_filled(rect, cr(6.0), pal().border);
        }
        text(&p, pos2(rect.left() + 12.0, rect.center().y), Align2::LEFT_CENTER, title, 12.5, W::Semi, false, if active { pal().primary } else { pal().ink });
        if resp.clicked() {
            picked = Some(i);
        }
    }
    picked
}

impl App {
    /// Open the Settings tab (or bring it to the front), on `page` when given.
    pub fn open_settings(&mut self, page: Option<Page>) {
        self.settings_tab.open = true;
        self.settings_tab.active = true;
        self.rundash.active = false;
        if let Some(p) = page {
            self.settings_tab.page = p;
        }
        self.settings_tab.files = None;
    }

    pub fn close_settings(&mut self) {
        self.settings_tab.open = false;
        self.settings_tab.active = false;
        self.settings_tab.reset_confirm = false;
    }

    /// Say what the move of the settings folder at start-up left open (`config::migrate_config_dir`): a move that failed
    /// each time, an old folder that also has data only once. The Files page keeps showing it.
    pub fn tell_about_folder(&mut self, moved: Result<Option<PathBuf>, String>, now: f64) {
        let (note, tell) = match moved {
            Ok(None) => return,
            Ok(Some(old)) => {
                let first = !std::mem::replace(&mut self.config.old_folder_told, true);
                if first {
                    self.save_config(now);
                }
                (format!("{} still has settings, tools or saved runs (maybe API keys). They are not used: delete the folder when you no longer need them.", old.display()), first)
            }
            Err(e) => (format!("The settings folder: {e}"), true),
        };
        if tell {
            self.toast = Some((note.clone(), now + 12.0, false));
        }
        self.settings_tab.folder_note = note;
    }

    /// Write the settings file; a failure is a toast.
    pub fn save_config(&mut self, now: f64) {
        if let Err(e) = crate::config::save(&self.config) {
            self.show_toast(format!("Couldn't save the settings: {e}"), now);
        }
    }

    /// The whole page of the Settings tab: the list of pages on the left, the page on the right.
    pub fn settings_tab_ui(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter_at(r);
        p.rect_filled(r, 0.0, pal().canvas);
        // Results of interpreter checks that finished since the last frame.
        while let Ok((path, report)) = self.settings_tab.rx.try_recv() {
            self.settings_tab.checks.insert(path, Check::Done(report));
        }
        if self.settings_tab.checks.values().any(|c| matches!(c, Check::Running)) {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        let nav = Rect::from_min_max(r.min, pos2(r.left() + 210.0, r.bottom()));
        self.settings_nav(ui, nav);

        let page = self.settings_tab.page;
        let x = nav.right() + 28.0;
        text_tracked(&p, pos2(x, r.top() + 27.5), "SETTINGS", 10.0, W::Medium, true, 1.15, pal().primary);
        text(&p, pos2(x, r.top() + 55.0), Align2::LEFT_CENTER, page.title(), 22.0, W::Bold, false, pal().ink);
        text(&p, pos2(x, r.top() + 78.0), Align2::LEFT_CENTER, page.subtitle(), 12.0, W::Regular, false, pal().muted);
        let body = Rect::from_min_max(pos2(x, r.top() + 98.0), pos2(r.right() - 24.0, r.bottom() - 8.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(body));
        child.set_clip_rect(body.intersect(ui.clip_rect()));
        let width = body.width().min(760.0);
        let now = ui.input(|i| i.time);
        ScrollArea::vertical().id_salt("settings_tab_scroll").auto_shrink([false, false]).show(&mut child, |ui| {
            ui.set_width(width);
            match page {
                Page::General => self.general_page(ui, now),
                Page::Appearance => self.appearance_page(ui, now),
                Page::Profiles => self.profiles_page(ui, now),
                Page::Tools => self.tools_page(ui, now),
                Page::Share => self.share_page(ui, now),
                Page::Python => self.python_page(ui, now),
                Page::Run => self.run_page(ui, now),
                Page::NewWorkflows => self.new_workflows_page(ui, now),
                Page::Files => self.files_page(ui),
            }
            ui.add_space(30.0);
        });
    }

    fn settings_nav(&mut self, ui: &mut Ui, r: Rect) {
        let titles = Page::ALL.map(Page::title);
        let current = Page::ALL.iter().position(|page| *page == self.settings_tab.page).unwrap_or(0);
        if let Some(picked) = side_nav(ui, r, "settings_page", &titles, current) {
            self.settings_tab.page = Page::ALL[picked];
            self.settings_tab.files = None;
        }
    }

    // ---- General --------------------------------------------------------------------------------

    fn appearance_page(&mut self, ui: &mut Ui, now: f64) {
        kit::section(ui, "Theme");
        ui.horizontal(|ui| {
            for choice in Appearance::ALL {
                if kit::toggle_chip(ui, choice.label(), self.config.appearance == choice) && self.config.appearance != choice {
                    self.config.appearance = choice;
                    self.save_config(now);
                }
            }
        });
        kit::hint(ui, "Auto follows your system's light or dark setting, also while Graphelier is open. The Run viewer follows the same choice.");
        kit::separator(ui);
        kit::section(ui, "Tint");
        ui.horizontal_wrapped(|ui| {
            for choice in Tint::ALL {
                if kit::swatch_chip(ui, choice.label(), choice.colors(crate::theme::is_dark()), self.config.tint == choice) && self.config.tint != choice {
                    self.config.tint = choice;
                    self.save_config(now);
                }
            }
        });
        kit::hint(ui, "The colour of the interface. Every tint has a light and a dark version. The app icon stays the same.");
        kit::separator(ui);
        kit::section(ui, "Text size");
        ui.horizontal(|ui| {
            for choice in TextSize::ALL {
                if kit::toggle_chip(ui, choice.label(), self.config.text_size == choice) && self.config.text_size != choice {
                    self.config.text_size = choice;
                    self.save_config(now);
                }
            }
        });
        kit::hint(ui, "Large is the standard size; Medium and Small show more at once. The whole interface scales with the text, so that everything stays in proportion.");
        kit::separator(ui);
        self.fonts_section(ui, now);
    }

    fn general_page(&mut self, ui: &mut Ui, now: f64) {
        let path = crate::config::settings_path();
        kit::section(ui, "Version");
        kit::card(ui, |ui| {
            ui.label(RichText::new(crate::brand::version_line()).size(13.0).color(pal().ink));
            kit::hint(ui, "The version of this program. A workflow has its own version, set in State & tools -> Workflow.");
        });
        kit::separator(ui);
        kit::section(ui, "Updates");
        self.updates_section(ui, now);
        kit::separator(ui);
        kit::section(ui, "Settings file");
        match &path {
            Some(p) => {
                kit::card(ui, |ui| {
                    ui.label(RichText::new(p.display().to_string()).monospace().size(11.5).color(pal().ink));
                    kit::hint(ui, if p.exists() { "Readable only by you. It holds your variables, secrets included, so keep it out of repositories and backups you share." } else { "Not written yet: it is created when you change something that is kept here." });
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add_enabled(p.exists(), egui::Button::new("Reveal in file manager")).clicked() {
                        if let Err(e) = reveal(p) {
                            self.show_toast(format!("Couldn't open the folder: {e}"), now);
                        }
                    }
                    if kit::button(ui, "Export without secrets…", false, false) {
                        self.export_settings(now);
                    }
                });
                kit::hint(ui, "The export keeps names, non-secret values and choices, and leaves every secret value out. Share that one.");
            }
            None => {
                kit::hint(ui, "No settings folder was found on this system, so nothing can be kept between sessions. Set GRAPHLR_CONFIG_DIR to a folder you own.");
            }
        }
        kit::separator(ui);
        kit::section(ui, "What is kept here");
        kit::hint(ui, "Global variables (State & tools -> Environment -> Global), the appearance, tint, fonts and text size, your Mock / Live choice, the auto-stop limit, the Responses API option, the daily update check, the list of Python interpreters and what new workflows start with. A workflow's own variables stay in the workflow's project file, without secrets.");
        kit::separator(ui);
        kit::section(ui, "Reset");
        if !self.settings_tab.reset_confirm {
            if kit::button(ui, "Reset all settings…", false, true) {
                self.settings_tab.reset_confirm = true;
            }
        } else {
            ui.label(RichText::new("Remove every variable, secret, interpreter and choice saved on this computer? This cannot be undone.").size(12.0).color(pal().danger));
            ui.horizontal(|ui| {
                if kit::button(ui, "Yes, reset", true, true) {
                    self.reset_settings(now);
                }
                if kit::button(ui, "Cancel", false, false) {
                    self.settings_tab.reset_confirm = false;
                }
            });
        }
    }

    fn export_settings(&mut self, now: f64) {
        let Some(dest) = rfd::FileDialog::new().set_title("Export settings without secrets").set_file_name("graphelier-settings.json").save_file() else { return };
        match write_without_secrets(&self.config, &dest) {
            Ok(()) => self.show_toast(format!("Exported to {} (secret values left out)", dest.display()), now),
            Err(e) => self.show_toast(format!("Couldn't export: {e}"), now),
        }
    }

    /// Back to a fresh settings file: no variables, interpreters or remembered choices. Keys this version does not
    /// know stay in the file.
    fn reset_settings(&mut self, now: f64) {
        self.config = Config::default();
        self.profile = self.config.active.clone();
        self.settings_tab.prof = Default::default();
        self.reload_library();
        self.run.mock = true;
        self.run.loop_stop = 0;
        self.run.responses_api = false;
        self.settings_tab.reset_confirm = false;
        self.settings_tab.checks.clear();
        self.settings_tab.detected = None;
        self.save_config(now);
        self.show_toast("Settings reset", now);
    }

    // ---- Python ---------------------------------------------------------------------------------

    fn python_page(&mut self, ui: &mut Ui, now: f64) {
        let list = self.config.interpreters.clone();
        let active = self.profile_id();
        let chosen = self.config.interpreter_of(&active);

        kit::section(ui, "Python for runs");
        ui.horizontal_wrapped(|ui| {
            if kit::toggle_chip(ui, "Auto", chosen == "auto") && chosen != "auto" {
                self.set_profile_interpreter(None, now);
            }
            for i in &list {
                if kit::toggle_chip(ui, &i.label, chosen == i.id) && chosen != i.id {
                    self.set_profile_interpreter(Some(i.id.clone()), now);
                }
            }
        });
        let now_using = self.run_python();
        kit::card(ui, |ui| {
            ui.label(RichText::new("The open workflow would run with").size(11.0).color(pal().muted));
            ui.label(RichText::new(&now_using.path).monospace().size(11.5).color(pal().ink));
            ui.label(RichText::new(&now_using.why).size(11.0).color(pal().muted));
        });
        kit::hint(ui, "Auto looks for .venv or venv in the project folder and up to four folders above it, then uses python3 from PATH. The Python field in a tab's Run options overrides this for that tab only.");

        kit::separator(ui);
        self.venv_ui(ui, now);

        kit::separator(ui);
        kit::section(ui, "Interpreters");
        if list.is_empty() {
            kit::hint(ui, "None listed yet. Add one below, or use Detect to find the ones on this computer.");
        }
        enum Act {
            Verify(String),
            Remove(String),
        }
        let mut act: Option<Act> = None;
        for i in &list {
            kit::card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&i.label).strong().semi(ui).size(12.0).color(pal().ink));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if kit::small_button(ui, "Remove", "Take it out of the list (the Python itself is not touched)") {
                            act = Some(Act::Remove(i.id.clone()));
                        }
                        let running = matches!(self.settings_tab.checks.get(&i.path), Some(Check::Running));
                        if ui.add_enabled(!running, egui::Button::new(RichText::new("Verify").size(11.0).color(pal().muted)).fill(pal().panel).stroke(egui::Stroke::new(1.0, pal().border)).corner_radius(cr(5.0))).on_hover_text("Run this Python once to read its version and packages").clicked() {
                            act = Some(Act::Verify(i.path.clone()));
                        }
                    });
                });
                ui.label(RichText::new(&i.path).monospace().size(11.0).color(pal().muted));
                match self.settings_tab.checks.get(&i.path) {
                    Some(Check::Running) => kit::hint(ui, "Checking…"),
                    Some(Check::Done(rep)) => report_ui(ui, rep),
                    None => {}
                }
            });
            ui.add_space(4.0);
        }
        match act {
            Some(Act::Verify(path)) => self.start_check(&path),
            Some(Act::Remove(id)) => {
                if let Some(i) = self.config.interpreters.iter().find(|i| i.id == id) {
                    self.settings_tab.checks.remove(&i.path);
                }
                self.config.remove_interpreter(&id);
                self.save_config(now);
            }
            None => {}
        }

        kit::separator(ui);
        kit::section(ui, "Add an interpreter");
        let mut add = false;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_width(170.0);
                kit::field(ui, "Name", &mut self.settings_tab.add_label, false);
            });
            ui.vertical(|ui| {
                ui.set_width(380.0);
                kit::field(ui, "Path or command", &mut self.settings_tab.add_path, true);
            });
        });
        ui.horizontal(|ui| {
            if kit::button(ui, "Browse…", false, false) {
                if let Some(f) = rfd::FileDialog::new().set_title("Choose a Python interpreter").pick_file() {
                    self.settings_tab.add_path = f.display().to_string();
                }
            }
            add = kit::button(ui, "Add", true, false) || add;
        });
        if add {
            self.add_interpreter(now);
        }
        kit::hint(ui, "A full path (…/bin/python) or a command on PATH (python3.12). Graphelier installs packages into its own environment (above) only, never into these.");

        kit::separator(ui);
        kit::section(ui, "Detect");
        if kit::button(ui, "Detect…", false, false) {
            let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
            let dir = self.project_folder();
            self.settings_tab.detected = Some(interp::detect(home.as_deref(), std::env::var_os("PATH").as_deref(), &dir));
        }
        kit::hint(ui, "Lists Pythons that exist as files (project .venv, PATH, pyenv, conda, uv). Nothing is run until you press Verify.");
        if let Some(found) = self.settings_tab.detected.clone() {
            let new: Vec<&Candidate> = found.iter().filter(|c| !list.iter().any(|i| i.path == c.path)).collect();
            if new.is_empty() {
                kit::hint(ui, if found.is_empty() { "Nothing found." } else { "Everything found is in the list already." });
            }
            let mut take: Option<Candidate> = None;
            for c in new {
                ui.horizontal(|ui| {
                    if kit::small_button(ui, "Add", "Add this interpreter to the list") {
                        take = Some(c.clone());
                    }
                    ui.label(RichText::new(&c.label).size(11.5).color(pal().ink));
                    ui.label(RichText::new(&c.path).monospace().size(10.5).color(pal().muted));
                });
            }
            if let Some(c) = take {
                self.config.add_interpreter(&c.label, &c.path);
                self.save_config(now);
            }
        }
    }

    // ---- Graphelier's own environment ----------------------------------------------------------------

    /// The requirements of the open workflow, and where they come from: the project's `runner/requirements.txt` when
    /// it has one, completed with what the workflow's models, tools and variables need.
    pub fn venv_requirements(&self) -> (String, String) {
        let path = self.project_folder().join(crate::runtime::REQUIREMENTS_FILE);
        let file = self.folder.as_ref().and_then(|_| crate::safefs::read_text(&path).ok());
        // Models chosen by a variable are resolved with what a run would get.
        let env = self.effective_env();
        let lookup = |name: &str| env.iter().find(|(n, _)| crate::brand::same_var(n, name)).map(|(_, v)| v.clone()).or_else(|| crate::brand::shell(name));
        // `Graph` is not `Clone`: the variables' values go into a list of extra packages instead.
        let mut packages: Vec<&str> = vec![];
        let (children, _) = crate::runtime::subgraphs(&self.graph);
        let graphs: Vec<&crate::model::Graph> = std::iter::once(&self.graph).chain(&children).collect();
        for spec in crate::runtime::model_specs(&graphs, &lookup("LLM_FALLBACK_MODELS").unwrap_or_default()) {
            let model = crate::env::resolve_model(&spec, &lookup);
            if let Some(p) = model.split_once(':').and_then(|(provider, _)| crate::runtime::provider_package(provider)) {
                packages.push(p);
            }
        }
        if env.iter().any(|(n, v)| n == "LANGFUSE_PUBLIC_KEY" && !v.is_empty()) {
            packages.push("langfuse");
        }
        let text = crate::venv::merge_requirements(file.as_deref(), &crate::runtime::requirements(&self.graph), &packages);
        let from = match file {
            Some(_) => format!("The default list, {}, and the open workflow.", path.display()),
            None => "The default list and the open workflow.".to_string(),
        };
        (text, from)
    }

    fn venv_ui(&mut self, ui: &mut Ui, now: f64) {
        kit::section(ui, "Graphelier's environment");
        let Some(dir) = crate::venv::default_dir() else {
            kit::hint(ui, "No home folder was found on this system.");
            return;
        };
        let python = crate::venv::python_in(&dir);
        let exists = python.is_file();
        let running = self.settings_tab.venv.is_some() && self.settings_tab.venv_result.is_none();
        let (requirements, from) = self.venv_requirements();
        kit::card(ui, |ui| {
            ui.label(RichText::new(dir.display().to_string()).monospace().size(11.5).color(pal().ink));
            ui.label(RichText::new(if exists { "Created. Install again to add what another workflow needs." } else { "Not created yet." }).size(11.0).color(pal().muted));
            ui.add_space(4.0);
            ui.label(RichText::new(&from).size(11.0).color(pal().muted));
            ui.label(RichText::new(requirements.trim_end()).monospace().size(11.0).color(pal().ink));
        });
        if !exists {
            kit::field(ui, "Python to create it with (3.11 or newer; empty = found automatically)", &mut self.settings_tab.venv_base, true);
        }
        ui.horizontal(|ui| {
            let label = if running { "Installing…" } else if exists { "Install packages and use it" } else { "Create environment and use it" };
            if ui.add_enabled(!running, egui::Button::new(label)).clicked() {
                self.start_venv(&dir, &requirements, now);
            }
            if running && kit::button(ui, "Cancel", false, false) {
                if let Some(job) = &self.settings_tab.venv {
                    job.cancel();
                }
            }
        });
        kit::hint(ui, "Creates a virtual environment in your home folder, installs the packages listed above and makes it the Python of the selected profile. Installing a package runs its code: read the list first, above all for a project you did not write.");
        match &self.settings_tab.venv_result {
            Some(Ok(())) => {
                ui.label(RichText::new("The packages are installed.").size(11.0).color(pal().success));
            }
            Some(Err(e)) => {
                ui.label(RichText::new(format!("Not installed: {e}.")).size(11.0).color(pal().danger));
            }
            None => {}
        }
        if let Some(job) = &self.settings_tab.venv {
            let out = crate::venv::tail(&job.log, 12);
            kit::card(ui, |ui| {
                ui.label(RichText::new(out).monospace().size(10.5).color(pal().muted));
                ui.label(RichText::new(job.log.display().to_string()).size(10.5).color(pal().muted));
            });
        }
    }

    fn start_venv(&mut self, dir: &Path, requirements: &str, now: f64) {
        let base = match self.settings_tab.venv_base.trim() {
            "" => crate::venv::find_base(std::env::var_os("PATH").as_deref()),
            b => b.to_string(),
        };
        self.settings_tab.venv_result = None;
        match crate::venv::start(&base, dir, requirements) {
            Ok(job) => self.settings_tab.venv = Some(job),
            Err(e) => {
                self.settings_tab.venv = None;
                self.show_toast(format!("Couldn't start: {e}"), now);
            }
        }
    }

    /// Called every frame: when the installation ends, the environment becomes the selected profile's Python, whatever
    /// page is in front.
    pub fn poll_venv(&mut self, ui: &Ui, now: f64) {
        if self.settings_tab.venv_result.is_some() {
            return;
        }
        let Some(job) = &self.settings_tab.venv else { return };
        match job.poll() {
            None => ui.ctx().request_repaint_after(std::time::Duration::from_millis(200)),
            Some(result) => {
                match &result {
                    Ok(()) => {
                        if let Some(dir) = crate::venv::default_dir() {
                            self.use_venv(&dir, now);
                        }
                    }
                    Err(e) => self.show_toast(format!("Environment not installed: {e}"), now),
                }
                self.settings_tab.venv_result = Some(result);
            }
        }
    }

    /// List the environment's Python and choose it in the selected profile.
    pub fn use_venv(&mut self, dir: &Path, now: f64) {
        let path = crate::venv::python_in(dir).display().to_string();
        let id = match self.config.interpreters.iter().find(|i| i.path == path) {
            Some(i) => i.id.clone(),
            None => self.config.add_interpreter("Graphelier environment", &path),
        };
        self.settings_tab.checks.remove(&path);
        self.set_profile_interpreter(Some(id), now);
        let profile = self.config.profile(&self.profile_id()).map_or_else(String::new, |p| p.name.clone());
        self.show_toast(format!("Packages installed. Profile “{profile}” now runs with Graphelier's environment."), now);
    }

    /// The folder a run of the open workflow looks for a `.venv` in.
    fn project_folder(&self) -> PathBuf {
        let source = self.graph.provenance.as_ref().and_then(|p| p.path.as_deref());
        crate::runview::project_dir(self.project_path.as_deref(), source)
    }

    fn set_profile_interpreter(&mut self, id: Option<String>, now: f64) {
        let active = self.profile_id();
        if let Some(p) = self.config.profiles.iter_mut().find(|p| p.id == active) {
            p.interpreter = id;
        }
        self.save_config(now);
    }

    fn add_interpreter(&mut self, now: f64) {
        let path = self.settings_tab.add_path.trim().to_string();
        if path.is_empty() {
            self.show_toast("Give the path of a Python interpreter (or a command such as python3.12)", now);
            return;
        }
        if self.config.interpreters.iter().any(|i| i.path == path) {
            self.show_toast("That interpreter is in the list already", now);
            return;
        }
        let label = match self.settings_tab.add_label.trim() {
            "" => label_for(&path),
            l => l.to_string(),
        };
        self.config.add_interpreter(&label, &path);
        self.settings_tab.add_label.clear();
        self.settings_tab.add_path.clear();
        self.save_config(now);
    }

    fn start_check(&mut self, path: &str) {
        self.settings_tab.checks.insert(path.to_string(), Check::Running);
        let tx = self.settings_tab.tx.clone();
        let path = path.to_string();
        std::thread::spawn(move || {
            let report = interp::verify(&path);
            let _ = tx.send((path, report));
        });
    }

    // ---- Run ------------------------------------------------------------------------------------

    fn run_page(&mut self, ui: &mut Ui, now: f64) {
        kit::section(ui, "Auto-stop on repeats");
        let before = self.run.loop_stop;
        ui.horizontal_wrapped(|ui| {
            for (label, n) in [("Off", 0), ("5", 5), ("8", 8), ("12", 12), ("20", 20)] {
                if kit::toggle_chip(ui, label, self.run.loop_stop == n) {
                    self.run.loop_stop = n;
                }
            }
        });
        kit::hint(ui, "Ends a run when one node makes this many similar tool calls among its latest calls (same tool, same input apart from numbers). A hint shows at 4 either way. It applies to the next run, and to the one that is going now.");
        if self.run.loop_stop != before {
            let n = self.run.loop_stop;
            for d in &mut self.docs {
                d.run.loop_stop = n;
            }
            self.remember_prefs(now);
        }
        kit::separator(ui);
        kit::section(ui, "Elsewhere");
        kit::hint(ui, "Mock | Live is next to the Run button. The Python of one tab and the Responses API option are in the Run tab's Run options. Environment variables are under State & tools.");
    }

    // ---- New workflows --------------------------------------------------------------------------

    fn new_workflows_page(&mut self, ui: &mut Ui, now: f64) {
        let mut changed = false;
        let mut model = self.config.defaults.default_model.clone().unwrap_or_default();
        if kit::field(ui, "Default model", &mut model, true) {
            self.config.defaults.default_model = Some(model).filter(|m| !m.trim().is_empty());
            changed = true;
        }
        kit::hint(ui, &format!("Empty uses Graphelier's own: {}. “$LLM_MODEL|anthropic:claude-sonnet-5-5” reads the name from the LLM_MODEL variable and falls back to the part after |.", crate::model::DEFAULT_MODEL_SPEC));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            kit::label(ui, "Recursion limit");
            let mut n = self.config.defaults.recursion_limit.unwrap_or(crate::model::Settings::default().recursion_limit);
            if ui.add(egui::DragValue::new(&mut n).range(1..=1000)).changed() {
                self.config.defaults.recursion_limit = Some(n);
                changed = true;
            }
            kit::hint(ui, "Maximum steps per run (LangGraph's default is 25).");
        });
        let mut cp = self.config.defaults.checkpointer.unwrap_or(false);
        if kit::check(ui, &mut cp, "Save progress with a checkpointer (InMemorySaver)") {
            self.config.defaults.checkpointer = Some(cp);
            changed = true;
        }
        ui.add_space(6.0);
        if kit::small_button(ui, "Use Graphelier's defaults", "Forget these three choices") {
            self.config.defaults = crate::config::NewWorkflow::default();
            changed = true;
        }
        kit::hint(ui, "Applies to workflows you start from now on (New, the + tab, a new project). Workflows you already have keep their own settings: change those under State & tools.");
        if changed {
            self.save_config(now);
        }
    }

    // ---- Files ----------------------------------------------------------------------------------

    fn files_page(&mut self, ui: &mut Ui) {
        if self.settings_tab.files.is_none() {
            self.settings_tab.files = Some(self.collect_files());
        }
        let rows = self.settings_tab.files.clone().unwrap_or_default();
        ui.horizontal(|ui| {
            if kit::small_button(ui, "Refresh", "Count the files again") {
                self.settings_tab.files = None;
            }
        });
        ui.add_space(4.0);
        let now = ui.input(|i| i.time);
        if !self.settings_tab.folder_note.is_empty() {
            ui.label(RichText::new(&self.settings_tab.folder_note).size(11.5).color(pal().glyph_amber));
            ui.add_space(4.0);
        }
        for row in &rows {
            kit::card(ui, |ui| {
                ui.horizontal(|ui| {
                    // The size and the button first: what is left is for the description, which is cut when it is longer.
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add_enabled(row.size.is_some(), egui::Button::new(RichText::new("Reveal").size(11.0).color(pal().muted)).fill(pal().panel).stroke(egui::Stroke::new(1.0, pal().border)).corner_radius(cr(5.0))).clicked() {
                            if let Err(e) = reveal(&row.path) {
                                self.show_toast(format!("Couldn't open the folder: {e}"), now);
                            }
                        }
                        let size = match row.size {
                            Some(b) if row.entries > 1 => format!("{} · {} files", human_bytes(b), row.entries),
                            Some(b) => human_bytes(b),
                            None => "not there yet".to_string(),
                        };
                        ui.label(RichText::new(size).size(11.0).color(pal().muted));
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(RichText::new(&row.what).strong().semi(ui).size(12.0).color(pal().ink)).truncate());
                        });
                    });
                });
                ui.label(RichText::new(row.path.display().to_string()).monospace().size(11.0).color(pal().muted));
            });
            ui.add_space(4.0);
        }
        kit::hint(ui, "Nothing here is read from your own folders except the project folders of the open workflows (their run history, in a hidden .graphelier or .relay folder). Delete runs from the Run tab's History; the other files are rebuilt when needed.");
    }

    /// What Graphelier keeps: the settings file, the history of every open project, and the scratch folders of runs.
    fn collect_files(&self) -> Vec<FileRow> {
        let mut rows: Vec<FileRow> = vec![];
        if let Some(p) = crate::config::settings_path() {
            rows.push(file_row(p, "Settings (variables with secrets, interpreters, choices)"));
        }
        if let Some(d) = crate::config::config_dir() {
            rows.push(file_row(d.join("runs"), "Run history of workflows that are not saved anywhere"));
        }
        if let Some(d) = crate::venv::default_dir() {
            rows.push(file_row(d, "Graphelier's Python environment"));
        }
        if let Some(d) = crate::update::updates_dir().filter(|d| d.exists()) {
            rows.push(file_row(d, "Installers of Graphelier updates (removed once the update is installed)"));
        }
        for (i, d) in self.library.dirs.iter().enumerate() {
            rows.push(file_row(d.clone(), if i == 0 { "Tool library (one file per tool)" } else { "Tool library folder you added" }));
        }
        let mut seen: Vec<PathBuf> = vec![];
        for (title, dir) in self.project_folders() {
            let hidden = crate::brand::hidden_dir(&dir, "runs");
            if !seen.contains(&hidden) {
                rows.push(file_row(hidden.clone(), &format!("Run history of “{title}”")));
                seen.push(hidden);
            }
        }
        if let Ok(dir) = crate::safefs::runtime_dir() {
            rows.push(file_row(dir, "Runner scripts and workflows written for a run (private, removed when Graphelier closes)"));
        }
        rows
    }

    /// `(tab title, project folder)` of every open workflow that has a place on disk.
    pub fn project_folders(&self) -> Vec<(String, PathBuf)> {
        let mut out = vec![];
        for i in 0..self.doc_count() {
            let (project, graph) = if i == self.active { (self.project_path.as_deref(), &self.graph) } else { (self.docs[i].project_path.as_deref(), &self.docs[i].graph) };
            let source = graph.provenance.as_ref().and_then(|p| p.path.as_deref());
            if project.is_some() || source.is_some() {
                out.push((self.doc_title(i).0, crate::runview::project_dir(project, source)));
            }
        }
        out
    }
}

fn report_ui(ui: &mut Ui, rep: &Report) {
    if let Some(e) = &rep.error {
        ui.label(RichText::new(format!("Couldn't check it: {e}")).size(11.0).color(pal().danger));
        return;
    }
    let mut line = format!("Python {}", rep.version);
    for (name, v) in &rep.packages {
        match v {
            Some(v) => line.push_str(&format!(" · {name} {v}")),
            None => line.push_str(&format!(" · {name} –")),
        }
    }
    ui.label(RichText::new(line).size(11.0).color(pal().ink));
    let missing = rep.missing();
    if missing.is_empty() {
        ui.label(RichText::new("langgraph and langchain are installed.").size(11.0).color(pal().success));
    } else {
        let cmd = format!("pip install {}", missing.join(" "));
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Missing: {}.", missing.join(", "))).size(11.0).color(pal().danger));
            ui.label(RichText::new(&cmd).monospace().size(11.0).color(pal().ink));
            if kit::small_button(ui, "Copy", "Copy the command") {
                ui.ctx().copy_text(cmd.clone());
            }
        });
        kit::hint(ui, "Run it with this Python (python -m pip …) so the packages land in the right place. A model provider package (langchain-anthropic, langchain-openai) is needed too.");
    }
}

/// A readable name for an interpreter added by path: the environment folder if the path looks like `<env>/bin/python`,
/// else the file name.
fn label_for(path: &str) -> String {
    let p = Path::new(path);
    let file = p.file_name().and_then(|n| n.to_str()).unwrap_or(path);
    let env = p.parent().filter(|d| d.file_name().is_some_and(|n| n == "bin" || n == "Scripts")).and_then(|d| d.parent()).and_then(|d| d.file_name()).and_then(|n| n.to_str());
    match env {
        Some(e) => format!("{e} ({file})"),
        None => file.to_string(),
    }
}

pub fn human_bytes(b: u64) -> String {
    const KB: f64 = 1024.0;
    let f = b as f64;
    if f < KB {
        format!("{b} B")
    } else if f < KB * KB {
        format!("{:.1} KB", f / KB)
    } else if f < KB * KB * KB {
        format!("{:.1} MB", f / KB / KB)
    } else {
        format!("{:.1} GB", f / KB / KB / KB)
    }
}

/// Size and file count of `path` (a file or a folder); `None` when it is not there. Counting stops at a limit.
fn file_row(path: PathBuf, what: &str) -> FileRow {
    const LIMIT: usize = 20_000;
    fn walk(p: &Path, bytes: &mut u64, n: &mut usize) {
        if *n >= LIMIT {
            return;
        }
        let Ok(meta) = std::fs::symlink_metadata(p) else { return };
        if meta.is_dir() {
            if let Ok(rd) = std::fs::read_dir(p) {
                for e in rd.flatten() {
                    walk(&e.path(), bytes, n);
                }
            }
        } else if meta.is_file() {
            *bytes += meta.len();
            *n += 1;
        }
    }
    if std::fs::symlink_metadata(&path).is_err() {
        return FileRow { path, what: what.to_string(), size: None, entries: 0 };
    }
    let (mut bytes, mut n) = (0, 0);
    walk(&path, &mut bytes, &mut n);
    FileRow { path, what: what.to_string(), size: Some(bytes), entries: n }
}

/// Write `config` without any secret value to `dest` (JSON, readable by you only).
pub fn write_without_secrets(config: &Config, dest: &Path) -> Result<(), String> {
    let text = crate::json::to_string_pretty(&config.without_secrets().to_json());
    crate::config::write_private(dest, &text).map_err(|e| format!("couldn't write {}: {e}", dest.display()))
}

/// Show `path` in the file manager (its folder when it is a folder). Fixed commands, no shell.
fn reveal(path: &Path) -> Result<(), String> {
    use std::process::Command;
    let r = if cfg!(target_os = "macos") {
        if path.is_dir() {
            Command::new("open").arg(path).spawn()
        } else {
            Command::new("open").arg("-R").arg(path).spawn()
        }
    } else if cfg!(windows) {
        if path.is_dir() {
            Command::new("explorer").arg(path).spawn()
        } else {
            Command::new("explorer").arg(format!("/select,{}", path.display())).spawn()
        }
    } else {
        let dir = if path.is_dir() { path } else { path.parent().unwrap_or(path) };
        Command::new("xdg-open").arg(dir).spawn()
    };
    r.map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_for_a_path_name_the_environment() {
        assert_eq!(label_for("/home/me/anaconda3/envs/lg/bin/python"), "lg (python)");
        assert_eq!(label_for("python3.12"), "python3.12");
        assert_eq!(label_for("/usr/bin/python3"), "usr (python3)");
    }

    #[test]
    fn sizes_read_naturally() {
        assert_eq!(human_bytes(0), "0 B");
        assert_eq!(human_bytes(1536), "1.5 KB");
        assert_eq!(human_bytes(5 * 1024 * 1024), "5.0 MB");
    }

    #[test]
    fn file_rows_count_files_and_report_what_is_missing() {
        let dir = crate::safefs::test_dir().join("files-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("a/b")).unwrap();
        std::fs::write(dir.join("a/x.txt"), "12345").unwrap();
        std::fs::write(dir.join("a/b/y.txt"), "123").unwrap();
        let row = file_row(dir.join("a"), "t");
        assert_eq!((row.size, row.entries), (Some(8), 2));
        assert_eq!(file_row(dir.join("nope"), "t").size, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ---- the tab itself ----------------------------------------------------------------------

    /// Draw the Settings tab once or twice in a headless frame and return the text it showed.
    fn page_texts(app: &mut App) -> Vec<String> {
        let ctx = egui::Context::default();
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 1200.0))), ..Default::default() };
        let mut texts = vec![];
        for _ in 0..3 {
            let mut out = ctx.run_ui(input.clone(), |ui| {
                let r = Rect::from_min_max(pos2(0.0, 118.0), pos2(1440.0, 1166.0));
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

    fn has(texts: &[String], s: &str) -> bool {
        texts.iter().any(|t| t.contains(s))
    }

    #[test]
    fn every_page_renders_with_its_title_and_the_list_of_pages() {
        let mut app = App::new();
        app.open_settings(None);
        for page in Page::ALL {
            app.settings_tab.page = page;
            let t = page_texts(&mut app);
            assert!(has(&t, page.subtitle()), "{page:?}: {t:?}");
            for other in Page::ALL {
                assert!(t.iter().any(|x| x == other.title()), "the list of pages shows {other:?} on {page:?}");
            }
        }
    }

    #[test]
    fn a_team_share_file_goes_out_and_comes_in_through_the_settings_page() {
        let dir = crate::safefs::test_dir().join("team-share");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("relay-share.json");
        // one person: a workflow with a server (with a pasted token) and a library tool
        let mut a = App::new();
        let mut srv = crate::mcp::McpServer::new("github");
        srv.transport = "http".into();
        srv.url = "https://mcp.example.test".into();
        srv.headers = vec![("Authorization".into(), "Bearer ghp_secret".into())];
        a.graph.mcp_servers = vec![srv];
        a.save_workflow_servers(0.0);
        assert_eq!(a.config.mcp_servers.len(), 1);
        let def = crate::model::ToolDef { name: "lookup".into(), code: "return q".into(), params: "q: str".into(), returns: "str".into(), ..Default::default() };
        a.library.save("lookup", &def, &["API_URL".to_string()], 1).unwrap();
        a.open_settings(Some(Page::Share));
        let t = page_texts(&mut a);
        assert!(has(&t, "github") && has(&t, "Export 2 to the share file"), "{t:?}");
        a.settings_tab.share.path = file.display().to_string();
        a.export_share(0.0);
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.contains("ghp_secret") && text.contains("lookup") && text.contains("${AUTHORIZATION}"), "{text}");
        assert!(a.settings_tab.share.notes.iter().any(|n| n.contains("AUTHORIZATION")));
        assert_eq!(a.config.share_file, file.display().to_string());
        // a third person exports a different `lookup` into the same file: the file keeps what is in it, and asks about the clash
        let mut c = App::new();
        c.open_settings(Some(Page::Share));
        let other = crate::model::ToolDef { name: "lookup".into(), code: "return q.upper()".into(), ..Default::default() };
        c.library.save("lookup", &other, &[], 1).unwrap();
        c.config.share_file = file.display().to_string();
        let t = page_texts(&mut c);
        assert!(has(&t, "Already in the share file with other content") && has(&t, "Replace the one in the file"), "{t:?}");
        c.export_share(0.0);
        assert!(c.toast.as_ref().is_some_and(|(m, _, _)| m.contains("choose Replace or Rename")), "{:?}", c.toast);
        assert!(std::fs::read_to_string(&file).unwrap().contains("return q\""), "the file is untouched");
        c.settings_tab.share.resolutions.insert(crate::share::key(crate::share::Kind::Tool, "lookup"), crate::share::Resolution::Rename("lookup_c".into()));
        c.export_share(0.0);
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("\"lookup\"") && text.contains("lookup_c") && text.contains("github") && text.contains("return q.upper()"), "{text}");
        // a teammate: reads it, sees both as new, takes them, and can add the server to a workflow
        let mut b = App::new();
        b.open_settings(Some(Page::Share));
        b.settings_tab.share.path = file.display().to_string();
        b.read_share(0.0);
        let pv = b.settings_tab.share.preview.as_ref().expect("a preview");
        assert_eq!(pv.items.len(), 3);
        assert!(pv.items.iter().all(|i| i.status == crate::share::Status::New));
        let t = page_texts(&mut b);
        assert!(has(&t, "lookup") && has(&t, "github") && has(&t, "Import 3"), "{t:?}");
        b.apply_share(0.0);
        assert!(b.settings_tab.share.preview.is_none());
        assert_eq!(b.library.get("lookup").map(|t| t.requires.clone()), Some(vec!["API_URL".to_string()]));
        assert_eq!(b.config.mcp_servers.len(), 1);
        assert!(b.add_library_server("github", 0.0));
        assert_eq!(b.graph.mcp_servers[0].headers[0].1, "Bearer ${AUTHORIZATION}");
        assert!(b.graph.env.iter().any(|v| v.name == "AUTHORIZATION" && v.value.is_empty()), "the variable it reads is declared, without a value");
        // reading it again finds nothing new
        b.read_share(0.0);
        assert!(b.settings_tab.share.preview.as_ref().unwrap().items.iter().all(|i| i.status == crate::share::Status::Same));
        // a file that is not a share file is reported, not applied
        std::fs::write(&file, "{}").unwrap();
        b.read_share(0.0);
        assert!(b.settings_tab.share.preview.is_none() && b.settings_tab.share.error.as_deref().is_some_and(|e| e.contains("not a Graphelier share file")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn interpreters_are_added_chosen_used_and_removed() {
        let mut app = App::new();
        app.open_settings(Some(Page::Python));
        app.settings_tab.add_path = "  /opt/conda/envs/lg/bin/python ".into();
        app.add_interpreter(0.0);
        assert_eq!(app.config.interpreters.len(), 1);
        let i = app.config.interpreters[0].clone();
        assert_eq!((i.label.as_str(), i.path.as_str()), ("lg (python)", "/opt/conda/envs/lg/bin/python"));
        assert!(app.settings_tab.add_path.is_empty(), "the form is cleared");
        // the same path twice is refused
        app.settings_tab.add_path = i.path.clone();
        app.add_interpreter(0.0);
        assert_eq!(app.config.interpreters.len(), 1);
        assert!(app.toast.as_ref().is_some_and(|(m, _, _)| m.contains("already")), "{:?}", app.toast);
        // chosen for runs: it wins over automatic, a tab's own Python wins over it
        app.set_profile_interpreter(Some(i.id.clone()), 0.0);
        assert_eq!(app.config.interpreter_of(&app.profile_id()), i.id);
        app.run.python = String::new();
        assert_eq!(app.run_python().path, i.path);
        assert!(app.run_python().why.contains("Settings"), "{}", app.run_python().why);
        app.run.python = "/mine/python".into();
        assert_eq!(app.run_python().path, "/mine/python");
        let t = page_texts(&mut app);
        assert!(has(&t, "/opt/conda/envs/lg/bin/python") && has(&t, "Verify") && has(&t, "Remove"), "{t:?}");
        // removing the chosen one sends runs back to automatic
        app.config.remove_interpreter(&i.id);
        assert_eq!(app.config.interpreter_of(&app.profile_id()), "auto");
        assert!(app.config.interpreters.is_empty());
        // an empty path is not added
        app.settings_tab.add_path = "   ".into();
        app.add_interpreter(0.0);
        assert!(app.config.interpreters.is_empty());
    }

    #[test]
    fn verifying_an_interpreter_runs_in_the_background_and_shows_the_result() {
        let python_ok = std::process::Command::new("python3").arg("--version").output().is_ok_and(|o| o.status.success());
        if !python_ok {
            return;
        }
        let mut app = App::new();
        app.open_settings(Some(Page::Python));
        app.config.add_interpreter("system", "python3");
        app.start_check("python3");
        assert!(matches!(app.settings_tab.checks.get("python3"), Some(Check::Running)));
        let t0 = std::time::Instant::now();
        loop {
            let texts = page_texts(&mut app);
            if matches!(app.settings_tab.checks.get("python3"), Some(Check::Done(_))) {
                assert!(has(&texts, "Python 3") && has(&texts, "langgraph"), "{texts:?}");
                break;
            }
            assert!(t0.elapsed().as_secs() < 30, "the check never finished");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    #[test]
    fn detect_adds_only_what_is_new_and_nothing_is_run() {
        let mut app = App::new();
        app.open_settings(Some(Page::Python));
        let dir = crate::safefs::test_dir().join("detect-ui");
        let _ = std::fs::remove_dir_all(&dir);
        let py = dir.join(".venv/bin/python");
        std::fs::create_dir_all(py.parent().unwrap()).unwrap();
        std::fs::write(&py, "this is not a program").unwrap(); // would fail if anything ran it
        app.project_path = Some(dir.join("flow.relay.json"));
        app.settings_tab.detected = Some(interp::detect(None, None, &app.project_folder()));
        let t = page_texts(&mut app);
        assert!(has(&t, "project .venv") && has(&t, &py.display().to_string()), "{t:?}");
        app.config.add_interpreter("project .venv", &py.display().to_string());
        let t = page_texts(&mut app);
        assert!(has(&t, "Everything found is in the list already."), "{t:?}");
        assert!(app.settings_tab.checks.is_empty(), "detecting never checks anything");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn new_workflows_start_with_the_chosen_settings_and_old_ones_are_left_alone() {
        let mut app = App::new();
        let old = app.graph.settings.clone();
        app.config.defaults = crate::config::NewWorkflow { default_model: Some("openai:gpt-5".into()), recursion_limit: Some(60), checkpointer: Some(true) };
        let g = app.new_graph();
        assert_eq!((g.settings.default_model.as_str(), g.settings.recursion_limit, g.settings.checkpointer), ("openai:gpt-5", 60, true));
        app.new_workflow(0.0);
        assert_eq!((app.graph.settings.default_model.as_str(), app.graph.settings.recursion_limit), ("openai:gpt-5", 60));
        assert_eq!(app.docs[0].graph.settings, old, "an open workflow keeps its own settings");
        app.config.defaults = crate::config::NewWorkflow::default();
        assert_eq!(app.new_graph().settings, crate::model::Settings::default(), "unset means Graphelier's own defaults");
        app.open_settings(Some(Page::NewWorkflows));
        let t = page_texts(&mut app);
        assert!(has(&t, "Default model") && has(&t, "Recursion limit"), "{t:?}");
    }

    #[test]
    fn the_export_has_no_secret_values_and_the_reset_forgets_everything_but_unknown_keys() {
        use crate::env::EnvVar;
        let mut app = App::new();
        app.config.set_default_vars(&[EnvVar::new("OPENAI_API_KEY", "sk-very-secret", true), EnvVar::new("LLM_MODEL", "openai:gpt-5", false), EnvVar::new("MY_TOKEN", "tok-very-secret", false)]);
        app.config.add_interpreter("system", "python3");
        let dir = crate::safefs::test_dir().join("export-ui");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("out.json");
        write_without_secrets(&app.config, &dest).unwrap();
        let text = std::fs::read_to_string(&dest).unwrap();
        assert!(!text.contains("very-secret"), "{text}");
        assert!(text.contains("OPENAI_API_KEY") && text.contains("openai:gpt-5") && text.contains("python3"), "{text}");
        assert_eq!(app.config.cell("default", "OPENAI_API_KEY"), Some(&crate::config::Cell::Value("sk-very-secret".into())), "the settings in use are not touched by exporting");
        // reset
        app.run.loop_stop = 8;
        app.run.mock = false;
        app.settings_tab.reset_confirm = true;
        app.reset_settings(0.0);
        assert_eq!(app.config, Config::default());
        assert_eq!((app.run.loop_stop, app.run.mock), (0, true));
        assert!(!app.settings_tab.reset_confirm);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_the_move_of_the_settings_folder_left_open_is_told() {
        let mut app = App::new();
        app.tell_about_folder(Ok(None), 0.0);
        assert!(app.toast.is_none() && app.settings_tab.folder_note.is_empty());
        app.tell_about_folder(Ok(Some("/home/me/.relay".into())), 0.0);
        assert!(app.toast.take().is_some_and(|(m, _, _)| m.contains("/home/me/.relay") && m.contains("not used")) && app.config.old_folder_told);
        app.tell_about_folder(Ok(Some("/home/me/.relay".into())), 0.0);
        assert!(app.toast.is_none(), "once");
        app.open_settings(Some(Page::Files));
        assert!(page_texts(&mut app).iter().any(|t| t.contains("/home/me/.relay")), "the Files page keeps saying it");
        for _ in 0..2 {
            app.tell_about_folder(Err("couldn't move a to b".into()), 0.0);
            assert!(app.toast.take().is_some_and(|(m, _, _)| m.contains("couldn't move")), "a failure is told each time");
        }
    }

    #[test]
    fn the_files_page_lists_the_history_of_every_open_project() {
        let mut app = App::new();
        let dir = crate::safefs::test_dir().join("files-ui");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".relay/runs/run-1")).unwrap();
        std::fs::write(dir.join(".relay/runs/run-1/run.jsonl"), "x").unwrap();
        app.project_path = Some(dir.join("flow.relay.json"));
        let rows = app.collect_files();
        let row = rows.iter().find(|r| r.path == dir.join(".relay")).expect("the project's history is listed");
        assert_eq!((row.size, row.entries), (Some(1), 1));
        assert!(rows.iter().any(|r| r.what.contains("Runner scripts")));
        app.open_settings(Some(Page::Files));
        let t = page_texts(&mut app);
        assert!(has(&t, &dir.join(".relay").display().to_string()) && has(&t, "Refresh"), "{t:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
