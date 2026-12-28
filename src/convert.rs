//! Give a project folder made when Graphelier was called Relay the new file names (`docs/RENAME_PLAN.md`, 3.4):
//! `grelay --convert-project DIR [--yes]` and Export > "Convert to the new file names…".
//!
//! Only the four files the app writes itself change: definition, layout, schema and runner. In the two JSON files the
//! format fields change and nothing else, so a setting this build does not know survives. The new files are written and
//! read back before an old one is removed. Files of the user's that name the old ones (CI, `graph.py`, README) are listed,
//! never edited.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::brand::{Names, GRAPHELIER as NEW, RELAY as OLD};
use crate::json::{self, num, string, Value};
use crate::projectdir::{self, Files, Opened};
use crate::{ci, export, runtime, safefs};

/// A file that names old files. The app does not change it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mention {
    pub path: PathBuf,
    /// Line numbers, from 1.
    pub lines: Vec<usize>,
    pub names: BTreeSet<&'static str>,
}

/// What converting a folder would do.
#[derive(Clone, Debug)]
pub struct Plan {
    pub dir: PathBuf,
    /// Old and new name of every file that is replaced.
    pub renames: Vec<(&'static str, &'static str)>,
    pub mentions: Vec<Mention>,
    pub in_git: bool,
    /// The new files, by path in the folder.
    files: Files,
    /// The module generated from the folder now; the converted one must give the same.
    module: String,
}

/// `(old, new)` of each file, the definition last: it is what makes a folder a project under the new names.
fn pairs() -> [(&'static str, &'static str); 4] {
    [(OLD.schema, NEW.schema), (OLD.layout, NEW.layout), (OLD.runner, NEW.runner), (OLD.manifest, NEW.manifest)]
}

/// The text of the definition or the layout with the new format fields.
fn new_text(name: &str, text: &str) -> Result<String, String> {
    let mut v = json::parse(text).map_err(|e| format!("{name} is not valid JSON ({e})"))?;
    let Value::Obj(fields) = &mut v else { return Err(format!("{name} is not a JSON object")) };
    for (k, x) in fields.iter_mut() {
        match k.as_str() {
            "format" => *x = string(if name == OLD.manifest { NEW.project_format } else { NEW.layout_format }),
            "$schema" if x.str().is_some_and(|s| s.trim_start_matches("./") == OLD.schema) => *x = string(&format!("./{}", NEW.schema)),
            // an older runner does not read the new formats
            "runtime" => *x = num(x.num().unwrap_or(0.0).max(f64::from(NEW.runtime))),
            _ => {}
        }
    }
    Ok(json::to_string_pretty(&v))
}

/// The files of a project as last read, under the new names. A text that is no JSON is kept as it is.
pub fn renamed(files: &Files) -> Files {
    files
        .iter()
        .map(|(k, t)| match pairs().iter().find(|(old, _)| old == k) {
            Some((old, new)) => (new.to_string(), new_text(old, t).unwrap_or_else(|_| t.clone())),
            None => (k.clone(), t.clone()),
        })
        .collect()
}

/// The new name of a file of a project, if it has one.
pub fn new_name(rel: &str) -> &str {
    pairs().iter().find(|(old, _)| *old == rel).map_or(rel, |(_, new)| new)
}

fn module_of(o: &Opened) -> String {
    export::langgraph_python(&o.loaded.graph, &o.loaded.name)
}

/// What converting the project in `path` (the folder, or its definition file) would do. Writes nothing.
/// `Ok(None)`: it has the new names already.
pub fn plan(path: &Path) -> Result<Option<Plan>, String> {
    let dir = projectdir::folder_of(path);
    let (has_old, has_new) = (dir.join(OLD.manifest).is_file(), dir.join(NEW.manifest).is_file());
    match (has_old, has_new) {
        (true, true) => return Err(format!("{} holds {} and {}. The new one is in use: check it, then delete the old one.", dir.display(), NEW.manifest, OLD.manifest)),
        (false, true) => return Ok(None),
        (false, false) => return Err(format!("{} is not a Graphelier project folder: there is no {} in it", dir.display(), OLD.manifest)),
        (true, false) => {}
    }
    let opened = projectdir::read_dir(&dir)?;
    let mut files = Files::new();
    let mut renames = vec![];
    for (old, new) in pairs() {
        let at = dir.join(old);
        let Ok(meta) = at.symlink_metadata() else { continue };
        if !meta.is_file() {
            return Err(format!("{old} is a link or a folder, not a file: replace it by a file first"));
        }
        if dir.join(new).symlink_metadata().is_ok() {
            return Err(format!("{new} is already there: move it away first, it is not written over"));
        }
        safefs::contained(&dir, &at).map_err(|e| e.to_string())?;
        let text = match old {
            _ if old == OLD.schema => projectdir::schema(&NEW),
            _ if old == OLD.runner => runtime::GRAPHELIER_RUN_PY.to_string(),
            _ => new_text(old, &safefs::read_text(&at).map_err(|e| format!("couldn't read {old}: {e}"))?)?,
        };
        files.insert(new.to_string(), text);
        renames.push((old, new));
    }
    let module = module_of(&opened);
    // Prove that the result loads as the same workflow before anything is written.
    let mut after = projectdir::from_files(&mut |rel| match files.get(rel) {
        Some(t) => Ok(Some(t.clone())),
        None => Ok(opened.files.get(rel).filter(|_| new_name(rel) == rel).cloned()),
    })?;
    after.loaded.graph.base_dir = opened.loaded.graph.base_dir.clone();
    if module_of(&after) != module || after.loaded.warnings != opened.loaded.warnings {
        return Err("the converted files would not give back the same workflow; nothing was changed".into());
    }
    let root = ci::git_root(&dir);
    Ok(Some(Plan { mentions: mentions(&dir, root.as_deref()), in_git: root.is_some(), dir, renames, files, module }))
}

/// Do it. An error before the old files are removed leaves the folder as it was.
pub fn apply(p: &Plan) -> Result<(), String> {
    // the folder may have changed since the plan was shown
    let now = plan(&p.dir)?.ok_or_else(|| format!("{} was converted in the meantime", p.dir.display()))?;
    if now.files != p.files || now.module != p.module {
        return Err("the files changed since they were listed: nothing was converted, look at the list again".into());
    }
    let mut written: Vec<PathBuf> = vec![];
    let result = (|| {
        for (_, new) in &p.renames {
            let path = p.dir.join(new);
            let fail = |e: std::io::Error| format!("couldn't write {new}: {e}");
            safefs::create_parents_in(&p.dir, &path).map_err(fail)?;
            let text = p.files.get(*new).map_or("", String::as_str);
            if let Err(e) = safefs::write_new(&path, text.as_bytes(), None) {
                if e.kind() != std::io::ErrorKind::AlreadyExists {
                    let _ = std::fs::remove_file(&path); // half written, by this call
                }
                return Err(fail(e));
            }
            written.push(path);
        }
        let back = projectdir::read_dir(&p.dir)?;
        if !same_names(back.names) || module_of(&back) != p.module {
            return Err("the converted files did not read back as the same workflow".to_string());
        }
        Ok(())
    })();
    if let Err(e) = result {
        for path in written {
            let _ = std::fs::remove_file(path);
        }
        return Err(format!("{e}. The project is as it was."));
    }
    // the old definition first: without it the folder has one set of names, whatever happens to the rest
    let left: Vec<&str> = p.renames.iter().rev().map(|(old, _)| *old).filter(|old| !safefs::remove_in(&p.dir, &p.dir.join(old))).collect();
    if left.is_empty() { Ok(()) } else { Err(format!("Converted, but couldn't remove {}: delete it yourself", left.join(", "))) }
}

fn same_names(n: &Names) -> bool {
    n == &NEW
}

// ---- what still names the old files ----------------------------------------------------------------

const SKIP: [&str; 5] = ["node_modules", "venv", "__pycache__", "target", "dist"];
/// The most files looked at, and the largest one.
const MAX_FILES: usize = 5_000;
const MAX_SIZE: u64 = 1 << 20;

/// Old names in the user's own files: those of the project, and what a repository keeps its CI in (the files next to
/// `.git`, `.github/workflows`, `.circleci`). Only file names and line numbers are kept, as a line may hold a secret.
fn mentions(dir: &Path, root: Option<&Path>) -> Vec<Mention> {
    let real = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let mut files = vec![];
    collect(&real, usize::MAX, &mut files);
    if let Some(root) = root {
        for (sub, depth) in [("", 0), (".github/workflows", 0), (".circleci", 0)] {
            collect(&root.join(sub), depth, &mut files);
        }
    }
    files.sort();
    files.dedup();
    let own: Vec<PathBuf> = pairs().iter().flat_map(|(a, b)| [real.join(a), real.join(b)]).collect();
    files.iter().filter(|p| !own.contains(p)).filter_map(|p| mention(p)).collect()
}

fn collect(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        if out.len() >= MAX_FILES {
            return;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        // `file_type` does not follow links
        match e.file_type() {
            Ok(t) if t.is_dir() && depth > 0 && !name.starts_with('.') && !SKIP.contains(&name.as_str()) => collect(&e.path(), depth - 1, out),
            Ok(t) if t.is_dir() && depth > 0 && name == ".github" => collect(&e.path(), depth - 1, out),
            Ok(t) if t.is_file() && e.metadata().is_ok_and(|m| m.len() <= MAX_SIZE) => out.push(e.path()),
            _ => {}
        }
    }
}

fn mention(path: &Path) -> Option<Mention> {
    let text = safefs::read_text(path).ok()?;
    let (mut lines, mut names) = (vec![], BTreeSet::new());
    for (i, l) in text.lines().enumerate() {
        let found: Vec<_> = [OLD.manifest, OLD.layout, OLD.schema, OLD.runner_module].into_iter().filter(|n| has_word(l, n)).collect();
        if !found.is_empty() {
            lines.push(i + 1);
            names.extend(found);
        }
    }
    (!lines.is_empty()).then(|| Mention { path: path.to_path_buf(), lines, names })
}

/// `word` in `line`, not as a part of a longer name (`grelay..`, `my_relay_run`).
fn has_word(line: &str, word: &str) -> bool {
    let part = |c: char| c.is_alphanumeric() || c == '_';
    line.match_indices(word).any(|(i, _)| !line[..i].ends_with(part) && !line[i + word.len()..].starts_with(part))
}

impl Mention {
    /// `README.md, lines 9, 12 and 4 more: relay.workflow.json, relay_run`, with the path relative to `base` when it is inside.
    pub fn text(&self, base: &Path) -> String {
        const SHOWN: usize = 6;
        let base = base.canonicalize().unwrap_or_else(|_| base.to_path_buf());
        let path = self.path.strip_prefix(&base).unwrap_or(&self.path);
        let mut at = self.lines.iter().take(SHOWN).map(usize::to_string).collect::<Vec<_>>().join(", ");
        if self.lines.len() > SHOWN {
            at.push_str(&format!(" and {} more", self.lines.len() - SHOWN));
        }
        let names: Vec<&str> = self.names.iter().copied().collect();
        format!("{}, line{} {at}: {}", path.display(), if self.lines.len() == 1 { "" } else { "s" }, names.join(", "))
    }
}

pub const NO_GIT: &str = "This folder is not in a git repository: copy it first if you may want to go back.";
pub const TODO: &str = "These files still name the old ones. Change them yourself, or the commands in them stop working:";
pub const PARENTS: &str = "A project that runs this one as a subgraph needs its runner updated, and its path changed if it names relay.workflow.json.";

// ---- the command -----------------------------------------------------------------------------------

/// `grelay --convert-project DIR [--yes]`: lists what would change; `--yes` does it. Exit code 1: refused or failed.
pub fn run_cli(args: &[std::ffi::OsString]) -> i32 {
    let yes = args.iter().any(|a| a == "--yes");
    let rest: Vec<_> = args.iter().filter(|a| *a != "--yes").collect();
    let [dir] = rest[..] else {
        eprintln!("usage: grelay --convert-project dir [--yes]   (without --yes: only show what would change)");
        return 2;
    };
    match convert_text(Path::new(dir), yes) {
        Ok(text) => {
            println!("{text}");
            0
        }
        Err(e) => {
            eprintln!("error: {e}");
            1
        }
    }
}

fn convert_text(dir: &Path, yes: bool) -> Result<String, String> {
    let Some(p) = plan(dir)? else { return Ok(format!("{} has the new file names already", dir.display())) };
    let mut out = vec![];
    if yes {
        apply(&p)?;
    }
    out.push(format!("{} {}:", if yes { "converted" } else { "would convert" }, p.dir.display()));
    out.extend(p.renames.iter().map(|(old, new)| format!("  {old} -> {new}")));
    if !p.mentions.is_empty() {
        out.push(TODO.to_string());
        out.extend(p.mentions.iter().map(|m| format!("  {}", m.text(&p.dir))));
    }
    out.push(PARENTS.to_string());
    if !yes {
        if !p.in_git {
            out.push(NO_GIT.to_string());
        }
        out.push("nothing was changed: add --yes to convert".to_string());
    }
    Ok(out.join("\n"))
}

/// A long plan, for the layout test.
#[cfg(test)]
pub fn sample_plan() -> Plan {
    let m = |i: usize| Mention { path: format!("/work/flow/docs/a/rather/long/folder/name/page_{i}.md").into(), lines: (1..20).collect(), names: [OLD.manifest, OLD.layout, OLD.runner_module].into() };
    Plan { dir: "/work/flow".into(), renames: pairs().to_vec(), mentions: (0..30).map(m).collect(), in_git: false, files: Files::new(), module: String::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A copy of the frozen project of the last version called Relay, in a folder of the test's own.
    pub fn legacy_copy(tag: &str) -> PathBuf {
        fn copy(from: &Path, to: &Path) {
            std::fs::create_dir_all(to).unwrap();
            for e in std::fs::read_dir(from).unwrap().map(Result::unwrap) {
                let at = to.join(e.file_name());
                if e.file_type().unwrap().is_dir() { copy(&e.path(), &at) } else { std::fs::write(at, std::fs::read(e.path()).unwrap()).unwrap() }
            }
        }
        let dir = safefs::test_dir().join(format!("convert-{tag}")).join("flow");
        let _ = std::fs::remove_dir_all(&dir);
        copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/legacy_relay/project"), &dir);
        std::fs::write(dir.join(OLD.runner), "RUNTIME_VERSION = 54\n").unwrap();
        dir
    }

    /// Every file below `dir` with its text.
    fn all(dir: &Path) -> Files {
        let mut paths = vec![];
        fn walk(d: &Path, out: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(d).unwrap().map(|e| e.unwrap().path()) {
                if e.is_dir() { walk(&e, out) } else { out.push(e) }
            }
        }
        walk(dir, &mut paths);
        paths.into_iter().map(|p| (p.strip_prefix(dir).unwrap().display().to_string(), std::fs::read_to_string(&p).unwrap())).collect()
    }

    #[test]
    fn a_project_gets_the_new_names_and_nothing_else_changes() {
        let dir = legacy_copy("whole");
        // a setting this build does not know must survive
        let manifest = dir.join(OLD.manifest);
        let text = std::fs::read_to_string(&manifest).unwrap().replacen("\"version\": 2", "\"version\": 2,\n  \"from_the_future\": [1, \"x\"]", 1);
        std::fs::write(&manifest, &text).unwrap();
        let (before, module) = (all(&dir), module_of(&projectdir::read_dir(&dir).unwrap()));
        let p = plan(&dir).unwrap().unwrap();
        assert_eq!(all(&dir), before, "a plan writes nothing");
        assert_eq!(p.renames.len(), 4);
        apply(&p).unwrap();
        let after = all(&dir);
        for (old, new) in pairs() {
            assert!(!after.contains_key(old) && after.contains_key(new), "{old}");
        }
        for (k, t) in before.iter().filter(|(k, _)| new_name(k) == *k) {
            assert_eq!(after.get(k), Some(t), "{k} is the user's");
        }
        assert_eq!(after.len(), before.len());
        let (was, is) = (json::parse(&text).unwrap(), json::parse(&after[NEW.manifest]).unwrap());
        let (Value::Obj(was), Value::Obj(is)) = (was, is) else { panic!() };
        let changed: Vec<&str> = was.iter().zip(&is).filter(|(a, b)| a != b).map(|(a, _)| a.0.as_str()).collect();
        assert_eq!((changed, was.len()), (vec!["$schema", "format", "runtime"], is.len()));
        assert!(is.iter().any(|(k, _)| k == "from_the_future"));
        assert_eq!(after[NEW.runner], runtime::GRAPHELIER_RUN_PY);
        let o = projectdir::read_dir(&dir).unwrap();
        assert!(o.loaded.warnings.is_empty() && same_names(o.names) && module_of(&o) == module, "{:?}", o.loaded.warnings);
        // a Save after it writes the same definition again, apart from the setting it does not know
        assert_eq!(after[NEW.schema], projectdir::to_files(&o.loaded.graph, "x", "").unwrap()[NEW.schema]);
        assert!(plan(&dir).unwrap().is_none(), "a second time there is nothing to do");
    }

    #[test]
    fn what_still_names_the_old_files_is_listed_without_its_text() {
        let root = safefs::test_dir().join("convert-mentions");
        let _ = std::fs::remove_dir_all(&root);
        let dir = legacy_copy("mentions");
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::create_dir_all(root.join(".github/workflows")).unwrap();
        std::fs::rename(&dir, root.join("flow")).unwrap();
        let dir = root.join("flow");
        std::fs::write(root.join(".github/workflows/flow.yml"), "a\nrun: TOKEN=abc123 python runner/relay_run.py run relay.workflow.json\n").unwrap();
        std::fs::write(root.join("Makefile"), "x:\n\tgrelay.workflow.json my_relay_run\n").unwrap();
        std::fs::write(dir.join("runner/graph.py"), "import relay_run\n").unwrap();
        std::fs::create_dir_all(dir.join(".venv")).unwrap();
        std::fs::write(dir.join(".venv/x.py"), "import relay_run\n").unwrap();
        let p = plan(&dir).unwrap().unwrap();
        assert!(p.in_git);
        let shown: Vec<String> = p.mentions.iter().map(|m| m.text(&root)).collect();
        assert!(shown.contains(&".github/workflows/flow.yml, line 2: relay.workflow.json, relay_run".to_string()), "{shown:?}");
        assert!(shown.contains(&"flow/runner/graph.py, line 1: relay_run".to_string()) && shown.iter().any(|s| s.starts_with("flow/README.md, lines ")), "{shown:?}");
        assert!(!shown.iter().any(|s| s.contains("abc123") || s.contains("Makefile") || s.contains(".venv") || s.starts_with("flow/relay")), "{shown:?}");
        apply(&p).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("runner/graph.py")).unwrap(), "import relay_run\n", "never edited");
    }

    #[test]
    fn it_refuses_and_leaves_the_folder_as_it_was() {
        let refused = |dir: &Path, why: &str| {
            let before = all(dir);
            let e = plan(dir).unwrap_err();
            assert!(e.contains(why), "{e}");
            assert_eq!(all(dir), before);
        };
        let dir = legacy_copy("taken");
        std::fs::write(dir.join(NEW.runner), "mine").unwrap();
        refused(&dir, "already there");
        let dir = legacy_copy("both");
        std::fs::write(dir.join(NEW.manifest), "{}").unwrap();
        refused(&dir, "delete the old one");
        let dir = legacy_copy("broken");
        std::fs::write(dir.join(OLD.manifest), "{").unwrap();
        refused(&dir, "not valid JSON");
        let dir = legacy_copy("layout");
        std::fs::write(dir.join(OLD.layout), "{").unwrap();
        refused(&dir, "relay.layout.json is not valid JSON");
        refused(&dir.join("tools"), "not a Graphelier project folder");
        #[cfg(unix)]
        {
            let dir = legacy_copy("link");
            let real = dir.with_file_name("real.json");
            std::fs::rename(dir.join(OLD.manifest), &real).unwrap();
            std::os::unix::fs::symlink(&real, dir.join(OLD.manifest)).unwrap();
            assert!(plan(&dir).is_err() && real.is_file());
        }
        // edited after it was listed
        let dir = legacy_copy("changed");
        let p = plan(&dir).unwrap().unwrap();
        let text = std::fs::read_to_string(dir.join(OLD.manifest)).unwrap().replace("Legacy flow", "Edited flow");
        std::fs::write(dir.join(OLD.manifest), text).unwrap();
        let before = all(&dir);
        assert!(apply(&p).unwrap_err().contains("changed since"));
        assert_eq!(all(&dir), before);
    }

    #[cfg(unix)]
    #[test]
    fn a_write_that_fails_half_way_is_undone() {
        use std::os::unix::fs::PermissionsExt;
        let dir = legacy_copy("half");
        let before = all(&dir);
        let p = plan(&dir).unwrap().unwrap();
        let mode = |m| std::fs::set_permissions(dir.join("runner"), std::fs::Permissions::from_mode(m)).unwrap();
        mode(0o500); // the schema and the layout can be written, the runner cannot
        let got = apply(&p);
        mode(0o700);
        if let Err(e) = got { // root may write anyway
            assert!(e.contains("couldn't write runner/graphelier_run.py") && e.contains("as it was"), "{e}");
            assert_eq!(all(&dir), before);
        }
    }

    #[test]
    fn the_command_shows_first_and_converts_with_yes() {
        let dir = legacy_copy("cli");
        let before = all(&dir);
        let t = convert_text(&dir, false).unwrap();
        assert!(t.contains("would convert") && t.contains("relay.workflow.json -> graphelier.workflow.json") && t.contains("README.md, lines") && t.contains("add --yes"), "{t}");
        assert_eq!(all(&dir), before);
        let t = convert_text(&dir, true).unwrap();
        assert!(t.starts_with("converted") && dir.join(NEW.manifest).is_file(), "{t}");
        assert!(convert_text(&dir, true).unwrap().contains("already"));
    }
}
