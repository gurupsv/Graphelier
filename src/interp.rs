//! Which Python interpreter a run uses, and why.
//!
//! The setting is a text: empty or `auto` lets Relay look for a virtual environment (`.venv` or `venv`) in the
//! project folder and, failing that, in the folders above it (a workflow saved in `workflows/` of a repository whose
//! `.venv` sits at the top); an id from the interpreter list (settings) stands for that entry's path; anything
//! else is used as typed. Nothing here starts a process: finding and naming an interpreter only looks at files.
//!
//! The folder searched is the project's, never the folder Relay was launched from: started from the Dock that is
//! `/`, which used to make every run fall back to `python3` whatever the project had.

use std::path::{Path, PathBuf};

use crate::config::Interpreter;

/// An interpreter and the reason it was chosen, for the Run options and the run log.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub path: String,
    pub why: String,
}

/// Where a virtual environment keeps its interpreter, relative to the folder that holds it.
const VENV_PYTHON: [&str; 4] = [".venv/bin/python", "venv/bin/python", ".venv/Scripts/python.exe", "venv/Scripts/python.exe"];
/// How many folders above the project are searched.
const LEVELS_UP: usize = 4;

/// The interpreter of a virtual environment in `dir` or one of the folders above it (nearest first).
pub fn find_venv(dir: &Path) -> Option<(PathBuf, usize)> {
    dir.ancestors().take(LEVELS_UP + 1).enumerate().find_map(|(up, d)| VENV_PYTHON.iter().map(|rel| d.join(rel)).find(|p| p.is_file()).map(|p| (p, up)))
}

fn is_set(setting: &str) -> bool {
    let s = setting.trim();
    !s.is_empty() && !s.eq_ignore_ascii_case("auto")
}

/// The interpreter to use. `tab` is the Run options' override of one workflow tab, `profile` the interpreter setting
/// of the selected profile (Settings -> Python); both may be empty or `auto`. A setting that is the id of a listed
/// interpreter stands for its path, anything else is a command or path as typed.
pub fn resolve(tab: &str, profile: &str, project_dir: &Path, list: &[Interpreter]) -> Choice {
    let (setting, from) = if is_set(tab) {
        (tab.trim(), "set in the Run options")
    } else if is_set(profile) {
        (profile.trim(), "chosen in Settings > Python")
    } else {
        return auto(project_dir);
    };
    match list.iter().find(|i| i.id == setting) {
        Some(i) => Choice { path: i.path.clone(), why: format!("interpreter “{}”, {from}", i.label) },
        None => Choice { path: setting.to_string(), why: from.to_string() },
    }
}

fn auto(project_dir: &Path) -> Choice {
    match find_venv(project_dir) {
        Some((path, 0)) => Choice { why: format!("virtual environment in the project folder ({})", project_dir.display()), path: path.display().to_string() },
        Some((path, _)) => {
            let home = path.ancestors().nth(3).map_or_else(String::new, |d| d.display().to_string());
            Choice { why: format!("virtual environment in {home}, above the project folder"), path: path.display().to_string() }
        }
        None => Choice { path: "python3".to_string(), why: "no .venv or venv in the project folder or above it: python3 from PATH".to_string() },
    }
}

// ---- detecting interpreters (looks at files only) ---------------------------------------------

/// An interpreter found on this computer that the user may add to the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    pub path: String,
    pub label: String,
}

const MAX_CANDIDATES: usize = 60;

/// Interpreters that exist as files: a virtual environment of the project, `python3` / `python` / `python3.N` on
/// `PATH`, pyenv versions, conda / mamba environments and uv-managed Pythons under `home`. **Nothing is executed**:
/// only directory listings and `is_file` checks. The arguments are what is looked at, so a test can point them at a
/// made-up tree.
pub fn detect(home: Option<&Path>, path_var: Option<&std::ffi::OsStr>, project_dir: &Path) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = vec![];
    let mut add = |path: PathBuf, label: String| {
        let path = path.display().to_string();
        if out.len() < MAX_CANDIDATES && !out.iter().any(|c| c.path == path) {
            out.push(Candidate { path, label });
        }
    };
    if let Some((py, _)) = find_venv(project_dir) {
        let env = py.ancestors().nth(3).and_then(|d| d.file_name()).and_then(|n| n.to_str()).unwrap_or("venv");
        let env_dir = py.ancestors().nth(2).and_then(|d| d.file_name()).and_then(|n| n.to_str()).unwrap_or("venv");
        add(py.clone(), format!("project {env_dir} ({env})"));
    }
    if let Some(var) = path_var {
        for dir in std::env::split_paths(var) {
            for name in ["python3", "python"] {
                let p = dir.join(name);
                if p.is_file() {
                    add(p, format!("{name} on PATH ({})", dir.display()));
                }
            }
            if let Ok(rd) = std::fs::read_dir(&dir) {
                let mut versions: Vec<String> = rd
                    .filter_map(|e| e.ok()?.file_name().into_string().ok())
                    .filter(|n| n.strip_prefix("python3.").is_some_and(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_digit())))
                    .collect();
                versions.sort();
                for n in versions {
                    let p = dir.join(&n);
                    if p.is_file() {
                        add(p, format!("{n} on PATH ({})", dir.display()));
                    }
                }
            }
        }
    }
    if let Some(home) = home {
        let subdirs = |d: PathBuf| -> Vec<PathBuf> {
            let mut v: Vec<PathBuf> = std::fs::read_dir(d).map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.is_dir()).collect()).unwrap_or_default();
            v.sort();
            v
        };
        let name = |p: &Path| p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
        for d in subdirs(home.join(".pyenv/versions")) {
            add(d.join("bin/python"), format!("pyenv {}", name(&d)));
        }
        for root in ["anaconda3", "miniconda3", "miniforge3", "mambaforge", "micromamba", ".conda"] {
            let root_dir = home.join(root);
            let base = root_dir.join("bin/python");
            if base.is_file() {
                add(base, format!("conda base ({root})"));
            }
            for env in subdirs(root_dir.join("envs")) {
                add(env.join("bin/python"), format!("conda env {}", name(&env)));
            }
        }
        for uv in [".local/share/uv/python", "Library/Application Support/uv/python"] {
            for d in subdirs(home.join(uv)) {
                add(d.join("bin/python3"), format!("uv {}", name(&d)));
            }
        }
    }
    out.retain(|c| Path::new(&c.path).is_file());
    out
}

// ---- checking an interpreter (runs it, on request) ---------------------------------------------

/// What `verify` found out about an interpreter.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    /// Python's version, empty when the interpreter could not be run.
    pub version: String,
    /// The packages Relay's runs use, with their version when installed.
    pub packages: Vec<(String, Option<String>)>,
    /// Why it could not be checked.
    pub error: Option<String>,
}

impl Report {
    fn failed(why: impl Into<String>) -> Report {
        Report { version: String::new(), packages: vec![], error: Some(why.into()) }
    }

    /// Packages a run needs that are not installed.
    pub fn missing(&self) -> Vec<&str> {
        ["langgraph", "langchain"].into_iter().filter(|n| self.packages.iter().any(|(p, v)| p == n && v.is_none())).collect()
    }
}

/// The program `verify` runs. A fixed text: nothing from the user's files or settings is put into it.
const CHECK_SCRIPT: &str = r#"
import sys, json
from importlib import metadata
names = ["langgraph", "langchain", "langchain-core", "langfuse", "langchain-anthropic", "langchain-openai"]
found = []
for n in names:
    try:
        found.append([n, metadata.version(n)])
    except Exception:
        found.append([n, None])
print(json.dumps({"version": sys.version.split()[0], "packages": found}))
"#;

const CHECK_SECONDS: u64 = 20;

/// The variables a check passes on: finding programs, the user's folder (pyenv shims, `pip --user` packages), the
/// language, and what Windows needs to start a process at all.
const CHECK_ENV: [&str; 14] = ["PATH", "HOME", "LANG", "LC_ALL", "LC_CTYPE", "PYENV_ROOT", "PYENV_VERSION", "SystemRoot", "PATHEXT", "TEMP", "TMP", "USERPROFILE", "APPDATA", "LOCALAPPDATA"];

/// Run `<python> -E -c <fixed script>` and read what it prints. Blocks for at most `CHECK_SECONDS`, so call it from a
/// worker thread. The command runs without a shell, in an empty folder (nothing there can shadow a module), with
/// `PYTHON*` variables ignored (`-E`), and no output of it ends anywhere but in the `Report`.
pub fn verify(python: &str) -> Report {
    static CHECKS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = CHECKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = match crate::safefs::runtime_dir().map(|d| d.join(format!("pycheck-{n}"))).and_then(|d| crate::safefs::private_dir(&d).map(|()| d)) {
        Ok(d) => d,
        Err(e) => return Report::failed(format!("couldn't make a folder to check in: {e}")),
    };
    let r = run_check(python, &dir);
    let _ = std::fs::remove_dir_all(&dir);
    r
}

fn run_check(python: &str, dir: &Path) -> Report {
    use std::io::Read;
    use std::process::{Command, Stdio};
    // The file at this path may come with a cloned project (`.venv/bin/python`), and checking it is not running a
    // workflow: it gets what an interpreter needs to start, never the keys Relay's own environment may hold.
    let mut cmd = Command::new(python);
    cmd.env_clear().envs(CHECK_ENV.iter().filter_map(|k| std::env::var_os(k).map(|v| (*k, v))));
    let mut child = match cmd.args(["-E", "-c", CHECK_SCRIPT]).current_dir(dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn() {
        Ok(c) => c,
        Err(e) => return Report::failed(format!("couldn't start `{python}`: {e}")),
    };
    let start = std::time::Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if start.elapsed().as_secs() >= CHECK_SECONDS => {
                let _ = child.kill();
                let _ = child.wait();
                return Report::failed(format!("no answer within {CHECK_SECONDS} seconds"));
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(30)),
            Err(e) => return Report::failed(format!("couldn't wait for `{python}`: {e}")),
        }
    };
    let (mut out, mut err) = (String::new(), String::new());
    if let Some(mut o) = child.stdout.take() {
        let _ = o.read_to_string(&mut out);
    }
    if let Some(mut e) = child.stderr.take() {
        let _ = e.read_to_string(&mut err);
    }
    if !status.success() {
        let last = err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("it exited with an error");
        return Report::failed(last.chars().take(300).collect::<String>());
    }
    match crate::json::parse(out.trim()) {
        Ok(v) => Report {
            version: v.s("version"),
            packages: v.get("packages").map_or(&[][..], crate::json::Value::arr).iter().map(|p| (p.arr().first().and_then(|n| n.str()).unwrap_or("").to_string(), p.arr().get(1).and_then(|n| n.str()).map(str::to_string))).collect(),
            error: None,
        },
        Err(_) => Report::failed("it did not answer like Python"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn venv_in(dir: &Path, rel: &str) -> PathBuf {
        let p = dir.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "").unwrap();
        p
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("relay-interp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn auto_finds_the_virtual_environment_of_the_project_not_of_the_working_folder() {
        let root = scratch("project");
        let project = root.join("flows");
        std::fs::create_dir_all(&project).unwrap();
        // nothing anywhere: python3
        let c = resolve("", "", &project, &[]);
        assert_eq!(c.path, "python3");
        assert!(c.why.contains("python3"), "{}", c.why);
        // a .venv next to the project is found, whatever the working folder is
        let py = venv_in(&project, ".venv/bin/python");
        assert_eq!(resolve("auto", "auto", &project, &[]).path, py.display().to_string());
        assert!(resolve("Auto", "", &project, &[]).why.contains("project folder"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn auto_looks_in_the_folders_above_and_prefers_the_nearest() {
        let root = scratch("above");
        let project = root.join("repo/workflows");
        std::fs::create_dir_all(&project).unwrap();
        let top = venv_in(&root.join("repo"), "venv/bin/python");
        let c = resolve("", "", &project, &[]);
        assert_eq!(c.path, top.display().to_string());
        assert!(c.why.contains("above the project folder"), "{}", c.why);
        let near = venv_in(&project, ".venv/bin/python");
        assert_eq!(resolve("", "", &project, &[]).path, near.display().to_string(), "the nearest one wins");
        // too far up is not searched
        let deep = root.join("repo/a/b/c/d/e");
        std::fs::create_dir_all(&deep).unwrap();
        assert_eq!(resolve("", "", &deep, &[]).path, "python3");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_typed_path_or_a_listed_interpreter_wins_over_auto() {
        let root = scratch("typed");
        venv_in(&root, ".venv/bin/python");
        let list = vec![Interpreter { id: "conda-lg".into(), label: "conda langgraph".into(), path: "/opt/conda/bin/python".into() }];
        assert_eq!(resolve("/usr/bin/python3.12", "", &root, &list), Choice { path: "/usr/bin/python3.12".into(), why: "set in the Run options".into() });
        let c = resolve("conda-lg", "", &root, &list);
        assert_eq!(c.path, "/opt/conda/bin/python");
        assert!(c.why.contains("conda langgraph") && c.why.contains("Run options"), "{}", c.why);
        assert_eq!(resolve("conda-lg", "", &root, &[]).path, "conda-lg", "an id that is not listed is a command, as typed");
        // the profile's choice applies when the tab has none, and the tab's wins over it
        let c = resolve("", "conda-lg", &root, &list);
        assert!(c.path == "/opt/conda/bin/python" && c.why.contains("Settings"), "{c:?}");
        assert_eq!(resolve("/mine/python", "conda-lg", &root, &list).path, "/mine/python");
        assert!(resolve("", "auto", &root, &list).why.contains("virtual environment"), "auto is not a command");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn detect_lists_files_it_finds_and_nothing_else() {
        let root = scratch("detect");
        let home = root.join("home");
        let bin = root.join("bin");
        let project = root.join("proj");
        std::fs::create_dir_all(&project).unwrap();
        venv_in(&project, ".venv/bin/python");
        for f in ["python3", "python3.12", "python3.9", "python3.x", "pip"] {
            venv_in(&bin, f);
        }
        venv_in(&home, ".pyenv/versions/3.11.9/bin/python");
        venv_in(&home, "miniconda3/bin/python");
        venv_in(&home, "miniconda3/envs/lg/bin/python");
        venv_in(&home, ".local/share/uv/python/cpython-3.13/bin/python3");
        std::fs::create_dir_all(home.join("miniconda3/envs/broken/bin")).unwrap(); // no interpreter in it
        let path_var = std::env::join_paths([bin.clone(), root.join("nowhere")]).unwrap();
        let found = detect(Some(&home), Some(&path_var), &project);
        let labels: Vec<&str> = found.iter().map(|c| c.label.as_str()).collect();
        for want in ["project .venv", "python3 on PATH", "python3.12 on PATH", "python3.9 on PATH", "pyenv 3.11.9", "conda base (miniconda3)", "conda env lg", "uv cpython-3.13"] {
            assert!(labels.iter().any(|l| l.starts_with(want)), "{want} in {labels:?}");
        }
        assert!(!labels.iter().any(|l| l.contains("python3.x") || l.contains("pip") || l.contains("broken")), "{labels:?}");
        assert!(found.iter().all(|c| Path::new(&c.path).is_file()));
        assert!(detect(None, None, &root.join("empty")).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn verify_reports_the_version_and_packages_or_a_readable_reason() {
        let bad = verify("/definitely/not/a/python");
        assert!(bad.error.as_deref().is_some_and(|e| e.contains("couldn't start")) && bad.version.is_empty(), "{bad:?}");
        let not_python = verify("true"); // runs, prints nothing
        assert!(not_python.error.is_some(), "{not_python:?}");
        if std::process::Command::new("python3").arg("--version").output().is_err() {
            return;
        }
        let ok = verify("python3");
        assert_eq!(ok.error, None, "{ok:?}");
        assert!(ok.version.starts_with('3'), "{ok:?}");
        assert!(ok.packages.iter().any(|(n, _)| n == "langgraph") && ok.packages.len() == 6, "{ok:?}");
    }
}
