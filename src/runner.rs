//! Runs a generated LangGraph module in a Python child process and streams its events back.
//!
//! The child is `tools/relay_runner.py` (embedded in the binary). It prints one JSON event per
//! line on stdout; the workflow's own prints go to stderr. Human input is sent back on stdin.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;

use crate::json::{self, Value};

const RUNNER_PY: &str = include_str!("../tools/relay_runner.py");

pub enum Msg {
    /// A parsed event from the runner's stdout.
    Event(Value),
    /// A line from stderr (prints and warnings from the workflow, Python tracebacks).
    Log(String),
    /// The process ended (exit code, if it had one).
    Exit(Option<i32>),
}

pub struct Handle {
    child: Child,
    stdin: Option<ChildStdin>,
    rx: Receiver<Msg>,
    eofs: usize,
    exited: bool,
}

/// Where the runner script is written (it is tiny; rewriting it keeps it in step with the app).
fn script_path() -> Result<PathBuf, String> {
    let dir = std::env::temp_dir().join("relay-runner");
    std::fs::create_dir_all(&dir).map_err(|e| format!("couldn't create {}: {e}", dir.display()))?;
    let path = dir.join("relay_runner.py");
    std::fs::write(&path, RUNNER_PY).map_err(|e| format!("couldn't write {}: {e}", path.display()))?;
    Ok(path)
}

/// `python` to use: an explicit setting, else the project's `.venv`, else `python3`.
pub fn default_python(cwd: &Path) -> String {
    for rel in [".venv/bin/python", "venv/bin/python", ".venv/Scripts/python.exe"] {
        let p = cwd.join(rel);
        if p.exists() {
            return p.display().to_string();
        }
    }
    "python3".into()
}

impl Handle {
    pub fn spawn(python: &str, module: &Path, input: &str, recursion_limit: u32, mock: bool) -> Result<Handle, String> {
        let script = script_path()?;
        let dir = module.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
        let mut cmd = Command::new(python);
        cmd.arg(&script)
            .arg(module)
            .arg("--input")
            .arg(input)
            .arg("--recursion-limit")
            .arg(recursion_limit.to_string())
            .current_dir(dir)
            .env("PYTHONUNBUFFERED", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if mock {
            cmd.arg("--mock");
        }
        let mut child = cmd.spawn().map_err(|e| format!("couldn't start `{python}`: {e}. Set the Python path in the Run tab."))?;
        let (tx, rx) = mpsc::channel();
        if let Some(out) = child.stdout.take() {
            let tx = tx.clone();
            thread::spawn(move || {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    let msg = match json::parse(&line) {
                        Ok(v) => Msg::Event(v),
                        Err(_) => Msg::Log(line),
                    };
                    if tx.send(msg).is_err() {
                        return;
                    }
                }
                let _ = tx.send(Msg::Log(String::new())); // end-of-stream marker, see `poll`
            });
        }
        if let Some(err) = child.stderr.take() {
            let tx = tx.clone();
            thread::spawn(move || {
                for line in BufReader::new(err).lines().map_while(Result::ok) {
                    if tx.send(Msg::Log(line)).is_err() {
                        return;
                    }
                }
                let _ = tx.send(Msg::Log(String::new()));
            });
        }
        let stdin = child.stdin.take();
        Ok(Handle { child, stdin, rx, eofs: 0, exited: false })
    }

    /// Everything that arrived since the last call. Ends with `Msg::Exit` once the process is gone.
    pub fn poll(&mut self) -> Vec<Msg> {
        let mut out = vec![];
        while let Ok(m) = self.rx.try_recv() {
            match m {
                // An empty log line is the marker each reader thread sends when its pipe closes.
                Msg::Log(l) if l.is_empty() => self.eofs += 1,
                m => out.push(m),
            }
        }
        if self.eofs >= 2 && !self.exited {
            self.exited = true;
            let code = self.child.wait().ok().and_then(|s| s.code());
            out.push(Msg::Exit(code));
        }
        out
    }

    #[cfg(test)]
    pub fn running(&self) -> bool {
        !self.exited
    }

    /// Send a reply (one line) to a waiting `interrupt` / breakpoint.
    pub fn reply(&mut self, text: &str) {
        if let Some(s) = self.stdin.as_mut() {
            let line = text.replace(['\r', '\n'], " ");
            let _ = writeln!(s, "{line}");
            let _ = s.flush();
        }
    }

    pub fn stop(&mut self) {
        self.stdin = None;
        let _ = self.child.kill();
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.stop();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn python() -> Option<String> {
        Command::new("python3").arg("-c").arg("import langgraph").output().ok().filter(|o| o.status.success()).map(|_| "python3".into())
    }

    fn collect(h: &mut Handle) -> Vec<Msg> {
        let mut all = vec![];
        let t = Instant::now();
        while h.running() && t.elapsed() < Duration::from_secs(60) {
            all.extend(h.poll());
            thread::sleep(Duration::from_millis(20));
        }
        all
    }

    #[test]
    fn runs_the_authoring_demo_with_a_mock_model_and_human_reply() {
        let Some(py) = python() else { return }; // needs a Python with langgraph; skipped otherwise
        let text = std::fs::read_to_string("fixtures/authoring_demo.relay.json").unwrap();
        let loaded = crate::project::from_json(&text).unwrap();
        let dir = std::env::temp_dir().join("relay-test-run");
        std::fs::create_dir_all(&dir).unwrap();
        let module = dir.join("authoring_demo.py");
        std::fs::write(&module, crate::export::langgraph_python(&loaded.graph, &loaded.name)).unwrap();
        let input = loaded.graph.default_input_json();
        let mut h = Handle::spawn(&py, &module, &input, 25, true).unwrap();

        let mut events: Vec<Value> = vec![];
        let t = Instant::now();
        let mut replied = false;
        while h.running() && t.elapsed() < Duration::from_secs(60) {
            for m in h.poll() {
                if let Msg::Event(v) = m {
                    if v.s("event") == "interrupt" && !replied {
                        h.reply("approved");
                        replied = true;
                    }
                    events.push(v);
                }
            }
            thread::sleep(Duration::from_millis(20));
        }
        let kinds: Vec<String> = events.iter().map(|e| e.s("event")).collect();
        assert_eq!(kinds.first().map(String::as_str), Some("start"), "{kinds:?}");
        assert!(kinds.contains(&"interrupt".to_string()), "{kinds:?}");
        let done = events.iter().find(|e| e.s("event") == "done").expect("the run finishes");
        let state = done.get("state").unwrap();
        assert_eq!(state.s("approval"), "approved");
        assert_eq!(state.f("counter", -1.0), 1.0);
        let order: Vec<String> = events.iter().filter(|e| e.s("event") == "update").map(|e| e.s("node")).collect();
        assert_eq!(order, ["answerer", "approve", "stamp"]);
    }

    #[test]
    fn reports_python_errors_as_events() {
        let Some(py) = python() else { return };
        let dir = std::env::temp_dir().join("relay-test-run");
        std::fs::create_dir_all(&dir).unwrap();
        let module = dir.join("broken.py");
        std::fs::write(&module, "raise ValueError('boom')\n").unwrap();
        let mut h = Handle::spawn(&py, &module, "{}", 25, true).unwrap();
        let msgs = collect(&mut h);
        let err = msgs.iter().find_map(|m| match m {
            Msg::Event(v) if v.s("event") == "error" => Some(v.s("message")),
            _ => None,
        });
        assert_eq!(err.as_deref(), Some("ValueError: boom"));
    }

    #[test]
    fn a_missing_python_is_a_readable_error() {
        let e = Handle::spawn("/definitely/not/python", Path::new("x.py"), "{}", 25, true).err().unwrap();
        assert!(e.contains("couldn't start"), "{e}");
    }
}
