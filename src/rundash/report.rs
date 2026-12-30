//! The neutral model the Run viewer draws: `RunReport`. Every source (saved runs, the run in front, and later
//! Langfuse or a custom provider) fills one in; the screen knows nothing else. Apart from the id, the title and the
//! status everything is optional, so a source with less data still renders and the panels it cannot fill say so.

use super::steps::{self, Step};
use crate::json::{self, Value};
use crate::runview::{GroupState, LineKind, RunState, RunStatus, Tokens};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    Running,
    Waiting,
    Completed,
    Failed,
    Stopped,
    Unknown,
}

impl Status {
    pub fn name(self) -> &'static str {
        match self {
            Status::Running => "Running",
            Status::Waiting => "Waiting",
            Status::Completed => "Completed",
            Status::Failed => "Failed",
            Status::Stopped => "Stopped",
            Status::Unknown => "Unknown",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PassResult {
    Running,
    Waiting,
    Done,
    Failed,
    Stopped,
}

impl PassResult {
    pub fn name(self) -> &'static str {
        match self {
            PassResult::Running => "Running",
            PassResult::Waiting => "Waiting",
            PassResult::Done => "Done",
            PassResult::Failed => "Failed",
            PassResult::Stopped => "Stopped",
        }
    }

    pub const ALL: [PassResult; 5] = [PassResult::Done, PassResult::Running, PassResult::Waiting, PassResult::Failed, PassResult::Stopped];
}

/// One execution of an agent (a loop gives several), in the order they ran.
#[derive(Clone, Debug, PartialEq)]
pub struct Pass {
    /// 1, 2, 3 ...
    pub n: usize,
    pub agent: String,
    pub result: PassResult,
    /// Seconds after the run started.
    pub start: f64,
    /// Seconds the pass ran, without the time it waited for a person (shown apart as `waited`).
    pub secs: f64,
    /// Seconds it waited for a person; zero when the source does not say.
    pub waited: f64,
    pub tools: Option<u32>,
    pub input: Option<u64>,
    pub cached: Option<u64>,
    pub output: Option<u64>,
    /// 1 for the node's first execution, 2 for the next, ...
    pub iteration: u32,
    /// The state update the node returned.
    pub update: Option<String>,
    /// Its log group in the run it came from, and whether the runner saved a checkpoint before it (Retry from here).
    pub group: Option<usize>,
    pub checkpoint: bool,
}

/// One model call, for the cache-hit chart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CallSample {
    pub input: u64,
    pub cached: u64,
}

/// One line of "Recent activity".
#[derive(Clone, Debug, PartialEq)]
pub struct Activity {
    /// Seconds after the run started.
    pub t: f64,
    pub agent: String,
    pub text: String,
    /// Index into `passes`, when the line is about one.
    pub pass: Option<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RunReport {
    pub id: String,
    /// The id of the source that made it (`local`, later `langfuse` ...).
    pub source: String,
    pub workflow: String,
    pub title: String,
    pub subtitle: String,
    pub started_unix: Option<u64>,
    pub status: Status,
    pub headline: String,
    pub detail: String,
    /// What the run ended with, when it said anything (the last node's result, shortened).
    pub final_note: Option<String>,
    pub seconds: Option<f64>,
    pub tokens: Option<Tokens>,
    pub token_limit: Option<u64>,
    pub model_calls: Option<u32>,
    pub tool_calls: Option<u32>,
    pub passes: Vec<Pass>,
    pub calls: Vec<CallSample>,
    /// Newest first.
    pub activity: Vec<Activity>,
    pub entries: Option<u32>,
    pub trace_id: Option<String>,
    pub model: Option<String>,
    /// Where the same run can be opened in the tool it came from.
    pub link: Option<String>,
    /// It is going on right now (the screen keeps refreshing).
    pub live: bool,
    /// What happened inside the passes (empty when the source does not say).
    pub steps: Vec<Step>,
    /// What Graphelier noted before the run began: `(title, text)`.
    pub intro: Vec<(String, String)>,
    /// The state the run ended with: `(readable, JSON)`.
    pub final_state: Option<(String, String)>,
    /// The oldest log lines of a very long run were dropped, so steps are missing.
    pub dropped: bool,
}

impl RunReport {
    pub fn blank(source: &str, id: &str) -> RunReport {
        RunReport {
            id: id.to_string(),
            source: source.to_string(),
            workflow: String::new(),
            title: String::new(),
            subtitle: String::new(),
            started_unix: None,
            status: Status::Unknown,
            headline: String::new(),
            detail: String::new(),
            final_note: None,
            seconds: None,
            tokens: None,
            token_limit: None,
            model_calls: None,
            tool_calls: None,
            passes: vec![],
            calls: vec![],
            activity: vec![],
            entries: None,
            trace_id: None,
            model: None,
            link: None,
            live: false,
            steps: vec![],
            intro: vec![],
            final_state: None,
            dropped: false,
        }
    }

    /// The agents in the order they first ran.
    pub fn agents(&self) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for p in &self.passes {
            if !out.contains(&p.agent) {
                out.push(p.agent.clone());
            }
        }
        out
    }

    /// Share of the input served from the cache, in percent.
    pub fn cache_pct(&self) -> Option<f64> {
        let t = self.tokens?;
        (t.input > 0).then_some(t.cached as f64 * 100.0 / t.input as f64)
    }
}

/// `cached` of `input` in whole percent (`None` when either is unknown or there was no input).
pub fn pct(cached: Option<u64>, input: Option<u64>) -> Option<u32> {
    let (c, i) = (cached?, input?);
    (i > 0).then(|| (c.min(i) * 100 / i) as u32)
}

/// `refresh_app_icons` -> `Refresh app icons`.
pub fn label(ident: &str) -> String {
    let s = ident.replace(['_', '-'], " ");
    let mut it = s.trim().chars();
    match it.next() {
        Some(c) => c.to_uppercase().collect::<String>() + it.as_str(),
        None => String::new(),
    }
}

/// `2m 43s`, `33s`, `1h 02m`.
pub fn dur(s: f64) -> String {
    let t = s.max(0.0).round() as u64;
    match t {
        0..=59 => format!("{t}s"),
        60..=3599 => format!("{}m {:02}s", t / 60, t % 60),
        _ => format!("{}h {:02}m", t / 3600, t % 3600 / 60),
    }
}

/// `+12:16` (minutes and seconds after the start).
pub fn offset(s: f64) -> String {
    let t = s.max(0.0).round() as u64;
    format!("+{}:{:02}", t / 60, t % 60)
}

/// The text that says what a run was for: from the run input, a title (first line) and the rest.
pub const TASK_KEYS: [&str; 11] = ["task", "title", "request", "goal", "issue", "prompt", "query", "input", "question", "message", "description"];

pub fn title_of_input(input: &str, fallback: &str) -> (String, String) {
    let text = match json::parse(input) {
        Ok(v @ Value::Obj(_)) => TASK_KEYS
            .iter()
            .find_map(|k| v.get(k).and_then(|x| x.str()).filter(|s| !s.trim().is_empty()).map(str::to_string))
            .or_else(|| match &v {
                Value::Obj(items) => items.iter().find_map(|(_, x)| x.str().filter(|s| !s.trim().is_empty()).map(str::to_string)),
                _ => None,
            }),
        Ok(Value::Str(s)) if !s.trim().is_empty() => Some(s),
        _ => None,
    };
    text.map_or_else(|| (fallback.to_string(), String::new()), |t| title_and_rest(&t))
}

/// The same from the state a run ended with, for a run without input (one that was retried). Only the keys that name
/// a task count here: any other text is a result.
pub fn title_of_output(output: &str) -> Option<(String, String)> {
    let state = json::parse(output).ok()?;
    let text = TASK_KEYS.iter().find_map(|k| state.get(k).and_then(|x| x.str()).filter(|s| !s.trim().is_empty()))?;
    Some(title_and_rest(text))
}

fn title_and_rest(text: &str) -> (String, String) {
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = lines.next().unwrap_or("").to_string();
    let rest: Vec<&str> = lines.collect();
    let (title, mut sub) = if first.chars().count() > 80 {
        let cut: String = first.chars().take(80).collect();
        let at = cut.rfind(' ').filter(|i| *i > 40).unwrap_or(cut.len());
        (format!("{}…", cut[..at].trim_end()), first[at..].trim().to_string())
    } else {
        (first, String::new())
    };
    if !rest.is_empty() {
        if !sub.is_empty() {
            sub.push(' ');
        }
        sub.push_str(&rest.join(" "));
    }
    if sub.chars().count() > 200 {
        sub = sub.chars().take(200).collect::<String>() + "…";
    }
    (title, sub)
}

pub fn one_line(s: &str, max: usize) -> String {
    let flat = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() > max {
        flat.chars().take(max).collect::<String>() + "…"
    } else {
        flat
    }
}

/// A report of a run the app holds (the one in front, or a saved run replayed). `now` is the UI clock, used only
/// while the run is going.
pub fn from_run(run: &RunState, id: &str, source: &str, workflow: &str, started_unix: Option<u64>, now: f64) -> RunReport {
    let mut r = RunReport::blank(source, id);
    r.workflow = workflow.to_string();
    r.started_unix = started_unix;
    let (title, subtitle) = title_of_input(&run.input, workflow);
    r.title = title;
    r.subtitle = subtitle;
    r.live = run.active();
    r.status = match run.status {
        RunStatus::Idle => Status::Unknown,
        RunStatus::Running => Status::Running,
        RunStatus::Waiting => Status::Waiting,
        RunStatus::Finished => Status::Completed,
        RunStatus::Failed if run.stopped => Status::Stopped,
        RunStatus::Failed => Status::Failed,
    };
    let started = run.started;
    let run_end = match started {
        None => 0.0,
        Some(s) if run.active() => (now - s).max(0.0),
        Some(s) => run.finished.map_or(0.0, |f| (f - s).max(0.0)),
    };
    r.seconds = started.map(|_| run_end);

    // Cached tokens per group: one pass over the lines.
    let mut cached = vec![0u64; run.groups.len()];
    for l in run.lines.iter().filter(|l| l.kind == LineKind::Llm) {
        if let Some(g) = l.group.filter(|g| *g < cached.len()) {
            cached[g] += l.call.cached.min(l.call.tokens_in);
        }
    }
    let mut groups = vec![];
    for (gi, g) in run.groups.iter().enumerate().filter(|(_, g)| !g.intro) {
        let pass = r.passes.len();
        groups.push(gi);
        let end = g.end.unwrap_or(run_end).max(g.start);
        // from the question to the end of the pass: the reply ends the pass, so the wait runs to its end
        let waited = g.waits_from.map_or(0.0, |from| end - from.clamp(g.start, end));
        let active = end - g.start - waited;
        // a wait under half a second is not worth a mention
        let wait_note = if waited >= 0.5 { format!(", after waiting {} for a reply", dur(waited)) } else { String::new() };
        r.passes.push(Pass {
            n: r.passes.len() + 1,
            agent: label(&g.node),
            result: match g.state {
                GroupState::Running => PassResult::Running,
                GroupState::Waiting => PassResult::Waiting,
                GroupState::Done => PassResult::Done,
                GroupState::Failed => PassResult::Failed,
                GroupState::Stopped => PassResult::Stopped,
            },
            start: g.start,
            secs: active,
            waited,
            tools: Some(g.tools),
            input: Some(g.tokens_in),
            cached: Some(cached[gi]),
            output: Some(g.tokens_out),
            iteration: g.iteration,
            update: run.lines.iter().rev().find(|l| l.kind == LineKind::Update && l.group == Some(gi)).map(|l| l.body.clone()),
            group: Some(gi),
            checkpoint: g.checkpoint.is_some(),
        });
        let name = label(&g.node);
        let tools = match g.tools {
            0 => "no tool calls".to_string(),
            1 => "1 tool call".to_string(),
            n => format!("{n} tool calls"),
        };
        match g.state {
            GroupState::Done => r.activity.push(Activity { t: end, agent: name.clone(), text: format!("The pass finished in {} with {tools}{wait_note}.", dur(active)), pass: Some(pass) }),
            GroupState::Failed => {
                let why = run.node_err.get(&g.node).map(|e| format!(": {}", one_line(e, 140))).unwrap_or_default();
                r.activity.push(Activity { t: end, agent: name.clone(), text: format!("The pass failed after {}{wait_note}{why}", dur(active)), pass: Some(pass) });
            }
            GroupState::Waiting => r.activity.push(Activity { t: g.start, agent: name.clone(), text: "The pass is waiting for input.".to_string(), pass: Some(pass) }),
            GroupState::Running => r.activity.push(Activity { t: g.start, agent: name.clone(), text: "The pass started.".to_string(), pass: Some(pass) }),
            GroupState::Stopped => r.activity.push(Activity { t: end, agent: name.clone(), text: "The pass was stopped.".to_string(), pass: Some(pass) }),
        }
    }
    r.activity.reverse();
    r.steps = steps::build(run, &groups);
    r.intro = run.lines.iter().filter(|l| l.kind != LineKind::Node && l.group.and_then(|g| run.groups.get(g)).is_some_and(|g| g.intro)).map(|l| (l.title.clone(), l.body.clone())).collect();
    r.final_state = run.final_state.clone().zip(run.final_json.clone());
    r.dropped = run.dropped;

    r.tokens = Some(run.tok);
    let (llm, tools, _, _) = run.totals();
    r.model_calls = Some(llm);
    r.tool_calls = Some(tools);
    r.calls = run.history.iter().filter(|c| c.llm && c.tokens_in > 0).map(|c| CallSample { input: c.tokens_in, cached: c.cached }).collect();
    r.entries = Some(run.lines.len() as u32);
    r.model = run.lines.iter().rev().find(|l| l.kind == LineKind::Llm && !l.call.name.is_empty()).map(|l| l.call.name.clone());

    let agents = r.agents();
    let (head, detail) = match r.status {
        Status::Completed => ("The run finished cleanly".to_string(), format!("{} pass{} across {} agent{} in {}.", r.passes.len(), if r.passes.len() == 1 { "" } else { "es" }, agents.len(), if agents.len() == 1 { "" } else { "s" }, dur(run_end))),
        Status::Failed => {
            let why = run.node_err.iter().next().map(|(n, e)| format!("{}: {}", label(n), one_line(e, 220)));
            ("The run failed".to_string(), why.unwrap_or_else(|| "It ended with an error.".to_string()))
        }
        Status::Stopped => ("The run was stopped".to_string(), "It was ended before the last step finished.".to_string()),
        Status::Running => {
            let at = r.passes.iter().rev().find(|p| p.result == PassResult::Running).map(|p| p.agent.clone());
            ("The run is in progress".to_string(), at.map_or("Waiting for the first step.".to_string(), |a| format!("{a} is running.")))
        }
        Status::Waiting => ("The run is waiting".to_string(), "It is held for your input or at a breakpoint.".to_string()),
        Status::Unknown => ("Nothing has run yet".to_string(), "Run the workflow, or pick a saved run.".to_string()),
    };
    r.headline = head;
    r.detail = detail;
    r.final_note = run.results.last().map(|n| one_line(&n.text, 260)).filter(|s| !s.is_empty());
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_comes_from_the_task_in_the_input() {
        let (t, s) = title_of_input(r#"{"task": "Refresh app icons in MacMuster\nApp icons take too long to update.", "other": "x"}"#, "wf");
        assert_eq!(t, "Refresh app icons in MacMuster");
        assert_eq!(s, "App icons take too long to update.");
        // No known key: the first text value.
        assert_eq!(title_of_input(r#"{"n": 3, "zzz": "hello"}"#, "wf").0, "hello");
        // Nothing to read: the workflow's name.
        assert_eq!(title_of_input("{}", "My flow"), ("My flow".to_string(), String::new()));
        assert_eq!(title_of_input("not json", "My flow").0, "My flow");
        // A long first line is cut at a word and the rest moves to the subtitle.
        let long = format!("{{\"task\": \"{}\"}}", "word ".repeat(30));
        let (t, s) = title_of_input(&long, "wf");
        assert!(t.ends_with('…') && t.chars().count() <= 81, "{t}");
        assert!(!s.is_empty());
    }

    #[test]
    fn small_formats() {
        assert_eq!(dur(33.0), "33s");
        assert_eq!(dur(163.0), "2m 43s");
        assert_eq!(dur(3720.0), "1h 02m");
        assert_eq!(offset(736.0), "+12:16");
        assert_eq!(label("final_report"), "Final report");
        assert_eq!(pct(Some(84), Some(100)), Some(84));
        assert_eq!(pct(Some(5), Some(0)), None);
        assert_eq!(pct(None, Some(5)), None);
    }

    #[test]
    fn a_replayed_run_becomes_a_report() {
        let text = [
            r#"{"k":"head","v":1,"workflow":"wf","mock":true,"unix":1000,"input":"{\"task\": \"Fix the thing\"}"}"#,
            r#"{"k":"ev","t":0.5,"e":{"event":"node_start","node":"dev_agent"}}"#,
            r#"{"k":"ev","t":1.0,"e":{"event":"llm_end","node":"dev_agent","model":"m-1","ms":500,"text":"x","input_tokens":1000,"output_tokens":20,"cached_tokens":900}}"#,
            r#"{"k":"ev","t":2.0,"e":{"event":"tool_end","node":"dev_agent","tool":"grep","ms":100,"output":"o"}}"#,
            r#"{"k":"ev","t":3.0,"e":{"event":"node_end","node":"dev_agent"}}"#,
            r#"{"k":"ev","t":4.0,"e":{"event":"done","state":{"report":"All good"}}}"#,
        ]
        .join("\n");
        let run = RunState::replay(&text).expect("replays");
        let r = from_run(&run, "run-1000", "local", "wf", Some(1000), 0.0);
        assert_eq!(r.title, "Fix the thing");
        assert_eq!(r.status, Status::Completed);
        assert_eq!(r.passes.len(), 1);
        let p = &r.passes[0];
        assert_eq!((p.agent.as_str(), p.result, p.tools, p.input, p.cached, p.output), ("Dev agent", PassResult::Done, Some(1), Some(1000), Some(900), Some(20)));
        assert_eq!(r.calls, vec![CallSample { input: 1000, cached: 900 }]);
        assert_eq!((p.secs, p.waited), (2.5, 0.0), "no wait: the pass runs from 0.5 s to its node_end at 3 s");
        assert!(r.activity.iter().all(|a| !a.text.contains("waiting")), "no wait, nothing about one");
        assert_eq!(r.model.as_deref(), Some("m-1"));
        assert_eq!(r.tokens.map(|t| (t.input, t.cached, t.output)), Some((1000, 900, 20)));
        assert_eq!((r.model_calls, r.tool_calls), (Some(1), Some(1)));
        assert!((r.cache_pct().unwrap_or(0.0) - 90.0).abs() < 0.01);
        assert!(r.activity.iter().any(|a| a.agent == "Dev agent" && a.text.contains("1 tool call")), "{:?}", r.activity);
        assert!(!r.live);
    }

    #[test]
    fn a_pass_shows_the_time_it_waited_for_a_reply_apart_from_its_own_time() {
        let text = [
            r#"{"k":"head","v":1,"workflow":"wf","mock":true,"unix":1000,"input":"{}"}"#,
            r#"{"k":"ev","t":1.0,"e":{"event":"node_start","node":"approve"}}"#,
            r#"{"k":"ev","t":3.0,"e":{"event":"interrupt","value":["Approve?"],"next":["approve"]}}"#,
            r#"{"k":"reply","t":9.0}"#,
            r#"{"k":"ev","t":9.5,"e":{"event":"node_start","node":"approve"}}"#,
            r#"{"k":"ev","t":10.0,"e":{"event":"node_end","node":"approve","ms":500}}"#,
            r#"{"k":"ev","t":10.0,"e":{"event":"done","state":{}}}"#,
        ]
        .join("\n");
        let run = RunState::replay(&text).expect("replays");
        let r = from_run(&run, "run-1000", "local", "wf", Some(1000), 0.0);
        // the first pass ran from 1 s to the reply at 9 s: 2 s of its own, 6 s waiting; the second pass is 0.5 s
        let first = &r.passes[0];
        assert_eq!((first.secs, first.waited), (2.0, 6.0));
        assert_eq!(r.passes[1].waited, 0.0);
        assert!(r.activity.iter().any(|a| a.text == "The pass finished in 2s with no tool calls, after waiting 6s for a reply."), "{:?}", r.activity);
    }
}
