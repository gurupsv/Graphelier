//! Running a workflow: run state, event handling and the "Run" tab (input, live log, human replies).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use egui::{RichText, Ui};

use crate::app::{App, Tab};
use crate::export;
use crate::history::{self, Recorder};
use crate::json::{self, Value};
use crate::brand;
use crate::model::PROJECT_DIR_VAR;

pub(crate) const SHARED_FILE_VAR: &str = "LLM_SHARED_PROMPT_FILE";
use crate::runner::{Handle, Msg};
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
    /// (input, cached) tokens of the node's latest model calls, newest last (at most `CACHE_WINDOW`).
    pub recent_cache: Vec<(u64, u64)>,
}

/// How many recent model calls of a node `RunState::cache_collapse` looks at.
const CACHE_WINDOW: usize = 8;
/// The end of a streamed reply that the Run tab keeps (characters); the whole answer comes with `llm_end`.
const STREAM_KEEP: usize = 4000;
/// Calls in a row that must miss the cache before `cache_collapse` reports it.
const CACHE_MISSES: usize = 3;
/// A call reads at least this many input tokens before its cache misses matter.
const CACHE_MIN_INPUT: u64 = 20_000;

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
    /// Model calls: how much of the prompt the provider read from its cache.
    pub cached: u64,
}

/// A tool call that keeps repeating in one node.
#[derive(Clone, Debug, PartialEq)]
pub struct LoopAlert {
    pub node: String,
    pub tool: String,
    pub count: u32,
    sig: CallSig,
}

/// Similar calls within this many of a node's latest tool calls count as repeats.
const LOOP_WINDOW: usize = 8;
/// The hint appears at this many repeats.
pub const LOOP_ALERT_AT: u32 = 4;

/// Where a tool call's input waits for its end: under the runner's run id when it sends one, otherwise
/// under node and tool name (then calls to one tool pair up first-in-first-out).
fn tool_key(node: &str, tool: &str, id: &str) -> String {
    if id.is_empty() { format!("{node}\u{0}tool\u{0}{tool}") } else { format!("tool\u{0}{id}") }
}

/// What one finished tool call looked like, for spotting repeats.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CallSig {
    /// Tool and input, up to spacing.
    exact: u64,
    /// Tool and input, also up to numbers and the names of temporary files.
    loose: u64,
    /// The result, up to the same.
    output: u64,
}

impl CallSig {
    fn new(tool: &str, input: &str, output: &str) -> CallSig {
        let spaced = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
        let loose = |s: &str| fold_numbers(&fold_temp_names(&spaced(s)));
        CallSig { exact: hash(&(tool, spaced(input))), loose: hash(&(tool, loose(input))), output: hash(&loose(output)) }
    }

    /// The same call again, or nearly the same call that brought back the same result. A nearly equal input alone is
    /// not enough: reading other lines of a file differs only in numbers.
    fn repeats(&self, other: &CallSig) -> bool {
        self.exact == other.exact || (self.loose == other.loose && self.output == other.output)
    }
}

fn hash(value: &impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

/// Every run of digits becomes `#`.
fn fold_numbers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_digits = false;
    for c in text.chars() {
        if !c.is_ascii_digit() {
            out.push(c);
        } else if !in_digits {
            out.push('#');
        }
        in_digits = c.is_ascii_digit();
    }
    out
}

/// The path below a temporary folder becomes `*`: a model that repeats itself often writes to a new file each time.
fn fold_temp_names(text: &str) -> String {
    const ROOTS: [&str; 3] = ["/tmp/", "$TMPDIR/", "${TMPDIR}/"];
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((at, len)) = ROOTS.iter().filter_map(|r| rest.find(r).map(|at| (at, r.len()))).min() {
        out.push_str(&rest[..at + len]);
        out.push('*');
        let name = &rest[at + len..];
        rest = &name[name.find(|c: char| c.is_whitespace() || "\"'\\;|&<>()".contains(c)).unwrap_or(name.len())..];
    }
    out.push_str(rest);
    out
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
    /// The system and user prompts a node's model was given (once per execution; `detail` = system, `body` = user).
    Prompt,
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

/// A model or tool call that has started and not ended.
#[derive(Clone, Debug, PartialEq)]
pub struct InFlight {
    pub node: String,
    pub tool: bool,
    /// The tool's or the model's name.
    pub name: String,
    /// The tool's input, or the last message sent to the model.
    pub input: String,
    pub at: f64,
    /// The tool's run id; for a model call, the `ask_*` call it runs under.
    pub id: String,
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
    /// Tools: the call's run id.
    pub id: String,
    /// Tools: size of the whole result. Model calls: old tool results replaced in what was sent.
    pub chars: u64,
    pub cleared: u64,
    /// Inside a sub-agent: its ident, and the `id` of the `ask_*` call that runs it.
    pub agent: String,
    pub via: String,
}

impl RunLine {
    pub fn new(kind: LineKind, title: impl Into<String>, body: impl Into<String>, detail: impl Into<String>, at: f64, node: impl Into<String>, group: Option<usize>) -> Self {
        Self { kind, title: title.into(), body: body.into(), detail: detail.into(), at, node: node.into(), group, call: CallInfo::default() }
    }
}

fn kind_name(k: LineKind) -> &'static str {
    match k {
        LineKind::Waiting => "waiting",
        LineKind::Error => "error",
        LineKind::Log => "log",
        _ => "info",
    }
}

fn kind_from(s: &str) -> LineKind {
    match s {
        "waiting" => LineKind::Waiting,
        "error" => LineKind::Error,
        "log" => LineKind::Log,
        _ => LineKind::Info,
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
    /// When it stopped to wait for a person; the rest of its time, up to `end`, is waiting.
    pub waits_from: Option<f64>,
    pub state: GroupState,
    pub llm: u32,
    pub tools: u32,
    pub tokens_in: u64,
    pub tokens_out: u64,
    /// What the user chose with the header; `None` follows `LogGroup::default_open`.
    pub open: Option<bool>,
    /// One line shown in the header: for the intro block, the run mode.
    pub summary: String,
    /// The runner's saved state from just before this execution started: what a retry from here continues from.
    pub checkpoint: Option<String>,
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
    /// Who ran when: a bar per node execution and per model / tool call.
    Timeline,
    Result,
    /// This run against one chosen from the history.
    Compare,
}

/// Set for the runner only, from the graph (not a setting of the user's).
const PII_REDACT_VAR: &str = "GRAPHLR_PII_REDACT";

/// Whether the runner of a run with these variables removes personal data from what it reports: it reads these two,
/// from the variables it is given or from the shell (`Scrubber.from_environment` in `graphelier_run.py`).
fn removes_personal_data(env: &[(String, String)], shell: impl Fn(&str) -> Option<String>) -> bool {
    [PII_REDACT_VAR, "LLM_PII_TYPES"].iter().any(|name| {
        let given = env.iter().find(|(k, _)| brand::same_var(k, name)).map(|(_, v)| v.clone());
        given.or_else(|| shell(name)).is_some_and(|v| !v.trim().is_empty())
    })
}

/// One tool call that waits for approval.
#[derive(Clone, Debug)]
pub struct ApprovalCall {
    pub name: String,
    /// The arguments as compact JSON.
    pub args: String,
    /// `None` until the person chose.
    pub approve: Option<bool>,
}

pub struct RunState {
    /// The reply of the model call each node is waiting for, as far as it has arrived (`llm_token`); the finished
    /// answer is the `llm_end` line. Not saved: a saved run shows the answers.
    pub streaming: HashMap<String, String>,
    /// Initial graph state as JSON text.
    pub input: String,
    /// While true the input follows the state schema; typing in it turns this off.
    pub input_auto: bool,
    pub python: String,
    /// Use an offline fake chat model (no API key, no network).
    pub mock: bool,
    pub lines: Vec<RunLine>,
    /// Old lines were dropped from `lines` to keep a very long run responsive.
    pub dropped: bool,
    /// Model and tool calls that started and have not ended.
    pub in_flight: Vec<InFlight>,
    pub status: RunStatus,
    /// Text the user types to answer a human-input node.
    pub reply: String,
    pub prompt: String,
    /// The tool calls a waiting approval asks about: each name, its arguments, and what was chosen for it.
    pub calls: Vec<ApprovalCall>,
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
    /// UI clock minus the runner's own clock (its events' `t`), learned from the first event that has one.
    /// With it a line is stamped with when the runner produced the event, not when this frame read it.
    pub clock_offset: Option<f64>,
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
    /// Prompt and result lines the user folded or unfolded (by line index); they are open until then.
    pub line_open: HashMap<usize, bool>,
    /// Groups whose earlier turns the user unfolded.
    pub turns_all: std::collections::HashSet<usize>,
    /// Keep the log scrolled to the newest line.
    pub follow: bool,
    pub view: RunView,
    /// Width of the chat pane as dragged; `None` takes its share of the window.
    pub split: Option<f32>,
    /// *Focus chat*: the chat has the whole tab, without the log and the figures (kept between runs).
    pub chat_focus: bool,
    pub input_open: bool,
    // ---- chat pane (see `runchat.rs`; kept between runs) ----
    /// Earlier runs of this session, oldest first.
    pub chat: Vec<crate::runreport::ChatTurn>,
    /// The request being typed.
    pub draft: String,
    /// The last request the chat sent (key, text): laid over the defaults while the input follows the schema.
    pub sent: Option<(String, String)>,
    /// The requests sent from the chat, as typed, newest last (memory only: Up in the empty box brings them back),
    /// and the one the box shows.
    pub typed: Vec<String>,
    pub recall: Option<usize>,
    /// The earlier exchanges that went with it: the state key and (request, answer) pairs.
    pub sent_memory: Option<(String, Vec<(String, String)>)>,
    /// How many of them the run on screen was given.
    pub memory_used: usize,
    pub history_open: bool,
    pub options_open: bool,
    // ---- chat: this run only ----
    /// The input state this run started with, scrubbed.
    pub run_input: String,
    /// The runner of this run removes personal data: what was typed goes to the history only as the runner gives it
    /// back.
    personal_data: bool,
    /// The input state as the runner gave it back, without that data: what the history keeps of a run like that.
    saved_input: String,
    /// The node this run was retried from.
    pub retried_from: Option<String>,
    /// A saved run that *Continue* made the one on screen: it ran with its own input, not the app's, so *Run again*
    /// is not offered for it.
    pub continued: bool,
    /// "Clear" took this run out of the transcript.
    pub turn_hidden: bool,
    /// What *Clear* emptied, until the next run: *Undo clear* puts it back.
    pub cleared: Option<Box<crate::runchat::Cleared>>,
    /// The chat has scrolled down to this run, and from then on follows its text.
    pub chat_followed: bool,
    /// The chat has jumped to the start of this run's answer (once: the reader scrolls from there).
    pub answer_shown: bool,
    /// The final output, worked out for the output key in the first field.
    pub answer_cache: Option<(String, Vec<crate::runreport::Answer>)>,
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
    loop_dismissed: Option<CallSig>,
    recent_calls: HashMap<String, std::collections::VecDeque<CallSig>>,
    /// Set by `apply_event` when a run must end (auto-stop); `poll` stops the process.
    stop_why: Option<String>,
    /// The log shows this node only (`None`: all of them).
    pub node_filter: Option<String>,
    // ---- history (see `history.rs`) ----
    /// Where this run is being saved; `None` when saving failed or the run has ended.
    rec: Option<Recorder>,
    /// The run was ended by Stop or auto-stop (as opposed to failing).
    pub stopped: bool,
    /// A saved run is on screen instead of a live one (its folder name and what it is called); `reset` ends it.
    pub viewing: Option<(String, String)>,
    /// The saved runs of this workflow, newest first.
    pub past: Vec<history::Past>,
    /// The folder `past` was read from, and what it was worked out from (saved project, imported source).
    pub past_key: Option<(Option<PathBuf>, bool, Option<String>)>,
    pub past_stale: bool,
    /// The run Compare measures this one against.
    pub baseline: Option<crate::runreport::Summary>,
    // ---- pause and retry (see `graphelier_runner.py`) ----
    /// Hold every run before each step (a run option, kept between runs).
    pub step_mode: bool,
    /// The runner can pause and retry (it says so in its `start` event).
    pub controls: bool,
    /// The run is held before its next step (status is `Waiting`).
    pub paused: bool,
    /// Pause was pressed and the run has not stopped yet.
    pub pause_asked: bool,
    /// Per node: the newest checkpoint announced before it.
    last_cp: HashMap<String, String>,
    /// The process of this run was started in mock mode (a retry runs in the same process).
    pub proc_mock: bool,
    /// Refreshed every frame: the run ended and its process is still there, so a node can be retried.
    pub retry_ok: bool,
}

impl RunState {
    pub fn new() -> Self {
        Self {
            streaming: HashMap::new(),
            input: String::new(),
            input_auto: true,
            python: String::new(), // empty = auto (`interp::resolve`)
            mock: true,
            lines: vec![],
            dropped: false,
            in_flight: vec![],
            status: RunStatus::Idle,
            reply: String::new(),
            calls: Vec::new(),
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
            clock_offset: None,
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
            line_open: HashMap::new(),
            turns_all: std::collections::HashSet::new(),
            follow: true,
            view: RunView::Log,
            split: None,
            chat_focus: false,
            input_open: false,
            chat: vec![],
            draft: String::new(),
            sent: None,
            typed: vec![],
            recall: None,
            sent_memory: None,
            memory_used: 0,
            history_open: false,
            options_open: false,
            run_input: String::new(),
            personal_data: false,
            saved_input: String::new(),
            retried_from: None,
            continued: false,
            turn_hidden: false,
            cleared: None,
            chat_followed: false,
            answer_shown: false,
            answer_cache: None,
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
            rec: None,
            stopped: false,
            viewing: None,
            past: vec![],
            past_key: None,
            past_stale: true,
            baseline: None,
            step_mode: false,
            controls: false,
            paused: false,
            pause_asked: false,
            last_cp: HashMap::new(),
            proc_mock: true,
            retry_ok: false,
        }
    }

    /// Forget everything about the previous run (not the settings).
    pub fn reset(&mut self) {
        self.streaming.clear();
        self.clock_offset = None;
        self.lines.clear();
        self.dropped = false;
        self.in_flight.clear();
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
        self.line_open.clear();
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
        self.rec = None;
        self.stopped = false;
        self.viewing = None;
        self.controls = false;
        self.paused = false;
        self.pause_asked = false;
        self.last_cp.clear();
        self.final_state = None;
        self.results.clear();
        self.final_json = None;
        self.run_input.clear();
        self.personal_data = false;
        self.saved_input.clear();
        self.retried_from = None;
        self.continued = false;
        self.turn_hidden = false;
        self.cleared = None;
        self.chat_followed = false;
        self.answer_shown = false;
        self.memory_used = 0;
        self.answer_cache = None;
        self.reply.clear();
        self.prompt.clear();
        self.calls.clear();
    }

    /// Nodes still marked running when the run ends or is stopped are no longer running.
    pub(crate) fn settle(&mut self, finished: bool) {
        self.activity.clear();
        self.in_flight.clear();
        self.paused = false;
        self.pause_asked = false;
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
            self.dropped = true;
        }
        self.lines.push(line);
    }

    /// A line that happened in `node`: inside its latest group when it has one, else a plain line that
    /// names the node.
    fn push_in_node(&mut self, node: &str, kind: LineKind, title: String, body: String, detail: String, at: f64) {
        self.push_call(node, kind, title, body, detail, at, CallInfo::default());
    }

    /// Like `push_in_node`, for a model or tool call, with its numbers. A sub-agent's line is named after it.
    #[allow(clippy::too_many_arguments)]
    fn push_call(&mut self, node: &str, kind: LineKind, title: String, body: String, detail: String, at: f64, call: CallInfo) {
        let title = if call.agent.is_empty() { title } else { format!("{} · {title}", call.agent) };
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
        self.groups.push(LogGroup { node: "Run started".into(), intro: true, iteration: 1, start: 0.0, end: Some(0.0), waits_from: None, state: GroupState::Done, llm: 0, tools: 0, tokens_in: 0, tokens_out: 0, open: None, summary: String::new(), checkpoint: None });
        self.intro = Some(gi);
        self.add(RunLine::new(LineKind::Node, "Run started", "", "", 0.0, "", Some(gi)));
        gi
    }

    /// A line inside "Run started" that Graphelier adds before the run begins (it is saved with the run).
    pub fn intro(&mut self, title: impl Into<String>, body: impl Into<String>) {
        let (title, body) = (title.into(), body.into());
        self.log_rec(history::rec_intro(&title, &body));
        self.push_intro(title, body);
    }

    /// A line inside "Run started".
    pub fn push_intro(&mut self, title: impl Into<String>, body: impl Into<String>) {
        let gi = self.intro_group();
        self.add(RunLine::new(LineKind::Info, title, body, "", 0.0, "", Some(gi)));
    }

    pub fn set_intro_summary(&mut self, summary: String) {
        self.log_rec(history::rec_summary(&summary));
        let gi = self.intro_group();
        self.groups[gi].summary = summary;
    }

    fn begin_group(&mut self, node: &str, at: f64) {
        let iteration = self.groups.iter().filter(|g| !g.intro && g.node == node).count() as u32 + 1;
        let gi = self.groups.len();
        self.groups.push(LogGroup { node: node.into(), intro: false, iteration, start: at, end: None, waits_from: None, state: GroupState::Running, llm: 0, tools: 0, tokens_in: 0, tokens_out: 0, open: None, summary: String::new(), checkpoint: self.last_cp.get(node).cloned() });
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
                ui.label(RichText::new("● Running").size(12.0).strong().semi(ui).color(pal().primary));
                ui.label(RichText::new(name).size(11.5).color(pal().muted));
                if let Some(a) = self.activity.get(ident) {
                    ui.add_space(3.0);
                    ui.label(RichText::new(format!("{} · {}", a.what, secs(now - a.what_since))).size(11.5).color(pal().ink));
                    kit::hint(ui, &format!("The node started {} ago.", secs(now - a.node_since)));
                }
                if times > 0 {
                    kit::hint(ui, &format!("Ran {times} time{} before.", if times == 1 { "" } else { "s" }));
                }
            }
            NodeRun::Failed => {
                ui.label(RichText::new("● Failed").size(12.0).strong().semi(ui).color(pal().danger));
                ui.label(RichText::new(name).size(11.5).color(pal().muted));
                if let Some(m) = self.node_err.get(ident) {
                    ui.add_space(3.0);
                    ui.label(RichText::new(shorten(m, 500)).size(11.5).color(pal().ink));
                }
                ui.add_space(4.0);
                kit::hint(ui, "The traceback is in the Run tab.");
            }
            NodeRun::Done => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("● Finished").size(12.0).strong().semi(ui).color(pal().success));
                    let n = if times > 1 { format!("{name} · ran {times} times") } else { name.to_string() };
                    ui.label(RichText::new(n).size(11.5).color(pal().muted));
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
                    ui.label(RichText::new(k).monospace().size(10.5).color(pal().primary));
                    ui.label(RichText::new(v).size(11.5).color(pal().ink));
                }
                if times > 1 {
                    ui.add_space(3.0);
                    kit::hint(ui, "Showing its latest run.");
                }
                ui.add_space(4.0);
                kit::hint(ui, "Select the node and open “Run data” for the full output.");
            }
            NodeRun::Waiting => {
                ui.label(RichText::new("● Paused").size(12.0).strong().semi(ui).color(pal().glyph_amber));
                ui.label(RichText::new(name).size(11.5).color(pal().muted));
                if !self.prompt.is_empty() {
                    ui.add_space(3.0);
                    ui.label(RichText::new(shorten(&self.prompt, 400)).size(11.5).color(pal().ink));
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
                Msg::Log(l) => r.note(LineKind::Log, "", l, now),
                Msg::Exit(code) => r.process_exited(now, code),
                Msg::Event(e) => r.ingest(&e, now),
            }
        }
        if let Some(why) = self.stop_why.take() {
            self.stop(now, &why);
        }
        if finished_process {
            self.handle = None;
        }
        self.seal();
        self.retry_ok = self.can_retry();
        self.active()
    }

    /// One event line from the runner (see the top of `tools/graphelier_runner.py`). Unknown events and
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
            "start" => {
                r.controls = e.b("controls");
                // Only of a run that removes personal data. A saved run has nothing else to show as its request.
                if let Some(input) = e.get("input") {
                    r.saved_input = json::to_string_pretty(input);
                    if r.run_input.is_empty() {
                        r.input = r.saved_input.clone();
                        r.run_input = r.saved_input.clone();
                    }
                }
                r.push_intro("Running", format!("graph `{}`", e.s("graph")));
            }
            "custom" => {
                // what a node published with get_stream_writer(); the runner names the node. A runner that does not
                // (or a publisher it could not see) leaves it to the one that is running: none or several, no node.
                let data = e.get("data").cloned().unwrap_or(Value::Null);
                let owner = match (node.is_empty(), r.activity.len()) {
                    (false, _) => node.clone(),
                    (true, 1) => r.activity.keys().next().cloned().unwrap_or_default(),
                    _ => String::new(),
                };
                // the title is one line: structured data is written without line breaks there, or it would only say `{`
                let (text, first) = match &data {
                    Value::Str(s) => (s.clone(), s.lines().next().unwrap_or("").trim().to_string()),
                    other => (json::to_string_readable(other), json::to_string(other)),
                };
                let title = if first.chars().count() > 90 { format!("event · {}…", first.chars().take(90).collect::<String>()) } else { format!("event · {first}") };
                r.push_in_node(&owner, LineKind::Info, title, shorten(&text, 6000), String::new(), at);
            }
            "checkpoint" => {
                let id = e.s("id");
                if !id.is_empty() {
                    for n in e.get("next").map_or(&[][..], Value::arr).iter().filter_map(Value::str) {
                        r.last_cp.insert(n.to_string(), id.clone());
                    }
                }
            }
            "paused" => {
                let next: Vec<String> = e.get("next").map_or(&[][..], Value::arr).iter().filter_map(|v| v.str().map(str::to_string)).collect();
                for n in &next {
                    r.node_run.insert(n.clone(), NodeRun::Waiting);
                    r.activity.remove(n);
                }
                r.paused = true;
                r.pause_asked = false;
                r.status = RunStatus::Waiting;
                r.prompt = format!("Paused before: {}. Continue runs on, Step runs one step and pauses again.", next.join(", "));
                let state = e.get("state").map(json::to_string_readable).unwrap_or_default();
                let body = format!("{}\n\nState so far:\n{}", r.prompt, shorten(state.trim_end(), 3000));
                r.push_at(LineKind::Waiting, "Paused", body, "", at);
            }
            "restart" => {
                let state = e.get("state").map(json::to_string_readable).unwrap_or_default();
                r.push_intro("State at the start", shorten(state.trim_end(), 3000));
            }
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
            // the nodes of a subgraph, reported under the node that runs it
            "step_start" if !node.is_empty() => r.set_what(&node, format!("step {}", e.s("name")), now),
            "step_end" if !node.is_empty() => {
                r.push_in_node(&node, LineKind::Update, format!("step · {}{took}", e.s("name")), e.s("output"), String::new(), at);
            }
            "step_error" if !node.is_empty() => {
                r.push_in_node(&node, LineKind::Error, format!("step · {} failed{took}", e.s("name")), e.s("message"), String::new(), at);
            }
            "llm_token" => {
                // cleaned again as a whole: a secret split over two pieces is hidden once both have arrived
                let joined = format!("{}{}", r.streaming.get(&node).map_or("", String::as_str), e.s("text"));
                let cleaned = r.scrub.clean(&joined);
                let s = r.streaming.entry(node.clone()).or_default();
                *s = cleaned;
                if s.len() > STREAM_KEEP {
                    let cut = s.len() - STREAM_KEEP;
                    let cut = (cut..s.len()).find(|&i| s.is_char_boundary(i)).unwrap_or(s.len());
                    s.replace_range(..cut, "…");
                }
                r.set_what(&node, "model is writing".into(), now);
            }
            "llm_start" => {
                r.streaming.remove(&node);
                let model = e.s("model");
                let what = if model.is_empty() { "calling the model".to_string() } else { format!("calling {model}") };
                r.set_what(&node, what, now);
                let (agent, via) = (e.s("agent"), e.s("via"));
                r.pending.entry(format!("{node}\u{0}llm{via}")).or_default().push_back(e.s("prompt"));
                r.in_flight.push(InFlight { node: node.clone(), tool: false, name: model.clone(), input: e.s("prompt"), at, id: via.clone() });
                let (system, user) = (e.s("system"), e.s("user"));
                if !node.is_empty() && !(system.is_empty() && user.is_empty()) {
                    let call = CallInfo { agent, via, ..CallInfo::default() };
                    r.push_call(&node, LineKind::Prompt, "prompts given to the model".to_string(), user, system, at, call);
                }
            }
            "llm_end" => {
                r.landed(&node, false, &e.s("via"));
                r.streaming.remove(&node);
                let model = e.s("model");
                let (tin, tout) = (e.f("input_tokens", 0.0) as u64, e.f("output_tokens", 0.0) as u64);
                let (cached, reasoning) = (e.f("cached_tokens", 0.0) as u64, e.f("reasoning_tokens", 0.0) as u64);
                r.tok.input += tin;
                r.tok.cached += cached.min(tin);
                r.tok.output += tout;
                r.tok.reasoning += reasoning.min(tout);
                r.model_ms += ms.unwrap_or(0);
                r.record(CallPoint { llm: true, ms: ms.unwrap_or(0), tokens_in: tin, cached: cached.min(tin) });
                let st = r.node_stats.entry(node.clone()).or_default();
                st.llm_calls += 1;
                st.tokens_in += tin;
                st.tokens_out += tout;
                // a sub-agent starts cold every time: it says nothing about the node's own cache
                if e.s("via").is_empty() {
                    st.recent_cache.push((tin, cached.min(tin)));
                }
                if st.recent_cache.len() > CACHE_WINDOW {
                    st.recent_cache.remove(0);
                }
                if let Some(g) = r.group_of(&node) {
                    g.llm += 1;
                    g.tokens_in += tin;
                    g.tokens_out += tout;
                }
                r.set_what(&node, "running".into(), now);
                let prompt = r.take_pending(&format!("{node}\u{0}llm{}", e.s("via")));
                let mut title = format!("model{}", if model.is_empty() { String::new() } else { format!(" {model}") });
                title.push_str(&took);
                if tin + tout > 0 {
                    title.push_str(&format!(" · {} in / {} out tokens", crate::runlog::tokens(tin), crate::runlog::tokens(tout)));
                }
                if tin > 0 && e.get("cached_tokens").is_some() {
                    title.push_str(&format!(" · {}% cached", cached.min(tin) * 100 / tin));
                }
                let cleared = e.f("cleared", 0.0) as u64;
                if cleared > 0 {
                    title.push_str(&format!(" · {cleared} old tool result{} cleared", if cleared == 1 { "" } else { "s" }));
                }
                let calls: Vec<String> = e.get("tool_calls").map_or(&[][..], Value::arr).iter().filter_map(|v| v.str().map(str::to_string)).collect();
                let mut body = e.s("text");
                if !calls.is_empty() {
                    if !body.is_empty() {
                        body.push('\n');
                    }
                    body.push_str(&format!("→ calls {}", calls.join(", ")));
                }
                let call = CallInfo { ms, tokens_in: tin, tokens_out: tout, name: model, cached, reasoning, cleared, agent: e.s("agent"), via: e.s("via"), ..CallInfo::default() };
                r.push_call(&node, LineKind::Llm, title, body, prompt, at, call);
            }
            "tool_start" => {
                let tool = e.s("tool");
                r.set_what(&node, format!("tool {tool}"), now);
                let key = tool_key(&node, &tool, &e.s("id"));
                r.pending.entry(key).or_default().push_back(e.s("input"));
                r.in_flight.push(InFlight { node: node.clone(), tool: true, name: tool.clone(), input: e.s("input"), at, id: e.s("id") });
            }
            "tool_end" => {
                let tool = e.s("tool");
                r.landed(&node, true, &e.s("id"));
                r.node_stats.entry(node.clone()).or_default().tool_calls += 1;
                if let Some(g) = r.group_of(&node) {
                    g.tools += 1;
                }
                r.set_what(&node, "running".into(), now);
                let input = r.take_pending(&tool_key(&node, &tool, &e.s("id")));
                r.tool_ms += ms.unwrap_or(0);
                r.record(CallPoint { llm: false, ms: ms.unwrap_or(0), tokens_in: 0, cached: 0 });
                let repeat = r.note_call(&node, &e.s("via"), &tool, &input, &e.s("output"));
                let call = CallInfo { ms, name: tool.clone(), repeat, id: e.s("id"), agent: e.s("agent"), via: e.s("via"), ..CallInfo::default() };
                // `chars` is the size of the whole result (what the model read); the event text is only its start.
                let chars = e.f("chars", 0.0) as u64;
                let call = CallInfo { chars, ..call };
                let size = if e.b("truncated") { format!(" · {} chars, start shown", crate::runlog::tokens(chars)) } else { String::new() };
                r.push_call(&node, LineKind::Tool, format!("{tool}{took}{size}"), e.s("output"), input, at, call);
            }
            ev @ ("llm_error" | "tool_error") => {
                if ev == "llm_error" {
                    r.streaming.remove(&node);
                }
                r.set_what(&node, "running".into(), now);
                r.landed(&node, ev == "tool_error", &e.s(if ev == "llm_error" { "via" } else { "id" }));
                let what = if ev == "llm_error" {
                    r.take_pending(&format!("{node}\u{0}llm{}", e.s("via")));
                    "model call".to_string()
                } else {
                    r.take_pending(&tool_key(&node, &e.s("tool"), &e.s("id")));
                    format!("tool {}", e.s("tool"))
                };
                let id = if ev == "tool_error" { e.s("id") } else { String::new() };
                let call = CallInfo { id, agent: e.s("agent"), via: e.s("via"), ..CallInfo::default() };
                r.push_call(&node, LineKind::Error, format!("{what} failed{took}"), e.s("message"), String::new(), at, call);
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
                r.push_in_node(&node, LineKind::Update, format!("result{took}"), pretty, String::new(), at);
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
                            g.waits_from = Some(at);
                        }
                    }
                }
                r.prompt = if is_bp {
                    format!("Paused before: {}. Press Continue to go on.", next.join(", "))
                } else {
                    e.get("value").map(plain).unwrap_or_default()
                };
                r.calls = e.get("calls").map_or(&[][..], Value::arr).iter().map(|c| ApprovalCall { name: c.s("name"), args: c.get("args").map(json::to_string).unwrap_or_default(), approve: None }).collect();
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

    /// A call ended: forget the oldest one in flight that matches.
    fn landed(&mut self, node: &str, tool: bool, id: &str) {
        if let Some(i) = self.in_flight.iter().position(|c| c.node == node && c.tool == tool && c.id == id) {
            self.in_flight.remove(i);
        }
    }

    fn record(&mut self, p: CallPoint) {
        if self.history.len() >= 5000 {
            self.history.drain(..1000);
        }
        self.history.push(p);
    }

    /// Remember a tool call of `node` and count how many similar ones it made lately. At `LOOP_ALERT_AT` the
    /// hint is raised, and at the user's limit (`loop_stop`) the run is ended.
    fn note_call(&mut self, node: &str, via: &str, tool: &str, input: &str, output: &str) -> u32 {
        let sig = CallSig::new(tool, input, output);
        let recent = self.recent_calls.entry(format!("{node}{via}")).or_default();
        recent.push_back(sig);
        if recent.len() > 64 {
            recent.pop_front();
        }
        let window = LOOP_WINDOW.max(self.loop_stop as usize + 2);
        let count = recent.iter().rev().take(window).filter(|s| sig.repeats(s)).count() as u32;
        if count >= LOOP_ALERT_AT && !self.loop_dismissed.is_some_and(|d| sig.repeats(&d)) {
            self.loop_alert = Some(LoopAlert { node: node.to_string(), tool: tool.to_string(), count, sig });
        }
        if self.loop_stop > 0 && count >= self.loop_stop && self.stop_why.is_none() {
            self.stop_why = Some(format!("Stopped automatically: {node} made {count} similar {tool} calls. Change or turn off \"Auto-stop\" under Run options."));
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
        (total > 0.0).then_some((self.model_ms as f64 / total, self.tool_ms as f64 / total))
    }

    /// Average model call in seconds, if there was one.
    pub fn avg_model_secs(&self) -> Option<f64> {
        let n = self.history.iter().filter(|p| p.llm).count();
        (n > 0).then_some(self.model_ms as f64 / n as f64 / 1000.0)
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

    /// A node whose prompt cache stopped matching: its latest `CACHE_MISSES` model calls each read at least
    /// `CACHE_MIN_INPUT` tokens with under a fifth of them cached, while an earlier call of the same node in the
    /// window had at least half cached. Returns the node and the average uncached input of those calls.
    pub fn cache_collapse(&self) -> Option<(String, u64)> {
        let mut nodes: Vec<&String> = self.node_stats.keys().collect();
        nodes.sort();
        nodes.into_iter().find_map(|n| {
            let r = &self.node_stats[n].recent_cache;
            if r.len() <= CACHE_MISSES {
                return None;
            }
            let (before, last) = r.split_at(r.len() - CACHE_MISSES);
            let missing = last.iter().all(|&(tin, c)| tin >= CACHE_MIN_INPUT && c * 5 < tin);
            let was_hit = before.iter().any(|&(tin, c)| tin >= CACHE_MIN_INPUT && c * 2 >= tin);
            (missing && was_hit).then(|| (n.clone(), last.iter().map(|&(tin, c)| tin - c).sum::<u64>() / CACHE_MISSES as u64))
        })
    }

    /// Hide the loop hint for this repeat (it comes back if a different call starts repeating).
    pub fn dismiss_loop_alert(&mut self) {
        self.loop_dismissed = self.loop_alert.take().map(|a| a.sig);
    }

    /// One event line from the runner: secrets are removed first, then it is saved and applied.
    pub fn ingest(&mut self, e: &Value, now: f64) {
        let now = self.event_time(e, now);
        let clean = self.scrub.event(e);
        let t = self.t_of(now);
        // streamed text is transient: the finished answer is in `llm_end`, so saved runs stay small
        if clean.s("event") != "llm_token" {
            self.log_rec(history::rec_event(t, &clean));
        }
        self.apply_event(&clean, now);
    }

    /// Empty the Run tab again (a saved run on screen is closed). The settings stay.
    pub fn clear_view(&mut self) {
        self.reset();
        self.status = RunStatus::Idle;
        self.started = None;
        self.finished = None;
        self.view = RunView::Log;
    }

    /// When an event happened on the UI clock. The runner stamps events with `t` (seconds on its own clock);
    /// the first one fixes the offset between the two clocks. Reading the pipe late (window hidden, Mac asleep)
    /// then no longer squashes a whole stretch of work into one instant: every node used to show 0 s and the
    /// stretch ended up all at one timestamp. Events without `t` (older runner) keep the time they were read.
    fn event_time(&mut self, e: &Value, now: f64) -> f64 {
        let t = e.f("t", -1.0);
        let Some(started) = self.started else { return now };
        if t < 0.0 {
            return now;
        }
        let offset = *self.clock_offset.get_or_insert(now - started - t);
        (started + offset + t).min(now)
    }

    /// Seconds since the run started.
    fn t_of(&self, now: f64) -> f64 {
        now - self.started.unwrap_or(now)
    }

    /// Save one record of the run (nothing when it is not being saved).
    fn log_rec(&mut self, v: Value) {
        let Some(rec) = self.rec.as_mut() else { return };
        let was_full = rec.truncated;
        rec.write(&v);
        if rec.truncated && !was_full {
            self.push(LineKind::Info, "Run history", "This run is larger than 64 MB: from here on the saved copy keeps every step with its long texts cut.");
        }
    }

    /// A line of text that is only added to the log (program output, a note), cleaned of secrets and saved.
    fn note(&mut self, kind: LineKind, title: &str, body: String, now: f64) {
        let body = self.scrub.clean(&body);
        let t = self.t_of(now);
        self.log_rec(history::rec_note(t, kind_name(kind), title, &body));
        self.push(kind, title, body);
    }

    /// "You replied": the log shows what was typed. The saved copy of a run that removes personal data leaves it out,
    /// since only the runner can find that data.
    fn note_reply(&mut self, shown: String, now: f64) {
        if !self.personal_data {
            return self.note(LineKind::Info, "You replied", shown, now);
        }
        let t = self.t_of(now);
        self.log_rec(history::rec_note(t, kind_name(LineKind::Info), "You replied", "(not saved: this workflow removes personal data)"));
        let shown = self.scrub.clean(&shown);
        self.push(LineKind::Info, "You replied", shown);
    }

    /// The Python process ended. If the run was still going that is a failure.
    fn process_exited(&mut self, now: f64, code: Option<i32>) {
        let t = self.t_of(now);
        self.log_rec(history::rec_exit(t, code));
        if self.active() {
            self.status = RunStatus::Failed;
            self.finished = Some(now);
            self.settle(false);
            self.push(LineKind::Error, "Exited", format!("The Python process ended unexpectedly (exit code {})", code.map_or("?".into(), |c| c.to_string())));
        }
    }

    /// The user answered (or released a breakpoint): the waiting node goes on.
    fn resume(&mut self, now: f64) {
        self.calls.clear();
        let at = self.t_of(now);
        self.log_rec(history::rec_reply(at));
        self.status = RunStatus::Running;
        let was_paused = std::mem::take(&mut self.paused);
        self.pause_asked = false;
        for g in &mut self.groups {
            if g.state == GroupState::Waiting {
                g.state = GroupState::Done; // the node starts again (a new group) when the run resumes
                g.end.get_or_insert(at);
            }
        }
        if was_paused {
            self.node_run.retain(|_, v| *v != NodeRun::Waiting); // held before they started: nothing ran yet
        }
        for v in self.node_run.values_mut() {
            if *v == NodeRun::Waiting {
                *v = NodeRun::Done;
            }
        }
    }

    /// Ask the runner to hold before its next step (a node that is running now finishes first).
    /// The saved run the live process is still writing, if any (it must not be deleted).
    pub fn recording_id(&self) -> Option<&str> {
        self.rec.as_ref().map(|r| r.id.as_str())
    }

    pub fn pause_now(&mut self, now: f64) {
        if self.status != RunStatus::Running || !self.controls || self.pause_asked {
            return;
        }
        if let Some(h) = self.handle.as_mut() {
            h.control(&json::obj(vec![("cmd", json::string("pause"))]));
            self.pause_asked = true;
            self.note(LineKind::Info, "Pause requested", "The run holds before its next step; a node that is running now finishes first.".to_string(), now);
        }
    }

    /// Release a held run: `step` lets one step run and holds again, otherwise the run goes on freely.
    pub fn go_on(&mut self, step: bool, now: f64) {
        if !self.paused {
            return;
        }
        if let Some(h) = self.handle.as_mut() {
            h.control(&json::obj(vec![("cmd", json::string("resume")), ("step", Value::Bool(step))]));
        }
        self.note(LineKind::Info, if step { "You stepped" } else { "You continued" }, if step { "one step, then it pauses again".to_string() } else { "the run goes on".to_string() }, now);
        self.resume(now);
    }

    /// A finished or failed run whose process is still there can be run again from one of its steps.
    pub fn can_retry(&mut self) -> bool {
        self.controls && self.viewing.is_none() && !self.stopped && matches!(self.status, RunStatus::Finished | RunStatus::Failed) && self.handle.as_mut().is_some_and(Handle::alive)
    }

    /// The run is over: write its summary next to the saved lines and refresh the history list.
    fn seal(&mut self) {
        if self.active() || self.status == RunStatus::Idle {
            return;
        }
        let Some(rec) = self.rec.take() else { return };
        let (llm_calls, tool_calls, tokens_in, tokens_out) = self.totals();
        let outcome = match self.status {
            RunStatus::Finished => history::Outcome::Finished,
            _ if self.stopped => history::Outcome::Stopped,
            _ => history::Outcome::Failed,
        };
        let seconds = self.finished.zip(self.started).map_or(0.0, |(f, s)| (f - s).max(0.0));
        rec.write_meta(&history::Meta { id: rec.id.clone(), workflow: rec.workflow.clone(), mock: rec.mock, unix: rec.unix, outcome, seconds, llm_calls, tool_calls, tokens_in, tokens_out, tokens_cached: self.tok.cached, profile: rec.profile.clone() });
        self.past_stale = true;
    }

    /// Rebuild a saved run from its file (see `history.rs`). A run that was cut off (Graphelier closed) ends as failed.
    pub fn replay(text: &str) -> Result<RunState, String> {
        let mut r = RunState::new();
        r.started = Some(0.0);
        r.status = RunStatus::Running;
        let mut last = 0.0_f64;
        let mut head = false;
        for (i, line) in text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
            let v = json::parse(line).map_err(|e| format!("line {}: {e}", i + 1))?;
            let t = v.f("t", last);
            last = last.max(t);
            match v.s("k").as_str() {
                "head" => {
                    head = true;
                    r.mock = v.b("mock");
                    r.input = v.s("input");
                    r.run_input = r.input.clone();
                    r.input_auto = false;
                }
                "ev" => {
                    if let Some(e) = v.get("e") {
                        r.apply_event(e, t);
                    }
                }
                "intro" => r.push_intro(v.s("title"), v.s("body")),
                "summary" => r.set_intro_summary(v.s("text")),
                "note" => r.push(kind_from(&v.s("kind")), v.s("title"), v.s("body")),
                "reply" => r.resume(t),
                "stop" => {
                    r.stopped = true;
                    r.stop(t, &v.s("why"));
                }
                "exit" => r.process_exited(t, v.get("code").and_then(Value::num).map(|c| c as i32)),
                _ => {}
            }
        }
        if !head {
            return Err("this isn't a Graphelier run file".to_string());
        }
        if r.active() {
            r.status = RunStatus::Failed;
            r.finished = Some(last);
            r.settle(false);
            r.push(LineKind::Error, "Interrupted", "This run has no end: Graphelier was closed before it finished.");
        }
        r.finished.get_or_insert(last);
        Ok(r)
    }

    /// Take over the settings and the history of `old` (what belongs to the app, not to a run), so that a
    /// replayed run can take its place on screen.
    pub fn keep_settings_of(&mut self, old: &mut RunState) {
        self.input = std::mem::take(&mut old.input);
        self.input_auto = old.input_auto;
        self.python = std::mem::take(&mut old.python);
        self.mock = old.mock;
        self.filter = old.filter;
        self.search = std::mem::take(&mut old.search);
        self.wrap = old.wrap;
        self.follow = old.follow;
        self.view = old.view;
        self.split = old.split;
        self.chat_focus = old.chat_focus;
        self.input_open = old.input_open;
        self.chat = std::mem::take(&mut old.chat);
        self.draft = std::mem::take(&mut old.draft);
        self.sent = old.sent.take();
        self.typed = std::mem::take(&mut old.typed);
        self.sent_memory = old.sent_memory.take();
        self.history_open = old.history_open;
        self.options_open = old.options_open;
        self.loop_stop = old.loop_stop;
        self.responses_api = old.responses_api;
        self.step_mode = old.step_mode;
        self.scrub = std::mem::take(&mut old.scrub);
        self.past = std::mem::take(&mut old.past);
        self.past_key = old.past_key.take();
        self.past_stale = old.past_stale;
        self.baseline = old.baseline.take();
    }

    /// End the run now (the user pressed Stop, or auto-stop did): kill the process and say why.
    pub fn stop(&mut self, now: f64, why: &str) {
        if let Some(h) = self.handle.as_mut() {
            h.stop();
        }
        if self.active() {
            let t = self.t_of(now);
            self.log_rec(history::rec_stop(t, why));
            self.status = RunStatus::Failed;
            self.finished = Some(now);
            self.stopped = true;
            self.settle(false);
            self.push(LineKind::Error, "Stopped", why);
            self.seal();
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

/// "bash starts", "bash and codegraph start", "bash, list_dir and edit_file start": the tools that work in the project directory.
fn start_phrase(names: &[String]) -> String {
    match names {
        [] => "tools start".to_string(),
        [one] => format!("{one} starts"),
        [init @ .., last] => format!("{} and {last} start", init.join(", ")),
    }
}

/// The project directory: where the saved `.graphelier.json` lives, else where the imported source lives,
/// else the folder Graphelier was started in. Always absolute when it can be.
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

/// Where the workflows of runs are written, in the private runtime folder.
fn run_root() -> Result<PathBuf, String> {
    let dir = crate::safefs::runtime_dir().map(|d| d.join("run")).map_err(|e| format!("couldn't make a private temporary folder: {e}"))?;
    crate::safefs::private_dir(&dir).map_err(|e| format!("couldn't create {}: {e}", dir.display()))?;
    Ok(dir)
}

impl App {
    /// Write the workflow's Python module and return where, with the export plan. Graphs built here run
    /// from a temp folder; imported ones next to their source. Toasts and returns `None` when it can't.
    ///
    /// A graph built here is run by the runtime (`tools/graphelier_run.py`, the file a project folder carries for CI):
    /// the current workflow, unsaved edits included, is written as a project folder under the temp folder, with a
    /// two-line module that builds the graph from it. Imported graphs run their own code. Setting `GRAPHLR_RUN_MODE=codegen`
    /// in the environment Graphelier starts in brings back the generated module (a way out should the two ever differ).
    /// The `String` is a line for the run log about which of the two it is.
    fn write_module(&mut self, now: f64) -> Option<(PathBuf, export::Plan, String)> {
        let cwd = std::env::current_dir().unwrap_or_default();
        let plan = export::plan(&self.graph, &self.workflow_name, &cwd);
        let mut how = String::new();
        if self.graph.provenance.is_none() {
            let slug = export::slug(&self.workflow_name);
            if brand::shell("GRAPHLR_RUN_MODE").is_some_and(|m| m == "codegen") {
                how = "generated Python module (GRAPHLR_RUN_MODE=codegen)".to_string();
            } else {
                match run_root().and_then(|dir| self.write_definition(&dir.join(&slug))) {
                    Ok(shim) => return Some((shim, plan, self.runtime_note())),
                    Err(e) => how = format!("generated Python module (the workflow could not be written as a project: {e})"),
                }
            }
        }
        let path: PathBuf = if self.graph.provenance.is_some() {
            plan.path.clone()
        } else {
            match run_root() {
                Ok(dir) => dir.join(format!("{}.py", export::slug(&self.workflow_name))),
                Err(e) => {
                    self.show_toast(e, now);
                    return None;
                }
            }
        };
        if let Err(e) = crate::safefs::write_atomic(&path, plan.code.as_bytes(), None) {
            self.show_toast(format!("Couldn't write {}: {e}", path.display()), now);
            return None;
        }
        Some((path, plan, how))
    }

    /// Write the current workflow as a project folder into `dir` and a module beside it that builds its graph.
    fn write_definition(&self, dir: &Path) -> Result<PathBuf, String> {
        // the copy runs from a temporary folder: subgraph paths become absolute so they still lead to the same projects
        let mut g = self.graph.clone_for_run();
        for n in g.nodes.iter_mut().filter(|n| n.kind == crate::model::Kind::Subgraph && !n.cfg.subgraph.trim().is_empty()) {
            n.cfg.subgraph = crate::model::subgraph_dir(self.graph.base_dir.as_deref(), &n.cfg.subgraph).display().to_string();
        }
        let files = crate::projectdir::to_files(&g, &self.workflow_name, &self.workspace)?;
        crate::safefs::private_dir(dir).map_err(|e| format!("couldn't create {}: {e}", dir.display()))?;
        crate::projectdir::write_dir(dir, &files, &Default::default())?;
        let py = |p: &Path| p.display().to_string().replace('\\', "\\\\").replace('"', "\\\"");
        let shim = format!(
            "# Graphelier: builds the graph of the workflow definition next to this file (written for every run).\nimport sys\n\nsys.path.insert(0, \"{}\")\nimport graphelier_run\n\napp = graphelier_run.build_app(graphelier_run.load_definition(\"{}\"))\n",
            py(&crate::runner::script_dir()?),
            py(&dir.join(crate::brand::WRITE.manifest))
        );
        let path = dir.join("graphelier_app.py");
        crate::safefs::write_atomic(&path, shim.as_bytes(), Some(0o600)).map_err(|e| format!("couldn't write {}: {e}", path.display()))?;
        Ok(path)
    }

    /// What the run log says about the runtime: the same one a project folder's runner is, or how it differs.
    fn runtime_note(&self) -> String {
        let ours = crate::runtime::embedded_version().unwrap_or(0);
        let mut s = format!("builds the graph from the workflow definition with the runtime (version {ours}), the code CI runs");
        if let Some(f) = &self.folder {
            match crate::safefs::read_text(&f.dir.join(f.names.runner)).ok().and_then(|t| crate::runtime::version_in(&t)) {
                Some(v) if v != ours => s.push_str(&format!(" · this folder's runner is version {v}: Export > {} makes CI use the same", crate::folder::UPDATE_RUNNER)),
                None => s.push_str(&format!(" · this folder has no {} yet: Export > {}", f.names.runner, crate::folder::UPDATE_RUNNER)),
                _ => {}
            }
        }
        s
    }

    /// The interpreter a run of this tab starts with and why: what the Run options say, else a virtual environment
    /// of the project (or above it), else `python3`. The folder searched is the project's, not the one Graphelier was
    /// launched from.
    pub fn run_python(&self) -> crate::interp::Choice {
        let source = self.graph.provenance.as_ref().and_then(|p| p.path.as_deref());
        crate::interp::resolve(&self.run.python, &self.config.interpreter_of(&self.profile_id()), &project_dir(self.project_path.as_deref(), source), &self.config.interpreters)
    }

    /// `GRAPHLR_PROJECT_DIR` as a run of this tab sees it, with where it is set: Environment (the profile, then the
    /// workflow), else the shell Graphelier was started from. `None` when it is unset or empty: the run then gets
    /// `project_dir`. The run and the State & tools tab both decide by this.
    pub fn project_dir_setting(&self, shell: &dyn Fn(&str) -> Option<String>) -> Option<(String, &'static str)> {
        let (value, from) = match self.effective_env().into_iter().find(|(k, _)| brand::same_var(k, PROJECT_DIR_VAR)) {
            Some((_, v)) => (v, "Environment"),
            None => (shell(PROJECT_DIR_VAR)?, "the shell"),
        };
        (!value.is_empty()).then_some((value, from))
    }

    /// The environment of a run and the folder Graphelier chose for the built-in tools (if it did).
    fn run_env(&self, plan_path: &Path, mock: bool) -> (Vec<(String, String)>, Option<PathBuf>) {
        let mut env = self.effective_env();
        // Tools that work on the project's files work here. A value set in Environment or the shell wins.
        let env_file = env.iter().any(|(k, v)| k == SHARED_FILE_VAR && !v.trim().is_empty()) || std::env::var(SHARED_FILE_VAR).is_ok_and(|v| !v.trim().is_empty());
        let needs_dir = self.graph.agents_use_project_dir() || self.graph.reads_shared_file(env_file);
        let tool_dir = (needs_dir && self.project_dir_setting(&brand::shell).is_none()).then(|| project_dir(self.project_path.as_deref(), self.graph.provenance.is_some().then_some(plan_path)));
        if let Some(dir) = &tool_dir {
            env.retain(|(k, _)| !brand::same_var(k, PROJECT_DIR_VAR)); // an empty value means unset
            env.push((PROJECT_DIR_VAR.to_string(), dir.display().to_string()));
        }
        // Package mode: build the tool package from the library for this run and put it on PYTHONPATH.
        if !crate::toolpkg::package_tools(&self.graph).is_empty() {
            let package = crate::safefs::runtime_dir().ok().and_then(|d| crate::toolpkg::run_dir(&d.join("tools-pkg"), &crate::toolpkg::files(&self.library.tools)).ok());
            if let Some(dir) = package {
                let mut path = dir.display().to_string();
                let ours = env.iter().position(|(k, _)| k == "PYTHONPATH").map(|i| env.remove(i).1).or_else(|| std::env::var("PYTHONPATH").ok()).filter(|s| !s.is_empty());
                if let Some(old) = ours {
                    path = format!("{path}{}{old}", if cfg!(windows) { ';' } else { ':' });
                }
                env.push(("PYTHONPATH".to_string(), path));
            }
        }
        if mock {
            // The offline model ignores the name, but `os.environ["VAR"]` must not fail.
            for v in self.graph.model_vars() {
                if !env.iter().any(|(k, _)| *k == v) && std::env::var_os(&v).is_none() {
                    env.push((v, "mock:offline".to_string()));
                }
            }
        }
        // Saved runs keep whole prompts, replies and tool results (the runtime clips them to 600 characters otherwise).
        if !env.iter().any(|(k, _)| brand::same_var(k, "GRAPHLR_EVENT_CHARS")) {
            env.push(("GRAPHLR_EVENT_CHARS".to_string(), "0".to_string()));
        }
        // Names the workflow on its Langfuse traces (tag `graphelier-workflow:<name>`), which the Run viewer filters by.
        env.retain(|(k, _)| !brand::same_var(k, "GRAPHLR_WORKFLOW"));
        env.push(("GRAPHLR_WORKFLOW".to_string(), self.workflow_name.clone()));
        // The kinds of personal data the nodes' guardrails name, so the runner keeps them out of the log and traces
        // too (it has the module, not the definition; LLM_PII_TYPES it reads itself).
        env.retain(|(k, _)| !brand::same_var(k, PII_REDACT_VAR));
        let mut kinds: Vec<&str> = self.graph.nodes.iter().flat_map(|n| n.cfg.pii_types.iter().map(|t| t.trim())).collect();
        kinds.sort_unstable();
        kinds.dedup();
        if !kinds.is_empty() {
            env.push((PII_REDACT_VAR.to_string(), kinds.join(",")));
        }
        (env, tool_dir)
    }

    /// Start saving the run that is starting (see `history.rs`); the line for the log says where, or why not.
    fn open_recorder(&mut self, plan_path: &Path) -> String {
        let located = self.project_path.is_some() || self.graph.provenance.is_some();
        let dir = project_dir(self.project_path.as_deref(), self.graph.provenance.is_some().then_some(plan_path));
        let saving = match history::runs_dir(Some(&dir), located) {
            // With personal data to remove, the request is not written as typed: the runner gives it back cleaned (in
            // its `start` event, which the history records), and a retry has it from the run it came from.
            Some(runs) if self.run.personal_data => Recorder::start(&runs, &self.workflow_name, self.run.mock, &self.run.saved_input),
            Some(runs) => Recorder::start(&runs, &self.workflow_name, self.run.mock, &self.run.scrub.clean(&self.run.input)),
            None => Err("there is no folder for it".to_string()),
        };
        match saving {
            Ok(mut rec) => {
                rec.profile = self.config.profile(&self.profile_id()).map(|p| p.name.clone()).unwrap_or_default();
                let line = format!("saved in {}", rec.dir.display());
                self.run.rec = Some(rec);
                line
            }
            Err(e) => format!("not saved: {e}"),
        }
    }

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
        self.refresh_input();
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
        let Some((path, plan, how)) = self.write_module(now) else { return false };
        let mock_now = self.run.mock;
        let (env, tool_dir) = self.run_env(&plan.path, mock_now);
        let secret_dir = self.graph.env.iter().chain(&self.profile_vars()).any(|v| brand::same_var(v.name.trim(), PROJECT_DIR_VAR) && v.secret);
        let uses_dir = self.graph.agents_use_project_dir() || self.graph.reads_shared_file(false);
        let set_dir = self.project_dir_setting(&brand::shell).filter(|_| uses_dir && !secret_dir).map(|(v, from)| format!("{v} (from {from})"));
        let profile_vars = self.profile_vars();
        let python = self.run_python();
        let profile_id = self.profile_id();
        let profile_name = self.config.profile(&profile_id).map(|p| p.name.clone()).unwrap_or_default();
        let gaps = self.config.gaps(&profile_id);
        let profile_line = format!("{profile_name} ({} variable{} from the profile)", profile_vars.len(), if profile_vars.len() == 1 { "" } else { "s" });
        self.archive_turn();
        let r = &mut self.run;
        r.reset();
        r.scrub = Scrubber::new(crate::scrub::secret_values(&self.config.scrub_vars(), &self.graph.env).into_iter().chain(crate::scrub::environment_secrets()).collect());
        r.run_input = r.scrub.clean(&r.input);
        r.memory_used = r.sent_memory.as_ref().map_or(0, |(_, past)| past.len());
        r.input_open = false; // back to the chat
        // The Responses API flag is a runner setting, not one of the user's variables: it stays out of the log's list.
        let mut spawn_env = env.clone();
        if r.responses_api && !r.mock {
            spawn_env.push((crate::runner::RESPONSES_API_VAR.to_string(), "1".to_string()));
        }
        r.personal_data = removes_personal_data(&spawn_env, brand::shell);
        let limit = self.graph.settings.max_concurrency.to_string();
        let mut extra = vec!["--serve"];
        if r.step_mode {
            extra.push("--step");
        }
        if self.graph.settings.max_concurrency > 0 {
            extra.extend(["--max-concurrency", limit.as_str()]);
        }
        match Handle::spawn_with(&python.path, &path, &r.input, self.graph.settings.recursion_limit, r.mock, &spawn_env, &extra) {
            Ok(h) => {
                r.handle = Some(h);
                r.proc_mock = r.mock;
                r.status = RunStatus::Running;
                r.started = Some(now);
                r.finished = None;
                let history_line = self.open_recorder(&plan.path);
                let r = &mut self.run;
                let model_how = if r.mock { "offline mock model" } else { "real models (API keys from your environment)" };
                r.set_intro_summary(if r.mock { "offline mock model".to_string() } else { "real models".to_string() });
                r.intro("Starting", format!("{} · {model_how}", path.display()));
                r.intro("Python", format!("{} ({})", python.path, python.why));
                r.intro("Profile", profile_line.clone());
                if !how.is_empty() {
                    r.intro("Runtime", how.clone());
                }
                // Where the built-in tools work: Graphelier's choice, or the Environment value (unless it is a secret).
                let work_dir = tool_dir.as_ref().map(|d| d.display().to_string()).or(set_dir);
                r.intro("Run history", history_line);
                if r.responses_api && !r.mock {
                    r.intro("OpenAI Responses API", "on: OpenAI models made with init_chat_model use use_responses_api=True (models the code builds another way are unchanged)");
                }
                if let Some(need) = crate::toolpkg::needed_version(&self.graph) {
                    r.intro("Tool package", format!("{} tool{} imported from graphelier_tools (needs {} ≥ {need}); built from the library on this computer: {}", crate::toolpkg::package_tools(&self.graph).len(), if crate::toolpkg::package_tools(&self.graph).len() == 1 { "" } else { "s" }, crate::toolpkg::DIST, crate::toolpkg::version(&self.library.tools)));
                }
                if let Some(dir) = work_dir {
                    let tools = self.graph.project_dir_tools();
                    let what = if tools.is_empty() { "shared instructions are read".to_string() } else { start_phrase(&tools) };
                    r.intro("Project directory", format!("{what} in {dir}"));
                }
                let enabled: Vec<String> = self.graph.nodes.iter().filter(|n| n.kind.takes_tools() && !n.cfg.tools.is_empty()).map(|n| format!("{}: {}", n.ident, n.cfg.tools.join(", "))).collect();
                if !enabled.is_empty() {
                    r.intro("Agent tools", enabled.join(" · "));
                }
                if !env.is_empty() {
                    let names: Vec<&str> = env.iter().filter(|(k, _)| tool_dir.is_none() || !brand::same_var(k, PROJECT_DIR_VAR)).map(|(k, _)| k.as_str()).collect();
                    r.intro("Environment", format!("{} variable{} set for this run: {}", names.len(), if names.len() == 1 { "" } else { "s" }, names.join(", ")));
                }
                let open = crate::tooltpl::unprotected(&self.graph, crate::config::config_dir().as_deref());
                if !open.is_empty() {
                    r.note(LineKind::Waiting, "Settings folder not protected", format!("{} — an older copy that does not know the folder with your API keys (~/.graphelier). Update it on the State & tools tab.", open.join(", ")), now);
                }
                if !r.mock {
                    let gaps: Vec<&String> = gaps.iter().filter(|g| !self.graph.env.iter().any(|v| brand::same_var(v.name.trim(), g) && !v.value.is_empty())).collect();
                    if !gaps.is_empty() {
                        let list: Vec<&str> = gaps.iter().map(|g| g.as_str()).collect();
                        r.note(LineKind::Waiting, "Not set in this profile", format!("{} — marked required, and neither the profile {profile_name} nor this workflow gives a value. Set them in Settings > Profiles.", list.join(", ")), now);
                    }
                    let missing = self.graph.missing_env(&profile_vars);
                    if !missing.is_empty() {
                        r.note(LineKind::Waiting, "Possibly missing", format!("{} — set them on the State & tools tab (Environment), or in the shell that launched Graphelier.", missing.join(", ")), now);
                    }
                }
                if !plan.note.is_empty() && self.graph.provenance.is_some() {
                    r.intro("Note", plan.note.clone());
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

    /// Answer a waiting approval with what was chosen for each call; the text typed in the box is the reason the model
    /// reads for the rejected ones. Does nothing until every call has a choice.
    pub fn answer_calls(&mut self, now: f64) {
        if self.run.status != RunStatus::Waiting || self.run.calls.is_empty() || self.run.calls.iter().any(|c| c.approve.is_none()) {
            return;
        }
        let reason = std::mem::take(&mut self.run.reply).trim().to_string();
        let reason = if reason.is_empty() { "not approved".to_string() } else { reason };
        let decision = |approve: bool| match approve {
            true => json::obj(vec![("type", json::string("approve"))]),
            false => json::obj(vec![("type", json::string("reject")), ("message", json::string(&reason))]),
        };
        let decisions = self.run.calls.iter().map(|c| decision(c.approve == Some(true))).collect();
        let shown: Vec<String> = self.run.calls.iter().map(|c| if c.approve == Some(true) { format!("approved {}", c.name) } else { format!("rejected {} ({reason})", c.name) }).collect();
        if let Some(h) = self.run.handle.as_mut() {
            h.reply(&json::to_string(&json::obj(vec![("decisions", Value::Arr(decisions))])));
        }
        self.run.note_reply(shown.join(", "), now);
        self.run.resume(now);
    }

    pub fn answer_run(&mut self, now: f64) {
        if self.run.paused {
            self.run.go_on(false, now);
            return;
        }
        let text = std::mem::take(&mut self.run.reply);
        if self.run.status != RunStatus::Waiting {
            return;
        }
        if let Some(h) = self.run.handle.as_mut() {
            h.reply(&text);
        }
        let shown = if text.is_empty() { "(continue)".to_string() } else { text };
        self.run.note_reply(shown, now);
        self.run.resume(now);
    }

    /// Run again from the step just before execution `gi` of the log (a node's turn), in the Python process of the
    /// run that ended: its saved state is the starting point, the workflow is read again (so edits count) and so is
    /// the Environment. The retry is a new run (and a new saved one) that shows only what happens from there.
    pub fn retry_from(&mut self, gi: usize, now: f64) -> bool {
        if !self.run.can_retry() {
            self.show_toast("This run can't be retried any more (its Python process has ended). Press Run workflow to start again.", now);
            return false;
        }
        let Some((node, iteration, checkpoint)) = self.run.groups.get(gi).filter(|g| !g.intro).and_then(|g| g.checkpoint.clone().map(|c| (g.node.clone(), g.iteration, c))) else {
            self.show_toast("Graphelier has no saved state from before that step.", now);
            return false;
        };
        if self.run.mock != self.run.proc_mock {
            let was = if self.run.proc_mock { "the offline mock model" } else { "real models" };
            self.show_toast(format!("That run used {was}: switch back to retry it, or press Run workflow to start again."), now);
            return false;
        }
        if let Some(first) = self.graph.issues().first() {
            self.show_toast(format!("Can't run: {first}"), now);
            return false;
        }
        let Some((_, plan, _)) = self.write_module(now) else { return false };
        let (env, _) = self.run_env(&plan.path, self.run.mock);
        self.archive_turn();
        let mut old = std::mem::replace(&mut self.run, RunState::new());
        let handle = old.handle.take();
        let r = &mut self.run;
        r.keep_settings_of(&mut old);
        r.scrub = Scrubber::new(crate::scrub::secret_values(&self.config.scrub_vars(), &self.graph.env).into_iter().chain(crate::scrub::environment_secrets()).collect());
        r.proc_mock = old.proc_mock;
        r.controls = true;
        r.handle = handle;
        r.status = RunStatus::Running;
        r.started = Some(now);
        r.input_open = false;
        r.run_input = std::mem::take(&mut old.run_input);
        r.personal_data = old.personal_data;
        r.saved_input = std::mem::take(&mut old.saved_input);
        r.memory_used = old.memory_used;
        r.retried_from = Some(node.clone());
        let history_line = self.open_recorder(&plan.path);
        let r = &mut self.run;
        let turn = if iteration > 1 { format!(" (its turn {iteration})") } else { String::new() };
        r.set_intro_summary(format!("retry from {node}"));
        r.intro("Retry", format!("from {node}{turn}: the run continues from the state saved just before it, with the workflow and the Environment as they are now"));
        r.intro("Run history", history_line);
        let pairs: Vec<(&str, Value)> = env.iter().map(|(k, v)| (k.as_str(), json::string(v))).collect();
        let command = json::obj(vec![("cmd", json::string("retry")), ("checkpoint", json::string(&checkpoint)), ("step", Value::Bool(r.step_mode)), ("env", json::obj(pairs))]);
        if let Some(h) = r.handle.as_mut() {
            h.control(&command);
        }
        self.tab = Tab::RunHistory;
        true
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
    fn a_package_mode_run_builds_the_package_and_puts_it_on_pythonpath_in_front_of_the_users() {
        let mut app = App::new();
        app.library = crate::toollib::Library::load(vec![]);
        let def = crate::model::ToolDef { name: "shout".into(), description: "d".into(), params: "x: str".into(), returns: "str".into(), code: "return x".into(), origin: None,
        ..Default::default()
    };
        app.library.save("shout", &def, &[], 1).unwrap();
        app.graph.tools = vec![app.library.get("shout").unwrap().snapshot()];
        let (env, _) = app.run_env(Path::new("x.py"), true);
        assert!(!env.iter().any(|(k, _)| k == "PYTHONPATH"), "Embed mode adds nothing");
        app.graph.settings.package_tools = true;
        app.graph.env.push(crate::env::EnvVar::new("PYTHONPATH", "/somewhere", false));
        let (env, _) = app.run_env(Path::new("x.py"), true);
        let path = &env.iter().find(|(k, _)| k == "PYTHONPATH").unwrap().1;
        let dir = std::env::split_paths(path).next().unwrap();
        assert!(dir.starts_with(crate::safefs::runtime_dir().unwrap()) && path.ends_with("/somewhere"), "{path}");
        assert!(dir.join("graphelier_tools/shout.py").is_file());
        assert_eq!(env.iter().filter(|(k, _)| k == "PYTHONPATH").count(), 1);
    }

    /// Workflows built here run from a temporary folder, so a configured shared instructions file needs the project folder.
    #[test]
    fn a_run_with_a_shared_instructions_file_is_told_the_project_folder() {
        let mut app = App::new();
        app.graph = crate::docs::blank_graph();
        app.graph.add_node(crate::model::Kind::Agent, eframe::egui::pos2(0.0, 0.0));
        app.project_path = Some(PathBuf::from("/work/flows/a.relay.json"));
        let told = |app: &App| app.run_env(Path::new("x.py"), true).0.iter().find(|(k, _)| k == PROJECT_DIR_VAR).map(|(_, v)| v.clone());
        app.graph.settings.shared_prompt = "typed text needs no folder".into();
        assert!(!app.graph.reads_shared_file(false) && told(&app).is_none());
        app.graph.settings.shared_prompt_file = "AGENTS.md".into();
        assert_eq!(told(&app).as_deref(), Some("/work/flows"));
    }

    /// `GRAPHLR_PROJECT_DIR` in Environment wins over the shell's; unset or empty means the default folder.
    #[test]
    fn the_project_folder_comes_from_environment_then_the_shell() {
        let mut app = App::new();
        app.graph = crate::docs::blank_graph();
        let shell = |_: &str| Some("/from/shell".to_string());
        let none = |_: &str| None;
        assert_eq!(app.project_dir_setting(&none), None);
        assert_eq!(app.project_dir_setting(&shell), Some(("/from/shell".to_string(), "the shell")));
        app.graph.env.push(crate::env::EnvVar::new(PROJECT_DIR_VAR, "/from/workflow", false));
        assert_eq!(app.project_dir_setting(&shell), Some(("/from/workflow".to_string(), "Environment")));
    }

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

    /// A run that saves itself in a fresh folder (what `start_run` sets up), started at t=100.
    fn recording_run(name: &str, secrets: &[&str]) -> (RunState, PathBuf) {
        let base = history::tests::temp(name);
        let mut r = RunState::new();
        r.scrub = Scrubber::new(secrets.iter().map(|s| s.to_string()).collect());
        r.rec = Some(Recorder::start(&base.join(".graphelier").join("runs"), "Demo", true, "{\"input\": \"hi\"}").unwrap());
        r.started = Some(100.0);
        r.status = RunStatus::Running;
        r.set_intro_summary("offline mock model".into());
        r.intro("Starting", "/tmp/demo.py · offline mock model");
        (r, base)
    }

    fn saved(r: &RunState) -> String {
        history::read_run(&r.rec.as_ref().unwrap().dir).unwrap()
    }

    #[test]
    fn a_run_removes_personal_data_when_a_guardrail_variable_names_some() {
        let var = |k: &str, v: &str| vec![(k.to_string(), v.to_string())];
        let none = |_: &str| None;
        assert!(!removes_personal_data(&[], none));
        assert!(removes_personal_data(&var(PII_REDACT_VAR, "email"), none));
        assert!(removes_personal_data(&var("LLM_PII_TYPES", "ip"), none));
        assert!(removes_personal_data(&[], |k| (k == "LLM_PII_TYPES").then(|| "email".to_string())));
        assert!(!removes_personal_data(&var("LLM_PII_TYPES", " "), |k| (k == "LLM_PII_TYPES").then(|| "email".to_string())), "an empty value given to the run replaces the shell's");
    }

    /// The app was not drawing for a long while (window hidden, Mac asleep) and read the whole backlog in one
    /// frame: durations must come from the runner's own clock, not show 0 s with every line at one timestamp.
    #[test]
    fn events_read_late_keep_the_time_the_runner_stamped_them_with() {
        let (mut r, base) = recording_run("late", &[]);
        ingest(&mut r, 101.0, r#"{"event":"start","graph":"app","t":0.5}"#);
        // Nothing is read for 10 000 s, then everything arrives at once.
        let late = 10_100.0;
        ingest(&mut r, late, r#"{"event":"node_start","node":"tester","t":60.0}"#);
        ingest(&mut r, late, r#"{"event":"node_end","node":"tester","ms":600000,"t":660.0}"#);
        let g = r.groups.iter().find(|g| g.node == "tester").expect("tester group");
        assert_eq!(g.start, 60.5, "start is the runner's time plus the startup offset (101 - 100 - 0.5)");
        assert_eq!(g.end.map(|e| e - g.start), Some(600.0), "the node took ten minutes, not 0 s");
        // A clock that runs ahead of the UI's is never believed.
        ingest(&mut r, 10_101.0, r#"{"event":"node_start","node":"later","t":99999.0}"#);
        assert!(r.groups.iter().find(|g| g.node == "later").unwrap().start <= 10_101.0 - 100.0);
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn custom_events_show_under_the_running_node_and_replay_from_a_saved_run() {
        let (mut r, base) = recording_run("custom", &["hunter2-hunter2"]);
        ingest(&mut r, 101.0, r#"{"event":"start","graph":"app"}"#);
        ingest(&mut r, 102.0, r#"{"event":"node_start","node":"crawl"}"#);
        ingest(&mut r, 102.5, r#"{"event":"custom","data":{"page":1,"of":2}}"#);
        ingest(&mut r, 102.6, r#"{"event":"custom","data":"half way, key hunter2-hunter2"}"#);
        ingest(&mut r, 103.0, r#"{"event":"node_end","node":"crawl","ms":900}"#);
        ingest(&mut r, 103.0, r#"{"event":"update","node":"crawl","update":{}}"#);
        ingest(&mut r, 104.0, r#"{"event":"custom","data":"after"}"#);
        ingest(&mut r, 105.0, r#"{"event":"done","state":{}}"#);
        r.seal();
        let events: Vec<&RunLine> = r.lines.iter().filter(|l| l.title.contains("event ·")).collect();
        assert_eq!(events.len(), 3);
        assert_eq!((events[0].node.as_str(), events[0].group.is_some()), ("crawl", true), "attributed to the running node");
        assert!(events[0].body.contains("\"page\": 1"), "{:?}", events[0].body);
        assert!(events[0].title.contains("page") && events[0].title.contains("of") && !events[0].title.contains('\n'), "{:?}", events[0].title);
        assert!(events[1].body.contains("••••••") && !events[1].body.contains("hunter2"), "{:?}", events[1].body);
        assert_eq!(events[2].node, "", "no node is running: the line stays outside every node");
        let past = history::list(&base.join(".graphelier").join("runs"));
        let text = history::read_run(&past[0].dir).unwrap();
        assert!(!text.contains("hunter2"), "secrets never reach the file");
        let back = RunState::replay(&text).unwrap();
        assert_eq!(back.lines.iter().filter(|l| l.title.contains("event ·")).count(), 3, "saved with the run");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_sub_agents_calls_are_named_tied_to_their_ask_and_kept_apart() {
        let (mut r, base) = recording_run("sub-agents", &[]);
        ingest(&mut r, 101.0, r#"{"event":"start","graph":"app"}"#);
        ingest(&mut r, 102.0, r#"{"event":"node_start","node":"lead"}"#);
        ingest(&mut r, 102.1, r#"{"event":"llm_start","node":"lead","model":"m","prompt":"mine"}"#);
        ingest(&mut r, 102.2, r#"{"event":"llm_start","node":"lead","model":"m","prompt":"theirs","user":"Task","agent":"scout","via":"a1"}"#);
        ingest(&mut r, 102.3, r#"{"event":"llm_end","node":"lead","model":"m","text":"x","input_tokens":30000,"cached_tokens":0,"agent":"scout","via":"a1"}"#);
        // two sub-agent calls doing the same thing are not one agent looping
        for (i, via) in ["a1", "a2", "a1", "a2"].iter().enumerate() {
            ingest(&mut r, 102.4, &format!(r#"{{"event":"tool_end","node":"lead","tool":"read","id":"t{i}","output":"ok","agent":"scout","via":"{via}"}}"#));
        }
        ingest(&mut r, 103.0, r#"{"event":"tool_end","node":"lead","tool":"ask_scout","id":"a1","output":"done"}"#);
        assert!(r.loop_alert.is_none(), "counted per sub-agent call");
        assert!(r.node_stats["lead"].recent_cache.is_empty(), "a sub-agent's cold cache is not the node's");
        let asked = r.lines.iter().find(|l| l.call.name == "ask_scout").unwrap();
        assert_eq!((asked.call.id.as_str(), asked.call.via.as_str()), ("a1", ""));
        let inner = r.lines.iter().find(|l| l.kind == LineKind::Llm).unwrap();
        assert!(inner.title.starts_with("scout · model") && inner.call.via == "a1" && inner.detail == "theirs", "{} / {}", inner.title, inner.detail);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_streamed_reply_shows_while_it_arrives_and_is_not_saved() {
        let (mut r, base) = recording_run("stream", &["hunter2-hunter2"]);
        ingest(&mut r, 101.0, r#"{"event":"start","graph":"app"}"#);
        ingest(&mut r, 102.0, r#"{"event":"node_start","node":"writer"}"#);
        ingest(&mut r, 102.1, r#"{"event":"llm_start","node":"writer","model":"gpt-x"}"#);
        ingest(&mut r, 102.2, r#"{"event":"llm_token","node":"writer","text":"Roses are red, "}"#);
        ingest(&mut r, 102.3, r#"{"event":"llm_token","node":"writer","text":"my key is hunter2-hunter2"}"#);
        assert_eq!(r.streaming.get("writer").map(String::as_str), Some("Roses are red, my key is ••••••"), "{:?}", r.streaming);
        assert_eq!(r.activity_label("writer", 102.3).as_deref().map(|l| l.starts_with("model is writing")), Some(true));
        let lines = r.lines.len();
        ingest(&mut r, 103.0, r#"{"event":"llm_end","node":"writer","model":"gpt-x","ms":900,"text":"Roses are red, my key is hunter2-hunter2"}"#);
        assert!(!r.streaming.contains_key("writer"), "the finished answer replaces the live text");
        assert_eq!(r.lines.len(), lines + 1, "pieces add no log lines");
        // a very long reply keeps only its end
        ingest(&mut r, 103.1, r#"{"event":"llm_start","node":"writer","model":"gpt-x"}"#);
        for _ in 0..300 {
            ingest(&mut r, 103.2, r#"{"event":"llm_token","node":"writer","text":"ééééééééééééééééééééé "}"#);
        }
        assert!(r.streaming["writer"].chars().count() <= STREAM_KEEP && r.streaming["writer"].starts_with('…'));
        assert!(!saved(&r).contains("llm_token"), "pieces are not saved");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_finished_run_replays_to_the_same_log_and_its_file_holds_no_secret() {
        let (mut r, base) = recording_run("replay", &["hunter2-hunter2"]);
        ingest(&mut r, 101.0, r#"{"event":"start","graph":"app"}"#);
        ingest(&mut r, 102.0, r#"{"event":"node_start","node":"writer"}"#);
        ingest(&mut r, 103.0, r#"{"event":"llm_end","node":"writer","model":"gpt-x","ms":900,"text":"my key is hunter2-hunter2","input_tokens":500,"output_tokens":50,"cached_tokens":200}"#);
        ingest(&mut r, 104.0, r#"{"event":"tool_end","node":"writer","tool":"bash","ms":20,"output":"password=abc123"}"#);
        r.note(LineKind::Log, "", "printed hunter2-hunter2".into(), 104.5);
        ingest(&mut r, 105.0, r#"{"event":"node_end","node":"writer","ms":3000}"#);
        ingest(&mut r, 105.0, r#"{"event":"update","node":"writer","update":{"poem":"roses"}}"#);
        ingest(&mut r, 106.0, r#"{"event":"done","state":{"poem":"roses"}}"#);
        r.seal();
        let dir = r.rec.as_ref().map(|x| x.dir.clone());
        assert!(dir.is_none(), "an ended run closes its file");
        let past = history::list(&base.join(".graphelier").join("runs"));
        assert_eq!(past.len(), 1);
        let m = &past[0].meta;
        assert_eq!((m.outcome, m.llm_calls, m.tool_calls, m.tokens_in, m.seconds), (history::Outcome::Finished, 1, 1, 500, 6.0));
        let text = history::read_run(&past[0].dir).unwrap();
        assert!(!text.contains("hunter2") && !text.contains("abc123"), "secrets never reach the file: {text}");

        let back = RunState::replay(&text).unwrap();
        assert_eq!((back.status, back.final_json.clone()), (RunStatus::Finished, r.final_json.clone()));
        assert_eq!(back.lines.len(), r.lines.len());
        assert_eq!(back.groups.len(), r.groups.len());
        assert_eq!(back.groups.iter().map(|g| (g.node.clone(), g.state, g.start, g.end)).collect::<Vec<_>>(), r.groups.iter().map(|g| (g.node.clone(), g.state, g.start, g.end)).collect::<Vec<_>>());
        assert_eq!((back.tok, back.model_ms, back.tool_ms), (r.tok, r.model_ms, r.tool_ms));
        assert_eq!(back.node_stats, r.node_stats);
        assert_eq!(back.results.len(), 1);
        assert!(back.mock && back.input.contains("hi"));
        assert_eq!(back.groups[0].summary, "offline mock model", "the run-started block is saved too");
        assert_eq!(back.finished.zip(back.started).map(|(f, s)| f - s), Some(6.0));
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_run_cut_off_by_closing_the_app_replays_as_interrupted() {
        let (mut r, base) = recording_run("cut", &[]);
        ingest(&mut r, 101.0, r#"{"event":"node_start","node":"writer"}"#);
        ingest(&mut r, 102.0, r#"{"event":"llm_end","node":"writer","model":"m","ms":10,"text":"x","input_tokens":5,"output_tokens":1}"#);
        let back = RunState::replay(&saved(&r)).unwrap();
        assert_eq!(back.status, RunStatus::Failed);
        assert!(back.lines.iter().any(|l| l.title == "Interrupted"));
        assert!(back.groups.iter().all(|g| g.state != GroupState::Running && g.state != GroupState::Waiting));
        assert!(RunState::replay("not json").is_err());
        assert!(RunState::replay("{\"k\":\"ev\"}").is_err(), "a file without a head is not a run");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_reply_and_a_stop_replay_as_they_happened() {
        let (mut r, base) = recording_run("actions", &[]);
        ingest(&mut r, 101.0, r#"{"event":"node_start","node":"approve"}"#);
        ingest(&mut r, 102.0, r#"{"event":"interrupt","value":["Approve?"],"next":["approve"]}"#);
        assert_eq!(r.status, RunStatus::Waiting);
        r.note(LineKind::Info, "You replied", "yes".into(), 103.0);
        r.resume(103.0);
        ingest(&mut r, 104.0, r#"{"event":"node_start","node":"approve"}"#);
        r.stop(105.0, "The run was stopped.");
        assert!(r.stopped && r.rec.is_none(), "stopping seals the recording");
        let past = history::list(&base.join(".graphelier").join("runs"));
        assert_eq!(past[0].meta.outcome, history::Outcome::Stopped);
        let back = RunState::replay(&history::read_run(&past[0].dir).unwrap()).unwrap();
        assert_eq!((back.status, back.stopped), (RunStatus::Failed, true));
        assert_eq!(back.groups.iter().filter(|g| g.node == "approve").map(|g| g.state).collect::<Vec<_>>(), [GroupState::Done, GroupState::Stopped]);
        assert!(back.lines.iter().any(|l| l.title == "You replied" && l.body == "yes"));
        assert!(back.lines.iter().any(|l| l.title == "Stopped"));
        assert_eq!(back.outcome_name(), "stopped");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_saved_run_takes_the_place_of_the_one_on_screen_but_keeps_the_settings() {
        let (mut r, base) = recording_run("settings", &[]);
        ingest(&mut r, 101.0, r#"{"event":"done","state":{"a":1}}"#);
        let saved_text = saved(&r);
        let mut live = RunState::new();
        live.loop_stop = 8;
        live.mock = false;
        live.python = "my-python".into();
        live.input = "{\"mine\": true}".into();
        let mut shown = RunState::replay(&saved_text).unwrap();
        shown.keep_settings_of(&mut live);
        assert_eq!((shown.loop_stop, shown.mock, shown.python.as_str(), shown.input.as_str()), (8, false, "my-python", "{\"mine\": true}"));
        assert_eq!(shown.status, RunStatus::Finished);
        shown.clear_view();
        assert_eq!((shown.status, shown.lines.len(), shown.loop_stop), (RunStatus::Idle, 0, 8));
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_node_whose_prompt_cache_stops_matching_is_reported_and_call_titles_show_cache_size_and_clearing() {
        let mut r = RunState::new();
        let call = |r: &mut RunState, t: f64, tin: u64, cached: u64, cleared: u64| {
            feed(r, t, &format!(r#"{{"event":"llm_end","node":"dev","model":"m","ms":1000,"text":"","input_tokens":{tin},"output_tokens":10,"cached_tokens":{cached},"cleared":{cleared}}}"#));
        };
        call(&mut r, 1.0, 30_000, 28_000, 0);
        call(&mut r, 2.0, 40_000, 39_000, 0);
        assert_eq!(r.cache_collapse(), None);
        call(&mut r, 3.0, 60_000, 5_000, 20);
        call(&mut r, 4.0, 58_000, 5_000, 21);
        assert_eq!(r.cache_collapse(), None, "two misses are not yet a pattern");
        call(&mut r, 5.0, 61_000, 5_000, 22);
        assert_eq!(r.cache_collapse(), Some(("dev".to_string(), 54_666)));
        let last = r.lines.iter().rev().find(|l| l.kind == LineKind::Llm).unwrap();
        assert!(last.title.contains("8% cached") && last.title.contains("22 old tool results cleared"), "{}", last.title);
        call(&mut r, 6.0, 62_000, 60_000, 0);
        assert_eq!(r.cache_collapse(), None, "a hit again ends it");
        // a small prompt that is never cached (a router, a first call) is not a collapse
        let mut s = RunState::new();
        for t in 0..6 {
            feed(&mut s, t as f64, r#"{"event":"llm_end","node":"r","model":"m","ms":10,"text":"","input_tokens":1500,"output_tokens":5,"cached_tokens":0}"#);
        }
        assert_eq!(s.cache_collapse(), None);
        // the size of a tool result is shown when the event carries only its start
        feed(&mut s, 9.0, r#"{"event":"tool_end","node":"r","tool":"read_file","ms":5,"output":"abc","chars":12345,"truncated":true}"#);
        let tool = s.lines.iter().rev().find(|l| l.kind == LineKind::Tool).unwrap();
        assert!(tool.title.contains("12.3k chars, start shown"), "{}", tool.title);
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
    fn a_repeat_is_the_same_call_or_a_nearly_equal_one_with_the_same_result() {
        let run = |calls: &[(&str, &str)]| {
            let mut r = RunState::new();
            for (i, (input, output)) in calls.iter().enumerate() {
                feed(&mut r, i as f64, &format!(r#"{{"event":"tool_start","node":"n","tool":"bash","input":"{input}"}}"#));
                feed(&mut r, i as f64, &format!(r#"{{"event":"tool_end","node":"n","tool":"bash","ms":1,"output":"{output}"}}"#));
            }
            r.loop_alert.map(|a| a.count)
        };
        // only the temporary file names differ, by letters, and so does the time the tests took
        let temp = ["t > /tmp/u1.txt; cat /tmp/u1.txt", "t > /tmp/v1.txt; cat /tmp/v1.txt", "t > /tmp/aa.txt; cat /tmp/aa.txt", "t > /tmp/zz.txt; cat /tmp/zz.txt"];
        assert_eq!(run(&[(temp[0], "3 failures in 0.5 s"), (temp[1], "3 failures in 0.7 s"), (temp[2], "3 failures in 1.5 s"), (temp[3], "3 failures in 0.6 s")]), Some(4));
        // the same commands with a different result each time are progress
        assert_eq!(run(&[(temp[0], "failed: a"), (temp[1], "failed: b"), (temp[2], "failed: c"), (temp[3], "ok")]), None);
        // other lines of a file are other calls
        assert_eq!(run(&[("read a.rs 1 90", "fn a"), ("read a.rs 90 180", "fn b"), ("read a.rs 180 270", "fn c"), ("read a.rs 270 360", "fn d")]), None);
        // the very same call counts whatever it returns
        assert_eq!(run(&[("status", "a"), ("status", "b"), ("status", "c"), ("status", "d")]), Some(4));
        // unrelated calls that find nothing are not repeats
        assert_eq!(run(&[("grep a", ""), ("grep b", ""), ("grep c", ""), ("grep d", "")]), None);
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
        assert_eq!(r.node_stats["writer"], NodeStats { last_ms: Some(4000), llm_calls: 1, tool_calls: 1, tokens_in: 12, tokens_out: 5, recent_cache: vec![(12, 0)] });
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
        r.node_stats.insert("developer".into(), NodeStats { last_ms: Some(1200), llm_calls: 2, tool_calls: 1, tokens_in: 100, tokens_out: 40, ..NodeStats::default() });
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0))),
        ..Default::default()
    }, |ui| {
            r.badge_tooltip(ui, "Developer", "developer", NodeRun::Done, 5.0);
            r.badge_tooltip(ui, "Quiet", "quiet", NodeRun::Done, 5.0); // no preview: says so
            r.badge_tooltip(ui, "Approve", "approve", NodeRun::Waiting, 5.0);
            r.badge_tooltip(ui, "Busy", "busy", NodeRun::Running, 5.0);
            r.badge_tooltip(ui, "Broken", "broken", NodeRun::Failed, 5.0);
        });
        out.textures_delta.clear();
    }

    #[test]
    fn a_paused_run_waits_for_continue_or_step_and_remembers_the_step_before_each_node() {
        let mut r = RunState::new();
        r.started = Some(0.0);
        r.status = RunStatus::Running;
        feed(&mut r, 0.0, r#"{"event":"start","graph":"app","controls":true}"#);
        assert!(r.controls);
        feed(&mut r, 0.1, r#"{"event":"checkpoint","id":"cp1","next":["a"],"step":0}"#);
        feed(&mut r, 0.1, r#"{"event":"paused","next":["a"],"state":{"n":0}}"#);
        assert!(r.paused && r.status == RunStatus::Waiting && r.active());
        assert!(r.prompt.starts_with("Paused before: a"), "{}", r.prompt);
        assert_eq!(r.node_run.get("a"), Some(&NodeRun::Waiting));
        assert!(r.lines.iter().any(|l| l.title == "Paused" && l.body.contains("State so far") && l.body.contains("\"n\": 0")), "{:?}", r.lines.iter().map(|l| &l.body).collect::<Vec<_>>());
        r.go_on(true, 1.0);
        assert!(!r.paused && r.status == RunStatus::Running);
        assert!(!r.node_run.contains_key("a"), "held before it started: it is not marked done");
        assert!(r.lines.iter().any(|l| l.title == "You stepped"));
        feed(&mut r, 1.1, r#"{"event":"node_start","node":"a"}"#);
        assert_eq!(r.groups.last().unwrap().checkpoint.as_deref(), Some("cp1"), "the node's header knows where a retry would start");
        // Continue works the same, and with no process nothing is sent (and nothing panics)
        feed(&mut r, 1.2, r#"{"event":"paused","next":["b"],"state":{}}"#);
        r.go_on(false, 2.0);
        assert!(r.lines.iter().any(|l| l.title == "You continued"));
        // Pause needs a runner that supports it
        r.pause_now(3.0);
        assert!(!r.pause_asked, "no process to ask");
    }

    #[test]
    fn the_steps_of_a_subgraph_are_logged_under_its_node_and_scrubbed() {
        let (mut r, _base) = recording_run("steps", &["hunter2-hunter2"]);
        ingest(&mut r, 100.0, r#"{"event":"start","graph":"app"}"#);
        ingest(&mut r, 101.0, r#"{"event":"node_start","node":"research"}"#);
        ingest(&mut r, 101.1, r#"{"event":"step_start","node":"research","name":"shout"}"#);
        ingest(&mut r, 101.2, r#"{"event":"step_end","node":"research","name":"shout","ms":12,"output":"{\"summary\": \"hunter2-hunter2\"}"}"#);
        ingest(&mut r, 101.3, r#"{"event":"step_error","node":"research","name":"check","ms":3,"message":"ValueError: no"}"#);
        let steps: Vec<(&str, &str)> = r.lines.iter().filter(|l| l.title.starts_with("step · ")).map(|l| (l.title.as_str(), l.body.as_str())).collect();
        assert_eq!(steps.len(), 2, "{steps:?}");
        assert!(steps[0].0.starts_with("step · shout · ") && !steps[0].1.contains("hunter2"), "{steps:?}");
        assert!(steps[1].0.starts_with("step · check failed") && steps[1].1.contains("ValueError"), "{steps:?}");
    }

    #[test]
    fn the_prompts_an_agent_was_given_are_logged_once_scrubbed_and_replayed() {
        let (mut r, base) = recording_run("prompts", &["hunter2-hunter2"]);
        ingest(&mut r, 100.0, r#"{"event":"start","graph":"app"}"#);
        ingest(&mut r, 101.0, r#"{"event":"node_start","node":"writer"}"#);
        ingest(&mut r, 102.0, r#"{"event":"llm_start","node":"writer","model":"m","prompt":"p","system":"You are a poet. key hunter2-hunter2","user":"Write about roses"}"#);
        ingest(&mut r, 103.0, r#"{"event":"llm_end","node":"writer","model":"m","ms":10,"text":"roses"}"#);
        ingest(&mut r, 104.0, r#"{"event":"llm_start","node":"writer","model":"m","prompt":"p2"}"#);
        let prompts: Vec<&RunLine> = r.lines.iter().filter(|l| l.kind == LineKind::Prompt).collect();
        assert_eq!(prompts.len(), 1, "once per node execution");
        assert!(prompts[0].group.is_some() && prompts[0].node == "writer", "it sits in the node's group");
        assert_eq!((prompts[0].detail.as_str(), prompts[0].body.as_str()), ("You are a poet. key ••••••", "Write about roses"), "system in detail, user in body, secret removed");
        assert!(!r.log_text().contains("hunter2"));
        assert!(r.log_text().contains("System:\n"), "{}", r.log_text());
        r.seal();
        let past = history::list(&base.join(".graphelier").join("runs"));
        let back = RunState::replay(&history::read_run(&past[0].dir).unwrap()).unwrap();
        assert_eq!(back.lines.iter().filter(|l| l.kind == LineKind::Prompt).count(), 1, "a saved run shows the prompts too");
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn a_pause_is_part_of_the_saved_run_and_replays() {
        let (mut r, dir) = recording_run("paused", &[]);
        ingest(&mut r, 100.0, r#"{"event":"start","graph":"app","controls":true}"#);
        ingest(&mut r, 100.5, r#"{"event":"checkpoint","id":"cp9","next":["a"],"step":0}"#);
        ingest(&mut r, 100.5, r#"{"event":"paused","next":["a"],"state":{}}"#);
        r.go_on(false, 101.0);
        ingest(&mut r, 101.5, r#"{"event":"node_start","node":"a"}"#);
        ingest(&mut r, 102.0, r#"{"event":"update","node":"a","update":{"x":1}}"#);
        ingest(&mut r, 102.1, r#"{"event":"done","state":{"x":1}}"#);
        let text = saved(&r);
        r.seal();
        let again = RunState::replay(&text).unwrap();
        assert_eq!(again.status, RunStatus::Finished);
        assert!(again.lines.iter().any(|l| l.title == "Paused") && again.lines.iter().any(|l| l.title == "You continued"));
        assert!(!again.paused);
        let _ = std::fs::remove_dir_all(dir);
    }
}
