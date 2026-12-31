//! The Run tab's Phase 3 panes: the timeline, the comparison, the saved-run list and the band that
//! offers actions when a run failed or waits. The figures behind them come from `runreport` and `history`.

use egui::{pos2, vec2, Align, Align2, Color32, Layout, Rect, RichText, ScrollArea, Sense, Stroke, Ui, UiBuilder};

use crate::app::{App, Tab};
use crate::history::{self, Outcome};
use crate::runlog::{fit, state_color, tokens};
use crate::runreport::{self, Summary, Tone};
use crate::runview::*;
use crate::theme::*;
use crate::ui_kit as kit;

// ---- timeline ----------------------------------------------------------------------------------

const LABEL_W: f32 = 150.0;
const LANE_H: f32 = 40.0;
const AXIS_H: f32 = 26.0;
const LEGEND_H: f32 = 30.0;

/// A spacing for the time axis that keeps labels about 90px apart.
fn tick_step(span: f64, width: f32) -> f64 {
    let most = f64::from((width / 90.0).floor().max(2.0));
    [0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 900.0, 1800.0, 3600.0, 7200.0].into_iter().find(|s| span / s <= most).unwrap_or(7200.0)
}

fn call_color(llm: bool, failed: bool) -> Color32 {
    if failed {
        pal().danger
    } else if llm {
        pal().glyph_blue
    } else {
        pal().glyph_green
    }
}

/// The run as a chart: one lane per node, a bar per execution, small marks for each model call, tool call and
/// error. Hovering says what a bar or mark is; a click on a bar returns `(group, node)` so the caller can show it
/// in the log.
pub fn timeline_view(ui: &mut Ui, area: Rect, run: &RunState, name_of: &dyn Fn(&str) -> String, now: f64) -> Option<(usize, String)> {
    let tl = run.timeline(now);
    let mut child = ui.new_child(UiBuilder::new().max_rect(area.shrink(12.0)));
    child.set_clip_rect(area.intersect(ui.clip_rect()));
    if tl.lanes.is_empty() {
        child.add_space(30.0);
        child.vertical_centered(|ui| {
            ui.label(RichText::new("Nothing has run yet").size(15.0).strong().semi(ui).color(pal().ink));
            kit::hint(ui, "Each node's executions appear here as bars, with its model and tool calls underneath.");
        });
        return None;
    }
    let mut pick = None;
    ScrollArea::vertical().id_salt("run_timeline").auto_shrink([false, false]).show(&mut child, |ui| {
        let w = ui.available_width();
        let h = AXIS_H + tl.lanes.len() as f32 * LANE_H + LEGEND_H;
        let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        let p = ui.painter_at(rect);
        let plot = Rect::from_min_max(pos2(rect.left() + LABEL_W, rect.top() + AXIS_H), pos2(rect.right() - 10.0, rect.bottom() - LEGEND_H));
        let x_of = |t: f64| plot.left() + (t / tl.span) as f32 * plot.width();
        // the time axis
        let step = tick_step(tl.span, plot.width());
        let mut t = 0.0;
        while t <= tl.span + 1e-9 {
            let x = x_of(t);
            p.vline(x, plot.y_range(), Stroke::new(1.0, pal().border));
            text(&p, pos2(x + 3.0, rect.top() + 12.0), Align2::LEFT_CENTER, &secs(t), 10.5, W::Regular, false, pal().muted);
            t += step;
        }
        for (i, lane) in tl.lanes.iter().enumerate() {
            let top = plot.top() + i as f32 * LANE_H;
            let lane_rect = Rect::from_min_max(pos2(rect.left(), top), pos2(rect.right(), top + LANE_H));
            if i % 2 == 1 {
                p.rect_filled(Rect::from_min_max(pos2(rect.left(), top), pos2(rect.right(), top + LANE_H)), 0.0, pal().surface.gamma_multiply(0.7));
            }
            let name = name_of(&lane.ident);
            let label = if lane.bars.len() > 1 { format!("{name} ×{}", lane.bars.len()) } else { name.clone() };
            text(&p, pos2(rect.left() + 6.0, top + 14.0), Align2::LEFT_CENTER, &fit(&p, &label, 12.0, false, LABEL_W - 14.0), 12.0, W::Medium, false, pal().ink);
            let bar_rect = |b: &runreport::Bar| Rect::from_min_max(pos2(x_of(b.start), top + 6.0), pos2(x_of(b.end).max(x_of(b.start) + 3.0), top + 20.0));
            for b in &lane.bars {
                let r = bar_rect(b);
                // a node that waited for a person: what it ran until then, and the wait in its own colour
                if let Some(from) = b.waits_from {
                    p.rect_filled(r, cr(3.0), state_color(GroupState::Waiting).gamma_multiply(0.85));
                    let ran = if b.state == GroupState::Waiting { GroupState::Done } else { b.state };
                    p.with_clip_rect(Rect::from_min_max(r.min, pos2(x_of(from).clamp(r.left(), r.right()), r.bottom())).intersect(p.clip_rect())).rect_filled(r, cr(3.0), state_color(ran));
                } else {
                    p.rect_filled(r, cr(3.0), state_color(b.state).gamma_multiply(0.85));
                }
                if b.iteration > 1 && r.width() > 26.0 {
                    text(&p, r.left_center() + vec2(5.0, 0.0), Align2::LEFT_CENTER, &format!("#{}", b.iteration), 10.0, W::Medium, false, pal().panel);
                }
            }
            for c in &lane.calls {
                let (x0, x1) = (x_of(c.start), x_of(c.end).max(x_of(c.start) + 2.0));
                let r = if c.failed { Rect::from_min_max(pos2(x0 - 1.0, top + 22.0), pos2(x0 + 1.5, top + 34.0)) } else { Rect::from_min_max(pos2(x0, top + 25.0), pos2(x1, top + 32.0)) };
                p.rect_filled(r, cr(1.5), call_color(c.llm, c.failed));
            }
            // hover and click
            let resp = ui.interact(lane_rect, ui.scope_id().with(("lane", i)), Sense::click());
            crate::app::describe(&resp, egui::Role::Button, &format!("{name} on the timeline: open its last run in the log"), None);
            // from the keyboard there is no bar to point at
            if resp.clicked() && resp.interact_pointer_pos().is_none() {
                pick = lane.bars.last().map(|b| (b.group, lane.ident.clone()));
            }
            if let Some(pos) = resp.hover_pos().filter(|q| q.x >= plot.left() - 4.0) {
                let on_bar = lane.bars.iter().find(|b| bar_rect(b).expand2(vec2(2.0, 3.0)).contains(pos));
                if let Some(b) = on_bar {
                    let g = &run.groups[b.group];
                    let mut tip = format!("{name} · run {} · {}\n{} → {} ({})", b.iteration, state_word(b.state), secs(b.start), secs(b.end), secs(b.end - b.start));
                    if let Some(from) = b.waits_from {
                        tip.push_str(&format!("\nWaited for you: {}", secs(b.end - from)));
                    }
                    tip.push_str(&format!("\n{} model call{}, {} tool call{} · {} in / {} out tokens", g.llm, if g.llm == 1 { "" } else { "s" }, g.tools, if g.tools == 1 { "" } else { "s" }, tokens(g.tokens_in), tokens(g.tokens_out)));
                    tip.push_str("\nClick to open it in the log");
                    resp.clone().on_hover_text_at_pointer(tip);
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    if resp.clicked() {
                        pick = Some((b.group, lane.ident.clone()));
                    }
                } else if let Some(c) = lane.calls.iter().filter(|c| pos.y > top + 21.0 && (x_of(c.start) - 4.0..=x_of(c.end).max(x_of(c.start) + 2.0) + 4.0).contains(&pos.x)).min_by(|a, b| (x_of(a.end) - pos.x).abs().total_cmp(&(x_of(b.end) - pos.x).abs())) {
                    let kind = if c.failed { "error" } else if c.llm { "model call" } else { "tool call" };
                    let tip = if c.failed { format!("{kind} at {}\n{}", secs(c.end), c.name) } else { format!("{kind} {} · {} → {} ({})", c.name, secs(c.start), secs(c.end), secs(c.end - c.start)) };
                    resp.on_hover_text_at_pointer(tip);
                }
            }
        }
        // legend
        let ly = rect.bottom() - 12.0;
        let mut lx = rect.left() + 6.0;
        for (label, color) in [("node ran", pal().success), ("running", pal().primary), ("waiting", pal().amber_text), ("failed", pal().danger), ("model call", pal().glyph_blue), ("tool call", pal().glyph_green)] {
            p.rect_filled(Rect::from_center_size(pos2(lx + 5.0, ly), vec2(10.0, 8.0)), cr(2.0), color);
            text(&p, pos2(lx + 14.0, ly), Align2::LEFT_CENTER, label, 10.5, W::Regular, false, pal().muted);
            lx += 14.0 + measure(&p, label, 10.5, false) + 14.0;
        }
    });
    pick
}

fn state_word(s: GroupState) -> &'static str {
    match s {
        GroupState::Running => "running",
        GroupState::Waiting => "waiting",
        GroupState::Done => "done",
        GroupState::Failed => "failed",
        GroupState::Stopped => "stopped",
    }
}

// ---- compare -----------------------------------------------------------------------------------

fn tone_color(t: Tone) -> Color32 {
    match t {
        Tone::Better => pal().success,
        Tone::Worse => pal().danger,
        Tone::Same | Tone::Plain => pal().muted,
    }
}

/// A table of rows: label, this run, the baseline, the change.
fn table(ui: &mut Ui, id: &str, head: [&str; 3], rows: &[runreport::Row]) {
    egui::Grid::new(ui.scope_id().with(id)).num_columns(4).spacing([18.0, 5.0]).min_col_width(60.0).striped(true).show(ui, |ui| {
        ui.label(RichText::new("").size(10.5));
        for h in head {
            ui.label(RichText::new(h).size(10.5).strong().semi(ui).color(pal().muted));
        }
        ui.end_row();
        for r in rows {
            ui.label(RichText::new(&r.label).size(12.0).color(pal().ink));
            ui.label(RichText::new(&r.a).size(12.0).monospace().color(pal().ink));
            ui.label(RichText::new(&r.b).size(12.0).monospace().color(pal().muted));
            ui.label(RichText::new(&r.delta).size(12.0).monospace().color(tone_color(r.tone)));
            ui.end_row();
        }
    });
}

/// This run against the chosen one: totals, nodes and the final state.
pub fn compare_view(ui: &mut Ui, area: Rect, cur: &Summary, base: Option<&Summary>) {
    let mut child = ui.new_child(UiBuilder::new().max_rect(area.shrink(12.0)));
    child.set_clip_rect(area.intersect(ui.clip_rect()));
    let Some(base) = base else {
        child.add_space(30.0);
        child.vertical_centered(|ui| {
            ui.label(RichText::new("Nothing to compare yet").size(15.0).strong().semi(ui).color(pal().ink));
            kit::hint(ui, "Choose a saved run under History on the left (Compare) to see what changed against this one.");
        });
        return;
    };
    let width = area.width() - 36.0;
    ScrollArea::vertical().id_salt("run_compare").auto_shrink([false, false]).show(&mut child, |ui| {
        ui.set_width(width);
        ui.label(RichText::new("This run against the saved one").size(14.0).strong().semi(ui).color(pal().ink));
        kit::hint(ui, &format!("This run: {} · {}.  Compared with: {} · {}.  Less time, fewer tokens and fewer calls count as better.", cur.label, cur.outcome, base.label, base.outcome));
        ui.add_space(8.0);
        table(ui, "cmp_totals", ["This run", "Saved run", "Change"], &runreport::compare_totals(cur, base));
        ui.add_space(12.0);
        kit::label(ui, "Nodes (time over all of a node's executions)");
        table(ui, "cmp_nodes", ["This run", "Saved run", "Change"], &runreport::compare_nodes(cur, base));
        ui.add_space(12.0);
        kit::label(ui, "Final state");
        match runreport::compare_state(cur, base) {
            None => kit::hint(ui, "One of the runs has no final state (it did not finish), so there is nothing to compare."),
            Some((changes, same)) if changes.is_empty() => kit::hint(ui, &format!("Identical: all {same} keys have the same value.")),
            Some((changes, same)) => {
                let n = changes.len();
                kit::hint(ui, &format!("{n} key{} {}, {same} the same.", if n == 1 { "" } else { "s" }, if n == 1 { "differs" } else { "differ" }));
                for c in changes {
                    kit::card(ui, |ui| {
                        ui.label(RichText::new(&c.key).monospace().size(11.5).strong().semi_mono(ui).color(pal().ink));
                        ui.label(RichText::new(format!("this run:  {}", c.a.as_deref().unwrap_or("(not set)"))).monospace().size(11.0).color(pal().ink));
                        ui.label(RichText::new(format!("saved run: {}", c.b.as_deref().unwrap_or("(not set)"))).monospace().size(11.0).color(pal().muted));
                    });
                }
            }
        }
    });
}

// ---- saved runs and the band for a failed or waiting run -----------------------------------------

fn outcome_color(o: Outcome) -> Color32 {
    match o {
        Outcome::Finished => pal().success,
        Outcome::Failed => pal().danger,
        Outcome::Stopped => pal().muted,
        Outcome::Interrupted => pal().amber_text,
    }
}

/// What the band above the panes says when a run failed or waits for a reply, and the node it is about.
pub struct Band {
    pub text: String,
    pub node: Option<String>,
    pub failed: bool,
    /// The log group a "Retry from <node>" button would continue from (failed runs whose process is still there).
    pub retry: Option<usize>,
}

/// `None` unless the run failed or is waiting. A run the user stopped is not shown as a failure.
pub fn outcome_band(run: &RunState) -> Option<Band> {
    match run.status {
        RunStatus::Failed if !run.stopped => {
            let failed_at = run.groups.iter().rposition(|g| g.state == GroupState::Failed);
            let retry = failed_at.filter(|&i| run.retry_ok && run.groups[i].checkpoint.is_some());
            let node = failed_at.map(|i| run.groups[i].node.clone());
            let message = node.as_ref().and_then(|n| run.node_err.get(n)).cloned().or_else(|| run.lines.iter().rev().find(|l| l.kind == LineKind::Error).map(|l| l.body.clone())).unwrap_or_default();
            let first = crate::runturn::first_line(&message);
            let text = match &node {
                Some(n) => format!("The run failed in {n}: {first}"),
                None => format!("The run failed: {first}"),
            };
            Some(Band { text, node, failed: true, retry })
        }
        RunStatus::Waiting if run.paused => Some(Band { text: crate::runturn::first_line(&run.prompt), node: None, failed: false, retry: None }),
        RunStatus::Waiting => {
            let node = run.groups.iter().rev().find(|g| g.state == GroupState::Waiting).map(|g| g.node.clone());
            let text = match &node {
                Some(n) => format!("{n} is waiting for you: {}", crate::runturn::first_line(&run.prompt)),
                None => format!("The run is waiting for you: {}", crate::runturn::first_line(&run.prompt)),
            };
            Some(Band { text, node, failed: false, retry: None })
        }
        _ => None,
    }
}

/// The most of a request a History row keeps (its hover text).
const ASKED_CHARS: usize = 2000;

impl App {
    /// Where the runs of this workflow are saved, if there is a place for them.
    pub fn runs_dir(&self) -> Option<std::path::PathBuf> {
        let located = self.project_path.is_some() || self.graph.provenance.is_some();
        let source = if self.project_path.is_none() && self.graph.provenance.is_some() {
            let cwd = std::env::current_dir().unwrap_or_default();
            Some(crate::export::plan(&self.graph, &self.workflow_name, &cwd).path)
        } else {
            None
        };
        history::runs_dir(Some(&project_dir(self.project_path.as_deref(), source.as_deref())), located)
    }

    /// Re-read the saved runs when the place they live in may have changed or a run just ended.
    pub fn refresh_past(&mut self) {
        let asked_as = crate::runreport::input_key(&self.graph);
        let key = (self.project_path.clone(), self.graph.provenance.is_some(), asked_as);
        if !self.run.past_stale && self.run.past_key.as_ref() == Some(&key) {
            return;
        }
        self.run.past = self.runs_dir().map(|d| history::list(&d)).unwrap_or_default();
        // Worked out here, not as the rows are drawn: an input carries the conversation and can be large, and the
        // rows are drawn every frame.
        for p in &mut self.run.past {
            let request = crate::runreport::request_of(&std::mem::take(&mut p.input), key.2.as_deref());
            // an input without the request's key comes back as its JSON, which says nothing in a row
            if !request.trim_start().starts_with('{') {
                p.asked = request.chars().take(ASKED_CHARS).collect();
            }
        }
        self.run.past_key = Some(key);
        self.run.past_stale = false;
    }

    /// Show a saved run in place of the current one. Not while a run is going.
    pub fn open_past(&mut self, dir: &std::path::Path, id: &str, label: &str, now: f64) {
        if self.run.active() {
            self.show_toast("A run is going: stop it or wait for it to finish before opening a saved one.", now);
            return;
        }
        let mut replayed = match history::read_run(dir).and_then(|t| RunState::replay(&t)) {
            Ok(r) => r,
            Err(e) => {
                self.show_toast(format!("Couldn't open the saved run: {e}"), now);
                return;
            }
        };
        self.archive_turn();
        replayed.keep_settings_of(&mut self.run);
        replayed.viewing = Some((id.to_string(), label.to_string()));
        self.run = replayed;
        self.run.view = RunView::Log;
        self.tab = Tab::RunHistory;
    }

    /// Use a saved run as the one Compare measures against.
    pub fn compare_past(&mut self, dir: &std::path::Path, label: &str, now: f64) {
        match history::read_run(dir).and_then(|t| RunState::replay(&t)) {
            Ok(r) => {
                self.run.baseline = Some(r.summary(label, now));
                self.run.view = RunView::Compare;
                self.run.chat_focus = false;
            }
            Err(e) => self.show_toast(format!("Couldn't open the saved run: {e}"), now),
        }
    }

    /// The "History" section of the left pane.
    pub fn history_list(&mut self, ui: &mut Ui, now: f64) {
        self.refresh_past();
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if kit::small_button(ui, "Refresh", "Read the saved runs again") {
                    self.run.past_stale = true;
                }
            });
        });
        if self.run.past.is_empty() {
            kit::hint(ui, "Every run is saved here, newest first (the last 30), in a hidden folder next to the project (.graphelier/runs, or .relay/runs in older projects). Secrets are removed before anything is saved.");
            return;
        }
        let unix = history::unix_now();
        let busy = self.run.active();
        let past = self.run.past.clone();
        // Ticks of runs that are gone (deleted, or another project's list) fall away; the run being written can't be ticked.
        let writing = self.run.recording_id().map(str::to_string);
        self.hist_sel.retain(|id| past.iter().any(|p| &p.meta.id == id) && writing.as_deref() != Some(id.as_str()));
        if self.hist_sel.is_empty() {
            self.hist_confirm = false;
        }
        let selectable: Vec<String> = past.iter().map(|p| p.meta.id.clone()).filter(|id| writing.as_deref() != Some(id.as_str())).collect();
        let mut delete_now = false;
        ui.horizontal(|ui| {
            let all = !selectable.is_empty() && selectable.len() == self.hist_sel.len();
            if kit::small_button(ui, if all { "Clear" } else { "Select all" }, "Tick every saved run, to delete several at once") {
                self.hist_sel.clear();
                self.hist_confirm = false;
                if !all {
                    self.hist_sel.extend(selectable.iter().cloned());
                }
            }
            let n = self.hist_sel.len();
            if n > 0 {
                if self.hist_confirm {
                    if kit::small_button(ui, "Cancel", "Keep the runs") {
                        self.hist_confirm = false;
                    }
                    ui.label(RichText::new(format!("Delete {n} {}? No undo.", if n == 1 { "run" } else { "runs" })).size(11.0).color(pal().danger));
                    if kit::small_button(ui, "Yes, delete", "Remove the ticked runs from the disk for good") {
                        delete_now = true;
                    }
                } else if kit::small_button(ui, &format!("Delete {n}"), "Remove the ticked runs from the disk (asks once more)") {
                    self.hist_confirm = true;
                }
            }
        });
        if delete_now {
            self.delete_past(now);
            return;
        }
        let current = self.run.viewing.as_ref().map(|v| v.0.clone());
        let mut action: Option<(bool, std::path::PathBuf, String, String)> = None;
        for p in &past {
            let m = &p.meta;
            let label = if m.profile.is_empty() { format!("{} · {}", history::age(unix, m.unix), if m.mock { "Mock" } else { "Live" }) } else { format!("{} · {} · {}", history::age(unix, m.unix), if m.mock { "Mock" } else { "Live" }, m.profile) };
            let on = current.as_deref() == Some(m.id.as_str());
            egui::Frame::new().fill(if on { pal().primary_hint } else { pal().panel }).stroke(Stroke::new(1.0, if on { pal().label_border } else { pal().border })).corner_radius(cr(6.0)).inner_margin(egui::Margin::symmetric(8, 5)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let mut ticked = self.hist_sel.contains(&m.id);
                    let recording = writing.as_deref() == Some(m.id.as_str());
                    let resp = ui.add_enabled(!recording, egui::Checkbox::without_text(&mut ticked));
                    if resp.changed() {
                        self.hist_confirm = false;
                        if ticked {
                            self.hist_sel.insert(m.id.clone());
                        } else {
                            self.hist_sel.remove(&m.id);
                        }
                    }
                    if recording {
                        resp.on_disabled_hover_text("This run is still being recorded");
                    }
                    ui.label(RichText::new("●").size(11.0).color(outcome_color(m.outcome)));
                    ui.label(RichText::new(&label).size(12.0).color(pal().ink)).on_hover_text(history::utc(m.unix));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if kit::small_button(ui, "Compare", "Compare this run (or the one on screen) with that one") {
                            action = Some((false, p.dir.clone(), m.id.clone(), label.clone()));
                        }
                        ui.add_enabled_ui(!busy, |ui| {
                            if kit::small_button(ui, "Open", if busy { "Wait for the running workflow to end" } else { "Show this run: log, timeline and result" }) {
                                action = Some((true, p.dir.clone(), m.id.clone(), label.clone()));
                            }
                        });
                    });
                });
                let facts = match m.outcome {
                    Outcome::Interrupted => "interrupted: Graphelier was closed during the run".to_string(),
                    o => format!("{} · {} · {} model / {} tool calls · {} in / {} out", o.name(), secs(m.seconds), m.llm_calls, m.tool_calls, tokens(m.tokens_in), tokens(m.tokens_out)),
                };
                // what was asked
                if let Some(first) = p.asked.lines().find(|l| !l.trim().is_empty()) {
                    ui.add(egui::Label::new(RichText::new(first).size(12.5).color(pal().ink)).truncate()).on_hover_text(&p.asked);
                }
                ui.label(RichText::new(facts).size(11.0).color(pal().muted));
            });
        }
        if let Some((open, dir, id, label)) = action {
            if open {
                self.open_past(&dir, &id, &label, now);
            } else {
                self.compare_past(&dir, &label, now);
            }
        }
    }

    /// Remove the ticked saved runs from the disk. The run being recorded is never among them.
    pub fn delete_past(&mut self, now: f64) {
        let writing = self.run.recording_id().map(str::to_string);
        let ids: Vec<String> = self.hist_sel.iter().filter(|id| writing.as_deref() != Some(id.as_str())).cloned().collect();
        self.hist_sel.clear();
        self.hist_confirm = false;
        let Some(dir) = self.runs_dir() else { return };
        let (gone, failed) = history::delete(&dir, &ids);
        self.run.past_stale = true;
        let msg = match (gone, failed.len()) {
            (n, 0) => format!("Deleted {n} saved {}.", if n == 1 { "run" } else { "runs" }),
            (n, f) => format!("Deleted {n}, couldn't delete {f} (already gone or in use)."),
        };
        self.show_toast(msg, now);
    }

    /// The band above the panes: what failed or waits, with the actions that make sense.
    pub fn outcome_row(&mut self, ui: &mut Ui, band: Rect, o: &Band, now: f64) {
        let p = ui.painter_at(band);
        let (fill, fg) = if o.failed { (pal().danger_soft, pal().danger) } else { (pal().tile_amber, pal().amber_text) };
        p.rect_filled(band, cr(8.0), fill);
        p.rect_stroke(band, cr(8.0), Stroke::new(1.0, if o.failed { pal().danger_border } else { pal().label_border }), egui::StrokeKind::Inside);
        let mut show = false;
        let mut copy = false;
        let mut again = false;
        let mut stop = false;
        let mut retry = false;
        let mut child = ui.new_child(UiBuilder::new().max_rect(band.shrink2(vec2(12.0, 4.0))).layout(Layout::right_to_left(Align::Center)));
        let mut btn_w = 12.0;
        if o.failed {
            if let (Some(_), Some(n)) = (o.retry, &o.node) {
                retry = kit::small_button(&mut child, &format!("Retry from {n}"), "Run again from the state saved just before this node. Edits to the workflow count; the steps before it are not repeated.");
                btn_w += 24.0 + 7.0 * (n.chars().count() as f32 + 11.0);
            }
            // a saved run, also a continued one, did not run with the input the app has
            if self.run.viewing.is_none() && !self.run.continued {
                again = kit::small_button(&mut child, "Run again", "Start the workflow again with the same input");
                btn_w += 78.0;
            }
            copy = kit::small_button(&mut child, "Copy error", "Copy the error message");
            btn_w += 82.0;
        } else {
            stop = kit::small_button(&mut child, "Stop run", "End the run now");
            btn_w += 70.0;
        }
        if o.node.is_some() {
            show = kit::small_button(&mut child, "Show in log", "Open this node in the log");
            btn_w += 88.0;
        }
        let shown = fit(&p, &o.text, 12.0, false, band.width() - 24.0 - btn_w);
        text(&p, pos2(band.left() + 12.0, band.center().y), Align2::LEFT_CENTER, &shown, 12.0, W::Medium, false, fg);
        if show {
            if let Some(n) = &o.node {
                self.show_node_in_log(n);
            }
        }
        if copy {
            let msg = o.node.as_ref().and_then(|n| self.run.node_err.get(n)).cloned().or_else(|| self.run.lines.iter().rev().find(|l| l.kind == LineKind::Error).map(|l| l.body.clone())).unwrap_or_else(|| o.text.clone());
            ui.ctx().copy_text(msg);
        }
        if again {
            self.start_run(now);
        }
        if let (true, Some(gi)) = (retry, o.retry) {
            self.retry_from(gi, now);
        }
        if stop {
            self.stop_run(now);
        }
    }

    /// Switch to the log, only this node, with its latest execution open.
    pub fn show_node_in_log(&mut self, node: &str) {
        self.run.view = RunView::Log;
        self.run.chat_focus = false;
        self.run.node_filter = Some(node.to_string());
        if let Some(g) = self.run.groups.iter_mut().rev().find(|g| !g.intro && g.node == node) {
            g.open = Some(true);
        }
    }

    /// Ask for a file and write the run's trace there.
    pub fn export_trace(&mut self, now: f64) {
        let name = format!("{}-trace.json", crate::export::slug(&self.workflow_name));
        let dir = project_dir(self.project_path.as_deref(), None);
        let Some(path) = rfd::FileDialog::new().set_title("Save the run's trace").set_file_name(name).set_directory(dir).add_filter("JSON", &["json"]).save_file() else { return };
        let text = self.run.trace_json(&self.workflow_name, now);
        match crate::safefs::write_atomic(&path, text.as_bytes(), None) {
            Ok(()) => self.show_toast(format!("Trace saved to {}", path.display()), now),
            Err(e) => self.show_toast(format!("Couldn't write {}: {e}", path.display()), now),
        }
    }
}
