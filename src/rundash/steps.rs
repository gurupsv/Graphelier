//! The steps inside a run's passes, for the Activity view: model calls, tool calls, waits and errors, each with
//! everything that was recorded about it. Part of the neutral `RunReport`; `build` fills it from a run the app holds.

use std::borrow::Cow;
use std::collections::HashMap;

use super::report::{dur, offset, one_line};
use crate::json::{self, Value};
use crate::runlog::tokens;
use crate::runturn;
use crate::runview::{millis, LineKind, RunLine, RunState};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StepKind {
    Model,
    Tool,
    Waiting,
    Error,
    /// Anything else the run logged: program output, a custom event, a note.
    Note,
}

impl StepKind {
    pub fn tag(self) -> &'static str {
        match self {
            StepKind::Model => "model",
            StepKind::Tool => "tool",
            StepKind::Waiting => "wait",
            StepKind::Error => "error",
            StepKind::Note => "note",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// Index into the report's passes; `None` for what happened outside every node (a breakpoint, the process ending).
    pub pass: Option<usize>,
    /// The graph node's ident (empty outside a node).
    pub node: String,
    /// 0 = a model call, 1 = a tool it asked for; a sub-agent's steps go deeper.
    pub depth: u8,
    pub kind: StepKind,
    /// One line.
    pub title: String,
    /// Seconds after the run started.
    pub start: f64,
    /// `None` while running, or when the source does not say.
    pub secs: Option<f64>,
    pub failed: bool,
    pub running: bool,
    pub figures: Named,
    /// `(label, whole text)`.
    pub blocks: Named,
}

/// `(name, value)` pairs: Graphelier's own names are fixed, a provider brings its own.
pub type Named = Vec<(Cow<'static, str>, String)>;

impl Step {
    pub fn new(kind: StepKind, pass: Option<usize>, node: &str, depth: u8, start: f64) -> Step {
        Step { pass, node: node.to_string(), depth, kind, title: String::new(), start, secs: None, failed: false, running: false, figures: vec![], blocks: vec![] }
    }

    fn block(&mut self, label: &'static str, text: &str) {
        if !text.trim().is_empty() {
            self.blocks.push((label.into(), text.to_string()));
        }
    }

    fn figure(&mut self, name: &'static str, value: String) {
        self.figures.push((name.into(), value));
    }
}

/// A tool's input laid out to be read: one `key: value` per field, long values on lines of their own.
fn readable_input(input: &str) -> String {
    match json::parse(input.trim()) {
        Ok(Value::Obj(fields)) if !fields.is_empty() => fields
            .iter()
            .map(|(k, v)| {
                let text = v.str().map_or_else(|| json::to_string(v), str::to_string);
                if text.contains('\n') { format!("{k}:\n{text}") } else { format!("{k}: {text}") }
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => input.to_string(),
    }
}

fn title_of_tool(name: &str, input: &str) -> String {
    // Only the start of a large input is worth parsing for one line.
    let short = if input.len() > 4000 { one_line(input, 160) } else { one_line(&runturn::one_line_input(input), 160) };
    format!("{name}  {short}").trim_end().to_string()
}

/// Lines of one node execution turned into steps.
struct Pass<'a> {
    run: &'a RunState,
    index: usize,
    /// System and user prompts waiting for the model call they were given to, by sub-agent (`via`).
    prompts: HashMap<String, (String, String)>,
    /// Start of the model call that asked for the tools that follow, by sub-agent.
    asked_at: HashMap<String, f64>,
}

impl Pass<'_> {
    fn line(&mut self, li: usize, base: u8, nested: &runturn::Nested, out: &mut Vec<Step>) {
        let l = &self.run.lines[li];
        let via = l.call.via.clone();
        let secs = l.call.ms.map(|ms| ms as f64 / 1000.0);
        let start = (l.at - secs.unwrap_or(0.0)).max(0.0);
        match l.kind {
            LineKind::Prompt => {
                self.prompts.insert(via, (l.detail.clone(), l.body.clone()));
            }
            LineKind::Llm => {
                let mut s = model_step(l, Some(self.index), base, start, secs);
                if let Some((system, user)) = self.prompts.remove(&via) {
                    s.block("System prompt", &system);
                    s.block("User prompt", &user);
                }
                self.asked_at.insert(via, start);
                out.push(s);
            }
            LineKind::Tool => {
                let asked = self.asked_at.get(&via).copied();
                let depth = base + u8::from(asked.is_some());
                let mut s = Step::new(StepKind::Tool, Some(self.index), &l.node, depth, start);
                s.secs = secs;
                s.title = title_of_tool(&l.call.name, &l.detail);
                if let Some(ms) = l.call.ms {
                    s.figure("Took", millis(ms));
                }
                if let Some(code) = runturn::exit_code(&l.body) {
                    s.failed = code != 0;
                    s.figure("Exit code", code.to_string());
                }
                let size = l.call.chars.max(l.body.chars().count() as u64);
                s.figure("Result size", format!("{} chars", tokens(size)));
                if (l.body.chars().count() as u64) < l.call.chars.saturating_sub(1) {
                    s.figure("Recorded", "start only".to_string());
                }
                if l.call.repeat > 1 {
                    s.figure("Similar calls", l.call.repeat.to_string());
                }
                if let Some(at) = asked {
                    s.figure("Requested by", format!("model call at {}", offset(at)));
                }
                s.block("Input", &readable_input(&l.detail));
                s.block("Output", &l.body);
                // A sub-agent's work goes below the call that ran it.
                let id = l.call.id.clone();
                let mut inner = vec![];
                for &k in nested.under.get(&id).into_iter().flatten() {
                    self.line(k, depth + 1, nested, &mut inner);
                }
                s.failed |= inner.iter().any(|i: &Step| i.kind == StepKind::Error);
                out.push(s);
                out.extend(inner);
            }
            LineKind::Error => {
                let mut s = Step::new(StepKind::Error, Some(self.index), &l.node, base, start);
                s.secs = secs;
                s.failed = true;
                s.title = format!("{}: {}", l.title, one_line(&l.body, 160));
                s.block("Message", &l.body);
                out.push(s);
            }
            LineKind::Waiting | LineKind::Info | LineKind::Log => out.push(plain_step(self.run, li, Some(self.index), base)),
            LineKind::Node | LineKind::Update | LineKind::Done => {}
        }
    }
}

fn model_step(l: &RunLine, pass: Option<usize>, depth: u8, start: f64, secs: Option<f64>) -> Step {
    let c = &l.call;
    let mut s = Step::new(StepKind::Model, pass, &l.node, depth, start);
    s.secs = secs;
    let first = runturn::first_line(&l.body);
    // A reply that is only tool calls is logged as `→ calls a, b`.
    s.title = one_line(if first.is_empty() { &l.title } else { first.trim_start_matches("→ ") }, 160);
    if !c.agent.is_empty() {
        s.title = format!("{}: {}", c.agent, s.title);
    }
    if let Some(ms) = c.ms {
        s.figure("Took", millis(ms));
    }
    if c.tokens_in > 0 {
        s.figure("Input tokens", tokens(c.tokens_in));
        s.figure("Cached", format!("{}%", c.cached.min(c.tokens_in) * 100 / c.tokens_in));
    }
    if c.tokens_out > 0 {
        s.figure("Output tokens", tokens(c.tokens_out));
    }
    if c.reasoning > 0 {
        s.figure("Thinking", tokens(c.reasoning));
    }
    if !c.name.is_empty() {
        s.figure("Model", c.name.clone());
    }
    if c.cleared > 0 {
        s.figure("Old results cleared", c.cleared.to_string());
    }
    s.block("Reply", &l.body);
    s.block("Last message sent", &l.detail);
    s
}

/// A line that is not a call.
fn plain_step(run: &RunState, li: usize, pass: Option<usize>, depth: u8) -> Step {
    let l = &run.lines[li];
    let kind = match l.kind {
        LineKind::Waiting => StepKind::Waiting,
        LineKind::Error => StepKind::Error,
        _ => StepKind::Note,
    };
    let mut s = Step::new(kind, pass, &l.node, depth, l.at);
    let body = runturn::first_line(&l.body);
    s.title = one_line(&match (l.title.is_empty() || l.kind == LineKind::Log, body.is_empty()) {
        (true, _) => body,
        (false, true) => l.title.clone(),
        (false, false) => format!("{}: {body}", l.title),
    }, 160);
    s.failed = kind == StepKind::Error;
    if kind == StepKind::Waiting {
        match run.lines[li + 1..].iter().find(|n| n.at > l.at) {
            Some(next) => {
                s.secs = Some(next.at - l.at);
                s.figure("Waited", dur(next.at - l.at));
            }
            None => s.running = run.active(),
        }
    }
    s.block(if kind == StepKind::Waiting { "Question" } else { "Text" }, &l.body);
    s
}

/// The calls of `node` that have not ended.
fn running_steps(run: &RunState, pass: usize, node: &str, prompts: &mut HashMap<String, (String, String)>) -> Vec<Step> {
    run.in_flight
        .iter()
        .filter(|c| c.node == node)
        .map(|c| {
            let mut s = Step::new(if c.tool { StepKind::Tool } else { StepKind::Model }, Some(pass), node, u8::from(c.tool), c.at);
            s.running = true;
            if c.tool {
                s.title = title_of_tool(&c.name, &c.input);
                s.block("Input", &readable_input(&c.input));
            } else {
                s.title = if c.name.is_empty() { "calling the model".to_string() } else { format!("calling {}", c.name) };
                if let Some((system, user)) = prompts.remove(&c.id) {
                    s.block("System prompt", &system);
                    s.block("User prompt", &user);
                }
                s.block("Last message sent", &c.input);
            }
            s
        })
        .collect()
}

/// `groups[i]` is the log group of pass `i`. Steps come in pass order, then what happened outside every node.
pub fn build(run: &RunState, groups: &[usize]) -> Vec<Step> {
    let mut kids: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut outside = vec![];
    for (i, l) in run.lines.iter().enumerate() {
        match l.group {
            Some(g) if l.kind != LineKind::Node => kids.entry(g).or_default().push(i),
            None if !matches!(l.kind, LineKind::Node | LineKind::Done) => outside.push(i),
            _ => {}
        }
    }
    let mut out = vec![];
    for (index, &gi) in groups.iter().enumerate() {
        let lines = kids.remove(&gi).unwrap_or_default();
        let nested = runturn::nest(&run.lines, &lines);
        let mut pass = Pass { run, index, prompts: HashMap::new(), asked_at: HashMap::new() };
        for &li in nested.top.iter().chain(&nested.loose) {
            pass.line(li, 0, &nested, &mut out);
        }
        let group = &run.groups[gi];
        if group.end.is_none() && run.active() {
            out.extend(running_steps(run, index, &group.node, &mut pass.prompts));
        }
    }
    out.extend(outside.into_iter().map(|li| plain_step(run, li, None, 0)));
    out
}
