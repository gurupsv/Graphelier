//! What can be worked out from a run: the timeline (who ran when), a summary to compare two runs, and the
//! trace file that can be shared. Pure functions of `RunState`, no egui, so they are tested without a window.

use crate::json::{self, num, obj, string, Value};
use crate::runview::{GroupState, LineKind, RunState, RunStatus, Tokens};

// ---- timeline --------------------------------------------------------------------------------------

/// One execution of a node.
#[derive(Clone, Debug, PartialEq)]
pub struct Bar {
    /// Index into `RunState::groups` (the log opens it).
    pub group: usize,
    pub iteration: u32,
    pub start: f64,
    pub end: f64,
    pub state: GroupState,
}

/// A model call, a tool call or an error inside a node.
#[derive(Clone, Debug, PartialEq)]
pub struct CallMark {
    pub llm: bool,
    pub failed: bool,
    pub name: String,
    pub start: f64,
    pub end: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Lane {
    pub ident: String,
    pub bars: Vec<Bar>,
    pub calls: Vec<CallMark>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Timeline {
    /// In the order the nodes first ran.
    pub lanes: Vec<Lane>,
    /// Seconds the axis covers (at least 1).
    pub span: f64,
}

impl RunState {
    /// The run laid out in time. `now` only matters while it runs (open bars grow to it).
    pub fn timeline(&self, now: f64) -> Timeline {
        let live = self.started.map_or(0.0, |s| (now - s).max(0.0));
        let run_end = if self.active() { live } else { self.finished.zip(self.started).map_or(0.0, |(f, s)| (f - s).max(0.0)) };
        let mut lanes: Vec<Lane> = vec![];
        let mut span = run_end;
        for (gi, g) in self.groups.iter().enumerate().filter(|(_, g)| !g.intro) {
            let end = g.end.unwrap_or(run_end).max(g.start);
            span = span.max(end);
            let li = match lanes.iter().position(|l| l.ident == g.node) {
                Some(i) => i,
                None => {
                    lanes.push(Lane { ident: g.node.clone(), bars: vec![], calls: vec![] });
                    lanes.len() - 1
                }
            };
            lanes[li].bars.push(Bar { group: gi, iteration: g.iteration, start: g.start, end, state: g.state });
        }
        for l in &self.lines {
            let Some(lane) = lanes.iter_mut().find(|x| !l.node.is_empty() && x.ident == l.node) else { continue };
            let mark = match l.kind {
                LineKind::Llm | LineKind::Tool => {
                    let secs = l.call.ms.unwrap_or(0) as f64 / 1000.0;
                    CallMark { llm: l.kind == LineKind::Llm, failed: false, name: l.call.name.clone(), start: (l.at - secs).max(0.0), end: l.at }
                }
                LineKind::Error => CallMark { llm: false, failed: true, name: l.title.clone(), start: l.at, end: l.at },
                _ => continue,
            };
            span = span.max(mark.end);
            lane.calls.push(mark);
        }
        Timeline { lanes, span: span.max(1.0) }
    }
}

// ---- summary and comparison ------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct NodeSum {
    pub ident: String,
    pub runs: u32,
    pub seconds: f64,
    pub llm: u32,
    pub tools: u32,
    pub tokens_in: u64,
    pub tokens_out: u64,
    pub failed: bool,
}

/// The figures of one run, kept so another run can be measured against it.
#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    pub label: String,
    pub outcome: &'static str,
    pub seconds: f64,
    pub llm_calls: u32,
    pub tool_calls: u32,
    pub tok: Tokens,
    pub model_secs: f64,
    pub tool_secs: f64,
    pub nodes: Vec<NodeSum>,
    pub final_json: Option<String>,
}

impl RunState {
    pub fn outcome_name(&self) -> &'static str {
        match self.status {
            RunStatus::Idle => "not run",
            RunStatus::Running => "running",
            RunStatus::Waiting => "waiting",
            RunStatus::Finished => "finished",
            RunStatus::Failed if self.stopped => "stopped",
            RunStatus::Failed => "failed",
        }
    }

    pub fn summary(&self, label: &str, now: f64) -> Summary {
        let tl = self.timeline(now);
        let nodes = tl
            .lanes
            .iter()
            .map(|lane| {
                let st = self.node_stats.get(&lane.ident).cloned().unwrap_or_default();
                NodeSum {
                    ident: lane.ident.clone(),
                    runs: lane.bars.len() as u32,
                    seconds: lane.bars.iter().map(|b| b.end - b.start).sum(),
                    llm: st.llm_calls,
                    tools: st.tool_calls,
                    tokens_in: st.tokens_in,
                    tokens_out: st.tokens_out,
                    failed: self.node_err.contains_key(&lane.ident),
                }
            })
            .collect();
        let (llm_calls, tool_calls, _, _) = self.totals();
        let seconds = self.started.map_or(0.0, |s| (self.finished.unwrap_or(now) - s).max(0.0));
        Summary { label: label.to_string(), outcome: self.outcome_name(), seconds, llm_calls, tool_calls, tok: self.tok, model_secs: self.model_ms as f64 / 1000.0, tool_secs: self.tool_ms as f64 / 1000.0, nodes, final_json: self.final_json.clone() }
    }
}

/// How a difference reads: less time, fewer tokens or fewer calls is better.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    Better,
    Worse,
    Same,
    /// Not a figure that is better or worse (outcome, the node is only on one side).
    Plain,
}

/// One line of the comparison table.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub label: String,
    /// This run, the baseline, and what changed.
    pub a: String,
    pub b: String,
    pub delta: String,
    pub tone: Tone,
}

fn signed(x: f64, unit: &str, digits: usize) -> String {
    let sign = if x < 0.0 { '−' } else { '+' };
    format!("{sign}{:.digits$}{unit}", x.abs())
}

fn num_row(label: &str, a: f64, b: f64, show: impl Fn(f64) -> String, change: impl Fn(f64) -> String) -> Row {
    let tone = if (a - b).abs() < f64::EPSILON * a.abs().max(b.abs()).max(1.0) || show(a) == show(b) {
        Tone::Same
    } else if a < b {
        Tone::Better
    } else {
        Tone::Worse
    };
    let delta = if tone == Tone::Same { "same".to_string() } else { change(a - b) };
    Row { label: label.to_string(), a: show(a), b: show(b), delta, tone }
}

fn secs_text(s: f64) -> String {
    crate::runview::secs(s)
}

fn count_text(n: f64) -> String {
    crate::runlog::tokens(n.round() as u64)
}

fn count_change(d: f64) -> String {
    let sign = if d < 0.0 { '−' } else { '+' };
    format!("{sign}{}", crate::runlog::tokens(d.abs().round() as u64))
}

fn time_change(d: f64) -> String {
    signed(d, "s", 1)
}

/// The whole-run figures, this run against the baseline.
pub fn compare_totals(a: &Summary, b: &Summary) -> Vec<Row> {
    let mut rows = vec![Row { label: "Outcome".into(), a: a.outcome.into(), b: b.outcome.into(), delta: if a.outcome == b.outcome { "same".into() } else { "differs".into() }, tone: Tone::Plain }];
    rows.push(num_row("Time", a.seconds, b.seconds, secs_text, time_change));
    rows.push(num_row("Model calls", a.llm_calls.into(), b.llm_calls.into(), count_text, count_change));
    rows.push(num_row("Tool calls", a.tool_calls.into(), b.tool_calls.into(), count_text, count_change));
    rows.push(num_row("Input tokens", a.tok.input as f64, b.tok.input as f64, count_text, count_change));
    rows.push(num_row("  of which cached", a.tok.cached as f64, b.tok.cached as f64, count_text, count_change));
    rows.push(num_row("Output tokens", a.tok.output as f64, b.tok.output as f64, count_text, count_change));
    rows.push(num_row("  of which reasoning", a.tok.reasoning as f64, b.tok.reasoning as f64, count_text, count_change));
    rows.push(num_row("Time in models", a.model_secs, b.model_secs, secs_text, time_change));
    rows.push(num_row("Time in tools", a.tool_secs, b.tool_secs, secs_text, time_change));
    rows
}

/// Per node: how long it ran (all its executions together) in each run. A node on one side only is said so.
pub fn compare_nodes(a: &Summary, b: &Summary) -> Vec<Row> {
    let mut idents: Vec<&str> = a.nodes.iter().map(|n| n.ident.as_str()).collect();
    for n in &b.nodes {
        if !idents.contains(&n.ident.as_str()) {
            idents.push(&n.ident);
        }
    }
    let show = |n: &NodeSum| format!("{} · {}×", secs_text(n.seconds), n.runs);
    idents
        .into_iter()
        .map(|id| {
            let (na, nb) = (a.nodes.iter().find(|n| n.ident == id), b.nodes.iter().find(|n| n.ident == id));
            match (na, nb) {
                (Some(x), Some(y)) => {
                    let mut r = num_row(id, x.seconds, y.seconds, secs_text, time_change);
                    r.a = show(x);
                    r.b = show(y);
                    if x.runs != y.runs && r.tone == Tone::Same {
                        r.delta = format!("{} run{}", signed(f64::from(x.runs) - f64::from(y.runs), "", 0), if x.runs.abs_diff(y.runs) == 1 { "" } else { "s" });
                        r.tone = Tone::Plain;
                    }
                    r
                }
                (Some(x), None) => Row { label: id.into(), a: show(x), b: "—".into(), delta: "new".into(), tone: Tone::Plain },
                (None, Some(y)) => Row { label: id.into(), a: "—".into(), b: show(y), delta: "not run".into(), tone: Tone::Plain },
                (None, None) => unreachable_row(id),
            }
        })
        .collect()
}

fn unreachable_row(id: &str) -> Row {
    Row { label: id.into(), a: String::new(), b: String::new(), delta: String::new(), tone: Tone::Plain }
}

#[derive(Clone, Debug, PartialEq)]
pub struct StateChange {
    pub key: String,
    /// What this run has / what the baseline has (`None`: the key is missing there).
    pub a: Option<String>,
    pub b: Option<String>,
}

fn preview(v: &Value) -> String {
    let s = match v {
        Value::Str(s) => s.clone(),
        other => json::to_string(other),
    };
    let one: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 90 {
        format!("{}…", one.chars().take(90).collect::<String>())
    } else {
        one
    }
}

/// The keys of the final state that differ, and how many are the same. `None` if either run has no final state.
pub fn compare_state(a: &Summary, b: &Summary) -> Option<(Vec<StateChange>, usize)> {
    let pa = json::parse(a.final_json.as_deref()?).ok()?;
    let pb = json::parse(b.final_json.as_deref()?).ok()?;
    let (Value::Obj(oa), Value::Obj(ob)) = (&pa, &pb) else { return None };
    let mut keys: Vec<&String> = oa.iter().map(|(k, _)| k).collect();
    for (k, _) in ob {
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    let mut changes = vec![];
    let mut same = 0;
    for k in keys {
        let (va, vb) = (pa.get(k), pb.get(k));
        if va == vb {
            same += 1;
        } else {
            changes.push(StateChange { key: k.clone(), a: va.map(preview), b: vb.map(preview) });
        }
    }
    Some((changes, same))
}

// ---- trace file ------------------------------------------------------------------------------------

impl RunState {
    /// The run as one JSON document for sharing: what ran when and what it cost, the errors and the final state.
    /// It holds no prompts or tool output (the saved run folder has those); everything in it went through the
    /// scrubber. `now` is used only for a run that is still going.
    pub fn trace_json(&self, workflow: &str, now: f64) -> String {
        let tl = self.timeline(now);
        let sum = self.summary(workflow, now);
        let r3 = |x: f64| (x * 1000.0).round() / 1000.0;
        let nodes: Vec<Value> = tl
            .lanes
            .iter()
            .flat_map(|lane| {
                lane.bars.iter().map(|b| {
                    let g = &self.groups[b.group];
                    obj(vec![
                        ("node", string(&lane.ident)),
                        ("run", num(b.iteration)),
                        ("state", string(match b.state {
                            GroupState::Running => "running",
                            GroupState::Waiting => "waiting",
                            GroupState::Done => "done",
                            GroupState::Failed => "failed",
                            GroupState::Stopped => "stopped",
                        })),
                        ("start_s", num(r3(b.start))),
                        ("end_s", num(r3(b.end))),
                        ("model_calls", num(g.llm)),
                        ("tool_calls", num(g.tools)),
                        ("input_tokens", num(g.tokens_in as f64)),
                        ("output_tokens", num(g.tokens_out as f64)),
                    ])
                })
            })
            .collect();
        let calls: Vec<Value> = self
            .lines
            .iter()
            .filter(|l| matches!(l.kind, LineKind::Llm | LineKind::Tool))
            .map(|l| {
                let mut f = vec![("node", string(&l.node)), ("kind", string(if l.kind == LineKind::Llm { "model" } else { "tool" })), ("name", string(&l.call.name)), ("at_s", num(r3(l.at))), ("ms", num(l.call.ms.unwrap_or(0) as f64))];
                if l.kind == LineKind::Llm {
                    f.push(("input_tokens", num(l.call.tokens_in as f64)));
                    f.push(("output_tokens", num(l.call.tokens_out as f64)));
                }
                obj(f)
            })
            .collect();
        let errors: Vec<Value> = self.lines.iter().filter(|l| l.kind == LineKind::Error).map(|l| obj(vec![("node", string(&l.node)), ("at_s", num(r3(l.at))), ("title", string(&l.title)), ("message", string(&l.body))])).collect();
        let state = self.final_json.as_deref().and_then(|t| json::parse(t).ok()).unwrap_or(Value::Null);
        let doc = obj(vec![
            ("format", string("relay-trace/1")),
            ("workflow", string(workflow)),
            ("mode", string(if self.mock { "mock" } else { "live" })),
            ("outcome", string(sum.outcome)),
            ("seconds", num(r3(sum.seconds))),
            (
                "totals",
                obj(vec![
                    ("model_calls", num(sum.llm_calls)),
                    ("tool_calls", num(sum.tool_calls)),
                    ("input_tokens", num(sum.tok.input as f64)),
                    ("cached_tokens", num(sum.tok.cached as f64)),
                    ("output_tokens", num(sum.tok.output as f64)),
                    ("reasoning_tokens", num(sum.tok.reasoning as f64)),
                    ("model_seconds", num(r3(sum.model_secs))),
                    ("tool_seconds", num(r3(sum.tool_secs))),
                ]),
            ),
            ("nodes", Value::Arr(nodes)),
            ("calls", Value::Arr(calls)),
            ("errors", Value::Arr(errors)),
            ("final_state", state),
        ]);
        json::to_string_pretty(&doc)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(r: &mut RunState, t: f64, line: &str) {
        r.apply_event(&json::parse(line).unwrap(), t);
    }

    /// writer runs twice (a model call and a tool call each time), then reviewer fails.
    pub(crate) fn two_writes_then_a_failure() -> RunState {
        let mut r = RunState::new();
        r.started = Some(100.0);
        r.status = RunStatus::Running;
        for t in [101.0, 110.0] {
            feed(&mut r, t, r#"{"event":"node_start","node":"writer"}"#);
            feed(&mut r, t + 2.0, r#"{"event":"llm_end","node":"writer","model":"gpt-x","ms":1500,"text":"hi","input_tokens":1000,"output_tokens":200,"cached_tokens":600}"#);
            feed(&mut r, t + 3.0, r#"{"event":"tool_end","node":"writer","tool":"bash","ms":500,"output":"ok"}"#);
            feed(&mut r, t + 4.0, r#"{"event":"node_end","node":"writer","ms":4000}"#);
            feed(&mut r, t + 4.0, r#"{"event":"update","node":"writer","update":{"poem":"roses"}}"#);
        }
        feed(&mut r, 120.0, r#"{"event":"node_start","node":"reviewer"}"#);
        feed(&mut r, 120.5, r#"{"event":"tool_error","node":"reviewer","tool":"lint","message":"no such file"}"#);
        feed(&mut r, 121.0, r#"{"event":"node_error","node":"reviewer","message":"boom","ms":1000}"#);
        feed(&mut r, 121.5, r#"{"event":"error","message":"boom"}"#);
        r
    }

    #[test]
    fn the_timeline_has_a_lane_per_node_with_bars_and_calls() {
        let r = two_writes_then_a_failure();
        let tl = r.timeline(130.0);
        let names: Vec<&str> = tl.lanes.iter().map(|l| l.ident.as_str()).collect();
        assert_eq!(names, ["writer", "reviewer"]);
        let w = &tl.lanes[0];
        assert_eq!(w.bars.len(), 2);
        assert_eq!((w.bars[0].iteration, w.bars[0].start, w.bars[0].end), (1, 1.0, 5.0));
        assert_eq!(w.bars[1].iteration, 2);
        let model = w.calls.iter().find(|c| c.llm).unwrap();
        assert_eq!((model.name.as_str(), model.start, model.end), ("gpt-x", 1.5, 3.0), "a call ends where it was logged and lasts its time");
        assert!(w.calls.iter().any(|c| !c.llm && !c.failed && c.name == "bash"));
        let rev = &tl.lanes[1];
        assert_eq!(rev.bars[0].state, GroupState::Failed);
        assert!(rev.calls.iter().any(|c| c.failed), "an error shows as a mark in its node");
        assert_eq!(tl.span, 21.5, "the axis covers the whole run (it failed 21.5s in)");
    }

    #[test]
    fn a_running_node_grows_to_now() {
        let mut r = RunState::new();
        r.started = Some(100.0);
        r.status = RunStatus::Running;
        feed(&mut r, 102.0, r#"{"event":"node_start","node":"writer"}"#);
        let tl = r.timeline(110.0);
        assert_eq!((tl.lanes[0].bars[0].start, tl.lanes[0].bars[0].end, tl.span), (2.0, 10.0, 10.0));
    }

    #[test]
    fn the_summary_adds_a_nodes_executions_together() {
        let r = two_writes_then_a_failure();
        let s = r.summary("this", 130.0);
        assert_eq!((s.outcome, s.llm_calls, s.tool_calls, s.tok.input, s.tok.cached), ("failed", 2, 2, 2000, 1200));
        let w = &s.nodes[0];
        assert_eq!((w.ident.as_str(), w.runs, w.seconds, w.llm, w.tokens_in), ("writer", 2, 8.0, 2, 2000));
        assert!(s.nodes[1].failed);
    }

    #[test]
    fn comparing_marks_less_as_better_and_names_what_only_one_run_has() {
        let a = two_writes_then_a_failure().summary("now", 130.0);
        let mut b = a.clone();
        b.label = "before".into();
        b.seconds = 30.0;
        b.tok.input = 5000;
        b.llm_calls = 2;
        b.nodes.pop();
        b.nodes[0].seconds = 6.0;
        let rows = compare_totals(&a, &b);
        let row = |l: &str| rows.iter().find(|r| r.label == l).unwrap().clone();
        assert_eq!((row("Time").tone, row("Time").delta.as_str()), (Tone::Better, "−8.5s"));
        assert_eq!((row("Input tokens").tone, row("Input tokens").delta.as_str()), (Tone::Better, "−3.0k"));
        assert_eq!(row("Model calls").tone, Tone::Same);
        let worse = compare_totals(&b, &a);
        assert_eq!(worse.iter().find(|r| r.label == "Time").unwrap().tone, Tone::Worse);
        let nodes = compare_nodes(&a, &b);
        assert_eq!((nodes[0].label.as_str(), nodes[0].tone, nodes[0].delta.as_str()), ("writer", Tone::Worse, "+2.0s"));
        assert_eq!((nodes[1].label.as_str(), nodes[1].delta.as_str()), ("reviewer", "new"));
    }

    #[test]
    fn the_final_states_differ_by_key() {
        let mut a = Summary { label: "a".into(), outcome: "finished", seconds: 1.0, llm_calls: 0, tool_calls: 0, tok: Tokens::default(), model_secs: 0.0, tool_secs: 0.0, nodes: vec![], final_json: Some(r#"{"keep":"x","poem":"roses","extra":1}"#.into()) };
        let mut b = a.clone();
        b.final_json = Some(r#"{"keep":"x","poem":"violets","gone":2}"#.into());
        let (changes, same) = compare_state(&a, &b).unwrap();
        assert_eq!(same, 1);
        let keys: Vec<&str> = changes.iter().map(|c| c.key.as_str()).collect();
        assert_eq!(keys, ["poem", "extra", "gone"]);
        assert_eq!((changes[0].a.as_deref(), changes[0].b.as_deref()), (Some("roses"), Some("violets")));
        assert_eq!((changes[1].b.clone(), changes[2].a.clone()), (None, None), "a key one run lacks");
        a.final_json = None;
        assert!(compare_state(&a, &b).is_none(), "a run without a final state has nothing to compare");
    }

    #[test]
    fn the_trace_is_valid_json_with_spans_calls_errors_and_the_state() {
        let mut r = two_writes_then_a_failure();
        r.final_json = Some(r#"{"poem":"roses"}"#.into());
        let t = r.trace_json("Demo", 130.0);
        let v = json::parse(&t).unwrap();
        assert_eq!(v.s("format"), "relay-trace/1");
        assert_eq!((v.s("workflow").as_str(), v.s("mode").as_str(), v.s("outcome").as_str()), ("Demo", "mock", "failed"));
        assert_eq!(v.get("nodes").unwrap().arr().len(), 3, "writer twice and reviewer");
        assert_eq!(v.get("calls").unwrap().arr().len(), 4);
        assert_eq!(v.get("calls").unwrap().arr()[0].s("kind"), "model");
        assert_eq!(v.get("errors").unwrap().arr().len(), 2, "the tool error and the run's own error");
        assert_eq!(v.get("totals").unwrap().f("cached_tokens", 0.0), 1200.0);
        assert_eq!(v.get("final_state").unwrap().s("poem"), "roses");
        assert!(!t.contains("\"text\""), "no model replies in a trace");
    }
}
