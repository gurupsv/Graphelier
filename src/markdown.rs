//! A small Markdown reader and painter for the text a workflow answers with: headings, paragraphs, lists, quotes,
//! tables, fenced code, rules and inline bold / italic / code / strikethrough / links. Anything else shows as text.
//! The text comes from a model, so links are shown with their address and never opened, and images are not loaded.

use egui::text::{LayoutJob, TextFormat};
use egui::{FontFamily, FontId, RichText, Stroke, Ui};

use crate::theme::*;

/// Text of one style within a line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
    pub link: bool,
}

#[derive(Debug, PartialEq)]
pub enum Block {
    Heading(usize, Vec<Span>),
    Paragraph(Vec<Span>),
    /// Indent level, the marker ("•" or "3."), the text.
    Item(usize, String, Vec<Span>),
    Quote(Vec<Span>),
    /// The language word after the opening fence ("" when there is none), then the code.
    Code(String, String),
    /// Rows of cells; the first is the header.
    Table(Vec<Vec<Vec<Span>>>),
    Rule,
}

/// The inline styles of one run of text. A marker without its partner stays as text.
pub fn inline(s: &str) -> Vec<Span> {
    let c: Vec<char> = s.chars().collect();
    let mut out = vec![];
    spans(&c, &Span::default(), &mut out, 0);
    out
}

fn push(out: &mut Vec<Span>, style: &Span, text: &str) {
    if text.is_empty() {
        return;
    }
    match out.last_mut() {
        Some(l) if (l.bold, l.italic, l.code, l.strike, l.link) == (style.bold, style.italic, style.code, style.strike, style.link) => l.text.push_str(text),
        _ => out.push(Span { text: text.to_string(), ..style.clone() }),
    }
}

/// Where `mark` next closes, from `from`: not right after a space, and not at once.
fn closing(c: &[char], from: usize, mark: &[char]) -> Option<usize> {
    (from + 1..c.len()).find(|&i| c[i..].starts_with(mark) && !c[i - 1].is_whitespace())
}

fn spans(c: &[char], style: &Span, out: &mut Vec<Span>, depth: usize) {
    let mut plain = String::new();
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if ch == '\\' && c.get(i + 1).is_some_and(char::is_ascii_punctuation) {
            plain.push(c[i + 1]);
            i += 2;
            continue;
        }
        if ch == '`' {
            if let Some(end) = (i + 1..c.len()).find(|&j| c[j] == '`') {
                push(out, style, &std::mem::take(&mut plain));
                push(out, &Span { code: true, ..style.clone() }, &c[i + 1..end].iter().collect::<String>());
                i = end + 1;
                continue;
            }
        }
        // [text](address), and ![text](address) which is shown the same way.
        if ch == '[' && depth < 6 {
            let found = (i + 1..c.len()).find(|&j| c[j] == ']').filter(|&j| c.get(j + 1) == Some(&'(')).and_then(|j| (j + 2..c.len()).find(|&k| c[k] == ')').map(|k| (j, k)));
            if let Some((j, k)) = found {
                if plain.ends_with('!') {
                    plain.pop();
                }
                push(out, style, &std::mem::take(&mut plain));
                let label: String = c[i + 1..j].iter().collect();
                let url: String = c[j + 2..k].iter().collect();
                push(out, &Span { link: true, ..style.clone() }, &label);
                if label != url {
                    push(out, style, &format!(" ({url})"));
                }
                i = k + 1;
                continue;
            }
        }
        if matches!(ch, '*' | '_' | '~') && depth < 6 {
            let n = if c.get(i + 1) == Some(&ch) { 2 } else { 1 };
            // `snake_case` is a name, not emphasis.
            let in_word = ch == '_' && i > 0 && c[i - 1].is_alphanumeric();
            let opens = c.get(i + n).is_some_and(|x| !x.is_whitespace()) && !in_word && !(ch == '~' && n == 1);
            if let Some(end) = closing(c, i + n, &c[i..i + n]).filter(|_| opens) {
                push(out, style, &std::mem::take(&mut plain));
                let mut inner = style.clone();
                match (ch, n) {
                    ('~', _) => inner.strike = true,
                    (_, 2) => inner.bold = true,
                    _ => inner.italic = true,
                }
                spans(&c[i + n..end], &inner, out, depth + 1);
                i = end + n;
                continue;
            }
            plain.extend(&c[i..i + n]);
            i += n;
            continue;
        }
        plain.push(ch);
        i += 1;
    }
    push(out, style, &plain);
}

/// `- x`, `* x`, `+ x`, `3. x` or `3) x`: the marker to show and the text.
fn item(t: &str) -> Option<(String, &str)> {
    for m in ["- ", "* ", "+ "] {
        if let Some(rest) = t.strip_prefix(m) {
            return Some(("•".to_string(), rest));
        }
    }
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 || digits > 6 {
        return None;
    }
    let rest = t[digits..].strip_prefix(". ").or_else(|| t[digits..].strip_prefix(") "))?;
    Some((format!("{}.", &t[..digits]), rest))
}

fn cells(t: &str) -> Vec<String> {
    let t = t.trim().trim_start_matches('|');
    let t = t.strip_suffix('|').unwrap_or(t);
    t.replace("\\|", "\u{0}").split('|').map(|c| c.trim().replace('\u{0}', "|")).collect()
}

/// The `|---|:--|` line under a table's header.
fn divider(t: &str) -> bool {
    t.contains('-') && t.contains('|') && cells(t).iter().all(|c| !c.is_empty() && c.chars().all(|x| x == '-' || x == ':'))
}

pub fn parse(text: &str) -> Vec<Block> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = vec![];
    // The paragraph, quote or list item that the next plain line continues.
    let mut open: Option<(Block, String)> = None;
    fn close(open: &mut Option<(Block, String)>, out: &mut Vec<Block>) {
        if let Some((b, text)) = open.take() {
            let s = inline(&text);
            out.push(match b {
                Block::Item(level, mark, _) => Block::Item(level, mark, s),
                Block::Quote(_) => Block::Quote(s),
                _ => Block::Paragraph(s),
            });
        }
    }
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let t = line.trim();
        i += 1;
        if let Some(fence) = ["```", "~~~"].into_iter().find(|f| t.starts_with(f)) {
            close(&mut open, &mut out);
            let language = t.trim_start_matches(&fence[..1]).split_whitespace().next().unwrap_or_default();
            let mut code = vec![];
            while i < lines.len() && !lines[i].trim().starts_with(fence) {
                code.push(lines[i]);
                i += 1;
            }
            i += 1; // the closing fence, when there is one
            out.push(Block::Code(language.to_string(), code.join("\n")));
            continue;
        }
        if t.is_empty() {
            close(&mut open, &mut out);
            continue;
        }
        let level = t.chars().take_while(|&c| c == '#').count();
        if (1..=6).contains(&level) && t[level..].starts_with(' ') {
            close(&mut open, &mut out);
            out.push(Block::Heading(level, inline(t[level..].trim().trim_end_matches('#').trim_end())));
        } else if t.len() >= 3 && ['-', '*', '_'].iter().any(|&m| t.chars().all(|c| c == m)) {
            close(&mut open, &mut out);
            out.push(Block::Rule);
        } else if t.contains('|') && lines.get(i).is_some_and(|n| divider(n.trim())) {
            close(&mut open, &mut out);
            let mut rows = vec![cells(t)];
            i += 1;
            while i < lines.len() && lines[i].contains('|') {
                rows.push(cells(lines[i]));
                i += 1;
            }
            let width = rows[0].len();
            out.push(Block::Table(rows.into_iter().map(|mut r| {
                r.resize(width, String::new());
                r.iter().map(|c| inline(c)).collect()
            }).collect()));
        } else if let Some((mark, rest)) = item(t) {
            close(&mut open, &mut out);
            let indent = line.chars().take_while(|c| c.is_whitespace()).count();
            open = Some((Block::Item((indent / 2).min(4), mark, vec![]), rest.to_string()));
        } else if let Some(rest) = t.strip_prefix('>') {
            match &mut open {
                Some((Block::Quote(_), s)) => {
                    s.push(' ');
                    s.push_str(rest.trim());
                }
                _ => {
                    close(&mut open, &mut out);
                    open = Some((Block::Quote(vec![]), rest.trim().to_string()));
                }
            }
        } else {
            match &mut open {
                // Line breaks inside a paragraph are kept: answers often are lists of lines without markers.
                Some((_, s)) => {
                    s.push('\n');
                    s.push_str(t);
                }
                None => open = Some((Block::Paragraph(vec![]), t.to_string())),
            }
        }
    }
    close(&mut open, &mut out);
    out
}

fn job(spans: &[Span], size: f32, heading: bool, wrap: f32, strong: &FontFamily) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap;
    for s in spans {
        let font = if s.code { FontId::monospace(size - 0.5) } else if s.bold || heading { FontId::new(size, strong.clone()) } else { FontId::proportional(size) };
        let color = if s.link { pal().primary } else { pal().ink };
        job.append(
            &s.text,
            0.0,
            TextFormat {
                font_id: font,
                color,
                italics: s.italic,
                background: if s.code { pal().border } else { egui::Color32::TRANSPARENT },
                strikethrough: if s.strike { Stroke::new(1.0, color) } else { Stroke::NONE },
                underline: if s.link { Stroke::new(1.0, color) } else { Stroke::NONE },
                ..Default::default()
            },
        );
    }
    job
}

fn label(ui: &mut Ui, spans: &[Span], size: f32, heading: bool) {
    let wrap = ui.available_width();
    let strong = family(ui.ctx(), W::Semi, false);
    ui.add(egui::Label::new(job(spans, size, heading, wrap, &strong)).wrap());
}

/// Narrowest a table column gets; a table with more columns than fit this way scrolls sideways.
const MIN_COLUMN: f32 = 56.0;

/// Widths for columns that would like to be `natural` wide and share `room`: the narrow ones keep their width, and what
/// they leave is split evenly among the wider ones.
fn column_widths(natural: &[f32], room: f32) -> Vec<f32> {
    let mut order: Vec<usize> = (0..natural.len()).collect();
    order.sort_by(|a, b| natural[*a].total_cmp(&natural[*b]));
    let mut widths = natural.to_vec();
    let mut left = room;
    for (done, &i) in order.iter().enumerate() {
        widths[i] = natural[i].min((left / (order.len() - done) as f32).max(MIN_COLUMN));
        left -= widths[i];
    }
    widths
}

/// A table as wide as its text needs, up to the width there is. egui's `Grid` alone starts wrapping cells at its
/// smallest width and then keeps the columns that narrow, so the widths are worked out here.
fn table(ui: &mut Ui, n: usize, rows: &[Vec<Vec<Span>>], size: f32) {
    let spacing = egui::vec2(12.0, 4.0);
    let strong = family(ui.ctx(), W::Semi, false);
    let cell = |r: usize, spans: &[Span], wrap: f32| {
        let mut j = job(spans, size, r == 0, wrap, &strong);
        if r == 0 {
            j.sections.iter_mut().for_each(|s| s.format.color = pal().muted);
        }
        j
    };
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut natural = vec![0.0_f32; columns];
    for (r, row) in rows.iter().enumerate() {
        for (c, spans) in row.iter().enumerate() {
            let width = ui.fonts_mut(|f| f.layout_job(cell(r, spans, f32::INFINITY))).size().x;
            natural[c] = natural[c].max(width.ceil());
        }
    }
    let widths = column_widths(&natural, ui.available_width() - spacing.x * columns.saturating_sub(1) as f32);
    egui::ScrollArea::horizontal().id_salt(("md_table", n)).show(ui, |ui| {
        egui::Grid::new(("md_grid", n)).striped(true).spacing(spacing).min_col_width(0.0).show(ui, |ui| {
            for (r, row) in rows.iter().enumerate() {
                for (spans, width) in row.iter().zip(&widths) {
                    // a laid out galley: the grid cannot wrap it again
                    let galley = ui.fonts_mut(|f| f.layout_job(cell(r, spans, *width)));
                    ui.add(egui::Label::new(galley));
                }
                ui.end_row();
            }
        });
    });
}

/// Draw `text` as Markdown.
pub fn show(ui: &mut Ui, text: &str) {
    let base = 13.0; // the desktop's usual text size
    for (n, block) in parse(text).iter().enumerate() {
        match block {
            Block::Heading(level, s) => {
                if n > 0 {
                    ui.add_space(4.0);
                }
                label(ui, s, base + (4.0 - *level as f32).max(0.0) * 1.8 + 0.5, true);
            }
            Block::Paragraph(s) => label(ui, s, base, false),
            Block::Item(level, mark, s) => {
                ui.horizontal_top(|ui| {
                    ui.add_space(4.0 + *level as f32 * 14.0);
                    ui.label(RichText::new(mark).size(base).color(pal().muted));
                    ui.vertical(|ui| label(ui, s, base, false));
                });
            }
            Block::Quote(s) => {
                egui::Frame::new().fill(pal().surface).inner_margin(egui::Margin::symmetric(8, 4)).show(ui, |ui| label(ui, s, base, false));
            }
            Block::Code(language, code) => {
                egui::Frame::new().fill(pal().surface).stroke(Stroke::new(1.0, pal().border)).corner_radius(cr(5.0)).inner_margin(egui::Margin::same(7)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    let text: egui::WidgetText = if ["python", "py", "python3"].iter().any(|p| language.eq_ignore_ascii_case(p)) {
                        crate::highlight::label_job(ui, code, &FontId::monospace(12.0)).into()
                    } else {
                        RichText::new(code).monospace().size(12.0).color(pal().ink).into()
                    };
                    ui.add(egui::Label::new(text).wrap());
                });
            }
            Block::Table(rows) => table(ui, n, rows, base - 0.5),
            Block::Rule => kit_rule(ui),
        }
    }
}

fn kit_rule(ui: &mut Ui) {
    crate::ui_kit::separator(ui);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(spans: &[Span]) -> String {
        spans.iter().map(|s| s.text.as_str()).collect()
    }

    #[test]
    fn blocks_are_read() {
        let md = "# Verdict\n\nThe change is **approved**.\nSecond line.\n\n- one\n  - nested\n2. two\n\n> noted\n\n---\n| File | Lines |\n|------|------:|\n| `a.rs` | 3 |\n\n```bash\ncargo test\n# not a heading\n```\n";
        let b = parse(md);
        assert!(matches!(&b[0], Block::Heading(1, s) if text(s) == "Verdict"));
        assert!(matches!(&b[1], Block::Paragraph(s) if text(s) == "The change is approved.\nSecond line."));
        assert!(matches!(&b[2], Block::Item(0, m, _) if m == "•"));
        assert!(matches!(&b[3], Block::Item(1, _, s) if text(s) == "nested"));
        assert!(matches!(&b[4], Block::Item(0, m, _) if m == "2."));
        assert!(matches!(&b[5], Block::Quote(s) if text(s) == "noted"));
        assert_eq!(b[6], Block::Rule);
        assert!(matches!(&b[7], Block::Table(r) if r.len() == 2 && text(&r[1][0]) == "a.rs" && r[1][0][0].code));
        assert_eq!(b[8], Block::Code("bash".into(), "cargo test\n# not a heading".into()));
        assert_eq!(b.len(), 9);
    }

    #[test]
    fn inline_styles_and_stray_markers() {
        let s = inline("**bold** *it* `x*y` ~~no~~ [docs](http://a.test) snake_case_name 2 * 3 a**b");
        assert!(s[0].bold && s[0].text == "bold");
        assert!(s.iter().any(|x| x.italic && x.text == "it"));
        assert!(s.iter().any(|x| x.code && x.text == "x*y"));
        assert!(s.iter().any(|x| x.strike && x.text == "no"));
        assert!(s.iter().any(|x| x.link && x.text == "docs"));
        assert!(text(&s).ends_with("docs (http://a.test) snake_case_name 2 * 3 a**b"), "{}", text(&s));
    }

    #[test]
    fn columns_share_the_width_and_narrow_ones_keep_theirs() {
        assert_eq!(column_widths(&[60.0, 70.0, 80.0], 600.0), [60.0, 70.0, 80.0]);
        assert_eq!(column_widths(&[900.0, 70.0, 900.0], 470.0), [200.0, 70.0, 200.0]);
        assert_eq!(column_widths(&[900.0, 900.0], 10.0), [MIN_COLUMN, MIN_COLUMN]);
    }

    #[test]
    fn table_cells_stay_on_one_line_when_there_is_room() {
        let text = "| Date | Conditions | Wind |\n|---|---|---|\n| Thu 25 Dec (Christmas) | Overcast | up to 25 km/h |";
        let ctx = egui::Context::default();
        let mut lines = vec![];
        for _ in 0..3 {
            let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(700.0, 400.0))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| show(ui, text));
            lines = out.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.galley.rows.len())),
                _ => None,
            }).collect();
            out.textures_delta.clear();
        }
        assert_eq!(lines.len(), 6, "{lines:?}");
        assert!(lines.iter().all(|(_, rows)| *rows == 1), "{lines:?}");
    }

    #[test]
    fn a_fence_keeps_its_language() {
        for (fence, language) in [("```", ""), ("```python", "python"), ("~~~~ Py", "Py"), ("````python title=x", "python")] {
            assert_eq!(parse(&format!("{fence}\nx = 1")), [Block::Code(language.into(), "x = 1".into())], "{fence}");
        }
    }

    /// The one text `show` paints for `md`: its size, the glyph places of each row and how many colours it has.
    fn painted(md: &str) -> (egui::Vec2, Vec<Vec<egui::Pos2>>, usize) {
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx, Default::default());
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(300.0, 400.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| show(ui, md));
        out.textures_delta.clear();
        let galleys: Vec<_> = out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.clone()),
            _ => None,
        }).collect();
        assert_eq!(galleys.len(), 1, "{md}");
        let rows = galleys[0].rows.iter().map(|r| r.glyphs.iter().map(|g| r.pos + g.pos.to_vec2()).collect()).collect();
        let colors: std::collections::HashSet<_> = galleys[0].job.sections.iter().map(|s| s.format.color).collect();
        (galleys[0].size(), rows, colors.len())
    }

    #[test]
    fn only_python_blocks_are_coloured_and_they_take_the_same_room() {
        let code = "def long_name(value: str = 'a') -> str:  # a comment long enough to be wrapped onto a second row\n    return value";
        let plain = painted(&format!("```text\n{code}\n```"));
        assert!(plain.1.len() > 2, "the comment is not wrapped: {}", plain.1.len());
        assert_eq!(plain.2, 1);
        for language in ["python", "py", "Python3"] {
            let coloured = painted(&format!("```{language}\n{code}\n```"));
            assert!(coloured.2 > 3, "{language}: {} colours", coloured.2);
            assert_eq!((coloured.0, &coloured.1), (plain.0, &plain.1), "{language}");
        }
    }

    #[test]
    fn odd_input_never_panics() {
        for t in ["", "```", "|", "|-|\n|-|", "#", "[", "[a](", "**", "\\", "- ", "é**é**é `é", &"*_".repeat(2000), &"[".repeat(2000)] {
            parse(t);
        }
    }
}
