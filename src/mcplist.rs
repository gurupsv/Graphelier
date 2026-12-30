//! "List tools" for an MCP server in State & tools: a short Python process connects to the server, as a run would
//! (`graphelier_run._mcp_tools`), and reports the names it offers. Only on a click: it starts the command the workflow names.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};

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

/// `(name, first line of its description)` of each tool, or why they could not be listed.
pub type Tools = Result<Vec<(String, String)>, String>;

pub struct Listing {
    /// The server it was asked about (without its tool filter), so an edited server does not show another's tools.
    pub key: String,
    pub result: Option<Tools>,
    child: Child,
    rx: Receiver<(String, String)>,
    scrub: Scrubber,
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
    crate::runner::script_path()?; // the helper imports the runtime, which only a run would have written
    let dir = crate::runner::script_dir()?;
    let all = McpServer { tools: vec![], resources: false, prompts: false, keep_session: false, ..server.clone() };
    let mut child = Command::new(python)
        .args(["-c", SCRIPT])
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
            let mut s = String::new();
            if let Some(mut e) = err {
                let _ = e.read_to_string(&mut s);
            }
            s
        });
        let mut s = String::new();
        if let Some(mut o) = out {
            let _ = o.read_to_string(&mut s);
        }
        let _ = tx.send((s, errors.join().unwrap_or_default()));
    });
    Ok(Listing { key: key(server), result: None, child, rx, scrub })
}

/// The tools in what the script printed, else the last line of its error output (both cleaned of secrets).
fn read(out: &str, err: &str, scrub: &Scrubber) -> Tools {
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
            if let Ok((out, err)) = self.rx.try_recv() {
                let _ = self.child.wait();
                self.result = Some(read(&out, &err, &self.scrub));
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

    #[test]
    fn the_listing_reads_the_last_line_and_hides_secrets() {
        let scrub = Scrubber::new(vec!["hunter2-hunter2".into()]);
        let out = "server says hello\n[[\"add\", \"Adds hunter2-hunter2\"]]\n";
        let tools = read(out, "", &scrub).unwrap();
        assert_eq!(tools[0].0, "add");
        assert!(!tools[0].1.contains("hunter2"), "{tools:?}");
        let failed = read("", "Traceback\nValueError: token hunter2-hunter2 refused\n\n", &scrub).unwrap_err();
        assert!(failed.starts_with("ValueError") && !failed.contains("hunter2"), "{failed}");
        let other = McpServer { tools: vec!["add".into()], ..McpServer::new("a") };
        assert_eq!(key(&McpServer::new("a")), key(&other));
    }
}
