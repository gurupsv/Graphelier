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
    killed: bool,
}

/// Lines on the runner's stdin that start with this character are control commands (see `tools/relay_runner.py`);
/// every other line is a reply. Replies never contain it.
const CTL: char = '\u{1e}';

/// Where the runner script is written (it is tiny; rewriting it keeps it in step with the app).
/// Environment variable the runner reads to ask OpenAI models for the Responses API.
pub const RESPONSES_API_VAR: &str = "RELAY_OPENAI_RESPONSES";

/// Where the two scripts of a run live: the runner (the GUI protocol) and the runtime next to it, which it imports.
pub fn script_dir() -> PathBuf {
    std::env::temp_dir().join("relay-runner")
}

fn write_script(dir: &Path, name: &str, text: &str) -> Result<PathBuf, String> {
    let path = dir.join(name);
    // Other runs (other tabs, other Relay windows) may be starting from this file: leave it alone when it is
    // current, and replace it in one step otherwise, so nobody reads half a script.
    if std::fs::read_to_string(&path).is_ok_and(|t| t == text) {
        return Ok(path);
    }
    let tmp = dir.join(format!("{name}.{}.{}.tmp", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos())));
    std::fs::write(&tmp, text).map_err(|e| format!("couldn't write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("couldn't write {}: {e}", path.display()))?;
    Ok(path)
}

/// Write `relay_run.py` (the runtime, which the runner imports for the tracer and the offline model, and which
/// builds the graph of a project) and `relay_runner.py`; returns the runner's path.
fn script_path() -> Result<PathBuf, String> {
    let dir = script_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("couldn't create {}: {e}", dir.display()))?;
    write_script(&dir, "relay_run.py", crate::runtime::RELAY_RUN_PY)?;
    write_script(&dir, "relay_runner.py", RUNNER_PY)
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
            .arg(input)
            .arg("--recursion-limit")
            .arg(recursion_limit.to_string())
            .current_dir(dir)
            .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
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
        Ok(Handle { child, stdin, rx, eofs: 0, exited: false, killed: false })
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
            let line = text.replace(['\r', '\n', CTL], " ");
            let _ = writeln!(s, "{line}");
            let _ = s.flush();
        }
    }

    /// Send a control command (`pause`, `resume`, `retry`): one JSON object.
    pub fn control(&mut self, command: &Value) {
        if let Some(s) = self.stdin.as_mut() {
            let _ = writeln!(s, "{CTL}{}", json::to_string(command));
            let _ = s.flush();
        }
    }

    /// The process is still there (it has not ended or been stopped).
    pub fn alive(&mut self) -> bool {
        !self.killed && !self.exited && matches!(self.child.try_wait(), Ok(None))
    }

    pub fn stop(&mut self) {
        self.killed = true;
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
        let dir = std::env::temp_dir().join(format!("relay-test-run-{}", std::process::id()));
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
    }

    #[test]
    fn reports_python_errors_as_events() {
        let Some(py) = python() else { return };
        let dir = std::env::temp_dir().join(format!("relay-test-run-{}", std::process::id()));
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
        let dir = std::env::temp_dir().join(format!("relay-test-run-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let module = dir.join("reads_env.py");
        std::fs::write(&module, "import os\nraise ValueError(os.environ['RELAY_TEST_VAR'])\n").unwrap();
        let env = vec![("RELAY_TEST_VAR".to_string(), "http://localhost:8000/v1".to_string())];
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
        let dir = std::env::temp_dir().join(format!("relay-test-langfuse-{name}-{}", std::process::id()));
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
        let (_, log) = run_with_fake_langfuse("off", &[("LANGFUSE_PUBLIC_KEY", "pk"), ("LANGFUSE_SECRET_KEY", "sk"), ("RELAY_LANGFUSE", "0")]);
        assert_eq!(log, "", "RELAY_LANGFUSE=0 switches tracing off");
    }

    /// Runs the generated `bash` tool with real LangChain: commands start in RELAY_PROJECT_DIR.
    #[test]
    fn the_bash_tool_runs_commands_in_the_project_directory() {
        let Some(py) = python() else { return };
        let g = crate::project::from_json(include_str!("../fixtures/bash_tool.relay.json")).unwrap().graph;
        let dir = std::env::temp_dir().join(format!("relay-test-bash-{}", std::process::id()));
        let project = dir.join("project");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("notes.txt"), "alpha\nbeta\ngamma\n").unwrap();
        std::fs::write(dir.join("bash_tool.py"), crate::export::langgraph_python(&g, "Bash tool")).unwrap();
        let script = r##"
import json, sys
sys.path.insert(0, sys.argv[1])
import bash_tool as m

def run(command, **kw):
    return m.bash.invoke({"command": command, **kw})

print(json.dumps({
    "cat": run("cat notes.txt"),
    "pipe": run("grep a notes.txt | sed 's/a/A/g' | awk '{print NR\":\"$0}'"),
    "echo": run("echo hi"),
    "cwd": run("pwd"),
    "fail": run("ls nothing-here"),
    "stdin": run("cat"),
    "slow": run("sleep 5", timeout=1),
    "big": run("yes | head -c 30000"),
    "py": run("python3 -c 'print(6*7)'"),
}))
"##;
        let out = Command::new(&py).arg("-c").arg(script).arg(&dir).env("RELAY_PROJECT_DIR", &project).stdin(Stdio::null()).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let v = json::parse(String::from_utf8_lossy(&out.stdout).trim()).unwrap();
        assert_eq!(v.s("cat"), "alpha\nbeta\ngamma\n\n[exit code 0]");
        assert_eq!(v.s("pipe"), "1:AlphA\n2:betA\n3:gAmmA\n\n[exit code 0]");
        assert_eq!(v.s("echo"), "hi\n\n[exit code 0]");
        assert!(v.s("cwd").ends_with(&format!("relay-test-bash-{}/project\n\n[exit code 0]", std::process::id())), "{}", v.s("cwd"));
        let fail = v.s("fail");
        assert!(fail.contains("[stderr]") && !fail.contains("[exit code 0]"), "{fail}");
        assert_eq!(v.s("stdin"), "(no output)\n[exit code 0]", "stdin is closed, so `cat` cannot steal the runner's input");
        assert!(v.s("slow").contains("did not finish within 1 seconds"), "{}", v.s("slow"));
        let big = v.s("big");
        assert!(big.contains("[truncated: 30000 characters in total]") && big.len() < 10100, "{}", big.len());
        assert_eq!(v.s("py"), "42\n\n[exit code 0]");
    }

    /// LLM_TIMEOUT and LLM_MAX_RETRIES reach every model the generated code creates (agents and LLM routers); unset adds nothing.
    #[test]
    fn model_timeout_and_retries_come_from_the_environment() {
        let Some(py) = python() else { return };
        if !Command::new(&py).arg("-c").arg("import langchain.chat_models, langgraph").output().is_ok_and(|o| o.status.success()) {
            return;
        }
        let g = crate::project::from_json(include_str!("../fixtures/bash_tool.relay.json")).unwrap().graph;
        let dir = std::env::temp_dir().join(format!("relay-test-llm-options-{}", std::process::id()));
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
        let dir = std::env::temp_dir().join(format!("relay-test-clear-{}", std::process::id()));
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
print(json.dumps({"answer": out["answer"], "last": seen[-1], "calls": len(seen)}))
"##;
        let out = Command::new(&py).arg("-c").arg(script).arg(&dir).stdin(Stdio::null()).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let v = json::parse(String::from_utf8_lossy(&out.stdout).trim()).unwrap();
        assert_eq!(v.s("answer"), "done");
        let last: Vec<String> = v.get("last").map_or(&[][..], Value::arr).iter().filter_map(|x| x.str().map(str::to_string)).collect();
        assert_eq!(last.len(), 5, "{last:?}");
        assert!(last[..3].iter().all(|t| t.contains("cleared to save context")), "{last:?}");
        assert!(last[3].contains("out3") && last[4].contains("out4"), "the latest two stay: {last:?}");
    }

    /// A downstream agent receives the upstream output as a labelled section; empty values are left out.
    #[test]
    fn context_keys_reach_the_model_and_empty_ones_do_not() {
        let Some(py) = python() else { return };
        let mut g = crate::project::from_json(include_str!("../fixtures/bash_tool.relay.json")).unwrap().graph;
        let id = g.nodes.iter().find(|n| n.ident == "shell_helper").unwrap().id;
        let cfg = &mut g.node_mut(id).unwrap().cfg;
        cfg.context_keys = vec!["preflight_report".into(), "review_report".into()];
        let dir = std::env::temp_dir().join(format!("relay-test-context-{}", std::process::id()));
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

    /// The generated `codegraph` tool asks a real CodeGraph index (skipped without the `codegraph` command).
    #[test]
    fn the_codegraph_tool_queries_the_index_in_the_project_directory() {
        let Some(py) = python() else { return };
        let have_cli = Command::new("codegraph").arg("--version").output().is_ok_and(|o| o.status.success());
        if !have_cli {
            return;
        }
        let g = crate::project::from_json(include_str!("../fixtures/codegraph_tool.relay.json")).unwrap().graph;
        let dir = std::env::temp_dir().join(format!("relay-test-codegraph-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (indexed, bare) = (dir.join("indexed"), dir.join("bare"));
        std::fs::create_dir_all(&indexed).unwrap();
        std::fs::create_dir_all(&bare).unwrap();
        std::fs::write(indexed.join("auth.py"), "class AuthService:\n    def login_user(self, name):\n        return self.create_session(name)\n\n    def create_session(self, name):\n        return {\"user\": name}\n").unwrap();
        let init = Command::new("codegraph").arg("init").arg(&indexed).output().unwrap();
        assert!(init.status.success(), "{}", String::from_utf8_lossy(&init.stderr));
        std::fs::write(dir.join("codegraph_tool.py"), crate::export::langgraph_python(&g, "CodeGraph tool")).unwrap();
        let script = r##"
import json, os, sys
sys.path.insert(0, sys.argv[1])
import codegraph_tool as m

def run(root, query, **kw):
    os.environ["RELAY_PROJECT_DIR"] = root
    return m.codegraph.invoke({"query": query, **kw})

print(json.dumps({
    "found": run(sys.argv[2], "how does login_user create a session"),
    "limited": run(sys.argv[2], "AuthService", max_files=1),
    "dashed": run(sys.argv[2], "--help"),
    "bare": run(sys.argv[3], "anything"),
}))
"##;
        let out = Command::new(&py).arg("-c").arg(script).arg(&dir).arg(&indexed).arg(&bare).stdin(Stdio::null()).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let v = json::parse(String::from_utf8_lossy(&out.stdout).trim()).unwrap();
        assert!(v.s("found").contains("create_session") && v.s("found").contains("auth.py"), "{}", v.s("found"));
        assert!(v.s("limited").contains("AuthService"), "{}", v.s("limited"));
        assert!(!v.s("dashed").starts_with("Usage:"), "a query that looks like an option is still a query: {}", v.s("dashed"));
        let bare = v.s("bare");
        assert!(bare.starts_with("error:") && bare.contains("codegraph init"), "{bare}");
        assert!(!bare_dir_has_index(&dir.join("bare")), "the tool never builds an index");
    }

    fn bare_dir_has_index(p: &Path) -> bool {
        p.join(".codegraph").exists()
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
        let env = json::obj(vec![("RELAY_TEST_VAR", json::string("1"))]);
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

    #[test]
    fn a_reply_cannot_pose_as_a_control_command() {
        let line = "x\u{1e}y";
        assert!(!line.replace(['\r', '\n', CTL], " ").contains(CTL));
    }
}
