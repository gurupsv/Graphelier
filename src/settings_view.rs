//! The "State & tools" tab: the shared state schema, the tools agents can call, workflow-wide
//! settings and a live preview of the generated Python.

use egui::{pos2, Align2, Rect, RichText, ScrollArea, Ui, UiBuilder};

use crate::app::App;
use crate::env::{self, EnvVar};
use crate::export;
use crate::model::{is_py_ident, Part, Place, ToolDef, MESSAGES_TYPE};
use crate::theme::*;
use crate::ui_kit as kit;

const TYPE_PRESETS: [(&str, &str); 10] = [
    ("text", "str"),
    ("integer", "int"),
    ("number", "float"),
    ("true / false", "bool"),
    ("list", "list"),
    ("dict", "dict"),
    ("chat messages (appended)", MESSAGES_TYPE),
    ("list (each node appends)", "Annotated[list, operator.add]"),
    ("dict (each node merges its keys in)", "Annotated[dict, operator.or_]"),
    ("integer (each node adds)", "Annotated[int, operator.add]"),
];

/// The pages of the State & tools tab, in the order of its side list: what the tab is named after comes first.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
pub enum StatePage {
    #[default]
    State,
    Tools,
    McpServers,
    Workflow,
    SharedInstructions,
    Variables,
    Observability,
    Python,
}

impl StatePage {
    pub const ALL: [StatePage; 8] = [Self::State, Self::Tools, Self::McpServers, Self::Workflow, Self::SharedInstructions, Self::Variables, Self::Observability, Self::Python];

    pub fn title(self) -> &'static str {
        match self {
            Self::State => "State schema",
            Self::Tools => "Tools",
            Self::McpServers => "MCP servers",
            Self::Workflow => "Workflow",
            Self::SharedInstructions => "Shared instructions",
            Self::Variables => "Variables",
            Self::Observability => "Observability",
            Self::Python => "Generated Python",
        }
    }

    /// The page where a part of the workflow's settings is edited.
    pub fn of(part: Part) -> Self {
        match part {
            Part::State => Self::State,
            Part::Tools => Self::Tools,
            Part::McpServers => Self::McpServers,
            Part::Variables => Self::Variables,
            Part::SharedInstructions => Self::SharedInstructions,
        }
    }
}

impl App {
    pub fn settings_view(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter_at(r);
        let now = ui.input(|i| i.time);
        let nav = Rect::from_min_max(r.min, pos2(r.left() + 210.0, r.bottom()));
        let current = StatePage::ALL.iter().position(|page| *page == self.state_page).unwrap_or(0);
        if let Some(picked) = crate::settings_tab::side_nav(ui, nav, "state_page", &StatePage::ALL.map(StatePage::title), current) {
            self.state_page = StatePage::ALL[picked];
        }
        let page = self.state_page;
        let x = nav.right() + 28.0;
        text_tracked(&p, pos2(x, r.top() + 27.5), "STATE & TOOLS", 10.0, W::Medium, true, 1.15, pal().primary);
        text(&p, pos2(x, r.top() + 55.0), Align2::LEFT_CENTER, page.title(), 22.0, W::Bold, false, pal().ink);

        let body = Rect::from_min_max(pos2(x, r.top() + 84.0), pos2(r.right() - 24.0, r.bottom() - 8.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(body));
        child.set_clip_rect(body.intersect(ui.clip_rect()));
        let mut changed = false;
        let width = body.width().min(760.0);
        // each page keeps its own place
        ScrollArea::vertical().id_salt(("settings_scroll", page)).auto_shrink([false, false]).show(&mut child, |ui| {
            ui.set_width(width);
            match page {
                StatePage::State => changed |= self.state_section(ui),
                StatePage::Tools => changed |= self.tools_body(ui, now),
                StatePage::McpServers => changed |= self.mcp_section(ui),
                StatePage::Workflow => changed |= self.general_section(ui),
                StatePage::SharedInstructions => changed |= self.shared_prompt_section(ui),
                StatePage::Variables => {
                    changed |= self.env_section(ui);
                    changed |= self.production_section(ui, now);
                }
                StatePage::Observability => self.observability_section(ui),
                StatePage::Python => self.code_preview(ui),
            }
            ui.add_space(30.0);
        });
        if changed {
            self.mark_dirty(now);
        }
    }

    fn general_section(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        changed |= kit::field(ui, "Name", &mut self.workflow_name, false);
        changed |= kit::field(ui, "Workspace", &mut self.workspace, false);
        let s = &mut self.graph.settings;
        changed |= kit::field(ui, "Version (for example 1.2.0; shown on the canvas)", &mut s.version, false);
        changed |= kit::area(ui, "Description (written to the module docstring)", &mut s.description, 2, false);
        ui.add_space(4.0);
        changed |= kit::field(ui, "Default model", &mut s.default_model, true);
        kit::hint(ui, "Used by every agent and LLM router that has no model of its own. \"$LLM_MODEL|anthropic:claude-sonnet-5-5\" reads the model from the LLM_MODEL environment variable (see the Variables page) and falls back to the name after |.");
        kit::hint(ui, "Every model call takes its request timeout and retry count from the LLM_TIMEOUT (seconds) and LLM_MAX_RETRIES environment variables (Variables page > Add variable: Model timeout and retries). Unset means the provider's default.");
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
            if ui.add(egui::DragValue::new(&mut n).range(1..=crate::model::MAX_RECURSION_LIMIT)).changed() {
                s.recursion_limit = n;
                changed = true;
            }
            kit::hint(ui, "Maximum steps per run: stops runaway loops (LangGraph's default is 25).");
        });
        ui.horizontal(|ui| {
            kit::label(ui, "Parallel limit");
            let mut n = s.max_concurrency;
            if ui.add(kit::unset_number(&mut n, "no limit", "").range(0..=crate::model::MAX_RECURSION_LIMIT)).changed() {
                s.max_concurrency = n;
                changed = true;
            }
            kit::hint(ui, "Most tasks at the same time, such as fan-out copies. Unset: GRAPHLR_MAX_CONCURRENCY, else no limit.");
        });
        if self.graph.provenance.is_some() {
            kit::hint(ui, "This graph was opened from Python: these settings apply to nodes and graphs built in Graphelier; the original compile() call is kept as is.");
        }
        changed
    }

    /// Instructions every agent and Model node ends its system prompt with.
    fn shared_prompt_section(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        kit::hint(ui, "Added after the system prompt of every agent and Model node: the file, then the text. A node can switch them off.");
        changed |= kit::field(ui, "File in the project folder", &mut self.graph.settings.shared_prompt_file, true);
        let file = self.graph.settings.shared_prompt_file.trim();
        if let Some(problem) = crate::model::shared_file_issue(file) {
            kit::hint(ui, &problem);
        } else if file.is_empty() {
            kit::hint(ui, "For example AGENTS.md. Empty uses LLM_SHARED_PROMPT_FILE, if set.");
        } else {
            kit::hint(ui, &self.shared_file_status(file, &crate::brand::shell));
        }
        ui.add_space(4.0);
        changed |= kit::area(ui, "Text", &mut self.graph.settings.shared_prompt, 3, false);
        changed
    }

    /// The folder a run looks for the shared instructions file in (`GRAPHLR_PROJECT_DIR`, else the workflow's folder), with
    /// how to name it to the user. An `Err` says why it cannot be told from here.
    fn shared_file_folder(&self, shell: &dyn Fn(&str) -> Option<String>) -> Result<(std::path::PathBuf, String), String> {
        let var = crate::model::PROJECT_DIR_VAR;
        Ok(match self.project_dir_setting(shell) {
            Some((value, from)) => {
                let dir = std::path::PathBuf::from(&value);
                if dir.is_relative() {
                    return Err(format!("{var} (from {from}) is not an absolute path, so the file can't be checked here."));
                }
                let secret = self.graph.env.iter().chain(&self.profile_vars()).any(|v| crate::brand::same_var(v.name.trim(), var) && v.secret);
                let shown = if secret { "the folder".to_string() } else { value };
                (dir, format!("{shown} ({var} from {from})"))
            }
            None => {
                let source = self.graph.provenance.as_ref().and_then(|p| p.path.as_deref());
                let dir = crate::runview::project_dir(self.project_path.as_deref(), source);
                let place = format!("{} ({var} is not set)", dir.display());
                (dir, place)
            }
        })
    }

    /// Whether the shared instructions file is there, looked for where a run looks.
    fn shared_file_status(&self, file: &str, shell: &dyn Fn(&str) -> Option<String>) -> String {
        let (dir, place) = match self.shared_file_folder(shell) {
            Ok(found) => found,
            Err(why) => return why,
        };
        match std::fs::metadata(dir.join(file)) {
            Ok(m) if m.is_file() => format!("{} bytes in {place}; every model call pays for them.", m.len()),
            _ => format!("Not found in {place}. A run stops unless the file is there."),
        }
    }

    /// The problems of the open workflow, each with the place it is about: the graph's own, and a shared instructions
    /// file that is not there, which only this computer can tell and which stops a run.
    pub(crate) fn problems(&self) -> Vec<(Place, String)> {
        let mut found = self.graph.located_issues();
        found.extend(self.missing_shared_file(&crate::brand::shell).map(|m| (Place::Workflow(Part::SharedInstructions), m)));
        found
    }

    /// [`App::problems`] as the status bar reports them: a workflow nothing was done to is not yet wrong for being
    /// unconnected.
    pub(crate) fn reported_problems(&self) -> Vec<(Place, String)> {
        let mut found = self.problems();
        if self.untouched() {
            found.retain(|(place, _)| !matches!(place, Place::Node(_)));
        }
        found
    }

    /// What to say when a run would stop for want of the shared instructions file. Nothing when no node reads one, when
    /// its path is already reported as wrong, or when it cannot be checked from here.
    fn missing_shared_file(&self, shell: &dyn Fn(&str) -> Option<String>) -> Option<String> {
        let var = crate::runview::SHARED_FILE_VAR;
        if !self.graph.reads_shared_file(true) {
            return None;
        }
        let own = self.graph.settings.shared_prompt_file.trim();
        let (file, named) = if own.is_empty() {
            let value = self.effective_env().into_iter().find(|(k, _)| k == var).map(|(_, v)| v).or_else(|| shell(var))?;
            // the variable may be a secret one, so its value is not repeated
            (value.trim().to_string(), format!("The shared instructions file that {var} names"))
        } else if crate::model::shared_file_issue(own).is_some() {
            return None;
        } else {
            (own.to_string(), format!("The shared instructions file “{own}”"))
        };
        if file.is_empty() {
            return None;
        }
        let (dir, place) = self.shared_file_folder(shell).ok()?;
        (!dir.join(&file).is_file()).then(|| format!("{named} is not in {place}. A run stops unless the file is there."))
    }

    /// The workflow's contract with production: every variable it needs, whether it is declared, and what a profile
    /// standing in for production provides (the "Production check").
    fn production_section(&mut self, ui: &mut Ui, now: f64) -> bool {
        use crate::ci::{Origin, Status};
        use crate::config::Source;
        kit::separator(ui);
        kit::section(ui, "Variables this workflow uses");
        kit::hint(ui, "What a real run needs from its environment: the variables above plus the keys and model names the agents imply. Production, CI or a server supplies its own values (Graphelier's profiles are for local runs); this list is what it has to set. Declare a variable to give it a description and mark it optional; secret values are never saved or exported.");
        let used = crate::ci::contract(&self.graph);
        if used.is_empty() {
            kit::hint(ui, "This workflow reads no environment variables yet.");
            return false;
        }
        // The profile standing in for production
        let own = self.profile_id();
        let key = ui.scope_id().with("production_profile");
        let mut chosen = ui.data(|d| d.get_temp::<String>(key)).filter(|id| self.config.profile(id).is_some()).unwrap_or(own);
        ui.horizontal(|ui| {
            kit::label(ui, "Check against profile");
            let name = self.config.profile(&chosen).map(|p| p.name.clone()).unwrap_or_default();
            egui::ComboBox::from_id_salt("production_profile").selected_text(name).show_ui(ui, |ui| {
                for p in &self.config.profiles {
                    ui.selectable_value(&mut chosen, p.id.clone(), &p.name);
                }
            });
        });
        ui.data_mut(|d| d.insert_temp(key, chosen.clone()));
        let rows = crate::ci::check(&used, &self.config, &chosen, &crate::brand::shell);
        let mut changed = false;
        let mut declare: Option<usize> = None;
        for (u, st) in &rows {
            egui::Frame::new().stroke(egui::Stroke::new(1.0, pal().border)).corner_radius(cr(6.0)).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&u.name).monospace().size(12.0).strong().semi_mono(ui).color(pal().ink));
                    kit::chip(ui, if u.secret { "secret" } else { "plain" }, if u.secret { pal().glyph_amber } else { pal().muted }, pal().surface);
                    let (label, color) = match st {
                        Status::Provided(Source::Profile) => ("provided by the profile", pal().success),
                        Status::Provided(Source::Default) => ("provided (follows Default)", pal().success),
                        Status::Provided(Source::Shell) => ("provided by the shell", pal().success),
                        Status::WorkflowDefault => ("only has a default in the workflow", pal().glyph_amber),
                        Status::Optional => ("optional, not set", pal().muted),
                        Status::Missing => ("missing: production must set it", pal().danger),
                    };
                    ui.label(RichText::new(label).size(11.0).color(color));
                });
                match u.origin {
                    Origin::Declared => {
                        if let Some(e) = self.graph.env.iter_mut().find(|e| e.name.trim() == u.name) {
                            ui.horizontal(|ui| {
                                let w = (ui.available_width() - 90.0).max(120.0);
                                changed |= ui.add(egui::TextEdit::singleline(&mut e.description).hint_text("what it is for").desired_width(w)).changed();
                                changed |= ui.checkbox(&mut e.optional, RichText::new("optional").size(11.0).color(pal().muted)).changed();
                            });
                        }
                    }
                    Origin::ModelKey | Origin::ModelName | Origin::Mcp => {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&u.description).size(11.0).color(pal().muted));
                            if kit::small_button(ui, "Declare", "Add it to the Environment table so it can have a description and be marked optional") {
                                declare = rows.iter().position(|(x, _)| x.name == u.name);
                            }
                        });
                    }
                }
            });
            ui.add_space(3.0);
        }
        if let Some(i) = declare {
            let u = &rows[i].0;
            let mut v = EnvVar::new(&u.name, "", u.secret);
            v.description = u.description.clone();
            self.graph.env.push(v);
            changed = true;
        }
        let missing: Vec<String> = rows.iter().filter(|(_, s)| *s == Status::Missing).map(|(u, _)| format!("{}{}", u.name, if u.secret { " (secret)" } else { "" })).collect();
        if missing.is_empty() {
            ui.label(RichText::new("Nothing is missing for this profile.").size(11.5).color(pal().success));
        } else {
            ui.label(RichText::new(format!("Production has to set: {}", missing.join(", "))).size(11.5).color(pal().danger));
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if kit::small_button(ui, "Copy .env.example", "Names, descriptions and non-secret defaults (no secret values)") {
                ui.ctx().copy_text(crate::ci::env_example(&self.graph));
                self.show_toast(".env.example copied to the clipboard", now);
            }
            if kit::small_button(ui, "Copy requirements.txt", "The default package list, plus what this workflow's models need") {
                ui.ctx().copy_text(crate::runtime::requirements(&self.graph));
                self.show_toast("requirements.txt copied to the clipboard", now);
            }
            if kit::small_button(ui, "Copy CI env block", "The env: lines of a GitHub Actions job: secrets from secrets.NAME, plain variables from vars.NAME") {
                ui.ctx().copy_text(crate::ci::env_lines(&crate::ci::needs(&self.graph), ""));
                self.show_toast("CI env block copied to the clipboard", now);
            }
        });
        kit::hint(ui, "Export > Add GitHub Actions workflow writes the whole job; these copy the pieces.");
        changed
    }

    /// Langfuse tracing: what a run started now would do, and how to turn it on.
    fn observability_section(&mut self, ui: &mut Ui) {
        kit::hint(ui, "Runs started from Graphelier are traced to Langfuse (every node, LLM call and tool call) when LANGFUSE_PUBLIC_KEY and LANGFUSE_SECRET_KEY are set on the Variables page or in the shell that launched Graphelier. Add them with “+ Add variable…” -> “Langfuse tracing”. Set LANGFUSE_BASE_URL (or the older LANGFUSE_HOST) for a self-hosted instance (the default is Langfuse Cloud). The Python from the Run tab needs `pip install langfuse`.");
        kit::hint(ui, "Only runs from Graphelier are traced. The exported module does not contain Langfuse code, so a graph you run yourself needs its own callback handler. GRAPHLR_LANGFUSE=0 switches tracing off without removing the keys.");
        ui.add_space(4.0);
        let (text, color) = tracing_line(&env::tracing_for(&self.profile_vars(), &self.graph.env));
        ui.label(RichText::new(text).size(12.0).color(color));
    }

    /// Environment variables: the workflow's own, and the global ones shared by every run.
    fn env_section(&mut self, ui: &mut Ui) -> bool {
        kit::section(ui, "Environment");
        kit::hint(ui, "Set for the Python process of every run started from Graphelier. Workflow variables override global ones of the same name; both override the environment Graphelier was started from. Secret values are masked, are never saved in the project file and never appear in exported code (the code only reads os.environ).");
        ui.add_space(4.0);
        let mut changed = false;

        kit::label(ui, "This workflow");
        kit::hint(ui, "Saved with the project (secret values are not). Use them for a base URL or model that belongs to this workflow.");
        changed |= env_table(ui, "env_workflow", &mut self.graph.env);
        let problems = env::problems(&self.graph.env, "Workflow");
        for p in &problems {
            ui.label(RichText::new(p).size(11.0).color(pal().danger));
        }
        if self.graph.env.iter().any(|v| v.is_secret() && v.value.is_empty() && !v.name.trim().is_empty()) {
            kit::hint(ui, "A secret with no value (for example after opening a project file) is skipped when running: enter it again or set it as a global variable.");
        }

        ui.add_space(10.0);
        kit::label(ui, "Profile (shared by all workflows, stored on this computer)");
        let id = self.profile_id();
        let (name, set, gaps) = {
            let name = self.config.profile(&id).map_or(String::new(), |p| p.name.clone());
            (name, self.profile_vars().len(), self.config.gaps(&id))
        };
        ui.horizontal(|ui| {
            kit::chip(ui, &name, pal().primary, pal().primary_soft);
            ui.label(RichText::new(format!("gives a run {set} variable{}", if set == 1 { "" } else { "s" })).size(11.5).color(pal().muted));
            if kit::small_button(ui, "Edit profiles…", "Open Settings > Profiles") {
                self.open_settings(Some(crate::settings_tab::Page::Profiles));
            }
        });
        kit::hint(ui, "The profile a tab runs with is chosen next to Mock | Live. Keys and other shared values are edited in Settings > Profiles; the values above, from this workflow, win over the profile's.");
        if !gaps.is_empty() {
            ui.label(RichText::new(format!("Not set in this profile: {}", gaps.join(", "))).size(11.5).color(pal().danger));
        }
        let missing = self.graph.missing_env(&self.profile_vars());
        if !missing.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new(format!("Real runs will probably need: {}", missing.join(", "))).size(11.5).color(pal().danger));
        }
        changed
    }

    fn state_section(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        kit::hint(ui, "The data every node reads and updates. Each key becomes a field of the generated State class.");
        let mut remove: Option<usize> = None;
        for (i, (k, t)) in self.graph.state_fields.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.set_width(ui.available_width());
                let mut name = k.clone();
                let field = ui.add_sized([170.0, 22.0], egui::TextEdit::singleline(&mut name).font(egui::FontId::monospace(11.5)));
                kit::name(&field, "Name of the state key");
                if name != *k {
                    *k = name;
                    changed = true;
                }
                let mut ty = t.clone();
                let field = ui.add_sized([250.0, 22.0], egui::TextEdit::singleline(&mut ty).font(egui::FontId::monospace(11.5)));
                kit::name(&field, "Type of the state key");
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
                if kit::small_button(ui, "×", "Remove this field") {
                    remove = Some(i);
                }
            });
            if !is_py_ident(k) {
                ui.label(RichText::new(format!("“{k}” is not a valid Python name")).size(11.0).color(pal().danger));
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
                    kit::chip(ui, &format!("{k}: {short}"), pal().primary, pal().primary_soft);
                }
            });
        }
        changed
    }

    /// MCP servers (`mcp.rs`): agents enable one in the inspector and get its tools.
    fn mcp_section(&mut self, ui: &mut Ui) -> bool {
        let mut changed = false;
        kit::hint(ui, "Tools from Model Context Protocol servers. An agent enables a server in the inspector and gets the tools it offers (needs the package langchain-mcp-adapters). Secrets stay in the environment: name the variables, never paste a key here. Remote HTTP URLs require HTTPS; plain HTTP is allowed only for localhost or loopback addresses. MCP calls and tool listing time out after 60 seconds by default; GRAPHLR_MCP_TIMEOUT sets a positive timeout in seconds.");
        let mut remove: Option<usize> = None;
        let (mut ask, mut cancel) = (None, false);
        if let Some(listing) = self.mcp_list.as_mut() {
            if !listing.poll() {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
            }
        }
        let listing = &self.mcp_list;
        for (i, m) in self.graph.mcp_servers.iter_mut().enumerate() {
            kit::card(ui, |ui| {
                changed |= kit::field(ui, "Name (agents use it)", &mut m.name, true);
                ui.horizontal(|ui| {
                    kit::label(ui, "Transport");
                    for t in crate::mcp::TRANSPORTS {
                        if ui.selectable_label(m.transport == *t, *t).clicked() && m.transport != *t {
                            m.transport = (*t).to_string();
                            changed = true;
                        }
                    }
                });
                if m.transport == "http" {
                    changed |= kit::field(ui, "URL (streamable HTTP)", &mut m.url, true);
                    let text: Vec<String> = m.headers.iter().map(|(h, v)| format!("{h}: {v}")).collect();
                    if let Some(lines) = text_list(ui, ("mcp_headers", i), "Headers, one per line (Authorization: Bearer $TOKEN; $VAR is read from the environment)", &text, |l| {
                        let (h, v) = l.split_once(':').unwrap_or((l, ""));
                        format!("{}: {}", h.trim(), v.trim())
                    }) {
                        m.headers = lines.iter().map(|l| l.split_once(':').map_or((l.trim().to_string(), String::new()), |(h, v)| (h.trim().to_string(), v.trim().to_string()))).collect();
                        changed = true;
                    }
                } else {
                    changed |= kit::field(ui, "Command", &mut m.command, true);
                    if let Some(v) = text_list(ui, ("mcp_args", i), "Arguments, one per line", &m.args, |l| l.to_string()) {
                        m.args = v;
                        changed = true;
                    }
                    if let Some(v) = text_list(ui, ("mcp_env", i), "Environment variables passed on, one name per line (PATH and HOME always are)", &m.env, |l| l.trim().to_string()) {
                        m.env = v;
                        changed = true;
                    }
                }
                if let Some(v) = text_list(ui, ("mcp_tools", i), "Only these tools, one per line (empty = all)", &m.tools, |l| l.trim().to_string()) {
                    m.tools = v;
                    changed = true;
                }
                changed |= kit::check(ui, &mut m.keep_session, "Keep one session for the run (the server keeps state between calls)");
                changed |= kit::check(ui, &mut m.resources, "Let agents read its resources");
                changed |= kit::check(ui, &mut m.prompts, "Let agents use its prompts");
                for p in m.problems() {
                    ui.label(RichText::new(p).size(11.0).color(pal().danger));
                }
                let key = crate::mcplist::key(m);
                let mine = listing.as_ref().filter(|l| l.key == key);
                match mine.map(|l| &l.result) {
                    Some(None) => {
                        ui.label(RichText::new("Asking the server…").size(11.0).color(pal().muted));
                        if kit::small_button(ui, "Cancel", "Stop waiting for the server") {
                            cancel = true;
                        }
                    }
                    found => {
                        if m.problems().is_empty() && kit::small_button(ui, "List tools", "Starts or contacts the server, as a run would, and shows what it offers") {
                            ask = Some(m.clone());
                        }
                        match found {
                            Some(Some(Err(e))) => {
                                ui.label(RichText::new(e).size(11.0).color(pal().danger));
                            }
                            Some(Some(Ok(tools))) => {
                                kit::hint(ui, &format!("{} tools. Unchecked ones are left out.", tools.len()));
                                for (name, about) in tools {
                                    let mut on = m.tools.is_empty() || m.tools.contains(name);
                                    if kit::check(ui, &mut on, name) {
                                        // an empty list means all, so the first one left out writes the others
                                        if m.tools.is_empty() {
                                            m.tools = tools.iter().map(|(n, _)| n.clone()).collect();
                                        }
                                        m.tools.retain(|t| t != name);
                                        if on {
                                            m.tools.push(name.clone());
                                        }
                                        if tools.iter().all(|(n, _)| m.tools.contains(n)) || m.tools.is_empty() {
                                            m.tools.clear();
                                        }
                                        changed = true;
                                    }
                                    if !about.is_empty() {
                                        kit::hint(ui, about);
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                if kit::small_button(ui, "Remove server", "Delete this MCP server") {
                    remove = Some(i);
                }
            });
        }
        if cancel {
            self.mcp_list = None;
        }
        if let Some(server) = ask {
            let now = ui.input(|i| i.time);
            self.list_mcp_tools(&server, now);
        }
        if let Some(i) = remove {
            let name = format!("{}{}", crate::mcp::PREFIX, self.graph.mcp_servers[i].name);
            self.graph.mcp_servers.remove(i);
            for n in &mut self.graph.nodes {
                n.cfg.tools.retain(|t| *t != name);
            }
            changed = true;
        }
        if kit::small_button(ui, "+ Add MCP server", "A server agents can take tools from") {
            let mut k = self.graph.mcp_servers.len() + 1;
            while self.graph.mcp_servers.iter().any(|m| m.name == format!("server{k}")) {
                k += 1;
            }
            self.graph.mcp_servers.push(crate::mcp::McpServer::new(&format!("server{k}")));
            changed = true;
        }
        changed
    }

    fn tools_body(&mut self, ui: &mut Ui, now: f64) -> bool {
        let mut changed = false;
        kit::hint(ui, "Python functions an AI agent can decide to call (LangChain @tool). Enable them per agent in the inspector.");
        if self.graph.tools.iter().any(|t| t.origin.as_ref().is_some_and(|o| !o.is_starter())) || self.graph.settings.package_tools {
            changed |= self.tool_source_ui(ui);
        }
        let mut remove: Option<usize> = None;
        let used: Vec<String> = self.graph.nodes.iter().flat_map(|n| n.cfg.tools.clone()).collect();
        if self.graph.tools.len() > 1 {
            ui.horizontal(|ui| {
                if kit::small_button(ui, "Collapse all", "Fold every tool to one line") {
                    self.tools_folded = self.graph.tools.iter().map(|t| t.name.clone()).collect();
                }
                if kit::small_button(ui, "Expand all", "Open every tool") {
                    self.tools_folded.clear();
                }
            });
        }
        let mut renames: Vec<(String, String)> = vec![];
        let mut acts: Vec<(usize, crate::toolpage::ToolAct)> = vec![];
        for (i, t) in self.graph.tools.iter_mut().enumerate() {
            let folded = self.tools_folded.contains(&t.name);
            kit::card(ui, |ui| {
                ui.horizontal(|ui| {
                    if fold_toggle(ui, !folded) {
                        toggle(&mut self.tools_folded, &t.name);
                    }
                    ui.label(RichText::new("@tool").monospace().size(11.0).color(pal().primary));
                    if folded {
                        ui.label(RichText::new(&t.name).monospace().size(12.0).strong().semi_mono(ui).color(if is_py_ident(&t.name) { pal().ink } else { pal().danger }));
                        let about = t.description.lines().next().unwrap_or("").trim().to_string();
                        let mut note = match (about.is_empty(), used.contains(&t.name)) {
                            (false, true) => format!("{about} · used by an agent"),
                            (false, false) => about,
                            (true, true) => "used by an agent".to_string(),
                            (true, false) => String::new(),
                        };
                        if let Some(lib) = crate::toolpage::short_note(t, &self.library) {
                            note = if note.is_empty() { lib } else { format!("{lib} · {note}") };
                        }
                        ui.add(egui::Label::new(RichText::new(note).size(11.0).color(pal().muted)).truncate());
                        return;
                    }
                    let old = t.name.clone();
                    if kit::line(ui, "Tool name", &mut t.name, true) {
                        changed = true;
                        renames.push((old, t.name.clone()));
                    }
                });
                if folded {
                    return;
                }
                if !is_py_ident(&t.name) {
                    ui.label(RichText::new("Use letters, digits and _ (not starting with a digit).").size(11.0).color(pal().danger));
                }
                for a in crate::toolpage::row_ui(ui, t, &self.library, self.tool_ui.diff.contains(&t.name)) {
                    acts.push((i, a));
                }
                changed |= kit::field(ui, "Description (the model reads this)", &mut t.description, false);
                changed |= crate::toolparams::ui(ui, i, &mut t.params);
                changed |= kit::field(ui, "Returns", &mut t.returns, true);
                changed |= kit::code_area(ui, "Body", &mut t.code, 6);
                changed |= crate::toolparams::options_ui(ui, i, t);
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
        for (i, a) in acts {
            self.tool_act(i, a, now);
        }
        for (old, new) in renames {
            if self.tools_folded.remove(&old) {
                self.tools_folded.insert(new.clone());
            }
            for n in &mut self.graph.nodes {
                for t in n.cfg.tools.iter_mut().filter(|t| **t == old) {
                    *t = new.clone();
                }
            }
        }
        if let Some(i) = remove {
            let gone = self.graph.tools.remove(i).name;
            self.tools_folded.remove(&gone);
            for n in &mut self.graph.nodes {
                n.cfg.tools.retain(|t| *t != gone);
            }
            changed = true;
        }
        let mut from_library: Option<String> = None;
        egui::ComboBox::from_id_salt("add_tool").selected_text("+ Add tool…").show_ui(ui, |ui| {
            if !self.library.tools.is_empty() {
                ui.label(RichText::new("From my library (a copy that can be updated)").size(10.0).strong().semi(ui).color(pal().muted));
                for t in &self.library.tools {
                    if ui.selectable_label(false, format!("{}  v{}", t.id, t.revision)).clicked() {
                        from_library = Some(t.id.clone());
                    }
                }
                ui.separator();
            }
            for preset in ToolDef::PRESETS {
                if ui.selectable_label(false, preset).clicked() {
                    self.graph.add_tool_preset(preset);
                    changed = true;
                }
            }
            ui.separator();
            ui.label(RichText::new("Project files (work in the project directory)").size(10.0).strong().semi(ui).color(pal().muted));
            for preset in ToolDef::PROJECT_PRESETS {
                if ui.selectable_label(false, preset).clicked() {
                    self.graph.add_tool_preset(preset);
                    changed = true;
                }
            }
            ui.separator();
            ui.label(RichText::new("Code graph (needs the codegraph command)").size(10.0).strong().semi(ui).color(pal().muted));
            for preset in ToolDef::CODE_PRESETS {
                if ui.selectable_label(false, preset).clicked() {
                    self.graph.add_tool_preset(preset);
                    changed = true;
                }
            }
        });
        if let Some(id) = from_library {
            self.add_library_tool(&id, now);
        }
        changed
    }

    fn code_preview(&self, ui: &mut Ui) {
        let cwd = std::env::current_dir().unwrap_or_default();
        let plan = export::export_plan(&self.graph, &self.workflow_name, &cwd);
        kit::hint(ui, &format!("Written to {} by Export.", plan.path.display()));
        let mut code = plan.code;
        let font = egui::FontId::monospace(10.5);
        let mut colours = crate::highlight::layouter(font.clone());
        let field = ui.add(egui::TextEdit::multiline(&mut code).font(font).layouter(&mut colours).desired_width(f32::INFINITY).desired_rows(18).interactive(true));
        kit::name(&field, "Generated Python");
    }
}

/// One line for the Observability section and the Run tab, with its colour.
fn toggle(set: &mut std::collections::HashSet<String>, key: &str) {
    if !set.remove(key) {
        set.insert(key.to_string());
    }
}

/// The chevron that folds a tool card. Returns true when clicked.
fn fold_toggle(ui: &mut Ui, open: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(18.0, 20.0), egui::Sense::click());
    crate::runlog::chevron(ui.painter(), rect.center(), open, if resp.hovered() { pal().ink } else { pal().muted });
    let name = if open { "Fold this tool" } else { "Open this tool" };
    crate::app::describe(&resp, egui::Role::Button, name, Some(open));
    resp.on_hover_text(name).clicked()
}

pub fn tracing_line(t: &env::Tracing) -> (String, egui::Color32) {
    match t {
        env::Tracing::Off => ("Langfuse tracing: off (no LANGFUSE_* keys set)".to_string(), pal().muted),
        env::Tracing::Disabled => ("Langfuse tracing: off (GRAPHLR_LANGFUSE=0)".to_string(), pal().muted),
        env::Tracing::Incomplete(missing) => (format!("Langfuse tracing: off, {missing} is not set"), pal().danger),
        env::Tracing::On { host: None } => ("Langfuse tracing: on (Langfuse Cloud)".to_string(), pal().success),
        env::Tracing::On { host: Some(h) } => (format!("Langfuse tracing: on ({h})"), pal().success),
    }
}

/// An editable list of environment variables (name, value, secret) with an "Add" menu.
/// Returns true when anything changed.
fn env_table(ui: &mut Ui, id: &str, vars: &mut Vec<EnvVar>) -> bool {
    let mut changed = false;
    let mut remove: Option<usize> = None;
    let taken: Vec<String> = vars.iter().map(|v| v.name.trim().to_string()).collect();
    for (i, v) in vars.iter_mut().enumerate() {
        let show_id = ui.scope_id().with((id, "show", i));
        let shown = ui.data(|d| d.get_temp::<bool>(show_id).unwrap_or(false));
        ui.horizontal(|ui| {
            let w = ui.available_width();
            changed |= ui
                .add(egui::TextEdit::singleline(&mut v.name).font(egui::FontId::monospace(11.5)).text_color(pal().ink).hint_text("NAME").desired_width(w * 0.32))
                .changed();
            if changed && !v.secret && crate::env::looks_secret(&v.name) {
                v.secret = true; // a name like OPENAI_API_KEY is a secret whether or not the box was ticked
            }
            ui.label(RichText::new("=").monospace().color(pal().muted));
            let mask = v.secret && !shown;
            changed |= ui
                .add(egui::TextEdit::singleline(&mut v.value).password(mask).font(egui::FontId::monospace(11.5)).text_color(pal().ink).hint_text(if v.secret { "secret value" } else { "value" }).desired_width((w * 0.40).max(120.0)))
                .changed();
            changed |= ui.checkbox(&mut v.secret, RichText::new("secret").size(11.0).color(pal().muted)).changed();
            if v.secret {
                let label = if shown { "hide" } else { "show" };
                if ui.small_button(label).clicked() {
                    ui.data_mut(|d| d.insert_temp(show_id, !shown));
                }
            }
            if ui.small_button("×").on_hover_text("Remove variable").clicked() {
                remove = Some(i);
            }
            if let Some(new) = crate::brand::renamed(v.name.trim()).filter(|n| !taken.contains(n)) {
                if ui.small_button("Rename").on_hover_text(format!("Old name, still works. Rename it to {new}")).clicked() {
                    v.name = new;
                    changed = true;
                }
            }
        });
    }
    if let Some(i) = remove {
        vars.remove(i);
        changed = true;
    }
    egui::ComboBox::from_id_salt((id, "add")).selected_text("+ Add variable…").show_ui(ui, |ui| {
        if ui.selectable_label(false, "Empty variable").clicked() {
            vars.push(EnvVar::default());
            changed = true;
        }
        for (label, names) in env::PRESETS {
            if ui.selectable_label(false, label).clicked() {
                for (name, secret) in names {
                    if !vars.iter().any(|v| crate::brand::same_var(v.name.trim(), name)) {
                        vars.push(EnvVar::new(name, "", *secret));
                    }
                }
                changed = true;
            }
        }
    });
    changed
}

/// A list edited as lines of text. The text is kept in egui memory while it reads back as the same list, so typing a
/// trailing newline or a half-written line is not undone; `norm` is how one line is stored. `Some` = the list changed.
fn text_list(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, caption: &str, value: &[String], norm: impl Fn(&str) -> String) -> Option<Vec<String>> {
    let id = ui.scope_id().with(("text_list", id));
    let parse = |t: &str| t.lines().filter(|l| !l.trim().is_empty()).map(&norm).collect::<Vec<String>>();
    let kept: Option<String> = ui.data(|d| d.get_temp(id));
    let mut text = kept.filter(|t| parse(t) == value).unwrap_or_else(|| value.join("\n"));
    let rows = value.len().clamp(1, 6);
    if kit::area(ui, caption, &mut text, rows, true) {
        let list = parse(&text);
        ui.data_mut(|d| d.insert_temp(id, text));
        return (list != value).then_some(list);
    }
    None
}

#[cfg(test)]
mod shared_file_tests {
    use crate::app::App;

    #[test]
    fn the_shared_file_is_looked_for_where_a_run_looks() {
        let dir = crate::safefs::test_dir().join("shared-status");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("AGENTS.md"), "hello").unwrap();
        let mut app = App::new();
        app.graph = crate::docs::blank_graph();
        app.project_path = Some(dir.join("nowhere").join("a.relay.json"));
        let none = |_: &str| None;
        let missing = app.shared_file_status("AGENTS.md", &none);
        assert!(missing.starts_with("Not found in") && missing.contains("GRAPHLR_PROJECT_DIR is not set"), "{missing}");
        app.graph.env.push(crate::env::EnvVar::new("GRAPHLR_PROJECT_DIR", &dir.display().to_string(), false));
        let found = app.shared_file_status("AGENTS.md", &none);
        assert!(found.starts_with("5 bytes in") && found.contains("GRAPHLR_PROJECT_DIR from Environment"), "{found}");

        // the same file as a problem of the workflow: only when a node reads it and it is not there
        app.graph.settings.shared_prompt_file = "AGENTS.md".into();
        assert_eq!(app.missing_shared_file(&none), None, "no agent or model node reads it");
        app.graph.add_node(crate::model::Kind::Agent, egui::pos2(0.0, 0.0));
        assert_eq!(app.missing_shared_file(&none), None, "it is there");
        app.graph.settings.shared_prompt_file = "TEAM.md".into();
        let problem = app.missing_shared_file(&none).expect("a missing file stops the run");
        assert!(problem.contains("“TEAM.md” is not in"), "{problem}");
        assert!(app.problems().contains(&(crate::model::Place::Workflow(crate::model::Part::SharedInstructions), problem)));
        app.graph.settings.shared_prompt_file = String::new();
        let shell = |name: &str| (name == crate::runview::SHARED_FILE_VAR).then(|| "hidden-name.md".to_string());
        let problem = app.missing_shared_file(&shell).expect("a file named by the variable");
        assert!(problem.contains("that LLM_SHARED_PROMPT_FILE names") && !problem.contains("hidden-name"), "{problem}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
