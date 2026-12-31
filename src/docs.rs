//! Several workflows open at once (document tabs).
//!
//! The *active* document lives in `App`'s own fields (`graph`, `sel`, `pan`, `run`, ...), so every
//! panel keeps working on "the current workflow". The other documents are parked in `App::docs` as
//! `Doc`s; switching swaps the two. The slot of the active document in `docs` is an empty
//! placeholder while it is active.

use std::path::{Path, PathBuf};

use egui::{pos2, Vec2};

use crate::app::{App, Pending, Sel, Tab};
use crate::folder::{Folder, WorkflowFile};
use crate::model::{Graph, Kind};
use crate::runview::RunState;

/// Everything that belongs to one open workflow.
pub struct Doc {
    pub graph: Graph,
    pub workflow_name: String,
    pub workspace: String,
    pub insp_tab: usize,
    pub sel: Sel,
    pub group: Vec<crate::model::NodeId>,
    pub tab: Tab,
    pub pan: Vec2,
    pub zoom: f32,
    pub pending_fit: Option<f32>,
    pub unsaved: bool,
    pub last_edit: Option<f64>,
    pub history: crate::undo::History,
    pub project_path: Option<PathBuf>,
    pub export_path: Option<PathBuf>,
    pub folder: Option<Folder>,
    pub file: Option<WorkflowFile>,
    pub external: Option<Vec<String>>,
    pub run: RunState,
    pub notes: Vec<String>,
    pub insp_scroll: f32,
    /// The profile this tab runs with (id).
    pub profile: String,
}

impl Doc {
    /// A cheap placeholder (never shown).
    pub fn empty() -> Doc {
        Doc::new(Graph::default(), String::new(), RunState::new())
    }

    pub fn new(graph: Graph, name: String, run: RunState) -> Doc {
        Doc {
            graph,
            workflow_name: name,
            workspace: "Workspace".into(),
            insp_tab: 0,
            sel: Sel::None,
            group: vec![],
            tab: Tab::Graph,
            pan: Vec2::ZERO,
            zoom: 1.0,
            pending_fit: Some(1.0),
            unsaved: false,
            last_edit: None,
            history: Default::default(),
            project_path: None,
            export_path: None,
            folder: None,
            file: None,
            external: None,
            run,
            notes: vec![],
            insp_scroll: 0.0,
            profile: String::new(),
        }
    }
}

/// Just Start and End and one `input` field.
pub fn blank_graph() -> Graph {
    let mut g = Graph::default();
    g.add_node(Kind::Start, pos2(368.0, 100.0));
    g.add_node(Kind::End, pos2(368.0, 420.0));
    g.state_fields = vec![("input".into(), "str".into())];
    g
}

impl App {
    /// Move the live document out of `App` (leaving defaults behind).
    fn capture(&mut self) -> Doc {
        Doc {
            graph: std::mem::take(&mut self.graph),
            workflow_name: std::mem::take(&mut self.workflow_name),
            workspace: std::mem::take(&mut self.workspace),
            insp_tab: self.insp_tab,
            sel: self.sel,
            group: std::mem::take(&mut self.group),
            tab: self.tab,
            pan: self.pan,
            zoom: self.zoom,
            pending_fit: self.pending_fit.take(),
            unsaved: self.unsaved,
            last_edit: self.last_edit.take(),
            history: std::mem::take(&mut self.history),
            project_path: self.project_path.take(),
            export_path: self.export_path.take(),
            folder: self.folder.take(),
            file: self.file.take(),
            external: self.external.take(),
            run: std::mem::replace(&mut self.run, RunState::new()),
            notes: std::mem::take(&mut self.notes),
            insp_scroll: self.insp_scroll,
            profile: std::mem::take(&mut self.profile),
        }
    }

    /// Make `d` the live document.
    fn install(&mut self, d: Doc) {
        self.graph = d.graph;
        self.workflow_name = d.workflow_name;
        self.workspace = d.workspace;
        self.insp_tab = d.insp_tab;
        self.sel = d.sel;
        self.group = d.group;
        self.tab = d.tab;
        self.pan = d.pan;
        self.zoom = d.zoom;
        self.pending_fit = d.pending_fit;
        self.unsaved = d.unsaved;
        self.last_edit = d.last_edit;
        self.history = d.history;
        self.project_path = d.project_path;
        self.export_path = d.export_path;
        self.folder = d.folder;
        self.file = d.file;
        self.external = d.external;
        self.run = d.run;
        self.notes = d.notes;
        self.insp_scroll = d.insp_scroll;
        self.profile = d.profile;
        // Gestures never survive a tab switch.
        self.node_drag = None;
        self.connecting = None;
        self.lib_drag = None;
        self.box_from = None;
        self.find = None;
    }

    pub fn doc_count(&self) -> usize {
        self.docs.len()
    }

    /// Title and "has unsaved changes" of tab `i`.
    pub fn doc_title(&self, i: usize) -> (String, bool) {
        if i == self.active {
            (self.workflow_name.clone(), self.unsaved)
        } else {
            self.docs.get(i).map_or((String::new(), false), |d| (d.workflow_name.clone(), d.unsaved))
        }
    }

    /// For each tab whose name another open tab also has: where it is kept, as much of the path as tells them apart.
    /// `None` for a tab whose name is its own.
    pub fn tab_places(&self) -> Vec<Option<String>> {
        let names: Vec<String> = (0..self.doc_count()).map(|i| self.doc_title(i).0).collect();
        // a project is its folder, not the manifest inside it
        let kept: Vec<Option<PathBuf>> = (0..names.len())
            .map(|i| self.doc_path(i).map(|p| if App::is_project_path(&p) { crate::projectdir::folder_of(&p) } else { p }))
            .collect();
        let mut places = vec![None; names.len()];
        for (i, name) in names.iter().enumerate() {
            let group: Vec<usize> = (0..names.len()).filter(|j| names[*j] == *name).collect();
            if group.len() > 1 && group[0] == i {
                let paths: Vec<Option<&Path>> = group.iter().map(|j| kept[*j].as_deref()).collect();
                for (j, place) in group.iter().zip(tell_apart(&paths)) {
                    places[*j] = Some(place);
                }
            }
        }
        places
    }

    /// What to open to get tab `i` back: its project folder or file, or the imported source.
    pub fn doc_path(&self, i: usize) -> Option<PathBuf> {
        let (path, graph) = if i == self.active { (&self.project_path, &self.graph) } else { self.docs.get(i).map(|d| (&d.project_path, &d.graph))? };
        path.clone().or_else(|| graph.provenance.as_ref()?.path.clone())
    }

    /// Whether a run is in progress in tab `i`.
    pub fn doc_running(&self, i: usize) -> bool {
        if i == self.active {
            self.run.active()
        } else {
            self.docs.get(i).is_some_and(|d| d.run.active())
        }
    }

    /// An untouched document (the startup workflow or a blank one): opening something replaces it.
    pub fn is_pristine(&self) -> bool {
        !self.unsaved && self.project_path.is_none() && self.graph.provenance.is_none() && !self.run.active() && self.run.lines.is_empty()
    }

    /// Start and End, unconnected, as a new workflow begins, with nothing done to it yet: the canvas then says what to
    /// do next, and the two are not reported as problems.
    pub fn untouched(&self) -> bool {
        !self.unsaved
            && self.graph.provenance.is_none()
            && self.graph.edges.is_empty()
            && self.graph.nodes.len() == 2
            && self.graph.nodes.iter().all(|n| matches!(n.kind, Kind::Start | Kind::End))
            && !self.run.active()
            && self.run.lines.is_empty()
    }

    pub fn switch_to(&mut self, i: usize) {
        self.settings_tab.active = false; // choosing a workflow brings it in front of Settings
        self.rundash.active = false;
        if i == self.active || i >= self.docs.len() {
            return;
        }
        let cur = self.capture();
        self.docs[self.active] = cur;
        let next = std::mem::replace(&mut self.docs[i], Doc::empty());
        self.install(next);
        self.active = i;
    }

    pub fn next_doc(&mut self, step: isize) {
        let n = self.docs.len() as isize;
        let to = (self.active as isize + step).rem_euclid(n) as usize;
        self.switch_to(to);
    }

    /// Put `graph` into a tab of its own (or over the current tab when that one is untouched).
    /// The new document becomes the live one.
    pub fn open_graph(&mut self, graph: Graph, name: String, reuse_pristine: bool) {
        let mut run = RunState::new();
        run.python = self.run.python.clone();
        run.mock = self.run.mock;
        let mut doc = Doc::new(graph, name, run);
        doc.workspace = self.workspace.clone();
        doc.profile = self.profile.clone();
        if reuse_pristine && self.is_pristine() {
            self.install(doc);
        } else {
            let cur = self.capture();
            self.docs[self.active] = cur;
            self.docs.push(Doc::empty());
            self.active = self.docs.len() - 1;
            self.install(doc);
        }
    }

    /// Index of the open tab whose file is `path` (project or imported source).
    pub fn find_doc_by_path(&self, path: &Path) -> Option<usize> {
        // a project folder counts by its folder: another program may have given the definition its new name
        let canon = |p: &Path| {
            let p = if crate::brand::is_manifest(p) { crate::projectdir::folder_of(p) } else { p.to_path_buf() };
            std::fs::canonicalize(&p).unwrap_or(p)
        };
        let want = canon(path);
        let same = |a: &Option<PathBuf>, g: &Graph| {
            a.as_deref().is_some_and(|p| canon(p) == want) || g.provenance.as_ref().and_then(|p| p.path.as_deref()).is_some_and(|p| canon(p) == want)
        };
        (0..self.docs.len()).find(|&i| {
            if i == self.active {
                same(&self.project_path, &self.graph)
            } else {
                same(&self.docs[i].project_path, &self.docs[i].graph)
            }
        })
    }

    /// Moves tab `from` to position `to`; the tab in front stays in front.
    pub fn move_doc(&mut self, from: usize, to: usize) {
        if from == to || from >= self.docs.len() || to >= self.docs.len() {
            return;
        }
        let d = self.docs.remove(from);
        self.docs.insert(to, d);
        self.active = if self.active == from {
            to
        } else {
            let a = self.active - usize::from(from < self.active);
            a + usize::from(to <= a)
        };
    }

    /// Close tab `i`, asking first when it has unsaved changes.
    pub fn request_close(&mut self, i: usize) {
        if i >= self.docs.len() {
            return;
        }
        if self.doc_title(i).1 {
            self.pending = Some(Pending::Close(i));
        } else {
            self.close_doc(i);
        }
    }

    /// Close tab `i` without asking. Closing the last tab leaves a fresh blank workflow.
    pub fn close_doc(&mut self, i: usize) {
        if i >= self.docs.len() {
            return;
        }
        // A sticky tip is about the project it was raised for, so that project's tab closing takes the tip with it.
        // The active tab's path lives on `App`, any other tab's on its `Doc`.
        let closing = if i == self.active { self.project_path.clone() } else { self.docs[i].project_path.clone() };
        if self.tip_project.is_some() && closing == self.tip_project && self.toast.as_ref().is_some_and(|t| t.2) {
            self.toast = None;
            self.tip_project = None;
        }
        if self.docs.len() == 1 {
            let run = RunState::new();
            self.install(Doc::new(self.new_graph(), "Untitled workflow".into(), run));
            self.docs[0] = Doc::empty();
            return;
        }
        if i == self.active {
            self.docs.remove(i);
            let j = i.saturating_sub(1);
            let next = std::mem::replace(&mut self.docs[j], Doc::empty());
            self.install(next);
            self.active = j;
        } else {
            self.docs.remove(i);
            if i < self.active {
                self.active -= 1;
            }
        }
    }
}

/// A short name for each of `paths` that the others do not have: its last part, with as many of the folders above it as
/// it takes. A tab with no path yet says so, with a number when there are several.
fn tell_apart(paths: &[Option<&Path>]) -> Vec<String> {
    let parts: Vec<Vec<String>> = paths
        .iter()
        .map(|p| p.map_or_else(Vec::new, |p| p.components().filter_map(|c| match c {
            std::path::Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        }).collect()))
        .collect();
    let tail = |v: &[String], n: usize| v[v.len() - n.min(v.len())..].join("/");
    let unsaved = paths.iter().filter(|p| p.is_none()).count();
    let mut nth = 0;
    (0..parts.len())
        .map(|i| {
            if paths[i].is_none() {
                nth += 1;
                return if unsaved > 1 { format!("not saved {nth}") } else { "not saved".to_string() };
            }
            let mine = &parts[i];
            let n = (1..=mine.len()).find(|n| parts.iter().enumerate().all(|(j, other)| j == i || paths[j].is_none() || tail(other, *n) != tail(mine, *n)));
            tail(mine, n.unwrap_or(mine.len()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Kind;

    fn named(app: &mut App, name: &str) {
        app.open_graph(blank_graph(), name.into(), false);
    }

    fn titles(app: &App) -> Vec<String> {
        (0..app.doc_count()).map(|i| app.doc_title(i).0).collect()
    }

    #[test]
    fn each_tab_keeps_its_own_graph_selection_and_view() {
        let mut app = App::new();
        named(&mut app, "B");
        app.graph.add_node(Kind::Agent, pos2(0.0, 0.0)); // B now has 3 nodes
        app.sel = Sel::Node(1);
        app.zoom = 1.7;
        app.mark_dirty(0.0);
        named(&mut app, "C");
        assert_eq!(titles(&app), ["Untitled workflow", "B", "C"]);
        assert_eq!(app.active, 2);
        assert_eq!(app.graph.nodes.len(), 2);

        app.switch_to(1);
        assert_eq!(app.workflow_name, "B");
        assert_eq!((app.graph.nodes.len(), app.sel, app.zoom, app.unsaved), (3, Sel::Node(1), 1.7, true));
        app.switch_to(0);
        assert_eq!(app.graph.nodes.len(), 2); // the startup blank workflow, untouched
        assert!(!app.unsaved);
        assert_eq!(app.doc_title(1), ("B".to_string(), true));
    }

    #[test]
    fn opening_into_an_untouched_tab_replaces_it_but_not_an_edited_one() {
        let mut app = App::new();
        assert!(app.is_pristine());
        app.open_graph(blank_graph(), "First".into(), true);
        assert_eq!((app.doc_count(), app.workflow_name.as_str()), (1, "First"));
        app.mark_dirty(0.0);
        app.open_graph(blank_graph(), "Second".into(), true);
        assert_eq!(titles(&app), ["First", "Second"]);
    }

    #[test]
    fn closing_tabs_picks_a_sensible_neighbour_and_never_leaves_none() {
        let mut app = App::new();
        named(&mut app, "B");
        named(&mut app, "C");
        app.close_doc(2); // active tab closes -> previous tab
        assert_eq!((app.workflow_name.as_str(), app.active), ("B", 1));
        app.close_doc(0); // a tab left of the active one closes
        assert_eq!((titles(&app), app.active), (vec!["B".to_string()], 0));
        app.close_doc(0); // last tab -> fresh blank workflow
        assert_eq!((app.doc_count(), app.workflow_name.as_str(), app.graph.nodes.len()), (1, "Untitled workflow", 2));
    }

    #[test]
    fn closing_an_unsaved_tab_asks_first_and_clean_tabs_close_at_once() {
        let mut app = App::new();
        named(&mut app, "B");
        app.request_close(1);
        assert_eq!(app.doc_count(), 1, "clean tab closes immediately");
        named(&mut app, "C");
        app.mark_dirty(0.0);
        app.request_close(1);
        assert!(matches!(app.pending, Some(Pending::Close(1))));
        assert_eq!(app.doc_count(), 2);
    }

    #[test]
    fn the_same_file_is_not_opened_twice() {
        let mut app = App::new();
        named(&mut app, "B");
        app.project_path = Some(PathBuf::from("/tmp/b.relay.json"));
        named(&mut app, "C");
        assert_eq!(app.find_doc_by_path(Path::new("/tmp/b.relay.json")), Some(1));
        assert_eq!(app.find_doc_by_path(Path::new("/tmp/other.json")), None);
    }

    #[test]
    fn moving_a_tab_reorders_and_keeps_the_front_one_in_front() {
        let mut app = App::new();
        named(&mut app, "B");
        named(&mut app, "C");
        app.switch_to(1);
        app.move_doc(0, 2);
        assert_eq!((titles(&app), app.workflow_name.as_str(), app.active), (vec!["B".into(), "C".into(), "Untitled workflow".into()], "B", 0));
        app.move_doc(0, 2); // the front tab itself
        assert_eq!((titles(&app), app.active), (vec!["C".to_string(), "Untitled workflow".into(), "B".into()], 2));
        app.move_doc(1, 0);
        assert_eq!((titles(&app), app.active), (vec!["Untitled workflow".to_string(), "C".into(), "B".into()], 2));
        app.switch_to(1);
        assert_eq!(app.workflow_name, "C", "the parked tabs moved with their titles");
        app.move_doc(7, 0);
        assert_eq!(app.active, 1);
    }

    #[test]
    fn tabs_of_the_same_name_say_where_each_is_kept() {
        let at = |s: &'static str| Some(Path::new(s));
        assert_eq!(tell_apart(&[at("/work/a/pipeline"), at("/work/b/other")]), ["pipeline", "other"], "the last part is enough");
        assert_eq!(tell_apart(&[at("/work/a/pipeline"), at("/work/b/pipeline")]), ["a/pipeline", "b/pipeline"], "one folder more");
        assert_eq!(tell_apart(&[None, at("/x/graph.py"), None]), ["not saved 1", "graph.py", "not saved 2"]);

        let mut app = App::new();
        named(&mut app, "B");
        assert_eq!(app.tab_places(), [None, None], "names of their own need nothing more");
        named(&mut app, "B");
        app.project_path = Some(PathBuf::from("/work/copy/b.graphelier.json"));
        assert_eq!(app.tab_places(), [None, Some("not saved".to_string()), Some("b.graphelier.json".to_string())]);
    }

    #[test]
    fn cycling_wraps_around() {
        let mut app = App::new();
        named(&mut app, "B");
        named(&mut app, "C");
        app.next_doc(1);
        assert_eq!(app.workflow_name, "Untitled workflow");
        app.next_doc(-1);
        assert_eq!(app.workflow_name, "C");
    }
}
