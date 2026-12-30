//! Left panel: searchable node library with drag-to-canvas.

use egui::{pos2, vec2, Align2, CursorIcon, FontId, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder};

use crate::app::{border_line, button, describe, App, Sel};
use crate::icons::{self, Icon};
use crate::model::{Kind, GRID};
use crate::theme::*;

const SECTIONS: [(&str, &[Kind]); 3] = [
    ("FLOW CONTROL", &[Kind::Start, Kind::Conditional, Kind::Merge, Kind::End]),
    ("AGENTS & TOOLS", &[Kind::Agent, Kind::Model, Kind::ToolNode, Kind::Tool, Kind::Human, Kind::Subgraph]),
    ("STATE", &[Kind::UpdateState]),
];

impl App {
    /// The button at the top left of the canvas that brings a hidden library back.
    pub(crate) fn show_library_button(&mut self, ui: &mut Ui, canvas: Rect) {
        let p = ui.painter_at(canvas);
        let b = Rect::from_min_size(pos2(canvas.left() + 20.0, canvas.top() + 27.0), vec2(30.0, 28.0));
        let resp = button(ui, b, "open_library", "Show node library");
        p.rect_filled(b, cr(6.0), if resp.hovered() { pal().surface } else { pal().panel });
        p.rect_stroke(b, cr(6.0), Stroke::new(1.0, pal().border), StrokeKind::Inside);
        icons::paint(&p, Icon::SidebarLeft, b.center(), 16.0, pal().muted);
        if resp.on_hover_text("Show node library").clicked() {
            let now = ui.input(|i| i.time);
            self.set_panel(true, true, now);
        }
    }

    pub fn library_ui(&mut self, ui: &mut Ui, r: Rect, canvas: Rect) {
        let p = ui.painter_at(r);
        let now = ui.input(|i| i.time);
        p.rect_filled(r, 0.0, pal().panel);
        border_line(&p, r.right_top(), r.right_bottom());

        let x0 = r.left() + 18.0;
        let w = r.width() - 18.0 - 19.0;

        // Heading
        text(&p, pos2(x0, r.top() + 18.0 + 11.0), Align2::LEFT_CENTER, "Node library", 17.0, W::Bold, false, pal().ink);
        text(&p, pos2(x0, r.top() + 44.0 + 8.5), Align2::LEFT_CENTER, "Drag blocks onto the canvas", 12.0, W::Regular, false, pal().muted);

        let collapse = Rect::from_center_size(pos2(r.right() - 18.0 - 8.0, r.top() + 29.0), vec2(28.0, 28.0));
        let cresp = button(ui, collapse, "collapse_library", "Hide node library");
        if cresp.hovered() {
            p.rect_filled(collapse, cr(5.0), pal().surface);
        }
        icons::paint(&p, Icon::SidebarLeft, collapse.center(), 16.0, pal().muted);
        if cresp.on_hover_text("Hide node library").clicked() {
            self.set_panel(true, false, now);
        }

        // Search field
        let field = Rect::from_min_size(pos2(x0, r.top() + 78.0), vec2(w, 35.0));
        let focused = ui.ctx().memory(|m| m.has_focus(Self::search_id()));
        p.rect_filled(field, cr(7.0), if focused { pal().panel } else { pal().surface });
        p.rect_stroke(
            field,
            cr(7.0),
            Stroke::new(1.0, if focused { pal().selected } else { pal().field_border }),
            StrokeKind::Inside,
        );
        icons::paint(&p, Icon::Search, pos2(field.left() + 10.0 + 7.5, field.center().y), 15.0, pal().muted);
        let chip = Rect::from_center_size(pos2(field.right() - 7.0 - 8.5, field.center().y), vec2(17.0, 20.0));
        p.rect_filled(chip, cr(4.0), pal().panel);
        p.rect_stroke(chip, cr(4.0), Stroke::new(1.0, pal().border), StrokeKind::Inside);
        text(&p, chip.center(), Align2::CENTER_CENTER, "/", 11.0, W::Medium, false, pal().muted);
        let ex0 = field.left() + 34.0;
        let ex1 = chip.left() - 6.0;
        let edit_rect = Rect::from_center_size(
            pos2((ex0 + ex1) / 2.0, field.center().y),
            vec2(ex1 - ex0, 18.0),
        );
        let mut child = ui.new_child(UiBuilder::new().max_rect(edit_rect));
        child.add(
            egui::TextEdit::singleline(&mut self.search)
                .id(Self::search_id())
                .frame(egui::Frame::NONE)
                .font(FontId::proportional(12.0))
                .text_color(pal().ink)
                .hint_text(RichText::new("Find a node…").color(pal().muted))
                .desired_width(edit_rect.width()),
        );

        // The list is drawn in a clipped child `Ui` (the inspector's pattern) so a short panel gets a
        // vertical scroll bar instead of cutting the lower cards and the hint off. The bar is solid and
        // sits in the gutter on the right, so the cards keep their width.
        let body = Rect::from_min_max(pos2(x0, r.top() + 130.0), pos2(r.right() - 4.0, r.bottom()));
        let q = self.search.trim().to_lowercase();
        let matches = |k: Kind| {
            q.is_empty()
                || k.label().to_lowercase().contains(&q)
                || k.subtitle().to_lowercase().contains(&q)
        };
        // The cards are painted, not laid out by egui, so the list's height has to be said out loud or
        // the scroll area has nothing to scroll.
        let mut list_height: f32 = SECTIONS
            .iter()
            .map(|(_, kinds)| kinds.iter().filter(|k| matches(**k)).count())
            .filter(|n| *n > 0)
            .map(|n| 21.0 + n as f32 * 53.0 + 11.0)
            .sum();
        if list_height == 0.0 {
            list_height = 32.0; // the "no match" line
        }
        list_height += 76.0 + 12.0; // the hint card and the space under it
        let mut child = ui.new_child(UiBuilder::new().max_rect(body));
        child.set_clip_rect(body.intersect(ui.clip_rect()));
        child.spacing_mut().scroll = egui::style::ScrollStyle::solid();
        let mut area = ScrollArea::vertical().id_salt("lib_scroll").auto_shrink([false, false]);
        // A new search starts at the top of its results.
        if self.lib_query != q {
            self.lib_query.clone_from(&q);
            area = area.vertical_scroll_offset(0.0);
        }
        let mut any = false;
        let mut to_add: Option<Kind> = None;
        let out = area.show(&mut child, |ui| {
            ui.set_width(w);
            let (list, _) = ui.allocate_exact_size(vec2(w, list_height), Sense::hover());
            let p = ui.painter().clone();
            let x = list.left();
            let mut y = list.top();
            for (title, kinds) in SECTIONS {
                let visible: Vec<Kind> = kinds.iter().copied().filter(|k| matches(*k)).collect();
                if visible.is_empty() {
                    continue;
                }
                any = true;
                text_tracked(&p, pos2(x, y + 7.5), title, 10.0, W::Bold, false, 1.05, pal().muted);
                y += 21.0;
                for kind in visible {
                    let card = Rect::from_min_size(pos2(x, y), vec2(w, 47.0));
                    let resp = ui
                        .interact(card, ui.scope_id().with(("lib", kind.label())), Sense::click_and_drag())
                        .on_hover_cursor(CursorIcon::Grab);
                    describe(&resp, egui::Role::Button, &format!("Add {}: {}", kind.label(), kind.subtitle()), None);
                    if resp.gained_focus() {
                        resp.scroll_to_me(None);
                    }
                    let hot = resp.hovered() || self.lib_drag == Some(kind);
                    p.rect_filled(card, cr(7.0), if hot { pal().surface } else { pal().panel });
                    p.rect_stroke(card, cr(7.0), Stroke::new(1.0, if hot { pal().label_border } else { pal().border }), StrokeKind::Inside);
                    draw_tile(&p, kind, Rect::from_min_size(card.min + vec2(9.0, 9.5), vec2(28.0, 28.0)), 6.0, 16.0);
                    text(&p, pos2(card.left() + 46.0, card.top() + 7.0 + 8.5), Align2::LEFT_CENTER, kind.label(), 12.0, W::Semi, false, pal().ink);
                    text(&p, pos2(card.left() + 46.0, card.top() + 24.0 + 7.75), Align2::LEFT_CENTER, kind.subtitle(), 10.5, W::Regular, false, pal().muted);
                    icons::paint(&p, Icon::DragHandle, pos2(card.right() - 9.0 - 6.5, card.center().y), 13.0, pal().faint);

                    if resp.drag_started() {
                        self.lib_drag = Some(kind);
                    }
                    if resp.dragged() {
                        if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                            ghost(ui, kind, pos, canvas.contains(pos));
                        }
                    }
                    if resp.drag_stopped() {
                        if let Some(pos) = ui.input(|i| i.pointer.latest_pos()) {
                            if canvas.contains(pos) {
                                let world = (pos - canvas.min - self.pan) / self.zoom;
                                let top_left = pos2(world.x, world.y) - kind.size() / 2.0;
                                let id = self.graph.add_node(kind, self.place(kind, top_left));
                                self.sel = Sel::Node(id);
                                self.mark_dirty(now);
                            }
                        }
                        self.lib_drag = None;
                    } else if resp.clicked() {
                        to_add = Some(kind);
                    }
                    y += 53.0;
                }
                y += 11.0;
            }

            if !any {
                text(
                    &p,
                    pos2(x, y + 10.0),
                    Align2::LEFT_CENTER,
                    &format!("No nodes match “{}”", self.search.trim()),
                    12.0,
                    W::Regular,
                    false,
                    pal().muted,
                );
                y += 32.0;
            }

            // Hint card
            let hint = Rect::from_min_size(pos2(x, y), vec2(w, 76.0));
            p.rect_filled(hint, cr(8.0), pal().primary_hint);
            icons::paint(&p, Icon::Connector, pos2(hint.left() + 11.0 + 7.5, hint.top() + 11.0 + 8.0), 15.0, pal().primary);
            text(&p, pos2(hint.left() + 11.0 + 21.0, hint.top() + 11.0 + 8.5), Align2::LEFT_CENTER, "Connect nodes", 11.5, W::Semi, false, pal().primary);
            let galley = p.layout(
                "Drag from an output port to another node’s input.".to_string(),
                FontId::proportional(11.0),
                pal().muted,
                hint.width() - 22.0,
            );
            p.galley(pos2(hint.left() + 11.0, hint.top() + 33.0), galley, pal().muted);
        });
        // Kept for the tests; egui itself remembers the position between frames.
        self.lib_scroll = out.state.clamped_offset().y;

        if let Some(kind) = to_add {
            // Click-to-add: drop the node near the centre of the visible canvas, cascading.
            let c = (canvas.center() - canvas.min - self.pan) / self.zoom;
            let k = (self.graph.nodes.len() % 6) as f32 * GRID;
            let top_left = pos2(c.x, c.y) - kind.size() / 2.0 + vec2(k, k);
            let id = self.graph.add_node(kind, self.place(kind, top_left));
            self.sel = Sel::Node(id);
            self.mark_dirty(now);
        }
    }

    /// Where a card dropped with its corner at `corner` goes: onto the grid, unless snapping is off.
    pub(crate) fn place(&self, kind: Kind, corner: egui::Pos2) -> egui::Pos2 {
        if self.config.snap {
            kind.on_grid(corner)
        } else {
            corner
        }
    }
}

pub fn draw_tile(p: &egui::Painter, kind: Kind, rect: Rect, radius: f32, glyph: f32) {
    let (bg, fg) = kind.colors();
    p.rect_filled(rect, cr(radius), bg);
    icons::paint(p, kind.icon(), rect.center(), glyph, fg);
}

/// Floating preview while dragging a library item.
fn ghost(ui: &Ui, kind: Kind, pos: egui::Pos2, over_canvas: bool) {
    let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("lib_ghost")));
    let size = kind.size();
    let rect = Rect::from_center_size(pos, size);
    let alpha = if over_canvas { 230 } else { 140 };
    painter.rect_filled(rect, cr(10.0), pal().panel.gamma_multiply(alpha as f32 / 255.0));
    painter.rect_stroke(
        rect,
        cr(10.0),
        Stroke::new(1.5, if over_canvas { pal().selected } else { pal().node_border }),
        StrokeKind::Inside,
    );
    draw_tile(&painter, kind, Rect::from_min_size(rect.min + vec2(13.0, (size.y - 32.0) / 2.0), vec2(32.0, 32.0)), 7.0, 18.0);
    text(&painter, pos2(rect.left() + 55.0, rect.center().y), Align2::LEFT_CENTER, kind.label(), 13.0, W::Semi, false, pal().ink);
}
