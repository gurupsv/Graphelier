//! Langfuse as a source: Relay runs `tools/relay_obs_langfuse.py` (embedded, standard library only) with the tab's
//! Python and speaks the provider contract (`contract.rs`) with it. The keys and the address reach it through the
//! environment only; what comes back is scrubbed (`exec.rs`). Langfuse traces are matched to a workflow by the tag
//! `relay-workflow:<name>` that `relay_run.py` puts on every trace it makes.

use std::process::Command;

use super::contract;
use super::exec;
use super::report::RunReport;
use super::source::{Caps, Query, RunEntry, RunSource, SourceStatus};
use crate::json::{self, Value};
use crate::scrub::Scrubber;

pub const SCRIPT: &str = include_str!("../../tools/relay_obs_langfuse.py");
pub const VARS: [&str; 3] = ["LANGFUSE_PUBLIC_KEY", "LANGFUSE_SECRET_KEY", "LANGFUSE_HOST"];

pub struct LangfuseSource {
    pub python: String,
    /// The variables the script gets (the workflow's environment, the shell's for the three it needs).
    pub env: Vec<(String, String)>,
    pub scrub: Scrubber,
    pub workflow: String,
}

impl LangfuseSource {
    fn value(&self, name: &str) -> Option<&str> {
        self.env.iter().find(|(k, _)| k == name).map(|(_, v)| v.trim()).filter(|v| !v.is_empty())
    }

    fn call(&self, request: Value) -> Result<Value, String> {
        let mut cmd = Command::new(&self.python);
        cmd.args(["-I", "-c", SCRIPT]);
        for (k, v) in &self.env {
            cmd.env(k, v);
        }
        exec::call(cmd, &request, &self.scrub, exec::TIMEOUT)
    }
}

impl RunSource for LangfuseSource {
    fn id(&self) -> &'static str {
        "langfuse"
    }

    fn name(&self) -> String {
        "Langfuse".to_string()
    }

    fn status(&self) -> SourceStatus {
        let missing: Vec<&str> = VARS.into_iter().filter(|v| self.value(v).is_none()).collect();
        if missing.is_empty() {
            SourceStatus::Ready
        } else {
            SourceStatus::Needs(format!("Langfuse needs {} in this workflow's Environment (State & tools), or in the profile it runs with. LANGFUSE_HOST is the address, e.g. https://cloud.langfuse.com.", missing.join(", ")))
        }
    }

    fn caps(&self) -> Caps {
        Caps { range: true, workflow_filter: true }
    }

    fn list(&self, q: &Query) -> Result<Vec<RunEntry>, String> {
        if let SourceStatus::Needs(why) = self.status() {
            return Err(why);
        }
        let from = q.from_unix.map_or(Value::Null, |u| json::num(u as f64));
        let wf = q.workflow.as_deref().map_or(Value::Null, json::string);
        let v = self.call(json::obj(vec![("op", json::string("list")), ("from", from), ("workflow", wf), ("limit", json::num(50.0))]))?;
        Ok(contract::entries(&v))
    }

    fn load(&self, id: &str) -> Result<RunReport, String> {
        if let SourceStatus::Needs(why) = self.status() {
            return Err(why);
        }
        let v = self.call(json::obj(vec![("op", json::string("get")), ("id", json::string(id))]))?;
        contract::report(&v, id, self.id(), &self.workflow)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rundash::report::{PassResult, Status};
    use crate::rundash::steps::StepKind;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn python() -> Option<String> {
        ["python3", "python"].into_iter().find(|p| Command::new(p).arg("--version").output().is_ok_and(|o| o.status.success())).map(str::to_string)
    }

    const TRACE: &str = r#"{"id":"t1","name":"LangGraph","timestamp":"2026-12-21T12:00:00.000Z","latency":42.5,"input":{"task":"Fix the login"},"observations":[
      {"id":"r","type":"SPAN","name":"LangGraph","startTime":"2026-12-21T12:00:00.000Z","endTime":"2026-12-21T12:00:42.500Z","parentObservationId":null},
      {"id":"n1","type":"SPAN","name":"developer","startTime":"2026-12-21T12:00:01.000Z","endTime":"2026-12-21T12:00:20.000Z","parentObservationId":"r"},
      {"id":"g1","type":"GENERATION","name":"ChatAnthropic","model":"claude-x","startTime":"2026-12-21T12:00:02.000Z","endTime":"2026-12-21T12:00:05.000Z","parentObservationId":"n1","input":[{"role":"system","content":"Be careful sk-test-secret"},{"role":"user","content":"Go"}],"output":{"role":"assistant","content":"","tool_calls":[{"name":"grep"}]},"usageDetails":{"input":100,"output":20,"input_cache_read":600}},
      {"id":"t","type":"TOOL","name":"grep","startTime":"2026-12-21T12:00:06.000Z","endTime":"2026-12-21T12:00:07.000Z","parentObservationId":"n1","input":{"pattern":"login"},"output":{"role":"tool","content":"none\n[exit code 1]"}},
      {"id":"n2","type":"SPAN","name":"tester","startTime":"2026-12-21T12:00:21.000Z","endTime":"2026-12-21T12:00:40.000Z","parentObservationId":"r","level":"ERROR"}]}"#;

    /// A fake Langfuse: answers the list and the trace, and records the request line and the Basic auth header.
    fn fake_server() -> (String, std::thread::JoinHandle<Vec<String>>) {
        let l = TcpListener::bind("127.0.0.1:0").expect("bind");
        let host = format!("http://{}", l.local_addr().expect("addr"));
        let h = std::thread::spawn(move || {
            let mut seen = vec![];
            for _ in 0..2 {
                let (mut s, _) = l.accept().expect("accept");
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).expect("read");
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let line = req.lines().next().unwrap_or("").to_string();
                let auth = req.lines().find(|l| l.to_ascii_lowercase().starts_with("authorization:")).unwrap_or("").to_string();
                seen.push(format!("{line} | {auth}"));
                let body = if line.contains("/traces/t1") { TRACE.to_string() } else { r#"{"data":[{"id":"t1","timestamp":"2026-12-21T12:00:00.000Z","name":"LangGraph","latency":42.5}],"meta":{}}"#.to_string() };
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
            }
            seen
        });
        (host, h)
    }

    #[test]
    fn traces_are_listed_by_workflow_tag_and_read_into_a_report() {
        let Some(py) = python() else { return };
        let (host, server) = fake_server();
        let src = LangfuseSource {
            python: py,
            env: vec![("LANGFUSE_PUBLIC_KEY".into(), "pk-test".into()), ("LANGFUSE_SECRET_KEY".into(), "sk-test-secret".into()), ("LANGFUSE_HOST".into(), host)],
            scrub: Scrubber::new(vec!["sk-test-secret".into()]),
            workflow: "wf".into(),
        };
        assert_eq!(src.status(), SourceStatus::Ready);
        let list = src.list(&Query { from_unix: Some(1_797_850_000), workflow: Some("my wf".into()) }).expect("lists");
        assert_eq!((list.len(), list[0].id.as_str(), list[0].unix), (1, "t1", 1_797_854_400));
        let r = src.load("t1").expect("loads");
        assert_eq!((r.title.as_str(), r.status, r.passes.len(), r.tool_calls, r.model_calls), ("Fix the login", Status::Failed, 2, Some(1), Some(1)));
        assert_eq!((r.passes[0].agent.as_str(), r.passes[0].input, r.passes[0].cached, r.passes[1].result), ("developer", Some(700), Some(600), PassResult::Failed));
        assert_eq!(r.seconds, Some(42.5));
        assert!(r.link.as_deref().is_some_and(|l| l.ends_with("/trace/t1")));
        // the steps: the model call, the tool it asked for below it, and the node that failed with nothing inside
        let steps: Vec<_> = r.steps.iter().map(|s| (s.kind, s.pass, s.depth, s.title.as_str(), s.failed)).collect();
        assert_eq!(steps, [(StepKind::Model, Some(0), 0, "calls grep", false), (StepKind::Tool, Some(0), 1, "grep login", true), (StepKind::Error, Some(1), 0, "tester failed", true)]);
        let block = |i: usize, label: &str| r.steps[i].blocks.iter().find(|(l, _)| l == label).map(|(_, t)| t.as_str());
        assert_eq!((block(0, "User prompt"), block(1, "Input"), block(1, "Output")), (Some("Go"), Some("pattern: login"), Some("none\n[exit code 1]")));
        assert!(block(0, "System prompt").is_some_and(|t| t.starts_with("Be careful") && !t.contains("sk-test-secret")), "scrubbed");
        assert!(r.steps[1].figures.iter().any(|(n, v)| n == "Exit code" && v == "1"));
        let seen = server.join().expect("server");
        assert!(seen[0].contains("fromTimestamp=2026-12-") && seen[0].contains("tags=relay-workflow%3Amy+wf"), "{}", seen[0]);
        // base64 of pk-test:sk-test-secret
        assert!(seen[0].contains("Basic cGstdGVzdDpzay10ZXN0LXNlY3JldA=="), "{}", seen[0]);
    }

    #[test]
    fn missing_keys_are_named_and_a_dead_server_is_an_error_not_a_hang() {
        let src = LangfuseSource { python: "python3".into(), env: vec![("LANGFUSE_HOST".into(), "http://x".into())], scrub: Scrubber::default(), workflow: String::new() };
        match src.status() {
            SourceStatus::Needs(w) => assert!(w.contains("LANGFUSE_PUBLIC_KEY, LANGFUSE_SECRET_KEY in")),
            SourceStatus::Ready => panic!("needs keys"),
        }
        assert!(src.list(&Query::default()).is_err());
        let Some(py) = python() else { return };
        let dead = LangfuseSource { python: py, env: vec![("LANGFUSE_PUBLIC_KEY".into(), "a".into()), ("LANGFUSE_SECRET_KEY".into(), "b".into()), ("LANGFUSE_HOST".into(), "http://127.0.0.1:1".into())], scrub: Scrubber::default(), workflow: String::new() };
        assert!(dead.list(&Query::default()).unwrap_err().contains("cannot reach"));
    }
}
