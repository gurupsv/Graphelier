//! Run a provider program: one JSON request on stdin, one JSON answer on stdout. Used for Langfuse today; the same
//! contract is what custom providers will speak. No shell, a time limit, a size cap, secrets only through the
//! environment, and everything that comes back is scrubbed before Graphelier keeps it.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::json::{self, Value};
use crate::scrub::Scrubber;

/// The most a provider may answer (bytes).
pub const MAX_OUTPUT: u64 = 8 * 1024 * 1024;
pub const TIMEOUT: Duration = Duration::from_secs(45);

/// Start `cmd`, send `request`, return the parsed answer. A provider that fails says why in `{"error": ".."}`.
pub fn call(mut cmd: Command, request: &Value, scrub: &Scrubber, timeout: Duration) -> Result<Value, String> {
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("could not start the provider: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        // A provider that exits early closes the pipe; its answer says why, so a failed write is not the error.
        let _ = stdin.write_all(json::to_string(request).as_bytes());
    }
    let out = child.stdout.take().map(|s| std::thread::spawn(move || read_capped(s, MAX_OUTPUT + 1)));
    let err = child.stderr.take().map(|s| std::thread::spawn(move || read_capped(s, 4096)));
    let end = Instant::now() + timeout;
    let code = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st.code().unwrap_or(-1)),
            Ok(None) if Instant::now() >= end => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(format!("could not wait for the provider: {e}")),
        }
    };
    let stdout = out.and_then(|h| h.join().ok()).unwrap_or_default();
    let stderr = err.and_then(|h| h.join().ok()).unwrap_or_default();
    if code.is_none() {
        return Err(format!("the provider did not answer within {} s", timeout.as_secs()));
    }
    if stdout.len() as u64 > MAX_OUTPUT {
        return Err("the provider's answer is too large".to_string());
    }
    let text = String::from_utf8_lossy(&stdout);
    match json::parse(text.trim()) {
        Ok(mut v) => {
            scrub.value(&mut v);
            match v.get("error").and_then(Value::str) {
                Some(e) => Err(e.to_string()),
                None if code == Some(0) => Ok(v),
                None => Err(format!("the provider failed (exit code {})", code.unwrap_or(-1))),
            }
        }
        Err(_) => {
            let why = scrub.clean(String::from_utf8_lossy(&stderr).trim());
            let last = why.lines().last().unwrap_or("").to_string();
            Err(if last.is_empty() { format!("the provider gave no readable answer (exit code {})", code.unwrap_or(-1)) } else { format!("the provider failed: {last}") })
        }
    }
}

fn read_capped(mut r: impl Read, cap: u64) -> Vec<u8> {
    let mut buf = vec![];
    let _ = r.by_ref().take(cap).read_to_end(&mut buf);
    // Keep draining so a chatty provider never blocks on a full pipe.
    let _ = std::io::copy(&mut r, &mut std::io::sink());
    buf
}

#[cfg(test)]
mod tests {
    use super::*;

    fn python() -> Option<&'static str> {
        ["python3", "python"].into_iter().find(|p| Command::new(p).arg("--version").output().is_ok_and(|o| o.status.success()))
    }

    fn run(script: &str, scrub: &Scrubber, timeout: Duration) -> Result<Value, String> {
        let py = python().expect("python");
        let mut c = Command::new(py);
        c.args(["-I", "-c", script]);
        call(c, &json::obj(vec![("op", json::string("list"))]), scrub, timeout)
    }

    #[test]
    fn a_provider_answers_fails_times_out_and_is_scrubbed() {
        if python().is_none() {
            return;
        }
        let none = Scrubber::default();
        let ok = run("import sys,json; r=json.load(sys.stdin); print(json.dumps({'echo': r['op']}))", &none, TIMEOUT).expect("answers");
        assert_eq!(ok.s("echo"), "list");
        assert_eq!(run("import json; print(json.dumps({'error':'bad keys'})); raise SystemExit(1)", &none, TIMEOUT), Err("bad keys".to_string()));
        assert!(run("raise SystemExit(3)", &none, TIMEOUT).unwrap_err().contains("exit code 3"));
        assert!(run("import sys; sys.stderr.write('Traceback\\nValueError: boom'); raise SystemExit(1)", &none, TIMEOUT).unwrap_err().contains("ValueError: boom"));
        assert!(run("import time; time.sleep(30)", &none, Duration::from_millis(300)).unwrap_err().contains("did not answer"));
        let s = Scrubber::new(vec!["sk-secret-value".to_string()]);
        let got = run("import json; print(json.dumps({'text':'key sk-secret-value here'}))", &s, TIMEOUT).expect("answers");
        assert!(!got.s("text").contains("sk-secret-value"));
    }
}
