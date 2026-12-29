//! Project bar, workspace tabs and status bar.

use egui::{pos2, vec2, Align2, Rect, Stroke, StrokeKind, Ui};

use crate::app::{border_line, button, App, Tab};
use crate::icons::{self, Icon};
use crate::theme::*;

/// What the version chip says: the workflow's version with a "v" before a number ("1.2.0" -> "v1.2.0"), shortened when it
/// is too long for the bar. `None` (no chip) when the workflow has no version.
fn version_label(version: &str) -> Option<String> {
    const MAX: usize = 16;
    let v = version.trim();
    let first = v.chars().next()?;
    let label = if first.is_ascii_digit() { format!("v{v}") } else { v.to_string() };
    Some(if label.chars().count() > MAX { label.chars().take(MAX - 1).chain(['…']).collect() } else { label })
}

impl App {
    pub fn topbar_ui(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter_at(r);
        let now = ui.input(|i| i.time);
        p.rect_filled(r, 0.0, pal().panel);
        border_line(&p, r.left_bottom(), r.right_bottom());
        let cy = r.center().y;

        // Identity: mark, wordmark, breadcrumb, version chip
        let mark = Rect::from_center_size(pos2(r.left() + 22.0 + 16.5, cy), vec2(33.0, 33.0));
        if let Some(logo) = crate::appicon::logo(ui.ctx(), ui.ctx().theme() == egui::Theme::Dark) {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            p.image(logo.id(), mark, uv, egui::Color32::WHITE);
        }
        let word = text(&p, pos2(r.left() + 67.0, cy), Align2::LEFT_CENTER, "graphelier", 22.0, W::Bold, false, pal().ink);
        let slash = text(&p, pos2(word.right() + 9.0, cy), Align2::LEFT_CENTER, "/", 19.0, W::Regular, false, pal().faint).left();
        // a small window with large text has no room for the whole breadcrumb next to the state of the file
        let whole = r.width() >= 1100.0;
        if whole {
            text(&p, pos2(slash + 19.0, cy), Align2::LEFT_CENTER, "Workspaces", 13.0, W::Medium, false, pal().muted);
            icons::paint(&p, Icon::Breadcrumb, pos2(slash + 114.5, cy), 13.0, pal().faint);
        }
        let ws = text(&p, pos2(slash + if whole { 133.0 } else { 19.0 }, cy), Align2::LEFT_CENTER, &self.workspace.clone(), 13.0, W::Semi, false, pal().ink);
        if let Some(version) = version_label(&self.graph.settings.version) {
            let vw = measure(&p, &version, 10.0, true) + 14.0;
            let chip = Rect::from_min_size(pos2(ws.right() + 12.0, cy - 11.0), vec2(vw, 22.0));
            p.rect_filled(chip, cr(5.0), pal().surface);
            p.rect_stroke(chip, cr(5.0), Stroke::new(1.0, pal().border), StrokeKind::Inside);
            text(&p, chip.center(), Align2::CENTER_CENTER, &version, 10.0, W::Medium, true, pal().muted);
        }

        // Actions (right aligned): New · Open · Save · Export. Run / Stop live in the tab row: they belong to every tab.
        let exp = Rect::from_min_size(pos2(r.right() - 22.0 - 87.0, cy - 17.0), vec2(87.0, 34.0));
        let save = Rect::from_min_size(pos2(exp.left() - 8.0 - 80.0, cy - 17.0), vec2(80.0, 34.0));
        let imp = Rect::from_min_size(pos2(save.left() - 8.0 - 80.0, cy - 17.0), vec2(80.0, 34.0));
        let new = Rect::from_min_size(pos2(imp.left() - 8.0 - 76.0, cy - 17.0), vec2(76.0, 34.0));
        let div_x = new.left() - 9.0;

        let saving = self.last_edit.is_some();
        let label = if saving {
            "Editing…"
        } else if self.unsaved {
            "Unsaved changes"
        } else {
            "All changes saved"
        };
        let tr = text(&p, pos2(div_x - 8.0, cy), Align2::RIGHT_CENTER, label, 12.0, W::Regular, false, if self.unsaved && !saving { pal().glyph_amber } else { pal().muted });
        icons::paint(&p, Icon::Cloud, pos2(tr.left() - 8.0 - 9.0, cy), 18.0, if saving { pal().primary } else { pal().muted });
        p.line_segment([pos2(div_x, cy - 10.5), pos2(div_x, cy + 10.5)], Stroke::new(1.0, pal().divider));

        let ghost = |ui: &mut Ui, rect: Rect, id: &str, icon: Icon, label: &str, tip: &str| -> bool {
            let resp = button(ui, rect, id);
            if resp.hovered() {
                p.rect_filled(rect, cr(7.0), pal().surface);
            }
            p.rect_stroke(rect, cr(7.0), Stroke::new(1.0, pal().border), StrokeKind::Inside);
            icons::paint(&p, icon, pos2(rect.left() + 12.0 + 7.5, cy), 15.0, pal().ink);
            text(&p, pos2(rect.left() + 12.0 + 15.0 + 7.0, cy), Align2::LEFT_CENTER, label, 12.0, W::Semi, false, pal().ink);
            resp.on_hover_text(tip).clicked()
        };
        if ghost(ui, new, "new", Icon::Plus, "New", "Start a workflow, in a project folder you choose (Ctrl/Cmd+N)") {
            self.open_new_dialog();
        }
        for r in [imp, exp] {
            let c = pos2(r.right() - 10.0, cy);
            p.add(egui::Shape::line(vec![c + vec2(-3.0, -1.5), c + vec2(0.0, 1.5), c + vec2(3.0, -1.5)], Stroke::new(1.2, pal().muted)));
        }
        if ghost(ui, imp, "import", Icon::Import, "Open", "Open a project folder, a Graphelier workflow (.json) or LangGraph Python (.py) (Ctrl/Cmd+O, Shift for a folder, or drop it)") {
            self.offer_examples(now);
            self.toggle_menu(crate::folder::Menu::Open, imp);
        }
        let save_tip = match (&self.folder, &self.project_path) {
            (Some(f), _) => format!("Save to the project folder {} (Ctrl/Cmd+S; Shift to choose another folder)", f.dir.display()),
            (None, Some(path)) => format!("Save to {} (Ctrl/Cmd+S)", path.display()),
            (None, None) => "Save this workflow as a project folder (Ctrl/Cmd+S)".to_string(),
        };
        if ghost(ui, save, "save", Icon::Database, "Save", &save_tip) {
            self.save_project(false, now);
        }
        let exp_tip = if self.graph.provenance.is_some() {
            "Export LangGraph code next to the imported file (a .graphelier.py copy; the original is never overwritten)"
        } else {
            "Export a runner project for CI (a folder with the workflow and its runner), or a LangGraph Python module"
        };
        if ghost(ui, exp, "export", Icon::Export, "Export", exp_tip) {
            self.toggle_menu(crate::folder::Menu::Export, exp);
        }
    }

    pub fn tabs_ui(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter_at(r);
        let now = ui.input(|i| i.time);
        p.rect_filled(r, 0.0, pal().panel);
        border_line(&p, r.left_bottom(), r.right_bottom());
        let cy = r.center().y;

        if self.rundash.active {
            icons::paint(&p, Icon::Chart, pos2(r.left() + 22.0 + 8.0, cy), 16.0, pal().primary);
            text(&p, pos2(r.left() + 22.0 + 26.0, cy), Align2::LEFT_CENTER, "Run viewer", 13.0, W::Semi, false, pal().ink);
            text(&p, pos2(r.left() + 22.0 + 114.0, cy), Align2::LEFT_CENTER, "An overview of one run: the one going now, or a saved one.", 11.5, W::Regular, false, pal().muted);
            return;
        }
        if self.settings_tab.active {
            // Settings is not a workflow: no Graph / State / Run tabs and no run controls, only where you are.
            icons::paint(&p, Icon::Gear, pos2(r.left() + 22.0 + 8.0, cy), 16.0, pal().primary);
            text(&p, pos2(r.left() + 22.0 + 26.0, cy), Align2::LEFT_CENTER, "Settings", 13.0, W::Semi, false, pal().ink);
            text(&p, pos2(r.left() + 22.0 + 100.0, cy), Align2::LEFT_CENTER, "Changes apply at once and are kept on this computer.", 11.5, W::Regular, false, pal().muted);
            return;
        }

        let items = [
            (Tab::Graph, Icon::Graph, "Graph", 81.0),
            (Tab::StateSchema, Icon::Braces, "State & tools", 125.0),
            (Tab::RunHistory, Icon::History, "Run", 80.0),
        ];
        let mut x = r.left() + 22.0;
        for (tab, icon, label, w) in items {
            let rect = Rect::from_min_size(pos2(x, cy - 16.0), vec2(w, 32.0));
            let resp = button(ui, rect, label);
            let active = self.tab == tab;
            if active {
                p.rect_filled(rect, cr(6.0), pal().primary_soft);
            } else if resp.hovered() {
                p.rect_filled(rect, cr(6.0), pal().surface);
            }
            let col = if active { pal().primary } else { pal().muted };
            icons::paint(&p, icon, pos2(rect.left() + 11.0 + 8.0, cy), 16.0, col);
            text(&p, pos2(rect.left() + 11.0 + 16.0 + 7.0, cy), Align2::LEFT_CENTER, label, 12.0, W::Semi, false, col);
            if resp.clicked() {
                self.tab = tab;
            }
            if tab == Tab::RunHistory && self.run.status != crate::runview::RunStatus::Idle {
                crate::runlog::tab_dot(&p, pos2(rect.right() - 14.0, cy - 6.0), &self.run, now);
                resp.on_hover_text(crate::runlog::status_line(&self.run, now));
            }
            x += w + 9.0;
        }

        // Run controls, right aligned, on every tab: [status] [Mock | Live] [Run workflow | Stop]
        let mut left = self.run_controls(ui, r, now);
        // Framework badge: only when there is room beside the tabs
        let tabs_end = x;
        let chip = Rect::from_min_size(pos2(left - 16.0 - 143.0, cy - 13.5), vec2(99.0, 27.0));
        if chip.left() > tabs_end + 40.0 {
            p.rect_filled(chip, cr(6.0), pal().surface);
            p.rect_stroke(chip, cr(6.0), Stroke::new(1.0, pal().border), StrokeKind::Inside);
            icons::paint(&p, Icon::FrameworkGraph, pos2(chip.left() + 9.0 + 7.0, cy), 14.0, pal().primary);
            text(&p, pos2(chip.left() + 9.0 + 14.0 + 6.0, cy), Align2::LEFT_CENTER, "LangGraph", 11.0, W::Semi, false, pal().ink);
            text(&p, pos2(chip.right() + 8.0, cy), Align2::LEFT_CENTER, "Python", 11.0, W::Medium, true, pal().muted);
            ui.interact(chip, ui.scope_id().with("framework"), egui::Sense::hover()).on_hover_text("Export target: LangGraph (Python)");
            left = chip.left();
        }

        // Re-open the inspector when it has been collapsed.
        if !self.inspector_open && self.tab == Tab::Graph {
            let b = Rect::from_center_size(pos2(left - 24.0, cy), vec2(28.0, 28.0));
            let resp = button(ui, b, "open_inspector");
            if resp.hovered() {
                p.rect_filled(b, cr(6.0), pal().surface);
            }
            icons::paint(&p, Icon::SidebarRight, b.center(), 16.0, pal().muted);
            if resp.on_hover_text("Show inspector").clicked() {
                self.set_panel(false, true, now);
            }
        }
    }

    /// The "Needs your reply" notice, the Mock | Live switch and Run / Stop, at the right end of the tab row. Returns the x of its left edge.
    fn run_controls(&mut self, ui: &mut Ui, r: Rect, now: f64) -> f32 {
        let p = ui.painter_at(r);
        let cy = r.center().y;
        let active = self.run.active();
        let mut right = r.right() - 22.0;

        // Run / Stop
        let (w, label, tip) = if active { (92.0, "Stop", "Stop the run now") } else { (132.0, "Run workflow", "Generate the Python and run it (Ctrl/Cmd+Enter)") };
        let btn = Rect::from_min_size(pos2(right - w, cy - 16.0), vec2(w, 32.0));
        let resp = button(ui, btn, "run");
        let fill = if active { if resp.hovered() { pal().danger_hover } else { pal().danger_fill } } else if resp.hovered() { pal().accent_hover } else { pal().accent_fill };
        p.rect_filled(btn, cr(7.0), fill);
        icons::paint(&p, if active { Icon::Stop } else { Icon::Play }, pos2(btn.left() + 12.0 + 7.5, cy), 15.0, ON_ACCENT);
        text(&p, pos2(btn.left() + 12.0 + 15.0 + 7.0, cy), Align2::LEFT_CENTER, label, 12.0, W::Semi, false, ON_ACCENT);
        if resp.on_hover_text(tip).clicked() {
            if active {
                self.stop_run(now);
            } else {
                self.start_run(now);
            }
        }
        right = btn.left() - 12.0;

        // Pause (a running workflow), Step and Continue (a paused one)
        if active && self.run.controls {
            let held = self.run.paused;
            let put = |ui: &mut Ui, right: &mut f32, id: &str, label: &str, tip: &str| -> bool {
                let w = 12.0 + measure(&p, label, 12.0, false) + 12.0;
                let b = Rect::from_min_size(pos2(*right - w, cy - 14.0), vec2(w, 28.0));
                let resp = button(ui, b, id);
                p.rect_filled(b, cr(7.0), if resp.hovered() { pal().primary_soft } else { pal().panel });
                p.rect_stroke(b, cr(7.0), Stroke::new(1.0, if resp.hovered() { pal().primary } else { pal().border }), StrokeKind::Inside);
                text(&p, b.center(), Align2::CENTER_CENTER, label, 12.0, W::Semi, false, if resp.hovered() { pal().primary } else { pal().ink });
                *right = b.left() - 8.0;
                resp.on_hover_text(tip).clicked()
            };
            if held {
                if put(ui, &mut right, "run_continue", "Continue", "Let the run go on") {
                    self.run.go_on(false, now);
                }
                if put(ui, &mut right, "run_step", "Step", "Run one step, then pause again") {
                    self.run.go_on(true, now);
                }
            } else if self.run.status == crate::runview::RunStatus::Running && !self.run.pause_asked && put(ui, &mut right, "run_pause", "Pause", "Hold the run before its next step (a node that is running now finishes first)") {
                self.run.pause_now(now);
            }
            right -= 4.0;
        }

        // Mock | Live
        let sw = Rect::from_min_max(pos2(right - 118.0, cy - 13.0), pos2(right, cy + 13.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(sw).layout(egui::Layout::right_to_left(egui::Align::Center)));
        if crate::runlog::mode_switch(&mut child, &mut self.run.mock) {
            self.remember_prefs(now);
        }
        right = sw.left() - 10.0;

        // The profile this tab runs with, with its purpose next to the chip
        let pid = self.profile_id();
        let pname = self.config.profile(&pid).map(|p| p.name.clone()).unwrap_or_default();
        let gaps = if self.run.mock { 0 } else { self.config.gaps(&pid).len() };
        let shown = if gaps > 0 { format!("{pname} · {gaps} not set") } else { pname };
        let tip = format!(
            "The profile this tab runs with: the set of values a local run gets — keys, model names, Mock or Live, a Python. \
             A workflow's own values always win over the profile. \"{gaps} not set\" counts the required values this profile has not set yet."
        );
        let pw = (measure(&p, &shown, 12.0, false) + 44.0).clamp(96.0, 230.0);
        let pr = Rect::from_min_max(pos2(right - pw, cy - 13.0), pos2(right, cy + 13.0));
        // The purpose label sits left of the chip, so it reads as belonging to the dropdown.
        let purpose = text(&p, pos2(pr.left() - 8.0, cy), Align2::RIGHT_CENTER, "Runs with", 12.0, W::Medium, false, pal().muted);
        let mut pchild = ui.new_child(egui::UiBuilder::new().max_rect(pr).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let mut chosen: Option<String> = None;
        let mut manage = false;
        pchild.visuals_mut().override_text_color = Some(if gaps > 0 { pal().danger } else { pal().ink });
        let chip = egui::ComboBox::from_id_salt("profile_chip").selected_text(egui::RichText::new(&shown).size(12.0)).width(pw - 24.0).show_ui(&mut pchild, |ui| {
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
        // The label shows the purpose; the chip's tooltip explains the profile and the "not set" count.
        chip.response.on_hover_text(&tip);
        if let Some(id) = chosen {
            self.select_profile(&id, now);
        }
        if manage {
            self.open_settings(Some(crate::settings_tab::Page::Profiles));
        }
        right = purpose.left() - 12.0;

        // A run that waits for an answer is blocked on the user, so it is said in words; click to see it.
        if self.run.status == crate::runview::RunStatus::Waiting && !self.run.paused {
            let label = "Needs your reply";
            let w = measure(&p, label, 12.0, false) + 24.0;
            let pill = Rect::from_min_size(pos2(right - w, cy - 14.0), vec2(w, 28.0));
            let resp = button(ui, pill, "run_status");
            if resp.hovered() {
                p.rect_filled(pill, cr(7.0), pal().surface);
            }
            text(&p, pill.center(), Align2::CENTER_CENTER, label, 12.0, W::Semi, false, pal().amber_text);
            if resp.on_hover_text("Show the run").clicked() {
                self.tab = Tab::RunHistory;
            }
            right = pill.left() - 8.0;
        }
        right
    }

    pub fn status_ui(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter_at(r);
        p.rect_filled(r, 0.0, pal().surface);
        border_line(&p, r.left_top(), r.right_top());
        let cy = r.center().y;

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
            let issues = self.graph.issues();
            let valid = issues.is_empty();
            let (icon, label, color) = if valid {
                (Icon::Check, "Graph valid".to_string(), pal().success)
            } else {
                let n = issues.len();
                (
                    Icon::Alert,
                    format!("{} issue{}", n, if n == 1 { "" } else { "s" }),
                    pal().danger,
                )
            };
            icons::paint(&p, icon, pos2(r.left() + 18.0 + 7.0, cy), 14.0, color);
            let mut x = r.left() + 18.0 + 24.0;
            let t = text(&p, pos2(x, cy), Align2::LEFT_CENTER, &label, 11.0, W::Semi, false, color);
            x = t.right() + 10.0;
            let hover = ui.interact(
                Rect::from_min_max(pos2(r.left() + 18.0, r.top()), pos2(t.right(), r.bottom())),
                ui.scope_id().with("issues"),
                egui::Sense::hover(),
            );
            if !valid {
                hover.on_hover_text(issues.join("\n"));
            }
            for part in [
                format!("{} nodes", self.graph.nodes.len()),
                format!("{} edges", self.graph.edges.len()),
            ] {
                let d = text(&p, pos2(x, cy), Align2::LEFT_CENTER, "·", 11.0, W::Medium, false, pal().dot_sep);
                x = d.right() + 10.0;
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
                let resp = button(ui, snap_r.expand2(vec2(4.0, 6.0)), "snap");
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
            if button(ui, r.expand2(vec2(4.0, 6.0)), "update_available").on_hover_text("Show it in Settings > General").clicked() {
                self.open_settings(Some(crate::settings_tab::Page::General));
            }
        }
    }
}

/// Width of the Settings tab in the document tab row.
const SETTINGS_TAB_W: f32 = 120.0;
/// Width of the Run viewer tab, which sits left of Settings.
const RUNDASH_TAB_W: f32 = 130.0;

impl App {
    /// Document tabs: one per open workflow, with an unsaved / running dot and a close button.
    pub fn doctabs_ui(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter_at(r);
        let now = ui.input(|i| i.time);
        p.rect_filled(r, 0.0, pal().surface);

        let n = self.doc_count();
        let plus_w = 30.0;
        let gap = 4.0;
        let titles: Vec<(String, bool)> = (0..n).map(|i| self.doc_title(i)).collect();
        let mut widths: Vec<f32> = titles.iter().map(|(t, _)| (measure(&p, t, 12.0, false) + 70.0).clamp(120.0, 240.0)).collect();
        let settings_w = if self.settings_tab.open { SETTINGS_TAB_W } else { 30.0 };
        let rundash_w = if self.rundash.open { RUNDASH_TAB_W } else { 30.0 };
        let avail = r.width() - 16.0 - plus_w - 12.0 - settings_w - 8.0 - rundash_w - 12.0;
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
            let mut left = r.left() + 12.0;
            let mut to = 0;
            for (i, w) in widths.iter().enumerate() {
                if i != from && x > left + w / 2.0 {
                    to += 1;
                }
                left += w + gap;
            }
            to
        };
        let mut x = r.left() + 12.0;
        let mut active_span = (0.0, 0.0);
        let top_round = egui::CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 };
        for (i, (title, dirty)) in titles.iter().enumerate() {
            let tab = Rect::from_min_size(pos2(x, r.top() + 6.0), vec2(widths[i], r.height() - 6.0));
            let active = i == self.active && !self.settings_tab.active && !self.rundash.active;
            let resp = ui.interact(tab, ui.scope_id().with(format!("doc_{i}")), egui::Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if let Some(q) = pointer {
                if resp.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                    let to = drop_at(i, q.x);
                    if to != i {
                        // the gap before the tab now at `to`, or after it when moving right
                        let at = r.left() + 12.0 + widths.iter().take(to + usize::from(to > i)).map(|w| w + gap).sum::<f32>() - gap / 2.0;
                        p.line_segment([pos2(at, r.top() + 6.0), pos2(at, r.bottom())], Stroke::new(2.0, pal().primary));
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
            text(&p.with_clip_rect(label_clip.intersect(p.clip_rect())), pos2(tab.left() + 14.0, tab.center().y + 1.0), Align2::LEFT_CENTER, title, 12.0, if active { W::Semi } else { W::Medium }, false, if active { pal().ink } else { pal().muted });

            let close_r = Rect::from_center_size(pos2(tab.right() - 17.0, tab.center().y + 1.0), vec2(20.0, 20.0));
            let running = self.doc_running(i);
            if running || *dirty {
                let c = pos2(close_r.left() - 7.0, close_r.center().y);
                p.circle_filled(c, 3.5, if running { pal().primary } else { pal().glyph_amber });
            }
            let cresp = button(ui, close_r, &format!("doc_close_{i}"));
            if cresp.hovered() {
                p.rect_filled(close_r, cr(5.0), pal().border);
            }
            text(&p, close_r.center(), Align2::CENTER_CENTER, "×", 15.0, W::Medium, false, if cresp.hovered() { pal().ink } else { pal().faint });
            let hover = if running { "Running…".to_string() } else if *dirty { "Unsaved changes".to_string() } else { String::new() };
            let path = if i == self.active { self.project_path.clone() } else { self.docs.get(i).and_then(|d| d.project_path.clone()) };
            let tip = match (path, hover.is_empty()) {
                (Some(p), true) => p.display().to_string(),
                (Some(p), false) => format!("{} · {hover}", p.display()),
                (None, false) => hover,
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

        // The Settings tab (or the button that opens it) at the right end.
        let mut close_settings = false;
        let mut open_settings = false;
        if self.settings_tab.open {
            let tab = Rect::from_min_size(pos2(r.right() - 12.0 - SETTINGS_TAB_W, r.top() + 6.0), vec2(SETTINGS_TAB_W, r.height() - 6.0));
            let active = self.settings_tab.active;
            let resp = button(ui, tab, "settings_tab");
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
            let close_r = Rect::from_center_size(pos2(tab.right() - 17.0, tab.center().y + 1.0), vec2(20.0, 20.0));
            let cresp = button(ui, close_r, "settings_close");
            if cresp.hovered() {
                p.rect_filled(close_r, cr(5.0), pal().border);
            }
            text(&p, close_r.center(), Align2::CENTER_CENTER, "×", 15.0, W::Medium, false, if cresp.hovered() { pal().ink } else { pal().faint });
            if cresp.on_hover_text("Close Settings (Ctrl/Cmd+W)").clicked() || resp.middle_clicked() {
                close_settings = true;
            } else if resp.on_hover_text("Settings (Ctrl/Cmd+,)").clicked() {
                open_settings = true;
            }
        } else {
            let gear = Rect::from_min_size(pos2(r.right() - 12.0 - 30.0, r.top() + 9.0), vec2(30.0, 24.0));
            let gresp = button(ui, gear, "settings_open");
            if gresp.hovered() {
                p.rect_filled(gear, cr(6.0), pal().border);
            }
            icons::paint(&p, Icon::Gear, gear.center(), 15.0, pal().muted);
            if gresp.on_hover_text("Settings (Ctrl/Cmd+,)").clicked() {
                open_settings = true;
            }
        }

        // The Run viewer tab (or its button), left of Settings.
        let mut close_rundash = false;
        let mut open_rundash = false;
        let rd_right = r.right() - 12.0 - settings_w - 8.0;
        if self.rundash.open {
            let tab = Rect::from_min_size(pos2(rd_right - RUNDASH_TAB_W, r.top() + 6.0), vec2(RUNDASH_TAB_W, r.height() - 6.0));
            let active = self.rundash.active;
            let resp = button(ui, tab, "rundash_tab");
            if active {
                active_span = (tab.left(), tab.right());
                p.rect_filled(tab, top_round, pal().panel);
                p.rect_stroke(tab, top_round, Stroke::new(1.0, pal().divider), StrokeKind::Inside);
                p.rect_filled(Rect::from_min_size(tab.min + vec2(8.0, 0.0), vec2(tab.width() - 16.0, 2.0)), 0.0, pal().primary);
            } else if resp.hovered() {
                p.rect_filled(tab, top_round, pal().muted.gamma_multiply(0.07));
            }
            icons::paint(&p, Icon::Chart, pos2(tab.left() + 16.0, tab.center().y + 1.0), 14.0, if active { pal().primary } else { pal().muted });
            text(&p, pos2(tab.left() + 30.0, tab.center().y + 1.0), Align2::LEFT_CENTER, "Run viewer", 12.0, if active { W::Semi } else { W::Medium }, false, if active { pal().ink } else { pal().muted });
            let close_r = Rect::from_center_size(pos2(tab.right() - 17.0, tab.center().y + 1.0), vec2(20.0, 20.0));
            let cresp = button(ui, close_r, "rundash_close");
            if cresp.hovered() {
                p.rect_filled(close_r, cr(5.0), pal().border);
            }
            text(&p, close_r.center(), Align2::CENTER_CENTER, "×", 15.0, W::Medium, false, if cresp.hovered() { pal().ink } else { pal().faint });
            if cresp.on_hover_text("Close Run viewer (Ctrl/Cmd+W)").clicked() || resp.middle_clicked() {
                close_rundash = true;
            } else if resp.on_hover_text("Run viewer (Ctrl/Cmd+Shift+R)").clicked() {
                open_rundash = true;
            }
        } else {
            let btn = Rect::from_min_size(pos2(rd_right - 30.0, r.top() + 9.0), vec2(30.0, 24.0));
            let bresp = button(ui, btn, "rundash_open");
            if bresp.hovered() {
                p.rect_filled(btn, cr(6.0), pal().border);
            }
            icons::paint(&p, Icon::Chart, btn.center(), 15.0, pal().muted);
            if bresp.on_hover_text("Run viewer: overview of a run (Ctrl/Cmd+Shift+R)").clicked() {
                open_rundash = true;
            }
        }

        // Baseline under the tabs, open under the active one so it joins the page.
        let y = r.bottom() - 0.5;
        let line = Stroke::new(1.0, pal().divider);
        p.line_segment([pos2(r.left(), y), pos2(active_span.0, y)], line);
        p.line_segment([pos2(active_span.1, y), pos2(r.right(), y)], line);

        let plus = Rect::from_min_size(pos2(x + 2.0, r.top() + 9.0), vec2(plus_w, 24.0));
        let presp = button(ui, plus, "doc_new");
        if presp.hovered() {
            p.rect_filled(plus, cr(6.0), pal().border);
        }
        icons::paint(&p, Icon::Plus, plus.center(), 14.0, pal().muted);
        if presp.on_hover_text("New workflow tab (Ctrl/Cmd+N)").clicked() {
            self.new_workflow(now);
        }

        if close_rundash {
            self.close_rundash();
        } else if open_rundash {
            self.open_rundash();
        } else if close_settings {
            self.close_settings();
        } else if open_settings {
            self.open_settings(None);
        } else if let Some(i) = close {
            self.request_close(i);
        } else if let Some(i) = switch {
            self.switch_to(i);
        } else if let Some((from, to)) = moved {
            self.move_doc(from, to);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::version_label;

    #[test]
    fn the_version_chip_shows_the_workflows_own_version() {
        assert_eq!(version_label("1.2.0").as_deref(), Some("v1.2.0"));
        assert_eq!(version_label(" v2 ").as_deref(), Some("v2"), "no second v");
        assert_eq!(version_label("beta").as_deref(), Some("beta"));
        assert_eq!(version_label("  "), None, "no version, no chip");
        assert_eq!(version_label("2026.12.26-nightly").as_deref(), Some("v2026.12.26-nig…"));
    }
}
