//! The workflow canvas: grid, edges, nodes, ports, floating controls and minimap.

use egui::{
    pos2, vec2, Align2, Color32, CursorIcon, Painter, Pos2, Rect, Sense, Shadow, Shape, Stroke,
    StrokeKind, Ui, Vec2,
};

use crate::app::{button, App, Connecting, NodeDrag, Sel, Tab, Tool, GRID};
use crate::icons::{self, Icon};
use crate::library::{draw_tile, snap_pos};
use crate::model::{EdgeKind, Kind, Node, NodeId};
use crate::runview::NodeRun;
use crate::theme::*;

const MIN_ZOOM: f32 = 0.25;
const MAX_ZOOM: f32 = 2.0;

/// Rounded elbow connector between an output (top) and an input (bottom) port.
/// Returns the polyline and the y of the horizontal run.
fn elbow(a: Pos2, b: Pos2, z: f32) -> (Vec<Pos2>, f32) {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let ymid = a.y + dy * 0.5;
    if dx.abs() < 0.5 {
        return (vec![a, b], ymid);
    }
    let r = (8.0 * z).min(dx.abs() / 2.0).min(dy.abs() / 4.0);
    let sx = dx.signum();
    let sy = if dy == 0.0 { 1.0 } else { dy.signum() };
    let mut pts = vec![a];
    let mut quad = |p0: Pos2, c: Pos2, p1: Pos2| {
        for i in 0..=6 {
            let t = i as f32 / 6.0;
            let u = 1.0 - t;
            pts.push(pos2(
                u * u * p0.x + 2.0 * u * t * c.x + t * t * p1.x,
                u * u * p0.y + 2.0 * u * t * c.y + t * t * p1.y,
            ));
        }
    };
    quad(pos2(a.x, ymid - sy * r), pos2(a.x, ymid), pos2(a.x + sx * r, ymid));
    quad(pos2(b.x - sx * r, ymid), pos2(b.x, ymid), pos2(b.x, ymid + sy * r));
    pts.push(b);
    (pts, ymid)
}

/// `p` with its axes swapped: left-to-right routing is top-to-bottom routing seen through this.
fn swap(p: Pos2) -> Pos2 {
    pos2(p.y, p.x)
}

/// The connector from output `a` to input `b` in either direction of flow, and where its label goes.
fn forward_edge(a: Pos2, b: Pos2, z: f32, lr: bool) -> (Vec<Pos2>, Pos2) {
    if lr {
        let (pts, xmid) = elbow(swap(a), swap(b), z);
        (pts.into_iter().map(swap).collect(), pos2(xmid, a.y + (b.y - a.y) * 0.56))
    } else {
        let (pts, ymid) = elbow(a, b, z);
        (pts, pos2(a.x + (b.x - a.x) * 0.56, ymid))
    }
}

/// A polyline through `pts` with the corners rounded to radius `r`.
fn rounded(pts: &[Pos2], r: f32) -> Vec<Pos2> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut out = vec![pts[0]];
    for w in pts.windows(3) {
        let (a, b, c) = (w[0], w[1], w[2]);
        let rr = r.min((b - a).length() / 2.0).min((c - b).length() / 2.0);
        let p0 = b + (a - b).normalized() * rr;
        let p1 = b + (c - b).normalized() * rr;
        for i in 0..=6 {
            let t = i as f32 / 6.0;
            let u = 1.0 - t;
            out.push(pos2(
                u * u * p0.x + 2.0 * u * t * b.x + t * t * p1.x,
                u * u * p0.y + 2.0 * u * t * b.y + t * t * p1.y,
            ));
        }
    }
    out.push(pts[pts.len() - 1]);
    out
}

/// Connector for an edge that points back up the graph (a loop): leave the output port downwards,
/// run around the right-hand side of both nodes and enter the target from above.
/// Returns the polyline and the midpoint of the vertical run (for the label).
fn back_edge(a: Pos2, b: Pos2, right: f32, z: f32) -> (Vec<Pos2>, Pos2) {
    let d = 22.0 * z;
    let raw = [
        a,
        pos2(a.x, a.y + d),
        pos2(right, a.y + d),
        pos2(right, b.y - d),
        pos2(b.x, b.y - d),
        b,
    ];
    let mid = pos2(right, (a.y + d + b.y - d) / 2.0);
    (rounded(&raw, 9.0 * z), mid)
}

fn dist_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len2 = ab.length_sq();
    if len2 == 0.0 {
        return (p - a).length();
    }
    let t = (((p - a).dot(ab)) / len2).clamp(0.0, 1.0);
    (p - (a + ab * t)).length()
}

/// A branch's label, saying when its nodes run once per item or per task.
fn branch_label(router: &Node, port: usize, name: &str) -> String {
    if router.maps() && port == 0 {
        format!("{name} · per {}", router.cfg.map_as.trim())
    } else if router.sends_tasks() {
        format!("{name} · per task")
    } else {
        name.to_string()
    }
}

fn draw_port(p: &Painter, c: Pos2, z: f32, color: Color32, hot: bool) {
    let r = 4.0 * z.max(0.6);
    if hot {
        p.circle_filled(c, r + 4.0, pal().primary_soft);
    }
    p.circle(c, r, pal().panel, Stroke::new(1.5 * z.max(0.6), color));
}

#[allow(clippy::too_many_arguments)]
fn draw_node(p: &Painter, n: &Node, rect: Rect, z: f32, selected: bool, hovered: bool, run: Option<NodeRun>, now: f64, activity: Option<&str>) {
    let rr = cr(10.0 * z);
    p.add(
        Shadow {
            offset: [0, (3.0 * z).round() as i8],
            blur: (4.0 * z).round() as u8,
            spread: 0,
            color: pal().shadow,
        }
        .as_shape(rect, rr),
    );
    p.rect_filled(rect, rr, pal().panel);
    let running = run == Some(NodeRun::Running);
    if running {
        // A soft halo that breathes, so the node being worked on stands out from far away.
        let pulse = (0.5 + 0.5 * (now * 4.0).sin()) as f32;
        let grow = (3.0 + 4.0 * pulse) * z;
        p.rect_stroke(rect.expand(grow), cr(10.0 * z + grow), Stroke::new((3.0 * z).max(2.0), pal().primary.gamma_multiply(0.10 + 0.22 * (1.0 - pulse))), StrokeKind::Outside);
    }
    let stroke = if selected {
        Stroke::new((2.0 * z).max(1.5), pal().selected)
    } else if running {
        Stroke::new((2.0 * z).max(1.5), pal().primary)
    } else if run == Some(NodeRun::Failed) {
        Stroke::new((2.0 * z).max(1.5), pal().danger)
    } else if hovered {
        Stroke::new((1.0 * z).max(1.0), pal().label_border)
    } else {
        Stroke::new((1.0 * z).max(1.0), pal().node_border)
    };
    p.rect_stroke(rect, rr, stroke, StrokeKind::Inside);

    let h = rect.height() / z;
    let tile = Rect::from_min_size(rect.min + vec2(13.0, (h - 32.0) / 2.0) * z, vec2(32.0, 32.0) * z);
    draw_tile(p, n.kind, tile, 7.0 * z, 18.0 * z);

    let cy = rect.center().y;
    let y_top = cy - 17.25 * z;
    let clip = Rect::from_min_max(
        pos2(rect.left() + 50.0 * z, rect.top()),
        pos2(rect.right() - 10.0 * z, rect.bottom()),
    );
    let tp = p.with_clip_rect(clip.intersect(p.clip_rect()));
    text(&tp, pos2(rect.left() + 55.0 * z, y_top + 9.0 * z), Align2::LEFT_CENTER, &n.name, 13.0 * z, W::Semi, false, pal().ink);
    text(&tp, pos2(rect.left() + 55.0 * z, y_top + 26.75 * z), Align2::LEFT_CENTER, &n.ident, 10.5 * z, W::Medium, true, pal().muted);
    if let Some(st) = run {
        let (col, ring) = match st {
            NodeRun::Running => (pal().primary, pal().primary_soft),
            NodeRun::Done => (pal().success, pal().success_ring),
            NodeRun::Waiting => (pal().glyph_amber, pal().tile_amber),
            NodeRun::Failed => (pal().danger, pal().danger_soft),
        };
        let c = pos2(rect.right() - 9.0 * z, rect.top() + 9.0 * z);
        p.circle_filled(c, 7.0 * z, ring);
        if st == NodeRun::Running {
            // A spinner: an arc that turns.
            let a0 = (now * 5.0) as f32;
            let pts: Vec<Pos2> = (0..=14).map(|i| {
                let a = a0 + i as f32 * 0.11 * std::f32::consts::PI;
                c + vec2(a.cos(), a.sin()) * 4.4 * z
            }).collect();
            p.add(egui::Shape::line(pts, Stroke::new((1.8 * z).max(1.2), col)));
        } else {
            p.circle_filled(c, 4.0 * z, col);
        }
    }
    if let (true, Some(what)) = (running && z >= 0.55, activity) {
        // What it is doing, under the node.
        let size = 10.5 * z;
        let w = measure(p, what, size, false) + 16.0 * z;
        let pill = Rect::from_center_size(pos2(rect.center().x, rect.bottom() + 14.0 * z), vec2(w, 18.0 * z));
        p.rect_filled(pill, cr(9.0 * z), pal().primary_soft);
        p.rect_stroke(pill, cr(9.0 * z), Stroke::new(1.0, pal().label_border), StrokeKind::Inside);
        text(p, pill.center(), Align2::CENTER_CENTER, what, size, W::Medium, false, pal().primary);
    }
    if (selected || hovered) && n.kind == Kind::Conditional && z > 0.5 {
        icons::paint(p, Icon::Dots, pos2(rect.right() - 13.0 * z - 8.0 * z, cy), 16.0 * z, pal().muted);
    }
}

impl App {
    fn screen_to_world(&self, canvas: Rect, s: Pos2) -> Pos2 {
        let v = (s - canvas.min - self.pan) / self.zoom;
        pos2(v.x, v.y)
    }

    pub fn zoom_about(&mut self, new_zoom: f32, anchor: Pos2, canvas: Rect) {
        let nz = new_zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        let w = (anchor - canvas.min - self.pan) / self.zoom;
        self.pan = anchor - canvas.min - w * nz;
        self.zoom = nz;
    }

    pub fn fit_to_view(&mut self, canvas: Rect, max_zoom: f32) {
        if self.graph.nodes.is_empty() {
            self.pan = Vec2::ZERO;
            self.zoom = 1.0;
            return;
        }
        let mut bb = Rect::NOTHING;
        for n in &self.graph.nodes {
            bb = bb.union(Rect::from_min_size(n.pos, n.kind.size()));
        }
        let avail = vec2(canvas.width() - 120.0, canvas.height() - 200.0).max(vec2(100.0, 100.0));
        let z = (avail.x / bb.width()).min(avail.y / bb.height()).clamp(MIN_ZOOM, max_zoom);
        self.zoom = z;
        let centre = bb.center().to_vec2() * z;
        self.pan = canvas.size() / 2.0 + vec2(0.0, 20.0) - centre;
    }

    pub fn canvas_ui(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter_at(r);
        let now = ui.input(|i| i.time);
        p.rect_filled(r, 0.0, pal().canvas);

        match self.tab {
            Tab::Graph => {}
            Tab::StateSchema => {
                self.settings_view(ui, r);
                return;
            }
            Tab::RunHistory => {
                self.run_view(ui, r);
                return;
            }
        }

        if let Some(max_zoom) = self.pending_fit.take() {
            self.fit_to_view(r, max_zoom);
        }

        let ptr = ui.input(|i| i.pointer.hover_pos());
        let ptr_in = ptr.is_some_and(|q| r.contains(q));

        // Zoom (pinch / ctrl+scroll) and pan (scroll) while hovering the canvas.
        if ptr_in {
            let zd = ui.input(|i| i.zoom_delta());
            if (zd - 1.0).abs() > 1e-4 {
                self.zoom_about(self.zoom * zd, ptr.unwrap(), r);
            }
            let sd = ui.input(|i| i.smooth_scroll_delta);
            if sd != Vec2::ZERO {
                self.pan += sd;
            }
        }

        let z = self.zoom;
        let origin = r.min + self.pan;
        let to_screen = |w: Pos2| pos2(origin.x + w.x * z, origin.y + w.y * z);

        // Background interaction first, so everything drawn later sits above it.
        let bg = ui.interact(r, ui.scope_id().with("canvas_bg"), Sense::click_and_drag());
        match self.tool {
            Tool::Pan => {
                ui.ctx().set_cursor_icon(if bg.dragged() { CursorIcon::Grabbing } else { CursorIcon::Grab });
            }
            Tool::AddNode => ui.ctx().set_cursor_icon(CursorIcon::Crosshair),
            _ => {}
        }
        // Shift+drag on the background draws a selection box; a plain drag pans.
        if bg.drag_started() && self.tool != Tool::Pan && ui.input(|i| i.modifiers.shift) {
            self.box_from = ui.input(|i| i.pointer.press_origin());
        }
        if bg.dragged() && self.box_from.is_none() {
            self.pan += bg.drag_delta();
        }

        // Dot grid
        let mut step = GRID * z;
        while step < 8.0 {
            step *= 2.0;
        }
        // Dots sit on the world grid: origin + k*step.
        let gx = r.left() + (origin.x - r.left()).rem_euclid(step);
        let gy0 = r.top() + (origin.y - r.top()).rem_euclid(step);
        let mut x = gx;
        while x < r.right() {
            let mut y = gy0;
            while y < r.bottom() {
                p.rect_filled(Rect::from_center_size(pos2(x, y), vec2(1.8, 1.8)), 0.0, pal().grid_dot);
                y += step;
            }
            x += step;
        }

        // Edges
        struct DrawnEdge {
            pts: Vec<Pos2>,
            label: Option<(String, Pos2)>,
            cond: bool,
            dashed: bool,
        }
        let lr = self.graph.settings.left_to_right;
        let mut drawn: Vec<DrawnEdge> = vec![];
        let mut loops = 0.0_f32;
        for e in &self.graph.edges {
            let (Some(a), Some(b)) = (self.graph.out_port(e.from, e.port), self.graph.in_port(e.to, e.to_port)) else {
                drawn.push(DrawnEdge { pts: vec![], label: None, cond: false, dashed: false });
                continue;
            };
            let (a, b) = (to_screen(a), to_screen(b));
            let from = self.graph.node(e.from);
            let cond = from.is_some_and(|n| n.kind == Kind::Conditional);
            let routes = from.is_some_and(Node::code_routes);
            let dashed = e.kind == EdgeKind::Dynamic || routes;
            let backward = if lr { b.x < a.x - 4.0 * z } else { b.y < a.y - 4.0 * z };
            let (pts, label_at) = if backward {
                // a loop runs around the far side of both cards: their right, or their bottom when flowing sideways
                let far = |id: NodeId| {
                    self.graph.node(id).map_or(0.0, |n| {
                        let end = n.pos + n.kind.size();
                        if lr { origin.y + end.y * z } else { origin.x + end.x * z }
                    })
                };
                let far = far(e.from).max(far(e.to)) + (34.0 + loops) * z;
                loops += 14.0;
                if lr {
                    let (pts, mid) = back_edge(swap(a), swap(b), far, z);
                    (pts.into_iter().map(swap).collect(), swap(mid))
                } else {
                    back_edge(a, b, far, z)
                }
            } else {
                forward_edge(a, b, z, lr)
            };
            let label = if cond {
                from.and_then(|n| n.rules.get(e.port).map(|rule| (branch_label(n, e.port, &rule.name), label_at)))
            } else {
                routes.then(|| ("goto".to_string(), label_at))
            };
            drawn.push(DrawnEdge { pts, label, cond, dashed });
        }
        for (i, de) in drawn.iter().enumerate() {
            if de.pts.len() < 2 {
                continue;
            }
            let selected = self.sel == Sel::Edge(i);
            if selected {
                p.add(Shape::line(de.pts.clone(), Stroke::new(5.0 * z.max(0.6), pal().primary_soft)));
            }
            let col = if selected || de.cond { pal().selected } else { pal().edge };
            let stroke = Stroke::new(1.5 * z.max(0.7), col);
            if de.dashed {
                p.extend(Shape::dashed_line(&de.pts, stroke, 6.0 * z.max(0.7), 4.0 * z.max(0.7)));
            } else {
                p.add(Shape::line(de.pts.clone(), stroke));
            }
        }
        // "asks" lines: an agent to the agents it may ask (display only)
        for a in self.graph.nodes.iter().filter(|n| n.kind == Kind::Agent && !self.graph.is_imported(n.id)) {
            for s in &a.cfg.subagents {
                let Some(b) = self.graph.nodes.iter().find(|b| b.id != a.id && b.kind == Kind::Agent && b.ident == s.trim()) else { continue };
                let (sa, sb) = (a.kind.size(), b.kind.size());
                // side to side, from whichever sides face each other
                let right = a.pos.x + sa.x * 0.5 <= b.pos.x + sb.x * 0.5;
                let from = to_screen(pos2(a.pos.x + if right { sa.x } else { 0.0 }, a.pos.y + sa.y * 0.5));
                let to = to_screen(pos2(b.pos.x + if right { 0.0 } else { sb.x }, b.pos.y + sb.y * 0.5));
                let stroke = Stroke::new(1.2 * z.max(0.7), pal().selected);
                p.extend(Shape::dashed_line(&[from, to], stroke, 2.0 * z.max(0.7), 4.0 * z.max(0.7)));
                p.circle_filled(to, 3.0 * z.max(0.7), pal().selected);
            }
        }
        // handoffs: an agent to the nodes its tools can pass the run to (from its settings, not edges)
        for a in self.graph.nodes.iter().filter(|n| n.kind == Kind::Agent && !self.graph.is_imported(n.id)) {
            for h in &a.cfg.handoffs {
                let Some(b) = self.graph.nodes.iter().find(|b| b.id != a.id && b.ident == h.trim()) else { continue };
                let (sa, sb) = (a.kind.size(), b.kind.size());
                let right = a.pos.x + sa.x * 0.5 <= b.pos.x + sb.x * 0.5;
                let from = to_screen(pos2(a.pos.x + if right { sa.x } else { 0.0 }, a.pos.y + sa.y * 0.7));
                let to = to_screen(pos2(b.pos.x + if right { 0.0 } else { sb.x }, b.pos.y + sb.y * 0.7));
                let stroke = Stroke::new(1.5 * z.max(0.7), pal().selected);
                p.extend(Shape::dashed_line(&[from, to], stroke, 6.0 * z.max(0.7), 4.0 * z.max(0.7)));
                p.circle_filled(to, 3.5 * z.max(0.7), pal().selected);
                drawn.push(DrawnEdge { pts: vec![], label: Some(("hands off".into(), from + (to - from) * 0.5)), cond: false, dashed: true });
            }
        }
        for de in &drawn {
            if let Some((name, c)) = &de.label {
                let tw = measure(&p, name, 10.5 * z, true) + 14.0 * z;
                let rect = Rect::from_center_size(*c, vec2(tw, 22.0 * z));
                p.rect_filled(rect, cr(5.0 * z), pal().panel);
                p.rect_stroke(rect, cr(5.0 * z), Stroke::new(1.0, pal().label_border), StrokeKind::Inside);
                text(&p, rect.center(), Align2::CENTER_CENTER, name, 10.5 * z, W::Medium, true, pal().primary);
            }
        }

        // Edge picking via background click
        if bg.clicked() && !ui.input(|i| i.modifiers.shift) {
            ui.memory_mut(|m| m.stop_text_input());
            if let Some(q) = bg.interact_pointer_pos() {
                match self.tool {
                    Tool::AddNode => {
                        let w = self.screen_to_world(r, q);
                        let size = Kind::Agent.size();
                        let id = self.graph.add_node(Kind::Agent, snap_pos(pos2(w.x, w.y) - size / 2.0, self.snap));
                        self.sel = Sel::Node(id);
                        self.mark_dirty(now);
                    }
                    _ => {
                        let hit = drawn.iter().position(|de| {
                            de.pts.windows(2).any(|s| dist_to_segment(q, s[0], s[1]) < 6.0)
                        });
                        self.sel = hit.map_or(Sel::None, Sel::Edge);
                    }
                }
            }
        }

        // Nodes (selected last so it renders on top)
        let chosen = self.selection();
        let mut order: Vec<NodeId> = self.graph.nodes.iter().map(|n| n.id).collect();
        if let Some(sel) = self.selected_node() {
            order.retain(|i| *i != sel);
            order.push(sel);
        }
        let connecting = self.connecting;
        let mut start_connect: Option<Connecting> = None;
        let mut open_child: Option<std::path::PathBuf> = None;
        let mut port_hot: Vec<(Pos2, bool)> = vec![];

        for id in &order {
            let Some(n) = self.graph.node(*id).cloned() else { continue };
            let n = &n;
            let rect = Rect::from_min_size(to_screen(n.pos), n.kind.size() * z);
            let hit = rect.intersect(r);
            if hit.width() <= 0.0 || hit.height() <= 0.0 {
                continue;
            }
            let resp = ui.interact(hit, ui.scope_id().with(("node", *id)), Sense::click_and_drag());
            let selected = chosen.contains(id);
            if resp.hovered() && connecting.is_none() {
                ui.ctx().set_cursor_icon(match self.tool {
                    Tool::Connect => CursorIcon::Crosshair,
                    Tool::Pan => CursorIcon::Grab,
                    _ => CursorIcon::PointingHand,
                });
            }
            let node_run = self.run.node_run.get(&n.ident).copied();
            let activity = if node_run == Some(NodeRun::Running) { self.run.activity_label(&n.ident, now) } else { None };
            draw_node(&p, n, rect, z, selected, resp.hovered(), node_run, now, activity.as_deref());
            if let Some(st) = node_run {
                // Hovering the run-status dot explains it and shows what the node produced.
                let badge = Rect::from_center_size(pos2(rect.right() - 9.0 * z, rect.top() + 9.0 * z), vec2(16.0, 16.0) * z.max(1.0));
                let tip = ui.interact(badge.intersect(hit), ui.scope_id().with(("badge", *id)), Sense::hover());
                if tip.hovered() && connecting.is_none() {
                    ui.ctx().set_cursor_icon(CursorIcon::Help);
                }
                let (name, ident) = (n.name.clone(), n.ident.clone());
                tip.on_hover_ui(|ui| self.run.badge_tooltip(ui, &name, &ident, st, now));
            }

            if resp.double_clicked() && n.kind == Kind::Subgraph {
                open_child = crate::model::subgraph_manifest(self.graph.base_dir.as_deref(), &n.cfg.subgraph);
            }
            if resp.clicked() || resp.drag_started() {
                let adding = ui.input(|i| i.modifiers.shift || i.modifiers.command);
                if resp.clicked() && adding {
                    self.toggle_selected(*id);
                } else if resp.drag_started() && self.selection().contains(id) {
                    self.sel = Sel::Node(*id); // dragging one of a group keeps the group
                } else {
                    self.set_selection(vec![*id]);
                }
                ui.memory_mut(|m| m.stop_text_input());
            }
            if resp.drag_started() {
                match self.tool {
                    Tool::Connect => {
                        let outs = self.graph.output_count(n);
                        let port = (0..outs)
                            .find(|pt| !self.graph.edges.iter().any(|e| e.from == *id && e.port == *pt))
                            .unwrap_or(0);
                        if outs > 0 {
                            start_connect = Some(Connecting { from: *id, port });
                        }
                    }
                    Tool::Pan => {}
                    _ => {
                        let others = self.selection().into_iter().filter(|x| x != id).filter_map(|x| self.graph.node(x).map(|n| (x, n.pos))).collect();
                        let start = self.graph.node(*id).map_or(Pos2::ZERO, |n| n.pos);
                        self.node_drag = Some(NodeDrag { id: *id, start, acc: Vec2::ZERO, others });
                    }
                }
            }
            if resp.dragged() {
                if self.tool == Tool::Pan {
                    self.pan += resp.drag_delta();
                } else if let Some(d) = self.node_drag.as_mut().filter(|d| d.id == *id) {
                    d.acc += resp.drag_delta() / z;
                    let acc = if self.snap {
                        vec2((d.acc.x / GRID).round() * GRID, (d.acc.y / GRID).round() * GRID)
                    } else {
                        d.acc
                    };
                    let moves: Vec<(NodeId, Pos2)> = std::iter::once((d.id, d.start)).chain(d.others.iter().copied()).map(|(id, from)| (id, from + acc)).collect();
                    for (id, pos) in moves {
                        if let Some(node) = self.graph.node_mut(id) {
                            node.pos = pos;
                        }
                    }
                    self.last_edit = Some(now);
                }
            }
            if resp.drag_stopped() {
                self.node_drag = None;
            }
        }

        // Ports (above nodes)
        for id in &order {
            let Some(n) = self.graph.node(*id) else { continue };
            let selected = self.sel == Sel::Node(*id);
            let ins: Vec<Pos2> = (0..n.kind.inputs()).filter_map(|j| self.graph.in_port(*id, j)).map(to_screen).collect();
            let outs: Vec<Pos2> = (0..self.graph.output_count(n)).filter_map(|j| self.graph.out_port(*id, j)).map(to_screen).collect();
            for &c in &ins {
                let hot = connecting.is_some_and(|cn| cn.from != *id);
                draw_port(&p, c, z, if selected { pal().selected } else { pal().edge }, hot);
                port_hot.push((c, hot));
            }
            for (j, &c) in outs.iter().enumerate() {
                if !r.contains(c) {
                    continue;
                }
                let cond = n.kind == Kind::Conditional;
                let hit = Rect::from_center_size(c, vec2(22.0, 22.0));
                let resp = ui.interact(hit, ui.scope_id().with(("out", *id, j)), Sense::drag());
                if resp.hovered() || resp.dragged() {
                    ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
                }
                let active = connecting.is_some_and(|cn| cn.from == *id && cn.port == j);
                let col = if selected || cond { pal().selected } else { pal().edge };
                draw_port(&p, c, z, col, resp.hovered() || active || self.tool == Tool::Connect);
                if resp.drag_started() {
                    start_connect = Some(Connecting { from: *id, port: j });
                    self.sel = Sel::Node(*id);
                }
            }
        }
        if let Some(c) = start_connect {
            self.connecting = Some(c);
        }
        if let Some(manifest) = open_child {
            let now = ui.input(|i| i.time);
            self.open_subgraph(&manifest, now);
        }

        // Live connection preview + completion
        if let Some(cn) = self.connecting {
            let q = ui.input(|i| i.pointer.latest_pos());
            if let (Some(q), Some(a)) = (q, self.graph.out_port(cn.from, cn.port)) {
                let a = to_screen(a);
                let (pts, _) = forward_edge(a, q, z, lr);
                p.add(Shape::line(pts, Stroke::new(1.5 * z.max(0.7), pal().primary)));
                p.circle_filled(q, 3.5, pal().primary);
            }
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
            if !ui.input(|i| i.pointer.any_down()) {
                if let Some(q) = q {
                    let also = ui.input(|i| i.modifiers.shift);
                    self.finish_connection(cn, q, r, now, also);
                }
                self.connecting = None;
            }
        }

        // The selection box being dragged
        if let Some(from) = self.box_from {
            let to = ui.input(|i| i.pointer.latest_pos()).unwrap_or(from);
            let area = Rect::from_two_pos(from, to);
            p.rect_filled(area, 0.0, pal().primary.gamma_multiply(0.07));
            p.rect_stroke(area, 0.0, Stroke::new(1.0, pal().primary), StrokeKind::Inside);
            if !ui.input(|i| i.pointer.any_down()) {
                let world = Rect::from_two_pos(self.screen_to_world(r, from), self.screen_to_world(r, to));
                self.select_in(world);
                self.box_from = None;
            }
        }
        let count = self.selection().len();
        if count > 1 {
            let key = if cfg!(target_os = "macos") { "Cmd+" } else { "Ctrl+" };
            let hint = format!("{count} nodes selected · {key}C copy · {key}D duplicate · Del delete");
            let w = measure(&p, &hint, 11.0, false) + 24.0;
            let pill = Rect::from_center_size(pos2(r.center().x, r.top() + 90.0), vec2(w, 26.0));
            p.rect_filled(pill, cr(6.0), pal().primary_soft);
            text(&p, pill.center(), Align2::CENTER_CENTER, &hint, 11.0, W::Medium, false, pal().primary);
        }

        self.canvas_overlays(ui, &p, r, now);
        self.canvas_rect = r;
        self.find_ui(ui, r);
    }

    /// The pointer as a point of the graph, while it is over the canvas.
    pub fn pointer_in_world(&self, ui: &Ui) -> Option<Pos2> {
        ui.input(|i| i.pointer.latest_pos()).filter(|q| self.canvas_rect.contains(*q)).map(|q| self.screen_to_world(self.canvas_rect, q))
    }

    /// Lays every node out again and fits the result in view; one undo step.
    pub fn auto_arrange(&mut self, now: f64) {
        crate::layout::auto_layout(&mut self.graph);
        self.node_drag = None;
        self.pending_fit = Some(1.0);
        self.mark_dirty(now);
    }

    fn finish_connection(&mut self, cn: Connecting, q: Pos2, r: Rect, now: f64, also: bool) {
        if !r.contains(q) {
            return;
        }
        let z = self.zoom;
        let origin = r.min + self.pan;
        let mut best: Option<(f32, NodeId, usize)> = None;
        for n in &self.graph.nodes {
            if n.id == cn.from {
                continue;
            }
            let rect = Rect::from_min_size(pos2(origin.x + n.pos.x * z, origin.y + n.pos.y * z), n.kind.size() * z);
            let inside = rect.expand(6.0).contains(q);
            for j in 0..n.kind.inputs() {
                let Some(c) = self.graph.in_port(n.id, j).map(|c| pos2(origin.x + c.x * z, origin.y + c.y * z)) else { continue };
                let d = (c - q).length();
                if (inside || d < 26.0) && best.is_none_or(|b| d < b.0) {
                    best = Some((d, n.id, j));
                }
            }
        }
        if let Some((_, to, to_port)) = best {
            // Shift adds a destination to a router branch (it then runs them in parallel) instead of re-routing it
            let made = if also { self.graph.connect_also(cn.from, cn.port, to, to_port) } else { self.graph.connect(cn.from, cn.port, to, to_port) };
            if made {
                self.mark_dirty(now);
            }
        }
    }

    fn canvas_overlays(&mut self, ui: &mut Ui, p: &Painter, r: Rect, now: f64) {
        // Title block
        // a hidden library leaves its "show" button in this corner: the title moves aside for it
        let left = if self.library_open { 24.0 } else { 62.0 };
        let tb = Rect::from_min_size(r.min + vec2(left, 20.0), vec2(260.0, 50.0));
        p.rect_filled(tb, 0.0, pal().canvas);
        text_tracked(p, pos2(tb.left(), tb.top() + 7.5), "WORKFLOW / 01", 10.0, W::Medium, true, 1.15, pal().primary);
        text(p, pos2(tb.left(), tb.top() + 20.0 + 15.0), Align2::LEFT_CENTER, &self.workflow_name, 25.0, W::Bold, false, pal().ink);

        // Direction of flow (click to switch) and auto-layout
        let lr = self.graph.settings.left_to_right;
        let pill = Rect::from_min_size(pos2(r.right() - 19.0 - 115.0, r.top() + 27.0), vec2(115.0, 27.0));
        let resp = button(ui, pill, "orientation");
        p.rect_filled(pill, cr(6.0), if resp.hovered() { pal().surface } else { pal().panel });
        p.rect_stroke(pill, cr(6.0), Stroke::new(1.0, pal().node_border), StrokeKind::Inside);
        icons::paint(p, if lr { Icon::LeftToRight } else { Icon::TopToBottom }, pill.left_center() + vec2(9.0 + 7.0, 0.0), 14.0, pal().muted);
        text(p, pill.left_center() + vec2(30.0, 0.0), Align2::LEFT_CENTER, if lr { "Left to right" } else { "Top to bottom" }, 11.0, W::Medium, false, pal().muted);
        let tip = if lr { "Switch to top to bottom (lays the graph out again)" } else { "Switch to left to right (lays the graph out again)" };
        if resp.on_hover_text(tip).clicked() {
            self.graph.settings.left_to_right = !lr;
            self.auto_arrange(now);
        }
        let arrange = Rect::from_min_size(pos2(pill.left() - 8.0 - 92.0, pill.top()), vec2(92.0, 27.0));
        let resp = button(ui, arrange, "auto_layout");
        p.rect_filled(arrange, cr(6.0), if resp.hovered() { pal().surface } else { pal().panel });
        p.rect_stroke(arrange, cr(6.0), Stroke::new(1.0, pal().node_border), StrokeKind::Inside);
        text(p, arrange.center(), Align2::CENTER_CENTER, "Auto-layout", 11.0, W::Medium, false, pal().muted);
        if resp.on_hover_text("Arrange all nodes (Undo puts them back)").clicked() {
            self.auto_arrange(now);
        }

        // Tool palette
        let tools = Rect::from_min_size(pos2(r.left() + 20.0, r.bottom() - 58.0), vec2(181.0, 40.0));
        card(p, tools, 9.0);
        let defs = [
            (Tool::Select, Icon::Cursor, "Select (V)"),
            (Tool::Pan, Icon::Pan, "Pan (H)"),
            (Tool::Connect, Icon::Connector, "Connect (C)"),
            (Tool::AddNode, Icon::Plus, "Add node (A)"),
        ];
        for (i, (tool, icon, tip)) in defs.iter().enumerate() {
            let b = Rect::from_min_size(tools.min + vec2(5.0 + i as f32 * 34.0, 5.0), vec2(31.0, 30.0));
            let resp = button(ui, b, tip);
            let active = self.tool == *tool;
            if active {
                p.rect_filled(b, cr(5.0), pal().primary_soft);
            } else if resp.hovered() {
                p.rect_filled(b, cr(5.0), pal().surface);
            }
            icons::paint(p, *icon, b.center(), 17.0, if active { pal().primary } else { pal().muted });
            if resp.on_hover_text(*tip).clicked() {
                self.tool = *tool;
            }
        }
        p.line_segment(
            [tools.min + vec2(141.5, 11.0), tools.min + vec2(141.5, 29.0)],
            Stroke::new(1.0, pal().node_border),
        );
        let fit = Rect::from_min_size(tools.min + vec2(145.0, 5.0), vec2(31.0, 30.0));
        let fresp = button(ui, fit, "fit");
        if fresp.hovered() {
            p.rect_filled(fit, cr(5.0), pal().surface);
        }
        icons::paint(p, Icon::Fit, fit.center(), 17.0, pal().muted);
        if fresp.on_hover_text("Fit to view").clicked() {
            self.fit_to_view(r, 1.5);
        }

        // Zoom
        let zr = Rect::from_min_size(pos2(r.left() + 209.0, r.bottom() - 58.0), vec2(95.0, 37.0));
        card(p, zr, 8.0);
        let cy = zr.center().y;
        let minus = Rect::from_center_size(pos2(zr.left() + 10.0 + 7.5, cy), vec2(22.0, 24.0));
        let plus = Rect::from_center_size(pos2(zr.left() + 70.0 + 7.5, cy), vec2(22.0, 24.0));
        let label = Rect::from_center_size(pos2(zr.left() + 34.0 + 13.5, cy), vec2(34.0, 24.0));
        let centre = r.center();
        for (rect, icon, delta, id) in [(minus, Icon::Minus, -0.1_f32, "zoom_out"), (plus, Icon::Plus, 0.1, "zoom_in")] {
            let resp = button(ui, rect, id);
            if resp.hovered() {
                p.rect_filled(rect, cr(4.0), pal().surface);
            }
            icons::paint(p, icon, rect.center(), 15.0, pal().muted);
            if resp.clicked() {
                let nz = ((self.zoom + delta) * 10.0).round() / 10.0;
                self.zoom_about(nz, centre, r);
            }
        }
        let lresp = button(ui, label, "zoom_reset");
        text(p, label.center(), Align2::CENTER_CENTER, &format!("{}%", (self.zoom * 100.0).round()), 11.0, W::Medium, true, pal().ink);
        if lresp.on_hover_text("Reset zoom to 100%").clicked() {
            self.zoom_about(1.0, centre, r);
        }

        // Undo / redo (Cmd/Ctrl+Z, Cmd/Ctrl+Shift+Z): greyed out when there is nothing to step to
        let ur = Rect::from_min_size(pos2(zr.right() + 8.0, zr.top()), vec2(62.0, 37.0));
        card(p, ur, 8.0);
        let now = ui.input(|i| i.time);
        let (undo, redo) = (self.history.can_undo(&self.graph), self.history.can_redo(&self.graph));
        let ukey = if cfg!(target_os = "macos") { "Cmd+" } else { "Ctrl+" };
        for (i, icon, id, enabled, tip) in [
            (0.0, Icon::Undo, "undo", undo, format!("Undo ({ukey}Z)")),
            (1.0, Icon::Redo, "redo", redo, format!("Redo ({ukey}Shift+Z)")),
        ] {
            let rect = Rect::from_center_size(pos2(ur.left() + 17.0 + i * 28.0, ur.center().y), vec2(24.0, 24.0));
            let resp = button(ui, rect, id);
            if enabled && resp.hovered() {
                p.rect_filled(rect, cr(4.0), pal().surface);
            }
            icons::paint(p, icon, rect.center(), 15.0, if enabled { pal().muted } else { pal().faint });
            if resp.on_hover_text(tip).clicked() && enabled {
                if icon == Icon::Undo {
                    self.undo(now);
                } else {
                    self.redo(now);
                }
            }
        }

        self.minimap(ui, p, r);
    }

    fn minimap(&mut self, ui: &mut Ui, p: &Painter, r: Rect) {
        let card_r = Rect::from_min_size(pos2(r.right() - 16.0 - 149.0, r.bottom() - 16.0 - 101.0), vec2(149.0, 101.0));
        if r.width() < 520.0 {
            return;
        }
        card(p, card_r, 8.0);
        text_tracked(p, pos2(card_r.left() + 9.0, card_r.top() + 7.0 + 6.75), "MINIMAP", 8.5, W::Medium, true, 1.0, pal().muted);
        let ov = Rect::from_min_size(card_r.min + vec2(9.0, 25.0), vec2(131.0, 69.0));
        p.rect_filled(ov, cr(4.0), pal().primary_hint);
        p.rect_stroke(ov, cr(4.0), Stroke::new(1.0, pal().label_border), StrokeKind::Inside);

        let mut bb = Rect::NOTHING;
        for n in &self.graph.nodes {
            bb = bb.union(Rect::from_min_size(n.pos, n.kind.size()));
        }
        let chosen = self.selection();
        let z = self.zoom;
        let vis = Rect::from_min_size(pos2(-self.pan.x / z, -self.pan.y / z), r.size() / z);
        if !bb.is_positive() {
            bb = vis;
        }
        let world = bb.union(vis).expand(24.0);
        let scale = (ov.width() / world.width()).min(ov.height() / world.height());
        let off = ov.center() - world.center().to_vec2() * scale;
        let map = |w: Pos2| pos2(off.x + w.x * scale, off.y + w.y * scale);
        let mp = p.with_clip_rect(ov.shrink(1.0));
        for n in &self.graph.nodes {
            let a = map(n.pos);
            let rect = Rect::from_min_size(a, n.kind.size() * scale);
            let sel = chosen.contains(&n.id);
            mp.rect_filled(rect, cr(1.5), if sel { pal().primary } else { pal().minimap_node });
        }
        let vr = Rect::from_min_max(map(vis.min), map(vis.max));
        mp.rect_filled(vr, 0.0, pal().primary.gamma_multiply(0.055));
        mp.rect_stroke(vr, cr(2.0), Stroke::new(1.0, pal().primary), StrokeKind::Inside);

        let resp = ui.interact(ov, ui.scope_id().with("minimap"), Sense::click_and_drag());
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if resp.clicked() || resp.dragged() {
            if let Some(q) = resp.interact_pointer_pos() {
                let w = pos2((q.x - off.x) / scale, (q.y - off.y) / scale);
                self.pan = r.size() / 2.0 - vec2(w.x, w.y) * z;
            }
        }
    }
}

fn card(p: &Painter, rect: Rect, radius: f32) {
    p.add(
        Shadow {
            offset: [0, 3],
            blur: 8,
            spread: 0,
            color: pal().shadow,
        }
        .as_shape(rect, cr(radius)),
    );
    p.rect_filled(rect, cr(radius), pal().panel);
    p.rect_stroke(rect, cr(radius), Stroke::new(1.0, pal().node_border), StrokeKind::Inside);
}
