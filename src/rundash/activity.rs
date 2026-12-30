//! The Activity view of the Run viewer: every pass and step of a run in a list, and everything known about the
//! selected one beside it. Draws from `RunReport` only; a live run adds what is still arriving (`Live`).

use crate::theme::Weighted;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Weak};

use egui::{pos2, vec2, Align2, Color32, Key as Press, Modifiers, Painter, Rect, RichText, ScrollArea, Sense, Stroke, Ui, UiBuilder};

use super::palette::Palette;
use super::report::{dur, offset, one_line, pct, PassResult, RunReport, Status};
use super::steps::{Step, StepKind};
use super::view::{style_ui, Action};
use crate::history;
use crate::runlog::{chevron, fit, tokens};
use crate::theme::{cr, measure, text, W};

const ROW_H: f32 = 30.0;
/// The list and the detail sit side by side from this width; narrower, the detail goes below the list.
const SIDE_BY_SIDE: f32 = 900.0;
/// A longer text is cut until "Show all": laying out megabytes every frame would stall the window.
const BLOCK_CHARS: usize = 20_000;
const BLOCK_LINES: usize = 200;

/// What the run in front knows that a finished report does not.
pub struct Live<'a> {
    /// Seconds since the run started, while it goes.
    pub elapsed: Option<f64>,
    /// The reply each node is receiving.
    pub streaming: &'a HashMap<String, String>,
    pub retry_ok: bool,
    pub alert: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Filter {
    #[default]
    All,
    Model,
    Tools,
    Errors,
}

impl Filter {
    fn keeps(self, s: &Step) -> bool {
        match self {
            Filter::All => true,
            Filter::Model => s.kind == StepKind::Model,
            Filter::Tools => s.kind == StepKind::Tool,
            Filter::Errors => s.failed,
        }
    }
}

/// A row of the list. A step is named by its pass and its place in it, which stays put while a live run grows.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Key {
    /// What Graphelier noted before the run began.
    Intro,
    Pass(usize),
    Step(Option<usize>, usize),
    /// How the run ended.
    Outcome,
}

/// How to bring the selected row into view.
#[derive(Clone, Copy, PartialEq)]
enum Reveal {
    /// Jumped to from elsewhere: in the middle.
    Centre,
    /// Moved to it: scroll only as far as needed.
    Nearest,
}

#[derive(Default)]
pub struct ActivityState {
    pub open: bool,
    pub filter: Filter,
    pub selected: Option<Key>,
    /// Passes the user opened or closed.
    folds: HashMap<usize, bool>,
    /// Texts the user asked to see whole.
    full: HashSet<(Key, usize)>,
    /// Bring the selected row into view on the next frame.
    reveal: Option<Reveal>,
    /// Steps, names and texts must contain this (any case).
    pub query: String,
    /// The search field had the keyboard on the last frame: Esc leaves it and keeps the view.
    pub search_focused: bool,
    /// The steps matching `query`, for the report they were looked up in.
    found: Option<(Weak<RunReport>, String, HashSet<usize>)>,
    /// A live run is followed (the newest step stays selected and in view) until the user looks elsewhere.
    pub paused: bool,
    /// How many steps there were when following stopped.
    seen: usize,
    /// Where the list was scrolled to on the last frame.
    offset: f32,
}

impl ActivityState {
    /// Another run: nothing chosen carries over.
    pub fn forget(&mut self) {
        self.selected = None;
        self.folds.clear();
        self.full.clear();
        self.query.clear();
        self.found = None;
        self.paused = false;
        self.offset = 0.0;
    }

    /// The user looks at something else than the newest step.
    fn pause(&mut self, rep: &RunReport) {
        if !self.paused {
            self.paused = true;
            self.seen = rep.steps.len();
        }
    }

    fn narrowed(&self) -> bool {
        self.filter != Filter::All || !self.query.is_empty()
    }

    fn keeps(&self, i: usize, s: &Step) -> bool {
        self.filter.keeps(s) && (self.query.is_empty() || self.found.as_ref().is_some_and(|f| f.2.contains(&i)))
    }

    /// Search the report again when it or the query changed: texts can be large, so not on every frame.
    fn search(&mut self, rep: &Arc<RunReport>) {
        if self.query.is_empty() {
            self.found = None;
            return;
        }
        if self.found.as_ref().is_some_and(|f| f.1 == self.query && std::ptr::eq(f.0.as_ptr(), Arc::as_ptr(rep))) {
            return;
        }
        let q = self.query.to_lowercase();
        let has = |t: &str| t.to_lowercase().contains(&q);
        let hits = rep.steps.iter().enumerate().filter(|(_, s)| has(&s.title) || has(&s.node) || s.blocks.iter().any(|b| has(&b.1))).map(|(i, _)| i).collect();
        self.found = Some((Arc::downgrade(rep), self.query.clone(), hits));
    }

    /// A pass the search finds by its own name or state update.
    fn pass_found(&self, rep: &RunReport, i: usize) -> bool {
        let q = self.query.to_lowercase();
        let ps = &rep.passes[i];
        !q.is_empty() && self.filter == Filter::All && (ps.agent.to_lowercase().contains(&q) || ps.update.as_ref().is_some_and(|u| u.to_lowercase().contains(&q)))
    }

    /// Open the view, at `pass` when given.
    pub fn show(&mut self, rep: &RunReport, pass: Option<usize>) {
        self.open = true;
        self.filter = Filter::All;
        self.query.clear();
        // A pass that was asked for stays chosen; otherwise a live run is followed.
        self.paused = false;
        if let Some(p) = pass.filter(|p| *p < rep.passes.len()) {
            self.selected = Some(Key::Pass(p));
            self.folds.insert(p, true);
            self.reveal = Some(Reveal::Centre);
            self.pause(rep);
        } else if self.selected.is_none() {
            self.selected = Some(default_selection(rep));
            self.reveal = Some(Reveal::Centre);
        }
    }

    fn is_open(&self, rep: &RunReport, i: usize) -> bool {
        self.folds.get(&i).copied().unwrap_or(rep.passes.len() == 1 || matches!(rep.passes[i].result, PassResult::Running | PassResult::Waiting | PassResult::Failed))
    }
}

/// The first thing that went wrong, else where the run is now.
fn default_selection(rep: &RunReport) -> Key {
    let keys = step_keys(&rep.steps);
    if rep.status == Status::Failed {
        if let Some(i) = rep.steps.iter().position(|s| s.failed && s.kind == StepKind::Error) {
            return keys[i];
        }
        if let Some(p) = rep.passes.iter().rposition(|p| p.result == PassResult::Failed) {
            return Key::Pass(p);
        }
    }
    if rep.live {
        if let Some(p) = rep.passes.len().checked_sub(1) {
            return Key::Pass(p);
        }
    }
    Key::Outcome
}

fn step_keys(steps: &[Step]) -> Vec<Key> {
    let mut seen: HashMap<Option<usize>, usize> = HashMap::new();
    steps
        .iter()
        .map(|s| {
            let n = seen.entry(s.pass).or_insert(0);
            *n += 1;
            Key::Step(s.pass, *n - 1)
        })
        .collect()
}

#[derive(Clone, Copy)]
struct Row {
    key: Key,
    /// Index into `rep.steps` for a step row.
    step: Option<usize>,
}

/// The rows to show, in the order things happened.
fn rows(rep: &RunReport, st: &ActivityState) -> Vec<Row> {
    let keys = step_keys(&rep.steps);
    let all = !st.narrowed();
    let mut by_pass: Vec<Vec<usize>> = vec![vec![]; rep.passes.len()];
    let mut outside = vec![];
    for (i, s) in rep.steps.iter().enumerate().filter(|(i, s)| st.keeps(*i, s)) {
        match s.pass.filter(|p| *p < by_pass.len()) {
            Some(p) => by_pass[p].push(i),
            None => outside.push(i),
        }
    }
    let mut out = vec![];
    if all && !rep.intro.is_empty() {
        out.push(Row { key: Key::Intro, step: None });
    }
    let mut outside = outside.into_iter().peekable();
    for (p, pass) in rep.passes.iter().enumerate() {
        while let Some(i) = outside.next_if(|&i| rep.steps[i].start < pass.start) {
            out.push(Row { key: keys[i], step: Some(i) });
        }
        if !all && by_pass[p].is_empty() && !st.pass_found(rep, p) && !(st.filter == Filter::Errors && st.query.is_empty() && pass.result == PassResult::Failed) {
            continue;
        }
        out.push(Row { key: Key::Pass(p), step: None });
        if !all || st.is_open(rep, p) {
            out.extend(by_pass[p].iter().map(|&i| Row { key: keys[i], step: Some(i) }));
        }
    }
    out.extend(outside.map(|i| Row { key: keys[i], step: Some(i) }));
    if all {
        out.push(Row { key: Key::Outcome, step: None });
    }
    out
}

fn result_color(pal: &Palette, r: PassResult) -> Color32 {
    match r {
        PassResult::Done => pal.ok,
        PassResult::Failed => pal.bad,
        PassResult::Waiting | PassResult::Stopped => pal.warn,
        PassResult::Running => pal.accent,
    }
}

fn outcome_color(pal: &Palette, s: Status) -> Color32 {
    match s {
        Status::Completed => pal.ok,
        Status::Failed => pal.bad,
        Status::Waiting | Status::Stopped => pal.warn,
        Status::Running => pal.accent,
        Status::Unknown => pal.muted,
    }
}

/// The row of the newest step there is, among those shown.
fn newest(rep: &RunReport, st: &ActivityState) -> Option<Key> {
    let keys = step_keys(&rep.steps);
    let step = rep.steps.iter().enumerate().filter(|(i, s)| st.keeps(*i, s)).max_by(|a, b| a.1.start.total_cmp(&b.1.start));
    match (step, rep.passes.len().checked_sub(1)) {
        // A pass that began after the newest step has none of its own yet.
        (Some((_, s)), Some(last)) if !st.narrowed() && rep.passes[last].start > s.start => Some(Key::Pass(last)),
        (Some((i, _)), _) => Some(keys[i]),
        (None, last) => last.filter(|_| !st.narrowed()).map(Key::Pass),
    }
}

/// Keep the newest step of a live run selected and in view.
fn follow(rep: &RunReport, st: &mut ActivityState) {
    let Some(mut key) = newest(rep, st) else { return };
    // Its pass may have just closed: show the pass instead of a row that is not there.
    if let Key::Step(Some(p), _) = key {
        if !st.narrowed() && p < rep.passes.len() && !st.is_open(rep, p) {
            key = Key::Pass(p);
        }
    }
    if st.selected != Some(key) {
        st.selected = Some(key);
        st.reveal = Some(Reveal::Nearest);
    }
}

/// The next failed step after the selection, wrapping round, with its pass opened.
fn next_error(rep: &RunReport, st: &mut ActivityState) {
    let folds = st.folds.clone();
    st.folds = (0..rep.passes.len()).map(|i| (i, true)).collect();
    let all = rows(rep, st);
    st.folds = folds;
    let from = all.iter().position(|r| Some(r.key) == st.selected).map_or(0, |i| i + 1);
    let bad = |r: &Row| match (r.step, r.key) {
        (Some(i), _) => rep.steps[i].failed,
        // A failed pass with no failed step of its own.
        (None, Key::Pass(p)) => rep.passes[p].result == PassResult::Failed && !rep.steps.iter().any(|s| s.pass == Some(p) && s.failed),
        _ => false,
    };
    let Some(row) = all.iter().cycle().skip(from).take(all.len()).find(|r| bad(r)) else { return };
    if let Key::Step(Some(p), _) = row.key {
        st.folds.insert(p, true);
    }
    st.selected = Some(row.key);
    st.reveal = Some(Reveal::Nearest);
    st.pause(rep);
}

/// Up / Down move, Right / Left open and close, E goes to the next error.
fn keys(ui: &mut Ui, rep: &RunReport, st: &mut ActivityState) {
    if ui.ctx().egui_wants_keyboard_input() || egui::Popup::is_any_open(ui.ctx()) {
        return;
    }
    let pressed = |k: Press| ui.input_mut(|i| i.consume_key(Modifiers::NONE, k));
    let (up, down, left, right, e) = (pressed(Press::ArrowUp), pressed(Press::ArrowDown), pressed(Press::ArrowLeft), pressed(Press::ArrowRight), pressed(Press::E));
    if e {
        next_error(rep, st);
        return;
    }
    if !(up || down || left || right) {
        return;
    }
    let rows = rows(rep, st);
    if rows.is_empty() {
        return;
    }
    let at = rows.iter().position(|r| Some(r.key) == st.selected);
    let to = match at {
        None => Some(0),
        Some(i) if up => Some(i.saturating_sub(1)),
        Some(i) if down => Some((i + 1).min(rows.len() - 1)),
        Some(i) => match rows[i].key {
            Key::Pass(p) if right && !st.narrowed() && !st.is_open(rep, p) => {
                st.folds.insert(p, true);
                None
            }
            Key::Pass(p) if right => rows.get(i + 1).filter(|n| matches!(n.key, Key::Step(q, _) if q == Some(p))).map(|_| i + 1),
            Key::Pass(p) => {
                st.folds.insert(p, false);
                None
            }
            Key::Step(Some(p), _) if left => rows.iter().position(|r| r.key == Key::Pass(p)),
            _ => None,
        },
    };
    if let Some(to) = to {
        st.selected = Some(rows[to].key);
        st.reveal = Some(Reveal::Nearest);
    }
    st.pause(rep);
}

/// Seconds a step took so far.
fn step_secs(s: &Step, live: Option<&Live>) -> Option<f64> {
    if s.running {
        return live.and_then(|l| l.elapsed).map(|e| (e - s.start).max(0.0));
    }
    s.secs
}

/// `850ms`, `3.2s`, `2m 43s`.
fn short(secs: f64) -> String {
    if secs < 1.0 {
        format!("{}ms", (secs * 1000.0).round() as u64)
    } else if secs < 60.0 {
        format!("{secs:.1}s")
    } else {
        dur(secs)
    }
}

/// A small button painted at `left`; returns it and its right edge.
#[allow(clippy::too_many_arguments)]
fn pill(ui: &mut Ui, p: &Painter, pal: &Palette, id: &str, left: f32, cy: f32, label: &str, on: bool) -> (bool, f32) {
    let w = measure(p, label, 12.0, false) + 22.0;
    let r = Rect::from_min_size(pos2(left, cy - 13.0), vec2(w, 26.0));
    let resp = ui.interact(r, ui.scope_id().with(("act_pill", id)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    crate::app::describe(&resp, egui::Role::Button, label, Some(on));
    let lit = on || resp.hovered();
    p.rect_filled(r, cr(13.0), if lit { pal.accent_soft } else { pal.card });
    p.rect_stroke(r, cr(13.0), Stroke::new(1.0, if on { pal.accent } else { pal.border }), egui::StrokeKind::Inside);
    text(p, r.center(), Align2::CENTER_CENTER, label, 12.0, W::Medium, false, if lit { pal.accent } else { pal.muted });
    (resp.clicked(), r.right())
}

/// Draw the view into `ui` (the whole body of the page). Returns what the user asked for.
pub fn page(ui: &mut Ui, pal: &Palette, rep: &Arc<RunReport>, st: &mut ActivityState, live: Option<&Live>) -> Option<Action> {
    let following = live.is_some() && rep.live;
    st.search(rep);
    keys(ui, rep, st);
    if following && !st.paused {
        follow(rep, st);
    }
    let area = ui.max_rect().shrink2(vec2(20.0, 0.0));
    let p = ui.painter().clone();
    let mut action = None;

    // Where you are and how the run stands.
    let cy = area.top() + 26.0;
    let (back, right) = pill(ui, &p, pal, "back", area.left(), cy, "← Overview", false);
    if back {
        action = Some(Action::Overview);
    }
    let title = text(&p, pos2(right + 14.0, cy), Align2::LEFT_CENTER, "Activity", 17.0, W::Semi, false, pal.text);
    let state = text(&p, pos2(title.right() + 14.0, cy), Align2::LEFT_CENTER, rep.status.name(), 12.5, W::Semi, false, outcome_color(pal, rep.status));
    let mut facts = vec![];
    let elapsed = live.and_then(|l| l.elapsed).or(rep.seconds);
    if let Some(s) = elapsed {
        facts.push(dur(s));
    }
    facts.push(format!("{} passes", rep.passes.len()));
    if let Some(n) = rep.model_calls {
        facts.push(format!("{n} model"));
    }
    if let Some(n) = rep.tool_calls {
        facts.push(format!("{n} tool"));
    }
    if let Some(t) = rep.tokens {
        facts.push(format!("{} tokens", tokens(t.input + t.output)));
    }
    if let Some(c) = rep.cache_pct() {
        facts.push(format!("{c:.0}% cached"));
    }
    let mut end = area.right();
    if following {
        let (clicked, _) = pill(ui, &p, pal, "follow", end - 72.0, cy, "Follow", !st.paused);
        if clicked {
            if st.paused {
                st.paused = false;
            } else {
                st.pause(rep);
            }
        }
        end -= 84.0;
    }
    let x = state.right() + 14.0;
    text(&p, pos2(x, cy), Align2::LEFT_CENTER, &fit(&p, &facts.join("  ·  "), 12.0, false, end - x), 12.0, W::Regular, false, pal.muted);

    // Filters.
    let cy = area.top() + 62.0;
    let mut x = area.left();
    for (f, name) in [(Filter::All, "All"), (Filter::Model, "Model"), (Filter::Tools, "Tools"), (Filter::Errors, "Errors")] {
        let (clicked, right) = pill(ui, &p, pal, name, x, cy, name, st.filter == f);
        if clicked {
            st.filter = f;
        }
        x = right + 6.0;
    }
    let (expand, right) = pill(ui, &p, pal, "expand", x + 14.0, cy, "Expand all", false);
    let (collapse, right) = pill(ui, &p, pal, "collapse", right + 6.0, cy, "Collapse all", false);
    if expand || collapse {
        st.folds = (0..rep.passes.len()).map(|i| (i, expand)).collect();
    }
    let export_w = measure(&p, "Export", 12.0, false) + 22.0;
    let (export, _) = pill(ui, &p, pal, "export", area.right() - export_w, cy, "Export", false);
    if export {
        action = Some(Action::Export);
    }
    let width = (area.right() - export_w - 8.0 - (right + 14.0)).min(260.0);
    if width > 80.0 {
        let r = Rect::from_min_size(pos2(area.right() - export_w - 8.0 - width, cy - 13.0), vec2(width, 26.0));
        let mut c = ui.new_child(UiBuilder::new().max_rect(r));
        style_ui(&mut c, pal);
        let field = c.add_sized(r.size(), egui::TextEdit::singleline(&mut st.query).id(egui::Id::unique("act_search")).hint_text("Search  ( / )").font(egui::FontId::proportional(12.5)));
        st.search_focused = field.has_focus();
        if field.changed() {
            st.search(rep);
            // Show the first match.
            st.selected = rows(rep, st).first().map(|r| r.key);
            st.reveal = Some(Reveal::Nearest);
            st.pause(rep);
        } else if !field.has_focus() && !ui.ctx().egui_wants_keyboard_input() && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Text(t) if t == "/"))) {
            field.request_focus();
        }
    }
    let mut top = area.top() + 84.0;
    let mut notes = vec![];
    if let Some(a) = live.and_then(|l| l.alert.clone()) {
        notes.push(a);
    }
    if rep.dropped {
        notes.push("This run is very long: its oldest steps were dropped from the view.".to_string());
    }
    for note in notes {
        let r = Rect::from_min_size(pos2(area.left(), top), vec2(area.width(), 28.0));
        p.rect_filled(r, cr(8.0), pal.warn_bg);
        text(&p, pos2(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER, &fit(&p, &note, 12.0, false, r.width() - 24.0), 12.0, W::Medium, false, pal.warn);
        top = r.bottom() + 6.0;
    }

    let body = Rect::from_min_max(pos2(area.left(), top), pos2(area.right(), area.bottom() - 14.0));
    let (list, detail) = if body.width() >= SIDE_BY_SIDE {
        let w = (body.width() * 0.46).floor();
        (Rect::from_min_size(body.min, vec2(w, body.height())), Rect::from_min_max(pos2(body.left() + w + 12.0, body.top()), body.max))
    } else {
        let h = (body.height() * 0.5).floor();
        (Rect::from_min_size(body.min, vec2(body.width(), h)), Rect::from_min_max(pos2(body.left(), body.top() + h + 10.0), body.max))
    };
    for r in [list, detail] {
        p.rect_filled(r, cr(12.0), pal.card);
        p.rect_stroke(r, cr(12.0), Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
    }
    list_pane(ui, pal, list.shrink(1.0), rep, st, live);
    // Away from the newest step: a way back, and how much happened since.
    if following && st.paused {
        let new = rep.steps.len().saturating_sub(st.seen);
        let label = if new > 0 { format!("Jump to latest ({new} new)") } else { "Jump to latest".to_string() };
        let w = measure(&p, &label, 12.0, false) + 22.0;
        let top = ui.painter().clone();
        if pill(ui, &top, pal, "latest", list.center().x - w / 2.0, list.bottom() - 24.0, &label, true).0 {
            st.paused = false;
        }
    }
    action.or(detail_pane(ui, pal, detail.shrink(1.0), rep, st, live))
}

fn list_pane(ui: &mut Ui, pal: &Palette, r: Rect, rep: &RunReport, st: &mut ActivityState, live: Option<&Live>) {
    let rows = rows(rep, st);
    let mut child = ui.new_child(UiBuilder::new().max_rect(r));
    child.set_clip_rect(r.intersect(ui.clip_rect()));
    style_ui(&mut child, pal);
    child.spacing_mut().item_spacing.y = 0.0;
    if rows.is_empty() {
        let why = if st.query.is_empty() { "Nothing matches the filter" } else { "Nothing matches the search" };
        text(child.painter(), r.center(), Align2::CENTER_CENTER, why, 13.0, W::Regular, false, pal.muted);
        return;
    }
    let mut counts = vec![0usize; rep.passes.len()];
    for s in &rep.steps {
        if let Some(c) = s.pass.and_then(|p| counts.get_mut(p)) {
            *c += 1;
        }
    }
    let mut area = ScrollArea::vertical().id_salt("act_list").auto_shrink([false, false]);
    let reveal = st.reveal.take();
    if let Some((how, i)) = reveal.zip(rows.iter().position(|row| Some(row.key) == st.selected)) {
        let top = i as f32 * ROW_H;
        let to = match how {
            Reveal::Centre => Some(top - r.height() / 2.0),
            Reveal::Nearest if top < st.offset => Some(top),
            Reveal::Nearest if top + ROW_H > st.offset + r.height() => Some(top + ROW_H - r.height()),
            Reveal::Nearest => None,
        };
        if let Some(to) = to {
            area = area.vertical_scroll_offset(to.max(0.0));
        }
    }
    // Only the rows in view are drawn, so a long run stays fast.
    let out = area.show_rows(&mut child, ROW_H, rows.len(), |ui, range| {
        for row in &rows[range] {
            list_row(ui, pal, rep, st, live, *row, &counts);
        }
    });
    // Scrolling up, by wheel or by the bar, stops following.
    let over = child.rect_contains_pointer(r);
    let up = child.input(|i| i.smooth_scroll_delta().y > 0.0 || (i.pointer.any_down() && out.state.clamped_offset().y < st.offset - 1.0));
    if live.is_some() && rep.live && over && up && reveal.is_none() {
        st.pause(rep);
    }
    st.offset = out.state.clamped_offset().y;
}

#[allow(clippy::too_many_arguments)]
fn list_row(ui: &mut Ui, pal: &Palette, rep: &RunReport, st: &mut ActivityState, live: Option<&Live>, row: Row, counts: &[usize]) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    let selected = st.selected == Some(row.key);
    if selected || resp.hovered() {
        p.rect_filled(rect, 0.0, if selected { pal.accent_soft } else { pal.inset });
    }
    p.hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, pal.border.gamma_multiply(0.6)));
    let cy = rect.center().y;
    let right = rect.right() - 12.0;
    let spoken;
    match row.key {
        Key::Intro => {
            spoken = "Run started".to_string();
            text(p, pos2(rect.left() + 28.0, cy), Align2::LEFT_CENTER, &spoken, 13.0, W::Medium, false, pal.muted);
        }
        Key::Outcome => {
            let when = rep.seconds.map(|s| format!(" after {}", dur(s))).unwrap_or_default();
            let at = rep.passes.iter().rev().find(|p| p.result == PassResult::Failed).map(|p| format!(" at {}", p.agent)).unwrap_or_default();
            let label = match rep.status {
                Status::Completed => format!("Finished{when}"),
                Status::Failed => format!("Failed{when}{at}"),
                Status::Stopped => format!("Stopped{when}"),
                Status::Running => "Running…".to_string(),
                Status::Waiting => "Waiting for you".to_string(),
                Status::Unknown => "No outcome reported".to_string(),
            };
            text(p, pos2(rect.left() + 28.0, cy), Align2::LEFT_CENTER, &label, 13.0, W::Semi, false, outcome_color(pal, rep.status));
            spoken = label;
        }
        Key::Pass(i) => {
            let ps = &rep.passes[i];
            spoken = format!("{}, {}", ps.agent, ps.result.name());
            let open = st.narrowed() || st.is_open(rep, i);
            chevron(p, pos2(rect.left() + 14.0, cy), open, pal.muted);
            let time = if ps.result == PassResult::Running { live.and_then(|l| l.elapsed).map_or(ps.secs, |e| (e - ps.start - ps.waited).max(0.0)) } else { ps.secs };
            let t = text(p, pos2(right, cy), Align2::RIGHT_CENTER, &dur(time), 12.0, W::Medium, false, pal.text);
            let mut note = vec![];
            if ps.iteration > 1 {
                note.push(format!("run {}", ps.iteration));
            }
            if counts[i] > 0 {
                note.push(format!("{} step{}", counts[i], if counts[i] == 1 { "" } else { "s" }));
            }
            let name = fit(p, &ps.agent, 13.0, false, (t.left() - rect.left() - 180.0).max(80.0));
            let name = text(p, pos2(rect.left() + 28.0, cy), Align2::LEFT_CENTER, &name, 13.0, W::Semi, false, pal.text);
            let result = text(p, pos2(name.right() + 10.0, cy), Align2::LEFT_CENTER, ps.result.name(), 11.5, W::Medium, false, result_color(pal, ps.result));
            let x = result.right() + 10.0;
            text(p, pos2(x, cy), Align2::LEFT_CENTER, &fit(p, &note.join(" · "), 11.5, false, t.left() - x - 8.0), 11.5, W::Regular, false, pal.muted);
            if resp.clicked() {
                // The first click selects (and opens); a click on the selected pass folds it.
                let on_chevron = resp.interact_pointer_pos().is_some_and(|q| q.x < rect.left() + 26.0);
                st.folds.insert(i, if selected || on_chevron { !open } else { true });
            }
        }
        Key::Step(..) => {
            let Some(s) = row.step.map(|i| &rep.steps[i]) else { return };
            let left = rect.left() + 28.0 + f32::from(s.depth.min(4)) * 18.0;
            text(p, pos2(left, cy), Align2::LEFT_CENTER, &offset(s.start), 11.0, W::Regular, true, pal.muted);
            let color = if s.failed {
                pal.bad
            } else if s.running {
                pal.accent
            } else if s.kind == StepKind::Waiting {
                pal.warn
            } else {
                pal.muted
            };
            text(p, pos2(left + 48.0, cy), Align2::LEFT_CENTER, s.kind.tag(), 11.0, W::Medium, false, color);
            let secs = step_secs(s, live);
            let label = match secs {
                Some(v) if s.running => format!("running {}", short(v)),
                Some(v) => short(v),
                None if s.running => "running".to_string(),
                None => String::new(),
            };
            let mut end = right;
            if !label.is_empty() {
                let t = text(p, pos2(right, cy - 2.0), Align2::RIGHT_CENTER, &label, 11.5, W::Regular, false, if s.running { pal.accent } else { pal.muted });
                end = t.left() - 10.0;
                // How much of its pass this step took.
                if let (Some(v), Some(total)) = (secs, s.pass.and_then(|i| rep.passes.get(i)).map(|p| p.secs)) {
                    if total > 0.0 {
                        let w = (40.0 * (v / total).clamp(0.0, 1.0) as f32).max(2.0);
                        p.rect_filled(Rect::from_min_size(pos2(right - w, cy + 8.0), vec2(w, 2.0)), 0.0, pal.bars);
                    }
                }
            }
            let title = row_title(s);
            spoken = format!("{}: {title}", s.kind.tag());
            let x = left + 88.0;
            text(p, pos2(x, cy), Align2::LEFT_CENTER, &fit(p, &title, 12.5, false, end - x), 12.5, W::Regular, false, if s.failed { pal.bad } else { pal.text });
        }
    }
    crate::app::describe(&resp, egui::Role::Button, &spoken, Some(selected));
    if resp.clicked() {
        st.selected = Some(row.key);
        st.pause(rep);
    }
}

/// What the detail pane shows for the selection.
struct Detail<'a> {
    title: String,
    sub: String,
    figures: Vec<(&'a str, String)>,
    blocks: Vec<(String, String)>,
}

fn clock(rep: &RunReport, t: f64) -> String {
    let mut s = format!("at {}", offset(t));
    if let Some(u) = rep.started_unix {
        let (_, _, _, h, m, sec) = history::civil(u + t as u64);
        s.push_str(&format!(" · {h:02}:{m:02}:{sec:02} UTC"));
    }
    s
}

fn pass_detail(rep: &RunReport, i: usize) -> Detail<'_> {
    let ps = &rep.passes[i];
    let mine: Vec<&Step> = rep.steps.iter().filter(|s| s.pass == Some(i)).collect();
    let time = |k: StepKind| mine.iter().filter(|s| s.kind == k).filter_map(|s| s.secs).sum::<f64>();
    let mut figures = vec![("Took", dur(ps.secs))];
    if ps.waited >= 0.5 {
        figures.push(("Waited for a reply", dur(ps.waited)));
    }
    if !mine.is_empty() {
        figures.push(("Model time", short(time(StepKind::Model))));
        figures.push(("Tool time", short(time(StepKind::Tool))));
        figures.push(("Model calls", mine.iter().filter(|s| s.kind == StepKind::Model).count().to_string()));
    }
    if let Some(n) = ps.tools {
        figures.push(("Tool calls", n.to_string()));
    }
    if let Some(n) = ps.input {
        figures.push(("Input tokens", tokens(n)));
    }
    if let Some(n) = pct(ps.cached, ps.input) {
        figures.push(("Cached", format!("{n}%")));
    }
    if let Some(n) = ps.output {
        figures.push(("Output tokens", tokens(n)));
    }
    if ps.iteration > 1 {
        figures.push(("Run of this node", ps.iteration.to_string()));
    }
    let mut blocks: Vec<(String, String)> = vec![];
    if let Some(prev) = i.checked_sub(1).and_then(|j| rep.passes.get(j)) {
        blocks.push(("Ran after".into(), prev.agent.clone()));
    }
    let failed: Vec<String> = mine.iter().filter(|s| s.failed).map(|s| format!("{}  {}", offset(s.start), s.title)).collect();
    if !failed.is_empty() {
        blocks.push(("Failed steps".into(), failed.join("\n")));
    }
    if let Some(u) = &ps.update {
        blocks.push(("State update".into(), u.clone()));
    }
    for label in ["System prompt", "User prompt"] {
        if let Some((_, t)) = mine.iter().flat_map(|s| &s.blocks).find(|(l, _)| l == label) {
            blocks.push((label.into(), t.clone()));
        }
    }
    if mine.is_empty() && rep.steps.is_empty() && rep.source != "local" {
        blocks.push(("Steps".into(), "This source does not provide step details.".into()));
    }
    Detail { title: ps.agent.clone(), sub: format!("Pass {} · {} · {}", ps.n, ps.result.name(), clock(rep, ps.start)), figures, blocks }
}

fn detail_of<'a>(rep: &'a RunReport, key: Key, live: Option<&Live>) -> Option<Detail<'a>> {
    match key {
        Key::Pass(i) => (i < rep.passes.len()).then(|| pass_detail(rep, i)),
        Key::Intro => Some(Detail { title: "Run started".into(), sub: rep.workflow.clone(), figures: vec![], blocks: rep.intro.clone() }),
        Key::Outcome => {
            let mut figures = vec![("Status", rep.status.name().to_string())];
            if let Some(s) = rep.seconds {
                figures.push(("Took", dur(s)));
            }
            if let Some(t) = rep.tokens {
                figures.push(("Input tokens", tokens(t.input)));
                figures.push(("Output tokens", tokens(t.output)));
            }
            let blocks = match (&rep.final_state, &rep.final_note) {
                (Some((readable, _)), _) => vec![("Final state".to_string(), readable.clone())],
                (None, Some(n)) => vec![("Result".to_string(), n.clone())],
                _ => vec![],
            };
            Some(Detail { title: rep.headline.clone(), sub: rep.detail.clone(), figures, blocks })
        }
        Key::Step(..) => {
            let i = step_keys(&rep.steps).iter().position(|k| *k == key)?;
            let s = &rep.steps[i];
            let agent = s.pass.and_then(|p| rep.passes.get(p)).map_or("Run", |p| p.agent.as_str());
            let mut figures: Vec<(&str, String)> = s.figures.iter().map(|(n, v)| (n.as_ref(), v.clone())).collect();
            if s.running {
                figures.push(("Running for", step_secs(s, live).map_or("–".to_string(), short)));
            }
            // How this call compares with the node's others.
            if s.kind == StepKind::Model && !s.running {
                let same: Vec<f64> = rep.steps.iter().filter(|o| o.kind == StepKind::Model && o.node == s.node).filter_map(|o| o.secs).collect();
                if same.len() > 1 {
                    figures.push(("Node average", short(same.iter().sum::<f64>() / same.len() as f64)));
                }
            }
            let mut blocks: Vec<(String, String)> = s.blocks.iter().map(|(l, t)| (l.to_string(), t.clone())).collect();
            if s.running && s.kind == StepKind::Model {
                if let Some(t) = live.and_then(|l| l.streaming.get(&s.node)).filter(|t| !t.is_empty()) {
                    blocks.insert(0, ("Reply so far".into(), t.clone()));
                }
            }
            // Prompts are recorded for the first model call of a pass only.
            if s.kind == StepKind::Model && !blocks.iter().any(|(l, _)| l.ends_with("prompt")) && rep.steps.iter().any(|o| o.pass == s.pass && o.blocks.iter().any(|(l, _)| l == "System prompt" || l == "User prompt")) {
                blocks.push(("Prompts".into(), "Same prompts as the first model call of this pass.".into()));
            }
            Some(Detail { title: s.title.clone(), sub: format!("{agent} · {} · {}", s.kind.tag(), clock(rep, s.start)), figures, blocks })
        }
    }
}

/// The whole run as a Markdown document: every pass and step with everything recorded about it, whatever is
/// folded, filtered or searched for on screen. It is built from the report, so it went through the scrubber.
pub fn markdown(rep: &RunReport) -> String {
    let every = ActivityState { folds: (0..rep.passes.len()).map(|i| (i, true)).collect(), ..Default::default() };
    let mut out = format!("# {}: {}\n\n", if rep.workflow.is_empty() { "Run" } else { &rep.workflow }, rep.status.name());
    let mut facts = vec![format!("{} passes", rep.passes.len())];
    if let Some(s) = rep.seconds {
        facts.insert(0, dur(s));
    }
    if let Some(t) = rep.tokens {
        facts.push(format!("{} input tokens", tokens(t.input)));
        facts.push(format!("{} output tokens", tokens(t.output)));
    }
    out.push_str(&facts.join(" · "));
    out.push('\n');
    if rep.dropped {
        out.push_str("\nThe oldest steps of this run were dropped and are not here.\n");
    }
    for row in rows(rep, &every) {
        let Some(mut d) = detail_of(rep, row.key, None) else { continue };
        let level = if row.step.is_some() { "###" } else { "##" };
        // A pass's prompts are those of its first model call, which follows.
        if matches!(row.key, Key::Pass(_)) {
            d.blocks.retain(|(l, _)| l == "State update");
        }
        d.blocks.retain(|(l, t)| l != "Prompts" && !t.trim().is_empty());
        out.push_str(&format!("\n{level} {}\n\n{}\n", one_line(&d.title, 200), d.sub));
        if !d.figures.is_empty() {
            out.push('\n');
            for (name, value) in &d.figures {
                out.push_str(&format!("- {name}: {value}\n"));
            }
        }
        for (label, content) in &d.blocks {
            // A fence longer than any run of backticks in the text.
            let ticks = content.split(|c| c != '`').map(str::len).max().unwrap_or(0).max(2) + 1;
            let fence = "`".repeat(ticks);
            out.push_str(&format!("\n**{label}**\n\n{fence}\n{}\n{fence}\n", content.trim_end()));
        }
    }
    out
}

fn detail_pane(ui: &mut Ui, pal: &Palette, r: Rect, rep: &RunReport, st: &mut ActivityState, live: Option<&Live>) -> Option<Action> {
    let key = st.selected.unwrap_or(Key::Outcome);
    let mut child = ui.new_child(UiBuilder::new().max_rect(r.shrink2(vec2(14.0, 8.0))));
    child.set_clip_rect(r.intersect(ui.clip_rect()));
    style_ui(&mut child, pal);
    let Some(d) = detail_of(rep, key, live) else {
        text(child.painter(), r.center(), Align2::CENTER_CENTER, "Pick a row to see its details", 13.0, W::Regular, false, pal.muted);
        return None;
    };
    let mut action = None;
    ScrollArea::vertical().id_salt(("act_detail", key)).auto_shrink([false, false]).show(&mut child, |ui| {
        ui.add(egui::Label::new(RichText::new(&d.title).size(15.0).strong().semi(ui).color(pal.text)).wrap());
        ui.add(egui::Label::new(RichText::new(&d.sub).size(12.0).color(pal.muted)).wrap());
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(22.0, 8.0);
            for (name, value) in &d.figures {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(RichText::new(*name).size(11.0).color(pal.muted));
                    ui.label(RichText::new(value).size(13.0).strong().semi(ui).color(pal.text));
                });
            }
        });
        ui.horizontal(|ui| match key {
            Key::Pass(i) => {
                let ps = &rep.passes[i];
                if let Some(group) = ps.group.filter(|_| ps.checkpoint && live.is_some_and(|l| l.retry_ok) && matches!(ps.result, PassResult::Done | PassResult::Failed)) {
                    if ui.button("Retry from here").on_hover_text("Run again from the state saved just before this node. Edits to the workflow count; steps before it are not repeated.").clicked() {
                        action = Some(Action::Retry(group));
                    }
                }
            }
            Key::Outcome => {
                if let Some((_, json)) = &rep.final_state {
                    if ui.button("Copy JSON").clicked() {
                        ui.ctx().copy_text(json.clone());
                    }
                }
            }
            Key::Step(..) if live.is_some() && rep.status == Status::Waiting && ui.button("Answer in Run tab").clicked() => {
                action = Some(Action::RunTab);
            }
            _ => {}
        });
        for (n, (label, content)) in d.blocks.iter().enumerate() {
            block(ui, pal, (key, n), label, content, st);
        }
        ui.add_space(8.0);
    });
    action
}

fn block(ui: &mut Ui, pal: &Palette, id: (Key, usize), label: &str, content: &str, st: &mut ActivityState) {
    if content.trim().is_empty() {
        return;
    }
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).size(12.0).strong().semi(ui).color(pal.text));
        if ui.small_button("Copy").clicked() {
            ui.ctx().copy_text(content.to_string());
        }
    });
    let long = content.len() > BLOCK_CHARS || content.lines().nth(BLOCK_LINES).is_some();
    let cut = long && !st.full.contains(&id);
    let shown: String = if cut { content.lines().take(BLOCK_LINES).collect::<Vec<_>>().join("\n").chars().take(BLOCK_CHARS).collect() } else { content.to_string() };
    egui::Frame::new().fill(pal.inset).corner_radius(cr(8.0)).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(shown).monospace().size(11.5).color(pal.text)).wrap());
    });
    if cut && ui.link(RichText::new(format!("Show all ({} characters)", tokens(content.chars().count() as u64))).size(11.5)).clicked() {
        st.full.insert(id);
    }
}

/// What a step's row says. A failed step says so in words: red alone is lost to some readers. An error step has its
/// "error" tag already.
fn row_title(s: &Step) -> String {
    if s.failed && s.kind != StepKind::Error {
        format!("failed · {}", s.title)
    } else {
        s.title.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_step_says_so_in_words() {
        let mut tool = Step::new(StepKind::Tool, None, "worker", 0, 0.0);
        tool.title = "run_shell".into();
        assert_eq!(row_title(&tool), "run_shell");
        tool.failed = true;
        assert_eq!(row_title(&tool), "failed · run_shell");
        let mut error = Step::new(StepKind::Error, None, "worker", 0, 0.0);
        (error.failed, error.title) = (true, "Error: no such file".into());
        assert_eq!(row_title(&error), "Error: no such file");
    }
}
