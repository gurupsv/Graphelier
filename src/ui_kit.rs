//! Small form widgets shared by the inspector, the "State & tools" page and the run console.
//! Every editor returns `true` when the value changed.

use egui::{Align, Color32, Context, FontId, Id, Layout, Response, RichText, Stroke, TextEdit, Ui};

use crate::highlight;
use crate::theme::*;

/// A caption. Give it to a field with `labelled_by`, so that a screen reader says what the field is for.
pub fn label(ui: &mut Ui, s: &str) -> Response {
    ui.label(RichText::new(s).size(11.5).medium(ui).color(pal().ink))
}

pub fn hint(ui: &mut Ui, s: &str) {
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

/// The room a "Remove" button takes at the end of a row. Measured, because the interface font can be changed.
pub fn remove_room(ui: &Ui) -> f32 {
    small_button_width(ui, "Remove") + ui.spacing().item_spacing.x + 2.0
}

/// A folding section. egui's header does not wrap its title by itself, and one long title widens the whole form.
pub fn fold(title: RichText) -> egui::CollapsingHeader<'static> {
    egui::CollapsingHeader::new(title).wrap_mode(egui::TextWrapMode::Wrap)
}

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
    many_lines(ui, value, rows, Text::plain(mono)).labelled_by(caption.id).changed()
}

/// [`area`] for Python: monospace, with syntax colours.
pub fn code_area(ui: &mut Ui, caption: &str, value: &mut String, rows: usize) -> bool {
    let caption = label(ui, caption);
    many_lines(ui, value, rows, Text::Python).labelled_by(caption.id).changed()
}

/// [`area`] without a visible caption; `spoken` is what a screen reader calls it.
pub fn bare_area(ui: &mut Ui, spoken: &str, value: &mut String, rows: usize, mono: bool) -> bool {
    let field = many_lines(ui, value, rows, Text::plain(mono));
    name(&field, spoken);
    field.changed()
}

/// What a text box holds. A monospace box is not always code (lists are edited in one), so Python is asked for.
#[derive(Clone, Copy, PartialEq)]
enum Text {
    Prose,
    Mono,
    Python,
}

impl Text {
    fn plain(mono: bool) -> Self {
        if mono {
            Text::Mono
        } else {
            Text::Prose
        }
    }
}

fn many_lines(ui: &mut Ui, value: &mut String, rows: usize, text: Text) -> Response {
    let font = if text == Text::Prose { FontId::proportional(12.0) } else { FontId::monospace(11.5) };
    text_box(ui, value, rows, font, text == Text::Python)
}

fn text_box(ui: &mut Ui, value: &mut String, rows: usize, font: FontId, python: bool) -> Response {
    let mut colours = highlight::layouter(font.clone());
    let mut field = TextEdit::multiline(value).font(font).text_color(pal().ink).desired_rows(rows).desired_width(f32::INFINITY).lock_focus(true);
    if python {
        field = field.layouter(&mut colours);
    }
    ui.add(field)
}

/// Which prompt or code field is open large. `pass` is when it was last drawn: a field that is gone (another tab or node
/// came to the front) closes its window this way, without anyone having to say so.
#[derive(Clone, Copy)]
struct Expanded {
    field: Id,
    pass: u64,
    /// The window has just opened: its text takes the keyboard.
    fresh: bool,
}

fn expanded_key() -> Id {
    Id::unique("expanded_field")
}

fn expanded(ctx: &Context) -> Option<Expanded> {
    let now = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<Expanded>(expanded_key())).filter(|e| e.pass + 1 >= now)
}

/// A prompt or code field is open large: the shortcuts of the window behind it wait.
pub fn field_expanded(ctx: &Context) -> bool {
    expanded(ctx).is_some()
}

/// [`area`] for a prompt or code, which does not read well in a narrow panel: "Expand" opens the same text large.
/// `captioned` is false when something above already says what the field is; `caption` still names it.
pub fn long_area(ui: &mut Ui, caption: &str, captioned: bool, value: &mut String, rows: usize, mono: bool) -> bool {
    long_text(ui, caption, captioned, value, rows, Text::plain(mono))
}

/// [`long_area`] for Python whose caption is said above it.
pub fn long_code_area(ui: &mut Ui, caption: &str, value: &mut String, rows: usize) -> bool {
    long_text(ui, caption, false, value, rows, Text::Python)
}

fn long_text(ui: &mut Ui, caption: &str, captioned: bool, value: &mut String, rows: usize, text: Text) -> bool {
    let id = ui.make_persistent_id(("expand", caption));
    let mut heading = None;
    ui.horizontal(|ui| {
        if captioned {
            heading = Some(label(ui, caption));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let open = egui::Button::new(RichText::new("Expand").size(11.0).color(pal().muted)).fill(pal().panel).stroke(Stroke::new(1.0, pal().border)).corner_radius(cr(5.0));
            let open = ui.add(open).on_hover_text("Edit in a large window");
            name(&open, &format!("Expand {caption}"));
            if open.clicked() {
                let now = ui.ctx().cumulative_pass_nr();
                ui.ctx().data_mut(|d| d.insert_temp(expanded_key(), Expanded { field: id, pass: now, fresh: true }));
                ui.ctx().request_repaint();
            }
        });
    });
    let mut field = many_lines(ui, value, rows, text);
    match heading {
        Some(heading) => field = field.labelled_by(heading.id),
        None => name(&field, caption),
    }
    let inline = field.changed();
    expanded_window(ui.ctx(), id, caption, value, text) || inline
}

/// The large window of [`long_area`]. The text is the field's own, so what is typed is already there on closing.
fn expanded_window(ctx: &Context, id: Id, title: &str, value: &mut String, text: Text) -> bool {
    let Some(state) = expanded(ctx).filter(|e| e.field == id) else { return false };
    let drawn = Expanded { pass: ctx.cumulative_pass_nr(), fresh: false, ..state };
    ctx.data_mut(|d| d.insert_temp(expanded_key(), drawn));
    let screen = ctx.content_rect().size();
    let (width, height) = ((screen.x - 80.0).clamp(240.0, 860.0), (screen.y - 190.0).max(120.0));
    let mut changed = false;
    let shown = egui::Modal::new(id.with("window")).show(ctx, |ui| {
        ui.set_width(width);
        ui.label(RichText::new(title).size(16.0).strong().semi(ui).color(pal().ink));
        ui.add_space(8.0);
        egui::ScrollArea::vertical().max_height(height).min_scrolled_height(height).show(ui, |ui| {
            let font = if text == Text::Prose { FontId::proportional(14.0) } else { FontId::monospace(13.0) };
            let row = ui.fonts_mut(|f| f.row_height(&font));
            let field = text_box(ui, value, (height / row) as usize, font, text == Text::Python);
            name(&field, title);
            if state.fresh {
                field.request_focus();
            }
            changed = field.changed();
        });
        ui.add_space(8.0);
        button(ui, "Done", true, false)
    });
    if shown.inner || shown.should_close() {
        ctx.data_mut(|d| d.remove::<Expanded>(expanded_key()));
        ctx.request_repaint();
    }
    changed
}

/// A number where 0 means "nothing set here". It reads `unset` then, and takes that word or an empty box typed, so a 0
/// is never shown where something else applies. `suffix` is the unit of a set value.
pub fn unset_number<'a, N: egui::emath::Numeric>(value: &'a mut N, unset: &'static str, suffix: &'static str) -> egui::DragValue<'a> {
    let set = value.to_f64() != 0.0;
    let drag = egui::DragValue::new(value)
        .custom_formatter(move |n, decimals| if n == 0.0 { unset.to_string() } else { egui::emath::format_with_decimals_in_range(n, decimals) })
        .custom_parser(move |typed| typed_number(typed, unset));
    if set && !suffix.is_empty() {
        drag.suffix(suffix)
    } else {
        drag
    }
}

/// What was typed into an [`unset_number`].
fn typed_number(typed: &str, unset: &str) -> Option<f64> {
    let bare = |s: &str| s.chars().filter(|c| !c.is_whitespace()).map(|c| if c == '−' { '-' } else { c }).collect::<String>();
    let typed = bare(typed);
    if typed.is_empty() || typed.eq_ignore_ascii_case(&bare(unset)) {
        return Some(0.0);
    }
    typed.parse().ok().filter(|n: &f64| n.is_finite())
}

/// The hint beside such a number: where it comes from while unset (`without` is what happens when that is unset too),
/// and what it overrides once set.
pub fn source_hint(ui: &mut Ui, set: bool, var: &str, without: &str) {
    // no-break spaces: the words stay with the name they lead to, also when the hint moves to the next line
    let text = match (set, without) {
        (true, _) => format!("instead\u{a0}of\u{a0}{var}"),
        (false, "") => format!("from\u{a0}{var}"),
        (false, without) => format!("from\u{a0}{var}, else {without}"),
    };
    hint(ui, &text);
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

/// The width [`small_button`] takes with this text.
pub fn small_button_width(ui: &Ui, text: &str) -> f32 {
    ui.painter().layout_no_wrap(text.into(), FontId::proportional(11.0), pal().muted).size().x + 2.0 * ui.spacing().button_padding.x
}

/// A small pill that is either on or off (filters, view tabs). Returns true when clicked.
pub fn toggle_chip(ui: &mut Ui, text: &str, on: bool) -> bool {
    let (fg, fill, edge) = if on { (pal().primary, pal().primary_soft, pal().label_border) } else { (pal().muted, pal().panel, pal().border) };
    let b = egui::Button::new(RichText::new(text).size(11.5).color(fg)).fill(fill).stroke(Stroke::new(1.0, edge)).corner_radius(cr(11.0)).min_size(egui::vec2(0.0, CONTROL_H));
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
    let r = ui.add(egui::Button::new((room, name)).fill(fill).stroke(Stroke::new(1.0, edge)).corner_radius(cr(11.0)).min_size(egui::vec2(0.0, CONTROL_H)));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_field_takes_its_unset_word_or_nothing_as_zero() {
        for typed in ["", "  ", "Default", "default", "0"] {
            assert_eq!(typed_number(typed, "Default"), Some(0.0), "{typed:?}");
        }
        assert_eq!(typed_number("no limit", "No limit"), Some(0.0));
        assert_eq!(typed_number("1 000", "Default"), Some(1000.0));
        assert_eq!(typed_number("2.5", "Default"), Some(2.5));
        for typed in ["twelve", "inf", "NaN", "12 messages"] {
            assert_eq!(typed_number(typed, "Default"), None, "{typed:?}");
        }
    }
}
