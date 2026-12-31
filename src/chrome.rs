//! The two rows at the top (document tabs with the file buttons, then the views with the run controls) and the status
//! bar.
//!
//! In each row the widgets are made from left to right: that is the order Tab walks them in.

use egui::{pos2, vec2, Align2, Rect, Stroke, StrokeKind, Ui};

use crate::app::{border_line, button, describe, tab_button, App, Tab};
use crate::icons::{self, Icon};
use crate::model::Place;
use crate::theme::*;

/// What is shown as the workflow's version: a "v" before a number ("1.2.0" -> "v1.2.0"), shortened when it is too long.
/// `None` when the workflow has no version.
pub(crate) fn version_label(version: &str) -> Option<String> {
    const MAX: usize = 16;
    let v = version.trim();
    let first = v.chars().next()?;
    let label = if first.is_ascii_digit() { format!("v{v}") } else { v.to_string() };
    Some(if label.chars().count() > MAX { label.chars().take(MAX - 1).chain(['…']).collect() } else { label })
}

/// Under this width of the window the file buttons are icons alone.
const ICON_BUTTONS_BELOW: f32 = 1000.0;
/// Width of the Settings tab in the document tab row.
const SETTINGS_TAB_W: f32 = 112.0;
/// Width of the Mock | Live switch when it cannot be measured, and the room left around the run controls.
const ROW_PAD: f32 = 16.0;

/// A button of the top row.
struct Action {
    id: &'static str,
    icon: Icon,
    label: &'static str,
    /// It opens a menu.
    menu: bool,
    width: f32,
}

/// A view of the workflow in front, as a tab of the second row. `None` is the Run viewer, which is drawn in front of
/// the workflow and is not one of its `Tab`s.
struct View {
    tab: Option<Tab>,
    icon: Icon,
    label: &'static str,
}

const VIEWS: [View; 4] = [
    View { tab: Some(Tab::Graph), icon: Icon::Graph, label: "Graph" },
    View { tab: Some(Tab::StateSchema), icon: Icon::Braces, label: "State & tools" },
    View { tab: Some(Tab::RunHistory), icon: Icon::History, label: "Run" },
    View { tab: None, icon: Icon::Chart, label: "Run viewer" },
];

/// What stands at the right end of the second row, with the width of each part.
struct RunBar {
    /// "Needs your reply".
    reply: Option<f32>,
    /// "Runs with", the words that say what the profile chip is.
    purpose: Option<f32>,
    profile: String,
    profile_w: f32,
    /// Required values the chosen profile lacks.
    gaps: usize,
    switch_w: f32,
    /// Pause, or Step and Continue: id, label, tooltip and width.
    steps: Vec<(&'static str, &'static str, &'static str, f32)>,
    run_label: &'static str,
    run_w: f32,
}

impl RunBar {
    fn width(&self) -> f32 {
        let part = |w: Option<f32>| w.map_or(0.0, |w| w + 8.0);
        let steps: f32 = self.steps.iter().map(|s| s.3 + 8.0).sum();
        part(self.reply) + part(self.purpose) + self.profile_w + 10.0 + self.switch_w + 12.0 + steps + self.run_w
    }
}

impl App {
    /// The top row: a tab for each open workflow (and one for Settings), then what acts on the workflow in front: New,
    /// Open, Save, Export, and the button that opens Settings.
    pub fn doctabs_ui(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter_at(r);
        let now = ui.input(|i| i.time);
        p.rect_filled(r, 0.0, pal().surface);
        let cy = r.center().y;

        let mark = Rect::from_center_size(pos2(r.left() + 23.0, cy), vec2(34.0, 34.0));
        if let Some(logo) = crate::appicon::logo(ui.ctx(), ui.ctx().theme() == egui::Theme::Dark) {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            p.image(logo.id(), mark, uv, egui::Color32::WHITE);
        }
        ui.interact(mark, ui.scope_id().with("app_mark"), egui::Sense::hover()).on_hover_text(crate::brand::version_line());
        let tabs_left = r.left() + 46.0;

        // The buttons at the right are measured first: the tabs get what is left.
        let icons_only = r.width() < ICON_BUTTONS_BELOW;
        let action = |id, icon, label: &'static str, menu: bool| {
            let caret = if menu { 12.0 } else { 0.0 };
            let width = if icons_only { 32.0 + caret } else { 30.0 + measure(&p, label, 12.0, false) + 10.0 + caret };
            Action { id, icon, label, menu, width }
        };
        let mut actions = vec![
            action("new", Icon::Plus, "New", false),
            action("import", Icon::Import, "Open", true),
            action("save", Icon::Database, "Save", false),
            action("export", Icon::Export, "Export", true),
        ];
        if !self.settings_tab.open {
            actions.push(action("settings_open", Icon::Gear, "Settings", false));
        }
        let actions_left = r.right() - 12.0 - actions.iter().map(|a| a.width + 6.0).sum::<f32>() + 6.0;

        // Tabs. Two workflows of the same name also say where each is kept.
        let n = self.doc_count();
        let (plus_w, gap) = (30.0, 4.0);
        let titles: Vec<(String, bool)> = (0..n).map(|i| self.doc_title(i)).collect();
        let places = self.tab_places();
        let tails: Vec<Option<String>> = places.iter().map(|p| p.as_ref().map(|p| format!(" · {p}"))).collect();
        let tail_w: Vec<f32> = tails.iter().map(|t| t.as_ref().map_or(0.0, |t| measure(&p, t, 12.0, false))).collect();
        let mut widths: Vec<f32> = titles
            .iter()
            .zip(&tail_w)
            .map(|((t, _), tail)| (measure(&p, t, 12.0, false) + tail + 70.0).clamp(120.0, if *tail > 0.0 { 300.0 } else { 240.0 }))
            .collect();
        let settings_w = if self.settings_tab.open { SETTINGS_TAB_W + gap } else { 0.0 };
        let avail = actions_left - 12.0 - tabs_left - settings_w - plus_w - 2.0;
        let total: f32 = widths.iter().sum::<f32>() + gap * n as f32;
        if total > avail {
            let k = (avail - gap * n as f32).max(60.0 * n as f32) / widths.iter().sum::<f32>();
            for w in &mut widths {
                *w = (*w * k).max(60.0);
            }
        }

        let mut switch: Option<usize> = None;
        let mut close: Option<usize> = None;
        let mut moved: Option<(usize, usize)> = None;
        // where a dragged tab would land: after every other tab whose middle the pointer has passed
        let pointer = ui.input(|i| i.pointer.latest_pos());
        let drop_at = |from: usize, x: f32| {
            let mut left = tabs_left;
            let mut to = 0;
            for (i, w) in widths.iter().enumerate() {
                if i != from && x > left + w / 2.0 {
                    to += 1;
                }
                left += w + gap;
            }
            to
        };
        let mut x = tabs_left;
        let mut active_span = (0.0, 0.0);
        let top_round = egui::CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 };
        let tab_top = r.top() + 8.0;
        for (i, (title, dirty)) in titles.iter().enumerate() {
            let tab = Rect::from_min_size(pos2(x, tab_top), vec2(widths[i], r.bottom() - tab_top));
            // the Run viewer is one of the workflow's views, so its tab stays selected there
            let active = i == self.active && !self.settings_tab.active;
            let resp = ui.interact(tab, ui.scope_id().with(format!("doc_{i}")), egui::Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if let Some(q) = pointer {
                if resp.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                    let to = drop_at(i, q.x);
                    if to != i {
                        // the gap before the tab now at `to`, or after it when moving right
                        let at = tabs_left + widths.iter().take(to + usize::from(to > i)).map(|w| w + gap).sum::<f32>() - gap / 2.0;
                        p.line_segment([pos2(at, tab_top), pos2(at, r.bottom())], Stroke::new(2.0, pal().primary));
                    }
                }
                if resp.drag_stopped() {
                    moved = Some((i, drop_at(i, q.x)));
                }
            }
            if active {
                active_span = (tab.left(), tab.right());
                p.rect_filled(tab, top_round, pal().panel);
                p.rect_stroke(tab, top_round, Stroke::new(1.0, pal().divider), StrokeKind::Inside);
                p.rect_filled(Rect::from_min_size(tab.min + vec2(8.0, 0.0), vec2(tab.width() - 16.0, 2.0)), 0.0, pal().primary);
            } else if resp.hovered() {
                p.rect_filled(tab, top_round, pal().muted.gamma_multiply(0.07));
            }

            let label_clip = Rect::from_min_max(pos2(tab.left() + 12.0, tab.top()), pos2(tab.right() - 44.0, tab.bottom()));
            let clipped = p.with_clip_rect(label_clip.intersect(p.clip_rect()));
            let at = pos2(tab.left() + 14.0, tab.center().y + 1.0);
            let (weight, colour) = if active { (W::Semi, pal().ink) } else { (W::Medium, pal().muted) };
            match &tails[i] {
                // the place is what tells the tabs apart, so the name gives way first
                Some(tail) => {
                    let name = crate::canvas::shorten(title, (label_clip.right() - at.x - tail_w[i]).max(24.0), &|s| measure(&p, s, 12.0, false));
                    let end = text(&clipped, at, Align2::LEFT_CENTER, &name, 12.0, weight, false, colour).right();
                    text(&clipped, pos2(end, at.y), Align2::LEFT_CENTER, tail, 12.0, W::Regular, false, pal().muted);
                }
                None => {
                    text(&clipped, at, Align2::LEFT_CENTER, title, 12.0, weight, false, colour);
                }
            }

            let close_r = Rect::from_center_size(pos2(tab.right() - 17.0, tab.center().y + 1.0), vec2(24.0, 24.0));
            let running = self.doc_running(i);
            if running || *dirty {
                let c = pos2(close_r.left() - 7.0, close_r.center().y);
                // a ring for a run, a dot for unsaved changes: not told apart by colour alone
                if running {
                    p.circle_stroke(c, 3.5, Stroke::new(1.8, pal().primary));
                } else {
                    p.circle_filled(c, 3.5, pal().glyph_amber);
                }
            }
            let state = if running { "Running…" } else if *dirty { "Unsaved changes" } else { "" };
            let spoken = match (&places[i], state) {
                (None, "") => title.clone(),
                (None, s) => format!("{title}, {s}"),
                (Some(place), "") => format!("{title}, {place}"),
                (Some(place), s) => format!("{title}, {place}, {s}"),
            };
            describe(&resp, egui::Role::Tab, &spoken, Some(active));
            let cresp = button(ui, close_r, &format!("doc_close_{i}"), &format!("Close {title}"));
            if cresp.hovered() {
                p.rect_filled(close_r, cr(5.0), pal().border);
            }
            text(&p, close_r.center(), Align2::CENTER_CENTER, "×", 15.0, W::Medium, false, if cresp.hovered() { pal().ink } else { pal().muted });
            let path = if i == self.active { self.project_path.clone() } else { self.docs.get(i).and_then(|d| d.project_path.clone()) };
            let tip = match (path, state.is_empty()) {
                (Some(p), true) => p.display().to_string(),
                (Some(p), false) => format!("{} · {state}", p.display()),
                (None, false) => state.to_string(),
                (None, true) => "Not saved yet".to_string(),
            };
            resp.clone().on_hover_text(tip);
            if cresp.on_hover_text("Close tab (Ctrl/Cmd+W)").clicked() || resp.middle_clicked() {
                close = Some(i);
            } else if resp.clicked() {
                switch = Some(i);
            }
            x += widths[i] + gap;
        }

        // The Settings tab, after the workflows
        let mut close_settings = false;
        let mut open_settings = false;
        if self.settings_tab.open {
            let tab = Rect::from_min_size(pos2(x, tab_top), vec2(SETTINGS_TAB_W, r.bottom() - tab_top));
            let active = self.settings_tab.active;
            let resp = tab_button(ui, tab, "settings_tab", "Settings", active);
            if active {
                active_span = (tab.left(), tab.right());
                p.rect_filled(tab, top_round, pal().panel);
                p.rect_stroke(tab, top_round, Stroke::new(1.0, pal().divider), StrokeKind::Inside);
                p.rect_filled(Rect::from_min_size(tab.min + vec2(8.0, 0.0), vec2(tab.width() - 16.0, 2.0)), 0.0, pal().primary);
            } else if resp.hovered() {
                p.rect_filled(tab, top_round, pal().muted.gamma_multiply(0.07));
            }
            icons::paint(&p, Icon::Gear, pos2(tab.left() + 16.0, tab.center().y + 1.0), 14.0, if active { pal().primary } else { pal().muted });
            text(&p, pos2(tab.left() + 30.0, tab.center().y + 1.0), Align2::LEFT_CENTER, "Settings", 12.0, if active { W::Semi } else { W::Medium }, false, if active { pal().ink } else { pal().muted });
            let close_r = Rect::from_center_size(pos2(tab.right() - 17.0, tab.center().y + 1.0), vec2(24.0, 24.0));
            let cresp = button(ui, close_r, "settings_close", "Close Settings");
            if cresp.hovered() {
                p.rect_filled(close_r, cr(5.0), pal().border);
            }
            text(&p, close_r.center(), Align2::CENTER_CENTER, "×", 15.0, W::Medium, false, if cresp.hovered() { pal().ink } else { pal().muted });
            if cresp.on_hover_text("Close Settings (Ctrl/Cmd+W)").clicked() || resp.middle_clicked() {
                close_settings = true;
            } else if resp.on_hover_text("Settings (Ctrl/Cmd+,)").clicked() {
                open_settings = true;
            }
            x += SETTINGS_TAB_W + gap;
        }

        // Baseline under the tabs, open under the active one so it joins the row below.
        let y = r.bottom() - 0.5;
        let line = Stroke::new(1.0, pal().divider);
        p.line_segment([pos2(r.left(), y), pos2(active_span.0, y)], line);
        p.line_segment([pos2(active_span.1, y), pos2(r.right(), y)], line);

        let plus = Rect::from_min_size(pos2(x + 2.0, cy - 14.0), vec2(plus_w, 28.0));
        let presp = button(ui, plus, "doc_new", "New workflow tab");
        if presp.hovered() {
            p.rect_filled(plus, cr(6.0), pal().border);
        }
        icons::paint(&p, Icon::Plus, plus.center(), 14.0, pal().muted);
        let new_tab = presp.on_hover_text("New workflow tab (Ctrl/Cmd+N)").clicked();

        // Whether the workflow in front is saved, when there is room for the words
        let saving = self.last_edit.is_some();
        let (label, colour) = match (saving, self.unsaved) {
            (true, _) => ("Editing…", pal().muted),
            (false, true) => ("Unsaved changes", pal().amber_text),
            (false, false) => ("All changes saved", pal().muted),
        };
        if plus.right() + 16.0 + 24.0 + measure(&p, label, 12.0, false) + 14.0 <= actions_left {
            let words = text(&p, pos2(actions_left - 14.0, cy), Align2::RIGHT_CENTER, label, 12.0, W::Regular, false, colour);
            icons::paint(&p, Icon::Cloud, pos2(words.left() - 8.0 - 9.0, cy), 18.0, if saving { pal().primary } else { pal().muted });
        }

        let mut ax = actions_left;
        for a in &actions {
            let rect = Rect::from_min_size(pos2(ax, cy - 15.0), vec2(a.width, 30.0));
            ax += a.width + 6.0;
            let resp = button(ui, rect, a.id, a.label);
            p.rect_filled(rect, cr(7.0), if resp.hovered() { pal().panel } else { pal().surface });
            p.rect_stroke(rect, cr(7.0), Stroke::new(1.0, pal().border), StrokeKind::Inside);
            icons::paint(&p, a.icon, pos2(rect.left() + if icons_only { 16.0 } else { 17.0 }, cy), 15.0, pal().ink);
            if !icons_only {
                text(&p, pos2(rect.left() + 30.0, cy), Align2::LEFT_CENTER, a.label, 12.0, W::Semi, false, pal().ink);
            }
            if a.menu {
                let c = pos2(rect.right() - 10.0, cy);
                p.add(egui::Shape::line(vec![c + vec2(-3.0, -1.5), c + vec2(0.0, 1.5), c + vec2(3.0, -1.5)], Stroke::new(1.2, pal().muted)));
            }
            match a.id {
                "new" => {
                    if resp.on_hover_text("Start a workflow, in a project folder you choose (Ctrl/Cmd+N)").clicked() {
                        self.open_new_dialog();
                    }
                }
                "import" => {
                    if resp.on_hover_text("Open a project folder, a Graphelier workflow (.json) or LangGraph Python (.py) (Ctrl/Cmd+O, Shift for a folder, or drop it)").clicked() {
                        self.offer_examples(now);
                        self.toggle_menu(crate::folder::Menu::Open, rect);
                    }
                }
                "save" => {
                    let tip = match (&self.folder, &self.project_path) {
                        (Some(f), _) => format!("Save to the project folder {} (Ctrl/Cmd+S; Shift to choose another folder)", f.dir.display()),
                        (None, Some(path)) => format!("Save to {} (Ctrl/Cmd+S)", path.display()),
                        (None, None) => "Save this workflow as a project folder (Ctrl/Cmd+S)".to_string(),
                    };
                    if resp.on_hover_text(tip).clicked() {
                        self.save_project(false, now);
                    }
                }
                "export" => {
                    let tip = if self.graph.provenance.is_some() {
                        "Export LangGraph code next to the imported file (a .graphelier.py copy; the original is never overwritten)"
                    } else {
                        "Export a runner project for CI (a folder with the workflow and its runner), or a LangGraph Python module"
                    };
                    if resp.on_hover_text(tip).clicked() {
                        self.toggle_menu(crate::folder::Menu::Export, rect);
                    }
                }
                _ => {
                    if resp.on_hover_text("Settings (Ctrl/Cmd+,)").clicked() {
                        open_settings = true;
                    }
                }
            }
        }

        if close_settings {
            self.close_settings();
        } else if open_settings {
            self.open_settings(None);
        } else if let Some(i) = close {
            self.request_close(i);
        } else if let Some(i) = switch {
            self.switch_to(i);
        } else if let Some((from, to)) = moved {
            self.move_doc(from, to);
        } else if new_tab {
            self.new_workflow(now);
        }
    }

    /// The second row: the views of the workflow in front and, at the right, what a run needs. In Settings it says only
    /// where you are.
    pub fn tabs_ui(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter_at(r);
        let now = ui.input(|i| i.time);
        p.rect_filled(r, 0.0, pal().panel);
        border_line(&p, r.left_bottom(), r.right_bottom());
        let cy = r.center().y;

        if self.settings_tab.active {
            // Settings is not a workflow: no views and no run controls.
            icons::paint(&p, Icon::Gear, pos2(r.left() + ROW_PAD + 8.0, cy), 16.0, pal().primary);
            let title = text(&p, pos2(r.left() + ROW_PAD + 26.0, cy), Align2::LEFT_CENTER, "Settings", 13.0, W::Semi, false, pal().ink);
            text(&p, pos2(title.right() + 24.0, cy), Align2::LEFT_CENTER, "Changes apply at once and are kept on this computer.", 11.5, W::Regular, false, pal().muted);
            return;
        }

        let viewer = self.rundash.active;
        let run_marked = self.run.status != crate::runview::RunStatus::Idle;
        let inspector_button = !viewer && !self.inspector_open && self.tab == Tab::Graph;
        // When both sides do not fit, words give way one step at a time: "Runs with", the words "Run viewer", then "workflow".
        let view_width = |v: &View, tight: u8| {
            let mark = if v.tab == Some(Tab::RunHistory) && run_marked { 16.0 } else { 0.0 };
            if v.tab.is_none() && tight >= 2 {
                32.0
            } else {
                11.0 + 16.0 + 7.0 + measure(&p, v.label, 12.0, false) + 11.0 + mark
            }
        };
        let views_width = |tight: u8| VIEWS.iter().map(|v| view_width(v, tight) + 6.0).sum::<f32>();
        let mut tight = 0;
        let mut bar = (!viewer).then(|| self.run_bar(ui, &p, tight));
        while tight < 3 && ROW_PAD + views_width(tight) + bar.as_ref().map_or(0.0, |b| b.width() + if inspector_button { 40.0 } else { 0.0 }) + ROW_PAD > r.width() {
            tight += 1;
            bar = (!viewer).then(|| self.run_bar(ui, &p, tight));
        }

        let mut x = r.left() + ROW_PAD;
        for v in &VIEWS {
            let rect = Rect::from_min_size(pos2(x, cy - 16.0), vec2(view_width(v, tight), 32.0));
            let active = match v.tab {
                Some(tab) => !viewer && self.tab == tab,
                None => viewer,
            };
            let state = (v.tab == Some(Tab::RunHistory) && run_marked).then(|| crate::runlog::status_line(&self.run, now));
            let spoken = state.as_ref().map_or_else(|| v.label.to_string(), |s| format!("{}: {s}", v.label));
            let resp = tab_button(ui, rect, v.label, &spoken, active);
            if active {
                p.rect_filled(rect, cr(6.0), pal().primary_soft);
            } else if resp.hovered() {
                p.rect_filled(rect, cr(6.0), pal().surface);
            }
            let col = if active { pal().primary } else { pal().muted };
            let icon_only = v.tab.is_none() && tight >= 2;
            icons::paint(&p, v.icon, pos2(rect.left() + if icon_only { 16.0 } else { 19.0 }, cy), 16.0, col);
            if !icon_only {
                text(&p, pos2(rect.left() + 34.0, cy), Align2::LEFT_CENTER, v.label, 12.0, W::Semi, false, col);
            }
            let clicked = resp.clicked();
            match v.tab {
                Some(tab) => {
                    if clicked {
                        self.tab = tab;
                        self.rundash.active = false;
                    }
                    if let Some(state) = state {
                        crate::runlog::tab_dot(&p, pos2(rect.right() - 11.0, cy), &self.run, now);
                        resp.on_hover_text(state);
                    }
                }
                None => {
                    if resp.on_hover_text("Run viewer: overview of a run (Ctrl/Cmd+Shift+R)").clicked() {
                        self.open_rundash();
                    }
                }
            }
            x += rect.width() + 6.0;
        }

        let Some(bar) = bar else { return };
        let right = r.right() - ROW_PAD;
        // Re-open the inspector when it has been collapsed.
        if inspector_button {
            let b = Rect::from_center_size(pos2(right - bar.width() - 24.0, cy), vec2(28.0, 28.0));
            let resp = button(ui, b, "open_inspector", "Show inspector");
            if resp.hovered() {
                p.rect_filled(b, cr(6.0), pal().surface);
            }
            icons::paint(&p, Icon::SidebarRight, b.center(), 16.0, pal().muted);
            if resp.on_hover_text("Show inspector").clicked() {
                self.set_panel(false, true, now);
            }
        }
        self.run_controls(ui, r, bar, right, now);
    }

    /// The parts of the run controls and how wide each is. `tight` drops words to save room.
    fn run_bar(&self, ui: &Ui, p: &egui::Painter, tight: u8) -> RunBar {
        let active = self.run.active();
        let pid = self.profile_id();
        let pname = self.config.profile(&pid).map(|p| p.name.clone()).unwrap_or_default();
        let gaps = if self.run.mock { 0 } else { self.config.gaps(&pid).len() };
        let profile = if gaps > 0 { format!("{pname} · {gaps} not set") } else { pname };
        let waiting = self.run.status == crate::runview::RunStatus::Waiting && !self.run.paused;
        let step = |id: &'static str, label: &'static str, tip: &'static str| (id, label, tip, 24.0 + measure(p, label, 12.0, false));
        let mut steps = vec![];
        if active && self.run.controls {
            if self.run.paused {
                steps.push(step("run_step", "Step", "Run one step, then pause again"));
                steps.push(step("run_continue", "Continue", "Let the run go on"));
            } else if self.run.status == crate::runview::RunStatus::Running && !self.run.pause_asked {
                steps.push(step("run_pause", "Pause", "Hold the run before its next step (a node that is running now finishes first)"));
            }
        }
        let run_label = if active { "Stop" } else if tight >= 3 { "Run" } else { "Run workflow" };
        RunBar {
            reply: waiting.then(|| 24.0 + measure(p, "Needs your reply", 12.0, false)),
            purpose: (tight == 0).then(|| measure(p, "Runs with", 12.0, false)),
            profile_w: (measure(p, &profile, 12.0, false) + 44.0).clamp(96.0, 230.0),
            profile,
            gaps,
            switch_w: crate::runlog::mode_switch_width(ui),
            steps,
            run_w: 48.0 + measure(p, run_label, 12.0, false),
            run_label,
        }
    }

    /// The "Needs your reply" notice, the profile, the Mock | Live switch and Pause / Step / Continue and Run / Stop,
    /// ending at `right`.
    fn run_controls(&mut self, ui: &mut Ui, r: Rect, bar: RunBar, right: f32, now: f64) {
        let p = ui.painter_at(r);
        let cy = r.center().y;
        let active = self.run.active();
        let mut x = right - bar.width();

        // A run that waits for an answer is blocked on the user, so it is said in words; click to see it.
        if let Some(w) = bar.reply {
            let pill = Rect::from_min_size(pos2(x, cy - 14.0), vec2(w, 28.0));
            x += w + 8.0;
            let resp = button(ui, pill, "run_status", "Needs your reply");
            if resp.hovered() {
                p.rect_filled(pill, cr(7.0), pal().surface);
            }
            text(&p, pill.center(), Align2::CENTER_CENTER, "Needs your reply", 12.0, W::Semi, false, pal().amber_text);
            if resp.on_hover_text("Show the run").clicked() {
                self.tab = Tab::RunHistory;
            }
        }

        // The profile this tab runs with, with its purpose next to the chip
        if let Some(w) = bar.purpose {
            text(&p, pos2(x, cy), Align2::LEFT_CENTER, "Runs with", 12.0, W::Medium, false, pal().muted);
            x += w + 8.0;
        }
        let pr = Rect::from_min_size(pos2(x, cy - 14.0), vec2(bar.profile_w, 28.0));
        x += bar.profile_w + 10.0;
        let pid = self.profile_id();
        let tip = format!(
            "The profile this tab runs with: the set of values a local run gets — keys, model names, Mock or Live, a Python. \
             A workflow's own values always win over the profile. \"{} not set\" counts the required values this profile has not set yet.",
            bar.gaps
        );
        let mut pchild = ui.new_child(egui::UiBuilder::new().max_rect(pr).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let mut chosen: Option<String> = None;
        let mut manage = false;
        pchild.visuals_mut().override_text_color = Some(if bar.gaps > 0 { pal().danger } else { pal().ink });
        let chip = egui::ComboBox::from_id_salt("profile_chip").selected_text(egui::RichText::new(&bar.profile).size(12.0)).width(bar.profile_w - 24.0).show_ui(&mut pchild, |ui| {
            for pr in &self.config.profiles {
                if ui.selectable_label(pr.id == pid, &pr.name).clicked() {
                    chosen = Some(pr.id.clone());
                }
            }
            ui.separator();
            if ui.selectable_label(false, "Manage profiles…").clicked() {
                manage = true;
            }
        });
        chip.response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, format!("Runs with profile {}", bar.profile)));
        chip.response.on_hover_text(&tip);
        if let Some(id) = chosen {
            self.select_profile(&id, now);
        }
        if manage {
            self.open_settings(Some(crate::settings_tab::Page::Profiles));
        }

        // Mock | Live
        let sw = Rect::from_min_size(pos2(x, cy - 14.0), vec2(bar.switch_w, 28.0));
        x += bar.switch_w + 12.0;
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(sw).layout(egui::Layout::left_to_right(egui::Align::Center)));
        if crate::runlog::mode_switch(&mut child, &mut self.run.mock) {
            self.remember_prefs(now);
        }

        // Pause (a running workflow), Step and Continue (a paused one)
        for (id, label, tip, w) in bar.steps {
            let b = Rect::from_min_size(pos2(x, cy - 14.0), vec2(w, 28.0));
            x += w + 8.0;
            let resp = button(ui, b, id, label);
            p.rect_filled(b, cr(7.0), if resp.hovered() { pal().primary_soft } else { pal().panel });
            p.rect_stroke(b, cr(7.0), Stroke::new(1.0, if resp.hovered() { pal().primary } else { pal().border }), StrokeKind::Inside);
            text(&p, b.center(), Align2::CENTER_CENTER, label, 12.0, W::Semi, false, if resp.hovered() { pal().primary } else { pal().ink });
            if resp.on_hover_text(tip).clicked() {
                match id {
                    "run_step" => self.run.go_on(true, now),
                    "run_continue" => self.run.go_on(false, now),
                    _ => self.run.pause_now(now),
                }
            }
        }

        // Run / Stop. Where the Run tab's box has its own Send, that is the filled button and this one is outlined.
        let second = !active && self.tab == Tab::RunHistory && !self.run.input_open;
        let tip = match (active, second) {
            (true, _) => "Stop the run now",
            (false, true) => "Run with the input state, not with what is typed in the box (Ctrl/Cmd+Enter)",
            (false, false) => "Generate the Python and run it (Ctrl/Cmd+Enter)",
        };
        let btn = Rect::from_min_size(pos2(x, cy - 16.0), vec2(bar.run_w, 32.0));
        let resp = button(ui, btn, "run", bar.run_label);
        let (fill, ink) = match (active, second) {
            (true, _) => (if resp.hovered() { pal().danger_hover } else { pal().danger_fill }, ON_ACCENT),
            (false, true) => (if resp.hovered() { pal().primary_soft } else { pal().panel }, pal().primary),
            (false, false) => (if resp.hovered() { pal().accent_hover } else { pal().accent_fill }, ON_ACCENT),
        };
        p.rect_filled(btn, cr(7.0), fill);
        if second {
            p.rect_stroke(btn, cr(7.0), Stroke::new(1.0, pal().primary), StrokeKind::Inside);
        }
        icons::paint(&p, if active { Icon::Stop } else { Icon::Play }, pos2(btn.left() + 19.0, cy), 15.0, ink);
        text(&p, pos2(btn.left() + 34.0, cy), Align2::LEFT_CENTER, bar.run_label, 12.0, W::Semi, false, ink);
        if resp.on_hover_text(tip).clicked() {
            if active {
                self.stop_run(now);
            } else {
                self.start_run(now);
            }
        }
    }

    /// The problems above the status bar, one button each: a click goes to where the problem is.
    fn issue_list_ui(&mut self, ui: &mut Ui, anchor: Rect, found: &[(Place, String)]) {
        let width = 440.0_f32.min(ui.ctx().content_rect().width() - 24.0);
        let mut picked = None;
        let area = egui::Area::new(egui::Id::unique("issue_list"))
            .order(egui::Order::Foreground)
            .pivot(Align2::LEFT_BOTTOM)
            .fixed_pos(pos2(anchor.left(), anchor.top() - 4.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).fill(pal().panel).stroke(Stroke::new(1.0, pal().border)).corner_radius(cr(10.0)).inner_margin(6).show(ui, |ui| {
                    ui.set_width(width - 12.0);
                    // the minimum keeps the list from staying the height it had when there were fewer problems
                    egui::ScrollArea::vertical().max_height(300.0).min_scrolled_height(300.0).show(ui, |ui| {
                        ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| {
                            for (place, message) in found {
                                if ui.selectable_label(false, egui::RichText::new(message).size(12.0).color(pal().ink)).clicked() {
                                    picked = Some(*place);
                                }
                            }
                        });
                    });
                });
            });
        let outside = ui.input(|i| i.pointer.any_click() && i.pointer.interact_pos().is_some_and(|p| !area.response.rect.contains(p) && !anchor.contains(p)));
        if outside || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.issue_list = false;
        }
        if let Some(place) = picked {
            self.go_to_problem(place);
        }
    }

    /// Shows the place a problem is about: its node, selected and in the middle of the canvas, or the workflow's settings.
    fn go_to_problem(&mut self, place: Place) {
        self.issue_list = false;
        match place {
            Place::Node(id) => {
                self.tab = Tab::Graph;
                self.show_node(id);
            }
            Place::Graph => self.tab = Tab::Graph,
            Place::Workflow(part) => {
                self.tab = Tab::StateSchema;
                self.state_page = crate::settings_view::StatePage::of(part);
            }
        }
    }

    pub fn status_ui(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter_at(r);
        p.rect_filled(r, 0.0, pal().surface);
        border_line(&p, r.left_top(), r.right_top());
        let cy = r.center().y;

        if self.rundash.active || self.settings_tab.active || self.tab == Tab::RunHistory {
            self.issue_list = false; // the list belongs to the tabs that show the count
        }
        if self.rundash.active {
            text(&p, pos2(r.left() + 18.0, cy), Align2::LEFT_CENTER, "Times are shown in UTC. Saved runs are read from the project's hidden .graphelier or .relay folder.", 11.0, W::Medium, false, pal().muted);
            return;
        }
        if self.settings_tab.active {
            let msg = match crate::config::settings_path() {
                Some(path) => format!("Settings are kept in {} (readable only by you)", path.display()),
                None => "No settings folder on this system: settings are not kept".to_string(),
            };
            text(&p, pos2(r.left() + 18.0, cy), Align2::LEFT_CENTER, &msg, 11.0, W::Medium, true, pal().muted);
            return;
        }
        // The canvas figures belong to the other tabs; the Run tab says how a run is going on its own tab and tiles.
        if self.tab != Tab::RunHistory {
            let found = self.reported_problems();
            let valid = found.is_empty();
            // a workflow nothing was done to is neither valid nor wrong yet: nothing is said about it
            let silent = valid && self.untouched();
            let mut x = r.left() + 18.0;
            let (icon, label, color) = if valid {
                (Icon::Check, "Graph valid".to_string(), pal().success)
            } else {
                let n = found.len();
                (Icon::Alert, format!("{} issue{}", n, if n == 1 { "" } else { "s" }), pal().danger)
            };
            if silent {
                self.issue_list = false;
            } else {
                icons::paint(&p, icon, pos2(x + 7.0, cy), 14.0, color);
                let t = text(&p, pos2(x + 24.0, cy), Align2::LEFT_CENTER, &label, 11.0, W::Semi, false, color);
                x = t.right() + 10.0;
                if valid {
                    self.issue_list = false;
                } else {
                    let count = Rect::from_min_max(pos2(r.left() + 12.0, r.top() + 3.0), pos2(t.right() + 6.0, r.bottom() - 3.0));
                    let resp = button(ui, count, "issues", &label).on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.clicked() {
                        self.issue_list = !self.issue_list;
                    } else if !self.issue_list {
                        resp.on_hover_text("Show what is wrong, and go to it");
                    }
                    if self.issue_list {
                        self.issue_list_ui(ui, count, &found);
                    }
                }
            }
            for (i, part) in [format!("{} nodes", self.graph.nodes.len()), format!("{} edges", self.graph.edges.len())].into_iter().enumerate() {
                if i > 0 || !silent {
                    let d = text(&p, pos2(x, cy), Align2::LEFT_CENTER, "·", 11.0, W::Medium, false, pal().dot_sep);
                    x = d.right() + 10.0;
                }
                let t = text(&p, pos2(x, cy), Align2::LEFT_CENTER, &part, 11.0, W::Medium, true, pal().muted);
                x = t.right() + 10.0;
            }
        }

        // Right: grid / snap / keyboard shortcuts
        let kb = Rect::from_center_size(pos2(r.right() - 18.0 - 8.5, cy), vec2(20.0, 20.0));
        icons::paint(&p, Icon::Keyboard, kb.center(), 17.0, pal().muted);
        ui.interact(kb, ui.scope_id().with("kbd"), egui::Sense::hover()).on_hover_text(
            "V select · H pan · C connect · A add node\n/ search library · Del delete\nCtrl/Cmd: N new · O open · S save · Enter run\nCtrl+scroll zoom · scroll pan",
        );
        let mut free = kb.left() - 14.0;
        match self.tab {
            // Grid and snap belong to the canvas only.
            Tab::Graph => {
                let snap_label = if self.config.snap { "Snap on" } else { "Snap off" };
                let snap_r = text(&p, pos2(kb.left() - 8.0 - 9.0, cy), Align2::RIGHT_CENTER, snap_label, 11.0, W::Medium, true, pal().muted);
                let resp = button(ui, snap_r.expand2(vec2(4.0, 6.0)), "snap", snap_label);
                if resp.on_hover_text("Put blocks on the grid when they are dragged, added or pasted").clicked() {
                    self.config.snap = !self.config.snap;
                    if let Err(e) = crate::config::save(&self.config) {
                        let now = ui.input(|i| i.time);
                        self.show_toast(format!("Couldn't remember the snap setting: {e}"), now);
                    }
                }
                free = text(&p, pos2(snap_r.left() - 17.0, cy), Align2::RIGHT_CENTER, "Grid: 16 px", 11.0, W::Medium, true, pal().muted).left() - 17.0;
            }
            Tab::RunHistory => {
                let (label, color) = if self.run.mock { ("Mock model", pal().muted) } else { ("Live models", pal().amber_text) };
                free = text(&p, pos2(kb.left() - 14.0, cy), Align2::RIGHT_CENTER, label, 11.0, W::Semi, false, color).left() - 17.0;
            }
            Tab::StateSchema => {}
        }
        if let Some(version) = self.update_installed().or(self.update_found()) {
            let label = if self.update_installed().is_some() { format!("Restart to use Graphelier {version}") } else { format!("Graphelier {version} is available") };
            let r = text(&p, pos2(free, cy), Align2::RIGHT_CENTER, &label, 11.0, W::Semi, false, pal().primary);
            if button(ui, r.expand2(vec2(4.0, 6.0)), "update_available", &label).on_hover_text("Show it in Settings > General").clicked() {
                self.open_settings(Some(crate::settings_tab::Page::General));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::version_label;

    #[test]
    fn the_workflows_own_version_is_shown_with_a_v_before_a_number() {
        assert_eq!(version_label("1.2.0").as_deref(), Some("v1.2.0"));
        assert_eq!(version_label(" v2 ").as_deref(), Some("v2"), "no second v");
        assert_eq!(version_label("beta").as_deref(), Some("beta"));
        assert_eq!(version_label("  "), None, "no version, nothing shown");
        assert_eq!(version_label("2026.12.26-nightly").as_deref(), Some("v2026.12.26-nig…"));
    }
}
