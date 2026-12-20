//! Application state and top-level layout.

use std::path::{Path, PathBuf};

use egui::{pos2, vec2, Align2, Color32, CursorIcon, Id, Key, Modifiers, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};

use crate::docs::{blank_graph, Doc};
use crate::env::EnvVar;
use crate::model::{Graph, Kind, NodeId};
use crate::runview::RunState;
use crate::theme::*;

pub const TOPBAR_H: f32 = 64.0;
pub const DOCTABS_H: f32 = 38.0;
pub const TABS_H: f32 = 54.0;
pub const STATUS_H: f32 = 34.0;
pub const LIBRARY_W: f32 = 248.0;
pub const INSPECTOR_W: f32 = 306.0;
pub const GRID: f32 = 16.0;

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
}

pub struct NodeDrag {
    pub id: NodeId,
    pub start: Pos2,
    pub acc: Vec2,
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
    pub global_env: Vec<EnvVar>,
    pub graph: Graph,
    pub workflow_name: String,
    pub workspace: String,
    pub insp_tab: usize,
    pub sel: Sel,
    pub tab: Tab,
    pub tool: Tool,
    /// Canvas pan in screen pixels, relative to the canvas top-left.
    pub pan: Vec2,
    pub zoom: f32,
    pub snap: bool,
    pub search: String,
    pub inspector_open: bool,
    /// Tools folded to one line on the State & tools tab (by name; built-ins as `built-in:<name>`).
    pub tools_folded: std::collections::HashSet<String>,
    /// Run History: ids of the saved runs ticked for deletion, and whether "Delete" waits for a second click (UI only).
    pub hist_sel: std::collections::HashSet<String>,
    pub hist_confirm: bool,
    pub node_drag: Option<NodeDrag>,
    pub connecting: Option<Connecting>,
    pub lib_drag: Option<Kind>,
    pub toast: Option<(String, f64)>,
    pub last_edit: Option<f64>,
    /// Zoom limit for a one-shot fit-to-view on the next canvas frame (set after an import).
    pub pending_fit: Option<f32>,
    /// Edits since the last import / export.
    pub unsaved: bool,
    /// An action waiting for the "discard changes?" confirmation.
    pub pending: Option<Pending>,
    /// Where the project (`*.relay.json`) is saved, once it has been.
    pub project_path: Option<PathBuf>,
    /// Where a graph built in Relay is exported (asked once, then remembered).
    pub export_path: Option<PathBuf>,
    pub run: RunState,
    /// What the importer could not map exactly; shown in a dismissible card.
    pub notes: Vec<String>,
    /// A failed Open, shown in a modal until dismissed (a toast is too easy to miss).
    pub open_error: Option<String>,
    pub insp_scroll: f32,
}

impl App {
    pub fn new() -> Self {
        let mut run = RunState::new();
        let prefs = crate::env::load_prefs(); // the last Mock / Live choice and the auto-stop limit survive restarts
        run.mock = prefs.run_mock.unwrap_or(run.mock);
        run.loop_stop = prefs.loop_stop.unwrap_or(0);
        run.responses_api = prefs.responses_api.unwrap_or(false);
        Self {
            docs: vec![Doc::empty()],
            active: 0,
            global_env: crate::env::load_global(),
            graph: Graph::sample(),
            workflow_name: "Support ticket triage".to_string(),
            workspace: "Support ops".to_string(),
            insp_tab: 0,
            sel: Sel::Node(2),
            tab: Tab::Graph,
            tool: Tool::Select,
            pan: Vec2::ZERO,
            zoom: 1.0,
            snap: true,
            search: String::new(),
            inspector_open: true,
            tools_folded: Default::default(),
            hist_sel: Default::default(),
            hist_confirm: false,
            node_drag: None,
            connecting: None,
            lib_drag: None,
            toast: None,
            last_edit: None,
            pending_fit: None,
            unsaved: false,
            pending: None,
            project_path: None,
            export_path: None,
            run,
            notes: vec![],
            open_error: None,
            insp_scroll: 0.0,
        }
    }

    /// Persist the global variables (called after they are edited).
    pub fn save_global_env(&mut self, now: f64) {
        if let Err(e) = crate::env::save_global(&self.global_env) {
            self.show_toast(format!("Couldn't save the global environment: {e}"), now);
        }
    }

    pub fn search_id() -> Id {
        Id::unique("library_search")
    }

    pub fn mark_dirty(&mut self, now: f64) {
        self.last_edit = Some(now);
        self.unsaved = true;
    }

    /// Open `path` (Python or a Relay project) in a tab.
    pub fn request_import(&mut self, path: PathBuf, now: f64) {
        self.import_file(&path, now);
    }

    /// A new, empty workflow in its own tab.
    pub fn new_workflow(&mut self, now: f64) {
        let taken = (0..self.doc_count()).filter(|&i| self.doc_title(i).0.starts_with("Untitled workflow")).count();
        let name = if taken == 0 { "Untitled workflow".to_string() } else { format!("Untitled workflow {}", taken + 1) };
        self.open_graph(blank_graph(), name, false);
        self.show_toast("New workflow. Drag blocks from the library, then connect them.", now);
    }

    /// Open a file: a Relay project (`.json`) or LangGraph Python.
    pub fn import_file(&mut self, path: &Path, now: f64) {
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

    fn open_project(&mut self, path: &Path, now: f64) {
        let file = path.file_name().and_then(|f| f.to_str()).unwrap_or("file").to_string();
        let loaded = std::fs::read_to_string(path).map_err(|e| format!("Couldn't read {}:\n{e}", path.display())).and_then(|t| crate::project::from_json(&t).map_err(|e| format!("Couldn't open {file}:\n{e}")));
        match loaded {
            Ok(l) => {
                let (nodes, edges) = (l.graph.nodes.len(), l.graph.edges.len());
                self.open_graph(l.graph, l.name, true);
                if let Some(w) = l.workspace {
                    self.workspace = w;
                }
                self.notes = l.warnings;
                self.project_path = Some(path.to_path_buf());
                self.show_toast(format!("Opened {file}: {nodes} nodes, {edges} edges"), now);
            }
            Err(e) => self.open_error = Some(e),
        }
    }

    /// Save the project. `ask` always shows the file dialog (Save as).
    pub fn save_project(&mut self, ask: bool, now: f64) {
        let path = match (&self.project_path, ask) {
            (Some(p), false) => p.clone(),
            _ => {
                let mut dlg = rfd::FileDialog::new().add_filter("Relay workflow", &["json"]).set_title("Save workflow");
                dlg = dlg.set_file_name(format!("{}.relay.json", crate::export::slug(&self.workflow_name)));
                if let Some(dir) = self.project_path.as_ref().and_then(|p| p.parent()) {
                    dlg = dlg.set_directory(dir);
                }
                let Some(mut p) = dlg.save_file() else { return };
                if p.extension().is_none_or(|e| e != "json") {
                    let name = p.file_name().and_then(|f| f.to_str()).unwrap_or("workflow").to_string();
                    p.set_file_name(format!("{name}.relay.json"));
                }
                p
            }
        };
        let text = crate::project::to_json(&self.graph, &self.workflow_name, &self.workspace);
        let file = path.file_name().and_then(|f| f.to_str()).unwrap_or("file").to_string();
        match std::fs::write(&path, text) {
            Ok(()) => {
                self.project_path = Some(path);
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
        let mut plan = crate::export::plan(&self.graph, &self.workflow_name, &cwd);
        if self.graph.provenance.is_none() {
            // A graph built here: ask where to write it once, then reuse that file.
            let dest = match self.export_path.clone() {
                Some(p) => p,
                None => {
                    let dir = self.project_path.as_ref().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or(cwd);
                    let name = format!("{}.py", crate::export::slug(&self.workflow_name));
                    let Some(p) = rfd::FileDialog::new().add_filter("Python", &["py"]).set_title("Export LangGraph code").set_directory(dir).set_file_name(name).save_file() else {
                        return;
                    };
                    p
                }
            };
            self.export_path = Some(dest.clone());
            plan.path = dest;
        }
        let shown = plan.path.file_name().and_then(|f| f.to_str()).unwrap_or("file").to_string();
        let msg = match std::fs::write(&plan.path, &plan.code) {
            Ok(()) => {
                self.unsaved = false;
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
        let src = match std::fs::read(path) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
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

    pub fn pick_and_import(&mut self, now: f64) {
        if let Some(path) = rfd::FileDialog::new()
            .add_filter("Workflows (LangGraph .py or Relay .json)", &["py", "json"])
            .add_filter("Python", &["py"])
            .add_filter("Relay workflow", &["json"])
            .set_title("Open workflow")
            .pick_file()
        {
            self.request_import(path, now);
        }
    }

    pub fn show_toast(&mut self, msg: impl Into<String>, now: f64) {
        self.toast = Some((msg.into(), now + 3.5));
    }

    pub fn selected_node(&self) -> Option<NodeId> {
        match self.sel {
            Sel::Node(id) if self.graph.node(id).is_some() => Some(id),
            _ => None,
        }
    }

    pub fn delete_selection(&mut self, now: f64) {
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

/// A clickable hit-rect with a pointing-hand cursor.
pub fn button(ui: &Ui, rect: Rect, id: &str) -> Response {
    ui.interact(rect, ui.scope_id().with(id), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.app_ui(ui);
    }
}

impl App {
    /// The whole window: top bar, tabs, the active tab's panels and the status bar.
    fn app_ui(&mut self, ui: &mut Ui) {
        let screen = ui.max_rect();
        let now = ui.input(|i| i.time);

        ui.painter().rect_filled(screen, 0.0, WHITE);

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
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O)) {
            self.pick_and_import(now);
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::S)) {
            self.save_project(true, now);
        } else if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::S)) {
            self.save_project(false, now);
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::N)) {
            self.new_workflow(now);
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::W)) {
            self.request_close(self.active);
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab)) {
            self.next_doc(-1);
        } else if ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Tab)) {
            self.next_doc(1);
        }
        if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter)) {
            self.start_run(now);
        }
        self.poll_run(ui, now);
        let openable = |p: &Path| p.extension().is_some_and(|e| e == "py" || e == "json");
        let dropped: Option<PathBuf> = ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).find(|p| openable(p)));
        if let Some(path) = dropped {
            self.request_import(path, now);
        }
        let dropping = ui.input(|i| i.raw.hovered_files.iter().any(|f| f.path.as_ref().is_none_or(|p| openable(p))));

        // Global shortcuts (only when no text field is being edited).
        if !ui.ctx().egui_wants_keyboard_input() {
            let del = ui.input_mut(|i| {
                i.consume_key(Modifiers::NONE, Key::Delete)
                    || i.consume_key(Modifiers::NONE, Key::Backspace)
            });
            if del {
                self.delete_selection(now);
            }
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Slash)) {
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

        let top = Rect::from_min_size(screen.min, vec2(screen.width(), TOPBAR_H));
        let doctabs = Rect::from_min_max(top.left_bottom(), pos2(screen.right(), top.bottom() + DOCTABS_H));
        let tabs = Rect::from_min_max(doctabs.left_bottom(), pos2(screen.right(), doctabs.bottom() + TABS_H));
        let status = Rect::from_min_max(pos2(screen.left(), screen.bottom() - STATUS_H), screen.max);
        let (y0, y1) = (tabs.bottom(), status.top());
        // The node library and the inspector are for building the graph: they show on the Graph tab only.
        let on_graph = self.tab == Tab::Graph;
        let lib_w = if on_graph { LIBRARY_W } else { 0.0 };
        let lib = Rect::from_min_max(pos2(screen.left(), y0), pos2(screen.left() + lib_w, y1));
        let show_inspector = on_graph && self.inspector_open;
        let insp_w = if show_inspector { INSPECTOR_W } else { 0.0 };
        let insp = Rect::from_min_max(pos2(screen.right() - insp_w, y0), pos2(screen.right(), y1));
        let canvas = Rect::from_min_max(pos2(lib.right(), y0), pos2(insp.left(), y1));

        self.canvas_ui(ui, canvas);
        if on_graph {
            self.library_ui(ui, lib, canvas);
        }
        if show_inspector {
            self.inspector_ui(ui, insp);
        }
        self.tabs_ui(ui, tabs);
        self.doctabs_ui(ui, doctabs);
        self.topbar_ui(ui, top);
        self.status_ui(ui, status);
        self.notes_ui(ui, canvas);
        self.toast_ui(ui, canvas, now);
        self.import_modal(ui, now);
        self.error_modal(ui);
        if dropping {
            let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("drop_overlay")));
            painter.rect_filled(canvas, 0.0, PRIMARY_SOFT.gamma_multiply(0.85));
            painter.rect_stroke(canvas.shrink(14.0), cr(12.0), Stroke::new(2.0, PRIMARY), egui::StrokeKind::Inside);
            text(&painter, canvas.center(), Align2::CENTER_CENTER, "Drop a LangGraph .py or Relay .json file to open it", 16.0, W::Bold, false, PRIMARY);
        }
    }
}

impl App {
    fn error_modal(&mut self, ui: &Ui) {
        let Some(msg) = self.open_error.clone() else { return };
        let mut close = ui.input(|i| i.key_pressed(Key::Escape) || i.key_pressed(Key::Enter));
        egui::Modal::new(Id::unique("open_error")).show(ui.ctx(), |ui| {
            ui.set_width(420.0);
            ui.label(egui::RichText::new("Couldn't open the file").size(16.0).strong());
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
            ui.label(egui::RichText::new(format!("Close “{title}”?")).size(16.0).strong());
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
        painter.rect_filled(card, cr(9.0), WHITE);
        painter.rect_stroke(card, cr(9.0), Stroke::new(1.0, NODE_BORDER), egui::StrokeKind::Inside);
        text(&painter, card.min + vec2(14.0, 20.0), Align2::LEFT_CENTER, &format!("Import notes ({})", self.notes.len()), 12.0, W::Bold, false, INK);
        let close = Rect::from_center_size(pos2(card.right() - 20.0, card.top() + 20.0), vec2(24.0, 24.0));
        let resp = ui.interact(close, Id::unique("notes_close"), egui::Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        text(&painter, close.center(), Align2::CENTER_CENTER, "×", 17.0, W::Medium, false, if resp.hovered() { INK } else { MUTED });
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
            text(&painter, at, Align2::LEFT_CENTER, &line, 11.0, W::Regular, false, MUTED);
            ui.interact(Rect::from_min_size(pos2(card.left(), y - 4.0), vec2(w, row_h)), Id::unique(("note", i)), egui::Sense::hover())
                .on_hover_text(n);
        }
        if self.notes.len() > shown {
            text(&painter, pos2(card.left() + 14.0, card.bottom() - 14.0), Align2::LEFT_CENTER, &format!("+ {} more", self.notes.len() - shown), 11.0, W::Medium, false, FAINT);
        }
        if resp.clicked() {
            self.notes.clear();
        }
    }

    fn toast_ui(&mut self, ui: &Ui, canvas: Rect, now: f64) {
        let Some((msg, until)) = self.toast.clone() else { return };
        if now > until {
            self.toast = None;
            return;
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
        let painter = ui.ctx().layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            Id::unique("toast"),
        ));
        let w = measure(&painter, &msg, 12.0, false) + 32.0;
        let r = Rect::from_center_size(
            pos2(canvas.center().x, canvas.bottom() - 84.0),
            vec2(w, 36.0),
        );
        painter.rect_filled(r, cr(9.0), INK);
        text(&painter, r.center(), Align2::CENTER_CENTER, &msg, 12.0, W::Medium, false, Color32::WHITE);
    }
}

pub fn border_line(p: &egui::Painter, a: Pos2, b: Pos2) {
    p.line_segment([a, b], Stroke::new(1.0, BORDER));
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

    /// Run, Stop, the Mock | Live switch and the run status sit at the right end of the tab row, so they are there on every tab.
    #[test]
    fn run_controls_and_status_are_on_every_tab() {
        let mut app = demo();
        app.global_env.clear();
        let has = |t: &[String], s: &str| t.iter().any(|x| x == s);
        for tab in [Tab::Graph, Tab::StateSchema, Tab::RunHistory] {
            let t = window_texts(&mut app, tab);
            assert!(has(&t, "Run workflow") && has(&t, "Mock") && has(&t, "Live"), "controls on {tab:?}: {t:?}");
            assert!(!has(&t, "Stop") && !t.iter().any(|x| x.starts_with("Running")), "{tab:?}");
        }
        app.run.status = crate::runview::RunStatus::Running;
        app.run.started = Some(0.0);
        for tab in [Tab::Graph, Tab::StateSchema, Tab::RunHistory] {
            let t = window_texts(&mut app, tab);
            assert!(has(&t, "Stop") && !has(&t, "Run workflow"), "Stop while running on {tab:?}: {t:?}");
            assert!(t.iter().any(|x| x.starts_with("Running · ")), "status on {tab:?}: {t:?}");
        }
        app.run.status = crate::runview::RunStatus::Failed;
        let t = window_texts(&mut app, Tab::Graph);
        assert!(has(&t, "Run workflow") && t.iter().any(|x| x.starts_with("Failed · ")), "{t:?}");
    }

    /// Every tool on the State & tools tab folds to one line (names and one-line descriptions stay), all at once or one by one.
    #[test]
    fn tools_fold_to_one_line_each() {
        let mut app = demo();
        app.global_env.clear();
        app.graph.tools.clear();
        for preset in crate::model::ToolDef::PRESETS.iter().take(2) {
            let mut t = crate::model::ToolDef::preset(preset);
            t.name = format!("tool_{}", app.graph.tools.len());
            t.description = "Looks things up.\nSecond line.".into();
            app.graph.tools.push(t);
        }
        let has = |t: &[String], s: &str| t.iter().any(|x| x == s);
        let open = window_texts_sized(&mut app, Tab::StateSchema, 4000.0);
        assert!(has(&open, "Collapse all") && has(&open, "Expand all"), "{open:?}");
        assert!(open.iter().filter(|x| *x == "Remove tool").count() == 2, "both tools show their fields: {open:?}");
        app.tools_folded.insert("tool_0".into());
        let one = window_texts_sized(&mut app, Tab::StateSchema, 4000.0);
        assert_eq!(one.iter().filter(|x| *x == "Remove tool").count(), 1, "{one:?}");
        assert!(has(&one, "tool_0") && one.iter().any(|x| x.starts_with("Looks things up.") && !x.contains("Second")), "a folded tool keeps its name and first description line: {one:?}");
        app.tools_folded = ["tool_0", "tool_1", "built-in:bash", "built-in:codegraph"].iter().map(|s| s.to_string()).collect();
        let all = window_texts_sized(&mut app, Tab::StateSchema, 4000.0);
        assert!(!has(&all, "Remove tool") && !has(&all, "Customize…"), "{all:?}");
    }

    /// A running workflow can be paused from any tab; a paused one is released with Step or Continue.
    #[test]
    fn pause_step_and_continue_are_next_to_stop_on_every_tab() {
        let mut app = demo();
        app.global_env.clear();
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
            assert!(has(&t, "Continue") && has(&t, "Step") && !has(&t, "Pause") && has(&t, "Paused"), "{tab:?}: {t:?}");
        }
    }

    /// The node library, the inspector and the canvas settings belong to the Graph tab; Run and State & tools use the width.
    #[test]
    fn the_library_inspector_and_canvas_status_show_on_the_graph_tab_only() {
        let mut app = demo();
        app.global_env.clear();
        let has = |t: &[String], s: &str| t.iter().any(|x| x == s);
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
        assert!(has(&run, "Ready") && !has(&run, "Graph valid"), "the status bar tells about the run: {run:?}");
        app.run.mock = false;
        assert!(window_texts(&mut app, Tab::RunHistory).iter().any(|x| x == "Live models"));
    }

    #[test]
    fn chrome_library_and_blank_workflow_render() {
        let mut app = App::new();
        app.new_workflow(0.0);
        let id = app.graph.add_node(Kind::Agent, pos2(100.0, 100.0));
        app.sel = Sel::Node(id);
        frame(&mut app, |a, ui, r| {
            a.topbar_ui(ui, Rect::from_min_size(r.min, vec2(r.width(), TOPBAR_H)));
            a.tabs_ui(ui, Rect::from_min_size(pos2(0.0, TOPBAR_H), vec2(r.width(), TABS_H)));
            a.library_ui(ui, Rect::from_min_max(pos2(0.0, 118.0), pos2(LIBRARY_W, 886.0)), Rect::from_min_max(pos2(248.0, 118.0), pos2(1134.0, 886.0)));
            a.status_ui(ui, Rect::from_min_max(pos2(0.0, 886.0), pos2(1440.0, 920.0)));
        });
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
            a.doctabs_ui(ui, Rect::from_min_size(pos2(0.0, TOPBAR_H), vec2(r.width(), DOCTABS_H)));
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

    #[test]
    fn state_tab_renders_the_environment_section_with_secret_and_plain_variables() {
        let mut app = demo();
        app.graph.env = vec![EnvVar::new("OPENAI_BASE_URL", "http://localhost:8000/v1", false), EnvVar::new("OPENAI_API_KEY", "sk-x", true), EnvVar::default()];
        app.global_env = vec![EnvVar::new("ANTHROPIC_API_KEY", "sk-y", true), EnvVar::new("ANTHROPIC_API_KEY", "", true)];
        app.tab = Tab::StateSchema;
        frame(&mut app, |a, ui, r| a.settings_view(ui, r));
    }

    /// A mock run in a saved project is kept under `.relay/runs`, listed, and can be opened and compared later.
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
        app.global_env.clear();
        app.open_graph(crate::docs::blank_graph(), "Saved".into(), false);
        let (s, e) = (app.graph.nodes[0].id, app.graph.nodes[1].id);
        let a = app.graph.add_node(Kind::Agent, pos2(368.0, 260.0));
        app.graph.node_mut(a).unwrap().cfg.prompt = "{state.input}".into();
        app.graph.settings.default_model = "$RELAY_UNSET_MODEL_VAR".into();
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
        assert!(dir.join(".relay/.gitignore").is_file(), "the hidden folder keeps itself out of git");
        app.run.past_stale = true;
        app.refresh_past();
        assert_eq!(app.run.past.len(), 2, "both runs are listed");
        assert!(app.run.past.iter().all(|p| p.meta.outcome == crate::history::Outcome::Finished && p.meta.llm_calls == 1 && p.meta.mock));
        assert!(app.run.lines.iter().any(|l| l.title == "Run history" && l.body.contains(".relay")), "the log says where the run is kept");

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
        let runs = dir.join(".relay").join("runs");
        let mut ids = vec![];
        for i in 0..3u64 {
            let r = Recorder::start(&runs, "Demo", true, "{}").unwrap();
            r.write_meta(&Meta { id: r.id.clone(), workflow: "Demo".into(), mock: true, unix: 1000 + i, outcome: Outcome::Finished, seconds: 1.0, llm_calls: 1, tool_calls: 0, tokens_in: 10, tokens_out: 5 });
            ids.push(r.id.clone());
        }
        let mut app = App::new();
        app.global_env.clear();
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
        app.global_env.clear();
        app.open_graph(crate::docs::blank_graph(), "Env".into(), false);
        let (s, e) = (app.graph.nodes[0].id, app.graph.nodes[1].id);
        let a = app.graph.add_node(Kind::Agent, pos2(368.0, 260.0));
        app.graph.node_mut(a).unwrap().cfg.system_prompt = "Be brief.".into();
        app.graph.node_mut(a).unwrap().cfg.prompt = "{state.input}".into();
        app.graph.settings.default_model = "$RELAY_UNSET_MODEL_VAR".into();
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
    fn a_run_with_the_bash_tool_starts_commands_in_the_saved_projects_folder() {
        let Some(log) = run_with_builtin_tool(None) else { return };
        assert!(log.iter().any(|l| l == "bash and codegraph start in /work/flows"), "{log:?}");
        assert!(log.iter().all(|l| !l.contains("RELAY_PROJECT_DIR")), "the variable is explained by the Project directory line, not listed twice: {log:?}");
        assert!(log.iter().any(|l| l.ends_with(": bash, codegraph")), "the run says which tools each agent has: {log:?}");
    }

    #[test]
    fn the_run_log_shows_a_project_directory_set_in_environment() {
        let Some(log) = run_with_builtin_tool(Some("/elsewhere/repo")) else { return };
        assert!(log.iter().any(|l| l == "bash and codegraph start in /elsewhere/repo (from Environment)"), "{log:?}");
    }

    fn run_with_builtin_tool(project_dir: Option<&str>) -> Option<Vec<String>> {
        use std::time::{Duration, Instant};
        let python_ok = std::process::Command::new("python3").args(["-c", "import langgraph, langchain"]).output().is_ok_and(|o| o.status.success());
        if !python_ok {
            return None;
        }
        let mut app = App::new();
        app.global_env.clear();
        app.open_graph(crate::docs::blank_graph(), "Bash".into(), false);
        let (s, e) = (app.graph.nodes[0].id, app.graph.nodes[1].id);
        let a = app.graph.add_node(Kind::Agent, pos2(368.0, 260.0));
        app.graph.node_mut(a).unwrap().cfg.tools = vec!["bash".into(), "codegraph".into()];
        app.graph.node_mut(a).unwrap().cfg.model = "mock:offline".into();
        app.graph.connect(s, 0, a, 0);
        app.graph.connect(a, 0, e, 0);
        app.project_path = Some(PathBuf::from("/work/flows/bash.relay.json"));
        if let Some(d) = project_dir {
            app.graph.env.push(crate::env::EnvVar::new("RELAY_PROJECT_DIR", d, false));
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
        app.global_env.clear();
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
}
