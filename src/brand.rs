//! The names other people's files and environments hold: as Graphelier writes them, and as it did when it was called
//! Relay. Both are read everywhere. New files get the new names (`WRITE`); a file or folder that has old ones keeps them.
//! See `docs/RENAME_PLAN.md`.
//!
//! Between the two, versions 0.1.0 to 0.1.4 called the command `grelay` and the variables `GRELAY_X`. Those names are not
//! read (decided 30 December 2026), but `GRELAY_X` contains `RELAY_X`: compare whole names, never with a plain `contains`.

use std::ffi::OsStr;
use std::path::Path;

/// The file names and formats of a project folder. A folder keeps the set it was written with.
#[derive(Debug, PartialEq, Eq)]
pub struct Names {
    pub manifest: &'static str,
    pub layout: &'static str,
    pub schema: &'static str,
    pub runner: &'static str,
    /// The Python module name of `runner`.
    pub runner_module: &'static str,
    pub project_format: &'static str,
    pub layout_format: &'static str,
    /// The oldest runner that reads this format. A folder with the old names keeps working with the runner it has.
    pub runtime: u32,
}

pub static RELAY: Names = Names {
    manifest: "relay.workflow.json",
    layout: "relay.layout.json",
    schema: "relay.workflow.schema.json",
    runner: "runner/relay_run.py",
    runner_module: "relay_run",
    project_format: "relay-project",
    layout_format: "relay-layout",
    runtime: 54,
};

pub static GRAPHELIER: Names = Names {
    manifest: "graphelier.workflow.json",
    layout: "graphelier.layout.json",
    schema: "graphelier.workflow.schema.json",
    runner: "runner/graphelier_run.py",
    runner_module: "graphelier_run",
    project_format: "graphelier-project",
    layout_format: "graphelier-layout",
    runtime: 55,
};

/// What a new project folder gets.
pub static WRITE: &Names = &GRAPHELIER;

/// Both sets, the one that wins first.
pub static ALL: [&Names; 2] = [&GRAPHELIER, &RELAY];

/// The version of this build, shown in Settings > General and by `graphlr --version`. A release build takes it from the tag
/// it was built from: `build_production.sh` sets `GRAPHELIER_VERSION` at compile time. Any other build uses the version in
/// `Cargo.toml`, so `cargo build` needs no environment. A workflow's own version (`Settings::version`) is not this one.
pub const APP_VERSION: &str = match option_env!("GRAPHELIER_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

/// The program's name and version as it states them, e.g. "Graphelier 0.1.0".
pub fn version_line() -> String {
    format!("Graphelier {APP_VERSION}")
}

impl Names {
    /// The names the project in `dir` uses; `None` when it holds none.
    pub fn in_dir(dir: &Path) -> Option<&'static Names> {
        ALL.into_iter().find(|n| dir.join(n.manifest).is_file())
    }
}

/// Is this the path of a project's definition file (it need not exist)?
pub fn is_manifest(path: &Path) -> bool {
    path.file_name().is_some_and(|f| ALL.iter().any(|n| f == OsStr::new(n.manifest)))
}

/// Is `found`, the `format` of a file, this kind (`project`, `layout`, `workflow`, `tool`, `share`) under either name?
pub fn is_format(found: &str, kind: &str) -> bool {
    ["graphelier-", "relay-"].iter().any(|p| found.strip_prefix(p) == Some(kind))
}

/// JSON text about to replace the file at `path`: when that file has the old format names (`relay-..`), so does the result.
/// An older build, or a runner in a CI job, may still read it.
pub fn keep_formats(text: String, path: &Path) -> String {
    let old = crate::safefs::read_text(path).ok().and_then(|t| crate::json::parse(&t).ok()).is_some_and(|v| v.s("format").starts_with("relay-"));
    // inside a string the quotes are escaped, so this only finds real keys
    if old { text.replace("\"format\": \"graphelier-", "\"format\": \"relay-") } else { text }
}

/// File names of a workflow kept in one file.
pub fn is_single_file(name: &str) -> bool {
    name.ends_with(".relay.json") || name.ends_with(".graphelier.json")
}

/// The template an origin id names: `relay:run_shell` or `graphelier:run_shell`.
pub fn starter_name(id: &str) -> Option<&str> {
    id.strip_prefix(crate::tooltpl::SOURCE_PREFIX).or_else(|| id.strip_prefix("relay:"))
}

// ---- hidden folders ------------------------------------------------------------------------------

/// The hidden folder in the user's home (settings, tools, Python environment) and next to a project (run history).
pub const HIDDEN: &str = ".graphelier";
/// Its name before.
pub const OLD_HIDDEN: &str = ".relay";

/// The hidden folder of `base` that has `what` in it: an old one that does stays in use until the new one has it too.
pub fn hidden_dir(base: &Path, what: &str) -> std::path::PathBuf {
    let (new, old) = (base.join(HIDDEN), base.join(OLD_HIDDEN));
    if old.join(what).is_dir() && !new.join(what).is_dir() { old } else { new }
}

/// Is `path` a hidden folder of the app, under either name?
pub fn is_hidden(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n == HIDDEN || n == OLD_HIDDEN)
}

// ---- environment variables ------------------------------------------------------------------------

const OLD_VAR: &str = "RELAY_";
const NEW_VAR: &str = "GRAPHLR_";

/// The app's own settings, which are no variables of the user's.
pub fn is_own_var(name: &str) -> bool {
    twin(name).is_some()
}

/// The other name of one of the app's variables: `GRAPHLR_X` for `RELAY_X` and back.
pub fn twin(name: &str) -> Option<String> {
    if let Some(rest) = name.strip_prefix(NEW_VAR) {
        return Some(format!("{OLD_VAR}{rest}"));
    }
    name.strip_prefix(OLD_VAR).map(|rest| format!("{NEW_VAR}{rest}"))
}

/// The name to use now when `name` is an old one, for the notice next to it. It still works and is never changed unasked.
pub fn renamed(name: &str) -> Option<String> {
    name.strip_prefix(OLD_VAR).filter(|rest| !rest.is_empty()).map(|rest| format!("{NEW_VAR}{rest}"))
}

/// Do both names mean the same variable?
pub fn same_var(a: &str, b: &str) -> bool {
    a == b || twin(a).as_deref() == Some(b)
}

/// The value of `name` in one place that may hold it under either name: the new name wins, then the old one; an empty
/// value only counts when the other name has none. `graphelier_run.alias_env` is the same rule.
pub fn lookup(name: &str, get: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let Some(other) = twin(name) else { return get(name) };
    let (new, old) = if name.starts_with(NEW_VAR) { (get(name), get(&other)) } else { (get(&other), get(name)) };
    match (new, old) {
        (Some(n), Some(o)) if n.is_empty() => Some(o),
        (n, o) => n.or(o),
    }
}

/// A variable of the shell the app was started from.
pub fn shell(name: &str) -> Option<String> {
    lookup(name, &|k| std::env::var(k).ok())
}

/// Put one layer of variables over `out`. A variable replaces the one below it whichever name either has, so an old name
/// in a lower layer never beats a new name in a higher one.
pub fn put_layer(out: &mut Vec<(String, String)>, layer: Vec<(String, String)>) {
    let get = |k: &str| layer.iter().rev().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    let mut done: Vec<&str> = vec![];
    for (name, _) in &layer {
        if done.iter().any(|d| same_var(d, name)) {
            continue;
        }
        done.push(name);
        let value = lookup(name, &get).unwrap_or_default();
        match out.iter_mut().find(|(n, _)| same_var(n, name)) {
            Some(slot) => *slot = (name.clone(), value),
            None => out.push((name.clone(), value)),
        }
    }
}

/// `env` with each of the app's variables under both names, for a process: tools that only know one name work, and
/// neither name lets a value of the shell through.
pub fn both(env: &[(String, String)]) -> Vec<(String, String)> {
    env.iter().flat_map(|(k, v)| std::iter::once((k.clone(), v.clone())).chain(twin(k).map(|t| (t, v.clone())))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn the_version_line_names_the_app_and_its_version() {
        assert_eq!(version_line(), format!("Graphelier {APP_VERSION}"));
        assert!(!APP_VERSION.is_empty(), "no version was compiled in");
    }

    #[test]
    fn without_a_release_tag_the_version_is_the_one_in_cargo_toml() {
        // The tests run without GRAPHELIER_VERSION, as `cargo test` does; a release build sets it to its tag.
        if option_env!("GRAPHELIER_VERSION").is_none() {
            assert_eq!(APP_VERSION, env!("CARGO_PKG_VERSION"));
        }
    }

    #[test]
    fn the_new_name_of_a_variable_wins_and_an_empty_one_does_not_hide_the_other() {
        let find = |list: &[(&str, &str)], name: &str| {
            let v = vars(list);
            lookup(name, &|k| v.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()))
        };
        for name in ["RELAY_X", "GRAPHLR_X"] {
            assert_eq!(find(&[("RELAY_X", "old")], name).as_deref(), Some("old"));
            assert_eq!(find(&[("GRAPHLR_X", "new")], name).as_deref(), Some("new"));
            assert_eq!(find(&[("RELAY_X", "old"), ("GRAPHLR_X", "new")], name).as_deref(), Some("new"));
            assert_eq!(find(&[("RELAY_X", "old"), ("GRAPHLR_X", "")], name).as_deref(), Some("old"));
            assert_eq!(find(&[("GRAPHLR_X", "")], name).as_deref(), Some(""), "set to nothing is not the same as not set");
            assert_eq!(find(&[("X", "other")], name), None);
        }
        assert!(twin("GRAPHLR_X").as_deref() == Some("RELAY_X") && twin("MY_RELAY_X").is_none() && twin("LLM_MODEL").is_none());
        assert!(renamed("RELAY_X").as_deref() == Some("GRAPHLR_X") && renamed("GRAPHLR_X").is_none() && renamed("RELAY_").is_none());
        // the prefix of 0.1.0 to 0.1.4 is nobody's other name
        assert!(twin("GRELAY_X").is_none() && renamed("GRELAY_X").is_none() && !same_var("GRELAY_X", "GRAPHLR_X"));
        assert_eq!(find(&[("GRELAY_X", "between")], "GRAPHLR_X"), None);
    }

    #[test]
    fn a_higher_layer_wins_whichever_name_it_uses() {
        for (low, high) in [("RELAY_X", "GRAPHLR_X"), ("GRAPHLR_X", "RELAY_X")] {
            let mut out = vars(&[(low, "profile"), ("LLM_MODEL", "m")]);
            put_layer(&mut out, vars(&[(high, "workflow")]));
            assert_eq!(out, vars(&[(high, "workflow"), ("LLM_MODEL", "m")]));
            assert_eq!(both(&out), vars(&[(high, "workflow"), (low, "workflow"), ("LLM_MODEL", "m")]), "nothing of the shell shows through");
        }
        let mut out = vec![];
        put_layer(&mut out, vars(&[("RELAY_X", "old"), ("GRAPHLR_X", "new"), ("A", "1"), ("A", "2")]));
        assert_eq!(out, vars(&[("RELAY_X", "new"), ("A", "2")]), "one entry per variable");
    }
}
