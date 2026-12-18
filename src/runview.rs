//! Running a workflow: run state, event handling and the "Run" tab (input, live log, human replies).

use std::collections::HashMap;
use std::path::PathBuf;

use egui::{pos2, vec2, Align2, Color32, Rect, RichText, ScrollArea, Ui, UiBuilder};

use crate::app::{App, Tab};
use crate::export;
use crate::json::{self, Value};
use crate::runner::{self, Handle, Msg};
use crate::theme::*;
use crate::ui_kit as kit;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NodeRun {
    Done,
    /// Paused: waiting for a human reply or a breakpoint to be released.
    Waiting,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RunStatus {
    Idle,
    Running,
    Waiting,
    Finished,
    Failed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LineKind {
    Info,
    Update,
    Waiting,
    Done,
    Error,
    Log,
}

pub struct RunLine {
    pub kind: LineKind,
    pub title: String,
    pub body: String,
}

pub struct RunState {
    /// Initial graph state as JSON text.
    pub input: String,
    /// While true the input follows the state schema; typing in it turns this off.
    pub input_auto: bool,
    pub python: String,
    /// Use an offline fake chat model (no API key, no network).
    pub mock: bool,
    pub lines: Vec<RunLine>,
    pub status: RunStatus,
    /// Text the user types to answer a human-input node.
    pub reply: String,
    pub prompt: String,
    pub handle: Option<Handle>,
    pub node_run: HashMap<String, NodeRun>,
    /// Last update each node returned (pretty JSON), for the inspector's "Run data" tab.
    pub node_out: HashMap<String, String>,
    pub final_state: Option<String>,
    pub started: Option<f64>,
    pub finished: Option<f64>,
}

impl RunState {
    pub fn new() -> Self {
        let cwd = std::env::current_dir().unwrap_or_default();
        Self {
            input: String::new(),
            input_auto: true,
            python: runner::default_python(&cwd),
            mock: true,
            lines: vec![],
            status: RunStatus::Idle,
            reply: String::new(),
            prompt: String::new(),
            handle: None,
            node_run: HashMap::new(),
            node_out: HashMap::new(),
            final_state: None,
            started: None,
            finished: None,
        }
    }

    pub fn active(&self) -> bool {
        matches!(self.status, RunStatus::Running | RunStatus::Waiting)
    }

    fn push(&mut self, kind: LineKind, title: impl Into<String>, body: impl Into<String>) {
        if self.lines.len() > 3000 {
            self.lines.drain(..500);
        }
        self.lines.push(RunLine { kind, title: title.into(), body: body.into() });
    }
}

fn compact(v: &Value) -> String {
    let s = json::to_string(v);
    if s.chars().count() > 400 {
        format!("{}…", s.chars().take(400).collect::<String>())
    } else {
        s
    }
}

/// An interrupt value as readable text (a bare string stays a bare string).
fn plain(v: &Value) -> String {
    match v {
        Value::Str(s) => s.clone(),
        Value::Arr(a) if a.len() == 1 => plain(&a[0]),
        other => json::to_string(other),
    }
}

impl RunState {
    /// Handle what the runner printed since the last call. Returns true while a run is in progress.
    pub fn poll(&mut self, now: f64) -> bool {
        let Some(h) = self.handle.as_mut() else { return false };
        let msgs = h.poll();
        let finished_process = msgs.iter().any(|m| matches!(m, Msg::Exit(_)));
        let r = &mut *self;
        for m in msgs {
            match m {
                Msg::Log(l) => r.push(LineKind::Log, "", l),
                Msg::Exit(code) => {
                    if r.active() {
                        r.status = RunStatus::Failed;
                        r.finished = Some(now);
                        r.push(LineKind::Error, "Exited", format!("The Python process ended unexpectedly (exit code {})", code.map_or("?".into(), |c| c.to_string())));
                    }
                }
                Msg::Event(e) => match e.s("event").as_str() {
                    "start" => r.push(LineKind::Info, "Running", format!("graph `{}`", e.s("graph"))),
                    "update" => {
                        let node = e.s("node");
                        let upd = e.get("update").cloned().unwrap_or(Value::Null);
                        r.node_run.insert(node.clone(), NodeRun::Done);
                        r.node_out.insert(node.clone(), json::to_string_pretty(&upd));
                        r.push(LineKind::Update, node, compact(&upd));
                    }
                    ev @ ("interrupt" | "breakpoint") => {
                        let is_bp = ev == "breakpoint";
                        let next: Vec<String> = e.get("next").map_or(&[][..], Value::arr).iter().filter_map(|v| v.str().map(str::to_string)).collect();
                        for n in &next {
                            r.node_run.insert(n.clone(), NodeRun::Waiting);
                        }
                        r.prompt = if is_bp {
                            format!("Paused before: {}. Press Continue to go on.", next.join(", "))
                        } else {
                            e.get("value").map(plain).unwrap_or_default()
                        };
                        r.status = RunStatus::Waiting;
                        let title = if is_bp { "Breakpoint" } else { "Waiting for you" };
                        let prompt = r.prompt.clone();
                        r.push(LineKind::Waiting, title, prompt);
                    }
                    "done" => {
                        let st = e.get("state").cloned().unwrap_or(Value::Null);
                        r.final_state = Some(json::to_string_pretty(&st));
                        r.status = RunStatus::Finished;
                        r.finished = Some(now);
                        r.push(LineKind::Done, "Finished", "");
                    }
                    "error" => {
                        r.status = RunStatus::Failed;
                        r.finished = Some(now);
                        let mut body = e.s("message");
                        let trace = e.s("trace");
                        if !trace.is_empty() {
                            body.push_str("\n\n");
                            body.push_str(trace.trim_end());
                        }
                        r.push(LineKind::Error, "Error", body);
                    }
                    _ => {}
                },
            }
        }
        if finished_process {
            self.handle = None;
        }
        self.handle.is_some()
    }
}


impl App {
    /// Export the graph to a module and start running it. Returns false (with a toast) if it can't.
    pub fn start_run(&mut self, now: f64) -> bool {
        if self.run.active() {
            self.tab = Tab::RunHistory;
            return false;
        }
        let issues = self.graph.issues();
        if let Some(first) = issues.first() {
            let more = if issues.len() > 1 { format!(" (+{} more)", issues.len() - 1) } else { String::new() };
            self.show_toast(format!("Can't run: {first}{more}"), now);
            return false;
        }
        if self.run.input_auto {
            self.run.input = self.graph.default_input_json();
        }
        match json::parse(&self.run.input) {
            Ok(Value::Obj(_)) => {}
            Ok(_) => {
                self.tab = Tab::RunHistory;
                self.show_toast("The input state must be a JSON object, like {\"input\": \"…\"}", now);
                return false;
            }
            Err(e) => {
                self.tab = Tab::RunHistory;
                self.show_toast(format!("The input state isn't valid JSON: {e}"), now);
                return false;
            }
        }
        // Graphs built here run from a temp folder; imported ones next to their source.
        let cwd = std::env::current_dir().unwrap_or_default();
        let plan = export::plan(&self.graph, &self.workflow_name, &cwd);
        let path: PathBuf = if self.graph.provenance.is_some() {
            plan.path.clone()
        } else {
            let dir = std::env::temp_dir().join("relay-run");
            let _ = std::fs::create_dir_all(&dir);
            dir.join(format!("{}.py", export::slug(&self.workflow_name)))
        };
        if let Err(e) = std::fs::write(&path, &plan.code) {
            self.show_toast(format!("Couldn't write {}: {e}", path.display()), now);
            return false;
        }
        let r = &mut self.run;
        r.lines.clear();
        r.node_run.clear();
        r.node_out.clear();
        r.final_state = None;
        r.reply.clear();
        r.prompt.clear();
        match Handle::spawn(&r.python, &path, &r.input, self.graph.settings.recursion_limit, r.mock) {
            Ok(h) => {
                r.handle = Some(h);
                r.status = RunStatus::Running;
                r.started = Some(now);
                r.finished = None;
                let how = if r.mock { "offline mock model" } else { "real models (API keys from your environment)" };
                r.push(LineKind::Info, "Starting", format!("{} · {how}", path.display()));
                if !plan.note.is_empty() && self.graph.provenance.is_some() {
                    r.push(LineKind::Info, "Note", plan.note.clone());
                }
                self.tab = Tab::RunHistory;
                true
            }
            Err(e) => {
                r.push(LineKind::Error, "Couldn't start", e.clone());
                r.status = RunStatus::Failed;
                self.tab = Tab::RunHistory;
                self.show_toast(e, now);
                false
            }
        }
    }

    pub fn stop_run(&mut self, now: f64) {
        if let Some(h) = self.run.handle.as_mut() {
            h.stop();
        }
        if self.run.active() {
            self.run.status = RunStatus::Failed;
            self.run.finished = Some(now);
            self.run.push(LineKind::Error, "Stopped", "The run was stopped.");
        }
    }

    pub fn answer_run(&mut self) {
        let text = std::mem::take(&mut self.run.reply);
        if self.run.status != RunStatus::Waiting {
            return;
        }
        if let Some(h) = self.run.handle.as_mut() {
            h.reply(&text);
        }
        let shown = if text.is_empty() { "(continue)".to_string() } else { text };
        self.run.push(LineKind::Info, "You replied", shown);
        self.run.status = RunStatus::Running;
        for v in self.run.node_run.values_mut() {
            if *v == NodeRun::Waiting {
                *v = NodeRun::Done;
            }
        }
    }

    /// Drain the runners' messages (every frame), for this document and every background tab.
    pub fn poll_run(&mut self, ui: &Ui, now: f64) {
        let mut busy = self.run.poll(now);
        for d in &mut self.docs {
            busy |= d.run.poll(now);
        }
        if busy {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
        }
    }

    pub fn run_view(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter_at(r);
        let now = ui.input(|i| i.time);
        let x = r.left() + 24.0;
        text_tracked(&p, pos2(x, r.top() + 27.5), "RUN", 10.0, W::Medium, true, 1.15, PRIMARY);
        text(&p, pos2(x, r.top() + 55.0), Align2::LEFT_CENTER, "Run workflow", 22.0, W::Bold, false, INK);

        if self.run.input_auto {
            self.run.input = self.graph.default_input_json();
        }

        let top = r.top() + 84.0;
        let left_w = 360.0_f32.min(r.width() * 0.4);
        let left = Rect::from_min_max(pos2(x, top), pos2(x + left_w, r.bottom() - 16.0));
        let right = Rect::from_min_max(pos2(left.right() + 24.0, top), pos2(r.right() - 24.0, r.bottom() - 16.0));

        // ---- left: input + options ------------------------------------------------------------
        let mut child = ui.new_child(UiBuilder::new().max_rect(left));
        child.set_clip_rect(left.intersect(ui.clip_rect()));
        ScrollArea::vertical().id_salt("run_left").show(&mut child, |ui| {
            ui.set_width(left_w - 8.0);
            kit::label(ui, "Input state (JSON)");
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
            ui.add_space(6.0);
            kit::check(ui, &mut self.run.mock, "Offline mock model (no API key, no network)");
            kit::hint(ui, "Turn off to call the real models. Set ANTHROPIC_API_KEY (or your provider's key) in the environment that launched Relay.");
            ui.add_space(4.0);
            kit::field(ui, "Python", &mut self.run.python, true);
            kit::hint(ui, "Needs langgraph, langchain and the provider package installed (pip install langgraph langchain langchain-anthropic).");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if self.run.active() {
                    if kit::button(ui, "Stop", false, true) {
                        self.stop_run(now);
                    }
                } else if kit::button(ui, "Run workflow", true, false) {
                    self.start_run(now);
                }
            });
            let (txt, col) = match self.run.status {
                RunStatus::Idle => ("Not run yet".to_string(), MUTED),
                RunStatus::Running => ("Running…".to_string(), PRIMARY),
                RunStatus::Waiting => ("Waiting for your reply".to_string(), GLYPH_AMBER),
                RunStatus::Finished => (format!("Finished in {:.1}s", self.run.finished.zip(self.run.started).map_or(0.0, |(f, s)| f - s)), SUCCESS),
                RunStatus::Failed => ("Failed".to_string(), DANGER),
            };
            ui.label(RichText::new(txt).size(12.0).strong().color(col));
        });

        // ---- right: live log ------------------------------------------------------------------
        p.rect_filled(right, cr(8.0), WHITE);
        p.rect_stroke(right, cr(8.0), egui::Stroke::new(1.0, NODE_BORDER), egui::StrokeKind::Inside);
        let reply_h = if self.run.status == RunStatus::Waiting { 92.0 } else { 0.0 };
        let log = Rect::from_min_max(right.min + vec2(1.0, 1.0), pos2(right.right() - 1.0, right.bottom() - reply_h - 1.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(log.shrink(12.0)));
        child.set_clip_rect(log.intersect(ui.clip_rect()));
        ScrollArea::vertical().id_salt("run_log").stick_to_bottom(true).auto_shrink([false, false]).show(&mut child, |ui| {
            ui.set_width(log.width() - 28.0);
            if self.run.lines.is_empty() {
                ui.add_space(30.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("No runs yet").size(15.0).strong().color(INK));
                    kit::hint(ui, "Press “Run workflow”. Each node's result appears here as it finishes.");
                });
            }
            for l in &self.run.lines {
                let (accent, bg) = match l.kind {
                    LineKind::Update => (PRIMARY, PRIMARY_HINT),
                    LineKind::Waiting => (GLYPH_AMBER, TILE_AMBER.gamma_multiply(0.5)),
                    LineKind::Done => (SUCCESS, TILE_GREEN.gamma_multiply(0.6)),
                    LineKind::Error => (DANGER, rgb(0xfdf0ee)),
                    LineKind::Info => (MUTED, SURFACE),
                    LineKind::Log => (FAINT, Color32::TRANSPARENT),
                };
                if l.kind == LineKind::Log {
                    ui.label(RichText::new(&l.body).monospace().size(10.5).color(FAINT));
                    continue;
                }
                egui::Frame::new().fill(bg).corner_radius(cr(6.0)).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(&l.title).size(11.5).strong().color(accent));
                    if !l.body.is_empty() {
                        ui.label(RichText::new(&l.body).monospace().size(11.0).color(INK));
                    }
                });
            }
            if let (RunStatus::Finished, Some(fs)) = (self.run.status, &self.run.final_state) {
                ui.add_space(6.0);
                kit::label(ui, "Final state");
                let mut text = fs.clone();
                ui.add(egui::TextEdit::multiline(&mut text).font(egui::FontId::monospace(11.0)).desired_width(f32::INFINITY).desired_rows(6).interactive(true));
            }
        });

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
                self.answer_run();
            }
        }
    }
}
