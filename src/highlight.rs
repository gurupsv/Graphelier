//! Colours for the Python the app shows (`docs/SYNTAX_HIGHLIGHT_DESIGN.md`). Nothing here runs or parses Python: the
//! classes come from [`pysrc::lex`], which also copes with half-typed code.

use std::ops::Range;
use std::sync::Arc;

use egui::cache::{ComputerMut, FrameCache};
use egui::text::{LayoutJob, TextFormat};
use egui::{FontId, Galley, TextBuffer, Ui};

use crate::pysrc::{self, Tok};
use crate::theme::{pal, Colors};

/// What a stretch of code is. Text in no span is drawn plain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Keyword,
    Str,
    /// Also `True`, `False` and `None`.
    Number,
    Comment,
    /// The name after `def` or `class`.
    Definition,
    Decorator,
}

/// Byte ranges of the source in order, without overlaps.
pub type Spans = Vec<(Range<usize>, Class)>;

/// Longer texts are drawn plain: the classes are worked out again on every change. Generated modules run to a few
/// hundred thousand bytes and must stay coloured.
const LIMIT: usize = 1_000_000;

/// The soft keywords (`match`, `case`, `type`) are left out: they are ordinary names nearly everywhere.
const KEYWORDS: [&str; 32] = [
    "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except", "finally", "for", "from", "global",
    "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return", "try", "while", "with", "yield",
];

pub fn classify(src: &str) -> Spans {
    let mut out = vec![];
    let mut end = 0;
    let mut line_start = true;
    let mut after_def = false;
    let mut decorating = false;
    for t in pysrc::lex(src) {
        comments(&src[end..t.span.start], end, &mut out);
        // a decorator's dotted name is written without gaps
        decorating &= t.span.start == end && matches!(t.tok, Tok::Name(_) | Tok::Op("."));
        end = t.span.end;
        let class = match &t.tok {
            Tok::Op("@") if line_start => {
                decorating = true;
                Some(Class::Decorator)
            }
            _ if decorating => Some(Class::Decorator),
            Tok::Str(_) | Tok::RawStr(_) => Some(Class::Str),
            Tok::Num(_) => Some(Class::Number),
            Tok::Name(n) if matches!(n.as_str(), "True" | "False" | "None") => Some(Class::Number),
            Tok::Name(n) if KEYWORDS.contains(&n.as_str()) => Some(Class::Keyword),
            Tok::Name(_) if after_def => Some(Class::Definition),
            _ => None,
        };
        after_def = matches!(&t.tok, Tok::Name(n) if n == "def" || n == "class");
        line_start = t.tok == Tok::Newline;
        if let Some(class) = class {
            if !t.span.is_empty() {
                out.push((t.span, class));
            }
        }
    }
    out
}

/// The lexer drops comments. A gap between two tokens holds only blanks, line breaks, backslash continuations and
/// comments (a `#` inside a string is inside its token), so a `#` there always starts one.
fn comments(gap: &str, at: usize, out: &mut Spans) {
    let mut from = 0;
    while let Some(hash) = gap[from..].find('#') {
        let start = from + hash;
        from = gap[start..].find('\n').map_or(gap.len(), |n| start + n);
        out.push((at + start..at + from, Class::Comment));
    }
}

fn format(class: Option<Class>, font: &FontId, c: &Colors) -> TextFormat {
    // Colour and slant only: weight or size would move the text. Keywords are not `primary`, which in the Graphite
    // tint is nearly the grey of a comment.
    let color = match class {
        None => c.ink,
        Some(Class::Keyword) => c.blue_text,
        Some(Class::Str) => c.success,
        Some(Class::Number) => c.amber_text,
        Some(Class::Comment) => c.muted,
        Some(Class::Definition | Class::Decorator) => c.primary,
    };
    TextFormat { font_id: font.clone(), color, italics: class == Some(Class::Comment), ..Default::default() }
}

/// `src` in its colours; the job's text is `src` unchanged.
fn job(src: &str, spans: &[(Range<usize>, Class)], font: &FontId, c: &Colors) -> LayoutJob {
    let mut job = LayoutJob::default();
    let mut end = 0;
    for (span, class) in spans {
        if span.start > end {
            job.append(&src[end..span.start], 0.0, format(None, font, c));
        }
        job.append(&src[span.clone()], 0.0, format(Some(*class), font, c));
        end = span.end;
    }
    if end < src.len() {
        job.append(&src[end..], 0.0, format(None, font, c));
    }
    job
}

#[derive(Default)]
struct Classifier;

impl<'a> ComputerMut<&'a str, Arc<Spans>> for Classifier {
    fn compute(&mut self, src: &'a str) -> Arc<Spans> {
        Arc::new(if src.len() > LIMIT { vec![] } else { classify(src) })
    }
}

/// The classes of `src`, kept while the text is shown.
fn cached(ui: &Ui, src: &str) -> Arc<Spans> {
    ui.ctx().memory_mut(|m| m.caches.cache::<FrameCache<Arc<Spans>, Classifier>>().get(src).clone())
}

/// `src` in its colours, for a `Label`, which sets the wrapping. It takes the same room as the text in one colour.
pub fn label_job(ui: &Ui, src: &str, font: &FontId) -> LayoutJob {
    job(src, &cached(ui, src), font, pal())
}

/// For `egui::TextEdit::layouter`, with the font also given to the field. It lays the text out as egui's own layouter
/// does, colours aside; anything else would put the cursor and the selection beside the text.
pub fn layouter(font: FontId) -> impl FnMut(&Ui, &dyn TextBuffer, f32) -> Arc<Galley> {
    move |ui, text, wrap_width| {
        let src = text.as_str();
        // the colours are read in each frame, so a change of tint shows
        let mut job = label_job(ui, src, &font);
        let line_height = ui.fonts_mut(|f| f.row_height(&font)) + ui.spacing().extra_text_line_spacing;
        for section in &mut job.sections {
            section.format.line_height = Some(line_height);
        }
        job.wrap.max_width = wrap_width;
        job.keep_trailing_whitespace = true;
        ui.fonts_mut(|f| f.layout_job(job))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Class::*;

    fn found(src: &str) -> Vec<(&str, Class)> {
        classify(src).into_iter().map(|(span, class)| (&src[span], class)).collect()
    }

    /// Code as it is while being typed, which must not panic or lose a character.
    const ODD: [&str; 22] = [
        "", "(", ")))", "\"unterminated", "'''x", "\"\"\"", "\"é", "'\\é", "\"\\", "f(", "{[}]", "a.b.", "\\", "def (:", "@", "@@@",
        "#", "é = 'ü'  # ñ", "0x1F.real", "x[::2]", "a = 1\r\n# b\r\n", "\u{feff}x = 1",
    ];

    #[test]
    fn keywords_names_and_values_are_told_apart() {
        assert_eq!(
            found("def total(x: int) -> str:\n    return x + 1.5e-3 if x is not None else True\n"),
            [("def", Keyword), ("total", Definition), ("return", Keyword), ("1.5e-3", Number), ("if", Keyword), ("is", Keyword), ("not", Keyword), ("None", Number), ("else", Keyword), ("True", Number)]
        );
        assert_eq!(found("class État(TypedDict):"), [("class", Keyword), ("État", Definition)]);
        assert_eq!(found("match = case(type)"), []);
    }

    #[test]
    fn strings_keep_their_prefix_and_may_run_over_lines() {
        assert_eq!(found("a = f\"{x} # y\" + rb'z'"), [("f\"{x} # y\"", Str), ("rb'z'", Str)]);
        assert_eq!(found("\"\"\"Doc.\n# not a comment\n\"\"\"\n"), [("\"\"\"Doc.\n# not a comment\n\"\"\"", Str)]);
        assert_eq!(found("a = \"open\nb = 2"), [("\"open", Str), ("2", Number)]);
        assert_eq!(found("a = '''open\nb = 2"), [("'''open\nb = 2", Str)]);
    }

    #[test]
    fn comments_are_found_between_the_tokens() {
        assert_eq!(found("# top\nx = '#'  # after\n"), [("# top", Comment), ("'#'", Str), ("# after", Comment)]);
        assert_eq!(found("f(1,  # one\n  # two\n  2)"), [("1", Number), ("# one", Comment), ("# two", Comment), ("2", Number)]);
        assert_eq!(found("pass # last"), [("pass", Keyword), ("# last", Comment)]);
    }

    #[test]
    fn a_decorator_is_told_from_a_matrix_product() {
        assert_eq!(
            found("@tool\ndef a():\n    @app.cache(1)\n"),
            [("@", Decorator), ("tool", Decorator), ("def", Keyword), ("a", Definition), ("@", Decorator), ("app", Decorator), (".", Decorator), ("cache", Decorator), ("1", Number)]
        );
        assert_eq!(found("c = a @ b\nd = (a\n@ b)"), []);
    }

    #[test]
    fn spans_are_in_order_and_the_job_holds_the_source_unchanged() {
        let font = FontId::monospace(11.5);
        for src in ODD {
            let spans = classify(src);
            let mut end = 0;
            for (span, _) in &spans {
                assert!(span.start >= end && span.start < span.end && span.end <= src.len(), "{src:?}: {spans:?}");
                assert!(src.is_char_boundary(span.start) && src.is_char_boundary(span.end), "{src:?}: {spans:?}");
                end = span.end;
            }
            assert_eq!(job(src, &spans, &font, pal()).text, src);
        }
    }

    #[test]
    fn a_large_generated_module_is_still_coloured() {
        let module = "value = 1\n".repeat(40_000);
        assert_eq!(Classifier.compute(&module).len(), 40_000);
    }

    #[test]
    fn a_highlighted_field_is_laid_out_like_a_plain_one() {
        let code = "@tool\ndef long_name(value: str = 'a') -> str:  # a comment long enough to be wrapped onto a second row\n\n    return value  \n";
        let ctx = egui::Context::default();
        crate::theme::install_fonts(&ctx, Default::default());
        let font = FontId::monospace(11.5);
        let mut shown = vec![];
        let mut out = ctx.run_ui(Default::default(), |ui| {
            for highlighted in [false, true] {
                let mut text = code.to_string();
                let mut layouter = layouter(font.clone());
                let mut field = egui::TextEdit::multiline(&mut text).font(font.clone()).desired_width(300.0);
                if highlighted {
                    field = field.layouter(&mut layouter);
                }
                let galley = field.show(ui).galley;
                let rows: Vec<_> = galley.rows.iter().map(|r| (r.pos, r.size, r.glyphs.iter().map(|g| g.pos.x).collect::<Vec<_>>())).collect();
                shown.push((galley.size(), rows));
            }
        });
        out.textures_delta.clear();
        assert!(shown[0].1.len() > 5, "the comment is not wrapped: {}", shown[0].1.len());
        assert_eq!(shown[0], shown[1]);
    }
}
