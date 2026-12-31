//! The "Run" tab: a status header, a control bar, the input pane (left) and the log (right).
//!
//! The log is grouped by node execution: a header per node (status, name, time, calls, tokens) that
//! folds its work into turns (one model call plus the tool calls after it, one line each, see
//! `runturn`) and its result. Code-like text scrolls sideways in its own block (or
//! wraps, see the "Wrap" chip); prose wraps. Layout rules that matter here:
//! * a `Frame` takes the layout of the ui it is shown in, so rows are built from a vertical child ui
//!   placed at a fixed width (`child_row`), never from a frame inside `horizontal`;
//! * headers, tags and timestamps are painted at computed positions; only text blocks use egui layout.

use std::collections::{HashMap, HashSet};

use egui::{pos2, vec2, Align, Align2, Color32, Layout, Rect, RichText, ScrollArea, Sense, Shape, Stroke, TextWrapMode, Ui, UiBuilder};

use crate::app::App;
use crate::env;
use crate::runturn::{self, Row, Turn};
use crate::runview::*;
use crate::theme::*;
use crate::ui_kit as kit;

const HEADER_H: f32 = 32.0;
const TAG_W: f32 = 50.0;
const TIME_W: f32 = 58.0;
/// Lines of a text block shown before "Show more".
const BLOCK_LINES: usize = 12;
const BLOCK_CHARS: usize = 4000;

// ---- small helpers -----------------------------------------------------------------------------

/// `51630` -> `51.6k`.
pub fn tokens(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{:.1}k", n as f64 / 1000.0),
        _ => format!("{:.1}M", n as f64 / 1_000_000.0),
    }
}

fn elapsed_of(run: &RunState, now: f64) -> f64 {
    run.started.map(|s| run.finished.unwrap_or(now) - s).unwrap_or(0.0).max(0.0)
}

/// What state the run is in, in a word or two, and its colour. `None` before the first run.
pub fn state_word(run: &RunState) -> Option<(&'static str, Color32)> {
    match run.status {
        RunStatus::Idle => None,
        RunStatus::Running if run.pause_asked => Some(("Pausing", pal().amber_text)),
        RunStatus::Running => Some(("Running", pal().primary)),
        RunStatus::Waiting if run.paused => Some(("Paused", pal().amber_text)),
        RunStatus::Waiting => Some(("Needs your reply", pal().amber_text)),
        RunStatus::Finished => Some(("Finished", pal().success)),
        RunStatus::Failed if run.stopped => Some(("Stopped", pal().muted)),
        RunStatus::Failed => Some(("Failed", pal().danger)),
    }
}

/// The mark on the Run tab: a yellow pulsing dot while running, an amber ring while the run waits, then a tick
/// (finished), a cross (failed) or a grey square (stopped), each in its colour. Nothing before the first run. It stays until the next run starts.
pub fn tab_dot(p: &egui::Painter, c: egui::Pos2, run: &RunState, now: f64) {
    match run.status {
        RunStatus::Idle => {}
        RunStatus::Running => {
            // one pulse every 1.2 s, never fully gone
            let a = 0.6 + 0.4 * (now * std::f64::consts::TAU / 1.2).cos();
            p.circle_filled(c, 4.0, RUN_YELLOW.gamma_multiply(a as f32));
            p.ctx().request_repaint_after(std::time::Duration::from_millis(50));
        }
        RunStatus::Waiting => {
            p.circle_stroke(c, 3.5, Stroke::new(1.8, pal().glyph_amber));
        }
        _ => {
            let Some((_, color)) = state_word(run) else { return };
            // finished, failed and stopped also differ in shape
            if run.status == RunStatus::Finished {
                crate::canvas::run_badge(p, NodeRun::Done, c, 6.0, color);
            } else if !run.stopped {
                crate::canvas::run_badge(p, NodeRun::Failed, c, 6.0, color);
            } else {
                p.rect_filled(egui::Rect::from_center_size(c, egui::vec2(8.0, 8.0)), 1.0, color);
            }
        }
    }
}

/// The run's state and time in a line, the tooltip of the Run tab: `Running · 8m 25s`.
pub fn status_line(run: &RunState, now: f64) -> String {
    let t = secs(elapsed_of(run, now));
    match run.status {
        RunStatus::Idle => "Ready".to_string(),
        RunStatus::Running if run.pause_asked => format!("Pausing before the next step · {t}"),
        RunStatus::Running => format!("Running · {t}"),
        RunStatus::Waiting if run.paused => format!("Paused · {t}"),
        RunStatus::Waiting => format!("Waiting for your reply · {t}"),
        RunStatus::Finished => format!("Finished in {t}"),
        RunStatus::Failed if run.stopped => format!("Stopped after {t}"),
        RunStatus::Failed => format!("Failed after {t}"),
    }
}

/// One figure of the strip under the control bar.
#[derive(Clone, Debug, PartialEq)]
pub struct Kpi {
    pub label: &'static str,
    pub value: String,
    pub sub: String,
    /// Small chart on the right of the tile (prompt sizes), when there is enough to draw.
    pub spark: Vec<u64>,
    /// Half as wide as the other tiles.
    pub half: bool,
    /// A coloured word that starts the sub line.
    pub lead: Option<(&'static str, Color32)>,
    /// Shown on hover; empty for none.
    pub tip: String,
}

fn secs_short(ms: f64) -> String {
    let s = ms / 1000.0;
    if s < 10.0 {
        format!("{s:.1} s")
    } else {
        secs(s)
    }
}

/// The figures of a run: calls, how long it has taken and on what, the token breakup the provider reported and how
/// big the prompt has grown. Always six, zeros before anything ran. No money: prices change too often to keep right here.
pub fn kpis(run: &RunState, now: f64) -> Vec<Kpi> {
    let (llm, tools, _, _) = run.totals();
    let t = run.tok;
    // nothing to report yet is not the same as a provider that reports nothing
    let early = llm == 0 && (run.active() || tools == 0);
    let tool_n = run.history.iter().filter(|p| !p.llm).count().max(1) as f64;
    let in_sub = if early {
        String::new()
    } else if t.input == 0 {
        "not reported".to_string()
    } else if t.cached > 0 {
        format!("{} cached ({}%) · {} new", tokens(t.cached), t.cached * 100 / t.input, tokens(t.fresh()))
    } else {
        format!("{} new · no cache hits reported", tokens(t.fresh()))
    };
    let out_sub = if t.reasoning > 0 { format!("{} reasoning · {} answer", tokens(t.reasoning), tokens(t.output - t.reasoning)) } else if t.output == 0 && !early { "not reported".to_string() } else { String::new() };
    let time_value = if run.status == RunStatus::Idle { "–".to_string() } else { secs(elapsed_of(run, now)) };
    let (time_sub, time_tip) = match run.time_split() {
        Some((m, k)) => (format!("{:.0}% model", m * 100.0), format!("{:.0}% of the working time in the model, {:.0}% in tools ({}). The total also counts waiting for your reply.", m * 100.0, k * 100.0, secs(run.tool_ms as f64 / 1000.0))),
        None => (String::new(), String::new()),
    };
    let sizes = run.context_sizes();
    let (ctx_value, ctx_sub) = match (sizes.last(), run.context_trend()) {
        (Some(last), Some(d)) if d > 0 => (tokens(*last), format!("+{} per call", tokens(d as u64))),
        (Some(last), Some(d)) if d < 0 => (tokens(*last), format!("−{} per call", tokens(d.unsigned_abs()))),
        (Some(last), _) => (tokens(*last), "per model call".to_string()),
        (None, _) => ("–".to_string(), if early { String::new() } else { "not reported".to_string() }),
    };
    let tile = |label, value, sub| Kpi { label, value, sub, spark: vec![], half: false, lead: None, tip: String::new() };
    vec![
        Kpi { half: true, ..tile("Model calls", llm.to_string(), run.avg_model_secs().map(|a| format!("avg {}", secs_short(a * 1000.0))).unwrap_or_default()) },
        Kpi { half: true, ..tile("Tool calls", tools.to_string(), if llm + tools == 0 { String::new() } else { format!("avg {}", secs_short(run.tool_ms as f64 / tool_n)) }) },
        Kpi { lead: state_word(run), tip: time_tip, ..tile("Total run time", time_value, time_sub) },
        tile("Input tokens", tokens(t.input), in_sub),
        tile("Output tokens", tokens(t.output), out_sub),
        Kpi { spark: if sizes.len() >= 3 { sizes } else { vec![] }, ..tile("Context size", ctx_value, ctx_sub) },
    ]
}

/// Something worth the user's attention while a run is going.
#[derive(Clone, Debug, PartialEq)]
pub struct Alert {
    pub text: String,
    /// A loop hint can be dismissed; a stall clears itself.
    pub loop_hint: bool,
}

/// The reply of a model call that is still arriving (`llm_token` events), under its node's turns.
fn live_reply(ui: &mut egui::Ui, text: &str, indent: f32) {
    egui::Frame::NONE.inner_margin(egui::Margin { left: indent as i8, right: 8, top: 2, bottom: 6 }).show(ui, |ui| {
        ui.label(egui::RichText::new("model is writing…").small().color(pal().muted));
        ui.add(egui::Label::new(egui::RichText::new(text).monospace().size(11.5)).wrap());
    });
}

pub fn alert(run: &RunState, now: f64) -> Option<Alert> {
    if !run.active() {
        return None;
    }
    if let Some(a) = &run.loop_alert {
        let tail = if run.loop_stop > 0 { format!(" The run stops by itself at {}.", run.loop_stop) } else { " Settings > Run has an auto-stop for this.".to_string() };
        return Some(Alert { text: format!("Possible loop: {} made {} similar “{}” calls lately.{tail}", a.node, a.count, a.tool), loop_hint: true });
    }
    if run.status == RunStatus::Running {
        let mut nodes: Vec<&String> = run.activity.keys().collect();
        nodes.sort();
        for n in nodes {
            if let Some(avg) = run.stalled_model_call(n, now) {
                let waited = now - run.activity[n].what_since;
                return Some(Alert { text: format!("{n} has waited {} for a model reply (a call takes {} on average). The provider may be slow or rate limiting.", secs(waited), secs_short(avg * 1000.0)), loop_hint: false });
            }
        }
        if let Some((n, fresh)) = run.cache_collapse() {
            return Some(Alert {
                text: format!("{n}: the prompt cache stopped matching, so each model call re-reads about {} tokens (slower and dearer). Usually a prompt that changes between calls; check the node's clearing of old tool results.", tokens(fresh)),
                loop_hint: false,
            });
        }
    }
    None
}

/// The chat's share of the Run tab until its divider is dragged, and its widest when it has the tab to itself.
const CHAT_SHARE: f32 = 0.42;
const FOCUS_W: f32 = 900.0;
const KPI_H: f32 = 58.0;

/// Draws the tiles and returns where each one is.
fn kpi_strip(p: &egui::Painter, r: Rect, items: &[Kpi]) -> Vec<Rect> {
    let gap = 8.0;
    let units: f32 = items.iter().map(|k| if k.half { 0.5 } else { 1.0 }).sum();
    let unit = (r.width() - gap * (items.len() as f32 - 1.0)) / units;
    let mut left = r.left();
    let mut tiles = vec![];
    for k in items {
        let w = if k.half { unit * 0.5 } else { unit };
        let tile = Rect::from_min_size(pos2(left, r.top()), vec2(w, r.height()));
        left += w + gap;
        tiles.push(tile);
        p.rect_filled(tile, cr(8.0), pal().panel);
        p.rect_stroke(tile, cr(8.0), Stroke::new(1.0, pal().node_border), egui::StrokeKind::Inside);
        let spark_w = if k.spark.is_empty() { 0.0 } else { (w * 0.3).min(70.0) };
        let text_w = tile.width() - 20.0 - spark_w;
        // A narrow window leaves a half tile no room for its full label.
        let label = match k.label {
            "Model calls" if fit(p, k.label, 10.5, false, text_w) != k.label => "Models",
            "Tool calls" if fit(p, k.label, 10.5, false, text_w) != k.label => "Tools",
            l => l,
        };
        text(p, pos2(tile.left() + 10.0, tile.top() + 11.0), Align2::LEFT_CENTER, &fit(p, label, 10.5, false, text_w), 10.5, W::Medium, false, pal().muted);
        text(p, pos2(tile.left() + 10.0, tile.top() + 29.0), Align2::LEFT_CENTER, &fit(p, &k.value, 17.0, false, text_w), 17.0, W::Bold, false, pal().ink);
        let mut x = tile.left() + 10.0;
        let y = tile.top() + 46.0;
        let mut sub = k.sub.clone();
        if let Some((word, color)) = k.lead {
            let drawn = text(p, pos2(x, y), Align2::LEFT_CENTER, &fit(p, word, 10.5, false, tile.width() - 20.0), 10.5, W::Medium, false, color);
            x = drawn.right();
            if !sub.is_empty() {
                sub = format!(" · {sub}");
            }
        }
        if !sub.is_empty() {
            text(p, pos2(x, y), Align2::LEFT_CENTER, &fit(p, &sub, 10.5, false, (tile.right() - 10.0 - x).max(0.0)), 10.5, W::Regular, false, pal().muted);
        }
        if spark_w > 0.0 {
            let (lo, hi) = (*k.spark.iter().min().unwrap_or(&0) as f32, *k.spark.iter().max().unwrap_or(&1) as f32);
            let area = Rect::from_min_max(pos2(tile.right() - 10.0 - spark_w, tile.top() + 14.0), pos2(tile.right() - 10.0, tile.top() + 32.0));
            let last = k.spark.len().saturating_sub(40);
            let pts: Vec<egui::Pos2> = k.spark[last..].iter().enumerate().map(|(j, v)| {
                let x = area.left() + area.width() * j as f32 / (k.spark.len() - last - 1).max(1) as f32;
                let y = area.bottom() - area.height() * (*v as f32 - lo) / (hi - lo).max(1.0);
                pos2(x, y)
            }).collect();
            p.add(Shape::line(pts, Stroke::new(1.5, pal().primary)));
        }
    }
    tiles
}

/// A node of the workflow rail: its name as the log shows it, and how its run is going.
#[derive(Clone, Debug, PartialEq)]
pub struct RailNode {
    pub ident: String,
    pub name: String,
    pub state: Option<NodeRun>,
    pub runs: u32,
}

impl RunState {
    /// The nodes of the workflow in graph order (start, end and routers left out), then any node that ran but
    /// is not in the graph. Empty until the run reported a node.
    pub fn rail(&self, graph: &crate::model::Graph) -> Vec<RailNode> {
        if self.node_run.is_empty() && self.groups.iter().all(|g| g.intro) {
            return vec![];
        }
        let mut out: Vec<RailNode> = graph
            .nodes
            .iter()
            .filter(|n| !matches!(n.kind, crate::model::Kind::Start | crate::model::Kind::End | crate::model::Kind::Conditional))
            .map(|n| RailNode { ident: n.ident.clone(), name: n.name.clone(), state: self.node_run.get(&n.ident).copied(), runs: self.node_count.get(&n.ident).copied().unwrap_or(0) })
            .collect();
        for g in self.groups.iter().filter(|g| !g.intro) {
            if !g.node.starts_with("__") && !out.iter().any(|n| n.ident == g.node) {
                out.push(RailNode { ident: g.node.clone(), name: g.node.clone(), state: self.node_run.get(&g.node).copied(), runs: self.node_count.get(&g.node).copied().unwrap_or(0) });
            }
        }
        out
    }
}

fn rail_color(s: Option<NodeRun>) -> Color32 {
    match s {
        Some(NodeRun::Running) => pal().primary,
        Some(NodeRun::Waiting) => pal().amber_text,
        Some(NodeRun::Done) => pal().success,
        Some(NodeRun::Failed) => pal().danger,
        None => pal().label_border,
    }
}

/// A chip with a status dot. Returns true when clicked.
fn rail_chip(ui: &mut Ui, n: &RailNode, on: bool) -> bool {
    use egui::text::{LayoutJob, TextFormat};
    let mut job = LayoutJob::default();
    let fmt = |color: Color32| TextFormat { font_id: egui::FontId::proportional(11.5), color, ..Default::default() };
    job.append("● ", 0.0, fmt(rail_color(n.state)));
    job.append(&n.name, 0.0, fmt(if on { pal().primary } else { pal().ink }));
    if n.runs > 1 {
        job.append(&format!(" ×{}", n.runs), 0.0, fmt(pal().muted));
    }
    let (fill, edge) = if on { (pal().primary_soft, pal().label_border) } else { (pal().panel, pal().border) };
    let b = egui::Button::new(job).fill(fill).stroke(Stroke::new(1.0, edge)).corner_radius(cr(11.0)).min_size(vec2(0.0, 22.0));
    ui.add(b).on_hover_text(format!("{} · click to show only this node's log", n.ident)).clicked()
}

fn plural(n: u32, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

pub(crate) fn state_color(s: GroupState) -> Color32 {
    match s {
        GroupState::Running => pal().primary,
        GroupState::Waiting => pal().amber_text,
        GroupState::Done => pal().success,
        GroupState::Failed => pal().danger,
        GroupState::Stopped => pal().muted,
    }
}

fn tag_of(kind: LineKind) -> (&'static str, Color32, Color32) {
    match kind {
        LineKind::Llm => ("model", pal().blue_text, pal().tile_blue),
        LineKind::Prompt => ("prompt", pal().blue_text, pal().tile_blue),
        LineKind::Tool => ("tool", pal().success, pal().tile_green),
        LineKind::Update => ("result", pal().primary, pal().primary_soft),
        LineKind::Error => ("error", pal().danger, pal().danger_soft),
        LineKind::Waiting => ("waiting", pal().amber_text, pal().tile_amber),
        LineKind::Done => ("done", pal().success, pal().tile_green),
        LineKind::Log => ("print", pal().muted, pal().grey_tag),
        LineKind::Info | LineKind::Node => ("info", pal().muted, pal().grey_tag),
    }
}

/// Which line kinds a filter lets through (a node's header always shows).
fn kind_shown(f: LogFilter, k: LineKind) -> bool {
    match f {
        LogFilter::All => true,
        LogFilter::Nodes => !matches!(k, LineKind::Llm | LineKind::Prompt | LineKind::Tool | LineKind::Update | LineKind::Log),
        LogFilter::Model => matches!(k, LineKind::Llm | LineKind::Prompt | LineKind::Error),
        LogFilter::Tools => matches!(k, LineKind::Tool | LineKind::Error),
        LogFilter::Errors => k == LineKind::Error,
    }
}

/// Lines whose title folds their text: what the model was given, and what a node returned.
fn foldable(k: LineKind) -> bool {
    matches!(k, LineKind::Prompt | LineKind::Update)
}

fn matches_query(l: &RunLine, q: &str) -> bool {
    q.is_empty() || [&l.title, &l.body, &l.detail, &l.node].iter().any(|s| s.to_lowercase().contains(q))
}

/// A prompt line as text: the system prompt, then the user prompt, each under its label.
fn prompt_text(l: &RunLine) -> String {
    [("System", &l.detail), ("User", &l.body)].iter().filter(|(_, t)| !t.is_empty()).map(|(n, t)| format!("{n}:\n{t}")).collect::<Vec<_>>().join("\n\n")
}

/// What "copy" puts on the clipboard for a line.
fn copy_text(l: &RunLine) -> String {
    match l.kind {
        LineKind::Tool if !l.detail.is_empty() => format!("{}\n{}", l.detail, l.body),
        LineKind::Prompt => prompt_text(l),
        _ if l.body.is_empty() => l.title.clone(),
        _ => l.body.clone(),
    }
}

impl RunState {
    /// Seconds a group took (still counting while it runs), when known.
    pub fn group_secs(&self, g: &LogGroup, now: f64) -> Option<f64> {
        if g.intro {
            return None;
        }
        let started = self.started?;
        match g.end {
            Some(e) => Some((e - g.start).max(0.0)),
            None if matches!(g.state, GroupState::Running | GroupState::Waiting) => Some((now - started - g.start).max(0.0)),
            None => None,
        }
    }

    fn group_is_latest(&self, g: &LogGroup, gi: usize) -> bool {
        !g.intro && !self.groups.iter().skip(gi + 1).any(|o| !o.intro && o.node == g.node)
    }

    /// The whole log as plain text (what "Copy log" copies).
    pub fn log_text(&self) -> String {
        let mut out = String::new();
        for l in &self.lines {
            let child = l.group.is_some() && l.kind != LineKind::Node;
            let pad = if child { "    " } else { "" };
            if l.kind == LineKind::Node {
                let g = l.group.and_then(|gi| self.groups.get(gi));
                let run = g.filter(|g| g.iteration > 1).map(|g| format!(" (run {})", g.iteration)).unwrap_or_default();
                out.push_str(&format!("[+{}] {}{}\n", secs(l.at), l.title, run));
                continue;
            }
            if l.kind == LineKind::Log {
                out.push_str(&format!("{}\n", l.body));
                continue;
            }
            out.push_str(&format!("{pad}[+{}] {}\n", secs(l.at), l.title));
            if l.kind == LineKind::Prompt {
                for line in prompt_text(l).lines() {
                    out.push_str(&format!("{pad}    {line}\n"));
                }
                continue;
            }
            let label = match l.kind {
                LineKind::Tool => "input: ",
                LineKind::Llm => "prompt: ",
                _ => "",
            };
            for (i, line) in l.detail.lines().enumerate() {
                out.push_str(&format!("{pad}    {}{line}\n", if i == 0 { label } else { "" }));
            }
            for line in l.body.lines() {
                out.push_str(&format!("{pad}    {line}\n"));
            }
        }
        out
    }

    pub fn fold_all(&mut self, open: bool) {
        for (gi, g) in self.groups.iter_mut().enumerate() {
            g.open = Some(open);
            if open {
                self.turns_all.insert(gi);
            }
        }
        if !open {
            self.turns_all.clear();
            self.turn_open.clear();
        }
        self.line_open.clear();
        let foldable: Vec<usize> = (0..self.lines.len()).filter(|&i| foldable(self.lines[i].kind)).collect();
        self.line_open.extend(foldable.into_iter().map(|i| (i, open)));
    }

    /// Whether the prompt / result line `li` shows its text (they start folded; a click unfolds one).
    pub fn line_is_open(&self, li: usize) -> bool {
        self.line_open.get(&li).copied().unwrap_or(false)
    }
}

// ---- painting ----------------------------------------------------------------------------------

pub(crate) fn chevron(p: &egui::Painter, c: egui::Pos2, open: bool, color: Color32) {
    let pts = if open { vec![c + vec2(-4.0, -2.0), c + vec2(4.0, -2.0), c + vec2(0.0, 3.0)] } else { vec![c + vec2(-2.0, -4.0), c + vec2(-2.0, 4.0), c + vec2(3.0, 0.0)] };
    p.add(Shape::convex_polygon(pts, color, Stroke::NONE));
}

/// The status marker of a group: a spinner while running, else a dot (a ring when paused).
pub fn marker(p: &egui::Painter, c: egui::Pos2, st: GroupState, now: f64) {
    let col = state_color(st);
    match st {
        GroupState::Running => {
            let a0 = (now * 5.0) as f32;
            let pts: Vec<egui::Pos2> = (0..=14)
                .map(|i| {
                    let a = a0 + i as f32 * 0.11 * std::f32::consts::PI;
                    c + vec2(a.cos(), a.sin()) * 5.0
                })
                .collect();
            p.add(Shape::line(pts, Stroke::new(1.8, col)));
        }
        GroupState::Waiting => {
            p.circle_stroke(c, 4.5, Stroke::new(1.8, col));
        }
        _ => {
            p.circle_filled(c, 4.5, col);
        }
    }
}

fn pill(p: &egui::Painter, left_top: egui::Pos2, label: &str, fg: Color32, bg: Color32) {
    let r = Rect::from_min_size(left_top, vec2(TAG_W - 4.0, 17.0));
    p.rect_filled(r, cr(4.0), bg);
    text(p, r.center(), Align2::CENTER_CENTER, label, 11.0, W::Medium, false, fg);
}

// ---- the log -----------------------------------------------------------------------------------

/// A block of text: code-like text in a box that scrolls sideways (or wraps), prose wrapped. Long
/// text is cut to `BLOCK_LINES` lines with a "Show more" link.
/// The Result tab: what each node returned, node by node in the order they first returned (the latest return
/// open, earlier ones of a looping node folded), then the whole final state folded at the end.
fn result_content(ui: &mut Ui, run: &RunState) {
    let mut order: Vec<&str> = vec![];
    for r in &run.results {
        if !order.contains(&r.node.as_str()) {
            order.push(&r.node);
        }
    }
    let base = ui.scope_id();
    for node in order {
        let all: Vec<&NodeResult> = run.results.iter().filter(|r| r.node == node).collect();
        let Some(last) = all.last() else { continue };
        let id = base.with(("result", node));
        ui.horizontal(|ui| {
            ui.label(RichText::new(node).size(12.5).strong().semi(ui).color(pal().ink));
            let runs = if all.len() > 1 { format!("run {} of {} · ", last.iteration, all.len()) } else { String::new() };
            ui.label(RichText::new(format!("{runs}returned at {}", secs(last.at))).size(11.0).color(pal().muted));
            if kit::small_button(ui, "Copy", "Copy this result as JSON") {
                ui.ctx().copy_text(last.json.clone());
            }
        });
        block(ui, id.with("latest"), "", &last.text, true, true, pal().ink);
        if all.len() > 1 {
            egui::CollapsingHeader::new(RichText::new(format!("Earlier runs ({})", all.len() - 1)).size(11.5).color(pal().muted)).id_salt(id.with("earlier")).show(ui, |ui| {
                for r in all[..all.len() - 1].iter().rev() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("run {} · returned at {}", r.iteration, secs(r.at))).size(11.0).color(pal().muted));
                        if kit::small_button(ui, "Copy", "Copy this result as JSON") {
                            ui.ctx().copy_text(r.json.clone());
                        }
                    });
                    block(ui, id.with(("earlier", r.iteration)), "", &r.text, true, true, pal().ink);
                }
            });
        }
        ui.add_space(10.0);
    }
    if let Some(fs) = &run.final_state {
        egui::CollapsingHeader::new(RichText::new("Final state (everything together)").size(12.0).strong().semi(ui).color(pal().ink)).id_salt("result_final").default_open(run.results.is_empty()).show(ui, |ui| {
            block(ui, base.with("result_final_block"), "", fs, true, true, pal().ink);
        });
    }
}

fn block(ui: &mut Ui, id: egui::Id, label: &str, content: &str, mono: bool, wrap: bool, color: Color32) {
    if content.trim().is_empty() {
        return;
    }
    if !label.is_empty() {
        ui.label(RichText::new(label).size(11.5).color(pal().muted));
    }
    let total = content.lines().count();
    let expanded = ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
    // Long texts are cut until asked for: laying out megabytes every frame would stall the window.
    let long = total > BLOCK_LINES || content.len() > BLOCK_CHARS;
    let cut = !expanded && long;
    let shown: String = if cut { content.lines().take(BLOCK_LINES).collect::<Vec<_>>().join("\n").chars().take(BLOCK_CHARS).collect() } else { content.to_string() };
    let mut rt = RichText::new(shown).size(11.0).color(color);
    if mono {
        rt = rt.monospace();
    }
    if mono {
        egui::Frame::new().fill(pal().surface).stroke(Stroke::new(1.0, pal().border)).corner_radius(cr(5.0)).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if wrap {
                ui.add(egui::Label::new(rt).wrap_mode(TextWrapMode::Wrap));
            } else {
                ui.spacing_mut().scroll = egui::style::ScrollStyle::solid(); // a visible bar when the text overflows
                ScrollArea::horizontal().id_salt(id.with("h")).auto_shrink([false, true]).show(ui, |ui| {
                    ui.add(egui::Label::new(rt).wrap_mode(TextWrapMode::Extend));
                });
            }
        });
    } else {
        ui.add(egui::Label::new(rt).wrap_mode(TextWrapMode::Wrap));
    }
    if cut {
        let more = if total > BLOCK_LINES { format!("Show {} more lines", total - BLOCK_LINES) } else { "Show all".to_string() };
        if ui.link(RichText::new(more).size(11.5)).clicked() {
            ui.data_mut(|d| d.insert_temp(id, true));
        }
    } else if expanded && long && ui.link(RichText::new("Show less").size(11.5)).clicked() {
        ui.data_mut(|d| d.insert_temp(id, false));
    }
}

/// A title that folds what is below it: a chevron, the title, and while folded the first line of the text in grey.
/// True when it was clicked.
fn fold_title(ui: &mut Ui, id: egui::Id, title: &str, preview: &str, open: bool) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover());
    let resp = ui.interact(rect, id, Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    crate::app::describe(&resp, egui::Role::Button, title, Some(open));
    let p = ui.painter();
    let cy = rect.center().y;
    chevron(p, pos2(rect.left() + 5.0, cy), open, if resp.hovered() { pal().ink } else { pal().muted });
    let t = text(p, pos2(rect.left() + 15.0, cy), Align2::LEFT_CENTER, title, 11.5, W::Bold, false, pal().ink);
    if !open {
        let first = preview.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
        if !first.is_empty() {
            let shown = fit(p, first, 11.0, false, rect.right() - t.right() - 24.0);
            text(p, pos2(t.right() + 10.0, cy), Align2::LEFT_CENTER, &shown, 11.0, W::Regular, false, pal().muted);
        }
    }
    resp.on_hover_text(if open { "Fold" } else { "Unfold" }).clicked()
}

/// One line of the log: a kind tag on the left, the content in the middle, the time on the right.
/// `indent` is where the tag starts (nested lines are indented under their node's header). Prompt and result lines
/// fold: `open` says whether the text shows, and the return value is true when their title was clicked.
fn child_row(ui: &mut Ui, li: usize, l: &RunLine, wrap: bool, indent: f32, open: bool) -> bool {
    let mut clicked = false;
    let width = ui.available_width();
    let (left, top) = (ui.cursor().left(), ui.cursor().top());
    let content_w = (width - indent - TAG_W - TIME_W - 14.0).max(140.0);
    let bg = ui.painter().add(Shape::Noop);
    let id = ui.scope_id().with(("row", li));
    ui.add_space(5.0);
    let row = ui.horizontal_top(|ui| {
        ui.add_space(indent + TAG_W + 6.0);
        ui.allocate_ui_with_layout(vec2(content_w, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            match l.kind {
                LineKind::Llm => {
                    ui.add(egui::Label::new(RichText::new(&l.title).size(11.5).strong().semi(ui).color(pal().ink)).wrap_mode(TextWrapMode::Wrap));
                    block(ui, id.with("body"), "", &l.body, false, wrap, pal().ink);
                    if !l.detail.is_empty() {
                        egui::CollapsingHeader::new(RichText::new("prompt").size(11.5).color(pal().muted)).id_salt(id.with("prompt")).show(ui, |ui| {
                            block(ui, id.with("prompt-text"), "", &l.detail, false, wrap, pal().muted);
                        });
                    }
                }
                LineKind::Prompt => {
                    clicked = fold_title(ui, id.with("fold"), &l.title, if l.body.is_empty() { &l.detail } else { &l.body }, open);
                    if open {
                        block(ui, id.with("system"), "system", &l.detail, true, wrap, pal().ink);
                        block(ui, id.with("user"), "user", &l.body, true, wrap, pal().ink);
                    }
                }
                LineKind::Tool => {
                    ui.add(egui::Label::new(RichText::new(&l.title).size(11.5).strong().semi(ui).color(pal().ink)).wrap_mode(TextWrapMode::Wrap));
                    block(ui, id.with("input"), "input", &l.detail, true, wrap, pal().ink);
                    if runturn::is_short(&l.body) {
                        // "ok [exit code 0]" does not need a box of its own.
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("output").size(11.5).color(pal().muted));
                            let one_line = l.body.split_whitespace().collect::<Vec<_>>().join(" ");
                            ui.add(egui::Label::new(RichText::new(one_line).monospace().size(11.0).color(pal().ink)).wrap_mode(TextWrapMode::Truncate));
                        });
                    } else {
                        block(ui, id.with("output"), "output", &l.body, true, wrap, pal().ink);
                    }
                }
                LineKind::Update => {
                    clicked = fold_title(ui, id.with("fold"), &l.title, &l.body, open);
                    if open {
                        block(ui, id.with("body"), "", &l.body, true, wrap, pal().ink);
                    }
                }
                LineKind::Error => {
                    ui.add(egui::Label::new(RichText::new(&l.title).size(11.5).strong().semi(ui).color(pal().danger)).wrap_mode(TextWrapMode::Wrap));
                    block(ui, id.with("body"), "", &l.body, true, wrap, pal().ink);
                }
                LineKind::Log => {
                    block(ui, id.with("body"), "", &l.body, true, true, pal().muted);
                }
                LineKind::Info | LineKind::Waiting | LineKind::Done | LineKind::Node => {
                    ui.add(egui::Label::new(RichText::new(&l.title).size(11.5).strong().semi(ui).color(pal().ink)).wrap_mode(TextWrapMode::Wrap));
                    block(ui, id.with("body"), "", &l.body, false, wrap, pal().ink);
                }
            }
        });
    });
    ui.add_space(5.0);
    let rect = Rect::from_min_max(pos2(left, top), pos2(left + width, row.response.rect.bottom() + 5.0));
    let (name, fg, tint) = tag_of(l.kind);
    let p = ui.painter();
    match l.kind {
        LineKind::Error => p.set(bg, Shape::rect_filled(rect, 0.0, pal().danger_soft.gamma_multiply(0.6))),
        LineKind::Waiting => p.set(bg, Shape::rect_filled(rect, 0.0, pal().tile_amber.gamma_multiply(0.4))),
        LineKind::Done => p.set(bg, Shape::rect_filled(rect, 0.0, pal().tile_green.gamma_multiply(0.5))),
        _ => {}
    }
    pill(p, pos2(left + indent, top + 6.0), name, fg, tint);
    if l.kind != LineKind::Log && (l.at > 0.0 || l.group.is_some()) {
        text(p, pos2(left + width - 8.0, top + 14.0), Align2::RIGHT_CENTER, &format!("+{}", secs(l.at)), 11.0, W::Regular, true, pal().muted);
    }
    if indent > 0.0 {
        p.vline(left + indent - 8.0, rect.y_range(), Stroke::new(1.0, pal().border));
    }
    if ui.rect_contains_pointer(rect) && !matches!(l.kind, LineKind::Log) {
        let r = Rect::from_min_size(pos2(left + width - TIME_W - 2.0, top + 24.0), vec2(TIME_W - 2.0, 16.0));
        // `ui.put` would advance the layout cursor: on a short row the button sits below the row, so
        // merely hovering grew the scroll content, which moved the rows and the pointer with them (jitter
        // while the log follows a running workflow). Interact and paint at a fixed spot instead.
        let copy = ui.interact(r, id.with("copy"), Sense::click());
        crate::app::describe(&copy, egui::Role::Button, "Copy this entry", None);
        let col = if copy.hovered() { pal().primary.gamma_multiply(0.75) } else { pal().primary };
        let tr = text(ui.painter(), r.right_center(), Align2::RIGHT_CENTER, "copy", 11.0, W::Regular, false, col);
        ui.painter().hline(tr.x_range(), tr.bottom() + 0.5, Stroke::new(1.0, col));
        if copy.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if copy.on_hover_text("Copy this entry").clicked() {
            ui.ctx().copy_text(copy_text(l));
        }
    }
    clicked && foldable(l.kind)
}

/// A group's header. Returns the new open state when it was clicked.
/// Returns the new fold state when the header was clicked, and whether "Retry from here" was.
fn group_header(ui: &mut Ui, run: &RunState, gi: usize, open: bool, now: f64) -> (Option<bool>, bool) {
    let g = &run.groups[gi];
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, HEADER_H), Sense::click());
    let spoken = match g.state {
        GroupState::Running => format!("{}, running", g.node),
        GroupState::Waiting => format!("{}, waiting for you", g.node),
        GroupState::Failed => format!("{}, failed", g.node),
        GroupState::Stopped => format!("{}, stopped", g.node),
        GroupState::Done => g.node.clone(),
    };
    crate::app::describe(&resp, egui::Role::Button, &spoken, Some(open));
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, 0.0, pal().surface);
    }
    let cy = rect.center().y;
    chevron(p, pos2(rect.left() + 16.0, cy), open, pal().muted);
    if !g.intro {
        marker(p, pos2(rect.left() + 34.0, cy), g.state, now);
    }
    let name_x = rect.left() + if g.intro { 32.0 } else { 48.0 };
    let name_r = text(p, pos2(name_x, cy), Align2::LEFT_CENTER, &g.node, 12.5, W::Semi, false, pal().ink);
    let mut x = name_r.right() + 8.0;
    let mut suffix = String::new();
    if g.iteration > 1 {
        suffix.push_str(&format!("run {}", g.iteration));
    }
    let state_word = match g.state {
        GroupState::Running => "running",
        GroupState::Waiting => "waiting for you",
        GroupState::Failed => "failed",
        GroupState::Stopped => "stopped",
        GroupState::Done => "",
    };
    if !state_word.is_empty() {
        if !suffix.is_empty() {
            suffix.push_str(" · ");
        }
        suffix.push_str(state_word);
    }
    if !suffix.is_empty() {
        let r = text(p, pos2(x, cy), Align2::LEFT_CENTER, &suffix, 11.0, W::Medium, false, if g.iteration > 1 && state_word.is_empty() { pal().muted } else { state_color(g.state) });
        x = r.right() + 10.0;
    }

    // Metrics at the right, the least important dropped first when there is no room.
    let mut metrics: Vec<String> = vec![];
    if let Some(s) = run.group_secs(g, now) {
        metrics.push(secs(s));
    }
    if g.llm > 0 {
        metrics.push(plural(g.llm, "model"));
    }
    if g.tools > 0 {
        metrics.push(plural(g.tools, "tool"));
    }
    if g.tokens_in + g.tokens_out > 0 {
        metrics.push(format!("{} tokens", tokens(g.tokens_in + g.tokens_out)));
    }
    let mut rx = rect.right() - 14.0;
    let min_x = x + 40.0;
    for (i, m) in metrics.iter().enumerate() {
        let mw = measure(p, m, 11.0, false);
        if rx - mw < min_x && i > 0 {
            break;
        }
        let col = if i == 0 { pal().ink } else { pal().muted };
        text(p, pos2(rx, cy), Align2::RIGHT_CENTER, m, 11.0, W::Regular, false, col);
        rx -= mw + 14.0;
    }

    // While folded: what the node produced, so the list can be skimmed.
    if !open {
        let preview = if g.intro {
            g.summary.clone()
        } else if run.group_is_latest(g, gi) {
            run.node_preview.get(&g.node).and_then(|v| v.first()).map(|(k, v)| format!("{k}: {}", v.replace('\n', " "))).unwrap_or_default()
        } else {
            String::new()
        };
        if !preview.is_empty() && rx - x > 80.0 {
            let clip = Rect::from_min_max(pos2(x, rect.top()), pos2(rx - 8.0, rect.bottom()));
            text(&p.with_clip_rect(clip.intersect(p.clip_rect())), pos2(x, cy), Align2::LEFT_CENTER, &preview, 11.0, W::Regular, false, pal().muted);
        }
    }
    // A finished node of a run whose process is still there: retry from just before it.
    let mut retry = false;
    if run.retry_ok && !g.intro && g.checkpoint.is_some() && matches!(g.state, GroupState::Done | GroupState::Failed) && ui.rect_contains_pointer(rect) {
        let label = "Retry from here";
        let w = measure(p, label, 11.0, false) + 20.0;
        let pill = Rect::from_min_size(pos2(rect.right() - 12.0 - w, cy - 10.0), vec2(w, 20.0));
        let pr = ui.interact(pill, ui.scope_id().with(("retry", gi)), Sense::click());
        crate::app::describe(&pr, egui::Role::Button, label, None);
        p.rect_filled(pill, cr(10.0), if pr.hovered() { pal().primary_soft } else { pal().panel });
        p.rect_stroke(pill, cr(10.0), Stroke::new(1.0, if pr.hovered() { pal().label_border } else { pal().border }), egui::StrokeKind::Inside);
        text(p, pill.center(), Align2::CENTER_CENTER, label, 11.0, W::Medium, false, if pr.hovered() { pal().primary } else { pal().muted });
        retry = pr.on_hover_text("Run again from the state saved just before this node. Edits to the workflow count; steps before it are not repeated.").clicked();
    }
    p.hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, pal().border));
    (if retry { None } else { resp.clicked().then_some(!open) }, retry)
}

/// A change the user made in the log: a node execution opened or folded, a turn opened or closed, the
/// earlier turns of a node unfolded or folded.
pub enum Toggle {
    Group(usize, bool),
    Turn(usize, usize, bool),
    Earlier(usize, bool),
    /// A prompt or result line folded (false) or unfolded (true).
    Line(usize, bool),
    /// "Retry from here" on a node's header.
    Retry(usize),
}

/// `text` cut to `max_w` pixels, ending in an ellipsis when it did not fit.
pub(crate) fn fit(p: &egui::Painter, s: &str, size: f32, mono: bool, max_w: f32) -> String {
    let s: String = s.chars().take(400).collect();
    if max_w <= 8.0 {
        return String::new();
    }
    if measure(p, &s, size, mono) <= max_w {
        return s;
    }
    let chars: Vec<char> = s.chars().collect();
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let t: String = chars[..mid].iter().collect::<String>() + "…";
        if measure(p, &t, size, mono) <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    chars[..lo].iter().collect::<String>() + "…"
}

const TURN_H: f32 = 34.0;

/// One line for a turn: number, model call, tokens, the tool it called with its input, how it ended and
/// when. Returns true when clicked. The details open below it (`child_row` for each of its lines).
fn turn_row(ui: &mut Ui, run: &RunState, t: &Turn, open: bool, indent: f32) -> bool {
    let lines = &run.lines;
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, TURN_H), Sense::click());
    crate::app::describe(&resp, egui::Role::Button, &format!("Turn {}", t.n), Some(open));
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let p = ui.painter();
    if open || resp.hovered() {
        p.rect_filled(rect, 0.0, pal().surface);
    }
    p.hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, pal().border));
    let cy = rect.center().y;
    let left = rect.left() + indent;
    chevron(p, pos2(left + 8.0, cy), open, pal().muted);
    text(p, pos2(left + 20.0, cy), Align2::LEFT_CENTER, &format!("#{}", t.n), 11.0, W::Regular, true, pal().muted);
    let mut x = left + 54.0;
    if let Some(li) = t.llm {
        let c = &lines[li].call;
        let label = format!("model {}", c.ms.map(millis).unwrap_or_default());
        let chip = Rect::from_min_size(pos2(x, cy - 9.0), vec2(88.0, 18.0));
        p.rect_filled(chip, cr(4.0), pal().tile_blue);
        text(p, chip.center(), Align2::CENTER_CENTER, label.trim_end(), 11.0, W::Medium, false, pal().blue_text);
        if c.tokens_in + c.tokens_out > 0 {
            text(p, pos2(chip.right() + 8.0, cy), Align2::LEFT_CENTER, &format!("{} → {}", tokens(c.tokens_in), tokens(c.tokens_out)), 11.0, W::Regular, true, pal().muted);
        }
    }
    x += 88.0 + 8.0 + 96.0;

    // Right side: when it happened and how it ended.
    let right = rect.right() - 8.0;
    let at_r = text(p, pos2(right, cy), Align2::RIGHT_CENTER, &format!("+{}", secs(t.at(lines))), 11.0, W::Regular, true, pal().muted);
    let mut limit = at_r.left() - 12.0;
    if let Some((ok, label)) = runturn::outcome(t, lines) {
        let col = if ok { pal().success } else { pal().danger };
        let r = text(p, pos2(limit, cy), Align2::RIGHT_CENTER, &label, 11.0, W::Semi, false, col);
        p.circle_filled(pos2(r.left() - 8.0, cy), 3.0, col);
        limit = r.left() - 20.0;
    } else if t.failed() {
        let r = text(p, pos2(limit, cy), Align2::RIGHT_CENTER, "failed", 11.0, W::Semi, false, pal().danger);
        p.circle_filled(pos2(r.left() - 8.0, cy), 3.0, pal().danger);
        limit = r.left() - 20.0;
    }

    // Middle: the tool (a chip) and what it was given; else what the model said.
    if let Some(&first) = t.tools.first() {
        let l = &lines[first];
        let name = if l.call.name.is_empty() { "tool" } else { l.call.name.as_str() };
        let nw = measure(p, name, 10.5, false) + 12.0;
        let chip = Rect::from_min_size(pos2(x, cy - 9.0), vec2(nw, 18.0));
        p.rect_filled(chip, cr(4.0), pal().tile_green);
        text(p, chip.center(), Align2::CENTER_CENTER, name, 11.0, W::Medium, false, pal().success);
        let mut sx = chip.right() + 8.0;
        if t.tools.len() > 1 {
            let more = text(p, pos2(sx, cy), Align2::LEFT_CENTER, &format!("+{} more", t.tools.len() - 1), 11.0, W::Regular, false, pal().muted);
            sx = more.right() + 8.0;
        }
        let summary = runturn::one_line_input(&l.detail);
        let summary = if summary.is_empty() { runturn::first_line(&l.body) } else { summary };
        let shown = fit(p, &summary, 11.0, true, limit - sx);
        text(p, pos2(sx, cy), Align2::LEFT_CENTER, &shown, 11.0, W::Regular, true, pal().ink);
    } else {
        let (src, col) = match (t.errors.first(), t.llm) {
            (Some(&e), _) => (runturn::first_line(&lines[e].body), pal().danger),
            (None, Some(li)) => (runturn::first_line(&lines[li].body), pal().ink),
            _ => (String::new(), pal().ink),
        };
        let shown = fit(p, &src, 11.5, false, limit - x);
        text(p, pos2(x, cy), Align2::LEFT_CENTER, &shown, 11.5, W::Regular, false, col);
    }
    resp.clicked()
}

/// The row that stands for a node's earlier turns.
fn earlier_row(ui: &mut Ui, e: &runturn::Earlier, indent: f32) -> bool {
    let runturn::Earlier { folded, from, to, count, ms, tokens: tok } = *e;
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, TURN_H), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        ui.painter().rect_filled(rect, 0.0, pal().surface);
    }
    let p = ui.painter();
    p.hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, pal().border));
    let cy = rect.center().y;
    let left = rect.left() + indent;
    chevron(p, pos2(left + 8.0, cy), !folded, pal().muted);
    let head = if folded { format!("{count} earlier turns ({from}–{to})") } else { format!("Earlier turns ({from}–{to})") };
    crate::app::describe(&resp, egui::Role::Button, &head, Some(!folded));
    let r = text(p, pos2(left + 20.0, cy), Align2::LEFT_CENTER, &head, 11.5, W::Semi, false, pal().ink);
    let mut meta = vec![millis(ms)];
    if tok > 0 {
        meta.push(format!("{} tokens", tokens(tok)));
    }
    text(p, pos2(r.right() + 10.0, cy), Align2::LEFT_CENTER, &meta.join(" · "), 11.0, W::Regular, false, pal().muted);
    text(p, pos2(rect.right() - 12.0, cy), Align2::RIGHT_CENTER, if folded { "Show" } else { "Hide" }, 11.0, W::Medium, false, pal().primary);
    resp.clicked()
}

/// The scrolling log. Returns what the user toggled.
fn log_content(ui: &mut Ui, run: &RunState, now: f64) -> Vec<Toggle> {
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut toggles = vec![];
    if run.lines.is_empty() {
        ui.add_space(30.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("No runs yet").size(15.0).strong().semi(ui).color(pal().ink));
            kit::hint(ui, "Press “Run workflow”. Each node folds its model and tool calls here as it runs.");
        });
        return toggles;
    }
    let q = run.search.trim().to_lowercase();
    let searching = !q.is_empty();
    // Which lines belong to which group (a group whose header scrolled out of the log keeps its lines as plain ones).
    let headers: HashSet<usize> = run.lines.iter().filter(|l| l.kind == LineKind::Node).filter_map(|l| l.group).collect();
    let mut children: HashMap<usize, Vec<usize>> = HashMap::new();
    for (i, l) in run.lines.iter().enumerate() {
        if let Some(g) = l.group.filter(|g| headers.contains(g)) {
            if l.kind != LineKind::Node {
                children.entry(g).or_default().push(i);
            }
        }
    }
    let mut shown = 0;
    for (i, l) in run.lines.iter().enumerate() {
        match l.group.filter(|g| headers.contains(g)) {
            Some(gi) if l.kind == LineKind::Node => {
                let g = &run.groups[gi];
                if run.node_filter.as_ref().is_some_and(|f| g.intro || g.node != *f) {
                    continue;
                }
                let header_match = !g.intro && g.node.to_lowercase().contains(&q);
                let kids: Vec<usize> = children
                    .get(&gi)
                    .map(|v| v.iter().copied().filter(|&li| kind_shown(run.filter, run.lines[li].kind) && (!searching || header_match || matches_query(&run.lines[li], &q))).collect())
                    .unwrap_or_default();
                let hidden = match run.filter {
                    LogFilter::All | LogFilter::Nodes => false,
                    LogFilter::Model | LogFilter::Tools => kids.is_empty(),
                    LogFilter::Errors => !(g.state == GroupState::Failed || !kids.is_empty()),
                } || (searching && !header_match && kids.is_empty());
                if hidden {
                    continue;
                }
                shown += 1;
                let open = match run.filter {
                    LogFilter::Nodes => false,
                    LogFilter::All if !searching => g.is_open(),
                    _ => !kids.is_empty(),
                };
                let (clicked, retry) = group_header(ui, run, gi, open, now);
                if let Some(new) = clicked {
                    toggles.push(Toggle::Group(gi, new));
                }
                if retry {
                    toggles.push(Toggle::Retry(gi));
                }
                if open {
                    let nested = runturn::nest(&run.lines, &kids);
                    let mut items = runturn::build(&run.lines, &nested.top);
                    runturn::mark_inner_failures(&mut items, &run.lines, &nested);
                    for row in runturn::plan(&items, &run.lines, run.turns_all.contains(&gi)) {
                        match row {
                            Row::Line(li) => {
                                if child_row(ui, li, &run.lines[li], run.wrap, 26.0, run.line_is_open(li) || searching) {
                                    toggles.push(Toggle::Line(li, !run.line_is_open(li)));
                                }
                            }
                            Row::Earlier(_) if searching => {}
                            Row::Earlier(e) => {
                                if earlier_row(ui, &e, 26.0) {
                                    toggles.push(Toggle::Earlier(gi, e.folded));
                                }
                            }
                            Row::Turn(t) => {
                                let open = run.turn_open.get(&(gi, t.n)).copied().unwrap_or(t.failed() || searching);
                                if turn_row(ui, run, t, open, 26.0) {
                                    toggles.push(Toggle::Turn(gi, t.n, !open));
                                }
                                if open {
                                    for li in t.line_indexes() {
                                        nested_row(ui, run, &nested, li, 44.0, searching, &mut toggles);
                                    }
                                }
                            }
                        }
                    }
                    // sub-agents whose call has not ended yet
                    for &li in &nested.loose {
                        nested_row(ui, run, &nested, li, 44.0, searching, &mut toggles);
                    }
                    if g.state == GroupState::Running {
                        if let Some(text) = run.streaming.get(&g.node).filter(|t| !t.is_empty()) {
                            live_reply(ui, text, 26.0);
                        }
                    }
                }
            }
            Some(_) => {} // drawn under its header
            None => {
                let line = l;
                if run.node_filter.is_none() && kind_shown(run.filter, line.kind) && matches_query(line, &q) {
                    shown += 1;
                    if child_row(ui, i, line, run.wrap, 12.0, run.line_is_open(i) || !q.is_empty()) {
                        toggles.push(Toggle::Line(i, !run.line_is_open(i)));
                    }
                }
            }
        }
    }
    if shown == 0 {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| kit::hint(ui, "Nothing in the log matches the filter or search."));
    }
    toggles
}

/// A line with what the sub-agent it asked did, indented below it.
fn nested_row(ui: &mut Ui, run: &RunState, nested: &runturn::Nested, li: usize, indent: f32, searching: bool, toggles: &mut Vec<Toggle>) {
    let l = &run.lines[li];
    if child_row(ui, li, l, run.wrap, indent, run.line_is_open(li) || searching) {
        toggles.push(Toggle::Line(li, !run.line_is_open(li)));
    }
    for &k in nested.under.get(&l.call.id).into_iter().flatten() {
        nested_row(ui, run, nested, k, indent + 18.0, searching, toggles);
    }
}

/// The size of the words in the Mock | Live switch, and the space between its two halves.
const MODE_TEXT: f32 = 11.5;
const MODE_GAP: f32 = 3.0;

/// How wide [`mode_switch`] comes out.
pub fn mode_switch_width(ui: &Ui) -> f32 {
    let p = ui.painter();
    ["Mock", "Live"].iter().map(|label| measure(p, label, MODE_TEXT, false) + 2.0 * ui.spacing().button_padding.x).sum::<f32>() + MODE_GAP + 2.0
}

/// The Mock | Live switch, laid out left to right. Returns true when the choice changed. Live is amber so it is never missed.
pub fn mode_switch(ui: &mut Ui, mock: &mut bool) -> bool {
    let seg = |ui: &mut Ui, label: &str, on: bool, fg: Color32, fill: Color32, tip: &str| -> bool {
        let (fg, fill, edge) = if on { (fg, fill, pal().label_border) } else { (pal().muted, pal().panel, pal().border) };
        let b = egui::Button::new(RichText::new(label).size(MODE_TEXT).strong().semi(ui).color(fg)).fill(fill).stroke(Stroke::new(1.0, edge)).corner_radius(cr(11.0)).min_size(vec2(0.0, 22.0));
        let resp = ui.add(b);
        crate::app::describe(&resp, egui::Role::Button, label, Some(on));
        resp.on_hover_text(tip).clicked()
    };
    let mut changed = false;
    ui.spacing_mut().item_spacing.x = MODE_GAP;
    if seg(ui, "Mock", *mock, pal().primary, pal().primary_soft, "Offline fake model: no keys, no network, no cost.") && !*mock {
        *mock = true;
        changed = true;
    }
    if seg(ui, "Live", !*mock, pal().amber_text, pal().tile_amber, "Real models, using your API keys. They cost money, and tools such as bash really run.") && *mock {
        *mock = false;
        changed = true;
    }
    changed
}

impl App {
    /// Remember the Mock / Live choice and the auto-stop limit across restarts (the settings file also holds the
    /// global variables).
    pub fn remember_prefs(&mut self, now: f64) {
        // Mock / Live and the Responses API belong to the profile this tab runs with; the auto-stop limit is global.
        let id = self.profile_id();
        if let Some(p) = self.config.profiles.iter_mut().find(|p| p.id == id) {
            p.mock = Some(self.run.mock);
            p.responses_api = Some(self.run.responses_api);
        }
        self.config.loop_stop = Some(self.run.loop_stop);
        if let Err(e) = crate::config::save(&self.config) {
            self.show_toast(format!("Couldn't remember your run options: {e}"), now);
        }
    }

    pub fn run_view(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter_at(r);
        let now = ui.input(|i| i.time);
        let x = r.left() + 24.0;
        self.refresh_input();

        // A paused run is stepped from under the log, so the log comes back for it, and stays: hiding it again while
        // each step runs would make the tab flicker.
        if self.run.status == RunStatus::Waiting && (self.run.paused || self.run.prompt.starts_with("Paused before")) {
            self.run.chat_focus = false;
        }
        let focus = self.run.chat_focus;

        // ---- panes ----------------------------------------------------------------------------
        // No headline here: the Total run time tile and the dot on the Run tab say how the run is going.
        let mut top = r.top() + 12.0;
        let bottom = r.bottom() - 16.0;
        // No figures before there is a run: six tiles of zeros say nothing.
        if self.run.status != RunStatus::Idle && !focus {
            let tiles = kpis(&self.run, now);
            let spots = kpi_strip(&p, Rect::from_min_max(pos2(x, top), pos2(r.right() - 24.0, top + KPI_H)), &tiles);
            for (k, spot) in tiles.iter().zip(spots) {
                if !k.tip.is_empty() {
                    ui.interact(spot, ui.scope_id().with(("kpi", k.label)), Sense::hover()).on_hover_text(&k.tip);
                }
            }
            top += KPI_H + 10.0;
        }
        if let Some(a) = alert(&self.run, now) {
            let band = Rect::from_min_max(pos2(x, top), pos2(r.right() - 24.0, top + 34.0));
            p.rect_filled(band, cr(8.0), pal().tile_amber);
            p.rect_stroke(band, cr(8.0), Stroke::new(1.0, pal().label_border), egui::StrokeKind::Inside);
            let mut btn_w = 12.0;
            let mut stop = false;
            let mut dismiss = false;
            let mut child = ui.new_child(UiBuilder::new().max_rect(band.shrink2(vec2(12.0, 4.0))).layout(Layout::right_to_left(Align::Center)));
            if a.loop_hint {
                stop = kit::small_button(&mut child, "Stop run", "End the run now");
                dismiss = kit::small_button(&mut child, "Dismiss", "Hide this hint until a different call repeats");
                btn_w += 150.0;
            }
            text(&p, pos2(band.left() + 12.0, band.center().y), Align2::LEFT_CENTER, &fit(&p, &a.text, 12.0, false, band.width() - 24.0 - btn_w), 12.0, W::Medium, false, pal().amber_text);
            if stop {
                self.stop_run(now);
            }
            if dismiss {
                self.run.dismiss_loop_alert();
            }
            top += 34.0 + 10.0;
        }
        if let Some((_, label)) = self.run.viewing.clone() {
            let band = Rect::from_min_max(pos2(x, top), pos2(r.right() - 24.0, top + 34.0));
            p.rect_filled(band, cr(8.0), pal().primary_hint);
            p.rect_stroke(band, cr(8.0), Stroke::new(1.0, pal().label_border), egui::StrokeKind::Inside);
            let mut close = false;
            let mut child = ui.new_child(UiBuilder::new().max_rect(band.shrink2(vec2(12.0, 4.0))).layout(Layout::right_to_left(Align::Center)));
            if kit::small_button(&mut child, "Close", "Leave the saved run and empty the Run tab") {
                close = true;
            }
            // also under the answer in the chat; a long answer puts that one out of sight
            let go_on = kit::small_button(&mut child, "Continue", "Carry on this conversation: the next message is sent with it");
            text(&p, pos2(band.left() + 12.0, band.center().y), Align2::LEFT_CENTER, &fit(&p, &format!("Showing a saved run ({label}). Its input is not used; Run workflow starts a new run."), 12.0, false, band.width() - 180.0), 12.0, W::Medium, false, pal().primary);
            if close {
                self.run.clear_view();
            } else if go_on {
                self.continue_saved(now);
                crate::runchat::focus_box(ui.ctx());
            }
            top += 34.0 + 10.0;
        }
        if let Some(o) = crate::runpanes::outcome_band(&self.run) {
            let band = Rect::from_min_max(pos2(x, top), pos2(r.right() - 24.0, top + 34.0));
            self.outcome_row(ui, band, &o, now);
            top += 34.0 + 10.0;
        }
        let total_w = r.right() - 24.0 - x;
        if focus {
            // a readable column in the middle, not lines as wide as the window
            let column = Rect::from_center_size(pos2(x + total_w / 2.0, (top + bottom) / 2.0), vec2(total_w.min(FOCUS_W), bottom - top));
            self.chat_pane(ui, column, now);
            return;
        }
        let min_left = 320.0_f32.min(total_w * 0.4);
        let width = self.run.split.unwrap_or(total_w * CHAT_SHARE).clamp(min_left, (total_w * 0.6).max(min_left));
        if self.run.split.is_some() {
            self.run.split = Some(width);
        }
        let left = Rect::from_min_max(pos2(x, top), pos2(x + width, bottom));
        let right = Rect::from_min_max(pos2(left.right() + 24.0, top), pos2(r.right() - 24.0, bottom));

        // The divider between the panes, with a grip that says it can be dragged.
        let handle = Rect::from_min_max(pos2(left.right() + 4.0, top), pos2(left.right() + 20.0, bottom));
        // dragged only: the keyboard has nothing to do on it, so Tab does not stop there
        let hr = ui.interact(handle, ui.scope_id().with("run_split"), Sense::DRAG);
        crate::app::describe(&hr, egui::Role::Splitter, "Resize the panes of the Run tab", None);
        if hr.hovered() || hr.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            p.rect_filled(Rect::from_center_size(handle.center(), vec2(3.0, (handle.height() - 24.0).max(10.0))), cr(1.5), if hr.dragged() { pal().primary } else { pal().label_border });
        } else {
            p.rect_filled(Rect::from_center_size(handle.center(), vec2(4.0, 44.0)), cr(2.0), pal().field_border);
        }
        if hr.dragged() {
            self.run.split = Some(width + hr.drag_delta().x);
        }

        self.chat_pane(ui, left, now);
        self.run_right_pane(ui, &p, right, now);
    }

    /// The "Run options" section of the left pane.
    pub(crate) fn run_options(&mut self, ui: &mut Ui) {
        kit::hint(ui, "Switch to Live (top right) to call the real models; Graphelier remembers your choice. API keys and base URLs come from the Environment section of the State & tools tab (workflow and global variables), then from the shell that launched Graphelier.");
        let n_env = self.effective_env().len();
        kit::hint(ui, &format!("{n_env} environment variable{} will be set for this run.", if n_env == 1 { "" } else { "s" }));
        let (trace_text, trace_color) = crate::settings_view::tracing_line(&env::tracing_for(&self.profile_vars(), &self.graph.env));
        ui.label(RichText::new(trace_text).size(11.5).color(trace_color));
        if !self.run.mock {
            let missing = self.graph.missing_env(&self.profile_vars());
            if !missing.is_empty() {
                ui.label(RichText::new(format!("Not set: {}", missing.join(", "))).size(11.5).color(pal().danger));
            }
        }
        ui.add_space(8.0);
        kit::label(ui, "Debugging");
        if kit::toggle_chip(ui, "Pause after each step", self.run.step_mode) {
            self.run.step_mode = !self.run.step_mode;
        }
        kit::hint(ui, "The next run holds before every step so that you can read the state and press Step or Continue. Pause (next to Stop) holds a running workflow at its next step. A node that is running finishes first. After a run, hover a node in the log and press Retry from here to run again from there.");
        ui.add_space(8.0);
        kit::label(ui, "OpenAI API");
        let before_api = self.run.responses_api;
        if kit::toggle_chip(ui, "Use Responses API", self.run.responses_api) {
            self.run.responses_api = !self.run.responses_api;
        }
        kit::hint(ui, if self.run.mock { "Live runs only. The mock model ignores it." } else { "OpenAI and Azure OpenAI models made with init_chat_model get use_responses_api=True. Models the code builds another way (ChatOpenAI(...) directly) are unchanged." });
        if self.run.responses_api != before_api {
            let now = ui.input(|i| i.time);
            self.remember_prefs(now);
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            kit::label(ui, "Auto-stop on repeats");
            let on = if self.run.loop_stop == 0 { "off".to_string() } else { format!("at {}", self.run.loop_stop) };
            kit::hint(ui, &on);
            if kit::small_button(ui, "Change in Settings", "Settings > Run") {
                self.open_settings(Some(crate::settings_tab::Page::Run));
            }
        });
        ui.add_space(6.0);
        kit::field(ui, "Python (this tab)", &mut self.run.python, true);
        let py = self.run_python();
        kit::hint(ui, &format!("Empty = the choice in Settings > Python, else automatic. This run would use {} ({}). It needs langgraph, langchain and the provider package installed (pip install langgraph langchain langchain-anthropic).", py.path, py.why));
        if kit::small_button(ui, "Python settings…", "Settings > Python: the list of interpreters, detect and verify") {
            self.open_settings(Some(crate::settings_tab::Page::Python));
        }
    }

    /// Tabs, toolbar, summary and the log (or the final state), plus the reply box.
    fn run_right_pane(&mut self, ui: &mut Ui, p: &egui::Painter, right: Rect, now: f64) {
        p.rect_filled(right, cr(8.0), pal().panel);
        p.rect_stroke(right, cr(8.0), Stroke::new(1.0, pal().node_border), egui::StrokeKind::Inside);
        let inner = right.shrink(1.0);
        // A question of a human-input node is answered in the chat; the box here is for pauses and breakpoints.
        let at_breakpoint = self.run.status == RunStatus::Waiting && (self.run.paused || self.run.prompt.starts_with("Paused before"));
        let reply_h = if at_breakpoint { 92.0 } else { 0.0 };

        // Strip 1: tabs and log actions. Strip 2: filters, search, wrap. Wrapping if the pane is narrow.
        let strip = Rect::from_min_max(pos2(inner.left() + 12.0, inner.top() + 8.0), pos2(inner.right() - 12.0, inner.top() + 400.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(strip).layout(Layout::top_down(Align::Min)));
        child.set_clip_rect(inner.intersect(ui.clip_rect()));
        child.spacing_mut().item_spacing = vec2(6.0, 6.0);
        let result_ready = self.run.final_state.is_some();
        child.horizontal_wrapped(|ui| {
            if kit::toggle_chip(ui, "Log", self.run.view == RunView::Log) {
                self.run.view = RunView::Log;
            }
            if kit::toggle_chip(ui, "Timeline", self.run.view == RunView::Timeline) {
                self.run.view = RunView::Timeline;
            }
            if kit::toggle_chip(ui, if result_ready { "Result ●" } else { "Result" }, self.run.view == RunView::Result) {
                self.run.view = RunView::Result;
            }
            if (!self.run.past.is_empty() || self.run.baseline.is_some()) && kit::toggle_chip(ui, if self.run.baseline.is_some() { "Compare ●" } else { "Compare" }, self.run.view == RunView::Compare) {
                self.run.view = RunView::Compare;
            }
            // The buttons sit at the right of the tabs; when they do not fit there they take a row of their own.
            let export = matches!(self.run.view, RunView::Log | RunView::Timeline) && self.run.started.is_some();
            let labels: &[&str] = match self.run.view {
                RunView::Log => &["Copy log", "Collapse all", "Expand all"],
                _ if self.run.final_state.is_some() => &["Copy"],
                _ => &[],
            };
            let need: f32 = labels.iter().chain(export.then_some(&"Export trace")).map(|l| kit::small_button_width(ui, l) + ui.spacing().item_spacing.x).sum();
            if need > ui.available_size_before_wrap().x {
                ui.end_row();
            }
            // Should not even a whole row hold them, they wrap like the tabs do.
            let layout = if need <= ui.available_size_before_wrap().x { Layout::right_to_left(Align::Center) } else { Layout::left_to_right(Align::Center).with_main_wrap(true) };
            ui.with_layout(layout, |ui| {
                if export && kit::small_button(ui, "Export trace", "Save the run's structure (nodes, calls, times, tokens, errors, final state) as a JSON file to share") {
                    self.export_trace(now);
                }
                if self.run.view == RunView::Log {
                    if kit::small_button(ui, "Copy log", "Copy the whole log as text") {
                        ui.ctx().copy_text(self.run.log_text());
                    }
                    if kit::small_button(ui, "Collapse all", "Fold every node") {
                        self.run.fold_all(false);
                    }
                    if kit::small_button(ui, "Expand all", "Open every node") {
                        self.run.fold_all(true);
                    }
                } else if let Some(fs) = &self.run.final_state {
                    if kit::small_button(ui, "Copy", "Copy the final state as JSON") {
                        ui.ctx().copy_text(self.run.final_json.clone().unwrap_or_else(|| fs.clone()));
                    }
                }
            });
        });
        if self.run.view == RunView::Log {
            child.horizontal_wrapped(|ui| {
                for (label, f) in [("All", LogFilter::All), ("Nodes", LogFilter::Nodes), ("Model", LogFilter::Model), ("Tools", LogFilter::Tools), ("Errors", LogFilter::Errors)] {
                    if kit::toggle_chip(ui, label, self.run.filter == f) {
                        self.run.filter = f;
                    }
                }
                ui.add_space(6.0);
                ui.add(egui::TextEdit::singleline(&mut self.run.search).hint_text("Search log").desired_width(150.0).font(egui::FontId::proportional(12.0)));
                if !self.run.search.is_empty() && ui.small_button("×").on_hover_text("Clear search").clicked() {
                    self.run.search.clear();
                }
                if kit::toggle_chip(ui, "Wrap", self.run.wrap) {
                    self.run.wrap = !self.run.wrap;
                }
                if kit::toggle_chip(ui, "Follow", self.run.follow) {
                    self.run.follow = !self.run.follow;
                }
            });
            let rail = self.run.rail(&self.graph);
            if !rail.is_empty() {
                child.horizontal_wrapped(|ui| {
                    if kit::toggle_chip(ui, "All nodes", self.run.node_filter.is_none()) {
                        self.run.node_filter = None;
                    }
                    for n in &rail {
                        let on = self.run.node_filter.as_deref() == Some(n.ident.as_str());
                        if rail_chip(ui, n, on) {
                            self.run.node_filter = if on { None } else { Some(n.ident.clone()) };
                        }
                    }
                });
            }
        }
        let y = child.min_rect().bottom() + 6.0;
        p.hline(inner.x_range(), y, Stroke::new(1.0, pal().border));
        let area = Rect::from_min_max(pos2(inner.left(), y + 1.0), pos2(inner.right(), inner.bottom() - reply_h));

        match self.run.view {
            RunView::Log => self.run_log_area(ui, area, now),
            RunView::Timeline => {
                let graph = &self.graph;
                let name_of = |id: &str| graph.nodes.iter().find(|n| n.ident == id).map_or_else(|| id.to_string(), |n| n.name.clone());
                if let Some((group, node)) = crate::runpanes::timeline_view(ui, area, &self.run, &name_of, now) {
                    self.show_node_in_log(&node);
                    if let Some(g) = self.run.groups.get_mut(group) {
                        g.open = Some(true);
                    }
                }
            }
            RunView::Compare => {
                let label = self.run.viewing.as_ref().map_or("this run", |v| v.1.as_str()).to_string();
                let cur = self.run.summary(&label, now);
                crate::runpanes::compare_view(ui, area, &cur, self.run.baseline.as_ref());
            }
            RunView::Result => {
                let mut child = ui.new_child(UiBuilder::new().max_rect(area.shrink(12.0)));
                child.set_clip_rect(area.intersect(ui.clip_rect()));
                let have_result = !self.run.results.is_empty() || self.run.final_state.is_some();
                match have_result {
                    true => {
                        let width = area.width() - 36.0;
                        let answers = self.answers();
                        ScrollArea::vertical().id_salt("run_result").auto_shrink([false, false]).show(&mut child, |ui| {
                            ui.set_width(width);
                            for (i, a) in answers.iter().enumerate() {
                                crate::runchat::answer_card(ui, ("result", i, 0), &format!("Final output · {}", a.key), a, "");
                                ui.add_space(8.0);
                            }
                            result_content(ui, &self.run);
                        });
                    }
                    false => {
                        child.add_space(30.0);
                        child.vertical_centered(|ui| {
                            ui.label(RichText::new("No result yet").size(15.0).strong().semi(ui).color(pal().ink));
                            kit::hint(ui, "The final state of the graph appears here when the run finishes.");
                        });
                    }
                }
            }
        }

        // ---- pause / breakpoint box -----------------------------------------------------------
        if at_breakpoint {
            let rb = Rect::from_min_max(pos2(right.left() + 1.0, right.bottom() - reply_h), pos2(right.right() - 1.0, right.bottom() - 1.0));
            p.rect_filled(rb, 0.0, pal().tile_amber.gamma_multiply(0.45));
            let mut child = ui.new_child(UiBuilder::new().max_rect(rb.shrink2(vec2(12.0, 8.0))));
            let held = self.run.paused;
            let mut send = false;
            let mut step = false;
            child.label(RichText::new(&self.run.prompt).size(11.5).color(pal().ink));
            child.horizontal(|ui| {
                if held && kit::button(ui, "Step", false, false) {
                    step = true;
                }
                if kit::button(ui, "Continue", true, false) {
                    send = true;
                }
            });
            if step {
                self.run.go_on(true, now);
            } else if send {
                self.answer_run(now);
            }
        }
    }

    fn run_log_area(&mut self, ui: &mut Ui, area: Rect, now: f64) {
        let mut child = ui.new_child(UiBuilder::new().max_rect(area));
        child.set_clip_rect(area.intersect(ui.clip_rect()));
        let jump = std::mem::take(&mut self.run.jump_latest);
        let width = area.width() - 12.0;
        let run = &self.run;
        let out = ScrollArea::vertical().id_salt("run_log").stick_to_bottom(run.follow).auto_shrink([false, false]).show(&mut child, |ui| {
            ui.set_width(width);
            let toggles = log_content(ui, run, now);
            if jump {
                ui.scroll_to_cursor(Some(Align::BOTTOM));
            }
            toggles
        });
        let at_bottom = out.state.clamped_offset().y + out.inner_rect.height() >= out.content_size.y - 8.0;
        let mut retry = None;
        for t in out.inner {
            match t {
                Toggle::Retry(gi) => retry = Some(gi),
                Toggle::Group(gi, open) => self.run.groups[gi].open = Some(open),
                Toggle::Turn(gi, n, open) => {
                    self.run.turn_open.insert((gi, n), open);
                }
                Toggle::Line(li, open) => {
                    self.run.line_open.insert(li, open);
                }
                Toggle::Earlier(gi, unfold) => {
                    if unfold {
                        self.run.turns_all.insert(gi);
                    } else {
                        self.run.turns_all.remove(&gi);
                    }
                }
            }
        }
        if let Some(gi) = retry {
            self.retry_from(gi, now);
        }
        if !at_bottom && self.run.active() {
            let btn = Rect::from_min_size(pos2(area.right() - 150.0, area.bottom() - 36.0), vec2(136.0, 26.0));
            let b = egui::Button::new(RichText::new("Jump to latest").size(11.5).strong().semi(ui).color(ON_ACCENT)).fill(pal().accent_fill).corner_radius(cr(13.0));
            if ui.put(btn, b).clicked() {
                self.run.jump_latest = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json;

    fn feed(r: &mut RunState, now: f64, line: &str) {
        r.apply_event(&json::parse(line).unwrap(), now);
    }

    /// A run with a loop (writer runs twice), a long tool output, a long single line, an error and a pause.
    fn busy_run() -> RunState {
        let mut r = RunState::new();
        r.started = Some(100.0);
        r.status = RunStatus::Running;
        r.set_intro_summary("offline mock model".into());
        r.push_intro("Starting", "/tmp/graphelier-run/demo.py · offline mock model");
        r.push_intro("Environment", "2 variables set for this run: A, B");
        feed(&mut r, 100.0, r#"{"event":"start","graph":"app"}"#);
        for (i, t) in [(1, 101.0), (2, 110.0)] {
            feed(&mut r, t, r#"{"event":"node_start","node":"writer"}"#);
            feed(&mut r, t + 1.0, r#"{"event":"llm_start","node":"writer","model":"gpt-x","prompt":"Write a poem"}"#);
            feed(&mut r, t + 2.0, &format!(r#"{{"event":"llm_end","node":"writer","model":"gpt-x","ms":1000,"text":"poem {i}","input_tokens":1200,"output_tokens":300,"tool_calls":["bash"]}}"#));
            let long_out: String = (0..40).map(|n| format!("line {n}\n")).collect();
            feed(&mut r, t + 3.0, &format!(r#"{{"event":"tool_start","node":"writer","tool":"bash","input":"{}"}}"#, "x".repeat(300)));
            feed(&mut r, t + 4.0, &format!(r#"{{"event":"tool_end","node":"writer","tool":"bash","ms":30,"output":"{long_out}"}}"#));
            feed(&mut r, t + 5.0, r#"{"event":"node_end","node":"writer","ms":4000}"#);
            feed(&mut r, t + 5.0, r#"{"event":"update","node":"writer","update":{"poem":"roses"}}"#);
        }
        feed(&mut r, 120.0, r#"{"event":"node_start","node":"reviewer"}"#);
        feed(&mut r, 121.0, r#"{"event":"tool_error","node":"reviewer","tool":"lint","message":"ToolException: no such file"}"#);
        feed(&mut r, 122.0, r#"{"event":"node_start","node":"approve"}"#);
        feed(&mut r, 122.5, r#"{"event":"interrupt","value":["Approve?"],"next":["approve"]}"#);
        r
    }

    #[test]
    fn a_node_that_runs_again_gets_a_new_group_and_the_states_follow_the_run() {
        let mut r = busy_run();
        let nodes: Vec<(&str, u32, GroupState)> = r.groups.iter().filter(|g| !g.intro).map(|g| (g.node.as_str(), g.iteration, g.state)).collect();
        assert_eq!(nodes, [("writer", 1, GroupState::Done), ("writer", 2, GroupState::Done), ("reviewer", 1, GroupState::Running), ("approve", 1, GroupState::Waiting)]);
        assert!(r.groups[0].intro && !r.groups[0].is_open(), "the run-started block is folded");
        let reviewer = r.groups.iter().find(|g| g.node == "reviewer").unwrap();
        assert!(reviewer.is_open(), "a running node is open");
        assert!(r.groups.iter().find(|g| g.node == "approve").unwrap().is_open(), "so is a paused one");
        assert!(r.lines.iter().any(|l| l.kind == LineKind::Error && l.node == "reviewer" && l.group.is_some()), "a tool error is listed in its node");
        // resuming after a pause: the paused node's group is done, the node starts again as a new group
        r.status = RunStatus::Waiting;
        let mut app_like = r;
        for g in &mut app_like.groups {
            if g.state == GroupState::Waiting {
                g.state = GroupState::Done;
            }
        }
        feed(&mut app_like, 130.0, r#"{"event":"node_start","node":"approve"}"#);
        assert_eq!(app_like.groups.iter().filter(|g| g.node == "approve").map(|g| g.iteration).collect::<Vec<_>>(), [1, 2]);
        // stopping marks what was running as stopped, finishing as done
        app_like.finished = Some(140.0);
        app_like.settle(false);
        assert_eq!(app_like.groups.iter().rev().find(|g| g.node == "approve").unwrap().state, GroupState::Stopped);
        assert!(app_like.groups.iter().all(|g| g.state != GroupState::Running));
    }

    #[test]
    fn group_times_run_live_while_open_and_stop_when_closed() {
        let r = busy_run();
        let writer1 = &r.groups[1];
        assert_eq!(r.group_secs(writer1, 500.0), Some(5.0), "finished: start to end");
        let reviewer = r.groups.iter().find(|g| g.node == "reviewer").unwrap();
        assert_eq!(r.group_secs(reviewer, 125.0), Some(5.0), "running: counts up from its start (at 120s into a run that started at 100s)");
        assert_eq!(r.group_secs(&r.groups[0], 125.0), None, "the intro block has no duration");
    }

    #[test]
    fn filters_and_search_pick_lines() {
        let r = busy_run();
        let model = r.lines.iter().find(|l| l.kind == LineKind::Llm).unwrap();
        let tool = r.lines.iter().find(|l| l.kind == LineKind::Tool).unwrap();
        let err = r.lines.iter().find(|l| l.kind == LineKind::Error).unwrap();
        assert!(kind_shown(LogFilter::All, tool.kind));
        assert!(kind_shown(LogFilter::Model, model.kind) && !kind_shown(LogFilter::Model, tool.kind));
        assert!(kind_shown(LogFilter::Tools, tool.kind) && kind_shown(LogFilter::Tools, err.kind));
        assert!(kind_shown(LogFilter::Errors, err.kind) && !kind_shown(LogFilter::Errors, model.kind));
        assert!(!kind_shown(LogFilter::Nodes, tool.kind));
        assert!(matches_query(model, "poem 1") && matches_query(model, "gpt-x") && matches_query(model, "write a poem"), "reply, model and prompt are searched");
        assert!(matches_query(tool, "writer"), "the node name too");
        assert!(!matches_query(tool, "zebra") && matches_query(tool, ""));
    }

    /// The log's buttons sit beside the tabs, or under them in a narrow window, never on them.
    #[test]
    fn the_log_buttons_never_cover_the_tabs() {
        use crate::app::App;
        for width in [760.0_f32, 860.0, 956.0, 1100.0, 1440.0] {
            let mut app = App::new();
            app.config.set_default_vars(&[]);
            app.run = busy_run();
            let ctx = egui::Context::default();
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 640.0))), ..Default::default() };
            let mut boxes = vec![];
            for _ in 0..3 {
                let mut out = ctx.run_ui(input.clone(), |ui| {
                    let r = ui.max_rect();
                    app.run_view(ui, Rect::from_min_max(pos2(r.left() + 24.0, r.top() + 118.0), pos2(r.right() - 20.0, r.bottom() - 20.0)));
                });
                out.textures_delta.clear();
                boxes = out
                    .shapes
                    .iter()
                    .filter_map(|cs| match &cs.shape {
                        Shape::Text(t) if ["Log", "Timeline", "Result", "Export trace", "Copy log", "Collapse all", "Expand all"].contains(&t.galley.text()) => Some((t.galley.text().to_string(), t.galley.rect.translate(t.pos.to_vec2()))),
                        _ => None,
                    })
                    .collect::<Vec<_>>();
            }
            assert_eq!(boxes.len(), 7, "{width}: {boxes:?}");
            for (i, (a, ra)) in boxes.iter().enumerate() {
                for (b, rb) in &boxes[i + 1..] {
                    assert!(!ra.intersects(*rb), "{width}: {a:?} and {b:?} overlap");
                }
            }
        }
    }

    #[test]
    fn copy_and_log_text_contain_what_was_shown() {
        let r = busy_run();
        let tool = r.lines.iter().find(|l| l.kind == LineKind::Tool).unwrap();
        assert!(copy_text(tool).starts_with(&"x".repeat(300)) && copy_text(tool).contains("line 39"));
        let text = r.log_text();
        assert!(text.contains("writer (run 2)"), "{text}");
        assert!(text.contains("    [+") && text.contains("poem 2") && text.contains("input: xxx"), "{text}");
        assert!(text.contains("ToolException: no such file"));
        assert_eq!(tokens(999), "999");
        assert_eq!(tokens(51_630), "51.6k");
        assert_eq!(tokens(2_500_000), "2.5M");
    }

    /// Where the text of a rendered frame sits: `(text, x, y)` for every text shape.
    fn texts(out: &egui::FullOutput) -> Vec<(String, f32, f32)> {
        out.shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                Shape::Text(t) => Some((t.galley.text().to_string(), t.pos.x, t.pos.y)),
                _ => None,
            })
            .collect()
    }

    /// Renders the Run tab for `run`.
    fn render_run(run: RunState) -> egui::FullOutput {
        use crate::app::App;
        let mut app = App::new();
        app.config.set_default_vars(&[]); // the user's own settings must not change what is shown
        app.run = run;
        let ctx = egui::Context::default();
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 920.0))), ..Default::default() };
        let mut last = None;
        for _ in 0..3 {
            if let Some(mut prev) = last.take() as Option<egui::FullOutput> {
                prev.textures_delta.clear();
            }
            last = Some(ctx.run_ui(input.clone(), |ui| {
                let r = ui.max_rect();
                app.run_view(ui, Rect::from_min_max(pos2(r.left() + 24.0, r.top() + 118.0), pos2(r.right() - 20.0, r.bottom() - 20.0)));
            }));
        }
        last.unwrap()
    }

    /// Where every text of the rendered Run tab sits.
    fn render_texts(run: RunState) -> Vec<(String, f32, f32)> {
        let mut out = render_run(run);
        let t = texts(&out);
        out.textures_delta.clear();
        t
    }

    fn two_node_run() -> RunState {
        let mut run = RunState::new();
        run.started = Some(0.0);
        run.status = RunStatus::Running;
        for (t, ev) in [
            (1.0, r#"{"event":"node_start","node":"writer"}"#),
            (1.5, r#"{"event":"llm_end","node":"writer","model":"gpt-x","ms":1200,"text":"calls ls","input_tokens":65299,"output_tokens":997,"tool_calls":["bash"]}"#),
            (2.0, r#"{"event":"tool_start","node":"writer","tool":"bash","input":"{\"command\": \"ls -la\"}"}"#),
            (3.0, r#"{"event":"tool_end","node":"writer","tool":"bash","ms":30,"output":"a.txt\n[exit code 0]"}"#),
            (4.0, r#"{"event":"node_end","node":"writer","ms":3000}"#),
            (4.0, r#"{"event":"update","node":"writer","update":{"x":1}}"#),
            (5.0, r#"{"event":"node_start","node":"checker"}"#),
            (6.0, r#"{"event":"tool_start","node":"checker","tool":"bash","input":"pytest"}"#),
            (7.0, r#"{"event":"tool_end","node":"checker","tool":"bash","ms":900,"output":"ok"}"#),
        ] {
            feed(&mut run, t, ev);
        }
        run.fold_all(true);
        run
    }

    /// The prompt a node was given and the result it returned fold under their title, like the steps around them.
    /// They start folded for every node; a click unfolds one, and "Expand all" / "Collapse all" open or fold them all.
    #[test]
    fn prompt_and_result_lines_fold_under_their_title() {
        let mut run = RunState::new();
        run.started = Some(0.0);
        run.status = RunStatus::Running;
        for (t, ev) in [
            (1.0, r#"{"event":"node_start","node":"writer"}"#),
            (1.1, r#"{"event":"llm_start","node":"writer","model":"gpt-x","prompt":"p","system":"SYSTEM-MARKER rules","user":"USER-MARKER question"}"#),
            (2.0, r#"{"event":"update","node":"writer","update":{"verdict":"RESULT-MARKER","detail":"HIDDEN-DETAIL"}}"#),
        ] {
            feed(&mut run, t, ev);
        }
        // keep the node's group open so its lines are on screen; the lines themselves stay at their default
        run.groups[0].open = Some(true);
        // render the tab with this run and take the run back, so the test can go on changing it
        fn shown(run: &mut RunState) -> Vec<String> {
            let moved = std::mem::replace(run, RunState::new());
            let mut app = crate::app::App::new();
            app.config.set_default_vars(&[]);
            app.run = moved;
            let ctx = egui::Context::default();
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 920.0))), ..Default::default() };
            let mut found = vec![];
            for _ in 0..3 {
                let mut out = ctx.run_ui(input.clone(), |ui| {
                    let r = ui.max_rect();
                    app.run_view(ui, Rect::from_min_max(pos2(r.left() + 24.0, r.top() + 118.0), pos2(r.right() - 20.0, r.bottom() - 20.0)));
                });
                found = texts(&out).into_iter().map(|(t, _, _)| t).collect();
                out.textures_delta.clear();
            }
            *run = std::mem::replace(&mut app.run, RunState::new());
            found
        }
        let has = |t: &[String], what: &str| t.iter().any(|x| x.contains(what));
        let li = run.lines.iter().position(|l| l.kind == LineKind::Update).unwrap();
        let pi = run.lines.iter().position(|l| l.kind == LineKind::Prompt).unwrap();
        assert!(!run.line_is_open(li) && !run.line_is_open(pi), "prompt and result lines start folded");
        let t = shown(&mut run);
        assert!(!has(&t, "SYSTEM-MARKER"), "a folded prompt hides the system text: {t:?}");
        assert!(!has(&t, "HIDDEN-DETAIL") && !has(&t, "RESULT-MARKER"), "a folded result hides its text: {t:?}");
        assert!(has(&t, "USER-MARKER"), "a folded prompt shows its first line as a preview: {t:?}");
        assert!(has(&t, "prompts given to the model") && has(&t, "result"), "their titles stay visible");
        // unfolding one shows its text and leaves the other folded
        run.line_open.insert(li, true);
        let t = shown(&mut run);
        assert!(has(&t, "HIDDEN-DETAIL") && has(&t, "RESULT-MARKER"), "an unfolded result shows its text: {t:?}");
        assert!(!has(&t, "SYSTEM-MARKER"), "the prompt stays folded");
        run.line_open.insert(pi, true);
        let t = shown(&mut run);
        for what in ["SYSTEM-MARKER", "USER-MARKER", "RESULT-MARKER", "HIDDEN-DETAIL"] {
            assert!(has(&t, what), "{what} shows once unfolded: {t:?}");
        }
        // "Expand all" opens them, "Collapse all" folds them again
        run.fold_all(true);
        assert!(run.line_is_open(li) && run.line_is_open(pi));
        run.fold_all(false);
        assert!(!run.line_is_open(li) && !run.line_is_open(pi));
    }

    /// Every node's prompt and result lines start folded, not just the first node's.
    #[test]
    fn every_nodes_prompt_and_result_lines_start_folded() {
        let mut run = RunState::new();
        run.started = Some(0.0);
        run.status = RunStatus::Running;
        for (t, ev) in [
            (1.0, r#"{"event":"node_start","node":"writer"}"#),
            (1.1, r#"{"event":"llm_start","node":"writer","model":"gpt-x","prompt":"p","system":"WRITER-SYSTEM rules","user":"WRITER-USER question"}"#),
            (2.0, r#"{"event":"update","node":"writer","update":{"verdict":"WRITER-RESULT","detail":"WRITER-DETAIL"}}"#),
            (3.0, r#"{"event":"node_start","node":"checker"}"#),
            (3.1, r#"{"event":"llm_start","node":"checker","model":"gpt-x","prompt":"p","system":"CHECKER-SYSTEM rules","user":"CHECKER-USER question"}"#),
            (4.0, r#"{"event":"update","node":"checker","update":{"verdict":"CHECKER-RESULT","detail":"CHECKER-DETAIL"}}"#),
        ] {
            feed(&mut run, t, ev);
        }
        // show both nodes' groups so their lines are on screen; the lines themselves stay at their default
        for g in &mut run.groups {
            g.open = Some(true);
        }
        fn shown(run: &mut RunState) -> Vec<String> {
            let moved = std::mem::replace(run, RunState::new());
            let mut app = crate::app::App::new();
            app.config.set_default_vars(&[]);
            app.run = moved;
            let ctx = egui::Context::default();
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 920.0))), ..Default::default() };
            let mut found = vec![];
            for _ in 0..3 {
                let mut out = ctx.run_ui(input.clone(), |ui| {
                    let r = ui.max_rect();
                    app.run_view(ui, Rect::from_min_max(pos2(r.left() + 24.0, r.top() + 118.0), pos2(r.right() - 20.0, r.bottom() - 20.0)));
                });
                found = texts(&out).into_iter().map(|(t, _, _)| t).collect();
                out.textures_delta.clear();
            }
            *run = std::mem::replace(&mut app.run, RunState::new());
            found
        }
        let has = |t: &[String], what: &str| t.iter().any(|x| x.contains(what));
        let t = shown(&mut run);
        assert!(has(&t, "WRITER-USER") && has(&t, "CHECKER-USER"), "both prompts show their preview: {t:?}");
        for hidden in ["WRITER-SYSTEM", "CHECKER-SYSTEM", "WRITER-RESULT", "WRITER-DETAIL", "CHECKER-RESULT", "CHECKER-DETAIL"] {
            assert!(!has(&t, hidden), "{hidden} is folded away for its node: {t:?}");
        }
        // unfold the second node's prompt and result; the first node's stay folded
        let checker: Vec<usize> = run.lines.iter().enumerate().filter(|(_, l)| l.node == "checker" && matches!(l.kind, LineKind::Prompt | LineKind::Update)).map(|(i, _)| i).collect();
        assert_eq!(checker.len(), 2, "checker has a prompt and a result line");
        for &i in &checker {
            run.line_open.insert(i, true);
        }
        let t = shown(&mut run);
        for shown in ["CHECKER-SYSTEM", "CHECKER-USER", "CHECKER-RESULT", "CHECKER-DETAIL"] {
            assert!(has(&t, shown), "{shown} shows once checker's lines are unfolded: {t:?}");
        }
        for hidden in ["WRITER-SYSTEM", "WRITER-RESULT", "WRITER-DETAIL"] {
            assert!(!has(&t, hidden), "{hidden} stays folded for writer: {t:?}");
        }
    }

    /// A model call and its tool call are one line: number, model, tokens, tool, input, outcome and time
    /// all at the same height, with the details hidden until the turn is opened.
    #[test]
    fn a_turn_is_one_line_and_its_details_open_on_demand() {
        let t = render_texts(two_node_run());
        let find = |s: &str| t.iter().find(|(x, _, _)| x == s).unwrap_or_else(|| panic!("no text {s:?} in {:?}", t.iter().map(|(x, _, _)| x.as_str()).collect::<Vec<_>>()));
        let first = find("#1");
        for part in ["model 1.2s", "65.3k → 997", "bash", "ls -la", "exit 0 · 30ms"] {
            assert!((find(part).2 - first.2).abs() < 8.0, "{part:?} sits on the turn's line: {:?} vs {first:?}", find(part));
        }
        assert!(t.iter().all(|(x, _, _)| x != "input" && x != "output"), "details are folded away");
        // times: one right-aligned column for turns and results alike
        let mut out = render_run(two_node_run());
        let rights: Vec<f32> = out
            .shapes
            .iter()
            .filter_map(|cs| match &cs.shape {
                Shape::Text(t) if t.galley.text().starts_with('+') && t.galley.text().ends_with('s') => Some(t.pos.x + t.galley.size().x),
                _ => None,
            })
            .collect();
        assert_eq!(rights.len(), 3, "a turn, a result and a turn: {rights:?}");
        assert!(rights.iter().all(|r| (r - rights[0]).abs() < 0.6), "timestamps share a right edge: {rights:?}");
        out.textures_delta.clear();
    }

    /// An opened turn stacks its parts: the model's title, then the tool's title above its input above its
    /// output, sharing a left edge.
    #[test]
    fn an_opened_turn_stacks_the_tool_title_input_and_output() {
        let mut run = two_node_run();
        run.turn_open.insert((0, 1), true);
        let t = render_texts(run);
        let find_after = |s: &str, y: f32| t.iter().find(|(x, _, ty)| x == s && *ty > y).unwrap_or_else(|| panic!("no text {s:?} below {y} in {:?}", t.iter().map(|(x, _, _)| x.as_str()).collect::<Vec<_>>()));
        let row = t.iter().find(|(x, _, _)| x == "#1").unwrap();
        let title = find_after("bash · 30ms", row.2);
        let input_label = find_after("input", title.2);
        let input_text = find_after("{\"command\": \"ls -la\"}", input_label.2 - 1.0);
        let output_label = find_after("output", input_text.2);
        assert!(title.2 < input_label.2 && input_label.2 < input_text.2 && input_text.2 < output_label.2, "title, input and output stack: {title:?} {input_label:?} {input_text:?} {output_label:?}");
        assert!((input_label.1 - title.1).abs() < 1.0 && (output_label.1 - title.1).abs() < 1.0, "and share a left edge");
        let short = t.iter().find(|(x, _, y)| x == "a.txt [exit code 0]" && (*y - output_label.2).abs() < 6.0);
        assert!(short.is_some(), "a short output sits on the line of its label, without a box: {:?}", t.iter().filter(|(_, _, y)| *y > output_label.2 - 4.0 && *y < output_label.2 + 20.0).collect::<Vec<_>>());
    }

    #[test]
    fn a_sub_agents_calls_are_indented_under_the_call_that_asked_it() {
        let mut run = two_node_run();
        feed(&mut run, 130.0, r#"{"event":"node_start","node":"lead"}"#);
        feed(&mut run, 131.0, r#"{"event":"llm_end","node":"lead","model":"m","ms":10,"text":""}"#);
        feed(&mut run, 132.0, r#"{"event":"tool_end","node":"lead","tool":"grep","id":"t1","ms":5,"output":"hit","agent":"scout","via":"a1"}"#);
        feed(&mut run, 133.0, r#"{"event":"tool_end","node":"lead","tool":"ask_scout","id":"a1","ms":9,"output":"found"}"#);
        let gi = run.groups.len() - 1;
        run.turn_open.insert((gi, 1), true);
        let t = render_texts(run);
        let find = |s: &str| t.iter().find(|(x, _, _)| x.starts_with(s)).unwrap_or_else(|| panic!("no {s:?} in {:?}", t.iter().map(|(x, _, _)| x.as_str()).collect::<Vec<_>>()));
        let (ask, inner) = (find("ask_scout · 9ms"), find("scout · grep"));
        assert!(inner.2 > ask.2 && inner.1 > ask.1 + 10.0, "below and to the right of its call: {ask:?} {inner:?}");
    }

    #[test]
    fn the_system_and_user_prompts_show_under_the_node_before_its_first_model_call() {
        let build = || {
            let mut run = two_node_run();
            feed(&mut run, 1.2, r#"{"event":"llm_start","node":"writer","model":"gpt-x","prompt":"p","system":"You are a careful poet.","user":"Write about roses"}"#);
            let pi = run.lines.iter().position(|l| l.kind == LineKind::Prompt).unwrap();
            run.line_open.insert(pi, true);
            run
        };
        let t = render_texts(build());
        let at = |s: &str| t.iter().find(|(x, _, _)| x == s).map(|(_, _, y)| *y);
        let (sys_l, sys, usr_l, usr) = (at("system"), at("You are a careful poet."), at("user"), at("Write about roses"));
        assert!(sys_l.is_some() && sys.is_some() && usr_l.is_some() && usr.is_some(), "{:?}", t.iter().map(|(x, _, _)| x.as_str()).collect::<Vec<_>>());
        assert!(sys_l < sys && sys < usr_l && usr_l < usr, "system, then user, each under its label");
        assert!(t.iter().any(|(x, _, _)| x == "prompts given to the model"));
        let mut run = build();
        run.filter = LogFilter::Tools;
        assert!(!render_texts(run).iter().any(|(x, _, _)| x == "Write about roses"), "the Tools filter leaves the prompts out");
    }

    #[test]
    fn a_long_run_folds_its_earlier_turns_into_one_row() {
        let mut run = RunState::new();
        run.started = Some(0.0);
        run.status = RunStatus::Running;
        feed(&mut run, 1.0, r#"{"event":"node_start","node":"dev"}"#);
        for i in 0..30 {
            let t = 2.0 + i as f64;
            feed(&mut run, t, r#"{"event":"llm_end","node":"dev","model":"m","ms":1000,"text":"","input_tokens":1000,"output_tokens":10,"tool_calls":["bash"]}"#);
            feed(&mut run, t + 0.5, r#"{"event":"tool_end","node":"dev","tool":"bash","ms":10,"output":"ok"}"#);
        }
        let t = render_texts(run);
        assert!(t.iter().any(|(x, _, _)| x == "24 earlier turns (1–24)"), "{:?}", t.iter().map(|(x, _, _)| x.as_str()).filter(|x| x.contains("turn")).collect::<Vec<_>>());
        assert!(t.iter().any(|(x, _, _)| x == "#30") && !t.iter().any(|(x, _, _)| x == "#5"), "only the latest turns stay");
    }

    /// Hovering a row shows a "copy" link. It used to be added with `ui.put`, which moved the layout
    /// cursor, so a short row grew while hovered and a log that follows a running workflow jittered.
    #[test]
    fn hovering_a_row_does_not_change_the_height_of_the_content() {
        let mut r = RunState::new();
        r.started = Some(0.0);
        r.status = RunStatus::Running;
        r.push_intro("Starting", "x");
        let line = &r.lines[0];
        let height = |hover: bool| {
            let ctx = egui::Context::default();
            let mut events = vec![];
            if hover {
                events.push(egui::Event::PointerMoved(pos2(60.0, 18.0)));
            }
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))), events, ..Default::default() };
            let mut h = 0.0;
            for _ in 0..3 {
                let mut out = ctx.run_ui(input.clone(), |ui| {
                    ui.scope(|ui| {
                        ui.set_width(700.0);
                        child_row(ui, 0, line, false, 0.0, true);
                        h = ui.min_rect().height();
                    });
                });
                out.textures_delta.clear();
            }
            h
        };
        assert!(height(false) < 40.0, "the row is shorter than the copy link's offset, as in the bug");
        assert_eq!(height(false), height(true), "hover must not change the layout");
    }

    /// Renders the tab in every state that changes the layout; nothing may panic (egui asserts on
    /// layout mistakes such as a negative width).
    #[test]
    fn result_tab_lists_each_node_with_earlier_runs_folded() {
        use crate::app::App;
        use egui::{pos2, vec2, Rect};
        let mut app = App::new();
        app.config.set_default_vars(&[]);
        app.run = RunState::new();
        app.run.view = RunView::Result;
        app.run.status = RunStatus::Finished;
        for (node, iteration, text) in [("developer", 1, "{\n  \"dev_summary\":\n    first\n}"), ("tester", 1, "{\n  \"test_report\": \"ok\"\n}"), ("developer", 2, "{\n  \"dev_summary\":\n    second\n}")] {
            app.run.results.push(NodeResult { node: node.into(), iteration, at: 1.0, text: text.into(), json: "{}".into() });
        }
        app.run.final_state = Some("{\n  \"x\": 1\n}".into());
        let ctx = egui::Context::default();
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 920.0))), ..Default::default() };
        let mut texts = String::new();
        for _ in 0..3 {
            let mut out = ctx.run_ui(input.clone(), |ui| {
                let r = ui.max_rect();
                app.run_view(ui, Rect::from_min_max(pos2(r.left() + 248.0, r.top() + 118.0), pos2(r.right() - 20.0, r.bottom() - 20.0)));
            });
            texts = out.shapes.iter().map(|s| format!("{:?}", s.shape)).collect::<String>();
            out.textures_delta.clear();
        }
        for want in ["developer", "tester", "run 2 of 2", "Earlier runs (1)", "second"] {
            assert!(texts.contains(want), "{want} is drawn on the Result tab");
        }
    }

    #[test]
    fn run_tab_renders_every_filter_wrap_fold_and_pane_width() {
        use crate::app::App;
        use egui::{pos2, vec2, Rect};
        let render = |app: &mut App, w: f32, h: f32| {
            let ctx = egui::Context::default();
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h))), ..Default::default() };
            for _ in 0..3 {
                let mut out = ctx.run_ui(input.clone(), |ui| {
                    let r = ui.max_rect();
                    app.run_view(ui, Rect::from_min_max(pos2(r.left() + 248.0, r.top() + 118.0), pos2(r.right() - 20.0, r.bottom() - 20.0)));
                });
                out.textures_delta.clear();
            }
        };
        let mut app = App::new();
        app.config.set_default_vars(&[]);
        app.run = busy_run();
        app.run.status = RunStatus::Waiting;
        app.run.prompt = "Approve?".into();
        for filter in [LogFilter::All, LogFilter::Nodes, LogFilter::Model, LogFilter::Tools, LogFilter::Errors] {
            for wrap in [false, true] {
                app.run.filter = filter;
                app.run.wrap = wrap;
                render(&mut app, 1440.0, 920.0);
            }
        }
        app.run.filter = LogFilter::All;
        app.run.fold_all(true);
        render(&mut app, 1440.0, 920.0);
        app.run.fold_all(false);
        render(&mut app, 1440.0, 920.0);
        app.run.search = "poem".into();
        render(&mut app, 1440.0, 920.0);
        app.run.search = "no such text anywhere".into();
        render(&mut app, 1440.0, 920.0); // empty result
        app.run.search.clear();
        app.run.input_open = true;
        app.run.view = RunView::Result;
        render(&mut app, 1440.0, 920.0);
        app.run.final_state = Some("{\n  \"x\": 1\n}".into());
        render(&mut app, 1440.0, 920.0);
        app.run.view = RunView::Log;
        // narrow window and extreme split positions
        for split in [0.0, 360.0, 5000.0] {
            app.run.split = Some(split);
            render(&mut app, 1100.0, 640.0);
        }
        app.run = RunState::new();
        render(&mut app, 1440.0, 920.0); // no run yet
    }

    #[test]
    fn the_figures_strip_shows_calls_tokens_time_and_context() {
        let idle = kpis(&RunState::new(), 0.0);
        assert_eq!(idle.len(), 6, "every figure has a value before anything ran");
        assert!(idle.iter().all(|k| !k.sub.contains("not reported") && !k.sub.starts_with("avg")), "{idle:?}");
        assert!(!strings(RunState::new()).iter().any(|t| t == "Model calls"), "no strip before a run");
        let mut r = RunState::new();
        r.started = Some(0.0);
        r.status = RunStatus::Running;
        feed(&mut r, 1.0, r#"{"event":"llm_end","node":"a","model":"m","ms":2000,"text":"","input_tokens":10000,"output_tokens":400,"cached_tokens":8000,"reasoning_tokens":100}"#);
        feed(&mut r, 2.0, r#"{"event":"llm_end","node":"a","model":"m","ms":2000,"text":"","input_tokens":12000,"output_tokens":300}"#);
        feed(&mut r, 3.0, r#"{"event":"llm_end","node":"a","model":"m","ms":2000,"text":"","input_tokens":14000,"output_tokens":300}"#);
        feed(&mut r, 4.0, r#"{"event":"tool_end","node":"a","tool":"bash","ms":2000,"output":"ok"}"#);
        let k = kpis(&r, 9.0);
        let by = |l: &str| k.iter().find(|k| k.label == l).unwrap().clone();
        assert_eq!((by("Model calls").value.as_str(), by("Model calls").sub.as_str()), ("3", "avg 2.0 s"));
        assert_eq!(by("Tool calls").value, "1");
        assert_eq!((by("Input tokens").value.as_str(), by("Input tokens").sub.as_str()), ("36.0k", "8.0k cached (22%) · 28.0k new"));
        assert_eq!((by("Output tokens").value.as_str(), by("Output tokens").sub.as_str()), ("1.0k", "100 reasoning · 900 answer"));
        assert_eq!((by("Total run time").value.as_str(), by("Total run time").sub.as_str(), by("Total run time").lead.map(|l| l.0)), ("9.0s", "75% model", Some("Running")));
        assert_eq!(idle.iter().find(|k| k.label == "Total run time").unwrap().value, "–");
        assert_eq!((by("Context size").value.as_str(), by("Context size").sub.as_str()), ("14.0k", "+2.0k per call"));
        assert_eq!(by("Context size").spark, [10000, 12000, 14000]);
        // a provider that reports no usage says so instead of showing zeros as facts
        let mut quiet = RunState::new();
        feed(&mut quiet, 1.0, r#"{"event":"tool_end","node":"a","tool":"bash","ms":10,"output":"ok"}"#);
        let q = kpis(&quiet, 9.0);
        assert_eq!(q.iter().find(|k| k.label == "Input tokens").unwrap().sub, "not reported");
        assert!(strings(r).iter().any(|t| t == "Model calls"), "and there is one once there is a run");
    }

    #[test]
    fn alerts_name_the_loop_or_the_stall_and_only_while_the_run_is_active() {
        let mut r = RunState::new();
        r.started = Some(0.0);
        r.status = RunStatus::Running;
        assert_eq!(alert(&r, 1.0), None);
        for i in 0..4 {
            feed(&mut r, i as f64, r#"{"event":"tool_end","node":"coder","tool":"bash","ms":1,"output":"ok"}"#);
        }
        let a = alert(&r, 5.0).unwrap();
        assert!(a.loop_hint && a.text.contains("coder made 4 similar “bash” calls") && a.text.contains("auto-stop"), "{}", a.text);
        r.loop_stop = 8;
        assert!(alert(&r, 5.0).unwrap().text.contains("stops by itself at 8"));
        r.dismiss_loop_alert();
        assert_eq!(alert(&r, 5.0), None);
        feed(&mut r, 6.0, r#"{"event":"node_start","node":"coder"}"#);
        feed(&mut r, 6.0, r#"{"event":"llm_end","node":"coder","model":"m","ms":3000,"text":"","input_tokens":1,"output_tokens":1}"#);
        feed(&mut r, 7.0, r#"{"event":"llm_start","node":"coder","model":"m","prompt":"p"}"#);
        let s = alert(&r, 90.0).unwrap();
        assert!(!s.loop_hint && s.text.contains("coder has waited") && s.text.contains("3.0 s on average"), "{}", s.text);
        r.status = RunStatus::Finished;
        assert_eq!(alert(&r, 90.0), None);
    }

    #[test]
    fn the_rail_lists_graph_nodes_and_filters_the_log_to_one() {
        let run = two_node_run();
        let mut app = crate::app::App::new();
        app.config.set_default_vars(&[]);
        let rail = run.rail(&app.graph);
        assert!(rail.iter().any(|n| n.ident == "writer" && n.state == Some(NodeRun::Done)), "ran nodes outside the graph are added: {rail:?}");
        assert!(rail.iter().any(|n| n.ident == "checker" && n.state == Some(NodeRun::Running)));
        assert!(!rail.iter().any(|n| n.ident == "__start__" || n.name == "Start"));
        let mut filtered = two_node_run();
        filtered.node_filter = Some("checker".into());
        let all: Vec<String> = render_texts(two_node_run()).into_iter().map(|t| t.0).collect();
        let only: Vec<String> = render_texts(filtered).into_iter().map(|t| t.0).collect();
        assert!(all.iter().any(|t| t == "writer") && all.iter().any(|t| t == "checker"));
        assert!(only.iter().any(|t| t == "checker"), "{only:?}");
        assert!(!only.iter().any(|t| t.contains("a.txt")), "the other node's lines are gone: {only:?}");
        assert!(RunState::new().rail(&app.graph).is_empty(), "no rail before a run reports anything");
    }

    #[test]
    fn the_run_tab_shows_the_figures_strip_and_the_loop_band() {
        let mut run = two_node_run();
        for i in 0..4 {
            feed(&mut run, 8.0 + i as f64, r#"{"event":"tool_end","node":"checker","tool":"bash","ms":10,"output":"ok"}"#);
        }
        run.options_open = true;
        let texts: Vec<String> = render_texts(run).into_iter().map(|t| t.0).collect();
        for want in ["Model calls", "Tool calls", "Input tokens", "Output tokens", "Context size"] {
            assert!(texts.iter().any(|t| t == want), "{want} missing: {texts:?}");
        }
        assert!(texts.iter().any(|t| t.starts_with("Possible loop: checker")), "{texts:?}");
        assert!(texts.iter().any(|t| t == "Stop run") && texts.iter().any(|t| t == "Dismiss"));
        assert!(texts.iter().any(|t| t == "Auto-stop on repeats"));
    }

    /// Once the run is over the headline ("Finished in …") and the totals under it are gone from the tab: the
    /// status bar and the figures strip say the same, so the space goes to the panes.
    #[test]
    fn a_finished_run_drops_the_headline_and_the_totals_and_moves_the_panes_up() {
        let mut run = two_node_run();
        feed(&mut run, 9.0, r#"{"event":"node_end","node":"checker","ms":100}"#);
        run.status = RunStatus::Finished;
        run.finished = Some(9.0);
        let texts = render_texts(run);
        let shown: Vec<String> = texts.iter().map(|t| t.0.clone()).collect();
        assert!(!shown.iter().any(|t| t.starts_with("Finished in")), "the headline is gone: {shown:?}");
        assert!(!shown.iter().any(|t| t.contains("model calls")), "{shown:?}");
        // The figures are still there, and where the header used to start: the space went to the panes.
        // Panel top is 118 (render_run) + 12 (no header) + 58 (KPI tile) + 6 (label padding) = 194.
        let y_done = texts.iter().find(|t| t.0 == "Model calls").map(|t| t.1).unwrap();
        assert!(y_done < 194.0, "the figures strip did not move up with the header: {y_done}");
    }

    /// A failed run loses its header too: the sub-line was the totals, which the status bar and the figures
    /// strip already carry, and the outcome band states the failure.
    #[test]
    fn a_failed_run_drops_its_header_and_the_totals_with_it() {
        let mut run = two_node_run();
        feed(&mut run, 9.0, r#"{"event":"node_error","node":"checker","message":"boom"}"#);
        run.status = RunStatus::Failed;
        run.finished = Some(9.0);
        let texts = render_texts(run);
        let shown: Vec<String> = texts.iter().map(|t| t.0.clone()).collect();
        assert!(!shown.iter().any(|t| t.starts_with("Failed after")), "{shown:?}");
        assert!(!shown.iter().any(|t| t.contains("model calls")), "{shown:?}");
        assert!(shown.iter().any(|t| t.starts_with("The run failed in checker: boom")), "{shown:?}");
        let y_done = texts.iter().find(|t| t.0 == "Model calls").map(|t| t.1).unwrap();
        assert!(y_done < 194.0, "the figures strip did not move up with the header: {y_done}");
    }

    /// A run that would not start, or that the user stopped, has no outcome band: the header is dropped all the
    /// same, and the log says why.
    #[test]
    fn a_stopped_run_drops_its_header_and_the_log_says_why() {
        let mut run = two_node_run();
        run.stop(9.0, "The run was stopped.");
        let shown: Vec<String> = strings(run);
        assert!(!shown.iter().any(|t| t.starts_with("Failed after")), "{shown:?}");
        assert!(!shown.iter().any(|t| t.contains("model calls")), "{shown:?}");
        assert!(shown.iter().any(|t| t.contains("The run was stopped.")), "{shown:?}");
    }

    /// A live run has no headline either: the Total run time tile says it is running, and the figures are there from the start.
    #[test]
    fn a_running_run_shows_live_figures_and_no_headline() {
        let mut run = RunState::new();
        run.status = RunStatus::Running;
        run.started = Some(0.0);
        let t = strings(run);
        assert!(t.iter().any(|x| x == "Model calls"), "{t:?}");
        assert!(!t.iter().any(|x| x.starts_with("Now: ") || x == "Starting…" || x == "not reported"), "{t:?}");
        // the tab row is not drawn here, so any "Running · " would be the panel's own
        let t = strings(two_node_run());
        assert!(!t.iter().any(|x| x.starts_with("Running · ") || x.starts_with("Now: ")), "{t:?}");
    }

    #[test]
    fn the_responses_api_option_is_on_the_run_tab() {
        let mut run = RunState::new();
        run.options_open = true;
        let texts: Vec<String> = render_texts(run).into_iter().map(|t| t.0).collect();
        assert!(texts.iter().any(|t| t == "Use Responses API") && texts.iter().any(|t| t == "OpenAI API"), "{texts:?}");
    }
    fn strings(run: RunState) -> Vec<String> {
        render_texts(run).into_iter().map(|t| t.0).collect()
    }

    #[test]
    fn the_timeline_has_a_lane_per_node_and_a_legend() {
        let mut run = two_node_run();
        run.view = RunView::Timeline;
        let t = strings(run);
        for want in ["writer", "checker", "model call", "tool call", "Timeline", "Export trace"] {
            assert!(t.iter().any(|x| x == want), "{want} missing: {t:?}");
        }
        let mut empty = RunState::new();
        empty.view = RunView::Timeline;
        assert!(strings(empty).iter().any(|x| x == "Nothing has run yet"));
    }

    #[test]
    fn compare_lists_the_totals_the_nodes_and_the_state_against_the_chosen_run() {
        let mut run = two_node_run();
        feed(&mut run, 8.0, r#"{"event":"done","state":{"poem":"roses","n":1}}"#);
        let mut base = run.summary("2 h ago · Mock", 8.0);
        base.seconds += 4.0;
        base.tok.input += 3000;
        base.nodes.pop();
        base.final_json = Some(r#"{"poem":"violets","n":1}"#.into());
        run.baseline = Some(base);
        run.view = RunView::Compare;
        let t = strings(run);
        for want in ["This run against the saved one", "Time", "Input tokens", "Nodes (time over all of a node's executions)", "new", "−4.0s", "Final state", "1 key differs, 1 the same.", "poem"] {
            assert!(t.iter().any(|x| x == want), "{want} missing: {t:?}");
        }
        let mut none = RunState::new();
        none.view = RunView::Compare;
        assert!(strings(none).iter().any(|x| x == "Nothing to compare yet"));
    }

    #[test]
    fn a_failed_or_waiting_run_gets_a_band_with_actions_but_a_stopped_one_does_not() {
        use crate::runpanes::outcome_band;
        let mut run = two_node_run();
        assert!(outcome_band(&run).is_none(), "a run that is going fine has no band");
        feed(&mut run, 8.0, r#"{"event":"node_error","node":"checker","message":"pytest exploded\nmore"}"#);
        feed(&mut run, 8.5, r#"{"event":"error","message":"pytest exploded"}"#);
        let b = outcome_band(&run).unwrap();
        assert!(b.failed && b.node.as_deref() == Some("checker") && b.text == "The run failed in checker: pytest exploded", "{}", b.text);
        let t = strings(run);
        for want in ["Show in log", "Copy error", "Run again"] {
            assert!(t.iter().any(|x| x == want), "{want} missing: {t:?}");
        }
        let mut stopped = two_node_run();
        stopped.stop(9.0, "The run was stopped.");
        assert_eq!(state_word(&stopped).map(|s| s.0), Some("Stopped"), "a stop is not shown as a failure");
        assert!(outcome_band(&stopped).is_none());

        let mut waiting = two_node_run();
        feed(&mut waiting, 8.0, r#"{"event":"node_start","node":"approve"}"#);
        feed(&mut waiting, 8.5, r#"{"event":"interrupt","value":["Approve the draft?"],"next":["approve"]}"#);
        let b = outcome_band(&waiting).unwrap();
        assert!(!b.failed && b.text == "approve is waiting for you: Approve the draft?", "{}", b.text);
    }

    #[test]
    fn saved_runs_are_listed_with_their_figures_and_open_or_compare_buttons() {
        use crate::history::{Meta, Outcome, Past};
        let mut run = RunState::new();
        let now = crate::history::unix_now();
        run.past = vec![
            Past { dir: "/x/run-1".into(), meta: Meta { id: "run-1".into(), workflow: "W".into(), mock: true, unix: now - 7200, outcome: Outcome::Finished, seconds: 4.5, llm_calls: 2, tool_calls: 1, tokens_in: 51_630, tokens_out: 900, tokens_cached: 0, profile: String::new() }, input: String::new(), asked: String::new() },
            Past { dir: "/x/run-0".into(), meta: Meta { id: "run-0".into(), workflow: "W".into(), mock: false, unix: now - 90_000, outcome: Outcome::Interrupted, seconds: 0.0, llm_calls: 0, tool_calls: 0, tokens_in: 0, tokens_out: 0, tokens_cached: 0, profile: String::new() }, input: String::new(), asked: String::new() },
        ];
        // what `refresh_past` sees for the app drawn here, so that the list above is not read again
        run.past_key = Some((None, false, crate::runreport::input_key(&crate::app::App::new().graph)));
        run.past_stale = false;
        run.history_open = true;
        let t = strings(run);
        for want in ["History (2)", "2 h ago · Mock", "1 d ago · Live", "finished · 4.5s · 2 model / 1 tool calls · 51.6k in / 900 out", "interrupted: Graphelier was closed during the run", "Open", "Compare"] {
            assert!(t.iter().any(|x| x == want), "{want} missing: {t:?}");
        }
    }

    #[test]
    fn a_saved_run_on_screen_says_so_and_can_be_closed() {
        let mut run = two_node_run();
        run.viewing = Some(("run-1".into(), "2 h ago · Mock".into()));
        let t = strings(run);
        assert!(t.iter().any(|x| x.starts_with("Showing a saved run (2 h ago · Mock)")) && t.iter().any(|x| x == "Close"), "{t:?}");
    }

    #[test]
    fn a_paused_run_offers_continue_and_step_and_says_where_it_holds() {
        use crate::runpanes::outcome_band;
        let mut run = two_node_run();
        run.status = RunStatus::Running;
        feed(&mut run, 8.0, r#"{"event":"paused","next":["checker"],"state":{"poem":"roses"}}"#);
        let b = outcome_band(&run).unwrap();
        assert!(!b.failed && b.text.starts_with("Paused before: checker"), "{}", b.text);
        assert_eq!(state_word(&run).map(|s| s.0), Some("Paused"));
        run.options_open = true;
        let t = strings(run);
        for want in ["Continue", "Step", "Stop run", "Pause after each step", "Debugging"] {
            assert!(t.iter().any(|x| x == want), "{want} missing: {t:?}");
        }
    }

    #[test]
    fn a_failed_run_whose_process_is_still_there_can_be_retried_from_the_failed_node() {
        use crate::runpanes::outcome_band;
        let mut run = two_node_run();
        feed(&mut run, 8.0, r#"{"event":"node_error","node":"checker","message":"pytest exploded"}"#);
        feed(&mut run, 8.5, r#"{"event":"error","message":"pytest exploded"}"#);
        assert!(outcome_band(&run).unwrap().retry.is_none(), "no process or no saved step: no retry");
        let gi = run.groups.iter().rposition(|g| g.node == "checker").unwrap();
        run.groups[gi].checkpoint = Some("cp-checker".into());
        run.retry_ok = true;
        let b = outcome_band(&run).unwrap();
        assert_eq!(b.retry, Some(gi));
        assert!(strings(run).iter().any(|x| x == "Retry from checker"));
    }
}
