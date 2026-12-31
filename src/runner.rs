//! Runs a generated LangGraph module in a Python child process and streams its events back.
//!
//! The child is `tools/graphelier_runner.py` (embedded in the binary). It prints one JSON event per
//! line on stdout; the workflow's own prints go to stderr. Human input is sent back on stdin.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use crate::json::{self, Value};

const RUNNER_PY: &str = include_str!("../tools/graphelier_runner.py");

pub enum Msg {
    /// A parsed event from the runner's stdout.
    Event(Value),
    /// A line from stderr (prints and warnings from the workflow, Python tracebacks).
    Log(String),
    /// The process ended (exit code, if it had one).
    Exit(Option<i32>),
}

/// How long the runner gets to end what it started before it is killed. Listing the processes takes well under this.
const STOP_TIME: Duration = Duration::from_secs(3);

pub struct Handle {
    /// `None` once the run was stopped.
    child: Option<Child>,
    /// Lines for the runner's stdin, written by a thread: a full pipe must not hold up the window. Dropping it closes
    /// stdin once everything is written.
    stdin: Option<Sender<String>>,
    /// `None` is what each reader thread sends when its pipe closes.
    rx: Receiver<Option<Msg>>,
    eofs: usize,
    exited: bool,
    killed: bool,
}

/// Lines on the runner's stdin that start with this character are control commands (see `tools/graphelier_runner.py`);
/// every other line is a reply. Replies never contain it.
const CTL: char = '\u{1e}';

/// Where the runner script is written (it is tiny; rewriting it keeps it in step with the app).
/// Environment variable the runner reads to ask OpenAI models for the Responses API.
pub const RESPONSES_API_VAR: &str = "GRAPHLR_OPENAI_RESPONSES";

/// Where the two scripts of a run live: the runner (the GUI protocol) and the runtime next to it, which it imports.
pub fn script_dir() -> Result<PathBuf, String> {
    crate::safefs::runtime_dir().map(|d| d.join("runner")).map_err(|e| format!("couldn't make a private temporary folder: {e}"))
}

fn write_script(dir: &Path, name: &str, text: &str) -> Result<PathBuf, String> {
    let path = dir.join(name);
    // Other runs (other tabs, other Graphelier windows) may be starting from this file: leave it alone when it is
    // current, and replace it in one step otherwise, so nobody reads half a script.
    if std::fs::read_to_string(&path).is_ok_and(|t| t == text) {
        return Ok(path);
    }
    crate::safefs::write_atomic(&path, text.as_bytes(), Some(0o600)).map_err(|e| format!("couldn't write {}: {e}", path.display()))?;
    Ok(path)
}

/// Write `graphelier_run.py` (the runtime, which the runner imports for the tracer and the offline model, and which
/// builds the graph of a project) and `graphelier_runner.py`; returns the runner's path.
pub fn script_path() -> Result<PathBuf, String> {
    let dir = script_dir()?;
    crate::safefs::private_dir(&dir).map_err(|e| format!("couldn't create {}: {e}", dir.display()))?;
    write_script(&dir, "graphelier_run.py", crate::runtime::GRAPHELIER_RUN_PY)?;
    write_script(&dir, "graphelier_runner.py", RUNNER_PY)
}

/// Sends every line of `pipe`, then `None`. Bytes that are not UTF-8 are replaced: a reader that gave up on them would lose
/// the events after them, and the process would block once the pipe is full.
fn forward(pipe: impl Read, tx: &Sender<Option<Msg>>, message: impl Fn(String) -> Msg) {
    let mut pipe = BufReader::new(pipe);
    let mut bytes = vec![];
    while pipe.read_until(b'\n', &mut bytes).is_ok_and(|n| n > 0) {
        let line = String::from_utf8_lossy(&bytes);
        if tx.send(Some(message(line.trim_end_matches(['\r', '\n']).to_string()))).is_err() {
            return;
        }
        bytes.clear();
    }
    let _ = tx.send(None);
}

fn write_lines(mut stdin: ChildStdin) -> Sender<String> {
    let (tx, rx) = mpsc::channel::<String>();
    thread::spawn(move || {
        for line in rx {
            if writeln!(stdin, "{line}").and_then(|()| stdin.flush()).is_err() {
                return;
            }
        }
    });
    tx
}

impl Handle {
    /// `env` is added to (and overrides) the environment of the Python process.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn spawn(python: &str, module: &Path, input: &str, recursion_limit: u32, mock: bool, env: &[(String, String)]) -> Result<Handle, String> {
        Handle::spawn_with(python, module, input, recursion_limit, mock, env, &[])
    }

    /// As `spawn`, with extra runner options: `--step` holds the run before every step, `--serve` keeps the
    /// process alive after the run so that it can be retried from one of its steps.
    pub fn spawn_with(python: &str, module: &Path, input: &str, recursion_limit: u32, mock: bool, env: &[(String, String)], extra: &[&str]) -> Result<Handle, String> {
        let script = script_path()?;
        let dir = module.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
        let mut cmd = Command::new(python);
        cmd.arg(&script)
            .arg(module)
            .arg("--input")
            .arg("-") // through stdin: every user of the computer can read a command line, and its length is limited
            .arg("--recursion-limit")
            .arg(recursion_limit.to_string())
            .current_dir(dir)
            .envs(crate::brand::both(env))
            .env("PYTHONUNBUFFERED", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if mock {
            cmd.arg("--mock");
        }
        cmd.args(extra);
        let mut child = cmd.spawn().map_err(|e| format!("couldn't start `{python}`: {e}. Choose a Python in Settings > Python, or type one in the Run options."))?;
        let (tx, rx) = mpsc::channel();
        if let Some(out) = child.stdout.take() {
            let tx = tx.clone();
            thread::spawn(move || {
                forward(out, &tx, |line| match json::parse(&line) {
                    Ok(v) => Msg::Event(v),
                    Err(_) => Msg::Log(line),
                })
            });
        }
        if let Some(err) = child.stderr.take() {
            let tx = tx.clone();
            thread::spawn(move || forward(err, &tx, Msg::Log));
        }
        let stdin = child.stdin.take().map(write_lines);
        let mut handle = Handle { child: Some(child), stdin, rx, eofs: 0, exited: false, killed: false };
        handle.reply(input); // JSON: a line break in it only separates
        Ok(handle)
    }

    /// Everything that arrived since the last call. Ends with `Msg::Exit` once the process is gone.
    pub fn poll(&mut self) -> Vec<Msg> {
        let mut out = vec![];
        while let Ok(m) = self.rx.try_recv() {
            match m {
                None => self.eofs += 1,
                // blank lines a workflow prints are not shown
                Some(Msg::Log(l)) if l.is_empty() => {}
                Some(m) => out.push(m),
            }
        }
        if self.eofs >= 2 && !self.exited {
            self.exited = true;
            let code = self.child.as_mut().and_then(|c| c.wait().ok()).and_then(|s| s.code());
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
        self.send(text.replace(['\r', '\n', CTL], " "));
    }

    /// Send a control command (`pause`, `resume`, `retry`): one JSON object.
    pub fn control(&mut self, command: &Value) {
        self.send(format!("{CTL}{}", json::to_string(command)));
    }

    fn send(&mut self, line: String) {
        if let Some(s) = &self.stdin {
            let _ = s.send(line); // fails when the process is gone, which `poll` reports
        }
    }

    /// The process is still there (it has not ended or been stopped).
    pub fn alive(&mut self) -> bool {
        !self.killed && !self.exited && matches!(self.child.as_mut().map(Child::try_wait), Some(Ok(None)))
    }

    /// Ends the run and the programs it started, without waiting for them. Only the runner knows those (a shell command has a
    /// session of its own), so it is asked to end them and itself; one that does not answer is killed.
    pub fn stop(&mut self) {
        if let Some(child) = self.ask_to_end() {
            thread::spawn(move || end(child));
        }
    }

    fn ask_to_end(&mut self) -> Option<Child> {
        self.killed = true;
        self.control(&json::obj(vec![("cmd", json::string("stop"))]));
        self.stdin = None;
        self.child.take()
    }
}

fn end(mut child: Child) {
    let asked = Instant::now();
    while asked.elapsed() < STOP_TIME {
        if !matches!(child.try_wait(), Ok(None)) {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let _ = child.kill();
    let _ = child.wait();
}

impl Drop for Handle {
    /// Waits, as a thread would end with the app when it closes.
    fn drop(&mut self) {
        if let Some(child) = self.ask_to_end() {
            end(child);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// Stop, closing the tab and the end of the app itself (its side of stdin closes) all end a command of the shell tool,
    /// which runs in a session of its own.
    #[cfg(unix)]
    #[test]
    fn stopping_a_run_ends_the_programs_it_started() {
        let Some(py) = python() else { return };
        let dir = crate::safefs::test_dir().join("stop-children");
        std::fs::create_dir_all(&dir).unwrap();
        let module = dir.join("long.py");
        std::fs::write(
            &module,
            r#"
import subprocess
from typing import TypedDict
from langgraph.graph import END, START, StateGraph


class State(TypedDict, total=False):
    note: str


def work(state):
    command = subprocess.Popen("sleep 61 & sleep 62; echo went on", shell=True, start_new_session=True)
    print("group", command.pid, flush=True)
    command.wait()
    return {}


builder = StateGraph(State)
builder.add_node("work", work)
builder.add_edge(START, "work")
builder.add_edge("work", END)
graph = builder.compile()
"#,
        )
        .unwrap();
        let alive = |group: &str| {
            let list = Command::new("ps").args(["-A", "-o", "pgid=,stat="]).output().unwrap();
            String::from_utf8_lossy(&list.stdout).lines().filter_map(|l| l.trim().split_once(' ')).any(|(g, stat)| g == group && !stat.trim().starts_with('Z'))
        };
        let ways: [fn(Handle) -> Option<Handle>; 3] = [
            |mut h| {
                h.stop();
                Some(h)
            },
            |h| {
                drop(h);
                None
            },
            |mut h| {
                h.stdin = None;
                Some(h)
            },
        ];
        for (i, end_it) in ways.into_iter().enumerate() {
            let mut h = Handle::spawn_with(&py, &module, "{}", 25, true, &[], &["--serve"]).unwrap();
            let t = Instant::now();
            let mut group = None;
            while group.is_none() && t.elapsed() < Duration::from_secs(60) {
                group = h.poll().into_iter().find_map(|m| match m {
                    Msg::Log(l) => l.strip_prefix("group ").map(str::to_string),
                    _ => None,
                });
                thread::sleep(Duration::from_millis(20));
            }
            let group = group.expect("the step started its command");
            assert!(alive(&group), "way {i}");
            let _kept = end_it(h);
            let t = Instant::now();
            while alive(&group) && t.elapsed() < Duration::from_secs(10) {
                thread::sleep(Duration::from_millis(50));
            }
            assert!(!alive(&group), "way {i}: the command is still at work");
        }
    }

    /// The input is not on the command line, and one that is longer than a command line may be arrives whole.
    #[test]
    fn a_long_input_arrives_and_is_not_on_the_command_line() {
        let Some(py) = python() else { return };
        let dir = crate::safefs::test_dir().join("long-input");
        std::fs::create_dir_all(&dir).unwrap();
        let module = dir.join("echo.py");
        std::fs::write(
            &module,
            r#"
import sys
from typing import TypedDict
from langgraph.graph import END, START, StateGraph


class State(TypedDict, total=False):
    text: str
    size: int
    args: str


builder = StateGraph(State)
builder.add_node("work", lambda state: {"text": state["text"][:6], "size": len(state["text"]), "args": " ".join(sys.argv)})
builder.add_edge(START, "work")
builder.add_edge("work", END)
graph = builder.compile()
"#,
        )
        .unwrap();
        let text = format!("héé\n🙂 {}", "x".repeat(3_000_000));
        let input = format!("{{\n  \"text\": {}\n}}", json::to_string(&json::string(&text)));
        let began = Instant::now();
        let mut h = Handle::spawn_with(&py, &module, &input, 25, true, &[], &[]).unwrap();
        assert!(began.elapsed() < Duration::from_secs(2), "starting does not wait for the process to read");
        let all = collect(&mut h);
        let state = all.iter().find_map(|m| match m {
            Msg::Event(e) if e.s("event") == "done" => e.get("state").cloned(),
            _ => None,
        });
        let state = state.expect("the run ends");
        assert_eq!((state.s("text").as_str(), state.f("size", 0.0) as usize), ("héé\n🙂 ", text.chars().count()));
        assert!(!state.s("args").contains("text"), "{}", state.s("args"));
    }

    /// Whatever a step writes or returns, the events after it arrive and the run ends.
    #[test]
    fn odd_output_and_odd_values_lose_no_event() {
        let Some(py) = python() else { return };
        let dir = crate::safefs::test_dir().join("odd-output");
        std::fs::create_dir_all(&dir).unwrap();
        let module = dir.join("odd.py");
        std::fs::write(
            &module,
            r#"
import subprocess, sys
from typing import TypedDict
from langgraph.graph import END, START, StateGraph


class State(TypedDict, total=False):
    score: list
    deep: list
    half: str
    keys: dict


def work(state):
    print("one\n\n\n\ntwo", flush=True)
    sys.stderr.buffer.write(b"not \xff utf-8\n")
    sys.stderr.buffer.flush()
    subprocess.run([sys.executable, "-c", "import os; os.write(1, b'\xff no line end')"])
    deep = []
    for _ in range(90):
        deep = [deep]
    return {"score": [float("nan"), float("inf"), 1.5], "deep": deep, "half": "\ud800", "keys": {(1, 2): "x"}}


builder = StateGraph(State)
builder.add_node("work", work)
builder.add_edge(START, "work")
builder.add_edge("work", END)
graph = builder.compile()
"#,
        )
        .unwrap();
        let mut h = Handle::spawn_with(&py, &module, "{}", 25, true, &[], &["--serve"]).unwrap();
        let (mut events, mut log) = (vec![], String::new());
        let t = Instant::now();
        while !events.iter().any(|e: &Value| ["done", "error"].contains(&e.s("event").as_str())) && t.elapsed() < Duration::from_secs(60) {
            for m in h.poll() {
                match m {
                    Msg::Event(e) => events.push(e),
                    Msg::Log(l) => log.push_str(&(l + "\n")),
                    Msg::Exit(_) => panic!("the process is still there"),
                }
            }
            thread::sleep(Duration::from_millis(20));
        }
        let names: Vec<String> = events.iter().map(|e| e.s("event")).collect();
        assert!(names.contains(&"node_end".to_string()), "{names:?} {log}");
        let done = events.last().filter(|e| e.s("event") == "done").unwrap_or_else(|| panic!("{names:?} {log}"));
        let state = done.get("state").unwrap();
        assert_eq!(state.get("score").map(json::to_string).unwrap().replace(' ', ""), r#"["NaN","Infinity",1.5]"#);
        assert!(log.contains("one\ntwo") && log.contains("not \u{fffd} utf-8") && log.contains("no line end"), "{log}");
        assert!(h.alive(), "the run can be retried");
    }

    #[test]
    fn runs_the_authoring_demo_with_a_mock_model_and_human_reply() {
        let Some(py) = python() else { return }; // needs a Python with langgraph; skipped otherwise
        let text = std::fs::read_to_string("fixtures/authoring_demo.relay.json").unwrap();
        let loaded = crate::project::from_json(&text).unwrap();
        let dir = crate::safefs::test_dir().join("run");
        std::fs::create_dir_all(&dir).unwrap();
        let module = dir.join("authoring_demo.py");
        std::fs::write(&module, crate::export::langgraph_python(&loaded.graph, &loaded.name)).unwrap();
        let input = loaded.graph.default_input_json();
        let mut h = Handle::spawn(&py, &module, &input, 25, true, &[]).unwrap();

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
        // detail events: the agent's model call happens between its start and its update
        let pos = |ev: &str, node: &str| events.iter().position(|e| e.s("event") == ev && e.s("node") == node);
        let (start, llm, end, upd) = (pos("node_start", "answerer"), pos("llm_end", "answerer"), pos("node_end", "answerer"), pos("update", "answerer"));
        assert!(start < llm && llm < end && end < upd && start.is_some(), "{start:?} {llm:?} {end:?} {upd:?}");
        assert!(events[llm.unwrap()].s("text").starts_with("[mock"));
        assert!(pos("node_start", "approve").is_some(), "the human node starts before it asks");
        // the prompts the agent was given are reported once, with its first model call
        let starts: Vec<&Value> = events.iter().filter(|e| e.s("event") == "llm_start" && e.s("node") == "answerer").collect();
        assert!(!starts.is_empty());
        assert!(!starts[0].s("user").is_empty(), "the user prompt is reported: {:?}", starts[0]);
        assert!(starts.iter().skip(1).all(|e| e.s("user").is_empty() && e.s("system").is_empty()), "later calls of one execution do not repeat them");
        // the reply streams: several pieces arrive before the call ends, and together they start the final answer
        let tokens: Vec<usize> = (0..events.len()).filter(|&i| events[i].s("event") == "llm_token" && events[i].s("node") == "answerer").collect();
        assert!(tokens.len() >= 2, "the reply arrives in pieces: {:?}", events.iter().filter(|e| e.s("node") == "answerer").map(crate::json::to_string).collect::<Vec<_>>());
        assert!(tokens.iter().all(|&i| i < llm.unwrap()), "all pieces before llm_end");
        let streamed: String = tokens.iter().map(|&i| events[i].s("text")).collect();
        assert!(events[llm.unwrap()].s("text").starts_with(&streamed), "{streamed:?} vs {:?}", events[llm.unwrap()].s("text"));

        // GRAPHLR_STREAM_TOKENS=0 turns streaming off; the run is the same
        let env = [("GRAPHLR_STREAM_TOKENS".to_string(), "0".to_string())];
        let mut h = Handle::spawn(&py, &module, &input, 25, true, &env).unwrap();
        let mut quiet: Vec<Value> = vec![];
        let t = Instant::now();
        let mut replied = false;
        while h.running() && t.elapsed() < Duration::from_secs(60) {
            for m in h.poll() {
                if let Msg::Event(v) = m {
                    if v.s("event") == "interrupt" && !replied {
                        h.reply("approved");
                        replied = true;
                    }
                    quiet.push(v);
                }
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(quiet.iter().any(|e| e.s("event") == "done"), "the run finishes");
        assert!(!quiet.iter().any(|e| e.s("event") == "llm_token"), "no pieces when streaming is off");
    }

    /// LangChain would send a run to LangSmith unscrubbed from environment variables alone: runs started in Graphelier
    /// turn that off, also when the workflow's code sets the variables again, and say so.
    #[test]
    fn a_run_started_in_graphelier_does_not_trace_to_langsmith() {
        let Some(py) = python() else { return };
        let dir = crate::safefs::test_dir().join("langsmith-off");
        std::fs::create_dir_all(&dir).unwrap();
        let module = dir.join("traced.py");
        std::fs::write(
            &module,
            r#"
import os
from typing import TypedDict
from langgraph.graph import END, START, StateGraph
from langsmith.utils import tracing_is_enabled

os.environ["LANGSMITH_TRACING"] = "true"


class State(TypedDict):
    traced: str


builder = StateGraph(State)
builder.add_node("look", lambda state: {"traced": str(tracing_is_enabled())})
builder.add_edge(START, "look")
builder.add_edge("look", END)
graph = builder.compile()
"#,
        )
        .unwrap();
        let env = [("LANGSMITH_TRACING".to_string(), "true".to_string()), ("LANGCHAIN_TRACING_V2".to_string(), "true".to_string())];
        let mut h = Handle::spawn(&py, &module, "{}", 25, true, &env).unwrap();
        let all = collect(&mut h);
        let done = all.iter().find_map(|m| match m {
            Msg::Event(v) if v.s("event") == "done" => Some(v.clone()),
            _ => None,
        });
        assert_eq!(done.expect("the run finishes").get("state").unwrap().s("traced"), "False");
        assert!(all.iter().any(|m| matches!(m, Msg::Log(l) if l.starts_with("LangSmith tracing is off"))), "the run says so");
    }

    /// `max_concurrency` caps the branches a run works on at once: the workflow's setting, then
    /// `GRAPHLR_MAX_CONCURRENCY`, in the exported module and in the runtime, with one message for a bad value.
    #[test]
    fn a_run_takes_its_parallel_limit_from_the_workflow_then_the_variable() {
        use crate::model::Kind;
        let mut g = crate::model::Graph::default();
        let start = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
        let end = g.add_node(Kind::End, egui::pos2(0.0, 300.0));
        for _ in 0..3 {
            let id = g.add_node(Kind::Tool, egui::pos2(0.0, 100.0));
            assert!(g.connect(start, 0, id, 0) && g.connect(id, 0, end, 0));
        }
        let unset = crate::export::langgraph_python(&g, "Limit");
        assert!(unset.contains("\"max_concurrency\": _max_concurrency()") && unset.contains("def _max_concurrency("), "{unset}");
        g.settings.max_concurrency = 2;
        let set = crate::export::langgraph_python(&g, "Limit");
        assert!(set.contains("\"max_concurrency\": 2,") && !set.contains("_max_concurrency"), "{set}");

        let Some(py) = python() else { return };
        let dir = crate::safefs::test_dir().join("parallel-limit");
        std::fs::create_dir_all(&dir).unwrap();
        for (path, text) in crate::projectdir::to_files(&g, "Limit", "").unwrap() {
            let p = dir.join("set").join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        std::fs::write(dir.join("limit_mod.py"), unset).unwrap();
        let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import graphelier_run
import limit_mod
out = {"setting": graphelier_run.load_definition(os.path.join(sys.argv[1], "set")).settings["max_concurrency"]}
for raw in ("", "3", "0", "two"):
    os.environ["GRAPHLR_MAX_CONCURRENCY"] = raw
    for name, helper in (("gen", limit_mod._max_concurrency), ("rt", graphelier_run._max_concurrency)):
        try:
            out[name + raw] = str(helper())
        except ValueError as e:
            out[name + raw] = str(e)
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let out = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        assert_eq!(out.f("setting", 0.0), 2.0);
        for name in ["gen", "rt"] {
            assert_eq!((out.s(name), out.s(&format!("{name}3"))), ("None".to_string(), "3".to_string()));
            for bad in ["0", "two"] {
                assert_eq!(out.s(&format!("{name}{bad}")), format!("GRAPHLR_MAX_CONCURRENCY must be a whole number above 0, not '{bad}'"));
            }
        }
    }

    /// The in-app runner holds the run to the limit: three branches of 0.3 s cannot overlap under a limit of one.
    #[test]
    fn the_in_app_runner_holds_a_run_to_its_parallel_limit() {
        let Some(py) = python() else { return };
        let dir = crate::safefs::test_dir().join("parallel-runner");
        std::fs::create_dir_all(&dir).unwrap();
        let module = dir.join("branches.py");
        std::fs::write(
            &module,
            r#"
import operator, time
from typing import Annotated, TypedDict
from langgraph.graph import END, START, StateGraph


class State(TypedDict):
    spans: Annotated[list, operator.add]


def work(state):
    began = time.monotonic()
    time.sleep(0.3)
    return {"spans": [[began, time.monotonic()]]}


builder = StateGraph(State)
for name in "abc":
    builder.add_node(name, work)
    builder.add_edge(START, name)
    builder.add_edge(name, END)
graph = builder.compile()
"#,
        )
        .unwrap();
        // how many branches were at work at the same time, at most
        let at_once = |env: &[(String, String)], extra: &[&str]| {
            let mut h = Handle::spawn_with(&py, &module, "{\"spans\": []}", 25, true, env, extra).unwrap();
            let all = collect(&mut h);
            let done = all.iter().find_map(|m| match m {
                Msg::Event(v) if v.s("event") == "done" => v.get("state").and_then(|s| s.get("spans")).map(crate::json::to_string),
                _ => None,
            });
            let Ok(Value::Arr(spans)) = json::parse(&done.expect("the run finishes")) else { panic!("not a list") };
            let spans: Vec<(f64, f64)> = spans.iter().map(|s| match s { Value::Arr(p) => (p[0].num().unwrap(), p[1].num().unwrap()), _ => panic!("not a pair") }).collect();
            spans.iter().map(|(t, _)| spans.iter().filter(|(b, e)| b <= t && t < e).count()).max().unwrap()
        };
        let var = |n: &str| [("GRAPHLR_MAX_CONCURRENCY".to_string(), n.to_string())];
        assert_eq!(at_once(&[], &[]), 3, "without a limit the branches run side by side");
        // LangGraph's stream takes one of the limited workers until the first output, so a limit of 2 may start with one
        assert_eq!(at_once(&var("1"), &[]), 1, "the variable, and a limit of 1 must not hang the stream");
        assert!((1..=2).contains(&at_once(&var("2"), &[])), "never more than the limit");
        assert_eq!(at_once(&var("3"), &["--max-concurrency", "1"]), 1, "the setting wins");

        // a Functional API workflow waits for its own tasks: under any limit this small it would never end
        let functional = dir.join("tasks.py");
        std::fs::write(
            &functional,
            r#"
from langgraph.func import entrypoint, task


@task
def one(x):
    return x


@entrypoint()
def app(x):
    return [f.result() for f in [one(x), one(x)]]
"#,
        )
        .unwrap();
        let mut h = Handle::spawn_with(&py, &functional, "1", 25, true, &var("1"), &[]).unwrap();
        let all = collect(&mut h);
        assert!(all.iter().any(|m| matches!(m, Msg::Event(v) if v.s("event") == "done")), "the run finishes");
        assert!(all.iter().any(|m| matches!(m, Msg::Log(l) if l.starts_with("The parallel limit is not used"))), "and says why");
    }

    /// What a node publishes with `get_stream_writer()` reaches the in-app runner as `custom` events, in order, before
    /// the node's result.
    #[test]
    fn custom_events_of_a_node_reach_the_in_app_runner() {
        use crate::model::Kind;
        let Some(py) = python() else { return };
        let mut g = crate::model::Graph::default();
        let s = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
        let t = g.add_node(Kind::Tool, egui::pos2(0.0, 100.0));
        let e = g.add_node(Kind::End, egui::pos2(0.0, 200.0));
        {
            let n = g.node_mut(t).unwrap();
            n.ident = "crawl".into();
            n.name = "Crawl".into();
            n.cfg.code = "w = get_stream_writer()\nw({\"page\": 1})\nw({\"page\": 2})\nreturn {}".into();
        }
        assert!(g.connect(s, 0, t, 0) && g.connect(t, 0, e, 0));
        let dir = crate::safefs::test_dir().join("custom");
        std::fs::create_dir_all(&dir).unwrap();
        let module = dir.join("crawl_mod.py");
        std::fs::write(&module, crate::export::langgraph_python(&g, "Crawl")).unwrap();
        let mut h = Handle::spawn(&py, &module, "{}", 25, true, &[]).unwrap();
        let events: Vec<Value> = collect(&mut h).into_iter().filter_map(|m| if let Msg::Event(v) = m { Some(v) } else { None }).collect();
        let kinds: Vec<String> = events.iter().map(|e| e.s("event")).collect();
        let at = |ev: &str| kinds.iter().position(|k| k == ev);
        let pages: Vec<f64> = events.iter().filter(|e| e.s("event") == "custom").map(|e| e.get("data").map_or(0.0, |d| d.f("page", 0.0))).collect();
        assert_eq!(pages, [1.0, 2.0], "{kinds:?}");
        // LangGraph hands custom chunks over with the step's results, so they may follow the node's own end event
        assert!(at("node_start") < at("custom") && at("custom") < at("update"), "{kinds:?}");
        assert!(at("done").is_some(), "{kinds:?}");
    }

    #[test]
    fn reports_python_errors_as_events() {
        let Some(py) = python() else { return };
        let dir = crate::safefs::test_dir().join("run");
        std::fs::create_dir_all(&dir).unwrap();
        let module = dir.join("broken.py");
        std::fs::write(&module, "raise ValueError('boom')\n").unwrap();
        let mut h = Handle::spawn(&py, &module, "{}", 25, true, &[]).unwrap();
        let msgs = collect(&mut h);
        let err = msgs.iter().find_map(|m| match m {
            Msg::Event(v) if v.s("event") == "error" => Some(v.s("message")),
            _ => None,
        });
        assert_eq!(err.as_deref(), Some("ValueError: boom"));
    }

    #[test]
    fn environment_variables_reach_the_python_process() {
        let Some(py) = python() else { return };
        let dir = crate::safefs::test_dir().join("run");
        std::fs::create_dir_all(&dir).unwrap();
        let module = dir.join("reads_env.py");
        std::fs::write(&module, "import os\nraise ValueError(os.environ['GRAPHLR_TEST_VAR'])\n").unwrap();
        let env = vec![("GRAPHLR_TEST_VAR".to_string(), "http://localhost:8000/v1".to_string())];
        let mut h = Handle::spawn(&py, &module, "{}", 25, true, &env).unwrap();
        let msgs = collect(&mut h);
        let err = msgs.iter().find_map(|m| match m {
            Msg::Event(v) if v.s("event") == "error" => Some(v.s("message")),
            _ => None,
        });
        assert_eq!(err.as_deref(), Some("ValueError: http://localhost:8000/v1"));
    }

    /// A stand-in `langfuse` package (on PYTHONPATH) records what the runner does with it, so the
    /// wiring is tested without a Langfuse server: the handler is created only when both keys are
    /// set, it receives the node callbacks, and `flush` runs before the process exits.
    fn run_with_fake_langfuse(name: &str, env: &[(&str, &str)]) -> (Vec<Msg>, String) {
        let py = python().expect("checked by the caller");
        let dir = crate::safefs::test_dir().join(format!("langfuse-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        let pkg = dir.join("fake").join("langfuse");
        std::fs::create_dir_all(&pkg).unwrap();
        let log = dir.join("calls.log");
        std::fs::write(
            pkg.join("__init__.py"),
            "import os\n\nclass _C:\n    def flush(self):\n        open(os.environ['FAKE_LF_LOG'], 'a').write('flush\\n')\n\ndef get_client():\n    return _C()\n",
        )
        .unwrap();
        std::fs::write(
            pkg.join("langchain.py"),
            "import os\nfrom langchain_core.callbacks import BaseCallbackHandler\n\nclass CallbackHandler(BaseCallbackHandler):\n    def __init__(self):\n        open(os.environ['FAKE_LF_LOG'], 'a').write('handler\\n')\n\n    def on_chain_start(self, serialized, inputs, **kw):\n        open(os.environ['FAKE_LF_LOG'], 'a').write('chain_start\\n')\n",
        )
        .unwrap();
        let module = dir.join("one_node.py");
        std::fs::write(
            &module,
            "from typing import TypedDict\nfrom langgraph.graph import StateGraph, START, END\n\nclass S(TypedDict):\n    x: int\n\ndef bump(state):\n    return {\"x\": state[\"x\"] + 1}\n\ng = StateGraph(S)\ng.add_node(\"bump\", bump)\ng.add_edge(START, \"bump\")\ng.add_edge(\"bump\", END)\napp = g.compile()\n",
        )
        .unwrap();
        let mut vars: Vec<(String, String)> = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        vars.push(("PYTHONPATH".into(), dir.join("fake").display().to_string()));
        vars.push(("FAKE_LF_LOG".into(), log.display().to_string()));
        // Tracing starts only when something accepts connections at the address.
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        if !env.iter().any(|(k, _)| *k == "LANGFUSE_BASE_URL") {
            vars.push(("LANGFUSE_BASE_URL".into(), format!("http://{}", server.local_addr().unwrap())));
        }
        vars.push(("no_proxy".into(), "*".into()));
        let mut h = Handle::spawn(&py, &module, "{\"x\": 1}", 25, true, &vars).unwrap();
        let msgs = collect(&mut h);
        (msgs, std::fs::read_to_string(&log).unwrap_or_default())
    }

    #[test]
    fn langfuse_handler_is_attached_and_flushed_when_both_keys_are_set() {
        if python().is_none() {
            return;
        }
        let (msgs, log) = run_with_fake_langfuse("on", &[("LANGFUSE_PUBLIC_KEY", "pk"), ("LANGFUSE_SECRET_KEY", "sk")]);
        assert!(msgs.iter().any(|m| matches!(m, Msg::Event(v) if v.s("event") == "done")), "run did not finish");
        let calls: Vec<&str> = log.lines().collect();
        assert_eq!(calls.first(), Some(&"handler"), "{calls:?}");
        assert!(calls.contains(&"chain_start"), "the handler got no callbacks: {calls:?}");
        assert_eq!(calls.last(), Some(&"flush"), "{calls:?}");
    }

    #[test]
    fn langfuse_is_not_touched_without_both_keys_or_when_disabled() {
        if python().is_none() {
            return;
        }
        let (_, log) = run_with_fake_langfuse("one-key", &[("LANGFUSE_PUBLIC_KEY", "pk")]);
        assert_eq!(log, "", "one key is not enough");
        let (_, log) = run_with_fake_langfuse("off", &[("LANGFUSE_PUBLIC_KEY", "pk"), ("LANGFUSE_SECRET_KEY", "sk"), ("GRAPHLR_LANGFUSE", "0")]);
        assert_eq!(log, "", "GRAPHLR_LANGFUSE=0 switches tracing off");
    }

    /// A Langfuse server on another network once filled the log with "Failed to export spans batch", which hid that the
    /// model server was on that network too and the run was waiting for it.
    #[test]
    fn servers_that_cannot_be_reached_are_named_and_the_run_goes_on_without_tracing() {
        if python().is_none() {
            return;
        }
        let lines = |msgs: &[Msg]| -> Vec<String> { msgs.iter().filter_map(|m| if let Msg::Log(l) = m { Some(l.clone()) } else { None }).collect() };
        // nothing listens on port 1
        let dead = "http://user:hunter2@127.0.0.1:1";
        let (msgs, log) = run_with_fake_langfuse("dead", &[("LANGFUSE_PUBLIC_KEY", "pk"), ("LANGFUSE_SECRET_KEY", "sk"), ("LANGFUSE_BASE_URL", dead)]);
        assert!(msgs.iter().any(|m| matches!(m, Msg::Event(v) if v.s("event") == "done")), "run did not finish");
        assert_eq!(log, "", "langfuse is not even loaded");
        let said = lines(&msgs).join("\n");
        assert!(said.contains("Langfuse tracing is off for this run: http://127.0.0.1:1 can't be reached ("), "{said}");
        assert!(!said.contains("hunter2"), "{said}");

        // the model address, checked by the runtime both runners share
        let script = r#"
import socket, sys, threading, time
sys.path.insert(0, "tools")
import graphelier_run as r

s = socket.create_server(("127.0.0.1", 0))
here = f"http://127.0.0.1:{s.getsockname()[1]}/v1"
assert r.server_problem(here) is None
for odd in ("", "localhost:1", "ftp://127.0.0.1:1", "http://127.0.0.1:notaport"):
    assert r.server_problem(odd) is None, odd
r.os.environ.update(OPENAI_BASE_URL="http://127.0.0.1:1/v1", OPENAI_API_BASE="http://127.0.0.1:1/v1", ANTHROPIC_BASE_URL=here)
r.warn_unreachable_models()
for t in threading.enumerate():
    if t is not threading.main_thread():
        t.join(10)
# with a proxy the address itself says nothing about what a request would meet
r.os.environ.update(no_proxy="", NO_PROXY="", http_proxy="http://127.0.0.1:2")
assert r.server_problem("http://192.0.2.1:1") is None
"#;
        let py = python().unwrap();
        let mut c = Command::new(&py);
        c.arg("-c").arg(script).current_dir(env!("CARGO_MANIFEST_DIR")).env("no_proxy", "*").stdin(Stdio::null());
        for k in ["ANTHROPIC_API_URL", "NO_PROXY"] {
            c.env_remove(k);
        }
        let out = c.output().unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{err}");
        assert_eq!(err.lines().count(), 1, "one line for one address: {err}");
        assert!(err.starts_with("OPENAI_BASE_URL: http://127.0.0.1:1 can't be reached ("), "{err}");
    }

    /// The exported module traces when its workflow declares the Langfuse key and both keys are set; without the
    /// declaration it holds no tracing code at all.
    #[test]
    fn the_exported_module_traces_only_when_the_workflow_declares_the_langfuse_key() {
        let mut g = crate::docs::blank_graph();
        let id = |g: &crate::model::Graph, kind| g.nodes.iter().find(|n| n.kind == kind).unwrap().id;
        let (start, end) = (id(&g, crate::model::Kind::Start), id(&g, crate::model::Kind::End));
        let step = g.add_node(crate::model::Kind::UpdateState, eframe::egui::pos2(0.0, 0.0));
        g.connect(start, 0, step, 0);
        g.connect(step, 0, end, 0);
        assert!(!crate::export::langgraph_python(&g, "Plain").to_lowercase().contains("langfuse"));
        g.env.push(crate::env::EnvVar::new("LANGFUSE_PUBLIC_KEY", "", false));
        let code = crate::export::langgraph_python(&g, "Traced");
        assert!(code.contains("config[\"callbacks\"] = _langfuse_callbacks()") && code.contains("import os"), "{code}");
        let Some(py) = python() else { return };
        let dir = crate::safefs::test_dir().join("export-trace");
        let _ = std::fs::remove_dir_all(&dir);
        let pkg = dir.join("langfuse");
        std::fs::create_dir_all(&pkg).unwrap();
        std::fs::write(pkg.join("__init__.py"), "import os\nclass C:\n    def flush(self): open(os.environ['TRACE_LOG'], 'a').write('flush\\n')\ndef get_client(): return C()\n").unwrap();
        std::fs::write(pkg.join("langchain.py"), "import os\nfrom langchain_core.callbacks import BaseCallbackHandler\nclass CallbackHandler(BaseCallbackHandler):\n    def on_chain_start(self, *a, **k): open(os.environ['TRACE_LOG'], 'a').write('chain\\n')\n").unwrap();
        std::fs::write(dir.join("traced.py"), code).unwrap();
        let run = |keys: bool| {
            let log = dir.join(if keys { "on.log" } else { "off.log" });
            let mut c = Command::new(&py);
            c.arg(dir.join("traced.py")).env("PYTHONPATH", &dir).env("TRACE_LOG", &log).env_remove("LANGFUSE_PUBLIC_KEY").env_remove("LANGFUSE_SECRET_KEY").env_remove("GRAPHLR_LANGFUSE").env_remove("CHECKPOINT_URL");
            if keys {
                c.env("LANGFUSE_PUBLIC_KEY", "pk").env("LANGFUSE_SECRET_KEY", "sk");
            }
            let o = c.output().unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            std::fs::read_to_string(log).unwrap_or_default()
        };
        let on = run(true);
        assert!(on.starts_with("chain\n") && on.ends_with("flush\n"), "{on:?}");
        assert_eq!(run(false), "", "no keys, no tracing");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A loop ends itself on `state.remaining_steps`, and the shared history stays at the size asked for (node
    /// setting, else LLM_HISTORY_MESSAGES), in the exported module and the runtime.
    #[test]
    fn a_loop_ends_on_remaining_steps_and_the_history_is_trimmed() {
        use crate::model::Kind;
        let mut g = crate::docs::blank_graph();
        let id = |g: &crate::model::Graph, kind| g.nodes.iter().find(|n| n.kind == kind).unwrap().id;
        let (start, end) = (id(&g, Kind::Start), id(&g, Kind::End));
        let chat = g.add_node(Kind::Agent, eframe::egui::pos2(0.0, 0.0));
        let gate = g.add_node(Kind::Conditional, eframe::egui::pos2(200.0, 0.0));
        {
            let n = g.node_mut(chat).unwrap();
            n.ident = "chat".into();
            n.name = "chat".into();
            n.cfg.model = "openai:gpt-4o-mini".into();
            n.cfg.prompt = "go".into();
            n.cfg.output_key = "reply".into();
            n.cfg.use_history = true;
        }
        g.node_mut(gate).unwrap().rules[0].expr = Some("state.remaining_steps < 4".into());
        g.connect(start, 0, chat, 0);
        g.connect(chat, 0, gate, 0);
        g.connect(gate, 0, end, 0);
        g.connect(gate, 1, chat, 0);
        g.settings.recursion_limit = 12;
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        assert!(g.all_state_fields().contains(&("remaining_steps".into(), "RemainingSteps".into())));
        assert!(!g.default_input_json().contains("remaining_steps"));
        let code = crate::export::langgraph_python(&g, "Loop");
        assert!(code.contains("remaining_steps: RemainingSteps") && code.contains("from langgraph.managed import RemainingSteps"), "{code}");
        assert!(code.contains("def _trim_history(") && code.contains("REMOVE_ALL_MESSAGES"), "{code}");

        let Some(py) = python() else { return };
        let dir = crate::safefs::test_dir().join("loop-trim");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("loop_mod.py"), code).unwrap();
        for (path, text) in crate::projectdir::to_files(&g, "Loop", "").unwrap() {
            let p = dir.join("rt").join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import graphelier_run
graphelier_run.install_mock_llm()
import loop_mod
d = graphelier_run.load_definition(os.path.join(sys.argv[1], "rt"))
out = []
for name, app in (("gen", loop_mod.app), ("rt", graphelier_run.build_app(d, ignore_breakpoints=True))):
    for keep in ("", "3"):
        os.environ["LLM_HISTORY_MESSAGES"] = keep
        final = app.invoke({}, {"recursion_limit": 12, "configurable": {"thread_id": name + keep}})
        out.append(f"{name}{keep}:{len(final['messages'])}")
    os.environ["LLM_HISTORY_MESSAGES"] = ""
    # a token limit: one token keeps only the latest message; a large one keeps everything
    for tokens in ("1", "100000", "-2"):
        os.environ["LLM_HISTORY_TOKENS"] = tokens
        try:
            final = app.invoke({}, {"recursion_limit": 12, "configurable": {"thread_id": name + "t" + tokens}})
            out.append(f"{name}t{tokens}:{len(final['messages'])}")
        except ValueError as e:
            out.append(str(e).replace(" ", "_"))
    os.environ["LLM_HISTORY_TOKENS"] = ""
print(" ".join(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).env_remove("CHECKPOINT_URL").stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        // the gate is an edge, not a step: 9 agent turns fit before fewer than 4 of 12 steps remain (2 messages each)
        let out = String::from_utf8_lossy(&run.stdout).trim().to_string();
        let bad = "LLM_HISTORY_TOKENS_must_not_be_negative,_got_'-2'";
        assert_eq!(out, format!("gen:18 gen3:3 gent1:1 gent100000:18 {bad} rt:18 rt3:3 rtt1:1 rtt100000:18 {bad}"));

        // the node's own limit is written into the call
        g.node_mut(chat).unwrap().cfg.keep_history_tokens = 700;
        let set = crate::export::langgraph_python(&g, "Loop");
        assert!(set.contains("_trim_history(state, ") && set.contains(", 0, 700)"), "{set}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An agent loop drawn out (Model, Conditional on the reply's tool calls, Tool node) runs the tool and keeps the
    /// request, its result and the answer in the history, in the exported module and the runtime.
    #[test]
    fn a_drawn_agent_loop_runs_tools_and_keeps_their_messages() {
        use crate::model::Kind;
        let mut g = crate::docs::blank_graph();
        let id = |g: &crate::model::Graph, kind| g.nodes.iter().find(|n| n.kind == kind).unwrap().id;
        let (start, end) = (id(&g, Kind::Start), id(&g, Kind::End));
        let think = g.add_node(Kind::Model, eframe::egui::pos2(0.0, 0.0));
        let gate = g.add_node(Kind::Conditional, eframe::egui::pos2(200.0, 0.0));
        let act = g.add_node(Kind::ToolNode, eframe::egui::pos2(400.0, 0.0));
        let mut tool = crate::model::ToolDef::preset("Blank tool");
        tool.name = "lookup".into();
        tool.params = "word: str".into();
        tool.returns = "str".into();
        tool.code = "return \"found \" + word".into();
        tool.arg_docs.clear();
        g.tools.push(tool);
        for (node, ident) in [(think, "think"), (act, "act")] {
            let n = g.node_mut(node).unwrap();
            n.ident = ident.into();
            n.name = ident.into();
            n.cfg.tools = vec!["lookup".into()];
        }
        {
            let c = &mut g.node_mut(think).unwrap().cfg;
            c.model = "openai:gpt-4o-mini".into();
            c.system_prompt = "Be brief.".into();
            c.prompt = "go".into();
            c.output_key = "reply".into();
        }
        g.node_mut(gate).unwrap().rules[0].expr = Some("state.messages[-1].tool_calls".into());
        g.connect(start, 0, think, 0);
        g.connect(think, 0, gate, 0);
        g.connect(gate, 0, act, 0);
        g.connect(gate, 1, end, 0);
        g.connect(act, 0, think, 0);
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        assert!(g.all_state_fields().iter().any(|(k, _)| k == "messages"));
        let code = crate::export::langgraph_python(&g, "Drawn loop");
        assert!(code.contains("def _model_step(") && code.contains("act = _loop_tools(ToolNode([lookup]), [], 0)") && code.contains(", [lookup], \"\", None)"), "{code}");
        let back = crate::importer::import_python(&code, None).unwrap().graph;
        let kinds: Vec<Kind> = ["think", "act"].iter().map(|i| back.nodes.iter().find(|n| n.ident == *i).unwrap().kind).collect();
        assert_eq!(kinds, [Kind::Model, Kind::ToolNode]);

        let Some(py) = python() else { return };
        let dir = crate::safefs::test_dir().join("drawn-loop");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("drawn_mod.py"), code).unwrap();
        for (path, text) in crate::projectdir::to_files(&g, "Drawn loop", "").unwrap() {
            let p = dir.join("rt").join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let script = r##"
import os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import langchain.chat_models as chat_models
from langchain_core.language_models.chat_models import BaseChatModel
from langchain_core.messages import AIMessage
from langchain_core.outputs import ChatGeneration, ChatResult

class Fake(BaseChatModel):
    @property
    def _llm_type(self):
        return "fake"
    def bind_tools(self, tools, **kwargs):
        return self
    def _generate(self, messages, stop=None, run_manager=None, **kwargs):
        assert messages[0].type == "system", messages
        if messages[-1].type == "tool":
            msg = AIMessage(content="answer: " + messages[-1].content)
        else:
            msg = AIMessage(content="", tool_calls=[{"name": "lookup", "args": {"word": "x"}, "id": "c1", "type": "tool_call"}])
        return ChatResult(generations=[ChatGeneration(message=msg)])

chat_models.init_chat_model = lambda *a, **k: Fake()
import graphelier_run
import drawn_mod
d = graphelier_run.load_definition(os.path.join(sys.argv[1], "rt"))
for app in (drawn_mod.app, graphelier_run.build_app(d, ignore_breakpoints=True)):
    final = app.invoke({}, {"configurable": {"thread_id": "t"}})
    print(",".join(m.type for m in final["messages"]), final["reply"])
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).env_remove("CHECKPOINT_URL").env_remove("LLM_PII_TYPES").env_remove("LLM_HISTORY_MESSAGES").stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let line = "human,ai,tool,ai answer: found x";
        assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), format!("{line}\n{line}"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An error sent in the middle of an answer, outside agents: a Model node (alone, with a fallback model, with a forced
    /// tool choice) and an LLM router (text and structured) send just that call again, as an agent does, in the generated
    /// module and the runtime. Other errors, and a model without retries, fail at once.
    #[test]
    fn model_nodes_and_routers_retry_a_call_that_failed_mid_answer() {
        use crate::model::{Kind, Rule};
        let Some(py) = python() else { return };
        let mut g = crate::model::Graph::default();
        let at = |x: f32| egui::pos2(x, 0.0);
        let (start, end) = (g.add_node(Kind::Start, at(0.0)), g.add_node(Kind::End, at(900.0)));
        let (think, gate, act, pick) = (g.add_node(Kind::Model, at(100.0)), g.add_node(Kind::Conditional, at(200.0)), g.add_node(Kind::ToolNode, at(300.0)), g.add_node(Kind::Conditional, at(400.0)));
        g.tools.push(crate::model::ToolDef { name: "lookup".into(), description: "Look a word up".into(), params: "word: str".into(), returns: "str".into(), code: "return \"found \" + word".into(), ..Default::default() });
        for (id, ident) in [(think, "think"), (act, "act"), (gate, "gate"), (pick, "pick")] {
            let n = g.node_mut(id).unwrap();
            n.ident = ident.into();
            n.name = ident.into();
            if n.kind.takes_tools() {
                n.cfg.tools = vec!["lookup".into()];
            }
        }
        let c = &mut g.node_mut(think).unwrap().cfg;
        (c.model, c.prompt, c.output_key) = ("openai:main".into(), "go".into(), "reply".into());
        g.node_mut(gate).unwrap().rules[0].expr = Some("state.messages[-1].tool_calls".into());
        let note = g.add_node(Kind::UpdateState, at(350.0)); // a router cannot lead straight to another one
        let n = g.node_mut(note).unwrap();
        n.ident = "note".into();
        n.cfg.updates = vec![("noted".into(), "\"yes\"".into())];
        let n = g.node_mut(pick).unwrap();
        n.cfg.llm_router = true;
        n.cfg.router_model = "openai:router".into();
        n.rules = [("billing", Some("invoices")), ("tech", None)].iter().map(|(name, d)| Rule { name: (*name).into(), expr: d.map(str::to_string) }).collect();
        for (from, port, to) in [(start, 0, think), (think, 0, gate), (gate, 0, act), (act, 0, think), (gate, 1, note), (note, 0, pick)] {
            assert!(g.connect(from, port, to, 0));
        }
        for (i, name) in ["billing", "tech"].iter().enumerate() {
            let u = g.add_node(Kind::UpdateState, at(500.0 + i as f32 * 200.0));
            let n = g.node_mut(u).unwrap();
            n.ident = format!("to_{name}");
            n.cfg.updates = vec![("picked".into(), format!("\"{name}\""))];
            assert!(g.connect(pick, i, u, 0) && g.connect(u, 0, end, 0));
        }
        let dir = crate::safefs::test_dir().join("retry-outside-agents");
        let _ = std::fs::remove_dir_all(&dir);
        for structured in [false, true] {
            g.node_mut(pick).unwrap().cfg.router_structured = structured;
            assert!(g.issues().is_empty(), "{:?}", g.issues());
            let tag = if structured { "structured" } else { "text" };
            for (path, text) in crate::projectdir::to_files(&g, "Retry", "").unwrap() {
                let p = dir.join(tag).join(path);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            }
            let code = crate::export::langgraph_python(&g, "Retry");
            assert_eq!(code.matches("def _retried(").count(), 1, "{code}");
            std::fs::write(dir.join(format!("retry_{tag}.py")), code).unwrap();
        }
        let script = r##"
import importlib, os, sys, time
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import langchain.chat_models as chat_models
from langchain_core.language_models.chat_models import BaseChatModel
from langchain_core.messages import AIMessage, HumanMessage
from langchain_core.outputs import ChatGeneration, ChatResult
waited = []
time.sleep = lambda s: waited.append(s)

class APIError(Exception):
    pass

fail, calls = {}, []
class Fake(BaseChatModel):
    name_: str
    max_retries: int = 2
    @property
    def _llm_type(self):
        return "fake"
    def bind_tools(self, tools, **kwargs):
        names = [t["title"] if isinstance(t, dict) else t.name for t in tools]
        return self.bind(tools=names, choice=kwargs.get("tool_choice"))  # wrapped, as the real ones are
    def _generate(self, messages, stop=None, run_manager=None, tools=(), choice=None, **kwargs):
        calls.append(self.name_)
        left, error = fail.get(self.name_, (0, None))
        if left:
            fail[self.name_] = (left - 1, error)
            raise error("fetch failed")
        if self.name_ == "summary":
            msg = AIMessage(content="SUMMARY")
        elif self.name_ == "router":
            msg = AIMessage(content="", tool_calls=[{"name": tools[0], "args": {"route": "billing", "reason": "r"}, "id": "r"}]) if tools else AIMessage(content="billing")
        elif messages[-1].type == "tool":
            msg = AIMessage(content=self.name_ + ": " + messages[-1].content)
        else:
            msg = AIMessage(content="", tool_calls=[{"name": "lookup", "args": {"word": "x"}, "id": "c1", "type": "tool_call"}])
        return ChatResult(generations=[ChatGeneration(message=msg)])

chat_models.init_chat_model = lambda model, **k: Fake(name_=model.split(":")[-1], **{a: v for a, v in k.items() if a == "max_retries"})
import graphelier_run
runtime = lambda tag: graphelier_run.build_app(graphelier_run.load_definition(os.path.join(sys.argv[1], tag)), ignore_breakpoints=True)
def module(tag):
    sys.modules.pop("retry_" + tag, None)  # the models are made once per module
    return importlib.import_module("retry_" + tag).app

for label, tag, env, failing in (
    ("node", "text", {}, {"main": (2, APIError)}),
    ("gives up", "text", {}, {"main": (9, APIError)}),
    ("no retries", "text", {"LLM_MAX_RETRIES": "0"}, {"main": (1, APIError)}),
    ("other error", "text", {}, {"main": (1, ValueError)}),
    ("fallback", "text", {"LLM_FALLBACK_MODELS": "openai:backup"}, {"main": (3, APIError), "backup": (1, APIError)}),
    ("all fail", "text", {"LLM_FALLBACK_MODELS": "openai:backup"}, {"main": (9, APIError), "backup": (9, APIError)}),
    ("forced tool", "text", {"LLM_TOOL_CHOICE": "required"}, {"main": (2, APIError)}),
    ("router", "text", {}, {"router": (2, APIError)}),
    ("router tool", "structured", {}, {"router": (1, APIError)}),
):
    os.environ.update(env)
    for make in (module, runtime):
        fail.clear(); fail.update(failing); calls.clear(); waited.clear()
        try:
            final = make(tag).invoke({})
            got = f"{final['reply']}, {final['picked']}"
        except Exception as e:
            got = type(e).__name__ if str(e) == "fetch failed" else repr(e)
        print(f"{label}: {got} | {' '.join(calls)} | {waited}")
    for name in env:
        del os.environ[name]

# summarising: LangChain itself makes three attempts at this call (its waits vary), so nothing is added around it
fail.clear()
fail.update(summary=(2, APIError))
calls.clear()
print("summary:", graphelier_run._summarization(lambda: Fake(name_="summary"), 10, 2)[0]._create_summary([HumanMessage("x")]), len(calls))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let mut cmd = Command::new(&py);
        cmd.arg("-c").arg(script).arg(&dir).arg(&tools).stdin(Stdio::null());
        for name in ["CHECKPOINT_URL", "LLM_FALLBACK_MODELS", "LLM_MAX_RETRIES", "LLM_TOOL_CHOICE", "LLM_MAX_MODEL_CALLS", "LLM_PII_TYPES", "LLM_BLOCK_PATTERN", "LLM_MODEL_ARGS", "LLM_SUMMARIZE_AFTER"] {
            cmd.env_remove(name);
        }
        let run = cmd.output().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let want = [
            "node: main: found x, billing | main main main main router | [5, 20]",
            "gives up: APIError | main main main | [5, 20]",
            "no retries: APIError | main | []",
            "other error: ValueError | main | []",
            // the same model is tried again before the next one takes over; in the next turn `main` works
            "fallback: main: found x, billing | main main main backup backup main router | [5, 20, 5]",
            "all fail: APIError | main main main backup backup backup | [5, 20, 5, 20]",
            "forced tool: main: found x, billing | main main main main router | [5, 20]",
            "router: main: found x, billing | main main router router router | [5, 20]",
            "router tool: main: found x, billing | main main router router | [5]",
        ];
        let want: String = want.iter().map(|l| format!("{l}\n{l}\n")).chain(["summary: SUMMARY 3\n".to_string()]).collect();
        assert_eq!(String::from_utf8_lossy(&run.stdout), want, "{}", String::from_utf8_lossy(&run.stderr));
    }

    /// An agent expanded into a loop: approval (reject, then approve) and the call limits of the Model step and the
    /// Tool node, a tool that reads the state, fallback models and the offline mock model, module and runtime.
    #[test]
    fn a_drawn_loop_asks_first_limits_calls_and_sees_the_state() {
        let mut g = approval_graph();
        let worker = g.nodes.iter().find(|n| n.ident == "worker").unwrap().id;
        g.tools[0].reads_state = true;
        g.tools[0].code = "return f\"found {query} for {state['input']}\"".into();
        g.node_mut(worker).unwrap().cfg.max_tool_calls = 1;
        g.expand_agent(worker).unwrap();
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        let Some(py) = python() else { return };
        let dir = crate::safefs::test_dir().join("loop-options");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let write = |g: &crate::model::Graph, tag: &str| {
            std::fs::write(dir.join(format!("loop_{tag}.py")), crate::export::langgraph_python(g, "Loop")).unwrap();
            for (path, text) in crate::projectdir::to_files(g, "Loop", "").unwrap() {
                let p = dir.join(format!("rt_{tag}")).join(path);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            }
        };
        write(&g, "tools");
        g.node_mut(worker).unwrap().cfg.max_model_calls = 1;
        write(&g, "model");
        let script = r##"
import importlib, json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import langchain.chat_models as chat_models
from langchain_core.language_models.chat_models import BaseChatModel
from langchain_core.messages import AIMessage
from langchain_core.outputs import ChatGeneration, ChatResult

class Fake(BaseChatModel):
    """For the generated modules; the runtime runs on the offline mock model, as the app does."""
    @property
    def _llm_type(self):
        return "fake"
    def bind_tools(self, tools, **kwargs):
        return self
    def _generate(self, messages, stop=None, run_manager=None, **kwargs):
        call = {"name": "lookup", "args": {"query": "[mock query]"}, "id": "c1", "type": "tool_call"}
        msg = AIMessage(content="", tool_calls=[call]) if messages[-1].type == "human" else AIMessage(content="[mock openai:gpt-4o-mini] done")
        return ChatResult(generations=[ChatGeneration(message=msg)])

chat_models.init_chat_model = lambda *a, **k: Fake()
generated = {tag: importlib.import_module("loop_" + tag).app for tag in ("tools", "model")}
import graphelier_run
graphelier_run.install_mock_llm()
from langgraph.types import Command
out = {}
for tag in ("tools", "model"):
    apps = (generated[tag], graphelier_run.build_app(graphelier_run.load_definition(os.path.join(sys.argv[1], "rt_" + tag)), ignore_breakpoints=True))
    for i, app in enumerate(apps):
        for reply in ("yes", "not now"):
            cfg = {"configurable": {"thread_id": f"{tag}{i}{reply}"}}
            asked = [x.value for chunk in app.stream({"input": "cats"}, cfg, stream_mode="updates") for x in chunk.get("__interrupt__", ())]
            final = app.invoke(Command(resume=graphelier_run.approval_answer(asked[0], reply)), cfg)
            out.setdefault(f"{tag} {reply}", []).append([len(asked), [str(m.content) for m in final["messages"] if m.type == "tool"], final["reply"]])

from langchain_core.messages import HumanMessage
class Short(Fake):
    def _generate(self, messages, stop=None, run_manager=None, **kwargs):
        return ChatResult(generations=[ChatGeneration(message=AIMessage(content="SHORT"))])

old = [HumanMessage("old " * 400, id="1"), AIMessage("older answer " * 400, id="2"), HumanMessage("recent", id="3"), AIMessage("recent answer", id="4")]
for keep in (0, 2):
    step = graphelier_run._model_step({"messages": old}, Short(), "", "now", "reply", [], keep, 0, graphelier_run._summarization(lambda: Short(), 50, 2))
    out[f"summary {keep}"] = [type(m).__name__ + ":" + ("kept" if "older answer" in str(m.content) else "gone") for m in step["messages"]]
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).env_remove("CHECKPOINT_URL").env_remove("LLM_FALLBACK_MODELS").env_remove("LLM_MAX_MODEL_CALLS").env_remove("LLM_MAX_TOOL_CALLS").stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        for (key, tool, reply) in [("tools yes", "found [mock query] for cats", "[mock openai:gpt-4o-mini]"), ("tools not now", "not now", "[mock openai:gpt-4o-mini]"), ("model yes", "found [mock query] for cats", "Model call limit reached: 1 of 1")] {
            let both = v.get(key).unwrap().arr();
            assert_eq!(both.len(), 2, "{v:?}");
            for r in both {
                assert_eq!(json::to_string(&r.arr()[1]), format!("[\"{tool}\"]"), "{key}: {v:?}");
                assert!(r.arr()[2].str().is_some_and(|s| s.starts_with(reply)), "{key}: {v:?}");
            }
        }
        // summarising replaces the whole list (old messages gone), also when the history is trimmed afterwards
        for tag in ["summary 0", "summary 2"] {
            let added: Vec<&str> = v.get(tag).unwrap().arr().iter().filter_map(Value::str).collect();
            assert!(added[0].starts_with("RemoveMessage") && added.iter().all(|m| m.ends_with("gone")), "{tag}: {added:?}");
        }
        assert!(v.get("summary 2").unwrap().arr().len() < v.get("summary 0").unwrap().arr().len(), "{v:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Shared instructions (the file, then the typed text) end the system prompt of agents, sub-agents and Model nodes,
    /// not of a switched-off node or an LLM router; a missing, outside or secret file stops the run. Module and runtime.
    #[test]
    fn shared_instructions_end_the_system_prompts_in_the_module_and_the_runtime() {
        use crate::model::{Graph, Kind};
        let mut g = Graph::default();
        let start = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
        let end = g.add_node(Kind::End, egui::pos2(0.0, 500.0));
        let lead = g.add_node(Kind::Agent, egui::pos2(0.0, 100.0));
        let quiet = g.add_node(Kind::Agent, egui::pos2(0.0, 200.0));
        let think = g.add_node(Kind::Model, egui::pos2(0.0, 300.0));
        let helper = g.add_node(Kind::Agent, egui::pos2(300.0, 100.0));
        for (id, name, system) in [(lead, "lead", ""), (quiet, "quiet", "I am quiet."), (think, "think", "I think."), (helper, "helper", "I help.")] {
            let n = g.node_mut(id).unwrap();
            n.name = name.into();
            n.ident = name.into();
            n.cfg.system_prompt = system.into();
            n.cfg.prompt = if id == lead { "Use ask_helper.".into() } else { "Go.".into() };
            n.cfg.output_key = if id == helper { String::new() } else { format!("{name}_out") };
            n.cfg.model = "openai:gpt-4o-mini".into();
        }
        g.node_mut(quiet).unwrap().cfg.shared_prompt = false;
        g.node_mut(lead).unwrap().cfg.subagents = vec!["helper".into()];
        g.node_mut(helper).unwrap().cfg.ask_description = "Helps.".into();
        assert!(g.connect(start, 0, lead, 0) && g.connect(lead, 0, quiet, 0) && g.connect(quiet, 0, think, 0) && g.connect(think, 0, end, 0));
        g.settings.shared_prompt_file = "AGENTS.md".into();
        g.settings.shared_prompt = "Typed {state.lead_out}.".into();
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        assert!(g.reads_shared_file(false));

        // the project format keeps all of it
        let files = crate::projectdir::to_files(&g, "Shared", "").unwrap();
        let back = crate::projectdir::from_files(&mut |p| Ok(files.get(p).cloned())).unwrap().loaded.graph;
        assert_eq!(back.settings, g.settings);
        assert_eq!(back.nodes.iter().map(|n| n.cfg.shared_prompt).collect::<Vec<_>>(), g.nodes.iter().map(|n| n.cfg.shared_prompt).collect::<Vec<_>>());
        let mut outside = g.clone_for_run();
        outside.settings.shared_prompt_file = "../AGENTS.md".into();
        assert!(outside.issues().iter().any(|i| i.contains("must be a path inside the project folder")), "{:?}", outside.issues());

        let Some(py) = python() else { return };
        let dir = crate::safefs::test_dir().join("shared");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("project")).unwrap();
        std::fs::write(dir.join("project/AGENTS.md"), "Rules: keep {state.topic} as is.\n").unwrap();
        std::fs::write(dir.join("project/.env"), "A=1\n").unwrap();
        std::fs::write(dir.join("outside.md"), "no").unwrap();
        std::fs::write(dir.join("shared_mod.py"), crate::export::langgraph_python(&g, "Shared")).unwrap();
        for (name, graph) in [("rt", &g), ("rt_outside", &outside)] {
            for (path, text) in crate::projectdir::to_files(graph, "Shared", "").unwrap() {
                let p = dir.join(name).join(path);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            }
        }
        let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import graphelier_run
graphelier_run.install_mock_llm()
os.environ["GRAPHLR_PROJECT_DIR"] = os.path.join(sys.argv[1], "project")
import shared_mod
from langchain_core.callbacks import BaseCallbackHandler

class Seen(BaseCallbackHandler):
    def __init__(self):
        self.systems = set()
    def on_chat_model_start(self, serialized, messages, **kwargs):
        self.systems.add("".join(m.content for m in messages[0] if m.type == "system"))

d = graphelier_run.load_definition(os.path.join(sys.argv[1], "rt"))
for app in (shared_mod.app, graphelier_run.build_app(d, ignore_breakpoints=True)):
    seen = Seen()
    app.invoke({}, {"callbacks": [seen]})
    print(json.dumps(sorted(seen.systems)))
for bad in ("missing.md", "../outside.md", ".env"):
    for helper in (shared_mod._with_shared, graphelier_run._with_shared):
        try:
            helper("own", bad)
        except ValueError as e:
            print(str(e).split(" in /")[0].split(" folder /")[0])
os.environ["LLM_SHARED_PROMPT_FILE"] = "AGENTS.md"
print(json.dumps(graphelier_run._with_shared("own")))
print(graphelier_run.problems_of(graphelier_run.load_definition(os.path.join(sys.argv[1], "rt_outside")), check_env=False)[0])
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).env_remove("CHECKPOINT_URL").env_remove("LLM_SHARED_PROMPT_FILE").stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let out = String::from_utf8_lossy(&run.stdout).to_string();
        let lines: Vec<&str> = out.lines().collect();
        let shared = "Rules: keep {state.topic} as is.\\n\\nTyped {state.lead_out}.";
        let systems = format!("[\"I am quiet.\", \"I help.\\n\\n{shared}\", \"I think.\\n\\n{shared}\", \"{shared}\"]");
        assert_eq!(&lines[..2], [systems.as_str(), systems.as_str()], "{out}");
        for pair in lines[2..8].chunks(2) {
            assert_eq!(pair[0], pair[1], "the module and the runtime say the same");
        }
        assert!(lines[2].contains("does not exist") && lines[4].contains("outside the project") && lines[6].contains("secrets"), "{out}");
        assert_eq!(lines[8], "\"own\\n\\nRules: keep {state.topic} as is.\"");
        assert!(lines[9].contains("must be a path inside the project folder"), "{out}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Personal data is redacted from every message the model gets (history included) and from its reply, and a
    /// blocked pattern stops the run: the helper of the exported module and of the runtime.
    #[test]
    fn guardrails_redact_every_message_and_block_a_pattern() {
        let mut g = crate::docs::blank_graph();
        let agent = g.add_node(crate::model::Kind::Agent, eframe::egui::pos2(0.0, 0.0));
        g.node_mut(agent).unwrap().cfg.pii_types = vec!["email".into()];
        let id = |g: &crate::model::Graph, kind| g.nodes.iter().find(|n| n.kind == kind).unwrap().id;
        let (start, end) = (id(&g, crate::model::Kind::Start), id(&g, crate::model::Kind::End));
        g.connect(start, 0, agent, 0);
        g.connect(agent, 0, end, 0);
        let code = crate::export::langgraph_python(&g, "Guard");
        assert!(code.contains("middleware=_guardrails([\"email\"], \"\", \"\")") && code.contains("def _guardrails("), "{code}");
        g.node_mut(agent).unwrap().cfg.pii_types = vec!["phone".into()];
        assert!(g.issues().iter().any(|i| i.contains("not a kind of personal data")), "{:?}", g.issues());

        let Some(py) = python() else { return };
        let dir = crate::safefs::test_dir().join("guard");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("guard_mod.py"), code).unwrap();
        let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import graphelier_run, guard_mod
from langchain.agents import create_agent
from langchain_core.language_models.fake_chat_models import GenericFakeChatModel
from langchain_core.messages import AIMessage, HumanMessage

seen = []
class Model(GenericFakeChatModel):
    def _generate(self, messages, *a, **k):
        seen.append(" ".join(str(m.content) for m in messages))
        return super()._generate(messages, *a, **k)

out = {}
for name, module in (("gen", guard_mod), ("rt", graphelier_run)):
    seen.clear()
    model = Model(messages=iter([AIMessage(content="write to boss@corp.com"), AIMessage(content="ok")]))
    agent = create_agent(model, middleware=module._guardrails(["email"]))
    history = [HumanMessage("I am old@corp.com"), AIMessage("noted"), HumanMessage("and new@corp.com")]
    result = agent.invoke({"messages": history})
    os.environ["LLM_BLOCK_PATTERN"] = "secret-\\d+"
    try:
        create_agent(model, middleware=module._guardrails([])).invoke({"messages": [HumanMessage("secret-42")]})
        blocked = False
    except Exception as e:
        blocked = type(e).__name__
    os.environ.pop("LLM_BLOCK_PATTERN")
    out[name] = [seen[0], result["messages"][-1].content, blocked, len(result["messages"]), module._guardrails([])]
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).env_remove("LLM_PII_TYPES").env_remove("LLM_PII_STRATEGY").env_remove("LLM_BLOCK_PATTERN").stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        for name in ["gen", "rt"] {
            let r = v.get(name).unwrap().arr();
            assert!(!r[0].str().unwrap().contains("@corp.com") && r[0].str().unwrap().matches("[REDACTED_EMAIL]").count() == 2, "{v:?}");
            assert_eq!(r[1].str(), Some("write to [REDACTED_EMAIL]"), "{v:?}");
            assert_eq!(r[2].str(), Some("PIIDetectionError"), "{v:?}");
            assert!(r[3] == json::Value::Num(4.0) && r[4] == json::Value::Arr(vec![]), "{v:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The guardrails also cover what goes into the state, tool arguments, and the runtime's scrubber (log and traces);
    /// parallel agents keep each other's history; and Python reads a tool's returned keys like `model::returned_keys`.
    #[test]
    fn guarded_state_and_log_parallel_history_and_returned_keys() {
        use crate::model::Kind;
        let codes = [
            "return {\"a\": 1, 'b': 2}",
            "if state:\n    return {\"a\": 1, \"b\": 2}\nreturn {**state, \"a\": 3}",
            "def helper():\n    return {\"x\": 1}\nreturn {\"a\": helper()}",
            "x = 1\nreturn x",
            "return {}",
        ];
        // agents and the Model nodes of drawn loops trim the history the same way
        for kind in [Kind::Agent, Kind::Model] {
            let mut g = crate::model::Graph::default();
            let start = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
            let end = g.add_node(Kind::End, egui::pos2(0.0, 300.0));
            for name in ["left", "right"] {
                let id = g.add_node(kind, egui::pos2(0.0, 100.0));
                let n = g.node_mut(id).unwrap();
                n.name = name.into();
                n.ident = name.into();
                n.cfg.model = "openai:x".into();
                n.cfg.prompt = format!("{name} {{state.input}}");
                n.cfg.output_key = format!("{name}_out");
                n.cfg.use_history = true;
                n.cfg.pii_types = vec!["email".into()];
                assert!(g.connect(start, 0, id, 0) && g.connect(id, 0, end, 0));
            }
            let code = crate::export::langgraph_python(&g, "Beside");
            assert!(g.issues().is_empty(), "{:?}", g.issues());
            let Some(py) = python() else { return };
            let dir = crate::safefs::test_dir().join(format!("beside-{}", kind.label()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("beside_mod.py"), code).unwrap();
            for (path, text) in crate::projectdir::to_files(&g, "Beside", "").unwrap() {
                let p = dir.join("rt").join(path);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            }
            std::fs::write(dir.join("codes.json"), json::to_string_readable(&Value::Arr(codes.iter().map(|c| Value::Str(c.to_string())).collect()))).unwrap();
            let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import graphelier_run
graphelier_run.install_mock_llm()
import beside_mod
from langchain_core.messages import AIMessage, HumanMessage

os.environ["LLM_HISTORY_MESSAGES"] = "2"
history = [HumanMessage("one"), AIMessage("two")]
d = graphelier_run.load_definition(os.path.join(sys.argv[1], "rt"))
out = {}
for name, app in (("gen", beside_mod.app), ("rt", graphelier_run.build_app(d, ignore_breakpoints=True))):
    state = app.invoke({"input": "mail me@corp.com", "messages": history}, {"configurable": {"thread_id": name}})
    texts = [str(m.content) for m in state["messages"]]
    out[name] = [len(texts), sum("me@corp.com" in t for t in texts), sum("[REDACTED_EMAIL]" in t for t in texts) > 0]

guards = graphelier_run._guardrails(["email"])
call = AIMessage("", tool_calls=[{"name": "send", "args": {"to": ["a@corp.com"], "n": 1}, "id": "1"}])
out["args"] = graphelier_run._guard([call], guards)[0].tool_calls[0]["args"]["to"][0]
scrub = graphelier_run.Scrubber.from_environment(d)
out["log"] = scrub.obj({"text": "from me@corp.com"})["text"]
out["plain"] = graphelier_run.Scrubber([]).clean("from me@corp.com")
codes = json.load(open(os.path.join(sys.argv[1], "codes.json")))
out["keys"] = [",".join(graphelier_run.returned_keys(c)) for c in codes]
print(json.dumps(out))
"##;
            let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
            let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).env_remove("CHECKPOINT_URL").env_remove("LLM_PII_TYPES").env_remove("LLM_PII_STRATEGY").env_remove("LLM_BLOCK_PATTERN").env_remove("GRAPHLR_PII_REDACT").stdin(Stdio::null()).output().unwrap();
            assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
            let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
            for name in ["gen", "rt"] {
                let r = v.get(name).unwrap().arr();
                // each agent drops the two given ones (the limit is 2) and neither loses the prompt and reply of the other
                assert_eq!(r[0], Value::Num(4.0), "{v:?}");
                assert!(r[1] == Value::Num(0.0) && r[2] == Value::Bool(true), "the prompts in the history are redacted: {v:?}");
            }
            assert_eq!(v.s("args"), "[REDACTED_EMAIL]", "{v:?}");
            assert_eq!(v.s("log"), "from [REDACTED_EMAIL]", "{v:?}");
            assert_eq!(v.s("plain"), "from me@corp.com", "no guardrail, nothing is removed: {v:?}");
            let keys: Vec<&str> = v.get("keys").map_or(&[][..], Value::arr).iter().filter_map(Value::str).collect();
            let rust: Vec<String> = codes.iter().map(|c| crate::model::returned_keys(c).join(",")).collect();
            assert_eq!(keys, rust, "Python reads returned keys like Graphelier");
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// `fetch_url` reads http and https only: `file:` would put Graphelier's settings (API keys) into the conversation.
    #[test]
    fn fetch_url_refuses_every_scheme_but_http_and_https() {
        let Some(py) = python() else { return };
        let code = crate::model::ToolDef::preset("Fetch a URL").code;
        let script = format!(
            "def fetch_url(url: str):\n{}\n\nimport json\nprint(json.dumps([fetch_url(u) for u in ['file:///etc/hosts', 'FILE:///etc/hosts', 'ftp://x.test/a', 'data:text/plain,hi', '/etc/hosts', 'file:///etc/nope']]))",
            code.lines().map(|l| if l.trim().is_empty() { "\n".to_string() } else { format!("    {l}\n") }).collect::<String>()
        );
        let out = Command::new(&py).arg("-c").arg(script).stdin(Stdio::null()).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let v = json::parse(String::from_utf8_lossy(&out.stdout).trim()).unwrap();
        assert_eq!(v.arr().len(), 6);
        for r in v.arr() {
            let r = r.str().unwrap();
            assert!(r.starts_with("error: only http and https URLs are allowed"), "{r}");
        }
    }

    /// `fetch_url` still sends an http request when the scheme is allowed (here to a closed port, so it fails after the check).
    #[test]
    fn fetch_url_passes_http_urls_to_urlopen() {
        let Some(py) = python() else { return };
        let code = crate::model::ToolDef::preset("Fetch a URL").code;
        let script = format!(
            "def fetch_url(url: str):\n{}\n\ntry:\n    fetch_url('http://127.0.0.1:9/')\nexcept Exception as e:\n    print(type(e).__name__)",
            code.lines().map(|l| if l.trim().is_empty() { "\n".to_string() } else { format!("    {l}\n") }).collect::<String>()
        );
        let out = Command::new(&py).arg("-c").arg(script).stdin(Stdio::null()).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert!(String::from_utf8_lossy(&out.stdout).trim().ends_with("URLError"), "an http URL is not refused by the scheme check");
    }

    /// Link-local addresses (cloud metadata) are refused, also when a redirect leads there or to another scheme.
    #[test]
    fn fetch_url_refuses_link_local_addresses_and_checks_redirects() {
        let Some(py) = python() else { return };
        let code = crate::model::ToolDef::preset("Fetch a URL").code;
        let body = code.lines().map(|l| if l.trim().is_empty() { "\n".to_string() } else { format!("    {l}\n") }).collect::<String>();
        let script = format!(
            r#"def fetch_url(url: str):
{body}
import http.server, json, threading

class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_GET(self):
        self.send_response(302)
        self.send_header("Location", {{"/ftp": "ftp://127.0.0.1:1/x", "/meta": "http://169.254.169.254/latest/"}}[self.path])
        self.end_headers()

server = http.server.HTTPServer(("127.0.0.1", 0), H)
threading.Thread(target=server.serve_forever, daemon=True).start()
here = f"http://127.0.0.1:{{server.server_port}}"
print(json.dumps([fetch_url(u) for u in ["http://169.254.169.254/latest/", "http://[fe80::1]/", "http://[::ffff:169.254.169.254]/", here + "/ftp", here + "/meta"]]))
server.shutdown()
"#
        );
        let out = Command::new(&py).arg("-c").arg(script).env("no_proxy", "*").stdin(Stdio::null()).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let v = json::parse(String::from_utf8_lossy(&out.stdout).trim()).unwrap();
        let r: Vec<&str> = v.arr().iter().map(|x| x.str().unwrap()).collect();
        assert!(r[..3].iter().all(|x| x.starts_with("error:") && x.contains("link-local")), "{r:?}");
        assert!(r[3].starts_with("error: redirect refused: only http and https"), "{r:?}");
        assert!(r[4].starts_with("error: redirect refused:") && r[4].contains("link-local"), "{r:?}");
    }

    /// The reasoning effort comes from LLM_REASONING_EFFORT, a node's own setting wins, and the runtime follows the same rule.
    #[test]
    fn reasoning_effort_comes_from_the_environment_unless_the_node_sets_it() {
        let Some(py) = python() else { return };
        if !Command::new(&py).arg("-c").arg("import langchain.chat_models, langgraph").output().is_ok_and(|o| o.status.success()) {
            return;
        }
        let mut g = crate::project::from_json(include_str!("../fixtures/bash_tool.relay.json")).unwrap().graph;
        let dir = crate::safefs::test_dir().join("reasoning");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("from_env.py"), crate::export::langgraph_python(&g, "From env")).unwrap();
        let id = g.nodes.iter().find(|n| n.ident == "shell_helper").unwrap().id;
        g.node_mut(id).unwrap().cfg.reasoning = "low".into();
        std::fs::write(dir.join("own.py"), crate::export::langgraph_python(&g, "Own")).unwrap();
        let script = r##"
import importlib, json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import graphelier_run

def made(name):
    m = importlib.import_module(name)
    seen = []
    m.init_chat_model = lambda *a, **k: seen.append(k) or (_ for _ in ()).throw(RuntimeError("stop"))
    m._shell_helper_agent.cache_clear()
    try:
        m._shell_helper_agent()
    except RuntimeError:
        pass
    return seen[0].get("reasoning_effort")

out = {"unset": made("from_env")}
os.environ["LLM_REASONING_EFFORT"] = " High "
out["env"] = made("from_env")
out["own"] = made("own")
out["runtime_env"] = graphelier_run._llm_options().get("reasoning_effort")
out["runtime_own"] = graphelier_run._llm_options("low").get("reasoning_effort")
os.environ["LLM_REASONING_EFFORT"] = "turbo"
try:
    made("from_env")
    out["bad"] = "no error"
except ValueError as e:
    out["bad"] = str(e)
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).env_remove("LLM_REASONING_EFFORT").stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        assert!(v.get("unset").is_some_and(|x| x.str().is_none()), "unset adds nothing: {v:?}");
        assert_eq!(v.s("env"), "high");
        assert_eq!(v.s("own"), "low", "the node's own setting wins over the environment");
        assert_eq!(v.s("runtime_env"), "high");
        assert_eq!(v.s("runtime_own"), "low");
        assert!(v.s("bad").contains("LLM_REASONING_EFFORT must be one of"), "{}", v.s("bad"));
    }

    /// LLM_TIMEOUT and LLM_MAX_RETRIES reach every model the generated code creates (agents and LLM routers); unset adds nothing.
    #[test]
    fn model_timeout_and_retries_come_from_the_environment() {
        let Some(py) = python() else { return };
        if !Command::new(&py).arg("-c").arg("import langchain.chat_models, langgraph").output().is_ok_and(|o| o.status.success()) {
            return;
        }
        let g = crate::project::from_json(include_str!("../fixtures/bash_tool.relay.json")).unwrap().graph;
        let dir = crate::safefs::test_dir().join("llm-options");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("llm_options.py"), crate::export::langgraph_python(&g, "Llm options")).unwrap();
        let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
import llm_options as m

seen = []
m.init_chat_model = lambda *a, **k: seen.append(k) or (_ for _ in ()).throw(RuntimeError("stop"))
def made():
    seen.clear()
    try:
        m._shell_helper_agent()
    except RuntimeError:
        pass
    return seen[0]

out = {"unset": made()}
os.environ["LLM_TIMEOUT"] = " 45.5 "
os.environ["LLM_MAX_RETRIES"] = "7"
m._shell_helper_agent.cache_clear()
out["set"] = made()
os.environ["LLM_MAX_RETRIES"] = "many"
m._shell_helper_agent.cache_clear()
try:
    made()
    out["bad"] = "no error"
except ValueError as e:
    out["bad"] = str(e)
print(json.dumps(out))
"##;
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).env_remove("LLM_TIMEOUT").env_remove("LLM_MAX_RETRIES").stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        let (unset, set) = (v.get("unset").unwrap(), v.get("set").unwrap());
        assert!(unset.get("timeout").is_none() && unset.get("max_retries").is_none(), "unset adds nothing: {unset:?}");
        assert_eq!(set.get("timeout").and_then(Value::num), Some(45.5), "{set:?}");
        assert_eq!(set.get("max_retries").and_then(Value::num), Some(7.0), "{set:?}");
        assert!(v.s("bad").contains("LLM_MAX_RETRIES must be a number, got 'many'"), "{}", v.s("bad"));
    }

    /// With "keep last tool results" on, a real LangChain agent sends the model placeholders for older tool results.
    #[test]
    fn old_tool_results_are_cleared_before_the_model_call() {
        let Some(py) = python() else { return };
        if !Command::new(&py).arg("-c").arg("from langchain.agents.middleware import ContextEditingMiddleware").output().is_ok_and(|o| o.status.success()) {
            return;
        }
        let mut g = crate::project::from_json(include_str!("../fixtures/bash_tool.relay.json")).unwrap().graph;
        let id = g.nodes.iter().find(|n| n.ident == "shell_helper").unwrap().id;
        let cfg = &mut g.node_mut(id).unwrap().cfg;
        cfg.keep_tool_results = 2;
        cfg.clear_after = 1;
        let dir = crate::safefs::test_dir().join("clear");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("clearing.py"), crate::export::langgraph_python(&g, "Clearing")).unwrap();
        let script = r##"
import json, sys
sys.path.insert(0, sys.argv[1])
import clearing as m
from langchain_core.language_models.fake_chat_models import GenericFakeChatModel
from langchain_core.messages import AIMessage

seen = []
class Fake(GenericFakeChatModel):
    def bind_tools(self, tools, **kw):
        return self
    def _generate(self, messages, *a, **k):
        seen.append([str(x.content) for x in messages if x.type == "tool"])
        return super()._generate(messages, *a, **k)

calls = [AIMessage(content="", tool_calls=[{"name": "bash", "args": {"command": f"echo out{i}"}, "id": f"c{i}"}]) for i in range(5)]
calls.append(AIMessage(content="done"))
m.init_chat_model = lambda *a, **k: Fake(messages=iter(calls))
out = m.shell_helper({"input": "go"})
print(json.dumps({"answer": out["answer"], "last": seen[-1], "before": seen[-2], "calls": len(seen)}))
"##;
        let out = Command::new(&py).arg("-c").arg(script).arg(&dir).stdin(Stdio::null()).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let v = json::parse(String::from_utf8_lossy(&out.stdout).trim()).unwrap();
        assert_eq!(v.s("answer"), "done");
        let last: Vec<String> = v.get("last").map_or(&[][..], Value::arr).iter().filter_map(|x| x.str().map(str::to_string)).collect();
        assert_eq!(last.len(), 5, "{last:?}");
        // Cleared in chunks of `keep` (2): 5 results -> the oldest 2 cleared, the latest 3 stay.
        assert!(last[..2].iter().all(|t| t.contains("cleared to save context")), "{last:?}");
        assert!(last[2].contains("out2") && last[3].contains("out3") && last[4].contains("out4"), "the latest three stay: {last:?}");
        // The call before (4 results) sent the same text for those 4, so the provider's prompt cache keeps matching.
        let before: Vec<String> = v.get("before").map_or(&[][..], Value::arr).iter().filter_map(|x| x.str().map(str::to_string)).collect();
        assert_eq!(before[..], last[..4], "a new tool result must not change the earlier ones");
    }

    /// Keep / trigger of context clearing come from the node when set, else from LLM_KEEP_TOOL_RESULTS / LLM_CLEAR_AFTER;
    /// LLM_CLEAR_TOOL_INPUTS also empties the arguments of cleared calls (tool_calls and Responses API blocks).
    /// the generated module and the runtime agree. Unset = off; nothing is built in.
    #[test]
    fn clearing_settings_come_from_the_environment_unless_the_node_sets_them() {
        let Some(py) = python() else { return };
        if !Command::new(&py).arg("-c").arg("from langchain.agents.middleware import ContextEditingMiddleware").output().is_ok_and(|o| o.status.success()) {
            return;
        }
        let g = crate::project::from_json(include_str!("../fixtures/bash_tool.relay.json")).unwrap().graph;
        let dir = crate::safefs::test_dir().join("clear-env");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("clear_env.py"), crate::export::langgraph_python(&g, "Clear env")).unwrap();
        let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import clear_env as m
import graphelier_run

def shape(edits):
    if not edits:
        return None
    e = edits[0].edits[0]
    return [e.keep, e.trigger]

out = {}
for who, fn in (("gen", m._context_edits), ("rt", graphelier_run._context_edits)):
    os.environ.pop("LLM_KEEP_TOOL_RESULTS", None); os.environ.pop("LLM_CLEAR_AFTER", None)
    out[who + "_unset"] = shape(fn(0, 0))
    os.environ["LLM_KEEP_TOOL_RESULTS"] = "4"; os.environ["LLM_CLEAR_AFTER"] = "12345"
    out[who + "_env"] = shape(fn(0, 0))
    out[who + "_own"] = shape(fn(6, 30000))
    os.environ["LLM_CLEAR_AFTER"] = "lots"
    try:
        fn(0, 0); out[who + "_bad"] = "no error"
    except ValueError as e:
        out[who + "_bad"] = str(e)
from langchain_core.messages import AIMessage, ToolMessage

def history():
    msgs = []
    for i in range(3):
        cid = "c%d" % i
        block = {"type": "function_call", "call_id": cid, "name": "t", "arguments": '{"a": 1}'}
        msgs.append(AIMessage(content=[block], tool_calls=[{"name": "t", "args": {"a": 1}, "id": cid}]))
        msgs.append(ToolMessage(content="x" * 400, tool_call_id=cid, name="t"))
    return msgs

os.environ["LLM_KEEP_TOOL_RESULTS"] = "1"; os.environ["LLM_CLEAR_AFTER"] = "1"
for who, fn in (("gen", m._context_edits), ("rt", graphelier_run._context_edits)):
    for label, value in (("off", ""), ("on", "1")):
        os.environ["LLM_CLEAR_TOOL_INPUTS"] = value
        msgs = history()
        fn(0, 0)[0].edits[0].apply(msgs, count_tokens=lambda x: 1000)
        ai = msgs[0::2]
        out[who + "_" + label] = [str(len(a.tool_calls[0]["args"])) + ":" + a.content[0]["arguments"] for a in ai]
    os.environ["LLM_CLEAR_TOOL_INPUTS"] = "maybe"
    try:
        fn(0, 0); out[who + "_flag"] = "no error"
    except ValueError as e:
        out[who + "_flag"] = str(e)
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        let list = |k: &str| v.get(k).map_or(&[][..], Value::arr).iter().filter_map(|x| x.str().map(str::to_string)).collect::<Vec<_>>();
        let kept = "1:{\"a\": 1}";
        for who in ["gen", "rt"] {
            assert_eq!(list(&format!("{who}_off")), [kept, kept, kept], "{who}: unset keeps the arguments: {v:?}");
            assert_eq!(list(&format!("{who}_on")), ["0:{}", "0:{}", kept], "{who}: {v:?}");
            assert!(v.s(&format!("{who}_flag")).contains("LLM_CLEAR_TOOL_INPUTS must be 1 or 0"), "{who}: {v:?}");
        }
        let pair = |k: &str| v.get(k).map(|x| x.arr().iter().filter_map(Value::num).collect::<Vec<f64>>());
        for who in ["gen", "rt"] {
            assert_eq!(pair(&format!("{who}_unset")), Some(vec![]), "{who}: unset = off: {v:?}");
            assert_eq!(pair(&format!("{who}_env")), Some(vec![4.0, 12345.0]), "{who}: {v:?}");
            assert_eq!(pair(&format!("{who}_own")), Some(vec![6.0, 30000.0]), "{who}: the node wins: {v:?}");
            assert!(v.s(&format!("{who}_bad")).contains("LLM_CLEAR_AFTER must be a whole number"), "{who}: {v:?}");
        }
    }

    /// A rule `status(state.report) == "pass"` routes on the report's STATUS / VERDICT line, exactly, in the generated
    /// module and in the runtime; `pass_needs_seam` is not `pass`.
    #[test]
    fn status_rules_route_on_the_reports_status_line() {
        let Some(py) = python() else { return };
        if !Command::new(&py).arg("-c").arg("import langgraph, langchain_core").output().is_ok_and(|o| o.status.success()) {
            return;
        }
        let mut g = crate::project::from_json(include_str!("../fixtures/bash_tool.relay.json")).unwrap().graph;
        let r = g.add_node(crate::model::Kind::Conditional, egui::pos2(0.0, 0.0));
        {
            let n = g.node_mut(r).unwrap();
            n.ident = "verdict".into();
            n.rules = vec![
                crate::model::Rule { name: "clean".into(), expr: Some("status(state.report) == \"pass\"".into()) },
                crate::model::Rule { name: "again".into(), expr: None },
            ];
        }
        let dir = crate::safefs::test_dir().join("status");
        std::fs::create_dir_all(&dir).unwrap();
        let code = crate::export::langgraph_python(&g, "Status");
        assert!(code.contains("if _status(state[\"report\"]) == \"pass\":"), "{code}");
        std::fs::write(dir.join("status_mod.py"), code).unwrap();
        let script = r##"
import json, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import status_mod as m
import graphelier_run
cases = ["STATUS: pass\nall good", "**STATUS:** pass_needs_seam", "intro\n## Verdict: Approve", "status - pass", "", None]
fn = graphelier_run.exec_namespace()["_status"]
print(json.dumps({"gen": [m._status(c) for c in cases], "rt": [fn(c) for c in cases],
                  "route": [m.verdict({"report": "STATUS: pass"}), m.verdict({"report": "STATUS: pass_needs_seam"}), m.verdict({"report": ""})]}))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        let list = |k: &str| v.get(k).map_or(&[][..], Value::arr).iter().filter_map(|x| x.str().map(str::to_string)).collect::<Vec<_>>();
        let want = ["pass", "pass_needs_seam", "approve", "", "", ""];
        assert_eq!(list("gen"), want);
        assert_eq!(list("rt"), want);
        assert_eq!(list("route"), ["clean", "again", "again"]);
    }

    /// Two parallel branches that write one key: real LangGraph refuses it without a reducer (so the check is right),
    /// the runtime reports the same problem text as `Graph::issues`, and with a reducer both the generated module and the
    /// runtime run and combine the values (an `Annotated[int, operator.add]` field starts at 0, not "").
    #[test]
    fn parallel_writes_need_a_reducer_and_run_with_one() {
        use crate::model::Kind;
        let Some(py) = python() else { return };
        let build = |ty: Option<&str>| {
            let mut g = crate::model::Graph::default();
            let start = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
            let end = g.add_node(Kind::End, egui::pos2(0.0, 300.0));
            for (name, value) in [("Left", "1"), ("Right", "2")] {
                let id = g.add_node(Kind::UpdateState, egui::pos2(0.0, 100.0));
                let n = g.node_mut(id).unwrap();
                n.name = name.into();
                n.ident = name.to_lowercase();
                n.cfg.updates = vec![("total".into(), value.into())];
                assert!(g.connect(start, 0, id, 0) && g.connect(id, 0, end, 0));
            }
            if let Some(t) = ty {
                g.state_fields = vec![("total".into(), t.into())];
            }
            g
        };
        let dir = crate::safefs::test_dir().join("reducer");
        let _ = std::fs::remove_dir_all(&dir);
        let mut rust_issue = String::new();
        for (module, ty) in [("plain", None), ("summed", Some("Annotated[int, operator.add]"))] {
            let g = build(ty);
            if ty.is_none() {
                rust_issue = g.issues().join("\n");
                assert!(rust_issue.contains("both write “total”"), "{rust_issue}");
            } else {
                assert!(g.issues().is_empty(), "{:?}", g.issues());
            }
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(format!("{module}_mod.py")), crate::export::langgraph_python(&g, "Fan out")).unwrap();
            for (path, text) in crate::projectdir::to_files(&g, "Fan out", "").unwrap() {
                let p = dir.join(format!("{module}_rt")).join(path);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            }
        }
        let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import graphelier_run, plain_mod, summed_mod
out = {}
try:
    plain_mod.app.invoke({"total": 0})
    out["plain"] = "ran"
except Exception as e:
    out["plain"] = type(e).__name__
plain = graphelier_run.load_definition(os.path.join(sys.argv[1], "plain_rt"))
out["problems"] = [p for p in graphelier_run.problems_of(plain, check_env=False) if "parallel" in p]
summed = graphelier_run.load_definition(os.path.join(sys.argv[1], "summed_rt"))
start = graphelier_run.default_input(summed)
out["start"] = start["total"]
out["gen"] = summed_mod.app.invoke({"total": 0})["total"]
out["rt"] = graphelier_run.build_app(summed, ignore_breakpoints=True).invoke(start)["total"]
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).env_remove("CHECKPOINT_URL").stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        assert_eq!(v.s("plain"), "InvalidUpdateError", "LangGraph itself refuses the parallel write: {v:?}");
        let problems: Vec<&str> = v.get("problems").map_or(&[][..], Value::arr).iter().filter_map(Value::str).collect();
        assert_eq!(problems, [rust_issue.as_str()], "the runtime says exactly what Graphelier says");
        assert_eq!(v.get("start").and_then(Value::num), Some(0.0));
        assert_eq!(v.get("gen").and_then(Value::num), Some(3.0), "{v:?}");
        assert_eq!(v.get("rt").and_then(Value::num), Some(3.0), "{v:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A router branch with two destinations runs both in parallel, in the generated module and in the runtime; the
    /// other branch still runs its single node. Two of those destinations writing one key is the parallel-write problem.
    #[test]
    fn a_branch_with_several_destinations_runs_them_in_parallel() {
        use crate::model::Kind;
        let Some(py) = python() else { return };
        let mut g = crate::model::Graph::default();
        let start = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
        let route = g.add_node(Kind::Conditional, egui::pos2(0.0, 100.0));
        let end = g.add_node(Kind::End, egui::pos2(0.0, 400.0));
        g.node_mut(route).unwrap().ident = "route".into();
        g.node_mut(route).unwrap().rules[0].expr = Some("state.input == \"both\"".into());
        let mut ids = vec![];
        for name in ["left", "right", "solo"] {
            let id = g.add_node(Kind::UpdateState, egui::pos2(0.0, 200.0));
            let n = g.node_mut(id).unwrap();
            n.ident = name.into();
            n.name = name.into();
            n.cfg.updates = vec![(format!("{name}_done"), "True".into())];
            assert!(g.connect(id, 0, end, 0));
            ids.push(id);
        }
        assert!(g.connect(start, 0, route, 0) && g.connect(route, 0, ids[0], 0) && g.connect_also(route, 0, ids[1], 0) && g.connect(route, 1, ids[2], 0));
        g.state_fields = vec![("input".into(), "str".into())];
        assert!(g.issues().is_empty(), "{:?}", g.issues());

        // the same key on both destinations of the branch: they run in one step
        let mut clash = crate::project::from_json(&crate::project::to_json(&g, "Fan", "")).unwrap().graph;
        for id in [ids[0], ids[1]] {
            clash.node_mut(id).unwrap().cfg.updates = vec![("done".into(), "True".into())];
        }
        assert!(clash.issues().iter().any(|i| i.contains("“left” and “right” run in parallel and both write “done”")), "{:?}", clash.issues());

        let dir = crate::safefs::test_dir().join("fanout-branch");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("fan_mod.py"), crate::export::langgraph_python(&g, "Fan")).unwrap();
        for (path, text) in crate::projectdir::to_files(&g, "Fan", "").unwrap() {
            let p = dir.join("fan_rt").join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import graphelier_run, fan_mod
d = graphelier_run.load_definition(os.path.join(sys.argv[1], "fan_rt"))
rt = graphelier_run.build_app(d, ignore_breakpoints=True)
done = lambda s: sorted(k for k in ("left_done", "right_done", "solo_done") if s.get(k) is True)  # noqa: E731
out = {}
for name, app in (("gen", fan_mod.app), ("rt", rt)):
    for word in ("both", "other"):
        by_step = {}
        for ev in app.stream({"input": word}, stream_mode="debug"):
            if ev.get("type") == "task":
                by_step.setdefault(ev["step"], []).append(ev["payload"]["name"])
        steps = list(by_step.values())
        out[f"{name}_{word}"] = {"done": done(app.invoke({"input": word})), "steps": steps}
out["problems"] = graphelier_run.problems_of(d, check_env=False)
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).env_remove("CHECKPOINT_URL").stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        let strs = |v: &Value| v.arr().iter().filter_map(Value::str).map(str::to_string).collect::<Vec<_>>();
        for name in ["gen", "rt"] {
            let both = v.get(&format!("{name}_both")).unwrap();
            assert_eq!(strs(both.get("done").unwrap()), ["left_done", "right_done"], "{name}: {v:?}");
            // one superstep ran both nodes: they ran in parallel
            let steps: Vec<Vec<String>> = both.get("steps").unwrap().arr().iter().map(strs).collect();
            assert!(steps.iter().any(|s| s.len() == 2 && s.contains(&"left".to_string()) && s.contains(&"right".to_string())), "{name}: {steps:?}");
            let other = v.get(&format!("{name}_other")).unwrap();
            assert_eq!(strs(other.get("done").unwrap()), ["solo_done"], "{name}: {v:?}");
        }
        assert!(v.get("problems").unwrap().arr().is_empty(), "{v:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Map-reduce: a "for each item" router runs its worker once per item of the list, all in one superstep, and the
    /// reducer collects every result; an empty list takes the default branch. The generated module and the runtime agree,
    /// and the runtime reports a missing reducer with Graphelier's text. Also run end to end with `graphelier_run.py run --mock`.
    #[test]
    fn a_map_router_runs_its_worker_once_per_item_in_parallel() {
        let Some(py) = python() else { return };
        let (g, _, _) = crate::model::map_sample();
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        let mut no_reducer = crate::project::from_json(&crate::project::to_json(&g, "Map", "")).unwrap().graph;
        no_reducer.state_fields.clear();
        let rust_issue = no_reducer.issues().join("\n");
        assert!(rust_issue.contains("runs once per item of “docs”"), "{rust_issue}");

        let dir = crate::safefs::test_dir().join("map");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("map_mod.py"), crate::export::langgraph_python(&g, "Map")).unwrap();
        for (folder, graph) in [("map_rt", &g), ("bad_rt", &no_reducer)] {
            for (path, text) in crate::projectdir::to_files(graph, "Map", "").unwrap() {
                let p = dir.join(folder).join(path);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            }
        }
        let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import graphelier_run, map_mod
d = graphelier_run.load_definition(os.path.join(sys.argv[1], "map_rt"))
rt = graphelier_run.build_app(d, ignore_breakpoints=True)
out = {}
for name, app in (("gen", map_mod.app), ("rt", rt)):
    by_step = {}
    for ev in app.stream({"docs": ["a", "b", "c"]}, stream_mode="debug"):
        if ev.get("type") == "task":
            by_step.setdefault(ev["step"], []).append(ev["payload"]["name"])
    full = app.invoke({"docs": ["a", "b", "c"]})
    empty = app.invoke({"docs": []})
    out[name] = {"results": sorted(full["results"]), "steps": list(by_step.values()), "empty": [empty.get("empty"), empty.get("results")]}
out["problems"] = graphelier_run.problems_of(graphelier_run.load_definition(os.path.join(sys.argv[1], "bad_rt")), check_env=False)
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).env_remove("CHECKPOINT_URL").stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        let strs = |v: &Value| v.arr().iter().filter_map(Value::str).map(str::to_string).collect::<Vec<_>>();
        for name in ["gen", "rt"] {
            let r = v.get(name).unwrap();
            assert_eq!(strs(r.get("results").unwrap()), ["A", "B", "C"], "{name}: {v:?}");
            let steps: Vec<Vec<String>> = r.get("steps").unwrap().arr().iter().map(strs).collect();
            assert!(steps.iter().any(|s| s.iter().filter(|n| *n == "shout").count() == 3), "{name}: three workers in one step: {steps:?}");
            let empty = r.get("empty").unwrap().arr();
            assert_eq!(empty[0].bool(), Some(true), "{name}: an empty list takes the default branch: {v:?}");
        }
        let problems = strs(v.get("problems").unwrap());
        assert_eq!(problems, [rust_issue.as_str()], "the runtime says what Graphelier says");

        // the CLI a CI job runs: mock mode, the list from --set
        let o = Command::new(&py)
            .arg(tools.join("graphelier_run.py"))
            .args(["run", "--mock", "--quiet", "--input", r#"{"docs": ["x", "y"]}"#])
            .arg(dir.join("map_rt").join(crate::projectdir::MANIFEST))
            .env_remove("CHECKPOINT_URL")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let state = json::parse(String::from_utf8_lossy(&o.stdout).trim()).unwrap();
        let mut got = strs(state.get("results").unwrap());
        got.sort();
        assert_eq!(got, ["X", "Y"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `Command` authoring end to end, in the generated module and the runtime, with the offline mock model:
    /// a routing Update-state node loops through “Worker” until `state.n >= 3`, then goes on to “Reviewer”; “Writer”
    /// hands off to “Editor” through its `transfer_to_editor` tool (`Command.PARENT` out of the agent's own loop), so
    /// the editor runs with the task in `draft` and the writer's normal edge is never taken.
    #[test]
    fn command_routing_and_an_agent_handoff_run_in_the_module_and_the_runtime() {
        let Some(py) = python() else { return };
        let (g, _, _) = crate::model::command_sample();
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        let dir = crate::safefs::test_dir().join("command");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let code = crate::export::langgraph_python(&g, "Commands");
        assert!(code.contains("def planner(state: State) -> Command[Literal[\"reviewer\", \"worker\"]]:"), "{code}");
        assert!(code.contains(r#"graph.add_node("writer", writer, destinations=("editor",))"#), "{code}");
        assert!(code.contains("tools=[_handoff(\"editor\", \"draft\")]"), "{code}");
        std::fs::write(dir.join("cmd_mod.py"), &code).unwrap();
        for (path, text) in crate::projectdir::to_files(&g, "Commands", "").unwrap() {
            let p = dir.join("cmd_rt").join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import graphelier_run
graphelier_run.install_mock_llm()  # before the module imports init_chat_model
import cmd_mod
d = graphelier_run.load_definition(os.path.join(sys.argv[1], "cmd_rt"))
out = {"problems": graphelier_run.problems_of(d, check_env=False)}
for name, app in (("gen", cmd_mod.app), ("rt", graphelier_run.build_app(d, ignore_breakpoints=True))):
    order = []
    for chunk in app.stream({"n": 0, "log": "", "topic": "rivers"}, stream_mode="updates"):
        order += list(chunk)
    final = app.invoke({"n": 0, "log": "", "topic": "rivers"})
    out[name] = {"order": order, "n": final["n"], "log": final["log"], "done": final.get("done"), "draft": final.get("draft", ""), "edited": final.get("edited", "")}
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).env_remove("CHECKPOINT_URL").stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        assert!(v.get("problems").unwrap().arr().is_empty(), "{v:?}");
        for name in ["gen", "rt"] {
            let r = v.get(name).unwrap();
            let order: Vec<&str> = r.get("order").unwrap().arr().iter().filter_map(Value::str).collect();
            assert_eq!(order, ["planner", "worker", "planner", "worker", "planner", "worker", "planner", "reviewer", "writer", "editor"], "{name}: {v:?}");
            assert_eq!((r.get("n").and_then(Value::num), r.s("log"), r.get("done").and_then(Value::bool)), (Some(4.0), "www".into(), Some(true)), "{name}");
            assert!(r.s("draft").starts_with("[mock handoff]"), "{name}: the task goes into the writer's output key: {v:?}");
            assert!(r.s("edited").starts_with("[mock"), "{name}: {v:?}");
        }
        // what CI runs: the runtime's CLI with the mock model
        let o = Command::new(&py)
            .arg(tools.join("graphelier_run.py"))
            .args(["run", "--mock", "--quiet", "--input", r#"{"n": 0, "log": "", "topic": "x"}"#, "--events"])
            .arg(dir.join("events.jsonl"))
            .arg(dir.join("cmd_rt").join(crate::projectdir::MANIFEST))
            .env_remove("CHECKPOINT_URL")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let state = json::parse(String::from_utf8_lossy(&o.stdout).trim()).unwrap();
        assert!(state.s("edited").starts_with("[mock") && state.s("draft").starts_with("[mock handoff]"), "{state:?}");
        // the handoff ends the writer through LangGraph's ParentCommand: the run log must not show it as a failure
        let events = std::fs::read_to_string(dir.join("events.jsonl")).unwrap();
        let bad: Vec<&str> = events.lines().filter(|l| l.contains("\"node_error\"") || l.contains("\"tool_error\"") || l.contains("\"error\"")).collect();
        assert!(bad.is_empty(), "{bad:?}");
        assert!(events.contains("transfer_to_editor"), "the handoff is a tool call in the log");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Agent as a tool, in the generated module and the runtime: “Lead” asks “Researcher” (only asked, so not a node of
    /// the graph), which asks “Checker” (also the node after Lead). Only the answers come back; a helper writes no state.
    /// The checks have the same texts in Graphelier and the runtime.
    #[test]
    fn agents_ask_other_agents_as_tools_in_the_module_and_the_runtime() {
        use crate::model::{Graph, Kind};
        let Some(py) = python() else { return };
        let mut g = Graph::default();
        let start = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
        let end = g.add_node(Kind::End, egui::pos2(0.0, 400.0));
        let lead = g.add_node(Kind::Agent, egui::pos2(0.0, 100.0));
        let checker = g.add_node(Kind::Agent, egui::pos2(0.0, 200.0));
        let researcher = g.add_node(Kind::Agent, egui::pos2(300.0, 100.0));
        for (id, name, key, prompt) in [
            (lead, "lead", "summary", "Ask ask_researcher about {state.topic}."),
            (checker, "checker", "verdict", "Check {state.topic}."),
            (researcher, "researcher", "", "Research {state.topic}; confirm with ask_checker."),
        ] {
            let n = g.node_mut(id).unwrap();
            n.name = name.into();
            n.ident = name.into();
            n.cfg.output_key = key.into();
            n.cfg.prompt = prompt.into();
            n.cfg.model = "openai:gpt-4o-mini".into();
        }
        g.node_mut(lead).unwrap().cfg.subagents = vec!["researcher".into()];
        g.node_mut(researcher).unwrap().cfg.subagents = vec!["checker".into()];
        g.node_mut(researcher).unwrap().cfg.ask_description = "Finds facts.".into();
        g.node_mut(checker).unwrap().cfg.ask_description = "Checks a claim.".into();
        g.node_mut(checker).unwrap().cfg.answer_fields = vec![("ok".into(), "bool".into(), String::new())];
        assert!(g.connect(start, 0, lead, 0) && g.connect(lead, 0, checker, 0) && g.connect(checker, 0, end, 0));
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        let helper = g.node(researcher).unwrap();
        assert!(g.is_helper(helper) && g.node_writes(helper).is_empty());
        assert!(!g.is_helper(g.node(checker).unwrap()));

        let code = crate::export::langgraph_python(&g, "Ask");
        assert!(code.contains(r#"@tool("ask_researcher", description="Finds facts.")"#), "{code}");
        assert!(!code.contains("def researcher(") && !code.contains(r#"add_node("researcher""#), "{code}");
        assert!(code.contains("def checker(state: State)") && code.contains("def ask_checker(task: str)"), "{code}");

        let dir = crate::safefs::test_dir().join("ask");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ask_mod.py"), &code).unwrap();
        // a broken variant: a cycle, a handoff on an asked agent, no description
        let mut bad = g.clone_for_run();
        bad.node_mut(checker).unwrap().cfg.subagents = vec!["researcher".into(), "nobody".into()];
        bad.node_mut(researcher).unwrap().cfg.ask_description.clear();
        bad.node_mut(researcher).unwrap().cfg.handoffs = vec!["checker".into()];
        for (name, graph) in [("ask_rt", &g), ("ask_bad", &bad)] {
            for (path, text) in crate::projectdir::to_files(graph, "Ask", "").unwrap() {
                let p = dir.join(name).join(path);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            }
        }
        let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import graphelier_run
graphelier_run.install_mock_llm()
import ask_mod
from langchain_core.callbacks import BaseCallbackHandler

class Tools(BaseCallbackHandler):
    def __init__(self):
        self.seen = []
    def on_tool_start(self, serialized, input_str, **kwargs):
        self.seen.append(serialized.get("name"))

d = graphelier_run.load_definition(os.path.join(sys.argv[1], "ask_rt"))
bad = graphelier_run.load_definition(os.path.join(sys.argv[1], "ask_bad"))
out = {"problems": graphelier_run.problems_of(d, check_env=False), "bad": graphelier_run.problems_of(bad, check_env=False)}
for name, app in (("gen", ask_mod.app), ("rt", graphelier_run.build_app(d, ignore_breakpoints=True))):
    t = Tools()
    final = app.invoke({"topic": "rivers"}, {"callbacks": [t]})
    out[name] = {"tools": t.seen, "keys": sorted(k for k, v in final.items() if v), "summary": final.get("summary", "")}
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).env_remove("CHECKPOINT_URL").stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        assert!(v.get("problems").unwrap().arr().is_empty(), "{v:?}");
        for name in ["gen", "rt"] {
            let r = v.get(name).unwrap();
            let seen: Vec<&str> = r.get("tools").unwrap().arr().iter().filter_map(Value::str).collect();
            assert_eq!(seen, ["ask_researcher", "ask_checker"], "{name}: {v:?}");
            let keys: Vec<&str> = r.get("keys").unwrap().arr().iter().filter_map(Value::str).collect();
            assert_eq!(keys, ["summary", "topic", "verdict"], "{name}: {v:?}");
            assert!(r.s("summary").starts_with("[mock"), "{name}: {v:?}");
        }
        let theirs: Vec<&str> = v.get("bad").unwrap().arr().iter().filter_map(Value::str).collect();
        let mine = bad.issues();
        assert!(mine.iter().any(|m| m.contains("cycle")) && mine.iter().any(|m| m.contains("cannot hand off")), "{mine:?}");
        for m in mine.iter().filter(|m| m.contains("ask")) {
            assert!(theirs.contains(&m.as_str()), "the runtime does not say “{m}”: {theirs:?}");
        }
        // the events nest: what a sub-agent does carries its name and the id of the call that runs it
        let o = Command::new(&py)
            .arg(tools.join("graphelier_run.py"))
            .args(["run", "--mock", "--quiet", "--input", r#"{"topic": "x"}"#, "--events"])
            .arg(dir.join("events.jsonl"))
            .arg(dir.join("ask_rt").join(crate::projectdir::MANIFEST))
            .env_remove("CHECKPOINT_URL")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
        let events: Vec<Value> = std::fs::read_to_string(dir.join("events.jsonl")).unwrap().lines().filter_map(|l| json::parse(l).ok()).collect();
        let call = |tool: &str| events.iter().find(|e| e.s("event") == "tool_end" && e.s("tool") == tool).unwrap_or_else(|| panic!("no {tool}: {events:?}"));
        let (outer, inner) = (call("ask_researcher"), call("ask_checker"));
        assert_eq!((outer.s("via"), inner.s("agent"), inner.s("via")), (String::new(), "researcher".into(), outer.s("id")), "{events:?}");
        for (agent, via) in [("researcher", outer.s("id")), ("checker", inner.s("id"))] {
            assert!(events.iter().any(|e| e.s("event") == "llm_end" && e.s("agent") == agent && e.s("via") == via), "no model call of {agent}: {events:?}");
            assert!(events.iter().any(|e| e.s("event") == "llm_start" && e.s("via") == via && !e.s("user").is_empty()), "{agent} does not report what it was asked: {events:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Structured answers and summarising, in the generated module and the runtime, with the mock model: “Judge”
    /// answers with fields (`response_format`), so its output key holds a dict of them; “Chat” gets a long history and
    /// a low `summarize_after`, so its own conversation ends up with a summary in place of the older messages. With
    /// both numbers unset (node and environment) nothing is summarised; LLM_SUMMARIZE_AFTER turns it on.
    /// An LLM router that may take several branches runs them side by side; one that hands out tasks runs a node per
    /// task. Both the exported module and the runtime, through the mock model.
    #[test]
    fn an_llm_router_takes_several_branches_or_hands_out_tasks() {
        use crate::model::Kind;
        for send in ["", "task"] {
            let mut g = crate::model::Graph::default();
            let start = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
            let router = g.add_node(Kind::Conditional, egui::pos2(0.0, 100.0));
            let billing = g.add_node(Kind::Agent, egui::pos2(-200.0, 200.0));
            let shipping = g.add_node(Kind::Agent, egui::pos2(200.0, 200.0));
            let end = g.add_node(Kind::End, egui::pos2(0.0, 400.0));
            for (id, ident) in [(billing, "billing"), (shipping, "shipping")] {
                let n = g.node_mut(id).unwrap();
                n.ident = ident.into();
                n.name = ident.into();
                n.cfg.output_key = format!("{ident}_reply");
                n.cfg.model = "openai:gpt-4o-mini".into();
                n.cfg.prompt = if send.is_empty() { "{state.input}".into() } else { "{state.task}".into() };
                n.cfg.use_history = false;
            }
            {
                let n = g.node_mut(router).unwrap();
                n.ident = "triage".into();
                n.cfg.llm_router = true;
                n.cfg.router_multi = send.is_empty();
                n.cfg.router_send = send.into();
                n.cfg.router_model = "openai:gpt-4o-mini".into();
                n.cfg.router_prompt = "{state.input}".into();
                n.rules[0].name = "billing".into();
                n.rules[1].name = "shipping".into();
            }
            assert!(g.connect(start, 0, router, 0) && g.connect(router, 0, billing, 0) && g.connect(router, 1, shipping, 0));
            assert!(g.connect(billing, 0, end, 0) && g.connect(shipping, 0, end, 0));
            if !send.is_empty() {
                // a node that runs once per task needs a reducer for what it writes
                assert!(g.issues().iter().any(|i| i.contains("runs once per task")), "{:?}", g.issues());
                for key in ["billing_reply", "shipping_reply"] {
                    g.state_fields.push((key.into(), "Annotated[str, operator.add]".into()));
                }
            }
            assert!(g.issues().is_empty(), "{:?}", g.issues());
            let code = crate::export::langgraph_python(&g, "Triage");
            let back = crate::importer::import_python(&code, None).unwrap();
            assert_eq!(back.graph.edges.len(), g.edges.len(), "{code}\n{:?}", back.warnings);

            let Some(py) = python() else { continue };
            let dir = crate::safefs::test_dir().join(format!("router-many-{send}"));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("router_mod.py"), &code).unwrap();
            for (path, text) in crate::projectdir::to_files(&g, "Triage", "").unwrap() {
                let p = dir.join("as_rt").join(path);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            }
            let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import graphelier_run
graphelier_run.install_mock_llm()
import router_mod
d = graphelier_run.load_definition(os.path.join(sys.argv[1], "as_rt"))
out = {}
for name, app in (("gen", router_mod.app), ("rt", graphelier_run.build_app(d, ignore_breakpoints=True))):
    ran = []
    for step in app.stream({"input": "a late parcel and a double charge"}, stream_mode="updates"):
        ran.extend(step)
    out[name] = sorted(ran)
print(json.dumps(out))
"##;
            let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
            let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).env_remove("CHECKPOINT_URL").stdin(Stdio::null()).output().unwrap();
            assert!(run.status.success(), "{}\n{code}", String::from_utf8_lossy(&run.stderr));
            let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
            for name in ["gen", "rt"] {
                let ran: Vec<&str> = v.get(name).map_or(&[][..], Value::arr).iter().filter_map(Value::str).collect();
                assert_eq!(ran, ["billing", "shipping"], "{send} {name}");
            }
        }
    }

    /// A tool may write a state key, return an artifact beside what the model reads, and take a nested argument typed
    /// by its own class: in the exported module and in the runtime, through the mock model.
    #[test]
    fn a_tool_writes_state_returns_an_artifact_and_takes_a_nested_argument() {
        use crate::model::{Kind, ToolDef};
        for drawn in [false, true] {
            let mut g = crate::model::Graph::default();
            g.tools.push(ToolDef {
                name: "place_order".into(),
                description: "Place an order.".into(),
                params: "order: Order | None = None".into(),
                returns: "tuple".into(),
                code: "_write_state(\"order_id\", \"A-1\")\nreturn \"placed\", {\"lines\": len(order.items) if order else 0}".into(),
                writes: "order_id".into(),
                artifact: true,
                models: "from pydantic import BaseModel\n\n\nclass Item(BaseModel):\n    sku: str = \"x\"\n\n\nclass Order(BaseModel):\n    items: list[Item] = []".into(),
                errors_to_model: true,
                ..Default::default()
            });
            let start = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
            let agent = g.add_node(Kind::Agent, egui::pos2(0.0, 100.0));
            let end = g.add_node(Kind::End, egui::pos2(0.0, 400.0));
            {
                let n = g.node_mut(agent).unwrap();
                n.ident = "clerk".into();
                n.name = "clerk".into();
                n.cfg.tools = vec!["place_order".into()];
                n.cfg.approve_tools = vec!["place_order".into()];
                n.cfg.model = "openai:gpt-4o-mini".into();
                n.cfg.prompt = "{state.input}".into();
                n.cfg.use_history = true;
            }
            assert!(g.connect(start, 0, agent, 0) && g.connect(agent, 0, end, 0));
            g.settings.checkpointer = true;
            if drawn {
                g.expand_agent(agent).unwrap();
            }
            assert!(g.issues().is_empty(), "{:?}", g.issues());
            assert!(g.all_state_fields().iter().any(|(k, _)| k == "order_id"));
            let code = crate::export::langgraph_python(&g, "Order");
            assert!(code.contains("class Order(BaseModel):") && code.contains("content_and_artifact"), "{code}");
            let back = crate::importer::import_python(&code, None).unwrap();
            assert_eq!(back.graph.nodes.len(), g.nodes.len(), "{code}\n{:?}", back.warnings);

            let Some(py) = python() else { continue };
            let dir = crate::safefs::test_dir().join(format!("tool-writes-{drawn}"));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("order_mod.py"), &code).unwrap();
            for (path, text) in crate::projectdir::to_files(&g, "Order", "").unwrap() {
                let p = dir.join("as_rt").join(path);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            }
            let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import graphelier_run
graphelier_run.install_mock_llm()
from langgraph.types import Command
import order_mod
d = graphelier_run.load_definition(os.path.join(sys.argv[1], "as_rt"))
out = {}
order_mod.place_order.metadata = {"relay_approval": True}  # the mock calls only marked tools (the runtime marks its own)
for name, app in (("gen", order_mod.app), ("rt", graphelier_run.build_app(d, ignore_breakpoints=True))):
    config = {"configurable": {"thread_id": name}}
    app.invoke({"input": "two lamps"}, config)
    end = app.invoke(Command(resume={"decisions": [{"type": "approve"}]}), config)
    out[name] = end.get("order_id", "")
print(json.dumps(out))
"##;
            let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
            let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).env_remove("CHECKPOINT_URL").stdin(Stdio::null()).output().unwrap();
            assert!(run.status.success(), "{}\n{code}", String::from_utf8_lossy(&run.stderr));
            let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
            assert_eq!((v.s("gen"), v.s("rt")), ("A-1".to_string(), "A-1".to_string()), "drawn={drawn}");
        }
    }

    /// A tool may return a list of content blocks (text and an image): the model reads the blocks as they are, with the
    /// guardrails applied to their text, and the run log shows their text. In an AI agent and a drawn loop, for a plain and
    /// an async tool, in the exported module and in the runtime.
    #[test]
    fn a_tool_returning_content_blocks_reaches_the_model_unchanged() {
        use crate::model::{Kind, ToolDef};
        let dir = crate::safefs::test_dir().join("tool-blocks");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (drawn, is_async) in [(false, false), (false, true), (true, false), (true, true)] {
            let mut g = crate::model::Graph::default();
            g.tools.push(ToolDef {
                name: "snapshot".into(),
                description: "Take a picture.".into(),
                returns: "list".into(),
                code: "return [{\"type\": \"text\", \"text\": \"by ann@example.com\"}, {\"type\": \"image\", \"base64\": \"aGk=\", \"mime_type\": \"image/png\"}]".into(),
                errors_to_model: true,
                is_async,
                ..Default::default()
            });
            let start = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
            let agent = g.add_node(Kind::Agent, egui::pos2(0.0, 100.0));
            let end = g.add_node(Kind::End, egui::pos2(0.0, 400.0));
            {
                let n = g.node_mut(agent).unwrap();
                n.ident = "viewer".into();
                n.name = "viewer".into();
                n.cfg.tools = vec!["snapshot".into()];
                n.cfg.model = "openai:gpt-4o-mini".into();
                n.cfg.prompt = "{state.input}".into();
                n.cfg.output_key = "reply".into();
                n.cfg.use_history = true;
            }
            assert!(g.connect(start, 0, agent, 0) && g.connect(agent, 0, end, 0));
            if drawn {
                g.expand_agent(agent).unwrap();
            }
            assert!(g.issues().is_empty(), "{:?}", g.issues());
            let code = crate::export::langgraph_python(&g, "Blocks");
            assert!(code.contains("def snapshot() -> list:"), "{code}");

            std::fs::write(dir.join(format!("blocks_{drawn}_{is_async}.py")), &code).unwrap();
            for (path, text) in crate::projectdir::to_files(&g, "Blocks", "").unwrap() {
                let p = dir.join(format!("rt_{drawn}_{is_async}")).join(path);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            }
        }
        let Some(py) = python() else { return };
        let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
from langchain_core.language_models.chat_models import BaseChatModel
from langchain_core.messages import AIMessage
from langchain_core.outputs import ChatGeneration, ChatResult
import langchain.chat_models as chat_models
read = []
class Scripted(BaseChatModel):
    @property
    def _llm_type(self):
        return "scripted"
    def bind_tools(self, tools, **k):
        return self
    def _generate(self, messages, stop=None, run_manager=None, **kw):
        if messages[-1].type == "human":
            call = {"name": "snapshot", "args": {}, "id": "a", "type": "tool_call"}
            return ChatResult(generations=[ChatGeneration(message=AIMessage(content="", tool_calls=[call]))])
        read.append(messages[-1].content)
        return ChatResult(generations=[ChatGeneration(message=AIMessage(content="seen"))])
chat_models.init_chat_model = lambda *a, **k: Scripted()
import graphelier_run
from importlib import import_module
logged = []
graphelier_run.emit = lambda **e: logged.append(e)
out = {}
for case in ("false_false", "false_true", "true_false", "true_true"):  # drawn, async
    d = graphelier_run.load_definition(os.path.join(sys.argv[1], f"rt_{case}"))
    for name, app in (("gen", import_module(f"blocks_{case}").app), ("rt", graphelier_run.build_app(d, ignore_breakpoints=True))):
        read.clear()
        logged.clear()
        end = app.invoke({"input": "look"}, {"configurable": {"thread_id": name}, "callbacks": [graphelier_run.make_tracer()]})
        out[f"{name}_{case}"] = {"read": read[0], "reply": end["reply"], "log": [e.get("output") for e in logged if e.get("event") == "tool_end"]}
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).env("LLM_PII_TYPES", "email").env_remove("CHECKPOINT_URL").stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        let Value::Obj(cases) = &v else { panic!("not an object: {v:?}") };
        assert_eq!(cases.len(), 8, "module and runtime, four cases each");
        for (name, got) in cases {
            let at = format!("{name} (drawn, async): {}", json::to_string(got));
            let read = got.get("read").unwrap().arr();
            assert_eq!(read.len(), 2, "{at}");
            assert_eq!((read[0].s("type"), read[0].s("text")), ("text".to_string(), "by [REDACTED_EMAIL]".to_string()), "{at}");
            assert_eq!((read[1].s("type"), read[1].s("base64"), read[1].s("mime_type")), ("image".to_string(), "aGk=".to_string(), "image/png".to_string()), "{at}");
            assert_eq!(got.s("reply"), "seen", "{at}");
            let log = got.get("log").unwrap().arr();
            assert!(log.len() == 1 && log[0].str().is_some_and(|t| t.starts_with("by ") && !t.contains("aGk=")), "{at}");
        }
    }

    /// CACHE_URL picks the node cache (in memory, or a SQLite file that serves later runs), and a cached node added
    /// to an imported graph gives the source's compile() that cache.
    #[test]
    fn cached_nodes_can_keep_results_on_disk_and_work_in_imported_graphs() {
        let source = "from typing import TypedDict\nfrom langgraph.graph import StateGraph, START, END\n\n\nclass State(TypedDict):\n    input: str\n\n\ndef first(state: State):\n    return {}\n\n\nbuilder = StateGraph(State)\nbuilder.add_node(\"first\", first)\nbuilder.add_edge(START, \"first\")\nbuilder.add_edge(\"first\", END)\napp = builder.compile()\n";
        let mut g = crate::importer::import_python(source, None).unwrap().graph;
        let first = g.nodes.iter().find(|n| n.ident == "first").unwrap().id;
        let tool = g.add_node(crate::model::Kind::Tool, egui::pos2(0.0, 300.0));
        {
            let n = g.node_mut(tool).unwrap();
            n.ident = "slow".into();
            n.name = "slow".into();
            n.cfg.code = "with open(os.environ['COUNTER'], 'a') as f:\n    f.write('x')\nreturn {}".into();
            n.cfg.cache = true;
        }
        let end = g.nodes.iter().find(|n| n.kind == crate::model::Kind::End).unwrap().id;
        g.edges.retain(|e| !(e.from == first && e.to == end));
        assert!(g.connect(first, 0, tool, 0) && g.connect(tool, 0, end, 0));
        let code = crate::export::patch(&g, g.provenance.as_deref().unwrap()).unwrap();
        assert!(code.contains("app = builder.compile(cache=_node_cache())") && code.contains("def _node_cache():"), "{code}");
        assert!(crate::importer::import_python(&code, None).unwrap().warnings.iter().all(|w| !w.contains("compile(cache")), "{code}");

        let Some(py) = python() else { return };
        let dir = crate::safefs::test_dir().join("node-cache");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("cached_mod.py"), format!("import os\n{code}")).unwrap();
        let script = "import sys\nsys.path.insert(0, sys.argv[1])\nimport cached_mod\ncached_mod.app.invoke({'input': 'a'})\n";
        // (CACHE_URL, how often the node's body ran after two processes); SQLite needs an optional package
        let sqlite = Command::new(&py).args(["-c", "import langgraph.cache.sqlite"]).output().unwrap().status.success();
        let cases = [("memory", 2), ("sqlite", 1)];
        for (kind, ran) in cases.into_iter().filter(|(k, _)| sqlite || *k != "sqlite") {
            let counter = dir.join(format!("{kind}.count"));
            let url = if kind == "sqlite" { format!("sqlite:{}", dir.join("cache.db").display()) } else { kind.to_string() };
            for _ in 0..2 {
                let run = Command::new(&py).args(["-c", script]).arg(&dir).env("CACHE_URL", &url).env("COUNTER", &counter).env_remove("CHECKPOINT_URL").stdin(Stdio::null()).output().unwrap();
                assert!(run.status.success(), "{}\n{code}", String::from_utf8_lossy(&run.stderr));
            }
            assert_eq!(std::fs::read_to_string(&counter).unwrap().len(), ran, "{kind}");
        }
    }

    /// CACHE_URL=redis://...: a second process gets the first one's result, which expires as the node says, in the exported
    /// module and the runtime. Needs the `redis` package and a server that GRAPHLR_TEST_REDIS_URL names. Without a server that
    /// answers, a run still works and nothing is cached.
    #[test]
    fn a_redis_cache_serves_a_later_process_and_a_missing_server_does_not_stop_a_run() {
        use crate::model::Kind;
        let mut g = crate::model::Graph::default();
        let start = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
        let slow = g.add_node(Kind::Tool, egui::pos2(0.0, 100.0));
        let end = g.add_node(Kind::End, egui::pos2(0.0, 200.0));
        {
            let n = g.node_mut(slow).unwrap();
            n.ident = "slow".into();
            n.name = "slow".into();
            n.cfg.code = "import os\nwith open(os.environ['COUNTER'], 'a') as f:\n    f.write('x')\nreturn {'answer': {'for': state['input'], 'items': [1, 2]}}".into();
            n.cfg.cache = true;
            n.cfg.cache_ttl = 60;
        }
        g.state_fields = vec![("input".into(), "str".into()), ("answer".into(), "dict".into())];
        assert!(g.connect(start, 0, slow, 0) && g.connect(slow, 0, end, 0));
        assert!(g.issues().is_empty(), "{:?}", g.issues());

        let url = std::env::var("GRAPHLR_TEST_REDIS_URL").ok().filter(|u| !u.is_empty());
        let Some(py) = python() else { return };
        if !Command::new(&py).args(["-c", "import redis"]).output().unwrap().status.success() {
            assert!(url.is_none(), "GRAPHLR_TEST_REDIS_URL is set, but the `redis` package is not installed");
            eprintln!("skipped the Redis cache: the `redis` package is not installed");
            return;
        }
        let dir = crate::safefs::test_dir().join("redis-cache");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("redis_mod.py"), crate::export::langgraph_python(&g, "Cached")).unwrap();
        for (path, text) in crate::projectdir::to_files(&g, "Cached", "").unwrap() {
            let p = dir.join("as_rt").join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        // prints the answer and how long the entries this process added are kept
        let script = r##"
import json, os, sys
sys.path[:0] = [sys.argv[1], sys.argv[2]]
from redis import Redis
def stored():
    try:
        return set(Redis.from_url(os.environ["CACHE_URL"]).scan_iter("langgraph:cache:*"))
    except Exception:
        return set()
if sys.argv[3] == "gen":
    from redis_mod import app
else:
    import graphelier_run
    app = graphelier_run.build_app(graphelier_run.load_definition(os.path.join(sys.argv[1], "as_rt")), ignore_breakpoints=True)
before = stored()
answer = app.invoke({"input": sys.argv[4]})["answer"]
ttls = [Redis.from_url(os.environ["CACHE_URL"]).ttl(k) for k in stored() - before]
print(json.dumps({"for": answer["for"], "items": answer["items"], "ttls": ttls}))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        // an input of its own per test run: the server may still hold the results of an earlier one
        let input = format!("{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos());
        // (server, how often the node's body runs in two processes); nothing listens on port 1
        let servers = [(Some("redis://127.0.0.1:1/0".to_string()), 2), (url, 1)];
        for (server, ran) in servers.iter().filter_map(|(u, n)| u.as_ref().map(|u| (u, *n))) {
            for kind in ["gen", "rt"] {
                let counter = dir.join(format!("{kind}-{ran}.count"));
                for turn in 0..2 {
                    let run = Command::new(&py)
                        .args(["-c", script])
                        .arg(&dir)
                        .arg(&tools)
                        .args([kind, &format!("{kind}-{input}")])
                        .env("CACHE_URL", server)
                        .env("COUNTER", &counter)
                        .env_remove("CHECKPOINT_URL")
                        .stdin(Stdio::null())
                        .output()
                        .unwrap();
                    assert!(run.status.success(), "{kind}: {}", String::from_utf8_lossy(&run.stderr));
                    let out = String::from_utf8_lossy(&run.stdout).trim().to_string();
                    let v = json::parse(&out).unwrap();
                    assert_eq!((v.s("for"), v.get("items").unwrap().arr().len()), (format!("{kind}-{input}"), 2), "a cached answer is the whole answer: {out}");
                    let ttls: Vec<f64> = v.get("ttls").unwrap().arr().iter().filter_map(|t| if let Value::Num(n) = t { Some(*n) } else { None }).collect();
                    let stored = usize::from(ran == 1 && turn == 0);
                    assert!(ttls.len() == stored && ttls.iter().all(|t| *t > 0.0 && *t <= 60.0), "{kind} turn {turn}: {out}");
                }
                assert_eq!(std::fs::read_to_string(&counter).unwrap().len(), ran, "{kind}");
            }
        }
    }

    /// Workflows that share a durable cache keep to their own results, also when file, node and input are the same: another
    /// workflow, one whose node was edited, and one with another node behind it (LangGraph caches where the run goes next, too).
    /// The same workflow gets its result back. In the exported module and the runtime.
    #[test]
    fn workflows_that_share_a_cache_keep_their_own_results() {
        use crate::model::Kind;
        let workflow = |answer: &str, more: bool| {
            let mut g = crate::model::Graph::default();
            let start = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
            let slow = g.add_node(Kind::Tool, egui::pos2(0.0, 100.0));
            let end = g.add_node(Kind::End, egui::pos2(0.0, 400.0));
            let n = g.node_mut(slow).unwrap();
            n.ident = "slow".into();
            n.name = "slow".into();
            n.cfg.code = format!("import os\nwith open(os.environ['COUNTER'], 'a') as f:\n    f.write('{answer}')\nreturn {{'answer': '{answer}'}}");
            n.cfg.cache = true;
            g.state_fields = ["input", "answer", "seen"].map(|k| (k.to_string(), "str".to_string())).to_vec();
            assert!(g.connect(start, 0, slow, 0));
            if more {
                let last = g.add_node(Kind::Tool, egui::pos2(0.0, 200.0));
                let n = g.node_mut(last).unwrap();
                n.ident = "last".into();
                n.name = "last".into();
                n.cfg.code = "return {'seen': 'yes'}".into();
                assert!(g.connect(slow, 0, last, 0) && g.connect(last, 0, end, 0));
            } else {
                assert!(g.connect(slow, 0, end, 0));
            }
            assert!(g.issues().is_empty(), "{:?}", g.issues());
            g
        };
        let Some(py) = python() else { return };
        if !Command::new(&py).args(["-c", "import langgraph.cache.sqlite"]).output().unwrap().status.success() {
            eprintln!("skipped: langgraph-checkpoint-sqlite is not installed");
            return;
        }
        let dir = crate::safefs::test_dir().join("shared-cache");
        let _ = std::fs::remove_dir_all(&dir);
        for (name, g) in [("one", workflow("a", false)), ("other", workflow("b", false)), ("longer", workflow("a", true))] {
            let code = crate::export::langgraph_python(&g, "Same name");
            // the same text comes back from an import, with nothing to warn about
            let back = crate::importer::import_python(&code, None).unwrap();
            assert!(back.warnings.is_empty(), "{:?}", back.warnings);
            assert_eq!(crate::export::patch(&back.graph, back.graph.provenance.as_deref().unwrap()).unwrap(), code);
            for (path, text) in crate::projectdir::to_files(&g, "Same name", "").unwrap().into_iter().chain([("graph.py".to_string(), code)]) {
                let p = dir.join(name).join(path);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            }
        }
        let script = r##"
import json, sys
sys.path[:0] = [sys.argv[1], sys.argv[2]]
if sys.argv[3] == "gen":
    from graph import app
else:
    import graphelier_run
    app = graphelier_run.build_app(graphelier_run.load_definition(sys.argv[1]), ignore_breakpoints=True)
end = app.invoke({"input": "x"})
print(json.dumps([end["answer"], end.get("seen", "")]))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        for kind in ["gen", "rt"] {
            let counter = dir.join(format!("{kind}.count"));
            let mut got = vec![];
            for name in ["one", "one", "other", "longer", "one"] {
                let run = Command::new(&py)
                    .args(["-c", script])
                    .arg(dir.join(name))
                    .arg(&tools)
                    .arg(kind)
                    .env("CACHE_URL", format!("sqlite:{}", dir.join(format!("{kind}.db")).display()))
                    .env("COUNTER", &counter)
                    .env_remove("CHECKPOINT_URL")
                    .stdin(Stdio::null())
                    .output()
                    .unwrap();
                assert!(run.status.success(), "{kind} {name}: {}", String::from_utf8_lossy(&run.stderr));
                got.push(String::from_utf8_lossy(&run.stdout).trim().replace([' ', '"'], ""));
            }
            assert_eq!(got, ["[a,]", "[a,]", "[b,]", "[a,yes]", "[a,]"], "{kind}");
            assert_eq!(std::fs::read_to_string(&counter).unwrap(), "aba", "{kind}: the first workflow's body runs once in three runs");
        }
    }

    /// The same for a cached node inside a subgraph. LangGraph does not pass a workflow's cache down, so the
    /// subgraph has one of its own (the same store), in the exported module and the runtime.
    #[test]
    fn a_cached_node_of_a_subgraph_keeps_to_its_own_workflow() {
        use crate::model::{Graph, Kind};
        let Some(py) = python() else { return };
        if !Command::new(&py).args(["-c", "import langgraph.cache.sqlite"]).output().unwrap().status.success() {
            eprintln!("skipped: langgraph-checkpoint-sqlite is not installed");
            return;
        }
        let dir = crate::safefs::test_dir().join("shared-cache-subgraph");
        let _ = std::fs::remove_dir_all(&dir);
        let line = |kind: Kind, ident: &str| {
            let mut g = Graph::default();
            let ids = [(Kind::Start, ""), (kind, ident), (Kind::End, "")].map(|(kind, ident)| {
                let id = g.add_node(kind, egui::pos2(0.0, 0.0));
                if !ident.is_empty() {
                    let n = g.node_mut(id).unwrap();
                    n.ident = ident.into();
                    n.name = ident.into();
                }
                id
            });
            assert!(g.connect(ids[0], 0, ids[1], 0) && g.connect(ids[1], 0, ids[2], 0));
            g.state_fields = ["input", "answer"].map(|k| (k.to_string(), "str".to_string())).to_vec();
            (g, ids[1])
        };
        let write = |g: &Graph, to: &std::path::Path| {
            for (path, text) in crate::projectdir::to_files(g, "Same name", "").unwrap() {
                let p = to.join(path);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            }
        };
        for answer in ["a", "b"] {
            let (mut child, slow) = line(Kind::Tool, "slow");
            let c = &mut child.node_mut(slow).unwrap().cfg;
            c.code = format!("import os\nwith open(os.environ['COUNTER'], 'a') as f:\n    f.write('{answer}')\nreturn {{'answer': '{answer}'}}");
            c.cache = true;
            write(&child, &dir.join(answer).join("child"));
            // the parent: the subgraph, then a cached node, which gives the run a cache
            let (mut parent, inner) = line(Kind::Subgraph, "inner");
            parent.node_mut(inner).unwrap().cfg.subgraph = "../child".into();
            parent.base_dir = Some(dir.join(answer).join("parent"));
            let end = parent.nodes.iter().find(|n| n.kind == Kind::End).unwrap().id;
            let after = parent.add_node(Kind::Tool, egui::pos2(0.0, 100.0));
            let n = parent.node_mut(after).unwrap();
            n.ident = "after".into();
            n.name = "after".into();
            n.cfg.code = "return {}".into();
            n.cfg.cache = true;
            parent.edges.retain(|e| e.to != end);
            assert!(parent.connect(inner, 0, after, 0) && parent.connect(after, 0, end, 0));
            assert!(parent.issues().is_empty(), "{:?}", parent.issues());
            write(&parent, &dir.join(answer).join("parent"));
            std::fs::write(dir.join(answer).join("parent").join("graph.py"), crate::export::langgraph_python(&parent, "Same name")).unwrap();
        }
        let script = r##"
import sys
sys.path[:0] = [sys.argv[1], sys.argv[2]]
if sys.argv[3] == "gen":
    from graph import app
else:
    import graphelier_run
    app = graphelier_run.build_app(graphelier_run.load_definition(sys.argv[1]), ignore_breakpoints=True)
print(app.invoke({"input": "x"})["answer"])
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        for kind in ["gen", "rt"] {
            let counter = dir.join(format!("{kind}.count"));
            let mut got = String::new();
            for answer in ["a", "a", "b"] {
                let run = Command::new(&py)
                    .args(["-c", script])
                    .arg(dir.join(answer).join("parent"))
                    .arg(&tools)
                    .arg(kind)
                    .env("CACHE_URL", format!("sqlite:{}", dir.join(format!("{kind}.db")).display()))
                    .env("COUNTER", &counter)
                    .env_remove("CHECKPOINT_URL")
                    .stdin(Stdio::null())
                    .output()
                    .unwrap();
                assert!(run.status.success(), "{kind} {answer}: {}", String::from_utf8_lossy(&run.stderr));
                got.push_str(String::from_utf8_lossy(&run.stdout).trim());
            }
            assert_eq!(got, "aab", "{kind}");
            assert_eq!(std::fs::read_to_string(&counter).unwrap(), "ab", "{kind}: the second run of the first workflow uses the cache");
        }
    }

    /// A Tool node whose code returns Command picks the way itself (and may Send), and a map router may give its
    /// workers an input of their own: in the exported module and in the runtime.
    #[test]
    fn a_tool_node_routes_with_command_and_a_map_router_shapes_its_worker_input() {
        use crate::model::Kind;
        let mut g = crate::model::Graph::default();
        let start = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
        let choose = g.add_node(Kind::Tool, egui::pos2(0.0, 100.0));
        let split = g.add_node(Kind::Conditional, egui::pos2(0.0, 200.0));
        let shout = g.add_node(Kind::Tool, egui::pos2(-200.0, 300.0));
        let skipped = g.add_node(Kind::Tool, egui::pos2(200.0, 300.0));
        let end = g.add_node(Kind::End, egui::pos2(0.0, 500.0));
        for (id, ident, code) in [
            (choose, "choose", "return Command(update={\"docs\": [\"a\", \"b\"]}, goto=\"seed\")"),
            (shout, "shout", "return {\"results\": [state[\"text\"] + state[\"mark\"]]}"),
            (skipped, "skipped", "return {\"results\": [\"wrong\"]}"),
        ] {
            let n = g.node_mut(id).unwrap();
            n.ident = ident.into();
            n.name = ident.into();
            n.cfg.code = code.into();
        }
        g.node_mut(choose).unwrap().cfg.goto_code = true;
        let seed = g.add_node(Kind::UpdateState, egui::pos2(0.0, 150.0));
        {
            let n = g.node_mut(seed).unwrap();
            n.ident = "seed".into();
            n.name = "seed".into();
            n.cfg.updates = vec![("mark".into(), "\"!\"".into())];
        }
        {
            let n = g.node_mut(split).unwrap();
            n.ident = "split".into();
            n.cfg.map_over = "docs".into();
            n.cfg.map_as = "text".into();
            n.cfg.map_payload = "{\"text\": item.upper(), \"mark\": state.mark}".into();
        }
        g.state_fields.push(("results".into(), "Annotated[list, operator.add]".into()));
        g.state_fields.push(("mark".into(), "str".into()));
        assert!(g.connect(start, 0, choose, 0) && g.connect(choose, 0, seed, 0) && g.connect_also(choose, 0, skipped, 0));
        assert!(g.connect(seed, 0, split, 0) && g.connect(split, 0, shout, 0) && g.connect(split, 1, end, 0));
        assert!(g.connect(shout, 0, end, 0) && g.connect(skipped, 0, end, 0));
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        let code = crate::export::langgraph_python(&g, "Route");
        assert!(code.contains("-> Command[Literal[\"seed\", \"skipped\"]]:") && !code.contains("add_edge(\"choose\""), "{code}");
        assert!(code.contains("lambda state, item: {\"text\": item.upper(), \"mark\": state[\"mark\"]}"), "{code}");
        let back = crate::importer::import_python(&code, None).unwrap();
        let router = back.graph.nodes.iter().find(|n| n.maps()).expect("the map router imports back");
        assert_eq!(router.cfg.map_payload, "{\"text\": item.upper(), \"mark\": state.mark}");

        let Some(py) = python() else { return };
        let dir = crate::safefs::test_dir().join("goto");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("route_mod.py"), &code).unwrap();
        for (path, text) in crate::projectdir::to_files(&g, "Route", "").unwrap() {
            let p = dir.join("as_rt").join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import graphelier_run
import route_mod
d = graphelier_run.load_definition(os.path.join(sys.argv[1], "as_rt"))
out = {}
for name, app in (("gen", route_mod.app), ("rt", graphelier_run.build_app(d, ignore_breakpoints=True))):
    out[name] = sorted(app.invoke({"docs": []})["results"])
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).env_remove("CHECKPOINT_URL").env_remove("CACHE_URL").stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}\n{code}", String::from_utf8_lossy(&run.stderr));
        let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        for name in ["gen", "rt"] {
            let results: Vec<&str> = v.get(name).map_or(&[][..], Value::arr).iter().filter_map(Value::str).collect();
            assert_eq!(results, ["A!", "B!"], "{name}");
        }
    }

    /// A real MCP server over stdio: its tools, resources and prompts reach an agent's tool list, and a kept session
    /// keeps the server's state between calls (a call of its own otherwise starts a fresh server).
    #[test]
    fn an_mcp_server_gives_tools_resources_and_prompts_and_may_keep_one_session() {
        let Some(py) = python() else { return };
        let has = Command::new(&py).args(["-c", "import mcp, langchain_mcp_adapters"]).output().is_ok_and(|o| o.status.success());
        if !has {
            return;
        }
        let dir = crate::safefs::test_dir().join("mcp-offers");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("server.py"),
            r#"
from mcp.server.fastmcp import FastMCP

app = FastMCP("t")
calls = []


@app.tool()
def count() -> str:
    """How often this server was asked."""
    calls.append(1)
    return str(len(calls))


@app.resource("memo://greeting")
def greeting() -> str:
    """A greeting."""
    return "hello from a resource"


@app.prompt()
def review(topic: str) -> str:
    """Asks for a review."""
    return f"Review {topic}."


app.run()
"#,
        )
        .unwrap();
        let server = crate::mcp::McpServer { command: py.clone(), args: vec![dir.join("server.py").display().to_string()], resources: true, prompts: true, ..crate::mcp::McpServer::new("t") };
        let kept = crate::mcp::McpServer { keep_session: true, name: "k".into(), resources: false, prompts: false, ..server.clone() };
        let script = r##"
import ast, json, sys
sys.path.insert(0, sys.argv[1])
import graphelier_run
tools = {t.name: t for t in graphelier_run._mcp_tools("t", ast.literal_eval(sys.argv[2]))}
kept = {t.name: t for t in graphelier_run._mcp_tools("k", ast.literal_eval(sys.argv[3]))}
print(json.dumps({
    "names": sorted(tools),
    "fresh": [tools["count"].invoke({}), tools["count"].invoke({})],
    "kept": [kept["count"].invoke({}), kept["count"].invoke({})],
    "resource": tools["t_read_resource"].invoke({"uri": "memo://greeting"}),
    "prompt": tools["t_get_prompt"].invoke({"prompt": "review", "arguments": {"topic": "docs"}}),
    "about": tools["t_read_resource"].description + tools["t_get_prompt"].description,
}))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&tools).arg(server.py()).arg(kept.py()).env_remove("GRAPHLR_MCP_TIMEOUT").stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let text = String::from_utf8_lossy(&run.stdout).trim().to_string();
        let v = json::parse(&text).unwrap();
        let list = |k: &str| v.get(k).map_or(&[][..], Value::arr).iter().filter_map(Value::str).map(str::to_string).collect::<Vec<_>>();
        assert_eq!(list("names"), ["count", "t_get_prompt", "t_read_resource"], "{text}");
        assert_eq!((list("fresh"), list("kept")), (vec!["1".to_string(), "1".into()], vec!["1".to_string(), "2".into()]), "{text}");
        assert_eq!(v.s("resource"), "hello from a resource", "{text}");
        assert!(v.s("prompt").contains("Review docs."), "{text}");
        assert!(v.s("about").contains("memo://greeting") && v.s("about").contains("review(topic)"), "{text}");
    }

    #[test]
    fn tool_settings_and_provider_arguments_reach_the_model() {
        let Some(py) = python() else { return };
        let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
import graphelier_run
from langchain.agents import create_agent
from langchain_core.language_models.fake_chat_models import GenericFakeChatModel
from langchain_core.messages import AIMessage
from langchain_core.tools import tool

@tool
def lookup() -> str:
    """Look it up."""
    return "found"

seen = []
class Model(GenericFakeChatModel):
    def bind_tools(self, tools, **kwargs):
        seen.append([kwargs.get("tool_choice"), kwargs.get("parallel_tool_calls")])
        return self

def replies():
    return iter([AIMessage(content="", tool_calls=[{"name": "lookup", "args": {}, "id": "1"}]), AIMessage(content="done")])

out = {}
agent = create_agent(Model(messages=replies()), tools=[lookup], middleware=graphelier_run._tool_options("required", False))
agent.invoke({"messages": [("user", "go")]})
out["agent"], seen = seen, []
loop = graphelier_run._bind_tools(Model(messages=replies()), [lookup], "lookup", None)
from langchain_core.messages import HumanMessage, ToolMessage
first = loop.invoke([HumanMessage("go")])
assert loop.invoke([HumanMessage("go"), first, ToolMessage("found", tool_call_id="1")]).content == "done"
out["loop_binds"] = seen
os.environ["LLM_TOOL_CHOICE"] = "none"
os.environ["LLM_PARALLEL_TOOL_CALLS"] = "1"
os.environ["LLM_MODEL_ARGS"] = '{"presence_penalty": 1, "user": "env"}'
out["env"] = list(graphelier_run._tool_settings())
out["args"] = graphelier_run._llm_options()
out["own"] = graphelier_run._llm_options(extra='{"user": "node"}')
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py)
            .arg("-c")
            .arg(script)
            .arg(&tools)
            .env_remove("LLM_TOOL_CHOICE")
            .env_remove("LLM_PARALLEL_TOOL_CALLS")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        let text = |k: &str| json::to_string(v.get(k).unwrap()).replace([' ', '\n'], "");
        // forced on the first call, free once a tool has answered
        assert_eq!(text("agent"), r#"[["any",false],[null,false]]"#);
        assert_eq!(text("loop_binds"), r#"[["lookup",null],[null,null]]"#);
        assert_eq!(text("env"), r#"["none",true]"#);
        assert!(text("args").contains(r#""user":"env""#) && text("args").contains("presence_penalty"), "{v:?}");
        assert_eq!(text("own"), r#"{"user":"node"}"#);
    }

    /// Every tool setting as the request each provider's own LangChain package builds from it, for an agent and a drawn
    /// loop. LangChain takes `none` for the name of a tool with Claude, which asked for a call instead of forbidding one.
    #[test]
    fn tool_settings_become_the_requests_the_providers_expect() {
        let Some(py) = python() else { return };
        if !Command::new(&py).args(["-c", "import langchain_anthropic, langchain_openai"]).output().unwrap().status.success() {
            eprintln!("skipped: langchain-anthropic and langchain-openai are not both installed");
            return;
        }
        let script = r##"
import json, sys
sys.path.insert(0, sys.argv[1])
import graphelier_run
from langchain.agents import create_agent
from langchain_anthropic import ChatAnthropic
from langchain_core.messages import AIMessage, HumanMessage
from langchain_core.outputs import ChatGeneration, ChatResult
from langchain_core.tools import tool
from langchain_openai import ChatOpenAI

@tool
def lookup() -> str:
    """Look it up."""
    return "found"

sent = []
def recorded(provider):
    class Recorded(provider):
        def _generate(self, messages, stop=None, run_manager=None, **kwargs):  # what would go out, and no network
            body = self._get_request_payload(messages, stop=stop, **kwargs)
            sent.append([body.get("tool_choice"), body.get("parallel_tool_calls")])
            return ChatResult(generations=[ChatGeneration(message=AIMessage(content="done"))])
    return Recorded(model="any", api_key="unused")

out = {}
for name, provider in (("claude", ChatAnthropic), ("openai", ChatOpenAI)):
    for choice, parallel in (("none", None), ("none", False), ("required", False), ("lookup", None), ("", False)):
        model = recorded(provider)
        sent.clear()
        create_agent(model, tools=[lookup], middleware=graphelier_run._tool_options(choice, parallel)).invoke({"messages": [("user", "go")]})
        graphelier_run._bind_tools(model, [lookup], choice, parallel).invoke([HumanMessage("go")])
        assert len(sent) == 2 and sent[0] == sent[1], (name, choice, parallel, sent)
        out[f"{name} {choice} {parallel}"] = sent[0]
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py)
            .args(["-c", script])
            .arg(&tools)
            .env_remove("LLM_TOOL_CHOICE")
            .env_remove("LLM_PARALLEL_TOOL_CALLS")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        for (case, want) in [
            ("claude none None", r#"[{"type":"none"},null]"#),
            ("claude none False", r#"[{"type":"none"},null]"#),
            ("claude required False", r#"[{"type":"any","disable_parallel_tool_use":true},null]"#),
            ("claude lookup None", r#"[{"type":"tool","name":"lookup"},null]"#),
            ("claude  False", r#"[{"type":"auto","disable_parallel_tool_use":true},null]"#),
            ("openai none None", r#"["none",null]"#),
            ("openai none False", r#"["none",false]"#),
            ("openai required False", r#"["required",false]"#),
            ("openai lookup None", r#"[{"type":"function","function":{"name":"lookup"}},null]"#),
            ("openai  False", r#"[null,false]"#),
        ] {
            assert_eq!(json::to_string(v.get(case).unwrap()).replace([' ', '\n'], ""), want, "{case}");
        }
    }

    /// A server that explains a refused request in its own way (LM Studio: `{"error": "text"}`): the client library then says
    /// only "Error code: 400", so the run's events add the server's words, once, and leave a message that has them alone.
    #[test]
    fn a_refused_model_call_says_why() {
        let Some(py) = python() else { return };
        if !Command::new(&py).args(["-c", "import langchain_openai"]).output().unwrap().status.success() {
            eprintln!("skipped: langchain-openai is not installed");
            return;
        }
        let script = r##"
import json, sys, threading
from http.server import BaseHTTPRequestHandler, HTTPServer
sys.path.insert(0, sys.argv[1])
import graphelier_run
from langchain_openai import ChatOpenAI

class Refuses(BaseHTTPRequestHandler):
    def do_POST(self):
        self.rfile.read(int(self.headers["content-length"]))
        why = "tool_choice must be a string"
        body = json.dumps({"error": why if self.path.startswith("/short") else {"message": why, "type": "invalid"}}).encode()
        self.send_response(400)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *args):
        pass

server = HTTPServer(("127.0.0.1", 0), Refuses)
threading.Thread(target=server.serve_forever, daemon=True).start()
logged = []
graphelier_run.emit = lambda **e: logged.append(e)
out = {"plain": graphelier_run._error_text(ValueError("no"))}
for shape in ("short", "usual"):
    logged.clear()
    model = ChatOpenAI(model="any", api_key="unused", base_url=f"http://127.0.0.1:{server.server_port}/{shape}", max_retries=0)
    try:
        model.invoke("hi", {"callbacks": [graphelier_run.make_tracer()]})
    except Exception as error:
        out[shape] = [graphelier_run._error_text(error)] + [e["message"] for e in logged if e["event"] == "llm_error"]
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).args(["-c", script]).arg(&tools).stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        assert_eq!(v.s("plain"), "ValueError: no");
        for shape in ["short", "usual"] {
            let texts = v.get(shape).unwrap().arr();
            assert_eq!(texts.len(), 2, "{v:?}");
            for text in texts {
                let text = text.str().unwrap();
                assert!(text.contains("400") && text.matches("tool_choice must be a string").count() == 1, "{shape}: {text}");
            }
        }
    }

    /// The settings and message shapes a fake model takes without complaint, against real providers: tool choice, parallel
    /// calls, provider arguments, a tool that returns a picture, and routers that pick several branches or hand out tasks, in
    /// the exported module and the runtime. It costs money, so it runs only for the models GRAPHLR_TEST_LIVE_MODELS lists
    /// (`provider:model`, separated by commas; they must read images), with each provider's key in the environment. A key alone never starts it.
    #[test]
    #[ignore = "calls real models, which costs money: set GRAPHLR_TEST_LIVE_MODELS and add `-- --ignored`"]
    fn real_providers_accept_what_graphelier_sends() {
        use crate::model::{Graph, Kind, NodeCfg, ToolDef};
        let models = std::env::var("GRAPHLR_TEST_LIVE_MODELS").ok().filter(|m| !m.trim().is_empty()).expect("GRAPHLR_TEST_LIVE_MODELS lists the models to call (provider:model, separated by commas)");
        let py = python().expect("GRAPHLR_TEST_LIVE_MODELS is set, but python3 has no langgraph");

        let agent = |drawn: bool, set: &dyn Fn(&mut NodeCfg)| {
            let mut g = Graph::default();
            g.tools.push(ToolDef {
                name: "price".into(),
                description: "The price of one fruit.".into(),
                params: "fruit: str".into(),
                code: "return {\"apple\": \"41 cents\", \"pear\": \"67 cents\"}.get(fruit.lower().rstrip(\"s\"), \"unknown\")".into(),
                ..Default::default()
            });
            g.tools.push(ToolDef {
                name: "swatch".into(),
                description: "A picture filled with one colour.".into(),
                returns: "list".into(),
                // a 64 x 64 red PNG
                code: "import base64, struct, zlib\ndef chunk(kind, data):\n    return struct.pack(\">I\", len(data)) + kind + data + struct.pack(\">I\", zlib.crc32(kind + data))\npng = b\"\\x89PNG\\r\\n\\x1a\\n\" + chunk(b\"IHDR\", struct.pack(\">IIBBBBB\", 64, 64, 8, 2, 0, 0, 0)) + chunk(b\"IDAT\", zlib.compress((b\"\\0\" + b\"\\xff\\0\\0\" * 64) * 64)) + chunk(b\"IEND\", b\"\")\nreturn [{\"type\": \"text\", \"text\": \"The swatch:\"}, {\"type\": \"image\", \"base64\": base64.b64encode(png).decode(), \"mime_type\": \"image/png\"}]".into(),
                ..Default::default()
            });
            let start = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
            let id = g.add_node(Kind::Agent, egui::pos2(0.0, 100.0));
            let end = g.add_node(Kind::End, egui::pos2(0.0, 400.0));
            let n = g.node_mut(id).unwrap();
            n.ident = "worker".into();
            n.name = "worker".into();
            n.cfg.model = "$LLM_MODEL".into();
            n.cfg.prompt = "{state.input}".into();
            n.cfg.output_key = "reply".into();
            n.cfg.tools = vec!["price".into()];
            n.cfg.use_history = drawn; // the drawn loop keeps its conversation there
            set(&mut n.cfg);
            assert!(g.connect(start, 0, id, 0) && g.connect(id, 0, end, 0));
            if drawn {
                g.expand_agent(id).unwrap();
            }
            g
        };
        let router = |multi: bool, structured: bool, send: &str| {
            let mut g = Graph::default();
            let start = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
            let router = g.add_node(Kind::Conditional, egui::pos2(0.0, 100.0));
            let end = g.add_node(Kind::End, egui::pos2(0.0, 400.0));
            let n = g.node_mut(router).unwrap();
            n.ident = "triage".into();
            n.cfg.llm_router = true;
            n.cfg.router_multi = multi;
            n.cfg.router_structured = structured;
            n.cfg.router_send = send.into();
            n.cfg.router_model = "$LLM_MODEL".into();
            n.cfg.router_prompt = "{state.input}".into();
            n.rules[0].name = "billing".into();
            n.rules[0].expr = Some("charges, invoices and refunds".into());
            n.rules[1].name = "shipping".into();
            n.rules[1].expr = Some("parcels and deliveries".into());
            assert!(g.connect(start, 0, router, 0));
            for (port, ident) in ["billing", "shipping"].into_iter().enumerate() {
                let id = g.add_node(Kind::Tool, egui::pos2(300.0 * port as f32, 200.0));
                let n = g.node_mut(id).unwrap();
                n.ident = ident.into();
                n.name = ident.into();
                n.cfg.code = format!("return {{\"done\": [\"{ident}: \" + str(state.get(\"task\", \"\"))]}}");
                assert!(g.connect(router, port, id, 0) && g.connect(id, 0, end, 0));
            }
            g.state_fields = vec![("input".into(), "str".into()), ("task".into(), "str".into()), ("done".into(), "Annotated[list, operator.add]".into())];
            g
        };

        let dir = crate::safefs::test_dir().join("live");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut cases: Vec<(String, Graph)> = vec![
            ("route_one".into(), router(false, false, "")),
            ("route_one_structured".into(), router(false, true, "")),
            ("route_several".into(), router(true, false, "")),
            ("route_several_structured".into(), router(true, true, "")),
            ("route_tasks".into(), router(false, false, "task")),
            ("arguments".into(), agent(false, &|c| {
                c.tools.clear();
                c.model_args = "{\"max_tokens\": 32}".into();
            })),
        ];
        for drawn in [false, true] {
            let form = if drawn { "loop" } else { "agent" };
            cases.push((format!("none_{form}"), agent(drawn, &|c| c.tool_choice = "none".into())));
            cases.push((format!("none_serial_{form}"), agent(drawn, &|c| {
                c.tool_choice = "none".into();
                c.parallel_tool_calls = Some(false);
            })));
            cases.push((format!("required_{form}"), agent(drawn, &|c| c.tool_choice = "required".into())));
            cases.push((format!("named_{form}"), agent(drawn, &|c| c.tool_choice = "price".into())));
            cases.push((format!("serial_{form}"), agent(drawn, &|c| c.parallel_tool_calls = Some(false))));
            cases.push((format!("parallel_{form}"), agent(drawn, &|c| c.parallel_tool_calls = Some(true))));
            cases.push((format!("picture_{form}"), agent(drawn, &|c| c.tools = vec!["swatch".into()])));
            // OpenAI takes a picture from a tool only through its Responses API: its own service gets this form, others the plain one
            cases.push((format!("picture_responses_{form}"), agent(drawn, &|c| {
                c.tools = vec!["swatch".into()];
                c.model_args = "{\"use_responses_api\": true}".into();
            })));
        }
        for (name, g) in &cases {
            assert!(g.issues().is_empty(), "{name}: {:?}", g.issues());
            std::fs::write(dir.join(format!("live_{name}.py")), crate::export::langgraph_python(g, "Live")).unwrap();
            for (path, text) in crate::projectdir::to_files(g, "Live", "").unwrap() {
                let p = dir.join(format!("rt_{name}")).join(path);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            }
        }
        let script = r##"
import json, os, sys
from concurrent.futures import ThreadPoolExecutor
from importlib import import_module
sys.path[:0] = [sys.argv[1], sys.argv[2]]
import graphelier_run
from langchain_core.callbacks import BaseCallbackHandler

class Seen(BaseCallbackHandler):
    def __init__(self):
        self.calls, self.tokens = [], 0
    def on_llm_end(self, response, **kwargs):
        message = response.generations[0][0].message
        self.calls.append(len(message.tool_calls))
        self.tokens = max(self.tokens, (message.usage_metadata or {}).get("output_tokens", 0))

FRUIT = "What do an apple and a pear cost? Look up each with the price tool, then answer."
ASK = {
    "none": "In one short sentence: what is an apple?",
    "required": "I like apples.",  # nothing to look up: only the setting makes the model call the tool
    "named": "I like apples.",
    "serial": FRUIT,
    "parallel": FRUIT,
    "picture": "Call swatch once. Then answer with the name of the colour in the picture, one word.",
    "arguments": "Write the numbers from one to two hundred as words.",
    "route_one": "My parcel is late.",
    "route": "Two separate things: my parcel is late, and you charged me twice.",
}

def problem(name, app):
    kind = next(k for k in sorted(ASK, key=len, reverse=True) if name.startswith(k))
    seen = Seen()
    end = app.invoke({"input": ASK[kind]}, {"callbacks": [seen], "configurable": {"thread_id": name}, "recursion_limit": 25})
    reply, calls = str(end.get("reply", "")).lower(), seen.calls
    if kind == "none":
        ok = not any(calls) and "apple" in reply
    elif kind in ("required", "named"):
        ok = calls[0] >= 1 and calls[-1] == 0 and reply
    elif kind in ("serial", "parallel"):
        ok = "41" in reply and "67" in reply and (kind == "parallel" or max(calls) == 1)
    elif kind == "picture":
        ok = "red" in reply
    elif kind == "arguments":
        ok = 0 < seen.tokens <= 32
    else:
        done = sorted(d.split(": ")[0] for d in end["done"])
        ok = done == (["shipping"] if kind == "route_one" else ["billing", "shipping"])
        ok = ok and (name != "route_tasks" or all(d.split(": ", 1)[1].strip() for d in end["done"]))
    return "" if ok else f"calls per reply {calls}, most output tokens {seen.tokens}, reply {reply[:200]!r}, done {end.get('done')}"

wrong, ran = [], 0
for model in [m.strip() for m in os.environ["GRAPHLR_TEST_LIVE_MODELS"].split(",") if m.strip()]:
    os.environ["LLM_MODEL"] = model  # read when a graph is built or run
    openai = model.startswith("openai:") and "api.openai.com" in os.environ.get("OPENAI_BASE_URL", "https://api.openai.com")
    jobs = []
    for name in sys.argv[3:]:
        if name.startswith("picture") and name.startswith("picture_responses") != openai:
            continue
        d = graphelier_run.load_definition(os.path.join(sys.argv[1], f"rt_{name}"))
        jobs += [("module", name, import_module(f"live_{name}").app), ("runtime", name, graphelier_run.build_app(d, ignore_breakpoints=True))]
    def check(job):
        where, name, app = job
        try:
            said = problem(name, app)
        except Exception as e:
            said = graphelier_run._error_text(e)[:600]
        return said and f"{model}, {name}, {where}: {said}"
    with ThreadPoolExecutor(4) as pool:  # few at a time: accounts have rate limits
        results = list(pool.map(check, jobs))
    ran += len(results)
    wrong += [r for r in results if r]
print(json.dumps({"ran": ran, "wrong": wrong}))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let mut run = Command::new(&py);
        run.args(["-c", script]).arg(&dir).arg(&tools).args(cases.iter().map(|(name, _)| name)).stdin(Stdio::null());
        // the test's own settings only: the keys, base URLs and timeout of the shell stay
        for (name, _) in std::env::vars().filter(|(k, _)| k.starts_with("LLM_") || k == "CHECKPOINT_URL" || k == "GRAPHLR_MOCK_LLM") {
            run.env_remove(name);
        }
        // A cap on the answer: where a forced call is not enforced a model can ramble, and hold up the cases beside it.
        let timeout = std::env::var("LLM_TIMEOUT").ok().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| "60".into());
        let run = run.env("LLM_TIMEOUT", timeout).env("LLM_MAX_TOKENS", "1000").env("LLM_MAX_RETRIES", "1").output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        let wrong: Vec<&str> = v.get("wrong").unwrap().arr().iter().filter_map(Value::str).collect();
        let listed = models.split(',').filter(|m| !m.trim().is_empty()).count();
        // as a module and in the runtime, with one of the two picture forms
        let runs = listed * (cases.len() - 2) * 2;
        assert_eq!(v.get("ran"), Some(&Value::Num(runs as f64)), "every case ran for every model");
        // written past the test harness, which hides what a passing test prints: a pass must say which models it is about
        let _ = std::io::Write::write_all(&mut std::io::stderr(), format!("\n{models}: {} of {runs} cases passed\n", runs - wrong.len()).as_bytes());
        assert!(wrong.is_empty(), "{} of {runs} failed:\n{}", wrong.len(), wrong.join("\n"));
    }

    #[test]
    fn agents_answer_with_fields_and_long_conversations_are_summarised() {
        use crate::model::Kind;
        let Some(py) = python() else { return };
        let mut g = crate::model::Graph::default();
        let start = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
        let end = g.add_node(Kind::End, egui::pos2(0.0, 400.0));
        let judge = g.add_node(Kind::Agent, egui::pos2(0.0, 100.0));
        let chat = g.add_node(Kind::Agent, egui::pos2(0.0, 200.0));
        for (id, ident, key) in [(judge, "judge", "judgement"), (chat, "chat", "reply")] {
            let n = g.node_mut(id).unwrap();
            n.ident = ident.into();
            n.name = ident.into();
            n.cfg.output_key = key.into();
            n.cfg.model = "openai:gpt-4o-mini".into();
            n.cfg.prompt = "{state.input}".into();
        }
        let field = |n: &str, t: &str, d: &str| (n.to_string(), t.to_string(), d.to_string());
        g.node_mut(judge).unwrap().cfg.answer_fields = vec![
            field("score", "int", "1 to 5"),
            field("verdict", "enum:pass|fail", ""),
            field("source", "object?", ""),
            field("source.name", "str", ""),
            field("points", "list[object]", ""),
            field("points.text", "str", ""),
        ];
        {
            let c = &mut g.node_mut(chat).unwrap().cfg;
            c.use_history = true;
            c.resume = true;
            c.summarize_keep = 2;
        }
        assert!(g.connect(start, 0, judge, 0) && g.connect(judge, 0, chat, 0) && g.connect(chat, 0, end, 0));
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        assert!(g.all_state_fields().contains(&("judgement".into(), "dict".into())));

        let dir = crate::safefs::test_dir().join("answer-summary");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("as_mod.py"), crate::export::langgraph_python(&g, "Answers")).unwrap();
        for (path, text) in crate::projectdir::to_files(&g, "Answers", "").unwrap() {
            let p = dir.join("as_rt").join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import graphelier_run
graphelier_run.install_mock_llm()
import as_mod
d = graphelier_run.load_definition(os.path.join(sys.argv[1], "as_rt"))
history = []
for i in range(8):
    history += [("user", f"question {i}: " + "words " * 40), ("ai", f"answer {i}: " + "words " * 40)]
out = {}
for setting in ("", "60"):
    if setting:
        os.environ["LLM_SUMMARIZE_AFTER"] = setting
    else:
        os.environ.pop("LLM_SUMMARIZE_AFTER", None)
    for name, app in (("gen", as_mod.app), ("rt", graphelier_run.build_app(d, ignore_breakpoints=True))):
        if name == "gen":
            as_mod._chat_agent.cache_clear()  # the agent is built once; the variable is read when it is built
        final = app.invoke({"input": "rate this", "messages": history})
        conv = [m.content for m in final["chat_conversation"]]
        out[f"{name}{setting}"] = {"judgement": final["judgement"], "summary": any("summary of the conversation" in str(c) for c in conv), "kept": len(conv)}

# large tool results push the task, the only user message, far back: it must survive summarising again and again
from langchain_core.language_models.fake_chat_models import GenericFakeChatModel
from langchain_core.messages import AIMessage, HumanMessage, ToolMessage
def turn(i):
    return [AIMessage(content="", tool_calls=[{"name": "read", "args": {}, "id": f"c{i}"}]), ToolMessage(content="x" * 25000, tool_call_id=f"c{i}")]
for name, module in (("gen", as_mod), ("rt", graphelier_run)):
    replies = iter([AIMessage(content=f"SUMMARY {n}") for n in range(3)] + [AIMessage(content="")])
    middleware = module._summarization(lambda: GenericFakeChatModel(messages=replies), 100, 4)[0]
    messages, kept, next_id = [HumanMessage(content="THE TASK")], [], 0
    for _ in range(4):
        for _ in range(4):
            messages, next_id = messages + turn(next_id), next_id + 1
        try:
            messages = middleware.before_model({"messages": messages}, None)["messages"][1:]
        except RuntimeError as e:
            kept.append(str(e)[:26])
            break
        kept.append(",".join(m.content.split("\n\n")[-1] for m in messages if m.type == "human"))
    out[f"{name}_rounds"] = ";".join(kept)

# the size that counts is what the model was sent (old results cleared), not the whole history
def used(tokens):
    return AIMessage(content="", tool_calls=[{"name": "read", "args": {}, "id": "u"}], usage_metadata={"input_tokens": tokens, "output_tokens": 0, "total_tokens": tokens})
for name, module in (("gen", as_mod), ("rt", graphelier_run)):
    seen = []
    class Recording(GenericFakeChatModel):
        def _generate(self, messages, *args, **kwargs):
            seen.append(sum(len(str(m.content)) for m in messages))
            return super()._generate(messages, *args, **kwargs)
    middleware = module._summarization(lambda: Recording(messages=iter([AIMessage(content="SUMMARY")] * 9)), 1000, 2)[0]
    history = [HumanMessage(content="THE TASK")] + [m for i in range(8) for m in turn(i)]
    result = ToolMessage(content="ok", tool_call_id="u")
    below = middleware.before_model({"messages": history + [used(500), result]}, None) is None
    above = middleware.before_model({"messages": history + [used(1500), result]}, None) is not None
    grown = middleware.before_model({"messages": history + [used(500), ToolMessage(content="x" * 25000, tool_call_id="u")]}, None) is not None
    # 8 results of 25,000 characters are in the history: the summary call must not be handed all of them
    out[f"{name}_sent"] = [below, above, grown, max(seen) < 20000]
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py)
            .arg("-c")
            .arg(script)
            .arg(&dir)
            .arg(&tools)
            .env_remove("CHECKPOINT_URL")
            .env_remove("LLM_SUMMARIZE_KEEP")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        for name in ["gen_sent", "rt_sent"] {
            let sent: Vec<_> = v.get(name).map_or(&[][..], Value::arr).iter().map(Value::bool).collect();
            assert_eq!(sent, [Some(true); 4], "{name}: {v:?}");
        }
        for name in ["gen_rounds", "rt_rounds"] {
            assert_eq!(v.s(name), "THE TASK,SUMMARY 0;THE TASK,SUMMARY 1;THE TASK,SUMMARY 2;summarising gave no summar", "{name}: {v:?}");
        }
        for name in ["gen", "rt", "gen60", "rt60"] {
            let r = v.get(name).unwrap();
            let j = r.get("judgement").unwrap();
            assert_eq!((j.get("score").and_then(Value::num), j.s("verdict")), (Some(0.0), "pass".into()), "{name}: {v:?}");
            assert_eq!(j.get("source").map(|o| o.s("name")), Some("[mock name]".into()), "{name}: {v:?}");
            assert_eq!(j.get("points").map_or(&[][..], Value::arr).first().map(|o| o.s("text")), Some("[mock text]".into()), "{name}: {v:?}");
            let summarised = r.get("summary").and_then(Value::bool) == Some(true);
            assert_eq!(summarised, name.ends_with("60"), "{name}: summarised only when LLM_SUMMARIZE_AFTER is set: {v:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Start -> “Worker” (tool `lookup` waits for approval; model `openai:gpt-unavailable` fails in mock runs, the
    /// fallback `openai:gpt-4o-mini` answers) -> End.
    fn approval_graph() -> crate::model::Graph {
        use crate::model::Kind;
        let mut g = crate::model::Graph::default();
        let start = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
        let worker = g.add_node(Kind::Agent, egui::pos2(0.0, 100.0));
        let end = g.add_node(Kind::End, egui::pos2(0.0, 200.0));
        g.tools.push(crate::model::ToolDef {
            name: "lookup".into(),
            description: "Look a word up".into(),
            params: "query: str".into(),
            returns: "str".into(),
            code: "return f\"found {query}\"".into(),
            origin: None,
            ..Default::default()
        });
        {
            let n = g.node_mut(worker).unwrap();
            n.name = "Worker".into();
            n.ident = "worker".into();
            n.cfg.output_key = "reply".into();
            n.cfg.prompt = "{state.input}".into();
            n.cfg.model = "openai:gpt-unavailable".into();
            n.cfg.fallback_models = vec!["openai:gpt-4o-mini".into()];
            n.cfg.tools = vec!["lookup".into()];
            n.cfg.approve_tools = vec!["lookup".into()];
        }
        assert!(g.connect(start, 0, worker, 0) && g.connect(worker, 0, end, 0));
        g
    }

    /// Model fallback and approval of tool calls: the runtime (approve, edit, reject), the generated module (fallback,
    /// also from LLM_FALLBACK_MODELS), the CLI (exit 3 without an answer, `--human file:` with one) and the in-app runner
    /// (the approval is one readable question; the reply "yes" runs the tool).
    #[test]
    fn a_failing_model_falls_back_and_a_tool_call_waits_for_approval() {
        let Some(py) = python() else { return };
        let g = approval_graph();
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        assert!(crate::export::needs_checkpointer(&g));
        let dir = crate::safefs::test_dir().join("approval");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ap_mod.py"), crate::export::langgraph_python(&g, "Approval")).unwrap();
        let project = dir.join("project");
        for (path, text) in crate::projectdir::to_files(&g, "Approval", "").unwrap() {
            let p = project.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import graphelier_run
graphelier_run.install_mock_llm()
from langgraph.types import Command
out = {}
app = graphelier_run.build_app(graphelier_run.load_definition(os.path.join(sys.argv[1], "project")), ignore_breakpoints=True)
for i, reply in enumerate(["yes", '{"args": {"query": "dogs"}}', "not now"]):
    cfg = {"configurable": {"thread_id": f"t{i}"}}
    asked = [i.value for chunk in app.stream({"input": "cats"}, cfg, stream_mode="updates") for i in chunk.get("__interrupt__", ())]
    final = app.invoke(Command(resume=graphelier_run.approval_answer(asked[0], reply)), cfg)
    out[reply[:3]] = {"approval": graphelier_run.is_approval(asked[0]), "text": graphelier_run.approval_text(asked[0]), "reply": final["reply"]}
import ap_mod
cfg = {"configurable": {"thread_id": "gen"}}
out["gen"] = ap_mod.app.invoke({"input": "cats"}, cfg)["reply"]
print(json.dumps(out))
"##;
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).env_remove("CHECKPOINT_URL").env_remove("LLM_FALLBACK_MODELS").stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        let yes = v.get("yes").unwrap();
        assert_eq!(yes.get("approval").and_then(Value::bool), Some(true), "{v:?}");
        assert!(yes.s("text").starts_with("Approve the tool call lookup({\"query\": \"[mock query]\"})?"), "{v:?}");
        // the first model fails, the fallback answers after the approved call ran
        assert!(yes.s("reply").starts_with("[mock openai:gpt-4o-mini]") && yes.s("reply").contains("found [mock query]"), "{v:?}");
        // edited: LangChain tells the model the call was replaced (the mock echoes only the start of that text)
        assert!(v.get("{\"a").unwrap().s("reply").contains("a human reviewer replaced this tool call"), "edited: {v:?}");
        let no = v.get("not").unwrap().s("reply");
        assert!(no.contains("not now") && !no.contains("found"), "rejected: {no}");
        assert!(v.s("gen").starts_with("[mock openai:gpt-4o-mini]"), "generated module falls back: {v:?}");

        // the CLI: no answer = exit 3 with the question; an answers file approves
        let cli = |extra: &[&str]| {
            let mut c = Command::new(&py);
            c.arg(tools.join("graphelier_run.py")).args(["run", "--mock", "--set", "input=cats"]).args(extra).arg(project.join(crate::projectdir::MANIFEST));
            c.env_remove("CHECKPOINT_URL").env_remove("LLM_FALLBACK_MODELS").stdin(Stdio::null()).output().unwrap()
        };
        let stop = cli(&[]);
        assert_eq!(stop.status.code(), Some(3), "{}", String::from_utf8_lossy(&stop.stderr));
        assert!(String::from_utf8_lossy(&stop.stderr).contains("Approve the tool call lookup"), "{}", String::from_utf8_lossy(&stop.stderr));
        let answers = dir.join("answers.json");
        std::fs::write(&answers, r#"{"worker": "yes"}"#).unwrap();
        let ok = cli(&["--human", &format!("file:{}", answers.display())]);
        assert_eq!(ok.status.code(), Some(0), "{}", String::from_utf8_lossy(&ok.stderr));
        assert!(String::from_utf8_lossy(&ok.stdout).contains("found [mock query]"), "{}", String::from_utf8_lossy(&ok.stdout));

        // the in-app runner, on the runtime as the app runs it
        let shim = dir.join("graphelier_app.py");
        std::fs::write(
            &shim,
            format!(
                "import sys\nsys.path.insert(0, {:?})\nimport graphelier_run\napp = graphelier_run.build_app(graphelier_run.load_definition({:?}))\n",
                crate::runner::script_dir().unwrap().display().to_string(),
                project.join(crate::projectdir::MANIFEST).display().to_string()
            ),
        )
        .unwrap();
        let mut h = Handle::spawn(&py, &shim, "{\"input\": \"cats\"}", 25, true, &[]).unwrap();
        let (mut events, mut asked) = (vec![], String::new());
        let t = Instant::now();
        while h.running() && t.elapsed() < Duration::from_secs(60) {
            for m in h.poll() {
                if let Msg::Event(e) = m {
                    if e.s("event") == "interrupt" && asked.is_empty() {
                        asked = e.get("value").and_then(|v| v.arr().first().cloned()).map(|q| q.s("")).unwrap_or_default();
                        asked = if asked.is_empty() { json::to_string(e.get("value").unwrap()) } else { asked };
                        h.reply("yes");
                    }
                    events.push(e);
                }
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(asked.contains("Approve the tool call lookup"), "{asked}");
        let done = events.iter().find(|e| e.s("event") == "done").unwrap_or_else(|| panic!("the run finishes: {events:?}"));
        assert!(done.get("state").unwrap().s("reply").contains("found [mock query]"), "{done:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The tool-call limit, run end to end: a model that asks for two tool calls in one turn gets the second refused when
    /// the limit is 1 (the node's value, then LLM_MAX_TOOL_CALLS), in the generated module and the runtime.
    #[test]
    fn the_tool_call_limit_refuses_further_calls() {
        let Some(py) = python() else { return };
        let mut g = approval_graph();
        let worker = g.nodes.iter().find(|n| n.ident == "worker").unwrap().id;
        {
            let c = &mut g.node_mut(worker).unwrap().cfg;
            c.fallback_models.clear();
            c.approve_tools.clear();
            c.model = "openai:gpt-4o-mini".into();
        }
        let dir = crate::safefs::test_dir().join("toollimit");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let write = |g: &crate::model::Graph, tag: &str| {
            std::fs::write(dir.join(format!("tl_{tag}.py")), crate::export::langgraph_python(g, "Limits")).unwrap();
            for (path, text) in crate::projectdir::to_files(g, "Limits", "").unwrap() {
                let p = dir.join(format!("rt_{tag}")).join(path);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            }
        };
        write(&g, "env");
        g.node_mut(worker).unwrap().cfg.max_tool_calls = 1;
        write(&g, "own");
        let script = r##"
import importlib, json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import graphelier_run
import langchain.chat_models as chat_models
from langchain_core.language_models.chat_models import BaseChatModel
from langchain_core.messages import AIMessage
from langchain_core.outputs import ChatGeneration, ChatResult

class TwoCalls(BaseChatModel):
    """Asks for `lookup` twice in its first turn, then answers with what the tool messages said."""
    @property
    def _llm_type(self):
        return "two-calls"
    def bind_tools(self, tools, **kwargs):
        return self
    def _generate(self, messages, stop=None, run_manager=None, **kwargs):
        results = [str(m.content) for m in messages if m.type == "tool"]
        calls = [{"name": "lookup", "args": {"query": q}, "id": q, "type": "tool_call"} for q in ("cats", "dogs")]
        msg = AIMessage(content=" | ".join(results)) if results else AIMessage(content="", tool_calls=calls)
        return ChatResult(generations=[ChatGeneration(message=msg)])

chat_models.init_chat_model = lambda *a, **k: TwoCalls()

def ask(tag):
    app = graphelier_run.build_app(graphelier_run.load_definition(os.path.join(sys.argv[1], "rt_" + tag)))
    gen = importlib.import_module("tl_" + tag)
    cfg = {"configurable": {"thread_id": tag}}
    return [app.invoke({"input": "x"}, cfg)["reply"], gen.app.invoke({"input": "x"}, cfg)["reply"]]

out = {"none": ask("env"), "own": ask("own")}
os.environ["LLM_MAX_TOOL_CALLS"] = "1"
del sys.modules["tl_env"]  # the module keeps the agent it built without the variable
out["env"] = ask("env")
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).env_remove("CHECKPOINT_URL").env_remove("LLM_MAX_TOOL_CALLS").env_remove("LLM_MAX_MODEL_CALLS").stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        for (tag, limited) in [("none", false), ("own", true), ("env", true)] {
            let replies = v.get(tag).unwrap().arr();
            assert_eq!(replies.len(), 2, "{v:?}");
            for r in replies.iter().filter_map(Value::str) {
                assert!(r.contains("found cats"), "{tag}: {v:?}");
                assert_eq!(!r.contains("found dogs"), limited, "{tag}: {v:?}");
                assert_eq!(r.to_lowercase().contains("limit"), limited, "{tag}: {v:?}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Nodes running side by side publish with `get_stream_writer()`: every event names the node that published it, also
    /// when two publish the very same object.
    #[test]
    fn custom_events_of_parallel_nodes_name_their_node() {
        let Some(py) = python() else { return };
        let script = r##"
import json, sys, time
sys.path.insert(0, sys.argv[1])
import graphelier_run
graphelier_run.track_publishers()
from typing import TypedDict
from langgraph.config import get_stream_writer
from langgraph.graph import StateGraph, START, END

class State(TypedDict, total=False):
    x: str

SAME = {"step": 1}
def node(name):
    def run(state):
        write = get_stream_writer()
        write(SAME)
        time.sleep(0.05)
        write(f"from {name}")
        return {}
    return run

g = StateGraph(State)
for n in ("left", "right"):
    g.add_node(n, node(n))
    g.add_edge(START, n)
    g.add_edge(n, END)
seen = []
graphelier_run.emit = lambda **e: seen.append([e.get("node", ""), e["data"] if isinstance(e["data"], str) else "same"])
for chunk in g.compile().stream({}, stream_mode="custom"):
    graphelier_run.custom_event(chunk)
print(json.dumps(sorted(seen)))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&tools).stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), r#"[["left", "from left"], ["left", "same"], ["right", "from right"], ["right", "same"]]"#);
    }

    /// Call limits and request options: the node's own value wins over the variable, the variable applies when the node
    /// sets none, in the generated module and the runtime. The approval graph's agent makes two model calls (the tool
    /// call, then the answer), so a limit of 1 ends it after the approved call with LangChain's "run limit (1/1)" note.
    #[test]
    fn call_limits_and_request_options_come_from_the_node_or_the_environment() {
        let Some(py) = python() else { return };
        let mut g = approval_graph();
        let worker = g.nodes.iter().find(|n| n.ident == "worker").unwrap().id;
        {
            let c = &mut g.node_mut(worker).unwrap().cfg;
            c.fallback_models.clear();
            c.model = "openai:gpt-4o-mini".into();
            c.max_tokens = 800;
            c.top_p = Some(0.5);
            c.seed = Some(7);
            c.llm_max_retries = Some(0);
            c.llm_timeout = 30.0;
        }
        let dir = crate::safefs::test_dir().join("limits");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let write = |g: &crate::model::Graph, tag: &str| {
            std::fs::write(dir.join(format!("lim_{tag}.py")), crate::export::langgraph_python(g, "Limits")).unwrap();
            for (path, text) in crate::projectdir::to_files(g, "Limits", "").unwrap() {
                let p = dir.join(format!("rt_{tag}")).join(path);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            }
        };
        write(&g, "env");
        g.node_mut(worker).unwrap().cfg.max_model_calls = 1;
        write(&g, "own");
        let module = std::fs::read_to_string(dir.join("lim_own.py")).unwrap();
        assert!(module.contains("**_llm_options(timeout=30, max_retries=0, max_tokens=800, top_p=0.5, seed=7)"), "{module}");
        assert!(module.contains("+ _call_limits(1, 0)"), "{module}");

        let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import graphelier_run
graphelier_run.install_mock_llm()
import langchain.chat_models as chat_models
seen = []
mock = chat_models.init_chat_model
def spy(model=None, *a, **k):
    seen.append({key: k[key] for key in ("timeout", "max_retries", "max_tokens", "top_p", "seed") if key in k})
    return mock(model, *a, **k)
chat_models.init_chat_model = spy
from langgraph.types import Command
os.environ["LLM_MAX_TOKENS"] = "100"  # the node's 800 wins
out = {}
def ask(app, thread):
    cfg = {"configurable": {"thread_id": thread}}
    asked = [i.value for chunk in app.stream({"input": "cats"}, cfg, stream_mode="updates") for i in chunk.get("__interrupt__", ())]
    return app.invoke(Command(resume=graphelier_run.approval_answer(asked[0], "yes")), cfg)["reply"] if asked else None
for tag in ("own", "env"):
    if tag == "env":
        os.environ["LLM_MAX_MODEL_CALLS"] = "1"
    app = graphelier_run.build_app(graphelier_run.load_definition(os.path.join(sys.argv[1], "rt_" + tag)), ignore_breakpoints=True)
    out["rt_" + tag] = ask(app, tag)
os.environ.pop("LLM_MAX_MODEL_CALLS")
import lim_own
out["gen"] = lim_own.app.invoke({"input": "cats"}, {"configurable": {"thread_id": "g"}})["reply"]
out["seen"] = seen
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py)
            .arg("-c")
            .arg(script)
            .arg(&dir)
            .arg(&tools)
            .env_remove("CHECKPOINT_URL")
            .env_remove("LLM_MAX_MODEL_CALLS")
            .env_remove("LLM_MAX_TOOL_CALLS")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        for tag in ["rt_own", "rt_env"] {
            assert!(v.s(tag).contains("run limit (1/1)"), "{tag}: the limit ends the agent after the approved call: {v:?}");
        }
        assert!(v.s("gen").starts_with("[mock openai:gpt-4o-mini]"), "{v:?}");
        // every model the runtime and the module made got the node's options, not LLM_MAX_TOKENS
        let seen = v.get("seen").unwrap().arr();
        assert!(seen.len() >= 3, "{v:?}");
        for s in seen {
            assert_eq!(
                (s.f("max_tokens", 0.0), s.f("top_p", 0.0), s.f("seed", 0.0), s.f("max_retries", -1.0), s.f("timeout", 0.0)),
                (800.0, 0.5, 7.0, 0.0, 30.0),
                "{v:?}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Reliability settings, in the generated module and the runtime: a node that always fails is tried 3 times (only
    /// on `ValueError`, exact short waits), then its error goes into `problem` and the run goes on at `recover` instead
    /// of its own edge; a cached node runs once for two runs with the same input.
    #[test]
    fn a_failing_node_is_retried_then_handled_and_a_cached_node_runs_once() {
        use crate::model::Kind;
        let Some(py) = python() else { return };
        let dir = crate::safefs::test_dir().join("reliability");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut g = crate::model::Graph::default();
        let s = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
        let costly = g.add_node(Kind::Tool, egui::pos2(0.0, 100.0));
        let flaky = g.add_node(Kind::Tool, egui::pos2(0.0, 200.0));
        let recover = g.add_node(Kind::UpdateState, egui::pos2(200.0, 300.0));
        let e = g.add_node(Kind::End, egui::pos2(0.0, 400.0));
        g.state_fields = vec![("topic".into(), "str".into())];
        let set = |g: &mut crate::model::Graph, id, ident: &str, f: &dyn Fn(&mut crate::model::NodeCfg)| {
            let n = g.node_mut(id).unwrap();
            n.ident = ident.into();
            n.name = ident.into();
            f(&mut n.cfg);
        };
        set(&mut g, costly, "costly", &|c| {
            c.code = "open(os.environ[\"GRAPHLR_TEST_LOG\"], \"a\").write(\"costly\\n\")\nreturn {}".into();
            c.cache = true;
        });
        set(&mut g, flaky, "flaky", &|c| {
            c.code = "open(os.environ[\"GRAPHLR_TEST_LOG\"], \"a\").write(\"flaky\\n\")\nraise ValueError(\"no luck\")".into();
            c.retry = 3;
            c.retry_initial = 0.01;
            c.retry_backoff = 1.0;
            c.retry_no_jitter = true;
            c.retry_on = vec!["ValueError".into()];
            c.on_error = "recover".into();
            c.error_key = "problem".into();
        });
        set(&mut g, recover, "recover", &|c| {
            c.updates = vec![("done".into(), "\"recovered\"".into())];
            c.defer = true;
        });
        assert!(g.connect(s, 0, costly, 0) && g.connect(costly, 0, flaky, 0) && g.connect(flaky, 0, e, 0) && g.connect(recover, 0, e, 0));
        assert!(g.issues().is_empty(), "the error handler is a way into recover: {:?}", g.issues());
        let module = crate::export::langgraph_python(&g, "Reliable");
        for want in [
            "retry_policy=RetryPolicy(max_attempts=3, initial_interval=0.01, backoff_factor=1.0, jitter=False, retry_on=_exceptions([\"ValueError\"])), error_handler=_on_error(\"problem\", \"recover\")",
            "graph.add_node(\"costly\", costly, cache_policy=CachePolicy(key_func=_cache_key()))",
            "graph.add_node(\"recover\", recover, defer=True)",
            "cache=_node_cache()",
        ] {
            assert!(module.contains(want), "{want}\n{module}");
        }
        std::fs::write(dir.join("reliable_mod.py"), &module).unwrap();
        for (path, text) in crate::projectdir::to_files(&g, "Reliable", "").unwrap() {
            let p = dir.join("project").join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import graphelier_run
def twice(app, log):
    os.environ["GRAPHLR_TEST_LOG"] = os.path.join(sys.argv[1], log)
    cfg = {"configurable": {"thread_id": "t"}}
    first = app.invoke({"topic": "x"}, cfg)
    app.invoke({"topic": "x"}, cfg)
    return {"state": first, "log": open(os.environ["GRAPHLR_TEST_LOG"]).read().split()}
import reliable_mod
out = {"gen": twice(reliable_mod.app, "gen.log")}
out["rt"] = twice(graphelier_run.build_app(graphelier_run.load_definition(os.path.join(sys.argv[1], "project"))), "rt.log")
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).env_remove("CHECKPOINT_URL").stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let text = String::from_utf8_lossy(&run.stdout).trim().to_string();
        let v = json::parse(&text).unwrap();
        for path in ["gen", "rt"] {
            let r = v.get(path).unwrap();
            let state = r.get("state").unwrap();
            assert_eq!(state.s("problem"), "flaky: ValueError: no luck", "{path}: {text}");
            assert_eq!(state.s("done"), "recovered", "{path}: {text}");
            let log: Vec<String> = r.get("log").map_or(&[][..], crate::json::Value::arr).iter().filter_map(|x| x.str().map(str::to_string)).collect();
            assert_eq!(log.iter().filter(|l| *l == "costly").count(), 1, "cached for the second run, {path}: {text}");
            assert_eq!(log.iter().filter(|l| *l == "flaky").count(), 6, "3 attempts in each of two runs, {path}: {text}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Async node code and timeouts, in the generated module and the runtime (both run the graph synchronously): an
    /// async Python step awaits and returns; an async step past its timeout is cancelled and a synchronous one gives up
    /// waiting, each with a TimeoutError that "on failure" routes on, and the run ends long before the slow code would.
    #[test]
    fn async_python_steps_run_and_slow_nodes_time_out() {
        use crate::model::Kind;
        let Some(py) = python() else { return };
        let dir = crate::safefs::test_dir().join("timeouts");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut g = crate::model::Graph::default();
        let s = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
        let fetch = g.add_node(Kind::Tool, egui::pos2(0.0, 100.0));
        let slow = g.add_node(Kind::Tool, egui::pos2(0.0, 200.0));
        let sync_slow = g.add_node(Kind::Tool, egui::pos2(200.0, 300.0));
        let rescue = g.add_node(Kind::UpdateState, egui::pos2(200.0, 400.0));
        let e = g.add_node(Kind::End, egui::pos2(0.0, 500.0));
        g.state_fields = vec![("topic".into(), "str".into()), ("got".into(), "str".into())];
        let set = |g: &mut crate::model::Graph, id, ident: &str, f: &dyn Fn(&mut crate::model::NodeCfg)| {
            let n = g.node_mut(id).unwrap();
            n.ident = ident.into();
            n.name = ident.into();
            f(&mut n.cfg);
        };
        set(&mut g, fetch, "fetch", &|c| {
            c.code = "await __import__(\"asyncio\").sleep(0)\nreturn {\"got\": state[\"topic\"] + \" async\"}".into();
            c.code_async = true;
        });
        set(&mut g, slow, "slow", &|c| {
            c.code = "await __import__(\"asyncio\").sleep(30)\nreturn {}".into();
            c.code_async = true;
            c.timeout = 0.3;
            c.on_error = "sync_slow".into();
            c.error_key = "late1".into();
        });
        set(&mut g, sync_slow, "sync_slow", &|c| {
            c.code = "__import__(\"time\").sleep(20)\nreturn {}".into();
            c.timeout = 0.3;
            c.on_error = "rescue".into();
            c.error_key = "late2".into();
        });
        set(&mut g, rescue, "rescue", &|c| c.updates = vec![("done".into(), "\"rescued\"".into())]);
        assert!(g.connect(s, 0, fetch, 0) && g.connect(fetch, 0, slow, 0) && g.connect(slow, 0, e, 0) && g.connect(sync_slow, 0, e, 0) && g.connect(rescue, 0, e, 0));
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        let module = crate::export::langgraph_python(&g, "Timeouts");
        for want in ["async def fetch(state: State) -> dict:", "graph.add_node(\"fetch\", _bounded(fetch))", "graph.add_node(\"slow\", _bounded(slow, 0.3), error_handler=", "graph.add_node(\"sync_slow\", _bounded(sync_slow, 0.3), error_handler="] {
            assert!(module.contains(want), "{want}\n{module}");
        }
        std::fs::write(dir.join("timeouts_mod.py"), &module).unwrap();
        for (path, text) in crate::projectdir::to_files(&g, "Timeouts", "").unwrap() {
            let p = dir.join("project").join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let script = r##"
import json, os, sys, time
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import graphelier_run
def timed(app):
    t = time.monotonic()
    state = app.invoke({"topic": "news"}, {"configurable": {"thread_id": "t"}})
    return {"state": state, "secs": time.monotonic() - t}
import timeouts_mod
out = {"gen": timed(timeouts_mod.app)}
out["rt"] = timed(graphelier_run.build_app(graphelier_run.load_definition(os.path.join(sys.argv[1], "project"))))
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let began = Instant::now();
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).env_remove("CHECKPOINT_URL").stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        assert!(began.elapsed() < Duration::from_secs(12), "an abandoned 20 s call does not hold the process at exit: {:?}", began.elapsed());
        let text = String::from_utf8_lossy(&run.stdout).trim().to_string();
        let v = json::parse(&text).unwrap();
        for path in ["gen", "rt"] {
            let r = v.get(path).unwrap();
            let state = r.get("state").unwrap();
            assert_eq!(state.s("got"), "news async", "{path}: {text}");
            assert_eq!(state.s("late1"), "slow: TimeoutError: node slow took longer than 0.3 s", "{path}: {text}");
            assert_eq!(state.s("late2"), "sync_slow: TimeoutError: node sync_slow took longer than 0.3 s", "{path}: {text}");
            assert_eq!(state.s("done"), "rescued", "{path}: {text}");
            assert!(r.f("secs", 99.0) < 3.0, "the timeouts cut the run short, {path}: {text}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A subgraph node runs another project folder, in the generated module (the child module embedded) and the runtime
    /// (the child definition loaded): `topic` is passed in because both workflows have it, `notes` is taken back from
    /// the child's `summary`. A project that runs itself is refused with the same text by both.
    #[test]
    fn a_subgraph_node_runs_another_project_and_a_cycle_is_refused() {
        use crate::model::Kind;
        let Some(py) = python() else { return };
        let dir = crate::safefs::test_dir().join("subgraph");
        let _ = std::fs::remove_dir_all(&dir);
        let write = |g: &crate::model::Graph, name: &str, sub: &str| {
            for (path, text) in crate::projectdir::to_files(g, name, "").unwrap() {
                let p = dir.join(sub).join(path);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            }
        };
        // the child: summary = topic + "!"
        let mut child = crate::model::Graph::default();
        let (s, u, e) = (child.add_node(Kind::Start, egui::pos2(0.0, 0.0)), child.add_node(Kind::UpdateState, egui::pos2(0.0, 100.0)), child.add_node(Kind::End, egui::pos2(0.0, 200.0)));
        child.state_fields = vec![("topic".into(), "str".into()), ("summary".into(), "str".into())];
        {
            let n = child.node_mut(u).unwrap();
            n.ident = "shout".into();
            n.cfg.updates = vec![("summary".into(), "state.topic + \"!\"".into())];
        }
        assert!(child.connect(s, 0, u, 0) && child.connect(u, 0, e, 0));
        write(&child, "Shouter", "child");
        // the parent runs it
        let build = |sub: &str, base: &str| {
            let mut g = crate::model::Graph::default();
            let (s, r, e) = (g.add_node(Kind::Start, egui::pos2(0.0, 0.0)), g.add_node(Kind::Subgraph, egui::pos2(0.0, 100.0)), g.add_node(Kind::End, egui::pos2(0.0, 200.0)));
            g.state_fields = vec![("topic".into(), "str".into())];
            let n = g.node_mut(r).unwrap();
            n.ident = "research".into();
            n.name = "Research".into();
            n.cfg.subgraph = sub.into();
            n.cfg.subgraph_outputs = vec![("notes".into(), "summary".into())];
            assert!(g.connect(s, 0, r, 0) && g.connect(r, 0, e, 0));
            g.base_dir = Some(dir.join(base));
            g
        };
        let parent = build("../child", "parent");
        assert!(parent.issues().is_empty(), "{:?}", parent.issues());
        write(&parent, "Parent", "parent");
        let module = crate::export::langgraph_python(&parent, "Parent");
        assert!(module.contains("return _subgraph_call(_research_graph(), state, [(\"topic\", \"topic\")], [(\"notes\", \"summary\")], json.loads("), "{module}");
        assert!(module.contains("def shout(state: State) -> dict:"), "the child module is embedded: {module}");
        std::fs::write(dir.join("parent_mod.py"), &module).unwrap();
        // the same child saved as one file runs the same way
        std::fs::write(dir.join("shouter.relay.json"), crate::project::to_json(&child, "Shouter", "")).unwrap();
        let single = build("../shouter.relay.json", "single");
        assert!(single.issues().is_empty(), "{:?}", single.issues());
        write(&single, "Single", "single");
        std::fs::write(dir.join("single_mod.py"), crate::export::langgraph_python(&single, "Single")).unwrap();
        let looped = build(".", "loop");
        write(&looped, "Loop", "loop");
        let cycle = "Research: the subgraph project “.” runs this workflow again (a cycle)";
        assert!(crate::export::langgraph_python(&looped, "Loop").contains(&format!("raise FileNotFoundError({})", crate::nodegen::py_str(cycle))));

        let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import graphelier_run
import parent_mod
out = {"gen": parent_mod.app.invoke({"topic": "hi"})}
out["rt"] = graphelier_run.build_app(graphelier_run.load_definition(os.path.join(sys.argv[1], "parent"))).invoke({"topic": "hi"})
import single_mod
out["single_gen"] = single_mod.app.invoke({"topic": "hi"})
out["single_rt"] = graphelier_run.build_app(graphelier_run.load_definition(os.path.join(sys.argv[1], "single"))).invoke({"topic": "hi"})
try:
    graphelier_run.build_app(graphelier_run.load_definition(os.path.join(sys.argv[1], "loop")))
except graphelier_run.DefinitionError as e:
    out["cycle"] = str(e)
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).env_remove("CHECKPOINT_URL").stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let text = String::from_utf8_lossy(&run.stdout).trim().to_string();
        let v = json::parse(&text).unwrap();
        // a run in the app reports the child's node as a step of the subgraph node
        let out = Command::new(&py)
            .arg(tools.join("graphelier_runner.py"))
            .arg(dir.join("parent_mod.py"))
            .args(["--input", "{\"topic\": \"hi\"}"])
            .env_remove("CHECKPOINT_URL")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let events = String::from_utf8_lossy(&out.stdout);
        let steps: Vec<Value> = events.lines().filter_map(|l| json::parse(l).ok()).filter(|e| e.s("event").starts_with("step_")).collect();
        assert_eq!(steps.iter().map(|e| (e.s("event"), e.s("node"), e.s("name"))).collect::<Vec<_>>(), [("step_start".to_string(), "research".to_string(), "shout".to_string()), ("step_end".into(), "research".into(), "shout".into())], "{events}{}", String::from_utf8_lossy(&out.stderr));
        assert!(steps[1].s("output").contains("hi!"), "{events}");
        for path in ["gen", "rt", "single_gen", "single_rt"] {
            let state = v.get(path).unwrap();
            assert_eq!((state.s("topic"), state.s("notes")), ("hi".to_string(), "hi!".to_string()), "{path}: {text}");
            assert!(state.get("summary").is_none(), "only the mapped key comes back: {text}");
        }
        assert_eq!(v.s("cycle"), cycle, "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An agent takes its tools from an MCP server (`fixtures/mcp/echo_server.py`, stdio) in the generated module and
    /// the runtime: the server's `tools` list keeps only `shout`, a variable named in `env` reaches the server, and the
    /// tool's text comes back to the model. Skipped without langchain-mcp-adapters.
    #[test]
    fn an_agent_calls_the_tools_of_an_mcp_server() {
        use crate::model::Kind;
        let Some(py) = python() else { return };
        if !Command::new(&py).arg("-c").arg("import langchain_mcp_adapters, mcp").output().is_ok_and(|o| o.status.success()) {
            return;
        }
        let server = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/mcp/echo_server.py");
        let mut g = crate::model::Graph::default();
        let start = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
        let agent = g.add_node(Kind::Agent, egui::pos2(0.0, 100.0));
        let end = g.add_node(Kind::End, egui::pos2(0.0, 200.0));
        let mut m = crate::mcp::McpServer::new("echo");
        m.command = py.clone();
        m.args = vec![server.display().to_string()];
        m.env = vec!["RELAY_TEST_MCP".into()];
        m.tools = vec!["shout".into()];
        g.mcp_servers.push(m);
        {
            let n = g.node_mut(agent).unwrap();
            n.ident = "asker".into();
            n.cfg.output_key = "reply".into();
            n.cfg.prompt = "Go".into();
            n.cfg.model = "openai:gpt-4o-mini".into();
            n.cfg.tools = vec!["mcp:echo".into()];
        }
        assert!(g.connect(start, 0, agent, 0) && g.connect(agent, 0, end, 0));
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        assert!(crate::runtime::requirements(&g).contains("langchain-mcp-adapters"));
        assert!(crate::ci::contract(&g).iter().any(|u| u.name == "RELAY_TEST_MCP" && u.secret), "the server's variable is part of the contract");

        let dir = crate::safefs::test_dir().join("mcp");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let module = crate::export::langgraph_python(&g, "MCP");
        assert!(module.contains("        tools=_mcp_tools(\"echo\", {\"transport\": \"stdio\", \"command\": "), "{module}");
        std::fs::write(dir.join("mcp_mod.py"), &module).unwrap();
        let write = |g: &crate::model::Graph, folder: &str| {
            for (path, text) in crate::projectdir::to_files(g, "MCP", "").unwrap() {
                let p = dir.join(folder).join(path);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            }
        };
        write(&g, "project");
        // the same agent with the server marked "ask first": every tool it gives waits for approval
        g.node_mut(agent).unwrap().cfg.approve_tools = vec!["mcp:echo".into()];
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        let ask_module = crate::export::langgraph_python(&g, "MCP");
        assert!(ask_module.contains("+ _tool_approval([t.name for t in _mcp_tools(\"echo\", "), "{ask_module}");
        std::fs::write(dir.join("mcp_ask.py"), &ask_module).unwrap();
        write(&g, "project_ask");
        let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
from langchain_core.language_models.chat_models import BaseChatModel
from langchain_core.messages import AIMessage
from langchain_core.outputs import ChatGeneration, ChatResult
import langchain.chat_models as chat_models
bound = []
class Scripted(BaseChatModel):
    @property
    def _llm_type(self):
        return "scripted"
    def bind_tools(self, tools, **k):
        bound.append(sorted(t.name for t in tools))
        return self
    def _generate(self, messages, stop=None, run_manager=None, **kw):
        if messages[-1].type == "human":
            call = {"name": "shout", "args": {"text": "hi"}, "id": "a", "type": "tool_call"}
            return ChatResult(generations=[ChatGeneration(message=AIMessage(content="", tool_calls=[call]))])
        return ChatResult(generations=[ChatGeneration(message=AIMessage(content=messages[-1].content))])
chat_models.init_chat_model = lambda *a, **k: Scripted()
import graphelier_run
import mcp_mod
out = {"gen": mcp_mod.app.invoke({}, {"configurable": {"thread_id": "g"}})["reply"]}
graphelier_run._MCP_LISTED.clear()
app = graphelier_run.build_app(graphelier_run.load_definition(os.path.join(sys.argv[1], "project")), ignore_breakpoints=True)
out["rt"] = app.invoke({})["reply"]
out["bound"] = bound
import mcp_ask
ask_rt = graphelier_run.build_app(graphelier_run.load_definition(os.path.join(sys.argv[1], "project_ask")), ignore_breakpoints=True)
out["asked"] = []
for i, a in enumerate((mcp_ask.app, ask_rt)):
    for chunk in a.stream({}, {"configurable": {"thread_id": f"ask{i}"}}, stream_mode="updates"):
        out["asked"] += [c["name"] for x in chunk.get("__interrupt__", ()) for c in x.value["action_requests"]]
server = {"transport": "stdio", "command": sys.executable, "args": [sys.argv[3]], "env": []}
out["late"] = []
for seconds in ("0.001", "soon"):
    os.environ["GRAPHLR_MCP_TIMEOUT"] = seconds
    for make in (mcp_mod._mcp_tools, graphelier_run._mcp_tools):
        try:
            make("late", server)
        except (TimeoutError, ValueError) as e:
            out["late"].append(str(e))
# A kept session whose server has stopped is opened again, for the next call.
import signal, time
os.environ["GRAPHLR_MCP_TIMEOUT"] = "30"
pid_server = os.path.join(os.path.dirname(sys.argv[3]), "pid_server.py")
kept = {"transport": "stdio", "command": sys.executable, "args": [pid_server], "env": [], "session": True}
out["reopened"] = []
for make in (mcp_mod._mcp_tools, graphelier_run._mcp_tools):
    pid = make("pid", kept)[0]
    first = pid.invoke({})
    same = pid.invoke({})
    os.kill(int(first), getattr(signal, "SIGKILL", signal.SIGTERM))
    time.sleep(1)
    out["reopened"].append([first == same, first != pid.invoke({})])
# The MCP client can answer a cancelled call with an error of its own; an error within the limit stays what it is.
import asyncio
from langchain_mcp_adapters.client import MultiServerMCPClient
async def breaks_when_cancelled(self, **k):
    try:
        await asyncio.sleep(60)
    except asyncio.CancelledError:
        raise ExceptionGroup("unhandled errors in a TaskGroup", [OSError("stream closed")])
async def fails_at_once(self, **k):
    raise OSError("no such server")
out["broken"] = []
for seconds, get_tools in (("0.05", breaks_when_cancelled), ("60", fails_at_once)):
    os.environ["GRAPHLR_MCP_TIMEOUT"] = seconds
    MultiServerMCPClient.get_tools = get_tools
    for make in (mcp_mod._mcp_tools, graphelier_run._mcp_tools):
        try:
            make("late", server)
        except Exception as e:
            out["broken"].append(f"{type(e).__name__}: {e}")
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py)
            .arg("-c")
            .arg(script)
            .arg(&dir)
            .arg(&tools)
            .arg(&server)
            .env("RELAY_TEST_MCP", "passed")
            .env_remove("CHECKPOINT_URL")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let text = String::from_utf8_lossy(&run.stdout).trim().to_string();
        let v = json::parse(&text).unwrap();
        assert_eq!([v.s("gen"), v.s("rt")], ["HI! [passed]", "HI! [passed]"], "{text}");
        assert_eq!(json::to_string(v.get("asked").unwrap()), r#"["shout","shout"]"#, "{text}");
        assert!(!text.contains("whisper"), "the server's tools list keeps only shout: {text}");
        let late: Vec<&str> = v.get("late").unwrap().arr().iter().map(|x| x.str().unwrap()).collect();
        assert_eq!(late.len(), 4, "{text}");
        assert!(late[..2].iter().all(|m| m.contains("did not answer within 0.001 seconds (GRAPHLR_MCP_TIMEOUT)")) && late[2..].iter().all(|m| m.contains("must be a number of seconds")), "{late:?}");
        assert_eq!((late[0], late[2]), (late[1], late[3]), "the generated module and the runtime say the same");
        let broken: Vec<&str> = v.get("broken").unwrap().arr().iter().map(|x| x.str().unwrap()).collect();
        let timeout = "TimeoutError: MCP server late did not answer within 0.05 seconds (GRAPHLR_MCP_TIMEOUT)";
        assert_eq!(broken, [timeout, timeout, "OSError: no such server", "OSError: no such server"]);
        for (i, seen) in v.get("reopened").unwrap().arr().iter().enumerate() {
            let seen: Vec<bool> = seen.arr().iter().map(|x| matches!(x, Value::Bool(true))).collect();
            assert_eq!(seen, [true, true], "one session while the server lives, a new one after it stopped (helper {i}): {text}");
        }
        assert_eq!(v.get("reopened").unwrap().arr().len(), 2, "{text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An LLM router with its own instruction and structured (tool-call) answers, in the generated module and the runtime:
    /// the prompt ends with the instruction ({routes} filled in), the route comes from `with_structured_output`, and the
    /// offline mock model answers through the same tool (its first route).
    #[test]
    fn an_llm_router_answers_through_a_tool_after_its_own_instruction() {
        use crate::model::{Kind, Rule};
        let Some(py) = python() else { return };
        let mut g = crate::model::Graph::default();
        let start = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
        let pick = g.add_node(Kind::Conditional, egui::pos2(0.0, 100.0));
        let end = g.add_node(Kind::End, egui::pos2(0.0, 300.0));
        let routes = [("billing", Some("invoices")), ("tech", Some("bugs")), ("other", None)];
        {
            let n = g.node_mut(pick).unwrap();
            n.ident = "pick".into();
            n.cfg.llm_router = true;
            n.cfg.router_model = "openai:gpt-4o-mini".into();
            n.cfg.router_instruction = "Pick one of {routes}.".into();
            n.cfg.router_structured = true;
            n.rules = routes.iter().map(|(name, d)| Rule { name: (*name).into(), expr: d.map(str::to_string) }).collect();
        }
        assert!(g.connect(start, 0, pick, 0));
        for (i, (name, _)) in routes.iter().enumerate() {
            let u = g.add_node(Kind::UpdateState, egui::pos2(i as f32 * 200.0, 200.0));
            let n = g.node_mut(u).unwrap();
            n.ident = format!("to_{name}");
            n.cfg.updates = vec![("picked".into(), format!("\"{name}\""))];
            assert!(g.connect(pick, i, u, 0));
            assert!(g.connect(u, 0, end, 0));
        }
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        let dir = crate::safefs::test_dir().join("llm-router-tool");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("route_mod.py"), crate::export::langgraph_python(&g, "Router")).unwrap();
        for (path, text) in crate::projectdir::to_files(&g, "Router", "").unwrap() {
            let p = dir.join("project").join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import graphelier_run
prompts, schemas = [], []
class Structured:
    def __init__(self, schema):
        schemas.append(schema)
    def invoke(self, prompt):
        prompts.append(prompt)
        return {"route": "tech", "reason": "a bug"}
class Fake:
    def with_structured_output(self, schema):
        return Structured(schema)
    def invoke(self, prompt):
        raise AssertionError("a structured router does not read text")
import route_mod
route_mod.init_chat_model = lambda *a, **k: Fake()
out = {"gen": route_mod.app.invoke({"input": "x"})["picked"]}
d = graphelier_run.load_definition(os.path.join(sys.argv[1], "project"))
real = graphelier_run.new_chat_model
graphelier_run.new_chat_model = lambda *a, **k: Fake()
out["rt"] = graphelier_run.build_app(d, ignore_breakpoints=True).invoke({"input": "x"})["picked"]
graphelier_run.new_chat_model = real
graphelier_run.install_mock_llm()
out["mock"] = graphelier_run.build_app(d, ignore_breakpoints=True).invoke({"input": "x"})["picked"]
out["prompts"] = prompts
out["enum"] = schemas[0]["properties"]["route"]["enum"]
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).env_remove("CHECKPOINT_URL").stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let text = String::from_utf8_lossy(&run.stdout).trim().to_string();
        let v = json::parse(&text).unwrap();
        assert_eq!([v.s("gen"), v.s("rt"), v.s("mock")], ["tech", "tech", "billing"], "{text}");
        assert!(text.contains(r#""enum": ["billing", "tech", "other"]"#) || text.contains(r#""enum":["billing","tech","other"]"#), "{text}");
        assert_eq!(text.matches("- other: anything else\\n\\nPick one of billing, tech, other.").count(), 2, "both prompts end with the instruction: {text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Tool options, in the generated module and the runtime: a described parameter reaches the model's tool schema,
    /// a tool that reads the state sees the workflow's `city`, and a tool whose errors go to the model answers
    /// "error: ValueError: nope" instead of failing the run (an async tool here), and an async tool awaits and reads the
    /// state although the agent runs synchronously. A scripted model calls the three tools in its first turn.
    #[test]
    fn tools_describe_their_parameters_read_the_state_and_return_errors_to_the_model() {
        use crate::model::{Kind, ToolDef};
        let Some(py) = python() else { return };
        let mut g = crate::model::Graph::default();
        let start = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
        let asker = g.add_node(Kind::Agent, egui::pos2(0.0, 100.0));
        let end = g.add_node(Kind::End, egui::pos2(0.0, 200.0));
        g.state_fields.push(("city".into(), "str".into()));
        g.tools.push(ToolDef {
            name: "where_am_i".into(),
            description: "Where the user is".into(),
            params: "units: str".into(),
            returns: "str".into(),
            code: "return f\"{state.get('city')} in {units}\"".into(),
            arg_docs: vec![("units".into(), "c or f".into())],
            reads_state: true,
            ..Default::default()
        });
        g.tools.push(ToolDef {
            name: "boom".into(),
            description: "Always fails".into(),
            returns: "str".into(),
            code: "raise ValueError(\"nope\")".into(),
            errors_to_model: true,
            is_async: true,
            ..Default::default()
        });
        g.tools.push(ToolDef {
            name: "later".into(),
            description: "Answers after waiting (an async tool that reads the state)".into(),
            returns: "str".into(),
            code: "await __import__(\"asyncio\").sleep(0)\nreturn f\"{state.get('city')} later\"".into(),
            reads_state: true,
            is_async: true,
            ..Default::default()
        });
        {
            let n = g.node_mut(asker).unwrap();
            n.ident = "asker".into();
            n.name = "Asker".into();
            n.cfg.output_key = "reply".into();
            n.cfg.prompt = "Go".into();
            n.cfg.model = "openai:gpt-4o-mini".into();
            n.cfg.tools = vec!["where_am_i".into(), "boom".into(), "later".into()];
        }
        assert!(g.connect(start, 0, asker, 0) && g.connect(asker, 0, end, 0));
        assert!(g.issues().is_empty(), "{:?}", g.issues());

        let dir = crate::safefs::test_dir().join("tool-options");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let module = crate::export::langgraph_python(&g, "Tool options");
        assert!(module.contains("def where_am_i(units: Annotated[str, \"c or f\"]) -> str:"), "{module}");
        assert!(module.contains("    state = _state()  # a copy of the workflow state\n"), "{module}");
        assert!(module.contains("    with _tools_see(state):\n        result = _asker_agent().invoke("), "{module}");
        assert!(module.contains("    except Exception as e:  # errors go back to the model\n        return f\"error: {type(e).__name__}: {e}\""), "{module}");
        assert!(module.contains("@tool\nasync def later() -> str:") && module.contains("\nlater = _sync_also(later)\n"), "{module}");
        std::fs::write(dir.join("opt_mod.py"), &module).unwrap();
        for (path, text) in crate::projectdir::to_files(&g, "Tool options", "").unwrap() {
            let p = dir.join("project").join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
from langchain_core.language_models.chat_models import BaseChatModel
from langchain_core.messages import AIMessage
from langchain_core.outputs import ChatGeneration, ChatResult
from langchain_core.utils.function_calling import convert_to_openai_tool
import langchain.chat_models as chat_models
schemas = {}
class Scripted(BaseChatModel):
    @property
    def _llm_type(self):
        return "scripted"
    def bind_tools(self, tools, **k):
        for t in tools:
            f = convert_to_openai_tool(t)["function"]
            schemas[f["name"]] = f["parameters"]
        return self
    def _generate(self, messages, stop=None, run_manager=None, **kw):
        if messages[-1].type == "human":
            calls = [{"name": "where_am_i", "args": {"units": "c"}, "id": "a", "type": "tool_call"}, {"name": "boom", "args": {}, "id": "b", "type": "tool_call"}, {"name": "later", "args": {}, "id": "c", "type": "tool_call"}]
            return ChatResult(generations=[ChatGeneration(message=AIMessage(content="", tool_calls=calls))])
        return ChatResult(generations=[ChatGeneration(message=AIMessage(content=" | ".join(m.content for m in messages if m.type == "tool")))])
chat_models.init_chat_model = lambda *a, **k: Scripted()
import graphelier_run
import opt_mod
out = {"gen": opt_mod.app.invoke({"city": "Oslo"}, {"configurable": {"thread_id": "g"}})["reply"]}
app = graphelier_run.build_app(graphelier_run.load_definition(os.path.join(sys.argv[1], "project")), ignore_breakpoints=True)
out["rt"] = app.invoke({"city": "Oslo"})["reply"]
out["schema"] = schemas["where_am_i"]
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).env_remove("CHECKPOINT_URL").stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        for path in ["gen", "rt"] {
            assert_eq!(v.s(path), "Oslo in c | error: ValueError: nope | Oslo later", "{path}: {v:?}");
        }
        let units = v.get("schema").and_then(|s| s.get("properties")).and_then(|p| p.get("units")).unwrap();
        assert_eq!(units.s("description"), "c or f", "{v:?}");
        assert!(v.get("schema").and_then(|s| s.get("properties")).and_then(|p| p.get("state")).is_none(), "state is not shown to the model: {v:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A workflow that stops at a human question: Start -> "Approve?" (answer key `approval`) -> End.
    fn human_graph() -> crate::model::Graph {
        use crate::model::Kind;
        let mut g = crate::model::Graph::default();
        let start = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
        let ask = g.add_node(Kind::Human, egui::pos2(0.0, 100.0));
        let end = g.add_node(Kind::End, egui::pos2(0.0, 200.0));
        {
            let n = g.node_mut(ask).unwrap();
            n.ident = "approve".into();
            n.cfg.question = "Ship it?".into();
            n.cfg.answer_key = "approval".into();
        }
        assert!(g.connect(start, 0, ask, 0) && g.connect(ask, 0, end, 0));
        g.state_fields = vec![("input".into(), "str".into())];
        assert!(g.issues().is_empty(), "{:?}", g.issues());
        g
    }

    fn has_sqlite_saver(py: &str) -> bool {
        Command::new(py).arg("-c").arg("import langgraph.checkpoint.sqlite").output().is_ok_and(|o| o.status.success())
    }

    /// CHECKPOINT_URL picks the checkpointer of the generated module and the runtime (one helper text): unset = in memory
    /// when the graph needs one, else none; `memory`; SQLite; Postgres; anything else is an error that never repeats the
    /// value (it may hold a password). A missing saver package says what to install.
    #[test]
    fn the_checkpointer_comes_from_checkpoint_url() {
        let Some(py) = python() else { return };
        let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
import graphelier_run as r
def kind(url, needed):
    if url is None:
        os.environ.pop("CHECKPOINT_URL", None)
    else:
        os.environ["CHECKPOINT_URL"] = url
    try:
        cp = r._checkpointer(needed)
        return type(cp).__name__
    except (ValueError, ImportError) as e:
        return f"{type(e).__name__}: {e}"
out = {
    "unset_needed": kind(None, True), "unset_not": kind(None, False), "memory": kind("memory", False),
    "bad": kind("redis://user:s3cret@host:6379/0", True), "sqlite": kind(sys.argv[2] + "/cp.db", True),
    "durable_memory": (os.environ.update(CHECKPOINT_URL="memory"), r.durable_checkpoints())[1],
    "durable_sqlite": (os.environ.update(CHECKPOINT_URL="sqlite:x.db"), r.durable_checkpoints())[1],
}
print(json.dumps(out))
"##;
        let dir = crate::safefs::test_dir().join("checkpointer");
        std::fs::create_dir_all(&dir).unwrap();
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&tools).arg(&dir).env_remove("CHECKPOINT_URL").stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        assert_eq!(v.s("unset_needed"), "InMemorySaver");
        assert_eq!(v.s("unset_not"), "NoneType", "no checkpointer unless the graph needs one or one is asked for");
        assert_eq!(v.s("memory"), "InMemorySaver");
        assert!(v.s("bad").starts_with("ValueError: CHECKPOINT_URL must be") && v.s("bad").contains("redis://..."), "{}", v.s("bad"));
        assert!(!v.s("bad").contains("s3cret"), "the value is never repeated: {}", v.s("bad"));
        let sqlite = v.s("sqlite");
        if has_sqlite_saver(&py) {
            assert_eq!(sqlite, "SqliteSaver");
        } else {
            assert!(sqlite.contains("pip install langgraph-checkpoint-sqlite"), "{sqlite}");
        }
        assert_eq!(v.get("durable_memory").and_then(Value::bool), Some(false));
        assert_eq!(v.get("durable_sqlite").and_then(Value::bool), Some(true));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// With a durable CHECKPOINT_URL a run that stops at a human question (exit code 3) is saved, and another process
    /// finishes it: `graphelier_run.py run --thread-id ID --resume --human file:answers.json`, and the generated module the
    /// same way with `Command(resume=..)` on the same thread. Without a durable store, --resume is refused.
    #[test]
    fn a_run_stopped_for_human_input_is_resumed_by_another_process() {
        let Some(py) = python() else { return };
        let g = human_graph();
        let dir = crate::safefs::test_dir().join("resume-cp");
        let _ = std::fs::remove_dir_all(&dir);
        let rt = dir.join("project");
        for (path, text) in crate::projectdir::to_files(&g, "Approve", "").unwrap() {
            let p = rt.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        std::fs::write(dir.join("approve_mod.py"), crate::export::langgraph_python(&g, "Approve")).unwrap();
        std::fs::write(dir.join("answers.json"), r#"{"approve": "yes"}"#).unwrap();
        let runtime = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools/graphelier_run.py");
        let workflow = rt.join(crate::projectdir::MANIFEST);
        let run = |extra: &[&str], url: Option<&str>| {
            let mut c = Command::new(&py);
            c.arg(&runtime).arg("run").arg(&workflow).arg("--mock").args(extra).current_dir(&dir).stdin(Stdio::null()).env_remove("CHECKPOINT_URL");
            if let Some(u) = url {
                c.env("CHECKPOINT_URL", u);
            }
            let o = c.output().unwrap();
            (o.status.code(), String::from_utf8_lossy(&o.stdout).to_string(), String::from_utf8_lossy(&o.stderr).to_string())
        };

        // no durable store: --resume is refused with the reason
        let (code, _, err) = run(&["--resume", "--thread-id", "t1"], None);
        assert_eq!(code, Some(2), "{err}");
        assert!(err.contains("--resume needs a durable CHECKPOINT_URL"), "{err}");

        // SQLite when its package is installed; a real Postgres server too when GRAPHLR_TEST_POSTGRES_URL names one
        let mut urls = vec![];
        if has_sqlite_saver(&py) {
            urls.push(format!("sqlite:{}", dir.join("cp.db").display()));
        } else {
            eprintln!("skipped SQLite resume: langgraph-checkpoint-sqlite is not installed");
        }
        urls.extend(std::env::var("GRAPHLR_TEST_POSTGRES_URL").ok().filter(|u| !u.is_empty()));
        for url in urls {
            // 1. the run stops at the question, says its thread id and how to resume
            let (code, _, err) = run(&[], Some(&url));
            assert_eq!(code, Some(3), "{err}");
            let thread = err.lines().find_map(|l| l.split("thread id: ").nth(1)).map(str::trim).unwrap_or_default().to_string();
            assert_eq!(thread.len(), 32, "a new id per run: {err}");
            assert!(err.contains(&format!("--thread-id {thread} --resume")), "{err}");
            // 2. another process answers and finishes it
            let answers = format!("file:{}", dir.join("answers.json").display());
            let (code, out, err) = run(&["--thread-id", &thread, "--resume", "--human", &answers], Some(&url));
            assert_eq!(code, Some(0), "{err}");
            let state = json::parse(out.trim()).unwrap();
            assert_eq!(state.s("approval"), "yes", "{out}");
            // 3. a finished thread has nothing to resume; an unknown one has no checkpoint
            let (code, _, err) = run(&["--thread-id", &thread, "--resume", "--human", &answers], Some(&url));
            assert!(code == Some(2) && err.contains("already finished"), "{err}");
            let (code, _, err) = run(&["--thread-id", "nope", "--resume"], Some(&url));
            assert!(code == Some(2) && err.contains("no saved checkpoint"), "{err}");

            // the generated module: stop in one process, resume in another, on the same thread
            let module = r##"
import json, sys
sys.path.insert(0, sys.argv[1])
import approve_mod as m
from langgraph.types import Command
config = {"configurable": {"thread_id": sys.argv[3]}}
if sys.argv[2] == "start":
    out = m.app.invoke({"input": "x"}, config)
    print(json.dumps({"stopped": "__interrupt__" in out}))
else:
    out = m.app.invoke(Command(resume="ok"), config)
    print(json.dumps({"approval": out.get("approval")}))
"##;
            for (step, want) in [("start", r#"{"stopped": true}"#), ("resume", r#"{"approval": "ok"}"#)] {
                let o = Command::new(&py).arg("-c").arg(module).arg(&dir).arg(step).arg(format!("gen-{}", std::process::id())).env("CHECKPOINT_URL", &url).stdin(Stdio::null()).output().unwrap();
                assert!(o.status.success(), "{step}: {}", String::from_utf8_lossy(&o.stderr));
                assert_eq!(String::from_utf8_lossy(&o.stdout).trim(), want, "{step}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An LLM router reads its model's reply the same way in the generated module and the runtime: the whole reply or
    /// its first line, else exactly one route named as a whole word; anything else takes the last route with a note on
    /// stderr (it used to take the first route whose name appeared anywhere, silently). Its temperature is the node's,
    /// else LLM_ROUTER_TEMPERATURE, else none (it used to be a fixed 0).
    #[test]
    fn an_llm_router_reads_the_reply_strictly_and_takes_its_temperature_from_the_node_or_environment() {
        use crate::model::{Kind, Rule};
        let Some(py) = python() else { return };
        if !Command::new(&py).arg("-c").arg("import langgraph, langchain.chat_models").output().is_ok_and(|o| o.status.success()) {
            return;
        }
        let build = |temperature: Option<f32>| {
            let mut g = crate::model::Graph::default();
            let start = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
            let pick = g.add_node(Kind::Conditional, egui::pos2(0.0, 100.0));
            let end = g.add_node(Kind::End, egui::pos2(0.0, 300.0));
            let routes = [("billing", Some("invoices")), ("pass", Some("it passed")), ("pass_needs_seam", Some("passed, needs a seam")), ("other", None)];
            {
                let n = g.node_mut(pick).unwrap();
                n.ident = "pick".into();
                n.cfg.llm_router = true;
                n.cfg.temperature = temperature;
                n.rules = routes.iter().map(|(name, d)| Rule { name: (*name).into(), expr: d.map(str::to_string) }).collect();
            }
            assert!(g.connect(start, 0, pick, 0));
            for (i, (name, _)) in routes.iter().enumerate() {
                let u = g.add_node(Kind::UpdateState, egui::pos2(i as f32 * 200.0, 200.0));
                let n = g.node_mut(u).unwrap();
                n.ident = format!("to_{name}");
                n.cfg.updates = vec![("picked".into(), format!("\"{name}\""))];
                assert!(g.connect(pick, i, u, 0));
                assert!(g.connect(u, 0, end, 0));
            }
            assert!(g.issues().is_empty(), "{:?}", g.issues());
            g
        };
        let dir = crate::safefs::test_dir().join("llm-router");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (module, temperature) in [("router_env", None), ("router_own", Some(0.1))] {
            let g = build(temperature);
            std::fs::write(dir.join(format!("{module}.py")), crate::export::langgraph_python(&g, "Router")).unwrap();
            for (path, text) in crate::projectdir::to_files(&g, "Router", "").unwrap() {
                let p = dir.join(format!("{module}_rt")).join(path);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            }
        }
        let script = r##"
import contextlib, importlib, io, json, os, sys, types
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
import graphelier_run

class Fake:
    reply = ""
    def invoke(self, prompt):
        return types.SimpleNamespace(content=Fake.reply)

def gen(module):
    m = importlib.import_module(module)
    seen = []
    m.init_chat_model = lambda *a, **k: seen.append(k) or Fake()
    def run():
        m._pick_llm.cache_clear()
        return m.app.invoke({"input": "x"})["picked"], seen[-1].get("temperature")
    return run

def rt(module):
    d = graphelier_run.load_definition(os.path.join(sys.argv[1], module + "_rt"))
    seen = []
    graphelier_run.new_chat_model = lambda spec, temperature=None, reasoning="", own=None: seen.append(temperature) or Fake()
    def run():
        return graphelier_run.build_app(d, ignore_breakpoints=True).invoke({"input": "x"})["picked"], seen[-1]
    return run

def routed(run, reply):
    Fake.reply = reply
    err = io.StringIO()
    with contextlib.redirect_stderr(err):
        picked, _ = run()
    return [picked, err.getvalue().strip()]

replies = ["billing", "**Billing**.", "pass_needs_seam", "Pass\nit looks fine", "I would pick billing here",
           "fail, not a pass and not billing", "no idea"]
out = {}
for who, make in (("gen", gen), ("rt", rt)):
    run = make("router_env")
    out[who] = [routed(run, r) for r in replies]
    Fake.reply = "billing"
    os.environ.pop("LLM_ROUTER_TEMPERATURE", None)
    out[who + "_unset"] = run()[1]
    os.environ["LLM_ROUTER_TEMPERATURE"] = " 0.4 "
    out[who + "_env"] = run()[1]
    out[who + "_own"] = make("router_own")()[1]
    os.environ["LLM_ROUTER_TEMPERATURE"] = "warm"
    try:
        run()
        out[who + "_bad"] = "no error"
    except ValueError as e:
        out[who + "_bad"] = str(e)
    os.environ.pop("LLM_ROUTER_TEMPERATURE", None)
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).env_remove("LLM_ROUTER_TEMPERATURE").stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        let want = ["billing", "billing", "pass_needs_seam", "pass", "billing", "other", "other"];
        for who in ["gen", "rt"] {
            let rows = v.get(who).map_or(&[][..], Value::arr);
            let picked: Vec<&str> = rows.iter().map(|r| r.arr()[0].str().unwrap_or("")).collect();
            assert_eq!(picked, want, "{who}");
            let notes: Vec<&str> = rows.iter().map(|r| r.arr()[1].str().unwrap_or("")).collect();
            assert!(notes[..5].iter().all(|n| n.is_empty()), "{who}: a clear reply leaves no note: {notes:?}");
            assert!(notes[5].contains("names several routes (billing, pass)") && notes[5].contains("taking the last route 'other'"), "{who}: {}", notes[5]);
            assert!(notes[6].contains("pick: the model's reply 'no idea' names no route"), "{who}: {}", notes[6]);
            assert!(v.get(&format!("{who}_unset")).is_some_and(|x| x.num().is_none()), "{who}: no fixed temperature: {v:?}");
            assert_eq!(v.get(&format!("{who}_env")).and_then(Value::num), Some(0.4), "{who}");
            assert!(v.get(&format!("{who}_own")).and_then(Value::num).is_some_and(|t| (t - 0.1).abs() < 1e-6), "{who}: the node's value wins: {v:?}");
            assert!(v.s(&format!("{who}_bad")).contains("LLM_ROUTER_TEMPERATURE must be a number"), "{who}: {}", v.s(&format!("{who}_bad")));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// With "continue its own conversation", a second visit sends the model the first visit's prompt, tool calls and
    /// results before the new prompt (generated module and runtime alike); without it, each visit starts fresh.
    #[test]
    fn an_agent_that_resumes_gets_its_own_earlier_conversation_on_the_next_visit() {
        let Some(py) = python() else { return };
        if !Command::new(&py).arg("-c").arg("import langchain.agents, langgraph").output().is_ok_and(|o| o.status.success()) {
            return;
        }
        let mut g = crate::project::from_json(include_str!("../fixtures/bash_tool.relay.json")).unwrap().graph;
        let id = g.nodes.iter().find(|n| n.ident == "shell_helper").unwrap().id;
        g.node_mut(id).unwrap().cfg.resume = true;
        assert!(g.all_state_fields().iter().any(|(k, t)| k == "shell_helper_conversation" && t == "list"));
        let dir = crate::safefs::test_dir().join("resume");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("resume_mod.py"), crate::export::langgraph_python(&g, "Resume")).unwrap();
        let def = crate::projectdir::to_files(&g, "Resume", "").unwrap();
        let rt = dir.join("resume_rt");
        for (path, text) in &def {
            let p = rt.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        let script = r##"
import json, sys
sys.path.insert(0, sys.argv[1])
sys.path.insert(0, sys.argv[2])
from langchain_core.language_models.fake_chat_models import GenericFakeChatModel
from langchain_core.messages import AIMessage

def visits(node, patch):
    seen = []
    class Fake(GenericFakeChatModel):
        def bind_tools(self, tools, **kw):
            return self
        def _generate(self, messages, *a, **k):
            seen.append([f"{x.type}:{x.content}"[:40] for x in messages if x.type != "system"])
            return super()._generate(messages, *a, **k)
    calls = iter([AIMessage(content="", tool_calls=[{"name": "bash", "args": {"command": "echo first"}, "id": "c1"}]),
                  AIMessage(content="one"), AIMessage(content="two")])
    patch(lambda *a, **k: Fake(messages=calls))
    state = {"input": "go"}
    state.update(node(state))
    state["input"] = "again"
    state.update(node(state))
    return seen[-1]

import resume_mod as m
def gen_patch(f):
    m.init_chat_model = f
out = {"gen": visits(m.shell_helper, gen_patch)}
import graphelier_run
d = graphelier_run.load_definition(sys.argv[3])
def rt_patch(f):
    graphelier_run.new_chat_model = lambda *a, **k: f()
app = graphelier_run.build_app(d, ignore_breakpoints=True)
node = app.builder.nodes["shell_helper"].runnable
out["rt"] = visits(lambda s: node.invoke(s), rt_patch)
print(json.dumps(out))
"##;
        let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tools");
        let run = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&tools).arg(&rt).stdin(Stdio::null()).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let v = json::parse(String::from_utf8_lossy(&run.stdout).trim()).unwrap();
        for who in ["gen", "rt"] {
            let last: Vec<String> = v.get(who).map_or(&[][..], Value::arr).iter().filter_map(|x| x.str().map(str::to_string)).collect();
            assert!(last.first().is_some_and(|t| t.starts_with("human:") && t.contains("go")), "{who}: starts with the first visit's prompt: {last:?}");
            assert!(last.iter().any(|t| t.starts_with("tool:") && t.contains("first")), "{who}: keeps its tool result: {last:?}");
            assert!(last.iter().any(|t| t == "ai:one"), "{who}: keeps its answer: {last:?}");
            assert!(last.last().is_some_and(|t| t.starts_with("human:") && t.contains("again")), "{who}: ends with the new prompt: {last:?}");
        }
    }

    /// A downstream agent receives the upstream output as a labelled section; empty values are left out.
    #[test]
    fn context_keys_reach_the_model_and_empty_ones_do_not() {
        let Some(py) = python() else { return };
        let mut g = crate::project::from_json(include_str!("../fixtures/bash_tool.relay.json")).unwrap().graph;
        let id = g.nodes.iter().find(|n| n.ident == "shell_helper").unwrap().id;
        let cfg = &mut g.node_mut(id).unwrap().cfg;
        cfg.context_keys = vec!["preflight_report".into(), "review_report".into()];
        let dir = crate::safefs::test_dir().join("context");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("ctx.py"), crate::export::langgraph_python(&g, "Context")).unwrap();
        let script = r##"
import json, sys
sys.path.insert(0, sys.argv[1])
import ctx as m
from langchain_core.language_models.fake_chat_models import GenericFakeChatModel
from langchain_core.messages import AIMessage

seen = []
class Fake(GenericFakeChatModel):
    def bind_tools(self, tools, **kw):
        return self
    def _generate(self, messages, *a, **k):
        seen.append([str(x.content) for x in messages if x.type == "human"])
        return super()._generate(messages, *a, **k)

m.init_chat_model = lambda *a, **k: Fake(messages=iter([AIMessage(content="ok")]))
m.shell_helper({"input": "go", "preflight_report": "FILES: a.rs", "review_report": ""})
print(json.dumps({"human": seen[0][-1]}))
"##;
        let out = Command::new(&py).arg("-c").arg(script).arg(&dir).stdin(Stdio::null()).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let human = json::parse(String::from_utf8_lossy(&out.stdout).trim()).unwrap().s("human");
        assert!(human.contains("## Preflight report\nFILES: a.rs"), "{human}");
        assert!(!human.contains("Review report"), "empty values are not sent: {human}");
    }

    #[test]
    fn a_missing_python_is_a_readable_error() {
        let e = Handle::spawn("/definitely/not/python", Path::new("x.py"), "{}", 25, true, &[]).err().unwrap();
        assert!(e.contains("couldn't start"), "{e}");
    }

    /// The Responses API wrapper only touches OpenAI models and never overrides what the code set. Needs no langchain.
    #[test]
    fn the_responses_api_wrapper_marks_openai_models_only() {
        let script = script_path().unwrap();
        let code = r#"
import importlib.util, sys, json
spec = importlib.util.spec_from_file_location("rr", sys.argv[1]); rr = importlib.util.module_from_spec(spec); spec.loader.exec_module(rr)
seen = []
def real(model=None, *a, **k):
    seen.append((model, k)); return object()
w = rr.responses_wrapper(real)
w("openai:gpt-4o"); w("gpt-4o-mini"); w("o3"); w("azure_openai:my-deploy"); w("x", model_provider="openai")
w("anthropic:claude-sonnet-5-5"); w("claude-sonnet-5-5"); w("google_genai:gemini"); w("x", model_provider="anthropic")
w("openai:gpt-4o", use_responses_api=False, temperature=0)
print(json.dumps([[m, k.get("use_responses_api")] for m, k in seen]), file=rr._out)  # the runner keeps stdout for events
print(json.dumps(seen[-1][1]), file=rr._out)
"#;
        let out = Command::new("python3").arg("-I").arg("-c").arg(code).arg(&script).output();
        let Ok(out) = out else { return };
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        let mut lines = text.lines();
        let v = json::parse(lines.next().unwrap()).unwrap();
        let flags: Vec<(String, Option<bool>)> = v.arr().iter().map(|p| {
            let p = p.arr();
            (p[0].str().unwrap().to_string(), p[1].bool())
        }).collect();
        let on: Vec<&str> = flags.iter().filter(|f| f.1 == Some(true)).map(|f| f.0.as_str()).collect();
        assert_eq!(on, ["openai:gpt-4o", "gpt-4o-mini", "o3", "azure_openai:my-deploy", "x"], "{flags:?}");
        assert_eq!(flags[9].1, Some(false), "an explicit choice in the code wins");
        assert!(lines.next().unwrap().contains("\"temperature\": 0"));
    }

    /// Read events until one of `kind`, keeping them all in `log`.
    fn until(h: &mut Handle, kind: &str, log: &mut Vec<Value>) -> Value {
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(60) {
            for m in h.poll() {
                if let Msg::Event(v) = m {
                    log.push(v.clone());
                    if v.s("event") == kind {
                        return v;
                    }
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("no `{kind}` event within a minute: {:?}", log.iter().map(|e| e.s("event")).collect::<Vec<_>>());
    }

    fn ctl(pairs: Vec<(&str, Value)>) -> Value {
        json::obj(pairs)
    }

    const SLOW_MODULE: &str = r#"
import os, time
from typing import TypedDict
from langgraph.graph import StateGraph, START, END
class S(TypedDict, total=False):
    n: int
    trail: list
HERE = os.path.dirname(os.path.abspath(__file__))
def mk(name):
    def f(s):
        time.sleep(0.3)
        if name == "c" and not os.path.exists(os.path.join(HERE, "fixed")):
            raise RuntimeError("c is broken")
        return {"n": s.get("n", 0) + 1, "trail": (s.get("trail") or []) + [name]}
    f.__name__ = name
    return f
g = StateGraph(S)
for n in "abc":
    g.add_node(n, mk(n))
g.add_edge(START, "a"); g.add_edge("a", "b"); g.add_edge("b", "c"); g.add_edge("c", END)
app = g.compile()
"#;

    fn slow_module(name: &str) -> (PathBuf, PathBuf) {
        let dir = crate::history::tests::temp(name);
        let module = dir.join("slow.py");
        std::fs::write(&module, SLOW_MODULE).unwrap();
        (dir, module)
    }

    #[test]
    fn a_running_workflow_pauses_at_its_next_step_steps_and_goes_on() {
        let Some(py) = python() else { return };
        let (_dir, module) = slow_module("pause");
        let mut h = Handle::spawn_with(&py, &module, "{\"n\": 0}", 25, true, &[], &["--serve"]).unwrap();
        let mut log = vec![];
        let start = until(&mut h, "start", &mut log);
        assert!(start.b("controls"), "the runner offers pause and retry: {start:?}");
        h.control(&ctl(vec![("cmd", json::string("pause"))]));
        let paused = until(&mut h, "paused", &mut log);
        let first: Vec<String> = paused.get("next").unwrap().arr().iter().filter_map(|v| v.str().map(str::to_string)).collect();
        assert!(first == ["a"] || first == ["b"], "held before a step: {first:?}");
        // Step: one node runs, then it holds again.
        h.control(&ctl(vec![("cmd", json::string("resume")), ("step", Value::Bool(true))]));
        let again = until(&mut h, "paused", &mut log);
        assert_ne!(again.get("next"), paused.get("next"), "it moved on by one step");
        assert!(log.iter().any(|e| e.s("event") == "update"), "a node ran in between");
        h.control(&ctl(vec![("cmd", json::string("resume")), ("step", Value::Bool(false))]));
        let end = until(&mut h, "error", &mut log); // c is broken
        assert!(end.s("message").contains("c is broken"), "{end:?}");
    }

    #[test]
    fn a_failed_run_can_be_retried_from_the_step_that_failed_after_fixing_the_workflow() {
        let Some(py) = python() else { return };
        let (dir, module) = slow_module("retry");
        let mut h = Handle::spawn_with(&py, &module, "{\"n\": 0}", 25, true, &[], &["--serve"]).unwrap();
        let mut log = vec![];
        until(&mut h, "error", &mut log);
        let cp = log.iter().rev().find(|e| e.s("event") == "checkpoint" && e.get("next").is_some_and(|n| n.arr().iter().any(|v| v.str() == Some("c")))).map(|e| e.s("id")).expect("a checkpoint before c");
        assert!(!cp.is_empty());
        std::fs::write(dir.join("fixed"), "1").unwrap();
        log.clear();
        let env = json::obj(vec![("GRAPHLR_TEST_VAR", json::string("1"))]);
        h.control(&ctl(vec![("cmd", json::string("retry")), ("checkpoint", json::string(&cp)), ("step", Value::Bool(false)), ("env", env)]));
        let done = until(&mut h, "done", &mut log);
        let trail: Vec<String> = done.get("state").and_then(|s| s.get("trail")).unwrap().arr().iter().filter_map(|v| v.str().map(str::to_string)).collect();
        assert_eq!(trail, ["a", "b", "c"], "a and b were not run again, c ran again");
        let updates: Vec<String> = log.iter().filter(|e| e.s("event") == "update").map(|e| e.s("node")).collect();
        assert_eq!(updates, ["c"]);
        assert!(log.iter().any(|e| e.s("event") == "restart"), "the retry announces where it starts");
        assert!(h.alive(), "the process stays for the next retry");
        // An unknown step is an error, not a crash.
        h.control(&ctl(vec![("cmd", json::string("retry")), ("checkpoint", json::string("nope"))]));
        let e = until(&mut h, "error", &mut log);
        assert!(e.s("message").contains("not known"), "{e:?}");
        assert!(h.alive());
    }

    /// The runner kept naming the retried checkpoint, so every reply went back to it: the steps after it ran again and the
    /// same question came back, without end.
    #[test]
    fn a_retried_run_goes_on_from_a_reply_and_from_a_breakpoint() {
        let Some(py) = python() else { return };
        let dir = crate::safefs::test_dir().join("graphelier_runner_retry_reply");
        std::fs::create_dir_all(&dir).unwrap();
        let module = dir.join("m.py");
        let code = r#"
import operator
from typing import Annotated, TypedDict

from langgraph.checkpoint.memory import InMemorySaver
from langgraph.graph import END, START, StateGraph
from langgraph.types import interrupt


class State(TypedDict):
    trail: Annotated[list, operator.add]


g = StateGraph(State)
g.add_node("write", lambda s: {"trail": ["write"]})
g.add_node("ask", lambda s: {"trail": ["ask " + interrupt("publish?")]})
g.add_node("sign", lambda s: {"trail": ["sign " + interrupt("name?")]})
g.add_node("finish", lambda s: {"trail": ["finish"]})
g.add_edge(START, "write")
g.add_edge("write", "ask")
g.add_edge("ask", "sign")
g.add_edge("sign", "finish")
g.add_edge("finish", END)
app = g.compile(checkpointer=InMemorySaver(), interrupt_before=["finish"])
"#;
        std::fs::write(&module, code).unwrap();
        let mut h = Handle::spawn_with(&py, &module, "{\"trail\": []}", 25, true, &[], &["--serve"]).unwrap();
        // answers both questions, passes the breakpoint and returns the final trail with the nodes that ran
        let finish = |h: &mut Handle, ask: &str, sign: &str, log: &mut Vec<Value>| {
            for (question, reply) in [("publish?", ask), ("name?", sign), ("", "")] {
                let asked = until(h, "interrupt", log); // LangGraph announces the breakpoint as an interrupt without a question
                let text: Vec<&str> = asked.get("value").unwrap().arr().iter().filter_map(|v| v.str()).collect();
                assert_eq!(text.concat(), question);
                h.reply(reply);
            }
            let done = until(h, "done", log);
            let trail: Vec<String> = done.get("state").and_then(|s| s.get("trail")).unwrap().arr().iter().filter_map(|v| v.str().map(str::to_string)).collect();
            let ran: Vec<String> = log.iter().filter(|e| e.s("event") == "update").map(|e| e.s("node")).collect();
            (trail, ran)
        };
        let mut log = vec![];
        let (trail, _) = finish(&mut h, "no", "ann", &mut log);
        assert_eq!(trail, ["write", "ask no", "sign ann", "finish"]);

        let cp = log.iter().find(|e| e.s("event") == "checkpoint" && e.get("next").is_some_and(|n| n.arr().iter().any(|v| v.str() == Some("write")))).map(|e| e.s("id")).expect("a checkpoint before write");
        log.clear();
        h.control(&ctl(vec![("cmd", json::string("retry")), ("checkpoint", json::string(&cp)), ("step", Value::Bool(false))]));
        let (trail, ran) = finish(&mut h, "yes", "bob", &mut log);
        assert_eq!(trail, ["write", "ask yes", "sign bob", "finish"], "the new answers count");
        assert_eq!(ran, ["write", "ask", "sign", "finish"], "every step ran once");
    }

    #[test]
    fn a_reply_cannot_pose_as_a_control_command() {
        let line = "x\u{1e}y";
        assert!(!line.replace(['\r', '\n', CTL], " ").contains(CTL));
    }
}
