//! The tool library (phase 4 of `docs/SETTINGS_WINDOW_DESIGN.md`, section 3.5): tools kept on this computer with a
//! version, that any workflow can take a **snapshot** of.
//!
//! A library tool is one JSON file per tool (`<name>.json`) in the library folder (`<settings folder>/tools`, and any
//! folders the user added: a folder can live in git). Its `revision` goes up by one each time it is saved. A tool in a
//! workflow is an ordinary copy of the code (so the project stays openable and runnable on a machine without the
//! library) that remembers where it came from: `ToolDef::origin` = library id, revision and a hash of the content as
//! it was taken. Comparing three things (the copy now, the origin hash, the library now) gives the state shown on the
//! tool's card and decides which of *Update*, *Save to library*, *Revert* and *Detach* make sense.
//!
//! Pure data and files here, no UI. Nothing in a library file is a secret: a tool names the environment variables it
//! needs (`requires`), never their values.

use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::json::{self, num, obj, string, Value};
use crate::model::{ToolDef, ToolOrigin};

/// One tool of the library.
#[derive(Clone, Debug, PartialEq)]
pub struct LibTool {
    /// The name the file is called after (a Python identifier).
    pub id: String,
    /// Goes up by one on every save.
    pub revision: u32,
    /// Unix seconds of the last save.
    pub updated: u64,
    /// Environment variables the tool reads (names only).
    pub requires: Vec<String>,
    /// The tool itself (`origin` is always `None` here).
    pub def: ToolDef,
}

impl LibTool {
    pub fn hash(&self) -> String {
        hash(&self.def)
    }

    /// The copy a workflow gets: the code plus where it came from.
    pub fn snapshot(&self) -> ToolDef {
        let mut d = self.def.clone();
        d.origin = Some(ToolOrigin { library: self.id.clone(), version: self.revision, hash: self.hash() });
        d
    }
}

/// A short, stable fingerprint of what makes a tool what it is (description, parameters, return type and body;
/// trailing blanks do not count). FNV-1a, 64 bits: it is for noticing edits, not for security.
pub fn hash(t: &ToolDef) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    // the options count only when set, so the hash of a tool without them is what it always was
    let mut extra = String::new();
    for (n, d) in t.arg_docs.iter().filter(|(n, d)| !n.trim().is_empty() && !d.trim().is_empty()) {
        extra.push_str(&format!("arg {}: {}\n", n.trim(), d.trim()));
    }
    if t.reads_state {
        extra.push_str("reads_state\n");
    }
    if t.errors_to_model {
        extra.push_str("errors_to_model\n");
    }
    if !t.writes.trim().is_empty() {
        extra.push_str(&format!("writes {}\n", t.writes.trim()));
    }
    if t.artifact {
        extra.push_str("artifact\n");
    }
    if !t.models.trim().is_empty() {
        extra.push_str(&format!("models {}\n", t.models.trim_end()));
    }
    if t.is_async {
        extra.push_str("async\n");
    }
    let parts: Vec<&String> = if extra.is_empty() { vec![&t.description, &t.params, &t.returns, &t.code] } else { vec![&t.description, &t.params, &t.returns, &t.code, &extra] };
    for part in parts {
        for b in part.trim_end().bytes().chain(std::iter::once(0)) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{h:016x}")
}

/// The tool options of a project or library file, only those that are set (files of tools without them stay as they were).
pub fn options_to_json(t: &ToolDef) -> Vec<(&'static str, Value)> {
    let mut e = vec![];
    let docs: Vec<Value> = t
        .arg_docs
        .iter()
        .filter(|(n, d)| !n.trim().is_empty() && !d.trim().is_empty())
        .map(|(n, d)| obj(vec![("name", string(n.trim())), ("description", string(d.trim()))]))
        .collect();
    if !docs.is_empty() {
        e.push(("arg_docs", Value::Arr(docs)));
    }
    if t.reads_state {
        e.push(("reads_state", Value::Bool(true)));
    }
    if !t.writes.trim().is_empty() {
        e.push(("writes", string(t.writes.trim())));
    }
    if t.artifact {
        e.push(("artifact", Value::Bool(true)));
    }
    if !t.models.trim().is_empty() {
        e.push(("models", string(&t.models)));
    }
    if t.errors_to_model {
        e.push(("errors_to_model", Value::Bool(true)));
    }
    if t.is_async {
        e.push(("async", Value::Bool(true)));
    }
    e
}

/// Reads what `options_to_json` wrote.
pub fn options_from_json(v: &Value, t: &mut ToolDef) {
    t.arg_docs = v.get("arg_docs").map_or(&[][..], Value::arr).iter().map(|a| (a.s("name"), a.s("description"))).filter(|(n, _)| !n.is_empty()).collect();
    t.reads_state = v.get("reads_state").and_then(Value::bool) == Some(true);
    t.errors_to_model = v.get("errors_to_model").and_then(Value::bool) == Some(true);
    t.is_async = v.get("async").and_then(Value::bool) == Some(true);
    t.writes = v.s("writes");
    t.artifact = v.get("artifact").and_then(Value::bool) == Some(true);
    t.models = v.s("models");
}

/// The `origin` entry of a tool in a project file.
pub fn origin_to_json(o: &ToolOrigin) -> Value {
    obj(vec![("library", string(&o.library)), ("version", num(o.version)), ("hash", string(&o.hash))])
}

pub fn origin_from_json(v: Option<&Value>) -> Option<ToolOrigin> {
    let v = v?;
    let library = v.s("library");
    (!library.is_empty()).then(|| ToolOrigin { library, version: v.f("version", 1.0).max(1.0) as u32, hash: v.s("hash") })
}

/// The library folders of a configuration: the one in the settings folder (when there is one), then the user's.
pub fn dirs(config: &Config) -> Vec<PathBuf> {
    crate::config::config_dir().map(|d| d.join("tools")).into_iter().chain(config.tool_folders.iter().filter(|f| !f.trim().is_empty()).map(PathBuf::from)).collect()
}

#[derive(Debug, Default)]
pub struct Library {
    /// Folders, the first is where saves go. Empty (as in tests without a settings folder): memory only.
    pub dirs: Vec<PathBuf>,
    pub tools: Vec<LibTool>,
    /// Files that could not be read, for the page to say.
    pub problems: Vec<String>,
}

impl Library {
    pub fn load(dirs: Vec<PathBuf>) -> Library {
        let mut l = Library { dirs, tools: vec![], problems: vec![] };
        l.reload();
        l
    }

    /// Read every folder again. A tool of an earlier folder hides one of the same name in a later one.
    pub fn reload(&mut self) {
        self.tools.clear();
        self.problems.clear();
        for dir in self.dirs.clone() {
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            let mut files: Vec<PathBuf> = rd.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json") && p.is_file()).collect();
            files.sort();
            for f in files {
                match read_tool(&f) {
                    Ok(t) => {
                        if !self.tools.iter().any(|x| x.id == t.id) {
                            self.tools.push(t);
                        }
                    }
                    Err(e) => self.problems.push(format!("{}: {e}", f.display())),
                }
            }
        }
        self.tools.sort_by(|a, b| a.id.cmp(&b.id));
    }

    pub fn get(&self, id: &str) -> Option<&LibTool> {
        self.tools.iter().find(|t| t.id == id)
    }

    /// The tool of another name that `id` would share a file with on macOS and Windows: the same but for the case.
    pub fn same_file(&self, id: &str) -> Option<&LibTool> {
        if self.get(id).is_some() {
            return None;
        }
        self.tools.iter().find(|t| t.id.eq_ignore_ascii_case(id))
    }

    /// Save `def` under `id`: a new tool starts at revision 1, an existing one goes up by one. Returns the saved tool.
    pub fn save(&mut self, id: &str, def: &ToolDef, requires: &[String], now: u64) -> Result<LibTool, String> {
        if !is_ident(id) {
            return Err(format!("“{id}” is not a valid tool name (letters, digits and _, not starting with a digit)"));
        }
        let mut d = def.clone();
        d.origin = None;
        d.name = id.to_string();
        let revision = self.get(id).map_or(1, |t| t.revision + 1);
        let t = LibTool { id: id.to_string(), revision, updated: now, requires: requires.iter().map(|r| r.trim().to_string()).filter(|r| crate::env::valid_name(r)).collect(), def: d };
        self.put(t)
    }

    /// Store `t` exactly as it is (its revision and time too): what `save` ends with, and how a tool taken from a share
    /// file keeps its revision. `t.id` must be a valid name.
    pub fn put(&mut self, mut t: LibTool) -> Result<LibTool, String> {
        let id = t.id.clone();
        if !is_ident(&id) {
            return Err(format!("“{id}” is not a valid tool name (letters, digits and _, not starting with a digit)"));
        }
        if let Some(other) = self.same_file(&id) {
            return Err(format!("the library has a tool called {}: {id} differs only in upper and lower case, which is one file on macOS and Windows", other.id));
        }
        t.def.origin = None;
        t.def.name = id.clone();
        if let Some(dir) = self.dirs.first() {
            std::fs::create_dir_all(dir).map_err(|e| format!("couldn't create {}: {e}", dir.display()))?;
            let path = dir.join(format!("{id}.json"));
            crate::safefs::write_atomic(&path, crate::brand::keep_formats(json::to_string_pretty(&to_value(&t)), &path).as_bytes(), None).map_err(|e| format!("couldn't write {}: {e}", path.display()))?;
        }
        match self.tools.iter_mut().find(|x| x.id == id) {
            Some(slot) => *slot = t.clone(),
            None => {
                self.tools.push(t.clone());
                self.tools.sort_by(|a, b| a.id.cmp(&b.id));
            }
        }
        Ok(t)
    }

    /// A free id: `name`, else `name_2`, `name_3`, ...
    pub fn free_id(&self, name: &str) -> String {
        let base = if is_ident(name) { name.to_string() } else { "tool".to_string() };
        let mut id = base.clone();
        let mut k = 2;
        while self.tools.iter().any(|t| t.id.eq_ignore_ascii_case(&id)) {
            id = format!("{base}_{k}");
            k += 1;
        }
        id
    }

    /// Delete a tool's file in the first folder, the one saves go to. The other folders may be shared with a team, so
    /// nothing is deleted there: a tool that is only in one of them is an error, and one that was hidden by the deleted
    /// file is in the library from now on; its folder is returned. Workflows keep their copies.
    pub fn delete(&mut self, id: &str) -> Result<Option<PathBuf>, String> {
        let file = format!("{id}.json");
        let Some(own) = self.dirs.first() else {
            self.tools.retain(|t| t.id != id);
            return Ok(None);
        };
        let other = self.dirs[1..].iter().find(|d| d.join(&file).is_file()).cloned();
        let path = own.join(&file);
        match (path.is_file(), &other) {
            (true, _) => std::fs::remove_file(&path).map_err(|e| format!("couldn't delete {}: {e}", path.display()))?,
            (false, Some(dir)) => return Err(format!("{id} is in the library folder {}, which others may use: delete {file} there, or remove the folder from the list", dir.display())),
            (false, None) => {} // gone already
        }
        self.reload();
        Ok(other.filter(|_| self.get(id).is_some()))
    }
}

fn is_ident(s: &str) -> bool {
    let mut c = s.chars();
    c.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && c.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub fn to_value(t: &LibTool) -> Value {
    obj(vec![
        ("format", string("graphelier-tool")),
        ("revision", num(t.revision)),
        ("updated", num(t.updated as f64)),
        ("requires", Value::Arr(t.requires.iter().map(|r| string(r)).collect())),
        ("name", string(&t.def.name)),
        ("description", string(&t.def.description)),
        ("params", string(&t.def.params)),
        ("returns", string(&t.def.returns)),
        ("code", string(&t.def.code)),
    ]
    .into_iter()
    .chain(options_to_json(&t.def))
    .collect())
}

fn read_tool(path: &Path) -> Result<LibTool, String> {
    let text = crate::safefs::read_text(path).map_err(|e| e.to_string())?;
    let v = json::parse(&text).map_err(|e| format!("not valid JSON ({e})"))?;
    if !crate::brand::is_format(&v.s("format"), "tool") {
        return Err("not a Graphelier tool file".into());
    }
    let id = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    if !is_ident(&id) {
        return Err("the file name is not a valid tool name".into());
    }
    Ok(from_value(&id, &v))
}

/// A library tool from the object `to_value` wrote, under the name `id` (the caller checked it is a valid one).
pub fn from_value(id: &str, v: &Value) -> LibTool {
    let mut def = ToolDef { name: id.to_string(), description: v.s("description"), params: v.s("params"), returns: v.s("returns"), code: v.s("code"), ..Default::default() };
    options_from_json(v, &mut def);
    LibTool {
        id: id.to_string(),
        revision: v.f("revision", 1.0).max(1.0) as u32,
        updated: v.f("updated", 0.0) as u64,
        requires: v.get("requires").map_or(&[][..], Value::arr).iter().filter_map(|r| r.str().map(str::to_string)).collect(),
        def,
    }
}

pub fn valid_id(s: &str) -> bool {
    is_ident(s)
}

/// How a workflow's copy relates to its library entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// The copy is what the library has.
    UpToDate,
    /// The library moved on (to this revision); the copy was not edited.
    NewerInLibrary(u32),
    /// The copy was edited here; the library did not change.
    EditedHere,
    /// Both changed (the library is now at this revision).
    BothChanged(u32),
    /// The library has no such tool on this machine: the copy behaves as an ordinary tool.
    NotFound,
}

/// What a tool's origin names, as it is now: a tool of the library, or one of Graphelier's own templates
/// (`graphelier:run_shell`, see `tooltpl::SOURCE_PREFIX`).
#[derive(Clone, Debug)]
pub struct Source {
    pub revision: u32,
    /// The tool, with no origin and no name of the workflow's choosing.
    pub def: ToolDef,
    pub hash: String,
    /// A template of Graphelier, not an entry of the user's library.
    pub starter: bool,
}

impl Source {
    /// The copy a workflow gets: the code plus where it came from.
    pub fn snapshot(&self, id: &str) -> ToolDef {
        let mut d = self.def.clone();
        d.origin = Some(ToolOrigin { library: id.to_string(), version: self.revision, hash: self.hash.clone() });
        d
    }
}

/// The source `id` (the `library` of a `ToolOrigin`) names, `None` when this computer / this Graphelier does not have it.
pub fn source(lib: &Library, id: &str) -> Option<Source> {
    if crate::brand::starter_name(id).is_some() {
        let s = crate::tooltpl::starter(id)?;
        return Some(Source { revision: s.rev, def: s.def.clone(), hash: s.hash.clone(), starter: true });
    }
    let t = lib.get(id)?;
    Some(Source { revision: t.revision, def: t.def.clone(), hash: t.hash(), starter: false })
}

/// The state of `t`, or `None` for a tool with no origin.
pub fn state(t: &ToolDef, lib: &Library) -> Option<State> {
    let o = t.origin.as_ref()?;
    let Some(entry) = source(lib, &o.library) else { return Some(State::NotFound) };
    let edited = hash(t) != o.hash;
    let newer = entry.hash != o.hash;
    Some(match (edited, newer) {
        (false, false) => State::UpToDate,
        (false, true) => State::NewerInLibrary(entry.revision),
        (true, false) => State::EditedHere,
        (true, true) => State::BothChanged(entry.revision),
    })
}

/// The text a diff compares: every part of a tool, labelled.
pub fn flat(t: &ToolDef) -> String {
    format!("# description\n{}\n# parameters\n{}\n# returns\n{}\n# body\n{}\n", t.description.trim_end(), t.params.trim_end(), t.returns.trim_end(), t.code.trim_end())
}

/// A line diff of `old` against `new`: `(' ' | '-' | '+', line)`. Very long inputs are shown as a replacement.
pub fn diff(old: &str, new: &str) -> Vec<(char, String)> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    if a.len() > 1500 || b.len() > 1500 {
        return a.iter().map(|l| ('-', l.to_string())).chain(b.iter().map(|l| ('+', l.to_string()))).collect();
    }
    // longest common subsequence
    let mut t = vec![vec![0u32; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            t[i][j] = if a[i] == b[j] { t[i + 1][j + 1] + 1 } else { t[i + 1][j].max(t[i][j + 1]) };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = vec![];
    while i < a.len() && j < b.len() {
        if a[i] == b[j] {
            out.push((' ', a[i].to_string()));
            i += 1;
            j += 1;
        } else if t[i + 1][j] >= t[i][j + 1] {
            out.push(('-', a[i].to_string()));
            i += 1;
        } else {
            out.push(('+', b[j].to_string()));
            j += 1;
        }
    }
    out.extend(a[i..].iter().map(|l| ('-', l.to_string())));
    out.extend(b[j..].iter().map(|l| ('+', l.to_string())));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_options_round_trip_and_leave_the_hash_of_other_tools_alone() {
        let plain = ToolDef { name: "t".into(), description: "d".into(), params: "a: int".into(), returns: "str".into(), code: "return ''".into(), ..Default::default() };
        let mut rich = plain.clone();
        rich.arg_docs = vec![("a".into(), "how many".into())];
        rich.reads_state = true;
        rich.errors_to_model = true;
        rich.is_async = true;
        assert!(options_to_json(&plain).is_empty(), "a tool without options is written as before");
        assert_ne!(hash(&plain), hash(&rich));
        let only_async = ToolDef { is_async: true, ..plain.clone() };
        assert_ne!(hash(&plain), hash(&only_async), "turning a tool async is a change of the tool");
        // the old hash of a tool without options (the shipped-template table relies on it) is unchanged by the options code
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for part in [&plain.description, &plain.params, &plain.returns, &plain.code] {
            for b in part.trim_end().bytes().chain(std::iter::once(0)) {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
        }
        assert_eq!(hash(&plain), format!("{h:016x}"));
        let mut back = plain.clone();
        options_from_json(&obj(options_to_json(&rich)), &mut back);
        assert_eq!(back, rich);
        // project formats: the single file and the folder
        let mut g = crate::model::Graph::default();
        g.tools.push(rich.clone());
        let loaded = crate::project::from_json(&crate::project::to_json(&g, "x", "")).unwrap();
        assert_eq!(loaded.graph.tools, vec![rich.clone()]);
        let files = crate::projectdir::to_files(&g, "x", "").unwrap();
        assert_eq!(crate::projectdir::from_files(&mut |p| Ok(files.get(p).cloned())).unwrap().loaded.graph.tools, vec![rich]);
    }

    fn tool(name: &str, code: &str) -> ToolDef {
        ToolDef { name: name.into(), description: "Reads a thing".into(), params: "path: str".into(), returns: "str".into(), code: code.into(), origin: None,
        ..Default::default()
    }
    }

    fn scratch(tag: &str) -> PathBuf {
        let p = crate::safefs::test_dir().join(format!("toollib-{tag}"));
        let _ = std::fs::remove_dir_all(&p);
        p
    }

    #[test]
    fn the_hash_ignores_trailing_blanks_and_changes_with_any_part() {
        let a = tool("t", "return 1");
        assert_eq!(hash(&a), hash(&tool("t", "return 1\n\n")));
        assert_eq!(hash(&a), hash(&tool("other_name", "return 1")), "the name is not part of the content");
        for edit in [|t: &mut ToolDef| t.code = "return 2".into(), |t: &mut ToolDef| t.description.push('!'), |t: &mut ToolDef| t.params = "p: int".into(), |t: &mut ToolDef| t.returns = "int".into()] {
            let mut b = a.clone();
            edit(&mut b);
            assert_ne!(hash(&a), hash(&b));
        }
        assert_eq!(hash(&a).len(), 16);
    }

    #[test]
    fn saving_bumps_the_revision_writes_one_file_and_a_reload_reads_it_back() {
        let dir = scratch("save");
        let mut lib = Library::load(vec![dir.clone()]);
        let v1 = lib.save("read_it", &tool("whatever", "return 1"), &["FOO_DIR".into(), "bad name".into()], 100).unwrap();
        assert_eq!((v1.revision, v1.def.name.as_str(), v1.requires.clone()), (1, "read_it", vec!["FOO_DIR".to_string()]));
        let v2 = lib.save("read_it", &tool("read_it", "return 2"), &[], 200).unwrap();
        assert_eq!((v2.revision, v2.updated), (2, 200));
        assert!(dir.join("read_it.json").is_file() && !dir.join("read_it.json.tmp").exists());
        let again = Library::load(vec![dir.clone()]);
        assert_eq!(again.tools, vec![v2]);
        assert!(lib.save("not valid", &tool("x", ""), &[], 1).is_err());
        assert_eq!(lib.free_id("read_it"), "read_it_2");
        assert_eq!(lib.free_id("fresh"), "fresh");
        // a name that differs only in case would write over the file on macOS and Windows
        assert!(lib.save("Read_It", &tool("x", "return 3"), &[], 300).unwrap_err().contains("read_it"));
        assert_eq!(lib.free_id("Read_It"), "Read_It_2");
        assert_eq!(Library::load(vec![dir.clone()]).get("read_it").unwrap().def.code, "return 2");
        lib.delete("read_it").unwrap();
        assert!(!dir.join("read_it.json").exists() && lib.get("read_it").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn deleting_a_tool_leaves_the_other_folders_alone() {
        let (own, team) = (scratch("own"), scratch("team"));
        Library::load(vec![team.clone()]).save("both", &tool("both", "return 'team'"), &[], 1).unwrap();
        Library::load(vec![team.clone()]).save("theirs", &tool("theirs", "return 1"), &[], 1).unwrap();
        Library::load(vec![own.clone()]).save("both", &tool("both", "return 'own'"), &[], 1).unwrap();
        let mut lib = Library::load(vec![own.clone(), team.clone()]);
        assert_eq!(lib.get("both").unwrap().def.code, "return 'own'");
        assert_eq!(lib.delete("both").unwrap(), Some(team.clone()), "the team's tool is back");
        assert_eq!(lib.get("both").unwrap().def.code, "return 'team'");
        for id in ["both", "theirs"] {
            assert!(lib.delete(id).unwrap_err().contains(&team.display().to_string()));
            assert!(team.join(format!("{id}.json")).is_file() && lib.get(id).is_some());
        }
    }

    #[test]
    fn an_earlier_folder_wins_and_a_broken_file_is_reported_not_fatal() {
        let (a, b) = (scratch("first"), scratch("second"));
        let mut one = Library::load(vec![a.clone()]);
        one.save("shared", &tool("shared", "return 'a'"), &[], 1).unwrap();
        let mut two = Library::load(vec![b.clone()]);
        two.save("shared", &tool("shared", "return 'b'"), &[], 1).unwrap();
        two.save("only_b", &tool("only_b", "return 'b'"), &[], 1).unwrap();
        std::fs::write(b.join("broken.json"), "{ nope").unwrap();
        std::fs::write(b.join("foreign.json"), r#"{"format":"something-else"}"#).unwrap();
        let both = Library::load(vec![a.clone(), b.clone()]);
        assert_eq!(both.get("shared").unwrap().def.code, "return 'a'");
        assert!(both.get("only_b").is_some());
        assert_eq!(both.problems.len(), 2, "{:?}", both.problems);
        let _ = (std::fs::remove_dir_all(&a), std::fs::remove_dir_all(&b));
    }

    #[test]
    fn the_state_of_a_copy_comes_from_three_things() {
        let mut lib = Library::load(vec![]);
        let v1 = lib.save("t", &tool("t", "return 1"), &[], 1).unwrap();
        let mut copy = v1.snapshot();
        assert_eq!(state(&copy, &lib), Some(State::UpToDate));
        assert_eq!(state(&tool("t", "x"), &lib), None, "no origin, no state");
        // edited here
        copy.code = "return 'mine'".into();
        assert_eq!(state(&copy, &lib), Some(State::EditedHere));
        // the library moves on as well
        let v2 = lib.save("t", &tool("t", "return 2"), &[], 2).unwrap();
        assert_eq!(state(&copy, &lib), Some(State::BothChanged(2)));
        // an untouched copy only sees the newer revision
        assert_eq!(state(&v1.snapshot(), &lib), Some(State::NewerInLibrary(2)));
        // taking the library's version makes it current
        assert_eq!(state(&v2.snapshot(), &lib), Some(State::UpToDate));
        // saving the copy as a new revision makes it current too
        let v3 = lib.save("t", &copy, &[], 3).unwrap();
        assert_eq!(state(&v3.snapshot(), &lib), Some(State::UpToDate));
        // a library without the tool
        assert_eq!(state(&copy, &Library::load(vec![])), Some(State::NotFound));
        // saving a copy with the same content again changes only the revision, not the hash
        assert_eq!(v3.hash(), hash(&copy));
    }

    #[test]
    fn the_diff_shows_removed_added_and_kept_lines() {
        let d = diff("a\nb\nc\n", "a\nx\nc\nd\n");
        assert_eq!(d, vec![(' ', "a".to_string()), ('-', "b".to_string()), ('+', "x".to_string()), (' ', "c".to_string()), ('+', "d".to_string())]);
        assert!(diff("same\n", "same\n").iter().all(|(c, _)| *c == ' '));
        let (mut old, mut new) = (tool("t", "return 1"), tool("t", "return 2"));
        old.description = "A".into();
        new.description = "A".into();
        let d = diff(&flat(&old), &flat(&new));
        assert_eq!(d.iter().filter(|(c, _)| *c != ' ').count(), 2, "{d:?}");
    }
}
