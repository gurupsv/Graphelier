//! Running a workflow: run state, event handling and the "Run" tab (input, live log, human replies).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use egui::{RichText, Ui};

use crate::app::{App, Tab};
use crate::export;
use crate::json::{self, Value};
use crate::model::PROJECT_DIR_VAR;
use crate::runner::{self, Handle, Msg};
use crate::scrub::Scrubber;
use crate::theme::*;
use crate::ui_kit as kit;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NodeRun {
    /// The node is executing right now (animated on the canvas).
    Running,
    Done,
    /// Paused: waiting for a human reply or a breakpoint to be released.
    Waiting,
    /// The node raised an error and the run stopped there.
    Failed,
}

/// What a node did during this run, summed over its executions (loops run a node more than once).
#[derive(Clone, Default, Debug, PartialEq)]
pub struct NodeStats {
    /// Duration of the latest execution.
    pub last_ms: Option<u64>,
    pub llm_calls: u32,
    pub tool_calls: u32,
    pub tokens_in: u64,
    pub tokens_out: u64,
}

/// A node that is executing: since when, and what it is doing at the moment.
#[derive(Clone, Debug)]
pub struct Activity {
    pub node_since: f64,
    pub what: String,
    pub what_since: f64,
}

/// Token totals of a run, with the breakup the provider reported.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Tokens {
    /// The whole prompts sent.
    pub input: u64,
    /// Of `input`, read from the prompt cache.
    pub cached: u64,
    /// The whole replies.
    pub output: u64,
    /// Of `output`, thinking.
    pub reasoning: u64,
}

impl Tokens {
    /// Input that was not served from the cache.
    pub fn fresh(&self) -> u64 {
        self.input.saturating_sub(self.cached)
    }
}

/// One finished model or tool call, for the charts of the Run tab.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CallPoint {
    pub llm: bool,
    pub ms: u64,
    /// Model calls: the size of the prompt.
    pub tokens_in: u64,
}

/// A tool call that keeps repeating in one node.
#[derive(Clone, Debug, PartialEq)]
pub struct LoopAlert {
    pub node: String,
    pub tool: String,
    pub count: u32,
    sig: u64,
}

/// Similar calls within this many of a node's latest tool calls count as repeats.
const LOOP_WINDOW: usize = 8;
/// The hint appears at this many repeats.
pub const LOOP_ALERT_AT: u32 = 4;

/// What makes two tool calls "similar": the same tool and the same input up to spacing and numbers.
/// Where a tool call's input waits for its end: under the runner's run id when it sends one, otherwise
/// under node and tool name (then calls to one tool pair up first-in-first-out).
fn tool_key(node: &str, tool: &str, id: &str) -> String {
    if id.is_empty() { format!("{node}\u{0}tool\u{0}{tool}") } else { format!("tool\u{0}{id}") }
}

fn call_sig(tool: &str, input: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut norm = String::new();
    let mut in_digits = false;
    for w in input.split_whitespace() {
        if !norm.is_empty() {
            norm.push(' ');
        }
        for c in w.chars() {
            if c.is_ascii_digit() {
                if !in_digits {
                    norm.push('#');
                }
                in_digits = true;
            } else {
                in_digits = false;
                norm.push(c);
            }
        }
        in_digits = false;
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (tool, norm).hash(&mut h);
    h.finish()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RunStatus {
    Idle,
    Running,
    Waiting,
    Finished,
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LineKind {
    Info,
    Update,
    Waiting,
    Done,
    Error,
    Log,
    /// A node started (one quiet line).
    Node,
    /// A model call (needs "Show model and tool calls").
    Llm,
    /// A tool call (same).
    Tool,
}

pub struct RunLine {
    pub kind: LineKind,
    pub title: String,
    /// The main text: a model reply, a tool's output, a node's update, an error.
    pub body: String,
    /// What led to it: the prompt of a model call, the input of a tool call.
    pub detail: String,
    /// Seconds since the run started.
    pub at: f64,
    /// The graph node it happened in (empty: not tied to a node).
    pub node: String,
    /// The group this line belongs to (`RunState::groups`), if any.
    pub group: Option<usize>,
    /// Model calls and tool calls: duration, tokens and the model / tool name, kept as numbers so the log
    /// can sum and format them without parsing the title.
    pub call: CallInfo,
}

/// The numbers of one model or tool call (all zero / empty for other lines).
#[derive(Clone, Default, Debug, PartialEq)]
pub struct CallInfo {
    pub ms: Option<u64>,
    pub tokens_in: u64,
    pub tokens_out: u64,
    /// The model's or the tool's name.
    pub name: String,
    /// Of `tokens_in`, how many came from the provider's prompt cache; of `tokens_out`, how many were thinking.
    pub cached: u64,
    pub reasoning: u64,
    /// Tools: how many similar calls this node made among its last few (1 = a first time).
    pub repeat: u32,
}

impl RunLine {
    pub fn new(kind: LineKind, title: impl Into<String>, body: impl Into<String>, detail: impl Into<String>, at: f64, node: impl Into<String>, group: Option<usize>) -> Self {
        Self { kind, title: title.into(), body: body.into(), detail: detail.into(), at, node: node.into(), group, call: CallInfo::default() }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum GroupState {
    Running,
    Waiting,
    Done,
    Failed,
    /// The run was stopped while it was running.
    Stopped,
}

/// What a node returned on one execution, for the Result tab (which lists results node by node).
pub struct NodeResult {
    pub node: String,
    /// 1 for the first time the node returned, 2 for the next, ...
    pub iteration: u32,
    /// Seconds since the run started.
    pub at: f64,
    /// Laid out for reading (`json::to_string_readable`).
    pub text: String,
    /// The same as JSON, for Copy.
    pub json: String,
}

/// One execution of a node in the log (a loop gives several), or the "Run started" block. Its lines
/// are the `RunLine`s whose `group` points here; the `Node` line is its header's position.
pub struct LogGroup {
    pub node: String,
    /// The "Run started" block: environment, paths, notes.
    pub intro: bool,
    /// 1 for the first execution of the node, 2 for the next, ...
    pub iteration: u32,
    /// Seconds since the run started.
    pub start: f64,
    pub end: Option<f64>,
    pub state: GroupState,
    pub llm: u32,
    pub tools: u32,
    pub tokens_in: u64,
    pub tokens_out: u64,
    /// What the user chose with the header; `None` follows `LogGroup::default_open`.
    pub open: Option<bool>,
    /// One line shown in the header: for the intro block, the run mode.
    pub summary: String,
}

impl LogGroup {
    /// Running, paused and failed nodes are open; finished ones and the intro block are folded.
    pub fn default_open(&self) -> bool {
        matches!(self.state, GroupState::Running | GroupState::Waiting | GroupState::Failed) && !self.intro
    }

    pub fn is_open(&self) -> bool {
        self.open.unwrap_or_else(|| self.default_open())
    }
}

/// Which lines the log shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LogFilter {
    All,
    /// Node headers only.
    Nodes,
    Model,
    Tools,
    Errors,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RunView {
    Log,
    Result,
}

pub struct RunState {
    /// Initial graph state as JSON text.
    pub input: String,
    /// While true the input follows the state schema; typing in it turns this off.
    pub input_auto: bool,
    pub python: String,
    /// Use an offline fake chat model (no API key, no network).
    pub mock: bool,
    pub lines: Vec<RunLine>,
    pub status: RunStatus,
    /// Text the user types to answer a human-input node.
    pub reply: String,
    pub prompt: String,
    pub handle: Option<Handle>,
    pub node_run: HashMap<String, NodeRun>,
    /// Last update each node returned (pretty JSON), for the inspector's "Run data" tab.
    pub node_out: HashMap<String, String>,
    /// How many times each node has finished in this run (loops run a node more than once).
    pub node_count: HashMap<String, u32>,
    /// Short `key: value` summary of each node's last update, for the canvas badge tooltip.
    pub node_preview: HashMap<String, Vec<(String, String)>>,
    /// The final state laid out for reading (reports as text, see `json::to_string_readable`).
    pub final_state: Option<String>,
    /// Every return of every node, in the order they happened.
    pub results: Vec<NodeResult>,
    /// The final state as JSON, for the Copy button.
    pub final_json: Option<String>,
    pub started: Option<f64>,
    pub finished: Option<f64>,
    /// Per node: duration, model and tool calls, tokens.
    pub node_stats: HashMap<String, NodeStats>,
    /// Nodes that are executing right now.
    pub activity: HashMap<String, Activity>,
    /// Error message of a node that failed.
    pub node_err: HashMap<String, String>,
    /// The log, grouped by node execution.
    pub groups: Vec<LogGroup>,
    /// Group of the latest execution of each node.
    active_group: HashMap<String, usize>,
    /// The "Run started" group.
    intro: Option<usize>,
    // ---- how the Run tab looks (kept between runs) ----
    pub filter: LogFilter,
    pub search: String,
    /// Wrap code blocks instead of scrolling them sideways.
    pub wrap: bool,
    /// Turns the user opened or closed (`(group, turn)`); the rest follow the default (open when a call failed).
    pub turn_open: HashMap<(usize, usize), bool>,
    /// Groups whose earlier turns the user unfolded.
    pub turns_all: std::collections::HashSet<usize>,
    /// Keep the log scrolled to the newest line.
    pub follow: bool,
    pub view: RunView,
    /// Width of the left (input) pane.
    pub split: f32,
    pub input_open: bool,
    /// Scroll the log to its end on the next frame ("Jump to latest").
    pub jump_latest: bool,
    /// Prompt / tool input of the call in flight, per node, until its end event arrives.
    pending: HashMap<String, std::collections::VecDeque<String>>,
    /// Replaces secrets in everything the runner reports, before it is shown or kept.
    pub scrub: Scrubber,
    /// Every finished model and tool call, in order.
    pub history: Vec<CallPoint>,
    pub tok: Tokens,
    /// Milliseconds spent in model calls and in tool calls.
    pub model_ms: u64,
    pub tool_ms: u64,
    /// Auto-stop: this many similar tool calls in a node's latest calls end the run (0 = never; a setting).
    pub loop_stop: u32,
    /// Live runs: OpenAI models use the Responses API (the runner adds `use_responses_api=True` to `init_chat_model`).
    pub responses_api: bool,
    pub loop_alert: Option<LoopAlert>,
    /// The repeat the user dismissed.
    loop_dismissed: Option<u64>,
    recent_calls: HashMap<String, std::collections::VecDeque<u64>>,
    /// Set by `apply_event` when a run must end (auto-stop); `poll` stops the process.
    stop_why: Option<String>,
    /// The log shows this node only (`None`: all of them).
    pub node_filter: Option<String>,
}

impl RunState {
    pub fn new() -> Self {
        let cwd = std::env::current_dir().unwrap_or_default();
        Self {
            input: String::new(),
            input_auto: true,
            python: runner::default_python(&cwd),
            mock: true,
            lines: vec![],
            status: RunStatus::Idle,
            reply: String::new(),
            prompt: String::new(),
            handle: None,
            node_run: HashMap::new(),
            node_out: HashMap::new(),
            node_count: HashMap::new(),
            node_preview: HashMap::new(),
            final_state: None,
            results: vec![],
            final_json: None,
            started: None,
            finished: None,
            node_stats: HashMap::new(),
            activity: HashMap::new(),
            node_err: HashMap::new(),
            groups: vec![],
            active_group: HashMap::new(),
            intro: None,
            filter: LogFilter::All,
            search: String::new(),
            wrap: true,
            turn_open: HashMap::new(),
            turns_all: std::collections::HashSet::new(),
            follow: true,
            view: RunView::Log,
            split: 360.0,
            input_open: true,
            jump_latest: false,
            pending: HashMap::new(),
            scrub: Scrubber::default(),
            history: vec![],
            tok: Tokens::default(),
            model_ms: 0,
            tool_ms: 0,
            loop_stop: 0,
            responses_api: false,
            loop_alert: None,
            loop_dismissed: None,
            recent_calls: HashMap::new(),
            stop_why: None,
            node_filter: None,
        }
    }

    /// Forget everything about the previous run (not the settings).
    pub fn reset(&mut self) {
        self.lines.clear();
        self.groups.clear();
        self.active_group.clear();
        self.intro = None;
        self.node_run.clear();
        self.node_out.clear();
        self.node_count.clear();
        self.node_preview.clear();
        self.node_stats.clear();
        self.activity.clear();
        self.node_err.clear();
        self.pending.clear();
        self.turn_open.clear();
        self.turns_all.clear();
        self.history.clear();
        self.tok = Tokens::default();
        self.model_ms = 0;
        self.tool_ms = 0;
        self.loop_alert = None;
        self.loop_dismissed = None;
        self.recent_calls.clear();
        self.stop_why = None;
        self.node_filter = None;
        self.final_state = None;
        self.results.clear();
        self.final_json = None;
        self.reply.clear();
        self.prompt.clear();
    }

    /// Nodes still marked running when the run ends or is stopped are no longer running.
    pub(crate) fn settle(&mut self, finished: bool) {
        self.activity.clear();
        let end = self.finished.zip(self.started).map(|(f, s)| f - s);
        for g in &mut self.groups {
            if matches!(g.state, GroupState::Running | GroupState::Waiting) {
                g.state = if finished { GroupState::Done } else { GroupState::Stopped };
                if g.end.is_none() {
                    g.end = end;
                }
            }
        }
        if finished {
            for v in self.node_run.values_mut() {
                if *v == NodeRun::Running {
                    *v = NodeRun::Done;
                }
            }
        } else {
            self.node_run.retain(|_, v| *v != NodeRun::Running);
        }
    }

    /// `(llm calls, tool calls, tokens in, tokens out)` over the whole run.
    pub fn totals(&self) -> (u32, u32, u64, u64) {
        self.node_stats.values().fold((0, 0, 0, 0), |a, s| (a.0 + s.llm_calls, a.1 + s.tool_calls, a.2 + s.tokens_in, a.3 + s.tokens_out))
    }

    /// What a running node shows under it on the canvas: `calling claude-sonnet · 3.2s`.
    pub fn activity_label(&self, ident: &str, now: f64) -> Option<String> {
        let a = self.activity.get(ident)?;
        Some(format!("{} · {}", a.what, secs(now - a.what_since)))
    }

    pub fn active(&self) -> bool {
        matches!(self.status, RunStatus::Running | RunStatus::Waiting)
    }

    fn push(&mut self, kind: LineKind, title: impl Into<String>, body: impl Into<String>) {
        self.push_at(kind, title, body, "", 0.0);
    }

    fn push_at(&mut self, kind: LineKind, title: impl Into<String>, body: impl Into<String>, detail: impl Into<String>, at: f64) {
        self.add(RunLine::new(kind, title, body, detail, at, "", None));
    }

    fn add(&mut self, line: RunLine) {
        if self.lines.len() > 3000 {
            self.lines.drain(..500); // a group whose header went with them shows its lines as plain lines
        }
        self.lines.push(line);
    }

    /// A line that happened in `node`: inside its latest group when it has one, else a plain line that
    /// names the node.
    fn push_in_node(&mut self, node: &str, kind: LineKind, title: String, body: String, detail: String, at: f64) {
        let group = self.active_group.get(node).copied();
        let title = if group.is_none() && !node.is_empty() { format!("{node} · {title}") } else { title };
        self.add(RunLine::new(kind, title, body, detail, at, node, group));
    }

    /// Like `push_in_node`, for a model or tool call, with its numbers.
    #[allow(clippy::too_many_arguments)]
    fn push_call(&mut self, node: &str, kind: LineKind, title: String, body: String, detail: String, at: f64, call: CallInfo) {
        let group = self.active_group.get(node).copied();
        let title = if group.is_none() && !node.is_empty() { format!("{node} · {title}") } else { title };
        let mut line = RunLine::new(kind, title, body, detail, at, node, group);
        line.call = call;
        self.add(line);
    }

    /// The "Run started" block, created on first use; it opens folded.
    fn intro_group(&mut self) -> usize {
        if let Some(g) = self.intro {
            return g;
        }
        let gi = self.groups.len();
        self.groups.push(LogGroup { node: "Run started".into(), intro: true, iteration: 1, start: 0.0, end: Some(0.0), state: GroupState::Done, llm: 0, tools: 0, tokens_in: 0, tokens_out: 0, open: None, summary: String::new() });
        self.intro = Some(gi);
        self.add(RunLine::new(LineKind::Node, "Run started", "", "", 0.0, "", Some(gi)));
        gi
    }

    /// A line inside "Run started".
    pub fn push_intro(&mut self, title: impl Into<String>, body: impl Into<String>) {
        let gi = self.intro_group();
        self.add(RunLine::new(LineKind::Info, title, body, "", 0.0, "", Some(gi)));
    }

    pub fn set_intro_summary(&mut self, summary: String) {
        let gi = self.intro_group();
        self.groups[gi].summary = summary;
    }

    fn begin_group(&mut self, node: &str, at: f64) {
        let iteration = self.groups.iter().filter(|g| !g.intro && g.node == node).count() as u32 + 1;
        let gi = self.groups.len();
        self.groups.push(LogGroup { node: node.into(), intro: false, iteration, start: at, end: None, state: GroupState::Running, llm: 0, tools: 0, tokens_in: 0, tokens_out: 0, open: None, summary: String::new() });
        self.active_group.insert(node.to_string(), gi);
        self.add(RunLine::new(LineKind::Node, node, "", "", at, node, Some(gi)));
    }

    /// Mark the node's latest group finished (`state` only replaces "running" / "waiting").
    fn end_group(&mut self, node: &str, state: GroupState, at: f64) {
        if let Some(g) = self.active_group.get(node).and_then(|&gi| self.groups.get_mut(gi)) {
            g.end.get_or_insert(at);
            if matches!(g.state, GroupState::Running | GroupState::Waiting) {
                g.state = state;
            }
        }
    }

    fn group_of(&mut self, node: &str) -> Option<&mut LogGroup> {
        let gi = *self.active_group.get(node)?;
        self.groups.get_mut(gi)
    }
}

/// `850ms`, `3.2s`, `2m 05s`.
pub fn millis(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms}ms")
    } else {
        secs(ms as f64 / 1000.0)
    }
}

pub fn secs(s: f64) -> String {
    let s = s.max(0.0);
    if s < 60.0 {
        format!("{s:.1}s")
    } else {
        format!("{}m {:02}s", (s / 60.0) as u64, (s % 60.0) as u64)
    }
}

/// `key: value` pairs of a node update, shortened for a tooltip. Chat history is skipped when the
/// update carries anything else.
fn preview(update: &Value) -> Vec<(String, String)> {
    let Value::Obj(items) = update else { return vec![] };
    let only_messages = items.iter().all(|(k, _)| k == "messages");
    items
        .iter()
        .filter(|(k, _)| only_messages || k != "messages")
        .take(5)
        .map(|(k, v)| (k.clone(), shorten(&plain(v), 600)))
        .collect()
}

fn shorten(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() > max {
        format!("{}…", s.chars().take(max).collect::<String>())
    } else {
        s.to_string()
    }
}

impl RunState {
    /// What the status badge on a canvas node says when hovered.
    pub fn badge_tooltip(&self, ui: &mut Ui, name: &str, ident: &str, st: NodeRun, now: f64) {
        ui.set_max_width(340.0);
        let times = self.node_count.get(ident).copied().unwrap_or(0);
        let stats = self.node_stats.get(ident).cloned().unwrap_or_default();
        let mut facts: Vec<String> = vec![];
        if let Some(ms) = stats.last_ms {
            facts.push(format!("took {}", millis(ms)));
        }
        if stats.llm_calls > 0 {
            facts.push(format!("{} model call{}", stats.llm_calls, if stats.llm_calls == 1 { "" } else { "s" }));
        }
        if stats.tool_calls > 0 {
            facts.push(format!("{} tool call{}", stats.tool_calls, if stats.tool_calls == 1 { "" } else { "s" }));
        }
        if stats.tokens_in + stats.tokens_out > 0 {
            facts.push(format!("{} in / {} out tokens", crate::runlog::tokens(stats.tokens_in), crate::runlog::tokens(stats.tokens_out)));
        }
        match st {
            NodeRun::Running => {
                ui.label(RichText::new("● Running").size(12.0).strong().color(PRIMARY));
                ui.label(RichText::new(name).size(11.5).color(MUTED));
                if let Some(a) = self.activity.get(ident) {
                    ui.add_space(3.0);
                    ui.label(RichText::new(format!("{} · {}", a.what, secs(now - a.what_since))).size(11.5).color(INK));
                    kit::hint(ui, &format!("The node started {} ago.", secs(now - a.node_since)));
                }
                if times > 0 {
                    kit::hint(ui, &format!("Ran {times} time{} before.", if times == 1 { "" } else { "s" }));
                }
            }
            NodeRun::Failed => {
                ui.label(RichText::new("● Failed").size(12.0).strong().color(DANGER));
                ui.label(RichText::new(name).size(11.5).color(MUTED));
                if let Some(m) = self.node_err.get(ident) {
                    ui.add_space(3.0);
                    ui.label(RichText::new(shorten(m, 500)).size(11.5).color(INK));
                }
                ui.add_space(4.0);
                kit::hint(ui, "The traceback is in the Run tab.");
            }
            NodeRun::Done => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("● Finished").size(12.0).strong().color(SUCCESS));
                    let n = if times > 1 { format!("{name} · ran {times} times") } else { name.to_string() };
                    ui.label(RichText::new(n).size(11.5).color(MUTED));
                });
                if !facts.is_empty() {
                    kit::hint(ui, &format!("{}{}", facts.join(" · "), if times > 1 { " (latest run; calls and tokens add up)" } else { "" }));
                }
                let items = self.node_preview.get(ident).map_or(&[][..], Vec::as_slice);
                if items.is_empty() {
                    kit::hint(ui, "This node finished without changing the state.");
                }
                for (k, v) in items {
                    ui.add_space(3.0);
                    ui.label(RichText::new(k).monospace().size(10.5).color(PRIMARY));
                    ui.label(RichText::new(v).size(11.5).color(INK));
                }
                if times > 1 {
                    ui.add_space(3.0);
                    kit::hint(ui, "Showing its latest run.");
                }
                ui.add_space(4.0);
                kit::hint(ui, "Select the node and open “Run data” for the full output.");
            }
            NodeRun::Waiting => {
                ui.label(RichText::new("● Paused").size(12.0).strong().color(GLYPH_AMBER));
                ui.label(RichText::new(name).size(11.5).color(MUTED));
                if !self.prompt.is_empty() {
                    ui.add_space(3.0);
                    ui.label(RichText::new(shorten(&self.prompt, 400)).size(11.5).color(INK));
                }
                ui.add_space(4.0);
                kit::hint(ui, "Waiting for you: answer or continue in the Run tab.");
            }
        }
    }
}

/// An interrupt value as readable text (a bare string stays a bare string).
fn plain(v: &Value) -> String {
    match v {
        Value::Str(s) => s.clone(),
        Value::Arr(a) if a.len() == 1 => plain(&a[0]),
        other => json::to_string(other),
    }
}

impl RunState {
    /// Handle what the runner printed since the last call. Returns true while a run is in progress.
    pub fn poll(&mut self, now: f64) -> bool {
        let Some(h) = self.handle.as_mut() else { return false };
        let msgs = h.poll();
        let finished_process = msgs.iter().any(|m| matches!(m, Msg::Exit(_)));
        let r = &mut *self;
        for m in msgs {
            match m {
                Msg::Log(l) => {
                    let l = r.scrub.clean(&l);
                    r.push(LineKind::Log, "", l)
                }
                Msg::Exit(code) => {
                    if r.active() {
                        r.status = RunStatus::Failed;
                        r.finished = Some(now);
                        r.settle(false);
                        r.push(LineKind::Error, "Exited", format!("The Python process ended unexpectedly (exit code {})", code.map_or("?".into(), |c| c.to_string())));
                    }
                }
                Msg::Event(e) => r.ingest(&e, now),
            }
        }
        if let Some(why) = self.stop_why.take() {
            self.stop(now, &why);
        }
        if finished_process {
            self.handle = None;
        }
        self.handle.is_some()
    }

    /// One event line from the runner (see the top of `tools/relay_runner.py`). Unknown events and
    /// missing fields are ignored: the detail events are optional.
    pub fn apply_event(&mut self, e: &Value, now: f64) {
        let r = self;
        let at = now - r.started.unwrap_or(now);
        let node = e.s("node");
        // Python's `__start__` is the graph entry; it gets no group of its own.
        let quiet = node.starts_with("__");
        let ms = (e.f("ms", -1.0) >= 0.0).then(|| e.f("ms", 0.0) as u64);
        let took = ms.map(|m| format!(" · {}", millis(m))).unwrap_or_default();
        match e.s("event").as_str() {
            "start" => r.push_intro("Running", format!("graph `{}`", e.s("graph"))),
            "node_start" if !node.is_empty() => {
                r.node_run.insert(node.clone(), NodeRun::Running);
                r.node_err.remove(&node);
                r.activity.insert(node.clone(), Activity { node_since: now, what: "running".into(), what_since: now });
                if !quiet {
                    r.begin_group(&node, at);
                }
            }
            "node_end" if !node.is_empty() => {
                r.activity.remove(&node);
                if r.node_run.get(&node) == Some(&NodeRun::Running) {
                    r.node_run.insert(node.clone(), NodeRun::Done);
                }
                r.end_group(&node, GroupState::Done, at);
                r.node_stats.entry(node).or_default().last_ms = ms;
            }
            "node_error" if !node.is_empty() => {
                r.activity.remove(&node);
                r.node_run.insert(node.clone(), NodeRun::Failed);
                r.node_err.insert(node.clone(), e.s("message"));
                r.end_group(&node, GroupState::Failed, at);
                r.node_stats.entry(node).or_default().last_ms = ms;
            }
            "llm_start" => {
                let model = e.s("model");
                let what = if model.is_empty() { "calling the model".to_string() } else { format!("calling {model}") };
                r.set_what(&node, what, now);
                r.pending.entry(format!("{node}\u{0}llm")).or_default().push_back(e.s("prompt"));
            }
            "llm_end" => {
                let model = e.s("model");
                let (tin, tout) = (e.f("input_tokens", 0.0) as u64, e.f("output_tokens", 0.0) as u64);
                let (cached, reasoning) = (e.f("cached_tokens", 0.0) as u64, e.f("reasoning_tokens", 0.0) as u64);
                r.tok.input += tin;
                r.tok.cached += cached.min(tin);
                r.tok.output += tout;
                r.tok.reasoning += reasoning.min(tout);
                r.model_ms += ms.unwrap_or(0);
                r.record(CallPoint { llm: true, ms: ms.unwrap_or(0), tokens_in: tin });
                let st = r.node_stats.entry(node.clone()).or_default();
                st.llm_calls += 1;
                st.tokens_in += tin;
                st.tokens_out += tout;
                if let Some(g) = r.group_of(&node) {
                    g.llm += 1;
                    g.tokens_in += tin;
                    g.tokens_out += tout;
                }
                r.set_what(&node, "running".into(), now);
                let prompt = r.take_pending(&format!("{node}\u{0}llm"));
                let mut title = format!("model{}", if model.is_empty() { String::new() } else { format!(" {model}") });
                title.push_str(&took);
                if tin + tout > 0 {
                    title.push_str(&format!(" · {} in / {} out tokens", crate::runlog::tokens(tin), crate::runlog::tokens(tout)));
                }
                let calls: Vec<String> = e.get("tool_calls").map_or(&[][..], Value::arr).iter().filter_map(|v| v.str().map(str::to_string)).collect();
                let mut body = e.s("text");
                if !calls.is_empty() {
                    if !body.is_empty() {
                        body.push('\n');
                    }
                    body.push_str(&format!("→ calls {}", calls.join(", ")));
                }
                let call = CallInfo { ms, tokens_in: tin, tokens_out: tout, name: model, cached, reasoning, repeat: 0 };
                r.push_call(&node, LineKind::Llm, title, body, prompt, at, call);
            }
            "tool_start" => {
                let tool = e.s("tool");
                r.set_what(&node, format!("tool {tool}"), now);
                let key = tool_key(&node, &tool, &e.s("id"));
                r.pending.entry(key).or_default().push_back(e.s("input"));
            }
            "tool_end" => {
                let tool = e.s("tool");
                r.node_stats.entry(node.clone()).or_default().tool_calls += 1;
                if let Some(g) = r.group_of(&node) {
                    g.tools += 1;
                }
                r.set_what(&node, "running".into(), now);
                let input = r.take_pending(&tool_key(&node, &tool, &e.s("id")));
                r.tool_ms += ms.unwrap_or(0);
                r.record(CallPoint { llm: false, ms: ms.unwrap_or(0), tokens_in: 0 });
                let repeat = r.note_call(&node, &tool, &input);
                let call = CallInfo { ms, name: tool.clone(), repeat, ..CallInfo::default() };
                r.push_call(&node, LineKind::Tool, format!("{tool}{took}"), e.s("output"), input, at, call);
            }
            ev @ ("llm_error" | "tool_error") => {
                r.set_what(&node, "running".into(), now);
                let what = if ev == "llm_error" {
                    r.take_pending(&format!("{node}\u{0}llm"));
                    "model call".to_string()
                } else {
                    r.take_pending(&tool_key(&node, &e.s("tool"), &e.s("id")));
                    format!("tool {}", e.s("tool"))
                };
                r.push_in_node(&node, LineKind::Error, format!("{what} failed{took}"), e.s("message"), String::new(), at);
            }
            "update" => {
                let upd = e.get("update").cloned().unwrap_or(Value::Null);
                r.activity.remove(&node);
                r.node_run.insert(node.clone(), NodeRun::Done);
                let pretty = json::to_string_readable(&upd);
                r.node_out.insert(node.clone(), pretty.clone());
                *r.node_count.entry(node.clone()).or_insert(0) += 1;
                let iteration = r.node_count[&node];
                r.results.push(NodeResult { node: node.clone(), iteration, at, text: pretty.clone(), json: json::to_string_pretty(&upd) });
                r.node_preview.insert(node.clone(), preview(&upd));
                r.end_group(&node, GroupState::Done, at);
                let took = r.node_stats.get(&node).and_then(|s| s.last_ms).map(|m| format!(" · {}", millis(m))).unwrap_or_default();
                r.push_in_node(&node, LineKind::Update, format!("result{took}"), shorten(&pretty, 6000), String::new(), at);
            }
            ev @ ("interrupt" | "breakpoint") => {
                let is_bp = ev == "breakpoint";
                let next: Vec<String> = e.get("next").map_or(&[][..], Value::arr).iter().filter_map(|v| v.str().map(str::to_string)).collect();
                for n in &next {
                    r.node_run.insert(n.clone(), NodeRun::Waiting);
                    r.activity.remove(n);
                    if let Some(g) = r.group_of(n) {
                        if g.state == GroupState::Running {
                            g.state = GroupState::Waiting;
                        }
                    }
                }
                r.prompt = if is_bp {
                    format!("Paused before: {}. Press Continue to go on.", next.join(", "))
                } else {
                    e.get("value").map(plain).unwrap_or_default()
                };
                r.status = RunStatus::Waiting;
                let title = if is_bp { "Breakpoint" } else { "Waiting for you" };
                let prompt = r.prompt.clone();
                r.push_at(LineKind::Waiting, title, prompt, "", at);
            }
            "done" => {
                let st = e.get("state").cloned().unwrap_or(Value::Null);
                r.final_state = Some(json::to_string_readable(&st));
                r.final_json = Some(json::to_string_pretty(&st));
                r.status = RunStatus::Finished;
                r.finished = Some(now);
                r.settle(true);
                r.push_at(LineKind::Done, "Finished", "", "", at);
            }
            "error" => {
                r.status = RunStatus::Failed;
                r.finished = Some(now);
                r.settle(false);
                let mut body = e.s("message");
                let trace = e.s("trace");
                if !trace.is_empty() {
                    body.push_str("\n\n");
                    body.push_str(trace.trim_end());
                }
                r.push_at(LineKind::Error, "Error", body, "", at);
            }
            _ => {}
        }
    }

    /// The oldest waiting start under `key`. A key is shared when a model calls one tool several times in
    /// parallel and the runner sends no id, so the queue keeps each start for its own end.
    fn take_pending(&mut self, key: &str) -> String {
        let Some(q) = self.pending.get_mut(key) else { return String::new() };
        let v = q.pop_front().unwrap_or_default();
        if q.is_empty() {
            self.pending.remove(key);
        }
        v
    }

    fn record(&mut self, p: CallPoint) {
        if self.history.len() >= 5000 {
            self.history.drain(..1000);
        }
        self.history.push(p);
    }

    /// Remember a tool call of `node` and count how many similar ones it made lately. At `LOOP_ALERT_AT` the
    /// hint is raised, and at the user's limit (`loop_stop`) the run is ended.
    fn note_call(&mut self, node: &str, tool: &str, input: &str) -> u32 {
        let sig = call_sig(tool, input);
        let recent = self.recent_calls.entry(node.to_string()).or_default();
        recent.push_back(sig);
        if recent.len() > 64 {
            recent.pop_front();
        }
        let window = LOOP_WINDOW.max(self.loop_stop as usize + 2);
        let count = recent.iter().rev().take(window).filter(|&&s| s == sig).count() as u32;
        if count >= LOOP_ALERT_AT && self.loop_dismissed != Some(sig) {
            self.loop_alert = Some(LoopAlert { node: node.to_string(), tool: tool.to_string(), count, sig });
        }
        if self.loop_stop > 0 && count >= self.loop_stop && self.stop_why.is_none() {
            self.stop_why = Some(format!("Stopped automatically: {node} made {count} similar {tool} calls. Change or turn off \"Auto-stop\" under Options."));
        }
        count
    }

    /// Prompt sizes of the model calls so far, oldest first.
    pub fn context_sizes(&self) -> Vec<u64> {
        self.history.iter().filter(|p| p.llm && p.tokens_in > 0).map(|p| p.tokens_in).collect()
    }

    /// Tokens added to the prompt per model call, from the latest calls (negative when it shrank).
    pub fn context_trend(&self) -> Option<i64> {
        let sizes = self.context_sizes();
        let n = sizes.len();
        if n < 3 {
            return None;
        }
        let from = n.saturating_sub(10);
        Some((sizes[n - 1] as i64 - sizes[from] as i64) / (n - 1 - from) as i64)
    }

    /// Share of the time spent in model calls and in tools, as fractions of 1, once anything ran.
    pub fn time_split(&self) -> Option<(f64, f64)> {
        let total = (self.model_ms + self.tool_ms) as f64;
        (total > 0.0).then(|| (self.model_ms as f64 / total, self.tool_ms as f64 / total))
    }

    /// Average model call in seconds, if there was one.
    pub fn avg_model_secs(&self) -> Option<f64> {
        let n = self.history.iter().filter(|p| p.llm).count();
        (n > 0).then(|| self.model_ms as f64 / n as f64 / 1000.0)
    }

    /// A model call that has run much longer than the others: the average, once it is clearly late.
    pub fn stalled_model_call(&self, node: &str, now: f64) -> Option<f64> {
        let a = self.activity.get(node)?;
        if !a.what.starts_with("calling") {
            return None;
        }
        let avg = self.avg_model_secs()?;
        (now - a.what_since > (avg * 3.0).max(30.0)).then_some(avg)
    }

    /// Hide the loop hint for this repeat (it comes back if a different call starts repeating).
    pub fn dismiss_loop_alert(&mut self) {
        self.loop_dismissed = self.loop_alert.take().map(|a| a.sig);
    }

    /// One event line from the runner: secrets are removed first, then it is applied.
    pub fn ingest(&mut self, e: &Value, now: f64) {
        let clean = self.scrub.event(e);
        self.apply_event(&clean, now);
    }

    /// End the run now (the user pressed Stop, or auto-stop did): kill the process and say why.
    pub fn stop(&mut self, now: f64, why: &str) {
        if let Some(h) = self.handle.as_mut() {
            h.stop();
        }
        if self.active() {
            self.status = RunStatus::Failed;
            self.finished = Some(now);
            self.settle(false);
            self.push(LineKind::Error, "Stopped", why);
        }
    }

    /// Change what a running node is doing (only while it is running: late events are ignored).
    fn set_what(&mut self, node: &str, what: String, now: f64) {
        if let Some(a) = self.activity.get_mut(node) {
            a.what = what;
            a.what_since = now;
        }
    }
}

/// The project directory: where the saved `.relay.json` lives, else where the imported source lives,
/// else the folder Relay was started in. Always absolute when it can be.
pub fn project_dir(project_file: Option<&Path>, source_file: Option<&Path>) -> PathBuf {
    let parent = |p: &Path| p.parent().filter(|d| !d.as_os_str().is_empty()).map(Path::to_path_buf);
    let cwd = std::env::current_dir().unwrap_or_default();
    let dir = project_file.and_then(parent).or_else(|| source_file.and_then(parent)).unwrap_or_else(|| cwd.clone());
    if dir.is_absolute() {
        dir
    } else {
        cwd.join(dir)
    }
}

impl App {
    /// Export the graph to a module and start running it. Returns false (with a toast) if it can't.
    pub fn start_run(&mut self, now: f64) -> bool {
        if self.run.active() {
            self.tab = Tab::RunHistory;
            return false;
        }
        let issues = self.graph.issues();
        if let Some(first) = issues.first() {
            let more = if issues.len() > 1 { format!(" (+{} more)", issues.len() - 1) } else { String::new() };
            self.show_toast(format!("Can't run: {first}{more}"), now);
            return false;
        }
        if self.run.input_auto {
            self.run.input = self.graph.default_input_json();
        }
        match json::parse(&self.run.input) {
            Ok(Value::Obj(_)) => {}
            Ok(_) => {
                self.tab = Tab::RunHistory;
                self.show_toast("The input state must be a JSON object, like {\"input\": \"…\"}", now);
                return false;
            }
            Err(e) => {
                self.tab = Tab::RunHistory;
                self.show_toast(format!("The input state isn't valid JSON: {e}"), now);
                return false;
            }
        }
        // Graphs built here run from a temp folder; imported ones next to their source.
        let cwd = std::env::current_dir().unwrap_or_default();
        let plan = export::plan(&self.graph, &self.workflow_name, &cwd);
        let path: PathBuf = if self.graph.provenance.is_some() {
            plan.path.clone()
        } else {
            let dir = std::env::temp_dir().join("relay-run");
            let _ = std::fs::create_dir_all(&dir);
            dir.join(format!("{}.py", export::slug(&self.workflow_name)))
        };
        if let Err(e) = std::fs::write(&path, &plan.code) {
            self.show_toast(format!("Couldn't write {}: {e}", path.display()), now);
            return false;
        }
        let r = &mut self.run;
        r.reset();
        r.scrub = Scrubber::new(crate::scrub::secret_values(&self.global_env, &self.graph.env));
        r.input_open = false; // the log gets the room; the input stays one click away
        let mut env = crate::env::merge(&self.global_env, &self.graph.env);
        // The built-in `bash` and `codegraph` tools work here. A value set in Environment wins.
        let tool_dir = (!env.iter().any(|(k, _)| k == PROJECT_DIR_VAR) && self.graph.agents_use_project_dir()).then(|| project_dir(self.project_path.as_deref(), self.graph.provenance.is_some().then_some(plan.path.as_path())));
        if let Some(dir) = &tool_dir {
            env.push((PROJECT_DIR_VAR.to_string(), dir.display().to_string()));
        }
        if r.mock {
            // The offline model ignores the name, but `os.environ["VAR"]` must not fail.
            for v in self.graph.model_vars() {
                if !env.iter().any(|(k, _)| *k == v) && std::env::var_os(&v).is_none() {
                    env.push((v, "mock:offline".to_string()));
                }
            }
        }
        // The Responses API flag is a runner setting, not one of the user's variables: it stays out of the log's list.
        let mut spawn_env = env.clone();
        if r.responses_api && !r.mock {
            spawn_env.push((crate::runner::RESPONSES_API_VAR.to_string(), "1".to_string()));
        }
        match Handle::spawn(&r.python, &path, &r.input, self.graph.settings.recursion_limit, r.mock, &spawn_env) {
            Ok(h) => {
                r.handle = Some(h);
                r.status = RunStatus::Running;
                r.started = Some(now);
                r.finished = None;
                let how = if r.mock { "offline mock model" } else { "real models (API keys from your environment)" };
                r.set_intro_summary(if r.mock { "offline mock model".to_string() } else { "real models".to_string() });
                r.push_intro("Starting", format!("{} · {how}", path.display()));
                // Where the built-in tools work: Relay's choice, or the Environment value (unless it is a secret).
                let work_dir = tool_dir.as_ref().map(|d| d.display().to_string()).or_else(|| {
                    let var = self.graph.env.iter().chain(&self.global_env).rfind(|v| v.name.trim() == PROJECT_DIR_VAR && !v.value.is_empty());
                    var.filter(|v| !v.secret && self.graph.agents_use_project_dir()).map(|v| format!("{} (from Environment)", v.value))
                });
                if r.responses_api && !r.mock {
                    r.push_intro("OpenAI Responses API", "on: OpenAI models made with init_chat_model use use_responses_api=True (models the code builds another way are unchanged)");
                }
                if let Some(dir) = work_dir {
                    r.push_intro("Project directory", format!("bash and codegraph start in {dir}"));
                }
                let enabled: Vec<String> = self.graph.nodes.iter().filter(|n| n.kind == crate::model::Kind::Agent && !n.cfg.tools.is_empty()).map(|n| format!("{}: {}", n.ident, n.cfg.tools.join(", "))).collect();
                if !enabled.is_empty() {
                    r.push_intro("Agent tools", enabled.join(" · "));
                }
                if !env.is_empty() {
                    let names: Vec<&str> = env.iter().filter(|(k, _)| tool_dir.is_none() || k != PROJECT_DIR_VAR).map(|(k, _)| k.as_str()).collect();
                    r.push_intro("Environment", format!("{} variable{} set for this run: {}", names.len(), if names.len() == 1 { "" } else { "s" }, names.join(", ")));
                }
                if !r.mock {
                    let missing = self.graph.missing_env(&self.global_env);
                    if !missing.is_empty() {
                        r.push(LineKind::Waiting, "Possibly missing", format!("{} — set them on the State & tools tab (Environment), or in the shell that launched Relay.", missing.join(", ")));
                    }
                }
                if !plan.note.is_empty() && self.graph.provenance.is_some() {
                    r.push_intro("Note", plan.note.clone());
                }
                self.tab = Tab::RunHistory;
                true
            }
            Err(e) => {
                r.push(LineKind::Error, "Couldn't start", e.clone());
                r.status = RunStatus::Failed;
                self.tab = Tab::RunHistory;
                self.show_toast(e, now);
                false
            }
        }
    }

    pub fn stop_run(&mut self, now: f64) {
        self.run.stop(now, "The run was stopped.");
    }

    pub fn answer_run(&mut self, now: f64) {
        let text = std::mem::take(&mut self.run.reply);
        if self.run.status != RunStatus::Waiting {
            return;
        }
        if let Some(h) = self.run.handle.as_mut() {
            h.reply(&text);
        }
        let shown = if text.is_empty() { "(continue)".to_string() } else { text };
        self.run.push(LineKind::Info, "You replied", shown);
        self.run.status = RunStatus::Running;
        let at = now - self.run.started.unwrap_or(now);
        for g in &mut self.run.groups {
            if g.state == GroupState::Waiting {
                g.state = GroupState::Done; // the node starts again (a new group) when the run resumes
                g.end.get_or_insert(at);
            }
        }
        for v in self.run.node_run.values_mut() {
            if *v == NodeRun::Waiting {
                *v = NodeRun::Done;
            }
        }
    }

    /// Drain the runners' messages (every frame), for this document and every background tab.
    pub fn poll_run(&mut self, ui: &Ui, now: f64) {
        let mut busy = self.run.poll(now);
        for d in &mut self.docs {
            busy |= d.run.poll(now);
        }
        if busy {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2, Rect};

    #[test]
    fn preview_shows_values_as_text_skips_chat_history_and_shortens_long_output() {
        let v = json::parse(r#"{"answer": "All good.", "counter": 3, "messages": [{"type": "ai"}], "long": "xxxxxxxxxx"}"#).unwrap();
        let p = preview(&v);
        assert_eq!(p.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["answer", "counter", "long"]);
        assert_eq!(p[0].1, "All good.");
        assert_eq!(p[1].1, "3");
        let only = json::parse(r#"{"messages": ["hi"]}"#).unwrap();
        assert_eq!(preview(&only).len(), 1, "history is shown when it is all there is");
        assert!(preview(&Value::Null).is_empty());
        let big = Value::Obj(vec![("t".into(), Value::Str("é".repeat(1000)))]);
        let t = &preview(&big)[0].1;
        assert_eq!(t.chars().count(), 601);
        assert!(t.ends_with('…'));
    }

    fn feed(r: &mut RunState, now: f64, line: &str) {
        r.apply_event(&json::parse(line).unwrap(), now);
    }

    fn ingest(r: &mut RunState, now: f64, line: &str) {
        r.ingest(&json::parse(line).unwrap(), now);
    }

    #[test]
    fn token_totals_keep_the_cached_and_reasoning_parts_apart() {
        let mut r = RunState::new();
        r.started = Some(0.0);
        r.status = RunStatus::Running;
        feed(&mut r, 1.0, r#"{"event":"llm_end","node":"a","model":"m","ms":2000,"text":"x","input_tokens":1000,"output_tokens":200,"cached_tokens":800,"reasoning_tokens":50}"#);
        feed(&mut r, 2.0, r#"{"event":"llm_end","node":"a","model":"m","ms":1000,"text":"y","input_tokens":1500,"output_tokens":100}"#);
        feed(&mut r, 3.0, r#"{"event":"tool_end","node":"a","tool":"bash","ms":500,"output":"ok"}"#);
        assert_eq!(r.tok, Tokens { input: 2500, cached: 800, output: 300, reasoning: 50 });
        assert_eq!(r.tok.fresh(), 1700);
        assert_eq!((r.model_ms, r.tool_ms), (3000, 500));
        assert_eq!(r.context_sizes(), [1000, 1500]);
        let (m, t) = r.time_split().unwrap();
        assert!((m - 3000.0 / 3500.0).abs() < 1e-9 && (t - 500.0 / 3500.0).abs() < 1e-9);
        assert!((r.avg_model_secs().unwrap() - 1.5).abs() < 1e-9);
        // cached can never exceed the prompt (a provider quirk must not make "new" negative)
        feed(&mut r, 4.0, r#"{"event":"llm_end","node":"a","model":"m","ms":1,"text":"z","input_tokens":10,"output_tokens":5,"cached_tokens":99,"reasoning_tokens":99}"#);
        assert_eq!((r.tok.cached, r.tok.reasoning), (810, 55));
        r.reset();
        assert_eq!(r.tok, Tokens::default());
        assert!(r.history.is_empty() && r.model_ms == 0);
    }

    #[test]
    fn the_context_trend_follows_the_latest_prompts() {
        let mut r = RunState::new();
        assert_eq!(r.context_trend(), None);
        for (i, n) in [1000, 3000, 5000, 7000].into_iter().enumerate() {
            feed(&mut r, i as f64, &format!(r#"{{"event":"llm_end","node":"a","model":"m","ms":1,"text":"","input_tokens":{n},"output_tokens":1}}"#));
        }
        assert_eq!(r.context_trend(), Some(2000));
    }

    #[test]
    fn secrets_never_reach_the_log_the_node_output_or_the_final_state() {
        let mut r = RunState::new();
        r.started = Some(0.0);
        r.status = RunStatus::Running;
        r.scrub = Scrubber::new(vec!["hunter2-hunter2".into()]);
        ingest(&mut r, 1.0, r#"{"event":"node_start","node":"a"}"#);
        ingest(&mut r, 2.0, r#"{"event":"llm_start","node":"a","model":"m","prompt":"my password is hunter2-hunter2"}"#);
        ingest(&mut r, 3.0, r#"{"event":"tool_start","node":"a","tool":"bash","input":"curl -H 'Authorization: Bearer abcdefghijklmnop1234' x"}"#);
        ingest(&mut r, 4.0, r#"{"event":"tool_end","node":"a","tool":"bash","ms":5,"output":"OPENAI_API_KEY=sk-proj-abcdefghijklmnop1234 hunter2-hunter2"}"#);
        ingest(&mut r, 5.0, r#"{"event":"update","node":"a","update":{"api_key":"zzz","note":"hunter2-hunter2"}}"#);
        ingest(&mut r, 6.0, r#"{"event":"done","state":{"token":"zzz","out":"hunter2-hunter2"}}"#);
        let everything = format!("{}\n{:?}\n{:?}\n{}", r.log_text(), r.node_out, r.node_preview, r.final_state.clone().unwrap_or_default());
        for leak in ["hunter2-hunter2", "abcdefghijklmnop1234", "zzz"] {
            assert!(!everything.contains(leak), "{leak} leaked:\n{everything}");
        }
        assert!(everything.contains("••••••"));
    }

    #[test]
    fn similar_tool_calls_raise_a_hint_and_end_the_run_at_the_limit() {
        let mut r = RunState::new();
        r.started = Some(0.0);
        r.status = RunStatus::Running;
        r.loop_stop = 6;
        let call = |r: &mut RunState, t: f64, input: &str| {
            feed(r, t, &format!(r#"{{"event":"tool_start","node":"coder","tool":"bash","input":"{input}"}}"#));
            feed(r, t + 0.1, r#"{"event":"tool_end","node":"coder","tool":"bash","ms":5,"output":"ok"}"#);
        };
        for i in 0..3 {
            call(&mut r, i as f64, &format!("pytest -k t{i}"));
        }
        assert!(r.loop_alert.is_none(), "three similar calls are normal");
        call(&mut r, 4.0, "pytest -k t9");
        let a = r.loop_alert.clone().expect("the fourth similar call raises the hint");
        assert_eq!((a.node.as_str(), a.tool.as_str(), a.count), ("coder", "bash", 4));
        assert!(r.stop_why.is_none());
        r.dismiss_loop_alert();
        assert!(r.loop_alert.is_none());
        call(&mut r, 5.0, "pytest -k t10"); // the dismissed repeat stays quiet
        assert!(r.loop_alert.is_none());
        call(&mut r, 6.0, "pytest   -k   t11");
        assert!(r.stop_why.as_deref().unwrap_or("").contains("coder made 6 similar bash calls"), "{:?}", r.stop_why);
        // different calls in between do not hide a loop, but another node starts from zero
        let mut other = RunState::new();
        other.loop_stop = 0;
        for i in 0..10 {
            feed(&mut other, i as f64, &format!(r#"{{"event":"tool_end","node":"n{}","tool":"bash","ms":1,"output":"ok"}}"#, i % 5));
        }
        assert!(other.loop_alert.is_none() && other.stop_why.is_none(), "no limit set, and a few calls per node");
        // a different command is not a repeat
        let mut diff = RunState::new();
        for (i, c) in ["ls", "cat a.txt", "git status", "pytest", "make", "echo hi"].iter().enumerate() {
            feed(&mut diff, i as f64, &format!(r#"{{"event":"tool_start","node":"n","tool":"bash","input":"{c}"}}"#));
            feed(&mut diff, i as f64, r#"{"event":"tool_end","node":"n","tool":"bash","ms":1,"output":"ok"}"#);
        }
        assert!(diff.loop_alert.is_none());
    }

    #[test]
    fn a_model_call_that_takes_far_longer_than_the_others_is_a_stall() {
        let mut r = RunState::new();
        r.started = Some(0.0);
        r.status = RunStatus::Running;
        feed(&mut r, 1.0, r#"{"event":"node_start","node":"a"}"#);
        feed(&mut r, 1.0, r#"{"event":"llm_end","node":"a","model":"m","ms":4000,"text":"","input_tokens":1,"output_tokens":1}"#);
        feed(&mut r, 6.0, r#"{"event":"llm_start","node":"a","model":"m","prompt":"p"}"#);
        assert_eq!(r.stalled_model_call("a", 20.0), None, "14 s is nothing for a 4 s average: the floor is 30 s");
        assert_eq!(r.stalled_model_call("a", 40.0), Some(4.0));
        assert_eq!(r.stalled_model_call("nobody", 40.0), None);
    }

    #[test]
    fn detail_events_drive_node_state_activity_stats_and_log_lines() {
        let mut r = RunState::new();
        r.started = Some(10.0);
        r.status = RunStatus::Running;
        feed(&mut r, 10.0, r#"{"event":"node_start","node":"__start__"}"#);
        feed(&mut r, 10.1, r#"{"event":"node_end","node":"__start__","ms":1}"#);
        assert!(r.lines.is_empty(), "the entry point is not logged");
        feed(&mut r, 11.0, r#"{"event":"node_start","node":"writer"}"#);
        assert_eq!(r.node_run.get("writer"), Some(&NodeRun::Running));
        assert_eq!(r.activity_label("writer", 12.0).as_deref(), Some("running · 1.0s"));
        feed(&mut r, 12.0, r#"{"event":"llm_start","node":"writer","model":"gpt-x","prompt":"Write a haiku"}"#);
        assert_eq!(r.activity_label("writer", 13.5).as_deref(), Some("calling gpt-x · 1.5s"));
        feed(&mut r, 14.0, r#"{"event":"llm_end","node":"writer","model":"gpt-x","ms":2000,"text":"old pond","input_tokens":12,"output_tokens":5,"tool_calls":["bash"]}"#);
        feed(&mut r, 14.0, r#"{"event":"tool_start","node":"writer","tool":"bash","input":"{\"command\": \"ls\"}"}"#);
        assert_eq!(r.activity_label("writer", 14.0).as_deref(), Some("tool bash · 0.0s"));
        feed(&mut r, 14.2, r#"{"event":"tool_end","node":"writer","tool":"bash","ms":200,"output":"a.txt"}"#);
        feed(&mut r, 15.0, r#"{"event":"node_end","node":"writer","ms":4000}"#);
        feed(&mut r, 15.0, r#"{"event":"update","node":"writer","update":{"poem":"old pond"}}"#);
        assert_eq!(r.node_run.get("writer"), Some(&NodeRun::Done));
        assert!(r.activity.is_empty());
        assert_eq!(r.node_stats["writer"], NodeStats { last_ms: Some(4000), llm_calls: 1, tool_calls: 1, tokens_in: 12, tokens_out: 5 });
        assert_eq!(r.totals(), (1, 1, 12, 5));
        let kinds: Vec<LineKind> = r.lines.iter().map(|l| l.kind).collect();
        assert_eq!(kinds, [LineKind::Node, LineKind::Llm, LineKind::Tool, LineKind::Update]);
        let llm = &r.lines[1];
        assert_eq!(llm.title, "model gpt-x · 2.0s · 12 in / 5 out tokens");
        assert_eq!((llm.node.as_str(), llm.group), ("writer", Some(0)), "lines of a node sit in its group");
        assert_eq!(llm.body, "old pond\n→ calls bash");
        assert_eq!(llm.detail, "Write a haiku");
        assert_eq!(llm.at, 4.0);
        assert_eq!(r.lines[2].title, "bash · 200ms");
        assert_eq!(r.lines[2].detail, "{\"command\": \"ls\"}", "the tool's input");
        assert_eq!(r.lines[2].body, "a.txt", "the tool's output");
        assert_eq!(r.lines[3].title, "result · 4.0s");
        // the group
        assert_eq!(r.groups.len(), 1);
        let g = &r.groups[0];
        assert_eq!((g.node.as_str(), g.iteration, g.state, g.llm, g.tools, g.tokens_in, g.tokens_out), ("writer", 1, GroupState::Done, 1, 1, 12, 5));
        assert_eq!((g.start, g.end), (1.0, Some(5.0)));
        assert!(!g.is_open(), "a finished node is folded until the user opens it");
    }

    #[test]
    fn a_failing_node_is_marked_and_a_pause_or_stop_leaves_no_node_running() {
        let mut r = RunState::new();
        r.started = Some(0.0);
        r.status = RunStatus::Running;
        feed(&mut r, 1.0, r#"{"event":"node_start","node":"a"}"#);
        feed(&mut r, 1.5, r#"{"event":"node_error","node":"a","ms":500,"message":"ValueError: boom"}"#);
        assert_eq!(r.node_run.get("a"), Some(&NodeRun::Failed));
        assert_eq!(r.node_err.get("a").map(String::as_str), Some("ValueError: boom"));
        // an interrupt turns the node that asked into "waiting"
        feed(&mut r, 2.0, r#"{"event":"node_start","node":"ask"}"#);
        feed(&mut r, 2.0, r#"{"event":"interrupt","value":["Approve?"],"next":["ask"]}"#);
        assert_eq!(r.node_run.get("ask"), Some(&NodeRun::Waiting));
        assert!(r.activity.is_empty());
        // events from a runner that does not know them (or garbage fields) change nothing
        feed(&mut r, 3.0, r#"{"event":"something_new","node":"zzz"}"#);
        feed(&mut r, 3.0, r#"{"event":"llm_end"}"#);
        feed(&mut r, 3.0, r#"{"event":"tool_end","node":"ghost","tool":"t"}"#);
        assert!(!r.node_run.contains_key("zzz"));
        // stopping removes "running" marks; finishing turns them into done
        feed(&mut r, 4.0, r#"{"event":"node_start","node":"b"}"#);
        r.settle(false);
        assert!(!r.node_run.contains_key("b"));
        feed(&mut r, 5.0, r#"{"event":"node_start","node":"c"}"#);
        feed(&mut r, 5.1, r#"{"event":"done","state":{}}"#);
        assert_eq!(r.node_run.get("c"), Some(&NodeRun::Done));
        assert_eq!(r.status, RunStatus::Finished);
    }

    #[test]
    fn durations_read_naturally() {
        assert_eq!(millis(850), "850ms");
        assert_eq!(millis(3200), "3.2s");
        assert_eq!(secs(125.0), "2m 05s");
        assert_eq!(secs(-1.0), "0.0s");
    }

    #[test]
    fn project_dir_prefers_the_saved_project_then_the_imported_source_then_the_working_folder() {
        let cwd = std::env::current_dir().unwrap();
        assert_eq!(project_dir(Some(Path::new("/work/flows/a.relay.json")), Some(Path::new("/src/x.py"))), PathBuf::from("/work/flows"));
        assert_eq!(project_dir(None, Some(Path::new("/src/x.relay.py"))), PathBuf::from("/src"));
        assert_eq!(project_dir(None, None), cwd);
        assert_eq!(project_dir(Some(Path::new("a.relay.json")), None), cwd, "a bare file name means the working folder");
        assert_eq!(project_dir(None, Some(Path::new("sub/x.py"))), cwd.join("sub"));
    }

    #[test]
    fn parallel_calls_to_one_tool_keep_their_own_input() {
        let tool_lines = |r: &RunState| -> Vec<(String, String, String)> {
            r.lines.iter().filter(|l| l.kind == LineKind::Tool).map(|l| (l.title.clone(), l.detail.clone(), l.body.clone())).collect()
        };
        // With run ids: the second call finishes first, as a quick `ls` does next to a slow `grep`.
        let mut r = RunState::new();
        r.started = Some(1.0);
        feed(&mut r, 1.0, r#"{"event":"node_start","node":"dev"}"#);
        feed(&mut r, 2.0, r#"{"event":"tool_start","node":"dev","tool":"bash","id":"a","input":"grep foo"}"#);
        feed(&mut r, 2.0, r#"{"event":"tool_start","node":"dev","tool":"bash","id":"b","input":"ls"}"#);
        feed(&mut r, 2.1, r#"{"event":"tool_end","node":"dev","tool":"bash","id":"b","ms":5,"output":"a.txt"}"#);
        feed(&mut r, 2.5, r#"{"event":"tool_end","node":"dev","tool":"bash","id":"a","ms":400,"output":"foo.rs:1"}"#);
        let got = tool_lines(&r);
        assert_eq!(got.len(), 2);
        assert_eq!((got[0].1.as_str(), got[0].2.as_str()), ("ls", "a.txt"));
        assert_eq!((got[1].1.as_str(), got[1].2.as_str()), ("grep foo", "foo.rs:1"));
        assert!(r.pending.is_empty(), "nothing is left waiting");

        // An older runner sends no ids: calls to one tool pair up in order instead of overwriting each other.
        let mut r = RunState::new();
        r.started = Some(1.0);
        feed(&mut r, 1.0, r#"{"event":"node_start","node":"dev"}"#);
        feed(&mut r, 2.0, r#"{"event":"tool_start","node":"dev","tool":"bash","input":"first"}"#);
        feed(&mut r, 2.0, r#"{"event":"tool_start","node":"dev","tool":"bash","input":"second"}"#);
        feed(&mut r, 2.1, r#"{"event":"tool_end","node":"dev","tool":"bash","ms":5,"output":"one"}"#);
        feed(&mut r, 2.2, r#"{"event":"tool_end","node":"dev","tool":"bash","ms":5,"output":"two"}"#);
        let got = tool_lines(&r);
        assert_eq!((got[0].1.as_str(), got[1].1.as_str()), ("first", "second"));

        // A failed call gives its input back, so the next call of the tool does not inherit it.
        feed(&mut r, 3.0, r#"{"event":"tool_start","node":"dev","tool":"bash","id":"x","input":"boom"}"#);
        feed(&mut r, 3.1, r#"{"event":"tool_error","node":"dev","tool":"bash","id":"x","ms":5,"message":"failed"}"#);
        feed(&mut r, 4.0, r#"{"event":"tool_start","node":"dev","tool":"bash","id":"y","input":"fine"}"#);
        feed(&mut r, 4.1, r#"{"event":"tool_end","node":"dev","tool":"bash","id":"y","ms":5,"output":"ok"}"#);
        assert_eq!(tool_lines(&r).last().map(|t| t.1.clone()).as_deref(), Some("fine"));
        assert!(r.pending.is_empty());
    }

    #[test]
    fn every_return_of_every_node_is_kept_for_the_result_tab() {
        let mut r = RunState::new();
        r.started = Some(1.0);
        feed(&mut r, 1.0, r#"{"event":"node_start","node":"dev"}"#);
        feed(&mut r, 2.0, r#"{"event":"update","node":"dev","update":{"dev_summary":"first\nreport"}}"#);
        feed(&mut r, 3.0, r#"{"event":"node_start","node":"test"}"#);
        feed(&mut r, 4.0, r#"{"event":"update","node":"test","update":{"test_report":"ok"}}"#);
        feed(&mut r, 5.0, r#"{"event":"node_start","node":"dev"}"#);
        feed(&mut r, 6.0, r#"{"event":"update","node":"dev","update":{"dev_summary":"second"}}"#);
        let got: Vec<(&str, u32)> = r.results.iter().map(|x| (x.node.as_str(), x.iteration)).collect();
        assert_eq!(got, [("dev", 1), ("test", 1), ("dev", 2)]);
        assert!(r.results[0].text.contains("first\n    report") && r.results[0].json.contains("first\\nreport"));
        r.reset();
        assert!(r.results.is_empty());
    }

    #[test]
    fn badge_tooltip_renders_for_finished_looping_and_paused_nodes() {
        let mut r = RunState::new();
        r.node_count.insert("developer".into(), 3);
        r.node_preview.insert("developer".into(), vec![("dev_summary".into(), "Fixed the bug.".into())]);
        r.node_count.insert("quiet".into(), 1);
        r.prompt = "Approve the draft?".into();
        r.activity.insert("busy".into(), Activity { node_since: 1.0, what: "calling gpt-x".into(), what_since: 2.0 });
        r.node_err.insert("broken".into(), "ValueError: boom".into());
        r.node_stats.insert("developer".into(), NodeStats { last_ms: Some(1200), llm_calls: 2, tool_calls: 1, tokens_in: 100, tokens_out: 40 });
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0))), ..Default::default() }, |ui| {
            r.badge_tooltip(ui, "Developer", "developer", NodeRun::Done, 5.0);
            r.badge_tooltip(ui, "Quiet", "quiet", NodeRun::Done, 5.0); // no preview: says so
            r.badge_tooltip(ui, "Approve", "approve", NodeRun::Waiting, 5.0);
            r.badge_tooltip(ui, "Busy", "busy", NodeRun::Running, 5.0);
            r.badge_tooltip(ui, "Broken", "broken", NodeRun::Failed, 5.0);
        });
        out.textures_delta.clear();
    }
}
