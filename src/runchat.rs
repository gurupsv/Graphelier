//! The Run tab's left pane: History and Run options (folded), the chat transcript and the box a request is typed
//! into. The rules (which key, which answer, what a run looks like) are pure functions in `runreport.rs`.

use egui::containers::menu::{MenuButton, MenuConfig};
use egui::style::ScrollAnimation;
use egui::text::{CCursor, CCursorRange};
use egui::{pos2, Align, Align2, Id, Key, KeyboardShortcut, Layout, Modifiers, PopupCloseBehavior, Rect, RichText, ScrollArea, Sense, Stroke, Ui, UiBuilder};

use crate::app::App;
use crate::json;
use crate::runreport::{self, Answer, ChatTurn, TurnEnd};
use crate::runview::{RunStatus, RunView};
use crate::theme::*;
use crate::ui_kit as kit;

/// Entries kept in one tab's transcript.
const KEEP_TURNS: usize = 50;
/// Characters of a long final output drawn until *Show all* is pressed.
const SHOWN: usize = 6000;
const HEAD_H: f32 = 28.0;
/// Sizes of the chat: what is read (the desktop's usual size) and what is said about it.
const TEXT: f32 = 13.0;
const META: f32 = 11.5;
/// The widest one of your own messages is, as a share of the chat.
const MINE_SHARE: f32 = 0.8;
/// What the empty box says.
pub(crate) const BOX_HINT: &str = "Describe what you want done. Shift+Enter adds a line.";
const COMPOSER_H: f32 = 112.0;

/// What a click in an answer card asked for.
enum Act {
    Log,
    State,
    /// Put an earlier request back in the box.
    Edit(String),
    /// Send the last request once more.
    Again(String),
    /// Carry on the conversation of the saved run on screen.
    Continue,
}

/// The part of a long output shown first: whole lines when one ends in its second half, so that Markdown is not cut
/// in the middle of a word.
fn preview(text: &str) -> &str {
    let Some((end, _)) = text.char_indices().nth(SHOWN) else { return text };
    match text[..end].rfind('\n') {
        Some(line) if line > end / 2 => &text[..line],
        _ => &text[..end],
    }
}

/// The name of an output, with the run's time and tokens ("" to leave them out); its state key on hover.
fn answer_title(ui: &mut Ui, title: &str, a: &Answer, figures: &str, color: egui::Color32) {
    let extra = if figures.is_empty() { String::new() } else { format!(" · {figures}") };
    let named = ui.add(egui::Label::new(RichText::new(format!("{title}{extra}")).size(META).color(color)).truncate());
    if !a.key.is_empty() {
        named.on_hover_text(format!("From the state key {}", a.key));
    }
}

/// An output as Markdown; a very long one up to a point, with *Show all* under it.
fn answer_body(ui: &mut Ui, a: &Answer) {
    let short = preview(&a.text);
    let open_id = ui.scope_id().with("whole");
    let open = ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
    crate::markdown::show(ui, if open { &a.text } else { short });
    if short.len() < a.text.len() {
        let more = a.text[short.len()..].chars().count();
        let (label, tip) = if open { ("Show less".to_string(), "Show only the start of this output") } else { (format!("Show all ({more} more characters)"), "Show the whole output here") };
        if kit::small_button(ui, &label, tip) {
            ui.data_mut(|d| d.insert_temp(open_id, !open));
        }
    }
}

fn copy_answer(ui: &mut Ui, a: &Answer) {
    if kit::small_button(ui, "Copy", "Copy the whole text of this output") {
        ui.ctx().copy_text(a.text.clone());
    }
}

/// A card with one final output under `title`, for views other than the chat.
pub fn answer_card(ui: &mut Ui, id: (&str, usize, usize), title: &str, a: &Answer) {
    egui::Frame::new().fill(pal().panel).stroke(Stroke::new(1.0, pal().primary)).corner_radius(cr(8.0)).inner_margin(egui::Margin::same(9)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.push_id(id, |ui| {
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    copy_answer(ui, a);
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| answer_title(ui, title, a, "", pal().primary));
                });
            });
            answer_body(ui, a);
        });
    });
}

/// What *Clear* takes away.
pub struct Cleared {
    chat: Vec<ChatTurn>,
    sent_memory: Option<(String, Vec<(String, String)>)>,
    memory_used: usize,
    turn_hidden: bool,
    typed: Vec<String>,
}

/// Where `focus_box` leaves its wish until the box is drawn.
fn focus_wish() -> Id {
    Id::unique("run_chat_box_focus")
}

/// Give the request box the keyboard when it is next drawn. Asking memory for it at once does not work from a button:
/// the box, drawn later in the same frame, sees a click elsewhere and lets the focus go again.
pub(crate) fn focus_box(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(focus_wish(), true));
}

/// Put the cursor of the request box after `text`, as a shell does with a recalled line.
fn cursor_to_end(ctx: &egui::Context, text: &str) {
    let id = Id::unique("run_chat_box");
    let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    state.cursor.set_char_range(Some(CCursorRange::one(CCursor::end_of_str(text))));
    state.store(ctx, id);
}

/// A sentence inside the chat settings menu. The menu justifies its rows, which would pull the letters apart.
fn menu_hint(ui: &mut Ui, text: &str) {
    ui.with_layout(Layout::top_down(Align::Min), |ui| kit::hint(ui, text));
}

/// A heading inside the chat settings menu.
fn menu_heading(ui: &mut Ui, text: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(text).size(META).color(pal().muted));
}

/// What the chat sends, remembers and shows, as the settings menu has changed it.
#[derive(Default)]
struct Picks {
    input: Option<String>,
    memory: Option<String>,
    output: Option<String>,
}

/// Why a run failed: its first line, the rest on request, and all of it to copy.
fn failure(ui: &mut Ui, id: usize, error: &str) {
    let first = error.lines().next().unwrap_or_default();
    ui.add(egui::Label::new(RichText::new(format!("Failed: {first}")).size(TEXT).color(pal().danger)).wrap());
    let open_id = ui.scope_id().with(("error", id));
    let open = ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
    if open {
        ui.add(egui::Label::new(RichText::new(preview(error)).monospace().size(12.0).color(pal().ink)).wrap());
    }
    ui.horizontal_wrapped(|ui| {
        if error.trim_end().contains('\n') && kit::small_button(ui, if open { "Hide details" } else { "Show details" }, "The whole error message") {
            ui.data_mut(|d| d.insert_temp(open_id, !open));
        }
        if kit::small_button(ui, "Copy error", "Copy the whole error message") {
            ui.ctx().copy_text(error.to_string());
        }
    });
}

/// A line about the conversation: what a run is doing, how it ended, what was sent with it.
fn status(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(META).color(pal().muted)).wrap());
}

/// The reply of a node while it is still being written, drawn as the answer it will become.
fn live_answer(ui: &mut Ui, id: (&str, usize, usize), node: &str, text: &str) {
    ui.add_space(4.0);
    ui.add(egui::Label::new(RichText::new(format!("Answering · {node}")).size(META).color(pal().muted)).truncate());
    ui.push_id(id, |ui| crate::markdown::show(ui, text));
}

/// A bubble: what you sent (filled, against the right edge) or a question of the run (outlined, on the left).
fn bubble(ui: &mut Ui, text: &str, mine: bool) {
    if text.trim().is_empty() {
        return; // a run started without a request has nothing to show
    }
    let pad = egui::Margin::symmetric(11, 7);
    let frame = egui::Frame::new().corner_radius(cr(12.0)).inner_margin(pad);
    let label = egui::Label::new(RichText::new(text).size(TEXT).color(pal().ink)).wrap();
    if !mine {
        frame.fill(pal().panel).stroke(Stroke::new(1.0, pal().border)).show(ui, |ui| ui.add(label));
        return;
    }
    // Measured first, so that the bubble is as wide as its text and its lines still start at one left edge.
    let (width, sides) = (ui.available_width(), pad.sum().x);
    let font = egui::FontId::proportional(TEXT);
    let text_w = ui.painter().layout(text.to_string(), font, pal().ink, width * MINE_SHARE - sides).size().x.ceil();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.add_space((width - text_w - sides).max(0.0));
        frame.fill(pal().primary_soft).show(ui, |ui| {
            ui.vertical(|ui| {
                ui.set_width(text_w);
                ui.add(label);
            });
        });
    });
}

/// A folding header painted over its whole width. Returns true when clicked.
fn head(ui: &mut Ui, rect: Rect, id: &str, title: &str, note: &str, open: bool) -> bool {
    let resp = ui.interact(rect, ui.scope_id().with(id), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    crate::app::describe(&resp, egui::Role::Button, title, Some(open));
    let p = ui.painter_at(rect);
    p.rect_filled(rect, cr(6.0), pal().panel);
    p.rect_stroke(rect, cr(6.0), Stroke::new(1.0, pal().border), egui::StrokeKind::Inside);
    crate::runlog::chevron(&p, pos2(rect.left() + 12.0, rect.center().y), open, pal().muted);
    let t = text(&p, pos2(rect.left() + 24.0, rect.center().y), Align2::LEFT_CENTER, title, 11.5, W::Bold, false, pal().ink);
    let room = rect.right() - t.right() - 16.0;
    if !note.is_empty() && room >= 40.0 {
        let note = crate::runlog::fit(&p, note, 11.0, false, room);
        text(&p, pos2(t.right() + 8.0, rect.center().y), Align2::LEFT_CENTER, &note, 11.0, W::Regular, false, pal().muted);
    }
    resp.clicked()
}

fn scrolled(ui: &mut Ui, rect: Rect, id: &str, stick: bool, add: impl FnOnce(&mut Ui)) -> f32 {
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Min)));
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    // The scroll bar floats over the content while the pointer is near it: it gets a gutter of its own at the right
    // edge, or it would cover what is aligned there.
    let gutter = child.spacing().scroll.bar_width + 2.0;
    let area = ScrollArea::vertical().id_salt(id).max_height(rect.height()).auto_shrink([false, true]).stick_to_bottom(stick);
    let out = area.show(&mut child, |ui| {
        ui.set_width(rect.width() - gutter);
        add(ui);
    });
    out.content_size.y.min(rect.height())
}

impl App {
    /// While the input follows the state schema, keep it that way, with the last request of the chat laid over it.
    pub(crate) fn refresh_input(&mut self) {
        if !self.run.input_auto {
            return;
        }
        self.run.input = self.graph.default_input_json();
        if let Some((key, text)) = &self.run.sent {
            if runreport::input_keys(&self.graph).contains(key) {
                if let Ok(with) = runreport::with_request(&self.run.input, key, text) {
                    self.run.input = with;
                }
            }
        }
        if let Some((key, past)) = &self.run.sent_memory {
            if runreport::memory_key(&self.graph).as_ref() == Some(key) {
                let there = runreport::input_key(&self.graph).as_ref() == Some(key);
                if let Ok(with) = runreport::with_history(&self.run.input, key, past, there) {
                    self.run.input = with;
                }
            }
        }
    }

    /// The final output of the run on screen (worked out once per output key).
    pub(crate) fn answers(&mut self) -> Vec<Answer> {
        if self.run.status != RunStatus::Finished {
            return vec![];
        }
        let key = self.graph.settings.chat_output.clone();
        if let Some((k, a)) = &self.run.answer_cache {
            if *k == key {
                return a.clone();
            }
        }
        let answers = runreport::final_output(&self.run, &self.graph);
        self.run.answer_cache = Some((key, answers.clone()));
        answers
    }

    /// Keep the run on screen in the transcript, before another one takes its place.
    pub(crate) fn archive_turn(&mut self) {
        if self.run.viewing.is_some() {
            return; // a saved run is not part of this session
        }
        let answers = self.answers();
        if let Some(t) = self.run.chat_turn(&self.graph, &answers) {
            self.run.chat.push(t);
            let over = self.run.chat.len().saturating_sub(KEEP_TURNS);
            self.run.chat.drain(..over);
        }
    }

    /// The exchanges a new message is sent with: the transcript and the run on screen, unless that is a saved one.
    fn remembered(&mut self) -> Vec<(String, String)> {
        let answers = self.answers();
        let live = self.run.chat_turn(&self.graph, &answers).filter(|_| self.run.viewing.is_none());
        runreport::exchanges(self.run.chat.iter().chain(live.iter()))
    }

    /// Empty the transcript and forget what was said; `undo_clear` brings it back until the next run.
    fn clear_chat(&mut self) {
        let run = &mut self.run;
        run.cleared = Some(Box::new(Cleared {
            chat: std::mem::take(&mut run.chat),
            sent_memory: run.sent_memory.take(),
            memory_used: std::mem::take(&mut run.memory_used),
            turn_hidden: run.turn_hidden,
            typed: std::mem::take(&mut run.typed),
        }));
        run.recall = None;
        if !run.active() {
            run.turn_hidden = true;
            self.refresh_input();
        }
    }

    fn undo_clear(&mut self) {
        let Some(was) = self.run.cleared.take() else { return };
        let was = *was;
        self.run.chat = was.chat;
        self.run.sent_memory = was.sent_memory;
        self.run.memory_used = was.memory_used;
        self.run.turn_hidden = was.turn_hidden;
        self.run.typed = was.typed;
        self.scroll_chat_again();
        if !self.run.active() {
            self.refresh_input();
        }
    }

    /// After turns were put back above the one on screen: the old scroll position would show the oldest of them, so the
    /// chat scrolls to the latest once more.
    fn scroll_chat_again(&mut self) {
        (self.run.chat_followed, self.run.answer_shown) = (false, false);
    }

    /// *Continue* on a saved run: it becomes the run on screen of this session, and the transcript is rebuilt from
    /// the earlier exchanges in its input, so that the next message is sent with all of them.
    pub fn continue_saved(&mut self, now: f64) {
        if self.run.viewing.is_none() || self.run.active() {
            return;
        }
        let memory = runreport::memory_key(&self.graph);
        let past = runreport::history_of(&self.run.run_input, memory.as_deref().unwrap_or("messages"));
        self.run.chat = past
            .into_iter()
            .enumerate()
            .map(|(i, (request, text))| {
                let end = TurnEnd::Finished(vec![Answer { key: String::new(), text }], String::new());
                ChatTurn { request, retried: None, nodes: vec![], asks: vec![], end, remembered: i, live: vec![] }
            })
            .collect();
        self.run.memory_used = self.run.chat.len();
        self.run.viewing = None;
        self.run.continued = true;
        self.run.retried_from = None; // its input has the request: show it, and remember it
        self.run.sent = None;
        self.run.sent_memory = None;
        self.run.turn_hidden = false;
        self.scroll_chat_again();
        if memory.is_none() {
            self.show_toast("The conversation is shown but not sent along. To send it, choose Send earlier answers with it in Chat settings.", now);
        }
    }

    /// Start a run with the typed request.
    pub fn chat_send(&mut self, now: f64) {
        let request = self.run.draft.trim().to_string();
        if request.is_empty() {
            return;
        }
        if self.run.active() {
            self.show_toast("A run is going: stop it or wait for it to finish, then send.", now);
            return;
        }
        let Some(key) = runreport::input_key(&self.graph) else {
            self.show_toast("This workflow has no text key to send the request to. Add one on the State & tools tab, or edit the state with { }.", now);
            return;
        };
        let memory = runreport::memory_key(&self.graph).map(|k| (k, self.remembered()));
        self.refresh_input();
        let with = runreport::with_request(&self.run.input, &key, &request).and_then(|w| match &memory {
            Some((k, past)) => runreport::with_history(&w, k, past, *k == key),
            None => Ok(w),
        });
        let with = match with {
            Ok(w) => w,
            Err(e) => {
                self.show_toast(format!("The input state isn't valid JSON: {e}"), now);
                return;
            }
        };
        let before = (std::mem::replace(&mut self.run.input, with), self.run.sent.replace((key, request.clone())), std::mem::replace(&mut self.run.sent_memory, memory));
        if self.start_run(now) {
            self.run.draft.clear();
            self.run.typed.retain(|t| *t != request);
            self.run.typed.push(request);
            self.run.typed.drain(..self.run.typed.len().saturating_sub(KEEP_TURNS));
            self.run.recall = None;
        } else if self.run.status != RunStatus::Failed {
            (self.run.input, self.run.sent, self.run.sent_memory) = before;
        }
    }

    pub(crate) fn chat_pane(&mut self, ui: &mut Ui, left: Rect, now: f64) {
        self.refresh_past();
        let mut y = left.top();
        let cap = (left.height() * 0.5).max(80.0);

        // ---- History and Run options share a row, one open at a time; Focus chat ends it --------------
        let row = Rect::from_min_max(pos2(left.left(), y), pos2(left.right(), y + HEAD_H));
        let mut end = ui.new_child(UiBuilder::new().max_rect(row).layout(Layout::right_to_left(Align::Center)));
        if kit::toggle_chip(&mut end, "Focus chat", self.run.chat_focus) {
            self.run.chat_focus = !self.run.chat_focus;
        }
        let room = end.min_rect().left() - 6.0 - left.left();
        let history = Rect::from_min_size(row.min, egui::vec2(((room - 6.0) * 0.4).clamp(108.0, 180.0), HEAD_H));
        let options = Rect::from_min_max(pos2(history.right() + 6.0, y), pos2(left.left() + room, y + HEAD_H));
        let title = format!("History ({})", self.run.past.len());
        if head(ui, history, "history_head", &title, "", self.run.history_open) {
            self.run.history_open = !self.run.history_open;
            self.run.options_open &= !self.run.history_open;
        }
        let n_env = self.effective_env().len();
        let note = format!("{} · {n_env} variable{}", if self.run.mock { "Mock" } else { "Live" }, if n_env == 1 { "" } else { "s" });
        if head(ui, options, "options_head", "Run options", &note, self.run.options_open) {
            self.run.options_open = !self.run.options_open;
            self.run.history_open &= !self.run.options_open;
        }
        y += HEAD_H + 6.0;
        if self.run.history_open {
            let body = Rect::from_min_max(pos2(left.left(), y), pos2(left.right(), y + cap));
            let h = scrolled(ui, body, "run_history", false, |ui| self.history_list(ui, now));
            y += h + 8.0;
        }
        if self.run.options_open {
            let body = Rect::from_min_max(pos2(left.left(), y), pos2(left.right(), y + cap));
            let h = scrolled(ui, body, "run_options", false, |ui| self.run_options(ui));
            y += h + 8.0;
        } else if !self.run.mock {
            let missing = self.graph.missing_env(&self.profile_vars());
            if !missing.is_empty() {
                let p = ui.painter_at(left);
                let line = crate::runlog::fit(&p, &format!("Not set: {}", missing.join(", ")), 11.5, false, left.width());
                text(&p, pos2(left.left() + 4.0, y + 6.0), Align2::LEFT_CENTER, &line, 11.5, W::Medium, false, pal().danger);
                y += 18.0;
            }
        }

        // ---- transcript and composer --------------------------------------------------------------
        let room = (left.bottom() - y).max(0.0);
        let composer_h = if self.run.input_open { (room * 0.7).min(300.0) } else { COMPOSER_H.min(room) };
        let composer = Rect::from_min_max(pos2(left.left(), left.bottom() - composer_h), left.max);
        let talk = Rect::from_min_max(pos2(left.left(), y), pos2(left.right(), composer.top() - 6.0));
        if talk.height() > 20.0 {
            self.transcript(ui, talk);
        }
        self.composer(ui, composer, now);
    }

    fn transcript(&mut self, ui: &mut Ui, area: Rect) {
        let answers = self.answers();
        let live = self.run.chat_turn(&self.graph, &answers);
        // A saved run on screen is shown alone.
        let past: &[ChatTurn] = if self.run.viewing.is_some() { &[] } else { &self.run.chat };
        let mut act = None;
        let mut clear = false;
        let saved_run = self.run.viewing.is_some();
        // The last request as typed, while it is the one the run on screen shows (scrubbed). A run started from an
        // edited state shows another text, and that is the one to reuse.
        let shown = live.as_ref().map(|t| t.request.as_str());
        let sent = self.run.sent.as_ref().filter(|(_, text)| !saved_run && shown == Some(self.run.scrub.clean(text).as_str())).map(|(_, text)| text.clone());
        // Clear stays put above the transcript: it also ends what the chat remembers. Until the next run it can be undone.
        let mut body = area;
        let mut undo = false;
        let clearable = self.run.viewing.is_none() && (!past.is_empty() || live.is_some());
        let undoable = self.run.viewing.is_none() && self.run.cleared.is_some();
        if clearable || undoable {
            let row = Rect::from_min_max(area.min, pos2(area.right(), area.top() + 24.0));
            let mut top = ui.new_child(UiBuilder::new().max_rect(row).layout(Layout::right_to_left(Align::Center)));
            if undoable {
                undo = kit::small_button(&mut top, "Undo clear", "Bring back the transcript and what the chat remembered");
            } else {
                clear = kit::small_button(&mut top, "Clear", "Empty this transcript; the next message starts afresh. Saved runs stay in History.");
            }
            body.min.y = row.bottom() + 2.0;
        }
        // A new run is scrolled to once and followed while it writes; a finished answer is shown from its start.
        let answered = matches!(&live, Some(t) if matches!(&t.end, TurnEnd::Finished(a, _) if !a.is_empty()));
        let to_answer = answered && !self.run.answer_shown;
        let to_end = !answered && live.is_some() && !self.run.chat_followed;
        scrolled(ui, body, "run_chat", !answered, |ui| {
            if past.is_empty() && live.is_none() {
                status(ui, "Type what the workflow should do. The answer appears here; the log on the right shows how it got there.");
                return;
            }
            let turns: Vec<(&ChatTurn, bool)> = past.iter().map(|t| (t, false)).chain(live.iter().map(|t| (t, true))).collect();
            for (i, (t, current)) in turns.iter().enumerate() {
                if i > 0 {
                    // between two runs: what the later one was sent with
                    let sent_with = match t.remembered {
                        0 => "New run, no memory of the earlier one".to_string(),
                        1 => "New run, sent with 1 earlier answer".to_string(),
                        n => format!("New run, sent with {n} earlier answers"),
                    };
                    ui.add_space(8.0);
                    ui.vertical_centered(|ui| status(ui, &sent_with));
                    ui.add_space(4.0);
                }
                ui.push_id(("turn", i), |ui| {
                    let top = ui.cursor().top();
                    // the last answer's *Copy* shares the row of the run's buttons
                    let mut last_answer = None;
                    // A run that was started with a bare state has no request to reuse.
                    let request = Some(t.request.as_str()).filter(|r| !r.trim().is_empty() && !r.starts_with('{'));
                    let ended = matches!(t.end, TurnEnd::Finished(..) | TurnEnd::Failed(_) | TurnEnd::Stopped);
                    // what was typed, where it is still known: the transcript only has the scrubbed text
                    let typed = request.map(|r| sent.as_deref().filter(|_| *current).unwrap_or(r));
                    match &t.retried {
                        Some(node) => status(ui, &format!("Retried from {node}")),
                        None => bubble(ui, &t.request, true),
                    }
                    if let Some(typed) = typed.filter(|_| !*current || ended) {
                        ui.horizontal(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if kit::small_button(ui, "Edit request", "Put this request back in the box") {
                                    act = Some(Act::Edit(typed.to_string()));
                                }
                            });
                        });
                    }
                    if !t.nodes.is_empty() {
                        let skip = t.nodes.len().saturating_sub(12);
                        let trail = format!("{}{}", if skip > 0 { "… · " } else { "" }, t.nodes[skip..].join(" · "));
                        ui.add(egui::Label::new(RichText::new(trail).size(META).color(pal().muted)).wrap());
                    }
                    for (question, reply) in &t.asks {
                        bubble(ui, question, false);
                        if let Some(r) = reply {
                            bubble(ui, r, true);
                        }
                    }
                    match &t.end {
                        TurnEnd::Running(what) => {
                            status(ui, what);
                            for (n, (node, text)) in t.live.iter().enumerate() {
                                live_answer(ui, ("live", i, n), node, text);
                            }
                        }
                        TurnEnd::Waiting => status(ui, "Waiting for your answer"),
                        TurnEnd::Paused => status(ui, "Paused"),
                        TurnEnd::Stopped => status(ui, "Stopped"),
                        TurnEnd::Failed(e) => failure(ui, i, e),
                        TurnEnd::Finished(answers, figures) => {
                            if answers.is_empty() {
                                status(ui, &format!("Finished · {figures}. No text output; see the full state."));
                            }
                            for (n, a) in answers.iter().enumerate() {
                                if n == 0 && *current && to_answer {
                                    // with little above it, the run is shown from its top, your message included
                                    let start = ui.cursor().top();
                                    let from = if start - top <= body.height() / 3.0 { top } else { start };
                                    let at = Rect::from_min_size(pos2(ui.cursor().left(), from), egui::Vec2::ZERO);
                                    ui.scroll_to_rect_animation(at, Some(Align::TOP), ScrollAnimation::none());
                                }
                                let title = if answers.len() == 1 { "Answer".to_string() } else { format!("Answer · {}", a.key) };
                                // plain text across the width: only what you sent is in a box
                                ui.add_space(4.0);
                                ui.push_id(("chat", i, n), |ui| {
                                    answer_title(ui, &title, a, if n == 0 { figures } else { "" }, pal().muted);
                                    answer_body(ui, a);
                                    if n + 1 < answers.len() {
                                        copy_answer(ui, a);
                                    }
                                });
                                last_answer = Some(a);
                            }
                        }
                    }
                    let buttons = *current && ended;
                    if buttons || last_answer.is_some() {
                        ui.horizontal_wrapped(|ui| {
                            if let Some(a) = last_answer {
                                copy_answer(ui, a);
                            }
                            if !buttons {
                                return;
                            }
                            if kit::small_button(ui, "Show log", "Open the log of this run") {
                                act = Some(Act::Log);
                            }
                            if matches!(t.end, TurnEnd::Finished(..)) && kit::small_button(ui, "Full state", "Every node's result and the whole final state") {
                                act = Some(Act::State);
                            }
                            if saved_run && kit::small_button(ui, "Continue", "Carry on this conversation: the next message is sent with it") {
                                act = Some(Act::Continue);
                            }
                            let Some(typed) = typed else { return };
                            if !saved_run && kit::small_button(ui, "Send again", "Start a new run with the same request") {
                                act = Some(Act::Again(typed.to_string()));
                            }
                        });
                    }
                });
            }
            if to_end {
                ui.scroll_to_cursor_animation(Some(Align::BOTTOM), ScrollAnimation::none());
            }
        });
        if live.is_some() {
            self.run.chat_followed = true;
            self.run.answer_shown |= answered;
        }
        match act {
            Some(a @ (Act::Log | Act::State)) => {
                self.run.view = if matches!(a, Act::Log) { RunView::Log } else { RunView::Result };
                self.run.chat_focus = false; // what was asked for is beside the chat
            }
            Some(Act::Edit(request)) => {
                cursor_to_end(ui.ctx(), &request);
                self.run.draft = request;
                self.run.recall = None;
                self.run.input_open = false;
                focus_box(ui.ctx());
            }
            Some(Act::Again(request)) => {
                // what is half typed in the box stays there
                let half_typed = std::mem::replace(&mut self.run.draft, request);
                let now = ui.input(|i| i.time);
                self.chat_send(now);
                if !half_typed.is_empty() {
                    self.run.draft = half_typed;
                }
            }
            Some(Act::Continue) => {
                let now = ui.input(|i| i.time);
                self.continue_saved(now);
                focus_box(ui.ctx());
            }
            None => {}
        }
        if clear {
            self.clear_chat();
        }
        if undo {
            self.undo_clear();
        }
    }

    /// Up in an empty box brings back earlier requests, Down the later ones. Text that was typed or changed is left
    /// alone, so the arrows move the cursor in it as usual.
    fn recall_keys(&mut self, ui: &Ui) {
        let run = &mut self.run;
        let shown = run.recall.filter(|i| run.typed.get(*i) == Some(&run.draft));
        if shown.is_none() && !run.draft.is_empty() {
            return;
        }
        let pressed = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        let next = if pressed(Key::ArrowUp) {
            shown.map_or(run.typed.len().checked_sub(1), |i| Some(i.saturating_sub(1)))
        } else if shown.is_some() && pressed(Key::ArrowDown) {
            shown.map(|i| i + 1).filter(|i| *i < run.typed.len())
        } else {
            return;
        };
        run.draft = next.map(|i| run.typed[i].clone()).unwrap_or_default();
        run.recall = next;
        cursor_to_end(ui.ctx(), &run.draft);
    }

    /// *Chat settings*: which state key the message goes into, what is kept of earlier ones, and what is shown.
    fn chat_settings(&self, ui: &mut Ui, picks: &mut Picks) {
        let keys: Vec<String> = self.graph.all_state_fields().into_iter().map(|f| f.0).collect();
        let inputs = runreport::input_keys(&self.graph);
        let current = runreport::input_key(&self.graph);
        let memory = runreport::memory_key(&self.graph);
        let shown = &self.graph.settings.chat_output;
        // without a key a message has nowhere to go: the button says so
        let label = if current.is_some() { RichText::new("Chat settings").color(pal().muted) } else { RichText::new("Set up chat").color(pal().danger) };
        // shaped like the State button beside it
        let button = egui::Button::new(label.size(11.5)).fill(pal().panel).stroke(Stroke::new(1.0, pal().border)).corner_radius(cr(11.0)).min_size(egui::vec2(0.0, crate::theme::CONTROL_H));
        // the menu opens above the box, so it may take most of the window's height before it has to scroll
        let room = (ui.ctx().content_rect().height() - 140.0).max(200.0);
        MenuButton::from_button(button).config(MenuConfig::new().close_behavior(PopupCloseBehavior::CloseOnClickOutside)).ui(ui, |ui| {
            ui.set_width(250.0);
            ScrollArea::vertical().max_height(room).min_scrolled_height(room).show(ui, |ui| {
                menu_heading(ui, "My message goes into");
                if inputs.is_empty() {
                    menu_hint(ui, "No key can take a message yet. Add a text key on the State & tools tab.");
                }
                for k in &inputs {
                    if ui.selectable_label(Some(k) == current.as_ref(), k).clicked() {
                        picks.input = Some(k.clone());
                    }
                }
                menu_heading(ui, "Send earlier answers with it");
                if ui.selectable_label(memory.is_none(), "No, each message starts fresh").clicked() {
                    picks.memory = Some(runreport::MEMORY_OFF.to_string());
                }
                for k in inputs.iter().filter(|k| *k == "messages" || Some(*k) != current.as_ref()) {
                    let choice = if k == "messages" { "Yes, as a conversation (messages)".to_string() } else { format!("Yes, as text in {k}") };
                    if ui.selectable_label(Some(k) == memory.as_ref(), choice).clicked() {
                        picks.memory = Some(k.clone());
                    }
                }
                menu_hint(ui, "Agents that keep a conversation read messages. A text key is read only by a prompt that names it, such as {state.history}.");
                menu_heading(ui, "Show as the answer");
                if ui.selectable_label(shown.is_empty(), "Automatic: the last text written").clicked() {
                    picks.output = Some(String::new());
                }
                for k in &keys {
                    if ui.selectable_label(k == shown, k).clicked() {
                        picks.output = Some(k.clone());
                    }
                }
            });
        });
    }

    /// The request box, or the whole state as JSON. While a human-input node waits, what is typed answers it.
    fn composer(&mut self, ui: &mut Ui, r: Rect, now: f64) {
        let p = ui.painter_at(r);
        p.rect_filled(r, cr(8.0), pal().panel);
        p.rect_stroke(r, cr(8.0), Stroke::new(1.0, pal().field_border), egui::StrokeKind::Inside);
        let inner = r.shrink(8.0);
        let bar = Rect::from_min_max(pos2(inner.left(), inner.bottom() - kit::BUTTON_H - 2.0), inner.max);
        let body = Rect::from_min_max(inner.min, pos2(inner.right(), bar.top() - 6.0));

        let paused = self.run.status == RunStatus::Waiting && (self.run.paused || self.run.prompt.starts_with("Paused before"));
        let asked = self.run.status == RunStatus::Waiting && !paused;
        let active = self.run.active();
        let mut send = false;
        let wanted = ui.data_mut(|d| d.remove_temp::<bool>(focus_wish())).is_some();

        if self.run.input_open && !asked {
            let mut reset = false;
            scrolled(ui, body, "run_state", false, |ui| {
                kit::label(ui, "Input state (JSON)");
                kit::hint(ui, "The graph starts with this state. Keys come from the State & tools tab.");
                let mut text = self.run.input.clone();
                if kit::bare_area(ui, "State the run starts with, as JSON", &mut text, 8, true) {
                    self.run.input = text;
                    self.run.input_auto = false;
                }
                ui.horizontal(|ui| {
                    reset = !self.run.input_auto && kit::small_button(ui, "Reset to defaults", "Rebuild the input from the state schema");
                    if json::parse(&self.run.input).is_err() {
                        ui.label(RichText::new("not valid JSON").size(11.0).color(pal().danger));
                    }
                });
            });
            if reset {
                self.run.input_auto = true;
                self.run.sent = None;
                self.run.sent_memory = None;
            }
        } else {
            let hint = if asked {
                if self.run.calls.is_empty() { "Type your reply…" } else { "Reason if you reject (or type a reply)…" }
            } else if paused {
                "Paused: use Step or Continue under the log"
            } else {
                BOX_HINT
            };
            let id = Id::unique("run_chat_box");
            let enter = ui.memory(|m| m.has_focus(id)) && ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.shift);
            if !asked && ui.memory(|m| m.has_focus(id)) {
                self.recall_keys(ui);
            }
            let calls = &mut self.run.calls;
            let text = if asked { &mut self.run.reply } else { &mut self.run.draft };
            scrolled(ui, body, "run_box", false, |ui| {
                // several calls are answered one by one; a single one has its two buttons in the bar below
                if asked && calls.len() > 1 {
                    for (i, c) in calls.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            if kit::toggle_chip(ui, "Approve", c.approve == Some(true)) {
                                c.approve = Some(true);
                            }
                            if kit::toggle_chip(ui, "Reject", c.approve == Some(false)) {
                                c.approve = Some(false);
                            }
                            ui.add(egui::Label::new(RichText::new(format!("{}. {} {}", i + 1, c.name, c.args)).size(META).color(pal().muted)).truncate()).on_hover_text(&c.args);
                        });
                    }
                }
                let edit = egui::TextEdit::multiline(text)
                    .id(id)
                    .hint_text(hint)
                    .frame(egui::Frame::NONE)
                    .font(egui::FontId::proportional(TEXT))
                    .text_color(pal().ink)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY)
                    .return_key(KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter));
                let edit = ui.add_enabled(!paused, edit);
                if wanted {
                    edit.request_focus();
                }
            });
            send = enter && !paused;
        }

        let mut child = ui.new_child(UiBuilder::new().max_rect(bar).layout(Layout::left_to_right(Align::Center)));
        child.set_clip_rect(bar.intersect(ui.clip_rect()));
        let mut picks = Picks::default();
        let mut stop = false;
        child.spacing_mut().item_spacing.x = 6.0;
        if !asked && !self.run.input_open {
            self.chat_settings(&mut child, &mut picks);
        }
        if !asked && kit::toggle_chip(&mut child, if self.run.input_open { "Back to chat" } else { "{ } State" }, self.run.input_open) {
            self.run.input_open = !self.run.input_open;
        }
        let mut decided = false;
        child.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if asked {
                send |= kit::button(ui, "Send reply", self.run.calls.is_empty(), false);
                stop = kit::small_button(ui, "Stop", "End this run");
                if self.run.calls.len() == 1 {
                    let reject = kit::button(ui, "Reject", false, true);
                    let approve = kit::button(ui, "Approve", true, false);
                    if approve || reject {
                        self.run.calls[0].approve = Some(approve);
                        decided = true;
                    }
                } else if self.run.calls.len() > 1 {
                    let ready = self.run.calls.iter().all(|c| c.approve.is_some());
                    ui.add_enabled_ui(ready, |ui| decided = kit::button(ui, "Send choices", ready, false));
                }
            } else if active {
                stop = kit::button(ui, "Stop", false, true);
            } else if !self.run.input_open {
                let ready = !self.run.draft.trim().is_empty();
                ui.add_enabled_ui(ready, |ui| send |= kit::button(ui, "Send", ready, false));
                // what pressing it costs, where there is room to say so
                let (says, tip) = if self.run.mock { ("Mock model", "No model is called. Change this under Run options.") } else { ("Real models", "Sending calls the real models, which can cost money. Change this under Run options.") };
                if ui.available_width() >= 80.0 {
                    ui.add(egui::Label::new(RichText::new(says).size(META).color(pal().muted)).truncate()).on_hover_text(tip);
                }
            }
        });
        let settings = &mut self.graph.settings;
        let mut changed = false;
        for (saved, picked) in [(&mut settings.chat_input, picks.input), (&mut settings.chat_memory, picks.memory), (&mut settings.chat_output, picks.output)] {
            if let Some(key) = picked.filter(|k| k != saved) {
                *saved = key;
                changed = true;
            }
        }
        if changed {
            self.mark_dirty(now);
        }
        if stop {
            self.stop_run(now);
        } else if decided {
            self.answer_calls(now);
        } else if send {
            if asked {
                self.answer_run(now);
            } else {
                self.chat_send(now);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_output_is_first_shown_up_to_a_whole_line() {
        assert_eq!(preview("short"), "short");
        let lines = "é line\n".repeat(2000);
        let short = preview(&lines);
        assert!(short.len() < lines.len() && short.ends_with("é line") && short.chars().count() <= SHOWN);
        // one line longer than the limit is cut inside, at a character boundary
        assert_eq!(preview(&"é".repeat(SHOWN + 10)).chars().count(), SHOWN);
    }
}
