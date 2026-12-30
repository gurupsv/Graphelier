//! The parameter rows of a tool card (State & tools, and the library editor).
//!
//! A tool still stores its parameters as one Python parameter list (`ToolDef::params`, e.g.
//! `query: str, max_results: int = 5`): the exporter, the runtime, the library and the project files all read that
//! string, so the rows are only a nicer way to edit it. `parse` / `join` convert in both directions and are pure;
//! `ui` draws the rows. A list the rows cannot show (`*args`, `**kwargs`, `/`, a bare `*`, unbalanced brackets) is
//! edited as text, as before.

use egui::{FontId, RichText, TextEdit, Ui};

use crate::model::is_py_ident;
use crate::theme::*;
use crate::ui_kit as kit;

/// One parameter: `name: ty = default`. An empty `ty` means no annotation, an empty `default` means required.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Param {
    pub name: String,
    pub ty: String,
    pub default: String,
}

/// Types offered by the drop-down next to a row's type box (label, annotation).
const TYPES: [(&str, &str); 6] = [
    ("text", "str"),
    ("integer", "int"),
    ("number", "float"),
    ("true / false", "bool"),
    ("list of text", "list[str]"),
    ("dict", "dict"),
];

/// Byte positions of the `,` `:` `=` that are outside brackets and strings. `None` when brackets or quotes do
/// not balance (the text is not a parameter list the rows can show).
fn top_level(s: &str) -> Option<Vec<(usize, char)>> {
    let cs: Vec<(usize, char)> = s.char_indices().collect();
    let mut out = vec![];
    let mut depth = 0i32;
    let mut i = 0;
    while i < cs.len() {
        let (pos, c) = cs[i];
        match c {
            '\'' | '"' => {
                let at = |k: usize| cs.get(k).is_some_and(|x| x.1 == c);
                let triple = at(i + 1) && at(i + 2);
                let mut j = i + if triple { 3 } else { 1 };
                loop {
                    let &(_, d) = cs.get(j)?;
                    if d == '\\' {
                        j += 2;
                    } else if d == c && !triple {
                        j += 1;
                        break;
                    } else if d == c && at(j + 1) && at(j + 2) {
                        j += 3;
                        break;
                    } else {
                        j += 1;
                    }
                }
                i = j;
                continue;
            }
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            ',' | ':' | '=' if depth == 0 => out.push((pos, c)),
            _ => {}
        }
        i += 1;
    }
    (depth == 0).then_some(out)
}

/// Read a Python parameter list into rows. `None` when it has something the rows cannot represent.
pub fn parse(src: &str) -> Option<Vec<Param>> {
    let src = src.trim();
    let marks = top_level(src)?;
    let mut pieces: Vec<&str> = vec![];
    let mut from = 0;
    for &(pos, c) in &marks {
        if c == ',' {
            pieces.push(&src[from..pos]);
            from = pos + 1;
        }
    }
    pieces.push(&src[from..]);
    let last = pieces.len() - 1;
    let mut rows = vec![];
    for (n, piece) in pieces.iter().enumerate() {
        let t = piece.trim();
        if t.is_empty() {
            if n == last {
                continue; // nothing at all, or a trailing comma
            }
            return None;
        }
        if t.starts_with('*') || t == "/" {
            return None;
        }
        let marks = top_level(t)?;
        let first = marks.iter().find(|(_, c)| *c == ':' || *c == '=');
        let name_end = first.map_or(t.len(), |(i, _)| *i);
        let name = t[..name_end].trim();
        if !is_py_ident(name) {
            return None;
        }
        let rest = &t[name_end..];
        let (ty, default) = if let Some(after) = rest.strip_prefix(':') {
            let eq = top_level(after)?.into_iter().find(|(_, c)| *c == '=').map(|(i, _)| i);
            match eq {
                Some(i) => (after[..i].trim(), Some(after[i + 1..].trim())),
                None => (after.trim(), None),
            }
        } else if let Some(after) = rest.strip_prefix('=') {
            ("", Some(after.trim()))
        } else {
            ("", None)
        };
        if rest.starts_with(':') && ty.is_empty() || default == Some("") {
            return None;
        }
        rows.push(Param { name: name.into(), ty: ty.into(), default: default.unwrap_or("").into() });
    }
    Some(rows)
}

/// Write rows as a Python parameter list. A row without a name is left out.
pub fn join(rows: &[Param]) -> String {
    rows.iter()
        .filter(|p| !p.name.trim().is_empty())
        .map(|p| {
            let (n, ty, d) = (p.name.trim(), p.ty.trim(), p.default.trim());
            match (ty.is_empty(), d.is_empty()) {
                (true, true) => n.to_string(),
                (true, false) => format!("{n}={d}"),
                (false, true) => format!("{n}: {ty}"),
                (false, false) => format!("{n}: {ty} = {d}"),
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// What would make the generated function invalid Python, one sentence each.
pub fn problems(rows: &[Param]) -> Vec<String> {
    let mut out = vec![];
    let named: Vec<&Param> = rows.iter().filter(|p| !p.name.trim().is_empty()).collect();
    for (i, p) in named.iter().enumerate() {
        let n = p.name.trim();
        if !is_py_ident(n) {
            out.push(format!("“{n}” is not a valid Python name"));
        } else if named[..i].iter().any(|q| q.name.trim() == n) {
            out.push(format!("“{n}” is used twice"));
        }
    }
    if let Some(i) = named.iter().position(|p| !p.default.trim().is_empty()) {
        if let Some(p) = named[i..].iter().find(|p| p.default.trim().is_empty()) {
            out.push(format!("“{}” has no default but follows a parameter that has one: give it a default or move it up", p.name.trim()));
        }
    }
    out
}

/// A name for a new row that no other row uses.
fn fresh_name(rows: &[Param]) -> String {
    let taken = |n: &str| rows.iter().any(|p| p.name.trim() == n);
    if !taken("param") {
        return "param".into();
    }
    (2..).map(|n| format!("param_{n}")).find(|n| !taken(n)).unwrap_or_default()
}

/// What the rows remember between frames: the rows (including ones with no name yet, which `join` leaves out)
/// and the text they were last written as. When the text on the tool differs (a library update, a revert, an
/// edit as text) the rows are read again from it.
#[derive(Clone)]
struct Memory {
    rows: Vec<Param>,
    text: String,
}

/// The rows to show: the remembered ones while the text is what they wrote, else the text read again.
fn sync(remembered: Option<Memory>, params: &str) -> Option<Vec<Param>> {
    match remembered {
        Some(m) if m.text == params => Some(m.rows),
        _ => parse(params),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Move {
    Up(usize),
    Down(usize),
    Remove(usize),
}

/// The editor for one tool's parameters. `salt` tells apart the tools on the same page. Returns true when `params` changed.
pub fn ui(ui: &mut Ui, salt: impl std::hash::Hash + std::fmt::Debug, params: &mut String) -> bool {
    let id = ui.scope_id().with(("tool_params", salt));
    let remembered: Option<Memory> = ui.data(|d| d.get_temp(id));
    let Some(mut rows) = sync(remembered, params) else {
        let changed = kit::field(ui, "Parameters", params, true);
        kit::hint(ui, "This list uses something the rows cannot show (*args, **kwargs, / or a bare *), so it is edited as text.");
        return changed;
    };
    kit::label(ui, "Parameters");
    if rows.is_empty() {
        kit::hint(ui, "None: the model calls this tool without arguments.");
    }
    let before = rows.clone();
    let mut act: Option<Move> = None;
    let count = rows.len();
    for (i, p) in rows.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            let mono = FontId::monospace(11.5);
            let bad = !p.name.trim().is_empty() && !is_py_ident(p.name.trim());
            ui.add_sized(
                [150.0, 22.0],
                TextEdit::singleline(&mut p.name).id(id.with((i, "name"))).hint_text("name").font(mono.clone()).text_color(if bad { pal().danger } else { pal().ink }),
            );
            ui.add_sized([150.0, 22.0], TextEdit::singleline(&mut p.ty).id(id.with((i, "type"))).hint_text("type").font(mono.clone()));
            egui::ComboBox::from_id_salt(id.with((i, "types"))).selected_text("type…").width(70.0).show_ui(ui, |ui| {
                for (label, ty) in TYPES {
                    if ui.selectable_label(p.ty == ty, label).clicked() {
                        p.ty = ty.to_string();
                    }
                }
            });
            ui.add_sized([150.0, 22.0], TextEdit::singleline(&mut p.default).id(id.with((i, "default"))).hint_text("default: none, required").font(mono));
            ui.add_enabled_ui(i > 0, |ui| {
                if kit::small_button(ui, "↑", "Move up") {
                    act = Some(Move::Up(i));
                }
            });
            ui.add_enabled_ui(i + 1 < count, |ui| {
                if kit::small_button(ui, "↓", "Move down") {
                    act = Some(Move::Down(i));
                }
            });
            if kit::small_button(ui, "×", "Remove this parameter") {
                act = Some(Move::Remove(i));
            }
        });
    }
    match act {
        Some(Move::Up(i)) => rows.swap(i, i - 1),
        Some(Move::Down(i)) => rows.swap(i, i + 1),
        Some(Move::Remove(i)) => {
            rows.remove(i);
        }
        None => {}
    }
    ui.horizontal(|ui| {
        if kit::small_button(ui, "+ Add parameter", "Add a parameter the model can fill in") {
            // After a parameter with a default Python needs a default, so the new one gets an empty text.
            let optional = rows.iter().any(|p| !p.default.trim().is_empty());
            rows.push(Param { name: fresh_name(&rows), ty: "str".into(), default: if optional { "\"\"".into() } else { String::new() } });
        }
        kit::hint(ui, "A parameter with a default is optional. Describe each one in the description: the model reads that.");
    });
    for msg in problems(&rows) {
        ui.label(RichText::new(msg).size(11.0).color(pal().danger));
    }
    if rows.iter().any(|p| p.name.trim().is_empty()) {
        kit::hint(ui, "A row with no name is left out.");
    }
    // Only an edit rewrites the text: showing a list that is not in the rows' own spacing leaves it as it is.
    let mut changed = false;
    if rows != before {
        let text = join(&rows);
        if text != *params {
            *params = text;
            changed = true;
        }
    }
    ui.data_mut(|d| d.insert_temp(id, Memory { rows, text: params.clone() }));
    changed
}

/// The options of a tool card (State & tools and the library editor): a description per parameter, whether the body
/// reads the workflow state, whether an error goes back to the model. Problems are shown under it.
pub fn options_ui(ui: &mut Ui, salt: impl std::hash::Hash + std::fmt::Debug, t: &mut crate::model::ToolDef) -> bool {
    let mut changed = false;
    let described = t.arg_docs.iter().filter(|(_, d)| !d.trim().is_empty()).count();
    let set = described
        + usize::from(t.reads_state)
        + usize::from(t.errors_to_model)
        + usize::from(t.is_async)
        + usize::from(!t.writes.trim().is_empty())
        + usize::from(t.artifact)
        + usize::from(!t.models.trim().is_empty());
    let title = if set == 0 { "Options".to_string() } else { format!("Options ({set} set)") };
    egui::CollapsingHeader::new(RichText::new(title).size(11.5).strong().semi(ui).color(pal().ink)).id_salt(("tool_options", &salt)).default_open(set > 0).show(ui, |ui| {
        match parse(&t.params) {
            Some(rows) if !rows.is_empty() => {
                kit::label(ui, "What the model is told about each parameter");
                for r in rows.iter().filter(|r| !r.name.trim().is_empty()) {
                    let name = r.name.trim().to_string();
                    let mut text = t.arg_docs.iter().find(|(n, _)| n.trim() == name).map(|(_, d)| d.clone()).unwrap_or_default();
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&name).monospace().size(11.0).color(pal().muted));
                        if kit::line(ui, &format!("About the parameter {name}"), &mut text, false) {
                            t.arg_docs.retain(|(n, _)| n.trim() != name);
                            if !text.trim().is_empty() {
                                t.arg_docs.push((name.clone(), text.clone()));
                            }
                            changed = true;
                        }
                    });
                }
            }
            Some(_) => {}
            None => kit::hint(ui, "Parameter descriptions need a plain parameter list (no *args, **kwargs, / or *)."),
        }
        changed |= kit::field(ui, "Writes state keys (comma separated)", &mut t.writes, true);
        if !t.writes.trim().is_empty() {
            kit::hint(ui, "Set them in the body with _write_state(\"key\", value). The node that ran the tool returns them.");
        }
        changed |= kit::check(ui, &mut t.artifact, "Returns (content, artifact)");
        if t.artifact {
            kit::hint(ui, "The model reads the first value; the second stays on the tool message for code to use.");
        }
        changed |= kit::area(ui, "Classes for the parameters (Python, with their imports)", &mut t.models, 3, true);
        changed |= kit::check(ui, &mut t.reads_state, "Reads the workflow state");
        if t.reads_state {
            kit::hint(ui, "The body gets `state`: a copy of the workflow state as it was when the agent was called, e.g. state.get(\"ticket_id\"). Changing it changes nothing; return what the model should know.");
        }
        changed |= kit::check(ui, &mut t.errors_to_model, "Return errors to the model");
        if t.errors_to_model {
            kit::hint(ui, "An exception in the body becomes the answer “error: Type: message” and the model can try again; without this an exception fails the run.");
        }
        changed |= kit::check(ui, &mut t.is_async, "Async body (async def, may await)");
        if t.is_async {
            kit::hint(ui, "The body is a coroutine: `await` an async client (httpx.AsyncClient, an async SDK). Agents still call it like any tool.");
        }
        for p in t.option_problems() {
            ui.label(RichText::new(p).size(11.0).color(pal().danger));
        }
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(name: &str, ty: &str, default: &str) -> Param {
        Param { name: name.into(), ty: ty.into(), default: default.into() }
    }

    #[test]
    fn a_parameter_list_becomes_rows_and_back() {
        for src in ["", "query: str", "query: str, max_files: int = 0", "a, b=2, c: str", "x: dict[str, int] = {\"a\": 1, \"b\": 2}, y: str = \"a, b: c=d\""] {
            let rows = parse(src).unwrap_or_else(|| panic!("{src} did not parse"));
            assert_eq!(join(&rows), src, "round trip of {src:?}");
        }
        assert_eq!(parse("query: str, n: int = 5"), Some(vec![p("query", "str", ""), p("n", "int", "5")]));
    }

    #[test]
    fn spacing_and_a_trailing_comma_are_tolerated_and_written_back_normalised() {
        let rows = parse("  a:int=1 ,b : list[str]  ,  ").unwrap();
        assert_eq!(rows, vec![p("a", "int", "1"), p("b", "list[str]", "")]);
        assert_eq!(join(&rows), "a: int = 1, b: list[str]");
    }

    #[test]
    fn commas_colons_and_equals_inside_brackets_and_strings_do_not_split() {
        let rows = parse(r#"opts: Literal["a,b", 'c=d'] = "x", text: str = 'it\'s, ok', doc: str = """a, b""", m: dict = {"k": [1, 2]}"#).unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].ty, r#"Literal["a,b", 'c=d']"#);
        assert_eq!(rows[0].default, "\"x\"");
        assert_eq!(rows[1].default, r"'it\'s, ok'");
        assert_eq!(rows[2].default, "\"\"\"a, b\"\"\"");
        assert_eq!(rows[3].default, "{\"k\": [1, 2]}");
    }

    #[test]
    fn what_the_rows_cannot_show_is_left_to_the_text_field() {
        for src in ["*args", "a, **kw", "a, /, b", "a, *, b", "a,, b", "class: str", "1a: int", "a: ", "a: int =", "a: list[str", "a: str = \"x", "a)", "a b"] {
            assert_eq!(parse(src), None, "{src:?} must not parse");
        }
    }

    #[test]
    fn a_row_without_a_name_is_left_out_of_the_text() {
        assert_eq!(join(&[p("", "str", ""), p("a", "", "1"), p("  ", "", "")]), "a=1");
    }

    #[test]
    fn problems_name_what_would_not_be_valid_python() {
        assert!(problems(&[p("a", "str", ""), p("b", "int", "1")]).is_empty());
        assert_eq!(problems(&[p("a", "", ""), p("a", "", "")]), vec!["“a” is used twice"]);
        assert_eq!(problems(&[p("class", "", "")]), vec!["“class” is not a valid Python name"]);
        let late = problems(&[p("a", "", "1"), p("", "", ""), p("b", "", "")]);
        assert_eq!(late.len(), 1);
        assert!(late[0].starts_with("“b” has no default"), "{late:?}");
    }

    #[test]
    fn a_new_row_gets_a_name_nobody_uses() {
        assert_eq!(fresh_name(&[]), "param");
        assert_eq!(fresh_name(&[p("param", "", "")]), "param_2");
        assert_eq!(fresh_name(&[p("param", "", ""), p("param_2", "", "")]), "param_3");
    }

    fn render(params: &mut String, ctx: &egui::Context) -> bool {
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(900.0, 600.0))), ..Default::default() };
        let mut changed = false;
        let mut out = ctx.run_ui(input, |u| changed |= ui(u, "t", params));
        out.textures_delta.clear();
        changed
    }

    #[test]
    fn the_rows_render_and_leave_an_untouched_list_alone() {
        let ctx = egui::Context::default();
        for src in ["query: str, n: int = 5", "", "*args, x: int", "a:int=1"] {
            let mut s = src.to_string();
            for _ in 0..3 {
                assert!(!render(&mut s, &ctx), "{src:?} was rewritten without an edit");
            }
            assert_eq!(s, src);
        }
    }

    #[test]
    fn rows_without_a_name_survive_while_the_text_is_theirs_and_a_changed_text_wins() {
        let rows = vec![p("a", "str", ""), p("", "", "")];
        let mem = Memory { rows: rows.clone(), text: join(&rows) };
        assert_eq!(sync(Some(mem.clone()), "a: str"), Some(rows));
        assert_eq!(sync(Some(mem.clone()), "b: int = 2"), Some(vec![p("b", "int", "2")]));
        assert_eq!(sync(Some(mem), "*args"), None);
        assert_eq!(sync(None, "x"), Some(vec![p("x", "", "")]));
    }
}
