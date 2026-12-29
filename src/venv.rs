//! Graphelier's own virtual environment (Settings > Python): `~/.graphelier/venv`, filled with the packages the open workflow
//! needs, for local runs.
//!
//! Nothing happens without a click, and the page lists the packages first: installing one runs its code. The work is
//! done on a thread (create the environment when it is not there, then `pip install -r`), without a shell, and its
//! output goes to a log file next to the environment, which the page shows the end of.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::Duration;

/// Graphelier's environment under `home`: always `.graphelier/venv`. An environment left in `.relay/venv` is not used
/// (its scripts name that folder, so it cannot be moved); create this one instead.
pub fn dir_in(home: &Path) -> PathBuf {
    home.join(crate::brand::HIDDEN).join("venv")
}

/// Where the environment lives. Tests have none, so that they never touch the developer's own.
pub fn default_dir() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(dir_in(&crate::config::home_dir()?))
}

/// The environment's interpreter.
pub fn python_in(dir: &Path) -> PathBuf {
    if cfg!(windows) {
        dir.join("Scripts").join("python.exe")
    } else {
        dir.join("bin").join("python")
    }
}

/// The Python to make the environment with when the user names none: the default packages need 3.11 or newer, and an app
/// started from the Dock has a short `PATH` whose `python3` is often older, so versioned names are looked for first,
/// also where Homebrew and MacPorts put them.
pub fn find_base(path_var: Option<&std::ffi::OsStr>) -> String {
    let mut dirs: Vec<PathBuf> = path_var.map(|v| std::env::split_paths(v).collect()).unwrap_or_default();
    if !cfg!(windows) {
        dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"].map(PathBuf::from));
    }
    for name in ["python3.13", "python3.12", "python3.11", "python3.14"] {
        if let Some(p) = dirs.iter().map(|d| d.join(name)).find(|p| p.is_file()) {
            return p.display().to_string();
        }
    }
    if cfg!(windows) { "python" } else { "python3" }.to_string()
}

/// The project a requirement line names, normalised (`LangChain_Core>=1` -> `langchain-core`); `None` for blank lines,
/// comments, options and paths.
pub fn package_name(line: &str) -> Option<String> {
    let l = line.trim();
    if !l.chars().next().is_some_and(|c| c.is_ascii_alphanumeric()) || l.contains("://") && !l.contains('@') {
        return None;
    }
    let name: String = l.chars().take_while(|c| c.is_ascii_alphanumeric() || "-_.".contains(*c)).collect();
    Some(name.to_ascii_lowercase().replace(['_', '.'], "-"))
}

/// `existing` with the package lines of `extra` it does not already name appended. Pins, comments and order stay, so a
/// project file keeps what the user wrote and still receives a package added to the default list.
pub fn add_missing(existing: &str, extra: &str) -> String {
    let mut names: Vec<String> = existing.lines().filter_map(package_name).collect();
    let mut out = existing.replace("\r\n", "\n");
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    for line in extra.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        match package_name(l) {
            Some(n) if names.contains(&n) => continue,
            Some(n) => names.push(n),
            None => continue,
        }
        out.push_str(l);
        out.push('\n');
    }
    out
}

/// The requirements file to install: the project's own lines (when it has a file), then what the workflow needs and
/// the file does not name. The tool library package is left out: it is not on a package index, and Graphelier puts it on
/// `PYTHONPATH` for every local run.
pub fn merge_requirements(file: Option<&str>, generated: &str, extra: &[&str]) -> String {
    let own = [crate::toolpkg::DIST, "relay-tools"];
    let mut names: Vec<String> = vec![];
    let mut out = String::new();
    for line in file.unwrap_or("").lines().chain(generated.lines()).chain(extra.iter().copied()) {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        match package_name(l) {
            Some(n) if own.contains(&n.as_str()) || names.contains(&n) => continue,
            Some(n) => names.push(n),
            None => {}
        }
        out.push_str(l);
        out.push('\n');
    }
    out
}

/// An installation that is running or has ended.
pub struct Job {
    rx: Receiver<Result<(), String>>,
    cancel: Arc<AtomicBool>,
    pub log: PathBuf,
}

impl Job {
    /// The result, once. `None` while it runs.
    pub fn poll(&self) -> Option<Result<(), String>> {
        match self.rx.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err("the installation stopped unexpectedly".into())),
        }
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Create the environment in `dir` with `base` (when it has no interpreter yet) and install `requirements` into it.
pub fn start(base: &str, dir: &Path, requirements: &str) -> Result<Job, String> {
    let home = dir.parent().ok_or("the environment has no parent folder")?.to_path_buf();
    crate::safefs::private_dir(&home).map_err(|e| format!("couldn't create {}: {e}", home.display()))?;
    let list = home.join("venv-requirements.txt");
    crate::safefs::write_atomic(&list, requirements.as_bytes(), None).map_err(|e| format!("couldn't write {}: {e}", list.display()))?;
    let log = home.join("venv-install.log");
    // A fresh file each time: whatever is at the path (a link too) is removed, not written through.
    let _ = std::fs::remove_file(&log);
    let out = crate::safefs::create_private(&log).map_err(|e| format!("couldn't write {}: {e}", log.display()))?;
    let (tx, rx) = channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let (flag, base, dir) = (cancel.clone(), base.to_string(), dir.to_path_buf());
    std::thread::spawn(move || {
        let _ = tx.send(install(&base, &dir, &home, &list, out, &flag));
    });
    Ok(Job { rx, cancel, log })
}

fn install(base: &str, dir: &Path, home: &Path, list: &Path, mut log: File, cancel: &AtomicBool) -> Result<(), String> {
    let python = python_in(dir);
    // LangChain 1.5 needs Python 3.11 (`tools/requirements.txt`).
    let check = "import sys; print(sys.version.split()[0]); sys.exit(0 if sys.version_info >= (3, 11) else 3)";
    if python.is_file() {
        // made by an earlier Graphelier, which accepted 3.10: pip would only say that it finds no matching package
        step(Command::new(&python).args(["-I", "-c", check]), home, &log, cancel).map_err(|e| match e {
            Failed::Exit(3) => format!("The environment in {} uses a Python older than 3.11. Delete that folder, then create the environment again.", dir.display()),
            e => e.text(&python.display().to_string()),
        })?;
    } else {
        let _ = writeln!(log, "Creating {} with {base}", dir.display());
        step(Command::new(base).args(["-I", "-c", check]), home, &log, cancel).map_err(|e| match e {
            Failed::Exit(3) => format!("{base} is older than Python 3.11. Name a newer one."),
            e => e.text(base),
        })?;
        step(Command::new(base).args(["-I", "-m", "venv"]).arg(dir), home, &log, cancel).map_err(|e| e.text(base))?;
    }
    let _ = writeln!(log, "Installing the packages");
    let name = python.display().to_string();
    step(Command::new(&python).args(["-I", "-m", "pip", "install", "--disable-pip-version-check", "--no-input", "-r"]).arg(list), home, &log, cancel).map_err(|e| e.text(&name))?;
    let _ = writeln!(log, "Done.");
    Ok(())
}

enum Failed {
    Exit(i32),
    Cancelled,
    Start(String),
}

impl Failed {
    fn text(self, program: &str) -> String {
        match self {
            Failed::Exit(c) => format!("`{program}` failed (exit code {c}); the output says why"),
            Failed::Cancelled => "cancelled".into(),
            Failed::Start(e) => format!("couldn't run `{program}`: {e}"),
        }
    }
}

/// One program of the installation, run in `cwd` (never a project folder: `-m` would import from it) with its output
/// appended to the log. It gets the environment (proxies, index settings) without the variables that look secret.
fn step(cmd: &mut Command, cwd: &Path, log: &File, cancel: &AtomicBool) -> Result<(), Failed> {
    for (k, _) in std::env::vars_os() {
        if k.to_str().is_some_and(crate::scrub::secret_name) {
            cmd.env_remove(&k);
        }
    }
    let clone = || log.try_clone().map_err(|e| Failed::Start(e.to_string()));
    let mut child = cmd.current_dir(cwd).stdin(Stdio::null()).stdout(clone()?).stderr(clone()?).spawn().map_err(|e| Failed::Start(e.to_string()))?;
    loop {
        match child.try_wait() {
            Ok(Some(s)) if s.success() => return Ok(()),
            Ok(Some(s)) => return Err(Failed::Exit(s.code().unwrap_or(-1))),
            Ok(None) if cancel.load(Ordering::Relaxed) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Failed::Cancelled);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(Failed::Start(e.to_string())),
        }
    }
}

/// The last `lines` lines of the log (only its end is read).
pub fn tail(log: &Path, lines: usize) -> String {
    let read = || -> std::io::Result<Vec<u8>> {
        let mut f = File::open(log)?;
        let len = f.metadata()?.len();
        f.seek(SeekFrom::Start(len.saturating_sub(8 * 1024)))?;
        let mut buf = vec![];
        f.take(16 * 1024).read_to_end(&mut buf)?;
        Ok(buf)
    };
    let text = String::from_utf8_lossy(&read().unwrap_or_default()).into_owned();
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = crate::safefs::test_dir().join(format!("venv-{name}"));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn wait(job: &Job) -> Result<(), String> {
        let start = std::time::Instant::now();
        loop {
            if let Some(r) = job.poll() {
                return r;
            }
            assert!(start.elapsed().as_secs() < 30, "no answer: {}", tail(&job.log, 20));
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn requirements_merge_the_projects_file_with_what_the_workflow_needs() {
        let file = "# mine\nlanggraph==1.2.1\nLangChain_OpenAI\n--extra-index-url https://example.invalid/simple\n";
        let generated = "# generated\nlanggraph>=1.2,<2\nlangchain>=1.5,<2\nlangchain-openai\nrelay-tools>=0.3.0\n";
        let got = merge_requirements(Some(file), generated, &["langfuse", "langchain"]);
        assert_eq!(got, "langgraph==1.2.1\nLangChain_OpenAI\n--extra-index-url https://example.invalid/simple\nlangchain>=1.5,<2\nlangfuse\n");
    }

    #[test]
    fn missing_default_packages_are_appended_and_a_pin_stays() {
        let got = add_missing("langgraph==1.2.0\n# mine\n", "langgraph>=1.2,<2\nlangchain-openai\n");
        assert_eq!(got, "langgraph==1.2.0\n# mine\nlangchain-openai\n");
        assert_eq!(add_missing("langchain_openai\n", "langchain-openai\n"), "langchain_openai\n");
    }

    #[test]
    fn the_environment_is_always_under_the_new_home_folder() {
        let home = scratch("rename");
        assert_eq!(dir_in(&home), home.join(".graphelier/venv"));
        std::fs::create_dir_all(home.join(".relay/venv/bin")).unwrap();
        std::fs::create_dir_all(home.join(".graphelier")).unwrap();
        assert_eq!(dir_in(&home), home.join(".graphelier/venv"), "an environment left in .relay is not used");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[cfg(unix)]
    #[test]
    fn it_creates_the_environment_once_and_installs_into_it() {
        use std::os::unix::fs::PermissionsExt;
        let root = scratch("install");
        let dir = dir_in(&root);
        // a stand-in for Python: `-m venv DIR` writes an interpreter that records what it is asked to do
        let base = root.join("python");
        std::fs::write(&base, "#!/bin/sh\nif [ \"$3\" = venv ]; then mkdir -p \"$4/bin\"; printf '#!/bin/sh\\necho \"pip $*\"\\n' > \"$4/bin/python\"; chmod +x \"$4/bin/python\"; echo made; fi\n").unwrap();
        std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o755)).unwrap();
        let job = start(&base.display().to_string(), &dir, "langgraph\n").unwrap();
        assert_eq!(wait(&job), Ok(()), "{}", tail(&job.log, 20));
        let log = tail(&job.log, 20);
        assert!(log.contains("made") && log.contains("pip -I -m pip install") && log.ends_with("Done."), "{log}");
        assert_eq!(std::fs::read_to_string(root.join(".graphelier/venv-requirements.txt")).unwrap(), "langgraph\n");
        // the environment exists now: only the packages are installed, whatever the base is
        let job = start("/definitely/not/a/python", &dir, "langchain\n").unwrap();
        assert_eq!(wait(&job), Ok(()), "{}", tail(&job.log, 20));
        assert!(!tail(&job.log, 20).contains("Creating"));
        // a missing base is a readable failure
        let job = start("/definitely/not/a/python", &dir_in(&root.join("other")), "x\n").unwrap();
        assert!(wait(&job).is_err_and(|e| e.contains("couldn't run")));
        // a Python that is too old is named, as the base and as the interpreter of an environment made earlier
        let old = "#!/bin/sh\nif [ \"$2\" = -c ]; then exit 3; fi\necho \"pip $*\"\n";
        std::fs::write(&base, old).unwrap();
        let job = start(&base.display().to_string(), &dir_in(&root.join("old-base")), "x\n").unwrap();
        assert!(wait(&job).is_err_and(|e| e.contains("is older than Python 3.11")));
        std::fs::write(python_in(&dir), old).unwrap();
        let job = start(&base.display().to_string(), &dir, "x\n").unwrap();
        assert!(wait(&job).is_err_and(|e| e.contains("older than 3.11. Delete that folder")));
        assert!(!tail(&job.log, 20).contains("pip"), "nothing is installed");
        let _ = std::fs::remove_dir_all(&root);
    }
}
