//! Graphelier's per-user settings file: `settings.json` in `config_dir()` (`GRAPHLR_CONFIG_DIR` overrides it), readable by
//! the current user only (mode 0600), because it holds secret values.
//!
//! **Version 2** (see `docs/SETTINGS_WINDOW_DESIGN.md`): a list of *profiles*.
//!
//! * The **definitions** (`VarDef`: name, secret flag, required, description) are one list for all profiles. In the
//!   file they sit in the first profile, *Default*, next to Default's own values.
//! * Every profile (Default included) gives each definition a [`Cell`] of its own, or none: **no cell is *Not set***,
//!   which passes nothing to a run and never falls back to Default's value. A new variable therefore starts Not set
//!   in every profile but the one it was typed in.
//! * A profile may also have variables of its own (`own`), which exist in that profile only.
//! * The file also keeps the interpreter list, what new workflows start with, the profile that was active last, the
//!   auto-stop limit, the appearance (Light / Dark / Auto) and the text size.
//!
//! A file without `version` is the old flat format (`env`, `run_mock`, `responses_api`, `loop_stop`); it is read as if
//! Default held those, and the next save writes version 2. Keys this build does not know are kept on every save, a
//! file that is not valid JSON or comes from a newer Graphelier is never overwritten.

use std::path::{Path, PathBuf};

use crate::brand;
use crate::env::EnvVar;
use crate::json::{self, obj, string, Value};
use crate::fonts::FontChoice;
use crate::theme::{Appearance, TextSize, TextWeight, Tint};

/// The file format this build writes.
pub const VERSION: u32 = 2;
/// Id of the Default profile (always the first one).
pub const DEFAULT_ID: &str = "default";

/// The keys of the file this build understands; every other top-level key is kept as it is.
const KNOWN: [&str; 26] = ["updates", "old_folder_told", "snap", "panels", "appearance", "tint", "ui_font", "code_font", "text_weight", "crisp_text", "text_size", "last_open_dir", "mcp_servers", "share_file", "projects", "tool_folders", "migrated", "version", "profiles", "active_profile", "interpreters", "defaults", "loop_stop", "env", "run_mock", "responses_api"];

/// What a profile says about one variable. A variable with no cell is *Not set* in that profile.
#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    /// The profile's own value; an empty one is a real value (it is passed as an empty string).
    Value(String),
    /// A live link to Default's cell (meaningless in Default itself).
    SameAsDefault,
    /// Read the variable from the environment Graphelier was started from.
    FromShell,
}

/// A variable every profile can give a value to.
#[derive(Clone, Debug, PartialEq)]
pub struct VarDef {
    pub name: String,
    /// Part of the definition, not of a cell: a profile can never turn a secret into a visible value.
    pub secret: bool,
    /// A Not set cell of a required variable counts as a gap.
    pub required: bool,
    pub description: String,
}

/// A variable that exists in one profile only.
#[derive(Clone, Debug, PartialEq)]
pub struct OwnVar {
    pub name: String,
    pub secret: bool,
    pub description: String,
    /// `None`: Not set. Never `SameAsDefault`.
    pub cell: Option<Cell>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub id: String,
    pub name: String,
    /// `Some(true)` runs with the offline mock model, `Some(false)` with real ones; `None`: as Default (and Default
    /// with `None`: never chosen, Mock).
    pub mock: Option<bool>,
    /// `"auto"`, an interpreter's id or a path; `None`: as Default.
    pub interpreter: Option<String>,
    pub responses_api: Option<bool>,
    /// One cell per definition that has one (no entry: Not set).
    pub cells: Vec<(String, Cell)>,
    pub own: Vec<OwnVar>,
}

impl Profile {
    fn blank(id: &str, name: &str) -> Self {
        Profile { id: id.into(), name: name.into(), mock: None, interpreter: None, responses_api: None, cells: vec![], own: vec![] }
    }

    pub fn cell(&self, name: &str) -> Option<&Cell> {
        self.cells.iter().find(|(n, _)| n == name).map(|(_, c)| c)
    }
}

/// A Python interpreter the user listed (Settings -> Python).
#[derive(Clone, Debug, PartialEq)]
pub struct Interpreter {
    pub id: String,
    pub label: String,
    pub path: String,
}

/// What a new workflow starts with (Settings -> New workflows). `None`: Graphelier's own default.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NewWorkflow {
    pub default_model: Option<String>,
    pub recursion_limit: Option<u32>,
    pub checkpointer: Option<bool>,
}

/// The panels beside the canvas. The widths are what the user dragged them to, within `LIBRARY` / `INSPECTOR`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Panels {
    pub library: bool,
    pub inspector: bool,
    pub library_w: f32,
    pub inspector_w: f32,
}

impl Panels {
    /// Narrowest and widest each panel can be.
    pub const LIBRARY: std::ops::RangeInclusive<f32> = 200.0..=420.0;
    pub const INSPECTOR: std::ops::RangeInclusive<f32> = 270.0..=640.0;

    fn from_json(v: &Value) -> Panels {
        let d = Panels::default();
        let width = |key: &str, range: std::ops::RangeInclusive<f32>, default: f32| v.get(key).and_then(Value::num).map_or(default, |n| (n as f32).clamp(*range.start(), *range.end()));
        Panels {
            library: !v.b("library_hidden"),
            inspector: !v.b("inspector_hidden"),
            library_w: width("library_w", Self::LIBRARY, d.library_w),
            inspector_w: width("inspector_w", Self::INSPECTOR, d.inspector_w),
        }
    }

    fn to_json(self) -> Value {
        obj(vec![
            ("library_hidden", Value::Bool(!self.library)),
            ("inspector_hidden", Value::Bool(!self.inspector)),
            ("library_w", json::num(self.library_w.round() as u32)),
            ("inspector_w", json::num(self.inspector_w.round() as u32)),
        ])
    }
}

impl Default for Panels {
    fn default() -> Panels {
        Panels { library: true, inspector: true, library_w: crate::app::LIBRARY_W, inspector_w: crate::app::INSPECTOR_W }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub defs: Vec<VarDef>,
    /// `profiles[0]` is Default.
    pub profiles: Vec<Profile>,
    /// Id of the profile new tabs start with (the one chosen last).
    pub active: String,
    pub interpreters: Vec<Interpreter>,
    pub defaults: NewWorkflow,
    /// Extra folders of the tool library, after the one in the settings folder (a folder can live in git).
    pub tool_folders: Vec<String>,
    /// Workflows opened or created here, most recent first (project folders and `.graphelier.json` files): the Tool library page
    /// looks at them to say which tools are out of date and to update them in one go. Paths only, never content.
    pub projects: Vec<String>,
    /// MCP servers kept on this computer (the **MCP library**, Settings > Team sharing): any workflow can take a copy, and they
    /// travel in a share file. Names of variables only, never a secret value (`mcp.rs`).
    pub mcp_servers: Vec<crate::mcp::McpServer>,
    /// The team's share file (Settings > Team sharing): the path last used to export to or import from, so a file kept in a
    /// shared folder or repository is one click away. Empty = none yet.
    pub share_file: String,
    /// The folder of the file or project opened last: the Open dialogs start there. Empty = none yet.
    pub last_open_dir: String,
    /// Stop a run when a node makes this many similar tool calls among its latest calls; `None`: never chosen.
    pub loop_stop: Option<u32>,
    /// Light, dark or whatever the system says (Settings -> General).
    pub appearance: Appearance,
    /// The colour family (Settings -> Appearance).
    pub tint: Tint,
    /// The fonts chosen in Settings -> Appearance.
    pub fonts: FontChoice,
    pub text_weight: TextWeight,
    /// Letters start on whole pixels (letter spacing: Crisp).
    pub crisp_text: bool,
    /// Settings -> Appearance.
    pub text_size: TextSize,
    /// The node library and the inspector of the Graph tab: shown or hidden, and how wide.
    pub panels: Panels,
    /// Blocks land on the canvas grid when dragged, added or pasted (the switch in the status bar).
    pub snap: bool,
    /// The settings came from the old flat format with variables in it: the Profiles page tells so until it is
    /// dismissed (kept in the file as `migrated`).
    pub from_v1: bool,
    /// The user was told once that an old settings folder with data in it is not used (`App::tell_about_folder`).
    pub old_folder_told: bool,
    /// Look for a new version of Graphelier once a day (Settings -> General, `update.rs`).
    pub update_auto: bool,
    /// When the last check that got an answer was, in seconds since 1970; 0: never.
    pub update_checked: u64,
    /// The newest version that check found.
    pub update_latest: String,
}

impl Default for Config {
    fn default() -> Self {
        Config { defs: vec![], profiles: vec![Profile::blank(DEFAULT_ID, "Default")], active: DEFAULT_ID.into(), interpreters: vec![], defaults: NewWorkflow::default(), tool_folders: vec![], projects: vec![], mcp_servers: vec![], share_file: String::new(), last_open_dir: String::new(), loop_stop: None, appearance: Appearance::Auto, tint: Tint::Violet, fonts: FontChoice::default(), text_weight: TextWeight::Standard, crisp_text: false, text_size: TextSize::default(), panels: Panels::default(), snap: true, from_v1: false, old_folder_told: false, update_auto: true, update_checked: 0, update_latest: String::new() }
    }
}

/// How many workflows the list of known projects keeps.
pub const MAX_PROJECTS: usize = 50;

impl Config {
    /// What `theme::apply` needs.
    pub fn look(&self) -> crate::theme::Look {
        crate::theme::Look { appearance: self.appearance, tint: self.tint, weight: self.text_weight, crisp: self.crisp_text }
    }

    /// Put `path` first in the list of known workflows. Returns whether the list changed.
    pub fn remember_project(&mut self, path: &str) -> bool {
        if self.projects.first().is_some_and(|p| p == path) {
            return false;
        }
        self.projects.retain(|p| p != path);
        self.projects.insert(0, path.to_string());
        self.projects.truncate(MAX_PROJECTS);
        true
    }
}

/// Where a value came from, for the Effective environment view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// The profile's own value (or its own variable).
    Profile,
    /// The profile links to Default's value.
    Default,
    /// Read from the environment Graphelier was started from.
    Shell,
}

/// How a profile starts.
pub enum Start<'a> {
    Blank,
    /// A snapshot of another profile's cells and settings.
    CopyOf(&'a str),
}

fn slug(s: &str) -> String {
    s.trim().to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>().split('-').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("-")
}

impl Config {
    pub fn profile(&self, id: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.id == id)
    }

    fn profile_mut(&mut self, id: &str) -> Option<&mut Profile> {
        self.profiles.iter_mut().find(|p| p.id == id)
    }

    pub fn def(&self, name: &str) -> Option<&VarDef> {
        self.defs.iter().find(|d| d.name == name)
    }

    /// The profile `id`, else the active one, else Default: the id of a profile that exists.
    pub fn existing(&self, id: &str) -> &str {
        if let Some(p) = self.profile(id) {
            &p.id
        } else if let Some(p) = self.profile(&self.active) {
            &p.id
        } else {
            DEFAULT_ID
        }
    }

    /// Replace every definition and Default's values by `vars` (a name with an empty value is Not set). For tests.
    #[cfg(test)]
    pub fn set_default_vars(&mut self, vars: &[EnvVar]) {
        self.defs.clear();
        self.profiles[0].cells.clear();
        for v in vars {
            if self.def(&v.name).is_none() {
                self.defs.push(VarDef { name: v.name.clone(), secret: v.secret, required: true, description: String::new() });
            }
            if !v.value.is_empty() {
                self.set_cell(DEFAULT_ID, &v.name, Some(Cell::Value(v.value.clone())));
            }
        }
    }

    // ---- variables ------------------------------------------------------------------------------

    /// The cell of `name` in profile `id` (shared or its own); `None` is Not set. In Default a link is Not set too.
    pub fn cell(&self, id: &str, name: &str) -> Option<&Cell> {
        let p = self.profile(id)?;
        let c = match p.cell(name) {
            Some(c) => Some(c),
            None => p.own.iter().find(|o| o.name == name).and_then(|o| o.cell.as_ref()),
        };
        c.filter(|c| !(id == DEFAULT_ID && **c == Cell::SameAsDefault))
    }

    /// Give `name` in profile `id` a state (`None`: Not set). A link in Default is Not set.
    pub fn set_cell(&mut self, id: &str, name: &str, cell: Option<Cell>) {
        let cell = cell.filter(|c| !(id == DEFAULT_ID && *c == Cell::SameAsDefault));
        let shared = self.def(name).is_some();
        let Some(p) = self.profile_mut(id) else { return };
        if shared {
            p.cells.retain(|(n, _)| n != name);
            if let Some(c) = cell {
                p.cells.push((name.to_string(), c));
            }
        } else if let Some(o) = p.own.iter_mut().find(|o| o.name == name) {
            o.cell = cell.filter(|c| *c != Cell::SameAsDefault);
        }
    }

    /// Add a variable that every profile can give a value to; it is Not set everywhere. A profile that already had
    /// a variable of its own with this name keeps its value as that profile's cell (and the secret flag of both).
    pub fn add_def(&mut self, name: &str, secret: bool, required: bool, description: &str) -> Result<(), String> {
        let name = name.trim();
        if !crate::env::valid_name(name) {
            return Err(format!("“{name}” is not a valid variable name (letters, digits, _)"));
        }
        if self.def(name).is_some() {
            return Err(format!("{name} is in the list already"));
        }
        let mut secret = secret;
        let mut moved: Vec<(String, Option<Cell>)> = vec![];
        for p in &mut self.profiles {
            if let Some(i) = p.own.iter().position(|o| o.name == name) {
                let o = p.own.remove(i);
                secret |= o.secret;
                moved.push((p.id.clone(), o.cell));
            }
        }
        self.defs.push(VarDef { name: name.to_string(), secret, required, description: description.to_string() });
        for (pid, cell) in moved {
            self.set_cell(&pid, name, cell);
        }
        Ok(())
    }

    /// Add a variable to one profile only (not Default: Default holds the shared list).
    pub fn add_own(&mut self, id: &str, name: &str, secret: bool) -> Result<(), String> {
        let name = name.trim();
        if id == DEFAULT_ID {
            return Err("Default holds the shared variables".to_string());
        }
        if !crate::env::valid_name(name) {
            return Err(format!("“{name}” is not a valid variable name (letters, digits, _)"));
        }
        if self.def(name).is_some() {
            return Err(format!("{name} is a shared variable already: give it a value in this profile"));
        }
        let Some(p) = self.profile_mut(id) else { return Err("no such profile".to_string()) };
        if p.own.iter().any(|o| o.name == name) {
            return Err(format!("{name} is in this profile already"));
        }
        p.own.push(OwnVar { name: name.to_string(), secret, description: String::new(), cell: None });
        Ok(())
    }

    /// Make a variable of one profile shared: Default lists it, this profile keeps its value, the others have it Not set.
    pub fn share_own(&mut self, id: &str, name: &str) -> Result<(), String> {
        let Some(p) = self.profile_mut(id) else { return Err("no such profile".to_string()) };
        let Some(i) = p.own.iter().position(|o| o.name == name) else { return Err(format!("{name} is not a variable of this profile")) };
        let o = p.own.remove(i);
        match self.add_def(name, o.secret, true, &o.description) {
            Ok(()) => {
                self.set_cell(id, name, o.cell);
                Ok(())
            }
            Err(e) => {
                if let Some(p) = self.profile_mut(id) {
                    p.own.insert(i.min(p.own.len()), o);
                }
                Err(e)
            }
        }
    }

    /// Names of the profiles that give `name` a state (what a delete or rename would reach).
    pub fn holders(&self, name: &str) -> Vec<String> {
        self.profiles.iter().filter(|p| p.cell(name).is_some()).map(|p| p.name.clone()).collect()
    }

    /// Remove a shared variable from every profile.
    pub fn remove_def(&mut self, name: &str) {
        self.defs.retain(|d| d.name != name);
        for p in &mut self.profiles {
            p.cells.retain(|(n, _)| n != name);
        }
    }

    pub fn remove_own(&mut self, id: &str, name: &str) {
        if let Some(p) = self.profile_mut(id) {
            p.own.retain(|o| o.name != name);
        }
    }

    /// Rename a shared variable in every profile.
    pub fn rename_def(&mut self, old: &str, new: &str) -> Result<(), String> {
        let new = new.trim();
        if old == new {
            return Ok(());
        }
        if !crate::env::valid_name(new) {
            return Err(format!("“{new}” is not a valid variable name (letters, digits, _)"));
        }
        if self.def(new).is_some() || self.profiles.iter().any(|p| p.own.iter().any(|o| o.name == new)) {
            return Err(format!("{new} exists already"));
        }
        for d in &mut self.defs {
            if d.name == old {
                d.name = new.to_string();
            }
        }
        for p in &mut self.profiles {
            for (n, _) in &mut p.cells {
                if n == old {
                    *n = new.to_string();
                }
            }
        }
        Ok(())
    }

    // ---- profiles -------------------------------------------------------------------------------

    /// Add a profile; returns its id. *Blank*: every cell Not set. *Copy of*: a snapshot of the other profile's
    /// settings and cells (later changes of the source do not follow).
    pub fn add_profile(&mut self, name: &str, start: Start) -> String {
        let name = if name.trim().is_empty() { "New profile" } else { name.trim() };
        let base = match slug(name) {
            s if s.is_empty() || s == DEFAULT_ID => "profile".to_string(),
            s => s,
        };
        let mut id = base.clone();
        let mut n = 2;
        while self.profile(&id).is_some() {
            id = format!("{base}-{n}");
            n += 1;
        }
        let mut p = Profile::blank(&id, name);
        if let Start::CopyOf(src) = start {
            if let Some(s) = self.profile(src) {
                p.mock = s.mock;
                p.interpreter = s.interpreter.clone();
                p.responses_api = s.responses_api;
                p.cells = s.cells.clone();
                p.own = s.own.clone();
            }
        }
        self.profiles.push(p);
        id
    }

    /// Remove a profile (never Default). If it was the active one, Default is.
    pub fn remove_profile(&mut self, id: &str) {
        if id == DEFAULT_ID {
            return;
        }
        self.profiles.retain(|p| p.id != id);
        if self.active == id {
            self.active = DEFAULT_ID.to_string();
        }
    }

    pub fn rename_profile(&mut self, id: &str, name: &str) {
        if let Some(p) = self.profile_mut(id) {
            if !name.trim().is_empty() {
                p.name = name.trim().to_string();
            }
        }
    }

    /// Link every Not set cell of a non-secret variable to Default's value. Returns the secret variables it left
    /// alone (they are linked one at a time).
    pub fn fill_from_default(&mut self, id: &str) -> Vec<String> {
        if id == DEFAULT_ID {
            return vec![];
        }
        let mut skipped = vec![];
        let todo: Vec<(String, bool)> = self.defs.iter().filter(|d| self.cell(id, &d.name).is_none() && self.cell(DEFAULT_ID, &d.name).is_some()).map(|d| (d.name.clone(), d.secret)).collect();
        for (name, secret) in todo {
            if secret {
                skipped.push(name);
            } else {
                self.set_cell(id, &name, Some(Cell::SameAsDefault));
            }
        }
        skipped
    }

    /// Required variables that profile `id` gives no value: Not set, or a link to a Default that has none.
    pub fn gaps(&self, id: &str) -> Vec<String> {
        self.defs
            .iter()
            .filter(|d| d.required)
            .filter(|d| match self.cell(id, &d.name) {
                None => true,
                Some(Cell::SameAsDefault) => self.cell(DEFAULT_ID, &d.name).is_none(),
                Some(_) => false,
            })
            .map(|d| d.name.clone())
            .collect()
    }

    // ---- what a profile sets ----------------------------------------------------------------------

    /// Mock (`true`) or Live of profile `id`: its own, else Default's, else Mock.
    pub fn mode_of(&self, id: &str) -> bool {
        self.profile(id).and_then(|p| p.mock).or(self.profiles[0].mock).unwrap_or(true)
    }

    pub fn responses_api_of(&self, id: &str) -> bool {
        self.profile(id).and_then(|p| p.responses_api).or(self.profiles[0].responses_api).unwrap_or(false)
    }

    /// The interpreter setting of profile `id`: its own, else Default's, else `"auto"`.
    pub fn interpreter_of(&self, id: &str) -> String {
        let own = self.profile(id).and_then(|p| p.interpreter.clone()).filter(|i| !i.trim().is_empty());
        own.or_else(|| self.profiles[0].interpreter.clone()).filter(|i| !i.trim().is_empty()).unwrap_or_else(|| "auto".to_string())
    }

    /// The value and origin of `name` in profile `id`, or `None` when it provides nothing. `shell` reads the
    /// environment Graphelier was started from.
    pub fn value_of(&self, id: &str, name: &str, shell: &dyn Fn(&str) -> Option<String>) -> Option<(String, Source)> {
        match self.cell(id, name)? {
            Cell::Value(v) => Some((v.clone(), Source::Profile)),
            Cell::FromShell => shell(name).map(|v| (v, Source::Shell)),
            Cell::SameAsDefault => match self.cell(DEFAULT_ID, name)? {
                Cell::Value(v) => Some((v.clone(), Source::Default)),
                Cell::FromShell => shell(name).map(|v| (v, Source::Shell)),
                Cell::SameAsDefault => None,
            },
        }
    }

    /// The variables profile `id` provides to a run (layer 2 of the effective environment). Not set contributes
    /// nothing and **never falls back to Default**. An unknown id provides nothing. The secret flag is the
    /// definition's.
    pub fn profile_vars(&self, id: &str, shell: &dyn Fn(&str) -> Option<String>) -> Vec<EnvVar> {
        if self.profile(id).is_none() {
            return vec![];
        }
        let mut out: Vec<EnvVar> = vec![];
        for d in &self.defs {
            if let Some((value, _)) = self.value_of(id, &d.name, shell) {
                out.push(EnvVar::new(&d.name, &value, d.secret));
            }
        }
        for o in self.profile(id).map_or(&[][..], |p| &p.own[..]) {
            let value = match &o.cell {
                Some(Cell::Value(v)) => Some(v.clone()),
                Some(Cell::FromShell) => shell(&o.name),
                _ => None,
            };
            if let Some(value) = value {
                out.push(EnvVar::new(&o.name, &value, o.secret));
            }
        }
        out
    }

    /// Every variable with a value in every profile, with its secret flag, for the scrubber: switching profiles
    /// can never expose a value an earlier run could have masked.
    pub fn scrub_vars(&self) -> Vec<EnvVar> {
        let mut out = vec![];
        for p in &self.profiles {
            for (name, cell) in &p.cells {
                match (cell, self.def(name)) {
                    (Cell::Value(v), Some(d)) => out.push(EnvVar::new(name, v, d.secret)),
                    // taken from the shell at run time: the value is only known there
                    (Cell::FromShell, Some(d)) => out.extend(crate::brand::shell(name).map(|v| EnvVar::new(name, &v, d.secret))),
                    _ => {}
                }
            }
            for o in &p.own {
                match &o.cell {
                    Some(Cell::Value(v)) => out.push(EnvVar::new(&o.name, v, o.secret)),
                    Some(Cell::FromShell) => out.extend(crate::brand::shell(&o.name).map(|v| EnvVar::new(&o.name, &v, o.secret))),
                    _ => {}
                }
            }
        }
        out
    }

    // ---- interpreters ---------------------------------------------------------------------------

    /// Add an interpreter to the list and return its id (made from the label, unique in the list).
    pub fn add_interpreter(&mut self, label: &str, path: &str) -> String {
        let base = match slug(label) {
            s if s.is_empty() || s == "auto" => "python".to_string(),
            s => s,
        };
        let mut id = base.clone();
        let mut n = 2;
        while self.interpreters.iter().any(|i| i.id == id) {
            id = format!("{base}-{n}");
            n += 1;
        }
        self.interpreters.push(Interpreter { id: id.clone(), label: label.trim().to_string(), path: path.trim().to_string() });
        id
    }

    /// Remove an interpreter; a profile that used it goes back to automatic.
    pub fn remove_interpreter(&mut self, id: &str) {
        self.interpreters.retain(|i| i.id != id);
        for p in &mut self.profiles {
            if p.interpreter.as_deref() == Some(id) {
                p.interpreter = None;
            }
        }
    }

    /// A copy without any secret value: for a settings file the user may share or keep in a repository.
    pub fn without_secrets(&self) -> Config {
        let mut c = self.clone();
        let secret = |name: &str, flag: bool| flag || crate::scrub::secret_name(name.trim());
        let secret_defs: Vec<String> = c.defs.iter().filter(|d| secret(&d.name, d.secret)).map(|d| d.name.clone()).collect();
        for p in &mut c.profiles {
            p.cells.retain(|(n, cell)| !(matches!(cell, Cell::Value(_)) && secret_defs.contains(n)));
            for o in &mut p.own {
                if secret(&o.name, o.secret) && matches!(o.cell, Some(Cell::Value(_))) {
                    o.cell = None;
                }
            }
        }
        c
    }

    // ---- reading and writing --------------------------------------------------------------------

    /// Read a settings document of either version. Anything unreadable is left out, never a panic.
    pub fn from_json(v: &Value) -> Config {
        let mut c = Config::default();
        let version = v.f("version", 1.0) as u32;
        c.from_v1 = v.b("migrated");
        c.old_folder_told = v.b("old_folder_told");
        c.appearance = Appearance::from_key(&v.s("appearance"));
        c.tint = Tint::from_key(&v.s("tint"));
        c.fonts = FontChoice { ui: v.s("ui_font"), code: v.s("code_font") };
        c.text_weight = TextWeight::from_key(&v.s("text_weight"));
        c.crisp_text = v.b("crisp_text");
        c.text_size = TextSize::from_key(&v.s("text_size"));
        c.panels = v.get("panels").map_or_else(Panels::default, Panels::from_json);
        c.snap = !matches!(v.get("snap"), Some(Value::Bool(false)));
        if let Some(u) = v.get("updates") {
            c.update_auto = u.get("auto").and_then(Value::bool).unwrap_or(true);
            c.update_checked = u.f("checked", 0.0) as u64;
            c.update_latest = u.s("latest");
        }
        c.loop_stop = v.get("loop_stop").and_then(Value::num).map(|n| n.clamp(0.0, 1000.0) as u32);
        if version < 2 {
            // The flat format of earlier versions: its variables and choices are Default's.
            for e in v.get("env").map_or(&[][..], Value::arr) {
                let name = e.s("name");
                if name.is_empty() || c.def(&name).is_some() {
                    continue;
                }
                // Nobody marked these required: a new profile must not start with a pile of warnings.
                c.defs.push(VarDef { name: name.clone(), secret: e.b("secret"), required: false, description: String::new() });
                if !e.s("value").is_empty() {
                    c.profiles[0].cells.push((name, Cell::Value(e.s("value"))));
                }
            }
            c.from_v1 = !c.defs.is_empty();
            c.profiles[0].mock = v.get("run_mock").and_then(Value::bool);
            c.profiles[0].responses_api = v.get("responses_api").and_then(Value::bool);
            return c;
        }
        for pv in v.get("profiles").map_or(&[][..], Value::arr) {
            let id = pv.s("id");
            if id.is_empty() {
                continue;
            }
            let is_default = id == DEFAULT_ID;
            if !is_default && c.profile(&id).is_some() {
                continue;
            }
            let mut p = if is_default { c.profiles[0].clone() } else { Profile::blank(&id, &pv.s("name")) };
            if !pv.s("name").is_empty() {
                p.name = pv.s("name");
            }
            p.mock = pv.get("mode").and_then(Value::str).map(|m| m != "live");
            p.interpreter = pv.get("interpreter").and_then(Value::str).map(str::to_string);
            p.responses_api = pv.get("responses_api").and_then(Value::bool);
            if is_default {
                for e in pv.get("variables").map_or(&[][..], Value::arr) {
                    let name = e.s("name");
                    if name.is_empty() || c.def(&name).is_some() {
                        continue;
                    }
                    c.defs.push(VarDef { name: name.clone(), secret: e.b("secret"), required: e.get("required").and_then(Value::bool).unwrap_or(true), description: e.s("description") });
                    if let Some(cell) = cell_from(e) {
                        p.cells.push((name, cell));
                    }
                }
            } else if let Some(Value::Obj(cells)) = pv.get("cells") {
                p.cells = cells.iter().filter_map(|(k, cv)| cell_from(cv).map(|cell| (k.clone(), cell))).collect();
            }
            p.own = pv
                .get("own")
                .map_or(&[][..], Value::arr)
                .iter()
                .filter(|o| !o.s("name").is_empty())
                .map(|o| OwnVar { name: o.s("name"), secret: o.b("secret"), description: o.s("description"), cell: cell_from(o).filter(|c| *c != Cell::SameAsDefault) })
                .collect();
            if is_default {
                c.profiles[0] = p;
            } else {
                c.profiles.push(p);
            }
        }
        c.interpreters = v
            .get("interpreters")
            .map_or(&[][..], Value::arr)
            .iter()
            .map(|i| Interpreter { id: i.s("id"), label: i.s("label"), path: i.s("path") })
            .filter(|i| !i.id.is_empty() && !i.path.is_empty())
            .collect();
        if let Some(d) = v.get("defaults") {
            c.defaults = NewWorkflow {
                default_model: d.get("default_model").and_then(Value::str).map(str::to_string).filter(|s| !s.trim().is_empty()),
                recursion_limit: d.get("recursion_limit").and_then(Value::num).map(|n| n.clamp(1.0, crate::model::MAX_RECURSION_LIMIT as f64) as u32),
                checkpointer: d.get("checkpointer").and_then(Value::bool),
            };
        }
        c.tool_folders = v.get("tool_folders").map_or(&[][..], Value::arr).iter().filter_map(|f| f.str().map(str::to_string)).filter(|f| !f.trim().is_empty()).collect();
        c.projects = v.get("projects").map_or(&[][..], Value::arr).iter().filter_map(|f| f.str().map(str::to_string)).filter(|f| !f.trim().is_empty()).take(MAX_PROJECTS).collect();
        c.mcp_servers = crate::mcp::list_from_json(v.get("mcp_servers"));
        c.share_file = v.s("share_file");
        c.last_open_dir = v.s("last_open_dir");
        let active = v.s("active_profile");
        if c.profile(&active).is_some() {
            c.active = active;
        }
        c
    }

    /// The version 2 document for this configuration (without any keys this build does not know).
    pub fn to_json(&self) -> Value {
        let profiles: Vec<Value> = self
            .profiles
            .iter()
            .map(|p| {
                let mut kv: Vec<(&str, Value)> = vec![("id", string(&p.id)), ("name", string(&p.name))];
                if let Some(m) = p.mock {
                    kv.push(("mode", string(if m { "mock" } else { "live" })));
                }
                if let Some(i) = &p.interpreter {
                    kv.push(("interpreter", string(i)));
                }
                if let Some(b) = p.responses_api {
                    kv.push(("responses_api", Value::Bool(b)));
                }
                if p.id == DEFAULT_ID {
                    let vars = self
                        .defs
                        .iter()
                        .map(|d| {
                            let mut e: Vec<(&str, Value)> = vec![("name", string(&d.name)), ("secret", Value::Bool(d.secret))];
                            if !d.required {
                                e.push(("required", Value::Bool(false)));
                            }
                            if !d.description.is_empty() {
                                e.push(("description", string(&d.description)));
                            }
                            e.extend(cell_to(p.cell(&d.name)));
                            obj(e)
                        })
                        .collect();
                    kv.push(("variables", Value::Arr(vars)));
                } else {
                    let cells = p.cells.iter().filter(|(n, _)| self.def(n).is_some()).map(|(k, c)| (k.clone(), obj(cell_to(Some(c))))).collect();
                    kv.push(("cells", Value::Obj(cells)));
                }
                if !p.own.is_empty() {
                    let own = p
                        .own
                        .iter()
                        .map(|o| {
                            let mut e: Vec<(&str, Value)> = vec![("name", string(&o.name)), ("secret", Value::Bool(o.secret))];
                            if !o.description.is_empty() {
                                e.push(("description", string(&o.description)));
                            }
                            e.extend(cell_to(o.cell.as_ref()));
                            obj(e)
                        })
                        .collect();
                    kv.push(("own", Value::Arr(own)));
                }
                obj(kv)
            })
            .collect();
        let mut items: Vec<(&str, Value)> = vec![("version", json::num(VERSION)), ("profiles", Value::Arr(profiles)), ("active_profile", string(&self.active))];
        if !self.interpreters.is_empty() {
            let list = self.interpreters.iter().map(|i| obj(vec![("id", string(&i.id)), ("label", string(&i.label)), ("path", string(&i.path))])).collect();
            items.push(("interpreters", Value::Arr(list)));
        }
        let d = &self.defaults;
        let mut dv: Vec<(&str, Value)> = vec![];
        if let Some(m) = &d.default_model {
            dv.push(("default_model", string(m)));
        }
        if let Some(n) = d.recursion_limit {
            dv.push(("recursion_limit", json::num(n)));
        }
        if let Some(b) = d.checkpointer {
            dv.push(("checkpointer", Value::Bool(b)));
        }
        if !dv.is_empty() {
            items.push(("defaults", obj(dv)));
        }
        if !self.projects.is_empty() {
            items.push(("projects", Value::Arr(self.projects.iter().map(|f| string(f)).collect())));
        }
        if !self.tool_folders.is_empty() {
            items.push(("tool_folders", Value::Arr(self.tool_folders.iter().map(|f| string(f)).collect())));
        }
        if !self.mcp_servers.is_empty() {
            items.push(("mcp_servers", crate::mcp::list_to_json(&self.mcp_servers)));
        }
        if !self.share_file.is_empty() {
            items.push(("share_file", string(&self.share_file)));
        }
        if !self.last_open_dir.is_empty() {
            items.push(("last_open_dir", string(&self.last_open_dir)));
        }
        if let Some(n) = self.loop_stop {
            items.push(("loop_stop", json::num(n)));
        }
        if self.appearance != Appearance::Auto {
            items.push(("appearance", string(self.appearance.key())));
        }
        if self.tint != Tint::Violet {
            items.push(("tint", string(self.tint.key())));
        }
        for (key, name) in [("ui_font", &self.fonts.ui), ("code_font", &self.fonts.code)] {
            if !name.is_empty() {
                items.push((key, string(name)));
            }
        }
        if self.text_weight != TextWeight::Standard {
            items.push(("text_weight", string(self.text_weight.key())));
        }
        if self.crisp_text {
            items.push(("crisp_text", Value::Bool(true)));
        }
        if self.text_size != TextSize::default() {
            items.push(("text_size", string(self.text_size.key())));
        }
        if self.panels != Panels::default() {
            items.push(("panels", self.panels.to_json()));
        }
        if !self.snap {
            items.push(("snap", Value::Bool(false)));
        }
        let mut updates: Vec<(&str, Value)> = vec![];
        if !self.update_auto {
            updates.push(("auto", Value::Bool(false)));
        }
        if self.update_checked > 0 {
            updates.push(("checked", Value::Num(self.update_checked as f64)));
            updates.push(("latest", string(&self.update_latest)));
        }
        if !updates.is_empty() {
            items.push(("updates", obj(updates)));
        }
        if self.from_v1 {
            items.push(("migrated", Value::Bool(true)));
        }
        if self.old_folder_told {
            items.push(("old_folder_told", Value::Bool(true)));
        }
        obj(items)
    }
}

/// The state an entry (or a cell object) describes: `value`, `same_as_default` or `from_shell`; none is Not set.
fn cell_from(v: &Value) -> Option<Cell> {
    if let Some(s) = v.get("value").and_then(Value::str) {
        Some(Cell::Value(s.to_string()))
    } else if v.b("same_as_default") {
        Some(Cell::SameAsDefault)
    } else if v.b("from_shell") {
        Some(Cell::FromShell)
    } else {
        None
    }
}

fn cell_to(c: Option<&Cell>) -> Vec<(&'static str, Value)> {
    match c {
        Some(Cell::Value(s)) => vec![("value", string(s))],
        Some(Cell::SameAsDefault) => vec![("same_as_default", Value::Bool(true))],
        Some(Cell::FromShell) => vec![("from_shell", Value::Bool(true))],
        None => vec![],
    }
}

// ---- the file ----------------------------------------------------------------------------------

/// Folder for the per-user settings: `~/.graphelier` on every system (`GRAPHLR_CONFIG_DIR` overrides it). Tests have
/// none unless they set the override, so that they never read or write the developer's own settings.
///
/// Earlier builds used other folders ([`old_config_dirs`]). One of them is still used while it holds the data and
/// `~/.graphelier` has none, so a move that failed or has not happened yet never makes the app start blank.
pub fn config_dir() -> Option<PathBuf> {
    if let Some(d) = config_override() {
        return Some(d);
    }
    if cfg!(test) {
        return None;
    }
    Some(choose_dir(home_dir()?.join(brand::HIDDEN), &old_config_dirs()))
}

fn choose_dir(new: PathBuf, old: &[PathBuf]) -> PathBuf {
    if holds_data(&new) {
        return new;
    }
    old.iter().find(|d| holds_data(d)).cloned().unwrap_or(new)
}

/// The settings folder the user names: `GRAPHLR_CONFIG_DIR`, else its old name `RELAY_CONFIG_DIR`.
fn config_override() -> Option<PathBuf> {
    ["GRAPHLR_CONFIG_DIR", "RELAY_CONFIG_DIR"].iter().find_map(|k| std::env::var_os(k).filter(|d| !d.is_empty())).map(PathBuf::from)
}

/// The user's home folder.
pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).filter(|h| !h.is_empty()).map(PathBuf::from)
}

/// Where earlier builds kept the settings, the latest first: `~/.relay`, and before that the system's application folder.
fn old_config_dirs() -> Vec<PathBuf> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    let system = if cfg!(target_os = "macos") {
        home_dir().map(|h| h.join("Library/Application Support/Relay"))
    } else if cfg!(windows) {
        var("APPDATA").map(|h| h.join("Relay"))
    } else {
        var("XDG_CONFIG_HOME").or_else(|| home_dir().map(|h| h.join(".config"))).map(|h| h.join("relay"))
    };
    home_dir().map(|h| h.join(brand::OLD_HIDDEN)).into_iter().chain(system).collect()
}

/// Whether `dir` holds settings, tools, unsaved runs or examples (it may hold only the Python environment).
fn holds_data(dir: &Path) -> bool {
    ["settings.json", "tools", "runs", "examples"].iter().any(|n| dir.join(n).exists())
}

/// What stays in an old folder: a Python environment has its own path written into its scripts, so it cannot be moved.
/// Graphelier does not use it. Its environment is always `~/.graphelier/venv` (`venv::dir_in`).
const STAYS: [&str; 3] = ["venv", "venv-install.log", "venv-requirements.txt"];

/// Move an old settings folder into `~/.graphelier`, once. Call before the window opens and before settings are read;
/// the command-line modes do not move anything (`config_dir` finds the old folder for them). `Ok(Some(folder))` names
/// an old folder that also holds data and is not used. An `Err` says why an old folder is still in use.
pub fn migrate_config_dir() -> Result<Option<PathBuf>, String> {
    if cfg!(test) || config_override().is_some() {
        return Ok(None);
    }
    home_dir().map_or(Ok(None), |home| migrate(&home.join(brand::HIDDEN), &old_config_dirs()))
}

fn migrate(new: &Path, old: &[PathBuf]) -> Result<Option<PathBuf>, String> {
    if !holds_data(new) {
        if let Some(from) = old.iter().find(|d| holds_data(d)) {
            move_config(from, new)?;
        }
    }
    Ok(old.iter().find(|d| holds_data(d)).cloned())
}

/// Move everything in `old` but `STAYS` into `new`, unless `new` already has data of its own (two sets are never
/// merged). Either all of it moves or nothing does. Renamed, not copied: a copy would leave a second set of secrets on
/// the disk. Paths in the settings that point into `old` follow.
fn move_config(old: &Path, new: &Path) -> Result<(), String> {
    if !holds_data(old) || holds_data(new) {
        return Ok(());
    }
    let fail = |e: std::io::Error| format!("couldn't move {} to {}, so the old folder stays in use: {e}", old.display(), new.display());
    let was = std::fs::canonicalize(old).map_err(fail)?;
    crate::safefs::private_dir(new).map_err(fail)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(new, std::fs::Permissions::from_mode(0o700)).map_err(fail)?;
    }
    let mut names: Vec<_> = std::fs::read_dir(old).map_err(fail)?.map(|e| e.map(|e| e.file_name())).collect::<Result<_, _>>().map_err(fail)?;
    names.retain(|n| !STAYS.iter().any(|s| n == s));
    // the settings first: if the computer stops half way, the next start has them and names what is left behind
    names.sort_by_key(|n| (n != "settings.json", n.clone()));
    let mut moved = vec![];
    for name in names {
        let to = new.join(&name);
        let done = if to.symlink_metadata().is_ok() { Err(std::io::Error::other(format!("{} is already there", to.display()))) } else { std::fs::rename(old.join(&name), &to) };
        if let Err(e) = done {
            for name in moved {
                let _ = std::fs::rename(new.join(&name), old.join(&name));
            }
            return Err(fail(e));
        }
        moved.push(name);
    }
    let _ = std::fs::remove_dir(old); // only when nothing had to stay
    let now = std::fs::canonicalize(new).map_err(|e| format!("moved the settings to {}, but couldn't read the folder: {e}", new.display()))?;
    let file = new.join("settings.json");
    if let Ok(text) = std::fs::read_to_string(&file) {
        if let Ok(mut v) = json::parse(&text) {
            if repath(&mut v, &[old, &was], &now) {
                crate::safefs::write_atomic(&file, json::to_string_pretty(&v).as_bytes(), Some(0o600)).map_err(|e| format!("moved the settings, but couldn't update the paths in {}: {e}", file.display()))?;
            }
        }
    }
    Ok(())
}

/// Point every path in `v` that lies in one of the `from` folders to the same place in `to`, except into what `STAYS`.
fn repath(v: &mut Value, from: &[&Path], to: &Path) -> bool {
    match v {
        Value::Str(s) => {
            let Some(rest) = from.iter().find_map(|f| Path::new(s.as_str()).strip_prefix(f).ok()) else { return false };
            if rest.components().next().is_some_and(|c| STAYS.iter().any(|s| c.as_os_str() == *s)) {
                return false;
            }
            *s = if rest.as_os_str().is_empty() { to.display().to_string() } else { to.join(rest).display().to_string() };
            true
        }
        Value::Arr(a) => a.iter_mut().fold(false, |hit, v| repath(v, from, to) | hit),
        Value::Obj(kv) => kv.iter_mut().fold(false, |hit, (_, v)| repath(v, from, to) | hit),
        _ => false,
    }
}

pub fn settings_path() -> Option<PathBuf> {
    config_dir().map(|d| d.join("settings.json"))
}

/// Read `path`; a missing or unreadable file is the empty configuration.
pub fn load_from(path: &Path) -> Config {
    std::fs::read_to_string(path).ok().and_then(|t| json::parse(&t).ok()).map(|v| Config::from_json(&v)).unwrap_or_default()
}

pub fn load() -> Config {
    settings_path().map(|p| load_from(&p)).unwrap_or_default()
}

/// Write `config` to `path` (version 2, mode 0600, through a temporary file). Keys of the existing file that this
/// build does not know are kept. A file that is not valid JSON, or that a newer Graphelier wrote, is left alone.
pub fn save_to(path: &Path, config: &Config) -> Result<(), String> {
    let mut items = match config.to_json() {
        Value::Obj(kv) => kv,
        _ => vec![],
    };
    if path.exists() {
        let text = std::fs::read_to_string(path).map_err(|e| format!("couldn't read {}: {e}", path.display()))?;
        let Ok(old) = json::parse(&text) else { return Err(format!("{} is not valid JSON; left unchanged", path.display())) };
        if old.f("version", 1.0) > f64::from(VERSION) {
            return Err(format!("{} was written by a newer Graphelier; left unchanged", path.display()));
        }
        if let Value::Obj(kv) = old {
            items.extend(kv.into_iter().filter(|(k, _)| !KNOWN.contains(&k.as_str())));
        }
    }
    if let Some(dir) = path.parent() {
        crate::safefs::private_dir(dir).map_err(|e| format!("couldn't create {}: {e}", dir.display()))?;
    }
    let text = json::to_string_pretty(&Value::Obj(items));
    crate::safefs::write_atomic(path, text.as_bytes(), Some(0o600)).map_err(|e| format!("couldn't write {}: {e}", path.display()))
}

/// Save to the settings file. Tests without a settings folder save nothing.
pub fn save(config: &Config) -> Result<(), String> {
    match settings_path() {
        Some(p) => save_to(&p, config),
        None if cfg!(test) => Ok(()),
        None => Err("no settings folder on this system".to_string()),
    }
}

/// Write a file only its owner can read (unix: 0600), through a random temporary file and a rename.
pub fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    crate::safefs::write_atomic(path, text.as_bytes(), Some(0o600))
}

/// `KEY=value` lines of a `.env` file: `export` prefixes, quotes and comments handled; lines that are not
/// assignments and names that are not valid are skipped.
pub fn parse_dotenv(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").map_or(line, str::trim_start);
        let Some((k, v)) = line.split_once('=') else { continue };
        let k = k.trim();
        if !crate::env::valid_name(k) {
            continue;
        }
        let v = v.trim();
        let value = match v.chars().next() {
            Some(q @ ('"' | '\'')) => match v[1..].find(q) {
                Some(end) => v[1..1 + end].to_string(),
                None => v[1..].to_string(),
            },
            // an unquoted value ends at a ` #` comment
            _ => v.split(" #").next().unwrap_or("").trim_end().to_string(),
        };
        match out.iter_mut().find(|(n, _)| n == k) {
            Some(slot) => slot.1 = value,
            None => out.push((k.to_string(), value)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let dir = crate::safefs::test_dir().join(format!("config-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn the_panels_are_saved_and_read_back_and_odd_widths_are_clamped() {
        let c = Config { panels: Panels { library: false, inspector: true, library_w: 300.0, inspector_w: 500.0 }, ..Config::default() };
        assert_eq!(Config::from_json(&c.to_json()).panels, c.panels);
        let odd = json::parse(r#"{"version": 2, "panels": {"library_w": 5, "inspector_w": 100000}}"#).expect("json");
        let p = Config::from_json(&odd).panels;
        assert_eq!((p.library, p.inspector, p.library_w, p.inspector_w), (true, true, 200.0, 640.0));
    }

    #[test]
    fn the_update_choice_and_the_last_check_are_kept() {
        assert!(Config::default().update_auto && Config::default().to_json().get("updates").is_none());
        let c = Config { update_auto: false, update_checked: 1_800_000_000, update_latest: "0.2.0".into(), ..Config::default() };
        assert_eq!(Config::from_json(&json::parse(&json::to_string_pretty(&c.to_json())).expect("json")), c);
        let odd = json::parse(r#"{"version": 2, "updates": {"auto": "no", "checked": -5}}"#).expect("json");
        assert!(Config::from_json(&odd).update_auto && Config::from_json(&odd).update_checked == 0);
    }

    #[test]
    fn switching_snap_off_is_saved_and_anything_else_means_on() {
        assert!(Config::default().snap && Config::default().to_json().get("snap").is_none(), "the usual choice is not written");
        let off = Config { snap: false, ..Config::default() };
        assert!(!Config::from_json(&off.to_json()).snap);
        let odd = json::parse(r#"{"version": 2, "snap": "maybe"}"#).expect("json");
        assert!(Config::from_json(&odd).snap);
    }

    #[test]
    fn the_text_size_is_saved_and_read_back_and_anything_else_means_the_standard_one() {
        assert!(Config::default().to_json().get("text_size").is_none(), "the standard size is not written");
        for t in TextSize::ALL {
            let c = Config { text_size: t, ..Config::default() };
            assert_eq!(Config::from_json(&c.to_json()).text_size, t);
        }
        let odd = json::parse(r#"{"version": 2, "text_size": "huge"}"#).expect("json");
        assert_eq!(Config::from_json(&odd).text_size, TextSize::Large);
    }

    #[test]
    fn fonts_and_text_choices_are_saved_and_read_back() {
        let plain = Config::default().to_json();
        assert!(["ui_font", "code_font", "text_weight", "crisp_text"].iter().all(|k| plain.get(k).is_none()), "the standard is not written");
        for w in TextWeight::ALL {
            let c = Config { fonts: FontChoice { ui: "Avenir Next".into(), code: "Menlo".into() }, text_weight: w, crisp_text: true, ..Config::default() };
            let back = Config::from_json(&c.to_json());
            assert_eq!((back.fonts, back.text_weight, back.crisp_text), (c.fonts, w, true));
        }
        let odd = json::parse(r#"{"version": 2, "ui_font": 7, "text_weight": "huge", "crisp_text": "yes"}"#).expect("json");
        let c = Config::from_json(&odd);
        assert_eq!((c.fonts, c.text_weight, c.crisp_text), (FontChoice::default(), TextWeight::Standard, false));
    }

    #[test]
    fn the_tint_is_saved_and_read_back_and_anything_else_means_violet() {
        assert!(Config::default().to_json().get("tint").is_none(), "the standard tint is not written");
        for t in Tint::ALL {
            let c = Config { tint: t, ..Config::default() };
            assert_eq!(Config::from_json(&c.to_json()).tint, t);
        }
        let odd = json::parse(r#"{"version": 2, "tint": "plaid"}"#).expect("json");
        assert_eq!(Config::from_json(&odd).tint, Tint::Violet);
    }

    #[test]
    fn the_appearance_is_saved_and_read_back_and_anything_else_means_auto() {
        assert_eq!(Config::default().appearance, Appearance::Auto);
        for a in Appearance::ALL {
            let c = Config { appearance: a, ..Config::default() };
            assert_eq!(Config::from_json(&c.to_json()).appearance, a);
        }
        let odd = json::parse(r#"{"version": 2, "appearance": "sepia"}"#).expect("json");
        assert_eq!(Config::from_json(&odd).appearance, Appearance::Auto);
    }

    /// `~/.relay` with settings that point into it and elsewhere, a tool and a Python environment.
    fn old_folder(base: &Path) -> (PathBuf, PathBuf) {
        let (old, new) = (base.join(".relay"), base.join(".graphelier"));
        std::fs::create_dir_all(old.join("examples/a")).unwrap();
        std::fs::create_dir_all(old.join("tools")).unwrap();
        std::fs::create_dir_all(old.join("venv/bin")).unwrap();
        std::fs::write(old.join("tools/t.json"), "{}").unwrap();
        std::fs::write(old.join("venv/bin/python"), "py").unwrap();
        std::fs::write(old.join("venv-install.log"), "log").unwrap();
        std::fs::write(old.join("venv-requirements.txt"), "langgraph\n").unwrap();
        let inside = |p: &str| old.join(p).display().to_string();
        let c = Config {
            projects: vec![inside("examples/a"), "/elsewhere".into()],
            tool_folders: vec![inside("tools"), "/team/tools".into()],
            share_file: inside("share.json"),
            interpreters: vec![Interpreter { id: "i1".into(), label: "own".into(), path: inside("venv/bin/python") }],
            ..Config::default()
        };
        save_to(&old.join("settings.json"), &c).unwrap();
        (old, new)
    }

    #[test]
    fn the_old_settings_folder_moves_once_and_its_paths_follow() {
        let base = tmp("move");
        let (old, new) = old_folder(&base);
        let system = base.join("system");
        assert_eq!(choose_dir(new.clone(), &[old.clone(), system.clone()]), old, "used where it is until it is moved");
        assert_eq!(migrate(&new, &[old.clone(), system.clone()]), Ok(None));
        assert_eq!(choose_dir(new.clone(), &[old.clone(), system.clone()]), new);
        assert!(new.join("tools/t.json").is_file() && new.join("examples/a").is_dir() && !holds_data(&old), "moved, not copied");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!((mode(&new), mode(&new.join("settings.json"))), (0o700, 0o600));
        }
        // the Python environment stays, with its files, and so does the path to it
        let mut left: Vec<String> = std::fs::read_dir(&old).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, ["venv", "venv-install.log", "venv-requirements.txt"]);
        let c = load_from(&new.join("settings.json"));
        assert_eq!(c.interpreters[0].path, old.join("venv/bin/python").display().to_string());
        let now = |p: &str| std::fs::canonicalize(&new).unwrap().join(p).display().to_string();
        assert_eq!(c.projects, [now("examples/a"), "/elsewhere".into()]);
        assert_eq!(c.tool_folders, [now("tools"), "/team/tools".into()]);
        assert_eq!(c.share_file, now("share.json"));
        // a second start has nothing to do
        assert_eq!(migrate(&new, &[old, system]), Ok(None));
        assert_eq!(load_from(&new.join("settings.json")), c);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn two_sets_of_settings_are_never_merged_and_the_unused_one_is_named() {
        let base = tmp("move-both");
        let (old, new) = old_folder(&base);
        save_to(&new.join("settings.json"), &Config { share_file: "/mine".into(), ..Config::default() }).unwrap();
        assert_eq!(migrate(&new, std::slice::from_ref(&old)), Ok(Some(old.clone())));
        assert_eq!(choose_dir(new.clone(), std::slice::from_ref(&old)), new);
        assert!(old.join("tools/t.json").is_file() && !new.join("tools").exists());
        assert_eq!(load_from(&new.join("settings.json")).share_file, "/mine");
        // told once: the choice is kept in the file
        let c = Config { old_folder_told: true, ..Config::default() };
        assert!(Config::from_json(&c.to_json()).old_folder_told && !Config::default().old_folder_told);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The folder of the builds before `~/.relay`, for someone who skipped those: it moves when `~/.relay` has no data
    /// (it may still hold the Python environment), and is left alone and named when it does.
    #[test]
    fn the_oldest_folder_moves_only_when_the_later_one_has_no_data() {
        let base = tmp("move-system");
        let (new, dot, system) = (base.join(".graphelier"), base.join(".relay"), base.join("system"));
        std::fs::create_dir_all(dot.join("venv")).unwrap();
        save_to(&system.join("settings.json"), &Config { share_file: "/s".into(), ..Config::default() }).unwrap();
        assert_eq!(migrate(&new, &[dot.clone(), system.clone()]), Ok(None));
        assert!(!system.exists() && dot.join("venv").is_dir());
        assert_eq!(load_from(&new.join("settings.json")).share_file, "/s");
        let base2 = tmp("move-system-2");
        let (old, new) = old_folder(&base2);
        let system = base2.join("system");
        std::fs::create_dir_all(system.join("tools")).unwrap();
        assert_eq!(migrate(&new, &[old.clone(), system.clone()]), Ok(Some(system.clone())));
        assert!(new.join("settings.json").is_file() && !holds_data(&old));
        // nothing anywhere: the new folder, and nothing is created
        let none = base2.join("none");
        assert_eq!((migrate(&none, &[]), choose_dir(none.clone(), &[old])), (Ok(None), none.clone()));
        assert!(!none.exists());
        let _ = (std::fs::remove_dir_all(&base), std::fs::remove_dir_all(&base2));
    }

    #[test]
    fn a_move_that_cannot_finish_leaves_the_old_folder_as_it_was() {
        let base = tmp("move-blocked");
        let (old, new) = old_folder(&base);
        let before = std::fs::read_to_string(old.join("settings.json")).unwrap();
        // the settings have moved already when `zz` turns out to be taken: they go back
        std::fs::write(old.join("zz"), "mine").unwrap();
        std::fs::create_dir_all(new.join("zz")).unwrap();
        let e = migrate(&new, std::slice::from_ref(&old)).unwrap_err();
        assert!(e.contains("already there") && e.contains("stays in use"), "{e}");
        assert_eq!(std::fs::read_to_string(old.join("settings.json")).unwrap(), before);
        assert!(old.join("tools/t.json").is_file() && old.join("examples/a").is_dir() && old.join("zz").is_file() && !holds_data(&new));
        assert_eq!(choose_dir(new.clone(), std::slice::from_ref(&old)), old, "the app does not start blank");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_may_not_be_changed_stays_in_use() {
        use std::os::unix::fs::PermissionsExt;
        let base = tmp("move-readonly");
        let (old, new) = old_folder(&base);
        std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o500)).unwrap();
        let got = migrate(&new, std::slice::from_ref(&old));
        std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o700)).unwrap();
        if let Err(e) = got { // root may rename anyway
            assert!(e.contains("stays in use"), "{e}");
            assert_eq!(choose_dir(new.clone(), std::slice::from_ref(&old)), old);
            assert!(!holds_data(&new) && old.join("tools/t.json").is_file());
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn known_workflows_are_kept_most_recent_first_capped_and_saved() {
        let mut c = Config::default();
        assert!(c.remember_project("/a") && c.remember_project("/b") && !c.remember_project("/b"));
        assert!(c.remember_project("/a"));
        assert_eq!(c.projects, ["/a", "/b"]);
        for i in 0..MAX_PROJECTS + 5 {
            c.remember_project(&format!("/p{i}"));
        }
        assert_eq!(c.projects.len(), MAX_PROJECTS);
        assert_eq!(c.projects[0], format!("/p{}", MAX_PROJECTS + 4));
        let dir = tmp("projects");
        let file = dir.join("settings.json");
        save_to(&file, &c).unwrap();
        assert_eq!(load_from(&file).projects, c.projects);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Default with five variables (one Not set), and a profile "work" with a cell of every state and an own variable.
    fn two_profiles() -> Config {
        let mut c = Config::default();
        c.set_default_vars(&[
            EnvVar::new("OPENAI_API_KEY", "sk-default", true),
            EnvVar::new("ANTHROPIC_API_KEY", "", true),
            EnvVar::new("LLM_MODEL", "openai:gpt-5", false),
            EnvVar::new("LLM_TIMEOUT", "120", false),
            EnvVar::new("LANGFUSE_HOST", "http://lf", false),
        ]);
        let id = c.add_profile("Anthropic (work)", Start::Blank);
        assert_eq!(id, "anthropic-work");
        c.set_cell(&id, "ANTHROPIC_API_KEY", Some(Cell::Value("sk-work".into())));
        c.set_cell(&id, "LLM_MODEL", Some(Cell::Value("anthropic:claude-sonnet-5-5".into())));
        c.set_cell(&id, "LLM_TIMEOUT", Some(Cell::SameAsDefault));
        c.set_cell(&id, "LANGFUSE_HOST", Some(Cell::FromShell));
        c.add_own(&id, "STRIPE_TEST_KEY", true).unwrap();
        c.set_cell(&id, "STRIPE_TEST_KEY", Some(Cell::Value("sk-stripe".into())));
        let p = c.profile_mut(&id).unwrap();
        p.mock = Some(false);
        p.interpreter = Some("conda-lg".into());
        c.interpreters.push(Interpreter { id: "conda-lg".into(), label: "conda langgraph".into(), path: "/opt/conda/bin/python".into() });
        c.active = id;
        c.loop_stop = Some(8);
        c
    }

    fn by_name(v: &[EnvVar]) -> Vec<(String, String, bool)> {
        let mut out: Vec<_> = v.iter().map(|e| (e.name.clone(), e.value.clone(), e.secret)).collect();
        out.sort();
        out
    }

    #[test]
    fn the_flat_settings_file_of_earlier_versions_becomes_the_default_profile() {
        let old = r#"{ "env": [{"name":"OPENAI_API_KEY","value":"sk-1","secret":true},{"name":"GRAPHLR_PROJECT_DIR","value":"/p","secret":false},{"name":"EMPTY","value":"","secret":false}],
                       "run_mock": false, "loop_stop": 5, "responses_api": true }"#;
        let c = Config::from_json(&json::parse(old).unwrap());
        assert_eq!(c.profiles.len(), 1);
        assert_eq!(c.defs.iter().map(|d| (d.name.as_str(), d.secret, d.required)).collect::<Vec<_>>(), vec![("OPENAI_API_KEY", true, false), ("GRAPHLR_PROJECT_DIR", false, false), ("EMPTY", false, false)]);
        assert_eq!(c.cell(DEFAULT_ID, "OPENAI_API_KEY"), Some(&Cell::Value("sk-1".into())));
        assert_eq!(c.cell(DEFAULT_ID, "EMPTY"), None, "an empty value was Not set");
        assert_eq!((c.mode_of(DEFAULT_ID), c.responses_api_of(DEFAULT_ID), c.loop_stop), (false, true, Some(5)));
        assert!(c.from_v1);
        assert!(!Config::from_json(&json::parse("{}").unwrap()).from_v1, "an empty file is nothing to tell about");
    }

    #[test]
    fn a_version_2_file_round_trips_every_profile_cell_own_variable_and_interpreter() {
        let mut c = two_profiles();
        c.defs[3].required = false;
        c.defs[3].description = "seconds".into();
        c.set_cell(DEFAULT_ID, "LLM_MODEL", Some(Cell::FromShell));
        c.set_cell(DEFAULT_ID, "LANGFUSE_HOST", Some(Cell::Value(String::new()))); // an empty value is a value
        let mut back = Config::from_json(&json::parse(&json::to_string_pretty(&c.to_json())).unwrap());
        // the order of a profile's cells carries no meaning (Default's follow the list of variables)
        for cfg in [&mut c, &mut back] {
            for p in &mut cfg.profiles {
                p.cells.sort_by(|a, b| a.0.cmp(&b.0));
            }
        }
        assert_eq!(back, c);
        assert_eq!(back.cell(DEFAULT_ID, "LANGFUSE_HOST"), Some(&Cell::Value(String::new())));
        assert_eq!(back.cell(DEFAULT_ID, "ANTHROPIC_API_KEY"), None);
    }

    #[test]
    fn saving_keeps_unknown_keys_drops_the_old_flat_ones_and_stays_private() {
        let dir = tmp("save");
        let path = dir.join("settings.json");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, r#"{ "env": [{"name":"A_KEY","value":"v-1","secret":true}], "run_mock": false, "future_setting": {"x": [1, 2]} }"#).unwrap();
        let mut c = load_from(&path);
        c.add_def("LLM_MODEL", false, true, "").unwrap();
        c.set_cell(DEFAULT_ID, "LLM_MODEL", Some(Cell::Value("m".into())));
        save_to(&path, &c).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        let v = json::parse(&text).unwrap();
        assert_eq!(v.f("version", 0.0), 2.0);
        assert!(v.get("future_setting").is_some(), "{text}");
        assert!(v.get("env").is_none() && v.get("run_mock").is_none(), "the flat keys were migrated: {text}");
        let again = load_from(&path);
        assert_eq!(again.defs.len(), 2);
        assert!(!again.mode_of(DEFAULT_ID));
        assert!(again.from_v1, "the notice about the migration stays until it is dismissed");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_damaged_or_newer_file_is_never_overwritten() {
        let dir = tmp("guard");
        let path = dir.join("settings.json");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, "{ not json").unwrap();
        assert!(save_to(&path, &Config::default()).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ not json");
        let newer = r#"{"version": 3, "profiles": []}"#;
        std::fs::write(&path, newer).unwrap();
        assert!(save_to(&path, &Config::default()).unwrap_err().contains("newer"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), newer);
        assert_eq!(load_from(&dir.join("missing.json")), Config::default(), "no file is the empty configuration");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_profile_provides_exactly_what_its_cells_say_and_never_falls_back_to_default() {
        let c = two_profiles();
        let shell = |k: &str| (k == "LANGFUSE_HOST").then(|| "http://from-shell".to_string());
        assert_eq!(by_name(&c.profile_vars("default", &shell)).len(), 4, "Default: its four values, the Not set one is left out");
        let work = by_name(&c.profile_vars("anthropic-work", &shell));
        assert_eq!(
            work,
            vec![
                ("ANTHROPIC_API_KEY".to_string(), "sk-work".to_string(), true),
                ("LANGFUSE_HOST".to_string(), "http://from-shell".to_string(), false),
                ("LLM_MODEL".to_string(), "anthropic:claude-sonnet-5-5".to_string(), false),
                ("LLM_TIMEOUT".to_string(), "120".to_string(), false), // same as Default
                ("STRIPE_TEST_KEY".to_string(), "sk-stripe".to_string(), true), // its own variable
            ]
        );
        assert!(!work.iter().any(|(n, _, _)| n == "OPENAI_API_KEY"), "Not set although Default has a value");
        assert!(!c.profile_vars("anthropic-work", &|_| None).iter().any(|v| v.name == "LANGFUSE_HOST"), "From shell with nothing in the shell");
        assert!(c.profile_vars("nope", &shell).is_empty());
        // a link follows Default, whatever Default's own state is
        let mut c2 = two_profiles();
        c2.set_cell(DEFAULT_ID, "LLM_TIMEOUT", Some(Cell::Value("30".into())));
        assert_eq!(c2.value_of("anthropic-work", "LLM_TIMEOUT", &shell), Some(("30".to_string(), Source::Default)));
        c2.set_cell(DEFAULT_ID, "LLM_TIMEOUT", Some(Cell::FromShell));
        assert_eq!(c2.value_of("anthropic-work", "LLM_TIMEOUT", &|_| Some("9".into())), Some(("9".to_string(), Source::Shell)));
        c2.set_cell(DEFAULT_ID, "LLM_TIMEOUT", None);
        assert_eq!(c2.value_of("anthropic-work", "LLM_TIMEOUT", &shell), None, "a link to nothing is nothing");
        // an empty value is a value; the secret flag is the definition's
        c2.set_cell("anthropic-work", "LANGFUSE_HOST", Some(Cell::Value(String::new())));
        assert!(c2.profile_vars("anthropic-work", &shell).iter().any(|v| v.name == "LANGFUSE_HOST" && v.value.is_empty()));
        assert!(c2.profile_vars("anthropic-work", &shell).iter().any(|v| v.name == "ANTHROPIC_API_KEY" && v.secret));
    }

    #[test]
    fn a_variable_added_in_default_is_not_set_elsewhere_and_counts_as_a_gap_only_when_required() {
        let mut c = two_profiles();
        c.add_def("NEW_KEY", true, true, "a new one").unwrap();
        c.add_def("NICE_TO_HAVE", false, false, "").unwrap();
        c.set_cell(DEFAULT_ID, "NEW_KEY", Some(Cell::Value("v".into())));
        assert_eq!(c.cell("anthropic-work", "NEW_KEY"), None);
        let gaps = c.gaps("anthropic-work");
        assert!(gaps.contains(&"NEW_KEY".to_string()) && gaps.contains(&"OPENAI_API_KEY".to_string()) && !gaps.contains(&"NICE_TO_HAVE".to_string()), "{gaps:?}");
        assert!(c.gaps(DEFAULT_ID).contains(&"ANTHROPIC_API_KEY".to_string()), "Default has gaps of its own");
        assert!(!c.gaps(DEFAULT_ID).contains(&"NEW_KEY".to_string()));
        // a link to a Default that has no value is still a gap
        c.set_cell("anthropic-work", "OPENAI_API_KEY", Some(Cell::SameAsDefault));
        assert!(!c.gaps("anthropic-work").contains(&"OPENAI_API_KEY".to_string()));
        c.set_cell(DEFAULT_ID, "OPENAI_API_KEY", None);
        assert!(c.gaps("anthropic-work").contains(&"OPENAI_API_KEY".to_string()));
        assert!(c.add_def("NEW_KEY", false, true, "").is_err() && c.add_def("bad name", false, true, "").is_err());
    }

    #[test]
    fn own_variables_are_local_until_shared_and_merge_with_a_later_shared_one() {
        let mut c = two_profiles();
        let other = c.add_profile("Other", Start::Blank);
        assert!(c.def("STRIPE_TEST_KEY").is_none() && c.cell(&other, "STRIPE_TEST_KEY").is_none(), "local to its profile");
        assert!(c.add_own(DEFAULT_ID, "X", false).is_err() && c.add_own("anthropic-work", "STRIPE_TEST_KEY", false).is_err() && c.add_own("anthropic-work", "LLM_MODEL", false).is_err());
        // another profile owns the same name
        c.add_own(&other, "STRIPE_TEST_KEY", false).unwrap();
        c.set_cell(&other, "STRIPE_TEST_KEY", Some(Cell::Value("sk-other".into())));
        c.share_own("anthropic-work", "STRIPE_TEST_KEY").unwrap();
        let d = c.def("STRIPE_TEST_KEY").unwrap();
        assert!(d.secret && d.required);
        assert_eq!(c.cell("anthropic-work", "STRIPE_TEST_KEY"), Some(&Cell::Value("sk-stripe".into())), "the profile keeps its value");
        assert_eq!(c.cell(&other, "STRIPE_TEST_KEY"), Some(&Cell::Value("sk-other".into())), "the same name in another profile merged with it");
        assert_eq!(c.cell(DEFAULT_ID, "STRIPE_TEST_KEY"), None, "Default gets the definition, not a value");
        assert!(c.profile("anthropic-work").unwrap().own.is_empty() && c.profile(&other).unwrap().own.is_empty());
    }

    #[test]
    fn rename_and_delete_reach_every_profile_and_name_who_holds_a_value() {
        let mut c = two_profiles();
        assert_eq!(c.holders("LLM_MODEL"), vec!["Default".to_string(), "Anthropic (work)".to_string()]);
        c.rename_def("LLM_MODEL", "MODEL_NAME").unwrap();
        assert_eq!(c.cell("anthropic-work", "MODEL_NAME"), Some(&Cell::Value("anthropic:claude-sonnet-5-5".into())));
        assert!(c.rename_def("MODEL_NAME", "LLM_TIMEOUT").is_err() && c.rename_def("MODEL_NAME", "1bad").is_err());
        c.remove_def("MODEL_NAME");
        assert!(c.def("MODEL_NAME").is_none() && c.holders("MODEL_NAME").is_empty());
        c.remove_own("anthropic-work", "STRIPE_TEST_KEY");
        assert!(c.profile("anthropic-work").unwrap().own.is_empty());
    }

    #[test]
    fn new_profiles_start_blank_or_as_a_snapshot_and_default_cannot_be_removed() {
        let mut c = two_profiles();
        let blank = c.add_profile("Staging", Start::Blank);
        assert!(c.profile_vars(&blank, &|_| None).is_empty());
        let copy = c.add_profile("Work copy", Start::CopyOf("anthropic-work"));
        assert_eq!(c.cell(&copy, "ANTHROPIC_API_KEY"), Some(&Cell::Value("sk-work".into())));
        assert!(!c.mode_of(&copy), "settings are copied too");
        c.set_cell("anthropic-work", "ANTHROPIC_API_KEY", Some(Cell::Value("changed".into())));
        assert_eq!(c.cell(&copy, "ANTHROPIC_API_KEY"), Some(&Cell::Value("sk-work".into())), "a snapshot does not follow");
        let dcopy = c.add_profile("Default copy", Start::CopyOf(DEFAULT_ID));
        assert_eq!(c.cell(&dcopy, "OPENAI_API_KEY"), Some(&Cell::Value("sk-default".into())), "a copy of Default has Default's values as its own");
        // ids are unique and never "default"
        assert_eq!(c.add_profile("Default", Start::Blank), "profile");
        assert_eq!(c.add_profile("Staging", Start::Blank), "staging-2");
        c.active = blank.clone();
        c.remove_profile(&blank);
        assert_eq!(c.active, DEFAULT_ID);
        c.remove_profile(DEFAULT_ID);
        assert_eq!(c.profiles[0].id, DEFAULT_ID);
        assert_eq!(c.existing("gone"), DEFAULT_ID);
    }

    #[test]
    fn fill_from_default_links_plain_variables_only_and_names_the_secrets_it_skipped() {
        let mut c = two_profiles();
        let p = c.add_profile("Staging", Start::Blank);
        let skipped = c.fill_from_default(&p);
        assert_eq!(skipped, vec!["OPENAI_API_KEY".to_string()], "Default has a value for it, it is secret");
        assert_eq!(c.cell(&p, "LLM_MODEL"), Some(&Cell::SameAsDefault));
        assert_eq!(c.cell(&p, "LANGFUSE_HOST"), Some(&Cell::SameAsDefault));
        assert_eq!(c.cell(&p, "ANTHROPIC_API_KEY"), None, "nothing to link to: Default has none either");
        assert_eq!(c.cell(&p, "OPENAI_API_KEY"), None);
        assert!(c.fill_from_default(DEFAULT_ID).is_empty());
    }

    #[test]
    fn the_scrubber_gets_the_values_of_every_profile_with_their_secret_flags() {
        let c = two_profiles();
        let secrets = crate::scrub::secret_values(&c.scrub_vars(), &[]);
        for s in ["sk-default", "sk-work", "sk-stripe"] {
            assert!(secrets.iter().any(|v| v == s), "{s} must be masked even while another profile is selected: {secrets:?}");
        }
    }

    #[test]
    fn mcp_servers_and_the_share_file_are_kept_in_the_settings() {
        let mut c = Config::default();
        assert!(!json::to_string_pretty(&c.to_json()).contains("mcp_servers"));
        let mut s = crate::mcp::McpServer::new("files");
        s.command = "npx".into();
        c.mcp_servers = vec![s];
        c.share_file = "/team/relay-share.json".into();
        let back = Config::from_json(&json::parse(&json::to_string_pretty(&c.to_json())).unwrap());
        assert_eq!((back.mcp_servers, back.share_file), (c.mcp_servers, c.share_file));
    }

    #[test]
    fn the_export_without_secrets_keeps_the_plain_values() {
        let c = two_profiles().without_secrets();
        let text = json::to_string(&c.to_json());
        assert!(!text.contains("sk-"), "{text}");
        assert!(text.contains("openai:gpt-5") && text.contains("anthropic:claude-sonnet-5-5") && text.contains("OPENAI_API_KEY"), "{text}");
    }

    #[test]
    fn what_a_profile_sets_falls_back_to_default() {
        let mut c = two_profiles();
        assert!(!c.mode_of("anthropic-work") && c.mode_of(DEFAULT_ID), "work is Live, Default has never chosen: Mock");
        let p = c.add_profile("P", Start::Blank);
        c.profile_mut(DEFAULT_ID).unwrap().mock = Some(false);
        c.profile_mut(DEFAULT_ID).unwrap().responses_api = Some(true);
        assert!(!c.mode_of(&p) && c.responses_api_of(&p));
        assert_eq!(c.interpreter_of(&p), "auto");
        c.profile_mut(DEFAULT_ID).unwrap().interpreter = Some("conda-lg".into());
        assert_eq!(c.interpreter_of(&p), "conda-lg");
        c.remove_interpreter("conda-lg");
        assert_eq!(c.interpreter_of(&p), "auto");
        assert_eq!(c.interpreter_of("anthropic-work"), "auto", "a removed interpreter is forgotten everywhere");
    }

    #[test]
    fn the_active_profile_must_exist_and_default_is_always_first() {
        let c = Config::from_json(&json::parse(r#"{"version":2,"active_profile":"gone","profiles":[{"id":"x","name":"X","cells":{}}]}"#).unwrap());
        assert_eq!((c.profiles[0].id.as_str(), c.profiles[1].id.as_str(), c.active.as_str()), (DEFAULT_ID, "x", DEFAULT_ID));
        let c = Config::from_json(&json::parse("[]").unwrap());
        assert_eq!(c, Config::default());
    }

    #[test]
    fn env_files_are_read_line_by_line() {
        let text = "# comment\n\nOPENAI_API_KEY=sk-1\nexport LLM_MODEL=\"openai:gpt-5\"  # model\nPLAIN=a b # note\nQUOTED='x y'\nEMPTY=\nbad name=1\nnot an assignment\nOPENAI_API_KEY=sk-2\n";
        let got = parse_dotenv(text);
        assert_eq!(
            got,
            vec![("OPENAI_API_KEY".to_string(), "sk-2".to_string()), ("LLM_MODEL".to_string(), "openai:gpt-5".to_string()), ("PLAIN".to_string(), "a b".to_string()), ("QUOTED".to_string(), "x y".to_string()), ("EMPTY".to_string(), String::new())]
        );
    }
}
