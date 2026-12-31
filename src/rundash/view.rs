//! Drawing of the Run viewer page from a `RunReport`. Everything is positioned from fixed section heights (so the
//! scroll area knows its length) and coloured from a `Palette`.

use egui::{pos2, vec2, Align2, Color32, Painter, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder};

use super::palette::Palette;
use super::report::{dur, label, offset, pct, PassResult, RunReport, Status};
use crate::app::describe;
use crate::history;
use crate::icons::{self, Icon};
use crate::runlog::tokens as tok;
use crate::theme::{cr, measure, text, text_tracked, W};

const MAX_W: f32 = 1240.0;
const PAD: f32 = 28.0;
const GAP: f32 = 16.0;
const TOP: f32 = 22.0;
const HEAD_H: f32 = 130.0;
const ROW1_H: f32 = 260.0;
const KPI_H: f32 = 96.0;
const FLOW_HEAD: f32 = 84.0;
const FLOW_LANE: f32 = 50.0;
const TL_HEAD: f32 = 84.0;
const TL_COLS: f32 = 38.0;
const TL_ROW: f32 = 46.0;
const TL_TOTAL: f32 = 52.0;
const ACT_HEAD: f32 = 84.0;
const ACT_ROW: f32 = 44.0;
const ACT_MAX: usize = 8;
const FOOT_H: f32 = 46.0;

/// What the user picked in the two table filters.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Filters {
    pub agent: Option<String>,
    pub result: Option<PassResult>,
}

/// Something the page asks the app to do.
#[derive(Debug, PartialEq)]
pub enum Action {
    /// Show the run in the Run tab.
    Replay,
    /// Open this web address.
    Open(String),
    /// Show the Activity view, at this pass when given.
    Activity(Option<usize>),
    /// Back from the Activity view.
    Overview,
    /// Run again from before the node of this log group.
    Retry(usize),
    /// Go to the Run tab (to answer a question).
    RunTab,
    /// Save the run's steps as a file.
    Export,
}

/// `21 Dec, 12:46`
pub fn short_date(unix: u64) -> String {
    const M: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let (_, m, d, hh, mm, _) = history::civil(unix);
    format!("{d} {}, {hh:02}:{mm:02}", M[(m as usize).clamp(1, 12) - 1])
}

fn clock(unix: u64) -> String {
    let (_, _, _, h, m, s) = history::civil(unix);
    format!("{h:02}:{m:02}:{s:02}")
}

fn visible_passes<'a>(rep: &'a RunReport, f: &Filters) -> Vec<&'a super::report::Pass> {
    rep.passes.iter().filter(|p| f.agent.as_ref().is_none_or(|a| &p.agent == a) && f.result.is_none_or(|r| p.result == r)).collect()
}

/// Total height of the page for this report.
pub fn page_height(rep: &RunReport, f: &Filters) -> f32 {
    let rows = visible_passes(rep, f).len().max(1) as f32;
    let act = rep.activity.len().clamp(1, ACT_MAX) as f32;
    TOP + HEAD_H + ROW1_H + GAP + KPI_H + GAP + flow_height(rep) + GAP + (TL_HEAD + TL_COLS + TL_ROW * rows + TL_TOTAL) + GAP + (ACT_HEAD + ACT_ROW * act + 8.0) + GAP + FOOT_H + 24.0
}

/// The run flow and context size cards grow with the flow's lanes (one per agent); a run with fewer than three keeps
/// room for three, so the chart beside it stays readable.
fn flow_height(rep: &RunReport) -> f32 {
    FLOW_HEAD + FLOW_LANE * rep.agents().len().max(3) as f32 + 24.0
}

// ---- small drawing helpers --------------------------------------------------------------------

fn card(p: &Painter, pal: &Palette, r: Rect) {
    p.rect_filled(r, cr(14.0), pal.card);
    p.rect_stroke(r, cr(14.0), Stroke::new(1.0, pal.border), StrokeKind::Inside);
}

/// `s` cut with an ellipsis to fit `max` pixels.
fn fit(p: &Painter, s: &str, size: f32, max: f32) -> String {
    if measure(p, s, size, false) <= max {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let t: String = chars[..mid].iter().collect::<String>() + "…";
        if measure(p, &t, size, false) <= max {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    chars[..lo].iter().collect::<String>() + "…"
}

/// `s` over at most `rows` lines of `max` pixels, broken at spaces; what does not fit ends the last line with "…".
fn wrap(p: &Painter, s: &str, size: f32, max: f32, rows: usize) -> Vec<String> {
    let mut lines: Vec<String> = vec![];
    let mut words = s.split_whitespace().peekable();
    while lines.len() + 1 < rows {
        let Some(first) = words.next() else { break };
        let mut line = first.to_string();
        while let Some(next) = words.peek() {
            let longer = format!("{line} {next}");
            if measure(p, &longer, size, false) > max {
                break;
            }
            line = longer;
            words.next();
        }
        lines.push(fit(p, &line, size, max));
    }
    let rest = words.collect::<Vec<_>>().join(" ");
    if !rest.is_empty() {
        lines.push(fit(p, &rest, size, max));
    }
    lines
}

/// A rounded label with text; returns its rect. `right` is its right edge.
#[allow(clippy::too_many_arguments)]
fn chip(p: &Painter, right: f32, cy: f32, s: &str, size: f32, fg: Color32, bg: Color32, line: Color32) -> Rect {
    let w = measure(p, s, size, false) + 26.0;
    let r = Rect::from_min_size(pos2(right - w, cy - 13.0), vec2(w, 26.0));
    p.rect_filled(r, cr(13.0), bg);
    p.rect_stroke(r, cr(13.0), Stroke::new(1.0, line), StrokeKind::Inside);
    text(p, r.center(), Align2::CENTER_CENTER, s, size, W::Medium, false, fg);
    r
}

fn status_colors(pal: &Palette, s: Status) -> (Color32, Color32, Color32) {
    match s {
        Status::Completed => (pal.ok, pal.ok_bg, pal.ok_border),
        Status::Failed => (pal.bad, pal.bad_bg, pal.bad_border),
        Status::Waiting | Status::Stopped => (pal.warn, pal.warn_bg, pal.warn_border),
        Status::Running => (pal.accent, pal.accent_soft, pal.accent_soft),
        Status::Unknown => (pal.muted, pal.card, pal.border),
    }
}

fn result_color(pal: &Palette, r: PassResult) -> Color32 {
    match r {
        PassResult::Done => pal.ok,
        PassResult::Failed => pal.bad,
        PassResult::Waiting | PassResult::Stopped => pal.warn,
        PassResult::Running => pal.accent,
    }
}

/// Dropdown styled for the page (the popup follows the palette as far as egui lets a child ui style it).
pub fn style_ui(ui: &mut Ui, pal: &Palette) {
    if pal.dark {
        let mut v = egui::Visuals::dark();
        v.panel_fill = pal.card;
        v.window_fill = pal.card;
        v.extreme_bg_color = pal.inset;
        v.widgets.inactive.bg_fill = pal.inset;
        v.widgets.inactive.weak_bg_fill = pal.inset;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, pal.field_border);
        v.widgets.hovered.weak_bg_fill = pal.accent_soft;
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, pal.accent);
        v.widgets.open.weak_bg_fill = pal.accent_soft;
        v.selection.bg_fill = pal.accent_soft;
        v.selection.stroke = Stroke::new(1.0, pal.accent);
        *ui.visuals_mut() = v;
    }
}

fn dropdown(ui: &mut Ui, pal: &Palette, id: &str, rect: Rect, current: &str, add: impl FnOnce(&mut Ui)) {
    let mut c = ui.new_child(UiBuilder::new().max_rect(rect));
    style_ui(&mut c, pal);
    egui::ComboBox::from_id_salt(id).selected_text(current).width(rect.width() - 24.0).show_ui(&mut c, add);
}

// ---- the page ---------------------------------------------------------------------------------

/// Draw the whole page into `ui` (a scroll area's content). Returns what the user asked for.
pub fn page(ui: &mut Ui, pal: &Palette, rep: &RunReport, f: &mut Filters) -> Option<Action> {
    let avail = ui.available_width();
    let (area, _) = ui.allocate_exact_size(vec2(avail, page_height(rep, f)), Sense::hover());
    let p = ui.painter().clone();
    let w = (avail - 2.0 * PAD).clamp(640.0, MAX_W);
    let x0 = (area.center().x - w / 2.0).max(area.left() + PAD.min(avail / 8.0));
    let col = |y: f32, h: f32| Rect::from_min_size(pos2(x0, area.top() + y), vec2(w, h));
    let mut action = None;

    let mut y = TOP;
    action = action.or(head(ui, &p, pal, col(y, HEAD_H), rep));
    y += HEAD_H;
    let r1 = col(y, ROW1_H);
    let third = (w - 2.0 * GAP) / 3.0;
    let cell = |i: f32| Rect::from_min_size(pos2(r1.left() + i * (third + GAP), r1.top()), vec2(third, ROW1_H));
    outcome(&p, pal, cell(0.0), rep);
    token_card(&p, pal, cell(1.0), rep);
    cache_card(&p, pal, cell(2.0), rep);
    y += ROW1_H + GAP;
    kpis(&p, pal, col(y, KPI_H), rep);
    y += KPI_H + GAP;
    let flow_h = flow_height(rep);
    // Two thirds and one third, on the columns of the cards above.
    let row = col(y, flow_h);
    let split = row.left() + 2.0 * third + GAP;
    flow(&p, pal, Rect::from_min_max(row.min, pos2(split, row.bottom())), rep);
    context_card(&p, pal, Rect::from_min_max(pos2(split + GAP, row.top()), row.max), rep);
    y += flow_h + GAP;
    let rows = visible_passes(rep, f).len().max(1) as f32;
    let tl_h = TL_HEAD + TL_COLS + TL_ROW * rows + TL_TOTAL;
    timeline(ui, &p, pal, col(y, tl_h), rep, f);
    y += tl_h + GAP;
    let act_h = ACT_HEAD + ACT_ROW * rep.activity.len().clamp(1, ACT_MAX) as f32 + 8.0;
    action = activity(ui, &p, pal, col(y, act_h), rep).or(action);
    y += act_h + GAP;
    footer(&p, pal, col(y, FOOT_H), rep);
    action
}

fn head(ui: &mut Ui, p: &Painter, pal: &Palette, r: Rect, rep: &RunReport) -> Option<Action> {
    let mut action = None;
    text_tracked(p, pos2(r.left(), r.top() + 12.0), "RUN OVERVIEW", 11.0, W::Semi, false, 1.0, pal.accent);
    // Chips at the right, right to left.
    let mut right = r.right();
    if let Some(url) = &rep.link {
        let name = if rep.source == "local" { "Open".to_string() } else { format!("Open in {}", label(&rep.source)) };
        let c = chip(p, right, r.top() + 12.0, &name, 12.0, pal.muted, pal.card, pal.border);
        let open = ui.interact(c, ui.scope_id().with("rd_open"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        describe(&open, egui::Role::Button, &name, None);
        if open.clicked() {
            action = Some(Action::Open(url.clone()));
        }
        right = c.left() - 8.0;
    }
    if rep.source == "local" {
        let c = chip(p, right, r.top() + 12.0, "Replay", 12.0, pal.muted, pal.card, pal.border);
        let replay = ui.interact(c, ui.scope_id().with("rd_replay"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        describe(&replay, egui::Role::Button, "Replay", None);
        if replay.on_hover_text("Open this run in the Run tab (log, timeline, results)").clicked() {
            action = Some(Action::Replay);
        }
    }
    let title = fit(p, if rep.title.is_empty() { "Run" } else { &rep.title }, 34.0, r.width());
    text(p, pos2(r.left(), r.top() + 62.0), Align2::LEFT_CENTER, &title, 34.0, W::Bold, false, pal.text);
    let sub = if rep.subtitle.is_empty() { rep.workflow.clone() } else { rep.subtitle.clone() };
    text(p, pos2(r.left(), r.top() + 104.0), Align2::LEFT_CENTER, &fit(p, &sub, 14.5, r.width()), 14.5, W::Regular, false, pal.muted);
    action
}

fn outcome(p: &Painter, pal: &Palette, r: Rect, rep: &RunReport) {
    let (fg, bg, line) = status_colors(pal, rep.status);
    p.rect_filled(r, cr(14.0), bg);
    p.rect_stroke(r, cr(14.0), Stroke::new(1.0, line), StrokeKind::Inside);
    text_tracked(p, pos2(r.left() + 24.0, r.top() + 30.0), "RUN OUTCOME", 10.5, W::Semi, false, 1.0, fg);
    // the leading spaces leave room for the tick
    let state = if rep.status == Status::Completed { format!("     {}", rep.status.name()) } else { rep.status.name().to_string() };
    let badge = chip(p, r.right() - 24.0, r.top() + 30.0, &state, 12.0, fg, bg, line);
    if rep.status == Status::Completed {
        icons::paint(p, Icon::Check, pos2(badge.left() + 16.0, badge.center().y), 12.0, fg);
    }
    let inner = r.width() - 48.0;
    let size = if measure(p, &rep.headline, 24.0, false) <= inner { 24.0 } else { 20.0 };
    text(p, pos2(r.left() + 24.0, r.top() + 82.0), Align2::LEFT_CENTER, &fit(p, &rep.headline, size, inner), size, W::Semi, false, pal.text);
    for (i, line) in wrap(p, &rep.detail, 14.0, inner, 3).iter().enumerate() {
        text(p, pos2(r.left() + 24.0, r.top() + 122.0 + i as f32 * 22.0), Align2::LEFT_CENTER, line, 14.0, W::Regular, false, pal.muted);
    }
    let note = Rect::from_min_max(pos2(r.left() + 24.0, r.bottom() - 62.0), pos2(r.right() - 24.0, r.bottom() - 22.0));
    p.rect_filled(note, cr(8.0), if pal.dark { Color32::from_black_alpha(60) } else { pal.card });
    let msg = rep.final_note.clone().unwrap_or_else(|| "No final report was available in this run.".to_string());
    text(p, pos2(note.left() + 14.0, note.center().y), Align2::LEFT_CENTER, &fit(p, &msg, 12.5, note.width() - 28.0), 12.5, W::Regular, false, if rep.final_note.is_some() { pal.text } else { pal.muted });
}

fn token_card(p: &Painter, pal: &Palette, r: Rect, rep: &RunReport) {
    card(p, pal, r);
    text_tracked(p, pos2(r.left() + 24.0, r.top() + 30.0), "TOKEN USAGE", 10.5, W::Semi, false, 1.0, pal.accent);
    let limit = rep.token_limit.map_or("No limit".to_string(), |l| format!("Limit {}", tok(l)));
    chip(p, r.right() - 24.0, r.top() + 30.0, &limit, 11.5, pal.muted, pal.inset, pal.border);
    let Some(t) = rep.tokens else {
        text(p, pos2(r.left() + 24.0, r.top() + 90.0), Align2::LEFT_CENTER, "Token figures are not provided for this run.", 13.0, W::Regular, false, pal.muted);
        return;
    };
    let share = rep.cache_pct();
    let big = share.map_or("–".to_string(), |s| format!("{s:.1}%"));
    let b = text(p, pos2(r.left() + 24.0, r.top() + 78.0), Align2::LEFT_CENTER, &big, 32.0, W::Bold, false, pal.text);
    text(p, pos2(b.right() + 12.0, r.top() + 82.0), Align2::LEFT_CENTER, &fit(p, "of input served from cache", 13.0, r.right() - 24.0 - b.right() - 12.0), 13.0, W::Regular, false, pal.muted);
    let bar = Rect::from_min_size(pos2(r.left() + 24.0, r.top() + 112.0), vec2(r.width() - 48.0, 8.0));
    p.rect_filled(bar, cr(4.0), pal.border);
    if let Some(s) = share {
        p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * (s as f32 / 100.0).clamp(0.0, 1.0), 8.0)), cr(4.0), pal.bars);
    }
    let cols = [(tok(t.input), "Input", Align2::LEFT_CENTER, r.left() + 24.0), (tok(t.cached), "Cached input", Align2::CENTER_CENTER, r.center().x), (tok(t.output), "Output", Align2::RIGHT_CENTER, r.right() - 24.0)];
    for (v, name, al, x) in cols {
        text(p, pos2(x, r.top() + 150.0), al, &v, 17.0, W::Semi, false, pal.text);
        text(p, pos2(x, r.top() + 174.0), al, name, 11.5, W::Regular, false, pal.muted);
    }
}

fn kpis(p: &Painter, pal: &Palette, r: Rect, rep: &RunReport) {
    let first = rep.passes.first().map(|x| x.agent.clone());
    let last = rep.passes.last().map(|x| x.agent.clone());
    let passes_sub = match (first, last) {
        (Some(a), Some(b)) if rep.passes.len() > 1 => format!("From {} to {}", a.to_lowercase(), b.to_lowercase()),
        (Some(a), _) => format!("{a} only"),
        _ => "No passes yet".to_string(),
    };
    let tiles = [
        ("Duration", rep.seconds.map_or("–".to_string(), dur), "Total elapsed time".to_string()),
        ("Run passes", rep.passes.len().to_string(), passes_sub),
        ("Tool calls", rep.tool_calls.map_or("–".to_string(), |n| n.to_string()), "Across all passes".to_string()),
        ("Model calls", rep.model_calls.map_or("–".to_string(), |n| n.to_string()), "Across all agents".to_string()),
    ];
    let w = (r.width() - 3.0 * GAP) / 4.0;
    for (i, (name, value, sub)) in tiles.iter().enumerate() {
        let t = Rect::from_min_size(pos2(r.left() + i as f32 * (w + GAP), r.top()), vec2(w, r.height()));
        card(p, pal, t);
        text(p, pos2(t.left() + 22.0, t.top() + 24.0), Align2::LEFT_CENTER, name, 12.5, W::Medium, false, pal.muted);
        text(p, pos2(t.left() + 22.0, t.top() + 52.0), Align2::LEFT_CENTER, value, 28.0, W::Semi, false, pal.text);
        text(p, pos2(t.left() + 22.0, t.top() + 80.0), Align2::LEFT_CENTER, &fit(p, sub, 11.5, t.width() - 44.0), 11.5, W::Regular, false, pal.muted);
    }
}

fn card_title(p: &Painter, pal: &Palette, r: Rect, title: &str, sub: &str) {
    text(p, pos2(r.left() + 24.0, r.top() + 34.0), Align2::LEFT_CENTER, title, 20.0, W::Semi, false, pal.text);
    text(p, pos2(r.left() + 24.0, r.top() + 60.0), Align2::LEFT_CENTER, &fit(p, sub, 12.5, r.width() - 48.0), 12.5, W::Regular, false, pal.muted);
}

fn flow(p: &Painter, pal: &Palette, r: Rect, rep: &RunReport) {
    card(p, pal, r);
    card_title(p, pal, r, "Run flow", "Each numbered step matches a pass in the timeline.");
    let plot = Rect::from_min_max(pos2(r.left() + 24.0, r.top() + FLOW_HEAD), pos2(r.right() - 24.0, r.bottom() - 24.0));
    p.rect_filled(plot, cr(10.0), pal.inset);
    let agents = rep.agents();
    if agents.is_empty() {
        text(p, plot.center(), Align2::CENTER_CENTER, "No passes yet", 13.0, W::Regular, false, pal.muted);
        return;
    }
    let lane_w = (plot.width() * 0.3).min(160.0);
    let row_h = FLOW_LANE;
    let top = plot.top() + (plot.height() - row_h * agents.len() as f32) / 2.0;
    let clip = p.with_clip_rect(plot);
    for (i, a) in agents.iter().enumerate() {
        let cy = top + (i as f32 + 0.5) * row_h;
        if i > 0 {
            p.line_segment([pos2(plot.left(), cy - row_h / 2.0), pos2(plot.right(), cy - row_h / 2.0)], Stroke::new(1.0, pal.border));
        }
        p.circle_filled(pos2(plot.left() + 16.0, cy), 3.0, pal.series_at(i));
        text(&clip, pos2(plot.left() + 28.0, cy), Align2::LEFT_CENTER, &fit(p, a, 12.5, lane_w - 36.0), 12.5, W::Medium, false, pal.text);
    }
    p.line_segment([pos2(plot.left() + lane_w, plot.top()), pos2(plot.left() + lane_w, plot.bottom())], Stroke::new(1.0, pal.border));
    let n = rep.passes.len();
    let (x_from, x_to) = (plot.left() + lane_w + 36.0, plot.right() - 36.0);
    let step = if n > 1 { (x_to - x_from) / (n - 1) as f32 } else { 0.0 };
    let radius = if n > 1 { (step * 0.4).clamp(3.5, 14.0) } else { 14.0 };
    let pos: Vec<egui::Pos2> = rep
        .passes
        .iter()
        .enumerate()
        .map(|(k, ps)| {
            let lane = agents.iter().position(|a| *a == ps.agent).unwrap_or(0);
            pos2(x_from + k as f32 * step, top + (lane as f32 + 0.5) * row_h)
        })
        .collect();
    for k in 1..n {
        let (a, b) = (pos[k - 1], pos[k]);
        let mid = (b.x - a.x) / 2.0;
        p.add(egui::epaint::CubicBezierShape::from_points_stroke([a, pos2(a.x + mid, a.y), pos2(b.x - mid, b.y), b], false, Color32::TRANSPARENT, Stroke::new(1.4, pal.line)));
        if radius >= 8.0 {
            let tip = pos2(b.x - radius - 1.0, b.y);
            p.add(egui::Shape::convex_polygon(vec![tip, tip + vec2(-6.0, -4.0), tip + vec2(-6.0, 4.0)], pal.line, Stroke::NONE));
        }
    }
    for (k, ps) in rep.passes.iter().enumerate() {
        let lane = agents.iter().position(|a| *a == ps.agent).unwrap_or(0);
        let col = pal.series_at(lane);
        p.circle_filled(pos[k], radius, pal.card);
        // where the run ended (or is now)
        if k + 1 == n {
            p.circle_filled(pos[k], radius, col.gamma_multiply(0.25));
        }
        let failed = ps.result == PassResult::Failed;
        p.circle_stroke(pos[k], radius, Stroke::new(1.5, if failed { pal.bad } else { col }));
        if radius >= 8.0 {
            text(p, pos[k], Align2::CENTER_CENTER, &ps.n.to_string(), 11.0, W::Semi, false, pal.text);
        }
        if failed {
            // a mark beside the colour, which alone is lost to some readers
            text(p, pos[k] + vec2(radius, -radius), Align2::CENTER_CENTER, "!", 12.0, W::Bold, false, pal.bad);
        }
    }
}

fn cache_card(p: &Painter, pal: &Palette, r: Rect, rep: &RunReport) {
    card(p, pal, r);
    card_title(p, pal, r, "Cache hit history", "Input served from cache, per model call.");
    let plot = Rect::from_min_max(pos2(r.left() + 24.0, r.top() + 84.0), pos2(r.right() - 24.0, r.bottom() - 24.0));
    p.rect_filled(plot, cr(10.0), pal.inset);
    if rep.calls.is_empty() {
        text(p, plot.center(), Align2::CENTER_CENTER, "No model calls with cache figures", 13.0, W::Regular, false, pal.muted);
        return;
    }
    call_bars(p, pal, plot, ["100%", "50%", "0%"], pal.bars, rep.calls.len(), |calls| {
        let (c, i) = rep.calls[calls].iter().fold((0u64, 0u64), |acc, x| (acc.0 + x.cached, acc.1 + x.input));
        if i > 0 { c as f32 / i as f32 } else { 0.0 }
    });
}

/// How large the prompt of each model call was: it shows a context that keeps growing, and where it was cut back.
fn context_card(p: &Painter, pal: &Palette, r: Rect, rep: &RunReport) {
    card(p, pal, r);
    card_title(p, pal, r, "Context size", "Input tokens of each model call.");
    let plot = Rect::from_min_max(pos2(r.left() + 24.0, r.top() + FLOW_HEAD), pos2(r.right() - 24.0, r.bottom() - 24.0));
    p.rect_filled(plot, cr(10.0), pal.inset);
    let peak = rep.calls.iter().map(|c| c.input).max().unwrap_or(0);
    if peak == 0 {
        text(p, plot.center(), Align2::CENTER_CENTER, &fit(p, "No model calls with token figures", 13.0, plot.width() - 16.0), 13.0, W::Regular, false, pal.muted);
        return;
    }
    // Left out where the card is too narrow to hold it beside the title.
    let largest = format!("Peak {}", tok(peak));
    if measure(p, "Context size", 20.0, false) + measure(p, &largest, 11.5, false) + 26.0 + 60.0 <= r.width() {
        chip(p, r.right() - 24.0, r.top() + 34.0, &largest, 11.5, pal.muted, pal.inset, pal.border);
    }
    let top = axis_top(peak);
    call_bars(p, pal, plot, [&axis_label(top), &axis_label(top / 2), "0"], pal.accent, rep.calls.len(), |calls| {
        // the largest of the group, so a spike is not averaged away
        rep.calls[calls].iter().map(|c| c.input).max().unwrap_or(0) as f32 / top as f32
    });
}

/// The end of an axis that holds `max`: the next 1, 2, 4, 6 or 8 times a power of ten, so its half is a short number too.
fn axis_top(max: u64) -> u64 {
    let mut unit = 10u64;
    while unit.saturating_mul(10) < max {
        unit = unit.saturating_mul(10);
    }
    [1, 2, 4, 6, 8, 10].iter().map(|m| unit.saturating_mul(*m)).find(|t| *t >= max).unwrap_or(u64::MAX)
}

/// `40000` -> `40k`: a token count without the needless decimal.
fn axis_label(n: u64) -> String {
    tok(n).replace(".0", "")
}

/// A bar per model call, oldest first, or one per group of calls when they would be thinner than 2 px. `value` gives the
/// height (0 to 1) for a range of calls; `axis` names the top, the middle and the bottom line.
fn call_bars(p: &Painter, pal: &Palette, plot: Rect, axis: [&str; 3], color: Color32, n: usize, value: impl Fn(std::ops::Range<usize>) -> f32) {
    let bars = Rect::from_min_max(pos2(plot.left() + 50.0, plot.top() + 16.0), pos2(plot.right() - 14.0, plot.bottom() - 34.0));
    for (frac, name) in [0.0, 0.5, 1.0].into_iter().zip(axis) {
        let y = bars.top() + frac * bars.height();
        text(p, pos2(plot.left() + 12.0, y), Align2::LEFT_CENTER, name, 11.0, W::Regular, false, pal.muted);
        p.line_segment([pos2(bars.left(), y), pos2(bars.right(), y)], Stroke::new(1.0, if frac == 1.0 { pal.border } else { pal.border.gamma_multiply(0.5) }));
    }
    let slots = n.min((bars.width() / 3.0).max(1.0) as usize);
    let slot_w = bars.width() / slots as f32;
    for s in 0..slots {
        let frac = value(s * n / slots..(s + 1) * n / slots).clamp(0.0, 1.0);
        let h = (frac * bars.height()).max(if frac > 0.0 { 1.0 } else { 0.0 });
        let x = bars.left() + s as f32 * slot_w;
        p.rect_filled(Rect::from_min_max(pos2(x + slot_w * 0.15, bars.bottom() - h), pos2(x + slot_w * 0.85, bars.bottom())), 0.0, color);
    }
    text(p, pos2(bars.left(), plot.bottom() - 14.0), Align2::LEFT_CENTER, "Oldest call", 11.5, W::Regular, false, pal.muted);
    text(p, pos2(bars.right(), plot.bottom() - 14.0), Align2::RIGHT_CENTER, "Newest call", 11.5, W::Regular, false, pal.muted);
}

fn timeline(ui: &mut Ui, p: &Painter, pal: &Palette, r: Rect, rep: &RunReport, f: &mut Filters) {
    card(p, pal, r);
    card_title(p, pal, r, "Run timeline", "See what ran, in order, and how long each pass took.");
    // Filters.
    let agents = rep.agents();
    let right = r.right() - 24.0;
    let res_rect = Rect::from_min_size(pos2(right - 130.0, r.top() + 22.0), vec2(130.0, 30.0));
    let agent_rect = Rect::from_min_size(pos2(res_rect.left() - 10.0 - 140.0, r.top() + 22.0), vec2(140.0, 30.0));
    let cur_a = f.agent.clone().unwrap_or_else(|| "All agents".to_string());
    dropdown(ui, pal, "rd_f_agent", agent_rect, &cur_a, |ui| {
        ui.selectable_value(&mut f.agent, None, "All agents");
        for a in &agents {
            ui.selectable_value(&mut f.agent, Some(a.clone()), a);
        }
    });
    let cur_r = f.result.map_or("All results", |x| x.name());
    dropdown(ui, pal, "rd_f_result", res_rect, cur_r, |ui| {
        ui.selectable_value(&mut f.result, None, "All results");
        for x in PassResult::ALL {
            ui.selectable_value(&mut f.result, Some(x), x.name());
        }
    });

    let w = r.width();
    let x = |frac: f32| r.left() + frac * w;
    let head = Rect::from_min_size(pos2(r.left(), r.top() + TL_HEAD), vec2(w, TL_COLS));
    p.rect_filled(head, 0.0, pal.inset);
    let hy = head.center().y;
    let (num_x, agent_x, result_x, start_x, dur_x) = (r.left() + 26.0, r.left() + 70.0, x(0.27), x(0.38), x(0.47));
    let (tools_r, in_r, cached_r, out_r, hit_r) = (x(0.65), x(0.755), x(0.84), x(0.915), r.right() - 26.0);
    for (s, px, al) in [("#", num_x, Align2::LEFT_CENTER), ("Agent", agent_x, Align2::LEFT_CENTER), ("Result", result_x, Align2::LEFT_CENTER), ("Start", start_x, Align2::LEFT_CENTER), ("Duration", dur_x, Align2::LEFT_CENTER), ("Tools", tools_r, Align2::RIGHT_CENTER), ("Input tokens", in_r, Align2::RIGHT_CENTER), ("Cached input", cached_r, Align2::RIGHT_CENTER), ("Output tokens", out_r, Align2::RIGHT_CENTER), ("Cache hit", hit_r, Align2::RIGHT_CENTER)] {
        text(p, pos2(px, hy), al, s, 11.5, W::Medium, false, pal.muted);
    }
    let rows = visible_passes(rep, f);
    let longest = rows.iter().map(|x| x.secs).fold(1.0_f64, f64::max);
    let num = |v: Option<u64>| v.map_or("–".to_string(), |n| if n >= 100_000 { tok(n) } else { group(n) });
    let mut y = head.bottom();
    if rows.is_empty() {
        p.line_segment([pos2(r.left(), y), pos2(r.right(), y)], Stroke::new(1.0, pal.border));
        text(p, pos2(r.left() + 26.0, y + TL_ROW / 2.0), Align2::LEFT_CENTER, if rep.passes.is_empty() { "No passes yet" } else { "No pass matches these filters" }, 13.0, W::Regular, false, pal.muted);
        y += TL_ROW;
    }
    for ps in &rows {
        p.line_segment([pos2(r.left(), y), pos2(r.right(), y)], Stroke::new(1.0, pal.border));
        let cy = y + TL_ROW / 2.0;
        let lane = agents.iter().position(|a| *a == ps.agent).unwrap_or(0);
        text(p, pos2(num_x, cy), Align2::LEFT_CENTER, &ps.n.to_string(), 13.0, W::Regular, false, pal.muted);
        p.circle_filled(pos2(agent_x + 4.0, cy), 3.5, pal.series_at(lane));
        text(p, pos2(agent_x + 18.0, cy), Align2::LEFT_CENTER, &fit(p, &ps.agent, 13.5, result_x - agent_x - 30.0), 13.5, W::Medium, false, pal.text);
        text(p, pos2(result_x, cy), Align2::LEFT_CENTER, ps.result.name(), 13.0, W::Regular, false, result_color(pal, ps.result));
        text(p, pos2(start_x, cy), Align2::LEFT_CENTER, &offset(ps.start), 13.0, W::Regular, false, pal.muted);
        text(p, pos2(dur_x, cy - 6.0), Align2::LEFT_CENTER, &dur(ps.secs), 13.0, W::Medium, false, pal.text);
        let track = Rect::from_min_size(pos2(dur_x, cy + 9.0), vec2(112.0, 3.0));
        p.rect_filled(track, cr(2.0), pal.border);
        p.rect_filled(Rect::from_min_size(track.min, vec2((track.width() * (ps.secs / longest) as f32).clamp(2.0, track.width()), 3.0)), cr(2.0), pal.series_at(lane));
        text(p, pos2(tools_r, cy), Align2::RIGHT_CENTER, &ps.tools.map_or("–".to_string(), |n| n.to_string()), 13.0, W::Regular, false, pal.text);
        text(p, pos2(in_r, cy), Align2::RIGHT_CENTER, &num(ps.input), 13.0, W::Regular, false, pal.text);
        text(p, pos2(cached_r, cy), Align2::RIGHT_CENTER, &num(ps.cached), 13.0, W::Regular, false, pal.text);
        text(p, pos2(out_r, cy), Align2::RIGHT_CENTER, &num(ps.output), 13.0, W::Regular, false, pal.text);
        text(p, pos2(hit_r, cy), Align2::RIGHT_CENTER, &pct(ps.cached, ps.input).map_or("–".to_string(), |v| format!("{v}%")), 13.0, W::Regular, false, pal.text);
        y += TL_ROW;
    }
    // Totals of what is shown (the whole run when nothing is filtered).
    p.line_segment([pos2(r.left(), y), pos2(r.right(), y)], Stroke::new(1.0, pal.border));
    let cy = y + TL_TOTAL / 2.0;
    let sum = |g: fn(&super::report::Pass) -> Option<u64>| -> Option<u64> { rows.iter().try_fold(0u64, |a, x| g(x).map(|v| a + v)) };
    let filtered = rows.len() != rep.passes.len();
    let label_total = if filtered { format!("Shown · {} of {} passes", rows.len(), rep.passes.len()) } else { format!("Total · {} pass{}", rows.len(), if rows.len() == 1 { "" } else { "es" }) };
    text(p, pos2(agent_x, cy), Align2::LEFT_CENTER, &label_total, 13.0, W::Semi, false, pal.text);
    let secs = if filtered { rows.iter().map(|x| x.secs).sum() } else { rep.seconds.unwrap_or_else(|| rows.iter().map(|x| x.secs).sum()) };
    text(p, pos2(dur_x, cy), Align2::LEFT_CENTER, &dur(secs), 13.0, W::Semi, false, pal.text);
    let tools: Option<u64> = rows.iter().try_fold(0u64, |a, x| x.tools.map(|v| a + v as u64));
    text(p, pos2(tools_r, cy), Align2::RIGHT_CENTER, &tools.map_or("–".to_string(), |n| n.to_string()), 13.0, W::Semi, false, pal.text);
    let (ti, tc, to) = (sum(|x| x.input), sum(|x| x.cached), sum(|x| x.output));
    text(p, pos2(in_r, cy), Align2::RIGHT_CENTER, &ti.map_or("–".to_string(), tok), 13.0, W::Semi, false, pal.text);
    text(p, pos2(cached_r, cy), Align2::RIGHT_CENTER, &tc.map_or("–".to_string(), tok), 13.0, W::Semi, false, pal.text);
    text(p, pos2(out_r, cy), Align2::RIGHT_CENTER, &to.map_or("–".to_string(), tok), 13.0, W::Semi, false, pal.text);
    text(p, pos2(hit_r, cy), Align2::RIGHT_CENTER, &pct(tc, ti).map_or("–".to_string(), |v| format!("{v}%")), 13.0, W::Semi, false, pal.ok);
}

/// `189336` -> `189,336`.
fn group(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn activity(ui: &mut Ui, p: &Painter, pal: &Palette, r: Rect, rep: &RunReport) -> Option<Action> {
    let mut action = None;
    card(p, pal, r);
    card_title(p, pal, r, "Recent activity", "Key updates from the run, newest first.");
    let name = rep.entries.map_or("Open activity".to_string(), |n| format!("Open activity ({n} entries)"));
    let open = chip(p, r.right() - 24.0, r.top() + 36.0, &name, 12.0, pal.accent, pal.accent_soft, pal.accent_soft);
    let all = ui.interact(open, ui.scope_id().with("rd_activity"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    describe(&all, egui::Role::Button, &name, None);
    if all.on_hover_text("Every step of the run, with its details").clicked() {
        action = Some(Action::Activity(None));
    }
    let agents = rep.agents();
    let mut y = r.top() + ACT_HEAD;
    if rep.activity.is_empty() {
        p.line_segment([pos2(r.left(), y), pos2(r.right(), y)], Stroke::new(1.0, pal.border));
        text(p, pos2(r.left() + 26.0, y + ACT_ROW / 2.0), Align2::LEFT_CENTER, "Nothing has happened yet", 13.0, W::Regular, false, pal.muted);
        return action;
    }
    for (i, a) in rep.activity.iter().take(ACT_MAX).enumerate() {
        let row = Rect::from_min_size(pos2(r.left() + 1.0, y), vec2(r.width() - 2.0, ACT_ROW));
        let click = ui.interact(row, ui.scope_id().with(("rd_act", i)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        describe(&click, egui::Role::Button, &format!("{}: {}", a.agent, a.text), None);
        if click.hovered() {
            p.rect_filled(row, 0.0, pal.inset);
        }
        if click.clicked() {
            action = Some(Action::Activity(a.pass));
        }
        p.line_segment([pos2(r.left(), y), pos2(r.right(), y)], Stroke::new(1.0, pal.border));
        let cy = y + ACT_ROW / 2.0;
        let when = rep.started_unix.map_or_else(|| offset(a.t), |u| clock(u + a.t as u64));
        text(p, pos2(r.left() + 26.0, cy), Align2::LEFT_CENTER, &when, 12.5, W::Regular, false, pal.muted);
        let lane = agents.iter().position(|x| *x == a.agent).unwrap_or(0);
        p.circle_filled(pos2(r.left() + 140.0, cy), 3.5, pal.series_at(lane));
        text(p, pos2(r.left() + 154.0, cy), Align2::LEFT_CENTER, &fit(p, &a.agent, 13.0, 140.0), 13.0, W::Semi, false, pal.text);
        text(p, pos2(r.left() + 320.0, cy), Align2::LEFT_CENTER, &fit(p, &a.text, 13.0, r.width() - 320.0 - 26.0), 13.0, W::Regular, false, pal.muted);
        y += ACT_ROW;
    }
    action
}

fn footer(p: &Painter, pal: &Palette, r: Rect, rep: &RunReport) {
    let cy = r.top() + 14.0;
    let left = match (rep.live, rep.source.as_str()) {
        (true, _) => "Live run".to_string(),
        (_, "local") if rep.id == "live" => "The run in this tab".to_string(),
        (_, "local") => format!("Saved run · {}", rep.id),
        _ => format!("{} trace · {}", label(&rep.source), rep.trace_id.clone().unwrap_or_else(|| rep.id.clone())),
    };
    text(p, pos2(r.left(), cy), Align2::LEFT_CENTER, &fit(p, &left, 12.0, r.width() * 0.6), 12.0, W::Regular, true, pal.muted);
    let mut right = String::new();
    if let Some(m) = &rep.model {
        right.push_str(&format!("Model: {m}"));
    }
    if let Some(u) = rep.started_unix {
        if !right.is_empty() {
            right.push_str("  ·  ");
        }
        right.push_str(&format!("{} UTC", short_date(u)));
    }
    text(p, pos2(r.right(), cy), Align2::RIGHT_CENTER, &right, 12.0, W::Regular, false, pal.muted);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_numbers_read_like_the_design() {
        // 2026-12-21 12:46:00 UTC
        assert_eq!(short_date(1_797_857_160), "21 Dec, 12:46");
        assert_eq!(group(189_336), "189,336");
        assert_eq!(group(5_545), "5,545");
        assert_eq!(group(12), "12");
    }

    #[test]
    fn the_context_axis_ends_at_a_round_number_that_holds_the_largest_prompt() {
        for (max, top) in [(1, 10), (10, 10), (11, 20), (1000, 1000), (1001, 2000), (33_000, 40_000), (40_001, 60_000), (61_000, 80_000), (99_000, 100_000), (1_200_000, 2_000_000)] {
            assert_eq!(axis_top(max), top, "{max}");
        }
        assert!(axis_top(u64::MAX) >= u64::MAX / 2, "no overflow");
        assert_eq!([axis_label(40_000), axis_label(500), axis_label(1_000_000), axis_label(2_500)], ["40k", "500", "1M", "2.5k"]);
    }

    /// The shapes of the page for `rep` in a column `width` wide.
    fn drawn(rep: &RunReport, width: f32) -> Vec<egui::Shape> {
        let ctx = egui::Context::default();
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 3000.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            page(ui, &Palette::dark(), rep, &mut Filters::default());
        });
        out.textures_delta.clear();
        out.shapes.into_iter().map(|c| c.shape).collect()
    }

    /// The smallest card around the text `title`.
    fn card_of(shapes: &[egui::Shape], title: &str) -> Rect {
        let at = shapes.iter().find_map(|s| match s {
            egui::Shape::Text(t) if t.galley.text() == title => Some(t.visual_bounding_rect().center()),
            _ => None,
        });
        let at = at.unwrap_or_else(|| panic!("{title} is not drawn"));
        let cards = shapes.iter().filter_map(|s| match s {
            egui::Shape::Rect(r) if r.fill == Palette::dark().card && r.rect.contains(at) => Some(r.rect),
            _ => None,
        });
        cards.min_by(|a, b| a.area().total_cmp(&b.area())).unwrap_or_else(|| panic!("{title} is not on a card"))
    }

    #[test]
    fn the_context_size_card_stands_right_of_the_run_flow_at_a_third_of_the_page() {
        use super::super::report::CallSample;
        let mut rep = RunReport::blank("local", "x");
        // More calls than there is room for bars, with one spike among small prompts.
        rep.calls = (0..2000).map(|i| CallSample { input: if i == 1001 { 38_000 } else { 1_000 }, cached: 0 }).collect();
        for width in [700.0, 1000.0, 1440.0] {
            let shapes = drawn(&rep, width);
            let (flow, context, cache) = (card_of(&shapes, "Run flow"), card_of(&shapes, "Context size"), card_of(&shapes, "Cache hit history"));
            assert_eq!((flow.top(), flow.bottom()), (context.top(), context.bottom()));
            assert!((context.left() - flow.right() - GAP).abs() < 0.1, "{flow:?} {context:?}");
            assert!((context.left() - cache.left()).abs() < 0.1 && (context.right() - cache.right()).abs() < 0.1, "on the column of the card above");
            assert!((flow.width() - 2.0 * context.width() - GAP).abs() < 0.1);
            let bars: Vec<Rect> = shapes.iter().filter_map(|s| match s { egui::Shape::Rect(r) if r.fill == Palette::dark().accent => Some(r.rect), _ => None }).collect();
            assert!(!bars.is_empty() && bars.iter().all(|b| context.contains_rect(*b)), "the bars stay in the card");
            let tall = bars.iter().filter(|b| b.height() > 0.5 * bars.iter().map(|b| b.height()).fold(0.0, f32::max)).count();
            assert_eq!(tall, 1, "the spike is kept, not averaged away");
        }
        let texts = |rep: &RunReport| -> Vec<String> { drawn(rep, 1440.0).iter().filter_map(|s| match s { egui::Shape::Text(t) => Some(t.galley.text().to_string()), _ => None }).collect() };
        let t = texts(&rep);
        for want in ["Peak 38.0k", "40k", "20k"] {
            assert!(t.iter().any(|x| x == want), "{want} missing: {t:?}");
        }
        rep.calls.clear();
        assert!(texts(&rep).iter().any(|x| x == "No model calls with token figures"));
    }
}
