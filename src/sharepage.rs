//! The **Team sharing** page of the Settings tab: the MCP servers kept on this computer, and export / import of
//! library tools and MCP servers through a share file (`share.rs`). Everything here is UI and glue; what a file holds,
//! how entries are compared and applied is in `share.rs` and is tested there.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use egui::{RichText, Ui};

use crate::app::App;
use crate::history::unix_now;
use crate::share::{self, Bundle, Choice, Item, Kind, Resolution, Status};
use crate::theme::*;
use crate::ui_kit as kit;

/// A share file that was read and is waiting for the user's choices.
pub struct Preview {
    pub from: String,
    pub bundle: Bundle,
    pub items: Vec<Item>,
    pub choices: Vec<Choice>,
}

/// UI-only state of the page.
#[derive(Default)]
pub struct ShareUi {
    /// Left out of the export (everything is in by default).
    pub skip_tools: HashSet<String>,
    pub skip_servers: HashSet<String>,
    /// The path in the text field; filled from `Config::share_file` when the page is first shown.
    pub path: String,
    pub path_loaded: bool,
    pub preview: Option<Preview>,
    /// Why the last file could not be read.
    pub error: Option<String>,
    /// Secrets that were replaced in the last export, shown until the next one.
    pub notes: Vec<String>,
    pub confirm_delete: Option<String>,
    /// What the share file holds now (read when the path is first used; `None` = read again): its entries stay in an export.
    pub existing: Option<(String, Result<Bundle, String>)>,
    /// Per clashing entry (`share::key`), what to do with mine.
    pub resolutions: HashMap<String, Resolution>,
}

impl App {
    pub fn share_page(&mut self, ui: &mut Ui, now: f64) {
        if !self.settings_tab.share.path_loaded {
            self.settings_tab.share.path = self.config.share_file.clone();
            self.settings_tab.share.path_loaded = true;
        }
        self.share_servers_section(ui, now);
        kit::separator(ui);
        self.share_file_section(ui, now);
        kit::separator(ui);
        self.share_export_section(ui, now);
        kit::separator(ui);
        self.share_import_section(ui, now);
    }

    // ---- MCP servers on this computer ------------------------------------------------------------

    fn share_servers_section(&mut self, ui: &mut Ui, now: f64) {
        kit::section(ui, &format!("MCP servers on this computer ({})", self.config.mcp_servers.len()));
        kit::hint(ui, "Servers you keep here can be added to any workflow and travel in a share file. A workflow's own servers are in State & tools; “Save this workflow's servers here” copies them into this list. Only variable names are kept, never a secret value.");
        let servers = self.config.mcp_servers.clone();
        let mut add: Option<String> = None;
        let mut delete: Option<String> = None;
        for s in &servers {
            kit::card(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&s.name).monospace().size(12.0).strong().semi_mono(ui).color(pal().ink));
                    kit::chip(ui, &s.transport, pal().primary, pal().primary_soft);
                    for v in s.vars() {
                        kit::chip(ui, &v, pal().muted, pal().surface);
                    }
                });
                kit::hint(ui, &server_about(s));
                for p in s.problems() {
                    ui.label(RichText::new(p).size(11.0).color(pal().danger));
                }
                ui.horizontal_wrapped(|ui| {
                    if kit::small_button(ui, "Add to this workflow", "Copy it into the open workflow") {
                        add = Some(s.name.clone());
                    }
                    if self.settings_tab.share.confirm_delete.as_deref() == Some(s.name.as_str()) {
                        ui.label(RichText::new("Workflows keep their copies.").size(11.0).color(pal().danger));
                        if kit::small_button(ui, "Yes, delete it", "") {
                            delete = Some(s.name.clone());
                        }
                        if kit::small_button(ui, "Cancel", "") {
                            self.settings_tab.share.confirm_delete = None;
                        }
                    } else if kit::small_button(ui, "Delete…", "Remove it from this list") {
                        self.settings_tab.share.confirm_delete = Some(s.name.clone());
                    }
                });
            });
        }
        if let Some(name) = add {
            self.add_library_server(&name, now);
        }
        if let Some(name) = delete {
            self.config.mcp_servers.retain(|m| m.name != name);
            self.settings_tab.share.confirm_delete = None;
            self.settings_tab.share.skip_servers.remove(&name);
            self.save_config(now);
            self.show_toast(format!("{name} deleted from this list"), now);
        }
        let n = self.graph.mcp_servers.len();
        ui.add_enabled_ui(n > 0, |ui| {
            if kit::small_button(ui, &format!("Save this workflow's servers here ({n})"), "Copy the open workflow's MCP servers into this list; a server with the same name is replaced") {
                self.save_workflow_servers(now);
            }
        });
        if n == 0 && self.config.mcp_servers.is_empty() {
            kit::hint(ui, "No servers yet. Add one in State & tools of a workflow, then save it here.");
        }
    }

    /// Copy the open workflow's MCP servers into the list kept on this computer.
    pub fn save_workflow_servers(&mut self, now: f64) {
        let mut added = 0;
        for s in self.graph.mcp_servers.clone() {
            match self.config.mcp_servers.iter_mut().find(|m| m.name == s.name) {
                Some(slot) => *slot = s,
                None => {
                    self.config.mcp_servers.push(s);
                    added += 1;
                }
            }
        }
        self.config.mcp_servers.sort_by(|a, b| a.name.cmp(&b.name));
        self.save_config(now);
        self.show_toast(format!("Saved {} MCP server{} here ({added} new)", self.graph.mcp_servers.len(), if self.graph.mcp_servers.len() == 1 { "" } else { "s" }), now);
    }

    /// Copy a server of the list into the open workflow; a name that is taken gets a number.
    pub fn add_library_server(&mut self, name: &str, now: f64) -> bool {
        let Some(mut s) = self.config.mcp_servers.iter().find(|m| m.name == name).cloned() else { return false };
        let base = s.name.clone();
        let mut k = 2;
        while self.graph.mcp_servers.iter().any(|m| m.name == s.name) {
            s.name = format!("{base}_{k}");
            k += 1;
        }
        let shown = s.name.clone();
        let vars = s.vars();
        self.graph.mcp_servers.push(s);
        let mut declared = vec![];
        for r in vars {
            if !self.graph.env.iter().any(|v| v.name.trim() == r) {
                let mut v = crate::env::EnvVar::new(&r, "", crate::scrub::secret_name(&r));
                v.description = format!("read by the MCP server {shown}");
                self.graph.env.push(v);
                declared.push(r);
            }
        }
        self.mark_dirty(now);
        let extra = if declared.is_empty() { String::new() } else { format!("; declared {} in Environment (no value)", declared.join(", ")) };
        self.show_toast(format!("Added the MCP server {shown} to this workflow{extra}"), now);
        true
    }

    // ---- the file ---------------------------------------------------------------------------------

    fn share_file_section(&mut self, ui: &mut Ui, now: f64) {
        kit::section(ui, "Team share file");
        kit::hint(ui, "One JSON file with tools and MCP servers. Keep it in a folder or repository your team shares: export when you change something, import when a teammate did. It holds no secret values, so it is safe to commit.");
        kit::label(ui, "Share file");
        if kit::line(ui, &mut self.settings_tab.share.path, true) {
            self.settings_tab.share.error = None;
            self.settings_tab.share.existing = None;
        }
        ui.horizontal_wrapped(|ui| {
            if kit::small_button(ui, "Choose…", "Pick an existing share file") {
                if let Some(p) = rfd::FileDialog::new().set_title("Choose a Graphelier share file").add_filter("Graphelier share file", &["json"]).pick_file() {
                    self.settings_tab.share.path = p.display().to_string();
                    self.settings_tab.share.existing = None;
                    self.remember_share_file(now);
                }
            }
            if kit::small_button(ui, "Save as…", "Choose where the export goes") {
                let mut dlg = rfd::FileDialog::new().set_title("Export to a share file").add_filter("Graphelier share file", &["json"]).set_file_name(share::FILE_NAME);
                if let Some(dir) = PathBuf::from(self.settings_tab.share.path.trim()).parent().filter(|d| d.is_dir()) {
                    dlg = dlg.set_directory(dir);
                }
                if let Some(p) = dlg.save_file() {
                    self.settings_tab.share.path = p.display().to_string();
                    self.settings_tab.share.existing = None;
                    self.remember_share_file(now);
                }
            }
        });
    }

    /// Keep the path of the share file for the next start.
    fn remember_share_file(&mut self, now: f64) {
        let p = self.settings_tab.share.path.trim().to_string();
        if p != self.config.share_file {
            self.config.share_file = p;
            self.save_config(now);
        }
    }

    // ---- export ----------------------------------------------------------------------------------

    fn share_export_section(&mut self, ui: &mut Ui, now: f64) {
        kit::section(ui, "Export");
        let tools: Vec<String> = self.library.tools.iter().map(|t| t.id.clone()).collect();
        let servers: Vec<String> = self.config.mcp_servers.iter().map(|s| s.name.clone()).collect();
        if tools.is_empty() && servers.is_empty() {
            kit::hint(ui, "Nothing to export yet: save a tool to the library (Tool library page) or an MCP server above.");
            return;
        }
        kit::hint(ui, "Choose what goes into the file.");
        for (title, names, is_tool) in [("Tools", &tools, true), ("MCP servers", &servers, false)] {
            if names.is_empty() {
                continue;
            }
            kit::label(ui, title);
            ui.horizontal_wrapped(|ui| {
                for n in names {
                    let skip = if is_tool { &mut self.settings_tab.share.skip_tools } else { &mut self.settings_tab.share.skip_servers };
                    if kit::toggle_chip(ui, n, !skip.contains(n)) && !skip.remove(n) {
                        skip.insert(n.clone());
                    }
                }
            });
        }
        let count = tools.iter().filter(|t| !self.settings_tab.share.skip_tools.contains(*t)).count() + servers.iter().filter(|s| !self.settings_tab.share.skip_servers.contains(*s)).count();
        ui.add_space(4.0);
        let has_path = !self.settings_tab.share.path.trim().is_empty();
        // the file may exist already: what is in it stays, and a name it already uses for something else needs a choice
        let (mine_tools, mine_servers) = self.export_selection();
        self.ensure_existing();
        let mut blocked: Option<String> = None;
        match self.settings_tab.share.existing.as_ref().map(|(_, r)| r) {
            Some(Err(e)) => blocked = Some(format!("{e}. Choose another file so it is not overwritten.")),
            Some(Ok(existing)) => {
                let clash = share::conflicts(existing, &mine_tools, &mine_servers);
                if !clash.is_empty() {
                    kit::label(ui, "Already in the share file with other content");
                    kit::hint(ui, "Replace the one in the file, or give yours another name so both stay.");
                }
                for (kind, name) in clash {
                    let k = share::key(kind, &name);
                    kit::card(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            kit::chip(ui, if kind == Kind::Tool { "tool" } else { "MCP" }, pal().primary, pal().primary_soft);
                            ui.label(RichText::new(&name).monospace().size(12.0).strong().semi_mono(ui).color(pal().ink));
                        });
                        let cur = self.settings_tab.share.resolutions.get(&k).cloned();
                        ui.horizontal_wrapped(|ui| {
                            if kit::toggle_chip(ui, "Replace the one in the file", cur == Some(Resolution::Replace)) {
                                self.settings_tab.share.resolutions.insert(k.clone(), Resolution::Replace);
                            }
                            if kit::toggle_chip(ui, "Export mine under another name", matches!(cur, Some(Resolution::Rename(_)))) && !matches!(cur, Some(Resolution::Rename(_))) {
                                self.settings_tab.share.resolutions.insert(k.clone(), Resolution::Rename(format!("{name}_2")));
                            }
                        });
                        if let Some(Resolution::Rename(n)) = self.settings_tab.share.resolutions.get_mut(&k) {
                            kit::line(ui, n, true);
                        }
                    });
                }
            }
            None => {}
        }
        if blocked.is_none() && count > 0 {
            let existing = self.settings_tab.share.existing.as_ref().and_then(|(_, r)| r.as_ref().ok());
            if let Err(e) = share::export_into(existing, &mine_tools, &mine_servers, &self.settings_tab.share.resolutions) {
                blocked = Some(e);
            }
        }
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(count > 0 && has_path && blocked.is_none(), |ui| {
                if kit::button(ui, &format!("Export {count} to the share file"), true, false) {
                    self.export_share(now);
                }
            });
            if !has_path {
                kit::hint(ui, "Give a share file above first.");
            }
        });
        if let Some(b) = &blocked {
            if has_path {
                ui.label(RichText::new(b).size(11.0).color(pal().danger));
            }
        }
        let notes = self.settings_tab.share.notes.clone();
        for n in &notes {
            ui.label(RichText::new(n).size(11.0).color(pal().danger));
        }
        kit::hint(ui, "Tool code and server arguments are exported as written: check them for anything private before you share the file. Entries already in the file that you do not export are kept.");
    }

    /// The ticked tools and servers.
    fn export_selection(&self) -> (Vec<crate::toollib::LibTool>, Vec<crate::mcp::McpServer>) {
        let sh = &self.settings_tab.share;
        (
            self.library.tools.iter().filter(|t| !sh.skip_tools.contains(&t.id)).cloned().collect(),
            self.config.mcp_servers.iter().filter(|s| !sh.skip_servers.contains(&s.name)).cloned().collect(),
        )
    }

    /// Read the share file once per path, if it exists: a missing file is an empty one, an unreadable one blocks the export.
    fn ensure_existing(&mut self) {
        let path = self.settings_tab.share.path.trim().to_string();
        if path.is_empty() || self.settings_tab.share.existing.as_ref().is_some_and(|(p, _)| *p == path) {
            return;
        }
        let r = if std::path::Path::new(&path).exists() { share::read(std::path::Path::new(&path)) } else { Ok(Bundle::default()) };
        self.settings_tab.share.existing = Some((path, r));
    }

    /// Write the chosen tools and servers to the share file.
    pub fn export_share(&mut self, now: f64) {
        let path = PathBuf::from(self.settings_tab.share.path.trim());
        if path.as_os_str().is_empty() {
            return self.show_toast("Give a share file first", now);
        }
        self.settings_tab.share.existing = None;
        self.ensure_existing();
        let (tools, servers) = self.export_selection();
        let existing = match self.settings_tab.share.existing.as_ref().map(|(_, r)| r) {
            Some(Ok(b)) => Some(b.clone()),
            Some(Err(e)) => return self.show_toast(format!("Couldn't export: {e}"), now),
            None => None,
        };
        let e = match share::export_into(existing.as_ref(), &tools, &servers, &self.settings_tab.share.resolutions) {
            Ok(e) => e,
            Err(e) => return self.show_toast(format!("Couldn't export: {e}"), now),
        };
        match share::write(&path, &e.text) {
            Ok(()) => {
                self.settings_tab.share.notes = e.notes;
                self.settings_tab.share.existing = None;
                self.settings_tab.share.resolutions.clear();
                self.remember_share_file(now);
                self.show_toast(format!("Exported {} tool{} and {} MCP server{} to {}", tools.len(), plural(tools.len()), servers.len(), plural(servers.len()), path.display()), now);
            }
            Err(e) => self.show_toast(format!("Couldn't export: {e}"), now),
        }
    }

    // ---- import ----------------------------------------------------------------------------------

    fn share_import_section(&mut self, ui: &mut Ui, now: f64) {
        kit::section(ui, "Import");
        kit::hint(ui, "Read the share file to see what it would change. New entries come in; entries you already have are left alone unless you choose Replace or Keep both.");
        let has_path = !self.settings_tab.share.path.trim().is_empty();
        ui.add_enabled_ui(has_path, |ui| {
            if kit::button(ui, "Read the share file", false, false) {
                self.read_share(now);
            }
        });
        if let Some(e) = &self.settings_tab.share.error {
            ui.label(RichText::new(e).size(11.5).color(pal().danger));
        }
        let Some(pv) = self.settings_tab.share.preview.as_mut() else { return };
        ui.add_space(6.0);
        kit::label(ui, &format!("From {}", pv.from));
        for s in &pv.bundle.skipped {
            ui.label(RichText::new(format!("Skipped: {s}")).size(11.0).color(pal().danger));
        }
        if pv.items.is_empty() {
            kit::hint(ui, "The file holds no tools or MCP servers.");
        }
        for (i, it) in pv.items.iter().enumerate() {
            kit::card(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    kit::chip(ui, if it.kind == Kind::Tool { "tool" } else { "MCP" }, pal().primary, pal().primary_soft);
                    ui.label(RichText::new(&it.name).monospace().size(12.0).strong().semi_mono(ui).color(pal().ink));
                    let (text, color) = match &it.status {
                        Status::New => ("new".to_string(), pal().primary),
                        Status::Same => ("same as yours".to_string(), pal().muted),
                        Status::Differs => ("differs from yours".to_string(), pal().danger),
                        Status::Invalid(why) => (format!("can't import: {why}"), pal().danger),
                    };
                    ui.label(RichText::new(text).size(11.0).color(color));
                });
                if !it.about.is_empty() {
                    kit::hint(ui, &it.about);
                }
                ui.horizontal_wrapped(|ui| match it.status {
                    Status::New => {
                        let on = pv.choices[i] == Choice::Take;
                        if kit::toggle_chip(ui, "Import", on) {
                            pv.choices[i] = if on { Choice::Skip } else { Choice::Take };
                        }
                    }
                    Status::Differs => {
                        for (c, label) in [(Choice::Skip, "Keep mine"), (Choice::Take, "Replace mine"), (Choice::KeepBoth, "Keep both")] {
                            if kit::toggle_chip(ui, label, pv.choices[i] == c) {
                                pv.choices[i] = c;
                            }
                        }
                    }
                    Status::Same | Status::Invalid(_) => {}
                });
            });
        }
        let wanted = pv.choices.iter().filter(|c| **c != Choice::Skip).count();
        ui.add_space(4.0);
        let mut apply = false;
        let mut cancel = false;
        ui.horizontal(|ui| {
            ui.add_enabled_ui(wanted > 0, |ui| {
                apply = kit::button(ui, &format!("Import {wanted}"), true, false);
            });
            cancel = kit::button(ui, "Cancel", false, false);
        });
        if apply {
            self.apply_share(now);
        } else if cancel {
            self.settings_tab.share.preview = None;
        }
    }

    /// Read the share file and show what it would change.
    pub fn read_share(&mut self, now: f64) {
        self.settings_tab.share.preview = None;
        self.settings_tab.share.error = None;
        let path = PathBuf::from(self.settings_tab.share.path.trim());
        match share::read(&path) {
            Ok(bundle) => {
                let items = share::plan(&bundle, &self.library, &self.config.mcp_servers);
                let choices = items.iter().map(|i| Choice::default_for(&i.status)).collect();
                self.remember_share_file(now);
                self.settings_tab.share.preview = Some(Preview { from: path.display().to_string(), bundle, items, choices });
            }
            Err(e) => self.settings_tab.share.error = Some(e),
        }
    }

    /// Do what the user chose in the preview.
    pub fn apply_share(&mut self, now: f64) {
        let Some(pv) = self.settings_tab.share.preview.take() else { return };
        let sum = share::apply(&pv.bundle, &pv.choices, &mut self.library, &mut self.config.mcp_servers, unix_now());
        self.tool_ui.scan = None;
        self.save_config(now);
        self.show_toast(format!("Imported: {}", sum.text()), now);
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

fn server_about(s: &crate::mcp::McpServer) -> String {
    if s.transport == "http" {
        s.url.clone()
    } else {
        format!("{} {}", s.command, s.args.join(" ")).trim().to_string()
    }
}
