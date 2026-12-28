//! Keeps `AGENTS.md` and `docs/agents/` true: the file map is complete, linked files and named tests exist, and the
//! core file stays short.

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
