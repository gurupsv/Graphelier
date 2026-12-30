//! Keeps `AGENTS.md` and `docs/agents/` true: the file map is complete, linked files and named tests exist, and the
//! core file stays short, and the app's old name (Relay) is only where it is needed.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

fn root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn files(dir: &str, ext: &str) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(root().join(dir)).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|x| x == ext)).collect();
    out.sort();
    out
}

fn name(p: &Path) -> String {
    p.file_name().unwrap().to_string_lossy().into_owned()
}

#[test]
fn the_file_map_lists_every_source_file() {
    let core = read(&root().join("AGENTS.md"));
    let mut missing: Vec<String> = files("src", "rs").iter().map(|p| name(p)).filter(|n| !core.contains(&format!("| `{n}` |"))).collect();
    missing.extend(files("src/rundash", "rs").iter().map(|p| p.file_stem().unwrap().to_string_lossy().into_owned()).filter(|n| !core.contains(&format!("`{n}`"))));
    missing.extend(files("tools", "py").iter().map(|p| name(p)).filter(|n| !core.contains(&format!("tools/{n}"))));
    assert!(missing.is_empty(), "not in the file map of AGENTS.md: {missing:?}");
}

/// The docs promise the oldest Rust that `Cargo.toml` accepts, and CI runs the tests with exactly that one.
#[test]
fn the_oldest_rust_is_the_same_everywhere() {
    let oldest = env!("CARGO_PKG_RUST_VERSION");
    for (file, text) in [
        ("README.md", format!("[Rust](https://rustup.rs) {oldest} or newer")),
        ("docs/guide/install.md", format!("[Rust](https://rustup.rs) | {oldest} or newer")),
        (".github/workflows/tests.yml", format!("RUST_VERSION: \"{oldest}.0\"")),
    ] {
        assert!(read(&root().join(file)).contains(&text), "{file} does not say {text}");
    }
}

/// A test that makes its own folder in the temporary folder leaves it there when it fails.
#[test]
fn tests_write_only_into_the_folder_that_is_removed() {
    let call = concat!("temp_dir", "()");
    let own: Vec<String> = [files("src", "rs"), files("src/rundash", "rs")].concat().iter().filter(|p| name(p) != "safefs.rs" && read(p).contains(call)).map(|p| name(p)).collect();
    assert!(own.is_empty(), "use safefs::test_dir() in tests and safefs::runtime_dir() in the app: {own:?}");
}

#[test]
fn the_core_file_stays_short_and_its_links_exist() {
    let core = read(&root().join("AGENTS.md"));
    let lines = core.lines().count();
    assert!(lines <= 250, "AGENTS.md has {lines} lines: move detail to docs/agents/");
    for doc in files("docs/agents", "md") {
        let link = format!("](docs/agents/{})", name(&doc));
        assert!(core.contains(&link), "AGENTS.md does not link {link}");
    }
    for part in core.split("](docs/").skip(1) {
        let target = format!("docs/{}", part.split(')').next().unwrap());
        assert!(root().join(&target).is_file(), "AGENTS.md links a missing file: {target}");
    }
}

#[test]
fn the_tests_named_in_the_docs_exist() {
    let mut functions = HashSet::new();
    for file in files("src", "rs").into_iter().chain(files("src/rundash", "rs")) {
        for part in read(&file).split("fn ").skip(1) {
            functions.insert(part.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect::<String>());
        }
    }
    let mut missing = vec![];
    for doc in files("docs/agents", "md").into_iter().chain([root().join("AGENTS.md")]) {
        // `module::tests::name`, `app::smoke_tests::name`, or a prefix written as `name_*`
        for part in read(&doc).split("tests::").skip(1) {
            let test: String = part.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            let prefix = part[test.len()..].starts_with('*');
            let found = if prefix { functions.iter().any(|f| f.starts_with(&test)) } else { functions.contains(&test) };
            if !test.is_empty() && !found {
                missing.push(format!("{}: {test}", name(&doc)));
            }
        }
    }
    assert!(missing.is_empty(), "tests named in the docs that do not exist: {missing:?}");
}

// ---- the old name ----------------------------------------------------------------------------------

/// Files that are about the old name, or are old files: anything may be in them.
const OLD_NAME_FILES: [&str; 6] = ["CHANGELOG.md", "docs/RENAME_PLAN.md", "docs/guide/upgrading.md", "src/brand.rs", "src/convert.rs", "src/doc_check.rs"];

/// The only ways the old name may appear in the documents and examples a user reads.
const IN_TEXT: [&str; 21] = [
    "called Relay", "Rename Relay to", "update from Relay", "Application Support/Relay", "%APPDATA%\\Relay", "~/.config/relay", "~/.relay", ".relay/", "`.relay`",
    "relay.workflow.json", "relay.layout.json", "relay_run.py", "relay_tools", "relay-workflow:", "RELAY_…", "`RELAY_X`", "`RELAY_CONFIG_DIR`",
    ".relay.json", ".relay.py", ".relay.new.py", "com.relay.workflow-ide",
];

/// What the code may name besides: files, formats and keys that others hold. `RELAY_` is a variable a user may have set.
const IN_CODE: [&str; 26] = [
    "RELAY_", "brand::RELAY", "generated by Relay", "(\"Relay\")", "\"Graphelier\", \"Relay\"", "before Relay became", "name, Relay, count", "Support/relay/", "(?:relay|graphelier)", ".relay", "\"relay\"",
    "relay.workflow.schema.json", "relay-project", "relay-workflow", "relay-tool", "relay-share.json", "relay_run", "relay_app", "\"relay_\"", "relay:",
    // names two copies of a tool in one process share, or leave on disk for the other to find
    "_relay_locks", "_relay_edit_", "_relay_shell_", "_relay_codegraph_", "relay-index-", "\"relay.\"",
];

/// Does `line` say "relay" in another way than those `allowed`? "grelay", the command and prefix before `graphlr`, never is.
fn old_name(line: &str, allowed: &[&[&str]]) -> bool {
    if line.to_lowercase().contains("grelay") {
        return true;
    }
    let mut line = line.to_string();
    let mut all: Vec<&str> = allowed.concat();
    all.sort_by_key(|a| std::cmp::Reverse(a.len()));
    for a in all {
        line = line.replace(a, " ");
    }
    line.to_lowercase().contains("relay")
}

/// The app was called Relay (`docs/RENAME_PLAN.md`). A place that needs the old name goes through `brand.rs`; a new one
/// that cannot is added to the lists above.
#[test]
fn the_old_name_is_only_where_it_is_needed() {
    // what git tracks or would add: build output and the user's own runs do not count. Not a checkout: nothing to list
    let Ok(out) = std::process::Command::new("git").args(["ls-files", "--cached", "--others", "--exclude-standard"]).current_dir(root()).output() else { return };
    let list = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() || list.is_empty() {
        return;
    }
    let mut left = vec![];
    for path in list.lines().filter(|p| root().join(p).is_file()) {
        let old_workflow = path.ends_with(".relay.json") || path.starts_with("workflows/dev_pipeline-trace-");
        if OLD_NAME_FILES.contains(&path) || old_workflow {
            continue;
        }
        if old_name(path, &[]) {
            left.push(format!("the name of {path}"));
        }
        let Ok(text) = std::fs::read_to_string(root().join(path)) else { continue }; // a picture or a font
        // the runner in an example is a copy of the one in `tools/`
        let code = ["src/", "tools/", "fixtures/"].iter().any(|d| path.starts_with(d)) || path.ends_with("/runner/graphelier_run.py");
        let allowed: &[&[&str]] = if code { &[&IN_TEXT, &IN_CODE] } else { &[&IN_TEXT] };
        left.extend(text.lines().enumerate().filter(|(_, l)| old_name(l, allowed)).map(|(i, l)| format!("{path}:{}: {}", i + 1, l.trim().chars().take(120).collect::<String>())));
    }
    assert!(left.is_empty(), "the old name \"Relay\" in {} places:\n{}", left.len(), left.join("\n"));
}

#[test]
fn the_old_name_is_told_from_the_new_one() {
    let bad = |l: &str| old_name(l, &[&IN_TEXT]);
    assert!(bad("Relay is an app") && bad("run relay --dump") && bad("set RELAY_MODEL") && bad("a graphlr and a Relay") && bad("run grelay --dump") && bad("set GRELAY_MODEL"));
    assert!(old_name("set GRELAY_MODEL", &[&IN_TEXT, &IN_CODE]), "allowing RELAY_ in code does not let GRELAY_ through");
    assert!(!bad("run graphlr, set GRAPHLR_MODEL") && !bad("it was called Relay before; ~/.relay stays"));
}
