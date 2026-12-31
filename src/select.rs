//! Selecting several nodes, copy, paste and duplicate, and finding a node by name.
//!
//! `App::sel` stays the one node the inspector shows. `App::group` holds the whole selection, and counts only while it
//! contains that node: anything that sets `sel` to another node or to nothing therefore drops the group by itself.

use std::path::PathBuf;

use egui::{pos2, vec2, Id, Key, Pos2, Rect, Ui, Vec2};

use crate::app::{App, Sel};
use crate::model::{Edge, EdgeKind, Kind, Node, NodeId, ToolDef};

/// What was copied: the nodes, the edges between them and the tools and MCP servers their agents use.
#[derive(Clone)]
pub struct Clip {
    nodes: Vec<Node>,
    edges: Vec<Edge>,
    tools: Vec<ToolDef>,
    mcp_servers: Vec<crate::mcp::McpServer>,
    /// The folder of the workflow copied from, for relative subgraph paths.
    base_dir: Option<PathBuf>,
}

impl Clip {
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// What goes on the system clipboard, so that the paste shortcut reaches Graphelier and other text is not mistaken for it.
    pub fn marker(&self) -> String {
        format!("Graphelier nodes: {}", self.nodes.iter().map(|n| n.name.as_str()).collect::<Vec<_>>().join(", "))
    }
}

/// How far a pasted copy is moved from what it was copied from.
const STEP: f32 = 32.0;

impl App {
    /// The selected nodes (empty when nothing or an edge is selected).
    pub fn selection(&self) -> Vec<NodeId> {
        let Some(primary) = self.selected_node() else { return vec![] };
        if self.group.contains(&primary) {
            self.group.iter().copied().filter(|&id| self.graph.node(id).is_some()).collect()
        } else {
            vec![primary]
        }
    }

    /// Selects `ids`; the last one is the node the inspector shows.
    pub fn set_selection(&mut self, ids: Vec<NodeId>) {
        self.sel = ids.last().map_or(Sel::None, |&id| Sel::Node(id));
        self.group = ids;
    }

    /// Adds `id` to the selection, or takes it out.
    pub fn toggle_selected(&mut self, id: NodeId) {
        let mut ids = self.selection();
        match ids.iter().position(|&x| x == id) {
            Some(i) => {
                ids.remove(i);
            }
            None => ids.push(id),
        }
        self.set_selection(ids);
    }

    pub fn select_all(&mut self) {
        self.set_selection(self.graph.nodes.iter().map(|n| n.id).collect());
    }

    /// Adds every node whose card touches `area` (world coordinates).
    pub fn select_in(&mut self, area: Rect) {
        let mut ids = self.selection();
        for n in &self.graph.nodes {
            if area.intersects(Rect::from_min_size(n.pos, n.kind.size())) && !ids.contains(&n.id) {
                ids.push(n.id);
            }
        }
        self.set_selection(ids);
    }

    /// The nodes whose name or code identifier contains `query`, ignoring case.
    pub fn find_nodes(&self, query: &str) -> Vec<NodeId> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return vec![];
        }
        self.graph.nodes.iter().filter(|n| n.name.to_lowercase().contains(&q) || n.ident.to_lowercase().contains(&q)).map(|n| n.id).collect()
    }

    /// Selects the match after the selected node (the first one when none is) and brings it to the middle of the canvas.
    pub fn find_next(&mut self, query: &str) {
        let found = self.find_nodes(query);
        let at = self.selected_node().and_then(|s| found.iter().position(|&id| id == s));
        let Some(&id) = found.get(at.map_or(0, |i| (i + 1) % found.len())) else { return };
        self.show_node(id);
    }

    /// Selects `id` and brings it to the middle of the canvas.
    pub fn show_node(&mut self, id: NodeId) {
        self.set_selection(vec![id]);
        if let Some(n) = self.graph.node(id) {
            if self.canvas_rect.is_positive() {
                let centre = n.pos + n.kind.size() / 2.0;
                self.pan = self.canvas_rect.size() / 2.0 - centre.to_vec2() * self.zoom;
            }
        }
    }

    /// The box opened by the find shortcut: Enter goes to the next match, Escape closes it.
    pub fn find_ui(&mut self, ui: &mut Ui, canvas: Rect) {
        let Some(mut query) = self.find.take() else { return };
        let id = Id::unique("find_node");
        let area = Rect::from_min_size(pos2(canvas.center().x - 130.0, canvas.top() + 27.0), vec2(260.0, 27.0));
        let resp = ui.put(area, egui::TextEdit::singleline(&mut query).id(id).hint_text("Find node, then Enter"));
        let (enter, escape) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        if escape {
            return;
        }
        if resp.lost_focus() && enter {
            self.find_next(&query);
        } else if resp.lost_focus() {
            return; // clicked elsewhere
        }
        ui.memory_mut(|m| m.request_focus(id));
        if !query.trim().is_empty() {
            let count = self.find_nodes(&query).len();
            let text = if count == 0 { "no match".to_string() } else { format!("{count} match(es)") };
            crate::theme::text(ui.painter(), pos2(area.right() + 8.0, area.center().y), egui::Align2::LEFT_CENTER, &text, 11.0, crate::theme::W::Medium, false, crate::theme::pal().muted);
        }
        self.find = Some(query);
    }

    /// The selected nodes that can be copied, and how many of the selection cannot: Start and End (a graph has one of
    /// each) and nodes of an imported file (their code stays in that file).
    fn clip_of_selection(&self) -> (Option<Clip>, usize) {
        let ids = self.selection();
        let nodes: Vec<Node> = ids
            .iter()
            .filter_map(|&id| self.graph.node(id))
            .filter(|n| !matches!(n.kind, Kind::Start | Kind::End) && !self.graph.is_imported(n.id))
            .cloned()
            .collect();
        let left_out = ids.len() - nodes.len();
        if nodes.is_empty() {
            return (None, left_out);
        }
        let has = |id: NodeId| nodes.iter().any(|n| n.id == id);
        let edges = self.graph.edges.iter().filter(|e| e.kind != EdgeKind::Dynamic && has(e.from) && has(e.to)).cloned().collect();
        let used: Vec<&str> = nodes.iter().flat_map(|n| n.cfg.tools.iter().map(String::as_str)).collect();
        let tools = self.graph.tools.iter().filter(|t| used.contains(&t.name.as_str())).cloned().collect();
        let mcp_servers = self.graph.mcp_servers.iter().filter(|s| used.iter().any(|u| crate::mcp::server_of(u) == Some(s.name.as_str()))).cloned().collect();
        (Some(Clip { nodes, edges, tools, mcp_servers, base_dir: self.graph.base_dir.clone() }), left_out)
    }

    /// Copies the selection; returns the text to put on the system clipboard.
    pub fn copy_selection(&mut self, now: f64) -> Option<String> {
        let (clip, left_out) = self.clip_of_selection();
        let Some(clip) = clip else {
            if left_out > 0 {
                self.show_toast("Start, End and nodes of an imported file can't be copied", now);
            }
            return None;
        };
        let text = clip.marker();
        let skipped = if left_out > 0 { format!(" ({left_out} left out: Start, End or from the imported file)") } else { String::new() };
        self.show_toast(format!("Copied {} node(s){skipped}", clip.len()), now);
        self.clip = Some(clip);
        Some(text)
    }

    /// Pastes what was copied, centred on `at` (world coordinates) or a step away from the original.
    pub fn paste(&mut self, at: Option<Pos2>, now: f64) {
        if let Some(clip) = self.clip.clone() {
            self.insert(&clip, at, now);
        }
    }

    pub fn duplicate_selection(&mut self, now: f64) {
        match self.clip_of_selection().0 {
            Some(clip) => self.insert(&clip, None, now),
            None => self.show_toast("Start, End and nodes of an imported file can't be copied", now),
        }
    }

    fn insert(&mut self, clip: &Clip, at: Option<Pos2>, now: f64) {
        let bounds = clip.nodes.iter().fold(Rect::NOTHING, |r, n| r.union(Rect::from_min_size(n.pos, n.kind.size())));
        let mut shift = at.map_or(vec2(STEP, STEP), |c| c - bounds.center());
        // one shift for the whole group, so that it keeps its shape
        if let Some(n) = clip.nodes.first() {
            shift = self.place(n.kind, n.pos + shift) - n.pos;
        }
        // never exactly on top of a node: a paste would look like nothing happened
        let covers = |g: &crate::model::Graph, shift: Vec2| clip.nodes.iter().any(|n| g.nodes.iter().any(|m| (m.pos - (n.pos + shift)).length() < 8.0));
        for _ in 0..64 {
            if !covers(&self.graph, shift) {
                break;
            }
            shift += vec2(STEP, STEP);
        }
        let mut ids: Vec<(NodeId, NodeId)> = vec![];
        let mut idents: Vec<(String, String)> = vec![];
        for n in &clip.nodes {
            let ident = self.graph.unique_ident(&n.ident, None);
            let mut name = n.name.clone();
            while self.graph.nodes.iter().any(|m| m.name == name) {
                name.push_str(" copy");
            }
            let id = self.graph.push_node(n.kind, name, ident.clone(), n.rules.clone());
            let base = self.graph.base_dir.clone();
            if let Some(m) = self.graph.node_mut(id) {
                m.cfg = n.cfg.clone();
                m.pos = n.pos + shift;
                let sub = m.cfg.subgraph.trim().to_string();
                if !sub.is_empty() && clip.base_dir != base {
                    m.cfg.subgraph = crate::model::relative_to(base.as_deref(), &crate::model::subgraph_dir(clip.base_dir.as_deref(), &sub));
                }
            }
            ids.push((n.id, id));
            idents.push((n.ident.clone(), ident));
        }
        // names of other nodes that were copied along now mean the copies
        let renamed = |s: &str| idents.iter().find(|(old, _)| old == s.trim()).map_or_else(|| s.to_string(), |(_, new)| new.clone());
        for &(_, id) in &ids {
            if let Some(m) = self.graph.node_mut(id) {
                m.cfg.handoffs = m.cfg.handoffs.iter().map(|h| renamed(h)).collect();
                m.cfg.subagents = m.cfg.subagents.iter().map(|h| renamed(h)).collect();
                m.cfg.on_error = renamed(&m.cfg.on_error);
            }
        }
        let new_id = |old: NodeId| ids.iter().find(|(o, _)| *o == old).map(|(_, n)| *n);
        for e in &clip.edges {
            if let (Some(from), Some(to)) = (new_id(e.from), new_id(e.to)) {
                self.graph.edges.push(Edge { from, to, ..*e });
            }
        }
        for t in &clip.tools {
            if !self.graph.tools.iter().any(|x| x.name == t.name) {
                self.graph.tools.push(t.clone());
            }
        }
        for s in &clip.mcp_servers {
            if !self.graph.mcp_servers.iter().any(|x| x.name == s.name) {
                self.graph.mcp_servers.push(s.clone());
            }
        }
        self.set_selection(ids.iter().map(|(_, n)| *n).collect());
        self.mark_dirty(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ToolDef;
    use egui::pos2;

    /// Start -> a -> b -> End, where `a` hands off to `b` and uses a tool.
    fn app() -> (App, NodeId, NodeId) {
        let mut app = App::new();
        let a = app.graph.add_node(Kind::Agent, pos2(100.0, 200.0));
        let b = app.graph.add_node(Kind::Agent, pos2(100.0, 320.0));
        let bident = app.graph.node(b).unwrap().ident.clone();
        app.graph.tools.push(ToolDef { name: "look".into(), ..Default::default() });
        let cfg = &mut app.graph.node_mut(a).unwrap().cfg;
        cfg.handoffs = vec![bident];
        cfg.tools = vec!["look".into()];
        assert!(app.graph.connect(a, 0, b, 0));
        (app, a, b)
    }

    #[test]
    fn a_group_is_dropped_when_something_else_is_selected() {
        let (mut app, a, b) = app();
        app.set_selection(vec![a, b]);
        assert_eq!(app.selection(), [a, b]);
        app.sel = Sel::Node(app.graph.nodes[0].id);
        assert_eq!(app.selection(), [app.graph.nodes[0].id]);
        app.sel = Sel::None;
        assert!(app.selection().is_empty());
        app.set_selection(vec![a]);
        app.toggle_selected(b);
        app.toggle_selected(a);
        assert_eq!(app.selection(), [b]);
    }

    #[test]
    fn a_paste_keeps_edges_and_references_inside_the_copy() {
        let (mut app, a, b) = app();
        app.select_all(); // Start and End are left out
        assert!(app.copy_selection(0.0).is_some());
        let (nodes, edges) = (app.graph.nodes.len(), app.graph.edges.len());
        app.paste(None, 0.0);
        assert_eq!((app.graph.nodes.len(), app.graph.edges.len()), (nodes + 2, edges + 1));
        let new = app.selection();
        assert_eq!(new.len(), 2);
        assert!(!new.contains(&a) && !new.contains(&b));
        let (x, y) = (app.graph.node(new[0]).unwrap(), app.graph.node(new[1]).unwrap());
        assert_eq!(x.cfg.handoffs, std::slice::from_ref(&y.ident), "the copy hands off to the copy");
        assert!(x.ident != app.graph.node(a).unwrap().ident && x.name.ends_with(" copy"));
        assert!(app.graph.edges.iter().any(|e| e.from == x.id && e.to == y.id));
        assert!(app.graph.nodes.iter().filter(|n| n.pos == x.pos).count() == 1);
        assert!(app.unsaved);
    }

    #[test]
    fn a_pasted_group_keeps_its_shape_and_its_first_block_lands_on_the_grid() {
        for snap in [true, false] {
            let (mut app, a, b) = app();
            app.config.snap = snap;
            app.graph.node_mut(b).unwrap().pos = pos2(107.0, 325.0);
            app.set_selection(vec![a, b]);
            app.copy_selection(0.0);
            app.paste(Some(pos2(503.0, 501.0)), 0.0);
            let new = app.selection();
            let at = |id| app.graph.node(id).unwrap().pos;
            assert_eq!(at(new[1]) - at(new[0]), vec2(7.0, 125.0));
            assert_eq!(crate::layout::aligned(&app.graph, &new[..1]), snap);
        }
    }

    #[test]
    fn a_paste_into_another_tab_brings_the_tools_along() {
        let (mut app, a, _) = app();
        app.set_selection(vec![a]);
        app.copy_selection(0.0);
        app.open_graph(crate::docs::blank_graph(), "Other".into(), false);
        assert!(app.selection().is_empty());
        app.paste(Some(pos2(500.0, 500.0)), 0.0);
        assert_eq!(app.graph.nodes.len(), 3);
        assert_eq!(app.graph.tools.iter().filter(|t| t.name == "look").count(), 1);
        let n = app.graph.node(app.selection()[0]).unwrap();
        assert!((Rect::from_min_size(n.pos, n.kind.size()).center() - pos2(500.0, 500.0)).length() <= crate::model::GRID);
    }

    #[test]
    fn find_goes_through_the_matches_in_turn() {
        let (mut app, a, b) = app();
        app.canvas_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0));
        assert_eq!(app.find_nodes("AGENT"), [a, b]);
        assert!(app.find_nodes("  ").is_empty() && app.find_nodes("zzz").is_empty());
        app.find_next("agent");
        assert_eq!(app.sel, Sel::Node(a));
        app.find_next("agent");
        assert_eq!(app.sel, Sel::Node(b));
        let n = app.graph.node(b).unwrap();
        assert_eq!((n.pos + n.kind.size() / 2.0).to_vec2() + app.pan, vec2(400.0, 300.0), "centred");
        app.find_next("agent");
        assert_eq!(app.sel, Sel::Node(a), "it wraps");
    }

    #[test]
    fn deleting_removes_the_whole_selection() {
        let (mut app, a, b) = app();
        app.set_selection(vec![a, b]);
        app.delete_selection(0.0);
        assert_eq!(app.graph.nodes.len(), 2);
        assert!(app.graph.edges.is_empty());
    }
}
