//! The "State & tools" tab: the shared state schema, the tools agents can call, workflow-wide
//! settings and a live preview of the generated Python.

use egui::{pos2, Align2, Rect, RichText, ScrollArea, Ui, UiBuilder};

use crate::app::App;
use crate::export;
use crate::model::{is_py_ident, ToolDef, MESSAGES_TYPE};
use crate::theme::*;
use crate::ui_kit as kit;

const TYPE_PRESETS: [(&str, &str); 8] = [
    ("text", "str"),
    ("integer", "int"),
    ("number", "float"),
    ("true / false", "bool"),
    ("list", "list"),
    ("dict", "dict"),
    ("chat messages (appended)", MESSAGES_TYPE),
    ("list (each node appends)", "Annotated[list, operator.add]"),
];

impl App {
    pub fn settings_view(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter_at(r);
        let now = ui.input(|i| i.time);
        let x = r.left() + 24.0;
        text_tracked(&p, pos2(x, r.top() + 27.5), "STATE & TOOLS", 10.0, W::Medium, true, 1.15, PRIMARY);
        text(&p, pos2(x, r.top() + 55.0), Align2::LEFT_CENTER, "Workflow data", 22.0, W::Bold, false, INK);

        let body = Rect::from_min_max(pos2(x, r.top() + 84.0), pos2(r.right() - 24.0, r.bottom() - 8.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(body));
        child.set_clip_rect(body.intersect(ui.clip_rect()));
        let mut changed = false;
        let width = body.width().min(760.0);
        ScrollArea::vertical().id_salt("settings_scroll").auto_shrink([false, false]).show(&mut child, |ui| {
            ui.set_width(width);
            changed |= self.general_section(ui);
            changed |= self.state_section(ui);
            changed |= self.tools_section(ui);
            self.code_preview(ui);
            ui.add_space(30.0);
        });
        if changed {
            self.mark_dirty(now);
        }
    }

    fn general_section(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        kit::section(ui, "Workflow");
        changed |= kit::field(ui, "Name", &mut self.workflow_name, false);
        changed |= kit::field(ui, "Workspace", &mut self.workspace, false);
        let s = &mut self.graph.settings;
        changed |= kit::area(ui, "Description (written to the module docstring)", &mut s.description, 2, false);
        ui.add_space(4.0);
        let forced = self.graph.nodes.iter().any(|n| n.kind == crate::model::Kind::Human || n.cfg.pause_before || n.cfg.pause_after);
        let s = &mut self.graph.settings;
        let mut on = s.checkpointer || forced;
        ui.add_enabled_ui(!forced, |ui| {
            if kit::check(ui, &mut on, "Save progress with a checkpointer (InMemorySaver)") {
                s.checkpointer = on;
                changed = true;
            }
        });
        kit::hint(ui, if forced { "Required: this workflow has human-input nodes or breakpoints." } else { "Lets a run be paused, resumed and inspected by thread. In memory only (lost when the process ends)." });
        ui.horizontal(|ui| {
            kit::label(ui, "Recursion limit");
            let mut n = s.recursion_limit;
            if ui.add(egui::DragValue::new(&mut n).range(1..=1000)).changed() {
                s.recursion_limit = n;
                changed = true;
            }
            kit::hint(ui, "Maximum steps per run: stops runaway loops (LangGraph's default is 25).");
        });
        if self.graph.provenance.is_some() {
            kit::hint(ui, "This graph was opened from Python: these settings apply to nodes and graphs built in Relay; the original compile() call is kept as is.");
        }
        changed
    }

    fn state_section(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        kit::separator(ui);
        kit::section(ui, "State schema");
        kit::hint(ui, "The data every node reads and updates. Each key becomes a field of the generated State class.");
        let mut remove: Option<usize> = None;
        for (i, (k, t)) in self.graph.state_fields.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.set_width(ui.available_width());
                let mut name = k.clone();
                ui.add_sized([170.0, 22.0], egui::TextEdit::singleline(&mut name).font(egui::FontId::monospace(11.5)));
                if name != *k {
                    *k = name;
                    changed = true;
                }
                let mut ty = t.clone();
                ui.add_sized([250.0, 22.0], egui::TextEdit::singleline(&mut ty).font(egui::FontId::monospace(11.5)));
                if ty != *t {
                    *t = ty;
                    changed = true;
                }
                egui::ComboBox::from_id_salt(("ty", i)).selected_text("type…").width(80.0).show_ui(ui, |ui| {
                    for (label, ty) in TYPE_PRESETS {
                        if ui.selectable_label(t == ty, label).clicked() {
                            *t = ty.to_string();
                            changed = true;
                        }
                    }
                });
                if kit::small_button(ui, "✕", "Remove this field") {
                    remove = Some(i);
                }
            });
            if !is_py_ident(k) {
                ui.label(RichText::new(format!("“{k}” is not a valid Python name")).size(11.0).color(DANGER));
            }
        }
        if let Some(i) = remove {
            self.graph.state_fields.remove(i);
            changed = true;
        }
        ui.horizontal(|ui| {
            if kit::button(ui, "+ Add field", false, false) {
                let n = self.graph.state_fields.len() + 1;
                self.graph.state_fields.push((format!("field_{n}"), "str".into()));
                changed = true;
            }
            if !self.graph.state_fields.iter().any(|(k, _)| k == "messages") && kit::button(ui, "+ Chat history (messages)", false, false) {
                self.graph.state_fields.push(("messages".into(), MESSAGES_TYPE.into()));
                changed = true;
            }
        });
        // Keys that nodes use but that are not declared above.
        let inferred: Vec<(String, String)> = self
            .graph
            .all_state_fields()
            .into_iter()
            .filter(|(k, _)| !self.graph.state_fields.iter().any(|(d, _)| d == k))
            .collect();
        if !inferred.is_empty() {
            ui.add_space(6.0);
            kit::hint(ui, "Added automatically because nodes read or write them:");
            ui.horizontal_wrapped(|ui| {
                for (k, t) in inferred {
                    let short = if t.len() > 20 { "…" } else { &t };
                    kit::chip(ui, &format!("{k}: {short}"), PRIMARY, PRIMARY_SOFT);
                }
            });
        }
        changed
    }

    fn tools_section(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        kit::separator(ui);
        kit::section(ui, "Tools for agents");
        kit::hint(ui, "Python functions an AI agent can decide to call (LangChain @tool). Enable them per agent in the inspector.");
        let mut remove: Option<usize> = None;
        let used: Vec<String> = self.graph.nodes.iter().flat_map(|n| n.cfg.tools.clone()).collect();
        let mut renames: Vec<(String, String)> = vec![];
        for (i, t) in self.graph.tools.iter_mut().enumerate() {
            kit::card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("@tool").monospace().size(11.0).color(PRIMARY));
                    let old = t.name.clone();
                    if kit::line(ui, &mut t.name, true) {
                        changed = true;
                        renames.push((old, t.name.clone()));
                    }
                });
                if !is_py_ident(&t.name) {
                    ui.label(RichText::new("Use letters, digits and _ (not starting with a digit).").size(11.0).color(DANGER));
                }
                changed |= kit::field(ui, "Description (the model reads this)", &mut t.description, false);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(300.0);
                        changed |= kit::field(ui, "Parameters", &mut t.params, true);
                    });
                    ui.vertical(|ui| {
                        changed |= kit::field(ui, "Returns", &mut t.returns, true);
                    });
                });
                changed |= kit::area(ui, "Body", &mut t.code, 6, true);
                ui.horizontal(|ui| {
                    if kit::small_button(ui, "Remove tool", "Delete this tool") {
                        remove = Some(i);
                    }
                    if used.contains(&t.name) {
                        kit::hint(ui, "used by an agent");
                    }
                });
            });
        }
        for (old, new) in renames {
            for n in &mut self.graph.nodes {
                for t in n.cfg.tools.iter_mut().filter(|t| **t == old) {
                    *t = new.clone();
                }
            }
        }
        if let Some(i) = remove {
            let gone = self.graph.tools.remove(i).name;
            for n in &mut self.graph.nodes {
                n.cfg.tools.retain(|t| *t != gone);
            }
            changed = true;
        }
        egui::ComboBox::from_id_salt("add_tool").selected_text("+ Add tool…").show_ui(ui, |ui| {
            for preset in ToolDef::PRESETS {
                if ui.selectable_label(false, preset).clicked() {
                    let mut t = ToolDef::preset(preset);
                    let base = t.name.clone();
                    let mut k = 2;
                    while self.graph.tools.iter().any(|x| x.name == t.name) {
                        t.name = format!("{base}_{k}");
                        k += 1;
                    }
                    self.graph.tools.push(t);
                    changed = true;
                }
            }
        });
        changed
    }

    fn code_preview(&self, ui: &mut Ui) {
        kit::separator(ui);
        egui::CollapsingHeader::new(RichText::new("GENERATED PYTHON (preview)").size(10.0).strong().color(MUTED)).id_salt("code_preview").default_open(false).show(ui, |ui| {
            let cwd = std::env::current_dir().unwrap_or_default();
            let plan = export::plan(&self.graph, &self.workflow_name, &cwd);
            kit::hint(ui, &format!("Written to {} by Export.", plan.path.display()));
            let mut code = plan.code;
            ui.add(egui::TextEdit::multiline(&mut code).font(egui::FontId::monospace(10.5)).desired_width(f32::INFINITY).desired_rows(18).interactive(true));
        });
    }
}
