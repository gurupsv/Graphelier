//! Keeping the tool copies of many workflows current (phase 3 of the plan for starter tools, `docs/SETTINGS_WINDOW_DESIGN.md` 3.6).
//!
//! A workflow holds *copies* of tools (see `toollib`); this module looks at saved workflows (project folders and
//! `.relay.json` files) without opening a window: `scan` says how each linked tool stands, `update` brings the copies
//! nobody edited up to date and writes the result. It serves `relay --check-tools` / `--update-tools` (a CI gate and a
//! one-command update for every pipeline of a repository) and the *Workflows* card of the Tool library page.
//!
//! Rules (the same as for the buttons of a tool card): an edited copy is never replaced, a library tool is replaced only
//! when its source is found (an explicit command, never on open), and nothing is written when nothing changed. Only
//! the files the update changes are written: a folder is regenerated before and after the change and the difference
//! is what reaches the disk.

use crate::model::{Graph, ToolDef};
use crate::toollib::{self, Library, State};
use crate::{config, project, projectdir, tooltpl};
use std::path::{Path, PathBuf};

/// One linked tool of a workflow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub tool: String,
    /// The origin id: `relay:run_shell` or a library tool.
    pub origin: String,
    pub state: State,
}

impl Item {
    /// The source has a newer version (the copy may also have been edited).
    pub fn outdated(&self) -> bool {
        matches!(self.state, State::NewerInLibrary(_) | State::BothChanged(_))
    }

    /// Update would replace it: the source has a newer version and the copy was not edited.
    pub fn updatable(&self) -> bool {
        matches!(self.state, State::NewerInLibrary(_))
    }

    /// Short status word for command-line output.
    fn status(&self) -> &'static str {
        match self.state {
            State::UpToDate => "ok",
            State::NewerInLibrary(_) => "outdated",
            State::EditedHere => "edited",
            State::BothChanged(_) => "conflict",
            State::NotFound => "missing",
        }
    }

    fn detail(&self) -> String {
        match &self.state {
            State::UpToDate => format!("{} is current", self.origin),
            State::NewerInLibrary(n) => format!("{} has v{n}", self.origin),
            State::EditedHere => format!("edited here, {} unchanged", self.origin),
            State::BothChanged(n) => format!("edited here and {} has v{n}: compare in the app", self.origin),
            State::NotFound => format!("{} not found on this computer", self.origin),
        }
    }
}

/// How the linked tools of one saved workflow stand.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Scan {
    pub path: PathBuf,
    pub name: String,
    pub items: Vec<Item>,
}

impl Scan {
    pub fn outdated(&self) -> usize {
        self.items.iter().filter(|i| i.outdated()).count()
    }

    pub fn updatable(&self) -> usize {
        self.items.iter().filter(|i| i.updatable()).count()
    }
}

/// A copy that `update` replaced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub tool: String,
    pub origin: String,
    pub from: u32,
    pub to: u32,
}

/// The outcome of `update`: what was replaced and how the workflow stands afterwards.
#[derive(Debug)]
pub struct Updated {
    pub changes: Vec<Change>,
    pub after: Scan,
    /// Files written (relative to the folder, or the single file's name).
    pub written: Vec<String>,
}

enum Target {
    Folder(PathBuf),
    File(PathBuf),
}

struct Wf {
    target: Target,
    graph: Graph,
    name: String,
    workspace: String,
}

fn load(path: &Path) -> Result<Wf, String> {
    if path.is_dir() || path.file_name().is_some_and(|f| f == projectdir::MANIFEST) {
        let dir = projectdir::folder_of(path);
        let o = projectdir::read_dir(&dir)?;
        return Ok(Wf { target: Target::Folder(dir), name: o.loaded.name, workspace: o.loaded.workspace.unwrap_or_default(), graph: o.loaded.graph });
    }
    if path.extension().is_some_and(|e| e == "json") {
        let text = std::fs::read_to_string(path).map_err(|e| format!("couldn't read {}: {e}", path.display()))?;
        let l = project::from_json(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        return Ok(Wf { target: Target::File(path.to_path_buf()), name: l.name, workspace: l.workspace.unwrap_or_default(), graph: l.graph });
    }
    Err(format!("{} is not a Relay project (a folder with {} or a .relay.json file)", path.display(), projectdir::MANIFEST))
}

/// The linked tools of `g` and where each stands.
pub fn items(g: &Graph, lib: &Library) -> Vec<Item> {
    g.tools.iter().filter_map(|t| Some(Item { tool: t.name.clone(), origin: t.origin.as_ref()?.library.clone(), state: toollib::state(t, lib)? })).collect()
}

/// Read a saved workflow and say how its linked tools stand.
pub fn scan(path: &Path, lib: &Library) -> Result<Scan, String> {
    let wf = load(path)?;
    Ok(Scan { path: path.to_path_buf(), items: items(&wf.graph, lib), name: wf.name })
}

/// Replace the copies in `g` that nobody edited and whose source has moved on: Relay's templates (`tooltpl::refresh`) and
/// the tools of `lib`. Edited copies, detached tools and sources that are not found stay as they are.
pub fn update_graph(g: &mut Graph, lib: &Library) -> Vec<Change> {
    let mut done: Vec<Change> = tooltpl::refresh(&mut g.tools)
        .into_iter()
        .map(|r| Change { origin: g.tools.iter().find(|t| t.name == r.name).and_then(|t| t.origin.as_ref()).map_or_else(String::new, |o| o.library.clone()), tool: r.name, from: r.from, to: r.to })
        .collect();
    for t in g.tools.iter_mut() {
        let Some(o) = t.origin.clone() else { continue };
        if o.is_starter() || !matches!(toollib::state(t, lib), Some(State::NewerInLibrary(_))) {
            continue;
        }
        let Some(entry) = toollib::source(lib, &o.library) else { continue };
        let mut copy: ToolDef = entry.snapshot(&o.library);
        copy.name = t.name.clone();
        done.push(Change { tool: t.name.clone(), origin: o.library, from: o.version, to: entry.revision });
        *t = copy;
    }
    done
}

/// Update a saved workflow in place. Nothing is written when there is nothing to replace.
pub fn update(path: &Path, lib: &Library) -> Result<Updated, String> {
    let mut wf = load(path)?;
    let before = match &wf.target {
        Target::Folder(_) => Some(projectdir::to_files(&wf.graph, &wf.name, &wf.workspace)?),
        Target::File(_) => None,
    };
    let changes = update_graph(&mut wf.graph, lib);
    let mut written = vec![];
    if !changes.is_empty() {
        match (&wf.target, before) {
            (Target::Folder(dir), Some(before)) => {
                let after = projectdir::to_files(&wf.graph, &wf.name, &wf.workspace)?;
                let changed: projectdir::Files = after.into_iter().filter(|(k, v)| before.get(k) != Some(v)).collect();
                written = projectdir::write_dir(dir, &changed, &Default::default())?.written;
            }
            (Target::File(file), _) => {
                let text = project::to_json(&wf.graph, &wf.name, &wf.workspace);
                let tmp = file.with_extension("json.relay-tmp");
                std::fs::write(&tmp, text).map_err(|e| format!("couldn't write {}: {e}", file.display()))?;
                std::fs::rename(&tmp, file).map_err(|e| {
                    let _ = std::fs::remove_file(&tmp);
                    format!("couldn't write {}: {e}", file.display())
                })?;
                written.push(file.file_name().and_then(|f| f.to_str()).unwrap_or("file").to_string());
            }
            _ => {}
        }
    }
    let after = Scan { path: path.to_path_buf(), items: items(&wf.graph, lib), name: wf.name };
    Ok(Updated { changes, after, written })
}

/// Folders that are never searched for workflows.
const SKIP: [&str; 8] = [".git", "node_modules", "target", ".venv", "venv", ".relay", "__pycache__", "relay_tools"];

/// The workflows at `path`: the path itself when it is a project folder or a file, else every project folder and
/// `*.relay.json` file below it (a project folder is not searched further; links are not followed).
pub fn find(path: &Path) -> Vec<PathBuf> {
    if path.is_file() || projectdir::is_project(path) {
        return vec![path.to_path_buf()];
    }
    let mut out = vec![];
    walk(path, 0, &mut out);
    out.sort();
    out
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 6 {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.filter_map(Result::ok) {
        let Ok(kind) = e.file_type() else { continue };
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if kind.is_dir() {
            if SKIP.contains(&name.as_str()) {
                continue;
            }
            if projectdir::is_project(&p) {
                out.push(p);
            } else {
                walk(&p, depth + 1, out);
            }
        } else if kind.is_file() && name.ends_with(".relay.json") {
            out.push(p);
        }
    }
}

fn usage(cmd: &str) -> i32 {
    eprintln!("usage: relay {cmd} [--library DIR]... PATH...   (PATH: a project folder, a .relay.json file, or a folder to search)");
    2
}

/// `relay --check-tools PATH...` and `relay --update-tools PATH...`: print one tab-separated line per linked tool
/// (`status path tool detail`), then a `summary` line. Exit code 0 when every linked tool is current, 1 when one is
/// out of date (after an update: one that could not be updated), 2 when a path could not be read.
pub fn run_cli(update_mode: bool, args: &[std::ffi::OsString]) -> i32 {
    let cmd = if update_mode { "--update-tools" } else { "--check-tools" };
    let (mut paths, mut dirs) = (vec![], vec![]);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--library" {
            match it.next() {
                Some(d) => dirs.push(PathBuf::from(d)),
                None => return usage(cmd),
            }
        } else {
            paths.push(PathBuf::from(a));
        }
    }
    if paths.is_empty() {
        return usage(cmd);
    }
    dirs.extend(toollib::dirs(&config::load()));
    let lib = Library::load(dirs);
    for p in &lib.problems {
        eprintln!("warning: {p}");
    }
    let (mut workflows, mut linked, mut outdated, mut updated, mut errors) = (0, 0, 0, 0, 0);
    for root in &paths {
        let found = find(root);
        if found.is_empty() {
            eprintln!("error: no Relay workflow found at {}", root.display());
            errors += 1;
        }
        for p in found {
            let scan = if update_mode {
                match update(&p, &lib) {
                    Ok(u) => {
                        for c in &u.changes {
                            println!("updated\t{}\t{}\t{} v{} -> v{}", p.display(), c.tool, c.origin, c.from, c.to);
                        }
                        if !u.written.is_empty() {
                            println!("wrote\t{}\t{}", p.display(), u.written.join(", "));
                        }
                        updated += u.changes.len();
                        Ok(u.after)
                    }
                    Err(e) => Err(e),
                }
            } else {
                scan(&p, &lib)
            };
            match scan {
                Ok(s) => {
                    workflows += 1;
                    linked += s.items.len();
                    outdated += s.outdated();
                    for i in s.items.iter().filter(|i| i.state != State::UpToDate) {
                        println!("{}\t{}\t{}\t{}", i.status(), p.display(), i.tool, i.detail());
                    }
                }
                Err(e) => {
                    eprintln!("error: {e}");
                    errors += 1;
                }
            }
        }
    }
    let tail = if update_mode { format!("\t{updated} updated") } else { String::new() };
    println!("summary\t{workflows} workflows\t{linked} linked tools\t{outdated} out of date{tail}");
    if errors > 0 {
        2
    } else {
        i32::from(outdated > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PIPELINE: &str = include_str!("../workflows/dev_pipeline.relay.json");

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("relay-toolsync-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    const CODE_TOOLS: [&str; 4] = ["code_explore", "code_search", "code_calls", "code_tests"];

    /// The example pipeline with exactly its four code tools out of date (taken at version 1), the rest current.
    fn old_pipeline() -> crate::model::Graph {
        let mut g = project::from_json(PIPELINE).unwrap().graph;
        crate::tooltpl::with_old(&mut g.tools, &CODE_TOOLS);
        g
    }

    fn lib_with(tool: &str, code: &str, dir: &Path) -> Library {
        let mut lib = Library::load(vec![dir.to_path_buf()]);
        let def = ToolDef { name: tool.into(), description: "d".into(), params: "x: str".into(), returns: "str".into(), code: code.into(), origin: None,
        ..Default::default()
    };
        lib.save(tool, &def, &[], 1).unwrap();
        lib
    }

    #[test]
    fn a_check_lists_what_is_outdated_and_an_update_replaces_only_untouched_copies() {
        let root = temp("update");
        let lib = Library::load(vec![]);
        // a single file: four older code tools; one of them edited
        let mut g = old_pipeline();
        g.tools.iter_mut().find(|t| t.name == "code_search").unwrap().code.push_str("\n# mine");
        let file = root.join("flow.relay.json");
        std::fs::write(&file, project::to_json(&g, "Flow", "")).unwrap();
        // a folder with the same content
        let dir = root.join("proj");
        projectdir::write_dir(&dir, &projectdir::to_files(&g, "Flow", "").unwrap(), &Default::default()).unwrap();

        let s = scan(&file, &lib).unwrap();
        assert_eq!(s.items.len(), 11);
        assert_eq!(s.outdated(), 4, "{s:?}");
        assert_eq!(s.updatable(), 3, "the edited code_search is a conflict, not an update");
        assert_eq!(s.items.iter().find(|i| i.tool == "code_search").unwrap().state, State::BothChanged(crate::tooltpl::rev("code_search")));

        let before_dir = projectdir::to_files(&g, "Flow", "").unwrap();
        for target in [&file, &dir] {
            let u = update(target, &lib).unwrap();
            let names: Vec<_> = u.changes.iter().map(|c| c.tool.as_str()).collect();
            assert_eq!(names, ["code_explore", "code_calls", "code_tests"], "{}", target.display());
            assert!(u.changes.iter().all(|c| c.from == 1 && c.to == crate::tooltpl::rev(&c.tool) && c.to > 1 && c.origin.starts_with("relay:")), "{:?}", u.changes);
            assert!(!u.written.is_empty());
            assert_eq!(u.after.outdated(), 1, "only the edited copy still has a newer version");
            // what is on disk now says the same, and a second update has nothing to do and writes nothing
            assert_eq!(scan(target, &lib).unwrap().updatable(), 0);
            let again = update(target, &lib).unwrap();
            assert!(again.changes.is_empty() && again.written.is_empty());
        }
        // the folder: only the files of the three tools (and the manifest that lists them) changed
        let after_dir = projectdir::read_dir(&dir).unwrap().files;
        let moved: Vec<&String> = after_dir.iter().filter(|(k, v)| before_dir.get(*k) != Some(*v)).map(|(k, _)| k).collect();
        assert!(moved.iter().all(|k| k.starts_with("tools/") || *k == projectdir::MANIFEST), "{moved:?}");
        assert!(after_dir.iter().any(|(k, v)| k.starts_with("tools/") && v.contains("# mine")), "the edited copy is kept");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn library_tools_are_updated_only_when_their_source_has_a_newer_version() {
        let root = temp("library");
        let mut lib = lib_with("shout", "return x.upper()", &root.join("lib"));
        let mut g = crate::model::Graph::default();
        g.tools = vec![lib.get("shout").unwrap().snapshot()];
        let file = root.join("w.relay.json");
        std::fs::write(&file, project::to_json(&g, "W", "")).unwrap();
        assert_eq!(scan(&file, &lib).unwrap().outdated(), 0);
        // the library moves to v2
        let mut def = lib.get("shout").unwrap().def.clone();
        def.code = "return x.upper() + '!'".into();
        lib.save("shout", &def, &[], 2).unwrap();
        let s = scan(&file, &lib).unwrap();
        assert_eq!((s.outdated(), s.updatable()), (1, 1));
        // without that library the tool is "missing", not outdated, and an update leaves it alone
        let none = Library::load(vec![]);
        assert_eq!(scan(&file, &none).unwrap().items[0].state, State::NotFound);
        assert!(update(&file, &none).unwrap().changes.is_empty());
        let u = update(&file, &lib).unwrap();
        assert_eq!(u.changes, vec![Change { tool: "shout".into(), origin: "shout".into(), from: 1, to: 2 }]);
        let back = project::from_json(&std::fs::read_to_string(&file).unwrap()).unwrap().graph;
        assert_eq!(back.tools[0].code, "return x.upper() + '!'");
        assert_eq!(back.tools[0].origin.as_ref().unwrap().version, 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_custom_tool_belongs_to_its_workflow_and_is_never_linked_or_updated() {
        let root = temp("custom");
        let lib = Library::load(vec![]);
        let mut g = crate::model::Graph::default();
        let blank = g.add_tool_preset("Blank tool");
        let calc = g.add_tool_preset("Calculator");
        let custom = g.tools.iter_mut().find(|t| t.name == blank).unwrap();
        custom.code = "return 'only for this workflow'".into();
        // a custom tool that carries the name of a starter tool, but its own code
        let mut clash = g.tools.iter().find(|t| t.name == calc).unwrap().clone();
        clash.name = "grep".into();
        clash.code = "return 'my own grep'".into();
        g.tools.push(clash);
        assert!(g.tools.iter().all(|t| t.origin.is_none()), "blank, Calculator and a custom grep have no origin");
        let file = root.join("w.relay.json");
        std::fs::write(&file, project::to_json(&g, "W", "")).unwrap();
        let dir = root.join("proj");
        projectdir::write_dir(&dir, &projectdir::to_files(&g, "W", "").unwrap(), &Default::default()).unwrap();
        for path in [&file, &dir] {
            assert!(scan(path, &lib).unwrap().items.is_empty(), "nothing is linked, so nothing is reported");
            let u = update(path, &lib).unwrap();
            assert!(u.changes.is_empty() && u.written.is_empty(), "{}", path.display());
            let back = load(path).unwrap().graph;
            assert!(back.tools.iter().all(|t| t.origin.is_none()));
            assert_eq!(back.tools.iter().find(|t| t.name == "grep").unwrap().code, "return 'my own grep'");
            assert_eq!(back.tools.iter().find(|t| t.name == blank).unwrap().code, "return 'only for this workflow'");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn find_takes_a_file_a_project_or_searches_a_folder_without_entering_projects_or_junk() {
        let root = temp("find");
        let g = project::from_json(PIPELINE).unwrap().graph;
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        std::fs::create_dir_all(root.join("node_modules/x")).unwrap();
        std::fs::write(root.join("a/one.relay.json"), project::to_json(&g, "One", "")).unwrap();
        std::fs::write(root.join("a/notes.json"), "{}").unwrap();
        std::fs::write(root.join("node_modules/x/skip.relay.json"), "{}").unwrap();
        projectdir::write_dir(&root.join("a/b/proj"), &projectdir::to_files(&g, "Two", "").unwrap(), &Default::default()).unwrap();
        let found = find(&root);
        assert_eq!(found, vec![root.join("a/b/proj"), root.join("a/one.relay.json")]);
        assert_eq!(find(&root.join("a/one.relay.json")), vec![root.join("a/one.relay.json")]);
        assert_eq!(find(&root.join("a/b/proj")), vec![root.join("a/b/proj")]);
        assert!(find(&root.join("missing")).is_empty());
        assert!(load(&root.join("a/notes.json")).is_err() || scan(&root.join("a/notes.json"), &Library::load(vec![])).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_command_line_reports_and_sets_the_exit_code() {
        let root = temp("cli");
        let g = old_pipeline();
        let file = root.join("flow.relay.json");
        std::fs::write(&file, project::to_json(&g, "Flow", "")).unwrap();
        let args = |v: &[&std::path::Path]| v.iter().map(|p| p.as_os_str().to_os_string()).collect::<Vec<_>>();
        assert_eq!(run_cli(false, &args(&[&root])), 1, "four tools are out of date");
        assert_eq!(run_cli(true, &args(&[&root])), 0, "nothing stays out of date after the update");
        assert_eq!(run_cli(false, &args(&[&root])), 0);
        assert_eq!(run_cli(false, &args(&[&root.join("nothing-here")])), 2);
        assert_eq!(run_cli(false, &[]), 2);
        let _ = std::fs::remove_dir_all(&root);
    }
}
