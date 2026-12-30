//! "List tools" for an MCP server in State & tools: a short Python process connects to the server, as a run would
//! (`graphelier_run._mcp_tools`), and reports the names it offers. Only on a click: it starts the command the workflow names.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use crate::app::App;
use crate::json;
use crate::mcp::McpServer;
use crate::scrub::Scrubber;

/// Reads the server (a Python literal, `McpServer::py`) and prints `[[name, description], ..]` as the last line.
const SCRIPT: &str = r#"
import ast, json, sys
sys.path.insert(0, sys.argv[1])
import graphelier_run
tools = graphelier_run._mcp_tools(sys.argv[2], ast.literal_eval(sys.argv[3]))
print(json.dumps([[t.name, (t.description or "").strip().split("\n")[0]] for t in tools]))
"#;

const DEFAULT_TIMEOUT_SECONDS: f64 = 60.0;
const MAX_STDOUT_BYTES: usize = 1_000_000;
const MAX_STDERR_BYTES: usize = 64_000;

/// `(name, first line of its description)` of each tool, or why they could not be listed.
pub type Tools = Result<Vec<(String, String)>, String>;

pub struct Listing {
    /// The server it was asked about (without its tool filter), so an edited server does not show another's tools.
    pub key: String,
    name: String,
    pub result: Option<Tools>,
    child: Child,
    rx: Receiver<(String, String, bool)>,
    scrub: Scrubber,
    deadline: Instant,
    timeout_seconds: f64,
}

impl Drop for Listing {
    fn drop(&mut self) {
        if self.result.is_none() {
            let _ = self.child.kill(); // the server it started ends when its input closes
            let _ = self.child.wait();
        }
    }
}

/// What identifies a server apart from which of its tools are kept.
pub fn key(server: &McpServer) -> String {
    let all = McpServer { tools: vec![], resources: false, prompts: false, keep_session: false, ..server.clone() };
    format!("{} {}", all.name, all.py())
}

fn start(python: &str, server: &McpServer, env: &[(String, String)], scrub: Scrubber) -> Result<Listing, String> {
    start_script(python, SCRIPT, server, env, scrub)
}

/// [`start`] with the script given, so that a test can stand in a command that never answers.
fn start_script(python: &str, script: &str, server: &McpServer, env: &[(String, String)], scrub: Scrubber) -> Result<Listing, String> {
    let raw_timeout = env
        .iter()
        .find(|(name, value)| name == "GRAPHLR_MCP_TIMEOUT" && !value.trim().is_empty())
        .or_else(|| env.iter().find(|(name, value)| name == "RELAY_MCP_TIMEOUT" && !value.trim().is_empty()))
        .map(|(_, value)| value.clone())
        .or_else(|| std::env::var("GRAPHLR_MCP_TIMEOUT").ok().filter(|v| !v.trim().is_empty()))
        .or_else(|| std::env::var("RELAY_MCP_TIMEOUT").ok().filter(|v| !v.trim().is_empty()))
        .unwrap_or_else(|| DEFAULT_TIMEOUT_SECONDS.to_string());
    let seconds = raw_timeout.trim().parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0)
        .ok_or_else(|| format!("MCP server {}: GRAPHLR_MCP_TIMEOUT must be a number of seconds above 0, not {raw_timeout:?}", server.name))?;
    let timeout = Duration::try_from_secs_f64(seconds)
        .map_err(|_| format!("MCP server {}: GRAPHLR_MCP_TIMEOUT is too large", server.name))?;
    let deadline = Instant::now()
        .checked_add(timeout)
        .ok_or_else(|| format!("MCP server {}: GRAPHLR_MCP_TIMEOUT is too large", server.name))?;
    crate::runner::script_path()?; // the helper imports the runtime, which only a run would have written
    let dir = crate::runner::script_dir()?;
    let all = McpServer { tools: vec![], resources: false, prompts: false, keep_session: false, ..server.clone() };
    let mut child = Command::new(python)
        .args(["-c", script])
        .arg(&dir)
        .arg(&all.name)
        .arg(all.py())
        .current_dir(&dir)
        .envs(crate::brand::both(env))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("couldn't start `{python}`: {e}"))?;
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        // stderr on a thread of its own: a chatty server must not block on a full pipe
        let errors = std::thread::spawn(move || {
            if let Some(mut e) = err {
                return read_capped(&mut e, MAX_STDERR_BYTES);
            }
            (String::new(), false)
        });
        let output = out.map_or((String::new(), false), |mut o| read_capped(&mut o, MAX_STDOUT_BYTES));
        let (errors, err_limited) = errors.join().unwrap_or_default();
        let _ = tx.send((output.0, errors, output.1 || err_limited));
    });
    Ok(Listing { key: key(server), name: server.name.clone(), result: None, child, rx, scrub, deadline, timeout_seconds: seconds })
}

fn read_capped(input: &mut impl Read, limit: usize) -> (String, bool) {
    let mut bytes = Vec::with_capacity(limit.min(16_384));
    let _ = input.take((limit + 1) as u64).read_to_end(&mut bytes);
    let limited = bytes.len() > limit;
    bytes.truncate(limit);
    (String::from_utf8_lossy(&bytes).into_owned(), limited)
}

/// The tools in what the script printed, else the last line of its error output (both cleaned of secrets).
fn read(out: &str, err: &str, too_large: bool, scrub: &Scrubber) -> Tools {
    if too_large {
        return Err("MCP server returned too much output while listing its tools".into());
    }
    let listed = out.lines().last().and_then(|l| json::parse(l).ok());
    match listed {
        Some(v) => Ok(v
            .arr()
            .iter()
            .map(|t| {
                let at = |i: usize| scrub.clean(t.arr().get(i).and_then(json::Value::str).unwrap_or_default());
                (at(0), at(1))
            })
            .collect()),
        None => Err(scrub.clean(err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("the server's tools could not be listed"))),
    }
}

impl Listing {
    /// True once the answer is in.
    pub fn poll(&mut self) -> bool {
        if self.result.is_none() {
            if let Ok((out, err, too_large)) = self.rx.try_recv() {
                let _ = self.child.kill();
                let _ = self.child.wait();
                self.result = Some(read(&out, &err, too_large, &self.scrub));
            } else if Instant::now() >= self.deadline {
                let _ = self.child.kill();
                let _ = self.child.wait();
                self.result = Some(Err(format!("MCP server {} did not answer within {} seconds (GRAPHLR_MCP_TIMEOUT)", self.name, self.timeout_seconds)));
            }
        }
        self.result.is_some()
    }
}

impl App {
    /// Starts listing a server's tools with the environment a run of this tab would have.
    pub fn list_mcp_tools(&mut self, server: &McpServer, now: f64) {
        let env = self.effective_env();
        let secrets = crate::scrub::secret_values(&self.config.scrub_vars(), &self.graph.env).into_iter().chain(crate::scrub::environment_secrets());
        match start(&self.run_python().path, server, &env, Scrubber::new(secrets.collect())) {
            Ok(listing) => self.mcp_list = Some(listing),
            Err(e) => self.show_toast(e, now),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "List tools" works before anything was run: it writes the scripts it needs itself.
    #[test]
    fn a_server_is_listed_before_the_first_run() {
        let has = |m: &str| Command::new("python3").args(["-c", m]).output().is_ok_and(|o| o.status.success());
        if !has("import mcp, langchain_mcp_adapters") {
            return;
        }
        let server = McpServer {
            name: "echo".into(),
            command: "python3".into(),
            args: vec![format!("{}/fixtures/mcp/echo_server.py", env!("CARGO_MANIFEST_DIR"))],
            ..Default::default()
        };
        let mut listing = start("python3", &server, &[], Scrubber::default()).unwrap();
        let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while listing.result.is_none() && std::time::Instant::now() < end {
            listing.poll();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let names: Vec<String> = listing.result.take().expect("no answer").unwrap().into_iter().map(|t| t.0).collect();
        assert_eq!(names, ["shout", "whisper"]);
    }

    /// Lists with `script` run by the shell in place of Python, and waits for the answer.
    #[cfg(unix)]
    fn shell(script: &str, env: &[(&str, &str)]) -> Tools {
        let env: Vec<_> = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let mut listing = start_script("/bin/sh", script, &McpServer::new("slow"), &env, Scrubber::default()).unwrap();
        let end = Instant::now() + Duration::from_secs(20);
        while !listing.poll() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        listing.result.take().expect("no answer")
    }

    #[test]
    #[cfg(unix)]
    fn a_server_that_does_not_answer_is_stopped_at_the_time_limit() {
        // `exec`: the process that is stopped is the one that holds the pipes
        for name in ["GRAPHLR_MCP_TIMEOUT", "RELAY_MCP_TIMEOUT"] {
            let began = Instant::now();
            let message = shell("exec sleep 30", &[(name, "0.2")]).unwrap_err();
            assert_eq!(message, "MCP server slow did not answer within 0.2 seconds (GRAPHLR_MCP_TIMEOUT)");
            assert!(began.elapsed() < Duration::from_secs(10), "{:?}", began.elapsed());
        }
        let message = shell("exec head -c 2000000 /dev/zero", &[("GRAPHLR_MCP_TIMEOUT", "20")]).unwrap_err();
        assert_eq!(message, "MCP server returned too much output while listing its tools");
        assert_eq!(shell("echo '[[\"add\", \"Adds\"]]'", &[("GRAPHLR_MCP_TIMEOUT", "20")]), Ok(vec![("add".into(), "Adds".into())]));
    }

    #[test]
    fn a_time_limit_that_is_not_one_is_refused_before_anything_starts() {
        let refused = |raw: &str| {
            let env = [("GRAPHLR_MCP_TIMEOUT".to_string(), raw.to_string())];
            start_script("/no/such/python", "", &McpServer::new("slow"), &env, Scrubber::default()).err().unwrap()
        };
        for raw in ["0", "-1", "soon", "inf", "NaN"] {
            assert_eq!(refused(raw), format!("MCP server slow: GRAPHLR_MCP_TIMEOUT must be a number of seconds above 0, not {raw:?}"));
        }
        assert_eq!(refused("1e300"), "MCP server slow: GRAPHLR_MCP_TIMEOUT is too large");
    }

    #[test]
    fn the_listing_reads_the_last_line_and_hides_secrets() {
        let scrub = Scrubber::new(vec!["hunter2-hunter2".into()]);
        let out = "server says hello\n[[\"add\", \"Adds hunter2-hunter2\"]]\n";
        let tools = read(out, "", false, &scrub).unwrap();
        assert_eq!(tools[0].0, "add");
        assert!(!tools[0].1.contains("hunter2"), "{tools:?}");
        let failed = read("", "Traceback\nValueError: token hunter2-hunter2 refused\n\n", false, &scrub).unwrap_err();
        assert!(failed.starts_with("ValueError") && !failed.contains("hunter2"), "{failed}");
        let other = McpServer { tools: vec!["add".into()], ..McpServer::new("a") };
        assert_eq!(key(&McpServer::new("a")), key(&other));
    }
}
