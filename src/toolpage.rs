//! The tool library in the app (phase 4 of `docs/SETTINGS_WINDOW_DESIGN.md`): the **Tool library** page of the
//! Settings tab, and the library side of a tool's card in State & tools (origin state, Update, Save to library,
//! Revert, Detach, diff). The files and the rules for telling what changed are in `toollib.rs`.

use std::collections::HashSet;

use egui::{RichText, Ui};

use crate::app::App;
use crate::history::unix_now;
use crate::model::ToolDef;
use crate::theme::*;
use crate::toollib::{self, Library, State};
use crate::toolpkg;
use crate::toolsync::{self, Scan};
use crate::ui_kit as kit;

/// What a click on a tool's library row asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolAct {
    /// Replace the copy by the library's current version (Update, Revert, Use library's).
    TakeLibrary,
    /// Save the copy as the library's next revision (or as a new library tool).
    SaveToLibrary,
    /// Forget the origin: an ordinary tool again.
    Detach,
    /// Link a tool that carries the name of one of Graphelier's templates but differs from every shipped version to that
    /// template, to see the differences and be able to take its current version.
    LinkStarter,
    /// Show or hide the comparison.
    ToggleDiff,
}

/// A library tool being edited on the page.
pub struct Draft {
    pub id: String,
    pub def: ToolDef,
    pub requires: String,
}

/// UI-only state of the library page and the tool cards.
#[derive(Default)]
pub struct ToolUi {
    pub editing: Option<Draft>,
    pub confirm_delete: Option<String>,
    /// Names of workflow tools whose comparison with the library is open.
    pub diff: HashSet<String>,
    /// What the saved workflows hold, read when the page is shown and again when the library or the list changes.
    pub scan: Option<ScanCache>,
}

/// One known workflow on the page.
#[derive(Clone)]
pub struct WfRow {
    pub path: std::path::PathBuf,
    pub scan: Result<Scan, String>,
    /// Open in a tab: its card does the updating (the tab may hold unsaved changes).
    pub open: bool,
}

pub struct ScanCache {
    /// What the scan was made for: the library's tools and revisions, and the list of workflows.
    key: (Vec<(String, u32)>, Vec<String>),
    pub rows: Vec<WfRow>,
}

/// The environment variables a tool's code reads (`os.environ["X"]`, `os.environ.get("X")`, `os.getenv("X")`),
/// without Graphelier's own `GRAPHLR_*` settings, which have defaults.
pub fn infer_requires(code: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for marker in ["os.environ[", "os.environ.get(", "os.getenv("] {
        for (i, _) in code.match_indices(marker) {
            let rest = code[i + marker.len()..].trim_start();
            let Some(q) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') else { continue };
            let Some(end) = rest[1..].find(q) else { continue };
            let name = &rest[1..1 + end];
            if crate::env::valid_name(name) && !crate::brand::is_own_var(name) && !out.iter().any(|n| n == name) {
                out.push(name.to_string());
            }
        }
    }
    out
}

/// "Graphelier's" for a copy of one of Graphelier's templates, "the library's" for one of the user's library.
fn whose(starter: bool) -> &'static str {
    if starter {
        "Graphelier's"
    } else {
        "the library's"
    }
}

fn state_line(st: &State, v: u32, starter: bool) -> (String, egui::Color32) {
    let from = if starter { "Graphelier's starter tool" } else { "the library" };
    match st {
        State::UpToDate => (format!("from {from}, v{v}, up to date"), pal().success),
        State::NewerInLibrary(n) => (format!("from {from} v{v}: v{n} is available"), pal().glyph_amber),
        State::EditedHere => (format!("from {from} v{v}, edited here"), pal().primary),
        State::BothChanged(n) if starter => (format!("{from}: edited here or older than any shipped version, and Graphelier is at v{n}"), pal().danger),
        State::BothChanged(n) => (format!("from {from} v{v}: edited here, and the library is at v{n}"), pal().danger),
        State::NotFound if starter => (format!("{from} v{v}: this Graphelier does not have it, it works as an ordinary tool"), pal().muted),
        State::NotFound => (format!("from {from} v{v}: not found on this computer, it works as an ordinary tool"), pal().muted),
    }
}

/// The library line of a folded tool card, if it has something to say.
pub fn short_note(t: &ToolDef, lib: &Library) -> Option<String> {
    Some(match toollib::state(t, lib)? {
        State::UpToDate => return None,
        State::NewerInLibrary(n) if t.origin.as_ref().is_some_and(|o| o.is_starter()) => format!("v{n} in Graphelier"),
        State::NewerInLibrary(n) => format!("v{n} in the library"),
        State::EditedHere => "edited, differs from the library".to_string(),
        State::BothChanged(_) => "edited, and the library changed".to_string(),
        State::NotFound => return None,
    })
}

/// The library row of a tool card: where the tool came from and what can be done about it. Returns what was clicked.
pub fn row_ui(ui: &mut Ui, t: &ToolDef, lib: &Library, diff_open: bool) -> Vec<ToolAct> {
    let mut acts = vec![];
    let Some(o) = &t.origin else {
        if crate::tooltpl::starter_named(&t.name).is_some() && kit::small_button(ui, "Link to Graphelier's template", "This tool has the name of one of Graphelier's starter tools but differs from every version Graphelier shipped: link it to see the differences and to be able to take Graphelier's current version") {
            acts.push(ToolAct::LinkStarter);
        }
        if kit::small_button(ui, "Save to library", "Keep a copy of this tool in the library on this computer, to use in other workflows") {
            acts.push(ToolAct::SaveToLibrary);
        }
        return acts;
    };
    let st = toollib::state(t, lib).unwrap_or(State::NotFound);
    let starter = o.is_starter();
    let who = whose(starter);
    let (text, color) = state_line(&st, o.version, starter);
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(text).size(11.0).color(color));
        // a template of Graphelier is not in the library: saving makes a library tool of this name, at v1
        let next = if starter { 1 } else { lib.get(&o.library).map_or(0, |e| e.revision + 1) };
        match &st {
            State::UpToDate => {}
            State::NewerInLibrary(n) => {
                if kit::small_button(ui, &format!("Update to v{n}"), &format!("Replace this copy by {who} current version")) {
                    acts.push(ToolAct::TakeLibrary);
                }
            }
            State::EditedHere => {
                if kit::small_button(ui, &format!("Save to library as v{next}"), if starter { "Keep this version as a tool of your own library" } else { "Make this version the library's next revision" }) {
                    acts.push(ToolAct::SaveToLibrary);
                }
                if kit::small_button(ui, "Revert", &format!("Throw the edits away and take {who} version again")) {
                    acts.push(ToolAct::TakeLibrary);
                }
            }
            State::BothChanged(n) => {
                if kit::small_button(ui, &format!("Use {who} v{n}"), "Replace this copy (your edits are lost)") {
                    acts.push(ToolAct::TakeLibrary);
                }
                if kit::small_button(ui, &format!("Save mine as v{next}"), if starter { "Keep this version as a tool of your own library" } else { "Make this version the library's next revision (the library's change is replaced)" }) {
                    acts.push(ToolAct::SaveToLibrary);
                }
            }
            State::NotFound => {}
        }
        if !matches!(st, State::UpToDate | State::NotFound) && kit::small_button(ui, if diff_open { "Hide changes" } else { "Show changes" }, &format!("Compare this copy with {who} current version")) {
            acts.push(ToolAct::ToggleDiff);
        }
        if kit::small_button(ui, "Detach", if starter { "Forget Graphelier's template: this becomes an ordinary tool of the workflow" } else { "Forget the library: this becomes an ordinary tool of the workflow" }) {
            acts.push(ToolAct::Detach);
        }
    });
    if diff_open {
        if let Some(entry) = toollib::source(lib, &o.library) {
            let lines = toollib::diff(&toollib::flat(&entry.def), &toollib::flat(t));
            kit::hint(ui, if starter { "- only in Graphelier's template · + only in this copy" } else { "- only in the library · + only in this copy" });
            kit::card(ui, |ui| {
                for (c, l) in lines.iter().take(80) {
                    let color = match c {
                        '+' => pal().success,
                        '-' => pal().danger,
                        _ => pal().muted,
                    };
                    ui.label(RichText::new(format!("{c} {l}")).monospace().size(11.0).color(color));
                }
                if lines.len() > 80 {
                    kit::hint(ui, &format!("… {} more lines", lines.len() - 80));
                }
            });
        }
    }
    acts
}

impl App {
    /// Names of the open workflows that have a copy of library tool `id`.
    fn workflows_using(&self, id: &str) -> Vec<String> {
        let has = |g: &crate::model::Graph| g.tools.iter().any(|t| t.origin.as_ref().is_some_and(|o| o.library == id));
        (0..self.doc_count()).filter(|&i| if i == self.active { has(&self.graph) } else { has(&self.docs[i].graph) }).map(|i| self.doc_title(i).0).collect()
    }

    /// Put the open workflow in the list of known ones (the Tool library page checks them for out-of-date tools).
    pub fn remember_project(&mut self, now: f64) {
        let Some(p) = self.project_path.clone() else { return };
        if self.graph.provenance.is_some() {
            return;
        }
        let target = if self.folder.is_some() || crate::brand::is_manifest(&p) { crate::projectdir::folder_of(&p) } else { p };
        let s = std::fs::canonicalize(&target).unwrap_or(target).display().to_string();
        if self.config.remember_project(&s) {
            self.save_config(now);
        }
    }

    /// Read the known workflows again when the library or the list changed since the last read.
    fn ensure_scan(&mut self) {
        let key = (self.library.tools.iter().map(|t| (t.id.clone(), t.revision)).collect::<Vec<_>>(), self.config.projects.clone());
        if self.tool_ui.scan.as_ref().is_some_and(|c| c.key == key) {
            return;
        }
        let rows = key
            .1
            .iter()
            .map(|p| {
                let path = std::path::PathBuf::from(p);
                let manifest = if path.is_dir() { crate::projectdir::manifest_in(&path) } else { path.clone() };
                WfRow { scan: toolsync::scan(&path, &self.library), open: self.find_doc_by_path(&manifest).is_some(), path }
            })
            .collect();
        self.tool_ui.scan = Some(ScanCache { key, rows });
    }

    /// In how many known workflows a copy of library tool `id` is saved.
    fn saved_using(&self, id: &str) -> usize {
        self.tool_ui.scan.as_ref().map_or(0, |c| c.rows.iter().filter(|r| r.scan.as_ref().is_ok_and(|s| s.items.iter().any(|i| i.origin == id))).count())
    }

    /// Update the saved workflows at `paths` and say what happened.
    fn update_workflows(&mut self, paths: &[std::path::PathBuf], now: f64) {
        let (mut tools, mut flows, mut names) = (0, 0, vec![]);
        for p in paths {
            match toolsync::update(p, &self.library) {
                Ok(u) if !u.changes.is_empty() => {
                    tools += u.changes.len();
                    flows += 1;
                    names.extend(u.changes.iter().map(|c| format!("{} v{} → v{}", c.tool, c.from, c.to)));
                }
                Ok(_) => {}
                Err(e) => return self.show_toast(e, now),
            }
        }
        self.tool_ui.scan = None;
        let msg = if tools == 0 { "Nothing to update".to_string() } else { format!("Updated {tools} tool{} in {flows} workflow{}: {}", if tools == 1 { "" } else { "s" }, if flows == 1 { "" } else { "s" }, names.join(", ")) };
        self.show_toast(msg, now);
    }

    /// Re-read the library folders (the settings can change them).
    pub fn reload_library(&mut self) {
        self.library.dirs = toollib::dirs(&self.config);
        self.library.reload();
    }

    /// Add a copy of library tool `id` to the open workflow, with its origin. A name that is taken gets a number.
    /// Variables the tool reads are declared in the Environment table when they are not there yet.
    pub fn add_library_tool(&mut self, id: &str, now: f64) -> bool {
        let Some(entry) = self.library.get(id).cloned() else { return false };
        let mut t = entry.snapshot();
        let base = t.name.clone();
        let mut k = 2;
        while self.graph.tools.iter().any(|x| x.name == t.name) {
            t.name = format!("{base}_{k}");
            k += 1;
        }
        let name = t.name.clone();
        self.graph.tools.push(t);
        let mut declared = vec![];
        for r in &entry.requires {
            if !self.graph.env.iter().any(|v| v.name.trim() == r) {
                let mut v = crate::env::EnvVar::new(r, "", crate::scrub::secret_name(r));
                v.description = format!("read by the tool {name}");
                self.graph.env.push(v);
                declared.push(r.clone());
            }
        }
        self.mark_dirty(now);
        let extra = if declared.is_empty() { String::new() } else { format!("; declared {} in Environment (no value)", declared.join(", ")) };
        self.show_toast(format!("Added {name} from the library (v{}){extra}", entry.revision), now);
        true
    }

    /// Apply what a click on the library row of workflow tool number `i` asked for.
    pub fn tool_act(&mut self, i: usize, act: ToolAct, now: f64) {
        let Some(t) = self.graph.tools.get(i).cloned() else { return };
        match act {
            ToolAct::ToggleDiff => {
                if !self.tool_ui.diff.remove(&t.name) {
                    self.tool_ui.diff.insert(t.name.clone());
                }
            }
            ToolAct::Detach => {
                self.graph.tools[i].origin = None;
                self.tool_ui.diff.remove(&t.name);
                self.mark_dirty(now);
            }
            ToolAct::LinkStarter => {
                // an unknown base: the copy counts as edited and Graphelier's version as newer, so both buttons and the diff appear
                if let Some(s) = crate::tooltpl::starter_named(&t.name) {
                    self.graph.tools[i].origin = Some(crate::model::ToolOrigin { library: format!("{}{}", crate::tooltpl::SOURCE_PREFIX, t.name), version: 1, hash: String::new() });
                    self.tool_ui.diff.insert(t.name.clone());
                    self.mark_dirty(now);
                    self.show_toast(format!("{} is linked to Graphelier's template (now v{}): compare, then take Graphelier's version or keep yours", t.name, s.rev), now);
                }
            }
            ToolAct::TakeLibrary => {
                let Some(id) = t.origin.as_ref().map(|o| o.library.clone()) else { return };
                let Some(entry) = toollib::source(&self.library, &id) else { return };
                let mut copy = entry.snapshot(&id);
                copy.name = t.name.clone();
                self.graph.tools[i] = copy;
                self.tool_ui.diff.remove(&t.name);
                self.mark_dirty(now);
                self.show_toast(format!("{} is now {} v{}", t.name, whose(entry.starter), entry.revision), now);
            }
            ToolAct::SaveToLibrary => {
                // a copy of one of Graphelier's templates is saved as a library tool of its own name
                let id = t.origin.as_ref().filter(|o| !o.is_starter()).map_or_else(|| t.name.clone(), |o| o.library.clone());
                if t.origin.as_ref().is_none_or(|o| o.is_starter()) && self.library.get(&id).is_some() {
                    self.show_toast(format!("The library already has a tool called {id}: rename this one, or edit that one in Settings > Tool library"), now);
                    return;
                }
                let requires = match self.library.get(&id) {
                    Some(e) => e.requires.clone(),
                    None => infer_requires(&t.code),
                };
                match self.library.save(&id, &t, &requires, unix_now()) {
                    Ok(saved) => {
                        let name = t.name.clone();
                        self.graph.tools[i] = ToolDef { name, ..saved.snapshot() };
                        self.tool_ui.diff.remove(&t.name);
                        self.mark_dirty(now);
                        self.show_toast(format!("Saved {id} to the library as v{}", saved.revision), now);
                    }
                    Err(e) => self.show_toast(e, now),
                }
            }
        }
    }

    /// *Tool source* of the open workflow: where the tools that came from the library live in the code.
    pub fn tool_source_ui(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new("Tool source").size(12.0).color(pal().ink));
            if kit::toggle_chip(ui, "Embed code", !self.graph.settings.package_tools) && self.graph.settings.package_tools {
                self.graph.settings.package_tools = false;
                changed = true;
            }
            if kit::toggle_chip(ui, "Package (graphelier_tools)", self.graph.settings.package_tools) && !self.graph.settings.package_tools {
                self.graph.settings.package_tools = true;
                changed = true;
            }
        });
        if self.graph.settings.package_tools {
            let n = toolpkg::package_tools(&self.graph).len();
            kit::hint(ui, &format!("{n} tool{} from the library {} imported from the graphelier_tools package instead of being written into the code (exports, CI and runs). Local runs build the package from your library; elsewhere it must be installed: Settings > Tool library > Build tool package. Tools made in this workflow, renamed copies and the built-ins stay inline.", if n == 1 { "" } else { "s" }, if n == 1 { "is" } else { "are" }));
            for t in toolpkg::package_tools(&self.graph) {
                match toollib::state(t, &self.library) {
                    Some(State::UpToDate) => {}
                    Some(State::NotFound) | None => {
                        ui.label(RichText::new(format!("{} is not in this computer's library: a run needs an installed package that has it", t.name)).size(11.0).color(pal().danger));
                    }
                    Some(_) => {
                        ui.label(RichText::new(format!("{}: the package's version runs, not this copy (it differs from the library's)", t.name)).size(11.0).color(pal().glyph_amber));
                    }
                }
            }
        } else {
            kit::hint(ui, "Embed code: every tool is written into the code, so the project runs on its own. Package: tools from the library are imported from a Python package.");
        }
        changed
    }

    pub fn tools_page(&mut self, ui: &mut Ui, now: f64) {
        self.ensure_scan();
        // My tools
        kit::section(ui, "My tools");
        kit::hint(ui, "Tools kept on this computer, with a version that goes up each time one is saved. Adding one to a workflow copies it there, so the workflow still runs without the library; the copy knows where it came from and can be updated. Save a tool from State & tools with “Save to library”.");
        let tools = self.library.tools.clone();
        if tools.is_empty() {
            kit::hint(ui, "No tools yet. Duplicate a starter below, or use “Save to library” on a tool of a workflow.");
        }
        let mut add: Option<String> = None;
        let mut dup: Option<String> = None;
        let mut start_edit: Option<String> = None;
        for t in &tools {
            let using = self.workflows_using(&t.id);
            kit::card(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("@tool").monospace().size(11.0).color(pal().primary));
                    ui.label(RichText::new(&t.id).monospace().size(12.0).strong().semi_mono(ui).color(pal().ink));
                    kit::chip(ui, &format!("v{}", t.revision), pal().primary, pal().primary_soft);
                    for r in &t.requires {
                        kit::chip(ui, r, pal().muted, pal().surface);
                    }
                });
                let about = t.def.description.lines().next().unwrap_or("").trim();
                if !about.is_empty() {
                    kit::hint(ui, about);
                }
                if !using.is_empty() {
                    kit::hint(ui, &format!("Used in: {}", using.join(", ")));
                }
                let saved = self.saved_using(&t.id);
                if saved > 0 {
                    kit::hint(ui, &format!("Saved in {saved} workflow{} on this computer", if saved == 1 { "" } else { "s" }));
                }
                ui.horizontal_wrapped(|ui| {
                    if kit::small_button(ui, "Edit", "Change it; saving makes the next version") {
                        start_edit = Some(t.id.clone());
                    }
                    if kit::small_button(ui, "Add to this workflow", "Copy it into the open workflow") {
                        add = Some(t.id.clone());
                    }
                    if kit::small_button(ui, "Duplicate", "A new library tool starting from this one") {
                        dup = Some(t.id.clone());
                    }
                    if self.tool_ui.confirm_delete.as_deref() == Some(t.id.as_str()) {
                        ui.label(RichText::new("Workflows keep their copies.").size(11.0).color(pal().danger));
                        if kit::small_button(ui, "Yes, delete it", "") {
                            match self.library.delete(&t.id) {
                                Ok(None) => self.show_toast(format!("{} deleted from the library", t.id), now),
                                Ok(Some(dir)) => self.show_toast(format!("Your {} is deleted. The library now uses the one in {}", t.id, dir.display()), now),
                                Err(e) => self.show_toast(e, now),
                            }
                            self.tool_ui.confirm_delete = None;
                        }
                        if kit::small_button(ui, "Cancel", "") {
                            self.tool_ui.confirm_delete = None;
                        }
                    } else if kit::small_button(ui, "Delete…", "Remove it from the library") {
                        self.tool_ui.confirm_delete = Some(t.id.clone());
                    }
                });
            });
            ui.add_space(3.0);
        }
        if let Some(id) = add {
            self.add_library_tool(&id, now);
        }
        if let Some(id) = dup {
            if let Some(src) = self.library.get(&id).cloned() {
                let new = self.library.free_id(&format!("{}_copy", src.id));
                match self.library.save(&new, &src.def, &src.requires, unix_now()) {
                    Ok(_) => self.show_toast(format!("Duplicated as {new}"), now),
                    Err(e) => self.show_toast(e, now),
                }
            }
        }
        if let Some(id) = start_edit {
            if let Some(src) = self.library.get(&id) {
                self.tool_ui.editing = Some(Draft { id: id.clone(), def: src.def.clone(), requires: src.requires.join(", ") });
            }
        }
        self.draft_editor(ui, now);

        self.workflows_card(ui, now);

        // Starter tools
        kit::separator(ui);
        kit::section(ui, "Starter tools");
        kit::hint(ui, "Ready-made tools that come with Graphelier (read-only here). Duplicate one to make it yours, with a version of its own.");
        let mut starters: Vec<(String, ToolDef)> = vec![];
        for label in ToolDef::PRESETS.iter().skip(1).chain(ToolDef::PROJECT_PRESETS.iter()).chain(ToolDef::CODE_PRESETS.iter()) {
            let d = ToolDef::preset(label);
            starters.push((label.to_string(), d));
        }
        let mut take: Option<usize> = None;
        for (i, (label, d)) in starters.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&d.name).monospace().size(12.0).color(pal().ink));
                ui.label(RichText::new(label).size(11.0).color(pal().muted));
                if kit::small_button(ui, "Duplicate to My tools", "") {
                    take = Some(i);
                }
            });
        }
        if let Some(i) = take {
            let d = &starters[i].1;
            let id = self.library.free_id(&d.name);
            match self.library.save(&id, d, &infer_requires(&d.code), unix_now()) {
                Ok(_) => self.show_toast(format!("{id} is in your library now (v1)"), now),
                Err(e) => self.show_toast(e, now),
            }
        }

        // Package
        kit::separator(ui);
        kit::section(ui, "Tool package");
        let ok = self.library.tools.iter().filter(|t| toolpkg::usable_id(&t.id)).count();
        kit::hint(ui, &format!("The library as a Python package ({} {}, {ok} tool{}) that workflows in Package mode import from. Graphelier writes the folder; publishing it (git tag, your package index) is yours. Local runs build their own copy, so nothing has to be installed on this computer.", toolpkg::DIST, toolpkg::version(&self.library.tools), if ok == 1 { "" } else { "s" }));
        if kit::button(ui, "Build tool package…", false, false) && ok > 0 {
            if let Some(dir) = rfd::FileDialog::new().set_title("Where to write the graphelier-tools package").pick_folder() {
                let target = dir.join(toolpkg::DIST);
                match toolpkg::write(&target, &toolpkg::files(&self.library.tools)) {
                    Ok(n) => self.show_toast(format!("Wrote {n} files to {}", target.display()), now),
                    Err(e) => self.show_toast(e, now),
                }
            }
        }

        // Folders
        kit::separator(ui);
        kit::section(ui, "Library folders");
        match self.library.dirs.first() {
            Some(d) => kit::hint(ui, &format!("Saves go to {}. A folder can live in git: add it below and keep the tool files there.", d.display())),
            None => kit::hint(ui, "No settings folder was found on this system: the library lives in memory until Graphelier closes."),
        }
        let mut remove: Option<usize> = None;
        for (i, f) in self.config.tool_folders.clone().iter().enumerate() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(f).monospace().size(11.5).color(pal().ink));
                if kit::small_button(ui, "Remove", "Stop reading tools from this folder (nothing is deleted)") {
                    remove = Some(i);
                }
            });
        }
        let mut changed = false;
        if let Some(i) = remove {
            self.config.tool_folders.remove(i);
            changed = true;
        }
        ui.horizontal(|ui| {
            if kit::small_button(ui, "+ Add folder…", "Read library tools from another folder") {
                if let Some(dir) = rfd::FileDialog::new().set_title("Add a tool library folder").pick_folder() {
                    let s = dir.display().to_string();
                    if !self.config.tool_folders.contains(&s) {
                        self.config.tool_folders.push(s);
                        changed = true;
                    }
                }
            }
            if kit::small_button(ui, "Reload", "Read the folders again") {
                self.reload_library();
            }
        });
        if changed {
            self.save_config(now);
            self.reload_library();
        }
        for p in self.library.problems.clone() {
            ui.label(RichText::new(p).size(11.0).color(pal().danger));
        }
    }

    /// The *Workflows* section: the saved workflows Graphelier knows about and how their tool copies stand.
    fn workflows_card(&mut self, ui: &mut Ui, now: f64) {
        kit::separator(ui);
        kit::section(ui, "Workflows");
        kit::hint(ui, "The saved workflows you opened or saved here. A tool copy nobody edited can be brought up to the current version of its source (Graphelier's starter tools, or your library) in one click; an edited copy is never touched. The same from a terminal or in CI: graphlr --check-tools PATH, graphlr --update-tools PATH.");
        let rows = self.tool_ui.scan.as_ref().map(|c| c.rows.clone()).unwrap_or_default();
        let ready: Vec<std::path::PathBuf> = rows.iter().filter(|r| !r.open && r.scan.as_ref().is_ok_and(|s| s.updatable() > 0)).map(|r| r.path.clone()).collect();
        let count: usize = rows.iter().filter(|r| !r.open).filter_map(|r| r.scan.as_ref().ok()).map(Scan::updatable).sum();
        let (mut update_all, mut refresh, mut add) = (false, false, false);
        ui.horizontal_wrapped(|ui| {
            if count > 0 && kit::button(ui, &format!("Update all ({count})"), true, false) {
                update_all = true;
            }
            if kit::small_button(ui, "Refresh", "Read the workflows again") {
                refresh = true;
            }
            if kit::small_button(ui, "+ Add folder…", "Find the workflows in a folder (and the folders below it)") {
                add = true;
            }
        });
        if rows.is_empty() {
            kit::hint(ui, "No workflows yet: they are listed here once you open or save one, or add a folder.");
        }
        let (mut update_one, mut forget): (Option<std::path::PathBuf>, Option<String>) = (None, None);
        for r in &rows {
            kit::card(ui, |ui| {
                ui.horizontal_wrapped(|ui| match &r.scan {
                    Ok(s) => {
                        ui.label(RichText::new(&s.name).size(12.5).strong().semi(ui).color(pal().ink));
                        kit::chip(ui, &format!("{} linked tool{}", s.items.len(), if s.items.len() == 1 { "" } else { "s" }), pal().muted, pal().surface);
                        if s.outdated() > 0 {
                            kit::chip(ui, &format!("{} out of date", s.outdated()), pal().danger, pal().surface);
                        } else if !s.items.is_empty() {
                            kit::chip(ui, "up to date", pal().primary, pal().primary_soft);
                        }
                        if r.open {
                            kit::chip(ui, "open in a tab", pal().muted, pal().surface);
                        }
                    }
                    Err(e) => {
                        ui.label(RichText::new(e).size(11.5).color(pal().danger));
                    }
                });
                kit::hint(ui, &r.path.display().to_string());
                if let Ok(s) = &r.scan {
                    for i in s.items.iter().filter(|i| i.state != State::UpToDate).take(8) {
                        let what = match &i.state {
                            State::NewerInLibrary(n) => format!("{}: {} has v{n}", i.tool, i.origin),
                            State::BothChanged(n) => format!("{}: edited here, and {} has v{n}: compare it in the workflow", i.tool, i.origin),
                            State::EditedHere => format!("{}: edited here (kept as it is)", i.tool),
                            _ => format!("{}: {} not found on this computer", i.tool, i.origin),
                        };
                        kit::hint(ui, &what);
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    if r.scan.as_ref().is_ok_and(|s| s.updatable() > 0) {
                        if r.open {
                            kit::hint(ui, "Open in a tab: update it from its State & tools tab, or close it first.");
                        } else if kit::small_button(ui, "Update", "Replace the copies nobody edited") {
                            update_one = Some(r.path.clone());
                        }
                    }
                    if kit::small_button(ui, "Remove from list", "Forget this workflow here (nothing is deleted)") {
                        forget = Some(r.path.display().to_string());
                    }
                });
            });
            ui.add_space(3.0);
        }
        if update_all {
            self.update_workflows(&ready, now);
        }
        if let Some(p) = update_one {
            self.update_workflows(&[p], now);
        }
        if let Some(p) = forget {
            self.config.projects.retain(|x| *x != p);
            self.save_config(now);
        }
        if add {
            if let Some(dir) = rfd::FileDialog::new().set_title("Find Graphelier workflows in a folder").pick_folder() {
                let found = toolsync::find(&dir);
                let mut n = 0;
                for p in found.iter().rev() {
                    let s = std::fs::canonicalize(p).unwrap_or_else(|_| p.clone()).display().to_string();
                    n += usize::from(self.config.remember_project(&s));
                }
                if n > 0 {
                    self.save_config(now);
                }
                self.show_toast(if found.is_empty() { format!("No Graphelier workflow found in {}", dir.display()) } else { format!("{} workflow{} found in {}", found.len(), if found.len() == 1 { "" } else { "s" }, dir.display()) }, now);
            }
        }
        if refresh {
            self.tool_ui.scan = None;
        }
    }

    /// The editor of the library tool being changed (under the list).
    fn draft_editor(&mut self, ui: &mut Ui, now: f64) {
        let Some(mut d) = self.tool_ui.editing.take() else { return };
        let mut keep = true;
        let next = self.library.get(&d.id).map_or(1, |t| t.revision + 1);
        kit::card(ui, |ui| {
            ui.label(RichText::new(format!("Editing {} (saving makes v{next})", d.id)).size(12.0).strong().semi(ui).color(pal().ink));
            kit::field(ui, "Description (the model reads this)", &mut d.def.description, false);
            crate::toolparams::ui(ui, "draft", &mut d.def.params);
            kit::field(ui, "Returns", &mut d.def.returns, true);
            kit::code_area(ui, "Body", &mut d.def.code, 8);
            crate::toolparams::options_ui(ui, "draft", &mut d.def);
            kit::field(ui, "Environment variables it reads (comma separated)", &mut d.requires, true);
            ui.horizontal(|ui| {
                if kit::button(ui, &format!("Save as v{next}"), true, false) {
                    let req: Vec<String> = d.requires.split(',').map(|r| r.trim().to_string()).filter(|r| !r.is_empty()).collect();
                    match self.library.save(&d.id, &d.def, &req, unix_now()) {
                        Ok(t) => {
                            self.show_toast(format!("{} saved as v{}", d.id, t.revision), now);
                            keep = false;
                        }
                        Err(e) => self.show_toast(e, now),
                    }
                }
                if kit::button(ui, "Cancel", false, false) {
                    keep = false;
                }
            });
        });
        if keep {
            self.tool_ui.editing = Some(d);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings_tab::Page;
    use egui::{pos2, vec2, Rect};

    fn page_texts(app: &mut App) -> Vec<String> {
        let ctx = egui::Context::default();
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 3200.0))),
        ..Default::default()
    };
        let mut texts = vec![];
        for _ in 0..3 {
            let mut out = ctx.run_ui(input.clone(), |ui| {
                let r = Rect::from_min_max(pos2(0.0, 118.0), pos2(1440.0, 3180.0));
                app.settings_tab_ui(ui, r);
            });
            texts = out.shapes.iter().filter_map(|cs| if let egui::Shape::Text(t) = &cs.shape { Some(t.galley.text().to_string()) } else { None }).collect();
            out.textures_delta.clear();
        }
        texts
    }

    fn tool(code: &str) -> ToolDef {
        ToolDef { name: "read_it".into(), description: "Reads it".into(), params: "p: str".into(), returns: "str".into(), code: code.into(), origin: None,
        ..Default::default()
    }
    }

    #[test]
    fn environment_variables_are_found_in_the_code_without_the_apps_own_settings() {
        let code = "a = os.environ[\"PROJECT_TOKEN\"]\nb = os.environ.get('OTHER_VAR', '')\nc = os.getenv(\"PROJECT_TOKEN\")\nd = os.environ.get(\"GRAPHLR_SHELL_TIMEOUT\")\ne = os.environ[name]\n";
        assert_eq!(infer_requires(code), vec!["PROJECT_TOKEN".to_string(), "OTHER_VAR".to_string()]);
        assert!(infer_requires("return 1").is_empty());
    }

    #[test]
    fn a_tool_goes_to_the_library_comes_back_as_a_copy_and_follows_updates() {
        let mut app = App::new();
        app.library = Library::load(vec![]);
        app.graph.tools = vec![tool("return os.environ[\"TEAM_KEY\"]")];
        // save a tool of the workflow: v1, the copy now has an origin
        app.tool_act(0, ToolAct::SaveToLibrary, 0.0);
        let o = app.graph.tools[0].origin.clone().unwrap();
        assert_eq!((o.library.as_str(), o.version), ("read_it", 1));
        assert_eq!(app.library.get("read_it").unwrap().requires, vec!["TEAM_KEY".to_string()]);
        assert_eq!(toollib::state(&app.graph.tools[0], &app.library), Some(State::UpToDate));
        // editing the copy shows as edited; saving again is v2
        app.graph.tools[0].code = "return 'v2'".into();
        assert_eq!(toollib::state(&app.graph.tools[0], &app.library), Some(State::EditedHere));
        app.tool_act(0, ToolAct::SaveToLibrary, 0.0);
        assert_eq!(app.graph.tools[0].origin.as_ref().unwrap().version, 2);
        assert_eq!(app.library.get("read_it").unwrap().requires, vec!["TEAM_KEY".to_string()], "the requirements stay");
        // a second workflow takes it; the library moves on; the untouched copy can update, the edited one conflicts
        app.new_workflow(0.0);
        assert!(app.add_library_tool("read_it", 0.0));
        assert!(app.graph.env.iter().any(|v| v.name == "TEAM_KEY" && v.value.is_empty()), "the variable the tool reads is declared, with no value");
        let mut entry = app.library.get("read_it").unwrap().def.clone();
        entry.code = "return 'v3'".into();
        app.library.save("read_it", &entry, &["TEAM_KEY".into()], 5).unwrap();
        assert_eq!(toollib::state(&app.graph.tools[0], &app.library), Some(State::NewerInLibrary(3)));
        app.graph.tools[0].code = "return 'mine'".into();
        assert_eq!(toollib::state(&app.graph.tools[0], &app.library), Some(State::BothChanged(3)));
        app.tool_act(0, ToolAct::TakeLibrary, 0.0);
        assert_eq!((app.graph.tools[0].code.as_str(), toollib::state(&app.graph.tools[0], &app.library)), ("return 'v3'", Some(State::UpToDate)));
        // detach makes it ordinary; a name the library has is refused for a tool with no origin
        app.tool_act(0, ToolAct::Detach, 0.0);
        assert!(app.graph.tools[0].origin.is_none());
        app.tool_act(0, ToolAct::SaveToLibrary, 0.0);
        assert!(app.graph.tools[0].origin.is_none(), "read_it is taken in the library");
        // a second copy of the same library tool gets another name but keeps its origin
        assert!(app.add_library_tool("read_it", 0.0));
        assert_eq!(app.graph.tools.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), vec!["read_it", "read_it_2"]);
        assert_eq!(app.graph.tools[1].origin.as_ref().unwrap().library, "read_it");
        assert!(!app.add_library_tool("nothing", 0.0));
    }

    #[test]
    fn a_starter_tool_remembers_its_template_and_follows_it() {
        let mut app = App::new();
        app.library = Library::load(vec![]);
        let name = app.graph.add_tool_preset("Run shell");
        assert_eq!(app.graph.add_tool_preset("Current time"), "current_time");
        let now = crate::tooltpl::starter("graphelier:run_shell").unwrap();
        let o = app.graph.tools[0].origin.clone().expect("a template of Graphelier is linked");
        assert_eq!((name.as_str(), o.library.as_str(), o.version, o.hash.as_str()), ("run_shell", "graphelier:run_shell", now.rev, now.hash.as_str()));
        assert!(app.graph.tools[1].origin.is_none(), "a one-off preset is not a template");
        assert_eq!(toollib::state(&app.graph.tools[0], &app.library), Some(State::UpToDate));
        // a second copy is numbered and keeps its link; Package mode leaves starter copies inline
        assert_eq!(app.graph.add_tool_preset("Run shell"), "run_shell_2");
        assert_eq!(app.graph.tools[2].origin.as_ref().unwrap().library, "graphelier:run_shell");
        app.graph.settings.package_tools = true;
        assert!(toolpkg::package_tools(&app.graph).is_empty());
        app.graph.settings.package_tools = false;
        // a copy of an older version (taken when the template was different) can be updated
        let current = app.graph.tools[0].clone();
        app.graph.tools[0].code = "return 'an older template'".into();
        app.graph.tools[0].origin.as_mut().unwrap().hash = toollib::hash(&app.graph.tools[0]);
        app.graph.tools[0].origin.as_mut().unwrap().version = 1;
        assert_eq!(toollib::state(&app.graph.tools[0], &app.library), Some(State::NewerInLibrary(now.rev)));
        assert_eq!(short_note(&app.graph.tools[0], &app.library), Some(format!("v{} in Graphelier", now.rev)));
        app.tool_act(0, ToolAct::TakeLibrary, 0.0);
        assert_eq!(app.graph.tools[0], current, "updated to the template, name kept");
        // edited here: Revert takes the template again; saving keeps it as a library tool of its own
        app.graph.tools[1].code = "return 'mine'".into();
        app.graph.tools[1].name = "calc".into();
        app.graph.tools[0].code.push_str("\n# mine");
        assert_eq!(toollib::state(&app.graph.tools[0], &app.library), Some(State::EditedHere));
        app.tool_act(0, ToolAct::SaveToLibrary, 0.0);
        let saved = app.graph.tools[0].origin.clone().unwrap();
        assert_eq!((saved.library.as_str(), saved.version), ("run_shell", 1), "a library tool now, not a link to Graphelier");
        assert!(app.library.get("run_shell").unwrap().def.code.ends_with("# mine"));
        app.graph.tools[2].code.push_str("\n# mine too");
        app.tool_act(2, ToolAct::TakeLibrary, 0.0);
        assert_eq!(app.graph.tools[2].code, current.code);
        // a tool that has Graphelier's name but matches no shipped version: link it, compare, take Graphelier's
        app.graph.tools.push(ToolDef { code: "return 'my own run_shell'".into(), ..current.clone() });
        let k = app.graph.tools.len() - 1;
        app.graph.tools[k].origin = None;
        app.graph.tools[k].name = "run_shell".into();
        app.tool_act(k, ToolAct::LinkStarter, 0.0);
        assert_eq!(toollib::state(&app.graph.tools[k], &app.library), Some(State::BothChanged(now.rev)));
        assert!(app.tool_ui.diff.contains("run_shell"), "the comparison opens");
        app.tool_act(k, ToolAct::TakeLibrary, 0.0);
        assert_eq!(toollib::state(&app.graph.tools[k], &app.library), Some(State::UpToDate));
        // from a Graphelier that does not know the template (a newer one wrote the file): an ordinary tool
        app.graph.tools[k].origin.as_mut().unwrap().library = "relay:from_the_future".into();
        assert_eq!(toollib::state(&app.graph.tools[k], &app.library), Some(State::NotFound));
    }

    #[test]
    fn a_workflow_saved_before_tools_had_an_origin_is_linked_when_it_is_opened() {
        let lib = Library::load(vec![]);
        let g = crate::project::from_json(include_str!("../workflows/dev_pipeline.relay.json")).unwrap().graph;
        let templates: Vec<_> = g.tools.iter().filter(|t| crate::tooltpl::starter_named(&t.name).is_some()).collect();
        assert_eq!(templates.len(), 11, "the pipeline carries 11 of the project and code tools");
        for t in &templates {
            assert_eq!(t.origin.as_ref().map(|o| o.library.clone()), Some(format!("relay:{}", t.name)), "{}", t.name);
            // untouched copies: current, or behind a template that has moved on since the example was saved
            let st = toollib::state(t, &lib);
            assert!(matches!(st, Some(State::UpToDate | State::NewerInLibrary(_))), "{}: {st:?}", t.name);
        }
        assert!(g.tools.iter().filter(|t| crate::tooltpl::starter_named(&t.name).is_none()).all(|t| t.origin.is_none()), "the built-in copies are not templates");
        // the same for a project folder, and an edited copy stays unlinked
        let mut g2 = crate::project::from_json(include_str!("../workflows/dev_pipeline.relay.json")).unwrap().graph;
        g2.tools.iter_mut().for_each(|t| t.origin = None);
        g2.tools.iter_mut().find(|t| t.name == "grep").unwrap().code.push_str("\n# edited");
        let files = crate::projectdir::to_files(&g2, "w", "ws").unwrap();
        let back = crate::projectdir::from_files(&mut |p| Ok(files.get(p).cloned())).unwrap().loaded.graph;
        assert!(back.tools.iter().find(|t| t.name == "grep").unwrap().origin.is_none());
        assert!(back.tools.iter().find(|t| t.name == "read_file").unwrap().origin.is_some());
    }

    #[test]
    fn opening_a_workflow_brings_untouched_starter_copies_up_to_date_and_leaves_edited_ones() {
        let root = crate::safefs::test_dir().join("refresh");
        let _ = std::fs::remove_dir_all(&root);
        let lib = Library::load(vec![]);
        let stale = |g: &crate::model::Graph| g.tools.iter().filter(|t| matches!(toollib::state(t, &lib), Some(State::NewerInLibrary(_)))).map(|t| t.name.clone()).collect::<Vec<_>>();
        let code_tools = ["code_explore", "code_search", "code_calls", "code_tests"];
        let mut g = crate::project::from_json(include_str!("../workflows/dev_pipeline.relay.json")).unwrap().graph;
        crate::tooltpl::with_old(&mut g.tools, &code_tools);
        let old_json = crate::project::to_json(&g, "Flow", "");
        assert_eq!(stale(&g), code_tools, "the pipeline holds the four older code tools");
        // a copy the user changed stays as it is, and is not offered a silent update either
        g.tools.iter_mut().find(|t| t.name == "code_search").unwrap().code.push_str("\n# mine");
        let edited = g.tools.iter().find(|t| t.name == "code_search").unwrap().clone();

        // 1. a project folder
        let files = crate::projectdir::to_files(&g, "w", "ws").unwrap();
        let dir = root.join("proj");
        crate::projectdir::write_dir(&dir, &files, &Default::default()).unwrap();
        let mut app = App::new();
        app.open_folder(&dir, 1.0);
        assert!(app.open_error.is_none(), "{:?}", app.open_error);
        assert!(stale(&app.graph).is_empty(), "the three untouched ones were refreshed");
        let kept = app.graph.tools.iter().find(|t| t.name == "code_search").unwrap();
        assert_eq!(toollib::state(kept, &lib), Some(State::BothChanged(crate::tooltpl::rev("code_search"))), "the edited one is for the user to compare");
        assert_eq!(app.graph.tools.iter().find(|t| t.name == "code_search"), Some(&edited));
        for n in ["code_explore", "code_calls", "code_tests"] {
            let t = app.graph.tools.iter().find(|t| t.name == n).unwrap();
            assert_eq!(t.origin.as_ref().map(|o| o.version), Some(crate::tooltpl::rev(n)), "{n}");
            assert_eq!(t.code, crate::tooltpl::starter_named(n).unwrap().def.code, "{n}");
        }
        assert!(app.unsaved, "the refresh is a change the user can see in a diff, not a write behind their back");
        let toast = app.toast.clone().map(|(m, _, _)| m).unwrap_or_default();
        let moved = |n: &str| format!("{n} v1 → v{}", crate::tooltpl::rev(n));
        assert!(toast.contains(&moved("code_explore")) && toast.contains(&moved("code_tests")) && toast.contains("(unsaved)"), "{toast}");
        assert_eq!(std::fs::read_to_string(dir.join(crate::projectdir::MANIFEST)).unwrap(), files[crate::projectdir::MANIFEST], "the file on disk is untouched until Save");

        // 2. a single .relay.json file
        let file = root.join("flow.relay.json");
        std::fs::write(&file, &old_json).unwrap();
        let mut single = App::new();
        single.import_file(&file, 1.0);
        assert!(single.open_error.is_none() && single.unsaved && stale(&single.graph).is_empty(), "{:?}", single.open_error);
        // the single-file open shows the same sticky tip as the folder open
        assert!(single.toast.as_ref().is_some_and(|(m, _, s)| *s && m.starts_with("Updated ")), "{:?}", single.toast);

        // 3. a workflow that is already current opens as clean as before
        let mut clean = App::new();
        let files = crate::projectdir::to_files(&app.graph, "w", "ws").unwrap();
        let dir2 = root.join("clean");
        crate::projectdir::write_dir(&dir2, &files, &Default::default()).unwrap();
        clean.open_folder(&dir2, 1.0);
        assert!(!clean.unsaved, "nothing to refresh, nothing to save");
        assert!(!clean.toast.clone().map(|(m, _, _)| m).unwrap_or_default().contains("updated"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_library_page_lists_known_workflows_and_updates_them_in_one_go() {
        let root = crate::safefs::test_dir().join("wfcard");
        let _ = std::fs::remove_dir_all(&root);
        let mut g = crate::project::from_json(include_str!("../workflows/dev_pipeline.relay.json")).unwrap().graph;
        crate::tooltpl::with_old(&mut g.tools, &["code_explore", "code_search", "code_calls", "code_tests"]);
        let dir = root.join("proj");
        crate::projectdir::write_dir(&dir, &crate::projectdir::to_files(&g, "Pipeline", "").unwrap(), &Default::default()).unwrap();
        let mut app = App::new();
        assert!(app.config.projects.is_empty());
        app.config.projects = vec![dir.display().to_string(), root.join("gone").display().to_string()];
        app.open_settings(Some(Page::Tools));
        let t = page_texts(&mut app);
        let has = |t: &[String], s: &str| t.iter().any(|x| x == s);
        assert!(has(&t, "Workflows") && has(&t, "Update all (4)") && has(&t, "Pipeline") && has(&t, "4 out of date") && has(&t, "11 linked tools"), "{t:?}");
        assert!(t.iter().any(|x| x.contains(&format!("code_explore: graphelier:code_explore has v{}", crate::tooltpl::rev("code_explore")))), "{t:?}");
        assert!(t.iter().any(|x| x.contains("gone") && x.contains("couldn't")) || t.iter().any(|x| x.contains("gone")), "a missing workflow is listed with its path: {t:?}");
        // one click
        app.update_workflows(std::slice::from_ref(&dir), 1.0);
        assert!(app.toast.as_ref().is_some_and(|(m, _, _)| m.contains("Updated 4 tools in 1 workflow") && m.contains(&format!("code_tests v1 → v{}", crate::tooltpl::rev("code_tests")))), "{:?}", app.toast);
        let t = page_texts(&mut app);
        assert!(!t.iter().any(|x| x.starts_with("Update all")) && has(&t, "up to date"), "{t:?}");
        // opening a workflow puts it first in the list, and an open one is not updated behind its tab's back
        let mut other = App::new();
        other.open_folder(&dir, 2.0);
        assert_eq!(other.config.projects.len(), 1);
        assert!(other.config.projects[0].ends_with("proj"), "{:?}", other.config.projects);
        other.open_settings(Some(Page::Tools));
        let t = page_texts(&mut other);
        assert!(has(&t, "open in a tab"), "{t:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_origin_survives_saving_and_opening_a_project() {
        let mut lib = Library::load(vec![]);
        let v = lib.save("read_it", &tool("return 1"), &[], 1).unwrap();
        let mut g = crate::model::Graph::default();
        g.tools = vec![v.snapshot()];
        let single = crate::project::from_json(&crate::project::to_json(&g, "w", "ws")).unwrap();
        assert_eq!(single.graph.tools, g.tools);
        let files = crate::projectdir::to_files(&g, "w", "ws").unwrap();
        assert!(files[crate::projectdir::MANIFEST].contains("\"origin\""));
        let back = crate::projectdir::from_files(&mut |p| Ok(files.get(p).cloned())).unwrap();
        assert_eq!(back.loaded.graph.tools, g.tools);
        assert_eq!(toollib::state(&back.loaded.graph.tools[0], &lib), Some(State::UpToDate));
    }

    #[test]
    fn the_library_page_lists_tools_starters_and_folders_and_the_copy_row_says_what_changed() {
        let dir = crate::safefs::test_dir().join("toolpage");
        let _ = std::fs::remove_dir_all(&dir);
        let mut app = App::new();
        app.library = Library::load(vec![dir.clone()]);
        app.library.save("read_it", &tool("return 1"), &["TEAM_KEY".into()], 1).unwrap();
        app.open_settings(Some(Page::Tools));
        let t = page_texts(&mut app);
        let has = |s: &str| t.iter().any(|x| x == s);
        assert!(has("My tools") && has("Starter tools") && has("Tool package") && has("Build tool package…") && has("Library folders") && has("read_it") && has("v1") && has("TEAM_KEY"), "{t:?}");
        assert!(has("Add to this workflow") && has("Duplicate to My tools") && has("list_dir"), "{t:?}");
        // duplicate a starter, edit a tool
        app.tool_ui.editing = Some(Draft { id: "read_it".into(), def: tool("return 2"), requires: "TEAM_KEY".into() });
        let t = page_texts(&mut app);
        assert!(t.iter().any(|x| x.contains("saving makes v2")), "{t:?}");
        // the workflow's card
        app.graph.tools = vec![app.library.get("read_it").unwrap().snapshot()];
        app.graph.tools[0].code = "return 'mine'".into();
        app.tab = crate::app::Tab::StateSchema;
        app.state_page = crate::settings_view::StatePage::Tools;
        let ctx = egui::Context::default();
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 4000.0))),
        ..Default::default()
    };
        let mut texts = vec![];
        for _ in 0..3 {
            let mut out = ctx.run_ui(input.clone(), |ui| {
                let r = ui.max_rect();
                app.settings_view(ui, r);
            });
            texts = out.shapes.iter().filter_map(|cs| if let egui::Shape::Text(t) = &cs.shape { Some(t.galley.text().to_string()) } else { None }).collect::<Vec<_>>();
            out.textures_delta.clear();
        }
        assert!(texts.iter().any(|x| x == "from the library v1, edited here"), "{texts:?}");
        assert!(texts.iter().any(|x| x == "Package (graphelier_tools)") && texts.iter().any(|x| x == "Embed code"), "{texts:?}");
        assert!(texts.iter().any(|x| x == "Save to library as v2") && texts.iter().any(|x| x == "Revert") && texts.iter().any(|x| x == "Detach"), "{texts:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
