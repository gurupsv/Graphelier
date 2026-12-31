//! Workflows kept in a project folder (`graphelier-project`, see `projectdir.rs`): create, open, save, export the runner,
//! and notice when someone edits the files outside Graphelier.
//!
//! A folder document is bound by `App::folder` (and `App::project_path`, which then names the manifest, so the
//! project directory of a run is the folder). `Folder::baseline` is the text of every file as Graphelier last read or
//! wrote it. That is what "changed outside" is measured against, and what `projectdir::write_dir` may remove when a
//! node is deleted (`owned`). Nothing else in the folder is ever touched.
//!
//! A workflow kept in a single `*.graphelier.json` is bound by `App::file` instead and watched the same way.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use egui::{pos2, vec2, Align2, Color32, Id, Key, Rect, RichText, Stroke, Ui};

use crate::brand::{self, Names};
use crate::app::App;
use crate::ci::{self, Extras};
use crate::convert;
use crate::icons::{self, Icon};
use crate::merge::{Kind as ChangeKind, Merge, Side};
use crate::model::{Graph, NodeId};
use crate::project::Loaded;
use crate::projectdir::{self, Files, WriteReport};
use crate::runtime;
use crate::theme::*;

/// How often the open folder is looked at for outside edits (seconds).
const WATCH_EVERY: f64 = 1.0;

type Stamp = BTreeMap<String, Option<(Option<SystemTime>, u64)>>;

fn stamp_of<'a>(dir: &Path, keys: impl Iterator<Item = &'a String>) -> Stamp {
    keys.map(|k| (k.clone(), std::fs::metadata(dir.join(k)).ok().map(|m| (m.modified().ok(), m.len())))).collect()
}

/// The project folder a document is bound to.
pub struct Folder {
    pub dir: PathBuf,
    /// Text of every file as last read or written (what "changed outside Graphelier" is measured against).
    pub baseline: Files,
    /// The file names this folder uses; a Save keeps them.
    pub names: &'static Names,
    /// Every file Graphelier wrote or read here: the only ones it may delete.
    pub owned: BTreeSet<String>,
    stamp: Stamp,
    checked: f64,
    /// The stamp of an edit that could not be read, so it is reported once.
    failed: Option<Stamp>,
    /// The side-by-side comparison of an outside edit with this tab's version, while the user goes through it.
    pub merge: Option<Merge>,
}

impl Folder {
    fn new(dir: PathBuf, names: &'static Names, baseline: Files, owned: BTreeSet<String>) -> Folder {
        let stamp = stamp_of(&dir, baseline.keys());
        Folder { dir, names, baseline, owned, stamp, checked: f64::NEG_INFINITY, failed: None, merge: None }
    }

    pub fn manifest(&self) -> PathBuf {
        self.dir.join(self.names.manifest)
    }

    /// Another run of the app may have given this folder the new names (`convert`). Take them over, so that only a real
    /// edit counts as one.
    fn follow_names(&mut self) {
        if self.names == &brand::RELAY && Names::in_dir(&self.dir) == Some(&brand::GRAPHELIER) && !self.manifest().exists() {
            self.names = &brand::GRAPHELIER;
            self.baseline = convert::renamed(&self.baseline);
            self.owned = self.owned.iter().map(|k| convert::new_name(k).to_string()).collect();
        }
    }

    /// The files that are on disk with a text this tab has neither read nor written. The texts are compared, not size
    /// and time; other line endings are no edit (`projectdir::write_dir` leaves those files alone), and a file that is
    /// gone has nothing to lose.
    fn unseen(&self) -> Vec<String> {
        let lf = |t: &str| t.replace("\r\n", "\n");
        let differs = |k: &str, seen: &str| {
            let path = self.dir.join(k);
            crate::safefs::read_text(&path).map_or_else(|_| path.exists(), |t| lf(&t) != lf(seen))
        };
        self.baseline.iter().filter(|(k, seen)| differs(k, seen)).map(|(k, _)| k.clone()).collect()
    }
}

/// The size and time of a file; `None` when it is not there.
type FileStamp = Option<(Option<SystemTime>, u64)>;

fn file_stamp(path: &Path) -> FileStamp {
    std::fs::metadata(path).ok().map(|m| (m.modified().ok(), m.len()))
}

/// What is in `path` now, or why it cannot be read.
fn read_now(path: &Path) -> Result<String, String> {
    crate::safefs::read_text(path).map_err(|e| e.to_string())
}

/// The single `*.graphelier.json` a document is bound to.
pub struct WorkflowFile {
    pub path: PathBuf,
    /// What the user has seen of the file: its text as last read or written, or what they chose to write over.
    seen: Result<String, String>,
    stamp: FileStamp,
    checked: f64,
    /// The comparison of this tab with the file, while the user is choosing.
    merge: Option<Merge>,
}

impl WorkflowFile {
    pub fn new(path: PathBuf, text: String) -> WorkflowFile {
        let stamp = file_stamp(&path);
        WorkflowFile { path, seen: Ok(text), stamp, checked: f64::NEG_INFINITY, merge: None }
    }

    fn name(&self) -> String {
        dir_name(&self.path)
    }

    /// Read the file as a workflow; also its text.
    fn load(&self) -> Result<(Loaded, String), String> {
        let text = read_now(&self.path)?;
        Ok((self.parse(&text)?, text))
    }

    fn parse(&self, text: &str) -> Result<Loaded, String> {
        let mut l = crate::project::from_json(text)?;
        l.graph.base_dir = self.path.parent().map(Path::to_path_buf);
        Ok(l)
    }
}

/// Give a combined single-file workflow the node ids it had. It was put together as a project folder, which numbers
/// its nodes afresh. `base` is what was last seen of the file, `mine` this tab's graph and `theirs` the one on disk.
fn restore_ids(merged: &mut Graph, base: &Graph, mine: &Graph, theirs: &Graph) {
    let keyed = |g: &Graph| -> HashMap<String, (NodeId, String)> {
        projectdir::node_keys(g).into_iter().zip(g.nodes.iter().map(|n| (n.id, n.ident.clone()))).collect()
    };
    let (ours, disk) = (keyed(mine), keyed(theirs));
    let before: HashSet<NodeId> = base.nodes.iter().map(|n| n.id).collect();
    let used = mine.last_id();
    let mut next = used.max(theirs.last_id());
    let mut taken = HashSet::new();
    // This tab's nodes first: the selection and undo know them by these ids.
    let mut ids: Vec<Option<NodeId>> = merged.nodes.iter().map(|n| ours.get(&n.ident).map(|x| x.0).filter(|id| taken.insert(*id))).collect();
    for (slot, n) in ids.iter_mut().zip(&merged.nodes) {
        if slot.is_none() {
            // The disk's id, unless this tab once gave it to a node it has since removed.
            let theirs = disk.get(&n.ident).map(|x| x.0).filter(|id| (before.contains(id) || *id > used) && taken.insert(*id));
            *slot = Some(theirs.unwrap_or_else(|| {
                next += 1;
                next
            }));
        }
    }
    for n in &mut merged.nodes {
        if let Some((_, ident)) = ours.get(&n.ident).or_else(|| disk.get(&n.ident)) {
            n.ident = ident.clone();
        }
    }
    merged.set_ids(&ids.into_iter().flatten().collect::<Vec<_>>(), used);
}

/// What the top bar's Open and Export buttons offer.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Menu {
    Open,
    Export,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Act {
    OpenFile,
    OpenFolder,
    /// One of the recently opened workflows: the index into the rows `menu_items` appended for `config.projects`.
    OpenRecent(usize),
    ExportRunner,
    UpdateRunner,
    AddCi,
    AddLanggraph,
    Convert,
    ExportPython,
}

impl Act {
    fn icon(self) -> Icon {
        match self {
            Act::OpenFile | Act::ExportPython => Icon::File,
            Act::OpenFolder | Act::ExportRunner | Act::OpenRecent(_) => Icon::Folder,
            Act::UpdateRunner | Act::Convert => Icon::Export,
            Act::AddCi => Icon::Play,
            Act::AddLanggraph => Icon::Graph,
        }
    }
}

/// How long a picked menu row stays lit (seconds).
const PICK_FLASH: f64 = 0.14;

/// One row of a top bar drop-down: an icon tile, the label and, after two spaces, a note in grey. It lights up under
/// the pointer and fills while pressed or once picked. Text too wide for the row ends in "…". `tip` is shown on
/// hover. Returns whether it was clicked.
fn menu_row(ui: &mut Ui, label: &str, icon: Icon, enabled: bool, picked: bool, tip: Option<&str>) -> bool {
    let sense = if enabled { egui::Sense::click() } else { egui::Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), sense);
    let resp = if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let hot = enabled && (resp.hovered() || resp.has_focus());
    let down = enabled && (picked || resp.is_pointer_button_down_on());
    let p = ui.painter();
    let (fill, ink, note, tile, glyph) = if down {
        (pal().accent_fill, ON_ACCENT, ON_ACCENT.gamma_multiply(0.8), pal().selected, ON_ACCENT)
    } else if hot {
        (pal().primary_soft, pal().primary, pal().muted, pal().panel, pal().primary)
    } else if enabled {
        (pal().panel, pal().ink, pal().muted, pal().surface, pal().muted)
    } else {
        (pal().panel, pal().faint, pal().faint, pal().surface, pal().faint)
    };
    p.rect_filled(rect, cr(7.0), fill);
    // Pressed rows give a little: the content moves down a point.
    let cy = rect.center().y + if down { 1.0 } else { 0.0 };
    let square = Rect::from_center_size(pos2(rect.left() + 18.0, cy), vec2(24.0, 24.0));
    p.rect_filled(square, cr(6.0), tile);
    icons::paint(p, icon, square.center(), 14.0, glyph);
    let (title, rest) = label.split_once("  ").unwrap_or((label, ""));
    // One line each, cut with "…" at the row's right edge so nothing is painted outside the menu.
    let line = |x: f32, s: &str, size: f32, w: W, color: Color32| {
        let mut job = egui::text::LayoutJob::simple_singleline(s.to_string(), egui::FontId::new(size, family(p.ctx(), w, false)), color);
        job.wrap = egui::text::TextWrapping::truncate_at_width((rect.right() - 8.0 - x).max(0.0));
        let g = p.layout_job(job);
        let at = Align2::LEFT_CENTER.anchor_size(pos2(x, cy), g.size());
        p.galley(at.min, g, color);
        at.right()
    };
    let end = line(rect.left() + 38.0, title, 12.5, W::Semi, ink);
    if !rest.is_empty() {
        line(end + 8.0, rest.trim(), 11.0, W::Regular, note);
    }
    let clicked = resp.clicked();
    if let Some(tip) = tip {
        resp.on_hover_text(tip);
    }
    clicked
}

/// How many recently opened workflows the Open menu lists.
const RECENT_OPEN: usize = 10;

/// The "Convert to the new file names" dialog: what would change, and afterwards what is left to do by hand.
pub struct ConvertDialog {
    pub plan: convert::Plan,
    pub done: bool,
}

/// The "New workflow" dialog.
pub struct NewDialog {
    pub name: String,
    pub location: String,
    pub error: Option<String>,
    /// Also write a GitHub Actions workflow / `langgraph.json`.
    pub extras: Extras,
    first: bool,
}

impl NewDialog {
    pub fn new(location: &Path) -> NewDialog {
        NewDialog { name: "My workflow".into(), location: location.display().to_string(), error: None, extras: Extras { ci: true, langgraph: false }, first: true }
    }

    /// The folder this dialog would create, or why it cannot.
    pub fn target(&self) -> Result<PathBuf, String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("Give the workflow a name.".into());
        }
        if self.location.trim().is_empty() {
            return Err("Choose where to create it.".into());
        }
        let dir = Path::new(self.location.trim()).join(crate::export::slug(name));
        check_new_dir(&dir)?;
        Ok(dir)
    }
}

fn hidden_only(dir: &Path) -> bool {
    std::fs::read_dir(dir).is_ok_and(|d| d.flatten().all(|e| e.file_name().to_string_lossy().starts_with('.')))
}

/// A folder a new project may be created in: it does not exist yet, or holds nothing (hidden files aside).
fn check_new_dir(dir: &Path) -> Result<(), String> {
    if projectdir::is_project(dir) {
        return Err(format!("{} already holds a Graphelier project.", dir.display()));
    }
    if dir.exists() && !(dir.is_dir() && hidden_only(dir)) {
        return Err(format!("{} already exists and is not empty.", dir.display()));
    }
    Ok(())
}

/// The folder to write a new project into after the user picked `picked`: the folder itself when it is empty,
/// else a new folder named after the workflow inside it.
pub fn choose_target(picked: &Path, name: &str) -> Result<PathBuf, String> {
    if projectdir::is_project(picked) {
        return Err(format!("{} already holds a Graphelier project. Pick another folder.", picked.display()));
    }
    if !picked.exists() || hidden_only(picked) {
        return Ok(picked.to_path_buf());
    }
    let sub = picked.join(crate::export::slug(name));
    check_new_dir(&sub).map(|()| sub)
}

/// Write the project files (and the runner when `runner`) into `dir`.
struct Written {
    folder: Folder,
    report: WriteReport,
    notes: Vec<String>,
}

fn write_project(dir: &Path, g: &Graph, name: &str, workspace: &str, (names, previous): (&'static Names, &BTreeSet<String>), runner: bool, extras: Extras) -> Result<Written, String> {
    let files = projectdir::to_files_as(g, name, workspace, names)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("couldn't create {}: {e}", dir.display()))?;
    let report = projectdir::write_dir(dir, &files, previous)?;
    let mut notes = vec![];
    if runner {
        notes.extend(write_runner(dir, g, names)?);
        write_missing(dir, &scaffold_files(g, name, names))?;
    }
    if extras.ci {
        notes.push(write_ci(dir, g, name, names)?);
    }
    if extras.langgraph {
        notes.push(write_langgraph(dir, name, names)?);
    }
    let owned = files.keys().cloned().collect();
    // The schema is only ever written, so an edit of it is not an edit of the workflow.
    let baseline: Files = files.into_iter().filter(|(k, _)| k != names.schema).collect();
    Ok(Written { folder: Folder::new(dir.to_path_buf(), names, baseline, owned), report, notes })
}

/// The files a project folder gets once, next to the runner: README, `.env.example`, `.gitignore`.
pub fn scaffold_files(g: &Graph, name: &str, names: &Names) -> Files {
    Files::from([
        ("README.md".to_string(), ci::readme(g, name, &crate::export::slug(name), names)),
        (".env.example".to_string(), ci::env_example(g)),
        (".gitignore".to_string(), ci::gitignore().to_string()),
    ])
}

/// Write the files of `files` that do not exist yet; what the user has may have been edited, so it stays. Returns what was written.
fn write_missing(dir: &Path, files: &Files) -> Result<Vec<String>, String> {
    let new: Files = files.iter().filter(|(k, _)| !dir.join(k).exists()).map(|(k, v)| (k.clone(), v.clone())).collect();
    projectdir::write_dir(dir, &new, &BTreeSet::new()).map(|r| r.written)
}

/// The Actions workflow at the repository root; an existing one is left alone. Says what happened.
fn write_ci(dir: &Path, g: &Graph, name: &str, names: &Names) -> Result<String, String> {
    let (path, rel) = ci::workflow_path(dir, &crate::export::slug(name));
    let shown = path.strip_prefix(dir.parent().unwrap_or(dir)).unwrap_or(&path).display().to_string();
    if !ci::safe_rel(&rel) {
        return Err(format!("couldn't write {shown}: the project folder's name can't be used in a GitHub Actions file (it holds “${{{{” or a line break)"));
    }
    if path.exists() {
        return Ok(format!("{shown} already exists, kept (delete it to generate a new one)"));
    }
    // `<root>/.github/workflows/x.yml`: neither folder may be a link that leads out of the repository.
    if let Some(root) = path.ancestors().nth(3) {
        crate::safefs::create_parents_in(root, &path).map_err(|e| format!("couldn't write {}: {e}", path.display()))?;
    }
    crate::safefs::write_new(&path, ci::workflow_yaml(g, name, &rel, names).as_bytes(), None).map_err(|e| format!("couldn't write {}: {e}", path.display()))?;
    let n = ci::needs(g);
    let add: Vec<String> = n.secrets.iter().map(|s| format!("secret {s}")).chain(n.vars.iter().map(|v| format!("variable {v}"))).collect();
    let todo = if add.is_empty() { String::new() } else { format!("; add as repository {}", add.join(", ")) };
    Ok(format!("wrote {}{todo}", path.display()))
}

fn write_langgraph(dir: &Path, name: &str, names: &Names) -> Result<String, String> {
    let files = ci::langgraph_files(&crate::export::slug(name), names);
    let done = write_missing(dir, &files)?;
    Ok(if done.is_empty() { "langgraph.json already exists, kept".to_string() } else { format!("wrote {}", done.join(" and ")) })
}

/// The runner always. `runner/requirements.txt` is written from the default list when it is missing; an existing file
/// keeps its lines, and packages that list names which the file does not are added.
fn write_runner(dir: &Path, g: &Graph, names: &Names) -> Result<Vec<String>, String> {
    let mut files = runtime::runner_files(g, names);
    let mut notes = vec![];
    if let Ok(existing) = crate::safefs::read_text(&dir.join(runtime::REQUIREMENTS_FILE)) {
        let wanted = files.get(runtime::REQUIREMENTS_FILE).cloned().unwrap_or_default();
        let merged = crate::venv::add_missing(&existing, &wanted);
        let existing_n = existing.replace("\r\n", "\n");
        if merged != existing_n {
            files.insert(runtime::REQUIREMENTS_FILE.to_string(), merged);
            notes.push("added missing packages to runner/requirements.txt".to_string());
        } else {
            if existing_n != wanted {
                notes.push("kept your runner/requirements.txt (it differs from the default list and what the models need)".to_string());
            }
            files.remove(runtime::REQUIREMENTS_FILE);
        }
    }
    projectdir::write_dir(dir, &files, &BTreeSet::new())?;
    Ok(notes)
}

/// The Export menu entry that replaces a folder's runner (the menu adds the folder's name). Notes that send people there
/// use this text; `tools/graphelier_run.py` repeats it.
pub const UPDATE_RUNNER: &str = "Save and update runner";

/// A word about the runner in `dir`, when it is missing or older than the one Graphelier carries.
fn runner_hint(dir: &Path, names: &Names) -> Option<String> {
    let Ok(text) = crate::safefs::read_text(&dir.join(names.runner)) else {
        return Some(format!("no {} yet: Export > {UPDATE_RUNNER}", names.runner));
    };
    let (have, ours) = (runtime::version_in(&text)?, runtime::embedded_version()?);
    (have < ours).then(|| format!("its runner is version {have}, Graphelier has {ours}: Export > {UPDATE_RUNNER}"))
}

fn snapshot(dir: &Path, keys: impl Iterator<Item = String>) -> Files {
    keys.filter_map(|k| crate::safefs::read_text(&dir.join(&k)).ok().map(|t| (k, t))).collect()
}

fn changed_files(old: &Files, new: &Files) -> Vec<String> {
    let mut out: Vec<String> = old.keys().chain(new.keys()).filter(|k| old.get(*k) != new.get(*k)).cloned().collect();
    out.sort();
    out.dedup();
    out
}

fn list(files: &[String]) -> String {
    match files {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [a, rest @ ..] => format!("{a} and {} more", rest.len()),
    }
}

fn dir_name(dir: &Path) -> String {
    dir.file_name().and_then(|f| f.to_str()).unwrap_or("folder").to_string()
}

/// A recently opened workflow as one menu row: the name of the project folder, or of the file. Its path is the row's
/// tooltip.
fn recent_label(path: &Path) -> String {
    if App::is_project_path(path) { dir_name(&projectdir::folder_of(path)) } else { path.file_name().and_then(|f| f.to_str()).unwrap_or("workflow").to_string() }
}

/// The icon of the same row: a project folder (a manifest counts as its folder, which is what the row opens) gets the
/// folder icon, a single file the file one. It follows `recent_label`, so the two never disagree.
fn recent_icon(path: &Path) -> Icon {
    if App::is_project_path(path) { Icon::Folder } else { Icon::File }
}

impl App {
    /// Where a dialog should start: beside the open project, else the last place used, else the home folder.
    pub fn default_location(&self) -> PathBuf {
        self.last_location
            .clone()
            .or_else(|| self.folder.as_ref().and_then(|f| f.dir.parent().map(Path::to_path_buf)))
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default()
    }

    pub fn open_new_dialog(&mut self) {
        self.new_dialog = Some(NewDialog::new(&self.default_location()));
    }

    /// Create a project folder holding a blank workflow and its runner, and open it in a tab of its own.
    pub fn create_project(&mut self, name: &str, dir: &Path, extras: Extras, now: f64) -> Result<(), String> {
        check_new_dir(dir)?;
        let g = self.new_graph();
        let w = write_project(dir, &g, name, &self.workspace, (brand::WRITE, &BTreeSet::new()), true, extras)?;
        let tail: String = w.notes.iter().map(|n| format!(" · {n}")).collect();
        self.open_graph(g, name.to_string(), false);
        self.project_path = Some(w.folder.manifest());
        self.folder = Some(w.folder);
        self.remember_project(now);
        self.last_location = dir.parent().map(Path::to_path_buf);
        self.show_toast(format!("Created {} · run it with: python {} run {}{tail}", dir.display(), brand::WRITE.runner, brand::WRITE.manifest), now);
        Ok(())
    }

    /// Open a project folder (or its `graphelier.workflow.json`) in a tab.
    pub fn open_folder(&mut self, path: &Path, now: f64) {
        let dir = projectdir::folder_of(path);
        if let Some(i) = self.find_doc_by_path(&projectdir::manifest_in(&dir)) {
            self.switch_to(i);
            self.show_toast(format!("{} is already open", dir_name(&dir)), now);
            return;
        }
        match projectdir::read_dir(&dir) {
            Ok(o) => {
                let (nodes, edges) = (o.loaded.graph.nodes.len(), o.loaded.graph.edges.len());
                let hint = runner_hint(&dir, o.names);
                let owned = projectdir::owned_of(&o);
                self.open_graph(o.loaded.graph, o.loaded.name, true);
                if let Some(w) = o.loaded.workspace {
                    self.workspace = w;
                }
                self.notes = o.loaded.warnings;
                let folder = Folder::new(dir.clone(), o.names, o.files, owned);
                self.project_path = Some(folder.manifest());
                self.folder = Some(folder);
                self.remember_project(now);
                self.last_location = dir.parent().map(Path::to_path_buf);
                let tail = hint.map_or(String::new(), |h| format!(" · {h}"));
                self.show_toast(format!("Opened {}: {nodes} nodes, {edges} edges{tail}", dir_name(&dir)), now);
                self.refresh_starter_tools(now);
            }
            Err(e) => self.open_error = Some(format!("Couldn't open {}:\n{e}", dir.display())),
        }
    }

    pub fn pick_and_open_folder(&mut self, now: f64) {
        if let Some(dir) = rfd::FileDialog::new().set_title("Open a Graphelier project folder").set_directory(self.open_start_dir()).pick_folder() {
            self.remember_open_dir(&dir, now);
            self.open_folder(&dir, now);
        }
    }

    /// Ask for a folder and turn it into the project folder of this workflow. `None` when cancelled or unusable.
    fn pick_project_folder(&mut self, title: &str, now: f64) -> Option<PathBuf> {
        let picked = rfd::FileDialog::new().set_title(title).set_directory(self.default_location()).pick_folder()?;
        if self.folder.as_ref().is_some_and(|f| f.dir == picked) {
            return Some(picked);
        }
        match choose_target(&picked, &self.workflow_name) {
            Ok(dir) => Some(dir),
            Err(e) => {
                self.show_toast(e, now);
                None
            }
        }
    }

    /// Save into the project folder: the one this workflow lives in, or one to choose (`ask`, or none yet).
    pub fn save_to_folder(&mut self, ask: bool, now: f64) {
        let dir = match (&self.folder, ask) {
            (Some(f), false) => f.dir.clone(),
            _ => match self.pick_project_folder("Save the workflow as a project folder", now) {
                Some(d) => d,
                None => return,
            },
        };
        self.write_folder(&dir, false, now);
    }

    /// Write the project (and the runner when `runner`) into `dir` and bind this workflow to it.
    pub fn write_folder(&mut self, dir: &Path, runner: bool, now: f64) -> bool {
        let same = self.folder.as_ref().is_some_and(|f| f.dir == dir);
        let base_before = self.graph.base_dir.clone();
        if !same {
            self.graph.base_dir = Some(dir.to_path_buf()); // subgraph paths now read from here
        }
        if same {
            // Someone may have edited the files since the last look: never write over that without asking.
            if let Some(f) = self.folder.as_mut().filter(|f| !f.unseen().is_empty()) {
                f.stamp.clear(); // so the look below reads them even when size and time are the same
            }
            self.watch_folder(now, true);
            // What is still unseen could not be loaded (a half-finished edit).
            let unseen = self.folder.as_ref().map_or(vec![], Folder::unseen);
            if self.external.is_none() && !unseen.is_empty() {
                self.external = Some(unseen);
            }
            if self.external.is_some() {
                self.show_toast("Files in the project folder changed outside Graphelier: choose what to do with them first", now);
                return false;
            }
        }
        let (names, previous) = match (&self.folder, same) {
            (Some(f), true) => (f.names, f.owned.clone()),
            _ => (brand::WRITE, BTreeSet::new()),
        };
        match write_project(dir, &self.graph, &self.workflow_name, &self.workspace, (names, &previous), runner, Extras::default()) {
            Ok(w) => {
                let n = w.report.written.len();
                let mut msg = match (n, w.report.removed.len()) {
                    (0, 0) => format!("Saved {}: nothing had changed", dir_name(dir)),
                    (n, 0) => format!("Saved {} ({n} file{} written)", dir_name(dir), if n == 1 { "" } else { "s" }),
                    (n, r) => format!("Saved {} ({n} written, {r} removed)", dir_name(dir)),
                };
                if runner {
                    msg.push_str(" · runner updated");
                }
                for note in &w.notes {
                    msg.push_str(&format!(" · {note}"));
                }
                self.project_path = Some(w.folder.manifest());
                self.folder = Some(w.folder);
                self.file = None;
                self.remember_project(now);
                self.external = None;
                self.unsaved = false;
                self.last_edit = None;
                self.last_location = dir.parent().map(Path::to_path_buf);
                self.show_toast(msg, now);
                true
            }
            Err(e) => {
                self.graph.base_dir = base_before; // the workflow still lives where it did, and so do its subgraphs
                self.show_toast(format!("Couldn't save {}: {e}", dir_name(dir)), now);
                false
            }
        }
    }

    /// Export > "Runner project (folder)…": save the workflow with its runner into a folder of the user's choice.
    pub fn export_runner(&mut self, now: f64) {
        if self.graph.provenance.is_some() {
            self.show_toast("An imported .py workflow is already Python: use Export > Python module", now);
            return;
        }
        let Some(dir) = self.pick_project_folder("Export the workflow and its runner to a folder", now) else { return };
        self.write_folder(&dir, true, now);
    }

    /// Export > "Save and update runner in …/": the runner of this folder is replaced by the one Graphelier carries.
    pub fn update_runner(&mut self, now: f64) {
        match self.folder.as_ref().map(|f| f.dir.clone()) {
            Some(dir) => {
                self.write_folder(&dir, true, now);
            }
            None => self.export_runner(now),
        }
    }

    /// Export > "Add GitHub Actions workflow".
    pub fn add_ci(&mut self, now: f64) {
        let Some((dir, names)) = self.folder.as_ref().map(|f| (f.dir.clone(), f.names)) else { return };
        let msg = write_ci(&dir, &self.graph, &self.workflow_name, names).map_or_else(|e| format!("Couldn't write the workflow: {e}"), |m| format!("GitHub Actions: {m}"));
        self.show_toast(msg, now);
    }

    /// Export > "Add langgraph.json".
    pub fn add_langgraph(&mut self, now: f64) {
        let Some((dir, names)) = self.folder.as_ref().map(|f| (f.dir.clone(), f.names)) else { return };
        let msg = write_langgraph(&dir, &self.workflow_name, names).map_or_else(|e| format!("Couldn't write langgraph.json: {e}"), |m| format!("LangGraph: {m}"));
        self.show_toast(msg, now);
    }

    /// Whether the files of this folder are what the tab shows: no unsaved changes, no outside edit waiting.
    fn in_step_with_disk(&mut self, now: f64) -> bool {
        self.watch_folder(now, true);
        !self.unsaved && self.external.is_none() && self.folder.as_ref().is_some_and(|f| f.unseen().is_empty())
    }

    /// Export > "Convert to the new file names…": show what would change (`convert`).
    pub fn ask_convert(&mut self, now: f64) {
        if !self.in_step_with_disk(now) {
            return self.show_toast("Save this workflow and settle outside changes first, then convert it", now);
        }
        let Some(dir) = self.folder.as_ref().map(|f| f.dir.clone()) else { return };
        match convert::plan(&dir) {
            Ok(Some(plan)) => self.convert = Some(ConvertDialog { plan, done: false }),
            Ok(None) => self.show_toast(format!("{} has the new file names already", dir_name(&dir)), now),
            Err(e) => self.show_toast(format!("Can't convert: {e}"), now),
        }
    }

    /// "Convert" in that dialog.
    pub fn convert_now(&mut self, now: f64) {
        let Some(mut d) = self.convert.take() else { return };
        if !self.in_step_with_disk(now) {
            return self.show_toast("The files changed in the meantime: nothing was converted", now);
        }
        let result = convert::apply(&d.plan);
        self.watch_folder(now, true); // takes over the new names
        self.remember_project(now);
        match result {
            Ok(()) => {
                self.show_toast(format!("{} has the new file names", dir_name(&d.plan.dir)), now);
                d.done = true;
                if !d.plan.mentions.is_empty() {
                    self.convert = Some(d); // what is left to do
                }
            }
            Err(e) => self.show_toast(format!("Convert: {e}"), now),
        }
    }

    // ---- outside edits -------------------------------------------------------------------------------

    /// Look at the open project folder (at most once a second unless `force`): when files were edited outside Graphelier,
    /// reload them (nothing unsaved here) or ask (`App::external`).
    pub fn watch_folder(&mut self, now: f64, force: bool) {
        let Some(f) = self.folder.as_mut() else { return };
        if (!force && now - f.checked < WATCH_EVERY) || self.external.is_some() {
            return;
        }
        f.checked = now;
        f.follow_names();
        self.project_path = Some(f.manifest());
        let stamp = stamp_of(&f.dir, f.baseline.keys());
        if stamp == f.stamp || f.failed.as_ref() == Some(&stamp) {
            return;
        }
        let dir = f.dir.clone();
        match projectdir::read_dir(&dir) {
            Err(e) => {
                f.failed = Some(stamp);
                self.show_toast(format!("Couldn't read {} after it changed: {e}. Keeping the open version.", dir_name(&dir)), now);
            }
            Ok(o) => {
                let changed = changed_files(&f.baseline, &o.files);
                if changed.is_empty() {
                    f.stamp = stamp; // touched, not changed
                } else if self.unsaved {
                    self.external = Some(changed);
                } else {
                    self.adopt(o, &changed, now);
                }
            }
        }
    }

    /// The same look at a workflow kept in a single file. An imported tab is left alone: its file holds the graph
    /// only, so loading it would lose the link to the Python source. Save still asks (`may_write_file`).
    pub fn watch_file(&mut self, now: f64, force: bool) {
        let Some(f) = self.file.as_mut() else { return };
        if (!force && now - f.checked < WATCH_EVERY) || self.external.is_some() || self.graph.provenance.is_some() {
            return;
        }
        f.checked = now;
        let stamp = file_stamp(&f.path);
        if stamp == f.stamp {
            return;
        }
        f.stamp = stamp; // looked at: a file that does not load is reported once, `seen` still says it was not taken
        if read_now(&f.path) == f.seen {
            return; // touched, not changed
        }
        let name = f.name();
        match f.load() {
            Err(e) => self.show_toast(format!("Couldn't read {name} after it changed: {e}. Keeping the open version."), now),
            Ok(_) if self.unsaved => self.external = Some(vec![name]),
            Ok((l, text)) => self.adopt_file(l, text, now),
        }
    }

    fn adopt_file(&mut self, l: Loaded, text: String, now: f64) {
        let Some(f) = self.file.as_mut() else { return };
        *f = WorkflowFile::new(f.path.clone(), text);
        let name = f.name();
        self.take_loaded(l);
        self.external = None;
        self.unsaved = false;
        self.last_edit = None;
        self.show_toast(format!("Reloaded {name} from disk"), now);
    }

    /// Whether Save may write `path`. The text on disk is compared, not its time, so no edit slips through. When it is
    /// not what the user has seen, a tab with nothing to lose reloads and any other asks; neither writes.
    pub fn may_write_file(&mut self, path: &Path, now: f64) -> bool {
        let Some(f) = self.file.as_ref().filter(|f| f.path == path && f.path.exists()) else { return true };
        if read_now(path) == f.seen {
            self.external = None;
            if let Some(f) = self.file.as_mut() {
                f.merge = None;
            }
            return true;
        }
        let name = f.name();
        match f.load() {
            Ok((l, text)) if !self.unsaved && self.graph.provenance.is_none() => self.adopt_file(l, text, now),
            _ => {
                self.show_toast(format!("{name} changed outside Graphelier: choose what to do with it first"), now);
                self.external = Some(vec![name]);
            }
        }
        false
    }

    /// Replace the open workflow by what is on disk, keeping the view and the selection where they still make sense.
    fn adopt(&mut self, o: projectdir::Opened, changed: &[String], now: f64) {
        let Some(f) = self.folder.as_mut() else { return };
        f.owned = projectdir::owned_of(&o);
        self.project_path = Some(f.dir.join(o.names.manifest));
        f.stamp = stamp_of(&f.dir, o.files.keys());
        f.baseline = o.files;
        f.names = o.names;
        f.failed = None;
        f.merge = None;
        self.take_loaded(o.loaded);
        self.external = None;
        self.unsaved = false;
        self.last_edit = None;
        self.show_toast(format!("Reloaded {} from disk", list(changed)), now);
    }

    /// Make a freshly read workflow the open one, keeping the view and the selection where they still make sense.
    fn take_loaded(&mut self, l: Loaded) {
        self.graph = l.graph;
        self.workflow_name = l.name;
        if let Some(w) = l.workspace {
            self.workspace = w;
        }
        self.notes = l.warnings;
        self.sel = match self.sel {
            crate::app::Sel::Node(id) if self.graph.node(id).is_none() => crate::app::Sel::None,
            crate::app::Sel::Edge(i) if i >= self.graph.edges.len() => crate::app::Sel::None,
            s => s,
        };
    }

    /// "Reload from disk": drop the unsaved changes of this tab and read the folder (or file) again.
    pub fn reload_from_disk(&mut self, now: f64) {
        if let (None, Some(f)) = (&self.folder, &self.file) {
            let name = f.name();
            return match f.load() {
                Ok((l, text)) => self.adopt_file(l, text, now),
                Err(e) => self.show_toast(format!("Couldn't read {name}: {e}. Keeping the open version."), now),
            };
        }
        let Some(dir) = self.folder.as_ref().map(|f| f.dir.clone()) else { return };
        match projectdir::read_dir(&dir) {
            Ok(o) => {
                let changed = self.external.take().unwrap_or_default();
                self.adopt(o, &changed, now);
            }
            Err(e) => self.show_toast(format!("Couldn't read {}: {e}. Keeping the open version.", dir_name(&dir)), now),
        }
    }

    /// "Keep my changes": what is on disk now counts as seen; the next Save writes this tab's version over it.
    pub fn keep_mine(&mut self) {
        if let (None, Some(f)) = (&self.folder, &mut self.file) {
            f.seen = read_now(&f.path);
            f.stamp = file_stamp(&f.path);
            f.merge = None;
            self.external = None;
            self.unsaved = true; // this tab and the disk differ
            return;
        }
        let Some(f) = self.folder.as_mut() else { return };
        f.follow_names();
        self.project_path = Some(f.manifest());
        let keys: BTreeSet<String> = f.baseline.keys().cloned().chain([f.names.manifest.to_string(), f.names.layout.to_string()]).collect();
        f.baseline = snapshot(&f.dir, keys.into_iter());
        f.stamp = stamp_of(&f.dir, f.baseline.keys());
        f.failed = None;
        f.merge = None;
        self.external = None;
        self.unsaved = true; // this tab and the disk differ
    }

    /// The comparison the user is working through, of a project folder or of a single file.
    fn merge_mut(&mut self) -> Option<&mut Merge> {
        match (&mut self.folder, &mut self.file) {
            (Some(f), _) => f.merge.as_mut(),
            (None, f) => f.as_mut()?.merge.as_mut(),
        }
    }

    /// "Review changes…": compare this tab's version of every file with the disk, change by change (`Folder::merge`).
    /// A single file is compared as the parts a project folder would hold.
    pub fn open_merge(&mut self, now: f64) {
        if self.folder.is_none() {
            return self.open_file_merge(now);
        }
        if let Some(f) = self.folder.as_mut() {
            f.follow_names();
            self.project_path = Some(f.manifest());
        }
        let Some((dir, baseline, names)) = self.folder.as_ref().map(|f| (f.dir.clone(), f.baseline.clone(), f.names)) else { return };
        let mine = match projectdir::to_files_as(&self.graph, &self.workflow_name, &self.workspace, names) {
            // the schema is only ever written, never compared (as in the baseline)
            Ok(files) => files.into_iter().filter(|(k, _)| k != names.schema).collect::<Files>(),
            Err(e) => return self.show_toast(format!("Couldn't compare: {e}"), now),
        };
        match projectdir::read_dir(&dir) {
            Ok(o) => {
                if let Some(f) = self.folder.as_mut() {
                    f.merge = Some(Merge::new(&baseline, &mine, &o.files));
                }
            }
            Err(e) => self.show_toast(format!("Couldn't read {}: {e}", dir_name(&dir)), now),
        }
    }

    /// "Apply": the files with every change taken from the side the user chose become the open workflow. They are not
    /// written: the tab shows as having unsaved changes whenever the result differs from the disk, and Save writes it.
    pub fn apply_merge(&mut self, now: f64) {
        if self.folder.is_none() {
            return self.apply_file_merge(now);
        }
        let Some((dir, m)) = self.folder.as_ref().and_then(|f| f.merge.clone().map(|m| (f.dir.clone(), m))) else { return };
        let Some(result) = m.result() else { return };
        let disk = match projectdir::read_dir(&dir) {
            Ok(o) => o,
            Err(e) => return self.show_toast(format!("Couldn't read {}: {e}", dir_name(&dir)), now),
        };
        if disk.files != m.theirs {
            self.open_merge(now);
            return self.show_toast("The files changed on disk again while you were choosing: the comparison is up to date, check it once more", now);
        }
        let merged = match projectdir::from_files(&mut |p| Ok(result.get(p).cloned())) {
            Ok(mut o) => {
                o.loaded.graph.base_dir = Some(dir.clone());
                o
            }
            Err(e) => {
                if let Some(m) = self.folder.as_mut().and_then(|f| f.merge.as_mut()) {
                    m.error = Some(format!("The combined files do not load: {e}. Choose differently."));
                }
                return;
            }
        };
        let (mine_n, theirs_n) = m.taken();
        let unsaved = merged.files != disk.files;
        let Some(f) = self.folder.as_mut() else { return };
        f.owned.extend(projectdir::owned_of(&disk).into_iter().chain(projectdir::owned_of(&merged)));
        f.stamp = stamp_of(&f.dir, disk.files.keys());
        f.baseline = disk.files;
        f.failed = None;
        f.merge = None;
        self.merged(merged.loaded, unsaved, (mine_n, theirs_n), "the files", now);
    }

    fn open_file_merge(&mut self, now: f64) {
        let Some(f) = self.file.as_ref() else { return };
        let compared = f.seen.as_deref().map_err(String::clone).and_then(|seen| {
            let (base, disk) = (f.parse(seen)?, f.load()?.0);
            let parts = |l: &Loaded| projectdir::parts(&l.graph, &l.name, l.workspace.as_deref().unwrap_or(&self.workspace));
            let mine = projectdir::parts(&self.graph, &self.workflow_name, &self.workspace)?;
            Ok(Merge::new(&parts(&base)?, &mine, &parts(&disk)?))
        });
        match compared {
            Ok(m) => {
                if let Some(f) = self.file.as_mut() {
                    f.merge = Some(m);
                }
            }
            Err(e) => self.show_toast(format!("Couldn't compare: {e}"), now),
        }
    }

    fn apply_file_merge(&mut self, now: f64) {
        let Some(f) = self.file.as_ref() else { return };
        let Some(m) = f.merge.as_ref() else { return };
        let Some(result) = m.result() else { return };
        let read = f.load().and_then(|(disk, text)| {
            let theirs = projectdir::parts(&disk.graph, &disk.name, disk.workspace.as_deref().unwrap_or(&self.workspace))?;
            Ok((disk, text, theirs))
        });
        let (disk, text, theirs) = match read {
            Ok(r) => r,
            Err(e) => return self.show_toast(format!("Couldn't read {}: {e}", f.name()), now),
        };
        if theirs != m.theirs {
            self.open_merge(now);
            return self.show_toast("The file changed on disk again while you were choosing: the comparison is up to date, check it once more", now);
        }
        let (taken, unsaved) = (m.taken(), result != theirs);
        let mut merged = match projectdir::from_files(&mut |p| Ok(result.get(p).cloned())) {
            Ok(o) => o.loaded,
            Err(e) => {
                if let Some(m) = self.merge_mut() {
                    m.error = Some(format!("The combined changes do not load: {e}. Choose differently."));
                }
                return;
            }
        };
        merged.graph.base_dir = f.path.parent().map(Path::to_path_buf);
        // what was compared against loaded then, so it loads now
        if let Some(base) = f.seen.as_ref().ok().and_then(|seen| f.parse(seen).ok()) {
            restore_ids(&mut merged.graph, &base.graph, &self.graph, &disk.graph);
        }
        if let Some(f) = self.file.as_mut() {
            f.stamp = file_stamp(&f.path);
            f.seen = Ok(text);
            f.merge = None;
        }
        self.merged(merged, unsaved, taken, "the file", now);
    }

    /// Make the result of a comparison the open workflow. `disk` is what Save would write over.
    fn merged(&mut self, loaded: Loaded, unsaved: bool, (mine_n, theirs_n): (usize, usize), disk: &str, now: f64) {
        self.take_loaded(loaded);
        self.external = None;
        if unsaved {
            self.mark_dirty(now);
        } else {
            self.unsaved = false;
            self.last_edit = None;
        }
        let msg = match (mine_n, theirs_n, unsaved) {
            (_, 0, _) => format!("Kept your version of everything: Save writes it over {disk} on disk"),
            (0, n, false) => format!("Took {n} change{} from disk", if n == 1 { "" } else { "s" }),
            (a, b, _) => format!("Combined {a} of your changes with {b} from disk: Save writes the result"),
        };
        self.show_toast(msg, now);
    }

    /// Close the comparison and go back to the question.
    pub fn close_merge(&mut self) {
        if let Some(f) = self.folder.as_mut() {
            f.merge = None;
        }
        if let Some(f) = self.file.as_mut() {
            f.merge = None;
        }
    }

    // ---- UI ------------------------------------------------------------------------------------------

    /// Open every folder / manifest dropped on the window or named on the command line the same way.
    pub fn is_project_path(p: &Path) -> bool {
        (p.is_dir() && projectdir::is_project(p)) || brand::is_manifest(p)
    }

    pub fn toggle_menu(&mut self, kind: Menu, anchor: Rect) {
        self.menu_pick = None;
        self.menu = if self.menu.is_some_and(|(k, _)| k == kind) { None } else { Some((kind, anchor)) };
    }

    /// The workflows the Open menu lists, in its order: `Act::OpenRecent(n)` is the n-th of them. A path that is gone
    /// (forgotten on the Tool library page, moved or deleted) is skipped rather than offered.
    fn recent_paths(&self) -> impl Iterator<Item = &String> {
        self.config.projects.iter().filter(|p| Path::new(p).exists()).take(RECENT_OPEN)
    }

    fn menu_items(&self, kind: Menu) -> Vec<(String, bool, Act)> {
        match kind {
            Menu::Open => {
                let mut v = vec![
                    ("File…  (.py or .json)".to_string(), true, Act::OpenFile),
                    ("Folder…  (Graphelier project)".to_string(), true, Act::OpenFolder),
                ];
                // The workflows opened here before, most recent first.
                for (n, p) in self.recent_paths().enumerate() {
                    v.push((recent_label(Path::new(p)), true, Act::OpenRecent(n)));
                }
                v
            }
            Menu::Export => {
                let imported = self.graph.provenance.is_some();
                let mut v = vec![];
                match &self.folder {
                    Some(f) => {
                        v.push((format!("{UPDATE_RUNNER} in {}/", dir_name(&f.dir)), true, Act::UpdateRunner));
                        v.push(("Save a copy as a runner project…".to_string(), true, Act::ExportRunner));
                        v.push(("Add GitHub Actions workflow".to_string(), true, Act::AddCi));
                        v.push(("Add langgraph.json (for langgraph dev)".to_string(), true, Act::AddLanggraph));
                        if f.names == &brand::RELAY {
                            v.push(("Convert to the new file names…".to_string(), true, Act::Convert));
                        }
                    }
                    None => v.push((
                        if imported { "Runner project (not for imported .py)".to_string() } else { "Runner project (folder)…".to_string() },
                        !imported,
                        Act::ExportRunner,
                    )),
                }
                v.push(("Python module (.py)".to_string(), true, Act::ExportPython));
                v
            }
        }
    }

    /// The drop-down under the Open / Export buttons.
    pub fn menu_ui(&mut self, ui: &mut Ui, now: f64) {
        let Some((kind, anchor)) = self.menu else { return };
        let items = self.menu_items(kind);
        let now_t = ui.input(|i| i.time);
        // A picked row stays lit for a moment before the menu closes and its action runs: a file dialog blocks the
        // window, so acting on the click itself would show no answer to it.
        let picked = self.menu_pick;
        let mut clicked = None;
        let width = 300.0;
        let area = egui::Area::new(Id::unique("top_menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(anchor.right() - width, anchor.bottom() + 4.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).fill(pal().panel).stroke(Stroke::new(1.0, pal().border)).corner_radius(cr(10.0)).inner_margin(6).show(ui, |ui| {
                    ui.set_width(width - 12.0);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (i, (label, enabled, act)) in items.iter().enumerate() {
                        // The recent workflows start after a thin line, so they read as their own group.
                        if matches!(act, Act::OpenRecent(0)) {
                            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), egui::Sense::hover());
                            ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, pal().border));
                            ui.add_space(3.0);
                        }
                        let path = if let Act::OpenRecent(n) = act { self.recent_paths().nth(*n) } else { None };
                        // A recent row shows what its name stands for: a folder or a file.
                        let icon = path.map_or_else(|| act.icon(), |p| recent_icon(Path::new(p)));
                        if menu_row(ui, label, icon, *enabled, picked.is_some_and(|(p, _)| p == i), path.map(String::as_str)) && picked.is_none() {
                            clicked = Some(i);
                        }
                    }
                });
            });
        if let Some(i) = clicked {
            self.menu_pick = Some((i, now_t));
        }
        let chosen = self.menu_pick.filter(|(_, at)| now_t - at >= PICK_FLASH).map(|(i, _)| i);
        if self.menu_pick.is_some() {
            ui.ctx().request_repaint();
        }
        let outside = ui.input(|i| i.pointer.any_click() && i.pointer.interact_pos().is_some_and(|p| !area.response.rect.contains(p) && !anchor.contains(p)));
        if chosen.is_some() || outside || ui.input(|i| i.key_pressed(Key::Escape)) {
            self.menu = None;
            self.menu_pick = None;
        }
        if let Some(i) = chosen {
            match items[i].2 {
                Act::OpenFile => self.pick_and_import(now),
                Act::OpenFolder => self.pick_and_open_folder(now),
                Act::OpenRecent(n) => {
                    let path = self.recent_paths().nth(n).cloned();
                    match path {
                        Some(p) => self.import_file(Path::new(&p), now),
                        None => self.show_toast("That workflow is no longer on this computer", now),
                    }
                }
                Act::ExportRunner => self.export_runner(now),
                Act::UpdateRunner => self.update_runner(now),
                Act::AddCi => self.add_ci(now),
                Act::AddLanggraph => self.add_langgraph(now),
                Act::Convert => self.ask_convert(now),
                Act::ExportPython => self.export_code(now),
            }
        }
    }

    /// The "New workflow" dialog.
    pub fn new_dialog_ui(&mut self, ui: &Ui, now: f64) {
        let Some(mut d) = self.new_dialog.take() else { return };
        #[derive(PartialEq)]
        enum Do {
            Create,
            Browse,
            Plain,
            Cancel,
        }
        let mut act = None;
        let target = d.target();
        egui::Modal::new(Id::unique("new_workflow")).show(ui.ctx(), |ui| {
            ui.set_width(480.0);
            ui.label(RichText::new("New workflow").size(16.0).strong().semi(ui));
            ui.add_space(8.0);
            let caption = ui.label("Name");
            let name = ui.add(egui::TextEdit::singleline(&mut d.name).desired_width(f32::INFINITY)).labelled_by(caption.id);
            if d.first {
                name.request_focus();
                d.first = false;
            }
            ui.add_space(6.0);
            let caption = ui.label("Create it in");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut d.location).desired_width(370.0)).labelled_by(caption.id);
                if ui.button("Browse…").clicked() {
                    act = Some(Do::Browse);
                }
            });
            ui.add_space(6.0);
            ui.checkbox(&mut d.extras.ci, "GitHub Actions workflow (validate and run offline on pull requests, a manual run with secrets)");
            if let (true, Ok(dir)) = (d.extras.ci, &target) {
                let (yml, _) = ci::workflow_path(dir, &crate::export::slug(d.name.trim()));
                ui.label(RichText::new(format!("   writes {}", yml.display())).size(11.0).color(crate::theme::pal().muted));
            }
            ui.checkbox(&mut d.extras.langgraph, "langgraph.json, to serve it with `langgraph dev`");
            ui.add_space(6.0);
            match (&target, &d.error) {
                (_, Some(e)) | (Err(e), None) => ui.label(RichText::new(e).size(11.0).color(crate::theme::pal().glyph_amber)),
                (Ok(dir), None) => ui.label(RichText::new(format!("Creates {} with the workflow and a runner for CI", dir.display())).size(11.0).color(crate::theme::pal().muted)),
            };
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                // filled, as the default: it is what Enter does
                if ui.add_enabled_ui(target.is_ok(), |ui| crate::ui_kit::button(ui, "Create project folder", true, false)).inner {
                    act = Some(Do::Create);
                }
                if crate::ui_kit::button(ui, "Choose a folder later", false, false) {
                    act = Some(Do::Plain);
                }
                if crate::ui_kit::button(ui, "Cancel", false, false) {
                    act = Some(Do::Cancel);
                }
            });
        });
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            act = Some(Do::Cancel);
        } else if act.is_none() && ui.input(|i| i.key_pressed(Key::Enter)) && target.is_ok() {
            act = Some(Do::Create);
        }
        match act {
            Some(Do::Cancel) => {}
            Some(Do::Plain) => self.new_workflow(now),
            Some(Do::Browse) => {
                if let Some(p) = rfd::FileDialog::new().set_title("Where should the workflow folder go?").set_directory(&d.location).pick_folder() {
                    d.location = p.display().to_string();
                    d.error = None;
                }
                self.new_dialog = Some(d);
            }
            Some(Do::Create) => match target.and_then(|dir| self.create_project(d.name.trim(), &dir, d.extras, now)) {
                Ok(()) => {}
                Err(e) => {
                    d.error = Some(e);
                    self.new_dialog = Some(d);
                }
            },
            None => {
                d.error = None;
                self.new_dialog = Some(d);
            }
        }
    }

    /// The dialog of `ask_convert`.
    pub fn convert_modal(&mut self, ui: &Ui, now: f64) {
        let Some(d) = &self.convert else { return };
        let (p, done) = (&d.plan, d.done);
        let (mut go, mut close) = (false, ui.input(|i| i.key_pressed(Key::Escape)));
        let screen = ui.ctx().content_rect().height();
        let small = |ui: &mut Ui, s: &str| ui.label(RichText::new(s).monospace().size(12.0));
        egui::Modal::new(Id::unique("convert_project")).show(ui.ctx(), |ui| {
            ui.set_width(540.0);
            let title = if done { format!("{} is converted", dir_name(&p.dir)) } else { format!("Convert {} to the new file names?", dir_name(&p.dir)) };
            ui.label(RichText::new(title).size(16.0).strong().semi(ui));
            ui.add_space(6.0);
            egui::ScrollArea::vertical().max_height((screen - 220.0).clamp(160.0, 480.0)).show(ui, |ui| {
                if !done {
                    ui.label("These files are replaced; your prompts, tools and other files stay as they are:");
                    ui.add_space(4.0);
                    for (old, new) in &p.renames {
                        small(ui, &format!("{old} → {new}"));
                    }
                    ui.add_space(8.0);
                }
                if !p.mentions.is_empty() {
                    ui.label(RichText::new(convert::TODO).color(crate::theme::pal().glyph_amber));
                    ui.add_space(4.0);
                    for m in &p.mentions {
                        small(ui, &m.text(&p.dir));
                    }
                    ui.add_space(8.0);
                }
                ui.label(RichText::new(convert::PARENTS).size(11.0).color(crate::theme::pal().muted));
                if !done && !p.in_git {
                    ui.add_space(4.0);
                    ui.label(RichText::new(convert::NO_GIT).color(crate::theme::pal().glyph_amber));
                }
            });
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                if done {
                    close |= ui.button("Close").clicked();
                } else {
                    go = ui.button("Convert").clicked();
                    close |= ui.button("Cancel").clicked();
                }
            });
        });
        if close {
            self.convert = None;
        } else if go {
            self.convert_now(now);
        }
    }

    /// Files changed outside Graphelier while this tab has unsaved changes (or cannot take them by itself).
    pub fn external_modal(&mut self, ui: &Ui, now: f64) {
        let Some(changed) = self.external.clone() else { return };
        if self.folder.is_none() && self.file.is_none() {
            self.external = None; // nothing to compare with
            return;
        }
        if self.merge_mut().is_some() {
            return self.merge_dialog(ui, now);
        }
        #[derive(PartialEq)]
        enum Do {
            Review,
            Reload,
            Keep,
        }
        let mut act = None;
        let single = self.folder.is_none();
        let title = self.folder.as_ref().map(|f| dir_name(&f.dir)).or_else(|| self.file.as_ref().map(WorkflowFile::name)).unwrap_or_default();
        let imported = self.graph.provenance.is_some();
        let why = match (single, self.unsaved) {
            (false, true) => "These files were edited, and this tab has changes that are not saved:",
            (false, false) => "These files were edited, and this tab still shows the version from before:",
            (true, true) => "The file was edited, and this tab has changes that are not saved.",
            (true, false) => "The file was edited, and this tab still shows the version from before.",
        };
        let reload_tip = match (single, imported) {
            (false, _) => "Take the files as they are now; the unsaved changes of this tab are lost",
            (true, false) => "Take the file as it is now; the unsaved changes of this tab are lost",
            (true, true) => "Take the file as it is now; this tab's changes and its link to the imported Python file are lost",
        };
        egui::Modal::new(Id::unique("external_edit")).show(ui.ctx(), |ui| {
            ui.set_width(440.0);
            ui.label(RichText::new(format!("{title} changed outside Graphelier")).size(16.0).strong().semi(ui));
            ui.add_space(6.0);
            ui.label(why);
            if !single {
                ui.add_space(4.0);
                for f in changed.iter().take(6) {
                    ui.label(RichText::new(f).monospace().size(12.0));
                }
                if changed.len() > 6 {
                    ui.label(format!("and {} more", changed.len() - 6));
                }
            }
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                // An imported graph cannot be written as parts to compare, and the file does not hold its Python.
                if !imported && ui.button("Review changes…").on_hover_text("See what differs, change by change, and choose which version each one keeps").clicked() {
                    act = Some(Do::Review);
                }
                if ui.button("Reload from disk").on_hover_text(reload_tip).clicked() {
                    act = Some(Do::Reload);
                }
                if ui.button("Keep my changes").on_hover_text("The next Save writes this tab's version over what is on disk").clicked() {
                    act = Some(Do::Keep);
                }
            });
        });
        match act {
            Some(Do::Review) => self.open_merge(now),
            Some(Do::Reload) => self.reload_from_disk(now),
            Some(Do::Keep) => self.keep_mine(),
            None => {}
        }
    }

    /// The comparison: every change between this tab's files and the disk, with the side to keep for each.
    fn merge_dialog(&mut self, ui: &Ui, now: f64) {
        #[derive(PartialEq)]
        enum Do {
            Apply,
            Back,
        }
        let single = self.folder.is_none();
        let Some(m) = self.merge_mut() else { return };
        let mut act = None;
        let screen = ui.ctx().content_rect().size();
        let (w, h) = ((screen.x - 80.0).clamp(480.0, 1000.0), (screen.y - 120.0).clamp(300.0, 760.0));
        egui::Modal::new(Id::unique("merge_edit")).show(ui.ctx(), |ui| {
            ui.set_width(w);
            ui.label(RichText::new("Choose what each change keeps").size(16.0).strong().semi(ui));
            ui.add_space(2.0);
            if single {
                ui.label(RichText::new("The file is shown in parts, as a project folder would hold it.").color(crate::theme::pal().muted));
            }
            let (shown, open) = (m.shown(), m.unresolved());
            let (a, b) = m.taken();
            ui.label(
                RichText::new(if shown == 0 {
                    "Both sides ended up the same.".to_string()
                } else {
                    format!("{shown} change{}: {a} from this tab, {b} from disk{}", if shown == 1 { "" } else { "s" }, if open > 0 { format!(", {open} still to choose") } else { String::new() })
                })
                .color(crate::theme::pal().muted),
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Everything from this tab").on_hover_text("Keep your version of every change").clicked() {
                    m.set_all(Side::Mine);
                }
                if ui.button("Everything from disk").on_hover_text("Take the files as they are on disk").clicked() {
                    m.set_all(Side::Theirs);
                }
            });
            ui.add_space(6.0);
            egui::ScrollArea::vertical().max_height(h - 150.0).auto_shrink([false, true]).show(ui, |ui| {
                for fm in m.files.iter_mut().filter(|f| f.shown() > 0) {
                    let (n, c, o) = (fm.shown(), fm.conflicts(), fm.unresolved());
                    let title = format!("{}   ·   {n} change{}{}", fm.path, if n == 1 { "" } else { "s" }, if o > 0 { format!(" ({o} to choose)") } else if c > 0 { " (conflicts chosen)".into() } else { String::new() });
                    egui::CollapsingHeader::new(RichText::new(title).monospace().size(12.5).strong().semi_mono(ui)).id_salt(("merge_file", &fm.path)).default_open(c > 0 || n <= 3).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui.small_button("This tab's version").clicked() {
                                fm.set_all(Side::Mine);
                            }
                            if ui.small_button("Disk's version").clicked() {
                                fm.set_all(Side::Theirs);
                            }
                        });
                        let path = fm.path.clone();
                        for (i, hk) in fm.hunks_mut().filter(|h| h.visible()).enumerate() {
                            ui.push_id((&path, i), |ui| hunk_ui(ui, hk));
                        }
                    });
                }
            });
            ui.add_space(8.0);
            if let Some(e) = &m.error {
                ui.label(RichText::new(e).color(crate::theme::pal().danger));
                ui.add_space(4.0);
            }
            ui.horizontal(|ui| {
                let open = m.unresolved();
                let apply = ui.add_enabled(open == 0, egui::Button::new("Apply"));
                if apply.on_hover_text("Make the result the open workflow. Nothing is written until you Save.").on_disabled_hover_text("Choose a side for every change marked “conflict” first").clicked() {
                    act = Some(Do::Apply);
                }
                if ui.button("Back").clicked() {
                    act = Some(Do::Back);
                }
                if open > 0 {
                    ui.label(RichText::new(format!("{open} conflict{} still to choose", if open == 1 { "" } else { "s" })).color(crate::theme::pal().danger));
                }
            });
        });
        match act {
            Some(Do::Apply) => self.apply_merge(now),
            Some(Do::Back) => self.close_merge(),
            None => {}
        }
    }
}

/// One change: where it is, what it is, and the two versions side by side with a button to keep each.
fn hunk_ui(ui: &mut Ui, hk: &mut crate::merge::Hunk) {
    use crate::theme::pal;
    let (tag, tint) = match hk.kind {
        ChangeKind::Conflict => ("conflict: both changed it", pal().danger),
        ChangeKind::OnlyMine => ("changed in this tab", pal().glyph_green),
        ChangeKind::OnlyTheirs => ("changed on disk", pal().glyph_blue),
        ChangeKind::Same => ("", pal().muted),
    };
    egui::Frame::new().fill(pal().primary_hint).corner_radius(6.0).inner_margin(8.0).show(ui, |ui| {
        ui.horizontal(|ui| {
            let was: String = hk.base.iter().take(12).map(|l| l.trim_end_matches(['\n', '\r'])).collect::<Vec<_>>().join("\n");
            let was = if hk.base.is_empty() { "Before: nothing (these lines are new)".to_string() } else { format!("Before either side changed it:\n{was}{}", if hk.base.len() > 12 { "\n…" } else { "" }) };
            ui.label(RichText::new(tag).color(tint).strong().semi(ui).size(12.0)).on_hover_text(was);
            ui.label(RichText::new(format!("line {}", hk.line)).color(pal().muted).size(12.0));
        });
        ui.add_space(4.0);
        let half = (ui.available_width() - 12.0) / 2.0;
        ui.horizontal_top(|ui| {
            for (side, name, ink) in [(Side::Mine, "This tab", pal().glyph_green), (Side::Theirs, "On disk", pal().glyph_blue)] {
                ui.vertical(|ui| {
                    ui.set_width(half);
                    let on = hk.choice == Some(side);
                    let label = RichText::new(if on { format!("● {name}: kept") } else { format!("○ Keep {}", name.to_lowercase()) }).color(if on { pal().primary } else { pal().glyph_amber }).strong().semi(ui).size(12.0);
                    if ui.selectable_label(on, label).clicked() {
                        hk.choice = Some(side);
                    }
                    let lines = hk.lines(side);
                    egui::Frame::new().fill(ui.visuals().extreme_bg_color).corner_radius(4.0).inner_margin(6.0).stroke(egui::Stroke::new(if on { 1.5 } else { 0.0 }, ink)).show(ui, |ui| {
                        ui.set_width(half - 14.0);
                        if lines.is_empty() {
                            ui.label(RichText::new("(nothing: these lines are removed)").italics().color(pal().muted).size(12.0));
                        }
                        for l in lines.iter().take(24) {
                            ui.add(egui::Label::new(RichText::new(l.trim_end_matches(['\n', '\r'])).monospace().size(12.0)).wrap());
                        }
                        if lines.len() > 24 {
                            ui.label(RichText::new(format!("… and {} more lines", lines.len() - 24)).color(pal().muted).size(12.0));
                        }
                    });
                });
            }
        });
    });
    ui.add_space(4.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Kind;

    /// A project folder with the old names, open in a tab.
    fn old_project(tag: &str) -> (App, PathBuf) {
        let (app, dir, _) = project(tag);
        drop(app);
        let files = projectdir::to_files_as(&projectdir::read_dir(&dir).unwrap().loaded.graph, "Flow", "", &brand::RELAY).unwrap();
        for f in [brand::WRITE.manifest, brand::WRITE.layout, brand::WRITE.schema, brand::WRITE.runner] {
            std::fs::remove_file(dir.join(f)).unwrap();
        }
        projectdir::write_dir(&dir, &files, &BTreeSet::new()).unwrap();
        std::fs::write(dir.join(brand::RELAY.runner), "RUNTIME_VERSION = 54\n").unwrap();
        let mut app = App::new();
        app.open_folder(&dir, 0.0);
        assert_eq!(app.folder.as_ref().unwrap().names, &brand::RELAY);
        (app, dir)
    }

    #[test]
    fn an_old_project_is_converted_from_the_export_menu_and_stays_open() {
        let (mut app, dir) = old_project("convert");
        let offered = |app: &App| app.menu_items(Menu::Export).iter().any(|(_, _, a)| *a == Act::Convert);
        assert!(offered(&app));
        // refused with unsaved changes
        app.mark_dirty(1.0);
        app.ask_convert(1.0);
        assert!(app.convert.is_none() && toast(&app).contains("Save this workflow"), "{}", toast(&app));
        app.save_to_folder(false, 2.0);
        app.ask_convert(3.0);
        assert!(app.convert.is_some() && dir.join("relay.workflow.json").is_file(), "it asks first");
        app.convert_now(4.0);
        assert!(app.convert.as_ref().is_none_or(|d| d.done) && !dir.join("relay.workflow.json").exists() && dir.join("runner/graphelier_run.py").is_file());
        assert_eq!(app.project_path, Some(dir.join("graphelier.workflow.json")));
        assert!(!app.unsaved && app.external.is_none() && !offered(&app));
        // the next Save goes on with the new names
        app.graph.settings.version = "2".into();
        app.mark_dirty(5.0);
        app.save_to_folder(false, 6.0);
        assert!(!app.unsaved && !dir.join("relay.workflow.json").exists() && !dir.join("relay.workflow.schema.json").exists(), "{}", toast(&app));
        assert!(std::fs::read_to_string(dir.join("graphelier.workflow.json")).unwrap().contains("\"version\": \"2\""));
    }

    /// The same while the tab still asks about an edit: the comparison has that edit only, under the new names.
    #[test]
    fn a_conversion_while_an_outside_edit_waits_leaves_only_the_edit_to_compare() {
        let (mut app, dir) = old_project("convert-waiting");
        let prompt = app.folder.as_ref().unwrap().baseline.keys().find(|k| k.starts_with("prompts/")).cloned().unwrap();
        app.graph.settings.version = "3".into();
        app.mark_dirty(1.0);
        std::fs::write(dir.join(&prompt), "Edited elsewhere,\nin two lines.\n").unwrap();
        app.watch_folder(5.0, true);
        assert!(app.external.is_some());
        convert::apply(&convert::plan(&dir).unwrap().unwrap()).unwrap();
        app.open_merge(6.0);
        let shown: Vec<String> = app.folder.as_ref().unwrap().merge.as_ref().unwrap().files.iter().filter(|f| f.shown() > 0).map(|f| f.path.clone()).collect();
        assert_eq!(shown, ["graphelier.workflow.json".to_string(), prompt]);
        app.apply_merge(7.0);
        app.save_to_folder(false, 8.0);
        assert!(!app.unsaved && !dir.join("relay.workflow.json").exists(), "{}", toast(&app));
        let g = projectdir::read_dir(&dir).unwrap().loaded.graph;
        assert_eq!(g.settings.version, "3");
        assert!(g.nodes.iter().any(|n| n.cfg.system_prompt.contains("Edited elsewhere")));
    }

    /// `graphlr --convert-project` in a terminal while the project is open, with unsaved changes in the tab.
    #[test]
    fn a_folder_converted_by_the_command_is_followed_and_loses_nothing() {
        let (mut app, dir) = old_project("convert-outside");
        app.graph.settings.version = "3".into();
        app.mark_dirty(1.0);
        convert::apply(&convert::plan(&dir).unwrap().unwrap()).unwrap();
        app.watch_folder(5.0, false);
        assert!(app.unsaved && app.external.is_none(), "new names are no edit: {:?}", app.external);
        assert_eq!(app.graph.settings.version, "3");
        app.open_folder(&dir, 6.0);
        assert_eq!(app.doc_count(), 1, "the same project, not a second tab");
        app.save_to_folder(false, 7.0);
        assert!(!app.unsaved && !dir.join("relay.workflow.json").exists(), "{}", toast(&app));
        assert_eq!(projectdir::read_dir(&dir).unwrap().loaded.graph.settings.version, "3");
    }

    fn scratch(tag: &str) -> PathBuf {
        let p = crate::safefs::test_dir().join(format!("folder-{tag}-{}", SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos())));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    /// An app with a project folder holding one agent whose system prompt lives in its own file.
    fn project(tag: &str) -> (App, PathBuf, String) {
        let root = scratch(tag);
        let dir = root.join("flow");
        let mut app = App::new();
        app.create_project("Flow", &dir, Extras::default(), 0.0).unwrap();
        let id = app.graph.add_node(Kind::Agent, egui::pos2(300.0, 200.0));
        app.graph.node_mut(id).unwrap().cfg.system_prompt = "You are careful.\nAnswer briefly.".into();
        app.mark_dirty(1.0);
        app.save_to_folder(false, 2.0);
        assert!(!app.unsaved);
        let prompt = app.folder.as_ref().unwrap().baseline.keys().find(|k| k.starts_with("prompts/") && k.ends_with(".system.md")).cloned().expect("a prompt file");
        (app, dir, prompt)
    }

    fn agent_prompt(app: &App) -> String {
        app.graph.nodes.iter().find(|n| n.kind == Kind::Agent).unwrap().cfg.system_prompt.clone()
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_github_folder_does_not_take_the_ci_file_out_of_the_repository() {
        let base = crate::safefs::test_dir().join("cilink");
        let _ = std::fs::remove_dir_all(&base);
        let (repo, out) = (base.join("repo"), base.join("out"));
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        std::os::unix::fs::symlink(&out, repo.join(".github")).unwrap();
        assert!(super::write_ci(&repo, &crate::model::Graph::default(), "x", brand::WRITE).is_err());
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn creating_a_project_writes_the_folder_with_its_runner_and_binds_the_tab() {
        let root = scratch("create");
        let dir = root.join("flow");
        let mut app = App::new();
        app.create_project("Flow", &dir, Extras::default(), 0.0).unwrap();
        for f in [projectdir::MANIFEST, projectdir::LAYOUT, runtime::RUNNER_FILE, runtime::REQUIREMENTS_FILE] {
            assert!(dir.join(f).is_file(), "{f}");
        }
        assert_eq!((app.workflow_name.as_str(), app.project_path.as_deref(), app.unsaved), ("Flow", Some(dir.join(projectdir::MANIFEST).as_path()), false));
        assert!(app.folder.as_ref().is_some_and(|f| f.dir == dir));
        // the same place again is refused, and nothing is overwritten
        let again = app.create_project("Flow", &dir, Extras::default(), 1.0).unwrap_err();
        assert!(again.contains("already holds a Graphelier project"), "{again}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_new_project_comes_with_readme_example_and_gitignore_that_later_saves_leave_alone() {
        let (mut app, dir, _) = project("scaffold");
        for f in ["README.md", ".env.example", ".gitignore"] {
            assert!(dir.join(f).is_file(), "{f}");
        }
        assert!(!dir.join(".github").exists() && !dir.join("langgraph.json").exists(), "extras are opt-in");
        std::fs::write(dir.join("README.md"), "mine\n").unwrap();
        app.mark_dirty(5.0);
        app.update_runner(6.0);
        assert_eq!(std::fs::read_to_string(dir.join("README.md")).unwrap(), "mine\n", "never overwritten");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn the_workflow_and_langgraph_files_are_written_once_and_a_real_graph_builds_from_them() {
        let root = scratch("extras");
        let dir = root.join("flow");
        std::fs::create_dir_all(root.join(".git")).unwrap();
        let mut app = App::new();
        app.create_project("Flow", &dir, Extras { ci: true, langgraph: true }, 0.0).unwrap();
        let yml = root.canonicalize().unwrap().join(".github/workflows/flow.yml");
        let text = std::fs::read_to_string(&yml).unwrap();
        assert!(text.contains("working-directory: \"flow\"") && text.contains("graphelier.workflow.json --mock"), "{text}");
        assert!(dir.join("langgraph.json").is_file() && dir.join("runner/graph.py").is_file() && dir.join(".dockerignore").is_file());
        // asking again keeps what is there
        std::fs::write(&yml, "# edited\n").unwrap();
        app.add_ci(1.0);
        assert_eq!(std::fs::read_to_string(&yml).unwrap(), "# edited\n");
        assert!(app.toast.as_ref().is_some_and(|(m, _, _)| m.contains("already exists")), "{:?}", app.toast);
        // the entry point of langgraph.json builds the graph of the definition (when LangGraph is installed)
        let has = std::process::Command::new("python3").args(["-c", "import langgraph, langchain"]).output().is_ok_and(|o| o.status.success());
        if has {
            // a blank workflow has no edge yet: connect Start to End and save, as a user would
            let (a, b) = (app.graph.nodes[0].id, app.graph.nodes[1].id);
            app.graph.edges.push(crate::model::Edge { from: a, port: 0, to: b, to_port: 0, kind: crate::model::EdgeKind::Static });
            app.mark_dirty(2.0);
            app.save_to_folder(false, 3.0);
            let o = std::process::Command::new("python3").arg("-c").arg("import runpy; g = runpy.run_path('runner/graph.py')['graph']; print(sorted(g.get_graph().nodes))").current_dir(&dir).output().unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            assert!(String::from_utf8_lossy(&o.stdout).contains("__start__"), "{}", String::from_utf8_lossy(&o.stdout));
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_saved_project_opens_again_with_the_same_graph() {
        let (app, dir, _) = project("reopen");
        let mut other = App::new();
        other.open_folder(&dir, 3.0);
        assert!(other.folder.is_some() && other.open_error.is_none());
        assert_eq!(other.workflow_name, "Flow");
        assert_eq!(agent_prompt(&other), "You are careful.\nAnswer briefly.");
        assert_eq!(other.graph.nodes.len(), app.graph.nodes.len());
        // opening it a second time switches to the open tab; the manifest and the folder name the same project
        other.open_folder(&dir.join(projectdir::MANIFEST), 4.0);
        assert_eq!(other.doc_count(), 1);
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn deleting_a_node_removes_its_prompt_file_and_nothing_else() {
        let (mut app, dir, prompt) = project("remove");
        std::fs::write(dir.join("my-notes.txt"), "mine").unwrap();
        let id = app.graph.nodes.iter().find(|n| n.kind == Kind::Agent).unwrap().id;
        app.graph.remove_node(id);
        app.mark_dirty(3.0);
        app.save_to_folder(false, 4.0);
        assert!(!dir.join(&prompt).exists());
        assert!(dir.join("my-notes.txt").is_file(), "files Graphelier did not write stay");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn an_edit_outside_the_app_is_loaded_when_the_tab_has_no_unsaved_changes() {
        let (mut app, dir, prompt) = project("reload");
        app.sel = crate::app::Sel::Node(app.graph.nodes.iter().find(|n| n.kind == Kind::Agent).unwrap().id);
        std::fs::write(dir.join(&prompt), "Reply in French, with a short summary.\n").unwrap();
        app.watch_folder(10.0, true);
        assert_eq!(agent_prompt(&app), "Reply in French, with a short summary.");
        assert!(!app.unsaved && app.external.is_none());
        assert!(matches!(app.sel, crate::app::Sel::Node(_)), "the selection stays");
        assert!(app.toast.as_ref().is_some_and(|(m, _, _)| m.contains("Reloaded") && m.contains(&prompt)), "{:?}", app.toast);
        // looking again changes nothing
        app.toast = None;
        app.watch_folder(12.0, true);
        assert!(app.toast.is_none());
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn a_save_that_fails_leaves_the_workflow_where_it_was() {
        let root = crate::safefs::test_dir().join("failed-save");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a-file"), "in the way").unwrap();
        let mut app = App::new();
        app.graph.base_dir = Some(root.join("home"));
        assert!(!app.write_folder(&root.join("a-file/project"), false, 1.0));
        assert_eq!(app.graph.base_dir, Some(root.join("home")));
        assert!(app.write_folder(&root.join("project"), false, 2.0), "{:?}", app.toast.as_ref().map(|t| t.0.clone()));
        assert_eq!(app.graph.base_dir, Some(root.join("project")));
    }

    #[test]
    fn an_outside_edit_meets_unsaved_changes_in_a_question_that_can_go_either_way() {
        let (mut app, dir, prompt) = project("conflict");
        let id = app.graph.nodes.iter().find(|n| n.kind == Kind::Agent).unwrap().id;
        app.graph.node_mut(id).unwrap().cfg.system_prompt = "Mine, edited in Graphelier.\nSecond line.".into();
        app.mark_dirty(3.0);
        std::fs::write(dir.join(&prompt), "Theirs, edited in an editor.\n").unwrap();
        app.watch_folder(10.0, true);
        assert_eq!(app.external.as_deref(), Some(&[prompt.clone()][..]));
        assert_eq!(agent_prompt(&app), "Mine, edited in Graphelier.\nSecond line.", "nothing is replaced before the user chooses");
        // saving is refused while the question is open, and the file keeps their text
        assert!(!app.write_folder(&dir, false, 11.0));
        assert_eq!(std::fs::read_to_string(dir.join(&prompt)).unwrap(), "Theirs, edited in an editor.\n");

        // "Keep my changes": no more questions, and the next Save writes mine
        let mut keep = app;
        keep.keep_mine();
        keep.watch_folder(12.0, true);
        assert!(keep.external.is_none());
        keep.save_to_folder(false, 13.0);
        assert_eq!(std::fs::read_to_string(dir.join(&prompt)).unwrap(), "Mine, edited in Graphelier.\nSecond line.\n");

        // "Reload from disk": theirs replaces mine
        std::fs::write(dir.join(&prompt), "Theirs again, a little longer.\n").unwrap();
        keep.mark_dirty(14.0);
        keep.watch_folder(15.0, true);
        assert!(keep.external.is_some());
        keep.reload_from_disk(16.0);
        assert_eq!(agent_prompt(&keep), "Theirs again, a little longer.");
        assert!(keep.external.is_none() && !keep.unsaved);
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// Edit the manifest on disk: the recursion limit is one line of it.
    fn set_limit_on_disk(dir: &Path, to: u32) {
        let path = dir.join(projectdir::MANIFEST);
        let text = std::fs::read_to_string(&path).unwrap();
        let edited = text.replace("\"recursion_limit\": 25", &format!("\"recursion_limit\": {to}"));
        assert_ne!(text, edited, "the manifest has a recursion limit line");
        std::fs::write(&path, edited).unwrap();
    }

    #[test]
    fn edits_in_different_places_are_combined_and_saved_together() {
        let (mut app, dir, prompt) = project("combine");
        let id = app.graph.nodes.iter().find(|n| n.kind == Kind::Agent).unwrap().id;
        app.graph.node_mut(id).unwrap().cfg.system_prompt = "Mine, edited in Graphelier.\nSecond line.".into();
        app.mark_dirty(3.0);
        set_limit_on_disk(&dir, 40);
        app.watch_folder(10.0, true);
        assert!(app.external.is_some());

        app.open_merge(11.0);
        let m = app.folder.as_ref().unwrap().merge.as_ref().expect("the comparison opens");
        assert_eq!(m.unresolved(), 0, "different places: nothing to choose");
        let paths: Vec<&str> = m.files.iter().map(|f| f.path.as_str()).collect();
        assert!(paths.contains(&prompt.as_str()) && paths.contains(&projectdir::MANIFEST), "{paths:?}");
        assert_eq!(m.taken(), (1, 1), "the prompt from this tab, the limit from disk");

        app.apply_merge(12.0);
        assert_eq!(agent_prompt(&app), "Mine, edited in Graphelier.\nSecond line.");
        assert_eq!(app.graph.settings.recursion_limit, 40);
        assert!(app.unsaved && app.external.is_none() && app.folder.as_ref().unwrap().merge.is_none());
        assert!(app.toast.as_ref().is_some_and(|(m, _, _)| m.contains("Combined 1") && m.contains("1 from disk")), "{:?}", app.toast);
        app.watch_folder(13.0, true);
        assert!(app.external.is_none(), "the disk is the baseline now: no second question");

        app.save_to_folder(false, 14.0);
        assert_eq!(std::fs::read_to_string(dir.join(&prompt)).unwrap(), "Mine, edited in Graphelier.\nSecond line.\n");
        assert!(std::fs::read_to_string(dir.join(projectdir::MANIFEST)).unwrap().contains("\"recursion_limit\": 40"));
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn a_conflict_waits_for_a_choice_and_either_side_can_win() {
        let (mut app, dir, prompt) = project("pick");
        let id = app.graph.nodes.iter().find(|n| n.kind == Kind::Agent).unwrap().id;
        app.graph.node_mut(id).unwrap().cfg.system_prompt = "Mine.\nTwo.".into();
        app.mark_dirty(3.0);
        std::fs::write(dir.join(&prompt), "Theirs.\nTwo.\n").unwrap();
        app.watch_folder(10.0, true);
        app.open_merge(11.0);
        let m = app.folder.as_ref().unwrap().merge.as_ref().unwrap();
        assert_eq!((m.unresolved(), m.files.len()), (1, 1));
        assert_eq!(m.files[0].path, prompt);

        // Apply does nothing while the conflict has no choice
        app.apply_merge(12.0);
        assert!(app.folder.as_ref().unwrap().merge.is_some() && app.external.is_some());
        assert_eq!(agent_prompt(&app), "Mine.\nTwo.");

        // the disk's side: the tab matches the disk, so there is nothing to save
        let mut theirs = app;
        theirs.folder.as_mut().unwrap().merge.as_mut().unwrap().set_all(Side::Theirs);
        theirs.apply_merge(13.0);
        assert_eq!(agent_prompt(&theirs), "Theirs.\nTwo.");
        assert!(!theirs.unsaved && theirs.external.is_none());

        // this tab's side: Save writes it over the disk
        let (mut app, dir2, prompt2) = project("pick-mine");
        let id = app.graph.nodes.iter().find(|n| n.kind == Kind::Agent).unwrap().id;
        app.graph.node_mut(id).unwrap().cfg.system_prompt = "Mine.\nTwo.".into();
        app.mark_dirty(3.0);
        std::fs::write(dir2.join(&prompt2), "Theirs.\nTwo.\n").unwrap();
        app.watch_folder(10.0, true);
        app.open_merge(11.0);
        app.folder.as_mut().unwrap().merge.as_mut().unwrap().set_all(Side::Mine);
        app.apply_merge(12.0);
        assert!(app.unsaved);
        app.save_to_folder(false, 13.0);
        assert_eq!(std::fs::read_to_string(dir2.join(&prompt2)).unwrap(), "Mine.\nTwo.\n");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
        let _ = std::fs::remove_dir_all(dir2.parent().unwrap());
    }

    #[test]
    fn a_file_that_changes_again_during_the_review_refreshes_the_comparison() {
        let (mut app, dir, prompt) = project("again");
        let id = app.graph.nodes.iter().find(|n| n.kind == Kind::Agent).unwrap().id;
        app.graph.node_mut(id).unwrap().cfg.system_prompt = "Mine.\nTwo.".into();
        app.mark_dirty(3.0);
        std::fs::write(dir.join(&prompt), "Theirs.\nTwo.\n").unwrap();
        app.watch_folder(10.0, true);
        app.open_merge(11.0);
        app.folder.as_mut().unwrap().merge.as_mut().unwrap().set_all(Side::Theirs);
        std::fs::write(dir.join(&prompt), "Theirs, once more.\nTwo.\n").unwrap();
        app.apply_merge(12.0);
        assert_eq!(agent_prompt(&app), "Mine.\nTwo.", "nothing was applied");
        let m = app.folder.as_ref().unwrap().merge.as_ref().expect("a fresh comparison");
        assert_eq!(m.unresolved(), 1, "choices start over");
        assert!(m.theirs[&prompt].starts_with("Theirs, once more."));
        assert!(app.toast.as_ref().is_some_and(|(m, _, _)| m.contains("changed on disk again")), "{:?}", app.toast);
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn a_combination_that_does_not_load_is_refused_with_the_reason() {
        let (mut app, dir, _) = project("broken-merge");
        app.graph.settings.recursion_limit = 31;
        app.mark_dirty(3.0);
        set_limit_on_disk(&dir, 40);
        app.watch_folder(10.0, true);
        app.open_merge(11.0);
        // a conflict on the manifest: choose the disk's side, then break that side's text behind the dialog's back
        let m = app.folder.as_mut().unwrap().merge.as_mut().unwrap();
        m.files.iter_mut().find(|f| f.path == projectdir::MANIFEST).unwrap().set_all(Side::Theirs);
        for h in m.files.iter_mut().find(|f| f.path == projectdir::MANIFEST).unwrap().hunks_mut() {
            h.theirs = vec!["not json\n".into()];
        }
        m.theirs.insert(projectdir::MANIFEST.into(), std::fs::read_to_string(dir.join(projectdir::MANIFEST)).unwrap());
        app.apply_merge(12.0);
        let m = app.folder.as_ref().unwrap().merge.as_ref().expect("the dialog stays");
        assert!(m.error.as_deref().is_some_and(|e| e.contains("do not load")), "{:?}", m.error);
        assert_eq!(app.graph.settings.recursion_limit, 31, "the open workflow is untouched");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn a_half_finished_edit_is_reported_once_and_the_open_version_stays() {
        let (mut app, dir, _) = project("broken");
        let manifest = dir.join(projectdir::MANIFEST);
        let good = std::fs::read_to_string(&manifest).unwrap();
        std::fs::write(&manifest, "{ \"format\": \"relay-project\", ").unwrap();
        app.watch_folder(10.0, true);
        assert!(app.toast.as_ref().is_some_and(|(m, _, _)| m.contains("Keeping the open version")), "{:?}", app.toast);
        assert_eq!(agent_prompt(&app), "You are careful.\nAnswer briefly.");
        app.toast = None;
        app.watch_folder(12.0, true);
        assert!(app.toast.is_none(), "reported once");
        // fixing the file loads it (the same text with a changed prompt)
        std::fs::write(&manifest, good).unwrap();
        std::fs::write(dir.join(app.folder.as_ref().unwrap().baseline.keys().find(|k| k.starts_with("prompts/")).unwrap()), "Fixed.\n").unwrap();
        app.watch_folder(14.0, true);
        assert_eq!(agent_prompt(&app), "Fixed.");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// An app with a workflow opened from a single `flow.relay.json` that holds one agent.
    fn single_file(tag: &str) -> (App, PathBuf) {
        let path = scratch(tag).join("flow.relay.json");
        let mut g = crate::docs::blank_graph();
        let id = g.add_node(Kind::Agent, egui::pos2(300.0, 200.0));
        g.node_mut(id).unwrap().cfg.system_prompt = "You are careful.".into();
        std::fs::write(&path, crate::project::to_json(&g, "Flow", "Workspace")).unwrap();
        let mut app = App::new();
        app.import_file(&path, 0.0);
        assert!(app.folder.is_none() && app.file.is_some() && !app.unsaved, "{:?}", app.open_error);
        (app, path)
    }

    /// Edit the agent's prompt in the file, as another program would.
    fn set_prompt_on_disk(path: &Path, from: &str, to: &str) -> String {
        let text = std::fs::read_to_string(path).unwrap();
        let edited = text.replace(from, to);
        assert_ne!(text, edited);
        std::fs::write(path, &edited).unwrap();
        edited
    }

    fn set_prompt(app: &mut App, to: &str, now: f64) {
        app.graph.nodes.iter_mut().find(|n| n.kind == Kind::Agent).unwrap().cfg.system_prompt = to.into();
        app.mark_dirty(now);
    }

    fn toast(app: &App) -> &str {
        app.toast.as_ref().map_or("", |(m, _, _)| m.as_str())
    }

    #[test]
    fn a_single_file_edited_outside_the_app_is_loaded_when_the_tab_has_no_unsaved_changes() {
        let (mut app, path) = single_file("file-reload");
        app.sel = crate::app::Sel::Node(app.graph.nodes.iter().find(|n| n.kind == Kind::Agent).unwrap().id);
        app.watch_file(1.0, true);
        set_prompt_on_disk(&path, "You are careful.", "You are quick and brief.");
        app.watch_file(1.5, false);
        assert_eq!(agent_prompt(&app), "You are careful.", "looked at once a second");
        app.watch_file(2.5, false);
        assert_eq!(agent_prompt(&app), "You are quick and brief.");
        assert!(!app.unsaved && app.external.is_none() && toast(&app).contains("Reloaded flow.relay.json"), "{}", toast(&app));
        assert!(matches!(app.sel, crate::app::Sel::Node(_)), "the selection stays");
        assert_eq!(app.graph.base_dir.as_deref(), path.parent());
        // Graphelier's own Save is not an outside edit
        set_prompt(&mut app, "Edited in Graphelier.", 3.0);
        app.save_project(false, 4.0);
        assert!(!app.unsaved);
        app.toast = None;
        app.watch_file(5.0, true);
        assert!(app.toast.is_none() && app.external.is_none());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    /// Change the step limit in the file, as another program would.
    fn set_single_limit_on_disk(path: &Path, to: u32) {
        let text = std::fs::read_to_string(path).unwrap();
        let edited = text.replace("\"recursion_limit\": 25", &format!("\"recursion_limit\": {to}"));
        assert_ne!(text, edited);
        std::fs::write(path, edited).unwrap();
    }

    #[test]
    fn changes_of_a_single_file_are_reviewed_and_combined_with_the_ids_kept() {
        let (mut app, path) = single_file("file-merge");
        // a gap in the ids, and two nodes a folder would refuse to tell apart
        let gone = app.graph.add_node(Kind::Agent, egui::pos2(0.0, 0.0));
        app.graph.remove_node(gone);
        let second = app.graph.add_node(Kind::Agent, egui::pos2(600.0, 200.0));
        let first = app.graph.nodes.iter().find(|n| n.kind == Kind::Agent).unwrap().id;
        let ident = app.graph.node(first).unwrap().ident.clone();
        app.graph.node_mut(second).unwrap().ident = ident.clone();
        app.save_project(false, 1.0);
        let ids: Vec<_> = app.graph.nodes.iter().map(|n| n.id).collect();

        set_prompt(&mut app, "Mine, edited in Graphelier.\nSecond line.", 2.0);
        set_single_limit_on_disk(&path, 40);
        app.watch_file(10.0, true);
        assert!(app.external.is_some());
        app.open_merge(11.0);
        let m = app.file.as_ref().unwrap().merge.as_ref().unwrap_or_else(|| panic!("{}", toast(&app)));
        // a prompt of two lines is a file of its own: that file and the line that names it are this tab's
        assert_eq!((m.unresolved(), m.taken()), (0, (2, 1)), "the prompt from this tab, the limit from disk");

        app.apply_merge(12.0);
        assert_eq!(agent_prompt(&app), "Mine, edited in Graphelier.\nSecond line.");
        assert_eq!(app.graph.settings.recursion_limit, 40);
        assert_eq!(app.graph.nodes.iter().map(|n| n.id).collect::<Vec<_>>(), ids, "no node is renumbered");
        assert_eq!(app.graph.node(second).unwrap().ident, ident, "the number added for the comparison is taken off");
        assert!(app.graph.add_node(Kind::Agent, egui::pos2(0.0, 0.0)) > second.max(gone), "ids are not used again");
        assert!(app.unsaved && app.external.is_none() && app.file.as_ref().unwrap().merge.is_none());
        app.watch_file(13.0, true);
        assert!(app.external.is_none(), "the disk is what was last seen now");
        app.save_project(false, 14.0);
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(!app.unsaved && saved.contains("\"recursion_limit\": 40") && saved.contains("Mine, edited"), "{}", toast(&app));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_review_of_a_single_file_is_made_again_when_the_file_changes_meanwhile() {
        let (mut app, path) = single_file("file-merge-again");
        set_prompt(&mut app, "Mine.", 1.0);
        set_prompt_on_disk(&path, "You are careful.", "Theirs.");
        app.watch_file(10.0, true);
        app.open_merge(11.0);
        assert_eq!(app.file.as_ref().unwrap().merge.as_ref().unwrap().unresolved(), 1);
        app.file.as_mut().unwrap().merge.as_mut().unwrap().set_all(Side::Theirs);
        set_prompt_on_disk(&path, "Theirs.", "Theirs, once more.");
        app.apply_merge(12.0);
        assert_eq!(agent_prompt(&app), "Mine.", "nothing is taken yet");
        assert!(toast(&app).contains("changed on disk again"), "{}", toast(&app));
        app.file.as_mut().unwrap().merge.as_mut().unwrap().set_all(Side::Theirs);
        app.apply_merge(13.0);
        assert_eq!(agent_prompt(&app), "Theirs, once more.");
        assert!(!app.unsaved && app.external.is_none(), "the tab matches the file");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_node_added_on_disk_never_gets_an_id_this_tab_has_used() {
        let (mut app, path) = single_file("file-merge-ids");
        let mut theirs = crate::project::from_json(&std::fs::read_to_string(&path).unwrap()).unwrap().graph;
        let gone = app.graph.add_node(Kind::Model, egui::pos2(0.0, 0.0));
        app.graph.remove_node(gone);
        set_prompt(&mut app, "Mine.", 1.0);
        // the other program gives its new node the same id
        let added = theirs.add_node(Kind::Merge, egui::pos2(0.0, 400.0));
        assert_eq!(added, gone);
        std::fs::write(&path, crate::project::to_json(&theirs, "Flow", "Workspace")).unwrap();
        app.watch_file(10.0, true);
        app.open_merge(11.0);
        app.apply_merge(12.0);
        let merge = app.graph.nodes.iter().find(|n| n.kind == Kind::Merge).unwrap_or_else(|| panic!("{}", toast(&app)));
        assert!(merge.id > gone, "{}", merge.id);
        assert_eq!(agent_prompt(&app), "Mine.");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn saving_a_single_file_never_writes_over_an_edit_the_user_has_not_seen() {
        let (mut app, path) = single_file("file-conflict");
        set_prompt(&mut app, "Mine.", 1.0);
        // the same length and nobody looked yet: Save itself has to find it
        let theirs = set_prompt_on_disk(&path, "You are careful.", "You are CAREFUL.");
        app.save_project(false, 2.0);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), theirs);
        assert!(app.unsaved && app.external.is_some() && toast(&app).contains("changed outside Graphelier"), "{}", toast(&app));
        app.save_project(false, 2.5);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), theirs, "asking twice does not write either");

        // "Keep my changes": the next Save writes them
        app.keep_mine();
        app.watch_file(3.0, true);
        assert!(app.external.is_none() && app.unsaved);
        // … unless the file changes once more
        let again = set_prompt_on_disk(&path, "You are CAREFUL.", "Theirs, once more.");
        app.save_project(false, 4.0);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), again);
        assert!(app.external.is_some());
        app.keep_mine();
        app.save_project(false, 5.0);
        assert!(std::fs::read_to_string(&path).unwrap().contains("Mine.") && !app.unsaved);

        // "Reload from disk": theirs replaces mine
        set_prompt(&mut app, "Mine again.", 6.0);
        set_prompt_on_disk(&path, "Mine.", "Theirs.");
        app.watch_file(7.0, true);
        assert!(app.external.is_some());
        assert_eq!(agent_prompt(&app), "Mine again.", "nothing is replaced before the user chooses");
        app.reload_from_disk(8.0);
        assert_eq!(agent_prompt(&app), "Theirs.");
        assert!(app.external.is_none() && !app.unsaved);

        // Save in a tab without changes takes the edit instead of undoing it
        let last = set_prompt_on_disk(&path, "Theirs.", "Newest.");
        app.save_project(false, 9.0);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), last);
        assert_eq!(agent_prompt(&app), "Newest.");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_single_file_that_does_not_load_is_reported_once_and_not_written_over() {
        let (mut app, path) = single_file("file-broken");
        let good = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, "{ \"format\": ").unwrap();
        app.watch_file(1.0, true);
        assert!(toast(&app).contains("Keeping the open version"), "{}", toast(&app));
        app.toast = None;
        app.watch_file(3.0, true);
        assert!(app.toast.is_none(), "reported once");
        app.save_project(false, 4.0);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ \"format\": ");
        assert!(app.external.is_some());
        app.reload_from_disk(5.0);
        assert!(app.external.is_some() && toast(&app).contains("Couldn't read"), "still a question: {}", toast(&app));
        app.keep_mine();
        app.save_project(false, 6.0);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), good);
        // a file that is gone has nothing to lose: Save writes it again
        std::fs::remove_file(&path).unwrap();
        app.save_project(false, 7.0);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), good);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn an_imported_tab_keeps_its_source_when_its_saved_file_is_edited() {
        let root = scratch("file-imported");
        let (py, path) = (root.join("flow.py"), root.join("flow.relay.json"));
        std::fs::write(&py, include_str!("../fixtures/react_agent.py")).unwrap();
        let mut app = App::new();
        app.import_file(&py, 0.0);
        app.project_path = Some(path.clone()); // what the Save dialog would answer
        app.save_project(false, 1.0);
        assert!(app.file.is_some() && !app.unsaved);
        let edited = std::fs::read_to_string(&path).unwrap() + "\n";
        std::fs::write(&path, &edited).unwrap();
        app.watch_file(2.0, true);
        assert!(app.graph.provenance.is_some() && app.external.is_none());
        app.save_project(false, 3.0);
        assert!(app.graph.provenance.is_some() && app.external.is_some());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), edited);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn every_tab_watches_its_own_single_file() {
        let (mut app, a) = single_file("file-tab-a");
        let (_, b) = single_file("file-tab-b");
        app.import_file(&b, 1.0);
        assert_eq!((app.doc_count(), app.active), (2, 1));
        set_prompt_on_disk(&a, "You are careful.", "Edited behind.");
        app.watch_file(2.0, true);
        assert_eq!(agent_prompt(&app), "You are careful.");
        app.switch_to(0);
        app.watch_file(2.1, false);
        assert_eq!(agent_prompt(&app), "Edited behind.");
        let _ = std::fs::remove_dir_all(a.parent().unwrap());
        let _ = std::fs::remove_dir_all(b.parent().unwrap());
    }

    #[test]
    fn saving_a_folder_never_writes_over_files_that_do_not_load() {
        let (mut app, dir, prompt) = project("save-broken");
        let manifest = dir.join(projectdir::MANIFEST);
        let good = std::fs::read_to_string(&manifest).unwrap();
        std::fs::write(&manifest, "{ half").unwrap();
        // whether Save is the first to look or the watcher has reported it already, with or without unsaved changes
        assert!(!app.write_folder(&dir, false, 3.0));
        assert_eq!(app.external.take().as_deref(), Some(&[projectdir::MANIFEST.to_string()][..]));
        app.watch_folder(5.0, true);
        assert!(app.external.is_none());
        set_prompt(&mut app, "Mine.\nTwo.", 6.0);
        assert!(!app.write_folder(&dir, true, 7.0), "Update runner writes the workflow too");
        assert!(app.external.is_some() && app.unsaved && toast(&app).contains("changed outside Graphelier"), "{}", toast(&app));
        assert_eq!(std::fs::read_to_string(&manifest).unwrap(), "{ half");
        app.reload_from_disk(8.0);
        assert!(app.external.is_some() && toast(&app).contains("Couldn't read"), "still a question: {}", toast(&app));
        assert_eq!(agent_prompt(&app), "Mine.\nTwo.");

        app.keep_mine();
        assert!(app.write_folder(&dir, false, 9.0), "{}", toast(&app));
        assert_eq!(std::fs::read_to_string(&manifest).unwrap(), good);
        assert_eq!(std::fs::read_to_string(dir.join(&prompt)).unwrap(), "Mine.\nTwo.\n");

        // a file that is not text at all
        std::fs::write(dir.join(&prompt), [0xff, 0xfe, 0x00]).unwrap();
        assert!(!app.write_folder(&dir, false, 10.0));
        assert_eq!(app.external.as_deref(), Some(&[prompt.clone()][..]));
        app.keep_mine();
        assert!(app.unsaved && app.write_folder(&dir, false, 11.0));
        assert_eq!(std::fs::read_to_string(dir.join(&prompt)).unwrap(), "Mine.\nTwo.\n");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn saving_a_folder_finds_an_edit_of_the_same_size_and_time_and_ignores_harmless_changes() {
        let (mut app, dir, prompt) = project("save-same");
        let path = dir.join(&prompt);
        let before = std::fs::metadata(&path).unwrap().modified().unwrap();
        std::fs::write(&path, "You are CAREFUL.\nAnswer briefly.\n").unwrap();
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(before).unwrap();
        app.watch_folder(3.0, true);
        assert!(app.external.is_none() && agent_prompt(&app).contains("careful"), "the watcher goes by size and time");
        set_prompt(&mut app, "Mine.\nTwo.", 4.0);
        assert!(!app.write_folder(&dir, false, 5.0));
        assert!(std::fs::read_to_string(&path).unwrap().contains("CAREFUL"));
        app.keep_mine();
        assert!(app.write_folder(&dir, false, 6.0));

        // the writer leaves a file alone that differs in line endings only: once the user has seen it, no Save asks again
        std::fs::write(&path, "Mine.\r\nTwo.\r\n").unwrap();
        app.watch_folder(6.5, true);
        app.keep_mine();
        for t in [7.0, 8.0] {
            app.mark_dirty(t);
            assert!(app.write_folder(&dir, false, t), "{:?}", app.external);
            assert!(std::fs::read_to_string(&path).unwrap().contains('\r'));
        }
        // a deleted file has nothing to lose
        std::fs::remove_file(&path).unwrap();
        app.mark_dirty(9.0);
        assert!(app.write_folder(&dir, false, 9.0), "{:?} {}", app.external, toast(&app));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "Mine.\nTwo.\n");
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn updating_the_runner_replaces_the_script_and_keeps_an_edited_requirements_file() {
        let (mut app, dir, _) = project("runner");
        std::fs::write(dir.join(runtime::RUNNER_FILE), "RUNTIME_VERSION = 1  # old\n").unwrap();
        std::fs::write(dir.join(runtime::REQUIREMENTS_FILE), "langgraph==1.2.0\n").unwrap();
        assert!(runner_hint(&dir, brand::WRITE).is_some_and(|h| h.contains("version 1") && h.ends_with("Export > Save and update runner")));
        app.update_runner(20.0);
        assert_eq!(std::fs::read_to_string(dir.join(runtime::RUNNER_FILE)).unwrap(), runtime::GRAPHELIER_RUN_PY);
        let reqs = std::fs::read_to_string(dir.join(runtime::REQUIREMENTS_FILE)).unwrap();
        assert!(reqs.starts_with("langgraph==1.2.0\n") && reqs.contains("langchain-openai\n"), "{reqs}");
        assert!(app.toast.as_ref().is_some_and(|(m, _, _)| m.contains("runner updated") && m.contains("added missing packages")), "{:?}", app.toast);
        assert_eq!(runner_hint(&dir, brand::WRITE), None);
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    #[test]
    fn where_a_project_may_be_created() {
        let root = scratch("target");
        // an empty folder is used as it is; one with files gets a folder named after the workflow
        assert_eq!(choose_target(&root, "My flow").unwrap(), root);
        std::fs::write(root.join("a.txt"), "x").unwrap();
        assert_eq!(choose_target(&root, "My flow").unwrap(), root.join("my_flow"));
        std::fs::create_dir_all(root.join("my_flow")).unwrap();
        std::fs::write(root.join("my_flow/b.txt"), "x").unwrap();
        assert!(choose_target(&root, "My flow").unwrap_err().contains("not empty"));
        // hidden files do not count
        let hidden = scratch("hidden");
        std::fs::write(hidden.join(".DS_Store"), "").unwrap();
        assert_eq!(choose_target(&hidden, "x").unwrap(), hidden);
        // the dialog says why it cannot create
        let mut d = NewDialog::new(&root);
        d.name = "  ".into();
        assert!(d.target().is_err());
        d.name = "Fresh one".into();
        assert_eq!(d.target().unwrap(), root.join("fresh_one"));
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(&hidden);
    }

    #[test]
    fn the_open_menu_offers_the_recent_workflows() {
        let root = scratch("recent");
        let mut app = App::new();
        // most recent first, one path gone, and more than the menu shows
        let dirs: Vec<PathBuf> = (0..12).map(|i| root.join(format!("flow{i}"))).collect();
        for d in &dirs {
            std::fs::create_dir_all(d).unwrap();
        }
        let gone = root.join("gone");
        app.config.projects = dirs.iter().map(|d| d.display().to_string()).take(6).chain(std::iter::once(gone.display().to_string())).chain(dirs.iter().skip(6).map(|d| d.display().to_string())).collect();
        let items = app.menu_items(Menu::Open);
        assert_eq!(items[0].2, Act::OpenFile);
        assert_eq!(items[1].2, Act::OpenFolder);
        let recent: Vec<usize> = items.iter().filter_map(|(_, _, a)| if let Act::OpenRecent(n) = a { Some(*n) } else { None }).collect();
        // the missing path is skipped, the list stops at ten, and the row numbers stay in order
        assert_eq!(recent, (0..10).collect::<Vec<_>>(), "{items:?}");
        assert_eq!(items.len(), 12);
        // a row is named after the project folder; its path is not part of the row
        assert_eq!(items[2].0, "flow0");
        assert_eq!(app.recent_paths().next().map(Path::new), Some(dirs[0].as_path()));
        // clicking one opens that workflow, through the same path as File… and Folder…
        let (mut app2, dir, _) = project("recent-open");
        app2.import_file(&dir, 1.0);
        app2.folder = None;
        app2.project_path = None;
        app2.config.projects = vec![gone.display().to_string(), dir.display().to_string()];
        let items = app2.menu_items(Menu::Open);
        assert_eq!(items.len(), 3, "the gone path is not offered");
        assert_eq!(items[2].2, Act::OpenRecent(0));
        // the same row the menu resolves: the first existing entry of the list
        let path = app2.config.projects.iter().find(|p| Path::new(p).exists()).cloned().unwrap();
        app2.import_file(Path::new(&path), 2.0);
        assert_eq!(app2.folder.as_ref().unwrap().dir, dir);
        let _ = std::fs::remove_dir_all(&root);
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// A recent row is named after the project folder, so a remembered manifest reads as its folder, not the file.
    #[test]
    fn a_recent_manifest_row_shows_its_project_folder_name() {
        let (mut app, dir, _) = project("recent-manifest");
        let manifest = dir.join(projectdir::MANIFEST);
        app.config.projects = vec![manifest.display().to_string()];
        let items = app.menu_items(Menu::Open);
        assert_eq!(items.len(), 3, "the manifest is offered");
        assert_eq!(items[2].2, Act::OpenRecent(0));
        assert_eq!(items[2].0, "flow");
        // the row and the click dispatch resolve the same entry
        assert_eq!(app.recent_paths().next().map(Path::new), Some(manifest.as_path()));
        // the row reads as a folder, because that is the name it shows and what clicking it opens
        assert_eq!(recent_icon(manifest.as_path()), Icon::Folder);
        let _ = std::fs::remove_dir_all(dir.parent().unwrap());
    }

    /// A remembered single file is a row of its own: the file icon, under its own name.
    #[test]
    fn a_recent_single_file_row_shows_the_file_icon() {
        let root = scratch("recent-file");
        let single = root.join("old-flow.graphelier.json");
        std::fs::write(&single, "{}").unwrap();
        let plain = root.join("notes.txt");
        std::fs::write(&plain, "x").unwrap();
        let mut app = App::new();
        app.config.projects = vec![single.display().to_string(), plain.display().to_string()];
        let items = app.menu_items(Menu::Open);
        assert_eq!(items.len(), 4);
        assert_eq!(items[2].0, "old-flow.graphelier.json");
        assert_eq!(items[3].0, "notes.txt");
        // the row's icon follows its name: a file that is no project folder gets the file icon
        assert_eq!(recent_icon(&single), Icon::File);
        assert_eq!(recent_icon(&plain), Icon::File);
        // a project folder, for contrast
        let dir = root.join("flow");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(brand::WRITE.manifest), "{}").unwrap();
        assert_eq!(recent_icon(&dir), Icon::Folder);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The icon a recent row is drawn with: the one `recent_icon` gives the path of that very row, resolved the way
    /// `menu_ui` resolves it (`Act::OpenRecent(n)` -> the n-th path that still exists). `Act::icon()` would say folder for
    /// every recent row, which is the bug these three pin.
    fn recent_row_icon(app: &App, act: Act) -> Icon {
        let path = match act {
            Act::OpenRecent(n) => app.recent_paths().nth(n).map(Path::new),
            _ => None,
        };
        path.map_or_else(|| act.icon(), recent_icon)
    }

    /// The Open drop-down draws one icon per recent row, from what the row opens: a folder for a project folder (a manifest
    /// counts as its folder, the name it shows), the file icon for a single file. The rows are the first two, then the
    /// recent ones in the list's order.
    #[test]
    fn the_open_menu_draws_a_folder_icon_for_a_project_folder_and_a_file_icon_for_a_single_file() {
        let root = scratch("recent-icons");
        let folder = root.join("flow");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(brand::WRITE.manifest), "{}").unwrap();
        let single = root.join("old-flow.graphelier.json");
        std::fs::write(&single, "{}").unwrap();
        // the name the built-in single-file example is written under, on the older file names
        let legacy = root.join("dev_pipeline.relay.json");
        std::fs::write(&legacy, "{}").unwrap();
        let manifest = folder.join(brand::WRITE.manifest);
        let mut app = App::new();
        app.config.projects = vec![folder.display().to_string(), single.display().to_string(), legacy.display().to_string(), manifest.display().to_string()];
        let items = app.menu_items(Menu::Open);
        // the rows of the drop-down, in the order they are drawn
        assert_eq!(items.iter().map(|(_, _, a)| *a).collect::<Vec<_>>(), vec![Act::OpenFile, Act::OpenFolder, Act::OpenRecent(0), Act::OpenRecent(1), Act::OpenRecent(2), Act::OpenRecent(3)]);
        assert_eq!(items.iter().map(|(l, _, _)| l.as_str()).collect::<Vec<_>>(), ["File…  (.py or .json)", "Folder…  (Graphelier project)", "flow", "old-flow.graphelier.json", "dev_pipeline.relay.json", "flow"]);
        // the drawn icon of each row: the two fixed ones, then the project folder, the two single files and the manifest
        let drawn: Vec<Icon> = items.iter().map(|(_, _, a)| recent_row_icon(&app, *a)).collect();
        assert_eq!(drawn, [Icon::File, Icon::Folder, Icon::Folder, Icon::File, Icon::File, Icon::Folder], "{drawn:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_version_of_a_runner_is_read_from_its_text() {
        assert_eq!(runtime::version_in("x = 1\nRUNTIME_VERSION = 7  # bump\n"), Some(7));
        assert_eq!(runtime::version_in("RUNTIME_VERSION=3"), Some(3));
        assert_eq!(runtime::version_in("nothing"), None);
        assert_eq!(runtime::version_in(runtime::GRAPHELIER_RUN_PY), runtime::embedded_version());
    }
}
