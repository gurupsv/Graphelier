//! Sharing tools and MCP servers inside a team (Settings > Team sharing).
//!
//! A **share file** (`graphelier-share.json`, `format: graphelier-share`) holds library tools (the same fields as a library
//! file, plus the tool's `id`) and MCP servers. One person exports, the others import; keep the file in a shared
//! folder or a repository and import it again to sync. Pure data and files, no UI.
//!
//! Rules:
//! * **No secrets.** Tools name the variables they need (`requires`), servers name the variables they pass on or
//!   read (`$VAR`). A header with a secret-looking name and a literal value is exported as `$HEADER_NAME`
//!   (and reported), so a pasted token never leaves the machine through this file.
//! * **Nothing is overwritten silently.** `plan` says for each entry whether it is new, the same as here, or
//!   different; the user picks Skip / Take / Keep both for each one.
//! * **The file is data.** Names become file names and agent tool entries, so they are checked (`Status::Invalid`)
//!   before anything is written, and a bad entry never stops the others.
//! * The output is sorted and carries no timestamp of its own, so a file in git shows only real changes.

use std::path::Path;

use crate::json::{self, num, obj, string, Value};
use crate::mcp::{McpServer, Secret};
use crate::toollib::{self, LibTool, Library};

pub const FORMAT: &str = "graphelier-share";
pub const VERSION: u32 = 1;
/// Larger files are refused: a share file is a few kilobytes of text.
pub const MAX_BYTES: u64 = 8 * 1024 * 1024;
/// The name offered when exporting.
pub const FILE_NAME: &str = "graphelier-share.json";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bundle {
    pub tools: Vec<LibTool>,
    pub servers: Vec<McpServer>,
    /// Entries of the file that could not be read at all (not an object, no name), for the preview to say.
    pub skipped: Vec<String>,
}

/// The text of a share file and what was changed to keep secrets out of it.
#[derive(Debug)]
pub struct Export {
    pub text: String,
    pub notes: Vec<String>,
}

pub fn export(tools: &[LibTool], servers: &[McpServer]) -> Export {
    let mut notes = vec![];
    let mut tools: Vec<&LibTool> = tools.iter().collect();
    tools.sort_by(|a, b| a.id.cmp(&b.id));
    let mut servers: Vec<McpServer> = servers.iter().map(|s| clean_server(s, &mut notes)).collect();
    servers.sort_by(|a, b| a.name.cmp(&b.name));
    let tool_values = tools
        .iter()
        .map(|t| {
            let Value::Obj(mut kv) = toollib::to_value(t) else { unreachable!("a tool is written as an object") };
            kv.insert(0, ("id".into(), string(&t.id)));
            // the time of the last save differs per person and would show up in every diff
            kv.retain(|(k, _)| k != "updated");
            Value::Obj(kv)
        })
        .collect();
    let doc = obj(vec![("format", string(FORMAT)), ("version", num(VERSION)), ("tools", Value::Arr(tool_values)), ("mcp_servers", crate::mcp::list_to_json(&servers))]);
    Export { text: json::to_string_pretty(&doc) + "\n", notes }
}

/// What to do with an entry of mine whose name the share file already uses for something different.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// Mine takes the place of the one in the file.
    Replace,
    /// Mine goes into the file under this name; the one already there stays.
    Rename(String),
}

/// The key of an entry in a map of resolutions.
pub fn key(kind: Kind, name: &str) -> String {
    format!("{}:{name}", if kind == Kind::Tool { "t" } else { "s" })
}

/// Entries to export whose name the file already has with other content (same content is no conflict).
pub fn conflicts(existing: &Bundle, tools: &[LibTool], servers: &[McpServer]) -> Vec<(Kind, String)> {
    let mut out = vec![];
    for t in tools {
        if existing.tools.iter().any(|e| e.id == t.id && (e.hash() != t.hash() || !same_set(&e.requires, &t.requires))) {
            out.push((Kind::Tool, t.id.clone()));
        }
    }
    let mut notes = vec![];
    for s in servers {
        if existing.servers.iter().any(|e| e.name == s.name && *e != clean_server(s, &mut notes)) {
            out.push((Kind::Server, s.name.clone()));
        }
    }
    out
}

/// Export into a share file that may already exist: what is in `existing` stays unless mine replaces it, and an entry of
/// mine that clashes needs a resolution (an unresolved or badly renamed one is an `Err`, nothing is produced).
pub fn export_into(existing: Option<&Bundle>, tools: &[LibTool], servers: &[McpServer], res: &std::collections::HashMap<String, Resolution>) -> Result<Export, String> {
    let empty = Bundle::default();
    let existing = existing.unwrap_or(&empty);
    let clash = conflicts(existing, tools, servers);
    let mut all_tools: Vec<LibTool> = existing.tools.clone();
    let mut all_servers: Vec<McpServer> = existing.servers.clone();
    for t in tools {
        let mut t = t.clone();
        if clash.contains(&(Kind::Tool, t.id.clone())) {
            match res.get(&key(Kind::Tool, &t.id)) {
                None => return Err(format!("the tool {} is already in the file with other content: choose Replace or Rename", t.id)),
                Some(Resolution::Replace) => {}
                Some(Resolution::Rename(n)) => {
                    let n = n.trim();
                    if !toollib::valid_id(n) {
                        return Err(format!("“{n}” is not a valid tool name (letters, digits and _, not starting with a digit)"));
                    }
                    if all_tools.iter().any(|e| e.id == n) || tools.iter().any(|o| o.id == n) {
                        return Err(format!("the name {n} is already used for a tool in the file"));
                    }
                    t.id = n.to_string();
                    t.def.name = n.to_string();
                }
            }
        }
        all_tools.retain(|e| e.id != t.id);
        all_tools.push(t);
    }
    for s in servers {
        let mut s = s.clone();
        if clash.contains(&(Kind::Server, s.name.clone())) {
            match res.get(&key(Kind::Server, &s.name)) {
                None => return Err(format!("the MCP server {} is already in the file with other content: choose Replace or Rename", s.name)),
                Some(Resolution::Replace) => {}
                Some(Resolution::Rename(n)) => {
                    let n = n.trim();
                    let renamed = McpServer { name: n.to_string(), ..s.clone() };
                    if let Some(p) = renamed.problems().into_iter().find(|p| p.contains("not a valid name")) {
                        return Err(p);
                    }
                    if all_servers.iter().any(|e| e.name == n) || servers.iter().any(|o| o.name == n) {
                        return Err(format!("the name {n} is already used for an MCP server in the file"));
                    }
                    s.name = n.to_string();
                }
            }
        }
        all_servers.retain(|e| e.name != s.name);
        all_servers.push(s);
    }
    Ok(export(&all_tools, &all_servers))
}

/// A copy of the server without literal secrets, with a note for each.
fn clean_server(s: &McpServer, notes: &mut Vec<String>) -> McpServer {
    let (clean, secrets) = s.cleaned();
    for secret in secrets {
        notes.push(match secret {
            Secret::Header(h) => {
                let value = clean.headers.iter().find(|(n, _)| *n == h).map_or("", |(_, v)| v.as_str());
                let var = value.rsplit("${").next().unwrap_or("").trim_end_matches('}');
                format!("MCP server “{}”: the value of the header {h} was replaced by ${{{var}}}; everyone sets {var} in their own Environment", s.name)
            }
            Secret::Url => format!("MCP server “{}”: the secret in its URL was left out; everyone adds their own access", s.name),
            Secret::Command => format!("MCP server “{}”: the secret in its command was left out; everyone adds their own access", s.name),
            Secret::Arg(i) => format!("MCP server “{}”: the secret in its argument {i} was left out; everyone adds their own access", s.name),
        });
    }
    clean
}

pub fn parse(text: &str) -> Result<Bundle, String> {
    let v = json::parse(text).map_err(|e| format!("not valid JSON ({e})"))?;
    if !crate::brand::is_format(&v.s("format"), "share") {
        return Err(format!("not a Graphelier share file (its format should be “{FORMAT}”)"));
    }
    let version = v.f("version", 0.0) as u32;
    if version == 0 || version > VERSION {
        return Err(format!("this share file is version {version}; this Graphelier reads version {VERSION} and older. Update Graphelier"));
    }
    let mut b = Bundle::default();
    for (i, t) in v.get("tools").map_or(&[][..], Value::arr).iter().enumerate() {
        let id = t.s("id");
        if id.is_empty() {
            b.skipped.push(format!("tool number {} has no id", i + 1));
        } else {
            // an invalid id is kept so the preview can name it; `plan` marks it
            b.tools.push(toollib::from_value(&id, t));
        }
    }
    for (i, s) in v.get("mcp_servers").map_or(&[][..], Value::arr).iter().enumerate() {
        if s.s("name").is_empty() {
            b.skipped.push(format!("MCP server number {} has no name", i + 1));
        } else {
            b.servers.push(McpServer::from_json(s));
        }
    }
    Ok(b)
}

/// Read a share file from disk.
pub fn read(path: &Path) -> Result<Bundle, String> {
    let len = std::fs::metadata(path).map_err(|e| format!("couldn't read {}: {e}", path.display()))?.len();
    if len > MAX_BYTES {
        return Err(format!("{} is {} MB; a share file is much smaller than that", path.display(), len / 1_000_000));
    }
    let text = crate::safefs::read_text_within(path, MAX_BYTES).map_err(|e| format!("couldn't read {}: {e}", path.display()))?;
    parse(&text)
}

/// Write text to `path` through a temporary file, so a share folder never holds half a file.
pub fn write(path: &Path, text: &str) -> Result<(), String> {
    crate::safefs::write_atomic(path, crate::brand::keep_formats(text.to_string(), path).as_bytes(), None).map_err(|e| format!("couldn't write {}: {e}", path.display()))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Tool,
    Server,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// Not here yet.
    New,
    /// Here, and the same.
    Same,
    /// Here under that name, with other content.
    Differs,
    /// Cannot be imported; the reason.
    Invalid(String),
}

/// One line of the import preview. Tools come first, then servers, in the order of the bundle.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub kind: Kind,
    pub name: String,
    pub status: Status,
    /// A short description: a tool's first line, a server's command or URL.
    pub about: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Skip,
    /// Import it; for an entry that differs, replace mine with theirs.
    Take,
    /// Import it under a free name next to mine (only for `Status::Differs`).
    KeepBoth,
}

impl Choice {
    /// What happens without the user choosing: new entries come in, nothing already here is touched.
    pub fn default_for(s: &Status) -> Choice {
        if *s == Status::New {
            Choice::Take
        } else {
            Choice::Skip
        }
    }
}

/// Compare a bundle with what this computer has.
pub fn plan(b: &Bundle, lib: &Library, servers: &[McpServer]) -> Vec<Item> {
    let mut items: Vec<Item> = vec![];
    let mut seen: Vec<String> = vec![];
    for t in &b.tools {
        let status = if !toollib::valid_id(&t.id) {
            Status::Invalid(format!("“{}” is not a valid tool name (letters, digits and _)", t.id))
        } else if t.def.code.trim().is_empty() {
            Status::Invalid("the tool has no code".into())
        } else if seen.contains(&format!("t:{}", t.id)) {
            Status::Invalid("listed twice in the file".into())
        } else {
            match lib.get(&t.id) {
                None if lib.same_file(&t.id).is_some() => {
                    let mine = lib.same_file(&t.id).map_or("", |m| m.id.as_str());
                    Status::Invalid(format!("differs only in upper and lower case from your tool {mine}, which is one file on macOS and Windows"))
                }
                None => Status::New,
                Some(mine) if mine.hash() == t.hash() && same_set(&mine.requires, &t.requires) => Status::Same,
                Some(_) => Status::Differs,
            }
        };
        seen.push(format!("t:{}", t.id));
        items.push(Item { kind: Kind::Tool, name: t.id.clone(), status, about: t.def.description.lines().next().unwrap_or("").trim().to_string() });
    }
    for s in &b.servers {
        let status = if let Some(p) = s.problems().into_iter().next() {
            Status::Invalid(p)
        } else if seen.contains(&format!("s:{}", s.name)) {
            Status::Invalid("listed twice in the file".into())
        } else {
            match servers.iter().find(|m| m.name == s.name) {
                None => Status::New,
                Some(mine) if mine == s => Status::Same,
                Some(_) => Status::Differs,
            }
        };
        seen.push(format!("s:{}", s.name));
        let about = if s.transport == "http" { s.url.clone() } else { format!("{} {}", s.command, s.args.join(" ")).trim().to_string() };
        items.push(Item { kind: Kind::Server, name: s.name.clone(), status, about });
    }
    items
}

fn same_set(a: &[String], b: &[String]) -> bool {
    let (mut a, mut b) = (a.to_vec(), b.to_vec());
    a.sort();
    b.sort();
    a == b
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub added: usize,
    pub replaced: usize,
    pub kept_both: usize,
    pub skipped: usize,
    /// Entries that could not be written, with the reason.
    pub failed: Vec<String>,
}

impl Summary {
    pub fn text(&self) -> String {
        let mut parts = vec![];
        for (n, what) in [(self.added, "added"), (self.replaced, "replaced"), (self.kept_both, "kept next to yours"), (self.skipped, "left as they are")] {
            if n > 0 {
                parts.push(format!("{n} {what}"));
            }
        }
        if parts.is_empty() {
            parts.push("nothing changed".into());
        }
        let mut out = parts.join(", ");
        if !self.failed.is_empty() {
            out.push_str(&format!("; {} failed: {}", self.failed.len(), self.failed.join("; ")));
        }
        out
    }
}

/// Apply the user's choices (`choices[i]` belongs to `plan(..)[i]`). Invalid entries are never written. Tools go through
/// the library (the first folder), servers into `servers`, sorted by name. A replaced tool gets a revision above both
/// copies, so workflows holding the old one see "newer in library".
pub fn apply(b: &Bundle, choices: &[Choice], lib: &mut Library, servers: &mut Vec<McpServer>, now: u64) -> Summary {
    let items = plan(b, lib, servers);
    let mut sum = Summary::default();
    let choice = |i: usize| choices.get(i).copied().unwrap_or(Choice::Skip);
    for (i, t) in b.tools.iter().enumerate() {
        let (c, st) = (choice(i), &items[i].status);
        match (st, c) {
            (Status::Invalid(_), _) | (_, Choice::Skip) | (Status::Same, _) => sum.skipped += 1,
            (Status::New, _) => {
                let mut t = t.clone();
                t.updated = now;
                match lib.put(t) {
                    Ok(_) => sum.added += 1,
                    Err(e) => sum.failed.push(e),
                }
            }
            (Status::Differs, Choice::Take) => {
                let mut t = t.clone();
                t.revision = t.revision.max(lib.get(&t.id).map_or(0, |m| m.revision) + 1);
                t.updated = now;
                match lib.put(t) {
                    Ok(_) => sum.replaced += 1,
                    Err(e) => sum.failed.push(e),
                }
            }
            (Status::Differs, Choice::KeepBoth) => {
                let mut t = t.clone();
                t.id = lib.free_id(&t.id);
                t.revision = 1;
                t.updated = now;
                match lib.put(t) {
                    Ok(_) => sum.kept_both += 1,
                    Err(e) => sum.failed.push(e),
                }
            }
        }
    }
    for (j, s) in b.servers.iter().enumerate() {
        let i = b.tools.len() + j;
        match (&items[i].status, choice(i)) {
            (Status::Invalid(_), _) | (_, Choice::Skip) | (Status::Same, _) => sum.skipped += 1,
            (Status::New, _) => {
                servers.push(s.clone());
                sum.added += 1;
            }
            (Status::Differs, Choice::Take) => {
                if let Some(slot) = servers.iter_mut().find(|m| m.name == s.name) {
                    *slot = s.clone();
                }
                sum.replaced += 1;
            }
            (Status::Differs, Choice::KeepBoth) => {
                let mut copy = s.clone();
                let mut k = 2;
                while servers.iter().any(|m| m.name == format!("{}_{k}", s.name)) {
                    k += 1;
                }
                copy.name = format!("{}_{k}", s.name);
                servers.push(copy);
                sum.kept_both += 1;
            }
        }
    }
    servers.sort_by(|a, b| a.name.cmp(&b.name));
    sum
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ToolDef;

    fn tool(id: &str, code: &str) -> LibTool {
        LibTool {
            id: id.into(),
            revision: 3,
            updated: 99,
            requires: vec!["API_URL".into()],
            def: ToolDef { name: id.into(), description: "Look things up.\nMore.".into(), params: "q: str".into(), returns: "str".into(), code: code.into(), ..Default::default() },
        }
    }

    fn http(name: &str) -> McpServer {
        McpServer { name: name.into(), transport: "http".into(), url: "https://mcp.example.test".into(), headers: vec![("Authorization".into(), "Bearer ${GH_TOKEN}".into())], ..Default::default() }
    }

    fn stdio(name: &str) -> McpServer {
        McpServer { name: name.into(), transport: "stdio".into(), command: "npx".into(), args: vec!["-y".into(), "srv".into()], env: vec!["HOME_DIR".into()], tools: vec!["read".into()], ..Default::default() }
    }

    #[cfg(unix)]
    #[cfg(unix)]
    #[test]
    fn only_a_regular_file_is_read() {
        // says it is empty, never ends
        assert!(read(Path::new("/dev/zero")).unwrap_err().contains("not a regular file"));
    }

    #[test]
    fn writing_a_share_file_never_goes_through_a_link() {
        let dir = crate::safefs::test_dir().join("sharelink");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (victim, file) = (dir.join("victim"), dir.join("relay-share.json"));
        std::fs::write(&victim, "mine").unwrap();
        std::os::unix::fs::symlink(&victim, &file).unwrap();
        std::os::unix::fs::symlink(&victim, dir.join("relay-share.json.tmp")).unwrap();
        super::write(&file, "new").unwrap();
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "mine");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "new");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_share_file_round_trips_is_sorted_and_has_no_timestamp() {
        let e = export(&[tool("zeta", "return 1"), tool("alpha", "return 2")], &[stdio("files"), http("github")]);
        assert!(e.notes.is_empty(), "{:?}", e.notes);
        assert!(!e.text.contains("updated"), "{}", e.text);
        assert!(e.text.find("alpha").unwrap() < e.text.find("zeta").unwrap());
        assert!(e.text.find("\"files\"").unwrap() < e.text.find("\"github\"").unwrap());
        let b = parse(&e.text).unwrap();
        assert_eq!(b.tools.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["alpha", "zeta"]);
        assert_eq!(b.tools[0].def.code, "return 2");
        assert_eq!((b.tools[0].revision, b.tools[0].requires.clone()), (3, vec!["API_URL".to_string()]));
        assert_eq!(b.servers, vec![stdio("files"), http("github")]);
        // exporting what was read gives the same text: a file in git does not churn
        assert_eq!(export(&b.tools, &b.servers).text, e.text);
    }

    #[test]
    fn exporting_into_a_file_that_has_the_name_needs_a_choice_and_keeps_the_others() {
        use std::collections::HashMap;
        let theirs = parse(&export(&[tool("lookup", "return 1"), tool("other", "return 7")], &[stdio("files")]).text).unwrap();
        let mine = [tool("lookup", "return 2"), tool("fresh", "return 3")];
        let servers = [stdio("files")];
        // the same content is no clash; a different one is
        assert_eq!(conflicts(&theirs, &mine, &servers), vec![(Kind::Tool, "lookup".to_string())]);
        let none = HashMap::new();
        assert!(export_into(Some(&theirs), &mine, &servers, &none).unwrap_err().contains("choose Replace or Rename"));
        // rename: theirs stays, mine comes in next to it, nothing else is lost
        let mut r = HashMap::new();
        r.insert(key(Kind::Tool, "lookup"), Resolution::Rename("lookup_mine".into()));
        let b = parse(&export_into(Some(&theirs), &mine, &servers, &r).unwrap().text).unwrap();
        let get = |id: &str| b.tools.iter().find(|t| t.id == id).map(|t| t.def.code.clone());
        assert_eq!((get("lookup"), get("lookup_mine"), get("other"), get("fresh")), (Some("return 1".into()), Some("return 2".into()), Some("return 7".into()), Some("return 3".into())));
        assert_eq!(b.servers, vec![stdio("files")]);
        // replace
        r.insert(key(Kind::Tool, "lookup"), Resolution::Replace);
        let b = parse(&export_into(Some(&theirs), &mine, &servers, &r).unwrap().text).unwrap();
        assert_eq!(b.tools.iter().find(|t| t.id == "lookup").map(|t| t.def.code.clone()), Some("return 2".to_string()));
        // a taken or invalid new name is refused
        for bad in ["other", "fresh", "not a name", ""] {
            r.insert(key(Kind::Tool, "lookup"), Resolution::Rename(bad.into()));
            assert!(export_into(Some(&theirs), &mine, &servers, &r).is_err(), "{bad}");
        }
        // servers rename the same way
        let mut other = stdio("files");
        other.command = "uvx".into();
        assert_eq!(conflicts(&theirs, &[], &[other.clone()]), vec![(Kind::Server, "files".to_string())]);
        let mut r = HashMap::new();
        r.insert(key(Kind::Server, "files"), Resolution::Rename("files_mine".into()));
        let b = parse(&export_into(Some(&theirs), &[], &[other], &r).unwrap().text).unwrap();
        assert_eq!(b.servers.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["files", "files_mine"]);
        // no file yet: plain export
        assert_eq!(export_into(None, &mine, &servers, &none).unwrap().text, export(&mine, &servers).text);
    }

    #[test]
    fn a_literal_secret_in_a_header_never_reaches_the_file() {
        let mut s = http("github");
        s.headers = vec![("Authorization".into(), "Bearer ghp_realtoken123".into()), ("X-Api-Key".into(), "abc123".into()), ("X-Org".into(), "acme".into())];
        let e = export(&[], &[s]);
        assert!(!e.text.contains("ghp_realtoken123") && !e.text.contains("abc123"), "{}", e.text);
        assert!(e.text.contains("Bearer ${AUTHORIZATION}") && e.text.contains("${X_API_KEY}") && e.text.contains("acme"), "{}", e.text);
        assert_eq!(e.notes.len(), 2, "{:?}", e.notes);
        assert!(e.notes[0].contains("AUTHORIZATION"));
        // a header that already names a variable is left alone
        assert!(export(&[], &[http("g")]).notes.is_empty());
    }

    #[test]
    fn a_tool_that_differs_only_in_case_from_mine_is_not_imported_over_it() {
        let mut lib = Library::load(vec![]);
        lib.put(tool("fetch", "return 'mine'")).unwrap();
        let b = Bundle { tools: vec![tool("Fetch", "return 'theirs'")], ..Default::default() };
        let items = plan(&b, &lib, &[]);
        assert!(matches!(&items[0].status, Status::Invalid(why) if why.contains("your tool fetch")), "{items:?}");
        apply(&b, &[Choice::Take], &mut lib, &mut vec![], 1);
        assert_eq!(lib.tools.iter().map(|t| t.def.code.as_str()).collect::<Vec<_>>(), ["return 'mine'"]);
    }

    #[test]
    fn files_that_are_not_share_files_are_refused_with_a_reason() {
        assert!(parse("nope").unwrap_err().contains("not valid JSON"));
        assert!(parse("{\"format\": \"relay-tool\"}").unwrap_err().contains("not a Graphelier share file"));
        assert!(parse(&format!("{{\"format\": \"{FORMAT}\", \"version\": 9}}")).unwrap_err().contains("version 9"));
        let b = parse(&format!("{{\"format\": \"{FORMAT}\", \"version\": 1, \"tools\": [{{\"code\": \"x\"}}], \"mcp_servers\": [{{}}]}}")).unwrap();
        assert!(b.tools.is_empty() && b.servers.is_empty());
        assert_eq!(b.skipped.len(), 2);
    }

    #[test]
    fn the_plan_tells_new_same_different_and_invalid_apart() {
        let mut lib = Library::default();
        lib.put(tool("same", "return 1")).unwrap();
        lib.put(tool("differs", "return 1")).unwrap();
        let mine = vec![stdio("same_srv"), stdio("diff_srv")];
        let mut other = stdio("diff_srv");
        other.command = "uvx".into();
        let mut bad_server = stdio("my server");
        bad_server.command.clear();
        let b = Bundle {
            tools: vec![tool("same", "return 1"), tool("differs", "return 2"), tool("fresh", "return 3"), tool("../evil", "return 4"), tool("fresh", "return 5"), tool("empty", "  ")],
            servers: vec![stdio("same_srv"), other, stdio("new_srv"), bad_server],
            skipped: vec![],
        };
        let st: Vec<Status> = plan(&b, &lib, &mine).into_iter().map(|i| i.status).collect();
        assert_eq!(st[0], Status::Same);
        assert_eq!(st[1], Status::Differs);
        assert_eq!(st[2], Status::New);
        assert!(matches!(&st[3], Status::Invalid(m) if m.contains("../evil")), "{:?}", st[3]);
        assert!(matches!(&st[4], Status::Invalid(m) if m.contains("twice")), "{:?}", st[4]);
        assert!(matches!(&st[5], Status::Invalid(m) if m.contains("no code")), "{:?}", st[5]);
        assert_eq!(st[6], Status::Same);
        assert_eq!(st[7], Status::Differs);
        assert_eq!(st[8], Status::New);
        assert!(matches!(&st[9], Status::Invalid(_)));
        // nothing already here is touched unless asked
        let defaults: Vec<Choice> = st.iter().map(Choice::default_for).collect();
        assert_eq!(defaults.iter().filter(|c| **c == Choice::Take).count(), 2);
    }

    #[test]
    fn applying_adds_replaces_keeps_both_and_never_writes_an_invalid_entry() {
        let dir = crate::safefs::test_dir().join("share");
        let _ = std::fs::remove_dir_all(&dir);
        let mut lib = Library::load(vec![dir.clone()]);
        lib.put(LibTool { revision: 5, ..tool("differs", "return 1") }).unwrap();
        lib.put(tool("both", "return 1")).unwrap();
        let mut servers = vec![stdio("diff_srv"), stdio("keep_srv")];
        let mut other = stdio("diff_srv");
        other.command = "uvx".into();
        let mut other2 = stdio("keep_srv");
        other2.command = "bunx".into();
        let b = Bundle {
            tools: vec![tool("fresh", "return 3"), tool("differs", "return 2"), tool("both", "return 9"), tool("../evil", "return 4")],
            servers: vec![other.clone(), other2, stdio("new_srv")],
            skipped: vec![],
        };
        let items = plan(&b, &lib, &servers);
        assert_eq!(items.len(), 7);
        let choices = [Choice::Take, Choice::Take, Choice::KeepBoth, Choice::Take, Choice::Take, Choice::KeepBoth, Choice::Take];
        let sum = apply(&b, &choices, &mut lib, &mut servers, 1000);
        assert_eq!(sum, Summary { added: 2, replaced: 2, kept_both: 2, skipped: 1, failed: vec![] }, "{}", sum.text());
        // a new tool keeps the team's revision; a replaced one goes above both copies
        assert_eq!(lib.get("fresh").map(|t| t.revision), Some(3));
        assert_eq!(lib.get("differs").map(|t| (t.revision, t.def.code.clone())), Some((6, "return 2".to_string())));
        assert_eq!(lib.get("both").map(|t| t.def.code.clone()), Some("return 1".to_string()));
        assert_eq!(lib.get("both_2").map(|t| t.def.code.clone()), Some("return 9".to_string()));
        assert!(lib.get("../evil").is_none() && !dir.parent().unwrap().join("evil.json").exists());
        // it is on disk, so the next start has it
        assert_eq!(Library::load(vec![dir.clone()]).get("fresh").map(|t| t.revision), Some(3));
        let names: Vec<&str> = servers.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["diff_srv", "keep_srv", "keep_srv_2", "new_srv"]);
        assert_eq!(servers[0], other);
        assert_eq!(servers[1].command, "npx");
        // importing the same file again changes nothing
        let again = apply(&b, &items.iter().map(|i| Choice::default_for(&i.status)).collect::<Vec<_>>(), &mut lib, &mut servers, 2000);
        assert_eq!((again.added, again.replaced, again.kept_both), (0, 0, 0), "{}", again.text());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn files_are_written_whole_and_big_ones_refused() {
        let dir = crate::safefs::test_dir().join("share-file");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE_NAME);
        let e = export(&[tool("a", "return 1")], &[stdio("s")]);
        write(&path, &e.text).unwrap();
        assert!(!dir.join("relay-share.json.tmp").exists());
        let b = read(&path).unwrap();
        assert_eq!((b.tools.len(), b.servers.len()), (1, 1));
        assert!(read(&dir.join("missing.json")).unwrap_err().contains("couldn't read"));
        let big = dir.join("big.json");
        std::fs::write(&big, vec![b' '; MAX_BYTES as usize + 1]).unwrap();
        assert!(read(&big).unwrap_err().contains("much smaller"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
