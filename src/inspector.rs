//! Right panel: node inspector (configure / run data / notes) and edge inspector.
//!
//! The header and tabs are painted to match the Figma design; the forms below them are regular
//! egui widgets in a scroll area, one form per node kind.

use egui::{pos2, vec2, Align2, Rect, RichText, ScrollArea, Sense, Ui, UiBuilder};

use crate::app::{border_line, button, tab_button, App, Sel};
use crate::canvas::shorten;
use crate::icons::{self, Icon};
use crate::library::draw_tile;
use crate::model::{slug_ident, EdgeKind, Kind, NodeId, MODEL_SUGGESTIONS, REASONING_LEVELS};
use crate::theme::*;
use crate::ui_kit as kit;

enum Act {
    AddRule(NodeId),
    RemoveRule(NodeId, usize),
    MakeMap(NodeId),
    DeleteEdge(usize),
    DeleteNode(NodeId),
    SetEdgeKind(usize, EdgeKind),
    /// Open a subgraph's workflow (its defining file) in a tab of its own.
    OpenSubgraph(std::path::PathBuf),
}

const MAX_RULES: usize = 8;

const ARROW: &str = "  →  ";

/// `from → to` in at most `room`: a name too long for its half is cut as on a node card, and a short one leaves the
/// rest of its half to the other.
fn edge_heading(from: &str, to: &str, room: f32, width_of: &dyn Fn(&str) -> f32) -> String {
    let space = room - width_of(ARROW);
    let from = shorten(from, (space / 2.0).max(space - width_of(to)), width_of);
    let to = shorten(to, space - width_of(&from), width_of);
    format!("{from}{ARROW}{to}")
}

impl App {
    pub fn inspector_ui(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter_at(r);
        let now = ui.input(|i| i.time);
        p.rect_filled(r, 0.0, pal().panel);
        border_line(&p, r.left_top(), r.left_bottom());

        let x0 = r.left() + 1.0 + 18.0;
        let top = r.top();

        text_tracked(&p, pos2(x0, top + 18.0 + 8.0), "NODE INSPECTOR", 10.0, W::Bold, false, 1.0, pal().muted);
        let collapse = Rect::from_center_size(pos2(r.right() - 18.0 - 8.0, top + 26.0), vec2(28.0, 28.0));
        let cresp = button(ui, collapse, "collapse_inspector", "Hide inspector");
        if cresp.hovered() {
            p.rect_filled(collapse, cr(5.0), pal().surface);
        }
        icons::paint(&p, Icon::SidebarRight, collapse.center(), 16.0, pal().muted);
        if cresp.on_hover_text("Hide inspector").clicked() {
            self.set_panel(false, false, now);
        }

        let mut act: Option<Act> = None;
        let mut changed = false;

        match self.sel {
            Sel::Node(id) if self.graph.node(id).is_some() => {
                changed |= self.node_inspector(ui, &p, r, x0, id, &mut act);
            }
            Sel::Edge(i) if i < self.graph.edges.len() => {
                self.edge_inspector(ui, &p, r, x0, i, &mut act);
            }
            _ => {
                let c = pos2(r.center().x, top + 150.0);
                text(&p, c, Align2::CENTER_CENTER, "Nothing selected", 13.0, W::Bold, false, pal().ink);
                text(&p, c + vec2(0.0, 22.0), Align2::CENTER_CENTER, "Select a node or an edge to edit it.", 11.5, W::Regular, false, pal().muted);
                text(&p, c + vec2(0.0, 44.0), Align2::CENTER_CENTER, "Drag blocks in from the library.", 11.5, W::Regular, false, pal().muted);
            }
        }

        if changed {
            self.mark_dirty(now);
        }
        match act {
            Some(Act::AddRule(id)) => {
                self.graph.add_rule(id);
                self.mark_dirty(now);
            }
            Some(Act::RemoveRule(id, i)) => {
                self.graph.remove_rule(id, i);
                self.mark_dirty(now);
            }
            Some(Act::MakeMap(id)) => {
                self.graph.make_map_router(id);
                self.mark_dirty(now);
            }
            Some(Act::DeleteEdge(i)) => {
                if i < self.graph.edges.len() {
                    self.graph.edges.remove(i);
                }
                self.sel = Sel::None;
                self.mark_dirty(now);
            }
            Some(Act::DeleteNode(id)) => {
                self.graph.remove_node(id);
                self.sel = Sel::None;
                self.mark_dirty(now);
            }
            Some(Act::SetEdgeKind(i, k)) => {
                if let Some(e) = self.graph.edges.get_mut(i) {
                    e.kind = k;
                }
                self.mark_dirty(now);
            }
            Some(Act::OpenSubgraph(manifest)) => self.open_subgraph(&manifest, now),
            None => {}
        }
    }

    fn edge_inspector(&mut self, ui: &mut Ui, p: &egui::Painter, r: Rect, x0: f32, i: usize, act: &mut Option<Act>) {
        let top = r.top();
        let e = self.graph.edges[i];
        let from = self.graph.node(e.from).map(|n| n.ident.clone()).unwrap_or_default();
        let to = self.graph.node(e.to).map(|n| n.ident.clone()).unwrap_or_default();
        let plain = self.graph.node(e.from).is_some_and(|n| n.kind != Kind::Conditional) && self.graph.node(e.to).is_some_and(|n| n.kind != Kind::Conditional);
        text(p, pos2(x0, top + 70.0), Align2::LEFT_CENTER, "Edge", 17.0, W::Bold, false, pal().ink);
        let heading = edge_heading(&from, &to, r.right() - 18.0 - x0, &|s| measure(p, s, 11.5, true));
        let full = format!("{from}{ARROW}{to}");
        let drawn = text(p, pos2(x0, top + 94.0), Align2::LEFT_CENTER, &heading, 11.5, W::Medium, true, pal().muted);
        let resp = ui.interact(drawn, ui.scope_id().with("edge_heading"), Sense::hover());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &full));
        if heading != full {
            resp.on_hover_text(&full);
        }
        border_line(p, pos2(r.left() + 1.0, top + 120.0), pos2(r.right(), top + 120.0));
        let body = Rect::from_min_max(pos2(x0, top + 132.0), pos2(r.right() - 18.0, r.bottom()));
        let mut child = ui.new_child(UiBuilder::new().max_rect(body));
        let ui = &mut child;
        match e.kind {
            EdgeKind::Dynamic => kit::hint(ui, "A dynamic edge: the code decides at run time (Command / Send). Drawn dashed; Graphelier doesn't rewrite it."),
            _ if plain => {
                kit::label(ui, "When the target runs");
                let mut join = e.kind == EdgeKind::Join;
                if ui.radio_value(&mut join, false, "As soon as this source finishes").changed() {
                    *act = Some(Act::SetEdgeKind(i, EdgeKind::Static));
                }
                if ui.radio_value(&mut join, true, "After ALL joined sources finish").changed() {
                    *act = Some(Act::SetEdgeKind(i, EdgeKind::Join));
                }
                kit::hint(ui, "Use “after all” to wait for parallel branches: it exports as add_edge([a, b], target).");
            }
            _ => kit::hint(ui, "A branch of a conditional: the router decides when this edge is taken."),
        }
        ui.add_space(10.0);
        if kit::button(ui, "Delete edge", false, true) {
            *act = Some(Act::DeleteEdge(i));
        }
    }

    fn node_inspector(&mut self, ui: &mut Ui, p: &egui::Painter, r: Rect, x0: f32, id: NodeId, act: &mut Option<Act>) -> bool {
        let top = r.top();
        let idx = self.graph.nodes.iter().position(|n| n.id == id).unwrap_or(0);
        let kind = self.graph.nodes[idx].kind;

        // Header
        draw_tile(p, kind, Rect::from_min_size(pos2(x0, top + 48.5), vec2(37.0, 37.0)), 8.0, 21.0);
        let name = self.graph.nodes[idx].name.clone();
        let clip = p.with_clip_rect(Rect::from_min_max(pos2(x0 + 45.0, top + 40.0), pos2(r.right() - 10.0, top + 90.0)));
        text(&clip, pos2(x0 + 47.0, top + 47.0 + 11.0), Align2::LEFT_CENTER, &name, 17.0, W::Bold, false, pal().ink);
        let subtitle = if kind == Kind::Conditional { "Conditional edge" } else { kind.label() };
        text(p, pos2(x0 + 47.0, top + 70.0 + 8.25), Align2::LEFT_CENTER, subtitle, 11.5, W::Regular, false, pal().muted);

        // Tabs
        let tabs = ["Configure", "Run data", "Notes"];
        let mut tx = x0;
        for (i, label) in tabs.iter().enumerate() {
            let active = self.insp_tab == i;
            let col = if active { pal().primary } else { pal().muted };
            let tr = text(p, pos2(tx, top + 105.0 + 8.5), Align2::LEFT_CENTER, label, 12.0, if active { W::Semi } else { W::Medium }, false, col);
            let hit = Rect::from_min_max(pos2(tr.left() - 4.0, top + 100.0), pos2(tr.right() + 4.0, top + 131.0));
            if tab_button(ui, hit, label, label, active).clicked() {
                self.insp_tab = i;
            }
            if active {
                p.rect_filled(Rect::from_min_size(pos2(tr.left(), top + 130.0), vec2(tr.width(), 2.0)), 0.0, pal().primary);
            }
            tx = tr.right() + 18.0;
        }
        border_line(p, pos2(r.left() + 1.0, top + 132.0), pos2(r.right(), top + 132.0));

        let body = Rect::from_min_max(pos2(r.left() + 1.0 + 18.0, top + 142.0), pos2(r.right() - 12.0, r.bottom()));
        let mut child = ui.new_child(UiBuilder::new().max_rect(body));
        child.set_clip_rect(body.expand2(vec2(10.0, 0.0)).intersect(ui.clip_rect()));
        let mut changed = false;
        ScrollArea::vertical().id_salt(("insp", id, self.insp_tab)).auto_shrink([false, false]).show(&mut child, |ui| {
            ui.set_width(body.width() - 10.0);
            match self.insp_tab {
                0 => changed |= self.configure_tab(ui, id, act),
                1 => self.run_data_tab(ui, id),
                _ => {
                    let notes = &mut self.graph.nodes[idx].cfg.notes;
                    changed |= kit::area(ui, "Notes", notes, 8, false);
                    kit::hint(ui, "Notes are saved in the project file; they are not written to the Python export.");
                }
            }
        });
        changed
    }

    fn run_data_tab(&self, ui: &mut Ui, id: NodeId) {
        let Some(n) = self.graph.node(id) else { return };
        match self.run.node_out.get(&n.ident) {
            Some(out) => {
                kit::label(ui, "Last update returned by this node");
                let mut shown = out.clone();
                let field = ui.add(egui::TextEdit::multiline(&mut shown).font(egui::FontId::monospace(11.0)).desired_width(f32::INFINITY).desired_rows(10));
                kit::name(&field, "Last update returned by this node");
            }
            None => {
                let msg = if n.kind == Kind::Conditional {
                    "Routers don't return state; see the log for the branch taken."
                } else {
                    "No runs recorded for this node yet. Press Run workflow."
                };
                kit::hint(ui, msg);
            }
        }
    }

    fn configure_tab(&mut self, ui: &mut Ui, id: NodeId, act: &mut Option<Act>) -> bool {
        let mut changed = false;
        let idx = self.graph.nodes.iter().position(|n| n.id == id).unwrap_or(0);
        let kind = self.graph.nodes[idx].kind;
        let imported = self.graph.is_imported(id);
        let fixed = matches!(kind, Kind::Start | Kind::End);

        // ---- names ---------------------------------------------------------------------------
        let old_name = self.graph.nodes[idx].name.clone();
        let mut name = old_name.clone();
        if kit::field(ui, "Display name", &mut name, false) {
            let auto = !fixed && !imported && self.graph.nodes[idx].ident == slug_ident(&old_name);
            self.graph.nodes[idx].name = name.clone();
            if auto {
                let ident = self.graph.unique_ident(&slug_ident(&name), Some(id));
                self.graph.set_ident(id, ident);
            }
            changed = true;
        }
        ui.add_space(4.0);
        if imported || fixed {
            kit::label(ui, "Node ID");
            let mut ident = self.graph.nodes[idx].ident.clone();
            ui.add_enabled(false, egui::TextEdit::singleline(&mut ident).font(egui::FontId::monospace(11.5)).desired_width(f32::INFINITY));
            if imported {
                kit::hint(ui, "This node's code lives in your Python file; Graphelier edits the wiring only.");
            }
        } else {
            let mut ident = self.graph.nodes[idx].ident.clone();
            if kit::field(ui, "Node ID (function name)", &mut ident, true) {
                self.graph.nodes[idx].ident = ident.trim().to_string();
                changed = true;
            }
            if !crate::model::is_py_ident(&self.graph.nodes[idx].ident) {
                ui.label(RichText::new("Use letters, digits and _ (not starting with a digit).").size(11.0).color(pal().danger));
            }
        }
        kit::separator(ui);

        // ---- kind-specific form --------------------------------------------------------------
        if !imported {
            changed |= match kind {
                Kind::Agent => self.agent_form(ui, idx),
                Kind::Tool => self.tool_form(ui, idx),
                Kind::UpdateState => self.update_form(ui, idx),
                Kind::Human => self.human_form(ui, idx),
                Kind::Subgraph => self.subgraph_form(ui, idx, act),
                Kind::Model => self.model_form(ui, idx),
                Kind::ToolNode => self.tool_node_form(ui, idx),
                Kind::Conditional => false,
                Kind::Merge => {
                    kit::hint(ui, "Joins alternative paths. Add more edges into it; use “after all” on an edge to wait for parallel branches.");
                    false
                }
                Kind::Start => {
                    kit::hint(ui, "Where the run begins. Connect it to the first node or router.");
                    false
                }
                Kind::End => {
                    kit::hint(ui, "The run ends here and returns the final state.");
                    false
                }
            };
        }
        if kind == Kind::Conditional {
            changed |= self.conditional_form(ui, id, idx, imported, act);
        }

        // ---- reliability ---------------------------------------------------------------------
        if !imported && !matches!(kind, Kind::Start | Kind::End | Kind::Conditional) {
            kit::separator(ui);
            kit::section(ui, "Reliability & debugging");
            // nodes a failure may go on at: ones that do work, and End
            let targets: Vec<(String, String)> = self
                .graph
                .nodes
                .iter()
                .filter(|t| t.id != id && !matches!(t.kind, Kind::Start | Kind::Conditional))
                .map(|t| (t.ident.clone(), if t.kind == Kind::End { "End".to_string() } else { t.name.clone() }))
                .collect();
            let c = &mut self.graph.nodes[idx].cfg;
            ui.horizontal_wrapped(|ui| {
                kit::label(ui, "Retry attempts");
                let mut n = c.retry;
                if ui.add(kit::unset_number(&mut n, "Off", "").range(0..=10).speed(0.1)).changed() {
                    c.retry = n;
                    changed = true;
                }
            });
            if c.retry > 0 {
                let secs = |ui: &mut Ui, caption: &str, v: &mut f64, max: f64, hint: &str| {
                    let mut ch = false;
                    ui.horizontal_wrapped(|ui| {
                        kit::label(ui, caption);
                        ch = ui.add(kit::unset_number(v, "Default", "").range(0.0..=max).speed(0.1).max_decimals(2)).changed();
                        kit::hint(ui, hint);
                    });
                    ch
                };
                changed |= secs(ui, "First wait (s)", &mut c.retry_initial, 3600.0, "default 0.5 s");
                changed |= secs(ui, "Backoff ×", &mut c.retry_backoff, 100.0, "default 2");
                changed |= secs(ui, "Longest wait (s)", &mut c.retry_max_interval, 86400.0, "default 128 s");
                changed |= kit::check(ui, &mut c.retry_no_jitter, "Exact waits (no random jitter)");
                let mut on = c.retry_on.join(", ");
                if kit::field(ui, "Retry only on (exception names, comma separated)", &mut on, true) {
                    c.retry_on = on.split(',').map(|e| e.trim().to_string()).filter(|e| !e.is_empty()).collect();
                    changed = true;
                }
                kit::hint(ui, "Empty = LangGraph's default (network and server errors). E.g. TimeoutError, httpx.HTTPError.");
            }
            changed |= kit::check(ui, &mut c.cache, "Cache results for the same input");
            if c.cache {
                ui.horizontal_wrapped(|ui| {
                    kit::label(ui, "Keep for (s)");
                    changed |= ui.add(kit::unset_number(&mut c.cache_ttl, "No expiry", "").range(0..=31_536_000).speed(1.0)).changed();
                    kit::hint(ui, "Set CACHE_URL to keep results between runs.");
                });
            }
            changed |= kit::check(ui, &mut c.defer, "Run last (wait for every other branch)");
            if !matches!(kind, Kind::Human | Kind::ToolNode) {
                ui.horizontal_wrapped(|ui| {
                    kit::label(ui, "Timeout (s)");
                    changed |= ui.add(kit::unset_number(&mut c.timeout, "No limit", "").range(0.0..=86400.0).speed(0.5).max_decimals(1)).changed();
                });
                if c.timeout > 0.0 {
                    kit::hint(ui, "A slower call fails with TimeoutError (retries and On failure apply). Async code is cancelled; other code finishes in the background, its result unused.");
                }
            }
            if kind == Kind::Tool {
                changed |= kit::check(ui, &mut c.code_async, "Async code (async def, may await)");
            }
            ui.horizontal_wrapped(|ui| {
                kit::label(ui, "On failure go to");
                let shown = targets.iter().find(|(i, _)| *i == c.on_error.trim()).map_or_else(
                    || if c.on_error.trim().is_empty() { "Fail the run".to_string() } else { format!("{} (missing)", c.on_error.trim()) },
                    |(_, name)| name.clone(),
                );
                egui::ComboBox::from_id_salt(("on_error", id)).selected_text(shown).show_ui(ui, |ui| {
                    changed |= ui.selectable_value(&mut c.on_error, String::new(), "Fail the run").changed();
                    for (ident, name) in &targets {
                        changed |= ui.selectable_value(&mut c.on_error, ident.clone(), name).changed();
                    }
                });
            });
            if !c.on_error.trim().is_empty() {
                changed |= kit::field(ui, "Error goes into state key (empty = error)", &mut c.error_key, true);
                kit::hint(ui, "After its retries, the node's error is written as \"node: ErrorType: message\" and the run goes on there instead of this node's edges.");
            }
            changed |= kit::check(ui, &mut c.pause_before, "Pause before this node (breakpoint)");
            changed |= kit::check(ui, &mut c.pause_after, "Pause after this node (breakpoint)");
        }

        // ---- connections ---------------------------------------------------------------------
        kit::separator(ui);
        kit::section(ui, "Connections");
        self.connections(ui, id);
        if !fixed || kind == Kind::End {
            ui.add_space(10.0);
            if kit::button(ui, "Delete node", false, true) {
                *act = Some(Act::DeleteNode(id));
            }
        }
        ui.add_space(24.0);
        changed
    }

    /// Model field. Empty means "the workflow default" (`default`); `$VAR` / `$VAR|fallback` reads the
    /// name from an environment variable when the workflow runs.
    fn model_picker(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, model: &mut String, default: &str) -> bool {
        kit::label(ui, "Model");
        let mut changed = ui
            .add(egui::TextEdit::singleline(model).font(egui::FontId::monospace(11.5)).text_color(pal().ink).hint_text(format!("workflow default: {default}")).desired_width(f32::INFINITY))
            .changed();
        egui::ComboBox::from_id_salt(id).selected_text("Pick a suggestion…").show_ui(ui, |ui| {
            if ui.selectable_label(model.trim().is_empty(), "Workflow default").clicked() {
                model.clear();
                changed = true;
            }
            for m in MODEL_SUGGESTIONS {
                if ui.selectable_label(model == m, m).clicked() {
                    *model = m.to_string();
                    changed = true;
                }
            }
            if ui.selectable_label(false, "From environment: $LLM_MODEL").clicked() {
                *model = "$LLM_MODEL".into();
                changed = true;
            }
        });
        kit::hint(ui, "provider:model (init_chat_model). Empty uses the workflow default. $NAME or $NAME|fallback reads the model from an environment variable.");
        changed
    }

    /// Reasoning effort of a node's model calls: "From environment" (empty) or one of `REASONING_LEVELS`.
    fn reasoning_picker(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, value: &mut String) -> bool {
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            kit::label(ui, "Reasoning effort");
            let shown = if value.is_empty() { "From environment".to_string() } else { value.clone() };
            egui::ComboBox::from_id_salt(id).selected_text(shown).show_ui(ui, |ui| {
                changed |= ui.selectable_value(value, String::new(), "From environment").changed();
                for l in REASONING_LEVELS {
                    changed |= ui.selectable_value(value, l.to_string(), l).changed();
                }
            });
        });
        kit::hint(ui, "From environment uses LLM_REASONING_EFFORT, else the provider default. Lower effort answers faster and with fewer output tokens.");
        changed
    }

    /// "Set temperature" and its slider. Unset: `from_env` names the variable used instead (LLM routers), else the
    /// provider's default.
    fn temperature_picker(ui: &mut Ui, temperature: &mut Option<f32>, from_env: Option<&str>) -> bool {
        let mut changed = false;
        let mut set = temperature.is_some();
        if kit::check(ui, &mut set, "Set temperature") {
            *temperature = if set { Some(0.0) } else { None };
            changed = true;
        }
        if let Some(t) = temperature.as_mut() {
            changed |= ui.add(egui::Slider::new(t, 0.0..=1.0)).changed();
        } else if let Some(var) = from_env {
            kit::hint(ui, &format!("Not set: {var} when it is set, else the provider default (0 makes the choice more repeatable; some models reject any temperature)."));
        }
        changed
    }

    /// One tick box per tool (and per MCP server) the workflow offers.
    fn tool_ticks(&self, ui: &mut Ui, idx: usize, chosen: &mut Vec<String>) -> bool {
        let mut names: Vec<String> = self.graph.available_tools();
        names.extend(self.graph.mcp_servers.iter().map(|m| format!("{}{}", crate::mcp::PREFIX, m.name)));
        if names.is_empty() {
            kit::hint(ui, "The workflow has no tools yet. Add them in the State & tools tab.");
        }
        let mut changed = false;
        ui.push_id(("tool_ticks", self.graph.nodes[idx].id), |ui| {
            for t in &names {
                let mut on = chosen.contains(t);
                let label = crate::mcp::server_of(t).map_or_else(|| t.clone(), |s| format!("{s}  (MCP server: its tools)"));
                if kit::check(ui, &mut on, &label) {
                    if on {
                        chosen.push(t.clone());
                    } else {
                        chosen.retain(|x| x != t);
                    }
                    changed = true;
                }
            }
        });
        changed
    }

    fn model_form(&mut self, ui: &mut Ui, idx: usize) -> bool {
        let mut tools = self.graph.nodes[idx].cfg.tools.clone();
        let nid = self.graph.nodes[idx].id;
        let default_model = self.graph.settings.default_model.clone();
        kit::hint(ui, "One model call over state.messages. For a loop: connect it to a Conditional with the rule “state.messages[-1].tool_calls” going to a Tool node that comes back here.");
        kit::label(ui, "Tools the model may ask for");
        let mut changed = self.tool_ticks(ui, idx, &mut tools);
        let c = &mut self.graph.nodes[idx].cfg;
        c.tools = tools;
        ui.add_space(4.0);
        changed |= Self::model_picker(ui, ("model", nid), &mut c.model, &default_model);
        ui.add_space(4.0);
        changed |= Self::temperature_picker(ui, &mut c.temperature, None);
        changed |= Self::reasoning_picker(ui, ("reasoning", nid), &mut c.reasoning);
        changed |= Self::guardrails(ui, nid, c);
        changed |= Self::fallback_models(ui, nid, &mut c.fallback_models);
        ui.add_space(4.0);
        changed |= kit::long_area(ui, "System prompt", true, &mut c.system_prompt, 3, false);
        changed |= kit::check(ui, &mut c.shared_prompt, "Use shared instructions");
        ui.add_space(4.0);
        changed |= kit::long_area(ui, "User message", true, &mut c.prompt, 3, false);
        kit::hint(ui, "Added to state.messages when the step starts a turn, not when it comes back from the tools.");
        ui.add_space(4.0);
        changed |= kit::field(ui, "Write final answer to state key", &mut c.output_key, true);
        ui.horizontal_wrapped(|ui| {
            kit::label(ui, "History keeps at most");
            changed |= ui.add(kit::unset_number(&mut c.keep_history, "Default", " messages").range(0..=10_000).speed(0.2)).changed();
            kit::source_hint(ui, c.keep_history > 0, "LLM_HISTORY_MESSAGES", "all");
        });
        changed |= Self::history_tokens(ui, &mut c.keep_history_tokens);
        ui.horizontal_wrapped(|ui| {
            kit::label(ui, "Summarise after");
            changed |= ui.add(kit::unset_number(&mut c.summarize_after, "Default", " tokens").range(0..=10_000_000).speed(100.0)).changed();
            kit::source_hint(ui, c.summarize_after > 0, "LLM_SUMMARIZE_AFTER", "never");
        });
        ui.horizontal_wrapped(|ui| {
            kit::label(ui, "keeping the last");
            changed |= ui.add(kit::unset_number(&mut c.summarize_keep, "Default", " messages").range(0..=10_000).speed(0.2)).changed();
            kit::source_hint(ui, c.summarize_keep > 0, "LLM_SUMMARIZE_KEEP", "");
        });
        ui.horizontal_wrapped(|ui| {
            kit::label(ui, "Model calls per turn");
            changed |= ui.add(kit::unset_number(&mut c.max_model_calls, "Default", "").range(0..=100_000).speed(0.2)).changed();
            kit::source_hint(ui, c.max_model_calls > 0, "LLM_MAX_MODEL_CALLS", "no limit");
        });
        changed
    }

    fn tool_node_form(&mut self, ui: &mut Ui, idx: usize) -> bool {
        let mut tools = self.graph.nodes[idx].cfg.tools.clone();
        kit::hint(ui, "Runs the tool calls of the latest model message and adds the results to state.messages. Tick the same tools as the Model step.");
        kit::label(ui, "Tools it can run");
        let mut changed = self.tool_ticks(ui, idx, &mut tools);
        let c = &mut self.graph.nodes[idx].cfg;
        c.approve_tools.retain(|t| tools.iter().any(|x| x == t.trim()));
        c.tools = tools;
        if !c.tools.is_empty() {
            ui.add_space(4.0);
            kit::label(ui, "Ask first");
            kit::hint(ui, "Each call of a ticked tool waits for Approve or Reject.");
            for t in c.tools.clone() {
                let mut ask = c.approve_tools.iter().any(|x| x.trim() == t);
                let label = crate::mcp::server_of(&t).map_or_else(|| t.clone(), |s| format!("{s}  (MCP server: all its tools)"));
                if ui.push_id(("ask_first", &t), |ui| kit::check(ui, &mut ask, &label)).inner {
                    if ask {
                        c.approve_tools.push(t.clone());
                    } else {
                        c.approve_tools.retain(|x| x.trim() != t);
                    }
                    changed = true;
                }
            }
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            kit::label(ui, "Tool calls per turn");
            changed |= ui.add(kit::unset_number(&mut c.max_tool_calls, "Default", "").range(0..=100_000).speed(0.2)).changed();
            kit::source_hint(ui, c.max_tool_calls > 0, "LLM_MAX_TOOL_CALLS", "no limit");
        });
        changed
    }

    fn agent_form(&mut self, ui: &mut Ui, idx: usize) -> bool {
        let mut changed = false;
        let mut tool_names: Vec<String> = self.graph.available_tools();
        // MCP servers: one entry each, every tool the server offers (or the ones its `tools` list keeps)
        tool_names.extend(self.graph.mcp_servers.iter().map(|m| format!("{}{}", crate::mcp::PREFIX, m.name)));
        let nid = self.graph.nodes[idx].id;
        if !self.graph.nodes[idx].cfg.tools.is_empty() && kit::small_button(ui, "Expand into a loop", "Draw this agent as a Model step and a Tool node, joined by a Conditional. Undo brings the agent back.") {
            match self.graph.expand_agent(nid) {
                Ok(()) => return true,
                Err(why) => {
                    let now = ui.input(|i| i.time);
                    self.show_toast(why, now);
                }
            }
        }
        let default_model = self.graph.settings.default_model.clone();
        let candidates = self.graph.context_candidates(nid);
        // nodes this agent may hand the run over to: ones that do work, not itself
        let targets: Vec<(String, String)> = self
            .graph
            .nodes
            .iter()
            .filter(|t| t.id != nid && !matches!(t.kind, Kind::Start | Kind::End | Kind::Conditional))
            .map(|t| (t.ident.clone(), t.name.clone()))
            .collect();
        // agents this one may ask: the other agents built in Graphelier
        let agents: Vec<(String, String)> = self
            .graph
            .nodes
            .iter()
            .filter(|t| t.id != nid && t.kind == Kind::Agent && !self.graph.is_imported(t.id))
            .map(|t| (t.ident.clone(), t.name.clone()))
            .collect();
        let asked = self.graph.is_asked(&self.graph.nodes[idx]);
        let c = &mut self.graph.nodes[idx].cfg;
        if asked {
            changed |= kit::field(ui, "When to ask it", &mut c.ask_description, false);
            kit::hint(ui, "Other agents ask this one. They read this to decide when; its answer goes back to them and nothing is written to state. With no edges it exists only for them.");
            ui.add_space(4.0);
        }
        changed |= Self::model_picker(ui, ("model", nid), &mut c.model, &default_model);
        ui.add_space(4.0);
        changed |= Self::temperature_picker(ui, &mut c.temperature, None);
        changed |= Self::reasoning_picker(ui, ("reasoning", nid), &mut c.reasoning);
        changed |= Self::fallback_models(ui, nid, &mut c.fallback_models);
        changed |= Self::guardrails(ui, nid, c);
        changed |= Self::limits_and_options(ui, nid, c);
        ui.add_space(4.0);
        kit::fold(RichText::new("System prompt").size(11.5).strong().semi(ui).color(pal().ink)).id_salt(("system_prompt", nid)).default_open(false).show(ui, |ui| {
            changed |= kit::long_area(ui, "System prompt", false, &mut c.system_prompt, 4, false);
            kit::hint(ui, "The agent's role and rules. {state.key} inserts a value from the graph state.");
        });
        changed |= kit::check(ui, &mut c.shared_prompt, "Use shared instructions");
        ui.add_space(4.0);
        changed |= kit::long_area(ui, "User message", true, &mut c.prompt, 3, false);
        ui.add_space(4.0);
        kit::label(ui, "Context from earlier steps");
        let mut shown = 0;
        for (key, writers) in &candidates {
            // a key the message already inserts as {state.key} would be said twice
            let inline = crate::model::state_refs(&format!("{}\n{}", c.prompt, c.system_prompt)).contains(key);
            let mut on = c.context_keys.contains(key) && !inline;
            let from = if key == c.output_key.trim() {
                "this step's own answer from the last round".to_string()
            } else if writers.is_empty() {
                "run input".to_string()
            } else {
                format!("from {}", writers.join(", "))
            };
            let label = if inline { format!("{key}  ({from}; already in the message)") } else { format!("{key}  ({from})") };
            ui.add_enabled_ui(!inline, |ui| {
                if kit::check(ui, &mut on, &label) {
                    if on {
                        c.context_keys.push(key.clone());
                    } else {
                        c.context_keys.retain(|x| x != key);
                    }
                    changed = true;
                }
            });
            shown += 1;
        }
        if shown == 0 {
            kit::hint(ui, "No other step writes to the state yet.");
        } else {
            kit::hint(ui, "Ticked values are added under the message as \"## <key>\" sections; empty ones are left out. Use {state.key} instead for exact placement.");
        }
        ui.add_space(4.0);
        changed |= kit::field(ui, "Write answer to state key", &mut c.output_key, true);
        changed |= Self::answer_fields(ui, nid, &mut c.answer_fields);
        changed |= kit::check(ui, &mut c.use_history, "Keep conversation history (state.messages)");
        if c.use_history {
            ui.horizontal_wrapped(|ui| {
                kit::label(ui, "keeping at most");
                let mut k = c.keep_history;
                if ui.add(kit::unset_number(&mut k, "Default", " messages").range(0..=10_000).speed(0.2)).changed() {
                    c.keep_history = k;
                    changed = true;
                }
                kit::source_hint(ui, c.keep_history > 0, "LLM_HISTORY_MESSAGES", "all");
            });
            changed |= Self::history_tokens(ui, &mut c.keep_history_tokens);
        }
        changed |= kit::check(ui, &mut c.resume, "Continue its own conversation when a loop comes back");
        if c.resume {
            kit::hint(ui, "A later visit picks up where this agent left off (its reads, edits and results), so nothing is read again and the prompt cache matches. Kept in state.<ident>_conversation; pair with \"Keep last tool results\".");
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            kit::label(ui, "Keep last tool results");
            let mut n = c.keep_tool_results;
            if ui.add(kit::unset_number(&mut n, "Default", "").range(0..=200).speed(0.2)).changed() {
                c.keep_tool_results = n;
                changed = true;
            }
            kit::source_hint(ui, c.keep_tool_results > 0, "LLM_KEEP_TOOL_RESULTS", "keep all");
        });
        kit::hint(ui, "LLM_CLEAR_TOOL_INPUTS=1 also clears the arguments of those calls");
        ui.horizontal_wrapped(|ui| {
            kit::label(ui, "once context passes");
            let mut t = c.clear_after;
            if ui.add(kit::unset_number(&mut t, "Default", " tokens").range(0..=1_000_000).speed(100.0)).changed() {
                c.clear_after = t;
                changed = true;
            }
            kit::source_hint(ui, c.clear_after > 0, "LLM_CLEAR_AFTER", "");
        });
        kit::hint(ui, "Older tool results are replaced by a short note before each model call, so a long tool-using run stops re-sending every file it read.");
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            kit::label(ui, "Summarise after");
            let mut t = c.summarize_after;
            if ui.add(kit::unset_number(&mut t, "Default", " tokens").range(0..=10_000_000).speed(100.0)).changed() {
                c.summarize_after = t;
                changed = true;
            }
            kit::source_hint(ui, c.summarize_after > 0, "LLM_SUMMARIZE_AFTER", "never");
        });
        ui.horizontal_wrapped(|ui| {
            kit::label(ui, "keeping the last");
            let mut k = c.summarize_keep;
            if ui.add(kit::unset_number(&mut k, "Default", " messages").range(0..=10_000).speed(0.2)).changed() {
                c.summarize_keep = k;
                changed = true;
            }
            kit::source_hint(ui, c.summarize_keep > 0, "LLM_SUMMARIZE_KEEP", "");
        });
        kit::hint(ui, "Past that size, older messages are replaced by a summary the agent's own model writes (one extra model call each time). Runs before the tool-result clearing.");
        ui.add_space(4.0);
        let enabled = tool_names.iter().filter(|t| c.tools.contains(t)).count();
        kit::fold(RichText::new(format!("Tools the agent may call ({enabled})")).size(11.5).strong().semi(ui).color(pal().ink)).id_salt(("agent_tools", nid)).default_open(false).show(ui, |ui| {
            for t in &tool_names {
                let mut on = c.tools.contains(t);
                let server = crate::mcp::server_of(t);
                let label = server.map_or_else(|| t.clone(), |s| format!("{s}  (MCP server: its tools)"));
                ui.horizontal(|ui| {
                    if kit::check(ui, &mut on, &label) {
                        if on {
                            c.tools.push(t.clone());
                        } else {
                            c.tools.retain(|x| x != t);
                            c.approve_tools.retain(|x| x.trim() != t);
                        }
                        changed = true;
                    }
                    if on {
                        let mut ask = c.approve_tools.iter().any(|x| x.trim() == t);
                        if kit::check(ui, &mut ask, "ask first") {
                            if ask {
                                c.approve_tools.push(t.clone());
                            } else {
                                c.approve_tools.retain(|x| x.trim() != t);
                            }
                            changed = true;
                        }
                    }
                });
            }
            kit::hint(ui, "“ask first”: each call of the tool (for an MCP server: of any of its tools) waits for Approve or Reject; the model reads the reason you type. You can also reply {\"args\": {...}} to run it with other arguments. Runs from the command line stop with exit code 3 unless --human answers.");
        });
        ui.add_space(4.0);
        let asking = c.subagents.len();
        kit::fold(RichText::new(format!("Agents it may ask ({asking})")).size(11.5).strong().semi(ui).color(pal().ink)).id_salt(("agent_subagents", nid)).default_open(asking > 0).show(ui, |ui| {
            for (ident, name) in &agents {
                let mut on = c.subagents.iter().any(|s| s.trim() == ident);
                if kit::check(ui, &mut on, &format!("{name}  (ask_{ident})")) {
                    if on {
                        c.subagents.push(ident.clone());
                    } else {
                        c.subagents.retain(|s| s.trim() != ident);
                    }
                    changed = true;
                }
            }
            kit::hint(
                ui,
                "Each one is a tool ask_<agent>(task): that agent starts with an empty conversation, does the task and returns only its answer, so its reading stays out of this conversation. Say in the prompt when to ask; mock runs ask the first one the prompt names.",
            );
        });
        ui.add_space(4.0);
        let handing = c.handoffs.len();
        kit::fold(RichText::new(format!("Can hand off to ({handing})")).size(11.5).strong().semi(ui).color(pal().ink)).id_salt(("agent_handoffs", nid)).default_open(handing > 0).show(ui, |ui| {
            for (ident, name) in &targets {
                let mut on = c.handoffs.iter().any(|h| h.trim() == ident);
                if kit::check(ui, &mut on, &format!("{name}  (transfer_to_{ident})")) {
                    if on {
                        c.handoffs.push(ident.clone());
                    } else {
                        c.handoffs.retain(|h| h.trim() != ident);
                    }
                    changed = true;
                }
            }
            kit::hint(
                ui,
                "Each one is a tool transfer_to_<node>(task): calling it ends this agent and the run continues at that node (LangGraph Command), with the task in this agent's output key. Say in the prompt when to hand off; mock runs follow the first handoff tool the prompt names.",
            );
        });
        changed
    }

    /// Call limits of one agent run and the request options of its model calls; each 0 / unset = its environment variable.
    fn limits_and_options(ui: &mut Ui, nid: u32, c: &mut crate::model::NodeCfg) -> bool {
        let mut changed = false;
        let set = [c.max_model_calls > 0, c.max_tool_calls > 0, c.llm_timeout > 0.0, c.llm_max_retries.is_some(), c.max_tokens > 0, c.top_p.is_some(), c.seed.is_some(), !c.tool_choice.is_empty(), c.parallel_tool_calls.is_some(), !c.model_args.is_empty()].iter().filter(|b| **b).count();
        let title = if set == 0 { "Limits and request options".to_string() } else { format!("Limits and request options ({set} set here)") };
        kit::fold(RichText::new(title).size(11.5).strong().semi(ui).color(pal().ink)).id_salt(("limits", nid)).default_open(set > 0).show(ui, |ui| {
            let mut whole = |ui: &mut Ui, label: &str, v: &mut u32, max: u32, var: &str, without: &str| {
                ui.horizontal_wrapped(|ui| {
                    kit::label(ui, label);
                    if ui.add(kit::unset_number(v, "Default", "").range(0..=max).speed(0.2)).changed() {
                        changed = true;
                    }
                    kit::source_hint(ui, *v > 0, var, without);
                });
            };
            whole(ui, "Model calls per run", &mut c.max_model_calls, 100_000, "LLM_MAX_MODEL_CALLS", "no limit");
            whole(ui, "Tool calls per run", &mut c.max_tool_calls, 100_000, "LLM_MAX_TOOL_CALLS", "no limit");
            whole(ui, "Longest answer (tokens)", &mut c.max_tokens, 10_000_000, "LLM_MAX_TOKENS", "");
            kit::hint(ui, "At the model-call limit the agent stops and answers that it reached it; past the tool-call limit further calls are refused (the model reads why).");
            ui.horizontal_wrapped(|ui| {
                kit::label(ui, "Timeout");
                if ui.add(kit::unset_number(&mut c.llm_timeout, "Default", " s").range(0.0..=86_400.0).speed(1.0)).changed() {
                    changed = true;
                }
                kit::source_hint(ui, c.llm_timeout > 0.0, "LLM_TIMEOUT", "");
            });
            // the optional ones: a tick box sets a value here, unticked = the environment's
            let mut optional = |ui: &mut Ui, label: &str, on: bool, var: &str, edit: &mut dyn FnMut(&mut Ui, bool) -> bool| {
                ui.horizontal_wrapped(|ui| {
                    let mut tick = on;
                    if kit::check(ui, &mut tick, label) {
                        changed = true;
                    }
                    changed |= edit(ui, tick);
                    if !tick {
                        kit::hint(ui, &format!("from {var}"));
                    }
                });
            };
            let on = c.llm_max_retries.is_some();
            optional(ui, "Retries", on, "LLM_MAX_RETRIES", &mut |ui, tick| match (tick, c.llm_max_retries.as_mut()) {
                (true, Some(r)) => ui.add(egui::DragValue::new(r).range(0..=100)).changed(),
                (true, None) => {
                    c.llm_max_retries = Some(2);
                    true
                }
                (false, Some(_)) => {
                    c.llm_max_retries = None;
                    true
                }
                (false, None) => false,
            });
            let on = c.top_p.is_some();
            optional(ui, "top_p", on, "LLM_TOP_P", &mut |ui, tick| match (tick, c.top_p.as_mut()) {
                (true, Some(p)) => ui.add(egui::DragValue::new(p).range(0.0..=1.0).speed(0.01)).changed(),
                (true, None) => {
                    c.top_p = Some(1.0);
                    true
                }
                (false, Some(_)) => {
                    c.top_p = None;
                    true
                }
                (false, None) => false,
            });
            let on = c.seed.is_some();
            optional(ui, "Seed", on, "LLM_SEED", &mut |ui, tick| match (tick, c.seed.as_mut()) {
                (true, Some(s)) => ui.add(egui::DragValue::new(s).speed(1.0)).changed(),
                (true, None) => {
                    c.seed = Some(0);
                    true
                }
                (false, Some(_)) => {
                    c.seed = None;
                    true
                }
                (false, None) => false,
            });
            ui.horizontal(|ui| {
                kit::label(ui, "Tool choice");
                changed |= kit::line(ui, "Tool choice", &mut c.tool_choice, true);
            });
            kit::hint(ui, "auto, required (calls a tool before answering), none or a tool name; empty = LLM_TOOL_CHOICE.");
            ui.horizontal_wrapped(|ui| {
                kit::label(ui, "Parallel tool calls");
                let shown = |v: Option<bool>| match v {
                    Some(true) => "allowed",
                    Some(false) => "one at a time",
                    None => "from the environment",
                };
                egui::ComboBox::from_id_salt(("parallel_tools", nid)).selected_text(shown(c.parallel_tool_calls)).show_ui(ui, |ui| {
                    for v in [None, Some(true), Some(false)] {
                        changed |= ui.selectable_value(&mut c.parallel_tool_calls, v, shown(v)).changed();
                    }
                });
            });
            ui.horizontal(|ui| {
                kit::label(ui, "Provider args");
                changed |= kit::line(ui, "Provider args", &mut c.model_args, true);
            });
            kit::hint(ui, "A JSON object for the chat model, e.g. {\"frequency_penalty\": 0.5}; empty = LLM_MODEL_ARGS. Keys and tokens belong in the environment.");
            kit::hint(ui, "A value set here wins over the variable. A provider that does not know an option (seed, top_p) rejects the call.");
        });
        changed
    }

    /// Personal data kept from the model, and text that stops the run.
    fn guardrails(ui: &mut Ui, nid: u32, c: &mut crate::model::NodeCfg) -> bool {
        let mut changed = false;
        let on = !c.pii_types.is_empty() || !c.block_pattern.is_empty();
        kit::fold(RichText::new("Guardrails").size(11.5).strong().semi(ui).color(pal().ink)).id_salt(("guardrails", nid)).default_open(on).show(ui, |ui| {
            kit::hint(ui, "Personal data the model must not see or say. None ticked = LLM_PII_TYPES.");
            for t in crate::model::PII_TYPES {
                let mut ticked = c.pii_types.iter().any(|x| x == t);
                if kit::check(ui, &mut ticked, t) {
                    if ticked {
                        c.pii_types.push(t.to_string());
                    } else {
                        c.pii_types.retain(|x| x != t);
                    }
                    changed = true;
                }
            }
            ui.horizontal_wrapped(|ui| {
                kit::label(ui, "When found");
                let shown = if c.pii_strategy.is_empty() { "LLM_PII_STRATEGY" } else { c.pii_strategy.as_str() };
                egui::ComboBox::from_id_salt(("pii_strategy", nid)).selected_text(shown).show_ui(ui, |ui| {
                    for s in std::iter::once("").chain(crate::model::PII_STRATEGIES) {
                        let label = if s.is_empty() { "LLM_PII_STRATEGY (unset: redact)" } else { s };
                        changed |= ui.selectable_value(&mut c.pii_strategy, s.to_string(), label).changed();
                    }
                });
            });
            changed |= kit::field(ui, "Stop the run on text matching (regex)", &mut c.block_pattern, true);
            kit::hint(ui, "Checked on every message of the model call. The workflow state and logs keep the original text.");
        });
        changed
    }

    /// The token limit on the shared history, next to its message limit.
    fn history_tokens(ui: &mut Ui, limit: &mut u32) -> bool {
        ui.horizontal_wrapped(|ui| {
            kit::label(ui, "History token limit");
            let changed = ui.add(kit::unset_number(limit, "Default", " tokens").range(0..=10_000_000).speed(100.0)).changed();
            kit::source_hint(ui, *limit > 0, "LLM_HISTORY_TOKENS", "none");
            changed
        })
        .inner
    }

    /// Models tried in turn when the agent's model call fails (`NodeCfg::fallback_models`); none = `LLM_FALLBACK_MODELS`.
    fn fallback_models(ui: &mut Ui, nid: u32, models: &mut Vec<String>) -> bool {
        let mut changed = false;
        let title = if models.is_empty() { "Fallback models".to_string() } else { format!("Fallback models ({})", models.len()) };
        kit::fold(RichText::new(title).size(11.5).strong().semi(ui).color(pal().ink)).id_salt(("fallback_models", nid)).default_open(!models.is_empty()).show(ui, |ui| {
            let mut remove = None;
            for (i, m) in models.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{}.", i + 1)).size(10.5).color(pal().muted));
                    let room = kit::remove_room(ui);
                    changed |= kit::line_before(ui, &format!("Fallback model {}", i + 1), m, true, room);
                    if kit::small_button(ui, "Remove", "Remove this model") {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                models.remove(i);
                changed = true;
            }
            if kit::button(ui, "+ Add model", false, false) {
                models.push(String::new());
                changed = true;
            }
            kit::hint(ui, "When a model call fails (an outage, a rate limit after its retries), the same call goes to each of these in turn: provider:model or $VARIABLE. None here = LLM_FALLBACK_MODELS (comma separated); unset = no fallback. In mock runs a model whose name contains “unavailable” fails.");
        });
        changed
    }

    /// The fields of an agent's structured answer (`NodeCfg::answer_fields`): name, type, description; none = text.
    fn answer_fields(ui: &mut Ui, nid: u32, fields: &mut Vec<(String, String, String)>) -> bool {
        let mut changed = false;
        let title = if fields.is_empty() { "Answer with fields (off: text)".to_string() } else { format!("Answer with fields ({})", fields.len()) };
        kit::fold(RichText::new(title).size(11.5).strong().semi(ui).color(pal().ink)).id_salt(("answer_fields", nid)).default_open(!fields.is_empty()).show(ui, |ui| {
            let mut remove = None;
            for (i, (name, ty, about)) in fields.iter_mut().enumerate() {
                kit::card(ui, |ui| {
                    let mut optional = ty.ends_with('?');
                    let mut kind = ty.trim_end_matches('?').to_string();
                    let mut edited = false;
                    // In a narrow panel the type menu gets a row of its own, so that the name keeps its room.
                    let narrow = ui.available_width() < 220.0;
                    if narrow {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("field").size(10.5).color(pal().muted));
                            changed |= kit::line(ui, "Answer field", name, true);
                        });
                    }
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(if narrow { "type" } else { "field" }).size(10.5).color(pal().muted));
                        if !narrow {
                            changed |= kit::line_before(ui, "Answer field", name, true, 104.0); // the type menu
                        }
                        let shown = if kind.starts_with("enum:") { "enum" } else { kind.as_str() }.to_string();
                        egui::ComboBox::from_id_salt(("answer_type", nid, i)).selected_text(shown).width(92.0).show_ui(ui, |ui| {
                            for t in crate::model::ANSWER_TYPES {
                                if ui.selectable_label(kind == t, t).clicked() {
                                    kind = t.to_string();
                                    edited = true;
                                }
                            }
                            if ui.selectable_label(kind.starts_with("enum:"), "enum").clicked() && !kind.starts_with("enum:") {
                                kind = "enum:yes|no".into();
                                edited = true;
                            }
                        });
                    });
                    if let Some(choices) = kind.strip_prefix("enum:") {
                        let mut choices = choices.to_string();
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("choices").size(10.5).color(pal().muted));
                            if kit::line(ui, "Choices", &mut choices, true) {
                                kind = format!("enum:{}", choices.replace('?', ""));
                                edited = true;
                            }
                        });
                    }
                    edited |= ui.checkbox(&mut optional, RichText::new("optional").size(10.5)).changed();
                    if edited {
                        *ty = format!("{kind}{}", if optional { "?" } else { "" });
                        changed = true;
                    }
                    let mut removed = false;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("about").size(10.5).color(pal().muted));
                        // In a narrow panel "Remove" gets a row of its own, so that the description keeps its room.
                        let room = if narrow { 0.0 } else { kit::remove_room(ui) };
                        changed |= kit::line_before(ui, "About the answer field", about, false, room);
                        if !narrow {
                            removed = kit::small_button(ui, "Remove", "Remove this field");
                        }
                    });
                    if narrow {
                        removed = kit::small_button(ui, "Remove", "Remove this field");
                    }
                    if removed {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                fields.remove(i);
                changed = true;
            }
            if kit::button(ui, "+ Add field", false, false) {
                fields.push((format!("field_{}", fields.len() + 1), "str".into(), String::new()));
                changed = true;
            }
            kit::hint(ui, "With fields, the model answers through a tool with exactly these fields (LangChain response_format) and the output key holds them as a dict: a rule can read state.key[\"field\"]. Without fields the answer is text. A field named address.city sits inside the object (or list[object]) field address, listed above it.");
        });
        changed
    }

    fn tool_form(&mut self, ui: &mut Ui, idx: usize) -> bool {
        let ident = self.graph.nodes[idx].ident.clone();
        let returns = if self.graph.nodes[idx].cfg.goto_code { "Command" } else { "dict" };
        kit::label(ui, "Python step");
        ui.label(RichText::new(format!("def {ident}(state: State) -> {returns}:")).monospace().size(11.0).color(pal().muted));
        let mut changed = kit::long_area(ui, "Python code of the node", false, &mut self.graph.nodes[idx].cfg.code, 10, true);
        let c = &mut self.graph.nodes[idx].cfg;
        changed |= kit::check(ui, &mut c.goto_code, "The code picks the next node (returns Command)");
        if c.goto_code {
            kit::hint(ui, "Return Command(update={..}, goto=\"node_name\"), or goto=[Send(\"node_name\", {..})] to run it several times. Connect the output to every node it may name; the dashed lines do not run by themselves.");
        }
        kit::hint(ui, "The function body. `state` is the graph state (a dict); return the keys to update, e.g. return {\"summary\": text}.");
        changed
    }

    fn update_form(&mut self, ui: &mut Ui, idx: usize) -> bool {
        let mut changed = false;
        let c = &mut self.graph.nodes[idx].cfg;
        kit::label(ui, "Set state keys");
        kit::hint(ui, "Each value is a Python expression. Read state with state.key.");
        let mut remove: Option<usize> = None;
        for (i, (k, e)) in c.updates.iter_mut().enumerate() {
            kit::card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("key").size(10.5).color(pal().muted));
                    changed |= kit::line(ui, "State key", k, true);
                });
                ui.horizontal(|ui| {
                    ui.label(RichText::new("value").size(10.5).color(pal().muted));
                    changed |= kit::line(ui, "Value expression", e, true);
                });
                if kit::small_button(ui, "Remove", "Remove this field") {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            c.updates.remove(i);
            changed = true;
        }
        if kit::button(ui, "+ Add field", false, false) {
            c.updates.push((format!("key_{}", c.updates.len() + 1), "\"\"".into()));
            changed = true;
        }
        changed |= self.command_branches(ui, idx);
        changed
    }

    /// An Update-state node that picks its next node itself (`Node::commands`): the switch and its branches.
    fn command_branches(&mut self, ui: &mut Ui, idx: usize) -> bool {
        let mut changed = false;
        let id = self.graph.nodes[idx].id;
        kit::separator(ui);
        let mut on = self.graph.nodes[idx].commands();
        if kit::check(ui, &mut on, "Pick the next node here (Command)") {
            self.graph.set_commands(id, on);
            changed = true;
        }
        if !self.graph.nodes[idx].commands() {
            kit::hint(ui, "On: the node sets its keys and chooses where the run goes, in one step, with one output per branch.");
            return changed;
        }
        kit::hint(ui, "Branches are checked top to bottom on the state before this node's update; the last one is the default. Each branch's output goes where you connect it.");
        let dests: Vec<Vec<String>> = (0..self.graph.nodes[idx].rules.len())
            .map(|i| self.graph.targets(id, i).into_iter().filter_map(|t| self.graph.node(t)).map(|n| n.ident.clone()).collect())
            .collect();
        let (mut remove, mut add) = (None, false);
        let node = &mut self.graph.nodes[idx];
        let last = node.rules.len() - 1;
        for (i, rule) in node.rules.iter_mut().enumerate() {
            kit::card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("name").size(10.5).color(pal().muted));
                    changed |= kit::line(ui, "Route name", &mut rule.name, true);
                });
                match rule.expr.as_mut() {
                    Some(expr) => {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("if").size(10.5).color(pal().muted));
                            changed |= kit::line(ui, "Route condition", expr, true);
                        });
                    }
                    None => {
                        ui.label(RichText::new("Otherwise").size(11.0).color(pal().ink));
                    }
                }
                ui.horizontal(|ui| {
                    if dests[i].is_empty() {
                        ui.label(RichText::new("→ not connected").size(11.0).color(pal().danger));
                    } else {
                        ui.label(RichText::new("→").color(pal().muted));
                        for d in &dests[i] {
                            kit::chip(ui, d, pal().muted, pal().panel);
                        }
                    }
                    if i != last && kit::small_button(ui, "Remove", "Remove this branch") {
                        remove = Some(i);
                    }
                });
            });
        }
        if node.rules.len() < MAX_RULES && kit::button(ui, "+ Add branch", false, false) {
            add = true;
        }
        if let Some(i) = remove {
            self.graph.remove_rule(id, i);
            changed = true;
        }
        if add {
            self.graph.add_rule(id);
            changed = true;
        }
        changed
    }

    fn human_form(&mut self, ui: &mut Ui, idx: usize) -> bool {
        let mut changed = false;
        let c = &mut self.graph.nodes[idx].cfg;
        changed |= kit::long_area(ui, "Question shown to the person", true, &mut c.question, 4, false);
        kit::hint(ui, "{state.key} inserts values (for example the draft to approve).");
        ui.add_space(4.0);
        changed |= kit::field(ui, "Write the reply to state key", &mut c.answer_key, true);
        kit::hint(ui, "Uses LangGraph's interrupt(): the run pauses here, saves its state in the checkpointer, and resumes with the reply.");
        changed
    }

    fn subgraph_form(&mut self, ui: &mut Ui, idx: usize, act: &mut Option<Act>) -> bool {
        let mut changed = false;
        let base = self.graph.base_dir.clone();
        let c = &mut self.graph.nodes[idx].cfg;
        changed |= kit::field(ui, "Project folder or single workflow file (.graphelier.json) it runs (relative to this workflow's folder)", &mut c.subgraph, true);
        let dir = crate::model::subgraph_dir(base.as_deref(), &c.subgraph);
        let found = crate::model::subgraph_manifest(base.as_deref(), &c.subgraph);
        ui.horizontal_wrapped(|ui| {
            if kit::small_button(ui, "Choose folder…", "Pick a Graphelier project folder") {
                let start = base.clone().unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
                if let Some(picked) = rfd::FileDialog::new().set_title("The Graphelier project this step runs").set_directory(&start).pick_folder() {
                    c.subgraph = crate::model::relative_to(base.as_deref(), &picked);
                    changed = true;
                }
            }
            if kit::small_button(ui, "Choose file…", "Pick a workflow kept in one file (.graphelier.json or .relay.json)") {
                let start = base.clone().unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
                if let Some(picked) = rfd::FileDialog::new().set_title("The workflow this step runs").set_directory(&start).add_filter("Graphelier workflow", &["json"]).pick_file() {
                    c.subgraph = crate::model::relative_to(base.as_deref(), &picked);
                    changed = true;
                }
            }
            if found.is_some() && kit::small_button(ui, "Open in a tab", "Edit the subgraph's workflow (or double-click the node)") {
                *act = found.clone().map(Act::OpenSubgraph);
            }
        });
        if !c.subgraph.trim().is_empty() && found.is_none() {
            ui.label(RichText::new(format!("No Graphelier project in {}", dir.display())).size(11.0).color(pal().danger));
        }
        if base.is_none() && !c.subgraph.trim().is_empty() && !std::path::Path::new(c.subgraph.trim()).is_absolute() {
            kit::hint(ui, "This workflow has no folder yet: the path is read from the folder Graphelier started in until you save it.");
        }
        ui.add_space(4.0);
        changed |= Self::key_pairs(ui, ("sub_in", idx), "Passed in: subgraph key ← this workflow's key", &mut c.subgraph_inputs);
        changed |= Self::key_pairs(ui, ("sub_out", idx), "Taken back: this workflow's key ← subgraph key", &mut c.subgraph_outputs);
        kit::hint(ui, "With no rows, every key both workflows have is passed in and taken back. The subgraph starts from its own initial values, runs to its end, and shares this run's checkpointer (human input inside it pauses this run).");
        changed
    }

    /// Rows of `(left, right)` state keys with remove buttons and an add button.
    fn key_pairs(ui: &mut Ui, salt: impl std::hash::Hash + std::fmt::Debug + Copy, title: &str, rows: &mut Vec<(String, String)>) -> bool {
        let mut changed = false;
        kit::label(ui, title);
        let mut remove = None;
        for (i, (a, b)) in rows.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                let w = ((ui.available_width() - 40.0) / 2.0).max(60.0);
                let left = ui.add(egui::TextEdit::singleline(a).id_salt((salt, i, 0)).font(egui::FontId::monospace(11.5)).desired_width(w));
                kit::name(&left, &format!("{title}, row {}, left key", i + 1));
                changed |= left.changed();
                ui.label(RichText::new("←").color(pal().muted));
                let right = ui.add(egui::TextEdit::singleline(b).id_salt((salt, i, 1)).font(egui::FontId::monospace(11.5)).desired_width(w));
                kit::name(&right, &format!("{title}, row {}, right key", i + 1));
                changed |= right.changed();
                if ui.small_button("×").on_hover_text("Remove this row").clicked() {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = remove {
            rows.remove(i);
            changed = true;
        }
        if kit::small_button(ui, "+ Add key", "Map one more key") {
            rows.push((String::new(), String::new()));
            changed = true;
        }
        changed
    }

    fn conditional_form(&mut self, ui: &mut Ui, id: NodeId, idx: usize, imported: bool, act: &mut Option<Act>) -> bool {
        let mut changed = false;
        let default_model = self.graph.settings.default_model.clone();
        // Where each branch goes (read before the rules are borrowed mutably).
        let n_rules = self.graph.nodes[idx].rules.len();
        let dests: Vec<Vec<String>> = (0..n_rules)
            .map(|i| self.graph.targets(id, i).into_iter().filter_map(|t| self.graph.node(t)).map(|n| n.ident.clone()).collect())
            .collect();
        let reads = self.graph.state_reads(&self.graph.nodes[idx]);
        let node = &mut self.graph.nodes[idx];

        if !imported {
            kit::label(ui, "How is the branch chosen?");
            let llm = node.cfg.llm_router;
            // 0 rules, 1 a model, 2 for each item of a list (map_over set)
            let mut mode = if llm { 1 } else if node.maps() { 2 } else { 0 };
            if ui.radio_value(&mut mode, 0, "By rules on the state (first match wins)").changed() {
                node.cfg.llm_router = false;
                node.cfg.map_over.clear();
                changed = true;
            }
            if ui.radio_value(&mut mode, 1, "By asking a model").changed() {
                node.cfg.llm_router = true;
                changed = true;
            }
            if ui.radio_value(&mut mode, 2, "Once for each item of a list (in parallel)").changed() {
                *act = Some(Act::MakeMap(id));
            }
            ui.add_space(4.0);
            if node.maps() {
                changed |= kit::field(ui, "List (state key)", &mut node.cfg.map_over, true);
                changed |= kit::field(ui, "Each run gets its item as state key", &mut node.cfg.map_as, true);
                changed |= kit::field(ui, "What each run receives (Python; empty = the state plus the item)", &mut node.cfg.map_payload, true);
                if !node.cfg.map_payload.trim().is_empty() {
                    kit::hint(ui, "A dict built from item and state.<key>, e.g. {\"doc\": item, \"language\": state.language}. Only keys of the state reach the node.");
                }
                kit::hint(
                    ui,
                    "The first branch's nodes run once per item, all at the same time (LangGraph Send), each with the whole state plus its item; an empty list takes the second branch. What they write needs a reducer, e.g. “list (each node appends)”.",
                );
            }
            if node.cfg.llm_router {
                changed |= Self::model_picker(ui, ("router_model", id), &mut node.cfg.router_model, &default_model);
                changed |= Self::temperature_picker(ui, &mut node.cfg.temperature, Some(crate::nodegen::ROUTER_TEMPERATURE_VAR));
                changed |= Self::reasoning_picker(ui, ("router_reasoning", id), &mut node.cfg.reasoning);
                changed |= kit::long_area(ui, "Instruction for the model", true, &mut node.cfg.router_prompt, 4, false);
                kit::hint(ui, "The model sees this text plus each branch's name and description, and must answer with one branch name. The last branch is taken when the reply names no branch or several; the run log then shows the reply.");
                changed |= kit::field(ui, "How to answer ({routes} = the branch names; empty = \"Answer with exactly one of: {routes}\")", &mut node.cfg.router_instruction, false);
                changed |= kit::check(ui, &mut node.cfg.router_multi, "May choose several branches (they run in parallel)");
                changed |= kit::field(ui, "Give each chosen branch a task, in state key (empty = no tasks)", &mut node.cfg.router_send, true);
                if !node.cfg.router_send.trim().is_empty() {
                    kit::hint(ui, "The model writes one task per piece of work; each node of the chosen branch runs once per task, reading it as state.<key>. A branch may get several tasks, so what those nodes write needs a reducer.");
                }
                changed |= kit::check(ui, &mut node.cfg.router_structured, "Answer through a tool (structured output)");
                if node.cfg.router_structured {
                    kit::hint(ui, "The model answers with a route chosen from a fixed list and a one-line reason (with_structured_output), so the reply cannot drift. The model must support tool calling.");
                }
            }
            kit::separator(ui);
        }

        let llm = node.cfg.llm_router && !imported;
        let map = node.maps();
        ui.horizontal(|ui| {
            kit::label(ui, "Branches");
            kit::chip(ui, &format!("{} branch{}", n_rules, if n_rules == 1 { "" } else { "es" }), pal().primary, pal().primary_soft);
        });
        if !map {
            kit::hint(ui, if llm { "Describe when each branch should be chosen." } else { "Rules run top to bottom. The first match wins." });
        }
        kit::hint(ui, "Hold Shift while dropping a connection to give a branch another destination: the branch then runs all of them in parallel.");

        let mut remove: Option<usize> = None;
        let last = node.rules.len().saturating_sub(1);
        for (i, rule) in node.rules.iter_mut().enumerate() {
            let is_default = rule.expr.is_none() || map;
            kit::card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("name").size(10.5).color(pal().muted));
                    changed |= kit::line(ui, "Route name", &mut rule.name, true);
                });
                match rule.expr.as_mut() {
                    _ if map => {
                        let what = if i == last { "If the list is empty" } else { "Runs once per item, in parallel" };
                        ui.label(RichText::new(what).size(11.0).color(pal().ink));
                    }
                    Some(expr) => {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(if llm { "when" } else { "if" }).size(10.5).color(pal().muted));
                            changed |= kit::line(ui, if llm { "Route when" } else { "Route condition" }, expr, !llm);
                        });
                    }
                    None => {
                        ui.label(RichText::new(if llm { "Fallback if the model's answer matches nothing" } else { "If no rule matches" }).size(11.0).color(pal().ink));
                    }
                }
                ui.horizontal(|ui| {
                    if dests[i].is_empty() {
                        ui.label(RichText::new("→ not connected").size(11.0).color(pal().danger));
                    } else {
                        ui.label(RichText::new("→").color(pal().muted));
                        for d in &dests[i] {
                            kit::chip(ui, d, pal().muted, pal().panel);
                        }
                    }
                    if !is_default && kit::small_button(ui, "Remove", "Remove this branch") {
                        remove = Some(i);
                    }
                });
            });
        }
        if let Some(i) = remove {
            *act = Some(Act::RemoveRule(id, i));
        }
        let can_add = n_rules < MAX_RULES && !map;
        ui.add_enabled_ui(can_add, |ui| {
            if kit::button(ui, if map { "Two branches in this mode" } else if can_add { "+ Add branch" } else { "Branch limit reached" }, false, false) {
                *act = Some(Act::AddRule(id));
            }
        });
        if !llm && !map {
            kit::hint(ui, "Write conditions in Python using state.key, e.g. state.priority == \"high\" or len(state.items) > 3.");
            kit::hint(ui, "status(state.report) == \"pass\" reads a report's STATUS: / VERDICT: line, exactly (no model call).");
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Reads").size(11.5).color(pal().muted));
                if reads.is_empty() {
                    ui.label(RichText::new("—").color(pal().muted));
                }
                for k in reads {
                    kit::chip(ui, &format!("state.{k}"), pal().primary, pal().primary_soft);
                }
            });
        }
        changed
    }

    fn connections(&self, ui: &mut Ui, id: NodeId) {
        let incoming: Vec<String> = self.graph.edges.iter().filter(|e| e.to == id).filter_map(|e| self.graph.node(e.from).map(|n| n.ident.clone())).collect();
        let outgoing: Vec<String> = self.graph.edges.iter().filter(|e| e.from == id).filter_map(|e| self.graph.node(e.to).map(|n| n.ident.clone())).collect();
        for (label, arrow, items) in [("Incoming", "←", incoming), ("Outgoing", "→", outgoing)] {
            kit::label(ui, label);
            if items.is_empty() {
                ui.label(RichText::new("none").size(11.5).color(pal().muted));
            }
            for it in items {
                ui.label(RichText::new(format!("{arrow} {it}")).monospace().size(11.0).color(pal().muted));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_edge_heading_fits_the_panel() {
        // every character is 10 wide
        let width = |s: &str| s.chars().count() as f32 * 10.0;
        let fits = |from: &str, to: &str, room: f32| {
            let heading = edge_heading(from, to, room, &width);
            assert!(width(&heading) <= room, "{heading} is wider than {room}");
            heading
        };
        assert_eq!(fits("plan", "write", 200.0), "plan  →  write");
        assert_eq!(fits("research_the_whole_market", "summarise_every_finding", 250.0), "research_…  →  summarise…");
        // a short name leaves the rest of its half to the long one
        assert_eq!(fits("plan", "summarise_every_finding", 250.0), "plan  →  summarise_every…");
        assert_eq!(fits("research_the_whole_market", "end", 250.0), "research_the_who…  →  end");
    }
}
