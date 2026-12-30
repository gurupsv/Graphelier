//! The **Run viewer** tab: one overview page of a run (outcome, tokens, flow, cache hits, timeline, activity),
//! drawn from a neutral `RunReport` (`report.rs`). It is a singleton tab at the right end of the document tab row,
//! next to Settings, and not a `Doc`: like Settings it replaces the canvas while it is `active`.
//!
//! Where runs come from is hidden behind `RunSource` (`source.rs`): today the saved runs of the workflow in front
//! (`local.rs`) and, built straight from the tab, the run that is going on now; Langfuse and custom
//! observability tools are further sources. Slow calls run on a worker thread (`Worker`).

pub mod activity;
pub mod contract;
pub mod exec;
pub mod langfuse;
pub mod local;
pub mod palette;
pub mod report;
pub mod source;
pub mod steps;
pub mod view;

use std::path::PathBuf;
use std::sync::Arc;

use egui::{pos2, vec2, Align, Align2, Layout, Rect, ScrollArea, Ui, UiBuilder};

use crate::app::{App, Tab};
use crate::icons::{self, Icon};
use crate::theme::{cr, text, W};
use langfuse::LangfuseSource;
use local::LocalSource;
use palette::Palette;
use report::RunReport;
use source::{Query, Reply, RunEntry, RunSource, Worker};

/// How far back a source that keeps many runs is asked to look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Range {
    Day,
    Week,
    Month,
}

impl Range {
    pub const ALL: [Range; 3] = [Range::Day, Range::Week, Range::Month];

    pub fn label(self) -> &'static str {
        match self {
            Range::Day => "Last 24 hours",
            Range::Week => "Last week",
            Range::Month => "Last month",
        }
    }

    pub fn secs(self) -> u64 {
        match self {
            Range::Day => 86_400,
            Range::Week => 7 * 86_400,
            Range::Month => 30 * 86_400,
        }
    }
}

/// Variables the Langfuse script may see besides `LANGFUSE_*`: how to reach the server.
const NET_VARS: [&str; 7] = ["HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY", "http_proxy", "https_proxy", "no_proxy", "SSL_CERT_FILE"];

/// What the page shows.
#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    /// Nothing chosen (no run yet, no saved run).
    None,
    /// The run of the workflow tab in front, as it goes.
    Live,
    /// A run a source listed.
    Saved(String),
}

pub struct RunDashState {
    /// The tab is open (closable, a singleton).
    pub open: bool,
    /// The tab is the one in front.
    pub active: bool,
    /// Index into `sources` of the one in use.
    pub source: usize,
    sources: Vec<Arc<dyn RunSource>>,
    /// What the local source was built for: the saved project and whether the graph was imported.
    local_key: Option<(Option<PathBuf>, bool, String)>,
    /// How far back a source with a time range looks (default: the last 24 hours).
    pub range: Range,
    /// Show every trace of the source, not only those of this workflow.
    pub all_traces: bool,
    /// The profile whose Langfuse variables are read; `None` follows the profile of the tab in front.
    pub langfuse_profile: Option<String>,
    list_error: Option<String>,
    entries: Vec<RunEntry>,
    listing: bool,
    stale: bool,
    list_seq: u64,
    pub pick: Pick,
    report: Option<Arc<RunReport>>,
    loading: bool,
    report_seq: u64,
    error: Option<String>,
    worker: Worker,
    filters: view::Filters,
    /// The Activity view (every step of the run) in place of the overview.
    pub act: activity::ActivityState,
    live_key: (usize, usize, &'static str, u64),
}

impl RunDashState {
    /// Build the report of the run in front again on the next frame, whatever changed.
    #[cfg(test)]
    pub fn live_key_reset(&mut self) {
        self.live_key = (usize::MAX, 0, "", 0);
    }
}

impl Default for RunDashState {
    fn default() -> Self {
        RunDashState {
            open: false,
            active: false,
            source: 0,
            sources: vec![],
            local_key: None,
            range: Range::Day,
            all_traces: false,
            langfuse_profile: None,
            list_error: None,
            entries: vec![],
            listing: false,
            stale: true,
            list_seq: 0,
            pick: Pick::None,
            report: None,
            loading: false,
            report_seq: 0,
            error: None,
            worker: Worker::default(),
            filters: Default::default(),
            act: Default::default(),
            live_key: (usize::MAX, 0, "", 0),
        }
    }
}

/// `run-1766320000-2` -> 1766320000.
fn unix_of(id: &str) -> Option<u64> {
    id.strip_prefix("run-")?.split('-').next()?.parse().ok()
}

impl App {
    /// Open the Run viewer in front of everything else.
    pub fn open_rundash(&mut self) {
        self.rundash.open = true;
        self.rundash.active = true;
        self.settings_tab.active = false;
        self.rundash.stale = true;
        if self.rundash.pick == Pick::None && self.run.started.is_some() {
            self.rundash.pick = Pick::Live;
        }
    }

    pub fn close_rundash(&mut self) {
        self.rundash.open = false;
        self.rundash.active = false;
    }

    /// Settings or the Run viewer is in front of the workflow: its canvas shortcuts and panels are off.
    pub fn overlay_active(&self) -> bool {
        self.settings_tab.active || self.rundash.active
    }

    /// Build the local source again when the workflow in front (or where its runs live) changed.
    fn rundash_sync(&mut self) {
        let lf = self.langfuse_source();
        let fingerprint = format!("{}|{}|{:?}", lf.python, lf.workflow, lf.env);
        let key = (self.project_path.clone(), self.graph.provenance.is_some(), fingerprint);
        if self.rundash.local_key.as_ref() != Some(&key) {
            let dir = self.runs_dir();
            let src = LocalSource { dir, workflow: self.workflow_name.clone() };
            self.rundash.sources = vec![Arc::new(src), Arc::new(lf)];
            self.rundash.local_key = Some(key);
            self.rundash.stale = true;
            self.rundash.entries.clear();
            self.rundash.report = None;
            self.rundash.list_error = None;
            self.rundash.pick = if self.run.started.is_some() && self.rundash.source == 0 { Pick::Live } else { Pick::None };
        }
        if self.rundash.stale {
            self.rundash.stale = false;
            if let Some(s) = self.rundash.sources.get(self.rundash.source).cloned() {
                self.rundash.listing = true;
                // Only what the source can honour: the workflow filter (and later a time range).
                let caps = s.caps();
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
                let q = Query { from_unix: caps.range.then(|| now.saturating_sub(self.rundash.range.secs())), workflow: (caps.workflow_filter && !self.rundash.all_traces).then(|| self.workflow_name.clone()) };
                self.rundash.list_error = None;
                self.rundash.list_seq = self.rundash.worker.list(self.rundash.source, s, q);
            }
            if let Pick::Saved(id) = self.rundash.pick.clone() {
                self.rundash_load(&id);
            }
        }
    }

    /// The profile the Langfuse source reads: the one picked in the viewer while it still exists, else the tab's.
    fn langfuse_profile_id(&self) -> String {
        match &self.rundash.langfuse_profile {
            Some(id) if self.config.profile(id).is_some() => id.clone(),
            _ => self.profile_id(),
        }
    }

    /// The Langfuse source for the workflow in front: the tab's Python and the variables the script reads.
    fn langfuse_source(&self) -> LangfuseSource {
        let configured: Vec<(String, String)> = self.effective_env_for(&self.langfuse_profile_id()).into_iter().filter(|(k, _)| k.starts_with("LANGFUSE_") || NET_VARS.contains(&k.as_str())).collect();
        // What the shell Graphelier started from provides counts too (the lowest layer of a run's environment).
        let env = langfuse::script_env(configured, &|k| std::env::var(k).ok());
        LangfuseSource { python: self.run_python().path, env, scrub: crate::scrub::Scrubber::new(crate::scrub::secret_values(&self.config.scrub_vars(), &self.graph.env)), workflow: self.workflow_name.clone() }
    }

    /// Start over with another source, range or filter: the list is asked for again.
    fn rundash_relist(&mut self) {
        self.rundash.stale = true;
        self.rundash.entries.clear();
        self.rundash.report = None;
        self.rundash.error = None;
        self.rundash.list_error = None;
        self.rundash.pick = Pick::None;
        self.rundash.act.forget();
    }

    fn rundash_load(&mut self, id: &str) {
        if let Some(s) = self.rundash.sources.get(self.rundash.source).cloned() {
            self.rundash.loading = true;
            self.rundash.error = None;
            self.rundash.report_seq = self.rundash.worker.load(self.rundash.source, s, id.to_string());
        }
    }

    fn rundash_poll(&mut self) {
        while let Ok(reply) = self.rundash.worker.rx.try_recv() {
            match reply {
                Reply::List { seq, source, result } if seq == self.rundash.list_seq && source == self.rundash.source => {
                    self.rundash.listing = false;
                    match result {
                        Ok(list) => {
                            self.rundash.entries = list;
                            if self.rundash.pick == Pick::None {
                                if let Some(first) = self.rundash.entries.first().map(|e| e.id.clone()) {
                                    self.rundash.pick = Pick::Saved(first.clone());
                                    self.rundash_load(&first);
                                }
                            }
                        }
                        Err(e) => {
                            self.rundash.entries.clear();
                            self.rundash.list_error = Some(e);
                        }
                    }
                }
                Reply::Report { seq, source, id, result } if seq == self.rundash.report_seq && source == self.rundash.source => {
                    self.rundash.loading = false;
                    if self.rundash.pick != Pick::Saved(id) {
                        continue;
                    }
                    match result {
                        Ok(r) => {
                            self.rundash.report = Some(Arc::new(*r));
                            self.rundash.error = None;
                        }
                        Err(e) => {
                            self.rundash.report = None;
                            self.rundash.error = Some(e);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// Ask where to save the run shown, with every step and its texts, and write it.
    fn export_activity(&mut self, now: f64) {
        let Some(rep) = self.rundash.report.clone() else { return };
        let name = format!("{}-activity.md", crate::export::slug(if rep.workflow.is_empty() { "run" } else { &rep.workflow }));
        let dir = crate::runview::project_dir(self.project_path.as_deref(), None);
        let Some(path) = rfd::FileDialog::new().set_title("Save the run's activity").set_file_name(name).set_directory(dir).add_filter("Markdown", &["md"]).save_file() else { return };
        match crate::safefs::write_atomic(&path, activity::markdown(&rep).as_bytes(), None) {
            Ok(()) => self.show_toast(format!("Activity saved to {}", path.display()), now),
            Err(e) => self.show_toast(format!("Couldn't write {}: {e}", path.display()), now),
        }
    }

    /// Keep the report of the run in front current (cheap: only when something changed, twice a second while it goes).
    fn rundash_live(&mut self, now: f64) {
        let key = (self.run.lines.len(), self.run.groups.len(), self.run.outcome_name(), if self.run.active() { (now * 2.0) as u64 } else { 0 });
        if self.rundash.live_key == key && self.rundash.report.as_ref().is_some_and(|r| r.id == "live") {
            return;
        }
        self.rundash.live_key = key;
        let unix = self.run.recording_id().and_then(unix_of);
        self.rundash.report = Some(Arc::new(report::from_run(&self.run, "live", "local", &self.workflow_name, unix, now)));
    }

    pub fn rundash_ui(&mut self, ui: &mut Ui, r: Rect) {
        let now = ui.input(|i| i.time);
        self.rundash_sync();
        self.rundash_poll();
        if self.rundash.pick == Pick::Live {
            self.rundash_live(now);
        }
        let pal = Palette::new(crate::theme::is_dark(), crate::theme::tint());
        let p = ui.painter_at(r);
        p.rect_filled(r, 0.0, pal.bg);
        if self.rundash.loading || self.rundash.listing || (self.rundash.pick == Pick::Live && self.run.active()) {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(if self.rundash.loading { 100 } else { 500 }));
        }

        // Header: where you are on the left, the run picker on the right.
        let hdr = Rect::from_min_max(r.min, pos2(r.right(), r.top() + 64.0));
        p.line_segment([hdr.left_bottom(), hdr.right_bottom()], egui::Stroke::new(1.0, pal.border));
        let mark = Rect::from_center_size(pos2(hdr.left() + 40.0, hdr.center().y), vec2(34.0, 34.0));
        p.rect_filled(mark, cr(9.0), pal.accent_soft);
        icons::paint(&p, Icon::Chart, mark.center(), 18.0, pal.accent);
        let mut choose: Option<Pick> = None;
        let mut refresh = false;
        let live_available = self.run.started.is_some();
        let writing = self.run.recording_id().map(str::to_string);
        let current = match &self.rundash.pick {
            Pick::None => "none".to_string(),
            Pick::Live => "Live run".to_string(),
            Pick::Saved(id) => self.rundash.entries.iter().find(|e| &e.id == id).map_or(id.clone(), |e| e.label.clone()),
        };
        let mut head = ui.new_child(UiBuilder::new().max_rect(hdr.shrink2(vec2(28.0, 14.0))).layout(Layout::right_to_left(Align::Center)));
        view::style_ui(&mut head, &pal);
        if head.button("↻  Refresh").on_hover_text("Read the list of runs again").clicked() {
            refresh = true;
        }
        if self.rundash.listing || self.rundash.loading {
            head.add(egui::Spinner::new().size(16.0)).on_hover_text("Reading from the source");
        }
        let source_name = self.rundash.sources.get(self.rundash.source).map(|s| s.name()).unwrap_or_default();
        let caps = self.rundash.sources.get(self.rundash.source).map(|s| s.caps()).unwrap_or_default();
        let mut relist = false;
        // The window can be 1100 wide: the pickers give way there.
        let narrow = hdr.width() < 1350.0;
        egui::ComboBox::from_id_salt("rd_pick").selected_text(format!("Run: {current}")).width(if narrow { 170.0 } else { 250.0 }).truncate().show_ui(&mut head, |ui| {
            ui.label(egui::RichText::new(source_name).small().weak());
            if live_available && ui.selectable_label(self.rundash.pick == Pick::Live, "Live run (this tab)").clicked() {
                choose = Some(Pick::Live);
            }
            let mut any = live_available;
            for e in self.rundash.entries.iter().filter(|e| !(live_available && writing.as_deref() == Some(e.id.as_str()))) {
                any = true;
                if ui.selectable_label(self.rundash.pick == Pick::Saved(e.id.clone()), format!("{}   ·   {}", e.label, e.detail)).clicked() {
                    choose = Some(Pick::Saved(e.id.clone()));
                }
            }
            if !any {
                ui.label("No runs yet");
            }
        });
        if caps.workflow_filter && head.checkbox(&mut self.rundash.all_traces, "All traces").on_hover_text("Off: only the traces of this workflow").changed() {
            relist = true;
        }
        if caps.range {
            egui::ComboBox::from_id_salt("rd_range").selected_text(self.rundash.range.label()).width(130.0).show_ui(&mut head, |ui| {
                for r in Range::ALL {
                    if ui.selectable_label(self.rundash.range == r, r.label()).clicked() && self.rundash.range != r {
                        self.rundash.range = r;
                        relist = true;
                    }
                }
            });
        }
        let names: Vec<String> = self.rundash.sources.iter().map(|s| s.name()).collect();
        egui::ComboBox::from_id_salt("rd_source").selected_text(format!("Source: {}", names.get(self.rundash.source).cloned().unwrap_or_default())).width(170.0).show_ui(&mut head, |ui| {
            for (i, n) in names.iter().enumerate() {
                if ui.selectable_label(self.rundash.source == i, n).clicked() && self.rundash.source != i {
                    self.rundash.source = i;
                    relist = true;
                }
            }
        });
        if self.rundash.sources.get(self.rundash.source).is_some_and(|s| s.id() == "langfuse") {
            let shown = self.langfuse_profile_id();
            let name = self.config.profile(&shown).map_or("", |p| p.name.as_str()).to_string();
            let combo = egui::ComboBox::from_id_salt("rd_profile").selected_text(format!("Profile: {name}")).width(if narrow { 140.0 } else { 170.0 }).truncate();
            let shown_response = combo.show_ui(&mut head, |ui| {
                for p in &self.config.profiles {
                    if ui.selectable_label(p.id == shown, &p.name).clicked() && p.id != shown {
                        self.rundash.langfuse_profile = Some(p.id.clone());
                        relist = true;
                    }
                }
            });
            shown_response.response.on_hover_text("Where the Langfuse address and keys come from. The workflow's own values still win. Runs are not affected.");
        }
        let tp = p.with_clip_rect(Rect::from_min_max(hdr.min, pos2(head.min_rect().left() - 12.0, hdr.bottom())));
        let name = text(&tp, pos2(mark.right() + 14.0, hdr.center().y), Align2::LEFT_CENTER, &self.workflow_name.clone(), 16.0, W::Semi, false, pal.text);
        let slash = text(&tp, pos2(name.right() + 12.0, hdr.center().y), Align2::LEFT_CENTER, "/", 16.0, W::Regular, false, pal.faint);
        text(&tp, pos2(slash.right() + 12.0, hdr.center().y), Align2::LEFT_CENTER, "Run viewer", 14.0, W::Regular, false, pal.muted);
        if relist {
            self.rundash_relist();
            head.ctx().request_repaint();
            if self.rundash.source == 0 && self.run.started.is_some() {
                self.rundash.pick = Pick::Live;
            }
        }
        if let Some(c) = choose {
            self.rundash.pick = c.clone();
            self.rundash.filters = Default::default();
            self.rundash.act.forget();
            match c {
                Pick::Saved(id) => self.rundash_load(&id),
                Pick::Live => {
                    self.rundash.live_key = (usize::MAX, 0, "", 0);
                    self.rundash.error = None;
                    self.rundash_live(now);
                }
                Pick::None => {}
            }
        }
        if refresh {
            self.rundash.stale = true;
        }

        // Body.
        let body = Rect::from_min_max(pos2(r.left(), hdr.bottom()), r.max);
        let mut action = None;
        let mut filters = std::mem::take(&mut self.rundash.filters);
        let mut child = ui.new_child(UiBuilder::new().max_rect(body));
        child.set_clip_rect(body.intersect(ui.clip_rect()));
        let live = (self.rundash.pick == Pick::Live).then(|| activity::Live {
            elapsed: self.run.started.filter(|_| self.run.active()).map(|s| (now - s).max(0.0)),
            streaming: &self.run.streaming,
            retry_ok: self.run.retry_ok,
            alert: crate::runlog::alert(&self.run, now).map(|a| a.text),
        });
        // Esc clears a search, then goes back to the overview, unless a menu or a text field wants it.
        if self.rundash.act.open && !ui.ctx().egui_wants_keyboard_input() && !egui::Popup::is_any_open(ui.ctx()) && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            if !self.rundash.act.query.is_empty() {
                self.rundash.act.query.clear();
            } else if !self.rundash.act.search_focused {
                self.rundash.act.open = false;
            }
            self.rundash.act.search_focused = false;
        }
        // Another run was picked and has not arrived: showing the previous one would look like nothing happened.
        let fetching = self.rundash.loading && matches!(&self.rundash.pick, Pick::Saved(id) if self.rundash.report.as_ref().is_some_and(|r| &r.id != id));
        match (self.rundash.report.as_ref().filter(|_| !fetching), &self.rundash.error) {
            (Some(rep), _) => {
                let rep = rep.clone();
                if self.rundash.act.open {
                    action = activity::page(&mut child, &pal, &rep, &mut self.rundash.act, live.as_ref());
                } else {
                    ScrollArea::vertical().auto_shrink([false, false]).show(&mut child, |ui| {
                        action = view::page(ui, &pal, &rep, &mut filters);
                    });
                }
            }
            (None, err) => {
                let needs = self.rundash.sources.get(self.rundash.source).map(|s| s.status());
                let mut busy = false;
                let msg = if let Some(source::SourceStatus::Needs(what)) = needs {
                    what
                } else if let Some(e) = &self.rundash.list_error {
                    format!("Couldn't read the list of runs. {e}")
                } else if let Some(e) = err {
                    format!("Couldn't read this run. {e}")
                } else if self.rundash.loading || self.rundash.listing {
                    busy = true;
                    if self.rundash.loading { "Loading the run…" } else { "Loading the list of runs…" }.to_string()
                } else {
                    "No runs to show yet. Run the workflow, or pick a saved run above.".to_string()
                };
                if busy {
                    egui::Spinner::new().size(28.0).paint_at(&child, Rect::from_center_size(body.center() - vec2(0.0, 36.0), vec2(28.0, 28.0)));
                }
                // One sentence per line: the messages are long and the page has no room to wrap them.
                let lines: Vec<&str> = msg.split(". ").collect();
                for (i, line) in lines.iter().enumerate() {
                    let dot = if i + 1 < lines.len() && !line.ends_with('.') { "." } else { "" };
                    text(&p, pos2(body.center().x, body.center().y + (i as f32 - (lines.len() as f32 - 1.0) / 2.0) * 24.0), Align2::CENTER_CENTER, &format!("{line}{dot}"), 14.0, W::Regular, false, pal.muted);
                }
            }
        }
        self.rundash.filters = filters;

        match action {
            Some(view::Action::Activity(pass)) => {
                if let Some(rep) = &self.rundash.report {
                    let rep = rep.clone();
                    self.rundash.act.show(&rep, pass);
                    ui.ctx().request_repaint();
                }
            }
            Some(view::Action::Overview) => {
                self.rundash.act.open = false;
                ui.ctx().request_repaint();
            }
            Some(view::Action::Export) => self.export_activity(now),
            Some(view::Action::Retry(group)) => {
                self.retry_from(group, now);
            }
            Some(view::Action::RunTab) => {
                self.tab = Tab::RunHistory;
                self.rundash.active = false;
            }
            Some(view::Action::Open(url)) => ui.ctx().open_url(egui::OpenUrl::new_tab(url)),
            Some(view::Action::Replay) => match self.rundash.pick.clone() {
                Pick::Saved(id) => {
                    if let Some(dir) = self.runs_dir().map(|d| d.join(&id)) {
                        let label = self.rundash.entries.iter().find(|e| e.id == id).map_or(id.clone(), |e| e.label.clone());
                        self.open_past(&dir, &id, &label, now);
                        if !self.run.active() {
                            self.rundash.active = false;
                        }
                    }
                }
                _ => {
                    self.tab = Tab::RunHistory;
                    self.rundash.active = false;
                }
            },
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_unix_time_of_a_run_folder() {
        assert_eq!(unix_of("run-1766320000"), Some(1_766_320_000));
        assert_eq!(unix_of("run-1766320000-2"), Some(1_766_320_000));
        assert_eq!(unix_of("live"), None);
    }

    /// A source whose runs never arrive.
    struct Stuck;

    impl RunSource for Stuck {
        fn id(&self) -> &'static str {
            "stuck"
        }
        fn name(&self) -> String {
            "Stuck".into()
        }
        fn list(&self, _q: &Query) -> Result<Vec<RunEntry>, String> {
            Ok(vec![])
        }
        fn load(&self, _id: &str) -> Result<RunReport, String> {
            std::thread::sleep(std::time::Duration::from_secs(5));
            Err("late".into())
        }
    }

    fn texts(app: &mut App, ctx: &egui::Context) -> String {
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 920.0))), ..Default::default() };
        let mut texts = String::new();
        for _ in 0..2 {
            let mut out = ctx.run_ui(input.clone(), |ui| app.app_ui(ui));
            texts = out.shapes.iter().filter_map(|cs| if let egui::Shape::Text(t) = &cs.shape { Some(t.galley.text().to_string()) } else { None }).collect::<Vec<_>>().join("|");
            out.textures_delta.clear();
        }
        texts
    }

    #[test]
    fn a_run_being_fetched_says_so_in_place_of_the_one_shown_before() {
        let mut app = App::new();
        app.open_rundash();
        let ctx = egui::Context::default();
        texts(&mut app, &ctx);
        app.rundash.sources = vec![Arc::new(Stuck)];
        app.rundash.source = 0;
        app.rundash.listing = false;
        app.rundash.report = Some(Arc::new(report::from_run(&app.run, "old", "stuck", "Previous run", None, 0.0)));
        app.rundash.pick = Pick::Saved("new".into());
        app.rundash_load("new");
        let shown = texts(&mut app, &ctx);
        assert!(shown.contains("Loading the run…"), "{shown}");
    }
}
