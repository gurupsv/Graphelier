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
use crate::env::{self, Tracing};
use crate::json;
use crate::runturn::{self, Row, Turn};
use crate::runview::*;
use crate::theme::*;
use crate::ui_kit as kit;

const BAR_H: f32 = 34.0;
const HEADER_H: f32 = 32.0;
const TAG_W: f32 = 50.0;
const TIME_W: f32 = 58.0;
/// Lines of a text block shown before "Show more".
const BLOCK_LINES: usize = 12;

// ---- small helpers -----------------------------------------------------------------------------

/// `51630` -> `51.6k`.
pub fn tokens(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{:.1}k", n as f64 / 1000.0),
        _ => format!("{:.1}M", n as f64 / 1_000_000.0),
    }
}

/// The headline of the run for the Run tab and the status bar: `Running · 8m 25s`.
pub fn status_line(run: &RunState, now: f64) -> (String, Color32) {
    let elapsed = run.started.map(|s| run.finished.unwrap_or(now) - s).unwrap_or(0.0);
    match run.status {
        RunStatus::Idle => ("Ready".to_string(), MUTED),
        RunStatus::Running => (format!("Running · {}", secs(elapsed)), PRIMARY),
        RunStatus::Waiting => (format!("Waiting for your reply · {}", secs(elapsed)), AMBER_TEXT),
        RunStatus::Finished => (format!("Finished in {}", secs(elapsed)), SUCCESS),
        RunStatus::Failed => (format!("Failed after {}", secs(elapsed)), DANGER),
    }
}

/// `54 model calls · 78 tool calls · 1.7M in / 18.4k out tokens`, empty before anything ran.
pub fn totals_line(run: &RunState) -> String {
    let (llm, tools, tin, tout) = run.totals();
    let mut parts = vec![];
    if llm + tools > 0 {
        parts.push(plural(llm, "model call"));
        parts.push(plural(tools, "tool call"));
    }
    if tin + tout > 0 {
        parts.push(format!("{} in / {} out tokens", tokens(tin), tokens(tout)));
    }
    parts.join(" · ")
}

/// The second line of the header: what the run is doing right now, or how it ended.
fn now_line(run: &RunState, now: f64) -> String {
    match run.status {
        RunStatus::Idle => "Set the input on the left and press Run workflow.".to_string(),
        RunStatus::Running => match run.activity.iter().min_by(|a, b| a.1.node_since.total_cmp(&b.1.node_since)) {
            Some((node, a)) => format!("Now: {node} · {} · {}", a.what, secs(now - a.what_since)),
            None => "Starting…".to_string(),
        },
        RunStatus::Waiting => runturn::first_line(&run.prompt),
        RunStatus::Finished => totals_line(run),
        RunStatus::Failed => match run.node_err.iter().next() {
            Some((node, msg)) => format!("{node}: {}", runturn::first_line(msg)),
            None => totals_line(run),
        },
    }
}

fn plural(n: u32, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

fn state_color(s: GroupState) -> Color32 {
    match s {
        GroupState::Running => PRIMARY,
        GroupState::Waiting => AMBER_TEXT,
        GroupState::Done => SUCCESS,
        GroupState::Failed => DANGER,
        GroupState::Stopped => MUTED,
    }
}

/// Text colours that stay readable (>= 4.5:1) on the soft tag backgrounds.
pub const AMBER_TEXT: Color32 = rgb(0x8a5200);
const BLUE_TEXT: Color32 = rgb(0x1f5f94);
const GREY_TAG: Color32 = rgb(0xefedf4);
const RED_TAG: Color32 = rgb(0xfdf0ee);

fn tag_of(kind: LineKind) -> (&'static str, Color32, Color32) {
    match kind {
        LineKind::Llm => ("model", BLUE_TEXT, TILE_BLUE),
        LineKind::Tool => ("tool", SUCCESS, TILE_GREEN),
        LineKind::Update => ("result", PRIMARY, PRIMARY_SOFT),
        LineKind::Error => ("error", DANGER, RED_TAG),
        LineKind::Waiting => ("waiting", AMBER_TEXT, TILE_AMBER),
        LineKind::Done => ("done", SUCCESS, TILE_GREEN),
        LineKind::Log => ("print", MUTED, GREY_TAG),
        LineKind::Info | LineKind::Node => ("info", MUTED, GREY_TAG),
    }
}

/// Which line kinds a filter lets through (a node's header always shows).
fn kind_shown(f: LogFilter, k: LineKind) -> bool {
    match f {
        LogFilter::All => true,
        LogFilter::Nodes => !matches!(k, LineKind::Llm | LineKind::Tool | LineKind::Update | LineKind::Log),
        LogFilter::Model => matches!(k, LineKind::Llm | LineKind::Error),
        LogFilter::Tools => matches!(k, LineKind::Tool | LineKind::Error),
        LogFilter::Errors => k == LineKind::Error,
    }
}

fn matches_query(l: &RunLine, q: &str) -> bool {
    q.is_empty() || [&l.title, &l.body, &l.detail, &l.node].iter().any(|s| s.to_lowercase().contains(q))
}

/// What "copy" puts on the clipboard for a line.
fn copy_text(l: &RunLine) -> String {
    match l.kind {
        LineKind::Tool if !l.detail.is_empty() => format!("{}\n{}", l.detail, l.body),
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
    }
}

// ---- painting ----------------------------------------------------------------------------------

fn chevron(p: &egui::Painter, c: egui::Pos2, open: bool, color: Color32) {
    let pts = if open { vec![c + vec2(-4.0, -2.0), c + vec2(4.0, -2.0), c + vec2(0.0, 3.0)] } else { vec![c + vec2(-2.0, -4.0), c + vec2(-2.0, 4.0), c + vec2(3.0, 0.0)] };
    p.add(Shape::convex_polygon(pts, color, Stroke::NONE));
}

/// The status marker of a group: a spinner while running, else a dot (a ring when paused).
fn marker(p: &egui::Painter, c: egui::Pos2, st: GroupState, now: f64) {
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
fn block(ui: &mut Ui, id: egui::Id, label: &str, content: &str, mono: bool, wrap: bool, color: Color32) {
    if content.trim().is_empty() {
        return;
    }
    if !label.is_empty() {
        ui.label(RichText::new(label).size(11.5).color(MUTED));
    }
    let total = content.lines().count();
    let expanded = ui.data(|d| d.get_temp::<bool>(id).unwrap_or(false));
    let cut = !expanded && total > BLOCK_LINES;
    let shown: String = if cut { content.lines().take(BLOCK_LINES).collect::<Vec<_>>().join("\n") } else { content.to_string() };
    let mut rt = RichText::new(shown).size(11.0).color(color);
    if mono {
        rt = rt.monospace();
    }
    if mono {
        egui::Frame::new().fill(SURFACE).stroke(Stroke::new(1.0, BORDER)).corner_radius(cr(5.0)).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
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
        if ui.link(RichText::new(format!("Show {} more lines", total - BLOCK_LINES)).size(11.5)).clicked() {
            ui.data_mut(|d| d.insert_temp(id, true));
        }
    } else if expanded && total > BLOCK_LINES && ui.link(RichText::new("Show less").size(11.5)).clicked() {
        ui.data_mut(|d| d.insert_temp(id, false));
    }
}

/// One line of the log: a kind tag on the left, the content in the middle, the time on the right.
/// `indent` is where the tag starts (nested lines are indented under their node's header).
fn child_row(ui: &mut Ui, li: usize, l: &RunLine, wrap: bool, indent: f32) {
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
                    ui.add(egui::Label::new(RichText::new(&l.title).size(11.5).strong().color(INK)).wrap_mode(TextWrapMode::Wrap));
                    block(ui, id.with("body"), "", &l.body, false, wrap, INK);
                    if !l.detail.is_empty() {
                        egui::CollapsingHeader::new(RichText::new("prompt").size(11.5).color(MUTED)).id_salt(id.with("prompt")).show(ui, |ui| {
                            block(ui, id.with("prompt-text"), "", &l.detail, false, wrap, MUTED);
                        });
                    }
                }
                LineKind::Tool => {
                    ui.add(egui::Label::new(RichText::new(&l.title).size(11.5).strong().color(INK)).wrap_mode(TextWrapMode::Wrap));
                    block(ui, id.with("input"), "input", &l.detail, true, wrap, INK);
                    if runturn::is_short(&l.body) {
                        // "ok [exit code 0]" does not need a box of its own.
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("output").size(11.5).color(MUTED));
                            let one_line = l.body.split_whitespace().collect::<Vec<_>>().join(" ");
                            ui.add(egui::Label::new(RichText::new(one_line).monospace().size(11.0).color(INK)).wrap_mode(TextWrapMode::Truncate));
                        });
                    } else {
                        block(ui, id.with("output"), "output", &l.body, true, wrap, INK);
                    }
                }
                LineKind::Update => {
                    ui.add(egui::Label::new(RichText::new(&l.title).size(11.5).strong().color(INK)).wrap_mode(TextWrapMode::Wrap));
                    block(ui, id.with("body"), "", &l.body, true, wrap, INK);
                }
                LineKind::Error => {
                    ui.add(egui::Label::new(RichText::new(&l.title).size(11.5).strong().color(DANGER)).wrap_mode(TextWrapMode::Wrap));
                    block(ui, id.with("body"), "", &l.body, true, wrap, INK);
                }
                LineKind::Log => {
                    block(ui, id.with("body"), "", &l.body, true, true, MUTED);
                }
                LineKind::Info | LineKind::Waiting | LineKind::Done | LineKind::Node => {
                    ui.add(egui::Label::new(RichText::new(&l.title).size(11.5).strong().color(INK)).wrap_mode(TextWrapMode::Wrap));
                    block(ui, id.with("body"), "", &l.body, false, wrap, INK);
                }
            }
        });
    });
    ui.add_space(5.0);
    let rect = Rect::from_min_max(pos2(left, top), pos2(left + width, row.response.rect.bottom() + 5.0));
    let (name, fg, tint) = tag_of(l.kind);
    let p = ui.painter();
    match l.kind {
        LineKind::Error => p.set(bg, Shape::rect_filled(rect, 0.0, RED_TAG.gamma_multiply(0.6))),
        LineKind::Waiting => p.set(bg, Shape::rect_filled(rect, 0.0, TILE_AMBER.gamma_multiply(0.4))),
        LineKind::Done => p.set(bg, Shape::rect_filled(rect, 0.0, TILE_GREEN.gamma_multiply(0.5))),
        _ => {}
    }
    pill(p, pos2(left + indent, top + 6.0), name, fg, tint);
    if l.kind != LineKind::Log && (l.at > 0.0 || l.group.is_some()) {
        text(p, pos2(left + width - 8.0, top + 14.0), Align2::RIGHT_CENTER, &format!("+{}", secs(l.at)), 11.0, W::Regular, true, MUTED);
    }
    if indent > 0.0 {
        p.vline(left + indent - 8.0, rect.y_range(), Stroke::new(1.0, BORDER));
    }
    if ui.rect_contains_pointer(rect) && !matches!(l.kind, LineKind::Log) {
        let r = Rect::from_min_size(pos2(left + width - TIME_W - 2.0, top + 24.0), vec2(TIME_W - 2.0, 16.0));
        // `ui.put` would advance the layout cursor: on a short row the button sits below the row, so
        // merely hovering grew the scroll content, which moved the rows and the pointer with them (jitter
        // while the log follows a running workflow). Interact and paint at a fixed spot instead.
        let copy = ui.interact(r, id.with("copy"), Sense::click());
        let col = if copy.hovered() { PRIMARY.gamma_multiply(0.75) } else { PRIMARY };
        let tr = text(ui.painter(), r.right_center(), Align2::RIGHT_CENTER, "copy", 11.0, W::Regular, false, col);
        ui.painter().hline(tr.x_range(), tr.bottom() + 0.5, Stroke::new(1.0, col));
        if copy.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if copy.on_hover_text("Copy this entry").clicked() {
            ui.ctx().copy_text(copy_text(l));
        }
    }
}

/// A group's header. Returns the new open state when it was clicked.
fn group_header(ui: &mut Ui, run: &RunState, gi: usize, open: bool, now: f64) -> Option<bool> {
    let g = &run.groups[gi];
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, HEADER_H), Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, 0.0, SURFACE);
    }
    let cy = rect.center().y;
    chevron(p, pos2(rect.left() + 16.0, cy), open, MUTED);
    if !g.intro {
        marker(p, pos2(rect.left() + 34.0, cy), g.state, now);
    }
    let name_x = rect.left() + if g.intro { 32.0 } else { 48.0 };
    let name_r = text(p, pos2(name_x, cy), Align2::LEFT_CENTER, &g.node, 12.5, W::Semi, false, INK);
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
        let r = text(p, pos2(x, cy), Align2::LEFT_CENTER, &suffix, 11.0, W::Medium, false, if g.iteration > 1 && state_word.is_empty() { MUTED } else { state_color(g.state) });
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
        let col = if i == 0 { INK } else { MUTED };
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
            text(&p.with_clip_rect(clip.intersect(p.clip_rect())), pos2(x, cy), Align2::LEFT_CENTER, &preview, 11.0, W::Regular, false, MUTED);
        }
    }
    p.hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, BORDER));
    resp.clicked().then_some(!open)
}

/// A change the user made in the log: a node execution opened or folded, a turn opened or closed, the
/// earlier turns of a node unfolded or folded.
pub enum Toggle {
    Group(usize, bool),
    Turn(usize, usize, bool),
    Earlier(usize, bool),
}

/// `text` cut to `max_w` pixels, ending in an ellipsis when it did not fit.
fn fit(p: &egui::Painter, s: &str, size: f32, mono: bool, max_w: f32) -> String {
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
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let p = ui.painter();
    if open || resp.hovered() {
        p.rect_filled(rect, 0.0, SURFACE);
    }
    p.hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, BORDER));
    let cy = rect.center().y;
    let left = rect.left() + indent;
    chevron(p, pos2(left + 8.0, cy), open, MUTED);
    text(p, pos2(left + 20.0, cy), Align2::LEFT_CENTER, &format!("#{}", t.n), 11.0, W::Regular, true, MUTED);
    let mut x = left + 54.0;
    if let Some(li) = t.llm {
        let c = &lines[li].call;
        let label = format!("model {}", c.ms.map(millis).unwrap_or_default());
        let chip = Rect::from_min_size(pos2(x, cy - 9.0), vec2(88.0, 18.0));
        p.rect_filled(chip, cr(4.0), TILE_BLUE);
        text(p, chip.center(), Align2::CENTER_CENTER, label.trim_end(), 11.0, W::Medium, false, BLUE_TEXT);
        if c.tokens_in + c.tokens_out > 0 {
            text(p, pos2(chip.right() + 8.0, cy), Align2::LEFT_CENTER, &format!("{} → {}", tokens(c.tokens_in), tokens(c.tokens_out)), 11.0, W::Regular, true, MUTED);
        }
    }
    x += 88.0 + 8.0 + 96.0;

    // Right side: when it happened and how it ended.
    let right = rect.right() - 8.0;
    let at_r = text(p, pos2(right, cy), Align2::RIGHT_CENTER, &format!("+{}", secs(t.at(lines))), 11.0, W::Regular, true, MUTED);
    let mut limit = at_r.left() - 12.0;
    if let Some((ok, label)) = runturn::outcome(t, lines) {
        let col = if ok { SUCCESS } else { DANGER };
        let r = text(p, pos2(limit, cy), Align2::RIGHT_CENTER, &label, 11.0, W::Semi, false, col);
        p.circle_filled(pos2(r.left() - 8.0, cy), 3.0, col);
        limit = r.left() - 20.0;
    } else if t.failed() {
        let r = text(p, pos2(limit, cy), Align2::RIGHT_CENTER, "failed", 11.0, W::Semi, false, DANGER);
        p.circle_filled(pos2(r.left() - 8.0, cy), 3.0, DANGER);
        limit = r.left() - 20.0;
    }

    // Middle: the tool (a chip) and what it was given; else what the model said.
    if let Some(&first) = t.tools.first() {
        let l = &lines[first];
        let name = if l.call.name.is_empty() { "tool" } else { l.call.name.as_str() };
        let nw = measure(p, name, 10.5, false) + 12.0;
        let chip = Rect::from_min_size(pos2(x, cy - 9.0), vec2(nw, 18.0));
        p.rect_filled(chip, cr(4.0), TILE_GREEN);
        text(p, chip.center(), Align2::CENTER_CENTER, name, 11.0, W::Medium, false, SUCCESS);
        let mut sx = chip.right() + 8.0;
        if t.tools.len() > 1 {
            let more = text(p, pos2(sx, cy), Align2::LEFT_CENTER, &format!("+{} more", t.tools.len() - 1), 11.0, W::Regular, false, MUTED);
            sx = more.right() + 8.0;
        }
        let summary = runturn::one_line_input(&l.detail);
        let summary = if summary.is_empty() { runturn::first_line(&l.body) } else { summary };
        let shown = fit(p, &summary, 11.0, true, limit - sx);
        text(p, pos2(sx, cy), Align2::LEFT_CENTER, &shown, 11.0, W::Regular, true, INK);
    } else {
        let (src, col) = match (t.errors.first(), t.llm) {
            (Some(&e), _) => (runturn::first_line(&lines[e].body), DANGER),
            (None, Some(li)) => (runturn::first_line(&lines[li].body), INK),
            _ => (String::new(), INK),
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
        ui.painter().rect_filled(rect, 0.0, SURFACE);
    }
    let p = ui.painter();
    p.hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, BORDER));
    let cy = rect.center().y;
    let left = rect.left() + indent;
    chevron(p, pos2(left + 8.0, cy), !folded, MUTED);
    let head = if folded { format!("{count} earlier turns ({from}–{to})") } else { format!("Earlier turns ({from}–{to})") };
    let r = text(p, pos2(left + 20.0, cy), Align2::LEFT_CENTER, &head, 11.5, W::Semi, false, INK);
    let mut meta = vec![millis(ms)];
    if tok > 0 {
        meta.push(format!("{} tokens", tokens(tok)));
    }
    text(p, pos2(r.right() + 10.0, cy), Align2::LEFT_CENTER, &meta.join(" · "), 11.0, W::Regular, false, MUTED);
    text(p, pos2(rect.right() - 12.0, cy), Align2::RIGHT_CENTER, if folded { "Show" } else { "Hide" }, 11.0, W::Medium, false, PRIMARY);
    resp.clicked()
}

/// The scrolling log. Returns what the user toggled.
fn log_content(ui: &mut Ui, run: &RunState, now: f64) -> Vec<Toggle> {
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut toggles = vec![];
    if run.lines.is_empty() {
        ui.add_space(30.0);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("No runs yet").size(15.0).strong().color(INK));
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
                if let Some(new) = group_header(ui, run, gi, open, now) {
                    toggles.push(Toggle::Group(gi, new));
                }
                if open {
                    let items = runturn::build(&run.lines, &kids);
                    for row in runturn::plan(&items, &run.lines, run.turns_all.contains(&gi)) {
                        match row {
                            Row::Line(li) => child_row(ui, li, &run.lines[li], run.wrap, 26.0),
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
                                        child_row(ui, li, &run.lines[li], run.wrap, 44.0);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Some(_) => {} // drawn under its header
            None => {
                let line = l;
                if kind_shown(run.filter, line.kind) && matches_query(line, &q) {
                    shown += 1;
                    child_row(ui, i, line, run.wrap, 12.0);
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

/// The Mock | Live switch. Returns true when the choice changed. Live is amber so it is never missed.
fn mode_switch(ui: &mut Ui, mock: &mut bool) -> bool {
    let seg = |ui: &mut Ui, label: &str, on: bool, fg: Color32, fill: Color32, tip: &str| -> bool {
        let (fg, fill, edge) = if on { (fg, fill, LABEL_BORDER) } else { (MUTED, WHITE, BORDER) };
        let b = egui::Button::new(RichText::new(label).size(11.5).strong().color(fg)).fill(fill).stroke(Stroke::new(1.0, edge)).corner_radius(cr(11.0)).min_size(vec2(0.0, 22.0));
        ui.add(b).on_hover_text(tip).clicked()
    };
    let mut changed = false;
    ui.spacing_mut().item_spacing.x = 3.0;
    // right to left: Live is added first so it sits at the right of Mock
    if seg(ui, "Live", !*mock, AMBER_TEXT, TILE_AMBER, "Real models, using your API keys. They cost money, and tools such as bash really run.") && *mock {
        *mock = false;
        changed = true;
    }
    if seg(ui, "Mock", *mock, PRIMARY, PRIMARY_SOFT, "Offline fake model: no keys, no network, no cost.") && !*mock {
        *mock = true;
        changed = true;
    }
    changed
}

fn short_tracing(t: &Tracing) -> Option<(String, Color32)> {
    match t {
        Tracing::On { .. } => Some(("Langfuse on".into(), SUCCESS)),
        Tracing::Incomplete(m) => Some((format!("Langfuse: {m} missing"), DANGER)),
        Tracing::Off | Tracing::Disabled => None,
    }
}

impl App {
    pub fn run_view(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter_at(r);
        let now = ui.input(|i| i.time);
        let x = r.left() + 24.0;
        // The status headline: how the run is going, and what it is doing at this moment.
        let (headline, head_color) = status_line(&self.run, now);
        let mut hx = x;
        if self.run.active() {
            let state = if self.run.status == RunStatus::Waiting { GroupState::Waiting } else { GroupState::Running };
            marker(&p, pos2(x + 8.0, r.top() + 31.0), state, now);
            hx += 24.0;
        }
        text(&p, pos2(hx, r.top() + 31.0), Align2::LEFT_CENTER, &headline, 22.0, W::Bold, false, head_color);
        let sub = now_line(&self.run, now);
        if !sub.is_empty() {
            let clip = Rect::from_min_max(pos2(x, r.top() + 46.0), pos2(r.right() - 24.0, r.top() + 70.0));
            let shown = fit(&p, &sub, 12.5, false, clip.width());
            text(&p, pos2(x, r.top() + 58.0), Align2::LEFT_CENTER, &shown, 12.5, W::Regular, false, MUTED);
        }

        if self.run.input_auto {
            self.run.input = self.graph.default_input_json();
        }

        // ---- control bar ----------------------------------------------------------------------
        let bar = Rect::from_min_max(pos2(x, r.top() + 76.0), pos2(r.right() - 24.0, r.top() + 76.0 + BAR_H));
        let mut child = ui.new_child(UiBuilder::new().max_rect(bar).layout(Layout::left_to_right(Align::Center)));
        child.set_clip_rect(bar.intersect(ui.clip_rect()));
        let mut run_clicked = false;
        let mut stop_clicked = false;
        if self.run.active() {
            stop_clicked = kit::button(&mut child, "Stop", false, true);
        } else {
            run_clicked = kit::button(&mut child, "Run workflow", true, false);
        }
        let tracing = env::tracing_for(&self.global_env, &self.graph.env);
        let mut mode_changed = false;
        child.with_layout(Layout::right_to_left(Align::Center), |ui| {
            mode_changed = mode_switch(ui, &mut self.run.mock);
            if let Some((t, c)) = short_tracing(&tracing) {
                ui.add_space(8.0);
                ui.label(RichText::new(t).size(11.5).color(c));
            }
        });
        if mode_changed {
            // Remembered across restarts (the settings file also holds the global variables).
            if let Err(e) = env::save_run_mock(self.run.mock) {
                self.show_toast(format!("Couldn't remember the Mock / Live choice: {e}"), now);
            }
        }
        if run_clicked {
            self.start_run(now);
        }
        if stop_clicked {
            self.stop_run(now);
        }

        // ---- panes ----------------------------------------------------------------------------
        let top = r.top() + 76.0 + BAR_H + 12.0;
        let bottom = r.bottom() - 16.0;
        let total_w = r.right() - 24.0 - x;
        let min_left = 280.0_f32.min(total_w * 0.4);
        self.run.split = self.run.split.clamp(min_left, (total_w * 0.6).max(min_left));
        let left = Rect::from_min_max(pos2(x, top), pos2(x + self.run.split, bottom));
        let right = Rect::from_min_max(pos2(left.right() + 24.0, top), pos2(r.right() - 24.0, bottom));

        // The divider between the panes.
        let handle = Rect::from_min_max(pos2(left.right() + 4.0, top), pos2(left.right() + 20.0, bottom));
        let hr = ui.interact(handle, ui.scope_id().with("run_split"), Sense::drag());
        if hr.hovered() || hr.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            p.rect_filled(Rect::from_center_size(handle.center(), vec2(3.0, (handle.height() - 24.0).max(10.0))), cr(1.5), if hr.dragged() { PRIMARY } else { LABEL_BORDER });
        }
        if hr.dragged() {
            self.run.split += hr.drag_delta().x;
        }

        self.run_left_pane(ui, left);
        self.run_right_pane(ui, &p, right, now);
    }

    /// Input and options.
    fn run_left_pane(&mut self, ui: &mut Ui, left: Rect) {
        let mut child = ui.new_child(UiBuilder::new().max_rect(left));
        child.set_clip_rect(left.intersect(ui.clip_rect()));
        ScrollArea::vertical().id_salt("run_left").show(&mut child, |ui| {
            ui.set_width(left.width() - 8.0);
            let head = egui::CollapsingHeader::new(RichText::new("Input state (JSON)").size(11.5).strong().color(INK)).id_salt("run_input").open(Some(self.run.input_open)).show(ui, |ui| {
                kit::hint(ui, "The graph starts with this state. Keys come from the State & tools tab.");
                let mut text = self.run.input.clone();
                if kit::area(ui, "", &mut text, 9, true) {
                    self.run.input = text;
                    self.run.input_auto = false;
                }
                ui.horizontal(|ui| {
                    if !self.run.input_auto && kit::small_button(ui, "Reset to defaults", "Rebuild the input from the state schema") {
                        self.run.input_auto = true;
                    }
                    if json::parse(&self.run.input).is_err() {
                        ui.label(RichText::new("not valid JSON").size(11.0).color(DANGER));
                    }
                });
            });
            if head.header_response.clicked() {
                self.run.input_open = !self.run.input_open;
            }
            if !self.run.input_open {
                let one_line = self.run.input.split_whitespace().collect::<Vec<_>>().join(" ");
                let mut shown: String = one_line.chars().take(90).collect();
                if one_line.chars().count() > 90 {
                    shown.push('…');
                }
                ui.add(egui::Label::new(RichText::new(shown).monospace().size(11.5).color(MUTED)).wrap_mode(TextWrapMode::Wrap));
                if json::parse(&self.run.input).is_err() {
                    ui.label(RichText::new("not valid JSON").size(11.0).color(DANGER));
                }
            }

            ui.add_space(10.0);
            kit::label(ui, "Options");
            kit::hint(ui, "Switch to Live (top right) to call the real models; Relay remembers your choice. API keys and base URLs come from the Environment section of the State & tools tab (workflow and global variables), then from the shell that launched Relay.");
            let n_env = env::merge(&self.global_env, &self.graph.env).len();
            kit::hint(ui, &format!("{n_env} environment variable{} will be set for this run.", if n_env == 1 { "" } else { "s" }));
            let (trace_text, trace_color) = crate::settings_view::tracing_line(&env::tracing_for(&self.global_env, &self.graph.env));
            ui.label(RichText::new(trace_text).size(11.5).color(trace_color));
            if !self.run.mock {
                let missing = self.graph.missing_env(&self.global_env);
                if !missing.is_empty() {
                    ui.label(RichText::new(format!("Not set: {}", missing.join(", "))).size(11.5).color(DANGER));
                }
            }
            ui.add_space(6.0);
            kit::field(ui, "Python", &mut self.run.python, true);
            kit::hint(ui, "Needs langgraph, langchain and the provider package installed (pip install langgraph langchain langchain-anthropic).");
        });
    }

    /// Tabs, toolbar, summary and the log (or the final state), plus the reply box.
    fn run_right_pane(&mut self, ui: &mut Ui, p: &egui::Painter, right: Rect, now: f64) {
        p.rect_filled(right, cr(8.0), WHITE);
        p.rect_stroke(right, cr(8.0), Stroke::new(1.0, NODE_BORDER), egui::StrokeKind::Inside);
        let inner = right.shrink(1.0);
        let reply_h = if self.run.status == RunStatus::Waiting { 92.0 } else { 0.0 };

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
            if kit::toggle_chip(ui, if result_ready { "Result ●" } else { "Result" }, self.run.view == RunView::Result) {
                self.run.view = RunView::Result;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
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
                    if kit::small_button(ui, "Copy", "Copy the final state") {
                        ui.ctx().copy_text(fs.clone());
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
            let (llm, tools, tin, tout) = self.run.totals();
            let nodes = self.run.node_run.keys().filter(|k| !k.starts_with("__")).count();
            let mut parts = vec![plural(nodes as u32, "node")];
            if llm + tools > 0 {
                parts.push(plural(llm, "model call"));
                parts.push(plural(tools, "tool call"));
            }
            if tin + tout > 0 {
                parts.push(format!("{} in / {} out tokens", tokens(tin), tokens(tout)));
            }
            if nodes > 0 {
                child.label(RichText::new(parts.join(" · ")).size(11.0).color(MUTED));
            }
        }
        let y = child.min_rect().bottom() + 6.0;
        p.hline(inner.x_range(), y, Stroke::new(1.0, BORDER));
        let area = Rect::from_min_max(pos2(inner.left(), y + 1.0), pos2(inner.right(), inner.bottom() - reply_h));

        match self.run.view {
            RunView::Log => self.run_log_area(ui, area, now),
            RunView::Result => {
                let mut child = ui.new_child(UiBuilder::new().max_rect(area.shrink(12.0)));
                child.set_clip_rect(area.intersect(ui.clip_rect()));
                match self.run.final_state.clone() {
                    Some(fs) => {
                        ScrollArea::both().id_salt("run_result").auto_shrink([false, false]).show(&mut child, |ui| {
                            ui.add(egui::Label::new(RichText::new(fs).monospace().size(11.0).color(INK)).wrap_mode(TextWrapMode::Extend));
                        });
                    }
                    None => {
                        child.add_space(30.0);
                        child.vertical_centered(|ui| {
                            ui.label(RichText::new("No result yet").size(15.0).strong().color(INK));
                            kit::hint(ui, "The final state of the graph appears here when the run finishes.");
                        });
                    }
                }
            }
        }

        // ---- reply box ------------------------------------------------------------------------
        if self.run.status == RunStatus::Waiting {
            let rb = Rect::from_min_max(pos2(right.left() + 1.0, right.bottom() - reply_h), pos2(right.right() - 1.0, right.bottom() - 1.0));
            p.rect_filled(rb, 0.0, TILE_AMBER.gamma_multiply(0.45));
            let mut child = ui.new_child(UiBuilder::new().max_rect(rb.shrink2(vec2(12.0, 8.0))));
            let is_bp = self.run.prompt.starts_with("Paused before");
            let mut send = false;
            child.label(RichText::new(&self.run.prompt).size(11.5).color(INK));
            child.horizontal(|ui| {
                if !is_bp {
                    let resp = ui.add(egui::TextEdit::singleline(&mut self.run.reply).hint_text("Type your reply…").desired_width(right.width() - 150.0));
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        send = true;
                    }
                }
                if kit::button(ui, if is_bp { "Continue" } else { "Send reply" }, true, false) {
                    send = true;
                }
            });
            if send {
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
        for t in out.inner {
            match t {
                Toggle::Group(gi, open) => self.run.groups[gi].open = Some(open),
                Toggle::Turn(gi, n, open) => {
                    self.run.turn_open.insert((gi, n), open);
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
        if !at_bottom && self.run.active() {
            let btn = Rect::from_min_size(pos2(area.right() - 150.0, area.bottom() - 36.0), vec2(136.0, 26.0));
            let b = egui::Button::new(RichText::new("Jump to latest").size(11.5).strong().color(WHITE)).fill(PRIMARY).corner_radius(cr(13.0));
            if ui.put(btn, b).clicked() {
                self.run.jump_latest = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(r: &mut RunState, now: f64, line: &str) {
        r.apply_event(&json::parse(line).unwrap(), now);
    }

    /// A run with a loop (writer runs twice), a long tool output, a long single line, an error and a pause.
    fn busy_run() -> RunState {
        let mut r = RunState::new();
        r.started = Some(100.0);
        r.status = RunStatus::Running;
        r.set_intro_summary("offline mock model".into());
        r.push_intro("Starting", "/tmp/relay-run/demo.py · offline mock model");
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
        app.global_env.clear(); // the user's own settings must not change what is shown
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
                        child_row(ui, 0, line, false, 0.0);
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
        app.global_env.clear();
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
            app.run.split = split;
            render(&mut app, 1100.0, 640.0);
        }
        app.run = RunState::new();
        render(&mut app, 1440.0, 920.0); // no run yet
    }
}
