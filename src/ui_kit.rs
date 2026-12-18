//! Small form widgets shared by the inspector, the "State & tools" page and the run console.
//! Every editor returns `true` when the value changed.

use egui::{Color32, FontId, RichText, Stroke, TextEdit, Ui};

use crate::theme::*;

pub fn label(ui: &mut Ui, s: &str) {
    ui.label(RichText::new(s).size(11.5).strong().color(INK));
}

pub fn hint(ui: &mut Ui, s: &str) {
    ui.label(RichText::new(s).size(11.0).color(MUTED));
}

/// `UPPERCASE` section heading.
pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(title.to_uppercase()).size(10.0).strong().color(MUTED));
}

pub fn separator(ui: &mut Ui) {
    ui.add_space(4.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, BORDER);
    ui.add_space(4.0);
}

/// One-line text field with a caption above it.
pub fn field(ui: &mut Ui, caption: &str, value: &mut String, mono: bool) -> bool {
    label(ui, caption);
    line(ui, value, mono)
}

pub fn line(ui: &mut Ui, value: &mut String, mono: bool) -> bool {
    let font = if mono { FontId::monospace(11.5) } else { FontId::proportional(12.0) };
    ui.add(TextEdit::singleline(value).font(font).text_color(INK).desired_width(f32::INFINITY)).changed()
}

/// Multi-line text area with a caption above it.
pub fn area(ui: &mut Ui, caption: &str, value: &mut String, rows: usize, mono: bool) -> bool {
    if !caption.is_empty() {
        label(ui, caption);
    }
    let font = if mono { FontId::monospace(11.5) } else { FontId::proportional(12.0) };
    ui.add(TextEdit::multiline(value).font(font).text_color(INK).desired_rows(rows).desired_width(f32::INFINITY).lock_focus(true)).changed()
}

pub fn check(ui: &mut Ui, value: &mut bool, text: &str) -> bool {
    ui.checkbox(value, RichText::new(text).size(12.0).color(INK)).changed()
}

/// A flat button; `primary` fills it with the brand colour, `danger` tints the text red.
pub fn button(ui: &mut Ui, text: &str, primary: bool, danger: bool) -> bool {
    let (fg, fill) = if primary {
        (Color32::WHITE, PRIMARY)
    } else if danger {
        (DANGER, WHITE)
    } else {
        (INK, WHITE)
    };
    let b = egui::Button::new(RichText::new(text).size(11.5).strong().color(fg))
        .fill(fill)
        .stroke(Stroke::new(1.0, if primary { PRIMARY } else { BORDER }))
        .corner_radius(cr(6.0))
        .min_size(egui::vec2(0.0, 28.0));
    ui.add(b).clicked()
}

pub fn small_button(ui: &mut Ui, text: &str, tip: &str) -> bool {
    let b = egui::Button::new(RichText::new(text).size(11.0).color(MUTED)).fill(WHITE).stroke(Stroke::new(1.0, BORDER)).corner_radius(cr(5.0));
    ui.add(b).on_hover_text(tip).clicked()
}

/// A small pill that is either on or off (filters, view tabs). Returns true when clicked.
pub fn toggle_chip(ui: &mut Ui, text: &str, on: bool) -> bool {
    let (fg, fill, edge) = if on { (PRIMARY, PRIMARY_SOFT, LABEL_BORDER) } else { (MUTED, WHITE, BORDER) };
    let b = egui::Button::new(RichText::new(text).size(11.5).color(fg)).fill(fill).stroke(Stroke::new(1.0, edge)).corner_radius(cr(11.0)).min_size(egui::vec2(0.0, 22.0));
    ui.add(b).clicked()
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
        .fill(SURFACE)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(cr(7.0))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}
