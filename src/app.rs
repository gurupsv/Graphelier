//! Application state and top-level layout.

use std::path::{Path, PathBuf};

use egui::{pos2, vec2, Align2, CursorIcon, Id, Key, Modifiers, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};

use crate::docs::{blank_graph, Doc};
use crate::env::EnvVar;
use crate::model::{Graph, Kind, NodeId};
use crate::runview::RunState;
use crate::theme::*;

/// The row of document tabs and file buttons.
pub const DOCTABS_H: f32 = 46.0;
/// The row of views and run controls.
pub const TABS_H: f32 = 46.0;
pub const STATUS_H: f32 = 28.0;
pub const LIBRARY_W: f32 = 248.0;
pub const INSPECTOR_W: f32 = 306.0;
/// What the canvas keeps when the panels beside it are wide.
const CANVAS_MIN_W: f32 = 360.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sel {
    None,
    Node(NodeId),
    Edge(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tab {
    Graph,
    StateSchema,
    RunHistory,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Select,
    Pan,
    Connect,
    AddNode,
}

/// An action waiting for a confirmation.
#[derive(Clone, Debug)]
pub enum Pending {
    /// Close tab `i`, which has unsaved changes.
    Close(usize),
    /// Close the window while some tabs have unsaved changes.
    Quit,
}

pub struct NodeDrag {
    pub id: NodeId,
    pub start: Pos2,
    pub acc: Vec2,
    /// The other selected nodes, moving with it, and where they started.
    pub others: Vec<(NodeId, Pos2)>,
}

#[derive(Clone, Copy)]
pub struct Connecting {
    pub from: NodeId,
    pub port: usize,
}

pub struct App {
    /// Open workflows; the slot at `active` is a placeholder (that document lives in the fields below).
    pub docs: Vec<Doc>,
    pub active: usize,
    /// Environment variables for every run (stored in the per-user settings file).
    /// Graphelier's per-user settings (`settings.json`); the Global variables of State & tools are the Default profile's.
    pub config: crate::config::Config,
    /// The profile this tab runs with (id; the one chosen last when the tab was opened). Session only.
    pub profile: String,
    pub graph: Graph,
    pub workflow_name: String,
    pub workspace: String,
    pub insp_tab: usize,
    pub sel: Sel,
    /// The selection when it is more than the node in `sel` (see `select.rs`).
    pub group: Vec<NodeId>,
    /// What was copied last (any tab can paste it).
    pub clip: Option<crate::select::Clip>,
    /// Where a Shift+drag selection box started (screen).
    pub box_from: Option<Pos2>,
    /// Where the canvas was drawn last (to place a paste under the pointer).
    pub canvas_rect: Rect,
    /// The "Find node" box over the canvas, while it is open: what is typed in it.
    pub find: Option<String>,
    pub tab: Tab,
    pub tool: Tool,
    /// Canvas pan in screen pixels, relative to the canvas top-left.
    pub pan: Vec2,
    pub zoom: f32,
    pub search: String,
    pub inspector_open: bool,
    pub library_open: bool,
    /// Tools folded to one line on the State & tools tab (by name; built-ins as `built-in:<name>`).
    pub tools_folded: std::collections::HashSet<String>,
    /// The page of the State & tools tab that is shown.
    pub state_page: crate::settings_view::StatePage,
    /// The tool library (phase 4) and the UI state of its page and of the tool cards.
    pub library: crate::toollib::Library,
    pub tool_ui: crate::toolpage::ToolUi,
    /// Run History: ids of the saved runs ticked for deletion, and whether "Delete" waits for a second click (UI only).
    pub hist_sel: std::collections::HashSet<String>,
    pub hist_confirm: bool,
    pub node_drag: Option<NodeDrag>,
    pub connecting: Option<Connecting>,
    pub lib_drag: Option<Kind>,
    /// How far down the node library's list is scrolled, in points, and the search it was last drawn
    /// for, so a new search starts at the top (UI only, not saved).
    pub lib_scroll: f32,
    pub lib_query: String,
    /// The toast on screen: its text, when it expires (`f64::INFINITY` for a sticky one, which stays until the × is clicked)
    /// and whether it is sticky.
    pub toast: Option<(String, f64, bool)>,
    /// The project a sticky tip is about: its `project_path` when the tip was raised. Closing that project's tab clears it.
    pub tip_project: Option<PathBuf>,
    pub last_edit: Option<f64>,
    /// Undo / redo of the active tab's graph (per tab: `Doc::history`).
    pub history: crate::undo::History,
    /// Zoom limit for a one-shot fit-to-view on the next canvas frame (set after an import).
    pub pending_fit: Option<f32>,
    /// The lines of the graph on screen, kept until a card moves.
    pub routes: crate::route::Cache,
    /// After Auto-layout: the other direction of flow, when the graph would fit larger that way.
    pub direction_offer: Option<crate::canvas::DirectionOffer>,
    /// Edits since the last import / export.
    pub unsaved: bool,
    /// An action waiting for the "discard changes?" confirmation.
    pub pending: Option<Pending>,
    /// The user chose to discard unsaved changes and quit: the next close request goes through.
    pub quit_confirmed: bool,
    /// Where the project (`*.graphelier.json`) is saved, once it has been.
    pub project_path: Option<PathBuf>,
    /// Where a graph built in Graphelier is exported (asked once, then remembered).
    pub export_path: Option<PathBuf>,
    /// The project folder this workflow lives in (see `folder.rs`); `project_path` then names its manifest.
    pub folder: Option<crate::folder::Folder>,
    /// The single `*.graphelier.json` this workflow lives in, when it has no folder (see `folder.rs`).
    pub file: Option<crate::folder::WorkflowFile>,
    /// Files edited outside Graphelier that this tab cannot simply reload, mostly because of unsaved changes (waiting for a
    /// choice).
    pub external: Option<Vec<String>>,
    /// The drop-down under the Open / Export button, and the button it hangs from.
    pub menu: Option<(crate::folder::Menu, Rect)>,
    /// The drop-down row just clicked and when, while it is still lit.
    pub menu_pick: Option<(usize, f64)>,
    /// Whether the list of the workflow's problems is open above the status bar.
    pub issue_list: bool,
    pub new_dialog: Option<crate::folder::NewDialog>,
    /// The "Convert to the new file names" dialog.
    pub convert: Option<crate::folder::ConvertDialog>,
    /// The folder a project was last created, opened or saved in (where dialogs start).
    pub last_location: Option<PathBuf>,
    pub run: RunState,
    /// The Settings tab (open, in front, its page and what the pages are doing).
    pub settings_tab: crate::settings_tab::SettingsState,
    /// The Run viewer tab (next to Settings).
    pub rundash: crate::rundash::RunDashState,
    /// What the importer could not map exactly; shown in a dismissible card.
    pub notes: Vec<String>,
    /// A failed Open, shown in a modal until dismissed (a toast is too easy to miss).
    pub open_error: Option<String>,
    /// The last "List tools" of an MCP server.
    pub mcp_list: Option<crate::mcplist::Listing>,
    /// The check for a new version of Graphelier.
    pub update: crate::update::State,
    pub insp_scroll: f32,
}

impl App {
    pub fn new() -> Self {
        let mut run = RunState::new();
        let config = crate::config::load();
        let panels = config.panels;
        // The profile chosen last decides Mock / Live and the Responses API; the auto-stop limit is global.
        run.mock = config.mode_of(&config.active);
        run.loop_stop = config.loop_stop.unwrap_or(0);
        run.responses_api = config.responses_api_of(&config.active);
        let profile = config.active.clone();
        let library = crate::toollib::Library::load(crate::toollib::dirs(&config));
        // Startup is a blank workflow (Start, End and the `input` field) with what Settings -> New workflows says
        // new ones start with, the same thing File -> New puts in a tab.
        let graph = Self::blank_graph(&config);
        Self {
            docs: vec![Doc::empty()],
            active: 0,
            profile,
            config,
            graph,
            workflow_name: "Untitled workflow".to_string(),
            workspace: "Workspace".to_string(),
            insp_tab: 0,
            sel: Sel::None,
            group: vec![],
            clip: None,
            box_from: None,
            canvas_rect: Rect::NOTHING,
            find: None,
            tab: Tab::Graph,
            tool: Tool::Select,
            pan: Vec2::ZERO,
            zoom: 1.0,
            search: String::new(),
            inspector_open: panels.inspector,
            library_open: panels.library,
            tools_folded: Default::default(),
            state_page: Default::default(),
            library,
            tool_ui: Default::default(),
            hist_sel: Default::default(),
            hist_confirm: false,
            node_drag: None,
            connecting: None,
            lib_drag: None,
            lib_scroll: 0.0,
            lib_query: String::new(),
            toast: None,
            tip_project: None,
            last_edit: None,
            history: Default::default(),
            pending_fit: None,
            routes: Default::default(),
            direction_offer: None,
            unsaved: false,
            pending: None,
            quit_confirmed: false,
            project_path: None,
            export_path: None,
            folder: None,
            file: None,
            external: None,
            menu: None,
            menu_pick: None,
            issue_list: false,
            new_dialog: None,
            convert: None,
            last_location: None,
            run,
            settings_tab: Default::default(),
            rundash: Default::default(),
            notes: vec![],
            open_error: None,
            mcp_list: None,
            update: Default::default(),
            insp_scroll: 0.0,
        }
    }

    /// The id of the profile this tab runs with (a profile that was deleted meanwhile falls back to the one chosen
    /// last, then Default).
    pub fn profile_id(&self) -> String {
        self.config.existing(&self.profile).to_string()
    }

    /// The variables the selected profile provides to a run: the **second layer** of the effective environment
    /// (the shell is the first, the workflow's own values the third).
    pub fn profile_vars(&self) -> Vec<EnvVar> {
        self.config.profile_vars(&self.profile_id(), &crate::brand::shell)
    }

    /// The variables a local run gets, by name: the profile's, overridden by the workflow's own (an empty value
    /// there means "not set here"). The process environment Graphelier runs in is the layer below, and is not copied.
    pub fn effective_env(&self) -> Vec<(String, String)> {
        self.effective_env_for(&self.profile_id())
    }

    /// `effective_env` as it would be with profile `id`, without changing the profile the tab runs with.
    pub fn effective_env_for(&self, id: &str) -> Vec<(String, String)> {
        // The profile's values are all passed, an empty one included (it overrides the shell on purpose); a workflow
        // value that is empty means "not set here" and lets the profile's through.
        let mut out: Vec<(String, String)> = vec![];
        let profile = self.config.profile_vars(id, &crate::brand::shell).into_iter().map(|v| (v.name.trim().to_string(), v.value)).filter(|(n, _)| !n.is_empty());
        crate::brand::put_layer(&mut out, profile.collect());
        crate::brand::put_layer(&mut out, crate::env::merge(&[], &self.graph.env));
        out
    }

    pub fn search_id() -> Id {
        Id::unique("library_search")
    }

    pub fn mark_dirty(&mut self, now: f64) {
        self.last_edit = Some(now);
        self.unsaved = true;
    }

    /// Open `path` (Python or a Graphelier project) in a tab.
    pub fn request_import(&mut self, path: PathBuf, now: f64) {
        self.import_file(&path, now);
    }

    /// A blank workflow with what Settings -> New workflows says new ones start with.
    pub fn new_graph(&self) -> Graph {
        Self::blank_graph(&self.config)
    }

    /// The same, for a caller that has the config but no `App` yet (startup).
    fn blank_graph(config: &crate::config::Config) -> Graph {
        let mut g = blank_graph();
        let d = &config.defaults;
        if let Some(m) = &d.default_model {
            g.settings.default_model = m.clone();
        }
        if let Some(n) = d.recursion_limit {
            g.settings.recursion_limit = n;
        }
        if let Some(b) = d.checkpointer {
            g.settings.checkpointer = b;
        }
        g
    }

    /// A new, empty workflow in its own tab.
    pub fn new_workflow(&mut self, now: f64) {
        let taken = (0..self.doc_count()).filter(|&i| self.doc_title(i).0.starts_with("Untitled workflow")).count();
        let name = if taken == 0 { "Untitled workflow".to_string() } else { format!("Untitled workflow {}", taken + 1) };
        self.open_graph(self.new_graph(), name, false);
        self.show_toast("New workflow. Drag blocks from the library, then connect them.", now);
    }

    /// Open a file: a Graphelier project (`.json`) or LangGraph Python.
    pub fn import_file(&mut self, path: &Path, now: f64) {
        // A project's manifest counts as its folder: the next Open shows the folder's neighbours.
        let opened = if Self::is_project_path(path) { crate::projectdir::folder_of(path) } else { path.to_path_buf() };
        self.remember_open_dir(&opened, now);
        if Self::is_project_path(path) {
            return self.open_folder(path, now);
        }
        if let Some(i) = self.find_doc_by_path(path) {
            self.switch_to(i);
            let file = path.file_name().and_then(|f| f.to_str()).unwrap_or("file");
            self.show_toast(format!("{file} is already open"), now);
            return;
        }
        if path.extension().is_some_and(|e| e == "json") {
            return self.open_project(path, now);
        }
        self.import_python_file(path, now);
    }

    /// Opens the workflow a subgraph node runs, given the file that defines it, or switches to its tab.
    pub(crate) fn open_subgraph(&mut self, manifest: &Path, now: f64) {
        if crate::brand::is_manifest(manifest) {
            self.open_folder(manifest.parent().unwrap_or(manifest), now);
        } else if let Some(i) = self.find_doc_by_path(manifest) {
            self.switch_to(i);
        } else {
            self.open_project(manifest, now);
        }
    }

    fn open_project(&mut self, path: &Path, now: f64) {
        let file = path.file_name().and_then(|f| f.to_str()).unwrap_or("file").to_string();
        let loaded = crate::safefs::read_text(path)
            .map_err(|e| format!("Couldn't read {}:\n{e}", path.display()))
            .and_then(|t| crate::project::from_json(&t).map(|l| (l, t)).map_err(|e| format!("Couldn't open {file}:\n{e}")));
        match loaded {
            Ok((mut l, text)) => {
                let (nodes, edges) = (l.graph.nodes.len(), l.graph.edges.len());
                l.graph.base_dir = path.parent().map(Path::to_path_buf);
                self.open_graph(l.graph, l.name, true);
                if let Some(w) = l.workspace {
                    self.workspace = w;
                }
                self.notes = l.warnings;
                self.project_path = Some(path.to_path_buf());
                self.file = Some(crate::folder::WorkflowFile::new(path.to_path_buf(), text));
                self.remember_project(now);
                self.show_toast(format!("Opened {file}: {nodes} nodes, {edges} edges"), now);
                self.refresh_starter_tools(now);
            }
            Err(e) => self.open_error = Some(e),
        }
    }

    /// Brings the untouched copies of Graphelier's templates in the open workflow up to the current revision (see
    /// `tooltpl::refresh`) and marks the tab unsaved when something changed (the file on disk is not touched until Save, so
    /// `git diff` shows what moved). What moved is shown as a sticky toast — it stays until the user closes it, because a
    /// fleeting one is too easy to miss.
    pub fn refresh_starter_tools(&mut self, now: f64) {
        let done = crate::tooltpl::refresh(&mut self.graph.tools);
        if done.is_empty() {
            return;
        }
        self.mark_dirty(now);
        self.show_toast_sticky(format!("Updated {} to Graphelier's current templates (unsaved)", crate::tooltpl::describe(&done)), now);
    }

    /// Save the project. `ask` always shows the file dialog (Save as).
    pub fn save_project(&mut self, ask: bool, now: f64) {
        // A workflow built here lives in a project folder; an imported .py workflow and a workflow opened from a
        // single .json keep being saved as that file.
        let legacy_file = self.project_path.as_ref().is_some_and(|p| self.folder.is_none() && p.extension().is_some_and(|e| e == "json"));
        if self.graph.provenance.is_none() && (self.folder.is_some() || ask || !legacy_file) {
            return self.save_to_folder(ask, now);
        }
        let path = match (&self.project_path, ask) {
            (Some(p), false) => p.clone(),
            _ => {
                let mut dlg = rfd::FileDialog::new().add_filter("Graphelier workflow", &["json"]).set_title("Save workflow");
                dlg = dlg.set_file_name(format!("{}.graphelier.json", crate::export::slug(&self.workflow_name)));
                if let Some(dir) = self.project_path.as_ref().and_then(|p| p.parent()) {
                    dlg = dlg.set_directory(dir);
                }
                let Some(mut p) = dlg.save_file() else { return };
                if p.extension().is_none_or(|e| e != "json") {
                    let name = p.file_name().and_then(|f| f.to_str()).unwrap_or("workflow").to_string();
                    p.set_file_name(format!("{name}.graphelier.json"));
                }
                p
            }
        };
        if !self.may_write_file(&path, now) {
            return;
        }
        let text = crate::brand::keep_formats(crate::project::to_json(&self.graph, &self.workflow_name, &self.workspace), &path);
        let file = path.file_name().and_then(|f| f.to_str()).unwrap_or("file").to_string();
        match crate::safefs::write_atomic(&path, text.as_bytes(), None) {
            Ok(()) => {
                self.file = Some(crate::folder::WorkflowFile::new(path.clone(), text));
                self.project_path = Some(path);
                self.remember_project(now);
                self.unsaved = false;
                self.last_edit = None;
                let extra = if self.graph.provenance.is_some() {
                    " · saved the graph structure only; the function bodies stay in your .py file"
                } else {
                    ""
                };
                self.show_toast(format!("Saved {file}{extra}"), now);
            }
            Err(e) => self.show_toast(format!("Couldn't save {file}: {e}"), now),
        }
    }

    /// Write the generated LangGraph module.
    pub fn export_code(&mut self, now: f64) {
        let cwd = std::env::current_dir().unwrap_or_default();
        let mut plan = crate::export::export_plan(&self.graph, &self.workflow_name, &cwd);
        if self.graph.provenance.is_none() {
            // A graph built here: ask where to write it once, then reuse that file. A Functional API import is offered
            // a place beside its file.
            let original = self.graph.original.as_ref().and_then(|o| o.path.clone());
            let dest = match self.export_path.clone() {
                Some(p) => p,
                None => {
                    let (dir, name) = match &original {
                        Some(_) => (plan.path.parent().map(Path::to_path_buf), plan.path.file_name().map(|n| n.to_string_lossy().into_owned())),
                        None => (self.project_path.as_ref().and_then(|p| p.parent().map(Path::to_path_buf)), None),
                    };
                    let name = name.unwrap_or_else(|| format!("{}.py", crate::export::slug(&self.workflow_name)));
                    let Some(p) = rfd::FileDialog::new().add_filter("Python", &["py"]).set_title("Export LangGraph code").set_directory(dir.unwrap_or(cwd)).set_file_name(name).save_file() else {
                        return;
                    };
                    p
                }
            };
            if original.is_some_and(|o| same_file(&o, &dest)) {
                self.show_toast("That is the file you imported: Export never writes over it. Choose another name.", now);
                return;
            }
            self.export_path = Some(dest.clone());
            plan.path = dest;
        }
        let shown = plan.path.file_name().and_then(|f| f.to_str()).unwrap_or("file").to_string();
        let msg = match crate::safefs::write_atomic(&plan.path, plan.code.as_bytes(), None) {
            // Not a save: the exported module is not what Graphelier reopens as this workflow, so `unsaved` stays.
            Ok(()) => {
                let dir = plan.path.parent().filter(|d| !d.as_os_str().is_empty()).map_or(String::new(), |d| format!(" in {}", d.display()));
                if plan.note.is_empty() {
                    format!("Exported {shown}{dir}")
                } else {
                    format!("Exported {shown}{dir} · {}", plan.note)
                }
            }
            Err(e) => format!("Export failed: {e}"),
        };
        self.show_toast(msg, now);
    }

    /// Replace the current graph with the LangGraph code in `path`.
    fn import_python_file(&mut self, path: &Path, now: f64) {
        let src = match crate::safefs::read_text(path) {
            Ok(t) => t,
            Err(e) => {
                self.open_error = Some(format!("Couldn't read {}:\n{e}", path.display()));
                return;
            }
        };
        match crate::importer::import_python(&src, Some(path)) {
            Ok(imp) => {
                let (nodes, edges) = (imp.graph.nodes.len(), imp.graph.edges.len());
                self.open_graph(imp.graph, imp.name, true);
                if let Some(w) = imp.workspace {
                    self.workspace = w;
                }
                self.notes = imp.warnings;
                let file = path.file_name().and_then(|f| f.to_str()).unwrap_or("file");
                let extra = if self.notes.is_empty() {
                    String::new()
                } else {
                    format!(" · {} note{}", self.notes.len(), if self.notes.len() == 1 { "" } else { "s" })
                };
                self.show_toast(format!("Opened {file}: {nodes} nodes, {edges} edges{extra}"), now);
            }
            Err(why) => {
                let file = path.file_name().and_then(|f| f.to_str()).unwrap_or("file");
                self.open_error = Some(format!("Couldn't open {file}:\n{why}"));
            }
        }
    }

    /// Where the Open dialogs start: the folder opened from last, while it still exists.
    pub fn open_start_dir(&self) -> PathBuf {
        let last = Path::new(&self.config.last_open_dir);
        if !self.config.last_open_dir.is_empty() && last.is_dir() {
            last.to_path_buf()
        } else {
            self.default_location()
        }
    }

    /// Keep the folder that holds `path` (the file or project folder just picked) for the next Open.
    pub fn remember_open_dir(&mut self, path: &Path, now: f64) {
        let Some(dir) = path.parent().filter(|d| d.is_dir()) else { return };
        let dir = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf()).display().to_string();
        if self.config.last_open_dir != dir {
            self.config.last_open_dir = dir;
            self.save_config(now);
        }
    }

    pub fn pick_and_import(&mut self, now: f64) {
        if let Some(path) = rfd::FileDialog::new()
            .set_directory(self.open_start_dir())
            .add_filter("Workflows (LangGraph .py or Graphelier .json)", &["py", "json"])
            .add_filter("Python", &["py"])
            .add_filter("Graphelier workflow", &["json"])
            .set_title("Open workflow")
            .pick_file()
        {
            self.request_import(path, now);
        }
    }

    pub fn show_toast(&mut self, msg: impl Into<String>, now: f64) {
        self.toast = Some((msg.into(), now + 3.5, false));
    }

    /// A toast that stays until the user clicks its ×: for information that must be read, not glanced at. `now` is kept for
    /// symmetry with `show_toast`; a sticky toast never expires. It is about the open project, so it records that project.
    pub fn show_toast_sticky(&mut self, msg: impl Into<String>, _now: f64) {
        self.toast = Some((msg.into(), f64::INFINITY, true));
        self.tip_project = self.project_path.clone();
    }

    pub fn selected_node(&self) -> Option<NodeId> {
        match self.sel {
            Sel::Node(id) if self.graph.node(id).is_some() => Some(id),
            _ => None,
        }
    }

    /// Steps the active tab's graph back one edit (`undo.rs`).
    pub fn undo(&mut self, now: f64) {
        if self.history.undo(&mut self.graph) {
            self.after_history();
        } else {
            self.show_toast("Nothing to undo", now);
        }
    }

    /// Steps forward again after an undo.
    pub fn redo(&mut self, now: f64) {
        if self.history.redo(&mut self.graph) {
            self.after_history();
        } else {
            self.show_toast("Nothing to redo", now);
        }
    }

    /// After the graph was put back: drop a selection or gesture that points at what is gone, and count it as an
    /// unsaved change (Save writes the graph as it is now).
    fn after_history(&mut self) {
        let gone = match self.sel {
            Sel::Node(id) => self.graph.node(id).is_none(),
            Sel::Edge(i) => i >= self.graph.edges.len(),
            Sel::None => false,
        };
        if gone {
            self.sel = Sel::None;
        }
        self.node_drag = None;
        self.connecting = None;
        self.unsaved = true;
    }

    pub fn delete_selection(&mut self, now: f64) {
        let ids = self.selection();
        if ids.len() > 1 {
            for id in ids {
                self.graph.remove_node(id);
            }
            self.sel = Sel::None;
            self.mark_dirty(now);
            return;
        }
        match self.sel {
            Sel::Node(id) => self.graph.remove_node(id),
            Sel::Edge(i) if i < self.graph.edges.len() => {
                self.graph.edges.remove(i);
            }
            _ => return,
        }
        self.sel = Sel::None;
        self.mark_dirty(now);
    }
}

impl App {
    /// Select all, copy, cut, paste, duplicate and Escape on the Graph tab. The system turns the copy, cut and paste keys
    /// into events of their own rather than key presses.
    fn clipboard_shortcuts(&mut self, ui: &mut Ui, now: f64) {
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::A)) {
            self.select_all();
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            self.find = Some(String::new());
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::D)) {
            self.duplicate_selection(now);
        }
        // only when there is something to clear: Escape is left for whoever else wants it
        if (self.sel != Sel::None || self.find.is_some()) && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.find = None;
            self.sel = Sel::None;
        }
        let events = ui.input(|i| i.events.clone());
        for event in events {
            match event {
                egui::Event::Copy => {
                    if let Some(text) = self.copy_selection(now) {
                        ui.ctx().copy_text(text);
                    }
                }
                egui::Event::Cut => {
                    if let Some(text) = self.copy_selection(now) {
                        ui.ctx().copy_text(text);
                        self.delete_selection(now);
                    }
                }
                egui::Event::Paste(text) if self.clip.as_ref().is_some_and(|c| c.marker() == text.trim()) => {
                    self.paste(self.pointer_in_world(ui), now);
                }
                _ => {}
            }
        }
    }
}

/// A clickable hit-rect with a pointing-hand cursor. `name` is what a screen reader calls it: egui cannot see what is
/// painted over the rect.
pub fn button(ui: &Ui, rect: Rect, id: &str, name: &str) -> Response {
    let resp = hit(ui, rect, id);
    describe(&resp, egui::Role::Button, name, None);
    resp
}

/// [`button`] for a tab: a screen reader also says whether it is the one shown.
pub fn tab_button(ui: &Ui, rect: Rect, id: &str, name: &str, selected: bool) -> Response {
    let resp = hit(ui, rect, id);
    describe(&resp, egui::Role::Tab, name, Some(selected));
    resp
}

/// [`button`] for a switch or one of a set of tools: a screen reader also says whether it is on.
pub fn toggle_button(ui: &Ui, rect: Rect, id: &str, name: &str, on: bool) -> Response {
    let resp = hit(ui, rect, id);
    describe(&resp, egui::Role::Button, name, Some(on));
    resp
}

fn hit(ui: &Ui, rect: Rect, id: &str) -> Response {
    let resp = ui.interact(rect, ui.scope_id().with(id), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    if resp.is_pointer_button_down_on() && resp.hovered() {
        ui.ctx().data_mut(|d| d.insert_temp(pressed_key(), (resp.layer_id, resp.interact_rect)));
    }
    resp
}

fn pressed_key() -> Id {
    Id::unique("pressed_control")
}

/// A shade over the painted control that is being pressed. The call sites paint after [`hit`], so it is drawn here, after
/// everything else and on the control's own layer. egui's own widgets have their look already.
fn pressed_shade(ctx: &egui::Context) {
    let pressed = ctx.data_mut(|d| {
        let at = d.get_temp::<(egui::LayerId, Rect)>(pressed_key());
        d.remove::<(egui::LayerId, Rect)>(pressed_key());
        at
    });
    if let Some((layer, rect)) = pressed {
        ctx.layer_painter(layer).rect_filled(rect, cr(6.0), pal().ink.gamma_multiply(0.12));
    }
}

/// Tells a screen reader what a painted control is. `selected` is for a tab or a switch.
pub fn describe(resp: &Response, role: egui::Role, name: &str, selected: Option<bool>) {
    resp.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(role, resp.enabled(), name);
        info.selected = selected;
        info
    });
}

/// A ring around the control that has the keyboard. Painted controls show nothing of their own, so it is drawn for every
/// control, after everything else and on the control's own layer. A text field has its caret and border instead.
fn focus_ring(ctx: &egui::Context) {
    if ctx.text_edit_focused() {
        return;
    }
    let Some(resp) = ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id)) else { return };
    if !resp.interact_rect.is_positive() {
        return; // scrolled out of sight
    }
    ctx.layer_painter(resp.layer_id).rect_stroke(resp.interact_rect.expand(2.0), cr(8.0), Stroke::new(2.0, pal().primary), egui::StrokeKind::Outside);
}

impl eframe::App for App {
    /// Runs before every `ui`, and also while the window is hidden.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let now = ctx.input(|i| i.time);
        self.poll_update(ctx, now);
    }

    fn on_exit(&mut self) {
        self.remember_restart();
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.app_ui(ui);
    }
}

impl App {
    /// Show or hide the node library (`library`) or the inspector, and remember it.
    pub(crate) fn set_panel(&mut self, library: bool, show: bool, now: f64) {
        let open = if library { &mut self.library_open } else { &mut self.inspector_open };
        if *open == show {
            return;
        }
        *open = show;
        self.remember_panels(now);
    }

    fn remember_panels(&mut self, now: f64) {
        (self.config.panels.library, self.config.panels.inspector) = (self.library_open, self.inspector_open);
        if let Err(e) = crate::config::save(&self.config) {
            self.show_toast(format!("Couldn't remember the panels: {e}"), now);
        }
    }

    /// The draggable edge of a side panel; a double click restores its usual width.
    fn panel_divider(&mut self, ui: &mut Ui, x: f32, y0: f32, y1: f32, library: bool) {
        let handle = Rect::from_min_max(pos2(x - 4.0, y0), pos2(x + 4.0, y1));
        let id = ui.scope_id().with(if library { "library_divider" } else { "inspector_divider" });
        // not focusable: the keyboard cannot drag it
        let resp = ui.interact(handle, id, egui::Sense::CLICK | egui::Sense::DRAG);
        describe(&resp, egui::Role::Splitter, if library { "Resize the node library" } else { "Resize the inspector" }, None);
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            ui.painter().rect_filled(Rect::from_min_max(pos2(x - 1.5, y0), pos2(x + 1.5, y1)), 0.0, if resp.dragged() { pal().primary } else { pal().label_border });
        }
        let screen = ui.max_rect();
        let panels = &mut self.config.panels;
        let (width, range, usual) = if library {
            (&mut panels.library_w, crate::config::Panels::LIBRARY, LIBRARY_W)
        } else {
            (&mut panels.inspector_w, crate::config::Panels::INSPECTOR, INSPECTOR_W)
        };
        if let Some(at) = resp.dragged().then(|| resp.interact_pointer_pos()).flatten() {
            let wanted = if library { at.x - screen.left() } else { screen.right() - at.x };
            *width = wanted.clamp(*range.start(), *range.end());
        }
        let restore = resp.double_clicked();
        if restore {
            *width = usual;
        }
        if restore || resp.drag_stopped() {
            let now = ui.input(|i| i.time);
            self.remember_panels(now);
        }
    }

    /// The whole window: the two top rows, the active tab's panels and the status bar.
    pub(crate) fn app_ui(&mut self, ui: &mut Ui) {
        let now = ui.input(|i| i.time);
        crate::theme::apply(ui, self.config.look());
        self.apply_fonts(ui.ctx(), now);
        crate::appicon::sync(ui.ctx(), ui.ctx().theme() == egui::Theme::Dark);
        crate::theme::apply_size(ui.ctx(), self.config.text_size);
        let screen = ui.max_rect();

        ui.painter().rect_filled(screen, 0.0, pal().panel);

        // macOS has no default menu here (see `main.rs`), so Cmd+Q is ours: it closes the window like the red button.
        if cfg!(target_os = "macos") && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Q)) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
        // Closing the window with unsaved tabs asks first (Quit in the Dock ends the app without a close request).
        if ui.input(|i| i.viewport().close_requested()) && !self.quit_confirmed && !self.unsaved_titles().is_empty() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.pending = Some(Pending::Quit);
        }

        // Autosave indicator: an edit counts as "saved" after a short idle period.
        if let Some(t) = self.last_edit {
            if now - t > 0.9 {
                self.last_edit = None;
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            }
        }

        // Cmd/Ctrl+O opens, +S saves, +Shift+S saves as, +N starts a new workflow, +Enter runs;
        // dropping a .py or .json file opens it.
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::O)) {
            self.pick_and_open_folder(now);
        } else if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O)) {
            self.pick_and_import(now);
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::S)) {
            self.save_project(true, now);
        } else if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S)) {
            self.save_project(false, now);
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::N)) {
            self.open_new_dialog();
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Comma)) {
            self.open_settings(None);
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::R)) {
            self.open_rundash();
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::W)) {
            if self.rundash.active {
                self.close_rundash();
            } else if self.settings_tab.active {
                self.close_settings();
            } else {
                self.request_close(self.active);
            }
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab)) {
            self.next_doc(-1);
        } else if ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Tab)) {
            self.next_doc(1);
        }
        // Cmd/Ctrl+Z undoes, Cmd/Ctrl+Shift+Z or Ctrl+Y redoes; a focused text field keeps these keys for its own undo.
        if !ui.ctx().text_edit_focused() && !self.overlay_active() {
            if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z) || i.consume_key(Modifiers::CTRL, Key::Y)) {
                self.redo(now);
            } else if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z)) {
                self.undo(now);
            }
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter)) && !self.overlay_active() {
            self.start_run(now);
        }
        self.poll_run(ui, now);
        self.poll_venv(ui, now);
        self.watch_folder(now, false);
        self.watch_file(now, false);
        if self.folder.is_some() || self.file.is_some() {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
        }
        let openable = |p: &Path| p.is_dir() || p.extension().is_some_and(|e| e == "py" || e == "json");
        let dropped: Option<PathBuf> = ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).find(|p| openable(p)));
        if let Some(path) = dropped {
            self.request_import(path, now);
        }
        let dropping = ui.input(|i| i.raw.hovered_files.iter().any(|f| f.path.as_ref().is_none_or(|p| openable(p))));

        // Global shortcuts (only when no text field is being edited).
        // A button that has the keyboard is not a text field: the single keys still work after Tab. A dialog or menu that
        // waits for an answer keeps them from the graph behind it.
        let asking = self.pending.is_some() || self.open_error.is_some() || self.new_dialog.is_some() || self.convert.is_some() || self.external.is_some() || self.menu.is_some() || self.issue_list || crate::ui_kit::field_expanded(ui.ctx());
        if !ui.ctx().text_edit_focused() && !self.overlay_active() && !asking {
            if self.tab == Tab::Graph {
                self.clipboard_shortcuts(ui, now);
            }
            let del = ui.input_mut(|i| {
                i.consume_key(Modifiers::NONE, Key::Delete)
                    || i.consume_key(Modifiers::NONE, Key::Backspace)
            });
            if del {
                self.delete_selection(now);
            }
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Slash)) {
                self.set_panel(true, true, now);
                ui.ctx().memory_mut(|m| m.request_focus(Self::search_id()));
            }
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::V)) {
                self.tool = Tool::Select;
            }
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::H)) {
                self.tool = Tool::Pan;
            }
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::C)) {
                self.tool = Tool::Connect;
            }
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::A)) {
                self.tool = Tool::AddNode;
            }
        }

        // The two top rows are made first, so Tab walks the window from the top.
        let doctabs = Rect::from_min_size(screen.min, vec2(screen.width(), DOCTABS_H));
        let tabs = Rect::from_min_max(doctabs.left_bottom(), pos2(screen.right(), doctabs.bottom() + TABS_H));
        let status = Rect::from_min_max(pos2(screen.left(), screen.bottom() - STATUS_H), screen.max);
        self.doctabs_ui(ui, doctabs);
        self.tabs_ui(ui, tabs);
        let (y0, y1) = (tabs.bottom(), status.top());
        // The node library and the inspector are for building the graph: they show on the Graph tab only.
        let on_graph = self.tab == Tab::Graph && !self.overlay_active();
        let show_library = on_graph && self.library_open;
        let show_inspector = on_graph && self.inspector_open;
        // The dragged widths, narrowed for this frame when the window is too small to leave the canvas its room.
        let (lib_w, insp_w) = {
            let lib = if show_library { self.config.panels.library_w } else { 0.0 };
            let insp = if show_inspector { self.config.panels.inspector_w } else { 0.0 };
            let spare = screen.width() - CANVAS_MIN_W;
            let scale = if lib + insp > spare.max(0.0) && lib + insp > 0.0 { spare.max(0.0) / (lib + insp) } else { 1.0 };
            ((lib * scale).floor(), (insp * scale).floor())
        };
        let lib = Rect::from_min_max(pos2(screen.left(), y0), pos2(screen.left() + lib_w, y1));
        let insp = Rect::from_min_max(pos2(screen.right() - insp_w, y0), pos2(screen.right(), y1));
        let canvas = Rect::from_min_max(pos2(lib.right(), y0), pos2(insp.left(), y1));

        // left to right: library, canvas, inspector
        if show_library {
            self.library_ui(ui, lib, canvas);
        }
        if self.rundash.active {
            self.rundash_ui(ui, canvas);
        } else if self.settings_tab.active {
            self.settings_tab_ui(ui, canvas);
        } else {
            self.canvas_ui(ui, canvas);
        }
        if on_graph && !show_library {
            self.show_library_button(ui, canvas);
        }
        if show_inspector {
            self.inspector_ui(ui, insp);
        }
        // after the panels and the canvas, so the dividers are on top of both
        if show_library {
            self.panel_divider(ui, lib.right(), y0, y1, true);
        }
        if show_inspector {
            self.panel_divider(ui, insp.left(), y0, y1, false);
        }
        self.status_ui(ui, status);
        self.notes_ui(ui, canvas);
        self.toast_ui(ui, canvas, now);
        self.menu_ui(ui, now);
        self.import_modal(ui, now);
        self.quit_modal(ui);
        self.error_modal(ui);
        self.new_dialog_ui(ui, now);
        self.external_modal(ui, now);
        self.convert_modal(ui, now);
        if dropping {
            let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("drop_overlay")));
            painter.rect_filled(canvas, 0.0, pal().primary_soft.gamma_multiply(0.85));
            painter.rect_stroke(canvas.shrink(14.0), cr(12.0), Stroke::new(2.0, pal().primary), egui::StrokeKind::Inside);
            text(&painter, canvas.center(), Align2::CENTER_CENTER, "Drop a LangGraph .py, a Graphelier .json or a project folder to open it", 16.0, W::Bold, false, pal().primary);
        }
        // Undo / redo: everything the panels changed this frame is compared with the last recorded state.
        let busy = ui.input(|i| i.pointer.any_down());
        if self.history.observe(&self.graph, now, self.last_edit, busy) {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(150));
        }
        pressed_shade(ui.ctx());
        focus_ring(ui.ctx());
        // Last, so that a tab switched, opened or renamed in this frame is named at once.
        sync_title(ui.ctx(), &self.workflow_name);
    }
}

/// The window's title: the workflow in front, then the app, e.g. "Dev pipeline · Graphelier".
fn window_title(workflow: &str) -> String {
    match workflow.trim() {
        "" => "Graphelier".to_string(),
        name => format!("{name} · Graphelier"),
    }
}

/// Sends the title only when it changed: every command to the window asks for another frame.
fn sync_title(ctx: &egui::Context, workflow: &str) {
    let id = Id::unique("window_title_shown");
    let title = window_title(workflow);
    if ctx.data(|d| d.get_temp::<String>(id)).as_ref() != Some(&title) {
        ctx.data_mut(|d| d.insert_temp(id, title.clone()));
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
    }
}

impl App {
    fn error_modal(&mut self, ui: &Ui) {
        let Some(msg) = self.open_error.clone() else { return };
        let mut close = ui.input(|i| i.key_pressed(Key::Escape) || i.key_pressed(Key::Enter));
        egui::Modal::new(Id::unique("open_error")).show(ui.ctx(), |ui| {
            ui.set_width(420.0);
            ui.label(egui::RichText::new("Couldn't open the file").size(16.0).strong().semi(ui));
            ui.add_space(6.0);
            ui.label(msg);
            ui.add_space(12.0);
            if ui.button("OK").clicked() {
                close = true;
            }
        });
        if close {
            self.open_error = None;
        }
    }

    /// Names of the tabs with unsaved changes, in tab order.
    fn unsaved_titles(&self) -> Vec<String> {
        (0..self.doc_count()).map(|i| self.doc_title(i)).filter(|(_, unsaved)| *unsaved).map(|(title, _)| title).collect()
    }

    fn quit_modal(&mut self, ui: &Ui) {
        if !matches!(self.pending, Some(Pending::Quit)) {
            return;
        }
        let titles = self.unsaved_titles();
        if titles.is_empty() {
            self.pending = None; // saved in the meantime
            self.cancel_restart();
            return;
        }
        const SHOWN: usize = 10;
        let restart = self.restarting();
        let mut discard = false;
        let mut cancel = ui.input(|i| i.key_pressed(Key::Escape));
        egui::Modal::new(Id::unique("quit_confirm")).show(ui.ctx(), |ui| {
            ui.set_width(380.0);
            ui.label(egui::RichText::new(if restart { "Restart Graphelier?" } else { "Quit Graphelier?" }).size(16.0).strong().semi(ui));
            ui.add_space(6.0);
            ui.label("These workflows have changes that haven't been saved:");
            for title in titles.iter().take(SHOWN) {
                ui.label(format!("• {title}"));
            }
            if titles.len() > SHOWN {
                ui.label(format!("and {} more", titles.len() - SHOWN));
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                discard = ui.button(if restart { "Discard and restart" } else { "Discard and quit" }).clicked();
                cancel |= ui.button("Cancel").clicked();
            });
        });
        if discard {
            self.pending = None;
            self.quit_confirmed = true;
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        } else if cancel {
            self.pending = None;
            self.cancel_restart();
        }
    }

    fn import_modal(&mut self, ui: &Ui, now: f64) {
        let Some(Pending::Close(i)) = self.pending.clone() else { return };
        if i >= self.doc_count() {
            self.pending = None;
            return;
        }
        #[derive(PartialEq)]
        enum Choice {
            Save,
            Discard,
            Cancel,
        }
        let mut choice: Option<Choice> = None;
        let (title, _) = self.doc_title(i);
        egui::Modal::new(Id::unique("close_confirm")).show(ui.ctx(), |ui| {
            ui.set_width(380.0);
            ui.label(egui::RichText::new(format!("Close “{title}”?")).size(16.0).strong().semi(ui));
            ui.add_space(6.0);
            ui.label("It has changes that haven't been saved or exported.");
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if ui.button("Save and close").clicked() {
                    choice = Some(Choice::Save);
                }
                if ui.button("Discard").clicked() {
                    choice = Some(Choice::Discard);
                }
                if ui.button("Cancel").clicked() {
                    choice = Some(Choice::Cancel);
                }
            });
        });
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            choice = Some(Choice::Cancel);
        }
        match choice {
            Some(Choice::Save) => {
                self.pending = None;
                self.switch_to(i);
                self.save_project(false, now);
                if !self.unsaved {
                    let at = self.active;
                    self.close_doc(at);
                }
            }
            Some(Choice::Discard) => {
                self.pending = None;
                self.close_doc(i);
            }
            Some(Choice::Cancel) => self.pending = None,
            None => {}
        }
    }

    /// Things the importer could not map exactly. Dismissible, top-right of the canvas.
    fn notes_ui(&mut self, ui: &mut Ui, canvas: Rect) {
        if self.notes.is_empty() || self.tab != Tab::Graph {
            return;
        }
        let shown = self.notes.len().min(5);
        let w = 380.0_f32.min(canvas.width() - 32.0);
        let row_h = 30.0;
        let h = 44.0 + shown as f32 * row_h + if self.notes.len() > shown { 22.0 } else { 0.0 };
        let card = Rect::from_min_size(pos2(canvas.right() - 16.0 - w, canvas.top() + 66.0), vec2(w, h));
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("notes")));
        painter.rect_filled(card, cr(9.0), pal().panel);
        painter.rect_stroke(card, cr(9.0), Stroke::new(1.0, pal().node_border), egui::StrokeKind::Inside);
        text(&painter, card.min + vec2(14.0, 20.0), Align2::LEFT_CENTER, &format!("Import notes ({})", self.notes.len()), 12.0, W::Bold, false, pal().ink);
        let close = Rect::from_center_size(pos2(card.right() - 20.0, card.top() + 20.0), vec2(24.0, 24.0));
        let resp = ui.interact(close, Id::unique("notes_close"), egui::Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        describe(&resp, egui::Role::Button, "Close the import notes", None);
        text(&painter, close.center(), Align2::CENTER_CENTER, "×", 17.0, W::Medium, false, if resp.hovered() { pal().ink } else { pal().muted });
        for (i, n) in self.notes.iter().take(shown).enumerate() {
            let y = card.top() + 44.0 + i as f32 * row_h;
            let mut line = n.clone();
            while measure(&painter, &line, 11.0, false) > w - 28.0 && line.chars().count() > 8 {
                line.pop();
                line.pop();
                line.pop();
                line.push('…');
                if measure(&painter, &line, 11.0, false) <= w - 28.0 {
                    break;
                }
                line.pop();
            }
            let at = pos2(card.left() + 14.0, y + 8.0);
            text(&painter, at, Align2::LEFT_CENTER, &line, 11.0, W::Regular, false, pal().muted);
            ui.interact(Rect::from_min_size(pos2(card.left(), y - 4.0), vec2(w, row_h)), Id::unique(("note", i)), egui::Sense::hover())
                .on_hover_text(n);
        }
        if self.notes.len() > shown {
            text(&painter, pos2(card.left() + 14.0, card.bottom() - 14.0), Align2::LEFT_CENTER, &format!("+ {} more", self.notes.len() - shown), 11.0, W::Medium, false, pal().muted);
        }
        if resp.clicked() {
            self.notes.clear();
        }
    }

    fn toast_ui(&mut self, ui: &mut Ui, canvas: Rect, now: f64) {
        let Some((msg, until, sticky)) = self.toast.clone() else { return };
        if now > until {
            self.toast = None;
            return;
        }
        // An ordinary tip expires, so the window wakes when it is due. A sticky tip never expires: waking the window for it
        // would redraw it five times a second until it is closed. Its × and hover repaint on input anyway.
        if !sticky {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        }
        let painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            Id::unique("toast"),
        ));
        // At the top right, so it hides neither the lowest nodes nor what a page starts with. It wraps inside the canvas: a long list of tools must not run off the screen. A sticky one carries a ×.
        let close_room = if sticky { 26.0 } else { 0.0 };
        let widest = (canvas.width() - 38.0).max(160.0);
        let g = Self::toast_galley(&painter, &msg, widest - 28.0 - close_room);
        let size = vec2(g.size().x + 28.0 + close_room, (g.size().y + 20.0).max(36.0));
        // under the offer to switch the direction of flow too, while that is up
        let offered = self.tab == Tab::Graph && self.direction_offer.is_some() && !self.overlay_active();
        // Only the graph and the Run viewer have buttons up there to stay under. The Run tab's own are under its
        // figures; before a run there are none, and the buttons are at the top.
        let under_buttons = self.rundash.active || (self.tab == Tab::Graph && !self.settings_tab.active);
        let no_figures = self.tab == Tab::RunHistory && !self.settings_tab.active && self.run.status == crate::runview::RunStatus::Idle;
        let top = canvas.top() + if offered { 97.0 } else if under_buttons { 62.0 } else if no_figures { 52.0 } else { 10.0 };
        let mut r = Rect::from_min_size(pos2(canvas.right() - 19.0 - size.x, top), size);
        // a very tall one moves up rather than covering the status bar
        r = r.translate(vec2(0.0, -(r.bottom() - (canvas.bottom() - 8.0)).clamp(0.0, (top - canvas.top() - 8.0).max(0.0))));
        painter.rect_filled(r, cr(9.0), pal().toast_bg);
        painter.galley(pos2(r.left() + 14.0, r.center().y - g.size().y / 2.0), g, pal().toast_text);
        if sticky {
            let close = Rect::from_center_size(pos2(r.right() - 20.0, r.center().y), vec2(24.0, 24.0));
            let resp = ui.interact(close, Id::unique("toast_close"), egui::Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
            describe(&resp, egui::Role::Button, "Close the tip", None);
            text(&painter, close.center(), Align2::CENTER_CENTER, "×", 17.0, W::Medium, false, if resp.hovered() { pal().toast_text } else { pal().toast_text.gamma_multiply(0.6) });
            if resp.clicked() {
                self.toast = None;
            }
        }
    }

    fn toast_galley(painter: &egui::Painter, msg: &str, width: f32) -> std::sync::Arc<egui::Galley> {
        let font = egui::FontId::new(12.0, family(painter.ctx(), W::Medium, false));
        painter.layout_job(egui::text::LayoutJob::simple(msg.to_owned(), font, pal().toast_text, width))
    }
}

pub fn border_line(p: &egui::Painter, a: Pos2, b: Pos2) {
    p.line_segment([a, b], Stroke::new(1.0, pal().divider));
}

/// Whether the two paths name one file on disk, however they are written.
fn same_file(a: &Path, b: &Path) -> bool {
    a == b || std::fs::canonicalize(a).is_ok_and(|a| std::fs::canonicalize(b).is_ok_and(|b| a == b))
}

#[cfg(test)]
mod smoke_tests {
    //! Render every screen headlessly (no window) to catch layout panics and id clashes.
    use super::*;
    use crate::model::Kind;

    fn frame(app: &mut App, f: impl Fn(&mut App, &mut Ui, Rect)) {
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 920.0))),
            ..Default::default()
        };
        for _ in 0..2 {
            let mut out = ctx.run_ui(input.clone(), |ui| {
                let r = ui.max_rect();
                f(app, ui, r);
            });
            out.textures_delta.clear();
        }
    }

    fn demo() -> App {
        let mut app = App::new();
        let text = std::fs::read_to_string("fixtures/authoring_demo.relay.json").unwrap();
        let l = crate::project::from_json(&text).unwrap();
        app.graph = l.graph;
        app
    }

    #[test]
    fn every_tab_renders() {
        let mut app = demo();
        for tab in [Tab::Graph, Tab::StateSchema, Tab::RunHistory] {
            app.tab = tab;
            frame(&mut app, |a, ui, r| {
                a.canvas_ui(ui, Rect::from_min_max(pos2(248.0, 118.0), pos2(r.right() - 306.0, r.bottom() - 34.0)))
            });
        }
    }

    #[test]
    fn sub_agents_render_on_the_canvas_and_in_the_inspector() {
        let mut app = demo();
        let caller = app.graph.nodes.iter().find(|n| n.kind == Kind::Agent).map(|n| n.id).unwrap();
        let asked = app.graph.add_node(Kind::Agent, pos2(700.0, 100.0));
        let ident = app.graph.node(asked).unwrap().ident.clone();
        app.graph.node_mut(caller).unwrap().cfg.subagents = vec![ident];
        assert!(app.graph.is_helper(app.graph.node(asked).unwrap()));
        app.tab = Tab::Graph;
        for id in [caller, asked] {
            app.sel = Sel::Node(id);
            app.insp_tab = 0;
            frame(&mut app, |a, ui, r| {
                a.canvas_ui(ui, Rect::from_min_max(pos2(248.0, 118.0), pos2(r.right() - 306.0, r.bottom() - 34.0)));
                a.inspector_ui(ui, Rect::from_min_max(pos2(r.right() - 306.0, 118.0), pos2(r.right(), r.bottom() - 34.0)));
            });
        }
    }

    #[test]
    fn inspector_renders_for_every_node_and_tab() {
        let mut app = demo();
        let ids: Vec<_> = app.graph.nodes.iter().map(|n| (n.id, n.kind)).collect();
        for (id, kind) in ids {
            for tab in 0..3 {
                app.sel = Sel::Node(id);
                app.insp_tab = tab;
                frame(&mut app, |a, ui, r| a.inspector_ui(ui, Rect::from_min_max(pos2(r.right() - 306.0, 118.0), pos2(r.right(), r.bottom() - 34.0))));
            }
            let _ = kind;
        }
        app.sel = Sel::Edge(0);
        frame(&mut app, |a, ui, r| a.inspector_ui(ui, Rect::from_min_max(pos2(r.right() - 306.0, 118.0), pos2(r.right(), r.bottom() - 34.0))));
    }

    /// Every text the whole window paints in `tab`.
    fn window_texts(app: &mut App, tab: Tab) -> Vec<String> {
        window_texts_sized(app, tab, 920.0)
    }

    /// As `window_texts`, in a window of the given height (long tabs show more of their content).
    fn window_texts_sized(app: &mut App, tab: Tab, height: f32) -> Vec<String> {
        app.tab = tab;
        let ctx = egui::Context::default();
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, height))), ..Default::default() };
        let mut texts = vec![];
        for _ in 0..3 {
            let mut out = ctx.run_ui(input.clone(), |ui| app.app_ui(ui));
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

    /// The New dialog, the Open / Export drop-downs and the "changed outside Graphelier" question render without clashes.
    #[test]
    fn the_open_dialogs_start_where_something_was_opened_last() {
        let mut app = demo();
        let dir = crate::safefs::test_dir().join("smoke-lastdir");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("flow.py");
        std::fs::write(&file, include_str!("../fixtures/react_agent.py")).unwrap();
        app.import_file(&file, 0.0);
        assert_eq!(app.open_start_dir(), std::path::absolute(&dir).unwrap());
        // kept in the settings file
        let again = crate::config::Config::from_json(&app.config.to_json());
        assert_eq!(again.last_open_dir, app.config.last_open_dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert_ne!(app.open_start_dir(), dir, "a folder that is gone is not used");
    }

    #[test]
    fn the_environment_lists_its_packages_and_becomes_the_profiles_python() {
        let mut app = demo();
        let (list, _) = app.venv_requirements();
        assert!(list.contains("langgraph") && list.contains("langchain") && !list.contains('#'), "{list}");
        app.open_settings(Some(crate::settings_tab::Page::Python));
        let t = window_texts(&mut app, Tab::Graph);
        assert!(t.iter().any(|x| x.contains("Graphelier's environment") || x.contains("GRAPHELIER'S ENVIRONMENT")), "{t:?}");
        let dir = crate::safefs::test_dir().join("smoke-venv");
        app.use_venv(&dir, 0.0);
        app.use_venv(&dir, 0.0);
        assert_eq!(app.config.interpreters.len(), 1);
        assert_eq!(app.run_python().path, crate::venv::python_in(&dir).display().to_string());
    }

    #[test]
    fn the_folder_dialogs_and_menus_render() {
        let mut app = demo();
        let has = |t: &[String], s: &str| t.iter().any(|x| x == s);
        app.open_new_dialog();
        let t = window_texts(&mut app, Tab::Graph);
        assert!(has(&t, "New workflow") && has(&t, "Create project folder") && has(&t, "Choose a folder later"), "{t:?}");
        app.new_dialog = None;
        for kind in [crate::folder::Menu::Open, crate::folder::Menu::Export] {
            app.menu = Some((kind, Rect::from_min_size(pos2(1200.0, 14.0), vec2(80.0, 34.0))));
            let t = window_texts(&mut app, Tab::Graph);
            let want = if kind == crate::folder::Menu::Open { "Folder…" } else { "Python module (.py)" };
            assert!(has(&t, want), "{kind:?}: {t:?}");
        }
        app.menu = None;
        app.external = Some(vec!["prompts/a.system.md".into()]);
        app.folder = None;
        let t = window_texts(&mut app, Tab::Graph);
        assert!(!has(&t, "Reload from disk"), "no folder, no question");
        let dir = crate::safefs::test_dir().join("smoke-folder");
        app.create_project("Smoke", &dir, crate::ci::Extras::default(), 0.0).unwrap();
        app.external = Some(vec!["prompts/a.system.md".into()]);
        let t = window_texts(&mut app, Tab::Graph);
        assert!(has(&t, "Reload from disk") && has(&t, "Keep my changes") && has(&t, "Review changes…"), "{t:?}");
        // a workflow kept in a single file asks the same, without the comparison of a folder's files; the frame that
        // draws the window is what notices the edit
        let file = dir.join("single.relay.json");
        let mut one = demo();
        std::fs::write(&file, crate::project::to_json(&one.graph, "Single", "W")).unwrap();
        one.import_file(&file, 0.0);
        one.mark_dirty(0.0);
        std::fs::write(&file, crate::project::to_json(&one.graph, "Renamed outside", "W")).unwrap();
        window_texts(&mut one, Tab::Graph);
        let t = window_texts(&mut one, Tab::Graph);
        assert!(has(&t, "single.relay.json changed outside Graphelier") && has(&t, "Reload from disk") && has(&t, "Keep my changes") && has(&t, "Review changes…"), "{t:?}");
        one.open_merge(1.0);
        window_texts(&mut one, Tab::Graph);
        let t = window_texts(&mut one, Tab::Graph);
        assert!(has(&t, "Choose what each change keeps") && has(&t, "The file is shown in parts, as a project folder would hold it."), "{t:?}");
        assert!(t.iter().any(|x| x.contains("Renamed outside")), "{t:?}");
        // the side-by-side comparison: a change both sides made differently is a conflict that blocks Apply
        app.external = None;
        app.graph.settings.recursion_limit = 31;
        app.mark_dirty(1.0);
        let manifest = dir.join(crate::projectdir::MANIFEST);
        let text = std::fs::read_to_string(&manifest).unwrap();
        std::fs::write(&manifest, text.replace("\"recursion_limit\": 25", "\"recursion_limit\": 40")).unwrap();
        app.watch_folder(5.0, true);
        assert!(app.external.is_some());
        app.open_merge(6.0);
        let t = window_texts(&mut app, Tab::Graph);
        assert!(has(&t, "Choose what each change keeps") && has(&t, "Apply") && has(&t, "Back"), "{t:?}");
        assert!(t.iter().any(|x| x.contains("graphelier.workflow.json") && x.contains("1 to choose")), "{t:?}");
        assert!(t.iter().any(|x| x.starts_with("conflict: both changed it")) && t.iter().any(|x| x.contains("1 conflict still to choose")), "{t:?}");
        assert!(t.iter().any(|x| x.contains("\"recursion_limit\": 31")) && t.iter().any(|x| x.contains("\"recursion_limit\": 40")), "both versions are shown: {t:?}");
        assert!(!t.iter().any(|x| x.to_lowercase().contains("clash")), "widget ids must be unique: {t:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Run, Stop, the Mock | Live switch and a wait for the user sit at the right end of the tab row, so they are there on every tab.
    #[test]
    fn run_controls_and_status_are_on_every_tab() {
        let mut app = demo();
        app.config.set_default_vars(&[]);
        let has = |t: &[String], s: &str| t.iter().any(|x| x == s);
        for tab in [Tab::Graph, Tab::StateSchema, Tab::RunHistory] {
            let t = window_texts(&mut app, tab);
            assert!(has(&t, "Run workflow") && has(&t, "Mock") && has(&t, "Live"), "controls on {tab:?}: {t:?}");
            assert!(!has(&t, "Stop") && !has(&t, "Needs your reply"), "{tab:?}");
        }
        app.run.status = crate::runview::RunStatus::Running;
        app.run.started = Some(0.0);
        for tab in [Tab::Graph, Tab::StateSchema, Tab::RunHistory] {
            let t = window_texts(&mut app, tab);
            assert!(has(&t, "Stop") && !has(&t, "Run workflow"), "Stop while running on {tab:?}: {t:?}");
            assert!(!t.iter().any(|x| x.starts_with("Running · ")), "the dot replaces the status text on {tab:?}: {t:?}");
        }
        app.run.status = crate::runview::RunStatus::Waiting;
        for tab in [Tab::Graph, Tab::StateSchema, Tab::RunHistory] {
            assert!(has(&window_texts(&mut app, tab), "Needs your reply"), "a run blocked on the user says so on {tab:?}");
        }
        app.run.status = crate::runview::RunStatus::Failed;
        let t = window_texts(&mut app, Tab::Graph);
        assert!(has(&t, "Run workflow") && !has(&t, "Needs your reply") && !t.iter().any(|x| x.starts_with("Failed · ")), "{t:?}");
    }

    /// Every tool on the State & tools tab folds to one line (names and one-line descriptions stay), all at once or one by one.
    #[test]
    fn tools_fold_to_one_line_each() {
        let mut app = demo();
        app.config.set_default_vars(&[]);
        app.graph.tools.clear();
        for preset in crate::model::ToolDef::PRESETS.iter().take(2) {
            let mut t = crate::model::ToolDef::preset(preset);
            t.name = format!("tool_{}", app.graph.tools.len());
            t.description = "Looks things up.\nSecond line.".into();
            app.graph.tools.push(t);
        }
        let has = |t: &[String], s: &str| t.iter().any(|x| x == s);
        app.state_page = crate::settings_view::StatePage::Tools;
        let open = window_texts_sized(&mut app, Tab::StateSchema, 4000.0);
        assert!(has(&open, "Collapse all") && has(&open, "Expand all"), "{open:?}");
        assert!(open.iter().filter(|x| *x == "Remove tool").count() == 2, "both tools show their fields: {open:?}");
        app.tools_folded.insert("tool_0".into());
        let one = window_texts_sized(&mut app, Tab::StateSchema, 4000.0);
        assert_eq!(one.iter().filter(|x| *x == "Remove tool").count(), 1, "{one:?}");
        assert!(has(&one, "tool_0") && one.iter().any(|x| x.starts_with("Looks things up.") && !x.contains("Second")), "a folded tool keeps its name and first description line: {one:?}");
        app.tools_folded = ["tool_0", "tool_1"].iter().map(|s| s.to_string()).collect();
        let all = window_texts_sized(&mut app, Tab::StateSchema, 4000.0);
        assert!(!has(&all, "Remove tool"), "{all:?}");
    }

    /// A running workflow can be paused from any tab; a paused one is released with Step or Continue.
    #[test]
    fn pause_step_and_continue_are_next_to_stop_on_every_tab() {
        let mut app = demo();
        app.config.set_default_vars(&[]);
        let has = |t: &[String], s: &str| t.iter().any(|x| x == s);
        app.run.status = crate::runview::RunStatus::Running;
        app.run.started = Some(0.0);
        let t = window_texts(&mut app, Tab::Graph);
        assert!(!has(&t, "Pause"), "a runner without controls offers no pause: {t:?}");
        app.run.controls = true;
        for tab in [Tab::Graph, Tab::StateSchema, Tab::RunHistory] {
            let t = window_texts(&mut app, tab);
            assert!(has(&t, "Pause") && has(&t, "Stop") && !has(&t, "Step"), "{tab:?}: {t:?}");
        }
        app.run.paused = true;
        app.run.status = crate::runview::RunStatus::Waiting;
        for tab in [Tab::Graph, Tab::StateSchema, Tab::RunHistory] {
            let t = window_texts(&mut app, tab);
            assert!(has(&t, "Continue") && has(&t, "Step") && !has(&t, "Pause") && !has(&t, "Needs your reply"), "{tab:?}: {t:?}");
        }
    }

    /// The node library, the inspector and the canvas settings belong to the Graph tab; Run and State & tools use the width.
    #[test]
    fn the_library_inspector_and_canvas_status_show_on_the_graph_tab_only() {
        let mut app = demo();
        app.config.set_default_vars(&[]);
        let has = |t: &[String], s: &str| t.iter().any(|x| x == s);
        // the inspector shows the node that is selected; startup leaves nothing selected
        app.sel = Sel::Node(app.graph.nodes[0].id);
        let graph = window_texts(&mut app, Tab::Graph);
        assert!(has(&graph, "Node library") && has(&graph, "Grid: 16 px") && has(&graph, "Graph valid"), "{graph:?}");
        assert!(has(&graph, "Run data"), "the inspector shows the selected node on the Graph tab: {graph:?}");
        for tab in [Tab::StateSchema, Tab::RunHistory] {
            let t = window_texts(&mut app, tab);
            assert!(!has(&t, "Node library") && !has(&t, "Drag blocks onto the canvas"), "no library on {tab:?}");
            assert!(!has(&t, "Grid: 16 px") && !has(&t, "Snap on"), "no grid / snap on {tab:?}");
            assert!(!has(&t, "Run data") && !has(&t, "Nothing selected"), "no inspector on {tab:?}");
        }
        let run = window_texts(&mut app, Tab::RunHistory);
        assert!(!has(&run, "Total run time") && !has(&run, "Model calls"), "no figures before there is a run: {run:?}");
        app.run.status = crate::runview::RunStatus::Finished;
        let run = window_texts(&mut app, Tab::RunHistory);
        assert!(has(&run, "Total run time") && !has(&run, "Ready") && !has(&run, "Graph valid"), "the run tiles tell about the run: {run:?}");
        app.run.mock = false;
        assert!(window_texts(&mut app, Tab::RunHistory).iter().any(|x| x == "Live models"));
    }

    #[test]
    fn the_startup_workflow_carries_the_new_workflow_defaults() {
        // regression: startup used to seed Graph::sample() (the demo); it must honour Settings -> New workflows defaults
        let mut cfg = crate::config::Config::default();
        cfg.defaults.default_model = Some("gpt-startup".into());
        cfg.defaults.recursion_limit = Some(7);
        cfg.defaults.checkpointer = Some(true);
        let g = App::blank_graph(&cfg);
        assert_eq!(g.settings.default_model.as_str(), "gpt-startup");
        assert_eq!(g.settings.recursion_limit, 7);
        assert!(g.settings.checkpointer);
        assert_eq!((g.nodes.len(), g.state_fields.len()), (2, 1), "defaults change settings only");
    }

    #[test]
    fn startup_opens_a_blank_workflow() {
        let app = App::new();
        assert_eq!(app.workflow_name, "Untitled workflow");
        assert_eq!(app.workspace, "Workspace");
        assert_eq!(app.sel, Sel::None);
        assert!(!app.unsaved, "a fresh app is not dirty");
        assert_eq!(app.doc_count(), 1);
        let kinds: Vec<Kind> = app.graph.nodes.iter().map(|n| n.kind).collect();
        assert_eq!(kinds, vec![Kind::Start, Kind::End], "only Start and End, no demo nodes");
        assert_eq!(app.graph.state_fields, vec![("input".to_string(), "str".to_string())]);
        assert!(app.is_pristine(), "opening a file replaces the startup tab");
    }

    #[test]
    fn startup_workflow_follows_the_new_workflow_defaults() {
        let mut app = App::new();
        app.config.defaults.default_model = Some("gpt-test".into());
        app.config.defaults.recursion_limit = Some(11);
        app.config.defaults.checkpointer = Some(true);
        let g = app.new_graph();
        assert_eq!(g.settings.default_model.as_str(), "gpt-test");
        assert_eq!(g.settings.recursion_limit, 11);
        assert!(g.settings.checkpointer);
        assert_eq!((g.nodes.len(), g.state_fields.len()), (2, 1), "the defaults change settings only");
    }

    #[test]
    fn the_startup_window_renders_the_blank_workflow() {
        let mut app = App::new();
        let texts = window_texts(&mut app, Tab::Graph);
        let has = |s: &str| texts.iter().any(|x| x == s);
        assert!(has("Untitled workflow"), "the tab is titled with the workflow name: {texts:?}");
        assert!(!has("Support ticket triage"), "the demo workflow is not shown at startup: {texts:?}");
    }

    #[test]
    fn chrome_library_and_blank_workflow_render() {
        let mut app = App::new();
        app.new_workflow(0.0);
        let id = app.graph.add_node(Kind::Agent, pos2(100.0, 100.0));
        app.sel = Sel::Node(id);
        frame(&mut app, |a, ui, r| {
            a.doctabs_ui(ui, Rect::from_min_size(r.min, vec2(r.width(), DOCTABS_H)));
            a.tabs_ui(ui, Rect::from_min_size(pos2(0.0, DOCTABS_H), vec2(r.width(), TABS_H)));
            a.library_ui(ui, Rect::from_min_max(pos2(0.0, 118.0), pos2(LIBRARY_W, 886.0)), Rect::from_min_max(pos2(248.0, 118.0), pos2(1134.0, 886.0)));
            a.status_ui(ui, Rect::from_min_max(pos2(0.0, 886.0), pos2(1440.0, 920.0)));
        });
    }

    #[test]
    fn model_and_tool_node_inspectors_render() {
        let mut app = App::new();
        app.new_workflow(0.0);
        for kind in [Kind::Model, Kind::ToolNode] {
            let id = app.graph.add_node(kind, pos2(100.0, 100.0));
            app.sel = Sel::Node(id);
            frame(&mut app, |a, ui, r| a.inspector_ui(ui, r));
        }
    }

    #[test]
    fn running_state_renders_with_log_lines_and_a_waiting_prompt() {
        use crate::runview::{LineKind, RunLine, RunStatus};
        let mut app = demo();
        app.tab = Tab::RunHistory;
        app.run.status = RunStatus::Waiting;
        app.run.prompt = "Approve?".into();
        app.run.lines.push(RunLine::new(LineKind::Update, "answerer", "{}", "", 0.5, "", None));
        app.run.lines.push(RunLine::new(LineKind::Error, "Error", "boom", "", 0.9, "", None));
        frame(&mut app, |a, ui, _| a.run_view(ui, Rect::from_min_max(pos2(248.0, 118.0), pos2(1134.0, 886.0))));
    }

    #[test]
    fn document_tab_bar_renders_many_tabs_dirty_running_and_the_close_prompt() {
        let mut app = demo();
        for i in 0..14 {
            app.new_workflow(0.0);
            app.workflow_name = format!("A fairly long workflow name number {i}");
            if i % 3 == 0 {
                app.mark_dirty(0.0);
            }
        }
        app.request_close(app.active); // dirty or not, must not panic
        app.pending = Some(Pending::Close(1));
        app.mark_dirty(0.0);
        frame(&mut app, |a, ui, r| {
            a.doctabs_ui(ui, Rect::from_min_size(r.min, vec2(r.width(), DOCTABS_H)));
            a.import_modal(ui, 0.0);
        });
        // a narrow window too
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(500.0, 300.0))), ..Default::default() }, |ui| {
            app.doctabs_ui(ui, Rect::from_min_size(pos2(0.0, 0.0), vec2(500.0, DOCTABS_H)));
        });
        out.textures_delta.clear();
    }

    #[test]
    fn a_run_in_a_background_tab_keeps_going_and_finishes() {
        use crate::runview::RunStatus;
        use std::time::{Duration, Instant};
        let python_ok = std::process::Command::new("python3").args(["-c", "import langgraph"]).output().is_ok_and(|o| o.status.success());
        if !python_ok {
            return; // needs a Python with langgraph
        }
        let mut app = App::new();
        app.open_graph(crate::docs::blank_graph(), "Background".into(), false);
        let (s, e) = (app.graph.nodes[0].id, app.graph.nodes[1].id);
        let u = app.graph.add_node(Kind::UpdateState, pos2(368.0, 260.0));
        app.graph.connect(s, 0, u, 0);
        app.graph.connect(u, 0, e, 0);
        app.run.python = "python3".into();
        assert!(app.start_run(0.0), "{:?}", app.run.lines.iter().map(|l| l.body.clone()).collect::<Vec<_>>());
        let runner_tab = app.active;
        app.new_workflow(0.0); // switch away while it runs
        assert_ne!(app.active, runner_tab);
        assert!(app.doc_running(runner_tab) || app.docs[runner_tab].run.status != RunStatus::Idle);
        let t = Instant::now();
        while app.docs[runner_tab].run.active() && t.elapsed() < Duration::from_secs(60) {
            app.docs[runner_tab].run.poll(1.0);
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(app.docs[runner_tab].run.status, RunStatus::Finished, "{:?}", app.docs[runner_tab].run.lines.iter().map(|l| l.body.clone()).collect::<Vec<_>>());
        assert!(app.docs[runner_tab].run.node_run.contains_key("update_state_1"));
        // what the canvas badge tooltip shows: how often it ran and what it wrote
        assert_eq!(app.docs[runner_tab].run.node_count.get("update_state_1"), Some(&1));
        let prev = app.docs[runner_tab].run.node_preview.get("update_state_1").cloned().unwrap_or_default();
        assert!(prev.iter().any(|(k, v)| k == "counter" && v == "1"), "{prev:?}");
        // the tab we are on was not touched by the other run
        assert_eq!(app.run.status, RunStatus::Idle);
        app.switch_to(runner_tab);
        assert!(app.run.final_state.is_some());
    }

    /// A run in progress: a node that is running (halo, spinner, pill), one that failed, model and
    /// tool lines in the log. Only checks that every part renders.
    #[test]
    fn canvas_and_run_tab_render_a_run_in_progress() {
        use crate::json;
        use crate::runview::NodeRun;
        let mut app = demo();
        let idents: Vec<String> = app.graph.nodes.iter().map(|n| n.ident.clone()).collect();
        let (a, b) = (idents[1].clone(), idents[2].clone());
        app.run.started = Some(0.0);
        for ev in [
            format!(r#"{{"event":"node_start","node":"{a}"}}"#),
            format!(r#"{{"event":"llm_start","node":"{a}","model":"claude-sonnet-5-5","prompt":"hi"}}"#),
            format!(r#"{{"event":"node_start","node":"{b}"}}"#),
            format!(r#"{{"event":"tool_start","node":"{b}","tool":"bash","input":"ls"}}"#),
        ] {
            app.run.apply_event(&json::parse(&ev).unwrap(), 1.0);
        }
        app.run.status = crate::runview::RunStatus::Running;
        assert_eq!(app.run.node_run.get(&a), Some(&NodeRun::Running));
        for tab in [Tab::Graph, Tab::RunHistory] {
            app.tab = tab;
            frame(&mut app, |a, ui, r| {
                if a.tab == Tab::Graph {
                    a.canvas_ui(ui, Rect::from_min_max(pos2(248.0, 118.0), pos2(r.right() - 306.0, r.bottom() - 34.0)))
                } else {
                    a.run_view(ui, Rect::from_min_max(pos2(248.0, 118.0), pos2(1134.0, 886.0)))
                }
            });
        }
        let ev = format!(r#"{{"event":"node_error","node":"{a}","message":"boom"}}"#);
        app.run.apply_event(&json::parse(&ev).unwrap(), 2.0);
        app.tab = Tab::Graph;
        frame(&mut app, |a, ui, r| a.canvas_ui(ui, Rect::from_min_max(pos2(248.0, 118.0), pos2(r.right() - 306.0, r.bottom() - 34.0))));
    }

    /// One whole-window frame at time `t`, with an optional key press.
    fn frame_at(app: &mut App, t: f64, key: Option<(Key, Modifiers)>) {
        let ctx = egui::Context::default();
        let screen = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 920.0)));
        let mut input = egui::RawInput { screen_rect: screen, time: Some(t), ..Default::default() };
        if let Some((key, modifiers)) = key {
            input.events.push(egui::Event::ModifiersChanged(modifiers));
            input.events.push(egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers });
        }
        let mut out = ctx.run_ui(input, |ui| app.app_ui(ui));
        out.textures_delta.clear();
    }

    /// One window frame: the commands it sent to the window, and where each text was drawn.
    fn window_frame(app: &mut App, ctx: &egui::Context, close: bool, events: Vec<egui::Event>) -> (Vec<egui::ViewportCommand>, Vec<(String, egui::Rect)>) {
        fn walk(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
            match shape {
                // the full painted rect, not just its centre: a test that checks only the centre
                // cannot see text that runs off the screen (one unwrapped row is centred inside)
                egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        // as eframe does: the same window holds fewer points when the interface is drawn larger
        let screen = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 920.0) / ctx.zoom_factor()));
        let mut input = egui::RawInput { screen_rect: screen, events, ..Default::default() };
        if close {
            input.viewports.entry(egui::ViewportId::ROOT).or_default().events.push(egui::ViewportEvent::Close);
        }
        let mut out = ctx.run_ui(input, |ui| app.app_ui(ui));
        out.textures_delta.clear();
        let mut texts = vec![];
        out.shapes.iter().for_each(|s| walk(&s.shape, &mut texts));
        (out.viewport_output.remove(&egui::ViewportId::ROOT).map_or(vec![], |v| v.commands), texts)
    }

    #[cfg(target_os = "macos")]
    fn window_frame_with(app: &mut App, ctx: &egui::Context, modifiers: Modifiers, mut events: Vec<egui::Event>) -> (Vec<egui::ViewportCommand>, Vec<(String, egui::Rect)>) {
        events.insert(0, egui::Event::ModifiersChanged(modifiers));
        window_frame(app, ctx, false, events)
    }

    /// Lay the prompt out, then click the button labelled `label`.
    fn click_button(app: &mut App, ctx: &egui::Context, label: &str) -> Vec<egui::ViewportCommand> {
        window_frame(app, ctx, false, vec![]);
        let (_, texts) = window_frame(app, ctx, false, vec![]);
        let pos = texts.iter().find(|(t, _)| t == label).unwrap_or_else(|| panic!("no {label} in {texts:?}")).1.center();
        let press = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        let mut sent = window_frame(app, ctx, false, vec![egui::Event::PointerMoved(pos), press(true)]).0;
        sent.extend(window_frame(app, ctx, false, vec![press(false)]).0);
        sent
    }

    #[test]
    fn closing_the_window_with_unsaved_tabs_lists_them_and_asks() {
        use egui::ViewportCommand::{CancelClose, Close};
        let ctx = egui::Context::default();
        let mut app = App::new();
        let (sent, _) = window_frame(&mut app, &ctx, true, vec![]);
        assert!(!sent.contains(&CancelClose) && app.pending.is_none(), "nothing unsaved: the window closes");

        // the unsaved tab is not the one in front
        app.open_graph(crate::docs::blank_graph(), "Edited".into(), false);
        app.mark_dirty(0.0);
        app.open_graph(crate::docs::blank_graph(), "Untouched".into(), false);
        let (sent, _) = window_frame(&mut app, &ctx, true, vec![]);
        assert!(sent.contains(&CancelClose));
        assert!(matches!(app.pending, Some(Pending::Quit)));
        window_frame(&mut app, &ctx, false, vec![]);
        let (_, texts) = window_frame(&mut app, &ctx, false, vec![]);
        assert!(texts.iter().any(|(t, _)| t == "• Edited"), "{texts:?}");
        assert!(!texts.iter().any(|(t, _)| t == "• Untouched"), "{texts:?}");

        let sent = click_button(&mut app, &ctx, "Cancel");
        assert!(app.pending.is_none() && !app.quit_confirmed && !sent.contains(&Close));
        assert_eq!(app.doc_count(), 3);

        window_frame(&mut app, &ctx, true, vec![]);
        let escape = egui::Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        window_frame(&mut app, &ctx, false, vec![escape]);
        assert!(app.pending.is_none() && !app.quit_confirmed, "Escape cancels");

        window_frame(&mut app, &ctx, true, vec![]);
        let sent = click_button(&mut app, &ctx, "Discard and quit");
        assert!(sent.contains(&Close), "{sent:?}");
        let (sent, _) = window_frame(&mut app, &ctx, true, vec![]);
        assert!(!sent.contains(&CancelClose), "the confirmed close goes through");
    }

    #[test]
    fn a_restart_asks_about_unsaved_tabs_and_cancel_forgets_it() {
        use egui::ViewportCommand::{CancelClose, Close};
        let ctx = egui::Context::default();
        let mut app = App::new();
        app.mark_dirty(0.0);
        app.installed_for_test("999.0.0", &ctx);
        assert!(!app.restarting() && app.update_installed() == Some("999.0.0"), "unsaved work: no restart by itself");
        app.open_settings(Some(crate::settings_tab::Page::General));
        let sent = click_button(&mut app, &ctx, "Restart now");
        assert!(sent.contains(&Close) && app.restarting());
        assert!(window_frame(&mut app, &ctx, true, vec![]).0.contains(&CancelClose));
        click_button(&mut app, &ctx, "Cancel");
        assert!(!app.restarting() && app.pending.is_none(), "a later Quit only quits");
        app.pending = None;
        click_button(&mut app, &ctx, "Restart now");
        window_frame(&mut app, &ctx, true, vec![]);
        assert!(click_button(&mut app, &ctx, "Discard and restart").contains(&Close) && app.restarting());
    }

    #[test]
    fn the_window_title_names_the_workflow_in_front() {
        let ctx = egui::Context::default();
        let mut app = App::new();
        let titles = |app: &mut App| -> Vec<String> {
            let sent = window_frame(app, &ctx, false, vec![]).0;
            sent.into_iter().filter_map(|c| if let egui::ViewportCommand::Title(t) = c { Some(t) } else { None }).collect()
        };
        assert_eq!(titles(&mut app), ["Untitled workflow · Graphelier"]);
        assert!(titles(&mut app).is_empty(), "an unchanged title is not sent again");
        app.workflow_name = "Dev pipeline".into();
        assert_eq!(titles(&mut app), ["Dev pipeline · Graphelier"], "a rename is followed");
        app.workflow_name = "  ".into();
        assert_eq!(titles(&mut app), ["Graphelier"], "no name, no separator");
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn cmd_q_asks_the_window_to_close() {
        let ctx = egui::Context::default();
        let mut app = App::new();
        let q = |modifiers| egui::Event::Key { key: Key::Q, physical_key: None, pressed: true, repeat: false, modifiers };
        let (sent, _) = window_frame_with(&mut app, &ctx, Modifiers::NONE, vec![q(Modifiers::NONE)]);
        assert!(!sent.contains(&egui::ViewportCommand::Close), "Q alone does nothing");
        let (sent, _) = window_frame_with(&mut app, &ctx, Modifiers::COMMAND, vec![q(Modifiers::COMMAND)]);
        assert!(sent.contains(&egui::ViewportCommand::Close), "{sent:?}");
    }

    #[test]
    fn undo_and_redo_step_through_edits_per_tab_with_the_keyboard() {
        let mut app = demo();
        frame_at(&mut app, 0.0, None);
        let agent = app.graph.nodes.iter().find(|n| n.kind == Kind::Agent).unwrap().id;
        let count = app.graph.nodes.len();
        app.sel = Sel::Node(agent);
        frame_at(&mut app, 0.1, Some((Key::Backspace, Modifiers::NONE)));
        assert!(app.graph.node(agent).is_none(), "Backspace deleted the selected node");
        frame_at(&mut app, 1.0, None); // the edit settles into a step

        frame_at(&mut app, 1.1, Some((Key::Z, Modifiers::COMMAND)));
        assert!(app.graph.node(agent).is_some() && app.graph.nodes.len() == count, "Cmd/Ctrl+Z brings the node back");
        assert!(app.unsaved, "an undo is an unsaved change");
        frame_at(&mut app, 1.2, Some((Key::Z, Modifiers::COMMAND | Modifiers::SHIFT)));
        assert!(app.graph.node(agent).is_none(), "Cmd/Ctrl+Shift+Z deletes it again");
        frame_at(&mut app, 1.3, Some((Key::Z, Modifiers::COMMAND)));
        frame_at(&mut app, 1.4, Some((Key::Y, Modifiers::CTRL)));
        assert!(app.graph.node(agent).is_none(), "Ctrl+Y redoes too");
        frame_at(&mut app, 1.5, Some((Key::Z, Modifiers::COMMAND)));
        assert!(app.graph.node(agent).is_some());

        // a second tab has its own history; going back to the first keeps the first one's
        app.open_graph(crate::docs::blank_graph(), "Other".into(), false);
        frame_at(&mut app, 2.0, None);
        app.graph.settings.description = "edited in the second tab".into();
        app.mark_dirty(2.1);
        frame_at(&mut app, 2.1, None);
        frame_at(&mut app, 3.0, None);
        app.switch_to(0);
        frame_at(&mut app, 3.1, Some((Key::Z, Modifiers::COMMAND | Modifiers::SHIFT)));
        assert!(app.graph.node(agent).is_none(), "the first tab kept its history across the switch: its redo deletes the node again");
        app.switch_to(1);
        frame_at(&mut app, 3.2, Some((Key::Z, Modifiers::COMMAND)));
        assert_eq!(app.graph.settings.description, "", "the second tab undoes its own edit");
        frame_at(&mut app, 3.3, Some((Key::Z, Modifiers::COMMAND)));
        assert!(app.toast.as_ref().is_some_and(|(m, _, _)| m == "Nothing to undo"), "{:?}", app.toast);
    }

    /// The tools-updated tip after an Open stays until the user closes it; an ordinary toast still expires.
    #[test]
    fn the_tools_updated_tip_stays_until_it_is_closed() {
        let root = crate::safefs::test_dir().join("sticky-toast");
        let _ = std::fs::remove_dir_all(&root);
        let mut g = crate::project::from_json(include_str!("../workflows/dev_pipeline.relay.json")).unwrap().graph;
        crate::tooltpl::with_old(&mut g.tools, &["code_explore", "code_calls"]);
        // a runner hint would take the toast the tip replaces: the runner must carry the current version
        let dir = root.join("proj");
        crate::projectdir::write_dir(&dir, &crate::projectdir::to_files(&g, "Flow", "").unwrap(), &Default::default()).unwrap();
        std::fs::create_dir_all(dir.join("runner")).unwrap();
        std::fs::write(dir.join(crate::brand::WRITE.runner), crate::runtime::GRAPHELIER_RUN_PY).unwrap();
        let mut app = App::new();
        app.open_folder(&dir, 1.0);
        let t = app.toast.as_ref().expect("the refresh shows a tip");
        assert!(t.0.contains("code_explore v1 → v") && t.0.starts_with("Updated ") && t.0.contains("(unsaved)"), "{:?}", app.toast);
        assert!(t.2, "the tip is sticky");
        // long after an ordinary toast would have expired: it is still there
        frame_at(&mut app, 60.0, None);
        assert!(app.toast.as_ref().is_some_and(|t| t.2), "a sticky tip does not expire: {:?}", app.toast);
        // the × closes it: the one on the tip's own row, not another × on screen
        let ctx = egui::Context::default();
        window_frame(&mut app, &ctx, false, vec![]);
        let (_, texts) = window_frame(&mut app, &ctx, false, vec![]);
        let row = texts.iter().find(|(t, _)| t.starts_with("Updated ")).expect("the tip is on screen").1.center().y;
        let pos = texts.iter().find(|(t, p)| t == "×" && (p.center().y - row).abs() < 4.0).expect("the tip has a × of its own").1.center();
        let press = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        window_frame(&mut app, &ctx, false, vec![egui::Event::PointerMoved(pos)]);
        window_frame(&mut app, &ctx, false, vec![press(true)]);
        window_frame(&mut app, &ctx, false, vec![press(false)]);
        assert!(app.toast.is_none(), "the × closes the tip: {:?}", app.toast);
        // and an ordinary toast still expires on its own
        app.show_toast("Saved", 61.0);
        frame_at(&mut app, 65.0, None);
        assert!(app.toast.is_none(), "an ordinary toast expires: {:?}", app.toast);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A tip naming many tools stays inside the window: it wraps and its × stays on screen.
    #[test]
    fn a_long_tools_updated_tip_stays_inside_the_window() {
        let root = crate::safefs::test_dir().join("sticky-toast-long");
        let _ = std::fs::remove_dir_all(&root);
        let mut g = crate::project::from_json(include_str!("../workflows/dev_pipeline.relay.json")).unwrap().graph;
        crate::tooltpl::with_old(&mut g.tools, &["list_dir", "read_file", "grep", "git_diff", "edit_file", "write_file", "run_shell", "code_explore", "code_search", "code_calls", "code_tests"]);
        let dir = root.join("proj");
        crate::projectdir::write_dir(&dir, &crate::projectdir::to_files(&g, "Flow", "").unwrap(), &Default::default()).unwrap();
        std::fs::create_dir_all(dir.join("runner")).unwrap();
        std::fs::write(dir.join(crate::brand::WRITE.runner), crate::runtime::GRAPHELIER_RUN_PY).unwrap();
        let mut app = App::new();
        app.open_folder(&dir, 1.0);
        let msg = app.toast.as_ref().expect("the refresh shows a tip").0.clone();
        assert_eq!(msg.matches("→").count(), 11, "every outdated tool is named: {msg}");
        let ctx = egui::Context::default();
        window_frame(&mut app, &ctx, false, vec![]);
        let (_, texts) = window_frame(&mut app, &ctx, false, vec![]);
        // the × of the tip is the one on the tip's own row (another × may be on screen elsewhere)
        let row = texts.iter().find(|(t, _)| t.starts_with("Updated ")).expect("the tip is on screen").1;
        let close = texts.iter().find(|(t, p)| t == "×" && (p.center().y - row.center().y).abs() < 4.0).expect("the tip has a × of its own").1;
        assert!(close.max.x < 1440.0 && close.min.x > 0.0, "the × is inside the window: {close:?}");
        // the canvas excludes the library and inspector panels: every run of painted text must be inside it.
        // The whole painted rect, not its centre: an unwrapped row is centred inside the canvas even when it runs off it.
        let (canvas_left, canvas_right) = (app.config.panels.library_w, 1440.0 - app.config.panels.inspector_w);
        for (t, p) in &texts {
            if t.contains('v') && (t.contains("→") || t.starts_with("Updated ")) {
                assert!(p.min.x >= canvas_left && p.max.x <= canvas_right, "the run {t:?} is inside the canvas ({canvas_left}..{canvas_right}): {p:?}");
            }
        }
        // the message is longer than the canvas, so it can only be inside it if it wrapped onto another line
        let mut rows = 0usize;
        let mut widest = 0.0f32;
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 920.0))), ..Default::default() }, |ui| {
            let g = ui.painter().layout(msg.clone(), egui::FontId::new(12.0, egui::FontFamily::Proportional), egui::Color32::WHITE, 10_000.0);
            widest = g.intrinsic_size().x;
            rows = g.rows.len();
            // the same layout the tip draws, at the width it gives the text
            let wrapped = App::toast_galley(ui.painter(), &msg, (canvas_right - canvas_left - 68.0).round());
            widest = widest.max(wrapped.intrinsic_size().x);
            rows = rows.max(wrapped.rows.len());
        });
        out.textures_delta.clear();
        assert!(widest > canvas_right - canvas_left, "the message must be long enough to need wrapping: {widest} vs {}", canvas_right - canvas_left);
        assert!(rows > 1, "the message wraps onto more than one line: {rows} row(s)");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// One frame in a window of `width` by `height` pt: where each text was drawn.
    fn texts_in_window(app: &mut App, ctx: &egui::Context, width: f32, height: f32) -> Vec<(String, Rect)> {
        fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                _ => {}
            }
        }
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, height))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| app.app_ui(ui));
        out.textures_delta.clear();
        let mut texts = vec![];
        out.shapes.iter().for_each(|s| walk(&s.shape, &mut texts));
        texts
    }

    /// A word wider than a toast's text wraps inside it, and does not run under the ×. Guards the shared layout.
    #[test]
    fn a_word_wider_than_the_tip_wraps_inside_it() {
        let ctx = egui::Context::default();
        let (mut rows, mut width) = (0, 0.0f32);
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 920.0))), ..Default::default() }, |ui| {
            let g = App::toast_galley(ui.painter(), &"n".repeat(80), 200.0);
            rows = g.rows.len();
            width = g.size().x;
        });
        out.textures_delta.clear();
        assert!(rows > 1, "an unbroken word wraps onto more than one row: {rows} row(s)");
        assert!(width <= 200.5, "the wrapped rows fit the tip: {width} pt");
    }

    /// The narrowest canvas the app allows with both panels open (1100 pt window, both panels at their widest): the tip
    /// wraps inside the canvas, stays above the status bar and keeps its × on the tip.
    #[test]
    fn a_long_tip_fits_the_narrowest_canvas() {
        let root = crate::safefs::test_dir().join("sticky-toast-narrow");
        let _ = std::fs::remove_dir_all(&root);
        let mut g = crate::project::from_json(include_str!("../workflows/dev_pipeline.relay.json")).unwrap().graph;
        crate::tooltpl::with_old(&mut g.tools, &["list_dir", "read_file", "grep", "git_diff", "edit_file", "write_file", "run_shell", "code_explore", "code_search", "code_calls", "code_tests"]);
        let dir = root.join("proj");
        crate::projectdir::write_dir(&dir, &crate::projectdir::to_files(&g, "Flow", "").unwrap(), &Default::default()).unwrap();
        std::fs::create_dir_all(dir.join("runner")).unwrap();
        std::fs::write(dir.join(crate::brand::WRITE.runner), crate::runtime::GRAPHELIER_RUN_PY).unwrap();
        let mut app = App::new();
        app.open_folder(&dir, 1.0);
        app.config.panels.library_w = *crate::config::Panels::LIBRARY.end();
        app.config.panels.inspector_w = *crate::config::Panels::INSPECTOR.end();
        let msg = app.toast.as_ref().expect("the refresh shows a tip").0.clone();
        let (window_w, window_h) = (1100.0, 640.0);
        let ctx = egui::Context::default();
        texts_in_window(&mut app, &ctx, window_w, window_h);
        texts_in_window(&mut app, &ctx, window_w, window_h); // a new zoom takes effect on the frame after it is set
        // the window's size in points at the size the text is drawn
        let (window_w, window_h) = ((window_w / ctx.zoom_factor()).floor(), (window_h / ctx.zoom_factor()).floor());
        let texts = texts_in_window(&mut app, &ctx, window_w, window_h);
        // app_ui squeezes both panels so that the canvas keeps CANVAS_MIN_W: the same arithmetic gives its edges here
        let scale = (window_w - CANVAS_MIN_W) / (420.0 + 640.0);
        let (canvas_left, canvas_right) = ((420.0 * scale).floor(), window_w - (640.0 * scale).floor());
        assert!(canvas_right - canvas_left >= CANVAS_MIN_W, "the canvas keeps its minimum: {canvas_left}..{canvas_right}");
        let tip = texts.iter().find(|(t, _)| *t == msg).unwrap_or_else(|| panic!("the tip is drawn: {texts:?}")).1;
        assert!(tip.min.x >= canvas_left && tip.max.x <= canvas_right, "the tip is inside the canvas ({canvas_left}..{canvas_right}): {tip:?}");
        assert!(tip.max.y <= window_h - STATUS_H, "the tip is above the status bar: {tip:?}");
        assert!(tip.height() > 30.0, "the tip wraps onto more than one row at this width: {tip:?}");
        let close = texts.iter().find(|(t, p)| t == "×" && (p.center().y - tip.center().y).abs() < 4.0).unwrap_or_else(|| panic!("the tip has a ×: {texts:?}")).1;
        assert!(close.min.x >= canvas_left && close.max.x <= canvas_right, "the × is inside the canvas: {close:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A sticky tip does not wake the window every 200 ms the way an ordinary tip does: it stays until the user closes it.
    #[test]
    fn a_sticky_tip_does_not_schedule_repaints() {
        let delays = std::sync::Arc::new(std::sync::Mutex::new(Vec::<std::time::Duration>::new()));
        let ctx = egui::Context::default();
        let seen = delays.clone();
        ctx.set_repaint_observer(move |info| seen.lock().unwrap().push(info.delay));
        let tick = std::time::Duration::from_millis(200);
        let mut app = App::new();
        app.show_toast("Saved", 1.0);
        texts_in_window(&mut app, &ctx, 1440.0, 920.0);
        assert!(delays.lock().unwrap().contains(&tick), "an ordinary tip wakes the window: {:?}", delays.lock().unwrap());
        delays.lock().unwrap().clear();
        app.show_toast_sticky("Updated code_explore v1 → v2 (unsaved)", 1.0);
        texts_in_window(&mut app, &ctx, 1440.0, 920.0);
        assert!(!delays.lock().unwrap().contains(&tick), "a sticky tip does not wake the window: {:?}", delays.lock().unwrap());
    }

    /// The sticky tip is about the project it was raised for: that project's tab closing takes it away, another tab's does not.
    #[test]
    fn closing_the_opened_project_clears_its_tip_and_another_tab_keeps_it() {
        let root = crate::safefs::test_dir().join("sticky-toast-close");
        let _ = std::fs::remove_dir_all(&root);
        let mut g = crate::project::from_json(include_str!("../workflows/dev_pipeline.relay.json")).unwrap().graph;
        crate::tooltpl::with_old(&mut g.tools, &["code_explore"]);
        let dir = root.join("proj");
        crate::projectdir::write_dir(&dir, &crate::projectdir::to_files(&g, "Flow", "").unwrap(), &Default::default()).unwrap();
        std::fs::create_dir_all(dir.join("runner")).unwrap();
        std::fs::write(dir.join(crate::brand::WRITE.runner), crate::runtime::GRAPHELIER_RUN_PY).unwrap();
        let mut app = App::new();
        app.open_folder(&dir, 1.0);
        assert!(app.toast.as_ref().is_some_and(|t| t.2), "the tip is raised: {:?}", app.toast);
        // two more tabs, added without a toast (a toast would replace the tip)
        app.open_graph(app.new_graph(), "Second".into(), false);
        app.open_graph(app.new_graph(), "Third".into(), false);
        assert_eq!(app.doc_count(), 3);
        app.close_doc(1); // another tab: the tip stays
        assert!(app.toast.as_ref().is_some_and(|t| t.2), "closing another tab keeps the tip: {:?}", app.toast);
        app.close_doc(0); // the opened project's tab, which is not the active one
        assert!(app.toast.is_none() && app.tip_project.is_none(), "closing its tab takes the tip: {:?}", app.toast);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Opening a second project replaces the first's tip: a stale tip must not linger (single toast, no queue).
    #[test]
    fn opening_another_project_replaces_the_tip() {
        let root = crate::safefs::test_dir().join("sticky-toast-replace");
        let _ = std::fs::remove_dir_all(&root);
        let mut g = crate::project::from_json(include_str!("../workflows/dev_pipeline.relay.json")).unwrap().graph;
        crate::tooltpl::with_old(&mut g.tools, &["code_explore"]);
        let dir_a = root.join("a");
        crate::projectdir::write_dir(&dir_a, &crate::projectdir::to_files(&g, "A", "").unwrap(), &Default::default()).unwrap();
        let mut g = crate::project::from_json(include_str!("../workflows/dev_pipeline.relay.json")).unwrap().graph;
        crate::tooltpl::with_old(&mut g.tools, &["code_calls"]);
        let dir_b = root.join("b");
        crate::projectdir::write_dir(&dir_b, &crate::projectdir::to_files(&g, "B", "").unwrap(), &Default::default()).unwrap();
        let mut app = App::new();
        app.open_folder(&dir_a, 1.0);
        let first = app.toast.as_ref().expect("the first project's tip").0.clone();
        assert!(first.contains("code_explore"), "{first}");
        app.open_folder(&dir_b, 2.0);
        let second = app.toast.as_ref().expect("the second project's tip").0.clone();
        assert!(second.contains("code_calls") && !second.contains(&first), "the new tip replaces the old one: {second}");
        assert!(app.toast.as_ref().is_some_and(|t| t.2), "the replacement is sticky too: {:?}", app.toast);
        // and it does not expire later on
        frame_at(&mut app, 60.0, None);
        assert!(app.toast.as_ref().is_some_and(|t| t.2), "still there: {:?}", app.toast);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Opening a project whose tools are current shows no tip at all (the "Opened" toast alone).
    #[test]
    fn opening_a_project_with_current_tools_shows_no_tip() {
        let root = crate::safefs::test_dir().join("sticky-toast-clean");
        let _ = std::fs::remove_dir_all(&root);
        let mut g = crate::project::from_json(include_str!("../workflows/dev_pipeline.relay.json")).unwrap().graph;
        crate::tooltpl::with_old(&mut g.tools, &["code_explore", "code_calls"]);
        crate::tooltpl::refresh(&mut g.tools);
        let dir = root.join("proj");
        crate::projectdir::write_dir(&dir, &crate::projectdir::to_files(&g, "Flow", "").unwrap(), &Default::default()).unwrap();
        let mut app = App::new();
        app.open_folder(&dir, 1.0);
        assert!(app.toast.as_ref().is_some_and(|(m, _, _)| m.starts_with("Opened ")), "{:?}", app.toast);
        assert!(!app.toast.as_ref().is_some_and(|t| t.2 || t.0.contains("Updated")), "no tip when nothing was refreshed: {:?}", app.toast);
        let _ = std::fs::remove_dir_all(&root);
    }

    fn key_press(app: &mut App, key: Key, modifiers: Modifiers) {
        let ctx = egui::Context::default();
        let screen = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 920.0)));
        // one frame to lay things out, one with the key
        let mut input = egui::RawInput { screen_rect: screen, ..Default::default() };
        let mut out = ctx.run_ui(input.clone(), |ui| app.app_ui(ui));
        out.textures_delta.clear();
        input.events.push(egui::Event::ModifiersChanged(modifiers));
        input.events.push(egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers });
        let mut out = ctx.run_ui(input, |ui| app.app_ui(ui));
        out.textures_delta.clear();
    }

    #[test]
    fn settings_opens_with_ctrl_comma_hides_the_workflow_chrome_and_closes_with_ctrl_w() {
        let mut app = demo();
        let before = window_texts(&mut app, Tab::Graph);
        assert!(before.iter().any(|t| t == "Run workflow") && before.iter().any(|t| t == "Graph"), "the workflow's own chrome");
        key_press(&mut app, Key::Comma, Modifiers::COMMAND);
        assert!(app.settings_tab.open && app.settings_tab.active);
        let t = window_texts(&mut app, Tab::Graph);
        assert!(t.iter().any(|x| x == "Settings") && t.iter().any(|x| x == "General"), "{t:?}");
        for gone in ["Run workflow", "Graph", "State & tools", "Node library"] {
            assert!(!t.iter().any(|x| x == gone), "{gone} is not shown while Settings is in front");
        }
        // the workflow underneath is untouched, and keys do not reach it
        let nodes = app.graph.nodes.len();
        app.sel = Sel::Node(app.graph.nodes[0].id);
        key_press(&mut app, Key::Backspace, Modifiers::NONE);
        assert_eq!(app.graph.nodes.len(), nodes, "Backspace does not delete a node you cannot see");
        key_press(&mut app, Key::Enter, Modifiers::COMMAND);
        assert!(!app.run.active(), "Run is not started from Settings");
        // Ctrl+W closes Settings, not the workflow
        let docs = app.doc_count();
        key_press(&mut app, Key::W, Modifiers::COMMAND);
        assert!(!app.settings_tab.open && !app.settings_tab.active);
        assert_eq!(app.doc_count(), docs);
        let t = window_texts(&mut app, Tab::Graph);
        assert!(t.iter().any(|x| x == "Run workflow") && t.iter().any(|x| x == "Graph"));
    }

    const RUN_TEXT: &str = concat!(
        "{\"k\":\"head\",\"v\":1,\"workflow\":\"wf\",\"mock\":true,\"unix\":1000,\"input\":\"{\\\"task\\\": \\\"Fix the thing\\\"}\"}\n",
        "{\"k\":\"ev\",\"t\":0.5,\"e\":{\"event\":\"node_start\",\"node\":\"dev_agent\"}}\n",
        "{\"k\":\"ev\",\"t\":1.0,\"e\":{\"event\":\"llm_end\",\"node\":\"dev_agent\",\"model\":\"m-1\",\"ms\":500,\"text\":\"x\",\"input_tokens\":1000,\"output_tokens\":20,\"cached_tokens\":900}}\n",
        "{\"k\":\"ev\",\"t\":3.0,\"e\":{\"event\":\"node_end\",\"node\":\"dev_agent\"}}\n",
        "{\"k\":\"ev\",\"t\":4.0,\"e\":{\"event\":\"done\",\"state\":{\"report\":\"All good\"}}}\n"
    );

    #[test]
    fn the_run_viewer_opens_with_its_shortcut_shows_the_run_in_both_palettes_and_stays_out_of_the_workflow() {
        let mut app = demo();
        app.run = crate::runview::RunState::replay(RUN_TEXT).expect("replays");
        key_press(&mut app, Key::R, Modifiers::COMMAND | Modifiers::SHIFT);
        assert!(app.rundash.open && app.rundash.active);
        assert_eq!(app.rundash.pick, crate::rundash::Pick::Live, "the run in front is shown first");
        for dark in [true, false] {
            app.config.appearance = if dark { crate::theme::Appearance::Dark } else { crate::theme::Appearance::Light };
            let t = window_texts(&mut app, Tab::Graph);
            for want in ["Run viewer", "Fix the thing", "Run timeline", "Recent activity", "Dev agent", "The run finished cleanly"] {
                assert!(t.iter().any(|x| x.contains(want)), "{want} missing (dark={dark}): {t:?}");
            }
            for gone in ["Run workflow", "Node library"] {
                assert!(!t.iter().any(|x| x == gone), "{gone} is not shown while the Run viewer is in front");
            }
        }
        // Keys do not reach the workflow underneath.
        key_press(&mut app, Key::Enter, Modifiers::COMMAND);
        assert!(app.run.handle.is_none(), "Run is not started from the Run viewer");
        // Settings and the Run viewer take turns in front; both stay open as tabs.
        app.open_settings(None);
        assert!(app.settings_tab.active && !app.rundash.active && app.rundash.open);
        app.open_rundash();
        assert!(app.rundash.active && !app.settings_tab.active && app.settings_tab.open);
        for active in [true, false] {
            app.rundash.active = active;
            frame(&mut app, |a, ui, r| a.doctabs_ui(ui, Rect::from_min_size(r.min, vec2(r.width(), DOCTABS_H))));
        }
        app.rundash.active = true;
        key_press(&mut app, Key::W, Modifiers::COMMAND);
        assert!(!app.rundash.open && !app.rundash.active && app.settings_tab.open);
        // Choosing a workflow tab brings it in front of the Run viewer too.
        app.open_rundash();
        app.new_workflow(0.0);
        app.switch_to(0);
        assert!(!app.rundash.active && app.rundash.open);
    }

    /// One frame of the whole window with the system reporting `system`; the fill behind everything and the commands
    /// sent to the window.
    fn themed_frame(app: &mut App, ctx: &egui::Context, system: Option<egui::Theme>) -> (egui::Color32, Vec<egui::ViewportCommand>) {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 920.0))), system_theme: system, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| app.app_ui(ui));
        out.textures_delta.clear();
        let behind = out.shapes.iter().find_map(|cs| match &cs.shape {
            egui::Shape::Rect(r) => Some(r.fill),
            _ => None,
        });
        (behind.expect("the window is filled"), out.viewport_output.into_values().flat_map(|v| v.commands).collect())
    }

    #[test]
    fn auto_follows_the_system_while_running_and_light_and_dark_do_not() {
        use crate::theme::{Appearance, DARK, LIGHT};
        use egui::{Theme, ViewportCommand};
        let (mut app, ctx) = (demo(), egui::Context::default());
        assert_eq!(app.config.appearance, Appearance::Auto);
        assert_eq!(themed_frame(&mut app, &ctx, None).0, LIGHT.panel, "light when the system does not say");
        assert_eq!(themed_frame(&mut app, &ctx, Some(Theme::Dark)).0, DARK.panel);
        assert_eq!(themed_frame(&mut app, &ctx, Some(Theme::Light)).0, LIGHT.panel);
        app.config.appearance = Appearance::Dark;
        assert_eq!(themed_frame(&mut app, &ctx, Some(Theme::Light)).0, DARK.panel);
        assert!(ctx.global_style().visuals.dark_mode, "egui's own widgets follow");
        app.config.appearance = Appearance::Light;
        assert_eq!(themed_frame(&mut app, &ctx, Some(Theme::Dark)).0, LIGHT.panel);
        assert!(!ctx.global_style().visuals.dark_mode);
        // Back to Auto, the window is first given the theme last heard of, then left to the system.
        app.config.appearance = Appearance::Auto;
        let (_, commands) = themed_frame(&mut app, &ctx, Some(Theme::Dark));
        let themes: Vec<_> = commands.into_iter().filter(|c| matches!(c, ViewportCommand::SetTheme(_))).collect();
        assert_eq!(themes, [ViewportCommand::SetTheme(egui::SystemTheme::Dark), ViewportCommand::SetTheme(egui::SystemTheme::SystemDefault)]);
    }

    #[test]
    fn the_appearance_is_chosen_on_the_appearance_settings_page() {
        let mut app = demo();
        app.open_settings(Some(crate::settings_tab::Page::Appearance));
        let texts = window_texts(&mut app, Tab::Graph);
        for want in ["Theme", "Auto", "Light", "Dark", "Tint", "Violet", "Cream", "Apricot", "Ocean", "Rose", "Graphite", "Interface font", "Inter", "System font", "Code font", "IBM Plex Mono", "Text weight", "Text size", "Small", "Medium", "Large"] {
            assert!(texts.iter().any(|t| t.eq_ignore_ascii_case(want)), "{want} missing: {texts:?}");
        }
    }

    #[test]
    fn the_run_viewer_lists_saved_runs_of_the_project_and_shows_the_newest() {
        let dir = crate::safefs::test_dir().join("rundash-app");
        let _ = std::fs::remove_dir_all(&dir);
        let runs = dir.join(".graphelier").join("runs");
        let mut rec = crate::history::Recorder::start(&runs, "wf", true, "{\"task\": \"Saved task\"}").expect("starts");
        for (t, e) in [(0.5, r#"{"event":"node_start","node":"writer"}"#), (2.5, r#"{"event":"node_end","node":"writer"}"#), (3.0, r#"{"event":"done","state":{}}"#)] {
            rec.write(&crate::history::rec_event(t, &crate::json::parse(e).expect("json")));
        }
        let id = rec.id.clone();
        rec.write_meta(&crate::history::Meta { id: id.clone(), workflow: "wf".into(), mock: true, unix: rec.unix, outcome: crate::history::Outcome::Finished, seconds: 3.0, llm_calls: 0, tool_calls: 0, tokens_in: 0, tokens_out: 0, tokens_cached: 0, profile: String::new() });

        let mut app = demo();
        app.project_path = Some(dir.join("wf.relay.json"));
        app.open_rundash();
        let ctx = egui::Context::default();
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 920.0))), ..Default::default() };
        texts_until(&mut app, &ctx, &input, "Saved task");
        assert_eq!(app.rundash.pick, crate::rundash::Pick::Saved(id));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_activity_view_lists_every_step_and_shows_the_selected_one() {
        let feed = |s: &mut crate::runview::RunState, t: f64, e: &str| s.ingest(&crate::json::parse(e).unwrap(), t);
        let mut run = crate::runview::RunState::new();
        run.status = crate::runview::RunStatus::Running;
        run.started = Some(0.0);
        feed(&mut run, 0.5, r#"{"event":"node_start","node":"dev_agent"}"#);
        feed(&mut run, 0.6, r#"{"event":"llm_start","node":"dev_agent","model":"m-1","prompt":"Go","system":"Be careful"}"#);
        feed(&mut run, 1.0, r#"{"event":"llm_end","node":"dev_agent","model":"m-1","ms":400,"text":"I will run the tests","input_tokens":1000,"output_tokens":20,"tool_calls":["run_shell"]}"#);
        feed(&mut run, 1.1, r#"{"event":"tool_start","node":"dev_agent","tool":"run_shell","id":"a","input":"{\"command\": \"cargo test\"}"}"#);
        feed(&mut run, 3.0, r#"{"event":"tool_end","node":"dev_agent","tool":"run_shell","id":"a","ms":1900,"output":"2 failed\n[exit code 101]","chars":24}"#);
        feed(&mut run, 3.1, r#"{"event":"tool_start","node":"dev_agent","tool":"read_file","id":"b","input":"{\"path\": \"src/lib.rs\"}"}"#);
        let rep = crate::rundash::report::from_run(&run, "live", "local", "wf", None, 4.0);
        let titles: Vec<&str> = rep.steps.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, ["I will run the tests", "run_shell  cargo test", "read_file  src/lib.rs"]);
        assert!(rep.steps[1].failed && rep.steps[1].depth == 1, "a tool sits under the call that asked for it");
        assert!(rep.steps[0].blocks.iter().any(|(l, t)| *l == "System prompt" && t == "Be careful"));
        assert!(rep.steps[2].running && rep.steps[2].secs.is_none(), "a call in flight is a step too");

        let mut app = demo();
        app.run = run;
        app.open_rundash();
        app.rundash.act.open = true;
        let t = window_texts(&mut app, Tab::Graph);
        for want in ["← Overview", "Activity", "Errors", "Dev agent", "cargo test", "read_file"] {
            assert!(t.iter().any(|x| x.contains(want)), "{want} missing: {t:?}");
        }
        // the selected step shows everything recorded about it
        app.rundash.act.paused = true;
        app.rundash.act.selected = Some(crate::rundash::activity::Key::Step(Some(0), 1));
        for dark in [true, false] {
            app.config.appearance = if dark { crate::theme::Appearance::Dark } else { crate::theme::Appearance::Light };
            let t = window_texts(&mut app, Tab::Graph);
            for want in ["Exit code", "101", "Input", "Output", "command: cargo test", "2 failed"] {
                assert!(t.iter().any(|x| x.contains(want)), "{want} missing: {t:?}");
            }
        }
        // a click on a row selects it
        let ctx = egui::Context::default();
        let screen = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 920.0)));
        let draw = |app: &mut App, events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: screen, events, ..Default::default() }, |ui| app.app_ui(ui));
            out.textures_delta.clear();
            out.shapes
        };
        draw(&mut app, vec![]);
        let at = draw(&mut app, vec![])
            .iter()
            .find_map(|cs| match &cs.shape {
                egui::Shape::Text(t) if t.galley.text().starts_with("read_file  src") => Some(t.pos + vec2(4.0, 4.0)),
                _ => None,
            })
            .expect("the running call is listed");
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        draw(&mut app, vec![egui::Event::PointerMoved(at)]);
        draw(&mut app, vec![button(true)]);
        draw(&mut app, vec![button(false)]);
        assert_eq!(app.rundash.act.selected, Some(crate::rundash::activity::Key::Step(Some(0), 2)));
        app.rundash.act.filter = crate::rundash::activity::Filter::Model;
        let t = window_texts(&mut app, Tab::Graph);
        assert!(!t.iter().any(|x| x.starts_with("run_shell")), "tool rows are filtered out: {t:?}");
        key_press(&mut app, Key::Escape, Modifiers::NONE);
        assert!(!app.rundash.act.open, "Esc goes back to the overview");
        let t = window_texts(&mut app, Tab::Graph);
        assert!(t.iter().any(|x| x.contains("Open activity")), "{t:?}");
    }

    #[test]
    fn the_activity_view_follows_searches_moves_by_key_and_exports() {
        use crate::rundash::activity::Key as Row;
        let feed = |app: &mut App, t: f64, e: &str| app.run.ingest(&crate::json::parse(e).unwrap(), t);
        let mut app = demo();
        app.run = crate::runview::RunState::new();
        app.run.status = crate::runview::RunStatus::Running;
        app.run.started = Some(0.0);
        feed(&mut app, 0.5, r#"{"event":"node_start","node":"dev_agent"}"#);
        feed(&mut app, 1.0, r#"{"event":"llm_end","node":"dev_agent","model":"m-1","ms":400,"text":"I will run the tests","tool_calls":["run_shell"]}"#);
        feed(&mut app, 3.0, r#"{"event":"tool_end","node":"dev_agent","tool":"run_shell","id":"a","ms":1900,"output":"Needle ``` 2 failed\n[exit code 101]","chars":24}"#);
        app.open_rundash();
        let ctx = egui::Context::default();
        let screen = Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 920.0)));
        let draw = |app: &mut App, events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: screen, events, ..Default::default() }, |ui| app.app_ui(ui));
            out.textures_delta.clear();
            out.shapes.iter().filter_map(|cs| if let egui::Shape::Text(t) = &cs.shape { Some(t.galley.text().to_string()) } else { None }).collect::<Vec<_>>()
        };
        let press = |key| egui::Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers: Modifiers::NONE };
        draw(&mut app, vec![]);
        let rep = crate::rundash::report::from_run(&app.run, "live", "local", "wf", None, 4.0);
        app.rundash.act.show(&rep, None);

        // follow: the newest step stays selected
        draw(&mut app, vec![]);
        assert_eq!(app.rundash.act.selected, Some(Row::Step(Some(0), 1)));
        feed(&mut app, 3.2, r#"{"event":"llm_end","node":"dev_agent","model":"m-1","ms":100,"text":"Fixing it"}"#);
        app.rundash.live_key_reset();
        draw(&mut app, vec![]);
        assert_eq!(app.rundash.act.selected, Some(Row::Step(Some(0), 2)));

        // moving by key stops following, and says what is new since
        draw(&mut app, vec![press(Key::ArrowUp)]);
        assert_eq!(app.rundash.act.selected, Some(Row::Step(Some(0), 1)));
        assert!(app.rundash.act.paused);
        feed(&mut app, 3.5, r#"{"event":"llm_end","node":"dev_agent","model":"m-1","ms":100,"text":"Done"}"#);
        app.rundash.live_key_reset();
        draw(&mut app, vec![]);
        let t = draw(&mut app, vec![]);
        assert_eq!(app.rundash.act.selected, Some(Row::Step(Some(0), 1)));
        assert!(t.iter().any(|x| x == "Jump to latest (1 new)"), "{t:?}");

        // left goes to the pass, then closes it; right opens it and steps in
        draw(&mut app, vec![press(Key::ArrowLeft)]);
        assert_eq!(app.rundash.act.selected, Some(Row::Pass(0)));
        draw(&mut app, vec![press(Key::ArrowLeft)]);
        assert!(!draw(&mut app, vec![]).iter().any(|x| x == "Fixing it"), "the pass is closed");
        draw(&mut app, vec![press(Key::ArrowRight)]);
        draw(&mut app, vec![press(Key::ArrowRight)]);
        assert_eq!(app.rundash.act.selected, Some(Row::Step(Some(0), 0)));
        draw(&mut app, vec![press(Key::E)]);
        assert_eq!(app.rundash.act.selected, Some(Row::Step(Some(0), 1)), "E goes to the failed call");

        // `/` searches titles and texts; Esc clears, then leaves the field, then the view
        draw(&mut app, vec![egui::Event::Text("/".into())]);
        draw(&mut app, vec![egui::Event::Text("needle".into())]);
        assert_eq!(app.rundash.act.query, "needle");
        let t = draw(&mut app, vec![]);
        assert!(t.iter().any(|x| x.starts_with("failed · run_shell")) && !t.iter().any(|x| x == "Fixing it"), "{t:?}");
        draw(&mut app, vec![press(Key::Escape)]);
        draw(&mut app, vec![]);
        assert!(app.rundash.act.open);
        if !app.rundash.act.query.is_empty() {
            draw(&mut app, vec![press(Key::Escape)]);
        }
        assert!(app.rundash.act.query.is_empty() && app.rundash.act.open);
        draw(&mut app, vec![]);
        draw(&mut app, vec![press(Key::Escape)]);
        assert!(!app.rundash.act.open);

        // export holds every step, whatever is on screen
        let rep = crate::rundash::report::from_run(&app.run, "live", "local", "wf", None, 4.0);
        let md = crate::rundash::activity::markdown(&rep);
        for want in ["# wf: Running", "I will run the tests", "### run_shell", "Exit code: 101", "````\nNeedle ``` 2 failed", "Fixing it", "Done"] {
            assert!(md.contains(want), "{want} missing:\n{md}");
        }
    }

    /// Draw the window until a text on it contains `until`, and return every text shown. The wait is measured in time, not
    /// in frames, and is longer than a provider may take: frames stay quick on a busy machine while Python starts slowly.
    fn texts_until(app: &mut App, ctx: &egui::Context, input: &egui::RawInput, until: &str) -> String {
        let end = std::time::Instant::now() + crate::rundash::exec::TIMEOUT + std::time::Duration::from_secs(15);
        loop {
            let mut out = ctx.run_ui(input.clone(), |ui| app.app_ui(ui));
            let texts = out.shapes.iter().filter_map(|cs| if let egui::Shape::Text(t) = &cs.shape { Some(t.galley.text().to_string()) } else { None }).collect::<Vec<_>>().join("|");
            out.textures_delta.clear();
            if texts.contains(until) {
                return texts;
            }
            assert!(std::time::Instant::now() < end, "“{until}” was not shown: {texts}");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn the_run_viewer_asks_langfuse_when_it_is_the_source_and_says_why_it_cannot() {
        let mut app = demo();
        app.graph.env = vec![crate::env::EnvVar::new("LANGFUSE_PUBLIC_KEY", "pk", false), crate::env::EnvVar::new("LANGFUSE_SECRET_KEY", "sk-unreachable", true), crate::env::EnvVar::new("LANGFUSE_HOST", "http://127.0.0.1:1", false)];
        app.open_rundash();
        app.rundash.source = 1;
        let ctx = egui::Context::default();
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 920.0))), ..Default::default() };
        let texts = texts_until(&mut app, &ctx, &input, "Couldn't read the list of runs");
        assert!(!texts.contains("sk-unreachable"));
        assert!(texts.contains("Last 24 hours") && texts.contains("All traces"), "range and workflow filter are offered: {texts}");
    }

    #[test]
    fn the_run_viewer_reads_langfuse_from_the_profile_picked_there() {
        use crate::config::Cell;
        let mut app = demo();
        app.config.set_default_vars(&[EnvVar::new("LANGFUSE_PUBLIC_KEY", "", true), EnvVar::new("LANGFUSE_SECRET_KEY", "", true), EnvVar::new("LANGFUSE_BASE_URL", "", false)]);
        let other = app.config.add_profile("Tracing", crate::config::Start::Blank);
        for (name, value) in [("LANGFUSE_PUBLIC_KEY", "pk"), ("LANGFUSE_SECRET_KEY", "sk-unreachable"), ("LANGFUSE_BASE_URL", "http://127.0.0.1:1")] {
            app.config.set_cell(&other, name, Some(Cell::Value(value.into())));
        }
        app.open_rundash();
        app.rundash.source = 1;
        let ctx = egui::Context::default();
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 920.0))), ..Default::default() };
        let before = texts_until(&mut app, &ctx, &input, "Langfuse needs");
        assert!(before.contains("Profile: Default"), "{before}");
        app.rundash.langfuse_profile = Some(other);
        let after = texts_until(&mut app, &ctx, &input, "Couldn't read the list of runs");
        assert!(after.contains("Profile: Tracing") && !after.contains("sk-unreachable"), "{after}");
        assert_eq!(app.profile_id(), crate::config::DEFAULT_ID, "the tab still runs with its own profile");
        // in the narrowest window the pickers still leave room for the workflow's name
        let narrow = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1100.0, 640.0))), ..Default::default() };
        let mut left = f32::MAX;
        for _ in 0..3 {
            let mut out = ctx.run_ui(narrow.clone(), |ui| app.app_ui(ui));
            left = out.shapes.iter().filter_map(|cs| if let egui::Shape::Text(t) = &cs.shape { t.galley.text().starts_with("Profile:").then_some(t.pos.x) } else { None }).fold(f32::MAX, f32::min);
            out.textures_delta.clear();
        }
        assert!(left > 180.0 && left < 1100.0, "profile picker at {left}");
    }

    #[test]
    fn choosing_a_workflow_tab_brings_it_in_front_of_settings_and_settings_stays_open() {
        let mut app = demo();
        app.new_workflow(0.0);
        app.open_settings(Some(crate::settings_tab::Page::Python));
        assert!(app.settings_tab.active);
        app.switch_to(0);
        assert!(!app.settings_tab.active && app.settings_tab.open, "Settings stays as a tab");
        app.open_settings(None);
        assert!(app.settings_tab.active);
        assert_eq!(app.settings_tab.page, crate::settings_tab::Page::Python, "it remembers its page");
        // the tab row renders both states
        for active in [true, false] {
            app.settings_tab.active = active;
            frame(&mut app, |a, ui, r| a.doctabs_ui(ui, Rect::from_min_size(r.min, vec2(r.width(), DOCTABS_H))));
        }
    }

    #[test]
    fn the_effective_environment_is_the_selected_profile_overridden_by_the_workflow() {
        use crate::config::Cell;
        let mut app = demo();
        app.config.set_default_vars(&[EnvVar::new("LLM_MODEL", "openai:a", false), EnvVar::new("OPENAI_API_KEY", "sk-profile", true), EnvVar::new("LLM_TIMEOUT", "30", false)]);
        app.graph.env = vec![EnvVar::new("LLM_MODEL", "anthropic:b", false), EnvVar::new("OPENAI_API_KEY", "", true)];
        let get = |app: &App, k: &str| app.effective_env().into_iter().find(|(n, _)| n == k).map(|(_, v)| v);
        assert_eq!(get(&app, "LLM_MODEL").as_deref(), Some("anthropic:b"), "the workflow's value wins");
        assert_eq!(get(&app, "OPENAI_API_KEY").as_deref(), Some("sk-profile"), "an empty workflow value falls through");
        assert_eq!(get(&app, "LLM_TIMEOUT").as_deref(), Some("30"));
        // Another profile is not layered over Default: what it has no cell for is Not set.
        let other = app.config.add_profile("Other", crate::config::Start::Blank);
        assert_eq!(other, "other");
        app.config.set_cell("other", "LLM_TIMEOUT", Some(Cell::Value("5".into())));
        app.profile = "other".into();
        assert_eq!(get(&app, "LLM_TIMEOUT").as_deref(), Some("5"));
        assert_eq!(get(&app, "OPENAI_API_KEY"), None, "Default's key does not reach another profile");
        assert_eq!(get(&app, "LLM_MODEL").as_deref(), Some("anthropic:b"), "the workflow still wins");
    }

    #[test]
    fn a_run_finds_the_virtual_environment_of_its_project_and_names_the_reason() {
        let dir = crate::safefs::test_dir().join("python-test");
        let _ = std::fs::remove_dir_all(&dir);
        let py = dir.join(".venv/bin/python");
        std::fs::create_dir_all(py.parent().unwrap()).unwrap();
        std::fs::write(&py, "").unwrap();
        let mut app = demo();
        app.project_path = Some(dir.join("flow.relay.json"));
        app.run.python = String::new();
        let c = app.run_python();
        assert_eq!(c.path, py.display().to_string());
        assert!(c.why.contains("project folder"), "{}", c.why);
        app.run.python = "/my/python".into();
        assert_eq!(app.run_python().path, "/my/python", "what is typed in the Run options wins");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn state_tab_renders_the_environment_section_with_secret_and_plain_variables() {
        let mut app = demo();
        app.graph.env = vec![EnvVar::new("OPENAI_BASE_URL", "http://localhost:8000/v1", false), EnvVar::new("OPENAI_API_KEY", "sk-x", true), EnvVar::default()];
        app.config.set_default_vars(&[EnvVar::new("ANTHROPIC_API_KEY", "sk-y", true), EnvVar::new("ANTHROPIC_API_KEY", "", true)]);
        app.tab = Tab::StateSchema;
        app.state_page = crate::settings_view::StatePage::Variables;
        frame(&mut app, |a, ui, r| a.settings_view(ui, r));
    }

    #[test]
    fn the_state_tab_lists_the_variables_the_workflow_uses_and_checks_them_against_a_profile() {
        let mut app = demo();
        app.config.set_default_vars(&[EnvVar::new("ANTHROPIC_API_KEY", "sk-prod-like-secret", true)]);
        let mut model = EnvVar::new("LLM_MODEL", "", false);
        model.description = "which model".into();
        model.optional = true;
        app.graph.env = vec![model, EnvVar::new("TEAM_TOKEN", "tok-local-secret", true)];
        let t = {
            app.tab = Tab::StateSchema;
            app.state_page = crate::settings_view::StatePage::Variables;
            let ctx = egui::Context::default();
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 3000.0))), ..Default::default() };
            let mut texts = vec![];
            for _ in 0..3 {
                let mut out = ctx.run_ui(input.clone(), |ui| {
                    let r = ui.max_rect();
                    app.settings_view(ui, r);
                });
                texts = out.shapes.iter().filter_map(|cs| if let egui::Shape::Text(t) = &cs.shape { Some(t.galley.text().to_string()) } else { None }).collect::<Vec<_>>();
                out.textures_delta.clear();
            }
            texts
        };
        let has = |s: &str| t.iter().any(|x| x.contains(s));
        assert!(t.iter().any(|x| x == "Variables this workflow uses"), "{t:?}");
        assert!(has("TEAM_TOKEN") && has("LLM_MODEL") && has("optional, not set") && has("missing: production must set it"), "{t:?}");
        assert!(has("Production has to set: TEAM_TOKEN (secret)"), "{t:?}");
        assert!(has("provided by the profile"), "the key Default provides: {t:?}");
        assert!(has("ANTHROPIC_API_KEY") && !has("Production has to set: TEAM_TOKEN (secret), ANTHROPIC_API_KEY"), "the implied key is provided: {t:?}");
        assert!(t.iter().any(|x| x == "Declare"), "an implied key can be declared");
        assert!(!has("sk-prod-like-secret") && !has("tok-local-secret"), "no secret value on the page");
    }

    /// A mock run in a saved project is kept under `.graphelier/runs`, listed, and can be opened and compared later.
    #[test]
    fn a_run_is_saved_next_to_the_project_listed_opened_and_compared() {
        use crate::runview::RunStatus;
        use std::time::{Duration, Instant};
        let python_ok = std::process::Command::new("python3").args(["-c", "import langgraph, langchain"]).output().is_ok_and(|o| o.status.success());
        if !python_ok {
            return;
        }
        let dir = crate::history::tests::temp("e2e");
        let mut app = App::new();
        app.config.set_default_vars(&[]);
        app.open_graph(crate::docs::blank_graph(), "Saved".into(), false);
        let (s, e) = (app.graph.nodes[0].id, app.graph.nodes[1].id);
        let a = app.graph.add_node(Kind::Agent, pos2(368.0, 260.0));
        app.graph.node_mut(a).unwrap().cfg.prompt = "{state.input}".into();
        app.graph.settings.default_model = "$GRAPHLR_UNSET_MODEL_VAR".into();
        app.graph.connect(s, 0, a, 0);
        app.graph.connect(a, 0, e, 0);
        app.project_path = Some(dir.join("flow.relay.json"));
        app.run.python = "python3".into();
        app.run.mock = true;
        for _ in 0..2 {
            assert!(app.start_run(0.0), "{:?}", app.run.lines.iter().map(|l| l.body.clone()).collect::<Vec<_>>());
            let t = Instant::now();
            while app.run.active() && t.elapsed() < Duration::from_secs(60) {
                app.run.poll(1.0);
                std::thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(app.run.status, RunStatus::Finished);
            std::thread::sleep(Duration::from_millis(1100)); // run folders are named by the second
        }
        assert!(dir.join(".graphelier/.gitignore").is_file(), "the hidden folder keeps itself out of git");
        app.run.past_stale = true;
        app.refresh_past();
        assert_eq!(app.run.past.len(), 2, "both runs are listed");
        assert!(app.run.past.iter().all(|p| p.meta.outcome == crate::history::Outcome::Finished && p.meta.llm_calls == 1 && p.meta.mock));
        assert!(app.run.lines.iter().any(|l| l.title == "Run history" && l.body.contains(".graphelier")), "the log says where the run is kept");
        assert!(app.run.lines.iter().any(|l| l.title == "Python" && l.body.starts_with("python3 (set in the Run options")), "the log names the interpreter and why");

        let ident = app.graph.node(a).unwrap().ident.clone();
        let live_groups = app.run.groups.len();
        let first = app.run.past.last().unwrap().clone();
        app.open_past(&first.dir, &first.meta.id, "the first run", 2.0);
        assert_eq!(app.run.viewing.as_ref().map(|v| v.0.as_str()), Some(first.meta.id.as_str()));
        assert_eq!((app.run.status, app.run.groups.len()), (RunStatus::Finished, live_groups), "the saved run looks like the live one did");
        assert_eq!(app.run.node_stats.get(&ident).map(|s| s.llm_calls), Some(1));
        assert!(app.run.final_json.is_some() && !app.run.past.is_empty(), "the list survives opening a run");

        let second = app.run.past.first().unwrap().clone();
        app.compare_past(&second.dir, "the second run", 3.0);
        assert!(app.run.baseline.is_some() && app.run.view == crate::runview::RunView::Compare);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn ticked_saved_runs_are_deleted_and_the_rest_stay() {
        use crate::history::{self, Meta, Outcome, Recorder};
        let dir = history::tests::temp("del-ui");
        let runs = dir.join(".graphelier").join("runs");
        let mut ids = vec![];
        for i in 0..3u64 {
            let r = Recorder::start(&runs, "Demo", true, "{}").unwrap();
            r.write_meta(&Meta { id: r.id.clone(), workflow: "Demo".into(), mock: true, unix: 1000 + i, outcome: Outcome::Finished, seconds: 1.0, llm_calls: 1, tool_calls: 0, tokens_in: 10, tokens_out: 5, tokens_cached: 0, profile: String::new() });
            ids.push(r.id.clone());
        }
        let mut app = App::new();
        app.config.set_default_vars(&[]);
        app.project_path = Some(dir.join("flow.relay.json"));
        app.run.past_stale = true;
        app.refresh_past();
        assert_eq!(app.run.past.len(), 3);
        app.hist_sel.insert(ids[0].clone());
        app.hist_sel.insert(ids[2].clone());
        app.hist_confirm = true;
        app.delete_past(0.0);
        assert!(app.hist_sel.is_empty() && !app.hist_confirm);
        app.refresh_past();
        let left: Vec<String> = app.run.past.iter().map(|p| p.meta.id.clone()).collect();
        assert_eq!(left, vec![ids[1].clone()], "only the ticked runs are gone");
        assert!(app.toast.as_ref().is_some_and(|t| t.0.contains("Deleted 2")), "{:?}", app.toast.as_ref().map(|t| t.0.clone()));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn mock_run_with_a_model_variable_that_is_not_set_still_finishes() {
        use crate::runview::RunStatus;
        use std::time::{Duration, Instant};
        let python_ok = std::process::Command::new("python3").args(["-c", "import langgraph, langchain"]).output().is_ok_and(|o| o.status.success());
        if !python_ok {
            return;
        }
        let mut app = App::new();
        app.config.set_default_vars(&[]);
        app.open_graph(crate::docs::blank_graph(), "Env".into(), false);
        let (s, e) = (app.graph.nodes[0].id, app.graph.nodes[1].id);
        let a = app.graph.add_node(Kind::Agent, pos2(368.0, 260.0));
        app.graph.node_mut(a).unwrap().cfg.system_prompt = "Be brief.".into();
        app.graph.node_mut(a).unwrap().cfg.prompt = "{state.input}".into();
        app.graph.settings.default_model = "$GRAPHLR_UNSET_MODEL_VAR".into();
        app.graph.connect(s, 0, a, 0);
        app.graph.connect(a, 0, e, 0);
        app.run.python = "python3".into();
        app.run.mock = true;
        assert!(app.start_run(0.0), "{:?}", app.run.lines.iter().map(|l| l.body.clone()).collect::<Vec<_>>());
        let t = Instant::now();
        while app.run.active() && t.elapsed() < Duration::from_secs(60) {
            app.run.poll(1.0);
            std::thread::sleep(Duration::from_millis(20));
        }
        let log: Vec<String> = app.run.lines.iter().map(|l| l.body.clone()).collect();
        assert_eq!(app.run.status, RunStatus::Finished, "{log:?}");
        let ident = app.graph.node(a).unwrap().ident.clone();
        let prev = app.run.node_preview.get(&ident).cloned().unwrap_or_default();
        assert!(prev.iter().any(|(_, v)| v.contains("[mock")), "the agent's reply is shown: {prev:?}");
        // detail events: the agent's model call is counted and logged, and nothing is left "running"
        assert_eq!(app.run.node_stats.get(&ident).map(|s| s.llm_calls), Some(1));
        assert!(app.run.lines.iter().any(|l| l.kind == crate::runview::LineKind::Llm && l.node == ident && l.group.is_some()), "no model line in the log");
        assert!(app.run.activity.is_empty());
        assert!(app.run.node_run.values().all(|v| *v != crate::runview::NodeRun::Running));
    }

    #[test]
    fn a_run_with_a_project_tool_starts_commands_in_the_saved_projects_folder() {
        let Some(log) = run_with_project_tool(None) else { return };
        assert!(log.iter().any(|l| l == "where_am_i starts in /work/flows"), "{log:?}");
        assert!(log.iter().all(|l| !l.contains("GRAPHLR_PROJECT_DIR")), "the variable is explained by the Project directory line, not listed twice: {log:?}");
        assert!(log.iter().any(|l| l.ends_with(": where_am_i")), "the run says which tools each agent has: {log:?}");
    }

    #[test]
    fn the_run_log_shows_a_project_directory_set_in_environment() {
        let Some(log) = run_with_project_tool(Some("/elsewhere/repo")) else { return };
        assert!(log.iter().any(|l| l == "where_am_i starts in /elsewhere/repo (from Environment)"), "{log:?}");
    }

    fn run_with_project_tool(project_dir: Option<&str>) -> Option<Vec<String>> {
        use std::time::{Duration, Instant};
        let python_ok = std::process::Command::new("python3").args(["-c", "import langgraph, langchain"]).output().is_ok_and(|o| o.status.success());
        if !python_ok {
            return None;
        }
        let mut app = App::new();
        app.config.set_default_vars(&[]);
        app.open_graph(crate::docs::blank_graph(), "Bash".into(), false);
        let (s, e) = (app.graph.nodes[0].id, app.graph.nodes[1].id);
        let a = app.graph.add_node(Kind::Agent, pos2(368.0, 260.0));
        app.graph.tools.push(crate::model::ToolDef { name: "where_am_i".into(), description: "The project folder".into(), returns: "str".into(), code: "return os.environ.get(\"GRAPHLR_PROJECT_DIR\", \"\")".into(), ..Default::default() });
        app.graph.node_mut(a).unwrap().cfg.tools = vec!["where_am_i".into()];
        app.graph.node_mut(a).unwrap().cfg.model = "mock:offline".into();
        app.graph.connect(s, 0, a, 0);
        app.graph.connect(a, 0, e, 0);
        app.project_path = Some(PathBuf::from("/work/flows/bash.relay.json"));
        if let Some(d) = project_dir {
            app.graph.env.push(crate::env::EnvVar::new("GRAPHLR_PROJECT_DIR", d, false));
        }
        app.run.python = "python3".into();
        app.run.mock = true;
        assert!(app.start_run(0.0), "{:?}", app.run.lines.iter().map(|l| l.body.clone()).collect::<Vec<_>>());
        let t = Instant::now();
        while app.run.active() && t.elapsed() < Duration::from_secs(60) {
            app.run.poll(1.0);
            std::thread::sleep(Duration::from_millis(20));
        }
        let log: Vec<String> = app.run.lines.iter().map(|l| l.body.clone()).collect();
        assert_eq!(app.run.status, crate::runview::RunStatus::Finished, "{log:?}");
        Some(log)
    }

    #[test]
    fn a_real_run_pauses_before_each_step_and_a_node_can_be_retried_afterwards() {
        use crate::runview::RunStatus;
        use std::time::{Duration, Instant};
        let python_ok = std::process::Command::new("python3").args(["-c", "import langgraph, langchain"]).output().is_ok_and(|o| o.status.success());
        if !python_ok {
            return;
        }
        let dir = crate::history::tests::temp("pause-retry");
        let mut app = App::new();
        app.config.set_default_vars(&[]);
        app.open_graph(crate::docs::blank_graph(), "Stepper".into(), false);
        let (s, e) = (app.graph.nodes[0].id, app.graph.nodes[1].id);
        let a = app.graph.add_node(Kind::Agent, pos2(368.0, 260.0));
        let b = app.graph.add_node(Kind::Agent, pos2(368.0, 380.0));
        for n in [a, b] {
            app.graph.node_mut(n).unwrap().cfg.prompt = "{state.input}".into();
            app.graph.node_mut(n).unwrap().cfg.model = "mock:offline".into();
        }
        app.graph.connect(s, 0, a, 0);
        app.graph.connect(a, 0, b, 0);
        app.graph.connect(b, 0, e, 0);
        app.project_path = Some(dir.join("flow.relay.json"));
        app.run.python = "python3".into();
        app.run.mock = true;
        app.run.step_mode = true;
        assert!(app.start_run(0.0), "{:?}", app.run.lines.iter().map(|l| l.body.clone()).collect::<Vec<_>>());
        let (ia, ib) = (app.graph.node(a).unwrap().ident.clone(), app.graph.node(b).unwrap().ident.clone());
        let wait = |app: &mut App, what: &dyn Fn(&App) -> bool| {
            let t = Instant::now();
            while !what(app) && t.elapsed() < Duration::from_secs(60) {
                app.run.poll(1.0);
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(what(app), "gave up waiting: {:?}", app.run.lines.iter().map(|l| l.body.clone()).collect::<Vec<_>>());
        };
        wait(&mut app, &|a| a.run.paused);
        assert!(app.run.prompt.contains(&ia), "held before the first node: {}", app.run.prompt);
        assert!(app.run.groups.iter().all(|g| g.intro), "nothing has run yet");
        app.run.go_on(true, 2.0);
        wait(&mut app, &|a| a.run.paused);
        assert!(app.run.prompt.contains(&ib), "one step later it holds before the second node: {}", app.run.prompt);
        app.run.go_on(false, 3.0);
        wait(&mut app, &|a| a.run.status == RunStatus::Finished && a.run.retry_ok);
        let gi = app.run.groups.iter().position(|g| g.node == ib).unwrap();
        assert!(app.run.groups[gi].checkpoint.is_some(), "the node knows the step before it");

        // Retry from the second node: a new run that shows only that node.
        app.run.step_mode = false;
        assert!(app.retry_from(gi, 4.0));
        assert_eq!(app.run.status, RunStatus::Running);
        wait(&mut app, &|a| a.run.status == RunStatus::Finished);
        let ran: Vec<&str> = app.run.groups.iter().filter(|g| !g.intro).map(|g| g.node.as_str()).collect();
        assert_eq!(ran, [ib.as_str()], "the first node was not run again");
        assert!(app.run.lines.iter().any(|l| l.title == "Retry" && l.body.contains(&ib)));
        assert!(app.run.final_state.is_some(), "the retry ends with the whole final state");
        app.run.past_stale = true;
        app.refresh_past();
        assert_eq!(app.run.past.len(), 2, "the retry is a run of its own in the history");
        // The retry can be retried again, and a stopped run cannot.
        wait(&mut app, &|a| a.run.retry_ok);
        app.run.stopped = true;
        assert!(!app.run.can_retry());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// The in-app Run builds the graph with the runtime that CI runs (`graphelier_run.py`), from the workflow as it is on
    /// screen, unsaved edits included; the run log says so.
    #[test]
    fn the_in_app_run_uses_the_runtime_and_the_unsaved_workflow() {
        use crate::runview::RunStatus;
        use std::time::{Duration, Instant};
        let python_ok = std::process::Command::new("python3").args(["-c", "import langgraph, langchain"]).output().is_ok_and(|o| o.status.success());
        if !python_ok {
            return;
        }
        let mut app = App::new();
        app.config.set_default_vars(&[]);
        app.open_graph(crate::docs::blank_graph(), "Runtime check own-test".into(), false);
        let (s, e) = (app.graph.nodes[0].id, app.graph.nodes[1].id);
        let u = app.graph.add_node(Kind::UpdateState, pos2(368.0, 260.0));
        app.graph.node_mut(u).unwrap().cfg.updates = vec![("seen".into(), "\"from the runtime\"".into())];
        app.graph.connect(s, 0, u, 0);
        app.graph.connect(u, 0, e, 0);
        app.mark_dirty(0.0); // never saved: the run must still use what is on screen
        app.run.python = "python3".into();
        app.run.mock = true;
        assert!(app.start_run(0.0), "{:?}", app.run.lines.iter().map(|l| l.body.clone()).collect::<Vec<_>>());
        let t = Instant::now();
        while app.run.status == RunStatus::Running && t.elapsed() < Duration::from_secs(60) {
            app.run.poll(1.0);
            std::thread::sleep(Duration::from_millis(20));
        }
        let all = || app.run.lines.iter().map(|l| format!("{}: {}", l.title, l.body)).collect::<Vec<_>>();
        assert_eq!(app.run.status, RunStatus::Finished, "{:?}", all());
        assert!(app.run.lines.iter().any(|l| l.title == "Runtime" && l.body.contains("the code CI runs")), "{:?}", all());
        assert!(app.run.final_state.as_ref().is_some_and(|f| f.to_string().contains("from the runtime")), "{:?}", app.run.final_state);
        let manifest = crate::safefs::runtime_dir().unwrap().join("run").join("runtime_check_own_test").join(crate::projectdir::MANIFEST);
        assert!(manifest.is_file(), "the definition of the run is written as a project: {}", manifest.display());
    }

    /// With personal-data guardrails, the request typed in the Run tab is saved only as the runner gives it back,
    /// without that data, and the run itself gets it as typed. A reply to a paused run is not saved at all.
    #[test]
    fn a_saved_run_keeps_the_request_without_personal_data() {
        use crate::runview::{RunState, RunStatus};
        use std::time::{Duration, Instant};
        let python_ok = std::process::Command::new("python3").args(["-c", "import langgraph, langchain"]).output().is_ok_and(|o| o.status.success());
        if !python_ok {
            return;
        }
        let dir = crate::safefs::test_dir().join("pii-history");
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = App::new();
        app.config.set_default_vars(&[]);
        app.open_graph(crate::docs::blank_graph(), "Private request".into(), false);
        app.project_path = Some(dir.join("private.graphelier.json"));
        let (s, e) = (app.graph.nodes[0].id, app.graph.nodes[1].id);
        let a = app.graph.add_node(Kind::Agent, pos2(368.0, 200.0));
        {
            let n = app.graph.node_mut(a).unwrap();
            n.cfg.model = "openai:x".into();
            n.cfg.prompt = "{state.input}".into();
            n.cfg.pii_types = vec!["email".into()];
        }
        let h = app.graph.add_node(Kind::Human, pos2(368.0, 380.0));
        app.graph.connect(s, 0, a, 0);
        app.graph.connect(a, 0, h, 0);
        app.graph.connect(h, 0, e, 0);
        app.run.python = "python3".into();
        app.run.mock = true;
        app.run.input = r#"{"input": "write to jo@example.com"}"#.into();
        app.run.input_auto = false;
        assert!(app.start_run(0.0), "{:?}", app.run.lines.iter().map(|l| l.body.clone()).collect::<Vec<_>>());
        let wait = |app: &mut App, status: RunStatus| {
            let t = Instant::now();
            while app.run.status != status && t.elapsed() < Duration::from_secs(60) {
                app.run.poll(1.0);
                std::thread::sleep(Duration::from_millis(20));
            }
            assert_eq!(app.run.status, status, "{:?}", app.run.lines.iter().map(|l| l.body.clone()).collect::<Vec<_>>());
        };
        wait(&mut app, RunStatus::Waiting);
        app.run.reply = "send it to sam@example.com".into();
        app.answer_run(2.0);
        wait(&mut app, RunStatus::Finished);
        assert!(app.run.run_input.contains("jo@example.com"), "the screen keeps what was typed: {}", app.run.run_input);
        assert!(app.run.lines.iter().any(|l| l.title == "You replied" && l.body.contains("sam@example.com")));

        app.run.past_stale = true;
        app.refresh_past();
        let saved = crate::history::read_run(&app.run.past[0].dir).unwrap();
        assert!(!saved.contains("@example.com"), "{saved}");
        let again = RunState::replay(&saved).unwrap();
        assert!(again.run_input.contains("write to [REDACTED_EMAIL]"), "{}", again.run_input);
        assert!(again.lines.iter().any(|l| l.title == "You replied" && l.body.contains("not saved")));

        // A retry is a saved run of its own: it has the cleaned request of the run it came from.
        let t = Instant::now();
        while !app.run.retry_ok && t.elapsed() < Duration::from_secs(60) {
            app.run.poll(1.0);
            std::thread::sleep(Duration::from_millis(20));
        }
        let gi = app.run.groups.iter().position(|g| !g.intro && g.checkpoint.is_some()).expect("a step to retry from");
        assert!(app.retry_from(gi, 3.0));
        wait(&mut app, RunStatus::Waiting);
        app.run.past_stale = true;
        app.refresh_past();
        assert_eq!(app.run.past.len(), 2);
        for past in &app.run.past {
            let saved = crate::history::read_run(&past.dir).unwrap();
            assert!(!saved.contains("@example.com") && saved.contains("write to [REDACTED_EMAIL]"), "{saved}");
        }
        app.stop_run(4.0);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Export from the app, after everything that opening a tab does: an unedited import is written as a copy, and a
    /// Functional API import is never written over its own file.
    #[test]
    fn exporting_an_unedited_import_writes_a_copy_and_never_the_source() {
        let dir = crate::safefs::test_dir().join("export-copy");
        std::fs::create_dir_all(&dir).unwrap();
        for (file, text) in [("chain.py", include_str!("../fixtures/chained.py")), ("flow.py", include_str!("../fixtures/functional_api.py"))] {
            let source = dir.join(file);
            std::fs::write(&source, text).unwrap();
            let mut app = App::new();
            app.import_python_file(&source, 0.0);
            let out = source.with_extension("graphelier.py");
            if app.graph.provenance.is_none() {
                app.export_path = Some(source.clone()); // as if the source were picked in the file dialog
                app.export_code(0.0);
                assert!(!out.exists(), "nothing is written when the source is picked");
                app.export_path = Some(out.clone());
            }
            app.export_code(0.0);
            assert_eq!(std::fs::read_to_string(&out).unwrap(), text, "{file}");
            assert_eq!(std::fs::read_to_string(&source).unwrap(), text);
        }
    }

    #[test]
    fn exporting_python_does_not_mark_the_workflow_as_saved() {
        let dir = crate::safefs::test_dir().join("export-unsaved");
        std::fs::create_dir_all(&dir).unwrap();

        // Built in Graphelier: the .py is not the project, so closing the tab must still ask.
        let mut app = App::new();
        app.mark_dirty(0.0);
        app.export_path = Some(dir.join("built.py"));
        app.export_code(0.0);
        assert!(dir.join("built.py").is_file());
        assert!(app.unsaved);
        app.request_close(app.active);
        assert!(app.pending.is_some(), "closing after an export must ask");

        // Imported: the .graphelier.py carries no layout or Environment table, so it is not a save either.
        let source = dir.join("agent.py");
        let imported = crate::importer::import_python(include_str!("../fixtures/react_agent.py"), Some(&source)).unwrap();
        let mut app = App::new();
        app.open_graph(imported.graph, imported.name, true);
        app.mark_dirty(0.0);
        app.export_code(0.0);
        assert!(dir.join("agent.graphelier.py").is_file());
        assert!(app.unsaved);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
