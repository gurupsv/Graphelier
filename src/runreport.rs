//! What can be worked out from a run: the timeline (who ran when), a summary to compare two runs, and the
//! trace file that can be shared. Pure functions of `RunState`, no egui, so they are tested without a window.

use crate::json::{self, num, obj, string, Value};
use crate::model::{base_type, error_key_of, Graph, Kind};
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
    /// From here to `end` the node waited for a person.
    pub waits_from: Option<f64>,
    pub state: GroupState,
}

impl Bar {
    /// Seconds of this execution spent waiting for a person (a reply ends the pass, so the wait runs to `end`).
    pub fn waited(&self) -> f64 {
        self.waits_from.map_or(0.0, |from| (self.end - from).max(0.0))
    }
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
            lanes[li].bars.push(Bar { group: gi, iteration: g.iteration, start: g.start, end, waits_from: g.waits_from.map(|w| w.clamp(g.start, end)), state: g.state });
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
    /// Time the node ran, without the time it waited for a person (a slow answer is not a slower node).
    pub seconds: f64,
    /// The time it waited for a person, kept apart from `seconds`.
    pub waited: f64,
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
                let waited: f64 = lane.bars.iter().map(Bar::waited).sum();
                NodeSum {
                    ident: lane.ident.clone(),
                    runs: lane.bars.len() as u32,
                    seconds: lane.bars.iter().map(|b| b.end - b.start).sum::<f64>() - waited,
                    waited,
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
            ("format", string("graphelier-trace/1")),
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

// ---- chat (see `runchat.rs`) -------------------------------------------------------------------------------

/// The state key a LangGraph message list lives in.
const MESSAGES: &str = "messages";

/// State keys the chat can send a request as: the text keys, and `messages`.
pub fn input_keys(g: &Graph) -> Vec<String> {
    g.all_state_fields().into_iter().filter(|(k, t)| k == MESSAGES || base_type(t) == "str").map(|(k, _)| k).collect()
}

/// The key the request goes into: the workflow's choice, else a text key that no node writes (by the usual names
/// first), else `messages`.
pub fn input_key(g: &Graph) -> Option<String> {
    let keys = input_keys(g);
    let saved = g.settings.chat_input.trim();
    if keys.iter().any(|k| k == saved) {
        return Some(saved.to_string());
    }
    let written: Vec<String> = g.nodes.iter().flat_map(|n| g.node_writes(n)).collect();
    let memory = g.settings.chat_memory.trim();
    let free: Vec<&String> = keys.iter().filter(|k| *k != MESSAGES && *k != memory && !written.contains(k)).collect();
    crate::rundash::report::TASK_KEYS
        .iter()
        .find_map(|n| free.iter().find(|k| k.as_str() == *n))
        .or_else(|| free.first())
        .map(|k| k.to_string())
        .or_else(|| keys.into_iter().find(|k| k == MESSAGES))
}

/// `input` (a JSON object) with the request in `key`; every other key stays as it is.
pub fn with_request(input: &str, key: &str, text: &str) -> Result<String, String> {
    let Value::Obj(mut items) = json::parse(input)? else { return Err("it is not a JSON object".to_string()) };
    let value = if key == MESSAGES { Value::Arr(vec![obj(vec![("role", string("user")), ("content", string(text))])]) } else { string(text) };
    match items.iter_mut().find(|(k, _)| k == key) {
        Some(slot) => slot.1 = value,
        None => items.push((key.to_string(), value)),
    }
    Ok(json::to_string_pretty(&Value::Obj(items)))
}

/// `Settings::chat_memory` for a chat that keeps nothing.
pub const MEMORY_OFF: &str = "off";

/// The state key that receives the earlier requests and answers: the workflow's choice, else `messages` when the
/// request goes there. `None`: each message starts from nothing.
pub fn memory_key(g: &Graph) -> Option<String> {
    let saved = g.settings.chat_memory.trim();
    let request = input_key(g);
    match saved {
        MEMORY_OFF => None,
        "" => request.filter(|k| k == MESSAGES),
        // a text key cannot hold the request and the history at once
        k => input_keys(g).into_iter().find(|x| x == k && (x == MESSAGES || request.as_ref() != Some(x))),
    }
}

/// `input` with the earlier requests and answers in `key`: a list of messages for `messages` (put before the request
/// when that is there already, `request_there`), else one text.
pub fn with_history(input: &str, key: &str, past: &[(String, String)], request_there: bool) -> Result<String, String> {
    let Value::Obj(mut items) = json::parse(input)? else { return Err("it is not a JSON object".to_string()) };
    let at = items.iter().position(|(k, _)| k == key).unwrap_or_else(|| {
        items.push((key.to_string(), Value::Null));
        items.len() - 1
    });
    items[at].1 = if key == MESSAGES {
        let message = |role: &str, content: &str| obj(vec![("role", string(role)), ("content", string(content))]);
        let mut list: Vec<Value> = past.iter().flat_map(|(q, a)| [message("user", q), message("assistant", a)]).collect();
        if request_there {
            list.extend(items[at].1.arr().last().cloned());
        }
        Value::Arr(list)
    } else {
        string(&past.iter().map(|(q, a)| format!("User: {q}\nAssistant: {a}")).collect::<Vec<_>>().join("\n\n"))
    };
    Ok(json::to_string_pretty(&Value::Obj(items)))
}

/// The requests of a transcript and what answered them. A run without an answer is left out; a retry answers the
/// request it was retried from.
pub fn exchanges<'a>(turns: impl Iterator<Item = &'a ChatTurn>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    let (mut asked, mut answered) = (None, false);
    for t in turns {
        if t.retried.is_none() {
            (asked, answered) = (Some(&t.request), false);
        }
        let TurnEnd::Finished(answers, _) = &t.end else { continue };
        let text = match &answers[..] {
            [] => continue,
            [one] => one.text.clone(),
            many => many.iter().map(|a| format!("{}:\n{}", a.key, a.text)).collect::<Vec<_>>().join("\n\n"),
        };
        match (out.last_mut(), asked) {
            (Some(last), _) if answered => last.1 = text,
            (_, Some(q)) => {
                out.push((q.clone(), text));
                answered = true;
            }
            _ => {}
        }
    }
    out
}

/// The exchanges a run was sent with, read back from its input (what `with_history` put into `key`). Anything in the
/// key that is not such a history gives nothing.
///
/// The text form marks a turn only with a line that starts "User: ", which a request or an answer may hold too. Such
/// a line is kept, so that what is sent again is the same text, but after the first exchange it lands in the answer
/// above it.
pub fn history_of(input: &str, key: &str) -> Vec<(String, String)> {
    let Ok(Some(value)) = json::parse(input).map(|v| v.get(key).cloned()) else { return vec![] };
    let mut out: Vec<(String, String)> = vec![];
    match value {
        Value::Arr(messages) => {
            let mut asked = None;
            for m in &messages {
                match m.s("role").as_str() {
                    "user" | "human" => asked = Some(message_text(m.get("content"))),
                    "assistant" | "ai" => out.extend(asked.take().map(|q| (q, message_text(m.get("content"))))),
                    _ => {}
                }
            }
        }
        Value::Str(text) => {
            let Some(text) = text.strip_prefix("User: ") else { return out };
            // what stands before the first answer can only belong to the first request
            let mut opening = String::new();
            for part in text.split("\n\nUser: ") {
                match (part.split_once("\nAssistant: "), out.last_mut()) {
                    (Some((q, a)), _) => out.push((std::mem::take(&mut opening) + q, a.to_string())),
                    // those words stood inside an answer
                    (None, Some(last)) => {
                        last.1.push_str("\n\nUser: ");
                        last.1.push_str(part);
                    }
                    (None, None) => {
                        opening.push_str(part);
                        opening.push_str("\n\nUser: ");
                    }
                }
            }
        }
        _ => {}
    }
    out
}

/// The request in a run's input, else the input itself on one line.
pub fn request_of(input: &str, key: Option<&str>) -> String {
    let found = key.zip(json::parse(input).ok()).and_then(|(k, v)| {
        let v = v.get(k)?;
        match v {
            Value::Arr(a) => a.last().map(|m| message_text(m.get("content"))),
            v => v.str().map(str::to_string),
        }
    });
    found.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| input.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// The text of a message's content: a string, or the text blocks of a list.
fn message_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::Arr(blocks)) => blocks.iter().filter_map(|b| b.str().map(str::to_string).or_else(|| b.get("text").and_then(Value::str).map(str::to_string))).collect::<Vec<_>>().join("\n"),
        Some(v) => v.str().unwrap_or_default().to_string(),
        None => String::new(),
    }
}

/// One text the chat shows as the final output of a run.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    /// The state key it came from.
    pub key: String,
    pub text: String,
}

/// What a finished run answers with: the workflow's chosen key; else the last text a node wrote (and, with it, what
/// the other nodes that lead straight to End wrote); else the last AI message. Empty when there is none of these.
pub fn final_output(run: &RunState, g: &Graph) -> Vec<Answer> {
    let state = run.final_json.as_deref().and_then(|j| json::parse(j).ok()).unwrap_or(Value::Null);
    let saved = g.settings.chat_output.trim();
    if let Some(v) = state.get(saved).filter(|_| !saved.is_empty()) {
        let text = v.str().map_or_else(|| json::to_string_readable(v), str::to_string);
        if !text.trim().is_empty() {
            return vec![Answer { key: saved.to_string(), text }];
        }
    }
    let errors: Vec<String> = g.nodes.iter().filter(|n| !n.cfg.on_error.trim().is_empty()).map(|n| error_key_of(&n.cfg)).collect();
    // What one return of a node wrote as text.
    let texts = |ident: &str, update: &str| -> Vec<Answer> {
        let parsed = json::parse(update).unwrap_or(Value::Null);
        let parts: Vec<&Value> = match &parsed {
            Value::Arr(a) => a.iter().collect(),
            v => vec![v],
        };
        let mut out: Vec<Answer> = vec![];
        for p in parts {
            let Value::Obj(items) = p else { continue };
            for (k, v) in items {
                if let Some(t) = v.str().filter(|t| !t.trim().is_empty() && k != MESSAGES && !errors.contains(k)) {
                    out.push(Answer { key: k.clone(), text: t.to_string() });
                }
            }
        }
        let own = g.nodes.iter().find(|n| n.ident == ident).map(|n| n.cfg.output_key.trim().to_string()).unwrap_or_default();
        if out.iter().any(|a| a.key == own) {
            out.retain(|a| a.key == own);
        }
        out
    };
    let ends_here = |ident: &str| {
        g.nodes.iter().filter(|n| n.ident == ident).any(|n| g.edges.iter().any(|e| e.from == n.id && g.node(e.to).is_some_and(|t| t.kind == Kind::End)))
    };
    if let Some((node, mut out)) = run.results.iter().rev().map(|r| (r.node.as_str(), texts(&r.node, &r.json))).find(|(_, t)| !t.is_empty()) {
        if ends_here(node) {
            let mut seen = vec![node];
            for r in run.results.iter().rev() {
                if !seen.contains(&r.node.as_str()) && ends_here(&r.node) {
                    seen.push(&r.node);
                    let more: Vec<Answer> = texts(&r.node, &r.json).into_iter().filter(|a| !out.iter().any(|b| b.key == a.key)).collect();
                    out.extend(more);
                }
            }
        }
        return out;
    }
    let mut messages = state.get(MESSAGES).map_or(&[][..], Value::arr);
    // earlier answers the chat sent along are not this run's: look only after its request
    let input = json::parse(&run.run_input).unwrap_or(Value::Null);
    let sent = input.get(MESSAGES).map_or(&[][..], Value::arr);
    if let Some(request) = sent.last().filter(|_| sent.len() > 1) {
        let request = message_text(request.get("content"));
        if let Some(i) = messages.iter().rposition(|m| m.s("type") == "human" && message_text(m.get("content")) == request) {
            messages = &messages[i + 1..];
        }
    }
    messages
        .iter()
        .rev()
        .filter(|m| m.s("type") == "ai")
        .map(|m| message_text(m.get("content")))
        .find(|t| !t.trim().is_empty())
        .map(|text| vec![Answer { key: MESSAGES.to_string(), text }])
        .unwrap_or_default()
}

/// Whether what this node writes is what the chat will show: it leads to End (through routers and merges only), or
/// it writes the chosen output key.
fn answering(g: &Graph, ident: &str) -> bool {
    let Some(node) = g.nodes.iter().find(|n| n.ident == ident && !matches!(n.kind, Kind::Conditional | Kind::Merge)) else { return false };
    if !g.settings.chat_output.is_empty() {
        return node.cfg.output_key.trim() == g.settings.chat_output.trim();
    }
    let (mut todo, mut seen) = (vec![node.id], vec![]);
    while let Some(id) = todo.pop() {
        for e in g.edges.iter().filter(|e| e.from == id) {
            if seen.contains(&e.to) {
                continue;
            }
            match g.node(e.to).map(|n| n.kind) {
                Some(Kind::End) => return true,
                Some(Kind::Conditional | Kind::Merge) => {
                    seen.push(e.to);
                    todo.push(e.to);
                }
                _ => {}
            }
        }
    }
    false
}

/// How one run in the chat ended, or where it is.
#[derive(Clone, Debug, PartialEq)]
pub enum TurnEnd {
    /// What is running now.
    Running(String),
    Waiting,
    Paused,
    /// The final output, and the run's time and tokens.
    Finished(Vec<Answer>, String),
    Failed(String),
    Stopped,
}

/// One run as the chat shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatTurn {
    /// Empty for a retry.
    pub request: String,
    /// The node the run was retried from.
    pub retried: Option<String>,
    /// The nodes that ran, in order.
    pub nodes: Vec<String>,
    /// Questions of human-input nodes and the replies to them.
    pub asks: Vec<(String, Option<String>)>,
    pub end: TurnEnd,
    /// Earlier exchanges that were sent with the request.
    pub remembered: usize,
    /// While it runs: replies being written by nodes whose text is the final output (node, text so far).
    pub live: Vec<(String, String)>,
}

impl RunState {
    /// This run as a chat entry; `None` when there is none. `answers` is `final_output`.
    pub fn chat_turn(&self, g: &Graph, answers: &[Answer]) -> Option<ChatTurn> {
        if self.status == RunStatus::Idle || self.turn_hidden {
            return None;
        }
        let name = |id: &str| g.nodes.iter().find(|n| n.ident == id).map_or_else(|| id.to_string(), |n| n.name.clone());
        let mut asks: Vec<(String, Option<String>)> = vec![];
        for l in &self.lines {
            if l.kind == LineKind::Waiting && l.title == "Waiting for you" {
                asks.push((l.body.clone(), None));
            } else if l.title == "You replied" {
                if let Some(a) = asks.last_mut() {
                    a.1 = Some(l.body.clone());
                }
            }
        }
        let end = match self.status {
            RunStatus::Waiting if self.paused || self.prompt.starts_with("Paused before") => TurnEnd::Paused,
            RunStatus::Waiting => TurnEnd::Waiting,
            RunStatus::Finished => {
                let secs = self.finished.zip(self.started).map_or(0.0, |(f, s)| f - s);
                TurnEnd::Finished(answers.to_vec(), format!("{} · {} tokens", crate::runview::secs(secs), crate::runlog::tokens(self.tok.input + self.tok.output)))
            }
            RunStatus::Failed if self.stopped => TurnEnd::Stopped,
            RunStatus::Failed => {
                // all of it: the chat shows the first line and opens the rest
                let error = self.lines.iter().rev().find(|l| l.kind == LineKind::Error).map(|l| if l.body.trim().is_empty() { l.title.clone() } else { l.body.trim_end().to_string() });
                TurnEnd::Failed(error.unwrap_or_else(|| "The run failed.".to_string()))
            }
            _ => {
                let mut busy: Vec<String> = self.activity.iter().map(|(n, a)| format!("{} is running · {}", name(n), a.what)).collect();
                busy.sort();
                TurnEnd::Running(if busy.is_empty() { "Running".to_string() } else { busy.join(", ") })
            }
        };
        let mut live: Vec<(String, String)> = vec![];
        if matches!(end, TurnEnd::Running(_)) {
            live = self.streaming.iter().filter(|(n, t)| answering(g, n) && !t.trim().is_empty()).map(|(n, t)| (name(n), t.clone())).collect();
            live.sort();
        }
        let request = if self.retried_from.is_some() { String::new() } else { request_of(&self.run_input, input_key(g).as_deref()) };
        Some(ChatTurn { request, retried: self.retried_from.as_deref().map(name), nodes: self.groups.iter().filter(|x| !x.intro).map(|x| name(&x.node)).collect(), asks, end, remembered: self.memory_used, live })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_history_is_read_back_as_it_was_written() {
        let past = vec![("first".to_string(), "one\n\nUser: not a turn".to_string()), ("second".to_string(), "two".to_string())];
        for key in ["messages", "history"] {
            let written = super::with_history("{\"messages\": [{\"role\": \"user\", \"content\": \"now\"}]}", key, &past, key == "messages").unwrap();
            assert_eq!(super::history_of(&written, key), past, "{key}");
        }
        // a line that starts "User: " inside a request loses nothing: whole in the first one, and in a later one the
        // text that is sent again is still the same
        let first = vec![("Explain this log:\n\nUser: bob failed".to_string(), "it failed".to_string())];
        let written = super::with_history("{}", "history", &first, false).unwrap();
        assert_eq!(super::history_of(&written, "history"), first);
        let later = [past[1].clone(), first[0].clone()];
        let written = super::with_history("{}", "history", &later, false).unwrap();
        assert_eq!(super::with_history("{}", "history", &super::history_of(&written, "history"), false).unwrap(), written);
        assert!(super::history_of("{\"history\": \"notes\"}", "history").is_empty());
        assert!(super::history_of("not json", "history").is_empty());
    }

    use super::*;
    use crate::model::{Graph, Kind};

    fn chat_graph(nodes: &[(Kind, &str, &str)], keys: &[(&str, &str)]) -> Graph {
        let mut g = Graph::default();
        let s = g.add_node(Kind::Start, egui::pos2(0.0, 0.0));
        let e = g.add_node(Kind::End, egui::pos2(0.0, 400.0));
        for (kind, ident, out) in nodes {
            let id = g.add_node(*kind, egui::pos2(0.0, 200.0));
            let n = g.node_mut(id).unwrap();
            n.ident = ident.to_string();
            n.name = ident.to_string();
            n.cfg.output_key = out.to_string();
            n.cfg.prompt = "{state.draft}".into(); // else the agent reads an `input` key of its own
            g.edges.push(crate::model::Edge { from: s, port: 0, to: id, to_port: 0, kind: crate::model::EdgeKind::Static });
            g.edges.push(crate::model::Edge { from: id, port: 0, to: e, to_port: 0, kind: crate::model::EdgeKind::Static });
        }
        g.state_fields = keys.iter().map(|(k, t)| (k.to_string(), t.to_string())).collect();
        g
    }

    fn answered(events: &[&str], g: &Graph) -> Vec<(String, String)> {
        let mut r = RunState::new();
        r.started = Some(0.0);
        r.status = RunStatus::Running;
        for (i, e) in events.iter().enumerate() {
            r.apply_event(&json::parse(e).unwrap(), i as f64);
        }
        final_output(&r, g).into_iter().map(|a| (a.key, a.text)).collect()
    }

    fn pair(k: &str, v: &str) -> (String, String) {
        (k.to_string(), v.to_string())
    }

    #[test]
    fn the_request_goes_into_the_key_no_node_writes() {
        let dev = crate::project::from_json(include_str!("../workflows/dev_pipeline.relay.json")).unwrap();
        assert_eq!(input_key(&dev.graph).as_deref(), Some("request"));
        let mut g = chat_graph(&[(Kind::Agent, "a", "draft")], &[("notes", "str"), ("question", "str"), ("draft", "str"), ("n", "int")]);
        assert_eq!(input_key(&g).as_deref(), Some("question"), "the usual name wins");
        g.settings.chat_input = "notes".into();
        assert_eq!(input_key(&g).as_deref(), Some("notes"));
        g.settings.chat_input = "gone".into();
        assert_eq!(input_key(&g).as_deref(), Some("question"));
        let m = chat_graph(&[], &[("messages", crate::model::MESSAGES_TYPE)]);
        assert_eq!(input_key(&m).as_deref(), Some("messages"));
        assert_eq!(input_key(&chat_graph(&[], &[("n", "int")])), None);
    }

    #[test]
    fn a_request_changes_only_its_key() {
        let out = with_request(r#"{"request": "", "round": 2}"#, "request", "add a flag").unwrap();
        assert!(out.contains("add a flag") && out.contains("\"round\": 2"), "{out}");
        assert_eq!(request_of(&out, Some("request")), "add a flag");
        let out = with_request(r#"{"messages": []}"#, "messages", "hi").unwrap();
        assert_eq!(request_of(&out, Some("messages")), "hi");
        assert!(with_request("[1]", "request", "x").is_err() && with_request("{", "request", "x").is_err());
    }

    #[test]
    fn the_final_output_is_the_last_text_a_node_wrote() {
        let mut g = chat_graph(&[(Kind::Agent, "a", "draft"), (Kind::Agent, "b", "verdict")], &[("draft", "str"), ("verdict", "str")]);
        let events = [r#"{"event":"update","node":"a","update":{"draft":"first"}}"#, r#"{"event":"update","node":"b","update":{"verdict":"ok","messages":[]}}"#, r#"{"event":"done","state":{"draft":"first","verdict":"ok"}}"#];
        // both lead straight to End: both are shown
        assert_eq!(answered(&events, &g), vec![pair("verdict", "ok"), pair("draft", "first")]);
        g.settings.chat_output = "draft".into();
        assert_eq!(answered(&events, &g), vec![pair("draft", "first")]);
    }

    #[test]
    fn without_a_text_from_a_node_the_last_ai_message_answers() {
        let g = chat_graph(&[], &[("messages", crate::model::MESSAGES_TYPE)]);
        let events = [r#"{"event":"done","state":{"messages":[{"type":"human","content":"hi"},{"type":"ai","content":[{"type":"text","text":"hello"},{"type":"tool_use","name":"x"}]}]}}"#];
        assert_eq!(answered(&events, &g), vec![pair("messages", "hello")]);
        assert!(answered(&[r#"{"event":"done","state":{"n":1}}"#], &g).is_empty());
    }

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
    fn the_time_a_node_waits_for_a_person_is_kept_apart_also_after_the_reply() {
        let mut r = RunState::new();
        r.started = Some(100.0);
        r.status = RunStatus::Running;
        feed(&mut r, 101.0, r#"{"event":"node_start","node":"approve"}"#);
        feed(&mut r, 103.0, r#"{"event":"interrupt","value":["Approve?"],"next":["approve"]}"#);
        let bar = |r: &RunState, i: usize| r.timeline(110.0).lanes[0].bars[i].clone();
        assert_eq!((bar(&r, 0).state, bar(&r, 0).waits_from, bar(&r, 0).end), (GroupState::Waiting, Some(3.0), 10.0));
        let back = RunState::replay(concat!(
            r#"{"k":"head","v":1,"workflow":"wf","mock":true,"unix":1000,"input":"{}"}"#, "\n",
            r#"{"k":"ev","t":1.0,"e":{"event":"node_start","node":"approve"}}"#, "\n",
            r#"{"k":"ev","t":3.0,"e":{"event":"interrupt","value":["Approve?"],"next":["approve"]}}"#, "\n",
            r#"{"k":"reply","t":9.0}"#, "\n",
            r#"{"k":"ev","t":9.5,"e":{"event":"node_start","node":"approve"}}"#, "\n",
            r#"{"k":"ev","t":10.0,"e":{"event":"node_end","node":"approve","ms":500}}"#, "\n",
            r#"{"k":"ev","t":10.0,"e":{"event":"done","state":{}}}"#,
        )).unwrap();
        let first = bar(&back, 0);
        assert_eq!((first.state, first.start, first.waits_from, first.end), (GroupState::Done, 1.0, Some(3.0), 9.0));
        assert_eq!(bar(&back, 1).waits_from, None, "the pass after the reply only ran");
        // the node's time leaves out the six seconds it waited (2 s before the question, 0.5 s after the reply)
        let node = &back.summary("waiting", 10.0).nodes[0];
        assert_eq!((node.seconds, node.waited), (2.5, 6.0));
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
        assert_eq!(v.s("format"), "graphelier-trace/1");
        assert_eq!((v.s("workflow").as_str(), v.s("mode").as_str(), v.s("outcome").as_str()), ("Demo", "mock", "failed"));
        assert_eq!(v.get("nodes").unwrap().arr().len(), 3, "writer twice and reviewer");
        assert_eq!(v.get("calls").unwrap().arr().len(), 4);
        assert_eq!(v.get("calls").unwrap().arr()[0].s("kind"), "model");
        assert_eq!(v.get("errors").unwrap().arr().len(), 2, "the tool error and the run's own error");
        assert_eq!(v.get("totals").unwrap().f("cached_tokens", 0.0), 1200.0);
        assert_eq!(v.get("final_state").unwrap().s("poem"), "roses");
        assert!(!t.contains("\"text\""), "no model replies in a trace");
    }

    fn turn(request: &str, retried: bool, answer: &str) -> ChatTurn {
        let answers = if answer.is_empty() { vec![] } else { vec![Answer { key: "out".into(), text: answer.into() }] };
        let end = if answer.is_empty() { TurnEnd::Failed("boom".into()) } else { TurnEnd::Finished(answers, String::new()) };
        ChatTurn { request: request.into(), retried: retried.then(|| "a".to_string()), nodes: vec![], asks: vec![], end, remembered: 0, live: vec![] }
    }

    #[test]
    fn what_the_chat_remembers_and_where_it_goes() {
        let mut g = chat_graph(&[(Kind::Agent, "a", "out")], &[("request", "str"), ("history", "str"), ("out", "str"), ("messages", "list")]);
        assert_eq!(memory_key(&g), None, "a text request keeps nothing until a key is chosen");
        g.settings.chat_memory = "history".into();
        assert_eq!((memory_key(&g).as_deref(), input_key(&g).as_deref()), (Some("history"), Some("request")));
        g.settings.chat_memory = "request".into();
        g.settings.chat_input = "request".into();
        assert_eq!(memory_key(&g), None, "not the key the request goes into");
        g.settings.chat_input = "messages".into();
        g.settings.chat_memory = String::new();
        assert_eq!(memory_key(&g).as_deref(), Some("messages"));
        g.settings.chat_memory = MEMORY_OFF.into();
        assert_eq!(memory_key(&g), None);

        // a failed run is left out, and a retry answers the request it was retried from
        let turns = [turn("one", false, "1"), turn("two", false, ""), turn("", true, "2"), turn("", true, "2b"), turn("three", false, "")];
        let past = exchanges(turns.iter());
        assert_eq!(past, vec![pair("one", "1"), pair("two", "2b")]);

        let text = with_history(r#"{"request":"q","history":"old"}"#, "history", &past, false).unwrap();
        assert_eq!(json::parse(&text).unwrap().s("history"), "User: one\nAssistant: 1\n\nUser: two\nAssistant: 2b");
        let now = with_request("{}", "messages", "q").unwrap();
        let v = json::parse(&with_history(&now, "messages", &past, true).unwrap()).unwrap();
        let said: Vec<(String, String)> = v.get("messages").unwrap().arr().iter().map(|m| (m.s("role"), m.s("content"))).collect();
        assert_eq!(said, [("user", "one"), ("assistant", "1"), ("user", "two"), ("assistant", "2b"), ("user", "q")].map(|(a, b)| pair(a, b)));
        let beside = json::parse(&with_history(r#"{"messages":[{"role":"user","content":"stale"}]}"#, "messages", &[], false).unwrap()).unwrap();
        assert!(beside.get("messages").unwrap().arr().is_empty(), "the key is the chat's: nothing stale stays");
    }

    #[test]
    fn an_earlier_answer_sent_along_is_not_taken_for_this_runs() {
        let g = chat_graph(&[(Kind::Agent, "a", "")], &[("messages", "list")]);
        let mut r = RunState::new();
        r.status = RunStatus::Finished;
        r.run_input = r#"{"messages":[{"role":"user","content":"one"},{"role":"assistant","content":"1"},{"role":"user","content":"two"}]}"#.into();
        r.final_json = Some(r#"{"messages":[{"type":"human","content":"one"},{"type":"ai","content":"1"},{"type":"human","content":"two"}]}"#.into());
        assert!(final_output(&r, &g).is_empty());
        r.final_json = Some(r#"{"messages":[{"type":"human","content":"one"},{"type":"ai","content":"1"},{"type":"human","content":"two"},{"type":"ai","content":"2"}]}"#.into());
        assert_eq!(final_output(&r, &g)[0].text, "2");
    }

    #[test]
    fn only_a_node_whose_text_is_the_answer_streams_into_the_chat() {
        let mut g = chat_graph(&[(Kind::Agent, "writer", "out")], &[("request", "str"), ("out", "str")]);
        let first = g.add_node(Kind::Agent, egui::pos2(0.0, 100.0));
        g.node_mut(first).unwrap().ident = "planner".into();
        let writer = g.nodes.iter().find(|n| n.ident == "writer").unwrap().id;
        g.edges.push(crate::model::Edge { from: first, port: 0, to: writer, to_port: 0, kind: crate::model::EdgeKind::Static });
        let mut r = RunState::new();
        r.status = RunStatus::Running;
        r.streaming.insert("planner".into(), "a plan".into());
        r.streaming.insert("writer".into(), "Roses".into());
        assert_eq!(r.chat_turn(&g, &[]).unwrap().live, vec![pair("writer", "Roses")]);
    }
}
