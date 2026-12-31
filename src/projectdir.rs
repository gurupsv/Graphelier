//! The project folder (`graphelier-project` v2): a workflow as a folder you can edit by hand, commit and run.
//!
//! ```text
//! my-workflow/
//!   graphelier.workflow.json     the definition: settings, env names, state, tools, nodes, edges
//!   graphelier.layout.json       canvas positions only (the runner never reads it)
//!   graphelier.workflow.schema.json   JSON Schema for editors (written by Graphelier, not read back)
//!   prompts/<ident>.system.md    long or multi-line text fields: system, prompt, router, question
//!   notes/<ident>.md
//!   nodes/<ident>.py             body of a Tool node
//!   tools/<name>.py              body of a workflow tool (signature stays in the definition)
//! ```
//!
//! Nodes are addressed by `ident` in edges (ids are an in-app detail). A text field in the definition is
//! either a string or `{"file": "prompts/x.md"}`; the writer externalises everything multi-line or long, the
//! reader accepts both anywhere. Output is deterministic (fixed key order, LF, one trailing newline per text
//! file) so a canvas drag only changes `graphelier.layout.json` and a prompt edit only changes that prompt file.
//!
//! `to_files` / `from_files` are pure (a map of relative path -> text), so they are testable without a disk;
//! `read_dir` / `write_dir` are the thin file system layer. Secrets never appear: `env::to_json(.., false)`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use egui::pos2;

use crate::env;
use crate::brand::{self, Names};
use crate::json::{self, num, obj, string, Value};
use crate::model::{Edge, EdgeKind, Graph, Kind, Node, NodeCfg, Rule, Settings, ToolDef};
use crate::project::{self, Loaded};

pub const VERSION: u32 = 2;
/// The runtime (`graphelier_run.py`) a definition needs at least. Bump it, together with the runtime's own
/// version, whenever a change to the definition's meaning needs a newer runtime.
pub const RUNTIME: u32 = 66;
/// The first runtime that knows the `GRAPHLR_` names of variables.
const GRAPHLR_RUNTIME: u32 = 60;
/// The first runtime that holds a run to the workflow's `max_concurrency` and a history to its token limit.
const LIMITS_RUNTIME: u32 = 64;
/// The first runtime that takes `state.get("key")` in an expression for the method call it is.
const GET_RUNTIME: u32 = 66;
/// The names a new folder gets (`brand::WRITE`), for the tests.
#[cfg(test)]
pub const MANIFEST: &str = "graphelier.workflow.json";
#[cfg(test)]
pub const LAYOUT: &str = "graphelier.layout.json";
const SCHEMA: &str = include_str!("../schemas/graphelier.workflow.schema.json");
/// A text field longer than this (or with a line break) goes to its own file.
const INLINE_MAX: usize = 100;

/// Relative path (always `/`) -> file text.
pub type Files = BTreeMap<String, String>;

/// What `from_files` read: the workflow, and every file it came from (raw, for change detection).
pub struct Opened {
    pub loaded: Loaded,
    pub files: Files,
    /// The names the folder uses: a Save keeps them.
    pub names: &'static Names,
}

/// Cfg fields whose text may live in a file, with the file each one gets (`{}` is the node key).
const TEXT_FIELDS: [(&str, &str); 6] = [
    ("system_prompt", "prompts/{}.system.md"),
    ("prompt", "prompts/{}.prompt.md"),
    ("router_prompt", "prompts/{}.router.md"),
    ("question", "prompts/{}.question.md"),
    ("notes", "notes/{}.md"),
    ("code", "nodes/{}.py"),
];

fn safe(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' || c == '-' { c } else { '_' }).collect();
    if s.is_empty() {
        "_".into()
    } else {
        s
    }
}

fn needs_file(s: &str) -> bool {
    s.contains('\n') || s.chars().count() > INLINE_MAX
}

/// Text file content for a value: always one trailing newline more than the value has, so reading (which drops
/// exactly one) gives the value back, also when it ends in a line break itself.
fn file_text(value: &str) -> String {
    format!("{value}\n")
}

fn normalise(text: &str) -> String {
    let t = text.replace("\r\n", "\n");
    t.strip_suffix('\n').unwrap_or(&t).to_string()
}

fn put(files: &mut Files, path: String, value: &str) -> Result<Value, String> {
    let content = file_text(value);
    if files.get(&path).is_some_and(|c| *c != content) {
        return Err(format!("two fields want the file {path}: rename one of the nodes or tools"));
    }
    files.insert(path.clone(), content);
    Ok(obj(vec![("file", string(&path))]))
}

fn entries(v: &Value) -> &[(String, Value)] {
    match v {
        Value::Obj(kv) => kv,
        _ => &[],
    }
}

// ---- writing -----------------------------------------------------------------------------------

fn cfg_value(c: &NodeCfg, key: &str, files: &mut Files) -> Result<Option<Value>, String> {
    let full = project::cfg_json(c);
    let absent = project::cfg_json(&project::cfg_from(&Value::Obj(vec![])));
    let mut out = vec![];
    for (k, v) in entries(&full) {
        if absent.get(k) == Some(v) {
            continue; // what the reader gives for a missing key
        }
        let v = match (TEXT_FIELDS.iter().find(|(f, _)| f == k), v) {
            (Some((_, pattern)), Value::Str(s)) if !s.is_empty() && (*k == "code" || needs_file(s)) => put(files, pattern.replace("{}", &safe(key)), s)?,
            _ => v.clone(),
        };
        out.push((k.clone(), v));
    }
    Ok((!out.is_empty()).then_some(Value::Obj(out)))
}

fn tool_value(t: &ToolDef, files: &mut Files) -> Result<Value, String> {
    let n = safe(&t.name);
    let description = if needs_file(&t.description) { put(files, format!("tools/{n}.description.md"), &t.description)? } else { string(&t.description) };
    let code = if t.code.is_empty() { string("") } else { put(files, format!("tools/{n}.py"), &t.code)? };
    let mut e = vec![("name", string(&t.name)), ("description", description), ("params", string(&t.params)), ("returns", string(&t.returns)), ("code", code)];
    if let Some(o) = &t.origin {
        e.push(("origin", crate::toollib::origin_to_json(o)));
    }
    e.extend(crate::toollib::options_to_json(t));
    Ok(obj(e))
}

/// Every file of the project: definition, layout, schema and the text files they refer to.
/// Refuses imported graphs (their code lives in the Python source) and nodes that share a name.
pub fn to_files(g: &Graph, name: &str, workspace: &str) -> Result<Files, String> {
    to_files_as(g, name, workspace, brand::WRITE)
}

/// The schema file of a folder that uses `names`.
pub fn schema(names: &Names) -> String {
    let new = &brand::GRAPHELIER;
    SCHEMA.replace(new.schema, names.schema).replace(new.project_format, names.project_format).replace(new.runner_module, names.runner_module)
}

/// The oldest runner this definition works with: an older one does not know the `GRAPHLR_` names of variables, would
/// run without the workflow's parallel limit or a node's history token limit, would misread `state.get(..)`, and one from before the app's new name cannot read a subgraph saved
/// under the new names.
fn needed_runtime(g: &Graph, names: &Names) -> u32 {
    let new_child = |path: &str| {
        let at = crate::model::subgraph_dir(g.base_dir.as_deref(), path);
        let dir = if brand::is_manifest(&at) { folder_of(&at) } else { at.clone() };
        Names::in_dir(&dir) == Some(&brand::GRAPHELIER)
            || (at.is_file() && crate::safefs::read_text(&at).ok().and_then(|t| json::parse(&t).ok()).is_some_and(|v| v.s("format").starts_with("graphelier-")))
    };
    let calls_get = |n: &crate::model::Node| {
        let mut expressions = n.rules.iter().filter_map(|r| r.expr.as_deref()).chain(n.cfg.updates.iter().map(|(_, e)| e.as_str())).chain([n.cfg.map_payload.as_str()]);
        expressions.any(|e| e.contains("state.get("))
    };
    if g.nodes.iter().any(calls_get) {
        return names.runtime.max(GET_RUNTIME);
    }
    if g.settings.max_concurrency > 0 || g.nodes.iter().any(|n| n.cfg.keep_history_tokens > 0) {
        return names.runtime.max(LIMITS_RUNTIME);
    }
    if g.env.iter().any(|v| v.name.trim().starts_with("GRAPHLR_")) {
        return names.runtime.max(GRAPHLR_RUNTIME);
    }
    let new = g.nodes.iter().any(|n| n.kind == Kind::Subgraph && !n.cfg.subgraph.trim().is_empty() && new_child(n.cfg.subgraph.trim()));
    if new { names.runtime.max(brand::GRAPHELIER.runtime) } else { names.runtime }
}

/// The name each node is written under, in node order: its ident (its kind when it has none), with a number added to
/// one already taken.
pub fn node_keys(g: &Graph) -> Vec<String> {
    let mut keys: Vec<String> = vec![];
    for n in &g.nodes {
        let base = key_base(n);
        let mut k = base.clone();
        let mut i = 2;
        while keys.contains(&k) {
            k = format!("{base}_{i}");
            i += 1;
        }
        keys.push(k);
    }
    keys
}

fn key_base(n: &Node) -> String {
    if n.ident.trim().is_empty() {
        n.kind.key().to_string()
    } else {
        n.ident.clone()
    }
}

/// `to_files` for a folder that uses `names`.
pub fn to_files_as(g: &Graph, name: &str, workspace: &str, names: &Names) -> Result<Files, String> {
    if g.provenance.is_some() {
        return Err("a graph imported from Python can't be saved as a project folder: its code stays in the .py file".into());
    }
    // Start / End may share a name: they are told apart by the number. Any other shared name is refused.
    let shared = g.nodes.iter().zip(node_keys(g)).find(|(n, k)| !matches!(n.kind, Kind::Start | Kind::End) && *k != key_base(n));
    if let Some((n, _)) = shared {
        return Err(format!("two nodes are named “{}”: give each node its own name", key_base(n)));
    }
    let files = files_of(g, name, workspace, names)?;
    if let Some((a, b)) = same_but_for_case(&files) {
        return Err(format!("{a} and {b} are one file on macOS and Windows: rename one of the nodes or tools, so that they differ in more than upper and lower case"));
    }
    Ok(files)
}

/// Two paths that differ only in case: where the file system ignores case, writing one would replace the other.
fn same_but_for_case(files: &Files) -> Option<(&str, &str)> {
    let mut seen: BTreeMap<String, &str> = BTreeMap::new();
    files.keys().find_map(|path| seen.insert(path.to_ascii_lowercase(), path).map(|other| (other, path.as_str())))
}

/// The files of a graph for a comparison only (`Folder::merge` of a single-file workflow): nodes that share a name
/// are numbered instead of refused. The schema is left out, as it is only ever written.
pub fn parts(g: &Graph, name: &str, workspace: &str) -> Result<Files, String> {
    let mut files = files_of(g, name, workspace, brand::WRITE)?;
    files.remove(brand::WRITE.schema);
    Ok(files)
}

fn files_of(g: &Graph, name: &str, workspace: &str, names: &Names) -> Result<Files, String> {
    let mut files = Files::new();
    let keys = node_keys(g);
    let key_of = |id| g.nodes.iter().position(|n| n.id == id).map(|i| keys[i].clone());

    let mut nodes = vec![];
    for (n, key) in g.nodes.iter().zip(&keys) {
        let mut v = vec![("ident", string(key)), ("kind", string(n.kind.key())), ("name", string(&n.name))];
        if !n.rules.is_empty() {
            let rules = n.rules.iter().map(|r| obj(vec![("name", string(&r.name)), ("expr", r.expr.as_deref().map_or(Value::Null, string))])).collect();
            v.push(("rules", Value::Arr(rules)));
        }
        if let Some(c) = cfg_value(&n.cfg, key, &mut files)? {
            v.push(("cfg", c));
        }
        nodes.push(obj(v));
    }
    let mut edges = vec![];
    for e in &g.edges {
        let (Some(from), Some(to)) = (key_of(e.from), key_of(e.to)) else { continue };
        let mut v = vec![("from", string(&from)), ("to", string(&to))];
        if e.port != 0 {
            v.insert(1, ("port", num(e.port as f64)));
        }
        if e.to_port != 0 {
            v.push(("to_port", num(e.to_port as f64)));
        }
        if e.kind != EdgeKind::Static {
            v.push(("kind", string(project::edge_kind_key(e.kind))));
        }
        edges.push(obj(v));
    }
    let mut tools = vec![];
    for t in &g.tools {
        tools.push(tool_value(t, &mut files)?);
    }
    let description = if needs_file(&g.settings.description) { put(&mut files, "description.md".into(), &g.settings.description)? } else { string(&g.settings.description) };
    let shared = &g.settings.shared_prompt;
    let shared_prompt = match shared.as_str() {
        "" => None,
        s if needs_file(s) => Some(put(&mut files, "prompts/shared_instructions.md".into(), s)?),
        s => Some(string(s)),
    };
    let mut manifest = obj(vec![
        ("$schema", string(&format!("./{}", names.schema))),
        ("format", string(names.project_format)),
        ("version", num(VERSION)),
        ("runtime", num(needed_runtime(g, names))),
        ("name", string(name)),
        ("workspace", string(workspace)),
        (
            "settings",
            obj(vec![
                ("checkpointer", Value::Bool(g.settings.checkpointer)),
                ("recursion_limit", num(g.settings.recursion_limit)),
                ("description", description),
                ("default_model", string(&g.settings.default_model)),
            ]
            .into_iter()
            .chain((g.settings.max_concurrency > 0).then(|| ("max_concurrency", num(g.settings.max_concurrency))))
            .chain(g.settings.package_tools.then(|| ("tool_source", string("package"))))
            .chain(g.settings.left_to_right.then(|| ("layout", string("left-to-right"))))
            .chain((!g.settings.version.trim().is_empty()).then(|| ("version", string(g.settings.version.trim()))))
            .chain((!g.settings.chat_input.is_empty()).then(|| ("chat_input", string(&g.settings.chat_input))))
            .chain((!g.settings.chat_output.is_empty()).then(|| ("chat_output", string(&g.settings.chat_output))))
            .chain((!g.settings.chat_memory.is_empty()).then(|| ("chat_memory", string(&g.settings.chat_memory))))
            .chain((!g.settings.shared_prompt_file.is_empty()).then(|| ("shared_prompt_file", string(&g.settings.shared_prompt_file))))
            .chain(shared_prompt.map(|v| ("shared_prompt", v)))
            .collect()),
        ),
        ("env", env::to_json(&g.env, false)),
        ("state", Value::Obj(g.state_fields.iter().map(|(k, t)| (k.clone(), string(t))).collect())),
        ("tools", Value::Arr(tools)),
        ("nodes", Value::Arr(nodes)),
        ("edges", Value::Arr(edges)),
    ]);
    crate::mcp::put(&mut manifest, &g.mcp_servers);
    let layout = obj(vec![
        ("format", string(names.layout_format)),
        ("version", num(1)),
        (
            "nodes",
            Value::Obj(g.nodes.iter().zip(&keys).map(|(n, k)| (k.clone(), Value::Arr(vec![num(n.pos.x.round() as f64), num(n.pos.y.round() as f64)]))).collect()),
        ),
    ]);
    files.insert(names.manifest.into(), json::to_string_pretty(&manifest));
    files.insert(names.layout.into(), json::to_string_pretty(&layout));
    files.insert(names.schema.into(), schema(names));
    Ok(files)
}

// ---- reading -----------------------------------------------------------------------------------

/// A file name inside the project: relative, `/` separated, no `..`.
fn check_path(p: &str) -> Result<(), String> {
    let bad = p.is_empty() || p.starts_with('/') || p.contains('\\') || p.contains(':') || p.split('/').any(|s| s.is_empty() || s == "." || s == "..");
    if bad {
        Err(format!("“{p}” is not a path inside the project folder"))
    } else {
        Ok(())
    }
}

/// Folders a `{"file": ..}` reference may point into: the ones Graphelier writes its own text files to.
const REF_DIRS: [&str; 4] = ["prompts", "notes", "nodes", "tools"];

/// A file a text field may refer to: a path inside the project (`check_path`) that is in one of Graphelier's own text
/// folders (or `description.md`), with no hidden segment (`.env`, `.git`, `.relay`) and no key / certificate name.
/// Without this a manifest could pull `.env` into a prompt, or name an ordinary project file so that Save removes it.
fn check_ref(p: &str) -> Result<(), String> {
    check_path(p)?;
    let parts: Vec<&str> = p.split('/').collect();
    let base = parts[parts.len() - 1].to_lowercase();
    let secret = base.starts_with("id_rsa") || base.starts_with("id_ed25519") || base.ends_with(".pem") || base.ends_with(".key");
    let place = p == "description.md" || (parts.len() >= 2 && REF_DIRS.contains(&parts[0]));
    if !place || parts.iter().any(|s| s.starts_with('.')) || secret {
        return Err(format!("“{p}” can't be used as a text file: only files under prompts/, notes/, nodes/ and tools/ (and description.md) can"));
    }
    Ok(())
}

/// The files of an opened project that Graphelier itself would write for it: the only ones a Save may later delete.
/// A file a manifest merely refers to under another name is read, but never owned.
pub fn owned_of(o: &Opened) -> BTreeSet<String> {
    let canonical = to_files_as(&o.loaded.graph, &o.loaded.name, o.loaded.workspace.as_deref().unwrap_or(""), o.names).map(|f| f.into_keys().collect::<BTreeSet<_>>()).unwrap_or_default();
    o.files.keys().filter(|k| canonical.contains(*k)).cloned().collect()
}

struct Reader<'a> {
    read: &'a mut dyn FnMut(&str) -> Result<Option<String>, String>,
    files: Files,
}

impl Reader<'_> {
    fn file(&mut self, path: &str, what: &str) -> Result<String, String> {
        check_ref(path).map_err(|e| format!("{what}: {e}"))?;
        match (self.read)(path).map_err(|e| format!("{what}: {e}"))? {
            Some(t) => {
                self.files.insert(path.to_string(), t.clone());
                Ok(normalise(&t))
            }
            None => Err(format!("{what}: the file {path} does not exist")),
        }
    }

    /// A text field: a string, `{"file": ..}`, or absent (`default`).
    fn text(&mut self, v: Option<&Value>, what: &str, default: &str) -> Result<String, String> {
        match v {
            None | Some(Value::Null) => Ok(default.to_string()),
            Some(Value::Str(s)) => Ok(s.clone()),
            Some(o @ Value::Obj(_)) => match o.get("file").and_then(Value::str) {
                Some(p) => self.file(p, what),
                None => Err(format!("{what} must be text or {{\"file\": \"…\"}}")),
            },
            Some(_) => Err(format!("{what} must be text or {{\"file\": \"…\"}}")),
        }
    }
}

/// Read a project through `read` (relative path -> text, `None` when the file does not exist).
pub fn from_files(read: &mut dyn FnMut(&str) -> Result<Option<String>, String>) -> Result<Opened, String> {
    let mut r = Reader { read, files: Files::new() };
    let mut found = vec![];
    for n in brand::ALL {
        if let Some(text) = (r.read)(n.manifest)? {
            found.push((n, text));
        }
    }
    let both = found.len() > 1;
    let (names, text) = found.into_iter().next().ok_or_else(|| format!("there is no {} in this folder", brand::WRITE.manifest))?;
    let manifest = names.manifest;
    r.files.insert(manifest.into(), text.clone());
    let v = json::parse(&text).map_err(|e| format!("{manifest} is not valid JSON ({e})"))?;
    if !brand::is_format(&v.s("format"), "project") {
        return Err(format!("{manifest} is not a Graphelier project (expected \"format\": \"{}\")", names.project_format));
    }
    let version = v.f("version", 0.0) as u32;
    if version == 0 || version > VERSION {
        return Err(format!("unsupported project version {version} (this build reads version {VERSION})"));
    }
    let runtime = v.f("runtime", 1.0) as u32;
    if runtime > RUNTIME {
        return Err(format!("this project needs runtime {runtime}, this Graphelier writes runtime {RUNTIME}: update Graphelier"));
    }
    let mut g = Graph::default();
    let mut warnings = vec![];
    if both {
        warnings.push(format!("this folder holds {} and {}: {manifest} is used", brand::GRAPHELIER.manifest, brand::RELAY.manifest));
    }

    if let Some(s) = v.get("settings") {
        let d = Settings::default();
        let description = r.text(s.get("description"), "settings.description", "")?;
        let shared_prompt = r.text(s.get("shared_prompt"), "settings.shared_prompt", "")?;
        g.settings = Settings {
            checkpointer: s.b("checkpointer"),
            recursion_limit: s.f("recursion_limit", d.recursion_limit as f64).clamp(1.0, 10_000.0) as u32,
            max_concurrency: s.f("max_concurrency", 0.0).clamp(0.0, 10_000.0) as u32,
            description,
            default_model: s.get("default_model").and_then(Value::str).map_or(d.default_model, str::to_string),
            package_tools: s.s("tool_source") == "package",
            left_to_right: s.s("layout") == "left-to-right",
            version: s.s("version"),
            chat_input: s.s("chat_input"),
            chat_output: s.s("chat_output"),
            chat_memory: s.s("chat_memory"),
            shared_prompt_file: s.s("shared_prompt_file"),
            shared_prompt,
        };
    }
    g.env = env::from_json(v.get("env"));
    g.mcp_servers = crate::mcp::list_from_json(v.get("mcp_servers"));
    g.state_fields = match v.get("state") {
        Some(Value::Obj(kv)) => kv.iter().map(|(k, t)| (k.clone(), t.str().unwrap_or("").to_string())).filter(|(k, _)| !k.is_empty()).collect(),
        Some(a @ Value::Arr(_)) => a.arr().iter().map(|f| (f.s("name"), f.s("type"))).filter(|(k, _)| !k.is_empty()).collect(),
        _ => vec![],
    };
    for (i, t) in v.get("tools").map_or(&[][..], Value::arr).iter().enumerate() {
        let name = t.s("name");
        if name.trim().is_empty() {
            return Err(format!("tool #{} has no \"name\"", i + 1));
        }
        let what = |f: &str| format!("tool “{name}” {f}");
        let mut def = ToolDef {
            description: r.text(t.get("description"), &what("description"), "")?,
            params: t.s("params"),
            returns: t.s("returns"),
            code: r.text(t.get("code"), &what("code"), "")?,
            origin: crate::toollib::origin_from_json(t.get("origin")),
            name: name.clone(),
            ..Default::default()
        };
        crate::toollib::options_from_json(t, &mut def);
        g.tools.push(def);
    }
    crate::tooltpl::adopt(&mut g.tools);

    let known_cfg: BTreeSet<String> = entries(&project::cfg_json(&NodeCfg::default())).iter().map(|(k, _)| k.clone()).collect();
    let mut idents: Vec<String> = vec![];
    for (i, n) in v.get("nodes").map_or(&[][..], Value::arr).iter().enumerate() {
        let ident = n.s("ident");
        if ident.trim().is_empty() {
            return Err(format!("node #{} has no \"ident\"", i + 1));
        }
        if idents.contains(&ident) {
            return Err(format!("two nodes are named “{ident}”"));
        }
        let kind_key = n.s("kind");
        let Some(kind) = Kind::from_key(&kind_key) else {
            return Err(format!("node “{ident}”: unknown kind “{kind_key}”"));
        };
        let rules = n
            .get("rules")
            .map_or(&[][..], Value::arr)
            .iter()
            .map(|x| Rule { name: x.s("name"), expr: x.get("expr").and_then(Value::str).map(str::to_string) })
            .collect();
        let mut cfg_fields = vec![];
        for (k, x) in n.get("cfg").map_or(&[][..], entries) {
            if !known_cfg.contains(k) {
                warnings.push(format!("node “{ident}”: unknown setting “{k}” ignored"));
                continue;
            }
            if TEXT_FIELDS.iter().any(|(f, _)| f == k) {
                let t = r.text(Some(x), &format!("node “{ident}” {k}"), "")?;
                cfg_fields.push((k.clone(), Value::Str(t)));
            } else {
                cfg_fields.push((k.clone(), x.clone()));
            }
        }
        let name = Some(n.s("name")).filter(|s| !s.is_empty()).unwrap_or_else(|| ident.clone());
        g.restore_node(Node { id: (i + 1) as u32, kind, name, ident: ident.clone(), pos: pos2(0.0, 0.0), rules, cfg: project::cfg_from(&Value::Obj(cfg_fields)) });
        idents.push(ident);
    }
    let id_of = |ident: &str| idents.iter().position(|x| x == ident).map(|p| (p + 1) as u32);
    for (i, e) in v.get("edges").map_or(&[][..], Value::arr).iter().enumerate() {
        let (from_s, to_s) = (e.s("from"), e.s("to"));
        let (Some(from), Some(to)) = (id_of(&from_s), id_of(&to_s)) else {
            let missing = if id_of(&from_s).is_none() { &from_s } else { &to_s };
            return Err(format!("edge #{} ({from_s} -> {to_s}): there is no node named “{missing}”", i + 1));
        };
        let kind = match e.s("kind").as_str() {
            "" | "static" => EdgeKind::Static,
            "join" => EdgeKind::Join,
            "dynamic" => EdgeKind::Dynamic,
            other => return Err(format!("edge #{} ({from_s} -> {to_s}): unknown kind “{other}”", i + 1)),
        };
        let edge = Edge { from, port: e.f("port", 0.0).max(0.0) as usize, to, to_port: e.f("to_port", 0.0).max(0.0) as usize, kind };
        if g.out_port(edge.from, edge.port).is_some() && g.in_port(edge.to, edge.to_port).is_some() {
            g.edges.push(edge);
        } else {
            warnings.push(format!("edge #{} ({from_s} -> {to_s}) uses a port the node does not have and was skipped", i + 1));
        }
    }

    // Positions: from the layout file; nodes it does not know (added by hand) get an automatic place.
    let mut placed: Vec<bool> = vec![false; g.nodes.len()];
    if let Some(t) = (r.read)(names.layout)? {
        r.files.insert(names.layout.into(), t.clone());
        match json::parse(&t) {
            Ok(l) => {
                for (i, key) in idents.iter().enumerate() {
                    let xy = l.get("nodes").and_then(|m| m.get(key)).map(Value::arr).unwrap_or(&[]);
                    if let (Some(x), Some(y)) = (xy.first().and_then(Value::num), xy.get(1).and_then(Value::num)) {
                        g.nodes[i].pos = pos2(x as f32, y as f32);
                        placed[i] = true;
                    }
                }
            }
            Err(e) => warnings.push(format!("{} ignored ({e}): the nodes were laid out again", names.layout)),
        }
    }
    if placed.iter().any(|p| !p) {
        let known: Vec<_> = g.nodes.iter().map(|n| n.pos).collect();
        crate::layout::auto_layout(&mut g);
        for (i, n) in g.nodes.iter_mut().enumerate() {
            if placed[i] {
                n.pos = known[i];
            }
        }
    }

    let workspace = Some(v.s("workspace")).filter(|w| !w.is_empty());
    let name = Some(v.s("name")).filter(|w| !w.is_empty()).unwrap_or_else(|| "Untitled workflow".into());
    warnings.extend(g.tools.iter().filter_map(ToolDef::outdated_warning));
    Ok(Opened { loaded: Loaded { graph: g, name, workspace, warnings }, files: r.files, names })
}

// ---- the file system ---------------------------------------------------------------------------

/// The project folder for `path`: the folder itself, or the manifest inside it.
pub fn folder_of(path: &Path) -> PathBuf {
    if path.is_file() || brand::is_manifest(path) {
        path.parent().filter(|p| !p.as_os_str().is_empty()).map_or_else(|| PathBuf::from("."), Path::to_path_buf)
    } else {
        path.to_path_buf()
    }
}

/// Is `dir` a Graphelier project folder?
pub fn is_project(dir: &Path) -> bool {
    Names::in_dir(dir).is_some()
}

/// The definition file of the project in `dir`; where a new one would go when there is none.
pub fn manifest_in(dir: &Path) -> PathBuf {
    dir.join(Names::in_dir(dir).unwrap_or(brand::WRITE).manifest)
}

/// The most a project folder may hold in text altogether.
const MAX_PROJECT: u64 = 64 << 20;

pub fn read_dir(dir: &Path) -> Result<Opened, String> {
    let root = dir.canonicalize().map_err(|e| format!("couldn't open {}: {e}", dir.display()))?;
    let mut total = 0u64;
    let mut read = |rel: &str| -> Result<Option<String>, String> {
        let p = root.join(rel);
        if !p.exists() {
            return Ok(None);
        }
        let real = p.canonicalize().map_err(|e| format!("couldn't read {rel}: {e}"))?;
        if !real.starts_with(&root) {
            return Err(format!("{rel} leads outside the project folder"));
        }
        let text = crate::safefs::read_text(&real).map_err(|e| format!("couldn't read {rel}: {e}"))?;
        total += text.len() as u64;
        if total > MAX_PROJECT {
            return Err(format!("the project's files are larger than the {} MB Graphelier reads", MAX_PROJECT >> 20));
        }
        Ok(Some(text))
    };
    let mut opened = from_files(&mut read)?;
    opened.loaded.graph.base_dir = Some(root); // subgraph paths are relative to it
    Ok(opened)
}

#[derive(Debug, Default, PartialEq)]
pub struct WriteReport {
    pub written: Vec<String>,
    pub unchanged: usize,
    pub removed: Vec<String>,
}

/// Write `files` under `dir`, touching only files whose content changed (a CRLF copy of the same text counts as
/// unchanged). Files in `previous` (what the last load or save produced) that are no longer wanted are removed:
/// nothing else is ever deleted.
pub fn write_dir(dir: &Path, files: &Files, previous: &BTreeSet<String>) -> Result<WriteReport, String> {
    let mut report = WriteReport::default();
    for (rel, content) in files {
        check_path(rel)?;
        let path = dir.join(rel);
        if crate::safefs::read_text(&path).is_ok_and(|old| old.replace("\r\n", "\n") == *content) {
            report.unchanged += 1;
            continue;
        }
        // A random temp file and a rename (an editor that is watching never sees half a file), never through a link
        // that leads out of the project: see `safefs`.
        crate::safefs::create_parents_in(dir, &path).map_err(|e| format!("couldn't write {rel}: {e}"))?;
        crate::safefs::write_atomic(&path, content.as_bytes(), None).map_err(|e| format!("couldn't write {rel}: {e}"))?;
        report.written.push(rel.clone());
    }
    for rel in previous.iter().filter(|p| !files.contains_key(*p)) {
        if check_path(rel).is_err() || brand::ALL.iter().any(|n| rel == n.manifest || rel == n.layout) {
            continue;
        }
        if crate::safefs::remove_in(dir, &dir.join(rel)) {
            report.removed.push(rel.clone());
        }
    }
    Ok(report)
}

/// Problems to show for an opened project: what the reader noticed, then the graph's own checks.
pub fn problems(o: &Opened) -> Vec<String> {
    let mut out = o.loaded.warnings.clone();
    out.extend(o.loaded.graph.issues());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Graph;

    fn reader(files: &Files) -> impl FnMut(&str) -> Result<Option<String>, String> + '_ {
        move |p| Ok(files.get(p).cloned())
    }

    fn open(files: &Files) -> Result<Opened, String> {
        from_files(&mut reader(files))
    }

    fn rich_graph() -> Graph {
        let mut g = Graph::sample();
        let agent = g.nodes.iter().find(|n| n.kind == Kind::Agent).unwrap().id;
        {
            let c = &mut g.node_mut(agent).unwrap().cfg;
            c.system_prompt = "Be \"brief\".\nUse bullet points.".into();
            c.prompt = "Summarise {state.input} in one very long sentence that goes on and on and on, well past the limit for text kept inside the definition.".into();
            c.tools = vec!["lookup".into()];
            c.temperature = Some(0.3);
            c.use_history = true;
            c.context_keys = vec!["priority".into()];
            c.keep_tool_results = 6;
            c.keep_history_tokens = 900;
            c.retry = 3;
            c.pause_before = true;
            c.notes = "ends with a line break\n".into();
        }
        g.tools.push(ToolDef { name: "lookup".into(), description: "Find a thing".into(), params: "q: str".into(), returns: "str".into(), code: "return q.upper()".into(), origin: None,
        ..Default::default()
    });
        g.state_fields.push(("topic".into(), "str".into()));
        g.settings = Settings { checkpointer: true, recursion_limit: 40, max_concurrency: 3, description: "demo\nin two lines".into(), default_model: "$LLM_MODEL".into(), package_tools: true, left_to_right: true, version: "1.2.0".into(), chat_input: "topic".into(), chat_output: "topic".into(), chat_memory: "messages".into(), shared_prompt_file: "AGENTS.md".into(), shared_prompt: "Be brief.\nUse tabs.".into() };
        g.env = vec![env::EnvVar::new("OPENAI_BASE_URL", "http://localhost:8000/v1", false), env::EnvVar::new("OPENAI_API_KEY", "sk-secret", true)];
        g.env[0].description = "Where the models are served".into();
        g.env[0].optional = true;
        g
    }

    fn same_graph(a: &Graph, b: &Graph) {
        assert_eq!(a.nodes.len(), b.nodes.len());
        // ids are an in-app detail (a saved file may have gaps): compare edges by node name
        let named = |g: &Graph| g.edges.iter().map(|e| (g.node(e.from).unwrap().ident.clone(), e.port, g.node(e.to).unwrap().ident.clone(), e.to_port, e.kind)).collect::<Vec<_>>();
        assert_eq!(named(a), named(b));
        assert_eq!(a.tools, b.tools);
        assert_eq!(a.state_fields, b.state_fields);
        assert_eq!(a.settings, b.settings);
        for (x, y) in a.nodes.iter().zip(&b.nodes) {
            assert_eq!((x.kind, &x.name, &x.ident, x.pos), (y.kind, &y.name, &y.ident, y.pos));
            assert_eq!(x.rules, y.rules);
            assert_eq!(x.cfg, y.cfg);
        }
        assert_eq!(crate::export::langgraph_python(a, "x"), crate::export::langgraph_python(b, "x"));
    }

    #[test]
    fn a_variable_with_the_new_prefix_asks_for_a_runner_that_knows_it() {
        let mut g = Graph::default();
        assert_eq!(needed_runtime(&g, brand::WRITE), brand::WRITE.runtime);
        g.settings.max_concurrency = 2;
        assert_eq!(needed_runtime(&g, brand::WRITE), LIMITS_RUNTIME, "an older runner would ignore the limit");
        g.settings.max_concurrency = 0;
        for (name, needs) in [("RELAY_X", brand::RELAY.runtime), ("LLM_MODEL", brand::RELAY.runtime), ("GRAPHLR_X", GRAPHLR_RUNTIME)] {
            g.env = vec![env::EnvVar::new(name, "1", false)];
            assert_eq!(needed_runtime(&g, &brand::RELAY), needs, "{name}");
        }
    }

    #[test]
    fn a_folder_round_trips_everything_and_long_text_lives_in_files() {
        let g = rich_graph();
        let files = to_files(&g, "My flow", "Team A").unwrap();
        let o = open(&files).unwrap();
        assert!(o.loaded.warnings.is_empty(), "{:?}", o.loaded.warnings);
        assert_eq!((o.loaded.name.as_str(), o.loaded.workspace.as_deref()), ("My flow", Some("Team A")));
        same_graph(&g, &o.loaded.graph);
        // text moved out of the definition
        let manifest = &files[MANIFEST];
        assert!(!manifest.contains("bullet points") && !manifest.contains("q.upper()") && !manifest.contains("in two lines"), "{manifest}");
        assert!(files.keys().any(|k| k.starts_with("prompts/") && k.ends_with(".system.md")));
        assert_eq!(files["tools/lookup.py"], "return q.upper()\n");
        assert_eq!(files["description.md"], "demo\nin two lines\n");
        // the secret's value is nowhere
        assert!(files.values().all(|t| !t.contains("sk-secret")));
        let mut base = env::EnvVar::new("OPENAI_BASE_URL", "http://localhost:8000/v1", false);
        base.description = "Where the models are served".into();
        base.optional = true;
        assert_eq!(o.loaded.graph.env, vec![base, env::EnvVar::new("OPENAI_API_KEY", "", true)], "the contract (description, optional) is saved; the secret's value is not");
        // every file read is reported, nothing else
        assert_eq!(o.files.keys().collect::<Vec<_>>(), files.keys().filter(|k| *k != brand::WRITE.schema).collect::<Vec<_>>());
    }

    #[test]
    fn output_is_deterministic_and_a_drag_only_changes_the_layout_file() {
        let mut g = rich_graph();
        let a = to_files(&g, "x", "y").unwrap();
        assert_eq!(a, to_files(&g, "x", "y").unwrap());
        g.nodes[1].pos.x += 40.0;
        let b = to_files(&g, "x", "y").unwrap();
        let changed: Vec<_> = a.keys().filter(|k| a[*k] != b[*k]).collect();
        assert_eq!(changed, vec![LAYOUT]);
        // edges refer to nodes by name, not by number
        assert!(a[MANIFEST].contains("\"from\": \"") && !a[MANIFEST].contains("\"id\""), "{}", a[MANIFEST]);
    }

    #[test]
    fn a_hand_edit_of_a_text_file_reaches_the_graph() {
        let mut files = to_files(&rich_graph(), "x", "y").unwrap();
        let path = files.keys().find(|k| k.ends_with(".system.md")).unwrap().clone();
        files.insert(path, "Be terse.\r\nNo lists.\r\n".into()); // an editor on Windows
        files.insert("tools/lookup.py".into(), "return q.lower()".into()); // no trailing newline at all
        let g = open(&files).unwrap().loaded.graph;
        assert!(g.nodes.iter().any(|n| n.cfg.system_prompt == "Be terse.\nNo lists."));
        assert_eq!(g.tools[0].code, "return q.lower()");
    }

    #[test]
    fn text_with_awkward_line_breaks_comes_back_unchanged() {
        let mut g = rich_graph();
        for text in ["", "\n", "a\n\n", "\n\nb", "tabs\tand “quotes” \"x\"\nline"] {
            g.nodes[1].cfg.system_prompt = text.into();
            g.nodes[1].cfg.notes = text.into();
            let back = open(&to_files(&g, "x", "y").unwrap()).unwrap().loaded.graph;
            assert_eq!(back.nodes[1].cfg.system_prompt, text, "{text:?}");
            assert_eq!(back.nodes[1].cfg.notes, text, "{text:?}");
        }
    }

    #[test]
    fn broken_projects_are_refused_with_a_clear_reason() {
        let ok = to_files(&rich_graph(), "x", "y").unwrap();
        let err = |edit: &dyn Fn(&mut Files)| {
            let mut f = ok.clone();
            edit(&mut f);
            open(&f).err().expect("should be refused")
        };
        let m = |f: &mut Files, from: &str, to: &str| {
            let t = f[MANIFEST].replacen(from, to, 1);
            assert_ne!(t, f[MANIFEST], "{from} not found");
            f.insert(MANIFEST.into(), t);
        };
        assert!(err(&|f| {
            f.remove(MANIFEST);
        })
        .contains("no graphelier.workflow.json"));
        assert!(err(&|f| m(f, "\"graphelier-project\"", "\"other\"")).contains("not a Graphelier project"));
        assert!(err(&|f| m(f, "\"version\": 2", "\"version\": 9")).contains("unsupported project version 9"));
        assert!(err(&|f| m(f, &format!("\"runtime\": {}", needed_runtime(&rich_graph(), brand::WRITE)), "\"runtime\": 99")).contains("needs runtime 99"));
        assert!(err(&|f| m(f, "\"kind\": \"agent\"", "\"kind\": \"banana\"")).contains("banana"));
        assert!(err(&|f| m(f, "\"to\": \"priority_agent\"", "\"to\": \"nope\"")).contains("no node named “nope”"));
        assert!(err(&|f| m(f, "\"tools/lookup.py\"", "\"tools/missing.py\"")).contains("tools/missing.py does not exist"));
        assert!(err(&|f| m(f, "\"tools/lookup.py\"", "\"../outside.py\"")).contains("not a path inside the project folder"));
        assert!(err(&|f| m(f, "\"tools/lookup.py\"", "\"/etc/passwd\"")).contains("not a path inside"));
        assert!(err(&|f| m(f, "\"ident\": \"priority_agent\"", "\"ident\": \"route_ticket\"")).contains("two nodes are named"));
        assert!(open(&Files::from([(MANIFEST.to_string(), "{".to_string())])).err().unwrap().contains("not valid JSON"));
    }

    #[test]
    fn a_manifest_can_only_refer_to_the_projects_own_text_folders() {
        let files = to_files(&rich_graph(), "x", "y").unwrap();
        let err = |to: &str| {
            let mut f = files.clone();
            f.insert(".env".into(), "KEY=secret".into());
            f.insert("src/main.py".into(), "print(1)".into());
            f.insert(".git/config".into(), "x".into());
            f.insert("tools/.hidden.py".into(), "x".into());
            f.insert("tools/server.pem".into(), "x".into());
            let t = f[MANIFEST].replacen("\"tools/lookup.py\"", &format!("\"{to}\""), 1);
            f.insert(MANIFEST.into(), t);
            open(&f).err().unwrap_or_default()
        };
        for p in [".env", "src/main.py", ".git/config", "tools/.hidden.py", "tools/server.pem", "README.md"] {
            assert!(err(p).contains("can't be used as a text file") || err(p).contains("does not exist"), "{p}: {}", err(p));
        }
        assert!(err(".env").contains("can't be used as a text file"));
    }

    #[test]
    fn saving_never_deletes_a_file_the_manifest_only_refers_to() {
        let dir = crate::safefs::test_dir().join("owned");
        let _ = std::fs::remove_dir_all(&dir);
        let files = to_files(&rich_graph(), "x", "y").unwrap();
        write_dir(&dir, &files, &BTreeSet::new()).unwrap();
        // The manifest now points the tool's code at a user's own file in tools/.
        std::fs::write(dir.join("tools/mine.py"), "keep me\n").unwrap();
        let t = std::fs::read_to_string(dir.join(MANIFEST)).unwrap().replacen("\"tools/lookup.py\"", "\"tools/mine.py\"", 1);
        std::fs::write(dir.join(MANIFEST), t).unwrap();
        let o = read_dir(&dir).unwrap();
        assert!(o.files.contains_key("tools/mine.py"));
        let owned = owned_of(&o);
        assert!(!owned.contains("tools/mine.py"), "{owned:?}");
        let again = to_files(&o.loaded.graph, &o.loaded.name, o.loaded.workspace.as_deref().unwrap_or("")).unwrap();
        write_dir(&dir, &again, &owned).unwrap();
        assert!(dir.join("tools/mine.py").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unknown_settings_are_reported_not_silently_lost() {
        let mut files = to_files(&rich_graph(), "x", "y").unwrap();
        let t = files[MANIFEST].replacen("\"retry\": 3", "\"retries\": 3", 1);
        files.insert(MANIFEST.into(), t);
        let w = open(&files).unwrap().loaded.warnings;
        assert!(w.iter().any(|m| m.contains("unknown setting “retries”")), "{w:?}");
    }

    #[test]
    fn nodes_missing_from_the_layout_get_a_place_and_the_others_keep_theirs() {
        let mut g = rich_graph();
        g.nodes.iter_mut().enumerate().for_each(|(i, n)| n.pos = pos2(1000.0 + i as f32, 2000.0));
        let mut files = to_files(&g, "x", "y").unwrap();
        let first = g.nodes[0].ident.clone();
        let t = files[LAYOUT].replacen(&format!("\"{first}\""), "\"someone_else\"", 1);
        files.insert(LAYOUT.into(), t);
        let b = open(&files).unwrap().loaded.graph;
        assert_ne!(b.nodes[0].pos, pos2(1000.0, 2000.0));
        assert_eq!(b.nodes[1].pos, g.nodes[1].pos);
        files.remove(LAYOUT);
        assert!(open(&files).is_ok(), "the layout file is optional");
    }

    #[test]
    fn imported_graphs_and_duplicate_names_are_not_saved_as_folders() {
        let src = include_str!("../fixtures/react_agent.py");
        let imp = crate::importer::import_python(src, None).unwrap();
        assert!(to_files(&imp.graph, "x", "y").err().unwrap().contains("imported from Python"));
        let mut g = rich_graph();
        let a = g.nodes.iter().position(|n| n.kind == Kind::Agent).unwrap();
        let b = g.nodes.iter().position(|n| n.kind == Kind::Conditional).unwrap();
        g.nodes[b].ident = g.nodes[a].ident.clone();
        assert!(to_files(&g, "x", "y").err().unwrap().contains("two nodes are named"));
    }

    /// On macOS and Windows the second file would replace the first, and one node's prompt would be lost.
    #[test]
    fn names_that_differ_only_in_case_are_refused_where_they_share_a_file() {
        let mut g = Graph::default();
        for ident in ["plan", "Plan"] {
            let id = g.add_node(Kind::Agent, egui::pos2(0.0, 0.0));
            let n = g.node_mut(id).unwrap();
            n.ident = ident.into();
            n.cfg.system_prompt = format!("The prompt\nof {ident}.");
        }
        let e = to_files(&g, "x", "y").unwrap_err();
        assert!(e.contains("prompts/Plan.system.md") && e.contains("prompts/plan.system.md") && e.contains("rename"), "{e}");
        assert_eq!(g.unique_ident("PLAN", None), "PLAN_2", "a name made by the app avoids it");

        let mut g = Graph::default();
        for name in ["fetch", "Fetch"] {
            g.tools.push(ToolDef { name: name.into(), code: format!("return '{name}'"), ..Default::default() });
        }
        assert!(to_files(&g, "x", "y").unwrap_err().contains("tools/Fetch.py"));
    }

    #[test]
    fn two_end_nodes_are_kept_apart() {
        let mut g = Graph::sample();
        let id = g.add_node(Kind::End, pos2(0.0, 0.0));
        let from = g.nodes.iter().find(|n| n.kind == Kind::Agent).unwrap().id;
        g.edges.push(Edge { from, port: 0, to: id, to_port: 0, kind: EdgeKind::Dynamic });
        let back = open(&to_files(&g, "x", "y").unwrap()).unwrap().loaded.graph;
        assert_eq!(back.nodes.iter().filter(|n| n.kind == Kind::End).count(), 2);
        assert_eq!(back.edges.len(), g.edges.len());
    }

    fn scratch(tag: &str) -> PathBuf {
        let p = crate::safefs::test_dir().join(format!("projectdir-{tag}-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn write_dir_touches_only_what_changed_and_removes_only_what_it_wrote() {
        let dir = scratch("write");
        let mut g = rich_graph();
        let files = to_files(&g, "x", "y").unwrap();
        let first = write_dir(&dir, &files, &BTreeSet::new()).unwrap();
        assert_eq!(first.written.len(), files.len());
        let second = write_dir(&dir, &files, &files.keys().cloned().collect()).unwrap();
        assert_eq!((second.written.len(), second.unchanged), (0, files.len()));
        // a file of the user's, in a folder Graphelier writes to
        std::fs::write(dir.join("tools/mine.py"), "keep me").unwrap();
        // the tool goes away: its file goes, the user's file stays
        g.tools.clear();
        g.nodes.iter_mut().for_each(|n| n.cfg.tools.clear());
        let files2 = to_files(&g, "x", "y").unwrap();
        let r = write_dir(&dir, &files2, &files.keys().cloned().collect()).unwrap();
        assert_eq!(r.removed, vec!["tools/lookup.py"]);
        assert!(dir.join("tools/mine.py").exists() && !dir.join("tools/lookup.py").exists());
        // read it back from disk
        let o = read_dir(&dir).unwrap();
        same_graph(&g, &o.loaded.graph);
        assert!(is_project(&dir) && folder_of(&dir.join(MANIFEST)) == dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_link_that_leaves_the_folder_is_not_followed() {
        #[cfg(unix)]
        {
            let dir = scratch("link");
            let outside = scratch("outside");
            std::fs::write(outside.join("secret.py"), "return 'x'").unwrap();
            let files = to_files(&rich_graph(), "x", "y").unwrap();
            write_dir(&dir, &files, &BTreeSet::new()).unwrap();
            std::fs::remove_file(dir.join("tools/lookup.py")).unwrap();
            std::os::unix::fs::symlink(outside.join("secret.py"), dir.join("tools/lookup.py")).unwrap();
            assert!(read_dir(&dir).err().unwrap().contains("leads outside the project folder"));
            let _ = std::fs::remove_dir_all(&dir);
            let _ = std::fs::remove_dir_all(&outside);
        }
    }

    #[test]
    fn every_saved_workflow_of_the_repository_converts_without_loss() {
        let projects: [(&str, &str); 4] = [
            ("dev_pipeline", include_str!("../workflows/dev_pipeline.relay.json")),
            ("authoring_demo", include_str!("../fixtures/authoring_demo.relay.json")),
            ("bash_tool", include_str!("../fixtures/bash_tool.relay.json")),
            ("env_default_model", include_str!("../fixtures/env_default_model.relay.json")),
        ];
        for (name, text) in projects {
            let v1 = project::from_json(text).unwrap();
            let files = to_files(&v1.graph, &v1.name, v1.workspace.as_deref().unwrap_or("")).unwrap();
            let o = open(&files).unwrap();
            assert!(o.loaded.warnings.is_empty(), "{name}: {:?}", o.loaded.warnings);
            // v1 files keep secret values out already, so the graphs are equal
            same_graph(&v1.graph, &o.loaded.graph);
            // reviewable: the definition holds structure, the text is in files
            assert!(files[MANIFEST].len() < text.len() / 2 || text.len() < 6_000, "{name}: definition is {} bytes of {}", files[MANIFEST].len(), text.len());
            assert_eq!(problems(&o), v1.graph.issues(), "{name}");
        }
    }

    #[test]
    fn the_schema_knows_every_kind_and_setting() {
        let schema = json::parse(SCHEMA).expect("the schema is valid JSON");
        let node = schema.get("$defs").and_then(|d| d.get("node")).expect("node definition");
        let kinds: Vec<&str> = node.get("properties").and_then(|p| p.get("kind")).and_then(|k| k.get("enum")).map_or(&[][..], Value::arr).iter().filter_map(Value::str).collect();
        for k in [Kind::Start, Kind::Conditional, Kind::Merge, Kind::End, Kind::Agent, Kind::Tool, Kind::UpdateState, Kind::Human, Kind::Subgraph, Kind::Model, Kind::ToolNode] {
            assert!(kinds.contains(&k.key()), "schema lacks node kind {}", k.key());
        }
        let cfg = schema.get("$defs").and_then(|d| d.get("cfg")).and_then(|c| c.get("properties")).expect("cfg definition");
        for (k, _) in entries(&project::cfg_json(&NodeCfg::default())) {
            assert!(cfg.get(k).is_some(), "schema lacks the setting {k}");
        }
        for k in ["format", "version", "runtime", "name", "settings", "env", "state", "tools", "nodes", "edges"] {
            assert!(schema.get("properties").and_then(|p| p.get(k)).is_some(), "schema lacks {k}");
        }
        assert_eq!(schema.get("properties").and_then(|p| p.get("version")).and_then(|v| v.get("const")).and_then(Value::num), Some(VERSION as f64));
    }
}
