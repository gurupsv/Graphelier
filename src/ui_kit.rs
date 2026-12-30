//! Small form widgets shared by the inspector, the "State & tools" page and the run console.
//! Every editor returns `true` when the value changed.

use egui::{Color32, FontId, Response, RichText, Stroke, TextEdit, Ui};

use crate::theme::*;

/// A caption. Give it to a field with `labelled_by`, so that a screen reader says what the field is for.
pub fn label(ui: &mut Ui, s: &str) -> Response {
    ui.label(RichText::new(s).size(11.5).medium(ui).color(pal().ink))
}

pub fn hint(ui: &mut Ui, s: &str) {
    // no-break spaces: "0 = LLM_…" beside a field moves to the next line as a whole
    let s = &s.replace("0 = ", "0\u{a0}=\u{a0}");
    ui.label(RichText::new(s).size(11.0).color(pal().muted));
}

/// The text of a section heading, also for folding sections: larger than what it heads, in the text colour.
pub fn heading(ui: &Ui, title: &str) -> RichText {
    RichText::new(title).size(14.0).semi(ui).color(pal().ink)
}

pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(2.0);
    ui.label(heading(ui, title));
    ui.add_space(4.0);
}

pub fn separator(ui: &mut Ui) {
    ui.add_space(14.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, pal().divider);
    ui.add_space(8.0);
}

/// Gives a field that has no caption of its own a name for a screen reader.
pub fn name(field: &Response, name: &str) {
    field.ctx.accesskit_node_builder(field.id, |node| node.set_label(name));
}

/// One-line text field with a caption above it.
pub fn field(ui: &mut Ui, caption: &str, value: &mut String, mono: bool) -> bool {
    let caption = label(ui, caption);
    one_line(ui, value, mono, 0.0).labelled_by(caption.id).changed()
}

/// One-line text field; `spoken` is what a screen reader calls it.
pub fn line(ui: &mut Ui, spoken: &str, value: &mut String, mono: bool) -> bool {
    line_before(ui, spoken, value, mono, 0.0)
}

/// The width a "Remove" button takes at the end of a row.
pub const REMOVE_W: f32 = 66.0;

/// A one-line text field that leaves `room` points of the row for the widget that follows it.
pub fn line_before(ui: &mut Ui, spoken: &str, value: &mut String, mono: bool, room: f32) -> bool {
    let field = one_line(ui, value, mono, room);
    name(&field, spoken);
    field.changed()
}

fn one_line(ui: &mut Ui, value: &mut String, mono: bool, room: f32) -> Response {
    let font = if mono { FontId::monospace(11.5) } else { FontId::proportional(12.0) };
    let width = (ui.available_width() - room).max(40.0);
    ui.add(TextEdit::singleline(value).font(font).text_color(pal().ink).desired_width(width))
}

/// Multi-line text area with a caption above it.
pub fn area(ui: &mut Ui, caption: &str, value: &mut String, rows: usize, mono: bool) -> bool {
    let caption = label(ui, caption);
    many_lines(ui, value, rows, mono).labelled_by(caption.id).changed()
}

/// [`area`] without a visible caption; `spoken` is what a screen reader calls it.
pub fn bare_area(ui: &mut Ui, spoken: &str, value: &mut String, rows: usize, mono: bool) -> bool {
    let field = many_lines(ui, value, rows, mono);
    name(&field, spoken);
    field.changed()
}

fn many_lines(ui: &mut Ui, value: &mut String, rows: usize, mono: bool) -> Response {
    let font = if mono { FontId::monospace(11.5) } else { FontId::proportional(12.0) };
    ui.add(TextEdit::multiline(value).font(font).text_color(pal().ink).desired_rows(rows).desired_width(f32::INFINITY).lock_focus(true))
}

pub fn check(ui: &mut Ui, value: &mut bool, text: &str) -> bool {
    ui.checkbox(value, RichText::new(text).size(12.0).color(pal().ink)).changed()
}

/// The height of `button`: a row that holds one and clips must be at least this high.
pub const BUTTON_H: f32 = 28.0;

/// A flat button; `primary` fills it with the brand colour, `danger` tints the text red.
pub fn button(ui: &mut Ui, text: &str, primary: bool, danger: bool) -> bool {
    let (fg, fill) = if primary {
        (ON_ACCENT, pal().accent_fill)
    } else if danger {
        (pal().danger, pal().panel)
    } else {
        (pal().ink, pal().panel)
    };
    let b = egui::Button::new(RichText::new(text).size(11.5).medium(ui).color(fg))
        .fill(fill)
        .stroke(Stroke::new(1.0, if primary { pal().accent_fill } else { pal().border }))
        .corner_radius(cr(6.0))
        .min_size(egui::vec2(0.0, BUTTON_H));
    ui.add(b).clicked()
}

pub fn small_button(ui: &mut Ui, text: &str, tip: &str) -> bool {
    let b = egui::Button::new(RichText::new(text).size(11.0).color(pal().muted)).fill(pal().panel).stroke(Stroke::new(1.0, pal().border)).corner_radius(cr(5.0));
    ui.add(b).on_hover_text(tip).clicked()
}

/// A small pill that is either on or off (filters, view tabs). Returns true when clicked.
pub fn toggle_chip(ui: &mut Ui, text: &str, on: bool) -> bool {
    let (fg, fill, edge) = if on { (pal().primary, pal().primary_soft, pal().label_border) } else { (pal().muted, pal().panel, pal().border) };
    let b = egui::Button::new(RichText::new(text).size(11.5).color(fg)).fill(fill).stroke(Stroke::new(1.0, edge)).corner_radius(cr(11.0)).min_size(egui::vec2(0.0, 22.0));
    ui.add(b).clicked()
}

/// A [`toggle_chip`] for a tint, with a dot in its canvas and accent colours before the name.
pub fn swatch_chip(ui: &mut Ui, text: &str, tint: &Colors, on: bool) -> bool {
    use egui::AtomExt as _;
    const DOT: f32 = 10.0;
    let (fg, fill, edge) = if on { (pal().primary, pal().primary_soft, pal().label_border) } else { (pal().muted, pal().panel, pal().border) };
    // An empty piece before the name keeps the room for the dot.
    let room = egui::Atom::default().atom_size(egui::vec2(DOT, DOT));
    let name = RichText::new(text).size(11.5).color(fg);
    let r = ui.add(egui::Button::new((room, name)).fill(fill).stroke(Stroke::new(1.0, edge)).corner_radius(cr(11.0)).min_size(egui::vec2(0.0, 22.0)));
    let center = egui::pos2(r.rect.left() + ui.spacing().button_padding.x + DOT / 2.0, r.rect.center().y);
    ui.painter().circle(center, DOT / 2.0, tint.canvas, Stroke::new(1.0, tint.primary));
    ui.painter().circle_filled(center, 3.0, tint.primary);
    r.clicked()
}

/// A pill showing `text` (for destinations, state keys, ...).
pub fn chip(ui: &mut Ui, text: &str, color: Color32, bg: Color32) {
    egui::Frame::new().fill(bg).corner_radius(cr(5.0)).inner_margin(egui::Margin::symmetric(7, 3)).show(ui, |ui| {
        ui.label(RichText::new(text).monospace().size(10.5).color(color));
    });
}

/// Run `add` inside a card (white, bordered).
pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new()
        .fill(pal().surface)
        .stroke(Stroke::new(1.0, pal().border))
        .corner_radius(cr(7.0))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}
