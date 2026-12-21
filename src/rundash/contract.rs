//! The provider contract: what an observability provider (the embedded Langfuse script today, custom programs
//! later) answers, read into the viewer's own types. Every field but the id and the status is optional; a number or
//! text of the wrong type is skipped, never an error, and nothing here panics on what a program printed.
//!
//! * `list`  -> `{"runs": [{"id", "unix", "label", "detail", "status"}]}`, newest first
//! * `get`   -> `{"run": {"title", "input", "name", "unix", "status", "headline", "detail", "output", "seconds",
//!               "tokens": {"input", "cached", "output", "reasoning"}, "model_calls", "tool_calls", "model", "link",
//!               "passes": [{"agent", "result", "start", "secs", "tools", "input", "cached", "output"}],
//!               "calls": [{"input", "cached"}], "activity": [{"t", "agent", "text"}]}}`
//!
//! `status` is completed / failed / running / waiting / stopped / unknown; a pass `result` is done / failed /
//! running / waiting / stopped.

use super::report::{dur, label, title_of_input, Activity, CallSample, Pass, PassResult, RunReport, Status};
use super::source::RunEntry;
use crate::json::Value;
use crate::runview::Tokens;

const MAX_PASSES: usize = 500;
const MAX_CALLS: usize = 5000;
const MAX_ACTIVITY: usize = 100;

pub fn status_of(s: &str) -> Status {
    match s.trim().to_ascii_lowercase().as_str() {
        "completed" | "succeeded" | "success" | "ok" | "done" => Status::Completed,
        "failed" | "error" => Status::Failed,
        "running" => Status::Running,
        "waiting" => Status::Waiting,
        "stopped" | "cancelled" | "canceled" => Status::Stopped,
        _ => Status::Unknown,
    }
}

fn result_of(s: &str) -> PassResult {
    match status_of(s) {
        Status::Failed => PassResult::Failed,
        Status::Running => PassResult::Running,
        Status::Waiting => PassResult::Waiting,
        Status::Stopped => PassResult::Stopped,
        _ => PassResult::Done,
    }
}

fn count(v: &Value, key: &str) -> Option<u64> {
    v.get(key).and_then(Value::num).filter(|n| *n >= 0.0 && n.is_finite()).map(|n| n as u64)
}

fn secs(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::num).filter(|n| *n >= 0.0 && n.is_finite())
}

fn text(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(Value::str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// The answer to `list`.
pub fn entries(v: &Value) -> Vec<RunEntry> {
    let mut out: Vec<RunEntry> = v
        .get("runs")
        .map(Value::arr)
        .unwrap_or_default()
        .iter()
        .filter_map(|r| {
            let id = text(r, "id")?;
            let unix = count(r, "unix").unwrap_or(0);
            let label = text(r, "label").unwrap_or_else(|| if unix > 0 { crate::history::utc(unix) } else { id.clone() });
            Some(RunEntry { id, label, detail: text(r, "detail").unwrap_or_default(), unix, status: status_of(&text(r, "status").unwrap_or_default()) })
        })
        .collect();
    out.sort_by_key(|e| std::cmp::Reverse(e.unix));
    out
}

/// The answer to `get`.
pub fn report(v: &Value, id: &str, source: &str, workflow: &str) -> Result<RunReport, String> {
    let r = v.get("run").filter(|r| matches!(r, Value::Obj(_))).ok_or("the provider's answer has no run")?;
    let mut rep = RunReport::blank(source, id);
    rep.workflow = workflow.to_string();
    rep.trace_id = Some(id.to_string());
    let (title, sub) = match text(r, "title") {
        Some(t) => (t, text(r, "subtitle").unwrap_or_default()),
        None => title_of_input(&text(r, "input").unwrap_or_default(), &text(r, "name").unwrap_or_else(|| workflow.to_string())),
    };
    rep.title = title;
    rep.subtitle = sub;
    rep.started_unix = count(r, "unix").filter(|u| *u > 0);
    rep.status = status_of(&text(r, "status").unwrap_or_default());
    rep.seconds = secs(r, "seconds");
    rep.model = text(r, "model");
    rep.link = text(r, "link").filter(|l| l.starts_with("http://") || l.starts_with("https://"));
    rep.model_calls = count(r, "model_calls").map(|n| n as u32);
    rep.tool_calls = count(r, "tool_calls").map(|n| n as u32);
    rep.final_note = text(r, "output").map(|o| crate::rundash::report::one_line(&o, 260)).filter(|s| !s.is_empty());
    if let Some(t) = r.get("tokens").filter(|t| matches!(t, Value::Obj(_))) {
        rep.tokens = Some(Tokens { input: count(t, "input").unwrap_or(0), cached: count(t, "cached").unwrap_or(0), output: count(t, "output").unwrap_or(0), reasoning: count(t, "reasoning").unwrap_or(0) });
    }
    rep.passes = r
        .get("passes")
        .map(Value::arr)
        .unwrap_or_default()
        .iter()
        .take(MAX_PASSES)
        .enumerate()
        .map(|(i, p)| Pass {
            n: i + 1,
            agent: text(p, "agent").unwrap_or_else(|| format!("step {}", i + 1)),
            result: result_of(&text(p, "result").unwrap_or_default()),
            start: secs(p, "start").unwrap_or(0.0),
            secs: secs(p, "secs").unwrap_or(0.0),
            tools: count(p, "tools").map(|n| n as u32),
            input: count(p, "input"),
            cached: count(p, "cached"),
            output: count(p, "output"),
        })
        .collect();
    rep.calls = r.get("calls").map(Value::arr).unwrap_or_default().iter().take(MAX_CALLS).map(|c| CallSample { input: count(c, "input").unwrap_or(0), cached: count(c, "cached").unwrap_or(0) }).filter(|c| c.input > 0).collect();
    rep.activity = r
        .get("activity")
        .map(Value::arr)
        .unwrap_or_default()
        .iter()
        .take(MAX_ACTIVITY)
        .filter_map(|a| Some(Activity { t: secs(a, "t").unwrap_or(0.0), agent: text(a, "agent").unwrap_or_default(), text: text(a, "text")? }))
        .collect();
    let (head, detail) = (text(r, "headline"), text(r, "detail"));
    let (h, d) = describe(&rep);
    rep.headline = head.unwrap_or(h);
    rep.detail = detail.unwrap_or(d);
    Ok(rep)
}

fn describe(r: &RunReport) -> (String, String) {
    let when = r.seconds.map(|s| format!(" in {}", dur(s))).unwrap_or_default();
    match r.status {
        Status::Completed => ("The run finished cleanly".to_string(), format!("{} step{}{when}.", r.passes.len(), if r.passes.len() == 1 { "" } else { "s" })),
        Status::Failed => ("The run failed".to_string(), r.passes.iter().rev().find(|p| p.result == PassResult::Failed).map_or("It ended with an error.".to_string(), |p| format!("{} failed.", label(&p.agent)))),
        Status::Stopped => ("The run was stopped".to_string(), "It was ended before the last step finished.".to_string()),
        Status::Running => ("The run is in progress".to_string(), "It had not finished when this was read.".to_string()),
        Status::Waiting => ("The run is waiting".to_string(), "It is held for input.".to_string()),
        Status::Unknown => ("No outcome reported".to_string(), "The source did not say how this run ended.".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    #[test]
    fn a_list_and_a_run_are_read_and_odd_values_are_skipped() {
        let l = parse(r#"{"runs":[{"id":"a","unix":100,"status":"failed","detail":"x"},{"id":"b","unix":200,"status":"completed"},{"unix":5},{"id":7}]}"#).expect("json");
        let e = entries(&l);
        assert_eq!(e.iter().map(|e| (e.id.as_str(), e.status)).collect::<Vec<_>>(), [("b", Status::Completed), ("a", Status::Failed)]);
        let g = parse(
            r#"{"run":{"input":"{\"task\":\"Fix it\"}","unix":1766320000,"status":"completed","seconds":65,"link":"javascript:alert(1)",
              "tokens":{"input":1000,"cached":600,"output":50},"passes":[{"agent":"dev","result":"done","start":0,"secs":10,"input":1000,"cached":600,"tools":"x"},{"agent":"qa","result":"failed"}],
              "calls":[{"input":1000,"cached":600},{"input":0}],"activity":[{"t":3,"text":"Called grep"},{"t":4}]}}"#,
        )
        .expect("json");
        let r = report(&g, "t1", "langfuse", "wf").expect("report");
        assert_eq!((r.title.as_str(), r.status, r.passes.len(), r.calls.len(), r.activity.len()), ("Fix it", Status::Completed, 2, 1, 1));
        assert_eq!((r.link.clone(), r.passes[0].tools, r.passes[1].result, r.tokens.map(|t| t.cached)), (None, None, PassResult::Failed, Some(600)));
        assert_eq!(r.headline, "The run finished cleanly");
        assert!(report(&parse("{}").expect("json"), "t", "langfuse", "wf").is_err());
    }
}
